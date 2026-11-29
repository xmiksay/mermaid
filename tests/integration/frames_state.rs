//! State frame gates (#397), over every state fixture and gallery sample:
//! composites hold their states and no other, and nothing lands on a
//! state, a frame's border or a region divider.

use std::collections::HashMap;

use mermaid_svg::ast::StateDiagram;
use mermaid_svg::{parse, render, Diagram};

use crate::frames_more::{contains, gate, overlap, state_frames, texts, Rect};
use crate::svg_read::{attr, body, labels, tags};
use crate::svg_shapes::shape_boxes;

/// Per composite (in order), the ids it holds, nested ones included.
fn state_members(d: &StateDiagram) -> Vec<Vec<&str>> {
    let index: HashMap<&str, usize> = d
        .composites
        .iter()
        .enumerate()
        .map(|(i, c)| (c.id.as_str(), i))
        .collect();
    (0..d.composites.len())
        .map(|k| {
            let mut out = Vec::new();
            let mut stack = vec![k];
            while let Some(c) = stack.pop() {
                for id in d.composites[c].regions.iter().flatten() {
                    out.push(id.as_str());
                    if let Some(&i) = index.get(id.as_str()) {
                        if i != c && !stack.contains(&i) {
                            stack.push(i);
                        }
                    }
                }
            }
            out
        })
        .collect()
}

/// For a state diagram: states drawn on a composite frame they do not
/// belong to (by their name), shapes straddling a frame, shapes
/// overlapping (one inside another aside: an end state's two circles),
/// labels on shapes or straddling frames, and labels on region dividers.
pub(crate) fn state_faults(src: &str) -> Vec<String> {
    let Ok(Diagram::State(d)) = parse(src) else {
        return Vec::new();
    };
    let svg = render(src).expect("renders");
    let fs = state_frames(&svg);
    let comps: Vec<usize> = (0..d.composites.len()).collect();
    let ms = state_members(&d);
    let mut out = Vec::new();
    let names = texts(&svg, "fill=");
    for s in d.states.iter().filter(|s| !s.label.is_empty()) {
        let Some((b, _)) = names.iter().find(|(_, t)| *t == s.label) else {
            continue;
        };
        let c = ((b.0 + b.2) / 2.0, b.3 - 4.0);
        for (&k, f) in comps.iter().zip(&fs) {
            let inside = f.0 < c.0 && c.0 < f.2 && f.1 < c.1 && c.1 < f.3;
            let own = d.composites[k].id == s.id;
            if !own && inside != ms[k].contains(&s.id.as_str()) {
                out.push(format!("{} vs frame {}", s.id, d.composites[k].id));
            }
        }
    }
    let shapes: Vec<Rect> = shape_boxes(&svg)
        .into_iter()
        .filter(|b| {
            !fs.iter()
                .any(|f| (b.1 - f.1).abs() < 0.5 && (b.0 - f.0).abs() < 0.5)
        })
        .collect();
    for (i, &a) in shapes.iter().enumerate() {
        for f in &fs {
            if overlap(a, *f) > 0.0 && !contains(*f, a) {
                out.push(format!("shape {a:?} on frame {f:?}"));
            }
        }
        for &b in &shapes[i + 1..] {
            if overlap(a, b) > 0.0 && !contains(a, b) && !contains(b, a) {
                out.push(format!("shapes {a:?}/{b:?}"));
            }
        }
    }
    let dividers: Vec<Rect> = tags(body(&svg), "<line ")
        .filter(|t| t.contains("stroke-dasharray"))
        .filter_map(|t| {
            let (x1, y1, x2, y2) = (
                attr(t, "x1")?,
                attr(t, "y1")?,
                attr(t, "x2")?,
                attr(t, "y2")?,
            );
            Some((
                x1.min(x2) - 0.5,
                y1.min(y2) - 0.5,
                x1.max(x2) + 0.5,
                y1.max(y2) + 0.5,
            ))
        })
        .collect();
    for (b, text) in labels(&svg) {
        for &s in &shapes {
            if overlap(b, s) > 0.0 {
                out.push(format!("label {text} on a state"));
            }
        }
        for f in &fs {
            if overlap(b, *f) > 0.0 && !contains(*f, b) {
                out.push(format!("label {text} on a frame"));
            }
        }
        for &l in &dividers {
            if overlap(b, l) > 0.0 {
                out.push(format!("label {text} on a region divider"));
            }
        }
    }
    out
}

#[test]
fn state_frames_hold_their_states_and_nothing_overlaps() {
    gate(&["state"], "state frames", state_faults);
}
