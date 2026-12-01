//! Line-level invariants: arrowheads stay visible, and two relations never
//! draw on top of each other.

use super::*;
use crate::svg::label_layout::segment_rect_overlap;

type Pt = (f64, f64);

/// The arrowhead at the `tip` end of `line` (walked from the tip): the
/// marker is 9px long and 9px wide.
fn arrowhead(from_tip: &[Pt]) -> Option<[Pt; 3]> {
    let tip = *from_tip.first()?;
    let back = from_tip
        .iter()
        .find(|q| (q.0 - tip.0).hypot(q.1 - tip.1) > 0.5)?;
    let (dx, dy) = (back.0 - tip.0, back.1 - tip.1);
    let len = dx.hypot(dy);
    let (ux, uy) = (dx / len, dy / len);
    let base = (tip.0 + ux * 9.0, tip.1 + uy * 9.0);
    let (px, py) = (-uy * 4.5, ux * 4.5);
    Some([tip, (base.0 + px, base.1 + py), (base.0 - px, base.1 - py)])
}

fn in_triangle(p: Pt, [a, b, c]: [Pt; 3]) -> bool {
    let side = |o: Pt, q: Pt| (q.0 - o.0) * (p.1 - o.1) - (q.1 - o.1) * (p.0 - o.0);
    let (d1, d2, d3) = (side(a, b), side(b, c), side(c, a));
    !((d1 < 0.0 || d2 < 0.0 || d3 < 0.0) && (d1 > 0.0 || d2 > 0.0 || d3 > 0.0))
}

fn touches(r: Rect, t: [Pt; 3]) -> bool {
    let inside = |p: Pt| p.0 > r.0 && p.0 < r.0 + r.2 && p.1 > r.1 && p.1 < r.1 + r.3;
    let corners = [
        (r.0, r.1),
        (r.0 + r.2, r.1),
        (r.0, r.1 + r.3),
        (r.0 + r.2, r.1 + r.3),
    ];
    t.iter().any(|&p| inside(p))
        || corners.iter().any(|&c| in_triangle(c, t))
        || (0..3).any(|k| segment_rect_overlap(t[k], t[(k + 1) % 3], r) > 0.0)
}

/// No label covers any arrowhead (requirements 3 and 5: every arrowhead
/// stays visible).
pub(super) fn check_arrowheads(s: &Scene) {
    let heads: Vec<(String, [Pt; 3])> = s
        .rels
        .iter()
        .flat_map(|p| {
            let tag = format!("{} -> {}", p.rel.from, p.rel.to);
            let rev: Vec<Pt> = p.line.iter().rev().copied().collect();
            let mut out = vec![(tag.clone(), arrowhead(&rev))];
            if p.rel.bidirectional {
                out.push((tag, arrowhead(&p.line)));
            }
            out.into_iter().filter_map(|(t, h)| Some((t, h?)))
        })
        .collect();
    for p in &s.rels {
        let Some(label) = p.label_rect() else {
            continue;
        };
        for (tag, head) in &heads {
            assert!(
                !touches(label, *head),
                "label {:?} covers the arrowhead of {tag}",
                p.rel.label
            );
        }
    }
}

fn seg_dist(p: Pt, a: Pt, b: Pt) -> f64 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let len2 = dx * dx + dy * dy;
    let t = if len2 < 1e-12 {
        0.0
    } else {
        (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / len2).clamp(0.0, 1.0)
    };
    (p.0 - a.0 - t * dx).hypot(p.1 - a.1 - t * dy)
}

/// No two relations run on top of each other: no stretch longer than 4px of
/// one line lies within 2px of another *running the same way* (within 5°) —
/// a crossing at any angle spends a few pixels that close, so direction is
/// what tells a shared stretch from a crossing.
pub(super) fn check_no_shared_stretch(s: &Scene) {
    let bbox = |l: &[Pt]| {
        l.iter()
            .fold((f64::MAX, f64::MAX, f64::MIN, f64::MIN), |b, p| {
                (b.0.min(p.0), b.1.min(p.1), b.2.max(p.0), b.3.max(p.1))
            })
    };
    for (i, a) in s.rels.iter().enumerate() {
        let ba = bbox(&a.line);
        for b in &s.rels[i + 1..] {
            let bb = bbox(&b.line);
            if ba.0 > bb.2 + 2.0 || bb.0 > ba.2 + 2.0 || ba.1 > bb.3 + 2.0 || bb.1 > ba.3 + 2.0 {
                continue;
            }
            let near = |p: Pt, dir: Pt| {
                p.0 > bb.0 - 2.0
                    && p.0 < bb.2 + 2.0
                    && p.1 > bb.1 - 2.0
                    && p.1 < bb.3 + 2.0
                    && b.line.windows(2).any(|w| {
                        let (dx, dy) = (w[1].0 - w[0].0, w[1].1 - w[0].1);
                        let len = dx.hypot(dy);
                        len > 1e-9
                            && seg_dist(p, w[0], w[1]) < 2.0
                            && (dir.0 * dx + dir.1 * dy).abs() / len > 0.996
                    })
            };
            let mut run = 0.0;
            for w in a.line.windows(2) {
                let len = (w[1].0 - w[0].0).hypot(w[1].1 - w[0].1);
                if len < 1e-9 {
                    continue;
                }
                let dir = ((w[1].0 - w[0].0) / len, (w[1].1 - w[0].1) / len);
                let steps = len.ceil().max(1.0) as usize;
                for k in 1..=steps {
                    let t = k as f64 / steps as f64;
                    let p = (
                        w[0].0 + t * (w[1].0 - w[0].0),
                        w[0].1 + t * (w[1].1 - w[0].1),
                    );
                    run = if near(p, dir) {
                        run + len / steps as f64
                    } else {
                        0.0
                    };
                    assert!(
                        run <= 4.0,
                        "{} -> {} and {} -> {} run together at {p:?}",
                        a.rel.from,
                        a.rel.to,
                        b.rel.from,
                        b.rel.to
                    );
                }
            }
        }
    }
}

/// The straight runs across (`true`) or down the page in `line`, at least
/// 20px long: `(across, at, from, to)`.
fn runs(line: &[Pt]) -> Vec<(bool, f64, f64, f64)> {
    let mut out = Vec::new();
    for across in [true, false] {
        let along = |p: Pt| if across { p.0 } else { p.1 };
        let level = |p: Pt| if across { p.1 } else { p.0 };
        let mut k = 0;
        while k + 1 < line.len() {
            let mut j = k;
            while j + 1 < line.len() && (level(line[j + 1]) - level(line[k])).abs() < 0.5 {
                j += 1;
            }
            let (a, b) = (along(line[k]), along(line[j]));
            if (b - a).abs() >= 20.0 {
                out.push((across, level(line[k]), a.min(b), a.max(b)));
            }
            k = j.max(k + 1);
        }
    }
    out
}

/// Straight runs of two relations that lie side by side read as one line
/// unless they keep apart: no two run along each other within 8px for 40px
/// or more (#400: tracks packed 4px apart).
pub(super) fn check_run_separation(s: &Scene) {
    let all: Vec<Vec<(bool, f64, f64, f64)>> = s.rels.iter().map(|p| runs(&p.line)).collect();
    for (i, a) in all.iter().enumerate() {
        for (j, b) in all.iter().enumerate().skip(i + 1) {
            for &(xa, la, fa, ta) in a {
                for &(xb, lb, fb, tb) in b {
                    let overlap = ta.min(tb) - fa.max(fb);
                    let gap = (la - lb).abs();
                    assert!(
                        xa != xb || gap >= 8.0 || overlap < 40.0,
                        "{} -> {} and {} -> {} run {gap:.1}px apart for {overlap:.0}px",
                        s.rels[i].rel.from,
                        s.rels[i].rel.to,
                        s.rels[j].rel.from,
                        s.rels[j].rel.to
                    );
                }
            }
        }
    }
}

/// Where `line` turns back across the page: a stretch of more than `TURN`
/// one way across, then one as long the other way (#400: routes passing a
/// header went past it and came back, or jogged sideways into a face).
/// Two reversals are forced, not flagged, when the straight way across
/// would hit what the route turns round: stepping round a shape, or a frame
/// holding neither end (`shapes`), one way, then back; and, once per end
/// (`ends`: source, target), getting past the header of a frame (`heads`:
/// frame, header text) holding that end, with the stretch on the end's side
/// inside that frame. A route
/// passing nested headers one at a time, back and forth, takes a second
/// such turn at one end and is flagged.
pub(super) fn backtrack(
    line: &[Pt],
    shapes: &[Rect],
    heads: &[(Rect, Rect)],
    ends: [Rect; 2],
) -> Option<Pt> {
    const TURN: f64 = 20.0;
    const WIGGLE: f64 = 4.0;
    // How far off a shape a route keeps (`graph::unwind`, `EDGE_GAP`).
    const CLEAR: f64 = 12.0;
    // How far right of header text a passing route keeps
    // (`HEADER_TEXT_CLEARANCE` plus `headers`' own clearance).
    const HEADER_CLEAR: f64 = 14.0;
    // Stretches as (from x, to x, last point's index).
    let mut runs: Vec<(f64, f64, usize)> = Vec::new();
    let &first = line.first()?;
    let (mut start, mut ext, mut dir, mut at) = (first.0, first.0, 0.0_f64, 0);
    for (k, p) in line.iter().enumerate().skip(1) {
        let d = p.0 - ext;
        if dir == 0.0 {
            if d.abs() > WIGGLE {
                (dir, ext, at) = (d.signum(), p.0, k);
            }
        } else if d * dir > 0.0 {
            (ext, at) = (p.0, k);
        } else if -d * dir > WIGGLE {
            runs.push((start, ext, at));
            (start, ext, dir, at) = (ext, p.0, -dir, k);
        }
    }
    runs.push((start, ext, at));
    let holds = |f: &Rect, r: &Rect| {
        r.0 >= f.0 && r.1 >= f.1 && r.0 + r.2 <= f.0 + f.2 && r.1 + r.3 <= f.1 + f.3
    };
    let inside = |f: &Rect, p: Pt| p.0 > f.0 && p.0 < f.0 + f.2 && p.1 > f.1 && p.1 < f.1 + f.3;
    let mut used = [false; 2];
    for (n, w) in runs.windows(2).enumerate() {
        let ((a0, a1, ka), (b0, b1, kb)) = (w[0], w[1]);
        // Where the leaving stretch starts and the arriving one ends.
        let start = line[n.checked_sub(1).map_or(0, |m| runs[m].2)];
        let finish = line[kb];
        if (a1 - a0).abs() <= TURN || (b1 - b0).abs() <= TURN {
            continue;
        }
        // The stretch between: from the first run's turn to where the
        // second run is `TURN` away from its column (a drawn curve leaves it
        // gradually).
        let turn = line[ka];
        let lift = line[ka..]
            .iter()
            .take_while(|p| (p.0 - turn.0).abs() <= TURN)
            .last()
            .copied()
            .unwrap_or(turn);
        let (lo, hi) = (turn.1.min(lift.1), turn.1.max(lift.1));
        // `r` is in the way: across the way back (between the turn and the
        // column the route returns to), hit by the straight way from the
        // leaving stretch's start to the arriving one's finish, and the
        // turn column clear of it; a header also level with the stretch
        // between the two (passed beside, not curved round).
        let (near, far) = (turn.0.min(finish.0), turn.0.max(finish.0));
        let clear_of = |r: &Rect| turn.0 < r.0 || turn.0 > r.0 + r.2;
        let blocks = |r: &Rect| {
            r.0 < far && r.0 + r.2 > near && segment_rect_overlap(start, finish, *r) > 0.0
        };
        let level = |r: &Rect| r.1 < hi - 1.0 && r.1 + r.3 > lo + 1.0;
        let ours = |r: &Rect| ends.contains(r) || ends.iter().any(|e| holds(r, e));
        // A route keeps `CLEAR` off a shape: in the way that far out too.
        let wide = |r: &Rect| (r.0 - CLEAR, r.1, r.2 + 2.0 * CLEAR, r.3);
        let round = |r: &Rect| blocks(&wide(r)) && clear_of(r);
        if shapes.iter().filter(|r| !ours(r)).any(round) {
            continue;
        }
        let past = |end: usize, at: Pt| {
            !used[end]
                && heads.iter().any(|(f, h)| {
                    let w = (h.0, h.1, h.2 + HEADER_CLEAR, h.3);
                    blocks(&w) && level(&w) && clear_of(h) && holds(f, &ends[end]) && inside(f, at)
                })
        };
        if past(0, start) {
            used[0] = true;
        } else if past(1, finish) {
            used[1] = true;
        } else {
            return Some(turn);
        }
    }
    None
}

#[cfg(test)]
mod backtrack_tests {
    use super::*;

    // A frame 40..440 × 100..400 whose header text spans 54..300 × 104..140,
    // holding a shape 150..350 × 300..380.
    const FRAME: Rect = (40.0, 100.0, 400.0, 300.0);
    const HEAD: Rect = (54.0, 104.0, 246.0, 36.0);
    const SHAPE: Rect = (150.0, 300.0, 200.0, 80.0);
    const AWAY: Rect = (150.0, -100.0, 200.0, 60.0);

    #[test]
    fn one_pass_past_a_header_into_its_shape_is_forced() {
        // Down from above, right of the header, back left into the shape.
        let line = [
            (200.0, -40.0),
            (320.0, 60.0),
            (320.0, 160.0),
            (200.0, 200.0),
            (200.0, 300.0),
        ];
        assert_eq!(backtrack(&line, &[], &[(FRAME, HEAD)], [AWAY, SHAPE]), None);
    }

    #[test]
    fn passing_nested_headers_back_and_forth_is_flagged() {
        // Out of an inner frame right of its header, back left inside the
        // outer one, then right again past the outer header (#400 r4).
        let inner: Rect = (60.0, 200.0, 360.0, 190.0);
        let inner_head: Rect = (74.0, 204.0, 200.0, 36.0);
        let line = [
            (200.0, 300.0),
            (200.0, 260.0),
            (290.0, 250.0),
            (290.0, 190.0),
            (100.0, 180.0),
            (100.0, 150.0),
            (320.0, 90.0),
            (320.0, -40.0),
        ];
        let heads = [(FRAME, HEAD), (inner, inner_head)];
        assert!(backtrack(&line, &[], &heads, [SHAPE, AWAY]).is_some());
    }

    #[test]
    fn a_jog_into_a_face_is_flagged() {
        // Right 50px, then back left into the end: no header, no shape.
        let line = [
            (0.0, 0.0),
            (0.0, 100.0),
            (50.0, 110.0),
            (50.0, 150.0),
            (10.0, 160.0),
        ];
        let far: Rect = (-30.0, 160.0, 80.0, 40.0);
        assert!(backtrack(&line, &[], &[], [AWAY, far]).is_some());
    }

    #[test]
    fn a_detour_round_a_shape_off_the_way_is_flagged() {
        // #400 d2 "Backs onto": Price cache (482..702) to Cache (572..792)
        // round the far side of the Outbox (300..532), out of the way of the
        // straight drop: a needless detour, not a forced one (the Outbox is
        // level with it and clear of its turn, which once sufficed).
        let price: Rect = (482.0, 620.0, 220.0, 75.0);
        let outbox: Rect = (300.0, 790.0, 232.0, 75.0);
        let cache: Rect = (572.0, 960.0, 220.0, 85.0);
        let line = [
            (600.0, 695.0),
            (600.0, 740.0),
            (250.0, 740.0),
            (250.0, 900.0),
            (680.0, 900.0),
            (680.0, 960.0),
        ];
        let shapes = [price, outbox, cache];
        assert!(backtrack(&line, &shapes, &[], [price, cache]).is_some());
    }

    #[test]
    fn stepping_round_a_shape_and_back_is_not() {
        let line = [(0.0, 0.0), (80.0, 40.0), (80.0, 200.0), (0.0, 240.0)];
        let block: Rect = (-40.0, 60.0, 100.0, 120.0);
        assert_eq!(backtrack(&line, &[block], &[], [AWAY, AWAY]), None);
    }
}
