//! Simulation canvas: camera, grid, registry parts, orthogonal wires, outline, headless raster.
//! Colors stay `dendri-theme` tokens. The editor adapter turns them into `Color32`.

mod geom;
mod paint;
mod registry;
mod route;
mod scene;

use std::fmt;

pub use geom::{
    BodyPose, Camera, GridLevel, MODULE_GRID_MIN_ZOOM, MODULE_PX, PlacedPin, SUBGRID_MIN_ZOOM,
    SUBGRID_PX, grid_level, pin_world, snap_origin, snap_terminal,
};
pub use paint::{
    Ink, PaintOp, Raster, paint_ops, paint_ops_routed, rasterize, wires_are_orthogonal,
};
pub use registry::{
    BodyArt, PartTemplate, TemplatePin, ViewMode, ViewSpec, load_board, load_boards, load_catalog,
    load_component, load_components,
};
pub use route::{RouteCache, Routed, TRACK_PX, WireEnd, route_all};
pub use scene::{Hit, LogicLevel, OutlineEntry, Part, Scene, Selection, Signal, Wire};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CanvasError {
    Io { path: String, message: String },
    Profile { path: String, message: String },
    Svg { path: String, message: String },
    Pin { asset: String, port: String },
    Missing(String),
    Extent,
    Pose,
    Raster,
}

impl fmt::Display for CanvasError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io { path, message } => write!(f, "could not read {path}: {message}"),
            Self::Profile { path, message } => write!(f, "could not parse {path}: {message}"),
            Self::Svg { path, message } => write!(f, "could not parse pins in {path}: {message}"),
            Self::Pin { asset, port } => write!(f, "asset `{asset}` has no pin `{port}`"),
            Self::Missing(id) => write!(f, "unknown scene id `{id}`"),
            Self::Extent => write!(f, "asset extent is not a whole pixel size"),
            Self::Pose => write!(f, "rotation must be 0, 90, 180, or 270 degrees"),
            Self::Raster => write!(f, "raster size must be between 1 and 1024"),
        }
    }
}

impl std::error::Error for CanvasError {}
