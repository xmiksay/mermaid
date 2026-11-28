//! Class, state, ER and requirement edges through nodes (#404): those
//! renderers have no detour engine, so the layout has to keep each edge's
//! dummies a node gap off the nodes in their rank. Over every fixture and
//! gallery sample of those kinds no edge runs through more nodes it does not
//! end on than master did (`baseline-through.txt`), and none at all where
//! master ran through none.

use mermaid_svg::render;

use crate::edge_canvas::baseline;
use crate::edge_ends::graph_sources;
use crate::svg_read::{drawn, node_at, nodes, Pt};

/// Edge–node pairs where the edge's curve runs more than 2px inside a node
/// it does not end on.
pub(crate) fn through(svg: &str) -> usize {
    let ns = nodes(svg);
    let inside = |b: (f64, f64, f64, f64), p: Pt| {
        p.0 > b.0 + 2.0 && p.0 < b.2 - 2.0 && p.1 > b.1 + 2.0 && p.1 < b.3 - 2.0
    };
    drawn(svg)
        .iter()
        .map(|e| {
            let ends = [node_at(&ns, e.raw[0]), node_at(&ns, e.raw[e.raw.len() - 1])];
            (0..ns.len())
                .filter(|k| !ends.contains(&Some(*k)))
                .filter(|&k| e.curve.iter().any(|&p| inside(ns[k].b, p)))
                .count()
        })
        .sum()
}

#[test]
fn non_flowchart_edges_keep_off_nodes() {
    let current: Vec<(String, String)> = graph_sources(&["state", "class", "er", "requirement"])
        .into_iter()
        .map(|(name, src)| {
            let svg = render(&src).unwrap_or_else(|e| panic!("{name}: {e}"));
            (name, through(&svg).to_string())
        })
        .collect();
    let base = baseline("baseline-through.txt", &current);
    let mut bad = Vec::new();
    for (name, now) in &current {
        let was: usize = base.get(name).map_or(0, |w| w.parse().unwrap_or(0));
        let n: usize = now.parse().unwrap_or(0);
        if n > was {
            bad.push(format!("{name}: through {n} (was {was})"));
        }
    }
    assert!(bad.is_empty(), "edges through nodes:\n{}", bad.join("\n"));
}
