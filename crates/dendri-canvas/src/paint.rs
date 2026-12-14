//! Draw list shared by the editor and the headless raster.
//! Wires stay orthogonal. Logic state changes line style, not color.

use crate::CanvasError;
use crate::geom::{self, Camera, GridLevel};
use crate::registry::BodyArt;
use crate::route::{self, orthogonal};
use crate::scene::{self, LogicLevel, Scene};
use dendri_theme::{Color, PinClass};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PaintOp {
    Backdrop,
    Grid {
        a: (i32, i32),
        b: (i32, i32),
        fine: bool,
    },
    Body {
        corners: [(i32, i32); 4],
        lit: bool,
        selected: bool,
        artwork: Option<BodyArt>,
    },
    Wire {
        points: Vec<(i32, i32)>,
        class: PinClass,
        level: LogicLevel,
    },
    Jump {
        at: (i32, i32),
        class: PinClass,
    },
    Junction {
        at: (i32, i32),
        class: PinClass,
    },
    PinMark {
        at: (i32, i32),
        class: PinClass,
        selected: bool,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ink {
    Backdrop,
    ModuleGrid,
    SubGrid,
    PartBody,
    Lit,
    Selection,
    Pin(PinClass),
}

impl Ink {
    #[must_use]
    pub const fn color(self) -> Color {
        self.color_in(&dendri_theme::ThemePalette::DARK)
    }

    #[must_use]
    pub const fn color_in(self, palette: &dendri_theme::ThemePalette) -> Color {
        match self {
            Self::Backdrop => palette.bg_main,
            Self::ModuleGrid => palette.border_subtle,
            Self::SubGrid => palette.border_main,
            Self::PartBody => palette.bg_card,
            Self::Lit => palette.status_running,
            Self::Selection => palette.accent_sky,
            Self::Pin(class) => class.color_in(palette),
        }
    }
}

#[must_use]
pub fn paint_ops(scene: &Scene, camera: &Camera, view_w: i32, view_h: i32) -> Vec<PaintOp> {
    let routed = route::route_all(&scene.wire_ends());
    paint_ops_routed(scene, camera, view_w, view_h, &routed)
}

/// Paint using already routed world-space paths.
#[must_use]
pub fn paint_ops_routed(
    scene: &Scene,
    camera: &Camera,
    view_w: i32,
    view_h: i32,
    routed: &route::Routed,
) -> Vec<PaintOp> {
    let mut ops = vec![PaintOp::Backdrop];
    ops.extend(grid_ops(camera, view_w, view_h));
    let selection = scene.selection();
    for (id, part) in scene_parts(scene) {
        if let Some(corners) = scene::corners_of(part) {
            let selected =
                matches!(selection, crate::scene::Selection::Part(selected) if selected == id);
            ops.push(PaintOp::Body {
                corners,
                lit: part.lit,
                selected,
                artwork: part.artwork.clone(),
            });
        }
    }
    let mut marker_classes = std::collections::BTreeMap::new();
    for (id, points) in &routed.points {
        if let Some(wire) = scene.wire(id) {
            for &point in points {
                marker_classes.entry(point).or_insert(wire.class);
            }
            ops.push(PaintOp::Wire {
                points: points.clone(),
                class: wire.class,
                level: wire.level,
            });
        }
    }
    for at in &routed.jumps {
        ops.push(PaintOp::Jump {
            at: *at,
            class: marker_classes.get(at).copied().unwrap_or(PinClass::Passive),
        });
    }
    for at in &routed.junctions {
        ops.push(PaintOp::Junction {
            at: *at,
            class: marker_classes.get(at).copied().unwrap_or(PinClass::Passive),
        });
    }
    for (id, part) in scene_parts(scene) {
        for pin in &part.pins {
            let Some(at) = scene.pin_world(id, &pin.port_id) else {
                continue;
            };
            let selected = matches!(
                selection,
                crate::scene::Selection::Terminal { part, port } if part == id && port == &pin.port_id
            );
            ops.push(PaintOp::PinMark {
                at,
                class: pin.class,
                selected,
            });
        }
    }
    ops
}

fn scene_parts(scene: &Scene) -> Vec<(&str, &scene::Part)> {
    scene.parts_slice()
}

fn grid_ops(camera: &Camera, view_w: i32, view_h: i32) -> Vec<PaintOp> {
    let level = geom::grid_level(camera.zoom);
    if matches!(level, GridLevel::None) || view_w <= 0 || view_h <= 0 {
        return Vec::new();
    }
    let (left, top) = camera.screen_to_world(0.0, 0.0);
    let (right, bottom) = camera.screen_to_world(f64::from(view_w), f64::from(view_h));
    let mut ops = Vec::new();
    if matches!(level, GridLevel::ModuleAndSub) {
        ops.extend(lines(left, top, right, bottom, geom::SUBGRID_PX, true));
    }
    ops.extend(lines(left, top, right, bottom, geom::MODULE_PX, false));
    ops
}

fn lines(left: f64, top: f64, right: f64, bottom: f64, step: i32, fine: bool) -> Vec<PaintOp> {
    let mut ops = Vec::new();
    let x0 = align_down(left.min(right), step);
    let x1 = align_down(left.max(right), step);
    let y0 = align_down(top.min(bottom), step);
    let y1 = align_down(top.max(bottom), step);
    let mut x = x0;
    while x <= x1 {
        ops.push(PaintOp::Grid {
            a: (x, y0),
            b: (x, y1),
            fine,
        });
        let next = x.saturating_add(step);
        if next == x {
            break;
        }
        x = next;
    }
    let mut y = y0;
    while y <= y1 {
        ops.push(PaintOp::Grid {
            a: (x0, y),
            b: (x1, y),
            fine,
        });
        let next = y.saturating_add(step);
        if next == y {
            break;
        }
        y = next;
    }
    ops
}

fn align_down(value: f64, step: i32) -> i32 {
    let step_f = f64::from(step);
    if step_f == 0.0 || !value.is_finite() {
        return 0;
    }
    geom::round_i32((value / step_f).floor() * step_f).unwrap_or(0)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Raster {
    pub width: u32,
    pub height: u32,
    pixels: Vec<u8>,
}

impl Raster {
    #[must_use]
    pub fn pixel(&self, x: i32, y: i32) -> Option<Color> {
        let index = pixel_index(self.width, self.height, x, y)?;
        let r = *self.pixels.get(index)?;
        let g = *self.pixels.get(index.saturating_add(1))?;
        let b = *self.pixels.get(index.saturating_add(2))?;
        let a = *self.pixels.get(index.saturating_add(3))?;
        Some(Color { r, g, b, a })
    }
}

pub fn rasterize(
    ops: &[PaintOp],
    camera: &Camera,
    width: u32,
    height: u32,
) -> Result<Raster, CanvasError> {
    if width == 0 || height == 0 || width > 1024 || height > 1024 {
        return Err(CanvasError::Raster);
    }
    let count = width
        .checked_mul(height)
        .and_then(|n| n.checked_mul(4))
        .ok_or(CanvasError::Raster)?;
    let len = usize::try_from(count).map_err(|_| CanvasError::Raster)?;
    let mut raster = Raster {
        width,
        height,
        pixels: vec![0; len],
    };
    for op in ops {
        match op {
            PaintOp::Backdrop => fill_rect(&mut raster, 0, 0, width, height, Ink::Backdrop.color()),
            PaintOp::Grid { a, b, fine } => {
                let ink = if *fine { Ink::SubGrid } else { Ink::ModuleGrid };
                stroke(
                    &mut raster,
                    camera,
                    &[*a, *b],
                    ink.color(),
                    LogicLevel::High,
                );
            }
            PaintOp::Body {
                corners,
                lit,
                selected,
                artwork,
            } => {
                if let Some(art) = artwork {
                    blit_art(&mut raster, camera, corners, art);
                } else {
                    let ink = if *lit { Ink::Lit } else { Ink::PartBody };
                    fill_quad(&mut raster, camera, corners, ink.color());
                }
                if *selected {
                    stroke(
                        &mut raster,
                        camera,
                        &quad_loop(corners),
                        Ink::Selection.color(),
                        LogicLevel::High,
                    );
                }
            }
            PaintOp::Wire {
                points,
                class,
                level,
            } => {
                stroke(
                    &mut raster,
                    camera,
                    points,
                    Ink::Pin(*class).color(),
                    *level,
                );
            }
            PaintOp::Jump { at, class } | PaintOp::Junction { at, class } => {
                mark(&mut raster, camera, *at, Ink::Pin(*class).color());
            }
            PaintOp::PinMark {
                at,
                class,
                selected,
            } => {
                mark(&mut raster, camera, *at, Ink::Pin(*class).color());
                if *selected {
                    mark(&mut raster, camera, *at, Ink::Selection.color());
                }
            }
        }
    }
    Ok(raster)
}

fn quad_loop(corners: &[(i32, i32); 4]) -> Vec<(i32, i32)> {
    let mut points = Vec::new();
    for corner in corners {
        points.push(*corner);
    }
    if let Some(first) = corners.first() {
        points.push(*first);
    }
    points
}

fn fill_rect(raster: &mut Raster, x: u32, y: u32, w: u32, h: u32, color: Color) {
    let x1 = x.saturating_add(w).min(raster.width);
    let y1 = y.saturating_add(h).min(raster.height);
    let mut py = y;
    while py < y1 {
        let mut px = x;
        while px < x1 {
            put(
                raster,
                i32::try_from(px).unwrap_or(0),
                i32::try_from(py).unwrap_or(0),
                color,
            );
            px = px.saturating_add(1);
        }
        py = py.saturating_add(1);
    }
}

fn blit_art(raster: &mut Raster, camera: &Camera, corners: &[(i32, i32); 4], art: &BodyArt) {
    let mut min_x = i32::MAX;
    let mut min_y = i32::MAX;
    let mut max_x = i32::MIN;
    let mut max_y = i32::MIN;
    for corner in corners {
        min_x = min_x.min(corner.0);
        min_y = min_y.min(corner.1);
        max_x = max_x.max(corner.0);
        max_y = max_y.max(corner.1);
    }
    let span_x = max_x.saturating_sub(min_x).max(1);
    let span_y = max_y.saturating_sub(min_y).max(1);
    let mut y = min_y;
    while y < max_y {
        let mut x = min_x;
        while x < max_x {
            if inside(corners, x, y)
                && let Some(color) = sample_art(
                    art,
                    f64::from(x.saturating_sub(min_x)) / f64::from(span_x),
                    f64::from(y.saturating_sub(min_y)) / f64::from(span_y),
                )
            {
                plot(raster, camera, x, y, color);
            }
            x = x.saturating_add(1);
        }
        y = y.saturating_add(1);
    }
}

fn sample_art(art: &BodyArt, u: f64, v: f64) -> Option<Color> {
    if art.width == 0 || art.height == 0 {
        return None;
    }
    let x = (u.clamp(0.0, 0.999) * f64::from(art.width)).floor();
    let y = (v.clamp(0.0, 0.999) * f64::from(art.height)).floor();
    let xi = u32::try_from(x as i64).ok()?;
    let yi = u32::try_from(y as i64).ok()?;
    if xi >= art.width || yi >= art.height {
        return None;
    }
    let index = usize::try_from(yi)
        .ok()?
        .checked_mul(usize::try_from(art.width).ok()?)?
        .checked_add(usize::try_from(xi).ok()?)?
        .checked_mul(4)?;
    let r = *art.rgba.get(index)?;
    let g = *art.rgba.get(index.saturating_add(1))?;
    let b = *art.rgba.get(index.saturating_add(2))?;
    let a = *art.rgba.get(index.saturating_add(3))?;
    if a == 0 {
        return None;
    }
    Some(Color { r, g, b, a })
}

fn fill_quad(raster: &mut Raster, camera: &Camera, corners: &[(i32, i32); 4], color: Color) {
    let mut min_x = i32::MAX;
    let mut min_y = i32::MAX;
    let mut max_x = i32::MIN;
    let mut max_y = i32::MIN;
    for corner in corners {
        min_x = min_x.min(corner.0);
        min_y = min_y.min(corner.1);
        max_x = max_x.max(corner.0);
        max_y = max_y.max(corner.1);
    }
    let mut y = min_y;
    while y < max_y {
        let mut x = min_x;
        while x < max_x {
            if inside(corners, x, y) {
                plot(raster, camera, x, y, color);
            }
            x = x.saturating_add(1);
        }
        y = y.saturating_add(1);
    }
}

fn inside(corners: &[(i32, i32); 4], x: i32, y: i32) -> bool {
    let mut sign = 0_i64;
    for index in 0..4 {
        let Some(a) = corners.get(index) else {
            return false;
        };
        let Some(b) = corners.get((index + 1) % 4) else {
            return false;
        };
        let cross = i64::from(b.0.saturating_sub(a.0)) * i64::from(y.saturating_sub(a.1))
            - i64::from(b.1.saturating_sub(a.1)) * i64::from(x.saturating_sub(a.0));
        if cross == 0 {
            continue;
        }
        let next = cross.signum();
        if sign == 0 {
            sign = next;
        } else if next != sign {
            return false;
        }
    }
    true
}

fn stroke(
    raster: &mut Raster,
    camera: &Camera,
    points: &[(i32, i32)],
    color: Color,
    level: LogicLevel,
) {
    let mut previous: Option<(i32, i32)> = None;
    for point in points {
        if let Some(prev) = previous
            && (prev.0 == point.0 || prev.1 == point.1)
        {
            trace(raster, camera, prev, *point, color, level);
        }
        previous = Some(*point);
    }
}

fn trace(
    raster: &mut Raster,
    camera: &Camera,
    a: (i32, i32),
    b: (i32, i32),
    color: Color,
    level: LogicLevel,
) {
    if a.1 == b.1 {
        let (lo, hi) = if a.0 <= b.0 { (a.0, b.0) } else { (b.0, a.0) };
        let mut x = lo;
        while x <= hi {
            if dash(level, x, a.1) {
                plot(raster, camera, x, a.1, color);
            }
            if x == hi {
                break;
            }
            x = x.saturating_add(1);
        }
    } else if a.0 == b.0 {
        let (lo, hi) = if a.1 <= b.1 { (a.1, b.1) } else { (b.1, a.1) };
        let mut y = lo;
        while y <= hi {
            if dash(level, a.0, y) {
                plot(raster, camera, a.0, y, color);
            }
            if y == hi {
                break;
            }
            y = y.saturating_add(1);
        }
    }
}

fn dash(level: LogicLevel, x: i32, y: i32) -> bool {
    match level {
        LogicLevel::High => true,
        LogicLevel::Low => (x / 4 + y / 4).rem_euclid(2) == 0,
        LogicLevel::Idle => (x / 2 + y / 2).rem_euclid(2) == 0,
    }
}

fn mark(raster: &mut Raster, camera: &Camera, at: (i32, i32), color: Color) {
    for dy in -1..=1 {
        for dx in -1..=1 {
            plot(
                raster,
                camera,
                at.0.saturating_add(dx),
                at.1.saturating_add(dy),
                color,
            );
        }
    }
}

fn plot(raster: &mut Raster, camera: &Camera, x: i32, y: i32, color: Color) {
    let (sx, sy) = camera.world_to_screen(x, y);
    let Some(px) = geom::round_i32(sx) else {
        return;
    };
    let Some(py) = geom::round_i32(sy) else {
        return;
    };
    put(raster, px, py, color);
}

fn put(raster: &mut Raster, x: i32, y: i32, color: Color) {
    let Some(index) = pixel_index(raster.width, raster.height, x, y) else {
        return;
    };
    if let Some(slot) = raster.pixels.get_mut(index) {
        *slot = color.r;
    }
    if let Some(slot) = raster.pixels.get_mut(index.saturating_add(1)) {
        *slot = color.g;
    }
    if let Some(slot) = raster.pixels.get_mut(index.saturating_add(2)) {
        *slot = color.b;
    }
    if let Some(slot) = raster.pixels.get_mut(index.saturating_add(3)) {
        *slot = color.a;
    }
}

fn pixel_index(width: u32, height: u32, x: i32, y: i32) -> Option<usize> {
    if x < 0 || y < 0 {
        return None;
    }
    let x = u32::try_from(x).ok()?;
    let y = u32::try_from(y).ok()?;
    if x >= width || y >= height {
        return None;
    }
    let row = y.checked_mul(width)?;
    let cell = row.checked_add(x)?;
    cell.checked_mul(4).and_then(|n| usize::try_from(n).ok())
}

#[must_use]
pub fn wires_are_orthogonal(ops: &[PaintOp]) -> bool {
    ops.iter().all(|op| match op {
        PaintOp::Wire { points, .. } => orthogonal(points),
        PaintOp::Grid { a, b, .. } => a.0 == b.0 || a.1 == b.1,
        PaintOp::Backdrop
        | PaintOp::Body { .. }
        | PaintOp::Jump { .. }
        | PaintOp::Junction { .. }
        | PaintOp::PinMark { .. } => true,
    })
}
