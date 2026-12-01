//! Clusters laid out on their own (#397), as Mermaid does: a cluster no edge
//! crosses — or one whose local direction runs across the diagram's — is laid
//! out by itself (its own clusters recursively), then placed as one node the
//! size of its frame. Every other cluster takes part in the compound layout
//! (`nest`). An edge crossing into a transposed cluster is routed to its block
//! and then on to its node.

use std::collections::{HashMap, HashSet};

use super::{Cluster, Graph, Layout, LayoutConfig, LayoutError, NodeId};

pub(crate) use place::entry;
use place::{expand, mirror_x, swap_axes};

mod place;

type Pt = (f64, f64);

/// The clusters as a tree: sanitised parents, each node's cluster.
struct Tree {
    parent: Vec<Option<usize>>,
    of: HashMap<NodeId, usize>,
}

impl Tree {
    fn new(g: &Graph) -> Self {
        let n = g.clusters.len();
        let mut parent: Vec<Option<usize>> = g
            .clusters
            .iter()
            .enumerate()
            .map(|(c, cl)| cl.parent.filter(|&p| p < n && p != c))
            .collect();
        for c in 0..n {
            let (mut at, mut steps) = (parent[c], 0);
            while let Some(p) = at {
                steps += 1;
                if p == c || steps > n {
                    parent[c] = None;
                    break;
                }
                at = parent[p];
            }
        }
        let mut of = HashMap::new();
        for (c, cl) in g.clusters.iter().enumerate() {
            for &id in &cl.nodes {
                of.insert(id, c);
            }
        }
        Tree { parent, of }
    }

    /// Whether node `id` lies in cluster `c`, nested or not.
    fn inside(&self, id: NodeId, c: usize) -> bool {
        let mut at = self.of.get(&id).copied();
        while let Some(k) = at {
            if k == c {
                return true;
            }
            at = self.parent[k];
        }
        false
    }

    fn within(&self, mut k: usize, c: usize) -> bool {
        loop {
            if k == c {
                return true;
            }
            match self.parent[k] {
                Some(p) => k = p,
                None => return false,
            }
        }
    }
}

/// Lay `g` out, clusters and all.
pub(crate) fn layout(g: &Graph, cfg: &LayoutConfig) -> Result<Layout, LayoutError> {
    if g.clusters.is_empty() {
        return super::layout_core(g, cfg);
    }
    let t = Tree::new(g);
    let n = g.clusters.len();
    let block = blocks_of(g, &t);
    // Outermost blocks only: a block lays out what it holds itself.
    let tops: Vec<usize> = (0..n)
        .filter(|&c| block[c] && !ancestors(&t, c).any(|a| block[a]))
        .collect();
    if tops.is_empty() {
        return super::layout_core(g, cfg);
    }
    let mut next = g
        .nodes
        .iter()
        .copied()
        .max()
        .map_or(0, |m| m.saturating_add(1));
    let mut placed: Vec<Placed> = Vec::with_capacity(tops.len());
    for &b in &tops {
        let id = next;
        next = next.checked_add(1).ok_or(LayoutError::DuplicateNode(id))?;
        placed.push(Placed::lay(g, &t, b, id, cfg)?);
    }
    let block_of = |id: NodeId| placed.iter().position(|p| t.inside(id, p.cluster));
    // The parent graph: each block one node where its first node was.
    let mut parent = Graph::default();
    let mut seen = HashSet::new();
    parent.gap_room.clone_from(&g.gap_room);
    for &id in &g.nodes {
        match block_of(id) {
            Some(k) => {
                // A block takes the first rank its nodes were given.
                if let Some(&r) = g.rank.get(&id) {
                    let at = parent.rank.entry(placed[k].id).or_insert(r);
                    *at = (*at).min(r);
                }
                if seen.insert(k) {
                    parent.nodes.push(placed[k].id);
                    let (s, m) = (placed[k].size, placed[k].margin);
                    parent.node_size.insert(placed[k].id, (s.0 + m, s.1));
                }
            }
            None => {
                parent.nodes.push(id);
                if let Some(&r) = g.rank.get(&id) {
                    parent.rank.insert(id, r);
                }
                if let Some(&s) = g.node_size.get(&id) {
                    parent.node_size.insert(id, s);
                }
            }
        }
    }
    let map = |id: NodeId| block_of(id).map_or(id, |k| placed[k].id);
    let mut kept: Vec<usize> = Vec::new();
    for (i, &(u, v)) in g.edges.iter().enumerate() {
        if block_of(u).is_some() && block_of(u) == block_of(v) {
            continue;
        }
        let (a, b) = (map(u), map(v));
        if let Some(&s) = g.edge_label.get(&i) {
            parent.edge_label.insert(parent.edges.len(), s);
        }
        parent.edges.push((a, b));
        kept.push(i);
    }
    let rest: Vec<usize> = (0..n)
        .filter(|&c| !tops.iter().any(|&b| t.within(c, b)))
        .collect();
    let index: HashMap<usize, usize> = rest.iter().enumerate().map(|(k, &c)| (c, k)).collect();
    parent.cluster_ends = remap_ends(g, &kept, &index);
    parent.clusters = rest
        .iter()
        .map(|&c| {
            let mut nodes: Vec<NodeId> = g.clusters[c]
                .nodes
                .iter()
                .copied()
                .filter(|id| t.of.get(id) == Some(&c))
                .collect();
            nodes.extend(
                placed
                    .iter()
                    .filter(|p| t.parent[p.cluster] == Some(c))
                    .map(|p| p.id),
            );
            Cluster {
                parent: t.parent[c].and_then(|p| index.get(&p).copied()),
                nodes,
                ..g.clusters[c].clone()
            }
        })
        .collect();
    let pl = super::layout_core(&parent, cfg)?;
    Ok(expand(g, &t, &placed, &pl, &kept, &rest))
}

/// Per cluster of `g`, whether it is laid out on its own (at whatever
/// depth): it holds nodes, and no edge crosses its frame or its local
/// direction runs across the diagram's.
pub(crate) fn laid_apart(g: &Graph) -> Vec<bool> {
    blocks_of(g, &Tree::new(g))
}

fn blocks_of(g: &Graph, t: &Tree) -> Vec<bool> {
    let crossed = |c: usize| {
        g.edges
            .iter()
            .any(|&(u, v)| t.inside(u, c) != t.inside(v, c))
    };
    (0..g.clusters.len())
        .map(|c| {
            let has_nodes = g.nodes.iter().any(|&id| t.inside(id, c));
            has_nodes && (g.clusters[c].transpose || !crossed(c))
        })
        .collect()
}

/// `g`'s cluster ends for the edges `kept` (by new index), clusters renamed
/// by `index`.
fn remap_ends(
    g: &Graph,
    kept: &[usize],
    index: &HashMap<usize, usize>,
) -> HashMap<usize, [Option<usize>; 2]> {
    kept.iter()
        .enumerate()
        .filter_map(|(j, i)| {
            let ends = g.cluster_ends.get(i)?;
            Some((j, ends.map(|c| c.and_then(|c| index.get(&c).copied()))))
        })
        .collect()
}

fn ancestors(t: &Tree, c: usize) -> impl Iterator<Item = usize> + '_ {
    std::iter::successors(t.parent[c], move |&p| t.parent[p])
}

/// One block, laid out on its own.
struct Placed {
    cluster: usize,
    id: NodeId,
    size: Pt,
    inner: Layout,
    /// The block's edges, by input edge index.
    edges: Vec<usize>,
    /// Where the inner layout's content starts, inside the padding.
    origin: Pt,
    pad: [f64; 4],
    /// Room the block keeps clear past its frame's right side.
    margin: f64,
}

impl Placed {
    fn lay(
        g: &Graph,
        t: &Tree,
        b: usize,
        id: NodeId,
        cfg: &LayoutConfig,
    ) -> Result<Self, LayoutError> {
        let flip = g.clusters[b].transpose;
        let sw = |p: Pt| if flip { (p.1, p.0) } else { p };
        let mut sub = Graph::default();
        for &v in g.nodes.iter().filter(|&&v| t.inside(v, b)) {
            sub.nodes.push(v);
            if let Some(&r) = g.rank.get(&v) {
                sub.rank.insert(v, r);
            }
            if let Some(&s) = g.node_size.get(&v) {
                sub.node_size.insert(v, sw(s));
            }
        }
        sub.gap_room.clone_from(&g.gap_room);
        let mut edges = Vec::new();
        for (i, &(u, v)) in g.edges.iter().enumerate() {
            if t.inside(u, b) && t.inside(v, b) {
                if let Some(&s) = g.edge_label.get(&i) {
                    sub.edge_label.insert(sub.edges.len(), sw(s));
                }
                sub.edges.push((u, v));
                edges.push(i);
            }
        }
        let inner_cl: Vec<usize> = (0..g.clusters.len())
            .filter(|&c| c != b && t.within(c, b))
            .collect();
        let index: HashMap<usize, usize> =
            inner_cl.iter().enumerate().map(|(k, &c)| (c, k)).collect();
        sub.cluster_ends = remap_ends(g, &edges, &index);
        sub.clusters = inner_cl
            .iter()
            .map(|&c| {
                let cl = &g.clusters[c];
                let p = cl.pad;
                Cluster {
                    parent: t.parent[c].and_then(|p| index.get(&p).copied()),
                    nodes: cl
                        .nodes
                        .iter()
                        .copied()
                        .filter(|v| t.of.get(v) == Some(&c))
                        .collect(),
                    pad: if flip { [p[2], p[3], p[0], p[1]] } else { p },
                    transpose: cl.transpose != flip,
                    min: sw(cl.min),
                    mirror: cl.mirror,
                    lean: if flip { None } else { cl.lean },
                    margin: cl.margin,
                }
            })
            .collect();
        let mut inner = layout(&sub, cfg)?;
        if flip {
            swap_axes(&mut inner);
            if g.clusters[b].mirror {
                mirror_x(&mut inner);
            }
        }
        let mut lo = (f64::INFINITY, f64::INFINITY);
        let mut hi = (f64::NEG_INFINITY, f64::NEG_INFINITY);
        let mut grow = |p: Pt, s: Pt| {
            lo = (lo.0.min(p.0 - s.0 / 2.0), lo.1.min(p.1 - s.1 / 2.0));
            hi = (hi.0.max(p.0 + s.0 / 2.0), hi.1.max(p.1 + s.1 / 2.0));
        };
        for (v, &p) in &inner.node_pos {
            grow(p, g.node_size.get(v).copied().unwrap_or((0.0, 0.0)));
        }
        for b in inner.cluster_box.iter().flatten() {
            grow(
                ((b[0] + b[2]) / 2.0, (b[1] + b[3]) / 2.0),
                (b[2] - b[0], b[3] - b[1]),
            );
        }
        let routes = inner
            .edge_polylines
            .iter()
            .chain(inner.edge_points.values());
        for &p in routes.flatten() {
            grow(p, (0.0, 0.0));
        }
        for (j, l) in inner.edge_labels.iter().enumerate() {
            if let (Some(l), Some(i)) = (l, edges.get(j)) {
                grow(l.center, g.edge_label.get(i).copied().unwrap_or((0.0, 0.0)));
            }
        }
        if !lo.0.is_finite() {
            (lo, hi) = ((0.0, 0.0), (0.0, 0.0));
        }
        let pad = g.clusters[b].pad;
        let fit = (hi.0 - lo.0 + pad[2] + pad[3], hi.1 - lo.1 + pad[0] + pad[1]);
        let min = g.clusters[b].min;
        let size = (fit.0.max(min.0), fit.1.max(min.1));
        // Content centred in a frame grown for its title.
        let lo = (lo.0 - (size.0 - fit.0) / 2.0, lo.1 - (size.1 - fit.1) / 2.0);
        Ok(Placed {
            cluster: b,
            id,
            size,
            inner,
            edges,
            origin: lo,
            pad,
            margin: g.clusters[b].margin,
        })
    }

    /// The centre of the block's frame, its node centred on `c` (the node
    /// also holds the room past the frame's right side).
    fn frame_centre(&self, c: Pt) -> Pt {
        (c.0 - self.margin / 2.0, c.1)
    }

    /// The inner layout's offset once the block's frame is centred on `c`.
    fn offset(&self, c: Pt) -> Pt {
        (
            c.0 - self.size.0 / 2.0 + self.pad[2] - self.origin.0,
            c.1 - self.size.1 / 2.0 + self.pad[0] - self.origin.1,
        )
    }
}

#[cfg(test)]
mod tests;
