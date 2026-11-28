//! Parts loaded from the asset registry (`profile.toml` + `physical.svg` / `schematic.svg`).

use crate::CanvasError;
use dendri_assets::{BoardProfile, ComponentProfile, parse_and_validate_svg};
use dendri_theme::PinClass;
use std::fs;
use std::path::Path;
use std::sync::Arc;

/// Canvas visual representation mode (`Physical` 48×48 px hardware vs IEC 60617/61082 `Schematic`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ViewMode {
    #[default]
    Physical,
    Schematic,
}

/// One raster of an SVG view, cached on the template and shared by placed parts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BodyArt {
    pub width: u32,
    pub height: u32,
    pub rgba: Arc<[u8]>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TemplatePin {
    pub port_id: String,
    pub class: PinClass,
    pub local_x: i32,
    pub local_y: i32,
}

/// Geometry, pin coordinates, and cached raster for one visual view (e.g. Schematic).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ViewSpec {
    pub width: i32,
    pub height: i32,
    pub pins: Vec<TemplatePin>,
    pub artwork: Option<BodyArt>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PartTemplate {
    pub asset_id: String,
    pub name: String,
    pub width: i32,
    pub height: i32,
    pub pins: Vec<TemplatePin>,
    pub artwork: Option<BodyArt>,
    pub schematic: Option<ViewSpec>,
}

impl PartTemplate {
    /// Projects this template into the requested [`ViewMode`], falling back to physical if no schematic exists.
    #[must_use]
    pub fn for_view(&self, mode: ViewMode) -> Self {
        match mode {
            ViewMode::Physical => self.clone(),
            ViewMode::Schematic => match &self.schematic {
                Some(spec) => Self {
                    asset_id: self.asset_id.clone(),
                    name: self.name.clone(),
                    width: spec.width,
                    height: spec.height,
                    pins: spec.pins.clone(),
                    artwork: spec.artwork.clone(),
                    schematic: self.schematic.clone(),
                },
                None => self.clone(),
            },
        }
    }
}

pub fn load_component(dir: &Path) -> Result<PartTemplate, CanvasError> {
    let profile_path = dir.join("profile.toml");
    let profile_text = fs::read_to_string(&profile_path).map_err(|err| CanvasError::Io {
        path: profile_path.display().to_string(),
        message: err.to_string(),
    })?;
    let profile: ComponentProfile =
        toml::from_str(&profile_text).map_err(|err| CanvasError::Profile {
            path: profile_path.display().to_string(),
            message: err.to_string(),
        })?;
    let ports: Vec<(String, PinClass)> = profile
        .ports
        .iter()
        .map(|p| (p.id.clone(), p.role))
        .collect();
    let physical = load_svg_view(
        dir,
        &profile.svg.physical,
        profile.geometry.grid_px,
        profile.geometry.physical_grid_w,
        profile.geometry.physical_grid_h,
        profile.geometry.pin_pitch_px,
        &profile.meta.id,
        &ports,
    )?;
    let schem_w = profile
        .geometry
        .schematic_grid_w
        .unwrap_or(profile.geometry.physical_grid_w);
    let schem_h = profile
        .geometry
        .schematic_grid_h
        .unwrap_or(profile.geometry.physical_grid_h);
    let schematic = load_svg_view(
        dir,
        &profile.svg.schematic,
        profile.geometry.grid_px,
        schem_w,
        schem_h,
        profile.geometry.pin_pitch_px,
        &profile.meta.id,
        &ports,
    )
    .ok();
    Ok(PartTemplate {
        asset_id: profile.meta.id,
        name: profile.meta.name,
        width: physical.width,
        height: physical.height,
        pins: physical.pins,
        artwork: physical.artwork,
        schematic,
    })
}

#[allow(clippy::too_many_arguments)]
fn load_svg_view(
    dir: &Path,
    rel_path: &str,
    grid_px: u32,
    grid_w: f64,
    grid_h: f64,
    pin_pitch_px: u32,
    asset_id: &str,
    ports: &[(String, PinClass)],
) -> Result<ViewSpec, CanvasError> {
    let svg_path = dir.join(rel_path);
    let svg_text = fs::read_to_string(&svg_path).map_err(|err| CanvasError::Io {
        path: svg_path.display().to_string(),
        message: err.to_string(),
    })?;
    let parsed =
        parse_and_validate_svg(&svg_text, pin_pitch_px).map_err(|err| CanvasError::Svg {
            path: svg_path.display().to_string(),
            message: err.to_string(),
        })?;
    let width = extent(grid_px, grid_w)?;
    let height = extent(grid_px, grid_h)?;
    let mut pins = Vec::new();
    for (port_id, role) in ports {
        let marker = parsed.pins.get(port_id).ok_or_else(|| CanvasError::Pin {
            asset: asset_id.to_owned(),
            port: port_id.clone(),
        })?;
        pins.push(TemplatePin {
            port_id: port_id.clone(),
            class: *role,
            local_x: exact_px(marker.cx)?,
            local_y: exact_px(marker.cy)?,
        });
    }
    pins.sort_by(|left, right| left.port_id.cmp(&right.port_id));
    Ok(ViewSpec {
        width,
        height,
        pins,
        artwork: raster_svg(&svg_text),
    })
}

fn raster_svg(svg: &str) -> Option<BodyArt> {
    let tree = usvg::Tree::from_str(svg, &usvg::Options::default()).ok()?;
    let size = tree.size();
    let width_px = size.width().ceil();
    let height_px = size.height().ceil();
    if !(width_px.is_finite()
        && height_px.is_finite()
        && width_px >= 1.0
        && height_px >= 1.0
        && width_px <= 2048.0
        && height_px <= 2048.0)
    {
        return None;
    }
    let width = u32::try_from(width_px as u64).ok()?;
    let height = u32::try_from(height_px as u64).ok()?;
    let mut pixmap = tiny_skia::Pixmap::new(width, height)?;
    resvg::render(
        &tree,
        tiny_skia::Transform::identity(),
        &mut pixmap.as_mut(),
    );
    let data = pixmap.data();
    let expected = usize::try_from(width)
        .ok()?
        .checked_mul(usize::try_from(height).ok()?)?
        .checked_mul(4)?;
    if data.len() != expected {
        return None;
    }
    Some(BodyArt {
        width,
        height,
        rgba: Arc::<[u8]>::from(data),
    })
}

pub fn load_board(dir: &Path) -> Result<PartTemplate, CanvasError> {
    let profile_path = dir.join("profile.toml");
    let profile_text = fs::read_to_string(&profile_path).map_err(|err| CanvasError::Io {
        path: profile_path.display().to_string(),
        message: err.to_string(),
    })?;
    let profile: BoardProfile =
        toml::from_str(&profile_text).map_err(|err| CanvasError::Profile {
            path: profile_path.display().to_string(),
            message: err.to_string(),
        })?;
    let ports: Vec<(String, PinClass)> = profile
        .ports
        .iter()
        .map(|p| (p.id.clone(), p.role))
        .collect();
    let physical = load_svg_view(
        dir,
        &profile.svg.physical,
        profile.geometry.grid_px,
        profile.geometry.physical_grid_w,
        profile.geometry.physical_grid_h,
        profile.geometry.pin_pitch_px,
        &profile.meta.id,
        &ports,
    )?;
    let schematic = profile.svg.schematic.as_deref().and_then(|rel| {
        let schem_w = profile
            .geometry
            .schematic_grid_w
            .unwrap_or(profile.geometry.physical_grid_w);
        let schem_h = profile
            .geometry
            .schematic_grid_h
            .unwrap_or(profile.geometry.physical_grid_h);
        load_svg_view(
            dir,
            rel,
            profile.geometry.grid_px,
            schem_w,
            schem_h,
            profile.geometry.pin_pitch_px,
            &profile.meta.id,
            &ports,
        )
        .ok()
    });
    Ok(PartTemplate {
        asset_id: profile.meta.id,
        name: profile.meta.name,
        width: physical.width,
        height: physical.height,
        pins: physical.pins,
        artwork: physical.artwork,
        schematic,
    })
}

pub fn load_boards(assets_dir: &Path) -> Result<Vec<PartTemplate>, CanvasError> {
    let root = assets_dir.join("boards");
    let entries = fs::read_dir(&root).map_err(|err| CanvasError::Io {
        path: root.display().to_string(),
        message: err.to_string(),
    })?;
    let mut dirs = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|err| CanvasError::Io {
            path: root.display().to_string(),
            message: err.to_string(),
        })?;
        if entry.path().is_dir() {
            dirs.push(entry.path());
        }
    }
    dirs.sort();
    let mut boards = Vec::new();
    for dir in dirs {
        boards.push(load_board(&dir)?);
    }
    Ok(boards)
}

pub fn load_components(assets_dir: &Path) -> Result<Vec<PartTemplate>, CanvasError> {
    let root = assets_dir.join("components");
    let entries = fs::read_dir(&root).map_err(|err| CanvasError::Io {
        path: root.display().to_string(),
        message: err.to_string(),
    })?;
    let mut dirs = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|err| CanvasError::Io {
            path: root.display().to_string(),
            message: err.to_string(),
        })?;
        if entry.path().is_dir() {
            dirs.push(entry.path());
        }
    }
    dirs.sort();
    let mut parts = Vec::new();
    for dir in dirs {
        parts.push(load_component(&dir)?);
    }
    Ok(parts)
}

/// Load both `boards/` and `components/` profiles under `assets_dir`.
pub fn load_catalog(assets_dir: &Path) -> Result<Vec<PartTemplate>, CanvasError> {
    let mut all = Vec::new();
    if assets_dir.join("boards").is_dir() {
        all.extend(load_boards(assets_dir)?);
    }
    if assets_dir.join("components").is_dir() {
        all.extend(load_components(assets_dir)?);
    }
    if all.is_empty() {
        return Err(CanvasError::Io {
            path: assets_dir.display().to_string(),
            message: "no boards or components directories found".to_owned(),
        });
    }
    Ok(all)
}

fn extent(grid_px: u32, units: f64) -> Result<i32, CanvasError> {
    if !units.is_finite() || units <= 0.0 {
        return Err(CanvasError::Extent);
    }
    let px = units * f64::from(grid_px);
    exact_px(px)
}

fn exact_px(value: f64) -> Result<i32, CanvasError> {
    if !value.is_finite() {
        return Err(CanvasError::Extent);
    }
    let rounded = value.round();
    if (rounded - value).abs() > 1e-3 {
        return Err(CanvasError::Extent);
    }
    i32::try_from(rounded as i64).map_err(|_| CanvasError::Extent)
}
