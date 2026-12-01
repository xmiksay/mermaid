//! Ordering with clusters (#397): a layer is sorted as a tree, so each
//! cluster's nodes stay contiguous between its border dummies, and sibling
//! clusters keep one left-to-right order on every layer they share — two
//! frames can then never interleave.

use std::collections::HashMap;

use super::nest::chain;
use super::work::{Side, Work};

/// A sort key: barycenter, tie-break, current index.
pub(crate) type Key = (f64, f64, usize);

#[derive(Clone, Copy, PartialEq)]
enum Entity {
    Node(usize),
    Cluster(usize),
}

/// `layer` sorted by `key` as a tree: each cluster is one entry keyed by
/// the mean of its nodes' keys, its own nodes sorted inside it between its
/// borders. With `global`, sibling clusters then take the slots their
/// entries got in the order `global` gives them.
pub(crate) fn arrange(
    w: &Work,
    layer: &[usize],
    key: &dyn Fn(usize) -> Key,
    global: Option<&[f64]>,
) -> Vec<usize> {
    let mut out = Vec::with_capacity(layer.len());
    sort_in(w, None, layer.to_vec(), key, global, &mut out);
    out
}

fn sort_in(
    w: &Work,
    parent: Option<usize>,
    items: Vec<usize>,
    key: &dyn Fn(usize) -> Key,
    global: Option<&[f64]>,
    out: &mut Vec<usize>,
) {
    let side = |v: usize, s: Side| parent.is_some() && w.border[v] == parent.map(|p| (p, s));
    let mut groups: Vec<(Entity, Vec<usize>)> = Vec::new();
    let mut at: HashMap<usize, usize> = HashMap::new();
    for &v in &items {
        if side(v, Side::Left) || side(v, Side::Right) {
            continue;
        }
        let ch = w.chains.get(v).map_or(&[][..], |c| c.as_slice());
        let below = match parent {
            None => ch.last().copied(),
            Some(p) => match ch.iter().position(|&c| c == p) {
                Some(i) if i > 0 => ch.get(i - 1).copied(),
                _ => None,
            },
        };
        match below {
            Some(c) => match at.get(&c) {
                Some(&g) => groups[g].1.push(v),
                None => {
                    at.insert(c, groups.len());
                    groups.push((Entity::Cluster(c), vec![v]));
                }
            },
            None => groups.push((Entity::Node(v), vec![v])),
        }
    }
    let mut keyed: Vec<(Key, usize)> = groups
        .iter()
        .enumerate()
        .map(|(g, (e, vs))| {
            let k = match *e {
                Entity::Node(v) => key(v),
                Entity::Cluster(_) => {
                    let inner: Vec<Key> = vs
                        .iter()
                        .filter(|&&v| w.border[v].is_none())
                        .map(|&v| key(v))
                        .collect();
                    let ks = if inner.is_empty() {
                        vs.iter().map(|&v| key(v)).collect()
                    } else {
                        inner
                    };
                    let n = ks.len().max(1) as f64;
                    (
                        ks.iter().map(|k| k.0).sum::<f64>() / n,
                        ks.iter().map(|k| k.1).sum::<f64>() / n,
                        ks.iter().map(|k| k.2).min().unwrap_or(0),
                    )
                }
            };
            (k, g)
        })
        .collect();
    keyed.sort_by(|a, b| {
        (a.0 .0)
            .total_cmp(&b.0 .0)
            .then((a.0 .1).total_cmp(&b.0 .1))
            .then(a.0 .2.cmp(&b.0 .2))
    });
    let mut order: Vec<usize> = keyed.into_iter().map(|(_, g)| g).collect();
    if let Some(global) = global {
        let slots: Vec<usize> = (0..order.len())
            .filter(|&i| matches!(groups[order[i]].0, Entity::Cluster(_)))
            .collect();
        let mut cs: Vec<usize> = slots.iter().map(|&i| order[i]).collect();
        // Ties go by cluster index, so siblings that average alike still
        // take one order on every layer.
        let rank = |g: usize| match groups[g].0 {
            Entity::Cluster(c) => (global.get(c).copied().unwrap_or(0.0), c),
            Entity::Node(_) => (0.0, 0),
        };
        cs.sort_by(|&a, &b| {
            let (ra, rb) = (rank(a), rank(b));
            ra.0.total_cmp(&rb.0).then(ra.1.cmp(&rb.1))
        });
        for (&i, g) in slots.iter().zip(cs) {
            order[i] = g;
        }
    }
    out.extend(items.iter().copied().filter(|&v| side(v, Side::Left)));
    for g in order {
        let (e, vs) = std::mem::replace(&mut groups[g], (Entity::Node(0), Vec::new()));
        match e {
            Entity::Node(v) => out.push(v),
            Entity::Cluster(c) => sort_in(w, Some(c), vs, key, global, out),
        }
    }
    out.extend(items.iter().copied().filter(|&v| side(v, Side::Right)));
}

/// Give sibling clusters one order on every layer: by their members' mean
/// relative position over all layers, everything else keeping its place.
pub(crate) fn align(w: &mut Work) {
    if w.chains.len() != w.node_count() {
        w.chains = (0..w.node_count())
            .map(|v| chain(w, w.cluster_of[v]))
            .collect();
    }
    let n = w.clusters.len();
    let (mut sum, mut cnt) = (vec![0.0; n], vec![0usize; n]);
    for layer in &w.layers {
        let span = layer.len().saturating_sub(1).max(1) as f64;
        for &v in layer {
            if w.border[v].is_some() {
                continue;
            }
            for &c in &w.chains[v] {
                sum[c] += w.pos[v] as f64 / span;
                cnt[c] += 1;
            }
        }
    }
    let global: Vec<f64> = sum
        .iter()
        .zip(&cnt)
        .map(|(s, &k)| if k > 0 { s / k as f64 } else { 0.0 })
        .collect();
    for l in 0..w.layers.len() {
        let pos = &w.pos;
        let key = |v: usize| (pos[v] as f64, 0.0, pos[v]);
        let new = arrange(w, &w.layers[l], &key, Some(&global));
        for (i, &v) in new.iter().enumerate() {
            w.pos[v] = i;
        }
        w.layers[l] = new;
    }
}
