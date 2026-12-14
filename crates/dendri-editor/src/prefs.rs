//! Versioned `workspace.toml` in the platform config directory.
//! Layout, theme, desktop, startup, workspace roots, and keymap (`F8`).

use crate::keymap::{Action, Chord, Keymap, KeymapError};
use dendri_theme::ThemeMode;
use dendri_wm::Mode;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt;
use std::fs::File;
use std::io::Write;
use std::path::{Path, PathBuf};

pub(crate) const PREFS_VERSION: u32 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum StoredMode {
    Floating,
    Dwindle,
}

impl StoredMode {
    #[must_use]
    pub(crate) fn to_wm(self) -> Mode {
        match self {
            Self::Floating => Mode::Floating,
            Self::Dwindle => Mode::Dwindle,
        }
    }

    #[must_use]
    pub(crate) fn from_wm(mode: Mode) -> Self {
        match mode {
            Mode::Floating => Self::Floating,
            Mode::Dwindle => Self::Dwindle,
        }
    }
}

/// One open window on a workspace (`F13`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct WindowPref {
    pub tag: u64,
    #[serde(default)]
    pub x: i32,
    #[serde(default)]
    pub y: i32,
    #[serde(default)]
    pub w: i32,
    #[serde(default)]
    pub h: i32,
    #[serde(default)]
    pub pinned: bool,
    #[serde(default)]
    pub minimized: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct WorkspacePref {
    pub id: u32,
    pub mode: StoredMode,
    /// Tag of the focused window. Absent when the workspace is empty.
    #[serde(default)]
    pub focus_tag: Option<u64>,
    /// Windows open on this workspace, back to front.
    #[serde(default)]
    pub windows: Vec<WindowPref>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum IconMode {
    #[default]
    Grid,
    Rail,
    Hidden,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum StartupBehavior {
    #[default]
    CleanShell,
    BlankProject,
    RestoreSession,
}

/// Provider-agnostic BYOK AI Copilot backend selection (`05-ide-and-roadmap.md` §2 Wave C).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum CopilotProvider {
    #[default]
    LocalOffline,
    OpenAi,
    Anthropic,
    Gemini,
    Ollama,
}

impl CopilotProvider {
    pub(crate) const ALL: [Self; 5] = [
        Self::LocalOffline,
        Self::OpenAi,
        Self::Anthropic,
        Self::Gemini,
        Self::Ollama,
    ];

    #[must_use]
    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::LocalOffline => "Local (Offline)",
            Self::OpenAi => "OpenAI",
            Self::Anthropic => "Anthropic",
            Self::Gemini => "Gemini",
            Self::Ollama => "Ollama (Local)",
        }
    }

    #[must_use]
    pub(crate) const fn default_model(self) -> &'static str {
        match self {
            Self::LocalOffline => "dendri-deterministic-v1",
            Self::OpenAi => "gpt-4o-mini",
            Self::Anthropic => "claude-3-5-sonnet-latest",
            Self::Gemini => "gemini-2.5-flash",
            Self::Ollama => "qwen2.5-coder:7b",
        }
    }

    #[must_use]
    pub(crate) const fn default_endpoint(self) -> &'static str {
        match self {
            Self::LocalOffline => "",
            Self::OpenAi => "https://api.openai.com/v1/chat/completions",
            Self::Anthropic => "https://api.anthropic.com/v1/messages",
            Self::Gemini => {
                "https://generativelanguage.googleapis.com/v1beta/models/gemini-2.5-flash:generateContent"
            }
            Self::Ollama => "http://127.0.0.1:11434/api/generate",
        }
    }

    #[must_use]
    pub(crate) const fn default_api_key_env(self) -> &'static str {
        match self {
            Self::LocalOffline | Self::Ollama => "",
            Self::OpenAi => "OPENAI_API_KEY",
            Self::Anthropic => "ANTHROPIC_API_KEY",
            Self::Gemini => "GEMINI_API_KEY",
        }
    }

    #[must_use]
    pub(crate) const fn requires_api_key(self) -> bool {
        matches!(self, Self::OpenAi | Self::Anthropic | Self::Gemini)
    }
}

/// Non-secret BYOK Copilot preferences persisted in `workspace.toml`.
/// API keys are NEVER stored in this struct or written to disk.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct CopilotPref {
    #[serde(default)]
    pub provider: CopilotProvider,
    #[serde(default)]
    pub model: String,
    #[serde(default)]
    pub endpoint_url: String,
    #[serde(default)]
    pub api_key_env: String,
}

impl Default for CopilotPref {
    fn default() -> Self {
        let provider = CopilotProvider::LocalOffline;
        Self {
            provider,
            model: provider.default_model().to_owned(),
            endpoint_url: provider.default_endpoint().to_owned(),
            api_key_env: provider.default_api_key_env().to_owned(),
        }
    }
}

fn default_font_scale() -> u32 {
    100
}

fn default_backup_count() -> u32 {
    dendri_files::BACKUP_KEEP
}

fn default_true() -> bool {
    true
}

fn default_active_workspace() -> u32 {
    1
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Preferences {
    pub version: u32,
    pub reduce_motion: bool,
    #[serde(default)]
    pub theme: ThemeMode,
    #[serde(default = "default_true")]
    pub canvas_follows_theme: bool,
    #[serde(default = "default_font_scale")]
    pub font_scale: u32,
    #[serde(default)]
    pub icon_mode: IconMode,
    #[serde(default)]
    pub show_desktop_dots: bool,
    #[serde(default)]
    pub startup_behavior: StartupBehavior,
    /// False until Settings writes a startup choice. An unset choice loads the
    /// hash-locked Uno starter in memory (`U11`).
    #[serde(default)]
    pub startup_behavior_set: bool,
    #[serde(default)]
    pub workspace_roots: Vec<String>,
    #[serde(default = "default_backup_count")]
    pub backup_count: u32,
    pub gaps_in: i32,
    pub gaps_out: i32,
    #[serde(default = "default_active_workspace")]
    pub active_workspace: u32,
    pub workspaces: Vec<WorkspacePref>,
    pub keymap: BTreeMap<String, String>,
    #[serde(default)]
    pub copilot: CopilotPref,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            version: PREFS_VERSION,
            reduce_motion: false,
            theme: ThemeMode::System,
            canvas_follows_theme: true,
            font_scale: default_font_scale(),
            icon_mode: IconMode::Grid,
            show_desktop_dots: false,
            startup_behavior: StartupBehavior::CleanShell,
            startup_behavior_set: false,
            workspace_roots: Vec::new(),
            backup_count: default_backup_count(),
            gaps_in: 8,
            gaps_out: 8,
            active_workspace: default_active_workspace(),
            workspaces: vec![
                WorkspacePref {
                    id: 1,
                    mode: StoredMode::Floating,
                    focus_tag: None,
                    windows: Vec::new(),
                },
                WorkspacePref {
                    id: 2,
                    mode: StoredMode::Floating,
                    focus_tag: None,
                    windows: Vec::new(),
                },
                WorkspacePref {
                    id: 3,
                    mode: StoredMode::Floating,
                    focus_tag: None,
                    windows: Vec::new(),
                },
            ],
            keymap: BTreeMap::new(),
            copilot: CopilotPref::default(),
        }
    }
}

impl Preferences {
    pub(crate) fn parse(text: &str) -> Result<Self, PrefsError> {
        let prefs: Self = toml::from_str(text)?;
        prefs.validate()?;
        Ok(prefs)
    }

    pub(crate) fn validate(&self) -> Result<(), PrefsError> {
        if self.version != PREFS_VERSION {
            return Err(PrefsError::Version(self.version));
        }
        if self.gaps_in < 0 || self.gaps_out < 0 {
            return Err(PrefsError::Gaps);
        }
        if !(75..=160).contains(&self.font_scale) {
            return Err(PrefsError::FontScale(self.font_scale));
        }
        if !(1..=5).contains(&self.backup_count) {
            return Err(PrefsError::BackupCount(self.backup_count));
        }
        let count = u32::try_from(self.workspaces.len()).unwrap_or(0);
        if !(1..=9).contains(&count) {
            return Err(PrefsError::Workspaces);
        }
        let mut ids = BTreeMap::new();
        for workspace in &self.workspaces {
            if ids.insert(workspace.id, ()).is_some() || !(1..=count).contains(&workspace.id) {
                return Err(PrefsError::Workspaces);
            }
        }
        if !(1..=count).contains(&self.active_workspace) {
            return Err(PrefsError::Workspaces);
        }
        let _ = keymap_from(self)?;
        Ok(())
    }

    pub(crate) fn load(path: &Path) -> Result<Self, PrefsError> {
        let text = std::fs::read_to_string(path).map_err(|source| PrefsError::Io {
            path: path.display().to_string(),
            source,
        })?;
        Self::parse(&text)
    }

    /// `write temp → sync → rename` beside `path`.
    pub(crate) fn save_atomic(&self, path: &Path) -> Result<(), PrefsError> {
        self.validate()?;
        let text = toml::to_string_pretty(self)?;
        let parent = path.parent().unwrap_or_else(|| Path::new("."));
        std::fs::create_dir_all(parent).map_err(|source| PrefsError::Io {
            path: parent.display().to_string(),
            source,
        })?;
        let file_name = path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("workspace.toml");
        let tmp_path = parent.join(format!(".{file_name}.tmp.{}", std::process::id()));
        let write_res = (|| -> std::io::Result<()> {
            let mut file = File::create(&tmp_path)?;
            file.write_all(text.as_bytes())?;
            file.sync_all()?;
            Ok(())
        })();
        if let Err(source) = write_res {
            let _ = std::fs::remove_file(&tmp_path);
            return Err(PrefsError::Io {
                path: tmp_path.display().to_string(),
                source,
            });
        }
        if let Err(source) = std::fs::rename(&tmp_path, path) {
            let _ = std::fs::remove_file(&tmp_path);
            return Err(PrefsError::Io {
                path: path.display().to_string(),
                source,
            });
        }
        Ok(())
    }

    pub(crate) fn keymap(&self) -> Result<Keymap, PrefsError> {
        keymap_from(self)
    }

    pub(crate) fn write_keymap(&mut self, keymap: &Keymap) {
        self.keymap.clear();
        for (action, _, chord) in keymap.entries() {
            self.keymap
                .insert(action.name().to_owned(), chord_token(chord));
        }
    }
}

fn keymap_from(prefs: &Preferences) -> Result<Keymap, PrefsError> {
    let mut pairs = Vec::new();
    for (name, text) in &prefs.keymap {
        let action = Action::from_name(name)
            .ok_or_else(|| PrefsError::Keymap(KeymapError::UnknownAction(name.clone())))?;
        let chord = Chord::parse(text).map_err(PrefsError::Keymap)?;
        pairs.push((action, chord));
    }
    Keymap::default()
        .with_overrides(&pairs)
        .map_err(PrefsError::Keymap)
}

/// Portable chord token. `primary` means Ctrl or Cmd, so the file is not tied to one OS.
fn chord_token(chord: Chord) -> String {
    let mut parts = Vec::new();
    if chord.super_key {
        parts.push("super");
    }
    if chord.primary {
        parts.push("primary");
    }
    if chord.alt {
        parts.push("alt");
    }
    if chord.shift {
        parts.push("shift");
    }
    parts.push(match chord.key {
        crate::keymap::Key::Digit1 => "1",
        crate::keymap::Key::Digit2 => "2",
        crate::keymap::Key::Digit3 => "3",
        crate::keymap::Key::Digit4 => "4",
        crate::keymap::Key::Digit5 => "5",
        crate::keymap::Key::Digit6 => "6",
        crate::keymap::Key::Digit7 => "7",
        crate::keymap::Key::Digit8 => "8",
        crate::keymap::Key::Digit9 => "9",
        crate::keymap::Key::A => "a",
        crate::keymap::Key::C => "c",
        crate::keymap::Key::E => "e",
        crate::keymap::Key::F => "f",
        crate::keymap::Key::M => "m",
        crate::keymap::Key::N => "n",
        crate::keymap::Key::O => "o",
        crate::keymap::Key::Q => "q",
        crate::keymap::Key::S => "s",
        crate::keymap::Key::T => "t",
        crate::keymap::Key::V => "v",
        crate::keymap::Key::W => "w",
        crate::keymap::Key::X => "x",
        crate::keymap::Key::Y => "y",
        crate::keymap::Key::Z => "z",
        crate::keymap::Key::F4 => "f4",
        crate::keymap::Key::F5 => "f5",
        crate::keymap::Key::F6 => "f6",
        crate::keymap::Key::F10 => "f10",
        crate::keymap::Key::Tab => "tab",
        crate::keymap::Key::Space => "space",
        crate::keymap::Key::Enter => "enter",
        crate::keymap::Key::Backspace => "backspace",
        crate::keymap::Key::Delete => "delete",
        crate::keymap::Key::Left => "left",
        crate::keymap::Key::Right => "right",
        crate::keymap::Key::Up => "up",
        crate::keymap::Key::Down => "down",
    });
    parts.join("+")
}

#[must_use]
pub(crate) fn platform_data_dir() -> Option<PathBuf> {
    directories::ProjectDirs::from("dev", "dendriForge", "dendriForge")
        .map(|dirs| dirs.data_dir().to_path_buf())
}

pub(crate) fn platform_config_file() -> Option<PathBuf> {
    directories::ProjectDirs::from("dev", "dendriForge", "dendriForge")
        .map(|dirs| dirs.config_dir().join("workspace.toml"))
}

#[derive(Debug)]
pub(crate) enum PrefsError {
    Version(u32),
    Gaps,
    FontScale(u32),
    BackupCount(u32),
    Workspaces,
    Keymap(KeymapError),
    Toml(toml::de::Error),
    Serialize(toml::ser::Error),
    Io {
        path: String,
        source: std::io::Error,
    },
}

impl fmt::Display for PrefsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Version(version) => {
                write!(f, "workspace.toml version {version} is not supported")
            }
            Self::Gaps => write!(f, "gaps must be zero or positive"),
            Self::FontScale(scale) => {
                write!(f, "font_scale {scale} must be between 75 and 160")
            }
            Self::BackupCount(count) => {
                write!(f, "backup_count {count} must be between 1 and 5")
            }
            Self::Workspaces => write!(
                f,
                "workspace.toml must list contiguous workspaces 1..=N (1..=9) with a valid active_workspace"
            ),
            Self::Keymap(err) => write!(f, "{err}"),
            Self::Toml(err) => write!(f, "workspace.toml could not be read: {err}"),
            Self::Serialize(err) => write!(f, "workspace.toml could not be written: {err}"),
            Self::Io { path, source } => write!(f, "I/O failure on `{path}`: {source}"),
        }
    }
}

impl std::error::Error for PrefsError {}

impl From<toml::de::Error> for PrefsError {
    fn from(err: toml::de::Error) -> Self {
        Self::Toml(err)
    }
}

impl From<toml::ser::Error> for PrefsError {
    fn from(err: toml::ser::Error) -> Self {
        Self::Serialize(err)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_rejects_unknown_fields_and_startup_behavior() {
        let mut prefs = Preferences::default();
        prefs.write_keymap(&Keymap::default());
        let text = toml::to_string_pretty(&prefs).expect("serialize");
        let loaded = Preferences::parse(&text).expect("parse");
        assert_eq!(loaded.version, PREFS_VERSION);
        assert!(loaded.keymap().expect("keymap").check().is_ok());
        let rejected = format!("{text}\nnot_a_field = 1\n");
        assert!(Preferences::parse(&rejected).is_err());
    }

    #[test]
    fn duplicate_chords_and_bad_version_fail() {
        let raw = r#"
version = 1
reduce_motion = false
gaps_in = 8
gaps_out = 8
[[workspaces]]
id = 1
mode = "floating"
[[workspaces]]
id = 2
mode = "floating"
[[workspaces]]
id = 3
mode = "dwindle"
[keymap]
open = "ctrl+o"
save = "ctrl+o"
"#;
        assert!(Preferences::parse(raw).is_err());
        let bad_version = raw.replace("version = 1", "version = 2");
        assert!(matches!(
            Preferences::parse(&bad_version),
            Err(PrefsError::Version(2))
        ));
    }

    #[test]
    fn atomic_write_round_trips() {
        let dir = tempfile::tempdir().expect("temp");
        let path = dir.path().join("workspace.toml");
        let prefs = Preferences::default();
        prefs.save_atomic(&path).expect("save");
        let loaded = Preferences::load(&path).expect("load");
        assert_eq!(loaded, prefs);
        assert!(!path.with_file_name(".workspace.toml.tmp").exists());
    }

    #[test]
    fn validate_reports_distinct_font_backup_and_workspace_errors() {
        let bad_scale = Preferences {
            font_scale: 50,
            ..Preferences::default()
        };
        assert!(matches!(
            bad_scale.validate(),
            Err(PrefsError::FontScale(50))
        ));

        let bad_backups = Preferences {
            backup_count: 9,
            ..Preferences::default()
        };
        assert!(matches!(
            bad_backups.validate(),
            Err(PrefsError::BackupCount(9))
        ));

        let mut non_contiguous = Preferences::default();
        non_contiguous.workspaces[2].id = 5;
        assert!(matches!(
            non_contiguous.validate(),
            Err(PrefsError::Workspaces)
        ));

        let bad_active = Preferences {
            active_workspace: 4,
            ..Preferences::default()
        };
        assert!(matches!(bad_active.validate(), Err(PrefsError::Workspaces)));
    }
}
