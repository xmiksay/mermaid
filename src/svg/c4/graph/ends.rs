//! Shaping a stitched route's two ends.

use std::collections::HashMap;

use super::Pt;

/// Widest spacing between neighbouring route ends sharing one shape face.
pub(super) const MAX_END_SPREAD: f64 = 28.0;
/// Ends stay this far from a face's corners.
pub(super) const END_INSET: f64 = 14.0;
/// The least spacing the layout guarantees between ends on one face (it
/// widens a shape along its faces to fit every relation touching it).
pub(super) const MIN_END_GAP: f64 = 16.0;
/// How far from a face's middle the ends beside a self-loop keep: past the
/// loop's own ends (`rel_loop`'s half span) by a gap.
pub(super) const LOOP_ROOM: f64 = 28.0;

/// Where every relation's ends sit on their shapes' faces, as a sideways
/// offset per end (`[start, end]`), worked out on the laid-out polylines
/// (`polys`, in relation direction) before they are shaped into routes —
/// so an end's whole run, through any frame edge, leaves from its spot.
/// Ends meeting one face (top or bottom, in top-down space) of one shape
/// (`ends[i]`: relation `i`'s source and target shapes, `(id, width)`) are
/// spaced evenly round the face's centre, ordered by where each route
/// heads: by its points in turn, so routes running together part in the
/// order they part, and a bundle between one pair keeps one order at both
/// ends and never crosses itself.
pub(super) fn face_offsets<K: Copy + Eq + std::hash::Hash>(
    polys: &[Option<Vec<Pt>>],
    ends: &[[Option<(K, f64)>; 2]],
    looped: impl Fn(K) -> bool,
) -> Vec<[f64; 2]> {
    let mut out = vec![[0.0; 2]; polys.len()];
    // Per (shape, upper face): its width and every end there, by
    // (walk from the face, relation, which end).
    type Face = (f64, Vec<(Vec<Pt>, usize, usize)>);
    let mut faces: HashMap<(K, bool), Face> = HashMap::new();
    for (i, poly) in polys.iter().enumerate() {
        let Some(p) = poly.as_ref().filter(|p| p.len() >= 2) else {
            continue;
        };
        for end in 0..2 {
            let Some(Some((key, w))) = ends.get(i).map(|e| e[end]) else {
                continue;
            };
            let walk: Vec<Pt> = if end == 0 {
                p.clone()
            } else {
                p.iter().rev().copied().collect()
            };
            let up = walk.get(1).is_some_and(|q| q.1 < walk[0].1);
            let face = faces.entry((key, up)).or_insert((w, Vec::new()));
            face.1.push((walk, i, end));
        }
    }
    for ((key, _), (w, mut list)) in faces {
        // A shape's self-loop may land on this face, about its middle: the
        // ends leave that slot to it.
        let hole = looped(key);
        list.sort_by(|a, b| heading(&a.0, &b.0).then(a.1.cmp(&b.1)));
        if hole {
            // Half the ends either side of the loop's stretch.
            let mid = list.len() / 2;
            let side = mid.max(list.len() - mid).saturating_sub(1).max(1) as f64;
            let room = (w / 2.0 - END_INSET - LOOP_ROOM).max(0.0);
            let spacing = (room / side).clamp(0.0, MAX_END_SPREAD);
            for (k, &(_, i, end)) in list.iter().enumerate() {
                out[i][end] = if k < mid {
                    -(LOOP_ROOM + (mid - 1 - k) as f64 * spacing)
                } else {
                    LOOP_ROOM + (k - mid) as f64 * spacing
                };
            }
            continue;
        }
        let gaps = list.len().saturating_sub(1).max(1) as f64;
        let spacing = ((w - 2.0 * END_INSET) / gaps).clamp(0.0, MAX_END_SPREAD);
        let even: Vec<f64> = (0..list.len())
            .map(|k| (k as f64 - (list.len() - 1) as f64 / 2.0) * spacing)
            .collect();
        // Each end where its route goes on from the face (the next point's
        // column), when the face reaches it: the route then leaves straight
        // instead of stepping across and back; kept in order, `spacing`
        // apart.
        let half = (w / 2.0 - END_INSET).max(0.0);
        let aims: Vec<f64> = list
            .iter()
            .map(|(walk, ..)| match (walk.first(), walk.get(1)) {
                (Some(a), Some(b)) => (b.0 - a.0).clamp(-half, half),
                _ => 0.0,
            })
            .collect();
        let at = fit(&aims, spacing, half).unwrap_or(even);
        for (&(_, i, end), x) in list.iter().zip(at) {
            out[i][end] = x;
        }
    }
    out
}

/// `aims` (in order) moved as little as keeps them `gap` apart within
/// `-half..=half`; `None` when they cannot fit.
fn fit(aims: &[f64], gap: f64, half: f64) -> Option<Vec<f64>> {
    let n = aims.len();
    if n == 0 || (n - 1) as f64 * gap > 2.0 * half + 1e-9 {
        return None;
    }
    let mut at = aims.to_vec();
    for k in 1..n {
        at[k] = at[k].max(at[k - 1] + gap);
    }
    // Pushed apart one way: centre the crowd on what it aimed at, then
    // keep it on the face.
    let shift = aims.iter().zip(&at).map(|(a, b)| a - b).sum::<f64>() / n as f64;
    for (k, x) in at.iter_mut().enumerate() {
        *x = (*x + shift).max(-half + k as f64 * gap);
    }
    for k in (0..n).rev() {
        let room = half - (n - 1 - k) as f64 * gap;
        at[k] = at[k].min(room);
        if k + 1 < n {
            at[k] = at[k].min(at[k + 1] - gap);
        }
    }
    Some(at)
}

/// Left-to-right order of two walks leaving one point: by their x at each
/// point in turn, until they differ.
fn heading(a: &[Pt], b: &[Pt]) -> std::cmp::Ordering {
    a.iter()
        .zip(b)
        .skip(1)
        .map(|(p, q)| p.0.total_cmp(&q.0))
        .find(|o| o.is_ne())
        .unwrap_or(std::cmp::Ordering::Equal)
}

/// Make the route leave its source and enter its target along the flow
/// axis (vertical in top-down space), so the curve meets the box's top or
/// bottom face square-on instead of grazing in at a shallow diagonal —
/// the same S-shape flowchart's `basis_control_points` gives a two-point
/// edge, applied to both ends of any route.
pub(super) fn ease_ends(route: &[Pt]) -> Vec<Pt> {
    const ALIGNED_EPS: f64 = 2.0;
    let n = route.len();
    if n < 2 {
        return route.to_vec();
    }
    let (a, b) = (route[0], route[1]);
    let (y, z) = (route[n - 2], route[n - 1]);
    let mut out = Vec::with_capacity(n + 2);
    out.push(a);
    if (b.0 - a.0).abs() > ALIGNED_EPS {
        out.push((a.0, (a.1 + b.1) / 2.0));
    }
    out.extend_from_slice(&route[1..n - 1]);
    if (z.0 - y.0).abs() > ALIGNED_EPS {
        out.push((z.0, (y.1 + z.1) / 2.0));
    }
    out.push(z);
    out
}

/// Snap a waypoint less than half a pixel from the one before onto it:
/// such slivers are rounding left over from shifting runs and make the
/// curve double back on itself. Exact repeats stay — they are deliberate.
pub(super) fn snap_slivers(route: Vec<Pt>) -> Vec<Pt> {
    let mut out: Vec<Pt> = Vec::with_capacity(route.len());
    for p in route {
        match out.last() {
            Some(&q) if (p.0 - q.0).hypot(p.1 - q.1) < 0.5 => out.push(q),
            _ => out.push(p),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ends_on_one_face_spread_in_the_order_their_routes_head() {
        // Three routes arrive at the top of shape 7 (centre x = 0) from the
        // left, the middle and the right.
        let polys: Vec<_> = [-100.0, 0.0, 100.0]
            .iter()
            .map(|&x| Some(vec![(x, -100.0), (0.0, 0.0)]))
            .collect();
        let ends = vec![[None, Some((7, 200.0))]; 3];
        let off = face_offsets(&polys, &ends, |_| false);
        // Each lands where its route comes from, as far as the face reaches.
        assert_eq!(
            off.iter().map(|o| o[1]).collect::<Vec<_>>(),
            [-86.0, 0.0, 86.0]
        );
    }

    #[test]
    fn a_bundle_keeps_one_order_at_both_ends() {
        // Four relations between shape 1 (above) and shape 2 (below), one
        // of them the other way round.
        let down = Some(vec![(0.0, 0.0), (0.0, 100.0)]);
        let up = Some(vec![(0.0, 100.0), (0.0, 0.0)]);
        let polys = vec![down.clone(), up, down.clone(), down];
        let ends = vec![
            [Some((1, 220.0)), Some((2, 220.0))],
            [Some((2, 220.0)), Some((1, 220.0))],
            [Some((1, 220.0)), Some((2, 220.0))],
            [Some((1, 220.0)), Some((2, 220.0))],
        ];
        let off = face_offsets(&polys, &ends, |_| false);
        let top: Vec<f64> = [off[0][0], off[1][1], off[2][0], off[3][0]].to_vec();
        let bottom: Vec<f64> = [off[0][1], off[1][0], off[2][1], off[3][1]].to_vec();
        assert_eq!(top, [-42.0, -14.0, 14.0, 42.0]);
        assert_eq!(top, bottom, "parallel, never crossing");
    }

    #[test]
    fn ends_part_where_their_routes_part() {
        // Two relations from shape 1 head down one column, then part.
        let polys = vec![
            Some(vec![(0.0, 0.0), (0.0, 100.0), (30.0, 200.0)]),
            Some(vec![(0.0, 0.0), (0.0, 100.0), (-30.0, 200.0)]),
        ];
        let ends = vec![[Some((1, 220.0)), None]; 2];
        let off = face_offsets(&polys, &ends, |_| false);
        assert!(off[1][0] < off[0][0], "{off:?}");
    }

    #[test]
    fn a_narrow_face_shares_its_room() {
        // Five ends on a 70-wide face share its 42px between the insets.
        let polys: Vec<_> = (0..5)
            .map(|k| Some(vec![(k as f64 * 10.0, -100.0), (0.0, 0.0)]))
            .collect();
        let ends = vec![[None, Some((1, 70.0))]; 5];
        let off = face_offsets(&polys, &ends, |_| false);
        let xs: Vec<f64> = off.iter().map(|o| o[1]).collect();
        assert_eq!(xs, vec![-21.0, -10.5, 0.0, 10.5, 21.0]);
    }

    #[test]
    fn a_looped_face_leaves_its_middle_to_the_loop() {
        let polys: Vec<_> = [-100.0, 100.0]
            .iter()
            .map(|&x| Some(vec![(x, -100.0), (0.0, 0.0)]))
            .collect();
        let ends = vec![[None, Some((7, 200.0))]; 2];
        let off = face_offsets(&polys, &ends, |k| k == 7);
        assert_eq!(off.iter().map(|o| o[1]).collect::<Vec<_>>(), [-28.0, 28.0]);
        let one = face_offsets(&polys[..1], &ends[..1], |k| k == 7);
        assert_eq!(one[0][1], LOOP_ROOM);
    }

    #[test]
    fn snap_slivers_removes_sub_pixel_backtracks() {
        let out = snap_slivers(vec![
            (0.0, 0.0),
            (0.0, 918.329),
            (0.0, 918.274),
            (5.0, 950.0),
        ]);
        assert_eq!(
            out,
            vec![(0.0, 0.0), (0.0, 918.329), (0.0, 918.329), (5.0, 950.0)]
        );
    }

    #[test]
    fn ease_ends_departs_vertically() {
        let out = ease_ends(&[(0.0, 0.0), (100.0, 100.0)]);
        assert_eq!(
            out,
            vec![(0.0, 0.0), (0.0, 50.0), (100.0, 50.0), (100.0, 100.0)]
        );
        // Already vertical ends are left alone.
        let straight = [(0.0, 0.0), (0.0, 100.0)];
        assert_eq!(ease_ends(&straight), straight.to_vec());
    }
}
