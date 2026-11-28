//! Settings window (`F8`), styled to match the Slate-A11Y OS shell.

use super::{Boot, DendriEditorApp};
use crate::keymap::{Action, Chord, Keymap};
use crate::prefs::{IconMode, StartupBehavior};
use crate::theme::{self, MIN_TARGET_PX, RADIUS_SM};
use dendri_theme::{Color, ThemeMode, ThemePalette};
use dendri_wm::{Mode, workspace_id};
use egui::{CornerRadius, Rect, Sense, Stroke, Vec2};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum SettingsPage {
    Appearance,
    Desktop,
    Shortcuts,
    Startup,
    System,
}

impl SettingsPage {
    const fn title(self) -> &'static str {
        match self {
            Self::Appearance => "Appearance & Theme",
            Self::Desktop => "Desktop & Windows",
            Self::Shortcuts => "Keyboard Shortcuts",
            Self::Startup => "Startup & Workspace",
            Self::System => "System & Assets",
        }
    }

    const fn subtitle(self) -> &'static str {
        match self {
            Self::Appearance => "Theme polarity, canvas pairing, typography scale, and motion.",
            Self::Desktop => {
                "Per-workspace layout modes, dwindle gaps, desktop icons, and snap zones."
            }
            Self::Shortcuts => "Inspect bindings and rebind shell or editor chords safely.",
            Self::Startup => "Choose launch behavior, workspace roots, and backup retention.",
            Self::System => {
                "Resolved runtime asset root, focused hardware profile, and project packs."
            }
        }
    }
}

fn ink(color: Color) -> egui::Color32 {
    theme::to_color32(color)
}

fn choice(ui: &mut egui::Ui, label: &str) -> egui::Response {
    ui.add(
        egui::Button::new(label)
            .min_size(Vec2::splat(MIN_TARGET_PX))
            .corner_radius(CornerRadius::same(RADIUS_SM)),
    )
}

fn primary_choice(ui: &mut egui::Ui, label: &str, colors: &ThemePalette) -> egui::Response {
    theme::primary_button(ui, label, colors)
}

fn pill_toggle(ui: &mut egui::Ui, label: &str, on: bool, colors: &ThemePalette) -> egui::Response {
    let outline = theme::outline_color(colors);
    let fill = if on {
        theme::accent_tint(colors.accent_sky, 28)
    } else {
        ink(colors.bg_panel)
    };
    let stroke = if on { colors.accent_sky } else { outline };
    let text = if on {
        egui::RichText::new(label)
            .size(12.0)
            .strong()
            .color(ink(colors.accent_sky))
    } else {
        egui::RichText::new(label)
            .size(12.0)
            .color(ink(colors.text_main))
    };
    let prev_inactive = ui.style().visuals.widgets.inactive;
    let prev_hovered = ui.style().visuals.widgets.hovered;
    {
        let widgets = &mut ui.style_mut().visuals.widgets;
        widgets.inactive.weak_bg_fill = fill;
        widgets.inactive.bg_fill = fill;
        widgets.inactive.bg_stroke = Stroke::new(1.0, ink(stroke));
        widgets.hovered.weak_bg_fill = ink(colors.bg_hover);
        widgets.hovered.bg_fill = ink(colors.bg_hover);
        widgets.hovered.bg_stroke = Stroke::new(1.0, ink(colors.accent_sky));
    }
    let response = ui.add(
        egui::Button::new(text)
            .wrap_mode(egui::TextWrapMode::Extend)
            .min_size(Vec2::new(MIN_TARGET_PX, MIN_TARGET_PX))
            .corner_radius(CornerRadius::same(RADIUS_SM)),
    );
    {
        let widgets = &mut ui.style_mut().visuals.widgets;
        widgets.inactive = prev_inactive;
        widgets.hovered = prev_hovered;
    }
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, label));
    response
}

fn page_button(
    ui: &mut egui::Ui,
    label: &str,
    on: bool,
    width: f32,
    colors: &ThemePalette,
) -> egui::Response {
    let fill = if on { colors.bg_hover } else { colors.bg_low };
    let text = if on {
        egui::RichText::new(label)
            .size(12.0)
            .strong()
            .color(ink(colors.text_heading))
    } else {
        egui::RichText::new(label)
            .size(12.0)
            .color(ink(colors.text_main))
    };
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
                    .selected(on)
                    .min_size(Vec2::new(width, 28.0))
                    .corner_radius(CornerRadius::same(RADIUS_SM)),
            )
        })
        .inner;
    if on {
        let bar = egui::Rect::from_min_size(
            response.rect.left_top() + egui::vec2(0.0, 4.0),
            Vec2::new(3.0, (response.rect.height() - 8.0).max(4.0)),
        );
        ui.painter()
            .rect_filled(bar, CornerRadius::same(2), ink(colors.accent_sky));
    }
    response
}

fn section_card(
    ui: &mut egui::Ui,
    title: &str,
    colors: &ThemePalette,
    body: impl FnOnce(&mut egui::Ui),
) {
    let card_w = (ui.available_width() - 24.0).max(160.0);
    theme::card_frame(colors).show(ui, |ui| {
        ui.set_min_width(card_w);
        ui.set_max_width(card_w);
        ui.label(
            egui::RichText::new(title)
                .size(12.0)
                .strong()
                .color(ink(colors.text_heading)),
        );
        ui.add_space(6.0);
        body(ui);
    });
    ui.add_space(8.0);
}

impl DendriEditorApp {
    pub(super) fn paint_settings(&mut self, ui: &mut egui::Ui) {
        let colors = theme::palette_of(ui.ctx());
        let outline = theme::outline_color(&colors);
        let page = self.settings_page;
        let full = ui.max_rect();
        let nav_outer_w = (full.width() * 0.28)
            .clamp(140.0, 196.0)
            .min(full.width() * 0.42);
        let nav_inner_w = (nav_outer_w - 20.0).max(100.0);

        let nav_rect = Rect::from_min_size(full.min, Vec2::new(nav_outer_w, full.height()));
        let content_rect = Rect::from_min_max(egui::pos2(nav_rect.right(), full.top()), full.max);

        // Left navigation rail (strictly vertical & clipped).
        theme::clipped_pane(ui, nav_rect, colors.bg_low, egui::Margin::same(10), |ui| {
            ui.spacing_mut().item_spacing.y = 4.0;
            theme::section_label(ui, "SETTINGS", &colors);
            ui.add_space(4.0);
            for (candidate, label) in [
                (SettingsPage::Appearance, "Appearance"),
                (SettingsPage::Desktop, "Desktop and windows"),
                (SettingsPage::Shortcuts, "Shortcuts"),
                (SettingsPage::Startup, "Startup and workspace"),
                (SettingsPage::System, "System and assets"),
            ] {
                if page_button(ui, label, page == candidate, nav_inner_w, &colors).clicked() {
                    self.settings_page = candidate;
                }
            }
        });
        ui.painter().vline(
            nav_rect.right() - 0.5,
            nav_rect.y_range(),
            Stroke::new(1.0, ink(outline)),
        );

        // Right scrollable settings content (strictly vertical & clipped).
        theme::clipped_pane(
            ui,
            content_rect,
            colors.bg_surface,
            egui::Margin::same(14),
            |ui| {
                let inner_w = (content_rect.width() - 28.0).max(120.0);
                egui::ScrollArea::vertical()
                    .id_salt("settings-page")
                    .max_height(ui.available_height().max(60.0))
                    .show(ui, |ui| {
                        ui.set_width(inner_w);
                        ui.label(
                            egui::RichText::new(page.title())
                                .size(16.0)
                                .strong()
                                .color(ink(colors.text_heading)),
                        );
                        ui.label(
                            egui::RichText::new(page.subtitle())
                                .size(12.0)
                                .color(ink(colors.text_muted)),
                        );
                        ui.add_space(10.0);
                        match page {
                            SettingsPage::Appearance => self.paint_appearance(ui, &colors),
                            SettingsPage::Desktop => self.paint_desktop_settings(ui, &colors),
                            SettingsPage::Shortcuts => self.paint_shortcuts(ui, &colors),
                            SettingsPage::Startup => self.paint_startup(ui, &colors),
                            SettingsPage::System => self.paint_system(ui, &colors),
                        }
                    });
            },
        );
        let _ = ui.allocate_rect(full, Sense::hover());
    }

    fn paint_appearance(&mut self, ui: &mut egui::Ui, colors: &ThemePalette) {
        section_card(ui, "Theme polarity (Slate-A11Y)", colors, |ui| {
            ui.horizontal_wrapped(|ui| {
                for (mode, label) in [
                    (ThemeMode::System, "Theme system"),
                    (ThemeMode::Light, "Theme light"),
                    (ThemeMode::Dark, "Theme dark"),
                ] {
                    if pill_toggle(ui, label, self.prefs.theme == mode, colors).clicked() {
                        self.prefs.theme = mode;
                        self.persist();
                    }
                }
            });
            ui.add_space(6.0);
            let mut follows = self.prefs.canvas_follows_theme;
            if ui.checkbox(&mut follows, "Canvas follows theme").changed() {
                self.prefs.canvas_follows_theme = follows;
                self.persist();
            }
        });

        section_card(ui, "Typography & motion", colors, |ui| {
            let mut scale = self.prefs.font_scale;
            if ui
                .add(
                    egui::Slider::new(&mut scale, 75..=160)
                        .suffix("%")
                        .text("Font scale"),
                )
                .changed()
            {
                self.prefs.font_scale = scale;
                self.persist();
            }
            ui.add_space(4.0);
            let mut reduce = self.prefs.reduce_motion;
            if ui.checkbox(&mut reduce, "Reduce motion").changed() {
                self.prefs.reduce_motion = reduce;
                self.persist();
            }
        });

        section_card(ui, "Runtime fonts (assets/fonts/)", colors, |ui| {
            let fonts = font_files(ui.ctx());
            if fonts.is_empty() {
                ui.label(
                    egui::RichText::new("assets/fonts is empty")
                        .size(12.0)
                        .color(ink(colors.text_muted)),
                );
            } else {
                for name in fonts {
                    ui.label(
                        egui::RichText::new(format!("Font file {name}"))
                            .size(12.0)
                            .family(egui::FontFamily::Monospace)
                            .color(ink(colors.text_main)),
                    );
                }
            }
        });
    }

    fn paint_desktop_settings(&mut self, ui: &mut egui::Ui, colors: &ThemePalette) {
        let outline = theme::outline_color(colors);
        section_card(ui, "Workspaces & layout mode", colors, |ui| {
            let modes = self.listed_modes();
            for (n, mode) in modes {
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        egui::RichText::new(format!("WS {n}"))
                            .size(12.0)
                            .family(egui::FontFamily::Monospace)
                            .color(ink(colors.text_muted)),
                    );
                    let floating = format!("Workspace {n} floating");
                    let tiling = format!("Workspace {n} tiling");
                    if pill_toggle(ui, &floating, mode == Mode::Floating, colors).clicked() {
                        self.assign_workspace_mode(n, Mode::Floating);
                    }
                    if pill_toggle(ui, &tiling, mode == Mode::Dwindle, colors).clicked() {
                        self.assign_workspace_mode(n, Mode::Dwindle);
                    }
                });
            }
            ui.add_space(6.0);
            let count = self.workspace_numbers().len();
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    egui::RichText::new(format!("Workspaces {count}"))
                        .size(12.0)
                        .family(egui::FontFamily::Monospace)
                        .color(ink(colors.text_main)),
                );
                if choice(ui, "Add workspace").clicked() {
                    self.resize_workspaces(count.saturating_add(1));
                }
                if choice(ui, "Remove empty workspace").clicked() {
                    self.resize_workspaces(count.saturating_sub(1));
                }
            });
        });

        section_card(ui, "Tiling gaps & desktop surface", colors, |ui| {
            let mut gaps_in = self.prefs.gaps_in.max(0);
            let mut gaps_out = self.prefs.gaps_out.max(0);
            let gaps_changed = ui
                .add(
                    egui::Slider::new(&mut gaps_in, 0..=64)
                        .suffix(" px")
                        .text("Inner gap"),
                )
                .changed()
                || ui
                    .add(
                        egui::Slider::new(&mut gaps_out, 0..=64)
                            .suffix(" px")
                            .text("Outer gap"),
                    )
                    .changed();
            if gaps_changed {
                self.prefs.gaps_in = gaps_in;
                self.prefs.gaps_out = gaps_out;
                self.apply_gaps();
                self.persist();
            }
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                for (icon_mode, label) in [
                    (IconMode::Grid, "Desktop grid"),
                    (IconMode::Rail, "Pinned left rail"),
                    (IconMode::Hidden, "Hidden icons"),
                ] {
                    if pill_toggle(ui, label, self.prefs.icon_mode == icon_mode, colors).clicked() {
                        self.prefs.icon_mode = icon_mode;
                        self.persist();
                    }
                }
            });
            ui.add_space(4.0);
            let mut dots = self.prefs.show_desktop_dots;
            if ui.checkbox(&mut dots, "Desktop dots").changed() {
                self.prefs.show_desktop_dots = dots;
                self.persist();
            }
        });

        section_card(ui, "Snap zones", colors, |ui| {
            egui::Grid::new("settings_snap_zones")
                .spacing(Vec2::splat(6.0))
                .show(ui, |ui| {
                    for (idx, name) in [
                        "Top left",
                        "Top half",
                        "Top right",
                        "Left half",
                        "Maximize",
                        "Right half",
                        "Bottom left",
                        "Bottom half",
                        "Bottom right",
                    ]
                    .iter()
                    .enumerate()
                    {
                        egui::Frame::NONE
                            .fill(ink(colors.bg_panel))
                            .stroke(Stroke::new(1.0, ink(outline)))
                            .corner_radius(CornerRadius::same(RADIUS_SM))
                            .inner_margin(egui::Margin::symmetric(8, 4))
                            .show(ui, |ui| {
                                ui.label(
                                    egui::RichText::new(*name)
                                        .size(11.0)
                                        .family(egui::FontFamily::Monospace)
                                        .color(ink(colors.text_muted)),
                                );
                            });
                        if idx % 3 == 2 {
                            ui.end_row();
                        }
                    }
                });
        });
    }

    fn paint_shortcuts(&mut self, ui: &mut egui::Ui, colors: &ThemePalette) {
        let outline = theme::outline_color(colors);
        let status = self.shortcut_status();
        let status_ok = status.ends_with("ok");
        section_card(ui, "Rebind shortcut", colors, |ui| {
            ui.label(
                egui::RichText::new(&status)
                    .size(12.0)
                    .color(ink(if status_ok {
                        colors.status_running
                    } else {
                        colors.status_fault
                    })),
            );
            ui.add_space(6.0);
            let names: Vec<String> = self
                .keymap
                .entries()
                .into_iter()
                .map(|(action, _, _)| action.name().to_owned())
                .collect();
            let selected = if self.rebind_action.is_empty() {
                "Choose shortcut".to_owned()
            } else {
                self.rebind_action.clone()
            };
            ui.horizontal_wrapped(|ui| {
                egui::ComboBox::from_id_salt("rebind-action")
                    .selected_text(selected)
                    .show_ui(ui, |ui| {
                        for name in &names {
                            ui.selectable_value(&mut self.rebind_action, name.clone(), name);
                        }
                    });
                let mut draft = std::mem::take(&mut self.rebind_draft);
                ui.add(
                    egui::TextEdit::singleline(&mut draft)
                        .id(ui.make_persistent_id("rebind_chord"))
                        .desired_width(140.0)
                        .hint_text("ctrl+shift+s"),
                );
                self.rebind_draft = draft;
                if primary_choice(ui, "Apply shortcut", colors).clicked() {
                    self.apply_rebind();
                }
                if choice(ui, "Reset shortcuts").clicked() {
                    self.keymap = Keymap::default();
                    self.rebind_draft.clear();
                    self.persist();
                }
            });
        });

        section_card(ui, "Active keymap", colors, |ui| {
            for (action, scope, chord) in self.keymap.entries() {
                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new(format!("{} ({scope:?}): {chord}", action.name()))
                            .size(12.0)
                            .color(ink(colors.text_main)),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        egui::Frame::NONE
                            .fill(ink(colors.bg_panel))
                            .stroke(Stroke::new(1.0, ink(outline)))
                            .corner_radius(CornerRadius::same(RADIUS_SM))
                            .inner_margin(egui::Margin::symmetric(6, 1))
                            .show(ui, |ui| {
                                ui.label(
                                    egui::RichText::new(chord.to_string())
                                        .size(11.0)
                                        .family(egui::FontFamily::Monospace)
                                        .color(ink(colors.accent_sky)),
                                );
                            });
                    });
                });
            }
        });
    }

    fn paint_startup(&mut self, ui: &mut egui::Ui, colors: &ThemePalette) {
        section_card(ui, "Startup behavior", colors, |ui| {
            for (behavior, label) in [
                (StartupBehavior::CleanShell, "Start with a clean shell"),
                (StartupBehavior::BlankProject, "Start with a blank project"),
                (
                    StartupBehavior::RestoreSession,
                    "Start by restoring the session",
                ),
            ] {
                if pill_toggle(ui, label, self.prefs.startup_behavior == behavior, colors).clicked()
                {
                    self.prefs.startup_behavior = behavior;
                    self.prefs.startup_behavior_set = true;
                    self.persist();
                }
            }
        });

        section_card(ui, "Workspace roots", colors, |ui| {
            let mut draft = std::mem::take(&mut self.root_draft);
            ui.horizontal(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut draft)
                        .id(ui.make_persistent_id("workspace_root"))
                        .desired_width((ui.available_width() - 150.0).max(120.0))
                        .hint_text("Workspace root"),
                );
                if primary_choice(ui, "Add workspace root", colors).clicked()
                    && !draft.trim().is_empty()
                {
                    self.prefs.workspace_roots.push(draft.trim().to_owned());
                    draft.clear();
                    self.persist();
                }
            });
            self.root_draft = draft;
            let roots = self.prefs.workspace_roots.clone();
            if !roots.is_empty() {
                ui.add_space(6.0);
                for root in roots {
                    ui.label(
                        egui::RichText::new(format!("Root {root}"))
                            .size(12.0)
                            .family(egui::FontFamily::Monospace)
                            .color(ink(colors.text_main)),
                    );
                }
            }
        });

        section_card(ui, "Backups & trash", colors, |ui| {
            let mut backups = self.prefs.backup_count.clamp(1, 5);
            if ui
                .add(egui::Slider::new(&mut backups, 1..=5).text("Backup count"))
                .changed()
            {
                self.prefs.backup_count = backups;
                self.persist();
            }
            ui.add_space(4.0);
            ui.label(
                egui::RichText::new("Trash stays in .dendri-trash inside each workspace root.")
                    .size(12.0)
                    .color(ink(colors.text_muted)),
            );
        });
    }

    fn paint_system(&mut self, ui: &mut egui::Ui, colors: &ThemePalette) {
        section_card(ui, "Runtime environment", colors, |ui| {
            match super::files::asset_root() {
                Some(root) => ui.label(
                    egui::RichText::new(format!("Asset root {}", root.display()))
                        .size(12.0)
                        .family(egui::FontFamily::Monospace)
                        .color(ink(colors.text_main)),
                ),
                None => ui.label(
                    egui::RichText::new("Asset root is not available")
                        .size(12.0)
                        .color(ink(colors.status_paused)),
                ),
            };
            match self.session.board_profile() {
                Some(profile) => {
                    ui.label(
                        egui::RichText::new(format!(
                            "Board {} profile {}",
                            self.session.board_name(),
                            profile
                        ))
                        .size(12.0)
                        .family(egui::FontFamily::Monospace)
                        .color(ink(colors.accent_sky)),
                    );
                }
                None => {
                    ui.label(
                        egui::RichText::new("No board profile")
                            .size(12.0)
                            .color(ink(colors.text_muted)),
                    );
                }
            };
        });

        section_card(ui, "Project packs", colors, |ui| {
            match self.session.project() {
                Some(project) if project.packs.is_empty() => {
                    ui.label(
                        egui::RichText::new("No packs in the open project")
                            .size(12.0)
                            .color(ink(colors.text_muted)),
                    );
                }
                Some(project) => {
                    for pack in &project.packs {
                        ui.label(
                            egui::RichText::new(format!("Pack {} {}", pack.id, pack.version))
                                .size(12.0)
                                .family(egui::FontFamily::Monospace)
                                .color(ink(colors.text_main)),
                        );
                    }
                }
                None => {
                    ui.label(
                        egui::RichText::new("No open project")
                            .size(12.0)
                            .color(ink(colors.text_muted)),
                    );
                }
            }
        });
    }

    fn listed_modes(&mut self) -> Vec<(u32, Mode)> {
        let numbers = self.workspace_numbers();
        let Boot::Ready(shell) = &mut self.boot else {
            return Vec::new();
        };
        let active = shell.active_workspace();
        let mut modes = Vec::new();
        for n in numbers {
            let Ok(id) = workspace_id(n) else {
                continue;
            };
            if shell.switch_workspace(id).is_err() {
                continue;
            }
            if let Ok(mode) = shell.mode() {
                modes.push((n, mode));
            }
        }
        let _ = shell.switch_workspace(active);
        modes
    }

    fn assign_workspace_mode(&mut self, n: u32, mode: Mode) {
        let active = self.active_workspace_number();
        self.switch_to(n);
        self.set_mode(mode);
        if let Some(back) = active {
            self.switch_to(back);
        }
    }

    fn active_workspace_number(&self) -> Option<u32> {
        let Boot::Ready(shell) = &self.boot else {
            return None;
        };
        Some(shell.active_workspace().number())
    }

    fn shortcut_status(&self) -> String {
        let table = match self.keymap.check() {
            Ok(()) => "Shortcut table ok".to_owned(),
            Err(err) => format!("Shortcut table {err}"),
        };
        if self.rebind_action.trim().is_empty() || self.rebind_draft.trim().is_empty() {
            return table;
        }
        let Some(action) = Action::from_name(self.rebind_action.trim()) else {
            return format!("{table}. Choose a shortcut");
        };
        match Chord::parse(self.rebind_draft.trim()) {
            Err(err) => format!("{table}. {err}"),
            Ok(chord) => match self.keymap.with_overrides(&[(action, chord)]) {
                Ok(_) => format!("{table}. Shortcut check ok"),
                Err(err) => format!("{table}. Shortcut check {err}"),
            },
        }
    }

    fn apply_rebind(&mut self) {
        let Some(action) = Action::from_name(self.rebind_action.trim()) else {
            self.notice = Some("choose a shortcut to rebind".to_owned());
            return;
        };
        let chord = match Chord::parse(self.rebind_draft.trim()) {
            Ok(chord) => chord,
            Err(err) => {
                self.notice = Some(err.to_string());
                return;
            }
        };
        match self.keymap.with_overrides(&[(action, chord)]) {
            Ok(next) => {
                self.keymap = next;
                self.persist();
            }
            Err(err) => self.notice = Some(err.to_string()),
        }
    }
}

#[derive(Clone)]
struct CachedFontFiles {
    key: String,
    names: Vec<String>,
}

fn font_files(ctx: &egui::Context) -> Vec<String> {
    let root = super::files::asset_root();
    let key = root
        .as_ref()
        .map(|path| path.display().to_string())
        .unwrap_or_default();
    let id = egui::Id::unique("dendri-settings-font-files");
    if let Some(cached) = ctx.data(|data| data.get_temp::<CachedFontFiles>(id))
        && cached.key == key
    {
        return cached.names;
    }
    let mut names = Vec::new();
    if let Some(root) = root
        && let Ok(entries) = std::fs::read_dir(root.join("fonts"))
    {
        for entry in entries.flatten() {
            let name = entry.file_name();
            let Some(name) = name.to_str() else {
                continue;
            };
            if !name.starts_with('.') {
                names.push(name.to_owned());
            }
        }
    }
    names.sort();
    ctx.data_mut(|data| {
        data.insert_temp(
            id,
            CachedFontFiles {
                key,
                names: names.clone(),
            },
        );
    });
    names
}
