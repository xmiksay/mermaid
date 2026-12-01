//! Fitting straight grid-mode connectors onto their shapes: spotting lines
//! that would run together, keeping shifted ends inside their outlines, and
//! telling a detour that hooks back from one that does not.

use super::outline::{center, contains, Rect};
use super::rel_route::Endpoint;

/// How far inside each shape a shifted straight connector's ends must stay.
pub(super) const PARALLEL_INSET: f64 = 8.0;

/// Whether two centre lines run on top of each other: nearly parallel, and
/// each end of one within a few pixels of the other's line.
pub(super) fn collinear(a: [(f64, f64); 2], b: [(f64, f64); 2]) -> bool {
    const NEAR: f64 = 6.0;
    let dist = |p: (f64, f64), [s, e]: [(f64, f64); 2]| {
        let (dx, dy) = (e.0 - s.0, e.1 - s.1);
        let len = dx.hypot(dy).max(1e-9);
        ((p.0 - s.0) * dy - (p.1 - s.1) * dx).abs() / len
    };
    let (da, db) = (
        (a[1].0 - a[0].0, a[1].1 - a[0].1),
        (b[1].0 - b[0].0, b[1].1 - b[0].1),
    );
    let cos = (da.0 * db.0 + da.1 * db.1).abs() / (da.0.hypot(da.1) * db.0.hypot(db.1)).max(1e-9);
    cos > 0.998 && dist(a[0], b) < NEAR && dist(a[1], b) < NEAR
}

/// Whether `p` lies inside `ep`'s drawn outline, `PARALLEL_INSET` clear of
/// its border.
pub(super) fn well_inside(p: (f64, f64), ep: Endpoint) -> bool {
    let d = PARALLEL_INSET;
    [(0.0, 0.0), (d, 0.0), (-d, 0.0), (0.0, d), (0.0, -d)]
        .iter()
        .all(|(dx, dy)| contains(ep.0, ep.1, (p.0 + dx, p.1 + dy)))
}

/// `p`, or the point nearest it on the way to `ep`'s centre that is
/// `well_inside`.
pub(super) fn pull_inside(p: (f64, f64), ep: Endpoint) -> (f64, f64) {
    let c = center(ep.1);
    if well_inside(p, ep) || !well_inside(c, ep) {
        return p;
    }
    let (mut a, mut b) = (c, p);
    for _ in 0..32 {
        let m = ((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0);
        if well_inside(m, ep) {
            a = m;
        } else {
            b = m;
        }
    }
    a
}

/// A centre-to-centre line already placed, with its two shapes.
pub(super) type Drawn = ([(f64, f64); 2], Rect, Rect);

/// Whether `route`'s end `k` (on `shape`) leaves that shape within 8° of an
/// earlier line `o` that also starts or ends on it.
pub(super) fn fans_out(route: [(f64, f64); 2], k: usize, shape: Rect, o: &Drawn) -> bool {
    let outward = |r: [(f64, f64); 2], at: usize| {
        let (a, b) = (r[at], r[1 - at]);
        let len = (b.0 - a.0).hypot(b.1 - a.1).max(1e-9);
        ((b.0 - a.0) / len, (b.1 - a.1) / len)
    };
    let shared = if o.1 == shape {
        0
    } else if o.2 == shape {
        1
    } else {
        return false;
    };
    let (u, v) = (outward(route, k), outward(o.0, shared));
    u.0 * v.0 + u.1 * v.1 > 0.99
}

/// Whether path `p` turns back across the page: a stretch of more than
/// `TURN` one way across, straight after one as long the other way, with
/// nothing between them but a run along the flow (a detour hooking back
/// into its end slot).
pub(super) fn turns_back(p: &[(f64, f64)]) -> bool {
    const TURN: f64 = 20.0;
    let mut runs: Vec<f64> = Vec::new();
    for w in p.windows(2) {
        let d = w[1].0 - w[0].0;
        match runs.last_mut() {
            Some(r) if *r * d >= 0.0 => *r += d,
            _ if d.abs() > 0.5 => runs.push(d),
            _ => {}
        }
    }
    runs.windows(2)
        .any(|r| r[0] * r[1] < 0.0 && r[0].abs() > TURN && r[1].abs() > TURN)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn collinear_lines_are_recognised() {
        let a = [(0.0, 0.0), (100.0, 0.0)];
        assert!(collinear(a, [(0.0, 2.0), (200.0, 3.0)]));
        assert!(
            !collinear(a, [(0.0, 20.0), (100.0, 20.0)]),
            "parallel, apart"
        );
        assert!(!collinear(a, [(0.0, 0.0), (100.0, 50.0)]), "diverging");
    }

    #[test]
    fn a_hook_back_into_the_end_turns_back() {
        let hook = [
            (0.0, 300.0),
            (120.0, 100.0),
            (120.0, 60.0),
            (90.0, 40.0),
            (90.0, 0.0),
        ];
        assert!(turns_back(&hook));
        let onward = [(0.0, 300.0), (120.0, 100.0), (120.0, 60.0), (150.0, 40.0)];
        assert!(!turns_back(&onward));
    }
}
