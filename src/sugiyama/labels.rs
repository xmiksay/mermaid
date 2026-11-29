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
    let cut = super::nest::cut_ranges(w);
    for (a, b, o) in by_span {
        // An edge cut at a cluster's frame keeps its label outside it
        // (#397): no gap within the cluster's ranks.
        let inside = |g: usize| {
            cut.get(o)
                .into_iter()
                .flatten()
                .any(|&(lo, hi)| lo <= g && g < hi)
        };
        let mut near: Vec<usize> = (a..b).filter(|&g| !inside(g)).collect();
        // None outside: the label goes beside the cluster instead.
        if near.is_empty() {
            near = (a..b).collect();
        }
        let Some(&first) = near.first() else {
            continue;
        };
        let last = near.last().copied().unwrap_or(first);
        let mid = (a + (b - a - 1) / 2).clamp(first, last);
        near.sort_by_key(|&g| (g.abs_diff(mid), g));
        let g = near
            .iter()
            .copied()
            .find(|&g| row[g])
            .or(near.first().copied())
            .unwrap_or(mid);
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
/// ray from the run, which lands it square on the face. A loop's ends sit
/// close about the face's middle (a lone loop stays compact); further loops
/// sit further out, alternately run the other way round, so heads land on
/// alternate halves of the face, clamped to the face on a short node.
pub(crate) fn loop_routes(w: &Work, n: usize, c: (f64, f64)) -> Vec<(usize, Vec<(f64, f64)>)> {
    let Some(((ow, oh), loops)) = w.loops.get(&n) else {
        return Vec::new();
    };
    let (hw, hh) = (ow / 2.0, oh / 2.0);
    let face = c.0 + hw;
    let room = (hh - 4.0).max(0.0);
    let mut x = face;
    loops
        .iter()
        .enumerate()
        .map(|(k, &(i, (lw, lh)))| {
            x += LOOP_GAP;
            let lx = x + lw / 2.0;
            x += lw;
            let dy = leg(lh, k);
            let a = (END_GAP / 2.0 + END_STEP * k as f64).min(room);
            let (near, far) = (face + LOOP_OUT / 2.0, face + LOOP_OUT);
            let (top, bottom) = (c.1 - a, c.1 + a);
            let mut pts = vec![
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
            // Every other loop runs the other way round: its head lands on
            // the other half of the face from its neighbour's.
            if k % 2 == 1 {
                pts.reverse();
            }
            (i, pts)
        })
        .collect()
}

/// The straight run square off the face at each end of a loop: longer than
/// a marker.
const LOOP_OUT: f64 = 30.0;
/// Room for the widest marker (a requirement's ⊕) and a margin: a loop's
/// ends sit half this either side of the face's middle.
const END_GAP: f64 = 30.0;
/// How much further from the middle each further loop's ends sit: a head
/// keeps a marker's width from the end beside it.
const END_STEP: f64 = 20.0;

/// The face height `n` labelled self-loops on one node need for their ends
/// to sit their full spacing apart: a caller grows a node to it.
pub fn loop_face(n: usize) -> f64 {
    if n == 0 {
        return 0.0;
    }
    2.0 * (END_GAP / 2.0 + END_STEP * (n - 1) as f64 + 4.0)
}

/// The waypoint index of a self-loop's label in [`loop_routes`].
pub(crate) const LOOP_LABEL_AT: usize = 4;
