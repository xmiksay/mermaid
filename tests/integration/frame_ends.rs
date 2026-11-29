//! Edge ends on frames (#397): no two edges' ends (heads or tails, loops'
//! included) meet one frame within `END_GAP` of each other, over every
//! flowchart and state fixture and gallery sample.

use mermaid_svg::render;

use crate::frames_more::{all_frames, gate, Rect};
use crate::svg_read::{drawn, Pt};

/// The least distance between two ends on one frame.
const END_GAP: f64 = 12.0;

/// Whether `p` lies on the border of `f`.
fn on_border(f: Rect, p: Pt) -> bool {
    let within = p.0 > f.0 - 1.5 && p.0 < f.2 + 1.5 && p.1 > f.1 - 1.5 && p.1 < f.3 + 1.5;
    let near = [(p.0 - f.0), (f.2 - p.0), (p.1 - f.1), (f.3 - p.1)]
        .iter()
        .any(|d| d.abs() < 1.5);
    within && near
}

/// `ends k and j on one frame Npx apart` for each pair of edge ends on one
/// frame's border closer than `END_GAP`.
pub(crate) fn crowded_frame_ends(svg: &str) -> Vec<String> {
    let ends: Vec<(usize, Pt)> = drawn(svg)
        .iter()
        .enumerate()
        .flat_map(|(i, d)| {
            let (a, b) = (d.raw[0], d.raw[d.raw.len() - 1]);
            [(i, a), (i, b)]
        })
        .collect();
    let mut out = Vec::new();
    for f in all_frames(svg) {
        let on: Vec<&(usize, Pt)> = ends.iter().filter(|(_, p)| on_border(f, *p)).collect();
        for (x, a) in on.iter().enumerate() {
            for b in &on[x + 1..] {
                let d = (a.1 .0 - b.1 .0).hypot(a.1 .1 - b.1 .1);
                if d < END_GAP {
                    out.push(format!(
                        "ends of {} and {} on one frame {d:.0}px apart",
                        a.0, b.0
                    ));
                }
            }
        }
    }
    out
}

#[test]
fn ends_on_a_frame_keep_apart() {
    gate(&["flowchart", "state"], "crowded frame ends", |src| {
        crowded_frame_ends(&render(src).expect("renders"))
    });
}

/// The gate sees nested loops' ends 10px apart on a frame's side, as c06
/// had them before #397's round 5, and not ends 18px apart.
#[test]
fn frame_end_gate_reports_crowded_loop_ends() {
    let svg = |near: [f64; 2]| {
        let c = 143.0;
        let path = |n: f64, far: f64| {
            format!(
                "<path d=\"M174 {} L{far} {} L{far} {} L174 {}\" fill=\"none\" stroke-width=\"1.5\"/>",
                c - n, c - n, c + n, c + n
            )
        };
        format!(
            "<svg viewBox=\"0 0 400 300\"><defs></defs>\
             <rect x=\"24\" y=\"24\" width=\"150\" height=\"240\" fill=\"#ffffde\" stroke=\"#aaaa33\" stroke-width=\"1\" rx=\"6\"/>{}{}</svg>",
            path(near[0], 210.0),
            path(near[1], 260.0)
        )
    };
    assert_eq!(crowded_frame_ends(&svg([12.0, 22.0])).len(), 2);
    assert!(crowded_frame_ends(&svg([12.0, 30.0])).is_empty());
}

/// Whether segments `a`–`b` and `c`–`d` cross.
fn cross(a: Pt, b: Pt, c: Pt, d: Pt) -> bool {
    let side = |p: Pt, q: Pt, r: Pt| (q.0 - p.0) * (r.1 - p.1) - (q.1 - p.1) * (r.0 - p.0);
    let (d1, d2) = (side(c, d, a), side(c, d, b));
    let (d3, d4) = (side(a, b, c), side(a, b, d));
    d1 * d2 < 0.0 && d3 * d4 < 0.0
}

/// `edges k and j cross` for an edge to or from a subgraph that crosses
/// another between the same ends or their members — the two laid out on
/// one pair of stand-ins (#397) — or runs within 2px of it, away from
/// any end they share.
pub(crate) fn stand_in_crossings(src: &str) -> Vec<String> {
    let Ok(mermaid_svg::Diagram::Flowchart(d)) = mermaid_svg::parse(src) else {
        return Vec::new();
    };
    stand_in_crossings_in(&d, &render(src).expect("renders"))
}

fn stand_in_crossings_in(d: &mermaid_svg::ast::FlowchartDiagram, svg: &str) -> Vec<String> {
    let lines = drawn(svg);
    if lines.len() != d.edges.len() {
        return Vec::new();
    }
    let ms = crate::frames::members(d);
    let node = |id: &str| d.nodes.iter().position(|n| n.id == id);
    let covers = |a: &str, b: &str| {
        a == b
            || d.subgraphs
                .iter()
                .position(|s| s.id == a)
                .is_some_and(|s| node(b).is_some_and(|n| ms[s].contains(&n)))
    };
    let framed = |id: &str| node(id).is_none();
    let mut out = Vec::new();
    for (i, e) in d.edges.iter().enumerate() {
        if e.from == e.to || !(framed(&e.from) || framed(&e.to)) {
            continue;
        }
        for (j, f) in d.edges.iter().enumerate() {
            if i == j || !covers(&e.from, &f.from) || !covers(&e.to, &f.to) {
                continue;
            }
            let (li, lj) = (&lines[i], &lines[j]);
            let ends = |l: &crate::svg_read::Drawn| [l.raw[0], l.raw[l.raw.len() - 1]];
            let dist = |p: Pt, q: Pt| (p.0 - q.0).hypot(p.1 - q.1);
            // Ends the two share (a fan's, on one node) are where they may
            // meet.
            let shared: Vec<Pt> = ends(li)
                .into_iter()
                .filter(|&p| ends(lj).iter().any(|&q| dist(p, q) < 12.0))
                .collect();
            // A fan runs together a little way from its shared end.
            let near = |p: Pt| shared.iter().any(|&q| dist(p, q) < 40.0);
            let hit = li.curve.windows(2).any(|a| {
                !near(a[0])
                    && lj.curve.windows(2).any(|b| {
                        !near(b[0]) && (cross(a[0], a[1], b[0], b[1]) || dist(a[0], b[0]) < 2.0)
                    })
            });
            if hit {
                out.push(format!("edges {i} and {j} cross"));
            }
        }
    }
    out
}

#[test]
fn a_subgraph_edge_runs_beside_its_stand_ins_edge() {
    gate(
        &["flowchart"],
        "subgraph edges crossing their stand-ins' edge",
        stand_in_crossings,
    );
}

/// The gate sees review 5's r11: the subgraph edge starting on its
/// stand-ins' edge and ending across it; and not the two side by side.
#[test]
fn stand_in_gate_reports_r11s_crossing() {
    let src =
        "flowchart TD\n subgraph F\n ui\n end\n subgraph B\n svc\n end\n F --> B\n ui --> svc";
    let Ok(mermaid_svg::Diagram::Flowchart(d)) = mermaid_svg::parse(src) else {
        panic!("parses");
    };
    let svg = |rest: &str| {
        format!(
            "<svg viewBox=\"0 0 400 300\"><defs></defs>\
             <path d=\"{rest}\" fill=\"none\" stroke-width=\"1.5\"/>\
             <path d=\"M165.4 110L171.2 119.5C177 129 188.6 148 178.4 165.3C168.1 182.7 135.9 198.3 119.8 206.5C103.8 214.7 103.8 230.7 103.8 238\" fill=\"none\" stroke-width=\"1.5\"/></svg>"
        )
    };
    let old = "M181.3 138L168.4 141.3C155.4 144.7 129.6 151.3 116.7 156.2C103.8 161 103.8 173 93.1 177.8C82.5 182.7 61.3 189.3 50.6 192.7L40 196";
    assert_eq!(stand_in_crossings_in(&d, &svg(old)).len(), 1);
    let beside = "M120 138L110 150C100 160 100 175 80 185L60 196";
    assert!(stand_in_crossings_in(&d, &svg(beside)).is_empty());
}
