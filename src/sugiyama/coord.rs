//! Y- and X-coordinate assignment.
//!
//! Y is straightforward: each layer occupies a horizontal band whose height
//! is the max node height in that layer; nodes are centered vertically.
//!
//! X is the hard part. Brandes & Köpf (2001) describe a four-pass algorithm
//! that averages {left,right} × {up,down} block alignments. We currently use
//! a simpler iterative median-relaxation with hard non-overlap constraints
//! between same-layer neighbors — fewer lines, valid layouts, but not as
//! tightly balanced as full Brandes-Köpf. The public API does not change if
//! we swap implementations later.

use super::fence::{pack, Fences};
use super::work::{Side, Work};
use super::LayoutConfig;

pub(crate) fn assign(w: &mut Work, cfg: &LayoutConfig) {
    assign_y(w, cfg.layer_gap);
    assign_x(w, cfg.node_gap, cfg.max_coord_iter);
}

fn assign_y(w: &mut Work, layer_gap: f64) {
    let (mut above, mut below) = super::nest::frame_room(w);
    place_y(w, layer_gap, &above, &below);
    // A frame too short for its title grows into the gaps either side.
    if super::nest::stretch(w, &mut above, &mut below) {
        place_y(w, layer_gap, &above, &below);
    }
}

fn place_y(w: &mut Work, layer_gap: f64, above: &[f64], below: &[f64]) {
    let n = w.node_count();
    w.y = vec![0.0; n];
    let mut y_cursor = 0.0;
    for (l, layer) in w.layers.iter().enumerate() {
        let max_h = layer.iter().map(|&v| w.h[v]).fold(0.0_f64, f64::max);
        let band_h = if max_h > 0.0 { max_h } else { 20.0 };
        for &v in layer {
            w.y[v] = y_cursor + band_h / 2.0;
        }
        // A label row splits its gap: half the gap either side of it.
        let row = |l: usize| w.label_row.get(l).copied().unwrap_or(false);
        let gap = if row(l) || row(l + 1) {
            layer_gap / 2.0
        } else {
            layer_gap
        };
        // Frames ending above the gap and starting below it fit in it,
        // with half a gap to spare.
        let frames =
            below.get(l).copied().unwrap_or(0.0) + above.get(l + 1).copied().unwrap_or(0.0);
        let gap = if frames > 0.0 {
            gap.max(frames + gap / 2.0)
        } else {
            gap
        };
        y_cursor += band_h + gap;
    }
}

fn assign_x(w: &mut Work, node_gap: f64, max_iter: usize) {
    let n = w.node_count();

    // Phase 1: pack each layer left-to-right at minimum gap, centering each node.
    let mut x = vec![0.0_f64; n];
    let mut fences = None;
    if !w.clusters.is_empty() {
        fences = Fences::legalize(w, &mut x, node_gap);
    }
    if fences.is_none() {
        for layer in &w.layers {
            let mut cursor = 0.0;
            for &v in layer {
                x[v] = cursor + w.w[v] / 2.0;
                cursor += w.w[v] + node_gap;
            }
        }
    }

    // A node widened for labelled loops lines up by its own centre, at the
    // left of its footprint, not by the footprint's.
    let pad: Vec<f64> = (0..n)
        .map(|v| w.loops.get(&v).map_or(0.0, |l| (w.w[v] - l.0 .0) / 2.0))
        .collect();
    let labelled = w.label_row.contains(&true);
    let boxed = if labelled {
        boxed_neighbours(w)
    } else {
        Vec::new()
    };
    // A label row's dummy and its two ends (a row dummy sits mid-chain).
    let row_ends: Vec<Vec<usize>> = if labelled {
        (0..n)
            .map(|v| {
                let ins = w.in_e[v].iter().map(|&e| w.edges[e].src);
                ins.chain(w.out_e[v].iter().map(|&e| w.edges[e].dst))
                    .collect()
            })
            .collect()
    } else {
        Vec::new()
    };

    // Phase 2: iteratively pull each node toward the median of its adjacent-layer
    // neighbors, clamped to the same-layer non-overlap interval. Sweep down then up.
    for _ in 0..max_iter {
        let mut max_shift: f64 = 0.0;
        for direction in 0..2 {
            let look_up = direction == 0;
            let layer_order: Vec<usize> = if look_up {
                (1..w.layers.len()).collect()
            } else if w.layers.is_empty() {
                vec![]
            } else {
                (0..w.layers.len() - 1).rev().collect()
            };
            for li in layer_order {
                let layer = &w.layers[li];
                let row = w.label_row.get(li).copied().unwrap_or(false);
                for (i, &v) in layer.iter().enumerate() {
                    if w.border[v].is_some() {
                        continue;
                    }
                    let target = if row {
                        match row_target(w, &x, (&pad, &boxed), &row_ends[v], node_gap) {
                            Some(t) => t,
                            None => continue,
                        }
                    } else {
                        let edges = if look_up { &w.in_e[v] } else { &w.out_e[v] };
                        // An edge cut at a frame may skip ranks (#397): only
                        // neighbours on the next layer pull.
                        let mut positions: Vec<f64> = edges
                            .iter()
                            .map(|&e| {
                                if look_up {
                                    w.edges[e].src
                                } else {
                                    w.edges[e].dst
                                }
                            })
                            .filter(|&u| w.rank[u].abs_diff(li) == 1)
                            .map(|u| x[u] - pad[u])
                            .collect();
                        if positions.is_empty() {
                            continue;
                        }
                        positions.sort_by(|a, b| a.total_cmp(b));
                        let m = positions.len();
                        let median = if m % 2 == 1 {
                            positions[m / 2]
                        } else {
                            (positions[m / 2 - 1] + positions[m / 2]) / 2.0
                        };
                        median + pad[v]
                    };

                    let (left_bound, right_bound) = match fences.as_mut() {
                        Some(f) => f.bounds(w, &x, layer, i),
                        None => plain_bounds(w, &x, layer, i, node_gap),
                    };
                    let clamped = target.max(left_bound).min(right_bound);
                    let delta = (clamped - x[v]).abs();
                    if delta > max_shift {
                        max_shift = delta;
                    }
                    let old = x[v];
                    x[v] = clamped;
                    if let Some(f) = fences.as_mut() {
                        f.moved(w, &x, v, old);
                    }
                }
            }
        }
        if max_shift < 0.5 {
            break;
        }
    }
    if labelled {
        follow_rows(w, &mut x, &pad, node_gap);
    }
    if !w.clusters.is_empty() {
        fences = Fences::legalize(w, &mut x, node_gap);
        // Orders the legal pass cannot satisfy (ordering rules them out):
        // keep every layer's nodes apart at least, frames round their own.
        if fences.is_none() {
            pack(w, &mut x, node_gap);
            fences = Some(Fences::hull(w, &x, node_gap));
        }
    }
    if let Some(f) = &fences {
        for (xv, b) in x.iter_mut().zip(&w.border) {
            match b {
                Some((c, Side::Left)) => *xv = f.x[*c].0,
                Some((c, Side::Right)) => *xv = f.x[*c].1,
                None => {}
            }
        }
    }

    // Normalize: leftmost edge at x = 0.
    let mut min_x = f64::INFINITY;
    for (v, &xv) in x.iter().enumerate() {
        let left_edge = xv - w.w[v] / 2.0;
        if left_edge < min_x {
            min_x = left_edge;
        }
    }
    if min_x.is_finite() {
        for xv in x.iter_mut() {
            *xv -= min_x;
        }
    }
    if let Some(f) = fences {
        let m = if min_x.is_finite() { min_x } else { 0.0 };
        for (c, &(l, r)) in f.x.iter().enumerate() {
            w.clusters[c].x = (l - m, r - m);
        }
    }
    w.x = x;
}

/// Where node `v` (position `i` of `layer`) may go without clusters: clear
/// of its neighbours by `node_gap`.
fn plain_bounds(w: &Work, x: &[f64], layer: &[usize], i: usize, node_gap: f64) -> (f64, f64) {
    let hw = w.w[layer[i]] / 2.0;
    let left = if i > 0 {
        let u = layer[i - 1];
        x[u] + w.w[u] / 2.0 + node_gap + hw
    } else {
        f64::NEG_INFINITY
    };
    let right = if i + 1 < layer.len() {
        let u = layer[i + 1];
        x[u] - w.w[u] / 2.0 - node_gap - hw
    } else {
        f64::INFINITY
    };
    (left, right)
}

/// Line a label row's lone pairs (two nodes joined by one labelled edge and
/// nothing else) up with their label, row by row, left to right: the label
/// takes its ends' line, or the leftmost place its row leaves it; where that
/// is right of its ends, they move right onto it, pushing what follows in
/// their layers along. Relaxation alone can leave
/// labels wider than their nodes off their edges' line, bending straight
/// edges into S curves.
fn follow_rows(w: &Work, x: &mut [f64], pad: &[f64], node_gap: f64) {
    let push = |x: &mut [f64], layer: &[usize], k: usize, to: f64| {
        x[layer[k]] = x[layer[k]].max(to);
        for j in k + 1..layer.len() {
            let (a, b) = (layer[j - 1], layer[j]);
            x[b] = x[b].max(x[a] + (w.w[a] + w.w[b]) / 2.0 + node_gap);
        }
    };
    for (li, layer) in w.layers.iter().enumerate() {
        if !w.label_row.get(li).copied().unwrap_or(false) {
            continue;
        }
        for (k, &d) in layer.iter().enumerate() {
            let ends: Vec<usize> = w.in_e[d]
                .iter()
                .map(|&e| w.edges[e].src)
                .chain(w.out_e[d].iter().map(|&e| w.edges[e].dst))
                .collect();
            // Only a lone pair: each end has this edge alone, so moving it
            // pulls no other edge off its line.
            let lone = |u: usize| w.in_e[u].len() + w.out_e[u].len() == 1;
            if ends.len() != 2 || !ends.iter().all(|&u| lone(u)) {
                continue;
            }
            let mean = ends.iter().map(|&u| x[u] - pad[u]).sum::<f64>() / ends.len() as f64;
            let lo = k.checked_sub(1).map_or(f64::NEG_INFINITY, |j| {
                x[layer[j]] + (w.w[layer[j]] + w.w[d]) / 2.0 + node_gap
            });
            let t = mean.max(lo);
            x[d] = t;
            push(x, layer, k, t);
            for &u in &ends {
                if x[u] - pad[u] < t {
                    push(x, &w.layers[w.rank[u]], w.pos[u], t + pad[u]);
                }
            }
        }
    }
}

/// Where a label row's dummy `v` aims: between its two ends, so an edge
/// runs straight through its label — but within each end's corridor (over
/// the end, clear of the nodes beside it in its layer by half a node gap),
/// so the half-gap run from the label into an end never cuts through its
/// neighbour; where the ends' corridors do not meet, half-way between them.
/// Per node, the nearest neighbours in its layer that have a box (edge
/// dummies take no room), left and right; fixed while coordinates are set.
pub(super) fn boxed_neighbours(w: &Work) -> Vec<[Option<usize>; 2]> {
    let mut out = vec![[None; 2]; w.node_count()];
    for layer in &w.layers {
        let mut last = None;
        for &v in layer {
            out[v][0] = last;
            if w.w[v] > 0.0 {
                last = Some(v);
            }
        }
        let mut last = None;
        for &v in layer.iter().rev() {
            out[v][1] = last;
            if w.w[v] > 0.0 {
                last = Some(v);
            }
        }
    }
    out
}

fn row_target(
    w: &Work,
    x: &[f64],
    (pad, boxed): (&[f64], &[[Option<usize>; 2]]),
    ends: &[usize],
    node_gap: f64,
) -> Option<f64> {
    if ends.is_empty() {
        return None;
    }
    let t = ends.iter().map(|&u| x[u] - pad[u]).sum::<f64>() / ends.len() as f64;
    let (mut lo, mut hi) = (f64::NEG_INFINITY, f64::INFINITY);
    for &u in ends {
        let side = |j: Option<usize>, dir: f64| {
            j.map_or(dir * f64::INFINITY, |n| {
                x[n] - dir * (w.w[n] / 2.0 + node_gap / 2.0)
            })
        };
        lo = lo.max(side(boxed[u][0], -1.0));
        hi = hi.min(side(boxed[u][1], 1.0));
    }
    // No common corridor: half-way between the two keeps both runs off the
    // corners as far as either can be.
    Some(if lo <= hi {
        t.clamp(lo, hi)
    } else {
        (lo + hi) / 2.0
    })
}

#[cfg(test)]
mod tests {
    use super::super::work::Work;
    use super::super::{cycle, layer, order, Graph, LayoutConfig, NodeId};
    use super::*;
    use std::collections::HashMap;

    fn build(nodes: &[NodeId], edges: &[(NodeId, NodeId)], size: (f64, f64)) -> Work {
        let node_size: HashMap<_, _> = nodes.iter().map(|&n| (n, size)).collect();
        let g = Graph {
            nodes: nodes.to_vec(),
            edges: edges.to_vec(),
            node_size,
            ..Graph::default()
        };
        let mut w = Work::from_input(&g).unwrap();
        cycle::remove(&mut w);
        layer::assign_pinned(&mut w, &[], &[], false);
        order::minimize_crossings(&mut w, 24, false);
        w
    }

    #[test]
    fn no_overlap_within_layer() {
        let mut w = build(
            &[1, 2, 3, 4, 5],
            &[(1, 2), (1, 3), (1, 4), (1, 5)],
            (40.0, 20.0),
        );
        assign(&mut w, &LayoutConfig::default());
        // All children share layer 1: verify they don't overlap horizontally.
        for layer in &w.layers {
            let mut by_x: Vec<(f64, usize)> = layer.iter().map(|&v| (w.x[v], v)).collect();
            by_x.sort_by(|a, b| a.0.total_cmp(&b.0));
            for win in by_x.windows(2) {
                let (xa, va) = win[0];
                let (xb, vb) = win[1];
                let right_a = xa + w.w[va] / 2.0;
                let left_b = xb - w.w[vb] / 2.0;
                assert!(left_b >= right_a - 1e-6, "overlap in layer");
            }
        }
    }

    #[test]
    fn layers_increase_in_y() {
        let mut w = build(&[1, 2, 3], &[(1, 2), (2, 3)], (40.0, 20.0));
        assign(&mut w, &LayoutConfig::default());
        let y1 = w.y[w.real_idx[&1]];
        let y2 = w.y[w.real_idx[&2]];
        let y3 = w.y[w.real_idx[&3]];
        assert!(y1 < y2 && y2 < y3);
    }
}
