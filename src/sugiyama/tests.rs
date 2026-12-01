use std::collections::HashMap;

use super::{layout_with, Graph, Layout, LayoutConfig, LayoutError, NodeId};

fn layout(g: &Graph) -> Result<Layout, LayoutError> {
    layout_with(g, &LayoutConfig::default())
}

fn make_graph(nodes: &[NodeId], edges: &[(NodeId, NodeId)], size: (f64, f64)) -> Graph {
    let node_size: HashMap<_, _> = nodes.iter().map(|&n| (n, size)).collect();
    Graph {
        nodes: nodes.to_vec(),
        edges: edges.to_vec(),
        node_size,
        ..Graph::default()
    }
}

#[test]
fn empty_graph() {
    let g = Graph::default();
    let l = layout(&g).unwrap();
    assert!(l.node_pos.is_empty());
    assert!(l.edge_points.is_empty());
}

#[test]
fn single_node() {
    let g = make_graph(&[1], &[], (40.0, 20.0));
    let l = layout(&g).unwrap();
    assert_eq!(l.node_pos.len(), 1);
    assert!(l.node_pos.contains_key(&1));
}

#[test]
fn linear_chain() {
    let g = make_graph(&[1, 2, 3], &[(1, 2), (2, 3)], (40.0, 20.0));
    let l = layout(&g).unwrap();
    let y1 = l.node_pos[&1].1;
    let y2 = l.node_pos[&2].1;
    let y3 = l.node_pos[&3].1;
    assert!(y1 < y2 && y2 < y3, "layers must increase in y");
    assert_eq!(l.edge_points.len(), 2);
    for pts in l.edge_points.values() {
        assert!(pts.len() >= 2);
    }
}

#[test]
fn long_edge_gets_waypoints() {
    // 1 -> 2 -> 3 -> 4 -> 5 plus a long edge 1 -> 5 (span = 4 → 3 dummies → 5 waypoints)
    let g = make_graph(
        &[1, 2, 3, 4, 5],
        &[(1, 2), (2, 3), (3, 4), (4, 5), (1, 5)],
        (40.0, 20.0),
    );
    let l = layout(&g).unwrap();
    let long_edge = l.edge_points.get(&(1, 5)).expect("long edge present");
    // endpoints + 3 dummies
    assert_eq!(long_edge.len(), 5);
    // y must monotonically increase along the polyline
    for w in long_edge.windows(2) {
        assert!(w[0].1 <= w[1].1 + 1e-6, "polyline y not monotonic");
    }
}

#[test]
fn cycle_is_broken() {
    let g = make_graph(&[1, 2, 3], &[(1, 2), (2, 3), (3, 1)], (40.0, 20.0));
    let l = layout(&g).unwrap();
    // All three nodes positioned without error.
    assert_eq!(l.node_pos.len(), 3);
    // All three edges have waypoints (in user-supplied direction).
    assert!(l.edge_points.contains_key(&(1, 2)));
    assert!(l.edge_points.contains_key(&(2, 3)));
    assert!(l.edge_points.contains_key(&(3, 1)));
    // The reversed edge (3 -> 1) must still produce a polyline from 3's
    // position to 1's position.
    let pts = &l.edge_points[&(3, 1)];
    let p3 = l.node_pos[&3];
    let p1 = l.node_pos[&1];
    assert!((pts.first().unwrap().0 - p3.0).abs() < 1e-6);
    assert!((pts.first().unwrap().1 - p3.1).abs() < 1e-6);
    assert!((pts.last().unwrap().0 - p1.0).abs() < 1e-6);
    assert!((pts.last().unwrap().1 - p1.1).abs() < 1e-6);
}

#[test]
fn self_loop_present_in_output() {
    let g = make_graph(&[1, 2], &[(1, 1), (1, 2)], (40.0, 20.0));
    let l = layout(&g).unwrap();
    assert!(l.edge_points.contains_key(&(1, 1)));
    assert!(l.edge_points.contains_key(&(1, 2)));
}

#[test]
fn diamond_no_overlap() {
    // 1 splits to 2 & 3, both merge into 4.
    let g = make_graph(
        &[1, 2, 3, 4],
        &[(1, 2), (1, 3), (2, 4), (3, 4)],
        (40.0, 20.0),
    );
    let l = layout(&g).unwrap();
    // 2 and 3 are on the same layer — verify they don't overlap.
    let p2 = l.node_pos[&2];
    let p3 = l.node_pos[&3];
    assert!((p2.1 - p3.1).abs() < 1e-6, "siblings on same layer");
    assert!(
        (p2.0 - p3.0).abs() >= 40.0,
        "nodes don't overlap horizontally"
    );
}

#[test]
fn errors_on_unknown_node() {
    let mut g = make_graph(&[1, 2], &[(1, 3)], (10.0, 10.0));
    g.edges = vec![(1, 99)];
    let err = layout(&g).unwrap_err();
    match err {
        super::LayoutError::UnknownNode(99) => {}
        e => panic!("unexpected error: {e:?}"),
    }
}

#[test]
fn errors_on_missing_size() {
    let g = Graph {
        nodes: vec![1, 2],
        edges: vec![(1, 2)],
        node_size: HashMap::from([(1, (10.0, 10.0))]),
        ..Graph::default()
    };
    assert_eq!(layout(&g).unwrap_err(), super::LayoutError::MissingSize(2));
}

#[test]
fn parallel_edges_keep_their_own_dummy_chains() {
    // Two edges 1 -> 3 skip layer 1 (held by 2): each gets its own dummy, so
    // their per-index polylines differ while `edge_points` holds just one.
    let g = make_graph(&[1, 2, 3], &[(1, 2), (2, 3), (1, 3), (1, 3)], (40.0, 20.0));
    let l = layout(&g).unwrap();
    assert_eq!(l.edge_polylines.len(), 4);
    let (a, b) = (&l.edge_polylines[2], &l.edge_polylines[3]);
    assert_eq!(a.len(), 3);
    assert_eq!(b.len(), 3);
    assert_ne!(a[1], b[1], "parallel edges share a dummy");
}

fn labelled(nodes: &[NodeId], edges: &[(NodeId, NodeId)], labels: &[(usize, (f64, f64))]) -> Graph {
    Graph {
        edge_label: labels.iter().copied().collect(),
        ..make_graph(nodes, edges, (40.0, 20.0))
    }
}

#[test]
fn every_labelled_edge_gets_one_label_point_on_its_polyline() {
    let g = labelled(
        &[1, 2, 3, 4],
        &[(1, 2), (1, 3), (2, 4), (1, 4), (3, 1)],
        &[(0, (50.0, 18.0)), (3, (70.0, 18.0)), (4, (30.0, 18.0))],
    );
    let l = layout(&g).unwrap();
    for i in 0..g.edges.len() {
        let label = l.label(i);
        assert_eq!(label.is_some(), g.edge_label.contains_key(&i), "edge {i}");
        if let Some(label) = label {
            let pts = &l.edge_polylines[i];
            assert_eq!(pts[label.at], label.center, "edge {i}");
            assert!(label.at > 0 && label.at + 1 < pts.len());
        }
    }
    // Labelled edges keep their own routes, out of `edge_points`.
    assert!(!l.edge_points.contains_key(&(1, 2)));
    assert!(l.edge_points.contains_key(&(1, 3)));
}

#[test]
fn label_sits_on_a_half_rank_between_its_ends() {
    // 1 -> 2 labelled: the label row lies between the two ranks, half a
    // layer gap from each.
    let g = labelled(&[1, 2], &[(1, 2)], &[(0, (60.0, 18.0))]);
    let l = layout(&g).unwrap();
    let (y1, y2) = (l.node_pos[&1].1, l.node_pos[&2].1);
    let c = l.label(0).expect("label").center;
    let gap = LayoutConfig::default().layer_gap / 2.0;
    assert!((c.1 - (y1 + 10.0 + gap + 9.0)).abs() < 1e-9, "{c:?}");
    assert!((y2 - (c.1 + 9.0 + gap + 10.0)).abs() < 1e-9);
    // A curve runs straight through it: symmetric neighbours on the flow axis.
    let pts = &l.edge_polylines[0];
    let at = l.label(0).expect("label").at;
    assert_eq!((pts[at - 1].0, pts[at + 1].0), (c.0, c.0));
    assert!((pts[at - 1].1 + pts[at + 1].1 - 2.0 * c.1).abs() < 1e-9);
}

#[test]
fn labels_keep_clear_of_their_row_neighbours() {
    // A fan of labelled edges: every label row neighbour, label or edge
    // dummy, stays a node gap clear of each label.
    let edges: Vec<(NodeId, NodeId)> = (2..7).map(|v| (1, v)).collect();
    let labels: Vec<(usize, (f64, f64))> = (0..5).map(|i| (i, (90.0, 18.0))).collect();
    let g = labelled(&[1, 2, 3, 4, 5, 6], &edges, &labels);
    let l = layout(&g).unwrap();
    let mut row: Vec<(f64, f64)> = (0..5)
        .map(|i| (l.label(i).expect("label").center.0, 90.0))
        .collect();
    row.sort_by(|a, b| a.0.total_cmp(&b.0));
    for w in row.windows(2) {
        let room = w[1].0 - w[0].0 - (w[0].1 + w[1].1) / 2.0;
        assert!(room >= LayoutConfig::default().node_gap - 1e-9, "{row:?}");
    }
    // ...and every label in one row.
    let y = l.label(0).expect("label").center.1;
    assert!((0..5).all(|i| l.label(i).expect("label").center.1 == y));
}

#[test]
fn unlabelled_gaps_keep_their_height() {
    // 1 -> 2 -> 3, only 2 -> 3 labelled: the first gap is unchanged.
    let plain = layout(&make_graph(&[1, 2, 3], &[(1, 2), (2, 3)], (40.0, 20.0))).unwrap();
    let g = labelled(&[1, 2, 3], &[(1, 2), (2, 3)], &[(1, (50.0, 18.0))]);
    let l = layout(&g).unwrap();
    let dy = |l: &Layout, a, b| l.node_pos[&b].1 - l.node_pos[&a].1;
    assert_eq!(dy(&l, 1, 2), dy(&plain, 1, 2));
    assert_eq!(dy(&l, 2, 3), dy(&plain, 2, 3) + 18.0);
}

#[test]
fn a_long_edge_shares_a_label_row_already_open() {
    // 1 -> 2 -> 3 and 1 -> 3, both labelled: the long edge's label joins
    // the row 1 -> 2 opened, so only one gap grows.
    let g = labelled(
        &[1, 2, 3],
        &[(1, 2), (2, 3), (1, 3)],
        &[(0, (50.0, 18.0)), (2, (50.0, 18.0))],
    );
    let l = layout(&g).unwrap();
    assert_eq!(l.label(0).unwrap().center.1, l.label(2).unwrap().center.1);
    let plain = layout(&make_graph(
        &[1, 2, 3],
        &[(1, 2), (2, 3), (1, 3)],
        (40.0, 20.0),
    ))
    .unwrap();
    let dy = |l: &Layout| l.node_pos[&3].1 - l.node_pos[&2].1;
    assert_eq!(dy(&l), dy(&plain));
}

#[test]
fn a_back_edge_label_sits_on_its_reversed_route() {
    let g = labelled(&[1, 2], &[(1, 2), (2, 1)], &[(1, (40.0, 18.0))]);
    let l = layout(&g).unwrap();
    let pts = &l.edge_polylines[1];
    assert_eq!(pts[0], l.node_pos[&2]);
    assert_eq!(*pts.last().unwrap(), l.node_pos[&1]);
    let c = l.label(1).unwrap().center;
    assert!(c.1 > l.node_pos[&1].1 && c.1 < l.node_pos[&2].1);
}

#[test]
fn a_labelled_self_loop_gets_room_beside_its_node() {
    let g = labelled(&[1, 2], &[(1, 1), (1, 2), (2, 1)], &[(0, (50.0, 18.0))]);
    let l = layout(&g).unwrap();
    let (cx, cy) = l.node_pos[&1];
    let label = l.label(0).expect("loop label");
    // Right of the node, at its middle, and inside the layout's width.
    assert!(label.center.0 - 25.0 >= cx + 20.0);
    assert_eq!(label.center.1, cy);
    assert!(label.center.0 + 25.0 <= l.width + 1e-9);
    // It ends on the node's middle line, each end a straight run square to
    // the right face (y fixed along it).
    let pts = &l.edge_polylines[0];
    let n = pts.len();
    assert_eq!((pts[0].0, pts[n - 1].0), (cx, cx));
    assert!(pts[..3].iter().all(|p| p.1 == pts[0].1));
    assert!(pts[n - 3..].iter().all(|p| p.1 == pts[n - 1].1));
    assert!(pts[0].1 < cy && pts[n - 1].1 > cy);
    // The node's other edges end at its centre too, not its footprint's.
    assert_eq!(l.edge_polylines[1][0], (cx, cy));
}

#[test]
fn further_loops_on_one_node_run_well_apart() {
    let g = labelled(
        &[1],
        &[(1, 1), (1, 1)],
        &[(0, (40.0, 18.0)), (1, (40.0, 18.0))],
    );
    let l = layout(&g).unwrap();
    let (a, b) = (&l.edge_polylines[0], &l.edge_polylines[1]);
    let top = |p: &Vec<(f64, f64)>| p.iter().map(|q| q.1).fold(f64::INFINITY, f64::min);
    assert!(top(b) <= top(a) - 19.0, "{a:?} {b:?}");
    // The second runs the other way round: the heads land on opposite
    // halves of the face, about its middle.
    let (cy, end) = (l.node_pos[&1].1, |p: &Vec<(f64, f64)>| p[p.len() - 1].1);
    assert!((end(a) - cy) * (end(b) - cy) < 0.0, "{a:?} {b:?}");
}

#[test]
fn sibling_frames_whose_members_average_alike_never_interleave() {
    // #400 (seed 562): frames 1 and 2 inside frame 0, their members' mean
    // positions tied, used to take opposite orders on their two layers and
    // overlap; a frame beside 0 then overlapped it too.
    let cluster = |parent: Option<usize>, nodes: Vec<NodeId>| super::Cluster {
        parent,
        nodes,
        pad: [28.0; 4],
        ..Default::default()
    };
    let g = Graph {
        clusters: vec![
            cluster(None, vec![10]),
            cluster(Some(0), vec![3, 4, 5]),
            cluster(Some(0), vec![7, 8, 9]),
            cluster(None, vec![12, 13]),
            cluster(None, vec![]),
            cluster(Some(4), vec![16, 17]),
            cluster(None, vec![19, 20]),
        ],
        ..make_graph(
            &[3, 4, 5, 7, 8, 9, 10, 12, 13, 16, 17, 19, 20, 21],
            &[
                (19, 3),
                (5, 8),
                (8, 21),
                (19, 21),
                (4, 9),
                (12, 16),
                (7, 17),
                (12, 10),
            ],
            (60.0, 44.0),
        )
    };
    let l = layout_with(&g, &LayoutConfig::default()).expect("layout");
    let b: Vec<[f64; 4]> = l.cluster_box.iter().map(|b| b.expect("frame")).collect();
    let apart =
        |p: [f64; 4], q: [f64; 4]| p[2] <= q[0] || q[2] <= p[0] || p[3] <= q[1] || q[3] <= p[1];
    assert!(apart(b[1], b[2]), "{:?} {:?}", b[1], b[2]);
    assert!(apart(b[0], b[6]), "{:?} {:?}", b[0], b[6]);
}

#[test]
fn given_ranks_replace_the_ranking_and_gaps_take_extra_room() {
    // 0 -> 2 and 1 -> 2: longest path puts 0 and 1 on one layer; given
    // ranks keep 1 a layer below 0 (renumbered from 0, 5, 9).
    let mut g = make_graph(&[0, 1, 2], &[(0, 2), (1, 2)], (40.0, 20.0));
    g.rank = [(0, 0), (1, 5), (2, 9)].into_iter().collect();
    let cfg = LayoutConfig::default();
    let l = layout_with(&g, &cfg).expect("layout");
    let y = |v: NodeId| l.node_pos[&v].1;
    assert!(y(0) < y(1) && y(1) < y(2));
    let plain = y(1) - y(0);
    g.gap_room = [(0, 100.0)].into_iter().collect();
    let l = layout_with(&g, &cfg).expect("layout");
    let y = |v: NodeId| l.node_pos[&v].1;
    assert!((y(1) - y(0) - plain - 100.0).abs() < 1e-6);
    // An edge running up the given ranks: the layout ranks as usual.
    g.rank.insert(2, 0);
    let l = layout_with(&g, &cfg).expect("layout");
    assert!(l.node_pos[&0].1 < l.node_pos[&2].1);
}
