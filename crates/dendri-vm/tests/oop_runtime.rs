//! Runtime execution tests for `DEF-004` (`asl-oop@1`) in `dendri-vm`:
//! - Stateful Function Block methods with bare field access and `THIS.field` mutation
//! - Nested `THIS.Helper(...)` private method dispatch
//! - Polymorphic interface dispatch across two distinct concrete FBs via `IN_OUT` parameter
//! - Cooperative `WAIT_TIME` suspension & resumption inside a method preserving `THIS` writeback.

use dendri_project::load_project_str;
use dendri_vm::{BoardVm, MemoryBoardIo, StepOutcome, Value, VmConfig};

fn load_board(toml_src: &str, cfg: VmConfig) -> Result<BoardVm, String> {
    let proj = load_project_str(toml_src, None).map_err(|e| format!("{e:?}"))?;
    let board = proj
        .boards
        .first()
        .ok_or_else(|| "missing board".to_owned())?;
    BoardVm::new(board, cfg).map_err(|e| format!("{e:?}"))
}

#[test]
fn polymorphic_interface_dispatch_and_this_writeback() -> Result<(), String> {
    let toml = r#"
[project]
schema_version = "2.0"
asl_version = "0.1.0"
requires = ["asl-core@1", "asl-oop@1"]
name = "OopPolymorphic"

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
id = "n_i_act"
name = "IActuator"
extends = []
[[boards.program.types.methods]]
name = "SetSpeed"
return_type = { kind = "void" }
[[boards.program.types.methods.params]]
name = "v"
direction = "in"
ty = { kind = "scalar", ty = { name = "dint" } }
[[boards.program.types.methods]]
name = "GetSpeed"
return_type = { kind = "scalar", ty = { name = "dint" } }

[[boards.program.types]]
kind = "implements"
id = "n_impl_a"
fb_name = "MotorA"
interfaces = ["IActuator"]

[[boards.program.types]]
kind = "implements"
id = "n_impl_b"
fb_name = "MotorB"
interfaces = ["IActuator"]

[[boards.program.data]]
id = "n_d_ma"
name = "ma"
scope = "var"
ty = { kind = "fb", fb_kind = { name = "user", fb_name = "MotorA" } }

[[boards.program.data]]
id = "n_d_mb"
name = "mb"
scope = "var"
ty = { kind = "fb", fb_kind = { name = "user", fb_name = "MotorB" } }

[[boards.program.data]]
id = "n_d_ra"
name = "ra"
scope = "var"
ty = { kind = "scalar", ty = { name = "dint" } }

[[boards.program.data]]
id = "n_d_rb"
name = "rb"
scope = "var"
ty = { kind = "scalar", ty = { name = "dint" } }

[[boards.program.data]]
id = "n_d_sum"
name = "total_after"
scope = "var"
ty = { kind = "scalar", ty = { name = "dint" } }

[[boards.program.pous]]
id = "n_fb_a"
name = "MotorA"
kind = { pou_kind = "fb" }
body_kind = "statements"
[[boards.program.pous.locals]]
id = "n_la_spd"
name = "speed"
scope = "var"
ty = { kind = "scalar", ty = { name = "dint" } }

[[boards.program.pous]]
id = "n_ma_scale"
name = "Scale"
kind = { pou_kind = "method", owner_fb = "MotorA", access = "private", return_type = { kind = "scalar", ty = { name = "dint" } } }
body_kind = "statements"
[[boards.program.pous.params]]
name = "x"
direction = "in"
ty = { kind = "scalar", ty = { name = "dint" } }
[[boards.program.pous.body]]
kind = "return"
id = "n_sa_scale"
value = "x + 5"

[[boards.program.pous]]
id = "n_ma_set"
name = "SetSpeed"
kind = { pou_kind = "method", owner_fb = "MotorA", access = "public", return_type = { kind = "void" } }
body_kind = "statements"
[[boards.program.pous.params]]
name = "v"
direction = "in"
ty = { kind = "scalar", ty = { name = "dint" } }
[[boards.program.pous.body]]
kind = "assign"
id = "n_sa_set"
target = "THIS.speed"
value = "THIS.Scale(v)"

[[boards.program.pous]]
id = "n_ma_get"
name = "GetSpeed"
kind = { pou_kind = "method", owner_fb = "MotorA", access = "public", return_type = { kind = "scalar", ty = { name = "dint" } } }
body_kind = "statements"
[[boards.program.pous.body]]
kind = "return"
id = "n_sa_get"
value = "speed"

[[boards.program.pous]]
id = "n_fb_b"
name = "MotorB"
kind = { pou_kind = "fb" }
body_kind = "statements"
[[boards.program.pous.locals]]
id = "n_lb_spd"
name = "speed"
scope = "var"
ty = { kind = "scalar", ty = { name = "dint" } }

[[boards.program.pous]]
id = "n_mb_set"
name = "SetSpeed"
kind = { pou_kind = "method", owner_fb = "MotorB", access = "public", return_type = { kind = "void" } }
body_kind = "statements"
[[boards.program.pous.params]]
name = "v"
direction = "in"
ty = { kind = "scalar", ty = { name = "dint" } }
[[boards.program.pous.body]]
kind = "assign"
id = "n_sb_set"
target = "speed"
value = "v * 3"

[[boards.program.pous]]
id = "n_mb_get"
name = "GetSpeed"
kind = { pou_kind = "method", owner_fb = "MotorB", access = "public", return_type = { kind = "scalar", ty = { name = "dint" } } }
body_kind = "statements"
[[boards.program.pous.body]]
kind = "return"
id = "n_sb_get"
value = "THIS.speed"

[[boards.program.pous]]
id = "n_fc_run"
name = "Run"
kind = { pou_kind = "fc", return_type = { kind = "scalar", ty = { name = "dint" } } }
body_kind = "statements"
[[boards.program.pous.params]]
name = "dev"
direction = "in_out"
ty = { kind = "named", name = "IActuator" }
[[boards.program.pous.params]]
name = "cmd"
direction = "in"
ty = { kind = "scalar", ty = { name = "dint" } }
[[boards.program.pous.body]]
kind = "method_call"
id = "n_s_run1"
receiver = "dev"
method = "SetSpeed"
args = [{ value = "cmd" }]
[[boards.program.pous.body]]
kind = "return"
id = "n_s_run2"
value = "dev.GetSpeed()"

[[boards.program.pous]]
id = "n_ob_main"
name = "OB_MAIN"
kind = { pou_kind = "ob", ob = { type = "main" } }
body_kind = "statements"
[[boards.program.pous.body]]
kind = "assign"
id = "n_s_m1"
target = "ra"
value = "Run(ma, 10)"
[[boards.program.pous.body]]
kind = "assign"
id = "n_s_m2"
target = "rb"
value = "Run(mb, 10)"
[[boards.program.pous.body]]
kind = "assign"
id = "n_s_m3"
target = "total_after"
value = "ma.GetSpeed() + mb.GetSpeed()"
"#;

    let mut vm = load_board(toml, VmConfig::default())?;
    let mut io = MemoryBoardIo::default();
    vm.run_plc_scan(10_000, &mut io)
        .map_err(|e| format!("{e:?}"))?;

    // MotorA adds 5 via private `THIS.Scale(10)` -> 15; MotorB multiplies by 3 -> 30
    assert_eq!(vm.get_global("ra"), Some(&Value::Dint(15)));
    assert_eq!(vm.get_global("rb"), Some(&Value::Dint(30)));
    assert_eq!(vm.get_global("total_after"), Some(&Value::Dint(45)));
    Ok(())
}

#[test]
fn cooperative_wait_inside_method_preserves_this_writeback_on_resume() -> Result<(), String> {
    let toml = r#"
[project]
schema_version = "2.0"
asl_version = "0.1.0"
requires = ["asl-core@1", "asl-oop@1"]
name = "CoopMethodWait"

[[boards]]
id = "mcu_a"
profile = "arduino-uno-r3"
authoring_language = "st"
execution = "cooperative"

[boards.program]
imports = ["std.mcu.time"]

[[boards.program.data]]
id = "n_d_cnt"
name = "counter"
scope = "var"
ty = { kind = "fb", fb_kind = { name = "user", fb_name = "PulseCounter" } }

[[boards.program.data]]
id = "n_d_res"
name = "result"
scope = "var"
ty = { kind = "scalar", ty = { name = "dint" } }

[[boards.program.pous]]
id = "n_fb_pc"
name = "PulseCounter"
kind = { pou_kind = "fb" }
body_kind = "statements"
[[boards.program.pous.locals]]
id = "n_l_n"
name = "n"
scope = "var"
ty = { kind = "scalar", ty = { name = "dint" } }

[[boards.program.pous]]
id = "n_m_pulse"
name = "Pulse"
kind = { pou_kind = "method", owner_fb = "PulseCounter", access = "public", return_type = { kind = "void" } }
body_kind = "statements"
[[boards.program.pous.body]]
kind = "assign"
id = "n_s1"
target = "n"
value = "n + 1"
[[boards.program.pous.body]]
kind = "call"
id = "n_s2"
callee = "WAIT_TIME"
args = [{ value = "5" }]
[[boards.program.pous.body]]
kind = "assign"
id = "n_s3"
target = "THIS.n"
value = "THIS.n + 10"

[[boards.program.pous]]
id = "n_m_read"
name = "Read"
kind = { pou_kind = "method", owner_fb = "PulseCounter", access = "public", return_type = { kind = "scalar", ty = { name = "dint" } } }
body_kind = "statements"
[[boards.program.pous.body]]
kind = "return"
id = "n_s4"
value = "n"

[[boards.program.pous]]
id = "n_ob_main"
name = "OB_MAIN"
kind = { pou_kind = "ob", ob = { type = "main" } }
body_kind = "statements"
[[boards.program.pous.body]]
kind = "method_call"
id = "n_sm1"
receiver = "counter"
method = "Pulse"
args = []
[[boards.program.pous.body]]
kind = "assign"
id = "n_sm2"
target = "result"
value = "counter.Read()"
"#;

    let mut vm = load_board(toml, VmConfig::default())?;
    let mut io = MemoryBoardIo::default();

    // Step 1: runs `n := n + 1`, then yields at `WAIT_TIME(5)` inside `Pulse()`
    let out1 = vm
        .step_cooperative(0, &mut io)
        .map_err(|e| format!("{e:?}"))?;
    let StepOutcome::YieldWait { wake_cycles, .. } = out1 else {
        return Err(format!("expected YieldWait, got {out1:?}"));
    };

    // Step 2: resume at exact wake cycles -> runs `THIS.n := THIS.n + 10`, writes `THIS` back to `counter`, reads `11`!
    vm.resume_at_cycles(wake_cycles);
    let out2 = vm
        .step_cooperative(5_000, &mut io)
        .map_err(|e| format!("{e:?}"))?;
    assert_eq!(out2, StepOutcome::Completed);
    assert_eq!(vm.get_global("result"), Some(&Value::Dint(11)));
    Ok(())
}

#[test]
fn fb_extends_super_virtual_dispatch_and_default_params() -> Result<(), String> {
    let toml = r#"
[project]
schema_version = "2.0"
asl_version = "0.1.0"
requires = ["asl-core@1", "asl-oop@1"]
name = "ExtendsSuperRuntime"

[[boards]]
id = "plc_ext"
profile = "plc-1200-open-1214"
authoring_language = "st"
execution = "plc_scan"
scan_period_us = 10000

[boards.program]
imports = ["std.iec.timers"]

[[boards.program.types]]
kind = "extends"
id = "n_ext_servo"
fb_name = "ServoValve"
base_fb = "Valve"

[[boards.program.data]]
id = "n_d_v"
name = "valve"
scope = "var"
ty = { kind = "fb", fb_kind = { name = "user", fb_name = "ServoValve" } }

[[boards.program.data]]
id = "n_d_open"
name = "open_after"
scope = "var"
ty = { kind = "scalar", ty = { name = "bool" } }

[[boards.program.data]]
id = "n_d_ang"
name = "angle_after"
scope = "var"
ty = { kind = "scalar", ty = { name = "dint" } }

[[boards.program.data]]
id = "n_d_sum"
name = "const_plus_angle"
scope = "var"
ty = { kind = "scalar", ty = { name = "dint" } }

[[boards.program.pous]]
id = "n_fb_valve"
name = "Valve"
kind = { pou_kind = "fb" }
body_kind = "statements"
[[boards.program.pous.locals]]
id = "n_l_open"
name = "is_open"
scope = "var"
ty = { kind = "scalar", ty = { name = "bool" } }
initial = "false"
[[boards.program.pous.locals]]
id = "n_l_const"
name = "BASE_OFFSET"
scope = "const"
ty = { kind = "scalar", ty = { name = "dint" } }
initial = "7"

[[boards.program.pous]]
id = "n_m_v_set"
name = "set_open"
kind = { pou_kind = "method", owner_fb = "Valve", access = "public", return_type = { kind = "void" } }
body_kind = "statements"
[[boards.program.pous.params]]
name = "opened"
direction = "in"
ty = { kind = "scalar", ty = { name = "bool" } }
[[boards.program.pous.body]]
kind = "assign"
id = "n_sv_set"
target = "THIS.is_open"
value = "opened"

[[boards.program.pous]]
id = "n_m_v_tog"
name = "toggle"
kind = { pou_kind = "method", owner_fb = "Valve", access = "public", return_type = { kind = "void" } }
body_kind = "statements"
[[boards.program.pous.body]]
kind = "method_call"
id = "n_sv_tog"
receiver = "THIS"
method = "set_open"
args = [{ value = "NOT THIS.is_open" }]

[[boards.program.pous]]
id = "n_fb_servo"
name = "ServoValve"
kind = { pou_kind = "fb" }
body_kind = "statements"
[[boards.program.pous.locals]]
id = "n_l_angle"
name = "angle"
scope = "var"
ty = { kind = "scalar", ty = { name = "dint" } }
initial = "15"

[[boards.program.pous]]
id = "n_m_s_set"
name = "set_open"
kind = { pou_kind = "method", owner_fb = "ServoValve", access = "public", return_type = { kind = "void" } }
body_kind = "statements"
[[boards.program.pous.params]]
name = "opened"
direction = "in"
ty = { kind = "scalar", ty = { name = "bool" } }
[[boards.program.pous.params]]
name = "step"
direction = "in"
ty = { kind = "scalar", ty = { name = "dint" } }
default_value = "90"
[[boards.program.pous.body]]
kind = "method_call"
id = "n_ss_super"
receiver = "SUPER"
method = "set_open"
args = [{ value = "opened" }]
[[boards.program.pous.body]]
kind = "if"
id = "n_ss_if"
condition = "opened"
[[boards.program.pous.body.then_body]]
kind = "assign"
id = "n_ss_t"
target = "THIS.angle"
value = "step"
[[boards.program.pous.body.else_body]]
kind = "assign"
id = "n_ss_e"
target = "THIS.angle"
value = "0"

[[boards.program.pous]]
id = "n_ob_main"
name = "OB_MAIN"
kind = { pou_kind = "ob", ob = { type = "main" } }
body_kind = "statements"
[[boards.program.pous.body]]
kind = "method_call"
id = "n_sm1"
receiver = "valve"
method = "toggle"
args = []
[[boards.program.pous.body]]
kind = "assign"
id = "n_sm2"
target = "open_after"
value = "valve.is_open"
[[boards.program.pous.body]]
kind = "assign"
id = "n_sm3"
target = "angle_after"
value = "valve.angle"
[[boards.program.pous.body]]
kind = "assign"
id = "n_sm4"
target = "const_plus_angle"
value = "valve.BASE_OFFSET + valve.angle"
"#;

    let mut vm = load_board(toml, VmConfig::default())?;
    let mut io = MemoryBoardIo::default();
    vm.run_plc_scan(10_000, &mut io)
        .map_err(|e| format!("{e:?}"))?;

    // Inherited `toggle()` dynamically dispatches to `ServoValve.set_open(TRUE)` with default `step = 90`,
    // which calls `SUPER.set_open(TRUE)` -> sets `is_open = true` and `angle = 90`, plus inherited `BASE_OFFSET = 7`.
    assert_eq!(vm.get_global("open_after"), Some(&Value::Bool(true)));
    assert_eq!(vm.get_global("angle_after"), Some(&Value::Dint(90)));
    assert_eq!(vm.get_global("const_plus_angle"), Some(&Value::Dint(97)));
    Ok(())
}

#[test]
fn portable_hal_primitives_and_dynamic_method_irq_execution()
-> Result<(), Box<dyn std::error::Error>> {
    let toml = r#"
[project]
schema_version = "2.0"
asl_version = "0.1.0"
requires = ["asl-core@1", "asl-oop@1"]
name = "PortableHalVmTest"

[[boards]]
id = "pico_hal"
profile = "raspberry-pi-pico"
authoring_language = "micropython"
execution = "cooperative"

[boards.program]
imports = ["std.mpy.*"]

[[boards.program.data]]
id = "n_g_dev"
name = "dev"
scope = "var"
ty = { kind = "fb", fb_kind = { name = "user", fb_name = "HalRig" } }

[[boards.program.data]]
id = "n_g_adc"
name = "adc_val"
scope = "var"
ty = { kind = "scalar", ty = { name = "dint" } }
initial = "0"

[[boards.program.data]]
id = "n_g_pulse"
name = "pulse_us"
scope = "var"
ty = { kind = "scalar", ty = { name = "dint" } }
initial = "0"

[[boards.program.data]]
id = "n_g_irq_hits"
name = "irq_hits"
scope = "var"
ty = { kind = "scalar", ty = { name = "dint" } }
initial = "0"

[[boards.program.pous]]
id = "n_fb_rig"
name = "HalRig"
kind = { pou_kind = "fb" }
body_kind = "statements"

[[boards.program.pous.locals]]
id = "n_l_led"
name = "led_pin"
scope = "var"
ty = { kind = "scalar", ty = { name = "dint" } }
initial = "12"

[[boards.program.pous.locals]]
id = "n_l_pwm"
name = "pwm_pin"
scope = "var"
ty = { kind = "scalar", ty = { name = "dint" } }
initial = "15"

[[boards.program.pous.locals]]
id = "n_l_btn"
name = "btn_pin"
scope = "var"
ty = { kind = "scalar", ty = { name = "dint" } }
initial = "19"

[[boards.program.pous.locals]]
id = "n_l_bus"
name = "i2c_bus"
scope = "var"
ty = { kind = "scalar", ty = { name = "dint" } }
initial = "0"

[[boards.program.pous.locals]]
id = "n_l_hits"
name = "hits"
scope = "var"
ty = { kind = "scalar", ty = { name = "dint" } }
initial = "0"

[[boards.program.pous]]
id = "n_m_setup"
name = "setup_hw"
kind = { pou_kind = "method", owner_fb = "HalRig", access = "public", return_type = { kind = "void" } }
body_kind = "statements"
[[boards.program.pous.body]]
kind = "call"
id = "n_c1"
callee = "PIN_CONFIG"
args = [{ value = "THIS.led_pin" }, { value = "1" }, { value = "0" }]
[[boards.program.pous.body]]
kind = "call"
id = "n_c2"
callee = "DIGITAL_WRITE"
args = [{ value = "THIS.led_pin" }, { value = "true" }]
[[boards.program.pous.body]]
kind = "call"
id = "n_c3"
callee = "PWM_SET_FREQ"
args = [{ value = "THIS.pwm_pin" }, { value = "50" }]
[[boards.program.pous.body]]
kind = "call"
id = "n_c4"
callee = "PWM_WRITE_U16"
args = [{ value = "THIS.pwm_pin" }, { value = "32768" }]
[[boards.program.pous.body]]
kind = "assign"
id = "n_c5"
target = "THIS.i2c_bus"
value = "I2C_INIT(0, 0, 1, 400000)"
[[boards.program.pous.body]]
kind = "call"
id = "n_c6"
callee = "I2C_WRITE_BYTE"
args = [{ value = "THIS.i2c_bus" }, { value = "39" }, { value = "12" }]
[[boards.program.pous.body]]
kind = "call"
id = "n_c7"
callee = "IRQ_ATTACH"
args = [{ value = "THIS.btn_pin" }, { value = "1" }, { value = "\"on_press\"" }]

[[boards.program.pous]]
id = "n_m_isr"
name = "on_press"
kind = { pou_kind = "method", owner_fb = "HalRig", access = "private", return_type = { kind = "void" } }
body_kind = "statements"
[[boards.program.pous.params]]
name = "pin"
direction = "in"
ty = { kind = "scalar", ty = { name = "dint" } }
[[boards.program.pous.body]]
kind = "assign"
id = "n_isr1"
target = "THIS.hits"
value = "THIS.hits + 1"

[[boards.program.pous]]
id = "n_m_read_hits"
name = "get_hits"
kind = { pou_kind = "method", owner_fb = "HalRig", access = "public", return_type = { kind = "scalar", ty = { name = "dint" } } }
body_kind = "statements"
[[boards.program.pous.body]]
kind = "return"
id = "n_r1"
value = "THIS.hits"

[[boards.program.pous]]
id = "n_ob_startup"
name = "OB_STARTUP"
kind = { pou_kind = "ob", ob = { type = "startup" } }
body_kind = "statements"
[[boards.program.pous.body]]
kind = "method_call"
id = "n_st1"
receiver = "dev"
method = "setup_hw"
args = []

[[boards.program.pous]]
id = "n_ob_main"
name = "OB_MAIN"
kind = { pou_kind = "ob", ob = { type = "main" } }
body_kind = "statements"
[[boards.program.pous.body]]
kind = "assign"
id = "n_m1"
target = "adc_val"
value = "ADC_READ_U16(26)"
[[boards.program.pous.body]]
kind = "assign"
id = "n_m2"
target = "pulse_us"
value = "PULSE_IN_US(14, true, 30000)"
[[boards.program.pous.body]]
kind = "assign"
id = "n_m3"
target = "irq_hits"
value = "dev.get_hits()"
"#;

    let mut vm = load_board(toml, VmConfig::default())?;
    let mut io = MemoryBoardIo::default();
    io.set_analog_in("GP26", 500_000_000, dendri_ast::AnalogStatus::Ok);
    io.set_pulse_in_us("GP14", 1_450);

    vm.boot(&mut io).map_err(|e| format!("{e:?}"))?;
    assert_eq!(io.pin_configs.get("GP12"), Some(&(1, 0)));
    assert_eq!(io.digital_outputs.get("GP12"), Some(&true));
    assert_eq!(io.pwm_freqs.get("GP15"), Some(&50));
    let pwm_duty = io.pwm_outputs.get("GP15").copied().unwrap_or(0);
    assert!(
        (499_900_000..=500_100_000).contains(&pwm_duty),
        "expected ~50% duty from 32768/65535, got {pwm_duty}"
    );
    assert_eq!(
        io.i2c_configs.get(&0),
        Some(&("GP0".to_owned(), "GP1".to_owned(), 400_000))
    );
    assert_eq!(io.i2c_tx_log, vec![(0, 39, 12)]);
    assert_eq!(vm.dynamic_method_irqs().len(), 1);

    let fired = vm
        .trigger_dynamic_irq("GP19", dendri_ast::InterruptEdge::Rising, &mut io)
        .map_err(|e| format!("{e:?}"))?;
    assert_eq!(fired, 1, "expected dynamic IRQ on GP19 Rising to fire");
    let fired_again = vm
        .trigger_dynamic_irq("GP19", dendri_ast::InterruptEdge::Falling, &mut io)
        .map_err(|e| format!("{e:?}"))?;
    assert_eq!(fired_again, 0, "Falling edge should not trigger Rising IRQ");

    vm.step_cooperative_until(None, false, 10_000, &mut io)
        .map_err(|e| format!("{e:?}"))?;
    assert_eq!(vm.get_global("adc_val"), Some(&Value::Dint(32_768)));
    assert_eq!(vm.get_global("pulse_us"), Some(&Value::Dint(1_450)));
    assert_eq!(vm.get_global("irq_hits"), Some(&Value::Dint(1)));
    Ok(())
}
