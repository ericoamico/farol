//! Application state and behavior. What it looks like is in `ui.rs`.

use crate::ai;
use crate::commands::{Cmd, Combo, Keymap};
use crate::document::{Diag, Document, EditorOut};
use crate::list::ListState;
use crate::lsp::{self, Ask, Event as LspEvent, Lsp, Status};
use crate::ops;
use crate::search::{self, Found, Place, Query};
use crate::servers;
use crate::settings::{self, Session, Settings, ThemeName};
use crate::terminal::{self, Terminal};
use crate::theme::Theme;
use egui::{Context, Event, FontData, FontDefinitions, FontFamily, FontId, Id, Key, TextStyle};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Dock {
    Terminal,
    Problems,
    Search,
    References,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SettingsTab {
    General,
    Servers,
    Ai,
    Shortcuts,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Focus {
    Editor,
    Files,
    Dock,
    Find,
    SearchBox,
    Menu,
    Settings,
}

pub enum AppEvent {
    Found(Found),
    Files(PathBuf, Vec<PathBuf>),
    PickedFiles(Vec<PathBuf>),
    PickedFolder(PathBuf),
    PickedSave(u64, PathBuf),
    Ai(ai::Reply),
}

#[derive(Clone)]
pub enum AfterClose {
    Nothing,
    Quit,
    OpenFolder(PathBuf),
}

pub enum Modal {
    Unsaved { docs: Vec<u64>, then: AfterClose },
    Overwrite { doc: u64 },
    Prompt { title: &'static str, label: &'static str, value: String, action: PromptAction, error: Option<String>, fresh: bool },
    Delete(PathBuf),
}

#[derive(Clone)]
pub enum PromptAction {
    GoToLine,
    Rename,
    NewFile(PathBuf),
    NewFolder(PathBuf),
    RenamePath(PathBuf),
}

pub struct PickItem {
    pub label: String,
    pub detail: String,
    pub action: PickAction,
}

#[derive(Clone)]
pub enum PickAction {
    Cmd(Cmd),
    File(PathBuf),
    Goto(usize),
}

pub struct Picker {
    pub title: &'static str,
    pub query: String,
    pub items: Vec<PickItem>,
    pub shown: Vec<usize>,
    pub list: ListState,
    pub loading: bool,
    pub fresh: bool,
}

impl Picker {
    fn new(title: &'static str, items: Vec<PickItem>, loading: bool) -> Self {
        let mut p = Self { title, query: String::new(), items, shown: vec![], list: ListState::default(), loading, fresh: true };
        p.filter();
        p
    }
    pub fn filter(&mut self) {
        let mut scored: Vec<(i32, usize)> = self
            .items
            .iter()
            .enumerate()
            .filter_map(|(i, it)| search::fuzzy(&self.query, &it.label).map(|s| (s, i)))
            .collect();
        if !self.query.is_empty() {
            scored.sort_by_key(|(s, i)| (-s, *i));
        }
        self.shown = scored.into_iter().map(|(_, i)| i).take(500).collect();
        self.list.select(0);
    }
}

#[derive(Default)]
pub struct FindBar {
    pub open: bool,
    pub replacing: bool,
    pub query: Query,
    pub replace: String,
    pub matches: Vec<(usize, usize)>,
    pub current: Option<usize>,
    pub error: Option<String>,
    origin: usize,
    done: Option<(u64, u64, Query)>,
}

#[derive(Default)]
pub struct SearchPanel {
    pub query: Query,
    pub include: String,
    pub results: Vec<Place>,
    pub list: ListState,
    pub status: String,
    pub running: bool,
    pub generation: Arc<AtomicU64>,
}

pub struct CompletionItem {
    pub label: String,
    pub detail: String,
    pub kind: &'static str,
    /// Tells equal items apart, and stays the same when the server sends the list again.
    pub nth: usize,
    filter: String,
    raw: Value,
}

impl CompletionItem {
    /// What a screen reader says.
    pub fn spoken(&self) -> String {
        format!("{}, {}{}{}", self.label, self.kind, if self.detail.is_empty() { "" } else { ", " }, self.detail)
    }

    fn same(&self, o: &Self) -> bool {
        (&self.label, &self.detail, self.kind, self.nth) == (&o.label, &o.detail, o.kind, o.nth)
    }
}

pub struct Completion {
    pub items: Vec<CompletionItem>,
    pub shown: Vec<usize>,
    pub selected: usize,
    /// Screen readers are on the list: it was asked for, or an arrow key was used. A list that
    /// opened by itself is only announced, so they keep following what is typed.
    pub entered: bool,
    start: usize,
    asked_at: usize,
    incomplete: bool,
}

pub struct HoverBox {
    pub text: String,
    /// Shown at the caret when asked by keyboard, otherwise at the mouse.
    pub at_caret: bool,
    pub ch: usize,
}

pub struct MouseHover {
    pub word: (usize, usize),
    pub since: Instant,
    pub asked: bool,
}

pub struct TreeRow {
    pub path: PathBuf,
    pub name: String,
    pub dir: bool,
    pub level: usize,
}

#[derive(Default)]
pub struct Tree {
    pub expanded: HashSet<PathBuf>,
    pub rows: Vec<TreeRow>,
    pub list: ListState,
    pub stale: bool,
}

#[derive(Clone, Copy, PartialEq)]
pub enum PopupKey {
    Up,
    Down,
    PageUp,
    PageDown,
    Accept,
    Cancel,
}

pub struct App {
    pub ctx: Context,
    pub settings: Settings,
    pub settings_error: Option<String>,
    pub keymap: Keymap,
    pub theme: Theme,
    pub docs: Vec<Document>,
    pub active: usize,
    next_id: u64,
    pub folder: Option<PathBuf>,
    pub session: Session,
    pub tree: Tree,
    pub open_list: ListState,
    pub sidebar: bool,
    pub dock: Option<Dock>,
    pub settings_page: Option<SettingsTab>,
    pub terminals: Vec<Terminal>,
    pub term_active: usize,
    pub find: FindBar,
    pub search: SearchPanel,
    pub refs: Vec<Place>,
    pub refs_list: ListState,
    pub problems_list: ListState,
    pub picker: Option<Picker>,
    pub modal: Option<Modal>,
    pub completion: Option<Completion>,
    pub hover: Option<HoverBox>,
    pub mouse_hover: Option<MouseHover>,
    pub lsp: Lsp,
    pub ai: ai::State,
    pub diags: HashMap<PathBuf, Vec<Diag>>,
    pub status: String,
    pub status_error: bool,
    pub announced: u64,
    pub capture: Option<Cmd>,
    pub shortcut_filter: String,
    pub focus: Option<Focus>,
    pub queue: Vec<Cmd>,
    pub popup_keys: Vec<PopupKey>,
    page: Option<(i32, bool)>,
    typed: Option<char>,
    lsp_seq: u64,
    back: Vec<(PathBuf, usize)>,
    forward: Vec<(PathBuf, usize)>,
    caret_line: (u64, usize),
    tx: Sender<AppEvent>,
    rx: Receiver<AppEvent>,
    pub may_quit: bool,
    fonts_for: Option<String>,
    was_focused: bool,
}

pub fn bold() -> FontFamily {
    FontFamily::Name("bold".into())
}

impl App {
    pub fn new(ctx: &Context, args: Vec<PathBuf>) -> Self {
        let (settings, settings_error) = Settings::load();
        let session = Session::load();
        let (tx, rx) = channel();
        let mut app = Self {
            ctx: ctx.clone(),
            keymap: Keymap::new(&settings.keybindings),
            theme: Theme::get(settings.theme),
            settings,
            settings_error: settings_error.clone(),
            docs: vec![],
            active: 0,
            next_id: 1,
            folder: None,
            session,
            tree: Tree::default(),
            open_list: ListState::default(),
            sidebar: true,
            dock: None,
            settings_page: None,
            terminals: vec![],
            term_active: 0,
            find: FindBar::default(),
            search: SearchPanel::default(),
            refs: vec![],
            refs_list: ListState::default(),
            problems_list: ListState::default(),
            picker: None,
            modal: None,
            completion: None,
            hover: None,
            mouse_hover: None,
            lsp: Lsp::new(ctx.clone()),
            ai: ai::State::new(),
            diags: HashMap::new(),
            status: String::new(),
            status_error: false,
            announced: 0,
            capture: None,
            shortcut_filter: String::new(),
            focus: None,
            queue: vec![],
            popup_keys: vec![],
            page: None,
            typed: None,
            lsp_seq: 0,
            back: vec![],
            forward: vec![],
            caret_line: (0, 0),
            tx,
            rx,
            may_quit: false,
            fonts_for: None,
            was_focused: true,
        };
        app.apply_settings();
        if let Some(e) = settings_error {
            app.fail(format!("settings.json has a mistake, so defaults are in use: {e}"));
        }
        if args.is_empty() {
            let (files, active) = (app.session.files.clone(), app.session.active.clone());
            if let Some(f) = app.session.folder.clone().filter(|f| f.is_dir()) {
                app.set_folder(f);
            }
            for f in files.iter().filter(|f| f.is_file()) {
                app.open(f, None);
            }
            if let Some(a) = active.filter(|a| a.is_file()) {
                app.open(&a, None);
            }
        }
        for a in args {
            let a = std::path::absolute(&a).unwrap_or(a);
            if a.is_dir() {
                app.set_folder(a);
            } else if a.exists() {
                app.open(&a, None);
            } else {
                // `farol new-file.ts` starts a file that is created on save.
                let i = app.add_doc(|id, cfg| Document::new(id, "", String::new(), cfg));
                let d = &mut app.docs[i];
                d.title = a.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                d.lang = crate::lang::Lang::for_path(&a, "");
                d.path = Some(a);
            }
        }
        if app.status.is_empty() {
            app.say("Ready. Press F1 for keyboard shortcuts.");
        }
        app.focus = Some(if app.docs.is_empty() { Focus::Files } else { Focus::Editor });
        app
    }

    // ------------------------------------------------------------ feedback

    /// Shows a message in the status bar, where screen readers announce it.
    pub fn say(&mut self, s: impl Into<String>) {
        self.status = s.into();
        self.status_error = false;
        self.announced += 1;
    }

    pub fn fail(&mut self, s: impl Into<String>) {
        self.say(s);
        self.status_error = true;
    }

    // ------------------------------------------------------------ settings

    pub fn apply_settings(&mut self) {
        self.keymap = Keymap::new(&self.settings.keybindings);
        self.theme = Theme::get(self.settings.theme);
        (self.ai.paused, self.ai.told) = (None, None);
        let ctx = self.ctx.clone();
        if self.fonts_for.as_ref() != Some(&self.settings.editor.font_family) {
            self.load_fonts();
        }
        ctx.set_theme(if self.theme.dark { egui::Theme::Dark } else { egui::Theme::Light });
        ctx.set_zoom_factor(self.settings.zoom);
        ctx.options_mut(|o| o.zoom_with_keyboard = false);
        let (visuals, motion) = (self.theme.visuals(), !self.settings.accessibility.reduce_motion);
        ctx.all_styles_mut(|s| {
            s.visuals = visuals.clone();
            s.visuals.text_cursor.blink = motion;
            s.animation_time = if motion { 0.08 } else { 0.0 };
            if !motion {
                s.scroll_animation = egui::style::ScrollAnimation::none();
            }
            for (t, f) in [
                (TextStyle::Body, FontId::proportional(15.0)),
                (TextStyle::Button, FontId::proportional(15.0)),
                (TextStyle::Small, FontId::proportional(13.0)),
                (TextStyle::Heading, FontId::new(21.0, bold())),
                (TextStyle::Monospace, FontId::monospace(14.0)),
            ] {
                s.text_styles.insert(t, f);
            }
            s.spacing.button_padding = egui::vec2(10.0, 5.0);
            s.spacing.item_spacing = egui::vec2(8.0, 6.0);
            s.spacing.interact_size.y = 28.0;
        });
    }

    fn load_fonts(&mut self) {
        let family = self.settings.editor.font_family.clone();
        let mut f = FontDefinitions::default();
        let fallback: Vec<String> = f.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();
        let mono_fallback: Vec<String> = f.families.get(&FontFamily::Monospace).cloned().unwrap_or_default();
        for (n, b) in [
            ("ui", &include_bytes!("../assets/fonts/AtkinsonHyperlegibleNext_400Regular.ttf")[..]),
            ("ui-bold", &include_bytes!("../assets/fonts/AtkinsonHyperlegibleNext_700Bold.ttf")[..]),
            ("code", &include_bytes!("../assets/fonts/AtkinsonHyperlegibleMono_400Regular.ttf")[..]),
        ] {
            f.font_data.insert(n.into(), Arc::new(FontData::from_static(b)));
        }
        let mut mono = vec!["code".to_string()];
        if !family.trim().is_empty() {
            let mut db = fontdb::Database::new();
            db.load_system_fonts();
            let q = fontdb::Query { families: &[fontdb::Family::Name(family.trim())], ..Default::default() };
            match db.query(&q).and_then(|id| db.with_face_data(id, |d, i| (d.to_vec(), i))) {
                Some((data, index)) => {
                    let mut fd = FontData::from_owned(data);
                    fd.index = index;
                    f.font_data.insert("user".into(), Arc::new(fd));
                    mono.insert(0, "user".into());
                }
                None => self.fail(format!("The font \"{family}\" is not installed, so the built-in one is used")),
            }
        }
        let with = |first: Vec<String>, rest: &[String]| first.into_iter().chain(rest.iter().cloned()).collect::<Vec<_>>();
        f.families.insert(FontFamily::Proportional, with(vec!["ui".into()], &fallback));
        f.families.insert(bold(), with(vec!["ui-bold".into()], &fallback));
        f.families.insert(FontFamily::Monospace, with(mono, &mono_fallback));
        self.ctx.set_fonts(f);
        self.fonts_for = Some(family);
    }

    /// Saves settings changed in the interface.
    pub fn store_settings(&mut self) {
        self.apply_settings();
        if self.settings_error.is_some() {
            return; // never overwrite a file the user is in the middle of fixing
        }
        if let Err(e) = self.settings.save() {
            return self.fail(format!("Could not save settings: {e}"));
        }
        let p = settings::settings_path();
        if let Some(d) = self.docs.iter_mut().find(|d| d.path.as_ref() == Some(&p) && !d.dirty) {
            let _ = d.reload();
        }
    }

    fn settings_file_saved(&mut self, text: &str) {
        match Settings::parse(text) {
            Ok(s) => {
                let servers = s.language_servers != self.settings.language_servers;
                self.settings = s;
                self.settings_error = None;
                self.apply_settings();
                if servers {
                    self.restart_servers(false);
                }
                self.say("Settings applied");
            }
            Err(e) => {
                self.settings_error = Some(e.clone());
                self.fail(format!("Settings not applied: {e}"));
            }
        }
    }

    // ------------------------------------------------------------ files

    fn add_doc(&mut self, f: impl FnOnce(u64, &settings::Editor) -> Document) -> usize {
        let d = f(self.next_id, &self.settings.editor);
        self.next_id += 1;
        self.docs.push(d);
        self.switch(self.docs.len() - 1);
        self.active
    }

    pub fn doc(&self) -> Option<&Document> {
        self.docs.get(self.active)
    }

    pub fn switch(&mut self, i: usize) {
        self.active = i;
        self.open_list.select(i);
        self.close_popups();
        self.settings_page = None;
        self.find.done = None;
        self.find.current = None;
    }

    pub fn close_popups(&mut self) {
        self.completion = None;
        self.hover = None;
        self.mouse_hover = None;
        self.ai.dismiss();
    }

    /// Opens a file, or shows it if it's already open. `at` is (line, column) from zero.
    pub fn open(&mut self, path: &Path, at: Option<(usize, usize)>) -> bool {
        let path = lsp::normalize(path);
        let i = match self.docs.iter().position(|d| d.path.as_ref() == Some(&path)) {
            Some(i) => {
                self.switch(i);
                i
            }
            None => match Document::open(self.next_id, &path, &self.settings.editor) {
                Ok(d) => {
                    let i = self.add_doc(|_, _| d);
                    self.lsp_attach(i);
                    i
                }
                Err(e) => {
                    self.fail(format!("Could not open {}: {e}", short(&path)));
                    return false;
                }
            },
        };
        let d = &mut self.docs[i];
        if let Some((l, c)) = at {
            let ch = d.char_at(l, c);
            d.select((ch, ch), false);
        }
        let msg = format!("{}, {}", d.title, d.lang.name);
        self.say(msg);
        self.focus = Some(Focus::Editor);
        true
    }

    /// Opens a place and remembers where we came from.
    pub fn jump(&mut self, path: &Path, line: usize, col: usize) {
        if let Some(here) = self.here() {
            self.back.push(here);
            self.forward.clear();
        }
        if self.open(path, Some((line, col))) {
            let text = self.docs[self.active].line_text(line).trim().to_string();
            let title = self.docs[self.active].title.clone();
            self.say(format!("{title}, line {}: {text}", line + 1));
        }
    }

    fn here(&self) -> Option<(PathBuf, usize)> {
        let d = self.doc()?;
        Some((d.path.clone()?, d.sel.1))
    }

    fn travel(&mut self, forward: bool) {
        let to = if forward { self.forward.pop() } else { self.back.pop() };
        let Some((p, ch)) = to else {
            return self.say(if forward { "Nothing to go forward to" } else { "Nothing to go back to" });
        };
        if let Some(h) = self.here() {
            if forward { self.back.push(h) } else { self.forward.push(h) }
        }
        if self.open(&p, None) {
            self.docs[self.active].select((ch, ch), false);
        }
    }

    /// A tab with generated text, such as terminal output.
    pub fn show_text(&mut self, title: &str, text: String, at_end: bool) {
        if let Some(i) = self.docs.iter().position(|d| d.read_only && d.title == title) {
            self.docs.remove(i);
        }
        let i = self.add_doc(|id, cfg| Document::new(id, title, text, cfg));
        let d = &mut self.docs[i];
        d.read_only = true;
        let end = if at_end { d.char_at(d.line_count() - 1, 0) } else { 0 };
        d.select((end, end), true);
        self.focus = Some(Focus::Editor);
        self.say(format!("{title}. Read only. Press Escape to close."));
    }

    pub fn save(&mut self, i: usize, force: bool) -> bool {
        let Some(d) = self.docs.get_mut(i).filter(|d| !d.read_only) else { return true };
        if d.path.is_none() {
            self.ask_save_as(i);
            return false;
        }
        if !force && d.changed_on_disk() {
            self.modal = Some(Modal::Overwrite { doc: d.id });
            return false;
        }
        let before = d.lang.id;
        if let Err(e) = d.save() {
            let t = d.title.clone();
            self.fail(format!("Could not save {t}: {e}"));
            return false;
        }
        let (path, text, title, changed) = (d.path.clone().unwrap(), d.text.clone(), d.title.clone(), d.lang.id != before);
        self.say(format!("Saved {title}"));
        self.tree.stale = true;
        if path == settings::settings_path() {
            self.settings_file_saved(&text);
        }
        if changed {
            d_close(&mut self.lsp, &path);
        }
        self.lsp_attach(i);
        if let Some(key) = self.server_key(i) {
            self.lsp.did_save(&key, &path, &text);
        }
        true
    }

    fn ask_save_as(&mut self, i: usize) {
        let d = &self.docs[i];
        let (id, name) = (d.id, d.title.clone());
        let dir = d.path.as_ref().and_then(|p| p.parent().map(Path::to_path_buf)).or(self.folder.clone());
        self.dialog(move |dlg| {
            let dlg = dlg.set_title("Save as").set_file_name(name);
            let dlg = if let Some(d) = dir { dlg.set_directory(d) } else { dlg };
            dlg.save_file().map(|p| AppEvent::PickedSave(id, p))
        });
    }

    /// System dialogs run on their own thread so the window keeps responding.
    fn dialog(&self, f: impl FnOnce(rfd::FileDialog) -> Option<AppEvent> + Send + 'static) {
        let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
        std::thread::spawn(move || {
            if let Some(e) = f(rfd::FileDialog::new()) {
                let _ = tx.send(e);
                ctx.request_repaint();
            }
        });
    }

    pub fn close(&mut self, i: usize) {
        let Some(d) = self.docs.get(i) else { return };
        if d.dirty {
            self.modal = Some(Modal::Unsaved { docs: vec![d.id], then: AfterClose::Nothing });
        } else {
            self.drop_doc(d.id);
        }
    }

    pub fn drop_doc(&mut self, id: u64) {
        let Some(i) = self.docs.iter().position(|d| d.id == id) else { return };
        let d = self.docs.remove(i);
        if let Some(p) = &d.path {
            d_close(&mut self.lsp, p);
        }
        let next = if self.active > i { self.active - 1 } else { self.active }.min(self.docs.len().saturating_sub(1));
        self.switch(next);
        let now = self.doc().map(|d| format!(". Now in {}", d.title)).unwrap_or_default();
        self.say(format!("Closed {}{now}", d.title));
        self.focus = Some(if self.docs.is_empty() { Focus::Files } else { Focus::Editor });
    }

    fn unsaved(&self) -> Vec<u64> {
        self.docs.iter().filter(|d| d.dirty).map(|d| d.id).collect()
    }

    pub fn finish(&mut self, then: AfterClose) {
        match then {
            AfterClose::Nothing => {}
            AfterClose::Quit => {
                self.remember();
                self.may_quit = true;
                self.ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            AfterClose::OpenFolder(f) => {
                self.docs.clear();
                self.active = 0;
                self.set_folder(f);
                self.focus = Some(Focus::Files);
            }
        }
    }

    pub fn request_quit(&mut self) {
        let docs = self.unsaved();
        if docs.is_empty() {
            self.finish(AfterClose::Quit);
        } else {
            self.modal = Some(Modal::Unsaved { docs, then: AfterClose::Quit });
        }
    }

    pub fn request_folder(&mut self, f: PathBuf) {
        let docs = self.unsaved();
        if docs.is_empty() {
            self.finish(AfterClose::OpenFolder(f));
        } else {
            self.modal = Some(Modal::Unsaved { docs, then: AfterClose::OpenFolder(f) });
        }
    }

    fn remember(&mut self) {
        self.session.folder = self.folder.clone();
        self.session.files = self.docs.iter().filter_map(|d| d.path.clone()).collect();
        self.session.active = self.doc().and_then(|d| d.path.clone());
        self.session.save();
    }

    fn set_folder(&mut self, f: PathBuf) {
        self.session.recent_folders.retain(|r| r != &f);
        self.session.recent_folders.insert(0, f.clone());
        self.session.recent_folders.truncate(8);
        self.lsp.stop_all();
        self.diags.clear();
        self.search.results.clear();
        self.search.status.clear();
        self.search.generation.fetch_add(1, Ordering::Relaxed);
        self.refs.clear();
        self.tree = Tree { stale: true, ..Default::default() };
        self.folder = Some(f.clone());
        self.say(format!("Opened folder {}", short(&f)));
        self.remember();
    }

    pub fn refresh_tree(&mut self) {
        if !std::mem::take(&mut self.tree.stale) {
            return;
        }
        let keep = self.tree.rows.get(self.tree.list.selected).map(|r| r.path.clone());
        self.tree.rows.clear();
        if let Some(f) = self.folder.clone() {
            fill_tree(&mut self.tree.rows, &self.tree.expanded, &f, 0);
        }
        if let Some(i) = keep.and_then(|k| self.tree.rows.iter().position(|r| r.path == k)) {
            self.tree.list.selected = i;
        }
    }

    pub fn toggle_dir(&mut self, p: &Path) {
        if !self.tree.expanded.remove(p) {
            self.tree.expanded.insert(p.to_path_buf());
        }
        self.tree.stale = true;
    }

    /// Folder where a new file from the tree should go.
    pub fn tree_target(&self) -> Option<PathBuf> {
        match self.tree.rows.get(self.tree.list.selected) {
            Some(r) if r.dir => Some(r.path.clone()),
            Some(r) => r.path.parent().map(Path::to_path_buf),
            None => self.folder.clone(),
        }
    }

    pub fn prompt(&mut self, title: &'static str, label: &'static str, value: String, action: PromptAction) {
        self.modal = Some(Modal::Prompt { title, label, value, action, error: None, fresh: true });
    }

    /// Runs an answered prompt. An error keeps it open.
    pub fn answer(&mut self, action: PromptAction, value: &str) -> Result<(), String> {
        let value = value.trim();
        if value.is_empty() {
            return Err("Type something first".into());
        }
        let fresh = |p: PathBuf| if p.exists() { Err(format!("{} already exists", short(&p))) } else { Ok(p) };
        match action {
            PromptAction::GoToLine => {
                let mut it = value.split([':', ',']).map(|n| n.trim().parse::<usize>());
                let Some(Ok(line)) = it.next() else { return Err("Type a line number".into()) };
                let col = it.next().and_then(Result::ok).unwrap_or(1);
                if let Some(h) = self.here() {
                    self.back.push(h);
                }
                let i = self.active;
                if let Some(d) = self.docs.get_mut(i) {
                    let line = line.clamp(1, d.line_count());
                    let ch = d.char_at(line - 1, col.saturating_sub(1));
                    d.select((ch, ch), true);
                    let t = d.line_text(line - 1).trim().to_string();
                    self.say(format!("Line {line}: {t}"));
                }
                self.focus = Some(Focus::Editor);
            }
            PromptAction::Rename => {
                let Some((key, params)) = self.lsp_position("renameProvider", "rename symbols") else { return Ok(()) };
                let mut params = params;
                params["newName"] = json!(value);
                self.lsp.request(&key, "textDocument/rename", params, Ask::Rename);
                self.focus = Some(Focus::Editor);
            }
            PromptAction::NewFile(dir) => {
                let p = fresh(dir.join(value))?;
                if let Some(d) = p.parent() {
                    std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
                }
                std::fs::write(&p, "").map_err(|e| e.to_string())?;
                self.tree.expanded.insert(dir);
                self.tree.stale = true;
                self.open(&p, None);
            }
            PromptAction::NewFolder(dir) => {
                let p = fresh(dir.join(value))?;
                std::fs::create_dir_all(&p).map_err(|e| e.to_string())?;
                self.tree.expanded.insert(dir);
                self.tree.stale = true;
                self.say(format!("Created folder {value}"));
                self.focus = Some(Focus::Files);
            }
            PromptAction::RenamePath(old) => {
                let p = fresh(old.parent().unwrap_or(Path::new("")).join(value))?;
                std::fs::rename(&old, &p).map_err(|e| e.to_string())?;
                let mut again = vec![];
                for (i, d) in self.docs.iter_mut().enumerate() {
                    let Some(q) = d.path.clone().filter(|q| q.starts_with(&old)) else { continue };
                    let rest = q.strip_prefix(&old).unwrap_or(Path::new(""));
                    let new = if rest.as_os_str().is_empty() { p.clone() } else { p.join(rest) };
                    d_close(&mut self.lsp, &q);
                    d.title = new.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                    d.lang = crate::lang::Lang::for_path(&new, d.line_text(0));
                    d.path = Some(new);
                    again.push(i);
                }
                for i in again {
                    self.lsp_attach(i);
                }
                self.tree.stale = true;
                self.say(format!("Renamed to {value}"));
                self.focus = Some(Focus::Files);
            }
        }
        Ok(())
    }

    pub fn delete_path(&mut self, p: &Path) {
        match trash::delete(p) {
            Ok(()) => self.say(format!("Moved {} to the trash", short(p))),
            Err(e) => self.fail(format!("Could not delete {}: {e}", short(p))),
        }
        self.tree.stale = true;
        self.focus = Some(Focus::Files);
    }

    // ------------------------------------------------------------ language servers

    fn root_for(&self, p: &Path) -> PathBuf {
        match &self.folder {
            Some(f) if p.starts_with(f) => f.clone(),
            _ => p.parent().map(Path::to_path_buf).unwrap_or_default(),
        }
    }

    pub fn server_key(&self, i: usize) -> Option<lsp::Key> {
        let d = self.docs.get(i)?;
        let p = d.path.as_ref()?;
        let key = (servers::for_lang(d.lang.id)?.id, self.root_for(p));
        self.lsp.servers.contains_key(&key).then_some(key)
    }

    /// Starts (and if needed downloads) the right server for a document.
    fn lsp_attach(&mut self, i: usize) {
        let d = &self.docs[i];
        let Some(p) = d.path.clone().filter(|p| !d.read_only && p.exists()) else { return };
        let root = self.root_for(&p);
        if let Some(key) = self.lsp.ensure(d.lang.id, &root, &self.settings.language_servers) {
            let d = &mut self.docs[i];
            self.lsp.did_open(&key, &p, d.lang.id, d.version, &d.text);
            d.sent = d.version;
        }
    }

    pub fn restart_servers(&mut self, reinstall: bool) {
        let failed: Vec<_> = self.lsp.servers.values().filter(|s| matches!(s.status, Status::Failed(_))).map(|s| s.def).collect();
        self.lsp.stop_all();
        self.diags.clear();
        if reinstall {
            // A broken download is the likeliest reason for a server that won't start.
            for def in failed {
                servers::uninstall(def);
            }
        }
        for i in 0..self.docs.len() {
            self.lsp_attach(i);
        }
    }

    /// Sends pending edits, then returns the server and a position request for the caret.
    fn lsp_position(&mut self, capability: &str, what: &str) -> Option<(lsp::Key, Value)> {
        let i = self.active;
        let ch = self.docs.get(i)?.sel.1;
        self.lsp_position_at(ch, capability, Some(what))
    }

    fn lsp_position_at(&mut self, ch: usize, capability: &str, what: Option<&str>) -> Option<(lsp::Key, Value)> {
        let i = self.active;
        self.sync(i);
        let key = self.server_key(i);
        let ok = key.as_ref().and_then(|k| self.lsp.servers.get(k)).is_some_and(|s| s.has(capability));
        if !ok {
            if self.docs.is_empty() {
                self.say("Open a file first");
            } else if let Some(what) = what {
                let name = self.docs.get(i).map_or("", |d| d.lang.name);
                let why = match key.as_ref().and_then(|k| self.lsp.servers.get(k)) {
                    Some(s) if s.status == Status::Ready => format!("{} can't {what}", s.def.name),
                    Some(s) => s.status.text(s.def.name),
                    None => format!("No language server for {name}"),
                };
                self.say(why);
            }
            return None;
        }
        let d = &self.docs[i];
        Some((key?, json!({ "textDocument": { "uri": lsp::uri(d.path.as_ref()?) }, "position": d.to_lsp(ch) })))
    }

    fn sync(&mut self, i: usize) {
        let key = self.server_key(i);
        let Some(d) = self.docs.get_mut(i) else { return };
        if d.sent != d.version
            && let (Some(key), Some(p)) = (key, &d.path)
        {
            self.lsp.did_change(&key, p, d.version, &d.text);
            d.sent = d.version;
        }
    }

    fn on_lsp(&mut self, e: LspEvent) {
        match e {
            LspEvent::StatusChanged(key) => {
                if let Some(s) = self.lsp.servers.get(&key) {
                    let (t, bad) = (s.status.text(s.def.name), matches!(s.status, Status::Failed(_)));
                    if bad { self.fail(t) } else { self.say(t) }
                }
            }
            LspEvent::Ready(key) => {
                let name = self.lsp.servers.get(&key).map_or("", |s| s.def.name);
                self.say(format!("{name} is ready"));
                for i in 0..self.docs.len() {
                    if self.server_key(i).as_ref() == Some(&key) {
                        self.lsp_attach(i);
                    }
                }
            }
            LspEvent::Diagnostics { path, items } => {
                let mut v: Vec<Diag> = items.iter().map(Diag::parse).collect();
                v.sort_by_key(|d| (d.start, d.severity));
                self.diags.insert(path, v);
                self.caret_line = (0, 0);
            }
            LspEvent::Message(m) => self.say(m),
            LspEvent::ApplyEdit(e) => {
                self.apply_workspace_edit(&e);
            }
            LspEvent::Reply(ask, r) => self.on_reply(ask, r),
        }
    }

    fn on_reply(&mut self, ask: Ask, r: Result<Value, String>) {
        let here = self.doc().and_then(|d| d.path.clone());
        let v = match r {
            Ok(v) => v,
            Err(e) => {
                if matches!(ask, Ask::Rename | Ask::Definition | Ask::References | Ask::Format { save: false, .. }) {
                    self.fail(e);
                }
                return;
            }
        };
        match ask {
            Ask::Completion { path, seq, explicit } if seq == self.lsp_seq && here == Some(path.clone()) => self.show_completion(v, explicit),
            Ask::ResolveCompletion { path, before_line } => {
                if let Some(d) = self.docs.iter_mut().find(|d| d.path.as_ref() == Some(&path)) {
                    // Imports go above the cursor. Anything else may no longer line up.
                    let edits: Vec<_> = text_edits(d, &v["additionalTextEdits"]).into_iter().filter(|(r, _)| d.line_of(r.1) <= before_line).collect();
                    if !edits.is_empty() {
                        d.apply_edits(&self.ctx, edits);
                    }
                }
            }
            Ask::Hover { path, seq, explicit } if seq == self.lsp_seq && here == Some(path.clone()) => {
                let t = lsp::markup_text(&v["contents"]);
                self.show_hover(t, explicit);
            }
            Ask::Definition => {
                let p = self.places(&v);
                match p.as_slice() {
                    [] => self.say("No definition found"),
                    [one] => self.jump(&one.path.clone(), one.line, one.col),
                    _ => self.show_refs(p, "definitions"),
                }
            }
            Ask::References => {
                let p = self.places(&v);
                if p.is_empty() { self.say("No references found") } else { self.show_refs(p, "references") }
            }
            Ask::Rename => {
                let n = self.apply_workspace_edit(&v);
                let keys = self.keymap.label(Cmd::FileSaveAll);
                match n {
                    0 => self.say("Nothing to rename here"),
                    1 => self.say("Renamed in 1 file"),
                    n => self.say(format!("Renamed in {n} files. {keys} saves them all.")),
                }
            }
            Ask::Format { path, version, save } => {
                let Some(i) = self.docs.iter().position(|d| d.path.as_ref() == Some(&path)) else { return };
                let d = &mut self.docs[i];
                if d.version != version {
                    return; // edited meanwhile
                }
                let before = d.version;
                d.apply_edits(&self.ctx, text_edits(d, &v));
                let changed = d.version != before;
                if save && changed {
                    self.save(i, false);
                } else if !save {
                    self.say(if changed { "Formatted" } else { "Already formatted" });
                }
            }
            Ask::Symbols { path } if here == Some(path.clone()) => {
                let mut items = vec![];
                if let Some(d) = self.doc() {
                    flatten_symbols(d, &v, 0, &mut items);
                }
                if items.is_empty() {
                    self.say("No symbols in this file");
                } else {
                    self.picker = Some(Picker::new("Go to symbol", items, false));
                }
            }
            _ => {}
        }
    }

    fn show_refs(&mut self, p: Vec<Place>, what: &str) {
        self.say(format!("{} {what}", p.len()));
        self.refs = p;
        self.refs_list = ListState::default();
        self.dock = Some(Dock::References);
        self.focus = Some(Focus::Dock);
    }

    fn places(&self, v: &Value) -> Vec<Place> {
        let list = match v {
            Value::Array(a) => a.clone(),
            Value::Object(_) => vec![v.clone()],
            _ => vec![],
        };
        let mut cache: HashMap<PathBuf, Document> = HashMap::new();
        let mut out = vec![];
        for l in list {
            let uri = l["uri"].as_str().or(l["targetUri"].as_str()).unwrap_or("");
            let range = if l["targetSelectionRange"].is_object() { &l["targetSelectionRange"] } else { &l["range"] };
            let Some(path) = lsp::from_uri(uri) else { continue };
            let d = match self.docs.iter().find(|d| d.path.as_ref() == Some(&path)) {
                Some(d) => d,
                None => {
                    if !cache.contains_key(&path) {
                        let Ok(d) = Document::open(0, &path, &self.settings.editor) else { continue };
                        cache.insert(path.clone(), d);
                    }
                    &cache[&path]
                }
            };
            let (a, b) = d.lsp_range(range);
            let (line, col) = d.line_col(a);
            out.push(Place { path, line, col, len: b - a, text: search::preview(d.line_text(line)) });
        }
        out
    }

    /// Applies edits across files. Files that weren't open are opened, unsaved, so
    /// everything can be reviewed and undone. Returns how many files changed.
    fn apply_workspace_edit(&mut self, e: &Value) -> usize {
        let mut files: Vec<(String, Value)> = vec![];
        if let Some(a) = e["documentChanges"].as_array() {
            for c in a {
                match c["textDocument"]["uri"].as_str() {
                    Some(u) => files.push((u.into(), c["edits"].clone())),
                    None => self.fail("The server also wanted to move files, which was skipped"),
                }
            }
        } else if let Some(o) = e["changes"].as_object() {
            files.extend(o.iter().map(|(u, v)| (u.clone(), v.clone())));
        }
        let (current, focus) = (self.doc().map(|d| d.id), self.focus);
        let mut n = 0;
        for (u, edits) in files {
            let Some(p) = lsp::from_uri(&u) else { continue };
            let i = match self.docs.iter().position(|d| d.path.as_ref() == Some(&p)) {
                Some(i) => i,
                None if self.open(&p, None) => self.active,
                None => continue,
            };
            let d = &mut self.docs[i];
            let ed = text_edits(d, &edits);
            if !ed.is_empty() {
                d.apply_edits(&self.ctx, ed);
                self.sync(i);
                n += 1;
            }
        }
        if let Some(i) = self.docs.iter().position(|d| Some(d.id) == current)
            && i != self.active
        {
            self.switch(i);
            self.focus = focus;
        }
        n
    }

    fn request_completion(&mut self, explicit: bool) {
        let what = explicit.then_some("suggest completions");
        let Some(d) = self.doc() else { return };
        let ch = d.sel.1;
        let path = d.path.clone().unwrap_or_default();
        if let Some((key, params)) = self.lsp_position_at(ch, "completionProvider", what) {
            self.lsp_seq += 1;
            self.lsp.request(&key, "textDocument/completion", params, Ask::Completion { path, seq: self.lsp_seq, explicit });
        }
    }

    fn show_completion(&mut self, v: Value, explicit: bool) {
        let incomplete = v["isIncomplete"].as_bool().unwrap_or(false);
        let raw = v.as_array().or(v["items"].as_array()).cloned().unwrap_or_default();
        let Some(d) = self.doc() else { return };
        let caret = d.sel.1;
        let start = d.word_start(caret);
        let mut items: Vec<(String, CompletionItem)> = raw
            .into_iter()
            .map(|r| {
                let label = r["label"].as_str().unwrap_or("").trim().to_string();
                let sort = r["sortText"].as_str().unwrap_or(&label).to_string();
                let filter = r["filterText"].as_str().unwrap_or(&label).to_string();
                let detail = r["detail"].as_str().or(r["labelDetails"]["description"].as_str()).unwrap_or("").replace('\n', " ");
                (sort, CompletionItem { label, detail, kind: kind_name(r["kind"].as_u64().unwrap_or(1)), nth: 0, filter, raw: r })
            })
            .collect();
        items.sort_by(|a, b| a.0.cmp(&b.0));
        let mut seen = HashMap::new();
        for (_, it) in &mut items {
            let n = seen.entry((it.label.clone(), it.detail.clone(), it.kind)).or_insert(0);
            it.nth = *n;
            *n += 1;
        }
        let old = self.completion.take();
        self.completion = Some(Completion {
            items: items.into_iter().map(|i| i.1).collect(),
            shown: vec![],
            selected: 0,
            entered: explicit || old.as_ref().is_some_and(|o| o.entered),
            start,
            asked_at: caret,
            incomplete,
        });
        self.filter_completion();
        // A late answer must not move the choice made with the arrows meanwhile.
        if let (Some(o), Some(c)) = (old.filter(|o| o.selected > 0), &mut self.completion)
            && let Some(at) = c.shown.iter().position(|&i| c.items[i].same(&o.items[o.shown[o.selected]]))
        {
            c.selected = at;
        }
        if self.completion.is_some() {
            self.say_completion();
        } else if explicit {
            self.say("No suggestions");
        }
    }

    fn filter_completion(&mut self) {
        let Some(d) = self.docs.get(self.active) else { return };
        let caret = d.sel.1;
        let Some(c) = &mut self.completion else { return };
        let word = d.word_start(caret);
        if caret < c.start || word > c.start || d.sel.0 != caret {
            self.completion = None;
            return;
        }
        let typed = d.slice((c.start, caret)).to_lowercase();
        let mut hits: Vec<(u8, usize)> = c
            .items
            .iter()
            .enumerate()
            .filter_map(|(i, it)| {
                let f = it.filter.to_lowercase();
                let f = f.trim_start_matches(['.', '"', '\'']);
                if f.starts_with(&typed) {
                    Some((if it.filter == typed { 0 } else { 1 }, i))
                } else {
                    (typed.len() > 1 && search::fuzzy(&typed, f).is_some()).then_some((2, i))
                }
            })
            .collect();
        hits.sort();
        c.shown = hits.into_iter().map(|h| h.1).collect();
        c.selected = 0;
        if c.shown.is_empty() {
            self.completion = None;
        }
    }

    /// Once screen readers are on the list they read each item themselves.
    fn say_completion(&mut self) {
        if let Some(c) = self.completion.as_ref().filter(|c| !c.entered) {
            let it = &c.items[c.shown[c.selected]];
            let s = format!("{}, {} of {}", it.spoken(), c.selected + 1, c.shown.len());
            self.say(s);
        }
    }

    pub fn accept_completion(&mut self, pick: Option<usize>) {
        let Some(c) = self.completion.take() else { return };
        let it = &c.items[c.shown[pick.unwrap_or(c.selected)]];
        let i = self.active;
        let key = self.server_key(i);
        let d = &mut self.docs[i];
        let caret = d.sel.1;
        let te = &it.raw["textEdit"];
        let range = if te["range"].is_object() { &te["range"] } else { &te["insert"] };
        let (mut a, mut b, new) = (c.start, caret, te["newText"].as_str().or(it.raw["insertText"].as_str()).unwrap_or(&it.label).to_string());
        if range.is_object() {
            // Ranges refer to the moment we asked; typing since then moved the end.
            let unit = |k: &str| d.from_lsp(range[k]["line"].as_u64().unwrap_or(0) as usize, range[k]["character"].as_u64().unwrap_or(0) as usize);
            a = unit("start").min(caret);
            let old_end = unit("end").min(c.asked_at.max(a));
            b = caret.max(old_end);
        }
        let line = d.line_of(a);
        let n = new.chars().count();
        let mut text = d.text.clone();
        text.replace_range(d.byte(a)..d.byte(b), &new);
        d.set_text(&self.ctx, text, (a + n, a + n));
        let path = d.path.clone().unwrap_or_default();
        let extra = &it.raw["additionalTextEdits"];
        if extra.as_array().is_some_and(|e| !e.is_empty()) {
            let edits: Vec<_> = text_edits(d, extra).into_iter().filter(|(r, _)| d.line_of(r.1) < line || r.1 < a).collect();
            d.apply_edits(&self.ctx, edits);
        } else if let Some(key) = key
            && self.lsp.servers.get(&key).is_some_and(|s| s.completion_resolves())
        {
            self.lsp.request(&key, "completionItem/resolve", it.raw.clone(), Ask::ResolveCompletion { path, before_line: line });
        }
        let label = it.label.clone();
        self.say(format!("Inserted {label}"));
        self.focus = Some(Focus::Editor);
    }

    // ------------------------------------------------------------ AI suggestions

    fn ask_ai(&mut self, explicit: bool) {
        self.ai.due = None;
        let cfg = &self.settings.ai_completion;
        let Some(d) = self.docs.get(self.active) else { return };
        let problem = if !cfg.enabled {
            Some("AI suggestions are off. Turn them on in Settings, AI suggestions".to_string())
        } else if d.read_only {
            Some("This file is read only".into())
        } else if d.path.as_ref().is_some_and(|p| ai::is_secret(p)) {
            Some("This file may hold passwords or keys, so it is not sent to the AI service".into())
        } else if d.sel.0 != d.sel.1 {
            Some("Clear the selection to get an AI suggestion".into())
        } else {
            None
        };
        let job = match problem.map_or_else(|| ai::Job::check(cfg, &self.ai.keys), Err) {
            Ok(j) => j.with_code(&self.docs, self.active, self.folder.as_deref(), cfg.open_files),
            Err(e) if explicit => return self.fail(e),
            Err(_) => return,
        };
        if !explicit {
            // In the middle of a word there is nothing to add.
            let next = d.text[d.byte(d.sel.1)..].chars().next();
            if self.ai.is_paused() || d.text.trim().is_empty() || next.is_some_and(|c| c.is_alphanumeric() || c == '_') {
                return;
            }
            if self.ai.running >= 2 {
                // Requests can't be called back, so don't pile them up on a slow connection.
                self.ai.due = Some(Instant::now() + Duration::from_millis(200));
                return;
            }
        }
        let spot = ai::Spot::new(d);
        if explicit {
            self.say("Asking for a suggestion…");
        }
        self.send_ai(job, ai::Purpose::Suggest { spot, explicit });
    }

    /// Checks the key, model and address with a request that has no user code in it.
    pub fn test_ai(&mut self) {
        match ai::Job::check(&self.settings.ai_completion, &self.ai.keys) {
            Ok(j) => {
                self.say("Testing the connection…");
                self.send_ai(j.with_sample(), ai::Purpose::Test);
            }
            Err(e) => self.fail(e),
        }
    }

    fn send_ai(&mut self, job: ai::Job, purpose: ai::Purpose) {
        self.ai.seq += 1;
        self.ai.running += 1;
        let (tx, ctx, seq) = (self.tx.clone(), self.ctx.clone(), self.ai.seq);
        std::thread::spawn(move || {
            let result = job.run();
            let _ = tx.send(AppEvent::Ai(ai::Reply { seq, purpose, result }));
            ctx.request_repaint();
        });
    }

    fn on_ai(&mut self, r: ai::Reply) {
        self.ai.running -= 1;
        let (spot, explicit) = match r.purpose {
            ai::Purpose::Suggest { spot, explicit } => (Some(spot), explicit),
            ai::Purpose::Test => (None, true),
        };
        let current = r.seq == self.ai.seq;
        let text = match r.result {
            Ok(t) => {
                (self.ai.paused, self.ai.told) = (None, None);
                t
            }
            Err(e) => {
                self.ai.paused = Some(e.passing.then(|| Instant::now() + Duration::from_secs(30)));
                if (explicit && current) || self.ai.told.as_ref() != Some(&e.message) {
                    self.ai.told = Some(e.message.clone());
                    self.fail(e.message);
                }
                return;
            }
        };
        let Some(spot) = spot else {
            return self.say(format!("The connection to {} works", self.settings.ai_completion.provider.label()));
        };
        if !current || !self.settings.ai_completion.enabled {
            return;
        }
        // Typing may have gone on meanwhile.
        let ghost = text.map(|t| ai::Ghost::new(spot, t)).and_then(|g| g.follow(self.doc()?));
        match ghost {
            Some(g) => {
                self.ai.due = None;
                if explicit || self.settings.accessibility.announce_ai_suggestions {
                    self.say(g.spoken(explicit));
                }
                self.ai.ghost = Some(g);
            }
            None if explicit => self.say("No AI suggestion"),
            None => {}
        }
    }

    fn accept_ai(&mut self) {
        let ghost = self.ai.ghost.clone().filter(|g| self.doc().is_some_and(|d| g.fits(d)));
        self.ai.dismiss();
        let Some(g) = ghost else { return self.say("There is no AI suggestion to insert") };
        let d = &mut self.docs[self.active];
        let at = d.sel.1;
        let mut text = d.text.clone();
        text.insert_str(d.byte(at), &g.text);
        let end = at + g.text.chars().count();
        d.set_text(&self.ctx, text, (end, end));
        self.focus = Some(Focus::Editor);
        self.say("Suggestion inserted");
    }

    /// Whether Tab inserts the AI suggestion. A list the user has moved into comes first.
    fn ai_takes_tab(&self) -> bool {
        !self.settings.editor.tab_moves_focus
            && self.completion.as_ref().is_none_or(|c| !c.entered && c.selected == 0)
            && self.ai.ghost.as_ref().zip(self.doc()).is_some_and(|(g, d)| g.fits(d))
    }

    fn show_hover(&mut self, info: String, explicit: bool) {
        let ch = match (&self.mouse_hover, explicit) {
            (Some(m), false) => m.word.0,
            _ => self.doc().map_or(0, |d| d.sel.1),
        };
        let mut parts = self.problems_at(ch);
        if !info.is_empty() {
            parts.push(info);
        }
        if parts.is_empty() {
            if explicit {
                self.say("No information here");
            }
            return;
        }
        let text = parts.join("\n\n");
        if explicit {
            self.say(text.clone());
        }
        self.hover = Some(HoverBox { text, at_caret: explicit, ch });
    }

    fn problems_at(&self, ch: usize) -> Vec<String> {
        let Some(d) = self.doc() else { return vec![] };
        self.doc_diags()
            .iter()
            .filter(|g| {
                let (a, b) = (d.from_lsp(g.start.0, g.start.1), d.from_lsp(g.end.0, g.end.1));
                ch >= a && ch <= b.max(a + 1)
            })
            .map(|g| format!("{}: {}", g.kind(), g.message))
            .collect()
    }

    pub fn doc_diags(&self) -> &[Diag] {
        self.doc().and_then(|d| d.path.as_ref()).and_then(|p| self.diags.get(p)).map_or(&[], Vec::as_slice)
    }

    pub fn problems(&self) -> Vec<(PathBuf, Diag)> {
        let mut v: Vec<_> = self.diags.iter().flat_map(|(p, d)| d.iter().filter(|d| d.severity <= 3).map(|d| (p.clone(), d.clone()))).collect();
        v.sort_by(|a, b| (a.1.severity, &a.0, a.1.start).cmp(&(b.1.severity, &b.0, b.1.start)));
        v
    }

    fn next_problem(&mut self, forward: bool) {
        let list = self.doc_diags().to_vec();
        let Some(d) = self.docs.get_mut(self.active) else { return };
        let mut at: Vec<(usize, &Diag)> = list.iter().map(|g| (d.from_lsp(g.start.0, g.start.1), g)).collect();
        at.sort_by_key(|a| a.0);
        let caret = d.sel.1;
        let hit = if forward {
            at.iter().find(|a| a.0 > caret).or(at.first())
        } else {
            at.iter().rev().find(|a| a.0 < caret).or(at.last())
        };
        let Some(&(ch, g)) = hit else { return self.say("No problems in this file") };
        d.select((ch, ch), true);
        let line = d.line_of(ch);
        self.caret_line = (d.id, line);
        let msg = format!("{}, line {}: {}", g.kind(), line + 1, g.message);
        self.hover = Some(HoverBox { text: format!("{}: {}", g.kind(), g.message), at_caret: true, ch });
        self.say(msg);
    }

    // ------------------------------------------------------------ search

    pub fn update_find(&mut self) {
        if !self.find.open {
            return;
        }
        let Some(d) = self.docs.get_mut(self.active) else { return };
        let key = (d.id, d.version, self.find.query.clone());
        if self.find.done.as_ref() == Some(&key) {
            return;
        }
        let retyped = self.find.done.as_ref().is_none_or(|k| k.2 != key.2);
        self.find.done = Some(key);
        self.find.error = None;
        self.find.matches = match self.find.query.compile() {
            Ok(Some(re)) => search::find_all(&d.text, &re),
            Ok(None) => vec![],
            Err(e) => {
                self.find.error = Some(e);
                vec![]
            }
        };
        let from = if retyped { self.find.origin } else { d.sel.0.min(d.sel.1) };
        let m = &self.find.matches;
        self.find.current = (!m.is_empty()).then(|| m.iter().position(|m| m.0 >= from).unwrap_or(0));
        if retyped && !self.find.query.text.is_empty() {
            if let Some(c) = self.find.current {
                d.reveal = Some(m[c].0);
            }
            self.say(self.find_status());
        }
    }

    pub fn find_status(&self) -> String {
        match (&self.find.error, self.find.current) {
            (Some(e), _) => e.clone(),
            (_, Some(c)) => format!("{} of {}", c + 1, self.find.matches.len()),
            _ if self.find.query.text.is_empty() => String::new(),
            _ => "No matches".into(),
        }
    }

    pub fn step_find(&mut self, forward: bool, focus: bool) {
        if self.find.query.text.is_empty() {
            return self.open_find(false);
        }
        if !self.find.open {
            self.find.open = true;
            self.find.done = None;
            self.update_find();
        }
        let n = self.find.matches.len();
        let Some(d) = self.docs.get_mut(self.active) else { return };
        if n == 0 {
            return self.say("No matches");
        }
        let c = match self.find.current {
            // In the editor, continue from the caret.
            _ if focus => {
                let caret = d.sel.0.min(d.sel.1);
                let past = d.sel.0 != d.sel.1;
                if forward {
                    self.find.matches.iter().position(|m| m.0 > caret || (m.0 == caret && !past)).unwrap_or(0)
                } else {
                    self.find.matches.iter().rposition(|m| m.0 < caret).unwrap_or(n - 1)
                }
            }
            Some(c) => (c + if forward { 1 } else { n - 1 }) % n,
            None => 0,
        };
        self.find.current = Some(c);
        let m = self.find.matches[c];
        self.find.origin = m.0;
        d.select(m, focus);
        let line = d.line_of(m.0);
        let t = d.line_text(line).trim().to_string();
        self.say(format!("{} of {n}, line {}: {t}", c + 1, line + 1));
    }

    fn open_find(&mut self, replacing: bool) {
        let Some(d) = self.docs.get(self.active) else { return self.say("Open a file first") };
        let s = d.slice(d.sel);
        if !s.is_empty() && !s.contains('\n') {
            self.find.query.text = s.to_string();
        }
        self.find.origin = d.sel.0.min(d.sel.1);
        self.find.replacing = replacing && !d.read_only;
        self.find.open = true;
        self.find.done = None;
        self.settings_page = None;
        self.focus = Some(Focus::Find);
    }

    pub fn close_find(&mut self) {
        self.find.open = false;
        if let (Some(c), Some(d)) = (self.find.current, self.docs.get_mut(self.active))
            && let Some(m) = self.find.matches.get(c)
        {
            d.select(*m, true);
        }
        self.focus = Some(Focus::Editor);
    }

    pub fn replace(&mut self, all: bool) {
        let (Some(d), Ok(Some(re))) = (self.docs.get_mut(self.active), self.find.query.compile()) else { return };
        let Some(c) = self.find.current.filter(|_| !d.read_only) else { return self.say("No matches") };
        let regex = self.find.query.regex;
        // $1 refers to groups only in regular expression mode.
        let with = |m: &str| if regex { re.replace(m, self.find.replace.as_str()).into_owned() } else { self.find.replace.clone() };
        let picks = if all { &self.find.matches[..] } else { &self.find.matches[c..=c] };
        let edits: Vec<_> = picks.iter().map(|m| (*m, with(d.slice(*m)))).collect();
        let n = edits.len();
        let after = picks[0].0 + edits[0].1.chars().count();
        d.apply_edits(&self.ctx, edits);
        d.select((after, after), false);
        self.find.origin = after;
        self.update_find();
        if let (false, Some(c)) = (all, self.find.current) {
            let m = self.find.matches[c];
            self.docs[self.active].reveal = Some(m.0);
        }
        let left = self.find_status();
        self.say(if all { format!("Replaced {n}") } else { format!("Replaced. {left}") });
    }

    pub fn run_search(&mut self) {
        let Some(root) = self.folder.clone() else {
            self.search.status = "Open a folder to search its files".into();
            return self.say(self.search.status.clone());
        };
        let generation = self.search.generation.fetch_add(1, Ordering::Relaxed) + 1;
        self.search.results.clear();
        self.search.list = ListState::default();
        let re = match self.search.query.compile() {
            Ok(Some(re)) => re,
            Ok(None) => {
                self.search.status.clear();
                return;
            }
            Err(e) => {
                self.search.status = e.clone();
                return self.fail(e);
            }
        };
        let unsaved = self.docs.iter().filter(|d| d.dirty).filter_map(|d| Some((d.path.clone()?, d.text.clone()))).collect();
        let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
        let r = search::in_folder(root, re, self.search.include.clone(), unsaved, self.search.generation.clone(), generation, move |f| {
            let _ = tx.send(AppEvent::Found(f));
            ctx.request_repaint();
        });
        match r {
            Ok(()) => {
                self.search.running = true;
                self.search.status = "Searching…".into();
            }
            Err(e) => {
                self.search.status = e.clone();
                self.fail(e);
            }
        }
    }

    // ------------------------------------------------------------ terminal

    pub fn new_terminal(&mut self) {
        let home = || dirs::home_dir().unwrap_or_else(|| PathBuf::from("."));
        let cwd = self
            .folder
            .clone()
            .or_else(|| self.doc()?.path.as_ref()?.parent().map(Path::to_path_buf))
            .filter(|p| p.is_dir())
            .unwrap_or_else(home);
        let t = &self.settings.terminal;
        match Terminal::new(&t.shell, &cwd, t.scrollback_lines, self.ctx.clone()) {
            Ok(t) => {
                self.terminals.push(t);
                self.term_active = self.terminals.len() - 1;
                self.dock = Some(Dock::Terminal);
                self.focus = Some(Focus::Dock);
                let out = self.keymap.label(Cmd::NextRegion);
                self.say(format!("Terminal in {}. {out} leaves the terminal.", short(&cwd)));
            }
            Err(e) => self.fail(format!("Could not open a terminal: {e}")),
        }
    }

    pub fn close_terminal(&mut self, i: usize) {
        if i < self.terminals.len() {
            self.terminals.remove(i);
            self.term_active = self.term_active.min(self.terminals.len().saturating_sub(1));
            if self.terminals.is_empty() {
                if self.dock == Some(Dock::Terminal) {
                    self.dock = None;
                }
                self.focus = Some(Focus::Editor);
            }
            self.say("Terminal closed");
        }
    }

    fn terminal_focused(&self) -> bool {
        self.ctx.memory(|m| m.has_focus(terminal::widget_id()))
    }

    // ------------------------------------------------------------ commands

    fn edit(&mut self, f: impl FnOnce(&Document) -> Option<(String, ops::Sel)>) {
        if let Some(d) = self.docs.get_mut(self.active).filter(|d| !d.read_only)
            && let Some((t, s)) = f(d)
        {
            d.set_text(&self.ctx, t, s);
        }
    }

    pub fn run(&mut self, cmd: Cmd) {
        self.hover = None;
        if cmd != Cmd::Complete {
            self.completion = None;
        }
        let i = self.active;
        match cmd {
            Cmd::FileNew => {
                let n = 1 + self.docs.iter().filter(|d| d.path.is_none() && !d.read_only).count();
                self.add_doc(|id, cfg| Document::new(id, &format!("Untitled {n}"), String::new(), cfg));
                self.focus = Some(Focus::Editor);
                self.say(format!("Untitled {n}"));
            }
            Cmd::FileOpen => {
                let dir = self.folder.clone();
                self.dialog(move |d| {
                    let d = d.set_title("Open file");
                    let d = if let Some(p) = dir { d.set_directory(p) } else { d };
                    d.pick_files().map(AppEvent::PickedFiles)
                });
            }
            Cmd::FolderOpen => self.dialog(|d| d.set_title("Open folder").pick_folder().map(AppEvent::PickedFolder)),
            Cmd::FileSave => {
                if self.save(i, false) && self.settings.editor.format_on_save {
                    self.format(true);
                }
            }
            Cmd::FileSaveAs => if i < self.docs.len() { self.ask_save_as(i) },
            Cmd::FileSaveAll => {
                let ids: Vec<usize> = (0..self.docs.len()).filter(|&i| self.docs[i].dirty && self.docs[i].path.is_some()).collect();
                let n = ids.iter().filter(|&&i| self.save(i, false)).count();
                if self.modal.is_none() && !self.status_error {
                    self.say(format!("Saved {n} files"));
                }
            }
            Cmd::FileClose => {
                if self.settings_page.is_some() {
                    self.settings_page = None;
                    self.focus = Some(Focus::Editor);
                } else {
                    self.close(i);
                }
            }
            Cmd::Quit => self.request_quit(),

            Cmd::Undo | Cmd::Redo => {
                let redo = cmd == Cmd::Redo;
                let ctx = self.ctx.clone();
                if let Some(d) = self.docs.get_mut(i)
                    && !d.undo(&ctx, redo)
                {
                    self.say(if redo { "Nothing to redo" } else { "Nothing to undo" });
                }
            }
            Cmd::ToggleComment => self.edit(|d| ops::toggle_comment(&d.text, d.sel, d.lang.line_comment.first().copied(), d.lang.block_comment)),
            Cmd::DuplicateLine => self.edit(|d| Some(ops::duplicate(&d.text, d.sel))),
            Cmd::DeleteLine => self.edit(|d| Some(ops::delete_lines(&d.text, d.sel))),
            Cmd::MoveLineUp => self.edit(|d| ops::move_lines(&d.text, d.sel, true)),
            Cmd::MoveLineDown => self.edit(|d| ops::move_lines(&d.text, d.sel, false)),
            Cmd::Indent => self.edit(|d| Some(ops::indent(&d.text, d.sel, &d.indent_unit()))),
            Cmd::Outdent => self.edit(|d| Some(ops::outdent(&d.text, d.sel, d.tab_size))),
            Cmd::SelectLine => {
                if let Some(d) = self.docs.get_mut(i) {
                    let s = ops::select_line(&d.text, d.sel);
                    d.select(s, true);
                }
            }

            Cmd::Find => self.open_find(false),
            Cmd::Replace => self.open_find(true),
            Cmd::FindNext | Cmd::FindPrevious => {
                let from_bar = self.focused(crate::ui::find_id());
                self.step_find(cmd == Cmd::FindNext, !from_bar);
            }
            Cmd::FindInFiles => {
                if let Some(d) = self.doc() {
                    let s = d.slice(d.sel);
                    if !s.is_empty() && !s.contains('\n') {
                        self.search.query.text = s.to_string();
                    }
                }
                self.dock = Some(Dock::Search);
                self.focus = Some(Focus::SearchBox);
            }

            Cmd::QuickOpen => {
                let Some(root) = self.folder.clone() else { return self.say("Open a folder first") };
                self.picker = Some(Picker::new("Go to file", vec![], true));
                let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
                std::thread::spawn(move || {
                    let files = search::list_files(&root, 50_000);
                    let _ = tx.send(AppEvent::Files(root, files));
                    ctx.request_repaint();
                });
            }
            Cmd::GoToLine => if i < self.docs.len() { self.prompt("Go to line", "Line number, or line:column", String::new(), PromptAction::GoToLine) },
            Cmd::GoToSymbol => {
                if let Some((key, p)) = self.lsp_position("documentSymbolProvider", "list symbols") {
                    let path = self.docs[i].path.clone().unwrap_or_default();
                    self.lsp.request(&key, "textDocument/documentSymbol", json!({ "textDocument": p["textDocument"] }), Ask::Symbols { path });
                }
            }
            Cmd::GoToDefinition => {
                if let Some((key, p)) = self.lsp_position("definitionProvider", "find definitions") {
                    self.lsp.request(&key, "textDocument/definition", p, Ask::Definition);
                }
            }
            Cmd::FindReferences => {
                if let Some((key, mut p)) = self.lsp_position("referencesProvider", "find references") {
                    p["context"] = json!({ "includeDeclaration": true });
                    self.lsp.request(&key, "textDocument/references", p, Ask::References);
                }
            }
            Cmd::GoBack => self.travel(false),
            Cmd::GoForward => self.travel(true),
            Cmd::NextProblem => self.next_problem(true),
            Cmd::PreviousProblem => self.next_problem(false),
            Cmd::NextFile | Cmd::PreviousFile => {
                let n = self.docs.len();
                if n > 0 {
                    self.switch((i + if cmd == Cmd::NextFile { 1 } else { n - 1 }) % n);
                    let d = &self.docs[self.active];
                    let s = format!("{}{}, {} of {n}", d.title, if d.dirty { ", unsaved" } else { "" }, self.active + 1);
                    self.say(s);
                    self.focus = Some(Focus::Editor);
                }
            }

            Cmd::Complete => self.request_completion(true),
            Cmd::Hover => {
                let path = self.doc().and_then(|d| d.path.clone()).unwrap_or_default();
                let quiet = !self.problems_at(self.doc().map_or(0, |d| d.sel.1)).is_empty();
                let ch = self.doc().map_or(0, |d| d.sel.1);
                match self.lsp_position_at(ch, "hoverProvider", if quiet { None } else { Some("describe symbols") }) {
                    Some((key, p)) => {
                        self.lsp_seq += 1;
                        self.lsp.request(&key, "textDocument/hover", p, Ask::Hover { path, seq: self.lsp_seq, explicit: true });
                    }
                    None if quiet => self.show_hover(String::new(), true),
                    None => {}
                }
            }
            Cmd::Rename => {
                // In the file tree the same key renames the file.
                if self.focused(crate::ui::tree_id()) {
                    if let Some(r) = self.tree.rows.get(self.tree.list.selected) {
                        let (p, n) = (r.path.clone(), r.name.clone());
                        self.prompt("Rename", "New name", n, PromptAction::RenamePath(p));
                    }
                } else if self.lsp_position("renameProvider", "rename symbols").is_some() {
                    let d = &self.docs[i];
                    let w = d.slice(d.word_at(d.sel.1)).to_string();
                    self.prompt("Rename symbol", "New name", w, PromptAction::Rename);
                }
            }
            Cmd::Format => self.format(false),
            Cmd::RestartServer => {
                self.restart_servers(true);
                self.say("Restarting language servers");
            }
            Cmd::ServerLog => match self.server_key(i).and_then(|k| self.lsp.servers.get(&k)) {
                Some(s) => {
                    let t = s.log.iter().cloned().collect::<Vec<_>>().join("\n");
                    let title = format!("{} log", s.def.name);
                    self.show_text(&title, t, true);
                }
                None => self.say("No language server is running for this file"),
            },

            Cmd::AiComplete => match self.ai.ghost.clone().filter(|g| self.doc().is_some_and(|d| g.fits(d))) {
                // Already on screen: read all of it.
                Some(g) => self.say(g.spoken(true)),
                None => self.ask_ai(true),
            },
            Cmd::AiAccept => self.accept_ai(),
            Cmd::AiToggle => {
                let on = !self.settings.ai_completion.enabled;
                self.settings.ai_completion.enabled = on;
                self.ai.dismiss();
                self.store_settings();
                if !on {
                    self.say("AI suggestions off");
                } else if let Err(e) = ai::Job::check(&self.settings.ai_completion, &self.ai.keys) {
                    self.show_settings(SettingsTab::Ai);
                    self.fail(e);
                } else {
                    self.say("AI suggestions on");
                }
            }

            Cmd::ToggleTerminal => {
                if self.dock == Some(Dock::Terminal) && (self.terminal_focused() || self.terminals.is_empty()) {
                    self.dock = None;
                    self.focus = Some(Focus::Editor);
                    self.say("Terminal hidden");
                } else if self.terminals.is_empty() {
                    self.new_terminal();
                } else {
                    self.dock = Some(Dock::Terminal);
                    self.focus = Some(Focus::Dock);
                    self.say("Terminal");
                }
            }
            Cmd::NewTerminal => self.new_terminal(),
            Cmd::CloseTerminal => self.close_terminal(self.term_active),
            Cmd::ReadTerminal => match self.terminals.get(self.term_active) {
                Some(t) => {
                    let t = t.all_text();
                    self.show_text("Terminal output", t, true);
                }
                None => self.say("No terminal is open"),
            },
            Cmd::TerminalCopy => {
                if let Some(t) = self.terminals.get(self.term_active).and_then(Terminal::selected_text) {
                    self.ctx.copy_text(t);
                    self.say("Copied");
                } else {
                    self.say("Nothing selected in the terminal");
                }
            }
            Cmd::TerminalPaste => {
                if self.terminal_focused() {
                    self.ctx.send_viewport_cmd(egui::ViewportCommand::RequestPaste);
                }
            }

            Cmd::Palette => {
                let items = Cmd::ALL
                    .iter()
                    .filter(|c| **c != Cmd::Palette)
                    .map(|&c| PickItem { label: format!("{}: {}", c.category(), c.title()), detail: self.keymap.label(c), action: PickAction::Cmd(c) })
                    .collect();
                self.picker = Some(Picker::new("Run a command", items, false));
            }
            Cmd::ToggleSidebar => {
                self.sidebar = !self.sidebar;
                self.say(if self.sidebar { "Sidebar shown" } else { "Sidebar hidden" });
                self.focus = Some(if self.sidebar { Focus::Files } else { Focus::Editor });
            }
            Cmd::FocusExplorer => {
                self.sidebar = true;
                self.focus = Some(Focus::Files);
            }
            Cmd::Problems => {
                self.dock = Some(Dock::Problems);
                self.focus = Some(Focus::Dock);
                let n = self.problems().len();
                self.say(format!("{n} problems"));
            }
            Cmd::NextRegion | Cmd::PreviousRegion => self.cycle_region(cmd == Cmd::NextRegion),
            Cmd::FocusMenu => {
                self.focus = Some(Focus::Menu);
                self.say("Menu bar");
            }
            Cmd::ToggleTabFocus => {
                let v = &mut self.settings.editor.tab_moves_focus;
                *v = !*v;
                let s = if *v { "Tab now moves focus" } else { "Tab now indents" };
                self.store_settings();
                self.say(s);
            }
            Cmd::ToggleWrap => {
                let v = &mut self.settings.editor.word_wrap;
                *v = !*v;
                let s = if *v { "Word wrap on" } else { "Word wrap off" };
                self.store_settings();
                self.say(s);
            }
            Cmd::CycleTheme => {
                let at = ThemeName::ALL.iter().position(|t| *t == self.settings.theme).unwrap_or(0);
                self.settings.theme = ThemeName::ALL[(at + 1) % ThemeName::ALL.len()];
                self.store_settings();
                self.say(format!("{} theme", self.settings.theme.label()));
            }
            Cmd::ZoomIn | Cmd::ZoomOut | Cmd::ZoomReset => {
                let z = &mut self.settings.zoom;
                *z = match cmd {
                    Cmd::ZoomIn => (*z + 0.1).min(4.0),
                    Cmd::ZoomOut => (*z - 0.1).max(0.5),
                    _ => 1.0,
                };
                *z = (*z * 10.0).round() / 10.0;
                let s = format!("Zoom {}%", (*z * 100.0).round());
                self.store_settings();
                self.say(s);
            }

            Cmd::Settings => self.show_settings(SettingsTab::General),
            Cmd::Shortcuts => self.show_settings(SettingsTab::Shortcuts),
            Cmd::SettingsJson => {
                let p = settings::settings_path();
                if !p.exists()
                    && let Err(e) = self.settings.save()
                {
                    return self.fail(format!("Could not create settings.json: {e}"));
                }
                self.open(&p, None);
            }
        }
    }

    pub fn show_settings(&mut self, tab: SettingsTab) {
        self.settings_page = Some(tab);
        self.focus = Some(Focus::Settings);
        self.say(match tab {
            SettingsTab::Shortcuts => "Keyboard shortcuts. Press Escape to close.",
            _ => "Settings. Press Escape to close.",
        });
    }

    fn format(&mut self, save: bool) {
        let Some((key, p)) = (if save {
            let ch = 0;
            self.lsp_position_at(ch, "documentFormattingProvider", None)
        } else {
            self.lsp_position("documentFormattingProvider", "format files")
        }) else {
            return;
        };
        let d = &self.docs[self.active];
        let ask = Ask::Format { path: d.path.clone().unwrap_or_default(), version: d.version, save };
        let params = json!({ "textDocument": p["textDocument"], "options": { "tabSize": d.tab_size, "insertSpaces": d.insert_spaces } });
        self.lsp.request(&key, "textDocument/formatting", params, ask);
    }

    pub fn focused(&self, id: Id) -> bool {
        self.ctx.memory(|m| m.has_focus(id))
    }

    /// F6: sidebar, editor, bottom panel, and around again.
    fn cycle_region(&mut self, forward: bool) {
        let mut regions = vec![];
        if self.sidebar {
            regions.push(("Files", Focus::Files));
        }
        regions.push(if self.settings_page.is_some() { ("Settings", Focus::Settings) } else { ("Editor", Focus::Editor) });
        if let Some(d) = self.dock {
            let n = match d {
                Dock::Terminal => "Terminal",
                Dock::Problems => "Problems",
                Dock::Search => "Search",
                Dock::References => "References",
            };
            regions.push((n, if d == Dock::Search { Focus::SearchBox } else { Focus::Dock }));
        }
        let now = crate::ui::focused_region(&self.ctx).and_then(|r| {
            regions.iter().position(|x| match r {
                crate::ui::Region::Sidebar => x.1 == Focus::Files,
                crate::ui::Region::Main => matches!(x.1, Focus::Editor | Focus::Settings),
                crate::ui::Region::Dock => matches!(x.1, Focus::Dock | Focus::SearchBox),
            })
        });
        let n = regions.len();
        let next = match now {
            Some(i) => (i + if forward { 1 } else { n - 1 }) % n,
            None => 0,
        };
        self.focus = Some(regions[next].1);
        self.say(regions[next].0);
    }

    // ------------------------------------------------------------ keyboard

    /// Sees every key before the widgets do.
    pub fn filter_input(&mut self, events: &mut Vec<Event>) {
        let ctx = self.ctx.clone();
        let focused = ctx.memory(|m| m.focused());
        let in_term = focused == Some(terminal::widget_id());
        let editor = self.doc().map(|d| (d.widget_id(), d.read_only));
        let in_editor = self.settings_page.is_none() && focused.is_some() && focused == editor.map(|e| e.0);
        let mut swallow_text = false;
        for e in std::mem::take(events) {
            let Event::Key { key, physical_key, pressed: true, modifiers: m, .. } = e else {
                if let Event::Text(t) = &e {
                    if std::mem::take(&mut swallow_text) {
                        continue; // the character that came with an Alt shortcut
                    }
                    if in_editor {
                        self.typed = t.chars().last();
                    }
                }
                events.push(e);
                continue;
            };
            swallow_text = false;
            if let Some(cmd) = self.capture {
                self.captured(cmd, key, m);
                swallow_text = true;
                continue;
            }
            if self.modal.is_some() {
                events.push(e);
                continue;
            }
            if key == Key::Tab && !m.any() && in_editor && self.picker.is_none() && self.ai_takes_tab() {
                self.queue.push(Cmd::AiAccept);
                continue;
            }
            if self.picker.is_some() || (in_editor && self.completion.is_some()) {
                let k = match key {
                    _ if m.any() => None,
                    Key::ArrowUp => Some(PopupKey::Up),
                    Key::ArrowDown => Some(PopupKey::Down),
                    Key::PageUp => Some(PopupKey::PageUp),
                    Key::PageDown => Some(PopupKey::PageDown),
                    Key::Enter => Some(PopupKey::Accept),
                    Key::Tab if self.completion.is_some() => Some(PopupKey::Accept),
                    Key::Escape => Some(PopupKey::Cancel),
                    _ => None,
                };
                if let Some(k) = k {
                    self.popup_keys.push(k);
                    swallow_text = true;
                    continue;
                }
                if self.picker.is_some() {
                    if self.keymap.lookup(key, physical_key, m).is_none() || matches!(key, Key::ArrowLeft | Key::ArrowRight) {
                        events.push(e);
                    }
                    continue;
                }
            }
            if let Some(cmd) = self.keymap.lookup(key, physical_key, m)
                && (!in_term || cmd.in_terminal())
            {
                // Undo belongs to whichever text box has the keyboard.
                let text_box = !in_editor && !in_term && ctx.text_edit_focused();
                if text_box && matches!(cmd, Cmd::Undo | Cmd::Redo) {
                    events.push(e);
                    continue;
                }
                self.queue.push(cmd);
                swallow_text = m.alt;
                continue;
            }
            // Ctrl+Plus is the usual partner of Ctrl+=
            if m.command && key == Key::Plus && self.keymap.combo(Cmd::ZoomIn) == Combo::parse("Ctrl+=") {
                self.queue.push(Cmd::ZoomIn);
                continue;
            }
            if in_editor && self.editor_key(key, m, events) {
                continue;
            }
            // Undo is ours, so a remapped Ctrl+Z must not reach the text box's own.
            if in_editor && m.command && matches!(key, Key::Z | Key::Y) {
                continue;
            }
            events.push(e);
        }
    }

    /// Editor keys that are smarter than a plain text box. Returns true when handled.
    fn editor_key(&mut self, key: Key, m: egui::Modifiers, events: &mut Vec<Event>) -> bool {
        let Some(d) = self.docs.get(self.active) else { return false };
        match key {
            Key::Escape => {
                if self.ai.dismiss() {
                    self.say("Suggestion dismissed");
                } else if self.hover.take().is_some() {
                } else if d.read_only {
                    self.queue.push(Cmd::FileClose);
                } else if self.find.open {
                    self.find.open = false;
                    self.say("Find closed");
                }
                true
            }
            Key::Tab if !m.ctrl && !m.alt && !self.settings.editor.tab_moves_focus => {
                if d.read_only {
                    return true;
                }
                if m.shift {
                    self.queue.push(Cmd::Outdent);
                } else if d.line_of(d.sel.0) != d.line_of(d.sel.1) {
                    self.queue.push(Cmd::Indent);
                } else {
                    let at = d.sel.0.min(d.sel.1);
                    events.push(Event::Text(ops::tab_text(&d.text, at, d.tab_size, d.insert_spaces)));
                }
                true
            }
            Key::PageUp | Key::PageDown if !m.ctrl && !m.alt => {
                // Several presses can arrive in one frame.
                let before = self.page.map_or(0, |p| p.0);
                self.page = Some((before + if key == Key::PageDown { 1 } else { -1 }, m.shift));
                true
            }
            _ => false,
        }
    }

    fn captured(&mut self, cmd: Cmd, key: Key, m: egui::Modifiers) {
        if key == Key::Escape && !m.any() {
            self.capture = None;
            return self.say("Shortcut unchanged");
        }
        let combo = Combo::from_event(key, m);
        if !combo.is_usable() {
            return self.fail("Use Ctrl, Alt or a function key");
        }
        self.capture = None;
        self.bind(cmd, combo);
    }

    pub fn bind(&mut self, cmd: Cmd, combo: Combo) {
        // Taking a shortcut from another command leaves that one without.
        let taken = self.keymap.conflicts(combo, cmd);
        if let Some(o) = taken {
            self.set_binding(o, String::new());
        }
        self.set_binding(cmd, combo.to_string());
        self.store_settings();
        self.say(match taken {
            Some(o) => format!("{combo} now runs {}. {} has no shortcut anymore.", cmd.title(), o.title()),
            None => format!("{combo} now runs {}", cmd.title()),
        });
    }

    pub fn set_binding(&mut self, cmd: Cmd, s: String) {
        if s == cmd.default_key() {
            self.settings.keybindings.remove(cmd.id());
        } else {
            self.settings.keybindings.insert(cmd.id().into(), s);
        }
    }

    pub fn reset_binding(&mut self, cmd: Cmd) {
        match Combo::parse(cmd.default_key()) {
            Some(c) => self.bind(cmd, c),
            None => {
                self.settings.keybindings.remove(cmd.id());
                self.store_settings();
            }
        }
    }

    // ------------------------------------------------------------ every frame

    pub fn update(&mut self) {
        for c in std::mem::take(&mut self.queue) {
            self.run(c);
        }
        while let Ok(e) = self.rx.try_recv() {
            self.on_event(e);
        }
        if let Some(t) = self.ai.due {
            if Instant::now() >= t {
                self.ask_ai(false);
            }
            if let Some(t) = self.ai.due {
                self.ctx.request_repaint_after(t.saturating_duration_since(Instant::now()));
            }
        }
        for e in self.lsp.poll() {
            self.on_lsp(e);
        }
        // Kept up to date so a crash or power cut doesn't lose what was open.
        let open = self.docs.iter().filter_map(|d| d.path.as_ref());
        if self.session.folder != self.folder || !open.eq(&self.session.files) || self.session.active.as_ref() != self.doc().and_then(|d| d.path.as_ref()) {
            self.remember();
        }
        for k in std::mem::take(&mut self.popup_keys) {
            self.popup_key(k);
        }
        for i in 0..self.docs.len() {
            self.sync(i);
        }
        self.update_find();
        for i in (0..self.terminals.len()).rev() {
            if self.terminals[i].has_exited() {
                self.close_terminal(i);
            } else if let Some(t) = self.terminals[i].take_new_output(&self.ctx) {
                self.tree.stale = true; // commands often create files
                if self.settings.accessibility.announce_terminal_output && self.terminal_focused() && i == self.term_active {
                    let mut cut: String = t.chars().take(1000).collect();
                    if cut.len() < t.len() {
                        cut += &format!("… {} reads everything", self.keymap.label(Cmd::ReadTerminal));
                    }
                    self.say(cut);
                }
            }
        }
        let focused = self.ctx.input(|i| i.focused);
        if focused && !self.was_focused {
            self.check_disk();
        }
        self.was_focused = focused;
    }

    /// Picks up changes other programs made while we were in the background.
    fn check_disk(&mut self) {
        self.tree.stale = true;
        for i in 0..self.docs.len() {
            if !self.docs[i].changed_on_disk() {
                continue;
            }
            let t = self.docs[i].title.clone();
            if self.docs[i].dirty {
                self.fail(format!("{t} was changed by another program. Saving will ask before replacing it."));
            } else if self.docs[i].reload().is_ok() {
                self.say(format!("{t} was changed by another program and has been reloaded"));
            }
        }
    }

    fn on_event(&mut self, e: AppEvent) {
        match e {
            AppEvent::Ai(r) => self.on_ai(r),
            AppEvent::PickedFiles(f) => f.iter().for_each(|f| { self.open(f, None); }),
            AppEvent::PickedFolder(f) => self.request_folder(f),
            AppEvent::PickedSave(id, p) => {
                if let Some(i) = self.docs.iter().position(|d| d.id == id) {
                    if let Some(old) = self.docs[i].path.replace(p) {
                        d_close(&mut self.lsp, &old);
                    }
                    self.docs[i].mtime = None;
                    // The dialog has already asked about replacing an existing file.
                    self.save(i, true);
                }
            }
            AppEvent::Files(root, files) => {
                if let Some(p) = self.picker.as_mut().filter(|p| p.loading) {
                    p.loading = false;
                    p.items = files
                        .into_iter()
                        .map(|f| {
                            let label = f.strip_prefix(&root).unwrap_or(&f).to_string_lossy().replace('\\', "/");
                            PickItem { label, detail: String::new(), action: PickAction::File(f) }
                        })
                        .collect();
                    p.items.sort_by(|a, b| a.label.cmp(&b.label));
                    p.filter();
                }
            }
            AppEvent::Found(Found::Batch(g, b)) => {
                if g == self.search.generation.load(Ordering::Relaxed) {
                    self.search.results.extend(b);
                }
            }
            AppEvent::Found(Found::Done { generation, files, truncated }) => {
                if generation == self.search.generation.load(Ordering::Relaxed) {
                    self.search.running = false;
                    let n = self.search.results.len();
                    self.search.status = match n {
                        0 => "No results".into(),
                        1 => "1 result".into(),
                        _ if truncated => format!("First {n} results. Narrow the search to see the rest."),
                        _ => format!("{n} results in {files} files"),
                    };
                    self.say(self.search.status.clone());
                    if n > 0 && self.focused(crate::ui::search_id()) {
                        self.focus = Some(Focus::Dock);
                    }
                }
            }
        }
    }

    fn popup_key(&mut self, k: PopupKey) {
        let step = |sel: usize, n: usize| match k {
            PopupKey::Up => (sel + n - 1) % n,
            PopupKey::Down => (sel + 1) % n,
            PopupKey::PageUp => sel.saturating_sub(10),
            _ => (sel + 10).min(n - 1),
        };
        if let Some(p) = &mut self.picker {
            match k {
                PopupKey::Accept => self.accept_pick(None),
                PopupKey::Cancel => {
                    self.picker = None;
                    self.focus = Some(Focus::Editor);
                }
                _ if p.shown.is_empty() => {}
                _ => {
                    p.list.select(step(p.list.selected, p.shown.len()));
                    self.say_pick();
                }
            }
        } else if let Some(c) = &mut self.completion {
            match k {
                PopupKey::Accept => self.accept_completion(None),
                PopupKey::Cancel => {
                    self.completion = None;
                    self.lsp_seq += 1; // an answer still on its way must not reopen it
                    self.focus = Some(Focus::Editor);
                }
                _ => {
                    c.selected = step(c.selected, c.shown.len());
                    c.entered = true;
                }
            }
        }
    }

    pub fn say_pick(&mut self) {
        let Some(p) = &self.picker else { return };
        let s = match p.shown.get(p.list.selected) {
            Some(&i) => {
                let it = &p.items[i];
                format!("{}{}{}, {} of {}", it.label, if it.detail.is_empty() { "" } else { ", " }, it.detail, p.list.selected + 1, p.shown.len())
            }
            None if p.loading => "Loading".into(),
            None => "No matches".into(),
        };
        self.say(s);
    }

    pub fn accept_pick(&mut self, at: Option<usize>) {
        let Some(p) = self.picker.take() else { return };
        let Some(&i) = p.shown.get(at.unwrap_or(p.list.selected)) else {
            self.picker = Some(p);
            return;
        };
        self.focus = Some(Focus::Editor);
        match p.items[i].action.clone() {
            PickAction::Cmd(c) => self.run(c),
            PickAction::File(f) => { self.open(&f, None); }
            PickAction::Goto(ch) => {
                if let Some(h) = self.here() {
                    self.back.push(h);
                }
                let d = &mut self.docs[self.active];
                d.select((ch, ch), true);
                let l = d.line_of(ch);
                let t = d.line_text(l).trim().to_string();
                self.say(format!("Line {}: {t}", l + 1));
            }
        }
    }

    /// Reacts to what happened in the editor this frame.
    pub fn after_editor(&mut self, out: &EditorOut) {
        let typed = self.typed.take();
        if let Some((dir, extend)) = self.page.take()
            && let Some(d) = self.docs.get_mut(self.active)
        {
            let (l, c) = d.line_col(d.sel.1);
            let to = (l as i64 + dir as i64 * out.page_rows as i64).clamp(0, d.line_count() as i64 - 1) as usize;
            let ch = d.char_at(to, c);
            d.select((if extend { d.sel.0 } else { ch }, ch), true);
            self.ctx.request_repaint();
        }
        self.ai.ghost = self.ai.ghost.take().and_then(|g| g.follow(self.docs.get(self.active)?));
        if out.changed {
            let cfg = &self.settings.ai_completion;
            self.ai.due = None;
            if cfg.enabled && cfg.automatic && self.ai.ghost.is_none() {
                let wait = Duration::from_millis(cfg.delay_ms as u64);
                self.ai.due = Some(Instant::now() + wait);
                self.ctx.request_repaint_after(wait);
            }
            self.hover = None;
            self.mouse_hover = None;
            self.sync(self.active);
            let word = typed.is_some_and(|c| c.is_alphanumeric() || c == '_' || c == '$');
            if self.completion.is_some() {
                let again = self.completion.as_ref().is_some_and(|c| c.incomplete);
                self.filter_completion();
                if again && self.completion.is_some() {
                    self.request_completion(false);
                } else {
                    self.say_completion();
                }
            }
            if self.completion.is_none()
                && let Some(t) = typed
            {
                let trigger = self.server_key(self.active).and_then(|k| self.lsp.servers.get(&k)).is_some_and(|s| s.trigger_chars().contains(t));
                if (word && !t.is_numeric()) || (trigger && !t.is_whitespace()) {
                    self.request_completion(false);
                }
            }
        } else if self.completion.is_some() {
            let ok = self.doc().zip(self.completion.as_ref()).is_some_and(|(d, c)| d.sel.1 >= c.start && d.sel.1 <= d.word_at(c.start).1.max(c.asked_at));
            if !ok {
                self.completion = None;
            }
        }
        if let Some(h) = &self.hover
            && h.at_caret
            && self.doc().is_some_and(|d| d.sel.1 != h.ch)
        {
            self.hover = None;
        }
        if let Some(ch) = out.ctrl_click {
            self.docs[self.active].select((ch, ch), true);
            self.queue.push(Cmd::GoToDefinition);
            self.ctx.request_repaint();
        }
        self.announce_line(out.focused);
        self.track_mouse(out.hover);
    }

    /// Mentions a problem when the caret arrives on its line.
    fn announce_line(&mut self, focused: bool) {
        let Some(d) = self.doc().filter(|_| focused) else { return };
        let now = (d.id, d.line_of(d.sel.1));
        if now == self.caret_line {
            return;
        }
        let first = self.doc_diags().iter().find(|g| g.start.0 == now.1 && g.severity <= 2).map(|g| format!("{}: {}", g.kind(), g.message));
        self.caret_line = now;
        if let Some(t) = first.filter(|_| self.settings.accessibility.announce_problems && self.completion.is_none()) {
            self.say(t);
        }
    }

    fn track_mouse(&mut self, at: Option<usize>) {
        const REST: Duration = Duration::from_millis(450);
        let word = at.and_then(|ch| self.doc().map(|d| d.word_at(ch))).filter(|w| w.0 != w.1);
        if self.mouse_hover.as_ref().map(|m| m.word) != word {
            if self.hover.as_ref().is_some_and(|h| !h.at_caret) {
                self.hover = None;
            }
            self.mouse_hover = word.map(|word| MouseHover { word, since: Instant::now(), asked: false });
        }
        let Some(m) = self.mouse_hover.as_mut().filter(|m| !m.asked) else { return };
        if m.since.elapsed() < REST {
            return self.ctx.request_repaint_after(REST);
        }
        m.asked = true;
        let ch = m.word.0;
        let path = self.doc().and_then(|d| d.path.clone()).unwrap_or_default();
        match self.lsp_position_at(ch, "hoverProvider", None) {
            Some((key, p)) => {
                self.lsp_seq += 1;
                self.lsp.request(&key, "textDocument/hover", p, Ask::Hover { path, seq: self.lsp_seq, explicit: false });
            }
            None => self.show_hover(String::new(), false),
        }
    }
}

fn d_close(l: &mut Lsp, p: &Path) {
    let keys: Vec<_> = l.servers.keys().cloned().collect();
    for k in keys {
        l.did_close(&k, p);
    }
}

pub fn short(p: &Path) -> String {
    p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| p.display().to_string())
}

fn text_edits(d: &Document, v: &Value) -> Vec<(ops::Sel, String)> {
    v.as_array().into_iter().flatten().map(|e| (d.lsp_range(&e["range"]), e["newText"].as_str().unwrap_or("").replace("\r\n", "\n"))).collect()
}

fn fill_tree(out: &mut Vec<TreeRow>, open: &HashSet<PathBuf>, dir: &Path, level: usize) {
    let mut items: Vec<(bool, String, PathBuf)> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| (e.path().is_dir(), e.file_name().to_string_lossy().into_owned(), e.path()))
        .filter(|(_, n, _)| n != ".git")
        .collect();
    items.sort_by_key(|(d, n, _)| (!*d, n.to_lowercase()));
    for (dir, name, path) in items {
        let expand = dir && open.contains(&path) && level < 64;
        out.push(TreeRow { path: path.clone(), name, dir, level });
        if expand {
            fill_tree(out, open, &path, level + 1);
        }
    }
}

fn flatten_symbols(d: &Document, v: &Value, level: usize, out: &mut Vec<PickItem>) {
    for s in v.as_array().into_iter().flatten() {
        let r = [&s["selectionRange"], &s["location"]["range"], &s["range"]].into_iter().find(|r| r.is_object());
        let at = r.map_or(0, |r| d.lsp_range(r).0);
        let detail = format!("{}, line {}", symbol_kind(s["kind"].as_u64().unwrap_or(0)), d.line_of(at) + 1);
        out.push(PickItem { label: format!("{}{}", "  ".repeat(level), s["name"].as_str().unwrap_or("")), detail, action: PickAction::Goto(at) });
        flatten_symbols(d, &s["children"], level + 1, out);
    }
}

fn kind_name(k: u64) -> &'static str {
    const N: [&str; 25] = [
        "text", "method", "function", "constructor", "field", "variable", "class", "interface", "module", "property", "unit", "value", "enum",
        "keyword", "snippet", "color", "file", "reference", "folder", "enum member", "constant", "struct", "event", "operator", "type parameter",
    ];
    N.get((k as usize).wrapping_sub(1)).copied().unwrap_or("text")
}

fn symbol_kind(k: u64) -> &'static str {
    const N: [&str; 26] = [
        "file", "module", "namespace", "package", "class", "method", "property", "field", "constructor", "enum", "interface", "function", "variable",
        "constant", "string", "number", "boolean", "array", "object", "key", "null", "enum member", "struct", "event", "operator", "type parameter",
    ];
    N.get((k as usize).wrapping_sub(1)).copied().unwrap_or("symbol")
}
