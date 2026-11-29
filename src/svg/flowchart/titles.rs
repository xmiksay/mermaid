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
            let &(x0, y0, x1, _) = boxes.get(&s.id)?;
            let label = if s.label.is_empty() { &s.id } else { &s.label };
            let half = text_width(label, CHAR_W, 13.0) / 2.0 + TITLE_MARGIN;
            let band = (y0 + TITLE_BASE - 15.0, y0 + TITLE_BASE + 4.0);
            let blocked: Vec<(f64, f64)> = curves
                .iter()
                .flat_map(|c| c.windows(2).filter_map(|w| across(w[0], w[1], band)))
                .chain(
                    pins.iter()
                        .filter(|b| b[1] < band.1 && b[3] > band.0)
                        .map(|b| (b[0], b[2])),
                )
                .collect();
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

/// Room to leave on the left inside each listed subgraph's frame (by index)
/// for its title to sit beside the edges entering its contents.
pub(super) fn title_room(d: &FlowchartDiagram, stuck: &[usize]) -> HashMap<usize, f64> {
    stuck
        .iter()
        .filter_map(|&i| {
            let s = d.subgraphs.get(i)?;
            let label = if s.label.is_empty() { &s.id } else { &s.label };
            Some((i, text_width(label, CHAR_W, 13.0) + 2.0 * TITLE_MARGIN))
        })
        .collect()
}
