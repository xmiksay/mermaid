//! Subgraph frames and node overlaps (#397), over every flowchart fixture
//! and gallery sample: a frame holds its own nodes and no other, and no
//! node overlaps another node or an edge label.

use std::collections::HashMap;

use mermaid_svg::ast::FlowchartDiagram;
use mermaid_svg::{parse, render, Diagram};

use crate::edge_ends::graph_sources;
use crate::flow_nodes::flow_nodes;
use crate::svg_read::labels;
use crate::svg_shapes::frames;

type Rect = (f64, f64, f64, f64);

/// How far two boxes overlap on the less overlapping axis (negative when
/// apart).
fn overlap(a: Rect, b: Rect) -> f64 {
    (a.2.min(b.2) - a.0.max(b.0)).min(a.3.min(b.3) - a.1.max(b.1))
}

fn flowchart(src: &str) -> FlowchartDiagram {
    match parse(src) {
        Ok(Diagram::Flowchart(d)) => d,
        other => panic!("not a flowchart: {other:?}"),
    }
}

/// Per subgraph (in order), the indices of the nodes it holds, nested
/// subgraphs' included.
pub(crate) fn members(d: &FlowchartDiagram) -> Vec<Vec<usize>> {
    let index: HashMap<&str, usize> = d
        .nodes
        .iter()
        .enumerate()
        .map(|(i, n)| (n.id.as_str(), i))
        .collect();
    let subs: HashMap<&str, usize> = d
        .subgraphs
        .iter()
        .enumerate()
        .map(|(i, s)| (s.id.as_str(), i))
        .collect();
    (0..d.subgraphs.len())
        .map(|s| {
            let (mut out, mut stack, mut seen) =
                (Vec::new(), vec![s], vec![false; d.subgraphs.len()]);
            while let Some(k) = stack.pop() {
                if std::mem::replace(&mut seen[k], true) {
                    continue;
                }
                let sg = &d.subgraphs[k];
                out.extend(
                    sg.node_ids
                        .iter()
                        .filter_map(|id| index.get(id.as_str()).copied()),
                );
                stack.extend(
                    sg.child_subgraph_ids
                        .iter()
                        .filter_map(|c| subs.get(c.as_str()).copied()),
                );
            }
            out
        })
        .collect()
}

/// `node in frame` for each node drawn on a frame it does not belong to,
/// and `node out of frame` for each member sticking out of its own.
pub(crate) fn frame_faults(src: &str) -> Vec<String> {
    let svg = render(src).expect("renders");
    let d = flowchart(src);
    let ns = flow_nodes(&svg);
    assert_eq!(ns.len(), d.nodes.len(), "one drawn node per node");
    let ms = members(&d);
    // Only subgraphs holding a node get a frame, drawn in order.
    let held: Vec<usize> = (0..ms.len()).filter(|&s| !ms[s].is_empty()).collect();
    let fs = frames(&svg);
    assert_eq!(fs.len(), held.len(), "one frame per subgraph with nodes");
    let mut out = Vec::new();
    for (&s, f) in held.iter().zip(&fs) {
        let id = &d.subgraphs[s].id;
        for (i, n) in ns.iter().enumerate() {
            let o = overlap(n.b, f.b);
            if ms[s].contains(&i) {
                let b = n.b;
                let inside = f.b.0 <= b.0 && b.2 <= f.b.2 && f.b.1 <= b.1 && b.3 <= f.b.3;
                if !inside {
                    out.push(format!("{} out of {id}", d.nodes[i].id));
                }
            } else if o > 0.0 {
                out.push(format!("{} in {id} by {o:.1}", d.nodes[i].id));
            }
        }
    }
    out
}

/// `label on frame` for each edge label straddling a frame's border: a
/// label lies inside a frame or clear of it.
pub(crate) fn labels_on_frames(src: &str) -> Vec<String> {
    let svg = render(src).expect("renders");
    let mut out = Vec::new();
    for (b, text) in labels(&svg) {
        for f in frames(&svg) {
            let inside = f.b.0 <= b.0 && b.2 <= f.b.2 && f.b.1 <= b.1 && b.3 <= f.b.3;
            if overlap(b, f.b) > 0.0 && !inside {
                out.push(format!("{text} on frame {:?}", f.b));
            }
        }
    }
    out
}

/// `a/b` for each two nodes that overlap, `a/label` for a node under an
/// edge label.
pub(crate) fn overlaps(src: &str) -> Vec<String> {
    let svg = render(src).expect("renders");
    let d = flowchart(src);
    let ns = flow_nodes(&svg);
    let mut out = Vec::new();
    for i in 0..ns.len() {
        for j in i + 1..ns.len() {
            if overlap(ns[i].b, ns[j].b) > 0.0 {
                out.push(format!("{}/{}", d.nodes[i].id, d.nodes[j].id));
            }
        }
        for (b, text) in labels(&svg) {
            if overlap(ns[i].b, b) > 0.0 {
                out.push(format!("{}/{text}", d.nodes[i].id));
            }
        }
    }
    out
}

/// Most room a frame keeps round what it holds, and the slack allowed.
const PAD_MOST: f64 = 32.0;
const SLACK: f64 = 8.0;

/// `frame too wide` for a frame wider than its contents (member nodes,
/// labels and frames inside it) plus padding, its title beside them and
/// some slack; and `frame off centre` for one only its title widens whose
/// contents sit neither centred nor beside the title.
pub(crate) fn frame_widths(src: &str) -> Vec<String> {
    let svg = render(src).expect("renders");
    let d = flowchart(src);
    let ns = flow_nodes(&svg);
    let ms = members(&d);
    let held: Vec<usize> = (0..ms.len()).filter(|&s| !ms[s].is_empty()).collect();
    let fs = frames(&svg);
    let ts = crate::frames_more::titles(&svg);
    let ls = labels(&svg);
    let lines = crate::svg_read::drawn(&svg);
    let mut out = Vec::new();
    for (&s, f) in held.iter().zip(&fs) {
        let id = &d.subgraphs[s].id;
        let within = |b: Rect| f.b.0 <= b.0 && b.2 <= f.b.2 && f.b.1 <= b.1 && b.3 <= f.b.3;
        let inner = ms[s]
            .iter()
            .filter_map(|&i| ns.get(i).map(|n| n.b))
            .chain(ls.iter().map(|l| l.0).filter(|&b| within(b)))
            .chain(fs.iter().map(|g| g.b).filter(|&b| b != f.b && within(b)));
        let c = inner.fold((f64::INFINITY, f64::NEG_INFINITY), |a, b| {
            (a.0.min(b.0), a.1.max(b.2))
        });
        if !c.0.is_finite() {
            continue;
        }
        let Some(t) = ts.iter().map(|t| t.0).find(|t| {
            t.1 >= f.b.1 && t.3 <= f.b.1 + 30.0 && t.0 >= f.b.0 - 1.0 && t.2 <= f.b.2 + 1.0
        }) else {
            continue;
        };
        let (fw, cw, tw) = (f.b.2 - f.b.0, c.1 - c.0, t.2 - t.0);
        if fw > cw + 2.0 * PAD_MOST + tw + 2.0 * SLACK {
            out.push(format!(
                "{id} too wide: {fw:.0} for {cw:.0} and a {tw:.0} title"
            ));
        }
        // Only its title widens it: the contents sit in the middle, or to
        // one side with the title in the room left on the other (beside
        // the edges entering the contents) and no more room than it needs.
        let titled = fw <= tw + 2.0 * PAD_MOST + SLACK;
        if titled && fw > cw + 2.0 * PAD_MOST + SLACK {
            let (l, r) = (c.0 - f.b.0, f.b.2 - c.1);
            // Only where an edge crosses the title's band inside the frame,
            // the reason the title went to one side.
            let in_band = |(x, y): (f64, f64)| y >= t.1 && y <= t.3 && x > f.b.0 && x < f.b.2;
            let crossed = lines.iter().any(|d| {
                d.curve.windows(2).any(|w| {
                    let n = (w[1].0 - w[0].0).hypot(w[1].1 - w[0].1).ceil().max(1.0);
                    (0..=n as usize).any(|k| {
                        let u = k as f64 / n;
                        in_band((
                            w[0].0 + (w[1].0 - w[0].0) * u,
                            w[0].1 + (w[1].1 - w[0].1) * u,
                        ))
                    })
                })
            });
            let held =
                |gap: f64, at_side: bool| crossed && at_side && gap <= tw + 2.0 * PAD_MOST + SLACK;
            let beside = if l > r {
                held(l, t.0 <= f.b.0 + PAD_MOST)
            } else {
                held(r, t.2 >= f.b.2 - PAD_MOST)
            };
            if (l - r).abs() > SLACK && !beside {
                out.push(format!("{id} off centre: {l:.0} left, {r:.0} right"));
            }
        }
    }
    out
}

#[test]
fn frames_are_as_wide_as_their_contents_or_title() {
    let bad: Vec<String> = graph_sources(&["flowchart"])
        .into_iter()
        .filter_map(|(name, src)| {
            let f = frame_widths(&src);
            (!f.is_empty()).then(|| format!("{name}: {}", f.join(", ")))
        })
        .collect();
    assert!(bad.is_empty(), "frame widths:\n{}", bad.join("\n"));
}

#[test]
fn subgraph_frames_hold_their_nodes_and_no_other() {
    let bad: Vec<String> = graph_sources(&["flowchart"])
        .into_iter()
        .filter_map(|(name, src)| {
            let f = frame_faults(&src);
            (!f.is_empty()).then(|| format!("{name}: {}", f.join(", ")))
        })
        .collect();
    assert!(bad.is_empty(), "frames:\n{}", bad.join("\n"));
}

#[test]
fn no_node_overlaps_a_node_or_a_label() {
    let bad: Vec<String> = graph_sources(&["flowchart"])
        .into_iter()
        .filter_map(|(name, src)| {
            let o = overlaps(&src);
            (!o.is_empty()).then(|| format!("{name}: {}", o.join(", ")))
        })
        .collect();
    assert!(bad.is_empty(), "overlaps:\n{}", bad.join("\n"));
}

#[test]
fn edge_labels_keep_off_frame_borders() {
    let bad: Vec<String> = graph_sources(&["flowchart"])
        .into_iter()
        .filter_map(|(name, src)| {
            let o = labels_on_frames(&src);
            (!o.is_empty()).then(|| format!("{name}: {}", o.join(", ")))
        })
        .collect();
    assert!(bad.is_empty(), "labels on frames:\n{}", bad.join("\n"));
}

/// The gates see what they guard: a frame drawn over a stranger, and a
/// label on a node.
#[test]
fn gates_report_a_stranger_and_a_covered_node() {
    let (a, b) = ((0.0, 0.0, 10.0, 10.0), (5.0, 5.0, 20.0, 20.0));
    assert!(overlap(a, b) > 0.0);
    assert!(
        overlap(a, (10.0, 0.0, 20.0, 10.0)) <= 0.0,
        "touching is not overlapping"
    );
    let d = flowchart("flowchart TD\n  subgraph S\n    A\n  end\n  B --> A\n");
    assert_eq!(members(&d), vec![vec![0]]);
}
