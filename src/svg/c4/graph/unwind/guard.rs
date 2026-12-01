//! The last word on a moved route, in its final screen shape: it must keep
//! `EDGE_GAP` off every shape but its own two ends, and out of every frame
//! holding neither end, and off every other route.

use super::super::super::super::label_layout::segment_rect_overlap;
use super::super::super::outline::Rect;
use super::super::frames::EDGE_GAP;
use std::collections::HashMap;

use super::super::Pt;
use super::fits::{bounds, Box};

/// A route's straight stretch, by route.
type Stretch = (usize, (Pt, Pt));

/// Grid cell size of the shared-run index.
const CELL: f64 = 64.0;

/// Which of the `moved` routes (screen space; `lr`: the flow runs across
/// the page) come within `EDGE_GAP` of a
/// shape (`shapes`) other than their own ends (`ends[i]`) — run into it or
/// along it — run inside a frame (`frames`) holding neither of their
/// ends, or run on top of another route. Those are laid out again unmoved (`Lay::place`).
pub(in super::super) fn hugging(
    routes: &[Option<Vec<Pt>>],
    (shapes, frames): (&[Rect], &[Rect]),
    ends: &[[Option<Rect>; 2]],
    (moved, lr): (&[bool], bool),
) -> Vec<bool> {
    // A stretch down the flow: what `unwind` moves (tracks across it are
    // `tracks`' own business).
    let flowing = |a: Pt, b: Pt| {
        let (along, across) = if lr {
            (b.0 - a.0, b.1 - a.1)
        } else {
            (b.1 - a.1, b.0 - a.0)
        };
        along.abs() > 4.0 * across.abs()
    };
    let wide = |s: &Rect| {
        (
            s.0 - EDGE_GAP,
            s.1 - EDGE_GAP,
            s.2 + 2.0 * EDGE_GAP,
            s.3 + 2.0 * EDGE_GAP,
        )
    };
    let boxes: Vec<Option<Box>> = routes.iter().map(|r| r.as_deref().map(bounds)).collect();
    // Every stretch down the flow, by grid cell, for the shared-run test.
    let mut grid: HashMap<(i64, i64), Vec<Stretch>> = HashMap::new();
    if moved.contains(&true) {
        for (j, r) in routes.iter().enumerate() {
            for w in r.iter().flat_map(|r| r.windows(2)) {
                if flowing(w[0], w[1]) {
                    for c in cells((w[0], w[1]), 2.0) {
                        grid.entry(c).or_default().push((j, (w[0], w[1])));
                    }
                }
            }
        }
    }
    routes
        .iter()
        .enumerate()
        .map(|(i, r)| {
            let (Some(r), true) = (r, moved.get(i).copied().unwrap_or(false)) else {
                return false;
            };
            let own = ends.get(i).copied().unwrap_or([None; 2]);
            let reach = boxes.get(i).copied().flatten();
            // `rect`'s box, for the cheap test first.
            let span = |r: Rect| Some((r.0, r.1, r.0 + r.2, r.1 + r.3));
            let hits = |rect: Rect, more: f64| {
                meets(span(rect), reach, 0.0)
                    && r.windows(2).any(|w| {
                        meets(span(rect), Some(bounds(&[w[0], w[1]])), 0.0)
                            && segment_rect_overlap(w[0], w[1], rect) > more
                    })
            };
            let near_shape = shapes
                .iter()
                .filter(|s| !own.contains(&Some(**s)))
                .any(|s| hits(wide(s), 0.0));
            // A frame holds an end that lies in it or on it.
            let holds = |f: &Rect, p: Option<&Pt>| {
                p.is_some_and(|p| {
                    p.0 >= f.0 - 1.0
                        && p.0 <= f.0 + f.2 + 1.0
                        && p.1 >= f.1 - 1.0
                        && p.1 <= f.1 + f.3 + 1.0
                })
            };
            let inner = |f: &Rect| (f.0 + 1.0, f.1 + 1.0, f.2 - 2.0, f.3 - 2.0);
            let in_foreign = frames
                .iter()
                .filter(|f| !holds(f, r.first()) && !holds(f, r.last()))
                .any(|f| hits(inner(f), 1.0));
            let runs: Vec<(Pt, Pt)> = r
                .windows(2)
                .filter(|s| flowing(s[0], s[1]))
                .map(|s| (s[0], s[1]))
                .collect();
            let shared = runs.iter().any(|&s| {
                cells(s, 2.0).any(|c| {
                    grid.get(&c)
                        .is_some_and(|list| list.iter().any(|&(j, w)| j != i && together(s, w)))
                })
            });
            near_shape || in_foreign || shared
        })
        .collect()
}

/// The grid cells (`CELL` square) segment `s` comes within `m` of.
fn cells(s: (Pt, Pt), m: f64) -> impl Iterator<Item = (i64, i64)> {
    let b = bounds(&[s.0, s.1]);
    let at = |v: f64| (v / CELL).floor() as i64;
    let (x0, x1, y0, y1) = (at(b.0 - m), at(b.2 + m), at(b.1 - m), at(b.3 + m));
    (x0..=x1).flat_map(move |x| (y0..=y1).map(move |y| (x, y)))
}

/// Whether two extents come within `m` of each other.
fn meets(a: Option<Box>, b: Option<Box>, m: f64) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => a.0 <= b.2 + m && b.0 <= a.2 + m && a.1 <= b.3 + m && b.1 <= a.3 + m,
        _ => false,
    }
}

/// Whether two straight stretches run on top of each other: the same way,
/// within 2px, side by side for more than 4px.
fn together(s: (Pt, Pt), w: (Pt, Pt)) -> bool {
    let (d, e) = (
        (s.1 .0 - s.0 .0, s.1 .1 - s.0 .1),
        (w.1 .0 - w.0 .0, w.1 .1 - w.0 .1),
    );
    let (ls, lw) = (d.0.hypot(d.1), e.0.hypot(e.1));
    // The same way, not merely parallel (`lines::check_no_shared_stretch`).
    if ls < 4.0 || lw < 4.0 || d.0 * e.0 + d.1 * e.1 < 0.996 * ls * lw {
        return false;
    }
    let u = (d.0 / ls, d.1 / ls);
    // Off the line of `s`, and along it.
    let off = |p: Pt| ((p.0 - s.0 .0) * u.1 - (p.1 - s.0 .1) * u.0).abs();
    let along = |p: Pt| (p.0 - s.0 .0) * u.0 + (p.1 - s.0 .1) * u.1;
    let (a, b) = (along(w.0), along(w.1));
    let overlap = a.max(b).min(ls) - a.min(b).max(0.0);
    off(w.0) < 2.0 && off(w.1) < 2.0 && overlap > 4.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_moved_route_along_a_shape_is_caught_its_own_ends_are_not() {
        let shape = (100.0, 100.0, 200.0, 80.0);
        let along = vec![(50.0, 190.0), (350.0, 190.0)];
        let into = vec![(200.0, 0.0), (200.0, 100.0)];
        let apart = vec![(260.0, 0.0), (260.0, 100.0)];
        let routes = vec![Some(along), Some(into), Some(apart)];
        let ends = [[None; 2], [None, Some(shape)], [None; 2]];
        let out = hugging(
            &routes,
            (&[shape], &[]),
            &ends,
            (&[true, true, false], false),
        );
        assert_eq!(out, [true, false, false]);
    }

    #[test]
    fn a_moved_route_through_a_foreign_frame_is_caught() {
        let frame = (100.0, 100.0, 200.0, 200.0);
        let through = vec![(200.0, 0.0), (200.0, 400.0)];
        let into = vec![(150.0, 0.0), (150.0, 150.0)];
        let routes = [Some(through), Some(into)];
        let out = hugging(
            &routes,
            (&[], &[frame]),
            &[[None; 2]; 2],
            (&[true, true], false),
        );
        assert_eq!(out, [true, false]);
    }

    #[test]
    fn a_moved_route_on_top_of_another_is_caught() {
        let a = vec![(0.0, 0.0), (0.0, 100.0)];
        let b = vec![(1.0, 50.0), (1.0, 200.0)];
        let c = vec![(40.0, 0.0), (40.0, 100.0)];
        let routes = [Some(a), Some(b), Some(c)];
        let out = hugging(
            &routes,
            (&[], &[]),
            &[[None; 2]; 3],
            (&[true, false, true], false),
        );
        assert_eq!(out, [true, false, false]);
    }
}
