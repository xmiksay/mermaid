//! Where transitions meet a composite's frame (#397): its loops to itself,
//! nested past its side with their labels, other ends kept off them, and
//! ends on one frame kept apart.

use std::collections::HashMap;

use crate::parse::StateDiagram;
use crate::svg::frame_space::{point, settle, End};
use crate::svg::graph_edges::{
    frame_loop, frame_loop_label, frame_loops, label_size, FrameLoopSpecs, LoopZone, Pt,
};

/// Every loop from a composite back to itself: per transition, its `(far,
/// near)` (`graph_edges::frame_loops`), and per composite the room past
/// its frame they need.
pub(super) fn composite_loops(d: &StateDiagram, font_size: f64, across: bool) -> FrameLoopSpecs {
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
        let (specs, r, span) = frame_loops(&labels, across);
        each.extend(own.into_iter().zip(specs));
        room.insert(c, (r, span));
    }
    (each, room)
}

/// `clusters` with each composite's loop room past its frame.
pub(super) fn with_loop_room(
    mut clusters: Vec<crate::sugiyama::Cluster>,
    room: &HashMap<usize, (f64, f64)>,
) -> Vec<crate::sugiyama::Cluster> {
    for (&c, &(r, span)) in room {
        if let Some(cl) = clusters.get_mut(c) {
            cl.margin = r;
            // The loops' side runs along the layout's ranks either way.
            cl.min.1 = cl.min.1.max(span);
        }
    }
    clusters
}

/// A composite's loops to themselves, as laid out: per transition, its
/// `(far, near)` and its label's size if labelled.
pub(super) struct FrameLoops {
    pub(super) spec: HashMap<usize, (f64, f64)>,
    pub(super) label: HashMap<usize, Pt>,
    pub(super) across: bool,
}

type Boxes = HashMap<String, (f64, f64, f64, f64)>;

impl FrameLoops {
    pub(super) fn new(
        d: &StateDiagram,
        spec: HashMap<usize, (f64, f64)>,
        font_size: f64,
        across: bool,
    ) -> Self {
        let label = spec
            .keys()
            .filter_map(|&k| {
                Some((
                    k,
                    label_size(d.transitions.get(k)?.label.as_ref()?, font_size),
                ))
            })
            .collect();
        FrameLoops {
            spec,
            label,
            across,
        }
    }

    /// Transition `k`'s loop from frame `b`, if it is one.
    pub(super) fn line(&self, k: usize, b: [f64; 4]) -> Option<Vec<Pt>> {
        Some(frame_loop(b, *self.spec.get(&k)?, self.across))
    }

    /// Where transition `k`'s loop label sits beside its loop from `b`.
    pub(super) fn label_at(&self, k: usize, b: [f64; 4]) -> Option<Pt> {
        let &(far, _) = self.spec.get(&k)?;
        Some(frame_loop_label(b, far, *self.label.get(&k)?, self.across))
    }

    /// Every loop label's corners, to fit the canvas round.
    pub(super) fn label_corners(&self, d: &StateDiagram, boxes: &Boxes) -> Vec<Pt> {
        let mut out = Vec::new();
        for (&k, &(w, h)) in &self.label {
            let Some(b) = d.transitions.get(k).and_then(|t| boxes.get(&t.from)) else {
                continue;
            };
            if let Some(c) = self.label_at(k, [b.0, b.1, b.2, b.3]) {
                out.extend([
                    (c.0 - w / 2.0, c.1 - h / 2.0),
                    (c.0 + w / 2.0, c.1 + h / 2.0),
                ]);
            }
        }
        out
    }

    /// The zone composite `id`'s loops take past its frame `b`.
    fn zone(&self, d: &StateDiagram, id: &str, b: [f64; 4]) -> Option<LoopZone> {
        let loops: Vec<(Vec<Pt>, Option<[f64; 4]>)> = self
            .spec
            .keys()
            .filter(|&&k| d.transitions.get(k).is_some_and(|t| t.from == id))
            .filter_map(|&k| {
                let label = self.label_at(k, b).zip(self.label.get(&k)).map(|(c, s)| {
                    [
                        c.0 - s.0 / 2.0,
                        c.1 - s.1 / 2.0,
                        c.0 + s.0 / 2.0,
                        c.1 + s.1 / 2.0,
                    ]
                });
                Some((self.line(k, b)?, label))
            })
            .collect();
        LoopZone::of(
            b,
            self.across,
            loops.iter().map(|(p, l)| (p.as_slice(), *l)),
        )
    }
}

impl FrameLoops {
    /// Space the ends of transitions meeting each composite's frame, side
    /// by side (`frame_space::space`): apart in the order their lines come
    /// from, off the stretch the frame's own loops use and clear of its
    /// corners; then every end on a loop side skirts the loops (#397).
    pub(super) fn settle(&self, d: &StateDiagram, lines: &mut [Option<Vec<Pt>>], boxes: &Boxes) {
        // Twice: the second time each end is ordered by where the other
        // end of its line settled, so lines between two frames do not
        // cross; the loops are skirted last.
        for round in 0..2 {
            self.space_round(d, lines, boxes, round == 1);
        }
    }

    fn space_round(
        &self,
        d: &StateDiagram,
        lines: &mut [Option<Vec<Pt>>],
        boxes: &Boxes,
        skirt: bool,
    ) {
        let looped = |i: usize| d.transitions.get(i).is_none_or(|t| t.from == t.to);
        for (id, &(x0, y0, x1, y1)) in boxes {
            // Each end of another transition on this frame: its line,
            // which end, and where it is.
            let mut ends: Vec<(usize, bool, End)> = Vec::new();
            for (i, l) in lines.iter().enumerate() {
                let Some(l) = l.as_ref().filter(|l| !looped(i) && !l.is_empty()) else {
                    continue;
                };
                let n = l.len();
                for (at_end, k, from) in
                    [(false, 0, 1.min(n - 1)), (true, n - 1, n.saturating_sub(2))]
                {
                    let (Some(&p), Some(&q)) = (l.get(k), l.get(from)) else {
                        continue;
                    };
                    let inside =
                        p.0 > x0 - 0.5 && p.0 < x1 + 0.5 && p.1 > y0 - 0.5 && p.1 < y1 + 0.5;
                    let near = [
                        (p.1 - y0).abs(),
                        (p.1 - y1).abs(),
                        (p.0 - x0).abs(),
                        (p.0 - x1).abs(),
                    ];
                    let Some(side) = (0..4).filter(|_| inside).find(|&s| near[s] < 0.5) else {
                        continue;
                    };
                    let (at, came) = if side < 2 { (p.0, q.0) } else { (p.1, q.1) };
                    ends.push((i, at_end, End { side, at, came }));
                }
            }
            let b = [x0, y0, x1, y1];
            let zone = self.zone(d, id, b);
            let loop_side = if self.across { 1 } else { 3 };
            let hole = zone.map(|z| (loop_side, z.keep_off()));
            let crowded = (0..4).any(|s| ends.iter().filter(|e| e.2.side == s).count() > 1);
            if crowded || hole.is_some() {
                let list: Vec<End> = ends.iter().map(|e| e.2).collect();
                for (&(i, at_end, e), (side, to)) in ends.iter().zip(settle(b, &list, hole)) {
                    if side != e.side || (to - e.at).abs() > 1e-9 {
                        move_end(lines, i, at_end, b, (e.side, side), to);
                    }
                }
            }
            if let Some(z) = zone.filter(|_| skirt) {
                for (i, l) in lines.iter_mut().enumerate() {
                    let Some(l) = l.as_mut().filter(|_| !looped(i)) else {
                        continue;
                    };
                    let Some(tr) = d.transitions.get(i) else {
                        continue;
                    };
                    for (at_end, end) in [(false, &tr.from), (true, &tr.to)] {
                        if end != id {
                            continue;
                        }
                        if at_end {
                            l.reverse();
                        }
                        z.skirt(b, l);
                        if at_end {
                            l.reverse();
                        }
                    }
                }
            }
        }
    }
}

/// Move line `i`'s start (or end) on frame `b` from side `sides.0` to
/// `at` along side `sides.1`; on the same side, the run next to it moves
/// along so it stays square to the side.
fn move_end(
    lines: &mut [Option<Vec<Pt>>],
    i: usize,
    at_end: bool,
    b: [f64; 4],
    sides: (usize, usize),
    at: f64,
) {
    let Some(Some(l)) = lines.get_mut(i) else {
        return;
    };
    let n = l.len();
    if n == 0 {
        return;
    }
    let (k, next) = if at_end {
        (n - 1, n.saturating_sub(2))
    } else {
        (0, 1.min(n - 1))
    };
    let Some(&p) = l.get(k) else { return };
    let to = point(b, sides.1, at);
    let inside =
        |q: Pt| q.0 > b[0] + 0.5 && q.0 < b[2] - 0.5 && q.1 > b[1] + 0.5 && q.1 < b[3] - 0.5;
    if sides.0 == sides.1 && next != k {
        if let Some(q) = l.get_mut(next) {
            let along = sides.0 < 2;
            // A stub from a state to its own composite moves whole; a run
            // square to the side moves with its end.
            let square = if along {
                (q.0 - p.0).abs() < 0.5
            } else {
                (q.1 - p.1).abs() < 0.5
            };
            if square && (n > 2 || inside(*q)) {
                if along {
                    q.0 = to.0;
                } else {
                    q.1 = to.1;
                }
            }
        }
    }
    if let Some(q) = l.get_mut(k) {
        *q = to;
    }
}
