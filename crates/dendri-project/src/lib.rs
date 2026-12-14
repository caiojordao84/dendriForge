//! Strict single-file multi-board `.toml` project loader, canonical serializer,
//! and atomic file persistence (`01-asl-ir-and-project-schema.md` §6.3, ADR-006).
//!
//! Every wire table enforces `#[serde(deny_unknown_fields)]` and parses canonical
//! expressions through `dendri-expr` directly into the typed `dendri-ast::Expr` IR.

mod convert;
mod wire;

use dendri_ast::Project;
use dendri_span::{Diagnostic, ErrorCode, FileId, SourceMap, Span};
use std::fs::{OpenOptions, TryLockError};
use std::io::Write;
use std::path::Path;
use thiserror::Error;

/// Error returned when loading or saving a `dendriForge` v2 `.toml` project.
#[derive(Debug, Error)]
pub enum ProjectError {
    #[error("I/O failure on `{path}`: {source}")]
    Io {
        path: String,
        #[source]
        source: std::io::Error,
    },
    #[error("project parse error: {}", .0.message)]
    Diagnostic(Box<Diagnostic>),
    #[error("failed to serialize project TOML: {0}")]
    Serialize(#[from] toml::ser::Error),
    #[error("project `{0}` changed on disk; reload it, choose Keep mine, or save to a new path")]
    RevisionConflict(String),
}

impl ProjectError {
    /// Extracts the underlying structured [`Diagnostic`] if this is a parse/schema failure.
    #[must_use]
    pub fn as_diagnostic(&self) -> Option<&Diagnostic> {
        match self {
            Self::Diagnostic(d) => Some(d),
            Self::Io { .. } | Self::Serialize(_) | Self::RevisionConflict(_) => None,
        }
    }
}

/// Loads a `dendriForge` v2 project from a TOML string into the canonical typed [`Project`] AST.
pub fn load_project_str(src: &str, file_id: Option<FileId>) -> Result<Project, ProjectError> {
    let raw: wire::RawProject = toml::from_str(src).map_err(|err| {
        let code = if err.message().contains("unknown field") {
            ErrorCode::ErrUnknownField
        } else {
            ErrorCode::ErrTomlSyntax
        };
        let mut diag = Diagnostic::new(code, err.message().to_owned());
        if let (Some(fid), Some(range)) = (file_id, err.span()) {
            let start = u32::try_from(range.start).unwrap_or(u32::MAX);
            let end = u32::try_from(range.end).unwrap_or(u32::MAX);
            diag = diag.with_location(fid, Span::new(start, end));
        }
        ProjectError::Diagnostic(Box::new(diag))
    })?;

    convert::raw_to_project(raw, file_id)
}

/// Loads a project from disk and registers its source text in `sources` for spanned diagnostics.
pub fn load_project_path(
    path: &Path,
    sources: &mut SourceMap,
) -> Result<(FileId, Project), ProjectError> {
    open_project_revision(path, sources).map(|(id, project, _)| (id, project))
}

/// Parses and returns the precise revision read from disk for later compare-before-replace saving.
pub fn open_project_revision(
    path: &Path,
    sources: &mut SourceMap,
) -> Result<(FileId, Project, ProjectRevision), ProjectError> {
    let text = std::fs::read_to_string(path).map_err(|source| project_io(path, source))?;
    let fid = sources.add_file(path.display().to_string(), text.clone());
    let project = load_project_str(&text, Some(fid))?;
    Ok((fid, project, ProjectRevision(text.into_bytes())))
}

/// Serializes a typed [`Project`] into canonical pretty-printed TOML.
pub fn to_toml_string(project: &Project) -> Result<String, ProjectError> {
    let raw = convert::project_to_raw(project);
    let text = toml::to_string_pretty(&raw)?;
    Ok(text)
}

/// Atomically persists a [`Project`] to `path` via sibling temporary file + `sync_all` + `rename`
/// (`05-ide-and-roadmap.md` §1).
pub fn save_project_atomic(path: &Path, project: &Project) -> Result<(), ProjectError> {
    let content = to_toml_string(project)?;
    staged_write(path, content.as_bytes())?
        .persist(path)
        .map(|_| ())
        .map_err(|error| project_io(path, error.error))
}

/// Exact bytes of a revision, including formatting and comments outside the ASL model.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectRevision(Vec<u8>);

/// Reads the current revision, distinguishing an absent file from other I/O failures.
pub fn read_project_revision(path: &Path) -> Result<Option<ProjectRevision>, ProjectError> {
    match std::fs::read(path) {
        Ok(bytes) => Ok(Some(ProjectRevision(bytes))),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(project_io(path, error)),
    }
}

/// Replaces a project only when it still matches the expected revision. An absent destination is
/// created without clobbering. Before replacing, the callback must successfully archive the old bytes.
pub fn save_project_checked(
    path: &Path,
    project: &Project,
    expected: Option<&ProjectRevision>,
    archive: impl FnOnce(&[u8]) -> Result<(), ProjectError>,
) -> Result<ProjectRevision, ProjectError> {
    let content = to_toml_string(project)?.into_bytes();
    let pending = staged_write(path, &content)?;
    let conflict = || ProjectError::RevisionConflict(path.display().to_string());
    if let Some(expected) = expected {
        let lock = OpenOptions::new()
            .read(true)
            .write(true)
            .open(path)
            .map_err(|error| {
                if error.kind() == std::io::ErrorKind::NotFound {
                    conflict()
                } else {
                    project_io(path, error)
                }
            })?;
        match lock.try_lock() {
            Ok(()) => {}
            Err(TryLockError::WouldBlock) => return Err(conflict()),
            Err(TryLockError::Error(error)) => return Err(project_io(path, error)),
        }
        if read_project_revision(path)?.as_ref() != Some(expected) {
            return Err(conflict());
        }
        let permissions = lock
            .metadata()
            .map_err(|error| project_io(path, error))?
            .permissions();
        pending
            .as_file()
            .set_permissions(permissions)
            .map_err(|error| project_io(path, error))?;
        archive(&expected.0)?;
        if read_project_revision(path)?.as_ref() != Some(expected) {
            return Err(conflict());
        }
        pending
            .persist(path)
            .map_err(|error| project_io(path, error.error))?;
    } else {
        pending.persist_noclobber(path).map_err(|error| {
            if error.error.kind() == std::io::ErrorKind::AlreadyExists {
                conflict()
            } else {
                project_io(path, error.error)
            }
        })?;
    }
    Ok(ProjectRevision(content))
}

fn staged_write(path: &Path, bytes: &[u8]) -> Result<tempfile::NamedTempFile, ProjectError> {
    let parent = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let mut pending =
        tempfile::NamedTempFile::new_in(parent).map_err(|error| project_io(path, error))?;
    pending
        .write_all(bytes)
        .and_then(|()| pending.as_file().sync_all())
        .map_err(|error| project_io(path, error))?;
    Ok(pending)
}

fn project_io(path: &Path, source: std::io::Error) -> ProjectError {
    ProjectError::Io {
        path: path.display().to_string(),
        source,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dendri_ast::{
        ActionQualifier, AuthoringLanguage, BoardLayout, CommentAnchor, CommentPlacement,
        CommentStyle, ExecutionKind, ForeignFidelity, PouBody,
    };
    use tempfile::TempDir;

    #[test]
    fn hmi_layout_round_trips_and_validates_version_and_widget_ids() {
        let project_without_hmi = load_project_str(FULL_MULTI_BOARD_TOML, None).unwrap();
        assert!(project_without_hmi.hmi.is_none());
        assert!(
            !to_toml_string(&project_without_hmi)
                .unwrap()
                .contains("[hmi]")
        );

        let widget = r#"
[[hmi.widgets]]
id = "start"
title = "Start"
binding = { source = "board_pin", board_id = "plc_main", pin = "Ia.0", tag_label = "START_BTN", read_voltage = false }
kind = { kind = "operator_button", momentary = true, active_low = false, pressed = true }
"#;
        let input = format!("{FULL_MULTI_BOARD_TOML}\n[hmi]\ntitle = \"Station\"\n{widget}");
        let project = load_project_str(&input, None).unwrap();
        let output = to_toml_string(&project).unwrap();
        assert!(output.contains("[hmi]\nversion = 1"));
        assert!(!output.contains("pressed = true"));
        let reopened = load_project_str(&output, None).unwrap();
        assert_eq!(project.hmi, reopened.hmi);

        let future = input.replace("[hmi]", "[hmi]\nversion = 2");
        let error = load_project_str(&future, None).unwrap_err();
        assert_eq!(
            error.as_diagnostic().unwrap().code,
            ErrorCode::ErrUnsupportedVersion
        );
        let duplicate = format!("{input}{widget}");
        let error = load_project_str(&duplicate, None).unwrap_err();
        assert_eq!(
            error.as_diagnostic().unwrap().code,
            ErrorCode::ErrDuplicateId
        );
    }

    const FULL_MULTI_BOARD_TOML: &str = r#"
[project]
asl_version = "0.0.1"
requires = ["asl-core@1"]
name = "Uno-PLC-Conveyor-Cell"
author = "Engineering Team"
description = "Heterogeneous MCU + PLC cell"

[[libraries]]
name = "conveyor_utils"
version = "1.0.0"
path = "libs/conveyor_utils.dendrilib"
sha256 = "0000000000000000000000000000000000000000000000000000000000000000"

[[packs]]
id = "arduino-servo"
version = "1.0.0"
path = "packs/arduino-servo/pack.toml"
sha256 = "1111111111111111111111111111111111111111111111111111111111111111"

[[comments]]
id = "c_p001"
anchor = { kind = "component", id = "btn_start" }
placement = "body"
text = " S1 — start button"
origin = { language = "asl", style = "visual" }

[[boards]]
id = "plc_main"
profile = "plc-1200-open-1214"
authoring_language = "ladder"
execution = "plc_scan"
scan_period_us = 10000

[boards.layout]
x = 2.0
y = 2.0
rotation = 0
mirror_x = false
mirror_y = false

[boards.program]
imports = ["std.iec.timers", "project.motor_ctrl"]

[[boards.program.hardware]]
id = "n_hw_start"
label = "START_BTN"
pin = "Ia.0"
kind = "digital_in"
pull = "none"
active_low = false

[[boards.program.hardware]]
id = "n_hw_press"
label = "PRESS_RAW"
pin = "IW64"
kind = "analog_in"
codec = "plc_span_27648"
range = { signal = "current", low = 4.0, high = 20.0, live_zero = true, hardware_normalizes_live_zero = true }

[[boards.program.data]]
id = "n_d_motor"
name = "motor_run"
scope = "var"
ty = { kind = "scalar", ty = { name = "bool" } }
initial = "false"

[[boards.program.modules]]
id = "n_mod_motor"
name = "motor_ctrl"
imports = ["std.iec.timers"]
exports = ["RunStep"]

[[boards.program.modules.pous]]
id = "n_pou_chart"
name = "RunStep"
kind = { pou_kind = "fb" }
preferred_view = "sfc"
body_kind = "chart"

[boards.program.modules.pous.chart]
evolve_to_stability = false

[[boards.program.modules.pous.chart.steps]]
id = "n_s0"
name = "S0"
initial = true

[[boards.program.modules.pous.chart.steps.actions]]
id = "n_act_0"
qualifier = "N"
target = "motor_run"

[[boards.program.modules.pous.chart.transitions]]
id = "n_t0"
name = "T0"
from_steps = ["S0"]
to_steps = ["S0"]
priority = 0
receptivity = "START_BTN AND NOT false"

[[boards.program.pous]]
id = "n_pou_main"
name = "OB_MAIN"
kind = { pou_kind = "ob", ob = { type = "main" } }
preferred_view = "ladder"
body_kind = "network"

[[boards.program.pous.network.rungs]]
id = "n_rung_0"
order = 0

[[boards.program.pous.network.rungs.cells]]
id = "n_cell_0"
row = 0
col = 0
kind = "contact"
contact_kind = "normally_open"
target = "START_BTN"

[[boards.program.pous.network.rungs.cells]]
id = "n_cell_1"
row = 0
col = 1
kind = "coil"
coil_kind = "normal"
target = "motor_run"

[[boards.program.pous]]
id = "n_pou_helper"
name = "Aux"
kind = { pou_kind = "fc", return_type = { kind = "scalar", ty = { name = "dint" } } }
body_kind = "statements"

[[boards.program.pous.body]]
kind = "foreign"
id = "n_0042"
language = "cpp"
fidelity = "F0"
text = "servo.write(angle);"
pack_hint = "arduino-servo"

[[boards.program.pous.body]]
kind = "return"
id = "n_0043"
value = "1 + 2 * 3"

[[boards.comments]]
id = "c_0007"
anchor = { kind = "node", id = "n_0042" }
placement = "leading"
text = " Drive actuator on start\n (24 V)"
origin = { language = "cpp", style = "line" }

[[boards.assumptions]]
node = "n_0042"
policy = "no_effect"
note = "Servo not modeled yet"

[boards.presentation]
eol_style = "lf"
[boards.presentation.blank_lines_before]
n_0042 = 1
[boards.presentation.origin_files]
n_mod_motor = "motor_ctrl.st"

[[components]]
id = "btn_start"
profile = "cmd-pushbutton-no-start"
label = "S1 Start"
[components.layout]
x = 34.0
y = 18.0
[components.params]

[[wires]]
id = "w1"
from = "btn_start.NO"
to = "plc_main.Ia.0"
signal = "digital"
waypoints = [[10.0, 20.0]]
"#;

    #[test]
    fn loads_and_losslessly_round_trips_full_multi_board_project() {
        let proj = load_project_str(FULL_MULTI_BOARD_TOML, None).unwrap();
        assert_eq!(proj.meta.asl_version, dendri_ast::ASL_VERSION);
        assert_eq!(proj.libraries.len(), 1);
        assert_eq!(proj.packs.len(), 1);
        assert_eq!(proj.comments.len(), 1);
        assert_eq!(proj.comments[0].origin.style, CommentStyle::Visual);
        assert_eq!(
            proj.comments[0].anchor,
            CommentAnchor::Component {
                id: "btn_start".to_owned()
            }
        );

        let board = &proj.boards[0];
        assert_eq!(board.authoring_language, AuthoringLanguage::Ladder);
        assert_eq!(board.execution, ExecutionKind::PlcScan);
        assert_eq!(
            board.layout,
            BoardLayout {
                x: 2.0,
                y: 2.0,
                rotation: 0,
                mirror_x: false,
                mirror_y: false
            }
        );
        assert_eq!(board.comments[0].placement, CommentPlacement::Leading);
        assert_eq!(board.comments[0].text, " Drive actuator on start\n (24 V)");
        assert!(matches!(board.program.pous[0].body, PouBody::Network(_)));
        assert!(matches!(
            board.program.modules[0].pous[0].body,
            PouBody::Chart(_)
        ));
        if let PouBody::Chart(ref chart) = board.program.modules[0].pous[0].body {
            assert_eq!(chart.steps[0].actions[0].qualifier, ActionQualifier::N);
        }
        if let PouBody::Statements(ref stmts) = board.program.pous[1].body {
            assert!(matches!(
                stmts[0].kind,
                dendri_ast::StmtKind::Foreign {
                    fidelity: ForeignFidelity::F0,
                    ..
                }
            ));
        }

        // Round-trip: Project -> TOML -> Project
        let serialized = to_toml_string(&proj).unwrap();
        let reparsed = load_project_str(&serialized, None).unwrap();
        assert_eq!(reparsed.meta, proj.meta);
        assert_eq!(reparsed.comments.len(), proj.comments.len());
        assert_eq!(reparsed.comments[0].text, proj.comments[0].text);
        assert_eq!(reparsed.boards[0].comments[0].text, board.comments[0].text);
        assert_eq!(reparsed.boards[0].assumptions.len(), 1);
        assert_eq!(reparsed.boards[0].presentation, board.presentation);
        assert_eq!(reparsed.wires[0].from, "btn_start.NO");
    }

    #[test]
    fn rejects_unknown_fields_with_err_unknown_field_and_span() {
        let mut sm = SourceMap::new();
        let bad = r#"
[project]
asl_version = "0.0.1"
requires = ["asl-core@1"]
name = "Bad"
rogue_unknown_key = true
"#;
        let fid = sm.add_file("bad.toml", bad);
        let err = load_project_str(bad, Some(fid)).unwrap_err();
        let diag = err.as_diagnostic().unwrap();
        assert_eq!(diag.code, ErrorCode::ErrUnknownField);
        assert!(diag.span.is_some());
    }

    #[test]
    fn atomic_save_and_reload_succeeds_cleanly() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("cell.toml");
        let proj = load_project_str(FULL_MULTI_BOARD_TOML, None).unwrap();
        save_project_atomic(&path, &proj).unwrap();

        let mut sm = SourceMap::new();
        let (_fid, loaded) = load_project_path(&path, &mut sm).unwrap();
        assert_eq!(loaded.meta.name, "Uno-PLC-Conveyor-Cell");
    }

    #[test]
    fn checked_save_archives_exact_previous_bytes_and_refuses_a_second_writer() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("cell.toml");
        let archive = dir.path().join("archived.toml");
        std::fs::write(&path, FULL_MULTI_BOARD_TOML).unwrap();
        let (_, mut first, first_revision) =
            open_project_revision(&path, &mut SourceMap::new()).unwrap();
        let (_, mut second, second_revision) =
            open_project_revision(&path, &mut SourceMap::new()).unwrap();
        first.meta.name = "First session".to_owned();
        second.meta.name = "Second session".to_owned();

        let saved = save_project_checked(&path, &first, Some(&first_revision), |bytes| {
            std::fs::write(&archive, bytes).map_err(|error| project_io(&archive, error))
        })
        .unwrap();
        assert_eq!(
            std::fs::read(&archive).unwrap(),
            FULL_MULTI_BOARD_TOML.as_bytes()
        );
        assert!(matches!(
            save_project_checked(&path, &second, Some(&second_revision), |_| panic!(
                "conflict must precede backup"
            )),
            Err(ProjectError::RevisionConflict(_))
        ));
        assert_eq!(read_project_revision(&path).unwrap(), Some(saved));
        assert_eq!(second.meta.name, "Second session");
        assert_eq!(
            load_project_path(&path, &mut SourceMap::new())
                .unwrap()
                .1
                .meta
                .name,
            "First session"
        );
    }

    #[test]
    fn checked_save_preserves_the_destination_on_backup_failure_or_late_edit() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("cell.toml");
        std::fs::write(&path, FULL_MULTI_BOARD_TOML).unwrap();
        let (_, project, revision) = open_project_revision(&path, &mut SourceMap::new()).unwrap();
        let failed = save_project_checked(&path, &project, Some(&revision), |_| {
            Err(project_io(&path, std::io::Error::other("backup failed")))
        });
        assert!(matches!(failed, Err(ProjectError::Io { .. })));
        assert_eq!(
            read_project_revision(&path).unwrap().as_ref(),
            Some(&revision)
        );

        let external =
            FULL_MULTI_BOARD_TOML.replace("Uno-PLC-Conveyor-Cell", "UNO-PLC-Conveyor-Cell");
        assert_eq!(external.len(), FULL_MULTI_BOARD_TOML.len());
        let raced = save_project_checked(&path, &project, Some(&revision), |_| {
            let incoming = dir.path().join("incoming.toml");
            std::fs::write(&incoming, &external)
                .and_then(|()| std::fs::rename(&incoming, &path))
                .map_err(|error| project_io(&path, error))
        });
        assert!(matches!(raced, Err(ProjectError::RevisionConflict(_))));
        assert!(matches!(
            save_project_checked(&path, &project, None, |_| panic!("new file has no backup")),
            Err(ProjectError::RevisionConflict(_))
        ));
        assert_eq!(std::fs::read_to_string(&path).unwrap(), external);
    }

    #[test]
    fn asl_oop_v1_toml_roundtrip() {
        let oop_toml = r#"
[project]
asl_version = "0.0.1"
requires = ["asl-core@1", "asl-oop@1"]
name = "OopRoundtrip"

[[boards]]
id = "plc_a"
profile = "plc-1200-open-1214"
authoring_language = "st"
execution = "plc_scan"
scan_period_us = 10000

[boards.program]
imports = ["std.iec.timers"]

[[boards.program.types]]
kind = "interface"
id = "n_iface_act"
name = "IActuator"
extends = []
[[boards.program.types.methods]]
name = "SetSpeed"
return_type = { kind = "void" }
[[boards.program.types.methods.params]]
name = "v"
direction = "in"
ty = { kind = "scalar", ty = { name = "dint" } }

[[boards.program.types]]
kind = "implements"
id = "n_impl_motor"
fb_name = "Motor"
interfaces = ["IActuator"]

[[boards.program.data]]
id = "n_d_m"
name = "m"
scope = "var"
ty = { kind = "fb", fb_kind = { name = "user", fb_name = "Motor" } }

[[boards.program.pous]]
id = "n_fb_motor"
name = "Motor"
kind = { pou_kind = "fb" }
body_kind = "statements"

[[boards.program.pous.locals]]
id = "n_l_spd"
name = "speed"
scope = "var"
ty = { kind = "scalar", ty = { name = "dint" } }

[[boards.program.pous]]
id = "n_m_set"
name = "SetSpeed"
kind = { pou_kind = "method", owner_fb = "Motor", access = "public", return_type = { kind = "void" } }
body_kind = "statements"

[[boards.program.pous.params]]
name = "v"
direction = "in"
ty = { kind = "scalar", ty = { name = "dint" } }

[[boards.program.pous.body]]
kind = "assign"
id = "n_s1"
target = "THIS.speed"
value = "v"

[[boards.program.pous]]
id = "n_ob_main"
name = "OB_MAIN"
kind = { pou_kind = "ob", ob = { type = "main" } }
body_kind = "statements"

[[boards.program.pous.body]]
kind = "method_call"
id = "n_s2"
receiver = "m"
method = "SetSpeed"
args = [{ value = "42" }]
"#;

        let proj = load_project_str(oop_toml, None).unwrap();
        assert_eq!(proj.meta.requires, vec!["asl-core@1", "asl-oop@1"]);
        assert_eq!(proj.boards[0].program.types.len(), 2);
        let serialized = to_toml_string(&proj).unwrap();
        let reparsed = load_project_str(&serialized, None).unwrap();
        assert_eq!(reparsed.meta, proj.meta);
        assert_eq!(
            reparsed.boards[0].program.types.len(),
            proj.boards[0].program.types.len()
        );
        assert_eq!(
            reparsed.boards[0].program.pous.len(),
            proj.boards[0].program.pous.len()
        );
    }
}
