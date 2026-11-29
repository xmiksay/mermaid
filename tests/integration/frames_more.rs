//! More frame gates (#397), over every flowchart and state fixture and
//! gallery sample: no edge runs through a frame's title, sibling frames never
//! overlap, an edge label never sits inside a frame neither of its ends
//! belongs to, and state frames hold their states and nothing lands on a
//! state, a label or a region divider.

use std::collections::HashMap;

use mermaid_svg::ast::FlowchartDiagram;
use mermaid_svg::{parse, render, Diagram};

use crate::edge_ends::graph_sources;
use crate::svg_read::{attr, body, drawn, labels, tags, Pt};
use crate::svg_shapes::frames;

pub(crate) type Rect = (f64, f64, f64, f64);

pub(crate) fn overlap(a: Rect, b: Rect) -> f64 {
    (a.2.min(b.2) - a.0.max(b.0)).min(a.3.min(b.3) - a.1.max(b.1))
}

pub(crate) fn contains(outer: Rect, inner: Rect) -> bool {
    outer.0 <= inner.0 && inner.2 <= outer.2 && outer.1 <= inner.1 && inner.3 <= outer.3
}

/// Each `<text>` tag carrying `marker`, with its text, as a box: a title's
/// glyphs, about 0.6 em each, from the cap height down to the baseline.
pub(crate) fn texts(svg: &str, marker: &str) -> Vec<(Rect, String)> {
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
pub(crate) fn state_frames(svg: &str) -> Vec<Rect> {
    tags(body(svg), "<rect ")
        .filter(|t| t.contains("fill=\"none\"") && t.contains("rx=\"5\""))
        .filter_map(|t| {
            let (x, y) = (attr(t, "x")?, attr(t, "y")?);
            Some((x, y, x + attr(t, "width")?, y + attr(t, "height")?))
        })
        .collect()
}

pub(crate) fn all_frames(svg: &str) -> Vec<Rect> {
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

pub(crate) fn gate(kinds: &[&str], what: &str, check: impl Fn(&str) -> Vec<String>) {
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

/// Whether a curve, once 12px clear of the box `b` it starts on, comes
/// back within 3px of it (past the first 30px of its run).
fn returns(curve: &[Pt], b: Rect) -> bool {
    let dist = |p: &Pt| {
        let dx = (b.0 - p.0).max(p.0 - b.2).max(0.0);
        let dy = (b.1 - p.1).max(p.1 - b.3).max(0.0);
        dx.hypot(dy)
    };
    let pts = walk(curve);
    let Some(away) = pts.iter().position(|p| dist(p) > 12.0) else {
        return false;
    };
    pts[away..].iter().any(|p| dist(p) < 3.0)
}

/// `edge back along its end`: no edge leaves its node and then runs back
/// along it (a detached kink, #397). Loops to one node, and edges between
/// two nodes that touch, are left out.
pub(crate) fn doubled_ends(svg: &str) -> Vec<String> {
    let ns = crate::svg_read::nodes(svg);
    drawn(svg)
        .iter()
        .enumerate()
        .filter_map(|(i, d)| {
            let ends = [
                crate::svg_read::node_at(&ns, d.raw[0]),
                crate::svg_read::node_at(&ns, d.raw[d.raw.len() - 1]),
            ];
            if ends[0].is_some() && ends[0] == ends[1] {
                return None;
            }
            let back: Vec<Pt> = d.curve.iter().rev().copied().collect();
            let bad = [(ends[0], &d.curve), (ends[1], &back)]
                .into_iter()
                .any(|(n, c)| n.and_then(|n| ns.get(n)).is_some_and(|n| returns(c, n.b)));
            bad.then(|| format!("edge {i} back along its end"))
        })
        .collect()
}

#[test]
fn no_edge_doubles_back_along_its_end() {
    gate(&["flowchart", "state"], "edges doubling back", |src| {
        doubled_ends(&render(src).expect("renders"))
    });
}

/// The kink review 3 found on c11 is what the gate reports.
#[test]
fn doubling_gate_reports_a_kink_along_the_start() {
    let svg = |d: &str| {
        format!(
            "<svg viewBox=\"0 0 400 300\"><defs></defs><path d=\"{d}\" fill=\"none\" stroke-width=\"1.5\"/><rect x=\"164\" y=\"24\" width=\"60\" height=\"44\" fill=\"#ECECFF\" stroke=\"#9370DB\" stroke-width=\"1.5\" rx=\"4\"/><text>s1</text></svg>"
        )
    };
    let kink = "M194 68 L170 68.5 C146 69 99 70 146 70.5 L200 70.5 L240 200";
    assert_eq!(doubled_ends(&svg(kink)).len(), 1);
    assert!(doubled_ends(&svg("M194 68 L194 120 C194 150 240 160 240 200")).is_empty());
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
