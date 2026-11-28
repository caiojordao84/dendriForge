//! Grid thresholds, snap, camera, and the unified transform.
//!
//! Module grid appears when one 48 px module covers at least 24 screen pixels
//! (`zoom >= 0.5`). The 24 px sub-grid appears only when a half-module covers at
//! least 48 screen pixels (`zoom >= 2`). Origins snap to the half-module (24 px).
//! Terminals the user places snap to module intersections (48 px). Certified
//! registry pins keep the coordinates from `<g id="df-pins">`.

use dendri_assets::{Affine2D, Pose2D};

/// One grid module, in logical pixels. Matches the asset contract's 48 px module.
pub const MODULE_PX: i32 = 48;
/// Half-module and the sub-grid step, in logical pixels.
pub const SUBGRID_PX: i32 = 24;
/// Zoom at which the module grid turns on.
pub const MODULE_GRID_MIN_ZOOM: f64 = 0.5;
/// Zoom at which the sub-grid turns on. Below this, only the module grid is drawn.
pub const SUBGRID_MIN_ZOOM: f64 = 2.0;
const MIN_ZOOM: f64 = 0.05;
const MAX_ZOOM: f64 = 16.0;

/// What the canvas draws for the current zoom.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GridLevel {
    None,
    Module,
    ModuleAndSub,
}

#[must_use]
pub fn grid_level(zoom: f64) -> GridLevel {
    if !zoom.is_finite() || zoom < MODULE_GRID_MIN_ZOOM {
        GridLevel::None
    } else if zoom < SUBGRID_MIN_ZOOM {
        GridLevel::Module
    } else {
        GridLevel::ModuleAndSub
    }
}

/// Nearest half-module (24 px). Halfway rounds away from zero.
#[must_use]
pub fn snap_origin(value: i32) -> i32 {
    snap_step(value, SUBGRID_PX)
}

/// Nearest module intersection (48 px). Halfway rounds away from zero.
#[must_use]
pub fn snap_terminal(value: i32) -> i32 {
    snap_step(value, MODULE_PX)
}

fn snap_step(value: i32, step: i32) -> i32 {
    let value = value.clamp(-1_000_000, 1_000_000);
    let half = step / 2;
    if value >= 0 {
        value.saturating_add(half) / step * step
    } else {
        let magnitude = value.saturating_neg();
        -(magnitude.saturating_add(half) / step * step)
    }
}

/// Pan is the world point at the top-left of the view. Zoom is screen pixels per world pixel.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Camera {
    pub origin_x: f64,
    pub origin_y: f64,
    pub zoom: f64,
}

impl Default for Camera {
    fn default() -> Self {
        Self {
            origin_x: 0.0,
            origin_y: 0.0,
            zoom: 1.0,
        }
    }
}

impl Camera {
    #[must_use]
    pub fn world_to_screen(self, x: i32, y: i32) -> (f64, f64) {
        (
            (f64::from(x) - self.origin_x) * self.zoom,
            (f64::from(y) - self.origin_y) * self.zoom,
        )
    }

    #[must_use]
    pub fn screen_to_world(self, x: f64, y: f64) -> (f64, f64) {
        if self.zoom == 0.0 {
            return (self.origin_x, self.origin_y);
        }
        (self.origin_x + x / self.zoom, self.origin_y + y / self.zoom)
    }

    pub fn zoom_at(&mut self, screen_x: f64, screen_y: f64, factor: f64) {
        if !factor.is_finite() || factor <= 0.0 {
            return;
        }
        let (world_x, world_y) = self.screen_to_world(screen_x, screen_y);
        let next = (self.zoom * factor).clamp(MIN_ZOOM, MAX_ZOOM);
        self.zoom = next;
        self.origin_x = world_x - screen_x / next;
        self.origin_y = world_y - screen_y / next;
    }

    pub fn pan_screen(&mut self, dx: f64, dy: f64) {
        if self.zoom == 0.0 || !dx.is_finite() || !dy.is_finite() {
            return;
        }
        self.origin_x -= dx / self.zoom;
        self.origin_y -= dy / self.zoom;
    }

    /// Frame a world rectangle in a view, using the same zoom limits as [`Self::zoom_at`].
    pub fn zoom_to_fit(
        &mut self,
        min_x: i32,
        min_y: i32,
        max_x: i32,
        max_y: i32,
        view_w: f64,
        view_h: f64,
    ) {
        if view_w <= 1.0 || view_h <= 1.0 {
            return;
        }
        let span_x = f64::from(max_x.saturating_sub(min_x).max(1));
        let span_y = f64::from(max_y.saturating_sub(min_y).max(1));
        self.zoom = (view_w / span_x)
            .min(view_h / span_y)
            .clamp(MIN_ZOOM, MAX_ZOOM);
        self.origin_x = f64::from(min_x);
        self.origin_y = f64::from(min_y);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlacedPin {
    pub local_x: i32,
    pub local_y: i32,
}

/// Integer pose passed through the unified matrix `M`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BodyPose {
    pub origin_x: i32,
    pub origin_y: i32,
    pub width: i32,
    pub height: i32,
    pub rotation_deg: u16,
    pub mirror_x: bool,
    pub mirror_y: bool,
}

/// World position of a registry pin. Uses `dendri-assets`' unified matrix `M`.
#[must_use]
pub fn pin_world(body: BodyPose, pin: PlacedPin) -> Option<(i32, i32)> {
    let pose = Pose2D {
        x: f64::from(body.origin_x),
        y: f64::from(body.origin_y),
        rotation_deg: body.rotation_deg,
        mirror_x: body.mirror_x,
        mirror_y: body.mirror_y,
    };
    let matrix = Affine2D::from_pose(pose, f64::from(body.width), f64::from(body.height));
    let (x, y) = matrix.transform_point(f64::from(pin.local_x), f64::from(pin.local_y));
    Some((exact_i32(x)?, exact_i32(y)?))
}

fn exact_i32(value: f64) -> Option<i32> {
    if !value.is_finite() {
        return None;
    }
    let rounded = value.round();
    if (rounded - value).abs() > 1e-6 {
        return None;
    }
    i32::try_from(rounded as i64).ok()
}

#[must_use]
pub(crate) fn round_i32(value: f64) -> Option<i32> {
    if !value.is_finite() {
        return None;
    }
    i32::try_from(value.round() as i64).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use dendri_assets::CANONICAL_GRID_PX;

    fn body(origin_x: i32, origin_y: i32, rotation_deg: u16) -> BodyPose {
        BodyPose {
            origin_x,
            origin_y,
            width: 96,
            height: 96,
            rotation_deg,
            mirror_x: false,
            mirror_y: false,
        }
    }

    #[test]
    fn module_constants_match_the_asset_contract() {
        assert_eq!(MODULE_PX, i32::try_from(CANONICAL_GRID_PX).expect("grid"));
        assert_eq!(SUBGRID_PX * 2, MODULE_PX);
        const { assert!(MODULE_GRID_MIN_ZOOM < SUBGRID_MIN_ZOOM) };
    }

    #[test]
    fn grid_thresholds_are_none_then_module_then_subgrid() {
        assert_eq!(grid_level(0.49), GridLevel::None);
        assert_eq!(grid_level(0.5), GridLevel::Module);
        assert_eq!(grid_level(1.0), GridLevel::Module);
        assert_eq!(grid_level(1.99), GridLevel::Module);
        assert_eq!(grid_level(2.0), GridLevel::ModuleAndSub);
        assert_eq!(grid_level(f64::NAN), GridLevel::None);
    }

    #[test]
    fn origins_snap_to_the_half_module_and_terminals_to_intersections() {
        assert_eq!(snap_origin(0), 0);
        assert_eq!(snap_origin(10), 0);
        assert_eq!(snap_origin(12), 24);
        assert_eq!(snap_origin(-12), -24);
        assert_eq!(snap_terminal(0), 0);
        assert_eq!(snap_terminal(48), 48);
        assert_eq!(snap_terminal(24), 48);
        assert_eq!(snap_terminal(-24), -48);
    }

    #[test]
    fn cursor_zoom_keeps_the_world_point_under_the_cursor() {
        let mut camera = Camera::default();
        camera.zoom_at(100.0, 50.0, 2.0);
        let (world_x, world_y) = camera.screen_to_world(100.0, 50.0);
        assert!((world_x - 100.0).abs() < 1e-9);
        assert!((world_y - 50.0).abs() < 1e-9);
        assert!((camera.zoom - 2.0).abs() < 1e-9);
    }

    #[test]
    fn identity_pose_is_origin_plus_local_and_rotation_matches_the_stepwise_oracle() {
        let pin = PlacedPin {
            local_x: 96,
            local_y: 48,
        };
        let identity = pin_world(body(0, 0, 0), pin).expect("identity");
        assert_eq!(identity, (96, 48));

        // Stepwise M for rot 90, origin (24, 24), center (48, 48):
        // local - center = (48, 0); R90 (x, y) -> (-y, x) = (0, 48);
        // + center + origin = (0 + 48 + 24, 48 + 48 + 24) = (72, 120).
        let turned = pin_world(body(24, 24, 90), pin).expect("turned");
        assert_eq!(turned, (72, 120));
    }
}
