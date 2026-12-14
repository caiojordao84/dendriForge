//! Placed parts, wires, selection, hit-testing, and the scene outline.

use crate::CanvasError;
use crate::geom::{self, PlacedPin, snap_origin};
use crate::registry::{BodyArt, PartTemplate, TemplatePin};
use crate::route::{self, WireEnd};
use dendri_theme::PinClass;
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogicLevel {
    High,
    Low,
    Idle,
}

impl LogicLevel {
    #[must_use]
    pub const fn token(self) -> &'static str {
        match self {
            Self::High => "high",
            Self::Low => "low",
            Self::Idle => "idle",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Signal {
    pub board_id: String,
    pub pin: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Part {
    pub id: String,
    pub asset_id: String,
    pub name: String,
    pub origin_x: i32,
    pub origin_y: i32,
    pub width: i32,
    pub height: i32,
    pub rotation_deg: u16,
    pub mirror_x: bool,
    pub mirror_y: bool,
    pub pins: Vec<TemplatePin>,
    pub lit: bool,
    pub artwork: Option<BodyArt>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Wire {
    pub id: String,
    pub a_part: String,
    pub a_port: String,
    pub b_part: String,
    pub b_port: String,
    pub class: PinClass,
    pub level: LogicLevel,
    pub signal: Option<Signal>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum Selection {
    #[default]
    None,
    Part(String),
    Terminal {
        part: String,
        port: String,
    },
    Wire(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Hit {
    Empty,
    Part { id: String },
    Terminal { part: String, port: String },
    Wire { id: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutlineEntry {
    pub name: String,
    pub selected: bool,
    pub target: Selection,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Scene {
    parts: BTreeMap<String, Part>,
    wires: BTreeMap<String, Wire>,
    next_part: u64,
    next_wire: u64,
    selection: Selection,
}

impl Default for Scene {
    fn default() -> Self {
        Self {
            parts: BTreeMap::new(),
            wires: BTreeMap::new(),
            next_part: 1,
            next_wire: 1,
            selection: Selection::None,
        }
    }
}

impl Scene {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn clear(&mut self) {
        self.parts.clear();
        self.wires.clear();
        self.next_part = 1;
        self.next_wire = 1;
        self.selection = Selection::None;
    }

    pub fn place(&mut self, template: &PartTemplate, origin_x: i32, origin_y: i32) -> String {
        let id = format!("part-{}", self.next_part);
        self.next_part = self.next_part.saturating_add(1);
        self.place_with_id(&id, template, origin_x, origin_y)
    }

    pub fn place_with_id(
        &mut self,
        id: &str,
        template: &PartTemplate,
        origin_x: i32,
        origin_y: i32,
    ) -> String {
        let part = Part {
            id: id.to_owned(),
            asset_id: template.asset_id.clone(),
            name: template.name.clone(),
            origin_x: snap_origin(origin_x),
            origin_y: snap_origin(origin_y),
            width: template.width,
            height: template.height,
            rotation_deg: 0,
            mirror_x: false,
            mirror_y: false,
            pins: template.pins.clone(),
            lit: false,
            artwork: template.artwork.clone(),
        };
        self.parts.insert(id.to_owned(), part);
        id.to_owned()
    }

    pub fn move_part(
        &mut self,
        part_id: &str,
        origin_x: i32,
        origin_y: i32,
    ) -> Result<(), CanvasError> {
        let part = self
            .parts
            .get_mut(part_id)
            .ok_or_else(|| CanvasError::Missing(part_id.to_owned()))?;
        part.origin_x = snap_origin(origin_x);
        part.origin_y = snap_origin(origin_y);
        Ok(())
    }

    pub fn set_pose(
        &mut self,
        part_id: &str,
        origin_x: i32,
        origin_y: i32,
        rotation_deg: u16,
        mirror_x: bool,
        mirror_y: bool,
    ) -> Result<(), CanvasError> {
        if !matches!(rotation_deg, 0 | 90 | 180 | 270) {
            return Err(CanvasError::Pose);
        }
        let part = self
            .parts
            .get_mut(part_id)
            .ok_or_else(|| CanvasError::Missing(part_id.to_owned()))?;
        part.origin_x = snap_origin(origin_x);
        part.origin_y = snap_origin(origin_y);
        part.rotation_deg = rotation_deg;
        part.mirror_x = mirror_x;
        part.mirror_y = mirror_y;
        Ok(())
    }

    pub fn set_part_lit(&mut self, part_id: &str, lit: bool) {
        if let Some(part) = self.parts.get_mut(part_id) {
            part.lit = lit;
        }
    }

    pub fn place_next(&mut self, template: &PartTemplate) -> String {
        let slot = i32::try_from(self.parts.len()).unwrap_or(0);
        let origin = snap_origin(slot.saturating_mul(geom::MODULE_PX * 4));
        self.place(template, origin, 0)
    }

    pub fn connect(
        &mut self,
        a_part: &str,
        a_port: &str,
        b_part: &str,
        b_port: &str,
    ) -> Result<String, CanvasError> {
        let id = format!("wire-{}", self.next_wire);
        self.next_wire = self.next_wire.saturating_add(1);
        self.connect_with_id(&id, a_part, a_port, b_part, b_port)
    }

    pub fn connect_with_id(
        &mut self,
        id: &str,
        a_part: &str,
        a_port: &str,
        b_part: &str,
        b_port: &str,
    ) -> Result<String, CanvasError> {
        let class = self.pin(a_part, a_port)?.class;
        let _ = self.pin(b_part, b_port)?;
        self.wires.insert(
            id.to_owned(),
            Wire {
                id: id.to_owned(),
                a_part: a_part.to_owned(),
                a_port: a_port.to_owned(),
                b_part: b_part.to_owned(),
                b_port: b_port.to_owned(),
                class,
                level: LogicLevel::Idle,
                signal: None,
            },
        );
        Ok(id.to_owned())
    }

    pub fn bind_signal(
        &mut self,
        wire_id: &str,
        board_id: &str,
        pin: &str,
    ) -> Result<(), CanvasError> {
        let wire = self
            .wires
            .get_mut(wire_id)
            .ok_or_else(|| CanvasError::Missing(wire_id.to_owned()))?;
        wire.signal = Some(Signal {
            board_id: board_id.to_owned(),
            pin: pin.to_owned(),
        });
        Ok(())
    }

    /// Apply digital pin levels from a snapshot. Keys are board id, then pin id.
    pub fn apply_digital(&mut self, levels: &BTreeMap<String, BTreeMap<String, bool>>) {
        let mut lit_parts = Vec::new();
        for wire in self.wires.values_mut() {
            let value = wire.signal.as_ref().and_then(|signal| {
                levels
                    .get(&signal.board_id)
                    .and_then(|pins| pins.get(&signal.pin))
                    .copied()
            });
            wire.level = match value {
                Some(true) => LogicLevel::High,
                Some(false) => LogicLevel::Low,
                None => LogicLevel::Idle,
            };
            if wire.level == LogicLevel::High {
                lit_parts.push(wire.a_part.clone());
                lit_parts.push(wire.b_part.clone());
            }
        }
        for part in self.parts.values_mut() {
            part.lit = part.asset_id == "led" && lit_parts.iter().any(|id| id == &part.id);
        }
    }

    #[must_use]
    pub fn part(&self, id: &str) -> Option<&Part> {
        self.parts.get(id)
    }

    pub(crate) fn parts_slice(&self) -> Vec<(&str, &Part)> {
        self.parts
            .iter()
            .map(|(id, part)| (id.as_str(), part))
            .collect()
    }

    #[must_use]
    pub fn wire(&self, id: &str) -> Option<&Wire> {
        self.wires.get(id)
    }

    #[must_use]
    pub fn pin_world(&self, part_id: &str, port: &str) -> Option<(i32, i32)> {
        let part = self.parts.get(part_id)?;
        let pin = part.pins.iter().find(|pin| pin.port_id == port)?;
        geom::pin_world(
            body_pose(part),
            PlacedPin {
                local_x: pin.local_x,
                local_y: pin.local_y,
            },
        )
    }

    pub fn set_rotation(&mut self, part_id: &str, rotation_deg: u16) -> Result<(), CanvasError> {
        if !matches!(rotation_deg, 0 | 90 | 180 | 270) {
            return Err(CanvasError::Pose);
        }
        let part = self
            .parts
            .get_mut(part_id)
            .ok_or_else(|| CanvasError::Missing(part_id.to_owned()))?;
        part.rotation_deg = rotation_deg;
        Ok(())
    }

    pub fn set_mirror(
        &mut self,
        part_id: &str,
        mirror_x: bool,
        mirror_y: bool,
    ) -> Result<(), CanvasError> {
        let part = self
            .parts
            .get_mut(part_id)
            .ok_or_else(|| CanvasError::Missing(part_id.to_owned()))?;
        part.mirror_x = mirror_x;
        part.mirror_y = mirror_y;
        Ok(())
    }

    /// Tight world-space bounding box `(min_x, min_y, max_x, max_y)` across all placed parts.
    #[must_use]
    pub fn world_bounds(&self) -> Option<(i32, i32, i32, i32)> {
        let mut min_x = i32::MAX;
        let mut min_y = i32::MAX;
        let mut max_x = i32::MIN;
        let mut max_y = i32::MIN;
        let mut any = false;
        for part in self.parts.values() {
            if let Some(corners) = corners_of(part) {
                any = true;
                for (x, y) in corners {
                    min_x = min_x.min(x);
                    min_y = min_y.min(y);
                    max_x = max_x.max(x);
                    max_y = max_y.max(y);
                }
            }
        }
        if any {
            Some((min_x, min_y, max_x, max_y))
        } else {
            None
        }
    }

    #[must_use]
    pub fn selection(&self) -> &Selection {
        &self.selection
    }

    pub fn select(&mut self, selection: Selection) {
        self.selection = selection;
    }

    #[must_use]
    pub fn selection_label(&self) -> String {
        match &self.selection {
            Selection::None => "none".to_owned(),
            Selection::Part(id) => format!("part {id}"),
            Selection::Terminal { part, port } => format!("terminal {part} {port}"),
            Selection::Wire(id) => format!("wire {id}"),
        }
    }

    #[must_use]
    pub fn outline(&self) -> Vec<OutlineEntry> {
        let mut entries = vec![OutlineEntry {
            name: format!("Selection {}", self.selection_label()),
            selected: !matches!(self.selection, Selection::None),
            target: Selection::None,
        }];
        for part in self.parts.values() {
            let mut name = format!("Part {} {}", part.id, part.asset_id);
            if part.asset_id == "led" {
                let state = if part.lit { "lit" } else { "dark" };
                name.push(' ');
                name.push_str(state);
            }
            let target = Selection::Part(part.id.clone());
            entries.push(OutlineEntry {
                name,
                selected: self.selection == target,
                target,
            });
            let mut pins = part.pins.clone();
            pins.sort_by(|left, right| left.port_id.cmp(&right.port_id));
            for pin in pins {
                let target = Selection::Terminal {
                    part: part.id.clone(),
                    port: pin.port_id.clone(),
                };
                entries.push(OutlineEntry {
                    name: format!(
                        "Terminal {} {} {}",
                        part.id,
                        pin.port_id,
                        pin.class.css_class()
                    ),
                    selected: self.selection == target,
                    target,
                });
            }
        }
        for wire in self.wires.values() {
            let target = Selection::Wire(wire.id.clone());
            entries.push(OutlineEntry {
                name: format!("Wire {} {}", wire.id, wire.level.token()),
                selected: self.selection == target,
                target,
            });
        }
        entries
    }

    pub fn select_offset(&mut self, delta: i32) {
        let entries = self.selectable();
        if entries.is_empty() {
            self.selection = Selection::None;
            return;
        }
        let current = entries
            .iter()
            .position(|item| item == &self.selection)
            .unwrap_or(0);
        let len = i32::try_from(entries.len()).unwrap_or(1).max(1);
        let index = (i32::try_from(current).unwrap_or(0) + delta).rem_euclid(len);
        let next = usize::try_from(index).unwrap_or(0);
        if let Some(selection) = entries.get(next) {
            self.selection = selection.clone();
        }
    }

    #[must_use]
    pub fn hit_test(&self, x: i32, y: i32) -> Hit {
        let routed = route::route_all(&self.wire_ends());
        self.hit_test_routed(&routed, x, y)
    }

    /// Hit test against the same paths used for the current paint pass.
    #[must_use]
    pub fn hit_test_routed(&self, routed: &route::Routed, x: i32, y: i32) -> Hit {
        for part in self.parts.values() {
            for pin in &part.pins {
                let Some(at) = self.pin_world(&part.id, &pin.port_id) else {
                    continue;
                };
                if dist2(x, y, at.0, at.1) <= 16 {
                    return Hit::Terminal {
                        part: part.id.clone(),
                        port: pin.port_id.clone(),
                    };
                }
            }
        }
        for (id, points) in &routed.points {
            if near_polyline(x, y, points) {
                return Hit::Wire { id: id.clone() };
            }
        }
        for part in self.parts.values() {
            if point_in_part(part, x, y) {
                return Hit::Part {
                    id: part.id.clone(),
                };
            }
        }
        Hit::Empty
    }

    #[must_use]
    pub fn wire_ends(&self) -> Vec<WireEnd> {
        let mut ends = Vec::new();
        for wire in self.wires.values() {
            let Some(a) = self.pin_world(&wire.a_part, &wire.a_port) else {
                continue;
            };
            let Some(b) = self.pin_world(&wire.b_part, &wire.b_port) else {
                continue;
            };
            ends.push(WireEnd {
                id: wire.id.clone(),
                ax: a.0,
                ay: a.1,
                bx: b.0,
                by: b.1,
            });
        }
        ends
    }

    fn pin(&self, part_id: &str, port: &str) -> Result<&TemplatePin, CanvasError> {
        let part = self
            .parts
            .get(part_id)
            .ok_or_else(|| CanvasError::Missing(part_id.to_owned()))?;
        part.pins
            .iter()
            .find(|pin| pin.port_id == port)
            .ok_or_else(|| CanvasError::Pin {
                asset: part.asset_id.clone(),
                port: port.to_owned(),
            })
    }

    fn selectable(&self) -> Vec<Selection> {
        let mut entries = Vec::new();
        for part in self.parts.values() {
            entries.push(Selection::Part(part.id.clone()));
            let mut ports: Vec<&str> = part.pins.iter().map(|pin| pin.port_id.as_str()).collect();
            ports.sort_unstable();
            for port in ports {
                entries.push(Selection::Terminal {
                    part: part.id.clone(),
                    port: port.to_owned(),
                });
            }
        }
        for wire in self.wires.values() {
            entries.push(Selection::Wire(wire.id.clone()));
        }
        entries
    }
}

fn dist2(x: i32, y: i32, ox: i32, oy: i32) -> i64 {
    let dx = i64::from(x) - i64::from(ox);
    let dy = i64::from(y) - i64::from(oy);
    dx * dx + dy * dy
}

fn near_polyline(x: i32, y: i32, points: &[(i32, i32)]) -> bool {
    let mut previous = None;
    for point in points {
        if let Some(prev) = previous
            && dist_to_seg(x, y, prev, *point) <= 4
        {
            return true;
        }
        previous = Some(*point);
    }
    false
}

fn dist_to_seg(x: i32, y: i32, a: (i32, i32), b: (i32, i32)) -> i32 {
    if a.1 == b.1 {
        let (lo, hi) = if a.0 <= b.0 { (a.0, b.0) } else { (b.0, a.0) };
        if x >= lo && x <= hi {
            (y - a.1).saturating_abs()
        } else {
            i32::MAX / 4
        }
    } else if a.0 == b.0 {
        let (lo, hi) = if a.1 <= b.1 { (a.1, b.1) } else { (b.1, a.1) };
        if y >= lo && y <= hi {
            (x - a.0).saturating_abs()
        } else {
            i32::MAX / 4
        }
    } else {
        i32::MAX / 4
    }
}

fn point_in_part(part: &Part, x: i32, y: i32) -> bool {
    let Some(corners) = corners_of(part) else {
        return false;
    };
    let mut sign = 0_i64;
    for index in 0..4 {
        let Some(a) = corners.get(index).copied() else {
            return false;
        };
        let Some(b) = corners.get((index + 1) % 4).copied() else {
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

fn body_pose(part: &Part) -> geom::BodyPose {
    geom::BodyPose {
        origin_x: part.origin_x,
        origin_y: part.origin_y,
        width: part.width,
        height: part.height,
        rotation_deg: part.rotation_deg,
        mirror_x: part.mirror_x,
        mirror_y: part.mirror_y,
    }
}

pub(crate) fn corners_of(part: &Part) -> Option<[(i32, i32); 4]> {
    let pts = [
        (0, 0),
        (part.width, 0),
        (part.width, part.height),
        (0, part.height),
    ];
    let mut out = [(0, 0); 4];
    for (index, (x, y)) in pts.iter().enumerate() {
        let at = geom::pin_world(
            body_pose(part),
            PlacedPin {
                local_x: *x,
                local_y: *y,
            },
        )?;
        if let Some(slot) = out.get_mut(index) {
            *slot = at;
        }
    }
    Some(out)
}
