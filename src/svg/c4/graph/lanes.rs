//! Shaping a laid-out edge into a route: straight through every layer band,
//! straight through every frame edge, bending only in the free corridor of
//! each gap.
//!
//! A cluster no relation crosses is laid out on its own (`sugiyama`
//! blocks), in its own layers, then placed as one node: each edge only ever
//! sees the layers of its own layout (its *context*).

use std::collections::HashMap;

use crate::sugiyama::{laid_apart, Graph, Layout, NodeId};

use super::super::outline::Span;
use super::Pt;

/// How far a route runs straight past a frame edge before it may turn, so
/// it never slides along the frame's border.
pub(super) const EXIT_STUB: f64 = 12.0;
/// Out of a band, a route runs on straight a little before it bends: a
/// share of the gap, at most this much.
const DEPART_SHARE: f64 = 0.25;
const DEPART_MAX: f64 = 20.0;

/// What one context lays out: its items (shapes, and blocks placed as one
/// node) and its frames.
#[derive(Default)]
pub(super) struct Context {
    pub items: Vec<(Pt, Pt)>,
    pub frames: Vec<Span>,
}

#[derive(Default)]
pub(super) struct Lanes {
    pub contexts: HashMap<Option<usize>, Context>,
    /// Per cluster: laid out on its own, and its parent.
    apart: Vec<bool>,
    parent: Vec<Option<usize>>,
    /// The cluster holding each node directly.
    node_in: HashMap<NodeId, usize>,
    /// Every layer's lower edge, dummy-only layers included, sorted.
    floors: Vec<f64>,
}

impl Lanes {
    /// Every context's items and frames, as `layout` placed `g` (`sizes`
    /// per node, a point where none is given).
    pub fn new(g: &Graph, layout: &Layout, sizes: &[Pt]) -> Self {
        let mut lanes = Lanes {
            apart: laid_apart(g),
            parent: g.clusters.iter().map(|c| c.parent).collect(),
            node_in: g
                .clusters
                .iter()
                .enumerate()
                .flat_map(|(c, cl)| cl.nodes.iter().map(move |&v| (v, c)))
                .collect(),
            ..Lanes::default()
        };
        for &v in &g.nodes {
            let size = sizes.get(v as usize).copied().unwrap_or((1.0, 1.0));
            let at = layout.node_pos.get(&v).copied().unwrap_or_default();
            let ctx = lanes.ctx(v);
            lanes
                .contexts
                .entry(ctx)
                .or_default()
                .items
                .push((at, size));
        }
        for (c, cl) in g.clusters.iter().enumerate() {
            let Some(b) = layout.cluster_box.get(c).copied().flatten() else {
                continue;
            };
            let ctx = lanes.apart_from(cl.parent);
            let apart = lanes.apart.get(c).copied().unwrap_or(false);
            let context = lanes.contexts.entry(ctx).or_default();
            if apart {
                let at = ((b[0] + b[2]) / 2.0, (b[1] + b[3]) / 2.0);
                context.items.push((at, (b[2] - b[0], b[3] - b[1])));
            } else {
                context.frames.push(Span::new(b[0], b[1], b[2], b[3]));
            }
        }
        let mut floors: Vec<f64> = lanes
            .contexts
            .values()
            .flat_map(|c| c.items.iter().map(|&(p, s)| p.1 + s.1 / 2.0))
            .chain(layout.edge_polylines.iter().flat_map(|p| {
                p.iter()
                    .skip(1)
                    .take(p.len().saturating_sub(2))
                    .map(|q| q.1)
            }))
            .collect();
        floors.sort_by(f64::total_cmp);
        floors.dedup_by(|a, b| (*a - *b).abs() < 0.5);
        lanes.floors = floors;
        lanes
    }

    /// The innermost cluster laid out on its own from `c` outwards.
    fn apart_from(&self, mut c: Option<usize>) -> Option<usize> {
        // Parents are sanitised by the layout; bound the walk all the same.
        for _ in 0..=self.parent.len() {
            let k = c?;
            if self.apart.get(k).copied().unwrap_or(false) {
                return Some(k);
            }
            c = self.parent.get(k).copied().flatten();
        }
        None
    }

    /// The context node `v` is laid out in (an edge's, from either end).
    pub fn ctx(&self, v: NodeId) -> Option<usize> {
        self.apart_from(self.node_in.get(&v).copied())
    }

    /// The layer band at `y` in `ctx`, `(top, bottom)`: every item centred
    /// there (a dummy sits on its layer's centre line).
    fn band(&self, ctx: Option<usize>, y: f64) -> Option<(f64, f64)> {
        let c = self.contexts.get(&ctx)?;
        c.items
            .iter()
            .filter(|(p, _)| (p.1 - y).abs() < 0.5)
            .map(|&(p, s)| (p.1 - s.1 / 2.0, p.1 + s.1 / 2.0))
            .reduce(|a, b| (a.0.min(b.0), a.1.max(b.1)))
    }

    /// Edge polyline `pts` (node centres and dummies, one per layer) as a
    /// route: it leaves its first node's whole band, passes every dummy's
    /// band straight along the flow, and bends from one column to the next
    /// in the gap between — past every frame edge in that gap first, so it
    /// crosses frames square-on and never cuts a frame's corner. Band
    /// edges and bend ends are doubled: a uniform B-spline passes a single
    /// control point at `(prev + 4p + next)/6`, and a doubled one pulls it
    /// to within a few pixels of the point, so each bend is an S between
    /// two straight runs (`tracks::retrack` later lays long shallow ones
    /// along tracks).
    pub fn shape(&self, ctx: Option<usize>, pts: &[Pt]) -> Vec<Pt> {
        let n = pts.len();
        if n < 2 {
            return pts.to_vec();
        }
        // A dummy on a layer holding no shape (its band is empty) need not
        // sit past both its neighbours' columns: between them the route
        // runs on without stepping out and back.
        let mut pts = pts.to_vec();
        for k in 1..n - 1 {
            if self.band(ctx, pts[k].1).is_none() {
                let (a, b) = (pts[k - 1].0, pts[k + 1].0);
                pts[k].0 = pts[k].0.clamp(a.min(b), a.max(b));
            }
        }
        let pts = pts.as_slice();
        let frames: &[Span] = self.contexts.get(&ctx).map_or(&[], |c| &c.frames);
        let mut out: Vec<Pt> = Vec::with_capacity(n * 8);
        let mut last = pts[0].1;
        for (k, &p) in pts.iter().enumerate() {
            let prev = k.checked_sub(1).and_then(|j| pts.get(j));
            let next = pts.get(k + 1);
            let band = self.band(ctx, p.1);
            let at: Vec<Pt> = match (prev, next, band) {
                (None, Some(q), Some(b)) => vec![p, (p.0, edge(b, q.1 >= p.1))],
                (Some(q), None, Some(b)) => vec![(p.0, edge(b, q.1 > p.1)), p],
                (Some(a), Some(z), Some(b)) => {
                    let down = z.1 >= a.1;
                    let (i, o) = (edge(b, !down), edge(b, down));
                    vec![(p.0, i), (p.0, i), (p.0, o), (p.0, o)]
                }
                _ => vec![p],
            };
            last = at.last().map_or(last, |q| q.1);
            out.extend(at);
            let Some(&q) = next else { continue };
            let to = self.band(ctx, q.1).map_or(q.1, |b| edge(b, q.1 < p.1));
            if (q.0 - p.0).abs() < 0.5 {
                continue;
            }
            let (ys, ye) = corridor(frames, (p.0, last), (q.0, to));
            out.extend([(p.0, ys), (p.0, ys), (q.0, ye), (q.0, ye)]);
        }
        out
    }

    /// The gap a bend at depth `y` lies in, known by the layer just above
    /// it.
    pub fn gap_of(&self, y: f64) -> i64 {
        let k = self.floors.partition_point(|&f| f <= y + 0.5);
        k as i64
    }
}

/// A band's bottom (`low`) or top edge.
fn edge((top, bottom): (f64, f64), low: bool) -> f64 {
    if low {
        bottom
    } else {
        top
    }
}

/// Where a route bending from column `a.0` (leaving depth `a.1`) to column
/// `b.0` (arriving at depth `b.1`) turns: a little past where it leaves,
/// and past every frame edge in between that the bend would pass over.
fn corridor(frames: &[Span], a: Pt, b: Pt) -> (f64, f64) {
    // Worked out going down; going up is the same mirrored.
    let s = if b.1 >= a.1 { 1.0 } else { -1.0 };
    let (from, to) = (a.1 * s, b.1 * s);
    let room = ((to - from) * DEPART_SHARE).clamp(0.0, DEPART_MAX);
    let (mut ys, mut ye) = (from + room, to - room);
    let (lo, hi) = (a.0.min(b.0), a.0.max(b.0));
    let (mut leave, mut reach) = (f64::NEG_INFINITY, f64::INFINITY);
    for f in frames.iter().filter(|f| f.x1 > lo && f.x0 < hi) {
        let (top, bottom) = if s > 0.0 {
            (f.y0, f.y1)
        } else {
            (-f.y1, -f.y0)
        };
        if bottom > from - 0.5 && bottom < to {
            leave = leave.max(bottom);
        }
        if top > from && top < to + 0.5 {
            reach = reach.min(top);
        }
    }
    ys = ys.max(leave + EXIT_STUB);
    ye = ye.min(reach - EXIT_STUB);
    if ys > ye {
        // No room for both stubs: bend half-way between the edges.
        let mid = (leave.max(from) + reach.min(to)) / 2.0;
        (ys, ye) = (mid, mid);
    }
    (ys * s, ye * s)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lanes(items: Vec<(Pt, Pt)>, frames: Vec<Span>) -> Lanes {
        let mut l = Lanes::default();
        l.contexts.insert(None, Context { items, frames });
        l
    }

    #[test]
    fn a_route_passes_bands_straight_and_bends_in_the_gaps() {
        // Shapes on layers y=0 (h 40) and y=200 (h 60); a dummy at (50, 100)
        // on a layer of its own holding a 40-tall shape elsewhere.
        let l = lanes(
            vec![
                ((0.0, 0.0), (40.0, 40.0)),
                ((300.0, 100.0), (40.0, 40.0)),
                ((0.0, 200.0), (40.0, 60.0)),
            ],
            vec![],
        );
        let out = l.shape(None, &[(0.0, 0.0), (50.0, 100.0), (0.0, 200.0)]);
        assert_eq!(out.first(), Some(&(0.0, 0.0)));
        assert_eq!(out.last(), Some(&(0.0, 200.0)));
        assert_eq!(out[1], (0.0, 20.0), "leaves its band first");
        // The dummy's band 80..120, doubled at its edges.
        let at: Vec<Pt> = out.iter().copied().filter(|p| p.0 == 50.0).collect();
        assert!(at.contains(&(50.0, 80.0)) && at.contains(&(50.0, 120.0)));
        assert_eq!(out[out.len() - 2], (0.0, 170.0), "enters its band straight");
        // Every bend lies in a gap, never in a band.
        for w in out.windows(2).filter(|w| w[0].0 != w[1].0) {
            for y in [w[0].1, w[1].1] {
                assert!((20.0..=80.0).contains(&y) || (120.0..=170.0).contains(&y));
            }
        }
    }

    #[test]
    fn a_bend_waits_until_past_the_frames_it_would_cross() {
        // A frame ends at y=60 under the start; another starts at y=150.
        let frames = vec![
            Span::new(-50.0, -40.0, 50.0, 60.0),
            Span::new(150.0, 150.0, 400.0, 300.0),
        ];
        let (ys, ye) = corridor(&frames, (0.0, 20.0), (200.0, 180.0));
        assert_eq!((ys, ye), (60.0 + EXIT_STUB, 150.0 - EXIT_STUB));
        // Going up, mirrored.
        let (ys, ye) = corridor(&frames, (200.0, 180.0), (0.0, 20.0));
        assert_eq!((ys, ye), (150.0 - EXIT_STUB, 60.0 + EXIT_STUB));
        // A frame off to the side is no obstacle.
        let (ys, ye) = corridor(&frames, (-200.0, 20.0), (-100.0, 180.0));
        assert_eq!((ys, ye), (40.0, 160.0));
    }
}
