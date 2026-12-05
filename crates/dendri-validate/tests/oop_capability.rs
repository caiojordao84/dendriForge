//! Comprehensive static validation tests for `DEF-004` (`asl-oop@1`):
//! - Capability negotiation gate (`ERR_UNSUPPORTED_CAPABILITY` when `asl-oop@1` omitted)
//! - `INTERFACE` + `EXTENDS` (including cycle detection)
//! - `IMPLEMENTS` conformance (missing method, non-public method, arity/type/return mismatch)
//! - Method visibility (`PUBLIC` vs `PRIVATE`), `THIS` field binding, and interface subtyping.

use dendri_project::load_project_str;
use dendri_span::ErrorCode;
use dendri_validate::{MemoryProfileCatalog, ValidateOptions, validate_project};

const VALID_OOP_PROJECT: &str = r#"
[project]
schema_version = "2.0"
asl_version = "0.1.0"
requires = ["asl-core@1", "asl-oop@1"]
name = "OopValid"

[[boards]]
id = "plc_main"
profile = "plc-1200-open-1214"
authoring_language = "st"
execution = "plc_scan"
scan_period_us = 10000

[boards.program]
imports = ["std.iec.timers"]

[[boards.program.types]]
kind = "interface"
id = "n_i_base"
name = "IIdentifiable"
extends = []
[[boards.program.types.methods]]
name = "GetId"
return_type = { kind = "scalar", ty = { name = "dint" } }

[[boards.program.types]]
kind = "interface"
id = "n_i_act"
name = "IActuator"
extends = ["IIdentifiable"]
[[boards.program.types.methods]]
name = "SetSpeed"
return_type = { kind = "void" }
[[boards.program.types.methods.params]]
name = "target"
direction = "in"
ty = { kind = "scalar", ty = { name = "dint" } }
[[boards.program.types.methods]]
name = "GetSpeed"
return_type = { kind = "scalar", ty = { name = "dint" } }

[[boards.program.types]]
kind = "implements"
id = "n_impl_dc"
fb_name = "DcMotor"
interfaces = ["IActuator"]

[[boards.program.data]]
id = "n_d_motor"
name = "motor"
scope = "var"
ty = { kind = "fb", fb_kind = { name = "user", fb_name = "DcMotor" } }

[[boards.program.data]]
id = "n_d_out"
name = "out_val"
scope = "var"
ty = { kind = "scalar", ty = { name = "dint" } }

[[boards.program.pous]]
id = "n_fb_dc"
name = "DcMotor"
kind = { pou_kind = "fb" }
body_kind = "statements"
[[boards.program.pous.locals]]
id = "n_l_speed"
name = "speed"
scope = "var"
ty = { kind = "scalar", ty = { name = "dint" } }

[[boards.program.pous]]
id = "n_m_id"
name = "GetId"
kind = { pou_kind = "method", owner_fb = "DcMotor", access = "public", return_type = { kind = "scalar", ty = { name = "dint" } } }
body_kind = "statements"
[[boards.program.pous.body]]
kind = "return"
id = "n_s_id"
value = "7"

[[boards.program.pous]]
id = "n_m_clamp"
name = "Clamp"
kind = { pou_kind = "method", owner_fb = "DcMotor", access = "private", return_type = { kind = "scalar", ty = { name = "dint" } } }
body_kind = "statements"
[[boards.program.pous.params]]
name = "v"
direction = "in"
ty = { kind = "scalar", ty = { name = "dint" } }
[[boards.program.pous.body]]
kind = "return"
id = "n_s_clamp"
value = "v"

[[boards.program.pous]]
id = "n_m_set"
name = "SetSpeed"
kind = { pou_kind = "method", owner_fb = "DcMotor", access = "public", return_type = { kind = "void" } }
body_kind = "statements"
[[boards.program.pous.params]]
name = "target"
direction = "in"
ty = { kind = "scalar", ty = { name = "dint" } }
[[boards.program.pous.body]]
kind = "assign"
id = "n_s_set"
target = "THIS.speed"
value = "THIS.Clamp(target)"

[[boards.program.pous]]
id = "n_m_get"
name = "GetSpeed"
kind = { pou_kind = "method", owner_fb = "DcMotor", access = "public", return_type = { kind = "scalar", ty = { name = "dint" } } }
body_kind = "statements"
[[boards.program.pous.body]]
kind = "return"
id = "n_s_get"
value = "speed"

[[boards.program.pous]]
id = "n_fc_drive"
name = "Drive"
kind = { pou_kind = "fc", return_type = { kind = "scalar", ty = { name = "dint" } } }
body_kind = "statements"
[[boards.program.pous.params]]
name = "dev"
direction = "in_out"
ty = { kind = "named", name = "IActuator" }
[[boards.program.pous.body]]
kind = "method_call"
id = "n_s_call1"
receiver = "dev"
method = "SetSpeed"
args = [{ value = "80" }]
[[boards.program.pous.body]]
kind = "return"
id = "n_s_ret1"
value = "dev.GetSpeed() + dev.GetId()"

[[boards.program.pous]]
id = "n_ob_main"
name = "OB_MAIN"
kind = { pou_kind = "ob", ob = { type = "main" } }
body_kind = "statements"
[[boards.program.pous.body]]
kind = "assign"
id = "n_s_main"
target = "out_val"
value = "Drive(motor)"
"#;

fn validate_toml(src: &str) -> Result<Vec<ErrorCode>, String> {
    let proj = load_project_str(src, None).map_err(|e| format!("{e:?}"))?;
    let cat = MemoryProfileCatalog::builtin_reference();
    let bag = validate_project(&proj, &cat, &ValidateOptions::default());
    Ok(bag.all().iter().map(|d| d.code).collect())
}

#[test]
fn valid_asl_oop_v1_project_passes_cleanly() -> Result<(), String> {
    let codes = validate_toml(VALID_OOP_PROJECT)?;
    assert!(
        codes.is_empty(),
        "expected zero diagnostics for valid asl-oop@1 project, got: {codes:?}"
    );
    Ok(())
}

#[test]
fn omitting_asl_oop_capability_emits_err_unsupported_capability() -> Result<(), String> {
    let without_cap = VALID_OOP_PROJECT.replace(
        r#"requires = ["asl-core@1", "asl-oop@1"]"#,
        r#"requires = ["asl-core@1"]"#,
    );
    let codes = validate_toml(&without_cap)?;
    assert!(
        codes.contains(&ErrorCode::ErrUnsupportedCapability),
        "expected ERR_UNSUPPORTED_CAPABILITY when asl-oop@1 is omitted, got: {codes:?}"
    );
    Ok(())
}

#[test]
fn missing_interface_method_emits_err_unresolved_function() -> Result<(), String> {
    // Remove `GetId` from DcMotor (inherited transitively from `IIdentifiable`)
    let broken = VALID_OOP_PROJECT.replace(r#"name = "GetId""#, r#"name = "WrongId""#);
    // Restore the interface signature name so only the FB method is missing
    let broken = broken.replacen(r#"name = "WrongId""#, r#"name = "GetId""#, 1);
    let codes = validate_toml(&broken)?;
    assert!(
        codes.contains(&ErrorCode::ErrUnresolvedFunction),
        "expected ERR_UNRESOLVED_FUNCTION for missing transitive interface method, got: {codes:?}"
    );
    Ok(())
}

#[test]
fn private_method_cannot_satisfy_interface_or_be_called_externally() -> Result<(), String> {
    // 1. Making `SetSpeed` private violates interface conformance (`ERR_TYPE_MISMATCH`)
    let priv_iface = VALID_OOP_PROJECT.replacen(
        r#"name = "SetSpeed"
kind = { pou_kind = "method", owner_fb = "DcMotor", access = "public""#,
        r#"name = "SetSpeed"
kind = { pou_kind = "method", owner_fb = "DcMotor", access = "private""#,
        1,
    );
    let codes = validate_toml(&priv_iface)?;
    assert!(
        codes.contains(&ErrorCode::ErrTypeMismatch),
        "expected ERR_TYPE_MISMATCH for private interface implementation, got: {codes:?}"
    );

    // 2. Calling private `motor.Clamp(10)` directly from `OB_MAIN` fails (`ERR_TYPE_MISMATCH`)
    let priv_call =
        VALID_OOP_PROJECT.replace(r#"value = "Drive(motor)""#, r#"value = "motor.Clamp(10)""#);
    let codes2 = validate_toml(&priv_call)?;
    assert!(
        codes2.contains(&ErrorCode::ErrTypeMismatch),
        "expected ERR_TYPE_MISMATCH for calling private method externally, got: {codes2:?}"
    );
    Ok(())
}

#[test]
fn interface_signature_return_mismatch_emits_err_return_type_mismatch() -> Result<(), String> {
    let bad_ret = VALID_OOP_PROJECT.replace(
        r#"name = "GetSpeed"
kind = { pou_kind = "method", owner_fb = "DcMotor", access = "public", return_type = { kind = "scalar", ty = { name = "dint" } } }"#,
        r#"name = "GetSpeed"
kind = { pou_kind = "method", owner_fb = "DcMotor", access = "public", return_type = { kind = "scalar", ty = { name = "bool" } } }"#,
    );
    let codes = validate_toml(&bad_ret)?;
    assert!(
        codes.contains(&ErrorCode::ErrReturnTypeMismatch),
        "expected ERR_RETURN_TYPE_MISMATCH for wrong method return type, got: {codes:?}"
    );
    Ok(())
}

#[test]
fn cyclic_interface_inheritance_emits_err_import_cycle() -> Result<(), String> {
    let cyclic = r#"
[project]
schema_version = "2.0"
asl_version = "0.1.0"
requires = ["asl-core@1", "asl-oop@1"]
name = "CyclicIfaces"

[[boards]]
id = "plc_c"
profile = "plc-1200-open-1214"
authoring_language = "st"
execution = "plc_scan"
scan_period_us = 10000

[boards.program]
imports = ["std.iec.timers"]

[[boards.program.types]]
kind = "interface"
id = "n_ia"
name = "IA"
extends = ["IB"]

[[boards.program.types]]
kind = "interface"
id = "n_ib"
name = "IB"
extends = ["IA"]
"#;
    let codes = validate_toml(cyclic)?;
    assert!(
        codes.contains(&ErrorCode::ErrImportCycle),
        "expected ERR_IMPORT_CYCLE for cyclic interface extends, got: {codes:?}"
    );
    Ok(())
}

#[test]
fn fb_extends_super_public_fields_and_default_params_validate_cleanly() -> Result<(), String> {
    let valid_extends = r#"
[project]
schema_version = "2.0"
asl_version = "0.1.0"
requires = ["asl-core@1", "asl-oop@1"]
name = "FbExtends"

[[boards]]
id = "plc_e"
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
name = "open_flag"
scope = "var"
ty = { kind = "scalar", ty = { name = "bool" } }

[[boards.program.data]]
id = "n_d_ang"
name = "angle_out"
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
id = "n_l_base_const"
name = "DEFAULT_STEP"
scope = "const"
ty = { kind = "scalar", ty = { name = "dint" } }
initial = "90"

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
initial = "0"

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
target = "open_flag"
value = "valve.is_open"
[[boards.program.pous.body]]
kind = "assign"
id = "n_sm3"
target = "angle_out"
value = "valve.angle + valve.DEFAULT_STEP"
"#;
    let codes = validate_toml(valid_extends)?;
    assert!(
        codes.is_empty(),
        "expected zero diagnostics for valid EXTENDS/SUPER/default params, got: {codes:?}"
    );

    let cyclic = r#"
[project]
schema_version = "2.0"
asl_version = "0.1.0"
requires = ["asl-core@1", "asl-oop@1"]
name = "CyclicExtends"

[[boards]]
id = "plc_ce"
profile = "plc-1200-open-1214"
authoring_language = "st"
execution = "plc_scan"
scan_period_us = 10000

[boards.program]
imports = ["std.iec.timers"]

[[boards.program.types]]
kind = "extends"
id = "n_ea"
fb_name = "FbA"
base_fb = "FbB"

[[boards.program.types]]
kind = "extends"
id = "n_eb"
fb_name = "FbB"
base_fb = "FbA"

[[boards.program.pous]]
id = "n_fba"
name = "FbA"
kind = { pou_kind = "fb" }
body_kind = "statements"

[[boards.program.pous]]
id = "n_fbb"
name = "FbB"
kind = { pou_kind = "fb" }
body_kind = "statements"
"#;
    let cyc_codes = validate_toml(cyclic)?;
    assert!(
        cyc_codes.contains(&ErrorCode::ErrImportCycle),
        "expected ERR_IMPORT_CYCLE for cyclic FB extends, got: {cyc_codes:?}"
    );
    Ok(())
}

#[test]
fn portable_hal_primitives_and_irq_attach_validation() -> Result<(), Box<dyn std::error::Error>> {
    let valid = r#"
[project]
schema_version = "2.0"
asl_version = "0.1.0"
requires = ["asl-core@1", "asl-oop@1"]
name = "PortableHalValid"

[[boards]]
id = "pico_1"
profile = "raspberry-pi-pico"
authoring_language = "micropython"
execution = "cooperative"

[boards.program]
imports = ["std.mpy.*"]

[[boards.program.data]]
id = "n_g_btn"
name = "btn"
scope = "var"
ty = { kind = "fb", fb_kind = { name = "user", fb_name = "ToggleButton" } }

[[boards.program.pous]]
id = "n_fb_btn"
name = "ToggleButton"
kind = { pou_kind = "fb" }
body_kind = "statements"

[[boards.program.pous.locals]]
id = "n_l_pin"
name = "_pin"
scope = "var"
ty = { kind = "scalar", ty = { name = "dint" } }
initial = "19"

[[boards.program.pous.locals]]
id = "n_l_bus"
name = "_bus"
scope = "var"
ty = { kind = "scalar", ty = { name = "dint" } }
initial = "0"

[[boards.program.pous.locals]]
id = "n_l_flag"
name = "_flag"
scope = "var"
ty = { kind = "scalar", ty = { name = "bool" } }
initial = "false"

[[boards.program.pous]]
id = "n_m_init"
name = "init"
kind = { pou_kind = "method", owner_fb = "ToggleButton", access = "public", return_type = { kind = "void" } }
body_kind = "statements"
[[boards.program.pous.body]]
kind = "call"
id = "n_s1"
callee = "PIN_CONFIG"
args = [{ value = "THIS._pin" }, { value = "0" }, { value = "2" }]
[[boards.program.pous.body]]
kind = "call"
id = "n_s2"
callee = "PWM_SET_FREQ"
args = [{ value = "15" }, { value = "50" }]
[[boards.program.pous.body]]
kind = "call"
id = "n_s3"
callee = "PWM_WRITE_U16"
args = [{ value = "15" }, { value = "4915" }]
[[boards.program.pous.body]]
kind = "assign"
id = "n_s4"
target = "THIS._bus"
value = "I2C_INIT(0, 0, 1, 400000)"
[[boards.program.pous.body]]
kind = "assign"
id = "n_s5"
target = "THIS._flag"
value = "I2C_WRITE_BYTE(THIS._bus, 39, 8) AND (ADC_READ_U16(26) >= 0) AND (PULSE_IN_US(14, true, 30000) >= 0)"
[[boards.program.pous.body]]
kind = "call"
id = "n_s6"
callee = "IRQ_ATTACH"
args = [{ value = "THIS._pin" }, { value = "1" }, { value = "\"_isr\"" }]

[[boards.program.pous]]
id = "n_m_isr"
name = "_isr"
kind = { pou_kind = "method", owner_fb = "ToggleButton", access = "private", return_type = { kind = "void" } }
body_kind = "statements"
[[boards.program.pous.params]]
name = "pin"
direction = "in"
ty = { kind = "scalar", ty = { name = "dint" } }
[[boards.program.pous.body]]
kind = "assign"
id = "n_i1"
target = "THIS._flag"
value = "true"

[[boards.program.pous]]
id = "n_ob_startup"
name = "OB_STARTUP"
kind = { pou_kind = "ob", ob = { type = "startup" } }
body_kind = "statements"
[[boards.program.pous.body]]
kind = "method_call"
id = "n_st1"
receiver = "btn"
method = "init"
args = []

[[boards.program.pous]]
id = "n_ob_main"
name = "OB_MAIN"
kind = { pou_kind = "ob", ob = { type = "main" } }
body_kind = "statements"
"#;
    let proj = load_project_str(valid, None).map_err(|e| format!("{e:?}"))?;
    let cat = MemoryProfileCatalog::builtin_reference();
    let bag = validate_project(&proj, &cat, &ValidateOptions::default());
    assert!(
        bag.all().is_empty(),
        "expected zero diagnostics for valid Phase 3 HAL + IRQ_ATTACH, got: {:#?}",
        bag.all()
    );

    let missing_isr = valid.replace("\"_isr\"", "\"_missing_handler\"");
    let missing_codes = validate_toml(&missing_isr)?;
    assert!(
        missing_codes.contains(&ErrorCode::ErrUnresolvedIsr),
        "expected ERR_UNRESOLVED_ISR for missing IRQ_ATTACH handler, got: {missing_codes:?}"
    );

    let blocking_isr = valid
        .replace(
            "target = \"THIS._flag\"\nvalue = \"true\"",
            "callee = \"WAIT_TIME\"\nargs = [{ value = \"10\" }]",
        )
        .replace(
            "kind = \"assign\"\nid = \"n_i1\"",
            "kind = \"call\"\nid = \"n_i1\"",
        );
    let blocking_codes = validate_toml(&blocking_isr)?;
    assert!(
        blocking_codes.contains(&ErrorCode::ErrIsrForbiddenOp),
        "expected ERR_ISR_FORBIDDEN_OP for blocking WAIT_TIME inside IRQ handler, got: {blocking_codes:?}"
    );
    Ok(())
}

#[test]
fn phase4_string_primitives_subfb_composition_and_protected_methods_validate() -> Result<(), String>
{
    let toml = r#"
[project]
schema_version = "2.0"
asl_version = "0.1.0"
requires = ["asl-core@1", "asl-oop@1"]
name = "phase4_string_subfb"

[[boards]]
id = "pico"
profile = "raspberry-pi-pico"
authoring_language = "micropython"
execution = "cooperative"
[boards.program]
imports = ["std.iec.*", "std.mpy.*"]

[[boards.program.types]]
kind = "extends"
id = "n_ext1"
fb_name = "ChildLcd"
base_fb = "BaseLcd"

[[boards.program.data]]
id = "n_disp"
name = "disp"
scope = "var"
ty = { kind = "fb", fb_kind = { name = "user", fb_name = "WrapperDisplay" } }

[[boards.program.pous]]
id = "n_fb_base"
name = "BaseLcd"
kind = { pou_kind = "fb" }
body_kind = "statements"
[[boards.program.pous.locals]]
id = "n_b1"
name = "LCD_CLR"
scope = "const"
ty = { kind = "scalar", ty = { name = "dint" } }
initial = "1"
[[boards.program.pous.locals]]
id = "n_b2"
name = "last_ord"
scope = "var"
ty = { kind = "scalar", ty = { name = "dint" } }

[[boards.program.pous]]
id = "n_m_base_emit"
name = "_emit_ord"
kind = { pou_kind = "method", owner_fb = "BaseLcd", access = "protected", return_type = { kind = "void" } }
body_kind = "statements"
[[boards.program.pous.params]]
name = "ch"
direction = "in"
ty = { kind = "scalar", ty = { name = "string", max_len = 255 } }
[[boards.program.pous.body]]
kind = "assign"
id = "n_be1"
target = "THIS.last_ord"
value = "STR_ORD(ch)"

[[boards.program.pous]]
id = "n_fb_child"
name = "ChildLcd"
kind = { pou_kind = "fb" }
body_kind = "statements"

[[boards.program.pous]]
id = "n_m_child_put"
name = "putstr"
kind = { pou_kind = "method", owner_fb = "ChildLcd", access = "public", return_type = { kind = "void" } }
body_kind = "statements"
[[boards.program.pous.params]]
name = "text"
direction = "in"
ty = { kind = "scalar", ty = { name = "string", max_len = 255 } }
[[boards.program.pous.locals]]
id = "n_ci"
name = "i"
scope = "temp"
ty = { kind = "scalar", ty = { name = "dint" } }
[[boards.program.pous.body]]
kind = "for"
id = "n_cf1"
counter = "i"
from = "0"
to = "STR_LEN(text)"
step = "1"
inclusive = false
[[boards.program.pous.body.body]]
kind = "method_call"
id = "n_cf2"
receiver = "THIS"
method = "_emit_ord"
args = [{ value = "STR_CHAR_AT(text, i)" }]

[[boards.program.pous]]
id = "n_fb_wrap"
name = "WrapperDisplay"
kind = { pou_kind = "fb" }
body_kind = "statements"
[[boards.program.pous.locals]]
id = "n_w1"
name = "_lcd"
scope = "var"
ty = { kind = "fb", fb_kind = { name = "user", fb_name = "ChildLcd" } }

[[boards.program.pous]]
id = "n_m_wrap_show"
name = "show"
kind = { pou_kind = "method", owner_fb = "WrapperDisplay", access = "public", return_type = { kind = "void" } }
body_kind = "statements"
[[boards.program.pous.params]]
name = "val"
direction = "in"
ty = { kind = "scalar", ty = { name = "dint" } }
[[boards.program.pous.body]]
kind = "method_call"
id = "n_ws1"
receiver = "THIS._lcd"
method = "putstr"
args = [{ value = "STR_CONCAT(\"V:\", INT_TO_STR_PAD(val, 3))" }]

[[boards.program.pous]]
id = "n_ob_main"
name = "OB_MAIN"
kind = { pou_kind = "ob", ob = { type = "main" } }
body_kind = "statements"
[[boards.program.pous.body]]
kind = "method_call"
id = "n_om1"
receiver = "disp"
method = "show"
args = [{ value = "50" }]
"#;
    let proj = load_project_str(toml, None).map_err(|e| format!("{e:?}"))?;
    let cat = MemoryProfileCatalog::builtin_reference();
    let bag = validate_project(&proj, &cat, &ValidateOptions::default());
    assert!(
        bag.all().is_empty(),
        "expected zero diagnostics for Phase 4 string primitives + sub-FB composition, got: {:#?}",
        bag.all()
    );
    Ok(())
}
