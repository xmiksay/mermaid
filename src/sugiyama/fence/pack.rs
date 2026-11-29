//! Packing a layer's nodes (#397): closing wide gaps inside a frame before
//! the legal pass, and the fallback when no legal placement exists.

use super::super::work::Work;

/// Close up wide gaps between neighbours of one cluster in a layer: two
/// members pulled apart by far-off neighbours (zone-3's Runner and Probe)
/// would otherwise stretch their frame round empty space. A gap wider than
/// two node gaps shrinks to that, both sides moving in by half the excess.
pub(super) fn tighten(w: &Work, x: &mut [f64], gap: f64) {
    let most = 2.0 * gap;
    for layer in &w.layers {
        let mut start = 0;
        while start < layer.len() {
            let c = w.cluster_of[layer[start]];
            let mut end = start;
            while end < layer.len()
                && w.border[layer[end]].is_none()
                && w.cluster_of[layer[end]] == c
            {
                end += 1;
            }
            if c.is_some() {
                let run = &layer[start..end];
                for k in 1..run.len() {
                    let (a, b) = (run[k - 1], run[k]);
                    let excess = x[b] - x[a] - (w.w[a] + w.w[b]) / 2.0 - most;
                    if excess > 0.0 {
                        for &u in &run[..k] {
                            x[u] += excess / 2.0;
                        }
                        for &u in &run[k..] {
                            x[u] -= excess / 2.0;
                        }
                    }
                }
            }
            start = end.max(start + 1);
        }
    }
}

/// Push every layer's nodes right, least far, until each is its gap
/// clear of the one before (frames ignored).
pub(crate) fn pack(w: &Work, x: &mut [f64], gap: f64) {
    for layer in &w.layers {
        let mut prev: Option<usize> = None;
        for &v in layer.iter().filter(|&&v| w.border[v].is_none()) {
            if let Some(u) = prev {
                x[v] = x[v].max(x[u] + (w.w[u] + w.w[v]) / 2.0 + gap);
            }
            prev = Some(v);
        }
    }
}

/// Where node `v` (position `i` of `layer`) may go without clusters: clear
/// of its neighbours by `node_gap`.
pub(crate) fn plain_bounds(
    w: &Work,
    x: &[f64],
    layer: &[usize],
    i: usize,
    node_gap: f64,
) -> (f64, f64) {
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
