//! Every action in the editor is a `Cmd`. Menus, the command palette, the
//! shortcut editor and the key dispatcher are all generated from this table.

use egui::{Key, Modifiers};
use std::collections::BTreeMap;

macro_rules! commands {
    ($($variant:ident, $id:literal, $cat:literal, $title:literal, $key:literal, $term:literal;)*) => {
        #[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
        pub enum Cmd { $($variant),* }
        impl Cmd {
            pub const ALL: &'static [Cmd] = &[$(Cmd::$variant),*];
            /// Stable name used in settings.json.
            pub fn id(self) -> &'static str { match self { $(Cmd::$variant => $id),* } }
            pub fn category(self) -> &'static str { match self { $(Cmd::$variant => $cat),* } }
            pub fn title(self) -> &'static str { match self { $(Cmd::$variant => $title),* } }
            pub fn default_key(self) -> &'static str { match self { $(Cmd::$variant => $key),* } }
            /// Whether the shortcut also fires while the terminal has focus.
            /// Everything else goes to the shell, so Ctrl+W, Ctrl+R etc. keep working there.
            pub fn in_terminal(self) -> bool { match self { $(Cmd::$variant => $term),* } }
        }
    };
}

commands! {
    FileNew, "file.new", "File", "New file", "Ctrl+N", false;
    FileOpen, "file.open", "File", "Open file…", "Ctrl+O", false;
    FolderOpen, "file.openFolder", "File", "Open folder…", "Ctrl+Shift+O", true;
    FileSave, "file.save", "File", "Save", "Ctrl+S", false;
    FileSaveAs, "file.saveAs", "File", "Save as…", "Ctrl+Shift+S", false;
    FileSaveAll, "file.saveAll", "File", "Save all", "Ctrl+Alt+S", true;
    FileClose, "file.close", "File", "Close file", "Ctrl+W", false;
    Quit, "app.quit", "File", "Quit", "Ctrl+Q", false;

    Undo, "edit.undo", "Edit", "Undo", "Ctrl+Z", false;
    Redo, "edit.redo", "Edit", "Redo", "Ctrl+Y", false;
    ToggleComment, "edit.toggleComment", "Edit", "Toggle comment", "Ctrl+/", false;
    DuplicateLine, "edit.duplicateLine", "Edit", "Duplicate line or selection", "Ctrl+D", false;
    DeleteLine, "edit.deleteLine", "Edit", "Delete line", "Ctrl+Shift+K", false;
    MoveLineUp, "edit.moveLineUp", "Edit", "Move line up", "Alt+Up", false;
    MoveLineDown, "edit.moveLineDown", "Edit", "Move line down", "Alt+Down", false;
    SelectLine, "edit.selectLine", "Edit", "Select line", "Ctrl+L", false;
    Indent, "edit.indent", "Edit", "Indent line", "Ctrl+]", false;
    Outdent, "edit.outdent", "Edit", "Outdent line", "Ctrl+[", false;

    Find, "find.inFile", "Find", "Find in file", "Ctrl+F", false;
    Replace, "find.replace", "Find", "Replace in file", "Ctrl+H", false;
    FindNext, "find.next", "Find", "Next match", "F3", false;
    FindPrevious, "find.previous", "Find", "Previous match", "Shift+F3", false;
    FindInFiles, "find.inFolder", "Find", "Find in all files of the folder", "Ctrl+Shift+F", true;

    QuickOpen, "go.file", "Go", "Go to file…", "Ctrl+P", false;
    GoToLine, "go.line", "Go", "Go to line…", "Ctrl+G", false;
    GoToSymbol, "go.symbol", "Go", "Go to symbol in file…", "Ctrl+R", false;
    GoToDefinition, "go.definition", "Go", "Go to definition", "F12", false;
    FindReferences, "go.references", "Go", "Find all references", "Shift+F12", false;
    GoBack, "go.back", "Go", "Go back", "Alt+Left", false;
    GoForward, "go.forward", "Go", "Go forward", "Alt+Right", false;
    NextProblem, "go.nextProblem", "Go", "Next problem", "F8", false;
    PreviousProblem, "go.previousProblem", "Go", "Previous problem", "Shift+F8", false;
    NextFile, "go.nextOpenFile", "Go", "Next open file", "Ctrl+Tab", false;
    PreviousFile, "go.previousOpenFile", "Go", "Previous open file", "Ctrl+Shift+Tab", false;

    Complete, "code.complete", "Code", "Suggest completions", "Ctrl+Space", false;
    AiComplete, "code.aiSuggest", "Code", "Ask AI for a suggestion", "Ctrl+Shift+Space", false;
    AiAccept, "code.aiAccept", "Code", "Insert AI suggestion", "Alt+Enter", false;
    AiToggle, "code.aiToggle", "Code", "Turn AI suggestions on or off", "", true;
    Hover, "code.hover", "Code", "Describe symbol at cursor", "Ctrl+I", false;
    Rename, "code.rename", "Code", "Rename symbol…", "F2", false;
    Format, "code.format", "Code", "Format file", "Alt+Shift+F", false;
    RestartServer, "code.restartServer", "Code", "Restart or reinstall language server", "", true;
    ServerLog, "code.serverLog", "Code", "Show language server log", "", true;

    ToggleTerminal, "terminal.toggle", "Terminal", "Open or close terminal", "Ctrl+T", true;
    NewTerminal, "terminal.new", "Terminal", "New terminal", "Ctrl+Shift+T", true;
    CloseTerminal, "terminal.close", "Terminal", "Close current terminal", "", true;
    ReadTerminal, "terminal.readOutput", "Terminal", "Read terminal output as text", "Ctrl+Shift+R", true;
    TerminalCopy, "terminal.copy", "Terminal", "Copy from terminal", "Ctrl+Shift+C", true;
    TerminalPaste, "terminal.paste", "Terminal", "Paste into terminal", "Ctrl+Shift+V", true;

    Palette, "view.commands", "View", "Run a command…", "Ctrl+Shift+P", true;
    ToggleSidebar, "view.sidebar", "View", "Show or hide sidebar", "Ctrl+B", false;
    FocusExplorer, "view.focusFiles", "View", "Focus file tree", "Ctrl+Shift+E", true;
    Problems, "view.problems", "View", "Show problems", "Ctrl+Shift+M", true;
    NextRegion, "view.nextRegion", "View", "Move focus to next area", "F6", true;
    PreviousRegion, "view.previousRegion", "View", "Move focus to previous area", "Shift+F6", true;
    FocusMenu, "view.focusMenu", "View", "Focus menu bar", "F10", true;
    ToggleTabFocus, "view.tabMovesFocus", "View", "Tab key moves focus instead of indenting", "Ctrl+M", false;
    ToggleWrap, "view.wordWrap", "View", "Toggle word wrap", "Alt+Z", false;
    CycleTheme, "view.nextTheme", "View", "Switch color theme", "", true;
    ZoomIn, "view.zoomIn", "View", "Zoom in", "Ctrl+=", true;
    ZoomOut, "view.zoomOut", "View", "Zoom out", "Ctrl+-", true;
    ZoomReset, "view.zoomReset", "View", "Reset zoom", "Ctrl+0", true;

    Settings, "settings.open", "Settings", "Open settings", "Ctrl+,", true;
    SettingsJson, "settings.openJson", "Settings", "Open settings.json", "Ctrl+Shift+,", true;
    Shortcuts, "settings.shortcuts", "Settings", "Keyboard shortcuts", "F1", true;
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Combo {
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
    pub key: Key,
}

const SYMBOLS: &[(Key, &str)] = &[
    (Key::Comma, ","),
    (Key::Period, "."),
    (Key::Slash, "/"),
    (Key::Backslash, "\\"),
    (Key::Minus, "-"),
    (Key::Plus, "+"),
    (Key::Equals, "="),
    (Key::Semicolon, ";"),
    (Key::Quote, "'"),
    (Key::Backtick, "`"),
    (Key::OpenBracket, "["),
    (Key::CloseBracket, "]"),
    (Key::ArrowUp, "Up"),
    (Key::ArrowDown, "Down"),
    (Key::ArrowLeft, "Left"),
    (Key::ArrowRight, "Right"),
];

impl Combo {
    pub fn parse(s: &str) -> Option<Combo> {
        let mut c = Combo { ctrl: false, shift: false, alt: false, key: Key::A };
        let mut rest = s.trim();
        loop {
            let lower = rest.to_ascii_lowercase();
            if lower.starts_with("ctrl+") {
                c.ctrl = true;
                rest = &rest[5..];
            } else if lower.starts_with("shift+") {
                c.shift = true;
                rest = &rest[6..];
            } else if lower.starts_with("alt+") {
                c.alt = true;
                rest = &rest[4..];
            } else {
                break;
            }
        }
        c.key = SYMBOLS
            .iter()
            .find(|(_, n)| n.eq_ignore_ascii_case(rest))
            .map(|(k, _)| *k)
            .or_else(|| {
                Key::ALL.iter().copied().find(|k| k.name().eq_ignore_ascii_case(rest))
            })?;
        Some(c)
    }

    pub fn from_event(key: Key, m: Modifiers) -> Combo {
        Combo { ctrl: m.ctrl || m.command, shift: m.shift, alt: m.alt, key }
    }

    /// Plain letters can't be shortcuts: they'd make typing impossible.
    pub fn is_usable(&self) -> bool {
        let name = self.key.name();
        let function_key = name.len() > 1 && name.starts_with('F') && name[1..].parse::<u8>().is_ok();
        self.ctrl || self.alt || function_key
    }
}

impl std::fmt::Display for Combo {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        for (on, n) in [(self.ctrl, "Ctrl+"), (self.alt, "Alt+"), (self.shift, "Shift+")] {
            if on {
                f.write_str(n)?;
            }
        }
        let sym = SYMBOLS.iter().find(|(k, _)| *k == self.key).map(|(_, n)| *n);
        f.write_str(sym.unwrap_or(self.key.name()))
    }
}

/// Active shortcuts: defaults with the user's overrides applied.
pub struct Keymap {
    map: Vec<(Combo, Cmd)>,
}

impl Keymap {
    pub fn new(overrides: &BTreeMap<String, String>) -> Self {
        let map = Cmd::ALL
            .iter()
            .filter_map(|&cmd| {
                let s = overrides.get(cmd.id()).map(String::as_str).unwrap_or(cmd.default_key());
                Combo::parse(s).map(|c| (c, cmd))
            })
            .collect();
        Self { map }
    }

    pub fn combo(&self, cmd: Cmd) -> Option<Combo> {
        self.map.iter().find(|(_, c)| *c == cmd).map(|(k, _)| *k)
    }

    pub fn label(&self, cmd: Cmd) -> String {
        self.combo(cmd).map(|c| c.to_string()).unwrap_or_default()
    }

    pub fn conflicts(&self, combo: Combo, except: Cmd) -> Option<Cmd> {
        self.map.iter().find(|(k, c)| *k == combo && *c != except).map(|(_, c)| *c)
    }

    pub fn lookup(&self, key: Key, physical: Option<Key>, m: Modifiers) -> Option<Cmd> {
        let hit = |k: Key| {
            let combo = Combo::from_event(k, m);
            self.map.iter().find(|(c, _)| *c == combo).map(|(_, c)| *c)
        };
        // Shift changes punctuation (Shift+, types "<" or "?"), so when the logical key
        // has no match, fall back to the key's physical position for punctuation.
        hit(key).or_else(|| physical.filter(|p| m.shift && SYMBOLS.iter().any(|(k, _)| k == p)).and_then(hit))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_parse_roundtrip_and_do_not_conflict() {
        let mut seen: Vec<(Combo, Cmd)> = vec![];
        for &cmd in Cmd::ALL {
            if cmd.default_key().is_empty() {
                continue;
            }
            let c = Combo::parse(cmd.default_key()).unwrap_or_else(|| panic!("{cmd:?}"));
            assert!(c.is_usable(), "{cmd:?}");
            assert_eq!(Combo::parse(&c.to_string()), Some(c));
            if let Some((_, other)) = seen.iter().find(|(k, _)| *k == c) {
                panic!("{cmd:?} conflicts with {other:?}");
            }
            seen.push((c, cmd));
        }
    }

    #[test]
    fn requested_shortcuts() {
        let km = Keymap::new(&BTreeMap::new());
        let ctrl = Modifiers { ctrl: true, command: true, ..Default::default() };
        let cs = Modifiers { shift: true, ..ctrl };
        assert_eq!(km.lookup(Key::F, None, ctrl), Some(Cmd::Find));
        assert_eq!(km.lookup(Key::F, None, cs), Some(Cmd::FindInFiles));
        assert_eq!(km.lookup(Key::T, None, ctrl), Some(Cmd::ToggleTerminal));
        assert_eq!(km.lookup(Key::Comma, None, ctrl), Some(Cmd::Settings));
        assert_eq!(km.lookup(Key::Comma, None, cs), Some(Cmd::SettingsJson));
        assert_eq!(km.lookup(Key::Questionmark, Some(Key::Comma), cs), Some(Cmd::SettingsJson));
    }

    #[test]
    fn overrides_and_unbinding() {
        let mut o = BTreeMap::new();
        o.insert("find.inFile".into(), "Ctrl+Alt+J".into());
        o.insert("terminal.toggle".into(), "".into());
        let km = Keymap::new(&o);
        assert_eq!(km.label(Cmd::Find), "Ctrl+Alt+J");
        assert_eq!(km.combo(Cmd::ToggleTerminal), None);
    }
}
