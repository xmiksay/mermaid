//! One layout and routing pass of a flowchart (#397): run twice when a
//! frame's title has no room clear of the edges.

use std::collections::HashMap;

use crate::parse::FlowchartDiagram;
use crate::sugiyama::{layout_with, Graph, LayoutConfig, NodeId, RouteKey};
use crate::svg::graph_edges::{label_size, EdgeSet};

use super::clusters::{frame_boxes, Boxes, Subgraphs};
use super::paths::{route_edges, Geo};
use super::route::{EdgePath, Pt};
use super::{titles, CANVAS_PAD};
use crate::parse::FlowDirection;

/// What a pass needs, fixed across passes.
pub(super) struct Ctx<'a> {
    pub(super) d: &'a FlowchartDiagram,
    pub(super) g: &'a Graph,
    pub(super) set: &'a EdgeSet,
    pub(super) subs: &'a Subgraphs<'a>,
    pub(super) id_to_u32: &'a HashMap<String, NodeId>,
    pub(super) node_sizes: &'a [(f64, f64)],
    pub(super) title_h: f64,
    pub(super) font_size: f64,
    /// Each loop from a subgraph to itself: its `(far, near)`.
    pub(super) loops: &'a HashMap<usize, (f64, f64)>,
}

/// Where a pass put everything, in screen space.
pub(super) struct Lay {
    pub(super) pos: HashMap<NodeId, Pt>,
    pub(super) boxes: Boxes,
    pub(super) paths: Vec<Option<EdgePath>>,
    pub(super) title_x: HashMap<String, f64>,
    /// Subgraphs whose title found no place clear of the edges.
    pub(super) stuck: Vec<usize>,
    /// The paths before any were routed round a stuck title: where the
    /// edges cross the titles' bands on their own.
    pub(super) first: Vec<Option<EdgePath>>,
}

impl Ctx<'_> {
    /// Lay out and route, each subgraph in `room` (by index) given that
    /// much more room inside its frame on its left (`true`) or right.
    pub(super) fn lay(&self, room: &HashMap<usize, (bool, f64)>) -> Lay {
        let d = self.d;
        let dir = d.direction;
        let mut g = self.g.clone();
        for (&i, &(left, r)) in room {
            if let Some(c) = g.clusters.get_mut(i) {
                c.pad[if left { 2 } else { 3 }] += r;
                // Widening to the title grows away from the room, not
                // round the contents again.
                c.lean = Some(left);
            }
        }
        let layout = layout_with(&g, &LayoutConfig::default()).unwrap_or_default();
        let raw_h = layout.height;
        let title_h = self.title_h;
        let transform = move |(sx, sy): (f64, f64)| -> (f64, f64) {
            let (tx, ty) = match dir {
                FlowDirection::TopDown => (sx, sy),
                FlowDirection::BottomTop => (sx, raw_h - sy),
                FlowDirection::LeftRight => (sy, sx),
                FlowDirection::RightLeft => (raw_h - sy, sx),
            };
            (tx + CANVAS_PAD, ty + CANVAS_PAD + title_h)
        };
        // Screen-space node positions, edge polylines and subgraph frames:
        // the layout keeps every frame clear of its non-members (#397).
        let pos: HashMap<NodeId, Pt> = (0..d.nodes.len() as NodeId)
            .map(|u| {
                (
                    u,
                    transform(layout.node_pos.get(&u).copied().unwrap_or_default()),
                )
            })
            .collect();
        let edge_pts = self.set.routes(&layout, transform);
        let boxes = frame_boxes(d, &layout, transform);
        // Each edge's route, and where the layout put its label on it.
        let routes: Vec<Option<(RouteKey, Option<Pt>)>> = (0..d.edges.len())
            .map(|k| {
                let key = self.set.key(&layout, k)?;
                let at = edge_pts
                    .get(&key)
                    .and_then(|r| self.set.label_at(&layout, k, r));
                Some((key, at))
            })
            .collect();
        let across = matches!(dir, FlowDirection::LeftRight | FlowDirection::RightLeft);
        let bow = |k: usize| {
            let (_, at) = routes.get(k).copied().flatten()?;
            at.map(|p| if across { p.1 } else { p.0 })
        };
        let slides = self.subs.slides(&pos, self.node_sizes, across, bow);
        let geo = Geo {
            id_to_u32: self.id_to_u32,
            node_sizes: self.node_sizes,
            pos: &pos,
            boxes: &boxes,
            edge_pts: &edge_pts,
            slides: &slides,
            loops: self.loops,
            across,
        };
        let mut paths = route_edges(d, &geo, &routes, self.font_size, &[]);
        // Titles move clear of the edges; where one cannot, the edges go
        // round it (#397).
        let label = |k: usize| {
            let e = d.edges.get(k)?;
            Some(label_size(e.label.as_ref()?, self.font_size))
        };
        let mut title_x = titles::title_xs(d, &boxes, &paths, label);
        let stuck: Vec<usize> = d
            .subgraphs
            .iter()
            .enumerate()
            .filter(|(_, s)| boxes.contains_key(&s.id) && !title_x.contains_key(&s.id))
            .map(|(i, _)| i)
            .collect();
        let round = titles::title_boxes(d, &boxes, |id| !title_x.contains_key(id));
        let first = paths.clone();
        if !round.is_empty() {
            paths = route_edges(d, &geo, &routes, self.font_size, &round);
            // The reroute moved edges: place the other titles again.
            let placed: Vec<String> = title_x.keys().cloned().collect();
            title_x = titles::title_xs(d, &boxes, &paths, label);
            title_x.retain(|id, _| placed.contains(id));
        }
        Lay {
            pos,
            boxes,
            paths,
            title_x,
            stuck,
            first,
        }
    }
}
