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
    // A squared head ends off the centre, on its own column: clipped
    // toward that end, it meets the face square-on.
    if pts.len() != route.map_or(0, Vec::len) && route.is_some() {
        if let Some(&last) = pts.last() {
            end.center = last;
        }
    }
    Some(clip_polyline(
        &pts,
        |p| clip_end(p, &start),
        |p| clip_end(p, &end),
    ))
}

/// How far off its flow face a squared end turns toward its route.
const SQUARE_RUN: f64 = 16.0;

/// For a target with a labelled self-loop (#404): a routed transition whose
/// head would land on a side face, which the loop keeps for itself, and
/// whose last waypoint lies a rank away along the `flow` axis gets a
/// waypoint square off the target's flow face — at the cross position the
/// head would have landed at, kept a corner's margin inside the face — so
/// it meets that face head-on. A composite target is left alone.
fn square_head(pts: &[(f64, f64)], end: &StateEndClip, flow: usize) -> Vec<(f64, f64)> {
    let n = pts.len();
    if end.kind.is_none() {
        return pts.to_vec();
    }
    let ax = |p: (f64, f64), a: usize| if a == 0 { p.0 } else { p.1 };
    let cross = 1 - flow;
    let toward = pts[n - 2];
    let hit = clip_end(toward, end);
    let (c, half) = (ax(end.center, flow), ax(end.size, flow) / 2.0);
    let (cc, chalf) = (ax(end.center, cross), ax(end.size, cross) / 2.0);
    let d = ax(toward, flow) - c;
    // On the flow face already, or no room for the square run: as it was.
    let on_side = (ax(hit, cross) - cc).abs() >= chalf - 0.5;
    if !on_side || d.abs() <= half + 2.0 * SQUARE_RUN {
        return pts.to_vec();
    }
    let margin = (chalf - SQUARE_MARGIN).max(0.0);
    let x = cc + (ax(hit, cross) - cc).clamp(-margin, margin);
    let f = c + d.signum() * (half + SQUARE_RUN);
    let mut out = pts[..n - 1].to_vec();
    out.push(if flow == 0 { (f, x) } else { (x, f) });
    // The end itself moves to that cross position, so the head is clipped
    // square onto the face there.
    let last = pts[n - 1];
    out.push(if flow == 0 { (last.0, x) } else { (x, last.1) });
    out
}

/// How far inside a face's corners a squared head lands.
const SQUARE_MARGIN: f64 = 10.0;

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
