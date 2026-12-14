//! Headless project files (`docs/ui/DESIGN.md` §7, `F1–F5`).
//!
//! F1–F5 are ratified. Browsing starts at configured workspace roots, defaulting to
//! `~/dendriForge/`. A project and its referenced libraries move as one bundle.
//! Templates come from `assets/templates/` and a hash lock. The last five saves
//! are kept in the platform data directory. Trash is `.dendri-trash/` inside the
//! workspace root. Writes use a sibling temporary, `sync_all`, then `rename`.

use dendri_ast::{
    Expr, ExprKind, LadderBoxKind, LadderCell, LadderCellKind, PouBody, Project, SfcChart, Stmt,
    StmtKind, TypeDecl,
};
use dendri_project::{
    load_project_path, open_project_revision, read_project_revision, save_project_atomic,
    to_toml_string,
};
use dendri_span::{Severity, SourceMap};
use dendri_validate::{MemoryProfileCatalog, ValidateOptions, validate_project};
use serde::{Deserialize, Serialize};
use std::fs::File;
use std::io::Write;
use std::path::{Component, Path, PathBuf};
use std::time::SystemTime;

const STATE_VERSION: u32 = 1;
const TRASH_VERSION: u32 = 1;
const TEMPLATE_LOCK_VERSION: u32 = 1;
const RECENT_LIMIT: usize = 32;
/// Ratified backup rotation (`F4`).
pub const BACKUP_KEEP: u32 = 5;
const TRASH_DIR_NAME: &str = ".dendri-trash";

/// Why a files operation stopped.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FilesError {
    Escape(String),
    Reserved(String),
    CaseCollision(String),
    Io(String),
    Project(String),
    Refused(String),
}

impl std::fmt::Display for FilesError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Escape(message)
            | Self::Reserved(message)
            | Self::CaseCollision(message)
            | Self::Io(message)
            | Self::Project(message)
            | Self::Refused(message) => f.write_str(message),
        }
    }
}

impl std::error::Error for FilesError {}

/// A project file inside a root.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectFile {
    pub path: PathBuf,
    pub relative: String,
}

/// One library or pack that belongs to a project bundle (`F2`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BundleMember {
    pub kind: BundleKind,
    pub name: String,
    pub relative: String,
}

/// Whether a bundle member is a library or a pack.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BundleKind {
    Library,
    Pack,
}

/// A hash-locked starter project under `assets/templates/` (`F3`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LockedTemplate {
    pub file: String,
    pub path: PathBuf,
    pub sha256: String,
}

/// Strict load plus validator diagnostics. Load failures are errors. Validator
/// findings are returned with the project so the UI can show them.
#[derive(Debug, Clone, PartialEq)]
pub struct Opened {
    pub project: Project,
    pub diagnostics: Vec<String>,
}

/// Length and modification time of one file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Fingerprint {
    pub len: u64,
    pub modified_ns: u128,
}

/// Validation, assumption, and `Foreign` counts for one project file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Badge {
    pub readable: bool,
    pub errors: u32,
    pub assumptions: u32,
    pub foreign_nodes: u32,
}

impl Badge {
    #[must_use]
    pub fn summary(self) -> String {
        if !self.readable {
            return "unreadable · assumptions 0 · foreign 0".to_owned();
        }
        let validation = if self.errors == 0 {
            "validation ok".to_owned()
        } else {
            format!("validation errors {}", self.errors)
        };
        format!(
            "{validation} · assumptions {} · foreign {}",
            self.assumptions, self.foreign_nodes
        )
    }
}

/// Recents and pins. This is the files preference file, separate from layout.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FilesState {
    pub version: u32,
    #[serde(default)]
    pub recents: Vec<String>,
    #[serde(default)]
    pub pinned: Vec<String>,
}

impl Default for FilesState {
    fn default() -> Self {
        Self {
            version: STATE_VERSION,
            recents: Vec::new(),
            pinned: Vec::new(),
        }
    }
}

/// One recoverable delete. The directory that holds these records is chosen by the caller.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct TrashRecord {
    version: u32,
    id: String,
    original: String,
}

/// A trashed project the caller can restore.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Trashed {
    pub id: String,
    pub original: String,
}

/// Outcome of one path-safety fuzz input.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FuzzReport {
    pub checked: u32,
    pub confined: u32,
    pub refused: u32,
    pub violations: Vec<String>,
}

/// Lexical confinement. `..` cannot climb out of `root`. No filesystem access.
pub fn lexical_confine(root: &Path, candidate: &Path) -> Result<PathBuf, FilesError> {
    if candidate.as_os_str().is_empty() {
        return Err(FilesError::Escape("empty path".to_owned()));
    }
    let rendered = candidate.to_string_lossy();
    if rendered.contains('\0') {
        return Err(FilesError::Escape("path contains a null byte".to_owned()));
    }
    let combined = if candidate.is_absolute() {
        candidate.to_path_buf()
    } else {
        root.join(candidate)
    };
    let root_parts: Vec<Component<'_>> = root.components().collect();
    if root_parts.is_empty() {
        return Err(FilesError::Escape("root is empty".to_owned()));
    }
    let mut stack: Vec<Component<'_>> = Vec::new();
    for component in combined.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                if stack.len() <= root_parts.len() {
                    return Err(FilesError::Escape(format!(
                        "{} leaves {}",
                        candidate.display(),
                        root.display()
                    )));
                }
                let _ = stack.pop();
            }
            Component::Prefix(_) | Component::RootDir | Component::Normal(_) => {
                if let Component::Normal(name) = component
                    && reserved_name(name)
                {
                    return Err(FilesError::Reserved(format!(
                        "{} is a reserved name",
                        name.to_string_lossy()
                    )));
                }
                stack.push(component);
            }
        }
    }
    if stack.len() < root_parts.len() {
        return Err(FilesError::Escape(format!(
            "{} leaves {}",
            candidate.display(),
            root.display()
        )));
    }
    for (index, part) in root_parts.iter().enumerate() {
        let Some(got) = stack.get(index) else {
            return Err(FilesError::Escape(format!(
                "{} leaves {}",
                candidate.display(),
                root.display()
            )));
        };
        if got != part {
            return Err(FilesError::Escape(format!(
                "{} leaves {}",
                candidate.display(),
                root.display()
            )));
        }
    }
    let mut out = PathBuf::new();
    for part in &stack {
        out.push(part.as_os_str());
    }
    Ok(out)
}

/// Canonicalize `candidate` and refuse symlinks or spellings that leave `root`.
pub fn confine(root: &Path, candidate: &Path) -> Result<PathBuf, FilesError> {
    let root = canonicalize_root(root)?;
    let lexical = lexical_confine(&root, candidate)?;
    if lexical.exists() {
        let canonical = std::fs::canonicalize(&lexical).map_err(|err| {
            FilesError::Io(format!(
                "could not canonicalize {}: {err}",
                lexical.display()
            ))
        })?;
        if !canonical.starts_with(&root) {
            return Err(FilesError::Escape(format!(
                "{} resolves outside {}",
                candidate.display(),
                root.display()
            )));
        }
        return Ok(canonical);
    }
    let Some(parent) = lexical.parent() else {
        return Err(FilesError::Escape("path has no parent".to_owned()));
    };
    let Some(name) = lexical.file_name() else {
        return Err(FilesError::Escape("path has no file name".to_owned()));
    };
    let parent = std::fs::canonicalize(parent).map_err(|err| {
        FilesError::Io(format!(
            "could not canonicalize {}: {err}",
            parent.display()
        ))
    })?;
    if !parent.starts_with(&root) {
        return Err(FilesError::Escape(format!(
            "{} resolves outside {}",
            candidate.display(),
            root.display()
        )));
    }
    if case_collision(&parent, name)? {
        return Err(FilesError::CaseCollision(format!(
            "{} collides with an existing name",
            name.to_string_lossy()
        )));
    }
    Ok(parent.join(name))
}

/// `write temp → sync → rename` beside `path`. The previous file is replaced only
/// by the rename.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), FilesError> {
    let Some(parent) = path.parent() else {
        return Err(FilesError::Io(format!("{} has no parent", path.display())));
    };
    if !parent.is_dir() {
        return Err(FilesError::Io(format!(
            "{} is not a directory",
            parent.display()
        )));
    }
    let Some(file_name) = path.file_name().and_then(|name| name.to_str()) else {
        return Err(FilesError::Io(format!(
            "{} has no portable file name",
            path.display()
        )));
    };
    let tmp_path = parent.join(format!(".{file_name}.tmp.{}", std::process::id()));
    let write_res = (|| -> std::io::Result<()> {
        let mut file = File::create(&tmp_path)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        Ok(())
    })();
    if let Err(err) = write_res {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(FilesError::Io(format!(
            "could not write {}: {err}",
            tmp_path.display()
        )));
    }
    if let Err(err) = std::fs::rename(&tmp_path, path) {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(FilesError::Io(format!(
            "could not rename {} onto {}: {err}",
            tmp_path.display(),
            path.display()
        )));
    }
    Ok(())
}

/// List `.toml` projects under `root`. Symlink directories are not entered.
pub fn list_projects(root: &Path) -> Result<Vec<ProjectFile>, FilesError> {
    let root = canonicalize_root(root)?;
    let mut found = Vec::new();
    walk_projects(&root, &root, 0, &mut found)?;
    found.sort_by(|left, right| left.relative.cmp(&right.relative));
    Ok(found)
}

/// Open one project with the strict loader and the validator.
pub fn open_project(root: &Path, path: &Path) -> Result<Opened, FilesError> {
    let root = canonicalize_root(root)?;
    let path = confine(&root, path)?;
    let mut sources = SourceMap::new();
    let (_file, project) = load_project_path(&path, &mut sources).map_err(project_error)?;
    let catalog = MemoryProfileCatalog::builtin_reference();
    let bag = validate_project(&project, &catalog, &ValidateOptions::default());
    let diagnostics = bag
        .all()
        .iter()
        .map(|diagnostic| diagnostic.render(Some(&sources)))
        .collect();
    Ok(Opened {
        project,
        diagnostics,
    })
}

/// Copy a template project into `dest`. `template_was_picked` records a native-dialog
/// choice (`F1`), which may sit outside the root. `dest` is always confined.
/// Hash-locked starters use [`new_from_locked_template`] instead of a compiled-in path.
pub fn new_from_template(
    root: &Path,
    template: &Path,
    dest: &Path,
    template_was_picked: bool,
) -> Result<(), FilesError> {
    let root = canonicalize_root(root)?;
    let template = if template_was_picked {
        std::fs::canonicalize(template).map_err(|err| {
            FilesError::Io(format!(
                "could not read template {}: {err}",
                template.display()
            ))
        })?
    } else {
        confine(&root, template)?
    };
    if !template.is_file() {
        return Err(FilesError::Refused(format!(
            "{} is not a template file",
            template.display()
        )));
    }
    let dest = confine_new(&root, dest)?;
    if dest.exists() {
        return Err(FilesError::Refused(format!(
            "{} already exists",
            dest.display()
        )));
    }
    let mut sources = SourceMap::new();
    let (_file, project) = load_project_path(&template, &mut sources).map_err(project_error)?;
    let catalog = MemoryProfileCatalog::builtin_reference();
    let bag = validate_project(&project, &catalog, &ValidateOptions::default());
    if bag.has_errors() {
        let message = bag
            .all()
            .iter()
            .filter(|diagnostic| diagnostic.severity == Severity::Error)
            .map(|diagnostic| diagnostic.render(Some(&sources)))
            .collect::<Vec<_>>()
            .join("\n");
        return Err(FilesError::Refused(message));
    }
    save_project_atomic(&dest, &project).map_err(project_error)
}

/// Copy a project to a new path. Library and pack references are rewritten or the copy is refused.
pub fn duplicate(root: &Path, from: &Path, to: &Path) -> Result<(), FilesError> {
    place(root, from, to, false)
}

/// Move or rename a project. The source remains if the new file cannot be written.
pub fn relocate(root: &Path, from: &Path, to: &Path) -> Result<(), FilesError> {
    place(root, from, to, true)
}

/// Move a project file into `trash_dir` and remember its original relative path.
/// Library bytes stay in place so a shared library is not removed with one project.
/// The product trash directory is [`trash_directory`].
pub fn delete_to_trash(root: &Path, trash_dir: &Path, path: &Path) -> Result<Trashed, FilesError> {
    let root = canonicalize_root(root)?;
    let trash_dir = canonicalize_root(trash_dir)?;
    let path = confine(&root, path)?;
    let relative = relative_to(&root, &path)?;
    let original = portable(&relative);
    let id = trash_id();
    let saved = trash_dir.join(format!("{id}.project.toml"));
    let record_path = trash_dir.join(format!("{id}.record.toml"));
    let bytes = std::fs::read(&path)
        .map_err(|err| FilesError::Io(format!("could not read {}: {err}", path.display())))?;
    write_atomic(&saved, &bytes)?;
    let record = TrashRecord {
        version: TRASH_VERSION,
        id: id.clone(),
        original: original.clone(),
    };
    let text = toml::to_string_pretty(&record)
        .map_err(|err| FilesError::Io(format!("could not encode the trash record: {err}")))?;
    if let Err(err) = write_atomic(&record_path, text.as_bytes()) {
        let _ = std::fs::remove_file(&saved);
        return Err(err);
    }
    if let Err(err) = std::fs::remove_file(&path) {
        return Err(FilesError::Io(format!(
            "trashed {} but the original remains: {err}",
            path.display()
        )));
    }
    Ok(Trashed { id, original })
}

/// Put a trashed project back. Refuses when the original path is occupied.
pub fn restore(root: &Path, trash_dir: &Path, id: &str) -> Result<PathBuf, FilesError> {
    if id.is_empty()
        || id.contains('/')
        || id.contains('\\')
        || reserved_name(std::ffi::OsStr::new(id))
    {
        return Err(FilesError::Refused(format!(
            "trash id `{id}` is not usable"
        )));
    }
    let root = canonicalize_root(root)?;
    let trash_dir = canonicalize_root(trash_dir)?;
    let record_path = trash_dir.join(format!("{id}.record.toml"));
    let saved = trash_dir.join(format!("{id}.project.toml"));
    let text = std::fs::read_to_string(&record_path).map_err(|err| {
        FilesError::Io(format!("could not read {}: {err}", record_path.display()))
    })?;
    let record: TrashRecord = toml::from_str(&text)
        .map_err(|err| FilesError::Refused(format!("trash record `{id}` is invalid: {err}")))?;
    if record.version != TRASH_VERSION || record.id != id {
        return Err(FilesError::Refused(format!(
            "trash record `{id}` does not match"
        )));
    }
    let dest = confine(&root, Path::new(&record.original))?;
    if dest.exists() {
        return Err(FilesError::Refused(format!(
            "{} already exists",
            dest.display()
        )));
    }
    let bytes = std::fs::read(&saved)
        .map_err(|err| FilesError::Io(format!("could not read {}: {err}", saved.display())))?;
    write_atomic(&dest, &bytes)?;
    if let Err(err) = std::fs::remove_file(&saved) {
        return Err(FilesError::Io(format!(
            "restored {} but the trash copy remains: {err}",
            dest.display()
        )));
    }
    if let Err(err) = std::fs::remove_file(&record_path) {
        return Err(FilesError::Io(format!(
            "restored {} but the trash record remains: {err}",
            dest.display()
        )));
    }
    Ok(dest)
}

/// Records currently stored in `trash_dir`.
pub fn list_trash(trash_dir: &Path) -> Result<Vec<Trashed>, FilesError> {
    let trash_dir = canonicalize_root(trash_dir)?;
    let entries = std::fs::read_dir(&trash_dir)
        .map_err(|err| FilesError::Io(format!("could not read {}: {err}", trash_dir.display())))?;
    let mut found = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|err| FilesError::Io(err.to_string()))?;
        let name = entry.file_name();
        let Some(text) = name.to_str() else {
            continue;
        };
        let Some(id) = text.strip_suffix(".record.toml") else {
            continue;
        };
        let record_path = entry.path();
        let body = std::fs::read_to_string(&record_path).map_err(|err| {
            FilesError::Io(format!("could not read {}: {err}", record_path.display()))
        })?;
        let record: TrashRecord = toml::from_str(&body)
            .map_err(|err| FilesError::Refused(format!("trash record `{id}` is invalid: {err}")))?;
        found.push(Trashed {
            id: record.id,
            original: record.original,
        });
    }
    found.sort_by(|left, right| left.id.cmp(&right.id));
    Ok(found)
}

/// File length and modification time.
pub fn fingerprint(path: &Path) -> Result<Fingerprint, FilesError> {
    let meta = std::fs::metadata(path)
        .map_err(|err| FilesError::Io(format!("could not stat {}: {err}", path.display())))?;
    let modified_ns = meta
        .modified()
        .ok()
        .and_then(|time| time.duration_since(SystemTime::UNIX_EPOCH).ok())
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    Ok(Fingerprint {
        len: meta.len(),
        modified_ns,
    })
}

/// Badge counts. Safe to call off the UI thread.
pub fn badge(path: &Path) -> Badge {
    let mut sources = SourceMap::new();
    let Ok((_file, project)) = load_project_path(path, &mut sources) else {
        return Badge {
            readable: false,
            errors: 1,
            assumptions: 0,
            foreign_nodes: 0,
        };
    };
    let catalog = MemoryProfileCatalog::builtin_reference();
    let bag = validate_project(&project, &catalog, &ValidateOptions::default());
    let errors = u32::try_from(bag.count_by_severity(Severity::Error)).unwrap_or(u32::MAX);
    Badge {
        readable: true,
        errors,
        assumptions: assumption_count(&project),
        foreign_nodes: foreign_count(&project),
    }
}

/// Load the files preference document.
pub fn load_state(path: &Path) -> Result<FilesState, FilesError> {
    let text = std::fs::read_to_string(path)
        .map_err(|err| FilesError::Io(format!("could not read {}: {err}", path.display())))?;
    let state: FilesState = toml::from_str(&text)
        .map_err(|err| FilesError::Refused(format!("files preferences are invalid: {err}")))?;
    if state.version != STATE_VERSION {
        return Err(FilesError::Refused(format!(
            "files preferences version {} is not {STATE_VERSION}",
            state.version
        )));
    }
    Ok(state)
}

/// Store the files preference document atomically.
pub fn save_state(path: &Path, state: &FilesState) -> Result<(), FilesError> {
    if state.version != STATE_VERSION {
        return Err(FilesError::Refused(format!(
            "files preferences version {} is not {STATE_VERSION}",
            state.version
        )));
    }
    let text = toml::to_string_pretty(state)
        .map_err(|err| FilesError::Io(format!("could not encode files preferences: {err}")))?;
    write_atomic(path, text.as_bytes())
}

/// Remember `path` at the front of recents.
pub fn note_recent(state: &mut FilesState, path: &str) {
    state.recents.retain(|item| item != path);
    state.recents.insert(0, path.to_owned());
    if state.recents.len() > RECENT_LIMIT {
        state.recents.truncate(RECENT_LIMIT);
    }
}

/// Pin or unpin `path`.
pub fn toggle_pin(state: &mut FilesState, path: &str) -> bool {
    if let Some(index) = state.pinned.iter().position(|item| item == path) {
        state.pinned.remove(index);
        false
    } else {
        state.pinned.push(path.to_owned());
        true
    }
}

#[must_use]
pub fn is_pinned(state: &FilesState, path: &str) -> bool {
    state.pinned.iter().any(|item| item == path)
}

/// Run confinement over `data`. Accepted paths must stay inside a fresh temporary root.
pub fn fuzz_paths(data: &[u8]) -> FuzzReport {
    let mut report = FuzzReport {
        checked: 0,
        confined: 0,
        refused: 0,
        violations: Vec::new(),
    };
    let lexical_root = PathBuf::from("/dendri-files-root");
    let scratch = std::env::temp_dir().join(format!("dendri-files-fuzz-{}", std::process::id()));
    let outside =
        std::env::temp_dir().join(format!("dendri-files-fuzz-out-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&scratch);
    let _ = std::fs::remove_dir_all(&outside);
    if std::fs::create_dir_all(&scratch).is_err() || std::fs::create_dir_all(&outside).is_err() {
        report
            .violations
            .push("could not create the fuzz root".to_owned());
        return report;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::symlink;
        if symlink(&outside, scratch.join("escape-link")).is_ok() {
            report.checked = report.checked.saturating_add(1);
            match confine(&scratch, Path::new("escape-link")) {
                Ok(path) => {
                    report.confined = report.confined.saturating_add(1);
                    report
                        .violations
                        .push(format!("symlink {} was accepted", path.display()));
                }
                Err(_) => report.refused = report.refused.saturating_add(1),
            }
        }
    }
    for chunk in split_on_nul(data) {
        report.checked = report.checked.saturating_add(1);
        let text = String::from_utf8_lossy(&chunk);
        let candidate = PathBuf::from(text.as_ref());
        if let Ok(path) = lexical_confine(&lexical_root, &candidate)
            && !path.starts_with(&lexical_root)
        {
            report.violations.push(format!(
                "lexical path {} left /dendri-files-root",
                path.display()
            ));
        }
        match confine(&scratch, &candidate) {
            Ok(path) => {
                report.confined = report.confined.saturating_add(1);
                match std::fs::canonicalize(&scratch) {
                    Ok(root) if path.starts_with(&root) => {}
                    Ok(root) => report.violations.push(format!(
                        "{} left {}",
                        path.display(),
                        root.display()
                    )),
                    Err(err) => report
                        .violations
                        .push(format!("fuzz root disappeared: {err}")),
                }
            }
            Err(_) => report.refused = report.refused.saturating_add(1),
        }
    }
    let _ = std::fs::remove_dir_all(&scratch);
    let _ = std::fs::remove_dir_all(&outside);
    report
}

/// Filesystem boundaries used by the bundle transaction.
#[derive(Clone, Copy, PartialEq, Eq)]
enum BundleStep {
    StageDirectory,
    CopyMember,
    PublishBundle,
    PublishProject,
    RemoveSource,
}

fn place(root: &Path, from: &Path, to: &Path, remove_source: bool) -> Result<(), FilesError> {
    place_with(root, from, to, remove_source, |_| Ok(()))
}

fn place_with(
    root: &Path,
    from: &Path,
    to: &Path,
    remove_source: bool,
    mut checkpoint: impl FnMut(BundleStep) -> Result<(), FilesError>,
) -> Result<(), FilesError> {
    let root = canonicalize_root(root)?;
    let from = confine(&root, from)?;
    if lexical_confine(&root, to)? == from {
        return Ok(());
    }
    let to = confine_new(&root, to)?;
    let parent = to.parent().unwrap_or(&root);
    let mut sources = SourceMap::new();
    let (_file, mut project, revision) =
        open_project_revision(&from, &mut sources).map_err(project_error)?;
    let old_base = from.parent().unwrap_or(root.as_path());
    let planned = plan_bundle(&project, old_base, &to, &root)?;
    apply_bundle_paths(&mut project, &planned);
    let text = to_toml_string(&project).map_err(project_error)?;
    let mut manifest = tempfile::Builder::new()
        .prefix(".dendri-project-")
        .tempfile_in(parent)
        .map_err(|error| bundle_io(parent, error))?;
    manifest
        .write_all(text.as_bytes())
        .map_err(|error| bundle_io(manifest.path(), error))?;
    manifest
        .as_file()
        .sync_all()
        .map_err(|error| bundle_io(manifest.path(), error))?;

    publish_bundle(parent, &planned, &mut checkpoint)?;
    checkpoint(BundleStep::PublishProject)?;
    manifest
        .persist_noclobber(&to)
        .map_err(|error| bundle_io(&to, error.error))?;
    sync_directory(parent)?;
    if remove_source {
        checkpoint(BundleStep::RemoveSource)?;
        if read_project_revision(&from)
            .map_err(project_error)?
            .as_ref()
            != Some(&revision)
        {
            return Err(FilesError::Refused(format!(
                "wrote {} and kept {} because the source changed",
                to.display(),
                from.display()
            )));
        }
        if let Err(err) = std::fs::remove_file(&from) {
            return Err(FilesError::Io(format!(
                "wrote {} but the original remains: {err}",
                to.display()
            )));
        }
        sync_directory(old_base)?;
        for item in &planned {
            if item.source != item.dest
                && same_file_contents(&item.source, &item.dest).unwrap_or(false)
                && !referenced_elsewhere(&root, &item.source, &to)
            {
                let _ = std::fs::remove_file(&item.source);
            }
        }
    }
    Ok(())
}

fn publish_bundle(
    parent: &Path,
    planned: &[PlannedMember],
    checkpoint: &mut impl FnMut(BundleStep) -> Result<(), FilesError>,
) -> Result<(), FilesError> {
    let Some(destination) = planned.first().and_then(|member| member.dest.parent()) else {
        return Ok(());
    };

    // A previous attempt can leave a complete bundle if it stopped before publishing the TOML.
    match std::fs::symlink_metadata(destination) {
        Ok(meta) if meta.is_dir() => {
            for member in planned {
                let meta = std::fs::symlink_metadata(&member.dest)
                    .map_err(|error| bundle_io(&member.dest, error))?;
                if !meta.is_file() || !same_file_contents(&member.source, &member.dest)? {
                    return Err(FilesError::Refused(format!(
                        "existing bundle has different content at {}",
                        member.dest.display()
                    )));
                }
            }
            return sync_directory(parent);
        }
        Ok(_) => {
            return Err(FilesError::Refused(format!(
                "{} is not a bundle directory",
                destination.display()
            )));
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => return Err(bundle_io(destination, error)),
    }

    checkpoint(BundleStep::StageDirectory)?;
    let stage = tempfile::Builder::new()
        .prefix(".dendri-bundle-")
        .tempdir_in(parent)
        .map_err(|error| bundle_io(parent, error))?;
    let payload = stage.path().join("payload");
    std::fs::create_dir(&payload).map_err(|error| bundle_io(&payload, error))?;
    for member in planned {
        checkpoint(BundleStep::CopyMember)?;
        let name = member.dest.file_name().ok_or_else(|| {
            FilesError::Refused(format!("{} has no file name", member.dest.display()))
        })?;
        let staged = payload.join(name);
        std::fs::copy(&member.source, &staged).map_err(|error| bundle_io(&member.source, error))?;
        File::open(&staged)
            .and_then(|file| file.sync_all())
            .map_err(|error| bundle_io(&staged, error))?;
    }
    sync_directory(&payload)?;
    checkpoint(BundleStep::PublishBundle)?;
    std::fs::rename(&payload, destination).map_err(|error| bundle_io(destination, error))?;
    sync_directory(parent)
}

fn same_file_contents(a: &Path, b: &Path) -> Result<bool, FilesError> {
    use std::io::BufRead;
    let a_file = File::open(a).map_err(|error| bundle_io(a, error))?;
    let b_file = File::open(b).map_err(|error| bundle_io(b, error))?;
    let mut a_reader = std::io::BufReader::new(a_file);
    let mut b_reader = std::io::BufReader::new(b_file);
    loop {
        let a_bytes = a_reader.fill_buf().map_err(|error| bundle_io(a, error))?;
        let b_bytes = b_reader.fill_buf().map_err(|error| bundle_io(b, error))?;
        let count = a_bytes.len().min(b_bytes.len());
        if count == 0 {
            return Ok(a_bytes.is_empty() && b_bytes.is_empty());
        }
        if a_bytes.get(..count) != b_bytes.get(..count) {
            return Ok(false);
        }
        a_reader.consume(count);
        b_reader.consume(count);
    }
}

fn bundle_io(path: &Path, error: std::io::Error) -> FilesError {
    FilesError::Io(format!("bundle IO at {}: {error}", path.display()))
}

#[cfg(unix)]
fn sync_directory(path: &Path) -> Result<(), FilesError> {
    File::open(path)
        .and_then(|dir| dir.sync_all())
        .map_err(|error| bundle_io(path, error))
}

#[cfg(not(unix))]
fn sync_directory(_path: &Path) -> Result<(), FilesError> {
    // The portable file APIs do not expose directory handles on these targets.
    Ok(())
}

struct PlannedMember {
    source: PathBuf,
    dest: PathBuf,
    stored: String,
    library: bool,
    index: usize,
}

fn plan_bundle(
    project: &Project,
    old_base: &Path,
    dest_project: &Path,
    root: &Path,
) -> Result<Vec<PlannedMember>, FilesError> {
    let new_base = dest_project.parent().unwrap_or(root);
    let stem = dest_project
        .file_stem()
        .and_then(|name| name.to_str())
        .ok_or_else(|| FilesError::Refused("the project file has no name".to_owned()))?;
    let bundle_dir = new_base.join(format!("{stem}.bundle"));
    lexical_confine(root, &bundle_dir)?;
    let mut used = std::collections::BTreeSet::new();
    let mut planned = Vec::new();
    for (index, library) in project.libraries.iter().enumerate() {
        planned.push(plan_member(
            root,
            old_base,
            &bundle_dir,
            MemberRef {
                stored: &library.path,
                name: &library.name,
                library: true,
                index,
            },
            &mut used,
        )?);
    }
    for (index, pack) in project.packs.iter().enumerate() {
        planned.push(plan_member(
            root,
            old_base,
            &bundle_dir,
            MemberRef {
                stored: &pack.path,
                name: &pack.id,
                library: false,
                index,
            },
            &mut used,
        )?);
    }
    Ok(planned)
}

struct MemberRef<'a> {
    stored: &'a str,
    name: &'a str,
    library: bool,
    index: usize,
}

fn plan_member(
    root: &Path,
    old_base: &Path,
    bundle_dir: &Path,
    member: MemberRef<'_>,
    used: &mut std::collections::BTreeSet<String>,
) -> Result<PlannedMember, FilesError> {
    let source = confine(root, &resolve_stored(root, old_base, member.stored)?)?;
    if !source.is_file() {
        return Err(FilesError::Refused(format!(
            "bundle member `{}` is not a file inside the workspace",
            member.stored
        )));
    }
    let base_name = source
        .file_name()
        .and_then(|file| file.to_str())
        .ok_or_else(|| FilesError::Refused(format!("`{}` has no file name", member.stored)))?;
    let mut file_name = base_name.to_owned();
    if !used.insert(file_name.clone()) {
        file_name = format!("{}-{base_name}", member.name);
        if !used.insert(file_name.clone()) {
            return Err(FilesError::Refused(format!(
                "bundle member `{}` collides with another file",
                member.name
            )));
        }
    }
    let dest = bundle_dir.join(&file_name);
    lexical_confine(root, &dest)?;
    let new_base = bundle_dir.parent().unwrap_or(root);
    let relative = relative_to(new_base, &dest)?;
    Ok(PlannedMember {
        source,
        dest,
        stored: portable(&relative),
        library: member.library,
        index: member.index,
    })
}

fn resolve_stored(root: &Path, old_base: &Path, stored: &str) -> Result<PathBuf, FilesError> {
    let stored_path = Path::new(stored);
    let joined = if stored_path.is_absolute() {
        stored_path.to_path_buf()
    } else {
        old_base.join(stored_path)
    };
    lexical_confine(root, &joined)
}

fn apply_bundle_paths(project: &mut Project, planned: &[PlannedMember]) {
    for item in planned {
        if item.library {
            if let Some(library) = project.libraries.get_mut(item.index) {
                library.path = item.stored.clone();
            }
        } else if let Some(pack) = project.packs.get_mut(item.index) {
            pack.path = item.stored.clone();
        }
    }
}

fn referenced_elsewhere(root: &Path, source: &Path, except: &Path) -> bool {
    let Ok(projects) = list_projects(root) else {
        return true;
    };
    for project in projects {
        if project.path == except {
            continue;
        }
        let mut sources = SourceMap::new();
        let Ok((_file, loaded)) = load_project_path(&project.path, &mut sources) else {
            continue;
        };
        let Some(base) = project.path.parent() else {
            continue;
        };
        for library in &loaded.libraries {
            if resolve_stored(root, base, &library.path).ok().as_deref() == Some(source) {
                return true;
            }
        }
        for pack in &loaded.packs {
            if resolve_stored(root, base, &pack.path).ok().as_deref() == Some(source) {
                return true;
            }
        }
    }
    false
}

fn relative_to(base: &Path, target: &Path) -> Result<PathBuf, FilesError> {
    let base_parts: Vec<Component<'_>> = base.components().collect();
    let target_parts: Vec<Component<'_>> = target.components().collect();
    let mut shared = 0usize;
    for (left, right) in base_parts.iter().zip(target_parts.iter()) {
        if left != right {
            break;
        }
        shared = shared.saturating_add(1);
    }
    let mut relative = PathBuf::new();
    let ups = base_parts.len().saturating_sub(shared);
    for _ in 0..ups {
        relative.push("..");
    }
    for (index, part) in target_parts.iter().enumerate() {
        if index < shared {
            continue;
        }
        match part {
            Component::Normal(name) => relative.push(name),
            Component::ParentDir => relative.push(".."),
            Component::CurDir | Component::RootDir | Component::Prefix(_) => {}
        }
    }
    if relative.as_os_str().is_empty() {
        relative.push(".");
    }
    Ok(relative)
}

fn portable(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

fn walk_projects(
    root: &Path,
    dir: &Path,
    depth: u32,
    found: &mut Vec<ProjectFile>,
) -> Result<(), FilesError> {
    if depth > 8 {
        return Ok(());
    }
    let entries = std::fs::read_dir(dir)
        .map_err(|err| FilesError::Io(format!("could not read {}: {err}", dir.display())))?;
    for entry in entries {
        let entry = entry.map_err(|err| FilesError::Io(err.to_string()))?;
        let file_type = entry
            .file_type()
            .map_err(|err| FilesError::Io(err.to_string()))?;
        if file_type.is_symlink() {
            continue;
        }
        let path = entry.path();
        let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        if name.starts_with('.') {
            continue;
        }
        if file_type.is_dir() {
            walk_projects(root, &path, depth.saturating_add(1), found)?;
            continue;
        }
        if !file_type.is_file() || !name.ends_with(".toml") {
            continue;
        }
        let Ok(confined) = confine(root, &path) else {
            continue;
        };
        let relative = relative_to(root, &confined).map(|path| portable(&path))?;
        found.push(ProjectFile {
            path: confined,
            relative,
        });
    }
    Ok(())
}

fn confine_new(root: &Path, candidate: &Path) -> Result<PathBuf, FilesError> {
    let lexical = lexical_confine(root, candidate)?;
    if lexical.exists() {
        return Err(FilesError::Refused(format!(
            "{} already exists",
            lexical.display()
        )));
    }
    let Some(parent) = lexical.parent() else {
        return Err(FilesError::Escape("path has no parent".to_owned()));
    };
    let Some(name) = lexical.file_name() else {
        return Err(FilesError::Escape("path has no file name".to_owned()));
    };
    let parent = std::fs::canonicalize(parent).map_err(|err| {
        FilesError::Io(format!(
            "could not canonicalize {}: {err}",
            parent.display()
        ))
    })?;
    if !parent.starts_with(root) {
        return Err(FilesError::Escape(format!(
            "{} resolves outside {}",
            candidate.display(),
            root.display()
        )));
    }
    if case_collision(&parent, name)? {
        return Err(FilesError::CaseCollision(format!(
            "{} collides with an existing name",
            name.to_string_lossy()
        )));
    }
    Ok(parent.join(name))
}

fn canonicalize_root(root: &Path) -> Result<PathBuf, FilesError> {
    std::fs::canonicalize(root)
        .map_err(|err| FilesError::Io(format!("could not canonicalize {}: {err}", root.display())))
}

fn case_collision(parent: &Path, name: &std::ffi::OsStr) -> Result<bool, FilesError> {
    let wanted = name.to_string_lossy();
    let entries = std::fs::read_dir(parent)
        .map_err(|err| FilesError::Io(format!("could not read {}: {err}", parent.display())))?;
    for entry in entries {
        let entry = entry.map_err(|err| FilesError::Io(err.to_string()))?;
        let existing = entry.file_name();
        let existing_text = existing.to_string_lossy();
        if existing_text.eq_ignore_ascii_case(&wanted) && existing_text.as_ref() != wanted.as_ref()
        {
            return Ok(true);
        }
    }
    Ok(false)
}

fn reserved_name(name: &std::ffi::OsStr) -> bool {
    let text = name.to_string_lossy();
    let Some(stem) = text.split(['.', ' ']).next() else {
        return false;
    };
    let stem = stem.trim_end_matches(['.', ' ']);
    let upper = stem.to_ascii_uppercase();
    matches!(
        upper.as_str(),
        "CON"
            | "PRN"
            | "AUX"
            | "NUL"
            | "COM1"
            | "COM2"
            | "COM3"
            | "COM4"
            | "COM5"
            | "COM6"
            | "COM7"
            | "COM8"
            | "COM9"
            | "LPT1"
            | "LPT2"
            | "LPT3"
            | "LPT4"
            | "LPT5"
            | "LPT6"
            | "LPT7"
            | "LPT8"
            | "LPT9"
    )
}

fn trash_id() -> String {
    let millis = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map(|duration| duration.as_millis())
        .unwrap_or(0);
    format!("t{millis}{}", std::process::id())
}

fn project_error(err: dendri_project::ProjectError) -> FilesError {
    FilesError::Project(err.to_string())
}

fn assumption_count(project: &Project) -> u32 {
    let mut count = 0u32;
    for board in &project.boards {
        count = count.saturating_add(u32::try_from(board.assumptions.len()).unwrap_or(u32::MAX));
    }
    count
}

fn foreign_count(project: &Project) -> u32 {
    let mut count = 0u32;
    for board in &project.boards {
        count = count.saturating_add(foreign_in_program(&board.program));
    }
    count
}

fn foreign_in_program(program: &dendri_ast::BoardProgram) -> u32 {
    let mut count = 0u32;
    for decl in &program.types {
        count = count.saturating_add(foreign_in_type(decl));
    }
    for decl in &program.data {
        if let Some(initial) = &decl.initial {
            count = count.saturating_add(foreign_in_expr(initial));
        }
    }
    for module in &program.modules {
        for decl in &module.types {
            count = count.saturating_add(foreign_in_type(decl));
        }
        for decl in &module.data {
            if let Some(initial) = &decl.initial {
                count = count.saturating_add(foreign_in_expr(initial));
            }
        }
        for pou in &module.pous {
            count = count.saturating_add(foreign_in_pou(pou));
        }
    }
    for pou in &program.pous {
        count = count.saturating_add(foreign_in_pou(pou));
    }
    count
}

fn foreign_in_type(decl: &TypeDecl) -> u32 {
    match decl {
        TypeDecl::Struct { .. }
        | TypeDecl::Enum { .. }
        | TypeDecl::Interface { .. }
        | TypeDecl::Extends { .. }
        | TypeDecl::Implements { .. } => 0,
        TypeDecl::Foreign { .. } => 1,
    }
}

fn foreign_in_pou(pou: &dendri_ast::Pou) -> u32 {
    let mut count = 0u32;
    for decl in &pou.locals {
        if let Some(initial) = &decl.initial {
            count = count.saturating_add(foreign_in_expr(initial));
        }
    }
    match &pou.body {
        PouBody::Statements(statements) => {
            for statement in statements {
                count = count.saturating_add(foreign_in_stmt(statement));
            }
        }
        PouBody::Network(network) => {
            for rung in &network.rungs {
                count = count.saturating_add(foreign_in_cells(&rung.cells));
            }
        }
        PouBody::Chart(chart) => count = count.saturating_add(foreign_in_chart(chart)),
    }
    count
}

fn foreign_in_chart(chart: &SfcChart) -> u32 {
    let mut count = 0u32;
    for step in &chart.steps {
        for action in &step.actions {
            if let Some(duration) = &action.duration {
                count = count.saturating_add(foreign_in_expr(duration));
            }
            for statement in &action.body {
                count = count.saturating_add(foreign_in_stmt(statement));
            }
        }
    }
    for transition in &chart.transitions {
        count = count.saturating_add(foreign_in_expr(&transition.receptivity));
    }
    count
}

fn foreign_in_cells(cells: &[LadderCell]) -> u32 {
    let mut count = 0u32;
    for cell in cells {
        match &cell.kind {
            LadderCellKind::Empty | LadderCellKind::Wire => {}
            LadderCellKind::Contact { .. } | LadderCellKind::Coil { .. } => {}
            LadderCellKind::ParallelOr { branches } => {
                for branch in branches {
                    count = count.saturating_add(foreign_in_cells(branch));
                }
            }
            LadderCellKind::Box(kind) => count = count.saturating_add(foreign_in_box(kind)),
        }
    }
    count
}

fn foreign_in_box(kind: &LadderBoxKind) -> u32 {
    match kind {
        LadderBoxKind::Foreign { .. } => 1,
        LadderBoxKind::Fb { inputs, .. } => {
            let mut count = 0u32;
            for (_name, expr) in inputs {
                count = count.saturating_add(foreign_in_expr(expr));
            }
            count
        }
        LadderBoxKind::Compare { left, right, .. } => {
            foreign_in_expr(left).saturating_add(foreign_in_expr(right))
        }
        LadderBoxKind::Call { args, .. } => {
            let mut count = 0u32;
            for (_name, expr) in args {
                count = count.saturating_add(foreign_in_expr(expr));
            }
            count
        }
    }
}

fn foreign_in_stmt(statement: &Stmt) -> u32 {
    match &statement.kind {
        StmtKind::Assign { value, .. } => foreign_in_expr(value),
        StmtKind::Call { args, .. } | StmtKind::MethodCall { args, .. } => {
            let mut count = 0u32;
            for arg in args {
                count = count.saturating_add(foreign_in_expr(&arg.value));
            }
            count
        }
        StmtKind::FbInvoke { inputs, .. } => {
            let mut count = 0u32;
            for (_name, expr) in inputs {
                count = count.saturating_add(foreign_in_expr(expr));
            }
            count
        }
        StmtKind::If {
            condition,
            then_body,
            elif_arms,
            else_body,
        } => {
            let mut count = foreign_in_expr(condition);
            for statement in then_body.iter().chain(else_body.iter()) {
                count = count.saturating_add(foreign_in_stmt(statement));
            }
            for arm in elif_arms {
                count = count.saturating_add(foreign_in_expr(&arm.condition));
                for statement in &arm.body {
                    count = count.saturating_add(foreign_in_stmt(statement));
                }
            }
            count
        }
        StmtKind::Switch {
            scrutinee,
            cases,
            default,
        } => {
            let mut count = foreign_in_expr(scrutinee);
            for case in cases {
                for pattern in &case.patterns {
                    count = count.saturating_add(foreign_in_pattern(pattern));
                }
                for statement in &case.body {
                    count = count.saturating_add(foreign_in_stmt(statement));
                }
            }
            if let Some(body) = default {
                for statement in body {
                    count = count.saturating_add(foreign_in_stmt(statement));
                }
            }
            count
        }
        StmtKind::While { condition, body } => {
            let mut count = foreign_in_expr(condition);
            for statement in body {
                count = count.saturating_add(foreign_in_stmt(statement));
            }
            count
        }
        StmtKind::For {
            from,
            to,
            step,
            body,
            ..
        } => {
            let mut count = foreign_in_expr(from)
                .saturating_add(foreign_in_expr(to))
                .saturating_add(foreign_in_expr(step));
            for statement in body {
                count = count.saturating_add(foreign_in_stmt(statement));
            }
            count
        }
        StmtKind::Break | StmtKind::Continue => 0,
        StmtKind::Return { value } => value.as_ref().map(foreign_in_expr).unwrap_or(0),
        StmtKind::Wait { duration } => foreign_in_expr(duration),
        StmtKind::Foreign { .. } => 1,
    }
}

fn foreign_in_pattern(pattern: &dendri_ast::CasePattern) -> u32 {
    match pattern {
        dendri_ast::CasePattern::Value(expr) => foreign_in_expr(expr),
        dendri_ast::CasePattern::Range { start, end } => {
            foreign_in_expr(start).saturating_add(foreign_in_expr(end))
        }
    }
}

fn foreign_in_expr(expr: &Expr) -> u32 {
    match &expr.kind {
        ExprKind::Literal(_) | ExprKind::Ident(_) => 0,
        ExprKind::Index { base, index } => {
            foreign_in_expr(base).saturating_add(foreign_in_expr(index))
        }
        ExprKind::Field { base, .. } => foreign_in_expr(base),
        ExprKind::Call { args, .. } => {
            let mut count = 0u32;
            for arg in args {
                count = count.saturating_add(foreign_in_expr(&arg.value));
            }
            count
        }
        ExprKind::MethodCall { receiver, args, .. } => {
            let mut count = foreign_in_expr(receiver);
            for arg in args {
                count = count.saturating_add(foreign_in_expr(&arg.value));
            }
            count
        }
        ExprKind::Unary { operand, .. } => foreign_in_expr(operand),
        ExprKind::Binary { left, right, .. } => {
            foreign_in_expr(left).saturating_add(foreign_in_expr(right))
        }
        ExprKind::Foreign { .. } => 1,
    }
}

fn split_on_nul(data: &[u8]) -> Vec<Vec<u8>> {
    let mut chunks = Vec::new();
    let mut current = Vec::new();
    for byte in data {
        if *byte == 0 {
            chunks.push(std::mem::take(&mut current));
        } else if current.len() < 4096 {
            current.push(*byte);
        }
    }
    chunks.push(current);
    chunks
}

/// Default browsable directory (`F1`): `dendriForge` under the user's home.
pub fn default_workspace_root() -> Result<PathBuf, FilesError> {
    let home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE"));
    let Some(home) = home else {
        return Err(FilesError::Io(
            "the home directory is unavailable".to_owned(),
        ));
    };
    Ok(PathBuf::from(home).join("dendriForge"))
}

/// Create `path` when it is missing and return its canonical form.
pub fn ensure_directory(path: &Path) -> Result<PathBuf, FilesError> {
    std::fs::create_dir_all(path)
        .map_err(|err| FilesError::Io(format!("could not create {}: {err}", path.display())))?;
    canonicalize_root(path)
}

/// `.dendri-trash/` inside a workspace root (`F5`).
pub fn trash_directory(root: &Path) -> Result<PathBuf, FilesError> {
    let root = canonicalize_root(root)?;
    let trash = root.join(TRASH_DIR_NAME);
    std::fs::create_dir_all(&trash)
        .map_err(|err| FilesError::Io(format!("could not create {}: {err}", trash.display())))?;
    let canonical = std::fs::canonicalize(&trash).map_err(|err| {
        FilesError::Io(format!("could not canonicalize {}: {err}", trash.display()))
    })?;
    if !canonical.starts_with(&root) {
        return Err(FilesError::Escape(format!(
            "trash directory {} leaves {}",
            canonical.display(),
            root.display()
        )));
    }
    Ok(canonical)
}

/// Delete a project into the workspace `.dendri-trash/` directory.
pub fn delete_project(root: &Path, path: &Path) -> Result<Trashed, FilesError> {
    let trash = trash_directory(root)?;
    delete_to_trash(root, &trash, path)
}

/// Libraries and packs referenced by one project, for the bundle list (`F2`).
pub fn bundle_members(root: &Path, path: &Path) -> Result<Vec<BundleMember>, FilesError> {
    let root = canonicalize_root(root)?;
    let path = confine(&root, path)?;
    let mut sources = SourceMap::new();
    let (_file, project) = load_project_path(&path, &mut sources).map_err(project_error)?;
    let mut members = Vec::new();
    for library in &project.libraries {
        members.push(BundleMember {
            kind: BundleKind::Library,
            name: library.name.clone(),
            relative: library.path.clone(),
        });
    }
    for pack in &project.packs {
        members.push(BundleMember {
            kind: BundleKind::Pack,
            name: pack.id.clone(),
            relative: pack.path.clone(),
        });
    }
    Ok(members)
}

/// Keep the newest `keep` copies of a project in `data_dir/backups`, never beside the project (`F4`).
pub fn record_backup(
    data_dir: &Path,
    project_key: &str,
    bytes: &[u8],
    keep: u32,
) -> Result<PathBuf, FilesError> {
    let keep = keep.clamp(1, BACKUP_KEEP);
    let folder = data_dir
        .join("backups")
        .join(sha256_hex(project_key.as_bytes()));
    std::fs::create_dir_all(&folder)
        .map_err(|err| FilesError::Io(format!("could not create {}: {err}", folder.display())))?;
    let mut numbers = Vec::new();
    let entries = std::fs::read_dir(&folder)
        .map_err(|err| FilesError::Io(format!("could not read {}: {err}", folder.display())))?;
    for entry in entries {
        let entry = entry.map_err(|err| FilesError::Io(err.to_string()))?;
        let Some(text) = entry.file_name().to_str().map(str::to_owned) else {
            continue;
        };
        let Some(stem) = text.strip_suffix(".toml") else {
            continue;
        };
        if let Ok(number) = stem.parse::<u32>() {
            numbers.push(number);
        }
    }
    numbers.sort_unstable();
    let next = numbers.last().copied().unwrap_or(0).saturating_add(1);
    let path = folder.join(format!("{next:05}.toml"));
    write_atomic(&path, bytes)?;
    numbers.push(next);
    let limit = usize::try_from(keep).unwrap_or(usize::from(BACKUP_KEEP as u16));
    while numbers.len() > limit {
        let oldest = numbers.remove(0);
        let _ = std::fs::remove_file(folder.join(format!("{oldest:05}.toml")));
    }
    Ok(path)
}

/// Read `assets/templates/templates.lock` and refuse a hash mismatch (`F3`).
pub fn list_locked_templates(asset_root: &Path) -> Result<Vec<LockedTemplate>, FilesError> {
    let dir = asset_root.join("templates");
    let lock_path = dir.join("templates.lock");
    let text = std::fs::read_to_string(&lock_path)
        .map_err(|err| FilesError::Io(format!("could not read {}: {err}", lock_path.display())))?;
    let lock: TemplateLock = toml::from_str(&text)
        .map_err(|err| FilesError::Refused(format!("template lock is invalid: {err}")))?;
    if lock.version != TEMPLATE_LOCK_VERSION {
        return Err(FilesError::Refused(format!(
            "template lock version {} is not supported",
            lock.version
        )));
    }
    let mut found = Vec::new();
    for entry in lock.templates {
        if entry.file.contains('/') || entry.file.contains('\\') || entry.file.contains("..") {
            return Err(FilesError::Escape(format!(
                "template `{}` leaves the template directory",
                entry.file
            )));
        }
        let path = dir.join(&entry.file);
        let bytes = std::fs::read(&path)
            .map_err(|err| FilesError::Io(format!("could not read {}: {err}", path.display())))?;
        let digest = sha256_hex(&bytes);
        if !digest.eq_ignore_ascii_case(&entry.sha256) {
            return Err(FilesError::Refused(format!(
                "template `{}` does not match its hash lock",
                entry.file
            )));
        }
        found.push(LockedTemplate {
            file: entry.file,
            path,
            sha256: digest,
        });
    }
    Ok(found)
}

/// Copy one hash-locked template into a workspace path. The template is not compiled in.
pub fn new_from_locked_template(
    workspace: &Path,
    asset_root: &Path,
    file: &str,
    dest: &Path,
) -> Result<(), FilesError> {
    let templates = list_locked_templates(asset_root)?;
    let Some(template) = templates.into_iter().find(|item| item.file == file) else {
        return Err(FilesError::Refused(format!(
            "template `{file}` is not in the hash lock"
        )));
    };
    new_from_template(workspace, &template.path, dest, true)
}

fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(bytes);
    let mut hex = String::new();
    for byte in digest {
        hex.push_str(&format!("{byte:02x}"));
    }
    hex
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct TemplateLock {
    version: u32,
    templates: Vec<TemplateEntry>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct TemplateEntry {
    file: String,
    sha256: String,
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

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

    fn root_dir() -> tempfile::TempDir {
        tempfile::tempdir().expect("temp")
    }

    fn write_cell(dir: &Path, name: &str) -> PathBuf {
        let path = dir.join(name);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).expect("parent");
        }
        fs::write(&path, CELL).expect("write");
        path
    }

    #[test]
    fn default_workspace_root_is_under_home_and_is_not_created() {
        let root = default_workspace_root().expect("home");
        assert_eq!(
            root.file_name().and_then(|name| name.to_str()),
            Some("dendriForge")
        );
        let home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE"));
        let home = home.expect("home");
        assert_eq!(root.parent(), Some(Path::new(&home)));
    }

    #[test]
    fn lexical_confine_rejects_parent_and_absolute_escape() {
        let root = Path::new("/dendri-files-root");
        assert!(lexical_confine(root, Path::new("a/b.toml")).is_ok());
        assert!(lexical_confine(root, Path::new("../etc/passwd")).is_err());
        assert!(lexical_confine(root, Path::new("a/../../x")).is_err());
        assert!(lexical_confine(root, Path::new("/etc/passwd")).is_err());
        assert!(lexical_confine(root, Path::new("CON.toml")).is_err());
        let kept = lexical_confine(root, Path::new("projects/cell.toml")).expect("inside");
        assert!(kept.starts_with(root));
    }

    #[test]
    fn symlink_reserved_and_case_are_refused() {
        let dir = root_dir();
        let root = dir.path();
        fs::write(root.join("Cell.toml"), CELL).expect("seed");
        let err = confine(root, Path::new("cell.toml")).expect_err("case");
        assert!(matches!(err, FilesError::CaseCollision(_)));
        let err = confine(root, Path::new("CON.toml")).expect_err("reserved");
        assert!(matches!(err, FilesError::Reserved(_)));
        let outside = root_dir();
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(outside.path(), root.join("escape-link")).expect("link");
            let err = confine(root, Path::new("escape-link")).expect_err("symlink");
            assert!(matches!(err, FilesError::Escape(_)));
        }
        let _ = outside;
    }

    #[test]
    fn atomic_write_replaces_only_after_rename() {
        let dir = root_dir();
        let path = dir.path().join("cell.toml");
        fs::write(&path, "old").expect("old");
        let missing = dir.path().join("missing").join("cell.toml");
        assert!(write_atomic(&missing, b"new").is_err());
        assert_eq!(fs::read_to_string(&path).expect("still"), "old");
        assert!(!dir.path().join("missing").exists());
        write_atomic(&path, b"new").expect("write");
        assert_eq!(fs::read_to_string(&path).expect("new"), "new");
        let leftovers: Vec<_> = fs::read_dir(dir.path())
            .expect("dir")
            .filter_map(|entry| entry.ok())
            .map(|entry| entry.file_name())
            .filter(|name| name.to_string_lossy().contains(".tmp."))
            .collect();
        assert!(leftovers.is_empty());
    }

    #[test]
    fn open_reports_diagnostics_and_invalid_toml_is_an_error() {
        let dir = root_dir();
        let path = write_cell(dir.path(), "cell.toml");
        let opened = open_project(dir.path(), &path).expect("open");
        assert_eq!(opened.project.meta.name, "Cell");
        fs::write(dir.path().join("bad.toml"), "this is not a project").expect("bad");
        let err = open_project(dir.path(), &dir.path().join("bad.toml")).expect_err("bad");
        assert!(matches!(err, FilesError::Project(_)));
        let duplicate = r#"[project]
asl_version = "0.0.1"
requires = ["asl-core@1"]
name = "Dup"

[[boards]]
id = "uno"
profile = "arduino-uno-r3"
authoring_language = "cpp"
execution = "cooperative"

[[boards]]
id = "uno"
profile = "arduino-uno-r3"
authoring_language = "cpp"
execution = "cooperative"
"#;
        fs::write(dir.path().join("dup.toml"), duplicate).expect("dup");
        let opened = open_project(dir.path(), &dir.path().join("dup.toml")).expect("diagnostics");
        assert!(opened.diagnostics.iter().any(|line| line.contains("uno")));
    }

    #[test]
    fn move_rewrites_a_library_reference_and_refuses_an_escape() {
        let dir = root_dir();
        let root = dir.path();
        fs::create_dir_all(root.join("a/libs")).expect("libs");
        fs::create_dir_all(root.join("b")).expect("b");
        fs::write(root.join("a/libs/util.dendrilib"), "lib").expect("lib");
        let source = r#"[project]
asl_version = "0.0.1"
requires = ["asl-core@1"]
name = "Bundle"

[[libraries]]
name = "util"
version = "1.0.0"
path = "libs/util.dendrilib"
sha256 = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"

[[boards]]
id = "uno"
profile = "arduino-uno-r3"
authoring_language = "cpp"
execution = "cooperative"
"#;
        let from = root.join("a/cell.toml");
        fs::write(&from, source).expect("project");
        relocate(root, &from, &root.join("b/cell.toml")).expect("move");
        assert!(!from.exists());
        let opened = open_project(root, &root.join("b/cell.toml")).expect("moved");
        let library = opened.project.libraries.first().expect("library");
        assert_eq!(library.path, "cell.bundle/util.dendrilib");
        assert!(root.join("b/cell.bundle/util.dendrilib").is_file());
        assert!(!root.join("a/libs/util.dendrilib").exists());
        let escaped = source.replace("libs/util.dendrilib", "../../outside.dendrilib");
        let other = root.join("a/escape.toml");
        fs::write(&other, escaped).expect("escape");
        let err = relocate(root, &other, &root.join("b/escape.toml")).expect_err("escape");
        assert!(matches!(
            err,
            FilesError::Escape(_) | FilesError::Refused(_)
        ));
        assert!(other.exists());
        assert!(!root.join("b/escape.toml").exists());
    }

    #[test]
    fn delete_and_restore_use_the_workspace_trash_directory() {
        let dir = root_dir();
        let path = write_cell(dir.path(), "cell.toml");
        let trashed = delete_project(dir.path(), &path).expect("delete");
        assert!(!path.exists());
        assert!(dir.path().join(".dendri-trash").is_dir());
        let trash = trash_directory(dir.path()).expect("trash");
        let restored = restore(dir.path(), &trash, &trashed.id).expect("restore");
        assert_eq!(restored, path.canonicalize().expect("canon"));
        assert!(restored.is_file());
        write_cell(dir.path(), "cell.toml");
        let again = delete_project(dir.path(), &dir.path().join("cell.toml")).expect("again");
        write_cell(dir.path(), "cell.toml");
        let err = restore(dir.path(), &trash, &again.id).expect_err("occupied");
        assert!(matches!(err, FilesError::Refused(_)));
    }

    #[test]
    fn backups_stay_in_the_data_directory_and_keep_five() {
        let project = root_dir();
        let data = root_dir();
        let path = write_cell(project.path(), "cell.toml");
        let bytes = fs::read(&path).expect("bytes");
        for _ in 0..6 {
            record_backup(
                data.path(),
                &path.display().to_string(),
                &bytes,
                BACKUP_KEEP,
            )
            .expect("backup");
        }
        let backups = data.path().join("backups");
        let mut count = 0u32;
        for entry in fs::read_dir(&backups).expect("backups") {
            let entry = entry.expect("entry");
            if entry.path().is_dir() {
                for file in fs::read_dir(entry.path()).expect("slot") {
                    let file = file.expect("file");
                    if file.path().extension().and_then(|ext| ext.to_str()) == Some("toml") {
                        count = count.saturating_add(1);
                    }
                }
            }
        }
        assert_eq!(count, BACKUP_KEEP);
        assert!(!project.path().join("cell.toml.bak").exists());
        assert!(path.is_file());
    }

    #[test]
    fn bundle_failure_checkpoints_keep_a_readable_version_and_allow_retry() {
        for failure in [
            BundleStep::StageDirectory,
            BundleStep::CopyMember,
            BundleStep::PublishBundle,
            BundleStep::PublishProject,
            BundleStep::RemoveSource,
        ] {
            let dir = root_dir();
            let root = dir.path();
            let from = write_cell(root, "cell.toml");
            let to = root.join("relocated.toml");
            let source = fs::read_to_string(&from).unwrap();
            let members = r#"
[[libraries]]
name = "first"
version = "1.0.0"
path = "first.dendrilib"
sha256 = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"

[[packs]]
id = "second"
version = "1.0.0"
path = "second.pack.toml"
sha256 = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb"
"#;
            let source = format!("{source}\n{members}");
            fs::write(&from, &source).unwrap();
            fs::write(root.join("first.dendrilib"), "library").unwrap();
            fs::write(root.join("second.pack.toml"), "pack").unwrap();

            let mut copies = 0;
            let result = place_with(root, &from, &to, true, |step| {
                if step == BundleStep::CopyMember {
                    copies += 1;
                }
                if step == failure && (step != BundleStep::CopyMember || copies == 2) {
                    return Err(FilesError::Io("injected bundle interruption".to_owned()));
                }
                Ok(())
            });
            assert!(result.is_err());
            assert_eq!(fs::read_to_string(&from).unwrap(), source);
            assert!(open_project(root, &from).is_ok());
            let bundle = root.join("relocated.bundle");
            if matches!(
                failure,
                BundleStep::PublishProject | BundleStep::RemoveSource
            ) {
                assert_eq!(
                    fs::read_to_string(bundle.join("first.dendrilib")).unwrap(),
                    "library"
                );
                assert_eq!(
                    fs::read_to_string(bundle.join("second.pack.toml")).unwrap(),
                    "pack"
                );
            } else {
                assert!(!bundle.exists());
            }
            if failure == BundleStep::RemoveSource {
                assert!(open_project(root, &to).is_ok());
            } else {
                assert!(!to.exists());
                relocate(root, &from, &to).unwrap();
                assert!(!from.exists());
            }
            let opened = open_project(root, &to).unwrap();
            assert_eq!(
                opened.project.libraries[0].path,
                "relocated.bundle/first.dendrilib"
            );
            assert_eq!(
                opened.project.packs[0].path,
                "relocated.bundle/second.pack.toml"
            );
            assert!(fs::read_dir(root).unwrap().all(|entry| {
                !entry
                    .unwrap()
                    .file_name()
                    .to_string_lossy()
                    .starts_with(".dendri-bundle-")
            }));
        }
    }

    #[test]
    fn bundle_stage_reports_missing_destination_volume_path_and_keeps_source() {
        let dir = root_dir();
        let root = dir.path();
        let from = write_cell(root, "source.toml");
        let target = root.join("unmounted").join("target.toml");
        assert!(relocate(root, &from, &target).is_err());
        assert!(open_project(root, &from).is_ok());
        assert!(!target.exists());
    }

    #[test]
    fn template_copy_refuses_a_project_with_errors() {
        let dir = root_dir();
        let template = write_cell(dir.path(), "template.toml");
        new_from_template(dir.path(), &template, &dir.path().join("copy.toml"), false)
            .expect("copy");
        assert!(dir.path().join("copy.toml").is_file());
        let bad = dir.path().join("bad.toml");
        fs::write(&bad, "nope").expect("bad");
        let err = new_from_template(dir.path(), &bad, &dir.path().join("nope.toml"), false)
            .expect_err("template");
        assert!(matches!(err, FilesError::Project(_)));
        assert!(!dir.path().join("nope.toml").exists());
    }

    #[test]
    fn recents_and_pins_round_trip() {
        let dir = root_dir();
        let path = dir.path().join("files.toml");
        let mut state = FilesState::default();
        note_recent(&mut state, "/projects/a.toml");
        note_recent(&mut state, "/projects/b.toml");
        note_recent(&mut state, "/projects/a.toml");
        assert_eq!(
            state.recents,
            vec!["/projects/a.toml".to_owned(), "/projects/b.toml".to_owned()]
        );
        assert!(toggle_pin(&mut state, "/projects/a.toml"));
        assert!(!toggle_pin(&mut state, "/projects/a.toml"));
        save_state(&path, &state).expect("save");
        let loaded = load_state(&path).expect("load");
        assert_eq!(loaded, state);
    }

    #[test]
    fn fingerprint_changes_when_the_file_changes() {
        let dir = root_dir();
        let path = write_cell(dir.path(), "cell.toml");
        let first = fingerprint(&path).expect("first");
        fs::write(&path, format!("{CELL}\n")).expect("touch");
        let second = fingerprint(&path).expect("second");
        assert_ne!(first, second);
    }

    #[test]
    fn fuzz_inputs_do_not_escape() {
        let report = fuzz_paths(b"../etc/passwd\0a/../../x\0ok.toml");
        assert!(report.violations.is_empty(), "{:?}", report.violations);
        assert!(report.refused > 0);
        let empty = fuzz_paths(b"");
        assert!(empty.violations.is_empty(), "{:?}", empty.violations);
    }

    #[test]
    fn badge_counts_assumptions() {
        let dir = root_dir();
        let path = write_cell(dir.path(), "cell.toml");
        let counted = badge(&path);
        assert!(counted.readable);
        assert_eq!(counted.assumptions, 0);
        assert_eq!(counted.foreign_nodes, 0);
        let unreadable = badge(&dir.path().join("missing.toml"));
        assert!(!unreadable.readable);
    }

    proptest::proptest! {
        #[test]
        fn lexical_property_stays_inside_the_root(bytes in proptest::collection::vec(0u8..255, 0..64)) {
            let root = PathBuf::from("/dendri-files-root");
            let text = String::from_utf8_lossy(&bytes);
            let candidate = PathBuf::from(text.as_ref());
            if let Ok(path) = lexical_confine(&root, &candidate) {
                assert!(path.starts_with(&root), "{}", path.display());
            }
        }
    }
}
