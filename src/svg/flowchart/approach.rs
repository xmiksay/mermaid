//! Each edge end's square-on approach point (#402), and a fan's staggered
//! S bends (#404).

use super::edges::EndClip;
use super::round::is_round;
use super::route::{axes, EdgeIn, Pt, ALIGNED_EPS};
use super::slots::Bend;

/// Depth between the S bends of one bare fan.
const BEND_STEP: f64 = 8.0;
/// The least run off a fanning face before an S bend.
const BEND_CLEAR: f64 = 8.0;

/// One end's square-on approach point, before slotting: its depth on the flow
/// axis `f`, the face it enters (`side`: the face toward +`f`), and the cross
/// coordinate its edge comes from (orders the slots on a face).
pub(super) struct Approach {
    pub(super) f: usize,
    pub(super) depth: f64,
    pub(super) side: bool,
    pub(super) from_cross: f64,
}

/// A two-point edge's S bend moved toward its fanning end `which` by its
/// place `k` among the `n` same-side edges of the fan, both approach points
/// alike: steps of at most BEND_STEP, fewer where the face leaves less room
/// for a clear stub.
pub(super) fn bend_toward(
    e: &EdgeIn,
    mut ap: [Option<Approach>; 2],
    (k, n, which): Bend,
) -> [Option<Approach>; 2] {
    if e.geom.2.len() != 2 || k == 0 || n < 2 {
        return ap;
    }
    let f = e.axes().0;
    let node = e.node(which);
    let o = node.center_on(f);
    for a in ap.iter_mut().flatten() {
        let dir = (a.depth - o).signum();
        let face = o + dir * axes(node.size)[f] / 2.0;
        let room = ((a.depth - face) * dir - BEND_CLEAR).max(0.0);
        let step = BEND_STEP.min(room / (n - 1) as f64);
        a.depth -= dir * step * k as f64;
    }
    ap
}

/// Each end's approach point. Ends in different ranks (forward or back
/// edges) approach across the flow axis, so they meet their flow face
/// square-on however wide the boxes are; the axis comes from the rank
/// relation, never from the geometry. Ends in one rank join straight.
pub(super) fn approaches(e: &EdgeIn) -> [Option<Approach>; 2] {
    if e.plain() {
        return [None, None];
    }
    let (start, end, pts) = &e.geom;
    let (f, c) = e.axes();
    let leads = (e.lead(0), e.lead(1));
    let n = pts.len();
    if n > 2 {
        return [
            end_approach(start, pts[1], f, c, leads.0),
            end_approach(end, pts[n - 2], f, c, leads.1),
        ];
    }
    let Some(mid) = pair_depth(start, end, f, leads) else {
        return [None, None];
    };
    let dir = end.center_on(f) > start.center_on(f);
    let square = |n: &EndClip| !n.shape.is_some_and(is_round);
    [
        square(start).then_some(Approach {
            f,
            depth: mid,
            side: dir,
            from_cross: end.center_on(c),
        }),
        square(end).then_some(Approach {
            f,
            depth: mid,
            side: !dir,
            from_cross: start.center_on(c),
        }),
    ]
}

/// The flow-axis depth of a two-point edge's S bend: mid-way through the gap
/// between the facing faces, moved toward an unmarked end when that leaves
/// each marked end room for its straight lead-in (`leads`). `None` for ends in
/// one rank or a gap too tight for both lead-ins: those draw straight, aimed
/// at the centres, which is straight under any marker.
pub(super) fn pair_depth(
    start: &EndClip,
    end: &EndClip,
    f: usize,
    leads: (f64, f64),
) -> Option<f64> {
    let (s, t) = (start.center_on(f), end.center_on(f));
    if (t - s).abs() <= ALIGNED_EPS {
        return None;
    }
    let dir = (t - s).signum();
    let lo = s + dir * axes(start.size)[f] / 2.0;
    let gap = (t - dir * axes(end.size)[f] / 2.0 - lo) * dir;
    let (min_s, min_t) = (leads.0 + 2.0, leads.1 + 2.0);
    (gap >= min_s + min_t).then(|| lo + dir * (gap / 2.0).max(min_s).min(gap - min_t))
}

/// A routed end's approach point, square off its face just past the lead-in.
/// Kept that shallow (not mid-way to the waypoint) because a routed edge's
/// last waypoint can sit far off to the side: a deep square run then swings
/// the curve through neighbouring nodes. `None` when the waypoint is closer,
/// and for an unmarked end: with no head to square up it keeps the ray from
/// its waypoint, which leaves the node on the side it is heading for.
pub(super) fn end_approach(
    node: &EndClip,
    toward: Pt,
    f: usize,
    c: usize,
    lead: f64,
) -> Option<Approach> {
    if lead <= 0.0 || node.shape.is_some_and(is_round) {
        return None;
    }
    let (o, a) = (node.center_on(f), axes(toward)[f]);
    let dir = (a - o).signum();
    let face = o + dir * axes(node.size)[f] / 2.0;
    let gap = (a - face) * dir;
    let d = lead + 2.0;
    (d + 1.0 < gap).then(|| Approach {
        f,
        depth: face + dir * d,
        side: dir > 0.0,
        from_cross: axes(toward)[c],
    })
}
