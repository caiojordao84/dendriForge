//! Files window over `dendri-files`.
//!
//! Roots come from the workspace preference, otherwise `~/dendriForge` (`F1`).
//! Move and duplicate carry referenced libraries and packs as one bundle (`F2`).
//! New from template uses the hash-locked file under `assets/templates/` (`F3`).
//! Delete uses `.dendri-trash/` inside the workspace root (`F5`).

use super::DendriEditorApp;
use crate::theme::{self, RADIUS_SM};
use dendri_ast::{
    AuthoringLanguage, Board, BoardLayout, ExecutionKind, PouKind, Project, ProjectMeta, TypeDecl,
};
use dendri_files::{Badge, FilesState, Fingerprint, ProjectFile, Trashed};
use dendri_frontend_core::{BoardContext, BoardProgramBundle, LanguageFrontend};
use dendri_lang_cpp::CppFrontend;
use dendri_lang_micropython::MicropythonFrontend;
use dendri_lang_rust::RustFrontend;
use dendri_lang_st::StFrontend;
use dendri_span::Span;
use dendri_theme::{Color, ThemePalette};
use egui::{CornerRadius, Rect, Sense, Stroke, Vec2};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::thread::JoinHandle;

enum ExportLang {
    Cpp,
    St,
    Micropython,
    Rust,
}

enum DiskWatch {
    Conflict,
    Replace,
    Same,
}

pub(super) struct Files {
    root: Option<PathBuf>,
    template: Option<PathBuf>,
    import_path: Option<PathBuf>,
    import_folder_path: Option<PathBuf>,
    projects: Vec<ProjectFile>,
    trashed: Vec<Trashed>,
    selected: Option<String>,
    selected_trash: Option<String>,
    name: String,
    notice: Option<String>,
    compare: Option<String>,
    conflict: bool,
    seen: Option<(PathBuf, Fingerprint)>,
    state: FilesState,
    state_path: Option<PathBuf>,
    badges: BTreeMap<String, Badge>,
    badge_job: Option<JoinHandle<BTreeMap<String, Badge>>>,
    index_key: u64,
    badge_key: u64,
    toast: Option<String>,
    browse_choices: Vec<PathBuf>,
    roots_applied: Option<String>,
}

impl Files {
    pub(super) fn new() -> Self {
        Self {
            root: None,
            template: None,
            import_path: None,
            import_folder_path: None,
            projects: Vec::new(),
            trashed: Vec::new(),
            selected: None,
            selected_trash: None,
            name: String::new(),
            notice: None,
            compare: None,
            conflict: false,
            seen: None,
            state: FilesState::default(),
            state_path: None,
            badges: BTreeMap::new(),
            badge_job: None,
            index_key: 0,
            badge_key: 0,
            toast: None,
            browse_choices: Vec::new(),
            roots_applied: None,
        }
    }

    pub(super) fn set_root(&mut self, root: PathBuf) {
        self.root = Some(root);
        self.refresh();
    }

    pub(super) fn set_template(&mut self, template: PathBuf) {
        self.template = Some(template);
    }

    pub(super) fn set_state_path(&mut self, path: PathBuf) {
        self.state_path = Some(path.clone());
        if path.is_file() {
            match dendri_files::load_state(&path) {
                Ok(state) => self.state = state,
                Err(err) => self.notice = Some(err.to_string()),
            }
        }
    }

    pub(super) fn set_notice(&mut self, notice: &str) {
        self.notice = Some(notice.to_owned());
    }

    pub(super) fn set_compare(&mut self, text: String) {
        self.compare = Some(text);
    }

    pub(super) fn template_ready(&self) -> bool {
        self.template.is_some()
    }

    pub(super) fn import_path(&self) -> Option<PathBuf> {
        self.import_path.clone()
    }

    pub(super) fn import_folder_path(&self) -> Option<PathBuf> {
        self.import_folder_path.clone()
    }

    pub(super) fn showing_conflict(&self) -> bool {
        self.conflict
    }

    pub(super) fn compare_text(&self) -> Option<&str> {
        self.compare.as_deref()
    }

    pub(super) fn is_pinned(&self, relative: &str) -> bool {
        dendri_files::is_pinned(&self.state, relative)
    }

    pub(super) fn status_parts(&self) -> (u32, Option<String>) {
        let count = u32::try_from(self.projects.len()).unwrap_or(u32::MAX);
        (count, self.selected.clone())
    }

    pub(super) fn select(&mut self, relative: &str) {
        if self.projects.iter().any(|file| file.relative == relative) {
            self.selected = Some(relative.to_owned());
            self.selected_trash = None;
        }
    }

    pub(super) fn select_trash(&mut self, id: &str) {
        if self.trashed.iter().any(|row| row.id == id) {
            self.selected_trash = Some(id.to_owned());
        }
    }

    pub(super) fn selected_path(&self) -> Option<PathBuf> {
        let selected = self.selected.as_deref()?;
        self.projects
            .iter()
            .find(|file| file.relative == selected)
            .map(|file| file.path.clone())
    }

    pub(super) fn refresh(&mut self) {
        let Some(root) = self.root.clone() else {
            self.notice = Some("no project root is set".to_owned());
            return;
        };
        match dendri_files::list_projects(&root) {
            Ok(projects) => {
                self.projects = projects;
                self.index_key = self.index_key.saturating_add(1);
                if self.selected.as_ref().is_some_and(|selected| {
                    self.projects.iter().all(|file| &file.relative != selected)
                }) {
                    self.selected = None;
                }
            }
            Err(err) => self.notice = Some(err.to_string()),
        }
        let trash = root.join(".dendri-trash");
        if trash.is_dir() {
            match dendri_files::list_trash(&trash) {
                Ok(rows) => self.trashed = rows,
                Err(err) => self.notice = Some(err.to_string()),
            }
        } else {
            self.trashed.clear();
        }
    }

    pub(super) fn poll_badges(&mut self) {
        if let Some(job) = self.badge_job.take() {
            if job.is_finished() {
                match job.join() {
                    Ok(badges) => self.badges = badges,
                    Err(_) => self.notice = Some("badge thread stopped".to_owned()),
                }
            } else {
                self.badge_job = Some(job);
            }
        }
        if self.badge_job.is_none() && self.badge_key != self.index_key {
            let paths: Vec<(String, PathBuf)> = self
                .projects
                .iter()
                .map(|file| (file.relative.clone(), file.path.clone()))
                .collect();
            self.badge_key = self.index_key;
            self.badge_job = Some(std::thread::spawn(move || {
                let mut badges = BTreeMap::new();
                for (relative, path) in paths {
                    badges.insert(relative, dendri_files::badge(&path));
                }
                badges
            }));
        }
    }

    pub(super) fn consider_disk(&mut self, path: Option<&Path>, dirty: bool) {
        let Some(path) = path else {
            return;
        };
        let Ok(now) = dendri_files::fingerprint(path) else {
            return;
        };
        let watch = match &self.seen {
            Some((seen_path, seen)) if seen_path == path && *seen != now => DiskWatch::Conflict,
            Some((seen_path, _)) if seen_path != path => DiskWatch::Replace,
            Some(_) => DiskWatch::Same,
            None => DiskWatch::Replace,
        };
        match watch {
            DiskWatch::Conflict => {
                if !self.conflict {
                    self.conflict = true;
                    let message = if dirty {
                        "the file changed on disk; the unsaved project was kept"
                    } else {
                        "the file changed on disk"
                    };
                    self.notice = Some(message.to_owned());
                    self.toast = Some(message.to_owned());
                }
            }
            DiskWatch::Replace => {
                self.seen = Some((path.to_path_buf(), now));
                self.conflict = false;
            }
            DiskWatch::Same => {}
        }
    }

    pub(super) fn acknowledge(&mut self, path: Option<&Path>) {
        let Some(path) = path else {
            self.seen = None;
            self.conflict = false;
            self.compare = None;
            return;
        };
        if let Ok(print) = dendri_files::fingerprint(path) {
            self.seen = Some((path.to_path_buf(), print));
            self.conflict = false;
        }
    }

    pub(super) fn mark_conflict(&mut self, message: &str) {
        self.conflict = true;
        self.notice = Some(message.to_owned());
        self.toast = Some(message.to_owned());
    }

    pub(super) fn keep_mine(&mut self) {
        if let Some((path, _)) = self.seen.clone()
            && let Ok(print) = dendri_files::fingerprint(&path)
        {
            self.seen = Some((path, print));
        }
        self.conflict = false;
        self.notice = Some("kept the open project".to_owned());
    }

    pub(super) fn note_opened(&mut self, relative: &str) {
        dendri_files::note_recent(&mut self.state, relative);
        if let Err(err) = self.save_state() {
            self.notice = Some(err);
        }
    }

    pub(super) fn duplicate_selected(&mut self) -> Result<(), String> {
        let from = self
            .selected_path()
            .ok_or_else(|| "select a project first".to_owned())?;
        let root = self
            .root
            .clone()
            .ok_or_else(|| "no project root is set".to_owned())?;
        let dest = self.named_dest()?;
        if let Err(err) = dendri_files::duplicate(&root, &from, &dest) {
            return Err(self.fail(err));
        }
        self.notice = Some(format!("duplicated to {}", dest.display()));
        self.refresh();
        Ok(())
    }

    pub(super) fn rename_selected(&mut self) -> Result<(), String> {
        let from = self
            .selected_path()
            .ok_or_else(|| "select a project first".to_owned())?;
        let root = self
            .root
            .clone()
            .ok_or_else(|| "no project root is set".to_owned())?;
        let name = self.name.trim();
        if name.is_empty() || name.contains('/') || name.contains('\\') {
            let message = "rename needs a file name in the same directory".to_owned();
            self.notice = Some(message.clone());
            return Err(message);
        }
        let parent = from
            .parent()
            .ok_or_else(|| "the selected project has no directory".to_owned())?;
        let dest = parent.join(name);
        if let Err(err) = dendri_files::relocate(&root, &from, &dest) {
            return Err(self.fail(err));
        }
        self.notice = Some(format!("renamed to {}", dest.display()));
        self.selected = None;
        self.refresh();
        Ok(())
    }

    pub(super) fn move_selected(&mut self) -> Result<(), String> {
        let from = self
            .selected_path()
            .ok_or_else(|| "select a project first".to_owned())?;
        let root = self
            .root
            .clone()
            .ok_or_else(|| "no project root is set".to_owned())?;
        if self.name.trim().is_empty() {
            let message = "move needs a path inside the root".to_owned();
            self.notice = Some(message.clone());
            return Err(message);
        }
        let dest = dendri_files::confine(&root, Path::new(self.name.trim())).map_err(|err| {
            self.notice = Some(err.to_string());
            err.to_string()
        })?;
        if let Err(err) = dendri_files::relocate(&root, &from, &dest) {
            return Err(self.fail(err));
        }
        self.notice = Some(format!("moved to {}", dest.display()));
        self.selected = None;
        self.refresh();
        Ok(())
    }

    pub(super) fn delete_selected(&mut self) -> Result<(), String> {
        let from = self
            .selected_path()
            .ok_or_else(|| "select a project first".to_owned())?;
        let root = self
            .root
            .clone()
            .ok_or_else(|| "no project root is set".to_owned())?;
        let trashed = match dendri_files::delete_project(&root, &from) {
            Ok(trashed) => trashed,
            Err(err) => return Err(self.fail(err)),
        };
        self.notice = Some(format!(
            "moved {} to trash {}",
            trashed.original, trashed.id
        ));
        self.selected = None;
        self.refresh();
        Ok(())
    }

    pub(super) fn restore_selected(&mut self) -> Result<(), String> {
        let id = self
            .selected_trash
            .clone()
            .ok_or_else(|| "select a trashed project first".to_owned())?;
        let root = self
            .root
            .clone()
            .ok_or_else(|| "no project root is set".to_owned())?;
        let trash = match dendri_files::trash_directory(&root) {
            Ok(dir) => dir,
            Err(err) => return Err(self.fail(err)),
        };
        let path = match dendri_files::restore(&root, &trash, &id) {
            Ok(path) => path,
            Err(err) => return Err(self.fail(err)),
        };
        self.notice = Some(format!("restored {}", path.display()));
        self.refresh();
        Ok(())
    }

    pub(super) fn pin_selected(&mut self) -> Result<(), String> {
        let relative = self
            .selected
            .clone()
            .ok_or_else(|| "select a project first".to_owned())?;
        let pinned = dendri_files::toggle_pin(&mut self.state, &relative);
        if let Err(err) = self.save_state() {
            self.notice = Some(err.clone());
            return Err(err);
        }
        self.notice = Some(if pinned {
            format!("pinned {relative}")
        } else {
            format!("unpinned {relative}")
        });
        Ok(())
    }

    pub(super) fn new_from_held_template(&mut self, picked: bool) -> Result<(), String> {
        let Some(template) = self.template.clone() else {
            let message = "no template file is selected".to_owned();
            self.notice = Some(message.clone());
            return Err(message);
        };
        let root = self
            .root
            .clone()
            .ok_or_else(|| "no project root is set".to_owned())?;
        let dest = self.named_dest()?;
        if let Err(err) = dendri_files::new_from_template(&root, &template, &dest, picked) {
            return Err(self.fail(err));
        }
        self.notice = Some(format!("created {}", dest.display()));
        self.refresh();
        Ok(())
    }

    pub(super) fn new_from_locked(&mut self, asset_root: &Path) -> Result<(), String> {
        let root = self
            .root
            .clone()
            .ok_or_else(|| "no project root is set".to_owned())?;
        let name = if self.name.trim().is_empty() {
            "from-template.toml".to_owned()
        } else {
            self.name.trim().to_owned()
        };
        let dest = Path::new(&name);
        if let Err(err) =
            dendri_files::new_from_locked_template(&root, asset_root, "uno-button-led.toml", dest)
        {
            return Err(self.fail(err));
        }
        self.notice = Some(format!("created {name} from the locked template"));
        self.refresh();
        Ok(())
    }

    pub(super) fn root(&self) -> Option<&Path> {
        self.root.as_deref()
    }

    pub(super) fn take_toast(&mut self) -> Option<String> {
        self.toast.take()
    }

    pub(super) fn recent_labels(&self) -> Vec<String> {
        self.state.recents.clone()
    }

    pub(super) fn resolve_recent(&self, recent: &str) -> PathBuf {
        let candidate = PathBuf::from(recent);
        if candidate.is_absolute() {
            candidate
        } else if let Some(root) = &self.root {
            root.join(candidate)
        } else {
            candidate
        }
    }

    pub(super) fn move_selection(&mut self, delta: i32) {
        let len = self.projects.len();
        if len == 0 {
            return;
        }
        let current = self
            .selected
            .as_ref()
            .and_then(|selected| {
                self.projects
                    .iter()
                    .position(|file| &file.relative == selected)
            })
            .unwrap_or(0);
        let next = if delta < 0 {
            current.saturating_sub(1)
        } else {
            current.saturating_add(1).min(len.saturating_sub(1))
        };
        if let Some(file) = self.projects.get(next) {
            self.selected = Some(file.relative.clone());
        }
    }

    fn named_dest(&self) -> Result<PathBuf, String> {
        let root = self
            .root
            .as_ref()
            .ok_or_else(|| "no project root is set".to_owned())?;
        let name = if self.name.trim().is_empty() {
            "copy.toml"
        } else {
            self.name.trim()
        };
        dendri_files::confine(root, Path::new(name)).map_err(|err| err.to_string())
    }

    fn fail(&mut self, err: impl std::fmt::Display) -> String {
        let message = err.to_string();
        self.notice = Some(message.clone());
        message
    }

    fn save_state(&mut self) -> Result<(), String> {
        let Some(path) = self.state_path.clone() else {
            return Ok(());
        };
        dendri_files::save_state(&path, &self.state).map_err(|err| err.to_string())
    }
}

impl DendriEditorApp {
    pub(super) fn sync_files(&mut self) {
        self.files.poll_badges();
        let dirty = self.session.is_dirty();
        let path = self.session.path().map(Path::to_path_buf);
        self.files.consider_disk(path.as_deref(), dirty);
        self.publish_files();
    }

    /// Browse configured workspace roots, or `~/dendriForge` when none are set (`F1`).
    /// A path outside those roots is opened only through the native dialog.
    pub(super) fn prepare_files_root(&mut self) {
        let key = self.prefs.workspace_roots.join("\n");
        if self.files.roots_applied.as_deref() == Some(key.as_str()) {
            return;
        }
        let mut choices = Vec::new();
        for raw in self.prefs.workspace_roots.clone() {
            match dendri_files::ensure_directory(Path::new(&raw)) {
                Ok(root) => {
                    if !choices.iter().any(|have: &PathBuf| have == &root) {
                        choices.push(root);
                    }
                }
                Err(err) => self.files.notice = Some(err.to_string()),
            }
        }
        self.files.browse_choices = choices.clone();
        self.files.roots_applied = Some(key);
        if choices.is_empty() {
            if self.files.root.is_none()
                && let Ok(fallback) = dendri_files::default_workspace_root()
                && let Ok(root) = dendri_files::ensure_directory(&fallback)
            {
                self.files.set_root(root);
            }
            return;
        }
        let inside = self
            .files
            .root
            .as_ref()
            .is_some_and(|root| choices.iter().any(|item| item == root));
        if !inside && let Some(first) = choices.first() {
            self.files.set_root(first.clone());
        }
    }

    pub(super) fn paint_files(&mut self, ui: &mut egui::Ui) {
        self.prepare_files_root();
        let colors = theme::palette_of(ui.ctx());
        let outline = theme::outline_color(&colors);
        let full = ui.max_rect();
        ui.spacing_mut().item_spacing = Vec2::ZERO;

        // 1. Top action toolbar (preserving exact Tab order: Open outside -> Refresh -> Open project).
        let bar_inner_w = (full.width() - 20.0).max(80.0);
        let bar_res = theme::toolbar_frame(&colors).show(ui, |ui| {
            ui.set_min_width(bar_inner_w);
            ui.set_max_width(bar_inner_w);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = Vec2::splat(6.0);
                if theme::toolbar_button(ui, "Open outside workspace", false, &colors).clicked() {
                    self.pending = Some(super::FileRequest::Open);
                }
                if theme::toolbar_button(ui, "Refresh projects", false, &colors).clicked() {
                    self.files.refresh();
                }
                if theme::toolbar_button(ui, "Open project", false, &colors).clicked() {
                    self.open_selected_project();
                }
                if theme::toolbar_button(ui, "New", false, &colors)
                    .on_hover_text("New blank project (Ctrl+N)")
                    .clicked()
                {
                    self.perform(crate::keymap::Action::New);
                }
                if theme::primary_button(ui, "New from template", &colors).clicked() {
                    if self.files.template_ready() {
                        let _ = self.files.new_from_held_template(true);
                    } else if let Some(root) = asset_root() {
                        let _ = self.files.new_from_locked(&root);
                    } else {
                        self.pending = Some(super::FileRequest::PickTemplate);
                    }
                }
                if theme::toolbar_button(ui, "Import source", false, &colors).clicked() {
                    if let Some(path) = self.files.import_path() {
                        let _ = self.import_source(&path, false);
                    } else {
                        self.pending = Some(super::FileRequest::Import);
                    }
                }
                if theme::toolbar_button(ui, "Import folder", false, &colors).clicked() {
                    if let Some(dir) = self.files.import_folder_path() {
                        self.request_project_switch(super::ProjectSwitch::ImportFolder(dir));
                    } else {
                        self.pending = Some(super::FileRequest::ImportFolder);
                    }
                }
                if theme::toolbar_button(ui, "Export C++", false, &colors).clicked() {
                    let _ = self.export_language(ExportLang::Cpp);
                }
                if theme::toolbar_button(ui, "Export ST", false, &colors).clicked() {
                    let _ = self.export_language(ExportLang::St);
                }
                if theme::toolbar_button(ui, "Export MicroPython", false, &colors).clicked() {
                    let _ = self.export_language(ExportLang::Micropython);
                }
                if theme::toolbar_button(ui, "Export Rust", false, &colors).clicked() {
                    let _ = self.export_language(ExportLang::Rust);
                }
                let mut name = std::mem::take(&mut self.files.name);
                let name_label = ui.add(
                    egui::Label::new(
                        egui::RichText::new("Project name")
                            .size(11.5)
                            .color(theme::to_color32(colors.text_muted)),
                    )
                    .wrap_mode(egui::TextWrapMode::Extend),
                );
                let output = egui::TextEdit::singleline(&mut name)
                    .id(ui.make_persistent_id("files_name"))
                    .font(egui::TextStyle::Monospace)
                    .desired_width(140.0)
                    .hint_text("project.toml")
                    .show(ui);
                let _ = egui::Response::clone(&output.response).labelled_by(name_label.id);
                self.files.name = name;
            });
        });
        ui.painter().hline(
            full.x_range(),
            bar_res.response.rect.bottom() - 0.5,
            Stroke::new(1.0, theme::to_color32(outline)),
        );

        // 2. External-change conflict banner (rendered ONLY when a disk conflict is active).
        let mut body_top = bar_res.response.rect.bottom();
        if self.files.showing_conflict() {
            let banner_w = (full.width() - 24.0).max(80.0);
            let conflict_res = egui::Frame::NONE
                .fill(theme::to_color32(colors.bg_low))
                .inner_margin(egui::Margin::symmetric(12, 6))
                .show(ui, |ui| {
                    ui.set_min_width(banner_w);
                    ui.set_max_width(banner_w);
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = Vec2::splat(6.0);
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new("[!] External change detected")
                                    .size(12.0)
                                    .strong()
                                    .color(theme::to_color32(colors.status_paused)),
                            )
                            .wrap_mode(egui::TextWrapMode::Extend),
                        );
                        if theme::tinted_button(ui, "Reload disk", colors.accent_sky).clicked() {
                            self.request_project_switch(super::ProjectSwitch::Reload);
                        }
                        if theme::toolbar_button(ui, "Keep mine", false, &colors).clicked() {
                            match self.session.accept_disk_revision() {
                                Ok(()) => self.files.keep_mine(),
                                Err(error) => self.files.set_notice(&error.to_string()),
                            }
                        }
                        if theme::toolbar_button(ui, "Compare", false, &colors).clicked() {
                            let _ = self.compare_disk();
                        }
                    });
                });
            let rect = conflict_res.response.rect;
            ui.painter().rect_filled(
                Rect::from_min_size(rect.left_top(), Vec2::new(3.0, rect.height())),
                CornerRadius::ZERO,
                theme::to_color32(colors.status_paused),
            );
            ui.painter().hline(
                full.x_range(),
                rect.bottom() - 0.5,
                Stroke::new(1.0, theme::to_color32(outline)),
            );
            body_top = rect.bottom();
        }

        // 3. 3-Column body matching FilesWindow.tsx (Left tree | Center bundles | Right inspector).
        // Right inspector is allocated BEFORE the center list so Tab reaches Duplicate & Rename
        // immediately after the toolbar regardless of how many projects exist on disk.
        let body_rect = Rect::from_min_max(
            egui::pos2(full.left(), body_top),
            egui::pos2(full.right(), full.bottom().max(body_top + 80.0)),
        );
        let body_h = body_rect.height();
        let _ = ui.allocate_rect(body_rect, Sense::hover());

        let show_left = body_rect.width() >= 680.0;
        let left_w = if show_left { 188.0 } else { 0.0 };
        let right_w = if body_rect.width() >= 480.0 {
            244.0
        } else {
            (body_rect.width() * 0.44).clamp(150.0, 220.0)
        };
        let center_w = (body_rect.width() - left_w - right_w).max(120.0);

        let left_rect = Rect::from_min_size(body_rect.min, Vec2::new(left_w, body_h));
        let center_rect = Rect::from_min_size(
            egui::pos2(body_rect.left() + left_w, body_rect.top()),
            Vec2::new(center_w, body_h),
        );
        let right_rect = Rect::from_min_max(
            egui::pos2(center_rect.right(), body_rect.top()),
            body_rect.max,
        );

        let projects = self.files.projects.clone();
        let selected = self.files.selected.clone();
        let badges = self.files.badges.clone();
        let trashed = self.files.trashed.clone();
        let trash_selected = self.files.selected_trash.clone();
        let recents = self.files.recent_labels();
        let notice = self.files.notice.clone();
        let compare = self.files.compare_text().map(str::to_owned);

        // Render Right Inspector first (Bundle Actions: Duplicate, Rename, Move, Pin, Delete, Restore).
        theme::clipped_pane(
            ui,
            right_rect,
            colors.bg_main,
            egui::Margin::same(10),
            |ui| {
                let inner_w = (right_rect.width() - 20.0).max(80.0);
                ui.spacing_mut().item_spacing.y = 10.0;
                // Selected bundle inspector card.
                egui::Frame::NONE
                    .fill(theme::to_color32(colors.bg_surface))
                    .stroke(Stroke::new(1.0, theme::to_color32(colors.accent_sky)))
                    .corner_radius(CornerRadius::same(RADIUS_SM))
                    .inner_margin(egui::Margin::same(10))
                    .show(ui, |ui| {
                        let card_w = (inner_w - 22.0).max(60.0);
                        ui.set_min_width(card_w);
                        ui.set_max_width(card_w);
                        theme::section_label(ui, "SELECTED BUNDLE", &colors);
                        let selection = selected.clone().unwrap_or_else(|| "none".to_owned());
                        ui.label(
                            egui::RichText::new(format!("Selected {selection}"))
                                .size(12.5)
                                .strong()
                                .family(egui::FontFamily::Monospace)
                                .color(theme::to_color32(colors.text_heading)),
                        );
                        if let Some(sel) = &selected
                            && let Some(badge) = badges.get(sel)
                        {
                            let summary = badge.summary();
                            let col = badge_color(&summary, &colors);
                            ui.label(
                                egui::RichText::new(summary)
                                    .size(11.0)
                                    .family(egui::FontFamily::Monospace)
                                    .color(theme::to_color32(col)),
                            );
                        }
                    });

                // Bundle Actions card.
                egui::Frame::NONE
                    .fill(theme::to_color32(colors.bg_surface))
                    .stroke(Stroke::new(1.0, theme::to_color32(outline)))
                    .corner_radius(CornerRadius::same(RADIUS_SM))
                    .inner_margin(egui::Margin::same(10))
                    .show(ui, |ui| {
                        let card_w = (inner_w - 22.0).max(60.0);
                        ui.set_min_width(card_w);
                        ui.set_max_width(card_w);
                        theme::section_label(ui, "BUNDLE ACTIONS", &colors);
                        ui.add_space(4.0);
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing = Vec2::splat(6.0);
                            if theme::toolbar_button(ui, "Duplicate", false, &colors).clicked() {
                                let _ = self.files.duplicate_selected();
                            }
                            if theme::toolbar_button(ui, "Rename", false, &colors).clicked() {
                                let _ = self.files.rename_selected();
                            }
                            if theme::toolbar_button(ui, "Move", false, &colors).clicked() {
                                let _ = self.files.move_selected();
                            }
                            if theme::toolbar_button(ui, "Pin", false, &colors).clicked() {
                                let _ = self.files.pin_selected();
                            }
                            if theme::tinted_button(ui, "Delete", colors.status_fault).clicked() {
                                let _ = self.files.delete_selected();
                            }
                            if theme::tinted_button(ui, "Restore", colors.status_running).clicked()
                            {
                                let _ = self.files.restore_selected();
                            }
                        });
                    });
            },
        );
        ui.painter().vline(
            right_rect.left() + 0.5,
            right_rect.y_range(),
            Stroke::new(1.0, theme::to_color32(outline)),
        );

        // Render Left Sidebar Tree (Workspace root, Pinned, Recents, Trash counts).
        if show_left {
            theme::clipped_pane(
                ui,
                left_rect,
                colors.bg_main,
                egui::Margin::same(10),
                |ui| {
                    egui::ScrollArea::vertical()
                        .id_salt("files_tree_scroll")
                        .max_height(ui.available_height().max(40.0))
                        .show(ui, |ui| {
                            ui.spacing_mut().item_spacing.y = 6.0;
                            theme::section_label(ui, "WORKSPACE ROOT", &colors);
                            if self.files.browse_choices.len() > 1 {
                                let choices = self.files.browse_choices.clone();
                                let current = self.files.root.clone();
                                for choice in choices {
                                    let label = format!("Browse {}", choice.display());
                                    let on = current.as_ref() == Some(&choice);
                                    if theme::selectable_row(
                                        ui,
                                        &label,
                                        on,
                                        true,
                                        colors.bg_main,
                                        &colors,
                                    )
                                    .clicked()
                                    {
                                        self.files.set_root(choice);
                                    }
                                }
                            } else if let Some(root) = self.files.root.clone() {
                                ui.label(
                                    egui::RichText::new(format!(
                                        "Workspace root {}",
                                        root.display()
                                    ))
                                    .size(11.0)
                                    .family(egui::FontFamily::Monospace)
                                    .color(theme::to_color32(colors.text_main)),
                                );
                            }

                            ui.add_space(6.0);
                            theme::section_label(ui, "PINNED", &colors);
                            let pinned_list: Vec<&str> = projects
                                .iter()
                                .filter(|f| self.files.is_pinned(&f.relative))
                                .map(|f| f.relative.as_str())
                                .collect();
                            if pinned_list.is_empty() {
                                ui.label(
                                    egui::RichText::new("No pinned bundles")
                                        .size(11.0)
                                        .color(theme::to_color32(colors.text_muted)),
                                );
                            } else {
                                for rel in pinned_list {
                                    ui.horizontal(|ui| {
                                        let (dot, _) = ui
                                            .allocate_exact_size(Vec2::splat(8.0), Sense::hover());
                                        ui.painter().circle_filled(
                                            dot.center(),
                                            2.5,
                                            theme::to_color32(colors.accent_sky),
                                        );
                                        ui.label(
                                            egui::RichText::new(rel)
                                                .size(11.5)
                                                .family(egui::FontFamily::Monospace)
                                                .color(theme::to_color32(colors.accent_sky)),
                                        );
                                    });
                                }
                            }

                            ui.add_space(6.0);
                            theme::section_label(ui, "RECENTS", &colors);
                            if recents.is_empty() {
                                ui.label(
                                    egui::RichText::new("No recent projects")
                                        .size(11.0)
                                        .color(theme::to_color32(colors.text_muted)),
                                );
                            } else {
                                for item in recents.iter().take(6) {
                                    ui.label(
                                        egui::RichText::new(item)
                                            .size(11.0)
                                            .family(egui::FontFamily::Monospace)
                                            .color(theme::to_color32(colors.text_muted)),
                                    );
                                }
                            }

                            ui.add_space(6.0);
                            theme::section_label(ui, "TRASH", &colors);
                            ui.label(
                                egui::RichText::new(format!(".dendri-trash/ · {}", trashed.len()))
                                    .size(11.0)
                                    .family(egui::FontFamily::Monospace)
                                    .color(theme::to_color32(colors.text_muted)),
                            );
                        });
                },
            );
            ui.painter().vline(
                left_rect.right() - 0.5,
                left_rect.y_range(),
                Stroke::new(1.0, theme::to_color32(outline)),
            );
        }

        // Render Center Project Bundles list.
        theme::clipped_pane(
            ui,
            center_rect,
            colors.bg_surface,
            egui::Margin::same(12),
            |ui| {
                let inner_w = (center_rect.width() - 24.0).max(80.0);
                egui::ScrollArea::vertical()
                    .id_salt("files_bundles_scroll")
                    .max_height(ui.available_height().max(40.0))
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 8.0;
                        if !show_left && let Some(root) = self.files.root.clone() {
                            ui.label(
                                egui::RichText::new(format!("Workspace root {}", root.display()))
                                    .size(11.0)
                                    .family(egui::FontFamily::Monospace)
                                    .color(theme::to_color32(colors.text_muted)),
                            );
                        }
                        if let Some(msg) = &notice {
                            egui::Frame::NONE
                                .fill(theme::to_color32(colors.bg_low))
                                .stroke(Stroke::new(1.0, theme::to_color32(colors.accent_sky)))
                                .corner_radius(CornerRadius::same(RADIUS_SM))
                                .inner_margin(egui::Margin::symmetric(8, 5))
                                .show(ui, |ui| {
                                    ui.label(
                                        egui::RichText::new(msg)
                                            .size(11.5)
                                            .family(egui::FontFamily::Monospace)
                                            .color(theme::to_color32(colors.accent_sky)),
                                    );
                                });
                        }
                        if let Some(diff) = &compare {
                            egui::Frame::NONE
                                .fill(theme::to_color32(colors.bg_low))
                                .stroke(Stroke::new(1.0, theme::to_color32(colors.status_paused)))
                                .corner_radius(CornerRadius::same(RADIUS_SM))
                                .inner_margin(egui::Margin::symmetric(8, 5))
                                .show(ui, |ui| {
                                    ui.label(
                                        egui::RichText::new(diff)
                                            .size(11.5)
                                            .family(egui::FontFamily::Monospace)
                                            .color(theme::to_color32(colors.text_main)),
                                    );
                                });
                        }

                        ui.horizontal(|ui| {
                            ui.label(
                                egui::RichText::new("Project Bundles")
                                    .size(13.0)
                                    .strong()
                                    .color(theme::to_color32(colors.text_heading)),
                            );
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    ui.label(
                                        egui::RichText::new(format!("{} bundles", projects.len()))
                                            .size(11.0)
                                            .family(egui::FontFamily::Monospace)
                                            .color(theme::to_color32(colors.text_muted)),
                                    );
                                },
                            );
                        });

                        if projects.is_empty() {
                            theme::card_frame(&colors).show(ui, |ui| {
                                ui.label(
                                    egui::RichText::new("No project files")
                                        .size(12.0)
                                        .color(theme::to_color32(colors.text_muted)),
                                );
                            });
                        }

                        for file in &projects {
                            let pinned = self.files.is_pinned(&file.relative);
                            let label = if pinned {
                                format!("Pinned {}", file.relative)
                            } else {
                                format!("Project {}", file.relative)
                            };
                            let on = selected.as_deref() == Some(file.relative.as_str());
                            let summary = badges
                                .get(&file.relative)
                                .map(|badge| badge.summary())
                                .unwrap_or_else(|| "pending".to_owned());
                            let b_col = badge_color(&summary, &colors);
                            let fill = if on { colors.bg_hover } else { colors.bg_low };
                            let stroke = if on { colors.accent_sky } else { outline };
                            egui::Frame::NONE
                                .fill(theme::to_color32(fill))
                                .stroke(Stroke::new(1.0, theme::to_color32(stroke)))
                                .corner_radius(CornerRadius::same(RADIUS_SM))
                                .inner_margin(egui::Margin::symmetric(10, 6))
                                .show(ui, |ui| {
                                    ui.set_width((inner_w - 22.0).max(60.0));
                                    ui.spacing_mut().item_spacing.y = 4.0;
                                    if theme::selectable_row(ui, &label, on, true, fill, &colors)
                                        .clicked()
                                    {
                                        self.files.select(&file.relative);
                                    }
                                    ui.label(
                                        egui::RichText::new(format!(
                                            "Badge {} {summary}",
                                            file.relative
                                        ))
                                        .size(11.0)
                                        .family(egui::FontFamily::Monospace)
                                        .color(theme::to_color32(b_col)),
                                    );
                                    if on
                                        && let Some(root) = self.files.root.clone()
                                        && let Ok(members) =
                                            dendri_files::bundle_members(&root, &file.path)
                                    {
                                        for member in members {
                                            let kind = match member.kind {
                                                dendri_files::BundleKind::Library => "library",
                                                dendri_files::BundleKind::Pack => "pack",
                                            };
                                            ui.label(
                                                egui::RichText::new(format!(
                                                    "Bundle {kind} {} {}",
                                                    member.name, member.relative
                                                ))
                                                .size(11.0)
                                                .family(egui::FontFamily::Monospace)
                                                .color(theme::to_color32(colors.accent_cyan)),
                                            );
                                        }
                                    }
                                });
                        }

                        if !trashed.is_empty() {
                            ui.add_space(6.0);
                            theme::section_label(ui, "TRASH (.DENDRI-TRASH/)", &colors);
                            for row in &trashed {
                                let label = format!("Trashed {}", row.id);
                                let on = trash_selected.as_deref() == Some(row.id.as_str());
                                if theme::selectable_row(
                                    ui,
                                    &label,
                                    on,
                                    true,
                                    colors.bg_surface,
                                    &colors,
                                )
                                .clicked()
                                {
                                    self.files.select_trash(&row.id);
                                }
                            }
                        }
                    });
            },
        );

        let (up, down) = ui.input(|input| {
            let plain = !input.modifiers.alt && !input.modifiers.command && !input.modifiers.ctrl;
            (
                plain && input.key_pressed(egui::Key::ArrowUp),
                plain && input.key_pressed(egui::Key::ArrowDown),
            )
        });
        if !ui.ctx().egui_wants_keyboard_input() {
            if up {
                self.files.move_selection(-1);
            }
            if down {
                self.files.move_selection(1);
            }
        }
        self.publish_files();
    }

    pub(super) fn publish_files(&mut self) {
        let (projects, selection) = self.files.status_parts();
        self.session
            .set_files_status(projects, selection.as_deref());
    }

    fn open_selected_project(&mut self) {
        let Some(root) = self.files.root.clone() else {
            self.files.set_notice("no project root is set");
            return;
        };
        let Some(path) = self.files.selected_path() else {
            self.files.set_notice("select a project first");
            return;
        };
        match dendri_files::open_project(&root, &path) {
            Ok(opened) => {
                let text = if opened.diagnostics.is_empty() {
                    format!("opened {}", path.display())
                } else {
                    opened.diagnostics.join("\n")
                };
                self.request_project_switch(super::ProjectSwitch::Open(path));
                self.files.set_notice(&text);
            }
            Err(err) => self.files.set_notice(&err.to_string()),
        }
    }

    pub(super) fn reload_disk(&mut self) -> Result<(), String> {
        let path = self
            .session
            .path()
            .ok_or_else(|| "no open project".to_owned())?
            .to_path_buf();
        self.session
            .open_path(&path)
            .map_err(|err| err.to_string())?;
        self.files.acknowledge(Some(&path));
        self.files.set_notice("reloaded from disk");
        Ok(())
    }

    pub(super) fn compare_disk(&mut self) -> Result<(), String> {
        let path = self
            .session
            .path()
            .ok_or_else(|| "no open project".to_owned())?
            .to_path_buf();
        let root = path
            .parent()
            .ok_or_else(|| "the project has no directory".to_owned())?
            .to_path_buf();
        let opened = dendri_files::open_project(&root, &path).map_err(|err| err.to_string())?;
        let memory = self.session.project_name().to_owned();
        let memory_boards = self
            .session
            .project()
            .map(|project| project.boards.len())
            .unwrap_or(0);
        let text = format!(
            "disk {} · boards {} · memory {memory} · boards {memory_boards}",
            opened.project.meta.name,
            opened.project.boards.len()
        );
        self.files.set_compare(text);
        Ok(())
    }

    fn note_err(&mut self, err: impl std::fmt::Display) -> String {
        let message = err.to_string();
        self.files.set_notice(&message);
        message
    }

    fn export_language(&mut self, language: ExportLang) -> Result<(), String> {
        let project = self
            .session
            .project()
            .cloned()
            .ok_or_else(|| "no open project".to_owned())?;
        let source_board;
        let board = if let Some(id) = self.session.authoring_board_id() {
            project
                .boards
                .iter()
                .find(|board| board.id == id)
                .ok_or_else(|| "the selected board is unavailable".to_owned())?
        } else {
            source_board = project
                .source
                .as_deref()
                .ok_or_else(|| "write project code before exporting".to_owned())?
                .to_document_board();
            &source_board
        };
        let bundle = BoardProgramBundle::from_board(board);
        let ctx = context_for(board);
        let root = self
            .files
            .root
            .clone()
            .ok_or_else(|| "no project root is set".to_owned())?;

        // Modular multi-file export when the board contains embedded `[[boards.program.modules]]`.
        if !board.program.modules.is_empty() {
            let emitted_files = match language {
                ExportLang::Micropython => Some(dendri_lang_micropython::emit_multi_file_project(
                    &bundle, &ctx,
                )),
                ExportLang::Rust => Some(dendri_lang_rust::emit_multi_file_project(&bundle, &ctx)),
                ExportLang::Cpp => Some(dendri_lang_cpp::emit_multi_file_sketch(&bundle, &ctx)),
                ExportLang::St => None,
            };
            if let Some(emitted_files) = emitted_files {
                let files = match emitted_files {
                    Ok(output) => output.value,
                    Err(diagnostics) => {
                        let message = render_diagnostics(&diagnostics);
                        self.files.set_notice(&message);
                        self.push_toast("Build failed");
                        return Err(message);
                    }
                };
                let folder_stem = export_folder_name(&self.files.name, &board.id, &language);
                let out_dir = dendri_files::confine(&root, Path::new(&folder_stem))
                    .map_err(|err| err.to_string())?;
                std::fs::create_dir_all(&out_dir).map_err(|err| err.to_string())?;
                for (rel_path, content) in &files {
                    let rel = Path::new(rel_path);
                    if rel.is_absolute()
                        || rel
                            .components()
                            .any(|c| !matches!(c, std::path::Component::Normal(_)))
                    {
                        return Err(format!("unsafe export path `{rel_path}`"));
                    }
                    if let Some(parent) = rel.parent()
                        && !parent.as_os_str().is_empty()
                    {
                        std::fs::create_dir_all(out_dir.join(parent))
                            .map_err(|err| err.to_string())?;
                    }
                    let target =
                        dendri_files::confine(&out_dir, rel).map_err(|err| err.to_string())?;
                    dendri_files::write_atomic(&target, content.as_bytes())
                        .map_err(|err| err.to_string())?;
                }
                self.files.set_notice(&format!(
                    "exported {} ({} files)",
                    out_dir.display(),
                    files.len()
                ));
                self.push_toast(&format!(
                    "Build wrote {} ({} files)",
                    out_dir.display(),
                    files.len()
                ));
                return Ok(());
            }
        }

        let emitted = match language {
            ExportLang::Cpp => CppFrontend::new().emit(&bundle, &ctx),
            ExportLang::St => StFrontend::new().emit(&bundle, &ctx),
            ExportLang::Micropython => MicropythonFrontend::new().emit(&bundle, &ctx),
            ExportLang::Rust => RustFrontend::new().emit(&bundle, &ctx),
        };
        let text = match emitted {
            Ok(output) => output.value,
            Err(diagnostics) => {
                let message = render_diagnostics(&diagnostics);
                self.files.set_notice(&message);
                self.push_toast("Build failed");
                return Err(message);
            }
        };
        let name = export_name(&self.files.name, &language);
        let dest = dendri_files::confine(&root, Path::new(&name)).map_err(|err| err.to_string())?;
        dendri_files::write_atomic(&dest, text.as_bytes()).map_err(|err| err.to_string())?;
        self.files
            .set_notice(&format!("exported {}", dest.display()));
        self.push_toast(&format!("Build wrote {}", dest.display()));
        Ok(())
    }

    pub(super) fn import_source(&mut self, source: &Path, picked: bool) -> Result<(), String> {
        let root = self
            .files
            .root
            .clone()
            .ok_or_else(|| "no project root is set".to_owned())?;
        let name = if self.files.name.trim().is_empty() {
            "imported.toml".to_owned()
        } else {
            self.files.name.trim().to_owned()
        };
        let dest = dendri_files::confine(&root, Path::new(&name)).map_err(|err| err.to_string())?;
        if dest.exists() {
            let message = format!("{} already exists", dest.display());
            self.files.set_notice(&message);
            return Err(message);
        }
        let extension = source
            .extension()
            .and_then(|ext| ext.to_str())
            .unwrap_or("")
            .to_owned();
        if extension.eq_ignore_ascii_case("toml") {
            if let Err(err) = dendri_files::new_from_template(&root, source, &dest, picked) {
                return Err(self.note_err(err));
            }
        } else if extension.eq_ignore_ascii_case("cpp")
            || extension.eq_ignore_ascii_case("h")
            || extension.eq_ignore_ascii_case("hpp")
            || extension.eq_ignore_ascii_case("ino")
        {
            let text = match std::fs::read_to_string(source) {
                Ok(text) => text,
                Err(err) => return Err(self.note_err(err)),
            };
            let ctx = BoardContext::arduino_uno_r3("board");
            let parsed = match CppFrontend::new().parse(&text, &ctx) {
                Ok(parsed) => parsed,
                Err(diagnostics) => return Err(self.note_err(render_diagnostics(&diagnostics))),
            };
            let project = project_from_bundle(
                "Imported",
                "arduino-uno-r3",
                AuthoringLanguage::Cpp,
                ExecutionKind::Cooperative,
                None,
                parsed.value,
            );
            if let Err(err) = dendri_project::save_project_atomic(&dest, &project) {
                return Err(self.note_err(err));
            }
        } else if extension.eq_ignore_ascii_case("st") {
            let text = match std::fs::read_to_string(source) {
                Ok(text) => text,
                Err(err) => return Err(self.note_err(err)),
            };
            let ctx = BoardContext::plc_1200_open_1214("board");
            let parsed = match StFrontend::new().parse(&text, &ctx) {
                Ok(parsed) => parsed,
                Err(diagnostics) => return Err(self.note_err(render_diagnostics(&diagnostics))),
            };
            let project = project_from_bundle(
                "Imported",
                "plc-1200-open-1214",
                AuthoringLanguage::St,
                ExecutionKind::PlcScan,
                Some(10_000),
                parsed.value,
            );
            if let Err(err) = dendri_project::save_project_atomic(&dest, &project) {
                return Err(self.note_err(err));
            }
        } else if extension.eq_ignore_ascii_case("py") {
            let text = match std::fs::read_to_string(source) {
                Ok(text) => text,
                Err(err) => return Err(self.note_err(err)),
            };
            let fe = MicropythonFrontend::new();
            let esp_ctx = BoardContext::esp32_devkitc_v4("board");
            let (profile, bundle) = match fe.parse(&text, &esp_ctx) {
                Ok(parsed) => ("esp32-devkitc-v4", parsed.value),
                Err(esp_diags) => {
                    let pico_ctx = BoardContext::raspberry_pi_pico("board");
                    match fe.parse(&text, &pico_ctx) {
                        Ok(parsed) => ("raspberry-pi-pico", parsed.value),
                        Err(_) => return Err(self.note_err(render_diagnostics(&esp_diags))),
                    }
                }
            };
            let project = project_from_bundle(
                "Imported",
                profile,
                AuthoringLanguage::Micropython,
                ExecutionKind::Cooperative,
                None,
                bundle,
            );
            if let Err(err) = dendri_project::save_project_atomic(&dest, &project) {
                return Err(self.note_err(err));
            }
        } else if extension.eq_ignore_ascii_case("rs") {
            let text = match std::fs::read_to_string(source) {
                Ok(text) => text,
                Err(err) => return Err(self.note_err(err)),
            };
            let fe = RustFrontend::new();
            let pico_ctx = BoardContext::raspberry_pi_pico("board");
            let (profile, bundle) = match fe.parse(&text, &pico_ctx) {
                Ok(parsed) => ("raspberry-pi-pico", parsed.value),
                Err(pico_diags) => {
                    let esp_ctx = BoardContext::esp32_devkitc_v4("board");
                    match fe.parse(&text, &esp_ctx) {
                        Ok(parsed) => ("esp32-devkitc-v4", parsed.value),
                        Err(_) => return Err(self.note_err(render_diagnostics(&pico_diags))),
                    }
                }
            };
            let project = project_from_bundle(
                "Imported",
                profile,
                AuthoringLanguage::Rust,
                ExecutionKind::Cooperative,
                None,
                bundle,
            );
            if let Err(err) = dendri_project::save_project_atomic(&dest, &project) {
                return Err(self.note_err(err));
            }
        } else {
            let message = format!(
                "{} is not a project, C++, ST, MicroPython, or Rust file",
                source.display()
            );
            self.files.set_notice(&message);
            return Err(message);
        }
        self.files.refresh();
        self.files
            .set_notice(&format!("imported {}", dest.display()));
        Ok(())
    }

    /// Recursively imports a modular script folder (MicroPython package tree, multi-file C++
    /// `.ino`/`.h`/`.cpp` sketch, or multi-file Rust HAL directory) into a single `.toml`
    /// project with `[[boards.program.modules]]` and opens it in the active session.
    pub(super) fn import_folder(&mut self, dir: &Path) -> Result<(), String> {
        if !dir.is_dir() {
            return Err(self.note_err(format!("{} is not a directory", dir.display())));
        }
        let root = self
            .files
            .root
            .clone()
            .ok_or_else(|| "no project root is set".to_owned())?;

        let folder_label = dir
            .file_name()
            .and_then(|n| n.to_str())
            .filter(|s| !s.trim().is_empty())
            .unwrap_or("modular")
            .to_owned();
        let file_name = if self.files.name.trim().is_empty() {
            format!("{folder_label}.toml")
        } else {
            let trimmed = self.files.name.trim();
            if trimmed.ends_with(".toml") {
                trimmed.to_owned()
            } else {
                format!("{trimmed}.toml")
            }
        };
        let dest = dendri_files::confine(&root, Path::new(&file_name))
            .map_err(|err| self.note_err(err))?;
        if dest.exists() {
            let message = format!("{} already exists", dest.display());
            self.files.set_notice(&message);
            return Err(message);
        }

        let mut py_files: Vec<(String, String)> = Vec::new();
        let mut cpp_files: Vec<(String, String)> = Vec::new();
        let mut rs_files: Vec<(String, String)> = Vec::new();
        let mut st_files: Vec<(String, String)> = Vec::new();
        collect_folder_sources(
            dir,
            dir,
            0,
            &mut py_files,
            &mut cpp_files,
            &mut rs_files,
            &mut st_files,
        )
        .map_err(|err| self.note_err(err))?;

        let (profile, language, execution, bundle) = if !py_files.is_empty() {
            let refs: Vec<(&str, &str)> = py_files
                .iter()
                .map(|(p, c)| (p.as_str(), c.as_str()))
                .collect();
            let prefers_pico = py_files.iter().any(|(p, c)| {
                let pl = p.to_ascii_lowercase();
                pl.contains("pico")
                    || pl.contains("rp2")
                    || c.contains("pico_i2c_lcd")
                    || c.contains("POT_PIN = 26")
                    || c.contains("GP25")
            });
            let (first_profile, first_ctx, second_profile, second_ctx) = if prefers_pico {
                (
                    "raspberry-pi-pico",
                    BoardContext::raspberry_pi_pico("board"),
                    "esp32-devkitc-v4",
                    BoardContext::esp32_devkitc_v4("board"),
                )
            } else {
                (
                    "esp32-devkitc-v4",
                    BoardContext::esp32_devkitc_v4("board"),
                    "raspberry-pi-pico",
                    BoardContext::raspberry_pi_pico("board"),
                )
            };
            let (profile, out) =
                match dendri_lang_micropython::parse_multi_file_project(&refs, &first_ctx) {
                    Ok(parsed) => (first_profile, parsed),
                    Err(first_diags) => {
                        match dendri_lang_micropython::parse_multi_file_project(&refs, &second_ctx)
                        {
                            Ok(parsed) => (second_profile, parsed),
                            Err(_) => return Err(self.note_err(render_diagnostics(&first_diags))),
                        }
                    }
                };
            (
                profile,
                AuthoringLanguage::Micropython,
                ExecutionKind::Cooperative,
                out.value,
            )
        } else if !cpp_files.is_empty() {
            let refs: Vec<(&str, &str)> = cpp_files
                .iter()
                .map(|(p, c)| (p.as_str(), c.as_str()))
                .collect();
            let prefers_pico = cpp_files.iter().any(|(p, c)| {
                let pl = p.to_ascii_lowercase();
                pl.contains("pico")
                    || c.contains("pico_i2c_lcd")
                    || c.contains("POT_PIN = 26")
                    || c.contains("GP25")
            });
            let candidates = if prefers_pico {
                [
                    (
                        "raspberry-pi-pico",
                        BoardContext::raspberry_pi_pico("board"),
                    ),
                    ("arduino-uno-r3", BoardContext::arduino_uno_r3("board")),
                    ("esp32-devkitc-v4", BoardContext::esp32_devkitc_v4("board")),
                ]
            } else {
                [
                    ("arduino-uno-r3", BoardContext::arduino_uno_r3("board")),
                    (
                        "raspberry-pi-pico",
                        BoardContext::raspberry_pi_pico("board"),
                    ),
                    ("esp32-devkitc-v4", BoardContext::esp32_devkitc_v4("board")),
                ]
            };
            let mut chosen: Option<(&str, BoardProgramBundle)> = None;
            let mut first_err: Option<Vec<dendri_span::Diagnostic>> = None;
            for (prof, ctx) in candidates {
                match dendri_lang_cpp::parse_multi_file_sketch(&refs, &ctx) {
                    Ok(parsed) => {
                        chosen = Some((prof, parsed.value));
                        break;
                    }
                    Err(diags) => {
                        if first_err.is_none() {
                            first_err = Some(diags);
                        }
                    }
                }
            }
            let Some((profile, bundle)) = chosen else {
                let msg = render_diagnostics(first_err.as_deref().unwrap_or(&[]));
                return Err(self.note_err(msg));
            };
            (
                profile,
                AuthoringLanguage::Cpp,
                ExecutionKind::Cooperative,
                bundle,
            )
        } else if !rs_files.is_empty() {
            let refs: Vec<(&str, &str)> = rs_files
                .iter()
                .map(|(p, c)| (p.as_str(), c.as_str()))
                .collect();
            let pico_ctx = BoardContext::raspberry_pi_pico("board");
            let (profile, parsed) =
                match dendri_lang_rust::parse_multi_file_project(&refs, &pico_ctx) {
                    Ok(parsed) => ("raspberry-pi-pico", parsed),
                    Err(pico_diags) => {
                        let esp_ctx = BoardContext::esp32_devkitc_v4("board");
                        match dendri_lang_rust::parse_multi_file_project(&refs, &esp_ctx) {
                            Ok(parsed) => ("esp32-devkitc-v4", parsed),
                            Err(_) => return Err(self.note_err(render_diagnostics(&pico_diags))),
                        }
                    }
                };
            (
                profile,
                AuthoringLanguage::Rust,
                ExecutionKind::Cooperative,
                parsed.value,
            )
        } else if !st_files.is_empty() {
            let combined = st_files
                .iter()
                .map(|(_, content)| content.as_str())
                .collect::<Vec<_>>()
                .join("\n\n");
            let fe = StFrontend::new();
            let ctx = BoardContext::plc_1200_open_1214("board");
            let parsed = match fe.parse(&combined, &ctx) {
                Ok(parsed) => parsed,
                Err(diagnostics) => return Err(self.note_err(render_diagnostics(&diagnostics))),
            };
            (
                "plc-1200-open-1214",
                AuthoringLanguage::St,
                ExecutionKind::PlcScan,
                parsed.value,
            )
        } else {
            return Err(self.note_err(format!(
                "{} contains no supported MicroPython (.py), C++ (.ino/.cpp/.h), Rust (.rs), or IEC ST (.st) files",
                dir.display()
            )));
        };

        let mod_count = bundle.program.modules.len();
        let scan_period_us = if execution == ExecutionKind::PlcScan {
            Some(10_000)
        } else {
            None
        };
        let project = project_from_bundle(
            &folder_label,
            profile,
            language,
            execution,
            scan_period_us,
            bundle,
        );
        if let Err(err) = dendri_project::save_project_atomic(&dest, &project) {
            return Err(self.note_err(err));
        }

        self.files.refresh();
        if let Ok(rel) = dest.strip_prefix(&root) {
            let rel_str = rel.to_string_lossy().replace('\\', "/");
            self.files.select(&rel_str);
            self.files.note_opened(&rel_str);
        }
        if let Err(err) = self.session.open_path(&dest) {
            return Err(self.note_err(err));
        }
        self.files.acknowledge(Some(&dest));
        let notice = format!(
            "imported {} ({mod_count} modules · {profile})",
            dest.display()
        );
        self.files.set_notice(&notice);
        self.push_toast(&format!("Imported {folder_label} ({mod_count} modules)"));
        Ok(())
    }
}

pub(super) fn set_assets_dir(path: PathBuf) {
    let _ = ASSETS_DIR.set(path);
}

pub(super) fn execution_catalog() -> &'static dyn dendri_validate::ProfileCatalog {
    static CATALOG: std::sync::OnceLock<Box<dyn dendri_validate::ProfileCatalog + Send + Sync>> =
        std::sync::OnceLock::new();
    CATALOG
        .get_or_init(|| {
            let root = std::env::var_os("DENDRIFORGE_ROOT").map(PathBuf::from);
            let assets = asset_root().or_else(|| {
                if let Some(assets) = root.as_deref().map(|root| root.join("assets"))
                    && assets.join("boards").is_dir()
                {
                    return Some(assets);
                }
                std::env::current_dir().ok()?.ancestors().find_map(|dir| {
                    let assets = dir.join("assets");
                    assets.join("boards").is_dir().then_some(assets)
                })
            });
            let Some(assets) = assets else {
                return Box::new(dendri_validate::MemoryProfileCatalog::builtin_reference());
            };
            let root = root
                .as_deref()
                .or_else(|| assets.parent())
                .unwrap_or(Path::new("."));
            dendri_assets::execution_catalog(root, &assets)
        })
        .as_ref()
}

static ASSETS_DIR: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();

pub(super) fn asset_root() -> Option<PathBuf> {
    if let Some(path) = ASSETS_DIR.get() {
        return Some(path.clone());
    }
    if let Some(env) = std::env::var_os("DENDRIFORGE_ASSETS") {
        let path = PathBuf::from(env);
        if path.is_dir() {
            return Some(path);
        }
    }
    if let Ok(exe) = std::env::current_exe()
        && let Some(parent) = exe.parent()
    {
        let sibling = parent.join("assets");
        if sibling.is_dir() {
            return Some(sibling);
        }
        let nearby = parent.join("../assets");
        if nearby.is_dir() {
            return Some(nearby);
        }
        let repo = parent.join("../../assets");
        if repo.is_dir() {
            return Some(repo);
        }
    }
    let candidate = std::env::current_dir().ok()?.join("assets");
    candidate.is_dir().then_some(candidate)
}

fn export_name(name: &str, language: &ExportLang) -> String {
    let trimmed = name.trim();
    match language {
        ExportLang::Cpp if trimmed.ends_with(".cpp") => trimmed.to_owned(),
        ExportLang::Cpp => "export.cpp".to_owned(),
        ExportLang::St if trimmed.ends_with(".st") => trimmed.to_owned(),
        ExportLang::St => "export.st".to_owned(),
        ExportLang::Micropython if trimmed.ends_with(".py") => trimmed.to_owned(),
        ExportLang::Micropython => "export.py".to_owned(),
        ExportLang::Rust if trimmed.ends_with(".rs") => trimmed.to_owned(),
        ExportLang::Rust => "export.rs".to_owned(),
    }
}

fn export_folder_name(name: &str, board_id: &str, language: &ExportLang) -> String {
    let trimmed = name.trim();
    if !trimmed.is_empty() {
        let stem = trimmed
            .strip_suffix(".toml")
            .or_else(|| trimmed.strip_suffix(".py"))
            .or_else(|| trimmed.strip_suffix(".rs"))
            .unwrap_or(trimmed);
        if !stem.is_empty() {
            return format!("{stem}_export");
        }
    }
    let suffix = match language {
        ExportLang::Micropython => "mpy",
        ExportLang::Rust => "rust",
        ExportLang::Cpp => "cpp",
        ExportLang::St => "st",
    };
    format!("export_{board_id}_{suffix}")
}

fn collect_folder_sources(
    base: &Path,
    current: &Path,
    depth: usize,
    py_files: &mut Vec<(String, String)>,
    cpp_files: &mut Vec<(String, String)>,
    rs_files: &mut Vec<(String, String)>,
    st_files: &mut Vec<(String, String)>,
) -> Result<(), String> {
    if depth > 16 {
        return Ok(());
    }
    let mut entries: Vec<PathBuf> = std::fs::read_dir(current)
        .map_err(|err| err.to_string())?
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .collect();
    entries.sort();
    for path in entries {
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if name.starts_with('.')
            || matches!(
                name,
                "__pycache__" | "target" | "node_modules" | "build" | "dist"
            )
        {
            continue;
        }
        if path.is_dir() {
            collect_folder_sources(
                base,
                &path,
                depth.saturating_add(1),
                py_files,
                cpp_files,
                rs_files,
                st_files,
            )?;
        } else if path.is_file() {
            let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
            let Ok(rel_path) = path.strip_prefix(base) else {
                continue;
            };
            let rel = rel_path.to_string_lossy().replace('\\', "/");
            if ext.eq_ignore_ascii_case("py") {
                let content = std::fs::read_to_string(&path).map_err(|err| err.to_string())?;
                py_files.push((rel, content));
            } else if ext.eq_ignore_ascii_case("ino")
                || ext.eq_ignore_ascii_case("cpp")
                || ext.eq_ignore_ascii_case("h")
                || ext.eq_ignore_ascii_case("hpp")
            {
                let content = std::fs::read_to_string(&path).map_err(|err| err.to_string())?;
                cpp_files.push((rel, content));
            } else if ext.eq_ignore_ascii_case("rs") {
                let content = std::fs::read_to_string(&path).map_err(|err| err.to_string())?;
                rs_files.push((rel, content));
            } else if ext.eq_ignore_ascii_case("st") {
                let content = std::fs::read_to_string(&path).map_err(|err| err.to_string())?;
                st_files.push((rel, content));
            }
        }
    }
    Ok(())
}

fn context_for(board: &Board) -> BoardContext {
    let mut context = BoardContext::for_profile(&board.id, board.profile.as_str());
    context.scan_period_us = board.scan_period_us;
    context
}

fn render_diagnostics(diagnostics: &[dendri_span::Diagnostic]) -> String {
    if diagnostics.is_empty() {
        return "the source did not parse".to_owned();
    }
    let mut lines = Vec::new();
    for diagnostic in diagnostics {
        lines.push(diagnostic.render(None));
    }
    lines.join("\n")
}

fn project_from_bundle(
    name: &str,
    profile: &str,
    language: AuthoringLanguage,
    execution: ExecutionKind,
    scan_period_us: Option<u64>,
    bundle: BoardProgramBundle,
) -> Project {
    let uses_oop = bundle
        .program
        .types
        .iter()
        .chain(bundle.program.modules.iter().flat_map(|m| m.types.iter()))
        .any(|td| {
            matches!(
                td,
                TypeDecl::Interface { .. } | TypeDecl::Extends { .. } | TypeDecl::Implements { .. }
            )
        })
        || bundle
            .program
            .pous
            .iter()
            .chain(bundle.program.modules.iter().flat_map(|m| m.pous.iter()))
            .any(|pou| matches!(pou.kind, PouKind::Method { .. }));
    let mut requires = vec!["asl-core@1".to_owned()];
    if uses_oop {
        requires.push("asl-oop@1".to_owned());
    }
    Project {
        hmi: None,
        source: None,
        meta: ProjectMeta {
            asl_version: dendri_ast::ASL_VERSION.to_owned(),
            requires,
            name: name.to_owned(),
            author: String::new(),
            description: String::new(),
        },
        libraries: Vec::new(),
        packs: Vec::new(),
        comments: Vec::new(),
        boards: vec![Board {
            id: "board".to_owned(),
            profile: profile.to_owned(),
            authoring_language: language,
            execution,
            scan_period_us,
            layout: BoardLayout {
                x: 0.0,
                y: 0.0,
                rotation: 0,
                mirror_x: false,
                mirror_y: false,
            },
            program: bundle.program,
            comments: bundle.comments,
            assumptions: bundle.assumptions,
            presentation: bundle.presentation,
            span: Span::default(),
        }],
        components: Vec::new(),
        wires: Vec::new(),
    }
}

fn badge_color(summary: &str, colors: &ThemePalette) -> Color {
    let lower = summary.to_ascii_lowercase();
    if lower.contains("error") || lower.contains("invalid") || lower.contains("missing") {
        colors.status_fault
    } else if lower.contains("warn") || lower.contains("pending") {
        colors.status_paused
    } else if lower.contains("ok") {
        colors.status_running
    } else {
        colors.text_muted
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::DendriEditorApp;
    use crate::keymap::Action;
    use crate::prefs::Preferences;
    use crate::session::{AppKind, format_virtual_time};
    use std::time::Duration;

    const CELL: &str = r#"[project]
asl_version = "0.0.1"
requires = ["asl-core@1"]
name = "Cell"

[[boards]]
id = "uno"
profile = "arduino-uno-r3"
authoring_language = "cpp"
execution = "cooperative"
"#;

    const BLINK: &str = r#"// Blink sketch with button input
#include <Arduino.h>

#define LED_PIN 13
const uint8_t btnPin = 2;
const int16_t BLINK_MS = 250;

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

    #[test]
    fn duplicate_rename_move_delete_and_restore() {
        let root = tempfile::tempdir().expect("root");
        let cell = root.path().join("cell.toml");
        std::fs::write(&cell, CELL).expect("cell");
        let mut files = Files::new();
        files.set_root(root.path().to_path_buf());
        files.select("cell.toml");
        files.name = "../../outside.toml".to_owned();
        let escaped = files.move_selected().expect_err("escape");
        assert!(!escaped.is_empty());
        assert!(cell.is_file());
        files.name = "copy.toml".to_owned();
        files.duplicate_selected().expect("duplicate");
        assert!(root.path().join("copy.toml").is_file());
        files.select("cell.toml");
        files.name = "renamed.toml".to_owned();
        files.rename_selected().expect("rename");
        assert!(root.path().join("renamed.toml").is_file());
        assert!(!cell.exists());
        std::fs::create_dir(root.path().join("nested")).expect("nested");
        files.select("renamed.toml");
        files.name = "nested/moved.toml".to_owned();
        files.move_selected().expect("move");
        assert!(root.path().join("nested/moved.toml").is_file());
        files.select("nested/moved.toml");
        files.delete_selected().expect("delete");
        assert!(!root.path().join("nested/moved.toml").exists());
        assert!(root.path().join(".dendri-trash").is_dir());
        let id = files.trashed.first().expect("trash row").id.clone();
        files.select_trash(&id);
        files.restore_selected().expect("restore");
        assert!(root.path().join("nested/moved.toml").is_file());
    }

    #[test]
    fn template_without_a_location_is_refused() {
        let root = tempfile::tempdir().expect("root");
        let mut files = Files::new();
        files.set_root(root.path().to_path_buf());
        files.name = "from-template.toml".to_owned();
        let message = files
            .new_from_held_template(false)
            .expect_err("no template");
        assert!(message.contains("no template"));
        assert!(!root.path().join("from-template.toml").exists());
        let template = root.path().join("cell.toml");
        std::fs::write(&template, CELL).expect("template");
        files.set_template(template);
        files.new_from_held_template(false).expect("copy");
        assert!(root.path().join("from-template.toml").is_file());
    }

    #[test]
    fn configured_workspace_root_is_browsed_and_home_is_not_created() {
        let root = tempfile::tempdir().expect("root");
        let outside = tempfile::tempdir().expect("outside");
        std::fs::write(root.path().join("cell.toml"), CELL).expect("cell");
        std::fs::write(outside.path().join("other.toml"), CELL).expect("other");
        let mut prefs = Preferences::default();
        prefs
            .workspace_roots
            .push(root.path().display().to_string());
        let mut app = DendriEditorApp::with_preferences(prefs, None, false);
        app.prepare_files_root();
        let browsed = app.files.root.clone().expect("browse root");
        let expected = dendri_files::ensure_directory(root.path()).expect("canonical");
        assert_eq!(browsed, expected);
        assert_eq!(app.files.status_parts().0, 1);
        assert!(
            app.files
                .projects
                .iter()
                .all(|file| file.relative != "other.toml")
        );
        let home = dendri_files::default_workspace_root().expect("home path");
        assert_ne!(browsed, home);
    }

    #[test]
    fn open_project_parent_is_not_the_browse_root() {
        let dir = tempfile::tempdir().expect("dir");
        let path = dir.path().join("cell.toml");
        std::fs::write(&path, CELL).expect("write");
        let mut app = DendriEditorApp::with_preferences(Preferences::default(), None, false);
        app.session.open_path(&path).expect("open");
        app.sync_files();
        assert!(app.files.root.is_none());
    }

    #[test]
    fn external_change_keeps_the_dirty_buffer() {
        let dir = tempfile::tempdir().expect("dir");
        let path = dir.path().join("cell.toml");
        std::fs::write(&path, CELL).expect("write");
        let mut app = DendriEditorApp::with_preferences(Preferences::default(), None, false);
        let clock = app.session.status_text(Some(AppKind::Files)).clock;
        app.session.open_path(&path).expect("open");
        let mut project = app.session.project().expect("project").clone();
        project.meta.name = "Memory".to_owned();
        app.session.install_project(project);
        app.files.acknowledge(Some(&path));
        let disk = CELL.replace("name = \"Cell\"", "name = \"Disk\"");
        std::fs::write(&path, disk).expect("rewrite");
        app.sync_files();
        assert!(app.files.showing_conflict());
        assert!(app.session.is_dirty());
        assert_eq!(app.session.project_name(), "Memory");
        app.files.keep_mine();
        assert_eq!(app.session.project_name(), "Memory");
        assert!(!app.files.showing_conflict());
        app.compare_disk().expect("compare");
        let compared = app.files.compare_text().unwrap_or("");
        assert!(compared.contains("Disk"));
        assert!(compared.contains("Memory"));
        assert_eq!(app.session.project_name(), "Memory");
        app.reload_disk().expect("reload");
        assert_eq!(app.session.project_name(), "Disk");
        assert!(!app.session.is_dirty());
        let status = app.session.status_text(Some(AppKind::Files));
        assert!(status.summary.contains("projects "));
        assert!(!status.summary.contains("00:00:"));
        assert_eq!(status.clock, clock);
        assert_eq!(status.clock, format_virtual_time(0));
    }

    #[test]
    fn exports_project_code_without_placing_a_board() {
        let root = tempfile::tempdir().unwrap();
        let mut app = DendriEditorApp::with_preferences(Preferences::default(), None, false);
        app.session.new_project();
        app.sync_code();
        app.code
            .apply_mpy("def increment(value: int) -> int:\n    return value + 1\n")
            .unwrap();
        app.publish_code();
        app.files.set_root(root.path().to_path_buf());
        app.files.name = "increment.cpp".to_owned();
        app.export_language(ExportLang::Cpp).unwrap();
        let text = std::fs::read_to_string(root.path().join("increment.cpp")).unwrap();
        assert!(text.contains("increment(") && text.contains("return"));
        assert!(app.session.project().unwrap().boards.is_empty());
    }

    #[test]
    fn import_blink_exports_cpp_and_a_bad_parse_writes_nothing() {
        let root = tempfile::tempdir().expect("root");
        let source = root.path().join("blink.cpp");
        std::fs::write(&source, BLINK).expect("blink");
        let mut app = DendriEditorApp::with_preferences(Preferences::default(), None, false);
        app.files.set_root(root.path().to_path_buf());
        app.files.name = "blink.toml".to_owned();
        app.import_source(&source, false).expect("import");
        let project = root.path().join("blink.toml");
        assert!(project.is_file());
        app.session.open_path(&project).expect("open");
        app.files.name = "out.cpp".to_owned();
        app.export_language(ExportLang::Cpp).expect("export");
        let exported = std::fs::read_to_string(root.path().join("out.cpp")).expect("read");
        assert!(exported.contains("setup") || exported.contains("loop"));
        let bad = root.path().join("bad.cpp");
        std::fs::write(&bad, "this is not cpp").expect("bad");
        app.files.name = "bad.toml".to_owned();
        let err = app.import_source(&bad, false).expect_err("parse");
        assert!(!err.is_empty());
        assert!(!root.path().join("bad.toml").exists());
    }

    #[test]
    fn import_and_export_micropython_and_rust_sources() {
        let root = tempfile::tempdir().expect("root");
        let py_src = root.path().join("esp_blink.py");
        std::fs::write(
            &py_src,
            "from machine import Pin\nbtn = Pin(4, Pin.IN, Pin.PULL_UP)\nled = Pin(2, Pin.OUT)\ndef loop():\n    led.value(not btn.value())\n",
        )
        .expect("write py");
        let mut app = DendriEditorApp::with_preferences(Preferences::default(), None, false);
        app.files.set_root(root.path().to_path_buf());
        app.files.name = "esp_blink.toml".to_owned();
        app.import_source(&py_src, false).expect("import py");
        let py_proj = root.path().join("esp_blink.toml");
        assert!(py_proj.is_file());
        app.session.open_path(&py_proj).expect("open py proj");
        app.files.name = "out.py".to_owned();
        app.export_language(ExportLang::Micropython)
            .expect("export py");
        let exported_py = std::fs::read_to_string(root.path().join("out.py")).expect("read py");
        assert!(exported_py.contains("from machine import"));

        let rs_src = root.path().join("pico_led.rs");
        std::fs::write(
            &rs_src,
            "use dendri_hal::prelude::*;\npub struct Program {\n    pub btn: PinIn,\n    pub led: PinOut,\n}\nimpl Program {\n    pub fn new() -> Self {\n        Self { btn: PinIn::new(PinId::Gp15, Pull::Up), led: PinOut::new(PinId::Gp25) }\n    }\n    pub fn loop_tick(&mut self) {\n        self.led.write(!self.btn.read());\n    }\n}\n",
        )
        .expect("write rs");
        app.files.name = "pico_led.toml".to_owned();
        app.import_source(&rs_src, false).expect("import rs");
        let rs_proj = root.path().join("pico_led.toml");
        assert!(rs_proj.is_file());
        app.session.open_path(&rs_proj).expect("open rs proj");
        app.files.name = "out.rs".to_owned();
        app.export_language(ExportLang::Rust).expect("export rs");
        let exported_rs = std::fs::read_to_string(root.path().join("out.rs")).expect("read rs");
        assert!(exported_rs.contains("use dendri_hal::prelude::*;"));

        let bad_rs = root.path().join("bad.rs");
        std::fs::write(&bad_rs, "pub struct Program { SYNTAX_ERROR").expect("write bad rs");
        app.files.name = "bad_rs.toml".to_owned();
        assert!(app.import_source(&bad_rs, false).is_err());
        assert!(!root.path().join("bad_rs.toml").exists());
    }

    #[test]
    fn files_window_lists_the_project_and_not_the_oscilloscope() {
        use egui_kittest::kittest::Queryable;
        let root = tempfile::tempdir().expect("root");
        std::fs::write(root.path().join("cell.toml"), CELL).expect("cell");
        let root_path = root.path().to_path_buf();
        let mut harness = egui_kittest::Harness::builder()
            .with_size(egui::vec2(1280.0, 800.0))
            .build_eframe(move |_cc| {
                let mut app =
                    DendriEditorApp::with_preferences(Preferences::default(), None, false);
                app.files.set_root(root_path);
                app.perform(Action::OpenFiles);
                app
            });
        let _ = harness.run_ok();
        for label in [
            "Open Files",
            "Files window",
            "Project name",
            "Refresh projects",
            "Open project",
            "New from template",
            "Duplicate",
            "Rename",
            "Move",
            "Delete",
            "Restore",
            "Pin",
            "Export C++",
            "Export ST",
            "Import source",
            "Import folder",
            "Project cell.toml",
        ] {
            assert!(harness.query_by_label(label).is_some(), "{label}");
        }
        for _ in 0..40 {
            let _ = harness.run_ok();
            if harness
                .query_by_label("Badge cell.toml validation ok · assumptions 0 · foreign 0")
                .is_some()
            {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(
            harness
                .query_by_label("Badge cell.toml validation ok · assumptions 0 · foreign 0")
                .is_some()
        );
        for label in ["Oscilloscope", "IEC ST", "Files", "Reload disk"] {
            assert!(harness.query_by_label(label).is_none(), "{label}");
        }
    }

    #[test]
    fn import_and_export_modular_folder_creates_modules_and_roundtrips_directory() {
        let workspace = tempfile::tempdir().expect("workspace");
        let src_parent = tempfile::tempdir().expect("src_parent");
        let pkg_dir = src_parent.path().join("tank_demo");
        std::fs::create_dir_all(pkg_dir.join("control")).expect("mkdir control");
        std::fs::write(pkg_dir.join("control/__init__.py"), "").expect("write init");
        std::fs::write(
            pkg_dir.join("config.py"),
            "# Thresholds\nMIN_LEVEL = 20\nLOOP_MS = 500\n",
        )
        .expect("write config");
        std::fs::write(
            pkg_dir.join("control/level_ctrl.py"),
            "class LevelCtrl:\n    def __init__(self, lo):\n        self.lo = lo\n    def open_valve(self, lvl):\n        return lvl <= self.lo\n",
        )
        .expect("write level_ctrl");
        std::fs::write(
            pkg_dir.join("main.py"),
            "import utime\nimport config as c\nfrom control.level_ctrl import LevelCtrl\nctrl = LevelCtrl(c.MIN_LEVEL)\nwhile True:\n    utime.sleep_ms(c.LOOP_MS)\n",
        )
        .expect("write main");

        let mut app = DendriEditorApp::with_preferences(Preferences::default(), None, false);
        app.files.set_root(workspace.path().to_path_buf());
        app.import_folder(&pkg_dir).expect("import_folder");

        let imported_toml = workspace.path().join("tank_demo.toml");
        assert!(imported_toml.is_file(), "expected tank_demo.toml");
        let project = app.session.project().expect("opened imported project");
        let board = project.boards.first().expect("board");
        assert_eq!(board.authoring_language, AuthoringLanguage::Micropython);
        assert_eq!(board.program.modules.len(), 2);
        assert!(board.program.modules.iter().any(|m| m.name == "config"));
        assert!(
            board
                .program
                .modules
                .iter()
                .any(|m| m.name == "control.level_ctrl")
        );

        // Export back into a multi-file directory under workspace root
        app.files.name = "tank_out".to_owned();
        app.export_language(ExportLang::Micropython)
            .expect("export modular mpy");
        let export_dir = workspace.path().join("tank_out_export");
        assert!(export_dir.join("main.py").is_file());
        assert!(export_dir.join("config.py").is_file());
        assert!(export_dir.join("control/level_ctrl.py").is_file());
        assert!(export_dir.join("control/__init__.py").is_file());

        // Also export to C++, Rust, and IEC ST and re-import every exported output cleanly!
        app.files.name = "tank_cpp".to_owned();
        app.export_language(ExportLang::Cpp)
            .expect("export modular cpp");
        let cpp_dir = workspace.path().join("tank_cpp_export");
        assert!(cpp_dir.join("config.h").is_file());
        assert!(cpp_dir.join("control/level_ctrl.h").is_file());

        app.files.name = "tank_rust".to_owned();
        app.export_language(ExportLang::Rust)
            .expect("export modular rust");
        let rust_dir = workspace.path().join("tank_rust_export");
        assert!(rust_dir.join("src/main.rs").is_file());
        assert!(rust_dir.join("src/config.rs").is_file());
        assert!(rust_dir.join("src/control/level_ctrl.rs").is_file());

        app.files.name = "tank_st.st".to_owned();
        app.export_language(ExportLang::St)
            .expect("export modular st");
        let st_file = workspace.path().join("tank_st.st");
        assert!(st_file.is_file());

        // Re-import the exported C++ and Rust folders directly via `import_folder`
        app.files.name = "reimported_cpp.toml".to_owned();
        app.import_folder(&cpp_dir).expect("re-import cpp folder");
        let cpp_board = app
            .session
            .project()
            .expect("reimported cpp project")
            .boards
            .first()
            .expect("cpp board");
        assert_eq!(cpp_board.authoring_language, AuthoringLanguage::Cpp);
        assert_eq!(cpp_board.program.modules.len(), 2);

        app.files.name = "reimported_rust.toml".to_owned();
        app.import_folder(&rust_dir).expect("re-import rust folder");
        let rust_board = app
            .session
            .project()
            .expect("reimported rust project")
            .boards
            .first()
            .expect("rust board");
        assert_eq!(rust_board.authoring_language, AuthoringLanguage::Rust);
        assert_eq!(rust_board.program.modules.len(), 2);
    }
}
