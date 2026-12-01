//! Weighing one candidate column for a chain: shapes, frames, other
//! routes nearby, and what the move saves against the crossings it adds.

use super::super::super::outline::{Rect, Span};
use super::super::frames::crossings;
use super::super::Pt;
use super::{Way, CLEAR, CROSSING};

/// What one chain's candidates are weighed against: the routes near it
/// (`by`, with every route's `boxes`), the shapes level with it (`lv`), and
/// how often its way as it is crosses those routes.
pub(super) struct Near<'a> {
    pub by: &'a [usize],
    pub boxes: &'a [Option<Box>],
    pub lv: &'a [usize],
    pub before: usize,
}

/// How often path `p` crosses route `o`.
pub(super) fn crossed(p: &[Pt], o: &[Pt]) -> usize {
    o.windows(2)
        .map(|w| {
            p.windows(2)
                .filter(|s| cross(s[0], s[1], w[0], w[1]))
                .count()
        })
        .sum()
}

pub(super) fn fits(
    polys: &[Option<Vec<Pt>>],
    near: &Near,
    way: &Way,
    (leaves, frames): (&[Rect], &[Span]),
) -> bool {
    let (old, new) = (way.path(false), way.path(true));
    let moved = &new[1..new.len() - 1];
    // Consecutive points sit on adjacent layers and `lanes` bends between
    // them only in the gap: a shape is hit on the moved run itself.
    let blocked = near.lv.iter().filter_map(|&v| leaves.get(v)).any(|r| {
        let wide = (
            r.0 - CLEAR,
            r.1 - CLEAR,
            r.2 + 2.0 * CLEAR,
            r.3 + 2.0 * CLEAR,
        );
        moved.iter().any(|&p| inside(p, *r, CLEAR))
            || moved.windows(2).any(|w| crosses_rect(w[0], w[1], wide))
    });
    if blocked {
        return false;
    }
    // Into no frame it was not in, and never onto a frame's side (`CLEAR`
    // off it); out of one it was in only as far as the side count allows.
    let fine = way.chain.iter().zip(moved).all(|(&q, &to)| {
        frames.iter().all(|f| {
            let r = f.to_rect();
            let near = inside(to, r, CLEAR);
            if inside(q, r, 0.0) {
                inside(to, r, -CLEAR) || !near
            } else {
                !near
            }
        })
    });
    if !fine {
        return false;
    }
    let sides = |path: &[Pt]| -> usize {
        path.windows(2)
            .map(|w| {
                frames
                    .iter()
                    .map(|f| crossings(*f, w[0], w[1]).len())
                    .sum::<usize>()
            })
            .sum()
    };
    if sides(&new) > sides(&old) {
        return false;
    }
    // Only the near routes whose box meets the way moved.
    let span = bounds(&new);
    let apart = way.apart;
    let others = near
        .by
        .iter()
        .filter(|&&j| {
            near.boxes.get(j).copied().flatten().is_some_and(|b| {
                b.0 < span.2 + apart && b.2 > span.0 - apart && b.1 < span.3 && b.3 > span.1
            })
        })
        .filter_map(|&j| polys.get(j)?.as_ref());
    let mut after = 0;
    for o in others {
        let beside = new.windows(2).any(|s| {
            o.windows(2)
                .any(|w| alongside((s[0], s[1]), (w[0], w[1]), apart))
        });
        if beside {
            return false;
        }
        after += crossed(&new, o);
    }
    let before = near.before;
    // A crossing is worth `CROSSING` of running across and back.
    let across = |path: &[Pt]| {
        path.windows(2)
            .map(|w| (w[1].0 - w[0].0).abs())
            .sum::<f64>()
    };
    after as f64 * CROSSING + across(&new) <= before as f64 * CROSSING + across(&old)
}

/// Whether two mostly upright segments run side by side within `apart`
/// for more than `CLEAR` down the page.
pub(super) fn alongside(s: (Pt, Pt), w: (Pt, Pt), apart: f64) -> bool {
    let upright = |(a, b): (Pt, Pt)| (b.0 - a.0).abs() * 4.0 <= (b.1 - a.1).abs();
    let x = |(a, b): (Pt, Pt)| (a.0 + b.0) / 2.0;
    let lo = |(a, b): (Pt, Pt)| a.1.min(b.1);
    let hi = |(a, b): (Pt, Pt)| a.1.max(b.1);
    let overlap = hi(s).min(hi(w)) - lo(s).max(lo(w));
    upright(s) && upright(w) && (x(s) - x(w)).abs() < apart && overlap > CLEAR
}

/// A route's extent: `(x0, y0, x1, y1)`.
pub(super) type Box = (f64, f64, f64, f64);

pub(super) fn bounds(p: &[Pt]) -> Box {
    p.iter().fold(
        (
            f64::INFINITY,
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::NEG_INFINITY,
        ),
        |b, p| (b.0.min(p.0), b.1.min(p.1), b.2.max(p.0), b.3.max(p.1)),
    )
}

pub(super) fn inside(p: Pt, r: Rect, m: f64) -> bool {
    p.0 > r.0 - m && p.0 < r.0 + r.2 + m && p.1 > r.1 - m && p.1 < r.1 + r.3 + m
}

/// Whether segment `a`–`b` passes through the inside of `r`.
pub(super) fn crosses_rect(a: Pt, b: Pt, r: Rect) -> bool {
    const STEPS: usize = 16;
    (1..STEPS).any(|s| {
        let t = s as f64 / STEPS as f64;
        inside((a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t), r, 0.0)
    })
}

/// Whether segments `a`–`b` and `c`–`d` cross properly (not at an end).
pub(super) fn cross(a: Pt, b: Pt, c: Pt, d: Pt) -> bool {
    let side = |p: Pt, q: Pt, r: Pt| (q.0 - p.0) * (r.1 - p.1) - (q.1 - p.1) * (r.0 - p.0);
    let (d1, d2) = (side(c, d, a), side(c, d, b));
    let (d3, d4) = (side(a, b, c), side(a, b, d));
    d1 * d2 < 0.0 && d3 * d4 < 0.0
}
