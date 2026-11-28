//! Edge ends that share a node (#404): two edges leaving one point do not
//! run doubled, a hair apart, for a long stretch; and ends on one node do
//! not cross each other right by it.

use mermaid_svg::render;

use crate::edge_ends::graph_sources;
use crate::svg_read::{drawn, node_at, nodes, Drawn, Pt};

/// Stretch near the shared point that may run close (the ends coincide).
const FREE: f64 = 20.0;
/// Closer than this, two edges read as one doubled line.
const DOUBLED: f64 = 6.0;
/// How long a close stretch must be to count.
const STRETCH: f64 = 30.0;
/// How far from their node two ends are checked for crossings.
const NEAR: f64 = 30.0;

fn dist(a: Pt, b: Pt) -> f64 {
    (a.0 - b.0).hypot(a.1 - b.1)
}

/// The curve as a walk from end `which`, with each point's arc length.
fn from_end(e: &Drawn, which: usize) -> Vec<(f64, Pt)> {
    let pts: Vec<Pt> = if which == 0 {
        e.curve.clone()
    } else {
        e.curve.iter().rev().copied().collect()
    };
    let mut s = 0.0;
    let mut out = Vec::with_capacity(pts.len());
    for (i, &p) in pts.iter().enumerate() {
        if i > 0 {
            s += dist(pts[i - 1], p);
        }
        out.push((s, p));
    }
    out
}

fn seg_dist(p: Pt, a: Pt, b: Pt) -> f64 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let l2 = dx * dx + dy * dy;
    let t = if l2 < 1e-12 {
        0.0
    } else {
        (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / l2).clamp(0.0, 1.0)
    };
    dist(p, (a.0 + dx * t, a.1 + dy * t))
}

fn to_curve(p: Pt, c: &[Pt]) -> f64 {
    c.windows(2)
        .map(|w| seg_dist(p, w[0], w[1]))
        .fold(f64::INFINITY, f64::min)
}

/// Pairs of edges whose bare ends share one point and that then run within
/// `DOUBLED` of each other for `STRETCH` past the first `FREE` px.
pub(crate) fn doubled(svg: &str) -> Vec<(usize, usize)> {
    let es = drawn(svg);
    let ns = nodes(svg);
    let pair = |e: &Drawn| {
        let mut p = [node_at(&ns, e.raw[0]), node_at(&ns, e.raw[e.raw.len() - 1])];
        p.sort();
        p
    };
    let mut out = Vec::new();
    for i in 0..es.len() {
        for j in i + 1..es.len() {
            let (a, b) = (&es[i], &es[j]);
            let ends = |e: &Drawn| [e.curve[0], e.curve[e.curve.len() - 1]];
            let (ea, eb) = (ends(a), ends(b));
            // Parallel edges (between the same two points, or the same two
            // nodes: one route drawn more than once) are another matter.
            let same_nodes = pair(a) == pair(b) && pair(a).iter().all(Option::is_some);
            let both = same_nodes
                || (dist(ea[0], eb[0]) < 1.0 && dist(ea[1], eb[1]) < 1.0)
                || (dist(ea[0], eb[1]) < 1.0 && dist(ea[1], eb[0]) < 1.0);
            if both {
                continue;
            }
            for (wa, &pa) in ea.iter().enumerate() {
                for (wb, &pb) in eb.iter().enumerate() {
                    // Fan-ins meet in one arrowhead by design (as upstream).
                    let bare = a.marks[wa].is_none() && b.marks[wb].is_none();
                    if dist(pa, pb) >= 1.0 || !bare {
                        continue;
                    }
                    let other: Vec<Pt> = from_end(b, wb).into_iter().map(|q| q.1).collect();
                    let mut run = 0.0;
                    let mut last: Option<f64> = None;
                    for (s, p) in from_end(a, wa) {
                        if s < FREE {
                            continue;
                        }
                        if to_curve(p, &other) < DOUBLED {
                            run += last.map_or(0.0, |l| s - l);
                            last = Some(s);
                        } else {
                            run = 0.0;
                            last = None;
                        }
                        if run >= STRETCH {
                            out.push((i, j));
                            break;
                        }
                    }
                }
            }
        }
    }
    out
}

fn cross(a: Pt, b: Pt, c: Pt, d: Pt) -> bool {
    let o = |p: Pt, q: Pt, r: Pt| (q.0 - p.0) * (r.1 - p.1) - (q.1 - p.1) * (r.0 - p.0);
    let (d1, d2) = (o(c, d, a), o(c, d, b));
    let (d3, d4) = (o(a, b, c), o(a, b, d));
    d1 * d2 < 0.0 && d3 * d4 < 0.0
}

/// Distance from `p` to the box `b`.
fn to_box(p: Pt, b: (f64, f64, f64, f64)) -> f64 {
    let dx = (b.0 - p.0).max(p.0 - b.2).max(0.0);
    let dy = (b.1 - p.1).max(p.1 - b.3).max(0.0);
    dx.hypot(dy)
}

/// Pairs of ends on one node, tips 1px or more apart, whose curves cross
/// within `NEAR` px of the node.
pub(crate) fn crossing_ends(svg: &str) -> Vec<(usize, usize)> {
    let es = drawn(svg);
    let ns = nodes(svg);
    let tips: Vec<[Option<usize>; 2]> = es
        .iter()
        .map(|e| [node_at(&ns, e.raw[0]), node_at(&ns, e.raw[e.raw.len() - 1])])
        .collect();
    let mut out = Vec::new();
    for i in 0..es.len() {
        for j in i + 1..es.len() {
            for wa in 0..2 {
                for wb in 0..2 {
                    let (Some(n), Some(m)) = (tips[i][wa], tips[j][wb]) else {
                        continue;
                    };
                    let tip = |e: &Drawn, w: usize| {
                        if w == 0 {
                            e.curve[0]
                        } else {
                            e.curve[e.curve.len() - 1]
                        }
                    };
                    if n != m || dist(tip(&es[i], wa), tip(&es[j], wb)) < 1.0 {
                        continue;
                    }
                    let b = ns[n].b;
                    let near = |e: &Drawn| -> Vec<(Pt, Pt)> {
                        e.curve
                            .windows(2)
                            .filter(|s| to_box(s[0], b) <= NEAR || to_box(s[1], b) <= NEAR)
                            .map(|s| (s[0], s[1]))
                            .collect()
                    };
                    let (a, c) = (near(&es[i]), near(&es[j]));
                    if a.iter()
                        .any(|s| c.iter().any(|t| cross(s.0, s.1, t.0, t.1)))
                    {
                        out.push((i, j));
                    }
                }
            }
        }
    }
    out
}

/// The fans the issue names and the plain fans run no doubled lines, and
/// their ends do not cross by their node. (manyk is left to the baseline:
/// seven runs of markers cannot fit on its face, so its ends group by kind,
/// as on master.)
#[test]
fn named_fans_are_clean() {
    let names = [
        "labels",
        "td-fanout",
        "fan",
        "lr-fanout",
        "rl-fan",
        "bt-fan",
        "rl",
        "circ5",
        "rhombus-wide",
    ];
    let mut bad = Vec::new();
    for name in names {
        let svg = render(&crate::svg_read::fixture(name)).expect("renders");
        let (d, c) = (doubled(&svg), crossing_ends(&svg));
        if !d.is_empty() || !c.is_empty() {
            bad.push(format!("{name}: doubled {d:?}, crossing {c:?}"));
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// Over every flowchart and state fixture and sample, doubled lines and
/// ends crossing by their node never exceed `baseline-fans.txt`
/// (`doubled,crossing`).
#[test]
fn flowchart_fans_stay_apart() {
    let current: Vec<(String, String)> = graph_sources(&["flowchart", "state"])
        .into_iter()
        .map(|(name, src)| {
            let svg = render(&src).unwrap_or_else(|e| panic!("{name}: {e}"));
            (
                name,
                format!("{},{}", doubled(&svg).len(), crossing_ends(&svg).len()),
            )
        })
        .collect();
    let base = crate::edge_canvas::baseline("baseline-fans.txt", &current);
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
            bad.push(format!("{name}: doubled,crossing {now} (was {w:?})"));
        }
    }
    assert!(bad.is_empty(), "fan regressions:\n{}", bad.join("\n"));
}
