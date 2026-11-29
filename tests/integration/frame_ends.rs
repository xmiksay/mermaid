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
