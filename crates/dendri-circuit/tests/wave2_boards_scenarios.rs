//! Wave 2 Gate independent-oracle electrical & co-simulation tests for certified 3.3 V boards:
//! - `esp32-devkitc-v4` (ESP32-WROOM-32, 240 MHz, 3.3 V, 12-bit ADC1 + MicroPython `u16` codecs)
//! - `raspberry-pi-pico` (RP2040, 125 MHz, 3.3 V, 12-bit SAR ADC + MicroPython `u16` codecs)

use dendri_ast::{Codec, CodecKind};
use dendri_circuit::{
    DiodeParams, FaultKind, SpiceCircuitBackend, esp32_devkitc_v4_electrical,
    raspberry_pi_pico_electrical,
};
use dendri_project::load_project_str;
use dendri_sim_kernel::{ElectricalBackend, InputTimeline, KernelConfig, SimKernel};
use dendri_vm::{ElectricalDigitalLevel, Value};

/// Independent closed-form Newton oracle for a series resistor + Shockley diode driven by `v_src`:
/// `V_src = (R_series + R_s) * I + N * V_T * ln(I / I_s + 1)`
fn shockley_series_current_oracle(v_src: f64, r_series: f64, led: &DiodeParams) -> f64 {
    let n_vt = led.n * 0.025_851_99;
    let r_eff = r_series + led.r_s;
    let mut i = 0.010_f64;
    for _ in 0..60 {
        let f = r_eff * i + n_vt * libm::log(i / led.i_s + 1.0) - v_src;
        let df = r_eff + n_vt / (i + led.i_s);
        let next = (i - f / df).max(1e-12);
        if libm::fabs(next - i) < 1e-12 {
            return next;
        }
        i = next;
    }
    i
}

#[test]
fn esp32_devkitc_v4_3v3_button_led_adc_and_codecs_match_independent_oracle() {
    let toml_src = r#"
[project]
schema_version = "2.0"
asl_version = "0.1.0"
requires = ["asl-core@1"]
name = "Esp32ButtonLedAdc"

[[boards]]
id = "esp"
profile = "esp32-devkitc-v4"
authoring_language = "cpp"
execution = "cooperative"

[boards.program]
imports = ["std.iec.*", "std.arduino.*"]

[[boards.program.hardware]]
id = "n_btn"
label = "BTN_N"
pin = "GPIO4"
kind = "digital_in"
pull = "pull_up"

[[boards.program.hardware]]
id = "n_led"
label = "LED"
pin = "GPIO2"
kind = "digital_out"

[[boards.program.hardware]]
id = "n_adc"
label = "POT_IN"
pin = "GPIO32"
kind = "analog_in"
codec = "esp32_adc1_12bit"
range = { signal = "voltage", low = 0.0, high = 3.3 }

[[boards.program.data]]
id = "n_on"
name = "is_pressed"
scope = "var"
ty = { kind = "scalar", ty = { name = "bool" } }
initial = "false"

[[boards.program.data]]
id = "n_raw"
name = "raw_analog"
scope = "var"
ty = { kind = "scalar", ty = { name = "analog" } }
initial = "0"

[[boards.program.pous]]
id = "n_main"
name = "OB_MAIN"
kind = { pou_kind = "ob", ob = { type = "main" } }
body_kind = "statements"

[[boards.program.pous.body]]
kind = "assign"
id = "n_s1"
target = "is_pressed"
value = "NOT BTN_N"

[[boards.program.pous.body]]
kind = "call"
id = "n_s2"
callee = "DIGITAL_WRITE"
args = [{ value = "LED" }, { value = "is_pressed" }]

[[boards.program.pous.body]]
kind = "assign"
id = "n_s3"
target = "raw_analog"
value = "POT_IN"

[[boards.program.pous.body]]
kind = "wait"
id = "n_s4"
duration = "T#2ms"

[[components]]
id = "sw1"
profile = "maker-tactile-4pin"
params = { closed = "false" }

[[components]]
id = "r_led"
profile = "resistor"
params = { r_ohm = "220" }

[[components]]
id = "led1"
profile = "led"

[[components]]
id = "pot1"
profile = "potentiometer"
params = { r_total_ohm = "10000", wiper = "0.5" }

[[wires]]
id = "w1"
from = "esp.GPIO4"
to = "sw1.1"
signal = "digital"

[[wires]]
id = "w2"
from = "sw1.2"
to = "esp.GND"
signal = "ground"

[[wires]]
id = "w3"
from = "esp.GPIO2"
to = "r_led.1"
signal = "digital"

[[wires]]
id = "w4"
from = "r_led.2"
to = "led1.A"
signal = "digital"

[[wires]]
id = "w5"
from = "led1.K"
to = "esp.GND"
signal = "ground"

[[wires]]
id = "w6"
from = "esp.3V3"
to = "pot1.B"
signal = "power"

[[wires]]
id = "w7"
from = "pot1.A"
to = "esp.GND"
signal = "ground"

[[wires]]
id = "w8"
from = "pot1.W"
to = "esp.GPIO32"
signal = "analog"
"#;

    let proj = load_project_str(toml_src, None).unwrap();
    let backend = SpiceCircuitBackend::from_project_headless(&proj).unwrap();
    let mut timeline = InputTimeline::new();
    timeline.push_digital(5_000, "sw1", "1", ElectricalDigitalLevel::High);

    let mut kernel =
        SimKernel::with_backend(&proj, KernelConfig::default(), timeline, Box::new(backend))
            .unwrap();

    // At t = 3 ms (switch open): internal 45 kOhm pull-up holds GPIO4 at 3.3 V -> BTN_N = true -> LED = false
    kernel.run_until(3_000).unwrap();
    assert_eq!(
        kernel
            .snapshot()
            .boards
            .get("esp")
            .and_then(|b| b.digital_outputs.get("GPIO2")),
        Some(&false)
    );

    // At t = 10 ms (switch closed): GPIO4 = 0 V -> BTN_N = false -> LED = true!
    kernel.run_until(10_000).unwrap();
    assert_eq!(
        kernel.board_global("esp", "is_pressed"),
        Some(&Value::Bool(true))
    );
    assert_eq!(
        kernel
            .snapshot()
            .boards
            .get("esp")
            .and_then(|b| b.digital_outputs.get("GPIO2")),
        Some(&true)
    );

    // Independent loaded voltage-divider oracle for 10 kOhm pot at wiper=0.5 on 3.3 V rail with 10 MOhm ADC input
    let esp = esp32_devkitc_v4_electrical();
    let r_aw = 5_000.0_f64;
    let r_wb = 5_000.0_f64;
    let r_lower = (r_aw * esp.pin_r_in_ohm) / (r_aw + esp.pin_r_in_ohm);
    let expected_v = esp.logic_high_v * r_lower / (r_wb + r_lower);
    let expected_asl = libm::rint((expected_v / esp.logic_high_v) * 1_000_000_000.0) as u64;

    let Some(Value::Analog(asl_val)) = kernel.board_global("esp", "raw_analog") else {
        panic!("expected Analog value on esp.raw_analog");
    };
    let got_asl = u64::try_from(*asl_val).unwrap();
    assert!(
        got_asl.abs_diff(expected_asl) <= 10,
        "ESP32 ASL ppb mismatch: expected {expected_asl}, got {got_asl}"
    );

    // Exact ESP32 12-bit ADC1 and MicroPython u16 codec mapping against independent oracle
    let c12 = Codec::new("esp32_adc1_12bit", CodecKind::Span, 4_095, 4_095).unwrap();
    let c16 = Codec::new("mpy_adc_u16", CodecKind::Span, 65_535, 65_535).unwrap();
    assert_eq!(
        c12.to_code_unipolar(got_asl),
        c12.to_code_unipolar(expected_asl)
    );
    assert_eq!(
        c16.to_code_unipolar(got_asl),
        c16.to_code_unipolar(expected_asl)
    );
    assert_eq!(c12.to_code_unipolar(got_asl), 2_046);
    assert_eq!(c16.to_code_unipolar(got_asl), 32_759);

    // Independent Shockley diode + 3.3 V Thevenin output oracle (< 0.1% relative error)
    let mut verify = SpiceCircuitBackend::from_project_headless(&proj).unwrap();
    verify.set_board_digital_out("esp", "GPIO2", true);
    verify.solve_at(2_000);
    let expected_i = shockley_series_current_oracle(
        esp.logic_high_v,
        esp.pin_r_out_ohm + 220.0,
        &DiodeParams::led_red(),
    );
    let got_i = verify.circuit().component_current("led1");
    assert!(
        (got_i - expected_i).abs() / expected_i < 0.001,
        "ESP32 3.3V LED current mismatch: oracle={expected_i:.6}A, sim={got_i:.6}A"
    );
    assert!(
        verify.all_faults().is_empty(),
        "expected zero faults on healthy 3.3 V ESP32 circuit, got: {:?}",
        verify.all_faults()
    );

    // Overvoltage fault check: tying 5 V VBUS rail directly to 3.3 V GPIO4 MUST emit PinOvervoltage!
    verify.circuit_mut().connect("esp", "5V", "esp", "GPIO4");
    verify.solve_at(3_000);
    assert!(
        verify.all_faults().iter().any(|f| matches!(
            &f.kind,
            FaultKind::PinOvervoltage { pin, voltage_v, v_abs_max_v, .. }
            if pin == "GPIO4" && *voltage_v > 4.9 && (*v_abs_max_v - 3.6).abs() < 0.01
        )),
        "expected PinOvervoltage when applying 5V to ESP32 GPIO4, got: {:?}",
        verify.all_faults()
    );
}

#[test]
fn raspberry_pi_pico_3v3_pulldown_adc_and_5v_pin_overvoltage_fault() {
    let toml_src = r#"
[project]
schema_version = "2.0"
asl_version = "0.1.0"
requires = ["asl-core@1"]
name = "PicoPulldownLedAdc"

[[boards]]
id = "pico"
profile = "raspberry-pi-pico"
authoring_language = "cpp"
execution = "cooperative"

[boards.program]
imports = ["std.iec.*", "std.arduino.*"]

[[boards.program.hardware]]
id = "n_btn"
label = "BTN"
pin = "GP10"
kind = "digital_in"
pull = "pull_down"

[[boards.program.hardware]]
id = "n_led"
label = "LED"
pin = "GP25"
kind = "digital_out"

[[boards.program.hardware]]
id = "n_adc"
label = "ADC0"
pin = "GP26"
kind = "analog_in"
codec = "rp2040_adc_12bit"
range = { signal = "voltage", low = 0.0, high = 3.3 }

[[boards.program.data]]
id = "n_raw"
name = "adc_raw"
scope = "var"
ty = { kind = "scalar", ty = { name = "analog" } }
initial = "0"

[[boards.program.pous]]
id = "n_main"
name = "OB_MAIN"
kind = { pou_kind = "ob", ob = { type = "main" } }
body_kind = "statements"

[[boards.program.pous.body]]
kind = "call"
id = "n_s1"
callee = "DIGITAL_WRITE"
args = [{ value = "LED" }, { value = "BTN" }]

[[boards.program.pous.body]]
kind = "assign"
id = "n_s2"
target = "adc_raw"
value = "ADC0"

[[boards.program.pous.body]]
kind = "wait"
id = "n_s3"
duration = "T#2ms"

[[components]]
id = "sw1"
profile = "maker-tactile-4pin"
params = { closed = "false" }

[[components]]
id = "r_led"
profile = "resistor"
params = { r_ohm = "330" }

[[components]]
id = "led1"
profile = "led"

[[components]]
id = "r_top"
profile = "resistor"
params = { r_ohm = "10000" }

[[components]]
id = "r_bot"
profile = "resistor"
params = { r_ohm = "10000" }

[[wires]]
id = "w1"
from = "pico.3V3"
to = "sw1.1"
signal = "power"

[[wires]]
id = "w2"
from = "sw1.2"
to = "pico.GP10"
signal = "digital"

[[wires]]
id = "w3"
from = "pico.GP25"
to = "r_led.1"
signal = "digital"

[[wires]]
id = "w4"
from = "r_led.2"
to = "led1.A"
signal = "digital"

[[wires]]
id = "w5"
from = "led1.K"
to = "pico.GND"
signal = "ground"

[[wires]]
id = "w6"
from = "pico.3V3"
to = "r_top.1"
signal = "power"

[[wires]]
id = "w7"
from = "r_top.2"
to = "pico.GP26"
signal = "analog"

[[wires]]
id = "w8"
from = "pico.GP26"
to = "r_bot.1"
signal = "analog"

[[wires]]
id = "w9"
from = "r_bot.2"
to = "pico.GND"
signal = "ground"
"#;

    let proj = load_project_str(toml_src, None).unwrap();
    let backend = SpiceCircuitBackend::from_project_headless(&proj).unwrap();
    let mut timeline = InputTimeline::new();
    timeline.push_digital(5_000, "sw1", "1", ElectricalDigitalLevel::High);

    let mut kernel =
        SimKernel::with_backend(&proj, KernelConfig::default(), timeline, Box::new(backend))
            .unwrap();

    // Switch open -> internal 65 kOhm pull-down holds GP10 LOW (< V_IL 0.8 V) -> LED = false
    kernel.run_until(3_000).unwrap();
    assert_eq!(
        kernel
            .snapshot()
            .boards
            .get("pico")
            .and_then(|b| b.digital_outputs.get("GP25")),
        Some(&false)
    );

    // Switch closed -> GP10 = 3.3 V (>= V_IH 2.0 V) -> LED = true
    kernel.run_until(10_000).unwrap();
    assert_eq!(
        kernel
            .snapshot()
            .boards
            .get("pico")
            .and_then(|b| b.digital_outputs.get("GP25")),
        Some(&true)
    );

    // Verify independent divider + RP2040 12-bit + MicroPython u16 codecs
    let pico = raspberry_pi_pico_electrical();
    let r_lower = (10_000.0 * pico.pin_r_in_ohm) / (10_000.0 + pico.pin_r_in_ohm);
    let expected_v = pico.logic_high_v * r_lower / (10_000.0 + r_lower);
    let expected_asl = libm::rint((expected_v / pico.logic_high_v) * 1_000_000_000.0) as u64;
    let Some(Value::Analog(asl_val)) = kernel.board_global("pico", "adc_raw") else {
        panic!("expected Analog value on pico.adc_raw");
    };
    let got_asl = u64::try_from(*asl_val).unwrap();
    assert!(
        got_asl.abs_diff(expected_asl) <= 10,
        "Pico ASL ppb mismatch: expected {expected_asl}, got {got_asl}"
    );
    let c12 = Codec::new("rp2040_adc_12bit", CodecKind::Span, 4_095, 4_095).unwrap();
    let c16 = Codec::new("mpy_adc_u16", CodecKind::Span, 65_535, 65_535).unwrap();
    assert_eq!(
        c12.to_code_unipolar(got_asl),
        c12.to_code_unipolar(expected_asl)
    );
    assert_eq!(
        c16.to_code_unipolar(got_asl),
        c16.to_code_unipolar(expected_asl)
    );
    assert_eq!(c12.to_code_unipolar(got_asl), 2_046);
    assert_eq!(c16.to_code_unipolar(got_asl), 32_751);

    // Verify Shockley diode current (< 0.1% error) and zero faults (I < 12 mA RP2040 limit!)
    let mut verify = SpiceCircuitBackend::from_project_headless(&proj).unwrap();
    verify.set_board_digital_out("pico", "GP25", true);
    verify.solve_at(2_000);
    let expected_i = shockley_series_current_oracle(
        pico.logic_high_v,
        pico.pin_r_out_ohm + 330.0,
        &DiodeParams::led_red(),
    );
    let got_i = verify.circuit().component_current("led1");
    assert!(
        (got_i - expected_i).abs() / expected_i < 0.001,
        "Pico 3.3V LED current mismatch: oracle={expected_i:.6}A, sim={got_i:.6}A"
    );
    assert!(
        got_i < pico.pin_i_max_a,
        "expected Pico LED current {got_i}A < 12 mA RP2040 limit"
    );
    assert!(
        verify.all_faults().is_empty(),
        "expected zero faults on healthy Pico 3.3 V circuit, got: {:?}",
        verify.all_faults()
    );

    // Overvoltage safety oracle: wiring 5.0 V VBUS directly into 3.3 V GP10 MUST trigger PinOvervoltage!
    verify.circuit_mut().connect("pico", "VBUS", "pico", "GP10");
    verify.solve_at(3_000);
    let faults = verify.all_faults();
    assert!(
        faults.iter().any(|f| matches!(
            &f.kind,
            FaultKind::PinOvervoltage { pin, voltage_v, v_abs_max_v, .. }
            if pin == "GP10" && *voltage_v > 4.9 && (*v_abs_max_v - 3.63).abs() < 0.01
        )),
        "expected PinOvervoltage fault when applying 5V VBUS to RP2040 GP10 (v_abs_max=3.63V), got: {faults:?}"
    );
}
