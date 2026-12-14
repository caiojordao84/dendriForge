//! Shared schema and typed values for physical instance parameters.

use dendri_ast::ComponentInstance;
use dendri_span::ErrorCode;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::LazyLock;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ParamKind {
    Enum,
    Real,
    Integer,
    Boolean,
    String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ParamSpec {
    #[serde(rename = "type")]
    pub kind: ParamKind,
    #[serde(default)]
    pub unit: Option<String>,
    #[serde(default)]
    pub min: Option<f64>,
    #[serde(default)]
    pub max: Option<f64>,
    #[serde(default)]
    pub options: Option<Vec<String>>,
    pub default: toml::Value,
}

#[derive(Debug, Clone, PartialEq)]
enum ParamValue {
    Real(f64),
    Integer(i64),
    Boolean(bool),
    Text(String),
}

#[derive(Debug)]
pub struct ParameterError {
    pub code: ErrorCode,
    pub message: String,
}

/// Values resolved once against the component profile, including declared defaults.
#[derive(Debug, Default)]
pub struct ComponentParameters(BTreeMap<String, ParamValue>);

impl ComponentParameters {
    pub fn real(&self, key: &str, fallback: f64) -> Result<f64, ParameterError> {
        match self.0.get(key) {
            Some(ParamValue::Real(value)) => Ok(*value),
            None => Ok(fallback),
            Some(_) => Err(type_error(
                key,
                "must have a real-valued profile declaration",
            )),
        }
    }

    pub fn boolean(&self, key: &str, fallback: bool) -> Result<bool, ParameterError> {
        match self.0.get(key) {
            Some(ParamValue::Boolean(value)) => Ok(*value),
            None => Ok(fallback),
            Some(_) => Err(type_error(key, "must have a boolean profile declaration")),
        }
    }
}

#[derive(Deserialize)]
struct ProfileParameters {
    #[serde(default)]
    params: BTreeMap<String, ParamSpec>,
}

macro_rules! reference_profiles {
    ($($id:literal),+ $(,)?) => {
        [$(($id, include_str!(concat!("../../../assets/components/", $id, "/profile.toml")))),+]
    };
}

type ParameterSchema = BTreeMap<String, ParamSpec>;

static REFERENCE: LazyLock<BTreeMap<&str, Result<ParameterSchema, toml::de::Error>>> =
    LazyLock::new(|| {
        reference_profiles!(
            "cmd-pushbutton-nc-stop",
            "cmd-pushbutton-no-start",
            "i2c-eeprom-24c32",
            "lcd-16x2",
            "led",
            "maker-tactile-4pin",
            "oled-128x64",
            "pneu-cylinder-da",
            "pneu-valve-5-2",
            "potentiometer",
            "resistor",
            "sensor-limit-switch",
            "sensor-pressure-4-20ma",
            "signal-pilot-lamp",
        )
        .into_iter()
        .map(|(id, text)| {
            (
                id,
                toml::from_str::<ProfileParameters>(text).map(|p| p.params),
            )
        })
        .collect()
    });

fn legacy_parameter(profile: &str, key: &str) -> Option<ParamSpec> {
    let (unit, min, default) = match (profile, key) {
        ("capacitor", "c_f") => ("F", f64::MIN_POSITIVE, 1e-6),
        ("inductor", "l_h") => ("H", f64::MIN_POSITIVE, 1e-3),
        ("inductor", "r_ser_ohm") => ("ohm", 0.0, 0.0),
        ("pneu-valve-5-2", "coil_r_ohm") => ("ohm", f64::MIN_POSITIVE, 576.0),
        ("sensor-pressure-4-20ma", "current_ma") => ("mA", 0.0, 4.0),
        ("sensor-limit-switch", "normally_closed") => {
            return Some(ParamSpec {
                kind: ParamKind::Boolean,
                unit: None,
                min: None,
                max: None,
                options: None,
                default: toml::Value::Boolean(false),
            });
        }
        _ => return None,
    };
    Some(ParamSpec {
        kind: ParamKind::Real,
        unit: Some(unit.to_owned()),
        min: Some(min),
        max: None,
        options: None,
        default: toml::Value::Float(default),
    })
}

fn alias(profile: &str, key: &str) -> Option<&'static str> {
    match (profile, key) {
        ("resistor", "resistance_ohm") => Some("r_ohm"),
        ("maker-tactile-4pin" | "cmd-pushbutton-no-start", "closed") => Some("pressed"),
        _ => None,
    }
}

/// Resolves declared profile parameters. When no live schema is supplied it uses the
/// bundled reference schemas and the historical parameters supported by the solver.
pub fn resolve_component_parameters(
    component: &ComponentInstance,
    schema: Option<&ParameterSchema>,
) -> Result<ComponentParameters, ParameterError> {
    let empty = BTreeMap::new();
    let profile = component.profile.as_str();
    let schema = match (schema, REFERENCE.get(profile)) {
        (Some(schema), _) | (None, Some(Ok(schema))) => schema,
        (None, Some(Err(_))) => {
            return Err(type_error(
                profile,
                "has an invalid reference parameter schema",
            ));
        }
        (None, None) => &empty,
    };
    let mut resolved = BTreeMap::new();
    for (key, spec) in schema {
        let current = component.params.get(key);
        let value = match current {
            Some(value) => parse_value(key, value, spec)?,
            None => parse_default(key, spec)?,
        };
        resolved.insert(key.clone(), value);
    }
    for (key, raw) in &component.params {
        if schema.contains_key(key) {
            continue;
        }
        if let Some(canonical) = alias(profile, key)
            && let Some(spec) = schema.get(canonical)
        {
            let value = parse_value(key, raw, spec)?;
            // Preserve v2 precedence when old projects use both spellings.
            if key == "closed" || !component.params.contains_key(canonical) {
                resolved.insert(canonical.to_owned(), value);
            }
        } else if let Some(spec) = legacy_parameter(profile, key) {
            resolved.insert(key.clone(), parse_value(key, raw, &spec)?);
        } else {
            return Err(ParameterError {
                code: ErrorCode::ErrUnknownField,
                message: format!("unknown parameter `{key}` on profile `{profile}`"),
            });
        }
    }
    Ok(ComponentParameters(resolved))
}

fn parse_default(key: &str, spec: &ParamSpec) -> Result<ParamValue, ParameterError> {
    let value = match (&spec.kind, &spec.default) {
        (ParamKind::Real, toml::Value::Float(value)) => value.to_string(),
        (ParamKind::Real | ParamKind::Integer, toml::Value::Integer(value)) => value.to_string(),
        (ParamKind::Boolean, toml::Value::Boolean(value)) => value.to_string(),
        (ParamKind::Enum | ParamKind::String, toml::Value::String(value)) => value.clone(),
        _ => return Err(type_error(key, "has a default of the wrong type")),
    };
    parse_value(key, &value, spec)
}

fn parse_value(key: &str, text: &str, spec: &ParamSpec) -> Result<ParamValue, ParameterError> {
    let validate_number = |number: f64| {
        let units = spec
            .unit
            .as_deref()
            .map_or_else(String::new, |unit| format!(" in {unit}"));
        if !number.is_finite() {
            return Err(type_error(key, &format!("must be finite{units}")));
        }
        if let Some(min) = spec.min
            && number < min
        {
            return Err(type_error(key, &format!("must be at least {min}{units}")));
        }
        if let Some(max) = spec.max
            && number > max
        {
            return Err(type_error(key, &format!("must be at most {max}{units}")));
        }
        Ok(())
    };
    match spec.kind {
        ParamKind::Real => {
            let number = text.parse::<f64>().map_err(|_| {
                let expected = spec.unit.as_deref().map_or_else(
                    || "must be a number".to_owned(),
                    |unit| format!("must be a number expressed in {unit}"),
                );
                type_error(key, &expected)
            })?;
            validate_number(number)?;
            Ok(ParamValue::Real(number))
        }
        ParamKind::Integer => {
            let number = text
                .parse::<i64>()
                .map_err(|_| type_error(key, "must be an integer"))?;
            validate_number(number as f64)?;
            Ok(ParamValue::Integer(number))
        }
        ParamKind::Boolean => text
            .parse()
            .map(ParamValue::Boolean)
            .map_err(|_| type_error(key, "must be true or false")),
        ParamKind::Enum => {
            if let Some(options) = &spec.options
                && options.iter().any(|option| option == text)
            {
                return Ok(ParamValue::Text(text.to_owned()));
            }
            Err(type_error(
                key,
                "must use an option declared by the component profile",
            ))
        }
        ParamKind::String => Ok(ParamValue::Text(text.to_owned())),
    }
}

fn type_error(key: &str, reason: &str) -> ParameterError {
    ParameterError {
        code: ErrorCode::ErrTypeMismatch,
        message: format!("parameter `{key}` {reason}"),
    }
}
