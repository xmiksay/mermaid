//! Edges kept clear of frames they do not belong to (#400): an edge running
//! between two layers beside a frame spanning both may not switch sides of
//! it, or its segment would cut through the frame between the two layers.

use super::work::{NodeKind, Work};

/// Which side of cluster `c` node `v` sits on in its layer, `None` when
/// the cluster has no rank there or `v` lies between its borders.
fn side(w: &Work, c: usize, v: usize) -> Option<bool> {
    let f = &w.clusters[c];
    let (a, _) = f.range?;
    let k = w.rank[v].checked_sub(a)?;
    let (l, r) = (*f.left.get(k)?, *f.right.get(k)?);
    if w.pos[v] < w.pos[l] {
        Some(true)
    } else if w.pos[v] > w.pos[r] {
        Some(false)
    } else {
        None
    }
}

/// Move node `v` to just outside cluster `c`'s border on the left (`left`)
/// or right of it, in its layer.
fn move_beside(w: &mut Work, v: usize, c: usize, left: bool) {
    let f = &w.clusters[c];
    let Some((a, _)) = f.range else { return };
    let Some(k) = w.rank[v].checked_sub(a) else {
        return;
    };
    let border = if left { f.left.get(k) } else { f.right.get(k) };
    let (Some(&border), Some(layer)) = (border, w.layers.get_mut(w.rank[v])) else {
        return;
    };
    layer.retain(|&u| u != v);
    let at = layer
        .iter()
        .position(|&u| u == border)
        .unwrap_or(layer.len());
    layer.insert(if left { at } else { at + 1 }, v);
    for (i, &u) in layer.iter().enumerate() {
        w.pos[u] = i;
    }
}

/// Keep every edge on one side of each frame beside it: where an edge's two
/// ends sit on opposite sides of a frame holding neither (whose parent holds
/// both, so the frame lies between them), move one end round — a dummy
/// before a real node, the lower end first — top down, a few rounds.
pub(crate) fn keep_sides(w: &mut Work) {
    if w.chains.len() != w.node_count() {
        return;
    }
    let mut order: Vec<usize> = (0..w.edges.len()).collect();
    order.sort_by_key(|&e| w.rank[w.edges[e].src]);
    for _ in 0..4 {
        let mut moved = false;
        for &e in &order {
            let (a, b) = (w.edges[e].src, w.edges[e].dst);
            if w.rank[b] != w.rank[a] + 1 {
                continue;
            }
            for c in 0..w.clusters.len() {
                let (ca, cb) = (&w.chains[a], &w.chains[b]);
                if ca.contains(&c) || cb.contains(&c) {
                    continue;
                }
                let parent = w.clusters[c].parent;
                if parent.is_some_and(|p| !ca.contains(&p) || !cb.contains(&p)) {
                    continue;
                }
                let (Some(sa), Some(sb)) = (side(w, c, a), side(w, c, b)) else {
                    continue;
                };
                if sa == sb {
                    continue;
                }
                let free = |v: usize| w.cluster_of[v] == parent;
                let dummy = |v: usize| matches!(w.kinds[v], NodeKind::Dummy);
                if free(b) && (dummy(b) || !free(a) || !dummy(a)) {
                    move_beside(w, b, c, sa);
                } else if free(a) {
                    move_beside(w, a, c, sb);
                } else {
                    continue;
                }
                moved = true;
            }
        }
        if !moved {
            break;
        }
    }
}
