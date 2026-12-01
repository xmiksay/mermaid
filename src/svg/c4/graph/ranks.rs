//! Ranks worked out level by level (#400): each boundary is ranked inside
//! first, then takes part in its parent's ranking as one item as many ranks
//! deep as it needs. Two items joined by a relation never share a rank, so
//! a boundary's neighbours sit above or below its frame, never pulled level
//! beside it with long sideways runs — as a boundary laid out as one block
//! did before, with the compound layout still free to order and place.

use std::collections::HashMap;

use super::model::Item;

/// The nesting, as ranking needs it: each item's parent cluster (`None`
/// the root).
pub(super) struct Nest {
    /// The cluster holding each node (shapes, then frame-holding points).
    pub node_in: Vec<Option<usize>>,
    /// The cluster holding each boundary.
    pub frame_in: Vec<Option<usize>>,
}

impl Nest {
    fn parent(&self, item: Item) -> Option<usize> {
        match item {
            Item::Leaf(v) => self.node_in.get(v).copied().flatten(),
            Item::Frame(f) => self.frame_in.get(f).copied().flatten(),
        }
    }

    /// Clusters from node `v` outwards, ending with the root (`None`).
    fn chain(&self, v: usize) -> Vec<Option<usize>> {
        let mut out = vec![self.parent(Item::Leaf(v))];
        while let Some(Some(c)) = out.last().copied() {
            if out.len() > self.frame_in.len() + 1 {
                break;
            }
            out.push(self.parent(Item::Frame(c)));
        }
        out
    }

    /// The item directly inside `level` on node `v`'s way out.
    fn item_at(&self, v: usize, level: Option<usize>) -> Item {
        let mut item = Item::Leaf(v);
        for _ in 0..=self.frame_in.len() {
            let p = self.parent(item);
            if p == level {
                break;
            }
            match p {
                Some(c) => item = Item::Frame(c),
                None => break,
            }
        }
        item
    }

    /// Every node's rank, given `edges` (node pairs, each laid out
    /// downwards); empty when the levels' item graphs are not acyclic.
    pub fn ranks(&self, edges: &[(usize, usize)]) -> HashMap<usize, usize> {
        let mut levels: HashMap<Option<usize>, Vec<(Item, Item)>> = HashMap::new();
        for &(u, v) in edges {
            let up = self.chain(u);
            let Some(&level) = self.chain(v).iter().find(|c| up.contains(c)) else {
                continue;
            };
            let (a, b) = (self.item_at(u, level), self.item_at(v, level));
            if a != b {
                levels.entry(level).or_default().push((a, b));
            }
        }
        let mut children: HashMap<Option<usize>, Vec<Item>> = HashMap::new();
        for v in 0..self.node_in.len() {
            children
                .entry(self.parent(Item::Leaf(v)))
                .or_default()
                .push(Item::Leaf(v));
        }
        for f in 0..self.frame_in.len() {
            children
                .entry(self.parent(Item::Frame(f)))
                .or_default()
                .push(Item::Frame(f));
        }
        // Children have larger indices than their parents: innermost first.
        let mut offset: HashMap<Item, usize> = HashMap::new();
        let mut span: HashMap<Item, usize> = HashMap::new();
        let order: Vec<Option<usize>> = (0..self.frame_in.len())
            .rev()
            .map(Some)
            .chain([None])
            .collect();
        for level in order {
            let items = children.get(&level).cloned().unwrap_or_default();
            let deep = |i: &Item| span.get(i).copied().unwrap_or(1);
            let Some(at) = rank_level(&items, levels.get(&level).map_or(&[], Vec::as_slice), deep)
            else {
                return HashMap::new();
            };
            let total = items
                .iter()
                .zip(&at)
                .map(|(i, &r)| r + deep(i))
                .max()
                .unwrap_or(1);
            if let Some(c) = level {
                span.insert(Item::Frame(c), total.max(1));
            }
            for (&i, r) in items.iter().zip(at) {
                offset.insert(i, r);
            }
        }
        (0..self.node_in.len())
            .map(|v| {
                let mut r = offset.get(&Item::Leaf(v)).copied().unwrap_or(0);
                for c in self.chain(v).into_iter().flatten() {
                    r += offset.get(&Item::Frame(c)).copied().unwrap_or(0);
                }
                (v, r)
            })
            .collect()
    }
}

/// Ranks of `items` within their level: longest path over `edges`, an item
/// `deep` ranks deep; then every source pulled down to just above its
/// nearest successor. `None` on a cycle.
fn rank_level(
    items: &[Item],
    edges: &[(Item, Item)],
    deep: impl Fn(&Item) -> usize,
) -> Option<Vec<usize>> {
    let n = items.len();
    let at = |i: Item| items.iter().position(|&x| x == i);
    let pairs: Vec<(usize, usize)> = edges
        .iter()
        .filter_map(|&(a, b)| Some((at(a)?, at(b)?)))
        .collect();
    let mut indeg = vec![0usize; n];
    for &(_, b) in &pairs {
        indeg[b] += 1;
    }
    let mut topo: Vec<usize> = (0..n).filter(|&i| indeg[i] == 0).collect();
    let mut k = 0;
    while k < topo.len() {
        let a = topo[k];
        k += 1;
        for &(x, b) in &pairs {
            if x == a {
                indeg[b] -= 1;
                if indeg[b] == 0 {
                    topo.push(b);
                }
            }
        }
    }
    if topo.len() < n {
        return None;
    }
    let mut rank = vec![0usize; n];
    for &a in &topo {
        for &(x, b) in &pairs {
            if x == a {
                rank[b] = rank[b].max(rank[a] + deep(&items[a]));
            }
        }
    }
    for &a in topo.iter().rev() {
        let fed = pairs.iter().any(|&(_, b)| b == a);
        let nearest = pairs
            .iter()
            .filter(|&&(x, _)| x == a)
            .map(|&(_, b)| rank[b])
            .min();
        if let (false, Some(r)) = (fed, nearest) {
            rank[a] = rank[a].max(r.saturating_sub(deep(&items[a])));
        }
    }
    Some(rank)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_boundary_takes_its_whole_depth_and_its_neighbours_sit_past_it() {
        // Frame 0 holds 0 -> 1 (two ranks deep); 2 feeds 0, 1 feeds 3.
        let nest = Nest {
            node_in: vec![Some(0), Some(0), None, None],
            frame_in: vec![None],
        };
        let r = nest.ranks(&[(0, 1), (2, 0), (1, 3)]);
        assert_eq!((r[&2], r[&0], r[&1], r[&3]), (0, 1, 2, 3));
    }

    #[test]
    fn a_source_sits_just_above_what_it_feeds() {
        // 0 -> 1 -> 2 -> 3, and 4 feeds only 3.
        let nest = Nest {
            node_in: vec![None; 5],
            frame_in: vec![],
        };
        let r = nest.ranks(&[(0, 1), (1, 2), (2, 3), (4, 3)]);
        assert_eq!(r[&4], 2);
    }

    #[test]
    fn a_cycle_leaves_ranking_to_the_layout() {
        let nest = Nest {
            node_in: vec![None; 2],
            frame_in: vec![],
        };
        assert!(nest.ranks(&[(0, 1), (1, 0)]).is_empty());
    }
}
