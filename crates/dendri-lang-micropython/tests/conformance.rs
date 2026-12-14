//! Shared conformance suite for the Wave 2 MicroPython frontend (`dendri-lang-micropython`).
//!
//! Every `evidence_test` referenced in `src/matrix.rs` is defined and verified here against:
//! - `LOSSLESS_ASL` (`parse(emit(M)) == M`) on certified `esp32-devkitc-v4` & `raspberry-pi-pico`
//! - `dendri-validate` (using `MemoryProfileCatalog::builtin_reference()`)
//! - `dendri-vm` real execution (`BoardVm`, including `asl-oop@1` classes & protocols)
//! - `ADR-027` comments (`C1–C5`) + hostile corpus (`C3`) + zero banned magic comments (`ADR-020`)
//! - Three-level `Foreign(F0)` preservation + cross-language export guard
//! - Ladder (`PouBody::Network`) & GRAFCET (`PouBody::Chart`) derived projection
//! - `proptest` randomized round-trip & exhaustive frozen `ErrorCode` negative fixtures.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic
)]

use dendri_ast::{
    ASL_ANALOG_FULL_SCALE, ActionQualifier, AuthoringLanguage, Board, BoardLayout, BoardProgram,
    CallArg, ChannelRange, CommentEncoding, DataDecl, ExecutionKind, Expr, ExprKind,
    HardwareBinding, HardwareKind, LValue, LadderCell, LadderCellKind, LadderCoilKind,
    LadderContactKind, LadderNetwork, LadderRung, Literal, NodeId, ObKind, Pou, PouBody, PouKind,
    Project, ProjectMeta, PullMode, ScalarType, SfcAction, SfcChart, SfcStep, SfcTransition,
    SignalKind, Stmt, StmtKind, StorageScope, TypeRef,
};
use dendri_frontend_core::{
    BoardContext, BoardProgramBundle, LanguageFrontend, LanguageId, ReducedRationalPlan,
    assert_c1_multiset_invariant, assert_c4_reimport_idempotence, assert_c5_comment_fields,
    assert_lossless_asl, contains_banned_magic_comment, verify_frontend_roundtrip,
    verify_hostile_corpus_on_frontend,
};
use dendri_lang_micropython::MicropythonFrontend;
use dendri_span::{ErrorCode, Span};
use dendri_validate::{MemoryProfileCatalog, ValidateOptions, validate_project};
use dendri_vm::{BoardVm, MemoryBoardIo, VmConfig};
use proptest::prelude::*;
use std::collections::BTreeMap;

fn wrap_in_project(
    board_id: &str,
    profile: &str,
    bundle: &BoardProgramBundle,
    requires: Vec<String>,
) -> Project {
    Project {
        hmi: None,
        source: None,
        meta: ProjectMeta {
            asl_version: dendri_ast::ASL_VERSION.to_owned(),
            requires,
            name: "mpy-conformance".to_owned(),
            author: "dendriForge".to_owned(),
            description: "Wave 2 MicroPython conformance fixture".to_owned(),
        },
        libraries: Vec::new(),
        packs: Vec::new(),
        comments: Vec::new(),
        boards: vec![Board {
            id: board_id.to_owned(),
            profile: profile.to_owned(),
            authoring_language: AuthoringLanguage::Micropython,
            execution: ExecutionKind::Cooperative,
            scan_period_us: None,
            layout: BoardLayout::default(),
            program: bundle.program.clone(),
            comments: bundle.comments.clone(),
            assumptions: bundle.assumptions.clone(),
            presentation: bundle.presentation.clone(),
            span: Span::default(),
        }],
        components: Vec::new(),
        wires: Vec::new(),
    }
}

#[test]
fn mpy_roundtrip_esp32_and_pico_machine_io() {
    let fe = MicropythonFrontend::new();
    let esp_src = "\
# ESP32 button + LED + ADC + PWM + IRQ demo
from machine import Pin, ADC, PWM
import time

led = Pin(2, Pin.OUT)
btn = Pin(4, Pin.IN, Pin.PULL_UP)
pot = ADC(Pin(32))
motor_pwm = PWM(Pin(18), freq=1000)

press_count: int = 0
level: int = 0

def on_btn(_pin) -> None:
    global press_count
    press_count = press_count + 1

def setup() -> None:
    led.value(False)

def loop() -> None:
    global level
    if btn.value():
        led.value(True)
    else:
        led.value(False)
    level = pot.read_u16()
    motor_pwm.duty_u16(level)
    time.sleep_ms(10)

btn.irq(trigger=Pin.IRQ_FALLING, handler=on_btn)
";

    let esp_ctx = BoardContext::esp32_devkitc_v4("esp32_main");
    let parsed = fe
        .parse(esp_src, &esp_ctx)
        .expect("parse ESP32 MicroPython");
    assert_eq!(parsed.value.program.hardware.len(), 4);
    assert!(parsed.value.program.pous.iter().any(|p| matches!(
        p.kind,
        PouKind::Ob {
            ob: ObKind::Startup
        }
    )));
    assert!(
        parsed
            .value
            .program
            .pous
            .iter()
            .any(|p| matches!(p.kind, PouKind::Ob { ob: ObKind::Main }))
    );
    assert!(parsed.value.program.pous.iter().any(|p| matches!(
        p.kind,
        PouKind::Ob {
            ob: ObKind::HwInt { .. }
        }
    )));

    // Validate against certified ESP32 profile
    let project = wrap_in_project(
        "esp32_main",
        "esp32-devkitc-v4",
        &parsed.value,
        vec!["asl-core@1".to_owned()],
    );
    let catalog = MemoryProfileCatalog::builtin_reference();
    let vbag = validate_project(&project, &catalog, &ValidateOptions::default());
    assert!(
        !vbag.has_errors(),
        "ESP32 MicroPython program must validate cleanly: {:?}",
        vbag
    );

    // Emit and verify LOSSLESS_ASL + zero banned magic comments
    let emitted = fe.emit(&parsed.value, &esp_ctx).expect("emit ESP32");
    assert!(!contains_banned_magic_comment(&emitted.value));
    assert!(!emitted.value.contains(&ASL_ANALOG_FULL_SCALE.to_string()));
    verify_frontend_roundtrip(&fe, &parsed.value, &esp_ctx).expect("ESP32 LOSSLESS_ASL");

    // Pico RP2040 check
    let pico_src = "\
from machine import Pin, ADC, PWM
import time

led = Pin(25, Pin.OUT)
pot = ADC(Pin(26))
servo = PWM(Pin(15), freq=1000)

def setup() -> None:
    led.value(True)

def loop() -> None:
    raw: int = pot.read_u16()
    servo.duty_u16(raw)
    time.sleep_ms(5)
";
    let pico_ctx = BoardContext::raspberry_pi_pico("pico_main");
    let pico_parsed = fe
        .parse(pico_src, &pico_ctx)
        .expect("parse Pico MicroPython");
    let pico_proj = wrap_in_project(
        "pico_main",
        "raspberry-pi-pico",
        &pico_parsed.value,
        vec!["asl-core@1".to_owned()],
    );
    let pbag = validate_project(&pico_proj, &catalog, &ValidateOptions::default());
    assert!(
        !pbag.has_errors(),
        "Pico MicroPython program must validate cleanly: {:?}",
        pbag
    );
    verify_frontend_roundtrip(&fe, &pico_parsed.value, &pico_ctx).expect("Pico LOSSLESS_ASL");
}

#[test]
fn mpy_control_flow_types_and_expressions_roundtrip() {
    let fe = MicropythonFrontend::new();
    let ctx = BoardContext::raspberry_pi_pico("pico_ctrl");
    let src = "\
from typing import Final
from dataclasses import dataclass
from enum import IntEnum

@dataclass
class Telemetry:
    temp: float = 0.0
    count: int = 0

class Mode(IntEnum):
    IDLE = 0
    RUN = 1
    FAULT = 2

LIMIT: Final[int] = 10
samples: list[int] = [0, 0, 0, 0]
total: int = 0
state: int = 0

def compute(x: int) -> int:
    acc: int = 0
    for i in range(0, x):
        if i == 2:
            continue
        if i > 6:
            break
        acc = acc + i
    return acc

def loop() -> None:
    global total, state
    n: int = 0
    while n < 4:
        samples[n] = compute(n + 3)
        n = n + 1
    if samples[0] > 0:
        state = 1
    elif samples[1] > 0:
        state = 2
    else:
        state = 0
    total = total + samples[2]
";
    let parsed = fe.parse(src, &ctx).expect("parse control flow & types");
    assert_eq!(parsed.value.program.types.len(), 2);
    assert_eq!(parsed.value.program.data.len(), 4);

    let project = wrap_in_project(
        "pico_ctrl",
        "raspberry-pi-pico",
        &parsed.value,
        vec!["asl-core@1".to_owned()],
    );
    let catalog = MemoryProfileCatalog::builtin_reference();
    let vbag = validate_project(&project, &catalog, &ValidateOptions::default());
    assert!(
        !vbag.has_errors(),
        "control flow & types must validate cleanly: {:?}",
        vbag
    );

    verify_frontend_roundtrip(&fe, &parsed.value, &ctx).expect("control flow LOSSLESS_ASL");
}

#[test]
fn mpy_numeric_contract_read_u16_duty_u16_and_reduced_rational() {
    let fe = MicropythonFrontend::new();
    let pico_ctx = BoardContext::raspberry_pi_pico("pico_adc");
    let uno_ctx = BoardContext::arduino_uno_r3("uno_adc");
    let plc_ctx = BoardContext::plc_1200_open_1214("plc_adc");

    // 1. ReducedRationalPlan::emit_micropython cross-board scaling NEVER leaks M = 10^9
    let uno_10bit = uno_ctx.codecs.get("uno_10bit").unwrap();
    let mpy_u16 = pico_ctx.codecs.get("mpy_adc_u16").unwrap();
    let plc_27648 = plc_ctx.codecs.get("plc_span_27648").unwrap();

    let p1 = ReducedRationalPlan::compute(uno_10bit, mpy_u16).unwrap();
    let expr1 = p1.emit_micropython("raw");
    assert!(!expr1.contains("1000000000"));
    assert!(!expr1.contains("1_000_000_000"));

    let p2 = ReducedRationalPlan::compute(mpy_u16, plc_27648).unwrap();
    let expr2 = p2.emit_micropython("pot.read_u16()");
    assert!(!expr2.contains("1000000000"));
    assert!(!expr2.contains("1_000_000_000"));

    // 2. Composed ANALOG_TO_CODE(CODE_TO_ANALOG(...)) in ASL emits reduced rational in MicroPython
    let mut prog = BoardProgram {
        imports: vec!["std.iec.*".to_owned(), "std.mpy.*".to_owned()],
        hardware: vec![
            HardwareBinding {
                id: NodeId::new("n_hw_pot"),
                label: "pot".to_owned(),
                pin: "GP26".to_owned(),
                kind: HardwareKind::AnalogIn,
                pull: PullMode::None,
                active_low: false,
                codec: Some("mpy_adc_u16".to_owned()),
                range: Some(ChannelRange {
                    signal: SignalKind::Voltage,
                    low: 0.0,
                    high: 3.3,
                    live_zero: false,
                    hardware_normalizes_live_zero: false,
                }),
                span: Span::default(),
            },
            HardwareBinding {
                id: NodeId::new("n_hw_pwm"),
                label: "out_pwm".to_owned(),
                pin: "GP15".to_owned(),
                kind: HardwareKind::PwmOut,
                pull: PullMode::None,
                active_low: false,
                codec: Some("mpy_pwm_u16".to_owned()),
                range: None,
                span: Span::default(),
            },
        ],
        types: Vec::new(),
        data: vec![DataDecl {
            id: NodeId::new("n_d_raw"),
            name: "raw".to_owned(),
            scope: StorageScope::Var,
            ty: TypeRef::scalar(ScalarType::Code {
                codec_id: "mpy_adc_u16".to_owned(),
            }),
            initial: Some(Expr::new(
                ExprKind::Literal(Literal::Int(0)),
                Span::default(),
            )),
            span: Span::default(),
        }],
        modules: Vec::new(),
        pous: vec![Pou {
            id: NodeId::new("n_pou_loop"),
            name: "OB_MAIN".to_owned(),
            kind: PouKind::Ob { ob: ObKind::Main },
            preferred_view: Some(AuthoringLanguage::Micropython),
            params: Vec::new(),
            locals: Vec::new(),
            body: PouBody::Statements(vec![
                Stmt::new(
                    NodeId::new("n_s1"),
                    StmtKind::Assign {
                        target: LValue::Var {
                            name: "raw".to_owned(),
                            span: Span::default(),
                        },
                        value: Expr::new(
                            ExprKind::Call {
                                callee: "ANALOG_TO_CODE".to_owned(),
                                args: vec![
                                    CallArg {
                                        name: None,
                                        value: Expr::new(
                                            ExprKind::Ident("pot".to_owned()),
                                            Span::default(),
                                        ),
                                        span: Span::default(),
                                    },
                                    CallArg {
                                        name: None,
                                        value: Expr::new(
                                            ExprKind::Literal(Literal::String(
                                                "mpy_adc_u16".to_owned(),
                                            )),
                                            Span::default(),
                                        ),
                                        span: Span::default(),
                                    },
                                ],
                            },
                            Span::default(),
                        ),
                    },
                    Span::default(),
                ),
                Stmt::new(
                    NodeId::new("n_s2"),
                    StmtKind::Call {
                        callee: "PWM_WRITE".to_owned(),
                        args: vec![
                            CallArg {
                                name: None,
                                value: Expr::new(
                                    ExprKind::Ident("out_pwm".to_owned()),
                                    Span::default(),
                                ),
                                span: Span::default(),
                            },
                            CallArg {
                                name: None,
                                value: Expr::new(
                                    ExprKind::Call {
                                        callee: "ANALOG_TO_DUTY".to_owned(),
                                        args: vec![CallArg {
                                            name: None,
                                            value: Expr::new(
                                                ExprKind::Call {
                                                    callee: "CODE_TO_ANALOG".to_owned(),
                                                    args: vec![
                                                        CallArg {
                                                            name: None,
                                                            value: Expr::new(
                                                                ExprKind::Ident("raw".to_owned()),
                                                                Span::default(),
                                                            ),
                                                            span: Span::default(),
                                                        },
                                                        CallArg {
                                                            name: None,
                                                            value: Expr::new(
                                                                ExprKind::Literal(Literal::String(
                                                                    "mpy_pwm_u16".to_owned(),
                                                                )),
                                                                Span::default(),
                                                            ),
                                                            span: Span::default(),
                                                        },
                                                    ],
                                                },
                                                Span::default(),
                                            ),
                                            span: Span::default(),
                                        }],
                                    },
                                    Span::default(),
                                ),
                                span: Span::default(),
                            },
                        ],
                    },
                    Span::default(),
                ),
            ]),
            span: Span::default(),
        }],
    };

    let bundle = BoardProgramBundle::new(std::mem::take(&mut prog));
    let emitted = fe.emit(&bundle, &pico_ctx).expect("emit numeric bundle");
    assert!(emitted.value.contains("pot.read_u16()"));
    assert!(emitted.value.contains("out_pwm.duty_u16(raw)"));
    assert!(!emitted.value.contains("1000000000"));
    verify_frontend_roundtrip(&fe, &bundle, &pico_ctx).expect("numeric roundtrip");
}

#[test]
fn mpy_asl_oop_v1_classes_protocols_and_vm_execution() {
    let fe = MicropythonFrontend::new();
    let ctx = BoardContext::esp32_devkitc_v4("esp32_oop");
    let src = "\
from typing import Protocol

class IActuator(Protocol):
    def set_speed(self, target: int) -> None: ...
    def get_speed(self) -> int: ...

class Motor(IActuator):
    def __init__(self) -> None:
        self.speed: int = 0
        self.max_speed: int = 100

    def _clamp(self, v: int) -> int:
        if v > self.max_speed:
            return self.max_speed
        if v < 0:
            return 0
        return v

    def set_speed(self, target: int) -> None:
        self.speed = self._clamp(target)

    def get_speed(self) -> int:
        return self.speed

drive: Motor = Motor()
actual_speed: int = 0

def setup() -> None:
    drive.set_speed(150)

def loop() -> None:
    global actual_speed
    actual_speed = drive.get_speed()
";
    let parsed = fe.parse(src, &ctx).expect("parse asl-oop@1 MicroPython");
    let project = wrap_in_project(
        "esp32_oop",
        "esp32-devkitc-v4",
        &parsed.value,
        vec!["asl-core@1".to_owned(), "asl-oop@1".to_owned()],
    );
    let catalog = MemoryProfileCatalog::builtin_reference();
    let vbag = validate_project(&project, &catalog, &ValidateOptions::default());
    assert!(
        !vbag.has_errors(),
        "asl-oop@1 MicroPython class/protocol must validate cleanly: {:?}",
        vbag
    );

    // Lossless ASL roundtrip
    verify_frontend_roundtrip(&fe, &parsed.value, &ctx).expect("OOP LOSSLESS_ASL");

    // Execute directly in dendri-vm BoardVm!
    let cfg = VmConfig {
        codecs: ctx.codecs.clone(),
        ..Default::default()
    };
    let mut vm = BoardVm::new(&project.boards[0], cfg).expect("create BoardVm");
    let mut io = MemoryBoardIo::default();
    vm.boot(&mut io).expect("run setup()");
    let _ = vm.step_cooperative(1_000, &mut io).expect("run loop()");

    let actual = vm
        .get_global("actual_speed")
        .expect("actual_speed global")
        .as_i128()
        .expect("int value");
    assert_eq!(
        actual, 100,
        "Motor._clamp must clamp 150 -> max_speed (100) inside BoardVm"
    );
}

#[test]
fn mpy_hostile_comment_corpus_c1_through_c5() {
    let fe = MicropythonFrontend::new();
    let mut ctx = BoardContext::esp32_devkitc_v4("esp32_c3");

    // Verify full C3 hostile corpus across all CommentEncoding modes
    for enc in [
        CommentEncoding::Utf8Passthrough,
        CommentEncoding::AsciiFold,
        CommentEncoding::WarnOnly,
    ] {
        ctx.comment_encoding = enc;
        verify_hostile_corpus_on_frontend(&fe, &ctx)
            .unwrap_or_else(|e| panic!("C3 failed for {enc:?}: {e:?}"));
    }

    // Verify C1 multiset + C4 reimport idempotence + C5 comment fields on realistic MicroPython
    ctx.comment_encoding = CommentEncoding::Utf8Passthrough;
    let src = "\
# Cabeçalho UTF-8: proteção café 24V ±5% ⚙️
from machine import Pin

# LED principal
led = Pin(2, Pin.OUT)  # pino GPIO2

def loop() -> None:
    # Aciona saída
    led.value(True)  # liga
";
    let parsed = fe.parse(src, &ctx).expect("parse commented MicroPython");
    assert_c5_comment_fields(&parsed.value.comments).expect("C5 fields valid");

    let emitted1 = fe.emit(&parsed.value, &ctx).expect("emit #1");
    let reparsed = fe.parse(&emitted1.value, &ctx).expect("reparse #1");
    assert_c1_multiset_invariant(&parsed.value.comments, &reparsed.value.comments)
        .expect("C1 multiset invariant");
    assert_c4_reimport_idempotence(&fe, &parsed.value.comments, &ctx).expect("C4 idempotence");
}

#[test]
fn mpy_three_level_foreign_and_export_guard() {
    let fe = MicropythonFrontend::new();
    let mut ctx = BoardContext::esp32_devkitc_v4("esp32_foreign");

    let src = "\
import neopixel
from machine import Pin

led = Pin(2, Pin.OUT)
vals: int = 0

def loop() -> None:
    global vals
    try:
        vals = 1
    except Exception:
        vals = 0
";
    let parsed = fe.parse(src, &ctx).expect("parse with Foreign(F0)");
    assert!(
        parsed
            .value
            .program
            .types
            .iter()
            .any(|t| matches!(t, dendri_ast::TypeDecl::Foreign { .. })),
        "`import neopixel` must be preserved as Decl::Foreign(F0)"
    );

    // Same-language roundtrip NEVER blocks Foreign(F0)
    let emitted_same = fe.emit(&parsed.value, &ctx).expect("same-lang emit ok");
    assert!(emitted_same.value.contains("import neopixel"));

    // Cross-language foreign (e.g. C++ Foreign inside MicroPython bundle) MUST be blocked unless allow_foreign_export
    let mut cross_bundle = parsed.value.clone();
    cross_bundle
        .program
        .types
        .push(dendri_ast::TypeDecl::Foreign {
            id: NodeId::new("n_cpp_f0"),
            name: Some("avr_reg".to_owned()),
            language: LanguageId::Cpp.as_str().to_owned(),
            fidelity: dendri_ast::ForeignFidelity::F0,
            text: "PORTB |= (1 << 5);".to_owned(),
            pack_hint: None,
            span: Span::default(),
        });
    let err = fe
        .emit(&cross_bundle, &ctx)
        .expect_err("cross-lang foreign must block by default");
    assert!(
        err.iter()
            .any(|d| d.code == ErrorCode::ErrForeignExportBlocked)
    );

    // With allow_foreign_export = true, emits demarcated NOT TRANSLATED comment
    ctx.allow_foreign_export = true;
    let allowed = fe
        .emit(&cross_bundle, &ctx)
        .expect("allow_foreign_export succeeds");
    assert!(allowed.value.contains("NOT TRANSLATED"));
}

#[test]
fn mpy_derived_projection_from_ladder_and_grafcet() {
    let fe = MicropythonFrontend::new();
    let ctx = BoardContext::raspberry_pi_pico("pico_visual");

    // 1. Ladder network -> MicroPython
    let ladder_net = LadderNetwork {
        rungs: vec![LadderRung {
            id: NodeId::new("n_rung_1"),
            order: 0,
            cells: vec![
                LadderCell {
                    id: NodeId::new("n_c1"),
                    row: 0,
                    col: 0,
                    kind: LadderCellKind::Contact {
                        kind: LadderContactKind::NormallyOpen,
                        target: LValue::Var {
                            name: "start_btn".to_owned(),
                            span: Span::default(),
                        },
                    },
                },
                LadderCell {
                    id: NodeId::new("n_c2"),
                    row: 0,
                    col: 1,
                    kind: LadderCellKind::Coil {
                        kind: LadderCoilKind::Normal,
                        target: LValue::Var {
                            name: "motor_on".to_owned(),
                            span: Span::default(),
                        },
                    },
                },
            ],
        }],
    };
    let ladder_prog = BoardProgram {
        imports: vec!["std.iec.*".to_owned()],
        hardware: Vec::new(),
        types: Vec::new(),
        data: vec![
            DataDecl {
                id: NodeId::new("n_d1"),
                name: "start_btn".to_owned(),
                scope: StorageScope::Var,
                ty: TypeRef::scalar(ScalarType::Bool),
                initial: Some(Expr::new(
                    ExprKind::Literal(Literal::Bool(false)),
                    Span::default(),
                )),
                span: Span::default(),
            },
            DataDecl {
                id: NodeId::new("n_d2"),
                name: "motor_on".to_owned(),
                scope: StorageScope::Var,
                ty: TypeRef::scalar(ScalarType::Bool),
                initial: Some(Expr::new(
                    ExprKind::Literal(Literal::Bool(false)),
                    Span::default(),
                )),
                span: Span::default(),
            },
        ],
        modules: Vec::new(),
        pous: vec![Pou {
            id: NodeId::new("n_main"),
            name: "OB_MAIN".to_owned(),
            kind: PouKind::Ob { ob: ObKind::Main },
            preferred_view: Some(AuthoringLanguage::Ladder),
            params: Vec::new(),
            locals: Vec::new(),
            body: PouBody::Network(ladder_net),
            span: Span::default(),
        }],
    };
    let ld_emit = fe
        .emit(&BoardProgramBundle::new(ladder_prog), &ctx)
        .expect("project Ladder -> MicroPython");
    assert!(ld_emit.value.contains("def loop()"));
    assert!(ld_emit.value.contains("motor_on"));

    // 2. GRAFCET chart -> MicroPython
    let chart = SfcChart {
        steps: vec![
            SfcStep {
                id: NodeId::new("n_s0"),
                name: "S0".to_owned(),
                initial: true,
                actions: Vec::new(),
                macro_chart: None,
            },
            SfcStep {
                id: NodeId::new("n_s1"),
                name: "S1".to_owned(),
                initial: false,
                actions: vec![SfcAction {
                    id: NodeId::new("n_a1"),
                    qualifier: ActionQualifier::N,
                    duration: None,
                    target: Some(LValue::Var {
                        name: "motor_on".to_owned(),
                        span: Span::default(),
                    }),
                    body: Vec::new(),
                }],
                macro_chart: None,
            },
        ],
        transitions: vec![SfcTransition {
            id: NodeId::new("n_t1"),
            name: "T1".to_owned(),
            from_steps: vec!["S0".to_owned()],
            to_steps: vec!["S1".to_owned()],
            priority: 1,
            receptivity: Expr::new(ExprKind::Ident("start_btn".to_owned()), Span::default()),
        }],
        evolve_to_stability: false,
    };
    let sfc_prog = BoardProgram {
        imports: vec!["std.iec.*".to_owned()],
        hardware: Vec::new(),
        types: Vec::new(),
        data: vec![
            DataDecl {
                id: NodeId::new("n_d1"),
                name: "start_btn".to_owned(),
                scope: StorageScope::Var,
                ty: TypeRef::scalar(ScalarType::Bool),
                initial: Some(Expr::new(
                    ExprKind::Literal(Literal::Bool(false)),
                    Span::default(),
                )),
                span: Span::default(),
            },
            DataDecl {
                id: NodeId::new("n_d2"),
                name: "motor_on".to_owned(),
                scope: StorageScope::Var,
                ty: TypeRef::scalar(ScalarType::Bool),
                initial: Some(Expr::new(
                    ExprKind::Literal(Literal::Bool(false)),
                    Span::default(),
                )),
                span: Span::default(),
            },
        ],
        modules: Vec::new(),
        pous: vec![Pou {
            id: NodeId::new("n_main"),
            name: "OB_MAIN".to_owned(),
            kind: PouKind::Ob { ob: ObKind::Main },
            preferred_view: Some(AuthoringLanguage::Sfc),
            params: Vec::new(),
            locals: Vec::new(),
            body: PouBody::Chart(chart),
            span: Span::default(),
        }],
    };
    let sfc_emit = fe
        .emit(&BoardProgramBundle::new(sfc_prog), &ctx)
        .expect("project GRAFCET -> MicroPython");
    assert!(sfc_emit.value.contains("def loop()"));
    assert!(sfc_emit.value.contains("motor_on"));
}

proptest! {
    #[test]
    fn mpy_proptest_lossless_asl_roundtrip(
        init_a in -500i32..500,
        init_b in 1i32..100,
        limit in 1i32..12,
        use_pico in any::<bool>(),
    ) {
        let fe = MicropythonFrontend::new();
        let (ctx, out_pin, in_pin) = if use_pico {
            (BoardContext::raspberry_pi_pico("pico_p"), 25, 2)
        } else {
            (BoardContext::esp32_devkitc_v4("esp_p"), 2, 4)
        };
        let src = format!("\
from machine import Pin

led = Pin({out_pin}, Pin.OUT)
btn = Pin({in_pin}, Pin.IN, Pin.PULL_UP)

a: int = {init_a}
b: int = {init_b}

def loop() -> None:
    global a
    for i in range(0, {limit}):
        a = a + b
    if btn.value():
        led.value(True)
    else:
        led.value(False)
");
        let parsed = fe.parse(&src, &ctx).expect("proptest parse");
        let emitted = fe.emit(&parsed.value, &ctx).expect("proptest emit");
        let reparsed = fe.parse(&emitted.value, &ctx).expect("proptest reparse");
        prop_assert!(
            assert_lossless_asl(&parsed.value.program, &reparsed.value.program).is_ok(),
            "LOSSLESS_ASL violated on emitted:\n{}",
            emitted.value
        );
    }
}

#[test]
fn mpy_negative_fixtures_cover_all_error_codes() {
    let fe = MicropythonFrontend::new();
    let esp_ctx = BoardContext::esp32_devkitc_v4("esp32_neg");

    // 1. ERR_UNKNOWN_PORT
    let err = fe
        .parse("led = Pin(99, Pin.OUT)\n", &esp_ctx)
        .expect_err("GPIO99 does not exist");
    assert!(
        err.iter()
            .any(|d| d.code == ErrorCode::ErrUnknownPort && d.span.is_some())
    );

    // 2. ERR_PIN_CAPABILITY_MISMATCH (GPIO34 is input-only on ESP32!)
    let err = fe
        .parse("led = Pin(34, Pin.OUT)\n", &esp_ctx)
        .expect_err("GPIO34 is input-only");
    assert!(
        err.iter()
            .any(|d| d.code == ErrorCode::ErrPinCapabilityMismatch && d.span.is_some())
    );

    // 3. ERR_HARDWARE_PIN_CONFLICT
    let err = fe
        .parse("a = Pin(2, Pin.OUT)\nb = Pin(2, Pin.IN)\n", &esp_ctx)
        .expect_err("duplicate GPIO2 binding");
    assert!(
        err.iter()
            .any(|d| d.code == ErrorCode::ErrHardwarePinConflict && d.span.is_some())
    );

    // 4. ERR_BREAK_OUTSIDE_LOOP & ERR_CONTINUE_OUTSIDE_LOOP
    let err = fe
        .parse("def loop() -> None:\n    break\n    continue\n", &esp_ctx)
        .expect_err("break/continue outside loop");
    assert!(err.iter().any(|d| d.code == ErrorCode::ErrBreakOutsideLoop));
    assert!(
        err.iter()
            .any(|d| d.code == ErrorCode::ErrContinueOutsideLoop)
    );

    // 5. ERR_UNRESOLVED_ISR
    let err = fe
        .parse(
            "btn = Pin(4, Pin.IN)\nbtn.irq(trigger=Pin.IRQ_RISING, handler=missing_fn)\n",
            &esp_ctx,
        )
        .expect_err("missing ISR handler");
    assert!(err.iter().any(|d| d.code == ErrorCode::ErrUnresolvedIsr));

    // 6. ERR_ISR_FORBIDDEN_OP
    let err = fe
        .parse(
            "import time\nbtn = Pin(4, Pin.IN)\ndef on_btn(_p) -> None:\n    time.sleep_ms(5)\nbtn.irq(trigger=Pin.IRQ_RISING, handler=on_btn)\n",
            &esp_ctx,
        )
        .expect_err("sleep_ms inside ISR");
    assert!(err.iter().any(|d| d.code == ErrorCode::ErrIsrForbiddenOp));

    // 7. ERR_TOML_SYNTAX (empty interpolation field)
    let err = fe
        .parse("def loop() -> None:\n    print(f\"{}\")\n", &esp_ctx)
        .expect_err("empty interpolation field rejected");
    assert!(err.iter().any(|d| d.code == ErrorCode::ErrTomlSyntax));

    // 8. WARN_DUTY_CLAMPED (duty_u16 > 65535)
    let out = fe
        .parse(
            "p = PWM(Pin(18))\ndef loop() -> None:\n    p.duty_u16(70000)\n",
            &esp_ctx,
        )
        .expect("duty clamp is a warning");
    assert!(
        out.diagnostics
            .iter()
            .any(|d| d.code == ErrorCode::WarnDutyClamped)
    );

    // Confirm feature matrix evidence table is non-empty and references this suite
    let entries = dendri_lang_micropython::feature_matrix_entries();
    assert_eq!(entries.len(), 10);
    let _ = BTreeMap::<String, usize>::new();
}

#[test]
fn mpy_modular_multi_file_asl_and_driver_projects() {
    use dendri_lang_micropython::{emit_multi_file_project, parse_multi_file_project};

    // 1. Pure-ASL modular MicroPython project: zero Foreign, strict validation, real dendri-vm execution!
    let pico_ctx = BoardContext::raspberry_pi_pico("pico_mod");
    let asl_files: Vec<(&str, &str)> = vec![
        (
            "config.py",
            "# Central thresholds\nMIN_LEVEL = 20\nHYSTERESIS = 5\n",
        ),
        ("control/__init__.py", ""),
        (
            "control/hysteresis.py",
            "\
def should_open(is_open: bool, level: int, setpoint: int) -> bool:
    if not is_open:
        return level <= MIN_LEVEL
    return level < setpoint - HYSTERESIS
",
        ),
        (
            "main.py",
            "\
from machine import Pin
from config import MIN_LEVEL, HYSTERESIS
from control.hysteresis import should_open

valve_pin = Pin(15, Pin.OUT)
valve_open: bool = False
cur_level: int = 15
target_level: int = 80

def loop() -> None:
    global valve_open
    valve_open = should_open(valve_open, cur_level, target_level)
    valve_pin.value(valve_open)
",
        ),
    ];

    let parsed_asl =
        parse_multi_file_project(&asl_files, &pico_ctx).expect("parse pure-ASL modular project");
    assert_eq!(parsed_asl.value.program.modules.len(), 2);
    assert!(
        parsed_asl
            .value
            .program
            .modules
            .iter()
            .any(|m| m.name == "config")
    );
    assert!(
        parsed_asl
            .value
            .program
            .modules
            .iter()
            .any(|m| m.name == "control.hysteresis")
    );
    assert!(
        parsed_asl
            .value
            .program
            .types
            .iter()
            .all(|t| !matches!(t, dendri_ast::TypeDecl::Foreign { .. })),
        "pure-ASL modular root should have zero Foreign decls"
    );

    let project = wrap_in_project(
        "pico_mod",
        "raspberry-pi-pico",
        &parsed_asl.value,
        vec!["asl-core@1".to_owned()],
    );
    let catalog = MemoryProfileCatalog::builtin_reference();
    let vdiag = validate_project(&project, &catalog, &ValidateOptions::default());
    assert!(
        !vdiag.has_errors(),
        "pure-ASL modular project must validate with 0 errors: {:?}",
        vdiag
    );

    // Execute the modular project directly on `dendri-vm`!
    let mut vm = BoardVm::new(&project.boards[0], VmConfig::default()).expect("compile VM");
    let mut io = MemoryBoardIo::default();
    vm.boot(&mut io).expect("boot modular VM");
    let _ = vm
        .step_cooperative(1_000, &mut io)
        .expect("run modular scan");
    assert_eq!(
        io.digital_outputs.get("GP15"),
        Some(&true),
        "level=15 <= MIN_LEVEL=20 must open GP15 valve via imported module"
    );

    // Emit back into a multi-file directory layout (including package `__init__.py`)
    let emitted =
        emit_multi_file_project(&parsed_asl.value, &pico_ctx).expect("emit multi-file project");
    assert!(emitted.value.contains_key("main.py"));
    assert!(emitted.value.contains_key("config.py"));
    assert!(emitted.value.contains_key("control/hysteresis.py"));
    assert!(emitted.value.contains_key("control/__init__.py"));

    // 2. Real-world dynamic modular MicroPython project (package tree with drivers, I2C,
    //    concrete base classes, parameterized `__init__`, dict factory, and `while True:` loop).
    let dynamic_files: Vec<(&str, &str)> = vec![
        ("actuators/__init__.py", ""),
        ("control/__init__.py", ""),
        ("drivers/__init__.py", ""),
        (
            "config.py",
            "\
# Central config
TANK_HEIGHT = 300
MIN_LEVEL = 20
I2C_ID, I2C_SDA, I2C_SCL, I2C_FREQ = 0, 0, 1, 400000
SERVO_PIN = 15
",
        ),
        (
            "actuators/base.py",
            "\
class Valve:
    \"\"\"Contract: set_open(bool), is_open.\"\"\"
    is_open = False
    def set_open(self, opened):
        raise NotImplementedError
    def toggle(self):
        self.set_open(not self.is_open)
",
        ),
        (
            "actuators/servo_valve.py",
            "\
from machine import Pin, PWM
from actuators.base import Valve

class ServoValve(Valve):
    def __init__(self, pin):
        self._pwm = PWM(Pin(pin))
        self.is_open = False

    def set_open(self, opened):
        self.is_open = bool(opened)
        self._pwm.duty_u16(7864 if opened else 1966)
",
        ),
        (
            "control/level_controller.py",
            "\
class LevelController:
    def __init__(self, min_level):
        self.min_level = min_level

    def valve_command(self, valve_open, level, setpoint):
        if not valve_open:
            return True if level <= self.min_level else False
        return False if level >= setpoint else True
",
        ),
        (
            "drivers/lcd_api.py",
            "\
import time
class LcdApi:
    LCD_CLR = 0x01
    def __init__(self, rows, cols):
        self.rows = rows
        self.cols = cols
    def putstr(self, text):
        for ch in text:
            pass
",
        ),
        (
            "drivers/pico_i2c_lcd.py",
            "\
from lcd_api import LcdApi
from machine import I2C
from time import sleep_ms

DEFAULT_I2C_ADDR = 0x27

class I2cLcd(LcdApi):
    def __init__(self, i2c, addr, rows, cols):
        self.i2c = i2c
        self.i2c.writeto(addr, bytearray([0]))
        sleep_ms(20)
        LcdApi.__init__(self, rows, cols)
",
        ),
        (
            "board.py",
            "\
import config as c
from actuators.servo_valve import ServoValve

def build():
    return {
        \"valve\": ServoValve(c.SERVO_PIN),
    }
",
        ),
        (
            "main.py",
            "\
import utime
import config as c
import board
from control.level_controller import LevelController

hw = board.build()
valve = hw[\"valve\"]
ctrl = LevelController(c.MIN_LEVEL)
valve.set_open(False)

while True:
    valve.set_open(ctrl.valve_command(valve.is_open, 15, 80))
    utime.sleep_ms(500)
",
        ),
    ];

    let parsed_dyn =
        parse_multi_file_project(&dynamic_files, &pico_ctx).expect("parse dynamic modular project");
    assert_eq!(parsed_dyn.value.program.modules.len(), 7);
    // Sibling import `from lcd_api import LcdApi` inside `drivers/pico_i2c_lcd.py`
    // must resolve to `project.drivers.lcd_api`!
    let pico_lcd = parsed_dyn
        .value
        .program
        .modules
        .iter()
        .find(|m| m.name == "drivers.pico_i2c_lcd")
        .expect("drivers.pico_i2c_lcd module");
    assert!(
        pico_lcd
            .imports
            .contains(&"project.drivers.lcd_api".to_owned()),
        "expected sibling import resolution, got: {:?}",
        pico_lcd.imports
    );

    // Pure-logic `control/level_controller.py` MUST lower natively to `asl-oop@1` (`Fb` + `Method`s)
    // with ZERO `Foreign` nodes so it translates across C++, IEC ST, and Rust!
    let ctrl_mod = parsed_dyn
        .value
        .program
        .modules
        .iter()
        .find(|m| m.name == "control.level_controller")
        .expect("control.level_controller module");
    assert!(
        ctrl_mod
            .types
            .iter()
            .all(|t| !matches!(t, dendri_ast::TypeDecl::Foreign { .. })),
        "control.level_controller must have zero Foreign decls, got: {:?}",
        ctrl_mod.types
    );
    assert!(
        ctrl_mod
            .pous
            .iter()
            .any(|p| p.name == "LevelController" && matches!(p.kind, dendri_ast::PouKind::Fb)),
        "LevelController must lower natively to PouKind::Fb"
    );
    assert!(
        ctrl_mod
            .pous
            .iter()
            .any(|p| p.name == "valve_command"
                && matches!(p.kind, dendri_ast::PouKind::Method { .. })),
        "valve_command must lower natively to PouKind::Method"
    );

    let dyn_project = wrap_in_project(
        "pico_mod",
        "raspberry-pi-pico",
        &parsed_dyn.value,
        vec!["asl-core@1".to_owned(), "asl-oop@1".to_owned()],
    );
    let dyn_vdiag = validate_project(&dyn_project, &catalog, &ValidateOptions::default());
    assert!(
        !dyn_vdiag.has_errors(),
        "dynamic modular project must validate with 0 errors: {:?}",
        dyn_vdiag
    );

    // Zero Foreign import cascade in root `main.py`!
    assert!(
        parsed_dyn
            .value
            .program
            .types
            .iter()
            .all(|t| !matches!(t, dendri_ast::TypeDecl::Foreign { .. })),
        "main.py must not emit Foreign decls for resolved imports/lifecycle: {:?}",
        parsed_dyn.value.program.types
    );
    assert!(
        parsed_dyn
            .value
            .program
            .pous
            .iter()
            .any(|p| p.name == "OB_STARTUP"),
        "main.py top-level init must lower to OB_STARTUP"
    );
    assert!(
        parsed_dyn
            .value
            .program
            .pous
            .iter()
            .any(|p| p.name == "OB_MAIN"),
        "main.py `while True:` must lower to OB_MAIN"
    );

    let emitted_dyn =
        emit_multi_file_project(&parsed_dyn.value, &pico_ctx).expect("emit dynamic project");
    assert!(emitted_dyn.value["main.py"].contains("def setup() -> None:"));
    assert!(emitted_dyn.value["main.py"].contains("def loop() -> None:"));
    assert!(emitted_dyn.value["main.py"].contains("time.sleep_ms(500)"));
    assert!(emitted_dyn.value["main.py"].contains("from config import "));
    assert!(emitted_dyn.value["config.py"].contains("I2C_FREQ"));
    assert!(emitted_dyn.value["drivers/pico_i2c_lcd.py"].contains("from drivers.lcd_api import"));
    assert!(emitted_dyn.value["drivers/pico_i2c_lcd.py"].contains("time.sleep_ms("));
    assert!(emitted_dyn.value["drivers/pico_i2c_lcd.py"].contains("class I2cLcd(LcdApi):"));
    assert!(emitted_dyn.value.contains_key("actuators/__init__.py"));
    assert!(emitted_dyn.value.contains_key("drivers/__init__.py"));
}

#[test]
fn mpy_extends_super_const_defaults_tuples_and_static_wiring() {
    use dendri_frontend_core::collect_foreign_sites;
    use dendri_lang_micropython::parse_multi_file_project;
    use dendri_vm::Value;

    let fe = MicropythonFrontend::new();
    let ctx = BoardContext::raspberry_pi_pico("pico_p2");
    let catalog = MemoryProfileCatalog::builtin_reference();

    // 1. Single-file OOP Phase 2: EXTENDS, super(), class constants, const(), defaults,
    //    abstract stub base FB, tuple destructuring, parameterized constructor, LOSSLESS_ASL, VM!
    let src = "\
from micropython import const

MAX_ANGLE = const(180)

class Valve:
    BASE_OFFSET = 7
    is_open = False

    def set_open(self, opened):
        raise NotImplementedError

    def toggle(self):
        self.set_open(not self.is_open)

class ServoValve(Valve):
    def __init__(self, initial_bias: int = 5) -> None:
        self.bias: int = initial_bias
        self.angle: int = 0
        self.lo, self.hi = 0, MAX_ANGLE

    def set_open(self, opened: bool, step: int = 90) -> None:
        super().set_open(opened)
        self.is_open = opened
        if opened:
            self.angle = step + self.bias
        else:
            self.angle = self.lo

open_out, angle_out = False, 0
sum_out: int = 0
valve = ServoValve(5)

def setup() -> None:
    valve.toggle()

def loop() -> None:
    global open_out, angle_out, sum_out
    open_out = valve.is_open
    angle_out = valve.angle
    sum_out = valve.angle + Valve.BASE_OFFSET
";
    let parsed = fe.parse(src, &ctx).expect("parse Phase 2 MicroPython");
    assert!(
        collect_foreign_sites(&parsed.value.program).is_empty(),
        "expected 0 Foreign sites in Phase 2 MicroPython, got: {:#?}",
        collect_foreign_sites(&parsed.value.program)
    );
    assert!(parsed.value.program.types.iter().any(|t| matches!(
        t,
        dendri_ast::TypeDecl::Extends { fb_name, base_fb, .. }
            if fb_name == "ServoValve" && base_fb == "Valve"
    )));

    let project = wrap_in_project(
        "pico_p2",
        "raspberry-pi-pico",
        &parsed.value,
        vec!["asl-core@1".to_owned(), "asl-oop@1".to_owned()],
    );
    let bag = validate_project(&project, &catalog, &ValidateOptions::default());
    assert!(
        !bag.has_errors(),
        "Phase 2 MicroPython program must validate with 0 errors: {:#?}",
        bag.all()
    );

    // Lossless ASL round-trip (`parse(emit(M)) == M`)
    verify_frontend_roundtrip(&fe, &parsed.value, &ctx).expect("Phase 2 MicroPython LOSSLESS_ASL");

    // Execute directly in dendri-vm!
    let mut vm = BoardVm::new(&project.boards[0], VmConfig::default()).expect("compile VM");
    let mut io = MemoryBoardIo::default();
    vm.boot(&mut io).expect("run OB_STARTUP");
    let _ = vm.step_cooperative(1_000, &mut io).expect("run OB_MAIN");
    assert_eq!(vm.get_global("open_out"), Some(&Value::Bool(true)));
    assert_eq!(vm.get_global("angle_out"), Some(&Value::Dint(95)));
    assert_eq!(vm.get_global("sum_out"), Some(&Value::Dint(102)));

    // 2. Multi-file static wiring (`board.build()` + `hw["valve"]` + `hw["ctrl"]`) with 0 Foreign!
    let wired_files: Vec<(&str, &str)> = vec![
        ("config.py", "BIAS = 5\nMIN_LEVEL = 20\n"),
        (
            "actuators/base.py",
            "\
class Valve:
    BASE_OFFSET = 7
    is_open = False
    def set_open(self, opened):
        raise NotImplementedError
    def toggle(self):
        self.set_open(not self.is_open)
",
        ),
        (
            "actuators/sim_valve.py",
            "\
from actuators.base import Valve

class SimValve(Valve):
    def __init__(self, initial_bias: int = 1) -> None:
        self.bias: int = initial_bias
        self.angle: int = 0

    def set_open(self, opened: bool, step: int = 90) -> None:
        super().set_open(opened)
        self.is_open = opened
        self.angle = (step + self.bias) if opened else 0
",
        ),
        (
            "control/controller.py",
            "\
class Controller:
    def __init__(self, min_level):
        self.min_level = min_level

    def should_open(self, is_open, level):
        if not is_open:
            return level <= self.min_level
        return True
",
        ),
        (
            "board.py",
            "\
import config as c
from actuators.sim_valve import SimValve
from control.controller import Controller

def build():
    return {
        \"valve\": SimValve(c.BIAS),
        \"ctrl\": Controller(c.MIN_LEVEL),
    }
",
        ),
        (
            "main.py",
            "\
import config as c
import board

hw = board.build()
valve, ctrl = hw[\"valve\"], hw[\"ctrl\"]

open_out: bool = False
angle_out: int = 0

valve.set_open(False)

while True:
    valve.set_open(ctrl.should_open(valve.is_open, 15))
    open_out = valve.is_open
    angle_out = valve.angle
",
        ),
    ];

    let wired = parse_multi_file_project(&wired_files, &ctx).expect("parse wired multi-file");
    assert!(
        collect_foreign_sites(&wired.value.program).is_empty(),
        "expected ZERO Foreign sites across all modules in statically wired pure-OOP project, got: {:#?}",
        collect_foreign_sites(&wired.value.program)
    );
    let wired_proj = wrap_in_project(
        "pico_p2",
        "raspberry-pi-pico",
        &wired.value,
        vec!["asl-core@1".to_owned(), "asl-oop@1".to_owned()],
    );
    let wbag = validate_project(&wired_proj, &catalog, &ValidateOptions::default());
    assert!(
        !wbag.has_errors(),
        "statically wired modular project must validate with 0 errors: {:#?}",
        wbag.all()
    );
    let mut wvm =
        BoardVm::new(&wired_proj.boards[0], VmConfig::default()).expect("compile wired VM");
    let mut wio = MemoryBoardIo::default();
    wvm.boot(&mut wio).expect("boot wired VM");
    let _ = wvm
        .step_cooperative(1_000, &mut wio)
        .expect("step wired VM");
    assert_eq!(wvm.get_global("open_out"), Some(&Value::Bool(true)));
    assert_eq!(wvm.get_global("angle_out"), Some(&Value::Dint(95)));
}

#[test]
fn mpy_phase3_hardware_handle_fbs_hal_roundtrip_and_vm() {
    use dendri_frontend_core::collect_foreign_sites;
    use dendri_vm::Value;

    let fe = MicropythonFrontend::new();
    let ctx = BoardContext::raspberry_pi_pico("pico_p3");
    let src = r#"from machine import Pin, PWM, ADC, I2C, time_pulse_us
import utime

class SetpointSource:
    def read_setpoint_cm(self):
        raise NotImplementedError

class Valve:
    is_open = False
    def set_open(self, opened):
        raise NotImplementedError
    def toggle(self):
        self.set_open(not self.is_open)

class ServoValve(Valve):
    def __init__(self, servo_pin, led_pin, min_duty, max_duty):
        self._pwm = PWM(Pin(servo_pin))
        self._pwm.freq(50)
        self._led = Pin(led_pin, Pin.OUT)
        self._min, self._max = min_duty, max_duty
        self.is_open = False
        self.set_open(False)

    def _angle(self, a):
        a = max(0, min(180, a))
        self._pwm.duty_u16(int(self._min + (self._max - self._min) * (a / 180.0)))

    def set_open(self, opened):
        self.is_open = bool(opened)
        self._angle(180 if opened else 0)
        self._led.value(1 if opened else 0)

class Alarm:
    is_active = False
    def set_active(self, active):
        raise NotImplementedError

class BuzzerAlarm(Alarm):
    def __init__(self, pin, freq=1000, duty=32768):
        self._pwm = PWM(Pin(pin))
        self._pwm.freq(freq)
        self._duty = duty
        self.is_active = False
        self.set_active(False)

    def set_active(self, active):
        self.is_active = bool(active)
        self._pwm.duty_u16(self._duty if active else 0)

class PotSetpoint(SetpointSource):
    def __init__(self, pin, tank_height, min_level):
        self._adc = ADC(Pin(pin))
        self._h = tank_height
        self._min = min_level

    def read_setpoint_cm(self):
        t = int((self._adc.read_u16() / 65535) * self._h)
        return self._min + 1 if t <= self._min else t

class ToggleButton:
    def __init__(self, pin, debounce_ms=300):
        self._pin = Pin(pin, Pin.IN, Pin.PULL_DOWN)
        self._db = debounce_ms
        self._last = utime.ticks_ms()
        self._flag = False
        self._pin.irq(trigger=Pin.IRQ_RISING, handler=self._isr)

    def _isr(self, pin):
        now = utime.ticks_ms()
        if utime.ticks_diff(now, self._last) > self._db:
            self._flag = True
            self._last = now

    def pressed(self):
        if self._flag:
            self._flag = False
            return True
        return False

class BusProbe:
    def __init__(self, bus_id, sda_pin, scl_pin, echo_pin):
        self._bus = I2C(bus_id, sda=Pin(sda_pin), scl=Pin(scl_pin), freq=400000)
        self._echo = Pin(echo_pin, Pin.IN)

    def ping(self, addr, byte_val):
        self._bus.writeto(addr, bytearray([byte_val]))
        return time_pulse_us(self._echo, 1, 30000)

valve = ServoValve(15, 12, 1638, 8192)
alarm = BuzzerAlarm(16)
pot = PotSetpoint(26, 100, 20)
btn = ToggleButton(19, 10)
probe = BusProbe(0, 0, 1, 14)

setpoint_out: int = 0
pulse_out: int = 0
btn_was_pressed: bool = False

while True:
    if btn.pressed():
        btn_was_pressed = True
        valve.toggle()
        alarm.set_active(valve.is_open)
    setpoint_out = pot.read_setpoint_cm()
    pulse_out = probe.ping(39, 12)
    utime.sleep_ms(50)
"#;

    let parsed = fe.parse(src, &ctx).expect("parse MicroPython Phase 3 HAL");
    assert!(
        collect_foreign_sites(&parsed.value.program).is_empty(),
        "MicroPython Phase 3 HAL must have zero Foreign sites, got: {:#?}",
        collect_foreign_sites(&parsed.value.program)
    );

    // 1. Validate strictly with dendri-validate
    let proj = wrap_in_project(
        "pico_p3",
        "raspberry-pi-pico",
        &parsed.value,
        vec!["asl-core@1".to_owned(), "asl-oop@1".to_owned()],
    );
    let catalog = MemoryProfileCatalog::builtin_reference();
    let bag = validate_project(&proj, &catalog, &ValidateOptions::default());
    assert!(
        !bag.has_errors(),
        "MicroPython Phase 3 HAL failed dendri-validate: {:#?}",
        bag.all()
    );

    // 2. Verify LOSSLESS_ASL roundtrip
    let emitted = fe
        .emit(&parsed.value, &ctx)
        .expect("emit MicroPython Phase 3 HAL");
    let reparsed = fe
        .parse(&emitted.value, &ctx)
        .expect("re-parse emitted MicroPython Phase 3 HAL");
    assert_lossless_asl(&parsed.value.program, &reparsed.value.program).unwrap_or_else(|e| {
        panic!(
            "LOSSLESS_ASL failed on Phase 3 MicroPython:\n{e}\n--- emitted ---\n{}",
            emitted.value
        )
    });

    // 3. Execute live in dendri-vm with electrical I/O & dynamic IRQ
    let mut vm = BoardVm::new(&proj.boards[0], VmConfig::default()).expect("compile VM");
    let mut io = MemoryBoardIo::default();
    io.set_analog_in("GP26", 500_000_000, dendri_ast::AnalogStatus::Ok);
    io.set_pulse_in_us("GP14", 1_160);

    vm.boot(&mut io).expect("boot VM");
    assert_eq!(io.pwm_freqs.get("GP15"), Some(&50));
    assert_eq!(io.pwm_freqs.get("GP16"), Some(&1000));
    assert_eq!(io.pin_configs.get("GP12"), Some(&(1, 0)));
    assert_eq!(io.pin_configs.get("GP19"), Some(&(0, 2)));
    assert_eq!(io.digital_outputs.get("GP12"), Some(&false));
    assert_eq!(
        io.i2c_configs.get(&0),
        Some(&("GP0".to_owned(), "GP1".to_owned(), 400_000))
    );
    assert_eq!(vm.dynamic_method_irqs().len(), 1);

    // First cooperative iteration runs up to `utime.sleep_ms(50)` (`YieldWait`),
    // then finishes the trailing yield so the next tick starts a fresh `OB_MAIN` cycle.
    let _ = vm
        .step_cooperative_until(None, false, 10_000, &mut io)
        .expect("tick 1");
    assert_eq!(vm.get_global("setpoint_out"), Some(&Value::Dint(50)));
    assert_eq!(vm.get_global("pulse_out"), Some(&Value::Dint(1_160)));
    assert_eq!(vm.get_global("btn_was_pressed"), Some(&Value::Bool(false)));
    assert_eq!(io.i2c_tx_log, vec![(0, 39, 12)]);

    // Advance virtual clock beyond debounce_ms=10, trigger Rising edge on GP19, finish yield & run next cycle
    vm.sync_to_time_us(50_000);
    let fired = vm
        .trigger_dynamic_irq("GP19", dendri_ast::InterruptEdge::Rising, &mut io)
        .expect("dynamic IRQ");
    assert_eq!(fired, 1);

    let _ = vm
        .step_cooperative_until(None, false, 10_000, &mut io)
        .expect("finish yielded sleep");
    let _ = vm
        .step_cooperative_until(None, false, 10_000, &mut io)
        .expect("tick 2");
    assert_eq!(vm.get_global("btn_was_pressed"), Some(&Value::Bool(true)));
    assert_eq!(io.digital_outputs.get("GP12"), Some(&true));
    let servo_open_duty = io.pwm_outputs.get("GP15").copied().unwrap_or(0);
    let buzzer_on_duty = io.pwm_outputs.get("GP16").copied().unwrap_or(0);
    // 8192/65535 ~= 12.5% -> ~125_000_000; 32768/65535 ~= 50% -> ~500_000_000
    assert!(
        (124_900_000..=125_100_000).contains(&servo_open_duty),
        "got {servo_open_duty}"
    );
    assert!(
        (499_900_000..=500_100_000).contains(&buzzer_on_duty),
        "got {buzzer_on_duty}"
    );
}

#[test]
fn mpy_phase4_driver_idioms_lcd_hcsr04_subfb_roundtrip_and_vm() {
    use dendri_frontend_core::collect_foreign_sites;
    use dendri_vm::Value;

    let fe = MicropythonFrontend::new();
    let ctx = BoardContext::raspberry_pi_pico("pico_p4");
    let catalog = MemoryProfileCatalog::builtin_reference();

    let src = r#"import time
from machine import Pin, I2C, time_pulse_us
from time import sleep_ms, sleep_us
from micropython import const

__version__ = '0.2.1'
__author__ = 'Driver Author'
__license__ = 'Apache-2.0'

MASK_RS = 0x01
MASK_E = 0x04
SHIFT_BACKLIGHT = 3
SHIFT_DATA = 4

class LcdApi:
    LCD_CLR = 0x01
    LCD_HOME = 0x02
    LCD_ENTRY_MODE = 0x04
    LCD_ENTRY_INC = 0x02
    LCD_ON_CTRL = 0x08
    LCD_ON_DISPLAY = 0x04
    LCD_FUNCTION = 0x20
    LCD_FUNCTION_2LINES = 0x08
    LCD_FUNCTION_RESET = 0x30
    LCD_CGRAM = 0x40
    LCD_DDRAM = 0x80

    def __init__(self, num_lines, num_columns):
        self.num_lines = num_lines
        if self.num_lines > 4:
            self.num_lines = 4
        self.num_columns = num_columns
        if self.num_columns > 40:
            self.num_columns = 40
        self.cursor_x = 0
        self.cursor_y = 0
        self.implied_newline = False
        self.backlight = True
        self.clear()

    def clear(self):
        self.hal_write_command(self.LCD_CLR)
        self.hal_write_command(self.LCD_HOME)
        self.cursor_x = 0
        self.cursor_y = 0

    def move_to(self, cursor_x, cursor_y):
        self.cursor_x = cursor_x
        self.cursor_y = cursor_y
        addr = cursor_x & 0x3f
        if cursor_y & 1:
            addr += 0x40
        if cursor_y & 2:
            addr += self.num_columns
        self.hal_write_command(self.LCD_DDRAM | addr)

    def putchar(self, char):
        if char == '\n':
            if self.implied_newline:
                pass
            else:
                self.cursor_x = self.num_columns
        else:
            self.hal_write_data(ord(char))
            self.cursor_x += 1
        if self.cursor_x >= self.num_columns:
            self.cursor_x = 0
            self.cursor_y += 1
            self.implied_newline = (char != '\n')
        if self.cursor_y >= self.num_lines:
            self.cursor_y = 0
        self.move_to(self.cursor_x, self.cursor_y)

    def putstr(self, string):
        for char in string:
            self.putchar(char)

    def custom_char(self, location, charmap):
        location &= 0x7
        self.hal_write_command(self.LCD_CGRAM | (location << 3))
        self.hal_sleep_us(40)
        for i in range(8):
            self.hal_write_data(charmap[i])
            self.hal_sleep_us(40)
        self.move_to(self.cursor_x, self.cursor_y)

    def hal_write_command(self, cmd):
        raise NotImplementedError

    def hal_write_data(self, data):
        raise NotImplementedError

    def hal_sleep_us(self, usecs):
        time.sleep_us(usecs)

class I2cLcd(LcdApi):
    def __init__(self, i2c, i2c_addr, num_lines, num_columns):
        self.i2c = i2c
        self.i2c_addr = i2c_addr
        self.i2c.writeto(self.i2c_addr, bytearray([0]))
        sleep_ms(20)
        self.hal_write_init_nibble(self.LCD_FUNCTION_RESET)
        sleep_ms(5)
        LcdApi.__init__(self, num_lines, num_columns)
        cmd = self.LCD_FUNCTION
        if num_lines > 1:
            cmd |= self.LCD_FUNCTION_2LINES
        self.hal_write_command(cmd)

    def hal_write_init_nibble(self, nibble):
        byte = ((nibble >> 4) & 0x0f) << SHIFT_DATA
        self.i2c.writeto(self.i2c_addr, bytearray([byte | MASK_E]))
        self.i2c.writeto(self.i2c_addr, bytearray([byte]))

    def hal_write_command(self, cmd):
        byte = ((self.backlight << SHIFT_BACKLIGHT) | (((cmd >> 4) & 0x0f) << SHIFT_DATA))
        self.i2c.writeto(self.i2c_addr, bytearray([byte | MASK_E]))
        self.i2c.writeto(self.i2c_addr, bytearray([byte]))
        byte = ((self.backlight << SHIFT_BACKLIGHT) | ((cmd & 0x0f) << SHIFT_DATA))
        self.i2c.writeto(self.i2c_addr, bytearray([byte | MASK_E]))
        self.i2c.writeto(self.i2c_addr, bytearray([byte]))

    def hal_write_data(self, data):
        byte = (MASK_RS | (self.backlight << SHIFT_BACKLIGHT) | (((data >> 4) & 0x0f) << SHIFT_DATA))
        self.i2c.writeto(self.i2c_addr, bytearray([byte | MASK_E]))
        self.i2c.writeto(self.i2c_addr, bytearray([byte]))
        byte = (MASK_RS | (self.backlight << SHIFT_BACKLIGHT) | ((data & 0x0f) << SHIFT_DATA))
        self.i2c.writeto(self.i2c_addr, bytearray([byte | MASK_E]))
        self.i2c.writeto(self.i2c_addr, bytearray([byte]))

class HCSR04:
    def __init__(self, trigger_pin, echo_pin, echo_timeout_us=500*2*30):
        self.echo_timeout_us = echo_timeout_us
        self.trigger = Pin(trigger_pin, mode=Pin.OUT, pull=None)
        self.trigger.value(0)
        self.echo = Pin(echo_pin, mode=Pin.IN, pull=None)

    def _send_pulse_and_wait(self):
        self.trigger.value(0)
        sleep_us(5)
        self.trigger.value(1)
        sleep_us(10)
        self.trigger.value(0)
        try:
            pulse_time = time_pulse_us(self.echo, 1, self.echo_timeout_us)
            if pulse_time < 0:
                MAX_RANGE_IN_CM = const(500)
                pulse_time = int(MAX_RANGE_IN_CM * 29.1)
            return pulse_time
        except OSError as ex:
            if ex.args[0] == 110:
                raise OSError('Out of range')
            raise ex

    def distance_cm(self):
        pulse_time = self._send_pulse_and_wait()
        cms = (pulse_time / 2) / 29.1
        return cms

class UltrasonicLevel:
    def __init__(self, trig, echo, tank_height, samples=5):
        self._dev = HCSR04(trigger_pin=trig, echo_pin=echo)
        self._h = tank_height
        self._n = samples

    def read_level_cm(self):
        vals = []
        for _ in range(self._n):
            try:
                vals.append(self._dev.distance_cm())
            except OSError:
                vals.append(self._h)
        dist = sum(vals) / len(vals)
        level = self._h - dist
        return 0 if level < 0 else self._h if level > self._h else int(level)

class LcdDisplay:
    def __init__(self, i2c_id, sda, scl, freq, addr, rows, cols):
        i2c = I2C(i2c_id, sda=Pin(sda), scl=Pin(scl), freq=freq)
        self._lcd = I2cLcd(i2c, addr, rows, cols)

    def show_status(self, setpoint, level):
        self._lcd.clear()
        self._lcd.move_to(0, 0)
        self._lcd.putstr("Pret: {:>3}cm".format(setpoint))
        self._lcd.move_to(0, 1)
        self._lcd.putstr("Atual: {:>3}cm".format(level))

sensor = UltrasonicLevel(14, 15, 100, 3)
display = LcdDisplay(0, 0, 1, 400000, 0x27, 2, 16)
level_out = 0

while True:
    level_out = sensor.read_level_cm()
    display.show_status(50, level_out)
    sleep_ms(50)
"#;

    let parsed = fe.parse(src, &ctx).expect("parse Phase 4 MicroPython");
    assert!(
        collect_foreign_sites(&parsed.value.program).is_empty(),
        "expected ZERO Foreign sites, got: {:#?}",
        collect_foreign_sites(&parsed.value.program)
    );

    let proj = wrap_in_project(
        "pico_p4",
        "raspberry-pi-pico",
        &parsed.value,
        vec!["asl-core@1".to_owned(), "asl-oop@1".to_owned()],
    );
    let bag = validate_project(&proj, &catalog, &ValidateOptions::default());
    assert!(
        !bag.has_errors(),
        "Phase 4 MicroPython failed dendri-validate: {:#?}",
        bag.all()
    );

    // Emit -> re-parse LOSSLESS_ASL
    let emitted = fe
        .emit(&parsed.value, &ctx)
        .expect("emit Phase 4 MicroPython");
    let reparsed = fe
        .parse(&emitted.value, &ctx)
        .expect("re-parse emitted Phase 4 MicroPython");
    assert_lossless_asl(&parsed.value.program, &reparsed.value.program).unwrap_or_else(|e| {
        panic!(
            "LOSSLESS_ASL failed on Phase 4 MicroPython:\n{e}\n--- emitted ---\n{}",
            emitted.value
        )
    });

    // Execute live in dendri-vm & decode HD44780 4-bit data bytes straight off PCF8574 I2C bus!
    let mut vm = BoardVm::new(&proj.boards[0], VmConfig::default()).expect("compile VM");
    let mut io = MemoryBoardIo::default();
    // distance = (3783 / 2) / 29.1 = 65.0 cm -> level = 100 - 65 = 35 cm!
    io.set_pulse_in_us("GP15", 3_783);

    vm.boot(&mut io).expect("boot Phase 4 VM");
    assert_eq!(
        io.i2c_configs.get(&0),
        Some(&("GP0".to_owned(), "GP1".to_owned(), 400_000))
    );
    io.i2c_tx_log.clear();

    let _ = vm
        .step_cooperative_until(None, false, 10_000, &mut io)
        .expect("run 1 loop iteration");
    assert_eq!(vm.get_global("level_out"), Some(&Value::Dint(35)));

    // Decode every RS=1, E=1->0 latched character byte sent to PCF8574 addr 0x27!
    let mut data_nibbles: Vec<u8> = Vec::new();
    for &(bus, addr, byte) in &io.i2c_tx_log {
        assert_eq!(bus, 0);
        assert_eq!(addr, 0x27);
        // Latch on E=1 write with RS=1 (data write)
        if (byte & 0x05) == 0x05 {
            data_nibbles.push((byte >> 4) & 0x0F);
        }
    }
    let mut lcd_text = String::new();
    for &[hi, lo] in data_nibbles.as_chunks::<2>().0 {
        let ch = (hi << 4) | lo;
        lcd_text.push(char::from(ch));
    }
    assert_eq!(
        lcd_text,
        "Pret:  50cmAtual:  35cm",
        "PCF8574 HD44780 I2C data stream mismatch! raw log len={}",
        io.i2c_tx_log.len()
    );
}
