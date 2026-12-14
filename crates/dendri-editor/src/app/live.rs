//! Live simulation on its own thread (`DESIGN.md` §2, §5.5).
//!
//! The UI thread only sends Play, Pause, Step, Reset, and external actuator
//! inputs. The worker owns a [`SimKernel`] backed by the real multi-domain
//! stack in [`RuntimeBackend`] for electrical, UART, plant and display models,
//! publishing `Arc<SimSnapshot>`, `Arc<ElectricalTelemetry>`, and newly
//! emitted UART/diagnostic lines. Idle and paused runs do not request frames
//! and `Load` does not emit an unsolicited live snapshot while idle.

use dendri_ast::{AnalogStatus, Project};
pub(super) use dendri_physics::runtime::ElectricalTelemetry;
use dendri_physics::runtime::RuntimeBackend;
use dendri_sim_kernel::{
    InputTimeline, KernelConfig, SimKernel, SimSnapshot, StimulusEvent, StimulusKind,
};
use dendri_validate::{ValidateOptions, validate_for_execution};
use dendri_vm::{AnalogReading, ElectricalDigitalLevel, TraceEventKind};
use std::collections::BTreeSet;
use std::sync::mpsc::{self, Receiver, RecvError, Sender, TryRecvError};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

/// One simulation slice while Play or Step is active, in microseconds.
const STEP_US: u64 = 20_000;
const PACE: Duration = Duration::from_millis(16);

enum SimCmd {
    Load {
        project: Box<Project>,
        generation: u64,
    },
    Clear {
        generation: u64,
    },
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

#[derive(Default)]
pub(super) struct LivePoll {
    pub(super) snapshot: Option<Arc<SimSnapshot>>,
    pub(super) telemetry: Option<Arc<ElectricalTelemetry>>,
    pub(super) fault: Option<String>,
    pub(super) serial: Vec<String>,
    pub(super) diagnostics: Vec<String>,
    pub(super) reset_logs: bool,
}

#[derive(Default)]
struct Slot {
    generation: u64,
    snap: Option<Arc<SimSnapshot>>,
    telemetry: Option<Arc<ElectricalTelemetry>>,
    seq: u64,
    fault: Option<String>,
    serial: Vec<String>,
    diagnostics: Vec<String>,
    reset_logs: bool,
}

struct RunningKernel {
    kernel: SimKernel,
    backend: RuntimeBackend,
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
        let slot = Arc::new(Mutex::new(Slot::default()));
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
        self.send(SimCmd::Load {
            project: Box::new(project),
            generation,
        });
    }

    pub(super) fn clear(&mut self, generation: u64) {
        self.generation = generation;
        self.send(SimCmd::Clear { generation });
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
        if guard.generation != self.generation {
            return LivePoll::default();
        }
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
    let mut blocked: Option<String> = None;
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
                SimCmd::Clear { generation } => {
                    running = false;
                    project = None;
                    active = None;
                    blocked = None;
                    clear_slot(&slot, Some(generation));
                }
                SimCmd::Load {
                    project: next,
                    generation,
                } => {
                    running = false;
                    clear_slot(&slot, Some(generation));
                    // Build the kernel ready for Play/Step without publishing a live
                    // snapshot while RunState is Idle.
                    (active, blocked) = kernel_or_reason(install(&next));
                    project = Some(*next);
                }
                SimCmd::Play => {
                    if let Some(reason) = &blocked {
                        note(&slot, reason.clone(), &ctx);
                    }
                    running = active.is_some();
                }
                SimCmd::Pause => running = false,
                SimCmd::Step => {
                    running = false;
                    if let Some(reason) = &blocked {
                        note(&slot, reason.clone(), &ctx);
                    }
                    if let Some(rk) = active.as_mut() {
                        let _ = step_once(rk, &slot, &ctx);
                    }
                }
                SimCmd::Reset => {
                    running = false;
                    clear_slot(&slot, None);
                    if let Some(current) = project.as_ref() {
                        (active, blocked) = kernel_or_reason(install(current));
                        if let Some(rk) = active.as_mut() {
                            publish(rk, &slot, &ctx);
                        } else if let Some(reason) = &blocked {
                            note(&slot, reason.clone(), &ctx);
                        }
                    }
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
                        rk.backend.inject_serial(&board_id, payload);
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

fn clear_slot(slot: &Mutex<Slot>, generation: Option<u64>) {
    with_slot(slot, |guard| {
        *guard = Slot {
            generation: generation.unwrap_or(guard.generation),
            seq: guard.seq,
            reset_logs: true,
            ..Slot::default()
        };
    });
}

fn kernel_or_reason(
    result: Result<RunningKernel, String>,
) -> (Option<RunningKernel>, Option<String>) {
    match result {
        Ok(kernel) => (Some(kernel), None),
        Err(reason) => (None, Some(reason)),
    }
}

fn install(project: &Project) -> Result<RunningKernel, String> {
    let (diagnostics, validated) = validate_for_execution(
        project,
        super::files::execution_catalog(),
        &ValidateOptions::default(),
    );
    let validated = validated.ok_or_else(|| {
        diagnostics
            .all()
            .iter()
            .find(|diagnostic| diagnostic.severity == dendri_span::Severity::Error)
            .map_or_else(
                || "Project validation failed".to_owned(),
                |diagnostic| diagnostic.render(None),
            )
    })?;
    let (kernel, backend) =
        RuntimeBackend::install(&validated, KernelConfig::default(), InputTimeline::new())?;
    Ok(RunningKernel {
        kernel,
        backend,
        seen_diags: 0,
        seen_faults: BTreeSet::new(),
    })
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
    let telemetry = rk.backend.telemetry();
    let new_serial = rk.backend.take_serial();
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

    for notice in rk.backend.notices() {
        if rk.seen_faults.insert(notice.clone()) {
            new_diags.push(notice);
        }
    }
    for fault_msg in &telemetry.faults {
        if rk.seen_faults.insert(fault_msg.clone()) {
            new_diags.push(fault_msg.clone());
        }
    }
    for failure in rk.kernel.electrical_failures() {
        let message = failure.to_string();
        if rk.seen_faults.insert(message.clone()) {
            new_diags.push(message);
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn published_fault_from_a_previous_project_is_ignored() {
        let mut live = LiveSim::new();
        live.generation = 2;
        with_slot(&live.slot, |slot| {
            slot.generation = 1;
            slot.fault = Some("old project failure".into());
        });
        assert!(live.poll().fault.is_none());
        clear_slot(&live.slot, Some(2));
        assert!(live.poll().reset_logs);
        assert!(live.poll().fault.is_none());
    }

    #[test]
    fn step_uses_shared_uart_adc_pwm_and_plant_models() {
        let project = dendri_project::load_project_str(
            include_str!("../../../dendri-physics/tests/fixtures/runtime-parity.toml"),
            None,
        )
        .unwrap();
        let mut running = install(&project).unwrap();
        let slot = Mutex::new(Slot::default());
        assert!(step_once(&mut running, &slot, &Mutex::new(None)));
        let results = slot.lock().unwrap();
        let snapshot = results.snap.as_ref().unwrap();
        assert_eq!(snapshot.time_us, STEP_US);
        assert!(snapshot.boards["pico"].digital_outputs["GP16"]);
        assert!(snapshot.boards["pico"].pwm_outputs["GP15"] > 0);
        let telemetry = results.telemetry.as_ref().unwrap();
        assert!((telemetry.pin_voltages["pico.GP26"] - 1.65).abs() < 0.02);
        assert!(telemetry.physics["valve"]["spool_pos"] > 0.5);
    }
}
