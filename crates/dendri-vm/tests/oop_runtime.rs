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
