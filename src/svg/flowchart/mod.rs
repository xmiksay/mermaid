//! Flowchart renderer: maps the AST to a `crate::sugiyama::Graph`, runs layered
//! layout, then draws shapes, clipped polyline edges, and subgraph frames.

use std::collections::HashMap;

use crate::parse::{EdgeLine, FlowDirection, FlowchartDiagram};
use crate::sugiyama::{loop_face, Graph, NodeId};

use super::builder::SvgBuilder;
use super::graph_edges::{label_size, EdgeSet};
use super::theme::Theme;

mod approach;
mod clusters;
mod detour;
mod directions;
mod edges;
mod frame_ends;
mod nodes;
mod pass;
mod paths;
mod round;
mod route;
mod shapes;
mod slots;
mod titles;

use clusters::Subgraphs;
use edges::*;
use nodes::*;

pub(super) const CHAR_W: f64 = 7.5;
pub(super) const LINE_H: f64 = 20.0;
pub(super) const PAD_X: f64 = 18.0;
pub(super) const PAD_Y: f64 = 12.0;
pub(super) const MIN_W: f64 = 60.0;
pub(super) const MIN_H: f64 = 40.0;
const CANVAS_PAD: f64 = 24.0;
/// Room between a subgraph's frame and what it holds: upstream's dagre puts
/// a frame's side half a node gap plus half an edge gap (35px) from its
/// nodes; a little less keeps nested frames compact (#397).
pub(super) const SUBGRAPH_PAD: f64 = 28.0;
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
            let label = e.label.as_ref().filter(|_| e.line != EdgeLine::Invisible)?;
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

    // A subgraph's loops to itself get room past its frame.
    let (loops, loop_room) = subs.loops(
        |k| {
            let e = d.edges.get(k)?;
            Some(label_size(e.label.as_ref()?, theme.font_size))
        },
        across,
    );
    let mut clusters = subs.clusters();
    for (&i, &(r, span)) in &loop_room {
        if let Some(c) = clusters.get_mut(i) {
            c.margin = r;
            // The loops' side runs along the layout's ranks either way.
            c.min.1 = c.min.1.max(span);
        }
    }
    let g = Graph {
        nodes,
        edges: set.edges.clone(),
        node_size: node_size_su,
        edge_label: set.labels.clone(),
        clusters,
        cluster_ends: subs.cluster_ends(&set.index),
        ..Graph::default()
    };
    let ctx = pass::Ctx {
        d,
        g: &g,
        set: &set,
        subs: &subs,
        id_to_u32: &id_to_u32,
        node_sizes: &node_sizes,
        title_h,
        font_size: theme.font_size,
        loops: &loops,
    };
    let mut lay = ctx.lay(&HashMap::new());
    // A title no place along its frame keeps clear of edges: in a vertical
    // flow, lay out again with room for it beside the frame's contents
    // (#397); edges go round what still has none.
    // The first measure is from where the frame's side would hug its
    // contents; a second, should the first fall short, from the side as
    // the room left it.
    let mut room: HashMap<usize, (bool, f64)> = HashMap::new();
    for again in [false, true] {
        if across || lay.stuck.is_empty() {
            break;
        }
        let label = |k: usize| {
            let e = d.edges.get(k)?;
            Some(label_size(e.label.as_ref()?, theme.font_size))
        };
        let sides = |i: usize| {
            if again {
                let b = lay.boxes.get(&d.subgraphs.get(i)?.id)?;
                Some((b.0, b.2))
            } else {
                let (c0, c1) = subs.content_x(i, &lay.pos, &node_sizes, &lay.boxes)?;
                Some((c0 - SUBGRAPH_PAD, c1 + SUBGRAPH_PAD))
            }
        };
        let more = titles::title_room(d, &lay.first, label, &lay.boxes, &lay.stuck, sides);
        for (i, (left, r)) in more {
            let e = room.entry(i).or_insert((left, 0.0));
            e.1 += r;
        }
        lay = ctx.lay(&room);
    }
    let pass::Lay {
        mut pos,
        mut boxes,
        mut paths,
        mut title_x,
        ..
    } = lay;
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
    for x in title_x.values_mut() {
        *x += shift_x;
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
    draw_subgraphs(&mut svg, d, &boxes, &title_x, theme);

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

#[cfg(test)]
mod tests;
