//! Wave 2 & Wave 3 Golden Equivalence Suite (`wave-3-exit` Gate).
//!
//! Proves full 6-language Rosetta Stone parity (`C++`, `IEC ST`, `Ladder`, `GRAFCET/SFC`,
//! `MicroPython`, `Rust HAL`), cross-language non-destructive `BoardDoc` synchronization,
//! 3-language `asl-oop@1` parity (`ST` <-> `MicroPython` <-> `Rust`), and 4-board
//! heterogeneous multi-voltage-domain co-simulation (`Uno 5V` + `PLC 24V` +
//! `ESP32 3.3V MicroPython` + `Pico 3.3V Rust`) against the live certified `AssetCatalog`
//! and independent analytical oracles.

use dendri_assets::AssetCatalog;
use dendri_ast::{
    Assumption, AssumptionPolicy, AuthoringLanguage, Board, BoardLayout, Comment, CommentAnchor,
    CommentOrigin, CommentPlacement, CommentStyle, ExecutionKind, Project, ProjectMeta, Wire,
    WireSignal,
};
use dendri_frontend_core::{
    BoardContext, BoardProgramBundle, LanguageFrontend, contains_banned_magic_comment,
    verify_frontend_roundtrip,
};
use dendri_lang_cpp::CppFrontend;
use dendri_lang_ladder::LadderFrontend;
use dendri_lang_micropython::MicropythonFrontend;
use dendri_lang_rust::RustFrontend;
use dendri_lang_sfc::SfcFrontend;
use dendri_lang_st::StFrontend;
use dendri_sim_kernel::{InputTimeline, KernelConfig, SimKernel};
use dendri_span::{ErrorCode, Span};
use dendri_sync::{BoardDoc, ExportScope, SyncEditError, SyncEngine, ViewProjection};
use dendri_validate::{ValidateOptions, validate_project};
use dendri_vm::{BoardVm, ElectricalDigitalLevel, MemoryBoardIo, Value, VmConfig};
use std::path::PathBuf;

fn workspace_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn load_live_catalog() -> AssetCatalog {
    let root = workspace_root();
    let loaded = AssetCatalog::load_validated(&root, &root.join("assets"));
    assert!(
        loaded.is_ok(),
        "live certified AssetCatalog must load with 0 errors: {:?}",
        loaded.as_ref().err()
    );
    match loaded {
        Ok(cat) => cat,
        Err(_) => unreachable!(),
    }
}

fn make_board(
    id: &str,
    profile: &str,
    authoring_language: AuthoringLanguage,
    execution: ExecutionKind,
    scan_period_us: Option<u64>,
    bundle: &BoardProgramBundle,
) -> Board {
    Board {
        id: id.to_owned(),
        profile: profile.to_owned(),
        authoring_language,
        execution,
        scan_period_us,
        layout: BoardLayout::default(),
        program: bundle.program.clone(),
        comments: bundle.comments.clone(),
        assumptions: bundle.assumptions.clone(),
        presentation: bundle.presentation.clone(),
        span: Span::default(),
    }
}

fn single_board_project(name: &str, requires: Vec<&str>, board: Board) -> Project {
    Project {
        hmi: None,
        source: None,
        meta: ProjectMeta {
            asl_version: dendri_ast::ASL_VERSION.to_owned(),
            requires: requires.into_iter().map(str::to_owned).collect(),
            name: name.to_owned(),
            author: "DendriForge".to_owned(),
            description: "Wave 2/3 Golden Equivalence Scenario".to_owned(),
        },
        libraries: Vec::new(),
        packs: Vec::new(),
        comments: Vec::new(),
        boards: vec![board],
        components: Vec::new(),
        wires: Vec::new(),
    }
}

fn assert_valid_project(project: &Project, catalog: &AssetCatalog) {
    let bag = validate_project(project, catalog, &ValidateOptions::default());
    assert!(
        !bag.has_errors(),
        "project `{}` failed dendri-validate against live AssetCatalog:\n{:#?}",
        project.meta.name,
        bag.all()
    );
}

fn run_latch_vm(
    board: &Board,
    ctx: &BoardContext,
    start_pin: &str,
    stop_pin: &str,
    out_pin: &str,
    timeline: &[(bool, bool)],
) -> Vec<bool> {
    let cfg = VmConfig {
        codecs: ctx.codecs.clone(),
        ..VmConfig::default()
    };
    let compiled = BoardVm::new(board, cfg);
    assert!(
        compiled.is_ok(),
        "compile BoardVm failed: {:?}",
        compiled.as_ref().err()
    );
    let Ok(mut vm) = compiled else {
        unreachable!();
    };
    let mut io = MemoryBoardIo::default();
    let mut trace = Vec::with_capacity(timeline.len());

    for &(start, stop) in timeline {
        io.set_digital_in(start_pin, start);
        io.set_digital_in(stop_pin, stop);
        match board.execution {
            ExecutionKind::Cooperative => {
                let res = vm.step_cooperative(10_000, &mut io);
                assert!(res.is_ok(), "step cooperative failed: {:?}", res.err());
            }
            ExecutionKind::PlcScan => {
                let res = vm.run_plc_scan(10_000, &mut io);
                assert!(res.is_ok(), "run plc scan failed: {:?}", res.err());
            }
            other => {
                assert!(
                    matches!(other, ExecutionKind::Cooperative | ExecutionKind::PlcScan),
                    "unexpected execution kind: {other:?}"
                );
            }
        }
        trace.push(io.digital_outputs.get(out_pin).copied().unwrap_or(false));
    }
    trace
}

// ---------------------------------------------------------------------------
// Scenario 1: 6-Language Golden Equivalence (C++ = ST = Ladder = SFC = MicroPython = Rust)
// ---------------------------------------------------------------------------

#[test]
fn scenario_1_six_language_golden_equivalence_matches_independent_oracle() {
    let catalog = load_live_catalog();
    let cpp_fe = CppFrontend::new();
    let st_fe = StFrontend::new();
    let lad_fe = LadderFrontend::new();
    let sfc_fe = SfcFrontend::new();
    let mpy_fe = MicropythonFrontend::new();
    let rust_fe = RustFrontend::new();

    let uno_ctx = BoardContext::arduino_uno_r3("uno_eq");
    let plc_ctx = BoardContext::plc_1200_open_1214("plc_eq");
    let esp_ctx = BoardContext::esp32_devkitc_v4("esp_eq");
    let pico_ctx = BoardContext::raspberry_pi_pico("pico_eq");

    // Seal-in motor latch: Out = (Start OR Out) AND NOT Stop
    let cpp_src = r#"#include <Arduino.h>
#define StartBtn 2
#define StopBtn 3
#define MotorOut 13

bool latch = false;

void setup() {
  pinMode(StartBtn, INPUT);
  pinMode(StopBtn, INPUT);
  pinMode(MotorOut, OUTPUT);
}

void loop() {
  latch = (digitalRead(StartBtn) || latch) && !digitalRead(StopBtn);
  digitalWrite(MotorOut, latch);
}
"#;

    let st_src = r#"VAR_GLOBAL
    StartBtn AT %IX0.0 : BOOL;
    StopBtn AT %IX0.1 : BOOL;
    MotorOut AT %QX0.0 : BOOL;
    latch : BOOL := FALSE;
END_VAR

PROGRAM OB_MAIN
    latch := (StartBtn OR latch) AND NOT StopBtn;
    MotorOut := latch;
END_PROGRAM
"#;

    let lad_src = r#"VAR_GLOBAL
    StartBtn AT %IX0.0 : BOOL;
    StopBtn AT %IX0.1 : BOOL;
    MotorOut AT %QX0.0 : BOOL;
END_VAR

NETWORK OB_MAIN
    RUNG 0 (n_r0): BRANCH @(0, 0, n_or) { | | StartBtn @(0, 0, n_c1) || | | MotorOut @(1, 0, n_c2) } -- |/| StopBtn @(0, 1, n_stop) -- ( ) MotorOut @(0, 2, n_coil);
END_NETWORK
"#;

    let sfc_src = r#"VAR_GLOBAL
    StartBtn AT %IX0.0 : BOOL;
    StopBtn AT %IX0.1 : BOOL;
    MotorOut AT %QX0.0 : BOOL;
END_VAR

SFC_CHART OB_MAIN
    INITIAL_STEP Stopped:
    END_STEP

    STEP Running:
        N: MotorOut;
    END_STEP

    TRANSITION T_start PRIORITY 0 FROM Stopped TO Running := StartBtn AND NOT StopBtn;
    END_TRANSITION

    TRANSITION T_stop PRIORITY 0 FROM Running TO Stopped := StopBtn;
    END_TRANSITION
END_SFC_CHART
"#;

    let mpy_src = r#"from machine import Pin

start_btn = Pin(4, Pin.IN)
stop_btn = Pin(5, Pin.IN)
motor_out = Pin(2, Pin.OUT)
latch: bool = False

def loop():
    global latch
    latch = (start_btn.value() or latch) and (not stop_btn.value())
    motor_out.value(latch)
"#;

    let rust_src = r#"use dendri_hal::prelude::*;

pub struct Program {
    pub start_btn: PinIn,
    pub stop_btn: PinIn,
    pub motor_out: PinOut,
    pub latch: bool,
}

impl Program {
    pub fn new() -> Self {
        Self {
            start_btn: PinIn::new(PinId::Gp15, Pull::None),
            stop_btn: PinIn::new(PinId::Gp16, Pull::None),
            motor_out: PinOut::new(PinId::Gp25),
            latch: false,
        }
    }

    pub fn loop_tick(&mut self) {
        self.latch = (self.start_btn.read() || self.latch) && !self.stop_btn.read();
        self.motor_out.write(self.latch);
    }
}
"#;

    let cpp_bundle = cpp_fe.parse(cpp_src, &uno_ctx).expect("parse C++").value;
    let st_bundle = st_fe.parse(st_src, &plc_ctx).expect("parse ST").value;
    let lad_bundle = lad_fe
        .parse_and_validate(lad_src, &plc_ctx)
        .expect("parse Ladder")
        .value;
    let sfc_bundle = sfc_fe.parse(sfc_src, &plc_ctx).expect("parse SFC").value;
    let mpy_bundle = mpy_fe
        .parse(mpy_src, &esp_ctx)
        .expect("parse MicroPython")
        .value;
    let rust_bundle = rust_fe
        .parse(rust_src, &pico_ctx)
        .expect("parse Rust HAL")
        .value;

    // 1a. Verify LOSSLESS_ASL roundtrip & zero banned magic comments across ALL 6 frontends
    verify_frontend_roundtrip(&cpp_fe, &cpp_bundle, &uno_ctx).expect("C++ LOSSLESS_ASL");
    verify_frontend_roundtrip(&st_fe, &st_bundle, &plc_ctx).expect("ST LOSSLESS_ASL");
    verify_frontend_roundtrip(&lad_fe, &lad_bundle, &plc_ctx).expect("Ladder LOSSLESS_ASL");
    verify_frontend_roundtrip(&sfc_fe, &sfc_bundle, &plc_ctx).expect("SFC LOSSLESS_ASL");
    verify_frontend_roundtrip(&mpy_fe, &mpy_bundle, &esp_ctx).expect("MicroPython LOSSLESS_ASL");
    verify_frontend_roundtrip(&rust_fe, &rust_bundle, &pico_ctx).expect("Rust LOSSLESS_ASL");

    assert!(!contains_banned_magic_comment(
        &mpy_fe.emit(&mpy_bundle, &esp_ctx).expect("emit mpy").value
    ));
    assert!(!contains_banned_magic_comment(
        &rust_fe
            .emit(&rust_bundle, &pico_ctx)
            .expect("emit rust")
            .value
    ));

    let cpp_board = make_board(
        "uno_eq",
        "arduino-uno-r3",
        AuthoringLanguage::Cpp,
        ExecutionKind::Cooperative,
        None,
        &cpp_bundle,
    );
    let st_board = make_board(
        "plc_eq",
        "plc-1200-open-1214",
        AuthoringLanguage::St,
        ExecutionKind::PlcScan,
        Some(10_000),
        &st_bundle,
    );
    let lad_board = make_board(
        "plc_eq",
        "plc-1200-open-1214",
        AuthoringLanguage::Ladder,
        ExecutionKind::PlcScan,
        Some(10_000),
        &lad_bundle,
    );
    let sfc_board = make_board(
        "plc_eq",
        "plc-1200-open-1214",
        AuthoringLanguage::Sfc,
        ExecutionKind::PlcScan,
        Some(10_000),
        &sfc_bundle,
    );
    let mpy_board = make_board(
        "esp_eq",
        "esp32-devkitc-v4",
        AuthoringLanguage::Micropython,
        ExecutionKind::Cooperative,
        None,
        &mpy_bundle,
    );
    let rust_board = make_board(
        "pico_eq",
        "raspberry-pi-pico",
        AuthoringLanguage::Rust,
        ExecutionKind::Cooperative,
        None,
        &rust_bundle,
    );

    // 1b. Validate every single board against live certified AssetCatalog
    for board in [
        &cpp_board,
        &st_board,
        &lad_board,
        &sfc_board,
        &mpy_board,
        &rust_board,
    ] {
        let proj = single_board_project(&board.id, vec!["asl-core@1"], board.clone());
        assert_valid_project(&proj, &catalog);
    }

    // 1c. Deterministic stepped timeline:
    // (Start, Stop):
    // 0: (false, false) -> false
    // 1: (true,  false) -> true  (latch engages)
    // 2: (false, false) -> true  (seal-in holds)
    // 3: (true,  true)  -> false (Stop dominates Start)
    // 4: (false, false) -> false (remains off)
    // 5: (true,  false) -> true  (re-engages)
    // 6: (false, true)  -> false (stops cleanly)
    let timeline = [
        (false, false),
        (true, false),
        (false, false),
        (true, true),
        (false, false),
        (true, false),
        (false, true),
    ];
    let oracle = vec![false, true, true, false, false, true, false];

    let cpp_trace = run_latch_vm(&cpp_board, &uno_ctx, "D2", "D3", "D13", &timeline);
    let st_trace = run_latch_vm(&st_board, &plc_ctx, "Ia.0", "Ia.1", "Qa.0", &timeline);
    let lad_trace = run_latch_vm(&lad_board, &plc_ctx, "Ia.0", "Ia.1", "Qa.0", &timeline);
    let sfc_trace = run_latch_vm(&sfc_board, &plc_ctx, "Ia.0", "Ia.1", "Qa.0", &timeline);
    let mpy_trace = run_latch_vm(&mpy_board, &esp_ctx, "GPIO4", "GPIO5", "GPIO2", &timeline);
    let rust_trace = run_latch_vm(&rust_board, &pico_ctx, "GP15", "GP16", "GP25", &timeline);

    assert_eq!(cpp_trace, oracle, "C++ trace mismatch");
    assert_eq!(st_trace, oracle, "ST trace mismatch");
    assert_eq!(lad_trace, oracle, "Ladder trace mismatch");
    assert_eq!(sfc_trace, oracle, "GRAFCET/SFC trace mismatch");
    assert_eq!(mpy_trace, oracle, "MicroPython trace mismatch");
    assert_eq!(rust_trace, oracle, "Rust HAL trace mismatch");
}

// ---------------------------------------------------------------------------
// Scenario 2: Cross-Language Non-Destructive BoardDoc Sync (MicroPython <-> Rust)
// ---------------------------------------------------------------------------

#[test]
fn scenario_2_non_destructive_sync_micropython_and_rust_preserves_comments_assumptions_and_foreign()
{
    let catalog = load_live_catalog();
    let mpy_fe = MicropythonFrontend::new();
    let rust_fe = RustFrontend::new();
    let engine = SyncEngine::new();
    let esp_ctx = BoardContext::esp32_devkitc_v4("esp_sync");

    let initial_mpy = r#"# Controle de bomba: proteção 3,3V
from machine import Pin
import gc

btn = Pin(4, Pin.IN, Pin.PULL_UP)
led = Pin(2, Pin.OUT)
ticks: int = 0

def setup():
    led.value(0)

def loop():
    global ticks
    ticks = ticks + 1
    led.value(not btn.value())
"#;

    let parsed = mpy_fe
        .parse(initial_mpy, &esp_ctx)
        .expect("parse initial MicroPython");
    let mut board = make_board(
        "esp_sync",
        "esp32-devkitc-v4",
        AuthoringLanguage::Micropython,
        ExecutionKind::Cooperative,
        None,
        &parsed.value,
    );
    let foreign_node_id = match board.program.types.first() {
        Some(dendri_ast::TypeDecl::Foreign { id, .. }) => id.clone(),
        other => panic!("expected Foreign import gc decl, got {other:?}"),
    };
    let assumption = Assumption {
        node: foreign_node_id,
        expr_ordinal: None,
        policy: AssumptionPolicy::NoEffect,
        value: None,
        note: "import gc modeled as no-op during cross-language sync verification".to_owned(),
        span: Span::default(),
    };
    board.assumptions.push(assumption.clone());
    board.comments.push(Comment {
        id: "c_board_note".to_owned(),
        anchor: CommentAnchor::Board {
            id: "esp_sync".to_owned(),
        },
        placement: CommentPlacement::Header,
        token_ordinal: None,
        text: " Atenção: saída ativa em nível alto".to_owned(),
        origin: CommentOrigin {
            language: "micropython".to_owned(),
            style: CommentStyle::Line,
        },
        span: Span::default(),
    });

    let mut doc = BoardDoc::new(board);

    // 2a. Cross-language export of MicroPython Foreign (`import gc`) to Rust MUST be blocked by default!
    let blocked = engine
        .export_view(&doc, ExportScope::Board, &rust_fe, &esp_ctx, false)
        .expect_err("cross-language export of Foreign(F0) must block without allow_foreign");
    assert!(
        blocked
            .iter()
            .any(|d| d.code == ErrorCode::ErrForeignExportBlocked),
        "expected ERR_FOREIGN_EXPORT_BLOCKED, got {blocked:?}"
    );

    // 2b. With allow_foreign = true, Rust view exports cleanly with demarcated NOT TRANSLATED marker
    let allowed_rust = engine
        .export_view(&doc, ExportScope::Board, &rust_fe, &esp_ctx, true)
        .expect("allow_foreign=true must export Rust cleanly");
    assert!(allowed_rust.value.contains("NOT TRANSLATED"));
    assert!(
        allowed_rust
            .value
            .contains("Atenção: saída ativa em nível alto")
    );

    // 2c. Same-language MicroPython export is NEVER blocked even with allow_foreign = false
    let same_mpy = engine
        .export_view(&doc, ExportScope::Board, &mpy_fe, &esp_ctx, false)
        .expect("same-language export must never block Foreign");
    assert!(same_mpy.value.contains("import gc"));
    assert!(!same_mpy.value.contains("NOT TRANSLATED"));

    // 2d. Edit OB_MAIN via RustFrontend without clobbering OB_STARTUP, assumptions, or comments
    let rust_pou_edit = r#"use dendri_hal::prelude::*;

pub struct Program {
    pub btn: PinIn,
    pub led: PinOut,
    pub ticks: i32,
}

impl Program {
    pub fn new() -> Self {
        Self {
            btn: PinIn::new(PinId::Gpio4, Pull::Up),
            led: PinOut::new(PinId::Gpio2),
            ticks: 0,
        }
    }

    pub fn loop_tick(&mut self) {
        self.ticks = self.ticks + 2;
        self.led.write(!self.btn.read());
    }
}
"#;
    let r1 = engine
        .apply_view_edit(
            &mut doc,
            "rust:OB_MAIN",
            rust_pou_edit,
            &rust_fe,
            &esp_ctx,
            &catalog,
        )
        .expect("apply Rust view edit");
    assert_eq!(r1.revision, 1);
    assert_eq!(doc.board.assumptions, vec![assumption]);
    assert!(
        doc.board
            .comments
            .iter()
            .any(|c| c.text.contains("Atenção: saída ativa em nível alto")),
        "board header comment must survive cross-language edit"
    );
    assert!(
        doc.board
            .program
            .pous
            .iter()
            .any(|p| p.name == "OB_STARTUP"),
        "OB_STARTUP must not be clobbered when editing OB_MAIN in Rust view"
    );

    // 2e. Syntax error in Rust retains dirty buffer without modifying BoardDoc or revision
    let rev_before = doc.revision();
    let broken_rust = "pub struct Program { SYNTAX_ERR";
    let err = engine
        .apply_view_edit(
            &mut doc,
            "rust:OB_MAIN",
            broken_rust,
            &rust_fe,
            &esp_ctx,
            &catalog,
        )
        .expect_err("syntax error must be rejected");
    assert!(matches!(err, SyncEditError::ParseFailed { .. }));
    assert_eq!(doc.revision(), rev_before);
    match engine
        .project_view_or_dirty(
            &doc,
            "rust:OB_MAIN",
            ExportScope::Board,
            &rust_fe,
            &esp_ctx,
            true,
        )
        .expect("project dirty buffer")
    {
        ViewProjection::Dirty(buf) => assert_eq!(buf.source, broken_rust),
        ViewProjection::Clean(_) => panic!("dirty buffer must be preserved on syntax error"),
    }

    // 2f. Undo restores revision cleanly while retaining dirty buffer
    let undone = engine.undo(&mut doc).expect("undo");
    assert_eq!(undone.revision, rev_before + 1);
    assert!(doc.has_dirty_buffer("rust:OB_MAIN"));
}

// ---------------------------------------------------------------------------
// Scenario 3: 4-Board Heterogeneous Cell (Uno 5V + PLC 24V + ESP32 3.3V MPy + Pico 3.3V Rust)
// ---------------------------------------------------------------------------

#[test]
fn scenario_3_four_board_heterogeneous_cell_voltage_safety_and_sim_kernel_oracle() {
    let catalog = load_live_catalog();
    let cpp_fe = CppFrontend::new();
    let st_fe = StFrontend::new();
    let mpy_fe = MicropythonFrontend::new();
    let rust_fe = RustFrontend::new();

    let uno_ctx = BoardContext::arduino_uno_r3("uno_5v");
    let plc_ctx = BoardContext::plc_1200_open_1214("plc_24v");
    let esp_ctx = BoardContext::esp32_devkitc_v4("esp_mpy");
    let pico_ctx = BoardContext::raspberry_pi_pico("pico_rust");

    // Uno (5V C++): mirrors D2 -> D13
    let uno_bundle = cpp_fe
        .parse(
            r#"#include <Arduino.h>
#define InPin 2
#define OutPin 13
void setup() { pinMode(InPin, INPUT); pinMode(OutPin, OUTPUT); }
void loop() { digitalWrite(OutPin, digitalRead(InPin)); }
"#,
            &uno_ctx,
        )
        .expect("uno C++")
        .value;

    // PLC (24V ST): mirrors Ia.0 -> Qa.0
    let plc_bundle = st_fe
        .parse(
            r#"VAR_GLOBAL
    RunCmd AT %IX0.0 : BOOL;
    LampOut AT %QX0.0 : BOOL;
END_VAR
PROGRAM OB_MAIN
    LampOut := RunCmd;
END_PROGRAM
"#,
            &plc_ctx,
        )
        .expect("plc ST")
        .value;

    // ESP32 (3.3V MicroPython): reads GPIO4 -> drives GPIO2 (wired to Pico GP14!)
    let esp_bundle = mpy_fe
        .parse(
            r#"from machine import Pin
sensor_in = Pin(4, Pin.IN)
link_out = Pin(2, Pin.OUT)
def loop():
    link_out.value(sensor_in.value())
"#,
            &esp_ctx,
        )
        .expect("esp MicroPython")
        .value;

    // Pico (3.3V Rust HAL): reads GP15 (from ESP32 GPIO2) -> drives GP25
    let pico_bundle = rust_fe
        .parse(
            r#"use dendri_hal::prelude::*;
pub struct Program {
    pub link_in: PinIn,
    pub status_led: PinOut,
}
impl Program {
    pub fn new() -> Self {
        Self {
            link_in: PinIn::new(PinId::Gp15, Pull::None),
            status_led: PinOut::new(PinId::Gp25),
        }
    }
    pub fn loop_tick(&mut self) {
        self.status_led.write(self.link_in.read());
    }
}
"#,
            &pico_ctx,
        )
        .expect("pico Rust")
        .value;

    let uno_board = make_board(
        "uno_5v",
        "arduino-uno-r3",
        AuthoringLanguage::Cpp,
        ExecutionKind::Cooperative,
        None,
        &uno_bundle,
    );
    let plc_board = make_board(
        "plc_24v",
        "plc-1200-open-1214",
        AuthoringLanguage::St,
        ExecutionKind::PlcScan,
        Some(10_000),
        &plc_bundle,
    );
    let esp_board = make_board(
        "esp_mpy",
        "esp32-devkitc-v4",
        AuthoringLanguage::Micropython,
        ExecutionKind::Cooperative,
        None,
        &esp_bundle,
    );
    let pico_board = make_board(
        "pico_rust",
        "raspberry-pi-pico",
        AuthoringLanguage::Rust,
        ExecutionKind::Cooperative,
        None,
        &pico_bundle,
    );

    // 3a. Negative voltage-domain guard: 5V Uno -> 3.3V ESP32 MUST trigger ErrUnsafeVoltageDomain
    let bad_5v_3v3 = Project {
        hmi: None,
        source: None,
        meta: ProjectMeta {
            asl_version: dendri_ast::ASL_VERSION.to_owned(),
            requires: vec!["asl-core@1".to_owned()],
            name: "unsafe_5v_to_3v3".to_owned(),
            author: "DendriForge".to_owned(),
            description: "Negative 5V -> 3.3V wire guard".to_owned(),
        },
        libraries: Vec::new(),
        packs: Vec::new(),
        comments: Vec::new(),
        boards: vec![uno_board.clone(), esp_board.clone()],
        components: Vec::new(),
        wires: vec![Wire {
            id: "w_bad_5v_3v3".to_owned(),
            from: "uno_5v.D13".to_owned(),
            to: "esp_mpy.GPIO4".to_owned(),
            signal: WireSignal::Digital,
            waypoints: Vec::new(),
            span: Span::default(),
        }],
    };
    let bad_bag = validate_project(&bad_5v_3v3, &catalog, &ValidateOptions::default());
    assert!(
        bad_bag
            .all()
            .iter()
            .any(|d| d.code == ErrorCode::ErrUnsafeVoltageDomain),
        "direct 5V Uno -> 3.3V ESP32 wire must trigger ErrUnsafeVoltageDomain"
    );

    // 3b. Valid 4-board cell: 3.3V ESP32.GPIO2 -> 3.3V Pico.GP14 + independent 5V Uno & 24V PLC
    let cell = Project {
        hmi: None,
        source: None,
        meta: ProjectMeta {
            asl_version: dendri_ast::ASL_VERSION.to_owned(),
            requires: vec!["asl-core@1".to_owned()],
            name: "wave3_four_board_heterogeneous_cell".to_owned(),
            author: "DendriForge".to_owned(),
            description: "4-board C++ + ST + MicroPython + Rust co-simulation".to_owned(),
        },
        libraries: Vec::new(),
        packs: Vec::new(),
        comments: Vec::new(),
        boards: vec![uno_board, plc_board, esp_board, pico_board],
        components: Vec::new(),
        wires: vec![Wire {
            id: "w_3v3_esp_to_pico".to_owned(),
            from: "esp_mpy.GPIO2".to_owned(),
            to: "pico_rust.GP15".to_owned(),
            signal: WireSignal::Digital,
            waypoints: Vec::new(),
            span: Span::default(),
        }],
    };
    assert_valid_project(&cell, &catalog);

    let mut timeline = InputTimeline::new();
    timeline.push_digital(0, "uno_5v", "D2", ElectricalDigitalLevel::Low);
    timeline.push_digital(0, "plc_24v", "Ia.0", ElectricalDigitalLevel::Low);
    timeline.push_digital(0, "esp_mpy", "GPIO4", ElectricalDigitalLevel::Low);
    timeline.push_digital(20_000, "uno_5v", "D2", ElectricalDigitalLevel::High);
    timeline.push_digital(20_000, "plc_24v", "Ia.0", ElectricalDigitalLevel::High);
    timeline.push_digital(20_000, "esp_mpy", "GPIO4", ElectricalDigitalLevel::High);
    timeline.push_digital(60_000, "esp_mpy", "GPIO4", ElectricalDigitalLevel::Low);
    timeline.push_digital(80_000, "uno_5v", "D2", ElectricalDigitalLevel::Low);
    timeline.push_digital(80_000, "plc_24v", "Ia.0", ElectricalDigitalLevel::Low);

    let mut kernel = SimKernel::new(&cell, KernelConfig::default(), timeline)
        .expect("construct 4-board SimKernel");
    kernel.boot().expect("boot 4-board SimKernel");

    let mut trace = Vec::new();
    for t_us in [10_000u64, 45_000, 75_000, 110_000] {
        kernel.run_until(t_us).expect("advance 4-board kernel");
        let snap = kernel.snapshot();
        let read = |b: &str, p: &str| {
            snap.boards
                .get(b)
                .and_then(|bs| bs.digital_outputs.get(p))
                .copied()
                .unwrap_or(false)
        };
        trace.push((
            read("uno_5v", "D13"),
            read("plc_24v", "Qa.0"),
            read("esp_mpy", "GPIO2"),
            read("pico_rust", "GP25"),
        ));
    }

    // Independent analytical oracle: (uno.D13, plc.Qa.0, esp.GPIO2, pico.GP25)
    assert_eq!(
        trace,
        vec![
            (false, false, false, false),
            (true, true, true, true),
            (true, true, false, false),
            (false, false, false, false),
        ],
        "4-board heterogeneous cell trace must match independent oracle bit-for-bit"
    );
}

// ---------------------------------------------------------------------------
// Scenario 4: Cross-Language `asl-oop@1` Equivalence (ST = MicroPython = Rust)
// ---------------------------------------------------------------------------

#[test]
fn scenario_4_cross_language_asl_oop_v1_equivalence_st_micropython_rust() {
    let catalog = load_live_catalog();
    let st_fe = StFrontend::new();
    let mpy_fe = MicropythonFrontend::new();
    let rust_fe = RustFrontend::new();

    let plc_ctx = BoardContext::plc_1200_open_1214("plc_oop");
    let esp_ctx = BoardContext::esp32_devkitc_v4("esp_oop");
    let pico_ctx = BoardContext::raspberry_pi_pico("pico_oop");

    let st_src = r#"INTERFACE IMotor
    METHOD PUBLIC SetSpeed : DINT
        VAR_INPUT
            rpm : DINT;
        END_VAR
    END_METHOD
END_INTERFACE

FUNCTION_BLOCK DcMotor IMPLEMENTS IMotor
    VAR
        speed : DINT := 0;
        max_speed : DINT := 100;
    END_VAR

    METHOD PUBLIC SetSpeed : DINT
        VAR_INPUT
            rpm : DINT;
        END_VAR
        IF rpm > THIS.max_speed THEN
            THIS.speed := THIS.max_speed;
        ELSE
            THIS.speed := rpm;
        END_IF;
        SetSpeed := THIS.speed;
    END_METHOD
END_FUNCTION_BLOCK

VAR_GLOBAL
    RunIn AT %IX0.0 : BOOL;
    MotorOut AT %QX0.0 : BOOL;
    drive : DcMotor;
    last_rpm : DINT := 0;
END_VAR

PROGRAM OB_MAIN
    IF RunIn THEN
        last_rpm := drive.SetSpeed(rpm := 150);
    ELSE
        last_rpm := drive.SetSpeed(rpm := 40);
    END_IF;
    MotorOut := last_rpm >= 100;
END_PROGRAM
"#;

    let mpy_src = r#"from typing import Protocol
from machine import Pin

class IMotor(Protocol):
    def SetSpeed(self, rpm: int) -> int:
        pass

class DcMotor(IMotor):
    def __init__(self):
        self.speed: int = 0
        self.max_speed: int = 100

    def SetSpeed(self, rpm: int) -> int:
        if rpm > self.max_speed:
            self.speed = self.max_speed
        else:
            self.speed = rpm
        return self.speed

run_in = Pin(4, Pin.IN)
motor_out = Pin(2, Pin.OUT)
drive = DcMotor()
last_rpm: int = 0

def loop():
    global last_rpm
    if run_in.value():
        last_rpm = drive.SetSpeed(150)
    else:
        last_rpm = drive.SetSpeed(40)
    motor_out.value(last_rpm >= 100)
"#;

    let rust_src = r#"use dendri_hal::prelude::*;

pub trait IMotor {
    fn SetSpeed(&mut self, rpm: i32) -> i32;
}

pub struct DcMotor {
    pub speed: i32,
    pub max_speed: i32,
}

impl Default for DcMotor {
    fn default() -> Self {
        Self {
            speed: 0,
            max_speed: 100,
        }
    }
}

impl IMotor for DcMotor {
    fn SetSpeed(&mut self, rpm: i32) -> i32 {
        if rpm > self.max_speed {
            self.speed = self.max_speed;
        } else {
            self.speed = rpm;
        }
        return self.speed;
    }
}

pub struct Program {
    pub run_in: PinIn,
    pub motor_out: PinOut,
    pub drive: DcMotor,
    pub last_rpm: i32,
}

impl Program {
    pub fn new() -> Self {
        Self {
            run_in: PinIn::new(PinId::Gp15, Pull::None),
            motor_out: PinOut::new(PinId::Gp25),
            drive: DcMotor::default(),
            last_rpm: 0,
        }
    }

    pub fn loop_tick(&mut self) {
        if self.run_in.read() {
            self.last_rpm = self.drive.SetSpeed(150);
        } else {
            self.last_rpm = self.drive.SetSpeed(40);
        }
        self.motor_out.write(self.last_rpm >= 100);
    }
}
"#;

    let st_bundle = st_fe.parse(st_src, &plc_ctx).expect("parse ST OOP").value;
    let mpy_bundle = mpy_fe
        .parse(mpy_src, &esp_ctx)
        .expect("parse MicroPython OOP")
        .value;
    let rust_bundle = rust_fe
        .parse(rust_src, &pico_ctx)
        .expect("parse Rust OOP")
        .value;

    let st_board = make_board(
        "plc_oop",
        "plc-1200-open-1214",
        AuthoringLanguage::St,
        ExecutionKind::PlcScan,
        Some(10_000),
        &st_bundle,
    );
    let mpy_board = make_board(
        "esp_oop",
        "esp32-devkitc-v4",
        AuthoringLanguage::Micropython,
        ExecutionKind::Cooperative,
        None,
        &mpy_bundle,
    );
    let rust_board = make_board(
        "pico_oop",
        "raspberry-pi-pico",
        AuthoringLanguage::Rust,
        ExecutionKind::Cooperative,
        None,
        &rust_bundle,
    );

    for board in [&st_board, &mpy_board, &rust_board] {
        let proj = single_board_project(&board.id, vec!["asl-core@1", "asl-oop@1"], board.clone());
        assert_valid_project(&proj, &catalog);
    }

    let run_oop_trace = |board: &Board, ctx: &BoardContext, in_pin: &str, out_pin: &str| {
        let cfg = VmConfig {
            codecs: ctx.codecs.clone(),
            ..VmConfig::default()
        };
        let mut vm = BoardVm::new(board, cfg).expect("compile OOP VM");
        let mut io = MemoryBoardIo::default();
        let mut out = Vec::new();
        for high in [false, true, true, false] {
            io.set_digital_in(in_pin, high);
            match board.execution {
                ExecutionKind::Cooperative => {
                    vm.step_cooperative(10_000, &mut io).expect("step");
                }
                ExecutionKind::PlcScan => {
                    vm.run_plc_scan(10_000, &mut io).expect("scan");
                }
                other => panic!("unexpected: {other:?}"),
            }
            let rpm = match vm.get_global("last_rpm") {
                Some(Value::Dint(v)) => *v,
                other => panic!("expected Dint last_rpm, got {other:?}"),
            };
            let pin = io.digital_outputs.get(out_pin).copied().unwrap_or(false);
            out.push((rpm, pin));
        }
        out
    };

    let oracle = vec![(40, false), (100, true), (100, true), (40, false)];
    assert_eq!(run_oop_trace(&st_board, &plc_ctx, "Ia.0", "Qa.0"), oracle);
    assert_eq!(
        run_oop_trace(&mpy_board, &esp_ctx, "GPIO4", "GPIO2"),
        oracle
    );
    assert_eq!(
        run_oop_trace(&rust_board, &pico_ctx, "GP15", "GP25"),
        oracle
    );
}
