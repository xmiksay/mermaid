//! Flowchart edge geometry: the control points an edge is drawn through, built
//! in centre space and clipped to the end shapes last. Shared by the
//! canvas-measuring pass and the drawing pass.

use std::collections::HashMap;

use crate::parse::{EdgeCurve, EdgeHead, EdgeLine, FlowEdge};
use crate::sugiyama::LayoutConfig;
use crate::svg::builder::curve_basis_points;
use crate::svg::geometry::clip_polyline;
use crate::svg::style::ResolvedStyle;

use super::approach::{approaches, bend_toward, Approach};
use super::detour::{detour_all, DetourEdge, Obstacle};
use super::edges::{basis_control_points, clip_end, marker_reach, EdgeGeometry, EndClip};
use super::round::{is_round, nudge_round_tips, RoundEnd};
use super::slots::{kind, marker_width, slot_offsets};

pub(super) type Pt = (f64, f64);
/// A label the layout placed (#404): its centre, a waypoint the edge must
/// keep, and its size.
pub(super) type Pin = (Pt, Pt);

/// Below this flow-axis offset two ends sit in one rank.
pub(super) const ALIGNED_EPS: f64 = 2.0;
/// Clearance between an arrowhead's base and the point where the curve may
/// start to turn.
pub(super) const LEAD_MARGIN: f64 = 4.0;

/// One edge, resolved: what is drawn and what its label is placed along.
#[derive(Clone)]
pub(super) struct EdgePath {
    /// Control points handed to the curve builder.
    pub(super) ctrl: Vec<Pt>,
    /// Polyline the label is placed along.
    pub(super) label: Vec<Pt>,
    pub(super) curve: EdgeCurve,
    pub(super) style: ResolvedStyle,
    /// Where the layout placed the label, if it did.
    pub(super) pin: Option<Pt>,
}

impl EdgePath {
    pub(super) fn shift(&mut self, dx: f64, dy: f64) {
        let pts = self.ctrl.iter_mut().chain(self.label.iter_mut());
        for p in pts.chain(self.pin.iter_mut()) {
            p.0 += dx;
            p.1 += dy;
        }
    }

    /// Points on the drawn curve (sampled for basis), what the canvas
    /// measures so only a real overflow moves it.
    pub(super) fn drawn_points(&self) -> Vec<Pt> {
        match self.curve {
            EdgeCurve::Linear | EdgeCurve::Step => self.ctrl.clone(),
            _ => curve_basis_points(&self.ctrl),
        }
    }
}

/// One edge as the router needs it. `paired` marks a self-loop or one half of
/// an opposite pair: those, cluster ends and linear/step curves keep the plain
/// clip-first route.
pub(super) struct EdgeIn<'a> {
    pub(super) geom: EdgeGeometry,
    pub(super) edge: &'a FlowEdge,
    pub(super) curve: EdgeCurve,
    pub(super) style: ResolvedStyle,
    pub(super) horizontal: bool,
    pub(super) paired: bool,
    pub(super) pin: Option<Pin>,
    /// The label's obstacle id, when it is pinned.
    pub(super) label_id: Option<&'a str>,
}

impl EdgeIn<'_> {
    pub(super) fn plain(&self) -> bool {
        let (start, end, _) = &self.geom;
        self.paired
            || start.shape.is_none()
            || end.shape.is_none()
            || matches!(self.curve, EdgeCurve::Linear | EdgeCurve::Step)
            || self.skips_ranks()
    }

    /// A two-point edge spanning more than one rank gap: the layout never
    /// routed it (a local `direction` replaces a cross-lane route with a bare
    /// line), so an S through the ranks it skips would run through their
    /// nodes.
    fn skips_ranks(&self) -> bool {
        let (start, end, pts) = &self.geom;
        let f = self.axes().0;
        let half = |n: &EndClip| axes(n.size)[f] / 2.0;
        let gap = (end.center_on(f) - start.center_on(f)).abs() - half(start) - half(end);
        pts.len() == 2 && gap > 2.0 * LayoutConfig::default().layer_gap
    }

    /// The flow and cross axis indices.
    pub(super) fn axes(&self) -> (usize, usize) {
        if self.horizontal {
            (0, 1)
        } else {
            (1, 0)
        }
    }

    /// The marker at end `which` (0 start, 1 end).
    pub(super) fn head(&self, which: usize) -> EdgeHead {
        [self.edge.tail, self.edge.head][which]
    }

    pub(super) fn node(&self, which: usize) -> &EndClip {
        if which == 0 {
            &self.geom.0
        } else {
            &self.geom.1
        }
    }

    pub(super) fn lead(&self, which: usize) -> f64 {
        marker_reach(self.head(which)).map_or(0.0, |r| r * self.stroke() + LEAD_MARGIN)
    }

    /// The stroke width: a usable `linkStyle` override, else the line kind's.
    pub(super) fn stroke(&self) -> f64 {
        let default = if self.edge.line == EdgeLine::Thick {
            3.0
        } else {
            1.5
        };
        self.style
            .stroke_width
            .as_deref()
            .and_then(|w| w.trim().parse::<f64>().ok())
            .filter(|w| w.is_finite() && *w >= 0.0)
            .unwrap_or(default)
    }
}

/// Route every edge; `None` stays `None` (invisible or unresolved). Edges
/// that would run through one of the `obstacles` are detoured (kept off the
/// subgraph `frames` borders) before the round tips are nudged apart, so a
/// re-aimed round end is nudged too.
pub(super) fn route_all(
    ins: Vec<Option<EdgeIn>>,
    obstacles: &[Obstacle],
    frames: &[[f64; 4]],
) -> Vec<Option<EdgePath>> {
    let aps: Vec<[Option<Approach>; 2]> = ins
        .iter()
        .map(|e| e.as_ref().map_or([None, None], approaches))
        .collect();
    let (slotted, bends) = slot_offsets(&ins, &aps);
    // An end without a slot on its side keeps its own ray.
    let offsets: Vec<[f64; 2]> = slotted
        .iter()
        .map(|o| o.map(|x| x.unwrap_or(0.0)))
        .collect();
    let aps: Vec<[Option<Approach>; 2]> = aps
        .into_iter()
        .zip(&ins)
        .zip(bends)
        .zip(&slotted)
        .map(|(((mut ap, e), b), off)| {
            for (a, o) in ap.iter_mut().zip(off) {
                if o.is_none() {
                    *a = None;
                }
            }
            match (e, b) {
                (Some(e), Some(b)) => bend_toward(e, ap, b),
                _ => ap,
            }
        })
        .collect();
    // Unlabelled parallel edges are drawn along one route: the first of
    // them names it.
    fn share<'e>(e: &'e EdgeIn) -> Option<(&'e str, &'e str)> {
        e.pin
            .is_none()
            .then_some((e.edge.from.as_str(), e.edge.to.as_str()))
    }
    let mut first: HashMap<(&str, &str), usize> = HashMap::new();
    let routes: Vec<usize> = ins
        .iter()
        .enumerate()
        .map(|(i, e)| match e.as_ref().and_then(share) {
            Some(k) => *first.entry(k).or_insert(i),
            None => i,
        })
        .collect();
    let round: Vec<RoundEnd> = ins
        .iter()
        .enumerate()
        .filter_map(|(i, e)| Some((i, e.as_ref()?)))
        .flat_map(|(i, e)| {
            let routes = &routes;
            (0..2).filter_map(move |which| round_end(i, e, which, routes))
        })
        .collect();
    let detours: Vec<Option<DetourEdge>> = ins
        .iter()
        .enumerate()
        .map(|(index, e)| {
            e.as_ref().map(|e| DetourEdge {
                ends: [e.edge.from.as_str(), e.edge.to.as_str()],
                clips: [e.geom.0, e.geom.1],
                leads: [e.lead(0), e.lead(1)],
                flow: e.axes().0,
                index,
                label: e.label_id.zip(e.pin),
            })
        })
        .collect();
    let mut paths: Vec<Option<EdgePath>> = ins
        .into_iter()
        .zip(aps.iter().zip(offsets))
        .map(|(e, (ap, off))| e.map(|e| route_edge(e, ap, off)))
        .collect();
    let scene = detour_all(&mut paths, &detours, obstacles, frames);
    let clear = |i: usize, ctrl: &[Pt], which: usize| {
        detours
            .get(i)
            .and_then(Option::as_ref)
            .is_none_or(|e| scene.keeps_clear(e, ctrl, which))
    };
    nudge_round_tips(&round, &mut paths, &clear);
    paths
}

/// End `which` of edge `i` when it lands on a round node.
fn round_end<'a>(i: usize, e: &EdgeIn<'a>, which: usize, routes: &[usize]) -> Option<RoundEnd<'a>> {
    let node = e.node(which);
    node.shape.filter(|&s| is_round(s))?;
    Some(RoundEnd {
        edge: i,
        which,
        id: if which == 0 { &e.edge.from } else { &e.edge.to },
        node: *node,
        kind: kind(e.head(which)),
        width: (marker_width(e.head(which)) * e.stroke()).min(1e4),
        lead: e.lead(which),
        movable: e.edge.from != e.edge.to,
        route: routes[i],
    })
}

/// Build an edge's control points: approach points (moved across by the
/// end's slot `off`), the routed waypoints, one straight lead-in per marked
/// end, then the clip onto each end shape.
fn route_edge(e: EdgeIn, ap: &[Option<Approach>; 2], off: [f64; 2]) -> EdgePath {
    let (start, end, pts) = &e.geom;
    if e.plain() {
        // A labelled loop ends on the line of its square run: clipped toward
        // that end, not the centre, it meets the face square-on.
        let looped = e.edge.from == e.edge.to && e.pin.is_some();
        let toward = |c: &EndClip, p: Option<&Pt>| match (looped, p) {
            (true, Some(&center)) => EndClip { center, ..*c },
            _ => *c,
        };
        let (start, end) = (toward(start, pts.first()), toward(end, pts.last()));
        let label = clip_polyline(pts, |p| clip_end(p, &start), |p| clip_end(p, &end));
        let ctrl = match e.curve {
            EdgeCurve::Linear | EdgeCurve::Step => label.clone(),
            _ => basis_control_points(&label),
        };
        return EdgePath {
            ctrl,
            label,
            curve: e.curve,
            style: e.style,
            pin: e.pin.map(|p| p.0),
        };
    }
    let c = e.axes().1;
    // Ends that line up across the gap join with one straight line; when
    // either had to move off its face centre, both move so it stays straight.
    let aligned = pts.len() == 2
        && ap.iter().all(Option::is_some)
        && (start.center_on(c) - end.center_on(c)).abs() < ALIGNED_EPS;
    // The shared shift stays on the narrower of the two faces.
    let room = (axes(start.size)[c].min(axes(end.size)[c]) / 2.0 - 4.0).max(0.0);
    let off = match off {
        [s, t] if aligned => {
            let o = if s.abs() >= t.abs() { s } else { t };
            [o.max(-room).min(room); 2]
        }
        off => off,
    };
    // A slotted end aims at its own slot, so a rect is entered square-on.
    let aim = |which: usize| {
        let node = e.node(which);
        let mut center = node.center;
        *axis_mut(&mut center, c) += off[which];
        EndClip {
            center,
            size: node.size,
            shape: node.shape,
        }
    };
    let (aim_s, aim_t) = (aim(0), aim(1));
    let point = |which: usize| {
        ap[which].as_ref().map(|a| {
            let mut p = e.node(which).center;
            *axis_mut(&mut p, a.f) = a.depth;
            *axis_mut(&mut p, c) += off[which];
            p
        })
    };
    let mut inner: Vec<Pt> = Vec::new();
    if !aligned {
        inner.extend(point(0));
        inner.extend(&pts[1..pts.len() - 1]);
        inner.extend(point(1));
    }
    let ctrl = match (inner.first(), inner.last()) {
        (Some(&first), Some(&last)) => {
            let (p_s, p_t) = (clip_end(first, &aim_s), clip_end(last, &aim_t));
            let mut ctrl = vec![p_s];
            ctrl.extend(lead_in(p_s, first, e.lead(0)));
            ctrl.extend(&inner);
            ctrl.extend(lead_in(p_t, last, e.lead(1)));
            ctrl.push(p_t);
            ctrl
        }
        _ => vec![
            clip_end(aim_t.center, &aim_s),
            clip_end(aim_s.center, &aim_t),
        ],
    };
    EdgePath {
        label: ctrl.clone(),
        ctrl,
        curve: e.curve,
        style: e.style,
        pin: e.pin.map(|p| p.0),
    }
}

pub(super) fn axes(p: Pt) -> [f64; 2] {
    [p.0, p.1]
}

fn axis_mut(p: &mut Pt, axis: usize) -> &mut f64 {
    if axis == 0 {
        &mut p.0
    } else {
        &mut p.1
    }
}

/// A point `len` out from the face point `face` toward `toward`, so the last
/// stretch under the marker is a straight run along the clip ray. `None` for
/// an unmarked end (`len` 0), or when `toward` is already that close: the run
/// to it is straight anyway.
fn lead_in(face: Pt, toward: Pt, len: f64) -> Option<Pt> {
    let (dx, dy) = (toward.0 - face.0, toward.1 - face.1);
    let d = dx.hypot(dy);
    (len > 0.0 && d > len + 1.0).then(|| (face.0 + dx / d * len, face.1 + dy / d * len))
}

#[cfg(test)]
mod tests;
