//! The diagram as one compound layered graph: every shape a node, every
//! boundary a cluster, every relation an edge.

use std::collections::HashMap;

use crate::parse::{C4Element, C4Relation};
use crate::sugiyama::{Cluster, Graph, NodeId};

use super::orient::backward_edges;
use super::ranks::Nest;

/// A placed element: a shape (its node id) or a boundary (its cluster).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum Item {
    Leaf(usize),
    Frame(usize),
}

pub(super) struct Model<'a> {
    /// Shapes; a shape's node id is its index.
    pub leaves: Vec<&'a C4Element>,
    /// Boundaries; a boundary's cluster index is its index.
    pub frames: Vec<&'a C4Element>,
    /// The cluster holding each shape and each boundary directly.
    pub leaf_in: Vec<Option<usize>>,
    pub frame_in: Vec<Option<usize>>,
    /// Every element in declaration pre-order.
    pub order: Vec<Item>,
    /// alias → its first declaration (in pre-order), as grid mode resolves
    /// relation endpoints; later duplicates are drawn but never an endpoint.
    pub home: HashMap<&'a str, Item>,
}

/// A relation laid out as layout edge `k`: which relation, whether its
/// layout edge runs against it, and the two elements it joins.
pub(super) struct Edge {
    pub rel: usize,
    pub reversed: bool,
    pub ends: [Item; 2],
}

impl<'a> Model<'a> {
    pub fn build(elements: &'a [C4Element]) -> Self {
        let mut m = Model {
            leaves: Vec::new(),
            frames: Vec::new(),
            leaf_in: Vec::new(),
            frame_in: Vec::new(),
            order: Vec::new(),
            home: HashMap::new(),
        };
        m.add(None, elements);
        m
    }

    fn add(&mut self, parent: Option<usize>, items: &'a [C4Element]) {
        for el in items {
            let item = if el.boundary_kind.is_some() {
                self.frames.push(el);
                self.frame_in.push(parent);
                Item::Frame(self.frames.len() - 1)
            } else {
                self.leaves.push(el);
                self.leaf_in.push(parent);
                Item::Leaf(self.leaves.len() - 1)
            };
            self.order.push(item);
            self.home.entry(el.alias.as_str()).or_insert(item);
            if let Item::Frame(c) = item {
                self.add(Some(c), &el.members);
            }
        }
    }

    /// Whether cluster `c` holds `item`, at any depth (a frame holds itself).
    pub fn holds(&self, c: usize, item: Item) -> bool {
        let mut at = match item {
            Item::Leaf(v) => self.leaf_in.get(v).copied().flatten(),
            Item::Frame(f) => Some(f),
        };
        // A parent always precedes its child, so the walk ends.
        while let Some(k) = at {
            if k == c {
                return true;
            }
            at = self.frame_in.get(k).copied().flatten();
        }
        false
    }

    /// Every shape inside cluster `c`, at any depth, in declaration order.
    fn members(&self, c: usize) -> Vec<usize> {
        (0..self.leaves.len())
            .filter(|&v| self.holds(c, Item::Leaf(v)))
            .collect()
    }

    /// The cluster directly holding `item`.
    fn parent(&self, item: Item) -> Option<usize> {
        match item {
            Item::Leaf(v) => self.leaf_in.get(v).copied().flatten(),
            Item::Frame(f) => self.frame_in.get(f).copied().flatten(),
        }
    }

    /// The item directly inside cluster `c` (the root for `None`) that is
    /// or holds `item`.
    fn item_in(&self, c: Option<usize>, mut item: Item) -> Option<Item> {
        for _ in 0..=self.frames.len() {
            let p = self.parent(item);
            if p == c {
                return Some(item);
            }
            item = Item::Frame(p?);
        }
        None
    }

    /// Which edges to lay out reversed, decided level by level as each
    /// boundary sees them: an edge between two members of a cluster is an
    /// edge between the two items directly inside it that hold them, so
    /// every relation between two boundaries runs the same way and each
    /// boundary keeps together along the flow (`orient::backward_edges`).
    fn orient(&self, edges: &[Edge]) -> Vec<bool> {
        // Per level (cluster, `None` the root): (its items' edge, layout edge).
        type Level = Vec<((Item, Item), usize)>;
        let mut levels: HashMap<Option<usize>, Level> = HashMap::new();
        for (k, e) in edges.iter().enumerate() {
            let [a, b] = e.ends;
            let mut c = self.parent(a);
            while let Some(f) = c {
                if self.holds(f, b) {
                    break;
                }
                c = self.frame_in.get(f).copied().flatten();
            }
            if let (Some(x), Some(y)) = (self.item_in(c, a), self.item_in(c, b)) {
                levels.entry(c).or_default().push(((x, y), k));
            }
        }
        let mut back = vec![false; edges.len()];
        for level in levels.values() {
            // Items numbered in declaration order, which breaks ties.
            let mut items: Vec<Item> = level.iter().flat_map(|&((x, y), _)| [x, y]).collect();
            items.sort_by_key(|it| self.order.iter().position(|o| o == it));
            items.dedup();
            let at = |it: Item| items.iter().position(|&i| i == it).unwrap_or(0);
            let pairs: Vec<(usize, usize)> =
                level.iter().map(|&((x, y), _)| (at(x), at(y))).collect();
            for (&(_, k), b) in level.iter().zip(backward_edges(items.len(), &pairs)) {
                if let Some(slot) = back.get_mut(k) {
                    *slot = b;
                }
            }
        }
        back
    }

    /// The two elements relation `r` joins, when it is laid out at all: both
    /// ends declared and distinct, neither holding the other (a boundary
    /// and its own member are joined across the frame by
    /// `rel_route::enclosure_route`).
    pub fn ends(&self, r: &C4Relation) -> Option<[Item; 2]> {
        let (a, b) = (
            *self.home.get(r.from.as_str())?,
            *self.home.get(r.to.as_str())?,
        );
        let encloses = |x: Item, y: Item| matches!(x, Item::Frame(c) if self.holds(c, y));
        (a != b && !encloses(a, b) && !encloses(b, a)).then_some([a, b])
    }

    /// The graph to lay out: `sizes` per shape node, `clusters` per
    /// boundary. Each relation between two laid-out ends is one edge; an
    /// end on a boundary is laid out to a member standing in for it (one no
    /// other member links to that end, as upstream picks it) and cut at the
    /// frame afterwards. It keeps its dummies inside the frame (unlike a
    /// flowchart edge to a subgraph): left to the layout's cut, a route
    /// meeting the frame from beside it would run straight across the
    /// layers between, through their shapes. A boundary without any shape
    /// gets an invisible point node to hold its frame.
    pub fn graph(
        &self,
        rels: &[C4Relation],
        sizes: Vec<(f64, f64)>,
        clusters: Vec<Cluster>,
    ) -> (Graph, Vec<Edge>) {
        let mut node_size: HashMap<NodeId, (f64, f64)> = sizes
            .into_iter()
            .enumerate()
            .map(|(v, s)| (v as NodeId, s))
            .collect();
        let mut clusters = clusters;
        let mut next = self.leaves.len();
        for (v, c) in self.leaf_in.iter().enumerate() {
            if let Some(cl) = c.and_then(|c| clusters.get_mut(c)) {
                cl.nodes.push(v as NodeId);
            }
        }
        let mut node_in: Vec<Option<usize>> = self.leaf_in.clone();
        let mut stand_in: Vec<Option<usize>> = (0..self.frames.len())
            .map(|c| self.members(c).first().copied())
            .collect();
        for (c, s) in stand_in.iter_mut().enumerate() {
            if s.is_some() {
                continue;
            }
            // An empty boundary still gets a frame, held by a point.
            node_size.insert(next as NodeId, (1.0, 1.0));
            if let Some(cl) = clusters.get_mut(c) {
                cl.nodes.push(next as NodeId);
            }
            *s = Some(next);
            node_in.push(Some(c));
            next += 1;
        }
        let laid: Vec<(usize, [Item; 2])> = rels
            .iter()
            .enumerate()
            .filter_map(|(i, r)| Some((i, self.ends(r)?)))
            .collect();
        let node = |item: Item, into: bool| -> Option<usize> {
            match item {
                Item::Leaf(v) => Some(v),
                Item::Frame(c) => {
                    let ms = self.members(c);
                    let linked = |m: usize| {
                        laid.iter().any(|&(_, [a, b])| {
                            let (near, far) = if into { (b, a) } else { (a, b) };
                            near == Item::Leaf(m) && self.holds(c, far)
                        })
                    };
                    ms.iter()
                        .copied()
                        .find(|&m| !linked(m))
                        .or(stand_in.get(c).copied().flatten())
                }
            }
        };
        let mut edges: Vec<(usize, usize)> = Vec::new();
        let mut out: Vec<Edge> = Vec::new();
        for &(rel, [a, b]) in &laid {
            let (Some(u), Some(v)) = (node(a, false), node(b, true)) else {
                continue;
            };
            if u == v {
                continue;
            }
            edges.push((u, v));
            out.push(Edge {
                rel,
                reversed: false,
                ends: [a, b],
            });
        }
        for (k, back) in self.orient(&out).into_iter().enumerate() {
            if back {
                edges[k] = (edges[k].1, edges[k].0);
                out[k].reversed = true;
            }
        }
        let nest = Nest {
            node_in,
            frame_in: self.frame_in.clone(),
        };
        let rank = nest
            .ranks(&edges)
            .into_iter()
            .map(|(v, r)| (v as NodeId, r))
            .collect();
        let g = Graph {
            nodes: (0..next as NodeId).collect(),
            edges: edges
                .into_iter()
                .map(|(u, v)| (u as NodeId, v as NodeId))
                .collect(),
            node_size,
            clusters,
            rank,
            ..Graph::default()
        };
        (g, out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse::{C4BoundaryKind, C4ElementKind, C4RelDirection};

    fn el(alias: &str, members: Option<Vec<C4Element>>) -> C4Element {
        C4Element {
            kind: C4ElementKind::Container,
            alias: alias.into(),
            label: alias.into(),
            descr: None,
            technology: None,
            sprite: None,
            tags: None,
            link: None,
            external: false,
            boundary_alias: None,
            boundary_label: None,
            boundary_kind: members.as_ref().map(|_| C4BoundaryKind::Container),
            boundary_type: None,
            members: members.unwrap_or_default(),
        }
    }

    fn rel(from: &str, to: &str) -> C4Relation {
        C4Relation {
            from: from.into(),
            to: to.into(),
            label: String::new(),
            technology: None,
            sprite: None,
            tags: None,
            link: None,
            direction: C4RelDirection::Default,
            bidirectional: false,
            reversed: false,
        }
    }

    /// `outer { inner { a } b }`, `c` at the root, and an empty `e`.
    fn sample() -> Vec<C4Element> {
        vec![
            el(
                "outer",
                Some(vec![el("inner", Some(vec![el("a", None)])), el("b", None)]),
            ),
            el("c", None),
            el("e", Some(vec![])),
        ]
    }

    #[test]
    fn elements_nest_and_relations_join_what_they_name() {
        let els = sample();
        let m = Model::build(&els);
        // Frames: 0 outer, 1 inner, 2 e; leaves: 0 a, 1 b, 2 c.
        assert_eq!(m.home.get("a"), Some(&Item::Leaf(0)));
        assert_eq!(m.home.get("inner"), Some(&Item::Frame(1)));
        assert!(m.holds(0, Item::Leaf(0)) && m.holds(0, Item::Frame(1)));
        assert!(!m.holds(1, Item::Leaf(1)));
        assert_eq!(m.ends(&rel("a", "c")), Some([Item::Leaf(0), Item::Leaf(2)]));
        assert_eq!(m.ends(&rel("a", "a")), None, "a self-relation is a loop");
        assert_eq!(m.ends(&rel("outer", "a")), None, "drawn across the frame");
        assert_eq!(m.ends(&rel("a", "inner")), None);
        assert_eq!(m.ends(&rel("a", "ghost")), None);
        assert!(m.ends(&rel("inner", "b")).is_some(), "siblings");
    }

    #[test]
    fn a_boundary_end_is_laid_out_to_a_member() {
        let els = sample();
        let m = Model::build(&els);
        let clusters = vec![Cluster::default(); 3];
        let rels = [rel("c", "outer"), rel("b", "a"), rel("e", "c")];
        let (g, edges) = m.graph(&rels, vec![(10.0, 10.0); 3], clusters);
        // `b` links into `a`, so `b` stands in for `outer` as a target.
        assert_eq!(g.edges[0], (2, 1));
        // The empty boundary holds a point node of its own.
        assert_eq!(g.nodes.len(), 4);
        assert_eq!(g.clusters[2].nodes, vec![3]);
        assert_eq!(g.edges[2], (3, 2));
        assert_eq!(edges.len(), 3);
        assert!(edges.iter().all(|e| !e.reversed));
        assert_eq!(g.clusters[0].nodes, vec![1], "b directly; a is inner's");
        assert_eq!(g.clusters[1].nodes, vec![0]);
    }

    #[test]
    fn duplicate_aliases_resolve_to_the_first_declaration() {
        // #396 B1: a member reusing its boundary's alias used to loop forever.
        let els = vec![el("y", None), el("x", Some(vec![el("x", None)]))];
        let m = Model::build(&els);
        assert_eq!(m.home.get("x"), Some(&Item::Frame(0)));
        assert_eq!(
            m.ends(&rel("y", "x")),
            Some([Item::Leaf(0), Item::Frame(0)])
        );
    }
}
