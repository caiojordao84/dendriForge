//! CodeStudio: C++, IEC ST, MicroPython, Rust, and ASL tabs, plus read-only Ladder and GRAFCET projections.
//! An invalid edit stays in `BoardDoc::dirty_buffers` and does not replace the last valid board.

use super::DendriEditorApp;
use super::highlight;
use crate::theme;
use dendri_ast::{
    AssumptionPolicy, AuthoringLanguage, BinaryOp, Board, CasePattern, Expr, ExprKind,
    ForeignFidelity, HardwareKind, LValue, Literal, Pou, PouBody, Stmt, StmtKind, TypeDecl,
    UnaryOp,
};
use dendri_frontend_core::{BoardContext, LanguageId};
use dendri_lang_cpp::CppFrontend;
use dendri_lang_ladder::project_network_to_statements;
use dendri_lang_micropython::MicropythonFrontend;
use dendri_lang_rust::RustFrontend;
use dendri_lang_sfc::project_chart_to_statements;
use dendri_lang_st::StFrontend;
use dendri_project::{load_project_str, to_toml_string};
use dendri_span::{Diagnostic, ErrorCode};
use dendri_sync::{BoardDoc, DirtyViewBuffer, ExportScope, ModuleEdit, SyncEngine, ViewProjection};
use dendri_theme::{Color, ThemePalette};
use dendri_validate::MemoryProfileCatalog;
use egui::{Rect, Sense, Stroke, Vec2};

const CPP_VIEW: &str = "cpp";
const ST_VIEW: &str = "st";
const MPY_VIEW: &str = "micropython";
const RUST_VIEW: &str = "rust";
const ASL_VIEW: &str = "asl";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tab {
    Cpp,
    St,
    Micropython,
    Rust,
    Asl,
    Ladder,
    Grafcet,
}

impl Tab {
    const ALL: [Self; 7] = [
        Self::Cpp,
        Self::St,
        Self::Micropython,
        Self::Rust,
        Self::Asl,
        Self::Ladder,
        Self::Grafcet,
    ];

    const fn label(self) -> &'static str {
        match self {
            Self::Cpp => "C++",
            Self::St => "IEC ST",
            Self::Micropython => "MicroPython",
            Self::Rust => "Rust",
            Self::Asl => "ASL",
            Self::Ladder => "Ladder projection",
            Self::Grafcet => "GRAFCET projection",
        }
    }

    const fn source_label(self) -> &'static str {
        match self {
            Self::Cpp => "C++ source",
            Self::St => "IEC ST source",
            Self::Micropython => "MicroPython source",
            Self::Rust => "Rust HAL source",
            Self::Asl => "ASL source",
            Self::Ladder => "Ladder projection",
            Self::Grafcet => "GRAFCET projection",
        }
    }

    const fn editable(self) -> bool {
        match self {
            Self::Cpp | Self::St | Self::Micropython | Self::Rust | Self::Asl => true,
            Self::Ladder | Self::Grafcet => false,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Inspector {
    Diagnostics,
    Tags,
    Comments,
    Assumptions,
    Foreign,
    Packs,
}

impl Inspector {
    const ALL: [Self; 6] = [
        Self::Diagnostics,
        Self::Tags,
        Self::Comments,
        Self::Assumptions,
        Self::Foreign,
        Self::Packs,
    ];

    const fn label(self) -> &'static str {
        match self {
            Self::Diagnostics => "Diagnostics",
            Self::Tags => "Board I/O Tag Table",
            Self::Comments => "Comments",
            Self::Assumptions => "Assumptions",
            Self::Foreign => "Foreign",
            Self::Packs => "Packs",
        }
    }
}

enum CppLoad {
    Missing,
    Ready {
        text: String,
        diagnostics: Vec<String>,
    },
}

/// C++ / ASL authoring surface for the focused board.
pub(super) struct CodeStudio {
    catalog: MemoryProfileCatalog,
    project: Option<dendri_ast::Project>,
    doc: Option<BoardDoc>,
    bound_epoch: u64,
    bound_generation: u64,
    bound_board_gen: u64,
    tab: Tab,
    panel: Inspector,
    /// `None` edits the root entry file (`main.py` / `sketch.ino` / `main.rs`);
    /// `Some(name)` edits a specific embedded `[[boards.program.modules]]` entry.
    selected_module: Option<String>,
    new_module_name: String,
    /// When `true`, cross-language tabs render all translated ASL plus clearly demarcated
    /// `NOT TRANSLATED` markers for hardware-specific `Foreign` nodes (with warnings in
    /// Diagnostics); when `false`, enforces strict `ERR_FOREIGN_EXPORT_BLOCKED` export gating.
    allow_foreign_preview: bool,
    cpp_text: String,
    st_text: String,
    mpy_text: String,
    rust_text: String,
    asl_text: String,
    cpp_loaded: bool,
    st_loaded: bool,
    mpy_loaded: bool,
    rust_loaded: bool,
    asl_loaded: bool,
    diagnostics: Vec<String>,
    cursor: usize,
    updated: bool,
}

impl CodeStudio {
    #[must_use]
    pub(super) fn new() -> Self {
        Self {
            catalog: MemoryProfileCatalog::builtin_reference(),
            project: None,
            doc: None,
            bound_epoch: u64::MAX,
            bound_generation: u64::MAX,
            bound_board_gen: u64::MAX,
            tab: Tab::Cpp,
            panel: Inspector::Diagnostics,
            selected_module: None,
            new_module_name: String::new(),
            allow_foreign_preview: true,
            cpp_text: String::new(),
            st_text: String::new(),
            mpy_text: String::new(),
            rust_text: String::new(),
            asl_text: String::new(),
            cpp_loaded: false,
            st_loaded: false,
            mpy_loaded: false,
            rust_loaded: false,
            asl_loaded: false,
            diagnostics: Vec::new(),
            cursor: 0,
            updated: false,
        }
    }

    pub(super) fn attach(
        &mut self,
        epoch: u64,
        board_gen: u64,
        generation: u64,
        project: Option<dendri_ast::Project>,
        board_id: Option<&str>,
    ) {
        if self.bound_epoch == epoch
            && self.bound_board_gen == board_gen
            && self.bound_generation == generation
        {
            return;
        }
        let switched_target = self.bound_epoch != epoch || self.bound_board_gen != board_gen;
        self.bound_epoch = epoch;
        self.bound_board_gen = board_gen;
        self.bound_generation = generation;
        self.cpp_text.clear();
        self.st_text.clear();
        self.mpy_text.clear();
        self.rust_text.clear();
        self.asl_text.clear();
        self.cpp_loaded = false;
        self.st_loaded = false;
        self.mpy_loaded = false;
        self.rust_loaded = false;
        self.asl_loaded = false;
        self.diagnostics.clear();
        self.updated = false;
        let Some(project) = project else {
            self.project = None;
            self.doc = None;
            self.selected_module = None;
            return;
        };
        let Some(board_id) = board_id else {
            self.project = Some(project);
            self.doc = None;
            self.selected_module = None;
            return;
        };
        self.doc = BoardDoc::from_project(&project, board_id);
        if switched_target {
            self.selected_module = None;
            if let Some(board) = self.doc.as_ref().map(|d| &d.board) {
                self.tab = default_tab_for_board(board);
            }
        } else if let Some(ref sel) = self.selected_module
            && self
                .doc
                .as_ref()
                .is_none_or(|d| d.board.program.modules.iter().all(|m| &m.name != sel))
        {
            self.selected_module = None;
        }
        self.project = Some(project);
    }

    #[cfg(test)]
    fn open_str(&mut self, src: &str) -> Result<(), String> {
        let project = load_project_str(src, None).map_err(|err| err.to_string())?;
        let board_id = project
            .boards
            .first()
            .map(|board| board.id.clone())
            .ok_or_else(|| "No board loaded".to_owned())?;
        self.doc = BoardDoc::from_project(&project, &board_id);
        self.project = Some(project);
        self.bound_epoch = 0;
        self.cpp_text.clear();
        self.st_text.clear();
        self.mpy_text.clear();
        self.rust_text.clear();
        self.asl_text.clear();
        self.cpp_loaded = false;
        self.st_loaded = false;
        self.mpy_loaded = false;
        self.rust_loaded = false;
        self.asl_loaded = false;
        self.diagnostics.clear();
        self.updated = false;
        Ok(())
    }

    pub(super) fn prepare_visible(&mut self) {
        match self.tab {
            Tab::Cpp if !self.cpp_loaded => self.load_cpp(),
            Tab::St if !self.st_loaded => self.load_st(),
            Tab::Micropython if !self.mpy_loaded => self.load_mpy(),
            Tab::Rust if !self.rust_loaded => self.load_rust(),
            Tab::Asl if !self.asl_loaded => self.load_asl(),
            Tab::Cpp
            | Tab::St
            | Tab::Micropython
            | Tab::Rust
            | Tab::Asl
            | Tab::Ladder
            | Tab::Grafcet => {}
        }
    }

    fn select_tab(&mut self, tab: Tab) {
        self.tab = tab;
        self.reload_active_tab();
    }

    fn reload_active_tab(&mut self) {
        match self.tab {
            Tab::Cpp => {
                self.cpp_loaded = false;
                self.load_cpp();
            }
            Tab::St => {
                self.st_loaded = false;
                self.load_st();
            }
            Tab::Micropython => {
                self.mpy_loaded = false;
                self.load_mpy();
            }
            Tab::Rust => {
                self.rust_loaded = false;
                self.load_rust();
            }
            Tab::Asl => {
                self.asl_loaded = false;
                self.load_asl();
            }
            Tab::Ladder | Tab::Grafcet => {}
        }
    }

    pub(super) fn select_module(&mut self, module: Option<String>) {
        if self.selected_module == module {
            return;
        }
        self.selected_module = module;
        self.cursor = 0;
        self.cpp_loaded = false;
        self.st_loaded = false;
        self.mpy_loaded = false;
        self.rust_loaded = false;
        self.reload_active_tab();
    }

    pub(super) fn add_module(&mut self, raw_name: &str) -> Result<(), String> {
        let trimmed = raw_name.trim().replace('\\', "/");
        if trimmed.is_empty() {
            return Err("Enter a module name (e.g. control.pid)".to_owned());
        }
        let ext = match self.tab {
            Tab::Micropython => "py",
            Tab::Rust => "rs",
            Tab::St | Tab::Ladder | Tab::Grafcet => "st",
            Tab::Cpp | Tab::Asl => "cpp",
        };
        let stripped = trimmed
            .strip_suffix(".py")
            .or_else(|| trimmed.strip_suffix(".cpp"))
            .or_else(|| trimmed.strip_suffix(".rs"))
            .or_else(|| trimmed.strip_suffix(".st"))
            .unwrap_or(&trimmed);
        let mod_name = stripped
            .trim_matches('/')
            .split('/')
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(".");
        if mod_name.is_empty() {
            return Err("Invalid module name".to_owned());
        }
        let origin_file = format!("{}.{ext}", mod_name.replace('.', "/"));
        let catalog = self.catalog.clone();
        let outcome = if let Some(doc) = self.doc.as_mut() {
            let ctx = context_for(&doc.board);
            match SyncEngine::new().add_module(
                doc,
                mod_name.clone(),
                Some(origin_file),
                &ctx,
                &catalog,
            ) {
                Ok(report) => Apply::Ok(messages(&report.diagnostics)),
                Err(err) => Apply::Err(messages(err.diagnostics()), err.to_string()),
            }
        } else {
            Apply::NoBoard
        };
        let res = self.finish_cpp(outcome);
        if res.is_ok() {
            self.new_module_name.clear();
            self.select_module(Some(mod_name));
        }
        res
    }

    fn view_key_for(&self, base: &str) -> String {
        match &self.selected_module {
            Some(mod_name) => format!("{base}::{mod_name}"),
            None => base.to_owned(),
        }
    }

    fn scope_for(&self, tab: Tab) -> ExportScope<'_> {
        if let Some(mod_name) = self.selected_module.as_deref() {
            return ExportScope::Module(mod_name);
        }
        let has_modules = self.board().is_some_and(|b| !b.program.modules.is_empty());
        if has_modules && matches!(tab, Tab::Cpp | Tab::Micropython | Tab::Rust) {
            ExportScope::Root
        } else {
            ExportScope::Board
        }
    }

    pub(super) fn apply_editor(&mut self, src: &str) -> Result<(), String> {
        match self.tab {
            Tab::Cpp => self.apply_cpp(src),
            Tab::St => self.apply_st(src),
            Tab::Micropython => self.apply_mpy(src),
            Tab::Rust => self.apply_rust(src),
            Tab::Asl => self.apply_asl(src),
            Tab::Ladder | Tab::Grafcet => Ok(()),
        }
    }

    pub(super) fn apply_cpp(&mut self, src: &str) -> Result<(), String> {
        self.tab = Tab::Cpp;
        self.cpp_text = src.to_owned();
        self.cpp_loaded = true;
        let catalog = self.catalog.clone();
        let view_key = self.view_key_for(CPP_VIEW);
        let target_mod = self.selected_module.clone();
        let outcome = if let Some(doc) = self.doc.as_mut() {
            let ctx = context_for(&doc.board);
            let frontend = CppFrontend::new();
            let result = if let Some(mod_name) = target_mod.as_deref() {
                SyncEngine::new().apply_module_edit(
                    doc,
                    ModuleEdit {
                        view_key: &view_key,
                        module_name: mod_name,
                        source: src,
                    },
                    &frontend,
                    &ctx,
                    &catalog,
                )
            } else {
                SyncEngine::new().apply_view_edit(doc, view_key, src, &frontend, &ctx, &catalog)
            };
            match result {
                Ok(report) => Apply::Ok(messages(&report.diagnostics)),
                Err(err) => Apply::Err(messages(err.diagnostics()), err.to_string()),
            }
        } else {
            Apply::NoBoard
        };
        self.finish_cpp(outcome)
    }

    pub(super) fn apply_st(&mut self, src: &str) -> Result<(), String> {
        self.tab = Tab::St;
        self.st_text = src.to_owned();
        self.st_loaded = true;
        let catalog = self.catalog.clone();
        let view_key = self.view_key_for(ST_VIEW);
        let target_mod = self.selected_module.clone();
        let outcome = if let Some(doc) = self.doc.as_mut() {
            let ctx = context_for(&doc.board);
            let frontend = StFrontend::new();
            let result = if let Some(mod_name) = target_mod.as_deref() {
                SyncEngine::new().apply_module_edit(
                    doc,
                    ModuleEdit {
                        view_key: &view_key,
                        module_name: mod_name,
                        source: src,
                    },
                    &frontend,
                    &ctx,
                    &catalog,
                )
            } else {
                SyncEngine::new().apply_view_edit(doc, view_key, src, &frontend, &ctx, &catalog)
            };
            match result {
                Ok(report) => Apply::Ok(messages(&report.diagnostics)),
                Err(err) => Apply::Err(messages(err.diagnostics()), err.to_string()),
            }
        } else {
            Apply::NoBoard
        };
        self.finish_cpp(outcome)
    }

    pub(super) fn apply_mpy(&mut self, src: &str) -> Result<(), String> {
        self.tab = Tab::Micropython;
        self.mpy_text = src.to_owned();
        self.mpy_loaded = true;
        let catalog = self.catalog.clone();
        let view_key = self.view_key_for(MPY_VIEW);
        let target_mod = self.selected_module.clone();
        let outcome = if let Some(doc) = self.doc.as_mut() {
            let ctx = context_for(&doc.board);
            let frontend = MicropythonFrontend::new();
            let result = if let Some(mod_name) = target_mod.as_deref() {
                SyncEngine::new().apply_module_edit(
                    doc,
                    ModuleEdit {
                        view_key: &view_key,
                        module_name: mod_name,
                        source: src,
                    },
                    &frontend,
                    &ctx,
                    &catalog,
                )
            } else {
                SyncEngine::new().apply_view_edit(doc, view_key, src, &frontend, &ctx, &catalog)
            };
            match result {
                Ok(report) => Apply::Ok(messages(&report.diagnostics)),
                Err(err) => Apply::Err(messages(err.diagnostics()), err.to_string()),
            }
        } else {
            Apply::NoBoard
        };
        self.finish_cpp(outcome)
    }

    pub(super) fn apply_rust(&mut self, src: &str) -> Result<(), String> {
        self.tab = Tab::Rust;
        self.rust_text = src.to_owned();
        self.rust_loaded = true;
        let catalog = self.catalog.clone();
        let view_key = self.view_key_for(RUST_VIEW);
        let target_mod = self.selected_module.clone();
        let outcome = if let Some(doc) = self.doc.as_mut() {
            let ctx = context_for(&doc.board);
            let frontend = RustFrontend::new();
            let result = if let Some(mod_name) = target_mod.as_deref() {
                SyncEngine::new().apply_module_edit(
                    doc,
                    ModuleEdit {
                        view_key: &view_key,
                        module_name: mod_name,
                        source: src,
                    },
                    &frontend,
                    &ctx,
                    &catalog,
                )
            } else {
                SyncEngine::new().apply_view_edit(doc, view_key, src, &frontend, &ctx, &catalog)
            };
            match result {
                Ok(report) => Apply::Ok(messages(&report.diagnostics)),
                Err(err) => Apply::Err(messages(err.diagnostics()), err.to_string()),
            }
        } else {
            Apply::NoBoard
        };
        self.finish_cpp(outcome)
    }

    pub(super) fn apply_asl(&mut self, src: &str) -> Result<(), String> {
        self.tab = Tab::Asl;
        self.asl_text = src.to_owned();
        self.asl_loaded = true;
        let parsed = match load_project_str(src, None) {
            Ok(project) => project,
            Err(err) => {
                let diagnostic = err
                    .as_diagnostic()
                    .cloned()
                    .unwrap_or_else(|| Diagnostic::new(ErrorCode::ErrTomlSyntax, err.to_string()));
                self.record_dirty(ASL_VIEW, src, vec![diagnostic.clone()]);
                self.diagnostics = messages(std::slice::from_ref(&diagnostic));
                return Err(err.to_string());
            }
        };
        let Some(board_id) = self.doc.as_ref().map(|doc| doc.board.id.clone()) else {
            self.diagnostics = vec!["No board loaded".to_owned()];
            return Err("No board loaded".to_owned());
        };
        let Some(board) = parsed
            .boards
            .iter()
            .find(|board| board.id == board_id)
            .cloned()
        else {
            let diagnostic = Diagnostic::new(
                ErrorCode::ErrTomlSyntax,
                format!("focused board `{board_id}` is not in the ASL projection"),
            );
            self.record_dirty(ASL_VIEW, src, vec![diagnostic]);
            return Err(format!(
                "focused board `{board_id}` is not in the ASL projection"
            ));
        };
        {
            let Some(doc) = self.doc.as_mut() else {
                return Err("No board loaded".to_owned());
            };
            doc.board = board;
            doc.libraries = parsed.libraries.clone();
            doc.packs = parsed.packs.clone();
            doc.revision = doc.revision.saturating_add(1);
            doc.dirty_buffers.remove(ASL_VIEW);
        }
        self.project = Some(parsed);
        self.updated = true;
        self.cpp_loaded = false;
        self.st_loaded = false;
        self.mpy_loaded = false;
        self.rust_loaded = false;
        self.diagnostics.clear();
        Ok(())
    }

    #[must_use]
    pub(super) fn editor_text(&self) -> String {
        match self.tab {
            Tab::Cpp => self.cpp_text.clone(),
            Tab::St => self.st_text.clone(),
            Tab::Micropython => self.mpy_text.clone(),
            Tab::Rust => self.rust_text.clone(),
            Tab::Asl => self.asl_text.clone(),
            Tab::Ladder => derived_projection(self.board(), false),
            Tab::Grafcet => derived_projection(self.board(), true),
        }
    }

    #[must_use]
    pub(super) fn source_label(&self) -> String {
        if let Some(mod_name) = self.selected_module.as_deref() {
            let path = self
                .board()
                .and_then(|board| {
                    board
                        .program
                        .modules
                        .iter()
                        .find(|m| m.name == mod_name)
                        .map(|m| module_display_path(m, &board.presentation.origin_files, self.tab))
                })
                .unwrap_or_else(|| mod_name.to_owned());
            return format!("{} · {path}", self.tab.label());
        }
        self.tab.source_label().to_owned()
    }

    #[must_use]
    pub(super) fn module_files(&self) -> Vec<(Option<String>, String)> {
        let Some(board) = self.board() else {
            return Vec::new();
        };
        let root_label = root_display_path(board, self.tab);
        let mut files = Vec::with_capacity(board.program.modules.len().saturating_add(1));
        files.push((None, root_label));
        let mut mod_entries: Vec<(String, String)> = board
            .program
            .modules
            .iter()
            .map(|m| {
                let path = module_display_path(m, &board.presentation.origin_files, self.tab);
                (m.name.clone(), path)
            })
            .collect();
        mod_entries.sort_by(|a, b| a.1.cmp(&b.1));
        for (name, path) in mod_entries {
            files.push((Some(name), path));
        }
        files
    }

    pub(super) fn set_cursor(&mut self, index: usize) {
        self.cursor = index;
    }

    #[must_use]
    pub(super) fn status_parts(&self) -> (u32, u32, String, u32) {
        let (line, column) = line_col(&self.editor_text(), self.cursor);
        let count = u32::try_from(self.diagnostics.len()).unwrap_or(u32::MAX);
        (line, column, self.tab.label().to_owned(), count)
    }

    #[must_use]
    pub(super) fn take_update(&mut self) -> Option<dendri_ast::Project> {
        if !self.updated {
            return None;
        }
        self.updated = false;
        self.project.clone()
    }

    #[must_use]
    pub(super) fn symbol_rows(&self) -> Vec<String> {
        let Some(board) = self.board() else {
            return vec!["No symbols".to_owned()];
        };
        let mut rows = Vec::new();
        for module in &board.program.modules {
            rows.push(format!("Module {}", module.name));
            for pou in &module.pous {
                rows.push(format!("POU {}", pou.name));
            }
            for decl in &module.types {
                rows.push(type_symbol(decl));
            }
        }
        for pou in &board.program.pous {
            rows.push(format!("POU {}", pou.name));
        }
        for tag in &board.program.hardware {
            rows.push(format!("Tag {}", tag.label));
        }
        for data in &board.program.data {
            rows.push(format!("Data {}", data.name));
        }
        for decl in &board.program.types {
            rows.push(type_symbol(decl));
        }
        if rows.is_empty() {
            rows.push("No symbols".to_owned());
        }
        rows
    }

    #[must_use]
    pub(super) fn panel_rows(&self) -> Vec<String> {
        self.rows(self.panel)
    }

    #[must_use]
    fn rows(&self, panel: Inspector) -> Vec<String> {
        match panel {
            Inspector::Diagnostics => {
                if self.diagnostics.is_empty() {
                    vec!["No diagnostics".to_owned()]
                } else {
                    self.diagnostics.clone()
                }
            }
            Inspector::Tags => nonempty(tag_rows(self.board()), "No tags"),
            Inspector::Comments => nonempty(comment_rows(self.board()), "No comments"),
            Inspector::Assumptions => nonempty(assumption_rows(self.board()), "No assumptions"),
            Inspector::Foreign => nonempty(foreign_rows(self.board()), "No foreign nodes"),
            Inspector::Packs => nonempty(pack_rows(self.doc.as_ref()), "No packs"),
        }
    }

    fn load_cpp(&mut self) {
        match self.project_cpp() {
            CppLoad::Missing => {
                self.cpp_text.clear();
                self.diagnostics = vec!["No board loaded".to_owned()];
            }
            CppLoad::Ready { text, diagnostics } => {
                self.cpp_text = text;
                self.diagnostics = diagnostics;
            }
        }
        self.cpp_loaded = true;
    }

    fn load_st(&mut self) {
        match self.project_st() {
            CppLoad::Missing => {
                self.st_text.clear();
                self.diagnostics = vec!["No board loaded".to_owned()];
            }
            CppLoad::Ready { text, diagnostics } => {
                self.st_text = text;
                self.diagnostics = diagnostics;
            }
        }
        self.st_loaded = true;
    }

    fn load_mpy(&mut self) {
        match self.project_mpy() {
            CppLoad::Missing => {
                self.mpy_text.clear();
                self.diagnostics = vec!["No board loaded".to_owned()];
            }
            CppLoad::Ready { text, diagnostics } => {
                self.mpy_text = text;
                self.diagnostics = diagnostics;
            }
        }
        self.mpy_loaded = true;
    }

    fn load_rust(&mut self) {
        match self.project_rust() {
            CppLoad::Missing => {
                self.rust_text.clear();
                self.diagnostics = vec!["No board loaded".to_owned()];
            }
            CppLoad::Ready { text, diagnostics } => {
                self.rust_text = text;
                self.diagnostics = diagnostics;
            }
        }
        self.rust_loaded = true;
    }

    fn load_asl(&mut self) {
        if let Some(dirty) = self
            .doc
            .as_ref()
            .and_then(|doc| doc.dirty_buffer(ASL_VIEW).cloned())
        {
            self.asl_text = dirty.source;
            self.diagnostics = messages(&dirty.diagnostics);
            self.asl_loaded = true;
            return;
        }
        match self.project.as_ref() {
            Some(project) => match to_toml_string(project) {
                Ok(text) => {
                    self.asl_text = text;
                    self.diagnostics.clear();
                }
                Err(err) => {
                    self.diagnostics = vec![err.to_string()];
                }
            },
            None => {
                self.asl_text.clear();
                self.diagnostics = vec!["No board loaded".to_owned()];
            }
        }
        self.asl_loaded = true;
    }

    fn toggle_foreign_preview(&mut self) {
        self.allow_foreign_preview = !self.allow_foreign_preview;
        self.cpp_loaded = false;
        self.st_loaded = false;
        self.mpy_loaded = false;
        self.rust_loaded = false;
    }

    fn project_cpp(&self) -> CppLoad {
        let Some(doc) = &self.doc else {
            return CppLoad::Missing;
        };
        let ctx = context_for(&doc.board);
        let frontend = CppFrontend::new();
        let view_key = self.view_key_for(CPP_VIEW);
        let scope = self.scope_for(Tab::Cpp);
        match SyncEngine::new().project_view_or_dirty(
            doc,
            &view_key,
            scope,
            &frontend,
            &ctx,
            self.allow_foreign_preview,
        ) {
            Ok(ViewProjection::Dirty(buf)) => CppLoad::Ready {
                text: buf.source,
                diagnostics: messages(&buf.diagnostics),
            },
            Ok(ViewProjection::Clean(out)) => CppLoad::Ready {
                text: out.value,
                diagnostics: messages(&out.diagnostics),
            },
            Err(diags) => CppLoad::Ready {
                text: String::new(),
                diagnostics: messages(&diags),
            },
        }
    }

    fn project_st(&self) -> CppLoad {
        let Some(doc) = &self.doc else {
            return CppLoad::Missing;
        };
        let ctx = context_for(&doc.board);
        let frontend = StFrontend::new();
        let view_key = self.view_key_for(ST_VIEW);
        let scope = self.scope_for(Tab::St);
        match SyncEngine::new().project_view_or_dirty(
            doc,
            &view_key,
            scope,
            &frontend,
            &ctx,
            self.allow_foreign_preview,
        ) {
            Ok(ViewProjection::Dirty(buf)) => CppLoad::Ready {
                text: buf.source,
                diagnostics: messages(&buf.diagnostics),
            },
            Ok(ViewProjection::Clean(out)) => CppLoad::Ready {
                text: out.value,
                diagnostics: messages(&out.diagnostics),
            },
            Err(diags) => CppLoad::Ready {
                text: String::new(),
                diagnostics: messages(&diags),
            },
        }
    }

    fn project_mpy(&self) -> CppLoad {
        let Some(doc) = &self.doc else {
            return CppLoad::Missing;
        };
        let ctx = context_for(&doc.board);
        let frontend = MicropythonFrontend::new();
        let view_key = self.view_key_for(MPY_VIEW);
        let scope = self.scope_for(Tab::Micropython);
        match SyncEngine::new().project_view_or_dirty(
            doc,
            &view_key,
            scope,
            &frontend,
            &ctx,
            self.allow_foreign_preview,
        ) {
            Ok(ViewProjection::Dirty(buf)) => CppLoad::Ready {
                text: buf.source,
                diagnostics: messages(&buf.diagnostics),
            },
            Ok(ViewProjection::Clean(out)) => CppLoad::Ready {
                text: out.value,
                diagnostics: messages(&out.diagnostics),
            },
            Err(diags) => CppLoad::Ready {
                text: String::new(),
                diagnostics: messages(&diags),
            },
        }
    }

    fn project_rust(&self) -> CppLoad {
        let Some(doc) = &self.doc else {
            return CppLoad::Missing;
        };
        let ctx = context_for(&doc.board);
        let frontend = RustFrontend::new();
        let view_key = self.view_key_for(RUST_VIEW);
        let scope = self.scope_for(Tab::Rust);
        match SyncEngine::new().project_view_or_dirty(
            doc,
            &view_key,
            scope,
            &frontend,
            &ctx,
            self.allow_foreign_preview,
        ) {
            Ok(ViewProjection::Dirty(buf)) => CppLoad::Ready {
                text: buf.source,
                diagnostics: messages(&buf.diagnostics),
            },
            Ok(ViewProjection::Clean(out)) => CppLoad::Ready {
                text: out.value,
                diagnostics: messages(&out.diagnostics),
            },
            Err(diags) => CppLoad::Ready {
                text: String::new(),
                diagnostics: messages(&diags),
            },
        }
    }

    fn finish_cpp(&mut self, outcome: Apply) -> Result<(), String> {
        match outcome {
            Apply::NoBoard => {
                self.diagnostics = vec!["No board loaded".to_owned()];
                Err("No board loaded".to_owned())
            }
            Apply::Ok(diagnostics) => {
                self.diagnostics = diagnostics;
                if self.tab != Tab::Cpp {
                    self.cpp_loaded = false;
                }
                if self.tab != Tab::St {
                    self.st_loaded = false;
                }
                if self.tab != Tab::Micropython {
                    self.mpy_loaded = false;
                }
                if self.tab != Tab::Rust {
                    self.rust_loaded = false;
                }
                if self.tab != Tab::Asl {
                    self.asl_loaded = false;
                }
                let board = self.doc.as_ref().map(|doc| doc.board.clone());
                if let Some(board) = board
                    && let Some(project) = &mut self.project
                    && let Some(slot) = project.boards.iter_mut().find(|item| item.id == board.id)
                {
                    let uses_oop = board
                        .program
                        .types
                        .iter()
                        .chain(board.program.modules.iter().flat_map(|m| m.types.iter()))
                        .any(|td| {
                            matches!(
                                td,
                                TypeDecl::Interface { .. }
                                    | TypeDecl::Extends { .. }
                                    | TypeDecl::Implements { .. }
                            )
                        })
                        || board
                            .program
                            .pous
                            .iter()
                            .chain(board.program.modules.iter().flat_map(|m| m.pous.iter()))
                            .any(|p| matches!(p.kind, dendri_ast::PouKind::Method { .. }));
                    if uses_oop && !project.meta.requires.iter().any(|r| r == "asl-oop@1") {
                        project.meta.requires.push("asl-oop@1".to_owned());
                    }
                    *slot = board;
                    self.updated = true;
                }
                Ok(())
            }
            Apply::Err(diagnostics, message) => {
                self.diagnostics = diagnostics;
                Err(message)
            }
        }
    }

    fn record_dirty(&mut self, key: &str, src: &str, diagnostics: Vec<Diagnostic>) {
        self.diagnostics = messages(&diagnostics);
        let Some(doc) = self.doc.as_mut() else {
            return;
        };
        // `LanguageId` has no ASL variant. The view key distinguishes the ASL buffer.
        // On the Uno the authoring frontend stored beside it is C++.
        let entry = DirtyViewBuffer {
            view_key: key.to_owned(),
            language: LanguageId::Cpp,
            source: src.to_owned(),
            base_revision: doc.revision,
            diagnostics,
        };
        doc.dirty_buffers.insert(key.to_owned(), entry);
    }

    fn board(&self) -> Option<&Board> {
        self.doc.as_ref().map(|doc| &doc.board)
    }

    fn has_board(&self) -> bool {
        self.doc.is_some()
    }
}

enum Apply {
    NoBoard,
    Ok(Vec<String>),
    Err(Vec<String>, String),
}

impl DendriEditorApp {
    pub(super) fn sync_code(&mut self) {
        let epoch = self.session.epoch();
        let board_gen = self.session.board_generation();
        let generation = self.session.project_generation();
        if self.code.bound_epoch != epoch
            || self.code.bound_board_gen != board_gen
            || self.code.bound_generation != generation
        {
            let board = self.session.focused_board_id().map(str::to_owned);
            let project = self.session.project().cloned();
            self.code
                .attach(epoch, board_gen, generation, project, board.as_deref());
        }
        self.code.prepare_visible();
        self.publish_code();
    }

    pub(super) fn paint_code(&mut self, ui: &mut egui::Ui) {
        self.code.prepare_visible();
        let colors = theme::palette_of(ui.ctx());
        let outline = theme::outline_color(&colors);
        let full = ui.max_rect();
        let tab_h = 29.0;
        let inspector_h = (full.height() * 0.28).clamp(96.0, 148.0);
        let middle_h = (full.height() - tab_h - inspector_h).max(100.0);
        let has_modules = self
            .code
            .board()
            .is_some_and(|b| !b.program.modules.is_empty());
        let sidebar_w = if has_modules {
            (full.width() * 0.26)
                .clamp(160.0, 224.0)
                .min(full.width() * 0.4)
        } else {
            (full.width() * 0.24)
                .clamp(132.0, 176.0)
                .min(full.width() * 0.4)
        };

        let tab_rect = Rect::from_min_size(full.min, Vec2::new(full.width(), tab_h));
        let outline_rect = Rect::from_min_size(
            egui::pos2(full.left(), tab_rect.bottom()),
            Vec2::new(sidebar_w, middle_h),
        );
        let editor_rect = Rect::from_min_max(
            egui::pos2(outline_rect.right(), tab_rect.bottom()),
            egui::pos2(full.right(), tab_rect.bottom() + middle_h),
        );
        let inspector_rect =
            Rect::from_min_max(egui::pos2(full.left(), outline_rect.bottom()), full.max);

        // 1. Top underline language tab bar.
        self.code_tabs(ui, tab_rect, &colors, outline);

        // 2. Center split: Symbol outline sidebar + line-numbered syntax-highlighted buffer.
        self.code_outline(ui, outline_rect, &colors, outline);
        self.code_editor(ui, editor_rect, &colors);

        // 3. Bottom inspector underline tab strip + compact monospace output pane.
        self.code_inspector(ui, inspector_rect, &colors, outline);
        let _ = ui.allocate_rect(full, Sense::hover());
        self.publish_code();
    }

    pub(super) fn publish_code(&mut self) {
        if let Some(project) = self.code.take_update() {
            self.session.install_project(project);
            // Record our own committed generation so dirty buffers stay attached.
            self.code.bound_generation = self.session.project_generation();
            self.code.bound_board_gen = self.session.board_generation();
        }
        let (line, column, language, diagnostics) = self.code.status_parts();
        self.session
            .set_code_status(line, column, &language, diagnostics);
    }

    fn code_tabs(&mut self, ui: &mut egui::Ui, rect: Rect, colors: &ThemePalette, outline: Color) {
        ui.painter()
            .rect_filled(rect, 0.0, theme::to_color32(colors.bg_main));
        ui.scope_builder(
            egui::UiBuilder::new()
                .max_rect(rect.shrink2(Vec2::new(6.0, 0.0)))
                .layout(egui::Layout::left_to_right(egui::Align::Center)),
            |ui| {
                ui.set_clip_rect(rect.intersect(ui.clip_rect()));
                ui.spacing_mut().item_spacing.x = 2.0;
                for tab in Tab::ALL {
                    let selected = self.code.tab == tab;
                    if theme::tab_button(ui, tab.label(), selected, colors).clicked() {
                        self.code.select_tab(tab);
                    }
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.add_space(4.0);
                    if !self.code.tab.editable() {
                        theme::badge_chip(
                            ui,
                            "READ-ONLY",
                            colors.status_paused,
                            colors.status_paused,
                            colors,
                        );
                    } else if let Some(board) = self.code.board() {
                        theme::badge_chip(
                            ui,
                            &format!("{} · {}", board.id, board.profile),
                            colors.text_muted,
                            outline,
                            colors,
                        );
                        if self.code.tab != Tab::Asl {
                            let label = if self.code.allow_foreign_preview {
                                "Foreign preview"
                            } else {
                                "Strict foreign"
                            };
                            let tint = if self.code.allow_foreign_preview {
                                colors.accent_cyan
                            } else {
                                colors.text_muted
                            };
                            if ui
                                .add(
                                    egui::Button::new(
                                        egui::RichText::new(label)
                                            .size(10.5)
                                            .color(theme::to_color32(tint)),
                                    )
                                    .fill(theme::to_color32(colors.bg_panel))
                                    .stroke(Stroke::new(1.0, theme::to_color32(outline)))
                                    .corner_radius(3.0),
                                )
                                .on_hover_text(
                                    "Toggle demarcated NOT TRANSLATED cross-language preview vs strict ERR_FOREIGN_EXPORT_BLOCKED export gate",
                                )
                                .clicked()
                            {
                                self.code.toggle_foreign_preview();
                            }
                        }
                    }
                });
            },
        );
        ui.painter().hline(
            rect.x_range(),
            rect.bottom() - 0.5,
            Stroke::new(1.0, theme::to_color32(outline)),
        );
    }

    fn code_outline(
        &mut self,
        ui: &mut egui::Ui,
        rect: Rect,
        colors: &ThemePalette,
        outline: Color,
    ) {
        let files = self.code.module_files();
        let active_mod = self.code.selected_module.clone();
        let symbols = self.code.symbol_rows();
        let has_board = self.code.has_board();
        let mut clicked_module: Option<Option<String>> = None;
        let mut add_requested = false;

        theme::clipped_pane(ui, rect, colors.bg_main, egui::Margin::same(8), |ui| {
            ui.spacing_mut().item_spacing.y = 4.0;
            egui::ScrollArea::vertical()
                .id_salt("code_symbol_outline")
                .max_height(ui.available_height().max(32.0))
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 3.0;
                    if files.len() > 1 {
                        ui.label(
                            egui::RichText::new("Project files")
                                .size(11.0)
                                .strong()
                                .color(theme::to_color32(colors.text_muted)),
                        );
                        for (mod_key, display_path) in &files {
                            let is_selected = active_mod == *mod_key;
                            if theme::selectable_row(
                                ui,
                                display_path,
                                is_selected,
                                true,
                                colors.bg_main,
                                colors,
                            )
                            .clicked()
                            {
                                clicked_module = Some(mod_key.clone());
                            }
                        }
                        ui.add_space(6.0);
                    }

                    ui.label(
                        egui::RichText::new("Symbol outline")
                            .size(11.0)
                            .strong()
                            .color(theme::to_color32(colors.text_muted)),
                    );
                    for row in &symbols {
                        let color = symbol_color(row, colors);
                        ui.label(
                            egui::RichText::new(row)
                                .size(11.5)
                                .family(egui::FontFamily::Monospace)
                                .color(theme::to_color32(color)),
                        );
                    }

                    if has_board {
                        ui.add_space(8.0);
                        let mod_lbl = ui.label(
                            egui::RichText::new("New module")
                                .size(10.5)
                                .strong()
                                .color(theme::to_color32(colors.text_muted)),
                        );
                        let mut draft = std::mem::take(&mut self.code.new_module_name);
                        let out = egui::TextEdit::singleline(&mut draft)
                            .id(ui.make_persistent_id("code_new_module_name"))
                            .font(egui::TextStyle::Monospace)
                            .desired_width((rect.width() - 24.0).max(60.0))
                            .hint_text("control.pid")
                            .show(ui);
                        let resp = egui::Response::clone(&out.response).labelled_by(mod_lbl.id);
                        if resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                            add_requested = true;
                        }
                        self.code.new_module_name = draft;
                        if theme::toolbar_button(ui, "Add module", false, colors).clicked() {
                            add_requested = true;
                        }
                    }
                });
        });
        ui.painter().vline(
            rect.right() - 0.5,
            rect.y_range(),
            Stroke::new(1.0, theme::to_color32(outline)),
        );

        if let Some(target) = clicked_module {
            self.code.select_module(target);
        }
        if add_requested {
            let draft = self.code.new_module_name.clone();
            let _ = self.code.add_module(&draft);
        }
    }

    fn code_editor(&mut self, ui: &mut egui::Ui, rect: Rect, colors: &ThemePalette) {
        let subtle = theme::subtle_outline_color(colors);
        ui.painter()
            .rect_filled(rect, 0.0, theme::to_color32(colors.bg_surface));
        if !self.code.has_board() {
            theme::clipped_pane(ui, rect, colors.bg_surface, egui::Margin::same(12), |ui| {
                ui.label(
                    egui::RichText::new("No board loaded")
                        .size(12.0)
                        .color(theme::to_color32(colors.text_muted)),
                );
            });
            return;
        }
        let header_h = 24.0;
        let header_rect = Rect::from_min_size(rect.min, Vec2::new(rect.width(), header_h));
        let buf_rect = Rect::from_min_max(egui::pos2(rect.left(), header_rect.bottom()), rect.max);

        let (line, col, _, _) = self.code.status_parts();
        ui.painter()
            .rect_filled(header_rect, 0.0, theme::to_color32(colors.bg_low));
        let source_label_id = ui
            .scope_builder(
                egui::UiBuilder::new()
                    .max_rect(header_rect.shrink2(Vec2::new(10.0, 0.0)))
                    .layout(egui::Layout::left_to_right(egui::Align::Center)),
                |ui| {
                    ui.set_clip_rect(header_rect.intersect(ui.clip_rect()));
                    let source_label = ui.label(
                        egui::RichText::new(self.code.source_label())
                            .size(11.0)
                            .strong()
                            .color(theme::to_color32(colors.text_muted)),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(
                            egui::RichText::new(format!("Ln {line}, Col {col}"))
                                .size(11.0)
                                .family(egui::FontFamily::Monospace)
                                .color(theme::to_color32(colors.text_muted)),
                        );
                    });
                    source_label.id
                },
            )
            .inner;
        ui.painter().hline(
            header_rect.x_range(),
            header_rect.bottom() - 0.5,
            Stroke::new(1.0, theme::to_color32(subtle)),
        );

        theme::clipped_pane(ui, buf_rect, colors.bg_surface, egui::Margin::ZERO, |ui| {
            let mut buffer = self.code.editor_text();
            let line_count = buffer.split('\n').count().max(1);
            let digits = line_count.to_string().len().max(2);
            let gutter_w = ((digits as f32) * 9.0 + 18.0).max(42.0);
            let palette = *colors;
            let mut layouter = |ui: &egui::Ui, text: &dyn egui::TextBuffer, _wrap: f32| {
                // Disable soft-wrap inside `ScrollArea::both` so long lines scroll
                // horizontally and every source line maps cleanly 1:1 with the gutter.
                let job = highlight::highlight_with_palette(text.as_str(), f32::INFINITY, &palette);
                ui.painter().layout_job(job)
            };
            let scroll_h = buf_rect.height().max(40.0);
            let edit_w = (buf_rect.width() - gutter_w - 16.0).max(80.0);
            let active_line = usize::try_from(line).unwrap_or(1);
            let scroll_out = egui::ScrollArea::both()
                .id_salt("code_buffer_scroll")
                .max_height(scroll_h)
                .show(ui, |ui| {
                    ui.horizontal_top(|ui| {
                        ui.spacing_mut().item_spacing.x = 0.0;
                        let _ = ui.allocate_exact_size(Vec2::new(gutter_w, 0.0), Sense::hover());
                        egui::Frame::NONE
                            .inner_margin(egui::Margin::symmetric(8, 6))
                            .show(ui, |ui| {
                                let output = egui::TextEdit::multiline(&mut buffer)
                                    .id(ui.make_persistent_id("code_source"))
                                    .frame(egui::Frame::NONE)
                                    .desired_width(edit_w)
                                    .desired_rows(line_count.max(12))
                                    .interactive(self.code.tab.editable())
                                    .layouter(&mut layouter)
                                    .show(ui);
                                if let Some(range) = output.cursor_range {
                                    self.code.set_cursor(range.primary.index.into());
                                }
                                let response = egui::Response::clone(&output.response)
                                    .labelled_by(source_label_id);
                                if self.code.tab.editable() && response.changed() {
                                    let _ = self.code.apply_editor(&buffer);
                                }
                                (output.galley, output.galley_pos)
                            })
                            .inner
                    })
                    .inner
                });

            let (galley, galley_pos) = scroll_out.inner;
            let viewport = scroll_out.inner_rect;
            let gutter_rect = Rect::from_min_max(
                viewport.min,
                egui::pos2(
                    (viewport.left() + gutter_w).min(viewport.right()),
                    viewport.bottom(),
                ),
            );
            let gutter_painter = ui.painter_at(gutter_rect);
            gutter_painter.rect_filled(gutter_rect, 0.0, theme::to_color32(colors.bg_main));
            gutter_painter.vline(
                gutter_rect.right() - 0.5,
                gutter_rect.y_range(),
                Stroke::new(1.0, theme::to_color32(subtle)),
            );
            let gutter_font = egui::FontId::monospace(highlight::EDITOR_FONT_SIZE);
            for (line_num, center_y) in gutter_line_anchors(&galley, galley_pos.y) {
                if center_y < gutter_rect.top() - 32.0 || center_y > gutter_rect.bottom() + 32.0 {
                    continue;
                }
                let color = if line_num == active_line {
                    colors.text_heading
                } else {
                    colors.text_muted
                };
                gutter_painter.text(
                    egui::pos2(gutter_rect.right() - 8.0, center_y),
                    egui::Align2::RIGHT_CENTER,
                    line_num.to_string(),
                    gutter_font.clone(),
                    theme::to_color32(color),
                );
            }
        });
    }

    fn code_inspector(
        &mut self,
        ui: &mut egui::Ui,
        rect: Rect,
        colors: &ThemePalette,
        outline: Color,
    ) {
        let tab_h = 28.0;
        let tab_rect = Rect::from_min_size(rect.min, Vec2::new(rect.width(), tab_h));
        let body_rect = Rect::from_min_max(egui::pos2(rect.left(), tab_rect.bottom()), rect.max);

        ui.painter()
            .rect_filled(tab_rect, 0.0, theme::to_color32(colors.bg_main));
        ui.scope_builder(
            egui::UiBuilder::new()
                .max_rect(tab_rect.shrink2(Vec2::new(6.0, 0.0)))
                .layout(egui::Layout::left_to_right(egui::Align::Center)),
            |ui| {
                ui.set_clip_rect(tab_rect.intersect(ui.clip_rect()));
                ui.spacing_mut().item_spacing.x = 2.0;
                for panel in Inspector::ALL {
                    let selected = self.code.panel == panel;
                    if theme::tab_button(ui, panel.label(), selected, colors).clicked() {
                        self.code.panel = panel;
                    }
                }
            },
        );
        ui.painter().hline(
            rect.x_range(),
            rect.top() + 0.5,
            Stroke::new(1.0, theme::to_color32(outline)),
        );
        ui.painter().hline(
            rect.x_range(),
            tab_rect.bottom() - 0.5,
            Stroke::new(1.0, theme::to_color32(theme::subtle_outline_color(colors))),
        );

        theme::clipped_pane(
            ui,
            body_rect,
            colors.bg_surface,
            egui::Margin::symmetric(12, 6),
            |ui| {
                egui::ScrollArea::vertical()
                    .id_salt("code_inspector_scroll")
                    .max_height(ui.available_height().max(32.0))
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 3.0;
                        let panel = self.code.panel;
                        for row in self.code.panel_rows() {
                            let color = inspector_row_color(panel, &row, colors);
                            ui.label(
                                egui::RichText::new(row)
                                    .size(12.0)
                                    .family(egui::FontFamily::Monospace)
                                    .color(theme::to_color32(color)),
                            );
                        }
                    });
            },
        );
    }
}

/// Compute `(1-based logical line number, vertical center Y)` pairs directly from the
/// laid-out `egui::Galley` rows of the code `TextEdit`.
///
/// Anchoring every gutter number to the exact visual row geometry guarantees zero
/// vertical drift regardless of font size, zoom factor, blank lines, trailing newlines,
/// or soft-wrapped continuation rows.
fn gutter_line_anchors(galley: &egui::Galley, galley_pos_y: f32) -> Vec<(usize, f32)> {
    let mut anchors = Vec::with_capacity(galley.rows.len());
    let mut line_num: usize = 1;
    let mut starts_logical_line = true;
    for row in &galley.rows {
        if starts_logical_line {
            anchors.push((line_num, galley_pos_y + row.rect().center().y));
            line_num = line_num.saturating_add(1);
        }
        starts_logical_line = row.ends_with_newline;
    }
    anchors
}

fn default_tab_for_board(board: &Board) -> Tab {
    match board.authoring_language {
        AuthoringLanguage::Asl => Tab::Asl,
        AuthoringLanguage::Cpp => Tab::Cpp,
        AuthoringLanguage::St | AuthoringLanguage::Ladder | AuthoringLanguage::Sfc => Tab::St,
        AuthoringLanguage::Micropython => Tab::Micropython,
        AuthoringLanguage::Rust => Tab::Rust,
    }
}

fn root_display_path(board: &Board, tab: Tab) -> String {
    for pou in &board.program.pous {
        if let Some(p) = board.presentation.origin_files.get(&pou.id)
            && !p.is_empty()
        {
            return p.clone();
        }
    }
    for td in &board.program.types {
        let id = match td {
            TypeDecl::Struct { id, .. }
            | TypeDecl::Enum { id, .. }
            | TypeDecl::Interface { id, .. }
            | TypeDecl::Extends { id, .. }
            | TypeDecl::Implements { id, .. }
            | TypeDecl::Foreign { id, .. } => id,
        };
        if let Some(p) = board.presentation.origin_files.get(id)
            && !p.is_empty()
        {
            return p.clone();
        }
    }
    match tab {
        Tab::Micropython => "main.py".to_owned(),
        Tab::Rust => "src/main.rs".to_owned(),
        Tab::St | Tab::Ladder | Tab::Grafcet => "program.st".to_owned(),
        Tab::Cpp | Tab::Asl => "sketch.ino".to_owned(),
    }
}

fn module_display_path(
    module: &dendri_ast::ModuleDecl,
    origin_files: &std::collections::BTreeMap<dendri_ast::NodeId, String>,
    tab: Tab,
) -> String {
    if let Some(path) = origin_files.get(&module.id)
        && !path.is_empty()
    {
        return path.clone();
    }
    let ext = match tab {
        Tab::Micropython => "py",
        Tab::Rust => "rs",
        Tab::St | Tab::Ladder | Tab::Grafcet => "st",
        Tab::Cpp | Tab::Asl => "cpp",
    };
    format!("{}.{ext}", module.name.replace('.', "/"))
}

fn symbol_color(row: &str, colors: &ThemePalette) -> Color {
    if row.starts_with("Module ") {
        colors.prism_keyword
    } else if row.starts_with("POU ") {
        colors.prism_function
    } else if row.starts_with("Tag ") {
        colors.accent_cyan
    } else if row.starts_with("Data ") {
        colors.text_main
    } else if row == "No symbols" {
        colors.text_muted
    } else {
        colors.prism_type
    }
}

fn inspector_row_color(panel: Inspector, row: &str, colors: &ThemePalette) -> Color {
    match panel {
        Inspector::Diagnostics => {
            if row == "No diagnostics" {
                colors.status_running
            } else {
                let lower = row.to_ascii_lowercase();
                if lower.contains("error") {
                    colors.status_fault
                } else if lower.contains("warn") {
                    colors.status_paused
                } else {
                    colors.text_main
                }
            }
        }
        Inspector::Tags => {
            if row == "No tags" {
                colors.text_muted
            } else {
                colors.accent_cyan
            }
        }
        Inspector::Comments => {
            if row == "No comments" {
                colors.text_muted
            } else {
                colors.prism_comment
            }
        }
        Inspector::Packs => {
            if row == "No packs" {
                colors.text_muted
            } else {
                colors.status_running
            }
        }
        Inspector::Assumptions | Inspector::Foreign => colors.text_muted,
    }
}

fn context_for(board: &Board) -> BoardContext {
    BoardContext::for_profile(&board.id, board.profile.as_str())
}

fn messages(diagnostics: &[Diagnostic]) -> Vec<String> {
    diagnostics
        .iter()
        .map(|diag| format!("{}: {}", diag.severity.as_str(), diag.message))
        .collect()
}

fn board_pous(board: &Board) -> Vec<&Pou> {
    let mut pous = Vec::new();
    for module in &board.program.modules {
        pous.extend(module.pous.iter());
    }
    pous.extend(board.program.pous.iter());
    pous
}

fn derived_projection(board: Option<&Board>, chart: bool) -> String {
    let Some(board) = board else {
        return "No board loaded".to_owned();
    };
    let mut lines = Vec::new();
    for pou in board_pous(board) {
        match &pou.body {
            PouBody::Network(net) if !chart => {
                lines.push(format!("PROGRAM {}", pou.name));
                for stmt in project_network_to_statements(net) {
                    format_stmt(&stmt, 1, &mut lines);
                }
                lines.push("END_PROGRAM".to_owned());
            }
            PouBody::Chart(sfc) if chart => {
                lines.push(format!("PROGRAM {}", pou.name));
                for stmt in project_chart_to_statements(sfc) {
                    format_stmt(&stmt, 1, &mut lines);
                }
                lines.push("END_PROGRAM".to_owned());
            }
            PouBody::Network(_) | PouBody::Chart(_) | PouBody::Statements(_) => {}
        }
    }
    if lines.is_empty() {
        if chart {
            "No grafcet chart".to_owned()
        } else {
            "No ladder network".to_owned()
        }
    } else {
        lines.join("\n")
    }
}

fn format_stmt(stmt: &Stmt, depth: usize, out: &mut Vec<String>) {
    let pad = "  ".repeat(depth);
    match &stmt.kind {
        StmtKind::Assign { target, value } => {
            out.push(format!(
                "{pad}{} := {};",
                format_lvalue(target),
                format_expr(value)
            ));
        }
        StmtKind::Call { callee, args } => {
            let rendered: Vec<String> = args
                .iter()
                .map(|arg| match &arg.name {
                    Some(name) => format!("{name} := {}", format_expr(&arg.value)),
                    None => format_expr(&arg.value),
                })
                .collect();
            out.push(format!("{pad}{callee}({});", rendered.join(", ")));
        }
        StmtKind::MethodCall {
            receiver,
            method,
            args,
        } => {
            let rendered: Vec<String> = args
                .iter()
                .map(|arg| match &arg.name {
                    Some(name) => format!("{name} := {}", format_expr(&arg.value)),
                    None => format_expr(&arg.value),
                })
                .collect();
            out.push(format!(
                "{pad}{}.{method}({});",
                format_lvalue(receiver),
                rendered.join(", ")
            ));
        }
        StmtKind::FbInvoke { instance, inputs } => {
            let rendered: Vec<String> = inputs
                .iter()
                .map(|(name, expr)| format!("{name} := {}", format_expr(expr)))
                .collect();
            out.push(format!(
                "{pad}{}({});",
                format_lvalue(instance),
                rendered.join(", ")
            ));
        }
        StmtKind::If {
            condition,
            then_body,
            elif_arms,
            else_body,
        } => {
            out.push(format!("{pad}IF {} THEN", format_expr(condition)));
            for inner in then_body {
                format_stmt(inner, depth + 1, out);
            }
            for arm in elif_arms {
                out.push(format!("{pad}ELSIF {} THEN", format_expr(&arm.condition)));
                for inner in &arm.body {
                    format_stmt(inner, depth + 1, out);
                }
            }
            if !else_body.is_empty() {
                out.push(format!("{pad}ELSE"));
                for inner in else_body {
                    format_stmt(inner, depth + 1, out);
                }
            }
            out.push(format!("{pad}END_IF;"));
        }
        StmtKind::Switch {
            scrutinee,
            cases,
            default,
        } => {
            out.push(format!("{pad}CASE {} OF", format_expr(scrutinee)));
            for case in cases {
                let labels: Vec<String> = case
                    .patterns
                    .iter()
                    .map(|pat| match pat {
                        CasePattern::Value(expr) => format_expr(expr),
                        CasePattern::Range { start, end } => {
                            format!("{}..{}", format_expr(start), format_expr(end))
                        }
                    })
                    .collect();
                out.push(format!("{pad}  {}:", labels.join(", ")));
                for inner in &case.body {
                    format_stmt(inner, depth + 2, out);
                }
            }
            if let Some(body) = default {
                out.push(format!("{pad}ELSE"));
                for inner in body {
                    format_stmt(inner, depth + 1, out);
                }
            }
            out.push(format!("{pad}END_CASE;"));
        }
        StmtKind::While { condition, body } => {
            out.push(format!("{pad}WHILE {} DO", format_expr(condition)));
            for inner in body {
                format_stmt(inner, depth + 1, out);
            }
            out.push(format!("{pad}END_WHILE;"));
        }
        StmtKind::For {
            counter,
            from,
            to,
            step,
            inclusive: _,
            body,
        } => {
            out.push(format!(
                "{pad}FOR {counter} := {} TO {} BY {} DO",
                format_expr(from),
                format_expr(to),
                format_expr(step)
            ));
            for inner in body {
                format_stmt(inner, depth + 1, out);
            }
            out.push(format!("{pad}END_FOR;"));
        }
        StmtKind::Break => out.push(format!("{pad}EXIT;")),
        StmtKind::Continue => out.push(format!("{pad}CONTINUE;")),
        StmtKind::Return { value } => match value {
            Some(expr) => out.push(format!("{pad}RETURN {};", format_expr(expr))),
            None => out.push(format!("{pad}RETURN;")),
        },
        StmtKind::Wait { duration } => {
            out.push(format!("{pad}WAIT({});", format_expr(duration)));
        }
        StmtKind::Foreign { language, text, .. } => {
            out.push(format!("{pad}(* foreign {language}: {text} *)"));
        }
    }
}

fn format_lvalue(lv: &LValue) -> String {
    match lv {
        LValue::Var { name, .. } => name.clone(),
        LValue::Index { base, index, .. } => {
            format!("{}[{}]", format_lvalue(base), format_expr(index))
        }
        LValue::Field { base, field, .. } => format!("{}.{field}", format_lvalue(base)),
    }
}

fn format_expr(expr: &Expr) -> String {
    match &expr.kind {
        ExprKind::Literal(lit) => match lit {
            Literal::Bool(true) => "TRUE".to_owned(),
            Literal::Bool(false) => "FALSE".to_owned(),
            Literal::Int(value) => value.to_string(),
            Literal::Float(value) => value.to_string(),
            Literal::TimeUs(us) => format!("T#{us}us"),
            Literal::String(text) => format!("'{text}'"),
        },
        ExprKind::Ident(name) => name.clone(),
        ExprKind::Index { base, index } => {
            format!("{}[{}]", format_expr(base), format_expr(index))
        }
        ExprKind::Field { base, field } => format!("{}.{field}", format_expr(base)),
        ExprKind::Call { callee, args } => {
            let rendered: Vec<String> = args
                .iter()
                .map(|arg| match &arg.name {
                    Some(name) => format!("{name} := {}", format_expr(&arg.value)),
                    None => format_expr(&arg.value),
                })
                .collect();
            format!("{callee}({})", rendered.join(", "))
        }
        ExprKind::MethodCall {
            receiver,
            method,
            args,
        } => {
            let rendered: Vec<String> = args
                .iter()
                .map(|arg| match &arg.name {
                    Some(name) => format!("{name} := {}", format_expr(&arg.value)),
                    None => format_expr(&arg.value),
                })
                .collect();
            format!(
                "{}.{method}({})",
                format_expr(receiver),
                rendered.join(", ")
            )
        }
        ExprKind::Unary { op, operand } => {
            let op_text = match op {
                UnaryOp::Neg => "-",
                UnaryOp::Pos => "+",
                UnaryOp::Not => "NOT ",
                UnaryOp::BitNot => "NOT ",
            };
            format!("({op_text}{})", format_expr(operand))
        }
        ExprKind::Binary { op, left, right } => {
            let op_text = match op {
                BinaryOp::Mul => "*",
                BinaryOp::Div => "/",
                BinaryOp::Mod => "MOD",
                BinaryOp::Add => "+",
                BinaryOp::Sub => "-",
                BinaryOp::Shl => "SHL",
                BinaryOp::Shr => "SHR",
                BinaryOp::Lt => "<",
                BinaryOp::Le => "<=",
                BinaryOp::Gt => ">",
                BinaryOp::Ge => ">=",
                BinaryOp::Eq => "=",
                BinaryOp::Ne => "<>",
                BinaryOp::BitAnd => "&",
                BinaryOp::BitXor => "XOR",
                BinaryOp::BitOr => "|",
                BinaryOp::And => "AND",
                BinaryOp::Xor => "XOR",
                BinaryOp::Or => "OR",
            };
            format!("({} {op_text} {})", format_expr(left), format_expr(right))
        }
        ExprKind::Foreign { language, text } => format!("FOREIGN('{language}', '{text}')"),
    }
}

fn nonempty(rows: Vec<String>, empty: &str) -> Vec<String> {
    if rows.is_empty() {
        vec![empty.to_owned()]
    } else {
        rows
    }
}

fn tag_rows(board: Option<&Board>) -> Vec<String> {
    let Some(board) = board else {
        return Vec::new();
    };
    board
        .program
        .hardware
        .iter()
        .map(|tag| format!("{} {} {}", tag.label, tag.pin, hardware_kind(tag.kind)))
        .collect()
}

fn comment_rows(board: Option<&Board>) -> Vec<String> {
    let Some(board) = board else {
        return Vec::new();
    };
    board
        .comments
        .iter()
        .map(|comment| format!("{} {}", comment.id, comment.text))
        .collect()
}

fn assumption_rows(board: Option<&Board>) -> Vec<String> {
    let Some(board) = board else {
        return Vec::new();
    };
    board
        .assumptions
        .iter()
        .map(|assumption| {
            format!(
                "{} {} {}",
                assumption.node,
                assumption_policy(assumption.policy),
                assumption.note
            )
        })
        .collect()
}

fn foreign_rows(board: Option<&Board>) -> Vec<String> {
    let Some(board) = board else {
        return Vec::new();
    };
    let mut rows = Vec::new();
    for decl in &board.program.types {
        if let Some(line) = foreign_line(decl) {
            rows.push(line);
        }
    }
    for module in &board.program.modules {
        for decl in &module.types {
            if let Some(line) = foreign_line(decl) {
                rows.push(line);
            }
        }
    }
    rows
}

fn pack_rows(doc: Option<&BoardDoc>) -> Vec<String> {
    let Some(doc) = doc else {
        return Vec::new();
    };
    doc.packs
        .iter()
        .map(|pack| format!("{} {}", pack.id, pack.version))
        .collect()
}

fn type_symbol(decl: &TypeDecl) -> String {
    match decl {
        TypeDecl::Struct { name, .. } => format!("Type {name}"),
        TypeDecl::Enum { name, .. } => format!("Type {name}"),
        TypeDecl::Interface { name, .. } => format!("Interface {name}"),
        TypeDecl::Extends {
            fb_name, base_fb, ..
        } => format!("Extends {fb_name} : {base_fb}"),
        TypeDecl::Implements {
            fb_name,
            interfaces,
            ..
        } => format!("Implements {fb_name} : {}", interfaces.join(", ")),
        TypeDecl::Foreign { name, text, .. } => {
            let title = name.clone().unwrap_or_else(|| text.clone());
            format!("Foreign {title}")
        }
    }
}

fn foreign_line(decl: &TypeDecl) -> Option<String> {
    match decl {
        TypeDecl::Struct { .. }
        | TypeDecl::Enum { .. }
        | TypeDecl::Interface { .. }
        | TypeDecl::Extends { .. }
        | TypeDecl::Implements { .. } => None,
        TypeDecl::Foreign {
            name,
            language,
            fidelity,
            text,
            pack_hint,
            ..
        } => {
            let title = name.clone().unwrap_or_else(|| "unnamed".to_owned());
            let rank = match fidelity {
                ForeignFidelity::F0 => "F0",
                ForeignFidelity::F1 => "F1",
                ForeignFidelity::F2 => "F2",
            };
            let pack = pack_hint.as_deref().unwrap_or("no pack");
            Some(format!("Foreign {title} {language} {rank} {pack} {text}"))
        }
    }
}

fn hardware_kind(kind: HardwareKind) -> &'static str {
    match kind {
        HardwareKind::DigitalIn => "digital in",
        HardwareKind::DigitalOut => "digital out",
        HardwareKind::DigitalBidirectional => "bidirectional",
        HardwareKind::AnalogIn => "analog in",
        HardwareKind::AnalogOut => "analog out",
        HardwareKind::PwmOut => "pwm",
        HardwareKind::BusPin => "bus",
    }
}

fn assumption_policy(policy: AssumptionPolicy) -> &'static str {
    match policy {
        AssumptionPolicy::NoEffect => "no effect",
        AssumptionPolicy::ReturnValue => "return value",
        AssumptionPolicy::UserModel => "user model",
    }
}

fn line_col(text: &str, index: usize) -> (u32, u32) {
    let mut line = 1u32;
    let mut column = 1u32;
    for (offset, ch) in text.char_indices() {
        if offset >= index {
            break;
        }
        if ch == '\n' {
            line = line.saturating_add(1);
            column = 1;
        } else {
            column = column.saturating_add(1);
        }
    }
    (line, column)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keymap::Action;
    use crate::prefs::Preferences;
    use crate::session::AppKind;
    use dendri_ast::{AuthoringLanguage, Comment};
    use dendri_frontend_core::{
        BoardProgramBundle, assert_c1_multiset_invariant, assert_c4_reimport_idempotence,
        assert_c5_comment_fields, verify_frontend_roundtrip,
    };

    const FIXTURE: &str = r#"
[project]
schema_version = "2.0"
asl_version = "0.1.0"
requires = ["asl-core@1"]
name = "Code Fixture"

[[boards]]
id = "uno"
profile = "arduino-uno-r3"
authoring_language = "cpp"
execution = "cooperative"

[[boards.comments]]
id = "c_keep"
anchor = { kind = "board", id = "uno" }
placement = "header"
text = " Proteção térmica: ação imediata"
origin = { language = "cpp", style = "line" }

[[boards]]
id = "plc"
profile = "plc-1200-open-1214"
authoring_language = "ladder"
execution = "plc_scan"
scan_period_us = 10000
"#;

    const BLINK: &str = r#"// Blink sketch with button input
#include <Arduino.h>

#define LED_PIN 13
const uint8_t btnPin = 2;
const uint32_t BLINK_MS = 250;

void setup() {
  pinMode(LED_PIN, OUTPUT);
  pinMode(btnPin, INPUT_PULLUP);
}

void loop() {
  bool pressed = !digitalRead(btnPin);
  if (pressed) {
    digitalWrite(LED_PIN, HIGH);
    delay(BLINK_MS);
    digitalWrite(LED_PIN, LOW);
    delay(BLINK_MS);
  }
}
"#;

    fn studio() -> CodeStudio {
        let mut code = CodeStudio::new();
        code.open_str(FIXTURE).expect("fixture");
        code
    }

    fn comments(code: &CodeStudio) -> Vec<Comment> {
        code.board().expect("board").comments.clone()
    }

    fn authoring(code: &CodeStudio, id: &str) -> Option<AuthoringLanguage> {
        code.project
            .as_ref()?
            .boards
            .iter()
            .find(|board| board.id == id)
            .map(|board| board.authoring_language)
    }

    #[test]
    fn round_trip_and_comment_conservation_go_through_the_editor() {
        let mut code = studio();
        let original = comments(&code);
        assert!(
            original
                .iter()
                .any(|comment| comment.text.contains("ação imediata"))
        );

        code.select_tab(Tab::Asl);
        let asl = code.editor_text();
        code.apply_asl(&asl).expect("asl round trip");
        assert_c1_multiset_invariant(&original, &comments(&code)).expect("asl C1");
        assert_eq!(authoring(&code, "plc"), Some(AuthoringLanguage::Ladder));
        assert_eq!(authoring(&code, "uno"), Some(AuthoringLanguage::Cpp));

        code.apply_cpp(BLINK)
            .unwrap_or_else(|err| panic!("{err}: {:?}", code.diagnostics));
        assert!(
            comments(&code)
                .iter()
                .any(|comment| comment.text.contains("ação imediata"))
        );
        assert!(
            code.rows(Inspector::Tags)
                .iter()
                .any(|row| row.contains("LED_PIN") && row.contains("D13"))
        );
        assert_eq!(authoring(&code, "plc"), Some(AuthoringLanguage::Ladder));
        let symbols = code.symbol_rows();
        assert!(symbols.iter().any(|row| row.contains("OB_MAIN")));

        code.select_tab(Tab::Cpp);
        let exported = code.editor_text();
        assert!(exported.contains("ação imediata"));
        assert!(exported.contains("digitalWrite"));
        let frontend = CppFrontend::new();
        let ctx = context_for(code.board().expect("board"));
        assert_c4_reimport_idempotence(&frontend, &comments(&code), &ctx).expect("C4");
        assert_c5_comment_fields(&comments(&code)).expect("C5");
        let bundle = BoardProgramBundle::from_board(code.board().expect("board"));
        verify_frontend_roundtrip(&frontend, &bundle, &ctx).expect("lossless round trip");

        let revision = code.doc.as_ref().expect("doc").revision;
        let kept = comments(&code);
        let symbols_before = code.symbol_rows();
        let broken = "void setup() { SYNTAX_ERR";
        assert!(code.apply_cpp(broken).is_err());
        assert_eq!(code.doc.as_ref().expect("doc").revision, revision);
        assert_eq!(comments(&code), kept);
        assert_eq!(code.symbol_rows(), symbols_before);
        assert_eq!(
            code.doc
                .as_ref()
                .expect("doc")
                .dirty_buffer(CPP_VIEW)
                .expect("dirty")
                .source,
            broken
        );
        code.select_tab(Tab::Asl);
        code.select_tab(Tab::Cpp);
        assert_eq!(code.editor_text(), broken);
        assert_eq!(authoring(&code, "plc"), Some(AuthoringLanguage::Ladder));

        let bad = "[[[not toml";
        assert!(code.apply_asl(bad).is_err());
        assert_eq!(code.doc.as_ref().expect("doc").revision, revision);
        assert_eq!(comments(&code), kept);
        assert_eq!(
            code.doc
                .as_ref()
                .expect("doc")
                .dirty_buffer(ASL_VIEW)
                .expect("asl dirty")
                .source,
            bad
        );
        assert!(code.doc.as_ref().expect("doc").has_dirty_buffer(CPP_VIEW));
        code.select_tab(Tab::Cpp);
        code.select_tab(Tab::Asl);
        assert_eq!(code.editor_text(), bad);
        assert!(
            code.rows(Inspector::Comments)
                .iter()
                .any(|row| row.contains("ação imediata"))
        );
        assert_eq!(
            code.rows(Inspector::Foreign),
            vec!["No foreign nodes".to_owned()]
        );
        assert_eq!(code.rows(Inspector::Packs), vec!["No packs".to_owned()]);
        assert_eq!(
            code.rows(Inspector::Assumptions),
            vec!["No assumptions".to_owned()]
        );
    }

    #[test]
    fn code_status_reports_language_and_diagnostics() {
        let dir = tempfile::tempdir().expect("temp");
        let path = dir.path().join("fixture.toml");
        std::fs::write(&path, FIXTURE).expect("write");
        let mut app = DendriEditorApp::with_preferences(Preferences::default(), None, false);
        app.session.open_path(&path).expect("open");
        app.perform(Action::OpenCodeStudio);
        app.sync_code();
        let status = app.session.status_text(Some(AppKind::CodeStudio));
        assert!(status.summary.contains("C++"));
        assert!(status.summary.contains("Ln "));
        assert!(app.code.apply_cpp("void setup() { SYNTAX_ERR").is_err());
        app.publish_code();
        let status = app.session.status_text(Some(AppKind::CodeStudio));
        assert!(status.summary.contains("C++"));
        assert!(!status.summary.contains("diagnostics 0"));
    }

    #[test]
    fn codestudio_window_has_authoring_tabs_and_projections() {
        use egui_kittest::kittest::Queryable;
        let dir = tempfile::tempdir().expect("temp");
        let path = dir.path().join("fixture.toml");
        std::fs::write(&path, FIXTURE).expect("write");
        let mut harness = egui_kittest::Harness::builder()
            .with_size(egui::vec2(1280.0, 800.0))
            .build_eframe(|_cc| {
                let mut app =
                    DendriEditorApp::with_preferences(Preferences::default(), None, false);
                app.session.open_path(&path).expect("open");
                app.perform(Action::OpenCodeStudio);
                app
            });
        let _ = harness.run_ok();
        for label in [
            "C++",
            "IEC ST",
            "MicroPython",
            "Rust",
            "ASL",
            "Ladder projection",
            "GRAFCET projection",
            "Symbol outline",
            "Diagnostics",
            "Board I/O Tag Table",
            "Comments",
            "Assumptions",
            "Foreign",
            "Packs",
            "C++ source",
        ] {
            assert!(harness.query_by_label(label).is_some(), "{label}");
        }
        assert!(harness.query_by_label("ladder-ro").is_none(), "ladder-ro");
    }

    #[test]
    fn micropython_and_rust_tabs_roundtrip_and_project_live_board() {
        const ESP32_FIXTURE: &str = r#"
[project]
schema_version = "2.0"
asl_version = "0.1.0"
requires = ["asl-core@1"]
name = "ESP32 Multi-Lang"

[[boards]]
id = "esp"
profile = "esp32-devkitc-v4"
authoring_language = "micropython"
execution = "cooperative"
"#;
        let mut code = CodeStudio::new();
        code.open_str(ESP32_FIXTURE).expect("open esp32 fixture");

        let mpy_src = r#"from machine import Pin

btn = Pin(4, Pin.IN, Pin.PULL_UP)
led = Pin(2, Pin.OUT)

def loop():
    led.value(not btn.value())
"#;
        code.apply_mpy(mpy_src)
            .unwrap_or_else(|err| panic!("apply_mpy failed: {err}: {:?}", code.diagnostics));
        code.select_tab(Tab::Micropython);
        assert!(code.editor_text().contains("from machine import"));
        assert!(code.editor_text().contains("led.value("));

        // Project the exact same board into Rust HAL tab and edit it back!
        code.select_tab(Tab::Rust);
        let projected_rust = code.editor_text();
        assert!(
            projected_rust.contains("use dendri_hal::prelude::*;"),
            "expected Rust HAL projection, got:\n{projected_rust}"
        );
        assert!(projected_rust.contains("pub struct Program"));
        code.apply_rust(&projected_rust)
            .unwrap_or_else(|err| panic!("apply_rust failed: {err}: {:?}", code.diagnostics));

        // Verify cross-tab reprojection back to MicroPython stays clean.
        code.select_tab(Tab::Micropython);
        assert!(code.editor_text().contains("led.value("));
    }

    #[test]
    fn derived_projection_formats_readable_statements_without_debug_dump() {
        use dendri_ast::{BoardLayout, ExecutionKind, Project, ProjectMeta};
        use dendri_frontend_core::LanguageFrontend;
        use dendri_lang_ladder::LadderFrontend;
        use dendri_span::Span;

        let src = r#"VAR_GLOBAL
    StartBtn AT %IX0.0 : BOOL;
    MotorOut AT %QX0.0 : BOOL;
END_VAR

NETWORK OB_MAIN
    RUNG 0 (n_r0): | | StartBtn @(0, 0, n_c_start) -- ( ) MotorOut @(0, 1, n_coil_motor);
END_NETWORK
"#;
        let ctx = BoardContext::plc_1200_open_1214("plc");
        let parsed = LadderFrontend::new()
            .parse(src, &ctx)
            .expect("ladder parse");
        let board = Board {
            id: "plc".to_owned(),
            profile: "plc-1200-open-1214".to_owned(),
            authoring_language: AuthoringLanguage::Ladder,
            execution: ExecutionKind::PlcScan,
            scan_period_us: Some(10_000),
            layout: BoardLayout::default(),
            program: parsed.value.program,
            comments: parsed.value.comments,
            assumptions: parsed.value.assumptions,
            presentation: parsed.value.presentation,
            span: Span::default(),
        };
        let project = Project {
            meta: ProjectMeta {
                schema_version: "2.0".to_owned(),
                asl_version: "0.1.0".to_owned(),
                requires: vec!["asl-core@1".to_owned()],
                name: "LadderProj".to_owned(),
                author: String::new(),
                description: String::new(),
            },
            libraries: Vec::new(),
            packs: Vec::new(),
            comments: Vec::new(),
            boards: vec![board],
            components: Vec::new(),
            wires: Vec::new(),
        };
        let rendered = derived_projection(project.boards.first(), false);
        assert!(rendered.contains("PROGRAM OB_MAIN"), "{rendered}");
        assert!(rendered.contains("MotorOut :="), "{rendered}");
        assert!(rendered.contains("END_PROGRAM"), "{rendered}");
        assert!(
            !rendered.contains("Stmt {"),
            "raw debug output leaked: {rendered}"
        );

        let mut app = DendriEditorApp::with_preferences(Preferences::default(), None, false);
        app.session.install_project(project);
        app.sync_code();
        app.sync_ladder();
        app.ladder.add_rung().expect("add rung");
        app.publish_ladder();
        app.sync_code();
        assert_eq!(app.code.bound_generation, app.session.project_generation());
        assert_eq!(
            app.code
                .board()
                .and_then(|board| board.program.pous.first())
                .and_then(|pou| match &pou.body {
                    PouBody::Network(net) => Some(net.rungs.len()),
                    PouBody::Statements(_) | PouBody::Chart(_) => None,
                }),
            Some(2)
        );
    }

    #[test]
    fn gutter_line_anchors_align_with_galley_rows_including_blank_and_wrapped_lines() {
        let palette = ThemePalette::DARK;
        let ctx = egui::Context::default();
        let sample = "#include <Arduino.h>\n\n// Comment\nconst uint8_t pinoLED = 13;\n\nvoid setup() {\n  pinMode(pinoLED, OUTPUT);\n}\n\nvoid loop() {\n  digitalWrite(pinoLED, HIGH);\n  delay(1000);\n  digitalWrite(pinoLED, LOW);\n  delay(1000);\n}\n";

        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            // Unwrapped layout: every newline-delimited logical line (including the
            // trailing empty line after the final `\n`) maps 1:1 to a galley row.
            let job = highlight::highlight_with_palette(sample, f32::INFINITY, &palette);
            let galley = ui.painter().layout_job(job);
            let expected_lines = sample.split('\n').count();
            let origin_y = 42.5_f32;
            let anchors = gutter_line_anchors(&galley, origin_y);
            assert_eq!(anchors.len(), expected_lines);
            assert_eq!(galley.rows.len(), expected_lines);
            for ((idx, &(line_num, center_y)), row) in
                anchors.iter().enumerate().zip(galley.rows.iter())
            {
                assert_eq!(line_num, idx + 1);
                let expected_y = origin_y + row.rect().center().y;
                assert!(
                    (center_y - expected_y).abs() < 1e-4,
                    "line {line_num} drifted: got {center_y}, expected {expected_y}"
                );
            }

            // Soft-wrapped layout: continuation rows must NOT advance the line number.
            let wrapped_sample = "short\na very long identifier_line_that_definitely_wraps_across_multiple_visual_rows_here\nlast";
            let wrapped_job = highlight::highlight_with_palette(wrapped_sample, 120.0, &palette);
            let wrapped_galley = ui.painter().layout_job(wrapped_job);
            assert!(
                wrapped_galley.rows.len() > 3,
                "expected soft-wrapping to produce >3 visual rows, got {}",
                wrapped_galley.rows.len()
            );
            let wrapped_anchors = gutter_line_anchors(&wrapped_galley, 0.0);
            assert_eq!(wrapped_anchors.len(), 3);
            assert_eq!(wrapped_anchors.first().map(|a| a.0), Some(1));
            assert_eq!(wrapped_anchors.get(1).map(|a| a.0), Some(2));
            assert_eq!(wrapped_anchors.get(2).map(|a| a.0), Some(3));
            let last_row_y = wrapped_galley
                .rows
                .last()
                .map(|r| r.rect().center().y)
                .expect("last row");
            let last_anchor_y = wrapped_anchors.last().map(|a| a.1).expect("last anchor");
            assert!((last_anchor_y - last_row_y).abs() < 1e-4);

            // Empty buffer still produces a single line-1 anchor.
            let empty_job = highlight::highlight_with_palette("", f32::INFINITY, &palette);
            let empty_galley = ui.painter().layout_job(empty_job);
            let empty_anchors = gutter_line_anchors(&empty_galley, 10.0);
            assert_eq!(empty_anchors.len(), 1);
            assert_eq!(empty_anchors.first().map(|a| a.0), Some(1));
        });
        out.textures_delta.clear();
    }

    #[test]
    fn modular_project_files_switch_edit_and_add_module_in_codestudio() {
        let ctx = BoardContext::raspberry_pi_pico("pico");
        let files: Vec<(&str, &str)> = vec![
            ("config.py", "# Tank config\nMIN_LEVEL = 20\n"),
            ("control/__init__.py", ""),
            (
                "control/hyst.py",
                "def should_open(lvl: int) -> bool:\n    return lvl <= MIN_LEVEL\n",
            ),
            (
                "main.py",
                "from machine import Pin\nfrom config import MIN_LEVEL\nfrom control.hyst import should_open\n\nvalve = Pin(15, Pin.OUT)\n\ndef loop() -> None:\n    valve.value(should_open(15))\n",
            ),
        ];
        let parsed =
            dendri_lang_micropython::parse_multi_file_project(&files, &ctx).expect("parse mod");
        let project = dendri_ast::Project {
            meta: dendri_ast::ProjectMeta {
                schema_version: "2.0".to_owned(),
                asl_version: "0.1.0".to_owned(),
                requires: vec!["asl-core@1".to_owned()],
                name: "ModularTank".to_owned(),
                author: String::new(),
                description: String::new(),
            },
            libraries: Vec::new(),
            packs: Vec::new(),
            comments: Vec::new(),
            boards: vec![Board {
                id: "pico".to_owned(),
                profile: "raspberry-pi-pico".to_owned(),
                authoring_language: AuthoringLanguage::Micropython,
                execution: dendri_ast::ExecutionKind::Cooperative,
                scan_period_us: None,
                layout: dendri_ast::BoardLayout::default(),
                program: parsed.value.program,
                comments: parsed.value.comments,
                assumptions: parsed.value.assumptions,
                presentation: parsed.value.presentation,
                span: dendri_span::Span::default(),
            }],
            components: Vec::new(),
            wires: Vec::new(),
        };

        let mut app = DendriEditorApp::with_preferences(Preferences::default(), None, false);
        app.session.install_project(project);
        app.sync_code();

        // Automatically switches to MicroPython tab for a MicroPython board!
        assert_eq!(app.code.tab, Tab::Micropython);
        let file_list = app.code.module_files();
        assert_eq!(file_list.len(), 3);
        assert_eq!(file_list.first().map(|(_, p)| p.as_str()), Some("main.py"));
        assert!(file_list.iter().any(|(_, p)| p == "config.py"));
        assert!(file_list.iter().any(|(_, p)| p == "control/hyst.py"));

        // Switch to `config.py`, verify scoped source, and edit MIN_LEVEL from 20 -> 35!
        app.code.select_module(Some("config".to_owned()));
        assert_eq!(app.code.source_label(), "MicroPython · config.py");
        assert!(app.code.editor_text().contains("MIN_LEVEL"));
        app.code
            .apply_editor("# Tank config\nMIN_LEVEL = 35\n")
            .expect("edit config.py module");
        app.publish_code();

        // Confirm edit persisted into `config` module without touching `main.py` or `control.hyst`
        let updated_board = app
            .session
            .project()
            .and_then(|p| p.boards.first())
            .expect("board");
        assert_eq!(updated_board.program.modules.len(), 2);
        app.code.select_module(None);
        assert!(app.code.editor_text().contains("valve = Pin(15, Pin.OUT)"));

        // Add a brand-new module directly from CodeStudio
        app.code.add_module("sensors.temp").expect("add module");
        app.publish_code();
        let after_add = app
            .session
            .project()
            .and_then(|p| p.boards.first())
            .expect("board");
        assert_eq!(after_add.program.modules.len(), 3);
        assert_eq!(app.code.source_label(), "MicroPython · sensors/temp.py");

        // Verify cross-language tabs (C++, IEC ST, Rust) ALL render valid output for `config.py`
        app.code.select_module(Some("config".to_owned()));
        app.code.select_tab(Tab::Cpp);
        assert!(
            app.code
                .editor_text()
                .contains("const int32_t MIN_LEVEL = 35;"),
            "C++ view of config.py: {}",
            app.code.editor_text()
        );
        app.code.select_tab(Tab::St);
        assert!(
            app.code.editor_text().contains("MIN_LEVEL"),
            "ST view of config.py: {}",
            app.code.editor_text()
        );
        app.code.select_tab(Tab::Rust);
        assert!(
            app.code
                .editor_text()
                .contains("pub const MIN_LEVEL: i32 = 35;"),
            "Rust view of config.py: {}",
            app.code.editor_text()
        );
        assert!(
            !app.code.editor_text().contains("pub struct Program"),
            "pure library module config.rs should not emit dummy Program struct"
        );
    }

    #[test]
    fn code_studio_foreign_preview_vs_strict_toggle_on_driver_module() {
        let ctx = BoardContext::raspberry_pi_pico("pico");
        let files = [
            (
                "driver.py",
                "from machine import I2C\n\nclass Lcd:\n    def __init__(self, bus):\n        self.bus = bus\n        self.bus.writeto(0x27, bytearray([0]))\n    def stream(self):\n        yield 0\n",
            ),
            (
                "main.py",
                "from machine import Pin\n\nled = Pin(25, Pin.OUT)\n\ndef loop() -> None:\n    led.on()\n",
            ),
        ];
        let parsed = dendri_lang_micropython::parse_multi_file_project(&files, &ctx)
            .expect("parse mixed project");
        let project = dendri_ast::Project {
            meta: dendri_ast::ProjectMeta {
                schema_version: "2.0".to_owned(),
                asl_version: "0.1.0".to_owned(),
                requires: vec!["asl-core@1".to_owned()],
                name: "MixedDriver".to_owned(),
                author: String::new(),
                description: String::new(),
            },
            libraries: Vec::new(),
            packs: Vec::new(),
            comments: Vec::new(),
            boards: vec![Board {
                id: "pico".to_owned(),
                profile: "raspberry-pi-pico".to_owned(),
                authoring_language: AuthoringLanguage::Micropython,
                execution: dendri_ast::ExecutionKind::Cooperative,
                scan_period_us: None,
                layout: dendri_ast::BoardLayout::default(),
                program: parsed.value.program,
                comments: parsed.value.comments,
                assumptions: parsed.value.assumptions,
                presentation: parsed.value.presentation,
                span: dendri_span::Span::default(),
            }],
            components: Vec::new(),
            wires: Vec::new(),
        };

        let mut app = DendriEditorApp::with_preferences(Preferences::default(), None, false);
        app.session.install_project(project);
        app.sync_code();

        // Root `main.py` has ZERO Foreign nodes -> projects cleanly to C++/ST/Rust even in strict mode!
        app.code.toggle_foreign_preview(); // strict mode (false)
        app.code.select_tab(Tab::Cpp);
        assert!(
            app.code.editor_text().contains("digitalWrite(led, HIGH);"),
            "root main.py must not be poisoned by Foreign inside sibling driver.py: {:?}",
            app.code.diagnostics
        );

        // Selecting `driver.py` in strict mode blocks with ERR_FOREIGN_EXPORT_BLOCKED
        app.code.select_module(Some("driver".to_owned()));
        assert!(app.code.editor_text().is_empty());
        assert!(
            app.code
                .diagnostics
                .iter()
                .any(|d| d.to_ascii_lowercase().contains("foreign")),
            "expected foreign export diagnostic, got: {:?}",
            app.code.diagnostics
        );

        // Toggling Foreign preview back on shows demarcated NOT TRANSLATED output!
        app.code.toggle_foreign_preview(); // preview mode (true)
        app.code.prepare_visible();
        assert!(
            app.code.editor_text().contains("NOT TRANSLATED"),
            "expected demarcated NOT TRANSLATED preview: {}",
            app.code.editor_text()
        );
    }
}
