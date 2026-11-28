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
