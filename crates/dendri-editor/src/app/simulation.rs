//! Simulation window: registry parts, orthogonal canvas, interactive wiring,
//! SPICE-backed actuators, live voltage oscilloscope, and scene outline.

use super::live::ElectricalTelemetry;
use super::{BoardPicker, DendriEditorApp, SimulationStart};
use crate::theme::{self, MIN_TARGET_PX, RADIUS_SM};
use dendri_ast::{
    AuthoringLanguage, BoardLayout, CommentAnchor, ComponentInstance, ExecutionKind, Project,
    SourceProgram, Wire, WireSignal,
};
use dendri_canvas::{
    Camera, Hit, Ink, LogicLevel, PaintOp, PartTemplate, Scene, Selection, TemplatePin, ViewMode,
};
use dendri_sim_kernel::{FbOverlay, SimSnapshot};
use dendri_span::Span;
use dendri_theme::{Color, PinClass, ThemePalette};
use egui::{Color32, CornerRadius, Pos2, Rect, Sense, Stroke, Vec2};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Arc;

const MAX_TRACE_SAMPLES: usize = 64;
const TIMEBASES: [&str; 3] = ["1 ms/div", "10 ms/div", "50 ms/div"];
const BOARD_CHOICES: [(&str, &str, ExecutionKind); 4] = [
    (
        "arduino-uno-r3",
        "Arduino Uno R3",
        ExecutionKind::Cooperative,
    ),
    (
        "esp32-devkitc-v4",
        "ESP32 DevKitC v4",
        ExecutionKind::Cooperative,
    ),
    (
        "raspberry-pi-pico",
        "Raspberry Pi Pico",
        ExecutionKind::Cooperative,
    ),
    (
        "plc-1200-open-1214",
        "PLC 1200 Open 1214",
        ExecutionKind::PlcScan,
    ),
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum ProbeTab {
    Oscilloscope,
    LogicAnalyzer,
}

pub(super) struct Simulation {
    templates: BTreeMap<String, PartTemplate>,
    scene: Scene,
    routes: dendri_canvas::RouteCache,
    camera: Camera,
    snapshot: Option<Arc<SimSnapshot>>,
    telemetry: Option<Arc<ElectricalTelemetry>>,
    seen_fault_set: BTreeSet<String>,
    registry_note: Option<String>,
    loaded: bool,
    bound_generation: u64,
    view_mode: ViewMode,
    last_canvas_size: (f64, f64),
    dragging_part: Option<(String, (i32, i32))>,
    wiring_from: Option<(String, String)>,
    pressed_actuators: BTreeSet<String>,
    pot_wipers: BTreeMap<String, f32>,
    pressure_bars: BTreeMap<String, f32>,
    probe_tab: ProbeTab,
    timebase_idx: usize,
    ch_offset: usize,
    trace_history: VecDeque<BTreeMap<String, bool>>,
    voltage_history: VecDeque<BTreeMap<String, f64>>,
}

impl Simulation {
    pub(super) fn new() -> Self {
        Self {
            templates: BTreeMap::new(),
            scene: Scene::new(),
            routes: dendri_canvas::RouteCache::default(),
            camera: Camera::default(),
            snapshot: None,
            telemetry: None,
            seen_fault_set: BTreeSet::new(),
            registry_note: None,
            loaded: false,
            bound_generation: u64::MAX,
            view_mode: ViewMode::Physical,
            last_canvas_size: (640.0, 400.0),
            dragging_part: None,
            wiring_from: None,
            pressed_actuators: BTreeSet::new(),
            pot_wipers: BTreeMap::new(),
            pressure_bars: BTreeMap::new(),
            probe_tab: ProbeTab::Oscilloscope,
            timebase_idx: 0,
            ch_offset: 0,
            trace_history: VecDeque::new(),
            voltage_history: VecDeque::new(),
        }
    }

    fn hit_test(&mut self, x: i32, y: i32) -> Hit {
        let routes = self.routes.resolve(&self.scene);
        self.scene.hit_test_routed(routes, x, y)
    }

    pub(super) fn clear_snapshot(&mut self) {
        self.snapshot = None;
        self.telemetry = None;
        self.seen_fault_set.clear();
        self.trace_history.clear();
        self.voltage_history.clear();
    }

    pub(super) fn load_registry(&mut self, assets: &Path) {
        self.loaded = true;
        match dendri_canvas::load_catalog(assets) {
            Ok(parts) => {
                self.templates = parts
                    .into_iter()
                    .map(|part| (part.asset_id.clone(), part))
                    .collect();
                self.registry_note = None;
                // Force scene sync so project boards/components pick up real templates.
                self.bound_generation = u64::MAX;
            }
            Err(err) => {
                self.templates.clear();
                self.registry_note = Some(err.to_string());
            }
        }
    }

    fn sync_project(&mut self, project: Option<&Project>, generation: u64) {
        if self.bound_generation == generation {
            return;
        }
        self.bound_generation = generation;
        self.dragging_part = None;
        self.wiring_from = None;
        self.pressed_actuators.clear();
        self.pot_wipers.clear();
        self.pressure_bars.clear();
        self.trace_history.clear();
        self.voltage_history.clear();
        self.scene.clear();
        let Some(project) = project else {
            return;
        };
        let board_ids: BTreeSet<&str> = project
            .boards
            .iter()
            .map(|board| board.id.as_str())
            .collect();
        for (idx, board) in project.boards.iter().enumerate() {
            let template = self
                .templates
                .get(&board.profile)
                .map(|tpl| tpl.for_view(self.view_mode))
                .unwrap_or_else(|| fallback_board_template(&board.profile, &board.id));
            let (ox, oy) = layout_origin(&board.layout, idx, 0);
            self.scene.place_with_id(&board.id, &template, ox, oy);
            let _ = self.scene.set_pose(
                &board.id,
                ox,
                oy,
                board.layout.rotation,
                board.layout.mirror_x,
                board.layout.mirror_y,
            );
        }
        for (idx, comp) in project.components.iter().enumerate() {
            let Some(template) = self
                .templates
                .get(&comp.profile)
                .map(|tpl| tpl.for_view(self.view_mode))
            else {
                continue;
            };
            let (ox, oy) = layout_origin(&comp.layout, idx, 384);
            self.scene.place_with_id(&comp.id, &template, ox, oy);
            let _ = self.scene.set_pose(
                &comp.id,
                ox,
                oy,
                comp.layout.rotation,
                comp.layout.mirror_x,
                comp.layout.mirror_y,
            );
            if comp.profile == "potentiometer" {
                let wiper = comp
                    .params
                    .get("wiper")
                    .and_then(|v| v.parse::<f32>().ok())
                    .unwrap_or(0.5)
                    .clamp(0.0, 1.0);
                self.pot_wipers.insert(comp.id.clone(), wiper);
            } else if comp.profile == "sensor-pressure-4-20ma" {
                let bar = comp
                    .params
                    .get("pressure_bar")
                    .and_then(|v| v.parse::<f32>().ok())
                    .unwrap_or(0.0)
                    .clamp(0.0, 10.0);
                self.pressure_bars.insert(comp.id.clone(), bar);
            }
        }
        for wire in &project.wires {
            let Some((a_part, a_port)) = wire.from.split_once('.') else {
                continue;
            };
            let Some((b_part, b_port)) = wire.to.split_once('.') else {
                continue;
            };
            if let Ok(wire_id) = self
                .scene
                .connect_with_id(&wire.id, a_part, a_port, b_part, b_port)
            {
                if board_ids.contains(a_part) {
                    let _ = self.scene.bind_signal(&wire_id, a_part, a_port);
                } else if board_ids.contains(b_part) {
                    let _ = self.scene.bind_signal(&wire_id, b_part, b_port);
                }
            }
        }
    }

    /// Store the live frame and copy digital levels onto wires. Returns the snapshot clock.
    pub(super) fn publish(&mut self, snapshot: Arc<SimSnapshot>) -> u64 {
        let time_us = snapshot.time_us;
        let mut levels = BTreeMap::new();
        let mut sample = BTreeMap::new();
        let multi = snapshot.boards.len() > 1;
        for (id, board) in &snapshot.boards {
            let mut merged = board.digital_inputs.clone();
            for (pin, high) in &board.digital_outputs {
                merged.insert(pin.clone(), *high);
            }
            for (pin, high) in &merged {
                let key = if multi {
                    format!("{id}.{pin}")
                } else {
                    pin.clone()
                };
                sample.insert(key, *high);
            }
            levels.insert(id.clone(), merged);
        }
        if !sample.is_empty() {
            if self.trace_history.len() >= MAX_TRACE_SAMPLES {
                let _ = self.trace_history.pop_front();
            }
            self.trace_history.push_back(sample);
        }
        self.scene.apply_digital(&levels);
        self.apply_component_visuals();
        self.snapshot = Some(snapshot);
        time_us
    }

    /// Stores electrical/physics/display telemetry and returns the first unseen fault message.
    pub(super) fn publish_telemetry(
        &mut self,
        telemetry: Arc<ElectricalTelemetry>,
    ) -> Option<String> {
        if !telemetry.pin_voltages.is_empty() {
            if self.voltage_history.len() >= MAX_TRACE_SAMPLES {
                let _ = self.voltage_history.pop_front();
            }
            self.voltage_history
                .push_back(telemetry.pin_voltages.clone());
        }
        let mut new_fault = None;
        for fault in &telemetry.faults {
            if self.seen_fault_set.insert(fault.clone()) && new_fault.is_none() {
                new_fault = Some(fault.clone());
            }
        }
        self.telemetry = Some(telemetry);
        self.apply_component_visuals();
        new_fault
    }

    fn apply_component_visuals(&mut self) {
        for id in &self.pressed_actuators {
            self.scene.set_part_lit(id, true);
        }
        if let Some(telemetry) = &self.telemetry {
            for (comp_id, state) in &telemetry.components {
                if self.pressed_actuators.contains(comp_id) {
                    continue;
                }
                let lit = state.energized || state.luminosity > 0.05;
                self.scene.set_part_lit(comp_id, lit);
            }
        }
    }

    /// Digital outputs published for one board. Empty when no snapshot names that board.
    #[cfg(test)]
    pub(super) fn output_levels(&self, board_id: &str) -> BTreeMap<String, bool> {
        self.snapshot
            .as_ref()
            .and_then(|snapshot| snapshot.boards.get(board_id))
            .map(|board| board.digital_outputs.clone())
            .unwrap_or_default()
    }

    /// Digital inputs & outputs merged for one board (used for live Ladder contact energization).
    pub(super) fn combined_io_levels(&self, board_id: &str) -> BTreeMap<String, bool> {
        let Some(board) = self
            .snapshot
            .as_ref()
            .and_then(|snapshot| snapshot.boards.get(board_id))
        else {
            return BTreeMap::new();
        };
        let mut merged = board.digital_inputs.clone();
        for (pin, high) in &board.digital_outputs {
            merged.insert(pin.clone(), *high);
        }
        merged
    }

    /// Live Function Block runtime overlays (`.ET`, `.CV`, `.Q`) for one board.
    pub(super) fn fb_overlays(&self, board_id: &str) -> BTreeMap<String, FbOverlay> {
        self.snapshot
            .as_ref()
            .and_then(|snapshot| snapshot.boards.get(board_id))
            .map(|board| board.fb_overlays.clone())
            .unwrap_or_default()
    }

    /// Active GRAFCET step names by chart. Empty when no snapshot names that board.
    pub(super) fn active_steps(&self, board_id: &str) -> BTreeMap<String, BTreeSet<String>> {
        self.snapshot
            .as_ref()
            .and_then(|snapshot| snapshot.boards.get(board_id))
            .map(|board| board.active_sfc_steps.clone())
            .unwrap_or_default()
    }

    /// Elapsed dwell time (`<Step>.T`, µs) for active GRAFCET steps by chart.
    pub(super) fn step_elapsed_us(
        &self,
        board_id: &str,
    ) -> BTreeMap<String, BTreeMap<String, u64>> {
        self.snapshot
            .as_ref()
            .and_then(|snapshot| snapshot.boards.get(board_id))
            .map(|board| board.sfc_step_elapsed_us.clone())
            .unwrap_or_default()
    }

    #[cfg(test)]
    pub(super) fn telemetry(&self) -> Option<&ElectricalTelemetry> {
        self.telemetry.as_deref()
    }

    fn readout(&self) -> (i32, i32, u32) {
        let x = round_i32(self.camera.origin_x).unwrap_or(0);
        let y = round_i32(self.camera.origin_y).unwrap_or(0);
        let zoom = (self.camera.zoom * 100.0).round();
        let percent = u32::try_from(round_i32(zoom).unwrap_or(100).clamp(1, 1_600)).unwrap_or(100);
        (x, y, percent)
    }
}

impl DendriEditorApp {
    pub(super) fn open_board_picker(&mut self, start: Option<SimulationStart>) {
        if self.session.project().is_some() {
            self.board_picker = Some(BoardPicker {
                start,
                use_project_code: true,
                error: None,
            });
        }
    }

    pub(super) fn pick_simulation_board(&mut self, ctx: &egui::Context) {
        let Some(mut picker) = self.board_picker.take() else {
            return;
        };
        let Some(project) = self.session.project() else {
            return;
        };
        let has_code = project.source.is_some();
        let can_run_circuit = picker.start.is_some()
            && (!project.components.is_empty() || !project.boards.is_empty());
        let response = egui::Modal::new(egui::Id::unique("choose_project_board")).show(ctx, |ui| {
            ui.heading("Choose a board");
            if has_code {
                ui.checkbox(
                    &mut picker.use_project_code,
                    "Use project code on this board",
                );
            }
            let mut selected = None;
            for (profile, name, _) in BOARD_CHOICES {
                if ui.button(name).clicked() {
                    selected = Some(profile);
                }
            }
            if let Some(error) = &picker.error {
                ui.label(error);
            }
            let circuit_only = can_run_circuit && ui.button("Simulate circuit only").clicked();
            (selected, circuit_only, ui.button("Cancel").clicked())
        });
        let (selected, circuit_only, cancel) = response.inner;
        if cancel || response.should_close() {
            return;
        }
        if circuit_only {
            if let Some(start) = picker.start {
                self.start_simulation(start);
            }
            return;
        }
        if let Some(profile) = selected {
            match self.place_project_board(profile, picker.use_project_code) {
                Ok(_) => {
                    if let Some(start) = picker.start {
                        self.start_simulation(start);
                    }
                    return;
                }
                Err(error) => picker.error = Some(error),
            }
        }
        self.board_picker = Some(picker);
    }

    fn place_project_board(
        &mut self,
        profile: &str,
        use_project_code: bool,
    ) -> Result<String, String> {
        let (_, _, execution) = BOARD_CHOICES
            .into_iter()
            .find(|(id, _, _)| *id == profile)
            .ok_or_else(|| format!("Unknown board profile `{profile}`"))?;
        let mut project = self
            .session
            .project()
            .cloned()
            .ok_or("Open a project first")?;
        let source = if use_project_code {
            project.source.take()
        } else {
            None
        };
        let moved_source = source.is_some();
        let mut board = source.as_deref().map_or_else(
            || SourceProgram::default().to_document_board(),
            SourceProgram::to_document_board,
        );
        let used_ids: BTreeSet<_> = project
            .boards
            .iter()
            .map(|board| board.id.as_str())
            .chain(
                project
                    .components
                    .iter()
                    .map(|component| component.id.as_str()),
            )
            .collect();
        let stem = profile.replace('-', "_");
        let id = (1_u32..)
            .map(|index| format!("{stem}_{index}"))
            .find(|id| !used_ids.contains(id.as_str()))
            .ok_or("Could not allocate a board ID")?;
        board.id = id.clone();
        board.profile = profile.to_owned();
        board.execution = execution;
        board.scan_period_us = (execution == ExecutionKind::PlcScan).then_some(10_000);
        if !moved_source {
            board.authoring_language = if execution == ExecutionKind::PlcScan {
                AuthoringLanguage::St
            } else {
                AuthoringLanguage::Cpp
            };
        }
        board.layout.x = project
            .boards
            .iter()
            .map(|board| board.layout.x + 332.0)
            .fold(48.0, f64::max);
        board.layout.y = 48.0;
        for comment in &mut board.comments {
            if let CommentAnchor::Board { id: anchor } = &mut comment.anchor
                && anchor == SourceProgram::DOCUMENT_ID
            {
                anchor.clone_from(&id);
            }
        }
        project.boards.push(board);
        let (diagnostics, validated) = dendri_validate::validate_for_execution(
            &project,
            super::files::execution_catalog(),
            &dendri_validate::ValidateOptions::default(),
        );
        if validated.is_none() {
            return Err(diagnostics
                .all()
                .iter()
                .filter(|diagnostic| diagnostic.severity == dendri_span::Severity::Error)
                .map(|diagnostic| diagnostic.message.as_str())
                .collect::<Vec<_>>()
                .join("\n"));
        }
        if moved_source {
            self.code.project_code_moved_to(&id);
        }
        self.session.install_project(project);
        self.session
            .focus_board(&id)
            .map_err(|error| error.to_string())?;
        self.simulation
            .sync_project(self.session.project(), self.session.simulation_generation());
        self.simulation.scene.select(Selection::Part(id.clone()));
        Ok(id)
    }

    pub(super) fn paint_simulation(&mut self, ui: &mut egui::Ui) {
        self.prepare_simulation();
        let (x, y, zoom) = self.simulation.readout();
        self.session.set_sim_readout(x, y, zoom);
        let colors = theme::palette_of(ui.ctx());
        let outline = theme::outline_color(&colors);
        let full = ui.max_rect();
        let probe_h = if full.height() >= 260.0 {
            (full.height() * 0.27).clamp(100.0, 140.0)
        } else {
            0.0
        };
        let bench_h = (full.height() - probe_h).max(100.0);
        let sidebar_w = (full.width() * 0.27)
            .clamp(168.0, 224.0)
            .min(full.width() * 0.45);

        let left_rect = Rect::from_min_size(full.min, Vec2::new(sidebar_w, bench_h));
        let canvas_rect = Rect::from_min_max(
            egui::pos2(left_rect.right(), full.top()),
            egui::pos2(full.right(), full.top() + bench_h),
        );
        let probes_rect =
            Rect::from_min_max(egui::pos2(full.left(), full.top() + bench_h), full.max);

        // 1. Left Scene Outline & Palette sidebar (strictly vertical & clipped).
        self.outline_column(ui, left_rect, &colors, outline);

        // 2. Right Circuit Bench canvas (strictly clipped to canvas_rect).
        self.canvas_view(ui, canvas_rect, (x, y, zoom), &colors);

        // 3. Bottom dockable Oscilloscope / Logic Analyzer probes strip.
        if probe_h > 0.0 {
            self.probes_panel(ui, probes_rect, &colors, outline);
        }
        let _ = ui.allocate_rect(full, Sense::hover());
    }

    pub(super) fn load_registry(&mut self, assets: &Path) {
        self.simulation.load_registry(assets);
    }

    pub(super) fn publish_snapshot(&mut self, snapshot: Arc<SimSnapshot>) {
        self.hmi.publish_snapshot(Arc::clone(&snapshot));
        let time_us = self.simulation.publish(snapshot);
        self.session.set_virtual_time_us(time_us);
    }

    fn prepare_simulation(&mut self) {
        if !self.simulation.loaded {
            match resolve_catalog_root() {
                Some(path) => self.load_registry(&path),
                None => {
                    self.simulation.loaded = true;
                    self.simulation.registry_note = Some("Asset registry not found".to_owned());
                }
            }
        }
        let generation = self.session.simulation_generation();
        let rebuild = self.simulation.bound_generation != generation;
        self.simulation
            .sync_project(self.session.project(), generation);
        if rebuild && let Some(snapshot) = self.simulation.snapshot.clone() {
            let time_us = snapshot.time_us;
            let mut levels = BTreeMap::new();
            for (id, board) in &snapshot.boards {
                let mut merged = board.digital_inputs.clone();
                for (pin, high) in &board.digital_outputs {
                    merged.insert(pin.clone(), *high);
                }
                levels.insert(id.clone(), merged);
            }
            self.simulation.scene.apply_digital(&levels);
            self.simulation.apply_component_visuals();
            self.session.set_virtual_time_us(time_us);
        }
    }

    fn outline_column(
        &mut self,
        ui: &mut egui::Ui,
        rect: Rect,
        colors: &ThemePalette,
        outline: Color,
    ) {
        let mut place_id: Option<String> = None;
        let mut rotate_part: Option<String> = None;
        let mut mirror_part: Option<(String, bool, bool)> = None;
        let mut delete_sel: Option<Selection> = None;
        let mut next_view: Option<ViewMode> = None;
        let mut fit_view = false;

        theme::clipped_pane(ui, rect, colors.bg_surface, egui::Margin::same(8), |ui| {
            ui.spacing_mut().item_spacing.y = 4.0;
            ui.label(
                egui::RichText::new("Scene outline")
                    .size(11.0)
                    .strong()
                    .color(theme::to_color32(colors.text_muted)),
            );
            if let Some(snapshot) = &self.simulation.snapshot {
                theme::badge_chip(
                    ui,
                    &format!(
                        "Snapshot {}",
                        crate::session::format_virtual_time(snapshot.time_us)
                    ),
                    colors.accent_sky,
                    outline,
                    colors,
                );
            }
            // Stack cleanly when narrow so labels never wrap letter-by-letter.
            if ui.available_width() >= 204.0 {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    if theme::toolbar_button(ui, "Outline next", false, colors).clicked() {
                        self.simulation.scene.select_offset(1);
                    }
                    if theme::toolbar_button(ui, "Outline previous", false, colors).clicked() {
                        self.simulation.scene.select_offset(-1);
                    }
                });
            } else {
                if theme::selectable_row(ui, "Outline next", false, false, colors.bg_low, colors)
                    .clicked()
                {
                    self.simulation.scene.select_offset(1);
                }
                if theme::selectable_row(
                    ui,
                    "Outline previous",
                    false,
                    false,
                    colors.bg_low,
                    colors,
                )
                .clicked()
                {
                    self.simulation.scene.select_offset(-1);
                }
            }

            // View mode (Physical 48x48 px vs IEC 60617/61082 Schematic) + Zoom-to-fit.
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = Vec2::splat(4.0);
                let is_phys = self.simulation.view_mode == ViewMode::Physical;
                if theme::toolbar_button(ui, "Physical", !is_phys, colors).clicked() && !is_phys {
                    next_view = Some(ViewMode::Physical);
                }
                if theme::toolbar_button(ui, "Schematic", is_phys, colors).clicked() && is_phys {
                    next_view = Some(ViewMode::Schematic);
                }
                if theme::toolbar_button(ui, "Fit", false, colors).clicked() {
                    fit_view = true;
                }
            });

            // Selection manipulation actions (Rotate / Mirror X / Mirror Y / Delete).
            match self.simulation.scene.selection().clone() {
                Selection::Part(ref id) => {
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = Vec2::splat(4.0);
                        if theme::toolbar_button(ui, "Rotate", false, colors).clicked() {
                            rotate_part = Some(id.clone());
                        }
                        if theme::toolbar_button(ui, "Mirror X", false, colors).clicked() {
                            mirror_part = Some((id.clone(), true, false));
                        }
                        if theme::toolbar_button(ui, "Mirror Y", false, colors).clicked() {
                            mirror_part = Some((id.clone(), false, true));
                        }
                        if theme::toolbar_button(ui, "Delete", false, colors).clicked() {
                            delete_sel = Some(Selection::Part(id.clone()));
                        }
                    });
                }
                Selection::Wire(ref id) => {
                    if theme::toolbar_button(ui, "Delete wire", false, colors).clicked() {
                        delete_sel = Some(Selection::Wire(id.clone()));
                    }
                }
                Selection::Terminal { ref part, ref port } => {
                    if self.simulation.wiring_from.is_none()
                        && theme::toolbar_button(ui, "Start wire", false, colors).clicked()
                    {
                        self.simulation.wiring_from = Some((part.clone(), port.clone()));
                    }
                }
                Selection::None => {}
            }

            ui.add_space(2.0);
            egui::ScrollArea::vertical()
                .id_salt("sim_outline_scroll")
                .max_height(ui.available_height().max(40.0))
                .show_viewport(ui, |ui, viewport| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    let entries = self.simulation.scene.outline();
                    if entries.is_empty() {
                        ui.label(
                            egui::RichText::new("No parts placed")
                                .size(11.5)
                                .color(theme::to_color32(colors.text_muted)),
                        );
                    }
                    let row_height = theme::MIN_TARGET_PX.max(ui.spacing().interact_size.y);
                    let stride = row_height + ui.spacing().item_spacing.y;
                    let first = ((viewport.min.y / stride).floor() as usize).min(entries.len());
                    let end = ((viewport.max.y / stride).ceil() as usize)
                        .saturating_add(1)
                        .clamp(first, entries.len());
                    ui.add_space(first as f32 * stride);
                    for (index, entry) in entries.iter().enumerate().take(end).skip(first) {
                        ui.push_id(("simulation_outline_row", index), |ui| {
                            if theme::selectable_row(
                                ui,
                                &entry.name,
                                entry.selected,
                                false,
                                colors.bg_surface,
                                colors,
                            )
                            .clicked()
                            {
                                self.simulation.scene.select(entry.target.clone());
                            }
                        });
                    }
                    ui.add_space((entries.len() - end) as f32 * stride);
                    ui.add_space(6.0);
                    ui.separator();
                    ui.add_space(4.0);
                    ui.label(
                        egui::RichText::new("Palette")
                            .size(11.0)
                            .strong()
                            .color(theme::to_color32(colors.text_muted)),
                    );
                    if self.simulation.templates.is_empty() {
                        let note = self
                            .simulation
                            .registry_note
                            .clone()
                            .unwrap_or_else(|| "Asset registry not found".to_owned());
                        ui.label(
                            egui::RichText::new(note)
                                .size(11.5)
                                .color(theme::to_color32(colors.text_muted)),
                        );
                    }
                    let names: Vec<(String, String)> = self
                        .simulation
                        .templates
                        .iter()
                        .map(|(id, part)| (id.clone(), part.name.clone()))
                        .collect();
                    for (id, name) in names {
                        let label = format!("Place {name}");
                        if theme::selectable_row(
                            ui,
                            &label,
                            false,
                            false,
                            colors.bg_surface,
                            colors,
                        )
                        .clicked()
                        {
                            place_id = Some(id);
                        }
                    }
                });
        });
        ui.painter().vline(
            rect.right() - 0.5,
            rect.y_range(),
            Stroke::new(1.0, theme::to_color32(outline)),
        );

        if let Some(mode) = next_view {
            self.set_view_mode(mode);
        }
        if fit_view {
            self.zoom_to_fit_scene();
        }
        if let Some(profile_id) = place_id {
            self.place_component_from_palette(&profile_id);
        }
        if let Some(part_id) = rotate_part {
            self.rotate_part_90(&part_id);
        }
        if let Some((part_id, fx, fy)) = mirror_part {
            self.mirror_part(&part_id, fx, fy);
        }
        if let Some(target) = delete_sel {
            self.delete_scene_selection(target);
        }
    }

    pub(super) fn place_component_from_palette(&mut self, profile_id: &str) {
        let Some(template) = self.simulation.templates.get(profile_id).cloned() else {
            return;
        };
        let Some(mut project) = self.session.project().cloned() else {
            self.simulation.scene.place_next(&template);
            return;
        };
        if BOARD_CHOICES.iter().any(|(id, _, _)| *id == profile_id) {
            if let Err(error) = self.place_project_board(profile_id, true) {
                self.notice = Some(error);
            }
            return;
        }
        let stem: String = profile_id
            .chars()
            .map(|ch| if ch.is_ascii_alphanumeric() { ch } else { '_' })
            .collect();
        let existing_ids: BTreeSet<String> = project
            .components
            .iter()
            .map(|c| c.id.clone())
            .chain(project.boards.iter().map(|b| b.id.clone()))
            .collect();
        let mut num: u32 = 1;
        let id = loop {
            let candidate = format!("{stem}_{num}");
            if !existing_ids.contains(&candidate) {
                break candidate;
            }
            num = num.saturating_add(1);
        };
        let slot = i32::try_from(project.components.len()).unwrap_or(0);
        let ox = 384_i32.saturating_add((slot % 4).saturating_mul(144));
        let oy = 48_i32.saturating_add((slot / 4).saturating_mul(120));
        project.components.push(ComponentInstance {
            id: id.clone(),
            profile: profile_id.to_owned(),
            label: template.name.clone(),
            layout: BoardLayout {
                x: f64::from(ox),
                y: f64::from(oy),
                rotation: 0,
                mirror_x: false,
                mirror_y: false,
            },
            params: BTreeMap::new(),
            span: Span::default(),
        });
        self.session.install_project(project);
        self.simulation
            .sync_project(self.session.project(), self.session.simulation_generation());
        self.simulation.scene.select(Selection::Part(id));
    }

    pub(super) fn connect_terminals(
        &mut self,
        a_part: &str,
        a_port: &str,
        b_part: &str,
        b_port: &str,
    ) -> bool {
        if a_part == b_part && a_port == b_port {
            return false;
        }
        let Some(mut project) = self.session.project().cloned() else {
            return self
                .simulation
                .scene
                .connect(a_part, a_port, b_part, b_port)
                .is_ok();
        };
        let from = format!("{a_part}.{a_port}");
        let to = format!("{b_part}.{b_port}");
        if project
            .wires
            .iter()
            .any(|w| (w.from == from && w.to == to) || (w.from == to && w.to == from))
        {
            self.push_toast("Wire already exists between these terminals");
            return false;
        }
        let existing: BTreeSet<String> = project.wires.iter().map(|w| w.id.clone()).collect();
        let mut idx: u32 = 1;
        let wire_id = loop {
            let candidate = format!("w_{idx}");
            if !existing.contains(&candidate) {
                break candidate;
            }
            idx = idx.saturating_add(1);
        };
        let pin_class = self
            .simulation
            .scene
            .part(a_part)
            .and_then(|p| p.pins.iter().find(|pin| pin.port_id == a_port))
            .map(|pin| pin.class);
        let signal = match pin_class {
            Some(PinClass::Power) => WireSignal::Power,
            Some(PinClass::Gnd) => WireSignal::Ground,
            Some(PinClass::AcPhase) => WireSignal::AcPhase,
            Some(PinClass::Analog) => WireSignal::Analog,
            Some(PinClass::Comm) => WireSignal::Comm,
            Some(PinClass::Pneumatic) => WireSignal::Pneumatic,
            Some(PinClass::Hydraulic) => WireSignal::Hydraulic,
            Some(
                PinClass::Digital
                | PinClass::Pwm
                | PinClass::Interrupt
                | PinClass::Reset
                | PinClass::Passive,
            )
            | None => WireSignal::Digital,
        };
        project.wires.push(Wire {
            id: wire_id.clone(),
            from: from.clone(),
            to: to.clone(),
            signal,
            waypoints: Vec::new(),
            span: Span::default(),
        });
        self.session.install_project(project);
        self.simulation
            .sync_project(self.session.project(), self.session.simulation_generation());
        self.simulation.scene.select(Selection::Wire(wire_id));
        self.push_toast(&format!("Wired {from} -> {to}"));
        true
    }

    pub(super) fn set_view_mode(&mut self, mode: ViewMode) {
        if self.simulation.view_mode == mode {
            return;
        }
        let saved_selection = self.simulation.scene.selection().clone();
        self.simulation.view_mode = mode;
        self.simulation.bound_generation = u64::MAX;
        let generation = self.session.simulation_generation();
        self.simulation
            .sync_project(self.session.project(), generation);
        self.simulation.scene.select(saved_selection);
        self.simulation.apply_component_visuals();
    }

    pub(super) fn zoom_to_fit_scene(&mut self) {
        let Some((min_x, min_y, max_x, max_y)) = self.simulation.scene.world_bounds() else {
            return;
        };
        let (vw, vh) = self.simulation.last_canvas_size;
        let pad = 48;
        self.simulation.camera.zoom_to_fit(
            min_x.saturating_sub(pad),
            min_y.saturating_sub(pad),
            max_x.saturating_add(pad),
            max_y.saturating_add(pad),
            vw.max(120.0),
            vh.max(120.0),
        );
    }

    pub(super) fn rotate_selected_part(&mut self) {
        if let Selection::Part(id) = self.simulation.scene.selection().clone() {
            self.rotate_part_90(&id);
        }
    }

    pub(super) fn mirror_selected_part(&mut self, flip_x: bool, flip_y: bool) {
        if let Selection::Part(id) = self.simulation.scene.selection().clone() {
            self.mirror_part(&id, flip_x, flip_y);
        }
    }

    pub(super) fn delete_selected_scene_item(&mut self) {
        let sel = self.simulation.scene.selection().clone();
        if matches!(sel, Selection::Part(_) | Selection::Wire(_)) {
            self.delete_scene_selection(sel);
        }
    }

    fn rotate_part_90(&mut self, part_id: &str) {
        let Some(part) = self.simulation.scene.part(part_id).cloned() else {
            return;
        };
        let next_rot = (part.rotation_deg + 90) % 360;
        let _ = self.simulation.scene.set_rotation(part_id, next_rot);
        let _ = self.session.update_part_layout(
            part_id,
            f64::from(part.origin_x),
            f64::from(part.origin_y),
            next_rot,
            part.mirror_x,
            part.mirror_y,
        );
    }

    fn mirror_part(&mut self, part_id: &str, flip_x: bool, flip_y: bool) {
        let Some(part) = self.simulation.scene.part(part_id).cloned() else {
            return;
        };
        let mx = if flip_x {
            !part.mirror_x
        } else {
            part.mirror_x
        };
        let my = if flip_y {
            !part.mirror_y
        } else {
            part.mirror_y
        };
        let _ = self.simulation.scene.set_mirror(part_id, mx, my);
        let _ = self.session.update_part_layout(
            part_id,
            f64::from(part.origin_x),
            f64::from(part.origin_y),
            part.rotation_deg,
            mx,
            my,
        );
    }

    fn delete_scene_selection(&mut self, target: Selection) {
        let Some(mut project) = self.session.project().cloned() else {
            return;
        };
        match target {
            Selection::Wire(wire_id) => {
                let before = project.wires.len();
                project.wires.retain(|w| w.id != wire_id);
                if project.wires.len() < before {
                    self.session.install_project(project);
                    self.simulation
                        .sync_project(self.session.project(), self.session.simulation_generation());
                    self.push_toast(&format!("Deleted wire {wire_id}"));
                }
            }
            Selection::Part(part_id) => {
                let is_board = project.boards.iter().any(|b| b.id == part_id);
                if is_board {
                    self.push_toast("Boards cannot be deleted from the bench");
                    return;
                }
                let before = project.components.len();
                project.components.retain(|c| c.id != part_id);
                if project.components.len() < before {
                    let prefix = format!("{part_id}.");
                    project
                        .wires
                        .retain(|w| !w.from.starts_with(&prefix) && !w.to.starts_with(&prefix));
                    self.session.install_project(project);
                    self.simulation
                        .sync_project(self.session.project(), self.session.simulation_generation());
                    self.push_toast(&format!("Deleted component {part_id}"));
                }
            }
            Selection::None | Selection::Terminal { .. } => {}
        }
    }

    fn canvas_view(
        &mut self,
        ui: &mut egui::Ui,
        rect: Rect,
        readout: (i32, i32, u32),
        colors: &ThemePalette,
    ) {
        self.simulation.last_canvas_size = (f64::from(rect.width()), f64::from(rect.height()));
        if self.simulation.wiring_from.is_some() && ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.simulation.wiring_from = None;
        }
        let response = ui.interact(
            rect,
            ui.make_persistent_id("sim_bench_canvas"),
            Sense::click_and_drag(),
        );
        if response.drag_started()
            && let Some(pointer) = response.interact_pointer_pos()
        {
            let local = pointer - rect.min;
            let (world_x, world_y) = self
                .simulation
                .camera
                .screen_to_world(f64::from(local.x), f64::from(local.y));
            if let (Some(x), Some(y)) = (round_i32(world_x), round_i32(world_y))
                && let Hit::Part { id } = self.simulation.hit_test(x, y)
                && let Some(part) = self.simulation.scene.part(&id)
            {
                let offset = (
                    x.saturating_sub(part.origin_x),
                    y.saturating_sub(part.origin_y),
                );
                self.simulation.dragging_part = Some((id.clone(), offset));
                self.simulation.scene.select(Selection::Part(id));
            }
        }
        if response.dragged() {
            if let Some((part_id, offset)) = self.simulation.dragging_part.clone() {
                if let Some(pointer) = response.interact_pointer_pos() {
                    let local = pointer - rect.min;
                    let (world_x, world_y) = self
                        .simulation
                        .camera
                        .screen_to_world(f64::from(local.x), f64::from(local.y));
                    if let (Some(x), Some(y)) = (round_i32(world_x), round_i32(world_y)) {
                        let _ = self.simulation.scene.move_part(
                            &part_id,
                            x.saturating_sub(offset.0),
                            y.saturating_sub(offset.1),
                        );
                    }
                }
            } else {
                let delta = response.drag_delta();
                self.simulation
                    .camera
                    .pan_screen(f64::from(delta.x), f64::from(delta.y));
            }
        }
        if response.drag_stopped()
            && let Some((part_id, _)) = self.simulation.dragging_part.take()
            && let Some(part) = self.simulation.scene.part(&part_id).cloned()
        {
            let _ = self.session.update_part_layout(
                &part_id,
                f64::from(part.origin_x),
                f64::from(part.origin_y),
                part.rotation_deg,
                part.mirror_x,
                part.mirror_y,
            );
        }
        let scroll = ui.input(|input| input.smooth_scroll_delta.y);
        if response.hovered()
            && scroll != 0.0
            && let Some(pointer) = response.hover_pos()
        {
            let local = pointer - rect.min;
            let factor = if scroll > 0.0 { 1.1 } else { 1.0 / 1.1 };
            self.simulation
                .camera
                .zoom_at(f64::from(local.x), f64::from(local.y), factor);
        }
        if response.clicked()
            && let Some(pointer) = response.interact_pointer_pos()
        {
            let local = pointer - rect.min;
            let (world_x, world_y) = self
                .simulation
                .camera
                .screen_to_world(f64::from(local.x), f64::from(local.y));
            if let (Some(x), Some(y)) = (round_i32(world_x), round_i32(world_y)) {
                let hit = self.simulation.hit_test(x, y);
                match hit.clone() {
                    Hit::Terminal { part, port } => {
                        if let Some((a_part, a_port)) = self.simulation.wiring_from.take() {
                            if a_part != part || a_port != port {
                                let _ = self.connect_terminals(&a_part, &a_port, &part, &port);
                            }
                        } else {
                            self.simulation.wiring_from = Some((part.clone(), port.clone()));
                            self.simulation
                                .scene
                                .select(Selection::Terminal { part, port });
                        }
                    }
                    Hit::Part { id } => {
                        self.simulation.wiring_from = None;
                        if self
                            .session
                            .project()
                            .is_some_and(|proj| proj.boards.iter().any(|b| b.id == id))
                        {
                            let _ = self.session.inspect_board(&id);
                        }
                        self.toggle_actuator_if_applicable(&id);
                        self.simulation.scene.select(Selection::Part(id));
                    }
                    Hit::Wire { id } => {
                        self.simulation.wiring_from = None;
                        self.simulation.scene.select(Selection::Wire(id));
                    }
                    Hit::Empty => {
                        self.simulation.wiring_from = None;
                        self.simulation.scene.select(Selection::None);
                    }
                }
            }
        }

        let view_w = round_i32(f64::from(rect.width())).unwrap_or(1).max(1);
        let view_h = round_i32(f64::from(rect.height())).unwrap_or(1).max(1);
        let routes = self.simulation.routes.resolve(&self.simulation.scene);
        let ops = dendri_canvas::paint_ops_routed(
            &self.simulation.scene,
            &self.simulation.camera,
            view_w,
            view_h,
            routes,
        );
        let canvas = theme::canvas_palette_of(ui.ctx(), self.prefs.canvas_follows_theme);
        paint_ops(ui, rect, &self.simulation.camera, &ops, &canvas);

        let painter = ui.painter_at(rect);
        let outline = theme::outline_color(&canvas);

        // Live rubber-band orthogonal wire preview when wiring from a terminal.
        if let Some((ref a_part, ref a_port)) = self.simulation.wiring_from
            && let Some(origin_pt) = self.simulation.scene.pin_world(a_part, a_port)
        {
            let start_pos = screen(rect.min, &self.simulation.camera, origin_pt);
            if let Some(cursor) = response.hover_pos() {
                let elbow = egui::pos2(cursor.x, start_pos.y);
                let stroke = Stroke::new(2.0, theme::to_color32(canvas.accent_cyan));
                theme::dashed_line(&painter, start_pos, elbow, stroke, 6.0, 4.0);
                theme::dashed_line(&painter, elbow, cursor, stroke, 6.0, 4.0);
            }
            paint_canvas_chip(
                &painter,
                egui::pos2(rect.left() + 8.0, rect.top() + 8.0),
                &format!("Wiring {a_part}.{a_port} -> click target pin (Esc cancels)"),
                canvas.accent_cyan,
                &canvas,
            );
        }

        // Live SPICE component readouts (mA / BURNED / physical plant position) on the canvas.
        if let Some(telemetry) = &self.simulation.telemetry {
            for (comp_id, state) in &telemetry.components {
                if let Some(part) = self.simulation.scene.part(comp_id) {
                    let badge = if state.burned {
                        Some(("BURNED".to_owned(), canvas.status_fault))
                    } else if state.luminosity > 0.05 || state.current_ma.abs() >= 0.5 {
                        Some((
                            format!("{:.1} mA", state.current_ma.abs()),
                            canvas.status_running,
                        ))
                    } else if state.power_mw >= 10.0 {
                        Some((format!("{:.0} mW", state.power_mw), canvas.status_paused))
                    } else {
                        None
                    };
                    if let Some((text, fg)) = badge {
                        let pos = screen(
                            rect.min,
                            &self.simulation.camera,
                            (part.origin_x, part.origin_y.saturating_sub(14)),
                        );
                        if rect.contains(pos) {
                            painter.text(
                                pos,
                                egui::Align2::LEFT_BOTTOM,
                                text,
                                egui::FontId::new(10.0, egui::FontFamily::Monospace),
                                theme::to_color32(fg),
                            );
                        }
                    }
                }
            }
            for (comp_id, signals) in &telemetry.physics {
                if let Some(part) = self.simulation.scene.part(comp_id) {
                    let summary = if let Some(mm) = signals.get("position_mm") {
                        Some(format!("{mm:.1} mm"))
                    } else {
                        signals.iter().next().map(|(k, v)| format!("{k}={v:.2}"))
                    };
                    if let Some(text) = summary {
                        let pos = screen(
                            rect.min,
                            &self.simulation.camera,
                            (part.origin_x, part.origin_y.saturating_sub(14)),
                        );
                        if rect.contains(pos) {
                            painter.text(
                                pos,
                                egui::Align2::LEFT_BOTTOM,
                                text,
                                egui::FontId::new(10.0, egui::FontFamily::Monospace),
                                theme::to_color32(canvas.accent_cyan),
                            );
                        }
                    }
                }
            }

            // Active electrical fault banner (top-left of canvas).
            if let Some(first_fault) = telemetry.faults.first() {
                let y = if self.simulation.wiring_from.is_some() {
                    rect.top() + 34.0
                } else {
                    rect.top() + 8.0
                };
                paint_canvas_chip(
                    &painter,
                    egui::pos2(rect.left() + 8.0, y),
                    first_fault,
                    canvas.status_fault,
                    &canvas,
                );
            }

            // Live HD44780 LCD readout overlay (top-right below coord pill) if any display printed.
            if let Some((disp_id, lines)) = telemetry
                .displays
                .iter()
                .find(|(_, lines)| lines.iter().any(|l| !l.trim().is_empty()))
            {
                let lcd_rect = Rect::from_min_size(
                    egui::pos2(rect.right() - 188.0, rect.top() + 34.0),
                    Vec2::new(180.0, 52.0),
                );
                if lcd_rect.left() > rect.left() + 8.0 && lcd_rect.bottom() < rect.bottom() - 40.0 {
                    painter.rect(
                        lcd_rect,
                        CornerRadius::same(RADIUS_SM),
                        theme::to_color32(canvas.bg_low),
                        Stroke::new(1.0, theme::to_color32(canvas.accent_cyan)),
                        egui::StrokeKind::Inside,
                    );
                    painter.text(
                        egui::pos2(lcd_rect.left() + 6.0, lcd_rect.top() + 8.0),
                        egui::Align2::LEFT_CENTER,
                        format!("LCD {disp_id}"),
                        egui::FontId::new(9.5, egui::FontFamily::Monospace),
                        theme::to_color32(canvas.text_muted),
                    );
                    for (idx, line) in lines.iter().take(2).enumerate() {
                        painter.text(
                            egui::pos2(
                                lcd_rect.left() + 6.0,
                                lcd_rect.top() + 22.0 + (idx as f32) * 14.0,
                            ),
                            egui::Align2::LEFT_CENTER,
                            line,
                            egui::FontId::new(11.0, egui::FontFamily::Monospace),
                            theme::to_color32(canvas.status_running),
                        );
                    }
                }
            }
        }

        // Top-right subtle viewport coordinate/zoom badge.
        let badge_text = format!("x {} · y {} · {}%", readout.0, readout.1, readout.2);
        let galley = painter.layout_no_wrap(
            badge_text,
            egui::FontId::new(11.0, egui::FontFamily::Monospace),
            theme::to_color32(canvas.text_muted),
        );
        let pill_w = galley.size().x + 12.0;
        let pill_rect = Rect::from_min_size(
            egui::pos2(rect.right() - pill_w - 8.0, rect.top() + 8.0),
            Vec2::new(pill_w, 20.0),
        );
        if pill_rect.left() > rect.left() + 8.0 {
            painter.rect(
                pill_rect,
                CornerRadius::same(RADIUS_SM),
                theme::to_color32(canvas.bg_panel),
                Stroke::new(1.0, theme::to_color32(outline)),
                egui::StrokeKind::Inside,
            );
            painter.galley(
                egui::pos2(
                    pill_rect.left() + 6.0,
                    pill_rect.center().y - galley.size().y * 0.5,
                ),
                galley,
                theme::to_color32(canvas.text_muted),
            );
        }

        // Bottom-left quick interactive hardware controls bar (switches + pots + pressure sensors).
        self.paint_actuator_bar(ui, rect, colors);
    }

    fn paint_actuator_bar(&mut self, ui: &mut egui::Ui, rect: Rect, colors: &ThemePalette) {
        let actuators: Vec<(String, bool)> = self
            .simulation
            .scene
            .outline()
            .into_iter()
            .filter_map(|entry| match entry.target {
                Selection::Part(id) => {
                    let part = self.simulation.scene.part(&id)?;
                    if is_interactive_actuator(&part.asset_id) {
                        let pressed = self.simulation.pressed_actuators.contains(&id);
                        Some((id, pressed))
                    } else {
                        None
                    }
                }
                Selection::None | Selection::Terminal { .. } | Selection::Wire(_) => None,
            })
            .collect();
        let pots: Vec<(String, f32)> = self
            .simulation
            .pot_wipers
            .iter()
            .map(|(k, v)| (k.clone(), *v))
            .collect();
        let sensors: Vec<(String, f32)> = self
            .simulation
            .pressure_bars
            .iter()
            .map(|(k, v)| (k.clone(), *v))
            .collect();

        if actuators.is_empty() && pots.is_empty() && sensors.is_empty() {
            return;
        }
        if rect.width() < 180.0 || rect.height() < 80.0 {
            return;
        }

        let bar_rect = Rect::from_min_max(
            egui::pos2(rect.left() + 8.0, rect.bottom() - 36.0),
            egui::pos2(rect.right() - 8.0, rect.bottom() - 6.0),
        );
        let mut toggled = None;
        let mut updated_pot: Option<(String, f32)> = None;
        let mut updated_bar: Option<(String, f32)> = None;
        ui.scope_builder(
            egui::UiBuilder::new()
                .max_rect(bar_rect)
                .layout(egui::Layout::left_to_right(egui::Align::Center)),
            |ui| {
                ui.set_clip_rect(rect.intersect(ui.clip_rect()));
                egui::Frame::NONE
                    .fill(theme::to_color32(colors.bg_panel))
                    .stroke(Stroke::new(
                        1.0,
                        theme::to_color32(theme::outline_color(colors)),
                    ))
                    .corner_radius(CornerRadius::same(RADIUS_SM))
                    .inner_margin(egui::Margin::symmetric(6, 3))
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        for (id, pressed) in &actuators {
                            let label = if *pressed {
                                format!("{id}: PRESSED")
                            } else {
                                format!("{id}: RELEASED")
                            };
                            let clicked = if *pressed {
                                theme::primary_button(ui, &label, colors).clicked()
                            } else {
                                theme::toolbar_button(ui, &label, true, colors).clicked()
                            };
                            if clicked {
                                toggled = Some(id.clone());
                            }
                        }
                        for (id, val) in &pots {
                            let mut wiper = *val;
                            ui.label(
                                egui::RichText::new(format!("{id}:"))
                                    .size(11.0)
                                    .family(egui::FontFamily::Monospace)
                                    .color(theme::to_color32(colors.text_muted)),
                            );
                            if ui
                                .add(
                                    egui::Slider::new(&mut wiper, 0.0..=1.0)
                                        .show_value(false)
                                        .max_decimals(2),
                                )
                                .changed()
                            {
                                updated_pot = Some((id.clone(), wiper));
                            }
                            ui.label(
                                egui::RichText::new(format!("{:.0}%", wiper * 100.0))
                                    .size(11.0)
                                    .family(egui::FontFamily::Monospace)
                                    .color(theme::to_color32(colors.accent_cyan)),
                            );
                        }
                        for (id, val) in &sensors {
                            let mut bar = *val;
                            ui.label(
                                egui::RichText::new(format!("{id}:"))
                                    .size(11.0)
                                    .family(egui::FontFamily::Monospace)
                                    .color(theme::to_color32(colors.text_muted)),
                            );
                            if ui
                                .add(
                                    egui::Slider::new(&mut bar, 0.0..=10.0)
                                        .show_value(false)
                                        .max_decimals(1),
                                )
                                .changed()
                            {
                                updated_bar = Some((id.clone(), bar));
                            }
                            ui.label(
                                egui::RichText::new(format!("{bar:.1} bar"))
                                    .size(11.0)
                                    .family(egui::FontFamily::Monospace)
                                    .color(theme::to_color32(colors.accent_cyan)),
                            );
                        }
                    });
            },
        );
        if let Some(id) = toggled {
            self.toggle_actuator_if_applicable(&id);
        }
        if let Some((id, wiper)) = updated_pot {
            self.simulation.pot_wipers.insert(id.clone(), wiper);
            self.live.set_potentiometer(&id, f64::from(wiper));
        }
        if let Some((id, bar)) = updated_bar {
            self.simulation.pressure_bars.insert(id.clone(), bar);
            self.live.set_pressure_sensor(&id, f64::from(bar), 10.0);
        }
    }

    fn probes_panel(
        &mut self,
        ui: &mut egui::Ui,
        rect: Rect,
        colors: &ThemePalette,
        outline: Color,
    ) {
        let tab_h = 28.0;
        let tab_rect = Rect::from_min_size(rect.min, Vec2::new(rect.width(), tab_h));
        let wave_rect = Rect::from_min_max(egui::pos2(rect.left(), tab_rect.bottom()), rect.max);

        ui.painter()
            .rect_filled(tab_rect, 0.0, theme::to_color32(colors.bg_main));
        ui.scope_builder(
            egui::UiBuilder::new()
                .max_rect(tab_rect.shrink2(Vec2::new(6.0, 0.0)))
                .layout(egui::Layout::left_to_right(egui::Align::Center)),
            |ui| {
                ui.set_clip_rect(tab_rect.intersect(ui.clip_rect()));
                ui.spacing_mut().item_spacing.x = 2.0;
                if theme::tab_button(
                    ui,
                    "Oscilloscope",
                    self.simulation.probe_tab == ProbeTab::Oscilloscope,
                    colors,
                )
                .clicked()
                {
                    self.simulation.probe_tab = ProbeTab::Oscilloscope;
                }
                if theme::tab_button(
                    ui,
                    "Logic Analyzer",
                    self.simulation.probe_tab == ProbeTab::LogicAnalyzer,
                    colors,
                )
                .clicked()
                {
                    self.simulation.probe_tab = ProbeTab::LogicAnalyzer;
                }
                if ui
                    .add(
                        egui::Button::new(
                            egui::RichText::new("Cycle CH")
                                .size(11.0)
                                .family(egui::FontFamily::Monospace)
                                .color(theme::to_color32(colors.text_muted)),
                        )
                        .frame(false)
                        .min_size(Vec2::new(MIN_TARGET_PX, 24.0)),
                    )
                    .on_hover_text("Cycle probed board pins")
                    .clicked()
                {
                    self.simulation.ch_offset = self.simulation.ch_offset.saturating_add(1);
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let tb = TIMEBASES
                        .get(self.simulation.timebase_idx % TIMEBASES.len())
                        .copied()
                        .unwrap_or("1 ms/div");
                    if ui
                        .add(
                            egui::Button::new(
                                egui::RichText::new(tb)
                                    .size(11.5)
                                    .family(egui::FontFamily::Monospace)
                                    .color(theme::to_color32(colors.text_muted)),
                            )
                            .frame(false)
                            .min_size(Vec2::new(MIN_TARGET_PX, 24.0)),
                        )
                        .on_hover_text("Cycle timebase")
                        .clicked()
                    {
                        self.simulation.timebase_idx =
                            (self.simulation.timebase_idx + 1) % TIMEBASES.len();
                    }
                });
            },
        );
        ui.painter().hline(
            rect.x_range(),
            rect.top() + 0.5,
            Stroke::new(1.0, theme::to_color32(outline)),
        );
        ui.painter().hline(
            rect.x_range(),
            tab_rect.bottom() - 0.5,
            Stroke::new(1.0, theme::to_color32(outline)),
        );

        let canvas = theme::canvas_palette_of(ui.ctx(), self.prefs.canvas_follows_theme);
        paint_probes(
            ui.painter_at(wave_rect),
            wave_rect,
            self.simulation.probe_tab,
            &self.simulation.trace_history,
            &self.simulation.voltage_history,
            self.simulation.ch_offset,
            &canvas,
        );
    }

    pub(super) fn toggle_actuator_if_applicable(&mut self, part_id: &str) {
        let Some(part) = self.simulation.scene.part(part_id).cloned() else {
            return;
        };
        if !is_interactive_actuator(&part.asset_id) {
            return;
        }
        let pressed = if self.simulation.pressed_actuators.remove(part_id) {
            false
        } else {
            self.simulation.pressed_actuators.insert(part_id.to_owned());
            true
        };
        self.simulation.scene.set_part_lit(part_id, pressed);
        let signal_port = part
            .pins
            .iter()
            .find(|pin| !matches!(pin.class, PinClass::Power | PinClass::Gnd))
            .map(|pin| pin.port_id.as_str())
            .unwrap_or("NO");
        if pressed {
            self.live.set_external_digital(part_id, signal_port, true);
        } else {
            self.live.clear_external_digital(part_id, signal_port);
        }
    }
}

fn paint_canvas_chip(
    painter: &egui::Painter,
    min: Pos2,
    text: &str,
    fg: Color,
    canvas: &ThemePalette,
) {
    let galley = painter.layout_no_wrap(
        text.to_owned(),
        egui::FontId::new(11.0, egui::FontFamily::Monospace),
        theme::to_color32(fg),
    );
    let pill_rect = Rect::from_min_size(min, Vec2::new(galley.size().x + 12.0, 20.0));
    painter.rect(
        pill_rect,
        CornerRadius::same(RADIUS_SM),
        theme::to_color32(canvas.bg_panel),
        Stroke::new(1.0, theme::to_color32(fg)),
        egui::StrokeKind::Inside,
    );
    painter.galley(
        egui::pos2(
            pill_rect.left() + 6.0,
            pill_rect.center().y - galley.size().y * 0.5,
        ),
        galley,
        theme::to_color32(fg),
    );
}

fn is_interactive_actuator(asset_id: &str) -> bool {
    asset_id.contains("pushbutton") || asset_id.contains("tactile") || asset_id.contains("switch")
}

fn layout_origin(layout: &BoardLayout, index: usize, base_x: i32) -> (i32, i32) {
    if layout.x != 0.0 || layout.y != 0.0 {
        let x = round_i32(layout.x).unwrap_or(base_x);
        let y = round_i32(layout.y).unwrap_or(0);
        (x, y)
    } else {
        let slot = i32::try_from(index).unwrap_or(0);
        (base_x.saturating_add(slot.saturating_mul(240)), 48)
    }
}

fn fallback_board_template(profile: &str, name: &str) -> PartTemplate {
    PartTemplate {
        asset_id: profile.to_owned(),
        name: name.to_owned(),
        width: 240,
        height: 192,
        pins: Vec::<TemplatePin>::new(),
        artwork: None,
        schematic: None,
    }
}

fn resolve_catalog_root() -> Option<PathBuf> {
    let mut candidates = Vec::new();
    if let Some(root) = super::files::asset_root() {
        candidates.push(root);
    }
    if let Some(env) = std::env::var_os("DENDRI_ASSETS") {
        candidates.push(PathBuf::from(env));
    }
    if let Ok(cwd) = std::env::current_dir() {
        candidates.push(cwd.join("assets"));
    }
    candidates
        .into_iter()
        .find(|dir| dir.join("components").is_dir() || dir.join("boards").is_dir())
}

fn select_probe_keys(all_keys: &[String], offset: usize, max_count: usize) -> Vec<String> {
    if all_keys.is_empty() {
        return Vec::new();
    }
    let count = all_keys.len().min(max_count);
    let start = offset % all_keys.len();
    let mut chosen = Vec::with_capacity(count);
    for idx in 0..count {
        if let Some(key) = all_keys.get((start + idx) % all_keys.len()) {
            chosen.push(key.clone());
        }
    }
    chosen
}

#[allow(clippy::too_many_arguments)]
fn paint_probes(
    painter: egui::Painter,
    rect: Rect,
    tab: ProbeTab,
    history: &VecDeque<BTreeMap<String, bool>>,
    voltage_history: &VecDeque<BTreeMap<String, f64>>,
    ch_offset: usize,
    canvas: &ThemePalette,
) {
    painter.rect_filled(rect, 0.0, theme::to_color32(canvas.bg_editor));
    let ch_colors = [canvas.accent_cyan, canvas.status_paused];

    match tab {
        ProbeTab::Oscilloscope => {
            let mid_y = rect.center().y;
            theme::dashed_line(
                &painter,
                egui::pos2(rect.left(), mid_y),
                egui::pos2(rect.right(), mid_y),
                Stroke::new(1.0, ink(Ink::ModuleGrid, canvas)),
                4.0,
                4.0,
            );
            let plot = rect.shrink2(Vec2::new(8.0, 18.0));
            let use_analog = !voltage_history.is_empty();
            let all_keys: Vec<String> = if use_analog {
                voltage_history
                    .back()
                    .map(|sample| sample.keys().cloned().collect())
                    .unwrap_or_default()
            } else {
                history
                    .back()
                    .map(|sample| sample.keys().cloned().collect())
                    .unwrap_or_default()
            };
            let mut keys = select_probe_keys(&all_keys, ch_offset, 2);
            if keys.is_empty() {
                keys.push("D2".to_owned());
                keys.push("D13".to_owned());
            }
            let header_span = (rect.width() * 0.48).max(120.0);
            for (idx, key) in keys.iter().enumerate() {
                let color =
                    theme::to_color32(ch_colors.get(idx).copied().unwrap_or(canvas.accent_cyan));
                let readout_label = if use_analog {
                    let latest = voltage_history
                        .back()
                        .and_then(|s| s.get(key))
                        .copied()
                        .unwrap_or(0.0);
                    let (v_min, v_max) = voltage_range(voltage_history, key);
                    format!("CH{idx} {key}  {latest:.2}V ({v_min:.1}-{v_max:.1}V)")
                } else {
                    format!("CH{idx} {key}")
                };
                painter.text(
                    egui::pos2(
                        rect.left() + 10.0 + (idx as f32) * header_span,
                        rect.top() + 9.0,
                    ),
                    egui::Align2::LEFT_CENTER,
                    readout_label,
                    egui::FontId::new(10.5, egui::FontFamily::Monospace),
                    color,
                );
                let y_low = if idx == 0 {
                    plot.bottom() - 2.0
                } else {
                    plot.center().y + 10.0
                };
                let y_high = if idx == 0 {
                    plot.center().y - 4.0
                } else {
                    plot.top() + 4.0
                };
                if use_analog {
                    paint_voltage_trace(
                        &painter,
                        plot.left(),
                        plot.right(),
                        y_low,
                        y_high,
                        voltage_history,
                        key,
                        color,
                        idx == 1,
                    );
                } else if !history.is_empty() {
                    paint_step_trace(
                        &painter,
                        plot.left(),
                        plot.right(),
                        y_low,
                        y_high,
                        history,
                        key,
                        color,
                        idx == 1,
                    );
                }
            }
            if history.is_empty() && voltage_history.is_empty() {
                painter.text(
                    egui::pos2(rect.center().x, rect.center().y + 4.0),
                    egui::Align2::CENTER_CENTER,
                    "Waiting for simulation — press Play or Step",
                    egui::FontId::new(11.0, egui::FontFamily::Monospace),
                    theme::to_color32(canvas.text_muted),
                );
            }
        }
        ProbeTab::LogicAnalyzer => {
            let all_keys: Vec<String> = history
                .back()
                .map(|sample| sample.keys().cloned().collect())
                .unwrap_or_default();
            let mut keys = select_probe_keys(&all_keys, ch_offset, 2);
            if keys.is_empty() {
                keys.push("D2".to_owned());
                keys.push("D13".to_owned());
            }
            let lane_h = (rect.height() / (keys.len().max(1) as f32)).max(22.0);
            for (idx, key) in keys.iter().enumerate() {
                let top = rect.top() + (idx as f32) * lane_h;
                let lane = Rect::from_min_size(
                    egui::pos2(rect.left(), top),
                    Vec2::new(rect.width(), lane_h),
                );
                if idx > 0 {
                    painter.hline(
                        lane.x_range(),
                        lane.top(),
                        Stroke::new(1.0, ink(Ink::SubGrid, canvas)),
                    );
                }
                let color =
                    theme::to_color32(ch_colors.get(idx).copied().unwrap_or(canvas.accent_cyan));
                painter.text(
                    egui::pos2(lane.left() + 10.0, lane.center().y),
                    egui::Align2::LEFT_CENTER,
                    format!("CH{idx} {key}"),
                    egui::FontId::new(11.0, egui::FontFamily::Monospace),
                    color,
                );
                let wave_l = (lane.left() + 116.0).min(lane.right() - 56.0);
                let wave_r = (lane.right() - 56.0).max(wave_l + 8.0);
                paint_step_trace(
                    &painter,
                    wave_l,
                    wave_r,
                    lane.bottom() - 6.0,
                    lane.top() + 6.0,
                    history,
                    key,
                    color,
                    false,
                );
                let level_label = match history.back().and_then(|s| s.get(key)).copied() {
                    Some(true) => "HIGH",
                    Some(false) => "LOW",
                    None => "IDLE",
                };
                painter.text(
                    egui::pos2(lane.right() - 10.0, lane.center().y),
                    egui::Align2::RIGHT_CENTER,
                    level_label,
                    egui::FontId::new(11.0, egui::FontFamily::Monospace),
                    theme::to_color32(canvas.text_heading),
                );
            }
        }
    }
}

fn voltage_range(history: &VecDeque<BTreeMap<String, f64>>, key: &str) -> (f64, f64) {
    let mut min_v = f64::INFINITY;
    let mut max_v = f64::NEG_INFINITY;
    for sample in history {
        if let Some(&v) = sample.get(key) {
            min_v = min_v.min(v);
            max_v = max_v.max(v);
        }
    }
    if !min_v.is_finite() || !max_v.is_finite() {
        (0.0, 0.0)
    } else {
        (min_v, max_v)
    }
}

#[allow(clippy::too_many_arguments)]
fn paint_voltage_trace(
    painter: &egui::Painter,
    x_left: f32,
    x_right: f32,
    y_low: f32,
    y_high: f32,
    history: &VecDeque<BTreeMap<String, f64>>,
    key: &str,
    color: Color32,
    dashed: bool,
) {
    let stroke = Stroke::new(1.8, color);
    if history.is_empty() {
        return;
    }
    let (_, max_v) = voltage_range(history, key);
    let full_scale = if max_v > 6.5 { 24.0 } else { 5.0 };
    let map_y = |v: f64| -> f32 {
        let norm = (v / full_scale).clamp(0.0, 1.0) as f32;
        y_low + (y_high - y_low) * norm
    };
    let width = (x_right - x_left).max(1.0);
    let denom = history.len().saturating_sub(1).max(1) as f32;
    let step_x = width / denom;
    let mut prev_x = x_left;
    let mut prev_y = map_y(
        history
            .front()
            .and_then(|s| s.get(key))
            .copied()
            .unwrap_or(0.0),
    );
    for (idx, sample) in history.iter().enumerate().skip(1) {
        let x = x_left + (idx as f32) * step_x;
        let y = map_y(sample.get(key).copied().unwrap_or(0.0));
        let a = egui::pos2(prev_x, prev_y);
        let b = egui::pos2(x, y);
        if dashed {
            theme::dashed_line(painter, a, b, stroke, 6.0, 3.0);
        } else {
            painter.line_segment([a, b], stroke);
        }
        prev_x = x;
        prev_y = y;
    }
    if prev_x < x_right {
        let a = egui::pos2(prev_x, prev_y);
        let b = egui::pos2(x_right, prev_y);
        if dashed {
            theme::dashed_line(painter, a, b, stroke, 6.0, 3.0);
        } else {
            painter.line_segment([a, b], stroke);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn paint_step_trace(
    painter: &egui::Painter,
    x_left: f32,
    x_right: f32,
    y_low: f32,
    y_high: f32,
    history: &VecDeque<BTreeMap<String, bool>>,
    key: &str,
    color: Color32,
    dashed: bool,
) {
    let stroke = Stroke::new(1.8, color);
    if history.is_empty() {
        let a = egui::pos2(x_left, y_low);
        let b = egui::pos2(x_right, y_low);
        if dashed {
            theme::dashed_line(painter, a, b, stroke, 6.0, 4.0);
        } else {
            painter.line_segment([a, b], stroke);
        }
        return;
    }
    let width = (x_right - x_left).max(1.0);
    let denom = history.len().saturating_sub(1).max(1) as f32;
    let step_x = width / denom;
    let mut prev_x = x_left;
    let mut prev_y = if history
        .front()
        .and_then(|sample| sample.get(key))
        .copied()
        .unwrap_or(false)
    {
        y_high
    } else {
        y_low
    };
    for (idx, sample) in history.iter().enumerate().skip(1) {
        let x = x_left + (idx as f32) * step_x;
        let y = if sample.get(key).copied().unwrap_or(false) {
            y_high
        } else {
            y_low
        };
        let a = egui::pos2(prev_x, prev_y);
        let b = egui::pos2(x, prev_y);
        if dashed {
            theme::dashed_line(painter, a, b, stroke, 6.0, 3.0);
        } else {
            painter.line_segment([a, b], stroke);
        }
        if (y - prev_y).abs() > 0.5 {
            painter.line_segment([b, egui::pos2(x, y)], stroke);
        }
        prev_x = x;
        prev_y = y;
    }
    if prev_x < x_right {
        let a = egui::pos2(prev_x, prev_y);
        let b = egui::pos2(x_right, prev_y);
        if dashed {
            theme::dashed_line(painter, a, b, stroke, 6.0, 3.0);
        } else {
            painter.line_segment([a, b], stroke);
        }
    }
}

fn paint_ops(ui: &egui::Ui, rect: Rect, camera: &Camera, ops: &[PaintOp], canvas: &ThemePalette) {
    let painter = ui.painter_at(rect);
    let clip = painter.clip_rect();
    for op in ops {
        match op {
            PaintOp::Backdrop => {
                painter.rect_filled(rect, 0.0, theme::to_color32(canvas.bg_editor));
            }
            PaintOp::Grid { a, b, fine } => {
                let color = if *fine {
                    ink(Ink::SubGrid, canvas)
                } else {
                    ink(Ink::ModuleGrid, canvas)
                };
                painter.line_segment(
                    [screen(rect.min, camera, *a), screen(rect.min, camera, *b)],
                    Stroke::new(1.0, color),
                );
            }
            PaintOp::Body {
                corners,
                lit,
                selected,
                artwork,
            } => {
                if let Some(body) = bounds(rect.min, camera, corners)
                    && clip.intersects(body)
                {
                    if let Some(art) = artwork
                        && let Some(handle) = part_texture(ui.ctx(), art)
                    {
                        painter.image(
                            handle.id(),
                            body,
                            egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                            theme::untinted(),
                        );
                        if *lit {
                            painter.rect_stroke(
                                body,
                                0.0,
                                Stroke::new(2.0, ink(Ink::Lit, canvas)),
                                egui::StrokeKind::Inside,
                            );
                        }
                    } else {
                        let color = if *lit {
                            ink(Ink::Lit, canvas)
                        } else {
                            ink(Ink::PartBody, canvas)
                        };
                        painter.rect_filled(body, 0.0, color);
                    }
                    if *selected {
                        painter.rect_stroke(
                            body,
                            0.0,
                            Stroke::new(2.0, ink(Ink::Selection, canvas)),
                            egui::StrokeKind::Inside,
                        );
                    }
                }
            }
            PaintOp::Wire {
                points,
                class,
                level,
            } => {
                draw_wire(
                    &painter,
                    rect.min,
                    camera,
                    points,
                    ink(Ink::Pin(*class), canvas),
                    *level,
                );
            }
            PaintOp::Jump { at, class } => {
                let pos = screen(rect.min, camera, *at);
                if !clip.expand(8.0).contains(pos) {
                    continue;
                }
                painter.circle_stroke(pos, 4.0, Stroke::new(1.5, ink(Ink::Pin(*class), canvas)));
            }
            PaintOp::Junction { at, class }
            | PaintOp::PinMark {
                at,
                class,
                selected: false,
            } => {
                let pos = screen(rect.min, camera, *at);
                if !clip.expand(8.0).contains(pos) {
                    continue;
                }
                painter.circle_filled(pos, 4.0, ink(Ink::Pin(*class), canvas));
            }
            PaintOp::PinMark {
                at,
                class,
                selected: true,
            } => {
                let pos = screen(rect.min, camera, *at);
                if !clip.expand(8.0).contains(pos) {
                    continue;
                }
                painter.circle_filled(pos, 4.0, ink(Ink::Pin(*class), canvas));
                painter.circle_stroke(pos, 6.0, Stroke::new(2.0, ink(Ink::Selection, canvas)));
            }
        }
    }
}

fn draw_wire(
    painter: &egui::Painter,
    origin: Pos2,
    camera: &Camera,
    points: &[(i32, i32)],
    color: Color32,
    level: LogicLevel,
) {
    let mut previous = None;
    for point in points {
        let start = previous.replace(*point);
        if let Some(prev) = start {
            let a = screen(origin, camera, prev);
            let b = screen(origin, camera, *point);
            if !painter
                .clip_rect()
                .expand(2.0)
                .intersects(Rect::from_two_pos(a, b))
            {
                continue;
            }
            match level {
                LogicLevel::High => {
                    painter.line_segment([a, b], Stroke::new(2.0, color));
                }
                LogicLevel::Low => dashed(painter, a, b, color, 6.0),
                LogicLevel::Idle => dashed(painter, a, b, color, 3.0),
            }
        }
    }
}

fn dashed(painter: &egui::Painter, a: Pos2, b: Pos2, color: Color32, dash: f32) {
    let delta = b - a;
    let length = delta.length();
    if length < 1.0 {
        return;
    }
    let step = delta / length;
    let mut cursor = 0.0;
    let mut on = true;
    while cursor < length {
        let end = (cursor + dash).min(length);
        if on {
            painter.line_segment([a + step * cursor, a + step * end], Stroke::new(2.0, color));
        }
        cursor = end;
        on = !on;
    }
}

fn part_texture(ctx: &egui::Context, art: &dendri_canvas::BodyArt) -> Option<egui::TextureHandle> {
    let id = egui::Id::unique((
        "dendri-part",
        art.width,
        art.height,
        art.rgba.as_ptr() as usize,
    ));
    if let Some(handle) = ctx.data(|data| data.get_temp::<egui::TextureHandle>(id)) {
        return Some(handle);
    }
    let width = usize::try_from(art.width).ok()?;
    let height = usize::try_from(art.height).ok()?;
    let expected = width.checked_mul(height)?.checked_mul(4)?;
    if art.rgba.len() != expected {
        return None;
    }
    let image = theme::premultiplied_image(width, height, &art.rgba);
    let handle = ctx.load_texture(
        format!("dendri-part-{}x{}", art.width, art.height),
        image,
        egui::TextureOptions::LINEAR,
    );
    ctx.data_mut(|data| data.insert_temp(id, handle.clone()));
    Some(handle)
}

fn bounds(origin: Pos2, camera: &Camera, corners: &[(i32, i32); 4]) -> Option<Rect> {
    let mut min = screen(origin, camera, *corners.first()?);
    let mut max = min;
    for corner in corners {
        let point = screen(origin, camera, *corner);
        min = min.min(point);
        max = max.max(point);
    }
    Some(Rect::from_min_max(min, max))
}

fn screen(origin: Pos2, camera: &Camera, point: (i32, i32)) -> Pos2 {
    let (x, y) = camera.world_to_screen(point.0, point.1);
    origin + Vec2::new(f32_of(x), f32_of(y))
}

fn ink(token: Ink, palette: &ThemePalette) -> Color32 {
    theme::to_color32(token.color_in(palette))
}

fn f32_of(value: f64) -> f32 {
    if value.is_finite() { value as f32 } else { 0.0 }
}

fn round_i32(value: f64) -> Option<i32> {
    if !value.is_finite() {
        return None;
    }
    i32::try_from(value.round() as i64).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keymap::Action;
    use crate::prefs::Preferences;
    use crate::session::AppKind;
    use dendri_sim_kernel::BoardSnapshot;
    use std::path::PathBuf;

    fn app() -> DendriEditorApp {
        DendriEditorApp::with_preferences(Preferences::default(), None, false)
    }

    fn snapshot(high: bool) -> Arc<SimSnapshot> {
        let mut digital = BTreeMap::new();
        digital.insert("13".to_owned(), high);
        let mut boards = BTreeMap::new();
        boards.insert(
            "uno".to_owned(),
            BoardSnapshot {
                board_id: "uno".to_owned(),
                time_us: 1_500_000,
                fiber_cycles: 0,
                digital_outputs: digital,
                digital_inputs: BTreeMap::new(),
                analog_outputs: BTreeMap::new(),
                pwm_outputs: BTreeMap::new(),
                active_sfc_steps: BTreeMap::new(),
                sfc_step_elapsed_us: BTreeMap::new(),
                fb_overlays: BTreeMap::new(),
                trace_len: 0,
            },
        );
        Arc::new(SimSnapshot {
            time_us: 1_500_000,
            seed: 1,
            boards,
            global_trace_len: 0,
            last_error: None,
        })
    }

    #[test]
    fn snapshot_sets_the_clock_without_advancing_it() {
        let mut app = app();
        app.publish_snapshot(snapshot(true));
        let text = app.session.status_text(Some(AppKind::Simulation));
        assert_eq!(text.clock, "00:00:01.500");
        assert!(text.summary.contains("x 0"));
        assert!(text.summary.contains("zoom 100%"));
        app.publish_snapshot(snapshot(true));
        assert_eq!(
            app.session.status_text(Some(AppKind::Simulation)).clock,
            "00:00:01.500"
        );
        assert!(app.simulation.snapshot.is_some());
    }

    #[test]
    fn scene_outline_is_in_the_simulation_window() {
        use egui_kittest::kittest::Queryable;
        let assets = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets");
        let mut harness = egui_kittest::Harness::builder()
            .with_size(egui::vec2(1280.0, 800.0))
            .build_eframe(|_cc| {
                let mut app = app();
                app.load_registry(&assets);
                app.perform(Action::OpenSimulation);
                app
            });
        let _ = harness.run_ok();
        assert!(harness.query_by_label("Scene outline").is_some());
        assert!(harness.query_by_label("Outline next").is_some());
        assert!(harness.query_by_label("Outline previous").is_some());
        assert!(
            harness
                .query_by_label("Place Indicator LED (5 mm)")
                .is_some()
        );
        assert!(harness.query_by_label("LadderPLC").is_none());
        assert!(harness.query_by_label("GRAFCET").is_none());
        assert!(harness.query_by_label("Files").is_none());
    }

    #[test]
    fn catalog_loads_boards_and_populates_scene_from_project() {
        let assets = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets");
        let starter = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../assets/templates/uno-button-led.toml");
        let mut app = app();
        app.session.open_path(&starter).expect("starter");
        app.load_registry(&assets);
        assert!(app.simulation.templates.contains_key("arduino-uno-r3"));
        assert!(app.simulation.templates.contains_key("led"));
        app.prepare_simulation();
        assert!(
            app.simulation.scene.part("uno").is_some(),
            "starter Uno board should be placed on the bench"
        );
        assert_ne!(
            Ink::ModuleGrid.color_in(&ThemePalette::LIGHT),
            Ink::ModuleGrid.color_in(&ThemePalette::DARK)
        );
        assert_ne!(
            Ink::Pin(PinClass::Digital).color_in(&ThemePalette::LIGHT),
            Ink::Pin(PinClass::Digital).color_in(&ThemePalette::DARK)
        );
    }

    fn wait_for_live(app: &mut DendriEditorApp, ready: impl Fn(&DendriEditorApp) -> bool) -> bool {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(4);
        while std::time::Instant::now() < deadline {
            app.poll_live(None);
            if ready(app) {
                return true;
            }
            std::thread::sleep(std::time::Duration::from_millis(15));
        }
        false
    }

    #[test]
    #[cfg(feature = "performance-benchmarks")]
    fn desktop_project_scaling() {
        use std::fmt::Write as _;
        use std::time::Instant;

        fn measure(
            label: &str,
            size: usize,
            harness: &mut egui_kittest::Harness<'_, DendriEditorApp>,
            mut change: impl FnMut(&mut DendriEditorApp, usize),
        ) -> u128 {
            let mut timings = Vec::new();
            for index in 0..55 {
                let started = Instant::now();
                change(harness.state_mut(), index);
                harness.run_steps(1);
                if index >= 4 {
                    timings.push(started.elapsed().as_micros());
                }
            }
            timings.sort_unstable();
            let [p50, p95, p99] =
                [25, 48, 50].map(|index| timings.get(index).copied().unwrap_or(0));
            println!("desktop {label} size={size} p50_us={p50} p95_us={p95} p99_us={p99}");
            p50
        }

        for size in [32, 256] {
            let assets = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets");
            let mut fixture = String::from(include_str!(
                "../../../../assets/templates/uno-button-led.toml"
            ));
            for index in 0..=size {
                writeln!(
                    fixture,
                    r#"
[[components]]
id = "scale_{index}"
profile = "resistor"

[components.layout]
x = {}
y = {}
"#,
                    96 + (index % 16) * 144,
                    192 + (index / 16) * 96
                )
                .unwrap();
                if index > 0 {
                    writeln!(
                        fixture,
                        r#"
[[wires]]
id = "link_{index}"
from = "scale_{}.2"
to = "scale_{index}.1"
signal = "analog"
"#,
                        index - 1
                    )
                    .unwrap();
                }
            }
            let project = dendri_project::load_project_str(&fixture, None).unwrap();
            let mut harness = egui_kittest::Harness::builder()
                .with_size(egui::vec2(1280.0, 800.0))
                .build_eframe(|_| {
                    let mut app = app();
                    app.session.install_project(project);
                    app.load_registry(&assets);
                    app.perform(Action::OpenSimulation);
                    app
                });
            let _ = harness.run_ok();
            assert!(harness.state().simulation.scene.part("scale_0").is_some());

            let cached = measure("idle_cached", size, &mut harness, |_, _| {});
            let rerouted = measure("idle_rerouted", size, &mut harness, |app, _| {
                app.simulation.routes = dendri_canvas::RouteCache::default();
            });
            if size == 256 {
                println!(
                    "desktop route_cache_speedup={:.2}x",
                    rerouted as f64 / cached.max(1) as f64
                );
            }
            measure("drag", size, &mut harness, |app, index| {
                let offset = if index % 2 == 0 { 0 } else { 48 };
                app.simulation
                    .scene
                    .move_part("scale_0", 96 + offset, 192)
                    .unwrap();
            });
            measure("zoom", size, &mut harness, |app, index| {
                let scale = if index % 2 == 0 { 1.1 } else { 1.0 / 1.1 };
                app.simulation.camera.zoom_at(300.0, 200.0, scale);
            });
            measure("maximize", size, &mut harness, |app, _| {
                app.perform(Action::Maximize);
            });

            harness.state_mut().perform(Action::OpenCodeStudio);
            let _ = harness.run_ok();
            let mut code = "#include <Arduino.h>\n".to_owned();
            for index in 0..size {
                writeln!(code, "int counter_{index} = {index};").unwrap();
            }
            let sketches = [0, 1].map(|value| {
                format!(
                    "{code}void setup() {{}}\nvoid loop() {{ counter_0 = {value}; delay(1); }}\n"
                )
            });
            measure("edit", size, &mut harness, |app, index| {
                app.code.apply_cpp(&sketches[index % 2]).unwrap();
                app.publish_code();
            });
            measure("reapply", size, &mut harness, |app, _| {
                app.code.apply_cpp(&sketches[0]).unwrap();
                app.publish_code();
            });
        }
    }

    #[test]
    fn desktop_default_starter_pushbutton_drives_d13_and_the_led() {
        let assets = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets");
        let mut app = app();
        app.finish_startup(Some(assets.clone()));
        app.load_registry(&assets);
        app.prepare_simulation();
        for part in ["uno", "pb_btn", "r_led", "led_status"] {
            assert!(app.simulation.scene.part(part).is_some(), "{part}");
        }

        app.perform(Action::Play);
        for pressed in [false, true, false] {
            if pressed || app.simulation.pressed_actuators.contains("pb_btn") {
                app.toggle_actuator_if_applicable("pb_btn");
            }
            assert!(
                wait_for_live(&mut app, |app| {
                    let Some(tel) = app.simulation.telemetry() else {
                        return false;
                    };
                    let (Some(d2), Some(d13), Some(led)) = (
                        tel.pin_voltages.get("uno.D2"),
                        tel.pin_voltages.get("uno.D13"),
                        tel.components.get("led_status"),
                    ) else {
                        return false;
                    };
                    if pressed {
                        *d2 < 0.1
                            && *d13 > 4.5
                            && (7.0..11.0).contains(&led.current_ma)
                            && led.luminosity > 0.3
                            && !led.burned
                    } else {
                        *d2 > 4.5 && *d13 < 0.1 && led.luminosity < 1e-3
                    }
                }),
                "D2, D13 and LED telemetry when pressed={pressed}: {:?}",
                app.simulation.telemetry(),
            );
        }
        app.perform(Action::Pause);
    }

    #[test]
    fn uno_plc_cell_spice_end_to_end_actuation_and_voltage_telemetry() {
        let assets = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets");
        let cell = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../assets/templates/uno-plc-cell.toml");
        let mut app = app();
        app.session.open_path(&cell).expect("uno-plc-cell template");
        app.load_registry(&assets);
        app.prepare_simulation();
        assert!(app.simulation.scene.part("uno").is_some());
        assert!(app.simulation.scene.part("plc").is_some());
        assert!(app.simulation.scene.part("pb_start").is_some());
        assert!(app.simulation.scene.part("lamp_pilot").is_some());

        app.perform(Action::Play);
        // 1. Wait for live SPICE voltage telemetry to arrive.
        assert!(
            wait_for_live(&mut app, |a| a
                .simulation
                .telemetry()
                .is_some_and(|t| t.pin_voltages.contains_key("plc.Ia.0"))),
            "expected live SPICE pin voltages for plc.Ia.0"
        );
        let initial_qa = app
            .simulation
            .telemetry()
            .and_then(|t| t.pin_voltages.get("plc.Qa.0"))
            .copied()
            .unwrap_or(-1.0);
        assert!(
            initial_qa < 1.0,
            "plc.Qa.0 should start low before 2 presses, got {initial_qa}V"
        );

        // 2. First physical press of pb_start (24V switch closes -> plc.Ia.0 ~ 24V, CV = 1).
        app.toggle_actuator_if_applicable("pb_start");
        assert!(
            wait_for_live(&mut app, |a| a
                .simulation
                .telemetry()
                .and_then(|t| t.pin_voltages.get("plc.Ia.0"))
                .is_some_and(|&v| v > 20.0)),
            "closing pb_start should drive plc.Ia.0 to ~24V"
        );
        assert!(
            wait_for_live(&mut app, |a| a
                .simulation
                .fb_overlays("plc")
                .get("start_cnt")
                .and_then(|ov| ov.cv)
                == Some(1)),
            "first press should increment CTU start_cnt to CV=1"
        );

        // 3. Release pb_start -> plc.Ia.0 drops back near 0V.
        app.toggle_actuator_if_applicable("pb_start");
        assert!(
            wait_for_live(&mut app, |a| a
                .simulation
                .telemetry()
                .and_then(|t| t.pin_voltages.get("plc.Ia.0"))
                .is_some_and(|&v| v < 2.0)),
            "releasing pb_start should return plc.Ia.0 near 0V"
        );

        // 4. Second press -> CTU reaches PV=2, Q=true, plc.Qa.0 ~ 24V, lamp_pilot lights up!
        app.toggle_actuator_if_applicable("pb_start");
        assert!(
            wait_for_live(&mut app, |a| a
                .simulation
                .telemetry()
                .and_then(|t| t.pin_voltages.get("plc.Qa.0"))
                .is_some_and(|&v| v > 20.0)),
            "second press should latch plc.Qa.0 to ~24V"
        );
        let lamp = app
            .simulation
            .telemetry()
            .and_then(|t| t.components.get("lamp_pilot"))
            .expect("lamp_pilot telemetry");
        assert!(
            lamp.luminosity > 0.05 && !lamp.burned && lamp.current_ma > 5.0,
            "lamp_pilot should illuminate cleanly in SPICE: {lamp:?}"
        );
        assert!(
            app.simulation
                .scene
                .part("lamp_pilot")
                .is_some_and(|p| p.lit),
            "lamp_pilot scene part should be marked lit"
        );
        let ov = app
            .simulation
            .fb_overlays("plc")
            .get("start_cnt")
            .cloned()
            .expect("start_cnt overlay");
        assert_eq!(ov.cv, Some(2));
        assert_eq!(ov.pv, Some(2));
        assert!(ov.q);

        app.perform(Action::Pause);
    }

    #[test]
    fn palette_placement_and_pin_wiring_persist_into_project() {
        let assets = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets");
        let starter = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../assets/templates/uno-button-led.toml");
        let mut app = app();
        app.session.open_path(&starter).expect("starter");
        app.load_registry(&assets);
        app.prepare_simulation();
        let before_comps = app.session.project().expect("proj").components.len();
        let before_wires = app.session.project().expect("proj").wires.len();

        app.place_component_from_palette("resistor");
        app.place_component_from_palette("led");
        let after_comps = app.session.project().expect("proj").components.len();
        assert_eq!(after_comps, before_comps + 2);
        assert!(app.session.is_dirty());

        let r_id = app
            .session
            .project()
            .expect("proj")
            .components
            .iter()
            .rev()
            .find(|c| c.profile == "resistor")
            .expect("resistor")
            .id
            .clone();
        assert!(app.connect_terminals("uno", "D13", &r_id, "1"));
        assert_eq!(
            app.session.project().expect("proj").wires.len(),
            before_wires + 1
        );
    }

    #[test]
    fn spice_electrical_fault_surfaces_for_unprotected_led() {
        let assets = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets");
        let starter = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../assets/templates/uno-button-led.toml");
        let mut app = app();
        app.session.open_path(&starter).expect("starter");
        app.load_registry(&assets);
        app.prepare_simulation();

        // Wire an LED directly between 5V rail and GND (no limiting resistor -> guaranteed overcurrent!).
        let mut proj = app.session.project().expect("proj").clone();
        proj.components.push(ComponentInstance {
            id: "led_bad".to_owned(),
            profile: "led".to_owned(),
            label: "Unprotected LED".to_owned(),
            layout: BoardLayout::default(),
            params: BTreeMap::new(),
            span: Span::default(),
        });
        proj.wires.push(Wire {
            id: "w_bad_a".to_owned(),
            from: "uno.5V".to_owned(),
            to: "led_bad.A".to_owned(),
            signal: WireSignal::Power,
            waypoints: Vec::new(),
            span: Span::default(),
        });
        proj.wires.push(Wire {
            id: "w_bad_k".to_owned(),
            from: "led_bad.K".to_owned(),
            to: "uno.GND".to_owned(),
            signal: WireSignal::Ground,
            waypoints: Vec::new(),
            span: Span::default(),
        });
        app.session.install_project(proj);
        app.perform(Action::Play);

        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
        let mut burned = false;
        while std::time::Instant::now() < deadline {
            app.poll_live(None);
            if let Some(tel) = app.simulation.telemetry()
                && tel.components.get("led_bad").is_some_and(|c| c.burned)
                && !tel.faults.is_empty()
            {
                burned = true;
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(15));
        }
        assert!(
            burned,
            "unprotected LED on 5V rail should burn and report E_CIRCUIT fault"
        );
        app.perform(Action::Pause);
    }

    #[test]
    fn physical_and_schematic_views_switch_cleanly_keeping_orthogonal_wires() {
        let assets = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets");
        let cell = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../assets/templates/uno-plc-cell.toml");
        let mut app = app();
        app.session.open_path(&cell).expect("uno-plc-cell");
        app.load_registry(&assets);
        app.prepare_simulation();

        let led_tpl = app.simulation.templates.get("led").expect("led template");
        assert!(
            led_tpl.schematic.is_some(),
            "led must expose schematic view"
        );
        let phys_art = app
            .simulation
            .scene
            .part("led_status")
            .and_then(|p| p.artwork.clone());

        app.set_view_mode(ViewMode::Schematic);
        assert_eq!(app.simulation.view_mode, ViewMode::Schematic);
        let schem_art = app
            .simulation
            .scene
            .part("led_status")
            .and_then(|p| p.artwork.clone());
        assert_ne!(
            phys_art, schem_art,
            "switching to Schematic view must swap rendered artwork"
        );
        let ops = dendri_canvas::paint_ops(&app.simulation.scene, &app.simulation.camera, 800, 600);
        assert!(
            dendri_canvas::wires_are_orthogonal(&ops),
            "all wires must remain strictly orthogonal in Schematic view"
        );

        app.zoom_to_fit_scene();
        assert!(app.simulation.scene.world_bounds().is_some());
        assert!(app.simulation.camera.zoom > 0.0);

        app.set_view_mode(ViewMode::Physical);
        assert_eq!(app.simulation.view_mode, ViewMode::Physical);
    }

    #[test]
    fn unified_undo_redo_and_mirror_persist_across_session() {
        let assets = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets");
        let starter = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../assets/templates/uno-button-led.toml");
        let mut app = app();
        app.session.open_path(&starter).expect("starter");
        app.load_registry(&assets);
        app.prepare_simulation();
        assert!(!app.session.can_undo());

        let base_comps = app.session.project().expect("proj").components.len();
        let base_wires = app.session.project().expect("proj").wires.len();

        app.place_component_from_palette("resistor");
        let r_id = app
            .session
            .project()
            .expect("proj")
            .components
            .last()
            .expect("resistor")
            .id
            .clone();
        assert!(app.connect_terminals("uno", "D13", &r_id, "1"));
        app.simulation.scene.select(Selection::Part(r_id.clone()));
        app.mirror_selected_part(true, false);
        assert!(
            app.session
                .project()
                .expect("proj")
                .components
                .iter()
                .find(|c| c.id == r_id)
                .is_some_and(|c| c.layout.mirror_x)
        );
        assert!(app.session.can_undo());

        // Undo mirror -> Undo wire -> Undo component placement
        app.live_undo();
        assert!(
            app.session
                .project()
                .expect("proj")
                .components
                .iter()
                .find(|c| c.id == r_id)
                .is_some_and(|c| !c.layout.mirror_x)
        );
        app.live_undo();
        assert_eq!(app.session.project().expect("proj").wires.len(), base_wires);
        app.live_undo();
        assert_eq!(
            app.session.project().expect("proj").components.len(),
            base_comps
        );
        assert!(app.session.can_redo());

        // Redo component placement -> Redo wire -> Redo mirror
        app.live_redo();
        app.live_redo();
        app.live_redo();
        assert_eq!(
            app.session.project().expect("proj").components.len(),
            base_comps + 1
        );
        assert_eq!(
            app.session.project().expect("proj").wires.len(),
            base_wires + 1
        );
        assert!(
            app.session
                .project()
                .expect("proj")
                .components
                .iter()
                .find(|c| c.id == r_id)
                .is_some_and(|c| c.layout.mirror_x)
        );
    }
}
