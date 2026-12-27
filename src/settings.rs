use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::BTreeMap;
use std::path::PathBuf;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ThemeName {
    Dark,
    Light,
    HighContrast,
}

impl ThemeName {
    pub const ALL: [ThemeName; 3] = [ThemeName::Dark, ThemeName::Light, ThemeName::HighContrast];
    pub fn label(self) -> &'static str {
        match self {
            ThemeName::Dark => "Dark",
            ThemeName::Light => "Light",
            ThemeName::HighContrast => "High contrast",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Editor {
    pub font_size: f32,
    /// Name of an installed monospace font. Empty uses the bundled one.
    pub font_family: String,
    pub tab_size: usize,
    pub insert_spaces: bool,
    pub word_wrap: bool,
    pub line_numbers: bool,
    pub format_on_save: bool,
    /// Add the closing bracket or quote while typing.
    pub auto_close_pairs: bool,
    pub tab_moves_focus: bool,
}

impl Default for Editor {
    fn default() -> Self {
        Self {
            font_size: 15.0,
            font_family: String::new(),
            tab_size: 4,
            insert_spaces: true,
            word_wrap: false,
            line_numbers: true,
            format_on_save: false,
            auto_close_pairs: true,
            tab_moves_focus: false,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct TerminalSettings {
    /// Program to run. Empty uses the system default shell.
    pub shell: String,
    pub font_size: f32,
    pub scrollback_lines: usize,
}

impl Default for TerminalSettings {
    fn default() -> Self {
        Self { shell: String::new(), font_size: 14.0, scrollback_lines: 5000 }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Accessibility {
    pub announce_problems: bool,
    pub announce_terminal_output: bool,
    pub announce_ai_suggestions: bool,
    pub reduce_motion: bool,
}

impl Default for Accessibility {
    fn default() -> Self {
        Self { announce_problems: true, announce_terminal_output: true, announce_ai_suggestions: true, reduce_motion: false }
    }
}

#[derive(Clone, Debug, PartialEq, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ServerOverride {
    pub disabled: bool,
    /// Program and arguments, used instead of the automatic one.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub command: Vec<String>,
    #[serde(skip_serializing_if = "Value::is_null")]
    pub settings: Value,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct LanguageServers {
    pub enabled: bool,
    pub auto_download: bool,
    pub servers: BTreeMap<String, ServerOverride>,
}

impl Default for LanguageServers {
    fn default() -> Self {
        Self { enabled: true, auto_download: true, servers: BTreeMap::new() }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AiProvider {
    Claude,
    Deepseek,
    Gemini,
    Openai,
    /// Any service with an OpenAI-style chat API, such as Ollama or OpenRouter.
    Custom,
}

/// Suggestions from an AI service. The API keys are not here but in keys.json.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct AiCompletion {
    /// Off until the user asks for it, because it sends code to another company.
    pub enabled: bool,
    pub provider: AiProvider,
    /// Empty uses the provider's default.
    pub model: String,
    /// Address of a custom service, up to and including `/v1`.
    pub url: String,
    /// Suggest when typing pauses, not only when asked.
    pub automatic: bool,
    pub delay_ms: usize,
    /// Also send the start of other open files in the same language.
    pub open_files: bool,
}

impl Default for AiCompletion {
    fn default() -> Self {
        Self { enabled: false, provider: AiProvider::Claude, model: String::new(), url: String::new(), automatic: true, delay_ms: 400, open_files: true }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Settings {
    pub theme: ThemeName,
    pub zoom: f32,
    pub editor: Editor,
    pub terminal: TerminalSettings,
    pub accessibility: Accessibility,
    pub language_servers: LanguageServers,
    pub ai_completion: AiCompletion,
    /// Command id -> shortcut. An empty string removes the shortcut.
    pub keybindings: BTreeMap<String, String>,
    /// Keys we don't know are kept, so other versions' settings survive a save.
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            theme: ThemeName::Dark,
            zoom: 1.0,
            editor: Editor::default(),
            terminal: TerminalSettings::default(),
            accessibility: Accessibility::default(),
            language_servers: LanguageServers::default(),
            ai_completion: AiCompletion::default(),
            keybindings: BTreeMap::new(),
            extra: Map::new(),
        }
    }
}

impl Settings {
    pub fn parse(text: &str) -> Result<Settings, String> {
        if text.trim().is_empty() {
            return Ok(Settings::default());
        }
        let mut s: Settings = serde_json::from_str(text).map_err(|e| e.to_string())?;
        s.sanitize();
        Ok(s)
    }

    fn sanitize(&mut self) {
        self.zoom = self.zoom.clamp(0.5, 4.0);
        self.editor.font_size = self.editor.font_size.clamp(8.0, 72.0);
        self.editor.tab_size = self.editor.tab_size.clamp(1, 16);
        self.terminal.font_size = self.terminal.font_size.clamp(8.0, 72.0);
        self.terminal.scrollback_lines = self.terminal.scrollback_lines.clamp(100, 100_000);
        self.ai_completion.delay_ms = self.ai_completion.delay_ms.clamp(100, 5000);
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).unwrap_or_default() + "\n"
    }

    pub fn load() -> (Settings, Option<String>) {
        match std::fs::read_to_string(settings_path()) {
            Ok(t) => match Settings::parse(&t) {
                Ok(s) => (s, None),
                Err(e) => (Settings::default(), Some(e)),
            },
            Err(_) => (Settings::default(), None),
        }
    }

    pub fn save(&self) -> std::io::Result<()> {
        let p = settings_path();
        if let Some(d) = p.parent() {
            std::fs::create_dir_all(d)?;
        }
        std::fs::write(p, self.to_json())
    }
}

pub fn config_dir() -> PathBuf {
    dirs::config_dir().unwrap_or_else(|| PathBuf::from(".")).join("farol")
}

pub fn data_dir() -> PathBuf {
    dirs::data_local_dir().unwrap_or_else(|| PathBuf::from(".")).join("farol")
}

pub fn settings_path() -> PathBuf {
    config_dir().join("settings.json")
}

/// What was open last time.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Session {
    pub folder: Option<PathBuf>,
    pub files: Vec<PathBuf>,
    pub active: Option<PathBuf>,
    pub recent_folders: Vec<PathBuf>,
}

impl Session {
    pub fn load() -> Session {
        std::fs::read_to_string(config_dir().join("session.json"))
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default()
    }
    pub fn save(&self) {
        let _ = std::fs::create_dir_all(config_dir());
        if let Ok(t) = serde_json::to_string_pretty(self) {
            let _ = std::fs::write(config_dir().join("session.json"), t);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn partial_files_use_defaults_and_unknown_keys_survive() {
        let s = Settings::parse(r#"{"theme":"light","editor":{"tabSize":2},"future":{"x":1}}"#).unwrap();
        assert_eq!(s.theme, ThemeName::Light);
        assert_eq!(s.editor.tab_size, 2);
        assert!(s.editor.insert_spaces);
        assert!(s.to_json().contains("future"));
        assert_eq!(Settings::parse(&s.to_json()).unwrap(), s);
    }

    #[test]
    fn errors_say_where() {
        let e = Settings::parse("{\n \"theme\": 3\n}").unwrap_err();
        assert!(e.contains("line 2"), "{e}");
    }

    #[test]
    fn clamps() {
        assert_eq!(Settings::parse(r#"{"editor":{"tabSize":0}}"#).unwrap().editor.tab_size, 1);
    }
}
