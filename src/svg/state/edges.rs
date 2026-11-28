//! Transition rendering: the curved connector between two states, its label,
//! and clipping each end to the boundary of the shape it touches.

use std::collections::HashMap;

use crate::parse::{State, StateKind, StateTransition};
use crate::sugiyama::NodeId;
use crate::svg::builder::{curve_basis_path, SvgBuilder};
use crate::svg::geometry::{clip_circle, clip_polyline, clip_rect, clip_rhombus};
use crate::svg::theme::Theme;

use super::composite::endpoint_clip;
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
    square: Option<usize>,
) -> Option<Vec<(f64, f64)>> {
    let mut start = endpoint_clip(&tr.from, id_to_u32, states, sizes, pos, boxes)?;
    let mut end = endpoint_clip(&tr.to, id_to_u32, states, sizes, pos, boxes)?;
    let straight = vec![start.center, end.center];
    let pts = route.unwrap_or(&straight);
    // A labelled self-loop ends on the line of its square run (off the
    // centre): clipped toward that end, it meets the face square-on.
    if tr.from == tr.to && tr.label.is_some() {
        if let (Some(&a), Some(&b)) = (pts.first(), pts.last()) {
            (start.center, end.center) = (a, b);
        }
    }
    let pts = match square {
        Some(flow) if tr.from != tr.to && pts.len() > 2 => square_head(pts, &end, flow),
        _ => pts.clone(),
    };
    Some(clip_polyline(
        &pts,
        |p| clip_end(p, &start),
        |p| clip_end(p, &end),
    ))
}

/// How far off its flow face a squared end turns toward its route.
const SQUARE_RUN: f64 = 16.0;

/// A routed transition whose head's last waypoint lies a rank away along
/// the `flow` axis gets a waypoint square off the target's flow face, so the
/// arrow meets it head-on rather than at a slant onto a side face, which a
/// labelled self-loop keeps for itself (#404). The bare start keeps its ray.
fn square_head(pts: &[(f64, f64)], end: &StateEndClip, flow: usize) -> Vec<(f64, f64)> {
    let ax = |p: (f64, f64), a: usize| if a == 0 { p.0 } else { p.1 };
    let at = |c: (f64, f64), f: f64| if flow == 0 { (f, c.1) } else { (c.0, f) };
    let off = |n: &StateEndClip, toward: (f64, f64)| {
        let (c, half) = (ax(n.center, flow), ax(n.size, flow) / 2.0);
        let d = ax(toward, flow) - c;
        (d.abs() > half + 2.0 * SQUARE_RUN)
            .then(|| at(n.center, c + d.signum() * (half + SQUARE_RUN)))
    };
    let n = pts.len();
    let mut out = pts[..n - 1].to_vec();
    out.extend(off(end, pts[n - 2]));
    out.push(pts[n - 1]);
    out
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

fn clip_end(from: (f64, f64), clip: &StateEndClip) -> (f64, f64) {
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
