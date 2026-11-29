//! Spacing the edge ends that meet one side of a subgraph's or composite's
//! frame (#397): apart by a head and a margin, in the order their lines
//! come from, off the stretch the frame's own loops use, and clear of the
//! side's corners (where an end on the next side may sit).

/// How far apart ends on one frame's side sit.
pub(crate) const FRAME_END_GAP: f64 = 20.0;
/// How far an end keeps from the side's corners: two ends either side of
/// one corner stay 14px apart.
pub(crate) const FRAME_CORNER: f64 = 10.0;
/// The closest ends beside a frame's loops squeeze before some go round a
/// corner instead.
const FRAME_END_MIN: f64 = 14.0;

/// Where each end on a side from `lo` to `hi` (corners included) goes:
/// `ends` are each end's spot along the side and the spot its line comes
/// from (its order). Ends already `FRAME_END_GAP` apart in that order, and
/// clear of `hole` (the loops' stretch), stay; crowded ones spread evenly round
/// their middle, closer together where the side is too short for them.
/// With `spill`, the ends that do not fit beside a hole even
/// `FRAME_END_MIN` apart (the ones nearest the corners) are left out, to
/// go round the corner instead.
fn space(
    ends: &[(f64, f64)],
    lo: f64,
    hi: f64,
    hole: Option<(f64, f64)>,
    spill: bool,
) -> (Vec<f64>, Vec<usize>) {
    let (lo, hi) = if hi - lo > 2.0 * FRAME_CORNER {
        (lo + FRAME_CORNER, hi - FRAME_CORNER)
    } else {
        let m = (lo + hi) / 2.0;
        (m, m)
    };
    let mut order: Vec<usize> = (0..ends.len()).collect();
    order.sort_by(|&a, &b| ends[a].1.total_cmp(&ends[b].1).then(a.cmp(&b)));
    let mut out: Vec<f64> = ends.iter().map(|e| e.0).collect();
    let segs: Vec<(f64, f64)> = match hole {
        Some((a, z)) if a < hi && z > lo => [(lo, a.min(hi)), (z.max(lo), hi)]
            .into_iter()
            .filter(|s| s.1 >= s.0)
            .collect(),
        _ => vec![(lo, hi)],
    };
    // No room beside the loops at all: round the corners, or (the second
    // time) squeezed along the whole side.
    let segs = match segs.is_empty() {
        true if spill => return (out, order),
        true => vec![(lo, hi)],
        false => segs,
    };
    // Each end to the stretch on its side of the hole; a stretch too short
    // for its ends passes the ones nearest the hole to the other.
    let mut groups: Vec<Vec<usize>> = vec![Vec::new(); segs.len()];
    let mid = hole.map_or(f64::INFINITY, |(a, z)| (a + z) / 2.0);
    for &k in &order {
        let g = usize::from(segs.len() == 2 && ends[k].0 >= mid);
        groups[g].push(k);
    }
    if segs.len() == 2 {
        let cap = |s: (f64, f64)| ((s.1 - s.0) / FRAME_END_GAP).floor() as usize + 1;
        while groups[0].len() > cap(segs[0]) && groups[1].len() < cap(segs[1]) {
            let Some(k) = groups[0].pop() else { break };
            groups[1].insert(0, k);
        }
        while groups[1].len() > cap(segs[1]) && groups[0].len() < cap(segs[0]) {
            let k = groups[1].remove(0);
            groups[0].push(k);
        }
    }
    let mut spilt = Vec::new();
    if spill && hole.is_some() {
        let fit = |s: (f64, f64)| ((s.1 - s.0) / FRAME_END_MIN).floor() as usize + 1;
        for (g, &seg) in groups.iter_mut().zip(&segs) {
            // The ones nearest the stretch's corner go.
            let low = seg.0 <= lo + 1e-9;
            while g.len() > fit(seg) {
                spilt.extend(if low { Some(g.remove(0)) } else { g.pop() });
            }
        }
    }
    for (g, &(s0, s1)) in groups.iter().zip(&segs) {
        let at: Vec<f64> = g.iter().map(|&k| ends[k].0.clamp(s0, s1)).collect();
        // Out of order (their lines would cross) counts as crowded too.
        let crowded = at.windows(2).any(|w| w[1] - w[0] < FRAME_END_GAP);
        if !crowded {
            for (&k, &p) in g.iter().zip(&at) {
                out[k] = p;
            }
            continue;
        }
        let n = at.len() as f64;
        let mean = at.iter().sum::<f64>() / n;
        let gap = FRAME_END_GAP.min((s1 - s0).max(0.0) / (n - 1.0));
        let span = gap * (n - 1.0);
        let start = (mean - span / 2.0).max(s0).min((s1 - span).max(s0));
        for (j, &k) in g.iter().enumerate() {
            out[k] = start + gap * j as f64;
        }
    }
    (out, spilt)
}

/// One edge end on a frame: its side (0 top, 1 bottom, 2 left, 3 right),
/// its spot along that side, and the spot along it its line comes from.
#[derive(Clone, Copy, Debug)]
pub(crate) struct End {
    pub(crate) side: usize,
    pub(crate) at: f64,
    pub(crate) came: f64,
}

/// Where every end on frame `b` (`[x0, y0, x1, y1]`) goes, as `(side,
/// spot)`: each side spaced (`space`) clear of `hole` (the side its loops
/// use and their stretch along it); ends a side's stretches beside the hole
/// cannot hold go round the nearer corner onto the next side first.
pub(crate) fn settle(
    b: [f64; 4],
    ends: &[End],
    hole: Option<(usize, (f64, f64))>,
) -> Vec<(usize, f64)> {
    let range = |side: usize| if side < 2 { (b[0], b[2]) } else { (b[1], b[3]) };
    let gap = |side: usize| hole.filter(|h| h.0 == side).map(|h| h.1);
    let mut now: Vec<End> = ends.to_vec();
    for spill in [true, false] {
        for side in 0..4 {
            let idx: Vec<usize> = (0..now.len()).filter(|&k| now[k].side == side).collect();
            if idx.is_empty() {
                continue;
            }
            let (lo, hi) = range(side);
            let spots: Vec<(f64, f64)> = idx.iter().map(|&k| (now[k].at, now[k].came)).collect();
            let (at, spilt) = space(&spots, lo, hi, gap(side), spill);
            for (j, &k) in idx.iter().enumerate() {
                now[k].at = at[j];
            }
            for j in spilt {
                let k = idx[j];
                let low = now[k].at - lo < hi - now[k].at;
                // Round the corner: onto the next side, at that corner.
                let (to, at) = match (side < 2, low) {
                    (true, true) => (2, if side == 0 { b[1] } else { b[3] }),
                    (true, false) => (3, if side == 0 { b[1] } else { b[3] }),
                    (false, true) => (0, if side == 2 { b[0] } else { b[2] }),
                    (false, false) => (1, if side == 2 { b[0] } else { b[2] }),
                };
                now[k] = End {
                    side: to,
                    at,
                    came: at,
                };
            }
        }
    }
    now.iter().map(|e| (e.side, e.at)).collect()
}

/// The point on frame `b`'s `side` at `at` along it.
pub(crate) fn point(b: [f64; 4], side: usize, at: f64) -> (f64, f64) {
    match side {
        0 => (at, b[1]),
        1 => (at, b[3]),
        2 => (b[0], at),
        _ => (b[2], at),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn apart_ends_stay() {
        assert_eq!(
            space(&[(50.0, 0.0), (90.0, 1.0)], 0.0, 200.0, None, false).0,
            vec![50.0, 90.0]
        );
    }

    #[test]
    fn stacked_ends_spread_in_order() {
        let at = space(
            &[(100.0, 5.0), (100.0, 1.0), (100.0, 3.0)],
            0.0,
            200.0,
            None,
            false,
        )
        .0;
        assert!(at[1] < at[2] && at[2] < at[0]);
        assert!((at[2] - at[1] - FRAME_END_GAP).abs() < 1e-9);
    }

    #[test]
    fn ends_leave_the_hole_and_do_not_stack() {
        let hole = Some((80.0, 120.0));
        let at = space(
            &[(90.0, 0.0), (95.0, 1.0), (99.0, 2.0)],
            0.0,
            200.0,
            hole,
            false,
        )
        .0;
        for w in at.iter() {
            assert!(*w <= 80.0 || *w >= 120.0, "{at:?}");
        }
        let mut s = at.clone();
        s.sort_by(f64::total_cmp);
        assert!(
            s.windows(2).all(|w| w[1] - w[0] >= FRAME_END_GAP - 1e-9),
            "{at:?}"
        );
    }

    #[test]
    fn corners_are_kept_clear() {
        let at = space(&[(0.0, 0.0), (200.0, 1.0)], 0.0, 200.0, None, false).0;
        assert_eq!(at, vec![FRAME_CORNER, 200.0 - FRAME_CORNER]);
    }

    #[test]
    fn ends_with_no_room_beside_the_loops_go_round_the_corner() {
        let b = [0.0, 0.0, 150.0, 100.0];
        let ends: Vec<End> = (0..4)
            .map(|k| End {
                side: 1,
                at: 20.0 + k as f64,
                came: k as f64,
            })
            .collect();
        let at = settle(b, &ends, Some((1, (25.0, 140.0))));
        assert!(at.iter().any(|e| e.0 == 2), "{at:?}");
        let mut on: Vec<(f64, f64)> = at.iter().map(|&(s, a)| point(b, s, a)).collect();
        on.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)));
        for (i, p) in on.iter().enumerate() {
            for q in &on[i + 1..] {
                assert!((p.0 - q.0).hypot(p.1 - q.1) >= 12.0, "{at:?}");
            }
        }
    }

    #[test]
    fn a_short_side_squeezes_them() {
        let at = space(
            &[(30.0, 0.0), (30.0, 1.0), (30.0, 2.0)],
            0.0,
            60.0,
            None,
            false,
        )
        .0;
        assert!((at[2] - at[0] - 40.0).abs() < 1e-9, "{at:?}");
    }
}
