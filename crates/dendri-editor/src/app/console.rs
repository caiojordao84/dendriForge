//! Console: serial monitor and diagnostics log.
//!
//! The run is `dendri sim --duration-ms 20` without `--spice`: `KernelConfig::default`
//! (seed 0), `InputTimeline::new`, and `SimKernel::run_until`. Validation diagnostics use
//! `Diagnostic::render`. Runtime diagnostics are `TraceEventKind::Diagnostic` events with
//! the timestamp omitted. UART payloads are recorded from `board_uart_send` because the
//! default electrical backend drops them.

use super::DendriEditorApp;
use crate::theme::{self, MIN_TARGET_PX, RADIUS_SM};
use dendri_ast::Project;
use dendri_sim_kernel::{
    DigitalWireFabric, ElectricalBackend, InputTimeline, KernelConfig, SimKernel,
};
use dendri_span::{FileId, SourceMap};
use dendri_theme::{Color, ThemePalette};
use dendri_validate::{MemoryProfileCatalog, ValidateOptions, validate_project};
use dendri_vm::{AnalogReading, ElectricalDigitalLevel, TraceEventKind};
use egui::{CornerRadius, Rect, Sense, Stroke, Vec2};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex};
use std::thread;

/// `dendri sim --duration-ms 20`, in microseconds.
const HEADLESS_DURATION_US: u64 = 20_000;
const MAX_LIVE_LINES: usize = 2_000;

#[derive(Clone, Copy, PartialEq, Eq)]
enum View {
    Serial,
    Diagnostics,
}

struct HeadlessRun {
    serial: Vec<String>,
    diagnostics: Vec<String>,
}

pub(super) struct Console {
    view: View,
    serial: Vec<String>,
    diagnostics: Vec<String>,
    live_serial: Vec<String>,
    live_diagnostics: Vec<String>,
    live_active: bool,
    cleared_serial: bool,
    cleared_diagnostics: bool,
    baud: u32,
    input: String,
    bound_generation: u64,
    pending_generation: Option<u64>,
    pending_rx: Option<Receiver<(u64, HeadlessRun)>>,
}

impl Console {
    pub(super) fn new() -> Self {
        Self {
            view: View::Serial,
            serial: Vec::new(),
            diagnostics: Vec::new(),
            live_serial: Vec::new(),
            live_diagnostics: Vec::new(),
            live_active: false,
            cleared_serial: false,
            cleared_diagnostics: false,
            baud: 9600,
            input: String::new(),
            bound_generation: u64::MAX,
            pending_generation: None,
            pending_rx: None,
        }
    }

    fn store(&mut self, generation: u64, run: HeadlessRun) {
        self.serial = run.serial;
        self.diagnostics = run.diagnostics;
        self.cleared_serial = false;
        self.cleared_diagnostics = false;
        self.bound_generation = generation;
        if self.pending_generation == Some(generation) {
            self.pending_generation = None;
            self.pending_rx = None;
        }
    }

    pub(super) fn clear_live(&mut self) {
        self.live_serial.clear();
        self.live_diagnostics.clear();
        self.live_active = false;
    }

    fn clear_active_view(&mut self) {
        match self.view {
            View::Serial => {
                self.live_serial.clear();
                self.cleared_serial = true;
            }
            View::Diagnostics => {
                self.live_diagnostics.clear();
                self.cleared_diagnostics = true;
            }
        }
    }

    fn send_command(&mut self, cmd: &str) {
        let trimmed = cmd.trim();
        if trimmed.is_empty() {
            return;
        }
        self.cleared_serial = false;
        self.live_active = true;
        self.live_serial.push(format!("> {trimmed}"));
        if self.live_serial.len() > MAX_LIVE_LINES {
            let drain = self.live_serial.len() - MAX_LIVE_LINES;
            self.live_serial.drain(..drain);
        }
    }

    pub(super) fn append_live(&mut self, serial: Vec<String>, diagnostics: Vec<String>) {
        if serial.is_empty() && diagnostics.is_empty() {
            return;
        }
        self.live_active = true;
        if !serial.is_empty() {
            self.cleared_serial = false;
        }
        if !diagnostics.is_empty() {
            self.cleared_diagnostics = false;
        }
        self.live_serial.extend(serial);
        if self.live_serial.len() > MAX_LIVE_LINES {
            let drain = self.live_serial.len() - MAX_LIVE_LINES;
            self.live_serial.drain(..drain);
        }
        self.live_diagnostics.extend(diagnostics);
        if self.live_diagnostics.len() > MAX_LIVE_LINES {
            let drain = self.live_diagnostics.len() - MAX_LIVE_LINES;
            self.live_diagnostics.drain(..drain);
        }
    }

    fn visible_serial(&self) -> &[String] {
        if self.cleared_serial {
            &[]
        } else if self.live_active {
            &self.live_serial
        } else {
            &self.serial
        }
    }

    fn visible_diagnostics(&self) -> Vec<&str> {
        if self.cleared_diagnostics {
            return Vec::new();
        }
        let mut out: Vec<&str> = self.diagnostics.iter().map(String::as_str).collect();
        if self.live_active {
            for line in &self.live_diagnostics {
                if !out.contains(&line.as_str()) {
                    out.push(line.as_str());
                }
            }
        }
        out
    }

    fn counts(&self) -> (u32, u32) {
        (
            as_u32(self.visible_serial().len()),
            as_u32(self.visible_diagnostics().len()),
        )
    }
}

struct RecordingBackend {
    inner: DigitalWireFabric,
    serial: Arc<Mutex<Vec<String>>>,
}

impl ElectricalBackend for RecordingBackend {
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
        if let Ok(mut log) = self.serial.lock() {
            log.push(payload.to_owned());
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

impl DendriEditorApp {
    pub(super) fn sync_console(&mut self, ctx: Option<&egui::Context>) {
        // Non-blocking drain of any completed background headless run.
        let completed = self
            .console
            .pending_rx
            .as_ref()
            .and_then(|rx| rx.try_recv().ok());
        if let Some((done_gen, run)) = completed {
            if done_gen == self.session.project_generation() {
                if let Some(line) = electrical_fault_line(&run.diagnostics) {
                    self.push_toast(&format!("Electrical fault: {line}"));
                }
                self.console.store(done_gen, run);
            } else if self.console.pending_generation == Some(done_gen) {
                self.console.pending_generation = None;
                self.console.pending_rx = None;
            }
        }

        let generation = self.session.project_generation();
        if self.console.bound_generation != generation
            && self.console.pending_generation != Some(generation)
        {
            match ctx {
                Some(egui_ctx) => {
                    let Some(project) = self.session.project().cloned() else {
                        self.console.store(
                            generation,
                            HeadlessRun {
                                serial: Vec::new(),
                                diagnostics: Vec::new(),
                            },
                        );
                        let (serial, diagnostics) = self.console.counts();
                        self.session.set_console_counts(serial, diagnostics);
                        return;
                    };
                    // Static validation uses SourceMap (fast, non-blocking); kernel execution
                    // runs on a worker thread so the UI frame never stalls.
                    let (validation_diags, has_errors) = validate_diagnostics(
                        &project,
                        Some(self.session.sources()),
                        self.session.file_id(),
                    );
                    if has_errors {
                        self.console.store(
                            generation,
                            HeadlessRun {
                                serial: Vec::new(),
                                diagnostics: validation_diags,
                            },
                        );
                    } else {
                        let (tx, rx) = mpsc::channel();
                        let repaint_ctx = egui_ctx.clone();
                        let spawned = thread::Builder::new()
                            .name("dendri-console-headless".to_owned())
                            .spawn(move || {
                                let run = headless_sim_run(&project, validation_diags);
                                let _ = tx.send((generation, run));
                                repaint_ctx.request_repaint();
                            });
                        if spawned.is_ok() {
                            self.console.pending_generation = Some(generation);
                            self.console.pending_rx = Some(rx);
                        }
                    }
                }
                None => {
                    let run = {
                        let project = self.session.project();
                        let sources = self.session.sources();
                        let file_id = self.session.file_id();
                        headless_run(project, Some(sources), file_id)
                    };
                    if let Some(line) = electrical_fault_line(&run.diagnostics) {
                        self.push_toast(&format!("Electrical fault: {line}"));
                    }
                    self.console.store(generation, run);
                }
            }
        }
        let (serial, diagnostics) = self.console.counts();
        self.session.set_console_counts(serial, diagnostics);
    }

    pub(super) fn paint_console(&mut self, ui: &mut egui::Ui) {
        let colors = theme::palette_of(ui.ctx());
        let outline = theme::outline_color(&colors);
        let full = ui.max_rect();
        let tab_h = 29.0;
        let input_h = 38.0;
        let log_h = (full.height() - tab_h - input_h).max(48.0);

        let tab_rect = Rect::from_min_size(full.min, Vec2::new(full.width(), tab_h));
        let log_rect = Rect::from_min_size(
            egui::pos2(full.left(), tab_rect.bottom()),
            Vec2::new(full.width(), log_h),
        );
        let input_rect = Rect::from_min_max(egui::pos2(full.left(), log_rect.bottom()), full.max);

        // 1. Top underline tab bar with baud rate toggle & Clear action.
        ui.painter()
            .rect_filled(tab_rect, 0.0, theme::to_color32(colors.bg_main));
        {
            let mut tab_ui = ui.new_child(
                egui::UiBuilder::new()
                    .max_rect(tab_rect.shrink2(Vec2::new(6.0, 0.0)))
                    .layout(egui::Layout::left_to_right(egui::Align::Center)),
            );
            tab_ui.set_clip_rect(tab_rect.intersect(ui.clip_rect()));
            tab_ui.spacing_mut().item_spacing.x = 2.0;
            let serial = self.console.view == View::Serial;
            if theme::tab_button(&mut tab_ui, "Serial Monitor", serial, &colors).clicked() {
                self.console.view = View::Serial;
            }
            let diagnostics = self.console.view == View::Diagnostics;
            if theme::tab_button(&mut tab_ui, "Diagnostics Log", diagnostics, &colors).clicked() {
                self.console.view = View::Diagnostics;
            }
            tab_ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                if flat_console_action(ui, "Clear", false, &colors).clicked() {
                    self.console.clear_active_view();
                }
                let baud_label = format!("{} baud", self.console.baud);
                if flat_console_action(ui, &baud_label, true, &colors).clicked() {
                    self.console.baud = if self.console.baud == 9600 {
                        115_200
                    } else {
                        9600
                    };
                }
            });
        }
        ui.painter().hline(
            tab_rect.x_range(),
            tab_rect.bottom() - 0.5,
            Stroke::new(1.0, theme::to_color32(outline)),
        );

        // 2. Monospace scrollable log surface.
        theme::clipped_pane(
            ui,
            log_rect,
            colors.bg_surface,
            egui::Margin::symmetric(12, 8),
            |ui| {
                egui::ScrollArea::vertical()
                    .id_salt("console_log_scroll")
                    .max_height(ui.available_height().max(32.0))
                    .stick_to_bottom(true)
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 3.0;
                        match self.console.view {
                            View::Serial => {
                                let rows = self.console.visible_serial();
                                if rows.is_empty() {
                                    ui.label(
                                        egui::RichText::new("No serial output")
                                            .size(12.0)
                                            .family(egui::FontFamily::Monospace)
                                            .color(theme::to_color32(colors.text_muted)),
                                    );
                                } else {
                                    for row in rows {
                                        let color = console_line_color(row, &colors);
                                        ui.label(
                                            egui::RichText::new(row.trim_end())
                                                .size(12.0)
                                                .family(egui::FontFamily::Monospace)
                                                .color(theme::to_color32(color)),
                                        );
                                    }
                                }
                            }
                            View::Diagnostics => {
                                let rows = self.console.visible_diagnostics();
                                if rows.is_empty() {
                                    ui.label(
                                        egui::RichText::new("No diagnostics")
                                            .size(12.0)
                                            .family(egui::FontFamily::Monospace)
                                            .color(theme::to_color32(colors.text_muted)),
                                    );
                                } else {
                                    for row in rows {
                                        let color = console_line_color(row, &colors);
                                        ui.label(
                                            egui::RichText::new(row)
                                                .size(12.0)
                                                .family(egui::FontFamily::Monospace)
                                                .color(theme::to_color32(color)),
                                        );
                                    }
                                }
                            }
                        }
                    });
            },
        );

        // 3. Bottom serial command input strip (matching ConsoleWindow.tsx).
        ui.painter()
            .rect_filled(input_rect, 0.0, theme::to_color32(colors.bg_panel));
        {
            let mut input_ui = ui.new_child(
                egui::UiBuilder::new()
                    .max_rect(input_rect.shrink2(Vec2::new(10.0, 4.0)))
                    .layout(egui::Layout::left_to_right(egui::Align::Center)),
            );
            input_ui.set_clip_rect(input_rect.intersect(ui.clip_rect()));
            input_ui.spacing_mut().item_spacing.x = 6.0;
            let mut draft = std::mem::take(&mut self.console.input);
            let field_w = (input_ui.available_width() - 68.0).max(80.0);
            let resp = input_ui.add(
                egui::TextEdit::singleline(&mut draft)
                    .id(input_ui.make_persistent_id("console_serial_input"))
                    .font(egui::TextStyle::Monospace)
                    .desired_width(field_w)
                    .hint_text("Send serial input…"),
            );
            let enter = resp.lost_focus() && input_ui.input(|i| i.key_pressed(egui::Key::Enter));
            let send = theme::toolbar_button(&mut input_ui, "Send", false, &colors).clicked();
            if (enter || send) && !draft.trim().is_empty() {
                let text = draft.trim().to_owned();
                self.console.send_command(&text);
                if let Some(board_id) = self.session.focused_board_id() {
                    self.live.send_serial(board_id, &text);
                }
                draft.clear();
            }
            self.console.input = draft;
        }
        ui.painter().hline(
            input_rect.x_range(),
            input_rect.top() + 0.5,
            Stroke::new(1.0, theme::to_color32(outline)),
        );
        let _ = ui.allocate_rect(full, Sense::hover());
    }
}

fn flat_console_action(
    ui: &mut egui::Ui,
    label: &str,
    mono: bool,
    colors: &ThemePalette,
) -> egui::Response {
    let mut text = egui::RichText::new(label)
        .size(11.5)
        .color(theme::to_color32(colors.text_muted));
    if mono {
        text = text.family(egui::FontFamily::Monospace);
    }
    ui.scope(|ui| {
        let widgets = &mut ui.style_mut().visuals.widgets;
        widgets.inactive.weak_bg_fill = theme::to_color32(colors.bg_main);
        widgets.inactive.bg_fill = theme::to_color32(colors.bg_main);
        widgets.inactive.bg_stroke = Stroke::NONE;
        widgets.hovered.weak_bg_fill = theme::to_color32(colors.bg_hover);
        widgets.hovered.bg_fill = theme::to_color32(colors.bg_hover);
        widgets.hovered.bg_stroke = Stroke::NONE;
        widgets.hovered.fg_stroke = Stroke::new(1.0, theme::to_color32(colors.text_heading));
        ui.add(
            egui::Button::new(text)
                .min_size(Vec2::new(MIN_TARGET_PX, 24.0))
                .corner_radius(CornerRadius::same(RADIUS_SM)),
        )
    })
    .inner
}

fn console_line_color(line: &str, colors: &ThemePalette) -> Color {
    if line.starts_with("> ") {
        return colors.accent_cyan;
    }
    let lower = line.to_ascii_lowercase();
    if lower.contains("error") || lower.contains("fault") {
        colors.status_fault
    } else if lower.contains("warn") || lower.contains("indeterminate") {
        colors.status_paused
    } else {
        colors.text_main
    }
}

fn validate_diagnostics(
    project: &Project,
    sources: Option<&SourceMap>,
    file_id: Option<FileId>,
) -> (Vec<String>, bool) {
    let catalog = MemoryProfileCatalog::builtin_reference();
    let options = ValidateOptions {
        file_id,
        ..ValidateOptions::default()
    };
    let bag = validate_project(project, &catalog, &options);
    let diagnostics: Vec<String> = bag.all().iter().map(|diag| diag.render(sources)).collect();
    (diagnostics, bag.has_errors())
}

fn headless_run(
    project: Option<&Project>,
    sources: Option<&SourceMap>,
    file_id: Option<FileId>,
) -> HeadlessRun {
    let Some(project) = project else {
        return HeadlessRun {
            serial: Vec::new(),
            diagnostics: Vec::new(),
        };
    };
    let (diagnostics, has_errors) = validate_diagnostics(project, sources, file_id);
    if has_errors {
        return HeadlessRun {
            serial: Vec::new(),
            diagnostics,
        };
    }
    headless_sim_run(project, diagnostics)
}

fn headless_sim_run(project: &Project, mut diagnostics: Vec<String>) -> HeadlessRun {
    let fabric = match DigitalWireFabric::from_project(project) {
        Ok(fabric) => fabric,
        Err(err) => {
            diagnostics.push(format!("sim ERROR: {err}"));
            return HeadlessRun {
                serial: Vec::new(),
                diagnostics,
            };
        }
    };
    let serial_log = Arc::new(Mutex::new(Vec::new()));
    let backend = RecordingBackend {
        inner: fabric,
        serial: Arc::clone(&serial_log),
    };
    let mut kernel = match SimKernel::with_backend(
        project,
        KernelConfig::default(),
        InputTimeline::new(),
        Box::new(backend),
    ) {
        Ok(kernel) => kernel,
        Err(err) => {
            diagnostics.push(format!("sim ERROR: {err}"));
            return HeadlessRun {
                serial: Vec::new(),
                diagnostics,
            };
        }
    };
    if let Err(err) = kernel.run_until(HEADLESS_DURATION_US) {
        diagnostics.extend(runtime_lines(kernel.trace()));
        diagnostics.push(format!("sim RUNTIME ERROR: {err}"));
        return HeadlessRun {
            serial: clone_log(&serial_log),
            diagnostics,
        };
    }
    diagnostics.extend(runtime_lines(kernel.trace()));
    HeadlessRun {
        serial: clone_log(&serial_log),
        diagnostics,
    }
}

fn electrical_fault_line(lines: &[String]) -> Option<&str> {
    lines.iter().find_map(|line| {
        let lower = line.to_ascii_lowercase();
        if lower.contains("indeterminate")
            || lower.contains("electrical")
            || lower.contains("fault")
            || lower.contains("sim error")
            || lower.contains("runtime error")
        {
            Some(line.as_str())
        } else {
            None
        }
    })
}

fn runtime_lines(trace: &dendri_vm::TraceRing) -> Vec<String> {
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

fn clone_log(log: &Mutex<Vec<String>>) -> Vec<String> {
    match log.lock() {
        Ok(guard) => guard.clone(),
        Err(_) => Vec::new(),
    }
}

fn as_u32(len: usize) -> u32 {
    u32::try_from(len).unwrap_or(u32::MAX)
}

#[cfg(test)]
mod tests {
    use super::Console;
    use super::{HEADLESS_DURATION_US, headless_run};
    use crate::app::DendriEditorApp;
    use crate::keymap::Action;
    use crate::prefs::Preferences;
    use crate::session::{AppKind, format_virtual_time};
    use dendri_ast::{AuthoringLanguage, Board, BoardLayout, ExecutionKind, Project, ProjectMeta};
    use dendri_frontend_core::{BoardContext, LanguageFrontend};
    use dendri_lang_cpp::CppFrontend;
    use dendri_project::load_project_str;
    use dendri_sim_kernel::{InputTimeline, KernelConfig, SimKernel};
    use dendri_span::{Severity, Span};
    use dendri_validate::{MemoryProfileCatalog, ValidateOptions, validate_project};
    use dendri_vm::{BoardVm, MemoryBoardIo, StepOutcome, TraceEvent, TraceEventKind, VmConfig};

    const SKETCH: &str = r#"#include <Arduino.h>

void setup() {
  Serial.begin(9600);
  Serial.println("boot");
}

void loop() {
  Serial.println("tick");
}
"#;

    const CONTENTION: &str = r#"
[project]
schema_version = "2.0"
asl_version = "0.1.0"
requires = ["asl-core@1"]
name = "BusContention"

[[boards]]
id = "drv_hi"
profile = "arduino-uno-r3"
authoring_language = "cpp"
execution = "cooperative"

[boards.program]
imports = ["std.iec.*", "std.arduino.*"]

[[boards.program.hardware]]
id = "n_o1"
label = "OUT1"
pin = "D4"
kind = "digital_out"

[[boards.program.pous]]
id = "n_m1"
name = "OB_MAIN"
kind = { pou_kind = "ob", ob = { type = "main" } }
body_kind = "statements"

[[boards.program.pous.body]]
kind = "call"
id = "n_w1"
callee = "DIGITAL_WRITE"
args = [{ value = "OUT1" }, { value = "true" }]

[[boards]]
id = "drv_lo"
profile = "arduino-uno-r3"
authoring_language = "cpp"
execution = "cooperative"

[boards.program]
imports = ["std.iec.*", "std.arduino.*"]

[[boards.program.hardware]]
id = "n_o2"
label = "OUT2"
pin = "D4"
kind = "digital_out"

[[boards.program.pous]]
id = "n_m2"
name = "OB_MAIN"
kind = { pou_kind = "ob", ob = { type = "main" } }
body_kind = "statements"

[[boards.program.pous.body]]
kind = "call"
id = "n_w2"
callee = "DIGITAL_WRITE"
args = [{ value = "OUT2" }, { value = "false" }]

[[boards]]
id = "reader"
profile = "arduino-uno-r3"
authoring_language = "cpp"
execution = "cooperative"

[boards.program]
imports = ["std.iec.*", "std.arduino.*"]

[[boards.program.hardware]]
id = "n_r_in"
label = "BUS_IN"
pin = "D2"
kind = "digital_in"

[[boards.program.data]]
id = "n_r_v"
name = "sampled"
scope = "var"
ty = { kind = "scalar", ty = { name = "bool" } }
initial = "false"

[[boards.program.pous]]
id = "n_m3"
name = "OB_MAIN"
kind = { pou_kind = "ob", ob = { type = "main" } }
body_kind = "statements"

[[boards.program.pous.body]]
kind = "assign"
id = "n_a3"
target = "sampled"
value = "BUS_IN"

[[wires]]
id = "w1"
from = "drv_hi.D4"
to = "reader.D2"
signal = "digital"

[[wires]]
id = "w2"
from = "drv_lo.D4"
to = "reader.D2"
signal = "digital"
"#;

    fn serial_project() -> Project {
        let ctx = BoardContext::arduino_uno_r3("uno");
        let frontend = CppFrontend::new();
        let output = frontend.parse(SKETCH, &ctx).expect("cpp parse");
        let errors: Vec<_> = output
            .diagnostics
            .iter()
            .filter(|diag| diag.severity == Severity::Error)
            .map(|diag| diag.message.clone())
            .collect();
        assert!(errors.is_empty(), "{errors:?}");
        let bundle = output.value;
        let board = Board {
            id: "uno".to_owned(),
            profile: "arduino-uno-r3".to_owned(),
            authoring_language: AuthoringLanguage::Cpp,
            execution: ExecutionKind::Cooperative,
            scan_period_us: None,
            layout: BoardLayout::default(),
            program: bundle.program,
            comments: bundle.comments,
            assumptions: bundle.assumptions,
            presentation: bundle.presentation,
            span: Span::default(),
        };
        Project {
            meta: ProjectMeta {
                schema_version: "2.0".to_owned(),
                asl_version: "0.1.0".to_owned(),
                requires: vec!["asl-core@1".to_owned()],
                name: "console".to_owned(),
                author: String::new(),
                description: String::new(),
            },
            libraries: Vec::new(),
            packs: Vec::new(),
            comments: Vec::new(),
            boards: vec![board],
            components: Vec::new(),
            wires: Vec::new(),
        }
    }

    fn vm_oracle(board: &Board) -> Vec<String> {
        let mut vm = BoardVm::new(board, VmConfig::default()).expect("vm");
        let mut io = MemoryBoardIo::default();
        vm.boot(&mut io).expect("boot");
        for _ in 0..64 {
            match vm.step_cooperative(1_000, &mut io).expect("step") {
                StepOutcome::Completed | StepOutcome::YieldWait { .. } => break,
                StepOutcome::TimeSliceReached { .. } | StepOutcome::IoOutputChanged { .. } => {}
            }
        }
        io.uart_tx_log
            .into_iter()
            .map(|(_, payload)| payload)
            .collect()
    }

    fn oracle_diagnostic(event: &TraceEvent) -> Option<String> {
        match &event.kind {
            TraceEventKind::Diagnostic { code, message } => {
                Some(format!("{}[{code}]: {message}", code.default_severity()))
            }
            TraceEventKind::DigitalWrite { .. }
            | TraceEventKind::AnalogWrite { .. }
            | TraceEventKind::PwmWrite { .. }
            | TraceEventKind::SfcStepActive { .. }
            | TraceEventKind::UartTx { .. }
            | TraceEventKind::DisplayPrint { .. } => None,
        }
    }

    fn runner_diagnostics(project: &Project) -> Vec<String> {
        let catalog = MemoryProfileCatalog::builtin_reference();
        let bag = validate_project(project, &catalog, &ValidateOptions::default());
        let mut lines: Vec<String> = bag.all().iter().map(|diag| diag.render(None)).collect();
        if bag.has_errors() {
            return lines;
        }
        let mut kernel =
            SimKernel::new(project, KernelConfig::default(), InputTimeline::new()).expect("kernel");
        kernel.run_until(HEADLESS_DURATION_US).expect("run");
        lines.extend(kernel.trace().iter().filter_map(oracle_diagnostic));
        lines
    }

    fn starts_with(hay: &[String], needle: &[String]) -> bool {
        hay.len() >= needle.len() && hay[..needle.len()] == *needle
    }

    #[test]
    fn serial_trace_matches_the_vm_and_the_runner() {
        let project = serial_project();
        let board = project.boards.first().expect("board");
        let oracle = vm_oracle(board);
        assert_eq!(oracle.first().map(String::as_str), Some("boot\n"));
        assert!(oracle.iter().any(|line| line == "tick\n"));
        let mut console = Console::new();
        console.store(1, headless_run(Some(&project), None, None));
        assert!(
            starts_with(&console.serial, &oracle),
            "{:?} vs {oracle:?}",
            console.serial
        );
        assert_eq!(console.diagnostics, runner_diagnostics(&project));
        assert!(console.serial.iter().all(|line| !line.contains("00:00:")));
        assert!(
            console
                .diagnostics
                .iter()
                .all(|line| !line.contains("00:00:"))
        );
        let mut app = DendriEditorApp::with_preferences(Preferences::default(), None, false);
        let clock = app.session.status_text(Some(AppKind::Console)).clock;
        app.session.install_project(project);
        app.perform(Action::OpenConsole);
        app.sync_console(None);
        let status = app.session.status_text(Some(AppKind::Console));
        assert!(status.summary.starts_with("serial "));
        assert!(!status.summary.contains("idle"));
        assert!(!status.summary.contains("00:00:"));
        assert_eq!(status.clock, clock);
        assert_eq!(status.clock, format_virtual_time(0));
    }

    #[test]
    fn diagnostic_trace_matches_the_headless_runner() {
        let project = load_project_str(CONTENTION, None).expect("toml");
        let expected = runner_diagnostics(&project);
        assert!(
            expected
                .iter()
                .any(|line| line.contains("WARN_INDETERMINATE_LEVEL")),
            "{expected:?}"
        );
        let mut console = Console::new();
        console.store(1, headless_run(Some(&project), None, None));
        assert_eq!(console.diagnostics, expected);
        assert!(console.serial.is_empty());
        assert!(
            console
                .diagnostics
                .iter()
                .all(|line| !line.contains("00:00:"))
        );
    }

    #[test]
    fn validation_errors_match_the_cli_and_skip_the_run() {
        let mut project = serial_project();
        project.meta.schema_version = "9".to_owned();
        let expected = runner_diagnostics(&project);
        assert!(
            expected
                .iter()
                .any(|line| line.contains("ERR_UNSUPPORTED_VERSION"))
        );
        let mut console = Console::new();
        console.store(1, headless_run(Some(&project), None, None));
        assert_eq!(console.diagnostics, expected);
        assert!(console.serial.is_empty());
    }

    #[test]
    fn console_window_has_serial_and_diagnostics_views() {
        use egui_kittest::kittest::Queryable;
        let mut harness = egui_kittest::Harness::builder()
            .with_size(egui::vec2(1280.0, 800.0))
            .build_eframe(|_cc| {
                let mut app =
                    DendriEditorApp::with_preferences(Preferences::default(), None, false);
                app.perform(Action::OpenConsole);
                app
            });
        let _ = harness.run_ok();
        for label in ["Serial Monitor", "Diagnostics Log", "No serial output"] {
            assert!(harness.query_by_label(label).is_some(), "{label}");
        }
        for label in [
            "Files",
            "LadderPLC",
            "GRAFCET",
            "IEC ST",
            "MicroPython",
            "Oscilloscope",
        ] {
            assert!(harness.query_by_label(label).is_none(), "{label}");
        }
    }
}
