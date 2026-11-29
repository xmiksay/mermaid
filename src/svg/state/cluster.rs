//! Composite states as layout clusters (#397): frames that hold their
//! states and no other, parallel regions stacked along the flow, and the
//! state a transition to a composite is laid out to.

use std::collections::{HashMap, HashSet};

use crate::parse::{StateDiagram, StateTransition};
use crate::sugiyama::{Cluster, NodeId};

use super::composite::REGION_GAP;

/// How a region's frame (never drawn) pads its states: half a region gap,
/// so the divider between two regions has room either side.
const REGION_PAD: f64 = REGION_GAP / 2.0;

/// A dashed divider between two stacked parallel regions: across the frame
/// at `y` (`true`), or down it at `x`.
pub(super) type Divider = (bool, f64);

/// The composites as layout clusters (#397): one per composite, plus one
/// per region of a composite with parallel regions, which stack along the
/// flow (layout-only edges run from each region's last states to the next
/// one's first).
pub(super) struct Composites<'d> {
    d: &'d StateDiagram,
    ids: &'d HashMap<String, NodeId>,
    index: HashMap<&'d str, usize>,
    parent: Vec<Option<usize>>,
    /// Per composite: the laid-out states it holds, nested ones included.
    members: Vec<HashSet<NodeId>>,
    /// Per composite with parallel regions: each region's states, nested
    /// ones included, and its cluster index.
    regions: Vec<Vec<(HashSet<NodeId>, usize)>>,
}

impl<'d> Composites<'d> {
    pub(super) fn new(d: &'d StateDiagram, ids: &'d HashMap<String, NodeId>) -> Self {
        let index: HashMap<&str, usize> = d
            .composites
            .iter()
            .enumerate()
            .map(|(i, c)| (c.id.as_str(), i))
            .collect();
        let mut parent = vec![None; d.composites.len()];
        for (i, c) in d.composites.iter().enumerate() {
            for child in c.regions.iter().flatten() {
                if let Some(&k) = index.get(child.as_str()) {
                    if k != i && parent[k].is_none() {
                        parent[k] = Some(i);
                    }
                }
            }
        }
        let mut me = Composites {
            d,
            ids,
            index,
            parent,
            members: Vec::new(),
            regions: Vec::new(),
        };
        me.members = (0..d.composites.len())
            .map(|i| me.held(d.composites[i].regions.iter().flatten()))
            .collect();
        let mut next = d.composites.len();
        me.regions = d
            .composites
            .iter()
            .map(|c| {
                if c.regions.len() < 2 {
                    return Vec::new();
                }
                c.regions
                    .iter()
                    .map(|r| {
                        next += 1;
                        (me.held(r.iter()), next - 1)
                    })
                    .collect()
            })
            .collect();
        me
    }

    /// The laid-out states among `ids`, descending into nested composites.
    fn held<'a>(&self, ids: impl Iterator<Item = &'a String>) -> HashSet<NodeId> {
        let mut out = HashSet::new();
        let mut stack: Vec<&str> = ids.map(String::as_str).collect();
        let mut seen = HashSet::new();
        while let Some(id) = stack.pop() {
            if !seen.insert(id) {
                continue;
            }
            match self.index.get(id) {
                Some(&k) => stack.extend(
                    self.d.composites[k]
                        .regions
                        .iter()
                        .flatten()
                        .map(String::as_str),
                ),
                None => out.extend(self.ids.get(id).copied()),
            }
        }
        out
    }

    /// The layout clusters: the composites in order, then the regions.
    /// `pad` is a composite's padding in layout space (title band
    /// included), `min` its least size for the title.
    pub(super) fn clusters(
        &self,
        pad: [f64; 4],
        min: impl Fn(usize) -> (f64, f64),
    ) -> Vec<Cluster> {
        let n = self.d.composites.len();
        let region_of = |k: usize| {
            // The region cluster of composite `p` holding composite `k`.
            let p = self.parent[k]?;
            let id = self.d.composites[k].id.as_str();
            let r = self.d.composites[p]
                .regions
                .iter()
                .position(|r| r.iter().any(|c| c == id))?;
            self.regions[p].get(r).map(|x| x.1)
        };
        let mut out: Vec<Cluster> = (0..n)
            .map(|k| Cluster {
                parent: region_of(k).or(self.parent[k]),
                nodes: if self.regions[k].is_empty() {
                    self.direct(self.d.composites[k].regions.iter().flatten())
                } else {
                    Vec::new()
                },
                pad,
                min: min(k),
                ..Cluster::default()
            })
            .collect();
        for (k, regions) in self.regions.iter().enumerate() {
            for (r, region) in self.d.composites[k].regions.iter().zip(regions) {
                debug_assert_eq!(out.len(), region.1);
                out.push(Cluster {
                    parent: Some(k),
                    nodes: self.direct(r.iter()),
                    pad: [REGION_PAD; 4],
                    ..Cluster::default()
                });
            }
        }
        out
    }

    fn direct<'a>(&self, ids: impl Iterator<Item = &'a String>) -> Vec<NodeId> {
        ids.filter(|id| !self.index.contains_key(id.as_str()))
            .filter_map(|id| self.ids.get(id).copied())
            .collect()
    }

    /// Layout-only edges stacking each composite's regions along the flow:
    /// from every state of a region nothing in it follows, to every state
    /// of the next nothing in that one precedes (every state, when a cycle
    /// leaves none).
    pub(super) fn stacking(&self) -> Vec<(NodeId, NodeId)> {
        let ends = |m: &HashSet<NodeId>, out: bool| -> Vec<NodeId> {
            let mut v: Vec<NodeId> = m
                .iter()
                .copied()
                .filter(|&u| {
                    !self.d.transitions.iter().any(|t| {
                        let (a, b) = (self.ids.get(&t.from), self.ids.get(&t.to));
                        let (near, far) = if out { (a, b) } else { (b, a) };
                        near == Some(&u) && far.is_some_and(|f| *f != u && m.contains(f))
                    })
                })
                .collect();
            // A region that is all one cycle has no such state: all of it.
            if v.is_empty() {
                v = m.iter().copied().collect();
            }
            v.sort_unstable();
            v
        };
        let mut out = Vec::new();
        for regions in &self.regions {
            for pair in regions.windows(2) {
                for a in ends(&pair[0].0, true) {
                    for b in ends(&pair[1].0, false) {
                        out.push((a, b));
                    }
                }
            }
        }
        out
    }

    fn rep(&self, k: usize, into: bool) -> Option<NodeId> {
        let ms = &self.members[k];
        let mut order: Vec<NodeId> = ms.iter().copied().collect();
        order.sort_unstable();
        let free = |m: NodeId| {
            !self.d.transitions.iter().any(|t| {
                let (a, b) = (self.ids.get(&t.from), self.ids.get(&t.to));
                let (near, far) = if into { (b, a) } else { (a, b) };
                near == Some(&m) && far.is_some_and(|f| *f != m && ms.contains(f))
            })
        };
        order
            .iter()
            .copied()
            .find(|&m| free(m))
            .or(order.first().copied())
    }

    fn within(&self, mut inner: usize, outer: usize) -> bool {
        for _ in 0..=self.parent.len() {
            if inner == outer {
                return true;
            }
            match self.parent[inner] {
                Some(p) => inner = p,
                None => return false,
            }
        }
        false
    }

    /// The ends transition `t` is laid out between: a composite end stands
    /// for one of its states (the route is cut at its frame); `None` when an
    /// end lies inside the composite the other names.
    pub(super) fn layout_ends(&self, t: &StateTransition) -> Option<(NodeId, NodeId)> {
        let comp = |id: &str| self.index.get(id).copied();
        let node = |id: &str| {
            comp(id)
                .is_none()
                .then(|| self.ids.get(id).copied())
                .flatten()
        };
        match (comp(&t.from), comp(&t.to)) {
            (None, None) => Some((node(&t.from)?, node(&t.to)?)),
            (None, Some(k)) => {
                let u = node(&t.from)?;
                (!self.members[k].contains(&u)).then_some(())?;
                Some((u, self.rep(k, true)?))
            }
            (Some(k), None) => {
                let v = node(&t.to)?;
                (!self.members[k].contains(&v)).then_some(())?;
                Some((self.rep(k, false)?, v))
            }
            (Some(a), Some(b)) => {
                (!self.within(a, b) && !self.within(b, a)).then_some(())?;
                Some((self.rep(a, false)?, self.rep(b, true)?))
            }
        }
    }

    /// Per laid-out transition, the composite each end names.
    pub(super) fn cluster_ends(
        &self,
        index: &[Option<usize>],
    ) -> HashMap<usize, [Option<usize>; 2]> {
        let comp = |id: &str| self.index.get(id).copied();
        self.d
            .transitions
            .iter()
            .zip(index)
            .filter_map(|(t, i)| {
                let ends = [comp(&t.from), comp(&t.to)];
                ends.iter().any(Option::is_some).then_some(((*i)?, ends))
            })
            .collect()
    }

    /// The dividers between each composite's stacked regions, from the
    /// region frames the layout placed (`boxes` by cluster index, screen
    /// space); `vertical` is the flow running down the screen.
    pub(super) fn dividers(
        &self,
        boxes: &[Option<(f64, f64, f64, f64)>],
        vertical: bool,
    ) -> HashMap<String, Vec<Divider>> {
        let mut out = HashMap::new();
        for (k, regions) in self.regions.iter().enumerate() {
            let mut divs = Vec::new();
            for pair in regions.windows(2) {
                let (Some(Some(a)), Some(Some(b))) = (boxes.get(pair[0].1), boxes.get(pair[1].1))
                else {
                    continue;
                };
                let (lo, hi) = if vertical {
                    ((a.1, a.3), (b.1, b.3))
                } else {
                    ((a.0, a.2), (b.0, b.2))
                };
                let at = if lo.1 <= hi.0 {
                    (lo.1 + hi.0) / 2.0
                } else {
                    (hi.1 + lo.0) / 2.0
                };
                divs.push((vertical, at));
            }
            out.insert(self.d.composites[k].id.clone(), divs);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use crate::parse::{parse, Diagram};
    use crate::svg::theme::Theme;

    /// Every composite frame (`rx="5"`, unfilled), in drawing order.
    fn frames(svg: &str) -> Vec<(f64, f64, f64, f64)> {
        svg.split("<rect ")
            .skip(1)
            .filter(|t| {
                let t = &t[..t.find("/>").unwrap_or(t.len())];
                t.contains("fill=\"none\"") && t.contains("rx=\"5\"")
            })
            .map(|t| {
                let t = format!(" {t}");
                let num = |a: &str| -> f64 {
                    let s = t.find(a).map(|i| i + a.len()).unwrap_or(0);
                    t[s..s + t[s..].find('"').unwrap_or(0)]
                        .parse()
                        .unwrap_or(f64::NAN)
                };
                let (x, y) = (num(" x=\""), num(" y=\""));
                (x, y, x + num("width=\""), y + num("height=\""))
            })
            .collect()
    }

    fn label(svg: &str, id: &str) -> (f64, f64) {
        let end = svg.find(&format!(">{id}</text>")).expect("label");
        let tag = &svg[svg[..end].rfind("<text ").expect("text")..end];
        let num = |a: &str| -> f64 {
            let s = tag.find(a).map(|i| i + a.len()).unwrap_or(0);
            tag[s..s + tag[s..].find('"').unwrap_or(0)]
                .parse()
                .unwrap_or(f64::NAN)
        };
        (num(" x=\""), num(" y=\""))
    }

    #[test]
    fn frames_hold_their_states_and_no_other() {
        let src = "stateDiagram-v2\n  [*] --> Idle\n  Idle --> Active : start\n  state Active {\n    [*] --> Fetch\n    Fetch --> Retry\n    Retry --> Fetch\n    state Parse {\n      [*] --> Tokens\n      Tokens --> Tree\n    }\n    Fetch --> Parse\n    Parse --> Store\n  }\n  Active --> Failed : crash\n  Failed --> Idle\n  Idle --> Tree\n";
        let Ok(Diagram::State(d)) = parse(src) else {
            panic!("state diagram");
        };
        let svg = super::super::render(&d, &Theme::default());
        let fs = frames(&svg);
        // Composites are listed innermost first.
        let members = [
            ("Parse", vec!["Tokens", "Tree"]),
            ("Active", vec!["Fetch", "Retry", "Tokens", "Tree", "Store"]),
        ];
        assert_eq!(fs.len(), members.len());
        for (f, (id, inside)) in fs.iter().zip(&members) {
            for s in [
                "Idle", "Failed", "Fetch", "Retry", "Tokens", "Tree", "Store",
            ] {
                let (x, y) = label(&svg, s);
                let within = f.0 < x && x < f.2 && f.1 < y && y < f.3;
                assert_eq!(within, inside.contains(&s), "{s} in {id}: {f:?}");
            }
        }
    }
}
