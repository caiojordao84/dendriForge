//! Deterministic Host MicroPython / Python 3 Differential Runner (Wave 2, ADR-004).
//!
//! Emits canonical MicroPython from ASL via `dendri-lang-micropython`, executes it on
//! `micropython` (or host `python3`) against a deterministic `machine` + `time` shim,
//! and verifies bit-identical pin, `duty_u16`, and global variable traces against `dendri-vm`.

use crate::scenarios::{SIGNED_DIVISION_CASES, SIGNED_DIVISION_CPP};
use crate::toolchain::{DiffError, Toolchains};
use dendri_ast::{
    ASL_ANALOG_FULL_SCALE, AnalogStatus, AuthoringLanguage, Board, BoardLayout, Comment,
    CommentAnchor, CommentOrigin, CommentPlacement, CommentStyle, ExecutionKind,
};
use dendri_frontend_core::{
    BoardContext, BoardProgramBundle, LanguageFrontend, LanguageId, hostile_comment_corpus,
};
use dendri_lang_cpp::CppFrontend;
use dendri_lang_micropython::MicropythonFrontend;
use dendri_span::Span;
use dendri_vm::{BoardVm, MemoryBoardIo, Value, VmConfig};
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::fs;
use std::process::Command;

/// Single deterministic input stimulus + observation step for a MicroPython differential scenario.
#[derive(Debug, Clone)]
pub struct MpyStep {
    /// Digital input pin values (`port_id -> high`).
    pub digital_inputs: BTreeMap<String, bool>,
    /// Analog input pin values in canonical `ANALOG` ppb (`0..=1_000_000_000`).
    pub analog_inputs_ppb: BTreeMap<String, i32>,
}

/// Complete Wave 2 MicroPython differential test scenario.
#[derive(Debug, Clone)]
pub struct MpyDiffScenario {
    pub name: &'static str,
    pub ctx: BoardContext,
    pub bundle: BoardProgramBundle,
    pub watch_digital_ports: Vec<String>,
    pub watch_pwm_ports: Vec<String>,
    pub watch_globals: Vec<String>,
    pub steps: Vec<MpyStep>,
}

/// Deterministic Python `machine.py` shim mirroring certified ESP32 & RP2040 `Pin`/`ADC`/`PWM`.
const MACHINE_SHIM_PY: &str = r#"# Deterministic dendriForge host machine shim (MicroPython differential gate)
class _HostState:
    digital_in = {}
    digital_out = {}
    analog_u16 = {}
    pwm_u16 = {}
    virtual_us = 0

def _norm_pin(pin_arg):
    if isinstance(pin_arg, Pin):
        return pin_arg.pin_id
    return pin_arg

class Pin:
    IN = 0
    OUT = 1
    PULL_UP = 2
    PULL_DOWN = 3
    IRQ_RISING = 1
    IRQ_FALLING = 2
    IRQ_CHANGE = 3

    def __init__(self, pin_id, mode=IN, pull=None):
        self.pin_id = pin_id
        self.mode = mode
        self.pull = pull
        if pin_id not in _HostState.digital_out:
            _HostState.digital_out[pin_id] = False

    def value(self, v=None):
        if v is None:
            if self.pin_id in _HostState.digital_in:
                return bool(_HostState.digital_in[self.pin_id])
            return bool(_HostState.digital_out.get(self.pin_id, False))
        _HostState.digital_out[self.pin_id] = bool(v)
        return None

    def on(self):
        self.value(True)

    def off(self):
        self.value(False)

    def irq(self, trigger=IRQ_RISING, handler=None):
        self._irq_trigger = trigger
        self._irq_handler = handler

class ADC:
    def __init__(self, pin):
        self.pin_id = _norm_pin(pin)

    def read_u16(self):
        return int(_HostState.analog_u16.get(self.pin_id, 0))

    def read(self):
        return (self.read_u16() * 4095) // 65535

class PWM:
    def __init__(self, pin, freq=1000):
        self.pin_id = _norm_pin(pin)
        self.freq = freq
        _HostState.pwm_u16[self.pin_id] = 0

    def duty_u16(self, val=None):
        if val is None:
            return int(_HostState.pwm_u16.get(self.pin_id, 0))
        clamped = max(0, min(65535, int(val)))
        _HostState.pwm_u16[self.pin_id] = clamped
        return None
"#;

/// Deterministic Python `time` shim patching `sleep_ms`, `sleep_us`, `ticks_ms`, `ticks_us`, `ticks_diff`.
const TIME_SHIM_PY: &str = r#"# Deterministic dendriForge host time shim
import machine

def sleep_ms(ms):
    machine._HostState.virtual_us += int(ms) * 1000

def sleep_us(us):
    machine._HostState.virtual_us += int(us)

def ticks_ms():
    return machine._HostState.virtual_us // 1000

def ticks_us():
    return machine._HostState.virtual_us

def ticks_diff(a, b):
    return int(a) - int(b)
"#;

/// Builds the MicroPython differential scenarios, including translated signed division.
pub fn build_mpy_scenarios() -> Result<Vec<MpyDiffScenario>, DiffError> {
    let fe = MicropythonFrontend::new();
    let mut scenarios = Vec::new();

    // Scenario 1: ESP32 digital button -> LED + counter
    {
        let ctx = BoardContext::esp32_devkitc_v4("esp32_diff_gpio");
        let src = "\
from machine import Pin

led = Pin(2, Pin.OUT)
btn = Pin(4, Pin.IN, Pin.PULL_UP)
toggles: int = 0

def setup() -> None:
    led.value(False)

def loop() -> None:
    global toggles
    if btn.value():
        led.value(True)
        toggles = toggles + 1
    else:
        led.value(False)
";
        let parsed = fe.parse(src, &ctx).map_err(|d| DiffError::FrontendFailed {
            scenario: "mpy_esp32_button_led".to_owned(),
            details: format!("{d:?}"),
        })?;
        let steps = [false, true, true, false, true, false]
            .into_iter()
            .map(|pressed| {
                let mut digital_inputs = BTreeMap::new();
                digital_inputs.insert("GPIO4".to_owned(), pressed);
                MpyStep {
                    digital_inputs,
                    analog_inputs_ppb: BTreeMap::new(),
                }
            })
            .collect();
        scenarios.push(MpyDiffScenario {
            name: "mpy_esp32_button_led",
            ctx,
            bundle: parsed.value,
            watch_digital_ports: vec!["GPIO2".to_owned()],
            watch_pwm_ports: Vec::new(),
            watch_globals: vec!["toggles".to_owned()],
            steps,
        });
    }

    // Scenario 2: RP2040 Pico ADC.read_u16() -> PWM.duty_u16()
    {
        let ctx = BoardContext::raspberry_pi_pico("pico_diff_adc");
        let src = "\
from machine import Pin, ADC, PWM

pot = ADC(Pin(26))
pwm = PWM(Pin(15), freq=1000)
last_code: int = 0

def setup() -> None:
    pwm.duty_u16(0)

def loop() -> None:
    global last_code
    last_code = pot.read_u16()
    pwm.duty_u16(last_code)
";
        let parsed = fe.parse(src, &ctx).map_err(|d| DiffError::FrontendFailed {
            scenario: "mpy_pico_adc_pwm_u16".to_owned(),
            details: format!("{d:?}"),
        })?;
        let full = i32::try_from(ASL_ANALOG_FULL_SCALE).unwrap_or(1_000_000_000);
        let levels = [0, full / 4, full / 2, (full / 4) * 3, full];
        let steps = levels
            .into_iter()
            .map(|ppb| {
                let mut analog_inputs_ppb = BTreeMap::new();
                analog_inputs_ppb.insert("GP26".to_owned(), ppb);
                MpyStep {
                    digital_inputs: BTreeMap::new(),
                    analog_inputs_ppb,
                }
            })
            .collect();
        scenarios.push(MpyDiffScenario {
            name: "mpy_pico_adc_pwm_u16",
            ctx,
            bundle: parsed.value,
            watch_digital_ports: Vec::new(),
            watch_pwm_ports: vec!["GP15".to_owned()],
            watch_globals: vec!["last_code".to_owned()],
            steps,
        });
    }

    // Scenario 3: asl-oop@1 Protocol + FB class + private helper method
    {
        let ctx = BoardContext::esp32_devkitc_v4("esp32_diff_oop");
        let src = "\
from typing import Protocol

class IController(Protocol):
    def step(self, delta: int) -> int: ...

class Accumulator(IController):
    def __init__(self) -> None:
        self.value: int = 10
        self.cap: int = 25

    def _limit(self, x: int) -> int:
        if x > self.cap:
            return self.cap
        return x

    def step(self, delta: int) -> int:
        self.value = self._limit(self.value + delta)
        return self.value

ctrl: Accumulator = Accumulator()
out_val: int = 0

def setup() -> None:
    global out_val
    out_val = ctrl.step(5)

def loop() -> None:
    global out_val
    out_val = ctrl.step(6)
";
        let parsed = fe.parse(src, &ctx).map_err(|d| DiffError::FrontendFailed {
            scenario: "mpy_esp32_asl_oop_motor".to_owned(),
            details: format!("{d:?}"),
        })?;
        let steps = (0..4)
            .map(|_| MpyStep {
                digital_inputs: BTreeMap::new(),
                analog_inputs_ppb: BTreeMap::new(),
            })
            .collect();
        scenarios.push(MpyDiffScenario {
            name: "mpy_esp32_asl_oop_motor",
            ctx,
            bundle: parsed.value,
            watch_digital_ports: Vec::new(),
            watch_pwm_ports: Vec::new(),
            watch_globals: vec!["out_val".to_owned()],
            steps,
        });
    }

    // Scenario 4: Full C3 hostile comment corpus embedded in executable MicroPython
    {
        let ctx = BoardContext::esp32_devkitc_v4("esp32_diff_c3");
        let src = "\
from machine import Pin

led = Pin(2, Pin.OUT)
count: int = 0

def loop() -> None:
    global count
    count = count + 1
    if (count % 2) == 1:
        led.value(True)
    else:
        led.value(False)
";
        let mut parsed = fe.parse(src, &ctx).map_err(|d| DiffError::FrontendFailed {
            scenario: "mpy_c3_hostile_comments".to_owned(),
            details: format!("{d:?}"),
        })?;
        for (idx, hc) in hostile_comment_corpus().into_iter().enumerate() {
            parsed.value.comments.push(Comment {
                id: format!("c3_mpy_{idx}"),
                anchor: CommentAnchor::Board {
                    id: ctx.board_id.clone(),
                },
                placement: CommentPlacement::Header,
                token_ordinal: None,
                text: hc.text,
                origin: CommentOrigin {
                    language: LanguageId::Micropython.as_str().to_owned(),
                    style: CommentStyle::Line,
                },
                span: Span::default(),
            });
        }
        let steps = (0..4)
            .map(|_| MpyStep {
                digital_inputs: BTreeMap::new(),
                analog_inputs_ppb: BTreeMap::new(),
            })
            .collect();
        scenarios.push(MpyDiffScenario {
            name: "mpy_c3_hostile_comments",
            ctx,
            bundle: parsed.value,
            watch_digital_ports: vec!["GPIO2".to_owned()],
            watch_pwm_ports: Vec::new(),
            watch_globals: vec!["count".to_owned()],
            steps,
        });
    }

    {
        let name = "cpp_to_mpy_signed_division";
        let ctx = BoardContext::esp32_devkitc_v4(name);
        let bundle = CppFrontend::new()
            .parse(SIGNED_DIVISION_CPP, &ctx)
            .map_err(|diags| DiffError::FrontendFailed {
                scenario: name.to_owned(),
                details: format!("C++ parse: {diags:#?}"),
            })?
            .value;
        scenarios.push(MpyDiffScenario {
            name,
            ctx,
            bundle,
            watch_digital_ports: vec![],
            watch_pwm_ports: vec![],
            watch_globals: ["quotient", "remainder_value", "invalid"]
                .map(str::to_owned)
                .to_vec(),
            steps: (0..SIGNED_DIVISION_CASES)
                .map(|_| MpyStep {
                    digital_inputs: BTreeMap::new(),
                    analog_inputs_ppb: BTreeMap::new(),
                })
                .collect(),
        });
    }

    Ok(scenarios)
}

/// Runs a Wave 2 MicroPython scenario on `dendri-vm` AND on host `micropython`/`python3`,
/// asserting bit-identical traces across every step.
pub fn run_mpy_host_scenario(
    scenario: &MpyDiffScenario,
    toolchains: &Toolchains,
) -> Result<Vec<String>, DiffError> {
    let py_bin = toolchains.require_micropython_runtime()?;

    // 1. Emit canonical MicroPython via `MicropythonFrontend`
    let fe = MicropythonFrontend::new();
    let emitted =
        fe.emit(&scenario.bundle, &scenario.ctx)
            .map_err(|d| DiffError::FrontendFailed {
                scenario: scenario.name.to_owned(),
                details: format!("{d:?}"),
            })?;

    // 2. Execute reference trace on `dendri-vm`
    let vm_trace = run_mpy_scenario_on_vm(scenario)?;

    // 3. Stage `machine.py`, `time.py`, `user_prog.py`, and deterministic `driver.py`
    let tmp = tempfile::tempdir().map_err(|source| DiffError::Io {
        context: format!("tempdir for {}", scenario.name),
        source,
    })?;
    fs::write(tmp.path().join("machine.py"), MACHINE_SHIM_PY).map_err(|source| DiffError::Io {
        context: "write machine.py".to_owned(),
        source,
    })?;
    fs::write(tmp.path().join("time.py"), TIME_SHIM_PY).map_err(|source| DiffError::Io {
        context: "write time.py".to_owned(),
        source,
    })?;
    fs::write(tmp.path().join("user_prog.py"), &emitted.value).map_err(|source| DiffError::Io {
        context: "write user_prog.py".to_owned(),
        source,
    })?;

    let driver = build_python_driver(scenario);
    let driver_path = tmp.path().join("driver.py");
    fs::write(&driver_path, driver).map_err(|source| DiffError::Io {
        context: "write driver.py".to_owned(),
        source,
    })?;

    // Isolated mode is a CPython option; the MicroPython Unix port rejects it.
    let mut command = Command::new(py_bin);
    if toolchains.micropython.is_none() {
        command.arg("-I");
    }
    let output = command
        .arg(&driver_path)
        .current_dir(tmp.path())
        .output()
        .map_err(|source| DiffError::Io {
            context: format!("spawn {}", py_bin.display()),
            source,
        })?;

    if !output.status.success() {
        return Err(DiffError::ExecutionFailed {
            tool: "python3/micropython",
            scenario: scenario.name.to_owned(),
            stderr: format!(
                "{}{}\n--- emitted MicroPython ---\n{}",
                String::from_utf8_lossy(&output.stderr),
                String::from_utf8_lossy(&output.stdout),
                emitted.value
            ),
        });
    }

    let host_trace: Vec<String> = String::from_utf8_lossy(&output.stdout)
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(str::to_owned)
        .collect();

    if host_trace != vm_trace {
        return Err(DiffError::TraceMismatch {
            scenario: scenario.name.to_owned(),
            oracle: "micropython/python3",
            expected: vm_trace.join(" | "),
            actual: host_trace.join(" | "),
        });
    }

    Ok(vm_trace)
}

fn run_mpy_scenario_on_vm(scenario: &MpyDiffScenario) -> Result<Vec<String>, DiffError> {
    let board = Board {
        id: scenario.ctx.board_id.clone(),
        profile: scenario.ctx.profile_id.clone(),
        authoring_language: AuthoringLanguage::Micropython,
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
            let u16_code = ((i64::from(duty_ppb) * 65_535) / scale_i64).clamp(0, 65_535);
            parts.push(format!("PWM[{port}]={u16_code}"));
        }
        for g in &scenario.watch_globals {
            let val = match vm.get_global(g) {
                Some(Value::Bool(value)) => i128::from(*value),
                Some(value) => value.as_i128().unwrap_or(0),
                None => 0,
            };
            parts.push(format!("G[{g}]={val}"));
        }
        trace.push(parts.join(" "));
    }
    Ok(trace)
}

fn port_to_py_pin_num(port: &str) -> String {
    for prefix in ["GPIO", "GP", "D"] {
        if let Some(rest) = port.strip_prefix(prefix)
            && !rest.is_empty()
            && rest.bytes().all(|b| b.is_ascii_digit())
        {
            return rest.to_owned();
        }
    }
    format!("\"{port}\"")
}

fn build_python_driver(scenario: &MpyDiffScenario) -> String {
    let scale_i64 = i64::try_from(ASL_ANALOG_FULL_SCALE).unwrap_or(1_000_000_000);
    let mut s = String::from(
        "import sys, os\nsys.path.insert(0, os.getcwd())\nimport machine\nimport user_prog\n\n\
         if hasattr(user_prog, 'setup'):\n    user_prog.setup()\n\n",
    );
    for (idx, step) in scenario.steps.iter().enumerate() {
        for (port, &high) in &step.digital_inputs {
            let pin_num = port_to_py_pin_num(port);
            let py_b = if high { "True" } else { "False" };
            let _ = writeln!(s, "machine._HostState.digital_in[{pin_num}] = {py_b}");
        }
        for (port, &ppb) in &step.analog_inputs_ppb {
            let pin_num = port_to_py_pin_num(port);
            // Exact Span(65535) codec conversion matching `dendri-vm`'s `mpy_adc_u16`
            let code = ((i64::from(ppb) * 65_535) / scale_i64).clamp(0, 65_535);
            let _ = writeln!(s, "machine._HostState.analog_u16[{pin_num}] = {code}");
        }
        s.push_str("if hasattr(user_prog, 'loop'):\n    user_prog.loop()\n");
        let mut parts = vec![format!("'step={idx}'")];
        for port in &scenario.watch_digital_ports {
            let pin_num = port_to_py_pin_num(port);
            parts.push(format!(
                "f'D[{port}]={{1 if machine._HostState.digital_out.get({pin_num}, False) else 0}}'"
            ));
        }
        for port in &scenario.watch_pwm_ports {
            let pin_num = port_to_py_pin_num(port);
            parts.push(format!(
                "f'PWM[{port}]={{machine._HostState.pwm_u16.get({pin_num}, 0)}}'"
            ));
        }
        for g in &scenario.watch_globals {
            parts.push(format!("f'G[{g}]={{int(getattr(user_prog, {g:?}, 0))}}'"));
        }
        let _ = writeln!(s, "print(' '.join([{}]))", parts.join(", "));
    }
    s
}
