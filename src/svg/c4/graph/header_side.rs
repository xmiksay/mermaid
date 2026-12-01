//! Which way a route passes a frame's header: straight down past it into
//! its shape, right of it through the top, or down the frame's left side.

use super::super::outline::Rect;
use super::ends::END_INSET;
use super::frames::EDGE_GAP;
use super::Pt;

/// Whether route `r` (crossing the frame between its outside point `o` and
/// inside point `i`) can drop past the header at `right_of` straight into
/// its shape: it runs straight on into a shape (`shapes`) in the frame's
/// first row, or anywhere when its column is that close already, whose face
/// reaches that column, and no other end (`ends`)
/// sits there. Such a route never needs to come back at all.
pub(super) fn drops_straight(
    r: &[Pt],
    (o, i): (usize, usize),
    right_of: f64,
    shapes: &[Rect],
    ends: &[Pt],
) -> bool {
    let (Some(&end), Some(&inn)) = (if o < i { r.last() } else { r.first() }, r.get(i)) else {
        return false;
    };
    let rest = if o < i { r.get(i..) } else { r.get(..=i) }.unwrap_or(&[]);
    if rest.iter().any(|p| (p.0 - inn.0).abs() >= 0.5) {
        return false;
    }
    let face = shapes
        .iter()
        .find(|s| end.0 > s.0 && end.0 < s.0 + s.2 && end.1 > s.1 && end.1 < s.1 + s.3);
    face.is_some_and(|s| {
        (s.1 <= inn.1 + EDGE_GAP || (right_of - inn.0).abs() <= 2.0 * EDGE_GAP)
            && right_of >= s.0 + END_INSET
            && right_of <= s.0 + s.2 - END_INSET
            && ends
                .iter()
                .filter(|e| (e.0 - end.0).abs() > 0.5 || (e.1 - end.1).abs() > 0.5)
                .all(|e| (e.0 - right_of).abs() >= EDGE_GAP || (e.1 - end.1).abs() > s.3)
    })
}

/// Whether route `r` passes the header on the frame's left (at `left_of`)
/// rather than its right (`right_of`), reaching the frame at column `own`:
/// whichever turns back fewest times, then runs least across, taking in
/// the column it comes from and every one it heads on to inside the frame
/// (so a route past nested headers passes them on one side).
pub(super) fn passes_left(
    r: &[Pt],
    (o, i): (usize, usize),
    own: f64,
    (left_of, right_of): (f64, f64),
) -> bool {
    let from = arrival(r, (o, i));
    let cost = |turn: f64| {
        let xs: Vec<f64> = [from, turn, own]
            .into_iter()
            .chain(onward(r, (o, i)))
            .collect();
        zigzag(&xs)
    };
    cost(left_of) < cost(right_of)
}

/// The column route `r` comes from on its way into the frame between its
/// outside point `o` and inside point `i`: the last one before the column
/// it reaches the frame on.
fn arrival(r: &[Pt], (o, i): (usize, usize)) -> f64 {
    let Some(&out) = r.get(o) else {
        return 0.0;
    };
    let before: Vec<&Pt> = if o < i {
        r[..o].iter().rev().collect()
    } else {
        r.get(o + 1..).unwrap_or(&[]).iter().collect()
    };
    before
        .into_iter()
        .find(|p| (p.0 - out.0).abs() > 0.5)
        .map_or(out.0, |p| p.0)
}

/// The columns route `r` runs on through inside the frame past its inside
/// point `i`, to its end.
fn onward(r: &[Pt], (o, i): (usize, usize)) -> Vec<f64> {
    let after: Vec<&Pt> = if o < i {
        r.get(i + 1..).unwrap_or(&[]).iter().collect()
    } else {
        r[..i.min(r.len())].iter().rev().collect()
    };
    after.into_iter().map(|p| p.0).collect()
}

/// How often a walk across `xs` turns back, and how far it runs across.
fn zigzag(xs: &[f64]) -> (usize, f64) {
    let steps: Vec<f64> = xs
        .windows(2)
        .map(|w| w[1] - w[0])
        .filter(|d| d.abs() > 0.5)
        .collect();
    let turns = steps.windows(2).filter(|d| d[0] * d[1] < 0.0).count();
    (turns, steps.iter().map(|d| d.abs()).sum())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zigzag_counts_turns_back() {
        assert_eq!(zigzag(&[0.0, 10.0, 10.0, 30.0]), (0, 30.0));
        assert_eq!(zigzag(&[0.0, 10.0, 4.0, 20.0]), (2, 32.0));
    }

    #[test]
    fn a_route_heading_left_inside_passes_on_the_right() {
        // From column 330 into a frame (left side 100, header clear at
        // 600) at 362, then on left to 280: past the right, the route only
        // turns back once; past the left it would turn twice.
        let r = [(330.0, 0.0), (362.0, 50.0), (362.0, 100.0), (280.0, 150.0)];
        assert!(!passes_left(&r, (0, 2), 362.0, (100.0, 600.0)));
        // Heading on right instead, it passes on the left.
        let r = [(330.0, 0.0), (362.0, 50.0), (362.0, 100.0), (500.0, 150.0)];
        assert!(passes_left(&r, (0, 2), 362.0, (300.0, 900.0)));
    }

    #[test]
    fn a_route_drops_straight_into_a_shape_under_the_header_edge() {
        // Straight down at 200 into a shape 150..370 (top 120); the header
        // clears at 260, which the face reaches.
        let r = [(200.0, 0.0), (200.0, 60.0), (200.0, 120.5)];
        let shape = (150.0, 120.0, 220.0, 80.0);
        assert!(drops_straight(&r, (0, 2), 260.0, &[shape], &[]));
        // Past the face's reach, it cannot.
        assert!(!drops_straight(&r, (0, 2), 365.0, &[shape], &[]));
        // Nor when another end already sits at that column.
        assert!(!drops_straight(
            &r,
            (0, 2),
            260.0,
            &[shape],
            &[(262.0, 120.0)]
        ));
    }
}
