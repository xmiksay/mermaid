//! Edge-label sweeps (#404): the layout gives every label room of its own,
//! so over every graph-diagram fixture and gallery sample no label overlaps
//! another label, a node or a marker, and no edge runs under another edge's
//! label. Where a fixture cannot be made clean the count may only drop
//! from `baseline-labels.txt` (`EDGE_BASELINE_WRITE=1` rewrites it).

use mermaid_svg::render;

use crate::edge_canvas::{baseline, GRAPH};
use crate::edge_ends::graph_sources;
use crate::svg_read::{drawn, labels, markers, nodes, Drawn, Label, Pt};

type Box4 = (f64, f64, f64, f64);

/// Whether two boxes overlap by more than 1px both ways.
fn overlap(a: Box4, b: Box4) -> bool {
    a.0.max(b.0) + 1.0 < a.2.min(b.2) && a.1.max(b.1) + 1.0 < a.3.min(b.3)
}

/// Whether `p` lies inside `b` shrunk by `m` on every side.
fn inside(b: Box4, p: Pt, m: f64) -> bool {
    p.0 > b.0 + m && p.0 < b.2 - m && p.1 > b.1 + m && p.1 < b.3 - m
}

fn dist(a: Pt, b: Pt) -> f64 {
    (a.0 - b.0).hypot(a.1 - b.1)
}

/// The stretch of an edge's curve under its marker at each marked end.
fn marker_runs(svg: &str, edges: &[Drawn]) -> Vec<Vec<Pt>> {
    let reach = markers(svg);
    let mut out = Vec::new();
    for e in edges {
        for (which, m) in e.marks.iter().enumerate() {
            let Some(r) = m.as_ref().and_then(|m| reach.get(m)) else {
                continue;
            };
            let len = r.0.max(r.1) * e.stroke.max(1.0);
            let tip = if which == 0 {
                e.curve[0]
            } else {
                e.curve[e.curve.len() - 1]
            };
            out.push(
                e.curve
                    .iter()
                    .copied()
                    .filter(|&p| dist(p, tip) <= len)
                    .collect(),
            );
        }
    }
    out
}

/// Label pairs that overlap, plus labels over a node or a marker.
pub(crate) fn label_overlaps(svg: &str) -> usize {
    let ls = labels(svg);
    let ns = nodes(svg);
    let runs = marker_runs(svg, &drawn(svg));
    let pairs = (0..ls.len())
        .flat_map(|i| (i + 1..ls.len()).map(move |j| (i, j)))
        .filter(|&(i, j)| overlap(ls[i].0, ls[j].0))
        .count();
    let on_nodes: usize = ls
        .iter()
        .map(|l| ns.iter().filter(|n| overlap(l.0, n.b)).count())
        .sum();
    let on_marks: usize = ls
        .iter()
        .map(|l| {
            let on = |r: &&Vec<Pt>| r.iter().any(|&p| inside(l.0, p, 1.0));
            runs.iter().filter(on).count()
        })
        .sum();
    pairs + on_nodes + on_marks
}

/// Points every 2px or less along a polyline.
fn walk(c: &[Pt]) -> impl Iterator<Item = Pt> + '_ {
    c.windows(2).flat_map(|w| {
        let n = (dist(w[0], w[1]) / 2.0).ceil().max(1.0) as usize;
        (0..=n).map(move |k| {
            let t = k as f64 / n as f64;
            (
                w[0].0 + (w[1].0 - w[0].0) * t,
                w[0].1 + (w[1].1 - w[0].1) * t,
            )
        })
    })
}

/// The edge a label belongs to: the one whose curve passes nearest its
/// centre.
fn owner(l: &Label, edges: &[Drawn]) -> Option<usize> {
    let c = ((l.0 .0 + l.0 .2) / 2.0, (l.0 .1 + l.0 .3) / 2.0);
    let near = |e: &Drawn| {
        walk(&e.curve)
            .map(|p| dist(p, c))
            .fold(f64::INFINITY, f64::min)
    };
    (0..edges.len()).min_by(|&a, &b| near(&edges[a]).total_cmp(&near(&edges[b])))
}

/// Edges that run under another edge's label (2px inside its box).
pub(crate) fn under_labels(svg: &str) -> usize {
    let edges = drawn(svg);
    labels(svg)
        .iter()
        .map(|l| {
            let own = owner(l, &edges);
            let under = |(i, e): &(usize, &Drawn)| {
                Some(*i) != own && walk(&e.curve).any(|p| inside(l.0, p, 2.0))
            };
            edges.iter().enumerate().filter(under).count()
        })
        .sum()
}

/// The repros the issue names: no label overlaps anything there.
#[test]
fn repro_labels_overlap_nothing() {
    let names = ["classall.mmd", "f2.mmd", "k8s.mmd", "labels-long.mmd"];
    let mut bad = Vec::new();
    for (name, src) in graph_sources(&GRAPH)
        .into_iter()
        .filter(|(n, _)| names.contains(&n.as_str()) || n == "requirement/04-all-relation-kinds")
    {
        let svg = render(&src).unwrap_or_else(|e| panic!("{name}: {e}"));
        let n = label_overlaps(&svg);
        if n > 0 {
            bad.push(format!("{name}: {n}"));
        }
    }
    assert!(bad.is_empty(), "label overlaps:\n{}", bad.join("\n"));
}

/// Every label of labels-long is drawn, and none hides another.
#[test]
fn labels_long_hides_no_label() {
    let src = crate::svg_read::fixture("labels-long");
    let svg = render(&src).expect("renders");
    let ls = labels(&svg);
    assert_eq!(ls.len(), 6);
    for (i, a) in ls.iter().enumerate() {
        for b in &ls[i + 1..] {
            assert!(!overlap(a.0, b.0), "{} hides {}", a.1, b.1);
        }
    }
}

/// Over every graph fixture and sample: label overlaps and edges under a
/// foreign label, each never above its baseline (`overlaps,under`).
#[test]
fn graph_labels_stay_clear() {
    let current: Vec<(String, String)> = graph_sources(&GRAPH)
        .into_iter()
        .map(|(name, src)| {
            let svg = render(&src).unwrap_or_else(|e| panic!("{name}: {e}"));
            (
                name,
                format!("{},{}", label_overlaps(&svg), under_labels(&svg)),
            )
        })
        .collect();
    let base = baseline("baseline-labels.txt", &current);
    let pair = |s: &str| -> (usize, usize) {
        let (a, b) = s.split_once(',').unwrap_or(("0", "0"));
        (a.parse().unwrap_or(0), b.parse().unwrap_or(0))
    };
    let mut bad = Vec::new();
    for (name, now) in &current {
        let (n, w) = (
            pair(now),
            pair(base.get(name).map_or("0,0", String::as_str)),
        );
        if n.0 > w.0 || n.1 > w.1 {
            bad.push(format!("{name}: overlaps,under {now} (was {w:?})"));
        }
    }
    assert!(bad.is_empty(), "label regressions:\n{}", bad.join("\n"));
}

#[test]
fn under_label_check_sees_an_edge_under_a_foreign_label() {
    let svg = |y: f64| {
        format!(
            "<svg viewBox=\"0 0 200 200\"><defs></defs>\
             <path d=\"M0 50 L200 50\" fill=\"none\" stroke-width=\"1.5\"/>\
             <path d=\"M0 {y} L200 {y}\" fill=\"none\" stroke-width=\"1.5\"/>\
             <rect x=\"80\" y=\"41\" width=\"40\" height=\"18\" fill=\"#e8e8e8\"/>\
             <text x=\"100\" y=\"54\">a</text></svg>"
        )
    };
    assert_eq!(under_labels(&svg(52.0)), 1);
    assert_eq!(under_labels(&svg(90.0)), 0);
}

/// Labelled self-loops stay on their node in every renderer: each edge end
/// of these fixtures lies on a node outline.
#[test]
fn labelled_loops_stay_attached() {
    let names = [
        "class-loop",
        "er-loop",
        "degen5",
        "n-ersl",
        "n-classsl",
        "req-loop",
        "loops2",
        "state-loop",
    ];
    let mut bad = Vec::new();
    for name in names {
        let svg = render(&crate::svg_read::fixture(name)).expect("renders");
        let ns = nodes(&svg);
        for (i, e) in drawn(&svg).iter().enumerate() {
            let ends = [e.raw[0], e.raw[e.raw.len() - 1]];
            if ends.iter().any(|&p| !ns.iter().any(|n| n.on_outline(p))) {
                bad.push(format!("{name}: edge {i} {ends:?}"));
            }
        }
    }
    assert!(bad.is_empty(), "loose ends:\n{}", bad.join("\n"));
}

/// The canvas holds every label, a self-loop's past every node included.
#[test]
fn labels_stay_on_the_canvas() {
    let mut bad = Vec::new();
    for (name, src) in graph_sources(&GRAPH) {
        let svg = render(&src).unwrap_or_else(|e| panic!("{name}: {e}"));
        let (w, h) = crate::svg_read::view_box(&svg);
        for l in labels(&svg) {
            if l.0 .0 < -0.5 || l.0 .1 < -0.5 || l.0 .2 > w + 0.5 || l.0 .3 > h + 0.5 {
                bad.push(format!("{name}: {}", l.1));
            }
        }
    }
    assert!(bad.is_empty(), "labels off the canvas:\n{}", bad.join("\n"));
}

/// On a node with a labelled self-loop (flowchart, state): the loop's head
/// meets its face square-on, no two heads — any edge's — sit within a
/// marker's width of each other, and no tail starts within a marker's width
/// of a loop's head.
#[test]
fn loop_heads_meet_their_face_square() {
    let names = [
        "loops2",
        "state-loop",
        "state-loops2",
        "class-loop",
        "req-loop",
        "loop-sq1",
        "loop-l3",
        "loop-l3f",
    ];
    let mut bad = Vec::new();
    for name in names {
        let svg = render(&crate::svg_read::fixture(name)).expect("renders");
        let ns = nodes(&svg);
        let marks = markers(&svg);
        let es = drawn(&svg);
        let on = |p: Pt| ns.iter().position(|n| n.on_outline(p));
        // Per end: node, tip, marker width (0 bare), whether a loop's.
        let mut ends: Vec<(usize, Pt, f64, bool)> = Vec::new();
        for e in &es {
            let tips = [e.curve[0], e.curve[e.curve.len() - 1]];
            let (Some(a), Some(b)) = (on(tips[0]), on(tips[1])) else {
                continue;
            };
            let looped = a == b && e.curve.len() >= 8;
            for (which, node) in [(0, a), (1, b)] {
                let wide = e.marks[which]
                    .as_ref()
                    .and_then(|m| marks.get(m))
                    .map_or(0.0, |m| m.1 * e.stroke);
                ends.push((node, tips[which], wide, looped));
                if !looped || wide == 0.0 {
                    continue;
                }
                let tip = tips[which];
                let back = if which == 0 {
                    e.curve[6]
                } else {
                    e.curve[e.curve.len() - 7]
                };
                let b4 = ns[node].b;
                let (dx, dy) = (tip.0 - back.0, tip.1 - back.1);
                let side = (tip.0 - b4.0).abs() < 1.0 || (tip.0 - b4.2).abs() < 1.0;
                let slant = if side {
                    dy.abs() / dx.abs().max(1e-9)
                } else {
                    dx.abs() / dy.abs().max(1e-9)
                };
                if slant > 0.18 {
                    bad.push(format!("{name}: loop head at {tip:?} slants {slant:.2}"));
                }
            }
        }
        let loop_nodes: Vec<usize> = ends.iter().filter(|e| e.3).map(|e| e.0).collect();
        if loop_nodes.is_empty() {
            bad.push(format!("{name}: no loop found"));
        }
        for (i, a) in ends.iter().enumerate() {
            for b in &ends[i + 1..] {
                if a.0 != b.0 || !loop_nodes.contains(&a.0) {
                    continue;
                }
                let d = dist(a.1, b.1);
                let heads = a.2 > 0.0 && b.2 > 0.0 && d < a.2.max(b.2);
                let tail_on_loop_head = (a.2 == 0.0 && b.3 && b.2 > 0.0 && d < b.2)
                    || (b.2 == 0.0 && a.3 && a.2 > 0.0 && d < a.2);
                if heads || tail_on_loop_head {
                    bad.push(format!(
                        "{name}: ends at {:?} and {:?} {d:.1} apart",
                        a.1, b.1
                    ));
                }
            }
        }
    }
    assert!(bad.is_empty(), "loop heads:\n{}", bad.join("\n"));
}
