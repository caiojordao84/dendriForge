//! Certified board pin/port and codec reconciliation for MicroPython (`docs/lbc/micropython.md` §6).
//!
//! Pure in-memory lookup matching certified `esp32-devkitc-v4`, `raspberry-pi-pico`,
//! `arduino-uno-r3`, and `plc-1200-open-1214` profiles with zero compile-time filesystem reads.

use dendri_ast::{ChannelRange, Codec, CodecKind, SignalKind};
use dendri_frontend_core::BoardContext;

const ESP32_BIDIR_PINS: &[&str] = &[
    "GPIO2", "GPIO4", "GPIO5", "GPIO12", "GPIO13", "GPIO14", "GPIO15", "GPIO16", "GPIO17",
    "GPIO18", "GPIO19", "GPIO21", "GPIO22", "GPIO23", "GPIO25", "GPIO26", "GPIO27", "GPIO32",
    "GPIO33",
];
const ESP32_INPUT_ONLY_PINS: &[&str] = &["GPIO34", "GPIO35", "GPIO36", "GPIO39"];
const ESP32_ANALOG_PINS: &[&str] = &["GPIO32", "GPIO33", "GPIO34", "GPIO35", "GPIO36", "GPIO39"];

const PICO_GPIO_PINS: &[&str] = &[
    "GP0", "GP1", "GP2", "GP3", "GP4", "GP5", "GP6", "GP7", "GP8", "GP9", "GP10", "GP11", "GP12",
    "GP15", "GP16", "GP17", "GP18", "GP19", "GP22", "GP25", "GP26", "GP27", "GP28",
];
const PICO_ANALOG_PINS: &[&str] = &["GP26", "GP27", "GP28"];

const UNO_DIGITAL_PINS: &[&str] = &[
    "D0", "D1", "D2", "D3", "D4", "D5", "D6", "D7", "D8", "D9", "D10", "D11", "D12", "D13",
];
const UNO_ANALOG_PINS: &[&str] = &["A0", "A1", "A2", "A3", "A4", "A5"];
const UNO_PWM_PINS: &[&str] = &["D3", "D5", "D6", "D9", "D10", "D11"];

/// Resolves an integer MicroPython pin literal (`Pin(2, ...)`, `Pin(25, ...)`) to a canonical port ID.
#[must_use]
pub(crate) fn resolve_pin_from_int(n: i128, ctx: &BoardContext) -> Option<String> {
    if n < 0 {
        return None;
    }
    match ctx.profile_id.as_str() {
        "esp32-devkitc-v4" => {
            let candidate = format!("GPIO{n}");
            is_known_port(&candidate, ctx).then_some(candidate)
        }
        "raspberry-pi-pico" => {
            let candidate = format!("GP{n}");
            is_known_port(&candidate, ctx).then_some(candidate)
        }
        "arduino-uno-r3" => {
            if (0..=13).contains(&n) {
                Some(format!("D{n}"))
            } else if (14..=19).contains(&n) {
                Some(format!("A{}", n - 14))
            } else {
                None
            }
        }
        _ => {
            if n <= 63 {
                Some(format!("GPIO{n}"))
            } else {
                None
            }
        }
    }
}

/// Resolves a string MicroPython pin literal (`Pin("LED", ...)`, `Pin("GPIO2", ...)`, `Pin("GP25", ...)`)
/// to a canonical board port ID.
#[must_use]
pub(crate) fn resolve_pin_from_str(name: &str, ctx: &BoardContext) -> Option<String> {
    if name == "LED" {
        return match ctx.profile_id.as_str() {
            "esp32-devkitc-v4" => Some("GPIO2".to_owned()),
            "raspberry-pi-pico" => Some("GP25".to_owned()),
            "arduino-uno-r3" => Some("D13".to_owned()),
            _ => Some("GPIO2".to_owned()),
        };
    }
    if is_known_port(name, ctx) {
        return Some(name.to_owned());
    }
    if let Some(port) = ctx.port_for_iec(name) {
        return Some(port.to_owned());
    }
    if !ctx.port_to_iec.is_empty() && ctx.port_to_iec.contains_key(name) {
        return Some(name.to_owned());
    }
    None
}

/// Returns `true` iff `port` is a valid hardware I/O port on `ctx`.
#[must_use]
pub(crate) fn is_known_port(port: &str, ctx: &BoardContext) -> bool {
    match ctx.profile_id.as_str() {
        "esp32-devkitc-v4" => {
            ESP32_BIDIR_PINS.contains(&port) || ESP32_INPUT_ONLY_PINS.contains(&port)
        }
        "raspberry-pi-pico" => PICO_GPIO_PINS.contains(&port),
        "arduino-uno-r3" => UNO_DIGITAL_PINS.contains(&port) || UNO_ANALOG_PINS.contains(&port),
        _ => {
            if !ctx.port_to_iec.is_empty() {
                return ctx.port_to_iec.contains_key(port);
            }
            port.starts_with("GPIO")
                || port.starts_with("GP")
                || port.starts_with('D')
                || port.starts_with('A')
        }
    }
}

/// Returns `true` iff `port` supports digital output on `ctx`.
#[must_use]
pub(crate) fn supports_digital_out(port: &str, ctx: &BoardContext) -> bool {
    match ctx.profile_id.as_str() {
        "esp32-devkitc-v4" => ESP32_BIDIR_PINS.contains(&port),
        "raspberry-pi-pico" => PICO_GPIO_PINS.contains(&port),
        "arduino-uno-r3" => UNO_DIGITAL_PINS.contains(&port) || UNO_ANALOG_PINS.contains(&port),
        _ => !port.starts_with("Ia.") && !port.starts_with("IW"),
    }
}

/// Returns `true` iff `port` supports internal pull-up / pull-down resistors on `ctx`.
#[must_use]
pub(crate) fn supports_pull(port: &str, is_pulldown: bool, ctx: &BoardContext) -> bool {
    match ctx.profile_id.as_str() {
        "esp32-devkitc-v4" => ESP32_BIDIR_PINS.contains(&port),
        "raspberry-pi-pico" => PICO_GPIO_PINS.contains(&port),
        "arduino-uno-r3" => {
            !is_pulldown && (UNO_DIGITAL_PINS.contains(&port) || UNO_ANALOG_PINS.contains(&port))
        }
        _ => true,
    }
}

/// Returns `true` iff `port` supports analog input (`machine.ADC`) on `ctx`.
#[must_use]
pub(crate) fn supports_analog_in(port: &str, ctx: &BoardContext) -> bool {
    match ctx.profile_id.as_str() {
        "esp32-devkitc-v4" => ESP32_ANALOG_PINS.contains(&port),
        "raspberry-pi-pico" => PICO_ANALOG_PINS.contains(&port),
        "arduino-uno-r3" => UNO_ANALOG_PINS.contains(&port),
        _ => port.starts_with("IW") || port.starts_with('A') || port.starts_with("GPIO"),
    }
}

/// Returns `true` iff `port` supports hardware PWM (`machine.PWM`) on `ctx`.
#[must_use]
pub(crate) fn supports_pwm(port: &str, ctx: &BoardContext) -> bool {
    match ctx.profile_id.as_str() {
        "esp32-devkitc-v4" => ESP32_BIDIR_PINS.contains(&port),
        "raspberry-pi-pico" => PICO_GPIO_PINS.contains(&port),
        "arduino-uno-r3" => UNO_PWM_PINS.contains(&port),
        _ => port.starts_with("Qa.") || port.starts_with("GPIO") || port.starts_with("GP"),
    }
}

/// Converts a canonical port ID into an idiomatic MicroPython `Pin(...)` argument literal.
#[must_use]
pub(crate) fn port_to_mpy_pin_arg(port: &str) -> String {
    for prefix in ["GPIO", "GP", "D"] {
        if let Some(rest) = port.strip_prefix(prefix)
            && !rest.is_empty()
            && rest.bytes().all(|b| b.is_ascii_digit())
        {
            return rest.to_owned();
        }
    }
    if let Some(rest) = port.strip_prefix('A')
        && let Ok(n) = rest.parse::<u32>()
    {
        return (14u32.saturating_add(n)).to_string();
    }
    format!("\"{port}\"")
}

/// Default physical [`ChannelRange`] for analog inputs on `ctx`.
#[must_use]
pub(crate) fn default_analog_range(ctx: &BoardContext) -> ChannelRange {
    let high = match ctx.profile_id.as_str() {
        "arduino-uno-r3" => 5.0,
        id if id.starts_with("plc-") => 10.0,
        _ => 3.3,
    };
    ChannelRange {
        signal: SignalKind::Voltage,
        low: 0.0,
        high,
        live_zero: false,
        hardware_normalizes_live_zero: false,
    }
}

/// Default MicroPython normalized 16-bit ADC codec ID (`"mpy_adc_u16"` when declared on board).
#[must_use]
pub(crate) fn default_mpy_adc_u16_codec_id(ctx: &BoardContext) -> String {
    if ctx.codecs.contains_key("mpy_adc_u16") {
        "mpy_adc_u16".to_owned()
    } else if let Some(ref c) = ctx.default_adc_codec {
        c.id.clone()
    } else {
        "mpy_adc_u16".to_owned()
    }
}

/// Default MicroPython native raw ADC codec ID (`adc.read()` -> 12-bit on ESP32/Pico, 10-bit on Uno).
#[must_use]
pub(crate) fn default_raw_adc_codec_id(ctx: &BoardContext) -> String {
    if let Some(ref c) = ctx.default_adc_codec {
        return c.id.clone();
    }
    match ctx.profile_id.as_str() {
        "esp32-devkitc-v4" => "esp32_adc1_12bit".to_owned(),
        "raspberry-pi-pico" => "rp2040_adc_12bit".to_owned(),
        "arduino-uno-r3" => "uno_10bit".to_owned(),
        _ => "mpy_adc_u16".to_owned(),
    }
}

/// Default MicroPython 16-bit PWM codec ID (`"mpy_pwm_u16"` when declared on board).
#[must_use]
pub(crate) fn default_mpy_pwm_u16_codec_id(ctx: &BoardContext) -> String {
    if ctx.codecs.contains_key("mpy_pwm_u16") {
        "mpy_pwm_u16".to_owned()
    } else if let Some(k) = ctx.codecs.keys().find(|k| k.contains("pwm")) {
        k.clone()
    } else {
        "mpy_pwm_u16".to_owned()
    }
}

/// Resolves a codec descriptor from `ctx` or built-in certified catalog tables for reduced-rational emission.
#[must_use]
pub(crate) fn resolve_codec(ctx: &BoardContext, codec_id: &str) -> Option<Codec> {
    if let Some(c) = ctx.codec(codec_id) {
        return Some(c.clone());
    }
    match codec_id {
        "mpy_adc_u16" => Codec::new("mpy_adc_u16", CodecKind::Span, 65_535, 65_535).ok(),
        "mpy_pwm_u16" => Codec::new("mpy_pwm_u16", CodecKind::Span, 65_535, 65_535).ok(),
        "esp32_adc1_12bit" => Codec::new("esp32_adc1_12bit", CodecKind::Span, 4_095, 4_095).ok(),
        "rp2040_adc_12bit" => Codec::new("rp2040_adc_12bit", CodecKind::Span, 4_095, 4_095).ok(),
        "esp32_ledc_10bit" => Codec::new("esp32_ledc_10bit", CodecKind::Span, 1_023, 1_023).ok(),
        "uno_10bit" => Codec::new("uno_10bit", CodecKind::Binned, 1_024, 1_023).ok(),
        "pwm_8bit" => Codec::new("pwm_8bit", CodecKind::Binned, 256, 255).ok(),
        "plc_span_27648" => Codec::new("plc_span_27648", CodecKind::Span, 27_648, 27_648).ok(),
        "plc_bipolar_27648" => {
            Codec::new("plc_bipolar_27648", CodecKind::SpanBipolar, 27_648, 27_648).ok()
        }
        _ => None,
    }
}
