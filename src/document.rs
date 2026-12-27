//! An open file and the editor widget that shows it.

use crate::ai::Ghost;
use crate::highlight::{self, Kind};
use crate::lang::Lang;
use crate::ops::{self, Sel};
use crate::pairs::{Pair, Typing};
use crate::settings::Editor as EditorSettings;
use crate::theme::Theme;
use egui::text::{CCursor, CCursorRange, CharIndex, LayoutJob, LayoutSection, TextFormat};
use egui::text_edit::TextEditState;
use egui::{Color32, EventFilter, FontFamily, FontId, Id, Margin, Pos2, Rect, ScrollArea, Shape, Stroke, TextBuffer, TextEdit, Ui, pos2, vec2};
use serde_json::{Value, json};
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

#[derive(Clone, Debug, PartialEq)]
pub struct Diag {
    pub start: (usize, usize),
    pub end: (usize, usize),
    /// 1 error, 2 warning, 3 information, 4 hint
    pub severity: u8,
    pub message: String,
    pub source: String,
}

impl Diag {
    pub fn parse(v: &Value) -> Diag {
        let p = |p: &Value| (p["line"].as_u64().unwrap_or(0) as usize, p["character"].as_u64().unwrap_or(0) as usize);
        Diag {
            start: p(&v["range"]["start"]),
            end: p(&v["range"]["end"]),
            severity: v["severity"].as_u64().unwrap_or(1).clamp(1, 4) as u8,
            message: v["message"].as_str().unwrap_or("").to_string(),
            source: v["source"].as_str().unwrap_or("").to_string(),
        }
    }
    pub fn kind(&self) -> &'static str {
        match self.severity {
            1 => "Error",
            2 => "Warning",
            3 => "Info",
            _ => "Hint",
        }
    }
}

#[derive(Default)]
struct JobCache {
    key: u64,
    job: LayoutJob,
}

pub struct Document {
    pub id: u64,
    pub path: Option<PathBuf>,
    pub title: String,
    pub text: String,
    pub lang: &'static Lang,
    pub version: u64,
    pub read_only: bool,
    pub sel: Sel,
    /// Closing brackets and quotes added while typing, valid for `pairs_version`.
    pairs: Vec<Pair>,
    pairs_version: u64,
    pub insert_spaces: bool,
    pub tab_size: usize,
    pub crlf: bool,
    bom: bool,
    encoding: &'static encoding_rs::Encoding,
    pub mtime: Option<SystemTime>,
    saved: u64,
    pub dirty: bool,
    /// Char and byte offset where each line starts.
    lines: Vec<(usize, usize)>,
    chars: usize,
    indexed: u64,
    set_sel: Option<(Sel, bool)>,
    /// Scroll to this char without moving the caret.
    pub reveal: Option<usize>,
    cache: JobCache,
    pub sent: u64,
}

fn hash(t: &str) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    t.hash(&mut h);
    h.finish()
}

pub struct EditorOut {
    pub changed: bool,
    pub focused: bool,
    /// Screen position of the caret.
    pub caret: Rect,
    /// Char under the mouse.
    pub hover: Option<usize>,
    pub ctrl_click: Option<usize>,
    pub page_rows: usize,
}

pub struct EditorArgs<'a> {
    pub theme: &'a Theme,
    pub cfg: &'a EditorSettings,
    pub matches: &'a [Sel],
    pub current_match: Option<usize>,
    pub diags: &'a [Diag],
    /// Suggested text, drawn at the caret.
    pub ghost: Option<&'a Ghost>,
}

const MAX_FILE: u64 = 50 << 20;
const MAX_HIGHLIGHT: usize = 1 << 20;

impl Document {
    pub fn new(id: u64, title: &str, text: String, cfg: &EditorSettings) -> Self {
        let mut d = Self {
            id,
            path: None,
            title: title.into(),
            saved: hash(&text),
            text,
            lang: Lang::plain(),
            version: 1,
            read_only: false,
            sel: (0, 0),
            insert_spaces: cfg.insert_spaces,
            pairs: vec![],
            pairs_version: 0,
            tab_size: cfg.tab_size,
            crlf: cfg!(windows),
            bom: false,
            encoding: encoding_rs::UTF_8,
            mtime: None,
            dirty: false,
            lines: vec![],
            chars: 0,
            indexed: 0,
            // New files start at the top; the widget would otherwise start at the end.
            set_sel: Some(((0, 0), false)),
            reveal: None,
            cache: JobCache::default(),
            sent: 0,
        };
        d.index();
        d
    }

    pub fn open(id: u64, path: &Path, cfg: &EditorSettings) -> Result<Self, String> {
        let mut d = Self::new(id, "", String::new(), cfg);
        d.path = Some(path.to_path_buf());
        d.title = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        d.reload()?;
        Ok(d)
    }

    /// Reads the file again, replacing the buffer (undo still works).
    pub fn reload(&mut self) -> Result<(), String> {
        let path = self.path.clone().ok_or("no file")?;
        let meta = std::fs::metadata(&path).map_err(|e| e.to_string())?;
        if meta.len() > MAX_FILE {
            return Err("files over 50 MB are not supported".into());
        }
        let bytes = std::fs::read(&path).map_err(|e| e.to_string())?;
        if bytes[..bytes.len().min(8000)].contains(&0) {
            return Err("this looks like a binary file".into());
        }
        let raw = bytes.strip_prefix(b"\xEF\xBB\xBF");
        self.bom = raw.is_some();
        let raw = raw.unwrap_or(&bytes);
        let text = match std::str::from_utf8(raw) {
            Ok(t) => {
                self.encoding = encoding_rs::UTF_8;
                t.to_string()
            }
            Err(_) => {
                // Keep old single-byte files as they are instead of damaging them.
                self.encoding = encoding_rs::WINDOWS_1252;
                encoding_rs::WINDOWS_1252.decode_without_bom_handling(raw).0.into_owned()
            }
        };
        self.crlf = if text.contains('\n') { text.contains("\r\n") } else { cfg!(windows) };
        self.text = text.replace("\r\n", "\n");
        self.saved = hash(&self.text);
        self.mtime = meta.modified().ok();
        self.lang = Lang::for_path(&path, self.text.lines().next().unwrap_or(""));
        if let Some((spaces, size)) = ops::detect_indent(&self.text) {
            self.insert_spaces = spaces;
            if spaces {
                self.tab_size = size;
            }
        }
        self.touch();
        Ok(())
    }

    pub fn save(&mut self) -> Result<(), String> {
        let path = self.path.clone().ok_or("no file")?;
        let text = if self.crlf { self.text.replace('\n', "\r\n") } else { self.text.clone() };
        let (body, _, lossy) = self.encoding.encode(&text);
        let mut out = if self.bom { b"\xEF\xBB\xBF".to_vec() } else { vec![] };
        if lossy {
            // The new text doesn't fit the old encoding, so the file becomes UTF-8.
            self.encoding = encoding_rs::UTF_8;
            out.extend_from_slice(text.as_bytes());
        } else {
            out.extend_from_slice(&body);
        }
        std::fs::write(&path, out).map_err(|e| e.to_string())?;
        self.mtime = std::fs::metadata(&path).and_then(|m| m.modified()).ok();
        self.saved = hash(&self.text);
        self.dirty = false;
        self.title = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        self.lang = Lang::for_path(&path, self.text.lines().next().unwrap_or(""));
        Ok(())
    }

    pub fn encoding_name(&self) -> &'static str {
        self.encoding.name()
    }

    pub fn changed_on_disk(&self) -> bool {
        let Some(p) = &self.path else { return false };
        self.mtime.is_some() && std::fs::metadata(p).and_then(|m| m.modified()).is_ok_and(|m| Some(m) != self.mtime)
    }

    pub fn widget_id(&self) -> Id {
        Id::unique(("editor", self.id))
    }

    pub fn indent_unit(&self) -> String {
        if self.insert_spaces { " ".repeat(self.tab_size) } else { "\t".into() }
    }

    fn touch(&mut self) {
        self.version += 1;
        self.dirty = !self.read_only && hash(&self.text) != self.saved;
        self.index();
    }

    fn index(&mut self) {
        if self.indexed == self.version {
            return;
        }
        self.lines = vec![(0, 0)];
        let mut n = 0;
        for (b, c) in self.text.char_indices() {
            n += 1;
            if c == '\n' {
                self.lines.push((n, b + 1));
            }
        }
        self.chars = n;
        self.indexed = self.version;
        self.sel = (self.sel.0.min(n), self.sel.1.min(n));
    }

    pub fn line_count(&self) -> usize {
        self.lines.len()
    }

    pub fn line_of(&self, ch: usize) -> usize {
        self.lines.partition_point(|l| l.0 <= ch) - 1
    }

    pub fn line_text(&self, line: usize) -> &str {
        let Some(&(_, b)) = self.lines.get(line) else { return "" };
        let end = self.lines.get(line + 1).map_or(self.text.len(), |l| l.1 - 1);
        &self.text[b..end]
    }

    /// Line and column, both from zero, in chars.
    pub fn line_col(&self, ch: usize) -> (usize, usize) {
        let l = self.line_of(ch);
        (l, ch - self.lines[l].0)
    }

    pub fn char_at(&self, line: usize, col: usize) -> usize {
        match self.lines.get(line) {
            Some(l) => l.0 + col.min(self.line_text(line).chars().count()),
            None => self.chars,
        }
    }

    pub fn byte(&self, ch: usize) -> usize {
        let l = self.line_of(ch.min(self.chars));
        let (c0, b0) = self.lines[l];
        self.text[b0..].char_indices().nth(ch.min(self.chars) - c0).map_or(self.text.len(), |(i, _)| b0 + i)
    }

    pub fn slice(&self, sel: Sel) -> &str {
        &self.text[self.byte(sel.0.min(sel.1))..self.byte(sel.0.max(sel.1))]
    }

    // LSP columns count UTF-16 units.
    pub fn to_lsp(&self, ch: usize) -> Value {
        let (l, c) = self.line_col(ch.min(self.chars));
        let u: usize = self.line_text(l).chars().take(c).map(char::len_utf16).sum();
        json!({ "line": l, "character": u })
    }

    pub fn from_lsp(&self, line: usize, unit: usize) -> usize {
        let mut u = 0;
        let col = self.line_text(line).chars().take_while(|c| { let ok = u < unit; u += c.len_utf16(); ok }).count();
        self.char_at(line, col)
    }

    pub fn lsp_range(&self, r: &Value) -> Sel {
        let p = |v: &Value| self.from_lsp(v["line"].as_u64().unwrap_or(0) as usize, v["character"].as_u64().unwrap_or(0) as usize);
        (p(&r["start"]), p(&r["end"]))
    }

    /// Start of the identifier that ends at `ch`.
    pub fn word_start(&self, ch: usize) -> usize {
        let (l, c) = self.line_col(ch);
        let before: Vec<char> = self.line_text(l).chars().take(c).collect();
        ch - before.iter().rev().take_while(|c| c.is_alphanumeric() || **c == '_' || **c == '$').count()
    }

    pub fn word_at(&self, ch: usize) -> Sel {
        let s = self.word_start(ch);
        let (l, c) = self.line_col(ch);
        let n = self.line_text(l).chars().skip(c).take_while(|c| c.is_alphanumeric() || *c == '_' || *c == '$').count();
        (s, ch + n)
    }

    /// Moves the caret. `focus` also puts the keyboard in the editor.
    pub fn select(&mut self, sel: Sel, focus: bool) {
        self.sel = (sel.0.min(self.chars), sel.1.min(self.chars));
        self.set_sel = Some((self.sel, focus));
        self.reveal = Some(self.sel.1);
    }

    /// Replaces the text as one undoable step.
    pub fn set_text(&mut self, ctx: &egui::Context, text: String, sel: Sel) {
        if self.read_only {
            return;
        }
        let id = self.widget_id();
        let mut st = TextEditState::load(ctx, id).unwrap_or_default();
        let mut u = st.undoer();
        u.add_undo(&(range(self.sel), self.text.clone()));
        u.add_undo(&(range(sel), text.clone()));
        st.set_undoer(u);
        st.store(ctx, id);
        self.text = text;
        self.touch();
        self.select(sel, false);
    }

    /// Applies edits given as char ranges of the current text.
    pub fn apply_edits(&mut self, ctx: &egui::Context, mut edits: Vec<(Sel, String)>) {
        // Later edits first, so earlier offsets stay valid. Same-position inserts keep their order.
        edits.sort_by_key(|(r, _)| r.0);
        let mut text = self.text.clone();
        let mut sel = self.sel;
        for ((a, b), new) in edits.into_iter().rev() {
            let n = new.chars().count();
            text.replace_range(self.byte(a)..self.byte(b), &new);
            for s in [&mut sel.0, &mut sel.1] {
                if *s >= b && (a, b) != (*s, *s) {
                    *s = *s + n - (b - a);
                } else if *s > a {
                    *s = (*s).min(a + n);
                }
            }
        }
        if text != self.text {
            self.set_text(ctx, text, sel);
        }
    }

    pub fn undo(&mut self, ctx: &egui::Context, redo: bool) -> bool {
        let id = self.widget_id();
        let Some(mut st) = TextEditState::load(ctx, id).filter(|_| !self.read_only) else { return false };
        let mut u = st.undoer();
        let now = (range(self.sel), self.text.clone());
        let hit = if redo { u.redo(&now) } else { u.undo(&now) }.cloned();
        let Some((r, t)) = hit else { return false };
        st.set_undoer(u);
        st.store(ctx, id);
        self.text = t;
        self.touch();
        self.select((r.secondary.index.0, r.primary.index.0), false);
        true
    }

    fn layout(cache: &mut JobCache, text: &str, lang: &Lang, theme: &Theme, cfg: &EditorSettings) -> LayoutJob {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        text.hash(&mut h);
        (lang.id, theme.bg, theme.text, cfg.font_size.to_bits()).hash(&mut h);
        let key = h.finish();
        if cache.key != key {
            let font = FontId::new(cfg.font_size, FontFamily::Monospace);
            let line = Some((cfg.font_size * 1.5).round());
            let spans = if text.len() > MAX_HIGHLIGHT { vec![(0..text.len(), Kind::Text)] } else { highlight::highlight(text, lang) };
            let mut job = LayoutJob { text: text.to_owned(), keep_trailing_whitespace: true, ..Default::default() };
            for (r, k) in spans {
                let mut f = TextFormat::simple(font.clone(), theme.code(k));
                f.line_height = line;
                f.valign = egui::Align::Center;
                job.sections.push(LayoutSection::new(egui::text::ByteIndex(r.start)..egui::text::ByteIndex(r.end), f));
            }
            if job.sections.is_empty() {
                let mut f = TextFormat::simple(font, theme.text);
                f.line_height = line;
                job.sections.push(LayoutSection::new(egui::text::ByteIndex(0)..egui::text::ByteIndex(0), f));
            }
            cache.job = job;
            cache.key = key;
        }
        cache.job.clone()
    }

    pub fn show(&mut self, ui: &mut Ui, a: EditorArgs) -> EditorOut {
        let id = self.widget_id();
        self.index();
        let line_h = (a.cfg.font_size * 1.5).round();
        let digits = self.line_count().to_string().len().max(3);
        let num_font = FontId::new(a.cfg.font_size * 0.88, FontFamily::Monospace);
        let digit_w = ui.fonts_mut(|f| f.glyph_width(&num_font, '0'));
        let gutter = if a.cfg.line_numbers { (digits as f32 * digit_w + 34.0).ceil() } else { 22.0 };

        let place = |ui: &Ui, sel: Sel| {
            let mut st = TextEditState::load(ui.ctx(), id).unwrap_or_default();
            st.cursor.set_char_range(Some(range(sel)));
            st.store(ui.ctx(), id);
        };
        // When the keyboard is elsewhere, it moves here only after this frame. Otherwise the
        // Enter or Space that brought us here would also be typed into the file.
        let mut arrive = None;
        if let Some((sel, focus)) = self.set_sel.take() {
            place(ui, sel);
            if focus && !ui.memory(|m| m.has_focus(id)) {
                arrive = Some(sel);
            }
        }

        let view = ui.available_rect_before_wrap();
        ui.painter().rect_filled(view, 0.0, a.theme.bg);
        let mut text = std::mem::take(&mut self.text);
        let mut pairs = std::mem::take(&mut self.pairs);
        if self.pairs_version != self.version {
            pairs.clear();
        }
        let mut typing = Typing::new(&mut text, &mut pairs, self.lang, self.indent_unit());
        // Pasted, dictated or half-composed text goes in as it is.
        let (as_is, cut) = ui.input(|i| {
            use egui::{Event, ImeEvent, Key};
            let as_is = |e: &Event| matches!(e, Event::Paste(_) | Event::AccessKitActionRequest(_)) || matches!(e, Event::Ime(ImeEvent::Preedit { text, .. }) if !text.is_empty());
            let cut = |e: &Event| matches!(e, Event::Cut | Event::Ime(_) | Event::Key { key: Key::Backspace | Key::Delete, pressed: true, .. });
            (i.events.iter().any(as_is), i.events.iter().any(cut))
        });
        typing.auto_close = a.cfg.auto_close_pairs && !as_is && !self.read_only;
        typing.surround = !cut;
        let (lang, cache, wrap, read_only) = (self.lang, &mut self.cache, a.cfg.word_wrap, self.read_only);
        let original = read_only.then(|| typing.text.clone());
        let mut layouter = |ui: &Ui, buf: &dyn TextBuffer, width: f32| {
            let mut job = Self::layout(cache, buf.as_str(), lang, a.theme, a.cfg);
            job.wrap.max_width = if wrap { width } else { f32::INFINITY };
            ui.fonts_mut(|f| f.layout_job(job))
        };
        let reveal = self.reveal.take();
        let out = ScrollArea::new([!wrap, true])
            .id_salt(id)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let mut width = view.width();
                if !wrap {
                    width = width.max(layouter(ui, &typing, f32::INFINITY).size().x + gutter + 80.0);
                }
                ui.set_min_width(width);
                ui.set_max_width(width);
                let (under, hl) = (ui.painter().add(Shape::Noop), ui.painter().add(Shape::Noop));
                let o = ui
                    .horizontal_top(|ui| {
                        ui.spacing_mut().item_spacing.x = 0.0;
                        ui.add_space(gutter);
                        TextEdit::multiline(&mut typing)
                            .id(id)
                            .layouter(&mut layouter)
                            .frame(egui::Frame::NONE.inner_margin(Margin { left: 0, right: 12, top: 6, bottom: 6 }))
                            .desired_width(width - gutter)
                            .min_size(vec2(width - gutter, view.height()))
                            .event_filter(EventFilter { tab: !a.cfg.tab_moves_focus, horizontal_arrows: true, vertical_arrows: true, escape: true })
                            .show(ui)
                    })
                    .inner;
                if let Some(ch) = reveal {
                    let r = o.galley.pos_from_cursor(CCursor::new(ch)).translate(o.galley_pos.to_vec2());
                    let clip = ui.clip_rect();
                    let safe = Rect::from_min_max(clip.min + vec2(gutter, line_h * 2.0), clip.max - vec2(40.0, line_h * 3.0));
                    if !safe.contains(r.center()) {
                        let r = Rect::from_min_max(pos2(r.min.x - gutter - 20.0, r.min.y), r.max + vec2(40.0, 0.0));
                        ui.scroll_to_rect_animation(r, Some(egui::Align::Center), egui::style::ScrollAnimation::none());
                    }
                }
                (o, under, hl)
            });
        let wrapped = typing.wrapped;
        if let Some(t) = original {
            text = t;
        }
        self.text = text;
        let (o, under, hl) = out.inner;
        let changed = o.response.changed() && !read_only;
        if changed {
            self.touch();
        }
        if let Some(r) = o.state.cursor.char_range() {
            self.sel = (r.secondary.index.0.min(self.chars), r.primary.index.0.min(self.chars));
        }
        // Once the caret leaves a pair, its closing char is ordinary text.
        let (s, e) = self.sel;
        pairs.retain(|p| p.0 < s.min(e) && s.max(e) <= p.1);
        self.pairs = pairs;
        self.pairs_version = self.version;
        if let Some(sel) = wrapped {
            self.select(sel, false);
            ui.ctx().request_repaint();
        }
        if let Some(sel) = arrive {
            place(ui, sel);
            self.sel = sel;
            ui.memory_mut(|m| m.request_focus(id));
            ui.ctx().request_repaint();
        }
        let focused = ui.memory(|m| m.has_focus(id));
        let label = format!("{}{}", self.title, if read_only { ", read only" } else { "" });
        ui.ctx().accesskit_node_builder(id, |n| {
            n.set_label(label);
            if read_only {
                n.set_read_only();
            }
        });

        // Decorations, for visible rows only.
        let g = &o.galley;
        let origin = o.galley_pos;
        let clip = out.inner_rect;
        let painter = ui.painter_at(clip);
        let first = g.rows.partition_point(|r| origin.y + r.pos.y + r.size.y < clip.top());
        let last = g.rows.partition_point(|r| origin.y + r.pos.y < clip.bottom());
        let from = g.cursor_from_pos(clip.min - origin).index.0;
        let to = g.cursor_from_pos(clip.max - origin).index.0;
        // A freshly typed char can make the galley and the text differ for one frame.
        let same = g.job.text.len() == self.text.len();
        let caret_ch = self.sel.1;
        let caret = g.pos_from_cursor(CCursor::new(caret_ch)).translate(origin.to_vec2());
        let mut shapes = vec![];
        if self.sel.0 == self.sel.1 {
            shapes.push(Shape::rect_filled(Rect::from_x_y_ranges(clip.x_range(), caret.y_range()), 0.0, a.theme.line));
        }
        painter.set(under, Shape::Vec(shapes));
        let mut shapes = vec![];
        if same {
            let i0 = a.matches.partition_point(|m| m.1 < from);
            for (i, m) in a.matches.iter().enumerate().skip(i0).take_while(|(_, m)| m.0 <= to) {
                let now = a.current_match == Some(i);
                for r in rects(g, *m) {
                    let r = r.translate(origin.to_vec2());
                    shapes.push(Shape::rect_filled(r, 2.0, if now { a.theme.find_current } else { a.theme.find }));
                    if now {
                        shapes.push(Shape::rect_stroke(r, 2.0, Stroke::new(1.5, a.theme.accent), egui::StrokeKind::Outside));
                    }
                }
            }
            if self.sel.0 == self.sel.1
                && let Some((x, y)) = self.bracket_pair(caret_ch)
            {
                for b in [x, y] {
                    for r in rects(g, (b, b + 1)) {
                        shapes.push(Shape::rect_stroke(r.translate(origin.to_vec2()), 2.0, Stroke::new(1.0, a.theme.weak), egui::StrokeKind::Inside));
                    }
                }
            }
        }
        painter.set(hl, Shape::Vec(shapes));

        let mut marks: Vec<(usize, u8)> = vec![];
        for d in a.diags {
            let (s, e) = (self.from_lsp(d.start.0, d.start.1), self.from_lsp(d.end.0, d.end.1));
            if e < from || s > to || !same {
                continue;
            }
            marks.push((d.start.0, d.severity));
            if d.severity == 4 {
                continue; // hints get a gutter mark only
            }
            for r in rects(g, (s, e.max(s + 1))) {
                let r = r.translate(origin.to_vec2());
                squiggle(&painter, r.left(), r.right().max(r.left() + 6.0), r.bottom() - 3.0, a.theme.severity(d.severity));
            }
        }

        if let Some(ghost) = a.ghost.filter(|g| same && !read_only && g.fits(self)) {
            self.draw_ghost(&painter, &ghost.text, caret, origin.x, &a);
        }

        // The gutter stays put when scrolling sideways.
        let strip = Rect::from_min_max(clip.min, pos2(clip.left() + gutter - 8.0, clip.bottom()));
        painter.rect_filled(strip, 0.0, a.theme.bg);
        let mut line = g.rows[..first].iter().filter(|r| r.ends_with_newline).count();
        let mut starts = first == 0 || g.rows[first - 1].ends_with_newline;
        let caret_line = self.line_of(caret_ch);
        for r in &g.rows[first..last] {
            let y = origin.y + r.pos.y + r.size.y / 2.0;
            if starts {
                let on = line == caret_line;
                if a.cfg.line_numbers {
                    let col = if on { a.theme.text } else { a.theme.weak };
                    painter.text(pos2(strip.right() - 8.0, y), egui::Align2::RIGHT_CENTER, line + 1, num_font.clone(), col);
                }
                if let Some(sev) = marks.iter().filter(|m| m.0 == line).map(|m| m.1).min() {
                    severity_mark(&painter, pos2(strip.left() + 10.0, y), sev, a.theme);
                }
            }
            starts = r.ends_with_newline;
            if starts {
                line += 1;
            }
        }
        if focused {
            painter.rect_stroke(clip, 0.0, (2.0, a.theme.accent), egui::StrokeKind::Inside);
        }

        let pointer = ui.input(|i| i.pointer.hover_pos()).filter(|p| clip.contains(*p) && p.x > strip.right() && o.response.contains_pointer());
        let hover = pointer.and_then(|p| {
            let v = p - origin;
            let row = g.rows.get(g.rows.partition_point(|r| r.pos.y + r.size.y < v.y))?;
            (v.x < row.pos.x + row.size.x).then(|| g.cursor_from_pos(v).index.0)
        });
        let ctrl_click = hover.filter(|_| o.response.clicked() && ui.input(|i| i.modifiers.command));
        EditorOut { changed, focused, caret, hover, ctrl_click, page_rows: ((clip.height() / line_h) as usize).max(2) - 1 }
    }

    /// At the end of a line the suggestion starts right at the caret. Lines that would cover
    /// code go in a box, which in the middle of a line shows how that line would end up.
    fn draw_ghost(&self, p: &egui::Painter, ghost: &str, caret: Rect, left: f32, a: &EditorArgs) {
        const ROWS: usize = 12;
        let t = a.theme;
        let mut plain = TextFormat::simple(FontId::new(a.cfg.font_size, FontFamily::Monospace), t.weak);
        plain.line_height = Some((a.cfg.font_size * 1.5).round());
        plain.valign = egui::Align::Center;
        // Italic, so that color isn't the only difference from the text of the file.
        let new = TextFormat { italics: true, ..plain.clone() };
        let at = self.byte(self.sel.1);
        let mut job = LayoutJob::default();
        job.wrap.max_width = f32::INFINITY;
        let mut lines = ghost.split('\n').peekable();
        if self.text[at..].is_empty() || self.text[at..].starts_with('\n') {
            let first = LayoutJob::single_section(lines.next().unwrap_or("").to_string(), new.clone());
            p.galley(caret.left_top(), p.layout_job(first), t.weak);
        } else {
            let line = self.line_of(self.sel.1);
            job.append(&self.text[self.lines[line].1..at], 0.0, TextFormat { color: t.text, ..plain.clone() });
        }
        if lines.peek().is_none() {
            return;
        }
        let rows: Vec<&str> = lines.collect();
        job.append(&rows[..rows.len().min(ROWS)].join("\n"), 0.0, new);
        if rows.len() > ROWS {
            job.append(&format!("\n… {} more lines", rows.len() - ROWS), 0.0, plain);
        }
        let g = p.layout_job(job);
        let size = g.size() + vec2(16.0, 8.0);
        let clip = p.clip_rect();
        let above = caret.bottom() + size.y > clip.bottom() && caret.top() - size.y > clip.top();
        let y = if above { caret.top() - size.y - 2.0 } else { caret.bottom() + 2.0 };
        let r = Rect::from_min_size(pos2(left - 8.0, y), size);
        p.rect(r, 3.0, t.panel, Stroke::new(1.0, t.border), egui::StrokeKind::Inside);
        p.galley(r.min + vec2(8.0, 4.0), g, t.weak);
    }

    /// The bracket next to the caret and its partner.
    fn bracket_pair(&self, caret: usize) -> Option<Sel> {
        const P: [(char, char); 3] = [('(', ')'), ('[', ']'), ('{', '}')];
        let b = self.byte(caret);
        let before = self.text[..b].chars().next_back().map(|c| (c, caret.wrapping_sub(1), b - c.len_utf8()));
        let after = self.text[b..].chars().next().map(|c| (c, caret, b));
        let (c, at, byte) = [before, after].into_iter().flatten().find(|(c, ..)| P.iter().any(|p| p.0 == *c || p.1 == *c))?;
        let (open, close) = *P.iter().find(|p| p.0 == c || p.1 == c)?;
        let mut depth = 0;
        let mut step = |x: char| {
            depth += (x == open) as i32 - (x == close) as i32;
            depth == 0
        };
        const FAR: usize = 20_000;
        if c == open {
            self.text[byte..].chars().take(FAR).position(&mut step).map(|n| (at, at + n))
        } else {
            self.text[..byte + 1].chars().rev().take(FAR).position(&mut step).map(|n| (at - n, at))
        }
    }
}

fn range(s: Sel) -> CCursorRange {
    CCursorRange { primary: CCursor::new(s.1), secondary: CCursor::new(s.0), h_pos: None }
}

/// Rectangles covering a char range, one per visual row.
fn rects(g: &Arc<egui::Galley>, (a, b): Sel) -> Vec<Rect> {
    let (s, e) = (g.layout_from_cursor(CCursor { index: CharIndex(a), prefer_next_row: true }), g.layout_from_cursor(CCursor::new(b)));
    (s.row..=e.row.min(s.row + 200))
        .filter_map(|r| {
            let row = g.rows.get(r)?;
            let x0 = if r == s.row { row.x_offset(s.column) } else { 0.0 };
            let x1 = if r == e.row { row.x_offset(e.column) } else { row.size.x + 4.0 };
            Some(Rect::from_min_max(row.pos + vec2(x0, 0.0), row.pos + vec2(x1, row.size.y)))
        })
        .collect()
}

fn squiggle(p: &egui::Painter, x0: f32, x1: f32, y: f32, col: Color32) {
    let n = ((x1 - x0) / 3.0).ceil().min(600.0) as usize;
    let pts = (0..=n).map(|i| pos2((x0 + i as f32 * 3.0).min(x1), y + if i % 2 == 0 { 1.5 } else { -1.0 })).collect();
    p.add(Shape::line(pts, Stroke::new(1.5, col)));
}

/// Errors are discs, warnings triangles, the rest rings, so color isn't the only clue.
pub fn severity_mark(p: &egui::Painter, at: Pos2, sev: u8, t: &Theme) {
    let col = t.severity(sev);
    match sev {
        1 => {
            p.circle_filled(at, 4.5, col);
        }
        2 => {
            p.add(Shape::convex_polygon(vec![at + vec2(0.0, -5.0), at + vec2(5.0, 4.0), at + vec2(-5.0, 4.0)], col, Stroke::NONE));
        }
        _ => {
            p.circle_stroke(at, 4.0, (1.5, col));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn doc(t: &str) -> Document {
        Document::new(1, "t", t.into(), &EditorSettings::default())
    }

    #[test]
    fn lsp_columns_are_utf16() {
        let d = doc("a😀b\nç");
        assert_eq!(d.to_lsp(2), json!({ "line": 0, "character": 3 }));
        assert_eq!(d.from_lsp(0, 3), 2);
        assert_eq!(d.from_lsp(1, 99), 5);
        assert_eq!(d.from_lsp(99, 0), 5);
        assert_eq!(d.byte(2), 5);
        assert_eq!(d.word_at(4), (4, 5));
    }

    #[test]
    fn edits_move_the_caret_and_undo_as_one_step() {
        let ctx = egui::Context::default();
        let mut d = doc("let a = a;");
        d.sel = (9, 9);
        d.apply_edits(&ctx, vec![((4, 5), "longer".into()), ((8, 9), "longer".into())]);
        assert_eq!(d.text, "let longer = longer;");
        assert_eq!(d.sel, (19, 19));
        assert!(d.dirty);
        assert!(d.undo(&ctx, false));
        assert_eq!(d.text, "let a = a;");
        assert!(!d.dirty);
        assert!(d.undo(&ctx, true));
        assert_eq!(d.text, "let longer = longer;");
    }

    #[test]
    fn saving_keeps_line_endings_and_encoding() {
        let p = std::env::temp_dir().join(format!("farol-doc-{}.txt", std::process::id()));
        std::fs::write(&p, b"caf\xE9\r\nx\r\n").unwrap();
        let mut d = Document::open(1, &p, &EditorSettings::default()).unwrap();
        assert_eq!(d.text, "café\nx\n");
        d.text.push('y');
        d.save().unwrap();
        assert_eq!(std::fs::read(&p).unwrap(), b"caf\xE9\r\nx\r\ny");
        d.text.push('漢');
        d.save().unwrap();
        assert_eq!(std::fs::read(&p).unwrap(), "café\r\nx\r\ny漢".as_bytes());
        std::fs::write(&p, b"\0\x01").unwrap();
        assert!(d.reload().is_err());
        std::fs::remove_file(&p).unwrap();
    }

    #[test]
    fn brackets() {
        let d = doc("f(é[1], {2})");
        assert_eq!(d.bracket_pair(2), Some((1, 11)));
        assert_eq!(d.bracket_pair(12), Some((1, 11)));
        assert_eq!(doc("(").bracket_pair(1), None);
    }
}
