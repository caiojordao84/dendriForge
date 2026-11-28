//! Parts loaded from the asset registry (`profile.toml` + `physical.svg`).

use crate::CanvasError;
use dendri_assets::{BoardProfile, ComponentProfile, parse_and_validate_svg};
use dendri_theme::PinClass;
use std::fs;
use std::path::Path;
use std::sync::Arc;

/// One raster of `physical.svg`, cached on the template and shared by placed parts.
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

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PartTemplate {
    pub asset_id: String,
    pub name: String,
    pub width: i32,
    pub height: i32,
    pub pins: Vec<TemplatePin>,
    pub artwork: Option<BodyArt>,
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
    let svg_path = dir.join(&profile.svg.physical);
    let svg_text = fs::read_to_string(&svg_path).map_err(|err| CanvasError::Io {
        path: svg_path.display().to_string(),
        message: err.to_string(),
    })?;
    let parsed =
        parse_and_validate_svg(&svg_text, profile.geometry.pin_pitch_px).map_err(|err| {
            CanvasError::Svg {
                path: svg_path.display().to_string(),
                message: err.to_string(),
            }
        })?;
    let width = extent(profile.geometry.grid_px, profile.geometry.physical_grid_w)?;
    let height = extent(profile.geometry.grid_px, profile.geometry.physical_grid_h)?;
    let mut pins = Vec::new();
    for port in &profile.ports {
        let marker = parsed.pins.get(&port.id).ok_or_else(|| CanvasError::Pin {
            asset: profile.meta.id.clone(),
            port: port.id.clone(),
        })?;
        pins.push(TemplatePin {
            port_id: port.id.clone(),
            class: port.role,
            local_x: exact_px(marker.cx)?,
            local_y: exact_px(marker.cy)?,
        });
    }
    pins.sort_by(|left, right| left.port_id.cmp(&right.port_id));
    Ok(PartTemplate {
        asset_id: profile.meta.id,
        name: profile.meta.name,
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
    let svg_path = dir.join(&profile.svg.physical);
    let svg_text = fs::read_to_string(&svg_path).map_err(|err| CanvasError::Io {
        path: svg_path.display().to_string(),
        message: err.to_string(),
    })?;
    let parsed =
        parse_and_validate_svg(&svg_text, profile.geometry.pin_pitch_px).map_err(|err| {
            CanvasError::Svg {
                path: svg_path.display().to_string(),
                message: err.to_string(),
            }
        })?;
    let width = extent(profile.geometry.grid_px, profile.geometry.physical_grid_w)?;
    let height = extent(profile.geometry.grid_px, profile.geometry.physical_grid_h)?;
    let mut pins = Vec::new();
    for port in &profile.ports {
        let marker = parsed.pins.get(&port.id).ok_or_else(|| CanvasError::Pin {
            asset: profile.meta.id.clone(),
            port: port.id.clone(),
        })?;
        pins.push(TemplatePin {
            port_id: port.id.clone(),
            class: port.role,
            local_x: exact_px(marker.cx)?,
            local_y: exact_px(marker.cy)?,
        });
    }
    pins.sort_by(|left, right| left.port_id.cmp(&right.port_id));
    Ok(PartTemplate {
        asset_id: profile.meta.id,
        name: profile.meta.name,
        width,
        height,
        pins,
        artwork: raster_svg(&svg_text),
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
