//! Live simulation on its own thread (`DESIGN.md` §2, §5.5).
//!
//! The UI thread only sends Play, Pause, Step, Reset, and external actuator
//! inputs. The worker owns a [`SimKernel`] backed by the real multi-domain
//! stack — [`SpiceCircuitBackend`] (MNA electrical solver), [`UartBus`] +
//! [`BusTopology`] (wired bus framing), [`PhysicsWorld`] (pneumatic, thermal,
//! and tank plants), and [`LcdCharFramebuffer`] (character displays) —
//! publishing `Arc<SimSnapshot>`, `Arc<ElectricalTelemetry>`, and newly
//! emitted UART/diagnostic lines. Idle and paused runs do not request frames
//! and `Load` does not emit an unsolicited live snapshot while idle.

use dendri_ast::{AnalogStatus, HardwareKind, Project, PullMode};
use dendri_bus::{BusTopology, UartBus, UartEndpointConfig};
use dendri_circuit::{
    ComponentSpec, ElectricalFault, FaultKind, ResistorParams, SpiceCircuitBackend, SwitchParams,
};
use dendri_physics::{
    DoubleActingCylinder, DoubleActingCylinderParams, FluidTank, FluidTankParams,
    LcdCharFramebuffer, LimitSwitch, LimitSwitchParams, PhysicsWorld, PneumaticValve52,
    PneumaticValve52Params, ThermalChamber, ThermalChamberParams,
};
use dendri_sim_kernel::{
    ElectricalBackend, InputTimeline, KernelConfig, SimKernel, SimSnapshot, StimulusEvent,
    StimulusKind,
};
use dendri_vm::{AnalogReading, ElectricalDigitalLevel, TraceEventKind};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::mpsc::{self, Receiver, RecvError, Sender, TryRecvError};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

/// One simulation slice while Play or Step is active, in microseconds.
const STEP_US: u64 = 20_000;
const PACE: Duration = Duration::from_millis(16);

/// Real-time electrical & visual readout for one circuit component instance.
#[derive(Debug, Clone, Default)]
pub(super) struct ComponentTelemetry {
    pub(super) luminosity: f64,
    pub(super) burned: bool,
    pub(super) energized: bool,
    pub(super) current_ma: f64,
    pub(super) power_mw: f64,
}

/// Immutable electrical, physical, and display telemetry captured per frame.
#[derive(Debug, Clone, Default)]
pub(super) struct ElectricalTelemetry {
    /// Solved node voltages (V) keyed by `"<board_id>.<pin>"`.
    pub(super) pin_voltages: BTreeMap<String, f64>,
    /// Solved electrical/visual states keyed by component instance ID.
    pub(super) components: BTreeMap<String, ComponentTelemetry>,
    /// Solved physical plant readouts keyed by component ID -> signal -> value.
    pub(super) physics: BTreeMap<String, BTreeMap<String, f64>>,
    /// Live HD44780 LCD framebuffer lines keyed by display target ID.
    pub(super) displays: BTreeMap<String, Vec<String>>,
    /// Active electrical faults detected by the SPICE solver.
    pub(super) faults: Vec<String>,
}

enum SimCmd {
    Load(Box<Project>),
    Clear,
    Play,
    Pause,
    Step,
    Reset,
    SetExternalDigital {
        instance: String,
        port: String,
        high: bool,
    },
    ClearExternalDigital {
        instance: String,
        port: String,
    },
    SetExternalAnalog {
        instance: String,
        port: String,
        normalized: f64,
    },
    SetPotentiometer {
        instance: String,
        wiper: f64,
    },
    SetPressureSensor {
        instance: String,
        bar: f64,
        max_bar: f64,
    },
    SendSerial {
        board_id: String,
        payload: String,
    },
    Shutdown,
}

pub(super) struct LivePoll {
    pub(super) snapshot: Option<Arc<SimSnapshot>>,
    pub(super) telemetry: Option<Arc<ElectricalTelemetry>>,
    pub(super) fault: Option<String>,
    pub(super) serial: Vec<String>,
    pub(super) diagnostics: Vec<String>,
    pub(super) reset_logs: bool,
}

struct Slot {
    snap: Option<Arc<SimSnapshot>>,
    telemetry: Option<Arc<ElectricalTelemetry>>,
    seq: u64,
    fault: Option<String>,
    serial: Vec<String>,
    diagnostics: Vec<String>,
    reset_logs: bool,
}

/// Shared worker-local multi-domain state (no cross-thread contention; lives on sim worker).
struct LiveState {
    spice: SpiceCircuitBackend,
    topology: BusTopology,
    uart: UartBus,
    uart_nodes_by_board: BTreeMap<(String, String), String>,
    uart_node_to_board: BTreeMap<String, (String, String)>,
    injected_serial_rx: BTreeMap<String, Vec<String>>,
    world: PhysicsWorld,
    physics_ids: Vec<String>,
    last_physics_us: u64,
    displays: BTreeMap<String, LcdCharFramebuffer>,
    serial_log: Vec<String>,
    direct_digital_overrides: BTreeMap<(String, String), ElectricalDigitalLevel>,
    direct_analog_overrides: BTreeMap<(String, String), AnalogReading>,
    board_ids: BTreeSet<String>,
    board_pulls: BTreeMap<(String, String), PullMode>,
    nc_switch_ids: BTreeSet<String>,
    watched_board_pins: Vec<(String, String)>,
    component_profiles: Vec<(String, String)>,
}

impl LiveState {
    fn from_project(project: &Project) -> Result<Self, String> {
        let mut spice =
            SpiceCircuitBackend::from_project_headless(project).map_err(|err| err.to_string())?;
        let topology = BusTopology::from_project(project).unwrap_or_default();
        let mut uart = UartBus::new();
        let mut uart_nodes_by_board = BTreeMap::new();
        let mut uart_node_to_board = BTreeMap::new();
        let mut board_ids = BTreeSet::new();
        let mut board_pulls = BTreeMap::new();
        let mut watched_pin_set: BTreeSet<(String, String)> = BTreeSet::new();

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
            let (tx_port, rx_port) = match (uart_tx_pin, uart_rx_pin) {
                (Some(tx), Some(rx)) => (tx, rx),
                _ if board.profile.contains("uno") => ("D1".to_owned(), "D0".to_owned()),
                _ => ("TX".to_owned(), "RX".to_owned()),
            };
            let node_id = format!("{}:UART0", board.id);
            let _ = uart.register_endpoint(UartEndpointConfig::standard_8n1(
                node_id.clone(),
                board.id.clone(),
                tx_port,
                rx_port,
                9_600,
            ));
            uart_nodes_by_board.insert((board.id.clone(), "UART0".to_owned()), node_id.clone());
            uart_nodes_by_board.insert((board.id.clone(), "Serial".to_owned()), node_id.clone());
            uart_node_to_board.insert(node_id, (board.id.clone(), "UART0".to_owned()));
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

        for comp in &project.components {
            component_profiles.push((comp.id.clone(), comp.profile.clone()));
            if comp.profile == "cmd-pushbutton-nc-stop" {
                nc_switch_ids.insert(comp.id.clone());
            }
            if comp.profile.contains("lcd") {
                displays.insert(comp.id.clone(), LcdCharFramebuffer::hd44780_16x2(0x27));
            }

            let parse_f64 = |key: &str, default: f64| -> f64 {
                comp.params
                    .get(key)
                    .and_then(|s| s.parse::<f64>().ok())
                    .unwrap_or(default)
            };
            let parse_bool = |key: &str, default: bool| -> bool {
                comp.params
                    .get(key)
                    .and_then(|s| s.parse::<bool>().ok())
                    .unwrap_or(default)
            };

            match comp.profile.as_str() {
                "pneu-valve-5-2" => {
                    let bistable = parse_bool("bistable", false);
                    let supply_bar = parse_f64("supply_bar", 6.0);
                    let coil_r = parse_f64("coil_r_ohm", 576.0);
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
                "pneu-cylinder-da" => {
                    let mut params = DoubleActingCylinderParams::default();
                    params.stroke_mm = parse_f64("stroke_mm", params.stroke_mm);
                    params.bore_mm = parse_f64("bore_mm", params.bore_mm);
                    world.add_component(&comp.id, Box::new(DoubleActingCylinder::new(params)));
                    physics_ids.push(comp.id.clone());
                    cylinder_ids.push(comp.id.clone());
                }
                "sensor-limit-switch" => {
                    let trigger_norm = parse_f64("trigger_position_norm", 1.0);
                    let normally_closed = parse_bool("normally_closed", false);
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
                "thermal-chamber" => {
                    let params = ThermalChamberParams::default();
                    world.add_component(&comp.id, Box::new(ThermalChamber::new(params)));
                    physics_ids.push(comp.id.clone());
                }
                "fluid-tank" => {
                    let params = FluidTankParams::default();
                    world.add_component(&comp.id, Box::new(FluidTank::new(params)));
                    physics_ids.push(comp.id.clone());
                }
                _ => {}
            }
        }

        // Link paired pneumatic valves -> cylinders and cylinders -> limit switches.
        if let (Some(valve), Some(cyl)) = (valve_ids.first(), cylinder_ids.first()) {
            world.add_link(valve, "pressure_a", cyl, "pressure_a");
            world.add_link(valve, "pressure_b", cyl, "pressure_b");
        }
        if let Some(default_cyl) = cylinder_ids.first() {
            for comp in &project.components {
                if comp.profile == "sensor-limit-switch" {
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
            displays,
            serial_log: Vec::new(),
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
        if !self.physics_ids.is_empty() && time_us > self.last_physics_us {
            let dt = time_us.saturating_sub(self.last_physics_us);
            self.world.step(dt, self.spice.circuit_mut());
            self.last_physics_us = time_us;
            self.spice.solve_at(time_us);
        }
    }

    fn capture_telemetry(&mut self, time_us: u64) -> ElectricalTelemetry {
        self.solve_to(time_us);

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
            pin_voltages.insert(key, voltage);
        }

        let mut components = BTreeMap::new();
        for (id, profile) in &self.component_profiles {
            let probe_id = if profile == "signal-pilot-lamp" {
                format!("{id}__lamp_led")
            } else {
                id.clone()
            };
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

struct LiveBackend {
    state: Arc<Mutex<LiveState>>,
}

impl LiveBackend {
    fn with_state<R>(&self, f: impl FnOnce(&mut LiveState) -> R) -> R {
        match self.state.lock() {
            Ok(mut guard) => f(&mut guard),
            Err(poisoned) => f(&mut poisoned.into_inner()),
        }
    }
}

impl ElectricalBackend for LiveBackend {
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

    fn read_board_digital_in(&self, board_id: &str, pin: &str) -> ElectricalDigitalLevel {
        self.with_state(|st| {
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
            let spice_next = st.spice.next_electrical_event_us();
            let uart_next = st.uart.next_arrival_us();
            match (spice_next, uart_next) {
                (Some(a), Some(b)) => Some(a.min(b)),
                (Some(a), None) => Some(a),
                (None, Some(b)) => Some(b),
                (None, None) => None,
            }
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
            st.serial_log.push(payload.to_owned());
            let node_id = st
                .uart_nodes_by_board
                .get(&(board_id.to_owned(), channel.to_owned()))
                .or_else(|| {
                    st.uart_nodes_by_board
                        .get(&(board_id.to_owned(), "UART0".to_owned()))
                })
                .cloned();
            if let Some(node) = node_id {
                let _ = st.uart.write_str(&node, payload, &st.topology, time_us);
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
                .get(&(board_id.to_owned(), channel.to_owned()))
                .or_else(|| {
                    st.uart_nodes_by_board
                        .get(&(board_id.to_owned(), "UART0".to_owned()))
                })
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
                if let Some((board_id, bus_id)) = st.uart_node_to_board.get(&node_id) {
                    events.push((board_id.clone(), bus_id.clone()));
                }
            }
            events
        })
    }
}

struct RunningKernel {
    kernel: SimKernel,
    state: Arc<Mutex<LiveState>>,
    seen_diags: usize,
    seen_faults: BTreeSet<String>,
}

pub(super) struct LiveSim {
    tx: Option<Sender<SimCmd>>,
    slot: Arc<Mutex<Slot>>,
    ctx: Arc<Mutex<Option<egui::Context>>>,
    join: Option<JoinHandle<()>>,
    generation: u64,
    seen: u64,
}

impl LiveSim {
    pub(super) fn new() -> Self {
        let slot = Arc::new(Mutex::new(Slot {
            snap: None,
            telemetry: None,
            seq: 0,
            fault: None,
            serial: Vec::new(),
            diagnostics: Vec::new(),
            reset_logs: false,
        }));
        let ctx = Arc::new(Mutex::new(None));
        let (tx, rx) = mpsc::channel();
        let slot_thread = Arc::clone(&slot);
        let ctx_thread = Arc::clone(&ctx);
        let join = thread::Builder::new()
            .name("dendri-sim-worker".to_owned())
            .spawn(move || worker(rx, slot_thread, ctx_thread))
            .ok();
        Self {
            tx: join.as_ref().map(|_| tx),
            slot,
            ctx,
            join,
            generation: u64::MAX,
            seen: 0,
        }
    }

    pub(super) fn generation(&self) -> u64 {
        self.generation
    }

    pub(super) fn set_repaint(&self, ctx: egui::Context) {
        match self.ctx.lock() {
            Ok(mut guard) => *guard = Some(ctx),
            Err(poisoned) => *poisoned.into_inner() = Some(ctx),
        }
    }

    pub(super) fn load(&mut self, project: Project, generation: u64) {
        self.generation = generation;
        self.send(SimCmd::Load(Box::new(project)));
    }

    pub(super) fn clear(&mut self, generation: u64) {
        self.generation = generation;
        self.send(SimCmd::Clear);
    }

    pub(super) fn play(&self) {
        self.send(SimCmd::Play);
    }

    pub(super) fn pause(&self) {
        self.send(SimCmd::Pause);
    }

    pub(super) fn step(&self) {
        self.send(SimCmd::Step);
    }

    pub(super) fn reset(&self) {
        self.send(SimCmd::Reset);
    }

    pub(super) fn set_external_digital(&self, instance: &str, port: &str, high: bool) {
        self.send(SimCmd::SetExternalDigital {
            instance: instance.to_owned(),
            port: port.to_owned(),
            high,
        });
    }

    pub(super) fn clear_external_digital(&self, instance: &str, port: &str) {
        self.send(SimCmd::ClearExternalDigital {
            instance: instance.to_owned(),
            port: port.to_owned(),
        });
    }

    pub(super) fn set_external_analog(&self, instance: &str, port: &str, normalized: f64) {
        self.send(SimCmd::SetExternalAnalog {
            instance: instance.to_owned(),
            port: port.to_owned(),
            normalized: normalized.clamp(0.0, 1.0),
        });
    }

    pub(super) fn set_potentiometer(&self, instance: &str, wiper: f64) {
        self.send(SimCmd::SetPotentiometer {
            instance: instance.to_owned(),
            wiper: wiper.clamp(0.0, 1.0),
        });
    }

    pub(super) fn set_pressure_sensor(&self, instance: &str, bar: f64, max_bar: f64) {
        self.send(SimCmd::SetPressureSensor {
            instance: instance.to_owned(),
            bar,
            max_bar,
        });
    }

    pub(super) fn send_serial(&self, board_id: &str, payload: &str) {
        self.send(SimCmd::SendSerial {
            board_id: board_id.to_owned(),
            payload: payload.to_owned(),
        });
    }

    pub(super) fn poll(&mut self) -> LivePoll {
        let mut guard = match self.slot.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        let (snapshot, telemetry) = if guard.seq != self.seen {
            self.seen = guard.seq;
            (guard.snap.clone(), guard.telemetry.clone())
        } else {
            (None, None)
        };
        let fault = guard.fault.take();
        let serial = std::mem::take(&mut guard.serial);
        let diagnostics = std::mem::take(&mut guard.diagnostics);
        let reset_logs = std::mem::replace(&mut guard.reset_logs, false);
        LivePoll {
            snapshot,
            telemetry,
            fault,
            serial,
            diagnostics,
            reset_logs,
        }
    }

    fn send(&self, cmd: SimCmd) {
        if let Some(tx) = &self.tx {
            let _ = tx.send(cmd);
        }
    }
}

impl Drop for LiveSim {
    fn drop(&mut self) {
        if let Some(tx) = &self.tx {
            let _ = tx.send(SimCmd::Shutdown);
        }
        if let Some(handle) = self.join.take() {
            let _ = handle.join();
        }
    }
}

fn worker(rx: Receiver<SimCmd>, slot: Arc<Mutex<Slot>>, ctx: Arc<Mutex<Option<egui::Context>>>) {
    let mut project: Option<Project> = None;
    let mut active: Option<RunningKernel> = None;
    let mut running = false;
    loop {
        let incoming = if running {
            match rx.try_recv() {
                Ok(cmd) => Some(cmd),
                Err(TryRecvError::Empty) => None,
                Err(TryRecvError::Disconnected) => return,
            }
        } else {
            match rx.recv() {
                Ok(cmd) => Some(cmd),
                Err(RecvError) => return,
            }
        };
        if let Some(cmd) = incoming {
            match cmd {
                SimCmd::Shutdown => return,
                SimCmd::Clear => {
                    running = false;
                    project = None;
                    active = None;
                    clear_slot_logs(&slot);
                }
                SimCmd::Load(next) => {
                    running = false;
                    clear_slot_logs(&slot);
                    // Build the kernel ready for Play/Step without publishing a live
                    // snapshot while RunState is Idle.
                    active = install(&next, &slot, &ctx, false);
                    project = Some(*next);
                }
                SimCmd::Play => {
                    if active.is_none()
                        && let Some(current) = project.as_ref()
                    {
                        active = install(current, &slot, &ctx, false);
                    }
                    running = active.is_some();
                }
                SimCmd::Pause => running = false,
                SimCmd::Step => {
                    running = false;
                    if active.is_none()
                        && let Some(current) = project.as_ref()
                    {
                        active = install(current, &slot, &ctx, false);
                    }
                    if let Some(rk) = active.as_mut() {
                        let _ = step_once(rk, &slot, &ctx);
                    }
                }
                SimCmd::Reset => {
                    running = false;
                    clear_slot_logs(&slot);
                    active = project
                        .as_ref()
                        .and_then(|current| install(current, &slot, &ctx, true));
                }
                SimCmd::SetExternalDigital {
                    instance,
                    port,
                    high,
                } => {
                    if let Some(rk) = active.as_mut() {
                        let level = if high {
                            ElectricalDigitalLevel::High
                        } else {
                            ElectricalDigitalLevel::Low
                        };
                        rk.kernel.schedule_stimulus(StimulusEvent {
                            time_us: rk.kernel.time_us(),
                            instance,
                            port,
                            kind: StimulusKind::Digital(level),
                        });
                    }
                }
                SimCmd::ClearExternalDigital { instance, port } => {
                    if let Some(rk) = active.as_mut() {
                        rk.kernel.schedule_stimulus(StimulusEvent {
                            time_us: rk.kernel.time_us(),
                            instance,
                            port,
                            kind: StimulusKind::ReleaseDigital,
                        });
                    }
                }
                SimCmd::SetExternalAnalog {
                    instance,
                    port,
                    normalized,
                } => {
                    if let Some(rk) = active.as_mut() {
                        let analog = (normalized.clamp(0.0, 1.0)
                            * (dendri_ast::ASL_ANALOG_FULL_SCALE as f64))
                            .round() as i32;
                        rk.kernel.schedule_stimulus(StimulusEvent {
                            time_us: rk.kernel.time_us(),
                            instance,
                            port,
                            kind: StimulusKind::Analog(AnalogReading {
                                analog,
                                status: AnalogStatus::Ok,
                            }),
                        });
                    }
                }
                SimCmd::SetPotentiometer { instance, wiper } => {
                    if let Some(rk) = active.as_mut() {
                        let analog = (wiper.clamp(0.0, 1.0)
                            * (dendri_ast::ASL_ANALOG_FULL_SCALE as f64))
                            .round() as i32;
                        rk.kernel.schedule_stimulus(StimulusEvent {
                            time_us: rk.kernel.time_us(),
                            instance,
                            port: "W".to_owned(),
                            kind: StimulusKind::Analog(AnalogReading {
                                analog,
                                status: AnalogStatus::Ok,
                            }),
                        });
                    }
                }
                SimCmd::SetPressureSensor {
                    instance,
                    bar,
                    max_bar,
                } => {
                    if let Some(rk) = active.as_mut() {
                        let frac = (bar / max_bar.max(1e-6)).clamp(0.0, 1.0);
                        let analog =
                            (frac * (dendri_ast::ASL_ANALOG_FULL_SCALE as f64)).round() as i32;
                        rk.kernel.schedule_stimulus(StimulusEvent {
                            time_us: rk.kernel.time_us(),
                            instance,
                            port: "OUT".to_owned(),
                            kind: StimulusKind::Analog(AnalogReading {
                                analog,
                                status: AnalogStatus::Ok,
                            }),
                        });
                    }
                }
                SimCmd::SendSerial { board_id, payload } => {
                    if let Some(rk) = active.as_mut() {
                        match rk.state.lock() {
                            Ok(mut st) => st
                                .injected_serial_rx
                                .entry(board_id.clone())
                                .or_default()
                                .push(payload),
                            Err(poisoned) => poisoned
                                .into_inner()
                                .injected_serial_rx
                                .entry(board_id.clone())
                                .or_default()
                                .push(payload),
                        }
                        let _ = rk.kernel.dispatch_comm_event(&board_id, "UART0");
                    }
                }
            }
            continue;
        }
        let Some(rk) = active.as_mut() else {
            running = false;
            continue;
        };
        if !step_once(rk, &slot, &ctx) {
            running = false;
        }
        thread::sleep(PACE);
    }
}

fn clear_slot_logs(slot: &Mutex<Slot>) {
    with_slot(slot, |guard| {
        guard.serial.clear();
        guard.diagnostics.clear();
        guard.reset_logs = true;
    });
}

fn install(
    project: &Project,
    slot: &Mutex<Slot>,
    ctx: &Mutex<Option<egui::Context>>,
    publish_initial: bool,
) -> Option<RunningKernel> {
    let live_state = match LiveState::from_project(project) {
        Ok(state) => Arc::new(Mutex::new(state)),
        Err(err) => {
            if publish_initial {
                note(slot, err, ctx);
            }
            return None;
        }
    };
    let backend = LiveBackend {
        state: Arc::clone(&live_state),
    };
    match SimKernel::with_backend(
        project,
        KernelConfig::default(),
        InputTimeline::new(),
        Box::new(backend),
    ) {
        Ok(kernel) => {
            let mut rk = RunningKernel {
                kernel,
                state: live_state,
                seen_diags: 0,
                seen_faults: BTreeSet::new(),
            };
            if publish_initial {
                publish(&mut rk, slot, ctx);
            }
            Some(rk)
        }
        Err(err) => {
            if publish_initial {
                note(slot, err.to_string(), ctx);
            }
            None
        }
    }
}

fn step_once(
    rk: &mut RunningKernel,
    slot: &Mutex<Slot>,
    ctx: &Mutex<Option<egui::Context>>,
) -> bool {
    match rk.kernel.step_delta(STEP_US) {
        Ok(()) => {
            publish(rk, slot, ctx);
            true
        }
        Err(err) => {
            publish(rk, slot, ctx);
            note(slot, err.to_string(), ctx);
            false
        }
    }
}

fn publish(rk: &mut RunningKernel, slot: &Mutex<Slot>, ctx: &Mutex<Option<egui::Context>>) {
    let now_us = rk.kernel.time_us();
    let (telemetry, new_serial) = match rk.state.lock() {
        Ok(mut st) => {
            let tel = st.capture_telemetry(now_us);
            let serial = std::mem::take(&mut st.serial_log);
            (tel, serial)
        }
        Err(poisoned) => {
            let mut st = poisoned.into_inner();
            let tel = st.capture_telemetry(now_us);
            let serial = std::mem::take(&mut st.serial_log);
            (tel, serial)
        }
    };
    let snap = Arc::new(rk.kernel.snapshot());
    let all_diags = diagnostic_lines(rk.kernel.trace());
    let mut new_diags = if all_diags.len() > rk.seen_diags {
        all_diags
            .get(rk.seen_diags..)
            .map(<[String]>::to_vec)
            .unwrap_or_default()
    } else {
        Vec::new()
    };
    rk.seen_diags = all_diags.len();

    for fault_msg in &telemetry.faults {
        if rk.seen_faults.insert(fault_msg.clone()) {
            new_diags.push(fault_msg.clone());
        }
    }

    let telemetry = Arc::new(telemetry);
    with_slot(slot, |guard| {
        guard.seq = guard.seq.saturating_add(1);
        guard.snap = Some(snap);
        guard.telemetry = Some(telemetry);
        guard.serial.extend(new_serial);
        guard.diagnostics.extend(new_diags);
    });
    repaint(ctx);
}

fn diagnostic_lines(trace: &dendri_vm::TraceRing) -> Vec<String> {
    let mut lines = Vec::new();
    for event in trace.iter() {
        match &event.kind {
            TraceEventKind::Diagnostic { code, message } => {
                lines.push(format!("{}[{code}]: {message}", code.default_severity()));
            }
            TraceEventKind::DigitalWrite { .. }
            | TraceEventKind::AnalogWrite { .. }
            | TraceEventKind::PwmWrite { .. }
            | TraceEventKind::SfcStepActive { .. }
            | TraceEventKind::UartTx { .. }
            | TraceEventKind::DisplayPrint { .. } => {}
        }
    }
    lines
}

fn note(slot: &Mutex<Slot>, message: String, ctx: &Mutex<Option<egui::Context>>) {
    with_slot(slot, |guard| guard.fault = Some(message));
    repaint(ctx);
}

fn with_slot(slot: &Mutex<Slot>, update: impl FnOnce(&mut Slot)) {
    match slot.lock() {
        Ok(mut guard) => update(&mut guard),
        Err(poisoned) => update(&mut poisoned.into_inner()),
    }
}

fn repaint(ctx: &Mutex<Option<egui::Context>>) {
    let cloned = match ctx.lock() {
        Ok(guard) => guard.clone(),
        Err(poisoned) => poisoned.into_inner().clone(),
    };
    if let Some(ctx) = cloned {
        ctx.request_repaint();
    }
}
