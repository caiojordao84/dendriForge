//! LadderPLC over `PouBody::Network`.
//!
//! Edits go through `SyncEngine::upsert_pou`. Power on a contact or coil is read from the
//! published `SimSnapshot` digital outputs. The document never stores a `__rail_` temporary.

use super::DendriEditorApp;
use crate::theme::{self, RADIUS_SM};
use dendri_ast::{
    Board, HardwareKind, LValue, LadderBoxKind, LadderCell, LadderCellKind, LadderCoilKind,
    LadderCompareOp, LadderContactKind, LadderNetwork, LadderRung, NodeId, Pou, PouBody, Project,
};
use dendri_frontend_core::BoardContext;
use dendri_span::Span;
use dendri_sync::{BoardDoc, SyncEngine};
use dendri_theme::{Color, ThemePalette};
use dendri_validate::MemoryProfileCatalog;
use egui::{CornerRadius, Rect, Sense, Stroke, Vec2};
use std::collections::BTreeMap;

enum Tool {
    NormallyOpen,
    NormallyClosed,
    Coil,
}

pub(super) struct LadderPlc {
    catalog: MemoryProfileCatalog,
    project: Option<Project>,
    doc: Option<BoardDoc>,
    bound_generation: u64,
    bound_board_gen: u64,
    selected: Option<String>,
    notice: Option<String>,
    updated: bool,
    next_id: u32,
}

impl LadderPlc {
    pub(super) fn new() -> Self {
        Self {
            catalog: MemoryProfileCatalog::builtin_reference(),
            project: None,
            doc: None,
            bound_generation: u64::MAX,
            bound_board_gen: u64::MAX,
            selected: None,
            notice: None,
            updated: false,
            next_id: 0,
        }
    }

    pub(super) fn attach_with_board_gen(
        &mut self,
        generation: u64,
        board_gen: u64,
        project: Option<Project>,
        board_id: Option<&str>,
    ) {
        if self.bound_generation == generation && self.bound_board_gen == board_gen {
            return;
        }
        self.bound_board_gen = board_gen;
        self.bound_generation = u64::MAX;
        self.attach(generation, project, board_id);
    }

    pub(super) fn attach(
        &mut self,
        generation: u64,
        project: Option<Project>,
        board_id: Option<&str>,
    ) {
        if self.bound_generation == generation {
            return;
        }
        let selected = self.selected.clone();
        self.bound_generation = generation;
        self.updated = false;
        self.notice = None;
        let Some(project) = project else {
            self.project = None;
            self.doc = None;
            self.selected = None;
            return;
        };
        let Some(board_id) = board_id else {
            self.project = Some(project);
            self.doc = None;
            self.selected = None;
            return;
        };
        self.doc = BoardDoc::from_project(&project, board_id);
        self.project = Some(project);
        self.selected = selected.filter(|id| self.contains(id));
    }

    pub(super) fn take_update(&mut self) -> Option<Project> {
        if !self.updated {
            return None;
        }
        self.updated = false;
        self.project.clone()
    }

    pub(super) fn status_parts(&self) -> (u32, Option<String>) {
        (self.rung_count(), self.selected.clone())
    }

    pub(super) fn board_id(&self) -> Option<&str> {
        self.doc.as_ref().map(|doc| doc.board.id.as_str())
    }

    /// Visible rows. `outputs` is the focused board's snapshot map, keyed by pin or symbol.
    #[cfg(test)]
    pub(super) fn rows(&self, outputs: &BTreeMap<String, bool>) -> Vec<String> {
        let Some(doc) = self.doc.as_ref() else {
            return vec!["No ladder network".to_owned()];
        };
        let mut rows = Vec::new();
        let mut networks = 0u32;
        for pou in &doc.board.program.pous {
            match &pou.body {
                PouBody::Network(network) => {
                    networks = networks.saturating_add(1);
                    rows.push(format!("Network {}", pou.name));
                    for rung in &network.rungs {
                        rows.push(format!("Rung {} · {}", rung.order, rung.id));
                        push_cells(&rung.cells, &doc.board, outputs, &mut rows);
                    }
                }
                PouBody::Statements(_) => rows.push(format!("Statements POU {}", pou.name)),
                PouBody::Chart(_) => rows.push(format!("Chart POU {}", pou.name)),
            }
        }
        if networks == 0 {
            rows.push("No ladder network".to_owned());
        }
        rows
    }

    pub(super) fn select(&mut self, id: &str) {
        if self.contains(id) {
            self.selected = Some(id.to_owned());
        }
    }

    pub(super) fn add_rung(&mut self) -> Result<(), String> {
        self.edit(None, None)
    }

    pub(super) fn insert_normally_open(&mut self) -> Result<(), String> {
        self.edit(Some(Tool::NormallyOpen), None)
    }

    pub(super) fn insert_normally_closed(&mut self) -> Result<(), String> {
        self.edit(Some(Tool::NormallyClosed), None)
    }

    pub(super) fn insert_coil(&mut self) -> Result<(), String> {
        self.edit(Some(Tool::Coil), None)
    }

    #[cfg(test)]
    fn insert_named(&mut self, tool: Tool, symbol: &str) -> Result<(), String> {
        self.edit(Some(tool), Some(symbol.to_owned()))
    }

    fn edit(&mut self, tool: Option<Tool>, symbol: Option<String>) -> Result<(), String> {
        let symbol = match tool {
            None => None,
            Some(Tool::Coil) => symbol.or_else(|| self.coil_symbol()),
            Some(Tool::NormallyOpen | Tool::NormallyClosed) => {
                symbol.or_else(|| self.contact_symbol())
            }
        };
        if tool.is_some() && symbol.is_none() {
            let message = "no BOOL tag to place".to_owned();
            self.notice = Some(message.clone());
            return Err(message);
        }
        let (pou, placed) = {
            let Some(doc) = self.doc.as_ref() else {
                let message = "No ladder network".to_owned();
                self.notice = Some(message.clone());
                return Err(message);
            };
            let Some(index) = network_index(&doc.board, self.selected.as_deref()) else {
                let message = "No ladder network".to_owned();
                self.notice = Some(message.clone());
                return Err(message);
            };
            let Some(pou) = doc.board.program.pous.get(index).cloned() else {
                let message = "No ladder network".to_owned();
                self.notice = Some(message.clone());
                return Err(message);
            };
            let fresh = fresh_id(&doc.board, &mut self.next_id);
            match edited_pou(pou, tool, symbol, self.selected.as_deref(), fresh) {
                Ok(pou) => {
                    let placed = placed_id(&pou);
                    (pou, placed)
                }
                Err(message) => {
                    self.notice = Some(message.clone());
                    return Err(message);
                }
            }
        };
        let catalog = self.catalog.clone();
        let saved = {
            let Some(doc) = self.doc.as_mut() else {
                return Err("No ladder network".to_owned());
            };
            let ctx = context_for(&doc.board);
            match SyncEngine::new().upsert_pou(doc, pou, &ctx, &catalog) {
                Ok(_) => Ok(doc.board.clone()),
                Err(err) => Err(err.to_string()),
            }
        };
        match saved {
            Ok(board) => {
                if let Some(project) = self.project.as_mut()
                    && let Some(slot) = project.boards.iter_mut().find(|item| item.id == board.id)
                {
                    *slot = board;
                }
                if let Some(id) = placed {
                    self.selected = Some(id);
                }
                self.updated = true;
                self.notice = None;
                Ok(())
            }
            Err(message) => {
                self.notice = Some(message.clone());
                Err(message)
            }
        }
    }

    fn rung_count(&self) -> u32 {
        let Some(doc) = self.doc.as_ref() else {
            return 0;
        };
        let mut count = 0u32;
        for pou in &doc.board.program.pous {
            if let PouBody::Network(network) = &pou.body {
                count =
                    count.saturating_add(u32::try_from(network.rungs.len()).unwrap_or(u32::MAX));
            }
        }
        count
    }

    fn contains(&self, id: &str) -> bool {
        let Some(doc) = self.doc.as_ref() else {
            return false;
        };
        board_contains(&doc.board, id)
    }

    fn contact_symbol(&self) -> Option<String> {
        let doc = self.doc.as_ref()?;
        symbol_in(&doc.board, false).or_else(|| first_data_name(&doc.board))
    }

    fn coil_symbol(&self) -> Option<String> {
        let doc = self.doc.as_ref()?;
        symbol_in(&doc.board, true).or_else(|| output_label(&doc.board))
    }
}

impl DendriEditorApp {
    pub(super) fn sync_ladder(&mut self) {
        let generation = self.session.project_generation();
        let board_gen = self.session.board_generation();
        if self.ladder.bound_generation != generation || self.ladder.bound_board_gen != board_gen {
            let board = self.session.focused_board_id().map(str::to_owned);
            let project = self.session.project().cloned();
            self.ladder
                .attach_with_board_gen(generation, board_gen, project, board.as_deref());
        }
        self.publish_ladder();
    }

    pub(super) fn paint_ladder(&mut self, ui: &mut egui::Ui) {
        let colors = theme::palette_of(ui.ctx());
        let outline = theme::outline_color(&colors);
        let full = ui.max_rect();
        ui.spacing_mut().item_spacing = Vec2::ZERO;

        // 1. Structural instruction toolbar (preserving Tab order: New rung first).
        let bar_inner_w = (full.width() - 20.0).max(80.0);
        let bar_res = theme::toolbar_frame(&colors).show(ui, |ui| {
            ui.set_min_width(bar_inner_w);
            ui.set_max_width(bar_inner_w);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = Vec2::splat(6.0);
                if theme::primary_button(ui, "New rung", &colors).clicked() {
                    let _ = self.ladder.add_rung();
                }
                if theme::toolbar_button(ui, "Insert NO contact", true, &colors).clicked() {
                    let _ = self.ladder.insert_normally_open();
                }
                if theme::toolbar_button(ui, "Insert NC contact", true, &colors).clicked() {
                    let _ = self.ladder.insert_normally_closed();
                }
                if theme::toolbar_button(ui, "Insert coil", true, &colors).clicked() {
                    let _ = self.ladder.insert_coil();
                }
                if let Some(notice) = self.ladder.notice.clone() {
                    theme::badge_chip(
                        ui,
                        &notice,
                        colors.status_paused,
                        colors.status_paused,
                        &colors,
                    );
                }
            });
        });
        ui.painter().hline(
            full.x_range(),
            bar_res.response.rect.bottom() - 0.5,
            Stroke::new(1.0, theme::to_color32(outline)),
        );

        let body_top = bar_res.response.rect.bottom();
        let body_rect = Rect::from_min_max(
            egui::pos2(full.left(), body_top),
            egui::pos2(full.right(), full.bottom().max(body_top + 80.0)),
        );
        let _ = ui.allocate_rect(body_rect, Sense::hover());
        let show_sidebar = body_rect.width() >= 540.0;
        let sidebar_w = if show_sidebar { 236.0 } else { 0.0 };
        let canvas_w = (body_rect.width() - sidebar_w).max(160.0);

        let canvas_rect = Rect::from_min_size(
            body_rect.min,
            Vec2::new(canvas_w, body_rect.height().max(80.0)),
        );
        let sidebar_rect = Rect::from_min_max(
            egui::pos2(canvas_rect.right(), body_rect.top()),
            body_rect.max,
        );

        let board = self.ladder.doc.as_ref().map(|doc| doc.board.clone());
        let board_id = self.ladder.board_id().unwrap_or("").to_owned();
        let outputs = self.simulation.output_levels(&board_id);
        let selected = self.ladder.selected.clone();
        let mut clicked_id: Option<String> = None;

        // 2. Main split: bench-grid visual rung diagram + I/O tag & selection inspector.
        let canvas_palette = theme::canvas_palette_of(ui.ctx(), self.prefs.canvas_follows_theme);
        theme::paint_bench_grid(&ui.painter_at(canvas_rect), canvas_rect, &canvas_palette);
        {
            let inner = canvas_rect - egui::Margin::same(12);
            let mut canvas_ui = ui.new_child(
                egui::UiBuilder::new()
                    .max_rect(inner)
                    .layout(egui::Layout::top_down(egui::Align::Min)),
            );
            canvas_ui.set_clip_rect(canvas_rect.intersect(ui.clip_rect()));
            egui::ScrollArea::vertical()
                .id_salt("ladder_canvas_scroll")
                .max_height(inner.height().max(60.0))
                .show(&mut canvas_ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 10.0;
                    match &board {
                        None => {
                            theme::card_frame(&colors).show(ui, |ui| {
                                ui.label(
                                    egui::RichText::new("No ladder network")
                                        .size(12.0)
                                        .color(theme::to_color32(colors.text_muted)),
                                );
                            });
                        }
                        Some(board) => {
                            let mut networks = 0u32;
                            for pou in &board.program.pous {
                                match &pou.body {
                                    PouBody::Network(network) => {
                                        networks = networks.saturating_add(1);
                                        ui.label(
                                            egui::RichText::new(format!("Network {}", pou.name))
                                                .size(13.0)
                                                .strong()
                                                .color(theme::to_color32(colors.text_heading)),
                                        );
                                        for rung in &network.rungs {
                                            paint_ladder_rung_card(
                                                ui,
                                                rung,
                                                board,
                                                &outputs,
                                                selected.as_deref(),
                                                &colors,
                                                &mut clicked_id,
                                            );
                                        }
                                    }
                                    PouBody::Statements(_) => {
                                        theme::card_frame(&colors).show(ui, |ui| {
                                            ui.label(
                                                egui::RichText::new(format!(
                                                    "Statements POU {}",
                                                    pou.name
                                                ))
                                                .size(12.0)
                                                .family(egui::FontFamily::Monospace)
                                                .color(theme::to_color32(colors.text_muted)),
                                            );
                                        });
                                    }
                                    PouBody::Chart(_) => {
                                        theme::card_frame(&colors).show(ui, |ui| {
                                            ui.label(
                                                egui::RichText::new(format!(
                                                    "Chart POU {}",
                                                    pou.name
                                                ))
                                                .size(12.0)
                                                .family(egui::FontFamily::Monospace)
                                                .color(theme::to_color32(colors.text_muted)),
                                            );
                                        });
                                    }
                                }
                            }
                            if networks == 0 {
                                theme::card_frame(&colors).show(ui, |ui| {
                                    ui.label(
                                        egui::RichText::new("No ladder network")
                                            .size(12.0)
                                            .color(theme::to_color32(colors.text_muted)),
                                    );
                                });
                            }
                        }
                    }
                });
        }

        if show_sidebar {
            paint_ladder_inspector(
                ui,
                sidebar_rect,
                board.as_ref(),
                &outputs,
                selected.as_deref(),
                &colors,
                outline,
            );
        }

        if let Some(id) = clicked_id {
            self.ladder.select(&id);
        }
        if !show_sidebar {
            let selection = self
                .ladder
                .selected
                .clone()
                .unwrap_or_else(|| "none".to_owned());
            ui.label(format!("Selected {selection}"));
        }
        let _ = ui.allocate_rect(body_rect, Sense::hover());
        self.publish_ladder();
    }

    pub(super) fn publish_ladder(&mut self) {
        if let Some(project) = self.ladder.take_update() {
            self.session.install_project(project);
        }
        let (rungs, selection) = self.ladder.status_parts();
        self.session.set_ladder_status(rungs, selection.as_deref());
    }
}

fn paint_ladder_rung_card(
    ui: &mut egui::Ui,
    rung: &LadderRung,
    board: &Board,
    outputs: &BTreeMap<String, bool>,
    selected: Option<&str>,
    colors: &ThemePalette,
    clicked_id: &mut Option<String>,
) {
    let outline = theme::outline_color(colors);
    let rung_selected = selected == Some(rung.id.as_str());
    let rung_energized = rung_has_energized(rung, board, outputs);
    let border = if rung_selected {
        colors.accent_sky
    } else {
        outline
    };
    egui::Frame::NONE
        .fill(theme::to_color32(colors.bg_surface))
        .stroke(Stroke::new(
            if rung_selected { 1.5 } else { 1.0 },
            theme::to_color32(border),
        ))
        .corner_radius(CornerRadius::same(RADIUS_SM))
        .inner_margin(egui::Margin::same(10))
        .show(ui, |ui| {
            let inner_w = ui.available_width().max(200.0);
            ui.set_width(inner_w);
            ui.spacing_mut().item_spacing.y = 6.0;
            let header_label = format!("Rung {} · {}", rung.order, rung.id);
            ui.horizontal(|ui| {
                let hdr = ui
                    .scope(|ui| {
                        let widgets = &mut ui.style_mut().visuals.widgets;
                        widgets.inactive.weak_bg_fill = theme::to_color32(colors.bg_surface);
                        widgets.inactive.bg_fill = theme::to_color32(colors.bg_surface);
                        widgets.inactive.bg_stroke = Stroke::NONE;
                        widgets.hovered.weak_bg_fill = theme::to_color32(colors.bg_hover);
                        widgets.hovered.bg_fill = theme::to_color32(colors.bg_hover);
                        widgets.hovered.bg_stroke = Stroke::NONE;
                        let fg = if rung_selected {
                            colors.accent_sky
                        } else {
                            colors.text_heading
                        };
                        ui.add(
                            egui::Button::new(
                                egui::RichText::new(&header_label)
                                    .size(12.0)
                                    .strong()
                                    .color(theme::to_color32(fg)),
                            )
                            .selected(rung_selected)
                            .min_size(Vec2::new(24.0, 24.0))
                            .corner_radius(CornerRadius::same(RADIUS_SM)),
                        )
                    })
                    .inner;
                if hdr.clicked() {
                    *clicked_id = Some(rung.id.as_str().to_owned());
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let (badge, badge_color) = match rung_energized {
                        Some(true) => ("ENERGIZED · TRUE", colors.status_running),
                        Some(false) => ("DE-ENERGIZED · FALSE", colors.text_muted),
                        None => ("IDLE", colors.text_muted),
                    };
                    ui.label(
                        egui::RichText::new(badge)
                            .size(11.0)
                            .family(egui::FontFamily::Monospace)
                            .color(theme::to_color32(badge_color)),
                    );
                });
            });

            // Visual Ladder diagram area with real IEC 61131-3 power rails, contacts, branches, coils.
            let max_branches = rung
                .cells
                .iter()
                .map(|c| match &c.kind {
                    LadderCellKind::ParallelOr { branches } => branches.len().max(1),
                    LadderCellKind::Empty
                    | LadderCellKind::Wire
                    | LadderCellKind::Contact { .. }
                    | LadderCellKind::Coil { .. }
                    | LadderCellKind::Box(_) => 1,
                })
                .max()
                .unwrap_or(1);
            let lane_h = 64.0;
            let diag_h = (max_branches as f32) * lane_h + 18.0;
            let (rect, _) = ui.allocate_exact_size(Vec2::new(inner_w, diag_h), Sense::hover());
            let painter = ui.painter_at(rect);
            let left_x = rect.left() + 14.0;
            let right_x = rect.right() - 14.0;
            painter.vline(
                left_x,
                (rect.top() + 6.0)..=(rect.bottom() - 6.0),
                Stroke::new(3.0, theme::to_color32(colors.accent_cyan)),
            );
            painter.vline(
                right_x,
                (rect.top() + 6.0)..=(rect.bottom() - 6.0),
                Stroke::new(3.0, theme::to_color32(colors.pin_gnd)),
            );

            let base_y = rect.top() + 36.0;
            if rung.cells.is_empty() {
                theme::dashed_line(
                    &painter,
                    egui::pos2(left_x, base_y),
                    egui::pos2(right_x, base_y),
                    Stroke::new(1.5, theme::to_color32(colors.text_muted)),
                    5.0,
                    4.0,
                );
                painter.text(
                    rect.center(),
                    egui::Align2::CENTER_CENTER,
                    "Empty rung — insert a contact or coil",
                    egui::FontId::new(11.0, egui::FontFamily::Monospace),
                    theme::to_color32(colors.text_muted),
                );
                return;
            }

            paint_cell_sequence(
                ui,
                &painter,
                &rung.cells,
                board,
                outputs,
                selected,
                colors,
                left_x,
                right_x,
                base_y,
                lane_h,
                clicked_id,
            );
        });
}

#[allow(clippy::too_many_arguments)]
fn paint_cell_sequence(
    ui: &mut egui::Ui,
    painter: &egui::Painter,
    cells: &[LadderCell],
    board: &Board,
    outputs: &BTreeMap<String, bool>,
    selected: Option<&str>,
    colors: &ThemePalette,
    x_start: f32,
    x_end: f32,
    y: f32,
    lane_h: f32,
    clicked_id: &mut Option<String>,
) {
    let count = cells.len().max(1) as f32;
    let span = (x_end - x_start).max(40.0);
    let slot_w = span / count;

    for (idx, cell) in cells.iter().enumerate() {
        let cell_l = x_start + (idx as f32) * slot_w;
        let cell_r = cell_l + slot_w;
        let cx = (cell_l + cell_r) * 0.5;
        let is_selected = selected == Some(cell.id.as_str());
        let label = cell_row(cell, board, outputs);

        match &cell.kind {
            LadderCellKind::ParallelOr { branches } => {
                let branch_count = branches.len().max(1);
                let inner_l = cell_l + 14.0;
                let inner_r = cell_r - 14.0;
                let top_y = y;
                let bot_y = y + ((branch_count - 1) as f32) * lane_h;
                let rail_color = theme::to_color32(if is_selected {
                    colors.accent_sky
                } else {
                    colors.accent_cyan
                });
                // Entry & exit stubs
                painter.line_segment(
                    [egui::pos2(cell_l, top_y), egui::pos2(inner_l, top_y)],
                    Stroke::new(2.0, rail_color),
                );
                painter.line_segment(
                    [egui::pos2(inner_r, top_y), egui::pos2(cell_r, top_y)],
                    Stroke::new(2.0, rail_color),
                );
                if branch_count > 1 {
                    painter.vline(inner_l, top_y..=bot_y, Stroke::new(2.0, rail_color));
                    painter.vline(inner_r, top_y..=bot_y, Stroke::new(2.0, rail_color));
                    painter.circle_filled(egui::pos2(inner_l, top_y), 3.0, rail_color);
                    painter.circle_filled(egui::pos2(inner_r, top_y), 3.0, rail_color);
                }
                let branch_hit = Rect::from_min_max(
                    egui::pos2(inner_l - 8.0, top_y - 12.0),
                    egui::pos2(inner_l + 8.0, bot_y + 12.0),
                );
                let resp = ui.interact(
                    branch_hit,
                    ui.make_persistent_id(("lad-cell", cell.id.as_str())),
                    Sense::click(),
                );
                resp.widget_info(|| {
                    egui::WidgetInfo::selected(egui::Role::Button, true, is_selected, label.clone())
                });
                if resp.clicked() {
                    *clicked_id = Some(cell.id.as_str().to_owned());
                }
                if is_selected {
                    painter.rect_stroke(
                        Rect::from_min_max(
                            egui::pos2(inner_l - 4.0, top_y - 26.0),
                            egui::pos2(inner_r + 4.0, bot_y + 26.0),
                        ),
                        CornerRadius::same(RADIUS_SM),
                        Stroke::new(1.5, theme::to_color32(colors.accent_sky)),
                        egui::StrokeKind::Inside,
                    );
                }
                for (b_idx, branch) in branches.iter().enumerate() {
                    let by = y + (b_idx as f32) * lane_h;
                    paint_cell_sequence(
                        ui, painter, branch, board, outputs, selected, colors, inner_l, inner_r,
                        by, lane_h, clicked_id,
                    );
                }
            }
            LadderCellKind::Contact { kind, target } => {
                let state = live_bool(board, outputs, target.root_name());
                let wire_col = live_wire_color(state, colors);
                let sym_half = 16.0_f32.min(slot_w * 0.25);
                draw_wire_seg(
                    painter,
                    egui::pos2(cell_l, y),
                    egui::pos2(cx - sym_half, y),
                    state,
                    wire_col,
                );
                draw_wire_seg(
                    painter,
                    egui::pos2(cx + sym_half, y),
                    egui::pos2(cell_r, y),
                    state,
                    wire_col,
                );
                let stroke = Stroke::new(2.0, wire_col);
                painter.vline(cx - sym_half, (y - 12.0)..=(y + 12.0), stroke);
                painter.vline(cx + sym_half, (y - 12.0)..=(y + 12.0), stroke);
                match kind {
                    LadderContactKind::NormallyOpen => {}
                    LadderContactKind::NormallyClosed => {
                        painter.line_segment(
                            [
                                egui::pos2(cx - sym_half + 4.0, y + 10.0),
                                egui::pos2(cx + sym_half - 4.0, y - 10.0),
                            ],
                            stroke,
                        );
                    }
                    LadderContactKind::PositiveTransition => {
                        painter.text(
                            egui::pos2(cx, y),
                            egui::Align2::CENTER_CENTER,
                            "P",
                            egui::FontId::new(11.0, egui::FontFamily::Monospace),
                            wire_col,
                        );
                    }
                    LadderContactKind::NegativeTransition => {
                        painter.text(
                            egui::pos2(cx, y),
                            egui::Align2::CENTER_CENTER,
                            "N",
                            egui::FontId::new(11.0, egui::FontFamily::Monospace),
                            wire_col,
                        );
                    }
                }
                painter.text(
                    egui::pos2(cx, y - 20.0),
                    egui::Align2::CENTER_CENTER,
                    target.root_name(),
                    egui::FontId::new(11.0, egui::FontFamily::Monospace),
                    theme::to_color32(if state == Some(true) {
                        colors.accent_cyan
                    } else {
                        colors.text_heading
                    }),
                );
                painter.text(
                    egui::pos2(cx, y + 21.0),
                    egui::Align2::CENTER_CENTER,
                    state_badge(state),
                    egui::FontId::new(10.0, egui::FontFamily::Monospace),
                    theme::to_color32(colors.text_muted),
                );
                register_cell_hit(
                    ui,
                    painter,
                    cell,
                    cx,
                    y,
                    slot_w,
                    is_selected,
                    label,
                    colors,
                    clicked_id,
                );
            }
            LadderCellKind::Coil { kind, target } => {
                let state = live_bool(board, outputs, target.root_name());
                let wire_col = live_wire_color(state, colors);
                let sym_half = 18.0_f32.min(slot_w * 0.25);
                draw_wire_seg(
                    painter,
                    egui::pos2(cell_l, y),
                    egui::pos2(cx - sym_half, y),
                    state,
                    wire_col,
                );
                draw_wire_seg(
                    painter,
                    egui::pos2(cx + sym_half, y),
                    egui::pos2(cell_r, y),
                    state,
                    wire_col,
                );
                let glyph = match kind {
                    LadderCoilKind::Normal => {
                        if state == Some(true) {
                            "( 1 )"
                        } else {
                            "(   )"
                        }
                    }
                    LadderCoilKind::Negated => "( / )",
                    LadderCoilKind::Set => "( S )",
                    LadderCoilKind::Reset => "( R )",
                    LadderCoilKind::PositiveTransition => "( P )",
                    LadderCoilKind::NegativeTransition => "( N )",
                };
                painter.text(
                    egui::pos2(cx, y),
                    egui::Align2::CENTER_CENTER,
                    glyph,
                    egui::FontId::new(12.5, egui::FontFamily::Monospace),
                    wire_col,
                );
                painter.text(
                    egui::pos2(cx, y - 20.0),
                    egui::Align2::CENTER_CENTER,
                    target.root_name(),
                    egui::FontId::new(11.0, egui::FontFamily::Monospace),
                    theme::to_color32(if state == Some(true) {
                        colors.status_running
                    } else {
                        colors.text_heading
                    }),
                );
                painter.text(
                    egui::pos2(cx, y + 21.0),
                    egui::Align2::CENTER_CENTER,
                    state_badge(state),
                    egui::FontId::new(10.0, egui::FontFamily::Monospace),
                    theme::to_color32(colors.text_muted),
                );
                register_cell_hit(
                    ui,
                    painter,
                    cell,
                    cx,
                    y,
                    slot_w,
                    is_selected,
                    label,
                    colors,
                    clicked_id,
                );
            }
            LadderCellKind::Box(kind) => {
                let box_w = (slot_w - 20.0).clamp(56.0, 128.0);
                let box_rect = Rect::from_center_size(egui::pos2(cx, y), Vec2::new(box_w, 42.0));
                painter.line_segment(
                    [egui::pos2(cell_l, y), egui::pos2(box_rect.left(), y)],
                    Stroke::new(2.0, theme::to_color32(colors.text_muted)),
                );
                painter.line_segment(
                    [egui::pos2(box_rect.right(), y), egui::pos2(cell_r, y)],
                    Stroke::new(2.0, theme::to_color32(colors.text_muted)),
                );
                painter.rect(
                    box_rect,
                    CornerRadius::same(RADIUS_SM),
                    theme::to_color32(colors.bg_panel),
                    Stroke::new(1.5, theme::to_color32(colors.status_paused)),
                    egui::StrokeKind::Inside,
                );
                let title = match kind {
                    LadderBoxKind::Fb { .. } => "FB",
                    LadderBoxKind::Compare { op, .. } => match op {
                        LadderCompareOp::Eq => "CMP ==",
                        LadderCompareOp::Ne => "CMP !=",
                        LadderCompareOp::Lt => "CMP <",
                        LadderCompareOp::Le => "CMP <=",
                        LadderCompareOp::Gt => "CMP >",
                        LadderCompareOp::Ge => "CMP >=",
                    },
                    LadderBoxKind::Call { .. } => "CALL",
                    LadderBoxKind::Foreign { .. } => "FOREIGN",
                };
                painter.text(
                    egui::pos2(cx, y - 6.0),
                    egui::Align2::CENTER_CENTER,
                    title,
                    egui::FontId::new(11.0, egui::FontFamily::Monospace),
                    theme::to_color32(colors.status_paused),
                );
                painter.text(
                    egui::pos2(cx, y + 9.0),
                    egui::Align2::CENTER_CENTER,
                    cell.id.as_str(),
                    egui::FontId::new(10.0, egui::FontFamily::Monospace),
                    theme::to_color32(colors.text_muted),
                );
                register_cell_hit(
                    ui,
                    painter,
                    cell,
                    cx,
                    y,
                    slot_w,
                    is_selected,
                    label,
                    colors,
                    clicked_id,
                );
            }
            LadderCellKind::Wire | LadderCellKind::Empty => {
                let wire_col = theme::to_color32(colors.text_muted);
                if matches!(cell.kind, LadderCellKind::Wire) {
                    painter.line_segment(
                        [egui::pos2(cell_l, y), egui::pos2(cell_r, y)],
                        Stroke::new(2.0, wire_col),
                    );
                } else {
                    theme::dashed_line(
                        painter,
                        egui::pos2(cell_l, y),
                        egui::pos2(cell_r, y),
                        Stroke::new(1.2, wire_col),
                        4.0,
                        4.0,
                    );
                }
                register_cell_hit(
                    ui,
                    painter,
                    cell,
                    cx,
                    y,
                    slot_w,
                    is_selected,
                    label,
                    colors,
                    clicked_id,
                );
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn register_cell_hit(
    ui: &mut egui::Ui,
    painter: &egui::Painter,
    cell: &LadderCell,
    cx: f32,
    y: f32,
    slot_w: f32,
    is_selected: bool,
    label: String,
    colors: &ThemePalette,
    clicked_id: &mut Option<String>,
) {
    let hit_w = (slot_w - 8.0).clamp(40.0, 128.0);
    let hit_rect = Rect::from_center_size(egui::pos2(cx, y), Vec2::new(hit_w, 56.0));
    let resp = ui
        .interact(
            hit_rect,
            ui.make_persistent_id(("lad-cell", cell.id.as_str())),
            Sense::click(),
        )
        .on_hover_text(&label);
    resp.widget_info(|| {
        egui::WidgetInfo::selected(egui::Role::Button, true, is_selected, label.clone())
    });
    if is_selected {
        painter.rect_stroke(
            hit_rect,
            CornerRadius::same(RADIUS_SM),
            Stroke::new(2.0, theme::to_color32(colors.accent_sky)),
            egui::StrokeKind::Inside,
        );
    } else if resp.hovered() {
        painter.rect_stroke(
            hit_rect,
            CornerRadius::same(RADIUS_SM),
            Stroke::new(1.0, theme::to_color32(theme::outline_color(colors))),
            egui::StrokeKind::Inside,
        );
    }
    if resp.clicked() {
        *clicked_id = Some(cell.id.as_str().to_owned());
    }
}

#[allow(clippy::too_many_arguments)]
fn paint_ladder_inspector(
    ui: &mut egui::Ui,
    rect: Rect,
    board: Option<&Board>,
    outputs: &BTreeMap<String, bool>,
    selected: Option<&str>,
    colors: &ThemePalette,
    outline: Color,
) {
    theme::clipped_pane(ui, rect, colors.bg_main, egui::Margin::same(10), |ui| {
        let inner_w = (rect.width() - 20.0).max(80.0);
        egui::ScrollArea::vertical()
            .id_salt("ladder_inspector_scroll")
            .max_height(ui.available_height().max(40.0))
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 10.0;
                // Selected element card (accent border matching LadderWindow.tsx).
                egui::Frame::NONE
                    .fill(theme::to_color32(colors.bg_surface))
                    .stroke(Stroke::new(1.0, theme::to_color32(colors.accent_sky)))
                    .corner_radius(CornerRadius::same(RADIUS_SM))
                    .inner_margin(egui::Margin::same(10))
                    .show(ui, |ui| {
                        ui.set_width((inner_w - 22.0).max(60.0));
                        theme::section_label(ui, "SELECTED ELEMENT", colors);
                        let selection = selected.unwrap_or("none");
                        ui.label(
                            egui::RichText::new(format!("Selected {selection}"))
                                .size(12.5)
                                .strong()
                                .family(egui::FontFamily::Monospace)
                                .color(theme::to_color32(colors.text_heading)),
                        );
                        if let Some(board) = board {
                            ui.label(
                                egui::RichText::new(format!("{} · {}", board.id, board.profile))
                                    .size(11.0)
                                    .family(egui::FontFamily::Monospace)
                                    .color(theme::to_color32(colors.text_muted)),
                            );
                        }
                    });

                // Live I/O Tag Table card.
                egui::Frame::NONE
                    .fill(theme::to_color32(colors.bg_surface))
                    .stroke(Stroke::new(1.0, theme::to_color32(outline)))
                    .corner_radius(CornerRadius::same(RADIUS_SM))
                    .inner_margin(egui::Margin::same(10))
                    .show(ui, |ui| {
                        ui.set_width((inner_w - 22.0).max(60.0));
                        theme::section_label(ui, "I/O TAG TABLE", colors);
                        ui.add_space(4.0);
                        match board {
                            Some(board) if !board.program.hardware.is_empty() => {
                                for binding in &board.program.hardware {
                                    let state = live_bool(board, outputs, &binding.label);
                                    let state_color = match state {
                                        Some(true) => colors.accent_cyan,
                                        Some(false) | None => colors.text_muted,
                                    };
                                    ui.horizontal(|ui| {
                                        ui.label(
                                            egui::RichText::new(&binding.pin)
                                                .size(11.0)
                                                .family(egui::FontFamily::Monospace)
                                                .color(theme::to_color32(colors.accent_sky)),
                                        );
                                        ui.label(
                                            egui::RichText::new(&binding.label)
                                                .size(11.0)
                                                .family(egui::FontFamily::Monospace)
                                                .color(theme::to_color32(colors.text_main)),
                                        );
                                        ui.with_layout(
                                            egui::Layout::right_to_left(egui::Align::Center),
                                            |ui| {
                                                ui.label(
                                                    egui::RichText::new(state_badge(state))
                                                        .size(11.0)
                                                        .family(egui::FontFamily::Monospace)
                                                        .color(theme::to_color32(state_color)),
                                                );
                                            },
                                        );
                                    });
                                }
                            }
                            _ => {
                                ui.label(
                                    egui::RichText::new("No hardware bindings")
                                        .size(11.5)
                                        .color(theme::to_color32(colors.text_muted)),
                                );
                            }
                        }
                    });
            });
    });
    ui.painter().vline(
        rect.left() + 0.5,
        rect.y_range(),
        Stroke::new(1.0, theme::to_color32(outline)),
    );
}

fn live_bool(board: &Board, outputs: &BTreeMap<String, bool>, symbol: &str) -> Option<bool> {
    let pin = board
        .program
        .hardware
        .iter()
        .find(|binding| binding.label == symbol)
        .map(|binding| binding.pin.as_str());
    pin.and_then(|pin| outputs.get(pin).copied())
        .or_else(|| outputs.get(symbol).copied())
}

fn live_wire_color(state: Option<bool>, colors: &ThemePalette) -> egui::Color32 {
    match state {
        Some(true) => theme::to_color32(colors.accent_cyan),
        Some(false) | None => theme::to_color32(colors.text_muted),
    }
}

fn state_badge(state: Option<bool>) -> &'static str {
    match state {
        Some(true) => "TRUE",
        Some(false) => "FALSE",
        None => "—",
    }
}

fn draw_wire_seg(
    painter: &egui::Painter,
    a: egui::Pos2,
    b: egui::Pos2,
    state: Option<bool>,
    color: egui::Color32,
) {
    let stroke = Stroke::new(2.0, color);
    if state == Some(true) {
        painter.line_segment([a, b], stroke);
    } else {
        theme::dashed_line(painter, a, b, stroke, 5.0, 4.0);
    }
}

fn rung_has_energized(
    rung: &LadderRung,
    board: &Board,
    outputs: &BTreeMap<String, bool>,
) -> Option<bool> {
    let mut saw_any = false;
    for cell in &rung.cells {
        if let LadderCellKind::Coil { target, .. } = &cell.kind
            && let Some(val) = live_bool(board, outputs, target.root_name())
        {
            saw_any = true;
            if val {
                return Some(true);
            }
        }
    }
    if saw_any { Some(false) } else { None }
}

#[cfg(test)]
fn push_cells(
    cells: &[LadderCell],
    board: &Board,
    outputs: &BTreeMap<String, bool>,
    rows: &mut Vec<String>,
) {
    for cell in cells {
        rows.push(cell_row(cell, board, outputs));
        if let LadderCellKind::ParallelOr { branches } = &cell.kind {
            for branch in branches {
                push_cells(branch, board, outputs, rows);
            }
        }
    }
}

fn cell_row(cell: &LadderCell, board: &Board, outputs: &BTreeMap<String, bool>) -> String {
    match &cell.kind {
        LadderCellKind::Empty => format!("Empty {}", cell.id),
        LadderCellKind::Wire => format!("Wire {}", cell.id),
        LadderCellKind::Contact { kind, target } => {
            let name = match kind {
                LadderContactKind::NormallyOpen => "NO contact",
                LadderContactKind::NormallyClosed => "NC contact",
                LadderContactKind::PositiveTransition => "Positive contact",
                LadderContactKind::NegativeTransition => "Negative contact",
            };
            format!(
                "{name} {} · {} · {}",
                target.root_name(),
                live(board, outputs, target.root_name()),
                cell.id
            )
        }
        LadderCellKind::Coil { kind, target } => {
            let name = match kind {
                LadderCoilKind::Normal => "Coil",
                LadderCoilKind::Negated => "Negated coil",
                LadderCoilKind::Set => "Set coil",
                LadderCoilKind::Reset => "Reset coil",
                LadderCoilKind::PositiveTransition => "Positive coil",
                LadderCoilKind::NegativeTransition => "Negative coil",
            };
            format!(
                "{name} {} · {} · {}",
                target.root_name(),
                live(board, outputs, target.root_name()),
                cell.id
            )
        }
        LadderCellKind::ParallelOr { branches } => {
            format!("Branch {} · {}", branches.len(), cell.id)
        }
        LadderCellKind::Box(kind) => {
            let name = match kind {
                LadderBoxKind::Fb { .. } => "Function block",
                LadderBoxKind::Compare { op, .. } => match op {
                    LadderCompareOp::Eq => "Compare EQ",
                    LadderCompareOp::Ne => "Compare NE",
                    LadderCompareOp::Lt => "Compare LT",
                    LadderCompareOp::Le => "Compare LE",
                    LadderCompareOp::Gt => "Compare GT",
                    LadderCompareOp::Ge => "Compare GE",
                },
                LadderBoxKind::Call { .. } => "Call",
                LadderBoxKind::Foreign { .. } => "Foreign",
            };
            format!("{name} {}", cell.id)
        }
    }
}

fn live(board: &Board, outputs: &BTreeMap<String, bool>, symbol: &str) -> &'static str {
    let pin = board
        .program
        .hardware
        .iter()
        .find(|binding| binding.label == symbol)
        .map(|binding| binding.pin.as_str());
    let value = pin
        .and_then(|pin| outputs.get(pin).copied())
        .or_else(|| outputs.get(symbol).copied());
    match value {
        Some(true) => "energized",
        Some(false) => "open",
        None => "no live value",
    }
}

fn edited_pou(
    mut pou: Pou,
    tool: Option<Tool>,
    symbol: Option<String>,
    selected: Option<&str>,
    fresh: NodeId,
) -> Result<Pou, String> {
    let PouBody::Network(network) = &mut pou.body else {
        return Err("No ladder network".to_owned());
    };
    match tool {
        None => {
            let order = network
                .rungs
                .iter()
                .map(|rung| rung.order)
                .max()
                .map(|order| order.saturating_add(1))
                .unwrap_or(0);
            network.rungs.push(LadderRung {
                id: fresh,
                order,
                cells: Vec::new(),
            });
        }
        Some(tool) => {
            let Some(symbol) = symbol else {
                return Err("no BOOL tag to place".to_owned());
            };
            let index =
                rung_index(network, selected).ok_or_else(|| "No ladder network".to_owned())?;
            let Some(rung) = network.rungs.get_mut(index) else {
                return Err("No ladder network".to_owned());
            };
            let col = u32::try_from(rung.cells.len()).unwrap_or(u32::MAX);
            rung.cells.push(LadderCell {
                id: fresh,
                row: 0,
                col,
                kind: cell_kind(tool, symbol),
            });
        }
    }
    Ok(pou)
}

fn cell_kind(tool: Tool, symbol: String) -> LadderCellKind {
    let target = LValue::Var {
        name: symbol,
        span: Span::default(),
    };
    match tool {
        Tool::NormallyOpen => LadderCellKind::Contact {
            kind: LadderContactKind::NormallyOpen,
            target,
        },
        Tool::NormallyClosed => LadderCellKind::Contact {
            kind: LadderContactKind::NormallyClosed,
            target,
        },
        Tool::Coil => LadderCellKind::Coil {
            kind: LadderCoilKind::Normal,
            target,
        },
    }
}

fn rung_index(network: &LadderNetwork, selected: Option<&str>) -> Option<usize> {
    if let Some(selected) = selected
        && let Some(index) = network.rungs.iter().position(|rung| {
            rung.id.as_str() == selected || cell_ids(&rung.cells).iter().any(|id| id == selected)
        })
    {
        return Some(index);
    }
    network.rungs.len().checked_sub(1)
}

fn cell_ids(cells: &[LadderCell]) -> Vec<String> {
    let mut ids = Vec::new();
    for cell in cells {
        ids.push(cell.id.as_str().to_owned());
        if let LadderCellKind::ParallelOr { branches } = &cell.kind {
            for branch in branches {
                ids.extend(cell_ids(branch));
            }
        }
    }
    ids
}

fn placed_id(pou: &Pou) -> Option<String> {
    let PouBody::Network(network) = &pou.body else {
        return None;
    };
    network.rungs.last().and_then(|rung| {
        rung.cells
            .last()
            .map(|cell| cell.id.as_str().to_owned())
            .or_else(|| Some(rung.id.as_str().to_owned()))
    })
}

fn network_index(board: &Board, selected: Option<&str>) -> Option<usize> {
    if let Some(selected) = selected
        && let Some(index) = board
            .program
            .pous
            .iter()
            .position(|pou| network_contains(pou, selected))
    {
        return Some(index);
    }
    board
        .program
        .pous
        .iter()
        .position(|pou| matches!(pou.body, PouBody::Network(_)))
}

fn network_contains(pou: &Pou, id: &str) -> bool {
    let PouBody::Network(network) = &pou.body else {
        return false;
    };
    network
        .rungs
        .iter()
        .any(|rung| rung.id.as_str() == id || cell_ids(&rung.cells).iter().any(|cell| cell == id))
}

fn board_contains(board: &Board, id: &str) -> bool {
    board.program.pous.iter().any(|pou| match &pou.body {
        PouBody::Network(network) => network.rungs.iter().any(|rung| {
            rung.id.as_str() == id || cell_ids(&rung.cells).iter().any(|cell| cell == id)
        }),
        PouBody::Statements(_) | PouBody::Chart(_) => pou.id.as_str() == id,
    })
}

fn fresh_id(board: &Board, next_id: &mut u32) -> NodeId {
    for _ in 0..4096 {
        *next_id = next_id.saturating_add(1);
        let id = format!("n_lad_{next_id}");
        if !board_contains(board, &id) {
            return NodeId::new(id);
        }
    }
    *next_id = next_id.saturating_add(1);
    NodeId::new(format!("n_lad_x_{next_id}"))
}

fn symbol_in(board: &Board, coil: bool) -> Option<String> {
    for pou in &board.program.pous {
        let PouBody::Network(network) = &pou.body else {
            continue;
        };
        for rung in &network.rungs {
            if let Some(name) = symbol_in_cells(&rung.cells, coil) {
                return Some(name);
            }
        }
    }
    None
}

fn symbol_in_cells(cells: &[LadderCell], coil: bool) -> Option<String> {
    for cell in cells {
        match &cell.kind {
            LadderCellKind::Coil { target, .. } if coil => {
                return Some(target.root_name().to_owned());
            }
            LadderCellKind::Contact { target, .. } if !coil => {
                return Some(target.root_name().to_owned());
            }
            LadderCellKind::ParallelOr { branches } => {
                for branch in branches {
                    if let Some(name) = symbol_in_cells(branch, coil) {
                        return Some(name);
                    }
                }
            }
            LadderCellKind::Empty
            | LadderCellKind::Wire
            | LadderCellKind::Contact { .. }
            | LadderCellKind::Coil { .. }
            | LadderCellKind::Box(_) => {}
        }
    }
    None
}

fn output_label(board: &Board) -> Option<String> {
    board
        .program
        .hardware
        .iter()
        .find(|binding| binding.kind == HardwareKind::DigitalOut)
        .map(|binding| binding.label.clone())
}

fn first_data_name(board: &Board) -> Option<String> {
    board.program.data.first().map(|decl| decl.name.clone())
}

fn context_for(board: &Board) -> BoardContext {
    if board.profile == "arduino-uno-r3" {
        BoardContext::arduino_uno_r3(&board.id)
    } else if board.profile == "plc-1200-open-1214" {
        BoardContext::plc_1200_open_1214(&board.id)
    } else {
        BoardContext::new(&board.id, board.profile.as_str(), 32)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::DendriEditorApp;
    use crate::keymap::Action;
    use crate::prefs::Preferences;
    use crate::session::{AppKind, format_virtual_time};
    use dendri_ast::{
        Assumption, AssumptionPolicy, AuthoringLanguage, Board, BoardLayout, BoardProgram, Comment,
        CommentAnchor, CommentOrigin, CommentPlacement, CommentStyle, ExecutionKind, ObKind,
        PouKind, Project, ProjectMeta,
    };
    use dendri_frontend_core::{BoardProgramBundle, LanguageFrontend, verify_frontend_roundtrip};
    use dendri_lang_ladder::LadderFrontend;
    use dendri_sim_kernel::{BoardSnapshot, SimSnapshot};
    use dendri_span::Severity;
    use dendri_sync::ExportScope;
    use std::sync::Arc;

    const LATCH: &str = r#"VAR_GLOBAL
    StartBtn AT %IX0.0 : BOOL;
    StopBtn AT %IX0.1 : BOOL;
    MotorOut AT %QX0.0 : BOOL;
END_VAR

NETWORK OB_MAIN
    RUNG 0 (n_r0): BRANCH @(0, 0, n_br) { | | StartBtn @(0, 0, n_c_start) || | | MotorOut @(1, 0, n_c_seal) } -- |/| StopBtn @(0, 1, n_c_stop) -- ( ) MotorOut @(0, 2, n_coil_motor);
END_NETWORK
"#;

    fn latch_project() -> Project {
        let ctx = BoardContext::plc_1200_open_1214("plc");
        let frontend = LadderFrontend::new();
        let output = frontend.parse(LATCH, &ctx).expect("parse");
        let errors: Vec<_> = output
            .diagnostics
            .iter()
            .filter(|diag| diag.severity == Severity::Error)
            .map(|diag| diag.message.clone())
            .collect();
        assert!(errors.is_empty(), "{errors:?}");
        let mut bundle = output.value;
        bundle.program.pous.push(Pou {
            id: NodeId::new("n_startup"),
            name: "OB_STARTUP".to_owned(),
            kind: PouKind::Ob {
                ob: ObKind::Startup,
            },
            preferred_view: None,
            params: Vec::new(),
            locals: Vec::new(),
            body: PouBody::Statements(Vec::new()),
            span: Span::default(),
        });
        let board = Board {
            id: "plc".to_owned(),
            profile: "plc-1200-open-1214".to_owned(),
            authoring_language: AuthoringLanguage::Ladder,
            execution: ExecutionKind::PlcScan,
            scan_period_us: Some(10_000),
            layout: BoardLayout::default(),
            program: bundle.program,
            comments: vec![Comment {
                id: "c_keep".to_owned(),
                anchor: CommentAnchor::Node {
                    id: NodeId::new("n_r0"),
                },
                placement: CommentPlacement::Leading,
                token_ordinal: None,
                text: "seal in".to_owned(),
                origin: CommentOrigin {
                    language: "ladder".to_owned(),
                    style: CommentStyle::Line,
                },
                span: Span::default(),
            }],
            assumptions: vec![Assumption {
                node: NodeId::new("n_r0"),
                expr_ordinal: None,
                policy: AssumptionPolicy::NoEffect,
                value: None,
                note: "stop wins".to_owned(),
                span: Span::default(),
            }],
            presentation: Default::default(),
            span: Span::default(),
        };
        let uno = Board {
            id: "uno".to_owned(),
            profile: "arduino-uno-r3".to_owned(),
            authoring_language: AuthoringLanguage::Cpp,
            execution: ExecutionKind::Cooperative,
            scan_period_us: None,
            layout: BoardLayout::default(),
            program: BoardProgram::default(),
            comments: Vec::new(),
            assumptions: Vec::new(),
            presentation: Default::default(),
            span: Span::default(),
        };
        Project {
            meta: ProjectMeta {
                schema_version: "2.0".to_owned(),
                asl_version: "0.1.0".to_owned(),
                requires: vec!["asl-core@1".to_owned()],
                name: "latch".to_owned(),
                author: String::new(),
                description: String::new(),
            },
            libraries: Vec::new(),
            packs: Vec::new(),
            comments: Vec::new(),
            boards: vec![board, uno],
            components: Vec::new(),
            wires: Vec::new(),
        }
    }

    fn attached() -> LadderPlc {
        let mut ladder = LadderPlc::new();
        ladder.attach(1, Some(latch_project()), Some("plc"));
        ladder
    }

    #[test]
    fn edit_round_trips_and_keeps_comments_assumptions_and_other_pous() {
        let mut ladder = attached();
        let before = ladder.doc.as_ref().expect("doc");
        let revision = before.revision;
        let comments = before.board.comments.clone();
        let assumptions = before.board.assumptions.clone();
        let pou_names: Vec<_> = before
            .board
            .program
            .pous
            .iter()
            .map(|pou| pou.name.clone())
            .collect();
        assert!(pou_names.iter().any(|name| name == "OB_STARTUP"));
        assert!(pou_names.iter().any(|name| name == "OB_MAIN"));
        ladder.insert_normally_open().expect("contact");
        ladder.add_rung().expect("rung");
        let doc = ladder.doc.as_ref().expect("doc");
        assert!(doc.revision > revision);
        assert_eq!(doc.board.comments, comments);
        assert_eq!(doc.board.assumptions, assumptions);
        let after: Vec<_> = doc
            .board
            .program
            .pous
            .iter()
            .map(|pou| pou.name.clone())
            .collect();
        assert_eq!(after, pou_names);
        let project = ladder.project.as_ref().expect("project");
        assert!(project.boards.iter().any(|board| board.id == "uno"));
        assert!(!format!("{:#?}", doc.board.program).contains("__rail_"));
        let frontend = LadderFrontend::new();
        let ctx = context_for(&doc.board);
        let bundle = BoardProgramBundle::from_board(&doc.board);
        verify_frontend_roundtrip(&frontend, &bundle, &ctx).expect("round trip");
        let emitted = SyncEngine::new()
            .export_view(&doc.clone(), ExportScope::Board, &frontend, &ctx, false)
            .expect("emit");
        assert!(!emitted.value.contains("__rail_"));
    }

    #[test]
    fn rejected_edit_does_not_replace_the_network() {
        let mut ladder = attached();
        let revision = ladder.doc.as_ref().expect("doc").revision;
        let comments = ladder.doc.as_ref().expect("doc").board.comments.clone();
        let err = ladder
            .insert_named(Tool::Coil, "MissingTag")
            .expect_err("missing tag");
        assert!(!err.is_empty());
        assert_eq!(ladder.doc.as_ref().expect("doc").revision, revision);
        assert_eq!(ladder.doc.as_ref().expect("doc").board.comments, comments);
        assert!(ladder.notice.is_some());
    }

    #[test]
    fn live_power_comes_from_the_snapshot() {
        let ladder = attached();
        let cold = ladder.rows(&BTreeMap::new());
        assert!(
            cold.iter()
                .any(|row| row.contains("MotorOut") && row.contains("no live value"))
        );
        let mut high = BTreeMap::new();
        high.insert("MotorOut".to_owned(), true);
        let energized = ladder.rows(&high);
        assert!(
            energized
                .iter()
                .any(|row| row.contains("Coil MotorOut") && row.contains("energized"))
        );
        high.insert("MotorOut".to_owned(), false);
        let open = ladder.rows(&high);
        assert!(
            open.iter()
                .any(|row| row.contains("Coil MotorOut") && row.contains("open"))
        );
        let mut app = DendriEditorApp::with_preferences(Preferences::default(), None, false);
        let clock = app.session.status_text(Some(AppKind::LadderPlc)).clock;
        app.session.install_project(latch_project());
        app.perform(Action::OpenLadderPlc);
        app.sync_ladder();
        let mut boards = BTreeMap::new();
        let mut digital = BTreeMap::new();
        digital.insert("MotorOut".to_owned(), true);
        boards.insert(
            "plc".to_owned(),
            BoardSnapshot {
                board_id: "plc".to_owned(),
                time_us: 0,
                fiber_cycles: 0,
                digital_outputs: digital,
                analog_outputs: BTreeMap::new(),
                pwm_outputs: BTreeMap::new(),
                active_sfc_steps: BTreeMap::new(),
                trace_len: 0,
            },
        );
        app.publish_snapshot(Arc::new(SimSnapshot {
            time_us: 0,
            seed: 0,
            boards,
            global_trace_len: 0,
            last_error: None,
        }));
        let levels = app.simulation.output_levels("plc");
        assert_eq!(levels.get("MotorOut"), Some(&true));
        let status = app.session.status_text(Some(AppKind::LadderPlc));
        assert!(status.summary.contains("rungs "));
        assert!(!status.summary.contains("00:00:"));
        assert_eq!(status.clock, clock);
        assert_eq!(status.clock, format_virtual_time(0));
    }

    #[test]
    fn ladder_window_lists_the_network_and_not_grafcet_or_files() {
        use egui_kittest::kittest::Queryable;
        let mut harness = egui_kittest::Harness::builder()
            .with_size(egui::vec2(1280.0, 800.0))
            .build_eframe(|_cc| {
                let mut app =
                    DendriEditorApp::with_preferences(Preferences::default(), None, false);
                app.session.install_project(latch_project());
                app.perform(Action::OpenLadderPlc);
                app
            });
        let _ = harness.run_ok();
        for label in [
            "Open LadderPLC",
            "New rung",
            "Insert NO contact",
            "Insert NC contact",
            "Insert coil",
            "Network OB_MAIN",
            "Rung 0 · n_r0",
            "Statements POU OB_STARTUP",
        ] {
            assert!(harness.query_by_label(label).is_some(), "{label}");
        }
        assert!(
            harness
                .query_by_label("NO contact StartBtn · no live value · n_c_start")
                .is_some()
        );
        for label in ["Files", "GRAFCET", "Oscilloscope", "IEC ST"] {
            assert!(harness.query_by_label(label).is_none(), "{label}");
        }
    }
}
