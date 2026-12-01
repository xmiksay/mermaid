//! Taking the overshoot out of laid-out routes: a dummy the layout left
//! outside the columns on either side of it (past a shape both ends sit
//! clear of, say) is pulled back between them when nothing is in the way,
//! so the route never runs out and back again (#400).

use super::super::outline::{Rect, Span};
use super::ends::{END_INSET, MAX_END_SPREAD};
use super::frames::crossings;
use super::Pt;

/// How far a moved point keeps from a shape and from another route's point
/// on the same layer.
const CLEAR: f64 = 12.0;
/// How much running across (out and back) one crossing of another route is
/// worth saving.
const CROSSING: f64 = 150.0;
/// Columns tried between the two neighbours: `TRIES` this far apart, then
/// `TRIES` more over the rest of the way.
const STEP: f64 = 4.0;
/// How far out past its neighbours a chain may go and be left: no further
/// than `lines::backtrack` lets a route turn back.
const OVERSHOOT: f64 = 20.0;
/// Candidate columns weighed per route, at most, over one `unwind`.
const BUDGET: usize = 8;
const TRIES: usize = 16;

/// Pull every chain of interior points in one column of every route
/// (`polys`, layout space, layers down the page) that lies outside the
/// columns of the points either side of it (anywhere along its face, for
/// the route's own end on a shape, while `faces`: before the ends have
/// their spots) back between them (as near the nearer as it can), when that enters no shape (`leaves`,
/// except the route's own ends: `own[i]`), enters no frame it was not in,
/// crosses no more frame sides (`frames`), keeps `CLEAR` of every other
/// route on its way (`MAX_END_SPREAD` before the ends have their spots, which
/// may move it that far), and saves more running across than the other
/// routes it newly crosses are worth (`CROSSING` each).
pub(super) fn unwind(
    polys: &mut [Option<Vec<Pt>>],
    own: &[[Option<usize>; 2]],
    leaves: &[Rect],
    frames: &[Span],
    faces: bool,
) {
    // Bounded work on the biggest diagrams: so many candidates per route.
    let mut budget = BUDGET * polys.len();
    for _ in 0..3 {
        let mut moved = false;
        let mut boxes: Vec<Option<Box>> = polys.iter().map(|p| p.as_deref().map(bounds)).collect();
        for i in 0..polys.len() {
            let mut k = 1;
            while let Some(line) = polys[i].as_ref().filter(|l| k + 1 < l.len()) {
                // The chain of points from `k` on in one column.
                let x = line[k].0;
                let mut e = k;
                while e + 2 < line.len() && (line[e + 1].0 - x).abs() < 0.5 {
                    e += 1;
                }
                let (a, b) = (line[k - 1], line[e + 1]);
                // An end on a shape can sit anywhere along its face.
                let mine = own.get(i).copied().unwrap_or([None; 2]);
                let reach = |p: Pt, end: Option<usize>| {
                    end.and_then(|v| leaves.get(v))
                        .map_or((p.0, p.0), |r| (r.0 + END_INSET, r.0 + r.2 - END_INSET))
                };
                let ra = reach(a, mine[0].filter(|_| faces && k == 1));
                let rb = reach(b, mine[1].filter(|_| faces && e + 2 == line.len()));
                let (lo, hi) = (ra.0.min(rb.0), ra.1.max(rb.1));
                let chain = line[k..=e].to_vec();
                k = e + 1;
                // Out by no more than a turn the eye reads as one: left be.
                if x >= lo - OVERSHOOT && x <= hi + OVERSHOOT {
                    continue;
                }
                if budget == 0 {
                    return;
                }
                // Between the two points first, the nearer column first and
                // on across; then out along a face, nearest them first (an
                // end at a face's very edge may not get that spot).
                let (cl, ch) = (a.0.min(b.0), a.0.max(b.0));
                let (near, far, edge) = if x > hi { (ch, cl, hi) } else { (cl, ch, lo) };
                // `STEP` apart for the first `TRIES`, then `TRIES` more
                // spread evenly over the rest of a wide way.
                let walk = |from: f64, to: f64| {
                    let dir = if to > from { 1.0 } else { -1.0 };
                    let n = ((to - from).abs() / STEP).floor() as usize;
                    let fine = n.min(TRIES);
                    let rest = (to - from).abs() - fine as f64 * STEP;
                    let coarse = if n > fine { TRIES } else { 0 };
                    let wide = rest / TRIES.max(1) as f64;
                    (0..=fine).map(move |k| from + dir * k as f64 * STEP).chain(
                        (1..=coarse)
                            .map(move |k| from + dir * (fine as f64 * STEP + k as f64 * wide)),
                    )
                };
                let mut tries: Vec<f64> = walk(near, far).collect();
                tries.extend(walk(near, edge).skip(1));
                // The routes near anywhere the chain might go.
                let apart = if faces { MAX_END_SPREAD } else { CLEAR };
                let mut reach = bounds(&[a, b]);
                for p in &chain {
                    reach = (
                        reach.0.min(p.0),
                        reach.1.min(p.1),
                        reach.2.max(p.0),
                        reach.3.max(p.1),
                    );
                }
                let (x0, x1) = (reach.0.min(lo) - apart, reach.2.max(hi) + apart);
                let by: Vec<usize> = boxes
                    .iter()
                    .enumerate()
                    .filter(|&(j, b)| {
                        j != i
                            && b.is_some_and(|b| {
                                b.0 < x1 && b.2 > x0 && b.1 < reach.3 && b.3 > reach.1
                            })
                    })
                    .map(|(j, _)| j)
                    .collect();
                // Once per chain: the shapes level with it, and how often the
                // way as it is crosses the routes near.
                let lv: Vec<usize> = (0..leaves.len())
                    .filter(|v| !mine.contains(&Some(*v)))
                    .filter(|&v| {
                        let r = leaves[v];
                        r.1 - CLEAR < reach.3 && r.1 + r.3 + CLEAR > reach.1
                    })
                    .collect();
                let old = Way {
                    a,
                    b,
                    chain: &chain,
                    to: x,
                    apart,
                }
                .path(false);
                let before = by
                    .iter()
                    .filter_map(|&j| polys.get(j)?.as_ref())
                    .map(|o| crossed(&old, o))
                    .sum();
                // Columns other routes hold on the chain's own layers.
                let held: Vec<f64> = by
                    .iter()
                    .filter_map(|&j| polys.get(j)?.as_ref())
                    .flatten()
                    .filter(|p| chain.iter().any(|q| (p.1 - q.1).abs() < 1.0))
                    .map(|p| p.0)
                    .collect();
                let near = Near {
                    by: &by,
                    boxes: &boxes,
                    lv: &lv,
                    before,
                };
                let to = tries.into_iter().find(|&to| {
                    if budget == 0 || held.iter().any(|h| (h - to).abs() < apart) {
                        return false;
                    }
                    budget -= 1;
                    let way = Way {
                        a,
                        b,
                        chain: &chain,
                        to,
                        apart,
                    };
                    fits(polys, &near, &way, (leaves, frames))
                });
                if let (Some(to), Some(line)) = (to, polys[i].as_mut()) {
                    for p in &mut line[k - chain.len()..k] {
                        p.0 = to;
                    }
                    boxes[i] = Some(bounds(line));
                    moved = true;
                }
            }
        }
        if !moved {
            break;
        }
    }
}

/// A chain of points (`chain`, one column) between `a` and `b`, and the
/// column `to` it would move to.
struct Way<'a> {
    a: Pt,
    b: Pt,
    chain: &'a [Pt],
    to: f64,
    /// How far it keeps from other routes.
    apart: f64,
}

impl Way<'_> {
    /// The path through the chain, as it is or moved.
    fn path(&self, moved: bool) -> Vec<Pt> {
        let at = |p: &Pt| if moved { (self.to, p.1) } else { *p };
        let mut out = vec![self.a];
        out.extend(self.chain.iter().map(at));
        out.push(self.b);
        out
    }
}

/// What one chain's candidates are weighed against: the routes near it
/// (`by`, with every route's `boxes`), the shapes level with it (`lv`), and
/// how often its way as it is crosses those routes.
struct Near<'a> {
    by: &'a [usize],
    boxes: &'a [Option<Box>],
    lv: &'a [usize],
    before: usize,
}

/// How often path `p` crosses route `o`.
fn crossed(p: &[Pt], o: &[Pt]) -> usize {
    o.windows(2)
        .map(|w| {
            p.windows(2)
                .filter(|s| cross(s[0], s[1], w[0], w[1]))
                .count()
        })
        .sum()
}

fn fits(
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
        moved.iter().any(|&p| inside(p, *r, CLEAR))
            || moved.windows(2).any(|w| crosses_rect(w[0], w[1], *r))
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
fn alongside(s: (Pt, Pt), w: (Pt, Pt), apart: f64) -> bool {
    let upright = |(a, b): (Pt, Pt)| (b.0 - a.0).abs() * 4.0 <= (b.1 - a.1).abs();
    let x = |(a, b): (Pt, Pt)| (a.0 + b.0) / 2.0;
    let lo = |(a, b): (Pt, Pt)| a.1.min(b.1);
    let hi = |(a, b): (Pt, Pt)| a.1.max(b.1);
    let overlap = hi(s).min(hi(w)) - lo(s).max(lo(w));
    upright(s) && upright(w) && (x(s) - x(w)).abs() < apart && overlap > CLEAR
}

/// A route's extent: `(x0, y0, x1, y1)`.
type Box = (f64, f64, f64, f64);

fn bounds(p: &[Pt]) -> Box {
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

fn inside(p: Pt, r: Rect, m: f64) -> bool {
    p.0 > r.0 - m && p.0 < r.0 + r.2 + m && p.1 > r.1 - m && p.1 < r.1 + r.3 + m
}

/// Whether segment `a`–`b` passes through the inside of `r`.
fn crosses_rect(a: Pt, b: Pt, r: Rect) -> bool {
    const STEPS: usize = 16;
    (1..STEPS).any(|s| {
        let t = s as f64 / STEPS as f64;
        inside((a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t), r, 0.0)
    })
}

/// Whether segments `a`–`b` and `c`–`d` cross properly (not at an end).
fn cross(a: Pt, b: Pt, c: Pt, d: Pt) -> bool {
    let side = |p: Pt, q: Pt, r: Pt| (q.0 - p.0) * (r.1 - p.1) - (q.1 - p.1) * (r.0 - p.0);
    let (d1, d2) = (side(c, d, a), side(c, d, b));
    let (d3, d4) = (side(a, b, c), side(a, b, d));
    d1 * d2 < 0.0 && d3 * d4 < 0.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_dummy_past_a_shape_both_ends_clear_comes_back() {
        // From (600, 0) to (680, 300) through a dummy at (390, 150), left of
        // a shape at 400..530 on that layer: pulled back to 600.
        let mut polys = vec![Some(vec![(600.0, 0.0), (390.0, 150.0), (680.0, 300.0)])];
        let shape = (400.0, 120.0, 130.0, 60.0);
        unwind(&mut polys, &[[None; 2]], &[shape], &[], true);
        assert_eq!(polys[0].as_ref().map(|p| p[1]), Some((600.0, 150.0)));
    }

    #[test]
    fn a_dummy_stays_when_its_way_back_is_blocked() {
        let mut polys = vec![Some(vec![(600.0, 0.0), (390.0, 150.0), (680.0, 300.0)])];
        let shape = (560.0, 120.0, 160.0, 60.0);
        unwind(&mut polys, &[[None; 2]], &[shape], &[], true);
        assert_eq!(polys[0].as_ref().map(|p| p[1]), Some((390.0, 150.0)));
    }

    #[test]
    fn a_short_overshoot_stays_rather_than_cross_another_route() {
        // 40px out and back saves less than a crossing is worth.
        let mut polys = vec![
            Some(vec![(600.0, 0.0), (560.0, 150.0), (680.0, 300.0)]),
            Some(vec![(590.0, 100.0), (700.0, 100.0)]),
        ];
        unwind(&mut polys, &[[None; 2]; 2], &[], &[], true);
        assert_eq!(polys[0].as_ref().map(|p| p[1]), Some((560.0, 150.0)));
        // Without it in the way, it comes back.
        polys.truncate(1);
        unwind(&mut polys, &[[None; 2]], &[], &[], true);
        assert_eq!(polys[0].as_ref().map(|p| p[1]), Some((600.0, 150.0)));
    }

    #[test]
    fn a_chain_out_past_its_ends_moves_whole() {
        // Down three layers at 300, out past both ends (100 and 200).
        let chain = vec![
            (100.0, 0.0),
            (300.0, 100.0),
            (300.0, 200.0),
            (300.0, 300.0),
            (200.0, 400.0),
        ];
        let mut polys = vec![Some(chain)];
        unwind(&mut polys, &[[None; 2]], &[], &[], false);
        let xs: Vec<f64> = polys[0].iter().flatten().map(|p| p.0).collect();
        assert_eq!(xs, [100.0, 200.0, 200.0, 200.0, 200.0]);
    }

    #[test]
    fn an_end_on_a_shape_can_meet_its_chain_anywhere_on_the_face() {
        // The chain at 260 is within the start shape's face (0..300): it
        // stays, the end will take a slot under it.
        let mut polys = vec![Some(vec![(150.0, 0.0), (260.0, 100.0), (240.0, 200.0)])];
        let shape = (0.0, -30.0, 300.0, 60.0);
        unwind(&mut polys, &[[Some(0), None]], &[shape], &[], true);
        assert_eq!(polys[0].as_ref().map(|p| p[1]), Some((260.0, 100.0)));
    }
}
