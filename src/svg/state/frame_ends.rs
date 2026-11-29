//! Where transitions meet a composite's frame (#397): its loops to itself,
//! nested past its side with their labels, other ends kept off them, and
//! ends on one frame kept apart.

use std::collections::HashMap;

use crate::parse::{StateDiagram, StateTransition};
use crate::svg::graph_edges::{
    frame_loop, frame_loop_label, frame_loops, label_size, LoopZone, Pt,
};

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

    /// Transition `tr`'s line, its ends on frames with loops kept off them.
    pub(super) fn skirt(
        &self,
        d: &StateDiagram,
        tr: &StateTransition,
        boxes: &Boxes,
        line: &mut Vec<Pt>,
    ) {
        if tr.from == tr.to || self.spec.is_empty() {
            return;
        }
        for (at_end, id) in [(false, &tr.from), (true, &tr.to)] {
            let Some(&b) = boxes.get(id.as_str()) else {
                continue;
            };
            let b = [b.0, b.1, b.2, b.3];
            if let Some(z) = self.zone(d, id, b) {
                if at_end {
                    line.reverse();
                }
                z.skirt(b, line);
                if at_end {
                    line.reverse();
                }
            }
        }
    }
}

/// How far apart two transitions' ends on one frame keep.
const FRAME_END_GAP: f64 = 16.0;

/// Ends of different transitions that meet a composite's frame closer than
/// `FRAME_END_GAP` (an opposite pair, or a state and its own composite)
/// slide apart along the side, kept 8px inside its corners (#397).
pub(super) fn spread_frame_ends(lines: &mut [Option<Vec<Pt>>], boxes: &Boxes) {
    for &(x0, y0, x1, y1) in boxes.values() {
        // (line, which end, side: 0 top, 1 bottom, 2 left, 3 right, its
        // spot along the side).
        let mut on: Vec<(usize, bool, usize, f64)> = Vec::new();
        for (i, l) in lines.iter().enumerate() {
            let Some(l) = l else { continue };
            for (at_end, p) in [(false, l.first()), (true, l.last())] {
                let Some(&p) = p else { continue };
                let inside = p.0 > x0 - 0.5 && p.0 < x1 + 0.5 && p.1 > y0 - 0.5 && p.1 < y1 + 0.5;
                let near = [
                    (p.1 - y0).abs(),
                    (p.1 - y1).abs(),
                    (p.0 - x0).abs(),
                    (p.0 - x1).abs(),
                ];
                let Some(side) = (0..4).find(|&k| near[k] < 0.5) else {
                    continue;
                };
                let flat = side < 2;
                if inside {
                    on.push((i, at_end, side, if flat { p.0 } else { p.1 }));
                }
            }
        }
        for a in 0..on.len() {
            for b in a + 1..on.len() {
                let (ea, eb) = (on[a], on[b]);
                if ea.0 == eb.0 || ea.2 != eb.2 || (ea.3 - eb.3).abs() >= FRAME_END_GAP {
                    continue;
                }
                let (lo, hi) = if ea.2 < 2 {
                    (x0 + 8.0, x1 - 8.0)
                } else {
                    (y0 + 8.0, y1 - 8.0)
                };
                let mid = ((ea.3 + eb.3) / 2.0)
                    .clamp(lo + FRAME_END_GAP / 2.0, (hi - FRAME_END_GAP / 2.0).max(lo));
                let (first, second) = if ea.3 <= eb.3 { (ea, eb) } else { (eb, ea) };
                for (e, at) in [
                    (first, mid - FRAME_END_GAP / 2.0),
                    (second, mid + FRAME_END_GAP / 2.0),
                ] {
                    move_end(lines, e.0, e.1, e.2, at);
                }
                on[a].3 = if ea.3 <= eb.3 {
                    mid - FRAME_END_GAP / 2.0
                } else {
                    mid + FRAME_END_GAP / 2.0
                };
                on[b].3 = if ea.3 <= eb.3 {
                    mid + FRAME_END_GAP / 2.0
                } else {
                    mid - FRAME_END_GAP / 2.0
                };
            }
        }
    }
}

/// Slide line `i`'s start (or end) along its side to `at`, the run next to
/// it moving along so it stays square to the side.
fn move_end(lines: &mut [Option<Vec<Pt>>], i: usize, at_end: bool, side: usize, at: f64) {
    let Some(Some(l)) = lines.get_mut(i) else {
        return;
    };
    let n = l.len();
    if n == 0 {
        return;
    }
    let k = if at_end { n - 1 } else { 0 };
    let Some(&p) = l.get(k) else { return };
    let set = |q: &mut Pt| {
        if side < 2 {
            q.0 = at;
        } else {
            q.1 = at;
        }
    };
    // A straight stub (a state to its own composite) moves whole.
    if n == 2 {
        l.iter_mut().for_each(set);
        return;
    }
    let next = if at_end { n - 2 } else { 1 };
    if let Some(q) = l.get_mut(next) {
        let square = if side < 2 {
            (q.0 - p.0).abs() < 0.5
        } else {
            (q.1 - p.1).abs() < 0.5
        };
        if square {
            set(q);
        }
    }
    if let Some(q) = l.get_mut(k) {
        set(q);
    }
}
