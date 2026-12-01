//! One graph-mode layout turned into a placement: shapes and frames from
//! the layout, every relation's route shaped, cut, spread and kept off the
//! headers.

use std::collections::HashMap;

use crate::parse::{C4BoundaryKind, C4Relation};
use crate::sugiyama::{Graph, Layout};

use super::super::outline::{Rect, Span};
use super::super::{header_min_w, BoundaryBox, Placement};
use super::ends::{ease_ends, face_offsets, snap_slivers};
use super::lanes::Lanes;
use super::legs::bow_apart;
use super::model::{Edge, Item, Model};
use super::unwind::{hugging, unwind};
use super::{frames, headers, tracks, Dir, Pt, HEADER_TEXT_X};

/// What every layout pass shares.
#[derive(Clone, Copy)]
pub(super) struct Lay<'a> {
    pub m: &'a Model<'a>,
    pub rels: &'a [C4Relation],
    pub dir: Dir,
    pub font_size: f64,
    /// Each shape's drawn size, and its size in the layout (with loop room).
    pub drawn: &'a [Pt],
    pub sizes: &'a [Pt],
    /// Relations `unwind` leaves alone.
    pub frozen: &'a [bool],
}

impl Lay<'_> {
    /// The placement `layout` gives `g` (built with `edges`), how much
    /// wider (screen space) each frame needs to be for the routes passing
    /// its header, and how much deeper each crowded gap's tracks want it, by
    /// the rank above the gap (`Graph::gap_room`).
    pub fn place(
        &self,
        g: &Graph,
        edges: &[Edge],
        layout: &Layout,
    ) -> (Placement, Vec<f64>, HashMap<usize, f64>, Moved) {
        let Lay {
            m,
            rels,
            dir,
            font_size,
            drawn,
            sizes,
            frozen,
        } = *self;
        let at = |v: usize| {
            layout
                .node_pos
                .get(&(v as u32))
                .copied()
                .unwrap_or_default()
        };
        let leaf: Vec<Rect> = (0..m.leaves.len())
            .map(|v| {
                let ((cx, cy), (w, h)) = (at(v), drawn[v]);
                (cx - w / 2.0, cy - h / 2.0, w, h)
            })
            .collect();
        let frame: Vec<Span> = (0..m.frames.len())
            .map(|c| {
                let b = layout.cluster_box.get(c).copied().flatten();
                b.map_or(Span::new(0.0, 0.0, 0.0, 0.0), |b| {
                    Span::new(b[0], b[1], b[2], b[3])
                })
            })
            .collect();
        // Header text, as `BoundaryBox::header_text` measures it on screen.
        let boxes: Vec<BoundaryBox> = m
            .frames
            .iter()
            .zip(&frame)
            .map(|(el, &f)| BoundaryBox {
                alias: el.alias.clone(),
                label: el.label.clone(),
                kind: el.boundary_kind.unwrap_or(C4BoundaryKind::Generic),
                type_text: el.boundary_type.clone(),
                rect: dir.rect(f.to_rect()),
                header_w: header_min_w(el, font_size) - 2.0 * HEADER_TEXT_X,
            })
            .collect();
        let headers: Vec<Rect> = boxes.iter().map(|b| dir.rect(b.header_text())).collect();

        let lanes = Lanes::new(g, layout, sizes);
        // Each relation's laid-out polyline, in its own direction.
        let mut polys: Vec<Option<Vec<Pt>>> = vec![None; rels.len()];
        for (k, e) in edges.iter().enumerate() {
            let (Some(pts), Some(slot)) = (layout.edge_polylines.get(k), polys.get_mut(e.rel))
            else {
                continue;
            };
            let mut pts = pts.clone();
            if e.reversed {
                pts.reverse();
            }
            *slot = Some(pts);
        }
        let ends: Vec<[Option<(usize, f64)>; 2]> = rels
            .iter()
            .map(|r| {
                [&r.from, &r.to].map(|a| match m.home.get(a.as_str()) {
                    Some(&Item::Leaf(v)) => Some((v, leaf[v].2)),
                    _ => None,
                })
            })
            .collect();
        // Left-right, a self-loop goes on an in/out face, among the ends.
        let looped = |v: usize| {
            dir.lr
                && m.leaves
                    .get(v)
                    .is_some_and(|el| rels.iter().any(|r| r.from == r.to && r.from == el.alias))
        };
        let own: Vec<[Option<usize>; 2]> =
            ends.iter().map(|e| e.map(|x| x.map(|(v, _)| v))).collect();
        let mut moved = unwind(&mut polys, &own, &leaf, &frame, (true, frozen));
        let offsets = face_offsets(&polys, &ends, looped);
        // Each laid-out relation: (its edge, its context, its polyline with
        // its ends moved to their spots on the faces).
        let mut laid: Vec<(usize, Option<usize>, Vec<Pt>)> = Vec::new();
        for (k, e) in edges.iter().enumerate() {
            let (Some(Some(pts)), Some(&(u, _))) = (polys.get(e.rel), g.edges.get(k)) else {
                continue;
            };
            let mut pts = pts.clone();
            // An end moves to its slot with the dummies straight below (or
            // above) it, so the route leaves the slot straight instead of
            // jogging back to the shape's centre line.
            // A route straight throughout splits between its two ends.
            let o = offsets.get(e.rel).copied().unwrap_or([0.0; 2]);
            let n = pts.len();
            let column = |p: &Pt, q: Option<&Pt>| q.is_some_and(|q| (p.0 - q.0).abs() < 0.5);
            let head = pts.iter().take_while(|p| column(p, pts.first())).count();
            let tail = pts
                .iter()
                .rev()
                .take_while(|p| column(p, pts.last()))
                .count();
            let (head, tail) = if head + tail > n {
                (n / 2, n - n / 2)
            } else {
                (head, tail)
            };
            for (k, p) in pts.iter_mut().enumerate() {
                if k < head {
                    p.0 += o[0];
                } else if k >= n - tail {
                    p.0 += o[1];
                }
            }
            laid.push((k, lanes.ctx(u), pts));
        }
        // Again with the ends on their spots: a run its end could not
        // reach comes back to it.
        let mut spotted: Vec<Option<Vec<Pt>>> = vec![None; rels.len()];
        for (k, _, pts) in &laid {
            if let Some(slot) = edges.get(*k).and_then(|e| spotted.get_mut(e.rel)) {
                *slot = Some(pts.clone());
            }
        }
        let spot_moved = unwind(&mut spotted, &own, &leaf, &frame, (false, frozen));
        for (m, a) in moved.iter_mut().zip(spot_moved) {
            *m |= a;
        }
        for (k, _, pts) in &mut laid {
            if let Some(Some(p)) = edges.get(*k).and_then(|e| spotted.get(e.rel)) {
                pts.clone_from(p);
            }
        }
        let mut routes: Vec<Option<Vec<Pt>>> = vec![None; rels.len()];
        // Per boundary: the relation ends cut at its frame.
        let mut cut: HashMap<usize, Vec<(usize, bool)>> = HashMap::new();
        for (k, ctx, pts) in &laid {
            let Some(e) = edges.get(*k) else { continue };
            let mut r = lanes.shape(*ctx, pts);
            for (end, item) in e.ends.iter().enumerate() {
                if let Item::Frame(c) = *item {
                    if let Some(c_r) = frames::cut(&r, frame[c], end == 1) {
                        r = c_r;
                        cut.entry(c).or_default().push((e.rel, end == 1));
                    }
                }
            }
            if let Some(slot) = routes.get_mut(e.rel) {
                *slot = Some(r);
            }
        }
        // A route's end moves along a frame's side, never off its shape.
        let may_move = |rel: usize, end: bool, p: Pt| {
            let e = edges.iter().find(|e| e.rel == rel);
            match e.map(|e| e.ends[usize::from(end)]) {
                Some(Item::Frame(c)) => frame.get(c).is_some_and(|f| {
                    p.0 >= f.x0 - 0.5 && p.0 <= f.x1 + 0.5 && p.1 >= f.y0 - 0.5 && p.1 <= f.y1 + 0.5
                }),
                _ => false,
            }
        };
        for (&c, list) in &cut {
            let h = headers[c];
            let hole = if dir.lr {
                (2, (h.1, h.1 + h.3))
            } else {
                (0, (h.0, h.0 + h.2))
            };
            frames::spread(&mut routes, frame[c], list, Some(hole), &may_move);
        }
        let screen: Vec<(Span, Rect)> = boxes
            .iter()
            .zip(&frame)
            .map(|(b, &f)| (dir.span(f), b.header_text()))
            .collect();
        let swap = |routes: &mut [Option<Vec<Pt>>]| {
            for p in routes.iter_mut().flatten().flatten() {
                *p = dir.swap(*p);
            }
        };
        swap(&mut routes);
        let shapes: Vec<Rect> = leaf.iter().map(|&r| dir.rect(r)).collect();
        let lack = headers::pass_headers(&mut routes, &screen, &shapes);
        swap(&mut routes);
        let crowded = tracks::retrack(&mut routes, |y| lanes.gap_of(y));
        // Each crowded gap by the rank above it: the deepest rank laid out
        // with the whole diagram (not inside a boundary laid out apart)
        // whose nodes sit above it.
        let mut levels: Vec<(f64, usize)> = g
            .nodes
            .iter()
            .filter(|&&v| lanes.ctx(v).is_none())
            .filter_map(|v| Some((layout.node_pos.get(v)?.1, *g.rank.get(v)?)))
            .collect();
        levels.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut crowd: HashMap<usize, f64> = HashMap::new();
        for (y, lack) in crowded {
            if let Some(&(_, r)) = levels.iter().rev().find(|l| l.0 < y) {
                let at = crowd.entry(r).or_insert(0.0);
                *at = at.max(lack);
            }
        }
        bow_apart(&mut routes, &leaf);
        let mut routes: Vec<Option<Vec<Pt>>> = routes
            .into_iter()
            .map(|r| {
                let eased = snap_slivers(ease_ends(&r?));
                Some(eased.into_iter().map(|p| dir.swap(p)).collect())
            })
            .collect();
        // Anything bowed back across a header passes it too.
        let again = headers::pass_headers(&mut routes, &screen, &shapes);
        let lack: Vec<f64> = lack.iter().zip(&again).map(|(a, b)| a.max(*b)).collect();
        // What the caller needs to check the moved routes as finally drawn.
        let at = |e: Option<(usize, f64)>| e.and_then(|(v, _)| leaf.get(v)).map(|&r| dir.rect(r));
        let check = Moved {
            own: ends.iter().map(|e| [at(e[0]), at(e[1])]).collect(),
            rims: frame.iter().map(|f| dir.rect(f.to_rect())).collect(),
            moved,
            lr: dir.lr,
        };
        let mut out = Placement {
            curved: true,
            narrow_labels: dir.lr,
            routes,
            ..Placement::default()
        };
        let mut boxes: Vec<Option<BoundaryBox>> = boxes.into_iter().map(Some).collect();
        // Declaration pre-order, which `rel::endpoint_shapes` relies on to
        // resolve duplicate aliases.
        for item in &m.order {
            match *item {
                Item::Leaf(v) => out.leaves.push(((*m.leaves[v]).clone(), dir.rect(leaf[v]))),
                Item::Frame(c) => out.boundaries.extend(boxes[c].take()),
            }
        }
        (out, lack, crowd, check)
    }
}

/// The routes `unwind` moved in one placement, with their own end shapes
/// and every frame (screen space), for `Moved::hugging`.
pub(super) struct Moved {
    own: Vec<[Option<Rect>; 2]>,
    rims: Vec<Rect>,
    moved: Vec<bool>,
    lr: bool,
}

impl Moved {
    /// Which moved routes of `out` ended up in or along a shape, in a
    /// foreign frame or on another route (`unwind::hugging`).
    pub fn hugging(&self, out: &Placement) -> Vec<bool> {
        let shapes: Vec<Rect> = out.leaves.iter().map(|(_, r)| *r).collect();
        hugging(
            &out.routes,
            (&shapes, &self.rims),
            &self.own,
            (&self.moved, self.lr),
        )
    }
}
