//! `DendriEditorApp` — eframe shell over `dendri-wm`.

mod chrome;
mod code;
mod console;
mod copilot;
mod copilot_transport;
mod files;
mod grafcet;
mod highlight;
mod hmi;
mod icons;
mod ladder;
mod live;
mod settings;
mod simulation;

use crate::keymap::{Action, Chord, Key, Keymap};
use crate::prefs::{
    Preferences, StartupBehavior, StoredMode, WindowPref, WorkspacePref, platform_config_file,
    platform_data_dir,
};
use crate::session::{AppKind, Session, SessionError};
use crate::theme;
use dendri_wm::{Rect, Shell, WindowId, WindowRule, WmError, workspace_id};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const TOAST_TTL: Duration = Duration::from_secs(4);

pub(super) struct ToastItem {
    pub(super) text: String,
    pub(super) created: Instant,
}

enum Boot {
    Ready(Shell),
    Failed(String),
}

enum FileRequest {
    New,
    Open,
    Save,
    SaveAs,
    Import,
    ImportFolder,
    PickTemplate,
}

enum ProjectSwitch {
    New,
    Open(PathBuf),
    Reload,
    ImportFolder(PathBuf),
    Quit,
}

#[derive(Clone, Copy)]
enum SimulationStart {
    Play,
    Step,
}

struct BoardPicker {
    start: Option<SimulationStart>,
    use_project_code: bool,
    error: Option<String>,
}

fn first_visual_pou(
    board: &dendri_ast::Board,
    id: dendri_ast::NodeId,
    preferred_view: dendri_ast::AuthoringLanguage,
    name: &str,
    body: dendri_ast::PouBody,
) -> dendri_ast::Pou {
    use dendri_ast::{ObKind, Pou, PouKind};
    let pous = board.program.pous.iter().chain(
        board
            .program
            .modules
            .iter()
            .flat_map(|module| module.pous.iter()),
    );
    let has_main = pous
        .clone()
        .any(|pou| matches!(pou.kind, PouKind::Ob { ob: ObKind::Main }));
    let (name, kind) = if has_main
        || pous
            .clone()
            .any(|pou| pou.name.eq_ignore_ascii_case("OB_MAIN"))
    {
        let names = pous
            .map(|pou| pou.name.to_ascii_lowercase())
            .collect::<BTreeSet<_>>();
        let name = std::iter::once(name.to_owned())
            .chain((2..).map(|suffix| format!("{name}_{suffix}")))
            .find(|candidate| !names.contains(&candidate.to_ascii_lowercase()))
            .unwrap_or_else(|| format!("{name}_{}", id.as_str()));
        (name, PouKind::Fb)
    } else {
        ("OB_MAIN".to_owned(), PouKind::Ob { ob: ObKind::Main })
    };
    Pou {
        id,
        name,
        kind,
        preferred_view: Some(preferred_view),
        params: Vec::new(),
        locals: Vec::new(),
        body,
        span: dendri_span::Span::default(),
    }
}

fn record_save_backup(
    path: &Path,
    bytes: &[u8],
    keep: u32,
) -> Result<(), dendri_project::ProjectError> {
    let failed = |message| dendri_project::ProjectError::Io {
        path: path.display().to_string(),
        source: std::io::Error::other(message),
    };
    let data_dir = platform_data_dir()
        .ok_or_else(|| failed("project backup directory is unavailable".to_owned()))?;
    dendri_files::record_backup(&data_dir, &path.display().to_string(), bytes, keep)
        .map(|_| ())
        .map_err(|error| failed(format!("could not back up previous revision: {error}")))
}

/// Native workstation shell. Geometry comes from [`Shell`]; this type draws it.
pub struct DendriEditorApp {
    boot: Boot,
    session: Session,
    keymap: Keymap,
    prefs: Preferences,
    prefs_path: Option<PathBuf>,
    prefs_writable: bool,
    minimized: BTreeSet<WindowId>,
    notice: Option<String>,
    last_title: String,
    last_bounds: Option<(i32, i32)>,
    pending: Option<FileRequest>,
    pending_switch: Option<ProjectSwitch>,
    board_picker: Option<BoardPicker>,
    closing: bool,
    simulation: simulation::Simulation,
    live: live::LiveSim,
    code: code::CodeStudio,
    console: console::Console,
    ladder: ladder::LadderPlc,
    grafcet: grafcet::Grafcet,
    files: files::Files,
    hmi: hmi::HmiApp,
    copilot: copilot::CopilotApp,
    toasts: Vec<ToastItem>,
    snap_preview: Option<dendri_wm::SnapZone>,
    tile_drag: Option<WindowId>,
    tile_drop: Option<(WindowId, dendri_wm::TileDrop)>,
    root_draft: String,
    settings_page: settings::SettingsPage,
    rebind_action: String,
    rebind_draft: String,
}

impl DendriEditorApp {
    pub fn try_new(cc: &eframe::CreationContext<'_>) -> Self {
        let mut app = Self::load();
        if let Some(message) = theme::apply(
            &cc.egui_ctx,
            app.prefs.theme,
            app.prefs.reduce_motion,
            app.prefs.font_scale,
            files::asset_root().as_deref(),
        ) && app.notice.is_none()
        {
            app.notice = Some(message);
        }
        app
    }

    pub fn set_assets_dir(path: PathBuf) {
        files::set_assets_dir(path);
    }

    fn load() -> Self {
        let path = platform_config_file();
        match path {
            Some(path) if path.is_file() => match Preferences::load(&path) {
                Ok(prefs) => Self::with_preferences(prefs, Some(path), true),
                Err(err) => {
                    let mut app = Self::with_preferences(Preferences::default(), Some(path), false);
                    app.notice = Some(err.to_string());
                    app
                }
            },
            Some(path) => Self::with_preferences(Preferences::default(), Some(path), true),
            None => {
                let mut app = Self::with_preferences(Preferences::default(), None, false);
                app.notice = Some("preferences directory is unavailable".to_owned());
                app
            }
        }
    }

    fn with_preferences(prefs: Preferences, path: Option<PathBuf>, writable: bool) -> Self {
        let keymap = prefs.keymap().unwrap_or_else(|_| Keymap::default());
        let state_path = path.as_ref().map(|path| path.with_file_name("files.toml"));
        let (boot, notice, minimized) = match open_shell(prefs.gaps_in, prefs.gaps_out) {
            Ok(mut shell) => {
                let (notice, minimized) = apply_saved_modes(&mut shell, &prefs);
                (Boot::Ready(shell), notice, minimized)
            }
            Err(err) => (Boot::Failed(err.to_string()), None, BTreeSet::new()),
        };
        let mut app = Self {
            boot,
            session: Session::new(),
            keymap,
            prefs,
            prefs_path: path,
            prefs_writable: writable,
            minimized,
            notice,
            last_title: String::new(),
            last_bounds: None,
            pending: None,
            pending_switch: None,
            board_picker: None,
            closing: false,
            simulation: simulation::Simulation::new(),
            live: live::LiveSim::new(),
            code: code::CodeStudio::new(),
            console: console::Console::new(),
            ladder: ladder::LadderPlc::new(),
            grafcet: grafcet::Grafcet::new(),
            files: files::Files::new(),
            hmi: hmi::HmiApp::new(),
            copilot: copilot::CopilotApp::new(),
            toasts: Vec::new(),
            snap_preview: None,
            tile_drag: None,
            tile_drop: None,
            root_draft: String::new(),
            settings_page: settings::SettingsPage::Appearance,
            rebind_action: String::new(),
            rebind_draft: String::new(),
        };
        if let Some(state_path) = state_path {
            app.files.set_state_path(state_path);
        }
        app.apply_startup();
        app.session.set_sim_readout(0, 0, 100);
        app
    }

    fn apply_startup(&mut self) {
        self.finish_startup(files::asset_root());
    }

    fn finish_startup(&mut self, assets: Option<PathBuf>) {
        if !self.prefs.startup_behavior_set {
            self.load_locked_starter(assets.as_deref());
            return;
        }
        match self.prefs.startup_behavior {
            StartupBehavior::CleanShell => {}
            StartupBehavior::BlankProject => self.session.install_blank(),
            StartupBehavior::RestoreSession => {
                let opened = self
                    .files
                    .recent_labels()
                    .into_iter()
                    .next()
                    .map(|recent| self.files.resolve_recent(&recent))
                    .filter(|path| path.is_file());
                if let Some(path) = opened {
                    let result = self.session.open_path(&path);
                    self.note_open(result);
                } else {
                    self.load_locked_starter(assets.as_deref());
                }
            }
        }
    }

    fn load_locked_starter(&mut self, assets: Option<&Path>) {
        let Some(root) = assets else {
            return;
        };
        let templates = match dendri_files::list_locked_templates(root) {
            Ok(list) => list,
            Err(err) => {
                self.notice = Some(err.to_string());
                return;
            }
        };
        let Some(template) = templates
            .into_iter()
            .find(|item| item.file == "uno-button-led.toml")
        else {
            self.notice = Some("uno-button-led.toml is not in the template lock".to_owned());
            return;
        };
        if let Err(err) = self.session.install_unsaved(&template.path) {
            self.notice = Some(err.to_string());
        }
    }
}

fn open_shell(gaps_in: i32, gaps_out: i32) -> Result<Shell, WmError> {
    let gaps_in = gaps_in.max(0);
    let gaps_out = gaps_out.max(0);
    let bounds = Rect {
        x: 0,
        y: 0,
        w: 1280,
        h: 800,
    };
    match Shell::try_new(bounds, gaps_in, gaps_out) {
        Ok(shell) => Ok(shell),
        Err(_) => Shell::try_new(bounds, 0, 0),
    }
}

fn app_window_rule(kind: AppKind) -> WindowRule {
    match kind {
        AppKind::Simulation => WindowRule {
            min_w: 240,
            min_h: 180,
            preferred_w: 780,
            preferred_h: 520,
            open_floating: false,
            centered: false,
            pin_on_top: false,
        },
        AppKind::CodeStudio => WindowRule {
            min_w: 240,
            min_h: 180,
            preferred_w: 740,
            preferred_h: 500,
            open_floating: false,
            centered: false,
            pin_on_top: false,
        },
        AppKind::Console => WindowRule {
            min_w: 240,
            min_h: 160,
            preferred_w: 660,
            preferred_h: 300,
            open_floating: false,
            centered: false,
            pin_on_top: false,
        },
        AppKind::LadderPlc => WindowRule {
            min_w: 240,
            min_h: 180,
            preferred_w: 760,
            preferred_h: 500,
            open_floating: false,
            centered: false,
            pin_on_top: false,
        },
        AppKind::Grafcet => WindowRule {
            min_w: 240,
            min_h: 180,
            preferred_w: 760,
            preferred_h: 500,
            open_floating: false,
            centered: false,
            pin_on_top: false,
        },
        AppKind::Files => WindowRule {
            min_w: 240,
            min_h: 180,
            preferred_w: 820,
            preferred_h: 520,
            open_floating: false,
            centered: false,
            pin_on_top: false,
        },
        AppKind::Settings => WindowRule::floating_centered(320, 240, 700, 500),
        AppKind::Hmi => WindowRule {
            min_w: 280,
            min_h: 200,
            preferred_w: 840,
            preferred_h: 540,
            open_floating: false,
            centered: false,
            pin_on_top: false,
        },
        AppKind::Copilot => WindowRule {
            min_w: 300,
            min_h: 220,
            preferred_w: 820,
            preferred_h: 520,
            open_floating: false,
            centered: false,
            pin_on_top: false,
        },
    }
}

fn rule_for_tag(tag: u64) -> WindowRule {
    AppKind::from_tag(tag)
        .map(app_window_rule)
        .unwrap_or_else(|| dendri_wm::rule_for(tag, 320, 240))
}

fn apply_saved_modes(
    shell: &mut Shell,
    prefs: &Preferences,
) -> (Option<String>, BTreeSet<WindowId>) {
    let mut minimized = BTreeSet::new();
    let count = u32::try_from(prefs.workspaces.len()).unwrap_or(3);
    if let Err(err) = shell.set_workspace_count(count) {
        return (Some(err.to_string()), minimized);
    }
    for workspace in &prefs.workspaces {
        let Ok(id) = workspace_id(workspace.id) else {
            return (
                Some(format!("unknown workspace {}", workspace.id)),
                minimized,
            );
        };
        if let Err(err) = shell.switch_workspace(id) {
            return (Some(err.to_string()), minimized);
        }
        let Ok(current) = shell.mode() else {
            return (Some("could not read the layout mode".to_owned()), minimized);
        };
        if current != workspace.mode.to_wm()
            && let Err(err) = shell.toggle_mode()
        {
            return (Some(err.to_string()), minimized);
        }
        for window in &workspace.windows {
            let Ok(opened) = shell.open_with_rule(rule_for_tag(window.tag), window.tag) else {
                return (
                    Some(format!("could not restore window {}", window.tag)),
                    minimized,
                );
            };
            restore_window(shell, opened, window);
            if window.minimized {
                minimized.insert(opened);
            }
            if workspace.focus_tag == Some(window.tag) {
                let _ = shell.focus_window(opened);
            }
        }
    }
    let active = workspace_id(prefs.active_workspace).unwrap_or(shell.active_workspace());
    let notice = shell
        .switch_workspace(active)
        .err()
        .map(|err| err.to_string());
    (notice, minimized)
}

fn restore_window(shell: &mut Shell, id: WindowId, window: &WindowPref) {
    let floating = shell
        .layout()
        .ok()
        .and_then(|placed| placed.into_iter().find(|item| item.id == id))
        .is_some_and(|placed| placed.floating);
    if floating {
        if window.w > 0
            && window.h > 0
            && let Some(rect) = shell
                .layout()
                .ok()
                .and_then(|placed| placed.into_iter().find(|item| item.id == id))
                .map(|placed| placed.rect)
        {
            let _ = shell.resize(
                id,
                window.w.saturating_sub(rect.w),
                window.h.saturating_sub(rect.h),
            );
        }
        let origin = shell
            .layout()
            .ok()
            .and_then(|placed| placed.into_iter().find(|item| item.id == id))
            .map(|placed| placed.rect);
        if let Some(rect) = origin {
            let _ = shell.move_by(
                id,
                window.x.saturating_sub(rect.x),
                window.y.saturating_sub(rect.y),
            );
        }
    }
    if window.pinned {
        let _ = shell.toggle_pin(id);
    }
}

impl eframe::App for DendriEditorApp {
    fn persist_egui_memory(&self) -> bool {
        false
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let _ = theme::apply(
            ui.ctx(),
            self.prefs.theme,
            self.prefs.reduce_motion,
            self.prefs.font_scale,
            files::asset_root().as_deref(),
        );
        self.poll_live(Some(ui.ctx()));
        self.sync_code();
        self.sync_console(Some(ui.ctx()));
        self.sync_ladder();
        self.sync_grafcet();
        self.sync_files();
        self.sync_hmi();
        self.sync_copilot();
        self.prune_toasts(ui.ctx());
        if let Some(toast) = self.files.take_toast() {
            self.push_toast(&toast);
        }
        let close_requested = ui.ctx().input(|input| input.viewport().close_requested());
        if close_requested && !self.closing && self.has_unsaved_work(true) {
            ui.ctx()
                .send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.pending_switch = Some(ProjectSwitch::Quit);
        }
        if self.pending_switch.is_none() && self.board_picker.is_none() {
            self.handle_keys(ui.ctx());
        }
        if let Boot::Failed(err) = &self.boot {
            ui.label(format!("The window manager did not start: {err}"));
            return;
        }
        self.top_bar(ui);
        self.status_bar(ui);
        self.dock(ui);
        self.workspace(ui);
        self.publish_title(ui.ctx());
        self.run_pending();
        self.confirm_project_switch(ui.ctx());
        if self.pending_switch.is_none() {
            self.pick_simulation_board(ui.ctx());
        }
    }
}

impl DendriEditorApp {
    fn handle_keys(&mut self, ctx: &egui::Context) {
        let text_focused = ctx.egui_wants_keyboard_input();
        let app_focused = self.app_focused();
        let mut actions = Vec::new();
        let mut undo = false;
        let mut redo = false;
        let mut sim_rotate = false;
        let mut sim_mirror_x = false;
        let mut sim_mirror_y = false;
        let mut sim_delete = false;
        let sim_focused = self.focused_app_kind() == Some(AppKind::Simulation);
        ctx.input(|input| {
            if !text_focused {
                if input.modifiers.command
                    && !input.modifiers.alt
                    && input.key_pressed(egui::Key::Z)
                {
                    if input.modifiers.shift {
                        redo = true;
                    } else {
                        undo = true;
                    }
                } else if input.modifiers.command
                    && !input.modifiers.shift
                    && !input.modifiers.alt
                    && input.key_pressed(egui::Key::Y)
                {
                    redo = true;
                } else if sim_focused
                    && !input.modifiers.command
                    && !input.modifiers.alt
                    && !input.modifiers.shift
                {
                    if input.key_pressed(egui::Key::R) {
                        sim_rotate = true;
                    } else if input.key_pressed(egui::Key::X) {
                        sim_mirror_x = true;
                    } else if input.key_pressed(egui::Key::Y) {
                        sim_mirror_y = true;
                    } else if input.key_pressed(egui::Key::Delete)
                        || input.key_pressed(egui::Key::Backspace)
                    {
                        sim_delete = true;
                    }
                }
            }
            for key in Key::ALL {
                if !input.key_pressed(egui_key(key)) {
                    continue;
                }
                let chord = Chord {
                    primary: input.modifiers.command,
                    shift: input.modifiers.shift,
                    alt: input.modifiers.alt,
                    super_key: false,
                    key,
                };
                if let Some(action) = self.keymap.resolve(text_focused, app_focused, chord) {
                    actions.push(action);
                }
            }
        });
        if undo {
            self.live_undo();
        } else if redo {
            self.live_redo();
        }
        if sim_rotate {
            self.rotate_selected_part();
        } else if sim_mirror_x {
            self.mirror_selected_part(true, false);
        } else if sim_mirror_y {
            self.mirror_selected_part(false, true);
        } else if sim_delete {
            self.delete_selected_scene_item();
        }
        for action in actions {
            self.perform(action);
        }
    }

    fn focused_app_kind(&self) -> Option<AppKind> {
        let id = self.focused_id()?;
        let Boot::Ready(shell) = &self.boot else {
            return None;
        };
        let tag = shell.tag(id).ok()?;
        AppKind::from_tag(tag)
    }

    pub(super) fn live_undo(&mut self) {
        if self.session.undo() {
            self.push_toast("Undid edit");
        }
    }

    pub(super) fn live_redo(&mut self) {
        if self.session.redo() {
            self.push_toast("Redid edit");
        }
    }

    fn app_focused(&self) -> bool {
        let Some(id) = self.focused_id() else {
            return false;
        };
        !self.minimized.contains(&id)
    }

    fn focused_id(&self) -> Option<WindowId> {
        let Boot::Ready(shell) = &self.boot else {
            return None;
        };
        shell.focus().ok().flatten()
    }

    fn perform(&mut self, action: Action) {
        match action {
            Action::New => self.pending = Some(FileRequest::New),
            Action::Open => self.pending = Some(FileRequest::Open),
            Action::Save => self.pending = Some(FileRequest::Save),
            Action::SaveAs => self.pending = Some(FileRequest::SaveAs),
            Action::ToggleMode => {
                self.wm(|shell| shell.toggle_mode());
                self.persist();
            }
            Action::SwitchWorkspace1 => self.switch_to(1),
            Action::SwitchWorkspace2 => self.switch_to(2),
            Action::SwitchWorkspace3 => self.switch_to(3),
            Action::Play => self.live_play(),
            Action::Pause => self.live_pause(),
            Action::Step => self.live_step(),
            Action::Reset => self.live_reset(),
            Action::OpenSimulation => self.open_kind(AppKind::Simulation),
            Action::OpenCodeStudio => self.open_kind(AppKind::CodeStudio),
            Action::OpenConsole => self.open_kind(AppKind::Console),
            Action::OpenLadderPlc => self.open_kind(AppKind::LadderPlc),
            Action::OpenGrafcet => self.open_kind(AppKind::Grafcet),
            Action::OpenFiles => self.open_kind(AppKind::Files),
            Action::OpenSettings => self.open_kind(AppKind::Settings),
            Action::OpenHmi => self.open_kind(AppKind::Hmi),
            Action::OpenCopilot => self.open_kind(AppKind::Copilot),
            Action::FocusNext => self.focus_visible(true),
            Action::FocusPrev => self.focus_visible(false),
            Action::CloseWindow => self.close_focused(),
            Action::FocusLeft => self.wm(|shell| shell.focus_dir(dendri_wm::Direction::Left)),
            Action::FocusRight => self.wm(|shell| shell.focus_dir(dendri_wm::Direction::Right)),
            Action::FocusUp => self.wm(|shell| shell.focus_dir(dendri_wm::Direction::Up)),
            Action::FocusDown => self.wm(|shell| shell.focus_dir(dendri_wm::Direction::Down)),
            Action::MoveLeft => self.move_or_swap(dendri_wm::Direction::Left, -16, 0),
            Action::MoveRight => self.move_or_swap(dendri_wm::Direction::Right, 16, 0),
            Action::MoveUp => self.move_or_swap(dendri_wm::Direction::Up, 0, -16),
            Action::MoveDown => self.move_or_swap(dendri_wm::Direction::Down, 0, 16),
            Action::ResizeLeft => self.resize_focused(-16, 0),
            Action::ResizeRight => self.resize_focused(16, 0),
            Action::ResizeUp => self.resize_focused(0, -16),
            Action::ResizeDown => self.resize_focused(0, 16),
            Action::ToggleFloat => self.on_focused(|shell, id| shell.toggle_float(id)),
            Action::Maximize => self.maximize_or_monocle(),
            Action::Minimize => self.minimize_focused(),
            Action::MoveToWorkspace1 => self.move_focused_to(1),
            Action::MoveToWorkspace2 => self.move_focused_to(2),
            Action::MoveToWorkspace3 => self.move_focused_to(3),
            Action::MoveToWorkspace4 => self.move_focused_to(4),
            Action::MoveToWorkspace5 => self.move_focused_to(5),
            Action::MoveToWorkspace6 => self.move_focused_to(6),
            Action::MoveToWorkspace7 => self.move_focused_to(7),
            Action::MoveToWorkspace8 => self.move_focused_to(8),
            Action::MoveToWorkspace9 => self.move_focused_to(9),
            Action::SnapLeft => self.snap_focused(dendri_wm::SnapZone::LeftHalf),
            Action::SnapRight => self.snap_focused(dendri_wm::SnapZone::RightHalf),
            Action::SnapUp => self.snap_focused(dendri_wm::SnapZone::TopHalf),
            Action::SnapDown => self.snap_focused(dendri_wm::SnapZone::BottomHalf),
            Action::SnapTopLeft => self.snap_focused(dendri_wm::SnapZone::TopLeft),
            Action::SnapTopRight => self.snap_focused(dendri_wm::SnapZone::TopRight),
            Action::SnapBottomLeft => self.snap_focused(dendri_wm::SnapZone::BottomLeft),
            Action::SnapBottomRight => self.snap_focused(dendri_wm::SnapZone::BottomRight),
            Action::FlipSplit => self.on_focused(|shell, id| shell.flip_split(id)),
            Action::EditorReserved => {}
        }
    }

    fn open_kind(&mut self, kind: AppKind) {
        if let Some(id) = self.find_app(kind) {
            self.minimized.remove(&id);
            self.focus_id(id);
            return;
        }
        let rule = app_window_rule(kind);
        let opened = match &mut self.boot {
            Boot::Ready(shell) => {
                let existing = shell.window_ids().map(|ids| ids.len()).unwrap_or(0);
                let result = shell.open_with_rule(rule, kind.tag());
                if let Ok(id) = result
                    && !rule.centered
                    && shell.mode().ok() == Some(dendri_wm::Mode::Floating)
                {
                    let slot = i32::try_from(existing % 8).unwrap_or(0);
                    let dx = 32 + slot.saturating_mul(28);
                    let dy = 24 + slot.saturating_mul(24);
                    let _ = shell.move_by(id, dx, dy);
                }
                result
            }
            Boot::Failed(err) => {
                self.notice = Some(err.clone());
                return;
            }
        };
        match opened {
            Ok(id) => self.focus_id(id),
            Err(err) => self.notice = Some(err.to_string()),
        }
    }

    fn find_tag(&self, tag: u64) -> Option<WindowId> {
        let Boot::Ready(shell) = &self.boot else {
            return None;
        };
        let ids = shell.window_ids().ok()?;
        ids.into_iter().find(|id| shell.tag(*id).ok() == Some(tag))
    }

    fn find_app(&self, kind: AppKind) -> Option<WindowId> {
        let Boot::Ready(shell) = &self.boot else {
            return None;
        };
        let ids = shell.window_ids().ok()?;
        ids.into_iter()
            .find(|id| shell.tag(*id).ok() == Some(kind.tag()))
    }

    fn focus_id(&mut self, id: WindowId) {
        let Boot::Ready(shell) = &mut self.boot else {
            return;
        };
        let Ok(ids) = shell.window_ids() else {
            return;
        };
        if !ids.contains(&id) {
            return;
        }
        if shell.focus_window(id).is_ok() {
            return;
        }
        for _ in 0..ids.len() {
            if shell.focus().ok().flatten() == Some(id) {
                return;
            }
            if shell.focus_next().is_err() {
                return;
            }
        }
    }

    fn close_focused(&mut self) {
        let Some(id) = self.focused_id() else {
            return;
        };
        self.minimized.remove(&id);
        self.wm(|shell| shell.close(id));
    }

    fn focus_visible(&mut self, forward: bool) {
        let count = {
            let Boot::Ready(shell) = &self.boot else {
                return;
            };
            shell.window_ids().map(|ids| ids.len()).unwrap_or(0)
        };
        if count == 0 {
            return;
        }
        for _ in 0..count {
            if forward {
                self.wm(|shell| shell.focus_next());
            } else {
                self.wm(|shell| shell.focus_prev());
            }
            if self
                .focused_id()
                .is_some_and(|id| !self.minimized.contains(&id))
            {
                return;
            }
        }
    }

    fn minimize_id(&mut self, id: WindowId) {
        let focused = self.focused_id() == Some(id);
        self.minimized.insert(id);
        if focused {
            self.focus_visible(true);
        }
    }

    fn minimize_focused(&mut self) {
        let Some(id) = self.focused_id() else {
            return;
        };
        if self.minimized.contains(&id) {
            self.minimized.remove(&id);
        } else {
            self.minimize_id(id);
        }
    }

    fn nudge_focused(&mut self, dx: i32, dy: i32) {
        self.on_focused(|shell, id| shell.move_by(id, dx, dy));
    }

    fn focused_is_floating(&self) -> bool {
        let Some(id) = self.focused_id() else {
            return false;
        };
        self.placed()
            .into_iter()
            .find(|placed| placed.id == id)
            .is_some_and(|placed| placed.floating)
    }

    fn move_or_swap(&mut self, direction: dendri_wm::Direction, dx: i32, dy: i32) {
        if self.focused_is_floating() {
            self.nudge_focused(dx, dy);
        } else {
            self.wm(|shell| shell.swap_dir(direction));
        }
    }

    fn maximize_or_monocle(&mut self) {
        if self.focused_is_floating() {
            self.on_focused(|shell, id| shell.maximize(id));
        } else {
            self.wm(|shell| shell.toggle_monocle().map(|_| ()));
        }
    }

    fn snap_focused(&mut self, zone: dendri_wm::SnapZone) {
        self.on_focused(|shell, id| shell.snap(id, zone));
    }

    fn resize_focused(&mut self, dw: i32, dh: i32) {
        self.on_focused(|shell, id| shell.resize(id, dw, dh));
    }

    fn on_focused(&mut self, op: impl FnOnce(&mut Shell, WindowId) -> Result<(), WmError>) {
        let Some(id) = self.focused_id() else {
            return;
        };
        self.wm(|shell| op(shell, id));
    }

    fn switch_to(&mut self, n: u32) {
        self.wm(|shell| {
            let id = workspace_id(n)?;
            shell.switch_workspace(id)
        });
    }

    fn move_focused_to(&mut self, n: u32) {
        let Some(id) = self.focused_id() else {
            return;
        };
        self.minimized.remove(&id);
        self.wm(|shell| {
            let dest = workspace_id(n)?;
            shell.move_to_workspace(id, dest)
        });
    }

    fn wm(&mut self, op: impl FnOnce(&mut Shell) -> Result<(), WmError>) {
        let result = match &mut self.boot {
            Boot::Ready(shell) => op(shell),
            Boot::Failed(err) => {
                self.notice = Some(err.clone());
                return;
            }
        };
        if let Err(err) = result {
            self.notice = Some(err.to_string());
        }
    }

    fn persist(&mut self) {
        if !self.prefs_writable {
            return;
        }
        let Some(path) = self.prefs_path.clone() else {
            return;
        };
        if let Some(modes) = self.read_modes() {
            self.prefs.workspaces = modes;
        }
        if let Some(active) = self.active_number() {
            self.prefs.active_workspace = active;
        }
        self.prefs.write_keymap(&self.keymap);
        if let Err(err) = self.prefs.save_atomic(&path) {
            self.notice = Some(err.to_string());
        }
    }

    fn active_number(&self) -> Option<u32> {
        let Boot::Ready(shell) = &self.boot else {
            return None;
        };
        Some(shell.active_workspace().number())
    }

    fn read_modes(&mut self) -> Option<Vec<WorkspacePref>> {
        let numbers = self.workspace_numbers();
        let minimized = self.minimized.clone();
        let Boot::Ready(shell) = &mut self.boot else {
            return None;
        };
        let active = shell.active_workspace();
        let mut modes = Vec::new();
        for n in &numbers {
            let Ok(id) = workspace_id(*n) else {
                continue;
            };
            if shell.switch_workspace(id).is_err() {
                continue;
            }
            let Ok(mode) = shell.mode() else {
                continue;
            };
            let Ok(ids) = shell.window_ids() else {
                continue;
            };
            let placed = shell.layout().unwrap_or_default();
            let focus_tag = shell
                .focus()
                .ok()
                .flatten()
                .and_then(|focused| shell.tag(focused).ok());
            let mut windows = Vec::new();
            for window_id in ids {
                let Ok(tag) = shell.tag(window_id) else {
                    continue;
                };
                let rect = placed
                    .iter()
                    .find(|item| item.id == window_id)
                    .map(|item| item.rect);
                let pinned = placed
                    .iter()
                    .find(|item| item.id == window_id)
                    .is_some_and(|item| item.pinned);
                windows.push(WindowPref {
                    tag,
                    x: rect.map(|rect| rect.x).unwrap_or(0),
                    y: rect.map(|rect| rect.y).unwrap_or(0),
                    w: rect.map(|rect| rect.w).unwrap_or(0),
                    h: rect.map(|rect| rect.h).unwrap_or(0),
                    pinned,
                    minimized: minimized.contains(&window_id),
                });
            }
            modes.push(WorkspacePref {
                id: *n,
                mode: StoredMode::from_wm(mode),
                focus_tag,
                windows,
            });
        }
        let _ = shell.switch_workspace(active);
        if modes.len() == numbers.len() && !modes.is_empty() {
            Some(modes)
        } else {
            None
        }
    }

    fn poll_live(&mut self, ctx: Option<&egui::Context>) {
        if let Some(ctx) = ctx {
            self.live.set_repaint(ctx.clone());
        }
        let generation = self.session.simulation_generation();
        if self.live.generation() != generation {
            let had_prior = self.live.generation() != u64::MAX;
            let running = self.session.run_state() == crate::session::RunState::Running;
            if had_prior {
                self.simulation.clear_snapshot();
                self.console.clear_live();
                self.hmi.clear_live();
            }
            match self.session.project().cloned() {
                Some(project) => {
                    self.live.load(project, generation);
                    if running {
                        self.live.play();
                    }
                }
                None => {
                    self.live.clear(generation);
                    if running {
                        self.session.pause();
                    }
                }
            }
        }
        let poll = self.live.poll();
        if poll.reset_logs {
            self.console.clear_live();
        }
        if !poll.serial.is_empty() || !poll.diagnostics.is_empty() {
            self.console.append_live(poll.serial, poll.diagnostics);
        }
        if let Some(fault) = poll.fault {
            self.notice = Some(fault);
            self.session.pause();
            self.live.pause();
        }
        if let Some(telemetry) = poll.telemetry {
            self.hmi
                .publish_telemetry(std::sync::Arc::clone(&telemetry));
            let new_fault = self.simulation.publish_telemetry(telemetry);
            if let Some(msg) = new_fault {
                self.push_toast(&msg);
            }
        }
        if let Some(snap) = poll.snapshot {
            self.publish_snapshot(snap);
        }
    }

    fn request_simulation_start(&mut self, start: SimulationStart) {
        let Some(project) = self.session.project() else {
            self.notice = Some("no open project".to_owned());
            return;
        };
        let running_project_code =
            self.session.authoring_board_id().is_none() && project.source.is_some();
        if running_project_code || (project.boards.is_empty() && project.components.is_empty()) {
            self.open_board_picker(Some(start));
        } else {
            self.start_simulation(start);
        }
    }

    fn start_simulation(&mut self, start: SimulationStart) {
        self.notice = None;
        match start {
            SimulationStart::Play => {
                self.session.play();
                self.poll_live(None);
                self.live.play();
            }
            SimulationStart::Step => {
                self.session.step();
                self.session.pause();
                self.poll_live(None);
                self.live.step();
            }
        }
    }

    fn live_play(&mut self) {
        self.request_simulation_start(SimulationStart::Play);
    }

    fn live_pause(&mut self) {
        self.session.pause();
        self.live.pause();
    }

    pub(super) fn live_stop(&mut self) {
        self.session.stop();
        self.live.pause();
    }

    fn live_step(&mut self) {
        self.request_simulation_start(SimulationStart::Step);
    }

    fn live_reset(&mut self) {
        self.session.reset();
        self.poll_live(None);
        self.live.reset();
    }

    fn publish_title(&mut self, ctx: &egui::Context) {
        let title = self.session.window_title();
        if title != self.last_title {
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title.clone()));
            self.last_title = title;
        }
    }

    fn run_pending(&mut self) {
        let Some(request) = self.pending.take() else {
            return;
        };
        match request {
            FileRequest::New => self.request_project_switch(ProjectSwitch::New),
            FileRequest::Open => {
                if let Some(path) = pick_open() {
                    self.request_project_switch(ProjectSwitch::Open(path));
                }
            }
            FileRequest::Save => {
                self.save_active_project(false);
            }
            FileRequest::SaveAs => {
                self.save_active_project(true);
            }
            FileRequest::Import => {
                if let Some(path) = pick_source() {
                    let _ = self.import_source(&path, true);
                }
            }
            FileRequest::ImportFolder => {
                if let Some(dir) = pick_folder() {
                    self.request_project_switch(ProjectSwitch::ImportFolder(dir));
                }
            }
            FileRequest::PickTemplate => {
                if let Some(path) = pick_open() {
                    self.files.set_template(path);
                    let _ = self.files.new_from_held_template(true);
                }
            }
        }
    }

    fn save_active_project(&mut self, save_as: bool) -> bool {
        let backups = self.prefs.backup_count;
        let archive = |path: &Path, bytes: &[u8]| record_save_backup(path, bytes, backups);
        let result = if !save_as && self.session.path().is_some() {
            self.session.save(archive)
        } else if let Some(path) = pick_save(&self.session.suggested_file_name()) {
            self.session.save_as(&path, archive)
        } else {
            return false;
        };
        let saved = result.is_ok();
        self.note_session(result);
        // Move the draft identity before any subsequent transition to a different project.
        if saved {
            self.sync_code();
        }
        saved
    }

    fn has_unsaved_work(&self, quitting: bool) -> bool {
        self.session.is_dirty() || self.code.has_pending_drafts(quitting)
    }

    fn request_project_switch(&mut self, request: ProjectSwitch) {
        if self.has_unsaved_work(false) {
            self.pending_switch = Some(request);
        } else {
            self.switch_project(request);
        }
    }

    fn switch_project(&mut self, request: ProjectSwitch) {
        self.board_picker = None;
        match request {
            ProjectSwitch::New => {
                self.session.new_project();
                self.files.acknowledge(None);
                self.notice = None;
                self.push_toast("New project");
            }
            ProjectSwitch::Open(path) => {
                let result = self.session.open_path(&path);
                self.note_open(result);
            }
            ProjectSwitch::Reload => {
                let _ = self.reload_disk();
            }
            ProjectSwitch::ImportFolder(path) => {
                let _ = self.import_folder(&path);
            }
            ProjectSwitch::Quit => self.closing = true,
        }
    }

    fn confirm_project_switch(&mut self, ctx: &egui::Context) {
        if self.pending_switch.is_none() {
            return;
        }
        let result = egui::Modal::new(egui::Id::unique("confirm_project_switch")).show(ctx, |ui| {
            ui.heading("Unsaved work");
            if matches!(self.pending_switch, Some(ProjectSwitch::Quit)) {
                ui.label("Closing the application discards unsaved edits and code drafts.");
            } else {
                ui.label("Switching projects discards unsaved project edits. Drafts for saved projects can be reopened in this session.");
            }
            ui.horizontal(|ui| {
                let cancel = ui.button("Cancel").clicked();
                let save = ui.button("Save project and continue").clicked();
                let discard = ui.button("Continue without saving").clicked();
                (cancel, save, discard)
            }).inner
        });
        let (cancel, save, discard) = result.inner;
        if cancel || result.should_close() {
            self.pending_switch = None;
        } else if (discard || (save && self.save_active_project(false)))
            && let Some(request) = self.pending_switch.take()
        {
            self.switch_project(request);
            if self.closing {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        }
    }

    fn raise_window(&mut self, id: WindowId) {
        self.focus_id(id);
    }

    fn push_toast(&mut self, text: &str) {
        if self.toasts.last().is_some_and(|last| last.text == text) {
            if let Some(last) = self.toasts.last_mut() {
                last.created = Instant::now();
            }
            return;
        }
        self.toasts.push(ToastItem {
            text: text.to_owned(),
            created: Instant::now(),
        });
        if self.toasts.len() > 4 {
            self.toasts.remove(0);
        }
    }

    fn prune_toasts(&mut self, ctx: &egui::Context) {
        let now = Instant::now();
        self.toasts
            .retain(|item| now.saturating_duration_since(item.created) < TOAST_TTL);
        if let Some(soonest) = self
            .toasts
            .iter()
            .filter_map(|item| TOAST_TTL.checked_sub(now.saturating_duration_since(item.created)))
            .min()
        {
            ctx.request_repaint_after(soonest);
        }
    }

    fn note_open(&mut self, result: Result<(), SessionError>) {
        match result {
            Ok(()) => {
                self.notice = None;
                let path = self.session.path().map(std::path::Path::to_path_buf);
                self.files.acknowledge(path.as_deref());
                if let Some(path) = path.as_deref() {
                    self.files.note_opened(&path.display().to_string());
                }
            }
            Err(err) => self.notice = Some(err.to_string()),
        }
    }

    fn note_session(&mut self, result: Result<(), SessionError>) {
        match result {
            Ok(()) => {
                self.notice = None;
                let path = self.session.path().map(std::path::Path::to_path_buf);
                self.files.acknowledge(path.as_deref());
                self.push_toast("Saved");
            }
            Err(err) => {
                if let SessionError::Project(dendri_project::ProjectError::RevisionConflict(target)) =
                    &err
                    && self.session.path().is_some_and(|path| {
                        path == Path::new(target)
                            || std::fs::canonicalize(path)
                                .is_ok_and(|path| path == Path::new(target))
                    })
                {
                    self.files.mark_conflict(&err.to_string());
                }
                self.notice = Some(err.to_string());
            }
        }
    }

    fn sync_bounds(&mut self, size: egui::Vec2) {
        let w = px_extent(size.x);
        let h = px_extent(size.y);
        if self.last_bounds == Some((w, h)) {
            return;
        }
        let bounds = Rect { x: 0, y: 0, w, h };
        let gaps_in = self.prefs.gaps_in;
        let gaps_out = self.prefs.gaps_out;
        let fitted = match &mut self.boot {
            Boot::Ready(shell) => match shell.set_bounds(bounds) {
                Ok(()) => match shell.set_gaps(gaps_in, gaps_out) {
                    Ok(()) => Ok(()),
                    Err(_) => match shell.set_gaps(0, 0) {
                        Ok(()) => Err(WmError::BadBounds),
                        Err(err) => Err(err),
                    },
                },
                Err(err) => Err(err),
            },
            Boot::Failed(_) => return,
        };
        match fitted {
            Ok(()) => self.last_bounds = Some((w, h)),
            Err(WmError::BadBounds) => {
                self.last_bounds = Some((w, h));
                self.notice = Some("saved gaps do not fit this window".to_owned());
            }
            Err(err) => self.notice = Some(err.to_string()),
        }
    }
}

fn pick_open() -> Option<PathBuf> {
    rfd::FileDialog::new()
        .set_title("Open project")
        .add_filter("dendriForge project", &["toml"])
        .pick_file()
}

fn pick_source() -> Option<PathBuf> {
    rfd::FileDialog::new()
        .set_title("Import source")
        .add_filter(
            "project or source",
            &["toml", "cpp", "h", "hpp", "ino", "st", "py", "rs"],
        )
        .pick_file()
}

fn pick_folder() -> Option<PathBuf> {
    rfd::FileDialog::new()
        .set_title("Import modular project folder")
        .pick_folder()
}

fn pick_save(suggested: &str) -> Option<PathBuf> {
    rfd::FileDialog::new()
        .set_title("Save project")
        .set_file_name(suggested)
        .add_filter("dendriForge project", &["toml"])
        .save_file()
}

fn egui_key(key: Key) -> egui::Key {
    match key {
        Key::Digit1 => egui::Key::Num1,
        Key::Digit2 => egui::Key::Num2,
        Key::Digit3 => egui::Key::Num3,
        Key::Digit4 => egui::Key::Num4,
        Key::Digit5 => egui::Key::Num5,
        Key::Digit6 => egui::Key::Num6,
        Key::Digit7 => egui::Key::Num7,
        Key::Digit8 => egui::Key::Num8,
        Key::Digit9 => egui::Key::Num9,
        Key::A => egui::Key::A,
        Key::C => egui::Key::C,
        Key::E => egui::Key::E,
        Key::F => egui::Key::F,
        Key::M => egui::Key::M,
        Key::N => egui::Key::N,
        Key::O => egui::Key::O,
        Key::Q => egui::Key::Q,
        Key::S => egui::Key::S,
        Key::T => egui::Key::T,
        Key::V => egui::Key::V,
        Key::W => egui::Key::W,
        Key::X => egui::Key::X,
        Key::Y => egui::Key::Y,
        Key::Z => egui::Key::Z,
        Key::F4 => egui::Key::F4,
        Key::F5 => egui::Key::F5,
        Key::F6 => egui::Key::F6,
        Key::F10 => egui::Key::F10,
        Key::Tab => egui::Key::Tab,
        Key::Space => egui::Key::Space,
        Key::Enter => egui::Key::Enter,
        Key::Backspace => egui::Key::Backspace,
        Key::Delete => egui::Key::Delete,
        Key::Left => egui::Key::ArrowLeft,
        Key::Right => egui::Key::ArrowRight,
        Key::Up => egui::Key::ArrowUp,
        Key::Down => egui::Key::ArrowDown,
    }
}

fn px_extent(value: f32) -> i32 {
    if !value.is_finite() || value < 1.0 {
        return 1;
    }
    let clamped = value.min(8192.0).floor();
    i32::from(clamped as u16).max(1)
}

pub(super) fn px_delta(value: f32) -> i32 {
    if !value.is_finite() {
        return 0;
    }
    let clamped = value.clamp(-2048.0, 2048.0).round();
    let negative = clamped < 0.0;
    let magnitude = if negative { -clamped } else { clamped };
    let whole = i32::from(magnitude as u16);
    if negative { -whole } else { whole }
}

impl Key {
    const ALL: [Self; 37] = [
        Self::Digit1,
        Self::Digit2,
        Self::Digit3,
        Self::Digit4,
        Self::Digit5,
        Self::Digit6,
        Self::Digit7,
        Self::Digit8,
        Self::Digit9,
        Self::A,
        Self::C,
        Self::E,
        Self::F,
        Self::M,
        Self::N,
        Self::O,
        Self::Q,
        Self::S,
        Self::T,
        Self::V,
        Self::W,
        Self::X,
        Self::Y,
        Self::Z,
        Self::F4,
        Self::F5,
        Self::F6,
        Self::F10,
        Self::Tab,
        Self::Space,
        Self::Enter,
        Self::Backspace,
        Self::Delete,
        Self::Left,
        Self::Right,
        Self::Up,
        Self::Down,
    ];
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keymap::Action;
    use crate::prefs::Preferences;
    use dendri_wm::Mode;

    fn app() -> DendriEditorApp {
        DendriEditorApp::with_preferences(Preferences::default(), None, false)
    }

    #[test]
    fn new_blank_project_works_from_shortcut_file_menu_and_files() {
        use egui_kittest::kittest::Queryable;

        let template = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../assets/templates/uno-button-led.toml");
        let mut harness = egui_kittest::Harness::builder()
            .with_size(egui::vec2(1280.0, 800.0))
            .build_eframe(|_cc| {
                let mut app = app();
                app.session.open_path(&template).unwrap();
                let mut edited = app.session.project().unwrap().clone();
                edited.meta.name = "Unsaved name".to_owned();
                app.session.install_project(edited);
                app
            });
        let assert_blank = |app: &DendriEditorApp| {
            let project = app.session.project().unwrap();
            assert!(
                project.boards.is_empty()
                    && project.components.is_empty()
                    && project.wires.is_empty()
            );
            assert!(app.session.path().is_none());
            assert!(app.session.board_profile().is_none());
        };
        let _ = harness.run_ok();
        let shortcut = egui::Modifiers {
            command: true,
            ctrl: true,
            ..Default::default()
        };
        harness.key_press_modifiers(shortcut, egui::Key::N);
        let _ = harness.run_ok();
        harness.get_by_label("Cancel").click();
        let _ = harness.run_ok();
        assert_eq!(harness.state().session.project_name(), "Unsaved name");
        assert!(harness.state().session.is_dirty());
        harness.key_press_modifiers(shortcut, egui::Key::N);
        let _ = harness.run_ok();
        harness.get_by_label("Continue without saving").click();
        let _ = harness.run_ok();
        assert_blank(harness.state());

        harness.state_mut().session.open_path(&template).unwrap();
        let _ = harness.run_ok();
        harness.get_by_label("File").click();
        let _ = harness.run_ok();
        assert!(harness.query_by_label("New from Template…").is_some());
        harness.get_by_label("New").click();
        let _ = harness.run_ok();
        assert_blank(harness.state());

        let editor = harness.state_mut();
        editor.session.open_path(&template).unwrap();
        editor.perform(Action::OpenFiles);
        let _ = harness.run_ok();
        harness.get_by_label("New").click();
        let _ = harness.run_ok();
        assert_blank(harness.state());
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("blank.toml");
        harness
            .state_mut()
            .session
            .save_as(&path, |_, _| unreachable!())
            .unwrap();
        let mut reopened = app();
        reopened.session.open_path(&path).unwrap();
        assert_eq!(
            harness.state().session.project(),
            reopened.session.project()
        );
    }

    #[test]
    fn play_blocks_unsafe_parameters_and_keeps_the_open_project_editable() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("invalid.toml");
        let template = include_str!("../../../../assets/templates/esp32-micropython-blink.toml");
        for invalid in ["220 Ohm", "-1"] {
            let text = template.replace(r#"r_ohm = "220""#, &format!(r#"r_ohm = "{invalid}""#));
            std::fs::write(&path, text).unwrap();
            let mut app = app();
            app.session.open_path(&path).expect("schema still opens");
            app.perform(Action::Play);
            let deadline = Instant::now() + Duration::from_secs(3);
            while app.notice.is_none() && Instant::now() < deadline {
                app.poll_live(None);
                std::thread::sleep(Duration::from_millis(10));
            }
            assert!(
                app.notice
                    .as_deref()
                    .is_some_and(|s| s.contains("ERR_TYPE_MISMATCH") && s.contains("r_ohm"))
            );
            assert_eq!(app.session.run_state(), crate::session::RunState::Paused);
            assert_eq!(app.session.status_text(None).clock, "00:00:00.000");
            let mut repaired = app.session.project().unwrap().clone();
            repaired
                .components
                .iter_mut()
                .find(|c| c.profile == "resistor")
                .unwrap()
                .params
                .insert("r_ohm".to_owned(), "220".to_owned());
            app.session.install_project(repaired);
            assert!(app.session.is_dirty());
            app.perform(Action::Step);
            let deadline = Instant::now() + Duration::from_secs(3);
            while app.session.status_text(None).clock == "00:00:00.000" && Instant::now() < deadline
            {
                app.poll_live(None);
                std::thread::sleep(Duration::from_millis(10));
            }
            assert_ne!(app.session.status_text(None).clock, "00:00:00.000");
            assert!(app.notice.is_none(), "{:?}", app.notice);
        }
    }

    #[test]
    fn play_publishes_a_snapshot_and_pause_stops_the_clock() {
        let mut app = app();
        let template = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../assets/templates/uno-button-led.toml");
        app.session.open_path(&template).expect("template");
        app.perform(Action::Play);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
        let mut clock = app.session.status_text(None).clock;
        while clock == "00:00:00.000" && std::time::Instant::now() < deadline {
            app.poll_live(None);
            std::thread::sleep(std::time::Duration::from_millis(20));
            clock = app.session.status_text(None).clock;
        }
        assert_ne!(clock, "00:00:00.000");
        app.perform(Action::Pause);
        std::thread::sleep(std::time::Duration::from_millis(50));
        app.poll_live(None);
        let frozen = app.session.status_text(None).clock;
        std::thread::sleep(std::time::Duration::from_millis(80));
        app.poll_live(None);
        assert_eq!(app.session.status_text(None).clock, frozen);
        app.perform(Action::Reset);
        let reset_deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
        while app.session.status_text(None).clock != "00:00:00.000"
            && std::time::Instant::now() < reset_deadline
        {
            app.poll_live(None);
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        assert_eq!(app.session.status_text(None).clock, "00:00:00.000");
    }

    #[test]
    fn workspace_window_set_survives_a_restart() {
        let dir = tempfile::tempdir().expect("temp");
        let path = dir.path().join("workspace.toml");
        let mut app =
            DendriEditorApp::with_preferences(Preferences::default(), Some(path.clone()), true);
        app.perform(Action::OpenSimulation);
        let sim = {
            let Boot::Ready(shell) = &app.boot else {
                panic!("shell");
            };
            shell
                .window_ids()
                .expect("ids")
                .into_iter()
                .next()
                .expect("simulation")
        };
        app.minimized.insert(sim);
        app.perform(Action::SwitchWorkspace2);
        app.perform(Action::OpenConsole);
        app.persist();
        let loaded = Preferences::load(&path).expect("load");
        let again = DendriEditorApp::with_preferences(loaded, Some(path), true);
        let Boot::Ready(shell) = &again.boot else {
            panic!("shell");
        };
        assert_eq!(shell.active_workspace().number(), 2);
        let tags: Vec<u64> = shell
            .window_ids()
            .expect("ids")
            .into_iter()
            .filter_map(|id| shell.tag(id).ok())
            .collect();
        assert_eq!(tags, vec![crate::session::AppKind::Console.tag()]);
        let ws1 = dendri_wm::workspace_id(1).expect("workspace");
        let mut shell = shell.clone();
        shell.switch_workspace(ws1).expect("switch");
        let restored: Vec<u64> = shell
            .window_ids()
            .expect("ids")
            .into_iter()
            .filter_map(|id| shell.tag(id).ok())
            .collect();
        assert_eq!(restored, vec![crate::session::AppKind::Simulation.tag()]);
        let sim_id = shell
            .window_ids()
            .expect("ids")
            .into_iter()
            .next()
            .expect("id");
        assert!(again.minimized.contains(&sim_id));
    }

    #[test]
    fn opening_a_project_does_not_report_a_save() {
        let dir = tempfile::tempdir().expect("temp");
        let path = dir.path().join("opened.toml");
        let template = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../assets/templates/uno-button-led.toml");
        std::fs::copy(&template, &path).expect("copy");
        let mut app = app();
        let result = app.session.open_path(&path);
        app.note_open(result);
        assert!(app.toasts.iter().all(|toast| toast.text != "Saved"));
        assert!(app.notice.is_none());
        assert_eq!(app.session.path(), Some(path.as_path()));
        assert_eq!(app.files.recent_labels(), vec![path.display().to_string()]);
    }

    #[test]
    fn recent_project_in_the_app_menu_opens() {
        let dir = tempfile::tempdir().expect("temp");
        let path = dir.path().join("recent.toml");
        let template = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../assets/templates/uno-button-led.toml");
        std::fs::copy(&template, &path).expect("copy");
        let mut app = app();
        app.open_recent(&path.display().to_string());
        assert_eq!(app.session.path(), Some(path.as_path()));
        app.open_recent("missing-recent.toml");
        assert_eq!(app.session.path(), Some(path.as_path()));
        assert!(
            app.notice
                .as_deref()
                .is_some_and(|notice| notice.contains("missing"))
        );
    }

    #[test]
    fn minimizing_the_focused_window_moves_focus_to_a_visible_one() {
        let mut app = app();
        app.perform(Action::OpenSimulation);
        app.perform(Action::OpenConsole);
        let focused = app.focused_id().expect("focus");
        app.perform(Action::Minimize);
        assert!(app.minimized.contains(&focused));
        let next = app.focused_id().expect("next");
        assert_ne!(next, focused);
        assert!(!app.minimized.contains(&next));
        app.perform(Action::FocusNext);
        assert!(!app.minimized.contains(&app.focused_id().expect("cycled")));
    }

    #[test]
    fn keyboard_opens_focuses_and_keeps_apps_across_tiling() {
        let mut app = app();
        app.perform(Action::OpenSimulation);
        app.perform(Action::OpenConsole);
        let Boot::Ready(shell) = &app.boot else {
            panic!("shell");
        };
        assert_eq!(shell.window_ids().expect("ids").len(), 2);
        let first = shell.focus().expect("focus");
        app.perform(Action::FocusNext);
        let Boot::Ready(shell) = &app.boot else {
            panic!("shell");
        };
        assert_ne!(shell.focus().expect("focus"), first);
        app.perform(Action::ToggleMode);
        let Boot::Ready(shell) = &app.boot else {
            panic!("shell");
        };
        assert_eq!(shell.mode().expect("mode"), Mode::Dwindle);
        assert_eq!(shell.window_ids().expect("ids").len(), 2);
        assert_eq!(
            shell
                .tag(shell.focus().expect("focus").expect("id"))
                .expect("tag"),
            AppKind::Simulation.tag()
        );
    }

    #[test]
    fn move_works_while_floating_and_last_tile_cannot_float() {
        let mut app = app();
        app.perform(Action::OpenSimulation);
        app.perform(Action::MoveRight);
        assert!(app.notice.is_none());
        app.perform(Action::Minimize);
        assert_eq!(app.minimized.len(), 1);
        app.perform(Action::ToggleMode);
        app.perform(Action::ToggleFloat);
        assert!(app.notice.is_some());
    }

    #[test]
    fn accesskit_names_cover_the_shell_and_skip_later_apps() {
        use egui_kittest::kittest::Queryable;
        let mut harness = egui_kittest::Harness::builder()
            .with_size(egui::vec2(1280.0, 800.0))
            .build_eframe(|_cc| app());
        let _ = harness.run_ok();
        for label in [
            "File",
            "Edit",
            "View",
            "Hardware",
            "Build",
            "Help",
            "Play",
            "Step",
            "Stop",
            "Reset",
            "Workspace 1",
            "Open Simulation",
            "Open CodeStudio",
            "Open Console",
            "Open LadderPLC",
            "Open GRAFCET",
            "Open Files",
            "Open Settings",
            "Open HMI",
            "Open Copilot",
            "App menu",
            "Desktop Simulation",
        ] {
            assert!(harness.query_by_label(label).is_some(), "missing {label}");
        }
        // Simulation starts Stopped: Play is shown and transforms to Pause only while running.
        assert!(harness.query_by_label("Pause").is_none());
        assert!(harness.query_by_label("Files").is_none());
        assert!(harness.query_by_label("GRAFCET").is_none());
        assert!(harness.query_by_label("Oscilloscope").is_none());
        harness.get_by_label("File").click();
        let _ = harness.run_ok();
        assert!(harness.query_by_label("Open…").is_some());
        assert!(harness.query_by_label("Save").is_some());
        assert!(harness.query_by_label("Save As…").is_some());
        // Layout mode and Theme live inside the View menu.
        harness.get_by_label("View").click();
        let _ = harness.run_ok();
        assert!(harness.query_by_label("Floating").is_some());
        assert!(harness.query_by_label("Tiling (dwindle)").is_some());
        assert!(harness.query_by_label("Theme: System").is_some());
    }

    #[test]
    fn narrow_topbar_collapses_menus_to_hamburger_and_keeps_actions() {
        use egui_kittest::kittest::Queryable;
        let mut harness = egui_kittest::Harness::builder()
            .with_size(egui::vec2(720.0, 600.0))
            .build_eframe(|_cc| app());
        let _ = harness.run_ok();
        assert!(harness.query_by_label("Menu").is_some());
        assert!(harness.query_by_label("File").is_none());
        for label in ["Play", "Step", "Stop", "Reset"] {
            assert!(harness.query_by_label(label).is_some(), "missing {label}");
        }
        harness.get_by_label("Menu").click();
        let _ = harness.run_ok();
        assert!(harness.query_by_label("File").is_some());
        assert!(harness.query_by_label("View").is_some());
    }

    #[test]
    fn stop_halts_simulation_and_preserves_clock_values() {
        let mut app = app();
        let template = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../assets/templates/uno-button-led.toml");
        app.session.open_path(&template).expect("template");
        assert_eq!(app.session.run_state(), crate::session::RunState::Idle);
        app.perform(Action::Play);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
        while app.session.status_text(None).clock == "00:00:00.000"
            && std::time::Instant::now() < deadline
        {
            app.poll_live(None);
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        app.live_stop();
        assert_eq!(app.session.run_state(), crate::session::RunState::Idle);
        std::thread::sleep(std::time::Duration::from_millis(50));
        app.poll_live(None);
        let kept = app.session.status_text(None).clock;
        assert_ne!(kept, "00:00:00.000");
        std::thread::sleep(std::time::Duration::from_millis(80));
        app.poll_live(None);
        assert_eq!(app.session.status_text(None).clock, kept);
    }

    #[test]
    fn each_app_keeps_its_focus_order_in_both_layout_modes() {
        use egui_kittest::kittest::Queryable;
        let orders: [(Action, &[&str]); 9] = [
            (
                Action::OpenSimulation,
                &["Desktop Simulation", "Outline next", "Outline previous"],
            ),
            (
                Action::OpenCodeStudio,
                &[
                    "C++",
                    "IEC ST",
                    "MicroPython",
                    "Rust",
                    "ASL",
                    "Ladder projection",
                    "GRAFCET projection",
                    "Diagnostics",
                    "Board I/O Tag Table",
                    "Comments",
                    "Assumptions",
                    "Foreign",
                    "Packs",
                ],
            ),
            (Action::OpenConsole, &["Serial Monitor", "Diagnostics Log"]),
            (
                Action::OpenLadderPlc,
                &[
                    "New rung",
                    "Insert NO contact",
                    "Insert NC contact",
                    "Insert coil",
                ],
            ),
            (
                Action::OpenGrafcet,
                &["Initial step", "New step", "Transition", "Action N"],
            ),
            (
                Action::OpenFiles,
                &[
                    "Open outside workspace",
                    "Refresh projects",
                    "Open project",
                    "Duplicate",
                    "Rename",
                ],
            ),
            (
                Action::OpenSettings,
                &[
                    "Appearance",
                    "Desktop and windows",
                    "Shortcuts",
                    "Startup and workspace",
                    "System and assets",
                ],
            ),
            (
                Action::OpenHmi,
                &["Runtime", "Builder", "Auto-bind project", "Acknowledge all"],
            ),
            (
                Action::OpenCopilot,
                &[
                    "Local (Offline)",
                    "Diagnose project",
                    "Propose",
                    "Validate draft",
                ],
            ),
        ];
        for tiling in [false, true] {
            for (action, labels) in orders {
                let mut harness = egui_kittest::Harness::builder()
                    .with_size(egui::vec2(1280.0, 800.0))
                    .build_eframe(move |_cc| {
                        let mut app = app();
                        if tiling {
                            app.perform(Action::ToggleMode);
                        }
                        app.perform(action);
                        app
                    });
                let _ = harness.run_ok();
                let mut hits = Vec::new();
                for _ in 0..160 {
                    harness.key_press(egui::Key::Tab);
                    let _ = harness.run_ok();
                    for label in labels {
                        if harness
                            .query_by_label(label)
                            .is_some_and(|node| node.is_focused())
                        {
                            hits.push((*label).to_owned());
                        }
                    }
                }
                let mut cursor = 0;
                for hit in &hits {
                    if cursor < labels.len() && hit == labels[cursor] {
                        cursor += 1;
                    }
                }
                assert_eq!(
                    cursor,
                    labels.len(),
                    "tiling {tiling} {action:?} saw {hits:?}"
                );
            }
        }
    }

    #[test]
    fn startup_loads_the_uno_starter_until_a_choice_is_saved() {
        let assets = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets");
        let mut app = app();
        app.session = Session::new();
        app.prefs.startup_behavior_set = false;
        app.finish_startup(Some(assets.clone()));
        assert!(app.session.path().is_none());
        assert_eq!(app.session.project_name(), "Uno button LED");
        assert!(app.session.is_dirty());

        app.session = Session::new();
        app.prefs.startup_behavior_set = true;
        app.prefs.startup_behavior = StartupBehavior::CleanShell;
        app.finish_startup(Some(assets.clone()));
        assert!(app.session.project().is_none());

        app.session = Session::new();
        app.prefs.startup_behavior = StartupBehavior::BlankProject;
        app.finish_startup(Some(assets.clone()));
        assert!(app.session.project().is_some());
        assert!(app.session.path().is_none());
        assert_eq!(app.session.project_name(), "untitled");

        let saved = assets.join("templates/uno-button-led.toml");
        app.session = Session::new();
        app.prefs.startup_behavior = StartupBehavior::RestoreSession;
        app.files.note_opened(&saved.display().to_string());
        app.finish_startup(Some(assets.clone()));
        assert_eq!(app.session.path(), Some(saved.as_path()));
        assert!(app.notice.is_none());

        app.session = Session::new();
        app.files.note_opened("missing-project.toml");
        app.finish_startup(Some(assets));
        assert!(app.session.path().is_none());
        assert_eq!(app.session.project_name(), "Uno button LED");
    }

    #[test]
    fn saved_window_size_and_position_survive_restart() {
        let dir = tempfile::tempdir().expect("temp");
        let path = dir.path().join("workspace.toml");
        let mut app =
            DendriEditorApp::with_preferences(Preferences::default(), Some(path.clone()), true);
        app.perform(Action::OpenSimulation);
        let sim = app.focused_id().expect("simulation");
        let before = app
            .placed()
            .into_iter()
            .find(|item| item.id == sim)
            .expect("placed");
        assert!(before.rect.w > 320 && before.rect.h > 240);
        app.wm(|shell| shell.resize(sim, 80, 40));
        app.wm(|shell| shell.move_by(sim, 40, 20));
        let resized = app
            .placed()
            .into_iter()
            .find(|item| item.id == sim)
            .expect("resized");
        app.persist();

        let loaded = Preferences::load(&path).expect("load");
        let restored_app = DendriEditorApp::with_preferences(loaded, Some(path), true);
        let restored = restored_app.placed().into_iter().next().expect("restored");
        assert_eq!(restored.rect.w, resized.rect.w);
        assert_eq!(restored.rect.h, resized.rect.h);
        assert_eq!(restored.rect.x, resized.rect.x);
        assert_eq!(restored.rect.y, resized.rect.y);
    }

    #[test]
    fn switching_focused_board_updates_code_ladder_and_grafcet() {
        let fixture = r#"
[project]
asl_version = "0.0.1"
requires = ["asl-core@1"]
name = "MultiBoard"

[[boards]]
id = "uno"
profile = "arduino-uno-r3"
authoring_language = "cpp"
execution = "cooperative"

[[boards]]
id = "plc"
profile = "plc-1200-open-1214"
authoring_language = "ladder"
execution = "plc_scan"
scan_period_us = 10000
"#;
        let project = dendri_project::load_project_str(fixture, None).expect("project");
        let mut app = app();
        app.session.install_project(project);
        app.sync_code();
        app.sync_ladder();
        app.sync_grafcet();
        assert_eq!(app.ladder.board_id(), Some("uno"));
        assert_eq!(app.grafcet.board_id(), Some("uno"));
        assert_eq!(app.session.focused_board_id(), Some("uno"));

        app.session.focus_board("plc").expect("focus plc");
        app.sync_code();
        app.sync_ladder();
        app.sync_grafcet();
        assert_eq!(app.ladder.board_id(), Some("plc"));
        assert_eq!(app.grafcet.board_id(), Some("plc"));
        assert_eq!(app.session.focused_board_id(), Some("plc"));
    }

    #[test]
    fn toast_expires_when_older_than_ttl() {
        let ctx = egui::Context::default();
        let mut app = app();
        app.toasts.push(ToastItem {
            text: "Saved".to_owned(),
            created: Instant::now() - TOAST_TTL - Duration::from_secs(1),
        });
        app.prune_toasts(&ctx);
        assert!(app.toasts.is_empty());
    }

    #[test]
    fn rail_icon_mode_reserves_left_inset_for_windows() {
        let prefs = Preferences {
            icon_mode: crate::prefs::IconMode::Rail,
            ..Preferences::default()
        };
        let mut harness = egui_kittest::Harness::builder()
            .with_size(egui::vec2(1280.0, 800.0))
            .build_eframe(move |_cc| {
                let mut app = DendriEditorApp::with_preferences(prefs, None, false);
                app.perform(Action::OpenSimulation);
                app
            });
        let _ = harness.run_ok();
        let bounds = harness.state().last_bounds.expect("bounds");
        assert!(
            bounds.0 < 1200,
            "rail should shrink workspace width: {bounds:?}"
        );
    }

    #[test]
    fn topbar_and_all_app_panes_stay_strictly_bounded_without_overlap() {
        use egui_kittest::kittest::Queryable;
        let assets = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets");
        let starter = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../assets/templates/uno-button-led.toml");
        let mut harness = egui_kittest::Harness::builder()
            .with_size(egui::vec2(1280.0, 800.0))
            .build_eframe(move |_cc| {
                let mut app = app();
                app.session.open_path(&starter).expect("starter");
                app.load_registry(&assets);
                app.perform(Action::OpenSimulation);
                app.perform(Action::OpenCodeStudio);
                app
            });
        let _ = harness.run_ok();

        // 1. TopBar right controls and workspace selector stay strictly inside [0..1280]x[0..40].
        let play = harness.get_by_label("Play").rect();
        let step = harness.get_by_label("Step").rect();
        let stop = harness.get_by_label("Stop").rect();
        let reset = harness.get_by_label("Reset").rect();
        let ws1 = harness.get_by_label("Workspace 1").rect();
        let ws3 = harness.get_by_label("Workspace 3").rect();
        assert!(
            play.right() <= step.left() + 0.5,
            "play={play:?} step={step:?}"
        );
        assert!(
            step.right() <= stop.left() + 0.5,
            "step={step:?} stop={stop:?}"
        );
        assert!(
            stop.right() <= reset.left() + 0.5,
            "stop={stop:?} reset={reset:?}"
        );
        assert!(reset.right() < ws1.left(), "reset={reset:?} ws1={ws1:?}");
        assert!(
            ws3.right() <= 1280.0 && ws3.bottom() <= 40.0,
            "ws3 clipped outside TopBar: {ws3:?}"
        );

        // 2. Simulation window stays strictly within its WM rect, outline items stack vertically.
        let sim_placed = harness
            .state()
            .placed()
            .into_iter()
            .find(|w| harness.state().window_kind(w.id) == Some(AppKind::Simulation))
            .expect("simulation placed");
        let sim_title = harness.get_by_label("Move Simulation").rect();
        assert!(
            sim_title.width() <= f32::from(u16::try_from(sim_placed.rect.w).unwrap_or(800)) + 2.0,
            "Simulation header overflowed WM rect: title={sim_title:?} placed={sim_placed:?}"
        );
        let next_btn = harness.get_by_label("Outline next").rect();
        let prev_btn = harness.get_by_label("Outline previous").rect();
        assert!(
            next_btn.height() <= 36.0 && prev_btn.height() <= 36.0,
            "outline buttons wrapped vertically: next={next_btn:?} prev={prev_btn:?}"
        );
        let osc_tab = harness.get_by_label("Oscilloscope").rect();
        assert!(
            osc_tab.left() >= sim_title.left() && osc_tab.right() <= sim_title.right() + 2.0,
            "oscilloscope outside Simulation window: osc={osc_tab:?} title={sim_title:?}"
        );

        // 3. CodeStudio Symbol outline is strictly left of C++ source, and Diagnostics is below.
        let sym_hdr = harness.get_by_label("Symbol outline").rect();
        let src_hdr = harness.get_by_label("C++ source").rect();
        let diag_tab = harness.get_by_label("Diagnostics").rect();
        assert!(
            sym_hdr.right() < src_hdr.left(),
            "Symbol outline overlapped C++ source: sym={sym_hdr:?} src={src_hdr:?}"
        );
        let source = harness.state().code.editor_text();
        let viewport = harness
            .output()
            .shapes
            .iter()
            .find_map(|clipped| {
                if let egui::Shape::Text(text) = &clipped.shape {
                    return (text.galley.text() == source).then_some(clipped.clip_rect);
                }
                None
            })
            .expect("clipped source buffer");
        assert!(
            diag_tab.top() >= viewport.bottom() - 0.5,
            "Diagnostics overlap the visible editor: viewport={viewport:?} diag={diag_tab:?}"
        );
    }

    #[test]
    fn clicking_monocle_on_unfocused_tile_monocles_clicked_window() {
        use egui_kittest::kittest::Queryable;
        let mut harness = egui_kittest::Harness::builder()
            .with_size(egui::vec2(1280.0, 800.0))
            .build_eframe(|_cc| {
                let mut app = app();
                app.perform(Action::ToggleMode);
                app.perform(Action::OpenSimulation);
                app.perform(Action::OpenCodeStudio);
                app
            });
        let _ = harness.run_ok();
        // CodeStudio is currently focused, Simulation is unfocused.
        assert_eq!(harness.state().focused_app(), Some(AppKind::CodeStudio));
        harness.get_by_label("Monocle Simulation").click();
        let _ = harness.run_ok();
        // Clicking Monocle on Simulation must monocle Simulation itself.
        assert_eq!(harness.state().focused_app(), Some(AppKind::Simulation));
        let shown = harness.state().placed();
        assert_eq!(shown.len(), 1);
        assert_eq!(
            harness.state().window_kind(shown[0].id),
            Some(AppKind::Simulation)
        );
        // Clicking Restore returns both tiles.
        harness.get_by_label("Restore Simulation").click();
        let _ = harness.run_ok();
        assert_eq!(harness.state().placed().len(), 2);
    }

    #[test]
    fn tiling_controls_flip_swap_and_resize_splits() {
        use egui_kittest::kittest::Queryable;
        let mut harness = egui_kittest::Harness::builder()
            .with_size(egui::vec2(1280.0, 800.0))
            .build_eframe(|_cc| {
                let mut app = app();
                app.perform(Action::ToggleMode);
                app.perform(Action::OpenSimulation);
                app.perform(Action::OpenCodeStudio);
                app.perform(Action::OpenConsole);
                app
            });
        let _ = harness.run_ok();
        // Clicking Flip on Console toggles the CodeStudio/Console split between H and V.
        let before_console = harness
            .state()
            .placed()
            .into_iter()
            .find(|p| harness.state().window_kind(p.id) == Some(AppKind::Console))
            .expect("console");
        harness.get_by_label("Flip split Console").click();
        let _ = harness.run_ok();
        let after_console = harness
            .state()
            .placed()
            .into_iter()
            .find(|p| harness.state().window_kind(p.id) == Some(AppKind::Console))
            .expect("console after flip");
        assert_ne!(before_console.rect, after_console.rect);
        // Interactive split handles exist for every interior divider.
        assert!(harness.query_by_label("Resize split 1").is_some());
    }
}
