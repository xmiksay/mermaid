//! What the graph renderers (flowchart, state, class, ER, requirement) hand
//! the sugiyama layout about their edges, and the routes they get back:
//! each labelled edge reserves room for its label (#404) and keeps its own
//! route through it.

use std::collections::HashMap;

use crate::sugiyama::{Layout, NodeId, RouteKey};

pub(super) type Pt = (f64, f64);

/// A diagram's edges as laid out: the layout edges, the label size of each
/// labelled one (in layout space), and each diagram edge's layout index.
pub(super) struct EdgeSet {
    pub(super) edges: Vec<(NodeId, NodeId)>,
    pub(super) labels: HashMap<usize, Pt>,
    pub(super) index: Vec<Option<usize>>,
    /// Each labelled diagram edge's label size, as drawn.
    drawn: HashMap<usize, Pt>,
}

impl EdgeSet {
    /// `ends` resolves a diagram edge to its layout ends (`None`: not laid
    /// out), `label` gives its label's drawn size; `horizontal` swaps the
    /// size into the layout's top-down space.
    pub(super) fn new<T>(
        items: &[T],
        ends: impl Fn(&T) -> Option<(NodeId, NodeId)>,
        label: impl Fn(&T) -> Option<Pt>,
        horizontal: bool,
    ) -> Self {
        let mut set = EdgeSet {
            edges: Vec::new(),
            labels: HashMap::new(),
            index: Vec::with_capacity(items.len()),
            drawn: HashMap::new(),
        };
        for (k, item) in items.iter().enumerate() {
            let Some(e) = ends(item) else {
                set.index.push(None);
                continue;
            };
            let i = set.edges.len();
            if let Some((w, h)) = label(item) {
                set.drawn.insert(k, (w, h));
                set.labels
                    .insert(i, if horizontal { (h, w) } else { (w, h) });
            }
            set.edges.push(e);
            set.index.push(Some(i));
        }
        set
    }

    /// The route key of diagram edge `k`.
    pub(super) fn key(&self, layout: &Layout, k: usize) -> Option<RouteKey> {
        let i = self.index.get(k).copied().flatten()?;
        let &(u, v) = self.edges.get(i)?;
        Some(layout.route_key(i, u, v))
    }

    /// Every route, moved into screen space by `f`.
    pub(super) fn routes(
        &self,
        layout: &Layout,
        f: impl Fn(Pt) -> Pt,
    ) -> HashMap<RouteKey, Vec<Pt>> {
        layout
            .routes(&self.edges)
            .into_iter()
            .map(|(k, v)| (k, v.into_iter().map(&f).collect()))
            .collect()
    }

    /// Where the layout put diagram edge `k`'s label on its `route` (in
    /// whatever space the route is in), unless the route was rebuilt.
    pub(super) fn label_at(&self, layout: &Layout, k: usize, route: &[Pt]) -> Option<Pt> {
        let i = self.index.get(k).copied().flatten()?;
        layout.label_on(i, route)
    }
}

/// Two corners of each placed label's box: what the canvas has to hold
/// besides the nodes and curves (a self-loop's label sits past every node).
pub(super) fn label_corners(
    set: &EdgeSet,
    layout: &Layout,
    routes: &HashMap<RouteKey, Vec<Pt>>,
) -> Vec<Pt> {
    let mut out = Vec::new();
    for (&k, &(w, h)) in &set.drawn {
        let route = set.key(layout, k).and_then(|key| routes.get(&key));
        if let Some((x, y)) = route.and_then(|r| set.label_at(layout, k, r)) {
            out.extend([(x - w / 2.0, y - h / 2.0), (x + w / 2.0, y + h / 2.0)]);
        }
    }
    out
}

/// Start and end every plain self-loop route at its node's centre
/// (`centre`): renderers that clip a route's ends from its first and last
/// points, taken as the node centres, would otherwise push a loop that
/// starts on the face off its node. (A labelled loop already ends on its
/// node's middle line, on the line of its square run.)
pub(super) fn centre_loops(
    routes: &mut HashMap<RouteKey, Vec<Pt>>,
    centre: impl Fn(NodeId) -> Option<Pt>,
) {
    for (&(u, v, own), p) in routes.iter_mut() {
        let Some(c) = (u == v && own.is_none()).then(|| centre(u)).flatten() else {
            continue;
        };
        if let Some(first) = p.first_mut() {
            *first = c;
        }
        if let Some(last) = p.last_mut() {
            *last = c;
        }
    }
}

/// A drawn edge label's size: the shared `draw_edge_label` box.
pub(super) fn label_size(text: &str, font_size: f64) -> Pt {
    (super::metrics::text_width(text, 7.0, font_size) + 8.0, 18.0)
}

/// A route laid out to a node inside the box `b` (`[x0, y0, x1, y1]`), cut
/// where it first enters the box from its far end: its end at `at_end`, else
/// its start, now on the border (#397). `None` when it never enters.
pub(super) fn cut_at_box(pts: &[Pt], b: [f64; 4], at_end: bool) -> Option<Vec<Pt>> {
    let e = 1e-6;
    let inside = |p: Pt| p.0 > b[0] - e && p.0 < b[2] + e && p.1 > b[1] - e && p.1 < b[3] + e;
    let mut r = pts.to_vec();
    if !at_end {
        r.reverse();
    }
    // A route the layout already stopped on the border counts as entering.
    let i = r.windows(2).position(|w| !inside(w[0]) && inside(w[1]))?;
    let x = crate::sugiyama::box_entry(r[i], r[i + 1], b);
    r.truncate(i + 1);
    r.push(x);
    if !at_end {
        r.reverse();
    }
    Some(r)
}

/// Where a line from `p`, inside the frame `b` (`[x0, y0, x1, y1]`), leaves
/// it by the nearest of its left, right and bottom sides — its title sits
/// at the top; `None` when `p` lies outside.
pub(super) fn side_exit(b: [f64; 4], p: Pt) -> Option<Pt> {
    if !(p.0 > b[0] && p.0 < b[2] && p.1 > b[1] && p.1 < b[3]) {
        return None;
    }
    [
        (p.0 - b[0], (b[0], p.1)),
        (b[2] - p.0, (b[2], p.1)),
        (b[3] - p.1, (p.0, b[3])),
    ]
    .into_iter()
    .min_by(|a, b| a.0.total_cmp(&b.0))
    .map(|(_, q)| q)
}

/// The line from frame `inner` out to the frame `outer` holding it (#397):
/// across the narrowest gap between their left, right or bottom sides
/// (titles sit at the top), from the middle of the inner side; `None` when
/// `outer` does not hold `inner`.
pub(super) fn nested_exit(inner: [f64; 4], outer: [f64; 4]) -> Option<(Pt, Pt)> {
    let holds = outer[0] <= inner[0]
        && inner[2] <= outer[2]
        && outer[1] <= inner[1]
        && inner[3] <= outer[3];
    if !holds {
        return None;
    }
    let (cx, cy) = ((inner[0] + inner[2]) / 2.0, (inner[1] + inner[3]) / 2.0);
    [
        (inner[0] - outer[0], ((inner[0], cy), (outer[0], cy))),
        (outer[2] - inner[2], ((inner[2], cy), (outer[2], cy))),
        (outer[3] - inner[3], ((cx, inner[3]), (cx, outer[3]))),
    ]
    .into_iter()
    .min_by(|a, b| a.0.total_cmp(&b.0))
    .map(|(_, q)| q)
}

/// A loop from a frame (`[x0, y0, x1, y1]`) back to itself (#397): out of
/// its right side above the middle, round and back in below it.
pub(super) fn frame_loop(b: [f64; 4]) -> Vec<Pt> {
    let (x, cy) = (b[2], (b[1] + b[3]) / 2.0);
    let (near, far) = (12.0_f64.min((b[3] - b[1]) / 4.0), 40.0);
    vec![
        (x, cy - near),
        (x + far, cy - near - 12.0),
        (x + far, cy + near + 12.0),
        (x, cy + near),
    ]
}
