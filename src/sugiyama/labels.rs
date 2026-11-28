//! Room for edge labels (#404), as dagre makes it: a labelled edge gets a
//! dummy of its label's size in a label row — an extra layer between the
//! two ranks it crosses there — so the label takes part in crossing
//! minimisation and coordinate assignment like any node. Only gaps a label
//! sits in get a row; every other gap, and a graph without labels, is laid
//! out exactly as before. A labelled self-loop instead widens its node to
//! the right, where the loop runs out through its label and back.

use std::collections::HashMap;

use super::work::Work;

/// Space between a node and the first labelled loop's label, and between
/// two such loops: room for the square run off the face.
pub(crate) const LOOP_GAP: f64 = 40.0;

/// Grow each node with labelled self-loops to hold them on its right.
pub(crate) fn reserve_loops(w: &mut Work, sizes: &HashMap<usize, (f64, f64)>) {
    for (i, &(u, v)) in w.original_edges.iter().enumerate() {
        let (Some(&size), true) = (sizes.get(&i), u == v) else {
            continue;
        };
        let Some(&n) = w.real_idx.get(&u) else {
            continue;
        };
        let own = (w.w[n], w.h[n]);
        w.loops
            .entry(n)
            .or_insert((own, Vec::new()))
            .1
            .push((i, size));
    }
    for (&n, (own, loops)) in &w.loops {
        w.w[n] = own.0 + loops.iter().map(|l| LOOP_GAP + l.1 .0).sum::<f64>();
        let legs = loops
            .iter()
            .enumerate()
            .map(|(k, l)| 2.0 * leg(l.1 .1, k) + 2.0);
        w.h[n] = legs.fold(own.1, f64::max);
    }
}

/// How far loop `k`'s legs run from the node's middle, for an `lh`-tall
/// label.
fn leg(lh: f64, k: usize) -> f64 {
    lh / 2.0 + 8.0 + LOOP_STEP * k as f64
}

/// How much wider each further loop on one node runs: half a node gap.
const LOOP_STEP: f64 = 20.0;

/// Pick each labelled edge's label row and open those rows: ranks shift
/// down past every opened gap. Returns, per original edge, the layer its
/// label dummy goes on. A label sits in the middle gap of its edge (the
/// upper one of two), unless another gap it crosses already has a row:
/// the shortest edges choose first, so long ones share their rows.
pub(crate) fn open_rows(w: &mut Work) -> Vec<Option<usize>> {
    let ranks = w.rank.iter().copied().max().map_or(0, |r| r + 1);
    let mut row = vec![false; ranks];
    let mut gap: Vec<Option<usize>> = vec![None; w.label.len()];
    let mut by_span: Vec<(usize, usize, usize)> = w
        .edges
        .iter()
        .filter(|e| !w.self_loop[e.original] && w.label[e.original].is_some())
        .map(|e| (w.rank[e.src], w.rank[e.dst], e.original))
        .filter(|&(a, b, _)| b > a)
        .collect();
    by_span.sort_by_key(|&(a, b, o)| (b - a, o));
    for (a, b, o) in by_span {
        let mid = a + (b - a - 1) / 2;
        let mut near: Vec<usize> = (a..b).collect();
        near.sort_by_key(|&g| (g.abs_diff(mid), g));
        let g = near.iter().copied().find(|&g| row[g]).unwrap_or(mid);
        row[g] = true;
        gap[o] = Some(g);
    }
    let mut shifted = Vec::with_capacity(ranks);
    let mut extra = 0;
    for &open in &row {
        shifted.push(shifted.len() + extra);
        extra += usize::from(open);
    }
    for r in w.rank.iter_mut() {
        *r = shifted[*r];
    }
    w.label_row = vec![false; ranks + extra];
    for (g, _) in row.iter().enumerate().filter(|(_, &open)| open) {
        w.label_row[shifted[g] + 1] = true;
    }
    gap.into_iter().map(|g| Some(shifted[g?] + 1)).collect()
}

/// The polyline of each labelled self-loop on node `n` (its real centre
/// `c`), and the waypoint index of its label: out of the right face, round
/// through the label's centre, and back in, later loops further out. Each
/// end is a straight run square to the face, `LOOP_OUT` long (two collinear
/// waypoints, so a basis curve keeps straight under a marker), and the route
/// ends at the node's middle *on that run's line*: renderers clip it on the
/// ray from the run, which lands it square on the face. The ends of one
/// node's loops sit up to `END_GAP` apart, closer on a short face.
pub(crate) fn loop_routes(w: &Work, n: usize, c: (f64, f64)) -> Vec<(usize, Vec<(f64, f64)>)> {
    let Some(((ow, oh), loops)) = w.loops.get(&n) else {
        return Vec::new();
    };
    let (hw, hh) = (ow / 2.0, oh / 2.0);
    let face = c.0 + hw;
    let room = (hh - 4.0).max(0.0);
    let step = END_GAP.min(room / loops.len().max(1) as f64);
    let last = loops.len().saturating_sub(1);
    let mut x = face;
    loops
        .iter()
        .enumerate()
        .map(|(k, &(i, (lw, lh)))| {
            x += LOOP_GAP;
            let lx = x + lw / 2.0;
            x += lw;
            let dy = leg(lh, k);
            let a = (room - step * (last - k) as f64).max(0.0);
            let (near, far) = (face + LOOP_OUT / 2.0, face + LOOP_OUT);
            let (top, bottom) = (c.1 - a, c.1 + a);
            let pts = vec![
                (c.0, top),
                (near, top),
                (far, top),
                (lx, c.1 - dy),
                (lx, c.1),
                (lx, c.1 + dy),
                (far, bottom),
                (near, bottom),
                (c.0, bottom),
            ];
            (i, pts)
        })
        .collect()
}

/// The straight run square off the face at each end of a loop: longer than
/// a marker.
const LOOP_OUT: f64 = 30.0;
/// The most room kept between two loop ends on one face: a marker and a
/// margin.
const END_GAP: f64 = 22.0;

/// The waypoint index of a self-loop's label in [`loop_routes`].
pub(crate) const LOOP_LABEL_AT: usize = 4;
