//! Subgraphs as layout clusters (#397): what the layout is told about each
//! frame, where an edge to a subgraph id is laid out to, and the frames it
//! hands back.

use std::collections::{HashMap, HashSet};

use crate::parse::{FlowDirection, FlowEdge, FlowchartDiagram};
use crate::sugiyama::{Cluster, Layout, NodeId};
use crate::svg::graph_edges::cut_at_box;

use super::edges::EndClip;
use super::nodes::collect_node_ids;
use super::route::Pt;
use super::{CHAR_W, SUBGRAPH_PAD};
use crate::svg::metrics::text_width;

/// Room above a frame's members for its title.
pub(super) const TITLE_H: f64 = 14.0;
/// How far below a frame's top its title's baseline sits.
pub(super) const TITLE_BASE: f64 = 18.0;

pub(super) type Boxes = HashMap<String, (f64, f64, f64, f64)>;

fn horizontal(d: FlowDirection) -> bool {
    matches!(d, FlowDirection::LeftRight | FlowDirection::RightLeft)
}

/// The subgraphs as a tree, each node in one of them.
pub(super) struct Subgraphs<'d> {
    d: &'d FlowchartDiagram,
    ids: &'d HashMap<String, NodeId>,
    index: HashMap<&'d str, usize>,
    parent: Vec<Option<usize>>,
    /// Each subgraph's nodes, nested ones included.
    members: Vec<HashSet<NodeId>>,
    /// Each subgraph's own nodes: a node listed by several belongs to the
    /// innermost (then the first), as upstream keeps it where it was first
    /// closed in.
    direct: Vec<Vec<NodeId>>,
}

impl<'d> Subgraphs<'d> {
    pub(super) fn new(d: &'d FlowchartDiagram, ids: &'d HashMap<String, NodeId>) -> Self {
        let index: HashMap<&str, usize> = d
            .subgraphs
            .iter()
            .enumerate()
            .map(|(i, s)| (s.id.as_str(), i))
            .collect();
        let mut parent = vec![None; d.subgraphs.len()];
        for (i, s) in d.subgraphs.iter().enumerate() {
            for c in &s.child_subgraph_ids {
                if let Some(&k) = index.get(c.as_str()) {
                    if k != i && parent[k].is_none() {
                        parent[k] = Some(i);
                    }
                }
            }
        }
        let members: Vec<HashSet<NodeId>> = d
            .subgraphs
            .iter()
            .map(|s| {
                let mut out = Vec::new();
                collect_node_ids(s, &d.subgraphs, &index, &mut out);
                out.iter().filter_map(|id| ids.get(*id).copied()).collect()
            })
            .collect();
        let depth = |mut i: usize| {
            let mut k = 0;
            while let Some(p) = parent[i] {
                k += 1;
                i = p;
                if k > parent.len() {
                    break;
                }
            }
            k
        };
        let mut order: Vec<usize> = (0..d.subgraphs.len()).collect();
        order.sort_by_key(|&i| (std::cmp::Reverse(depth(i)), i));
        let mut taken = HashSet::new();
        let mut direct = vec![Vec::new(); d.subgraphs.len()];
        for i in order {
            for id in &d.subgraphs[i].node_ids {
                if let Some(&u) = ids.get(id) {
                    if taken.insert(u) {
                        direct[i].push(u);
                    }
                }
            }
        }
        Subgraphs {
            d,
            ids,
            index,
            parent,
            members,
            direct,
        }
    }

    /// One layout cluster per subgraph, in order: padding in layout space
    /// (title band at the top of the screen) and the flow axis swapped where
    /// a local direction crosses the diagram's.
    pub(super) fn clusters(&self) -> Vec<Cluster> {
        let dir = self.d.direction;
        let (p, t) = (SUBGRAPH_PAD, SUBGRAPH_PAD + TITLE_H);
        let pad = match dir {
            FlowDirection::TopDown => [t, p, p, p],
            FlowDirection::BottomTop => [p, t, p, p],
            FlowDirection::LeftRight | FlowDirection::RightLeft => [p, p, t, p],
        };
        self.d
            .subgraphs
            .iter()
            .enumerate()
            .map(|(i, s)| {
                let label = if s.label.is_empty() { &s.id } else { &s.label };
                // The title (13px) fits across the frame.
                let title = text_width(label, CHAR_W, 13.0) + 2.0 * SUBGRAPH_PAD;
                Cluster {
                    parent: self.parent[i],
                    nodes: self.direct[i].clone(),
                    pad,
                    transpose: s
                        .direction
                        .is_some_and(|l| horizontal(l) != horizontal(dir)),
                    mirror: matches!(
                        s.direction,
                        Some(FlowDirection::RightLeft | FlowDirection::BottomTop)
                    ),
                    min: if horizontal(dir) {
                        (0.0, title)
                    } else {
                        (title, 0.0)
                    },
                    lean: None,
                    margin: 0.0,
                }
            })
            .collect()
    }

    /// Every loop from a subgraph back to itself: per edge, its `(far,
    /// near)` (`graph_edges::frame_loops`), and per subgraph the room past
    /// its frame they need and the least length of side for their ends. `label` is an edge's label size.
    pub(super) fn loops(
        &self,
        label: impl Fn(usize) -> Option<Pt>,
        across: bool,
    ) -> crate::svg::graph_edges::FrameLoopSpecs {
        let (mut each, mut room) = (HashMap::new(), HashMap::new());
        for (i, s) in self.d.subgraphs.iter().enumerate() {
            let own: Vec<usize> = (0..self.d.edges.len())
                .filter(|&k| self.d.edges[k].from == s.id && self.d.edges[k].to == s.id)
                .collect();
            if own.is_empty() {
                continue;
            }
            let labels: Vec<Option<Pt>> = own.iter().map(|&k| label(k)).collect();
            let (specs, r, span) = crate::svg::graph_edges::frame_loops(&labels, across);
            each.extend(own.into_iter().zip(specs));
            room.insert(i, (r, span));
        }
        (each, room)
    }

    /// The horizontal extent of what subgraph `i` holds: its nodes and the
    /// frames of the subgraphs inside it.
    pub(super) fn content_x(
        &self,
        i: usize,
        pos: &HashMap<NodeId, Pt>,
        sizes: &[(f64, f64)],
        boxes: &Boxes,
    ) -> Option<(f64, f64)> {
        let nodes = self.members.get(i)?.iter().filter_map(|&u| {
            let (x, _) = *pos.get(&u)?;
            let (w, _) = *sizes.get(u as usize)?;
            Some((x - w / 2.0, x + w / 2.0))
        });
        let frames = (0..self.d.subgraphs.len())
            .filter(|&k| k != i && self.within(k, i))
            .filter_map(|k| boxes.get(&self.d.subgraphs[k].id).map(|b| (b.0, b.2)));
        let (lo, hi) = nodes
            .chain(frames)
            .fold((f64::INFINITY, f64::NEG_INFINITY), |a, b| {
                (a.0.min(b.0), a.1.max(b.1))
            });
        lo.is_finite().then_some((lo, hi))
    }

    /// Whether `inner` is `outer` or nested in it.
    fn within(&self, mut inner: usize, outer: usize) -> bool {
        for _ in 0..=self.parent.len() {
            if inner == outer {
                return true;
            }
            match self.parent[inner] {
                Some(p) => inner = p,
                None => return false,
            }
        }
        false
    }

    /// The node an edge to subgraph `s` is laid out to, as upstream picks
    /// it: one no other member links into (`into`) or out of, else the
    /// first.
    fn rep(&self, s: usize, into: bool) -> Option<NodeId> {
        let ms = &self.members[s];
        let mut order: Vec<NodeId> = ms.iter().copied().collect();
        order.sort_unstable();
        // A link to a subgraph nested in `s` links to its members too.
        let inside = |id: &str, m: NodeId| match self.node(id) {
            Some(f) => f != m && ms.contains(&f),
            None => self
                .index
                .get(id)
                .is_some_and(|&t| t != s && self.within(t, s)),
        };
        let free = |m: NodeId| {
            !self.d.edges.iter().any(|e| {
                let (near, far) = if into {
                    (&e.to, &e.from)
                } else {
                    (&e.from, &e.to)
                };
                self.node(near) == Some(m) && inside(far, m)
            })
        };
        order
            .iter()
            .copied()
            .find(|&m| free(m))
            .or(order.first().copied())
    }

    fn node(&self, id: &str) -> Option<NodeId> {
        self.ids.get(id).copied()
    }

    /// Per laid-out edge (`index`: each diagram edge's layout index), the
    /// subgraph each end names, for the edges naming one.
    pub(super) fn cluster_ends(
        &self,
        index: &[Option<usize>],
    ) -> HashMap<usize, [Option<usize>; 2]> {
        let sub = |id: &str| {
            (!self.ids.contains_key(id))
                .then(|| self.index.get(id).copied())
                .flatten()
        };
        self.d
            .edges
            .iter()
            .zip(index)
            .filter_map(|(e, i)| {
                let ends = [sub(&e.from), sub(&e.to)];
                (ends.iter().any(Option::is_some)).then_some(((*i)?, ends))
            })
            .collect()
    }

    /// Per edge, how far to slide its ends cut at a frame along the border:
    /// two edges laid out on one pair of nodes (one or both to a subgraph)
    /// would draw over each other, so a start cut at a frame moves past its
    /// stand-in's far side one way, an end the other way (#397).
    pub(super) fn slides(&self, sizes: &[(f64, f64)], across: bool) -> Vec<[f64; 2]> {
        let ends: Vec<Option<(NodeId, NodeId)>> =
            self.d.edges.iter().map(|e| self.layout_ends(e)).collect();
        let mut count: HashMap<(NodeId, NodeId), usize> = HashMap::new();
        for &(u, v) in ends.iter().flatten() {
            *count.entry((u.min(v), u.max(v))).or_default() += 1;
        }
        let half = |n: NodeId| {
            let s = sizes.get(n as usize).copied().unwrap_or_default();
            (if across { s.1 } else { s.0 }) / 2.0 + 12.0
        };
        self.d
            .edges
            .iter()
            .zip(&ends)
            .map(|(e, uv)| {
                let Some(&(u, v)) = uv.as_ref() else {
                    return [0.0; 2];
                };
                if count.get(&(u.min(v), u.max(v))).copied().unwrap_or(0) < 2 {
                    return [0.0; 2];
                }
                let frame = |id: &str| !self.ids.contains_key(id);
                [
                    if frame(&e.from) { half(u) } else { 0.0 },
                    if frame(&e.to) { -half(v) } else { 0.0 },
                ]
            })
            .collect()
    }

    /// The ends edge `e` is laid out between, an end naming a subgraph
    /// standing in for one of its nodes; `None` when it is not laid out (an
    /// end inside the subgraph the other names).
    pub(super) fn layout_ends(&self, e: &FlowEdge) -> Option<(NodeId, NodeId)> {
        let sub = |id: &str| self.index.get(id).copied();
        match (self.ids.get(&e.from), self.ids.get(&e.to)) {
            (Some(&u), Some(&v)) => Some((u, v)),
            (Some(&u), None) => {
                let s = sub(&e.to)?;
                (!self.members[s].contains(&u)).then_some(())?;
                Some((u, self.rep(s, true)?))
            }
            (None, Some(&v)) => {
                let s = sub(&e.from)?;
                (!self.members[s].contains(&v)).then_some(())?;
                Some((self.rep(s, false)?, v))
            }
            (None, None) => {
                let (s, t) = (sub(&e.from)?, sub(&e.to)?);
                (!self.within(s, t) && !self.within(t, s)).then_some(())?;
                Some((self.rep(s, false)?, self.rep(t, true)?))
            }
        }
    }
}

/// Each laid-out frame in screen space, keyed by subgraph id.
pub(super) fn frame_boxes(
    d: &FlowchartDiagram,
    layout: &Layout,
    transform: impl Fn(Pt) -> Pt,
) -> Boxes {
    d.subgraphs
        .iter()
        .zip(&layout.cluster_box)
        .filter_map(|(s, b)| {
            let b = (*b)?;
            let (p, q) = (transform((b[0], b[1])), transform((b[2], b[3])));
            Some((
                s.id.clone(),
                (p.0.min(q.0), p.1.min(q.1), p.0.max(q.0), p.1.max(q.1)),
            ))
        })
        .collect()
}

/// A route laid out to a node inside the frame `f`, cut where it first
/// enters the frame (from its far end): its end at `at_end`, else its
/// start. The new end is a point clip on the border.
pub(super) fn cut(pts: &[Pt], f: &EndClip, at_end: bool) -> Option<(Vec<Pt>, EndClip)> {
    let (c, s) = (f.center, f.size);
    let b = [
        c.0 - s.0 / 2.0,
        c.1 - s.1 / 2.0,
        c.0 + s.0 / 2.0,
        c.1 + s.1 / 2.0,
    ];
    let r = cut_at_box(pts, b, at_end)?;
    let x = if at_end { r.last() } else { r.first() }.copied()?;
    let end = EndClip {
        center: x,
        size: (0.0, 0.0),
        shape: None,
    };
    Some((r, end))
}

/// Where a line from `p`, inside the frame `f`, leaves it by the nearest of
/// its left, right and bottom sides (its title sits at the top); `None` when
/// `p` lies outside.
pub(super) fn side_exit(f: &EndClip, p: Pt) -> Option<Pt> {
    crate::svg::graph_edges::side_exit(clip_box(f), p)
}

/// The box an end clip covers, `[x0, y0, x1, y1]`.
pub(super) fn clip_box(f: &EndClip) -> [f64; 4] {
    let (c, s) = (f.center, f.size);
    [
        c.0 - s.0 / 2.0,
        c.1 - s.1 / 2.0,
        c.0 + s.0 / 2.0,
        c.1 + s.1 / 2.0,
    ]
}

#[cfg(test)]
mod tests;
