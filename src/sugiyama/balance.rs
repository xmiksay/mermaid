//! Ranks for a compound layout (#397). Longest-path ranking leaves a source
//! on the first rank however far its targets sit, which stretches any frame
//! holding it across every rank between. As dagre's network simplex does on
//! its nesting graph, this shortens the edges and the frames' rank spans
//! instead: it moves a node together with everything a one-rank edge ties
//! it to, a rank at a time, while that lowers the total.

use super::nest::chain;
use super::work::Work;

/// What one rank of a frame's span costs against one rank of edge length:
/// keeping a cluster's members together beats a slightly shorter edge.
const SPAN: i64 = 2;
/// Moves tried per node before giving up on further gains.
const PASSES: usize = 32;

/// Shorten edges and frame spans by shifting tight groups of nodes; nodes in
/// `fixed` (pinned ones) never move.
pub(crate) fn balance(w: &mut Work, fixed: &[usize]) {
    let n = w.node_count();
    let mut is_fixed = vec![false; n];
    for &v in fixed {
        if let Some(f) = is_fixed.get_mut(v) {
            *f = true;
        }
    }
    let chains: Vec<Vec<usize>> = (0..n).map(|v| chain(w, w.cluster_of[v])).collect();
    let mut members: Vec<Vec<usize>> = vec![Vec::new(); w.clusters.len()];
    for (v, ch) in chains.iter().enumerate() {
        for &c in ch {
            members[c].push(v);
        }
    }
    let mut g = Group {
        mark: vec![0; n],
        stamp: 0,
        nodes: Vec::new(),
    };
    for _ in 0..PASSES {
        let mut moved = false;
        for v in 0..n {
            for dir in [1i64, -1] {
                g.tight(w, v, dir);
                if g.nodes.iter().any(|&u| is_fixed[u]) {
                    continue;
                }
                if dir < 0 && g.nodes.iter().any(|&u| w.rank[u] == 0) {
                    continue;
                }
                if g.gain(w, dir, &chains, &members) > 0 {
                    for &u in &g.nodes {
                        w.rank[u] = w.rank[u].saturating_add_signed(dir as isize);
                    }
                    moved = true;
                }
            }
        }
        if !moved {
            break;
        }
    }
    if let Some(low) = w.rank.iter().copied().min() {
        for r in &mut w.rank {
            *r -= low;
        }
    }
}

/// The group a move takes along, marked by `stamp` in `mark` so it is
/// collected and tested without clearing per node.
struct Group {
    mark: Vec<u32>,
    stamp: u32,
    nodes: Vec<usize>,
}

impl Group {
    fn inside(&self, v: usize) -> bool {
        self.mark[v] == self.stamp
    }

    /// `v` and every node a one-rank edge ties to it in direction `dir`
    /// (later for `1`): what has to move with it.
    fn tight(&mut self, w: &Work, v: usize, dir: i64) {
        self.stamp = self.stamp.wrapping_add(1);
        if self.stamp == 0 {
            self.mark.fill(0);
            self.stamp = 1;
        }
        self.nodes.clear();
        self.nodes.push(v);
        self.mark[v] = self.stamp;
        let mut head = 0;
        while let Some(&u) = self.nodes.get(head) {
            head += 1;
            let edges = if dir > 0 { &w.out_e[u] } else { &w.in_e[u] };
            for &e in edges {
                let x = if dir > 0 {
                    w.edges[e].dst
                } else {
                    w.edges[e].src
                };
                if !self.inside(x) && w.rank[x].abs_diff(w.rank[u]) == 1 {
                    self.mark[x] = self.stamp;
                    self.nodes.push(x);
                }
            }
        }
    }

    /// How much shifting the group by `dir` ranks lowers the total edge
    /// length plus weighted frame spans.
    fn gain(&self, w: &Work, dir: i64, chains: &[Vec<usize>], members: &[Vec<usize>]) -> i64 {
        let mut g = 0i64;
        for &u in &self.nodes {
            for &e in &w.out_e[u] {
                if !self.inside(w.edges[e].dst) {
                    g += dir;
                }
            }
            for &e in &w.in_e[u] {
                if !self.inside(w.edges[e].src) {
                    g -= dir;
                }
            }
        }
        let mut touched: Vec<usize> = self
            .nodes
            .iter()
            .flat_map(|&u| chains[u].iter().copied())
            .collect();
        touched.sort_unstable();
        touched.dedup();
        for c in touched {
            let (mut before, mut after) = ((i64::MAX, i64::MIN), (i64::MAX, i64::MIN));
            for &u in &members[c] {
                let r = w.rank[u] as i64;
                let s = if self.inside(u) { r + dir } else { r };
                before = (before.0.min(r), before.1.max(r));
                after = (after.0.min(s), after.1.max(s));
            }
            g += SPAN * ((before.1 - before.0) - (after.1 - after.0));
        }
        g
    }
}

#[cfg(test)]
mod tests {
    use super::super::work::Work;
    use super::super::{Cluster, Graph, NodeId};
    use super::*;

    fn ranked(edges: &[(NodeId, NodeId)], clusters: Vec<Cluster>) -> Work {
        let nodes: Vec<NodeId> = (1..=6).collect();
        let g = Graph {
            node_size: nodes.iter().map(|&v| (v, (10.0, 10.0))).collect(),
            nodes,
            edges: edges.to_vec(),
            clusters,
            ..Graph::default()
        };
        let mut w = Work::from_input(&g).unwrap();
        super::super::cycle::remove(&mut w);
        // Longest path, as the layering does before balancing.
        for _ in 0..6 {
            for e in w.edges.clone() {
                w.rank[e.dst] = w.rank[e.dst].max(w.rank[e.src] + 1);
            }
        }
        w
    }

    #[test]
    fn a_source_moves_next_to_its_targets_with_what_hangs_off_it() {
        // 1 → 2 → 3 → 4, and 5 → {6, 4}: 5 and 6 sit by 4, not on rank 0.
        let mut w = ranked(&[(1, 2), (2, 3), (3, 4), (5, 6), (5, 4)], Vec::new());
        balance(&mut w, &[]);
        let r = |id: NodeId| w.rank[w.real_idx[&id]];
        assert_eq!(r(5) + 1, r(4));
        assert_eq!(r(6), r(4));
    }

    #[test]
    fn cluster_members_draw_together() {
        // 1 → 2 → 3 → 4; 5 → 4 and 6 → 2, with {5, 6} one cluster: the
        // cluster's span outweighs one rank of edge.
        let cl = Cluster {
            nodes: vec![5, 6],
            ..Cluster::default()
        };
        let mut w = ranked(&[(1, 2), (2, 3), (3, 4), (5, 4), (6, 2)], vec![cl]);
        balance(&mut w, &[]);
        let r = |id: NodeId| w.rank[w.real_idx[&id]];
        assert!(r(5).abs_diff(r(6)) <= 1, "{} {}", r(5), r(6));
    }
}
