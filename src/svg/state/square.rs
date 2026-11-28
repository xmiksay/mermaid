//! Ends squared off a flow face (#404). A state with a labelled self-loop
//! keeps its side face for the loop, so every routed transition end on it —
//! head or tail — meets one of its flow faces head-on instead, the ends on
//! one face spread a marker apart in the order they come from.

use std::collections::{BTreeMap, HashSet};

use crate::parse::StateTransition;

use super::edges::clip_end;
use super::StateEndClip;

pub(super) type Pt = (f64, f64);

/// How far off its flow face a squared end turns toward its route.
pub(super) const SQUARE_RUN: f64 = 16.0;
/// How far inside a face's corners a squared end lands: clear of a loop's
/// head on the side face.
const SQUARE_MARGIN: f64 = 16.0;
/// Room between two squared ends on one face: the state arrow (15px wide at
/// its 1.5px stroke) and a margin.
const SQUARE_GAP: f64 = 19.0;

/// One routed end that may be squared: transition `k`, end `which` (0 the
/// tail, 1 the head), on the node `id` whose outline is `clip`, its route
/// `pts`, and `hit`, where the end would land unsquared.
pub(super) struct Candidate<'a> {
    pub(super) k: usize,
    pub(super) which: usize,
    pub(super) id: &'a str,
    pub(super) clip: StateEndClip,
    pub(super) toward: Pt,
    pub(super) hit: Pt,
}

/// The flow-face length a state with a labelled self-loop needs so `m`
/// squared ends could sit a gap apart on one face, kept off its corners.
pub(super) fn face_for(m: usize) -> f64 {
    SQUARE_GAP * m.saturating_sub(1) as f64 + 2.0 * SQUARE_MARGIN
}

/// Every routed end on a state with a labelled self-loop (`looped`): the
/// ends a plan may square. `route` gives transition `k`'s route, `clip` a
/// state's outline.
pub(super) fn candidates<'a>(
    transitions: &'a [StateTransition],
    looped: &HashSet<&str>,
    route: impl Fn(usize) -> Option<&'a Vec<Pt>>,
    clip: impl Fn(&str) -> Option<StateEndClip>,
) -> Vec<Candidate<'a>> {
    let mut out = Vec::new();
    for (k, tr) in transitions.iter().enumerate() {
        let Some(pts) = route(k).filter(|p| p.len() >= 2 && tr.from != tr.to) else {
            continue;
        };
        for (which, id) in [(0, tr.from.as_str()), (1, tr.to.as_str())] {
            let Some(c) = clip(id).filter(|_| looped.contains(id)) else {
                continue;
            };
            let toward = if which == 0 {
                pts[1]
            } else {
                pts[pts.len() - 2]
            };
            out.push(Candidate {
                k,
                which,
                id,
                hit: clip_end(toward, &c),
                clip: c,
                toward,
            });
        }
    }
    out
}

fn ax(p: Pt, a: usize) -> f64 {
    if a == 0 {
        p.0
    } else {
        p.1
    }
}

/// One end on a face: where it would land (cross offset), transition, which
/// end, the face's margin, and the cross coordinate its line comes from.
type FaceEnd = (f64, usize, usize, f64, f64);

/// The cross offset from its node's centre (`flow` is the flow axis) each
/// squared end lands at, per transition and end — relative, so it holds
/// however the drawing is shifted after. An end is squared when its node is not a
/// composite and its neighbouring waypoint lies a rank away; the ends on one
/// face keep the order their lines come from, near where they would have
/// landed, a `SQUARE_GAP` apart within the face's margin (closer on a short
/// face).
pub(super) fn plan(cands: &[Candidate], n: usize, flow: usize) -> Vec<[Option<f64>; 2]> {
    let cross = 1 - flow;
    let mut out = vec![[None; 2]; n];
    let mut faces: BTreeMap<(&str, bool), Vec<FaceEnd>> = BTreeMap::new();
    for c in cands {
        if c.clip.kind.is_none() {
            continue;
        }
        let (fc, half) = (ax(c.clip.center, flow), ax(c.clip.size, flow) / 2.0);
        let d = ax(c.toward, flow) - fc;
        if d.abs() <= half + 2.0 * SQUARE_RUN {
            continue;
        }
        let (cc, chalf) = (ax(c.clip.center, cross), ax(c.clip.size, cross) / 2.0);
        let margin = (chalf - SQUARE_MARGIN).max(0.0);
        let want = (ax(c.hit, cross) - cc).clamp(-margin, margin);
        let face = faces.entry((c.id, d > 0.0)).or_default();
        face.push((want, c.k, c.which, margin, ax(c.toward, cross)));
    }
    for ends in faces.values_mut() {
        // In the order their lines come from, so none cross by the face.
        ends.sort_by(|a, b| a.4.total_cmp(&b.4).then(a.1.cmp(&b.1)).then(a.2.cmp(&b.2)));
        let mut want: Vec<f64> = ends.iter().map(|e| e.0).collect();
        for i in 1..want.len() {
            want[i] = want[i].max(want[i - 1]);
        }
        let margin = ends.first().map_or(0.0, |e| e.3);
        for (e, x) in ends.iter().zip(spread(&want, margin)) {
            out[e.1][e.2] = Some(x);
        }
    }
    out
}

/// Positions near `want` (sorted), `SQUARE_GAP` apart, within ±`margin`;
/// evenly over the face when they do not fit.
pub(super) fn spread(want: &[f64], margin: f64) -> Vec<f64> {
    let n = want.len();
    if n < 2 {
        return want.to_vec();
    }
    if SQUARE_GAP * (n - 1) as f64 > 2.0 * margin {
        let step = 2.0 * margin / (n - 1) as f64;
        return (0..n).map(|i| -margin + step * i as f64).collect();
    }
    let mut at = want.to_vec();
    for i in 1..n {
        at[i] = at[i].max(at[i - 1] + SQUARE_GAP);
    }
    if at[n - 1] > margin {
        at[n - 1] = margin;
        for i in (0..n - 1).rev() {
            at[i] = at[i].min(at[i + 1] - SQUARE_GAP);
        }
    }
    at
}

/// `pts` with each squared end (`at`, a cross offset from its node's
/// centre) moved onto that
/// column and given a waypoint `SQUARE_RUN` off its flow face, so the end is
/// clipped square onto the face there; `None` where nothing is squared.
pub(super) fn squared(
    pts: &[Pt],
    clips: [&StateEndClip; 2],
    at: [Option<f64>; 2],
    flow: usize,
) -> Option<Vec<Pt>> {
    if at.iter().all(Option::is_none) || pts.len() < 2 {
        return None;
    }
    let pt = |f: f64, x: f64| if flow == 0 { (f, x) } else { (x, f) };
    let end = |clip: &StateEndClip, toward: Pt, x: f64| {
        let (fc, half) = (ax(clip.center, flow), ax(clip.size, flow) / 2.0);
        let x = ax(clip.center, 1 - flow) + x;
        let s = (ax(toward, flow) - fc).signum();
        [pt(fc, x), pt(fc + s * (half + SQUARE_RUN), x)]
    };
    let n = pts.len();
    let mut out: Vec<Pt> = Vec::with_capacity(n + 2);
    match at[0] {
        Some(x) => out.extend(end(clips[0], pts[1], x)),
        None => out.push(pts[0]),
    }
    out.extend(&pts[1..n - 1]);
    match at[1] {
        Some(x) => {
            let [face, run] = end(clips[1], pts[n - 2], x);
            out.extend([run, face]);
        }
        None => out.push(pts[n - 1]),
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spread_keeps_order_and_a_marker_apart() {
        // Two heads wanting one corner part a gap, inside the face.
        assert_eq!(spread(&[30.0, 30.0], 30.0), vec![11.0, 30.0]);
        // Clear of each other already: left alone.
        assert_eq!(spread(&[-20.0, 10.0], 30.0), vec![-20.0, 10.0]);
        // Too many for the face: even over it.
        assert_eq!(spread(&[0.0, 0.0, 0.0], 10.0), vec![-10.0, 0.0, 10.0]);
    }
}
