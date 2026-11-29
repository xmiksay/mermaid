use super::super::{layout_with, Cluster, Graph, Layout, LayoutConfig, NodeId};
use super::*;

fn graph(n: NodeId, edges: &[(NodeId, NodeId)], clusters: Vec<Cluster>) -> Graph {
    let nodes: Vec<NodeId> = (1..=n).collect();
    Graph {
        node_size: nodes.iter().map(|&v| (v, (40.0, 20.0))).collect(),
        nodes,
        edges: edges.to_vec(),
        clusters,
        ..Graph::default()
    }
}

fn cl(parent: Option<usize>, nodes: &[NodeId], transpose: bool) -> Cluster {
    Cluster {
        parent,
        nodes: nodes.to_vec(),
        pad: [20.0, 10.0, 10.0, 10.0],
        transpose,
        mirror: false,
        lean: None,
        margin: 0.0,
        min: (0.0, 0.0),
    }
}

fn rect(l: &Layout, v: NodeId) -> [f64; 4] {
    let (x, y) = l.node_pos[&v];
    [x - 20.0, y - 10.0, x + 20.0, y + 10.0]
}

fn meets(a: [f64; 4], b: [f64; 4]) -> bool {
    a[0].max(b[0]) < a[2].min(b[2]) && a[1].max(b[1]) < a[3].min(b[3])
}

/// Every node lies inside the frames holding it and clear of every other.
fn check(g: &Graph, l: &Layout) {
    let t = Tree::new(g);
    for (c, b) in l.cluster_box.iter().enumerate() {
        let b = b.expect("frame");
        for &v in &g.nodes {
            let r = rect(l, v);
            if t.inside(v, c) {
                assert!(
                    b[0] <= r[0] && r[2] <= b[2] && b[1] <= r[1] && r[3] <= b[3],
                    "{v} in {c}"
                );
            } else {
                assert!(!meets(r, b), "{v} clear of {c}: {r:?} {b:?}");
            }
        }
    }
    for &a in &g.nodes {
        for &b in g.nodes.iter().filter(|&&b| b > a) {
            assert!(!meets(rect(l, a), rect(l, b)), "{a} and {b} overlap");
        }
    }
}

#[test]
fn an_isolated_cluster_is_one_block() {
    // 1 → 2 → 3 around a cluster {4 → 5} no edge crosses.
    let g = graph(5, &[(1, 2), (2, 3), (4, 5)], vec![cl(None, &[4, 5], false)]);
    let l = layout_with(&g, &LayoutConfig::default()).unwrap();
    check(&g, &l);
    assert!(l.node_pos[&4].1 < l.node_pos[&5].1);
}

#[test]
fn a_linked_cluster_keeps_non_members_out() {
    // 1 → {2 → 3} → 4, plus 1 → 4 and 5 hanging off 1 beside the cluster.
    let edges = [(1, 2), (2, 3), (3, 4), (1, 4), (1, 5), (5, 4)];
    let g = graph(5, &edges, vec![cl(None, &[2, 3], false)]);
    let l = layout_with(&g, &LayoutConfig::default()).unwrap();
    check(&g, &l);
}

#[test]
fn nested_and_sibling_frames_stay_apart() {
    let edges = [
        (1, 2),
        (2, 3),
        (3, 4),
        (1, 5),
        (5, 6),
        (6, 4),
        (2, 6),
        (7, 3),
    ];
    let g = graph(
        7,
        &edges,
        vec![
            cl(None, &[2], false),
            cl(Some(0), &[3], false),
            cl(None, &[5, 6], false),
        ],
    );
    let l = layout_with(&g, &LayoutConfig::default()).unwrap();
    check(&g, &l);
    let (outer, inner) = (l.cluster_box[0].unwrap(), l.cluster_box[1].unwrap());
    assert!(outer[0] < inner[0] && inner[2] < outer[2] && outer[1] < inner[1]);
}

#[test]
fn a_transposed_cluster_runs_across_and_crossing_edges_reach_its_nodes() {
    // 1 → {2 → 3 → 4} with the cluster's flow across the diagram's.
    let g = graph(
        4,
        &[(1, 2), (2, 3), (3, 4)],
        vec![cl(None, &[2, 3, 4], true)],
    );
    let l = layout_with(&g, &LayoutConfig::default()).unwrap();
    check(&g, &l);
    let (a, b, c) = (l.node_pos[&2], l.node_pos[&3], l.node_pos[&4]);
    assert!(
        (a.1 - b.1).abs() < 1e-6 && (b.1 - c.1).abs() < 1e-6,
        "one row"
    );
    assert!(a.0 < b.0 && b.0 < c.0);
    let route = &l.edge_points[&(1, 2)];
    assert_eq!(route.last(), Some(&a));
    assert_eq!(route.first(), Some(&l.node_pos[&1]));
}

#[test]
fn entry_point_lies_on_the_box() {
    let b = [0.0, 0.0, 10.0, 10.0];
    assert_eq!(entry((5.0, -10.0), (5.0, 5.0), b), (5.0, 0.0));
    assert_eq!(entry((20.0, 5.0), (5.0, 5.0), b), (10.0, 5.0));
}

#[test]
fn a_label_on_an_edge_to_a_cluster_lies_outside_its_frame() {
    // 1 -> {2 -> 3 -> 4} -> 5, the cluster linked by edges to it: 0 (1 to
    // the cluster, laid out to 2) and 3 (the cluster to 5, laid out from 4),
    // both labelled; and 6 -> 4 into its side ranks, labelled too.
    let mut g = graph(
        6,
        &[(1, 2), (2, 3), (3, 4), (4, 5), (1, 6), (6, 4)],
        vec![cl(None, &[2, 3, 4], false)],
    );
    g.cluster_ends = [
        (0, [None, Some(0)]),
        (3, [Some(0), None]),
        (5, [None, Some(0)]),
    ]
    .into();
    g.edge_label = [(0, (30.0, 10.0)), (3, (30.0, 10.0)), (5, (30.0, 10.0))].into();
    let l = layout_with(&g, &LayoutConfig::default()).unwrap();
    let b = l.cluster_box[0].expect("frame");
    for i in [0, 3, 5] {
        let c = l.label(i).expect("label placed").center;
        let clear =
            c.0 + 15.0 <= b[0] || c.0 - 15.0 >= b[2] || c.1 + 5.0 <= b[1] || c.1 - 5.0 >= b[3];
        assert!(clear, "label {i} at {c:?} outside {b:?}");
    }
}
