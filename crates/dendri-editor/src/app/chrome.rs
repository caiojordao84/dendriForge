//! Top bar, dock, status bar, desktop surface, and inner window chrome.
//!
//! Styled to match the React/Tailwind workstation shell (`TopBar.tsx`, `DockBar.tsx`,
//! `StatusBar.tsx`, `DesktopIcons.tsx`, `FloatingWindow.tsx`) while using exclusively
//! `dendri-theme` tokens via [`crate::theme`].

use super::{Boot, DendriEditorApp, FileRequest, px_delta};
use crate::keymap::Action;
use crate::prefs::IconMode;
use crate::session::{AppKind, RunState, format_memory};
use crate::theme::{self, MIN_TARGET_PX, RADIUS_SM};
use dendri_theme::{Color, ThemePalette};
use dendri_wm::{Mode, Placed, SnapZone, SplitHandle, TileDrop, WindowId};
use egui::{CornerRadius, Pos2, Rect, Sense, Stroke, Vec2};

const TOP_H: f32 = 40.0;
const DOCK_H: f32 = 36.0;
const STATUS_H: f32 = 24.0;
const HEADER_FLOAT: f32 = 28.0;
const HEADER_TILE: f32 = 24.0;
const CARD_W: f32 = 76.0;
const CARD_H: f32 = 74.0;
const RAIL_W: f32 = 88.0;
const GLYPH: f32 = 36.0;

const FILE: &str = "File";
const EDIT: &str = "Edit";
const VIEW: &str = "View";
const HARDWARE: &str = "Hardware";
const BUILD: &str = "Build";
const HELP: &str = "Help";
const OPEN: &str = "Open…";
const NEW_FROM_TEMPLATE: &str = "New from Template…";
const IMPORT_SOURCE: &str = "Import Source…";
const IMPORT_FOLDER: &str = "Import Folder…";
const SAVE: &str = "Save";
const SAVE_AS: &str = "Save As…";
const PLAY: &str = "Play";
const PAUSE: &str = "Pause";
const STEP: &str = "Step";
const STOP: &str = "Stop";
const RESET: &str = "Reset";
const MENU: &str = "Menu";
const FLOATING: &str = "Floating";
const TILING: &str = "Tiling (dwindle)";
const REDUCE_MOTION: &str = "Reduce motion";
const SHORTCUTS: &str = "Keyboard shortcuts";
const CLOSE_SHORTCUTS: &str = "Close keyboard shortcuts";
const DISMISS: &str = "Dismiss notice";
const FOCUS_NEXT: &str = "Focus next window";
const FOCUS_PREV: &str = "Focus previous window";
const NO_BOARD: &str = "No board loaded";

fn theme_button_label(mode: dendri_theme::ThemeMode) -> &'static str {
    match mode {
        dendri_theme::ThemeMode::System => "Theme: System",
        dendri_theme::ThemeMode::Light => "Theme: Light",
        dendri_theme::ThemeMode::Dark => "Theme: Dark",
    }
}

fn app_short_desc(kind: AppKind) -> &'static str {
    match kind {
        AppKind::Simulation => "Circuit & live probes",
        AppKind::CodeStudio => "C++ / ST / MPy / Rust / ASL",
        AppKind::Console => "Serial & diagnostics",
        AppKind::LadderPlc => "Rung logic editor",
        AppKind::Grafcet => "SFC chart editor",
        AppKind::Files => "Project bundles",
        AppKind::Settings => "Shell & theme settings",
        AppKind::Hmi => "SCADA / IoT dashboards",
        AppKind::Copilot => "AI assistant (BYOK)",
    }
}

fn menu_item(ui: &mut egui::Ui, label: &str, shortcut: Option<&str>) -> egui::Response {
    let colors = palette_of(ui);
    let response = ui
        .scope(|ui| {
            let widgets = &mut ui.style_mut().visuals.widgets;
            widgets.inactive.weak_bg_fill = ink(colors.bg_low);
            widgets.inactive.bg_fill = ink(colors.bg_low);
            widgets.inactive.bg_stroke = Stroke::NONE;
            widgets.inactive.fg_stroke = Stroke::new(1.0, ink(colors.text_main));
            widgets.hovered.weak_bg_fill = ink(colors.bg_hover);
            widgets.hovered.bg_fill = ink(colors.bg_hover);
            widgets.hovered.bg_stroke = Stroke::NONE;
            widgets.hovered.fg_stroke = Stroke::new(1.0, ink(colors.text_heading));
            widgets.active.weak_bg_fill = ink(colors.bg_hover);
            widgets.active.bg_fill = ink(colors.bg_hover);
            widgets.active.bg_stroke = Stroke::NONE;
            let mut btn = egui::Button::new(label_text(label))
                .min_size(Vec2::new(210.0, MIN_TARGET_PX))
                .corner_radius(CornerRadius::same(RADIUS_SM));
            if let Some(hint) = shortcut {
                btn = btn.shortcut_text(
                    label_text(hint)
                        .family(egui::FontFamily::Monospace)
                        .color(ink(colors.text_muted)),
                );
            }
            ui.add(btn)
        })
        .inner;
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
    response
}

fn menu_item_checked(
    ui: &mut egui::Ui,
    label: &str,
    checked: bool,
    shortcut: Option<&str>,
) -> egui::Response {
    let colors = palette_of(ui);
    let visible = format!("    {label}");
    let fg = if checked {
        colors.accent_sky
    } else {
        colors.text_main
    };
    let response = ui
        .scope(|ui| {
            let widgets = &mut ui.style_mut().visuals.widgets;
            widgets.inactive.weak_bg_fill = ink(colors.bg_low);
            widgets.inactive.bg_fill = ink(colors.bg_low);
            widgets.inactive.bg_stroke = Stroke::NONE;
            widgets.inactive.fg_stroke = Stroke::new(1.0, ink(fg));
            widgets.hovered.weak_bg_fill = ink(colors.bg_hover);
            widgets.hovered.bg_fill = ink(colors.bg_hover);
            widgets.hovered.bg_stroke = Stroke::NONE;
            widgets.hovered.fg_stroke = Stroke::new(1.0, ink(colors.text_heading));
            widgets.active.weak_bg_fill = ink(colors.bg_hover);
            widgets.active.bg_fill = ink(colors.bg_hover);
            widgets.active.bg_stroke = Stroke::NONE;
            let text = if checked {
                label_text(&visible).strong().color(ink(fg))
            } else {
                label_text(&visible).color(ink(fg))
            };
            let mut btn = egui::Button::new(text)
                .min_size(Vec2::new(210.0, MIN_TARGET_PX))
                .corner_radius(CornerRadius::same(RADIUS_SM));
            if let Some(hint) = shortcut {
                btn = btn.shortcut_text(
                    label_text(hint)
                        .family(egui::FontFamily::Monospace)
                        .color(ink(colors.text_muted)),
                );
            }
            ui.add(btn)
        })
        .inner;
    if checked {
        ui.painter().circle_filled(
            egui::pos2(response.rect.left() + 11.0, response.rect.center().y),
            3.0,
            ink(colors.accent_sky),
        );
    }
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, checked, label));
    response
}

fn sub_menu(ui: &mut egui::Ui, title: &str, add_contents: impl FnOnce(&mut egui::Ui)) {
    let colors = palette_of(ui);
    let _ = menu_word(ui, title, title, colors.bg_low, add_contents);
}

fn button(ui: &mut egui::Ui, label: &str) -> egui::Response {
    ui.add(
        egui::Button::new(label_text(label))
            .min_size(Vec2::splat(MIN_TARGET_PX))
            .corner_radius(CornerRadius::same(RADIUS_SM)),
    )
}

impl DendriEditorApp {
    pub(super) fn top_bar(&mut self, ui: &mut egui::Ui) {
        let colors = palette_of(ui);
        let outline = theme::outline_color(&colors);
        egui::Panel::top("top_bar")
            .frame(theme::top_bar_frame())
            .exact_size(TOP_H)
            .show_separator_line(false)
            .show(ui, |ui| {
                let bar_rect = ui.max_rect();
                ui.expand_to_include_rect(bar_rect);

                let ws_count = u16::try_from(self.workspace_numbers().len().max(1)).unwrap_or(3);
                let ws_w = f32::from(ws_count) * MIN_TARGET_PX + 2.0;
                let show_clock = bar_rect.width() >= 520.0;
                let clock_text = self.session.status_text(None).clock;
                let clock_w = if show_clock {
                    ui.painter()
                        .layout_no_wrap(
                            clock_text,
                            egui::FontId::new(12.0, egui::FontFamily::Monospace),
                            ink(colors.text_muted),
                        )
                        .size()
                        .x
                        + 18.0
                } else {
                    0.0
                };
                // Right cluster laid out cleanly left-to-right:
                // [Play/Pause] [Step] [Stop] [Reset]  ● 00:00:00.000  |  [1|2|3]
                let run_w = 4.0 * MIN_TARGET_PX + 3.0 * 3.0;
                let right_w =
                    (run_w + if show_clock { clock_w + 10.0 } else { 0.0 } + 15.0 + ws_w + 6.0)
                        .min(bar_rect.width() - 36.0);

                // Responsive breakpoint: action buttons and centered path always take priority
                // over the menu strip; below this width, menus collapse into the hamburger menu.
                let full_left_needed = 476.0;
                let min_center_w = 180.0;
                let use_hamburger =
                    bar_rect.width() < full_left_needed + min_center_w + right_w + 24.0;
                let left_max_w = if use_hamburger {
                    MIN_TARGET_PX + 10.0
                } else {
                    full_left_needed
                };

                let right_rect = Rect::from_min_max(
                    egui::pos2(
                        (bar_rect.right() - right_w).max(bar_rect.left() + MIN_TARGET_PX + 12.0),
                        bar_rect.top(),
                    ),
                    bar_rect.max,
                );
                let left_rect = Rect::from_min_max(
                    bar_rect.min,
                    egui::pos2(
                        (bar_rect.left() + left_max_w).min(right_rect.left() - 8.0),
                        bar_rect.bottom(),
                    ),
                );

                // Zone 1 (Left): Wide -> Logo | App menu | Menus; Narrow -> Hamburger menu.
                let mut left_end = left_rect.left();
                ui.scope_builder(
                    egui::UiBuilder::new()
                        .max_rect(left_rect)
                        .layout(egui::Layout::left_to_right(egui::Align::Center)),
                    |ui| {
                        ui.set_clip_rect(left_rect.intersect(ui.clip_rect()));
                        ui.spacing_mut().item_spacing.x = 4.0;
                        if use_hamburger {
                            self.hamburger_menu(ui);
                        } else {
                            ui.label(
                                egui::RichText::new("dendriForge")
                                    .font(theme::title_font(ui.ctx()))
                                    .color(ink(colors.text_heading)),
                            );
                            ui.add_space(4.0);
                            vrule(ui);
                            ui.add_space(2.0);
                            self.app_menu(ui);
                            self.menus(ui);
                        }
                        left_end = ui.min_rect().right();
                    },
                );

                // Zone 3 (Right): Simulation actions + Clock + Workspace selector (flat left-to-right).
                ui.scope_builder(
                    egui::UiBuilder::new()
                        .max_rect(right_rect)
                        .layout(egui::Layout::left_to_right(egui::Align::Center)),
                    |ui| {
                        ui.set_clip_rect(right_rect.intersect(ui.clip_rect()));
                        ui.spacing_mut().item_spacing.x = 6.0;
                        self.run_controls(ui);
                        if show_clock {
                            self.clock_readout(ui);
                        }
                        vrule(ui);
                        self.workspace_buttons(ui);
                    },
                );

                // Zone 2 (Center): Centered relative working file path, clamped between left & right.
                let center_min_x = left_end + 12.0;
                let center_max_x = right_rect.left() - 12.0;
                if center_max_x > center_min_x + 24.0 {
                    self.paint_centered_file_path(ui, bar_rect, center_min_x, center_max_x);
                }

                let full_x = ui.clip_rect().x_range();
                ui.painter().hline(
                    full_x,
                    bar_rect.bottom() - 0.5,
                    Stroke::new(1.0, ink(outline)),
                );
            });
    }

    fn relative_working_file(&self) -> (String, &'static str, Color, String) {
        let colors = theme::active_palette();
        let save = self.session.save_label();
        let save_color = match save {
            "saved" => colors.status_running,
            "unsaved" => colors.status_paused,
            _ => colors.text_muted,
        };
        let rel_path = if let Some(path) = self.session.path() {
            let relative = if let Some(root) = self.files.root()
                && let Ok(rel) = path.strip_prefix(root)
            {
                rel.to_path_buf()
            } else if let Some(assets) = super::files::asset_root()
                && let Ok(rel) = path.strip_prefix(&assets)
            {
                rel.to_path_buf()
            } else if let Ok(cwd) = std::env::current_dir()
                && let Ok(rel) = path.strip_prefix(&cwd)
            {
                rel.to_path_buf()
            } else if let Some(name) = path.file_name() {
                std::path::PathBuf::from(name)
            } else {
                path.to_path_buf()
            };
            relative.display().to_string().replace('\\', "/")
        } else if self.session.project().is_some() {
            self.session.suggested_file_name()
        } else {
            "No project open".to_owned()
        };
        let full_desc = self
            .session
            .path()
            .map(|path| path.display().to_string())
            .unwrap_or_else(|| rel_path.clone());
        let board = self.session.board_name();
        let tooltip = match self.session.board_profile() {
            Some(profile) => format!("{full_desc} · {board} ({profile}) · {save}"),
            None => format!("{full_desc} · {board} · {save}"),
        };
        (rel_path, save, save_color, tooltip)
    }

    fn paint_centered_file_path(&self, ui: &mut egui::Ui, bar_rect: Rect, min_x: f32, max_x: f32) {
        let colors = palette_of(ui);
        let (rel_path, save, save_color, tooltip) = self.relative_working_file();
        let pill_pad_x = 8.0;
        let max_text_w = (max_x - min_x - pill_pad_x * 2.0).max(12.0);

        let mut job = egui::text::LayoutJob {
            wrap: egui::text::TextWrapping {
                max_width: max_text_w,
                max_rows: 1,
                break_anywhere: true,
                overflow_character: Some('…'),
            },
            ..Default::default()
        };
        job.append(
            &rel_path,
            0.0,
            egui::TextFormat {
                font_id: egui::FontId::new(12.0, egui::FontFamily::Monospace),
                color: ink(colors.text_heading),
                ..Default::default()
            },
        );
        if self.session.project().is_some() {
            job.append(
                " · ",
                0.0,
                egui::TextFormat {
                    font_id: egui::FontId::new(12.0, egui::FontFamily::Proportional),
                    color: ink(colors.text_muted),
                    ..Default::default()
                },
            );
            job.append(
                save,
                0.0,
                egui::TextFormat {
                    font_id: egui::FontId::new(12.0, egui::FontFamily::Proportional),
                    color: ink(save_color),
                    ..Default::default()
                },
            );
        }

        let galley = ui.painter().layout_job(job);
        let text_size = galley.size();
        let pill_w = (text_size.x + pill_pad_x * 2.0).min(max_x - min_x);
        let pill_h = 24.0;
        let ideal_left = bar_rect.center().x - pill_w * 0.5;
        let pill_left = ideal_left.clamp(min_x, (max_x - pill_w).max(min_x));
        let pill_rect = Rect::from_min_size(
            egui::pos2(pill_left, bar_rect.center().y - pill_h * 0.5),
            Vec2::new(pill_w, pill_h),
        );
        ui.painter().rect(
            pill_rect,
            CornerRadius::same(RADIUS_SM),
            ink(colors.bg_low),
            Stroke::new(1.0, ink(theme::subtle_outline_color(&colors))),
            egui::StrokeKind::Inside,
        );
        let text_pos = egui::pos2(
            pill_rect.center().x - text_size.x * 0.5,
            pill_rect.center().y - text_size.y * 0.5,
        );
        ui.painter()
            .galley(text_pos, galley, ink(colors.text_heading));
        let _ = ui
            .interact(
                pill_rect,
                ui.scope_id().with("topbar_file_path"),
                Sense::hover(),
            )
            .on_hover_text(tooltip);
    }

    fn clock_readout(&self, ui: &mut egui::Ui) {
        let colors = palette_of(ui);
        let clock_color = match self.session.run_state() {
            RunState::Running => colors.status_running,
            RunState::Paused => colors.status_paused,
            RunState::Idle => colors.text_muted,
        };
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            let (dot_rect, _) = ui.allocate_exact_size(Vec2::splat(8.0), Sense::hover());
            ui.painter()
                .circle_filled(dot_rect.center(), 3.0, ink(clock_color));
            ui.label(
                label_text(&self.session.status_text(None).clock)
                    .family(egui::FontFamily::Monospace)
                    .color(ink(clock_color)),
            );
        });
    }

    fn run_controls(&mut self, ui: &mut egui::Ui) {
        let state = self.session.run_state();
        let running = state == RunState::Running;
        let stopped = state == RunState::Idle;
        let colors = palette_of(ui);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 3.0;
            // Play transforms into Pause while the simulation is running.
            if running {
                if glyph_button(
                    ui,
                    PAUSE,
                    true,
                    colors.bg_panel,
                    colors.status_running,
                    colors.status_paused,
                    paint_pause,
                )
                .on_hover_text("Pause simulation (F6)")
                .clicked()
                {
                    self.perform(Action::Pause);
                }
            } else if glyph_button(
                ui,
                PLAY,
                false,
                colors.bg_panel,
                colors.text_main,
                colors.status_running,
                paint_play,
            )
            .on_hover_text("Play simulation (F5)")
            .clicked()
            {
                self.perform(Action::Play);
            }
            if glyph_button(
                ui,
                STEP,
                false,
                colors.bg_panel,
                colors.text_main,
                colors.accent_sky,
                paint_step,
            )
            .on_hover_text("Step one cycle (F10)")
            .clicked()
            {
                self.perform(Action::Step);
            }
            if glyph_button(
                ui,
                STOP,
                stopped,
                colors.bg_panel,
                if stopped {
                    colors.status_fault
                } else {
                    colors.text_main
                },
                colors.status_fault,
                paint_stop,
            )
            .on_hover_text("Stop simulation (keeps current values)")
            .clicked()
            {
                self.live_stop();
            }
            if glyph_button(
                ui,
                RESET,
                false,
                colors.bg_panel,
                colors.text_main,
                colors.text_heading,
                paint_reset,
            )
            .on_hover_text("Reset simulation (clears values and clock)")
            .clicked()
            {
                self.perform(Action::Reset);
            }
        });
    }

    fn hamburger_menu(&mut self, ui: &mut egui::Ui) {
        let colors = palette_of(ui);
        let response = ui
            .scope(|ui| {
                let widgets = &mut ui.style_mut().visuals.widgets;
                widgets.inactive.weak_bg_fill = ink(colors.bg_panel);
                widgets.inactive.bg_fill = ink(colors.bg_panel);
                widgets.inactive.bg_stroke = Stroke::NONE;
                widgets.hovered.weak_bg_fill = ink(colors.bg_hover);
                widgets.hovered.bg_fill = ink(colors.bg_hover);
                widgets.hovered.bg_stroke = Stroke::NONE;
                widgets.open.weak_bg_fill = ink(colors.bg_hover);
                widgets.open.bg_fill = ink(colors.bg_hover);
                widgets.open.bg_stroke = Stroke::NONE;
                let btn = egui::Button::new(
                    egui::RichText::new(" ")
                        .size(12.0)
                        .color(ink(colors.bg_panel)),
                )
                .min_size(Vec2::splat(MIN_TARGET_PX))
                .corner_radius(CornerRadius::same(RADIUS_SM));
                egui::menu::MenuButton::from_button(btn)
                    .ui(ui, |ui| {
                        sub_menu(ui, "App menu", |ui| self.app_menu_contents(ui));
                        ui.separator();
                        sub_menu(ui, FILE, |ui| self.file_menu_contents(ui));
                        sub_menu(ui, EDIT, |ui| self.edit_menu_contents(ui));
                        sub_menu(ui, VIEW, |ui| self.view_menu_contents(ui));
                        sub_menu(ui, HARDWARE, |ui| self.hardware_menu_contents(ui));
                        sub_menu(ui, BUILD, |ui| self.build_menu_contents(ui));
                        sub_menu(ui, HELP, |ui| self.help_menu_contents(ui));
                    })
                    .0
            })
            .inner
            .on_hover_text("Application menu");
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, MENU));
        let glyph = Rect::from_center_size(response.rect.center(), Vec2::splat(14.0));
        let fg = if response.hovered() {
            colors.accent_sky
        } else {
            colors.text_main
        };
        paint_hamburger(ui.painter(), glyph, ink(fg));
    }

    fn app_menu(&mut self, ui: &mut egui::Ui) {
        flat_menu(ui, "App menu", |ui| self.app_menu_contents(ui));
    }

    fn app_menu_contents(&mut self, ui: &mut egui::Ui) {
        let colors = palette_of(ui);
        theme::section_label(ui, "APPLICATIONS", &colors);
        for kind in AppKind::ALL {
            let label = format!("Launch {}", kind.name());
            if menu_item(ui, &label, None).clicked() {
                self.perform(open_action(kind));
            }
        }
        ui.separator();
        theme::section_label(ui, "RECENT PROJECTS", &colors);
        let recents = self.files.recent_labels();
        if recents.is_empty() {
            ui.label(label_text("No recent projects").color(ink(colors.text_muted)));
        }
        for recent in recents {
            if menu_item(ui, &recent, None).clicked() {
                self.open_recent(&recent);
            }
        }
    }

    pub(super) fn open_recent(&mut self, recent: &str) {
        let path = self.files.resolve_recent(recent);
        if !path.is_file() {
            self.notice = Some(format!("recent project is missing: {}", path.display()));
            return;
        }
        self.request_project_switch(super::ProjectSwitch::Open(path));
    }

    fn menus(&mut self, ui: &mut egui::Ui) {
        flat_menu(ui, FILE, |ui| self.file_menu_contents(ui));
        flat_menu(ui, EDIT, |ui| self.edit_menu_contents(ui));
        flat_menu(ui, VIEW, |ui| self.view_menu_contents(ui));
        flat_menu(ui, HARDWARE, |ui| self.hardware_menu_contents(ui));
        flat_menu(ui, BUILD, |ui| self.build_menu_contents(ui));
        flat_menu(ui, HELP, |ui| self.help_menu_contents(ui));
    }

    fn file_menu_contents(&mut self, ui: &mut egui::Ui) {
        if menu_item(ui, "New", Some("Ctrl+N")).clicked() {
            self.perform(Action::New);
        }
        if menu_item(ui, OPEN, Some("Ctrl+O")).clicked() {
            self.pending = Some(FileRequest::Open);
        }
        if menu_item(ui, NEW_FROM_TEMPLATE, None).clicked() {
            self.pending = Some(FileRequest::PickTemplate);
        }
        if menu_item(ui, IMPORT_SOURCE, None).clicked() {
            self.pending = Some(FileRequest::Import);
        }
        if menu_item(ui, IMPORT_FOLDER, None).clicked() {
            self.pending = Some(FileRequest::ImportFolder);
        }
        ui.separator();
        if menu_item(ui, SAVE, Some("Ctrl+S")).clicked() {
            self.pending = Some(FileRequest::Save);
        }
        if menu_item(ui, SAVE_AS, Some("Ctrl+Shift+S")).clicked() {
            self.pending = Some(FileRequest::SaveAs);
        }
    }

    fn edit_menu_contents(&mut self, ui: &mut egui::Ui) {
        let can_undo = self.session.can_undo();
        let can_redo = self.session.can_redo();
        if ui
            .add_enabled(can_undo, egui::Button::new("Undo\tCtrl+Z"))
            .clicked()
        {
            self.live_undo();
        }
        if ui
            .add_enabled(can_redo, egui::Button::new("Redo\tCtrl+Y"))
            .clicked()
        {
            self.live_redo();
        }
        ui.separator();
        if menu_item(ui, FOCUS_NEXT, Some("Alt+Tab")).clicked() {
            self.perform(Action::FocusNext);
        }
        if menu_item(ui, FOCUS_PREV, Some("Alt+Shift+Tab")).clicked() {
            self.perform(Action::FocusPrev);
        }
    }

    fn view_menu_contents(&mut self, ui: &mut egui::Ui) {
        let colors = palette_of(ui);
        let mode = self.current_mode();
        for kind in AppKind::ALL {
            let label = format!("Open {}", kind.name());
            if menu_item(ui, &label, None).clicked() {
                self.perform(open_action(kind));
            }
        }
        ui.separator();
        theme::section_label(ui, "LAYOUT MODE", &colors);
        if menu_item_checked(
            ui,
            FLOATING,
            mode == Some(Mode::Floating),
            Some("Super+Space"),
        )
        .clicked()
        {
            self.set_mode(Mode::Floating);
        }
        if menu_item_checked(ui, TILING, mode == Some(Mode::Dwindle), Some("Super+Space")).clicked()
        {
            self.set_mode(Mode::Dwindle);
        }
        if mode == Some(Mode::Dwindle) {
            if menu_item(ui, "Flip split", Some("Super+T")).clicked() {
                self.perform(Action::FlipSplit);
            }
            if menu_item(ui, "Equalize splits", None).clicked() {
                self.wm(|shell| shell.equalize_splits());
            }
        }
        ui.separator();
        theme::section_label(ui, "THEME", &colors);
        for candidate in [
            dendri_theme::ThemeMode::System,
            dendri_theme::ThemeMode::Light,
            dendri_theme::ThemeMode::Dark,
        ] {
            if menu_item_checked(
                ui,
                theme_button_label(candidate),
                self.prefs.theme == candidate,
                None,
            )
            .clicked()
            {
                self.prefs.theme = candidate;
                self.persist();
            }
        }
        ui.separator();
        let mut reduce = self.prefs.reduce_motion;
        if ui.checkbox(&mut reduce, REDUCE_MOTION).changed() {
            self.prefs.reduce_motion = reduce;
            self.persist();
        }
    }

    fn hardware_menu_contents(&mut self, ui: &mut egui::Ui) {
        let boards = self.session.boards();
        if self.session.project().is_none() {
            ui.label(NO_BOARD);
            return;
        }
        if menu_item(ui, "Add board…", None).clicked() {
            self.open_board_picker(None);
        }
        if ui
            .selectable_label(self.session.authoring_board_id().is_none(), "Project code")
            .clicked()
        {
            self.session.focus_project_code();
        }
        for board in boards {
            let selected = self.session.authoring_board_id() == Some(&board.id);
            let label = format!("Focus board {}", board.id);
            if ui.selectable_label(selected, label).clicked()
                && let Err(err) = self.session.focus_board(&board.id)
            {
                self.notice = Some(err.to_string());
            }
        }
    }

    fn build_menu_contents(&mut self, ui: &mut egui::Ui) {
        if menu_item(ui, PLAY, Some("F5")).clicked() {
            self.perform(Action::Play);
        }
        if menu_item(ui, PAUSE, Some("F6")).clicked() {
            self.perform(Action::Pause);
        }
        if menu_item(ui, STEP, Some("F10")).clicked() {
            self.perform(Action::Step);
        }
        if menu_item(ui, STOP, None).clicked() {
            self.live_stop();
        }
        if menu_item(ui, RESET, None).clicked() {
            self.perform(Action::Reset);
        }
    }

    fn help_menu_contents(&mut self, ui: &mut egui::Ui) {
        if menu_item(ui, SHORTCUTS, None).clicked() {
            self.open_shortcuts();
        }
    }

    fn workspace_buttons(&mut self, ui: &mut egui::Ui) {
        let active = self.current_workspace();
        let numbers = self.workspace_numbers();
        segmented_container(ui, |ui| {
            for n in numbers {
                let access = format!("Workspace {n}");
                if segment_button(ui, &n.to_string(), &access, active == Some(n)).clicked() {
                    self.switch_to(n);
                }
            }
        });
    }

    pub(super) fn set_mode(&mut self, mode: Mode) {
        if self.current_mode() != Some(mode) {
            self.perform(Action::ToggleMode);
        }
    }

    pub(super) fn current_mode(&self) -> Option<Mode> {
        let Boot::Ready(shell) = &self.boot else {
            return None;
        };
        shell.mode().ok()
    }

    fn current_workspace(&self) -> Option<u32> {
        let Boot::Ready(shell) = &self.boot else {
            return None;
        };
        Some(shell.active_workspace().number())
    }

    pub(super) fn workspace_numbers(&self) -> Vec<u32> {
        let Boot::Ready(shell) = &self.boot else {
            return vec![1, 2, 3];
        };
        let numbers: Vec<u32> = shell
            .workspace_ids()
            .into_iter()
            .map(|id| id.number())
            .collect();
        if numbers.is_empty() {
            vec![1, 2, 3]
        } else {
            numbers
        }
    }

    pub(super) fn resize_workspaces(&mut self, count: usize) {
        let Some(count) = u32::try_from(count).ok() else {
            return;
        };
        let result = match &mut self.boot {
            Boot::Ready(shell) => shell.set_workspace_count(count),
            Boot::Failed(_) => return,
        };
        if let Err(err) = result {
            self.notice = Some(err.to_string());
            return;
        }
        self.sync_workspace_prefs();
        self.persist();
    }

    fn sync_workspace_prefs(&mut self) {
        if let Some(modes) = self.read_modes() {
            self.prefs.workspaces = modes;
        }
    }

    pub(super) fn apply_gaps(&mut self) {
        let gaps_in = self.prefs.gaps_in;
        let gaps_out = self.prefs.gaps_out;
        self.wm(|shell| shell.set_gaps(gaps_in, gaps_out));
    }

    pub(super) fn dock(&mut self, ui: &mut egui::Ui) {
        let colors = palette_of(ui);
        let outline = theme::outline_color(&colors);
        egui::Panel::bottom("dock")
            .frame(theme::dock_frame())
            .exact_size(DOCK_H)
            .show_separator_line(false)
            .show(ui, |ui| {
                let bar_rect = ui.max_rect();
                let full_x = ui.clip_rect().x_range();
                ui.painter()
                    .hline(full_x, bar_rect.top() + 0.5, Stroke::new(1.0, ink(outline)));
                ui.allocate_ui_with_layout(
                    Vec2::new(bar_rect.width(), DOCK_H),
                    egui::Layout::left_to_right(egui::Align::Center),
                    |ui| {
                        egui::ScrollArea::horizontal()
                            .id_salt("dock_scroll")
                            .scroll_bar_visibility(
                                egui::scroll_area::ScrollBarVisibility::AlwaysHidden,
                            )
                            .show(ui, |ui| {
                                ui.horizontal_centered(|ui| {
                                    ui.spacing_mut().item_spacing.x = 6.0;
                                    for kind in AppKind::ALL {
                                        let mark = self.icon_mark(kind);
                                        if dock_app_chip(ui, kind, mark).clicked() {
                                            self.toggle_dock_app(kind);
                                        }
                                    }
                                });
                            });
                    },
                );
            });
    }

    fn toggle_dock_app(&mut self, kind: AppKind) {
        if let Some(id) = self.find_app(kind) {
            let focused = self.focused_id() == Some(id);
            let is_minimized = self.minimized.contains(&id);
            let floating = self
                .placed()
                .into_iter()
                .find(|item| item.id == id)
                .is_some_and(|item| item.floating);
            if floating && focused && !is_minimized {
                self.minimize_id(id);
            } else {
                self.minimized.remove(&id);
                self.focus_id(id);
            }
        } else {
            self.perform(open_action(kind));
        }
    }

    pub(super) fn status_bar(&mut self, ui: &mut egui::Ui) {
        let colors = palette_of(ui);
        let outline = theme::outline_color(&colors);
        let focused = self.focused_app();
        let text = self.session.status_text(focused);
        let notice = self.notice.clone();
        let muted = ink(colors.text_muted);
        egui::Panel::bottom("status_bar")
            .frame(theme::status_frame())
            .exact_size(STATUS_H)
            .show_separator_line(false)
            .show(ui, |ui| {
                let bar_rect = ui.max_rect();
                let full_x = ui.clip_rect().x_range();
                ui.painter()
                    .hline(full_x, bar_rect.top() + 0.5, Stroke::new(1.0, ink(outline)));
                ui.allocate_ui_with_layout(
                    Vec2::new(bar_rect.width(), STATUS_H),
                    egui::Layout::left_to_right(egui::Align::Center),
                    |ui| {
                        ui.spacing_mut().item_spacing.x = 16.0;
                        ui.label(label_text(&text.summary).color(muted));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.spacing_mut().item_spacing.x = 16.0;
                            ui.label(
                                label_text(&format!("t = {}", text.clock))
                                    .family(egui::FontFamily::Monospace)
                                    .color(muted),
                            );
                            if let Some(budget) = self.session.memory_readout() {
                                ui.label(
                                    label_text(&format_memory(&budget))
                                        .family(egui::FontFamily::Monospace)
                                        .color(muted),
                                );
                            }
                            ui.label(
                                label_text(&format!("ExecutionKind: {}", text.execution))
                                    .color(muted),
                            );
                            if let Some(notice) = notice {
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 4.0;
                                    if ui
                                        .add(
                                            egui::Button::new(
                                                label_text(DISMISS).color(ink(colors.accent_sky)),
                                            )
                                            .min_size(egui::vec2(MIN_TARGET_PX, 18.0))
                                            .frame(false)
                                            .corner_radius(CornerRadius::same(RADIUS_SM)),
                                        )
                                        .clicked()
                                    {
                                        self.notice = None;
                                    }
                                    ui.label(label_text(&notice).color(ink(colors.status_paused)));
                                });
                            }
                        });
                    },
                );
            });
    }

    pub(super) fn focused_app(&self) -> Option<AppKind> {
        let id = self.focused_id()?;
        if self.minimized.contains(&id) {
            return None;
        }
        let Boot::Ready(shell) = &self.boot else {
            return None;
        };
        shell.tag(id).ok().and_then(AppKind::from_tag)
    }

    pub(super) fn workspace(&mut self, ui: &mut egui::Ui) {
        egui::CentralPanel::default()
            .frame(theme::desktop_frame())
            .show(ui, |ui| {
                let full = ui.max_rect();
                let rail_inset = if self.prefs.icon_mode == IconMode::Rail {
                    RAIL_W
                } else {
                    0.0
                };
                let wm_rect = Rect::from_min_max(
                    egui::pos2(
                        (full.left() + rail_inset).min(full.right() - 1.0),
                        full.top(),
                    ),
                    full.max,
                );
                self.sync_bounds(wm_rect.size());
                let placed = self.placed();
                let any_visible = placed
                    .iter()
                    .any(|window| !self.minimized.contains(&window.id));
                self.paint_desktop(ui, full, wm_rect, !any_visible);
                self.snap_preview = None;
                for window in &placed {
                    if self.minimized.contains(&window.id) {
                        continue;
                    }
                    self.paint_window(ui, wm_rect.min, *window, &placed);
                }
                if !ui.input(|input| input.pointer.any_down()) {
                    self.tile_drag = None;
                    self.tile_drop = None;
                }
                self.paint_split_dividers(ui, wm_rect.min);
                self.paint_snap_preview(ui, wm_rect.min);
                self.paint_tile_drop_preview(ui, wm_rect.min, &placed);
                self.paint_toasts(ui);
            });
    }

    fn open_shortcuts(&mut self) {
        if let Some(id) = self.find_tag(dendri_wm::DIALOG_TAG) {
            self.minimized.remove(&id);
            self.focus_id(id);
            return;
        }
        let opened = match &mut self.boot {
            Boot::Ready(shell) => shell.open(320, 200, dendri_wm::DIALOG_TAG),
            Boot::Failed(err) => {
                self.notice = Some(err.clone());
                return;
            }
        };
        match opened {
            Ok(id) => self.focus_id(id),
            Err(err) => self.notice = Some(err.to_string()),
        }
    }

    fn shortcut_panel(&mut self, ui: &mut egui::Ui, id: WindowId) {
        let colors = palette_of(ui);
        let outline = theme::outline_color(&colors);
        let entries = self.keymap.entries();
        egui::Frame::NONE
            .inner_margin(egui::Margin::same(12))
            .show(ui, |ui| {
                ui.label(
                    egui::RichText::new(SHORTCUTS)
                        .font(theme::title_font(ui.ctx()))
                        .color(ink(colors.text_heading)),
                );
                ui.add_space(6.0);
                egui::ScrollArea::vertical()
                    .max_height((ui.available_height() - 36.0).max(80.0))
                    .show(ui, |ui| {
                        for (action, scope, chord) in entries {
                            ui.horizontal(|ui| {
                                ui.label(
                                    label_text(&format!("{} ({scope:?})", action.name()))
                                        .color(ink(colors.text_main)),
                                );
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        egui::Frame::NONE
                                            .fill(ink(colors.bg_panel))
                                            .stroke(Stroke::new(1.0, ink(outline)))
                                            .corner_radius(CornerRadius::same(RADIUS_SM))
                                            .inner_margin(egui::Margin::symmetric(6, 2))
                                            .show(ui, |ui| {
                                                ui.label(
                                                    label_text(&chord.to_string())
                                                        .family(egui::FontFamily::Monospace)
                                                        .color(ink(colors.accent_sky)),
                                                );
                                            });
                                    },
                                );
                            });
                        }
                    });
                ui.add_space(6.0);
                if button(ui, CLOSE_SHORTCUTS).clicked() {
                    self.wm_close(id);
                }
            });
    }

    pub(super) fn placed(&self) -> Vec<Placed> {
        let Boot::Ready(shell) = &self.boot else {
            return Vec::new();
        };
        shell.layout().unwrap_or_default()
    }

    fn window_subtitle(&self, kind: Option<AppKind>, pinned: bool) -> Option<String> {
        if pinned {
            return Some("Pinned".to_owned());
        }
        match kind {
            Some(AppKind::Simulation) => self.session.board_profile().map(str::to_owned),
            Some(AppKind::CodeStudio) => Some(self.session.board_name().to_owned()),
            Some(AppKind::Console) => Some("Serial · Diagnostics".to_owned()),
            Some(AppKind::LadderPlc) => Some("IEC 61131-3 LD".to_owned()),
            Some(AppKind::Grafcet) => Some("IEC 60848 SFC".to_owned()),
            Some(AppKind::Files) => Some("Bundles".to_owned()),
            Some(AppKind::Hmi) => Some("SCADA · IoT".to_owned()),
            Some(AppKind::Copilot) => Some("BYOK · Validated".to_owned()),
            Some(AppKind::Settings) | None => None,
        }
    }

    fn paint_window(
        &mut self,
        ui: &mut egui::Ui,
        origin: Pos2,
        placed: Placed,
        all_placed: &[Placed],
    ) {
        let Some(name) = self.window_name(placed.id) else {
            return;
        };
        let colors = palette_of(ui);
        let outline = theme::outline_color(&colors);
        let kind = self.window_kind(placed.id);
        let subtitle = self.window_subtitle(kind, placed.pinned);
        let focused = self.focused_id() == Some(placed.id);
        let mode = self.current_mode();
        let width = px_f32(placed.rect.w);
        let height = px_f32(placed.rect.h);
        let pos = origin + egui::vec2(px_f32(placed.rect.x), px_f32(placed.rect.y));
        let id = egui::Id::unique(("df-window", placed.id.to_string()));
        let mut clicked_focus = false;
        let mut drag = None;
        let mut resize = None;
        let mut maximize = false;
        let mut minimize = false;
        let mut close = false;
        let mut toggle_float = false;
        let mut pin = false;
        let mut snap = None;
        let mut monocle = false;
        let mut flip_split = false;
        let mut equalize = false;
        let mut swap_dir = None;
        let mut tile_drop_exec = None;
        let split_vertical = self.split_axis(placed.id);
        let monocle_on = self.monocle_on();
        let can_reorganize_tile = mode == Some(Mode::Dwindle)
            && !placed.floating
            && !monocle_on
            && split_vertical.is_some();
        egui::Area::new(id)
            .fixed_pos(pos)
            .order(egui::Order::Middle)
            .constrain(false)
            .movable(false)
            .accessible_name(format!("{name} window"))
            .show(ui.ctx(), |ui| {
                theme::window_frame(&colors, focused, placed.floating).show(ui, |ui| {
                    ui.set_min_size(Vec2::new(width, height));
                    ui.set_max_size(Vec2::new(width, height));
                    let body = Rect::from_min_size(ui.min_rect().min, Vec2::new(width, height));
                    let raise = ui.interact(
                        body,
                        ui.scope_id().with(("raise", placed.id.to_string())),
                        Sense::click(),
                    );
                    if raise.clicked() {
                        clicked_focus = true;
                    }
                    let header_h = if placed.floating {
                        HEADER_FLOAT
                    } else {
                        HEADER_TILE
                    };
                    let header_rect = Rect::from_min_size(body.min, Vec2::new(width, header_h));
                    let body_rect = Rect::from_min_max(
                        egui::pos2(body.left(), body.top() + header_h),
                        body.max,
                    );
                    {
                        let mut header_ui = ui.new_child(
                            egui::UiBuilder::new()
                                .max_rect(header_rect)
                                .layout(egui::Layout::left_to_right(egui::Align::Center)),
                        );
                        header_ui.set_clip_rect(header_rect.intersect(ui.clip_rect()));
                        let ui = &mut header_ui;
                        let header = header_rect;
                        ui.painter().rect_filled(header, 0.0, ink(colors.bg_low));
                        // Full-width titlebar drag target registered before action buttons
                        // so buttons retain click priority while the whole free strip drags.
                        let move_id = ui.scope_id().with(("move", placed.id.to_string()));
                        let move_sense = if placed.floating || can_reorganize_tile {
                            Sense::click_and_drag()
                        } else {
                            Sense::click()
                        };
                        let mut response = ui.interact(header, move_id, move_sense);
                        if placed.floating || can_reorganize_tile {
                            let cursor = if response.dragged() {
                                egui::CursorIcon::Grabbing
                            } else {
                                egui::CursorIcon::Grab
                            };
                            response = response.on_hover_cursor(cursor);
                        }
                        response.widget_info(|| {
                            egui::WidgetInfo::labeled(
                                egui::Role::Button,
                                true,
                                format!("Move {name}"),
                            )
                        });
                        if response.clicked() || response.drag_started() {
                            clicked_focus = true;
                        }
                        if response.double_clicked() {
                            if placed.floating {
                                maximize = true;
                            } else if mode == Some(Mode::Dwindle) {
                                monocle = true;
                            }
                        }
                        if placed.floating {
                            if response.dragged() {
                                let delta = response.drag_delta();
                                drag = Some((px_delta(delta.x), px_delta(delta.y)));
                                self.snap_preview = self.zone_at_pointer(ui, origin);
                            }
                            if response.drag_stopped() {
                                snap = self.zone_at_pointer(ui, origin);
                                self.snap_preview = None;
                            }
                        } else if can_reorganize_tile {
                            if response.drag_started() {
                                self.tile_drag = Some(placed.id);
                            }
                            if response.dragged() {
                                self.tile_drag = Some(placed.id);
                                self.tile_drop =
                                    self.tile_drop_at_pointer(ui, origin, placed.id, all_placed);
                            }
                            if response.drag_stopped() {
                                tile_drop_exec = self
                                    .tile_drop_at_pointer(ui, origin, placed.id, all_placed)
                                    .or(self.tile_drop);
                                self.tile_drag = None;
                                self.tile_drop = None;
                            }
                        }
                        if mode == Some(Mode::Dwindle) && !placed.floating {
                            response.context_menu(|ui| {
                                if split_vertical.is_some() {
                                    if menu_item(ui, "Flip split (H / V)", Some("Super+T"))
                                        .clicked()
                                    {
                                        flip_split = true;
                                    }
                                    if menu_item(ui, "Swap left", None).clicked() {
                                        swap_dir = Some(dendri_wm::Direction::Left);
                                    }
                                    if menu_item(ui, "Swap right", None).clicked() {
                                        swap_dir = Some(dendri_wm::Direction::Right);
                                    }
                                    if menu_item(ui, "Swap up", None).clicked() {
                                        swap_dir = Some(dendri_wm::Direction::Up);
                                    }
                                    if menu_item(ui, "Swap down", None).clicked() {
                                        swap_dir = Some(dendri_wm::Direction::Down);
                                    }
                                    if menu_item(ui, "Equalize splits (50/50)", None).clicked() {
                                        equalize = true;
                                    }
                                    ui.separator();
                                }
                                let mono_item = if monocle_on { "Restore tiles" } else { "Monocle" };
                                if menu_item(ui, mono_item, None).clicked() {
                                    monocle = true;
                                }
                                if menu_item(ui, "Float window", None).clicked() {
                                    toggle_float = true;
                                }
                            });
                        }
                        ui.add_space(8.0);
                        if let Some(app_kind) = kind {
                            let (icon_rect, _) =
                                ui.allocate_exact_size(Vec2::splat(14.0), Sense::hover());
                            let icon_tint = if focused {
                                colors.accent_sky
                            } else {
                                colors.text_muted
                            };
                            super::icons::paint_app_icon(
                                ui.painter(),
                                icon_rect,
                                app_kind,
                                ink(icon_tint),
                            );
                            ui.add_space(2.0);
                        }
                        let title_color = if focused {
                            colors.text_heading
                        } else {
                            colors.text_main
                        };
                        let title_font = theme::title_font(ui.ctx());
                        let galley =
                            ui.painter()
                                .layout_no_wrap(name.clone(), title_font, ink(title_color));
                        let title_size = galley.size();
                        let (title_rect, _) = ui
                            .allocate_exact_size(Vec2::new(title_size.x, header_h), Sense::hover());
                        ui.painter().galley(
                            egui::pos2(
                                title_rect.left(),
                                title_rect.center().y - title_size.y * 0.5,
                            ),
                            galley,
                            ink(title_color),
                        );
                        let sub_min_w = if can_reorganize_tile { 470.0 } else { 400.0 };
                        if let Some(sub) = &subtitle
                            && width >= sub_min_w
                        {
                            let sub_color = if placed.pinned {
                                colors.accent_sky
                            } else {
                                colors.text_muted
                            };
                            let sub_galley = ui.painter().layout_no_wrap(
                                sub.clone(),
                                egui::FontId::new(11.0, egui::FontFamily::Monospace),
                                ink(sub_color),
                            );
                            let sub_size = sub_galley.size();
                            ui.add_space(4.0);
                            let (sub_rect, _) = ui.allocate_exact_size(
                                Vec2::new(sub_size.x, header_h),
                                Sense::hover(),
                            );
                            ui.painter().galley(
                                egui::pos2(sub_rect.left(), sub_rect.center().y - sub_size.y * 0.5),
                                sub_galley,
                                ink(sub_color),
                            );
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.spacing_mut().item_spacing.x = 2.0;
                            ui.add_space(4.0);
                            if glyph_button(
                                ui,
                                &format!("Close {name}"),
                                false,
                                colors.bg_low,
                                colors.text_main,
                                colors.status_fault,
                                paint_close,
                            )
                            .clicked()
                            {
                                close = true;
                            }
                            if placed.floating {
                                let label = if placed.maximized {
                                    format!("Restore {name}")
                                } else {
                                    format!("Maximize {name}")
                                };
                                if glyph_button(
                                    ui,
                                    &label,
                                    false,
                                    colors.bg_low,
                                    colors.text_main,
                                    colors.text_heading,
                                    if placed.maximized {
                                        paint_restore
                                    } else {
                                        paint_maximize
                                    },
                                )
                                .clicked()
                                {
                                    maximize = true;
                                }
                            }
                            if glyph_button(
                                ui,
                                &format!("Minimize {name}"),
                                false,
                                colors.bg_low,
                                colors.text_main,
                                colors.text_heading,
                                paint_minimize,
                            )
                            .clicked()
                            {
                                minimize = true;
                            }
                            if placed.floating {
                                let pin_label = if placed.pinned {
                                    format!("Unpin {name}")
                                } else {
                                    format!("Pin {name}")
                                };
                                let pin_visible = if placed.pinned { "Unpin" } else { "Pin" };
                                if word_button(
                                    ui,
                                    pin_visible,
                                    &pin_label,
                                    colors.bg_low,
                                    placed.pinned,
                                )
                                .clicked()
                                {
                                    pin = true;
                                }
                                let _ = menu_word(
                                    ui,
                                    "Snap",
                                    &format!("Snap {name}"),
                                    colors.bg_low,
                                    |ui| {
                                        for (zone, label) in snap_choices() {
                                            if menu_item(ui, label, None).clicked() {
                                                snap = Some(zone);
                                            }
                                        }
                                    },
                                );
                            }
                            if mode == Some(Mode::Dwindle) && !placed.floating {
                                let label = if monocle_on {
                                    format!("Restore {name}")
                                } else {
                                    format!("Monocle {name}")
                                };
                                let visible = if monocle_on { "Restore" } else { "Monocle" };
                                if word_button(ui, visible, &label, colors.bg_low, monocle_on)
                                    .on_hover_text(if monocle_on {
                                        "Return to tiled layout"
                                    } else {
                                        "Expand this tile to fill the workspace"
                                    })
                                    .clicked()
                                {
                                    monocle = true;
                                }
                                if can_reorganize_tile
                                    && word_button(
                                        ui,
                                        "Flip",
                                        &format!("Flip split {name}"),
                                        colors.bg_low,
                                        false,
                                    )
                                    .on_hover_text(
                                        "Flip split direction (Horizontal / Vertical) · Drag titlebar to move or swap tiles",
                                    )
                                    .clicked()
                                {
                                    flip_split = true;
                                }
                            }
                            if mode == Some(Mode::Dwindle) {
                                let (visible, label) = if placed.floating {
                                    ("Tile", format!("Tile {name}"))
                                } else {
                                    ("Float", format!("Float {name}"))
                                };
                                if tile_pill_button(ui, visible, &label).clicked() {
                                    toggle_float = true;
                                }
                            }
                        });
                        ui.painter().hline(
                            header.x_range(),
                            header.bottom() - 0.5,
                            Stroke::new(1.0, ink(outline)),
                        );
                    }
                    if placed.floating {
                        resize = resize_handles(ui, body, &name);
                    } else if let Some(vertical) = split_vertical {
                        resize = split_handles(ui, body, &name, vertical);
                    }
                    {
                        let mut content_ui = ui.new_child(
                            egui::UiBuilder::new()
                                .max_rect(body_rect)
                                .layout(egui::Layout::top_down(egui::Align::Min)),
                        );
                        content_ui.set_clip_rect(body_rect.intersect(ui.clip_rect()));
                        let ui = &mut content_ui;
                        if kind == Some(AppKind::Simulation) {
                            self.paint_simulation(ui);
                        } else if kind == Some(AppKind::CodeStudio) {
                            self.paint_code(ui);
                        } else if kind == Some(AppKind::Console) {
                            self.paint_console(ui);
                        } else if kind == Some(AppKind::LadderPlc) {
                            self.paint_ladder(ui);
                        } else if kind == Some(AppKind::Grafcet) {
                            self.paint_grafcet(ui);
                        } else if kind == Some(AppKind::Files) {
                            self.paint_files(ui);
                        } else if kind == Some(AppKind::Settings) {
                            self.paint_settings(ui);
                        } else if kind == Some(AppKind::Hmi) {
                            self.paint_hmi(ui);
                        } else if kind == Some(AppKind::Copilot) {
                            self.paint_copilot(ui);
                        } else if self.dialog_window(placed.id) {
                            self.shortcut_panel(ui, placed.id);
                        } else {
                            let _ = ui
                                .allocate_response(Vec2::new(width, MIN_TARGET_PX), Sense::click());
                        }
                    }
                    // Lock outer frame bounds strictly to the WM-assigned window rect.
                    let _ = ui.allocate_rect(body, Sense::hover());
                    if placed.floating && !placed.maximized {
                        paint_resize_grip(ui.painter(), body, ink(outline));
                    }
                });
            });
        if clicked_focus {
            self.raise_window(placed.id);
        }
        if let Some((dx, dy)) = drag {
            self.wm_move(placed.id, dx, dy);
        }
        if let Some((edge, dx, dy)) = resize {
            self.wm(|shell| shell.resize_edge(placed.id, edge, dx, dy));
        }
        if maximize {
            self.wm_maximize(placed.id);
        }
        if monocle {
            self.wm(|shell| shell.toggle_monocle_for(placed.id).map(|_| ()));
        }
        if flip_split {
            self.raise_window(placed.id);
            self.wm(|shell| shell.flip_split(placed.id));
        }
        if equalize {
            self.wm(|shell| shell.equalize_splits());
        }
        if let Some(dir) = swap_dir {
            self.raise_window(placed.id);
            self.wm(|shell| shell.swap_dir(dir));
        }
        if let Some((target_id, zone)) = tile_drop_exec {
            self.wm(|shell| shell.dock_tiled(placed.id, target_id, zone));
        }
        if minimize {
            self.minimize_id(placed.id);
        }
        if close {
            self.minimized.remove(&placed.id);
            self.wm_close(placed.id);
        }
        if toggle_float {
            self.wm_float(placed.id);
        }
        if pin {
            self.wm(|shell| shell.toggle_pin(placed.id).map(|_| ()));
        }
        if let Some(zone) = snap {
            self.wm(|shell| shell.snap(placed.id, zone));
        }
    }

    fn paint_split_dividers(&mut self, ui: &mut egui::Ui, origin: Pos2) {
        if self.tile_drag.is_some() {
            return;
        }
        let handles = self.split_handles();
        if handles.is_empty() {
            return;
        }
        let colors = palette_of(ui);
        let resting_grip = theme::outline_color(&colors);
        let mut move_split: Option<(usize, i32)> = None;
        let mut reset_split: Option<usize> = None;

        for handle in handles {
            let cx = origin.x + px_f32(handle.rect.x) + px_f32(handle.rect.w) * 0.5;
            let cy = origin.y + px_f32(handle.rect.y) + px_f32(handle.rect.h) * 0.5;
            let hit_size = if handle.vertical {
                Vec2::new(
                    px_f32(handle.rect.w).max(8.0),
                    px_f32(handle.rect.h).max(16.0),
                )
            } else {
                Vec2::new(
                    px_f32(handle.rect.w).max(16.0),
                    px_f32(handle.rect.h).max(8.0),
                )
            };
            let hit_rect = Rect::from_center_size(egui::pos2(cx, cy), hit_size);
            let cursor = if handle.vertical {
                egui::CursorIcon::ResizeHorizontal
            } else {
                egui::CursorIcon::ResizeVertical
            };
            egui::Area::new(egui::Id::unique(("df-split", handle.index)))
                .fixed_pos(hit_rect.min)
                .order(egui::Order::Foreground)
                .constrain(false)
                .movable(false)
                .show(ui.ctx(), |ui| {
                    let (rect, response) =
                        ui.allocate_exact_size(hit_rect.size(), Sense::click_and_drag());
                    let response = response
                        .on_hover_cursor(cursor)
                        .on_hover_text("Drag to resize tiles · Double-click to reset 50/50");
                    response.widget_info(|| {
                        egui::WidgetInfo::labeled(
                            egui::Role::Button,
                            true,
                            format!("Resize split {}", handle.index + 1),
                        )
                    });
                    let active = response.hovered() || response.dragged();
                    let bar_rect = if handle.vertical {
                        if active {
                            Rect::from_center_size(
                                rect.center(),
                                Vec2::new(3.0, (rect.height() - 12.0).max(24.0)),
                            )
                        } else {
                            Rect::from_center_size(
                                rect.center(),
                                Vec2::new(2.0, 28.0_f32.min((rect.height() - 16.0).max(8.0))),
                            )
                        }
                    } else if active {
                        Rect::from_center_size(
                            rect.center(),
                            Vec2::new((rect.width() - 12.0).max(24.0), 3.0),
                        )
                    } else {
                        Rect::from_center_size(
                            rect.center(),
                            Vec2::new(28.0_f32.min((rect.width() - 16.0).max(8.0)), 2.0),
                        )
                    };
                    let bar_color = if active {
                        colors.accent_sky
                    } else {
                        resting_grip
                    };
                    ui.painter()
                        .rect_filled(bar_rect, CornerRadius::same(2), ink(bar_color));
                    if response.dragged()
                        && let Some(pointer) = ui.input(|input| input.pointer.interact_pos())
                    {
                        let target = if handle.vertical {
                            super::px_extent((pointer.x - origin.x).max(0.0))
                        } else {
                            super::px_extent((pointer.y - origin.y).max(0.0))
                        };
                        move_split = Some((handle.index, target));
                    }
                    if response.double_clicked() {
                        reset_split = Some(handle.index);
                    }
                });
        }

        if let Some((index, target_pos)) = move_split {
            self.wm(|shell| shell.move_split_to(index, target_pos));
        }
        if let Some(index) = reset_split {
            self.wm(|shell| shell.reset_split(index));
        }
    }

    fn paint_snap_preview(&self, ui: &mut egui::Ui, origin: Pos2) {
        let Some(zone) = self.snap_preview else {
            return;
        };
        let Some((w, h)) = self.last_bounds else {
            return;
        };
        let colors = palette_of(ui);
        let bounds = dendri_wm::Rect { x: 0, y: 0, w, h };
        let rect = dendri_wm::snap_rect(bounds, zone);
        let screen = Rect::from_min_size(
            origin + egui::vec2(px_f32(rect.x), px_f32(rect.y)),
            Vec2::new(px_f32(rect.w), px_f32(rect.h)),
        );
        let painter = ui.ctx().layer_painter(egui::LayerId::new(
            egui::Order::Foreground,
            egui::Id::unique("df-snap-preview"),
        ));
        painter.rect(
            screen,
            CornerRadius::same(RADIUS_SM),
            theme::snap_preview_fill(&colors),
            Stroke::new(2.0, ink(colors.accent_sky)),
            egui::StrokeKind::Inside,
        );
    }

    fn paint_tile_drop_preview(&self, ui: &mut egui::Ui, origin: Pos2, all_placed: &[Placed]) {
        let Some(source_id) = self.tile_drag else {
            return;
        };
        let colors = palette_of(ui);
        let painter = ui.ctx().layer_painter(egui::LayerId::new(
            egui::Order::Foreground,
            egui::Id::unique("df-tile-drop-preview"),
        ));
        if let Some(source) = all_placed.iter().find(|w| w.id == source_id) {
            let src_screen = Rect::from_min_size(
                origin + egui::vec2(px_f32(source.rect.x), px_f32(source.rect.y)),
                Vec2::new(px_f32(source.rect.w), px_f32(source.rect.h)),
            );
            painter.rect_stroke(
                src_screen,
                CornerRadius::same(RADIUS_SM),
                Stroke::new(2.0, ink(colors.accent_cyan)),
                egui::StrokeKind::Inside,
            );
        }
        let Some((target_id, zone)) = self.tile_drop else {
            return;
        };
        let Some(target) = all_placed.iter().find(|w| w.id == target_id) else {
            return;
        };
        let preview = dendri_wm::tile_drop_preview(target.rect, zone);
        let screen = Rect::from_min_size(
            origin + egui::vec2(px_f32(preview.x), px_f32(preview.y)),
            Vec2::new(px_f32(preview.w), px_f32(preview.h)),
        );
        painter.rect(
            screen,
            CornerRadius::same(RADIUS_SM),
            theme::snap_preview_fill(&colors),
            Stroke::new(2.0, ink(colors.accent_sky)),
            egui::StrokeKind::Inside,
        );
        let target_name = self
            .window_name(target_id)
            .unwrap_or_else(|| "tile".to_owned());
        let caption = match zone {
            TileDrop::Swap => format!("Swap with {target_name}"),
            TileDrop::Left => format!("Place left of {target_name}"),
            TileDrop::Right => format!("Place right of {target_name}"),
            TileDrop::Top => format!("Place above {target_name}"),
            TileDrop::Bottom => format!("Place below {target_name}"),
        };
        let galley = painter.layout_no_wrap(
            caption,
            egui::FontId::new(12.0, egui::FontFamily::Proportional),
            ink(colors.text_heading),
        );
        let pill_size = galley.size() + Vec2::new(18.0, 10.0);
        let pill_rect = Rect::from_center_size(screen.center(), pill_size);
        painter.rect(
            pill_rect,
            CornerRadius::same(RADIUS_SM),
            ink(colors.bg_panel),
            Stroke::new(1.0, ink(colors.accent_sky)),
            egui::StrokeKind::Inside,
        );
        painter.galley(
            pill_rect.center() - galley.size() * 0.5,
            galley,
            ink(colors.text_heading),
        );
    }

    fn tile_drop_at_pointer(
        &self,
        ui: &egui::Ui,
        origin: Pos2,
        source: WindowId,
        all_placed: &[Placed],
    ) -> Option<(WindowId, TileDrop)> {
        let pointer = ui.input(|input| input.pointer.interact_pos())?;
        let x = pointer.x - origin.x;
        let y = pointer.y - origin.y;
        if x < 0.0 || y < 0.0 {
            return None;
        }
        let px = super::px_extent(x);
        let py = super::px_extent(y);
        let target = all_placed.iter().rev().find(|item| {
            !item.floating
                && item.id != source
                && !self.minimized.contains(&item.id)
                && px >= item.rect.x
                && px < item.rect.x.saturating_add(item.rect.w)
                && py >= item.rect.y
                && py < item.rect.y.saturating_add(item.rect.h)
        })?;
        Some((target.id, dendri_wm::tile_drop_zone(target.rect, px, py)))
    }

    fn split_handles(&self) -> Vec<SplitHandle> {
        let Boot::Ready(shell) = &self.boot else {
            return Vec::new();
        };
        shell.split_handles().unwrap_or_default()
    }

    fn split_axis(&self, id: WindowId) -> Option<bool> {
        let Boot::Ready(shell) = &self.boot else {
            return None;
        };
        shell.split_vertical(id).ok().flatten()
    }

    fn monocle_on(&self) -> bool {
        let Boot::Ready(shell) = &self.boot else {
            return false;
        };
        shell.monocle().unwrap_or(false)
    }

    fn zone_at_pointer(&self, ui: &egui::Ui, origin: Pos2) -> Option<SnapZone> {
        let (w, h) = self.last_bounds?;
        let pointer = ui.input(|input| input.pointer.interact_pos())?;
        let x = pointer.x - origin.x;
        let y = pointer.y - origin.y;
        if x < 0.0 || y < 0.0 {
            return None;
        }
        dendri_wm::snap_zone_at(
            dendri_wm::Rect { x: 0, y: 0, w, h },
            super::px_extent(x),
            super::px_extent(y),
        )
    }

    fn paint_desktop(&mut self, ui: &mut egui::Ui, rect: Rect, wm_rect: Rect, empty: bool) {
        let colors = palette_of(ui);
        if self.prefs.show_desktop_dots {
            let color = ink(theme::outline_color(&colors));
            let painter = ui.painter();
            let mut x = rect.left() + 24.0;
            while x < rect.right() {
                let mut y = rect.top() + 24.0;
                while y < rect.bottom() {
                    painter.circle_filled(egui::pos2(x, y), 1.0, color);
                    y += 48.0;
                }
                x += 48.0;
            }
        }
        let response = ui.interact(rect, ui.scope_id().with("desktop"), Sense::click());
        response.context_menu(|ui| {
            if menu_item(ui, "Menu open settings", None).clicked() {
                self.perform(Action::OpenSettings);
            }
            if menu_item(ui, "Menu toggle layout", None).clicked() {
                self.perform(Action::ToggleMode);
            }
            if menu_item(ui, "Menu arrange icons", None).clicked() {
                self.prefs.icon_mode = IconMode::Grid;
                self.persist();
            }
            if menu_item(ui, "Menu switch theme", None).clicked() {
                self.prefs.theme = self.prefs.theme.next();
                self.persist();
            }
            ui.separator();
            if menu_item(ui, "Menu new project", None).clicked() {
                self.pending = Some(FileRequest::PickTemplate);
            }
        });
        if empty {
            let ws_num = self.current_workspace().unwrap_or(1);
            let hint = format!(
                "Workspace {ws_num} desktop · Select an app icon or dock item to open it here."
            );
            ui.painter().text(
                wm_rect.center(),
                egui::Align2::CENTER_CENTER,
                hint,
                egui::FontId::new(13.0, egui::FontFamily::Proportional),
                ink(colors.text_muted),
            );
        }
        match self.prefs.icon_mode {
            IconMode::Hidden => {}
            IconMode::Grid => self.desktop_icons(ui, rect.min, false),
            IconMode::Rail => {
                let rail_rect = Rect::from_min_max(
                    rect.min,
                    egui::pos2((rect.left() + RAIL_W).min(rect.right()), rect.bottom()),
                );
                ui.painter()
                    .rect_filled(rail_rect, 0.0, ink(colors.bg_main));
                ui.painter().vline(
                    rail_rect.right() - 0.5,
                    rail_rect.y_range(),
                    Stroke::new(1.0, ink(theme::subtle_outline_color(&colors))),
                );
                self.desktop_icons(ui, rect.min, true);
            }
        }
    }

    fn desktop_icons(&mut self, ui: &mut egui::Ui, origin: Pos2, rail: bool) {
        let colors = palette_of(ui);
        for (index, kind) in AppKind::ALL.iter().copied().enumerate() {
            let slot = u8::try_from(index).unwrap_or(0);
            let offset = if rail {
                egui::vec2(6.0, 10.0 + f32::from(slot) * (CARD_H + 8.0))
            } else {
                let column = f32::from(slot % 4);
                let row = f32::from(slot / 4);
                egui::vec2(16.0 + column * 92.0, 16.0 + row * (CARD_H + 12.0))
            };
            let rect = Rect::from_min_size(origin + offset, Vec2::new(CARD_W, CARD_H));
            let mark = self.icon_mark(kind);
            let response = ui
                .put(
                    rect,
                    egui::Button::new(egui::RichText::new(" ").size(12.0))
                        .min_size(rect.size())
                        .frame(false)
                        .corner_radius(CornerRadius::same(RADIUS_SM)),
                )
                .on_hover_text(format!("{} — {}", kind.name(), app_short_desc(kind)));
            response.widget_info(|| {
                egui::WidgetInfo::labeled(
                    egui::Role::Button,
                    true,
                    format!("Desktop {}", kind.name()),
                )
            });
            paint_desktop_card(ui.painter(), rect, kind, mark, response.hovered(), &colors);
            if response.clicked() || response.double_clicked() {
                self.perform(open_action(kind));
            }
        }
    }

    fn icon_mark(&self, kind: AppKind) -> IconMark {
        let Some(id) = self.find_app(kind) else {
            return IconMark::Closed;
        };
        if self.minimized.contains(&id) {
            IconMark::Minimized
        } else if self.focused_id() == Some(id) {
            IconMark::Focused
        } else {
            IconMark::Running
        }
    }

    fn paint_toasts(&mut self, ui: &mut egui::Ui) {
        if self.toasts.is_empty() {
            return;
        }
        let colors = palette_of(ui);
        let texts: Vec<String> = self.toasts.iter().map(|item| item.text.clone()).collect();
        let reduce_motion = self.prefs.reduce_motion;
        let live = if reduce_motion {
            egui::accesskit::Live::Polite
        } else {
            egui::accesskit::Live::Assertive
        };
        let mut dismissed: Option<usize> = None;
        egui::Area::new(ui.make_persistent_id("toasts"))
            .anchor(egui::Align2::RIGHT_TOP, egui::vec2(-14.0, 50.0))
            .order(egui::Order::Foreground)
            .show(ui.ctx(), |ui| {
                if reduce_motion {
                    ui.style_mut().animation_time = 0.0;
                }
                let frame_res = theme::chrome_frame(false).show(ui, |ui| {
                    let summary = texts.join(". ");
                    let mut marked = false;
                    for (index, toast) in texts.iter().enumerate() {
                        ui.horizontal(|ui| {
                            ui.add_space(4.0);
                            let response = ui.label(label_text(toast).color(ink(colors.text_main)));
                            if !marked {
                                marked = true;
                                ui.ctx().accesskit_node_builder(response.id, |node| {
                                    node.set_role(egui::accesskit::Role::Status);
                                    node.set_live(live);
                                    node.set_label(summary.clone());
                                });
                            }
                            let close = ui.add(
                                egui::Button::new(label_text("×").color(ink(colors.text_muted)))
                                    .frame(false)
                                    .min_size(Vec2::splat(MIN_TARGET_PX))
                                    .corner_radius(CornerRadius::same(RADIUS_SM)),
                            );
                            close.widget_info(|| {
                                egui::WidgetInfo::labeled(egui::Role::Button, true, "Dismiss toast")
                            });
                            if close.clicked() {
                                dismissed = Some(index);
                            }
                        });
                    }
                });
                let bar = Rect::from_min_size(
                    frame_res.response.rect.left_top(),
                    Vec2::new(3.0, frame_res.response.rect.height()),
                );
                ui.painter().rect_filled(
                    bar,
                    CornerRadius::same(RADIUS_SM),
                    ink(colors.accent_sky),
                );
            });
        if let Some(index) = dismissed
            && index < self.toasts.len()
        {
            self.toasts.remove(index);
        }
    }

    pub(super) fn window_kind(&self, id: WindowId) -> Option<AppKind> {
        let Boot::Ready(shell) = &self.boot else {
            return None;
        };
        let tag = shell.tag(id).ok()?;
        AppKind::from_tag(tag)
    }

    fn window_name(&self, id: WindowId) -> Option<String> {
        let Boot::Ready(shell) = &self.boot else {
            return None;
        };
        let tag = shell.tag(id).ok()?;
        if tag == dendri_wm::DIALOG_TAG {
            return Some("Shortcuts".to_owned());
        }
        AppKind::from_tag(tag).map(|kind| kind.name().to_owned())
    }

    fn dialog_window(&self, id: WindowId) -> bool {
        let Boot::Ready(shell) = &self.boot else {
            return false;
        };
        shell.tag(id).ok() == Some(dendri_wm::DIALOG_TAG)
    }

    fn wm_move(&mut self, id: WindowId, dx: i32, dy: i32) {
        self.wm(|shell| shell.move_by(id, dx, dy));
    }

    fn wm_maximize(&mut self, id: WindowId) {
        self.wm(|shell| shell.maximize(id));
    }

    fn wm_close(&mut self, id: WindowId) {
        self.wm(|shell| shell.close(id));
    }

    fn wm_float(&mut self, id: WindowId) {
        self.wm(|shell| shell.toggle_float(id));
    }
}

fn palette_of(ui: &egui::Ui) -> ThemePalette {
    theme::palette_of(ui.ctx())
}

fn ink(color: Color) -> egui::Color32 {
    theme::to_color32(color)
}

fn label_text(text: &str) -> egui::RichText {
    egui::RichText::new(text).size(12.0)
}

fn flat_menu(ui: &mut egui::Ui, title: &str, add_contents: impl FnOnce(&mut egui::Ui)) {
    let colors = palette_of(ui);
    let _ = menu_word(ui, title, title, colors.bg_panel, add_contents);
}

fn menu_word(
    ui: &mut egui::Ui,
    visible: &str,
    access: &str,
    resting: Color,
    add_contents: impl FnOnce(&mut egui::Ui),
) -> egui::Response {
    let colors = palette_of(ui);
    let response = ui
        .scope(|ui| {
            let widgets = &mut ui.style_mut().visuals.widgets;
            widgets.inactive.weak_bg_fill = ink(resting);
            widgets.inactive.bg_fill = ink(resting);
            widgets.inactive.bg_stroke = Stroke::NONE;
            widgets.inactive.fg_stroke = Stroke::new(1.0, ink(colors.text_main));
            widgets.hovered.weak_bg_fill = ink(colors.bg_hover);
            widgets.hovered.bg_fill = ink(colors.bg_hover);
            widgets.hovered.bg_stroke = Stroke::NONE;
            widgets.hovered.fg_stroke = Stroke::new(1.0, ink(colors.text_heading));
            widgets.open.weak_bg_fill = ink(colors.bg_hover);
            widgets.open.bg_fill = ink(colors.bg_hover);
            widgets.open.bg_stroke = Stroke::NONE;
            widgets.open.fg_stroke = Stroke::new(1.0, ink(colors.accent_sky));
            let button = egui::Button::new(label_text(visible))
                .min_size(Vec2::splat(MIN_TARGET_PX))
                .corner_radius(CornerRadius::same(RADIUS_SM));
            egui::menu::MenuButton::from_button(button)
                .ui(ui, add_contents)
                .0
        })
        .inner;
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, access));
    response
}

fn tile_pill_button(ui: &mut egui::Ui, visible: &str, access: &str) -> egui::Response {
    let colors = palette_of(ui);
    let response = ui
        .scope(|ui| {
            let widgets = &mut ui.style_mut().visuals.widgets;
            widgets.inactive.weak_bg_fill = ink(colors.bg_panel);
            widgets.inactive.bg_fill = ink(colors.bg_panel);
            widgets.inactive.bg_stroke = Stroke::new(1.0, ink(colors.accent_sky));
            widgets.hovered.weak_bg_fill = ink(colors.bg_hover);
            widgets.hovered.bg_fill = ink(colors.bg_hover);
            widgets.hovered.bg_stroke = Stroke::new(1.0, ink(colors.accent_sky));
            ui.add(
                egui::Button::new(label_text(visible).color(ink(colors.accent_sky)))
                    .min_size(Vec2::new(MIN_TARGET_PX, 20.0))
                    .corner_radius(CornerRadius::same(RADIUS_SM)),
            )
        })
        .inner;
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, access));
    response
}

fn word_button(
    ui: &mut egui::Ui,
    visible: &str,
    access: &str,
    resting: Color,
    accent: bool,
) -> egui::Response {
    let colors = palette_of(ui);
    let fg = if accent {
        colors.accent_sky
    } else {
        colors.text_main
    };
    let response = ui
        .scope(|ui| {
            let widgets = &mut ui.style_mut().visuals.widgets;
            widgets.inactive.weak_bg_fill = ink(resting);
            widgets.inactive.bg_fill = ink(resting);
            widgets.inactive.bg_stroke = Stroke::NONE;
            widgets.hovered.weak_bg_fill = ink(colors.bg_hover);
            widgets.hovered.bg_fill = ink(colors.bg_hover);
            widgets.hovered.bg_stroke = Stroke::NONE;
            ui.add(
                egui::Button::new(label_text(visible).color(ink(fg)))
                    .min_size(Vec2::new(MIN_TARGET_PX, MIN_TARGET_PX))
                    .corner_radius(CornerRadius::same(RADIUS_SM)),
            )
        })
        .inner;
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, access));
    response
}

fn segmented_container(ui: &mut egui::Ui, add_contents: impl FnOnce(&mut egui::Ui)) {
    let colors = palette_of(ui);
    let outline = theme::outline_color(&colors);
    egui::Frame::NONE
        .fill(ink(colors.bg_panel))
        .stroke(Stroke::new(1.0, ink(outline)))
        .corner_radius(CornerRadius::same(RADIUS_SM))
        .inner_margin(egui::Margin::ZERO)
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                add_contents(ui);
            });
        });
}

fn segment_button(ui: &mut egui::Ui, visible: &str, access: &str, on: bool) -> egui::Response {
    let colors = palette_of(ui);
    let text = if on {
        label_text(visible).strong().color(ink(colors.accent_sky))
    } else {
        label_text(visible).color(ink(colors.text_main))
    };
    let fill = if on { colors.bg_hover } else { colors.bg_panel };
    let response = ui
        .scope(|ui| {
            let widgets = &mut ui.style_mut().visuals.widgets;
            widgets.inactive.weak_bg_fill = ink(fill);
            widgets.inactive.bg_fill = ink(fill);
            widgets.inactive.bg_stroke = Stroke::NONE;
            widgets.hovered.weak_bg_fill = ink(colors.bg_hover);
            widgets.hovered.bg_fill = ink(colors.bg_hover);
            widgets.hovered.bg_stroke = Stroke::NONE;
            ui.add(
                egui::Button::new(text)
                    .min_size(Vec2::new(MIN_TARGET_PX, MIN_TARGET_PX))
                    .corner_radius(CornerRadius::ZERO),
            )
        })
        .inner;
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, access));
    response
}

/// Unified Dock chip matching `DockBar.tsx`: `[14px SVG icon] [Name] [status dot]`.
/// Exposes AccessKit label `"Open <Name>"` while painting the clean short app title.
fn dock_app_chip(ui: &mut egui::Ui, kind: AppKind, mark: IconMark) -> egui::Response {
    let colors = palette_of(ui);
    let outline = theme::outline_color(&colors);
    let focused = matches!(mark, IconMark::Focused);
    let open = !matches!(mark, IconMark::Closed);
    let font = if focused {
        theme::title_font(ui.ctx())
    } else {
        egui::FontId::new(12.0, egui::FontFamily::Proportional)
    };
    let text_color = if focused {
        colors.text_heading
    } else if open {
        colors.text_main
    } else {
        colors.text_muted
    };
    let galley = ui
        .painter()
        .layout_no_wrap(kind.name().to_owned(), font, ink(text_color));
    let dot_space = if open { 12.0 } else { 0.0 };
    let chip_w = (8.0 + 14.0 + 6.0 + galley.size().x + dot_space + 8.0).max(MIN_TARGET_PX);
    let response = ui
        .add(
            egui::Button::new(" ")
                .min_size(Vec2::new(chip_w, MIN_TARGET_PX))
                .frame(false)
                .corner_radius(CornerRadius::same(RADIUS_SM)),
        )
        .on_hover_text(format!("{} — {}", kind.name(), app_short_desc(kind)));
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::Role::Button, true, format!("Open {}", kind.name()))
    });

    let rect = response.rect;
    let fill = if response.hovered() {
        colors.bg_hover
    } else if focused {
        colors.bg_low
    } else {
        colors.bg_panel
    };
    let stroke_color = if focused { colors.accent_sky } else { outline };
    let painter = ui.painter();
    painter.rect(
        rect,
        CornerRadius::same(RADIUS_SM),
        ink(fill),
        Stroke::new(1.0, ink(stroke_color)),
        egui::StrokeKind::Inside,
    );
    let icon_rect = Rect::from_center_size(
        egui::pos2(rect.left() + 8.0 + 7.0, rect.center().y),
        Vec2::splat(14.0),
    );
    let icon_color = if focused {
        colors.accent_sky
    } else if open || response.hovered() {
        colors.text_heading
    } else {
        colors.text_muted
    };
    super::icons::paint_app_icon(painter, icon_rect, kind, ink(icon_color));

    let text_pos = egui::pos2(
        icon_rect.right() + 6.0,
        rect.center().y - galley.size().y * 0.5,
    );
    let drawn_text_color = if response.hovered() {
        colors.text_heading
    } else {
        text_color
    };
    painter.galley(text_pos, galley, ink(drawn_text_color));

    if open {
        let dot_color = match mark {
            IconMark::Minimized => colors.status_paused,
            IconMark::Running | IconMark::Focused => colors.status_running,
            IconMark::Closed => colors.text_muted,
        };
        painter.circle_filled(
            egui::pos2(rect.right() - 8.0, rect.center().y),
            3.0,
            ink(dot_color),
        );
    }
    response
}

fn glyph_button(
    ui: &mut egui::Ui,
    access: &str,
    pressed: bool,
    resting: Color,
    fg: Color,
    hover_fg: Color,
    draw: impl FnOnce(&egui::Painter, Rect, egui::Color32),
) -> egui::Response {
    let colors = palette_of(ui);
    let outline = theme::outline_color(&colors);
    let fill = if pressed { colors.bg_hover } else { resting };
    let stroke = if pressed {
        Stroke::new(1.0, ink(outline))
    } else {
        Stroke::NONE
    };
    let response = ui
        .scope(|ui| {
            let widgets = &mut ui.style_mut().visuals.widgets;
            widgets.inactive.weak_bg_fill = ink(fill);
            widgets.inactive.bg_fill = ink(fill);
            widgets.inactive.bg_stroke = stroke;
            widgets.hovered.weak_bg_fill = ink(colors.bg_hover);
            widgets.hovered.bg_fill = ink(colors.bg_hover);
            widgets.hovered.bg_stroke = if pressed { stroke } else { Stroke::NONE };
            ui.add(
                egui::Button::new(egui::RichText::new(" ").size(12.0).color(ink(fill)))
                    .min_size(Vec2::splat(MIN_TARGET_PX))
                    .corner_radius(CornerRadius::same(RADIUS_SM)),
            )
        })
        .inner;
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, access));
    let color = if response.hovered() { hover_fg } else { fg };
    let glyph = Rect::from_center_size(response.rect.center(), Vec2::splat(14.0));
    draw(ui.painter(), glyph, ink(color));
    response
}

fn vrule(ui: &mut egui::Ui) {
    let colors = palette_of(ui);
    let outline = theme::outline_color(&colors);
    let (rect, _) = ui.allocate_exact_size(egui::vec2(1.0, 20.0), Sense::hover());
    ui.painter().vline(
        rect.center().x,
        rect.y_range(),
        Stroke::new(1.0, ink(outline)),
    );
}

fn paint_play(painter: &egui::Painter, rect: Rect, color: egui::Color32) {
    let stroke = Stroke::new(1.5, color);
    let center = rect.center();
    let a = center + egui::vec2(-4.0, -5.0);
    let b = center + egui::vec2(5.0, 0.0);
    let c = center + egui::vec2(-4.0, 5.0);
    painter.line_segment([a, b], stroke);
    painter.line_segment([b, c], stroke);
    painter.line_segment([c, a], stroke);
}

fn paint_pause(painter: &egui::Painter, rect: Rect, color: egui::Color32) {
    let stroke = Stroke::new(1.5, color);
    let center = rect.center();
    painter.line_segment(
        [
            center + egui::vec2(-3.0, -5.0),
            center + egui::vec2(-3.0, 5.0),
        ],
        stroke,
    );
    painter.line_segment(
        [
            center + egui::vec2(3.0, -5.0),
            center + egui::vec2(3.0, 5.0),
        ],
        stroke,
    );
}

fn paint_step(painter: &egui::Painter, rect: Rect, color: egui::Color32) {
    let stroke = Stroke::new(1.5, color);
    let center = rect.center();
    let a = center + egui::vec2(-5.0, -5.0);
    let b = center + egui::vec2(2.0, 0.0);
    let c = center + egui::vec2(-5.0, 5.0);
    painter.line_segment([a, b], stroke);
    painter.line_segment([b, c], stroke);
    painter.line_segment([c, a], stroke);
    painter.line_segment(
        [
            center + egui::vec2(5.0, -5.0),
            center + egui::vec2(5.0, 5.0),
        ],
        stroke,
    );
}

fn paint_stop(painter: &egui::Painter, rect: Rect, color: egui::Color32) {
    let square = Rect::from_center_size(rect.center(), Vec2::splat(9.0));
    painter.rect_filled(square, CornerRadius::same(1), color);
}

fn paint_hamburger(painter: &egui::Painter, rect: Rect, color: egui::Color32) {
    let stroke = Stroke::new(1.6, color);
    let center = rect.center();
    for dy in [-4.0, 0.0, 4.0] {
        painter.line_segment(
            [center + egui::vec2(-5.5, dy), center + egui::vec2(5.5, dy)],
            stroke,
        );
    }
}

fn paint_reset(painter: &egui::Painter, rect: Rect, color: egui::Color32) {
    let stroke = Stroke::new(1.5, color);
    painter.circle_stroke(rect.center(), 5.0, stroke);
    let tip = rect.center() + egui::vec2(-5.0, -2.0);
    painter.line_segment([tip, tip + egui::vec2(0.0, -4.0)], stroke);
    painter.line_segment([tip, tip + egui::vec2(4.0, 0.0)], stroke);
}

fn paint_minimize(painter: &egui::Painter, rect: Rect, color: egui::Color32) {
    let stroke = Stroke::new(1.5, color);
    let center = rect.center();
    painter.line_segment(
        [
            center + egui::vec2(-5.0, 4.0),
            center + egui::vec2(5.0, 4.0),
        ],
        stroke,
    );
}

fn paint_maximize(painter: &egui::Painter, rect: Rect, color: egui::Color32) {
    let box_rect = Rect::from_center_size(rect.center(), Vec2::splat(10.0));
    painter.rect_stroke(
        box_rect,
        0.0,
        Stroke::new(1.5, color),
        egui::StrokeKind::Inside,
    );
}

fn paint_restore(painter: &egui::Painter, rect: Rect, color: egui::Color32) {
    let stroke = Stroke::new(1.4, color);
    let front = Rect::from_center_size(rect.center() + egui::vec2(-1.5, 1.5), Vec2::splat(8.0));
    let back_top_left = front.left_top() + egui::vec2(2.5, -2.5);
    let back_top_right = front.right_top() + egui::vec2(2.5, -2.5);
    let back_bottom_right = front.right_bottom() + egui::vec2(2.5, -2.5);
    painter.rect_stroke(front, 0.0, stroke, egui::StrokeKind::Inside);
    painter.line_segment([back_top_left, back_top_right], stroke);
    painter.line_segment([back_top_right, back_bottom_right], stroke);
}

fn paint_close(painter: &egui::Painter, rect: Rect, color: egui::Color32) {
    let stroke = Stroke::new(1.5, color);
    let center = rect.center();
    painter.line_segment(
        [
            center + egui::vec2(-4.0, -4.0),
            center + egui::vec2(4.0, 4.0),
        ],
        stroke,
    );
    painter.line_segment(
        [
            center + egui::vec2(4.0, -4.0),
            center + egui::vec2(-4.0, 4.0),
        ],
        stroke,
    );
}

fn paint_resize_grip(painter: &egui::Painter, body: Rect, color: egui::Color32) {
    let stroke = Stroke::new(1.2, color);
    let br = body.right_bottom();
    painter.line_segment(
        [br + egui::vec2(-10.0, -2.0), br + egui::vec2(-2.0, -10.0)],
        stroke,
    );
    painter.line_segment(
        [br + egui::vec2(-6.0, -2.0), br + egui::vec2(-2.0, -6.0)],
        stroke,
    );
}

fn px_f32(value: i32) -> f32 {
    let clamped = value.clamp(0, 8192);
    match u16::try_from(clamped) {
        Ok(value) => f32::from(value),
        Err(_) => 0.0,
    }
}

fn open_action(kind: AppKind) -> Action {
    match kind {
        AppKind::Simulation => Action::OpenSimulation,
        AppKind::CodeStudio => Action::OpenCodeStudio,
        AppKind::Console => Action::OpenConsole,
        AppKind::LadderPlc => Action::OpenLadderPlc,
        AppKind::Grafcet => Action::OpenGrafcet,
        AppKind::Files => Action::OpenFiles,
        AppKind::Settings => Action::OpenSettings,
        AppKind::Hmi => Action::OpenHmi,
        AppKind::Copilot => Action::OpenCopilot,
    }
}

#[derive(Clone, Copy)]
enum IconMark {
    Closed,
    Running,
    Minimized,
    Focused,
}

fn paint_desktop_card(
    painter: &egui::Painter,
    rect: Rect,
    kind: AppKind,
    mark: IconMark,
    hovered: bool,
    colors: &ThemePalette,
) {
    let outline = theme::outline_color(colors);
    let (fill, stroke, text) = match mark {
        IconMark::Focused => (
            colors.bg_hover,
            Some(colors.accent_sky),
            colors.text_heading,
        ),
        IconMark::Running | IconMark::Minimized if hovered => (
            colors.bg_hover,
            Some(colors.border_subtle),
            colors.text_heading,
        ),
        IconMark::Running | IconMark::Minimized => (colors.bg_low, Some(outline), colors.text_main),
        IconMark::Closed if hovered => (colors.bg_hover, Some(outline), colors.text_heading),
        IconMark::Closed => (colors.bg_surface, None, colors.text_muted),
    };
    let radius = CornerRadius::same(RADIUS_SM);
    painter.rect_filled(rect, radius, ink(fill));
    if let Some(border) = stroke {
        painter.rect_stroke(
            rect,
            radius,
            Stroke::new(1.0, ink(border)),
            egui::StrokeKind::Inside,
        );
    }
    let glyph = Rect::from_center_size(
        egui::pos2(rect.center().x, rect.top() + 8.0 + GLYPH / 2.0),
        Vec2::splat(GLYPH),
    );
    let glyph_stroke = if matches!(mark, IconMark::Focused) {
        colors.accent_sky
    } else {
        outline
    };
    painter.rect(
        glyph,
        radius,
        ink(colors.bg_panel),
        Stroke::new(1.0, ink(glyph_stroke)),
        egui::StrokeKind::Inside,
    );
    let glyph_ink = match mark {
        IconMark::Focused => colors.accent_sky,
        IconMark::Running | IconMark::Minimized if hovered => colors.accent_sky,
        IconMark::Running | IconMark::Minimized => colors.accent_cyan,
        IconMark::Closed if hovered => colors.accent_sky,
        IconMark::Closed => colors.text_muted,
    };
    super::icons::paint_app_icon(painter, glyph.shrink(7.0), kind, ink(glyph_ink));
    painter.text(
        egui::pos2(rect.center().x, glyph.bottom() + 13.0),
        egui::Align2::CENTER_CENTER,
        kind.name(),
        egui::FontId::new(12.0, egui::FontFamily::Proportional),
        ink(text),
    );
    let dot = match mark {
        IconMark::Closed => None,
        IconMark::Minimized => Some(colors.status_paused),
        IconMark::Running | IconMark::Focused => Some(colors.status_running),
    };
    if let Some(dot) = dot {
        painter.circle_filled(rect.right_top() + egui::vec2(-6.0, 6.0), 3.0, ink(dot));
    }
}

fn drag_handle(
    ui: &mut egui::Ui,
    salt: (&str, &str),
    rect: Rect,
    label: &str,
    cursor: egui::CursorIcon,
) -> Option<(i32, i32)> {
    let response = ui
        .interact(rect, ui.scope_id().with(salt), Sense::drag())
        .on_hover_cursor(cursor);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
    if response.dragged() {
        let delta = response.drag_delta();
        Some((px_delta(delta.x), px_delta(delta.y)))
    } else {
        None
    }
}

fn resize_handles(
    ui: &mut egui::Ui,
    body: Rect,
    name: &str,
) -> Option<(dendri_wm::ResizeEdge, i32, i32)> {
    // Thin invisible perimeter handles that never cover header buttons or window content.
    let edge = 5.0;
    let top_edge = 4.0;
    let corner = 12.0;
    let top_corner = 6.0;
    let span_top_w = (body.width() - top_corner * 2.0).max(edge);
    let span_bottom_w = (body.width() - corner * 2.0).max(edge);
    let span_h = (body.height() - top_corner - corner).max(edge);
    let handles = [
        (
            dendri_wm::ResizeEdge::Top,
            Rect::from_min_size(
                body.left_top() + egui::vec2(top_corner, 0.0),
                Vec2::new(span_top_w, top_edge),
            ),
            "top",
            egui::CursorIcon::ResizeVertical,
        ),
        (
            dendri_wm::ResizeEdge::Bottom,
            Rect::from_min_size(
                body.left_bottom() + egui::vec2(corner, -edge),
                Vec2::new(span_bottom_w, edge),
            ),
            "bottom",
            egui::CursorIcon::ResizeVertical,
        ),
        (
            dendri_wm::ResizeEdge::Left,
            Rect::from_min_size(
                body.left_top() + egui::vec2(0.0, top_corner),
                Vec2::new(edge, span_h),
            ),
            "left",
            egui::CursorIcon::ResizeHorizontal,
        ),
        (
            dendri_wm::ResizeEdge::Right,
            Rect::from_min_size(
                body.right_top() + egui::vec2(-edge, top_corner),
                Vec2::new(edge, span_h),
            ),
            "right",
            egui::CursorIcon::ResizeHorizontal,
        ),
        (
            dendri_wm::ResizeEdge::TopLeft,
            Rect::from_min_size(body.left_top(), Vec2::splat(top_corner)),
            "top left",
            egui::CursorIcon::ResizeNwSe,
        ),
        (
            dendri_wm::ResizeEdge::TopRight,
            Rect::from_min_size(
                body.right_top() + egui::vec2(-top_corner, 0.0),
                Vec2::splat(top_corner),
            ),
            "top right",
            egui::CursorIcon::ResizeNeSw,
        ),
        (
            dendri_wm::ResizeEdge::BottomLeft,
            Rect::from_min_size(
                body.left_bottom() + egui::vec2(0.0, -corner),
                Vec2::splat(corner),
            ),
            "bottom left",
            egui::CursorIcon::ResizeNeSw,
        ),
        (
            dendri_wm::ResizeEdge::BottomRight,
            Rect::from_min_size(
                body.right_bottom() + egui::vec2(-corner, -corner),
                Vec2::splat(corner),
            ),
            "bottom right",
            egui::CursorIcon::ResizeNwSe,
        ),
    ];
    let mut found = None;
    for (edge_kind, rect, label, cursor) in handles {
        if let Some((dx, dy)) = drag_handle(
            ui,
            ("resize", label),
            rect,
            &format!("Resize {name} {label}"),
            cursor,
        ) {
            found = Some((edge_kind, dx, dy));
        }
    }
    found
}

fn split_handles(
    ui: &mut egui::Ui,
    body: Rect,
    name: &str,
    vertical: bool,
) -> Option<(dendri_wm::ResizeEdge, i32, i32)> {
    let edge = 5.0;
    let mut found = None;
    if vertical {
        let left = Rect::from_min_size(body.left_top(), Vec2::new(edge, body.height()));
        let right = Rect::from_min_size(
            body.right_top() + egui::vec2(-edge, 0.0),
            Vec2::new(edge, body.height()),
        );
        if let Some((dx, dy)) = drag_handle(
            ui,
            ("split", "left"),
            left,
            &format!("Resize {name} left"),
            egui::CursorIcon::ResizeHorizontal,
        ) {
            found = Some((dendri_wm::ResizeEdge::Left, dx, dy));
        }
        if let Some((dx, dy)) = drag_handle(
            ui,
            ("split", "right"),
            right,
            &format!("Resize {name} right"),
            egui::CursorIcon::ResizeHorizontal,
        ) {
            found = Some((dendri_wm::ResizeEdge::Right, dx, dy));
        }
    } else {
        let top = Rect::from_min_size(body.left_top(), Vec2::new(body.width(), 4.0));
        let bottom = Rect::from_min_size(
            body.left_bottom() + egui::vec2(0.0, -edge),
            Vec2::new(body.width(), edge),
        );
        if let Some((dx, dy)) = drag_handle(
            ui,
            ("split", "top"),
            top,
            &format!("Resize {name} top"),
            egui::CursorIcon::ResizeVertical,
        ) {
            found = Some((dendri_wm::ResizeEdge::Top, dx, dy));
        }
        if let Some((dx, dy)) = drag_handle(
            ui,
            ("split", "bottom"),
            bottom,
            &format!("Resize {name} bottom"),
            egui::CursorIcon::ResizeVertical,
        ) {
            found = Some((dendri_wm::ResizeEdge::Bottom, dx, dy));
        }
    }
    found
}

fn snap_choices() -> [(SnapZone, &'static str); 9] {
    [
        (SnapZone::LeftHalf, "Snap left"),
        (SnapZone::RightHalf, "Snap right"),
        (SnapZone::TopHalf, "Snap top"),
        (SnapZone::BottomHalf, "Snap bottom"),
        (SnapZone::TopLeft, "Snap top left"),
        (SnapZone::TopRight, "Snap top right"),
        (SnapZone::BottomLeft, "Snap bottom left"),
        (SnapZone::BottomRight, "Snap bottom right"),
        (SnapZone::Maximize, "Snap maximize"),
    ]
}
