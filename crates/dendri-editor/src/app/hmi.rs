//! Unified HMI / SCADA / IoT Builder & Live Runtime App (`05-ide-and-roadmap.md` §2 Wave C, Phase 9).
//!
//! Binds industrial dashboard widgets directly to live `SimSnapshot` and
//! `ElectricalTelemetry` data across any board or physical plant component,
//! and sends live operator actuations (momentary/toggle push-buttons and
//! analog setpoints) back to the simulation kernel.
//!
//! Every visual color is sourced strictly from [`ThemePalette`] via [`crate::theme`].

use super::DendriEditorApp;
use super::live::ElectricalTelemetry;
use crate::session::format_virtual_time;
use crate::theme::{self, MIN_TARGET_PX, RADIUS_SM};
use dendri_ast::{
    ASL_ANALOG_FULL_SCALE, HardwareKind, Project,
    hmi::{HmiBinding, HmiDashboard, HmiWidget, HmiWidgetKind, physics_signal},
};
use dendri_sim_kernel::SimSnapshot;
use dendri_theme::{Color, ThemePalette};
use egui::{CornerRadius, Pos2, Rect, Sense, Stroke, Vec2};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::f32::consts::PI;
use std::sync::Arc;

const TREND_CAPACITY: usize = 120;

/// Operating mode of the HMI workstation app.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum HmiMode {
    #[default]
    Runtime,
    Builder,
}

impl HmiMode {
    const fn label(self) -> &'static str {
        match self {
            Self::Runtime => "Runtime",
            Self::Builder => "Builder",
        }
    }
}

#[must_use]
const fn widget_kind_label(kind: &HmiWidgetKind) -> &'static str {
    match kind {
        HmiWidgetKind::Gauge { .. } => "Gauge",
        HmiWidgetKind::NumericDisplay { .. } => "Numeric",
        HmiWidgetKind::PilotLamp { .. } => "Pilot Lamp",
        HmiWidgetKind::OperatorButton { .. } => "Button",
        HmiWidgetKind::SetpointSlider { .. } => "Setpoint",
        HmiWidgetKind::TrendChart { .. } => "Trend Chart",
        HmiWidgetKind::AlarmList => "Alarm List",
    }
}
/// Selectable template kind for adding widgets in Builder mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WidgetPaletteKind {
    Gauge,
    NumericDisplay,
    PilotLamp,
    OperatorButton,
    SetpointSlider,
    TrendChart,
    AlarmList,
}

impl WidgetPaletteKind {
    const ALL: [Self; 7] = [
        Self::Gauge,
        Self::NumericDisplay,
        Self::PilotLamp,
        Self::OperatorButton,
        Self::SetpointSlider,
        Self::TrendChart,
        Self::AlarmList,
    ];

    const fn label(self) -> &'static str {
        match self {
            Self::Gauge => "Gauge",
            Self::NumericDisplay => "Numeric",
            Self::PilotLamp => "Pilot Lamp",
            Self::OperatorButton => "Button",
            Self::SetpointSlider => "Setpoint",
            Self::TrendChart => "Trend",
            Self::AlarmList => "Alarms",
        }
    }
    fn widget_template(self, binding: &HmiBinding) -> (String, HmiWidgetKind) {
        let base_title = binding.display_label();
        match self {
            WidgetPaletteKind::Gauge => (
                format!("{base_title} Gauge"),
                HmiWidgetKind::Gauge {
                    min: 0.0,
                    max: 100.0,
                    warn_high: Some(75.0),
                    alarm_high: Some(90.0),
                    unit: "%".to_owned(),
                },
            ),
            WidgetPaletteKind::NumericDisplay => (
                format!("{base_title} Readout"),
                HmiWidgetKind::NumericDisplay {
                    unit: "V".to_owned(),
                    decimals: 2,
                    alarm_low: None,
                    alarm_high: Some(5.25),
                },
            ),
            WidgetPaletteKind::PilotLamp => (
                format!("{base_title} Lamp"),
                HmiWidgetKind::PilotLamp {
                    on_label: "ON".to_owned(),
                    off_label: "OFF".to_owned(),
                },
            ),
            WidgetPaletteKind::OperatorButton => (
                format!("{base_title} Cmd"),
                HmiWidgetKind::OperatorButton {
                    momentary: true,
                    active_low: false,
                    legacy_pressed: false,
                },
            ),
            WidgetPaletteKind::SetpointSlider => (
                format!("{base_title} Setpoint"),
                HmiWidgetKind::SetpointSlider {
                    min: 0.0,
                    max: 100.0,
                    unit: "%".to_owned(),
                    value: 50.0,
                },
            ),
            WidgetPaletteKind::TrendChart => (
                format!("{base_title} Trend"),
                HmiWidgetKind::TrendChart {
                    min: 0.0,
                    max: 100.0,
                    unit: "%".to_owned(),
                },
            ),
            WidgetPaletteKind::AlarmList => {
                ("Alarms & Faults".to_owned(), HmiWidgetKind::AlarmList)
            }
        }
    }
}

/// Severity of a live SCADA alarm.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum AlarmSeverity {
    Warning,
    Alarm,
    Fault,
}

impl AlarmSeverity {
    const fn label(self) -> &'static str {
        match self {
            Self::Warning => "WARN",
            Self::Alarm => "ALARM",
            Self::Fault => "FAULT",
        }
    }
}

/// Live alarm lifecycle entry tracked by the HMI runtime.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct AlarmEntry {
    pub(super) key: String,
    pub(super) source: String,
    pub(super) message: String,
    pub(super) severity: AlarmSeverity,
    pub(super) active: bool,
    pub(super) acknowledged: bool,
    pub(super) raised_us: u64,
}

/// Live operator actuation command queued by HMI widgets for `LiveSim`.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum HmiActuation {
    SetDigital {
        board_id: String,
        pin: String,
        high: bool,
    },
    ClearDigital {
        board_id: String,
        pin: String,
    },
    SetAnalog {
        board_id: String,
        pin: String,
        normalized: f64,
    },
}

/// Discovered live sample for one bound tag.
#[derive(Debug, Clone, Copy, Default)]
struct SampledValue {
    numeric: f64,
    digital: bool,
    valid: bool,
}

/// Stateful Unified HMI / SCADA / IoT Builder workstation app.
pub(super) struct HmiApp {
    dashboard: HmiDashboard,
    mode: HmiMode,
    bound_document: u64,
    bound_generation: u64,
    bound_custom: bool,
    available_bindings: Vec<HmiBinding>,
    binding_issues: BTreeMap<String, String>,
    selected_widget: Option<usize>,
    add_kind: WidgetPaletteKind,
    add_binding_idx: usize,
    snapshot: Option<Arc<SimSnapshot>>,
    telemetry: Option<Arc<ElectricalTelemetry>>,
    trends: BTreeMap<String, VecDeque<(u64, f64)>>,
    alarms: BTreeMap<String, AlarmEntry>,
    pressed_buttons: BTreeSet<String>,
    setpoint_values: BTreeMap<String, f64>,
    next_widget_seq: u32,
    pending_actuations: Vec<HmiActuation>,
    toml_draft: String,
    toml_status: Option<String>,
}

impl HmiApp {
    #[must_use]
    pub(super) fn new() -> Self {
        Self {
            dashboard: HmiDashboard::default(),
            mode: HmiMode::Runtime,
            bound_document: u64::MAX,
            bound_generation: u64::MAX,
            bound_custom: false,
            available_bindings: Vec::new(),
            binding_issues: BTreeMap::new(),
            selected_widget: None,
            add_kind: WidgetPaletteKind::Gauge,
            add_binding_idx: 0,
            snapshot: None,
            telemetry: None,
            trends: BTreeMap::new(),
            alarms: BTreeMap::new(),
            pressed_buttons: BTreeSet::new(),
            setpoint_values: BTreeMap::new(),
            next_widget_seq: 1,
            pending_actuations: Vec::new(),
            toml_draft: String::new(),
            toml_status: None,
        }
    }

    pub(super) fn sync_project(
        &mut self,
        document: u64,
        generation: u64,
        project: Option<&Project>,
    ) {
        if self.bound_document == document && self.bound_generation == generation {
            return;
        }
        let document_changed = self.bound_document != document;
        self.bound_document = document;
        self.bound_generation = generation;
        if document_changed {
            self.clear_live();
            self.selected_widget = None;
            self.toml_draft.clear();
            self.toml_status = None;
        }
        let bindings = project.map(discover_bindings).unwrap_or_default();
        let bindings_changed = bindings != self.available_bindings;
        self.available_bindings = bindings;
        if document_changed || bindings_changed {
            self.add_binding_idx = 0;
        }
        let previous = self.dashboard.clone();
        if let Some(saved) = project.and_then(|project| project.hmi.as_deref()) {
            if &self.dashboard != saved {
                let selected_id = self
                    .selected_widget
                    .and_then(|index| self.dashboard.widgets.get(index).map(|widget| &widget.id));
                self.selected_widget = selected_id
                    .and_then(|id| saved.widgets.iter().position(|widget| &widget.id == id));
                self.dashboard = saved.clone();
            }
            self.bound_custom = true;
        } else if document_changed
            || self.bound_custom
            || bindings_changed
            || project.is_some_and(|project| {
                self.dashboard.title != format!("{} — HMI", project.meta.name)
            })
        {
            self.auto_build_from_project(project);
            self.bound_custom = false;
        }
        self.refresh_binding_issues(project);
        self.reconcile_controls(&previous);
    }

    fn refresh_binding_issues(&mut self, project: Option<&Project>) {
        self.binding_issues.clear();
        if let Some(project) = project {
            self.binding_issues
                .extend(self.dashboard.widgets.iter().filter_map(|widget| {
                    widget
                        .binding
                        .issue_for(project, &widget.kind)
                        .map(|issue| (widget.id.clone(), issue))
                }));
        }
    }

    fn reconcile_controls(&mut self, previous: &HmiDashboard) {
        let current = &self.dashboard.widgets;
        let issues = &self.binding_issues;
        self.pressed_buttons.retain(|id| {
            let Some(old) = previous.widgets.iter().find(|widget| &widget.id == id) else {
                return false;
            };
            if !issues.contains_key(id)
                && current.iter().any(|widget| {
                    widget.id == *id
                        && widget.binding.key() == old.binding.key()
                        && widget.kind == old.kind
                })
            {
                return true;
            }
            if let HmiBinding::BoardPin { board_id, pin, .. } = &old.binding {
                self.pending_actuations.push(HmiActuation::ClearDigital {
                    board_id: board_id.clone(),
                    pin: pin.clone(),
                });
            }
            false
        });
        self.setpoint_values.retain(|id, _| {
            !issues.contains_key(id)
                && current.iter().any(|widget| {
                    widget.id == *id
                        && matches!(widget.kind, HmiWidgetKind::SetpointSlider { .. })
                        && previous
                            .widgets
                            .iter()
                            .any(|old| old.id == *id && widget.binding.key() == old.binding.key())
                })
        });
    }

    /// Auto-generates a ready-to-run HMI dashboard from the project's boards, I/O tags,
    /// and physical plant components.
    pub(super) fn auto_build_from_project(&mut self, project: Option<&Project>) {
        self.dashboard.widgets.clear();
        self.selected_widget = None;
        self.next_widget_seq = 1;
        let Some(project) = project else {
            self.dashboard.title = "Plant Overview".to_owned();
            return;
        };
        self.dashboard.title = format!("{} — HMI", project.meta.name);

        let mut added_trend = false;
        let mut added_gauge = false;

        for board in &project.boards {
            for hw in &board.program.hardware {
                let binding = HmiBinding::BoardPin {
                    board_id: board.id.clone(),
                    pin: hw.pin.clone(),
                    tag_label: hw.label.clone(),
                    read_voltage: false,
                };
                match hw.kind {
                    HardwareKind::DigitalOut | HardwareKind::DigitalBidirectional => {
                        self.push_widget(
                            format!("{} ({})", hw.label, hw.pin),
                            binding,
                            HmiWidgetKind::PilotLamp {
                                on_label: "ON".to_owned(),
                                off_label: "OFF".to_owned(),
                            },
                        );
                    }
                    HardwareKind::DigitalIn => {
                        self.push_widget(
                            format!("{} ({})", hw.label, hw.pin),
                            binding,
                            HmiWidgetKind::OperatorButton {
                                momentary: true,
                                active_low: matches!(hw.pull, dendri_ast::PullMode::PullUp),
                                legacy_pressed: false,
                            },
                        );
                    }
                    HardwareKind::AnalogIn => {
                        self.push_widget(
                            format!("{} Setpoint", hw.label),
                            binding.clone(),
                            HmiWidgetKind::SetpointSlider {
                                min: 0.0,
                                max: 100.0,
                                unit: "%".to_owned(),
                                value: 50.0,
                            },
                        );
                        if !added_gauge {
                            self.push_widget(
                                format!("{} Level", hw.label),
                                binding.clone(),
                                HmiWidgetKind::Gauge {
                                    min: 0.0,
                                    max: 100.0,
                                    warn_high: Some(75.0),
                                    alarm_high: Some(90.0),
                                    unit: "%".to_owned(),
                                },
                            );
                            added_gauge = true;
                        }
                        if !added_trend {
                            self.push_widget(
                                format!("{} Trend", hw.label),
                                binding,
                                HmiWidgetKind::TrendChart {
                                    min: 0.0,
                                    max: 100.0,
                                    unit: "%".to_owned(),
                                },
                            );
                            added_trend = true;
                        }
                    }
                    HardwareKind::PwmOut | HardwareKind::AnalogOut => {
                        self.push_widget(
                            format!("{} Output", hw.label),
                            binding.clone(),
                            HmiWidgetKind::Gauge {
                                min: 0.0,
                                max: 100.0,
                                warn_high: Some(80.0),
                                alarm_high: Some(95.0),
                                unit: "%".to_owned(),
                            },
                        );
                        added_gauge = true;
                        if !added_trend {
                            self.push_widget(
                                format!("{} Duty Trend", hw.label),
                                binding,
                                HmiWidgetKind::TrendChart {
                                    min: 0.0,
                                    max: 100.0,
                                    unit: "%".to_owned(),
                                },
                            );
                            added_trend = true;
                        }
                    }
                    HardwareKind::BusPin => {}
                }
            }
        }

        // Bind physical plant components if present.
        for comp in &project.components {
            match comp.profile.as_str() {
                "fluid-tank" => {
                    let bind = HmiBinding::PhysicsSignal {
                        component_id: comp.id.clone(),
                        signal: "level_pct".to_owned(),
                    };
                    self.push_widget(
                        format!("{} Level", comp.id),
                        bind.clone(),
                        HmiWidgetKind::Gauge {
                            min: 0.0,
                            max: 100.0,
                            warn_high: Some(80.0),
                            alarm_high: Some(92.0),
                            unit: "%".to_owned(),
                        },
                    );
                    added_gauge = true;
                    if !added_trend {
                        self.push_widget(
                            format!("{} Level Trend", comp.id),
                            bind,
                            HmiWidgetKind::TrendChart {
                                min: 0.0,
                                max: 100.0,
                                unit: "%".to_owned(),
                            },
                        );
                        added_trend = true;
                    }
                }
                "thermal-chamber" => {
                    let bind = HmiBinding::PhysicsSignal {
                        component_id: comp.id.clone(),
                        signal: "temp_c".to_owned(),
                    };
                    self.push_widget(
                        format!("{} Temp", comp.id),
                        bind.clone(),
                        HmiWidgetKind::NumericDisplay {
                            unit: "°C".to_owned(),
                            decimals: 1,
                            alarm_low: Some(5.0),
                            alarm_high: Some(85.0),
                        },
                    );
                    if !added_trend {
                        self.push_widget(
                            format!("{} Temp Trend", comp.id),
                            bind,
                            HmiWidgetKind::TrendChart {
                                min: 0.0,
                                max: 120.0,
                                unit: "°C".to_owned(),
                            },
                        );
                        added_trend = true;
                    }
                }
                "pneu-cylinder-da" => {
                    self.push_widget(
                        format!("{} Stroke", comp.id),
                        HmiBinding::PhysicsSignal {
                            component_id: comp.id.clone(),
                            signal: "stroke_mm".to_owned(),
                        },
                        HmiWidgetKind::NumericDisplay {
                            unit: "mm".to_owned(),
                            decimals: 1,
                            alarm_low: None,
                            alarm_high: None,
                        },
                    );
                }
                _ => {}
            }
        }

        // If a simple digital project had no analog/physics signals, add a solved pin-voltage
        // NumericDisplay + Trend on the first output pin so operators see real SPICE telemetry!
        if !added_gauge
            && let Some(first_board) = project.boards.first()
            && let Some(first_hw) = first_board
                .program
                .hardware
                .iter()
                .find(|hw| matches!(hw.kind, HardwareKind::DigitalOut))
                .or_else(|| first_board.program.hardware.first())
        {
            let v_bind = HmiBinding::BoardPin {
                board_id: first_board.id.clone(),
                pin: first_hw.pin.clone(),
                tag_label: first_hw.label.clone(),
                read_voltage: true,
            };
            self.push_widget(
                format!("{} Voltage", first_hw.label),
                v_bind.clone(),
                HmiWidgetKind::NumericDisplay {
                    unit: "V".to_owned(),
                    decimals: 2,
                    alarm_low: None,
                    alarm_high: Some(5.25),
                },
            );
            if !added_trend {
                self.push_widget(
                    format!("{} Voltage Trend", first_hw.label),
                    v_bind,
                    HmiWidgetKind::TrendChart {
                        min: 0.0,
                        max: 6.0,
                        unit: "V".to_owned(),
                    },
                );
            }
        }

        // Always include the live SCADA Alarm & Fault List.
        self.push_widget(
            "Alarms & Electrical Faults".to_owned(),
            HmiBinding::SystemAlarms,
            HmiWidgetKind::AlarmList,
        );
    }

    pub(super) fn publish_snapshot(&mut self, snapshot: Arc<SimSnapshot>) {
        let now_us = snapshot.time_us;
        self.snapshot = Some(snapshot);
        self.sample_live_state(now_us);
    }

    pub(super) fn publish_telemetry(&mut self, telemetry: Arc<ElectricalTelemetry>) {
        let now_us = self.snapshot.as_ref().map(|s| s.time_us).unwrap_or(0);
        self.telemetry = Some(telemetry);
        self.sample_live_state(now_us);
    }

    pub(super) fn clear_live(&mut self) {
        self.snapshot = None;
        self.telemetry = None;
        self.trends.clear();
        self.alarms.clear();
        self.pending_actuations.clear();
        self.pressed_buttons.clear();
        self.setpoint_values.clear();
    }

    #[must_use]
    pub(super) fn take_actuations(&mut self) -> Vec<HmiActuation> {
        std::mem::take(&mut self.pending_actuations)
    }

    #[must_use]
    pub(super) fn status_parts(&self) -> (u32, &'static str, u32) {
        let widgets = u32::try_from(self.dashboard.widgets.len()).unwrap_or(u32::MAX);
        let active_alarms = u32::try_from(self.active_alarm_count()).unwrap_or(u32::MAX);
        (widgets, self.mode.label(), active_alarms)
    }

    #[must_use]
    pub(super) fn active_alarm_count(&self) -> usize {
        self.alarms.values().filter(|alarm| alarm.active).count()
    }

    #[must_use]
    pub(super) fn unacknowledged_alarm_count(&self) -> usize {
        self.alarms
            .values()
            .filter(|alarm| alarm.active && !alarm.acknowledged)
            .count()
    }

    pub(super) fn acknowledge_alarm(&mut self, key: &str) {
        if let Some(entry) = self.alarms.get_mut(key) {
            entry.acknowledged = true;
        }
    }

    pub(super) fn acknowledge_all(&mut self) {
        for entry in self.alarms.values_mut() {
            entry.acknowledged = true;
        }
    }

    /// Exports the current dashboard configuration as deterministic TOML.
    pub(super) fn to_toml_string(&self) -> Result<String, toml::ser::Error> {
        toml::to_string_pretty(&self.dashboard)
    }

    /// Loads a dashboard configuration from TOML.
    pub(super) fn load_toml_str(&mut self, src: &str) -> Result<(), String> {
        let parsed: HmiDashboard = toml::from_str(src).map_err(|error| error.to_string())?;
        parsed.validate().map_err(|error| error.to_string())?;
        self.dashboard = parsed;
        self.selected_widget = None;
        Ok(())
    }

    fn push_widget(&mut self, title: String, binding: HmiBinding, kind: HmiWidgetKind) {
        let Some((seq, id)) = (self.next_widget_seq..=u32::MAX)
            .map(|seq| (seq, format!("w_{seq}")))
            .find(|(_, id)| self.dashboard.widgets.iter().all(|widget| &widget.id != id))
        else {
            return;
        };
        self.next_widget_seq = seq.saturating_add(1);
        self.dashboard.widgets.push(HmiWidget {
            id,
            title,
            binding,
            kind,
        });
    }

    fn add_widget_from_builder(&mut self, binding: HmiBinding) {
        let (title, kind) = self.add_kind.widget_template(&binding);
        self.push_widget(title, binding, kind);
        self.selected_widget = self.dashboard.widgets.len().checked_sub(1);
    }

    fn remove_widget(&mut self, index: usize) {
        if index < self.dashboard.widgets.len() {
            self.dashboard.widgets.remove(index);
            if self.selected_widget == Some(index) {
                self.selected_widget = None;
            } else if let Some(sel) = self.selected_widget
                && sel > index
            {
                self.selected_widget = Some(sel.saturating_sub(1));
            }
        }
    }

    fn move_widget(&mut self, index: usize, delta: isize) {
        let len = self.dashboard.widgets.len();
        if index >= len {
            return;
        }
        let target = if delta < 0 {
            index.checked_sub(delta.unsigned_abs())
        } else {
            index.checked_add(delta.unsigned_abs()).filter(|t| *t < len)
        };
        if let Some(target) = target {
            self.dashboard.widgets.swap(index, target);
            if self.selected_widget == Some(index) {
                self.selected_widget = Some(target);
            } else if self.selected_widget == Some(target) {
                self.selected_widget = Some(index);
            }
        }
    }

    fn sample_binding(&self, binding: &HmiBinding) -> SampledValue {
        match binding {
            HmiBinding::BoardPin {
                board_id,
                pin,
                read_voltage,
                ..
            } => {
                if *read_voltage
                    && let Some(tel) = &self.telemetry
                    && let Some(&v) = tel.pin_voltages.get(&format!("{board_id}.{pin}"))
                {
                    return SampledValue {
                        numeric: v,
                        digital: v >= 2.0,
                        valid: true,
                    };
                }
                if let Some(snap) = &self.snapshot
                    && let Some(board) = snap.boards.get(board_id)
                {
                    if let Some(&pwm) = board.pwm_outputs.get(pin) {
                        let pct = (f64::from(pwm) / (ASL_ANALOG_FULL_SCALE as f64)) * 100.0;
                        return SampledValue {
                            numeric: pct,
                            digital: pwm > 0,
                            valid: true,
                        };
                    }
                    if let Some(&analog) = board.analog_outputs.get(pin) {
                        let pct = (f64::from(analog) / (ASL_ANALOG_FULL_SCALE as f64)) * 100.0;
                        return SampledValue {
                            numeric: pct,
                            digital: analog > 0,
                            valid: true,
                        };
                    }
                    if let Some(&high) = board.digital_outputs.get(pin) {
                        return SampledValue {
                            numeric: if high { 100.0 } else { 0.0 },
                            digital: high,
                            valid: true,
                        };
                    }
                    if let Some(&high) = board.digital_inputs.get(pin) {
                        return SampledValue {
                            numeric: if high { 100.0 } else { 0.0 },
                            digital: high,
                            valid: true,
                        };
                    }
                }
                if let Some(tel) = &self.telemetry
                    && let Some(&v) = tel.pin_voltages.get(&format!("{board_id}.{pin}"))
                {
                    return SampledValue {
                        numeric: v,
                        digital: v >= 2.0,
                        valid: true,
                    };
                }
                SampledValue::default()
            }
            HmiBinding::PhysicsSignal {
                component_id,
                signal,
            } => {
                let (signal, scale) = physics_signal(signal);
                if let Some(tel) = &self.telemetry
                    && let Some(signals) = tel.physics.get(component_id)
                    && let Some(&value) = signals.get(signal)
                {
                    let val = value * scale;
                    return SampledValue {
                        numeric: val,
                        digital: val > 0.5,
                        valid: true,
                    };
                }
                SampledValue::default()
            }
            HmiBinding::ComponentState { component_id } => {
                if let Some(tel) = &self.telemetry
                    && let Some(comp) = tel.components.get(component_id)
                {
                    return SampledValue {
                        numeric: comp.power_mw,
                        digital: comp.energized,
                        valid: true,
                    };
                }
                SampledValue::default()
            }
            HmiBinding::SystemAlarms => SampledValue {
                numeric: self.active_alarm_count() as f64,
                digital: self.active_alarm_count() > 0,
                valid: true,
            },
        }
    }

    fn sample_live_state(&mut self, now_us: u64) {
        // 1. Mark all previously active alarms inactive; active conditions below re-assert them.
        for alarm in self.alarms.values_mut() {
            alarm.active = false;
        }

        // 2. Sample widgets for trend buffers & threshold alarms.
        let mut trend_updates: Vec<(String, f64)> = Vec::new();
        let mut triggered_alarms: Vec<(String, String, String, AlarmSeverity)> = Vec::new();

        for widget in &self.dashboard.widgets {
            if self.binding_issues.contains_key(&widget.id) {
                continue;
            }
            let sample = self.sample_binding(&widget.binding);
            match &widget.kind {
                HmiWidgetKind::TrendChart { .. } if sample.valid => {
                    trend_updates.push((widget.binding.key(), sample.numeric));
                }
                HmiWidgetKind::Gauge {
                    warn_high,
                    alarm_high,
                    unit,
                    ..
                } if sample.valid => {
                    if let Some(hi) = alarm_high
                        && sample.numeric >= *hi
                    {
                        triggered_alarms.push((
                            format!("hi:{}", widget.id),
                            widget.title.clone(),
                            format!("{:.2} {unit} >= HIGH ALARM ({hi:.2})", sample.numeric),
                            AlarmSeverity::Alarm,
                        ));
                    } else if let Some(warn) = warn_high
                        && sample.numeric >= *warn
                    {
                        triggered_alarms.push((
                            format!("warn:{}", widget.id),
                            widget.title.clone(),
                            format!("{:.2} {unit} >= WARNING ({warn:.2})", sample.numeric),
                            AlarmSeverity::Warning,
                        ));
                    }
                }
                HmiWidgetKind::NumericDisplay {
                    unit,
                    alarm_low,
                    alarm_high,
                    ..
                } if sample.valid => {
                    if let Some(hi) = alarm_high
                        && sample.numeric >= *hi
                    {
                        triggered_alarms.push((
                            format!("hi:{}", widget.id),
                            widget.title.clone(),
                            format!("{:.2} {unit} >= HIGH LIMIT ({hi:.2})", sample.numeric),
                            AlarmSeverity::Alarm,
                        ));
                    } else if let Some(lo) = alarm_low
                        && sample.numeric <= *lo
                    {
                        triggered_alarms.push((
                            format!("lo:{}", widget.id),
                            widget.title.clone(),
                            format!("{:.2} {unit} <= LOW LIMIT ({lo:.2})", sample.numeric),
                            AlarmSeverity::Alarm,
                        ));
                    }
                }
                HmiWidgetKind::Gauge { .. }
                | HmiWidgetKind::NumericDisplay { .. }
                | HmiWidgetKind::PilotLamp { .. }
                | HmiWidgetKind::OperatorButton { .. }
                | HmiWidgetKind::SetpointSlider { .. }
                | HmiWidgetKind::TrendChart { .. }
                | HmiWidgetKind::AlarmList => {}
            }
        }

        // 3. Ingest SPICE electrical faults and burned components.
        if let Some(tel) = &self.telemetry {
            for (idx, fault) in tel.faults.iter().enumerate() {
                triggered_alarms.push((
                    format!("spice:{idx}:{fault}"),
                    "SPICE Solver".to_owned(),
                    fault.clone(),
                    AlarmSeverity::Fault,
                ));
            }
            for (comp_id, state) in &tel.components {
                if state.burned {
                    triggered_alarms.push((
                        format!("burn:{comp_id}"),
                        comp_id.clone(),
                        format!(
                            "Component burned ({:.1} mA / {:.1} mW)",
                            state.current_ma, state.power_mw
                        ),
                        AlarmSeverity::Fault,
                    ));
                }
            }
        }

        for (key, value) in trend_updates {
            let buf = self.trends.entry(key).or_default();
            if buf.back().is_none_or(|&(last_t, _)| last_t != now_us) {
                buf.push_back((now_us, value));
                while buf.len() > TREND_CAPACITY {
                    let _ = buf.pop_front();
                }
            } else if let Some(last) = buf.back_mut() {
                last.1 = value;
            }
        }

        for (key, source, message, severity) in triggered_alarms {
            if let Some(existing) = self.alarms.get_mut(&key) {
                if !existing.active {
                    existing.acknowledged = false;
                    existing.raised_us = now_us;
                }
                existing.active = true;
                existing.source = source;
                existing.message = message;
                existing.severity = severity;
            } else {
                self.alarms.insert(
                    key.clone(),
                    AlarmEntry {
                        key,
                        source,
                        message,
                        severity,
                        active: true,
                        acknowledged: false,
                        raised_us: now_us,
                    },
                );
            }
        }
    }

    fn press_operator_button(&mut self, index: usize, down: bool) {
        let Some(widget) = self.dashboard.widgets.get(index) else {
            return;
        };
        let HmiBinding::BoardPin { board_id, pin, .. } = &widget.binding else {
            return;
        };
        let HmiWidgetKind::OperatorButton {
            momentary,
            active_low,
            ..
        } = &widget.kind
        else {
            return;
        };
        if self.binding_issues.contains_key(&widget.id) {
            return;
        }

        let was_pressed = self.pressed_buttons.contains(&widget.id);
        let pressed = if *momentary { down } else { was_pressed ^ down };
        if pressed == was_pressed {
            return;
        }
        let actuation = if pressed {
            self.pressed_buttons.insert(widget.id.clone());
            HmiActuation::SetDigital {
                board_id: board_id.clone(),
                pin: pin.clone(),
                high: !*active_low,
            }
        } else {
            self.pressed_buttons.remove(&widget.id);
            HmiActuation::ClearDigital {
                board_id: board_id.clone(),
                pin: pin.clone(),
            }
        };
        self.pending_actuations.push(actuation);
    }

    fn set_setpoint_value(&mut self, index: usize, value: f64) {
        let Some(widget) = self.dashboard.widgets.get(index) else {
            return;
        };
        let HmiBinding::BoardPin { board_id, pin, .. } = &widget.binding else {
            return;
        };
        let HmiWidgetKind::SetpointSlider { min, max, .. } = &widget.kind else {
            return;
        };
        if self.binding_issues.contains_key(&widget.id) || !value.is_finite() {
            return;
        }
        let span = (*max - *min).max(1e-6);
        let clamped = value.clamp(*min, *max);
        self.setpoint_values.insert(widget.id.clone(), clamped);
        let normalized = ((clamped - *min) / span).clamp(0.0, 1.0);
        self.pending_actuations.push(HmiActuation::SetAnalog {
            board_id: board_id.clone(),
            pin: pin.clone(),
            normalized,
        });
    }
}

fn discover_bindings(project: &Project) -> Vec<HmiBinding> {
    let mut out = Vec::new();
    for board in &project.boards {
        for hw in &board.program.hardware {
            out.push(HmiBinding::BoardPin {
                board_id: board.id.clone(),
                pin: hw.pin.clone(),
                tag_label: hw.label.clone(),
                read_voltage: false,
            });
            out.push(HmiBinding::BoardPin {
                board_id: board.id.clone(),
                pin: hw.pin.clone(),
                tag_label: hw.label.clone(),
                read_voltage: true,
            });
        }
    }
    for comp in &project.components {
        match comp.profile.as_str() {
            "fluid-tank" => {
                out.push(HmiBinding::PhysicsSignal {
                    component_id: comp.id.clone(),
                    signal: "level_pct".to_owned(),
                });
            }
            "thermal-chamber" => {
                out.push(HmiBinding::PhysicsSignal {
                    component_id: comp.id.clone(),
                    signal: "temp_c".to_owned(),
                });
            }
            "pneu-cylinder-da" => {
                out.push(HmiBinding::PhysicsSignal {
                    component_id: comp.id.clone(),
                    signal: "stroke_mm".to_owned(),
                });
            }
            _ => {
                out.push(HmiBinding::ComponentState {
                    component_id: comp.id.clone(),
                });
            }
        }
    }
    out.push(HmiBinding::SystemAlarms);
    out
}

impl DendriEditorApp {
    pub(super) fn sync_hmi(&mut self) {
        let document = self.session.document_id();
        let generation = self.session.project_generation();
        self.hmi
            .sync_project(document, generation, self.session.project());
        self.send_hmi_actuations();
        self.publish_hmi_status();
    }

    pub(super) fn publish_hmi_status(&mut self) {
        let (widgets, mode, alarms) = self.hmi.status_parts();
        self.session.set_hmi_status(widgets, mode, alarms);
    }

    pub(super) fn paint_hmi(&mut self, ui: &mut egui::Ui) {
        self.sync_hmi();
        let mut previous = None;
        let colors = theme::palette_of(ui.ctx());
        let outline = theme::outline_color(&colors);
        let full = ui.max_rect();
        let toolbar_h = 34.0;
        let toolbar_rect = Rect::from_min_size(full.min, Vec2::new(full.width(), toolbar_h));
        let body_rect =
            Rect::from_min_max(egui::pos2(full.left(), toolbar_rect.bottom()), full.max);

        // 1. Top HMI Mode & Action Toolbar
        ui.painter()
            .rect_filled(toolbar_rect, 0.0, theme::to_color32(colors.bg_main));
        ui.scope_builder(
            egui::UiBuilder::new()
                .max_rect(toolbar_rect.shrink2(Vec2::new(8.0, 0.0)))
                .layout(egui::Layout::left_to_right(egui::Align::Center)),
            |ui| {
                ui.set_clip_rect(toolbar_rect.intersect(ui.clip_rect()));
                ui.spacing_mut().item_spacing.x = 6.0;
                if theme::tab_button(ui, "Runtime", self.hmi.mode == HmiMode::Runtime, &colors)
                    .clicked()
                {
                    self.hmi.mode = HmiMode::Runtime;
                }
                if theme::tab_button(ui, "Builder", self.hmi.mode == HmiMode::Builder, &colors)
                    .clicked()
                {
                    self.hmi.mode = HmiMode::Builder;
                }
                if toolbar_btn(ui, "Auto-bind project", &colors).clicked()
                    && let Some(project) = self.session.project()
                {
                    previous = Some(self.hmi.dashboard.clone());
                    self.hmi.auto_build_from_project(Some(project));
                }
                if toolbar_btn(ui, "Acknowledge all", &colors).clicked() {
                    self.hmi.acknowledge_all();
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let active = self.hmi.active_alarm_count();
                    let unack = self.hmi.unacknowledged_alarm_count();
                    let (alarm_text, alarm_color) = if unack > 0 {
                        (
                            format!("ALARMS: {active} ({unack} unack)"),
                            colors.status_fault,
                        )
                    } else if active > 0 {
                        (format!("ALARMS: {active} (ack)"), colors.status_paused)
                    } else {
                        ("ALARMS: 0".to_owned(), colors.status_running)
                    };
                    theme::badge_chip(ui, &alarm_text, alarm_color, alarm_color, &colors);
                    theme::badge_chip(
                        ui,
                        &format!("{} widgets", self.hmi.dashboard.widgets.len()),
                        colors.text_muted,
                        outline,
                        &colors,
                    );
                });
            },
        );
        ui.painter().hline(
            toolbar_rect.x_range(),
            toolbar_rect.bottom() - 0.5,
            Stroke::new(1.0, theme::to_color32(outline)),
        );

        // 2. Body: optional Builder Inspector sidebar + responsive dashboard grid.
        let (grid_rect, builder_rect) = if self.hmi.mode == HmiMode::Builder {
            let side_w = (body_rect.width() * 0.32).clamp(210.0, 270.0);
            let split_x = (body_rect.right() - side_w).max(body_rect.left() + 180.0);
            (
                Rect::from_min_max(body_rect.min, egui::pos2(split_x, body_rect.bottom())),
                Some(Rect::from_min_max(
                    egui::pos2(split_x, body_rect.top()),
                    body_rect.max,
                )),
            )
        } else {
            (body_rect, None)
        };

        if builder_rect.is_some() && previous.is_none() {
            previous = Some(self.hmi.dashboard.clone());
        }
        self.paint_hmi_grid(ui, grid_rect, &colors, outline);
        if let Some(side_rect) = builder_rect {
            self.paint_hmi_builder(ui, side_rect, &colors, outline);
        }

        if let Some(previous) = previous
            && self.hmi.dashboard != previous
        {
            self.commit_hmi_layout(previous);
        }
        self.send_hmi_actuations();
        let _ = ui.allocate_rect(full, Sense::hover());
        self.publish_hmi_status();
    }

    fn commit_hmi_layout(&mut self, previous: HmiDashboard) {
        let selected = self.hmi.selected_widget;
        if let Err(error) = self.hmi.dashboard.validate() {
            self.hmi.dashboard = previous;
            self.hmi.selected_widget =
                selected.filter(|&index| index < self.hmi.dashboard.widgets.len());
            self.hmi.toml_status = Some(error.to_string());
            return;
        }
        if self.session.project().is_none() {
            self.hmi.dashboard = previous;
            self.hmi.selected_widget = None;
            self.hmi.toml_status = Some("Open a project to save the dashboard".to_owned());
            return;
        }
        self.hmi.refresh_binding_issues(self.session.project());
        self.hmi.reconcile_controls(&previous);
        self.session.update_hmi(self.hmi.dashboard.clone());
    }

    fn send_hmi_actuations(&mut self) {
        for act in self.hmi.take_actuations() {
            match act {
                HmiActuation::SetDigital {
                    board_id,
                    pin,
                    high,
                } => self.live.set_external_digital(&board_id, &pin, high),
                HmiActuation::ClearDigital { board_id, pin } => {
                    self.live.clear_external_digital(&board_id, &pin);
                }
                HmiActuation::SetAnalog {
                    board_id,
                    pin,
                    normalized,
                } => self.live.set_external_analog(&board_id, &pin, normalized),
            }
        }
    }

    fn paint_hmi_grid(
        &mut self,
        ui: &mut egui::Ui,
        rect: Rect,
        colors: &ThemePalette,
        outline: Color,
    ) {
        theme::clipped_pane(ui, rect, colors.bg_surface, egui::Margin::same(10), |ui| {
            let count = self.hmi.dashboard.widgets.len();
            if count == 0 {
                ui.label(
                    egui::RichText::new(
                        "No HMI widgets yet. Switch to Builder or click Auto-bind project.",
                    )
                    .size(12.5)
                    .color(theme::to_color32(colors.text_muted)),
                );
                return;
            }
            let avail_w = ui.available_width().max(200.0);
            let cols = if avail_w >= 620.0 {
                3usize
            } else if avail_w >= 380.0 {
                2usize
            } else {
                1usize
            };
            let gap = 10.0;
            let card_w =
                ((avail_w - gap * (cols.saturating_sub(1) as f32)) / (cols as f32)).max(150.0);

            let mut button_events: Vec<(usize, bool)> = Vec::new();
            let mut slider_events: Vec<(usize, f64)> = Vec::new();
            let mut ack_keys: Vec<String> = Vec::new();
            let mut select_idx: Option<usize> = None;
            let mut delete_idx: Option<usize> = None;
            let mut move_req: Option<(usize, isize)> = None;

            egui::ScrollArea::vertical()
                .id_salt("hmi_dashboard_grid")
                .max_height(ui.available_height().max(40.0))
                .show(ui, |ui| {
                    let mut idx = 0usize;
                    while idx < count {
                        ui.horizontal_top(|ui| {
                            ui.spacing_mut().item_spacing.x = gap;
                            let row_end = (idx + cols).min(count);
                            for w_idx in idx..row_end {
                                let Some(widget) = self.hmi.dashboard.widgets.get(w_idx).cloned()
                                else {
                                    continue;
                                };
                                let sample = self.hmi.sample_binding(&widget.binding);
                                let selected = self.hmi.selected_widget == Some(w_idx);
                                let is_builder = self.hmi.mode == HmiMode::Builder;
                                let border = if selected && is_builder {
                                    colors.accent_sky
                                } else {
                                    outline
                                };
                                egui::Frame::NONE
                                    .fill(theme::to_color32(colors.bg_panel))
                                    .stroke(Stroke::new(1.0, theme::to_color32(border)))
                                    .corner_radius(CornerRadius::same(RADIUS_SM))
                                    .inner_margin(egui::Margin::same(10))
                                    .show(ui, |ui| {
                                        ui.set_width((card_w - 20.0).max(120.0));
                                        ui.horizontal(|ui| {
                                            let title_res = ui.label(
                                                egui::RichText::new(&widget.title)
                                                    .size(12.5)
                                                    .strong()
                                                    .color(theme::to_color32(colors.text_heading)),
                                            );
                                            if is_builder && title_res.clicked() {
                                                select_idx = Some(w_idx);
                                            }
                                            ui.with_layout(
                                                egui::Layout::right_to_left(egui::Align::Center),
                                                |ui| {
                                                    if is_builder {
                                                        if mini_btn(ui, "×", colors).clicked() {
                                                            delete_idx = Some(w_idx);
                                                        }
                                                        if mini_btn(ui, ">", colors).clicked() {
                                                            move_req = Some((w_idx, 1));
                                                        }
                                                        if mini_btn(ui, "<", colors).clicked() {
                                                            move_req = Some((w_idx, -1));
                                                        }
                                                        if mini_btn(ui, "Edit", colors).clicked() {
                                                            select_idx = Some(w_idx);
                                                        }
                                                    } else {
                                                        ui.label(
                                                            egui::RichText::new(widget_kind_label(
                                                                &widget.kind,
                                                            ))
                                                            .size(10.0)
                                                            .color(theme::to_color32(
                                                                colors.text_muted,
                                                            )),
                                                        );
                                                    }
                                                },
                                            );
                                        });
                                        ui.label(
                                            egui::RichText::new(widget.binding.display_label())
                                                .size(10.5)
                                                .family(egui::FontFamily::Monospace)
                                                .color(theme::to_color32(colors.text_muted)),
                                        );
                                        ui.add_space(6.0);

                                        if let Some(issue) = self.hmi.binding_issues.get(&widget.id)
                                        {
                                            ui.colored_label(
                                                theme::to_color32(colors.status_paused),
                                                issue,
                                            );
                                            return;
                                        }
                                        match &widget.kind {
                                            HmiWidgetKind::Gauge {
                                                min,
                                                max,
                                                warn_high,
                                                alarm_high,
                                                unit,
                                            } => {
                                                paint_gauge_widget(
                                                    ui,
                                                    sample,
                                                    *min,
                                                    *max,
                                                    *warn_high,
                                                    *alarm_high,
                                                    unit,
                                                    colors,
                                                );
                                            }
                                            HmiWidgetKind::NumericDisplay {
                                                unit,
                                                decimals,
                                                alarm_low,
                                                alarm_high,
                                            } => {
                                                paint_numeric_widget(
                                                    ui,
                                                    sample,
                                                    unit,
                                                    *decimals,
                                                    *alarm_low,
                                                    *alarm_high,
                                                    colors,
                                                );
                                            }
                                            HmiWidgetKind::PilotLamp {
                                                on_label,
                                                off_label,
                                            } => {
                                                paint_pilot_lamp_widget(
                                                    ui, sample, on_label, off_label, colors,
                                                );
                                            }
                                            HmiWidgetKind::OperatorButton { momentary, .. } => {
                                                let pressed =
                                                    self.hmi.pressed_buttons.contains(&widget.id);
                                                let caption = if *momentary {
                                                    if pressed { "HOLDING" } else { "PRESS" }
                                                } else if pressed {
                                                    "LATCHED ON"
                                                } else {
                                                    "TOGGLE OFF"
                                                };
                                                let fill = if pressed {
                                                    colors.accent_sky
                                                } else {
                                                    colors.bg_low
                                                };
                                                let fg = if pressed {
                                                    colors.bg_main
                                                } else {
                                                    colors.text_heading
                                                };
                                                let btn = ui.add(
                                                    egui::Button::new(
                                                        egui::RichText::new(caption)
                                                            .size(12.5)
                                                            .strong()
                                                            .color(theme::to_color32(fg)),
                                                    )
                                                    .fill(theme::to_color32(fill))
                                                    .min_size(Vec2::new(
                                                        ui.available_width().max(80.0),
                                                        34.0,
                                                    ))
                                                    .corner_radius(CornerRadius::same(RADIUS_SM)),
                                                );
                                                btn.widget_info(|| {
                                                    egui::WidgetInfo::labeled(
                                                        egui::Role::Button,
                                                        true,
                                                        format!("HMI {}", widget.title),
                                                    )
                                                });
                                                if *momentary {
                                                    if btn.is_pointer_button_down_on() && !pressed {
                                                        button_events.push((w_idx, true));
                                                    } else if !btn.is_pointer_button_down_on()
                                                        && pressed
                                                    {
                                                        button_events.push((w_idx, false));
                                                    }
                                                } else if btn.clicked() {
                                                    button_events.push((w_idx, true));
                                                }
                                            }
                                            HmiWidgetKind::SetpointSlider {
                                                min,
                                                max,
                                                unit,
                                                value,
                                            } => {
                                                let mut val = self
                                                    .hmi
                                                    .setpoint_values
                                                    .get(&widget.id)
                                                    .copied()
                                                    .unwrap_or(*value)
                                                    .clamp(*min, *max);
                                                ui.horizontal(|ui| {
                                                    let res = ui.add(
                                                        egui::Slider::new(&mut val, *min..=*max)
                                                            .text(&widget.title)
                                                            .suffix(format!(" {unit}")),
                                                    );
                                                    if res.changed() {
                                                        slider_events.push((w_idx, val));
                                                    }
                                                });
                                            }
                                            HmiWidgetKind::TrendChart { min, max, unit } => {
                                                let series =
                                                    self.hmi.trends.get(&widget.binding.key());
                                                paint_trend_widget(
                                                    ui, series, *min, *max, unit, colors,
                                                );
                                            }
                                            HmiWidgetKind::AlarmList => {
                                                paint_alarm_list_widget(
                                                    ui,
                                                    &self.hmi.alarms,
                                                    &mut ack_keys,
                                                    colors,
                                                );
                                            }
                                        }
                                    });
                            }
                        });
                        ui.add_space(gap);
                        idx += cols;
                    }
                });

            for (w_idx, down) in button_events {
                self.hmi.press_operator_button(w_idx, down);
            }
            for (w_idx, val) in slider_events {
                self.hmi.set_setpoint_value(w_idx, val);
            }
            for key in ack_keys {
                self.hmi.acknowledge_alarm(&key);
            }
            if let Some(sel) = select_idx {
                self.hmi.selected_widget = Some(sel);
            }
            if let Some((idx, delta)) = move_req {
                self.hmi.move_widget(idx, delta);
            }
            if let Some(idx) = delete_idx {
                self.hmi.remove_widget(idx);
            }
        });
    }

    fn paint_hmi_builder(
        &mut self,
        ui: &mut egui::Ui,
        rect: Rect,
        colors: &ThemePalette,
        outline: Color,
    ) {
        ui.painter().vline(
            rect.left() + 0.5,
            rect.y_range(),
            Stroke::new(1.0, theme::to_color32(outline)),
        );
        theme::clipped_pane(ui, rect, colors.bg_main, egui::Margin::same(10), |ui| {
            egui::ScrollArea::vertical()
                .id_salt("hmi_builder_inspector")
                .max_height(ui.available_height().max(40.0))
                .show(ui, |ui| {
                    ui.label(
                        egui::RichText::new("HMI Builder Palette")
                            .size(12.5)
                            .strong()
                            .color(theme::to_color32(colors.text_heading)),
                    );
                    ui.add_space(6.0);
                    ui.horizontal_wrapped(|ui| {
                        for kind in WidgetPaletteKind::ALL {
                            let active = self.hmi.add_kind == kind;
                            if theme::tab_button(ui, kind.label(), active, colors).clicked() {
                                self.hmi.add_kind = kind;
                            }
                        }
                    });
                    ui.add_space(6.0);
                    let (_, kind) = self.hmi.add_kind.widget_template(&HmiBinding::SystemAlarms);
                    let project = self.session.project();
                    let compatible: Vec<_> = self.hmi.available_bindings.iter().enumerate()
                        .filter(|(_, binding)| project.is_some_and(|project| binding.issue_for(project, &kind).is_none()))
                        .collect();
                    if !compatible.iter().any(|(index, _)| *index == self.hmi.add_binding_idx)
                        && let Some((index, _)) = compatible.first()
                    {
                        self.hmi.add_binding_idx = *index;
                    }
                    let mut selected = compatible.iter()
                        .find(|(index, _)| *index == self.hmi.add_binding_idx)
                        .map(|(_, binding)| *binding);
                    if !matches!(self.hmi.add_kind, WidgetPaletteKind::AlarmList) {
                        let current_label = selected.map(HmiBinding::display_label).unwrap_or_else(|| "No compatible tags".to_owned());
                        egui::ComboBox::from_label("Tag")
                            .selected_text(current_label)
                            .show_ui(ui, |ui| {
                                for (index, binding) in compatible {
                                    if ui.selectable_label(
                                        self.hmi.add_binding_idx == index,
                                        binding.display_label(),
                                    ).clicked() {
                                        self.hmi.add_binding_idx = index;
                                        selected = Some(binding);
                                    }
                                }
                            });
                    }
                    ui.add_space(4.0);
                    let add = ui.add_enabled_ui(selected.is_some(), |ui| toolbar_btn(ui, "Add widget", colors));
                    if add.inner.clicked() && let Some(binding) = selected.cloned() {
                        self.hmi.add_widget_from_builder(binding);
                    }
                    ui.add_space(10.0);
                    ui.separator();
                    ui.add_space(6.0);

                    if let Some(sel) = self.hmi.selected_widget
                        && let Some(widget) = self.hmi.dashboard.widgets.get_mut(sel)
                    {
                        ui.label(
                            egui::RichText::new("Selected Widget")
                                .size(12.0)
                                .strong()
                                .color(theme::to_color32(colors.text_heading)),
                        );
                        ui.add_space(4.0);
                        ui.horizontal(|ui| {
                            let lbl = ui.label("Title:");
                            ui.text_edit_singleline(&mut widget.title)
                                .labelled_by(lbl.id);
                        });
                        if let Some(project) = self.session.project() {
                            egui::ComboBox::from_label("Widget binding")
                                .selected_text(widget.binding.display_label())
                                .show_ui(ui, |ui| {
                                    for binding in &self.hmi.available_bindings {
                                        if binding.issue_for(project, &widget.kind).is_none()
                                            && ui.selectable_label(
                                                widget.binding.key() == binding.key(),
                                                binding.display_label(),
                                            ).clicked()
                                        {
                                            widget.binding = binding.clone();
                                        }
                                    }
                                });
                            if let Some(issue) = widget.binding.issue_for(project, &widget.kind) {
                                ui.colored_label(theme::to_color32(colors.status_paused), format!("Binding unavailable: {issue}"));
                            }
                        }
                        match &mut widget.kind {
                            HmiWidgetKind::Gauge {
                                min,
                                max,
                                warn_high,
                                alarm_high,
                                unit,
                            } => {
                                ui.horizontal(|ui| {
                                    let lbl = ui.label("Unit:");
                                    ui.text_edit_singleline(unit).labelled_by(lbl.id);
                                });
                                ui.horizontal(|ui| {
                                    let min_lbl = ui.label("Min:");
                                    ui.add(egui::DragValue::new(min)).labelled_by(min_lbl.id);
                                    let max_lbl = ui.label("Max:");
                                    ui.add(egui::DragValue::new(max)).labelled_by(max_lbl.id);
                                });
                                let mut warn_v = warn_high.unwrap_or(*max * 0.8);
                                ui.horizontal(|ui| {
                                    let lbl = ui.label("Warn:");
                                    if ui
                                        .add(egui::DragValue::new(&mut warn_v))
                                        .labelled_by(lbl.id)
                                        .changed()
                                    {
                                        *warn_high = Some(warn_v);
                                    }
                                });
                                let mut alarm_v = alarm_high.unwrap_or(*max * 0.9);
                                ui.horizontal(|ui| {
                                    let lbl = ui.label("Alarm:");
                                    if ui
                                        .add(egui::DragValue::new(&mut alarm_v))
                                        .labelled_by(lbl.id)
                                        .changed()
                                    {
                                        *alarm_high = Some(alarm_v);
                                    }
                                });
                            }
                            HmiWidgetKind::NumericDisplay {
                                unit,
                                alarm_high,
                                ..
                            } => {
                                ui.horizontal(|ui| {
                                    let lbl = ui.label("Unit:");
                                    ui.text_edit_singleline(unit).labelled_by(lbl.id);
                                });
                                let mut hi = alarm_high.unwrap_or(5.0);
                                ui.horizontal(|ui| {
                                    let lbl = ui.label("High limit:");
                                    if ui
                                        .add(egui::DragValue::new(&mut hi))
                                        .labelled_by(lbl.id)
                                        .changed()
                                    {
                                        *alarm_high = Some(hi);
                                    }
                                });
                            }
                            HmiWidgetKind::PilotLamp {
                                on_label,
                                off_label,
                            } => {
                                ui.horizontal(|ui| {
                                    let lbl = ui.label("ON:");
                                    ui.text_edit_singleline(on_label).labelled_by(lbl.id);
                                });
                                ui.horizontal(|ui| {
                                    let lbl = ui.label("OFF:");
                                    ui.text_edit_singleline(off_label).labelled_by(lbl.id);
                                });
                            }
                            HmiWidgetKind::OperatorButton {
                                momentary,
                                active_low,
                                ..
                            } => {
                                ui.checkbox(momentary, "Momentary (hold)");
                                ui.checkbox(active_low, "Active low (pull-up)");
                            }
                            HmiWidgetKind::SetpointSlider { min, max, unit, .. } => {
                                ui.horizontal(|ui| {
                                    let lbl = ui.label("Unit:");
                                    ui.text_edit_singleline(unit).labelled_by(lbl.id);
                                });
                                ui.horizontal(|ui| {
                                    let min_lbl = ui.label("Min:");
                                    ui.add(egui::DragValue::new(min)).labelled_by(min_lbl.id);
                                    let max_lbl = ui.label("Max:");
                                    ui.add(egui::DragValue::new(max)).labelled_by(max_lbl.id);
                                });
                            }
                            HmiWidgetKind::TrendChart { min, max, unit } => {
                                ui.horizontal(|ui| {
                                    let lbl = ui.label("Unit:");
                                    ui.text_edit_singleline(unit).labelled_by(lbl.id);
                                });
                                ui.horizontal(|ui| {
                                    let min_lbl = ui.label("Min:");
                                    ui.add(egui::DragValue::new(min)).labelled_by(min_lbl.id);
                                    let max_lbl = ui.label("Max:");
                                    ui.add(egui::DragValue::new(max)).labelled_by(max_lbl.id);
                                });
                            }
                            HmiWidgetKind::AlarmList => {
                                ui.label(
                                    egui::RichText::new(
                                        "Aggregates live threshold alarms and SPICE electrical faults.",
                                    )
                                    .size(11.0)
                                    .color(theme::to_color32(colors.text_muted)),
                                );
                            }
                        }
                    } else {
                        ui.label(
                            egui::RichText::new("Click Edit on any widget card to configure it.")
                                .size(11.5)
                                .color(theme::to_color32(colors.text_muted)),
                        );
                    }

                    ui.add_space(10.0);
                    ui.separator();
                    ui.add_space(6.0);
                    let toml_lbl = ui.label(
                        egui::RichText::new("Dashboard TOML")
                            .size(12.0)
                            .strong()
                            .color(theme::to_color32(colors.text_heading)),
                    );
                    ui.horizontal(|ui| {
                        if toolbar_btn(ui, "Export TOML", colors).clicked() {
                            match self.hmi.to_toml_string() {
                                Ok(text) => {
                                    self.hmi.toml_draft = text;
                                    self.hmi.toml_status = Some("Exported dashboard TOML".to_owned());
                                }
                                Err(err) => {
                                    self.hmi.toml_status = Some(format!("Export error: {err}"));
                                }
                            }
                        }
                        if toolbar_btn(ui, "Apply TOML", colors).clicked() {
                            let draft = self.hmi.toml_draft.clone();
                            match self.hmi.load_toml_str(&draft) {
                                Ok(()) => {
                                    self.hmi.toml_status = Some("Applied dashboard TOML".to_owned());
                                }
                                Err(err) => {
                                    self.hmi.toml_status = Some(format!("Parse error: {err}"));
                                }
                            }
                        }
                    });
                    ui.add(
                        egui::TextEdit::multiline(&mut self.hmi.toml_draft)
                            .desired_rows(4)
                            .desired_width(ui.available_width().max(160.0))
                            .font(egui::TextStyle::Monospace),
                    )
                    .labelled_by(toml_lbl.id);
                    if let Some(status) = &self.hmi.toml_status {
                        ui.label(
                            egui::RichText::new(status)
                                .size(11.0)
                                .color(theme::to_color32(colors.text_muted)),
                        );
                    }
                });
        });
    }
}

fn toolbar_btn(ui: &mut egui::Ui, label: &str, colors: &ThemePalette) -> egui::Response {
    let btn = ui.add(
        egui::Button::new(
            egui::RichText::new(label)
                .size(11.5)
                .color(theme::to_color32(colors.text_main)),
        )
        .fill(theme::to_color32(colors.bg_low))
        .min_size(Vec2::new(48.0, MIN_TARGET_PX))
        .corner_radius(CornerRadius::same(RADIUS_SM)),
    );
    btn.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
    btn
}

fn mini_btn(ui: &mut egui::Ui, label: &str, colors: &ThemePalette) -> egui::Response {
    ui.add(
        egui::Button::new(
            egui::RichText::new(label)
                .size(10.5)
                .color(theme::to_color32(colors.text_muted)),
        )
        .fill(theme::to_color32(colors.bg_low))
        .min_size(Vec2::new(22.0, 20.0))
        .corner_radius(CornerRadius::same(RADIUS_SM)),
    )
}

#[allow(clippy::too_many_arguments)]
fn paint_gauge_widget(
    ui: &mut egui::Ui,
    sample: SampledValue,
    min: f64,
    max: f64,
    warn_high: Option<f64>,
    alarm_high: Option<f64>,
    unit: &str,
    colors: &ThemePalette,
) {
    let desired = Vec2::new(ui.available_width().max(110.0), 84.0);
    let (rect, _) = ui.allocate_exact_size(desired, Sense::hover());
    let painter = ui.painter();
    let center = egui::pos2(rect.center().x, rect.bottom() - 18.0);
    let radius = (rect.width() * 0.42).min(rect.height() - 24.0).max(24.0);

    let span = (max - min).abs().max(1e-6);
    let frac = if sample.valid {
        ((sample.numeric - min) / span).clamp(0.0, 1.0) as f32
    } else {
        0.0
    };
    let active_color = if sample.valid && alarm_high.is_some_and(|hi| sample.numeric >= hi) {
        colors.status_fault
    } else if sample.valid && warn_high.is_some_and(|w| sample.numeric >= w) {
        colors.status_paused
    } else {
        colors.accent_cyan
    };

    // Background 180-degree arc
    let segments = 24usize;
    let mut bg_pts = Vec::with_capacity(segments + 1);
    let mut fg_pts = Vec::with_capacity(segments + 1);
    for step in 0..=segments {
        let t = (step as f32) / (segments as f32);
        let angle = PI - t * PI;
        let pt = egui::pos2(
            center.x + radius * angle.cos(),
            center.y - radius * angle.sin(),
        );
        bg_pts.push(pt);
        if t <= frac {
            fg_pts.push(pt);
        }
    }
    painter.add(egui::Shape::line(
        bg_pts,
        Stroke::new(6.0, theme::to_color32(colors.bg_low)),
    ));
    if fg_pts.len() >= 2 {
        painter.add(egui::Shape::line(
            fg_pts,
            Stroke::new(6.0, theme::to_color32(active_color)),
        ));
    }

    // Needle
    let needle_angle = PI - frac * PI;
    let tip = egui::pos2(
        center.x + (radius - 6.0) * needle_angle.cos(),
        center.y - (radius - 6.0) * needle_angle.sin(),
    );
    painter.line_segment(
        [center, tip],
        Stroke::new(2.0, theme::to_color32(colors.text_heading)),
    );
    painter.circle_filled(center, 3.5, theme::to_color32(active_color));

    let text = if sample.valid {
        format!("{:.1} {unit}", sample.numeric)
    } else {
        format!("— {unit}")
    };
    painter.text(
        egui::pos2(rect.center().x, rect.bottom() - 4.0),
        egui::Align2::CENTER_BOTTOM,
        text,
        egui::FontId::new(12.5, egui::FontFamily::Monospace),
        theme::to_color32(colors.text_heading),
    );
}

fn paint_numeric_widget(
    ui: &mut egui::Ui,
    sample: SampledValue,
    unit: &str,
    decimals: u8,
    alarm_low: Option<f64>,
    alarm_high: Option<f64>,
    colors: &ThemePalette,
) {
    let in_alarm = sample.valid
        && (alarm_high.is_some_and(|hi| sample.numeric >= hi)
            || alarm_low.is_some_and(|lo| sample.numeric <= lo));
    let fg = if in_alarm {
        colors.status_fault
    } else if sample.valid {
        colors.accent_cyan
    } else {
        colors.text_muted
    };
    let prec = usize::from(decimals.min(4));
    let formatted = if sample.valid {
        format!("{:.prec$} {unit}", sample.numeric)
    } else {
        format!("— {unit}")
    };
    egui::Frame::NONE
        .fill(theme::to_color32(colors.bg_low))
        .corner_radius(CornerRadius::same(RADIUS_SM))
        .inner_margin(egui::Margin::symmetric(10, 8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width().max(80.0));
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new(formatted)
                        .size(18.0)
                        .strong()
                        .family(egui::FontFamily::Monospace)
                        .color(theme::to_color32(fg)),
                );
                if in_alarm {
                    theme::badge_chip(
                        ui,
                        "ALARM",
                        colors.status_fault,
                        colors.status_fault,
                        colors,
                    );
                }
            });
        });
}

fn paint_pilot_lamp_widget(
    ui: &mut egui::Ui,
    sample: SampledValue,
    on_label: &str,
    off_label: &str,
    colors: &ThemePalette,
) {
    let lit = sample.valid && sample.digital;
    let lamp_color = if lit {
        colors.status_running
    } else {
        colors.bg_low
    };
    let ring_color = if lit {
        colors.status_running
    } else {
        theme::outline_color(colors)
    };
    ui.horizontal(|ui| {
        let (rect, _) = ui.allocate_exact_size(Vec2::splat(28.0), Sense::hover());
        ui.painter()
            .circle_filled(rect.center(), 10.0, theme::to_color32(lamp_color));
        ui.painter().circle_stroke(
            rect.center(),
            12.0,
            Stroke::new(1.5, theme::to_color32(ring_color)),
        );
        ui.add_space(6.0);
        ui.label(
            egui::RichText::new(if lit { on_label } else { off_label })
                .size(13.0)
                .strong()
                .family(egui::FontFamily::Monospace)
                .color(theme::to_color32(if lit {
                    colors.status_running
                } else {
                    colors.text_muted
                })),
        );
    });
}

fn paint_trend_widget(
    ui: &mut egui::Ui,
    series: Option<&VecDeque<(u64, f64)>>,
    min: f64,
    max: f64,
    unit: &str,
    colors: &ThemePalette,
) {
    let desired = Vec2::new(ui.available_width().max(120.0), 78.0);
    let (rect, _) = ui.allocate_exact_size(desired, Sense::hover());
    let painter = ui.painter();
    painter.rect(
        rect,
        CornerRadius::same(RADIUS_SM),
        theme::to_color32(colors.bg_low),
        Stroke::new(1.0, theme::to_color32(theme::subtle_outline_color(colors))),
        egui::StrokeKind::Inside,
    );

    // Midline grid
    let mid_y = rect.center().y;
    painter.hline(
        rect.x_range(),
        mid_y,
        Stroke::new(1.0, theme::to_color32(theme::subtle_outline_color(colors))),
    );

    let plot = rect.shrink2(Vec2::new(6.0, 12.0));
    let span = (max - min).abs().max(1e-6);
    if let Some(samples) = series
        && samples.len() >= 2
    {
        let last_idx = samples.len().saturating_sub(1).max(1) as f32;
        let pts: Vec<Pos2> = samples
            .iter()
            .enumerate()
            .map(|(i, &(_, val))| {
                let x = plot.left() + ((i as f32) / last_idx) * plot.width();
                let norm = ((val - min) / span).clamp(0.0, 1.0) as f32;
                let y = plot.bottom() - norm * plot.height();
                egui::pos2(x, y)
            })
            .collect();
        painter.add(egui::Shape::line(
            pts,
            Stroke::new(1.75, theme::to_color32(colors.accent_sky)),
        ));
    } else {
        painter.text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            "Waiting for live samples",
            egui::FontId::new(11.0, egui::FontFamily::Proportional),
            theme::to_color32(colors.text_muted),
        );
    }

    let latest_text = series
        .and_then(VecDeque::back)
        .map(|&(_, v)| format!("{v:.2} {unit}"))
        .unwrap_or_else(|| format!("— {unit}"));
    painter.text(
        egui::pos2(rect.right() - 6.0, rect.top() + 3.0),
        egui::Align2::RIGHT_TOP,
        latest_text,
        egui::FontId::new(10.5, egui::FontFamily::Monospace),
        theme::to_color32(colors.text_heading),
    );
}

fn paint_alarm_list_widget(
    ui: &mut egui::Ui,
    alarms: &BTreeMap<String, AlarmEntry>,
    ack_keys: &mut Vec<String>,
    colors: &ThemePalette,
) {
    if alarms.is_empty() {
        ui.label(
            egui::RichText::new("No active or historical alarms")
                .size(11.5)
                .color(theme::to_color32(colors.status_running)),
        );
        return;
    }
    for alarm in alarms.values() {
        let sev_color = if !alarm.active {
            colors.text_muted
        } else {
            match alarm.severity {
                AlarmSeverity::Fault | AlarmSeverity::Alarm => colors.status_fault,
                AlarmSeverity::Warning => colors.status_paused,
            }
        };
        ui.horizontal(|ui| {
            theme::badge_chip(ui, alarm.severity.label(), sev_color, sev_color, colors);
            ui.label(
                egui::RichText::new(format!(
                    "[{}] {}: {}",
                    format_virtual_time(alarm.raised_us),
                    alarm.source,
                    alarm.message
                ))
                .size(11.0)
                .family(egui::FontFamily::Monospace)
                .color(theme::to_color32(if alarm.active {
                    colors.text_main
                } else {
                    colors.text_muted
                })),
            );
            if alarm.active && !alarm.acknowledged && mini_btn(ui, "Ack", colors).clicked() {
                ack_keys.push(alarm.key.clone());
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keymap::Action;
    use crate::prefs::Preferences;
    use dendri_project::load_project_str;
    use dendri_sim_kernel::BoardSnapshot;

    const PLANT_PROJECT: &str = r#"
[project]
asl_version = "0.0.1"
requires = ["asl-core@1"]
name = "Pump Station HMI"

[[boards]]
id = "plc"
profile = "plc-1200-open-1214"
authoring_language = "st"
execution = "plc_scan"
scan_period_us = 10000

[[boards.program.hardware]]
id = "hw_start"
label = "StartBtn"
kind = "digital_in"
pin = "Ia.0"
pull = "none"

[[boards.program.hardware]]
id = "hw_level"
label = "TankLevel"
kind = "analog_in"
pin = "IW64"
pull = "none"

[[boards.program.hardware]]
id = "hw_pump"
label = "PumpOut"
kind = "digital_out"
pin = "Qa.0"
pull = "none"

[[components]]
id = "tank1"
profile = "fluid-tank"
"#;

    fn make_snapshot(time_us: u64, pump_on: bool, analog_pct: f64) -> Arc<SimSnapshot> {
        let mut digital_outputs = BTreeMap::new();
        digital_outputs.insert("Qa.0".to_owned(), pump_on);
        let mut analog_outputs = BTreeMap::new();
        let raw = ((analog_pct / 100.0) * (ASL_ANALOG_FULL_SCALE as f64)).round() as i32;
        analog_outputs.insert("IW64".to_owned(), raw);
        let mut boards = BTreeMap::new();
        boards.insert(
            "plc".to_owned(),
            BoardSnapshot {
                board_id: "plc".to_owned(),
                time_us,
                fiber_cycles: 1,
                digital_outputs,
                digital_inputs: BTreeMap::new(),
                analog_outputs,
                pwm_outputs: BTreeMap::new(),
                active_sfc_steps: BTreeMap::new(),
                sfc_step_elapsed_us: BTreeMap::new(),
                fb_overlays: BTreeMap::new(),
                trace_len: 0,
            },
        );
        Arc::new(SimSnapshot {
            time_us,
            seed: 0,
            boards,
            global_trace_len: 0,
            last_error: None,
        })
    }

    #[test]
    fn auto_populated_dashboard_binds_project_tags_and_updates_from_live_snapshot() {
        let project = load_project_str(PLANT_PROJECT, None).expect("parse plant project");
        let mut hmi = HmiApp::new();
        hmi.sync_project(1, 1, Some(&project));
        assert!(
            hmi.dashboard.widgets.len() >= 6,
            "expected pilot lamp, button, setpoint, gauge, trend, tank, alarm list"
        );

        hmi.publish_snapshot(make_snapshot(10_000, true, 50.0));
        hmi.publish_snapshot(make_snapshot(20_000, true, 95.0));

        // Verify pilot lamp reads live digital output Qa.0 == true
        let lamp = hmi
            .dashboard
            .widgets
            .iter()
            .find(|w| matches!(w.kind, HmiWidgetKind::PilotLamp { .. }))
            .expect("pilot lamp");
        let sample = hmi.sample_binding(&lamp.binding);
        assert!(sample.valid && sample.digital);

        // Verify trend buffer captured both timestamps
        let trend = hmi
            .dashboard
            .widgets
            .iter()
            .find(|w| matches!(w.kind, HmiWidgetKind::TrendChart { .. }))
            .expect("trend chart");
        let buf = hmi
            .trends
            .get(&trend.binding.key())
            .expect("trend series populated");
        assert_eq!(buf.len(), 2);

        // Verify HIGH ALARM triggered at 95% (>= 90% threshold)
        assert!(hmi.active_alarm_count() >= 1);
        assert!(hmi.unacknowledged_alarm_count() >= 1);
        hmi.acknowledge_all();
        assert_eq!(hmi.unacknowledged_alarm_count(), 0);
        assert!(hmi.active_alarm_count() >= 1);
    }

    #[test]
    fn spice_fault_alarms_trigger_and_clear_on_live_telemetry() {
        let project = load_project_str(PLANT_PROJECT, None).expect("parse plant project");
        let mut hmi = HmiApp::new();
        hmi.sync_project(1, 1, Some(&project));

        let mut tel = ElectricalTelemetry::default();
        tel.faults
            .push("Overcurrent fault on led1 (82.0 mA)".to_owned());
        hmi.publish_telemetry(Arc::new(tel));
        assert_eq!(hmi.active_alarm_count(), 1);
        assert_eq!(hmi.unacknowledged_alarm_count(), 1);

        // Clear fault on next frame -> alarm remains in history as inactive
        hmi.publish_telemetry(Arc::new(ElectricalTelemetry::default()));
        assert_eq!(hmi.active_alarm_count(), 0);
        assert_eq!(hmi.alarms.len(), 1);
    }

    #[test]
    fn operator_button_and_setpoint_slider_emit_live_actuations() {
        let project = load_project_str(PLANT_PROJECT, None).expect("parse plant project");
        let mut hmi = HmiApp::new();
        hmi.sync_project(1, 1, Some(&project));

        let configured = hmi.to_toml_string().expect("serialize dashboard");

        let btn_idx = hmi
            .dashboard
            .widgets
            .iter()
            .position(|w| matches!(w.kind, HmiWidgetKind::OperatorButton { .. }))
            .expect("operator button");
        hmi.press_operator_button(btn_idx, true);
        hmi.press_operator_button(btn_idx, false);
        let acts = hmi.take_actuations();
        assert_eq!(
            acts,
            vec![
                HmiActuation::SetDigital {
                    board_id: "plc".to_owned(),
                    pin: "Ia.0".to_owned(),
                    high: true,
                },
                HmiActuation::ClearDigital {
                    board_id: "plc".to_owned(),
                    pin: "Ia.0".to_owned(),
                },
            ]
        );

        let slider_idx = hmi
            .dashboard
            .widgets
            .iter()
            .position(|w| matches!(w.kind, HmiWidgetKind::SetpointSlider { .. }))
            .expect("setpoint slider");
        hmi.set_setpoint_value(slider_idx, 75.0);
        assert_eq!(
            hmi.take_actuations(),
            vec![HmiActuation::SetAnalog {
                board_id: "plc".to_owned(),
                pin: "IW64".to_owned(),
                normalized: 0.75,
            }]
        );
        assert_eq!(hmi.to_toml_string().unwrap(), configured);
    }

    #[test]
    fn builder_mode_adds_reorders_removes_and_serializes_dashboard() {
        let project = load_project_str(PLANT_PROJECT, None).expect("parse plant project");
        let mut hmi = HmiApp::new();
        hmi.sync_project(1, 1, Some(&project));
        let before = hmi.dashboard.widgets.len();

        hmi.add_kind = WidgetPaletteKind::NumericDisplay;
        hmi.add_widget_from_builder(hmi.available_bindings[0].clone());
        assert_eq!(hmi.dashboard.widgets.len(), before + 1);

        let last = hmi.dashboard.widgets.len() - 1;
        let last_id = hmi.dashboard.widgets[last].id.clone();
        hmi.move_widget(last, -1);
        assert_eq!(hmi.dashboard.widgets[last - 1].id, last_id);

        let toml_text = hmi.to_toml_string().expect("serialize dashboard");
        let mut reloaded = HmiApp::new();
        reloaded
            .load_toml_str(&toml_text)
            .expect("deserialize dashboard");
        assert_eq!(reloaded.dashboard, hmi.dashboard);

        hmi.remove_widget(last - 1);
        assert_eq!(hmi.dashboard.widgets.len(), before);
    }

    #[test]
    fn hmi_window_renders_runtime_and_builder_modes_in_shell() {
        use egui_kittest::kittest::Queryable;
        let mut harness = egui_kittest::Harness::builder()
            .with_size(egui::vec2(1280.0, 800.0))
            .build_eframe(|_cc| {
                let mut app =
                    DendriEditorApp::with_preferences(Preferences::default(), None, false);
                let project = load_project_str(PLANT_PROJECT, None).expect("project");
                app.session.install_project(project);
                app.perform(Action::OpenHmi);
                app
            });
        let _ = harness.run_ok();
        for label in ["Runtime", "Builder", "Auto-bind project", "Acknowledge all"] {
            assert!(harness.query_by_label(label).is_some(), "missing {label}");
        }
        harness.get_by_label("Builder").click();
        let _ = harness.run_ok();
        assert!(harness.query_by_label("Add widget").is_some());
        let status = harness
            .state()
            .session
            .status_text(Some(crate::session::AppKind::Hmi));
        assert!(status.summary.contains("Builder"), "{status:?}");
    }

    #[test]
    fn builder_saves_undoes_and_repairs_a_dashboard_in_the_project() {
        use egui_kittest::kittest::Queryable;

        let starter = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../assets/templates/uno-button-led.toml");
        let temp = tempfile::tempdir().unwrap();
        let saved = temp.path().join("dashboard.toml");
        let mut harness = egui_kittest::Harness::builder()
            .with_size(egui::vec2(1280.0, 800.0))
            .build_eframe(|_cc| {
                let mut app =
                    DendriEditorApp::with_preferences(Preferences::default(), None, false);
                app.session.open_path(&starter).unwrap();
                app.perform(Action::OpenHmi);
                app
            });
        let _ = harness.run_ok();
        let count = harness.state().hmi.dashboard.widgets.len();
        let generation = harness.state().session.simulation_generation();
        harness.get_by_label("Builder").click();
        let _ = harness.run_ok();
        assert!(harness.state().session.project().unwrap().hmi.is_none());
        assert!(!harness.state().session.is_dirty());
        harness.get_by_label("Add widget").click();
        let _ = harness.run_ok();

        let app = harness.state_mut();
        let custom = app.session.project().unwrap().hmi.clone().unwrap();
        assert_eq!(custom.widgets.len(), count + 1);
        assert!(app.hmi.binding_issues.is_empty());
        assert!(app.session.is_dirty());
        app.live_undo();
        app.sync_hmi();
        assert!(app.session.project().unwrap().hmi.is_none());
        assert_eq!(app.hmi.dashboard.widgets.len(), count);
        app.live_redo();
        app.sync_hmi();
        assert_eq!(&app.hmi.dashboard, custom.as_ref());
        assert_eq!(app.session.simulation_generation(), generation);
        app.session.save_as(&saved, |_, _| Ok(())).unwrap();
        let saved_toml = std::fs::read_to_string(&saved).unwrap();
        assert!(saved_toml.contains("[hmi]\nversion = 1"));
        app.session.open_path(&saved).unwrap();
        app.sync_hmi();
        assert_eq!(&app.hmi.dashboard, custom.as_ref());

        let mut project = app.session.project().unwrap().clone();
        project.wires[0].id = "rewired_input".to_owned();
        app.session.install_project(project);
        app.sync_hmi();
        assert_eq!(&app.hmi.dashboard, custom.as_ref());
        app.live_undo();
        app.sync_hmi();
        assert_eq!(&app.hmi.dashboard, custom.as_ref());

        let mut project = app.session.project().unwrap().clone();
        project.boards[0]
            .program
            .hardware
            .retain(|tag| tag.pin != "D2");
        app.session.install_project(project);
        app.hmi.selected_widget = Some(count);
        let _ = harness.run_ok();
        assert_eq!(&harness.state().hmi.dashboard, custom.as_ref());
        assert!(
            harness
                .query_by_label("Binding unavailable: I/O tag `uno.D2` was not found")
                .is_some()
        );
        harness.get_by_label("Widget binding").click();
        let _ = harness.run_ok();
        harness
            .get_by_role(egui::accesskit::Role::ListBox)
            .get_by_label("uno.D13 (LED) (V)")
            .click();
        let _ = harness.run_ok();

        let app = harness.state_mut();
        let rebound = &app.session.project().unwrap().hmi.as_ref().unwrap().widgets[count];
        assert_eq!(rebound.id, custom.widgets[count].id);
        assert_eq!(rebound.binding.display_label(), "uno.D13 (LED) (V)");
        assert!(!app.hmi.binding_issues.contains_key(&rebound.id));
        app.live_undo();
        app.sync_hmi();
        assert_eq!(&app.hmi.dashboard, custom.as_ref());
        assert!(
            app.hmi
                .binding_issues
                .contains_key(&custom.widgets[count].id)
        );
    }
}
