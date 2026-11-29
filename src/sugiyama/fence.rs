//! Coordinates across clusters (#397). Each cluster has one left and one
//! right side for all its ranks, which hug its contents (padding
//! included); in a layer, a border dummy stands for its side. A node moves
//! only as far as keeps every frame clear of non-members: past its own
//! frame's side only as far as that side may follow, which is bounded by
//! what sits beside the frame on any of its ranks.

use super::nest::chain;
use super::work::{Side, Work};

/// Width of `v` either side of its centre; a border is a line.
fn half(w: &Work, v: usize) -> f64 {
    if w.border[v].is_some() {
        0.0
    } else {
        w.w[v] / 2.0
    }
}

/// Least distance between the centres of `a` and `b`, `a` left of `b` in
/// one layer: a frame's padding inside it, `gap` everywhere else.
pub(crate) fn sep(w: &Work, a: usize, b: usize, gap: f64) -> f64 {
    let between = match (w.border[a], w.border[b]) {
        (Some((c, Side::Left)), Some((d, Side::Right))) if c == d => return 0.0,
        (Some((c, Side::Left)), _) => w.clusters[c].pad[2],
        (_, Some((c, Side::Right))) => w.clusters[c].pad[3],
        _ => gap,
    };
    half(w, a) + between + half(w, b)
}

/// Each cluster's placed sides `(left, right)`.
pub(crate) struct Fences {
    pub x: Vec<(f64, f64)>,
    gap: f64,
}

impl Fences {
    fn val(&self, w: &Work, x: &[f64], v: usize) -> f64 {
        match w.border[v] {
            Some((c, Side::Left)) => self.x[c].0,
            Some((c, Side::Right)) => self.x[c].1,
            None => x[v],
        }
    }

    fn at(w: &Work, v: usize, k: isize) -> Option<usize> {
        let i = w.pos[v].checked_add_signed(k)?;
        w.layers.get(w.rank[v])?.get(i).copied()
    }

    /// How far left cluster `c`'s left side may go.
    fn low(&self, w: &Work, x: &[f64], c: usize) -> f64 {
        let mut lo = f64::NEG_INFINITY;
        for &bl in &w.clusters[c].left {
            if let Some(q) = Self::at(w, bl, -1) {
                let base = match w.border[q] {
                    Some((p, Side::Left)) => self.low(w, x, p),
                    _ => self.val(w, x, q),
                };
                lo = lo.max(base + sep(w, q, bl, self.gap));
            }
        }
        lo
    }

    /// How far right cluster `c`'s right side may go.
    fn high(&self, w: &Work, x: &[f64], c: usize) -> f64 {
        let mut hi = f64::INFINITY;
        for &br in &w.clusters[c].right {
            if let Some(n) = Self::at(w, br, 1) {
                let base = match w.border[n] {
                    Some((p, Side::Right)) => self.high(w, x, p),
                    _ => self.val(w, x, n),
                };
                hi = hi.min(base - sep(w, br, n, self.gap));
            }
        }
        hi
    }

    /// Where node `v` (position `i` of `layer`) may go.
    pub(crate) fn bounds(&self, w: &Work, x: &[f64], layer: &[usize], i: usize) -> (f64, f64) {
        let v = layer[i];
        let lo =
            i.checked_sub(1)
                .and_then(|j| layer.get(j))
                .map_or(f64::NEG_INFINITY, |&p| match w.border[p] {
                    Some((c, Side::Left)) => self.low(w, x, c) + sep(w, p, v, self.gap),
                    _ => self.val(w, x, p) + sep(w, p, v, self.gap),
                });
        let hi = layer
            .get(i + 1)
            .map_or(f64::INFINITY, |&n| match w.border[n] {
                Some((c, Side::Right)) => self.high(w, x, c) - sep(w, v, n, self.gap),
                _ => self.val(w, x, n) - sep(w, v, n, self.gap),
            });
        (lo, hi)
    }

    /// Hug cluster `c`'s contents again.
    fn refresh(&mut self, w: &Work, x: &[f64], c: usize) {
        let f = &w.clusters[c];
        let mut lo = f64::INFINITY;
        for &bl in &f.left {
            if let Some(r) = Self::at(w, bl, 1).filter(|&r| w.border[r] != Some((c, Side::Right))) {
                lo = lo.min(self.val(w, x, r) - sep(w, bl, r, self.gap));
            }
        }
        let mut hi = f64::NEG_INFINITY;
        for &br in &f.right {
            if let Some(q) = Self::at(w, br, -1).filter(|&q| w.border[q] != Some((c, Side::Left))) {
                hi = hi.max(self.val(w, x, q) + sep(w, q, br, self.gap));
            }
        }
        if lo.is_finite() && hi.is_finite() {
            self.x[c] = (lo, hi);
        }
    }

    /// Grow cluster `c` to its least width about its contents, within the
    /// room `(lo, hi)` the legal pass left its sides.
    fn widen(&mut self, w: &Work, c: usize, (lo, hi): (f64, f64)) {
        let min = w.clusters[c].min.0;
        let (l, r) = self.x[c];
        if r - l >= min {
            return;
        }
        let mid = (l + r) / 2.0 - min / 2.0;
        let left = mid.max(lo).min(hi - min).min(l);
        self.x[c] = (left, r.max(left + min));
    }

    /// Node `v` moved: its frames follow.
    pub(crate) fn moved(&mut self, w: &Work, x: &[f64], v: usize) {
        for c in chain(w, w.cluster_of[v]) {
            self.refresh(w, x, c);
        }
    }

    /// Push nodes right, least far, until every layer keeps its order with
    /// its separations and every frame its non-members out; then hug the
    /// frames. `None` when the layers' orders contradict each other (two
    /// frames interleaving), which ordering rules out.
    pub(crate) fn legalize(w: &Work, x: &mut [f64], gap: f64) -> Option<Self> {
        let n = w.node_count();
        let var = |v: usize| match w.border[v] {
            Some((c, Side::Left)) => n + 2 * c,
            Some((c, Side::Right)) => n + 2 * c + 1,
            None => v,
        };
        let total = n + 2 * w.clusters.len();
        let mut succ: Vec<Vec<(usize, f64)>> = vec![Vec::new(); total];
        let mut indeg = vec![0usize; total];
        for layer in &w.layers {
            for pair in layer.windows(2) {
                let (a, b) = (pair[0], pair[1]);
                succ[var(a)].push((var(b), sep(w, a, b, gap)));
                indeg[var(b)] += 1;
            }
        }
        for (c, f) in w.clusters.iter().enumerate() {
            if f.range.is_some() && f.min.0 > 0.0 {
                succ[n + 2 * c].push((n + 2 * c + 1, f.min.0));
                indeg[n + 2 * c + 1] += 1;
            }
        }
        let mut lower: Vec<f64> = (0..total)
            .map(|k| {
                if k < n && w.border[k].is_none() {
                    x[k]
                } else {
                    f64::NEG_INFINITY
                }
            })
            .collect();
        let mut queue: Vec<usize> = (0..total).filter(|&k| indeg[k] == 0).collect();
        let mut head = 0;
        while let Some(&k) = queue.get(head) {
            head += 1;
            for &(s, d) in &succ[k] {
                lower[s] = lower[s].max(lower[k] + d);
                indeg[s] -= 1;
                if indeg[s] == 0 {
                    queue.push(s);
                }
            }
        }
        if queue.len() < total {
            return None;
        }
        for v in 0..n {
            if w.border[v].is_none() {
                x[v] = lower[v];
            }
        }
        let mut f = Fences {
            x: vec![(0.0, 0.0); w.clusters.len()],
            gap,
        };
        let mut order: Vec<usize> = (0..w.clusters.len()).collect();
        order.sort_by_key(|&c| std::cmp::Reverse(chain(w, Some(c)).len()));
        for c in order {
            f.refresh(w, x, c);
            f.widen(w, c, (lower[n + 2 * c], lower[n + 2 * c + 1]));
        }
        Some(f)
    }
}

#[cfg(test)]
mod tests {
    use super::super::work::Work;
    use super::super::{cycle, layer, order, Cluster, Graph, NodeId};
    use super::*;

    /// 1 → 2 → 3 with 2 in a cluster, and 4 → 5 beside it.
    fn work() -> Work {
        let nodes: Vec<NodeId> = (1..=5).collect();
        let g = Graph {
            node_size: nodes.iter().map(|&n| (n, (20.0, 10.0))).collect(),
            nodes,
            edges: vec![(1, 2), (2, 3), (4, 5)],
            clusters: vec![Cluster {
                nodes: vec![2],
                pad: [10.0, 10.0, 5.0, 5.0],
                ..Cluster::default()
            }],
            ..Graph::default()
        };
        let mut w = Work::from_input(&g).unwrap();
        super::super::nest::sanitize(&mut w);
        cycle::remove(&mut w);
        layer::assign_pinned(&mut w, &[], &[], false);
        order::minimize_crossings(&mut w, 24, false);
        w
    }

    #[test]
    fn legal_layout_keeps_frames_padded_and_clear() {
        let w = work();
        let mut x = vec![0.0; w.node_count()];
        let f = Fences::legalize(&w, &mut x, 40.0).expect("consistent orders");
        let two = w.real_idx[&2];
        let (lb, rb) = f.x[0];
        assert!((x[two] - 10.0 - 5.0 - lb).abs() < 1e-9, "left side hugs 2");
        assert!((rb - x[two] - 10.0 - 5.0).abs() < 1e-9, "right side hugs 2");
        for id in [1, 3, 4, 5] {
            let v = w.real_idx[&id];
            if w.rank[v] == w.rank[two] {
                let (l, r) = (x[v] - 10.0, x[v] + 10.0);
                assert!(r + 40.0 <= lb + 1e-9 || l >= rb + 40.0 - 1e-9, "{id} clear");
            }
        }
    }

    #[test]
    fn a_node_moves_its_frame_only_as_far_as_its_neighbours_allow() {
        let w = work();
        let mut x = vec![0.0; w.node_count()];
        let f = Fences::legalize(&w, &mut x, 40.0).expect("consistent orders");
        let two = w.real_idx[&2];
        let layer = &w.layers[w.rank[two]];
        let (lo, hi) = f.bounds(&w, &x, layer, w.pos[two]);
        assert!(lo <= x[two] && x[two] <= hi);
        let left = layer[..w.pos[two]]
            .iter()
            .filter(|&&v| w.border[v].is_none())
            .map(|&v| x[v] + 10.0)
            .fold(f64::NEG_INFINITY, f64::max);
        if left.is_finite() {
            assert!(lo - 10.0 - 5.0 >= left + 40.0 - 1e-9);
        }
    }
}
