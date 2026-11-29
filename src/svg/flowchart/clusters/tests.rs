use super::*;

#[test]
fn a_route_is_cut_where_it_enters_the_frame() {
    let f = EndClip {
        center: (50.0, 50.0),
        size: (40.0, 40.0),
        shape: None,
    };
    let pts = [(50.0, -40.0), (50.0, 0.0), (50.0, 50.0)];
    let (r, end) = cut(&pts, &f, true).expect("crosses");
    assert_eq!(r, vec![(50.0, -40.0), (50.0, 0.0), (50.0, 30.0)]);
    assert_eq!(end.center, (50.0, 30.0));
    let back: Vec<Pt> = pts.iter().rev().copied().collect();
    let (r, _) = cut(&back, &f, false).expect("crosses");
    assert_eq!(r.first(), Some(&(50.0, 30.0)));
    assert!(cut(&[(50.0, 40.0), (50.0, 50.0)], &f, true).is_none());
}

#[test]
fn a_member_leaves_its_frame_by_the_nearest_side_below_the_title() {
    let f = EndClip {
        center: (50.0, 50.0),
        size: (100.0, 100.0),
        shape: None,
    };
    assert_eq!(side_exit(&f, (50.0, 5.0)), Some((0.0, 5.0)));
    assert_eq!(side_exit(&f, (90.0, 50.0)), Some((100.0, 50.0)));
    assert_eq!(side_exit(&f, (50.0, 95.0)), Some((50.0, 100.0)));
    assert_eq!(side_exit(&f, (150.0, 50.0)), None);
}
