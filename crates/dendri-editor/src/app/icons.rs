//! Rasterize the original desktop SVGs from `assets/icons/` once per scale.
//! The files are not compiled in. `egui_extras` svg stays off.

use crate::session::AppKind;
use std::hash::{Hash, Hasher};

/// Paint one desktop app icon from `<assets>/icons/`, caching both the SVG file
/// read and the rasterized texture per `(asset_root, kind, pixel_side)` so normal
/// frames perform zero filesystem I/O.
pub(super) fn paint_app_icon(
    painter: &egui::Painter,
    rect: egui::Rect,
    kind: AppKind,
    color: egui::Color32,
) {
    let Some(px) = pixel_side(painter, rect) else {
        return;
    };
    let ctx = painter.ctx();
    let root = super::files::asset_root();
    let root_key = root
        .as_ref()
        .map(|path| path.display().to_string())
        .unwrap_or_default();
    let tex_id = egui::Id::unique(("dendri-app-icon-tex", root_key.clone(), kind.tag(), px));
    if let Some(handle) = ctx.data(|data| data.get_temp::<Option<egui::TextureHandle>>(tex_id)) {
        if let Some(handle) = handle {
            painter.image(
                handle.id(),
                rect,
                egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                color,
            );
        }
        return;
    }
    let xml_id = egui::Id::unique(("dendri-app-icon-xml", root_key, kind.tag()));
    let svg = if let Some(cached) = ctx.data(|data| data.get_temp::<Option<String>>(xml_id)) {
        cached
    } else {
        let loaded = root.and_then(|dir| {
            let path = dir.join("icons").join(icon_file(kind));
            std::fs::read_to_string(path).ok()
        });
        ctx.data_mut(|data| data.insert_temp(xml_id, loaded.clone()));
        loaded
    };
    let handle = svg.as_deref().and_then(|xml| {
        let image = rasterize(xml, px)?;
        Some(ctx.load_texture(
            format!("dendri-app-icon-{}-{px}", kind.tag()),
            image,
            egui::TextureOptions::LINEAR,
        ))
    });
    ctx.data_mut(|data| data.insert_temp(tex_id, handle.clone()));
    if let Some(handle) = handle {
        painter.image(
            handle.id(),
            rect,
            egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
            color,
        );
    }
}

fn icon_file(kind: AppKind) -> &'static str {
    match kind {
        AppKind::Simulation => "simulation.svg",
        AppKind::CodeStudio => "codestudio.svg",
        AppKind::Console => "console.svg",
        AppKind::LadderPlc => "ladderplc.svg",
        AppKind::Grafcet => "grafcet.svg",
        AppKind::Files => "files.svg",
        AppKind::Settings => "settings.svg",
        AppKind::Hmi => "hmi.svg",
        AppKind::Copilot => "copilot.svg",
    }
}

/// Paint one icon SVG into `rect`, tinted with the theme color.
#[allow(dead_code)]
pub(super) fn paint_svg(
    painter: &egui::Painter,
    rect: egui::Rect,
    svg: &str,
    color: egui::Color32,
) {
    let Some(px) = pixel_side(painter, rect) else {
        return;
    };
    let ctx = painter.ctx();
    let id = icon_id(svg, px);
    let cached = ctx.data(|data| data.get_temp::<egui::TextureHandle>(id));
    let handle = if let Some(handle) = cached {
        handle
    } else {
        let Some(image) = rasterize(svg, px) else {
            return;
        };
        let handle = ctx.load_texture(
            format!("dendri-icon-{px}"),
            image,
            egui::TextureOptions::LINEAR,
        );
        ctx.data_mut(|data| data.insert_temp(id, handle.clone()));
        handle
    };
    painter.image(
        handle.id(),
        rect,
        egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
        color,
    );
}

fn pixel_side(painter: &egui::Painter, rect: egui::Rect) -> Option<u32> {
    let logical = rect.width().min(rect.height());
    let px = logical * painter.ctx().pixels_per_point();
    if !(px.is_finite() && px >= 1.0) {
        return None;
    }
    let rounded = px.round().clamp(1.0, 256.0);
    u32::try_from(rounded as u64).ok()
}

fn icon_id(svg: &str, px: u32) -> egui::Id {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    svg.hash(&mut hasher);
    px.hash(&mut hasher);
    egui::Id::unique(("dendri-icon", hasher.finish()))
}

fn rasterize(svg: &str, px: u32) -> Option<egui::ColorImage> {
    let pixels = raster_rgba(svg, px)?;
    let side = usize::try_from(px.max(1)).unwrap_or(1);
    Some(crate::theme::premultiplied_image(side, side, &pixels))
}

/// Premultiplied RGBA from the same `usvg` / `resvg` raster the cache paints.
/// `currentColor` is drawn white; the theme tint is applied later.
fn raster_rgba(svg: &str, px: u32) -> Option<Vec<u8>> {
    let colored = svg.replace("currentColor", "white");
    let tree = usvg::Tree::from_str(&colored, &usvg::Options::default()).ok()?;
    let size = tree.size();
    let width = size.width();
    let height = size.height();
    if width <= 0.0 || height <= 0.0 {
        return None;
    }
    let side = px.max(1);
    let mut pixmap = tiny_skia::Pixmap::new(side, side)?;
    let scale = f32::from(u16::try_from(side).unwrap_or(u16::MAX));
    resvg::render(
        &tree,
        tiny_skia::Transform::from_scale(scale / width, scale / height),
        &mut pixmap.as_mut(),
    );
    let pixels = pixmap.data();
    let side_usize = usize::try_from(side).unwrap_or(1);
    let expected = side_usize.saturating_mul(side_usize).saturating_mul(4);
    if pixels.len() != expected {
        return None;
    }
    Some(pixels.to_vec())
}

#[cfg(test)]
mod tests {
    use super::raster_rgba;
    use super::rasterize;
    use sha2::Digest;

    #[test]
    fn each_icon_rasterizes_to_visible_pixels() {
        let dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets/icons");
        for name in [
            "simulation.svg",
            "codestudio.svg",
            "console.svg",
            "copilot.svg",
            "ladderplc.svg",
            "grafcet.svg",
            "files.svg",
            "hmi.svg",
            "settings.svg",
        ] {
            let svg = std::fs::read_to_string(dir.join(name)).expect(name);
            let image = rasterize(&svg, 32).expect(name);
            assert!(
                image.pixels.iter().any(|pixel| pixel.a() > 0),
                "{name} rasterized empty"
            );
        }
    }

    #[test]
    fn icon_review_hashes_match_the_usvg_raster() {
        let dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets/icons");
        let provenance: ProvenanceFile = toml::from_str(
            &std::fs::read_to_string(dir.join("provenance.toml")).expect("provenance"),
        )
        .expect("provenance");
        assert_eq!(provenance.provenance.source, "original");
        assert!(!provenance.provenance.ml_restricted);
        assert!(!provenance.provenance.reviewed_by.is_empty());
        assert!(!provenance.provenance.reviewed_on.is_empty());
        let review: ReviewFile =
            toml::from_str(&std::fs::read_to_string(dir.join("review.toml")).expect("review"))
                .expect("review");
        assert_eq!(review.size_px, 24);
        let mut names = provenance.files.clone();
        names.sort();
        let mut reviewed: Vec<String> = review.renders.keys().cloned().collect();
        reviewed.sort();
        assert_eq!(names, reviewed);
        for name in &names {
            let svg = std::fs::read_to_string(dir.join(name)).expect(name);
            let pixels = raster_rgba(&svg, review.size_px).expect(name);
            let mut hasher = sha2::Sha256::new();
            hasher.update(&pixels);
            let digest = hex::encode(hasher.finalize());
            assert_eq!(
                review.renders.get(name).map(String::as_str),
                Some(digest.as_str()),
                "{name}"
            );
        }
    }

    #[derive(serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    struct ProvenanceFile {
        files: Vec<String>,
        provenance: Provenance,
    }

    #[derive(serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Provenance {
        source: String,
        reviewed_by: String,
        reviewed_on: String,
        ml_restricted: bool,
    }

    #[derive(serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    struct ReviewFile {
        size_px: u32,
        renders: std::collections::BTreeMap<String, String>,
    }
}
