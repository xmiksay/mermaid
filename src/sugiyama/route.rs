//! Edge routing: stitch dummy positions back into a waypoint polyline per
//! original edge, applying any reversal recorded during cycle removal.

use std::collections::HashMap;

use super::labels::{loop_routes, LOOP_LABEL_AT};
use super::work::{NodeKind, Work};
use super::{EdgeLabel, Layout, NodeId};

pub(crate) fn build(w: &Work) -> Layout {
    let mut node_pos: HashMap<NodeId, (f64, f64)> = HashMap::new();
    let mut min_x = f64::INFINITY;
    let mut min_y = f64::INFINITY;
    let mut max_x = f64::NEG_INFINITY;
    let mut max_y = f64::NEG_INFINITY;

    for (i, k) in w.kinds.iter().enumerate() {
        let real = match k {
            NodeKind::Real(id) => Some(*id),
            NodeKind::Dummy if w.label_of[i].is_some() => None,
            NodeKind::Dummy => continue,
        };
        if let Some(id) = real {
            // A node widened for labelled loops sits at the left of its room.
            let own_w = w.loops.get(&i).map_or(w.w[i], |l| l.0 .0);
            node_pos.insert(id, (w.x[i] - (w.w[i] - own_w) / 2.0, w.y[i]));
        }
        let (hw, hh) = (w.w[i] / 2.0, w.h[i] / 2.0);
        min_x = min_x.min(w.x[i] - hw);
        max_x = max_x.max(w.x[i] + hw);
        min_y = min_y.min(w.y[i] - hh);
        max_y = max_y.max(w.y[i] + hh);
    }

    // Group internal edges by their original-edge index.
    let mut by_original: HashMap<usize, Vec<(usize, usize)>> = HashMap::new();
    for e in &w.edges {
        if w.self_loop[e.original] {
            continue;
        }
        by_original
            .entry(e.original)
            .or_default()
            .push((e.src, e.dst));
    }

    let mut edge_points: HashMap<(NodeId, NodeId), Vec<(f64, f64)>> = HashMap::new();
    let mut edge_polylines: Vec<Vec<(f64, f64)>> = vec![Vec::new(); w.original_edges.len()];
    let mut edge_labels: Vec<Option<EdgeLabel>> = vec![None; w.original_edges.len()];
    for (&n, _) in w.loops.iter() {
        let NodeKind::Real(id) = w.kinds[n] else {
            continue;
        };
        let Some(&c) = node_pos.get(&id) else {
            continue;
        };
        for (i, pts) in loop_routes(w, n, c) {
            let center = pts[LOOP_LABEL_AT];
            edge_labels[i] = Some(EdgeLabel {
                at: LOOP_LABEL_AT,
                center,
            });
            edge_polylines[i] = pts;
        }
    }
    for (orig_idx, &(orig_u, orig_v)) in w.original_edges.iter().enumerate() {
        if w.self_loop[orig_idx] {
            if edge_labels[orig_idx].is_some() {
                continue;
            }
            if let Some(&(cx, cy)) = node_pos.get(&orig_u) {
                let real_i = w.real_idx[&orig_u];
                let own_h = w.loops.get(&real_i).map_or(w.h[real_i], |l| l.0 .1);
                let h = own_h / 2.0;
                let waypoints = vec![
                    (cx, cy - h),
                    (cx + 40.0, cy - h - 40.0),
                    (cx + 40.0, cy - h - 10.0),
                    (cx, cy - h),
                ];
                edge_points.insert((orig_u, orig_v), waypoints);
            }
            continue;
        }

        let Some(segments) = by_original.get(&orig_idx) else {
            continue;
        };
        if segments.is_empty() {
            continue;
        }

        let mut sorted = segments.clone();
        sorted.sort_by_key(|&(s, _)| w.rank[s]);

        let mut chain: Vec<usize> = Vec::with_capacity(sorted.len() + 1);
        chain.push(sorted[0].0);
        for (_, d) in &sorted {
            chain.push(*d);
        }

        let mut waypoints: Vec<(f64, f64)> = Vec::with_capacity(chain.len() + 2);
        let mut at = None;
        for &n in &chain {
            // A real node's own centre: one widened for labelled loops sits
            // left of its footprint's centre.
            let (x, y) = match w.kinds[n] {
                NodeKind::Real(id) => node_pos.get(&id).copied().unwrap_or((w.x[n], w.y[n])),
                NodeKind::Dummy => (w.x[n], w.y[n]),
            };
            if w.label_of[n] == Some(orig_idx) {
                // A basis curve passes through a waypoint only between two
                // symmetric neighbours: these run it straight across the
                // label row, through the label's centre.
                let h = w.h[n] / 2.0;
                waypoints.extend([(x, y - h), (x, y), (x, y + h)]);
                at = Some(waypoints.len() - 2);
            } else {
                waypoints.push((x, y));
            }
        }
        if w.reversed[orig_idx] {
            waypoints.reverse();
            at = at.map(|k| waypoints.len() - 1 - k);
        }
        edge_polylines[orig_idx] = waypoints.clone();
        if let Some(at) = at {
            edge_labels[orig_idx] = Some(EdgeLabel {
                at,
                center: waypoints[at],
            });
            continue;
        }
        edge_points.insert((orig_u, orig_v), waypoints);
    }

    let own_route: Vec<bool> = edge_labels.iter().map(Option::is_some).collect();
    bow_opposite_pairs(&mut edge_points);
    let cluster_box = super::nest::boxes(w);
    for b in cluster_box.iter().flatten() {
        min_x = min_x.min(b[0]);
        min_y = min_y.min(b[1]);
        max_x = max_x.max(b[2]);
        max_y = max_y.max(b[3]);
    }

    let width = if min_x.is_finite() {
        max_x - min_x
    } else {
        0.0
    };
    let height = if min_y.is_finite() {
        max_y - min_y
    } else {
        0.0
    };

    Layout {
        node_pos,
        edge_points,
        edge_polylines,
        edge_labels,
        own_route,
        cluster_box,
        width,
        height,
    }
}

/// Sideways offset (layout units) applied to each curve of an opposite pair.
const BOW: f64 = 12.0;

/// When both `(u, v)` and `(v, u)` are routed, a single reversed polyline
/// serves both directions, so the two curves — and their labels — collapse onto
/// one segment. Bow each away from the shared axis on opposite sides so both
/// stay visible with their own arrowhead and label. The perpendicular is taken
/// from each edge's own direction, so `(u, v)` and `(v, u)` bow apart.
fn bow_opposite_pairs(edge_points: &mut HashMap<(NodeId, NodeId), Vec<(f64, f64)>>) {
    let keys: Vec<(NodeId, NodeId)> = edge_points.keys().copied().collect();
    for (u, v) in keys {
        if u == v || !edge_points.contains_key(&(v, u)) {
            continue;
        }
        let pts = &edge_points[&(u, v)];
        if pts.len() < 2 {
            continue;
        }
        let (x0, y0) = pts[0];
        let (x1, y1) = *pts.last().unwrap();
        let (dx, dy) = (x1 - x0, y1 - y0);
        let len = (dx * dx + dy * dy).sqrt();
        if len < 1e-6 {
            continue;
        }
        let (px, py) = (-dy / len * BOW, dx / len * BOW);
        let bowed: Vec<(f64, f64)> = if pts.len() == 2 {
            // Keep the endpoints on the node centers; bow only the midpoint so
            // each curve leaves its node at an angle and the arrowheads part.
            let mid = ((x0 + x1) / 2.0 + px, (y0 + y1) / 2.0 + py);
            vec![(x0, y0), mid, (x1, y1)]
        } else {
            let n = pts.len();
            pts.iter()
                .enumerate()
                .map(|(i, &(x, y))| {
                    if i == 0 || i == n - 1 {
                        (x, y)
                    } else {
                        (x + px, y + py)
                    }
                })
                .collect()
        };
        edge_points.insert((u, v), bowed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sugiyama::{cycle, layer, order, Graph, LayoutConfig};

    fn build_layout(nodes: &[NodeId], edges: &[(NodeId, NodeId)]) -> Layout {
        let node_size = nodes.iter().map(|&n| (n, (40.0, 20.0))).collect();
        let g = Graph {
            nodes: nodes.to_vec(),
            edges: edges.to_vec(),
            node_size,
            ..Graph::default()
        };
        let mut w = Work::from_input(&g).unwrap();
        cycle::remove(&mut w);
        layer::assign_pinned(&mut w, &[], &[], false);
        order::minimize_crossings(&mut w, 24, false);
        super::super::coord::assign(&mut w, &LayoutConfig::default());
        build(&w)
    }

    // The invariant every downstream renderer clips against: a routed edge
    // always carries at least its two endpoints.
    #[test]
    fn every_edge_polyline_has_at_least_two_points() {
        let l = build_layout(&[1, 2, 3, 4, 5], &[(1, 2), (2, 3), (3, 4), (4, 5), (1, 5)]);
        assert_eq!(l.edge_points.len(), 5);
        for (edge, pts) in &l.edge_points {
            assert!(pts.len() >= 2, "edge {edge:?} routed with < 2 points");
        }
    }

    #[test]
    fn endpoints_sit_at_node_centers() {
        let l = build_layout(&[1, 2], &[(1, 2)]);
        let pts = &l.edge_points[&(1, 2)];
        assert_eq!(*pts.first().unwrap(), l.node_pos[&1]);
        assert_eq!(*pts.last().unwrap(), l.node_pos[&2]);
    }

    #[test]
    fn reversed_edge_keeps_user_direction() {
        // 3 -> 1 is a back-edge; the polyline still runs 3's center -> 1's center.
        let l = build_layout(&[1, 2, 3], &[(1, 2), (2, 3), (3, 1)]);
        let pts = &l.edge_points[&(3, 1)];
        assert!(pts.len() >= 2);
        assert_eq!(*pts.first().unwrap(), l.node_pos[&3]);
        assert_eq!(*pts.last().unwrap(), l.node_pos[&1]);
    }

    #[test]
    fn self_loop_routes_a_closed_four_point_loop() {
        let l = build_layout(&[1, 2], &[(1, 1), (1, 2)]);
        let loop_pts = l.edge_points.get(&(1, 1)).expect("self-loop routed");
        assert_eq!(loop_pts.len(), 4);
        // A self-loop starts and ends on the same node boundary point.
        assert_eq!(loop_pts.first(), loop_pts.last());
        assert!(loop_pts.len() >= 2);
    }

    #[test]
    fn opposite_edges_bow_onto_separate_paths() {
        // 1 -> 2 and 2 -> 1 would otherwise share one reversed polyline; each
        // must gain a bowed midpoint offset to opposite sides.
        let l = build_layout(&[1, 2], &[(1, 2), (2, 1)]);
        let a = &l.edge_points[&(1, 2)];
        let b = &l.edge_points[&(2, 1)];
        assert!(a.len() >= 3 && b.len() >= 3, "opposite edges not bowed");
        // Endpoints stay on the node centers; only the interior bows.
        assert_eq!(a.first(), Some(&l.node_pos[&1]));
        assert_eq!(a.last(), Some(&l.node_pos[&2]));
        // The bowed midpoints sit on opposite sides of the shared axis.
        assert_ne!(a[1], b[1]);
    }

    #[test]
    fn isolated_node_has_no_edges_but_is_positioned() {
        let l = build_layout(&[1], &[]);
        assert!(l.node_pos.contains_key(&1));
        assert!(l.edge_points.is_empty());
    }
}
