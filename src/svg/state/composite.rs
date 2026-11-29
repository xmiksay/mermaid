//! Composite-cluster layout for state diagrams: frame boxes around the
//! members of a `state X { … }` block, transition-endpoint clipping to those
//! boxes, and the attached state notes.

use std::collections::HashMap;

use crate::parse::{NotePosition, State, StateDiagram, StateKind, StateNote};
use crate::sugiyama::NodeId;

use crate::svg::builder::SvgBuilder;
use crate::svg::theme::Theme;

pub(super) const FRAME_PAD: f64 = 14.0;
pub(super) const FRAME_HEADER: f64 = 18.0;
/// Height of the filled title band drawn at the top of a composite frame.
const TITLE_BAND: f64 = 24.0;
/// Vertical gap between two stacked parallel regions inside a composite.
pub(super) const REGION_GAP: f64 = 24.0;

/// Clip target for one end of a transition: the shape boundary a connector
/// stops at. `kind` is `None` for a composite cluster box (clipped as a rect).
pub(super) struct StateEndClip {
    pub(super) center: (f64, f64),
    pub(super) size: (f64, f64),
    pub(super) kind: Option<StateKind>,
}

/// Resolve a transition endpoint id to its clip target — a laid-out state's
/// boundary, or the bounding box of the composite it names.
pub(super) fn endpoint_clip(
    id: &str,
    id_to_u32: &HashMap<String, NodeId>,
    states: &[State],
    sizes: &[(f64, f64)],
    pos: &HashMap<NodeId, (f64, f64)>,
    boxes: &HashMap<String, (f64, f64, f64, f64)>,
) -> Option<StateEndClip> {
    if let Some(&u) = id_to_u32.get(id) {
        if let Some(&center) = pos.get(&u) {
            return Some(StateEndClip {
                center,
                size: sizes[u as usize],
                kind: Some(states[u as usize].kind),
            });
        }
    }
    let &(x0, y0, x1, y1) = boxes.get(id)?;
    Some(StateEndClip {
        center: ((x0 + x1) / 2.0, (y0 + y1) / 2.0),
        size: (x1 - x0, y1 - y0),
        kind: None,
    })
}

/// A dashed divider between two stacked parallel regions: across the frame
/// (`true`) or down it, at a coordinate, within the gap `lo..hi` between
/// the two regions.
pub(super) type Divider = (bool, f64, f64, f64);

/// Move each divider within its gap off every label box (`[x0, y0, x1,
/// y1]`) on its line, the nearest place first; where none is free it
/// stays.
pub(super) fn clear_dividers(
    dividers: &mut HashMap<String, Vec<Divider>>,
    frames: &HashMap<String, (f64, f64, f64, f64)>,
    labels: &[[f64; 4]],
) {
    for (id, divs) in dividers.iter_mut() {
        let Some(&f) = frames.get(id) else {
            continue;
        };
        for (across, at, lo, hi) in divs.iter_mut() {
            // Each label's span along the divider's coordinate, where it
            // lies across the divider's line.
            let spans: Vec<(f64, f64)> = labels
                .iter()
                .filter(|b| {
                    if *across {
                        b[0] < f.2 && b[2] > f.0
                    } else {
                        b[1] < f.3 && b[3] > f.1
                    }
                })
                .map(|b| {
                    if *across {
                        (b[1] - 2.0, b[3] + 2.0)
                    } else {
                        (b[0] - 2.0, b[2] + 2.0)
                    }
                })
                .collect();
            let free = |y: f64| y > *lo && y < *hi && spans.iter().all(|s| y <= s.0 || y >= s.1);
            if free(*at) {
                continue;
            }
            let mid = *at;
            if let Some(y) = spans
                .iter()
                .flat_map(|s| [s.0, s.1])
                .chain([*lo + 1.0, *hi - 1.0])
                .filter(|&y| free(y))
                .min_by(|a, b| (a - mid).abs().total_cmp(&(b - mid).abs()))
            {
                *at = y;
            }
        }
    }
}

pub(super) fn draw_composites(
    svg: &mut SvgBuilder,
    d: &StateDiagram,
    boxes: &HashMap<String, (f64, f64, f64, f64)>,
    dividers: &HashMap<String, Vec<Divider>>,
    theme: &Theme,
) {
    let fg = &theme.fg;
    let border = &theme.flow_node_stroke;
    let band = &theme.flow_node_fill;
    for comp in &d.composites {
        let Some(&(x0, y0, x1, y1)) = boxes.get(&comp.id) else {
            continue;
        };
        // Solid purple-bordered rounded frame with a filled lavender title band
        // and a divider under the title, matching upstream's composite styling.
        svg.rect(
            x0,
            y0,
            x1 - x0,
            y1 - y0,
            &format!("fill=\"none\" stroke=\"{border}\" stroke-width=\"1\" rx=\"5\""),
        );
        svg.rect(
            x0,
            y0,
            x1 - x0,
            TITLE_BAND,
            &format!("fill=\"{band}\" stroke=\"{border}\" stroke-width=\"1\" rx=\"5\""),
        );
        let label = d
            .states
            .iter()
            .find(|s| s.id == comp.id)
            .map(|s| s.label.as_str())
            .filter(|l| !l.is_empty())
            .unwrap_or(comp.id.as_str());
        svg.text(
            (x0 + x1) / 2.0,
            y0 + 16.0,
            &format!("text-anchor=\"middle\" fill=\"{fg}\" font-size=\"12\" font-weight=\"bold\""),
            label,
        );
        svg.line(
            x0,
            y0 + TITLE_BAND,
            x1,
            y0 + TITLE_BAND,
            &format!("stroke=\"{border}\" stroke-width=\"1\""),
        );
        // Dashed dividers between stacked parallel regions.
        let dash = "stroke=\"#999\" stroke-width=\"1\" stroke-dasharray=\"3 3\"";
        for &(across, at, ..) in dividers.get(&comp.id).into_iter().flatten() {
            if across {
                svg.line(x0, at, x1, at, dash);
            } else {
                svg.line(at, y0 + TITLE_BAND, at, y1, dash);
            }
        }
    }
}

/// Screen-space bounding box `(x0, y0, x1, y1)` a state note would occupy,
/// computed independently of drawing so canvas sizing can see the real
/// (text-dependent) extent before the `SvgBuilder` exists — the same
/// measure-then-size two-pass pattern used for node/composite bounds.
/// Space between a state and a note beside it.
pub(super) const NOTE_GAP: f64 = 14.0;

pub(super) fn note_width(note: &StateNote, font_size: f64) -> f64 {
    (crate::svg::metrics::text_width(&note.text, 7.0, font_size) + 20.0).max(80.0)
}

pub(super) fn note_box(
    note: &StateNote,
    id_to_u32: &HashMap<String, NodeId>,
    sizes: &[(f64, f64)],
    pos: &HashMap<NodeId, (f64, f64)>,
    boxes: &HashMap<String, (f64, f64, f64, f64)>,
    theme: &Theme,
) -> Option<(f64, f64, f64, f64)> {
    let laid_out = id_to_u32
        .get(&note.target)
        .and_then(|u| pos.get(u).map(|p| (*u, *p)));
    let (cx, cy, w, h) = if let Some((u, (cx, cy))) = laid_out {
        let (w, h) = sizes[u as usize];
        (cx, cy, w, h)
    } else if let Some(&(x0, y0, x1, y1)) = boxes.get(&note.target) {
        ((x0 + x1) / 2.0, (y0 + y1) / 2.0, x1 - x0, y1 - y0)
    } else {
        return None;
    };
    let nw = note_width(note, theme.font_size);
    let nh = 32.0;
    let (nx, ny) = match note.position {
        NotePosition::RightOf => (cx + w / 2.0 + NOTE_GAP, cy - nh / 2.0),
        NotePosition::LeftOf => (cx - w / 2.0 - NOTE_GAP - nw, cy - nh / 2.0),
        NotePosition::Over => (cx - nw / 2.0, cy - h / 2.0 - nh - 8.0),
    };
    Some((nx, ny, nx + nw, ny + nh))
}

pub(super) fn draw_state_note(
    svg: &mut SvgBuilder,
    note: &StateNote,
    id_to_u32: &HashMap<String, NodeId>,
    sizes: &[(f64, f64)],
    pos: &HashMap<NodeId, (f64, f64)>,
    boxes: &HashMap<String, (f64, f64, f64, f64)>,
    theme: &Theme,
) {
    let Some((nx, ny, nx1, ny1)) = note_box(note, id_to_u32, sizes, pos, boxes, theme) else {
        return;
    };
    let fg = &theme.fg;
    let (nw, nh) = (nx1 - nx, ny1 - ny);
    svg.rect(
        nx,
        ny,
        nw,
        nh,
        "fill=\"#FFF5AD\" stroke=\"#aaaa33\" stroke-width=\"1\"",
    );
    svg.text(
        nx + nw / 2.0,
        ny + nh / 2.0 + 4.0,
        &format!("text-anchor=\"middle\" fill=\"{fg}\" font-size=\"12\""),
        &note.text,
    );
}
