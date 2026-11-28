//! Simulation window: registry parts, orthogonal canvas, scene outline, live snapshot.

use super::DendriEditorApp;
use crate::theme::{self, MIN_TARGET_PX, RADIUS_SM};
use dendri_ast::Project;
use dendri_canvas::{Camera, Hit, Ink, LogicLevel, PaintOp, PartTemplate, Scene, TemplatePin};
use dendri_sim_kernel::SimSnapshot;
use dendri_theme::{Color, PinClass, ThemePalette};
use egui::{Color32, CornerRadius, Pos2, Rect, Sense, Stroke, Vec2};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Arc;

const MAX_TRACE_SAMPLES: usize = 64;
const TIMEBASES: [&str; 3] = ["1 ms/div", "10 ms/div", "50 ms/div"];

#[derive(Clone, Copy, PartialEq, Eq)]
enum ProbeTab {
    Oscilloscope,
    LogicAnalyzer,
}

pub(super) struct Simulation {
    templates: BTreeMap<String, PartTemplate>,
    scene: Scene,
    camera: Camera,
    snapshot: Option<Arc<SimSnapshot>>,
    registry_note: Option<String>,
    loaded: bool,
    bound_generation: u64,
    dragging_part: Option<(String, (i32, i32))>,
    pressed_actuators: BTreeSet<String>,
    probe_tab: ProbeTab,
    timebase_idx: usize,
    trace_history: VecDeque<BTreeMap<String, bool>>,
}

impl Simulation {
    pub(super) fn new() -> Self {
        Self {
            templates: BTreeMap::new(),
            scene: Scene::new(),
            camera: Camera::default(),
            snapshot: None,
            registry_note: None,
            loaded: false,
            bound_generation: u64::MAX,
            dragging_part: None,
            pressed_actuators: BTreeSet::new(),
            probe_tab: ProbeTab::Oscilloscope,
            timebase_idx: 0,
            trace_history: VecDeque::new(),
        }
    }

    pub(super) fn clear_snapshot(&mut self) {
        self.snapshot = None;
        self.trace_history.clear();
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
        self.pressed_actuators.clear();
        self.trace_history.clear();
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
                .cloned()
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
            let Some(template) = self.templates.get(&comp.profile).cloned() else {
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
            levels.insert(id.clone(), board.digital_outputs.clone());
            for (pin, high) in &board.digital_outputs {
                let key = if multi {
                    format!("{id}.{pin}")
                } else {
                    pin.clone()
                };
                sample.insert(key, *high);
            }
        }
        if !sample.is_empty() {
            if self.trace_history.len() >= MAX_TRACE_SAMPLES {
                let _ = self.trace_history.pop_front();
            }
            self.trace_history.push_back(sample);
        }
        self.scene.apply_digital(&levels);
        self.snapshot = Some(snapshot);
        time_us
    }

    /// Digital outputs published for one board. Empty when no snapshot names that board.
    pub(super) fn output_levels(&self, board_id: &str) -> BTreeMap<String, bool> {
        self.snapshot
            .as_ref()
            .and_then(|snapshot| snapshot.boards.get(board_id))
            .map(|board| board.digital_outputs.clone())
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

    fn readout(&self) -> (i32, i32, u32) {
        let x = round_i32(self.camera.origin_x).unwrap_or(0);
        let y = round_i32(self.camera.origin_y).unwrap_or(0);
        let zoom = (self.camera.zoom * 100.0).round();
        let percent = u32::try_from(round_i32(zoom).unwrap_or(100).clamp(1, 1_600)).unwrap_or(100);
        (x, y, percent)
    }
}

impl DendriEditorApp {
    pub(super) fn paint_simulation(&mut self, ui: &mut egui::Ui) {
        self.prepare_simulation();
        let (x, y, zoom) = self.simulation.readout();
        self.session.set_sim_readout(x, y, zoom);
        let colors = theme::palette_of(ui.ctx());
        let outline = theme::outline_color(&colors);
        let full = ui.max_rect();
        let probe_h = if full.height() >= 260.0 {
            (full.height() * 0.25).clamp(96.0, 130.0)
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
        let generation = self.session.project_generation();
        self.simulation
            .sync_project(self.session.project(), generation);
        if let Some(snapshot) = self.simulation.snapshot.clone() {
            let time_us = snapshot.time_us;
            let mut levels = BTreeMap::new();
            for (id, board) in &snapshot.boards {
                levels.insert(id.clone(), board.digital_outputs.clone());
            }
            self.simulation.scene.apply_digital(&levels);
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
            ui.add_space(2.0);
            egui::ScrollArea::vertical()
                .id_salt("sim_outline_scroll")
                .max_height(ui.available_height().max(40.0))
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    let entries = self.simulation.scene.outline();
                    if entries.is_empty() {
                        ui.label(
                            egui::RichText::new("No parts placed")
                                .size(11.5)
                                .color(theme::to_color32(colors.text_muted)),
                        );
                    }
                    for entry in &entries {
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
                    }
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
                            && let Some(template) = self.simulation.templates.get(&id).cloned()
                        {
                            self.simulation.scene.place_next(&template);
                        }
                    }
                });
        });
        ui.painter().vline(
            rect.right() - 0.5,
            rect.y_range(),
            Stroke::new(1.0, theme::to_color32(outline)),
        );
    }

    fn canvas_view(
        &mut self,
        ui: &mut egui::Ui,
        rect: Rect,
        readout: (i32, i32, u32),
        colors: &ThemePalette,
    ) {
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
                && let Hit::Part { id } = self.simulation.scene.hit_test(x, y)
                && let Some(part) = self.simulation.scene.part(&id)
            {
                let offset = (
                    x.saturating_sub(part.origin_x),
                    y.saturating_sub(part.origin_y),
                );
                self.simulation.dragging_part = Some((id.clone(), offset));
                self.simulation
                    .scene
                    .select(dendri_canvas::Selection::Part(id));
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
        if response.drag_stopped() {
            self.simulation.dragging_part = None;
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
                let hit = self.simulation.scene.hit_test(x, y);
                if let Hit::Part { ref id } = hit {
                    self.toggle_actuator_if_applicable(id);
                }
                self.simulation.scene.select(selection_of(hit));
            }
        }
        let view_w = round_i32(f64::from(rect.width())).unwrap_or(1).max(1);
        let view_h = round_i32(f64::from(rect.height())).unwrap_or(1).max(1);
        let ops = dendri_canvas::paint_ops(
            &self.simulation.scene,
            &self.simulation.camera,
            view_w,
            view_h,
        );
        let canvas = theme::canvas_palette_of(ui.ctx(), self.prefs.canvas_follows_theme);
        paint_ops(ui, rect, &self.simulation.camera, &ops, &canvas);

        // Top-right subtle viewport coordinate/zoom badge.
        let painter = ui.painter_at(rect);
        let outline = theme::outline_color(&canvas);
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

        // Bottom-left quick interactive hardware controls bar (matching SimulationWindow.tsx).
        let actuators: Vec<(String, bool)> = self
            .simulation
            .scene
            .outline()
            .into_iter()
            .filter_map(|entry| match entry.target {
                dendri_canvas::Selection::Part(id) => {
                    let part = self.simulation.scene.part(&id)?;
                    if is_interactive_actuator(&part.asset_id) {
                        let pressed = self.simulation.pressed_actuators.contains(&id);
                        Some((id, pressed))
                    } else {
                        None
                    }
                }
                dendri_canvas::Selection::None
                | dendri_canvas::Selection::Terminal { .. }
                | dendri_canvas::Selection::Wire(_) => None,
            })
            .collect();
        if !actuators.is_empty() && rect.width() >= 180.0 && rect.height() >= 80.0 {
            let bar_rect = Rect::from_min_max(
                egui::pos2(rect.left() + 8.0, rect.bottom() - 36.0),
                egui::pos2(rect.right() - 8.0, rect.bottom() - 6.0),
            );
            let mut toggled = None;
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
                        });
                },
            );
            if let Some(id) = toggled {
                self.toggle_actuator_if_applicable(&id);
            }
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
            &canvas,
        );
    }

    fn toggle_actuator_if_applicable(&mut self, part_id: &str) {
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
        for pin in &part.pins {
            if matches!(pin.class, PinClass::Power | PinClass::Gnd) {
                continue;
            }
            if pressed {
                self.live.set_external_digital(part_id, &pin.port_id, true);
            } else {
                self.live.clear_external_digital(part_id, &pin.port_id);
            }
        }
    }
}

fn is_interactive_actuator(asset_id: &str) -> bool {
    asset_id.contains("pushbutton") || asset_id.contains("tactile") || asset_id.contains("switch")
}

fn layout_origin(layout: &dendri_ast::BoardLayout, index: usize, base_x: i32) -> (i32, i32) {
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

fn selection_of(hit: Hit) -> dendri_canvas::Selection {
    match hit {
        Hit::Empty => dendri_canvas::Selection::None,
        Hit::Part { id } => dendri_canvas::Selection::Part(id),
        Hit::Terminal { part, port } => dendri_canvas::Selection::Terminal { part, port },
        Hit::Wire { id } => dendri_canvas::Selection::Wire(id),
    }
}

fn paint_probes(
    painter: egui::Painter,
    rect: Rect,
    tab: ProbeTab,
    history: &VecDeque<BTreeMap<String, bool>>,
    canvas: &ThemePalette,
) {
    painter.rect_filled(rect, 0.0, theme::to_color32(canvas.bg_editor));
    let mut keys: Vec<String> = history
        .back()
        .map(|sample| sample.keys().cloned().collect())
        .unwrap_or_default();
    if keys.is_empty() {
        keys.push("D2".to_owned());
        keys.push("D13".to_owned());
    }
    keys.truncate(2);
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
            let plot = rect.shrink2(Vec2::new(8.0, 16.0));
            for (idx, key) in keys.iter().enumerate() {
                let color =
                    theme::to_color32(ch_colors.get(idx).copied().unwrap_or(canvas.accent_cyan));
                painter.text(
                    egui::pos2(rect.left() + 10.0 + (idx as f32) * 96.0, rect.top() + 9.0),
                    egui::Align2::LEFT_CENTER,
                    format!("CH{idx} {key}"),
                    egui::FontId::new(10.5, egui::FontFamily::Monospace),
                    color,
                );
                if !history.is_empty() {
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
            if history.is_empty() {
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
            let lane_h = (rect.height() / 2.0).max(22.0);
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
                let wave_l = (lane.left() + 92.0).min(lane.right() - 56.0);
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
                if let Some(body) = bounds(rect.min, camera, corners) {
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
                painter.circle_stroke(
                    screen(rect.min, camera, *at),
                    4.0,
                    Stroke::new(1.5, ink(Ink::Pin(*class), canvas)),
                );
            }
            PaintOp::Junction { at, class }
            | PaintOp::PinMark {
                at,
                class,
                selected: false,
            } => {
                painter.circle_filled(
                    screen(rect.min, camera, *at),
                    4.0,
                    ink(Ink::Pin(*class), canvas),
                );
            }
            PaintOp::PinMark {
                at,
                class,
                selected: true,
            } => {
                painter.circle_filled(
                    screen(rect.min, camera, *at),
                    4.0,
                    ink(Ink::Pin(*class), canvas),
                );
                painter.circle_stroke(
                    screen(rect.min, camera, *at),
                    6.0,
                    Stroke::new(2.0, ink(Ink::Selection, canvas)),
                );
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
        if let Some(prev) = previous {
            let a = screen(origin, camera, prev);
            let b = screen(origin, camera, *point);
            match level {
                LogicLevel::High => {
                    painter.line_segment([a, b], Stroke::new(2.0, color));
                }
                LogicLevel::Low => dashed(painter, a, b, color, 6.0),
                LogicLevel::Idle => dashed(painter, a, b, color, 3.0),
            }
        }
        previous = Some(*point);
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
                analog_outputs: BTreeMap::new(),
                pwm_outputs: BTreeMap::new(),
                active_sfc_steps: BTreeMap::new(),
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
}
