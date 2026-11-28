//! Side-by-side slots for different end kinds on one node face (#402).

use std::collections::BTreeMap;

use crate::parse::EdgeHead;

use super::approach::Approach;
use super::edges::clip_end;
use super::route::{axes, EdgeIn};

/// Gap between two neighbouring slots, beyond the widest marker.
const SLOT_MARGIN: f64 = 4.0;
/// Slot centres stay this far inside a rect face's corners.
const CORNER_INSET: f64 = 4.0;

/// One end on a face: edge index, which end, its kind, a cross coordinate,
/// and whether it is fixed. A movable end's coordinate is where its edge
/// comes from (orders the slots); a fixed end — a plain-route or straight end
/// that keeps its own place — carries where it lands, relative to the node.
type End<'e, 'a> = (usize, usize, &'e EdgeIn<'a>, u32, f64, bool);

/// Each end's cross-axis offset on its face, and each edge's shift of its
/// S bend toward a fanning node. The ends on a face are ordered by where
/// their edges come from, so their lines do not cross; each run of one kind
/// in that order takes one slot (#404): ends of one marker there coincide,
/// as upstream draws them (fan-ins meet in one arrowhead), while a run of
/// bare ends spreads over its slot and their bends are staggered, so a fan
/// never runs doubled. Runs are never stacked: a face too narrow compresses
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
                let end = (i, which, e, kind(e.head(which)), a.from_cross, false);
                faces.entry((id, f, a.side)).or_default().push(end);
            } else if let Some((side, cross)) = plain_landing(e, which, f, c) {
                let end = (i, which, e, kind(e.head(which)), cross, true);
                faces.entry((id, f, side)).or_default().push(end);
            }
        }
    }
    for ((_, f, _), ends) in &faces {
        let width = |&(_, which, e, ..): &End| (marker_width(e.head(which)) * e.stroke()).min(1e4);
        let mut movable: Vec<&End> = ends.iter().filter(|end| !end.5).collect();
        movable.sort_by(|a, b| a.4.total_cmp(&b.4).then(a.3.cmp(&b.3)).then(a.0.cmp(&b.0)));
        let (_, which, e, ..) = ends[0];
        let face = axes(e.node(which).size)[1 - f];
        let runs = runs_on(&movable, &width, face);
        let fixed: Vec<(f64, f64)> = ends
            .iter()
            .filter(|end| end.5)
            .map(|end| (end.4, width(end)))
            .collect();
        let node = e.node(which);
        // A bare run spreads its ends over the room it takes in the row.
        let spread = |run: &(u32, Vec<&End>, f64)| {
            let n = run.1.len();
            if run.0 != BARE || n < 2 {
                return 0.0;
            }
            SPREAD.min(2.0 * reach(face) / n as f64)
        };
        let slots: Vec<(u32, f64, f64, f64)> = runs
            .iter()
            .map(|run| {
                let w = run.2.max(spread(run) * (run.1.len() - 1) as f64);
                (run.0, 0.0, 1.0, w)
            })
            .collect();
        if slots.is_empty() || (slots.len() < 2 && fixed.is_empty() && spread(&runs[0]) == 0.0) {
            continue;
        }
        let at = row(&slots, face);
        let shift = clear_fixed(&slots, &at, &fixed, reach(face));
        for (run, &x) in runs.iter().zip(&at) {
            let step = spread(run);
            let mid = (run.1.len() - 1) as f64 / 2.0;
            for (k, &&(i, which, ..)) in run.1.iter().enumerate() {
                offs[i][which] = x + shift + (k as f64 - mid) * step;
            }
            if step > 0.0 {
                stagger(&run.1, node.center_on(1 - f), &mut bends);
            }
        }
    }
    (offs, bends)
}

/// One slot's ends: their kind, the ends, the widest marker.
type Run<'r, 'e, 'a> = (u32, Vec<&'r End<'e, 'a>>, f64);

/// The slots for the `movable` ends of one face, in source order: one per
/// run of one kind. When the `face` is too narrow for that row without its
/// markers overlapping, one per kind instead, ordered by the mean of where
/// they come from: lines crossing by the node read better than heads on top
/// of each other.
fn runs_on<'r, 'e, 'a>(
    movable: &[&'r End<'e, 'a>],
    width: &dyn Fn(&End) -> f64,
    face: f64,
) -> Vec<Run<'r, 'e, 'a>> {
    let mut runs: Vec<Run> = Vec::new();
    for &end in movable {
        match runs.last_mut() {
            Some(run) if run.0 == end.3 => {
                run.2 = run.2.max(width(end));
                run.1.push(end);
            }
            _ => runs.push((end.3, vec![end], width(end))),
        }
    }
    let kinds: Vec<u32> = runs.iter().map(|r| r.0).collect();
    let repeats = (1..kinds.len()).any(|i| kinds[..i].contains(&kinds[i]));
    // Neighbours need at least half of each marker; the row is compressed
    // to fit the face.
    let need: f64 = runs.windows(2).map(|p| (p[0].2 + p[1].2) / 2.0).sum();
    if !repeats || need <= 2.0 * reach(face) {
        return runs;
    }
    let mut by_kind: Vec<(Run, f64)> = Vec::new();
    for run in runs {
        let sum: f64 = run.1.iter().map(|end| end.4).sum();
        match by_kind.iter_mut().find(|k| k.0 .0 == run.0) {
            Some(k) => {
                k.0 .2 = k.0 .2.max(run.2);
                k.0 .1.extend(run.1);
                k.1 += sum;
            }
            None => by_kind.push((run, sum)),
        }
    }
    let mean = |k: &(Run, f64)| k.1 / k.0 .1.len() as f64;
    by_kind.sort_by(|a, b| mean(a).total_cmp(&mean(b)).then(a.0 .0.cmp(&b.0 .0)));
    by_kind.into_iter().map(|k| k.0).collect()
}

/// How far an edge's S bend moves toward its end `which`.
pub(super) type Bend = (f64, usize);

/// The kind of an unmarked end.
const BARE: u32 = 0;
/// Spacing of the bare ends of one run.
const SPREAD: f64 = 10.0;
/// Depth between the S bends of one bare fan.
const BEND_STEP: f64 = 8.0;

/// Stagger the S bends of a fan's edges: on each side of the fanning node
/// (cross coordinate `c`), the farther an edge heads out the nearer the node
/// it bends, so no two run doubled and none crosses another. In BEND_STEPs
/// toward the node; an edge already staggered at its other end keeps that.
fn stagger(run: &[&End], c: f64, bends: &mut [Option<Bend>]) {
    for left in [true, false] {
        let mut side: Vec<&&End> = run
            .iter()
            .filter(|end| (end.4 < c) == left && end.4 != c)
            .collect();
        // Innermost first.
        side.sort_by(|a, b| (a.4 - c).abs().total_cmp(&(b.4 - c).abs()));
        for (r, end) in side.iter().enumerate() {
            bends[end.0].get_or_insert((r as f64 * BEND_STEP, end.1));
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
        let clear = |i: usize| (kinds[i].3 + w) / 2.0 + SLOT_MARGIN;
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
/// (`true`: toward +`f`) and its cross offset from the node centre, or `None`
/// on a side face or a cluster.
fn plain_landing(e: &EdgeIn, which: usize, f: usize, c: usize) -> Option<(bool, f64)> {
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
    (rel.abs() * hc >= cross.abs() * hf).then_some((rel > 0.0, cross))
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
mod tests {
    use super::*;

    /// `(kind, source sum, count, width)` rows with the given widths.
    fn kinds(widths: &[f64]) -> Vec<(u32, f64, f64, f64)> {
        widths
            .iter()
            .enumerate()
            .map(|(i, &w)| (i as u32, 0.0, 1.0, w))
            .collect()
    }

    #[test]
    fn row_spaces_neighbours_by_their_widths_centred() {
        // Arrow (18) and bare (0): 9 + 4 apart, centred.
        assert_eq!(row(&kinds(&[18.0, 0.0]), 200.0), vec![-6.5, 6.5]);
    }

    #[test]
    fn row_compresses_but_never_leaves_the_face() {
        // Three 18px heads on a 44px face: 22px gaps shrink to 18 so every
        // slot stays 4px inside the corners.
        let at = row(&kinds(&[18.0, 18.0, 18.0]), 44.0);
        assert_eq!(at, vec![-18.0, 0.0, 18.0]);
        // A 360px marker on a 60px face overlaps, but its slot stays inside.
        let at = row(&kinds(&[360.0, 18.0]), 60.0);
        assert!(
            at.iter().all(|x| x.abs() <= 30.0 - CORNER_INSET + 1e-9),
            "{at:?}"
        );
        assert!(at[1] > at[0], "never stacked");
    }

    #[test]
    fn clear_fixed_moves_only_when_a_slot_lands_on_a_fixed_end() {
        let k = kinds(&[18.0]);
        // A bare fixed end 20 away: clear (9 + 4 = 13), no move.
        assert_eq!(clear_fixed(&k, &[0.0], &[(20.0, 0.0)], 26.0), 0.0);
        // A fixed arrow tip right at the centre: move 9 + 9 + 4 = 22 away.
        assert_eq!(clear_fixed(&k, &[0.0], &[(0.0, 18.0)], 26.0), -22.0);
        // ...but never past the face's reach.
        assert_eq!(clear_fixed(&k, &[0.0], &[(0.0, 18.0)], 10.0), -10.0);
    }
}
