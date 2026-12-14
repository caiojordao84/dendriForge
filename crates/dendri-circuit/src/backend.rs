//! [`SpiceCircuitBackend`] bridging [`crate::Circuit`] into [`dendri_sim_kernel::ElectricalBackend`]
//! with realistic MCU/PLC pin Thevenin/Schmitt boundaries, verified PWM timers (`DEF-001`),
//! exact round-half-even Solver -> ASL ADC conversion (`D6`), and electrical pin fault monitoring
//! (`02-simulation-and-electrical-engine.md` §3.3).

use crate::boundary::{
    BoardElectricalProfile, BoardPinSpec, arduino_uno_r3_electrical, esp32_devkitc_v4_electrical,
    plc_1200_open_1214_electrical, raspberry_pi_pico_electrical, voltage_to_analog_round_half_even,
};
use crate::devices::{
    CapacitorParams, ComponentSpec, CurrentSourceDcParams, DiodeParams, InductorParams,
    PotentiometerParams, ResistorParams, SwitchParams, VoltageSourceDcParams,
};
use crate::pwm::PwmWaveform;
use crate::solver::{Circuit, CircuitError, ElectricalFault, FaultKind};
use dendri_ast::{
    ASL_ANALOG_FULL_SCALE, AnalogStatus, ChannelRange, HardwareKind, Project, PullMode,
};
use dendri_sim_kernel::{ElectricalBackend, ElectricalFailure};
use dendri_vm::{AnalogReading, ElectricalDigitalLevel};
use std::collections::BTreeMap;

/// Board attachment specification for coupling a board's physical pins into a [`Circuit`].
#[derive(Debug, Clone)]
pub struct BoardCircuitSpec {
    pub board_id: String,
    pub profile: BoardElectricalProfile,
    pub pins: Vec<BoardPinSpec>,
}

impl BoardCircuitSpec {
    /// Builds a [`BoardCircuitSpec`] from a validated v2 [`dendri_ast::Board`] and electrical profile.
    #[must_use]
    pub fn from_ast_board(board: &dendri_ast::Board, profile: BoardElectricalProfile) -> Self {
        let mut pins = Vec::with_capacity(board.program.hardware.len());
        for hw in &board.program.hardware {
            let is_output = matches!(
                hw.kind,
                HardwareKind::DigitalOut
                    | HardwareKind::DigitalBidirectional
                    | HardwareKind::AnalogOut
                    | HardwareKind::PwmOut
            );
            let is_analog = matches!(hw.kind, HardwareKind::AnalogIn | HardwareKind::AnalogOut);
            let is_pwm = matches!(hw.kind, HardwareKind::PwmOut);
            pins.push(BoardPinSpec {
                pin: hw.pin.clone(),
                is_output,
                is_analog,
                is_pwm,
                pull: hw.pull,
                analog_range: hw.range.clone(),
            });
        }
        Self {
            board_id: board.id.clone(),
            profile,
            pins,
        }
    }
}

/// Electrical and UART interfaces installed for a supported board profile.
pub struct BoardModel {
    electrical: fn() -> BoardElectricalProfile,
    /// UART0 TX and RX when the ASL program does not declare both pins.
    pub uart0: Option<(&'static str, &'static str)>,
}

const BOARD_MODELS: &[(&str, BoardModel)] = &[
    (
        "arduino-uno-r3",
        BoardModel {
            electrical: arduino_uno_r3_electrical,
            uart0: Some(("D1", "D0")),
        },
    ),
    (
        "esp32-devkitc-v4",
        BoardModel {
            electrical: esp32_devkitc_v4_electrical,
            uart0: None,
        },
    ),
    (
        "plc-1200-open-1214",
        BoardModel {
            electrical: plc_1200_open_1214_electrical,
            uart0: None,
        },
    ),
    (
        "raspberry-pi-pico",
        BoardModel {
            electrical: raspberry_pi_pico_electrical,
            uart0: Some(("GP0", "GP1")),
        },
    ),
];

/// Resolves the model installed for an exact catalog profile ID.
#[must_use]
pub fn board_model(profile_id: &str) -> Option<&'static BoardModel> {
    BOARD_MODELS
        .iter()
        .find(|(id, _)| *id == profile_id)
        .map(|(_, model)| model)
}

/// Model names used by reference fixtures without loaded asset metadata.
#[must_use]
pub fn reference_component_model(profile: &str) -> Option<&'static str> {
    Some(match profile {
        "resistor" => "spice_resistor",
        "led" => "spice_led",
        "diode" => "spice_diode",
        "maker-tactile-4pin" | "cmd-pushbutton-no-start" => "spice_switch_no",
        "cmd-pushbutton-nc-stop" => "spice_switch_nc",
        "potentiometer" => "spice_potentiometer",
        "signal-pilot-lamp" => "signal-pilot-lamp",
        "sensor-pressure-4-20ma" => "spice_current_source_4_20ma",
        "capacitor" => "spice_capacitor",
        "inductor" => "spice_inductor",
        "ground" => "spice_ground",
        "pneu-valve-5-2" => "pneu_valve_5_2",
        "pneu-cylinder-da" => "pneu_cylinder_da",
        "sensor-limit-switch" => "sensor_limit_switch",
        "thermal-chamber" => "thermal_chamber",
        "fluid-tank" => "fluid_tank",
        "lcd-16x2" => "display_lcd_16x2",
        _ => return None,
    })
}

#[derive(Debug, Clone)]
struct AttachedBoard {
    profile: BoardElectricalProfile,
    /// Pin -> synthetic internal voltage source ID for output/PWM/analog-out pins.
    out_sources: BTreeMap<String, String>,
    /// Pin -> configured ADC channel range (falling back to `profile.default_adc_range`).
    analog_ranges: BTreeMap<String, ChannelRange>,
    /// Pin -> active hardware PWM waveform (`DEF-001`) if currently PWM-driven.
    active_pwm: BTreeMap<String, PwmWaveform>,
    /// All monitored physical pins on this board (for overvoltage checks).
    monitored_pins: Vec<String>,
}

/// SPICE-class MNA [`ElectricalBackend`] driving [`dendri_sim_kernel::SimKernel`] (`02` §3.3).
#[derive(Debug, Clone)]
pub struct SpiceCircuitBackend {
    circuit: Circuit,
    boards: BTreeMap<String, AttachedBoard>,
    pin_faults: Vec<ElectricalFault>,
    convergence_failures: BTreeMap<usize, ElectricalFailure>,
    time_us: u64,
}

impl SpiceCircuitBackend {
    /// Creates a new [`SpiceCircuitBackend`] wrapping an already-constructed [`Circuit`].
    #[must_use]
    pub fn new(circuit: Circuit) -> Self {
        Self {
            circuit,
            boards: BTreeMap::new(),
            pin_faults: Vec::new(),
            convergence_failures: BTreeMap::new(),
            time_us: 0,
        }
    }

    /// Borrows the underlying SPICE [`Circuit`] for voltage/current/probe inspection.
    #[must_use]
    pub const fn circuit(&self) -> &Circuit {
        &self.circuit
    }

    /// Mutably borrows the underlying SPICE [`Circuit`] (e.g., to attach probes or extra parts).
    pub fn circuit_mut(&mut self) -> &mut Circuit {
        &mut self.circuit
    }

    /// Returns all active electrical faults across both circuit components and board pins.
    #[must_use]
    pub fn all_faults(&self) -> Vec<ElectricalFault> {
        let mut out = self.circuit.faults().to_vec();
        out.extend(self.pin_faults.iter().cloned());
        out
    }

    /// Attaches a board's power supply (`VCC`, `GND`) and physical pins into the MNA netlist.
    ///
    /// - Connects `(board_id, "GND")` to a board-local `Ground` reference (`0 V`).
    /// - Connects `(board_id, "VCC")` / `(board_id, "5V")` / `(board_id, "24V")` to `logic_high_v`.
    /// - Digital/PWM/Analog outputs couple as Thevenin sources (`V_out`, `pin_r_out_ohm`).
    /// - Digital/Analog inputs couple as `pin_r_in_ohm` in parallel with optional `pullup`/`pulldown`.
    pub fn attach_board(&mut self, spec: BoardCircuitSpec) -> Result<(), CircuitError> {
        let bid = spec.board_id.clone();
        let gnd_comp = format!("__board_{bid}_gnd");
        let vcc_comp = format!("__board_{bid}_vcc");

        self.circuit
            .add_component(&gnd_comp, ComponentSpec::Ground)?;
        self.circuit.connect(&gnd_comp, "GND", &bid, "GND");

        self.circuit.add_component(
            &vcc_comp,
            ComponentSpec::VoltageSourceDc(VoltageSourceDcParams::ideal(spec.profile.logic_high_v)),
        )?;
        self.circuit.connect(&vcc_comp, "NEG", &bid, "GND");
        self.circuit.connect(&vcc_comp, "POS", &bid, "VCC");
        if (spec.profile.logic_high_v - 3.3).abs() < 0.2 {
            self.circuit.connect(&vcc_comp, "POS", &bid, "3V3");
            let vbus_comp = format!("__board_{bid}_5v");
            self.circuit.add_component(
                &vbus_comp,
                ComponentSpec::VoltageSourceDc(VoltageSourceDcParams::ideal(5.0)),
            )?;
            self.circuit.connect(&vbus_comp, "NEG", &bid, "GND");
            self.circuit.connect(&vbus_comp, "POS", &bid, "5V");
            self.circuit.connect(&vbus_comp, "POS", &bid, "VBUS");
        } else if (spec.profile.logic_high_v - 5.0).abs() < 0.2 {
            self.circuit.connect(&vcc_comp, "POS", &bid, "5V");
        } else if (spec.profile.logic_high_v - 24.0).abs() < 0.5 {
            self.circuit.connect(&vcc_comp, "POS", &bid, "24V");
            self.circuit.connect(&vcc_comp, "POS", &bid, "L+");
            self.circuit.connect(&gnd_comp, "GND", &bid, "M");
        }

        let mut out_sources = BTreeMap::new();
        let mut analog_ranges = BTreeMap::new();
        let mut monitored_pins = Vec::new();

        for pin_spec in &spec.pins {
            monitored_pins.push(pin_spec.pin.clone());
            if let Some(range) = &pin_spec.analog_range {
                analog_ranges.insert(pin_spec.pin.clone(), range.clone());
            }

            if pin_spec.is_output {
                let src_id = format!("__pin_{bid}_{}", pin_spec.pin);
                self.circuit.add_component(
                    &src_id,
                    ComponentSpec::VoltageSourceDc(VoltageSourceDcParams {
                        voltage_v: spec.profile.logic_low_v,
                        r_ser_ohm: spec.profile.pin_r_out_ohm.max(1e-3),
                    }),
                )?;
                self.circuit.connect(&src_id, "POS", &bid, &pin_spec.pin);
                self.circuit.connect(&src_id, "NEG", &bid, "GND");
                out_sources.insert(pin_spec.pin.clone(), src_id);
            } else {
                let rin_id = format!("__rin_{bid}_{}", pin_spec.pin);
                let rin_ohm = if pin_spec.is_analog {
                    // Analog voltage inputs (e.g. PLC 0-10 V AI / MCU ADC) are high-impedance
                    // so external 500-ohm 4-20 mA shunts and dividers are not loaded down.
                    spec.profile.pin_r_in_ohm.max(10_000_000.0)
                } else {
                    spec.profile.pin_r_in_ohm.max(100.0)
                };
                self.circuit.add_component(
                    &rin_id,
                    ComponentSpec::Resistor(ResistorParams::with_power(rin_ohm, 10.0)),
                )?;
                self.circuit.connect(&rin_id, "A", &bid, &pin_spec.pin);
                self.circuit.connect(&rin_id, "B", &bid, "GND");

                match pin_spec.pull {
                    PullMode::PullUp => {
                        let rpu_id = format!("__rpu_{bid}_{}", pin_spec.pin);
                        self.circuit.add_component(
                            &rpu_id,
                            ComponentSpec::Resistor(ResistorParams::with_power(
                                spec.profile.pullup_ohm.max(100.0),
                                1.0,
                            )),
                        )?;
                        self.circuit.connect(&rpu_id, "A", &bid, &pin_spec.pin);
                        self.circuit.connect(&rpu_id, "B", &bid, "VCC");
                    }
                    PullMode::PullDown => {
                        let rpd_id = format!("__rpd_{bid}_{}", pin_spec.pin);
                        self.circuit.add_component(
                            &rpd_id,
                            ComponentSpec::Resistor(ResistorParams::with_power(
                                spec.profile.pulldown_ohm.max(100.0),
                                1.0,
                            )),
                        )?;
                        self.circuit.connect(&rpd_id, "A", &bid, &pin_spec.pin);
                        self.circuit.connect(&rpd_id, "B", &bid, "GND");
                    }
                    PullMode::None => {}
                }
            }
        }

        self.boards.insert(
            bid,
            AttachedBoard {
                profile: spec.profile,
                out_sources,
                analog_ranges,
                active_pwm: BTreeMap::new(),
                monitored_pins,
            },
        );
        Ok(())
    }

    /// Builds a complete headless [`SpiceCircuitBackend`] directly from a [`Project`]
    /// (`[[components]]`, `[[boards]]`, and `[[wires]]`), mapping Core Kit component port aliases
    /// (`resistor`: `1`/`2`, `cmd-pushbutton-no-start`: `NO`/`COM`, `cmd-pushbutton-nc-stop`: `NC`/`COM`,
    /// `maker-tactile-4pin`: `1`/`2`, `led`: `A`/`K`, `potentiometer`: `A`/`W`/`B`).
    pub fn from_project_headless(project: &Project) -> Result<Self, CircuitError> {
        Self::from_project_parameters(project, None)
    }

    /// Builds the electrical model using the parameters resolved by the execution gate.
    pub fn from_validated_project(
        project: &dendri_validate::ValidatedProject<'_>,
    ) -> Result<Self, CircuitError> {
        Self::from_project_parameters(project.project(), Some(project))
    }

    fn from_project_parameters(
        project: &Project,
        validated: Option<&dendri_validate::ValidatedProject<'_>>,
    ) -> Result<Self, CircuitError> {
        let mut backend = Self::new(Circuit::default());
        for comp in &project.components {
            let invalid = |error: dendri_validate::ParameterError| CircuitError::InvalidParameter {
                component: comp.id.clone(),
                message: error.message,
            };
            let resolved;
            let parameters = if let Some(values) =
                validated.and_then(|candidate| candidate.parameters(&comp.id))
            {
                values
            } else {
                resolved =
                    dendri_validate::resolve_component_parameters(comp, None).map_err(invalid)?;
                &resolved
            };
            let real = |key: &str, default| parameters.real(key, default).map_err(invalid);
            let boolean = |key: &str, default| parameters.boolean(key, default).map_err(invalid);

            let model = validated
                .and_then(|project| project.component_model(&comp.profile))
                .or_else(|| reference_component_model(&comp.profile));
            match model {
                Some("spice_resistor") => {
                    let r = real("r_ohm", 220.0)?;
                    let p = real("p_rated_w", 0.25)?;
                    backend.circuit.add_component(
                        &comp.id,
                        ComponentSpec::Resistor(ResistorParams::with_power(r, p)),
                    )?;
                    // Alias Core Kit ports `1`/`2` -> primitive `A`/`B`
                    backend.circuit.connect(&comp.id, "1", &comp.id, "A");
                    backend.circuit.connect(&comp.id, "2", &comp.id, "B");
                }
                Some("spice_led") => {
                    let mut led = DiodeParams::led_red();
                    led.i_max_a = real("if_max_a", led.i_max_a)?;
                    led.v_br = real("vr_max_v", led.v_br)?;
                    backend
                        .circuit
                        .add_component(&comp.id, ComponentSpec::Diode(led))?;
                }
                Some("spice_diode") => {
                    backend.circuit.add_component(
                        &comp.id,
                        ComponentSpec::Diode(DiodeParams::silicon_1n4148()),
                    )?;
                }
                Some("spice_switch_no") => {
                    let closed = boolean("pressed", false)?;
                    backend.circuit.add_component(
                        &comp.id,
                        ComponentSpec::Switch(SwitchParams::normally_open(closed)),
                    )?;
                    backend.circuit.connect(&comp.id, "1", &comp.id, "A");
                    backend.circuit.connect(&comp.id, "2", &comp.id, "B");
                    backend.circuit.connect(&comp.id, "NO", &comp.id, "A");
                    backend.circuit.connect(&comp.id, "COM", &comp.id, "B");
                }
                Some("spice_switch_nc") => {
                    let pressed = boolean("pressed", false)?;
                    backend.circuit.add_component(
                        &comp.id,
                        ComponentSpec::Switch(SwitchParams::normally_closed(pressed)),
                    )?;
                    backend.circuit.connect(&comp.id, "NC", &comp.id, "A");
                    backend.circuit.connect(&comp.id, "COM", &comp.id, "B");
                }
                Some("spice_potentiometer") => {
                    let r = real("r_total_ohm", 10_000.0)?;
                    let w = real("wiper", 0.5)?;
                    backend.circuit.add_component(
                        &comp.id,
                        ComponentSpec::Potentiometer(PotentiometerParams {
                            r_total_ohm: r,
                            wiper: w,
                        }),
                    )?;
                }
                Some("signal-pilot-lamp") => {
                    // Declarative composite sub-circuit matching `assets/components/signal-pilot-lamp/profile.toml`:
                    // X1 -> r_limit.A, r_limit.B -> lamp_led.A, lamp_led.K -> X2
                    let r_limit = real("r_limit_ohm", 1_100.0)?;
                    let r_id = format!("{}__r_limit", comp.id);
                    let led_id = format!("{}__lamp_led", comp.id);
                    backend.circuit.add_component(
                        &r_id,
                        ComponentSpec::Resistor(ResistorParams::with_power(r_limit, 1.0)),
                    )?;
                    let mut led = DiodeParams::led_red();
                    led.i_max_a = 0.030;
                    led.v_br = 30.0;
                    backend
                        .circuit
                        .add_component(&led_id, ComponentSpec::Diode(led))?;
                    backend.circuit.connect(&comp.id, "X1", &r_id, "A");
                    backend.circuit.connect(&r_id, "B", &led_id, "A");
                    backend.circuit.connect(&led_id, "K", &comp.id, "X2");
                }
                Some("spice_current_source_4_20ma") => {
                    let current_a = if comp.params.contains_key("current_ma") {
                        real("current_ma", 4.0)? * 1e-3
                    } else {
                        let p = real("pressure_bar", 0.0)?;
                        let p_max = real("max_bar", 10.0)?;
                        let frac = (p / p_max).clamp(0.0, 1.0);
                        0.004 + frac * 0.016
                    };
                    backend.circuit.add_component(
                        &comp.id,
                        ComponentSpec::CurrentSourceDc(CurrentSourceDcParams { current_a }),
                    )?;
                    // Current flows internally IN -> OUT, so tying GND -> IN injects +current_a out of OUT.
                    backend.circuit.connect(&comp.id, "GND", &comp.id, "IN");
                }
                Some("spice_capacitor") => {
                    let c = real("c_f", 1e-6)?;
                    backend.circuit.add_component(
                        &comp.id,
                        ComponentSpec::Capacitor(CapacitorParams::ideal(c)),
                    )?;
                }
                Some("spice_inductor") => {
                    let l = real("l_h", 1e-3)?;
                    let r = real("r_ser_ohm", 0.0)?;
                    backend.circuit.add_component(
                        &comp.id,
                        ComponentSpec::Inductor(InductorParams::new(l, r)),
                    )?;
                }
                Some("spice_ground") => {
                    backend
                        .circuit
                        .add_component(&comp.id, ComponentSpec::Ground)?;
                }
                _ => {
                    // Unmodeled/auxiliary component left as passive wire junction in headless mode
                }
            }
        }
        backend.attach_project_boards_and_wires(project)?;
        Ok(backend)
    }

    /// Attaches all boards and wires from a [`Project`] using reference electrical profiles.
    pub fn attach_project_boards_and_wires(
        &mut self,
        project: &Project,
    ) -> Result<(), CircuitError> {
        for board in &project.boards {
            let model =
                board_model(&board.profile).ok_or_else(|| CircuitError::MissingBoardModel {
                    board: board.id.clone(),
                    profile: board.profile.clone(),
                })?;
            self.attach_board(BoardCircuitSpec::from_ast_board(
                board,
                (model.electrical)(),
            ))?;
        }
        for wire in &project.wires {
            if let (Ok(from_ep), Ok(to_ep)) = (
                dendri_ast::Endpoint::parse(&wire.from),
                dendri_ast::Endpoint::parse(&wire.to),
            ) {
                self.circuit.connect(
                    from_ep.instance_id,
                    from_ep.port_id,
                    to_ep.instance_id,
                    to_ep.port_id,
                );
            }
        }
        Ok(())
    }

    fn next_pwm_edge_after(&self, now_us: u64) -> Option<u64> {
        let mut earliest: Option<u64> = None;
        for b in self.boards.values() {
            for wf in b.active_pwm.values() {
                if let Some(edge) = wf.next_edge_after(now_us) {
                    earliest = Some(match earliest {
                        Some(cur) => cur.min(edge),
                        None => edge,
                    });
                }
            }
        }
        earliest
    }

    fn apply_pwm_levels_at(&mut self, time_us: u64) {
        let mut updates: Vec<(String, f64)> = Vec::new();
        for b in self.boards.values() {
            for (pin, wf) in &b.active_pwm {
                if let Some(src_id) = b.out_sources.get(pin) {
                    let v = if wf.is_high_at(time_us) {
                        b.profile.logic_high_v
                    } else {
                        b.profile.logic_low_v
                    };
                    updates.push((src_id.clone(), v));
                }
            }
        }
        for (src_id, v) in updates {
            let _ = self.circuit.set_dc_voltage(&src_id, v);
        }
    }

    fn monitor_pin_faults(&mut self, time_us: u64) {
        self.pin_faults.clear();
        for (bid, b) in &self.boards {
            for pin in &b.monitored_pins {
                let v = self.circuit.terminal_voltage(bid, pin);
                if v > b.profile.v_abs_max_v || v < b.profile.v_abs_min_v {
                    self.pin_faults.push(ElectricalFault {
                        time_us,
                        instance_id: bid.clone(),
                        kind: FaultKind::PinOvervoltage {
                            pin: pin.clone(),
                            voltage_v: v,
                            v_abs_max_v: b.profile.v_abs_max_v,
                            v_abs_min_v: b.profile.v_abs_min_v,
                        },
                    });
                }
            }
            for (pin, src_id) in &b.out_sources {
                let i = libm::fabs(self.circuit.component_current(src_id));
                if i > b.profile.pin_i_max_a {
                    self.pin_faults.push(ElectricalFault {
                        time_us,
                        instance_id: bid.clone(),
                        kind: FaultKind::PinOvercurrent {
                            pin: pin.clone(),
                            current_a: i,
                            limit_a: b.profile.pin_i_max_a,
                        },
                    });
                }
            }
        }
    }

    fn advance_circuit(&mut self, time_us: u64) {
        for fault in self.circuit.step_to(time_us).faults {
            if let FaultKind::ConvergenceFailure { island_index } = fault.kind {
                self.convergence_failures.insert(
                    island_index,
                    ElectricalFailure {
                        time_us: fault.time_us,
                        island_index,
                    },
                );
            }
        }
    }
}

impl ElectricalBackend for SpiceCircuitBackend {
    fn set_board_digital_out(&mut self, board_id: &str, pin: &str, high: bool) {
        let Some(b) = self.boards.get_mut(board_id) else {
            return;
        };
        b.active_pwm.remove(pin);
        let v = if high {
            b.profile.logic_high_v
        } else {
            b.profile.logic_low_v
        };
        if let Some(src_id) = b.out_sources.get(pin).cloned() {
            let _ = self.circuit.set_dc_voltage(&src_id, v);
        }
    }

    fn set_board_analog_out(&mut self, board_id: &str, pin: &str, analog: i32) {
        let Some(b) = self.boards.get_mut(board_id) else {
            return;
        };
        b.active_pwm.remove(pin);
        let range = b
            .analog_ranges
            .get(pin)
            .unwrap_or(&b.profile.default_adc_range);
        let frac = (f64::from(analog)) / (ASL_ANALOG_FULL_SCALE as f64);
        let v = range.low + frac * (range.high - range.low);
        if let Some(src_id) = b.out_sources.get(pin).cloned() {
            let _ = self.circuit.set_dc_voltage(&src_id, v);
        }
    }

    fn set_board_pwm_out(&mut self, board_id: &str, pin: &str, duty: u32) {
        let Some(b) = self.boards.get_mut(board_id) else {
            return;
        };
        let wf = if let Some(tf) = b.profile.pwm_channels.get(pin) {
            tf.evaluate_asl_duty(duty)
        } else {
            crate::pwm::linear_pwm(1_000, "fallback linear PWM").evaluate_asl_duty(duty)
        };
        let v = if wf.is_high_at(self.time_us) {
            b.profile.logic_high_v
        } else {
            b.profile.logic_low_v
        };
        b.active_pwm.insert(pin.to_owned(), wf);
        if let Some(src_id) = b.out_sources.get(pin).cloned() {
            let _ = self.circuit.set_dc_voltage(&src_id, v);
        }
    }

    fn set_external_digital(&mut self, instance: &str, _port: &str, level: ElectricalDigitalLevel) {
        let closed = matches!(level, ElectricalDigitalLevel::High);
        // If `instance` is a physical Switch/Pushbutton component, actuate it directly!
        let _ = self.circuit.set_switch_closed(instance, closed);
    }

    fn clear_external_digital(&mut self, instance: &str, _port: &str) {
        let _ = self.circuit.set_switch_closed(instance, false);
    }

    fn set_external_analog(&mut self, instance: &str, _port: &str, reading: AnalogReading) {
        // Allows InputTimeline to sweep a Potentiometer wiper (0..=M) or DC current source!
        let frac = (f64::from(reading.analog) / (ASL_ANALOG_FULL_SCALE as f64)).clamp(0.0, 1.0);
        if self.circuit.set_potentiometer_wiper(instance, frac).is_ok() {
            return;
        }
        // Or drive a 4-20 mA DC current source directly in mA-scaled fraction (0..M -> 4..20 mA)
        let current_a = 0.004 + frac * 0.016;
        let _ = self.circuit.set_dc_current(instance, current_a);
    }

    fn solve_at(&mut self, target_us: u64) {
        self.convergence_failures.clear();
        let target_us = target_us.max(self.time_us);
        self.circuit.compile_topology();

        // Step cleanly across any intermediate discrete PWM edges between `self.time_us` and `target_us`
        // so RC filters / motors see exact hardware square-wave edges even while CPUs sleep!
        while self.time_us < target_us {
            let next_edge = self.next_pwm_edge_after(self.time_us);
            if let Some(edge_t) = next_edge
                && edge_t <= target_us
            {
                self.advance_circuit(edge_t);
                self.time_us = edge_t;
                self.apply_pwm_levels_at(edge_t);
                // Re-evaluate DC/switching boundary cleanly right after edge toggle
                if edge_t == target_us {
                    self.advance_circuit(target_us);
                }
            } else {
                self.advance_circuit(target_us);
                self.time_us = target_us;
            }
        }

        // Handle same-timestamp dirty solve (e.g., GPIO write or switch actuation at current time_us)
        self.apply_pwm_levels_at(target_us);
        self.advance_circuit(target_us);
        self.time_us = target_us;
        self.monitor_pin_faults(target_us);
    }

    fn electrical_failures(&self) -> Vec<ElectricalFailure> {
        self.convergence_failures.values().copied().collect()
    }

    fn input_solution_is_valid(&self, board_id: &str, pin: &str) -> bool {
        self.circuit.terminal_voltage(board_id, pin).is_finite()
    }

    fn read_board_digital_in(&self, board_id: &str, pin: &str) -> ElectricalDigitalLevel {
        let Some(b) = self.boards.get(board_id) else {
            return ElectricalDigitalLevel::Low;
        };
        let v = self.circuit.terminal_voltage(board_id, pin);
        b.profile.classify_digital_voltage(v)
    }

    fn read_board_analog_in(&self, board_id: &str, pin: &str) -> AnalogReading {
        let Some(b) = self.boards.get(board_id) else {
            return AnalogReading {
                analog: 0,
                status: AnalogStatus::Fault,
            };
        };
        let v = self.circuit.terminal_voltage(board_id, pin);
        let range = b
            .analog_ranges
            .get(pin)
            .unwrap_or(&b.profile.default_adc_range);
        voltage_to_analog_round_half_even(v, range)
    }

    fn next_electrical_event_us(&self) -> Option<u64> {
        let pwm_next = self.next_pwm_edge_after(self.time_us);
        let trans_next = self
            .circuit
            .recommended_transient_dt_us()
            .and_then(|dt| self.time_us.checked_add(dt));
        match (pwm_next, trans_next) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (Some(a), None) => Some(a),
            (None, Some(b)) => Some(b),
            (None, None) => None,
        }
    }
}
