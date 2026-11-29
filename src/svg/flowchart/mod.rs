//! Flowchart renderer: maps the AST to a `crate::sugiyama::Graph`, runs layered
//! layout, then draws shapes, clipped polyline edges, and subgraph frames.

use std::collections::HashMap;

use crate::parse::{EdgeLine, FlowDirection, FlowchartDiagram, NodeShape};
use crate::sugiyama::{layout_with, loop_face, Graph, LayoutConfig, NodeId, RouteKey};

use super::builder::SvgBuilder;
use super::graph_edges::{label_size, EdgeSet};
use super::style::resolve_edge_style;
use super::theme::Theme;

mod approach;
mod clusters;
mod detour;
mod directions;
mod edges;
mod nodes;
mod round;
mod route;
mod shapes;
mod slots;

use clusters::{frame_boxes, Subgraphs};
use detour::Obstacle;
use directions::*;
use edges::*;
use nodes::*;
use route::{route_all, EdgeIn, EdgePath, Pin, Pt};

pub(super) const CHAR_W: f64 = 7.5;
pub(super) const LINE_H: f64 = 20.0;
pub(super) const PAD_X: f64 = 18.0;
pub(super) const PAD_Y: f64 = 12.0;
pub(super) const MIN_W: f64 = 60.0;
pub(super) const MIN_H: f64 = 40.0;
const CANVAS_PAD: f64 = 24.0;
pub(super) const SUBGRAPH_PAD: f64 = 16.0;
/// Vertical space reserved above the graph for a frontmatter title.
const TITLE_BAND: f64 = 46.0;

pub(crate) fn render(d: &FlowchartDiagram, theme: &Theme) -> String {
    if d.nodes.is_empty() {
        let mut svg = SvgBuilder::new(40.0, 40.0).theme(theme);
        define_markers(&mut svg, theme);
        return svg.finish();
    }

    let dir = d.direction;
    // Reserve a band at the top for a frontmatter title, if present.
    let title_h = if d.title.is_some() { TITLE_BAND } else { 0.0 };
    // A node with labelled self-loops grows along its loop face to hold
    // their ends apart.
    let across = matches!(dir, FlowDirection::LeftRight | FlowDirection::RightLeft);
    let node_sizes: Vec<(f64, f64)> = d
        .nodes
        .iter()
        .map(|n| {
            let loops = d
                .edges
                .iter()
                .filter(|e| e.from == n.id && e.to == n.id && e.label.is_some())
                .count();
            let (w, h) = node_size(n, theme.font_size);
            if across {
                (w.max(loop_face(loops)), h)
            } else {
                (w, h.max(loop_face(loops)))
            }
        })
        .collect();
    let id_to_u32: HashMap<String, NodeId> = d
        .nodes
        .iter()
        .enumerate()
        .map(|(i, n)| (n.id.clone(), i as NodeId))
        .collect();

    let nodes: Vec<NodeId> = (0..d.nodes.len() as NodeId).collect();
    let subs = Subgraphs::new(d, &id_to_u32);
    let set = EdgeSet::new(
        &d.edges,
        |e| subs.layout_ends(e),
        |e| {
            // A label on an edge to a subgraph keeps the midpoint placement.
            let plain = id_to_u32.contains_key(&e.from) && id_to_u32.contains_key(&e.to);
            let label = e
                .label
                .as_ref()
                .filter(|_| e.line != EdgeLine::Invisible && plain)?;
            Some(label_size(label, theme.font_size))
        },
        matches!(dir, FlowDirection::LeftRight | FlowDirection::RightLeft),
    );
    let node_size_su: HashMap<NodeId, (f64, f64)> = d
        .nodes
        .iter()
        .enumerate()
        .map(|(i, _)| {
            let (w, h) = node_sizes[i];
            let s = match dir {
                FlowDirection::LeftRight | FlowDirection::RightLeft => (h, w),
                _ => (w, h),
            };
            (i as NodeId, s)
        })
        .collect();

    let g = Graph {
        nodes,
        edges: set.edges.clone(),
        node_size: node_size_su,
        edge_label: set.labels.clone(),
        clusters: subs.clusters(),
        cluster_ends: subs.cluster_ends(&set.index),
    };
    let layout = layout_with(&g, &LayoutConfig::default()).unwrap_or_default();

    let raw_h = layout.height;
    let transform = move |(sx, sy): (f64, f64)| -> (f64, f64) {
        let (tx, ty) = match dir {
            FlowDirection::TopDown => (sx, sy),
            FlowDirection::BottomTop => (sx, raw_h - sy),
            FlowDirection::LeftRight => (sy, sx),
            FlowDirection::RightLeft => (raw_h - sy, sx),
        };
        (tx + CANVAS_PAD, ty + CANVAS_PAD + title_h)
    };

    // Screen-space node positions, edge polylines and subgraph frames: the
    // layout keeps every frame clear of its non-members (#397).
    let mut pos: HashMap<NodeId, (f64, f64)> = (0..d.nodes.len() as NodeId)
        .map(|u| {
            (
                u,
                transform(layout.node_pos.get(&u).copied().unwrap_or_default()),
            )
        })
        .collect();
    let edge_pts = set.routes(&layout, transform);
    let mut boxes = frame_boxes(d, &layout, transform);
    // Each edge's route, and where the layout put its label on it.
    let routes: Vec<Option<(RouteKey, Option<Pt>)>> = (0..d.edges.len())
        .map(|k| {
            let key = set.key(&layout, k)?;
            let at = edge_pts.get(&key).and_then(|r| set.label_at(&layout, k, r));
            Some((key, at))
        })
        .collect();

    // Canvas sizing is a measure-then-shift pass: a subgraph's local
    // `direction` can transpose its members to sit left of/above everything
    // else, and a routed edge's label can land to the right of every node, so
    // the true extent isn't known until nodes, subgraph frames (with their own
    // `SUBGRAPH_PAD`) and edge labels have all been resolved. Gather every
    // extent first, then shift the whole drawing so its minimum lands exactly
    // at `CANVAS_PAD` before the canvas is created — this is what keeps
    // negative-coordinate content (issue: subgraph/label clipping) from ever
    // reaching the SVG.
    let geo = Geo {
        id_to_u32: &id_to_u32,
        node_sizes: &node_sizes,
        pos: &pos,
        boxes: &boxes,
        edge_pts: &edge_pts,
    };
    let mut paths = route_edges(d, &geo, &routes, theme.font_size);
    let mut label_slots: Vec<super::label_layout::LabelSlot> = Vec::new();
    let mut labels: Vec<&str> = Vec::new();
    for (fedge, path) in d.edges.iter().zip(&paths) {
        if let (Some(label), Some(path)) = (&fedge.label, path) {
            label_slots.push(super::label_layout::LabelSlot {
                polyline: path.label.clone(),
                size: label_size(label, theme.font_size),
                at: path.pin,
            });
            labels.push(label);
        }
    }
    let mut label_pos = super::label_layout::layout_edge_labels(&label_slots);

    let mut min_x = f64::INFINITY;
    let mut min_y = f64::INFINITY;
    let mut max_x = f64::NEG_INFINITY;
    let mut max_y = f64::NEG_INFINITY;
    for (u, &(x, y)) in &pos {
        let (w, h) = node_sizes[*u as usize];
        min_x = min_x.min(x - w / 2.0);
        max_x = max_x.max(x + w / 2.0);
        min_y = min_y.min(y - h / 2.0);
        max_y = max_y.max(y + h / 2.0);
    }
    for &(bx0, by0, bx1, by1) in boxes.values() {
        min_x = min_x.min(bx0);
        max_x = max_x.max(bx1);
        min_y = min_y.min(by0);
        max_y = max_y.max(by1);
    }
    // Measure the drawn curves, not their control points, so the canvas
    // only moves for an edge that really overflows.
    for (x, y) in paths.iter().flatten().flat_map(|p| p.drawn_points()) {
        min_x = min_x.min(x);
        max_x = max_x.max(x);
        min_y = min_y.min(y);
        max_y = max_y.max(y);
    }
    for (slot, &(cx, cy)) in label_slots.iter().zip(&label_pos) {
        let (w, h) = slot.size;
        min_x = min_x.min(cx - w / 2.0);
        max_x = max_x.max(cx + w / 2.0);
        min_y = min_y.min(cy - h / 2.0);
        max_y = max_y.max(cy + h / 2.0);
    }

    // Normalize so the measured minimum sits exactly at the canvas padding —
    // a no-op shift when nothing overhangs, since `pos` is already offset by
    // `CANVAS_PAD` via `transform`.
    let shift_x = CANVAS_PAD - min_x;
    let shift_y = (CANVAS_PAD + title_h) - min_y;
    for v in pos.values_mut() {
        v.0 += shift_x;
        v.1 += shift_y;
    }
    for path in paths.iter_mut().flatten() {
        path.shift(shift_x, shift_y);
    }
    for p in &mut label_pos {
        p.0 += shift_x;
        p.1 += shift_y;
    }
    for b in boxes.values_mut() {
        b.0 += shift_x;
        b.1 += shift_y;
        b.2 += shift_x;
        b.3 += shift_y;
    }

    let mut width = (max_x + shift_x) + CANVAS_PAD;
    let height = (max_y + shift_y) + CANVAS_PAD;

    // A long title can be wider than the graph itself; grow the canvas to fit.
    if let Some(t) = &d.title {
        let title_w =
            crate::svg::metrics::text_width(t, CHAR_W + 2.0, theme.font_size) + CANVAS_PAD * 2.0;
        width = width.max(title_w);
    }

    let mut svg = SvgBuilder::new(width, height).theme(theme);
    define_markers(&mut svg, theme);

    if let Some(t) = &d.title {
        let fg = &theme.fg;
        svg.text(
            width / 2.0,
            CANVAS_PAD + 6.0,
            &format!("text-anchor=\"middle\" fill=\"{fg}\" font-size=\"18\" font-weight=\"bold\""),
            t,
        );
    }

    // Subgraph frames (drawn first so they sit under nodes/edges).
    draw_subgraphs(&mut svg, d, &boxes, theme);

    // Edges first, then their labels on top.
    for (fedge, path) in d.edges.iter().zip(&paths) {
        if let Some(path) = path {
            draw_edge(&mut svg, path, fedge, theme);
        }
    }
    for (pos, text) in label_pos.into_iter().zip(labels) {
        crate::svg::label::draw_edge_label(&mut svg, pos, text, theme);
    }

    // Nodes.
    for (i, node) in d.nodes.iter().enumerate() {
        let center = pos[&(i as NodeId)];
        let size = node_sizes[i];
        draw_node(&mut svg, center, size, node, &d.class_defs, theme);
    }

    svg.finish()
}

/// Where the nodes, frames and routes ended up, in screen space.
struct Geo<'g> {
    id_to_u32: &'g HashMap<String, NodeId>,
    node_sizes: &'g [(f64, f64)],
    pos: &'g HashMap<NodeId, (f64, f64)>,
    boxes: &'g HashMap<String, (f64, f64, f64, f64)>,
    edge_pts: &'g HashMap<RouteKey, Vec<(f64, f64)>>,
}

/// Resolve every edge's drawn geometry once, for both the canvas measurement
/// and the drawing; `None` for an invisible link or an unknown endpoint.
/// `routes` holds each edge's route key and its label point, if the layout
/// placed one.
fn route_edges(
    d: &FlowchartDiagram,
    geo: &Geo,
    routes: &[Option<(RouteKey, Option<Pt>)>],
    font_size: f64,
) -> Vec<Option<EdgePath>> {
    let axes = local_axes(d);
    // Each placed label is an obstacle to every other edge (#404).
    let label_ids: Vec<String> = (0..d.edges.len()).map(|k| format!("\0label{k}")).collect();
    let pins: Vec<Option<Pin>> = d
        .edges
        .iter()
        .zip(routes)
        .map(|(e, r)| {
            let at = r.as_ref()?.1?;
            Some((at, label_size(e.label.as_ref()?, font_size)))
        })
        .collect();
    let ins = d
        .edges
        .iter()
        .enumerate()
        .map(|(ei, fedge)| {
            if fedge.line == EdgeLine::Invisible {
                return None;
            }
            let key = routes.get(ei).copied().flatten().map(|r| r.0);
            let geom = resolve_edge_geometry(
                fedge,
                geo.id_to_u32,
                &d.nodes,
                geo.node_sizes,
                geo.pos,
                geo.boxes,
                key.and_then(|k| geo.edge_pts.get(&k)),
            )?;
            let style = resolve_edge_style(&d.link_style_default, d.edge_styles.get(&ei));
            // Curve precedence: per-edge `@{ curve }`, then `linkStyle N
            // interpolate`, then `linkStyle default interpolate`, then the
            // `config.flowchart.curve` diagram default, else basis.
            let curve = fedge
                .curve
                .or_else(|| d.edge_interpolate.get(&ei).copied())
                .or(d.default_interpolate)
                .or(d.config_curve)
                .unwrap_or_default();
            // A labelled edge has a route of its own; an unlabelled one is
            // bowed when its opposite is routed too.
            let paired = key.is_some_and(|(u, v, own)| {
                u == v || (own.is_none() && geo.edge_pts.contains_key(&(v, u, None)))
            });
            let horizontal = edge_horizontal(&axes, d.direction, &fedge.from, &fedge.to);
            Some(EdgeIn {
                geom,
                edge: fedge,
                curve,
                style,
                horizontal,
                paired,
                pin: pins[ei],
                label_id: pins[ei].map(|_| label_ids[ei].as_str()),
            })
        })
        .collect();
    let mut obstacles: Vec<Obstacle> = d
        .nodes
        .iter()
        .enumerate()
        .filter_map(|(i, n)| {
            Some(Obstacle {
                id: &n.id,
                node: EndClip {
                    center: *geo.pos.get(&(i as NodeId))?,
                    size: *geo.node_sizes.get(i)?,
                    shape: Some(n.shape),
                },
            })
        })
        .collect();
    obstacles.extend(pins.iter().zip(&label_ids).filter_map(|(p, id)| {
        let (center, size) = (*p)?;
        Some(Obstacle {
            id,
            node: EndClip {
                center,
                size,
                shape: Some(NodeShape::Rect),
            },
        })
    }));
    let mut frames: Vec<[f64; 4]> = geo.boxes.values().map(|b| [b.0, b.1, b.2, b.3]).collect();
    frames.sort_by(|a, b| {
        a.iter()
            .zip(b)
            .fold(std::cmp::Ordering::Equal, |o, (x, y)| {
                o.then(x.total_cmp(y))
            })
    });
    route_all(ins, &obstacles, &frames)
}

#[cfg(test)]
mod tests;
