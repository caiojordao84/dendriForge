//! Certified board pin/port & codec helpers for the Wave 3 Rust Dendri HAL frontend
//! (`esp32-devkitc-v4`, `raspberry-pi-pico`, `arduino-uno-r3`, `plc-1200-open-1214`).

use dendri_ast::{ChannelRange, Codec, SignalKind};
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

#[must_use]
pub(crate) fn is_esp32(ctx: &BoardContext) -> bool {
    ctx.profile_id == "esp32-devkitc-v4"
}

#[must_use]
pub(crate) fn is_pico(ctx: &BoardContext) -> bool {
    ctx.profile_id == "raspberry-pi-pico"
}

#[must_use]
pub(crate) fn is_uno(ctx: &BoardContext) -> bool {
    ctx.profile_id == "arduino-uno-r3"
}

/// Resolves a `PinId::<Variant>` name (e.g., `Gpio2`, `Gp25`, `D13`, `A0`, `Ia0`) to a canonical port ID.
#[must_use]
pub(crate) fn resolve_pin_variant(variant: &str, ctx: &BoardContext) -> Option<String> {
    if let Some(rest) = variant.strip_prefix("Gpio")
        && !rest.is_empty()
        && rest.bytes().all(|b| b.is_ascii_digit())
    {
        let p = format!("GPIO{rest}");
        if is_known_port(&p, ctx) {
            return Some(p);
        }
    }
    if let Some(rest) = variant.strip_prefix("Gp")
        && !rest.is_empty()
        && rest.bytes().all(|b| b.is_ascii_digit())
    {
        let p = format!("GP{rest}");
        if is_known_port(&p, ctx) {
            return Some(p);
        }
    }
    if is_known_port(variant, ctx) {
        return Some(variant.to_owned());
    }
    let upper = variant.to_ascii_uppercase();
    if is_known_port(&upper, ctx) {
        return Some(upper);
    }
    // Sanitized PLC port lookup (e.g., `Ia_0` -> `Ia.0`)
    if let Some(p) = ctx
        .port_to_iec
        .keys()
        .find(|k| port_to_pin_id_variant(k) == variant)
    {
        return Some(p.clone());
    }
    None
}

/// Formats a canonical board port ID as a Rust `PinId::<Variant>` enum variant name.
#[must_use]
pub(crate) fn port_to_pin_id_variant(port: &str) -> String {
    if let Some(rest) = port.strip_prefix("GPIO") {
        return format!("Gpio{rest}");
    }
    if let Some(rest) = port.strip_prefix("GP") {
        return format!("Gp{rest}");
    }
    port.replace(['.', '-', '/'], "_")
}

#[must_use]
pub(crate) fn is_known_port(port: &str, ctx: &BoardContext) -> bool {
    if is_esp32(ctx) {
        return ESP32_BIDIR_PINS.contains(&port) || ESP32_INPUT_ONLY_PINS.contains(&port);
    }
    if is_pico(ctx) {
        return PICO_GPIO_PINS.contains(&port);
    }
    if is_uno(ctx) {
        return UNO_DIGITAL_PINS.contains(&port) || UNO_ANALOG_PINS.contains(&port);
    }
    if !ctx.port_to_iec.is_empty() {
        return ctx.port_to_iec.contains_key(port);
    }
    true
}

#[must_use]
pub(crate) fn supports_digital_out(port: &str, ctx: &BoardContext) -> bool {
    if is_esp32(ctx) {
        return ESP32_BIDIR_PINS.contains(&port);
    }
    is_known_port(port, ctx)
}

#[must_use]
pub(crate) fn supports_pull(port: &str, is_pulldown: bool, ctx: &BoardContext) -> bool {
    if is_esp32(ctx) {
        return ESP32_BIDIR_PINS.contains(&port);
    }
    if is_uno(ctx) && is_pulldown {
        return false;
    }
    is_known_port(port, ctx)
}

#[must_use]
pub(crate) fn supports_analog_in(port: &str, ctx: &BoardContext) -> bool {
    if is_esp32(ctx) {
        return ESP32_ANALOG_PINS.contains(&port);
    }
    if is_pico(ctx) {
        return PICO_ANALOG_PINS.contains(&port);
    }
    if is_uno(ctx) {
        return UNO_ANALOG_PINS.contains(&port);
    }
    port.starts_with("IW")
}

#[must_use]
pub(crate) fn supports_pwm(port: &str, ctx: &BoardContext) -> bool {
    if is_esp32(ctx) {
        return ESP32_BIDIR_PINS.contains(&port);
    }
    if is_pico(ctx) {
        return PICO_GPIO_PINS.contains(&port);
    }
    if is_uno(ctx) {
        return UNO_PWM_PINS.contains(&port);
    }
    port.starts_with("Qa.") || port.starts_with("QW")
}

#[must_use]
pub(crate) fn default_analog_range(ctx: &BoardContext) -> ChannelRange {
    let high = if is_uno(ctx) {
        5.0
    } else if ctx.profile_id.starts_with("plc-") {
        10.0
    } else {
        3.3
    };
    ChannelRange {
        signal: SignalKind::Voltage,
        low: 0.0,
        high,
        live_zero: false,
        hardware_normalizes_live_zero: false,
    }
}

#[must_use]
pub(crate) fn default_adc_codec_id(ctx: &BoardContext) -> String {
    if let Some(c) = &ctx.default_adc_codec {
        return c.id.clone();
    }
    if is_esp32(ctx) {
        "esp32_adc1_12bit".to_owned()
    } else if is_pico(ctx) {
        "rp2040_adc_12bit".to_owned()
    } else {
        "uno_10bit".to_owned()
    }
}

#[must_use]
pub(crate) fn default_pwm_codec_id(ctx: &BoardContext) -> String {
    if ctx.codecs.contains_key("esp32_ledc_10bit") {
        "esp32_ledc_10bit".to_owned()
    } else if ctx.codecs.contains_key("mpy_pwm_u16") {
        "mpy_pwm_u16".to_owned()
    } else if ctx.codecs.contains_key("pwm_8bit") {
        "pwm_8bit".to_owned()
    } else {
        ctx.codecs
            .keys()
            .find(|k| k.contains("pwm"))
            .cloned()
            .unwrap_or_else(|| "pwm_8bit".to_owned())
    }
}

#[must_use]
pub(crate) fn resolve_codec(ctx: &BoardContext, codec_id: &str) -> Option<Codec> {
    ctx.codecs.get(codec_id).cloned()
}
