//! Integrated terminal: a real pseudo-terminal, a screen model, and a widget that
//! paints it and also exposes its text to screen readers.

use crate::theme::Theme;
use egui::text::{CCursor, LayoutJob, TextFormat};
use egui::{Color32, Event, EventFilter, FontId, Id, Key, Modifiers, Pos2, Rect, Sense, Ui, Vec2, vec2};
use portable_pty::{ChildKiller, CommandBuilder, MasterPty, PtySize, native_pty_system};
use std::io::{Read, Write};
use std::num::NonZeroU16;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

pub fn widget_id() -> Id {
    Id::unique("terminal")
}

struct Hooks {
    reply: Sender<Vec<u8>>,
    title: Option<String>,
    scrolled: u64,
}

impl vt100::Callbacks for Hooks {
    fn set_window_title(&mut self, _: &mut vt100::Screen, t: &[u8]) {
        self.title = Some(String::from_utf8_lossy(t).into_owned());
    }
    fn on_scroll(&mut self, _: vt100::capture::RowContents<'_>, alternate: bool) {
        if !alternate {
            self.scrolled += 1;
        }
    }
    fn unhandled_csi(&mut self, s: &mut vt100::Screen, i1: Option<u8>, _: Option<u8>, params: &[&[u16]], c: char) {
        let p = params.first().and_then(|p| p.first()).copied().unwrap_or(0);
        // Windows' console host waits for this answer before showing anything.
        let answer = match (c, i1, p) {
            ('n', None, 6) => {
                let (r, c) = s.cursor_position();
                format!("\x1b[{};{}R", r + 1, c + 1)
            }
            ('n', None, 5) => "\x1b[0n".into(),
            ('c', None, 0) => "\x1b[?62;22c".into(),
            _ => return,
        };
        let _ = self.reply.send(answer.into_bytes());
    }
}

type Parser = vt100::Parser<Hooks>;

pub struct Terminal {
    pub name: String,
    parser: Arc<Mutex<Parser>>,
    input: Sender<Vec<u8>>,
    master: Box<dyn MasterPty + Send>,
    killer: Box<dyn ChildKiller + Send + Sync>,
    exited: Arc<AtomicBool>,
    /// Counts chunks of output, to notice when it changes and settles.
    activity: Arc<AtomicU64>,
    seen: u64,
    settled_at: Option<Instant>,
    size: (u16, u16),
    sel: Option<((u16, u16), (u16, u16))>,
    said: (u64, String),
}

fn nz(n: u16) -> NonZeroU16 {
    NonZeroU16::new(n.max(1)).unwrap()
}

fn default_shell() -> String {
    if cfg!(windows) {
        which::which("pwsh").or_else(|_| which::which("powershell")).map(|p| p.to_string_lossy().into_owned()).unwrap_or_else(|_| "cmd.exe".into())
    } else {
        std::env::var("SHELL").ok().filter(|s| !s.is_empty()).unwrap_or_else(|| "/bin/sh".into())
    }
}

impl Terminal {
    pub fn new(shell: &str, cwd: &Path, scrollback: usize, wake: egui::Context) -> Result<Self, String> {
        let shell = if shell.trim().is_empty() { default_shell() } else { shell.trim().to_string() };
        let size = (24, 80);
        let pair = native_pty_system()
            .openpty(PtySize { rows: size.0, cols: size.1, pixel_width: 0, pixel_height: 0 })
            .map_err(|e| e.to_string())?;
        let mut cmd = CommandBuilder::new(&shell);
        cmd.cwd(cwd);
        cmd.env("TERM", "xterm-256color");
        cmd.env("COLORTERM", "truecolor");
        let mut child = pair.slave.spawn_command(cmd).map_err(|e| format!("could not start {shell}: {e}"))?;
        drop(pair.slave);
        let mut reader = pair.master.try_clone_reader().map_err(|e| e.to_string())?;
        let mut writer = pair.master.take_writer().map_err(|e| e.to_string())?;
        let (input, rx) = channel::<Vec<u8>>();
        std::thread::spawn(move || {
            while let Ok(b) = rx.recv() {
                if writer.write_all(&b).and_then(|_| writer.flush()).is_err() {
                    break;
                }
            }
        });
        let hooks = Hooks { reply: input.clone(), title: None, scrolled: 0 };
        let parser = Arc::new(Mutex::new(Parser::new_with_callbacks(nz(size.0), nz(size.1), scrollback, hooks)));
        let (exited, activity) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicU64::new(0)));
        let killer = child.clone_killer();
        {
            let (parser, activity, wake) = (parser.clone(), activity.clone(), wake.clone());
            std::thread::spawn(move || {
                let mut buf = [0u8; 16384];
                while let Ok(n) = reader.read(&mut buf) {
                    if n == 0 {
                        break;
                    }
                    parser.lock().unwrap_or_else(|e| e.into_inner()).process(&buf[..n]);
                    activity.fetch_add(1, Ordering::Release);
                    wake.request_repaint();
                }
            });
        }
        {
            let exited = exited.clone();
            std::thread::spawn(move || {
                let _ = child.wait();
                // Let the last output arrive first.
                std::thread::sleep(Duration::from_millis(50));
                exited.store(true, Ordering::Release);
                wake.request_repaint();
            });
        }
        let name = Path::new(&shell).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or(shell);
        Ok(Self { name, parser, input, master: pair.master, killer, exited, activity, seen: 0, settled_at: None, size, sel: None, said: (0, String::new()) })
    }

    fn lock(&self) -> MutexGuard<'_, Parser> {
        self.parser.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn has_exited(&self) -> bool {
        self.exited.load(Ordering::Acquire)
    }

    pub fn title(&self) -> String {
        self.lock().callbacks().title.clone().filter(|t| !t.trim().is_empty()).unwrap_or_else(|| self.name.clone())
    }

    pub fn send(&self, bytes: &[u8]) {
        self.lock().screen_mut().set_scrollback(0);
        let _ = self.input.send(bytes.to_vec());
    }

    pub fn paste(&self, text: &str) {
        let text = text.replace("\r\n", "\r").replace('\n', "\r");
        let bracketed = self.lock().screen().bracketed_paste();
        // Don't let pasted text end the bracket early and run as typed input.
        let text = text.replace("\x1b[201~", "");
        self.send(if bracketed { format!("\x1b[200~{text}\x1b[201~") } else { text }.as_bytes());
    }

    pub fn selected_text(&self) -> Option<String> {
        let (a, b) = self.sel?;
        let (a, b) = (a.min(b), a.max(b));
        let t = self.lock().screen().contents_between(a.0, a.1, b.0, b.1 + 1);
        (a != b && !t.is_empty()).then_some(t)
    }

    /// Everything in the scrollback and on screen, oldest first.
    pub fn all_text(&self) -> String {
        let mut p = self.lock();
        let lines = lines_from(p.screen_mut(), 0);
        let mut t = lines.join("\n");
        t.truncate(t.trim_end().len());
        t
    }

    /// Text that appeared since the last call, once output pauses for a moment.
    pub fn take_new_output(&mut self, wake: &egui::Context) -> Option<String> {
        const PAUSE: Duration = Duration::from_millis(250);
        let now = self.activity.load(Ordering::Acquire);
        if now != self.seen {
            self.seen = now;
            self.settled_at = Some(Instant::now() + PAUSE);
        }
        let at = self.settled_at?;
        if Instant::now() < at {
            wake.request_repaint_after(PAUSE);
            return None;
        }
        self.settled_at = None;
        let (from, before) = self.said.clone();
        let mut p = self.lock();
        if p.screen().alternate_screen() {
            return None; // full-screen programs redraw constantly
        }
        let scrolled = p.callbacks().scrolled;
        let screen = p.screen_mut();
        let kept = screen.scrollback_len() as u64;
        let first = scrolled.saturating_sub(kept);
        let mut lines = lines_from(screen, from.saturating_sub(first) as usize);
        drop(p);
        while lines.last().is_some_and(|l| l.trim().is_empty()) {
            lines.pop();
        }
        let start = from.max(first);
        let last = lines.last()?.clone();
        self.said = (start + lines.len() as u64 - 1, last.clone());
        let new = if lines.len() == 1 && start == from {
            // Still on the same line: skip the echo of single keystrokes.
            let added = last.strip_prefix(before.as_str()).unwrap_or(&last).to_string();
            if added.trim().chars().count() < 2 { return None } else { added }
        } else {
            let skip = usize::from(start == from && (lines[0] == before || lines[0].starts_with(before.as_str()) && !before.is_empty()));
            lines[skip..].join("\n")
        };
        let new = new.trim().to_string();
        (!new.is_empty()).then_some(new)
    }

    fn resize(&mut self, rows: u16, cols: u16) {
        if (rows, cols) != self.size {
            self.size = (rows, cols);
            self.sel = None;
            self.lock().set_size(nz(rows), nz(cols));
            let _ = self.master.resize(PtySize { rows, cols, pixel_width: 0, pixel_height: 0 });
        }
    }

    pub fn ui(&mut self, ui: &mut Ui, font: FontId, theme: &Theme, enabled: bool) {
        let id = widget_id();
        let (cell_w, cell_h) = ui.fonts_mut(|f| (f.glyph_width(&font, 'M'), f.row_height(&font).ceil()));
        let rect = ui.available_rect_before_wrap();
        ui.allocate_rect(rect, Sense::hover());
        let resp = ui.interact(rect, id, Sense::click_and_drag());
        let inner = rect.shrink2(vec2(8.0, 4.0));
        let rows = (inner.height() / cell_h).floor().clamp(2.0, 500.0) as u16;
        let cols = (inner.width() / cell_w).floor().clamp(10.0, 1000.0) as u16;
        self.resize(rows, cols);
        if resp.clicked() || resp.drag_started() {
            resp.request_focus();
        }
        let focused = resp.has_focus();
        let cell_at = |p: Pos2| -> (u16, u16) {
            let v = p - inner.min;
            (((v.y / cell_h).max(0.0) as u16).min(rows - 1), ((v.x / cell_w).max(0.0) as u16).min(cols - 1))
        };
        if let Some(p) = resp.interact_pointer_pos() {
            if resp.drag_started() {
                let origin = ui.input(|i| i.pointer.press_origin()).unwrap_or(p);
                self.sel = Some((cell_at(origin), cell_at(p)));
            } else if resp.dragged() {
                if let Some(s) = &mut self.sel {
                    s.1 = cell_at(p);
                }
            } else if resp.clicked() {
                self.sel = None;
            }
        }
        if resp.hovered() {
            let dy = ui.input(|i| i.smooth_scroll_delta().y);
            if dy != 0.0 {
                let acc = ui.data_mut(|d| {
                    let a = d.get_temp_mut_or_default::<f32>(id);
                    *a += dy / cell_h;
                    let whole = a.trunc();
                    *a -= whole;
                    whole
                });
                self.scroll(acc as isize);
            }
        }
        if focused {
            // Every key belongs to the shell here. F6 (handled earlier) is the way out.
            ui.memory_mut(|m| m.set_focus_lock_filter(id, EventFilter { tab: true, horizontal_arrows: true, vertical_arrows: true, escape: true }));
            if enabled {
                self.keys(ui);
            }
        }
        self.paint(ui, rect, inner, &font, vec2(cell_w, cell_h), theme, focused);
        self.expose(ui, &resp, inner, font);
    }

    fn scroll(&mut self, lines: isize) {
        if lines != 0 {
            let mut p = self.lock();
            let now = p.screen().scrollback() as isize;
            p.screen_mut().set_scrollback((now + lines).max(0) as usize);
            drop(p);
            self.sel = None;
        }
    }

    fn keys(&mut self, ui: &Ui) {
        let app_cursor = self.lock().screen().application_cursor();
        for e in ui.input(|i| i.events.clone()) {
            match e {
                Event::Text(t) => self.send(t.as_bytes()),
                Event::Ime(egui::ImeEvent::Commit(t)) => self.send(t.as_bytes()),
                Event::Paste(t) => self.paste(&t),
                Event::Copy => self.send(b"\x03"),
                Event::Cut => self.send(b"\x18"),
                Event::Key { key, pressed: true, modifiers, .. } => {
                    if modifiers.shift && matches!(key, Key::PageUp | Key::PageDown) {
                        let n = self.size.0 as isize - 1;
                        self.scroll(if key == Key::PageUp { n } else { -n });
                    } else if let Some(b) = key_bytes(key, modifiers, app_cursor) {
                        self.sel = None;
                        self.send(&b);
                    }
                }
                _ => {}
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn paint(&self, ui: &Ui, rect: Rect, inner: Rect, font: &FontId, cell: Vec2, theme: &Theme, focused: bool) {
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 0.0, theme.term_bg);
        let p = self.lock();
        let s = p.screen();
        let (rows, cols) = (self.size.0, self.size.1);
        let sel = self.sel.map(|(a, b)| (a.min(b), a.max(b)));
        let at = |r: u16, c: u16| inner.min + vec2(c as f32 * cell.x, r as f32 * cell.y);
        for r in 0..rows {
            // Consecutive plain cells with the same look are painted as one string.
            let mut run = String::new();
            let mut run_at = 0u16;
            let mut run_fg = Color32::TRANSPARENT;
            let flush = |run: &mut String, col: u16, fg: Color32| {
                if !run.trim().is_empty() {
                    painter.text(at(r, col), egui::Align2::LEFT_TOP, run.as_str(), font.clone(), fg);
                }
                run.clear();
            };
            for c in 0..cols {
                let Some(cellv) = s.cell(r, c) else { break };
                if cellv.is_wide_continuation() {
                    continue;
                }
                let mut fg = theme.term_color(cellv.fgcolor(), true, cellv.bold());
                let mut bg = theme.term_color(cellv.bgcolor(), false, false);
                if cellv.inverse() {
                    std::mem::swap(&mut fg, &mut bg);
                }
                if cellv.dim() {
                    fg = fg.lerp_to_gamma(bg, 0.35);
                }
                let w = if cellv.is_wide() { 2.0 } else { 1.0 };
                let cr = Rect::from_min_size(at(r, c), vec2(cell.x * w, cell.y));
                if sel.is_some_and(|(a, b)| (r, c) >= a && (r, c) <= b) {
                    painter.rect_filled(cr, 0.0, theme.selection);
                    fg = theme.text;
                } else if bg != theme.term_bg {
                    painter.rect_filled(cr, 0.0, bg);
                }
                if cellv.underline() {
                    painter.hline(cr.x_range(), cr.bottom() - 1.5, (1.0, fg));
                }
                let t = cellv.contents();
                let plain = t.len() <= 1;
                if !plain || fg != run_fg {
                    flush(&mut run, run_at, run_fg);
                }
                if plain {
                    if run.is_empty() {
                        run_at = c;
                        run_fg = fg;
                    }
                    run.push_str(if t.is_empty() { " " } else { t });
                } else {
                    painter.text(cr.min, egui::Align2::LEFT_TOP, t, font.clone(), fg);
                }
            }
            flush(&mut run, run_at, run_fg);
        }
        if !s.hide_cursor() && s.scrollback() == 0 {
            let (r, c) = s.cursor_position();
            let cr = Rect::from_min_size(at(r, c), cell);
            if focused {
                painter.rect_filled(cr, 1.0, theme.accent);
                if let Some(x) = s.cell(r, c).filter(|x| x.has_contents()) {
                    painter.text(cr.min, egui::Align2::LEFT_TOP, x.contents(), font.clone(), theme.term_bg);
                }
            } else {
                painter.rect_stroke(cr, 1.0, (1.0, theme.weak), egui::StrokeKind::Inside);
            }
        }
        if s.scrollback() > 0 {
            let label = format!("{} lines up", s.scrollback());
            painter.text(rect.right_top() + vec2(-12.0, 6.0), egui::Align2::RIGHT_TOP, label, FontId::proportional(13.0), theme.weak);
        }
        if focused {
            painter.rect_stroke(rect, 0.0, (2.0, theme.accent), egui::StrokeKind::Inside);
        }
    }

    /// Gives screen readers the visible text and the cursor, line by line.
    fn expose(&self, ui: &Ui, resp: &egui::Response, inner: Rect, font: FontId) {
        let label = format!("Terminal, {}", self.title());
        let on = ui.ctx().accesskit_node_builder(resp.id, |n| {
            n.set_role(egui::accesskit::Role::Terminal);
            n.set_label(label);
            n.set_read_only();
        });
        if on.is_none() {
            return;
        }
        let p = self.lock();
        let s = p.screen();
        let (row, col) = s.cursor_position();
        let mut text = String::new();
        let mut cursor = 0;
        for (i, line) in s.rows(0, self.size.1).enumerate() {
            if i > 0 {
                text.push('\n');
            }
            if i == row as usize {
                // Pad so the caret can sit after trailing spaces such as a prompt's.
                let pad = (col as usize).saturating_sub(line.chars().count());
                cursor = text.chars().count() + col as usize;
                text.push_str(&line);
                text.extend(std::iter::repeat_n(' ', pad));
            } else {
                text.push_str(&line);
            }
        }
        drop(p);
        let job = LayoutJob::single_section(text, TextFormat::simple(font, Color32::WHITE));
        let galley = ui.fonts_mut(|f| f.layout_job(job));
        egui::text_selection::accesskit_text::update_accesskit_for_text_widget(
            ui.ctx(),
            resp.id,
            Some(egui::text::CCursorRange::one(CCursor::new(cursor))),
            egui::emath::TSTransform::from_translation(inner.min.to_vec2()),
            &galley,
        );
    }
}

impl Drop for Terminal {
    fn drop(&mut self) {
        let _ = self.killer.kill();
    }
}

/// Lines from history and screen, skipping the first `skip`. Keeps the view where it was.
fn lines_from(s: &mut vt100::Screen, skip: usize) -> Vec<String> {
    let (rows, cols) = (s.size().0.get() as usize, s.size().1.get());
    let view = s.scrollback();
    let total = s.scrollback_len() + rows;
    let mut out = Vec::new();
    let mut line = skip.min(total);
    while line < total {
        let top = line.min(total - rows);
        s.set_scrollback(total - rows - top);
        out.extend(s.rows(0, cols).skip(line - top));
        line = top + rows;
    }
    s.set_scrollback(view);
    out
}

fn key_bytes(key: Key, m: Modifiers, app: bool) -> Option<Vec<u8>> {
    let modifier = 1 + m.shift as u8 + 2 * m.alt as u8 + 4 * m.ctrl as u8;
    let arrow = |c: char| {
        if modifier > 1 {
            format!("\x1b[1;{modifier}{c}")
        } else if app {
            format!("\x1bO{c}")
        } else {
            format!("\x1b[{c}")
        }
    };
    let tilde = |n: u8| if modifier > 1 { format!("\x1b[{n};{modifier}~") } else { format!("\x1b[{n}~") };
    let s = match key {
        Key::Enter => if m.alt { "\x1b\r".into() } else { "\r".to_string() },
        Key::Backspace => if m.ctrl { "\x17".into() } else if m.alt { "\x1b\x7f".into() } else { "\x7f".to_string() },
        Key::Tab => if m.shift { "\x1b[Z".into() } else { "\t".to_string() },
        Key::Escape => "\x1b".into(),
        Key::ArrowUp => arrow('A'),
        Key::ArrowDown => arrow('B'),
        Key::ArrowRight => arrow('C'),
        Key::ArrowLeft => arrow('D'),
        Key::Home => arrow('H'),
        Key::End => arrow('F'),
        Key::Insert => tilde(2),
        Key::Delete => tilde(3),
        Key::PageUp => tilde(5),
        Key::PageDown => tilde(6),
        Key::F1 => "\x1bOP".into(),
        Key::F2 => "\x1bOQ".into(),
        Key::F3 => "\x1bOR".into(),
        Key::F4 => "\x1bOS".into(),
        Key::F5 => tilde(15),
        Key::F6 => tilde(17),
        Key::F7 => tilde(18),
        Key::F8 => tilde(19),
        Key::F9 => tilde(20),
        Key::F10 => tilde(21),
        Key::F11 => tilde(23),
        Key::F12 => tilde(24),
        k if m.ctrl && !m.alt => {
            let name = k.name();
            let c = match k {
                Key::Space => 0,
                Key::OpenBracket => 0x1b,
                Key::Backslash => 0x1c,
                Key::CloseBracket => 0x1d,
                Key::Slash | Key::Minus => 0x1f,
                _ if name.len() == 1 && name.as_bytes()[0].is_ascii_uppercase() => name.as_bytes()[0] - b'@',
                _ => return None,
            };
            return Some(vec![c]);
        }
        _ => return None,
    };
    Some(s.into_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys() {
        let ctrl = Modifiers { ctrl: true, command: true, ..Default::default() };
        assert_eq!(key_bytes(Key::R, ctrl, false).unwrap(), b"\x12");
        assert_eq!(key_bytes(Key::ArrowUp, Modifiers::NONE, true).unwrap(), b"\x1bOA");
        assert_eq!(key_bytes(Key::ArrowLeft, ctrl, false).unwrap(), b"\x1b[1;5D");
        assert_eq!(key_bytes(Key::A, Modifiers::NONE, false), None);
    }

    #[test]
    fn history_is_complete_and_view_is_kept() {
        let mut p = vt100::Parser::new(nz(4), nz(20), 100);
        for i in 0..11 {
            p.process(format!("line {i}\r\n").as_bytes());
        }
        p.screen_mut().set_scrollback(3);
        let l = lines_from(p.screen_mut(), 0);
        let want: Vec<String> = (0..11).map(|i| format!("line {i}")).collect();
        assert_eq!(l[..11], want);
        assert_eq!(p.screen().scrollback(), 3);
        assert_eq!(lines_from(p.screen_mut(), 9)[..2], want[9..]);
    }

    #[test]
    #[cfg(unix)]
    fn runs_a_shell_and_reports_new_output() {
        let ctx = egui::Context::default();
        let mut t = Terminal::new("/bin/sh", Path::new("/"), 1000, ctx.clone()).unwrap();
        let wait = |t: &mut Terminal, needle: &str| {
            for _ in 0..100 {
                std::thread::sleep(Duration::from_millis(50));
                if let Some(o) = t.take_new_output(&ctx).filter(|o| o.contains(needle)) {
                    return o;
                }
            }
            panic!("no {needle:?} in {:?}", t.all_text());
        };
        t.send(b"PS1='> '; seq 100 140; echo do''ne\r");
        let o = wait(&mut t, "done");
        assert!(o.contains("100") && o.contains("140"), "{o}");
        t.send(b"echo ag''ain\r");
        let o = wait(&mut t, "again");
        assert!(!o.contains("140"), "{o}");
        t.send(b"exit\r");
        std::thread::sleep(Duration::from_millis(400));
        assert!(t.has_exited());
    }

    #[test]
    #[cfg(windows)]
    fn runs_cmd() {
        let ctx = egui::Context::default();
        let t = Terminal::new("cmd.exe", Path::new("C:\\"), 1000, ctx).unwrap();
        t.send(b"echo ag^ain\r");
        for _ in 0..100 {
            std::thread::sleep(Duration::from_millis(100));
            if t.all_text().contains("\nagain") {
                assert!(!t.has_exited());
                return;
            }
        }
        panic!("exited: {}, output: {:?}", t.has_exited(), t.all_text());
    }
}
