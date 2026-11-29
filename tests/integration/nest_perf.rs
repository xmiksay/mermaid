//! Nesting stays cheap (#397): frames nested eight deep, each with edges
//! into and out of it, lay out in well under a second (they once took
//! time exponential in the depth).

use std::time::{Duration, Instant};

use mermaid_svg::render;

/// Subgraphs nested `depth` deep, each a five-node chain linked to the next
/// level and to nodes outside.
fn deep_flowchart(depth: usize) -> String {
    let mut src = String::from("flowchart TD\n");
    for d in 0..depth {
        src += &format!("subgraph S{d}[Level {d}]\n");
        for i in 0..4 {
            src += &format!("n{d}_{i} --> n{d}_{}\n", i + 1);
        }
    }
    src += &"end\n".repeat(depth);
    for d in 0..depth - 1 {
        src += &format!(
            "n{d}_4 --> n{n}_0\nout{d} --> n{n}_2\nn{n}_3 --> back{d}\n",
            n = d + 1
        );
    }
    src
}

/// State composites nested `depth` deep, each entered from its parent and
/// linked back out across levels.
fn deep_states(depth: usize) -> String {
    let mut src = String::from("stateDiagram-v2\n[*] --> A0\n");
    for d in 0..depth {
        src += &format!("state A{d} {{\n[*] --> x{d}\nx{d} --> y{d}\n");
    }
    for d in (0..depth).rev() {
        src += "}\n";
        if d > 0 {
            src += &format!("y{} --> A{d}\n", d - 1);
        }
    }
    for d in 1..depth {
        src += &format!("y{d} --> x{}\n", d - 1);
    }
    src
}

fn timed(src: &str) -> Duration {
    let t = Instant::now();
    render(src).expect("renders");
    t.elapsed()
}

#[test]
fn deep_nesting_lays_out_fast() {
    // Generous for a debug build on a busy machine; the exponential
    // version took minutes at this depth.
    let limit = Duration::from_secs(2);
    let flow = timed(&deep_flowchart(8));
    let state = timed(&deep_states(8));
    assert!(flow < limit, "flowchart nested 8 deep: {flow:?}");
    assert!(state < limit, "state composites nested 8 deep: {state:?}");
}
