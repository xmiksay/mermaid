//! Loops from a subgraph's (or composite state's) frame back to itself
//! (#397): nested out of one side, labels beside them, and the room they
//! take there that other edges keep out of.

use std::collections::HashMap;

use super::graph_edges::Pt;

/// A diagram's frame loops: per edge its `(far, near)`, and per frame the
/// room past its side they need and the least length of side they take.
pub(crate) type FrameLoopSpecs = (HashMap<usize, (f64, f64)>, HashMap<usize, (f64, f64)>);

/// How far apart the ends of nested frame loops sit along the side.
const LOOP_END_GAP: f64 = 18.0;
/// Room between a frame loop's far side and its label.
const LOOP_LABEL_GAP: f64 = 6.0;

/// How far a frame's outermost loop end keeps from the side's corners.
const LOOP_CORNER: f64 = 14.0;

/// Loops from one frame back to itself (#397), innermost first, each with
/// its label's size if labelled: how far out each runs past the frame's
/// side and how far its ends sit from the side's middle (`(far, near)`),
/// nested so none crosses another, ends `LOOP_END_GAP` apart, and each
/// label beside its loop's far side, inside the next loop (whose ends
/// clear the label along the side too); the room they all need past the
/// side; and the least length of side that holds their ends. `across`
/// puts them below the frame (a sideways flow) instead of right of it.
pub(super) fn frame_loops(labels: &[Option<Pt>], across: bool) -> (Vec<(f64, f64)>, f64, f64) {
    // A label's extent out from the side, and along it.
    let ext = |l: &Option<Pt>| l.map_or((0.0, 0.0), |(w, h)| if across { (h, w) } else { (w, h) });
    let mut out: Vec<(f64, f64)> = Vec::with_capacity(labels.len());
    let (mut beyond, mut wide) = (0.0, 0.0_f64);
    for l in labels {
        let (far, near) = match out.last() {
            None => (36.0, 12.0),
            // The next loop's ends clear the label along the side, with
            // room for its curve rounding its corners inward.
            Some(&(_, n)) => (
                beyond + LOOP_END_GAP,
                (n + LOOP_END_GAP).max(wide / 2.0 + LOOP_LABEL_GAP + 10.0),
            ),
        };
        out.push((far, near));
        let (e, along) = ext(l);
        beyond = if e > 0.0 {
            far + LOOP_LABEL_GAP + e
        } else {
            far
        };
        wide = along;
    }
    let span = out.last().map_or(0.0, |&(_, n)| 2.0 * (n + LOOP_CORNER));
    (out, beyond + 8.0, span)
}

/// Where the label (`size`) of a frame loop `(far, _)` from frame `b`
/// sits: just past the loop's far side, level with the side's middle.
pub(super) fn frame_loop_label(b: [f64; 4], far: f64, size: Pt, across: bool) -> Pt {
    if across {
        (
            (b[0] + b[2]) / 2.0,
            b[3] + far + LOOP_LABEL_GAP + size.1 / 2.0,
        )
    } else {
        (
            b[2] + far + LOOP_LABEL_GAP + size.0 / 2.0,
            (b[1] + b[3]) / 2.0,
        )
    }
}

/// One loop from a frame (`[x0, y0, x1, y1]`) back to itself: out of its
/// right side (below it when `across`) `near` above the middle, square to
/// the side, `far` out and back in `near` below.
pub(super) fn frame_loop(b: [f64; 4], (far, near): (f64, f64), across: bool) -> Vec<Pt> {
    // Long enough for an arrowhead to meet the side square-on.
    const LEAD: f64 = 14.0;
    let far = far.max(LEAD + 8.0);
    if across {
        let (y, cx) = (b[3], (b[0] + b[2]) / 2.0);
        let near = near.min(((b[2] - b[0]) / 2.0 - 8.0).max(0.0));
        return vec![
            (cx - near, y),
            (cx - near, y + LEAD),
            (cx - near, y + far),
            (cx + near, y + far),
            (cx + near, y + LEAD),
            (cx + near, y),
        ];
    }
    let (x, cy) = (b[2], (b[1] + b[3]) / 2.0);
    let near = near.min(((b[3] - b[1]) / 2.0 - 8.0).max(0.0));
    vec![
        (x, cy - near),
        (x + LEAD, cy - near),
        (x + far, cy - near),
        (x + far, cy + near),
        (x + LEAD, cy + near),
        (x, cy + near),
    ]
}

/// How far another end keeps from a frame's loops' outermost end.
const LOOP_CLEAR: f64 = 20.0;

/// The room a frame's loops take on its side: the stretch along the side
/// their ends span, and how far out they and their labels reach.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct LoopZone {
    /// Below the frame (a sideways flow) rather than right of it.
    pub(crate) across: bool,
    pub(crate) lo: f64,
    pub(crate) hi: f64,
    pub(crate) out: f64,
}

impl LoopZone {
    /// The zone of frame `b`'s loops, each its points and its label box
    /// (`[x0, y0, x1, y1]`) if labelled.
    pub(crate) fn of<'a>(
        b: [f64; 4],
        across: bool,
        loops: impl IntoIterator<Item = (&'a [Pt], Option<[f64; 4]>)>,
    ) -> Option<Self> {
        let base = if across { b[3] } else { b[2] };
        let split = |q: Pt| if across { (q.0, q.1) } else { (q.1, q.0) };
        let mut z = LoopZone {
            across,
            lo: f64::INFINITY,
            hi: f64::NEG_INFINITY,
            out: 0.0,
        };
        for (pts, label) in loops {
            for &q in pts {
                let (along, out) = split(q);
                z.lo = z.lo.min(along);
                z.hi = z.hi.max(along);
                z.out = z.out.max(out - base);
            }
            if let Some(l) = label {
                z.out = z.out.max(if across { l[3] } else { l[2] } - base);
            }
        }
        z.lo.is_finite().then_some(z)
    }

    /// The stretch along the side other ends keep out of.
    pub(crate) fn keep_off(&self) -> (f64, f64) {
        (self.lo - LOOP_CLEAR, self.hi + LOOP_CLEAR)
    }

    /// Bring `pts`, which starts on frame `b`, off this zone: its start
    /// moves along the side clear of the loops' ends (8px inside the
    /// corners), and it leaves square to the side and runs out past the
    /// loops and their labels before it turns, rather than across them.
    /// A start on another side is left alone.
    pub(crate) fn skirt(&self, b: [f64; 4], pts: &mut Vec<Pt>) {
        let Some(&p) = pts.first() else { return };
        let base = if self.across { b[3] } else { b[2] };
        let split = |q: Pt| {
            if self.across {
                (q.0, q.1 - base)
            } else {
                (q.1, q.0 - base)
            }
        };
        let join = |along: f64, out: f64| {
            if self.across {
                (along, base + out)
            } else {
                (base + out, along)
            }
        };
        let (along, at) = split(p);
        if at.abs() > 1e-6 || pts.len() < 2 {
            return;
        }
        let (a, z) = self.keep_off();
        let (min, max) = if self.across {
            (b[0] + 8.0, b[2] - 8.0)
        } else {
            (b[1] + 8.0, b[3] - 8.0)
        };
        let along = if along > a && along < z {
            if (along - a < z - along && a >= min) || z > max {
                a.max(min)
            } else {
                z
            }
        } else {
            along
        };
        let out = self.out + 12.0;
        let inside = |q: Pt| {
            let (s, o) = split(q);
            o < out && s > a && s < z
        };
        let last = pts.len() - 1;
        let gone = (1..last).take_while(|&k| inside(pts[k])).count();
        pts.drain(1..1 + gone);
        pts[0] = join(along, 0.0);
        pts.insert(1, join(along, out));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const B: [f64; 4] = [0.0, 0.0, 100.0, 200.0];

    #[test]
    fn nested_loops_keep_ends_apart_and_labels_inside_the_next() {
        let (specs, room, span) = frame_loops(&[Some((60.0, 18.0)), None], false);
        assert!(span >= 2.0 * specs[1].1, "the side holds the outer ends");
        let (inner, outer) = (specs[0], specs[1]);
        assert!(outer.1 - inner.1 >= 16.0, "ends apart along the side");
        let label = frame_loop_label(B, inner.0, (60.0, 18.0), false);
        assert!(label.0 - 30.0 > B[2] + inner.0, "label past its loop");
        assert!(
            label.0 + 30.0 < B[2] + outer.0,
            "label inside the next loop"
        );
        assert!(room >= outer.0);
    }

    #[test]
    fn a_label_along_the_side_is_cleared_by_the_next_loops_ends() {
        let (specs, _, _) = frame_loops(&[Some((120.0, 18.0)), None], true);
        assert!(specs[1].1 > 60.0, "{specs:?}");
    }

    #[test]
    fn a_loop_meets_its_side_square() {
        let pts = frame_loop(B, (36.0, 12.0), false);
        let (a, b) = (pts[0], pts[1]);
        assert_eq!(a.1, b.1);
        assert_eq!(a.0, B[2]);
        let (y, z) = (pts[pts.len() - 2], pts[pts.len() - 1]);
        assert_eq!(y.1, z.1);
    }

    #[test]
    fn an_end_on_the_loop_side_skirts_the_loops() {
        let lp = frame_loop(B, (36.0, 12.0), false);
        let z = LoopZone::of(B, false, [(lp.as_slice(), None)]).expect("zone");
        let mut pts = vec![(100.0, 100.0), (110.0, 104.0), (300.0, 400.0)];
        z.skirt(B, &mut pts);
        let (a, z) = z.keep_off();
        assert!(
            pts[0].1 <= a || pts[0].1 >= z,
            "start off the loops' stretch"
        );
        assert_eq!(pts[1].1, pts[0].1, "leaves square to the side");
        assert!(pts[1].0 > B[2] + 36.0, "out past the loops");
        assert_eq!(pts.len(), 3);
    }
}
