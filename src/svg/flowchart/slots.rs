//! Side-by-side slots for different end kinds on one node face (#402).

use std::collections::BTreeMap;

use crate::parse::EdgeHead;

use super::approach::Approach;
use super::edges::clip_end;
use super::route::{axes, EdgeIn};

/// Gap between two neighbouring slots, beyond the widest marker.
const SLOT_MARGIN: f64 = 4.0;
/// How far a slot keeps from a fixed end, for markers `a` and `b` wide: two
/// bare ends may share a point, as a fan's do.
fn clearance(a: f64, b: f64) -> f64 {
    if a == 0.0 && b == 0.0 {
        0.0
    } else {
        (a + b) / 2.0 + SLOT_MARGIN
    }
}

/// Slot centres stay this far inside a rect face's corners.
const CORNER_INSET: f64 = 4.0;

/// One end on a face: edge index, which end, its kind, a cross coordinate,
/// whether it is fixed, and the cross coordinate its edge comes from (orders
/// the slots). A movable end's coordinate is that source too; a fixed end —
/// a plain-route or straight end that keeps its own place — carries where it
/// lands, relative to the node.
type End<'e, 'a> = (usize, usize, &'e EdgeIn<'a>, u32, f64, bool, f64);

/// Each end's cross-axis offset on its face, and each edge's place in a
/// bare fan whose S bends are staggered. Ends of one kind (the same marker,
/// or bare) share a slot and coincide, as upstream draws them (fan-ins meet
/// in one arrowhead, fans leave one point); different kinds sit side by
/// side, ordered by where their edges come from (`runs_on`). The bends of a
/// bare fan's same-side edges are staggered so they never run doubled
/// (#404). Slots are never stacked: a face too narrow compresses
/// the spacing, down to half a marker, then lets the row overrun it evenly.
/// Fixed ends take no slot; the row only moves aside where it would land on
/// one, so a lone movable end stays centred.
pub(super) fn slot_offsets(
    ins: &[Option<EdgeIn>],
    aps: &[[Option<Approach>; 2]],
) -> (Vec<[f64; 2]>, Vec<Option<Bend>>) {
    let mut offs = vec![[0.0; 2]; ins.len()];
    let mut bends: Vec<Option<Bend>> = vec![None; ins.len()];
    let mut faces: BTreeMap<(&str, usize, bool), Vec<End>> = BTreeMap::new();
    for (i, (e, ap)) in ins.iter().zip(aps).enumerate() {
        let Some(e) = e else { continue };
        for (which, a) in ap.iter().enumerate() {
            let id = if which == 0 { &e.edge.from } else { &e.edge.to };
            let (f, c) = e.axes();
            if let Some(a) = a {
                let end = (
                    i,
                    which,
                    e,
                    kind(e.head(which)),
                    a.from_cross,
                    false,
                    a.from_cross,
                );
                faces.entry((id, f, a.side)).or_default().push(end);
            } else if let Some((side, cross, src)) = plain_landing(e, which, f, c) {
                let end = (i, which, e, kind(e.head(which)), cross, true, src);
                faces.entry((id, f, side)).or_default().push(end);
            }
        }
    }
    for ((_, f, _), ends) in &faces {
        let width = |&(_, which, e, ..): &End| (marker_width(e.head(which)) * e.stroke()).min(1e4);
        let movable: Vec<&End> = ends.iter().filter(|end| !end.5).collect();
        let (_, which, e, ..) = ends[0];
        let face = axes(e.node(which).size)[1 - f];
        let fixed: Vec<(f64, f64)> = ends
            .iter()
            .filter(|end| end.5)
            .map(|end| (end.4, width(end)))
            .collect();
        let fixed_src: Vec<f64> = ends.iter().filter(|end| end.5).map(|end| end.6).collect();
        let node = e.node(which);
        // Split runs only where their slots fit beside the fixed end that
        // splits them; else the run stays whole, as it would without it.
        let place = |runs: &[Run], split: &[f64]| -> Option<Vec<f64>> {
            let slots: Vec<(u32, f64, f64, f64)> =
                runs.iter().map(|run| (run.0, 0.0, 1.0, run.2)).collect();
            if slots.is_empty() || (slots.len() < 2 && fixed.is_empty()) {
                return Some(Vec::new());
            }
            let at = row(&slots, face);
            let shift = clear_fixed(&slots, &at, &fixed, reach(face));
            let mut at: Vec<f64> = at.iter().map(|x| x + shift).collect();
            // A self-loop's ends come from no side.
            let fixed_at: Vec<(f64, f64, f64)> = ends
                .iter()
                .filter(|end| end.5 && end.2.edge.from != end.2.edge.to)
                .map(|end| (end.4, width(end), end.6))
                .collect();
            let before = at.clone();
            if beside_fixed(runs, &mut at, &fixed_at, reach(face)) {
                return Some(at);
            }
            // Overrun: pulled back onto the face, kept only if no slot then
            // lands on a fixed end.
            for a in at.iter_mut() {
                *a = a.clamp(-reach(face), reach(face));
            }
            let lands = at.iter().zip(runs).any(|(&x, run)| {
                fixed_at
                    .iter()
                    .any(|&(f, w, _)| (x - f).abs() < clearance(run.2, w))
            });
            match (lands, split.is_empty()) {
                (false, _) => Some(at),
                // No room on its own side: an end on the wrong side of a
                // fixed end drops its slot (NaN) and is clipped on its own
                // ray instead, like the fixed ends.
                (true, true) => Some(
                    before
                        .iter()
                        .zip(runs)
                        .map(|(&x, run)| {
                            let src = run.1.iter().map(|e| e.4).sum::<f64>() / run.1.len() as f64;
                            let wrong = fixed_at
                                .iter()
                                .any(|&(f, _, s)| (src < s && x > f) || (src > s && x < f));
                            if wrong {
                                f64::NAN
                            } else {
                                x
                            }
                        })
                        .collect(),
                ),
                (true, false) => None,
            }
        };
        let (mut runs, split) = runs_on(&movable, &width, &fixed_src);
        let at = match place(&runs, &split) {
            Some(at) => at,
            None => {
                runs = runs_on(&movable, &width, &[]).0;
                place(&runs, &[]).unwrap_or_default()
            }
        };
        for run in runs.iter().filter(|run| run.0 == BARE && run.1.len() > 1) {
            stagger(&run.1, node.center_on(1 - f), &fixed_src, &mut bends);
        }
        for (run, &x) in runs.iter().zip(&at) {
            for &&(i, which, ..) in &run.1 {
                offs[i][which] = x;
            }
        }
    }
    (offs, bends)
}

/// One slot's ends: their kind, the ends, the widest marker.
type Run<'r, 'e, 'a> = (u32, Vec<&'r End<'e, 'a>>, f64);

/// The slots for the `movable` ends of one face: one per kind, ordered by
/// the mean of where their edges come from (as #402 had it). A marked kind
/// whose ends come from both sides of a fixed end's source (`fixed_src`)
/// takes one slot per side instead, or the fixed end's line would cross the
/// others into their shared head; those sources come back as the second
/// value.
fn runs_on<'r, 'e, 'a>(
    movable: &[&'r End<'e, 'a>],
    width: &dyn Fn(&End) -> f64,
    fixed_src: &[f64],
) -> (Vec<Run<'r, 'e, 'a>>, Vec<f64>) {
    let mut split: Vec<f64> = Vec::new();
    for &s in fixed_src {
        let straddled = movable
            .iter()
            .any(|a| a.3 != BARE && a.4 < s && movable.iter().any(|b| b.3 == a.3 && b.4 > s));
        if straddled {
            split.push(s);
        }
    }
    // (run, sum of sources): one per kind and side of the splitting ends.
    let mut groups: Vec<((u32, usize), Run, f64)> = Vec::new();
    for &end in movable {
        let side = if end.3 == BARE {
            0
        } else {
            split.iter().filter(|&&s| s < end.4).count()
        };
        let key = (end.3, side);
        match groups.iter_mut().find(|g| g.0 == key) {
            Some(g) => {
                g.1 .2 = g.1 .2.max(width(end));
                g.1 .1.push(end);
                g.2 += end.4;
            }
            None => groups.push((key, (end.3, vec![end], width(end)), end.4)),
        }
    }
    let mean = |g: &((u32, usize), Run, f64)| g.2 / g.1 .1.len() as f64;
    groups.sort_by(|a, b| mean(a).total_cmp(&mean(b)).then(a.0.cmp(&b.0)));
    (groups.into_iter().map(|g| g.1).collect(), split)
}

/// An edge's place among the `n` same-side edges of a bare fan from its end
/// `which`: 0 for the innermost.
pub(super) type Bend = (usize, usize, usize);

/// The kind of an unmarked end.
const BARE: u32 = 0;

/// Stagger the S bends of a bare fan's edges that would otherwise run
/// doubled: leaving one point, two edges heading out on the same side of
/// the fanning node (cross coordinate `c`) bend at one depth and share
/// their sideways run. On each side the innermost keeps its bend and each
/// further-out edge bends a step nearer the node, so the pair diverges
/// right after the shared stub. A side with one edge, or one that a fixed
/// end's line heads out on (`fixed_src`), is left as it is. An edge already
/// staggered at its other end keeps that.
fn stagger(run: &[&End], c: f64, fixed_src: &[f64], bends: &mut [Option<Bend>]) {
    for left in [true, false] {
        let mut side: Vec<&&End> = run
            .iter()
            .filter(|end| (end.4 < c) == left && end.4 != c)
            .collect();
        // Lines of fixed ends heading out on this side cross the fan's runs:
        // staggered, those crossings would come right by the node.
        let crossed = fixed_src.iter().any(|&s| (s < c) == left && s != c);
        if side.len() < 2 || crossed {
            continue;
        }
        // Innermost first: it keeps its bend, the others bend nearer.
        side.sort_by(|a, b| (a.4 - c).abs().total_cmp(&(b.4 - c).abs()));
        let n = side.len();
        for (r, end) in side.iter().enumerate() {
            bends[end.0].get_or_insert((r, n, end.1));
        }
    }
}

/// Slot centres for the sorted `kinds`, centred on a `face`-long face.
/// Neighbours sit half of each one's marker width plus the margin apart,
/// compressed as far as needed to keep every slot within `reach` of the face
/// centre: markers wider than the face overlap rather than leave their node.
fn row(kinds: &[(u32, f64, f64, f64)], face: f64) -> Vec<f64> {
    let gap = |p: &[(u32, f64, f64, f64)]| (p[0].3 + p[1].3) / 2.0 + SLOT_MARGIN;
    let full: f64 = kinds.windows(2).map(gap).sum();
    let span = 2.0 * reach(face);
    let k = if full > span { span / full } else { 1.0 };
    let mut at = vec![0.0];
    for p in kinds.windows(2) {
        at.push(at[at.len() - 1] + gap(p) * k);
    }
    let mid = at[at.len() - 1] / 2.0;
    at.iter().map(|x| x - mid).collect()
}

/// How far a slot centre may sit from the face centre: inside its corners.
fn reach(face: f64) -> f64 {
    (face / 2.0 - CORNER_INSET).max(0.0)
}

/// Keep each slot on the side of every fixed end (one that split a run)
/// that its edges come from:
/// a slot whose ends come from before a fixed end's source sits at least
/// both half-widths plus the margin before where that end lands (and the
/// slots before it further on, a gap apart), likewise after. `false` when
/// that takes a slot past `reach` of the face centre.
fn beside_fixed(runs: &[Run], at: &mut [f64], fixed: &[(f64, f64, f64)], reach: f64) -> bool {
    let gap = |a: &Run, b: &Run| (a.2 + b.2) / 2.0 + SLOT_MARGIN;
    let src = |r: &Run| r.1.iter().map(|e| e.4).sum::<f64>() / r.1.len().max(1) as f64;
    for &(x, w, s) in fixed {
        let clear = |r: &Run| clearance(r.2, w);
        for i in 0..runs.len() {
            if src(&runs[i]) < s && at[i] > x - clear(&runs[i]) {
                at[i] = x - clear(&runs[i]);
                for j in (0..i).rev() {
                    at[j] = at[j].min(at[j + 1] - gap(&runs[j], &runs[j + 1]));
                }
            } else if src(&runs[i]) > s && at[i] < x + clear(&runs[i]) {
                at[i] = x + clear(&runs[i]);
                for j in i + 1..runs.len() {
                    at[j] = at[j].max(at[j - 1] + gap(&runs[j - 1], &runs[j]));
                }
            }
        }
    }
    at.iter().all(|a| a.abs() <= reach + 1e-9)
}

/// How far to move the row so no slot lands on a fixed end: for each fixed
/// end a slot would touch (within both half-widths plus the margin), the row
/// moves to the side away from it, just far enough — but never so far that
/// a slot leaves `reach` of the face centre.
fn clear_fixed(
    kinds: &[(u32, f64, f64, f64)],
    at: &[f64],
    fixed: &[(f64, f64)],
    reach: f64,
) -> f64 {
    let mut shift = 0.0;
    for &(x, w) in fixed {
        let clear = |i: usize| clearance(kinds[i].3, w);
        if !(0..at.len()).any(|i| (at[i] + shift - x).abs() < clear(i)) {
            continue;
        }
        shift = if x >= shift {
            (0..at.len())
                .map(|i| x - clear(i) - at[i])
                .fold(shift, f64::min)
        } else {
            (0..at.len())
                .map(|i| x + clear(i) - at[i])
                .fold(shift, f64::max)
        };
    }
    let (lo, hi) = (-reach - at[0], reach - at[at.len() - 1]);
    shift.max(lo.min(0.0)).min(hi.max(0.0))
}

/// Where an end without an approach point lands: the flow face it hits
/// (`true`: toward +`f`), its cross offset from the node centre, and the
/// cross coordinate it comes from; `None` on a side face or a cluster.
fn plain_landing(e: &EdgeIn, which: usize, f: usize, c: usize) -> Option<(bool, f64, f64)> {
    let node = e.node(which);
    node.shape?;
    let pts = &e.geom.2;
    let toward = if which == 0 {
        pts[1]
    } else {
        pts[pts.len() - 2]
    };
    let tip = axes(clip_end(toward, node));
    let (rel, cross) = (tip[f] - node.center_on(f), tip[c] - node.center_on(c));
    // On the flow face (or that side of a round outline) when the landing is
    // nearer the flow axis than the cross axis, relative to the node's size.
    let (hf, hc) = (axes(node.size)[f] / 2.0, axes(node.size)[c] / 2.0);
    (rel.abs() * hc >= cross.abs() * hf).then_some((rel > 0.0, cross, axes(toward)[c]))
}

pub(super) fn kind(head: EdgeHead) -> u32 {
    match head {
        EdgeHead::Arrow => 1,
        EdgeHead::Circle => 2,
        EdgeHead::Cross => 3,
        _ => 0,
    }
}

/// A marker's width across the edge per unit of stroke width, from the defs
/// in `edges.rs`.
pub(super) fn marker_width(head: EdgeHead) -> f64 {
    match head {
        EdgeHead::Arrow | EdgeHead::Circle => 12.0,
        EdgeHead::Cross => 10.0,
        _ => 0.0,
    }
}

#[cfg(test)]
mod tests;
