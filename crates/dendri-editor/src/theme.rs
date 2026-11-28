//! The only `dendri_theme::Color` → `egui::Color32` conversion in the UI crates.

use dendri_theme::{Color, ThemeMode, ThemePalette};
use std::sync::RwLock;

static PALETTE: RwLock<ThemePalette> = RwLock::new(ThemePalette::DARK);

/// Minimum side of an interactive target, in logical pixels.
pub(crate) const MIN_TARGET_PX: f32 = 24.0;

/// Small corner radius matching `--radius-sm: 3px` in the web mockup.
pub(crate) const RADIUS_SM: u8 = 3;

/// Medium corner radius matching `--radius-md: 6px` in the web mockup.
pub(crate) const RADIUS_MD: u8 = 6;

/// Convert one theme token. This is the only function that may call `Color32::from_rgb`.
#[must_use]
pub(crate) fn to_color32(color: Color) -> egui::Color32 {
    if color.a == u8::MAX {
        egui::Color32::from_rgb(color.r, color.g, color.b)
    } else {
        egui::Color32::from_rgba_unmultiplied(color.r, color.g, color.b, color.a)
    }
}

/// Premultiplied RGBA from a `resvg` pixmap. Icon rasterization calls this so the
/// color constructors stay in the adapter.
#[must_use]
pub(crate) fn premultiplied_image(width: usize, height: usize, rgba: &[u8]) -> egui::ColorImage {
    egui::ColorImage::from_rgba_premultiplied([width, height], rgba)
}

/// Identity tint for a texture that already carries its own colors.
#[must_use]
pub(crate) fn untinted() -> egui::Color32 {
    egui::Color32::WHITE
}

/// Report a color constructor or hex color written outside [`self`].
/// `theme.rs` is the adapter and is exempt.
#[must_use]
pub fn color_literal_offense(file_name: &str, src: &str) -> Option<String> {
    if file_name == "theme.rs" {
        return None;
    }
    if src.contains("Color32::") {
        return Some("Color32 constructor".to_owned());
    }
    if src.contains("hex_color!") || src.contains("::from_rgb") || src.contains("::from_rgba") {
        return Some("color constructor".to_owned());
    }
    if has_hash_color(src) || has_rgb_hex_literal(src) {
        return Some("hex color literal".to_owned());
    }
    None
}

fn has_hash_color(src: &str) -> bool {
    let mut rest = src;
    while let Some(pos) = rest.find('#') {
        let after = rest.get(pos + 1..).unwrap_or("");
        let hex_len = after.chars().take_while(|c| c.is_ascii_hexdigit()).count();
        let tail = after.chars().nth(hex_len);
        let bounded = tail.is_none_or(|ch| !ch.is_ascii_alphanumeric());
        if bounded && (hex_len == 3 || hex_len == 6 || hex_len == 8) {
            return true;
        }
        rest = after;
    }
    false
}

fn has_rgb_hex_literal(src: &str) -> bool {
    let mut rest = src;
    while let Some(pos) = rest.find("0x") {
        let before_ok = pos == 0
            || rest
                .get(..pos)
                .and_then(|prefix| prefix.chars().next_back())
                .is_none_or(|ch| !ch.is_ascii_alphanumeric() && ch != '_');
        let after = rest.get(pos + 2..).unwrap_or("");
        let hex_len = after.chars().take_while(|c| c.is_ascii_hexdigit()).count();
        let tail = after.chars().nth(hex_len);
        if before_ok && hex_len == 6 && tail.is_none_or(|ch| !ch.is_ascii_hexdigit()) {
            return true;
        }
        rest = after;
    }
    false
}

#[derive(Clone, PartialEq, Eq)]
struct AppliedTheme {
    mode: ThemeMode,
    system_dark: Option<bool>,
    reduce_motion: bool,
    font_scale: u32,
    asset_key: String,
    palette: ThemePalette,
}

/// Install opaque theme visuals from the ratified `ThemeMode` (`F11`).
///
/// Noto Sans and Noto Sans Mono load from `<assets>/fonts/` (`U10`). A missing
/// file keeps egui's built-in face. The notice is returned once per asset root.
pub(crate) fn apply(
    ctx: &egui::Context,
    mode: ThemeMode,
    reduce_motion: bool,
    font_scale: u32,
    assets: Option<&std::path::Path>,
) -> Option<String> {
    let system_dark = ctx.input(|input| match input.raw.system_theme {
        Some(egui::Theme::Dark) => Some(true),
        Some(egui::Theme::Light) => Some(false),
        None => None,
    });
    let clamped_scale = font_scale.clamp(75, 160);
    let asset_key = assets
        .map(|path| path.display().to_string())
        .unwrap_or_default();
    let palette = *ThemePalette::for_mode(mode, system_dark);
    if let Ok(mut slot) = PALETTE.write() {
        *slot = palette;
    }
    let state_id = egui::Id::unique("dendri-applied-theme");
    let unchanged = ctx.data(|data| {
        data.get_temp::<AppliedTheme>(state_id).is_some_and(|prev| {
            prev.mode == mode
                && prev.system_dark == system_dark
                && prev.reduce_motion == reduce_motion
                && prev.font_scale == clamped_scale
                && prev.asset_key == asset_key
        })
    });
    if unchanged {
        return None;
    }
    let scale_units = u16::try_from(clamped_scale).unwrap_or(100);
    let scale = f32::from(scale_units) / 100.0;
    let baseline = egui::Style::default();
    let (bold, notice) = install_fonts(ctx, assets);
    let label = 12.0 * scale;
    let body = 13.0 * scale;
    ctx.all_styles_mut(|style| {
        style.visuals = visuals(&palette);
        for (id, font) in &mut style.text_styles {
            if let Some(original) = baseline.text_styles.get(id) {
                font.size = original.size * scale;
            }
        }
        // Mockup type scale: label/body-sm 12, body 13, headline-sm 16, mono 12.
        style.text_styles.insert(
            egui::TextStyle::Small,
            egui::FontId::new(label, egui::FontFamily::Proportional),
        );
        style.text_styles.insert(
            egui::TextStyle::Body,
            egui::FontId::new(body, egui::FontFamily::Proportional),
        );
        style.text_styles.insert(
            egui::TextStyle::Button,
            egui::FontId::new(label, egui::FontFamily::Proportional),
        );
        style.text_styles.insert(
            egui::TextStyle::Monospace,
            egui::FontId::new(label, egui::FontFamily::Monospace),
        );
        if let Some(heading) = style.text_styles.get_mut(&egui::TextStyle::Heading) {
            heading.size = 16.0 * scale;
            if bold {
                heading.family = egui::FontFamily::Name("Noto Sans Bold".into());
            }
        }
        style.spacing.interact_size = egui::vec2(MIN_TARGET_PX, MIN_TARGET_PX);
        style.spacing.item_spacing = egui::vec2(6.0, 6.0);
        style.spacing.button_padding = egui::vec2(8.0, 4.0);
        style.spacing.menu_margin = egui::Margin::same(6);
        style.spacing.menu_width = 230.0;
        style.spacing.icon_spacing = 6.0;
        style.spacing.scroll = egui::style::ScrollStyle::thin();
        style.animation_time = if reduce_motion {
            0.0
        } else {
            baseline.animation_time
        };
    });
    ctx.data_mut(|data| {
        data.insert_temp(
            state_id,
            AppliedTheme {
                mode,
                system_dark,
                reduce_motion,
                font_scale: clamped_scale,
                asset_key,
                palette,
            },
        );
    });
    notice
}

const FONT_FILES: [&str; 3] = [
    "NotoSans-Regular.ttf",
    "NotoSans-Bold.ttf",
    "NotoSansMono-Regular.ttf",
];

#[derive(Clone)]
struct FontLoad {
    key: String,
    bold: bool,
}

fn install_fonts(ctx: &egui::Context, assets: Option<&std::path::Path>) -> (bool, Option<String>) {
    let key = assets
        .map(|path| path.display().to_string())
        .unwrap_or_default();
    let id = egui::Id::unique("dendri-runtime-fonts");
    if let Some(done) = ctx.data(|data| data.get_temp::<FontLoad>(id))
        && done.key == key
    {
        return (done.bold, None);
    }
    let (bold, notice) = read_runtime_fonts(ctx, assets);
    ctx.data_mut(|data| data.insert_temp(id, FontLoad { key, bold }));
    (bold, notice)
}

fn read_runtime_fonts(
    ctx: &egui::Context,
    assets: Option<&std::path::Path>,
) -> (bool, Option<String>) {
    let Some(root) = assets else {
        return (false, font_notice(&FONT_FILES));
    };
    let mut fonts = egui::FontDefinitions::default();
    let mut missing = Vec::new();
    let mut bold = false;
    if let Some(bytes) = read_font(root, "NotoSans-Regular.ttf") {
        insert_face(
            &mut fonts,
            egui::FontFamily::Proportional,
            "Noto Sans",
            bytes,
        );
    } else {
        missing.push("NotoSans-Regular.ttf");
    }
    if let Some(bytes) = read_font(root, "NotoSans-Bold.ttf") {
        fonts.font_data.insert(
            "Noto Sans Bold".to_owned(),
            std::sync::Arc::new(egui::FontData::from_owned(bytes)),
        );
        let mut bold_chain = vec!["Noto Sans Bold".to_owned()];
        if let Some(fallbacks) = fonts.families.get(&egui::FontFamily::Proportional) {
            bold_chain.extend(fallbacks.iter().cloned());
        }
        fonts
            .families
            .insert(egui::FontFamily::Name("Noto Sans Bold".into()), bold_chain);
        bold = true;
    } else {
        missing.push("NotoSans-Bold.ttf");
    }
    if let Some(bytes) = read_font(root, "NotoSansMono-Regular.ttf") {
        insert_face(
            &mut fonts,
            egui::FontFamily::Monospace,
            "Noto Sans Mono",
            bytes,
        );
    } else {
        missing.push("NotoSansMono-Regular.ttf");
    }
    if missing.len() < FONT_FILES.len() {
        ctx.set_fonts(fonts);
    }
    (bold, font_notice(&missing))
}

fn read_font(root: &std::path::Path, file: &str) -> Option<Vec<u8>> {
    let bytes = std::fs::read(root.join("fonts").join(file)).ok()?;
    let magic = bytes.get(..4)?;
    if magic == b"\x00\x01\x00\x00" || magic == b"true" || magic == b"OTTO" || magic == b"typ1" {
        Some(bytes)
    } else {
        None
    }
}

fn insert_face(
    fonts: &mut egui::FontDefinitions,
    family: egui::FontFamily,
    name: &str,
    bytes: Vec<u8>,
) {
    fonts.font_data.insert(
        name.to_owned(),
        std::sync::Arc::new(egui::FontData::from_owned(bytes)),
    );
    if let Some(list) = fonts.families.get_mut(&family) {
        list.insert(0, name.to_owned());
    }
}

fn font_notice(missing: &[&str]) -> Option<String> {
    if missing.is_empty() {
        None
    } else {
        Some(format!("font file missing: {}", missing.join(", ")))
    }
}

#[must_use]
pub(crate) fn active_palette() -> ThemePalette {
    match PALETTE.read() {
        Ok(palette) => *palette,
        Err(_) => ThemePalette::DARK,
    }
}

/// Active palette stored on `ctx`, avoiding cross-context static races.
#[must_use]
pub(crate) fn palette_of(ctx: &egui::Context) -> ThemePalette {
    let state_id = egui::Id::unique("dendri-applied-theme");
    ctx.data(|data| {
        data.get_temp::<AppliedTheme>(state_id)
            .map(|state| state.palette)
    })
    .unwrap_or_else(active_palette)
}

/// Context-scoped simulation bench palette. When canvas pairing is off, Light mode keeps the dark bench.
#[must_use]
pub(crate) fn canvas_palette_of(ctx: &egui::Context, follows_theme: bool) -> ThemePalette {
    if follows_theme {
        palette_of(ctx)
    } else {
        ThemePalette::DARK
    }
}

fn visuals(palette: &ThemePalette) -> egui::Visuals {
    let mut visuals = if palette.theme == dendri_theme::ResolvedTheme::Light {
        egui::Visuals::light()
    } else {
        egui::Visuals::dark()
    };
    visuals.override_text_color = Some(to_color32(palette.text_main));
    visuals.weak_text_color = Some(to_color32(palette.text_muted));
    visuals.text_edit_bg_color = Some(to_color32(palette.bg_panel));
    visuals.window_highlight_topmost = false;
    visuals.resize_corner_size = MIN_TARGET_PX;
    visuals.hyperlink_color = to_color32(palette.accent_sky);
    visuals.faint_bg_color = to_color32(palette.bg_surface);
    visuals.extreme_bg_color = to_color32(palette.bg_panel);
    visuals.code_bg_color = to_color32(palette.bg_editor);
    visuals.warn_fg_color = to_color32(palette.status_paused);
    visuals.error_fg_color = to_color32(palette.status_fault);
    visuals.window_fill = to_color32(palette.bg_low);
    visuals.panel_fill = to_color32(palette.bg_main);
    visuals.window_stroke = egui::Stroke::new(1.0, to_color32(outline_color(palette)));
    visuals.window_corner_radius = egui::CornerRadius::same(RADIUS_SM);
    visuals.menu_corner_radius = egui::CornerRadius::same(RADIUS_SM);
    visuals.window_shadow = popup_shadow(palette);
    visuals.popup_shadow = popup_shadow(palette);
    visuals.selection.bg_fill = to_color32(palette.bg_hover);
    visuals.selection.stroke = egui::Stroke::new(1.0, to_color32(palette.accent_sky));
    let outline = outline_color(palette);
    visuals.widgets.noninteractive = widget(palette.bg_surface, palette.text_muted, outline);
    visuals.widgets.inactive = widget(palette.bg_panel, palette.text_main, outline);
    visuals.widgets.hovered = widget(palette.bg_hover, palette.text_heading, palette.accent_sky);
    visuals.widgets.active = widget(palette.bg_card, palette.text_heading, palette.accent_sky);
    visuals.widgets.open = widget(palette.bg_hover, palette.text_heading, palette.accent_sky);
    visuals
}

/// Primary chrome & card outline matching `--color-outline` (`#334155` dark, `#cbd5e1` light).
#[must_use]
pub(crate) const fn outline_color(palette: &ThemePalette) -> Color {
    match palette.theme {
        dendri_theme::ResolvedTheme::Dark => palette.border_light,
        dendri_theme::ResolvedTheme::Light => palette.border_main,
    }
}

/// Subtle structural hairline matching `border-outline/40`.
#[must_use]
pub(crate) const fn subtle_outline_color(palette: &ThemePalette) -> Color {
    match palette.theme {
        dendri_theme::ResolvedTheme::Dark => palette.border_main,
        dendri_theme::ResolvedTheme::Light => palette.border_main,
    }
}

/// Translucent sky tint for floating snap-zone previews.
#[must_use]
pub(crate) fn snap_preview_fill(palette: &ThemePalette) -> egui::Color32 {
    let c = palette.accent_sky;
    egui::Color32::from_rgba_unmultiplied(c.r, c.g, c.b, 38)
}

/// Translucent tint for active primary badges/pills.
#[must_use]
pub(crate) fn accent_tint(color: Color, alpha: u8) -> egui::Color32 {
    egui::Color32::from_rgba_unmultiplied(color.r, color.g, color.b, alpha)
}

/// High-contrast foreground for text painted on an `accent_sky` primary button.
#[must_use]
pub(crate) const fn primary_button_fg(palette: &ThemePalette) -> Color {
    match palette.theme {
        dendri_theme::ResolvedTheme::Dark => palette.bg_panel,
        dendri_theme::ResolvedTheme::Light => palette.primary_button_fg,
    }
}

/// Crisp uppercase section label matching `font-label text-label-md text-text-muted`.
pub(crate) fn section_label(ui: &mut egui::Ui, title: &str, palette: &ThemePalette) {
    ui.label(
        egui::RichText::new(title)
            .size(11.0)
            .strong()
            .color(to_color32(palette.text_muted)),
    );
}

/// Underline tab matching `CodeStudioWindow.tsx`, `ConsoleWindow.tsx`, and `SimulationWindow.tsx`.
pub(crate) fn tab_button(
    ui: &mut egui::Ui,
    label: &str,
    selected: bool,
    palette: &ThemePalette,
) -> egui::Response {
    let text = if selected {
        egui::RichText::new(label)
            .size(12.0)
            .strong()
            .color(to_color32(palette.text_heading))
    } else {
        egui::RichText::new(label)
            .size(12.0)
            .color(to_color32(palette.text_muted))
    };
    let prev_inactive = ui.style().visuals.widgets.inactive;
    let prev_hovered = ui.style().visuals.widgets.hovered;
    let prev_active = ui.style().visuals.widgets.active;
    {
        let widgets = &mut ui.style_mut().visuals.widgets;
        widgets.inactive.weak_bg_fill = to_color32(palette.bg_main);
        widgets.inactive.bg_fill = to_color32(palette.bg_main);
        widgets.inactive.bg_stroke = egui::Stroke::NONE;
        widgets.hovered.weak_bg_fill = to_color32(palette.bg_hover);
        widgets.hovered.bg_fill = to_color32(palette.bg_hover);
        widgets.hovered.bg_stroke = egui::Stroke::NONE;
        widgets.hovered.fg_stroke = egui::Stroke::new(1.0, to_color32(palette.text_heading));
        widgets.active.weak_bg_fill = to_color32(palette.bg_hover);
        widgets.active.bg_fill = to_color32(palette.bg_hover);
        widgets.active.bg_stroke = egui::Stroke::NONE;
    }
    let response = ui.add(
        egui::Button::new(text)
            .wrap_mode(egui::TextWrapMode::Extend)
            .min_size(egui::Vec2::new(MIN_TARGET_PX, 28.0))
            .corner_radius(egui::CornerRadius::ZERO),
    );
    {
        let widgets = &mut ui.style_mut().visuals.widgets;
        widgets.inactive = prev_inactive;
        widgets.hovered = prev_hovered;
        widgets.active = prev_active;
    }
    if selected {
        ui.painter().hline(
            response.rect.x_range(),
            response.rect.bottom() - 1.0,
            egui::Stroke::new(2.0, to_color32(palette.accent_sky)),
        );
    }
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, selected, label));
    response
}

/// Outlined toolbar button matching mockup structural toolbars (`Ladder`, `GRAFCET`, `Files`).
///
/// Mutates and restores `WidgetVisuals` directly on `ui` (without `ui.scope`) so
/// `ui.horizontal_wrapped` measures the button and wraps whole buttons onto the next line.
pub(crate) fn toolbar_button(
    ui: &mut egui::Ui,
    label: &str,
    mono: bool,
    palette: &ThemePalette,
) -> egui::Response {
    let outline = outline_color(palette);
    let mut text = egui::RichText::new(label)
        .size(12.0)
        .color(to_color32(palette.text_main));
    if mono {
        text = text.family(egui::FontFamily::Monospace);
    }
    let prev_inactive = ui.style().visuals.widgets.inactive;
    let prev_hovered = ui.style().visuals.widgets.hovered;
    let prev_active = ui.style().visuals.widgets.active;
    {
        let widgets = &mut ui.style_mut().visuals.widgets;
        widgets.inactive.weak_bg_fill = to_color32(palette.bg_panel);
        widgets.inactive.bg_fill = to_color32(palette.bg_panel);
        widgets.inactive.bg_stroke = egui::Stroke::new(1.0, to_color32(outline));
        widgets.hovered.weak_bg_fill = to_color32(palette.bg_hover);
        widgets.hovered.bg_fill = to_color32(palette.bg_hover);
        widgets.hovered.bg_stroke = egui::Stroke::new(1.0, to_color32(palette.accent_sky));
        widgets.active.weak_bg_fill = to_color32(palette.bg_card);
        widgets.active.bg_fill = to_color32(palette.bg_card);
        widgets.active.bg_stroke = egui::Stroke::new(1.0, to_color32(palette.accent_sky));
    }
    let response = ui.add(
        egui::Button::new(text)
            .wrap_mode(egui::TextWrapMode::Extend)
            .min_size(egui::Vec2::splat(MIN_TARGET_PX))
            .corner_radius(egui::CornerRadius::same(RADIUS_SM)),
    );
    {
        let widgets = &mut ui.style_mut().visuals.widgets;
        widgets.inactive = prev_inactive;
        widgets.hovered = prev_hovered;
        widgets.active = prev_active;
    }
    response
}

/// Accent-tinted outlined button (used for destructive/restore/status actions).
pub(crate) fn tinted_button(ui: &mut egui::Ui, label: &str, accent: Color) -> egui::Response {
    let prev_inactive = ui.style().visuals.widgets.inactive;
    let prev_hovered = ui.style().visuals.widgets.hovered;
    {
        let widgets = &mut ui.style_mut().visuals.widgets;
        widgets.inactive.weak_bg_fill = accent_tint(accent, 24);
        widgets.inactive.bg_fill = accent_tint(accent, 24);
        widgets.inactive.bg_stroke = egui::Stroke::new(1.0, to_color32(accent));
        widgets.hovered.weak_bg_fill = accent_tint(accent, 42);
        widgets.hovered.bg_fill = accent_tint(accent, 42);
        widgets.hovered.bg_stroke = egui::Stroke::new(1.0, to_color32(accent));
    }
    let response = ui.add(
        egui::Button::new(
            egui::RichText::new(label)
                .size(12.0)
                .strong()
                .color(to_color32(accent)),
        )
        .wrap_mode(egui::TextWrapMode::Extend)
        .min_size(egui::Vec2::splat(MIN_TARGET_PX))
        .corner_radius(egui::CornerRadius::same(RADIUS_SM)),
    );
    {
        let widgets = &mut ui.style_mut().visuals.widgets;
        widgets.inactive = prev_inactive;
        widgets.hovered = prev_hovered;
    }
    response
}

/// Primary sky-filled CTA button matching `+ New Rung`, `New from Template`, `Apply shortcut`.
pub(crate) fn primary_button(
    ui: &mut egui::Ui,
    label: &str,
    palette: &ThemePalette,
) -> egui::Response {
    let fg = primary_button_fg(palette);
    let prev_inactive = ui.style().visuals.widgets.inactive;
    let prev_hovered = ui.style().visuals.widgets.hovered;
    let prev_active = ui.style().visuals.widgets.active;
    {
        let widgets = &mut ui.style_mut().visuals.widgets;
        widgets.inactive.weak_bg_fill = to_color32(palette.accent_sky);
        widgets.inactive.bg_fill = to_color32(palette.accent_sky);
        widgets.inactive.bg_stroke = egui::Stroke::new(1.0, to_color32(palette.accent_sky));
        widgets.hovered.weak_bg_fill = to_color32(palette.accent_cyan);
        widgets.hovered.bg_fill = to_color32(palette.accent_cyan);
        widgets.hovered.bg_stroke = egui::Stroke::new(1.0, to_color32(palette.accent_cyan));
        widgets.active.weak_bg_fill = to_color32(palette.accent_sky);
        widgets.active.bg_fill = to_color32(palette.accent_sky);
        widgets.active.bg_stroke = egui::Stroke::new(1.0, to_color32(palette.accent_sky));
    }
    let response = ui.add(
        egui::Button::new(
            egui::RichText::new(label)
                .size(12.0)
                .strong()
                .color(to_color32(fg)),
        )
        .wrap_mode(egui::TextWrapMode::Extend)
        .min_size(egui::Vec2::splat(MIN_TARGET_PX))
        .corner_radius(egui::CornerRadius::same(RADIUS_SM)),
    );
    {
        let widgets = &mut ui.style_mut().visuals.widgets;
        widgets.inactive = prev_inactive;
        widgets.hovered = prev_hovered;
        widgets.active = prev_active;
    }
    response
}

/// Flat full-width sidebar or list row with subtle hover and sky active rail.
pub(crate) fn selectable_row(
    ui: &mut egui::Ui,
    label: &str,
    selected: bool,
    mono: bool,
    resting: Color,
    palette: &ThemePalette,
) -> egui::Response {
    let fill = if selected { palette.bg_hover } else { resting };
    let mut text = egui::RichText::new(label)
        .size(12.0)
        .color(to_color32(if selected {
            palette.accent_sky
        } else {
            palette.text_main
        }));
    if selected {
        text = text.strong();
    }
    if mono {
        text = text.family(egui::FontFamily::Monospace);
    }
    let width = ui.available_width().max(MIN_TARGET_PX);
    let response = ui
        .scope(|ui| {
            let widgets = &mut ui.style_mut().visuals.widgets;
            widgets.inactive.weak_bg_fill = to_color32(fill);
            widgets.inactive.bg_fill = to_color32(fill);
            widgets.inactive.bg_stroke = egui::Stroke::NONE;
            widgets.hovered.weak_bg_fill = to_color32(palette.bg_hover);
            widgets.hovered.bg_fill = to_color32(palette.bg_hover);
            widgets.hovered.bg_stroke = egui::Stroke::NONE;
            widgets.active.weak_bg_fill = to_color32(palette.bg_hover);
            widgets.active.bg_fill = to_color32(palette.bg_hover);
            widgets.active.bg_stroke = egui::Stroke::NONE;
            ui.add(
                egui::Button::new(text)
                    .selected(selected)
                    .wrap_mode(egui::TextWrapMode::Truncate)
                    .min_size(egui::Vec2::new(width, MIN_TARGET_PX))
                    .corner_radius(egui::CornerRadius::same(RADIUS_SM)),
            )
        })
        .inner;
    if selected {
        let bar = egui::Rect::from_min_size(
            response.rect.left_top() + egui::vec2(0.0, 3.0),
            egui::Vec2::new(2.5, (response.rect.height() - 6.0).max(4.0)),
        );
        ui.painter().rect_filled(
            bar,
            egui::CornerRadius::same(2),
            to_color32(palette.accent_sky),
        );
    }
    response
}

/// Compact monospace badge pill (`bg_panel` + `1px border` + `RADIUS_SM`).
pub(crate) fn badge_chip(
    ui: &mut egui::Ui,
    text: &str,
    fg: Color,
    border: Color,
    palette: &ThemePalette,
) {
    egui::Frame::NONE
        .fill(to_color32(palette.bg_panel))
        .stroke(egui::Stroke::new(1.0, to_color32(border)))
        .corner_radius(egui::CornerRadius::same(RADIUS_SM))
        .inner_margin(egui::Margin::symmetric(6, 2))
        .show(ui, |ui| {
            ui.label(
                egui::RichText::new(text)
                    .size(11.0)
                    .family(egui::FontFamily::Monospace)
                    .color(to_color32(fg)),
            );
        });
}

/// Dashed segment helper for de-energized ladder wires, SFC return loops, and graticules.
pub(crate) fn dashed_line(
    painter: &egui::Painter,
    a: egui::Pos2,
    b: egui::Pos2,
    stroke: egui::Stroke,
    dash: f32,
    gap: f32,
) {
    let delta = b - a;
    let len = delta.length();
    if len < 1.0 {
        return;
    }
    let dir = delta / len;
    let mut cursor = 0.0;
    while cursor < len {
        let end = (cursor + dash).min(len);
        painter.line_segment([a + dir * cursor, a + dir * end], stroke);
        cursor = end + gap;
    }
}

/// Paint the subtle 48 px bench grid matching `.sim-grid` in `index.css`.
pub(crate) fn paint_bench_grid(painter: &egui::Painter, rect: egui::Rect, palette: &ThemePalette) {
    painter.rect_filled(rect, 0.0, to_color32(palette.bg_editor));
    let sub = egui::Stroke::new(
        1.0,
        to_color32(dendri_canvas::Ink::SubGrid.color_in(palette)),
    );
    let major = egui::Stroke::new(
        1.0,
        to_color32(dendri_canvas::Ink::ModuleGrid.color_in(palette)),
    );
    let step = 48.0;
    let mut x = rect.left() + step;
    let mut col = 1u32;
    while x < rect.right() {
        painter.vline(
            x,
            rect.y_range(),
            if col.is_multiple_of(2) { major } else { sub },
        );
        x += step;
        col = col.saturating_add(1);
    }
    let mut y = rect.top() + step;
    let mut row = 1u32;
    while y < rect.bottom() {
        painter.hline(
            rect.x_range(),
            y,
            if row.is_multiple_of(2) { major } else { sub },
        );
        y += step;
        row = row.saturating_add(1);
    }
}

/// Horizontal toolbar strip (`bg_panel`, `symmetric(10, 5)` padding).
pub(crate) fn toolbar_frame(palette: &ThemePalette) -> egui::Frame {
    egui::Frame::NONE
        .fill(to_color32(palette.bg_panel))
        .inner_margin(egui::Margin::symmetric(10, 5))
}

/// Strictly bounded, clipped vertical pane at `rect`.
/// Uses `Ui::new_child` so child overflow can never stretch the parent column or window.
pub(crate) fn clipped_pane<R>(
    ui: &mut egui::Ui,
    rect: egui::Rect,
    fill: Color,
    margin: egui::Margin,
    add_contents: impl FnOnce(&mut egui::Ui) -> R,
) -> R {
    ui.painter().rect_filled(rect, 0.0, to_color32(fill));
    let inner = rect - margin;
    let inner = egui::Rect::from_min_max(
        inner.min,
        egui::pos2(
            inner.max.x.max(inner.min.x + 1.0),
            inner.max.y.max(inner.min.y + 1.0),
        ),
    );
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(inner)
            .layout(egui::Layout::top_down(egui::Align::Min)),
    );
    child.set_clip_rect(rect.intersect(ui.clip_rect()));
    add_contents(&mut child)
}

fn widget(bg: Color, fg: Color, stroke: Color) -> egui::style::WidgetVisuals {
    egui::style::WidgetVisuals {
        bg_fill: to_color32(bg),
        weak_bg_fill: to_color32(bg),
        bg_stroke: egui::Stroke::new(1.0, to_color32(stroke)),
        fg_stroke: egui::Stroke::new(1.0, to_color32(fg)),
        corner_radius: egui::CornerRadius::same(RADIUS_SM),
        expansion: 0.0,
    }
}

/// Inner window frame matching `FloatingWindow.tsx` (`shadow-2xl`/`shadow-lg`) and tiled panes.
pub(crate) fn window_frame(palette: &ThemePalette, focused: bool, floating: bool) -> egui::Frame {
    let stroke = if focused {
        egui::Stroke::new(2.0, to_color32(palette.accent_sky))
    } else {
        egui::Stroke::new(1.0, to_color32(outline_color(palette)))
    };
    let (radius, shadow) = if floating {
        (
            egui::CornerRadius::same(RADIUS_SM),
            window_shadow(palette, focused),
        )
    } else {
        (egui::CornerRadius::ZERO, egui::epaint::Shadow::NONE)
    };
    egui::Frame {
        inner_margin: egui::Margin::ZERO,
        fill: to_color32(palette.bg_surface),
        stroke,
        corner_radius: radius,
        outer_margin: egui::Margin::ZERO,
        shadow,
    }
}

/// Opaque frame for toast cards and popups with mockup elevation shadow.
pub(crate) fn chrome_frame(focused: bool) -> egui::Frame {
    let palette = active_palette();
    let stroke = if focused {
        egui::Stroke::new(2.0, to_color32(palette.accent_sky))
    } else {
        egui::Stroke::new(1.0, to_color32(outline_color(&palette)))
    };
    egui::Frame {
        inner_margin: egui::Margin::symmetric(10, 8),
        fill: to_color32(palette.bg_low),
        stroke,
        corner_radius: egui::CornerRadius::same(RADIUS_MD),
        outer_margin: egui::Margin::ZERO,
        shadow: popup_shadow(&palette),
    }
}

/// Elevated setting card container (`bg_low` + `1px outline` + `RADIUS_SM`).
pub(crate) fn card_frame(palette: &ThemePalette) -> egui::Frame {
    egui::Frame {
        inner_margin: egui::Margin::same(12),
        fill: to_color32(palette.bg_low),
        stroke: egui::Stroke::new(1.0, to_color32(outline_color(palette))),
        corner_radius: egui::CornerRadius::same(RADIUS_SM),
        outer_margin: egui::Margin::ZERO,
        shadow: egui::epaint::Shadow::NONE,
    }
}

/// 12 px title face. Noto Sans Bold when the font file loaded.
#[must_use]
pub(crate) fn title_font(ctx: &egui::Context) -> egui::FontId {
    let style = ctx.style_of(ctx.theme());
    let size = style
        .text_styles
        .get(&egui::TextStyle::Button)
        .map(|font| font.size)
        .unwrap_or(12.0);
    let bold = ctx
        .data(|data| data.get_temp::<FontLoad>(egui::Id::unique("dendri-runtime-fonts")))
        .is_some_and(|load| load.bold);
    let family = if bold {
        egui::FontFamily::Name("Noto Sans Bold".into())
    } else {
        egui::FontFamily::Proportional
    };
    egui::FontId::new(size, family)
}

pub(crate) fn desktop_frame() -> egui::Frame {
    let palette = active_palette();
    egui::Frame {
        inner_margin: egui::Margin::ZERO,
        fill: to_color32(palette.bg_main),
        stroke: egui::Stroke::NONE,
        corner_radius: egui::CornerRadius::ZERO,
        outer_margin: egui::Margin::ZERO,
        shadow: egui::epaint::Shadow::NONE,
    }
}

/// Top bar: 40 px chrome, 10 px horizontal inset, edge hairline painted by chrome.
pub(crate) fn top_bar_frame() -> egui::Frame {
    bar_strip(active_palette().bg_panel, egui::Margin::symmetric(10, 0))
}

/// Dock: 36 px chrome, 10 px horizontal inset, edge hairline painted by chrome.
pub(crate) fn dock_frame() -> egui::Frame {
    bar_strip(active_palette().bg_panel, egui::Margin::symmetric(10, 0))
}

/// Status bar: 24 px elevated strip, 10 px horizontal inset, edge hairline painted by chrome.
pub(crate) fn status_frame() -> egui::Frame {
    bar_strip(active_palette().bg_low, egui::Margin::symmetric(10, 0))
}

fn bar_strip(fill: Color, margin: egui::Margin) -> egui::Frame {
    egui::Frame {
        inner_margin: margin,
        fill: to_color32(fill),
        stroke: egui::Stroke::NONE,
        corner_radius: egui::CornerRadius::ZERO,
        outer_margin: egui::Margin::ZERO,
        shadow: egui::epaint::Shadow::NONE,
    }
}

fn window_shadow(palette: &ThemePalette, focused: bool) -> egui::epaint::Shadow {
    let alpha = match (palette.theme, focused) {
        (dendri_theme::ResolvedTheme::Dark, true) => 150,
        (dendri_theme::ResolvedTheme::Dark, false) => 95,
        (dendri_theme::ResolvedTheme::Light, true) => 56,
        (dendri_theme::ResolvedTheme::Light, false) => 34,
    };
    let base = match palette.theme {
        dendri_theme::ResolvedTheme::Dark => palette.bg_panel,
        dendri_theme::ResolvedTheme::Light => palette.text_heading,
    };
    egui::epaint::Shadow {
        offset: [0, if focused { 10 } else { 6 }],
        blur: if focused { 24 } else { 14 },
        spread: 0,
        color: egui::Color32::from_rgba_unmultiplied(base.r, base.g, base.b, alpha),
    }
}

fn popup_shadow(palette: &ThemePalette) -> egui::epaint::Shadow {
    let alpha = match palette.theme {
        dendri_theme::ResolvedTheme::Dark => 130,
        dendri_theme::ResolvedTheme::Light => 44,
    };
    let base = match palette.theme {
        dendri_theme::ResolvedTheme::Dark => palette.bg_panel,
        dendri_theme::ResolvedTheme::Light => palette.text_heading,
    };
    egui::epaint::Shadow {
        offset: [0, 6],
        blur: 16,
        spread: 0,
        color: egui::Color32::from_rgba_unmultiplied(base.r, base.g, base.b, alpha),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokens_round_trip_through_the_adapter() {
        let token = dendri_theme::DF_ACCENT_SKY;
        let color = to_color32(token);
        assert_eq!(color.r(), token.r);
        assert_eq!(color.g(), token.g);
        assert_eq!(color.b(), token.b);
        assert_eq!(color.a(), token.a);
    }

    #[test]
    fn translucent_tokens_keep_their_alpha() {
        let token = Color {
            r: 1,
            g: 2,
            b: 3,
            a: 128,
        };
        assert_eq!(to_color32(token).a(), 128);
    }

    #[test]
    fn target_size_meets_the_density_rule() {
        const { assert!(MIN_TARGET_PX >= 24.0) };
    }

    #[test]
    fn detector_flags_constructors_and_hex_outside_the_adapter() {
        assert!(color_literal_offense("chrome.rs", "Color32::from_rgb(0, 0, 0)").is_some());
        assert!(color_literal_offense("chrome.rs", "let x = \"#38bdf8\";").is_some());
        assert!(color_literal_offense("chrome.rs", "let x = 0x38bdf8;").is_some());
        assert!(color_literal_offense("theme.rs", "Color32::from_rgb(0, 0, 0)").is_none());
        assert!(color_literal_offense("chrome.rs", "let x = 1;").is_none());
        assert!(color_literal_offense("chrome.rs", "#[test] fn demo() {}").is_none());
    }

    #[test]
    fn missing_font_keeps_the_builtin_face_and_names_the_file() {
        let dir = tempfile::tempdir().expect("temp");
        std::fs::create_dir(dir.path().join("fonts")).expect("fonts");
        let ctx = egui::Context::default();
        let notice = apply(&ctx, ThemeMode::Dark, false, 100, Some(dir.path()));
        let notice = notice.expect("notice");
        assert!(notice.contains("NotoSans-Regular.ttf"));
        assert!(notice.contains("NotoSans-Bold.ttf"));
        assert!(notice.contains("NotoSansMono-Regular.ttf"));
        assert!(apply(&ctx, ThemeMode::Dark, false, 100, Some(dir.path())).is_none());
    }

    #[test]
    fn bundled_noto_fonts_load_from_the_asset_root() {
        let assets = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets");
        let ctx = egui::Context::default();
        let notice = apply(&ctx, ThemeMode::Dark, false, 120, Some(&assets));
        assert!(notice.is_none());
    }

    #[test]
    fn loaded_fonts_cover_latin_cyrillic_and_greek_on_the_pinned_egui() {
        let pinned = pinned_egui_version();
        let assets = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets");
        let ctx = egui::Context::default();
        assert!(apply(&ctx, ThemeMode::Dark, false, 100, Some(&assets)).is_none());
        let mut output = ctx.run_ui(egui::RawInput::default(), |_| {});
        output.textures_delta.clear();
        let sample = "AazБбЯΑαΩ";
        ctx.fonts_mut(|fonts| {
            for (family, face) in [
                (egui::FontFamily::Proportional, "Noto Sans"),
                (egui::FontFamily::Monospace, "Noto Sans Mono"),
                (
                    egui::FontFamily::Name("Noto Sans Bold".into()),
                    "Noto Sans Bold",
                ),
            ] {
                for ch in sample.chars() {
                    let names = fonts
                        .characters(&family)
                        .get(&ch)
                        .cloned()
                        .unwrap_or_default();
                    assert_eq!(
                        names.first().map(String::as_str),
                        Some(face),
                        "egui {pinned} {family:?} U+{:04X}",
                        ch as u32
                    );
                }
            }
        });
    }

    fn pinned_egui_version() -> String {
        let lock = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../Cargo.lock");
        let text = std::fs::read_to_string(&lock).expect("Cargo.lock");
        let mut lines = text.lines();
        while let Some(line) = lines.next() {
            if line == "name = \"egui\"" {
                let version = lines.next().unwrap_or("");
                let version = version.trim();
                let version = version
                    .strip_prefix("version = \"")
                    .and_then(|rest| rest.strip_suffix('"'))
                    .unwrap_or("");
                assert!(!version.is_empty(), "egui version missing from Cargo.lock");
                return version.to_owned();
            }
        }
        panic!("egui is not pinned in Cargo.lock");
    }
}
