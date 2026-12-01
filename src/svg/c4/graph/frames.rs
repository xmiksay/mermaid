//! Boundary frames in graph mode: each boundary as a layout cluster, the
//! ends of relations to a boundary cut at its frame and spread along its
//! sides, and every route kept off the header text.

use crate::parse::C4Element;
use crate::sugiyama::Cluster;

use super::super::super::frame_space::{self, End};
use super::super::super::graph_edges::cut_at_box;
use super::super::outline::Span;
use super::super::{header_min_w, BOUNDARY_HDR, BOUNDARY_MIN_W, BOUNDARY_PAD};
use super::{Dir, Pt};

/// Room under a boundary's header band: the corridor a route passing the
/// header text turns in (`pass_header`).
pub(super) const HEADER_ROUTE_ROOM: f64 = 48.0;
/// Room right of the header text for routes passing it.
const HEADER_PASS_ROOM: f64 = 24.0;
/// Least distance between two routes crossing one frame edge.
pub(super) const EDGE_GAP: f64 = 12.0;

/// Boundary `b` as a layout cluster: padded like a grid-mode boundary, the
/// header band (plus `HEADER_ROUTE_ROOM`) on the screen-space top, `extra`
/// more at the bottom (`enclosure_room`), `room` either side for its loops
/// (`loop_room`), and at least as wide as its header text plus room to
/// pass it.
pub(super) fn cluster(
    b: &C4Element,
    dir: Dir,
    font_size: f64,
    (extra, room): (f64, f64),
) -> Cluster {
    let (top, bottom) = (
        BOUNDARY_PAD + BOUNDARY_HDR + HEADER_ROUTE_ROOM,
        BOUNDARY_PAD + extra,
    );
    let side = BOUNDARY_PAD + room;
    // Screen [top, bottom, left, right] into layout space.
    let pad = if dir.lr {
        [side, side, top, bottom]
    } else {
        [top, bottom, side, side]
    };
    let min = (
        BOUNDARY_MIN_W.max(header_min_w(b, font_size) + HEADER_PASS_ROOM),
        BOUNDARY_HDR + HEADER_ROUTE_ROOM + 2.0 * BOUNDARY_PAD,
    );
    Cluster {
        pad,
        min: dir.swap(min),
        ..Cluster::default()
    }
}

/// Which side of `f` (0 top, 1 bottom, 2 left, 3 right) `p` lies on.
fn side_of(f: Span, p: Pt) -> Option<usize> {
    [p.1 - f.y0, p.1 - f.y1, p.0 - f.x0, p.0 - f.x1]
        .iter()
        .position(|d| d.abs() < 0.5)
}

/// The route laid out to a member standing in for a boundary, cut where it
/// reaches the frame `f` (its end, or its start when `!at_end`).
pub(super) fn cut(route: &[Pt], f: Span, at_end: bool) -> Option<Vec<Pt>> {
    cut_at_box(route, [f.x0, f.y0, f.x1, f.y1], at_end)
}

/// Spread the ends cut at one frame along its sides (`frame_space`), in
/// the order their lines come from and off the header's stretch (`hole`:
/// side and range). `ends` are `(route, at_end)`; each end's straight run
/// moves with it, the route's other end only where `may_move` lets it.
pub(super) fn spread(
    routes: &mut [Option<Vec<Pt>>],
    f: Span,
    ends: &[(usize, bool)],
    hole: Option<(usize, (f64, f64))>,
    may_move: &dyn Fn(usize, bool, Pt) -> bool,
) {
    let mut found: Vec<(usize, bool, End)> = Vec::new();
    for &(i, at_end) in ends {
        let Some(r) = routes.get(i).and_then(Option::as_ref) else {
            continue;
        };
        let walk: Vec<Pt> = if at_end {
            r.iter().rev().copied().collect()
        } else {
            r.clone()
        };
        let Some(&p) = walk.first() else { continue };
        let Some(side) = side_of(f, p) else { continue };
        let along = |q: Pt| if side < 2 { q.0 } else { q.1 };
        let came = walk
            .iter()
            .map(|&q| along(q))
            .find(|c| (c - along(p)).abs() > 0.5)
            .unwrap_or(along(p));
        found.push((
            i,
            at_end,
            End {
                side,
                at: along(p),
                came,
            },
        ));
    }
    let list: Vec<End> = found.iter().map(|e| e.2).collect();
    let b = [f.x0, f.y0, f.x1, f.y1];
    let own: Vec<usize> = ends.iter().map(|e| e.0).collect();
    let others: Vec<(usize, f64)> = routes
        .iter()
        .enumerate()
        .filter(|(n, _)| !own.contains(n))
        .filter_map(|(_, r)| r.as_ref())
        .flat_map(|r| r.windows(2).flat_map(|w| crossings(f, w[0], w[1])))
        .collect();
    let mut placed = frame_space::settle(b, &list, hole);
    clear_of(&mut placed, &others, f);
    for ((i, at_end, was), (side, at)) in found.into_iter().zip(placed) {
        let Some(r) = routes.get_mut(i).and_then(Option::as_mut) else {
            continue;
        };
        if at_end {
            r.reverse();
        }
        if side == was.side {
            // The run moves whole, but the route's other end (straight
            // throughout) only where it stays on its outline (`may_move`).
            let n = r.len();
            for (k, q) in r.iter_mut().enumerate() {
                let to = if side < 2 { (at, q.1) } else { (q.0, at) };
                if k + 1 == n && !may_move(i, !at_end, to) {
                    break;
                }
                let v = if side < 2 { &mut q.0 } else { &mut q.1 };
                if (*v - was.at).abs() >= 0.5 {
                    break;
                }
                *v = at;
            }
        } else if let Some(q) = r.first_mut() {
            *q = frame_space::point(b, side, at);
        }
        if at_end {
            r.reverse();
        }
    }
}

/// Where segment `a`–`b` crosses each side of `f`, as `(side, spot)`.
pub(super) fn crossings(f: Span, a: Pt, b: Pt) -> Vec<(usize, f64)> {
    let mut out = Vec::new();
    for (side, at) in [(0, f.y0), (1, f.y1), (2, f.x0), (3, f.x1)] {
        let (u, v, lo, hi) = if side < 2 {
            ((a.1, a.0), (b.1, b.0), f.x0, f.x1)
        } else {
            (a, b, f.y0, f.y1)
        };
        // `u.0`, `v.0` across the side, `u.1`, `v.1` along it.
        if (u.0 - at) * (v.0 - at) > 0.0 || (v.0 - u.0).abs() < 1e-9 {
            continue;
        }
        let along = u.1 + (at - u.0) / (v.0 - u.0) * (v.1 - u.1);
        if along >= lo && along <= hi {
            out.push((side, along));
        }
    }
    out
}

/// Slide each settled end (`(side, spot)`) clear of every other route's
/// crossing of that side (`others`) — keeping clear of the other ends too —
/// to the nearest spot along the side that is, if there is one.
fn clear_of(placed: &mut [(usize, f64)], others: &[(usize, f64)], f: Span) {
    for k in 0..placed.len() {
        let (side, at) = placed[k];
        let near = |x: f64, gap: f64| {
            others
                .iter()
                .any(|&(s, o)| s == side && (o - x).abs() < gap)
        };
        if !near(at, frame_space::FRAME_END_GAP) {
            continue;
        }
        let (lo, hi) = if side < 2 { (f.x0, f.x1) } else { (f.y0, f.y1) };
        let (lo, hi) = (
            lo + frame_space::FRAME_CORNER,
            hi - frame_space::FRAME_CORNER,
        );
        let taken: Vec<f64> = (0..placed.len())
            .filter(|&j| j != k && placed[j].0 == side)
            .map(|j| placed[j].1)
            .collect();
        let free = |x: f64| {
            x >= lo
                && x <= hi
                && !near(x, frame_space::FRAME_END_GAP)
                && taken.iter().all(|t| (t - x).abs() >= EDGE_GAP)
        };
        let spot = (1..400)
            .flat_map(|j| [at + j as f64, at - j as f64])
            .find(|&x| free(x));
        if let Some(x) = spot {
            placed[k].1 = x;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_end_keeps_off_another_routes_crossing() {
        let f = Span::new(0.0, 100.0, 300.0, 300.0);
        let mut routes = vec![
            Some(vec![(150.0, 0.0), (150.0, 100.0)]),
            Some(vec![(150.0, 0.0), (150.0, 200.0)]),
        ];
        spread(&mut routes, f, &[(0, true)], None, &|_, _, _| false);
        let end = routes[0].as_ref().and_then(|r| r.last().copied());
        assert!(end.is_some_and(|p| (p.0 - 150.0).abs() >= 20.0), "{end:?}");
    }

    #[test]
    fn spread_moves_a_crowded_end_with_its_run() {
        let f = Span::new(0.0, 100.0, 300.0, 300.0);
        let into =
            |x: f64, from: f64| vec![(from, 0.0), (from, 60.0), (x, 80.0), (x, 80.0), (x, 100.0)];
        let mut routes = vec![Some(into(150.0, 0.0)), Some(into(150.0, 300.0))];
        spread(&mut routes, f, &[(0, true), (1, true)], None, &|_, _, _| {
            false
        });
        let (a, b) = (
            routes[0].as_ref().expect("a"),
            routes[1].as_ref().expect("b"),
        );
        assert!(a[4].0 + 19.0 < b[4].0, "{a:?} {b:?}");
        assert!(a[2].0 == a[4].0 && a[3].0 == a[4].0, "the run moved whole");
        assert_eq!(a[0], (0.0, 0.0));
    }

    #[test]
    fn spread_keeps_a_straight_routes_other_end() {
        // Two routes straight from shapes above into the frame's top at 150:
        // spread apart, each keeps its start where it was.
        let f = Span::new(0.0, 100.0, 300.0, 300.0);
        let straight = || vec![(150.0, 0.0), (150.0, 50.0), (150.0, 100.0)];
        let mut routes = vec![Some(straight()), Some(straight())];
        spread(&mut routes, f, &[(0, true), (1, true)], None, &|_, _, _| {
            false
        });
        for r in routes.iter().flatten() {
            assert_eq!(r[0], (150.0, 0.0), "{r:?}");
        }
    }
}
