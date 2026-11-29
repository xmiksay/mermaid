//! Sugiyama-style layered graph layout.
//!
//! Input: directed graph (cycles allowed) plus node sizes.
//! Output: (x, y) per node and waypoint polyline per edge.
//!
//! Pipeline:
//! 1. cycle removal (DFS back-edge reversal)
//! 2. layer assignment (longest path), a label row in every rank gap a
//!    labelled edge crosses, dummy node insertion (a labelled edge's dummy in
//!    its label row is sized to the label)
//! 3. crossing minimization (barycenter sweep)
//! 4. horizontal coordinate assignment
//! 5. edge routing (collect dummy positions as waypoints)

use std::collections::{HashMap, HashSet};
use thiserror::Error;

pub type NodeId = u32;

#[derive(Debug, Clone, Default)]
pub struct Graph {
    pub nodes: Vec<NodeId>,
    pub edges: Vec<(NodeId, NodeId)>,
    pub node_size: HashMap<NodeId, (f64, f64)>,
    /// Label size `(w, h)` per edge index. A labelled edge gets a dummy of
    /// that size in a label row between two ranks; a labelled self-loop gets
    /// room beside its node. Edges without an entry reserve nothing.
    pub edge_label: HashMap<usize, (f64, f64)>,
    /// Subgraph frames (#397). A node belongs to the last cluster listing
    /// it. Empty: the plain layered layout.
    pub clusters: Vec<Cluster>,
    /// Edges laid out to a node standing in for a cluster, by edge index:
    /// the cluster at each end, `[from, to]`. Such an edge is cut at the
    /// frame, so it gets no dummies inside it.
    pub cluster_ends: HashMap<usize, [Option<usize>; 2]>,
}

/// One subgraph frame: its parent (an index into [`Graph::clusters`]), its
/// direct member nodes and the frame's padding in layout space.
#[derive(Debug, Clone, Default)]
pub struct Cluster {
    pub parent: Option<usize>,
    pub nodes: Vec<NodeId>,
    /// Room between the frame and what it holds: `[top, bottom, left,
    /// right]` in layout space (a title band goes into one of them).
    pub pad: [f64; 4],
    /// Lay the cluster out on its own with the flow axis swapped (a local
    /// direction across the diagram's), relative to the whole diagram.
    pub transpose: bool,
    /// With `transpose`: run the cluster's flow the other way across.
    pub mirror: bool,
    /// The least frame size `(w, h)` in layout space: room for its title.
    pub min: (f64, f64),
    /// Where a frame narrower than its least width grows: to the right
    /// (`Some(true)`), the left (`Some(false)`), else both ways alike, its
    /// contents centred.
    pub lean: Option<bool>,
    /// Room kept clear past the frame's right side in layout space: for
    /// loops from the frame back to itself.
    pub margin: f64,
}

/// Where a labelled edge's label sits: waypoint `at` of its polyline.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EdgeLabel {
    pub at: usize,
    pub center: (f64, f64),
}

/// A route's key: its ends, plus the edge index for a labelled edge (which
/// keeps its own route through its label, apart from parallel edges).
pub type RouteKey = (NodeId, NodeId, Option<usize>);

#[derive(Debug, Clone, Default)]
pub struct Layout {
    pub node_pos: HashMap<NodeId, (f64, f64)>,
    /// Polyline per original edge, including endpoints (in user-given direction).
    pub edge_points: HashMap<(NodeId, NodeId), Vec<(f64, f64)>>,
    /// Polyline per input edge *index* (same order as `Graph::edges`), without
    /// the opposite-pair bow: parallel edges between one pair of nodes each
    /// keep their own dummy chain here, where `edge_points` collapses them.
    /// Empty for an unlabelled self-loop.
    pub edge_polylines: Vec<Vec<(f64, f64)>>,
    /// Per input edge index: where its label sits, for a labelled edge.
    /// Labelled edges are left out of `edge_points`.
    pub edge_labels: Vec<Option<EdgeLabel>>,
    /// Per input edge index: whether it keeps a route of its own in
    /// [`Layout::routes`] — a labelled edge. (Unlabelled parallel edges
    /// still share one polyline in `edge_points`, as before.)
    pub own_route: Vec<bool>,
    /// Per input cluster: its frame `[x0, y0, x1, y1]`, padding included;
    /// `None` for a cluster without nodes.
    pub cluster_box: Vec<Option<[f64; 4]>>,
    pub width: f64,
    pub height: f64,
}

impl Layout {
    /// The key edge `i` from `u` to `v` is routed under in [`Layout::routes`].
    pub fn route_key(&self, i: usize, u: NodeId, v: NodeId) -> RouteKey {
        (
            u,
            v,
            self.own_route.get(i).copied().unwrap_or(false).then_some(i),
        )
    }

    /// Every route: `edge_points` under `(u, v, None)`, and each edge with
    /// a route of its own under `(u, v, Some(i))`.
    pub fn routes(&self, edges: &[(NodeId, NodeId)]) -> HashMap<RouteKey, Vec<(f64, f64)>> {
        let mut out: HashMap<RouteKey, Vec<(f64, f64)>> = self
            .edge_points
            .iter()
            .map(|(&(u, v), p)| ((u, v, None), p.clone()))
            .collect();
        for (i, &(u, v)) in edges.iter().enumerate() {
            if let (Some(true), Some(p)) = (self.own_route.get(i), self.edge_polylines.get(i)) {
                out.insert((u, v, Some(i)), p.clone());
            }
        }
        out
    }

    pub fn label(&self, i: usize) -> Option<EdgeLabel> {
        self.edge_labels.get(i).copied().flatten()
    }

    /// The label point of edge `i` on its `route` as a renderer has moved it:
    /// still the label waypoint unless the route was rebuilt (a different
    /// number of points).
    pub fn label_on(&self, i: usize, route: &[(f64, f64)]) -> Option<(f64, f64)> {
        let l = self.label(i)?;
        let n = self.edge_polylines.get(i)?.len();
        (route.len() == n)
            .then(|| route.get(l.at).copied())
            .flatten()
    }
}

#[derive(Debug, Clone)]
pub struct LayoutConfig {
    pub layer_gap: f64,
    pub node_gap: f64,
    pub max_crossing_iter: usize,
    pub max_coord_iter: usize,
    /// Pull every source (a node with no in-edges) down to just above its
    /// nearest successor instead of leaving it on the first layer, so a
    /// source feeding a deep node doesn't drag a long edge across the
    /// whole diagram.
    pub pull_sources: bool,
    /// After the barycenter sweeps, swap adjacent nodes in a layer while
    /// that removes crossings (the classic "transpose" refinement).
    pub transpose: bool,
}

impl Default for LayoutConfig {
    fn default() -> Self {
        Self {
            layer_gap: 80.0,
            node_gap: 40.0,
            max_crossing_iter: 24,
            max_coord_iter: 24,
            pull_sources: false,
            transpose: false,
        }
    }
}

#[derive(Error, Debug, PartialEq)]
pub enum LayoutError {
    #[error("unknown node id {0}")]
    UnknownNode(NodeId),
    #[error("missing size for node {0}")]
    MissingSize(NodeId),
    #[error("duplicate node id {0}")]
    DuplicateNode(NodeId),
    #[error("pinned node {0} has an edge pointing into its pinned side")]
    PinnedAgainstEdge(NodeId),
}

mod balance;
mod blocks;
pub(crate) use blocks::entry as box_entry;
mod coord;
mod cycle;
mod fence;
mod labels;
pub use labels::loop_face;
mod layer;
mod nest;
mod nest_order;
mod order;
mod route;
mod work;

#[cfg(test)]
mod tests;

/// Nodes forced onto the outermost layers: `first` onto a dedicated layer
/// above every other node, `last` onto one below every other node. Lets a
/// caller anchor "port" nodes at a cluster's border so edges leaving the
/// cluster are routed through its layers instead of through its nodes.
/// A pinned node may only have edges pointing away from the pinned side
/// (`first`: out-edges only, `last`: in-edges only); `layout_pinned`
/// rejects anything else with [`LayoutError::PinnedAgainstEdge`]. Checking
/// the input is enough: such a node is a pure source/sink, so it lies on no
/// cycle and cycle removal never reverses one of its edges.
///
/// `order` fixes the left-to-right order of pinned nodes: a pinned layer
/// whose nodes all have a key is sorted by it and left alone by crossing
/// minimisation, which then arranges everything else around it.
#[derive(Debug, Clone, Default)]
pub struct LayerPins {
    pub first: Vec<NodeId>,
    pub last: Vec<NodeId>,
    pub order: HashMap<NodeId, f64>,
}

pub fn layout_with(g: &Graph, cfg: &LayoutConfig) -> Result<Layout, LayoutError> {
    layout_pinned(g, cfg, &LayerPins::default())
}

/// Lay `g` out with `pins`. Clusters no edge crosses (and transposed ones)
/// are laid out on their own first; pins must then name nodes outside them.
pub fn layout_pinned(
    g: &Graph,
    cfg: &LayoutConfig,
    pins: &LayerPins,
) -> Result<Layout, LayoutError> {
    blocks::layout(g, cfg, pins)
}

/// The layered layout proper, every cluster laid out compound.
fn layout_core(g: &Graph, cfg: &LayoutConfig, pins: &LayerPins) -> Result<Layout, LayoutError> {
    let mut w = work::Work::from_input(g)?;
    nest::sanitize(&mut w);
    let first = pin_indices(&w, &pins.first)?;
    let last = pin_indices(&w, &pins.last)?;
    let (first_ids, last_ids): (HashSet<NodeId>, HashSet<NodeId>) = (
        pins.first.iter().copied().collect(),
        pins.last.iter().copied().collect(),
    );
    for &(u, v) in &g.edges {
        if first_ids.contains(&v) {
            return Err(LayoutError::PinnedAgainstEdge(v));
        }
        if last_ids.contains(&u) {
            return Err(LayoutError::PinnedAgainstEdge(u));
        }
    }
    for (id, &key) in &pins.order {
        let i = *w.real_idx.get(id).ok_or(LayoutError::UnknownNode(*id))?;
        w.order_key[i] = Some(key);
    }
    labels::reserve_loops(&mut w, &g.edge_label);
    cycle::remove(&mut w);
    layer::assign_pinned(&mut w, &first, &last, cfg.pull_sources);
    order::minimize_crossings(&mut w, cfg.max_crossing_iter, cfg.transpose);
    coord::assign(&mut w, cfg);
    Ok(route::build(&w))
}

fn pin_indices(w: &work::Work, ids: &[NodeId]) -> Result<Vec<usize>, LayoutError> {
    ids.iter()
        .map(|id| {
            w.real_idx
                .get(id)
                .copied()
                .ok_or(LayoutError::UnknownNode(*id))
        })
        .collect()
}
