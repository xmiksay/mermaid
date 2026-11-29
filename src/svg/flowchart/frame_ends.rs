//! Where edges meet a subgraph's frame (#397): ends slid apart, spread
//! along a crowded side, and kept off the stretch the frame's own loops
//! use.

use std::collections::HashMap;

use super::route::{EdgeIn, Pt};
use crate::svg::graph_edges::LoopZone;

/// Slide each end cut at a frame (a point clip on its border) along that
/// border by `by`, kept 8px inside its corners.
pub(super) fn slide_cut_ends(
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
pub(super) fn spread_frame_ends(
    ins: &mut [Option<EdgeIn>],
    boxes: &HashMap<String, (f64, f64, f64, f64)>,
) {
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
    let zones = loop_zones(ins, boxes);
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
        let band = zones.get(&(id.to_string(), *side)).map(LoopZone::keep_off);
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
    skirt_loops(ins, boxes, &zones);
}

type Boxes = HashMap<String, (f64, f64, f64, f64)>;

/// Per frame and side (1 bottom, 3 right), the zone its loops take.
fn loop_zones(ins: &[Option<EdgeIn>], boxes: &Boxes) -> HashMap<(String, u8), LoopZone> {
    // Per frame, each loop's points and label box.
    type Loop<'a> = (&'a [Pt], Option<[f64; 4]>);
    let mut each: HashMap<&str, Vec<Loop>> = HashMap::new();
    for e in ins.iter().flatten().filter(|e| e.edge.from == e.edge.to) {
        let label = e.pin.map(|(c, s)| {
            [
                c.0 - s.0 / 2.0,
                c.1 - s.1 / 2.0,
                c.0 + s.0 / 2.0,
                c.1 + s.1 / 2.0,
            ]
        });
        each.entry(e.edge.from.as_str())
            .or_default()
            .push((&e.geom.2, label));
    }
    let mut zones = HashMap::new();
    for (id, loops) in each {
        let (Some(&b), Some(&p)) = (boxes.get(id), loops.first().and_then(|l| l.0.first())) else {
            continue;
        };
        let across = (p.0 - b.2).abs() > 1e-6;
        if let Some(z) = LoopZone::of([b.0, b.1, b.2, b.3], across, loops) {
            zones.insert((id.to_string(), if across { 1 } else { 3 }), z);
        }
    }
    zones
}

/// Every other edge's end on a side a frame's loops use skirts them.
fn skirt_loops(ins: &mut [Option<EdgeIn>], boxes: &Boxes, zones: &HashMap<(String, u8), LoopZone>) {
    for e in ins
        .iter_mut()
        .flatten()
        .filter(|e| e.edge.from != e.edge.to)
    {
        for which in 0..2 {
            let id = if which == 0 { &e.edge.from } else { &e.edge.to };
            let Some(&b) = boxes.get(id.as_str()) else {
                continue;
            };
            let pts = &mut e.geom.2;
            if which == 1 {
                pts.reverse();
            }
            for side in [1u8, 3] {
                if let Some(z) = zones.get(&(id.clone(), side)) {
                    z.skirt([b.0, b.1, b.2, b.3], pts);
                }
            }
            if which == 1 {
                pts.reverse();
            }
            if let Some(&q) = if which == 0 { pts.first() } else { pts.last() } {
                let clip = if which == 0 {
                    &mut e.geom.0
                } else {
                    &mut e.geom.1
                };
                clip.center = q;
            }
        }
    }
}
