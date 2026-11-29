//! Layout size (#397): no flowchart or state fixture or gallery sample
//! grows more than 2% (and 2px) past its baseline width or height
//! (`baseline-size.txt`, rewritten by `EDGE_BASELINE_WRITE=1`) — compound
//! ranking cut short, for one, spreads nested frames out.

use mermaid_svg::render;

use crate::edge_canvas::baseline;
use crate::edge_ends::graph_sources;
use crate::svg_read::view_box;

#[test]
fn layouts_grow_no_larger() {
    let current: Vec<(String, String)> = graph_sources(&["flowchart", "state"])
        .into_iter()
        .map(|(name, src)| {
            let (w, h) = view_box(&render(&src).expect("renders"));
            (name, format!("{w:.0} {h:.0}"))
        })
        .collect();
    let base = baseline("baseline-size.txt", &current);
    let grown = |now: f64, was: f64| now > was * 1.02 + 2.0;
    let bad: Vec<String> = current
        .iter()
        .filter_map(|(name, now)| {
            let was = base.get(name)?;
            let p = |s: &str| -> Vec<f64> { s.split(' ').filter_map(|v| v.parse().ok()).collect() };
            let (n, w) = (p(now), p(was));
            let worse = n.iter().zip(&w).any(|(&a, &b)| grown(a, b));
            worse.then(|| format!("{name}: {now} (was {was})"))
        })
        .collect();
    assert!(bad.is_empty(), "layouts grown:\n{}", bad.join("\n"));
}
