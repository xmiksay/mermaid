//! Every flowchart edge's drawn geometry, resolved once for the canvas
//! measurement and the drawing.

use std::collections::HashMap;

use crate::parse::{EdgeLine, FlowchartDiagram, NodeShape};
use crate::sugiyama::{NodeId, RouteKey};
use crate::svg::graph_edges::label_size;
use crate::svg::style::resolve_edge_style;

use super::detour::Obstacle;
use super::directions::{edge_horizontal, local_axes};
use super::edges::{resolve_edge_geometry, EndClip};
use super::route::{route_all, EdgeIn, EdgePath, Pin, Pt};
use crate::svg::graph_edges::frame_loop;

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
        .map(|(e, r)| {
            let at = r.as_ref()?.1?;
            Some((at, label_size(e.label.as_ref()?, font_size)))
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
                slide_cut_ends(&mut geom, s, [&fedge.from, &fedge.to], geo.boxes);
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
    spread_frame_ends(&mut ins, geo.boxes);
    route_all(ins, &obstacles, &frames)
}

/// Slide each end cut at a frame (a point clip on its border) along that
/// border by `by`, kept 8px inside its corners.
fn slide_cut_ends(
    geom: &mut super::edges::EdgeGeometry,
    by: [f64; 2],
    ids: [&str; 2],
    boxes: &HashMap<String, (f64, f64, f64, f64)>,
) {
    for (which, (&d, id)) in by.iter().zip(ids).enumerate() {
        let clip = if which == 0 { &mut geom.0 } else { &mut geom.1 };
        let (Some(&(x0, y0, x1, y1)), true) = (boxes.get(id), d != 0.0 && clip.shape.is_none())
        else {
            continue;
        };
        if clip.size != (0.0, 0.0) {
            continue;
        }
        let p = clip.center;
        let on_flat = (p.1 - y0).abs() < 1e-6 || (p.1 - y1).abs() < 1e-6;
        let q = if on_flat {
            ((p.0 + d).clamp(x0 + 8.0, (x1 - 8.0).max(x0 + 8.0)), p.1)
        } else {
            (p.0, (p.1 + d).clamp(y0 + 8.0, (y1 - 8.0).max(y0 + 8.0)))
        };
        clip.center = q;
        let pts = &mut geom.2;
        if let Some(e) = if which == 0 {
            pts.first_mut()
        } else {
            pts.last_mut()
        } {
            *e = q;
        }
    }
}

/// How far apart ends meeting one frame's side sit: a head and a margin.
const FRAME_END_GAP: f64 = 20.0;

/// Spread ends cut at one frame's side that would land on each other —
/// edges from different places into one subgraph — along that side, in
/// the order their lines come from, kept 8px inside its corners (closer
/// together where the side is short) (#397). A frame's loops to itself
/// keep their own ends.
fn spread_frame_ends(ins: &mut [Option<EdgeIn>], boxes: &HashMap<String, (f64, f64, f64, f64)>) {
    // (frame, side: 0 top, 1 bottom, 2 left, 3 right) -> (edge, which end).
    let mut sides: HashMap<(&str, u8), Vec<(usize, usize)>> = HashMap::new();
    for (i, e) in ins.iter().enumerate() {
        let Some(e) = e else { continue };
        if e.edge.from == e.edge.to {
            continue;
        }
        for which in 0..2 {
            let (clip, id) = if which == 0 {
                (&e.geom.0, e.edge.from.as_str())
            } else {
                (&e.geom.1, e.edge.to.as_str())
            };
            let Some(&(x0, y0, x1, y1)) = boxes.get(id) else {
                continue;
            };
            if clip.shape.is_some() || clip.size != (0.0, 0.0) {
                continue;
            }
            let p = clip.center;
            let side = [
                (p.1 - y0).abs(),
                (p.1 - y1).abs(),
                (p.0 - x0).abs(),
                (p.0 - x1).abs(),
            ]
            .iter()
            .enumerate()
            .min_by(|a, b| a.1.total_cmp(b.1))
            .map_or(0, |(k, _)| k as u8);
            sides.entry((id, side)).or_default().push((i, which));
        }
    }
    // The stretch of each frame's side its loops to itself leave and enter
    // by: other ends keep out of it.
    let mut bands: HashMap<(&str, u8), (f64, f64)> = HashMap::new();
    for e in ins.iter().flatten().filter(|e| e.edge.from == e.edge.to) {
        let (Some(&b), Some(&p), Some(&q)) = (
            boxes.get(e.edge.from.as_str()),
            e.geom.2.first(),
            e.geom.2.last(),
        ) else {
            continue;
        };
        let (side, a, z) = if (p.0 - b.2).abs() < 1e-6 {
            (3, p.1, q.1)
        } else {
            (1, p.0, q.0)
        };
        let band = bands
            .entry((e.edge.from.as_str(), side))
            .or_insert((f64::INFINITY, f64::NEG_INFINITY));
        *band = (band.0.min(a.min(z) - 14.0), band.1.max(a.max(z) + 14.0));
    }
    let mut moves: Vec<(usize, usize, Pt)> = Vec::new();
    for ((id, side), ends) in &sides {
        let Some(&(x0, y0, x1, y1)) = boxes.get(*id) else {
            continue;
        };
        let along = usize::from(*side >= 2);
        let at = |i: usize, which: usize| -> Option<(Pt, Pt)> {
            let e = ins.get(i)?.as_ref()?;
            let pts = &e.geom.2;
            let (p, from) = if which == 0 {
                (*pts.first()?, *pts.get(1)?)
            } else {
                (*pts.last()?, *pts.get(pts.len().checked_sub(2)?)?)
            };
            Some((p, from))
        };
        let coord = |p: Pt| if along == 0 { p.0 } else { p.1 };
        let mut placed: Vec<(f64, f64, usize, usize, Pt)> = ends
            .iter()
            .filter_map(|&(i, w)| at(i, w).map(|(p, from)| (coord(p), coord(from), i, w, p)))
            .collect();
        let band = bands.get(&(*id, *side)).copied();
        let (lo, hi) = if along == 0 {
            (x0 + 8.0, x1 - 8.0)
        } else {
            (y0 + 8.0, y1 - 8.0)
        };
        // Out of the loops' stretch, to its nearer end that fits the side.
        let clear = |c: f64| match band {
            Some((a, z)) if c > a && c < z => {
                if (c - a < z - c && a >= lo) || z > hi {
                    a
                } else {
                    z
                }
            }
            _ => c,
        };
        placed.sort_by(|a, b| a.1.total_cmp(&b.1).then(a.2.cmp(&b.2)));
        let crowded = placed
            .windows(2)
            .any(|w| (w[0].0 - w[1].0).abs() < FRAME_END_GAP);
        if !crowded {
            for &(c, _, i, w, p) in &placed {
                let d = clear(c);
                if d != c {
                    moves.push((i, w, if along == 0 { (d, p.1) } else { (p.0, d) }));
                }
            }
            continue;
        }
        let n = placed.len() as f64;
        let mean = placed.iter().map(|p| p.0).sum::<f64>() / n;
        // On a side too short for them all, closer together, never stacked.
        let gap = FRAME_END_GAP.min((hi - lo).max(0.0) / (n - 1.0));
        let span = gap * (n - 1.0);
        let start = (mean - span / 2.0).max(lo).min((hi - span).max(lo));
        for (k, &(_, _, i, w, p)) in placed.iter().enumerate() {
            let c = clear(start + gap * k as f64);
            let q = if along == 0 { (c, p.1) } else { (p.0, c) };
            moves.push((i, w, q));
        }
    }
    for (i, which, q) in moves {
        let Some(Some(e)) = ins.get_mut(i) else {
            continue;
        };
        let clip = if which == 0 {
            &mut e.geom.0
        } else {
            &mut e.geom.1
        };
        clip.center = q;
        let pts = &mut e.geom.2;
        if let Some(p) = if which == 0 {
            pts.first_mut()
        } else {
            pts.last_mut()
        } {
            *p = q;
        }
    }
}
