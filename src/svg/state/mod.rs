//! State diagram renderer. Layout via sugiyama, custom shapes for
//! start/end/choice/fork/join pseudo-states.

use std::collections::{HashMap, HashSet};

use crate::parse::{FlowDirection, NotePosition, StateDiagram, StateTransition};
use crate::sugiyama::{layout_with, loop_face, Graph, LayoutConfig, NodeId, RouteKey};

use super::builder::{curve_basis_points, SvgBuilder};
use super::geometry::fit_edges;
use super::graph_edges::{label_corners, label_size, EdgeSet};
use super::interact::{close_click, open_click};
use super::theme::Theme;

mod cluster;
use cluster::Composites;
mod composite;
use composite::*;
mod edges;
mod frame_ends;
mod square;
use edges::*;
use frame_ends::*;
mod shapes;
use shapes::*;
#[cfg(test)]
mod tests;

const CHAR_W: f64 = 7.5;
const LINE_H: f64 = 20.0;
const PAD_X: f64 = 18.0;
const PAD_Y: f64 = 12.0;
const MIN_W: f64 = 70.0;
const MIN_H: f64 = 40.0;
const PSEUDO_R: f64 = 10.0; // start/end radius
const CANVAS_PAD: f64 = 24.0;
const CHOICE_W: f64 = 60.0;
const CHOICE_H: f64 = 40.0;

pub(crate) fn render(d: &StateDiagram, theme: &Theme) -> String {
    if d.states.is_empty() {
        let mut svg = SvgBuilder::new(40.0, 40.0).theme(theme);
        define_marker(&mut svg, theme);
        return svg.finish();
    }

    let dir = d.direction;
    // A state with labelled self-loops grows to hold their ends apart on
    // its loop face, and its other ends apart on its flow faces, where they
    // are squared (#404).
    let across = matches!(dir, FlowDirection::LeftRight | FlowDirection::RightLeft);
    let sizes: Vec<(f64, f64)> = d
        .states
        .iter()
        .map(|s| {
            let touches = |t: &&StateTransition| t.from == s.id || t.to == s.id;
            let own = |t: &&StateTransition| t.from == t.to;
            let ts = d.transitions.iter().filter(touches);
            let loops = ts.clone().filter(|t| own(t) && t.label.is_some()).count();
            let (w, h) = state_size(s, theme.font_size);
            if loops == 0 {
                return (w, h);
            }
            let flow_face = square::face_for(ts.filter(|t| !own(t)).count());
            if across {
                (w.max(loop_face(loops)), h.max(flow_face))
            } else {
                (w.max(flow_face), h.max(loop_face(loops)))
            }
        })
        .collect();
    let id_to_u32: HashMap<String, NodeId> = d
        .states
        .iter()
        .enumerate()
        .map(|(i, s)| (s.id.clone(), i as NodeId))
        .collect();

    // Composite states are layout clusters (#397), not nodes: their frames
    // hold their states and no other; a transition to one is laid out to a
    // state inside and cut at the frame, the way flowchart subgraphs do.
    let composite_ids: HashSet<&str> = d.composites.iter().map(|c| c.id.as_str()).collect();
    let comps = Composites::new(d, &id_to_u32);

    let nodes: Vec<NodeId> = (0..d.states.len() as NodeId)
        .filter(|&u| !composite_ids.contains(d.states[u as usize].id.as_str()))
        .collect();
    let set = EdgeSet::new(
        &d.transitions,
        |t| comps.layout_ends(t),
        |t| Some(label_size(t.label.as_ref()?, theme.font_size)),
        matches!(dir, FlowDirection::LeftRight | FlowDirection::RightLeft),
    );
    // A note beside a state is drawn after layout: in a vertical flow its
    // state reserves the note's width on both sides, so the note cannot
    // land on a neighbour.
    let mut beside: HashMap<NodeId, f64> = HashMap::new();
    if matches!(dir, FlowDirection::TopDown | FlowDirection::BottomTop) {
        for note in d.notes.iter().filter(|n| n.position != NotePosition::Over) {
            if let Some(&u) = id_to_u32.get(&note.target) {
                let w = note_width(note, theme.font_size) + NOTE_GAP;
                let slot = beside.entry(u).or_default();
                *slot = slot.max(w);
            }
        }
    }
    let node_size_su: HashMap<NodeId, (f64, f64)> = nodes
        .iter()
        .map(|&u| {
            let (w, h) = sizes[u as usize];
            let s = match dir {
                FlowDirection::LeftRight | FlowDirection::RightLeft => (h, w),
                _ => (w + 2.0 * beside.get(&u).copied().unwrap_or(0.0), h),
            };
            (u, s)
        })
        .collect();

    // A composite's loops to itself get room past its frame (#397).
    let (loops, loop_room) = composite_loops(d, theme.font_size, across);
    let loops = FrameLoops::new(d, loops, theme.font_size, across);
    let (p, t) = (FRAME_PAD, FRAME_PAD + FRAME_HEADER);
    let pad = match dir {
        FlowDirection::TopDown => [t, p, p, p],
        FlowDirection::BottomTop => [p, t, p, p],
        FlowDirection::LeftRight | FlowDirection::RightLeft => [p, p, t, p],
    };
    let mut edges = set.edges.clone();
    edges.extend(comps.stacking());
    let g = Graph {
        nodes,
        edges,
        node_size: node_size_su,
        edge_label: set.labels.clone(),
        clusters: with_loop_room(
            comps.clusters(pad, |k| {
                // The bold title fits across the frame.
                let w = title_width(d, k) + 2.0 * FRAME_PAD;
                if across {
                    (0.0, w)
                } else {
                    (w, 0.0)
                }
            }),
            &loop_room,
        ),
        cluster_ends: comps.cluster_ends(&set.index),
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
        (tx + CANVAS_PAD, ty + CANVAS_PAD)
    };

    // Screen-space positions for laid-out (non-composite) states, and every
    // cluster's frame: the composites', then their regions'.
    let mut pos: HashMap<NodeId, (f64, f64)> = layout
        .node_pos
        .iter()
        .map(|(&u, &p)| (u, transform(p)))
        .collect();
    let frames: Vec<Option<(f64, f64, f64, f64)>> = layout
        .cluster_box
        .iter()
        .map(|b| {
            let b = (*b)?;
            let (p, q) = (transform((b[0], b[1])), transform((b[2], b[3])));
            Some((p.0.min(q.0), p.1.min(q.1), p.0.max(q.0), p.1.max(q.1)))
        })
        .collect();
    let mut dividers = comps.dividers(&frames, !across);
    let mut boxes: HashMap<String, (f64, f64, f64, f64)> = d
        .composites
        .iter()
        .zip(&frames)
        .filter_map(|(c, b)| Some((c.id.clone(), (*b)?)))
        .collect();

    // Note boxes are text-measured (width depends on content), so their real
    // extent has to be computed up front — same two-pass "measure, then size"
    // as node/composite bounds below — instead of assuming fixed padding.
    let note_boxes: Vec<(f64, f64, f64, f64)> = d
        .notes
        .iter()
        .filter_map(|note| note_box(note, &id_to_u32, &sizes, &pos, &boxes, theme))
        .collect();

    // Canvas extent from node boundaries, cluster frames, and note boxes. A
    // frame reserves header room above its members for the title, so its
    // top/left can fall above/left of the topmost node — measure every
    // corner and shift everything back into a positive CANVAS_PAD margin so
    // nothing is clipped by the viewBox edges (issue #242).
    let mut min_x = f64::INFINITY;
    let mut min_y = f64::INFINITY;
    let mut max_x = 0.0_f64;
    let mut max_y = 0.0_f64;
    for (&u, &(x, y)) in &pos {
        let (w, h) = sizes[u as usize];
        min_x = min_x.min(x - w / 2.0);
        min_y = min_y.min(y - h / 2.0);
        max_x = max_x.max(x + w / 2.0);
        max_y = max_y.max(y + h / 2.0);
    }
    for &(bx0, by0, bx1, by1) in boxes.values().chain(note_boxes.iter()) {
        min_x = min_x.min(bx0);
        min_y = min_y.min(by0);
        max_x = max_x.max(bx1);
        max_y = max_y.max(by1);
    }
    let mut routed: HashMap<RouteKey, Vec<(f64, f64)>> = set
        .routes(&layout, transform)
        .into_iter()
        .filter(|(_, p)| p.len() >= 2)
        .collect();
    let keys: Vec<Option<RouteKey>> = (0..d.transitions.len())
        .map(|k| set.key(&layout, k))
        .collect();
    let shift_x = (CANVAS_PAD - min_x).max(0.0);
    let shift_y = (CANVAS_PAD - min_y).max(0.0);
    type Pts = Vec<(f64, f64)>;
    // A state with a labelled self-loop keeps its side face for the loop:
    // its routed ends meet its flow faces square, spread apart instead.
    let flow = usize::from(matches!(
        dir,
        FlowDirection::TopDown | FlowDirection::BottomTop
    ));
    let looped: HashSet<&str> = d
        .transitions
        .iter()
        .filter(|t| t.from == t.to && t.label.is_some())
        .map(|t| t.to.as_str())
        .collect();
    let cands = square::candidates(
        &d.transitions,
        &looped,
        |k| keys[k].and_then(|key| routed.get(&key)),
        |id| endpoint_clip(id, &id_to_u32, &d.states, &sizes, &pos, &boxes),
    );
    let squared = square::plan(&cands, d.transitions.len(), flow);
    drop(cands);
    let line = |k: usize,
                tr: &StateTransition,
                pos: &HashMap<NodeId, (f64, f64)>,
                boxes: &HashMap<String, (f64, f64, f64, f64)>,
                routed: &HashMap<RouteKey, Pts>| {
        let looped = boxes
            .get(&tr.from)
            .and_then(|b| loops.line(k, [b.0, b.1, b.2, b.3]));
        let route = looped.as_ref().or(keys[k].and_then(|key| routed.get(&key)));
        let at = (squared[k], flow);
        let mut line = transition_line(tr, &id_to_u32, &d.states, &sizes, pos, boxes, route, at)?;
        loops.skirt(d, tr, boxes, &mut line);
        Some(line)
    };
    let all = |pos: &HashMap<NodeId, (f64, f64)>,
               boxes: &HashMap<String, (f64, f64, f64, f64)>,
               routed: &HashMap<RouteKey, Pts>| {
        let mut v: Vec<Option<Pts>> = d
            .transitions
            .iter()
            .enumerate()
            .map(|(k, tr)| line(k, tr, pos, boxes, routed))
            .collect();
        spread_frame_ends(&mut v, boxes);
        v
    };
    let drawn = all(&pos, &boxes, &routed)
        .into_iter()
        .flatten()
        .flat_map(|l| curve_basis_points(&l));
    let mut placed = label_corners(&set, &layout, &routed);
    placed.extend(loops.label_corners(d, &boxes));
    let ((ex, ey), (width, height)) = fit_edges(
        drawn.chain(placed).map(|(x, y)| (x + shift_x, y + shift_y)),
        (max_x + shift_x + CANVAS_PAD, max_y + shift_y + CANVAS_PAD),
        CANVAS_PAD,
    );
    let (shift_x, shift_y) = (shift_x + ex, shift_y + ey);
    if shift_x != 0.0 || shift_y != 0.0 {
        for p in pos.values_mut().chain(routed.values_mut().flatten()) {
            p.0 += shift_x;
            p.1 += shift_y;
        }
        for b in boxes.values_mut() {
            b.0 += shift_x;
            b.1 += shift_y;
            b.2 += shift_x;
            b.3 += shift_y;
        }
        for (across, at, lo, hi) in dividers.values_mut().flatten() {
            let s = if *across { shift_y } else { shift_x };
            (*at, *lo, *hi) = (*at + s, *lo + s, *hi + s);
        }
    }

    let mut svg = SvgBuilder::new(width, height).theme(theme);
    define_marker(&mut svg, theme);

    // Transitions: resolve every path first, collecting each labeled one's
    // clipped polyline, then resolve all label positions in one pass so two
    // unrelated transitions (including an opposite pair, `A --> B` alongside
    // `B --> A`, whose curves bow apart but whose labels would otherwise
    // still land at the same midpoint) don't occlude one another (#312).
    let each = all(&pos, &boxes, &routed);
    let mut label_slots: Vec<super::label_layout::LabelSlot> = Vec::new();
    let mut labels: Vec<&str> = Vec::new();
    for (k, tr) in d.transitions.iter().enumerate() {
        let Some(clipped) = each.get(k).cloned().flatten() else {
            continue;
        };
        if let Some(label) = &tr.label {
            if !clipped.is_empty() {
                let route = keys[k].and_then(|key| routed.get(&key));
                label_slots.push(super::label_layout::LabelSlot {
                    polyline: clipped,
                    size: label_size(label, theme.font_size),
                    at: boxes
                        .get(&tr.from)
                        .and_then(|b| loops.label_at(k, [b.0, b.1, b.2, b.3]))
                        .or_else(|| route.and_then(|r| set.label_at(&layout, k, r))),
                });
                labels.push(label);
            }
        }
    }
    let label_positions = super::label_layout::layout_edge_labels(&label_slots);
    let label_boxes: Vec<[f64; 4]> = label_slots
        .iter()
        .zip(&label_positions)
        .map(|(s, &(x, y))| {
            let (w, h) = s.size;
            [x - w / 2.0, y - h / 2.0, x + w / 2.0, y + h / 2.0]
        })
        .collect();
    clear_dividers(&mut dividers, &boxes, &label_boxes);

    // Cluster frames first (under nodes/edges) so labels stay legible.
    draw_composites(&mut svg, d, &boxes, &dividers, theme);
    for l in each.iter().flatten() {
        draw_transition(&mut svg, l, theme);
    }
    for (pos, text) in label_positions.into_iter().zip(labels) {
        crate::svg::label::draw_edge_label(&mut svg, pos, text, theme);
    }

    for (i, state) in d.states.iter().enumerate() {
        let Some(&center) = pos.get(&(i as NodeId)) else {
            continue;
        };
        if let Some(action) = &state.click {
            open_click(&mut svg, action);
        }
        draw_state(&mut svg, center, sizes[i], state, &d.class_defs, theme);
        if let Some(action) = &state.click {
            close_click(&mut svg, action);
        }
    }

    // Notes attached to states.
    for note in &d.notes {
        draw_state_note(&mut svg, note, &id_to_u32, &sizes, &pos, &boxes, theme);
    }

    svg.finish()
}

fn define_marker(svg: &mut SvgBuilder, theme: &Theme) {
    svg.def_arrow_marker("state-arrow", &theme.flow_edge_stroke, 10, 10);
}

/// The width of composite `k`'s bold title.
fn title_width(d: &StateDiagram, k: usize) -> f64 {
    let Some(c) = d.composites.get(k) else {
        return 0.0;
    };
    let label = d
        .states
        .iter()
        .find(|s| s.id == c.id)
        .map(|s| s.label.as_str())
        .filter(|l| !l.is_empty())
        .unwrap_or(c.id.as_str());
    super::metrics::text_width(label, CHAR_W, 12.0)
}
