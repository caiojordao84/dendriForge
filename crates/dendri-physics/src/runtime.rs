//! Runtime composition shared by the SPICE CLI and the desktop worker.

use crate::{
    DoubleActingCylinder, DoubleActingCylinderParams, FluidTank, FluidTankParams,
    LcdCharFramebuffer, LimitSwitch, LimitSwitchParams, PhysicsWorld, PneumaticValve52,
    PneumaticValve52Params, ThermalChamber, ThermalChamberParams,
};
use dendri_ast::{HardwareKind, ObKind, PouKind, Project, PullMode, WireSignal};
use dendri_bus::{BusTopology, UartBus, UartEndpointConfig};
use dendri_circuit::backend::{board_model, reference_component_model};
use dendri_circuit::{
    ComponentSpec, ElectricalFault, FaultKind, ResistorParams, SpiceCircuitBackend, SwitchParams,
};
use dendri_sim_kernel::{
    ElectricalBackend, ElectricalFailure, InputTimeline, KernelConfig, SimKernel,
};
use dendri_validate::ValidatedProject;
use dendri_vm::{AnalogReading, ElectricalDigitalLevel};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};

const PLANT_STEP_US: u64 = 20_000;

/// Real-time electrical & visual readout for one circuit component instance.
#[derive(Debug, Clone, Default)]
pub struct ComponentTelemetry {
    pub luminosity: f64,
    pub burned: bool,
    pub energized: bool,
    pub current_ma: f64,
    pub power_mw: f64,
}

/// Immutable electrical, physical, and display telemetry captured per frame.
#[derive(Debug, Clone, Default)]
pub struct ElectricalTelemetry {
    /// Solved node voltages (V) keyed by `"<board_id>.<pin>"`.
    pub pin_voltages: BTreeMap<String, f64>,
    /// Solved electrical/visual states keyed by component instance ID.
    pub components: BTreeMap<String, ComponentTelemetry>,
    /// Solved physical plant readouts keyed by component ID -> signal -> value.
    pub physics: BTreeMap<String, BTreeMap<String, f64>>,
    /// Live HD44780 LCD framebuffer lines keyed by display target ID.
    pub displays: BTreeMap<String, Vec<String>>,
    /// Active electrical faults detected by the SPICE solver.
    pub faults: Vec<String>,
}

/// Capabilities omitted by the CLI's ideal digital-wire mode.
#[must_use]
pub fn digital_wire_notices(project: &Project) -> Vec<String> {
    let mut notices = Vec::new();
    if !project.components.is_empty() {
        notices.push(
            "Digital-wire mode omits electrical and plant component models. Use --spice."
                .to_owned(),
        );
    }
    if project
        .wires
        .iter()
        .any(|wire| wire.signal == WireSignal::Comm)
        || project.boards.iter().any(|board| {
            board
                .program
                .hardware
                .iter()
                .any(|tag| tag.kind == HardwareKind::BusPin)
        })
    {
        notices.push("Digital-wire mode omits wired UART. Use --spice.".to_owned());
    }
    if project.boards.iter().any(|board| {
        board.program.hardware.iter().any(|tag| {
            matches!(
                tag.kind,
                HardwareKind::AnalogIn | HardwareKind::AnalogOut | HardwareKind::PwmOut
            )
        })
    }) {
        notices.push("Digital-wire mode exposes ideal ADC and PWM values. Use --spice for voltage, loading, and PWM waveforms.".to_owned());
    }
    notices
}

/// Shared worker-local multi-domain state (no cross-thread contention; lives on sim worker).
struct RuntimeState {
    spice: SpiceCircuitBackend,
    topology: BusTopology,
    uart: UartBus,
    uart_nodes_by_board: BTreeMap<(String, String), String>,
    uart_node_to_board: BTreeMap<String, (String, Vec<String>)>,
    injected_serial_rx: BTreeMap<String, Vec<String>>,
    world: PhysicsWorld,
    physics_ids: Vec<String>,
    last_physics_us: u64,
    electrical_failures: Vec<ElectricalFailure>,
    displays: BTreeMap<String, LcdCharFramebuffer>,
    serial_log: Option<Vec<String>>,
    notices: BTreeSet<String>,
    direct_digital_overrides: BTreeMap<(String, String), ElectricalDigitalLevel>,
    direct_analog_overrides: BTreeMap<(String, String), AnalogReading>,
    board_ids: BTreeSet<String>,
    board_pulls: BTreeMap<(String, String), PullMode>,
    nc_switch_ids: BTreeSet<String>,
    watched_board_pins: Vec<(String, String)>,
    component_profiles: Vec<(String, String)>,
}

impl RuntimeState {
    fn from_project(validated: &ValidatedProject<'_>) -> Result<Self, String> {
        let project = validated.project();
        let mut spice = SpiceCircuitBackend::from_validated_project(validated)
            .map_err(|err| err.to_string())?;
        let topology = BusTopology::from_project(project).map_err(|error| error.to_string())?;
        let mut uart = UartBus::new();
        let mut uart_nodes_by_board = BTreeMap::new();
        let mut uart_node_to_board = BTreeMap::new();
        let mut board_ids = BTreeSet::new();
        let mut board_pulls = BTreeMap::new();
        let mut watched_pin_set: BTreeSet<(String, String)> = BTreeSet::new();
        let mut notices = BTreeSet::new();
        let mut uart_ports = BTreeSet::new();

        for board in &project.boards {
            board_ids.insert(board.id.clone());
            let mut uart_tx_pin: Option<String> = None;
            let mut uart_rx_pin: Option<String> = None;
            for hw in &board.program.hardware {
                watched_pin_set.insert((board.id.clone(), hw.pin.clone()));
                if hw.pull != PullMode::None {
                    board_pulls.insert((board.id.clone(), hw.pin.clone()), hw.pull);
                }
                if matches!(hw.kind, HardwareKind::BusPin) {
                    let upper = hw.label.to_ascii_uppercase();
                    if upper.contains("TX") && uart_tx_pin.is_none() {
                        uart_tx_pin = Some(hw.pin.clone());
                    } else if upper.contains("RX") && uart_rx_pin.is_none() {
                        uart_rx_pin = Some(hw.pin.clone());
                    }
                }
            }
            let declared = uart_tx_pin.zip(uart_rx_pin);
            let default = board_model(&board.profile).and_then(|model| model.uart0);
            let Some((tx_port, rx_port)) =
                declared.or_else(|| default.map(|(tx, rx)| (tx.to_owned(), rx.to_owned())))
            else {
                continue;
            };
            uart_ports.insert(format!("{}.{tx_port}", board.id));
            uart_ports.insert(format!("{}.{rx_port}", board.id));
            let node_id = format!("{}:UART0", board.id);
            uart.register_endpoint(UartEndpointConfig::standard_8n1(
                node_id.clone(),
                board.id.clone(),
                tx_port,
                rx_port,
                9_600,
            ))
            .map_err(|error| error.to_string())?;
            uart_nodes_by_board.insert((board.id.clone(), "uart0".to_owned()), node_id.clone());
            uart_nodes_by_board.insert((board.id.clone(), "serial".to_owned()), node_id.clone());
            let mut bus_ids: Vec<_> = board
                .program
                .pous
                .iter()
                .filter_map(|pou| {
                    if let PouKind::Ob {
                        ob: ObKind::CommEvent { bus_id },
                    } = &pou.kind
                        && (bus_id.eq_ignore_ascii_case("uart0")
                            || bus_id.eq_ignore_ascii_case("serial"))
                    {
                        return Some(bus_id.clone());
                    }
                    None
                })
                .collect();
            bus_ids.sort();
            bus_ids.dedup();
            uart_node_to_board.insert(node_id, (board.id.clone(), bus_ids));
        }

        for wire in &project.wires {
            if wire.signal == WireSignal::Comm
                && !(uart_ports.contains(&wire.from) && uart_ports.contains(&wire.to))
            {
                notices.insert(format!(
                    "Wire `{}` has no wired communication model for `{}` ↔ `{}`",
                    wire.id, wire.from, wire.to
                ));
            }
        }

        // Also watch every board pin touched by any wire so probes show live voltages on wired pins.
        for wire in &project.wires {
            for endpoint in [&wire.from, &wire.to] {
                if let Some((inst, port)) = endpoint.split_once('.')
                    && board_ids.contains(inst)
                {
                    watched_pin_set.insert((inst.to_owned(), port.to_owned()));
                }
            }
        }

        let mut nc_switch_ids = BTreeSet::new();
        let mut component_profiles = Vec::with_capacity(project.components.len());
        let mut displays = BTreeMap::new();
        let mut world = PhysicsWorld::new();
        let mut physics_ids = Vec::new();
        let mut valve_ids = Vec::new();
        let mut cylinder_ids = Vec::new();

        let model_for = |profile: &str| {
            validated
                .component_model(profile)
                .or_else(|| reference_component_model(profile))
        };
        for comp in &project.components {
            let model = model_for(&comp.profile);
            component_profiles.push((comp.id.clone(), comp.profile.clone()));
            if model == Some("spice_switch_nc") {
                nc_switch_ids.insert(comp.id.clone());
            }
            if model == Some("display_lcd_16x2") {
                displays.insert(comp.id.clone(), LcdCharFramebuffer::hd44780_16x2(0x27));
            }

            let params = validated
                .parameters(&comp.id)
                .ok_or_else(|| format!("Missing validated parameters for `{}`", comp.id))?;
            let real =
                |key: &str, default| params.real(key, default).map_err(|error| error.message);
            let boolean =
                |key: &str, default| params.boolean(key, default).map_err(|error| error.message);

            match model {
                Some("pneu_valve_5_2") => {
                    let bistable = boolean("bistable", false)?;
                    let supply_bar = real("supply_bar", 6.0)?;
                    let coil_r = real("coil_r_ohm", 576.0)?;
                    let y1_id = format!("{}__coil_y1", comp.id);
                    let _ = spice.circuit_mut().add_component(
                        &y1_id,
                        ComponentSpec::Resistor(ResistorParams::with_power(coil_r, 5.0)),
                    );
                    spice.circuit_mut().connect(&comp.id, "Y1+", &y1_id, "A");
                    spice.circuit_mut().connect(&comp.id, "Y1-", &y1_id, "B");
                    world.add_voltage_tap(&comp.id, "v_y1", &comp.id, "Y1+", &comp.id, "Y1-");
                    if bistable {
                        let y2_id = format!("{}__coil_y2", comp.id);
                        let _ = spice.circuit_mut().add_component(
                            &y2_id,
                            ComponentSpec::Resistor(ResistorParams::with_power(coil_r, 5.0)),
                        );
                        spice.circuit_mut().connect(&comp.id, "Y2+", &y2_id, "A");
                        spice.circuit_mut().connect(&comp.id, "Y2-", &y2_id, "B");
                        world.add_voltage_tap(&comp.id, "v_y2", &comp.id, "Y2+", &comp.id, "Y2-");
                    }
                    world.add_component(
                        &comp.id,
                        Box::new(PneumaticValve52::new(PneumaticValve52Params {
                            bistable,
                            supply_bar,
                            ..PneumaticValve52Params::default()
                        })),
                    );
                    physics_ids.push(comp.id.clone());
                    valve_ids.push(comp.id.clone());
                }
                Some("pneu_cylinder_da") => {
                    let mut params = DoubleActingCylinderParams::default();
                    params.stroke_mm = real("stroke_mm", params.stroke_mm)?;
                    params.bore_mm = real("bore_mm", params.bore_mm)?;
                    world.add_component(&comp.id, Box::new(DoubleActingCylinder::new(params)));
                    physics_ids.push(comp.id.clone());
                    cylinder_ids.push(comp.id.clone());
                }
                Some("sensor_limit_switch") => {
                    let trigger_norm = real("trigger_position_norm", 1.0)?;
                    let normally_closed = boolean("normally_closed", false)?;
                    let _ = spice.circuit_mut().add_component(
                        &comp.id,
                        ComponentSpec::Switch(if normally_closed {
                            SwitchParams::normally_closed(false)
                        } else {
                            SwitchParams::normally_open(false)
                        }),
                    );
                    spice.circuit_mut().connect(&comp.id, "NO", &comp.id, "A");
                    spice.circuit_mut().connect(&comp.id, "NC", &comp.id, "A");
                    spice.circuit_mut().connect(&comp.id, "COM", &comp.id, "B");
                    world.add_component(
                        &comp.id,
                        Box::new(LimitSwitch::new(LimitSwitchParams {
                            circuit_switch_id: comp.id.clone(),
                            trigger_position_norm: trigger_norm,
                            trigger_band: 0.03,
                            normally_closed,
                        })),
                    );
                    physics_ids.push(comp.id.clone());
                }
                Some("thermal_chamber") => {
                    let params = ThermalChamberParams::default();
                    world.add_component(&comp.id, Box::new(ThermalChamber::new(params)));
                    physics_ids.push(comp.id.clone());
                }
                Some("fluid_tank") => {
                    let params = FluidTankParams::default();
                    world.add_component(&comp.id, Box::new(FluidTank::new(params)));
                    physics_ids.push(comp.id.clone());
                }
                _ => {}
            }
        }

        for component in &project.components {
            let id = &component.id;
            let modeled = spice.circuit().contains_component(id)
                || (component.profile == "signal-pilot-lamp"
                    && spice
                        .circuit()
                        .contains_component(&format!("{id}__lamp_led")))
                || physics_ids.contains(id)
                || displays.contains_key(id);
            if !modeled {
                notices.insert(format!(
                    "Component `{id}` has no runtime model for profile `{}`",
                    component.profile
                ));
            }
        }

        // Link paired pneumatic valves -> cylinders and cylinders -> limit switches.
        if let (Some(valve), Some(cyl)) = (valve_ids.first(), cylinder_ids.first()) {
            world.add_link(valve, "pressure_a", cyl, "pressure_a");
            world.add_link(valve, "pressure_b", cyl, "pressure_b");
        }
        if let Some(default_cyl) = cylinder_ids.first() {
            for comp in &project.components {
                if model_for(&comp.profile) == Some("sensor_limit_switch") {
                    let target_cyl = comp
                        .params
                        .get("cylinder")
                        .cloned()
                        .unwrap_or_else(|| default_cyl.clone());
                    world.add_link(&target_cyl, "stroke_norm", &comp.id, "position_norm");
                }
            }
        }

        spice.solve_at(0);
        if !physics_ids.is_empty() {
            world.step(0, spice.circuit_mut());
            spice.solve_at(0);
        }

        Ok(Self {
            spice,
            topology,
            uart,
            uart_nodes_by_board,
            uart_node_to_board,
            injected_serial_rx: BTreeMap::new(),
            world,
            physics_ids,
            last_physics_us: 0,
            electrical_failures: Vec::new(),
            displays,
            serial_log: Some(Vec::new()),
            notices,
            direct_digital_overrides: BTreeMap::new(),
            direct_analog_overrides: BTreeMap::new(),
            board_ids,
            board_pulls,
            nc_switch_ids,
            watched_board_pins: watched_pin_set.into_iter().collect(),
            component_profiles,
        })
    }

    fn solve_to(&mut self, time_us: u64) {
        self.uart.step_to(time_us);
        self.spice.solve_at(time_us);
        self.electrical_failures = self.spice.electrical_failures();
        if !self.physics_ids.is_empty() && time_us > self.last_physics_us {
            let dt = time_us.saturating_sub(self.last_physics_us);
            self.world.step(dt, self.spice.circuit_mut());
            self.last_physics_us = time_us;
            self.spice.solve_at(time_us);
            self.electrical_failures
                .extend(self.spice.electrical_failures());
        }
    }

    fn capture_telemetry(&self) -> ElectricalTelemetry {
        let mut pin_voltages = BTreeMap::new();
        for (board_id, pin) in &self.watched_board_pins {
            let key = format!("{board_id}.{pin}");
            let voltage = if let Some(override_lvl) = self
                .direct_digital_overrides
                .get(&(board_id.clone(), pin.clone()))
            {
                match override_lvl {
                    ElectricalDigitalLevel::High => 5.0,
                    ElectricalDigitalLevel::Low => 0.0,
                    ElectricalDigitalLevel::Indeterminate => 2.5,
                }
            } else {
                self.spice.circuit().terminal_voltage(board_id, pin)
            };
            if voltage.is_finite() {
                pin_voltages.insert(key, voltage);
            }
        }

        let mut components = BTreeMap::new();
        for (id, profile) in &self.component_profiles {
            let probe_id = if profile == "signal-pilot-lamp" {
                format!("{id}__lamp_led")
            } else {
                id.clone()
            };
            if !self.spice.circuit().component_solution_is_valid(&probe_id) {
                continue;
            }
            let vs = self.spice.circuit().visual_state(&probe_id);
            components.insert(
                id.clone(),
                ComponentTelemetry {
                    luminosity: vs.luminosity,
                    burned: vs.burned,
                    energized: vs.energized || vs.luminosity > 0.05,
                    current_ma: vs.current_a * 1_000.0,
                    power_mw: vs.power_w * 1_000.0,
                },
            );
        }

        let mut physics = BTreeMap::new();
        for id in &self.physics_ids {
            if let Some(vis) = self.world.visual_state(id)
                && !vis.scalars.is_empty()
            {
                physics.insert(id.clone(), vis.scalars);
            }
        }

        let mut displays = BTreeMap::new();
        for (id, lcd) in &self.displays {
            let mut lines = Vec::with_capacity(lcd.rows());
            for row in 0..lcd.rows() {
                lines.push(lcd.line_text(row));
            }
            displays.insert(id.clone(), lines);
        }

        let mut fault_set = BTreeSet::new();
        for fault in self.spice.all_faults() {
            fault_set.insert(format_electrical_fault(&fault));
        }

        ElectricalTelemetry {
            pin_voltages,
            components,
            physics,
            displays,
            faults: fault_set.into_iter().collect(),
        }
    }
}

fn format_electrical_fault(fault: &ElectricalFault) -> String {
    let detail = match &fault.kind {
        FaultKind::ShortCircuit { current_a, limit_a } => {
            format!("short circuit ({current_a:.2} A > {limit_a:.2} A)")
        }
        FaultKind::PinOvervoltage {
            pin,
            voltage_v,
            v_abs_max_v,
            v_abs_min_v,
        } => {
            format!(
                "pin `{pin}` overvoltage ({voltage_v:.2} V outside [{v_abs_min_v:.1}, {v_abs_max_v:.1}] V)"
            )
        }
        FaultKind::PinOvercurrent {
            pin,
            current_a,
            limit_a,
        } => {
            format!(
                "pin `{pin}` overcurrent ({:.1} mA > {:.1} mA)",
                current_a * 1_000.0,
                limit_a * 1_000.0
            )
        }
        FaultKind::LedBurned {
            forward_current_a,
            i_max_a,
        } => {
            format!(
                "LED burned ({:.1} mA > {:.1} mA max)",
                forward_current_a * 1_000.0,
                i_max_a * 1_000.0
            )
        }
        FaultKind::LedReverseBreakdown {
            reverse_voltage_v,
            v_br_v,
        } => {
            format!("LED reverse breakdown ({reverse_voltage_v:.1} V > {v_br_v:.1} V)")
        }
        FaultKind::ResistorOverpower { power_w, p_rated_w } => {
            format!("resistor overpower ({power_w:.2} W > {p_rated_w:.2} W)")
        }
        FaultKind::ConvergenceFailure { island_index } => {
            format!("MNA convergence failure on island #{island_index}")
        }
    };
    format!("ERROR[E_CIRCUIT]: {}: {detail}", fault.instance_id)
}

/// Composes circuit models, wired UART and plant models for both execution entry points.
#[derive(Clone)]
pub struct RuntimeBackend {
    state: Arc<Mutex<RuntimeState>>,
}

impl RuntimeBackend {
    /// Builds the composed backend and installs the kernel over the same validated project.
    pub fn install(
        project: &ValidatedProject<'_>,
        config: KernelConfig,
        timeline: InputTimeline,
    ) -> Result<(SimKernel, Self), String> {
        let backend = Self {
            state: Arc::new(Mutex::new(RuntimeState::from_project(project)?)),
        };
        let kernel = SimKernel::from_validated_project(
            project,
            config,
            timeline,
            Some(Box::new(backend.clone())),
        )
        .map_err(|error| error.to_string())?;
        Ok((kernel, backend))
    }

    #[must_use]
    pub fn telemetry(&self) -> ElectricalTelemetry {
        self.with_state(|state| state.capture_telemetry())
    }

    #[must_use]
    pub fn take_serial(&self) -> Vec<String> {
        self.with_state(|state| {
            state
                .serial_log
                .as_mut()
                .map(std::mem::take)
                .unwrap_or_default()
        })
    }

    /// Disables the extra serial capture for callers that consume only the kernel trace.
    pub fn discard_serial_output(&self) {
        self.with_state(|state| state.serial_log = None);
    }

    /// Model coverage diagnostics, with one entry per unsupported function.
    #[must_use]
    pub fn notices(&self) -> Vec<String> {
        self.with_state(|state| state.notices.iter().cloned().collect())
    }

    pub fn inject_serial(&self, board_id: &str, payload: String) {
        self.with_state(|state| {
            state
                .injected_serial_rx
                .entry(board_id.to_owned())
                .or_default()
                .push(payload)
        });
    }

    fn with_state<R>(&self, f: impl FnOnce(&mut RuntimeState) -> R) -> R {
        match self.state.lock() {
            Ok(mut guard) => f(&mut guard),
            Err(poisoned) => f(&mut poisoned.into_inner()),
        }
    }
}

impl ElectricalBackend for RuntimeBackend {
    fn set_board_digital_out(&mut self, board_id: &str, pin: &str, high: bool) {
        self.with_state(|st| st.spice.set_board_digital_out(board_id, pin, high));
    }

    fn set_board_analog_out(&mut self, board_id: &str, pin: &str, analog: i32) {
        self.with_state(|st| st.spice.set_board_analog_out(board_id, pin, analog));
    }

    fn set_board_pwm_out(&mut self, board_id: &str, pin: &str, duty: u32) {
        self.with_state(|st| st.spice.set_board_pwm_out(board_id, pin, duty));
    }

    fn set_external_digital(&mut self, instance: &str, port: &str, level: ElectricalDigitalLevel) {
        self.with_state(|st| {
            if st.board_ids.contains(instance) {
                st.direct_digital_overrides
                    .insert((instance.to_owned(), port.to_owned()), level);
            } else {
                let pressed = matches!(level, ElectricalDigitalLevel::High);
                let closed = if st.nc_switch_ids.contains(instance) {
                    !pressed
                } else {
                    pressed
                };
                let eff = if closed {
                    ElectricalDigitalLevel::High
                } else {
                    ElectricalDigitalLevel::Low
                };
                st.spice.set_external_digital(instance, port, eff);
            }
        });
    }

    fn clear_external_digital(&mut self, instance: &str, port: &str) {
        self.with_state(|st| {
            if st.board_ids.contains(instance) {
                st.direct_digital_overrides
                    .remove(&(instance.to_owned(), port.to_owned()));
            } else if st.nc_switch_ids.contains(instance) {
                st.spice
                    .set_external_digital(instance, port, ElectricalDigitalLevel::High);
            } else {
                st.spice.clear_external_digital(instance, port);
            }
        });
    }

    fn set_external_analog(&mut self, instance: &str, port: &str, reading: AnalogReading) {
        self.with_state(|st| {
            if st.board_ids.contains(instance) {
                st.direct_analog_overrides
                    .insert((instance.to_owned(), port.to_owned()), reading);
            } else {
                st.spice.set_external_analog(instance, port, reading);
            }
        });
    }

    fn solve_at(&mut self, time_us: u64) {
        self.with_state(|st| st.solve_to(time_us));
    }

    fn electrical_failures(&self) -> Vec<ElectricalFailure> {
        self.with_state(|st| st.electrical_failures.clone())
    }

    fn input_solution_is_valid(&self, board_id: &str, pin: &str) -> bool {
        self.with_state(|st| st.spice.input_solution_is_valid(board_id, pin))
    }

    fn read_board_digital_in(&self, board_id: &str, pin: &str) -> ElectricalDigitalLevel {
        self.with_state(|st| {
            if !st.spice.input_solution_is_valid(board_id, pin) {
                return ElectricalDigitalLevel::Indeterminate;
            }
            if let Some(&lvl) = st
                .direct_digital_overrides
                .get(&(board_id.to_owned(), pin.to_owned()))
            {
                return lvl;
            }
            let level = st.spice.read_board_digital_in(board_id, pin);
            if matches!(level, ElectricalDigitalLevel::Indeterminate) {
                match st
                    .board_pulls
                    .get(&(board_id.to_owned(), pin.to_owned()))
                    .copied()
                    .unwrap_or(PullMode::None)
                {
                    PullMode::PullUp => ElectricalDigitalLevel::High,
                    PullMode::PullDown => ElectricalDigitalLevel::Low,
                    PullMode::None => ElectricalDigitalLevel::Indeterminate,
                }
            } else {
                level
            }
        })
    }

    fn read_board_analog_in(&self, board_id: &str, pin: &str) -> AnalogReading {
        self.with_state(|st| {
            if !st.spice.input_solution_is_valid(board_id, pin) {
                return st.spice.read_board_analog_in(board_id, pin);
            }
            if let Some(reading) = st
                .direct_analog_overrides
                .get(&(board_id.to_owned(), pin.to_owned()))
                .copied()
            {
                return reading;
            }
            st.spice.read_board_analog_in(board_id, pin)
        })
    }

    fn next_electrical_event_us(&self) -> Option<u64> {
        self.with_state(|st| {
            let physics_next = if st.physics_ids.is_empty() {
                None
            } else {
                st.last_physics_us.checked_add(PLANT_STEP_US)
            };
            [
                st.spice.next_electrical_event_us(),
                st.uart.next_arrival_us(),
                physics_next,
            ]
            .into_iter()
            .flatten()
            .min()
        })
    }

    fn board_uart_send(
        &mut self,
        board_id: &str,
        channel: &str,
        payload: &str,
        time_us: u64,
    ) -> bool {
        self.with_state(|st| {
            if let Some(serial) = &mut st.serial_log {
                serial.push(payload.to_owned());
            }
            let node_id = st
                .uart_nodes_by_board
                .get(&(board_id.to_owned(), channel.to_ascii_lowercase()))
                .cloned();
            if let Some(node) = node_id {
                let _ = st.uart.write_str(&node, payload, &st.topology, time_us);
            } else {
                st.notices.insert(format!(
                    "Board `{board_id}` has no wired model for UART channel `{channel}`"
                ));
            }
            true
        })
    }

    fn board_uart_recv(&mut self, board_id: &str, channel: &str) -> Option<String> {
        self.with_state(|st| {
            if let Some(queue) = st.injected_serial_rx.get_mut(board_id)
                && !queue.is_empty()
            {
                return Some(queue.remove(0));
            }
            let node_id = st
                .uart_nodes_by_board
                .get(&(board_id.to_owned(), channel.to_ascii_lowercase()))
                .cloned()?;
            if let Some(line) = st.uart.read_line(&node_id) {
                return Some(line);
            }
            let bytes = st.uart.read_available(&node_id);
            if bytes.is_empty() {
                None
            } else {
                Some(String::from_utf8_lossy(&bytes).into_owned())
            }
        })
    }

    fn board_display_print(&mut self, board_id: &str, target: &str, text: &str) {
        self.with_state(|st| {
            let key = if st.displays.contains_key(target) {
                target.to_owned()
            } else {
                format!("{board_id}.{target}")
            };
            let lcd = st
                .displays
                .entry(key)
                .or_insert_with(|| LcdCharFramebuffer::hd44780_16x2(0x27));
            let _ = lcd.print_str(text);
        });
    }

    fn drain_comm_events(&mut self) -> Vec<(String, String)> {
        self.with_state(|st| {
            let mut events = Vec::new();
            for node_id in st.uart.drain_rx_notifications() {
                if let Some((board_id, bus_ids)) = st.uart_node_to_board.get(&node_id) {
                    events.extend(
                        bus_ids
                            .iter()
                            .map(|bus_id| (board_id.clone(), bus_id.clone())),
                    );
                }
            }
            events
        })
    }
}
