//! Configurable chords. Defaults use Primary (`Ctrl`, `Cmd` on macOS) and never `Super`.
//!
//! Scopes are the shell, the focused app, and the text editor. A text-editor chord is
//! reserved so a shell binding cannot take it while a text field is focused.

use std::collections::BTreeSet;
use std::fmt;

/// Where a chord is active.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Scope {
    Shell,
    FocusedApp,
    TextEditor,
}

/// Key of one chord. Named so prefs can round-trip without egui types.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Key {
    Digit1,
    Digit2,
    Digit3,
    Digit4,
    Digit5,
    Digit6,
    Digit7,
    Digit8,
    Digit9,
    A,
    C,
    E,
    F,
    M,
    N,
    O,
    Q,
    S,
    T,
    V,
    W,
    X,
    Y,
    Z,
    F4,
    F5,
    F6,
    F10,
    Tab,
    Space,
    Enter,
    Backspace,
    Delete,
    Left,
    Right,
    Up,
    Down,
}

impl Key {
    fn parse(name: &str) -> Option<Self> {
        Some(match name {
            "1" => Self::Digit1,
            "2" => Self::Digit2,
            "3" => Self::Digit3,
            "4" => Self::Digit4,
            "5" => Self::Digit5,
            "6" => Self::Digit6,
            "7" => Self::Digit7,
            "8" => Self::Digit8,
            "9" => Self::Digit9,
            "a" => Self::A,
            "c" => Self::C,
            "e" => Self::E,
            "f" => Self::F,
            "m" => Self::M,
            "n" => Self::N,
            "o" => Self::O,
            "q" => Self::Q,
            "s" => Self::S,
            "t" => Self::T,
            "v" => Self::V,
            "w" => Self::W,
            "x" => Self::X,
            "y" => Self::Y,
            "z" => Self::Z,
            "f4" => Self::F4,
            "f5" => Self::F5,
            "f6" => Self::F6,
            "f10" => Self::F10,
            "tab" => Self::Tab,
            "space" => Self::Space,
            "enter" => Self::Enter,
            "backspace" => Self::Backspace,
            "delete" => Self::Delete,
            "left" => Self::Left,
            "right" => Self::Right,
            "up" => Self::Up,
            "down" => Self::Down,
            _ => return None,
        })
    }

    fn label(self) -> &'static str {
        match self {
            Self::Digit1 => "1",
            Self::Digit2 => "2",
            Self::Digit3 => "3",
            Self::Digit4 => "4",
            Self::Digit5 => "5",
            Self::Digit6 => "6",
            Self::Digit7 => "7",
            Self::Digit8 => "8",
            Self::Digit9 => "9",
            Self::A => "A",
            Self::C => "C",
            Self::E => "E",
            Self::F => "F",
            Self::M => "M",
            Self::N => "N",
            Self::O => "O",
            Self::Q => "Q",
            Self::S => "S",
            Self::T => "T",
            Self::V => "V",
            Self::W => "W",
            Self::X => "X",
            Self::Y => "Y",
            Self::Z => "Z",
            Self::F4 => "F4",
            Self::F5 => "F5",
            Self::F6 => "F6",
            Self::F10 => "F10",
            Self::Tab => "Tab",
            Self::Space => "Space",
            Self::Enter => "Enter",
            Self::Backspace => "Backspace",
            Self::Delete => "Delete",
            Self::Left => "Left",
            Self::Right => "Right",
            Self::Up => "Up",
            Self::Down => "Down",
        }
    }
}

/// Modifiers. `primary` is Ctrl on Windows and Linux and Cmd on macOS.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Chord {
    pub primary: bool,
    pub shift: bool,
    pub alt: bool,
    pub super_key: bool,
    pub key: Key,
}

impl Chord {
    const fn new(primary: bool, shift: bool, alt: bool, key: Key) -> Self {
        Self {
            primary,
            shift,
            alt,
            super_key: false,
            key,
        }
    }

    /// Parse `ctrl+shift+s`, `cmd+o`, `alt+left`, or `f5`. `super` is accepted here and rejected by [`Keymap::check`].
    pub(crate) fn parse(text: &str) -> Result<Self, KeymapError> {
        let mut primary = false;
        let mut shift = false;
        let mut alt = false;
        let mut super_key = false;
        let mut key = None;
        if text.is_empty() {
            return Err(KeymapError::BadChord(text.to_owned()));
        }
        for part in text.split('+') {
            let token = part.trim().to_ascii_lowercase();
            if token.is_empty() {
                return Err(KeymapError::BadChord(text.to_owned()));
            }
            match token.as_str() {
                "primary" | "ctrl" | "cmd" => {
                    if primary {
                        return Err(KeymapError::BadChord(text.to_owned()));
                    }
                    primary = true;
                }
                "shift" => {
                    if shift {
                        return Err(KeymapError::BadChord(text.to_owned()));
                    }
                    shift = true;
                }
                "alt" => {
                    if alt {
                        return Err(KeymapError::BadChord(text.to_owned()));
                    }
                    alt = true;
                }
                "super" => {
                    if super_key {
                        return Err(KeymapError::BadChord(text.to_owned()));
                    }
                    super_key = true;
                }
                name => {
                    if key.is_some() {
                        return Err(KeymapError::BadChord(text.to_owned()));
                    }
                    key = Some(
                        Key::parse(name).ok_or_else(|| KeymapError::BadChord(text.to_owned()))?,
                    );
                }
            }
        }
        let Some(key) = key else {
            return Err(KeymapError::BadChord(text.to_owned()));
        };
        Ok(Self {
            primary,
            shift,
            alt,
            super_key,
            key,
        })
    }
}

impl fmt::Display for Chord {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.super_key {
            write!(f, "Super+")?;
        }
        if self.primary {
            write!(f, "{}+", primary_name())?;
        }
        if self.alt {
            write!(f, "Alt+")?;
        }
        if self.shift {
            write!(f, "Shift+")?;
        }
        write!(f, "{}", self.key.label())
    }
}

#[must_use]
pub(crate) fn primary_name() -> &'static str {
    if cfg!(target_os = "macos") {
        "Cmd"
    } else {
        "Ctrl"
    }
}

/// Shell and window-manager commands. [`Action::EditorReserved`] is not rebindable.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Action {
    New,
    Open,
    Save,
    SaveAs,
    ToggleMode,
    SwitchWorkspace1,
    SwitchWorkspace2,
    SwitchWorkspace3,
    Play,
    Pause,
    Step,
    Reset,
    OpenSimulation,
    OpenCodeStudio,
    OpenConsole,
    OpenLadderPlc,
    OpenGrafcet,
    OpenFiles,
    OpenSettings,
    OpenHmi,
    OpenCopilot,
    FocusNext,
    FocusPrev,
    CloseWindow,
    FocusLeft,
    FocusRight,
    FocusUp,
    FocusDown,
    MoveLeft,
    MoveRight,
    MoveUp,
    MoveDown,
    ResizeLeft,
    ResizeRight,
    ResizeUp,
    ResizeDown,
    ToggleFloat,
    Maximize,
    Minimize,
    MoveToWorkspace1,
    MoveToWorkspace2,
    MoveToWorkspace3,
    MoveToWorkspace4,
    MoveToWorkspace5,
    MoveToWorkspace6,
    MoveToWorkspace7,
    MoveToWorkspace8,
    MoveToWorkspace9,
    SnapLeft,
    SnapRight,
    SnapUp,
    SnapDown,
    SnapTopLeft,
    SnapTopRight,
    SnapBottomLeft,
    SnapBottomRight,
    FlipSplit,
    EditorReserved,
}

impl Action {
    #[must_use]
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::New => "new",
            Self::Open => "open",
            Self::Save => "save",
            Self::SaveAs => "save_as",
            Self::ToggleMode => "toggle_mode",
            Self::SwitchWorkspace1 => "switch_workspace_1",
            Self::SwitchWorkspace2 => "switch_workspace_2",
            Self::SwitchWorkspace3 => "switch_workspace_3",
            Self::Play => "play",
            Self::Pause => "pause",
            Self::Step => "step",
            Self::Reset => "reset",
            Self::OpenSimulation => "open_simulation",
            Self::OpenCodeStudio => "open_codestudio",
            Self::OpenConsole => "open_console",
            Self::OpenLadderPlc => "open_ladderplc",
            Self::OpenGrafcet => "open_grafcet",
            Self::OpenFiles => "open_files",
            Self::OpenSettings => "open_settings",
            Self::OpenHmi => "open_hmi",
            Self::OpenCopilot => "open_copilot",
            Self::FocusNext => "focus_next",
            Self::FocusPrev => "focus_prev",
            Self::CloseWindow => "close_window",
            Self::FocusLeft => "focus_left",
            Self::FocusRight => "focus_right",
            Self::FocusUp => "focus_up",
            Self::FocusDown => "focus_down",
            Self::MoveLeft => "move_left",
            Self::MoveRight => "move_right",
            Self::MoveUp => "move_up",
            Self::MoveDown => "move_down",
            Self::ResizeLeft => "resize_left",
            Self::ResizeRight => "resize_right",
            Self::ResizeUp => "resize_up",
            Self::ResizeDown => "resize_down",
            Self::ToggleFloat => "toggle_float",
            Self::Maximize => "maximize",
            Self::Minimize => "minimize",
            Self::MoveToWorkspace1 => "move_to_workspace_1",
            Self::MoveToWorkspace2 => "move_to_workspace_2",
            Self::MoveToWorkspace3 => "move_to_workspace_3",
            Self::MoveToWorkspace4 => "move_to_workspace_4",
            Self::MoveToWorkspace5 => "move_to_workspace_5",
            Self::MoveToWorkspace6 => "move_to_workspace_6",
            Self::MoveToWorkspace7 => "move_to_workspace_7",
            Self::MoveToWorkspace8 => "move_to_workspace_8",
            Self::MoveToWorkspace9 => "move_to_workspace_9",
            Self::SnapLeft => "snap_left",
            Self::SnapRight => "snap_right",
            Self::SnapUp => "snap_up",
            Self::SnapDown => "snap_down",
            Self::SnapTopLeft => "snap_top_left",
            Self::SnapTopRight => "snap_top_right",
            Self::SnapBottomLeft => "snap_bottom_left",
            Self::SnapBottomRight => "snap_bottom_right",
            Self::FlipSplit => "flip_split",
            Self::EditorReserved => "editor_reserved",
        }
    }

    #[must_use]
    pub(crate) fn from_name(name: &str) -> Option<Self> {
        Some(match name {
            "new" => Self::New,
            "open" => Self::Open,
            "save" => Self::Save,
            "save_as" => Self::SaveAs,
            "toggle_mode" => Self::ToggleMode,
            "switch_workspace_1" => Self::SwitchWorkspace1,
            "switch_workspace_2" => Self::SwitchWorkspace2,
            "switch_workspace_3" => Self::SwitchWorkspace3,
            "play" => Self::Play,
            "pause" => Self::Pause,
            "step" => Self::Step,
            "reset" => Self::Reset,
            "open_simulation" => Self::OpenSimulation,
            "open_codestudio" => Self::OpenCodeStudio,
            "open_console" => Self::OpenConsole,
            "open_ladderplc" => Self::OpenLadderPlc,
            "open_grafcet" => Self::OpenGrafcet,
            "open_files" => Self::OpenFiles,
            "open_settings" => Self::OpenSettings,
            "open_hmi" => Self::OpenHmi,
            "open_copilot" => Self::OpenCopilot,
            "focus_next" => Self::FocusNext,
            "focus_prev" => Self::FocusPrev,
            "close_window" => Self::CloseWindow,
            "focus_left" => Self::FocusLeft,
            "focus_right" => Self::FocusRight,
            "focus_up" => Self::FocusUp,
            "focus_down" => Self::FocusDown,
            "move_left" => Self::MoveLeft,
            "move_right" => Self::MoveRight,
            "move_up" => Self::MoveUp,
            "move_down" => Self::MoveDown,
            "resize_left" => Self::ResizeLeft,
            "resize_right" => Self::ResizeRight,
            "resize_up" => Self::ResizeUp,
            "resize_down" => Self::ResizeDown,
            "toggle_float" => Self::ToggleFloat,
            "maximize" => Self::Maximize,
            "minimize" => Self::Minimize,
            "move_to_workspace_1" => Self::MoveToWorkspace1,
            "move_to_workspace_2" => Self::MoveToWorkspace2,
            "move_to_workspace_3" => Self::MoveToWorkspace3,
            "move_to_workspace_4" => Self::MoveToWorkspace4,
            "move_to_workspace_5" => Self::MoveToWorkspace5,
            "move_to_workspace_6" => Self::MoveToWorkspace6,
            "move_to_workspace_7" => Self::MoveToWorkspace7,
            "move_to_workspace_8" => Self::MoveToWorkspace8,
            "move_to_workspace_9" => Self::MoveToWorkspace9,
            "snap_left" => Self::SnapLeft,
            "snap_right" => Self::SnapRight,
            "snap_up" => Self::SnapUp,
            "snap_down" => Self::SnapDown,
            "snap_top_left" => Self::SnapTopLeft,
            "snap_top_right" => Self::SnapTopRight,
            "snap_bottom_left" => Self::SnapBottomLeft,
            "snap_bottom_right" => Self::SnapBottomRight,
            "flip_split" => Self::FlipSplit,
            _ => return None,
        })
    }

    #[must_use]
    pub(crate) const fn is_rebindable(self) -> bool {
        !matches!(self, Self::EditorReserved)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum KeymapError {
    BadChord(String),
    UnknownAction(String),
    NotRebindable(Action),
    Conflict(Conflict),
}

impl fmt::Display for KeymapError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::BadChord(text) => write!(f, "chord `{text}` is not valid"),
            Self::UnknownAction(name) => write!(f, "unknown keymap action `{name}`"),
            Self::NotRebindable(action) => {
                write!(f, "action `{}` cannot be rebound", action.name())
            }
            Self::Conflict(conflict) => write!(f, "{conflict}"),
        }
    }
}

impl std::error::Error for KeymapError {}

/// Why a default or loaded keymap was rejected.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Conflict {
    Duplicate { scope: Scope, chord: Chord },
    HostOs { chord: Chord, reason: &'static str },
    Super { chord: Chord },
}

impl fmt::Display for Conflict {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Duplicate { scope, chord } => {
                write!(f, "duplicate chord {chord} in {scope:?}")
            }
            Self::HostOs { chord, reason } => {
                write!(f, "chord {chord} collides with a host shortcut ({reason})")
            }
            Self::Super { chord } => write!(f, "chord {chord} uses Super"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Binding {
    action: Action,
    scope: Scope,
    chord: Chord,
}

/// The active keymap. Defaults pass [`Keymap::check`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Keymap {
    bindings: Vec<Binding>,
}

impl Default for Keymap {
    fn default() -> Self {
        Self {
            bindings: default_bindings(),
        }
    }
}

impl Keymap {
    /// Fail on duplicate chords in one scope, host-OS chords, and `Super`.
    pub(crate) fn check(&self) -> Result<(), Conflict> {
        let mut seen = BTreeSet::new();
        for binding in &self.bindings {
            if binding.chord.super_key {
                return Err(Conflict::Super {
                    chord: binding.chord,
                });
            }
            if let Some(reason) = host_reason(binding.chord) {
                return Err(Conflict::HostOs {
                    chord: binding.chord,
                    reason,
                });
            }
            if !seen.insert((binding.scope, binding.chord)) {
                return Err(Conflict::Duplicate {
                    scope: binding.scope,
                    chord: binding.chord,
                });
            }
        }
        Ok(())
    }

    /// Replace chords, then run [`Self::check`]. Editor-reserved actions are refused.
    pub(crate) fn with_overrides(&self, pairs: &[(Action, Chord)]) -> Result<Self, KeymapError> {
        let mut next = self.clone();
        for (action, chord) in pairs {
            if !action.is_rebindable() {
                return Err(KeymapError::NotRebindable(*action));
            }
            let Some(binding) = next
                .bindings
                .iter_mut()
                .find(|binding| binding.action == *action)
            else {
                return Err(KeymapError::UnknownAction(action.name().to_owned()));
            };
            binding.chord = *chord;
        }
        next.check().map_err(KeymapError::Conflict)?;
        Ok(next)
    }

    #[cfg(test)]
    #[must_use]
    fn chord_of(&self, action: Action) -> Option<Chord> {
        self.bindings
            .iter()
            .find(|binding| binding.action == action)
            .map(|binding| binding.chord)
    }

    /// Resolve one chord. Text-editor reservations win, then the focused app, then the shell.
    #[must_use]
    pub(crate) fn resolve(
        &self,
        text_focused: bool,
        app_focused: bool,
        chord: Chord,
    ) -> Option<Action> {
        if text_focused && self.find(Scope::TextEditor, chord).is_some() {
            return None;
        }
        if app_focused && let Some(binding) = self.find(Scope::FocusedApp, chord) {
            return Some(binding.action);
        }
        self.find(Scope::Shell, chord).map(|binding| binding.action)
    }

    #[must_use]
    pub(crate) fn entries(&self) -> Vec<(Action, Scope, Chord)> {
        self.bindings
            .iter()
            .filter(|binding| binding.action.is_rebindable())
            .map(|binding| (binding.action, binding.scope, binding.chord))
            .collect()
    }

    fn find(&self, scope: Scope, chord: Chord) -> Option<&Binding> {
        self.bindings
            .iter()
            .find(|binding| binding.scope == scope && binding.chord == chord)
    }
}

fn host_reason(chord: Chord) -> Option<&'static str> {
    host_shortcuts()
        .into_iter()
        .find(|(host, _)| *host == chord)
        .map(|(_, reason)| reason)
}

fn host_shortcuts() -> Vec<(Chord, &'static str)> {
    vec![
        (Chord::new(false, false, true, Key::Tab), "Alt+Tab"),
        (Chord::new(false, true, true, Key::Tab), "Alt+Shift+Tab"),
        (Chord::new(false, false, true, Key::F4), "Alt+F4"),
        (
            Chord {
                primary: true,
                shift: false,
                alt: true,
                super_key: false,
                key: Key::Delete,
            },
            "secure attention",
        ),
        (Chord::new(true, false, true, Key::T), "Ctrl+Alt+T"),
        (Chord::new(true, false, true, Key::Left), "Ctrl+Alt+Left"),
        (Chord::new(true, false, true, Key::Right), "Ctrl+Alt+Right"),
        (Chord::new(true, false, true, Key::Up), "Ctrl+Alt+Up"),
        (Chord::new(true, false, true, Key::Down), "Ctrl+Alt+Down"),
        (
            Chord::new(true, false, false, Key::Space),
            "Ctrl+Space or Cmd+Space",
        ),
    ]
}

fn default_bindings() -> Vec<Binding> {
    let shell = [
        (Action::New, Chord::new(true, false, false, Key::N)),
        (Action::Open, Chord::new(true, false, false, Key::O)),
        (Action::Save, Chord::new(true, false, false, Key::S)),
        (Action::SaveAs, Chord::new(true, true, false, Key::S)),
        (
            Action::ToggleMode,
            Chord::new(true, true, false, Key::Space),
        ),
        (
            Action::SwitchWorkspace1,
            Chord::new(true, false, false, Key::Digit1),
        ),
        (
            Action::SwitchWorkspace2,
            Chord::new(true, false, false, Key::Digit2),
        ),
        (
            Action::SwitchWorkspace3,
            Chord::new(true, false, false, Key::Digit3),
        ),
        (Action::Play, Chord::new(false, false, false, Key::F5)),
        (Action::Pause, Chord::new(false, false, false, Key::F6)),
        (Action::Step, Chord::new(false, false, false, Key::F10)),
        (Action::Reset, Chord::new(true, true, false, Key::F5)),
        (
            Action::OpenSimulation,
            Chord::new(true, false, true, Key::Digit1),
        ),
        (
            Action::OpenCodeStudio,
            Chord::new(true, false, true, Key::Digit2),
        ),
        (
            Action::OpenConsole,
            Chord::new(true, false, true, Key::Digit3),
        ),
        (
            Action::OpenLadderPlc,
            Chord::new(true, false, true, Key::Digit4),
        ),
        (
            Action::OpenGrafcet,
            Chord::new(true, false, true, Key::Digit5),
        ),
        (
            Action::OpenFiles,
            Chord::new(true, false, true, Key::Digit6),
        ),
        (
            Action::OpenSettings,
            Chord::new(true, false, true, Key::Digit7),
        ),
        (Action::OpenHmi, Chord::new(true, false, true, Key::Digit8)),
        (
            Action::OpenCopilot,
            Chord::new(true, false, true, Key::Digit9),
        ),
        (Action::FocusNext, Chord::new(true, false, false, Key::F6)),
        (Action::FocusPrev, Chord::new(true, true, false, Key::F6)),
    ];
    let app = [
        (Action::CloseWindow, Chord::new(true, false, false, Key::F4)),
        (Action::FocusLeft, Chord::new(false, false, true, Key::Left)),
        (
            Action::FocusRight,
            Chord::new(false, false, true, Key::Right),
        ),
        (Action::FocusUp, Chord::new(false, false, true, Key::Up)),
        (Action::FocusDown, Chord::new(false, false, true, Key::Down)),
        (Action::MoveLeft, Chord::new(false, true, false, Key::Left)),
        (
            Action::MoveRight,
            Chord::new(false, true, false, Key::Right),
        ),
        (Action::MoveUp, Chord::new(false, true, false, Key::Up)),
        (Action::MoveDown, Chord::new(false, true, false, Key::Down)),
        (Action::ResizeLeft, Chord::new(true, true, false, Key::Left)),
        (
            Action::ResizeRight,
            Chord::new(true, true, false, Key::Right),
        ),
        (Action::ResizeUp, Chord::new(true, true, false, Key::Up)),
        (Action::ResizeDown, Chord::new(true, true, false, Key::Down)),
        (Action::ToggleFloat, Chord::new(true, true, false, Key::T)),
        (Action::Maximize, Chord::new(true, true, false, Key::Enter)),
        (Action::Minimize, Chord::new(true, false, false, Key::M)),
        (
            Action::MoveToWorkspace1,
            Chord::new(true, true, false, Key::Digit1),
        ),
        (
            Action::MoveToWorkspace2,
            Chord::new(true, true, false, Key::Digit2),
        ),
        (
            Action::MoveToWorkspace3,
            Chord::new(true, true, false, Key::Digit3),
        ),
        (
            Action::MoveToWorkspace4,
            Chord::new(true, true, false, Key::Digit4),
        ),
        (
            Action::MoveToWorkspace5,
            Chord::new(true, true, false, Key::Digit5),
        ),
        (
            Action::MoveToWorkspace6,
            Chord::new(true, true, false, Key::Digit6),
        ),
        (
            Action::MoveToWorkspace7,
            Chord::new(true, true, false, Key::Digit7),
        ),
        (
            Action::MoveToWorkspace8,
            Chord::new(true, true, false, Key::Digit8),
        ),
        (
            Action::MoveToWorkspace9,
            Chord::new(true, true, false, Key::Digit9),
        ),
        (Action::SnapLeft, Chord::new(true, false, true, Key::A)),
        (Action::SnapRight, Chord::new(true, false, true, Key::S)),
        (Action::SnapUp, Chord::new(true, false, true, Key::W)),
        (Action::SnapDown, Chord::new(true, false, true, Key::X)),
        (Action::SnapTopLeft, Chord::new(true, false, true, Key::Q)),
        (Action::SnapTopRight, Chord::new(true, false, true, Key::E)),
        (
            Action::SnapBottomLeft,
            Chord::new(true, false, true, Key::Z),
        ),
        (
            Action::SnapBottomRight,
            Chord::new(true, false, true, Key::C),
        ),
        (Action::FlipSplit, Chord::new(true, true, false, Key::F)),
    ];
    let editor = [Key::C, Key::X, Key::V, Key::Z, Key::Y, Key::A, Key::F];
    let mut bindings = Vec::new();
    for (action, chord) in shell {
        bindings.push(Binding {
            action,
            scope: Scope::Shell,
            chord,
        });
    }
    for (action, chord) in app {
        bindings.push(Binding {
            action,
            scope: Scope::FocusedApp,
            chord,
        });
    }
    for key in editor {
        bindings.push(Binding {
            action: Action::EditorReserved,
            scope: Scope::TextEditor,
            chord: Chord::new(true, false, false, key),
        });
    }
    bindings.push(Binding {
        action: Action::EditorReserved,
        scope: Scope::TextEditor,
        chord: Chord::new(true, true, false, Key::Z),
    });
    for key in [Key::Left, Key::Right, Key::Up, Key::Down] {
        bindings.push(Binding {
            action: Action::EditorReserved,
            scope: Scope::TextEditor,
            chord: Chord::new(true, false, false, key),
        });
        bindings.push(Binding {
            action: Action::EditorReserved,
            scope: Scope::TextEditor,
            chord: Chord::new(true, true, false, key),
        });
        bindings.push(Binding {
            action: Action::EditorReserved,
            scope: Scope::TextEditor,
            chord: Chord::new(false, true, false, key),
        });
    }
    for key in [Key::Backspace, Key::Delete] {
        bindings.push(Binding {
            action: Action::EditorReserved,
            scope: Scope::TextEditor,
            chord: Chord::new(false, false, false, key),
        });
        bindings.push(Binding {
            action: Action::EditorReserved,
            scope: Scope::TextEditor,
            chord: Chord::new(true, false, false, key),
        });
    }
    bindings
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_keymap_has_no_conflicts() {
        let keymap = Keymap::default();
        keymap.check().expect("default keymap");
        for binding in &keymap.bindings {
            assert!(
                !(binding.chord.alt && binding.chord.shift),
                "{} combines Alt and Shift, which macOS uses for text input",
                binding.chord
            );
        }
    }

    #[test]
    fn duplicate_chord_in_one_scope_fails() {
        let defaults = Keymap::default();
        let save = defaults.chord_of(Action::Save).expect("save");
        let err = defaults
            .with_overrides(&[(Action::Open, save)])
            .expect_err("duplicate");
        assert!(matches!(
            err,
            KeymapError::Conflict(Conflict::Duplicate { .. })
        ));
    }

    #[test]
    fn host_shortcut_and_super_fail() {
        let defaults = Keymap::default();
        let alt_tab = Chord::parse("alt+tab").expect("alt+tab");
        let err = defaults
            .with_overrides(&[(Action::Open, alt_tab)])
            .expect_err("host");
        assert!(matches!(
            err,
            KeymapError::Conflict(Conflict::HostOs { .. })
        ));
        let super_a = Chord::parse("super+a").expect("super");
        let err = defaults
            .with_overrides(&[(Action::Open, super_a)])
            .expect_err("super");
        assert!(matches!(err, KeymapError::Conflict(Conflict::Super { .. })));
    }

    #[test]
    fn text_editor_keeps_editing_chords_and_save_still_works() {
        let keymap = Keymap::default();
        let copy = Chord::parse("ctrl+c").expect("copy");
        let save = Chord::parse("ctrl+s").expect("save");
        assert_eq!(keymap.resolve(true, true, copy), None);
        assert_eq!(keymap.resolve(true, true, save), Some(Action::Save));
        let resize = Chord::parse("ctrl+shift+left").expect("resize");
        assert_eq!(keymap.resolve(true, true, resize), None);
        assert_eq!(
            keymap.resolve(false, true, resize),
            Some(Action::ResizeLeft)
        );
    }

    #[test]
    fn ctrl_and_cmd_parse_as_primary() {
        let ctrl = Chord::parse("ctrl+o").expect("ctrl");
        let cmd = Chord::parse("cmd+o").expect("cmd");
        assert_eq!(ctrl, cmd);
        assert!(ctrl.primary);
        assert!(!ctrl.super_key);
    }

    #[test]
    fn action_names_round_trip() {
        let keymap = Keymap::default();
        for (action, _, _) in keymap.entries() {
            assert_eq!(Action::from_name(action.name()), Some(action));
        }
        assert_eq!(Action::from_name("editor_reserved"), None);
        assert_eq!(Action::from_name("files"), None);
    }
}
