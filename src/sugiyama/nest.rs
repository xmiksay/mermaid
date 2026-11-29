//! Compound layout (#397): clusters whose members keep together. Each
//! cluster spans the ranks its members sit on; an edge dummy joins the
//! clusters its edge passes through (dagre's parent-dummy chains), and every
//! rank of a cluster gets a left and a right border dummy, so ordering keeps
//! the members of a cluster contiguous between its borders and coordinate
//! assignment can keep every other node out of the frame.

use super::work::{Side, Work};

/// Drop parent links that would make a cycle, so every walk up ends.
pub(crate) fn sanitize(w: &mut Work) {
    let n = w.clusters.len();
    for c in 0..n {
        let mut at = w.clusters[c].parent;
        let mut steps = 0;
        while let Some(p) = at {
            steps += 1;
            if p == c || steps > n {
                w.clusters[c].parent = None;
                break;
            }
            at = w.clusters[p].parent;
        }
    }
}

/// `c` and every cluster holding it, innermost first.
pub(crate) fn chain(w: &Work, c: Option<usize>) -> Vec<usize> {
    let mut out = Vec::new();
    let mut at = c;
    while let Some(k) = at {
        out.push(k);
        at = w.clusters[k].parent;
    }
    out
}

/// Each cluster's rank range, from the real nodes it holds (nested ones
/// included).
pub(crate) fn set_ranges(w: &mut Work) {
    for v in 0..w.node_count() {
        let r = w.rank[v];
        for c in chain(w, w.cluster_of[v]) {
            let range = &mut w.clusters[c].range;
            *range = Some(range.map_or((r, r), |(a, b)| (a.min(r), b.max(r))));
        }
    }
}

/// The cluster a dummy at rank `r` of an edge from `src` down to `dst`
/// belongs to: it stays in the source's clusters while their ranks reach
/// it, then joins the target's as soon as theirs do. A reversed (back)
/// edge's dummies stay with the clusters holding both ends: dragged
/// through a frame's ranks, they would only widen it with the way back.
pub(crate) fn dummy_cluster(
    w: &Work,
    src: usize,
    dst: usize,
    r: usize,
    back: bool,
) -> Option<usize> {
    let up = chain(w, w.cluster_of[src]);
    let down = chain(w, w.cluster_of[dst]);
    let lca = up.iter().copied().find(|c| down.contains(c));
    if back {
        return lca;
    }
    for &c in up.iter().take_while(|&&c| Some(c) != lca) {
        if w.clusters[c].range.is_some_and(|(_, b)| b >= r) {
            return Some(c);
        }
    }
    let below: Vec<usize> = down
        .iter()
        .copied()
        .take_while(|&c| Some(c) != lca)
        .collect();
    let mut at = lca;
    for &c in below.iter().rev() {
        if w.clusters[c].range.is_some_and(|(a, _)| a <= r) {
            at = Some(c);
        } else {
            break;
        }
    }
    at
}

/// Whether a dummy of original edge `e` in cluster `c` lies inside a
/// cluster the edge ends at (laid out to a node standing in for it): the
/// edge is cut at that frame, so it needs no room in there.
pub(crate) fn in_cut(w: &Work, e: usize, c: Option<usize>) -> bool {
    let Some(ends) = w.cut.get(e) else {
        return false;
    };
    let at = chain(w, c);
    ends.iter().flatten().any(|k| at.contains(k))
}

/// Per original edge, the rank range of each cluster it ends at, from its
/// real nodes as ranked so far (empty for an edge ending at none).
pub(crate) fn cut_ranges(w: &Work) -> Vec<Vec<(usize, usize)>> {
    if w.clusters.is_empty() {
        return Vec::new();
    }
    let mut range: Vec<Option<(usize, usize)>> = vec![None; w.clusters.len()];
    for v in 0..w.node_count() {
        let r = w.rank[v];
        for c in chain(w, w.cluster_of[v]) {
            range[c] = Some(range[c].map_or((r, r), |(a, b)| (a.min(r), b.max(r))));
        }
    }
    w.cut
        .iter()
        .map(|ends| {
            ends.iter()
                .flatten()
                .filter_map(|&c| range.get(c).copied().flatten())
                .collect()
        })
        .collect()
}

/// A left and a right border dummy on every rank of every cluster.
pub(crate) fn add_borders(w: &mut Work) {
    for c in 0..w.clusters.len() {
        let Some((a, b)) = w.clusters[c].range else {
            continue;
        };
        for r in a..=b {
            for side in [Side::Left, Side::Right] {
                let d = w.add_dummy();
                w.rank[d] = r;
                w.cluster_of[d] = Some(c);
                w.border[d] = Some((c, side));
                match side {
                    Side::Left => w.clusters[c].left.push(d),
                    Side::Right => w.clusters[c].right.push(d),
                }
            }
        }
    }
}

/// Per layer, the frame padding that has to fit above it (clusters starting
/// there, nested ones stacked) and below it (clusters ending there).
pub(crate) fn frame_room(w: &Work) -> (Vec<f64>, Vec<f64>) {
    let n = w.layers.len();
    let (mut above, mut below) = (vec![0.0_f64; n], vec![0.0_f64; n]);
    for c in 0..w.clusters.len() {
        let Some((a, b)) = w.clusters[c].range else {
            continue;
        };
        let mut top = 0.0;
        let mut bottom = 0.0;
        for k in chain(w, Some(c)) {
            let Some((ka, kb)) = w.clusters[k].range else {
                break;
            };
            if ka == a {
                top += w.clusters[k].pad[0];
            }
            if kb == b {
                bottom += w.clusters[k].pad[1];
            }
            if ka != a && kb != b {
                break;
            }
        }
        if let Some(t) = above.get_mut(a) {
            *t = t.max(top);
        }
        if let Some(t) = below.get_mut(b) {
            *t = t.max(bottom);
        }
    }
    (above, below)
}

/// Each cluster's flow-axis extent: its members' (nested frames included)
/// plus padding, grown to its least height.
fn extents(w: &Work) -> Vec<Option<(f64, f64)>> {
    let n = w.clusters.len();
    let mut ys: Vec<Option<(f64, f64)>> = vec![None; n];
    for v in 0..w.node_count() {
        let (Some(c), None) = (w.cluster_of[v], w.border[v]) else {
            continue;
        };
        let (y0, y1) = (w.y[v] - w.h[v] / 2.0, w.y[v] + w.h[v] / 2.0);
        ys[c] = Some(ys[c].map_or((y0, y1), |(a, b)| (a.min(y0), b.max(y1))));
    }
    let mut order: Vec<usize> = (0..n).collect();
    order.sort_by_key(|&c| std::cmp::Reverse(chain(w, Some(c)).len()));
    let mut out = vec![None; n];
    for c in order {
        let f = &w.clusters[c];
        let (Some(_), Some((y0, y1))) = (f.range, ys[c]) else {
            continue;
        };
        let (mut a, mut b) = (y0 - f.pad[0], y1 + f.pad[1]);
        let short = f.min.1 - (b - a);
        if short > 0.0 {
            (a, b) = (a - short / 2.0, b + short / 2.0);
        }
        out[c] = Some((a, b));
        if let Some(p) = f.parent {
            ys[p] = Some(ys[p].map_or((a, b), |(s, t)| (s.min(a), t.max(b))));
        }
    }
    out
}

/// Add room above and below each frame shorter than its least height;
/// whether any was.
pub(crate) fn stretch(w: &Work, above: &mut [f64], below: &mut [f64]) -> bool {
    let mut any = false;
    for (c, f) in w.clusters.iter().enumerate() {
        let Some((r0, r1)) = f.range else {
            continue;
        };
        let short = f.min.1 - natural_height(w, c);
        if short > 0.0 {
            any = true;
            if let Some(a) = above.get_mut(r0) {
                *a += short / 2.0;
            }
            if let Some(b) = below.get_mut(r1) {
                *b += short / 2.0;
            }
        }
    }
    any
}

/// Cluster `c`'s height before any stretching: its members' extent plus
/// padding.
fn natural_height(w: &Work, c: usize) -> f64 {
    let mut lo = f64::INFINITY;
    let mut hi = f64::NEG_INFINITY;
    for v in 0..w.node_count() {
        if w.border[v].is_none() && chain(w, w.cluster_of[v]).contains(&c) {
            lo = lo.min(w.y[v] - w.h[v] / 2.0);
            hi = hi.max(w.y[v] + w.h[v] / 2.0);
        }
    }
    let f = &w.clusters[c];
    if lo.is_finite() {
        hi - lo + f.pad[0] + f.pad[1]
    } else {
        0.0
    }
}

/// Every cluster's frame, once coordinates are set: its placed sides
/// across, and its members' extent (nested frames included) plus padding
/// along the flow. Innermost clusters come first so a parent wraps them.
pub(crate) fn boxes(w: &Work) -> Vec<Option<[f64; 4]>> {
    extents(w)
        .iter()
        .zip(&w.clusters)
        .map(|(e, f)| e.map(|(a, b)| [f.x.0, a, f.x.1, b]))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::super::work::Work;
    use super::super::{Cluster, Graph, NodeId};
    use super::*;
    use std::collections::HashMap;

    fn work(edges: &[(NodeId, NodeId)], clusters: Vec<Cluster>) -> Work {
        let nodes: Vec<NodeId> = (1..=6).collect();
        let g = Graph {
            node_size: nodes
                .iter()
                .map(|&n| (n, (10.0, 10.0)))
                .collect::<HashMap<_, _>>(),
            nodes,
            edges: edges.to_vec(),
            clusters,
            ..Graph::default()
        };
        let mut w = Work::from_input(&g).unwrap();
        sanitize(&mut w);
        w
    }

    fn cl(parent: Option<usize>, nodes: &[NodeId]) -> Cluster {
        Cluster {
            parent,
            nodes: nodes.to_vec(),
            ..Cluster::default()
        }
    }

    #[test]
    fn parent_cycles_are_broken() {
        let w = work(&[], vec![cl(Some(1), &[1]), cl(Some(0), &[2])]);
        assert!(w.clusters.iter().any(|c| c.parent.is_none()));
        assert!(chain(&w, Some(0)).len() <= 2);
    }

    #[test]
    fn dummies_stay_in_the_clusters_their_ranks_reach() {
        // Outer 0 holds inner 1 (node 1); node 2 sits outside both.
        let mut w = work(&[], vec![cl(None, &[3]), cl(Some(0), &[1])]);
        let (a, b, x) = (w.real_idx[&1], w.real_idx[&3], w.real_idx[&2]);
        w.rank[a] = 0;
        w.rank[b] = 2;
        w.rank[x] = 5;
        set_ranges(&mut w);
        assert_eq!(w.clusters[0].range, Some((0, 2)));
        assert_eq!(w.clusters[1].range, Some((0, 0)));
        // From the inner node down to the outside one: inner on rank 0 only,
        // the outer one to rank 2, then the root.
        assert_eq!(dummy_cluster(&w, a, x, 1, false), Some(0));
        assert_eq!(dummy_cluster(&w, a, x, 3, false), None);
        // From outside into the inner cluster's rank.
        w.rank[x] = 0;
        w.rank[a] = 3;
        w.clusters[1].range = Some((3, 3));
        w.clusters[0].range = Some((2, 3));
        assert_eq!(dummy_cluster(&w, x, a, 1, false), None);
        assert_eq!(dummy_cluster(&w, x, a, 2, false), Some(0));
    }
}
