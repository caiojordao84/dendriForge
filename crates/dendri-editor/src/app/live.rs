//! Live simulation on its own thread (`DESIGN.md` §2, §5.5).
//!
//! The UI thread only sends Play, Pause, Step, Reset, and external actuator
//! inputs. The worker owns a [`SimKernel`] backed by a recording wire fabric,
//! publishes `Arc<SimSnapshot>` plus newly emitted UART/diagnostic lines, and
//! asks egui to repaint when a frame is new. Idle and paused runs do not request
//! frames and `Load` does not emit an unsolicited live snapshot while idle.

use dendri_ast::Project;
use dendri_sim_kernel::{
    DigitalWireFabric, ElectricalBackend, InputTimeline, KernelConfig, SimKernel, SimSnapshot,
    StimulusEvent, StimulusKind,
};
use dendri_vm::{AnalogReading, ElectricalDigitalLevel, TraceEventKind};
use std::sync::mpsc::{self, Receiver, RecvError, Sender, TryRecvError};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

/// One simulation slice while Play or Step is active, in microseconds.
const STEP_US: u64 = 20_000;
const PACE: Duration = Duration::from_millis(16);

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
    Shutdown,
}

pub(super) struct LivePoll {
    pub(super) snapshot: Option<Arc<SimSnapshot>>,
    pub(super) fault: Option<String>,
    pub(super) serial: Vec<String>,
    pub(super) diagnostics: Vec<String>,
    pub(super) reset_logs: bool,
}

struct Slot {
    snap: Option<Arc<SimSnapshot>>,
    seq: u64,
    fault: Option<String>,
    serial: Vec<String>,
    diagnostics: Vec<String>,
    reset_logs: bool,
}

struct LiveBackend {
    inner: DigitalWireFabric,
    serial: Arc<Mutex<Vec<String>>>,
}

impl ElectricalBackend for LiveBackend {
    fn set_board_digital_out(&mut self, board_id: &str, pin: &str, high: bool) {
        self.inner.set_board_digital_out(board_id, pin, high);
    }

    fn set_board_analog_out(&mut self, board_id: &str, pin: &str, analog: i32) {
        self.inner.set_board_analog_out(board_id, pin, analog);
    }

    fn set_board_pwm_out(&mut self, board_id: &str, pin: &str, duty: u32) {
        self.inner.set_board_pwm_out(board_id, pin, duty);
    }

    fn set_external_digital(&mut self, instance: &str, port: &str, level: ElectricalDigitalLevel) {
        self.inner.set_external_digital(instance, port, level);
    }

    fn clear_external_digital(&mut self, instance: &str, port: &str) {
        self.inner.clear_external_digital(instance, port);
    }

    fn set_external_analog(&mut self, instance: &str, port: &str, reading: AnalogReading) {
        self.inner.set_external_analog(instance, port, reading);
    }

    fn solve_at(&mut self, time_us: u64) {
        self.inner.solve_at(time_us);
    }

    fn read_board_digital_in(&self, board_id: &str, pin: &str) -> ElectricalDigitalLevel {
        self.inner.read_board_digital_in(board_id, pin)
    }

    fn read_board_analog_in(&self, board_id: &str, pin: &str) -> AnalogReading {
        self.inner.read_board_analog_in(board_id, pin)
    }

    fn next_electrical_event_us(&self) -> Option<u64> {
        self.inner.next_electrical_event_us()
    }

    fn board_uart_send(
        &mut self,
        board_id: &str,
        channel: &str,
        payload: &str,
        time_us: u64,
    ) -> bool {
        match self.serial.lock() {
            Ok(mut log) => log.push(payload.to_owned()),
            Err(poisoned) => poisoned.into_inner().push(payload.to_owned()),
        }
        self.inner
            .board_uart_send(board_id, channel, payload, time_us)
    }

    fn board_uart_recv(&mut self, board_id: &str, channel: &str) -> Option<String> {
        self.inner.board_uart_recv(board_id, channel)
    }

    fn board_display_print(&mut self, board_id: &str, target: &str, text: &str) {
        self.inner.board_display_print(board_id, target, text);
    }

    fn drain_comm_events(&mut self) -> Vec<(String, String)> {
        self.inner.drain_comm_events()
    }
}

struct RunningKernel {
    kernel: SimKernel,
    serial: Arc<Mutex<Vec<String>>>,
    seen_diags: usize,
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

    pub(super) fn poll(&mut self) -> LivePoll {
        let mut guard = match self.slot.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        let snapshot = if guard.seq != self.seen {
            self.seen = guard.seq;
            guard.snap.clone()
        } else {
            None
        };
        let fault = guard.fault.take();
        let serial = std::mem::take(&mut guard.serial);
        let diagnostics = std::mem::take(&mut guard.diagnostics);
        let reset_logs = std::mem::replace(&mut guard.reset_logs, false);
        LivePoll {
            snapshot,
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
    let fabric = match DigitalWireFabric::from_project(project) {
        Ok(fabric) => fabric,
        Err(err) => {
            if publish_initial {
                note(slot, err.to_string(), ctx);
            }
            return None;
        }
    };
    let serial = Arc::new(Mutex::new(Vec::new()));
    let backend = LiveBackend {
        inner: fabric,
        serial: Arc::clone(&serial),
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
                serial,
                seen_diags: 0,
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
    let snap = Arc::new(rk.kernel.snapshot());
    let new_serial = match rk.serial.lock() {
        Ok(mut log) => std::mem::take(&mut *log),
        Err(poisoned) => std::mem::take(&mut *poisoned.into_inner()),
    };
    let all_diags = diagnostic_lines(rk.kernel.trace());
    let new_diags = if all_diags.len() > rk.seen_diags {
        all_diags
            .get(rk.seen_diags..)
            .map(<[String]>::to_vec)
            .unwrap_or_default()
    } else {
        Vec::new()
    };
    rk.seen_diags = all_diags.len();
    with_slot(slot, |guard| {
        guard.seq = guard.seq.saturating_add(1);
        guard.snap = Some(snap);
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
