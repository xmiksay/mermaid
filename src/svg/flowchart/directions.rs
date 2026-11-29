//! Per-subgraph local-`direction` transposition: nesting-depth ordering plus
//! the transpose-in-place pass itself.

use std::collections::{HashMap, HashSet};

use crate::parse::{FlowDirection, FlowchartDiagram, Subgraph};

use super::nodes::collect_node_ids;

fn is_horizontal(d: FlowDirection) -> bool {
    matches!(d, FlowDirection::LeftRight | FlowDirection::RightLeft)
}

/// Nesting depth of each subgraph (root clusters = 0, each level of
/// `child_subgraph_ids` nesting adds one), used to list [`local_axes`]
/// innermost-first.
pub(super) fn subgraph_depths(
    d: &FlowchartDiagram,
    sub_idx_by_id: &HashMap<&str, usize>,
) -> Vec<usize> {
    let mut depths = vec![0usize; d.subgraphs.len()];
    let mut is_child = vec![false; d.subgraphs.len()];
    for sub in &d.subgraphs {
        for child_id in &sub.child_subgraph_ids {
            if let Some(&ci) = sub_idx_by_id.get(child_id.as_str()) {
                is_child[ci] = true;
            }
        }
    }
    fn assign(
        i: usize,
        depth: usize,
        subs: &[Subgraph],
        sub_idx_by_id: &HashMap<&str, usize>,
        depths: &mut [usize],
    ) {
        depths[i] = depths[i].max(depth);
        for child_id in &subs[i].child_subgraph_ids {
            if let Some(&ci) = sub_idx_by_id.get(child_id.as_str()) {
                assign(ci, depth + 1, subs, sub_idx_by_id, depths);
            }
        }
    }
    for (i, &child) in is_child.iter().enumerate() {
        if !child {
            assign(i, 0, &d.subgraphs, sub_idx_by_id, &mut depths);
        }
    }
    depths
}

/// Every subgraph with its own `direction`, innermost first: its recursive
/// member ids and whether its flow runs horizontally.
pub(super) fn local_axes(d: &FlowchartDiagram) -> Vec<(HashSet<&str>, bool)> {
    let sub_idx_by_id: HashMap<&str, usize> = d
        .subgraphs
        .iter()
        .enumerate()
        .map(|(i, s)| (s.id.as_str(), i))
        .collect();
    let depths = subgraph_depths(d, &sub_idx_by_id);
    let mut order: Vec<usize> = (0..d.subgraphs.len()).collect();
    order.sort_by(|&a, &b| depths[b].cmp(&depths[a]));
    order
        .into_iter()
        .filter_map(|i| {
            let sub = &d.subgraphs[i];
            let local = sub.direction?;
            let mut ids: Vec<&str> = Vec::new();
            collect_node_ids(sub, &d.subgraphs, &sub_idx_by_id, &mut ids);
            Some((ids.into_iter().collect(), is_horizontal(local)))
        })
        .collect()
}

/// Whether the edge `from → to` flows horizontally: the `direction` of the
/// innermost subgraph holding both ends, else the diagram's.
pub(super) fn edge_horizontal(
    axes: &[(HashSet<&str>, bool)],
    global_dir: FlowDirection,
    from: &str,
    to: &str,
) -> bool {
    axes.iter()
        .find(|(ids, _)| ids.contains(from) && ids.contains(to))
        .map_or(is_horizontal(global_dir), |&(_, h)| h)
}
