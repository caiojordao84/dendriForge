//! Batched orthogonal router. Paths are axis-aligned. Parallel runs take distinct
//! tracks. Junctions and jump points are markers; they are not curved wires.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Bound::Excluded;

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

/// Retain routed paths while world-space terminal positions are unchanged.
#[derive(Debug, Default)]
pub struct RouteCache {
    ends: Vec<WireEnd>,
    routed: Option<Routed>,
}

impl RouteCache {
    pub fn resolve(&mut self, scene: &crate::Scene) -> &Routed {
        let ends = scene.wire_ends();
        if self.ends != ends {
            self.ends = ends;
            self.routed = None;
        }
        self.routed.get_or_insert_with(|| route_all(&self.ends))
    }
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
    let mut horizontal = BTreeMap::<i32, Vec<(&str, Seg)>>::new();
    let mut vertical = BTreeMap::<i32, Vec<(&str, Seg)>>::new();
    let mut ends = BTreeMap::<(i32, i32), usize>::new();
    for (id, segment) in segments {
        let axis = if segment.y0 == segment.y1 {
            horizontal.entry(segment.y0)
        } else {
            vertical.entry(segment.x0)
        };
        axis.or_default().push((id, segment));
        *ends.entry((segment.x0, segment.y0)).or_default() += 1;
        *ends.entry((segment.x1, segment.y1)).or_default() += 1;
    }
    Routed {
        jumps: jumps_of(&horizontal, &vertical),
        junctions: junctions_of(ends, &horizontal, &vertical),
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

fn segments_of(points: &BTreeMap<String, Vec<(i32, i32)>>) -> Vec<(&str, Seg)> {
    let mut out = Vec::new();
    for (id, poly) in points {
        let mut previous = None;
        for point in poly {
            if let Some((x0, y0)) = previous
                && (x0 != point.0 || y0 != point.1)
            {
                out.push((
                    id.as_str(),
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

type SegmentsByAxis<'a> = BTreeMap<i32, Vec<(&'a str, Seg)>>;

fn jumps_of(horizontal: &SegmentsByAxis<'_>, vertical: &SegmentsByAxis<'_>) -> Vec<(i32, i32)> {
    let mut jumps = BTreeSet::new();
    for (&y, segments) in horizontal {
        for &(id, segment) in segments {
            let (left, right) = ordered(segment.x0, segment.x1);
            for (&x, crossing) in vertical.range((Excluded(left), Excluded(right))) {
                if crossing
                    .iter()
                    .any(|&(other_id, other)| other_id != id && interior(other, (x, y)))
                {
                    jumps.insert((x, y));
                }
            }
        }
    }
    jumps.into_iter().collect()
}

fn ordered(a: i32, b: i32) -> (i32, i32) {
    if a <= b { (a, b) } else { (b, a) }
}

fn junctions_of(
    ends: BTreeMap<(i32, i32), usize>,
    horizontal: &SegmentsByAxis<'_>,
    vertical: &SegmentsByAxis<'_>,
) -> Vec<(i32, i32)> {
    ends.into_iter()
        .filter_map(|(point, count)| {
            let (x, y) = point;
            (count >= 3
                || horizontal
                    .get(&y)
                    .into_iter()
                    .chain(vertical.get(&x))
                    .flatten()
                    .any(|&(_, segment)| interior(segment, point)))
            .then_some(point)
        })
        .collect()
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
