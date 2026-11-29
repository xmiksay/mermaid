use super::super::work::Work;
use super::super::{cycle, layer, order, Cluster, Graph, NodeId};
use super::*;
use crate::sugiyama::work::Side;

/// 1 → 2 → 3 with 2 in a cluster, and 4 → 5 beside it.
fn work() -> Work {
    let nodes: Vec<NodeId> = (1..=5).collect();
    let g = Graph {
        node_size: nodes.iter().map(|&n| (n, (20.0, 10.0))).collect(),
        nodes,
        edges: vec![(1, 2), (2, 3), (4, 5)],
        clusters: vec![Cluster {
            nodes: vec![2],
            pad: [10.0, 10.0, 5.0, 5.0],
            ..Cluster::default()
        }],
        ..Graph::default()
    };
    let mut w = Work::from_input(&g).unwrap();
    super::super::nest::sanitize(&mut w);
    cycle::remove(&mut w);
    layer::assign_pinned(&mut w, &[], &[], false);
    order::minimize_crossings(&mut w, 24, false);
    w
}

#[test]
fn legal_layout_keeps_frames_padded_and_clear() {
    let w = work();
    let mut x = vec![0.0; w.node_count()];
    let f = Fences::legalize(&w, &mut x, 40.0).expect("consistent orders");
    let two = w.real_idx[&2];
    let (lb, rb) = f.x[0];
    assert!((x[two] - 10.0 - 5.0 - lb).abs() < 1e-9, "left side hugs 2");
    assert!((rb - x[two] - 10.0 - 5.0).abs() < 1e-9, "right side hugs 2");
    for id in [1, 3, 4, 5] {
        let v = w.real_idx[&id];
        if w.rank[v] == w.rank[two] {
            let (l, r) = (x[v] - 10.0, x[v] + 10.0);
            assert!(r + 40.0 <= lb + 1e-9 || l >= rb + 40.0 - 1e-9, "{id} clear");
        }
    }
}

#[test]
fn a_node_moves_its_frame_only_as_far_as_its_neighbours_allow() {
    let w = work();
    let mut x = vec![0.0; w.node_count()];
    let mut f = Fences::legalize(&w, &mut x, 40.0).expect("consistent orders");
    let two = w.real_idx[&2];
    let layer = &w.layers[w.rank[two]];
    let (lo, hi) = f.bounds(&w, &x, layer, w.pos[two]);
    assert!(lo <= x[two] && x[two] <= hi);
    let left = layer[..w.pos[two]]
        .iter()
        .filter(|&&v| w.border[v].is_none())
        .map(|&v| x[v] + 10.0)
        .fold(f64::NEG_INFINITY, f64::max);
    if left.is_finite() {
        assert!(lo - 10.0 - 5.0 >= left + 40.0 - 1e-9);
    }
}

#[test]
fn contradicting_orders_still_keep_nodes_apart() {
    // Two sibling clusters, each with a node on two layers; the second
    // layer lists them the other way round, which no frame placement can
    // satisfy: the fallback still keeps every layer's nodes apart.
    let nodes: Vec<NodeId> = (1..=4).collect();
    let cl = |nodes: Vec<NodeId>| Cluster {
        nodes,
        ..Cluster::default()
    };
    let g = Graph {
        node_size: nodes.iter().map(|&n| (n, (20.0, 10.0))).collect(),
        nodes,
        edges: vec![(1, 2), (3, 4)],
        clusters: vec![cl(vec![1, 2]), cl(vec![3, 4])],
        ..Graph::default()
    };
    let mut w = Work::from_input(&g).unwrap();
    super::super::nest::sanitize(&mut w);
    cycle::remove(&mut w);
    layer::assign_pinned(&mut w, &[], &[], false);
    order::minimize_crossings(&mut w, 24, false);
    let l = w.layers.len() - 1;
    w.layers[l].reverse();
    for (i, &v) in w.layers[l].clone().iter().enumerate() {
        w.pos[v] = i;
    }
    let mut x = vec![0.0; w.node_count()];
    assert!(
        Fences::legalize(&w, &mut x, 40.0).is_none(),
        "orders contradict"
    );
    super::super::coord::assign(&mut w, &super::super::LayoutConfig::default());
    for layer in &w.layers {
        let mut real: Vec<usize> = layer
            .iter()
            .copied()
            .filter(|&v| w.border[v].is_none())
            .collect();
        real.sort_by(|&a, &b| w.x[a].total_cmp(&w.x[b]));
        for p in real.windows(2) {
            assert!(w.x[p[1]] - w.x[p[0]] >= 20.0 - 1e-9, "nodes overlap");
        }
    }
}

#[test]
fn a_moved_frame_side_clears_what_it_bounds() {
    // Two sibling clusters side by side in one layer, A{1, 3} and B{2}:
    // moving A's last node moves only A's side facing B, which bounds B's.
    let nodes: Vec<NodeId> = (1..=3).collect();
    let cl = |nodes: Vec<NodeId>| Cluster {
        nodes,
        pad: [5.0; 4],
        ..Cluster::default()
    };
    let g = Graph {
        node_size: nodes.iter().map(|&n| (n, (20.0, 10.0))).collect(),
        nodes,
        clusters: vec![cl(vec![1, 3]), cl(vec![2])],
        ..Graph::default()
    };
    let mut w = Work::from_input(&g).unwrap();
    super::super::nest::sanitize(&mut w);
    cycle::remove(&mut w);
    layer::assign_pinned(&mut w, &[], &[], false);
    order::minimize_crossings(&mut w, 24, false);
    let mut x = vec![0.0; w.node_count()];
    let mut f = Fences::legalize(&w, &mut x, 40.0).expect("legal");
    // A's node next to the two frames' facing sides: moving it moves A's
    // side there alone.
    let layer = w.layers[0].clone();
    let i = (0..layer.len() - 1)
        .find(|&i| {
            matches!(w.border[layer[i]], Some((_, Side::Right)))
                && matches!(w.border[layer[i + 1]], Some((_, Side::Left)))
        })
        .expect("the frames meet");
    let v = match w.border[layer[i]] {
        Some((0, _)) => layer[i - 1],
        _ => layer[i + 2],
    };
    let fresh = |f: &Fences, x: &[f64], k: usize| {
        let mut g = Fences::new(&w, 40.0);
        g.x = f.x.clone();
        (g.own_low(&w, x, k), g.own_high(&w, x, k))
    };
    for k in 0..2 {
        f.own_low(&w, &x, k);
        f.own_high(&w, &x, k);
    }
    for d in [-15.0, 30.0] {
        let old = x[v];
        x[v] += d;
        f.moved(&w, &x, v, old);
        for k in 0..2 {
            let cached = (f.own_low(&w, &x, k), f.own_high(&w, &x, k));
            assert_eq!(cached, fresh(&f, &x, k), "cluster {k} after a move of {d}");
        }
    }
}
