//! Versioned HMI layout stored with the project. Operator state lives in runtime.

use crate::{HardwareKind, Project};
use dendri_span::ErrorCode;
use serde::{Deserialize, Deserializer, Serialize};
use std::collections::BTreeSet;

const fn current_version() -> u32 {
    1
}

fn ignore_press_state<'de, D: Deserializer<'de>>(input: D) -> Result<bool, D::Error> {
    bool::deserialize(input).map(|_| false)
}

/// Live data source bound to an HMI widget.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(tag = "source", rename_all = "snake_case", deny_unknown_fields)]
pub enum HmiBinding {
    /// Digital, PWM, analog, or solved pin voltage on a board.
    BoardPin {
        board_id: String,
        pin: String,
        tag_label: String,
        read_voltage: bool,
    },
    /// Physical plant telemetry signal (e.g. cylinder stroke, tank level, chamber temperature).
    PhysicsSignal {
        component_id: String,
        signal: String,
    },
    /// Electrical power/energized readout for a circuit component instance.
    ComponentState { component_id: String },
    /// Project-wide SCADA alarm feed (used by `AlarmList`).
    SystemAlarms,
}

impl HmiBinding {
    #[must_use]
    pub fn display_label(&self) -> String {
        match self {
            Self::BoardPin {
                board_id,
                pin,
                tag_label,
                read_voltage,
            } => {
                let suffix = if *read_voltage { " (V)" } else { "" };
                if tag_label.is_empty() || tag_label == pin {
                    format!("{board_id}.{pin}{suffix}")
                } else {
                    format!("{board_id}.{pin} ({tag_label}){suffix}")
                }
            }
            Self::PhysicsSignal {
                component_id,
                signal,
            } => format!("{component_id}.{signal}"),
            Self::ComponentState { component_id } => format!("{component_id} (electrical)"),
            Self::SystemAlarms => "System Alarms & SPICE Faults".to_owned(),
        }
    }

    #[must_use]
    pub fn key(&self) -> String {
        match self {
            Self::BoardPin {
                board_id,
                pin,
                read_voltage,
                ..
            } => format!("pin:{board_id}:{pin}:{read_voltage}"),
            Self::PhysicsSignal {
                component_id,
                signal,
            } => format!("phys:{component_id}:{signal}"),
            Self::ComponentState { component_id } => format!("comp:{component_id}"),
            Self::SystemAlarms => "alarms:system".to_owned(),
        }
    }

    /// Returns the reason a widget cannot use this binding in the current project.
    #[must_use]
    pub fn issue_for(&self, project: &Project, kind: &HmiWidgetKind) -> Option<String> {
        let button = matches!(kind, HmiWidgetKind::OperatorButton { .. });
        let slider = matches!(kind, HmiWidgetKind::SetpointSlider { .. });
        let alarms = matches!(kind, HmiWidgetKind::AlarmList);
        match self {
            Self::BoardPin {
                board_id,
                pin,
                read_voltage,
                ..
            } => {
                let Some(board) = project.boards.iter().find(|board| &board.id == board_id) else {
                    return Some(format!("Board `{board_id}` was not found"));
                };
                let Some(tag) = board.program.hardware.iter().find(|tag| &tag.pin == pin) else {
                    return Some(format!("I/O tag `{board_id}.{pin}` was not found"));
                };
                if button
                    && (*read_voltage
                        || !matches!(
                            tag.kind,
                            HardwareKind::DigitalIn | HardwareKind::DigitalBidirectional
                        ))
                {
                    return Some("A button needs a digital input".to_owned());
                }
                if slider && (*read_voltage || tag.kind != HardwareKind::AnalogIn) {
                    return Some("A setpoint needs an analog input".to_owned());
                }
                if alarms {
                    return Some("The alarm list needs the system alarm feed".to_owned());
                }
                None
            }
            Self::PhysicsSignal {
                component_id,
                signal,
            } => {
                let Some(component) = project
                    .components
                    .iter()
                    .find(|component| &component.id == component_id)
                else {
                    return Some(format!("Component `{component_id}` was not found"));
                };
                let (canonical, _) = physics_signal(signal);
                let available: &[&str] = match component.profile.as_str() {
                    "fluid-tank" => &["height_m", "level_norm"],
                    "thermal-chamber" => &["temperature_c", "power_w"],
                    "pneu-cylinder-da" => &["position_mm", "stroke_norm"],
                    "pneu-valve-5-2" => &["spool_pos"],
                    _ => &[],
                };
                if !available.contains(&canonical) {
                    return Some(format!("Signal `{component_id}.{signal}` was not found"));
                }
                (button || slider || alarms)
                    .then(|| "This widget needs an I/O input or the system alarm feed".to_owned())
            }
            Self::ComponentState { component_id } => {
                if !project
                    .components
                    .iter()
                    .any(|component| &component.id == component_id)
                {
                    return Some(format!("Component `{component_id}` was not found"));
                }
                (button || slider || alarms)
                    .then(|| "This widget needs an I/O input or the system alarm feed".to_owned())
            }
            Self::SystemAlarms => {
                (button || slider).then(|| "This widget needs an I/O input".to_owned())
            }
        }
    }
}

/// Resolves signals used by older dashboards to the current telemetry keys and scale.
#[must_use]
pub fn physics_signal(signal: &str) -> (&str, f64) {
    match signal {
        "level_pct" => ("level_norm", 100.0),
        "temp_c" => ("temperature_c", 1.0),
        "stroke_mm" => ("position_mm", 1.0),
        _ => (signal, 1.0),
    }
}

/// All 7 supported HMI / SCADA / IoT widget families.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum HmiWidgetKind {
    Gauge {
        min: f64,
        max: f64,
        warn_high: Option<f64>,
        alarm_high: Option<f64>,
        unit: String,
    },
    NumericDisplay {
        unit: String,
        decimals: u8,
        alarm_low: Option<f64>,
        alarm_high: Option<f64>,
    },
    PilotLamp {
        on_label: String,
        off_label: String,
    },
    OperatorButton {
        momentary: bool,
        active_low: bool,
        // Accept this field in legacy exports. A loaded button always starts released.
        #[serde(
            default,
            rename = "pressed",
            deserialize_with = "ignore_press_state",
            skip_serializing
        )]
        legacy_pressed: bool,
    },
    SetpointSlider {
        min: f64,
        max: f64,
        unit: String,
        #[serde(default)]
        value: f64,
    },
    TrendChart {
        min: f64,
        max: f64,
        unit: String,
    },
    AlarmList,
}

/// One configured widget on an HMI dashboard.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HmiWidget {
    pub id: String,
    pub title: String,
    pub binding: HmiBinding,
    pub kind: HmiWidgetKind,
}

/// Serializable HMI dashboard configuration.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HmiDashboard {
    #[serde(default = "current_version")]
    pub version: u32,
    pub title: String,
    pub widgets: Vec<HmiWidget>,
}

impl Default for HmiDashboard {
    fn default() -> Self {
        Self {
            version: current_version(),
            title: "Plant Overview".to_owned(),
            widgets: Vec::new(),
        }
    }
}

/// A malformed layout, distinct from an editable binding whose target is missing.
#[derive(Debug, thiserror::Error)]
#[error("{message}")]
pub struct HmiLayoutError {
    pub code: ErrorCode,
    pub message: String,
}

impl HmiDashboard {
    pub fn validate(&self) -> Result<(), HmiLayoutError> {
        if self.version != current_version() {
            return Err(HmiLayoutError {
                code: ErrorCode::ErrUnsupportedVersion,
                message: format!("unsupported HMI dashboard version `{}`", self.version),
            });
        }
        let mut ids = BTreeSet::new();
        for widget in &self.widgets {
            if widget.id.trim().is_empty() || !ids.insert(&widget.id) {
                return Err(HmiLayoutError {
                    code: ErrorCode::ErrDuplicateId,
                    message: format!("HMI widget ID `{}` must be nonempty and unique", widget.id),
                });
            }
            let range = |min: f64, max: f64| min <= max && (max - min).is_finite();
            let optional = |value: Option<f64>| value.is_none_or(f64::is_finite);
            let valid = match &widget.kind {
                HmiWidgetKind::Gauge {
                    min,
                    max,
                    warn_high,
                    alarm_high,
                    ..
                } => range(*min, *max) && optional(*warn_high) && optional(*alarm_high),
                HmiWidgetKind::NumericDisplay {
                    alarm_low,
                    alarm_high,
                    ..
                } => optional(*alarm_low) && optional(*alarm_high),
                HmiWidgetKind::SetpointSlider {
                    min, max, value, ..
                } => range(*min, *max) && value.is_finite(),
                HmiWidgetKind::TrendChart { min, max, .. } => range(*min, *max),
                HmiWidgetKind::PilotLamp { .. }
                | HmiWidgetKind::OperatorButton { .. }
                | HmiWidgetKind::AlarmList => true,
            };
            if !valid {
                return Err(HmiLayoutError {
                    code: ErrorCode::ErrTypeMismatch,
                    message: format!("HMI widget `{}` has invalid bounds or values", widget.id),
                });
            }
        }
        Ok(())
    }
}
