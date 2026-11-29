//! Every flowchart edge's drawn geometry, resolved once for the canvas
//! measurement and the drawing.

use std::collections::HashMap;

use crate::parse::{EdgeHead, EdgeLine, FlowchartDiagram, NodeShape};
use crate::sugiyama::{NodeId, RouteKey};
use crate::svg::graph_edges::label_size;
use crate::svg::style::resolve_edge_style;

use super::detour::Obstacle;
use super::directions::{edge_horizontal, local_axes};
use super::edges::{resolve_edge_geometry, EndClip};
use super::frame_ends;
use super::route::{route_all, EdgeIn, EdgePath, Pin, Pt};
use crate::svg::graph_edges::{frame_loop, frame_loop_label};

/// Where the nodes, frames and routes ended up, in screen space.
pub(super) struct Geo<'g> {
    pub(super) id_to_u32: &'g HashMap<String, NodeId>,
    pub(super) node_sizes: &'g [(f64, f64)],
    pub(super) pos: &'g HashMap<NodeId, (f64, f64)>,
    pub(super) boxes: &'g HashMap<String, (f64, f64, f64, f64)>,
    pub(super) edge_pts: &'g HashMap<RouteKey, Vec<(f64, f64)>>,
    /// Per edge, how far to slide each end cut at a frame along its border
    /// (`[start, end]`): apart from another edge laid out on the same pair.
    pub(super) slides: &'g [[f64; 2]],
    /// Each loop from a subgraph to itself: its `(far, near)`.
    pub(super) loops: &'g HashMap<usize, (f64, f64)>,
    /// A sideways flow: loops run below their frames.
    pub(super) across: bool,
}

/// Resolve every edge's drawn geometry once, for both the canvas measurement
/// and the drawing; `None` for an invisible link or an unknown endpoint.
/// `routes` holds each edge's route key and its label point, if the layout
/// placed one.
pub(super) fn route_edges(
    d: &FlowchartDiagram,
    geo: &Geo,
    routes: &[Option<(RouteKey, Option<Pt>)>],
    font_size: f64,
    titles: &[(String, Pt, Pt)],
) -> Vec<Option<EdgePath>> {
    let axes = local_axes(d);
    // Each placed label is an obstacle to every other edge (#404).
    let label_ids: Vec<String> = (0..d.edges.len()).map(|k| format!("\0label{k}")).collect();
    let pins: Vec<Option<Pin>> = d
        .edges
        .iter()
        .zip(routes)
        .enumerate()
        .map(|(ei, (e, r))| {
            let size = label_size(e.label.as_ref()?, font_size);
            // A frame loop's label sits beside it, not where the layout put
            // the frame's stand-in's.
            if let (Some(&(far, _)), Some(b)) = (geo.loops.get(&ei), geo.boxes.get(&e.from)) {
                let at = frame_loop_label([b.0, b.1, b.2, b.3], far, size, geo.across);
                return Some((at, size));
            }
            Some((r.as_ref()?.1?, size))
        })
        .collect();
    let mut ins: Vec<Option<EdgeIn>> = d
        .edges
        .iter()
        .enumerate()
        .map(|(ei, fedge)| {
            if fedge.line == EdgeLine::Invisible {
                return None;
            }
            let key = routes.get(ei).copied().flatten().map(|r| r.0);
            let mut geom = resolve_edge_geometry(
                fedge,
                geo.id_to_u32,
                &d.nodes,
                geo.node_sizes,
                geo.pos,
                geo.boxes,
                key.and_then(|k| geo.edge_pts.get(&k)),
            )?;
            if let Some(&s) = geo.slides.get(ei) {
                frame_ends::slide_cut_ends(&mut geom, s, [&fedge.from, &fedge.to], geo.boxes);
            }
            if let (Some(&spec), Some(b)) = (geo.loops.get(&ei), geo.boxes.get(&fedge.from)) {
                let pts = frame_loop([b.0, b.1, b.2, b.3], spec, geo.across);
                if let (Some(&p), Some(&q)) = (pts.first(), pts.last()) {
                    let point = |c| EndClip {
                        center: c,
                        size: (0.0, 0.0),
                        shape: None,
                    };
                    geom = (point(p), point(q), pts);
                }
            }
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
    // A frame title no place along its frame keeps clear is gone round.
    obstacles.extend(titles.iter().map(|(id, center, size)| Obstacle {
        id,
        node: EndClip {
            center: *center,
            size: *size,
            shape: Some(NodeShape::Rect),
        },
    }));
    let mut frames: Vec<[f64; 4]> = geo.boxes.values().map(|b| [b.0, b.1, b.2, b.3]).collect();
    frames.sort_by(|a, b| {
        a.iter()
            .zip(b)
            .fold(std::cmp::Ordering::Equal, |o, (x, y)| {
                o.then(x.total_cmp(y))
            })
    });
    frame_ends::spread_frame_ends(&mut ins, geo.boxes);
    let mut paths = route_all(ins, &obstacles, &frames);
    part_plain_ends(&mut paths, d, geo);
    paths
}

/// How far a bare end keeps from another edge's head on one node.
const TIP_CLEAR: f64 = 12.0;

/// An edge to or from a subgraph keeps its node end where its line lands
/// (no face slot): one that lands on another edge's head tip — an opposite
/// pair between a node and a frame — slides along the node's face, clear
/// of it (#397).
fn part_plain_ends(paths: &mut [Option<EdgePath>], d: &FlowchartDiagram, geo: &Geo) {
    let node = |id: &str| -> Option<(Pt, (f64, f64))> {
        let &u = geo.id_to_u32.get(id)?;
        Some((*geo.pos.get(&u)?, *geo.node_sizes.get(u as usize)?))
    };
    // (edge, which end, node centre and size, marked, point).
    let mut ends = Vec::new();
    for (k, (e, p)) in d.edges.iter().zip(paths.iter()).enumerate() {
        let Some(p) = p else { continue };
        for (which, id, other, head) in [(0, &e.from, &e.to, e.tail), (1, &e.to, &e.from, e.head)] {
            let at = if which == 0 {
                p.ctrl.first()
            } else {
                p.ctrl.last()
            };
            if let (Some(&at), Some(n)) = (at, node(id)) {
                let frame_line = node(other).is_none() && e.from != e.to;
                ends.push((k, which, n, head != EdgeHead::None, frame_line, at));
            }
        }
    }
    let mut moves: Vec<(usize, usize, Pt)> = Vec::new();
    for b in &ends {
        let (k, which, (c, size), marked, frame_line, at) = *b;
        if marked || !frame_line {
            continue;
        }
        let Some(tip) = ends
            .iter()
            .filter(|h| h.3 && h.0 != k && h.2 .0 == c)
            .map(|h| h.5)
            .find(|h| (h.0 - at.0).hypot(h.1 - at.1) < TIP_CLEAR)
        else {
            continue;
        };
        // Along the face it lands on: across a flat face, up a side.
        let flat = ((at.1 - c.1) / size.1).abs() >= ((at.0 - c.0) / size.0).abs();
        let (pos, from, lo, hi) = if flat {
            (
                at.0,
                tip.0,
                c.0 - size.0 / 2.0 + 4.0,
                c.0 + size.0 / 2.0 - 4.0,
            )
        } else {
            (
                at.1,
                tip.1,
                c.1 - size.1 / 2.0 + 4.0,
                c.1 + size.1 / 2.0 - 4.0,
            )
        };
        let away = if pos >= from { 1.0 } else { -1.0 };
        let mut to = from + away * TIP_CLEAR;
        if to < lo || to > hi {
            to = from - away * TIP_CLEAR;
        }
        let to = to.clamp(lo, hi.max(lo));
        moves.push((k, which, if flat { (to, at.1) } else { (at.0, to) }));
    }
    for (k, which, q) in moves {
        let Some(Some(p)) = paths.get_mut(k) else {
            continue;
        };
        for pts in [&mut p.ctrl, &mut p.label] {
            if let Some(e) = if which == 0 {
                pts.first_mut()
            } else {
                pts.last_mut()
            } {
                *e = q;
            }
        }
    }
}
