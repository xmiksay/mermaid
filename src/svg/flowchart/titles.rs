//! Subgraph titles kept clear of edges (#397): a title moves along its
//! frame's top to where no edge crosses it, and where no such place is left
//! the edges are routed round it instead.

use std::collections::HashMap;

use crate::parse::FlowchartDiagram;
use crate::svg::metrics::text_width;

use super::clusters::{Boxes, TITLE_BASE};
use super::route::{EdgePath, Pt};
use super::CHAR_W;

/// Where each frame's title is centred (#397): the middle of its top, as
/// upstream, unless an edge runs through there — then the free stretch of
/// the title's band nearest the middle, so no edge crosses the title. A
/// frame with no such stretch is left out: its edges go round its title.
/// Edge labels the layout placed (`EdgePath::pin`, sized by `label`) block
/// their stretch too.
pub(super) fn title_xs(
    d: &FlowchartDiagram,
    boxes: &Boxes,
    paths: &[Option<EdgePath>],
    label: impl Fn(usize) -> Option<Pt>,
) -> HashMap<String, f64> {
    let blocked = blocked(d, boxes, paths, label);
    d.subgraphs
        .iter()
        .filter_map(|s| {
            let &(x0, _, x1, _) = boxes.get(&s.id)?;
            let half = title_w(s) / 2.0 + TITLE_MARGIN;
            let blocked = blocked.get(&s.id)?;
            let free = |x: f64| {
                x - half >= x0
                    && x + half <= x1
                    && blocked.iter().all(|b| x + half <= b.0 || x - half >= b.1)
            };
            let mid = (x0 + x1) / 2.0;
            let best = std::iter::once(mid)
                .chain(
                    blocked
                        .iter()
                        .flat_map(|b| [b.0 - half - 0.5, b.1 + half + 0.5]),
                )
                .filter(|&x| free(x))
                .min_by(|a, b| (a - mid).abs().total_cmp(&(b - mid).abs()))?;
            Some((s.id.clone(), best))
        })
        .collect()
}

fn title_w(s: &crate::parse::Subgraph) -> f64 {
    let label = if s.label.is_empty() { &s.id } else { &s.label };
    text_width(label, CHAR_W, 13.0)
}

/// Per frame, the stretches of its title band edges and placed edge
/// labels (`EdgePath::pin`, sized by `label`) cross.
fn blocked(
    d: &FlowchartDiagram,
    boxes: &Boxes,
    paths: &[Option<EdgePath>],
    label: impl Fn(usize) -> Option<Pt>,
) -> HashMap<String, Vec<(f64, f64)>> {
    let curves: Vec<Vec<Pt>> = paths.iter().flatten().map(EdgePath::drawn_points).collect();
    let pins: Vec<[f64; 4]> = paths
        .iter()
        .enumerate()
        .filter_map(|(k, p)| {
            let (c, (w, h)) = (p.as_ref()?.pin?, label(k)?);
            Some([c.0 - w / 2.0, c.1 - h / 2.0, c.0 + w / 2.0, c.1 + h / 2.0])
        })
        .collect();
    d.subgraphs
        .iter()
        .filter_map(|s| {
            let &(_, y0, _, _) = boxes.get(&s.id)?;
            let band = (y0 + TITLE_BASE - 15.0, y0 + TITLE_BASE + 4.0);
            let spans = curves
                .iter()
                .flat_map(|c| c.windows(2).filter_map(|w| across(w[0], w[1], band)))
                .chain(
                    pins.iter()
                        .filter(|b| b[1] < band.1 && b[3] > band.0)
                        .map(|b| (b[0], b[2])),
                )
                .collect();
            Some((s.id.clone(), spans))
        })
        .collect()
}

/// Room kept between a title and an edge beside it.
pub(super) const TITLE_MARGIN: f64 = 6.0;

/// The x span of segment `a`–`b` within the band `(top, bottom)`.
fn across(a: Pt, b: Pt, (top, bottom): (f64, f64)) -> Option<(f64, f64)> {
    let (lo, hi) = (a.1.min(b.1), a.1.max(b.1));
    if hi < top || lo > bottom {
        return None;
    }
    let at = |y: f64| {
        if (b.1 - a.1).abs() < 1e-9 {
            a.0
        } else {
            a.0 + (b.0 - a.0) * ((y - a.1) / (b.1 - a.1)).clamp(0.0, 1.0)
        }
    };
    let (p, q) = (at(top.max(lo)), at(bottom.min(hi)));
    let (p, q) = if (b.1 - a.1).abs() < 1e-9 {
        (a.0, b.0)
    } else {
        (p, q)
    };
    Some((p.min(q), p.max(q)))
}

/// Each listed frame's title, centred, as an obstacle box `(id, centre,
/// size)` for the edges to go round.
pub(super) fn title_boxes(
    d: &FlowchartDiagram,
    boxes: &Boxes,
    only: impl Fn(&str) -> bool,
) -> Vec<(String, Pt, Pt)> {
    d.subgraphs
        .iter()
        .filter(|s| only(&s.id))
        .filter_map(|s| {
            let &(x0, y0, x1, _) = boxes.get(&s.id)?;
            let label = if s.label.is_empty() { &s.id } else { &s.label };
            let w = text_width(label, CHAR_W, 13.0) + 2.0 * TITLE_MARGIN;
            let (top, bottom) = (y0 + TITLE_BASE - 15.0, y0 + TITLE_BASE + 4.0);
            Some((
                format!("\0title{}", s.id),
                ((x0 + x1) / 2.0, (top + bottom) / 2.0),
                (w, bottom - top),
            ))
        })
        .collect()
}

/// Extra room inside each listed (stuck) subgraph's frame, by index, on
/// its left (`true`) or right side, for its title to fit between that
/// side and the nearest edge crossing its band — measured from where the
/// edges cross, so the title may sit over the contents in its own band,
/// and from where the frame's sides would be (`sides`). Inner frames are
/// served first, and room one already got on a side counts toward its
/// ancestors' on that side.
pub(super) fn title_room(
    d: &FlowchartDiagram,
    paths: &[Option<EdgePath>],
    label: impl Fn(usize) -> Option<Pt>,
    boxes: &Boxes,
    stuck: &[usize],
    sides: impl Fn(usize) -> Option<(f64, f64)>,
) -> HashMap<usize, (bool, f64)> {
    let blocked = blocked(d, boxes, paths, label);
    let parent = |i: usize| {
        let id = &d.subgraphs[i].id;
        d.subgraphs
            .iter()
            .position(|p| p.child_subgraph_ids.iter().any(|c| c == id))
    };
    let depth = |mut i: usize| {
        let mut k = 0;
        while let Some(p) = parent(i) {
            (i, k) = (p, k + 1);
            if k > d.subgraphs.len() {
                break;
            }
        }
        k
    };
    let mut order: Vec<usize> = stuck.to_vec();
    order.sort_by_key(|&i| std::cmp::Reverse(depth(i)));
    let mut given: HashMap<usize, (bool, f64)> = HashMap::new();
    // Room already given inside each frame, per side.
    let mut inside: HashMap<usize, [f64; 2]> = HashMap::new();
    for i in order {
        let Some(s) = d.subgraphs.get(i) else {
            continue;
        };
        let (Some(spans), Some((x0, x1))) = (blocked.get(&s.id), sides(i)) else {
            continue;
        };
        let need = title_w(s) + 2.0 * TITLE_MARGIN + 4.0;
        let lo = spans.iter().map(|b| b.0).fold(f64::INFINITY, f64::min);
        let hi = spans.iter().map(|b| b.1).fold(f64::NEG_INFINITY, f64::max);
        if !lo.is_finite() {
            continue;
        }
        let had = inside.get(&i).copied().unwrap_or([0.0; 2]);
        let left = (need - (lo - x0) - had[0]).max(0.0);
        let right = (need - (x1 - hi) - had[1]).max(0.0);
        let (side, room) = if left <= right {
            (true, left)
        } else {
            (false, right)
        };
        if room > 0.0 {
            given.insert(i, (side, room));
        }
        let k = usize::from(!side);
        let mut at = parent(i);
        let mut steps = 0;
        while let Some(p) = at {
            inside.entry(p).or_insert([0.0; 2])[k] += room;
            at = parent(p);
            steps += 1;
            if steps > d.subgraphs.len() {
                break;
            }
        }
    }
    given
}
