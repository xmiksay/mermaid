//! Graph mode: the layered (`sugiyama`) layout for diagrams with many
//! relations or an explicit `LAYOUT_*()` direction.
//!
//! The whole diagram is one compound layout (#400): every shape a node,
//! every boundary a cluster whose frame holds exactly its members, every
//! relation one edge with its own chain of dummies. A relation leaving one
//! boundary for another crosses both frames in the order the layout gives
//! its dummies, so its crossings agree end to end; the layout keeps every
//! edge on one side of each frame it passes beside, so none cuts through a
//! frame holding neither end. Ranks are worked out level by level
//! (`ranks.rs`), so a boundary's neighbours sit above or below its frame,
//! not level beside it. A relation to a boundary is laid out to a member
//! standing in for it and cut at the frame.
//!
//! Sugiyama only lays out top-down; left-right swaps every size going in and
//! every coordinate coming out (the flowchart `LR` transform).

use std::collections::HashMap;

use crate::parse::{C4Diagram, C4LayoutDirection, C4Relation};
use crate::sugiyama::{layout_with, Cluster, Graph, Layout, LayoutConfig, LayoutError};

use super::outline::{Rect, Span};
use super::rel_loop::{enclosure_room, loop_room};
use super::text::{bundle_label_extent, shape_size};
use super::Placement;

mod detour;
mod ends;
mod frames;
mod header_side;
mod headers;
mod lanes;
mod legs;
mod model;
mod orient;
mod place;
mod ranks;
mod tracks;
mod unwind;

use ends::{END_INSET, LOOP_ROOM, MIN_END_GAP};
use model::{Edge, Model};
use place::{Lay, Moved};

type Pt = (f64, f64);

/// Minimum gap between layers; widened to fit the tallest (TD) or widest (LR)
/// relation label so labels have room between the shapes they connect.
const MIN_LAYER_GAP: f64 = 70.0;
/// Room beside a label in a layer gap: clearances plus an arrowhead.
const LABEL_LAYER_ROOM: f64 = 60.0;
/// Room for tracks across a gap: a base plus one `TRACK_GAP` per line
/// fanning out of the busiest shape, counting at most `MAX_TRACKS` lines.
/// `TRACK_GAP` is also the least depth a track has to itself (`tracks`).
const FAN_BASE: f64 = 30.0;
const MAX_TRACKS: usize = 6;
pub(super) const TRACK_GAP: f64 = 12.0;
/// Gap between stacked labels of one bundle.
const LABEL_STACK_GAP: f64 = 12.0;
const NODE_GAP_TD: f64 = 50.0;
const NODE_GAP_LR: f64 = 40.0;
/// The most one crowded gap grows for its tracks: past it a huge bundle
/// packs tighter instead of stretching the diagram without bound.
const MAX_GAP_ROOM: f64 = 300.0;
/// The header text block sits this far into its frame (`draw_boundary_rect`).
const HEADER_TEXT_X: f64 = 14.0;

#[derive(Clone, Copy)]
pub(super) struct Dir {
    lr: bool,
}

impl Dir {
    /// Swap between screen space and sugiyama's top-down space (an
    /// involution, so the same call converts both ways).
    fn swap(self, p: Pt) -> Pt {
        if self.lr {
            (p.1, p.0)
        } else {
            p
        }
    }

    fn rect(self, r: Rect) -> Rect {
        let (x, y) = self.swap((r.0, r.1));
        let (w, h) = self.swap((r.2, r.3));
        (x, y, w, h)
    }

    fn span(self, s: Span) -> Span {
        let (x0, y0) = self.swap((s.x0, s.y0));
        let (x1, y1) = self.swap((s.x1, s.y1));
        Span::new(x0, y0, x1, y1)
    }
}

/// Lay `d` out in graph mode; a layout error (which the construction rules
/// out) is reported so the caller can fall back to the grid.
pub(super) fn graph_placement(d: &C4Diagram, font_size: f64) -> Result<Placement, LayoutError> {
    let dir = Dir {
        lr: d.layout_direction == Some(C4LayoutDirection::LeftRight),
    };
    let rels = &d.relations;
    let m = Model::build(&d.elements);
    let loops = loop_room(rels, dir.lr);
    let enclosures = enclosure_room(&d.elements, rels, dir.lr);
    let room = |alias: &str, of: &HashMap<&str, f64>| of.get(alias).copied().unwrap_or(0.0);
    // Shapes are drawn at their own size; a self-relation's loop and label
    // need room beside them, which the layout reserves on both sides.
    let drawn: Vec<Pt> = m
        .leaves
        .iter()
        .map(|el| {
            let (w, h) = dir.swap(shape_size(el));
            (w.max(face_need(rels, &el.alias)), h)
        })
        .collect();
    let sizes: Vec<Pt> = m
        .leaves
        .iter()
        .zip(&drawn)
        .map(|(el, &(w, h))| {
            let (dw, dh) = dir.swap((2.0 * room(&el.alias, &loops), 0.0));
            (w + dw, h + dh)
        })
        .collect();
    let clusters: Vec<Cluster> = m
        .frames
        .iter()
        .zip(&m.frame_in)
        .map(|(b, &parent)| {
            let pads = (room(&b.alias, &enclosures), room(&b.alias, &loops));
            let mut c = frames::cluster(b, dir, font_size, pads);
            c.parent = parent;
            c
        })
        .collect();
    let cfg = layout_config(rels, dir);
    let lay = place::Lay {
        m: &m,
        rels,
        dir,
        font_size,
        drawn: &drawn,
        sizes: &sizes,
        frozen: &[],
    };
    let (g, edges) = m.graph(rels, sizes.clone(), clusters.clone());
    let layout = layout_with(&g, &cfg)?;
    let (out, lack, crowd, moved) = lay.place(&g, &edges, &layout);
    if lack.iter().all(|&l| l <= 0.0) && crowd.is_empty() {
        return Ok(settled(&lay, &g, &edges, &layout, out, &moved));
    }
    // Some header has more routes passing it than room beside it, or some
    // gap more tracks than depth: widen those frames, deepen those gaps and
    // lay out once more.
    let mut clusters = clusters;
    for (c, l) in clusters.iter_mut().zip(&lack) {
        let (w, h) = dir.swap(c.min);
        c.min = dir.swap((w + l.max(0.0), h));
    }
    let (mut g, edges) = m.graph(rels, sizes.clone(), clusters);
    g.gap_room = crowd
        .into_iter()
        .map(|(r, lack)| (r, lack.min(MAX_GAP_ROOM)))
        .collect();
    let layout = layout_with(&g, &cfg)?;
    let (out, _, _, moved) = lay.place(&g, &edges, &layout);
    Ok(settled(&lay, &g, &edges, &layout, out, &moved))
}

/// `out`, or — when some route `unwind` moved (`moved`) ended up in or
/// along a shape — the same layout placed again with those left unmoved.
fn settled(
    lay: &Lay,
    g: &Graph,
    edges: &[Edge],
    layout: &Layout,
    out: Placement,
    moved: &Moved,
) -> Placement {
    let bad = moved.hugging(&out);
    if !bad.contains(&true) {
        return out;
    }
    Lay {
        frozen: &bad,
        ..*lay
    }
    .place(g, edges, layout)
    .0
}

/// Length a shape's in/out face (its top-down width) needs so that, even
/// if every relation touching it ended on one face, the ends stay
/// `MIN_END_GAP` apart. Only bites in left-right layouts, where that face
/// is the shape's (short) screen height; sizing only for the busier face
/// was tried and cost crossings, as ends do not split cleanly by
/// direction.
fn face_need(rels: &[C4Relation], alias: &str) -> f64 {
    let ends = rels
        .iter()
        .filter(|r| r.from != r.to && (r.from == alias || r.to == alias))
        .count();
    // A self-loop keeps the face's middle (`ends::face_offsets`).
    let looped = rels.iter().any(|r| r.from == r.to && r.from == alias);
    let around = if looped { 2.0 * LOOP_ROOM } else { 0.0 };
    2.0 * END_INSET + ends.saturating_sub(1) as f64 * MIN_END_GAP + around
}

fn layout_config(rels: &[C4Relation], dir: Dir) -> LayoutConfig {
    // A bundle of relations between one pair stacks its labels along the
    // lines, so the gap must fit all of them.
    let (w, h) = bundle_label_extent(rels, dir.lr, LABEL_STACK_GAP);
    let label_extent = if dir.lr { w } else { h };
    // Lines fanning out of one shape cross the gap below it on tracks of
    // their own (`tracks`), a track apart: the gap must hold them.
    let mut fan: HashMap<&str, usize> = HashMap::new();
    for r in rels.iter().filter(|r| r.from != r.to) {
        *fan.entry(r.from.as_str()).or_insert(0) += 1;
    }
    let fan_out = fan.values().copied().max().unwrap_or(0).min(MAX_TRACKS);
    let track_room = FAN_BASE + TRACK_GAP * fan_out as f64;
    LayoutConfig {
        layer_gap: (label_extent + LABEL_LAYER_ROOM)
            .max(MIN_LAYER_GAP)
            .max(track_room),
        node_gap: if dir.lr { NODE_GAP_LR } else { NODE_GAP_TD },
        pull_sources: true,
        transpose: true,
        frame_sides: true,
        max_crossing_iter: 48,
        ..LayoutConfig::default()
    }
}
