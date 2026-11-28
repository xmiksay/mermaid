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

#[test]
fn fit_beside_keeps_a_slot_on_its_source_side() {
    // An arrow (18 wide) coming from the right of a bare fixed end landing at
    // the centre moves right of it: 9 + 0 + 4 clear.
    let at = fit_beside(&[(18.0, 50.0)], vec![0.0], &[(0.0, 0.0, 10.0)], 30.0, true);
    assert_eq!(at, Some(vec![Some(13.0)]));
}

#[test]
fn fit_beside_drops_only_the_slot_that_overruns() {
    // Fixed ends at -10 and +20 (sources 0 and 30). A slot from the far left
    // fits left of -10; one from between them sits right of -10 (13 clear)
    // and left of +20; one from beyond +20 would need 33, past the face's
    // reach of 25, and pulled back to 25 it lands on the end at +20 — its
    // place before the push (10) is on the wrong side of that end, so it
    // drops its slot and keeps its own ray, while the others keep theirs.
    let slots = [(18.0, -50.0), (18.0, 10.0), (18.0, 60.0)];
    let fixed = [(-10.0, 0.0, 0.0), (20.0, 0.0, 30.0)];
    let at = fit_beside(&slots, vec![-22.0, 0.0, 10.0], &fixed, 25.0, true).expect("row");
    assert_eq!(at[0], Some(-23.0));
    assert_eq!(at[1], Some(3.0));
    assert_eq!(at[2], None, "overruns the face: keeps its own ray");
    // Without leave to drop a slot the whole row is refused.
    assert_eq!(
        fit_beside(&slots, vec![-22.0, 0.0, 10.0], &fixed, 25.0, false),
        None
    );
    // Had its place before the push been on its side, it would keep it.
    let at = fit_beside(&slots, vec![-22.0, 0.0, 22.0], &fixed, 25.0, true).expect("row");
    assert_eq!(at[2], Some(22.0));
}
