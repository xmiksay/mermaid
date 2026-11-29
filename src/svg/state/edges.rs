//! Transition rendering: the curved connector between two states, its label,
//! and clipping each end to the boundary of the shape it touches.

use std::collections::HashMap;

use crate::parse::StateDiagram;
use crate::parse::{State, StateKind, StateTransition};
use crate::sugiyama::NodeId;
use crate::svg::builder::{curve_basis_path, SvgBuilder};
use crate::svg::geometry::{clip_circle, clip_polyline, clip_rect, clip_rhombus};
use crate::svg::graph_edges::{
    cut_at_box, frame_loop, frame_loops, label_size, nested_exit, side_exit,
};
use crate::svg::theme::Theme;

use super::composite::endpoint_clip;
use super::square::squared;
use super::{StateEndClip, CHOICE_H, CHOICE_W, PSEUDO_R};

/// A transition's polyline, clipped to the shape each end touches. Real
/// node→node transitions keep their routed polyline; an endpoint that is a
/// composite cluster has no layout route, so it is a straight connector
/// clipped to the cluster box. `None` for an unknown endpoint.
#[allow(clippy::too_many_arguments)]
pub(super) fn transition_line(
    tr: &StateTransition,
    id_to_u32: &HashMap<String, NodeId>,
    states: &[State],
    sizes: &[(f64, f64)],
    pos: &HashMap<NodeId, (f64, f64)>,
    boxes: &HashMap<String, (f64, f64, f64, f64)>,
    route: Option<&Vec<(f64, f64)>>,
    (at, flow): ([Option<f64>; 2], usize),
) -> Option<Vec<(f64, f64)>> {
    let mut start = endpoint_clip(&tr.from, id_to_u32, states, sizes, pos, boxes)?;
    let mut end = endpoint_clip(&tr.to, id_to_u32, states, sizes, pos, boxes)?;
    let straight = match route {
        Some(_) => Vec::new(),
        None => inside_line(&mut start, &mut end),
    };
    let mut pts = route.unwrap_or(&straight).clone();
    // An end at a composite was laid out to a state inside it: the route
    // stops where it reaches the frame (#397), a point clip there.
    if route.is_some() {
        for (clip, at_end) in [(&mut end, true), (&mut start, false)] {
            if clip.kind.is_some() {
                continue;
            }
            let (c, s) = (clip.center, clip.size);
            let b = [
                c.0 - s.0 / 2.0,
                c.1 - s.1 / 2.0,
                c.0 + s.0 / 2.0,
                c.1 + s.1 / 2.0,
            ];
            if let Some(r) = cut_at_box(&pts, b, at_end) {
                let x = if at_end { r.last() } else { r.first() };
                if let Some(&x) = x {
                    (clip.center, clip.size) = (x, (0.0, 0.0));
                }
                pts = r;
            }
        }
    }
    let pts = &pts;
    // A labelled self-loop ends on the line of its square run (off the
    // centre): clipped toward that end, it meets the face square-on.
    if tr.from == tr.to && tr.label.is_some() {
        if let (Some(&a), Some(&b)) = (pts.first(), pts.last()) {
            (start.center, end.center) = (a, b);
        }
    }
    // Squared ends (#404) sit on their own columns: clipped toward those
    // moved ends, they meet their flow faces square-on.
    let pts = match squared(pts, [&start, &end], at, flow) {
        Some(sq) => {
            if let (Some(&a), Some(&b)) = (sq.first(), sq.last()) {
                (start.center, end.center) = (a, b);
            }
            sq
        }
        None => pts.clone(),
    };
    Some(clip_polyline(
        &pts,
        |p| clip_end(p, &start),
        |p| clip_end(p, &end),
    ))
}

/// The line of a transition the layout does not see (#397): a state to the
/// composite holding it leaves by the nearest side below the title band, a
/// composite to one holding it crosses the gap between their frames; ends
/// on a frame become point clips there. Otherwise centre to centre.
fn inside_line(start: &mut StateEndClip, end: &mut StateEndClip) -> Vec<(f64, f64)> {
    let frame = |c: &StateEndClip| {
        let (p, s) = (c.center, c.size);
        [
            p.0 - s.0 / 2.0,
            p.1 - s.1 / 2.0,
            p.0 + s.0 / 2.0,
            p.1 + s.1 / 2.0,
        ]
    };
    let pin = |c: &mut StateEndClip, at: (f64, f64)| {
        (c.center, c.size) = (at, (0.0, 0.0));
    };
    if start.center == end.center && start.size == end.size {
        if start.kind.is_none() {
            let pts = frame_loop(frame(start), (32.0, 12.0), false);
            if let (Some(&a), Some(&b)) = (pts.first(), pts.last()) {
                pin(start, a);
                pin(end, b);
            }
            return pts;
        }
        return vec![start.center, end.center];
    }
    let line = match (start.kind.is_none(), end.kind.is_none()) {
        (true, false) => side_exit(frame(start), end.center).map(|x| (x, end.center)),
        (false, true) => side_exit(frame(end), start.center).map(|x| (start.center, x)),
        (true, true) => nested_exit(frame(start), frame(end))
            .or_else(|| nested_exit(frame(end), frame(start)).map(|(p, q)| (q, p))),
        _ => None,
    };
    let Some((a, b)) = line else {
        return vec![start.center, end.center];
    };
    if start.kind.is_none() {
        pin(start, a);
    }
    if end.kind.is_none() {
        pin(end, b);
    }
    vec![a, b]
}

/// Draws a transition's clipped polyline.
pub(super) fn draw_transition(svg: &mut SvgBuilder, clipped: &[(f64, f64)], theme: &Theme) {
    let flow_edge_stroke = &theme.flow_edge_stroke;
    svg.path(
        &curve_basis_path(clipped),
        &format!(
            "fill=\"none\" stroke=\"{flow_edge_stroke}\" stroke-width=\"1.5\" \
             marker-end=\"url(#state-arrow)\""
        ),
    );
}

pub(super) fn clip_end(from: (f64, f64), clip: &StateEndClip) -> (f64, f64) {
    match clip.kind {
        Some(kind) => clip_to_state(from, clip.center, clip.size, kind),
        None => clip_rect(from, clip.center, clip.size),
    }
}

fn clip_to_state(
    from: (f64, f64),
    center: (f64, f64),
    size: (f64, f64),
    kind: StateKind,
) -> (f64, f64) {
    match kind {
        StateKind::Start | StateKind::End | StateKind::History { .. } => {
            clip_circle(from, center, PSEUDO_R)
        }
        StateKind::Choice => clip_rhombus(from, center, (CHOICE_W, CHOICE_H)),
        _ => clip_rect(from, center, size),
    }
}

/// Every loop from a composite back to itself: per transition, its `(far,
/// near)` (`graph_edges::frame_loops`), and per composite the room past
/// its frame they need.
pub(super) fn composite_loops(
    d: &StateDiagram,
    font_size: f64,
    across: bool,
) -> (HashMap<usize, (f64, f64)>, HashMap<usize, f64>) {
    let (mut each, mut room) = (HashMap::new(), HashMap::new());
    for (c, comp) in d.composites.iter().enumerate() {
        let own: Vec<usize> = (0..d.transitions.len())
            .filter(|&k| d.transitions[k].from == comp.id && d.transitions[k].to == comp.id)
            .collect();
        if own.is_empty() {
            continue;
        }
        let labels: Vec<Option<(f64, f64)>> = own
            .iter()
            .map(|&k| Some(label_size(d.transitions[k].label.as_ref()?, font_size)))
            .collect();
        let (specs, r) = frame_loops(&labels, across);
        each.extend(own.into_iter().zip(specs));
        room.insert(c, r);
    }
    (each, room)
}

/// `clusters` with each composite's loop room past its frame.
pub(super) fn with_loop_room(
    mut clusters: Vec<crate::sugiyama::Cluster>,
    room: &HashMap<usize, f64>,
) -> Vec<crate::sugiyama::Cluster> {
    for (&c, &r) in room {
        if let Some(cl) = clusters.get_mut(c) {
            cl.margin = r;
        }
    }
    clusters
}
