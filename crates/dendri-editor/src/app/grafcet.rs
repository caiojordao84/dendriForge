//! GRAFCET over `PouBody::Chart`.
//!
//! Edits go through `SyncEngine::upsert_pou`. Active steps and `<Step>.T` dwell
//! timers are read from the published `SimSnapshot`. Step names stay the names
//! on the chart. The document never stores a `__sfc_` temporary.

use super::DendriEditorApp;
use crate::theme::{self, RADIUS_SM};
use dendri_ast::{
    ActionQualifier, Board, CommentAnchor, Expr, ExprKind, HardwareKind, LValue, Literal, NodeId,
    Pou, PouBody, Project, ScalarType, SfcAction, SfcChart, SfcStep, SfcTransition, TypeRef,
};
use dendri_frontend_core::BoardContext;
use dendri_span::Span;
use dendri_sync::{BoardDoc, SyncEngine};
use dendri_theme::{Color, ThemePalette};
use dendri_validate::MemoryProfileCatalog;
use egui::{CornerRadius, Rect, Sense, Stroke, Vec2};
use std::collections::{BTreeMap, BTreeSet};

enum Change {
    Initial,
    Step,
    Transition {
        symbol: String,
    },
    Action {
        symbol: String,
    },
    Delete {
        target_id: String,
    },
    SetActionQualifier {
        id: String,
        qualifier: ActionQualifier,
    },
    SetActionTarget {
        id: String,
        symbol: String,
    },
    SetTransitionReceptivity {
        id: String,
        expr: Expr,
    },
    SetTransitionPriority {
        id: String,
        delta: i32,
    },
}

pub(super) struct Grafcet {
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

impl Grafcet {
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
        self.doc = BoardDoc::from_project_target(&project, board_id);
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
        (self.step_count(), self.selected.clone())
    }

    pub(super) fn board_id(&self) -> Option<&str> {
        self.doc
            .as_ref()
            .filter(|doc| !doc.is_source())
            .map(|doc| doc.board.id.as_str())
    }

    /// Visible rows. `active` maps a chart name to the step names the snapshot marks active.
    #[cfg(test)]
    pub(super) fn rows(&self, active: &BTreeMap<String, BTreeSet<String>>) -> Vec<String> {
        let Some(doc) = self.doc.as_ref() else {
            return vec!["No grafcet chart".to_owned()];
        };
        let mut rows = Vec::new();
        let mut charts = 0u32;
        for pou in &doc.board.program.pous {
            match &pou.body {
                PouBody::Chart(chart) => {
                    charts = charts.saturating_add(1);
                    rows.push(format!("Chart {}", pou.name));
                    for step in &chart.steps {
                        let live = step_live(active, &pou.name, &step.name);
                        rows.push(step_row(step, live));
                        for action in &step.actions {
                            rows.push(action_row(action));
                        }
                    }
                    for transition in &chart.transitions {
                        rows.push(transition_row(transition));
                    }
                }
                PouBody::Statements(_) => rows.push(format!("Statements POU {}", pou.name)),
                PouBody::Network(_) => rows.push(format!("Network POU {}", pou.name)),
            }
        }
        if charts == 0 {
            rows.push("No grafcet chart".to_owned());
        }
        rows
    }

    pub(super) fn select(&mut self, id: &str) {
        if self.contains(id) {
            self.selected = Some(id.to_owned());
        }
    }

    pub(super) fn add_initial_step(&mut self) -> Result<(), String> {
        self.commit(Change::Initial)
    }

    pub(super) fn add_step(&mut self) -> Result<(), String> {
        self.commit(Change::Step)
    }

    pub(super) fn add_transition(&mut self) -> Result<(), String> {
        let Some(symbol) = self.receptivity_symbol() else {
            let message = "no BOOL tag to place".to_owned();
            self.notice = Some(message.clone());
            return Err(message);
        };
        self.commit(Change::Transition { symbol })
    }

    pub(super) fn add_action(&mut self) -> Result<(), String> {
        self.add_action_on(None)
    }

    pub(super) fn delete_selected(&mut self) -> Result<(), String> {
        let Some(target_id) = self.selected.clone() else {
            let message = "select a step, transition, or action to delete".to_owned();
            self.notice = Some(message.clone());
            return Err(message);
        };
        self.commit(Change::Delete { target_id })
    }

    pub(super) fn set_action_qualifier(
        &mut self,
        id: &str,
        qualifier: ActionQualifier,
    ) -> Result<(), String> {
        self.commit(Change::SetActionQualifier {
            id: id.to_owned(),
            qualifier,
        })
    }

    pub(super) fn set_action_target(&mut self, id: &str, symbol: &str) -> Result<(), String> {
        self.commit(Change::SetActionTarget {
            id: id.to_owned(),
            symbol: symbol.to_owned(),
        })
    }

    pub(super) fn set_transition_receptivity(
        &mut self,
        id: &str,
        expr: Expr,
    ) -> Result<(), String> {
        self.commit(Change::SetTransitionReceptivity {
            id: id.to_owned(),
            expr,
        })
    }

    pub(super) fn shift_transition_priority(&mut self, id: &str, delta: i32) -> Result<(), String> {
        self.commit(Change::SetTransitionPriority {
            id: id.to_owned(),
            delta,
        })
    }

    fn add_action_on(&mut self, symbol: Option<String>) -> Result<(), String> {
        let symbol = match symbol {
            Some(symbol) => symbol,
            None => {
                let Some(symbol) = self.action_symbol() else {
                    let message = "no BOOL tag to place".to_owned();
                    self.notice = Some(message.clone());
                    return Err(message);
                };
                symbol
            }
        };
        self.commit(Change::Action { symbol })
    }

    #[cfg(test)]
    fn insert_named(&mut self, symbol: &str) -> Result<(), String> {
        self.add_action_on(Some(symbol.to_owned()))
    }

    fn commit(&mut self, change: Change) -> Result<(), String> {
        let (pou, next_selection) = {
            let Some(doc) = self.doc.as_ref() else {
                let message = "No grafcet chart".to_owned();
                self.notice = Some(message.clone());
                return Err(message);
            };
            let existing = chart_index(&doc.board, self.selected.as_deref())
                .and_then(|index| doc.board.program.pous.get(index))
                .cloned();
            let pou = match existing {
                Some(pou) => pou,
                None if doc.is_source() && matches!(change, Change::Initial) => {
                    super::first_visual_pou(
                        &doc.board,
                        fresh_id(&doc.board, &mut self.next_id),
                        dendri_ast::AuthoringLanguage::Sfc,
                        "Sequence",
                        PouBody::Chart(SfcChart {
                            steps: Vec::new(),
                            transitions: Vec::new(),
                            evolve_to_stability: false,
                        }),
                    )
                }
                None => {
                    let message = "No grafcet chart".to_owned();
                    self.notice = Some(message.clone());
                    return Err(message);
                }
            };
            let fresh = fresh_id(&doc.board, &mut self.next_id);
            match edited_pou(pou, change, fresh, self.selected.as_deref()) {
                Ok((pou, next_sel)) => (pou, next_sel),
                Err(message) => {
                    self.notice = Some(message.clone());
                    return Err(message);
                }
            }
        };
        let catalog = self.catalog.clone();
        let saved = {
            let Some(doc) = self.doc.as_mut() else {
                return Err("No grafcet chart".to_owned());
            };
            let ctx = context_for(&doc.board);
            match SyncEngine::new().upsert_pou(doc, pou, &ctx, &catalog) {
                Ok(_) => Ok(()),
                Err(err) => Err(err.to_string()),
            }
        };
        match saved {
            Ok(()) => {
                if let Some(project) = self.project.as_mut()
                    && let Some(doc) = self.doc.as_ref()
                {
                    doc.write_back_to_project(project);
                }
                self.selected = next_selection.filter(|id| self.contains(id));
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

    fn step_count(&self) -> u32 {
        let Some(doc) = self.doc.as_ref() else {
            return 0;
        };
        let mut count = 0u32;
        for pou in &doc.board.program.pous {
            if let PouBody::Chart(chart) = &pou.body {
                count = count.saturating_add(u32::try_from(chart.steps.len()).unwrap_or(u32::MAX));
            }
        }
        count
    }

    fn contains(&self, id: &str) -> bool {
        let Some(doc) = self.doc.as_ref() else {
            return false;
        };
        doc.board
            .program
            .pous
            .iter()
            .any(|pou| chart_contains(pou, id))
    }

    fn receptivity_symbol(&self) -> Option<String> {
        let doc = self.doc.as_ref()?;
        doc.board
            .program
            .data
            .first()
            .map(|decl| decl.name.clone())
            .or_else(|| {
                doc.board
                    .program
                    .hardware
                    .iter()
                    .find(|binding| binding.kind == HardwareKind::DigitalIn)
                    .map(|binding| binding.label.clone())
            })
    }

    fn action_symbol(&self) -> Option<String> {
        let doc = self.doc.as_ref()?;
        for pou in &doc.board.program.pous {
            let PouBody::Chart(chart) = &pou.body else {
                continue;
            };
            for step in &chart.steps {
                for action in &step.actions {
                    if let Some(target) = &action.target {
                        return Some(target.root_name().to_owned());
                    }
                }
            }
        }
        doc.board
            .program
            .hardware
            .iter()
            .find(|binding| binding.kind == HardwareKind::DigitalOut)
            .map(|binding| binding.label.clone())
    }
}

enum GrafcetInspectorEdit {
    ActionQualifier(String, ActionQualifier),
    ActionTarget(String, String),
    TransitionReceptivity(String, Expr),
    TransitionPriority(String, i32),
    JumpToMacroChart(String),
}

impl DendriEditorApp {
    pub(super) fn sync_grafcet(&mut self) {
        let generation = self.session.project_generation();
        let board_gen = self.session.board_generation();
        if self.grafcet.bound_generation != generation || self.grafcet.bound_board_gen != board_gen
        {
            let board = self.session.authoring_board_id().map(str::to_owned);
            let project = self.session.project().cloned();
            self.grafcet
                .attach_with_board_gen(generation, board_gen, project, board.as_deref());
        }
        self.publish_grafcet();
    }

    pub(super) fn paint_grafcet(&mut self, ui: &mut egui::Ui) {
        let colors = theme::palette_of(ui.ctx());
        let outline = theme::outline_color(&colors);
        let full = ui.max_rect();
        ui.spacing_mut().item_spacing = Vec2::ZERO;

        // 1. Structural SFC toolbar (preserving exact Tab order of first 4 buttons).
        let bar_inner_w = (full.width() - 20.0).max(80.0);
        let bar_res = theme::toolbar_frame(&colors).show(ui, |ui| {
            ui.set_min_width(bar_inner_w);
            ui.set_max_width(bar_inner_w);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = Vec2::splat(6.0);
                if theme::toolbar_button(ui, "Initial step", false, &colors).clicked() {
                    let _ = self.grafcet.add_initial_step();
                }
                if theme::toolbar_button(ui, "New step", false, &colors).clicked() {
                    let _ = self.grafcet.add_step();
                }
                if theme::toolbar_button(ui, "Transition", false, &colors).clicked() {
                    let _ = self.grafcet.add_transition();
                }
                if theme::toolbar_button(ui, "Action N", false, &colors).clicked() {
                    let _ = self.grafcet.add_action();
                }
                if theme::toolbar_button(ui, "Delete", false, &colors).clicked() {
                    let _ = self.grafcet.delete_selected();
                }
                if let Some(notice) = self.grafcet.notice.clone() {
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
        let sidebar_w = if show_sidebar { 252.0 } else { 0.0 };
        let canvas_w = (body_rect.width() - sidebar_w).max(160.0);

        let canvas_rect = Rect::from_min_size(
            body_rect.min,
            Vec2::new(canvas_w, body_rect.height().max(80.0)),
        );
        let sidebar_rect = Rect::from_min_max(
            egui::pos2(canvas_rect.right(), body_rect.top()),
            body_rect.max,
        );

        let board = self.grafcet.doc.as_ref().map(|doc| doc.board.clone());
        let board_id = self.grafcet.board_id().unwrap_or("").to_owned();
        let active = self.simulation.active_steps(&board_id);
        let elapsed_map = self.simulation.step_elapsed_us(&board_id);
        let selected = self.grafcet.selected.clone();
        let mut clicked_id: Option<String> = None;
        let mut inspector_edit: Option<GrafcetInspectorEdit> = None;

        // 2. Main split: bench-grid visual GRAFCET chart + step/token inspector.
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
                .id_salt("grafcet_canvas_scroll")
                .max_height(inner.height().max(60.0))
                .show(&mut canvas_ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 10.0;
                    match &board {
                        None => {
                            theme::card_frame(&colors).show(ui, |ui| {
                                ui.label(
                                    egui::RichText::new("No grafcet chart")
                                        .size(12.0)
                                        .color(theme::to_color32(colors.text_muted)),
                                );
                            });
                        }
                        Some(board) => {
                            let mut charts = 0u32;
                            for pou in &board.program.pous {
                                match &pou.body {
                                    PouBody::Chart(chart) => {
                                        charts = charts.saturating_add(1);
                                        paint_sfc_chart_card(
                                            ui,
                                            board,
                                            &pou.name,
                                            chart,
                                            &active,
                                            &elapsed_map,
                                            selected.as_deref(),
                                            &colors,
                                            &mut clicked_id,
                                        );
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
                                    PouBody::Network(_) => {
                                        theme::card_frame(&colors).show(ui, |ui| {
                                            ui.label(
                                                egui::RichText::new(format!(
                                                    "Network POU {}",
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
                            if charts == 0 {
                                theme::card_frame(&colors).show(ui, |ui| {
                                    ui.label(
                                        egui::RichText::new("No grafcet chart")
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
            paint_grafcet_inspector(
                ui,
                sidebar_rect,
                board.as_ref(),
                &active,
                &elapsed_map,
                selected.as_deref(),
                &colors,
                outline,
                &mut inspector_edit,
            );
        }

        if let Some(id) = clicked_id {
            self.grafcet.select(&id);
        }
        if let Some(edit) = inspector_edit {
            match edit {
                GrafcetInspectorEdit::ActionQualifier(id, qualifier) => {
                    let _ = self.grafcet.set_action_qualifier(&id, qualifier);
                }
                GrafcetInspectorEdit::ActionTarget(id, symbol) => {
                    let _ = self.grafcet.set_action_target(&id, &symbol);
                }
                GrafcetInspectorEdit::TransitionReceptivity(id, expr) => {
                    let _ = self.grafcet.set_transition_receptivity(&id, expr);
                }
                GrafcetInspectorEdit::TransitionPriority(id, delta) => {
                    let _ = self.grafcet.shift_transition_priority(&id, delta);
                }
                GrafcetInspectorEdit::JumpToMacroChart(chart_name) => {
                    if let Some(target_id) = board.as_ref().and_then(|b| {
                        b.program.pous.iter().find_map(|p| {
                            if p.name == chart_name
                                && let PouBody::Chart(c) = &p.body
                            {
                                c.steps.first().map(|s| s.id.as_str().to_owned())
                            } else {
                                None
                            }
                        })
                    }) {
                        self.grafcet.select(&target_id);
                    }
                }
            }
        }
        if !show_sidebar {
            let selection = self
                .grafcet
                .selected
                .clone()
                .unwrap_or_else(|| "none".to_owned());
            ui.label(format!("Selected {selection}"));
        }
        let _ = ui.allocate_rect(body_rect, Sense::hover());
        self.publish_grafcet();
    }

    pub(super) fn publish_grafcet(&mut self) {
        if let Some(project) = self.grafcet.take_update() {
            self.session.install_project(project);
        }
        let (steps, selection) = self.grafcet.status_parts();
        self.session.set_grafcet_status(steps, selection.as_deref());
    }
}

#[allow(clippy::too_many_arguments)]
fn paint_sfc_chart_card(
    ui: &mut egui::Ui,
    board: &Board,
    pou_name: &str,
    chart: &SfcChart,
    active: &BTreeMap<String, BTreeSet<String>>,
    elapsed_map: &BTreeMap<String, BTreeMap<String, u64>>,
    selected: Option<&str>,
    colors: &ThemePalette,
    clicked_id: &mut Option<String>,
) {
    let outline = theme::outline_color(colors);
    egui::Frame::NONE
        .fill(theme::to_color32(colors.bg_surface))
        .stroke(Stroke::new(1.0, theme::to_color32(outline)))
        .corner_radius(CornerRadius::same(RADIUS_SM))
        .inner_margin(egui::Margin::same(12))
        .show(ui, |ui| {
            let inner_w = ui.available_width().max(220.0);
            ui.set_width(inner_w);
            ui.spacing_mut().item_spacing.y = 8.0;

            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new(format!("Chart {pou_name}"))
                        .size(13.0)
                        .strong()
                        .color(theme::to_color32(colors.text_heading)),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    theme::badge_chip(
                        ui,
                        &format!(
                            "{} steps · {} transitions",
                            chart.steps.len(),
                            chart.transitions.len()
                        ),
                        colors.text_muted,
                        outline,
                        colors,
                    );
                });
            });

            // Visual SFC steps with attached right-hand qualifier/action boxes & live `<Step>.T` overlay.
            for (idx, step) in chart.steps.iter().enumerate() {
                for comment in &board.comments {
                    if matches!(&comment.anchor, CommentAnchor::Node { id } if id == &step.id) {
                        ui.label(
                            egui::RichText::new(format!("// {}", comment.text))
                                .size(11.0)
                                .family(egui::FontFamily::Monospace)
                                .color(theme::to_color32(colors.text_muted)),
                        );
                    }
                }
                let live = step_live(active, pou_name, &step.name);
                let is_active = live == "active";
                let elapsed_us = elapsed_map
                    .get(pou_name)
                    .and_then(|m| m.get(&step.name))
                    .copied();
                let is_selected = selected == Some(step.id.as_str());
                let action_rows = step.actions.len().max(1);
                let row_h = ((action_rows as f32) * 28.0 + 12.0).max(56.0);
                let (row_rect, _) =
                    ui.allocate_exact_size(Vec2::new(inner_w, row_h), Sense::hover());
                let painter = ui.painter_at(row_rect);

                // Vertical spine connecting consecutive steps.
                let spine_x = row_rect.left() + 86.0;
                if idx > 0 {
                    painter.vline(
                        spine_x,
                        row_rect.top()..=(row_rect.center().y - 23.0),
                        Stroke::new(2.0, theme::to_color32(outline)),
                    );
                }
                if idx + 1 < chart.steps.len() {
                    painter.vline(
                        spine_x,
                        (row_rect.center().y + 23.0)..=row_rect.bottom(),
                        Stroke::new(
                            2.0,
                            theme::to_color32(if is_active {
                                colors.accent_cyan
                            } else {
                                outline
                            }),
                        ),
                    );
                }

                // Authentic IEC 60848 Step box (double border for initial step, bars for macro step).
                let step_rect = Rect::from_center_size(
                    egui::pos2(spine_x, row_rect.center().y),
                    Vec2::new(156.0, 46.0),
                );
                let step_fill = if is_active {
                    colors.bg_low
                } else {
                    colors.bg_panel
                };
                let step_border = if is_selected {
                    colors.accent_sky
                } else if is_active {
                    colors.accent_cyan
                } else {
                    outline
                };
                painter.rect(
                    step_rect,
                    CornerRadius::ZERO,
                    theme::to_color32(step_fill),
                    Stroke::new(
                        if is_selected || is_active { 2.0 } else { 1.5 },
                        theme::to_color32(step_border),
                    ),
                    egui::StrokeKind::Inside,
                );
                if step.initial {
                    painter.rect_stroke(
                        step_rect.shrink(4.0),
                        CornerRadius::ZERO,
                        Stroke::new(1.0, theme::to_color32(step_border)),
                        egui::StrokeKind::Inside,
                    );
                }
                if step.macro_chart.is_some() {
                    painter.hline(
                        step_rect.x_range(),
                        step_rect.top() + 5.0,
                        Stroke::new(1.0, theme::to_color32(step_border)),
                    );
                    painter.hline(
                        step_rect.x_range(),
                        step_rect.bottom() - 5.0,
                        Stroke::new(1.0, theme::to_color32(step_border)),
                    );
                }
                if is_active {
                    painter.circle_filled(
                        egui::pos2(step_rect.left() + 14.0, step_rect.center().y),
                        4.5,
                        theme::to_color32(colors.accent_cyan),
                    );
                }
                painter.text(
                    egui::pos2(step_rect.center().x, step_rect.center().y - 7.0),
                    egui::Align2::CENTER_CENTER,
                    &step.name,
                    egui::FontId::new(12.0, egui::FontFamily::Monospace),
                    theme::to_color32(colors.text_heading),
                );
                let live_badge = if is_active {
                    match elapsed_us {
                        Some(us) => format!(
                            "ACTIVE · T={}",
                            time_text(i64::try_from(us).unwrap_or(i64::MAX))
                        ),
                        None => "ACTIVE".to_owned(),
                    }
                } else {
                    live.to_ascii_uppercase()
                };
                painter.text(
                    egui::pos2(step_rect.center().x, step_rect.center().y + 9.0),
                    egui::Align2::CENTER_CENTER,
                    live_badge,
                    egui::FontId::new(9.5, egui::FontFamily::Monospace),
                    theme::to_color32(if is_active {
                        colors.accent_cyan
                    } else {
                        colors.text_muted
                    }),
                );

                let s_label = step_row(step, live);
                let s_resp = ui
                    .interact(
                        step_rect,
                        ui.make_persistent_id(("sfc-step", step.id.as_str())),
                        Sense::click(),
                    )
                    .on_hover_text(&s_label);
                s_resp.widget_info(|| {
                    egui::WidgetInfo::selected(
                        egui::Role::Button,
                        true,
                        is_selected,
                        s_label.clone(),
                    )
                });
                if s_resp.clicked() {
                    *clicked_id = Some(step.id.as_str().to_owned());
                }

                // Right-attached IEC 60848 Action boxes: [ Q | Target ].
                if !step.actions.is_empty() {
                    let stem_start = egui::pos2(step_rect.right(), step_rect.center().y);
                    let action_x = step_rect.right() + 20.0;
                    let action_w = (row_rect.right() - action_x - 4.0).clamp(110.0, 240.0);
                    painter.line_segment(
                        [stem_start, egui::pos2(action_x, step_rect.center().y)],
                        Stroke::new(
                            1.8,
                            theme::to_color32(if is_active {
                                colors.accent_cyan
                            } else {
                                outline
                            }),
                        ),
                    );
                    let total_act_h = (step.actions.len() as f32) * 26.0;
                    let start_y = row_rect.center().y - total_act_h * 0.5;
                    for (a_idx, action) in step.actions.iter().enumerate() {
                        let a_selected = selected == Some(action.id.as_str());
                        let a_rect = Rect::from_min_size(
                            egui::pos2(action_x, start_y + (a_idx as f32) * 26.0),
                            Vec2::new(action_w, 24.0),
                        );
                        let a_border = if a_selected {
                            colors.accent_sky
                        } else {
                            outline
                        };
                        painter.rect(
                            a_rect,
                            CornerRadius::ZERO,
                            theme::to_color32(colors.bg_panel),
                            Stroke::new(
                                if a_selected { 2.0 } else { 1.0 },
                                theme::to_color32(a_border),
                            ),
                            egui::StrokeKind::Inside,
                        );
                        let q_div_x = a_rect.left() + 30.0;
                        painter.vline(
                            q_div_x,
                            a_rect.y_range(),
                            Stroke::new(1.0, theme::to_color32(a_border)),
                        );
                        let qual = qualifier_label(action.qualifier);
                        let q_color = match action.qualifier {
                            ActionQualifier::L | ActionQualifier::D => colors.status_paused,
                            ActionQualifier::S | ActionQualifier::R => colors.accent_cyan,
                            ActionQualifier::N
                            | ActionQualifier::P
                            | ActionQualifier::P1
                            | ActionQualifier::P0 => colors.accent_sky,
                        };
                        painter.text(
                            egui::pos2(a_rect.left() + 15.0, a_rect.center().y),
                            egui::Align2::CENTER_CENTER,
                            qual,
                            egui::FontId::new(11.0, egui::FontFamily::Monospace),
                            theme::to_color32(q_color),
                        );
                        let target_desc = match (
                            action.duration.as_ref().map(duration_text),
                            action.target.as_ref().map(|t| t.root_name().to_owned()),
                        ) {
                            (Some(dur), Some(tgt)) => format!("{tgt} ({dur})"),
                            (None, Some(tgt)) => tgt,
                            (Some(dur), None) => format!("body ({dur})"),
                            (None, None) => "unassigned".to_owned(),
                        };
                        painter.text(
                            egui::pos2(q_div_x + 8.0, a_rect.center().y),
                            egui::Align2::LEFT_CENTER,
                            target_desc,
                            egui::FontId::new(11.0, egui::FontFamily::Monospace),
                            theme::to_color32(colors.text_main),
                        );
                        let a_label = action_row(action);
                        let a_resp = ui
                            .interact(
                                a_rect,
                                ui.make_persistent_id(("sfc-act", action.id.as_str())),
                                Sense::click(),
                            )
                            .on_hover_text(&a_label);
                        a_resp.widget_info(|| {
                            egui::WidgetInfo::selected(
                                egui::Role::Button,
                                true,
                                a_selected,
                                a_label.clone(),
                            )
                        });
                        if a_resp.clicked() {
                            *clicked_id = Some(action.id.as_str().to_owned());
                        }
                    }
                }
            }

            // Visual Transition Bars & Receptivities.
            if !chart.transitions.is_empty() {
                ui.add_space(4.0);
                theme::section_label(ui, "TRANSITIONS & RECEPTIVITIES", colors);
                for transition in &chart.transitions {
                    let t_selected = selected == Some(transition.id.as_str());
                    let t_label = transition_row(transition);
                    let (t_rect, _) =
                        ui.allocate_exact_size(Vec2::new(inner_w, 30.0), Sense::hover());
                    let painter = ui.painter_at(t_rect);
                    let bar_cx = t_rect.left() + 86.0;
                    let multi = transition.from_steps.len() > 1 || transition.to_steps.len() > 1;
                    if multi {
                        painter.hline(
                            (bar_cx - 28.0)..=(bar_cx + 28.0),
                            t_rect.top() + 5.0,
                            Stroke::new(1.8, theme::to_color32(colors.accent_cyan)),
                        );
                        painter.hline(
                            (bar_cx - 28.0)..=(bar_cx + 28.0),
                            t_rect.top() + 9.0,
                            Stroke::new(1.8, theme::to_color32(colors.accent_cyan)),
                        );
                    }
                    painter.vline(
                        bar_cx,
                        t_rect.y_range(),
                        Stroke::new(1.5, theme::to_color32(outline)),
                    );
                    painter.hline(
                        (bar_cx - 16.0)..=(bar_cx + 16.0),
                        t_rect.center().y,
                        Stroke::new(
                            3.0,
                            theme::to_color32(if t_selected {
                                colors.accent_sky
                            } else {
                                colors.status_running
                            }),
                        ),
                    );
                    let desc = format!(
                        "{} [P{}]: {} -> {} := {}",
                        transition.name,
                        transition.priority,
                        join_names(&transition.from_steps),
                        join_names(&transition.to_steps),
                        receptivity_text(&transition.receptivity),
                    );
                    let pill_rect = Rect::from_min_max(
                        egui::pos2(bar_cx + 24.0, t_rect.top() + 2.0),
                        egui::pos2(t_rect.right() - 2.0, t_rect.bottom() - 2.0),
                    );
                    painter.rect(
                        pill_rect,
                        CornerRadius::same(RADIUS_SM),
                        theme::to_color32(if t_selected {
                            colors.bg_hover
                        } else {
                            colors.bg_panel
                        }),
                        Stroke::new(
                            if t_selected { 1.5 } else { 1.0 },
                            theme::to_color32(if t_selected {
                                colors.accent_sky
                            } else {
                                outline
                            }),
                        ),
                        egui::StrokeKind::Inside,
                    );
                    painter.text(
                        egui::pos2(pill_rect.left() + 8.0, pill_rect.center().y),
                        egui::Align2::LEFT_CENTER,
                        desc,
                        egui::FontId::new(11.0, egui::FontFamily::Monospace),
                        theme::to_color32(if t_selected {
                            colors.accent_sky
                        } else {
                            colors.text_main
                        }),
                    );
                    let t_resp = ui
                        .interact(
                            t_rect,
                            ui.make_persistent_id(("sfc-tr", transition.id.as_str())),
                            Sense::click(),
                        )
                        .on_hover_text(&t_label);
                    t_resp.widget_info(|| {
                        egui::WidgetInfo::selected(
                            egui::Role::Button,
                            true,
                            t_selected,
                            t_label.clone(),
                        )
                    });
                    if t_resp.clicked() {
                        *clicked_id = Some(transition.id.as_str().to_owned());
                    }
                }
            }
        });
}

enum SelectedSfc<'a> {
    Step(&'a SfcStep),
    Action(&'a SfcAction),
    Transition(&'a SfcTransition),
}

fn find_selected_sfc<'a>(board: &'a Board, id: &str) -> Option<SelectedSfc<'a>> {
    for pou in &board.program.pous {
        if let PouBody::Chart(chart) = &pou.body {
            for step in &chart.steps {
                if step.id.as_str() == id {
                    return Some(SelectedSfc::Step(step));
                }
                for action in &step.actions {
                    if action.id.as_str() == id {
                        return Some(SelectedSfc::Action(action));
                    }
                }
            }
            for tr in &chart.transitions {
                if tr.id.as_str() == id {
                    return Some(SelectedSfc::Transition(tr));
                }
            }
        }
    }
    None
}

fn sfc_bool_tags(board: &Board) -> Vec<String> {
    let mut out = Vec::new();
    for hw in &board.program.hardware {
        if matches!(
            hw.kind,
            HardwareKind::DigitalIn | HardwareKind::DigitalOut | HardwareKind::DigitalBidirectional
        ) && !out.contains(&hw.label)
        {
            out.push(hw.label.clone());
        }
    }
    for decl in &board.program.data {
        if matches!(
            decl.ty,
            TypeRef::Scalar {
                ty: ScalarType::Bool
            }
        ) && !out.contains(&decl.name)
        {
            out.push(decl.name.clone());
        }
    }
    out
}

#[allow(clippy::too_many_arguments)]
fn paint_grafcet_inspector(
    ui: &mut egui::Ui,
    rect: Rect,
    board: Option<&Board>,
    active: &BTreeMap<String, BTreeSet<String>>,
    elapsed_map: &BTreeMap<String, BTreeMap<String, u64>>,
    selected: Option<&str>,
    colors: &ThemePalette,
    outline: Color,
    edit: &mut Option<GrafcetInspectorEdit>,
) {
    theme::clipped_pane(ui, rect, colors.bg_main, egui::Margin::same(10), |ui| {
        let inner_w = (rect.width() - 20.0).max(80.0);
        egui::ScrollArea::vertical()
            .id_salt("grafcet_inspector_scroll")
            .max_height(ui.available_height().max(40.0))
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 10.0;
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
                                egui::RichText::new(format!("{} · PouBody::Chart", board.id))
                                    .size(11.0)
                                    .family(egui::FontFamily::Monospace)
                                    .color(theme::to_color32(colors.text_muted)),
                            );
                            if let Some(sel_id) = selected
                                && let Some(item) = find_selected_sfc(board, sel_id)
                            {
                                let tags = sfc_bool_tags(board);
                                match item {
                                    SelectedSfc::Step(step) => {
                                        if let Some(macro_name) = &step.macro_chart {
                                            ui.add_space(4.0);
                                            if theme::toolbar_button(
                                                ui,
                                                &format!("Open macro {macro_name}"),
                                                false,
                                                colors,
                                            )
                                            .clicked()
                                            {
                                                *edit =
                                                    Some(GrafcetInspectorEdit::JumpToMacroChart(
                                                        macro_name.clone(),
                                                    ));
                                            }
                                        }
                                    }
                                    SelectedSfc::Action(action) => {
                                        ui.add_space(4.0);
                                        ui.label(
                                            egui::RichText::new("Qualifier")
                                                .size(10.5)
                                                .color(theme::to_color32(colors.text_muted)),
                                        );
                                        ui.horizontal_wrapped(|ui| {
                                            ui.spacing_mut().item_spacing = Vec2::splat(4.0);
                                            for q in [
                                                ActionQualifier::N,
                                                ActionQualifier::S,
                                                ActionQualifier::R,
                                                ActionQualifier::L,
                                                ActionQualifier::D,
                                                ActionQualifier::P,
                                                ActionQualifier::P1,
                                                ActionQualifier::P0,
                                            ] {
                                                let lbl = qualifier_label(q);
                                                if theme::toolbar_button(
                                                    ui,
                                                    lbl,
                                                    action.qualifier != q,
                                                    colors,
                                                )
                                                .clicked()
                                                    && action.qualifier != q
                                                {
                                                    *edit = Some(
                                                        GrafcetInspectorEdit::ActionQualifier(
                                                            sel_id.to_owned(),
                                                            q,
                                                        ),
                                                    );
                                                }
                                            }
                                        });
                                        if !tags.is_empty() {
                                            ui.add_space(4.0);
                                            ui.label(
                                                egui::RichText::new("Action target")
                                                    .size(10.5)
                                                    .color(theme::to_color32(colors.text_muted)),
                                            );
                                            let cur = action
                                                .target
                                                .as_ref()
                                                .map(|t| t.root_name())
                                                .unwrap_or("");
                                            ui.horizontal_wrapped(|ui| {
                                                ui.spacing_mut().item_spacing = Vec2::splat(4.0);
                                                for tag in &tags {
                                                    let is_cur = tag == cur;
                                                    if theme::toolbar_button(
                                                        ui, tag, !is_cur, colors,
                                                    )
                                                    .clicked()
                                                        && !is_cur
                                                    {
                                                        *edit = Some(
                                                            GrafcetInspectorEdit::ActionTarget(
                                                                sel_id.to_owned(),
                                                                tag.clone(),
                                                            ),
                                                        );
                                                    }
                                                }
                                            });
                                        }
                                    }
                                    SelectedSfc::Transition(tr) => {
                                        ui.add_space(4.0);
                                        ui.horizontal(|ui| {
                                            ui.label(
                                                egui::RichText::new(format!(
                                                    "Priority {}",
                                                    tr.priority
                                                ))
                                                .size(11.0)
                                                .family(egui::FontFamily::Monospace)
                                                .color(theme::to_color32(colors.text_main)),
                                            );
                                            if theme::toolbar_button(ui, "-", false, colors)
                                                .clicked()
                                            {
                                                *edit =
                                                    Some(GrafcetInspectorEdit::TransitionPriority(
                                                        sel_id.to_owned(),
                                                        -1,
                                                    ));
                                            }
                                            if theme::toolbar_button(ui, "+", false, colors)
                                                .clicked()
                                            {
                                                *edit =
                                                    Some(GrafcetInspectorEdit::TransitionPriority(
                                                        sel_id.to_owned(),
                                                        1,
                                                    ));
                                            }
                                        });
                                        ui.add_space(4.0);
                                        ui.label(
                                            egui::RichText::new("Receptivity")
                                                .size(10.5)
                                                .color(theme::to_color32(colors.text_muted)),
                                        );
                                        ui.horizontal_wrapped(|ui| {
                                            ui.spacing_mut().item_spacing = Vec2::splat(4.0);
                                            if theme::toolbar_button(ui, "TRUE", true, colors)
                                                .clicked()
                                            {
                                                *edit = Some(
                                                    GrafcetInspectorEdit::TransitionReceptivity(
                                                        sel_id.to_owned(),
                                                        Expr::new(
                                                            ExprKind::Literal(Literal::Bool(true)),
                                                            Span::default(),
                                                        ),
                                                    ),
                                                );
                                            }
                                            for tag in &tags {
                                                if theme::toolbar_button(ui, tag, true, colors)
                                                    .clicked()
                                                {
                                                    *edit = Some(
                                                        GrafcetInspectorEdit::TransitionReceptivity(
                                                            sel_id.to_owned(),
                                                            Expr::new(
                                                                ExprKind::Ident(tag.clone()),
                                                                Span::default(),
                                                            ),
                                                        ),
                                                    );
                                                }
                                            }
                                        });
                                    }
                                }
                            }
                        }
                    });

                egui::Frame::NONE
                    .fill(theme::to_color32(colors.bg_surface))
                    .stroke(Stroke::new(1.0, theme::to_color32(outline)))
                    .corner_radius(CornerRadius::same(RADIUS_SM))
                    .inner_margin(egui::Margin::same(10))
                    .show(ui, |ui| {
                        ui.set_width((inner_w - 22.0).max(60.0));
                        theme::section_label(ui, "LIVE TOKENS", colors);
                        ui.add_space(4.0);
                        let tokens: Vec<String> = active
                            .iter()
                            .flat_map(|(chart, steps)| {
                                steps.iter().map(move |step| {
                                    let elapsed =
                                        elapsed_map.get(chart).and_then(|m| m.get(step)).copied();
                                    match elapsed {
                                        Some(us) => format!(
                                            "{chart}.{step} · T={}",
                                            time_text(i64::try_from(us).unwrap_or(i64::MAX))
                                        ),
                                        None => format!("{chart}.{step}"),
                                    }
                                })
                            })
                            .collect();
                        if tokens.is_empty() {
                            ui.label(
                                egui::RichText::new("No active tokens (press Play or Step)")
                                    .size(11.5)
                                    .family(egui::FontFamily::Monospace)
                                    .color(theme::to_color32(colors.text_muted)),
                            );
                        } else {
                            for tok in tokens {
                                ui.horizontal(|ui| {
                                    let (dot, _) =
                                        ui.allocate_exact_size(Vec2::splat(8.0), Sense::hover());
                                    ui.painter().circle_filled(
                                        dot.center(),
                                        3.0,
                                        theme::to_color32(colors.accent_cyan),
                                    );
                                    ui.label(
                                        egui::RichText::new(tok)
                                            .size(11.5)
                                            .family(egui::FontFamily::Monospace)
                                            .color(theme::to_color32(colors.accent_cyan)),
                                    );
                                });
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

fn step_live(active: &BTreeMap<String, BTreeSet<String>>, chart: &str, step: &str) -> &'static str {
    match active.get(chart) {
        None => "no live value",
        Some(steps) if steps.contains(step) => "active",
        Some(_) => "inactive",
    }
}

fn step_row(step: &SfcStep, live: &str) -> String {
    let kind = if step.macro_chart.is_some() {
        "Macro step"
    } else if step.initial {
        "Initial step"
    } else {
        "Step"
    };
    if let Some(chart) = &step.macro_chart {
        format!("{kind} {} · {chart} · {live} · {}", step.name, step.id)
    } else {
        format!("{kind} {} · {live} · {}", step.name, step.id)
    }
}

fn action_row(action: &SfcAction) -> String {
    let qualifier = qualifier_label(action.qualifier);
    let target = action
        .target
        .as_ref()
        .map(|target| target.root_name().to_owned());
    let duration = action.duration.as_ref().map(duration_text);
    match (duration, target) {
        (Some(duration), Some(target)) => {
            format!("Action {qualifier} · {duration} · {target} · {}", action.id)
        }
        (None, Some(target)) => format!("Action {qualifier} · {target} · {}", action.id),
        (Some(duration), None) => format!("Action {qualifier} · {duration} · body · {}", action.id),
        (None, None) => format!("Action {qualifier} · unassigned · {}", action.id),
    }
}

fn transition_row(transition: &SfcTransition) -> String {
    format!(
        "Transition {} · priority {} · {} to {} · {} · {}",
        transition.name,
        transition.priority,
        join_names(&transition.from_steps),
        join_names(&transition.to_steps),
        receptivity_text(&transition.receptivity),
        transition.id
    )
}

fn join_names(names: &[String]) -> String {
    if names.is_empty() {
        "none".to_owned()
    } else {
        names.join("+")
    }
}

fn qualifier_label(qualifier: ActionQualifier) -> &'static str {
    match qualifier {
        ActionQualifier::N => "N",
        ActionQualifier::S => "S",
        ActionQualifier::R => "R",
        ActionQualifier::L => "L",
        ActionQualifier::D => "D",
        ActionQualifier::P => "P",
        ActionQualifier::P1 => "P1",
        ActionQualifier::P0 => "P0",
    }
}

fn duration_text(expr: &Expr) -> String {
    match &expr.kind {
        ExprKind::Literal(Literal::TimeUs(us)) => time_text(*us),
        ExprKind::Literal(
            Literal::Bool(_) | Literal::Int(_) | Literal::Float(_) | Literal::String(_),
        ) => "duration".to_owned(),
        ExprKind::Ident(name) => name.clone(),
        ExprKind::Index { .. }
        | ExprKind::Field { .. }
        | ExprKind::Call { .. }
        | ExprKind::MethodCall { .. }
        | ExprKind::Unary { .. }
        | ExprKind::Binary { .. }
        | ExprKind::Foreign { .. } => "duration".to_owned(),
    }
}

fn time_text(us: i64) -> String {
    if us % 1_000_000 == 0 {
        format!("{} s", us / 1_000_000)
    } else if us % 1_000 == 0 {
        format!("{} ms", us / 1_000)
    } else {
        format!("{us} us")
    }
}

fn receptivity_text(expr: &Expr) -> String {
    match &expr.kind {
        ExprKind::Ident(name) => name.clone(),
        ExprKind::Literal(Literal::Bool(true)) => "TRUE".to_owned(),
        ExprKind::Literal(Literal::Bool(false)) => "FALSE".to_owned(),
        ExprKind::Literal(
            Literal::Int(_) | Literal::Float(_) | Literal::TimeUs(_) | Literal::String(_),
        )
        | ExprKind::Index { .. }
        | ExprKind::Field { .. }
        | ExprKind::Call { .. }
        | ExprKind::MethodCall { .. }
        | ExprKind::Unary { .. }
        | ExprKind::Binary { .. }
        | ExprKind::Foreign { .. } => "expression".to_owned(),
    }
}

fn edited_pou(
    mut pou: Pou,
    change: Change,
    fresh: NodeId,
    selected: Option<&str>,
) -> Result<(Pou, Option<String>), String> {
    let PouBody::Chart(chart) = &mut pou.body else {
        return Err("No grafcet chart".to_owned());
    };
    let next_sel = match change {
        Change::Initial => {
            if chart.steps.iter().any(|step| step.initial) {
                return Err("chart already has an initial step".to_owned());
            }
            let name = unique_step_name(chart, "Start", &step_token(&fresh))?;
            let id_str = fresh.as_str().to_owned();
            chart.steps.insert(
                0,
                SfcStep {
                    id: fresh,
                    name,
                    initial: true,
                    actions: Vec::new(),
                    macro_chart: None,
                },
            );
            Some(id_str)
        }
        Change::Step => {
            let name = unique_step_name(chart, "Hold", &step_token(&fresh))?;
            let id_str = fresh.as_str().to_owned();
            chart.steps.push(SfcStep {
                id: fresh,
                name,
                initial: false,
                actions: Vec::new(),
                macro_chart: None,
            });
            Some(id_str)
        }
        Change::Transition { symbol } => {
            let from_name =
                anchor_name(chart, selected).ok_or_else(|| "No grafcet step".to_owned())?;
            let to_name = chart
                .steps
                .iter()
                .rev()
                .find(|step| step.name != from_name)
                .map(|step| step.name.clone())
                .ok_or_else(|| "need two steps".to_owned())?;
            let name = unique_transition_name(chart, &step_token(&fresh))?;
            let priority = chart
                .transitions
                .iter()
                .map(|transition| transition.priority)
                .max()
                .map(|priority| priority.saturating_add(1))
                .unwrap_or(1);
            let id_str = fresh.as_str().to_owned();
            chart.transitions.push(SfcTransition {
                id: fresh,
                name,
                from_steps: vec![from_name],
                to_steps: vec![to_name],
                priority,
                receptivity: Expr::new(ExprKind::Ident(symbol), Span::default()),
            });
            Some(id_str)
        }
        Change::Action { symbol } => {
            let name = anchor_name(chart, selected).ok_or_else(|| "No grafcet step".to_owned())?;
            let index = chart
                .steps
                .iter()
                .position(|step| step.name == name)
                .ok_or_else(|| "No grafcet step".to_owned())?;
            let Some(step) = chart.steps.get_mut(index) else {
                return Err("No grafcet step".to_owned());
            };
            let id_str = fresh.as_str().to_owned();
            step.actions.push(SfcAction {
                id: fresh,
                qualifier: ActionQualifier::N,
                duration: None,
                target: Some(LValue::Var {
                    name: symbol,
                    span: Span::default(),
                }),
                body: Vec::new(),
            });
            Some(id_str)
        }
        Change::Delete { target_id } => {
            if let Some(pos) = chart
                .steps
                .iter()
                .position(|step| step.id.as_str() == target_id)
            {
                let removed = chart.steps.remove(pos);
                chart.transitions.retain(|tr| {
                    !tr.from_steps.contains(&removed.name) && !tr.to_steps.contains(&removed.name)
                });
                None
            } else if let Some(pos) = chart
                .transitions
                .iter()
                .position(|tr| tr.id.as_str() == target_id)
            {
                chart.transitions.remove(pos);
                None
            } else {
                let mut found = false;
                for step in &mut chart.steps {
                    let before = step.actions.len();
                    step.actions.retain(|act| act.id.as_str() != target_id);
                    if step.actions.len() < before {
                        found = true;
                        break;
                    }
                }
                if !found {
                    return Err("selected GRAFCET element not found".to_owned());
                }
                None
            }
        }
        Change::SetActionQualifier { id, qualifier } => {
            let mut found = false;
            for step in &mut chart.steps {
                if let Some(act) = step.actions.iter_mut().find(|a| a.id.as_str() == id) {
                    act.qualifier = qualifier;
                    match qualifier {
                        ActionQualifier::L | ActionQualifier::D => {
                            if act.duration.is_none() {
                                act.duration = Some(Expr::new(
                                    ExprKind::Literal(Literal::TimeUs(500_000)),
                                    Span::default(),
                                ));
                            }
                        }
                        ActionQualifier::N
                        | ActionQualifier::S
                        | ActionQualifier::R
                        | ActionQualifier::P
                        | ActionQualifier::P1
                        | ActionQualifier::P0 => {
                            act.duration = None;
                        }
                    }
                    found = true;
                    break;
                }
            }
            if !found {
                return Err("selected action not found".to_owned());
            }
            Some(id)
        }
        Change::SetActionTarget { id, symbol } => {
            let mut found = false;
            for step in &mut chart.steps {
                if let Some(act) = step.actions.iter_mut().find(|a| a.id.as_str() == id) {
                    act.target = Some(LValue::Var {
                        name: symbol,
                        span: Span::default(),
                    });
                    found = true;
                    break;
                }
            }
            if !found {
                return Err("selected action not found".to_owned());
            }
            Some(id)
        }
        Change::SetTransitionReceptivity { id, expr } => {
            let Some(tr) = chart.transitions.iter_mut().find(|t| t.id.as_str() == id) else {
                return Err("selected transition not found".to_owned());
            };
            tr.receptivity = expr;
            Some(id)
        }
        Change::SetTransitionPriority { id, delta } => {
            let Some(tr) = chart.transitions.iter_mut().find(|t| t.id.as_str() == id) else {
                return Err("selected transition not found".to_owned());
            };
            let next = if delta < 0 {
                tr.priority.saturating_sub(1).max(1)
            } else {
                tr.priority.saturating_add(1)
            };
            tr.priority = next;
            Some(id)
        }
    };
    Ok((pou, next_sel))
}

fn anchor_name(chart: &SfcChart, selected: Option<&str>) -> Option<String> {
    if let Some(selected) = selected {
        if let Some(step) = chart.steps.iter().find(|step| {
            step.id.as_str() == selected
                || step
                    .actions
                    .iter()
                    .any(|action| action.id.as_str() == selected)
        }) {
            return Some(step.name.clone());
        }
        if let Some(transition) = chart
            .transitions
            .iter()
            .find(|transition| transition.id.as_str() == selected)
            && let Some(name) = transition.from_steps.first()
            && let Some(step) = chart.steps.iter().find(|step| step.name == *name)
        {
            return Some(step.name.clone());
        }
    }
    chart
        .steps
        .iter()
        .find(|step| step.initial)
        .or_else(|| chart.steps.first())
        .map(|step| step.name.clone())
}

fn unique_step_name(chart: &SfcChart, prefix: &str, token: &str) -> Result<String, String> {
    let mut name = format!("{prefix}{token}");
    for _ in 0..16 {
        let taken = chart.steps.iter().any(|step| step.name == name);
        if !taken && !name.contains("__sfc_") {
            return Ok(name);
        }
        name.push('b');
    }
    Err("could not name the step".to_owned())
}

fn unique_transition_name(chart: &SfcChart, token: &str) -> Result<String, String> {
    let mut name = format!("T{token}");
    for _ in 0..16 {
        let taken = chart
            .transitions
            .iter()
            .any(|transition| transition.name == name);
        if !taken && !name.contains("__sfc_") {
            return Ok(name);
        }
        name.push('b');
    }
    Err("could not name the transition".to_owned())
}

fn step_token(id: &NodeId) -> String {
    id.as_str()
        .strip_prefix("n_sfc_")
        .filter(|token| !token.is_empty())
        .unwrap_or("x")
        .to_owned()
}

fn chart_index(board: &Board, selected: Option<&str>) -> Option<usize> {
    if let Some(selected) = selected
        && let Some(index) = board
            .program
            .pous
            .iter()
            .position(|pou| chart_contains(pou, selected))
    {
        return Some(index);
    }
    board
        .program
        .pous
        .iter()
        .position(|pou| matches!(pou.body, PouBody::Chart(_)))
}

fn chart_contains(pou: &Pou, id: &str) -> bool {
    let PouBody::Chart(chart) = &pou.body else {
        return false;
    };
    chart.steps.iter().any(|step| {
        step.id.as_str() == id || step.actions.iter().any(|action| action.id.as_str() == id)
    }) || chart
        .transitions
        .iter()
        .any(|transition| transition.id.as_str() == id)
}

fn fresh_id(board: &Board, next_id: &mut u32) -> NodeId {
    for _ in 0..4096 {
        *next_id = next_id.saturating_add(1);
        let id = format!("n_sfc_{next_id}");
        if !id_taken(board, &id) {
            return NodeId::new(id);
        }
    }
    *next_id = next_id.saturating_add(1);
    NodeId::new(format!("n_sfc_x_{next_id}"))
}

fn id_taken(board: &Board, id: &str) -> bool {
    board
        .program
        .pous
        .iter()
        .any(|pou| pou.id.as_str() == id || chart_contains(pou, id))
}

fn context_for(board: &Board) -> BoardContext {
    BoardContext::for_profile(&board.id, board.profile.as_str())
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
        PouKind, ProjectMeta,
    };
    use dendri_frontend_core::{BoardProgramBundle, LanguageFrontend, verify_frontend_roundtrip};
    use dendri_lang_sfc::SfcFrontend;
    use dendri_sim_kernel::{BoardSnapshot, SimSnapshot};
    use dendri_span::Severity;
    use dendri_sync::ExportScope;
    use std::sync::Arc;

    const CHART: &str = r#"VAR_GLOBAL
    StartBtn AT %IX0.0 : BOOL;
    MotorOut AT %QX0.0 : BOOL;
    AlarmOut AT %QX0.1 : BOOL;
END_VAR

SFC_CHART OB_MAIN
    INITIAL_STEP Idle:
        N: MotorOut;
        S: AlarmOut;
        R: AlarmOut;
        L(T#20ms): MotorOut;
        D(T#20ms): MotorOut;
        P: MotorOut;
        P1: MotorOut;
        P0: MotorOut;
    END_STEP

    STEP Run:
    END_STEP

    STEP Hold:
    END_STEP

    TRANSITION T_start PRIORITY 1 FROM Idle TO Run := StartBtn;
    END_TRANSITION

    TRANSITION T_hold PRIORITY 2 FROM Idle TO Hold := AlarmOut;
    END_TRANSITION

    TRANSITION T_join FROM (Run, Hold) TO Idle := StartBtn;
    END_TRANSITION
END_SFC_CHART
"#;

    fn chart_project() -> Project {
        let ctx = BoardContext::plc_1200_open_1214("plc");
        let frontend = SfcFrontend::new();
        let output = frontend.parse(CHART, &ctx).expect("parse");
        let errors: Vec<_> = output
            .diagnostics
            .iter()
            .filter(|diag| diag.severity == Severity::Error)
            .map(|diag| diag.message.clone())
            .collect();
        assert!(errors.is_empty(), "{errors:?}");
        let mut bundle = output.value;
        let idle = bundle
            .program
            .pous
            .iter()
            .find_map(|pou| match &pou.body {
                PouBody::Chart(chart) => chart
                    .steps
                    .iter()
                    .find(|step| step.name == "Idle")
                    .map(|step| step.id.clone()),
                PouBody::Statements(_) | PouBody::Network(_) => None,
            })
            .expect("idle");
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
            authoring_language: AuthoringLanguage::Sfc,
            execution: ExecutionKind::PlcScan,
            scan_period_us: Some(10_000),
            layout: BoardLayout::default(),
            program: bundle.program,
            comments: vec![Comment {
                id: "c_keep".to_owned(),
                anchor: CommentAnchor::Node { id: idle.clone() },
                placement: CommentPlacement::Leading,
                token_ordinal: None,
                text: "idle waits".to_owned(),
                origin: CommentOrigin {
                    language: "sfc".to_owned(),
                    style: CommentStyle::Line,
                },
                span: Span::default(),
            }],
            assumptions: vec![Assumption {
                node: idle,
                expr_ordinal: None,
                policy: AssumptionPolicy::NoEffect,
                value: None,
                note: "start wins".to_owned(),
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
            hmi: None,
            source: None,
            meta: ProjectMeta {
                asl_version: dendri_ast::ASL_VERSION.to_owned(),
                requires: vec!["asl-core@1".to_owned()],
                name: "chart".to_owned(),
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

    fn attached() -> Grafcet {
        let mut grafcet = Grafcet::new();
        grafcet.attach(1, Some(chart_project()), Some("plc"));
        grafcet
    }

    fn step_name(grafcet: &Grafcet, id: &str) -> Option<String> {
        let doc = grafcet.doc.as_ref()?;
        for pou in &doc.board.program.pous {
            let PouBody::Chart(chart) = &pou.body else {
                continue;
            };
            for step in &chart.steps {
                if step.id.as_str() == id {
                    return Some(step.name.clone());
                }
            }
        }
        None
    }

    #[test]
    fn edit_round_trips_and_keeps_comments_assumptions_and_other_pous() {
        let mut grafcet = attached();
        let before = grafcet.doc.as_ref().expect("doc");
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
        assert!(pou_names.iter().any(|name| name == "OB_MAIN"));
        assert!(pou_names.iter().any(|name| name == "OB_STARTUP"));
        grafcet.add_step().expect("step");
        let hold_id = grafcet.selected.clone().expect("hold id");
        let hold = step_name(&grafcet, &hold_id).expect("hold");
        assert!(hold.starts_with("Hold"));
        assert!(!hold.contains("__sfc_"));
        grafcet.add_transition().expect("transition");
        grafcet.add_action().expect("action");
        let doc = grafcet.doc.as_ref().expect("doc");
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
        let project = grafcet.project.as_ref().expect("project");
        assert!(project.boards.iter().any(|board| board.id == "uno"));
        assert!(!format!("{:#?}", doc.board.program).contains("__sfc_"));
        let kept = doc.revision;
        let initial = grafcet.add_initial_step().expect_err("initial exists");
        assert!(!initial.is_empty());
        assert_eq!(grafcet.doc.as_ref().expect("doc").revision, kept);
        let doc = grafcet.doc.as_ref().expect("doc");
        let frontend = SfcFrontend::new();
        let ctx = context_for(&doc.board);
        let bundle = BoardProgramBundle::from_board(&doc.board);
        verify_frontend_roundtrip(&frontend, &bundle, &ctx).expect("round trip");
        let emitted = SyncEngine::new()
            .export_view(&doc.clone(), ExportScope::Board, &frontend, &ctx, false)
            .expect("emit");
        assert!(!emitted.value.contains("__sfc_"));
        assert!(emitted.value.contains(&hold));
    }

    #[test]
    fn rejected_edit_does_not_replace_the_chart() {
        let mut grafcet = attached();
        let revision = grafcet.doc.as_ref().expect("doc").revision;
        let comments = grafcet.doc.as_ref().expect("doc").board.comments.clone();
        let err = grafcet.insert_named("MissingTag").expect_err("missing tag");
        assert!(!err.is_empty());
        assert_eq!(grafcet.doc.as_ref().expect("doc").revision, revision);
        assert_eq!(grafcet.doc.as_ref().expect("doc").board.comments, comments);
        assert!(grafcet.notice.is_some());
    }

    #[test]
    fn live_steps_come_from_the_snapshot() {
        let grafcet = attached();
        let cold = grafcet.rows(&BTreeMap::new());
        assert!(
            cold.iter()
                .any(|row| row.contains("Initial step Idle") && row.contains("no live value"))
        );
        assert!(cold.iter().any(|row| row.contains("Action N ·")));
        assert!(cold.iter().any(|row| row.contains("Action S ·")));
        assert!(cold.iter().any(|row| row.contains("Action R ·")));
        assert!(cold.iter().any(|row| row.contains("Action L · 20 ms")));
        assert!(cold.iter().any(|row| row.contains("Action D · 20 ms")));
        assert!(cold.iter().any(|row| row.contains("Action P ·")));
        assert!(cold.iter().any(|row| row.contains("Action P1 ·")));
        assert!(cold.iter().any(|row| row.contains("Action P0 ·")));
        assert!(
            cold.iter()
                .any(|row| row.contains("Transition T_start") && row.contains("priority 1"))
        );
        assert!(
            cold.iter()
                .any(|row| row.contains("Transition T_hold") && row.contains("priority 2"))
        );
        assert!(cold.iter().any(|row| row.contains("Run+Hold to Idle")));
        assert!(cold.iter().all(|row| !row.contains("__sfc_")));
        let mut active = BTreeMap::new();
        let mut steps = BTreeSet::new();
        steps.insert("Idle".to_owned());
        active.insert("OB_MAIN".to_owned(), steps);
        let live = grafcet.rows(&active);
        assert!(
            live.iter()
                .any(|row| row.contains("Initial step Idle") && row.contains(" · active · "))
        );
        assert!(
            live.iter()
                .any(|row| row.contains("Step Run") && row.contains(" · inactive · "))
        );
        let mut app = DendriEditorApp::with_preferences(Preferences::default(), None, false);
        let clock = app.session.status_text(Some(AppKind::Grafcet)).clock;
        app.session.install_project(chart_project());
        app.perform(Action::OpenGrafcet);
        app.sync_grafcet();
        let mut boards = BTreeMap::new();
        let mut steps = BTreeMap::new();
        let mut idle = BTreeSet::new();
        idle.insert("Idle".to_owned());
        steps.insert("OB_MAIN".to_owned(), idle);
        boards.insert(
            "plc".to_owned(),
            BoardSnapshot {
                board_id: "plc".to_owned(),
                time_us: 0,
                fiber_cycles: 0,
                digital_outputs: BTreeMap::new(),
                digital_inputs: BTreeMap::new(),
                analog_outputs: BTreeMap::new(),
                pwm_outputs: BTreeMap::new(),
                active_sfc_steps: steps,
                sfc_step_elapsed_us: BTreeMap::new(),
                fb_overlays: BTreeMap::new(),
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
        let published = app.simulation.active_steps("plc");
        assert!(
            published
                .get("OB_MAIN")
                .is_some_and(|names| names.contains("Idle"))
        );
        let status = app.session.status_text(Some(AppKind::Grafcet));
        assert!(status.summary.contains("steps "));
        assert!(!status.summary.contains("00:00:"));
        assert_eq!(status.clock, clock);
        assert_eq!(status.clock, format_virtual_time(0));
    }

    #[test]
    fn grafcet_window_lists_the_chart_and_not_files() {
        use egui_kittest::kittest::Queryable;
        let project = chart_project();
        let mut model = Grafcet::new();
        model.attach(1, Some(project.clone()), Some("plc"));
        let expected = model.rows(&BTreeMap::new());
        let mut harness = egui_kittest::Harness::builder()
            .with_size(egui::vec2(1280.0, 800.0))
            .build_eframe(|_cc| {
                let mut app =
                    DendriEditorApp::with_preferences(Preferences::default(), None, false);
                app.session.install_project(project);
                app.perform(Action::OpenGrafcet);
                app
            });
        let _ = harness.run_ok();
        for label in [
            "Open GRAFCET",
            "GRAFCET window",
            "Initial step",
            "New step",
            "Transition",
            "Action N",
        ] {
            assert!(harness.query_by_label(label).is_some(), "{label}");
        }
        for row in &expected {
            assert!(harness.query_by_label(row).is_some(), "{row}");
        }
        for label in ["Files", "Oscilloscope", "IEC ST", "No grafcet chart"] {
            assert!(harness.query_by_label(label).is_none(), "{label}");
        }
    }

    #[test]
    fn qualifier_target_receptivity_priority_and_delete_preserve_comments() {
        let mut grafcet = attached();
        let before_comments = grafcet.doc.as_ref().expect("doc").board.comments.clone();
        let before_assumptions = grafcet.doc.as_ref().expect("doc").board.assumptions.clone();

        // Add a fresh action on Idle, edit qualifier N -> D -> S, rebind target, shift priority.
        grafcet.add_action().expect("add action");
        let act_id = grafcet.selected.clone().expect("action id");
        grafcet
            .set_action_qualifier(&act_id, ActionQualifier::D)
            .expect("set D qualifier");
        grafcet
            .set_action_qualifier(&act_id, ActionQualifier::S)
            .expect("set S qualifier");
        grafcet
            .set_action_target(&act_id, "AlarmOut")
            .expect("rebind action target");

        let tr_id = grafcet
            .doc
            .as_ref()
            .expect("doc")
            .board
            .program
            .pous
            .iter()
            .find_map(|p| match &p.body {
                PouBody::Chart(c) => c.transitions.first().map(|t| t.id.as_str().to_owned()),
                PouBody::Statements(_) | PouBody::Network(_) => None,
            })
            .expect("transition id");
        grafcet
            .shift_transition_priority(&tr_id, 1)
            .expect("shift priority");
        grafcet
            .set_transition_receptivity(
                &tr_id,
                Expr::new(ExprKind::Literal(Literal::Bool(true)), Span::default()),
            )
            .expect("set receptivity");

        grafcet.add_step().expect("temp step");
        grafcet.delete_selected().expect("delete temp step");

        let doc = grafcet.doc.as_ref().expect("doc");
        assert_eq!(doc.board.comments, before_comments);
        assert_eq!(doc.board.assumptions, before_assumptions);
        assert!(!format!("{:#?}", doc.board.program).contains("__sfc_"));

        let frontend = SfcFrontend::new();
        let ctx = context_for(&doc.board);
        let bundle = BoardProgramBundle::from_board(&doc.board);
        verify_frontend_roundtrip(&frontend, &bundle, &ctx).expect("roundtrip after edits");
    }

    #[test]
    fn live_step_elapsed_time_renders_in_grafcet_tokens() {
        use egui_kittest::kittest::Queryable;
        let project = chart_project();
        let mut harness = egui_kittest::Harness::builder()
            .with_size(egui::vec2(1280.0, 800.0))
            .build_eframe(|_cc| {
                let mut app =
                    DendriEditorApp::with_preferences(Preferences::default(), None, false);
                app.session.install_project(project);
                app.perform(Action::OpenGrafcet);
                app.sync_grafcet();
                let mut steps = BTreeMap::new();
                let mut idle = BTreeSet::new();
                idle.insert("Idle".to_owned());
                steps.insert("OB_MAIN".to_owned(), idle);
                let mut elapsed = BTreeMap::new();
                let mut chart_elapsed = BTreeMap::new();
                chart_elapsed.insert("Idle".to_owned(), 250_000_u64);
                elapsed.insert("OB_MAIN".to_owned(), chart_elapsed);
                let mut boards = BTreeMap::new();
                boards.insert(
                    "plc".to_owned(),
                    BoardSnapshot {
                        board_id: "plc".to_owned(),
                        time_us: 250_000,
                        fiber_cycles: 0,
                        digital_outputs: BTreeMap::new(),
                        digital_inputs: BTreeMap::new(),
                        analog_outputs: BTreeMap::new(),
                        pwm_outputs: BTreeMap::new(),
                        active_sfc_steps: steps,
                        sfc_step_elapsed_us: elapsed,
                        fb_overlays: BTreeMap::new(),
                        trace_len: 0,
                    },
                );
                app.publish_snapshot(Arc::new(SimSnapshot {
                    time_us: 250_000,
                    seed: 0,
                    boards,
                    global_trace_len: 0,
                    last_error: None,
                }));
                app
            });
        let _ = harness.run_ok();
        assert!(harness.query_by_label("OB_MAIN.Idle · T=250 ms").is_some());
    }
}
