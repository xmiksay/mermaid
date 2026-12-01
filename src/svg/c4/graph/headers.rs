//! Keeping routes off the boundaries' header text: a route that would cross
//! one enters the frame right of it and turns in the corridor beneath.

use super::super::super::label_layout::segment_rect_overlap;
use super::super::outline::{Rect, Span};
use super::super::{BOUNDARY_HDR, BOUNDARY_PAD};
use super::frames::{EDGE_GAP, HEADER_ROUTE_ROOM};
use super::Pt;

/// Clearance a passing route keeps from the header text, and the spacing
/// between two routes passing one header.
const HEADER_CLEAR: f64 = 8.0;
const HEADER_SLOT: f64 = 12.0;
/// Each route passing one header also gets its own corridor depth, this far
/// apart, so two never share a line; `HEADER_TRACKS` fit in the corridor.
const HEADER_TRACK: f64 = 12.0;
const HEADER_TRACKS: usize = 4;

/// Depth of corridor `slot` of `count` below the header: `HEADER_TRACK`
/// apart while `HEADER_TRACKS` fit, else spread evenly over their depth, so
/// no two routes passing one header ever share a corridor.
fn track_depth(slot: usize, count: usize) -> f64 {
    let room = (HEADER_TRACKS - 1) as f64 * HEADER_TRACK;
    let step = (room / count.saturating_sub(1).max(1) as f64).min(HEADER_TRACK);
    slot as f64 * step
}

/// Where a route crosses header `h` of frame `f` (screen space): the last
/// point outside the frame and the first one inside below the header
/// corridor, in route order, the crossing between them.
fn crossing(r: &[Pt], f: Span, h: Rect) -> Option<(usize, usize)> {
    let k = r
        .windows(2)
        .position(|w| segment_rect_overlap(w[0], w[1], h) > 0.0)?;
    let floor = f.y0 + BOUNDARY_PAD + BOUNDARY_HDR + HEADER_ROUTE_ROOM - 0.5;
    let outside = |p: Pt| p.1 < f.y0 - 0.5 || p.0 < f.x0 - 0.5 || p.0 > f.x1 + 0.5;
    let inner = |p: Pt| !outside(p) && p.1 >= floor;
    let back = (0..=k).rev();
    let ahead = k + 1..r.len();
    let o = back.clone().find(|&j| outside(r[j]));
    let i = ahead.clone().find(|&j| inner(r[j]));
    if let (Some(o), Some(i)) = (o, i) {
        return Some((o, i));
    }
    let i = back.into_iter().find(|&j| inner(r[j]))?;
    let o = ahead.into_iter().find(|&j| outside(r[j]))?;
    Some((o, i))
}

/// Keep every route off the header text of every frame (screen space;
/// `frames` pairs each frame with its header text): a route crossing it
/// enters (or leaves) the frame right of the header instead, turns in the
/// corridor under the header and runs on to where it was going (`frames`
/// in declaration pre-order). Routes
/// past one header are ordered by the column they reach, the leftmost
/// passing nearest and shallowest, so they never cross each other.
/// Returns how much wider each frame needs to be to hold them all.
pub(super) fn pass_headers(routes: &mut [Option<Vec<Pt>>], frames: &[(Span, Rect)]) -> Vec<f64> {
    let mut lack = vec![0.0; frames.len()];
    // Inner frames first (`frames` lists parents before children): a route
    // moved past an inner header often clears its parent's too.
    for (c, &(f, h)) in frames.iter().enumerate().rev() {
        let mut passing: Vec<(usize, usize, usize)> = routes
            .iter()
            .enumerate()
            .filter_map(|(n, r)| {
                let (o, i) = crossing(r.as_ref()?, f, h)?;
                Some((n, o, i))
            })
            .collect();
        if passing.is_empty() {
            continue;
        }
        let column = |&(n, _, i): &(usize, usize, usize)| {
            routes[n]
                .as_ref()
                .and_then(|r| r.get(i))
                .map_or(0.0, |p| p.0)
        };
        passing.sort_by(|a, b| column(a).total_cmp(&column(b)));
        let ids: Vec<usize> = passing.iter().map(|p| p.0).collect();
        // A passing route must not drop past the header beside where
        // another one runs on into the frame.
        let columns: Vec<f64> = passing.iter().map(column).collect();
        let taken: Vec<f64> = routes
            .iter()
            .enumerate()
            .filter(|(n, _)| !ids.contains(n))
            .filter_map(|(_, r)| r.as_ref())
            .flat_map(|r| r.windows(2).filter_map(|w| top_crossing(w[0], w[1], f)))
            .chain(columns.iter().copied())
            .collect();
        let mut x = h.0 + h.2 + HEADER_CLEAR;
        // Where each drops from the corridor: its own column, kept apart
        // from the one before (in a sideways flow several leave one gap,
        // at one column).
        let mut drop = f64::NEG_INFINITY;
        for (slot, (&(n, o, i), &own)) in passing.iter().zip(&columns).enumerate() {
            drop = own.max(drop + EDGE_GAP);
            while taken.iter().any(|t| (t - x).abs() < EDGE_GAP) && x < f.x1 - EDGE_GAP {
                x += 1.0;
            }
            let depth = h.1 + h.3 + HEADER_CLEAR + track_depth(slot, passing.len());
            if let Some(r) = routes[n].as_mut() {
                *r = detour(
                    r,
                    (o, i),
                    x.min(f.x1 - EDGE_GAP),
                    (f.y0, depth, drop),
                    frames,
                );
            }
            if let Some(l) = lack.get_mut(c) {
                *l = f64::max(*l, x + EDGE_GAP - f.x1);
            }
            x += HEADER_SLOT;
        }
    }
    lack
}

/// Where segment `a`–`b` crosses frame `f`'s top edge.
fn top_crossing(a: Pt, b: Pt, f: Span) -> Option<f64> {
    let (lo, hi) = (a.1.min(b.1), a.1.max(b.1));
    if lo > f.y0 || hi < f.y0 || hi - lo < 1e-9 {
        return None;
    }
    let x = a.0 + (f.y0 - a.1) / (b.1 - a.1) * (b.0 - a.0);
    (x >= f.x0 && x <= f.x1).then_some(x)
}

/// Route `r` re-run between its outside point `o` and inside point `i`:
/// through the frame's top edge (at `top`) at column `x`, down to the
/// corridor at `depth`, across to column `drop` (`i`'s own, unless that is
/// taken) and on into `i`.
fn detour(
    r: &[Pt],
    (o, i): (usize, usize),
    x: f64,
    (top, depth, drop): (f64, f64, f64),
    frames: &[(Span, Rect)],
) -> Vec<Pt> {
    let entering = o < i;
    let mut walk: Vec<Pt> = r.to_vec();
    let (o, i) = if entering {
        (o, i)
    } else {
        walk.reverse();
        (r.len() - 1 - o, r.len() - 1 - i)
    };
    let (Some(&out), Some(&inn)) = (walk.get(o), walk.get(i)) else {
        return r.to_vec();
    };
    let mut head: Vec<Pt> = walk[..=o].to_vec();
    if (out.0 - inn.0).abs() < 0.5 {
        // Straight down into the frame: bend across after the last band
        // that run passes (doubled), or the one its own end leaves by, so
        // the bend stays in the gap above the frame.
        let keep = head.len().min(2);
        let last = (keep..head.len())
            .rev()
            .find(|&k| head[k] == head[k - 1] && head[k].1 < top - super::lanes::EXIT_STUB)
            .unwrap_or(keep.saturating_sub(1));
        // That point ending a bend into this column: bend straight for `x`
        // from where that bend started instead, never back across.
        let bent = last >= 3
            && head[last - 2] == head[last - 3]
            && (head[last - 2].0 - out.0).abs() >= 0.5
            && (head[last].0 - out.0).abs() < 0.5;
        let last = if bent { last - 2 } else { last };
        head.truncate(last + 1);
        // The bend waits until past every frame it would pass over on the
        // way (`lanes` does the same), so it never cuts through one.
        if let Some(&(cx, cy)) = head.last() {
            let past = frames
                .iter()
                .map(|(g, _)| g.y1)
                .zip(frames.iter().map(|(g, _)| (g.x0, g.x1)))
                .filter(|&(b, (x0, x1))| b > cy && b < top && cx.max(x) > x0 && cx.min(x) < x1)
                .map(|(b, _)| b + super::lanes::EXIT_STUB)
                .fold(f64::NEG_INFINITY, f64::max);
            if past.is_finite() && past < top - super::lanes::EXIT_STUB {
                head.extend([(cx, past); 2]);
            }
        }
    }
    // Into the frame straight down at `x`, whatever came before. A bend
    // that already ends just above the frame (`lanes`) ends at `x` instead,
    // rather than turning back along the frame's edge.
    let stub = (x, top - super::lanes::EXIT_STUB);
    for q in head.iter_mut().skip(1).rev() {
        if (q.1 - stub.1).abs() >= 0.5 {
            break;
        }
        q.0 = x;
    }
    if head
        .last()
        .is_none_or(|q| (q.0 - x).abs() >= 0.5 || q.1 < stub.1 - 0.5)
    {
        if let Some(&q) = head.last() {
            if head.len() < 2 || head[head.len() - 2] != q {
                head.push(q);
            }
        }
        head.extend([stub; 2]);
    }
    head.extend([(x, depth), (x, depth), (drop, depth), (drop, depth)]);
    head.extend_from_slice(&walk[i..]);
    if !entering {
        head.reverse();
    }
    head
}

#[cfg(test)]
mod tests {
    use super::super::super::super::label_layout::segment_rect_overlap;
    use super::*;

    #[test]
    fn header_corridors_never_repeat() {
        for count in 1..16 {
            let depths: Vec<f64> = (0..count).map(|k| track_depth(k, count)).collect();
            for (i, a) in depths.iter().enumerate() {
                assert!(*a <= (HEADER_TRACKS - 1) as f64 * HEADER_TRACK, "{a}");
                for b in &depths[i + 1..] {
                    assert!((a - b).abs() >= 2.0, "{depths:?}");
                }
            }
        }
        assert_eq!(track_depth(1, 3), HEADER_TRACK);
    }

    fn clear(r: &[Pt], h: Rect) -> bool {
        r.windows(2)
            .all(|w| segment_rect_overlap(w[0], w[1], h) == 0.0)
    }

    #[test]
    fn routes_pass_a_header_on_its_right_in_order() {
        // A frame at 0..400 × 0..300 whose header text is 14..150 × 4..40;
        // two routes drop straight in through it at x 40 and 100, one
        // climbs out through it, one enters clear of it at 300.
        let f = Span::new(0.0, 0.0, 400.0, 300.0);
        let h = (14.0, 4.0, 136.0, 36.0);
        let down = |x: f64| {
            vec![
                (x, -100.0),
                (x, -80.0),
                (x, -12.0),
                (x, -12.0),
                (x, 120.0),
                (x, 150.0),
            ]
        };
        let mut up = down(70.0);
        up.reverse();
        let mut routes = vec![
            Some(down(100.0)),
            Some(down(40.0)),
            Some(up),
            Some(down(300.0)),
        ];
        pass_headers(&mut routes, &[(f, h)]);
        for r in routes.iter().flatten() {
            assert!(clear(r, h), "{r:?}");
            let start = if r[0].1 > 0.0 { (70.0, 150.0) } else { r[0] };
            assert_eq!(r.first(), Some(&start));
            assert!([40.0, 70.0, 100.0, 300.0].contains(&r[0].0), "ends stay");
        }
        let r = |n: usize| routes[n].as_ref().expect("route");
        // The leftmost passes nearest the header and shallowest.
        let entry = |n: usize| r(n).iter().find(|p| p.1 <= 0.0 && p.1 > -20.0).map(|p| p.0);
        assert_eq!(entry(1), Some(158.0));
        assert!(entry(0) > entry(1) && entry(2) > entry(1));
        assert_eq!(r(3), &down(300.0), "clear of the header");
    }
}
