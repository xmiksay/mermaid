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
    /// Per cluster, cached: how far its left (`.0`) and right (`.1`) side
    /// may go for what sits beside it, its parent's side aside. Cleared
    /// when something beside it moves.
    own: Vec<(Option<f64>, Option<f64>)>,
    /// Per cluster, the clusters whose left side has its right side just
    /// before it in some layer (`.0`), and whose right side has its left
    /// side just after (`.1`): those it clears when its sides move.
    next: Vec<(Vec<usize>, Vec<usize>)>,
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

    fn new(w: &Work, gap: f64) -> Self {
        let n = w.clusters.len();
        let mut next = vec![(Vec::new(), Vec::new()); n];
        for (k, f) in w.clusters.iter().enumerate() {
            for &bl in &f.left {
                if let Some((d, Side::Right)) = Self::at(w, bl, -1).and_then(|q| w.border[q]) {
                    next[d].0.push(k);
                }
            }
            for &br in &f.right {
                if let Some((d, Side::Left)) = Self::at(w, br, 1).and_then(|q| w.border[q]) {
                    next[d].1.push(k);
                }
            }
        }
        for e in &mut next {
            for l in [&mut e.0, &mut e.1] {
                l.sort_unstable();
                l.dedup();
            }
        }
        Fences {
            x: vec![(0.0, 0.0); n],
            gap,
            own: vec![(None, None); n],
            next,
        }
    }

    /// How far cluster `k`'s left side may go for what sits beside it
    /// (not its parent's side), cached.
    fn own_low(&mut self, w: &Work, x: &[f64], k: usize) -> f64 {
        if let Some(lo) = self.own[k].0 {
            return lo;
        }
        let mut lo = f64::NEG_INFINITY;
        for &bl in &w.clusters[k].left {
            if let Some(q) =
                Self::at(w, bl, -1).filter(|&q| w.border[q].is_none_or(|b| b.1 == Side::Right))
            {
                lo = lo.max(self.val(w, x, q) + sep(w, q, bl, self.gap));
            }
        }
        self.own[k].0 = Some(lo);
        lo
    }

    /// How far cluster `k`'s right side may go for what sits beside it.
    fn own_high(&mut self, w: &Work, x: &[f64], k: usize) -> f64 {
        if let Some(hi) = self.own[k].1 {
            return hi;
        }
        let mut hi = f64::INFINITY;
        for &br in &w.clusters[k].right {
            if let Some(n) =
                Self::at(w, br, 1).filter(|&n| w.border[n].is_none_or(|b| b.1 == Side::Left))
            {
                hi = hi.min(self.val(w, x, n) - sep(w, br, n, self.gap));
            }
        }
        self.own[k].1 = Some(hi);
        hi
    }

    /// How far left cluster `c`'s left side may go: past nothing beside it
    /// on any of its ranks, nor within its padding of where its parent's
    /// side may go (implied by nesting, so safe to require on every rank).
    /// Each frame up the chain is visited once (its own bound is cached),
    /// so deep nesting stays linear.
    fn low(&mut self, w: &Work, x: &[f64], c: usize) -> f64 {
        let own = self.own_low(w, x, c);
        match w.clusters[c].parent {
            Some(p) => own.max(self.low(w, x, p) + w.clusters[p].pad[2]),
            None => own,
        }
    }

    /// How far right cluster `c`'s right side may go (see [`Self::low`]).
    fn high(&mut self, w: &Work, x: &[f64], c: usize) -> f64 {
        let own = self.own_high(w, x, c);
        match w.clusters[c].parent {
            Some(p) => own.min(self.high(w, x, p) - w.clusters[p].pad[3]),
            None => own,
        }
    }

    /// Where node `v` (position `i` of `layer`) may go.
    pub(crate) fn bounds(&mut self, w: &Work, x: &[f64], layer: &[usize], i: usize) -> (f64, f64) {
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
        let (lo, hi) = (self.left_of(w, x, c), self.right_of(w, x, c));
        if lo.is_finite() && hi.is_finite() {
            self.x[c] = (lo, hi);
        }
    }

    /// Where cluster `c`'s left side hugs its contents.
    fn left_of(&self, w: &Work, x: &[f64], c: usize) -> f64 {
        let mut lo = f64::INFINITY;
        for &bl in &w.clusters[c].left {
            if let Some(r) = Self::at(w, bl, 1).filter(|&r| w.border[r] != Some((c, Side::Right))) {
                lo = lo.min(self.val(w, x, r) - sep(w, bl, r, self.gap));
            }
        }
        lo
    }

    /// Where cluster `c`'s right side hugs its contents.
    fn right_of(&self, w: &Work, x: &[f64], c: usize) -> f64 {
        let mut hi = f64::NEG_INFINITY;
        for &br in &w.clusters[c].right {
            if let Some(q) = Self::at(w, br, -1).filter(|&q| w.border[q] != Some((c, Side::Left))) {
                hi = hi.max(self.val(w, x, q) + sep(w, q, br, self.gap));
            }
        }
        hi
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

    /// Node `v` moved from `old`: its frames follow. Only a node at the
    /// end of its cluster's run in its layer can move a side; a side moves
    /// out at once, and is measured again only when the node that set it
    /// moved in. A side that did not move cannot move the parent's.
    pub(crate) fn moved(&mut self, w: &Work, x: &[f64], v: usize, old: f64) {
        // What sits just beside a frame bounds how far its side may go.
        if let Some((k, Side::Left)) = Self::at(w, v, 1).and_then(|n| w.border[n]) {
            self.own[k].0 = None;
        }
        if let Some((k, Side::Right)) = Self::at(w, v, -1).and_then(|q| w.border[q]) {
            self.own[k].1 = None;
        }
        let Some(c) = w.cluster_of[v] else {
            return;
        };
        let mut left = Self::at(w, v, -1)
            .filter(|&u| w.border[u] == Some((c, Side::Left)))
            .map(|u| {
                let d = sep(w, u, v, self.gap);
                (old - d, x[v] - d)
            });
        let mut right = Self::at(w, v, 1)
            .filter(|&u| w.border[u] == Some((c, Side::Right)))
            .map(|u| {
                let d = sep(w, v, u, self.gap);
                (old + d, x[v] + d)
            });
        let mut at = Some(c);
        while let Some(k) = at {
            if left.is_none() && right.is_none() {
                break;
            }
            let before = self.x[k];
            if let Some((was, now)) = left {
                let lo = before.0;
                if now < lo {
                    self.x[k].0 = now;
                } else if now > was && (was - lo).abs() < 1e-9 {
                    self.x[k].0 = self.left_of(w, x, k);
                }
            }
            if let Some((was, now)) = right {
                let hi = before.1;
                if now > hi {
                    self.x[k].1 = now;
                } else if now < was && (was - hi).abs() < 1e-9 {
                    self.x[k].1 = self.right_of(w, x, k);
                }
            }
            let after = self.x[k];
            let parent = w.clusters[k].parent;
            let pad = parent.map_or([0.0; 4], |p| w.clusters[p].pad);
            left = (after.0 != before.0).then(|| {
                for i in 0..self.next[k].0.len() {
                    let j = self.next[k].0[i];
                    self.own[j].0 = None;
                }
                (before.0 - pad[2], after.0 - pad[2])
            });
            right = (after.1 != before.1).then(|| {
                for i in 0..self.next[k].1.len() {
                    let j = self.next[k].1[i];
                    self.own[j].1 = None;
                }
                (before.1 + pad[3], after.1 + pad[3])
            });
            at = parent;
        }
    }

    /// Frames hugging their contents wherever those lie: the fallback when
    /// no legal placement exists.
    pub(crate) fn hull(w: &Work, x: &[f64], gap: f64) -> Self {
        let mut f = Fences::new(w, gap);
        let mut order: Vec<usize> = (0..w.clusters.len()).collect();
        order.sort_by_key(|&c| std::cmp::Reverse(chain(w, Some(c)).len()));
        for c in order {
            f.refresh(w, x, c);
        }
        f
    }

    /// Push nodes right, least far, until every layer keeps its order with
    /// its separations and every frame its non-members out; then hug the
    /// frames. `None` when the layers' orders contradict each other (two
    /// frames interleaving), which ordering rules out.
    pub(crate) fn legalize(w: &Work, x: &mut [f64], gap: f64) -> Option<Self> {
        tighten(w, x, gap);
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
        let mut f = Fences::new(w, gap);
        let mut order: Vec<usize> = (0..w.clusters.len()).collect();
        order.sort_by_key(|&c| std::cmp::Reverse(chain(w, Some(c)).len()));
        for c in order {
            f.refresh(w, x, c);
            f.widen(w, c, (lower[n + 2 * c], lower[n + 2 * c + 1]));
        }
        Some(f)
    }
}

/// Close up wide gaps between neighbours of one cluster in a layer: two
/// members pulled apart by far-off neighbours (zone-3's Runner and Probe)
/// would otherwise stretch their frame round empty space. A gap wider than
/// two node gaps shrinks to that, both sides moving in by half the excess.
fn tighten(w: &Work, x: &mut [f64], gap: f64) {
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

#[cfg(test)]
mod tests;
