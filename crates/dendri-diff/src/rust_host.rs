//! Deterministic Host `rustc` (`--edition 2024 -D warnings`, `#![forbid(unsafe_code)]`)
//! Differential Runner (Wave 3, ADR-004).
//!
//! Emits canonical zero-`unsafe` Edition 2024 Rust from ASL via `dendri-lang-rust`, compiles it
//! with the real host `rustc --edition 2024 -D warnings` against a deterministic `dendri_hal`
//! module (virtual clock, GPIO, ADC, PWM), executes the native binary, and asserts bit-identical
//! traces against `dendri-vm`.

use crate::toolchain::{DiffError, Toolchains};
use dendri_ast::{
    ASL_ANALOG_FULL_SCALE, AnalogStatus, AuthoringLanguage, Board, BoardLayout, Comment,
    CommentAnchor, CommentOrigin, CommentPlacement, CommentStyle, ExecutionKind,
};
use dendri_frontend_core::{
    BoardContext, BoardProgramBundle, LanguageFrontend, LanguageId, hostile_comment_corpus,
};
use dendri_lang_rust::RustFrontend;
use dendri_span::Span;
use dendri_vm::{BoardVm, MemoryBoardIo, VmConfig};
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::fs;
use std::process::Command;

/// Single deterministic input stimulus step for a Wave 3 Rust differential scenario.
#[derive(Debug, Clone)]
pub struct RustStep {
    pub digital_inputs: BTreeMap<String, bool>,
    pub analog_inputs_ppb: BTreeMap<String, i32>,
}

/// Complete Wave 3 Rust HAL differential scenario.
#[derive(Debug, Clone)]
pub struct RustDiffScenario {
    pub name: &'static str,
    pub ctx: BoardContext,
    pub bundle: BoardProgramBundle,
    pub adc_max: i64,
    pub pwm_max: i64,
    pub watch_digital_ports: Vec<String>,
    pub watch_pwm_ports: Vec<String>,
    pub watch_globals: Vec<String>,
    pub steps: Vec<RustStep>,
}

/// Deterministic zero-`unsafe` Edition 2024 `dendri_hal` host module compiled alongside emitted code.
const DENDRI_HAL_SHIM_RS: &str = r#"#![forbid(unsafe_code)]
#![allow(dead_code, unused_imports, unused_mut, unused_parens, clippy::all)]

pub mod dendri_hal {
    pub mod prelude {
        use std::cell::RefCell;
        use std::collections::BTreeMap;

        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
        pub enum PinId {
            Gpio2, Gpio4, Gpio5, Gpio12, Gpio13, Gpio14, Gpio15, Gpio16, Gpio17, Gpio18, Gpio19,
            Gpio21, Gpio22, Gpio23, Gpio25, Gpio26, Gpio27, Gpio32, Gpio33, Gpio34, Gpio35, Gpio36,
            Gpio39,
            Gp0, Gp1, Gp2, Gp3, Gp4, Gp5, Gp6, Gp7, Gp8, Gp9, Gp10, Gp11, Gp12, Gp15, Gp16, Gp17,
            Gp18, Gp19, Gp22, Gp25, Gp26, Gp27, Gp28,
            D0, D1, D2, D3, D4, D5, D6, D7, D8, D9, D10, D11, D12, D13,
            A0, A1, A2, A3, A4, A5,
        }

        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub enum Pull {
            None,
            Up,
            Down,
        }

        #[derive(Default)]
        pub struct HalState {
            pub digital_in: BTreeMap<PinId, bool>,
            pub digital_out: BTreeMap<PinId, bool>,
            pub analog_code: BTreeMap<PinId, i32>,
            pub pwm_code: BTreeMap<PinId, i32>,
            pub pwm_max: i32,
            pub virtual_us: u64,
        }

        thread_local! {
            pub static HAL: RefCell<HalState> = RefCell::new(HalState {
                pwm_max: 65_535,
                ..Default::default()
            });
        }

        pub fn hal_set_pwm_max(max_n: i32) {
            HAL.with(|h| h.borrow_mut().pwm_max = max_n);
        }

        pub fn hal_set_digital_in(pin: PinId, high: bool) {
            HAL.with(|h| { h.borrow_mut().digital_in.insert(pin, high); });
        }

        pub fn hal_set_analog_code(pin: PinId, code: i32) {
            HAL.with(|h| { h.borrow_mut().analog_code.insert(pin, code); });
        }

        pub fn hal_get_digital_out(pin: PinId) -> bool {
            HAL.with(|h| h.borrow().digital_out.get(&pin).copied().unwrap_or(false))
        }

        pub fn hal_get_pwm_code(pin: PinId) -> i32 {
            HAL.with(|h| h.borrow().pwm_code.get(&pin).copied().unwrap_or(0))
        }

        pub struct PinOut {
            pin: PinId,
        }

        impl PinOut {
            pub fn new(pin: PinId) -> Self {
                HAL.with(|h| { h.borrow_mut().digital_out.entry(pin).or_insert(false); });
                Self { pin }
            }

            pub fn write(&mut self, high: bool) {
                HAL.with(|h| { h.borrow_mut().digital_out.insert(self.pin, high); });
            }

            pub fn set_high(&mut self) { self.write(true); }
            pub fn set_low(&mut self) { self.write(false); }
        }

        pub struct PinIn {
            pin: PinId,
            _pull: Pull,
        }

        impl PinIn {
            pub fn new(pin: PinId, pull: Pull) -> Self {
                Self { pin, _pull: pull }
            }

            pub fn read(&self) -> bool {
                HAL.with(|h| {
                    let st = h.borrow();
                    if let Some(&v) = st.digital_in.get(&self.pin) {
                        v
                    } else {
                        st.digital_out.get(&self.pin).copied().unwrap_or(false)
                    }
                })
            }
        }

        pub struct AdcPin {
            pin: PinId,
        }

        impl AdcPin {
            pub fn new(pin: PinId) -> Self { Self { pin } }

            pub fn read_code(&self) -> i32 {
                HAL.with(|h| h.borrow().analog_code.get(&self.pin).copied().unwrap_or(0))
            }

            pub fn read_u16(&self) -> i32 {
                self.read_code()
            }
        }

        pub struct PwmPin {
            pin: PinId,
        }

        impl PwmPin {
            pub fn new(pin: PinId) -> Self {
                HAL.with(|h| { h.borrow_mut().pwm_code.insert(pin, 0); });
                Self { pin }
            }

            pub fn write_duty_code(&mut self, val: i32) {
                HAL.with(|h| {
                    let mut st = h.borrow_mut();
                    let clamped = val.clamp(0, st.pwm_max);
                    st.pwm_code.insert(self.pin, clamped);
                });
            }
        }

        pub fn delay_ms(ms: i32) {
            HAL.with(|h| h.borrow_mut().virtual_us += (ms.max(0) as u64) * 1_000);
        }

        pub fn delay_us(us: i32) {
            HAL.with(|h| h.borrow_mut().virtual_us += us.max(0) as u64);
        }

        pub fn millis() -> u32 {
            HAL.with(|h| (h.borrow().virtual_us / 1_000) as u32)
        }

        pub fn micros() -> u32 {
            HAL.with(|h| h.borrow().virtual_us as u32)
        }

        pub fn hal_println<T: std::fmt::Display>(_val: T) {}
    }
}
"#;

/// Builds all 4 Wave 3 Rust HAL differential scenarios (ESP32 GPIO, ESP32 12-bit ADC / 10-bit PWM,
/// `asl-oop@1` trait/impl dispatch, and `C3` hostile comments).
pub fn build_rust_scenarios() -> Result<Vec<RustDiffScenario>, DiffError> {
    let fe = RustFrontend::new();
    let mut scenarios = Vec::new();

    // Scenario 1: ESP32 digital button -> LED + counter
    {
        let ctx = BoardContext::esp32_devkitc_v4("esp32_rs_gpio");
        let src = r#"use dendri_hal::prelude::*;

pub struct Program {
    pub led: PinOut,
    pub btn: PinIn,
    pub toggles: i32,
}

impl Program {
    pub fn new() -> Self {
        Self {
            led: PinOut::new(PinId::Gpio2),
            btn: PinIn::new(PinId::Gpio4, Pull::Up),
            toggles: 0,
        }
    }

    pub fn setup(&mut self) {
        self.led.write(false);
    }

    pub fn loop_tick(&mut self) {
        if self.btn.read() {
            self.led.write(true);
            self.toggles = self.toggles + 1;
        } else {
            self.led.write(false);
        }
    }
}
"#;
        let parsed = fe.parse(src, &ctx).map_err(|d| DiffError::FrontendFailed {
            scenario: "rust_esp32_button_led".to_owned(),
            details: format!("{d:?}"),
        })?;
        let steps = [false, true, true, false, true, false]
            .into_iter()
            .map(|pressed| {
                let mut digital_inputs = BTreeMap::new();
                digital_inputs.insert("GPIO4".to_owned(), pressed);
                RustStep {
                    digital_inputs,
                    analog_inputs_ppb: BTreeMap::new(),
                }
            })
            .collect();
        scenarios.push(RustDiffScenario {
            name: "rust_esp32_button_led",
            ctx,
            bundle: parsed.value,
            adc_max: 4_095,
            pwm_max: 1_023,
            watch_digital_ports: vec!["GPIO2".to_owned()],
            watch_pwm_ports: Vec::new(),
            watch_globals: vec!["toggles".to_owned()],
            steps,
        });
    }

    // Scenario 2: RP2040 Pico 12-bit ADC -> u16 PWM via native code
    {
        let ctx = BoardContext::raspberry_pi_pico("pico_rs_adc");
        let src = r#"use dendri_hal::prelude::*;

pub struct Program {
    pub pot: AdcPin,
    pub pwm: PwmPin,
    pub last_code: i32,
}

impl Program {
    pub fn new() -> Self {
        Self {
            pot: AdcPin::new(PinId::Gp26),
            pwm: PwmPin::new(PinId::Gp15),
            last_code: 0,
        }
    }

    pub fn setup(&mut self) {
        self.pwm.write_duty_code(0);
    }

    pub fn loop_tick(&mut self) {
        self.last_code = self.pot.read_code();
        self.pwm.write_duty_code(self.last_code);
    }
}
"#;
        let parsed = fe.parse(src, &ctx).map_err(|d| DiffError::FrontendFailed {
            scenario: "rust_pico_adc_pwm".to_owned(),
            details: format!("{d:?}"),
        })?;
        let full = i32::try_from(ASL_ANALOG_FULL_SCALE).unwrap_or(1_000_000_000);
        let steps = [0, full / 4, full / 2, (full / 4) * 3, full]
            .into_iter()
            .map(|ppb| {
                let mut analog_inputs_ppb = BTreeMap::new();
                analog_inputs_ppb.insert("GP26".to_owned(), ppb);
                RustStep {
                    digital_inputs: BTreeMap::new(),
                    analog_inputs_ppb,
                }
            })
            .collect();
        scenarios.push(RustDiffScenario {
            name: "rust_pico_adc_pwm",
            ctx,
            bundle: parsed.value,
            adc_max: 4_095,
            pwm_max: 65_535,
            watch_digital_ports: Vec::new(),
            watch_pwm_ports: vec!["GP15".to_owned()],
            watch_globals: vec!["last_code".to_owned()],
            steps,
        });
    }

    // Scenario 3: asl-oop@1 trait + struct + Default + private helper method
    {
        let ctx = BoardContext::esp32_devkitc_v4("esp32_rs_oop");
        let src = r#"use dendri_hal::prelude::*;

pub trait IController {
    fn step(&mut self, delta: i32) -> i32;
}

pub struct Accumulator {
    pub value: i32,
    pub cap: i32,
}

impl Default for Accumulator {
    fn default() -> Self {
        Self {
            value: 10,
            cap: 25,
        }
    }
}

impl IController for Accumulator {
    fn step(&mut self, delta: i32) -> i32 {
        self.value = self.limit_val(self.value + delta);
        return self.value;
    }
}

impl Accumulator {
    fn limit_val(&mut self, x: i32) -> i32 {
        if x > self.cap {
            return self.cap;
        }
        return x;
    }
}

pub struct Program {
    pub ctrl: Accumulator,
    pub out_val: i32,
}

impl Program {
    pub fn new() -> Self {
        Self {
            ctrl: Accumulator::default(),
            out_val: 0,
        }
    }

    pub fn setup(&mut self) {
        self.out_val = self.ctrl.step(5);
    }

    pub fn loop_tick(&mut self) {
        self.out_val = self.ctrl.step(6);
    }
}
"#;
        let parsed = fe.parse(src, &ctx).map_err(|d| DiffError::FrontendFailed {
            scenario: "rust_esp32_asl_oop_trait".to_owned(),
            details: format!("{d:?}"),
        })?;
        let steps = (0..4)
            .map(|_| RustStep {
                digital_inputs: BTreeMap::new(),
                analog_inputs_ppb: BTreeMap::new(),
            })
            .collect();
        scenarios.push(RustDiffScenario {
            name: "rust_esp32_asl_oop_trait",
            ctx,
            bundle: parsed.value,
            adc_max: 4_095,
            pwm_max: 1_023,
            watch_digital_ports: Vec::new(),
            watch_pwm_ports: Vec::new(),
            watch_globals: vec!["out_val".to_owned()],
            steps,
        });
    }

    // Scenario 4: Full C3 hostile comment corpus embedded in zero-unsafe Edition 2024 Rust
    {
        let ctx = BoardContext::esp32_devkitc_v4("esp32_rs_c3");
        let src = r#"use dendri_hal::prelude::*;

pub struct Program {
    pub led: PinOut,
    pub count: i32,
}

impl Program {
    pub fn new() -> Self {
        Self {
            led: PinOut::new(PinId::Gpio2),
            count: 0,
        }
    }

    pub fn loop_tick(&mut self) {
        self.count = self.count + 1;
        if (self.count % 2) == 1 {
            self.led.write(true);
        } else {
            self.led.write(false);
        }
    }
}
"#;
        let mut parsed = fe.parse(src, &ctx).map_err(|d| DiffError::FrontendFailed {
            scenario: "rust_c3_hostile_comments".to_owned(),
            details: format!("{d:?}"),
        })?;
        for (idx, hc) in hostile_comment_corpus().into_iter().enumerate() {
            parsed.value.comments.push(Comment {
                id: format!("c3_rs_{idx}"),
                anchor: CommentAnchor::Board {
                    id: ctx.board_id.clone(),
                },
                placement: CommentPlacement::Header,
                token_ordinal: None,
                text: hc.text,
                origin: CommentOrigin {
                    language: LanguageId::Rust.as_str().to_owned(),
                    style: CommentStyle::Line,
                },
                span: Span::default(),
            });
        }
        let steps = (0..4)
            .map(|_| RustStep {
                digital_inputs: BTreeMap::new(),
                analog_inputs_ppb: BTreeMap::new(),
            })
            .collect();
        scenarios.push(RustDiffScenario {
            name: "rust_c3_hostile_comments",
            ctx,
            bundle: parsed.value,
            adc_max: 4_095,
            pwm_max: 1_023,
            watch_digital_ports: vec!["GPIO2".to_owned()],
            watch_pwm_ports: Vec::new(),
            watch_globals: vec!["count".to_owned()],
            steps,
        });
    }

    Ok(scenarios)
}

/// Emits Rust via `RustFrontend`, compiles with real **`rustc --edition 2024 -D warnings`**
/// (`#![forbid(unsafe_code)]`), runs the native binary, and asserts bit-identical traces vs `dendri-vm`.
pub fn run_rust_host_scenario(
    scenario: &RustDiffScenario,
    toolchains: &Toolchains,
) -> Result<Vec<String>, DiffError> {
    let rustc_bin = toolchains.require_rustc()?;

    let fe = RustFrontend::new();
    let emitted =
        fe.emit(&scenario.bundle, &scenario.ctx)
            .map_err(|d| DiffError::FrontendFailed {
                scenario: scenario.name.to_owned(),
                details: format!("{d:?}"),
            })?;

    let vm_trace = run_rust_scenario_on_vm(scenario)?;

    let tmp = tempfile::tempdir().map_err(|source| DiffError::Io {
        context: format!("tempdir for {}", scenario.name),
        source,
    })?;

    let mut combined = String::from(DENDRI_HAL_SHIM_RS);
    combined.push_str("\nmod user_prog {\n    use crate::dendri_hal;\n");
    for line in emitted.value.lines() {
        combined.push_str("    ");
        combined.push_str(line);
        combined.push('\n');
    }
    combined.push_str("}\n\n");
    combined.push_str(&build_rust_main(scenario));

    let src_path = tmp.path().join("main.rs");
    let bin_path = tmp.path().join("runner");
    fs::write(&src_path, &combined).map_err(|source| DiffError::Io {
        context: "write main.rs".to_owned(),
        source,
    })?;

    let compile = Command::new(rustc_bin)
        .arg("--edition=2024")
        .arg("-D")
        .arg("warnings")
        .arg("-O")
        .arg(&src_path)
        .arg("-o")
        .arg(&bin_path)
        .output()
        .map_err(|source| DiffError::Io {
            context: format!("spawn {}", rustc_bin.display()),
            source,
        })?;

    if !compile.status.success() {
        return Err(DiffError::CompileFailed {
            tool: "rustc --edition 2024 -D warnings",
            scenario: scenario.name.to_owned(),
            stderr: format!(
                "{}\n--- emitted Rust ---\n{}",
                String::from_utf8_lossy(&compile.stderr),
                emitted.value
            ),
        });
    }

    let run = Command::new(&bin_path)
        .output()
        .map_err(|source| DiffError::Io {
            context: format!("run {}", bin_path.display()),
            source,
        })?;
    if !run.status.success() {
        return Err(DiffError::ExecutionFailed {
            tool: "rust-host binary",
            scenario: scenario.name.to_owned(),
            stderr: String::from_utf8_lossy(&run.stderr).into_owned(),
        });
    }

    let host_trace: Vec<String> = String::from_utf8_lossy(&run.stdout)
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(str::to_owned)
        .collect();

    if host_trace != vm_trace {
        return Err(DiffError::TraceMismatch {
            scenario: scenario.name.to_owned(),
            oracle: "rustc-edition-2024",
            expected: vm_trace.join(" | "),
            actual: host_trace.join(" | "),
        });
    }

    Ok(vm_trace)
}

fn run_rust_scenario_on_vm(scenario: &RustDiffScenario) -> Result<Vec<String>, DiffError> {
    let board = Board {
        id: scenario.ctx.board_id.clone(),
        profile: scenario.ctx.profile_id.clone(),
        authoring_language: AuthoringLanguage::Rust,
        execution: ExecutionKind::Cooperative,
        scan_period_us: None,
        layout: BoardLayout::default(),
        program: scenario.bundle.program.clone(),
        comments: scenario.bundle.comments.clone(),
        assumptions: scenario.bundle.assumptions.clone(),
        presentation: scenario.bundle.presentation.clone(),
        span: Span::default(),
    };
    let cfg = VmConfig {
        codecs: scenario.ctx.codecs.clone(),
        ..Default::default()
    };
    let mut vm = BoardVm::new(&board, cfg).map_err(|e| DiffError::VmFailed {
        scenario: scenario.name.to_owned(),
        details: e.to_string(),
    })?;
    let mut io = MemoryBoardIo::default();
    vm.boot(&mut io).map_err(|e| DiffError::VmFailed {
        scenario: scenario.name.to_owned(),
        details: e.to_string(),
    })?;

    let scale_i64 = i64::try_from(ASL_ANALOG_FULL_SCALE).unwrap_or(1_000_000_000);
    let mut trace = Vec::with_capacity(scenario.steps.len());
    for (idx, step) in scenario.steps.iter().enumerate() {
        for (port, &high) in &step.digital_inputs {
            io.set_digital_in(port, high);
        }
        for (port, &ppb) in &step.analog_inputs_ppb {
            io.set_analog_in(port, ppb, AnalogStatus::Ok);
        }
        let _ = vm
            .step_cooperative(1_000, &mut io)
            .map_err(|e| DiffError::VmFailed {
                scenario: scenario.name.to_owned(),
                details: e.to_string(),
            })?;

        let mut parts = vec![format!("step={idx}")];
        for port in &scenario.watch_digital_ports {
            let v = io.digital_outputs.get(port).copied().unwrap_or(false);
            parts.push(format!("D[{port}]={}", if v { 1 } else { 0 }));
        }
        for port in &scenario.watch_pwm_ports {
            let duty_ppb = io.pwm_outputs.get(port).copied().unwrap_or(0);
            let code =
                ((i64::from(duty_ppb) * scenario.pwm_max) / scale_i64).clamp(0, scenario.pwm_max);
            parts.push(format!("PWM[{port}]={code}"));
        }
        for g in &scenario.watch_globals {
            let val = vm.get_global(g).and_then(|v| v.as_i128().ok()).unwrap_or(0);
            parts.push(format!("G[{g}]={val}"));
        }
        trace.push(parts.join(" "));
    }
    Ok(trace)
}

fn port_to_pin_variant(port: &str) -> String {
    if let Some(rest) = port.strip_prefix("GPIO") {
        return format!("Gpio{rest}");
    }
    if let Some(rest) = port.strip_prefix("GP") {
        return format!("Gp{rest}");
    }
    port.to_owned()
}

fn build_rust_main(scenario: &RustDiffScenario) -> String {
    let has_setup = scenario.bundle.program.pous.iter().any(|p| {
        matches!(
            p.kind,
            dendri_ast::PouKind::Ob {
                ob: dendri_ast::ObKind::Startup
            }
        )
    });
    let scale_i64 = i64::try_from(ASL_ANALOG_FULL_SCALE).unwrap_or(1_000_000_000);

    let mut s = String::from("fn main() {\n    use dendri_hal::prelude::*;\n");
    let _ = writeln!(s, "    hal_set_pwm_max({});", scenario.pwm_max);
    s.push_str("    let mut app = user_prog::Program::new();\n");
    if has_setup {
        s.push_str("    app.setup();\n");
    }

    for (idx, step) in scenario.steps.iter().enumerate() {
        for (port, &high) in &step.digital_inputs {
            let var = port_to_pin_variant(port);
            let _ = writeln!(s, "    hal_set_digital_in(PinId::{var}, {high});");
        }
        for (port, &ppb) in &step.analog_inputs_ppb {
            let var = port_to_pin_variant(port);
            let code = ((i64::from(ppb) * scenario.adc_max) / scale_i64).clamp(0, scenario.adc_max);
            let _ = writeln!(s, "    hal_set_analog_code(PinId::{var}, {code});");
        }
        s.push_str("    app.loop_tick();\n");
        let mut fmt_parts = vec![format!("step={idx}")];
        let mut fmt_args = Vec::new();
        for port in &scenario.watch_digital_ports {
            let var = port_to_pin_variant(port);
            fmt_parts.push(format!("D[{port}]={{}}"));
            fmt_args.push(format!(
                "if hal_get_digital_out(PinId::{var}) {{ 1 }} else {{ 0 }}"
            ));
        }
        for port in &scenario.watch_pwm_ports {
            let var = port_to_pin_variant(port);
            fmt_parts.push(format!("PWM[{port}]={{}}"));
            fmt_args.push(format!("hal_get_pwm_code(PinId::{var})"));
        }
        for g in &scenario.watch_globals {
            fmt_parts.push(format!("G[{g}]={{}}"));
            fmt_args.push(format!("app.{g}"));
        }
        if fmt_args.is_empty() {
            let _ = writeln!(s, "    println!(\"{}\");", fmt_parts.join(" "));
        } else {
            let _ = writeln!(
                s,
                "    println!(\"{}\", {});",
                fmt_parts.join(" "),
                fmt_args.join(", ")
            );
        }
    }
    s.push_str("}\n");
    s
}
