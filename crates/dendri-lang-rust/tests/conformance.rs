//! Shared conformance suite for the Wave 3 Rust Dendri HAL frontend (`dendri-lang-rust`).
//!
//! Every `evidence_test` referenced in `src/matrix.rs` is defined and verified here against:
//! - `LOSSLESS_ASL` (`parse(emit(M)) == M`) on certified `esp32-devkitc-v4` & `raspberry-pi-pico`
//! - `dendri-validate` (using `MemoryProfileCatalog::builtin_reference()`)
//! - `dendri-vm` real execution (`BoardVm`, including `asl-oop@1` traits & impls)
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
use dendri_lang_rust::RustFrontend;
use dendri_span::{ErrorCode, Span};
use dendri_validate::{MemoryProfileCatalog, ValidateOptions, validate_project};
use dendri_vm::{BoardVm, MemoryBoardIo, VmConfig};
use proptest::prelude::*;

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
            name: "rust-conformance".to_owned(),
            author: "dendriForge".to_owned(),
            description: "Wave 3 Rust HAL conformance fixture".to_owned(),
        },
        libraries: Vec::new(),
        packs: Vec::new(),
        comments: Vec::new(),
        boards: vec![Board {
            id: board_id.to_owned(),
            profile: profile.to_owned(),
            authoring_language: AuthoringLanguage::Rust,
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
fn rust_roundtrip_esp32_and_pico_hal_io() {
    let fe = RustFrontend::new();
    let esp_src = r#"// ESP32 button + LED + ADC + PWM + IRQ demo
use dendri_hal::prelude::*;

pub struct Program {
    pub led: PinOut,
    pub btn: PinIn,
    pub pot: AdcPin,
    pub motor_pwm: PwmPin,
    pub press_count: i32,
    pub level: i32,
}

impl Program {
    pub fn new() -> Self {
        Self {
            led: PinOut::new(PinId::Gpio2),
            btn: PinIn::new(PinId::Gpio4, Pull::Up),
            pot: AdcPin::new(PinId::Gpio32),
            motor_pwm: PwmPin::new(PinId::Gpio18),
            press_count: 0,
            level: 0,
        }
    }

    #[dendri_irq(pin = btn, edge = falling)]
    pub fn on_btn(&mut self) {
        self.press_count = self.press_count + 1;
    }

    pub fn setup(&mut self) {
        self.led.write(false);
    }

    pub fn loop_tick(&mut self) {
        if self.btn.read() {
            self.led.write(true);
        } else {
            self.led.write(false);
        }
        self.level = self.pot.read_code();
        self.motor_pwm.write_duty_code(self.level);
        delay_ms(10);
    }
}
"#;

    let esp_ctx = BoardContext::esp32_devkitc_v4("esp32_rs");
    let parsed = fe.parse(esp_src, &esp_ctx).expect("parse ESP32 Rust");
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

    let project = wrap_in_project(
        "esp32_rs",
        "esp32-devkitc-v4",
        &parsed.value,
        vec!["asl-core@1".to_owned()],
    );
    let catalog = MemoryProfileCatalog::builtin_reference();
    let vbag = validate_project(&project, &catalog, &ValidateOptions::default());
    assert!(
        !vbag.has_errors(),
        "ESP32 Rust program must validate cleanly: {vbag:?}"
    );

    let emitted = fe.emit(&parsed.value, &esp_ctx).expect("emit ESP32 Rust");
    assert!(!contains_banned_magic_comment(&emitted.value));
    assert!(!emitted.value.contains(&ASL_ANALOG_FULL_SCALE.to_string()));
    assert!(!emitted.value.contains("unsafe"));
    verify_frontend_roundtrip(&fe, &parsed.value, &esp_ctx).expect("ESP32 LOSSLESS_ASL");

    // Pico RP2040 check
    let pico_src = r#"use dendri_hal::prelude::*;

pub struct Program {
    pub led: PinOut,
    pub pot: AdcPin,
    pub servo: PwmPin,
}

impl Program {
    pub fn new() -> Self {
        Self {
            led: PinOut::new(PinId::Gp25),
            pot: AdcPin::new(PinId::Gp26),
            servo: PwmPin::new(PinId::Gp15),
        }
    }

    pub fn setup(&mut self) {
        self.led.write(true);
    }

    pub fn loop_tick(&mut self) {
        let mut raw: i32 = self.pot.read_code();
        self.servo.write_duty_code(raw);
        delay_ms(5);
    }
}
"#;
    let pico_ctx = BoardContext::raspberry_pi_pico("pico_rs");
    let pico_parsed = fe.parse(pico_src, &pico_ctx).expect("parse Pico Rust");
    let pico_proj = wrap_in_project(
        "pico_rs",
        "raspberry-pi-pico",
        &pico_parsed.value,
        vec!["asl-core@1".to_owned()],
    );
    let pbag = validate_project(&pico_proj, &catalog, &ValidateOptions::default());
    assert!(
        !pbag.has_errors(),
        "Pico Rust program must validate cleanly: {pbag:?}"
    );
    verify_frontend_roundtrip(&fe, &pico_parsed.value, &pico_ctx).expect("Pico LOSSLESS_ASL");
}

#[test]
fn rust_control_flow_types_and_expressions_roundtrip() {
    let fe = RustFrontend::new();
    let ctx = BoardContext::raspberry_pi_pico("pico_ctrl_rs");
    let src = r#"use dendri_hal::prelude::*;

pub const LIMIT: i32 = 10;

#[derive(Clone, Copy, Default)]
pub struct Telemetry {
    pub temp: f32,
    pub count: i32,
}

#[repr(i32)]
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Idle = 0,
    Run = 1,
    Fault = 2,
}

pub fn compute(x: i32) -> i32 {
    let mut acc: i32 = 0;
    for i in 0..x {
        if i == 2 {
            continue;
        }
        if i > 6 {
            break;
        }
        acc = acc + i;
    }
    return acc;
}

pub struct Program {
    pub samples: [i32; 4],
    pub total: i32,
    pub state: i32,
}

impl Program {
    pub fn new() -> Self {
        Self {
            samples: [0; 4],
            total: 0,
            state: 0,
        }
    }

    pub fn loop_tick(&mut self) {
        let mut n: i32 = 0;
        while n < 4 {
            self.samples[(n as usize)] = compute(n + 3);
            n = n + 1;
        }
        match self.state {
            0 => {
                self.state = 1;
            }
            1..=2 => {
                self.state = 0;
            }
            _ => {
                self.state = 0;
            }
        }
        self.total = self.total + self.samples[(2 as usize)];
    }
}
"#;
    let parsed = fe
        .parse(src, &ctx)
        .expect("parse Rust control flow & types");
    assert_eq!(parsed.value.program.types.len(), 2);
    assert_eq!(parsed.value.program.data.len(), 4);

    let project = wrap_in_project(
        "pico_ctrl_rs",
        "raspberry-pi-pico",
        &parsed.value,
        vec!["asl-core@1".to_owned()],
    );
    let catalog = MemoryProfileCatalog::builtin_reference();
    let vbag = validate_project(&project, &catalog, &ValidateOptions::default());
    assert!(
        !vbag.has_errors(),
        "Rust control flow & types must validate cleanly: {vbag:?}"
    );
    verify_frontend_roundtrip(&fe, &parsed.value, &ctx).expect("Rust control flow LOSSLESS_ASL");
}

#[test]
fn rust_numeric_contract_and_reduced_rational() {
    let fe = RustFrontend::new();
    let esp_ctx = BoardContext::esp32_devkitc_v4("esp32_num_rs");
    let uno_ctx = BoardContext::arduino_uno_r3("uno_num_rs");
    let plc_ctx = BoardContext::plc_1200_open_1214("plc_num_rs");

    let uno_10bit = uno_ctx.codecs.get("uno_10bit").unwrap();
    let esp_12bit = esp_ctx.codecs.get("esp32_adc1_12bit").unwrap();
    let plc_27648 = plc_ctx.codecs.get("plc_span_27648").unwrap();

    let p1 = ReducedRationalPlan::compute(uno_10bit, esp_12bit).unwrap();
    let expr1 = p1.emit_rust("raw");
    assert!(!expr1.contains("1000000000"));
    assert!(!expr1.contains("1_000_000_000"));

    let p2 = ReducedRationalPlan::compute(esp_12bit, plc_27648).unwrap();
    let expr2 = p2.emit_rust("self.pot.read_code()");
    assert!(!expr2.contains("1000000000"));
    assert!(!expr2.contains("1_000_000_000"));

    let prog = BoardProgram {
        imports: vec!["std.iec.*".to_owned(), "std.rust.*".to_owned()],
        hardware: vec![
            HardwareBinding {
                id: NodeId::new("n_hw_pot"),
                label: "pot".to_owned(),
                pin: "GPIO32".to_owned(),
                kind: HardwareKind::AnalogIn,
                pull: PullMode::None,
                active_low: false,
                codec: Some("esp32_adc1_12bit".to_owned()),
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
                pin: "GPIO18".to_owned(),
                kind: HardwareKind::PwmOut,
                pull: PullMode::None,
                active_low: false,
                codec: Some("esp32_ledc_10bit".to_owned()),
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
                codec_id: "esp32_adc1_12bit".to_owned(),
            }),
            initial: Some(Expr::new(
                ExprKind::Literal(Literal::Int(0)),
                Span::default(),
            )),
            span: Span::default(),
        }],
        modules: Vec::new(),
        pous: vec![Pou {
            id: NodeId::new("n_main"),
            name: "OB_MAIN".to_owned(),
            kind: PouKind::Ob { ob: ObKind::Main },
            preferred_view: Some(AuthoringLanguage::Rust),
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
                                                "esp32_adc1_12bit".to_owned(),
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
                                                                    "esp32_ledc_10bit".to_owned(),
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
    let bundle = BoardProgramBundle::new(prog);
    let emitted = fe.emit(&bundle, &esp_ctx).expect("emit numeric Rust");
    assert!(emitted.value.contains("self.pot.read_code()"));
    assert!(
        emitted
            .value
            .contains("self.out_pwm.write_duty_code(self.raw)")
    );
    assert!(!emitted.value.contains("1000000000"));
    verify_frontend_roundtrip(&fe, &bundle, &esp_ctx).expect("numeric Rust roundtrip");
}

#[test]
fn rust_asl_oop_v1_traits_impls_and_vm_execution() {
    let fe = RustFrontend::new();
    let ctx = BoardContext::esp32_devkitc_v4("esp32_oop_rs");
    let src = r#"use dendri_hal::prelude::*;

pub trait IActuator {
    fn set_speed(&mut self, target: i32);
    fn get_speed(&mut self) -> i32;
}

pub struct Motor {
    pub speed: i32,
    pub max_speed: i32,
}

impl Default for Motor {
    fn default() -> Self {
        Self {
            speed: 0,
            max_speed: 100,
        }
    }
}

impl IActuator for Motor {
    fn set_speed(&mut self, target: i32) {
        self.speed = self.clamp_speed(target);
    }

    fn get_speed(&mut self) -> i32 {
        return self.speed;
    }
}

impl Motor {
    fn clamp_speed(&mut self, v: i32) -> i32 {
        if v > self.max_speed {
            return self.max_speed;
        }
        if v < 0 {
            return 0;
        }
        return v;
    }
}

pub struct Program {
    pub drive: Motor,
    pub actual_speed: i32,
}

impl Program {
    pub fn new() -> Self {
        Self {
            drive: Motor::default(),
            actual_speed: 0,
        }
    }

    pub fn setup(&mut self) {
        self.drive.set_speed(150);
    }

    pub fn loop_tick(&mut self) {
        self.actual_speed = self.drive.get_speed();
    }
}
"#;
    let parsed = fe.parse(src, &ctx).expect("parse asl-oop@1 Rust");
    let project = wrap_in_project(
        "esp32_oop_rs",
        "esp32-devkitc-v4",
        &parsed.value,
        vec!["asl-core@1".to_owned(), "asl-oop@1".to_owned()],
    );
    let catalog = MemoryProfileCatalog::builtin_reference();
    let vbag = validate_project(&project, &catalog, &ValidateOptions::default());
    assert!(
        !vbag.has_errors(),
        "asl-oop@1 Rust traits/impls must validate cleanly: {vbag:?}"
    );
    verify_frontend_roundtrip(&fe, &parsed.value, &ctx).expect("Rust OOP LOSSLESS_ASL");

    let cfg = VmConfig {
        codecs: ctx.codecs.clone(),
        ..Default::default()
    };
    let mut vm = BoardVm::new(&project.boards[0], cfg).expect("create BoardVm");
    let mut io = MemoryBoardIo::default();
    vm.boot(&mut io).expect("run setup()");
    let _ = vm
        .step_cooperative(1_000, &mut io)
        .expect("run loop_tick()");

    let actual = vm
        .get_global("actual_speed")
        .expect("actual_speed global")
        .as_i128()
        .expect("int value");
    assert_eq!(actual, 100);
}

#[test]
fn rust_hostile_comment_corpus_c1_through_c5() {
    let fe = RustFrontend::new();
    let mut ctx = BoardContext::esp32_devkitc_v4("esp32_c3_rs");

    for enc in [
        CommentEncoding::Utf8Passthrough,
        CommentEncoding::AsciiFold,
        CommentEncoding::WarnOnly,
    ] {
        ctx.comment_encoding = enc;
        verify_hostile_corpus_on_frontend(&fe, &ctx)
            .unwrap_or_else(|e| panic!("C3 failed for {enc:?}: {e:?}"));
    }

    ctx.comment_encoding = CommentEncoding::Utf8Passthrough;
    let src = r#"//! Módulo principal UTF-8: café 24V ±5% ⚙️
use dendri_hal::prelude::*;

/// Constante de segurança
pub const MAX_RPM: i32 = 1500; // limite nominal

pub struct Program {
    /* bloco /* aninhado */ em Rust */
    pub led: PinOut,
}

impl Program {
    pub fn new() -> Self {
        Self {
            led: PinOut::new(PinId::Gpio2),
        }
    }

    pub fn loop_tick(&mut self) {
        // Aciona saída
        self.led.write(true); // liga
    }
}
"#;
    let parsed = fe.parse(src, &ctx).expect("parse commented Rust");
    assert_c5_comment_fields(&parsed.value.comments).expect("C5 fields valid");

    let emitted1 = fe.emit(&parsed.value, &ctx).expect("emit #1");
    let reparsed = fe.parse(&emitted1.value, &ctx).expect("reparse #1");
    assert_c1_multiset_invariant(&parsed.value.comments, &reparsed.value.comments)
        .expect("C1 multiset invariant");
    assert_c4_reimport_idempotence(&fe, &parsed.value.comments, &ctx).expect("C4 idempotence");
}

#[test]
fn rust_three_level_foreign_and_export_guard() {
    let fe = RustFrontend::new();
    let mut ctx = BoardContext::esp32_devkitc_v4("esp32_foreign_rs");
    let src = r#"use dendri_hal::prelude::*;
use core::sync::atomic::Ordering;

pub struct Program {
    pub led: PinOut,
}

impl Program {
    pub fn new() -> Self {
        Self {
            led: PinOut::new(PinId::Gpio2),
        }
    }

    pub fn loop_tick(&mut self) {
        debug_assert!(true);
        self.led.write(true);
    }
}
"#;
    let parsed = fe.parse(src, &ctx).expect("parse Rust Foreign(F0)");
    assert!(
        parsed
            .value
            .program
            .types
            .iter()
            .any(|t| matches!(t, dendri_ast::TypeDecl::Foreign { .. })),
        "`use core::sync::atomic::Ordering;` preserved as Decl::Foreign(F0)"
    );

    let emitted_same = fe.emit(&parsed.value, &ctx).expect("same-lang emit ok");
    assert!(
        emitted_same
            .value
            .contains("use core::sync::atomic::Ordering;")
    );
    assert!(emitted_same.value.contains("debug_assert!(true);"));

    // Cross-language C++ foreign node MUST be blocked unless allow_foreign_export = true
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

    ctx.allow_foreign_export = true;
    let allowed = fe
        .emit(&cross_bundle, &ctx)
        .expect("allow_foreign_export succeeds");
    assert!(allowed.value.contains("NOT TRANSLATED"));
}

#[test]
fn rust_derived_projection_from_ladder_and_grafcet() {
    let fe = RustFrontend::new();
    let ctx = BoardContext::raspberry_pi_pico("pico_visual_rs");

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
        .expect("project Ladder -> Rust");
    assert!(ld_emit.value.contains("pub fn loop_tick(&mut self)"));
    assert!(ld_emit.value.contains("self.motor_on"));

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
        .expect("project GRAFCET -> Rust");
    assert!(sfc_emit.value.contains("pub fn loop_tick(&mut self)"));
    assert!(sfc_emit.value.contains("self.motor_on"));
}

proptest! {
    #[test]
    fn rust_proptest_lossless_asl_roundtrip(
        init_a in -500i32..500,
        init_b in 1i32..100,
        limit in 1i32..12,
        use_pico in any::<bool>(),
    ) {
        let fe = RustFrontend::new();
        let (ctx, out_pin, in_pin) = if use_pico {
            (BoardContext::raspberry_pi_pico("pico_rp"), "Gp25", "Gp2")
        } else {
            (BoardContext::esp32_devkitc_v4("esp_rp"), "Gpio2", "Gpio4")
        };
        let src = format!(r#"use dendri_hal::prelude::*;

pub struct Program {{
    pub led: PinOut,
    pub btn: PinIn,
    pub a: i32,
    pub b: i32,
}}

impl Program {{
    pub fn new() -> Self {{
        Self {{
            led: PinOut::new(PinId::{out_pin}),
            btn: PinIn::new(PinId::{in_pin}, Pull::Up),
            a: {init_a},
            b: {init_b},
        }}
    }}

    pub fn loop_tick(&mut self) {{
        for i in 0..{limit} {{
            self.a = self.a + self.b;
        }}
        if self.btn.read() {{
            self.led.write(true);
        }} else {{
            self.led.write(false);
        }}
    }}
}}
"#);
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
fn rust_negative_fixtures_cover_all_error_codes() {
    let fe = RustFrontend::new();
    let esp_ctx = BoardContext::esp32_devkitc_v4("esp32_neg_rs");

    // 1. ERR_UNKNOWN_PORT
    let err = fe
        .parse(
            "use dendri_hal::prelude::*;\npub struct Program { pub led: PinOut }\nimpl Program { pub fn new() -> Self { Self { led: PinOut::new(PinId::Gpio99) } } }\n",
            &esp_ctx,
        )
        .expect_err("Gpio99 does not exist");
    assert!(
        err.iter()
            .any(|d| d.code == ErrorCode::ErrUnknownPort && d.span.is_some())
    );

    // 2. ERR_PIN_CAPABILITY_MISMATCH (GPIO34 is input-only on ESP32!)
    let err = fe
        .parse(
            "use dendri_hal::prelude::*;\npub struct Program { pub led: PinOut }\nimpl Program { pub fn new() -> Self { Self { led: PinOut::new(PinId::Gpio34) } } }\n",
            &esp_ctx,
        )
        .expect_err("GPIO34 is input-only");
    assert!(
        err.iter()
            .any(|d| d.code == ErrorCode::ErrPinCapabilityMismatch && d.span.is_some())
    );

    // 3. ERR_HARDWARE_PIN_CONFLICT
    let err = fe
        .parse(
            "use dendri_hal::prelude::*;\npub struct Program { pub a: PinOut, pub b: PinIn }\nimpl Program { pub fn new() -> Self { Self { a: PinOut::new(PinId::Gpio2), b: PinIn::new(PinId::Gpio2, Pull::None) } } }\n",
            &esp_ctx,
        )
        .expect_err("duplicate GPIO2 binding");
    assert!(
        err.iter()
            .any(|d| d.code == ErrorCode::ErrHardwarePinConflict && d.span.is_some())
    );

    // 4. ERR_BREAK_OUTSIDE_LOOP & ERR_CONTINUE_OUTSIDE_LOOP
    let err = fe
        .parse("pub fn bad() { break; continue; }\n", &esp_ctx)
        .expect_err("break/continue outside loop");
    assert!(err.iter().any(|d| d.code == ErrorCode::ErrBreakOutsideLoop));
    assert!(
        err.iter()
            .any(|d| d.code == ErrorCode::ErrContinueOutsideLoop)
    );

    // 5. ERR_UNRESOLVED_ISR
    let err = fe
        .parse(
            "pub struct Program {}\nimpl Program { pub fn new() -> Self { Self {} } #[dendri_irq(pin = ghost, edge = rising)] pub fn on_g(&mut self) {} }\n",
            &esp_ctx,
        )
        .expect_err("unknown IRQ pin");
    assert!(err.iter().any(|d| d.code == ErrorCode::ErrUnresolvedIsr));

    // 6. ERR_ISR_FORBIDDEN_OP
    let err = fe
        .parse(
            "use dendri_hal::prelude::*;\npub struct Program { pub btn: PinIn }\nimpl Program { pub fn new() -> Self { Self { btn: PinIn::new(PinId::Gpio4, Pull::Up) } } #[dendri_irq(pin = btn, edge = falling)] pub fn on_btn(&mut self) { delay_ms(5); } }\n",
            &esp_ctx,
        )
        .expect_err("delay_ms inside ISR");
    assert!(err.iter().any(|d| d.code == ErrorCode::ErrIsrForbiddenOp));

    // 7. ERR_TOML_SYNTAX (chained comparison rejected)
    let err = fe
        .parse("pub fn bad() { let x: bool = 1 < 2 < 3; }\n", &esp_ctx)
        .expect_err("chained comparison rejected");
    assert!(err.iter().any(|d| d.code == ErrorCode::ErrTomlSyntax));

    // 8. WARN_DUTY_CLAMPED (exceeds ESP32 10-bit LEDC max 1023)
    let out = fe
        .parse(
            "use dendri_hal::prelude::*;\npub struct Program { pub p: PwmPin }\nimpl Program { pub fn new() -> Self { Self { p: PwmPin::new(PinId::Gpio18) } } pub fn loop_tick(&mut self) { self.p.write_duty_code(5000); } }\n",
            &esp_ctx,
        )
        .expect("duty clamp is a warning");
    assert!(
        out.diagnostics
            .iter()
            .any(|d| d.code == ErrorCode::WarnDutyClamped)
    );

    let entries = dendri_lang_rust::feature_matrix_entries();
    assert_eq!(entries.len(), 10);
}

#[test]
fn rust_extends_super_const_tuples_ctor_and_vm() {
    use dendri_frontend_core::collect_foreign_sites;
    use dendri_vm::Value;
    let fe = RustFrontend::new();
    let ctx = BoardContext::raspberry_pi_pico("pico_rs");
    let src = r#"use dendri_hal::prelude::*;

pub struct Valve {
    pub is_open: bool,
}

impl Default for Valve {
    fn default() -> Self {
        Self { is_open: false }
    }
}

impl Valve {
    pub const BASE_OFFSET: i32 = 7;

    pub fn set_open(&mut self, opened: bool) {
        self.is_open = opened;
    }

    pub fn toggle(&mut self) {
        self.set_open(!self.is_open);
    }
}

pub struct ServoValve {
    pub base: Valve,
    pub angle: i32,
    pub bias: i32,
}

impl Default for ServoValve {
    fn default() -> Self {
        Self {
            base: Valve::default(),
            angle: 0,
            bias: 0,
        }
    }
}

impl core::ops::Deref for ServoValve {
    type Target = Valve;
    fn deref(&self) -> &Self::Target { &self.base }
}

impl core::ops::DerefMut for ServoValve {
    fn deref_mut(&mut self) -> &mut Self::Target { &mut self.base }
}

impl ServoValve {
    pub fn init(&mut self, initial_bias: i32) {
        self.bias = initial_bias;
    }

    pub fn set_open(&mut self, opened: bool) {
        self.base.set_open(opened);
        if opened {
            self.angle = 90 + self.bias;
        } else {
            self.angle = 0;
        }
    }
}

pub fn main() {
    let (mut open_out, mut angle_out) = (false, 0);
    let mut sum_out: i32 = 0;
    let mut valve = ServoValve::new(5);
    valve.toggle();
    loop {
        open_out = valve.is_open;
        angle_out = valve.angle;
        sum_out = valve.angle + Valve::BASE_OFFSET;
    }
}
"#;
    let parsed = fe
        .parse(src, &ctx)
        .expect("Rust EXTENDS/SUPER/const/tuple/ctor program must parse cleanly");
    assert!(
        collect_foreign_sites(&parsed.value.program).is_empty(),
        "expected zero Foreign nodes, got: {:#?}",
        collect_foreign_sites(&parsed.value.program)
    );

    let board = Board {
        id: "pico_rs".to_owned(),
        profile: "raspberry-pi-pico".to_owned(),
        authoring_language: AuthoringLanguage::Rust,
        execution: ExecutionKind::Cooperative,
        scan_period_us: None,
        layout: BoardLayout::default(),
        program: parsed.value.program.clone(),
        comments: parsed.value.comments.clone(),
        assumptions: Vec::new(),
        presentation: parsed.value.presentation.clone(),
        span: Span::default(),
    };
    let project = Project {
        hmi: None,
        source: None,
        meta: ProjectMeta {
            asl_version: dendri_ast::ASL_VERSION.to_owned(),
            requires: vec!["asl-core@1".to_owned(), "asl-oop@1".to_owned()],
            name: "RustExtendsSuper".to_owned(),
            author: "Test".to_owned(),
            description: "Rust EXTENDS + SUPER + tuple + ctor test".to_owned(),
        },
        libraries: Vec::new(),
        packs: Vec::new(),
        boards: vec![board.clone()],
        components: Vec::new(),
        wires: Vec::new(),
        comments: Vec::new(),
    };
    let catalog = MemoryProfileCatalog::builtin_reference();
    let bag = validate_project(&project, &catalog, &ValidateOptions::default());
    assert!(
        !bag.has_errors(),
        "Rust EXTENDS program failed dendri-validate: {:#?}",
        bag.all()
    );

    let mut vm = BoardVm::new(&board, VmConfig::default()).expect("BoardVm compile");
    let mut io = MemoryBoardIo::default();
    vm.step_cooperative(0, &mut io).expect("step cooperative");
    assert_eq!(vm.get_global("open_out"), Some(&Value::Bool(true)));
    assert_eq!(vm.get_global("angle_out"), Some(&Value::Dint(95)));
    assert_eq!(vm.get_global("sum_out"), Some(&Value::Dint(102)));

    let emitted = fe.emit(&parsed.value, &ctx).expect("emit Rust").value;
    assert!(
        emitted.contains("pub base: Valve,"),
        "expected embedded `pub base: Valve,`:\n{emitted}"
    );
    assert!(
        emitted.contains("self.base.set_open(opened);"),
        "expected `self.base.set_open(opened);`:\n{emitted}"
    );
    assert!(
        emitted.contains("pub const BASE_OFFSET: i32 = 7;"),
        "expected `pub const BASE_OFFSET: i32 = 7;`:\n{emitted}"
    );
}

#[test]
fn rust_phase3_hardware_handle_fbs_hal_and_roundtrip() {
    use dendri_frontend_core::collect_foreign_sites;
    let fe = RustFrontend::new();
    let ctx = BoardContext::raspberry_pi_pico("pico_rs_hal");
    let src = r#"use dendri_hal::prelude::*;

pub struct HalDevice {
    pub _pwm: i32,
    pub _led: i32,
    pub _adc: i32,
    pub _btn: i32,
    pub _echo: i32,
    pub _bus: i32,
    pub _hits: i32,
}

impl Default for HalDevice {
    fn default() -> Self {
        Self {
            _pwm: 15,
            _led: 12,
            _adc: 26,
            _btn: 19,
            _echo: 14,
            _bus: 0,
            _hits: 0,
        }
    }
}

impl HalDevice {
    pub fn init(&mut self, pwm_pin: i32, led_pin: i32) {
        self._pwm = pwm_pin;
        self._led = led_pin;
        pin_config(self._led, 1, 0);
        pin_config(self._btn, 0, 2);
        pwm_set_freq(self._pwm, 50);
        self._bus = i2c_init(0, 0, 1, 400000);
        irq_attach(self._btn, 1, "_isr");
    }

    pub fn set_open(&mut self, opened: bool) {
        digital_write(self._led, to_bool(opened));
        pwm_write_u16(self._pwm, if opened { 4915 } else { 1638 });
        i2c_write_byte(self._bus, 39, if opened { 12 } else { 8 });
    }

    pub fn read_sensor(&mut self) -> i32 {
        return adc_read_u16(self._adc) + pulse_in_us(self._echo, true, 30000);
    }

    pub fn read_led(&mut self) -> bool {
        return digital_read(self._led);
    }

    fn _isr(&mut self, pin: i32) {
        self._hits = self._hits + 1;
    }
}

pub fn main() {
    let mut dev = HalDevice::new(15, 12);
    let mut reading: i32 = 0;
    let mut led_state: bool = false;
    dev.set_open(true);
    loop {
        reading = dev.read_sensor();
        led_state = dev.read_led();
    }
}
"#;

    let parsed = fe
        .parse(src, &ctx)
        .expect("Rust Phase 3 HAL must parse cleanly");
    assert!(
        collect_foreign_sites(&parsed.value.program).is_empty(),
        "expected zero Foreign nodes, got: {:#?}",
        collect_foreign_sites(&parsed.value.program)
    );

    let board = Board {
        id: "pico_rs_hal".to_owned(),
        profile: "raspberry-pi-pico".to_owned(),
        authoring_language: AuthoringLanguage::Rust,
        execution: ExecutionKind::Cooperative,
        scan_period_us: None,
        layout: BoardLayout::default(),
        program: parsed.value.program.clone(),
        comments: parsed.value.comments.clone(),
        assumptions: Vec::new(),
        presentation: parsed.value.presentation.clone(),
        span: Span::default(),
    };
    let project = Project {
        hmi: None,
        source: None,
        meta: ProjectMeta {
            asl_version: dendri_ast::ASL_VERSION.to_owned(),
            requires: vec!["asl-core@1".to_owned(), "asl-oop@1".to_owned()],
            name: "RustPhase3Hal".to_owned(),
            author: "Test".to_owned(),
            description: "Rust Phase 3 HAL conformance".to_owned(),
        },
        libraries: Vec::new(),
        packs: Vec::new(),
        boards: vec![board],
        components: Vec::new(),
        wires: Vec::new(),
        comments: Vec::new(),
    };
    let catalog = MemoryProfileCatalog::builtin_reference();
    let bag = validate_project(&project, &catalog, &ValidateOptions::default());
    assert!(
        !bag.has_errors(),
        "Rust Phase 3 HAL failed dendri-validate: {:#?}",
        bag.all()
    );

    let emitted = fe.emit(&parsed.value, &ctx).expect("emit Rust").value;
    assert!(emitted.contains("pin_config(self._led, 1, 0)"), "{emitted}");
    assert!(emitted.contains("pwm_set_freq(self._pwm, 50)"), "{emitted}");
    assert!(emitted.contains("pwm_write_u16(self._pwm"), "{emitted}");
    assert!(emitted.contains("adc_read_u16(self._adc)"), "{emitted}");
    assert!(
        emitted.contains("pulse_in_us(self._echo, true, 30000)"),
        "{emitted}"
    );
    assert!(emitted.contains("i2c_init(0, 0, 1, 400000)"), "{emitted}");
    assert!(emitted.contains("i2c_write_byte(self._bus"), "{emitted}");
    assert!(
        emitted.contains("irq_attach(self._btn, 1, \"_isr\")"),
        "{emitted}"
    );
    assert!(emitted.contains("digital_write(self._led"), "{emitted}");
    assert!(emitted.contains("digital_read(self._led)"), "{emitted}");
    let reparsed = fe.parse(&emitted, &ctx).expect("re-parse Rust Phase 3 HAL");
    assert!(collect_foreign_sites(&reparsed.value.program).is_empty());
}

#[test]
fn rust_phase4_string_primitives_subfb_composition_and_arrays() {
    use dendri_frontend_core::collect_foreign_sites;
    let fe = RustFrontend::new();
    let ctx = BoardContext::raspberry_pi_pico("pico_rs_p4");
    let src = r#"use dendri_hal::prelude::*;

pub struct LcdApi {
    pub backlight: bool,
    pub last_ord: i32,
}

impl Default for LcdApi {
    fn default() -> Self {
        Self {
            backlight: true,
            last_ord: 0,
        }
    }
}

impl LcdApi {
    pub const LCD_CLR: i32 = 1;

    pub(crate) fn hal_write_data(&mut self, byte_val: i32) {
        self.last_ord = byte_val;
    }

    pub fn putchar(&mut self, ch: String) {
        if ch == "\n" {
            self.hal_write_data(10);
        } else {
            self.hal_write_data(str_ord(ch));
        }
    }

    pub fn putstr(&mut self, text: String) {
        let mut ch: String = String::new();
        for i in 0..str_len(text) {
            ch = str_char_at(text, i);
            self.putchar(ch);
        }
    }

    pub fn custom_char(&mut self, loc: i32, charmap: [i32; 8]) {
        for i in 0..8 {
            self.hal_write_data(charmap[i as usize] + loc);
        }
    }
}

pub struct I2cLcd {
    pub base: LcdApi,
    pub _bus: i32,
    pub _addr: i32,
}

impl Default for I2cLcd {
    fn default() -> Self {
        Self {
            base: LcdApi::default(),
            _bus: 0,
            _addr: 39,
        }
    }
}

impl I2cLcd {
    pub fn init(&mut self, bus_id: i32, addr: i32) {
        self._bus = bus_id;
        self._addr = addr;
        i2c_write_byte(self._bus, self._addr, LcdApi::LCD_CLR | ((self.backlight as i32) << 3));
    }
}

pub struct LcdDisplay {
    pub _lcd: I2cLcd,
}

impl Default for LcdDisplay {
    fn default() -> Self {
        Self {
            _lcd: I2cLcd::default(),
        }
    }
}

impl LcdDisplay {
    pub fn init(&mut self, bus_id: i32) {
        self._lcd.init(bus_id, 39);
    }

    pub fn show_status(&mut self, sp: i32) {
        self._lcd.putstr(str_concat(str_concat("Pret: ", int_to_str_pad(sp, 3)), "cm\n"));
    }
}

pub fn main() {
    let mut disp = LcdDisplay::default();
    disp.init(0);
    loop {
        disp.show_status(50);
    }
}
"#;

    let parsed = fe.parse(src, &ctx).expect("parse Rust Phase 4");
    assert!(
        collect_foreign_sites(&parsed.value.program).is_empty(),
        "expected 0 Foreign nodes, got: {:#?}",
        collect_foreign_sites(&parsed.value.program)
    );
    let board = Board {
        id: "pico_rs_p4".to_owned(),
        profile: "raspberry-pi-pico".to_owned(),
        authoring_language: AuthoringLanguage::Rust,
        execution: ExecutionKind::Cooperative,
        scan_period_us: None,
        layout: BoardLayout::default(),
        program: parsed.value.program.clone(),
        comments: parsed.value.comments.clone(),
        assumptions: Vec::new(),
        presentation: parsed.value.presentation.clone(),
        span: Span::default(),
    };
    let project = Project {
        hmi: None,
        source: None,
        meta: ProjectMeta {
            asl_version: dendri_ast::ASL_VERSION.to_owned(),
            requires: vec!["asl-core@1".to_owned(), "asl-oop@1".to_owned()],
            name: "RustPhase4Strings".to_owned(),
            author: "Test".to_owned(),
            description: "Rust Phase 4 string primitives and sub-FB composition".to_owned(),
        },
        libraries: Vec::new(),
        packs: Vec::new(),
        boards: vec![board],
        components: Vec::new(),
        wires: Vec::new(),
        comments: Vec::new(),
    };
    let catalog = MemoryProfileCatalog::builtin_reference();
    let bag = validate_project(&project, &catalog, &ValidateOptions::default());
    assert!(
        !bag.has_errors(),
        "Rust Phase 4 failed dendri-validate: {:#?}",
        bag.all()
    );

    let emitted = fe
        .emit(&parsed.value, &ctx)
        .expect("emit Rust Phase 4")
        .value;
    assert!(emitted.contains("str_len(text)"), "{emitted}");
    assert!(emitted.contains("str_char_at(text, i)"), "{emitted}");
    assert!(emitted.contains("str_ord(ch)"), "{emitted}");
    assert!(emitted.contains("str_concat("), "{emitted}");
    assert!(emitted.contains("int_to_str_pad(sp, 3)"), "{emitted}");
    assert!(emitted.contains("\"\\n\""), "{emitted}");
    assert!(emitted.contains("charmap: [i32; 8]"), "{emitted}");
    let reparsed = fe.parse(&emitted, &ctx).expect("re-parse Rust Phase 4");
    assert!(collect_foreign_sites(&reparsed.value.program).is_empty());
}

#[test]
fn rust_phase5_multifile_toposort_cross_module_traits_and_consts() {
    use dendri_frontend_core::collect_foreign_sites;
    let ctx = BoardContext::raspberry_pi_pico("pico_rs_p5");
    // Reverse dependency order: `display/lcd_display.rs` before `drivers/pico_i2c_lcd.rs`
    // before `drivers/lcd_api.rs` and `ui/base.rs`.
    let files: &[(&str, &str)] = &[
        (
            "src/display/lcd_display.rs",
            r#"use dendri_hal::prelude::*;
use crate::drivers::pico_i2c_lcd::*;
use crate::ui::base::*;

pub struct LcdDisplay {
    pub _lcd: I2cLcd,
}

impl Default for LcdDisplay {
    fn default() -> Self {
        Self { _lcd: I2cLcd::default() }
    }
}

impl LcdDisplay {
    pub fn init(&mut self, bus_id: i32) {
        self._lcd.init(bus_id);
    }
}

impl Display for LcdDisplay {
    fn show_message(&mut self, text: &str) {
        self._lcd.write_cmd(1);
        self._lcd.putstr(text);
    }
}
"#,
        ),
        (
            "src/drivers/pico_i2c_lcd.rs",
            r#"use dendri_hal::prelude::*;
use crate::drivers::lcd_api::*;

pub struct I2cLcd {
    pub base: LcdApi,
    pub _bus: i32,
}

impl Default for I2cLcd {
    fn default() -> Self {
        Self { base: LcdApi::default(), _bus: 0 }
    }
}

impl I2cLcd {
    pub fn init(&mut self, bus_id: i32) {
        self._bus = bus_id;
        self.write_cmd(LcdApi::LCD_CLR);
    }

    pub fn write_cmd(&mut self, cmd: i32) {
        i2c_write_byte(self._bus, 39, cmd);
    }
}
"#,
        ),
        (
            "src/drivers/lcd_api.rs",
            r#"use dendri_hal::prelude::*;

pub struct LcdApi {
    pub last_len: i32,
}

impl Default for LcdApi {
    fn default() -> Self {
        Self { last_len: 0 }
    }
}

impl LcdApi {
    pub const LCD_CLR: i32 = 1;

    pub fn write_cmd(&mut self, cmd: i32) {
        self.last_len = cmd;
    }

    pub fn putstr(&mut self, text: &str) {
        self.last_len = str_len(text);
    }
}
"#,
        ),
        (
            "src/ui/base.rs",
            r#"use dendri_hal::prelude::*;

pub trait Display {
    fn show_message(&mut self, text: &str);
}
"#,
        ),
        (
            "src/main.rs",
            r#"use dendri_hal::prelude::*;
use crate::display::lcd_display::*;

pub struct Program {
    pub disp: LcdDisplay,
}

impl Program {
    pub fn new() -> Self {
        Self { disp: LcdDisplay::default() }
    }

    pub fn setup(&mut self) {
        self.disp.init(0);
        self.disp.show_message("OK");
    }

    pub fn loop_tick(&mut self) {
        delay_ms(100);
    }
}
"#,
        ),
    ];

    let parsed = dendri_lang_rust::parse_multi_file_project(files, &ctx)
        .expect("parse multi-file Rust OOP project");
    assert!(
        collect_foreign_sites(&parsed.value.program).is_empty(),
        "expected 0 Foreign nodes, got: {:#?}",
        collect_foreign_sites(&parsed.value.program)
    );
    assert_eq!(parsed.value.program.modules.len(), 4);

    let catalog = MemoryProfileCatalog::builtin_reference();
    let project = Project {
        hmi: None,
        source: None,
        meta: ProjectMeta {
            asl_version: dendri_ast::ASL_VERSION.to_owned(),
            requires: vec!["asl-core@1".to_owned(), "asl-oop@1".to_owned()],
            name: "RustPhase5MultiFile".to_owned(),
            author: "Test".to_owned(),
            description: "Rust Phase 5 multi-file OOP toposort".to_owned(),
        },
        libraries: Vec::new(),
        packs: Vec::new(),
        boards: vec![Board {
            id: "pico_rs_p5".to_owned(),
            profile: "raspberry-pi-pico".to_owned(),
            authoring_language: AuthoringLanguage::Rust,
            execution: ExecutionKind::Cooperative,
            scan_period_us: None,
            layout: BoardLayout::default(),
            program: parsed.value.program.clone(),
            comments: parsed.value.comments.clone(),
            assumptions: Vec::new(),
            presentation: parsed.value.presentation.clone(),
            span: Span::default(),
        }],
        components: Vec::new(),
        wires: Vec::new(),
        comments: Vec::new(),
    };
    let bag = validate_project(&project, &catalog, &ValidateOptions::default());
    assert!(
        !bag.has_errors(),
        "multi-file Rust OOP failed dendri-validate: {:#?}",
        bag.all()
    );

    let emitted = dendri_lang_rust::emit_multi_file_project(&parsed.value, &ctx)
        .expect("emit multi-file Rust OOP")
        .value;
    let disp_rs = emitted
        .get("src/display/lcd_display.rs")
        .expect("src/display/lcd_display.rs");
    assert!(
        disp_rs.contains("impl Display for LcdDisplay"),
        "expected cross-module `impl Display for LcdDisplay`:\n{disp_rs}"
    );
    let pico_rs = emitted
        .get("src/drivers/pico_i2c_lcd.rs")
        .expect("src/drivers/pico_i2c_lcd.rs");
    assert!(
        pico_rs.contains("LcdApi::LCD_CLR"),
        "expected cross-module `LcdApi::LCD_CLR`:\n{pico_rs}"
    );
    let refs: Vec<(&str, &str)> = emitted
        .iter()
        .map(|(k, v)| (k.as_str(), v.as_str()))
        .collect();
    let reparsed =
        dendri_lang_rust::parse_multi_file_project(&refs, &ctx).expect("re-parse multi-file Rust");
    assert!(collect_foreign_sites(&reparsed.value.program).is_empty());
}
