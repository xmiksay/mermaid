//! Sliding a subgraph edge beside another laid out on the same pair of
//! stand-ins (#397).

use std::collections::HashMap;

use super::{NodeId, Pt, Subgraphs};

/// How far past its stand-in's side an edge cut at a frame slides beside
/// another laid out on the same pair.
const SLIDE_MARGIN: f64 = 12.0;

impl Subgraphs<'_> {
    /// Per edge, how far to slide its ends cut at a frame along the border:
    /// two edges laid out on one pair of nodes (one or both to a subgraph)
    /// would draw over each other, so an edge cut at a frame moves past
    /// its stand-ins' sides, both ends the same way so it runs beside the
    /// other rather than across it (#397): toward the side its own route
    /// bows to (`bow`: its label's spot across the flow, if it has one),
    /// else away from the way its stand-ins lean (`pos`, screen space), the
    /// side the other edge's curve does not take; the two directions
    /// between a pair go opposite ways.
    pub(in crate::svg::flowchart) fn slides(
        &self,
        pos: &HashMap<NodeId, Pt>,
        sizes: &[(f64, f64)],
        across: bool,
        bow: impl Fn(usize) -> Option<f64>,
    ) -> Vec<[f64; 2]> {
        let ends: Vec<Option<(NodeId, NodeId)>> =
            self.d.edges.iter().map(|e| self.layout_ends(e)).collect();
        let mut count: HashMap<(NodeId, NodeId), usize> = HashMap::new();
        for &(u, v) in ends.iter().flatten() {
            *count.entry((u.min(v), u.max(v))).or_default() += 1;
        }
        let half = |n: NodeId| {
            let s = sizes.get(n as usize).copied().unwrap_or_default();
            (if across { s.1 } else { s.0 }) / 2.0 + SLIDE_MARGIN
        };
        let cross = |n: NodeId| pos.get(&n).map_or(0.0, |p| if across { p.1 } else { p.0 });
        self.d
            .edges
            .iter()
            .zip(&ends)
            .enumerate()
            .map(|(k, (e, uv))| {
                let Some(&(u, v)) = uv.as_ref() else {
                    return [0.0; 2];
                };
                if count.get(&(u.min(v), u.max(v))).copied().unwrap_or(0) < 2 {
                    return [0.0; 2];
                }
                let lean = cross(v) - cross(u);
                let side = match bow(k).map(|b| b - (cross(u) + cross(v)) / 2.0) {
                    Some(b) if b.abs() > 1.0 => b.signum(),
                    _ if lean.abs() > 1.0 => -lean.signum(),
                    _ if u < v => 1.0,
                    _ => -1.0,
                };
                let frame = |id: &str| !self.ids.contains_key(id);
                [
                    if frame(&e.from) { side * half(u) } else { 0.0 },
                    if frame(&e.to) { side * half(v) } else { 0.0 },
                ]
            })
            .collect()
    }
}
