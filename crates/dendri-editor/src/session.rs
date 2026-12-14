//! Open project, focused board, and the status-bar model.
//! Virtual time stays at zero until a simulation snapshot exists. Run controls do not invent a clock.

use dendri_ast::{ExecutionKind, Project, ProjectMeta};
use dendri_project::{
    ProjectError, ProjectRevision, load_project_path, open_project_revision, read_project_revision,
    save_project_checked,
};
use dendri_span::{FileId, SourceMap};
use std::fmt;
use std::path::{Path, PathBuf};

/// Apps that exist.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AppKind {
    Simulation,
    CodeStudio,
    Console,
    LadderPlc,
    Grafcet,
    Files,
    Settings,
    Hmi,
    Copilot,
}

impl AppKind {
    pub(crate) const ALL: [Self; 9] = [
        Self::Simulation,
        Self::CodeStudio,
        Self::Console,
        Self::LadderPlc,
        Self::Grafcet,
        Self::Files,
        Self::Settings,
        Self::Hmi,
        Self::Copilot,
    ];

    #[must_use]
    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::Simulation => "Simulation",
            Self::CodeStudio => "CodeStudio",
            Self::Console => "Console",
            Self::LadderPlc => "LadderPLC",
            Self::Grafcet => "GRAFCET",
            Self::Files => "Files",
            Self::Settings => "Settings",
            Self::Hmi => "HMI",
            Self::Copilot => "Copilot",
        }
    }

    #[must_use]
    pub(crate) const fn tag(self) -> u64 {
        match self {
            Self::Simulation => 1,
            Self::CodeStudio => 2,
            Self::Console => 3,
            Self::LadderPlc => 4,
            Self::Grafcet => 5,
            Self::Files => 6,
            Self::Settings => 7,
            Self::Hmi => 8,
            Self::Copilot => 9,
        }
    }

    #[must_use]
    pub(crate) fn from_tag(tag: u64) -> Option<Self> {
        match tag {
            1 => Some(Self::Simulation),
            2 => Some(Self::CodeStudio),
            3 => Some(Self::Console),
            4 => Some(Self::LadderPlc),
            5 => Some(Self::Grafcet),
            6 => Some(Self::Files),
            7 => Some(Self::Settings),
            8 => Some(Self::Hmi),
            9 => Some(Self::Copilot),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RunState {
    Idle,
    Running,
    Paused,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct SimReadout {
    pub x: Option<i32>,
    pub y: Option<i32>,
    pub zoom_percent: Option<u32>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct CodeStatus {
    pub line: Option<u32>,
    pub column: Option<u32>,
    pub language: Option<String>,
    pub diagnostics: u32,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct ConsoleStatus {
    pub serial: u32,
    pub diagnostics: u32,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct LadderStatus {
    pub rungs: u32,
    pub selection: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct GrafcetStatus {
    pub steps: u32,
    pub selection: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct FilesStatus {
    pub projects: u32,
    pub selection: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct HmiStatus {
    pub widgets: u32,
    pub mode: String,
    pub alarms: u32,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct CopilotStatus {
    pub provider: String,
    pub proposals: u32,
    pub ml_excluded: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct MemoryBudget {
    pub ram_used: u64,
    pub ram_total: u64,
    pub flash_used: u64,
    pub flash_total: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct BoardInfo {
    pub id: String,
    pub profile: String,
    pub execution: ExecutionKind,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct StatusText {
    pub summary: String,
    pub execution: String,
    pub clock: String,
}

const MAX_UNDO_DEPTH: usize = 64;

#[derive(Debug)]
pub(crate) struct Session {
    sources: SourceMap,
    project: Option<Project>,
    undo_stack: Vec<Project>,
    redo_stack: Vec<Project>,
    path: Option<PathBuf>,
    disk_revision: Option<ProjectRevision>,
    document_id: u64,
    focused_board: Option<String>,
    focus_project_code: bool,
    dirty: bool,
    run: RunState,
    virtual_time_us: u64,
    step_requests: u64,
    sim: SimReadout,
    code: CodeStatus,
    console: ConsoleStatus,
    ladder: LadderStatus,
    grafcet: GrafcetStatus,
    files: FilesStatus,
    hmi: HmiStatus,
    copilot: CopilotStatus,
    epoch: u64,
    project_generation: u64,
    simulation_generation: u64,
    board_generation: u64,
    file_id: Option<FileId>,
}

impl Default for Session {
    fn default() -> Self {
        Self {
            sources: SourceMap::new(),
            project: None,
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
            path: None,
            disk_revision: None,
            document_id: 0,
            focused_board: None,
            focus_project_code: false,
            dirty: false,
            run: RunState::Idle,
            virtual_time_us: 0,
            step_requests: 0,
            sim: SimReadout::default(),
            code: CodeStatus::default(),
            console: ConsoleStatus::default(),
            ladder: LadderStatus::default(),
            grafcet: GrafcetStatus::default(),
            files: FilesStatus::default(),
            hmi: HmiStatus::default(),
            copilot: CopilotStatus::default(),
            epoch: 0,
            project_generation: 0,
            simulation_generation: 0,
            board_generation: 0,
            file_id: None,
        }
    }
}

impl Session {
    #[must_use]
    pub(crate) fn new() -> Self {
        Self::default()
    }

    /// Load a project into the session without a path, so Save As is the first write.
    pub(crate) fn install_unsaved(&mut self, path: &Path) -> Result<(), SessionError> {
        let mut sources = SourceMap::new();
        let (file, project) =
            load_project_path(path, &mut sources).map_err(SessionError::Project)?;
        let board = project.boards.first().map(|board| board.id.clone());
        self.sources = sources;
        self.file_id = Some(file);
        self.focus_project_code = project.source.is_some();
        self.project = Some(project);
        self.undo_stack.clear();
        self.redo_stack.clear();
        self.path = None;
        self.disk_revision = None;
        self.document_id = self.document_id.saturating_add(1);
        self.focused_board = board;
        self.dirty = true;
        self.epoch = self.epoch.saturating_add(1);
        self.project_generation = self.project_generation.saturating_add(1);
        self.simulation_generation = self.simulation_generation.saturating_add(1);
        self.board_generation = self.board_generation.saturating_add(1);
        Ok(())
    }

    pub(crate) fn open_path(&mut self, path: &Path) -> Result<(), SessionError> {
        let mut sources = SourceMap::new();
        let (file, project, revision) =
            open_project_revision(path, &mut sources).map_err(SessionError::Project)?;
        let board = project.boards.first().map(|board| board.id.clone());
        self.sources = sources;
        self.file_id = Some(file);
        self.focus_project_code = project.source.is_some();
        self.project = Some(project);
        self.undo_stack.clear();
        self.redo_stack.clear();
        self.path = Some(path.to_path_buf());
        self.disk_revision = Some(revision);
        self.document_id = self.document_id.saturating_add(1);
        self.focused_board = board;
        self.dirty = false;
        self.epoch = self.epoch.saturating_add(1);
        self.project_generation = self.project_generation.saturating_add(1);
        self.simulation_generation = self.simulation_generation.saturating_add(1);
        self.board_generation = self.board_generation.saturating_add(1);
        Ok(())
    }

    pub(crate) fn save(
        &mut self,
        archive: impl FnOnce(&Path, &[u8]) -> Result<(), ProjectError>,
    ) -> Result<(), SessionError> {
        let path = self.path.clone().ok_or(SessionError::NoProject)?;
        self.save_as(&path, archive)
    }

    pub(crate) fn save_as(
        &mut self,
        path: &Path,
        archive: impl FnOnce(&Path, &[u8]) -> Result<(), ProjectError>,
    ) -> Result<(), SessionError> {
        let project = self.project.as_ref().ok_or(SessionError::NoProject)?;
        let write_path = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        let same_target = self.path.as_deref().is_some_and(|open| {
            open == path || std::fs::canonicalize(open).is_ok_and(|open| open == write_path)
        });
        let destination_revision = if same_target {
            self.disk_revision.clone()
        } else {
            read_project_revision(&write_path).map_err(SessionError::Project)?
        };
        let next = save_project_checked(
            &write_path,
            project,
            destination_revision.as_ref(),
            |bytes| archive(path, bytes),
        )
        .map_err(SessionError::Project)?;
        self.path = Some(path.to_path_buf());
        self.disk_revision = Some(next);
        self.dirty = false;
        Ok(())
    }

    pub(crate) fn accept_disk_revision(&mut self) -> Result<(), SessionError> {
        let path = self.path.as_deref().ok_or(SessionError::NoProject)?;
        self.disk_revision = read_project_revision(path).map_err(SessionError::Project)?;
        Ok(())
    }

    #[must_use]
    pub(crate) const fn document_id(&self) -> u64 {
        self.document_id
    }

    pub(crate) fn focus_board(&mut self, id: &str) -> Result<(), SessionError> {
        self.set_board_focus(id, false)
    }

    pub(crate) fn inspect_board(&mut self, id: &str) -> Result<(), SessionError> {
        self.set_board_focus(id, self.focus_project_code)
    }

    fn set_board_focus(&mut self, id: &str, focus_project_code: bool) -> Result<(), SessionError> {
        let project = self.project.as_ref().ok_or(SessionError::NoProject)?;
        if !project.boards.iter().any(|board| board.id == id) {
            return Err(SessionError::UnknownBoard(id.to_owned()));
        }
        if self.focus_project_code != focus_project_code
            || self.focused_board.as_deref() != Some(id)
        {
            self.focused_board = Some(id.to_owned());
            self.focus_project_code = focus_project_code;
            self.board_generation = self.board_generation.saturating_add(1);
        }
        Ok(())
    }

    pub(crate) fn focus_project_code(&mut self) {
        if self.project.is_some() && self.focused_board.is_some() && !self.focus_project_code {
            self.focus_project_code = true;
            self.board_generation = self.board_generation.saturating_add(1);
        }
    }

    #[must_use]
    pub(crate) fn authoring_board_id(&self) -> Option<&str> {
        if self.focus_project_code {
            None
        } else {
            self.focused_board_id()
        }
    }

    pub(crate) fn play(&mut self) {
        self.run = RunState::Running;
    }

    pub(crate) fn pause(&mut self) {
        self.run = RunState::Paused;
    }

    /// Stop simulation execution while preserving current values and virtual clock.
    pub(crate) fn stop(&mut self) {
        self.run = RunState::Idle;
    }

    pub(crate) fn step(&mut self) {
        self.step_requests = self.step_requests.saturating_add(1);
    }

    pub(crate) fn reset(&mut self) {
        self.run = RunState::Idle;
        self.step_requests = 0;
    }

    #[must_use]
    pub(crate) fn run_state(&self) -> RunState {
        self.run
    }

    #[cfg(test)]
    #[must_use]
    fn virtual_time_us(&self) -> u64 {
        self.virtual_time_us
    }

    #[cfg(test)]
    #[must_use]
    fn step_requests(&self) -> u64 {
        self.step_requests
    }

    pub(crate) fn set_sim_readout(&mut self, x: i32, y: i32, zoom_percent: u32) {
        self.sim.x = Some(x);
        self.sim.y = Some(y);
        self.sim.zoom_percent = Some(zoom_percent);
    }

    pub(crate) fn set_virtual_time_us(&mut self, time_us: u64) {
        self.virtual_time_us = time_us;
    }

    pub(crate) fn set_code_status(
        &mut self,
        line: u32,
        column: u32,
        language: &str,
        diagnostics: u32,
    ) {
        self.code.line = Some(line);
        self.code.column = Some(column);
        self.code.language = Some(language.to_owned());
        self.code.diagnostics = diagnostics;
    }

    pub(crate) fn set_console_counts(&mut self, serial: u32, diagnostics: u32) {
        self.console.serial = serial;
        self.console.diagnostics = diagnostics;
    }

    pub(crate) fn set_ladder_status(&mut self, rungs: u32, selection: Option<&str>) {
        self.ladder.rungs = rungs;
        self.ladder.selection = selection.map(str::to_owned);
    }

    pub(crate) fn set_grafcet_status(&mut self, steps: u32, selection: Option<&str>) {
        self.grafcet.steps = steps;
        self.grafcet.selection = selection.map(str::to_owned);
    }

    pub(crate) fn set_files_status(&mut self, projects: u32, selection: Option<&str>) {
        self.files.projects = projects;
        self.files.selection = selection.map(str::to_owned);
    }

    pub(crate) fn set_hmi_status(&mut self, widgets: u32, mode: &str, alarms: u32) {
        self.hmi.widgets = widgets;
        self.hmi.mode = mode.to_owned();
        self.hmi.alarms = alarms;
    }

    pub(crate) fn set_copilot_status(&mut self, provider: &str, proposals: u32, ml_excluded: u32) {
        self.copilot.provider = provider.to_owned();
        self.copilot.proposals = proposals;
        self.copilot.ml_excluded = ml_excluded;
    }

    #[must_use]
    pub(crate) fn is_dirty(&self) -> bool {
        self.dirty
    }

    #[must_use]
    pub(crate) fn project(&self) -> Option<&Project> {
        self.project.as_ref()
    }

    #[must_use]
    pub(crate) fn sources(&self) -> &SourceMap {
        &self.sources
    }

    #[must_use]
    pub(crate) fn file_id(&self) -> Option<FileId> {
        self.file_id
    }

    #[must_use]
    pub(crate) fn project_generation(&self) -> u64 {
        self.project_generation
    }

    #[must_use]
    pub(crate) fn simulation_generation(&self) -> u64 {
        self.simulation_generation
    }

    #[must_use]
    pub(crate) fn board_generation(&self) -> u64 {
        self.board_generation
    }

    #[must_use]
    pub(crate) fn focused_board_id(&self) -> Option<&str> {
        self.focused_board.as_deref()
    }

    #[must_use]
    pub(crate) fn epoch(&self) -> u64 {
        self.epoch
    }

    /// Loads the startup preference's blank sketch with a default board.
    pub(crate) fn install_blank(&mut self) {
        let source = format!(
            r#"[project]
asl_version = "{}"
requires = ["asl-core@1"]
name = "untitled"

[[boards]]
id = "board"
profile = "arduino-uno-r3"
authoring_language = "cpp"
execution = "cooperative"
"#,
            dendri_ast::ASL_VERSION
        );
        if let Ok(project) = dendri_project::load_project_str(&source, None) {
            self.replace_with_unsaved(project);
        }
    }

    pub(crate) fn new_project(&mut self) {
        self.replace_with_unsaved(Project {
            hmi: None,
            source: None,
            meta: ProjectMeta {
                asl_version: dendri_ast::ASL_VERSION.to_owned(),
                requires: vec!["asl-core@1".to_owned()],
                name: "untitled".to_owned(),
                author: String::new(),
                description: String::new(),
            },
            libraries: Vec::new(),
            packs: Vec::new(),
            boards: Vec::new(),
            components: Vec::new(),
            wires: Vec::new(),
            comments: Vec::new(),
        });
        self.dirty = false;
    }

    fn replace_with_unsaved(&mut self, project: Project) {
        self.sources = SourceMap::new();
        self.file_id = None;
        self.undo_stack.clear();
        self.redo_stack.clear();
        self.path = None;
        self.disk_revision = None;
        self.focus_project_code = false;
        self.document_id = self.document_id.saturating_add(1);
        self.epoch = self.epoch.saturating_add(1);
        self.project = None;
        self.apply_project(project);
        self.reset();
        self.virtual_time_us = 0;
    }

    pub(crate) fn install_project(&mut self, project: Project) {
        if let Some(prev) = self.project.as_ref()
            && prev != &project
        {
            self.undo_stack.push(prev.clone());
            if self.undo_stack.len() > MAX_UNDO_DEPTH {
                self.undo_stack.remove(0);
            }
            self.redo_stack.clear();
        }
        self.apply_project(project);
    }

    pub(crate) fn update_hmi(&mut self, dashboard: dendri_ast::hmi::HmiDashboard) {
        if let Some(project) = &self.project
            && project.hmi.as_deref() != Some(&dashboard)
        {
            let mut project = project.clone();
            project.hmi = Some(Box::new(dashboard));
            self.install_project(project);
        }
    }

    fn apply_project(&mut self, project: Project) {
        // Builder edits share project history without restarting the current simulation.
        if self.project.as_ref().is_none_or(|previous| {
            previous.hmi == project.hmi
                || previous.meta != project.meta
                || previous.source != project.source
                || previous.libraries != project.libraries
                || previous.packs != project.packs
                || previous.boards != project.boards
                || previous.components != project.components
                || previous.wires != project.wires
                || previous.comments != project.comments
        }) {
            self.simulation_generation = self.simulation_generation.saturating_add(1);
        }
        let keep = self.focused_board.clone();
        let next = if keep
            .as_ref()
            .is_some_and(|id| project.boards.iter().any(|board| &board.id == id))
        {
            keep
        } else {
            project.boards.first().map(|board| board.id.clone())
        };
        let board_changed = self.focused_board != next;
        self.project = Some(project);
        self.focused_board = next;
        self.dirty = true;
        self.project_generation = self.project_generation.saturating_add(1);
        if board_changed {
            self.board_generation = self.board_generation.saturating_add(1);
        }
    }

    #[must_use]
    pub(crate) fn can_undo(&self) -> bool {
        !self.undo_stack.is_empty()
    }

    #[must_use]
    pub(crate) fn can_redo(&self) -> bool {
        !self.redo_stack.is_empty()
    }

    /// Restores the previous committed project snapshot across all open apps.
    pub(crate) fn undo(&mut self) -> bool {
        let Some(previous) = self.undo_stack.pop() else {
            return false;
        };
        if let Some(current) = self.project.clone() {
            self.redo_stack.push(current);
            if self.redo_stack.len() > MAX_UNDO_DEPTH {
                self.redo_stack.remove(0);
            }
        }
        let simulation_generation = self.simulation_generation;
        self.apply_project(previous);
        if self.simulation_generation != simulation_generation {
            self.epoch = self.epoch.saturating_add(1);
        }
        true
    }

    /// Re-applies the most recently undone project snapshot across all open apps.
    pub(crate) fn redo(&mut self) -> bool {
        let Some(next) = self.redo_stack.pop() else {
            return false;
        };
        if let Some(current) = self.project.clone() {
            self.undo_stack.push(current);
            if self.undo_stack.len() > MAX_UNDO_DEPTH {
                self.undo_stack.remove(0);
            }
        }
        let simulation_generation = self.simulation_generation;
        self.apply_project(next);
        if self.simulation_generation != simulation_generation {
            self.epoch = self.epoch.saturating_add(1);
        }
        true
    }

    /// Updates visual layout metadata in place without reloading the simulation worker.
    pub(crate) fn update_part_layout(
        &mut self,
        part_id: &str,
        x: f64,
        y: f64,
        rotation: u16,
        mirror_x: bool,
        mirror_y: bool,
    ) -> bool {
        let Some(prev) = self.project.clone() else {
            return false;
        };
        let Some(project) = self.project.as_mut() else {
            return false;
        };
        let mut changed = false;
        for board in &mut project.boards {
            if board.id == part_id {
                if board.layout.x != x
                    || board.layout.y != y
                    || board.layout.rotation != rotation
                    || board.layout.mirror_x != mirror_x
                    || board.layout.mirror_y != mirror_y
                {
                    board.layout.x = x;
                    board.layout.y = y;
                    board.layout.rotation = rotation;
                    board.layout.mirror_x = mirror_x;
                    board.layout.mirror_y = mirror_y;
                    changed = true;
                }
                break;
            }
        }
        if !changed {
            for comp in &mut project.components {
                if comp.id == part_id {
                    if comp.layout.x != x
                        || comp.layout.y != y
                        || comp.layout.rotation != rotation
                        || comp.layout.mirror_x != mirror_x
                        || comp.layout.mirror_y != mirror_y
                    {
                        comp.layout.x = x;
                        comp.layout.y = y;
                        comp.layout.rotation = rotation;
                        comp.layout.mirror_x = mirror_x;
                        comp.layout.mirror_y = mirror_y;
                        changed = true;
                    }
                    break;
                }
            }
        }
        if changed {
            self.undo_stack.push(prev);
            if self.undo_stack.len() > MAX_UNDO_DEPTH {
                self.undo_stack.remove(0);
            }
            self.redo_stack.clear();
            self.dirty = true;
        }
        changed
    }

    #[must_use]
    pub(crate) fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    #[must_use]
    pub(crate) fn project_name(&self) -> &str {
        self.project
            .as_ref()
            .map(|project| project.meta.name.as_str())
            .unwrap_or("untitled")
    }

    #[must_use]
    pub(crate) fn board_name(&self) -> &str {
        self.focused_board.as_deref().unwrap_or("no board")
    }

    #[must_use]
    pub(crate) fn board_profile(&self) -> Option<&str> {
        let id = self.focused_board.as_ref()?;
        let project = self.project.as_ref()?;
        project
            .boards
            .iter()
            .find(|board| &board.id == id)
            .map(|board| board.profile.as_str())
    }

    #[must_use]
    pub(crate) fn execution(&self) -> Option<ExecutionKind> {
        let id = self.focused_board.as_ref()?;
        let project = self.project.as_ref()?;
        project
            .boards
            .iter()
            .find(|board| &board.id == id)
            .map(|board| board.execution)
    }

    #[must_use]
    pub(crate) fn boards(&self) -> Vec<BoardInfo> {
        self.project
            .as_ref()
            .map(|project| {
                project
                    .boards
                    .iter()
                    .map(|board| BoardInfo {
                        id: board.id.clone(),
                        profile: board.profile.clone(),
                        execution: board.execution,
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    /// RAM and Flash are shown only when a board profile provides them.
    /// v2 `CpuSpec` has width, clock, and a source reference, and no memory sizes.
    #[must_use]
    pub(crate) fn memory_readout(&self) -> Option<MemoryBudget> {
        let _board = self.focused_board.as_ref()?;
        let _project = self.project.as_ref()?;
        None
    }

    #[must_use]
    pub(crate) fn save_label(&self) -> &'static str {
        if self.project.is_none() {
            "no project"
        } else if self.dirty {
            "unsaved"
        } else {
            "saved"
        }
    }

    #[must_use]
    pub(crate) fn window_title(&self) -> String {
        format!(
            "dendriForge — {} — {}",
            self.project_name(),
            self.board_name()
        )
    }

    #[must_use]
    pub(crate) fn suggested_file_name(&self) -> String {
        let mut stem = String::new();
        for ch in self.project_name().chars() {
            if ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' {
                stem.push(ch);
            } else if ch.is_whitespace() {
                stem.push('-');
            }
        }
        if stem.is_empty() || stem == "untitled" {
            stem = "project".to_owned();
        }
        stem.push_str(".toml");
        stem
    }

    #[must_use]
    pub(crate) fn status_text(&self, app: Option<AppKind>) -> StatusText {
        let summary = match app {
            Some(AppKind::Simulation) => simulation_summary(&self.sim, self.run),
            Some(AppKind::CodeStudio) => code_summary(&self.code),
            Some(AppKind::Console) => console_summary(&self.console),
            Some(AppKind::LadderPlc) => ladder_summary(&self.ladder),
            Some(AppKind::Grafcet) => grafcet_summary(&self.grafcet),
            Some(AppKind::Files) => files_summary(&self.files),
            Some(AppKind::Settings) => "settings".to_owned(),
            Some(AppKind::Hmi) => hmi_summary(&self.hmi),
            Some(AppKind::Copilot) => copilot_summary(&self.copilot),
            None => "no focused window".to_owned(),
        };
        StatusText {
            summary,
            execution: execution_label(self.execution()).to_owned(),
            clock: format_virtual_time(self.virtual_time_us),
        }
    }
}

#[must_use]
pub(crate) fn execution_label(kind: Option<ExecutionKind>) -> &'static str {
    if matches!(kind, Some(ExecutionKind::Cooperative)) {
        "cooperative"
    } else if matches!(kind, Some(ExecutionKind::PlcScan)) {
        "plc scan"
    } else if kind.is_none() {
        "no board"
    } else {
        "unknown"
    }
}

#[must_use]
pub(crate) fn format_virtual_time(time_us: u64) -> String {
    let total_ms = time_us / 1000;
    let millis = total_ms % 1000;
    let total_sec = total_ms / 1000;
    let secs = total_sec % 60;
    let mins = (total_sec / 60) % 60;
    let hours = total_sec / 3600;
    format!("{hours:02}:{mins:02}:{secs:02}.{millis:03}")
}

#[must_use]
pub(crate) fn format_memory(budget: &MemoryBudget) -> String {
    format!(
        "RAM {}/{} B · Flash {}/{} B",
        budget.ram_used, budget.ram_total, budget.flash_used, budget.flash_total
    )
}

fn simulation_summary(readout: &SimReadout, run: RunState) -> String {
    let x = readout
        .x
        .map(|value| value.to_string())
        .unwrap_or_else(|| "—".to_owned());
    let y = readout
        .y
        .map(|value| value.to_string())
        .unwrap_or_else(|| "—".to_owned());
    let zoom = readout
        .zoom_percent
        .map(|value| format!("{value}%"))
        .unwrap_or_else(|| "—".to_owned());
    let solver = match run {
        RunState::Idle => "idle",
        RunState::Running => "running",
        RunState::Paused => "paused",
    };
    format!("x {x} · y {y} · zoom {zoom} · solver {solver}")
}

fn ladder_summary(status: &LadderStatus) -> String {
    let selection = status.selection.clone().unwrap_or_else(|| "—".to_owned());
    format!("rungs {} · selection {selection}", status.rungs)
}

fn grafcet_summary(status: &GrafcetStatus) -> String {
    let selection = status.selection.clone().unwrap_or_else(|| "—".to_owned());
    format!("steps {} · selection {selection}", status.steps)
}

fn files_summary(status: &FilesStatus) -> String {
    let selection = status.selection.clone().unwrap_or_else(|| "—".to_owned());
    format!("projects {} · selection {selection}", status.projects)
}

fn hmi_summary(status: &HmiStatus) -> String {
    let mode = if status.mode.is_empty() {
        "Runtime"
    } else {
        status.mode.as_str()
    };
    format!(
        "widgets {} · mode {mode} · alarms {}",
        status.widgets, status.alarms
    )
}

fn copilot_summary(status: &CopilotStatus) -> String {
    let provider = if status.provider.is_empty() {
        "Local (Offline)"
    } else {
        status.provider.as_str()
    };
    format!(
        "provider {provider} · proposals {} · ml-excluded {}",
        status.proposals, status.ml_excluded
    )
}

fn console_summary(status: &ConsoleStatus) -> String {
    if status.serial == 0 && status.diagnostics == 0 {
        "serial idle · diagnostics idle".to_owned()
    } else {
        format!(
            "serial {} · diagnostics {}",
            status.serial, status.diagnostics
        )
    }
}

fn code_summary(code: &CodeStatus) -> String {
    let line = code
        .line
        .map(|value| value.to_string())
        .unwrap_or_else(|| "—".to_owned());
    let column = code
        .column
        .map(|value| value.to_string())
        .unwrap_or_else(|| "—".to_owned());
    let language = code.language.clone().unwrap_or_else(|| "—".to_owned());
    format!(
        "Ln {line} · Col {column} · {language} · diagnostics {}",
        code.diagnostics
    )
}

#[derive(Debug)]
pub(crate) enum SessionError {
    NoProject,
    UnknownBoard(String),
    Project(ProjectError),
}

impl fmt::Display for SessionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoProject => write!(f, "no project is open"),
            Self::UnknownBoard(id) => write!(f, "unknown board `{id}`"),
            Self::Project(err) => write!(f, "{err}"),
        }
    }
}

impl std::error::Error for SessionError {}

#[cfg(test)]
mod tests {
    use super::*;

    const FIXTURE: &str = r#"
[project]
asl_version = "0.0.1"
requires = ["asl-core@1"]
name = "Shell Fixture"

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

    fn open_fixture(session: &mut Session, dir: &Path) -> PathBuf {
        let path = dir.join("fixture.toml");
        std::fs::write(&path, FIXTURE).expect("fixture");
        session.open_path(&path).expect("open");
        path
    }

    #[test]
    fn dock_apps_include_files() {
        let names: Vec<_> = AppKind::ALL.iter().map(|kind| kind.name()).collect();
        assert_eq!(
            names,
            [
                "Simulation",
                "CodeStudio",
                "Console",
                "LadderPLC",
                "GRAFCET",
                "Files",
                "Settings",
                "HMI",
                "Copilot",
            ]
        );
        assert_eq!(AppKind::from_tag(5), Some(AppKind::Grafcet));
        assert_eq!(AppKind::from_tag(6), Some(AppKind::Files));
        assert_eq!(AppKind::from_tag(7), Some(AppKind::Settings));
        assert_eq!(AppKind::from_tag(8), Some(AppKind::Hmi));
        assert_eq!(AppKind::from_tag(9), Some(AppKind::Copilot));
        assert!(AppKind::from_tag(10).is_none());
    }

    #[test]
    fn execution_label_does_not_need_a_workspace() {
        assert_eq!(
            execution_label(Some(ExecutionKind::Cooperative)),
            "cooperative"
        );
        assert_eq!(execution_label(Some(ExecutionKind::PlcScan)), "plc scan");
        assert_eq!(execution_label(None), "no board");
    }

    #[test]
    fn refusing_a_future_project_version_preserves_the_active_edit() {
        let dir = tempfile::tempdir().unwrap();
        let mut session = Session::new();
        let original = open_fixture(&mut session, dir.path());
        let mut edit = session.project().unwrap().clone();
        edit.meta.name = "Current draft".to_owned();
        session.install_project(edit.clone());

        let future = dir.path().join("future.toml");
        let text = FIXTURE.replace(r#"asl_version = "0.0.1""#, r#"asl_version = "99.0.0""#);
        std::fs::write(&future, &text).unwrap();
        let err = session.open_path(&future).unwrap_err();
        let SessionError::Project(error) = err else {
            panic!("{err:?}");
        };
        let diagnostic = error.as_diagnostic().unwrap();
        assert_eq!(
            diagnostic.code,
            dendri_span::ErrorCode::ErrUnsupportedVersion
        );
        assert!(diagnostic.span.is_some() && diagnostic.file_id.is_some());
        assert_eq!(session.path(), Some(original.as_path()));
        assert_eq!(session.project(), Some(&edit));
        assert!(session.is_dirty());
        assert_eq!(std::fs::read_to_string(&future).unwrap(), text);
    }

    #[test]
    fn open_save_and_focus_follow_the_board() {
        let dir = tempfile::tempdir().expect("temp");
        let mut session = Session::new();
        open_fixture(&mut session, dir.path());
        assert_eq!(session.window_title(), "dendriForge — Shell Fixture — uno");
        assert_eq!(execution_label(session.execution()), "cooperative");
        assert!(session.memory_readout().is_none());
        session.focus_board("plc").expect("plc");
        assert_eq!(execution_label(session.execution()), "plc scan");
        assert_eq!(session.board_profile(), Some("plc-1200-open-1214"));
        assert!(session.focus_board("missing").is_err());
        assert_eq!(session.board_name(), "plc");

        let dest = dir.path().join("copy.toml");
        session.save_as(&dest, |_, _| Ok(())).expect("save as");
        let mut again = Session::new();
        again.open_path(&dest).expect("reopen");
        assert_eq!(again.project_name(), "Shell Fixture");
        assert_eq!(again.boards().len(), 2);

        let broken = dir.path().join("missing.toml");
        let err = session.open_path(&broken).expect_err("missing");
        assert!(matches!(err, SessionError::Project(_)));
        assert_eq!(session.project_name(), "Shell Fixture");
    }

    #[test]
    fn run_controls_do_not_invent_time() {
        let mut session = Session::new();
        session.play();
        session.step();
        session.pause();
        assert_eq!(session.virtual_time_us(), 0);
        assert_eq!(session.step_requests(), 1);
        assert_eq!(session.run_state(), RunState::Paused);
        session.reset();
        assert_eq!(session.run_state(), RunState::Idle);
        assert_eq!(session.step_requests(), 0);
        assert_eq!(format_virtual_time(1_500_000), "00:00:01.500");
    }

    #[test]
    fn status_follows_the_focused_app() {
        let session = Session::new();
        let sim = session.status_text(Some(AppKind::Simulation));
        assert!(sim.summary.contains("x —"));
        assert!(sim.summary.contains("solver idle"));
        assert_eq!(sim.execution, "no board");
        let code = session.status_text(Some(AppKind::CodeStudio));
        assert!(code.summary.contains("Ln —"));
        assert!(code.summary.contains("diagnostics 0"));
        assert_eq!(session.status_text(None).summary, "no focused window");
        let console = session.status_text(Some(AppKind::Console));
        assert_eq!(console.summary, "serial idle · diagnostics idle");
    }

    #[test]
    fn console_counts_do_not_move_the_clock() {
        let mut session = Session::new();
        let before = session.status_text(Some(AppKind::Console)).clock;
        session.set_console_counts(2, 1);
        let status = session.status_text(Some(AppKind::Console));
        assert_eq!(status.summary, "serial 2 · diagnostics 1");
        assert_eq!(status.clock, before);
        assert!(!status.summary.contains("00:00:"));
        session.set_console_counts(0, 0);
        assert_eq!(
            session.status_text(Some(AppKind::Console)).summary,
            "serial idle · diagnostics idle"
        );
    }
}
