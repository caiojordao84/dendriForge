//! Batched orthogonal router. Paths are axis-aligned. Parallel runs take distinct
//! tracks. Junctions and jump points are markers; they are not curved wires.

use std::collections::BTreeMap;

/// Track pitch. Parallel vertical runs are this many pixels apart.
pub const TRACK_PX: i32 = 8;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WireEnd {
    pub id: String,
    pub ax: i32,
    pub ay: i32,
    pub bx: i32,
    pub by: i32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Routed {
    pub points: BTreeMap<String, Vec<(i32, i32)>>,
    pub jumps: Vec<(i32, i32)>,
    pub junctions: Vec<(i32, i32)>,
}

#[derive(Clone, Copy)]
struct Seg {
    x0: i32,
    y0: i32,
    x1: i32,
    y1: i32,
}

#[must_use]
pub fn route_all(wires: &[WireEnd]) -> Routed {
    let mut ordered: Vec<&WireEnd> = wires.iter().collect();
    ordered.sort_by(|left, right| left.id.cmp(&right.id));
    let mut points = BTreeMap::new();
    for (index, wire) in ordered.iter().enumerate() {
        let track = i32::try_from(index).unwrap_or(i32::MAX / TRACK_PX.max(1));
        let mut poly = polyline((wire.ax, wire.ay), (wire.bx, wire.by), track);
        poly.dedup();
        points.insert(wire.id.clone(), poly);
    }
    let segments = segments_of(&points);
    Routed {
        jumps: jumps_of(&segments),
        junctions: junctions_of(&segments),
        points,
    }
}

fn polyline(a: (i32, i32), b: (i32, i32), track: i32) -> Vec<(i32, i32)> {
    if a.0 == b.0 || a.1 == b.1 {
        return vec![a, b];
    }
    let x = channel(a.0, b.0, track);
    vec![a, (x, a.1), (x, b.1), b]
}

fn channel(a: i32, b: i32, track: i32) -> i32 {
    let mid = a.saturating_add(b.saturating_sub(a) / 2);
    let shifted = mid.saturating_add(track.saturating_mul(TRACK_PX));
    let (lo, hi) = if a <= b { (a, b) } else { (b, a) };
    if hi.saturating_sub(lo) <= TRACK_PX {
        mid
    } else {
        shifted.clamp(lo.saturating_add(1), hi.saturating_sub(1))
    }
}

fn segments_of(points: &BTreeMap<String, Vec<(i32, i32)>>) -> Vec<(String, Seg)> {
    let mut out = Vec::new();
    for (id, poly) in points {
        let mut previous = None;
        for point in poly {
            if let Some((x0, y0)) = previous
                && (x0 != point.0 || y0 != point.1)
            {
                out.push((
                    id.clone(),
                    Seg {
                        x0,
                        y0,
                        x1: point.0,
                        y1: point.1,
                    },
                ));
            }
            previous = Some(*point);
        }
    }
    out
}

fn jumps_of(segments: &[(String, Seg)]) -> Vec<(i32, i32)> {
    let mut jumps = Vec::new();
    for (index, (id, seg)) in segments.iter().enumerate() {
        let horizontal = seg.y0 == seg.y1;
        let vertical = seg.x0 == seg.x1;
        if !horizontal && !vertical {
            continue;
        }
        let rest = segments.iter().skip(index.saturating_add(1));
        for (other_id, other) in rest {
            if id == other_id {
                continue;
            }
            if let Some(at) = crossing(*seg, *other) {
                jumps.push(at);
            }
        }
    }
    jumps.sort_unstable();
    jumps.dedup();
    jumps
}

fn crossing(a: Seg, b: Seg) -> Option<(i32, i32)> {
    let a_h = a.y0 == a.y1;
    let a_v = a.x0 == a.x1;
    let b_h = b.y0 == b.y1;
    let b_v = b.x0 == b.x1;
    if a_h && b_v {
        interior_cross(a, b)
    } else if a_v && b_h {
        interior_cross(b, a)
    } else {
        None
    }
}

fn interior_cross(horizontal: Seg, vertical: Seg) -> Option<(i32, i32)> {
    let x = vertical.x0;
    let y = horizontal.y0;
    let (hx0, hx1) = ordered(horizontal.x0, horizontal.x1);
    let (vy0, vy1) = ordered(vertical.y0, vertical.y1);
    if x > hx0 && x < hx1 && y > vy0 && y < vy1 {
        Some((x, y))
    } else {
        None
    }
}

fn ordered(a: i32, b: i32) -> (i32, i32) {
    if a <= b { (a, b) } else { (b, a) }
}

fn junctions_of(segments: &[(String, Seg)]) -> Vec<(i32, i32)> {
    let mut candidates = Vec::new();
    for (_, seg) in segments {
        candidates.push((seg.x0, seg.y0));
        candidates.push((seg.x1, seg.y1));
    }
    candidates.sort_unstable();
    candidates.dedup();
    let mut junctions = Vec::new();
    for point in candidates {
        let mut ends = 0;
        let mut interiors = 0;
        for (_, seg) in segments {
            if is_endpoint(*seg, point) {
                ends += 1;
            } else if interior(*seg, point) {
                interiors += 1;
            }
        }
        if ends >= 3 || (ends >= 1 && interiors >= 1) {
            junctions.push(point);
        }
    }
    junctions
}

fn is_endpoint(seg: Seg, point: (i32, i32)) -> bool {
    (seg.x0, seg.y0) == point || (seg.x1, seg.y1) == point
}

fn interior(seg: Seg, point: (i32, i32)) -> bool {
    if seg.y0 == seg.y1 && point.1 == seg.y0 {
        let (lo, hi) = ordered(seg.x0, seg.x1);
        point.0 > lo && point.0 < hi
    } else if seg.x0 == seg.x1 && point.0 == seg.x0 {
        let (lo, hi) = ordered(seg.y0, seg.y1);
        point.1 > lo && point.1 < hi
    } else {
        false
    }
}

#[must_use]
pub(crate) fn orthogonal(points: &[(i32, i32)]) -> bool {
    let mut previous: Option<(i32, i32)> = None;
    for point in points {
        if let Some(prev) = previous
            && prev.0 != point.0
            && prev.1 != point.1
        {
            return false;
        }
        previous = Some(*point);
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wire(id: &str, a: (i32, i32), b: (i32, i32)) -> WireEnd {
        WireEnd {
            id: id.to_owned(),
            ax: a.0,
            ay: a.1,
            bx: b.0,
            by: b.1,
        }
    }

    #[test]
    fn one_wire_is_the_midpoint_manhattan_path() {
        let routed = route_all(&[wire("w", (96, 48), (216, 144))]);
        let points = routed.points.get("w").expect("w");
        assert_eq!(
            points.as_slice(),
            &[(96, 48), (156, 48), (156, 144), (216, 144)]
        );
        assert!(orthogonal(points));
        assert!(routed.jumps.is_empty());
        assert!(routed.junctions.is_empty());
    }

    #[test]
    fn parallel_wires_take_distinct_tracks() {
        let routed = route_all(&[wire("a", (0, 0), (200, 80)), wire("b", (0, 16), (200, 96))]);
        let a = routed.points.get("a").expect("a");
        let b = routed.points.get("b").expect("b");
        assert_ne!(a.get(1).expect("a bend").0, b.get(1).expect("b bend").0);
        assert!(orthogonal(a) && orthogonal(b));
    }

    #[test]
    fn crossings_are_jumps_and_three_ends_are_junctions() {
        let crossing = route_all(&[
            wire("h", (0, 0), (200, 0)),
            wire("v", (100, -80), (100, 80)),
        ]);
        assert_eq!(crossing.jumps, vec![(100, 0)]);
        assert!(crossing.junctions.is_empty());

        let joined = route_all(&[
            wire("e", (0, 0), (48, 0)),
            wire("n", (0, 0), (0, 48)),
            wire("w", (0, 0), (-48, 0)),
        ]);
        assert_eq!(joined.junctions, vec![(0, 0)]);
        assert!(joined.jumps.is_empty());
    }
}
