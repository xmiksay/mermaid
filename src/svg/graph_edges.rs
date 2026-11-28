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
        };
        for item in items {
            let Some(e) = ends(item) else {
                set.index.push(None);
                continue;
            };
            let i = set.edges.len();
            if let Some((w, h)) = label(item) {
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

/// A drawn edge label's size: the shared `draw_edge_label` box.
pub(super) fn label_size(text: &str, font_size: f64) -> Pt {
    (super::metrics::text_width(text, 7.0, font_size) + 8.0, 18.0)
}
