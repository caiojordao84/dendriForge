//! Headless window manager for Floating and Tiling (dwindle).
//!
//! Integer logical pixels. No `egui` dependency. The shell arranges windows;
//! it does not store application documents.

use std::collections::{BTreeMap, BTreeSet};

/// Default first-child share of a new split, in per-mille.
const DEFAULT_RATIO: u16 = 500;

/// Reachable title-bar strip, in logical pixels (compact target size).
const VISIBLE_STRIP: i32 = 24;

/// Logical rectangle. `w` and `h` are positive for a live window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

/// Identifier of one numbered workspace. This shell starts with 1, 2, and 3.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct WorkspaceId(u32);

impl WorkspaceId {
    pub const ONE: Self = Self(1);
    pub const TWO: Self = Self(2);
    pub const THREE: Self = Self(3);
}

impl core::fmt::Display for WorkspaceId {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "{}", self.0)
    }
}

impl WorkspaceId {
    /// Workspace numbers run from 1 through 9 (`F13`).
    pub const MAX: u32 = 9;

    #[must_use]
    pub const fn number(self) -> u32 {
        self.0
    }
}

/// Resolve a workspace number in `1..=9`.
pub fn workspace_id(n: u32) -> Result<WorkspaceId, WmError> {
    if (1..=WorkspaceId::MAX).contains(&n) {
        Ok(WorkspaceId(n))
    } else {
        Err(WmError::UnknownWorkspace(n))
    }
}

/// Stable id of one window. Allocated by [`Shell::open`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct WindowId(u64);

impl core::fmt::Display for WindowId {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// Layout mode for one workspace. Floating is the default.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Floating,
    Dwindle,
}

/// How a window should open. The shell consults [`WINDOW_RULES`] by tag.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WindowRule {
    pub min_w: i32,
    pub min_h: i32,
    pub preferred_w: i32,
    pub preferred_h: i32,
    pub open_floating: bool,
    pub centered: bool,
    pub pin_on_top: bool,
}

impl WindowRule {
    #[must_use]
    pub const fn new(min_w: i32, min_h: i32) -> Self {
        Self {
            min_w,
            min_h,
            preferred_w: min_w,
            preferred_h: min_h,
            open_floating: false,
            centered: false,
            pin_on_top: false,
        }
    }

    /// Open this window pinned above unpinned windows.
    #[must_use]
    pub const fn with_pin(mut self) -> Self {
        self.pin_on_top = true;
        self
    }

    /// Float and center without inserting the window into the dwindle tree.
    #[must_use]
    pub const fn floating_centered(
        min_w: i32,
        min_h: i32,
        preferred_w: i32,
        preferred_h: i32,
    ) -> Self {
        Self {
            min_w,
            min_h,
            preferred_w,
            preferred_h,
            open_floating: true,
            centered: true,
            pin_on_top: false,
        }
    }
}

/// One row of [`WINDOW_RULES`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WindowRuleEntry {
    pub tag: u64,
    pub rule: WindowRule,
}

/// Settings window tag. Callers that open Settings use 7.
pub const SETTINGS_TAG: u64 = 7;

/// In-shell dialog (keyboard shortcuts). Not an application kind.
pub const DIALOG_TAG: u64 = 8;

/// Declarative launch rules (`F13`). Settings and dialogs float, centered,
/// and stay out of the tiled tree. I3 still enforces `min_w` and `min_h`.
pub const WINDOW_RULES: &[WindowRuleEntry] = &[
    WindowRuleEntry {
        tag: SETTINGS_TAG,
        rule: WindowRule::floating_centered(320, 240, 480, 360),
    },
    WindowRuleEntry {
        tag: DIALOG_TAG,
        rule: WindowRule::floating_centered(320, 200, 420, 280),
    },
];

/// Rule for `tag`, or a tiled window of `min_w` by `min_h` when the table has no row.
#[must_use]
pub fn rule_for(tag: u64, min_w: i32, min_h: i32) -> WindowRule {
    for entry in WINDOW_RULES {
        if entry.tag == tag {
            return entry.rule;
        }
    }
    WindowRule::new(min_w, min_h)
}

/// Cardinal direction for [`Shell::focus_dir`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    Left,
    Right,
    Up,
    Down,
}

/// Where a window was placed by [`Shell::layout`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Placed {
    pub id: WindowId,
    pub rect: Rect,
    pub floating: bool,
    pub pinned: bool,
    pub maximized: bool,
}

/// Which border of a floating window a drag resizes (`F9`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResizeEdge {
    Left,
    Right,
    Top,
    Bottom,
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
}

/// Screen-edge and corner quick-tiling zones (`F9`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SnapZone {
    LeftHalf,
    RightHalf,
    TopHalf,
    BottomHalf,
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
    Maximize,
}

/// Interactive drop target when dragging one tiled window onto another (`F10`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TileDrop {
    Swap,
    Left,
    Right,
    Top,
    Bottom,
}

/// Interactive divider between the two children of a dwindle split node (`F10`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SplitHandle {
    /// Pre-order index of the split node in the active workspace's dwindle tree.
    pub index: usize,
    /// Gap rectangle in workspace coordinates.
    pub rect: Rect,
    /// True for a left/right split (vertical divider bar dragged horizontally).
    pub vertical: bool,
}

/// Choose swap vs edge-split drop zone for pointer `(x, y)` inside `target`.
#[must_use]
pub fn tile_drop_zone(target: Rect, x: i32, y: i32) -> TileDrop {
    if target.w <= 0 || target.h <= 0 {
        return TileDrop::Swap;
    }
    let rx = x.saturating_sub(target.x).clamp(0, target.w);
    let ry = y.saturating_sub(target.y).clamp(0, target.h);
    let left_pct = i64::from(rx) * 100 / i64::from(target.w);
    let right_pct = i64::from(target.w.saturating_sub(rx)) * 100 / i64::from(target.w);
    let top_pct = i64::from(ry) * 100 / i64::from(target.h);
    let bottom_pct = i64::from(target.h.saturating_sub(ry)) * 100 / i64::from(target.h);
    let min_x = left_pct.min(right_pct);
    let min_y = top_pct.min(bottom_pct);
    if min_x >= 25 && min_y >= 25 {
        return TileDrop::Swap;
    }
    if min_x <= min_y {
        if left_pct <= right_pct {
            TileDrop::Left
        } else {
            TileDrop::Right
        }
    } else if top_pct <= bottom_pct {
        TileDrop::Top
    } else {
        TileDrop::Bottom
    }
}

/// Preview rectangle inside `target` for one [`TileDrop`] zone.
#[must_use]
pub fn tile_drop_preview(target: Rect, zone: TileDrop) -> Rect {
    let half_w = (target.w / 2).max(1);
    let half_h = (target.h / 2).max(1);
    let rest_w = target.w.saturating_sub(half_w).max(1);
    let rest_h = target.h.saturating_sub(half_h).max(1);
    match zone {
        TileDrop::Swap => target,
        TileDrop::Left => Rect {
            x: target.x,
            y: target.y,
            w: half_w,
            h: target.h.max(1),
        },
        TileDrop::Right => Rect {
            x: target.x.saturating_add(half_w),
            y: target.y,
            w: rest_w,
            h: target.h.max(1),
        },
        TileDrop::Top => Rect {
            x: target.x,
            y: target.y,
            w: target.w.max(1),
            h: half_h,
        },
        TileDrop::Bottom => Rect {
            x: target.x,
            y: target.y.saturating_add(half_h),
            w: target.w.max(1),
            h: rest_h,
        },
    }
}

/// Rectangle for one snap zone inside `bounds`.
#[must_use]
pub fn snap_rect(bounds: Rect, zone: SnapZone) -> Rect {
    let half_w = (bounds.w / 2).max(1);
    let half_h = (bounds.h / 2).max(1);
    let rest_w = bounds.w.saturating_sub(half_w).max(1);
    let rest_h = bounds.h.saturating_sub(half_h).max(1);
    let right = bounds.x.saturating_add(half_w);
    let bottom = bounds.y.saturating_add(half_h);
    match zone {
        SnapZone::LeftHalf => Rect {
            x: bounds.x,
            y: bounds.y,
            w: half_w,
            h: bounds.h.max(1),
        },
        SnapZone::RightHalf => Rect {
            x: right,
            y: bounds.y,
            w: rest_w,
            h: bounds.h.max(1),
        },
        SnapZone::TopHalf => Rect {
            x: bounds.x,
            y: bounds.y,
            w: bounds.w.max(1),
            h: half_h,
        },
        SnapZone::BottomHalf => Rect {
            x: bounds.x,
            y: bottom,
            w: bounds.w.max(1),
            h: rest_h,
        },
        SnapZone::TopLeft => Rect {
            x: bounds.x,
            y: bounds.y,
            w: half_w,
            h: half_h,
        },
        SnapZone::TopRight => Rect {
            x: right,
            y: bounds.y,
            w: rest_w,
            h: half_h,
        },
        SnapZone::BottomLeft => Rect {
            x: bounds.x,
            y: bottom,
            w: half_w,
            h: rest_h,
        },
        SnapZone::BottomRight => Rect {
            x: right,
            y: bottom,
            w: rest_w,
            h: rest_h,
        },
        SnapZone::Maximize => Rect {
            x: bounds.x,
            y: bounds.y,
            w: bounds.w.max(1),
            h: bounds.h.max(1),
        },
    }
}

/// Snap zone under a pointer in workspace coordinates. Corners are quarters,
/// side edges are halves, and the top edge maximizes.
#[must_use]
pub fn snap_zone_at(bounds: Rect, x: i32, y: i32) -> Option<SnapZone> {
    if bounds.w <= 0 || bounds.h <= 0 {
        return None;
    }
    let right = bounds.x.saturating_add(bounds.w);
    let bottom = bounds.y.saturating_add(bounds.h);
    if x < bounds.x || y < bounds.y || x >= right || y >= bottom {
        return None;
    }
    let margin = 24;
    let near_left = x < bounds.x.saturating_add(margin);
    let near_right = x >= right.saturating_sub(margin);
    let near_top = y < bounds.y.saturating_add(margin);
    let near_bottom = y >= bottom.saturating_sub(margin);
    if near_top && near_left {
        Some(SnapZone::TopLeft)
    } else if near_top && near_right {
        Some(SnapZone::TopRight)
    } else if near_bottom && near_left {
        Some(SnapZone::BottomLeft)
    } else if near_bottom && near_right {
        Some(SnapZone::BottomRight)
    } else if near_left {
        Some(SnapZone::LeftHalf)
    } else if near_right {
        Some(SnapZone::RightHalf)
    } else if near_bottom {
        Some(SnapZone::BottomHalf)
    } else if near_top {
        Some(SnapZone::Maximize)
    } else {
        None
    }
}

/// Failure of a window-manager operation. [`WmError::Invariant`] means the
/// trial state broke a structural rule and was discarded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WmError {
    BadMin,
    BadBounds,
    BadRatio(u16),
    UnknownWindow(WindowId),
    UnknownWorkspace(u32),
    BelowMin,
    DoesNotFit,
    LastTiled,
    NotFloating(WindowId),
    NotTiled(WindowId),
    NotInDwindle,
    NoNeighbor,
    EmptyFocus,
    WorkspaceNotEmpty(u32),
    Invariant(InvariantViolation),
}

impl core::fmt::Display for WmError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::BadMin => write!(f, "minimum size must be positive"),
            Self::BadBounds => write!(f, "bounds or gaps are invalid"),
            Self::BadRatio(ratio) => write!(f, "split ratio {ratio} is outside 1..=999"),
            Self::UnknownWindow(id) => write!(f, "unknown window {id}"),
            Self::UnknownWorkspace(id) => write!(f, "unknown workspace {id}"),
            Self::BelowMin => write!(f, "window would shrink below its minimum"),
            Self::DoesNotFit => write!(f, "layout does not fit the workspace"),
            Self::LastTiled => write!(f, "the last tiled window cannot leave the partition"),
            Self::NotFloating(id) => write!(f, "window {id} is not floating"),
            Self::NotTiled(id) => write!(f, "window {id} is not in the dwindle tree"),
            Self::NotInDwindle => write!(f, "float toggle applies in Tiling (dwindle) mode"),
            Self::NoNeighbor => write!(f, "no window in that direction"),
            Self::EmptyFocus => write!(f, "workspace has no window to focus"),
            Self::WorkspaceNotEmpty(id) => {
                write!(f, "workspace {id} still has open windows")
            }
            Self::Invariant(v) => write!(f, "invariant violated: {v}"),
        }
    }
}

impl std::error::Error for WmError {}

/// A broken tiling invariant. Successful operations never leave one of these in place.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InvariantViolation {
    Overlap {
        a: WindowId,
        b: WindowId,
    },
    Gap {
        expected: i32,
        found: i32,
    },
    Area {
        leaves: i64,
        gaps: i64,
        content: i64,
    },
    BelowMin {
        id: WindowId,
        w: i32,
        h: i32,
        min_w: i32,
        min_h: i32,
    },
    DoesNotFit,
    Orphan(WindowId),
    Missing(WindowId),
    Duplicate(WindowId),
    Focus,
    ZOrder,
    BadRatio,
    MutatedOnError,
}

impl core::fmt::Display for InvariantViolation {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Overlap { a, b } => write!(f, "tiled leaves {a} and {b} overlap"),
            Self::Gap { expected, found } => {
                write!(f, "sibling gap {found} does not equal {expected}")
            }
            Self::Area {
                leaves,
                gaps,
                content,
            } => {
                write!(
                    f,
                    "leaf area {leaves} plus gaps {gaps} != content {content}"
                )
            }
            Self::BelowMin {
                id,
                w,
                h,
                min_w,
                min_h,
            } => {
                write!(f, "window {id} is {w}x{h}, minimum {min_w}x{min_h}")
            }
            Self::DoesNotFit => write!(f, "partition does not fit"),
            Self::Orphan(id) => write!(f, "tree contains unexpected window {id}"),
            Self::Missing(id) => write!(f, "tiled window {id} is missing from the tree"),
            Self::Duplicate(id) => write!(f, "window {id} appears twice in the tree"),
            Self::Focus => write!(f, "focus is not a live window"),
            Self::ZOrder => write!(f, "z-order is not a permutation of the windows"),
            Self::BadRatio => write!(f, "stored split ratio is outside 1..=999"),
            Self::MutatedOnError => write!(f, "a refused operation changed the shell"),
        }
    }
}

impl std::error::Error for InvariantViolation {}

/// Result of feeding a byte string to [`fuzz_operation_sequence`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FuzzReport {
    pub applied: u32,
    pub refused: u32,
    pub violations: Vec<InvariantViolation>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Node {
    Leaf(WindowId),
    Split {
        vertical: bool,
        ratio: u16,
        first: Box<Node>,
        second: Box<Node>,
    },
}

impl Node {
    fn contains(&self, id: WindowId) -> bool {
        match self {
            Self::Leaf(found) => *found == id,
            Self::Split { first, second, .. } => first.contains(id) || second.contains(id),
        }
    }

    fn is_exact_leaf(&self, id: WindowId) -> bool {
        matches!(self, Self::Leaf(found) if *found == id)
    }

    fn first_leaf(&self) -> Option<WindowId> {
        match self {
            Self::Leaf(id) => Some(*id),
            Self::Split { first, .. } => first.first_leaf(),
        }
    }

    fn leaf_count(&self) -> usize {
        match self {
            Self::Leaf(_) => 1,
            Self::Split { first, second, .. } => first.leaf_count() + second.leaf_count(),
        }
    }

    fn leaves(&self, out: &mut Vec<WindowId>) {
        match self {
            Self::Leaf(id) => out.push(*id),
            Self::Split { first, second, .. } => {
                first.leaves(out);
                second.leaves(out);
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Window {
    min_w: i32,
    min_h: i32,
    floating: Rect,
    maximized: bool,
    restore: Option<Rect>,
    tag: u64,
    floating_override: bool,
    pinned: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Workspace {
    mode: Mode,
    windows: BTreeMap<WindowId, Window>,
    tree: Option<Node>,
    focus: Option<WindowId>,
    /// Back to front.
    z_order: Vec<WindowId>,
    /// One tiled window fills the workspace (`F10`).
    monocle: bool,
}

impl Workspace {
    fn empty() -> Self {
        Self {
            mode: Mode::Floating,
            windows: BTreeMap::new(),
            tree: None,
            focus: None,
            z_order: Vec::new(),
            monocle: false,
        }
    }
}

/// Floating z-order plus a dwindle split tree for every numbered workspace.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shell {
    bounds: Rect,
    gaps_in: i32,
    gaps_out: i32,
    visible_w: i32,
    visible_h: i32,
    workspaces: BTreeMap<WorkspaceId, Workspace>,
    active: WorkspaceId,
    next_id: u64,
}

impl Shell {
    /// Build a shell with workspaces 1, 2, and 3 in Floating mode.
    ///
    /// `gaps_in` is the gap between tiled siblings. `gaps_out` insets the
    /// partition from `bounds`. Both are logical pixels and must be >= 0.
    pub fn try_new(bounds: Rect, gaps_in: i32, gaps_out: i32) -> Result<Self, WmError> {
        if gaps_in < 0 || gaps_out < 0 {
            return Err(WmError::BadBounds);
        }
        let _ = content_rect(bounds, gaps_out)?;
        let mut workspaces = BTreeMap::new();
        for n in 1..=3 {
            let id = workspace_id(n).map_err(|_| WmError::BadBounds)?;
            workspaces.insert(id, Workspace::empty());
        }
        Ok(Self {
            bounds,
            gaps_in,
            gaps_out,
            visible_w: VISIBLE_STRIP,
            visible_h: VISIBLE_STRIP,
            workspaces,
            active: WorkspaceId::ONE,
            next_id: 1,
        })
    }

    pub fn active_workspace(&self) -> WorkspaceId {
        self.active
    }

    pub fn mode(&self) -> Result<Mode, WmError> {
        Ok(self.active_ws()?.mode)
    }

    pub fn focus(&self) -> Result<Option<WindowId>, WmError> {
        Ok(self.active_ws()?.focus)
    }

    pub fn tag(&self, id: WindowId) -> Result<u64, WmError> {
        let ws_id = self.locate(id).ok_or(WmError::UnknownWindow(id))?;
        let ws = self.ws(ws_id)?;
        ws.windows
            .get(&id)
            .map(|window| window.tag)
            .ok_or(WmError::UnknownWindow(id))
    }

    /// Z-order of the active workspace, back to front.
    pub fn window_ids(&self) -> Result<Vec<WindowId>, WmError> {
        Ok(self.active_ws()?.z_order.clone())
    }

    pub fn open(&mut self, min_w: i32, min_h: i32, tag: u64) -> Result<WindowId, WmError> {
        self.open_with_rule(rule_for(tag, min_w, min_h), tag)
    }

    /// Open with an explicit rule. [`Shell::open`] uses [`rule_for`].
    pub fn open_with_rule(&mut self, rule: WindowRule, tag: u64) -> Result<WindowId, WmError> {
        if rule.min_w < 1
            || rule.min_h < 1
            || rule.preferred_w < rule.min_w
            || rule.preferred_h < rule.min_h
        {
            return Err(WmError::BadMin);
        }
        self.transact(|shell| shell.insert_window(rule, tag))
    }

    /// Open a window floating and centered, outside the tiled tree (`F13`).
    pub fn open_floating_centered(
        &mut self,
        min_w: i32,
        min_h: i32,
        tag: u64,
    ) -> Result<WindowId, WmError> {
        let rule = WindowRule::floating_centered(min_w, min_h, min_w.max(480), min_h.max(360));
        self.open_with_rule(rule, tag)
    }

    /// Place a floating window in the middle of the workspace.
    pub fn center_floating(&mut self, id: WindowId) -> Result<(), WmError> {
        self.transact(|shell| shell.center_id(id))
    }

    pub fn close(&mut self, id: WindowId) -> Result<(), WmError> {
        self.transact(|shell| shell.close_id(id))
    }

    pub fn focus_next(&mut self) -> Result<(), WmError> {
        self.transact(|shell| shell.cycle_focus(1))
    }

    pub fn focus_prev(&mut self) -> Result<(), WmError> {
        self.transact(|shell| shell.cycle_focus(-1))
    }

    pub fn focus_dir(&mut self, direction: Direction) -> Result<(), WmError> {
        self.transact(|shell| shell.focus_direction(direction))
    }

    pub fn move_by(&mut self, id: WindowId, dx: i32, dy: i32) -> Result<(), WmError> {
        self.transact(|shell| shell.move_floating(id, dx, dy))
    }

    pub fn resize(&mut self, id: WindowId, dw: i32, dh: i32) -> Result<(), WmError> {
        self.transact(|shell| shell.resize_window(id, dw, dh))
    }

    /// Resize one floating edge or corner. A tiled window changes its parent split instead.
    pub fn resize_edge(
        &mut self,
        id: WindowId,
        edge: ResizeEdge,
        dx: i32,
        dy: i32,
    ) -> Result<(), WmError> {
        self.transact(|shell| shell.resize_edge_id(id, edge, dx, dy))
    }

    /// Exchange the focused tiled window with the neighbor in `direction` (`F10`).
    pub fn swap_dir(&mut self, direction: Direction) -> Result<(), WmError> {
        self.transact(|shell| shell.swap_direction(direction))
    }

    /// Exchange two specific tiled windows in the active workspace (`F10`).
    pub fn swap_windows(&mut self, a: WindowId, b: WindowId) -> Result<(), WmError> {
        self.dock_tiled(a, b, TileDrop::Swap)
    }

    /// Reorganize `source` relative to `target` in the dwindle tree: swap their
    /// slots or detach `source` and split `target` along an edge (`F10`).
    pub fn dock_tiled(
        &mut self,
        source: WindowId,
        target: WindowId,
        zone: TileDrop,
    ) -> Result<(), WmError> {
        self.transact(|shell| shell.dock_tiled_id(source, target, zone))
    }

    /// Toggle the focused window's parent split between horizontal and vertical (`F10`).
    pub fn flip_split(&mut self, id: WindowId) -> Result<(), WmError> {
        self.transact(|shell| shell.flip_split_id(id))
    }

    /// Show only the focused tiled window, or return to the dwindle tree (`F10`).
    pub fn toggle_monocle(&mut self) -> Result<bool, WmError> {
        self.transact(|shell| shell.toggle_monocle_id())
    }

    /// Enter monocle focusing `id`, or restore the dwindle tree when `id` is
    /// already the active monocle window (`F10`).
    pub fn toggle_monocle_for(&mut self, id: WindowId) -> Result<bool, WmError> {
        self.transact(|shell| shell.toggle_monocle_for_id(id))
    }

    pub fn monocle(&self) -> Result<bool, WmError> {
        Ok(self.active_ws()?.monocle)
    }

    /// Interactive divider handles for every split in the active dwindle tree (`F10`).
    pub fn split_handles(&self) -> Result<Vec<SplitHandle>, WmError> {
        let ws = self.active_ws()?;
        if ws.mode != Mode::Dwindle || ws.monocle {
            return Ok(Vec::new());
        }
        let Some(tree) = &ws.tree else {
            return Ok(Vec::new());
        };
        let content = content_rect(self.bounds, self.gaps_out)?;
        let mut out = Vec::new();
        let mut next_index = 0usize;
        collect_split_handles(tree, content, self.gaps_in, &mut next_index, &mut out)
            .map_err(lift)?;
        Ok(out)
    }

    /// Move split divider `index` to workspace coordinate `target_pos` (`x` for
    /// vertical splits, `y` for horizontal splits), clamped smoothly to subtree
    /// minimum sizes so dragging never violates I3 (`F10`).
    pub fn move_split_to(&mut self, index: usize, target_pos: i32) -> Result<(), WmError> {
        self.transact(|shell| shell.move_split_to_id(index, target_pos))
    }

    /// Adjust split divider `index` by `delta_px` logical pixels (`F10`).
    pub fn resize_split(&mut self, index: usize, delta_px: i32) -> Result<(), WmError> {
        if delta_px == 0 {
            return Ok(());
        }
        let handles = self.split_handles()?;
        let Some(handle) = handles.into_iter().find(|h| h.index == index) else {
            return Err(WmError::NoNeighbor);
        };
        let center = if handle.vertical {
            handle.rect.x.saturating_add(handle.rect.w / 2)
        } else {
            handle.rect.y.saturating_add(handle.rect.h / 2)
        };
        self.move_split_to(index, center.saturating_add(delta_px))
    }

    /// Reset split divider `index` back to an even 50/50 split (clamped to valid
    /// subtree minimums) (`F10`).
    pub fn reset_split(&mut self, index: usize) -> Result<(), WmError> {
        self.transact(|shell| shell.reset_split_id(index))
    }

    /// Reset all split dividers in the active workspace to 50/50 (`F10`).
    pub fn equalize_splits(&mut self) -> Result<(), WmError> {
        self.transact(|shell| shell.equalize_splits_id())
    }

    /// `Some(true)` when the parent split of a tiled window is left/right.
    pub fn split_vertical(&self, id: WindowId) -> Result<Option<bool>, WmError> {
        if self.display_floating(id)? {
            return Ok(None);
        }
        let ws_id = self.locate(id).ok_or(WmError::UnknownWindow(id))?;
        let ws = self.ws(ws_id)?;
        Ok(ws.tree.as_ref().and_then(|tree| parent_axis(tree, id)))
    }

    pub fn toggle_float(&mut self, id: WindowId) -> Result<(), WmError> {
        self.transact(|shell| shell.toggle_float_id(id))
    }

    pub fn maximize(&mut self, id: WindowId) -> Result<(), WmError> {
        self.transact(|shell| shell.maximize_id(id))
    }

    /// Raise `id` and focus it. Pinned windows stay in front (`F9`).
    pub fn focus_window(&mut self, id: WindowId) -> Result<(), WmError> {
        self.transact(|shell| shell.raise(id))
    }

    /// Move a floating window to a snap zone (`F9`).
    pub fn snap(&mut self, id: WindowId, zone: SnapZone) -> Result<(), WmError> {
        self.transact(|shell| shell.snap_id(id, zone))
    }

    /// Pin or unpin a window above unpinned windows (`F9`).
    pub fn toggle_pin(&mut self, id: WindowId) -> Result<bool, WmError> {
        self.transact(|shell| shell.toggle_pin_id(id))
    }

    pub fn move_to_workspace(&mut self, id: WindowId, dest: WorkspaceId) -> Result<(), WmError> {
        self.transact(|shell| shell.move_window(id, dest))
    }

    #[must_use]
    pub fn workspace_count(&self) -> u32 {
        u32::try_from(self.workspaces.len()).unwrap_or(WorkspaceId::MAX)
    }

    #[must_use]
    pub fn workspace_ids(&self) -> Vec<WorkspaceId> {
        self.workspaces.keys().copied().collect()
    }

    /// Grow or shrink the workspace list within `1..=9`. A workspace that still
    /// has windows is not removed.
    pub fn set_workspace_count(&mut self, count: u32) -> Result<(), WmError> {
        if !(1..=WorkspaceId::MAX).contains(&count) {
            return Err(WmError::UnknownWorkspace(count));
        }
        let current = self.workspace_count();
        if count > current {
            for n in (current.saturating_add(1))..=count {
                let id = workspace_id(n)?;
                self.workspaces.insert(id, Workspace::empty());
            }
            return Ok(());
        }
        for n in (count.saturating_add(1))..=current {
            let id = workspace_id(n)?;
            if self
                .workspaces
                .get(&id)
                .is_some_and(|workspace| !workspace.windows.is_empty())
            {
                return Err(WmError::WorkspaceNotEmpty(n));
            }
        }
        for n in (count.saturating_add(1))..=current {
            if let Ok(id) = workspace_id(n) {
                self.workspaces.remove(&id);
            }
        }
        if self.active.number() > count {
            self.active = WorkspaceId::ONE;
        }
        Ok(())
    }

    pub fn switch_workspace(&mut self, id: WorkspaceId) -> Result<(), WmError> {
        if !self.workspaces.contains_key(&id) {
            return Err(WmError::UnknownWorkspace(id.0));
        }
        self.active = id;
        Ok(())
    }

    pub fn toggle_mode(&mut self) -> Result<(), WmError> {
        let ws = self.active_ws_mut()?;
        ws.mode = match ws.mode {
            Mode::Floating => Mode::Dwindle,
            Mode::Dwindle => Mode::Floating,
        };
        Ok(())
    }

    /// Set the parent split ratio of `id` to `ratio` per-mille for the first child.
    pub fn set_ratio(&mut self, id: WindowId, ratio: u16) -> Result<(), WmError> {
        if !(1..1000).contains(&ratio) {
            return Err(WmError::BadRatio(ratio));
        }
        self.transact(|shell| shell.set_parent_ratio(id, ratio))
    }

    pub fn set_bounds(&mut self, bounds: Rect) -> Result<(), WmError> {
        if bounds.w <= 0 || bounds.h <= 0 {
            return Err(WmError::BadBounds);
        }
        self.transact(|shell| {
            let _ = content_rect(bounds, shell.gaps_out)?;
            shell.bounds = bounds;
            Ok(())
        })
    }

    pub fn set_gaps(&mut self, gaps_in: i32, gaps_out: i32) -> Result<(), WmError> {
        if gaps_in < 0 || gaps_out < 0 {
            return Err(WmError::BadBounds);
        }
        self.transact(|shell| {
            let _ = content_rect(shell.bounds, gaps_out)?;
            shell.gaps_in = gaps_in;
            shell.gaps_out = gaps_out;
            Ok(())
        })
    }

    /// Display geometry of the active workspace, back to front.
    pub fn layout(&self) -> Result<Vec<Placed>, WmError> {
        self.geometry(true)
    }

    fn geometry(&self, honor_monocle: bool) -> Result<Vec<Placed>, WmError> {
        let ws = self.active_ws()?;
        let content = content_rect(self.bounds, self.gaps_out)?;
        let tiled = match &ws.tree {
            Some(tree) => measure(tree, content, self.gaps_in).map_err(lift)?.leaves,
            None => Vec::new(),
        };
        let mut by_id = BTreeMap::new();
        for (id, rect) in tiled {
            by_id.insert(id, rect);
        }
        let monocle_id = if honor_monocle {
            monocle_target(ws)
        } else {
            None
        };
        let mut out = Vec::new();
        for id in &ws.z_order {
            let window = ws.windows.get(id).ok_or(WmError::UnknownWindow(*id))?;
            let floating = ws.mode == Mode::Floating || window.floating_override;
            if monocle_id.is_some_and(|target| !floating && *id != target) {
                continue;
            }
            let rect = if floating {
                window.floating
            } else if monocle_id == Some(*id) {
                content
            } else {
                *by_id
                    .get(id)
                    .ok_or(WmError::Invariant(InvariantViolation::Missing(*id)))?
            };
            out.push(Placed {
                id: *id,
                rect,
                floating,
                pinned: window.pinned,
                maximized: floating && window.maximized,
            });
        }
        Ok(out)
    }

    /// Tiled partition of the active workspace, depth-first. Empty when nothing is tiled.
    pub fn partition(&self) -> Result<Vec<(WindowId, Rect)>, WmError> {
        let ws = self.active_ws()?;
        let content = content_rect(self.bounds, self.gaps_out)?;
        match &ws.tree {
            None => Ok(Vec::new()),
            Some(tree) => Ok(measure(tree, content, self.gaps_in).map_err(lift)?.leaves),
        }
    }

    pub fn check_i1(&self) -> Result<(), InvariantViolation> {
        for ws in self.workspaces.values() {
            let Some(tree) = &ws.tree else {
                continue;
            };
            let content = content_rect(self.bounds, self.gaps_out)
                .map_err(|_| InvariantViolation::DoesNotFit)?;
            check_gaps(tree, content, self.gaps_in)?;
            let leaves = measure(tree, content, self.gaps_in)?.leaves;
            for (index, (id_a, rect_a)) in leaves.iter().enumerate() {
                for (id_b, rect_b) in leaves.iter().skip(index + 1) {
                    if overlaps(*rect_a, *rect_b) {
                        return Err(InvariantViolation::Overlap { a: *id_a, b: *id_b });
                    }
                }
            }
        }
        Ok(())
    }

    pub fn check_i2(&self) -> Result<(), InvariantViolation> {
        for ws in self.workspaces.values() {
            let Some(tree) = &ws.tree else {
                continue;
            };
            let content = content_rect(self.bounds, self.gaps_out)
                .map_err(|_| InvariantViolation::DoesNotFit)?;
            let measured = measure(tree, content, self.gaps_in)?;
            let leaf_area = measured.leaf_area;
            let gap_area = measured.gap_area;
            let content_area = i64::from(content.w)
                .checked_mul(i64::from(content.h))
                .ok_or(InvariantViolation::DoesNotFit)?;
            let covered = leaf_area
                .checked_add(gap_area)
                .ok_or(InvariantViolation::DoesNotFit)?;
            if covered != content_area {
                return Err(InvariantViolation::Area {
                    leaves: leaf_area,
                    gaps: gap_area,
                    content: content_area,
                });
            }
        }
        Ok(())
    }

    pub fn check_i3(&self) -> Result<(), InvariantViolation> {
        for ws in self.workspaces.values() {
            for (id, window) in &ws.windows {
                if window.floating.w < window.min_w || window.floating.h < window.min_h {
                    return Err(InvariantViolation::BelowMin {
                        id: *id,
                        w: window.floating.w,
                        h: window.floating.h,
                        min_w: window.min_w,
                        min_h: window.min_h,
                    });
                }
            }
            let Some(tree) = &ws.tree else {
                continue;
            };
            let content = content_rect(self.bounds, self.gaps_out)
                .map_err(|_| InvariantViolation::DoesNotFit)?;
            for (id, rect) in measure(tree, content, self.gaps_in)?.leaves {
                let Some(window) = ws.windows.get(&id) else {
                    return Err(InvariantViolation::Orphan(id));
                };
                if rect.w < window.min_w || rect.h < window.min_h {
                    return Err(InvariantViolation::BelowMin {
                        id,
                        w: rect.w,
                        h: rect.h,
                        min_w: window.min_w,
                        min_h: window.min_h,
                    });
                }
            }
        }
        Ok(())
    }

    pub fn audit(&self) -> Result<(), InvariantViolation> {
        self.check_structure()?;
        self.check_i1()?;
        self.check_i2()?;
        self.check_i3()?;
        Ok(())
    }

    fn transact<T>(
        &mut self,
        f: impl FnOnce(&mut Self) -> Result<T, WmError>,
    ) -> Result<T, WmError> {
        let mut trial = self.clone();
        let value = f(&mut trial)?;
        match trial.audit() {
            Ok(()) => {
                *self = trial;
                Ok(value)
            }
            Err(InvariantViolation::BelowMin { .. }) => Err(WmError::BelowMin),
            Err(InvariantViolation::DoesNotFit) => Err(WmError::DoesNotFit),
            Err(violation) => Err(WmError::Invariant(violation)),
        }
    }

    fn insert_window(&mut self, rule: WindowRule, tag: u64) -> Result<WindowId, WmError> {
        let content = content_rect(self.bounds, self.gaps_out)?;
        let floating = if rule.centered {
            centered_rect(content, rule)?
        } else {
            initial_float(content, rule)?
        };
        let gaps_in = self.gaps_in;
        let active = self.active;
        let anchor = if rule.open_floating {
            None
        } else {
            let ws = self.ws(active)?;
            match &ws.tree {
                None => None,
                Some(tree) => {
                    let anchor =
                        tiled_anchor(ws).ok_or(WmError::Invariant(InvariantViolation::Focus))?;
                    let leaves = measure(tree, content, gaps_in).map_err(lift)?.leaves;
                    let rect = leaves
                        .into_iter()
                        .find(|(id, _)| *id == anchor)
                        .map(|(_, rect)| rect)
                        .ok_or(WmError::Invariant(InvariantViolation::Missing(anchor)))?;
                    Some((anchor, rect))
                }
            }
        };
        let id = WindowId(self.next_id);
        self.next_id = self.next_id.checked_add(1).ok_or(WmError::DoesNotFit)?;
        let ws = self.ws_mut(active)?;
        if !rule.open_floating {
            match anchor {
                None => ws.tree = Some(Node::Leaf(id)),
                Some((anchor_id, anchor_rect)) => {
                    let tree = ws
                        .tree
                        .take()
                        .ok_or(WmError::Invariant(InvariantViolation::Focus))?;
                    ws.tree = Some(split_at(tree, anchor_id, id, anchor_rect)?);
                }
            }
        }
        ws.windows.insert(
            id,
            Window {
                min_w: rule.min_w,
                min_h: rule.min_h,
                floating,
                maximized: false,
                restore: None,
                tag,
                floating_override: rule.open_floating,
                pinned: rule.pin_on_top,
            },
        );
        ws.z_order.push(id);
        ws.focus = Some(id);
        self.raise(id)?;
        Ok(id)
    }

    fn close_id(&mut self, id: WindowId) -> Result<(), WmError> {
        let src = self.locate(id).ok_or(WmError::UnknownWindow(id))?;
        let ws = self.ws_mut(src)?;
        if last_tiled_with_overrides(ws, id) {
            return Err(WmError::LastTiled);
        }
        detach_from_tree(ws, id)?;
        ws.windows.remove(&id);
        ws.z_order.retain(|window| *window != id);
        if ws.focus == Some(id) {
            ws.focus = ws.z_order.last().copied();
        }
        Ok(())
    }

    fn cycle_focus(&mut self, delta: i32) -> Result<(), WmError> {
        let ws = self.active_ws_mut()?;
        let len = ws.z_order.len();
        if len == 0 {
            return Err(WmError::EmptyFocus);
        }
        let current = ws
            .focus
            .and_then(|id| ws.z_order.iter().position(|window| *window == id));
        let next = match current {
            Some(index) => wrap_index(index, len, delta),
            None => len - 1,
        };
        ws.focus = ws.z_order.get(next).copied();
        Ok(())
    }

    fn focus_direction(&mut self, direction: Direction) -> Result<(), WmError> {
        let id = self.neighbor(direction)?;
        self.active_ws_mut()?.focus = Some(id);
        Ok(())
    }

    fn neighbor(&self, direction: Direction) -> Result<WindowId, WmError> {
        let placed = self.geometry(false)?;
        let focus = self.focus()?.ok_or(WmError::EmptyFocus)?;
        let origin = placed
            .iter()
            .find(|placed| placed.id == focus)
            .ok_or(WmError::UnknownWindow(focus))?;
        let (ox, oy) = center(origin.rect);
        let mut best: Option<(i64, i64, WindowId)> = None;
        for candidate in &placed {
            if candidate.id == focus {
                continue;
            }
            let (cx, cy) = center(candidate.rect);
            let (primary, secondary) = match direction {
                Direction::Left => (ox - cx, (oy - cy).abs()),
                Direction::Right => (cx - ox, (oy - cy).abs()),
                Direction::Up => (oy - cy, (ox - cx).abs()),
                Direction::Down => (cy - oy, (ox - cx).abs()),
            };
            if primary <= 0 {
                continue;
            }
            let key = (primary, secondary, candidate.id);
            if best.is_none_or(|current| key < current) {
                best = Some(key);
            }
        }
        best.map(|(_, _, id)| id).ok_or(WmError::NoNeighbor)
    }

    fn move_floating(&mut self, id: WindowId, dx: i32, dy: i32) -> Result<(), WmError> {
        if !self.display_floating(id)? {
            return Err(WmError::NotFloating(id));
        }
        let bounds = self.bounds;
        let visible_w = self.visible_w;
        let visible_h = self.visible_h;
        let window = self.window_mut(id)?;
        let mut rect = window.floating;
        rect.x = rect.x.checked_add(dx).ok_or(WmError::DoesNotFit)?;
        rect.y = rect.y.checked_add(dy).ok_or(WmError::DoesNotFit)?;
        window.floating = clamp_origin(rect, bounds, visible_w, visible_h);
        window.maximized = false;
        window.restore = None;
        Ok(())
    }

    fn resize_edge_id(
        &mut self,
        id: WindowId,
        edge: ResizeEdge,
        dx: i32,
        dy: i32,
    ) -> Result<(), WmError> {
        if !self.display_floating(id)? {
            let content = content_rect(self.bounds, self.gaps_out)?;
            let gaps_in = self.gaps_in;
            let ws_id = self.locate(id).ok_or(WmError::UnknownWindow(id))?;
            let ws = self.ws_mut(ws_id)?;
            let Some(tree) = ws.tree.as_mut() else {
                return Err(WmError::NotTiled(id));
            };
            if adjust_leaf_edge(tree, id, content, gaps_in, edge, dx, dy)? {
                return Ok(());
            }
            let (dw, dh) = match edge {
                ResizeEdge::Left => (dx.saturating_neg(), 0),
                ResizeEdge::Right => (dx, 0),
                ResizeEdge::Top => (0, dy.saturating_neg()),
                ResizeEdge::Bottom => (0, dy),
                ResizeEdge::TopLeft => (dx.saturating_neg(), dy.saturating_neg()),
                ResizeEdge::TopRight => (dx, dy.saturating_neg()),
                ResizeEdge::BottomLeft => (dx.saturating_neg(), dy),
                ResizeEdge::BottomRight => (dx, dy),
            };
            return self.resize_window(id, dw, dh);
        }
        let bounds = self.bounds;
        let visible_w = self.visible_w;
        let visible_h = self.visible_h;
        let window = self.window_mut(id)?;
        let mut rect = window.floating;
        match edge {
            ResizeEdge::Left | ResizeEdge::TopLeft | ResizeEdge::BottomLeft => {
                rect.x = rect.x.checked_add(dx).ok_or(WmError::DoesNotFit)?;
                rect.w = rect.w.checked_sub(dx).ok_or(WmError::DoesNotFit)?;
            }
            ResizeEdge::Right | ResizeEdge::TopRight | ResizeEdge::BottomRight => {
                rect.w = rect.w.checked_add(dx).ok_or(WmError::DoesNotFit)?;
            }
            ResizeEdge::Top | ResizeEdge::Bottom => {}
        }
        match edge {
            ResizeEdge::Top | ResizeEdge::TopLeft | ResizeEdge::TopRight => {
                rect.y = rect.y.checked_add(dy).ok_or(WmError::DoesNotFit)?;
                rect.h = rect.h.checked_sub(dy).ok_or(WmError::DoesNotFit)?;
            }
            ResizeEdge::Bottom | ResizeEdge::BottomLeft | ResizeEdge::BottomRight => {
                rect.h = rect.h.checked_add(dy).ok_or(WmError::DoesNotFit)?;
            }
            ResizeEdge::Left | ResizeEdge::Right => {}
        }
        if rect.w < window.min_w || rect.h < window.min_h || rect.w < 1 || rect.h < 1 {
            return Err(WmError::BelowMin);
        }
        window.floating = clamp_origin(rect, bounds, visible_w, visible_h);
        window.maximized = false;
        window.restore = None;
        Ok(())
    }

    fn swap_direction(&mut self, direction: Direction) -> Result<(), WmError> {
        let focus = self.focus()?.ok_or(WmError::EmptyFocus)?;
        if self.display_floating(focus)? {
            return Err(WmError::NotTiled(focus));
        }
        let neighbor = self.neighbor(direction)?;
        if self.display_floating(neighbor)? {
            return Err(WmError::NotTiled(neighbor));
        }
        let ws = self.active_ws_mut()?;
        let tree = ws.tree.as_mut().ok_or(WmError::NotTiled(focus))?;
        if !swap_leaf_ids(tree, focus, neighbor) {
            return Err(WmError::UnknownWindow(neighbor));
        }
        Ok(())
    }

    fn flip_split_id(&mut self, id: WindowId) -> Result<(), WmError> {
        if self.display_floating(id)? {
            return Err(WmError::NotTiled(id));
        }
        let ws_id = self.locate(id).ok_or(WmError::UnknownWindow(id))?;
        let ws = self.ws_mut(ws_id)?;
        let tree = ws.tree.as_mut().ok_or(WmError::NotTiled(id))?;
        if !flip_parent(tree, id) {
            return Err(WmError::NoNeighbor);
        }
        Ok(())
    }

    fn toggle_monocle_id(&mut self) -> Result<bool, WmError> {
        let ws = self.active_ws_mut()?;
        if ws.mode != Mode::Dwindle {
            return Err(WmError::NotInDwindle);
        }
        if ws.tree.is_none() {
            return Err(WmError::EmptyFocus);
        }
        ws.monocle = !ws.monocle;
        Ok(ws.monocle)
    }

    fn toggle_monocle_for_id(&mut self, id: WindowId) -> Result<bool, WmError> {
        let active = self.active;
        let Some(ws_id) = self.locate(id) else {
            return Err(WmError::UnknownWindow(id));
        };
        if ws_id != active {
            return Err(WmError::UnknownWindow(id));
        }
        if self.display_floating(id)? {
            return Err(WmError::NotTiled(id));
        }
        let already_monocle_target = {
            let ws = self.ws(active)?;
            if ws.mode != Mode::Dwindle {
                return Err(WmError::NotInDwindle);
            }
            if !ws.tree.as_ref().is_some_and(|tree| tree.contains(id)) {
                return Err(WmError::NotTiled(id));
            }
            ws.monocle && monocle_target(ws) == Some(id)
        };
        if already_monocle_target {
            let ws = self.ws_mut(active)?;
            ws.monocle = false;
            return Ok(false);
        }
        self.raise(id)?;
        let ws = self.ws_mut(active)?;
        ws.monocle = true;
        Ok(true)
    }

    fn dock_tiled_id(
        &mut self,
        source: WindowId,
        target: WindowId,
        zone: TileDrop,
    ) -> Result<(), WmError> {
        if source == target {
            return Ok(());
        }
        let active = self.active;
        if self.locate(source) != Some(active) {
            return Err(WmError::UnknownWindow(source));
        }
        if self.locate(target) != Some(active) {
            return Err(WmError::UnknownWindow(target));
        }
        if self.ws(active)?.mode != Mode::Dwindle {
            return Err(WmError::NotInDwindle);
        }
        if self.display_floating(source)? {
            return Err(WmError::NotTiled(source));
        }
        if self.display_floating(target)? {
            return Err(WmError::NotTiled(target));
        }
        {
            let ws = self.ws_mut(active)?;
            ws.monocle = false;
            let tree = ws.tree.take().ok_or(WmError::NotTiled(source))?;
            if !tree.contains(source) {
                ws.tree = Some(tree);
                return Err(WmError::NotTiled(source));
            }
            if !tree.contains(target) {
                ws.tree = Some(tree);
                return Err(WmError::NotTiled(target));
            }
            ws.tree = match zone {
                TileDrop::Swap => {
                    let mut tree = tree;
                    if !swap_leaf_ids(&mut tree, source, target) {
                        ws.tree = Some(tree);
                        return Err(WmError::UnknownWindow(target));
                    }
                    Some(tree)
                }
                TileDrop::Left | TileDrop::Right | TileDrop::Top | TileDrop::Bottom => {
                    let without_source = remove_leaf(tree, source)?
                        .ok_or(WmError::Invariant(InvariantViolation::Missing(target)))?;
                    let (vertical, source_first) = match zone {
                        TileDrop::Left => (true, true),
                        TileDrop::Right => (true, false),
                        TileDrop::Top => (false, true),
                        TileDrop::Bottom => (false, false),
                        TileDrop::Swap => (true, true),
                    };
                    Some(insert_beside_leaf(
                        without_source,
                        target,
                        source,
                        vertical,
                        source_first,
                    )?)
                }
            };
        }
        self.raise(source)?;
        Ok(())
    }

    fn move_split_to_id(&mut self, index: usize, target_pos: i32) -> Result<(), WmError> {
        let content = content_rect(self.bounds, self.gaps_out)?;
        let gaps_in = self.gaps_in;
        let ws = self.active_ws_mut()?;
        if ws.mode != Mode::Dwindle {
            return Err(WmError::NotInDwindle);
        }
        let Some(tree) = ws.tree.as_mut() else {
            return Err(WmError::NoNeighbor);
        };
        let mut cursor = 0usize;
        let found = move_split_node_to(
            tree,
            &ws.windows,
            content,
            gaps_in,
            index,
            target_pos,
            &mut cursor,
        )?;
        if !found {
            return Err(WmError::NoNeighbor);
        }
        Ok(())
    }

    fn reset_split_id(&mut self, index: usize) -> Result<(), WmError> {
        let content = content_rect(self.bounds, self.gaps_out)?;
        let gaps_in = self.gaps_in;
        let ws = self.active_ws_mut()?;
        if ws.mode != Mode::Dwindle {
            return Err(WmError::NotInDwindle);
        }
        let Some(tree) = ws.tree.as_mut() else {
            return Err(WmError::NoNeighbor);
        };
        let mut cursor = 0usize;
        let found = reset_split_node(tree, &ws.windows, content, gaps_in, index, &mut cursor)?;
        if !found {
            return Err(WmError::NoNeighbor);
        }
        Ok(())
    }

    fn equalize_splits_id(&mut self) -> Result<(), WmError> {
        let content = content_rect(self.bounds, self.gaps_out)?;
        let gaps_in = self.gaps_in;
        let ws = self.active_ws_mut()?;
        if ws.mode != Mode::Dwindle {
            return Err(WmError::NotInDwindle);
        }
        let Some(tree) = ws.tree.as_mut() else {
            return Ok(());
        };
        equalize_tree(tree, &ws.windows, content, gaps_in)?;
        Ok(())
    }

    fn resize_window(&mut self, id: WindowId, dw: i32, dh: i32) -> Result<(), WmError> {
        if self.display_floating(id)? {
            let window = self.window_mut(id)?;
            let w = window
                .floating
                .w
                .checked_add(dw)
                .ok_or(WmError::DoesNotFit)?;
            let h = window
                .floating
                .h
                .checked_add(dh)
                .ok_or(WmError::DoesNotFit)?;
            if w < window.min_w || h < window.min_h || w < 1 || h < 1 {
                return Err(WmError::BelowMin);
            }
            window.floating.w = w;
            window.floating.h = h;
            window.maximized = false;
            window.restore = None;
            Ok(())
        } else {
            let content = content_rect(self.bounds, self.gaps_out)?;
            let gaps_in = self.gaps_in;
            let ws_id = self.locate(id).ok_or(WmError::UnknownWindow(id))?;
            let ws = self.ws_mut(ws_id)?;
            let Some(tree) = ws.tree.as_mut() else {
                return Err(WmError::NotTiled(id));
            };
            if !tree.contains(id) {
                return Err(WmError::NotTiled(id));
            }
            if dw == 0 && dh == 0 {
                return Ok(());
            }
            let changed = adjust_leaf(tree, id, content, gaps_in, dw, dh)?;
            if !changed {
                return Err(WmError::NotTiled(id));
            }
            Ok(())
        }
    }

    fn toggle_float_id(&mut self, id: WindowId) -> Result<(), WmError> {
        let content = content_rect(self.bounds, self.gaps_out)?;
        let gaps_in = self.gaps_in;
        let ws_id = self.locate(id).ok_or(WmError::UnknownWindow(id))?;
        let ws = self.ws_mut(ws_id)?;
        if ws.mode != Mode::Dwindle {
            return Err(WmError::NotInDwindle);
        }
        let override_flag = ws
            .windows
            .get(&id)
            .map(|window| window.floating_override)
            .ok_or(WmError::UnknownWindow(id))?;
        if override_flag {
            let anchor = if let Some(tree) = &ws.tree {
                let anchor =
                    tiled_anchor(ws).ok_or(WmError::Invariant(InvariantViolation::Focus))?;
                let rect = measure(tree, content, gaps_in)
                    .map_err(lift)?
                    .leaves
                    .into_iter()
                    .find(|(leaf, _)| *leaf == anchor)
                    .map(|(_, rect)| rect)
                    .ok_or(WmError::Invariant(InvariantViolation::Missing(anchor)))?;
                Some((anchor, rect))
            } else {
                None
            };
            ws.tree = Some(if let Some((anchor, rect)) = anchor {
                let tree = ws
                    .tree
                    .take()
                    .ok_or(WmError::Invariant(InvariantViolation::Focus))?;
                split_at(tree, anchor, id, rect)?
            } else {
                Node::Leaf(id)
            });
            let window = ws.windows.get_mut(&id).ok_or(WmError::UnknownWindow(id))?;
            window.floating_override = false;
            Ok(())
        } else {
            let leaves = ws.tree.as_ref().map(Node::leaf_count).unwrap_or(0);
            if leaves <= 1 {
                return Err(WmError::LastTiled);
            }
            detach_from_tree(ws, id)?;
            let window = ws.windows.get_mut(&id).ok_or(WmError::UnknownWindow(id))?;
            window.floating_override = true;
            Ok(())
        }
    }

    fn raise(&mut self, id: WindowId) -> Result<(), WmError> {
        let ws_id = self.locate(id).ok_or(WmError::UnknownWindow(id))?;
        if ws_id != self.active {
            self.active = ws_id;
        }
        let ws = self.ws_mut(ws_id)?;
        ws.z_order.retain(|window| *window != id);
        ws.z_order.push(id);
        let pinned: Vec<WindowId> = ws
            .z_order
            .iter()
            .copied()
            .filter(|window| ws.windows.get(window).is_some_and(|record| record.pinned))
            .collect();
        for window in pinned {
            ws.z_order.retain(|id| *id != window);
            ws.z_order.push(window);
        }
        ws.focus = Some(id);
        Ok(())
    }

    fn center_id(&mut self, id: WindowId) -> Result<(), WmError> {
        if !self.display_floating(id)? {
            return Err(WmError::NotFloating(id));
        }
        let bounds = self.bounds;
        let visible_w = self.visible_w;
        let visible_h = self.visible_h;
        let window = self.window_mut(id)?;
        let w = window.min_w.max(480).min(bounds.w.max(window.min_w));
        let h = window.min_h.max(360).min(bounds.h.max(window.min_h));
        let x = bounds.x.saturating_add(bounds.w.saturating_sub(w) / 2);
        let y = bounds.y.saturating_add(bounds.h.saturating_sub(h) / 2);
        window.floating = clamp_origin(Rect { x, y, w, h }, bounds, visible_w, visible_h);
        window.maximized = false;
        Ok(())
    }

    fn snap_id(&mut self, id: WindowId, zone: SnapZone) -> Result<(), WmError> {
        if !self.display_floating(id)? {
            return Err(WmError::NotFloating(id));
        }
        let rect = snap_rect(self.bounds, zone);
        let window = self.window_mut(id)?;
        if rect.w < window.min_w || rect.h < window.min_h {
            return Err(WmError::BelowMin);
        }
        if !window.maximized {
            window.restore = Some(window.floating);
        }
        window.floating = rect;
        window.maximized = matches!(zone, SnapZone::Maximize);
        Ok(())
    }

    fn toggle_pin_id(&mut self, id: WindowId) -> Result<bool, WmError> {
        let ws_id = self.locate(id).ok_or(WmError::UnknownWindow(id))?;
        let pinned = {
            let window = self.window_mut(id)?;
            window.pinned = !window.pinned;
            window.pinned
        };
        self.raise(id)?;
        let _ = ws_id;
        Ok(pinned)
    }

    fn maximize_id(&mut self, id: WindowId) -> Result<(), WmError> {
        if !self.display_floating(id)? {
            return Err(WmError::NotFloating(id));
        }
        let content = content_rect(self.bounds, self.gaps_out)?;
        let window = self.window_mut(id)?;
        if window.maximized {
            if let Some(previous) = window.restore.take() {
                window.floating = previous;
            }
            window.maximized = false;
        } else {
            window.restore = Some(window.floating);
            window.floating = content;
            window.maximized = true;
        }
        Ok(())
    }

    fn move_window(&mut self, id: WindowId, dest: WorkspaceId) -> Result<(), WmError> {
        if !self.workspaces.contains_key(&dest) {
            return Err(WmError::UnknownWorkspace(dest.0));
        }
        let src = self.locate(id).ok_or(WmError::UnknownWindow(id))?;
        if src == dest {
            return Ok(());
        }
        let content = content_rect(self.bounds, self.gaps_out)?;
        let gaps_in = self.gaps_in;
        let window = {
            let ws = self.ws_mut(src)?;
            if last_tiled_with_overrides(ws, id) {
                return Err(WmError::LastTiled);
            }
            detach_from_tree(ws, id)?;
            let mut window = ws.windows.remove(&id).ok_or(WmError::UnknownWindow(id))?;
            ws.z_order.retain(|window_id| *window_id != id);
            if ws.focus == Some(id) {
                ws.focus = ws.z_order.last().copied();
            }
            window.floating_override = false;
            window
        };
        self.insert_existing(dest, id, window, content, gaps_in)?;
        Ok(())
    }

    fn insert_existing(
        &mut self,
        dest: WorkspaceId,
        id: WindowId,
        window: Window,
        content: Rect,
        gaps_in: i32,
    ) -> Result<(), WmError> {
        let anchor = {
            let ws = self.ws(dest)?;
            match &ws.tree {
                None => None,
                Some(tree) => {
                    let anchor =
                        tiled_anchor(ws).ok_or(WmError::Invariant(InvariantViolation::Focus))?;
                    let rect = measure(tree, content, gaps_in)
                        .map_err(lift)?
                        .leaves
                        .into_iter()
                        .find(|(leaf, _)| *leaf == anchor)
                        .map(|(_, rect)| rect)
                        .ok_or(WmError::Invariant(InvariantViolation::Missing(anchor)))?;
                    Some((anchor, rect))
                }
            }
        };
        let ws = self.ws_mut(dest)?;
        match anchor {
            None => ws.tree = Some(Node::Leaf(id)),
            Some((anchor_id, anchor_rect)) => {
                let tree = ws
                    .tree
                    .take()
                    .ok_or(WmError::Invariant(InvariantViolation::Focus))?;
                ws.tree = Some(split_at(tree, anchor_id, id, anchor_rect)?);
            }
        }
        ws.windows.insert(id, window);
        ws.z_order.push(id);
        ws.focus = Some(id);
        Ok(())
    }

    fn set_parent_ratio(&mut self, id: WindowId, ratio: u16) -> Result<(), WmError> {
        let ws_id = self.locate(id).ok_or(WmError::UnknownWindow(id))?;
        let ws = self.ws_mut(ws_id)?;
        let Some(tree) = ws.tree.as_mut() else {
            return Err(WmError::NotTiled(id));
        };
        if !assign_parent_ratio(tree, id, ratio) {
            return Err(WmError::NotTiled(id));
        }
        Ok(())
    }

    fn check_structure(&self) -> Result<(), InvariantViolation> {
        for ws in self.workspaces.values() {
            let mut leaves = Vec::new();
            if let Some(tree) = &ws.tree {
                tree.leaves(&mut leaves);
            }
            let mut seen = BTreeSet::new();
            for id in &leaves {
                if !seen.insert(*id) {
                    return Err(InvariantViolation::Duplicate(*id));
                }
            }
            let mut tiled = 0usize;
            for (id, window) in &ws.windows {
                if window.floating_override {
                    if seen.contains(id) {
                        return Err(InvariantViolation::Orphan(*id));
                    }
                } else {
                    tiled += 1;
                    if !seen.contains(id) {
                        return Err(InvariantViolation::Missing(*id));
                    }
                }
            }
            if tiled != seen.len() {
                return Err(match leaves.first().copied() {
                    Some(id) => InvariantViolation::Orphan(id),
                    None => InvariantViolation::Focus,
                });
            }
            let mut z_seen = BTreeSet::new();
            for id in &ws.z_order {
                if !z_seen.insert(*id) || !ws.windows.contains_key(id) {
                    return Err(InvariantViolation::ZOrder);
                }
            }
            if z_seen.len() != ws.windows.len() {
                return Err(InvariantViolation::ZOrder);
            }
            if let Some(id) = ws.focus
                && !ws.windows.contains_key(&id)
            {
                return Err(InvariantViolation::Focus);
            }
        }
        Ok(())
    }

    fn active_ws(&self) -> Result<&Workspace, WmError> {
        self.ws(self.active)
    }

    fn active_ws_mut(&mut self) -> Result<&mut Workspace, WmError> {
        self.ws_mut(self.active)
    }

    fn ws(&self, id: WorkspaceId) -> Result<&Workspace, WmError> {
        self.workspaces
            .get(&id)
            .ok_or(WmError::UnknownWorkspace(id.0))
    }

    fn ws_mut(&mut self, id: WorkspaceId) -> Result<&mut Workspace, WmError> {
        self.workspaces
            .get_mut(&id)
            .ok_or(WmError::UnknownWorkspace(id.0))
    }

    fn locate(&self, id: WindowId) -> Option<WorkspaceId> {
        self.workspaces
            .iter()
            .find(|(_, ws)| ws.windows.contains_key(&id))
            .map(|(ws_id, _)| *ws_id)
    }

    fn window_mut(&mut self, id: WindowId) -> Result<&mut Window, WmError> {
        let ws_id = self.locate(id).ok_or(WmError::UnknownWindow(id))?;
        self.ws_mut(ws_id)?
            .windows
            .get_mut(&id)
            .ok_or(WmError::UnknownWindow(id))
    }

    fn display_floating(&self, id: WindowId) -> Result<bool, WmError> {
        let ws_id = self.locate(id).ok_or(WmError::UnknownWindow(id))?;
        let ws = self.ws(ws_id)?;
        let window = ws.windows.get(&id).ok_or(WmError::UnknownWindow(id))?;
        Ok(ws.mode == Mode::Floating || window.floating_override)
    }

    fn all_ids(&self) -> Vec<WindowId> {
        let mut out = Vec::new();
        for ws in self.workspaces.values() {
            out.extend(ws.z_order.iter().copied());
        }
        out
    }
}

fn tiled_anchor(ws: &Workspace) -> Option<WindowId> {
    if let Some(id) = ws.focus
        && ws.tree.as_ref().is_some_and(|tree| tree.contains(id))
    {
        return Some(id);
    }
    ws.tree.as_ref().and_then(Node::first_leaf)
}

fn last_tiled_with_overrides(ws: &Workspace, id: WindowId) -> bool {
    let in_tree = ws.tree.as_ref().is_some_and(|tree| tree.contains(id));
    if !in_tree {
        return false;
    }
    let leaves = ws.tree.as_ref().map(Node::leaf_count).unwrap_or(0);
    leaves <= 1 && ws.windows.values().any(|window| window.floating_override)
}

fn detach_from_tree(ws: &mut Workspace, id: WindowId) -> Result<(), WmError> {
    let in_tree = ws.tree.as_ref().is_some_and(|tree| tree.contains(id));
    if !in_tree {
        return Ok(());
    }
    let tree = ws
        .tree
        .take()
        .ok_or(WmError::Invariant(InvariantViolation::Focus))?;
    ws.tree = remove_leaf(tree, id)?;
    Ok(())
}

fn lift(violation: InvariantViolation) -> WmError {
    match violation {
        InvariantViolation::BelowMin { .. } => WmError::BelowMin,
        InvariantViolation::DoesNotFit => WmError::DoesNotFit,
        other @ (InvariantViolation::Overlap { .. }
        | InvariantViolation::Gap { .. }
        | InvariantViolation::Area { .. }
        | InvariantViolation::Orphan(_)
        | InvariantViolation::Missing(_)
        | InvariantViolation::Duplicate(_)
        | InvariantViolation::Focus
        | InvariantViolation::ZOrder
        | InvariantViolation::BadRatio
        | InvariantViolation::MutatedOnError) => WmError::Invariant(other),
    }
}

fn content_rect(bounds: Rect, gaps_out: i32) -> Result<Rect, WmError> {
    if bounds.w <= 0 || bounds.h <= 0 || gaps_out < 0 {
        return Err(WmError::BadBounds);
    }
    let inset = gaps_out.checked_mul(2).ok_or(WmError::DoesNotFit)?;
    if bounds.w <= inset || bounds.h <= inset {
        return Err(WmError::DoesNotFit);
    }
    let x = bounds.x.checked_add(gaps_out).ok_or(WmError::DoesNotFit)?;
    let y = bounds.y.checked_add(gaps_out).ok_or(WmError::DoesNotFit)?;
    Ok(Rect {
        x,
        y,
        w: bounds.w - inset,
        h: bounds.h - inset,
    })
}

fn centered_rect(content: Rect, rule: WindowRule) -> Result<Rect, WmError> {
    if content.w < rule.min_w || content.h < rule.min_h {
        return Err(WmError::BelowMin);
    }
    let w = rule.preferred_w.clamp(rule.min_w, content.w);
    let h = rule.preferred_h.clamp(rule.min_h, content.h);
    Ok(Rect {
        x: content.x.saturating_add(content.w.saturating_sub(w) / 2),
        y: content.y.saturating_add(content.h.saturating_sub(h) / 2),
        w,
        h,
    })
}

fn initial_float(content: Rect, rule: WindowRule) -> Result<Rect, WmError> {
    if content.w < rule.min_w || content.h < rule.min_h {
        return Err(WmError::BelowMin);
    }
    let w = rule.preferred_w.max(200).clamp(rule.min_w, content.w);
    let h = rule.preferred_h.max(120).clamp(rule.min_h, content.h);
    if w < rule.min_w || h < rule.min_h {
        return Err(WmError::BelowMin);
    }
    Ok(Rect {
        x: content.x,
        y: content.y,
        w,
        h,
    })
}

fn split_at(
    node: Node,
    anchor: WindowId,
    new_id: WindowId,
    anchor_rect: Rect,
) -> Result<Node, WmError> {
    match node {
        Node::Leaf(id) if id == anchor => {
            let vertical = anchor_rect.w >= anchor_rect.h;
            Ok(Node::Split {
                vertical,
                ratio: DEFAULT_RATIO,
                first: Box::new(Node::Leaf(id)),
                second: Box::new(Node::Leaf(new_id)),
            })
        }
        Node::Leaf(id) => Err(WmError::Invariant(InvariantViolation::Missing(id))),
        Node::Split {
            vertical,
            ratio,
            first,
            second,
        } => {
            let in_first = first.contains(anchor);
            let in_second = second.contains(anchor);
            if in_first {
                let first = split_at(*first, anchor, new_id, anchor_rect)?;
                Ok(Node::Split {
                    vertical,
                    ratio,
                    first: Box::new(first),
                    second,
                })
            } else if in_second {
                let second = split_at(*second, anchor, new_id, anchor_rect)?;
                Ok(Node::Split {
                    vertical,
                    ratio,
                    first,
                    second: Box::new(second),
                })
            } else {
                Err(WmError::Invariant(InvariantViolation::Missing(anchor)))
            }
        }
    }
}

fn remove_leaf(node: Node, id: WindowId) -> Result<Option<Node>, WmError> {
    match node {
        Node::Leaf(found) if found == id => Ok(None),
        Node::Leaf(_) => Err(WmError::Invariant(InvariantViolation::Missing(id))),
        Node::Split {
            vertical,
            ratio,
            first,
            second,
        } => {
            let in_first = first.contains(id);
            let in_second = second.contains(id);
            if in_first {
                match remove_leaf(*first, id)? {
                    None => Ok(Some(*second)),
                    Some(next) => Ok(Some(Node::Split {
                        vertical,
                        ratio,
                        first: Box::new(next),
                        second,
                    })),
                }
            } else if in_second {
                match remove_leaf(*second, id)? {
                    None => Ok(Some(*first)),
                    Some(next) => Ok(Some(Node::Split {
                        vertical,
                        ratio,
                        first,
                        second: Box::new(next),
                    })),
                }
            } else {
                Err(WmError::Invariant(InvariantViolation::Missing(id)))
            }
        }
    }
}

fn monocle_target(ws: &Workspace) -> Option<WindowId> {
    if !ws.monocle || ws.mode != Mode::Dwindle {
        return None;
    }
    let focused = ws.focus.and_then(|id| {
        let tiled = ws
            .windows
            .get(&id)
            .is_some_and(|window| !window.floating_override)
            && ws.tree.as_ref().is_some_and(|tree| tree.contains(id));
        if tiled { Some(id) } else { None }
    });
    focused.or_else(|| ws.tree.as_ref().and_then(Node::first_leaf))
}

fn parent_axis(node: &Node, id: WindowId) -> Option<bool> {
    let Node::Split {
        vertical,
        first,
        second,
        ..
    } = node
    else {
        return None;
    };
    if first.is_exact_leaf(id) || second.is_exact_leaf(id) {
        return Some(*vertical);
    }
    if first.contains(id) {
        parent_axis(first, id)
    } else if second.contains(id) {
        parent_axis(second, id)
    } else {
        None
    }
}

fn swap_leaf_ids(node: &mut Node, a: WindowId, b: WindowId) -> bool {
    match node {
        Node::Leaf(id) if *id == a => {
            *id = b;
            true
        }
        Node::Leaf(id) if *id == b => {
            *id = a;
            true
        }
        Node::Leaf(_) => false,
        Node::Split { first, second, .. } => {
            let left = swap_leaf_ids(first, a, b);
            let right = swap_leaf_ids(second, a, b);
            left || right
        }
    }
}

fn flip_parent(node: &mut Node, id: WindowId) -> bool {
    let Node::Split {
        vertical,
        first,
        second,
        ..
    } = node
    else {
        return false;
    };
    if first.is_exact_leaf(id) || second.is_exact_leaf(id) {
        *vertical = !*vertical;
        return true;
    }
    if first.contains(id) {
        flip_parent(first, id)
    } else if second.contains(id) {
        flip_parent(second, id)
    } else {
        false
    }
}

fn assign_parent_ratio(node: &mut Node, id: WindowId, ratio: u16) -> bool {
    let Node::Split {
        vertical: _,
        ratio: current,
        first,
        second,
    } = node
    else {
        return false;
    };
    if first.is_exact_leaf(id) || second.is_exact_leaf(id) {
        *current = ratio;
        return true;
    }
    let in_first = first.contains(id);
    let in_second = second.contains(id);
    if in_first {
        assign_parent_ratio(first, id, ratio)
    } else if in_second {
        assign_parent_ratio(second, id, ratio)
    } else {
        false
    }
}

fn adjust_leaf(
    node: &mut Node,
    id: WindowId,
    rect: Rect,
    gap: i32,
    dw: i32,
    dh: i32,
) -> Result<bool, WmError> {
    let (vertical, _ratio, r1, r2, in_first, in_second) = match node {
        Node::Leaf(_) => return Ok(false),
        Node::Split {
            vertical,
            ratio,
            first,
            second,
        } => {
            let (r1, r2) = split_rect(rect, *vertical, *ratio, gap).map_err(lift)?;
            (
                *vertical,
                *ratio,
                r1,
                r2,
                first.contains(id),
                second.contains(id),
            )
        }
    };
    let child_adjusted = match node {
        Node::Split { first, second, .. } => {
            if in_first {
                adjust_leaf(first, id, r1, gap, dw, dh)?
            } else if in_second {
                adjust_leaf(second, id, r2, gap, dw, dh)?
            } else {
                false
            }
        }
        Node::Leaf(_) => false,
    };
    if child_adjusted {
        return Ok(true);
    }
    let delta = if vertical { dw } else { dh };
    if delta == 0 || (!in_first && !in_second) {
        return Ok(false);
    }
    let signed = if in_first {
        delta
    } else {
        delta.saturating_neg()
    };
    let new_ratio = ratio_from_px(r1, signed, rect, vertical, gap).map_err(lift)?;
    if let Node::Split { ratio, .. } = node {
        *ratio = new_ratio;
    }
    Ok(true)
}

fn adjust_leaf_edge(
    node: &mut Node,
    id: WindowId,
    rect: Rect,
    gap: i32,
    edge: ResizeEdge,
    dx: i32,
    dy: i32,
) -> Result<bool, WmError> {
    let (want_vertical, want_in_first, signed) = match edge {
        ResizeEdge::Right => (true, true, dx),
        ResizeEdge::Left => (true, false, dx),
        ResizeEdge::Bottom => (false, true, dy),
        ResizeEdge::Top => (false, false, dy),
        ResizeEdge::TopLeft
        | ResizeEdge::TopRight
        | ResizeEdge::BottomLeft
        | ResizeEdge::BottomRight => return Ok(false),
    };
    if signed == 0 {
        return Ok(true);
    }
    let (vertical, r1, r2, in_first, in_second) = match node {
        Node::Leaf(_) => return Ok(false),
        Node::Split {
            vertical,
            ratio,
            first,
            second,
        } => {
            let (r1, r2) = split_rect(rect, *vertical, *ratio, gap).map_err(lift)?;
            (*vertical, r1, r2, first.contains(id), second.contains(id))
        }
    };
    let child_hit = match node {
        Node::Split { first, second, .. } => {
            if in_first {
                adjust_leaf_edge(first, id, r1, gap, edge, dx, dy)?
            } else if in_second {
                adjust_leaf_edge(second, id, r2, gap, edge, dx, dy)?
            } else {
                false
            }
        }
        Node::Leaf(_) => false,
    };
    if child_hit {
        return Ok(true);
    }
    if vertical == want_vertical && ((want_in_first && in_first) || (!want_in_first && in_second)) {
        let new_ratio = ratio_from_px(r1, signed, rect, vertical, gap).map_err(lift)?;
        if let Node::Split { ratio, .. } = node {
            *ratio = new_ratio;
        }
        return Ok(true);
    }
    Ok(false)
}

fn insert_beside_leaf(
    node: Node,
    target: WindowId,
    source: WindowId,
    vertical: bool,
    source_first: bool,
) -> Result<Node, WmError> {
    match node {
        Node::Leaf(id) if id == target => {
            let (first, second) = if source_first {
                (Node::Leaf(source), Node::Leaf(target))
            } else {
                (Node::Leaf(target), Node::Leaf(source))
            };
            Ok(Node::Split {
                vertical,
                ratio: DEFAULT_RATIO,
                first: Box::new(first),
                second: Box::new(second),
            })
        }
        Node::Leaf(id) => Err(WmError::Invariant(InvariantViolation::Missing(id))),
        Node::Split {
            vertical: sv,
            ratio,
            first,
            second,
        } => {
            if first.contains(target) {
                let next = insert_beside_leaf(*first, target, source, vertical, source_first)?;
                Ok(Node::Split {
                    vertical: sv,
                    ratio,
                    first: Box::new(next),
                    second,
                })
            } else if second.contains(target) {
                let next = insert_beside_leaf(*second, target, source, vertical, source_first)?;
                Ok(Node::Split {
                    vertical: sv,
                    ratio,
                    first,
                    second: Box::new(next),
                })
            } else {
                Err(WmError::Invariant(InvariantViolation::Missing(target)))
            }
        }
    }
}

fn collect_split_handles(
    node: &Node,
    rect: Rect,
    gap: i32,
    next_index: &mut usize,
    out: &mut Vec<SplitHandle>,
) -> Result<(), InvariantViolation> {
    let Node::Split {
        vertical,
        ratio,
        first,
        second,
    } = node
    else {
        return Ok(());
    };
    let index = *next_index;
    *next_index = next_index.saturating_add(1);
    let (r1, r2) = split_rect(rect, *vertical, *ratio, gap)?;
    let divider = if *vertical {
        Rect {
            x: r1.x.saturating_add(r1.w),
            y: rect.y,
            w: gap,
            h: rect.h,
        }
    } else {
        Rect {
            x: rect.x,
            y: r1.y.saturating_add(r1.h),
            w: rect.w,
            h: gap,
        }
    };
    out.push(SplitHandle {
        index,
        rect: divider,
        vertical: *vertical,
    });
    collect_split_handles(first, r1, gap, next_index, out)?;
    collect_split_handles(second, r2, gap, next_index, out)?;
    Ok(())
}

fn subtree_min_extent(
    node: &Node,
    windows: &BTreeMap<WindowId, Window>,
    vertical: bool,
    gap: i32,
) -> Result<i32, WmError> {
    match node {
        Node::Leaf(id) => {
            let win = windows.get(id).ok_or(WmError::UnknownWindow(*id))?;
            Ok(if vertical { win.min_w } else { win.min_h })
        }
        Node::Split {
            vertical: sv,
            ratio,
            first,
            second,
        } => {
            let m1 = subtree_min_extent(first, windows, vertical, gap)?;
            let m2 = subtree_min_extent(second, windows, vertical, gap)?;
            if *sv == vertical {
                let r1 = i64::from(*ratio).max(1);
                let r2 = i64::from(1000u16.saturating_sub(*ratio)).max(1);
                let mut need1 = (i64::from(m1) * 1000 + r1 - 1) / r1;
                while (need1 * r1 / 1000) < i64::from(m1) {
                    need1 += 1;
                }
                let mut need2 = (i64::from(m2) * 1000 + r2 - 1) / r2;
                while (need2 - (need2 * r1 / 1000)) < i64::from(m2) {
                    need2 += 1;
                }
                let usable = need1.max(need2).max(i64::from(m1) + i64::from(m2));
                let total = usable
                    .checked_add(i64::from(gap))
                    .ok_or(WmError::DoesNotFit)?;
                i32::try_from(total).map_err(|_| WmError::DoesNotFit)
            } else {
                Ok(m1.max(m2))
            }
        }
    }
}

fn clamped_ratio(usable: i32, desired_first: i32, min_first: i32, min_second: i32) -> Option<u16> {
    if usable < 2 || min_first.saturating_add(min_second) > usable {
        return None;
    }
    let max_first = usable.saturating_sub(min_second);
    let clamped = desired_first.clamp(min_first, max_first);
    let raw = (i64::from(clamped) * 1000 + i64::from(usable) / 2) / i64::from(usable);
    let mut ratio = u16::try_from(raw.clamp(1, 999)).ok()?;
    let actual = mul_ratio(usable, ratio).ok()?;
    if actual < min_first {
        while ratio < 999 && mul_ratio(usable, ratio).ok()? < min_first {
            ratio += 1;
        }
    } else if actual > max_first {
        while ratio > 1 && mul_ratio(usable, ratio).ok()? > max_first {
            ratio -= 1;
        }
    }
    let final_first = mul_ratio(usable, ratio).ok()?;
    if final_first >= min_first && final_first <= max_first {
        Some(ratio)
    } else {
        None
    }
}

fn move_split_node_to(
    node: &mut Node,
    windows: &BTreeMap<WindowId, Window>,
    rect: Rect,
    gap: i32,
    target_index: usize,
    target_pos: i32,
    cursor: &mut usize,
) -> Result<bool, WmError> {
    let Node::Split {
        vertical,
        ratio,
        first,
        second,
    } = node
    else {
        return Ok(false);
    };
    let here = *cursor;
    *cursor = cursor.saturating_add(1);
    if here == target_index {
        let usable = if *vertical {
            rect.w.checked_sub(gap)
        } else {
            rect.h.checked_sub(gap)
        }
        .ok_or(WmError::DoesNotFit)?;
        let origin = if *vertical { rect.x } else { rect.y };
        let desired_first = target_pos.saturating_sub(origin).saturating_sub(gap / 2);
        let min_first = subtree_min_extent(first, windows, *vertical, gap)?;
        let min_second = subtree_min_extent(second, windows, *vertical, gap)?;
        if let Some(new_ratio) = clamped_ratio(usable, desired_first, min_first, min_second) {
            *ratio = new_ratio;
        }
        return Ok(true);
    }
    let (r1, r2) = split_rect(rect, *vertical, *ratio, gap).map_err(lift)?;
    if move_split_node_to(first, windows, r1, gap, target_index, target_pos, cursor)? {
        return Ok(true);
    }
    move_split_node_to(second, windows, r2, gap, target_index, target_pos, cursor)
}

fn reset_split_node(
    node: &mut Node,
    windows: &BTreeMap<WindowId, Window>,
    rect: Rect,
    gap: i32,
    target_index: usize,
    cursor: &mut usize,
) -> Result<bool, WmError> {
    let Node::Split {
        vertical,
        ratio,
        first,
        second,
    } = node
    else {
        return Ok(false);
    };
    let here = *cursor;
    *cursor = cursor.saturating_add(1);
    if here == target_index {
        let usable = if *vertical {
            rect.w.checked_sub(gap)
        } else {
            rect.h.checked_sub(gap)
        }
        .ok_or(WmError::DoesNotFit)?;
        let min_first = subtree_min_extent(first, windows, *vertical, gap)?;
        let min_second = subtree_min_extent(second, windows, *vertical, gap)?;
        if let Some(new_ratio) = clamped_ratio(usable, usable / 2, min_first, min_second) {
            *ratio = new_ratio;
        }
        return Ok(true);
    }
    let (r1, r2) = split_rect(rect, *vertical, *ratio, gap).map_err(lift)?;
    if reset_split_node(first, windows, r1, gap, target_index, cursor)? {
        return Ok(true);
    }
    reset_split_node(second, windows, r2, gap, target_index, cursor)
}

fn equalize_tree(
    node: &mut Node,
    windows: &BTreeMap<WindowId, Window>,
    rect: Rect,
    gap: i32,
) -> Result<(), WmError> {
    let Node::Split {
        vertical,
        ratio,
        first,
        second,
    } = node
    else {
        return Ok(());
    };
    let usable = if *vertical {
        rect.w.checked_sub(gap)
    } else {
        rect.h.checked_sub(gap)
    }
    .ok_or(WmError::DoesNotFit)?;
    // Reset child ratios to 500 first so extreme nested ratios do not artificially
    // inflate minimum extents before clamping this split to 50/50.
    set_all_ratios_raw(first, DEFAULT_RATIO);
    set_all_ratios_raw(second, DEFAULT_RATIO);
    let min_first = subtree_min_extent(first, windows, *vertical, gap)?;
    let min_second = subtree_min_extent(second, windows, *vertical, gap)?;
    if let Some(new_ratio) = clamped_ratio(usable, usable / 2, min_first, min_second) {
        *ratio = new_ratio;
    }
    let (r1, r2) = split_rect(rect, *vertical, *ratio, gap).map_err(lift)?;
    equalize_tree(first, windows, r1, gap)?;
    equalize_tree(second, windows, r2, gap)?;
    Ok(())
}

fn set_all_ratios_raw(node: &mut Node, value: u16) {
    if let Node::Split {
        ratio,
        first,
        second,
        ..
    } = node
    {
        *ratio = value;
        set_all_ratios_raw(first, value);
        set_all_ratios_raw(second, value);
    }
}

fn ratio_from_px(
    first: Rect,
    delta: i32,
    parent: Rect,
    vertical: bool,
    gap: i32,
) -> Result<u16, InvariantViolation> {
    let usable = if vertical {
        parent.w.checked_sub(gap)
    } else {
        parent.h.checked_sub(gap)
    }
    .ok_or(InvariantViolation::DoesNotFit)?;
    let current = if vertical { first.w } else { first.h };
    let new_first = current
        .checked_add(delta)
        .ok_or(InvariantViolation::DoesNotFit)?;
    if usable < 2 || new_first < 1 || new_first >= usable {
        return Err(InvariantViolation::DoesNotFit);
    }
    let ratio = i64::from(new_first) * 1000 / i64::from(usable);
    let ratio = u16::try_from(ratio).map_err(|_| InvariantViolation::DoesNotFit)?;
    if !(1..1000).contains(&ratio) {
        return Err(InvariantViolation::DoesNotFit);
    }
    Ok(ratio)
}

fn split_rect(
    rect: Rect,
    vertical: bool,
    ratio: u16,
    gap: i32,
) -> Result<(Rect, Rect), InvariantViolation> {
    if !(1..1000).contains(&ratio) {
        return Err(InvariantViolation::BadRatio);
    }
    if gap < 0 || rect.w <= 0 || rect.h <= 0 {
        return Err(InvariantViolation::DoesNotFit);
    }
    if vertical {
        let usable = rect
            .w
            .checked_sub(gap)
            .ok_or(InvariantViolation::DoesNotFit)?;
        if usable < 2 {
            return Err(InvariantViolation::DoesNotFit);
        }
        let first_w = mul_ratio(usable, ratio)?;
        let second_w = usable
            .checked_sub(first_w)
            .ok_or(InvariantViolation::DoesNotFit)?;
        if first_w < 1 || second_w < 1 {
            return Err(InvariantViolation::DoesNotFit);
        }
        let x2 = rect
            .x
            .checked_add(first_w)
            .ok_or(InvariantViolation::DoesNotFit)?
            .checked_add(gap)
            .ok_or(InvariantViolation::DoesNotFit)?;
        Ok((
            Rect {
                x: rect.x,
                y: rect.y,
                w: first_w,
                h: rect.h,
            },
            Rect {
                x: x2,
                y: rect.y,
                w: second_w,
                h: rect.h,
            },
        ))
    } else {
        let usable = rect
            .h
            .checked_sub(gap)
            .ok_or(InvariantViolation::DoesNotFit)?;
        if usable < 2 {
            return Err(InvariantViolation::DoesNotFit);
        }
        let first_h = mul_ratio(usable, ratio)?;
        let second_h = usable
            .checked_sub(first_h)
            .ok_or(InvariantViolation::DoesNotFit)?;
        if first_h < 1 || second_h < 1 {
            return Err(InvariantViolation::DoesNotFit);
        }
        let y2 = rect
            .y
            .checked_add(first_h)
            .ok_or(InvariantViolation::DoesNotFit)?
            .checked_add(gap)
            .ok_or(InvariantViolation::DoesNotFit)?;
        Ok((
            Rect {
                x: rect.x,
                y: rect.y,
                w: rect.w,
                h: first_h,
            },
            Rect {
                x: rect.x,
                y: y2,
                w: rect.w,
                h: second_h,
            },
        ))
    }
}

fn mul_ratio(usable: i32, ratio: u16) -> Result<i32, InvariantViolation> {
    let value = i64::from(usable) * i64::from(ratio) / 1000;
    i32::try_from(value).map_err(|_| InvariantViolation::DoesNotFit)
}

struct Measured {
    leaf_area: i64,
    gap_area: i64,
    leaves: Vec<(WindowId, Rect)>,
}

fn measure(node: &Node, rect: Rect, gap: i32) -> Result<Measured, InvariantViolation> {
    match node {
        Node::Leaf(id) => {
            let leaf_area = i64::from(rect.w)
                .checked_mul(i64::from(rect.h))
                .ok_or(InvariantViolation::DoesNotFit)?;
            Ok(Measured {
                leaf_area,
                gap_area: 0,
                leaves: vec![(*id, rect)],
            })
        }
        Node::Split {
            vertical,
            ratio,
            first,
            second,
        } => {
            let (r1, r2) = split_rect(rect, *vertical, *ratio, gap)?;
            let gap_here = if *vertical {
                i64::from(gap).checked_mul(i64::from(rect.h))
            } else {
                i64::from(gap).checked_mul(i64::from(rect.w))
            }
            .ok_or(InvariantViolation::DoesNotFit)?;
            let left = measure(first, r1, gap)?;
            let right = measure(second, r2, gap)?;
            let mut leaves = left.leaves;
            leaves.extend(right.leaves);
            let leaf_area = left
                .leaf_area
                .checked_add(right.leaf_area)
                .ok_or(InvariantViolation::DoesNotFit)?;
            let gap_area = left
                .gap_area
                .checked_add(right.gap_area)
                .and_then(|sum| sum.checked_add(gap_here))
                .ok_or(InvariantViolation::DoesNotFit)?;
            Ok(Measured {
                leaf_area,
                gap_area,
                leaves,
            })
        }
    }
}

fn check_gaps(node: &Node, rect: Rect, gap: i32) -> Result<(), InvariantViolation> {
    let Node::Split {
        vertical,
        ratio,
        first,
        second,
    } = node
    else {
        return Ok(());
    };
    let (r1, r2) = split_rect(rect, *vertical, *ratio, gap)?;
    let found = if *vertical {
        r2.x.checked_sub(r1.x.saturating_add(r1.w))
    } else {
        r2.y.checked_sub(r1.y.saturating_add(r1.h))
    }
    .ok_or(InvariantViolation::DoesNotFit)?;
    if found != gap {
        return Err(InvariantViolation::Gap {
            expected: gap,
            found,
        });
    }
    check_gaps(first, r1, gap)?;
    check_gaps(second, r2, gap)?;
    Ok(())
}

fn overlaps(a: Rect, b: Rect) -> bool {
    a.x < b.x.saturating_add(b.w)
        && b.x < a.x.saturating_add(a.w)
        && a.y < b.y.saturating_add(b.h)
        && b.y < a.y.saturating_add(a.h)
}

fn center(rect: Rect) -> (i64, i64) {
    (
        i64::from(rect.x) + i64::from(rect.w) / 2,
        i64::from(rect.y) + i64::from(rect.h) / 2,
    )
}

fn wrap_index(index: usize, len: usize, delta: i32) -> usize {
    if len == 0 {
        return 0;
    }
    let len_i = i64::try_from(len).unwrap_or(1);
    let index_i = i64::try_from(index).unwrap_or(0);
    let shifted = index_i + i64::from(delta);
    let modulo = shifted.rem_euclid(len_i);
    usize::try_from(modulo).unwrap_or(0)
}

fn clamp_i32(value: i32, lo: i32, hi: i32) -> i32 {
    let hi = if hi < lo { lo } else { hi };
    if value < lo {
        lo
    } else if value > hi {
        hi
    } else {
        value
    }
}

fn clamp_origin(rect: Rect, bounds: Rect, vis_w: i32, vis_h: i32) -> Rect {
    let vis_w = vis_w.max(1).min(bounds.w.max(1));
    let vis_h = vis_h.max(1).min(bounds.h.max(1));
    let max_x = bounds.x.saturating_add((bounds.w - vis_w).max(0));
    let max_y = bounds.y.saturating_add((bounds.h - vis_h).max(0));
    Rect {
        x: clamp_i32(rect.x, bounds.x, max_x),
        y: clamp_i32(rect.y, bounds.y, max_y),
        w: rect.w,
        h: rect.h,
    }
}

struct Cursor<'a> {
    data: &'a [u8],
    index: usize,
}

impl<'a> Cursor<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, index: 0 }
    }

    fn next(&mut self) -> Option<u8> {
        let byte = self.data.get(self.index).copied()?;
        self.index += 1;
        Some(byte)
    }
}

enum Step {
    Done,
    Act(Result<(), WmError>),
}

fn nth_id(ids: &[WindowId], byte: u8) -> Option<WindowId> {
    let len = ids.len();
    if len == 0 {
        return None;
    }
    ids.get(usize::from(byte) % len).copied()
}

fn direction_from(byte: u8) -> Direction {
    match byte % 4 {
        0 => Direction::Left,
        1 => Direction::Right,
        2 => Direction::Up,
        _ => Direction::Down,
    }
}

fn fuzz_open(shell: &mut Shell, bytes: &mut Cursor<'_>) -> Step {
    let Some(byte) = bytes.next() else {
        return Step::Done;
    };
    let min = 8 + i32::from(byte % 24);
    Step::Act(shell.open(min, min, u64::from(byte)).map(|_| ()))
}

fn fuzz_close(shell: &mut Shell, bytes: &mut Cursor<'_>) -> Step {
    let Some(byte) = bytes.next() else {
        return Step::Done;
    };
    let ids = shell.all_ids();
    let Some(id) = nth_id(&ids, byte) else {
        return Step::Act(Err(WmError::EmptyFocus));
    };
    Step::Act(shell.close(id))
}

fn fuzz_focus_dir(shell: &mut Shell, bytes: &mut Cursor<'_>) -> Step {
    let Some(byte) = bytes.next() else {
        return Step::Done;
    };
    Step::Act(shell.focus_dir(direction_from(byte)))
}

fn fuzz_move(shell: &mut Shell, bytes: &mut Cursor<'_>) -> Step {
    let Some(which) = bytes.next() else {
        return Step::Done;
    };
    let Some(dx) = bytes.next() else {
        return Step::Done;
    };
    let Some(dy) = bytes.next() else {
        return Step::Done;
    };
    let ids = shell.all_ids();
    let Some(id) = nth_id(&ids, which) else {
        return Step::Act(Err(WmError::EmptyFocus));
    };
    Step::Act(shell.move_by(
        id,
        i8::from_le_bytes([dx]).into(),
        i8::from_le_bytes([dy]).into(),
    ))
}

fn fuzz_resize(shell: &mut Shell, bytes: &mut Cursor<'_>) -> Step {
    let Some(which) = bytes.next() else {
        return Step::Done;
    };
    let Some(dw) = bytes.next() else {
        return Step::Done;
    };
    let Some(dh) = bytes.next() else {
        return Step::Done;
    };
    let ids = shell.all_ids();
    let Some(id) = nth_id(&ids, which) else {
        return Step::Act(Err(WmError::EmptyFocus));
    };
    Step::Act(shell.resize(
        id,
        i8::from_le_bytes([dw]).into(),
        i8::from_le_bytes([dh]).into(),
    ))
}

fn fuzz_on_window(
    shell: &mut Shell,
    bytes: &mut Cursor<'_>,
    op: impl FnOnce(&mut Shell, WindowId) -> Result<(), WmError>,
) -> Step {
    let Some(byte) = bytes.next() else {
        return Step::Done;
    };
    let ids = shell.all_ids();
    let Some(id) = nth_id(&ids, byte) else {
        return Step::Act(Err(WmError::EmptyFocus));
    };
    Step::Act(op(shell, id))
}

fn fuzz_move_workspace(shell: &mut Shell, bytes: &mut Cursor<'_>) -> Step {
    let Some(which) = bytes.next() else {
        return Step::Done;
    };
    let Some(dest_byte) = bytes.next() else {
        return Step::Done;
    };
    let ids = shell.all_ids();
    let Some(id) = nth_id(&ids, which) else {
        return Step::Act(Err(WmError::EmptyFocus));
    };
    let dest = match workspace_id(u32::from(dest_byte % 3) + 1) {
        Ok(id) => id,
        Err(error) => return Step::Act(Err(error)),
    };
    Step::Act(shell.move_to_workspace(id, dest))
}

fn fuzz_switch(shell: &mut Shell, bytes: &mut Cursor<'_>) -> Step {
    let Some(byte) = bytes.next() else {
        return Step::Done;
    };
    match workspace_id(u32::from(byte % 3) + 1) {
        Ok(id) => Step::Act(shell.switch_workspace(id)),
        Err(error) => Step::Act(Err(error)),
    }
}

fn fuzz_ratio(shell: &mut Shell, bytes: &mut Cursor<'_>) -> Step {
    let Some(which) = bytes.next() else {
        return Step::Done;
    };
    let Some(ratio_byte) = bytes.next() else {
        return Step::Done;
    };
    let ids = shell.all_ids();
    let Some(id) = nth_id(&ids, which) else {
        return Step::Act(Err(WmError::EmptyFocus));
    };
    let ratio = u16::from(ratio_byte % 249) + 1;
    let ratio = ratio.saturating_mul(4).clamp(1, 999);
    Step::Act(shell.set_ratio(id, ratio))
}

fn fuzz_bounds(shell: &mut Shell, bytes: &mut Cursor<'_>) -> Step {
    let Some(width_byte) = bytes.next() else {
        return Step::Done;
    };
    let Some(height_byte) = bytes.next() else {
        return Step::Done;
    };
    let widths = [400, 640, 800, 1024, 1280, 1600, 1920, 2560];
    let heights = [300, 480, 600, 720, 800, 900, 1080, 1440];
    let width = match widths.get(usize::from(width_byte) % widths.len()).copied() {
        Some(value) => value,
        None => return Step::Act(Err(WmError::BadBounds)),
    };
    let height = match heights
        .get(usize::from(height_byte) % heights.len())
        .copied()
    {
        Some(value) => value,
        None => return Step::Act(Err(WmError::BadBounds)),
    };
    Step::Act(shell.set_bounds(Rect {
        x: 0,
        y: 0,
        w: width,
        h: height,
    }))
}

/// Apply a deterministic operation sequence. Refused operations leave the shell unchanged.
/// A non-empty `violations` list means a successful-looking step broke I1–I3 or the structure.
pub fn fuzz_operation_sequence(data: &[u8]) -> (Shell, FuzzReport) {
    let mut report = FuzzReport {
        applied: 0,
        refused: 0,
        violations: Vec::new(),
    };
    let Ok(mut shell) = Shell::try_new(
        Rect {
            x: 0,
            y: 0,
            w: 800,
            h: 600,
        },
        4,
        4,
    ) else {
        report.violations.push(InvariantViolation::DoesNotFit);
        let fallback = Shell {
            bounds: Rect {
                x: 0,
                y: 0,
                w: 800,
                h: 600,
            },
            gaps_in: 4,
            gaps_out: 4,
            visible_w: VISIBLE_STRIP,
            visible_h: VISIBLE_STRIP,
            workspaces: BTreeMap::new(),
            active: WorkspaceId::ONE,
            next_id: 1,
        };
        return (fallback, report);
    };
    let mut bytes = Cursor::new(data);
    while let Some(op) = bytes.next() {
        let step = match op % 14 {
            0 => fuzz_open(&mut shell, &mut bytes),
            1 => fuzz_close(&mut shell, &mut bytes),
            2 => Step::Act(shell.focus_next()),
            3 => Step::Act(shell.focus_prev()),
            4 => fuzz_focus_dir(&mut shell, &mut bytes),
            5 => fuzz_move(&mut shell, &mut bytes),
            6 => fuzz_resize(&mut shell, &mut bytes),
            7 => fuzz_on_window(&mut shell, &mut bytes, Shell::toggle_float),
            8 => fuzz_on_window(&mut shell, &mut bytes, Shell::maximize),
            9 => fuzz_move_workspace(&mut shell, &mut bytes),
            10 => fuzz_switch(&mut shell, &mut bytes),
            11 => Step::Act(shell.toggle_mode()),
            12 => fuzz_ratio(&mut shell, &mut bytes),
            13 => fuzz_bounds(&mut shell, &mut bytes),
            _ => Step::Act(Err(WmError::EmptyFocus)),
        };
        let action = match step {
            Step::Done => break,
            Step::Act(action) => action,
        };
        match action {
            Ok(()) => {
                report.applied += 1;
                if let Err(violation) = shell.audit() {
                    report.violations.push(violation);
                    break;
                }
            }
            Err(WmError::Invariant(violation)) => {
                report.violations.push(violation);
                break;
            }
            Err(_) => {
                report.refused += 1;
            }
        }
    }
    (shell, report)
}

#[cfg(test)]
fn sibling_subtree(node: &Node, id: WindowId) -> Option<Node> {
    let Node::Split { first, second, .. } = node else {
        return None;
    };
    if first.is_exact_leaf(id) {
        return Some(second.as_ref().clone());
    }
    if second.is_exact_leaf(id) {
        return Some(first.as_ref().clone());
    }
    if first.contains(id) {
        return sibling_subtree(first, id);
    }
    if second.contains(id) {
        sibling_subtree(second, id)
    } else {
        None
    }
}

#[cfg(test)]
fn contains_subtree(hay: &Node, needle: &Node) -> bool {
    if hay == needle {
        return true;
    }
    match hay {
        Node::Leaf(_) => false,
        Node::Split { first, second, .. } => {
            contains_subtree(first, needle) || contains_subtree(second, needle)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::collection::vec as byte_vec;
    use proptest::prelude::*;
    use proptest::test_runner::Config as ProptestConfig;

    fn canvas() -> Shell {
        Shell::try_new(
            Rect {
                x: 0,
                y: 0,
                w: 108,
                h: 108,
            },
            10,
            4,
        )
        .expect("canvas")
    }

    fn clean(data: &[u8]) -> Shell {
        let (shell, report) = fuzz_operation_sequence(data);
        assert!(report.violations.is_empty(), "{:?}", report.violations);
        assert!(shell.audit().is_ok());
        shell
    }

    #[test]
    fn i2_three_pane_area_and_first_leaf_stable() {
        let mut shell = canvas();
        let first = shell.open(10, 10, 1).unwrap();
        let second = shell.open(10, 10, 2).unwrap();
        let third = shell.open(10, 10, 3).unwrap();
        shell.check_i1().unwrap();
        shell.check_i2().unwrap();
        shell.check_i3().unwrap();
        let parts = shell.partition().unwrap();
        assert_eq!(
            parts,
            vec![
                (
                    first,
                    Rect {
                        x: 4,
                        y: 4,
                        w: 45,
                        h: 100
                    }
                ),
                (
                    second,
                    Rect {
                        x: 59,
                        y: 4,
                        w: 45,
                        h: 45
                    }
                ),
                (
                    third,
                    Rect {
                        x: 59,
                        y: 59,
                        w: 45,
                        h: 45
                    }
                ),
            ]
        );
        shell.close(third).unwrap();
        assert_eq!(
            shell.partition().unwrap(),
            vec![
                (
                    first,
                    Rect {
                        x: 4,
                        y: 4,
                        w: 45,
                        h: 100
                    }
                ),
                (
                    second,
                    Rect {
                        x: 59,
                        y: 4,
                        w: 45,
                        h: 100
                    }
                ),
            ]
        );
    }

    #[test]
    fn i6_close_promotes_sibling_unchanged() {
        let mut shell = canvas();
        let first = shell.open(10, 10, 1).unwrap();
        shell.open(10, 10, 2).unwrap();
        shell.open(10, 10, 3).unwrap();
        shell.open(10, 10, 4).unwrap();
        let before = shell.active_ws().unwrap().tree.clone().unwrap();
        let sibling = sibling_subtree(&before, first).unwrap();
        shell.close(first).unwrap();
        let after = shell.active_ws().unwrap().tree.clone().unwrap();
        assert_eq!(after, sibling);
        shell.check_i1().unwrap();
        shell.check_i2().unwrap();
    }

    #[test]
    fn i4_toggle_mode_preserves_windows_focus_and_tags() {
        let mut shell = canvas();
        shell.open(20, 20, 11).unwrap();
        shell.open(20, 20, 9).unwrap();
        let before = shell.clone();
        shell.toggle_mode().unwrap();
        assert!(same_except_active_mode(&before, &shell));
        shell.toggle_mode().unwrap();
        assert_eq!(shell, before);
    }

    #[test]
    fn edges_resize_floating_windows_and_refuse_below_min() {
        let mut shell = Shell::try_new(
            Rect {
                x: 0,
                y: 0,
                w: 400,
                h: 300,
            },
            8,
            8,
        )
        .expect("shell");
        let id = shell.open(80, 60, 1).expect("open");
        let before = shell
            .layout()
            .expect("layout")
            .into_iter()
            .find(|placed| placed.id == id)
            .expect("placed")
            .rect;
        shell
            .resize_edge(id, ResizeEdge::Right, 30, 0)
            .expect("right");
        let wider = shell
            .layout()
            .expect("layout")
            .into_iter()
            .find(|placed| placed.id == id)
            .expect("placed")
            .rect;
        assert_eq!(wider.w, before.w + 30);
        assert_eq!(wider.x, before.x);
        shell
            .resize_edge(id, ResizeEdge::Left, -10, 0)
            .expect("left");
        let shifted = shell
            .layout()
            .expect("layout")
            .into_iter()
            .find(|placed| placed.id == id)
            .expect("placed")
            .rect;
        assert_eq!(shifted.x, 0);
        assert_eq!(shifted.w, wider.w + 10);
        let unchanged = shell.clone();
        assert!(
            shell
                .resize_edge(id, ResizeEdge::Bottom, 0, -10_000)
                .is_err()
        );
        assert_eq!(shell, unchanged);
    }

    #[test]
    fn swap_flip_and_monocle_change_the_dwindle_tree() {
        let mut shell = canvas();
        shell.toggle_mode().expect("mode");
        let first = shell.open(10, 10, 1).expect("first");
        let second = shell.open(10, 10, 2).expect("second");
        shell.swap_dir(Direction::Left).expect("swap");
        let swapped = shell.partition().expect("partition");
        let left = swapped
            .iter()
            .min_by_key(|(_, rect)| rect.x)
            .expect("left")
            .0;
        assert_eq!(left, second);
        shell.flip_split(second).expect("flip");
        let flipped = shell.partition().expect("partition");
        let top = flipped
            .iter()
            .find(|(id, _)| *id == first)
            .expect("first")
            .1
            .y;
        let bottom = flipped
            .iter()
            .find(|(id, _)| *id == second)
            .expect("second")
            .1
            .y;
        assert_ne!(top, bottom);
        assert!(shell.toggle_monocle().expect("monocle"));
        let shown = shell.layout().expect("layout");
        assert_eq!(shown.len(), 1);
        assert!(shown.iter().any(|placed| placed.rect.w > 80));
        assert!(!shell.toggle_monocle().expect("restore"));
        assert_eq!(shell.layout().expect("layout").len(), 2);
        shell.check_i1().expect("i1");
    }

    #[test]
    fn toggle_monocle_for_focuses_clicked_window_and_restores_on_second_click() {
        let mut shell = canvas();
        shell.toggle_mode().expect("mode");
        let first = shell.open(10, 10, 1).expect("first");
        let second = shell.open(10, 10, 2).expect("second");
        // Second is focused; requesting monocle for `first` must monocle `first`, not `second`.
        assert_eq!(shell.focus().expect("focus"), Some(second));
        assert!(shell.toggle_monocle_for(first).expect("monocle first"));
        assert_eq!(shell.focus().expect("focus"), Some(first));
        let shown = shell.layout().expect("layout");
        assert_eq!(shown.len(), 1);
        assert_eq!(shown[0].id, first);
        assert!(shown[0].rect.w > 80);
        // Requesting monocle for `first` again restores the dwindle tree.
        assert!(!shell.toggle_monocle_for(first).expect("restore"));
        assert_eq!(shell.layout().expect("layout").len(), 2);
        shell.audit().expect("audit");
    }

    #[test]
    fn dock_tiled_swaps_and_resplits_preserving_invariants() {
        let mut shell = canvas();
        shell.toggle_mode().expect("mode");
        let a = shell.open(10, 10, 1).expect("a");
        let b = shell.open(10, 10, 2).expect("b");
        let c = shell.open(10, 10, 3).expect("c");

        // Swap `a` and `c`.
        shell.dock_tiled(a, c, TileDrop::Swap).expect("swap");
        shell.audit().expect("audit after swap");
        let parts = shell.partition().expect("parts");
        let rect_c = parts.iter().find(|(id, _)| *id == c).expect("c").1;
        let rect_a = parts.iter().find(|(id, _)| *id == a).expect("a").1;
        assert!(rect_c.x < rect_a.x, "c should now be on the left");

        // Move `b` to the Top of `c` (re-splitting `c` vertically stacked).
        shell.dock_tiled(b, c, TileDrop::Top).expect("dock top");
        shell.audit().expect("audit after dock");
        let parts = shell.partition().expect("parts");
        let rect_b = parts.iter().find(|(id, _)| *id == b).expect("b").1;
        let rect_c = parts.iter().find(|(id, _)| *id == c).expect("c").1;
        assert_eq!(rect_b.x, rect_c.x);
        assert!(rect_b.y < rect_c.y);
    }

    #[test]
    fn split_handles_drag_clamp_to_minimums_and_equalize() {
        let mut shell = canvas();
        shell.toggle_mode().expect("mode");
        let a = shell.open(20, 20, 1).expect("a");
        let b = shell.open(20, 20, 2).expect("b");
        let _c = shell.open(20, 20, 3).expect("c");
        let handles = shell.split_handles().expect("handles");
        assert_eq!(handles.len(), 2);
        assert!(handles[0].vertical);
        assert!(!handles[1].vertical);

        // Drag root vertical divider far right: clamps cleanly to b/c min width without error.
        shell.move_split_to(0, 1000).expect("clamp right");
        shell.audit().expect("audit after clamp");
        let parts = shell.partition().expect("parts");
        let rect_a = parts.iter().find(|(id, _)| *id == a).expect("a").1;
        let rect_b = parts.iter().find(|(id, _)| *id == b).expect("b").1;
        assert!(rect_a.w > rect_b.w);
        assert!(rect_b.w >= 20);

        // Equalize restores symmetric 50/50 split.
        shell.equalize_splits().expect("equalize");
        shell.audit().expect("audit after equalize");
        let parts = shell.partition().expect("parts");
        let rect_a = parts.iter().find(|(id, _)| *id == a).expect("a").1;
        let rect_b = parts.iter().find(|(id, _)| *id == b).expect("b").1;
        assert_eq!(rect_a.w, rect_b.w);
    }

    #[test]
    fn resize_edge_adjusts_ancestor_split_in_nested_dwindle() {
        let mut shell = canvas();
        shell.toggle_mode().expect("mode");
        let a = shell.open(10, 10, 1).expect("a");
        let b = shell.open(10, 10, 2).expect("b");
        let _c = shell.open(10, 10, 3).expect("c");
        let before_a = shell
            .partition()
            .expect("parts")
            .into_iter()
            .find(|(id, _)| *id == a)
            .expect("a")
            .1;
        // `b`'s immediate parent is horizontal (b/c), but dragging `b`'s Left edge
        // adjusts the ancestor vertical split between `a` and `(b/c)`.
        shell
            .resize_edge(b, ResizeEdge::Left, -10, 0)
            .expect("resize left edge of b");
        let after_a = shell
            .partition()
            .expect("parts")
            .into_iter()
            .find(|(id, _)| *id == a)
            .expect("a")
            .1;
        assert!(after_a.w < before_a.w);
        shell.audit().expect("audit");
    }

    #[test]
    fn pointer_near_the_edge_picks_a_snap_zone() {
        let bounds = Rect {
            x: 0,
            y: 0,
            w: 200,
            h: 100,
        };
        assert_eq!(snap_zone_at(bounds, 2, 50), Some(SnapZone::LeftHalf));
        assert_eq!(snap_zone_at(bounds, 2, 2), Some(SnapZone::TopLeft));
        assert_eq!(snap_zone_at(bounds, 100, 2), Some(SnapZone::Maximize));
        assert_eq!(snap_zone_at(bounds, 190, 90), Some(SnapZone::BottomRight));
        assert_eq!(snap_zone_at(bounds, 100, 50), None);
    }

    #[test]
    fn window_rule_pins_on_open_and_stays_above_later_windows() {
        let mut shell = Shell::try_new(
            Rect {
                x: 0,
                y: 0,
                w: 800,
                h: 600,
            },
            0,
            0,
        )
        .expect("shell");
        let _under = shell.open(80, 60, 1).expect("under");
        let rule = WindowRule::floating_centered(80, 60, 200, 160).with_pin();
        let pinned = shell.open_with_rule(rule, 11).expect("pinned");
        let layout = shell.layout().expect("layout");
        let placed = layout
            .iter()
            .find(|item| item.id == pinned)
            .expect("placed");
        assert!(placed.pinned);
        assert!(placed.floating);
        assert_eq!(layout.last().map(|item| item.id), Some(pinned));
        let later = shell.open(80, 60, 2).expect("later");
        let layout = shell.layout().expect("layout");
        assert_eq!(layout.last().map(|item| item.id), Some(pinned));
        assert_ne!(layout.last().map(|item| item.id), Some(later));
    }

    #[test]
    fn floating_rule_can_become_the_first_tile() {
        for (w, h) in [(640, 480), (1280, 800)] {
            let bounds = Rect { x: 0, y: 0, w, h };
            let mut shell = Shell::try_new(bounds, 0, 0).unwrap();
            shell.toggle_mode().unwrap();
            let settings = shell.open(320, 240, SETTINGS_TAG).unwrap();
            assert!(shell.partition().unwrap().is_empty());
            shell.toggle_float(settings).unwrap();
            assert_eq!(shell.focus().unwrap(), Some(settings));
            let placement = shell
                .layout()
                .unwrap()
                .into_iter()
                .find(|window| window.id == settings)
                .unwrap();
            assert!(!placement.floating);
            assert_eq!(placement.rect, bounds);
            shell.audit().unwrap();
        }

        let (_, report) = fuzz_operation_sequence(&[
            67, 0, 0, 18, 0, 1, 0, 1, 0, 43, 0, 23, 0, 0, 0, 7, 161, 137,
        ]);
        assert!(report.violations.is_empty(), "{report:?}");
    }

    #[test]
    fn window_rules_center_dialogs_without_splitting_the_tree() {
        let mut shell = Shell::try_new(
            Rect {
                x: 0,
                y: 0,
                w: 800,
                h: 600,
            },
            0,
            0,
        )
        .expect("shell");
        shell.toggle_mode().expect("mode");
        let _tiled = shell.open(80, 60, 1).expect("tile");
        let before = shell.partition().expect("partition");
        let settings = shell.open(320, 240, SETTINGS_TAG).expect("settings");
        let dialog = shell.open(320, 200, DIALOG_TAG).expect("dialog");
        assert_eq!(shell.partition().expect("partition"), before);
        let layout = shell.layout().expect("layout");
        for (id, width, height) in [(settings, 480, 360), (dialog, 420, 280)] {
            let placed = layout.iter().find(|item| item.id == id).expect("placed");
            assert!(placed.floating);
            assert_eq!(placed.rect.w, width);
            assert_eq!(placed.rect.h, height);
            assert_eq!(placed.rect.x, (800 - width) / 2);
            assert_eq!(placed.rect.y, (600 - height) / 2);
        }
    }

    #[test]
    fn clamp_keeps_title_inside_bounds() {
        let mut shell = Shell::try_new(
            Rect {
                x: 0,
                y: 0,
                w: 200,
                h: 100,
            },
            0,
            0,
        )
        .unwrap();
        let id = shell.open(24, 24, 1).unwrap();
        shell.move_by(id, 10_000, 10_000).unwrap();
        let placed = shell.layout().unwrap();
        let rect = placed.iter().find(|placed| placed.id == id).unwrap().rect;
        assert_eq!(rect.x, 176);
        assert_eq!(rect.y, 76);
        shell.move_by(id, -20_000, -20_000).unwrap();
        let placed = shell.layout().unwrap();
        let rect = placed.iter().find(|placed| placed.id == id).unwrap().rect;
        assert_eq!((rect.x, rect.y), (0, 0));
    }

    #[test]
    fn i3_refused_open_does_not_change_state() {
        let shell = canvas();
        let mut refused = shell.clone();
        assert!(refused.open(10_000, 10_000, 1).is_err());
        assert_eq!(refused, shell);
    }

    #[test]
    fn fuzz_empty_and_fixed_corpus_are_clean() {
        let (_shell, report) = fuzz_operation_sequence(&[]);
        assert!(report.violations.is_empty());
        assert_eq!(report.applied, 0);
        let _ = clean(&[0, 10, 0, 12, 11, 5, 0, 30, 40, 10, 1, 1, 0]);
    }

    fn same_except_active_mode(before: &Shell, after: &Shell) -> bool {
        if before.bounds != after.bounds
            || before.gaps_in != after.gaps_in
            || before.gaps_out != after.gaps_out
            || before.visible_w != after.visible_w
            || before.visible_h != after.visible_h
            || before.active != after.active
            || before.next_id != after.next_id
        {
            return false;
        }
        before.workspaces.iter().all(|(id, left)| {
            let Some(right) = after.workspaces.get(id) else {
                return false;
            };
            let mode_ok = if *id == before.active {
                left.mode != right.mode
            } else {
                left.mode == right.mode
            };
            mode_ok
                && left.windows == right.windows
                && left.tree == right.tree
                && left.focus == right.focus
                && left.z_order == right.z_order
        })
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(40))]

        #[test]
        fn i1_tiled_leaves_do_not_overlap(bytes in byte_vec(any::<u8>(), 0..40usize)) {
            let shell = clean(&bytes);
            prop_assert!(shell.check_i1().is_ok());
        }

        #[test]
        fn i2_tiled_area_is_conserved(bytes in byte_vec(any::<u8>(), 0..40usize)) {
            let shell = clean(&bytes);
            prop_assert!(shell.check_i2().is_ok());
        }

        #[test]
        fn i3_minimum_sizes_hold_and_refusal_is_stable(bytes in byte_vec(any::<u8>(), 0..40usize)) {
            let shell = clean(&bytes);
            prop_assert!(shell.check_i3().is_ok());
            let mut refused = shell.clone();
            prop_assert!(refused.open(10_000, 10_000, 1).is_err());
            prop_assert_eq!(refused, shell);
        }

        #[test]
        fn i4_mode_toggle_preserves_window_set(bytes in byte_vec(any::<u8>(), 0..40usize)) {
            let mut shell = clean(&bytes);
            let before = shell.clone();
            prop_assert!(shell.toggle_mode().is_ok());
            prop_assert!(same_except_active_mode(&before, &shell));
            prop_assert!(shell.toggle_mode().is_ok());
            prop_assert_eq!(shell, before);
        }

        #[test]
        fn i5_operation_sequence_is_deterministic(bytes in byte_vec(any::<u8>(), 0..40usize)) {
            let (left, left_report) = fuzz_operation_sequence(&bytes);
            let (right, right_report) = fuzz_operation_sequence(&bytes);
            prop_assert!(left_report.violations.is_empty());
            prop_assert!(right_report.violations.is_empty());
            prop_assert_eq!(left, right);
        }

        #[test]
        fn i6_close_preserves_unrelated_subtree(bytes in byte_vec(any::<u8>(), 0..40usize)) {
            let shell = clean(&bytes);
            let tree = shell.active_ws().unwrap().tree.clone();
            let Some(tree) = tree else {
                return Ok(());
            };
            let mut leaves = Vec::new();
            tree.leaves(&mut leaves);
            for id in leaves {
                let Some(sibling) = sibling_subtree(&tree, id) else {
                    continue;
                };
                let mut next = shell.clone();
                if next.close(id).is_ok() {
                    let after = next.active_ws().unwrap().tree.clone();
                    let Some(after) = after else {
                        prop_assert!(false, "close removed the whole tree while a sibling existed");
                        continue;
                    };
                    prop_assert!(contains_subtree(&after, &sibling));
                    prop_assert!(next.audit().is_ok());
                } else {
                    prop_assert_eq!(&next, &shell);
                }
            }
        }
    }
}
