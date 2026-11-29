//! More frame gates (#397), over every flowchart and state fixture and
//! gallery sample: no edge runs through a frame's title, sibling frames never
//! overlap, an edge label never sits inside a frame neither of its ends
//! belongs to, and state frames hold their states and nothing lands on a
//! state, a label or a region divider.

use std::collections::HashMap;

use mermaid_svg::ast::{FlowchartDiagram, StateDiagram};
use mermaid_svg::{parse, render, Diagram};

use crate::edge_ends::graph_sources;
use crate::svg_read::{attr, body, drawn, labels, tags, Pt};
use crate::svg_shapes::{frames, shape_boxes};

type Rect = (f64, f64, f64, f64);

fn overlap(a: Rect, b: Rect) -> f64 {
    (a.2.min(b.2) - a.0.max(b.0)).min(a.3.min(b.3) - a.1.max(b.1))
}

fn contains(outer: Rect, inner: Rect) -> bool {
    outer.0 <= inner.0 && inner.2 <= outer.2 && outer.1 <= inner.1 && inner.3 <= outer.3
}

/// Each `<text>` tag carrying `marker`, with its text, as a box: a title's
/// glyphs, about 0.6 em each, from the cap height down to the baseline.
fn texts(svg: &str, marker: &str) -> Vec<(Rect, String)> {
    let b = body(svg);
    b.match_indices("<text ")
        .filter_map(|(i, _)| {
            let close = i + b[i..].find('>')?;
            let tag = &b[i..close];
            if !tag.contains(marker) {
                return None;
            }
            let text = &b[close + 1..close + 1 + b[close + 1..].find("</text>")?];
            let size = attr(tag, "font-size").unwrap_or(14.0);
            let (x, y) = (attr(tag, "x")?, attr(tag, "y")?);
            // Wide (CJK) glyphs take two units, as the renderer counts them.
            let units: f64 = text
                .chars()
                .map(|c| if c as u32 >= 0x2E80 { 2.0 } else { 1.0 })
                .sum();
            let w = units * size * 0.55;
            Some((
                (x - w / 2.0, y - size * 0.75, x + w / 2.0, y),
                text.to_string(),
            ))
        })
        .collect()
}

/// Subgraph and composite titles.
pub(crate) fn titles(svg: &str) -> Vec<(Rect, String)> {
    let mut out = texts(svg, "font-size=\"13\"");
    out.extend(texts(svg, "font-weight=\"bold\""));
    out
}

/// Composite frames (unfilled, `rx="5"`).
fn state_frames(svg: &str) -> Vec<Rect> {
    tags(body(svg), "<rect ")
        .filter(|t| t.contains("fill=\"none\"") && t.contains("rx=\"5\""))
        .filter_map(|t| {
            let (x, y) = (attr(t, "x")?, attr(t, "y")?);
            Some((x, y, x + attr(t, "width")?, y + attr(t, "height")?))
        })
        .collect()
}

fn all_frames(svg: &str) -> Vec<Rect> {
    let mut out: Vec<Rect> = frames(svg).iter().map(|f| f.b).collect();
    out.extend(state_frames(svg));
    out
}

/// The curve's points, every straight stretch walked in 1px steps.
fn walk(curve: &[Pt]) -> Vec<Pt> {
    curve
        .windows(2)
        .flat_map(|w| {
            let (a, b) = (w[0], w[1]);
            let n = ((b.0 - a.0).hypot(b.1 - a.1).ceil() as usize).clamp(1, 10_000);
            (0..=n).map(move |k| {
                let t = k as f64 / n as f64;
                (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t)
            })
        })
        .collect()
}

/// `edge through title` for each edge passing through a title's text.
pub(crate) fn through_titles(svg: &str) -> Vec<String> {
    let ts = titles(svg);
    let mut out = Vec::new();
    for (i, d) in drawn(svg).iter().enumerate() {
        let pts = walk(&d.curve);
        for (b, text) in &ts {
            if pts
                .iter()
                .any(|p| p.0 > b.0 && p.0 < b.2 && p.1 > b.1 && p.1 < b.3)
            {
                out.push(format!("edge {i} through title {text}"));
            }
        }
    }
    out
}

/// `frames a/b` for two frames that overlap without one holding the other.
pub(crate) fn sibling_overlaps(svg: &str) -> Vec<String> {
    let fs = all_frames(svg);
    let mut out = Vec::new();
    for i in 0..fs.len() {
        for j in i + 1..fs.len() {
            let (a, b) = (fs[i], fs[j]);
            if overlap(a, b) > 0.0 && !contains(a, b) && !contains(b, a) {
                out.push(format!("frames {a:?}/{b:?}"));
            }
        }
    }
    out
}

/// Whether frame `f` (in drawing order, subgraphs with nodes only) holds
/// end `id` of an edge: a node in it, or it or a subgraph inside it.
fn flow_holds(d: &FlowchartDiagram, sub: usize, id: &str) -> bool {
    let index: HashMap<&str, usize> = d
        .subgraphs
        .iter()
        .enumerate()
        .map(|(i, s)| (s.id.as_str(), i))
        .collect();
    let mut stack = vec![sub];
    let mut seen = vec![false; d.subgraphs.len()];
    while let Some(k) = stack.pop() {
        if std::mem::replace(&mut seen[k], true) {
            continue;
        }
        let s = &d.subgraphs[k];
        if s.id == id || s.node_ids.iter().any(|n| n == id) {
            return true;
        }
        stack.extend(
            s.child_subgraph_ids
                .iter()
                .filter_map(|c| index.get(c.as_str()).copied()),
        );
    }
    false
}

/// `label in frame` for each edge label lying inside a frame that holds
/// neither of its edge's ends.
pub(crate) fn labels_in_foreign_frames(src: &str) -> Vec<String> {
    let Ok(Diagram::Flowchart(d)) = parse(src) else {
        return Vec::new();
    };
    let svg = render(src).expect("renders");
    let held: Vec<usize> = (0..d.subgraphs.len())
        .filter(|&s| d.nodes.iter().any(|n| flow_holds(&d, s, &n.id)))
        .collect();
    let fs = frames(&svg);
    let ends: Vec<(&str, &str)> = d
        .edges
        .iter()
        .filter(|e| e.label.is_some() && e.line != mermaid_svg::ast::EdgeLine::Invisible)
        .map(|e| (e.from.as_str(), e.to.as_str()))
        .collect();
    let ls = labels(&svg);
    let mut out = Vec::new();
    for ((b, text), (from, to)) in ls.iter().zip(&ends) {
        for (&s, f) in held.iter().zip(&fs) {
            if contains(f.b, *b) && !flow_holds(&d, s, from) && !flow_holds(&d, s, to) {
                out.push(format!("{text} in {}", d.subgraphs[s].id));
            }
        }
    }
    out
}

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

fn gate(kinds: &[&str], what: &str, check: impl Fn(&str) -> Vec<String>) {
    let bad: Vec<String> = graph_sources(kinds)
        .into_iter()
        .filter_map(|(name, src)| {
            let f = check(&src);
            (!f.is_empty()).then(|| format!("{name}: {}", f.join(", ")))
        })
        .collect();
    assert!(bad.is_empty(), "{what}:\n{}", bad.join("\n"));
}

#[test]
fn no_edge_runs_through_a_frame_title() {
    gate(&["flowchart", "state"], "edges through titles", |src| {
        through_titles(&render(src).expect("renders"))
    });
}

#[test]
fn sibling_frames_never_overlap() {
    gate(&["flowchart", "state"], "overlapping frames", |src| {
        sibling_overlaps(&render(src).expect("renders"))
    });
}

#[test]
fn labels_stay_out_of_strangers_frames() {
    gate(
        &["flowchart"],
        "labels in foreign frames",
        labels_in_foreign_frames,
    );
}

#[test]
fn state_frames_hold_their_states_and_nothing_overlaps() {
    gate(&["state"], "state frames", state_faults);
}

/// Every drawn edge has a path a reader can see: at least a few pixels
/// long (a composite's loop to itself once collapsed to a point).
#[test]
fn every_edge_is_drawn_with_some_length() {
    gate(&["flowchart", "state"], "edges drawn as a point", |src| {
        let svg = render(src).expect("renders");
        drawn(&svg)
            .iter()
            .enumerate()
            .filter(|(_, d)| {
                d.curve
                    .windows(2)
                    .map(|w| (w[1].0 - w[0].0).hypot(w[1].1 - w[0].1))
                    .sum::<f64>()
                    < 4.0
            })
            .map(|(i, _)| format!("edge {i}"))
            .collect()
    });
}

/// The title gate sees a line through a title and not one beside it.
#[test]
fn title_gate_reports_a_line_through_a_title() {
    let svg = |d: &str| {
        format!(
            "<svg viewBox=\"0 0 200 200\"><defs></defs><text x=\"100\" y=\"40\" text-anchor=\"middle\" font-size=\"13\">Group</text><path d=\"{d}\" fill=\"none\" stroke-width=\"1.5\"/></svg>"
        )
    };
    assert_eq!(through_titles(&svg("M100 0L100 100")).len(), 1);
    assert!(through_titles(&svg("M150 0L150 100")).is_empty());
}
