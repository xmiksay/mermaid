//! Re-running a route past a boundary's header: through the frame's top
//! beside the header, along the corridor beneath it and on to its column.

use super::super::super::label_layout::segment_rect_overlap;
use super::super::outline::{Rect, Span};
use super::ends::END_INSET;
use super::frames::crossings;
use super::lanes::EXIT_STUB;
use super::Pt;

/// Whether way `new` on to the frame's top above `top` at `x` hits no shape
/// and crosses no more frame sides than `old`.
fn clean(
    new: &[Pt],
    old: &[Pt],
    x: f64,
    top: f64,
    (frames, shapes): (&[(Span, Rect)], &[Rect]),
) -> bool {
    let stub = (x, top - EXIT_STUB);
    let path = |h: &[Pt]| {
        let mut t = h.to_vec();
        t.push(stub);
        t
    };
    let (new, old) = (path(new), path(old));
    let sides = |path: &[Pt]| -> usize {
        path.windows(2)
            .map(|w| {
                frames
                    .iter()
                    .map(|(f, _)| crossings(*f, w[0], w[1]).len())
                    .sum::<usize>()
            })
            .sum()
    };
    new.windows(2).all(|w| {
        shapes
            .iter()
            .all(|&s| segment_rect_overlap(w[0], w[1], s) == 0.0)
    }) && sides(&new) <= sides(&old)
}

/// `head` kept up to `last`; the bend from there then waits until past
/// every frame it would pass over on its way to `x` above `top` (`lanes`
/// does the same), so it never cuts through one.
fn cut(head: &[Pt], last: usize, x: f64, top: f64, frames: &[(Span, Rect)]) -> Vec<Pt> {
    let mut head = head.get(..=last).unwrap_or(head).to_vec();
    if let Some(&(cx, cy)) = head.last() {
        let past = frames
            .iter()
            .map(|(g, _)| g.y1)
            .zip(frames.iter().map(|(g, _)| (g.x0, g.x1)))
            .filter(|&(b, (x0, x1))| b > cy && b < top && cx.max(x) > x0 && cx.min(x) < x1)
            .map(|(b, _)| b + EXIT_STUB)
            .fold(f64::NEG_INFINITY, f64::max);
        if past.is_finite() && past < top - EXIT_STUB {
            head.extend([(cx, past); 2]);
        }
    }
    head
}

/// Route `r` re-run between its outside point `o` and inside point `i`:
/// through the frame's top edge (at `top`) at column `x`, down to the
/// corridor at `depth`, across to column `drop` (`i`'s own, unless that is
/// taken) and on into `i`.
pub(super) fn detour(
    r: &[Pt],
    (o, i): (usize, usize),
    x: f64,
    (top, depth, drop): (f64, f64, f64),
    (frames, shapes): (&[(Span, Rect)], &[Rect]),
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
            .find(|&k| head[k] == head[k - 1] && head[k].1 < top - EXIT_STUB)
            .unwrap_or(keep.saturating_sub(1));
        // That point ending a bend into this column: bend straight for `x`
        // from where that bend started instead, never back across.
        let bent = last >= 3
            && head[last - 2] == head[last - 3]
            && (head[last - 2].0 - out.0).abs() >= 0.5
            && (head[last].0 - out.0).abs() < 0.5;
        let plain = cut(&head, if bent { last - 2 } else { last }, x, top, frames);
        // A run in this column entered from the side the route passes on
        // (however many layers long): pass from where it bent in instead,
        // never out and back, when that way hits no shape and crosses no
        // more frame sides.
        let column = |p: &Pt| (p.0 - out.0).abs() < 0.5;
        let run = (1..=last)
            .rev()
            .take_while(|&j| column(&head[j - 1]))
            .count();
        let from = last - run;
        let turned =
            (from >= keep && column(&head[last]) && (head[from - 1].0 - out.0) * (x - out.0) > 0.0)
                .then(|| cut(&head, from - 1, x, top, frames))
                .filter(|t| {
                    let tail = |h: &[Pt]| h.get(from - 1..).unwrap_or(&[]).to_vec();
                    clean(&tail(t), &tail(&plain), x, top, (frames, shapes))
                });
        head = turned.unwrap_or(plain);
        // Its last run, out past both the column it came from and the
        // passing one: runs on in the nearer of the two instead, so it
        // never goes out and comes back.
        let at = head.last().map_or(x, |p| p.0);
        let run = head
            .iter()
            .rev()
            .take_while(|p| (p.0 - at).abs() < 0.5)
            .count();
        let j = head.len() - run;
        let prev = head.get(j.wrapping_sub(1)).map_or(at, |p| p.0);
        if j >= 2 && (x - at) * (prev - at) > 0.0 {
            let to = if (x - at).abs() < (prev - at).abs() {
                x
            } else {
                prev
            };
            let mut onto = head.clone();
            for p in &mut onto[j..] {
                p.0 = to;
            }
            if clean(&onto[j - 1..], &head[j - 1..], x, top, (frames, shapes)) {
                head = onto;
            }
        }
    }
    // Into the frame straight down at `x`, whatever came before. A bend
    // that already ends just above the frame (`lanes`) ends at `x` instead,
    // rather than turning back along the frame's edge.
    let stub = (x, top - EXIT_STUB);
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
    // Dropping at a column of its own, the rest of the way runs on there —
    // its end too, as long as that stays on its shape's face.
    let own = inn.0;
    let last = walk.len().saturating_sub(1);
    let on_face = |p: Pt| {
        shapes.iter().any(|s| {
            let holds =
                |x: f64| x > s.0 && x < s.0 + s.2 && p.1 > s.1 - 0.5 && p.1 < s.1 + s.3 + 0.5;
            holds(p.0) && drop >= s.0 + END_INSET && drop <= s.0 + s.2 - END_INSET
        })
    };
    head.extend(walk[i..].iter().enumerate().map(|(k, &p)| {
        let end = i + k == last;
        if (p.0 - own).abs() < 0.5 && (!end || shapes.is_empty() || on_face(p)) {
            (drop, p.1)
        } else {
            p
        }
    }));
    if !entering {
        head.reverse();
    }
    head
}
