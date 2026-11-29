//! Crossing minimization via barycenter sweep.
//!
//! Each layer is repeatedly reordered by the average position of its
//! neighbors in the adjacent (fixed) layer. We alternate sweep direction
//! (down, then up) and keep the best ordering seen so far. Termination is
//! either max iterations or several iterations without improvement.

use std::collections::HashMap;

use super::nest_order::{align, arrange, Key};
use super::work::Work;

pub(crate) fn minimize_crossings(w: &mut Work, max_iter: usize, transpose: bool) {
    if w.layers.len() <= 1 {
        return;
    }
    for l in 0..w.layers.len() {
        if is_fixed(w, l) {
            sort_by_key(w, l);
        }
    }
    let nested = !w.clusters.is_empty();
    if nested {
        align(w);
    }

    let mut best_crossings = count_crossings(w);
    let mut best_layers = w.layers.clone();
    let mut no_improve = 0;

    for iter in 0..max_iter {
        if iter % 2 == 0 {
            sweep_down(w, false);
        } else {
            sweep_up(w, false);
        }
        if nested {
            align(w);
        }
        let c = count_crossings(w);
        if c < best_crossings {
            best_crossings = c;
            best_layers = w.layers.clone();
            no_improve = 0;
        } else {
            no_improve += 1;
            if no_improve >= 4 {
                break;
            }
        }
        if c == 0 {
            break;
        }
    }

    set_layers(w, best_layers.clone());
    // Siblings tied in a label row keep their edge order, which can lock a
    // crossing in the layer past it (#404): from the best order, sweep once
    // more breaking ties across the rows, keeping only a strict gain.
    if best_crossings > 0 && w.label_row.contains(&true) {
        for iter in 0..4 {
            if iter % 2 == 0 {
                sweep_down(w, true);
            } else {
                sweep_up(w, true);
            }
            if nested {
                align(w);
            }
            let c = count_crossings(w);
            if c < best_crossings {
                best_crossings = c;
                best_layers = w.layers.clone();
            }
        }
        set_layers(w, best_layers);
    }
    if transpose {
        transpose_layers(w);
    }
}

/// A layer whose nodes all carry a caller-given order key.
fn is_fixed(w: &Work, l: usize) -> bool {
    let layer = &w.layers[l];
    !layer.is_empty() && layer.iter().all(|&v| w.order_key[v].is_some())
}

fn sort_by_key(w: &mut Work, l: usize) {
    let mut layer = w.layers[l].clone();
    layer.sort_by(|&a, &b| {
        let (ka, kb) = (w.order_key[a].unwrap_or(0.0), w.order_key[b].unwrap_or(0.0));
        ka.total_cmp(&kb).then(a.cmp(&b))
    });
    for (i, &v) in layer.iter().enumerate() {
        w.pos[v] = i;
    }
    w.layers[l] = layer;
}

/// Crossings between `u`'s and `v`'s edges to the layer on one side, with
/// `u` placed left of `v`.
fn pair_crossings(w: &Work, u: usize, v: usize, look_up: bool) -> usize {
    let ends = |x: usize| -> Vec<usize> {
        let edges = if look_up { &w.in_e[x] } else { &w.out_e[x] };
        edges
            .iter()
            .map(|&e| {
                let o = if look_up {
                    w.edges[e].src
                } else {
                    w.edges[e].dst
                };
                w.pos[o]
            })
            .collect()
    };
    let (eu, ev) = (ends(u), ends(v));
    eu.iter()
        .map(|&a| ev.iter().filter(|&&b| b < a).count())
        .sum()
}

/// Swap neighbours within each (unfixed) layer while that strictly reduces
/// crossings with both adjacent layers; a few passes until nothing improves.
fn transpose_layers(w: &mut Work) {
    const MAX_PASSES: usize = 8;
    for _ in 0..MAX_PASSES {
        let mut improved = false;
        for l in 0..w.layers.len() {
            if is_fixed(w, l) {
                continue;
            }
            for i in 0..w.layers[l].len().saturating_sub(1) {
                let (u, v) = (w.layers[l][i], w.layers[l][i + 1]);
                // Only within one cluster, so its members stay together.
                if w.cluster_of[u] != w.cluster_of[v] || w.border[u].or(w.border[v]).is_some() {
                    continue;
                }
                let now = pair_crossings(w, u, v, true) + pair_crossings(w, u, v, false);
                let swapped = pair_crossings(w, v, u, true) + pair_crossings(w, v, u, false);
                if swapped < now {
                    w.layers[l].swap(i, i + 1);
                    w.pos[u] = i + 1;
                    w.pos[v] = i;
                    improved = true;
                }
            }
        }
        if !improved {
            break;
        }
    }
}

fn set_layers(w: &mut Work, layers: Vec<Vec<usize>>) {
    w.layers = layers;
    for layer in &w.layers {
        for (i, &v) in layer.iter().enumerate() {
            w.pos[v] = i;
        }
    }
}

fn sweep_down(w: &mut Work, across: bool) {
    for l in 1..w.layers.len() {
        reorder_layer(w, l, l - 1, across);
    }
}

fn sweep_up(w: &mut Work, across: bool) {
    for l in (0..w.layers.len().saturating_sub(1)).rev() {
        reorder_layer(w, l, l + 1, across);
    }
}

fn reorder_layer(w: &mut Work, layer_idx: usize, neighbor_layer_idx: usize, across: bool) {
    if is_fixed(w, layer_idx) {
        return;
    }
    let look_up = neighbor_layer_idx < layer_idx;
    let layer = w.layers[layer_idx].clone();

    // Ties go by the barycenter across a label row (#404): siblings tied in
    // the row keep their edge order there, which must not decide this layer.
    let mut keyed: Vec<(f64, f64, usize, usize)> = layer
        .iter()
        .enumerate()
        .map(|(i, &v)| {
            let bary = barycenter(w, v, look_up).unwrap_or(i as f64);
            let tie = if across {
                beyond_rows(w, v, look_up)
            } else {
                None
            };
            (bary, tie.unwrap_or(bary), i, v)
        })
        .collect();

    let new_layer: Vec<usize> = if w.clusters.is_empty() {
        keyed.sort_by(|a, b| {
            a.0.total_cmp(&b.0)
                .then(a.1.total_cmp(&b.1))
                .then(a.2.cmp(&b.2))
        });
        keyed.into_iter().map(|(.., v)| v).collect()
    } else {
        let keys: HashMap<usize, Key> = keyed.iter().map(|&(b, t, i, v)| (v, (b, t, i))).collect();
        let key = |v: usize| keys.get(&v).copied().unwrap_or((0.0, 0.0, 0));
        arrange(w, &layer, &key, None)
    };
    for (i, &v) in new_layer.iter().enumerate() {
        w.pos[v] = i;
    }
    w.layers[layer_idx] = new_layer;
}

/// `v`'s barycenter with each neighbour in a label row replaced by the node
/// past it; `None` when no neighbour sits in a label row.
fn beyond_rows(w: &Work, v: usize, look_up: bool) -> Option<f64> {
    let edges = if look_up { &w.in_e[v] } else { &w.out_e[v] };
    let next = |e: usize| {
        if look_up {
            w.edges[e].src
        } else {
            w.edges[e].dst
        }
    };
    let mut any = false;
    let mut sum = 0.0;
    for &e in edges {
        let mut o = next(e);
        if w.label_row.get(w.rank[o]).copied().unwrap_or(false) {
            let on = if look_up { &w.in_e[o] } else { &w.out_e[o] };
            if let Some(&f) = on.first() {
                o = next(f);
                any = true;
            }
        }
        sum += w.pos[o] as f64;
    }
    (any && !edges.is_empty()).then(|| sum / edges.len() as f64)
}

fn barycenter(w: &Work, v: usize, look_up: bool) -> Option<f64> {
    let edges = if look_up { &w.in_e[v] } else { &w.out_e[v] };
    if edges.is_empty() {
        return None;
    }
    let sum: usize = edges
        .iter()
        .map(|&e| {
            let other = if look_up {
                w.edges[e].src
            } else {
                w.edges[e].dst
            };
            w.pos[other]
        })
        .sum();
    Some(sum as f64 / edges.len() as f64)
}

fn count_crossings(w: &Work) -> usize {
    let mut total = 0usize;
    for l in 0..w.layers.len().saturating_sub(1) {
        let mut edges_l: Vec<(usize, usize)> = Vec::new();
        for &u in &w.layers[l] {
            for &e in &w.out_e[u] {
                let v = w.edges[e].dst;
                if w.rank[v] == l + 1 {
                    edges_l.push((w.pos[u], w.pos[v]));
                }
            }
        }
        for i in 0..edges_l.len() {
            for j in i + 1..edges_l.len() {
                let (a, b) = (edges_l[i], edges_l[j]);
                if (a.0 < b.0 && a.1 > b.1) || (a.0 > b.0 && a.1 < b.1) {
                    total += 1;
                }
            }
        }
    }
    total
}

#[cfg(test)]
mod tests {
    use super::super::work::Work;
    use super::super::{layer, Graph, NodeId};
    use super::*;
    use std::collections::HashMap;

    fn build(nodes: &[NodeId], edges: &[(NodeId, NodeId)]) -> Work {
        let node_size: HashMap<_, _> = nodes.iter().map(|&n| (n, (10.0, 10.0))).collect();
        let g = Graph {
            nodes: nodes.to_vec(),
            edges: edges.to_vec(),
            node_size,
            ..Graph::default()
        };
        let mut w = Work::from_input(&g).unwrap();
        super::super::cycle::remove(&mut w);
        layer::assign_pinned(&mut w, &[], &[], false);
        w
    }

    #[test]
    fn crossing_reduced_on_butterfly() {
        // 1 → 4, 2 → 3 forces a crossing if [1,2] above [3,4]; swapping the
        // lower layer to [4,3] eliminates it. Start in a "bad" order and verify
        // the sweep finds the planar embedding.
        let mut w = build(&[1, 2, 3, 4], &[(1, 4), (2, 3)]);
        let before = count_crossings(&w);
        minimize_crossings(&mut w, 24, false);
        let after = count_crossings(&w);
        assert!(after <= before);
        assert_eq!(after, 0);
    }

    #[test]
    fn transpose_fixes_what_the_sweep_leaves() {
        // A layer order the barycenter sweep ties on: 1 -> {3, 4}, 2 -> 3.
        let mut w = build(&[1, 2, 3, 4], &[(1, 3), (1, 4), (2, 3)]);
        minimize_crossings(&mut w, 24, true);
        assert_eq!(count_crossings(&w), 0);
    }

    #[test]
    fn keyed_layer_keeps_its_order() {
        // Bottom layer {3, 4} is keyed 4 before 3; crossing minimisation must
        // arrange the top layer around it instead of reordering it.
        let mut w = build(&[1, 2, 3, 4], &[(1, 3), (2, 4)]);
        let (i3, i4) = (w.real_idx[&3], w.real_idx[&4]);
        w.order_key[i3] = Some(2.0);
        w.order_key[i4] = Some(1.0);
        minimize_crossings(&mut w, 24, true);
        assert!(w.pos[i4] < w.pos[i3]);
        assert_eq!(count_crossings(&w), 0, "the free layer followed the keys");
    }

    #[test]
    fn label_row_ties_break_across_the_row() {
        // The flowchart decision tree, every edge labelled: Continue's two
        // labels tie in their row and, by edge order, used to put Retry left
        // of Done while Retry's back edge heads up right past Done's.
        let (start, cont, stop, retry, done, abort) = (1, 2, 3, 4, 5, 6);
        let edges = [
            (start, cont),
            (start, stop),
            (cont, retry),
            (cont, done),
            (retry, start),
            (retry, abort),
        ];
        let node_size: HashMap<_, _> = (1..=6).map(|n| (n, (10.0, 10.0))).collect();
        let g = Graph {
            nodes: (1..=6).collect(),
            edges: edges.to_vec(),
            node_size,
            edge_label: (0..edges.len()).map(|i| (i, (20.0, 10.0))).collect(),
            ..Graph::default()
        };
        let mut w = Work::from_input(&g).unwrap();
        super::super::cycle::remove(&mut w);
        layer::assign_pinned(&mut w, &[], &[], false);
        minimize_crossings(&mut w, 24, false);
        assert_eq!(count_crossings(&w), 0);
    }

    #[test]
    fn single_chain_zero_crossings() {
        let mut w = build(&[1, 2, 3], &[(1, 2), (2, 3)]);
        minimize_crossings(&mut w, 24, false);
        assert_eq!(count_crossings(&w), 0);
    }
}
