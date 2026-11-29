//! Putting laid-out blocks into place (#397): each block's inner layout
//! moves into its node, and an edge crossing into a transposed block is
//! stitched on to its node inside.

use super::{Placed, Pt, Tree};
use crate::sugiyama::{EdgeLabel, Graph, Layout, NodeId};

/// Mirror a layout left to right.
pub(super) fn mirror_x(l: &mut Layout) {
    let m = |p: &mut Pt| p.0 = -p.0;
    l.node_pos.values_mut().for_each(m);
    l.edge_points.values_mut().flatten().for_each(m);
    l.edge_polylines.iter_mut().flatten().for_each(m);
    for e in l.edge_labels.iter_mut().flatten() {
        m(&mut e.center);
    }
    for b in l.cluster_box.iter_mut().flatten() {
        *b = [-b[2], b[1], -b[0], b[3]];
    }
}

pub(super) fn swap_axes(l: &mut Layout) {
    let sw = |p: &mut Pt| *p = (p.1, p.0);
    l.node_pos.values_mut().for_each(sw);
    l.edge_points.values_mut().flatten().for_each(sw);
    l.edge_polylines.iter_mut().flatten().for_each(sw);
    for e in l.edge_labels.iter_mut().flatten() {
        sw(&mut e.center);
    }
    for b in l.cluster_box.iter_mut().flatten() {
        *b = [b[1], b[0], b[3], b[2]];
    }
    (l.width, l.height) = (l.height, l.width);
}

/// Put every block's inner layout into place inside its node.
pub(super) fn expand(
    g: &Graph,
    t: &Tree,
    placed: &[Placed],
    pl: &Layout,
    kept: &[usize],
    rest: &[usize],
) -> Layout {
    let ne = g.edges.len();
    let mut out = Layout {
        edge_polylines: vec![Vec::new(); ne],
        edge_labels: vec![None; ne],
        own_route: vec![false; ne],
        cluster_box: vec![None; g.clusters.len()],
        ..Layout::default()
    };
    let mut rects: Vec<[f64; 4]> = Vec::new();
    for (k, &c) in rest.iter().enumerate() {
        out.cluster_box[c] = pl.cluster_box.get(k).copied().flatten();
    }
    for p in placed {
        let Some(c) = pl.node_pos.get(&p.id).map(|&c| p.frame_centre(c)) else {
            continue;
        };
        let rect = [
            c.0 - p.size.0 / 2.0,
            c.1 - p.size.1 / 2.0,
            c.0 + p.size.0 / 2.0,
            c.1 + p.size.1 / 2.0,
        ];
        rects.push(rect);
        out.cluster_box[p.cluster] = Some(rect);
        let o = p.offset(c);
        let mv = |q: Pt| (q.0 + o.0, q.1 + o.1);
        for (&v, &q) in &p.inner.node_pos {
            out.node_pos.insert(v, mv(q));
        }
        let inner_cl = (0..g.clusters.len()).filter(|&k| k != p.cluster && t.within(k, p.cluster));
        for (k, b) in inner_cl.zip(&p.inner.cluster_box) {
            out.cluster_box[k] = b.map(|b| [b[0] + o.0, b[1] + o.1, b[2] + o.0, b[3] + o.1]);
        }
        for (j, &i) in p.edges.iter().enumerate() {
            let (u, v) = g.edges[i];
            out.edge_polylines[i] = p.inner.edge_polylines[j].iter().map(|&q| mv(q)).collect();
            out.edge_labels[i] = p.inner.edge_labels[j].map(|l| EdgeLabel {
                center: mv(l.center),
                ..l
            });
            out.own_route[i] = p.inner.own_route[j];
            if let Some(r) = p.inner.edge_points.get(&(u, v)) {
                out.edge_points
                    .insert((u, v), r.iter().map(|&q| mv(q)).collect());
            }
        }
    }
    for (&v, &q) in &pl.node_pos {
        if !placed.iter().any(|p| p.id == v) {
            out.node_pos.insert(v, q);
        }
    }
    let block_rect = |id: NodeId| {
        let k = placed.iter().position(|p| t.inside(id, p.cluster))?;
        let c = placed[k].frame_centre(*pl.node_pos.get(&placed[k].id)?);
        let s = placed[k].size;
        Some([
            c.0 - s.0 / 2.0,
            c.1 - s.1 / 2.0,
            c.0 + s.0 / 2.0,
            c.1 + s.1 / 2.0,
        ])
    };
    let pos = out.node_pos.clone();
    for (j, &i) in kept.iter().enumerate() {
        let (u, v) = g.edges[i];
        let ends = g.cluster_ends.get(&i).copied().unwrap_or_default();
        let stitch = |mut r: Vec<Pt>| {
            for (id, at_end, end) in [(v, true, ends[1]), (u, false, ends[0])] {
                if let (Some(rect), Some(&m)) = (block_rect(id), pos.get(&id)) {
                    // An edge to the block's own cluster stops at its frame.
                    let own = end.is_some_and(|c| placed.iter().any(|p| p.cluster == c));
                    let size = g.node_size.get(&id).copied().unwrap_or_default();
                    r = stitch_into(r, rect, (!own).then_some((m, size)), at_end);
                }
            }
            r
        };
        let poly = stitch(pl.edge_polylines.get(j).cloned().unwrap_or_default());
        out.own_route[i] = pl.own_route.get(j).copied().unwrap_or(false);
        out.edge_labels[i] = pl.edge_labels.get(j).copied().flatten().and_then(|l| {
            let at = poly.iter().position(|&q| q == l.center)?;
            Some(EdgeLabel { at, ..l })
        });
        out.edge_polylines[i] = poly;
        let key = parent_key(placed, t, (u, v));
        if let Some(r) = pl.edge_points.get(&key) {
            out.edge_points.insert((u, v), stitch(r.clone()));
        }
    }
    let mut lo = (f64::INFINITY, f64::INFINITY);
    let mut hi = (f64::NEG_INFINITY, f64::NEG_INFINITY);
    for (v, &(x, y)) in &out.node_pos {
        let (w, h) = g.node_size.get(v).copied().unwrap_or((0.0, 0.0));
        rects.push([x - w / 2.0, y - h / 2.0, x + w / 2.0, y + h / 2.0]);
    }
    for b in rects.iter().chain(out.cluster_box.iter().flatten()) {
        lo = (lo.0.min(b[0]), lo.1.min(b[1]));
        hi = (hi.0.max(b[2]), hi.1.max(b[3]));
    }
    if lo.0.is_finite() {
        (out.width, out.height) = (hi.0 - lo.0, hi.1 - lo.1);
    }
    out
}

fn parent_key(placed: &[Placed], t: &Tree, (u, v): (NodeId, NodeId)) -> (NodeId, NodeId) {
    let map = |id: NodeId| {
        placed
            .iter()
            .find(|p| t.inside(id, p.cluster))
            .map_or(id, |p| p.id)
    };
    (map(u), map(v))
}

/// A route ending at a block's centre (its last point when `at_end`, else
/// its first) instead runs to where it enters the block, then on to the
/// node `m` (centre and size) inside, if any.
fn stitch_into(mut r: Vec<Pt>, b: [f64; 4], m: Option<(Pt, Pt)>, at_end: bool) -> Vec<Pt> {
    if !at_end {
        r.reverse();
    }
    let inside = |p: Pt| p.0 > b[0] && p.0 < b[2] && p.1 > b[1] && p.1 < b[3];
    let cut = r.windows(2).position(|s| !inside(s[0]) && inside(s[1]));
    let mut out = match cut {
        Some(i) => {
            let (a, c) = (r[i], r[i + 1]);
            let mut keep = r[..=i].to_vec();
            let e = entry(a, c, b);
            match m {
                // Enter right by the node, square to the side, rather than
                // across the block — where that leaves room for a marker.
                Some((c, size)) => {
                    let p = beside(e, c, b);
                    let reach = if p.0 == c.0 {
                        (p.1 - c.1).abs() - size.1 / 2.0
                    } else {
                        (p.0 - c.0).abs() - size.0 / 2.0
                    };
                    if reach >= STITCH_RUN {
                        keep.push(p);
                    }
                }
                None => keep.push(e),
            }
            keep
        }
        None => r[..r.len().saturating_sub(1)].to_vec(),
    };
    out.extend(m.map(|m| m.0));
    if !at_end {
        out.reverse();
    }
    out
}

/// The least run from a block's side to the node an edge enters it for:
/// room to end straight under a marker.
const STITCH_RUN: f64 = 40.0;

/// The point on the side of box `b` that `e` lies on, across from `m`.
fn beside(e: Pt, m: Pt, b: [f64; 4]) -> Pt {
    let d = [
        (e.1 - b[1]).abs(),
        (e.1 - b[3]).abs(),
        (e.0 - b[0]).abs(),
        (e.0 - b[2]).abs(),
    ];
    let side = (0..4).min_by(|&i, &j| d[i].total_cmp(&d[j])).unwrap_or(0);
    match side {
        0 => (m.0, b[1]),
        1 => (m.0, b[3]),
        2 => (b[0], m.1),
        _ => (b[2], m.1),
    }
}

/// Where the segment from `a` (outside) to `c` (inside) crosses the box.
pub(crate) fn entry(a: Pt, c: Pt, b: [f64; 4]) -> Pt {
    let (dx, dy) = (c.0 - a.0, c.1 - a.1);
    let mut t: f64 = 0.0;
    for (d, p, lo, hi) in [(dx, a.0, b[0], b[2]), (dy, a.1, b[1], b[3])] {
        if d.abs() > 1e-12 {
            let edge = if d > 0.0 { lo } else { hi };
            t = t.max((edge - p) / d);
        }
    }
    let t = t.clamp(0.0, 1.0);
    (a.0 + dx * t, a.1 + dy * t)
}
