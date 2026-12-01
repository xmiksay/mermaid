//! Tracks across a gap (#400): bends that would run long and shallow side
//! by side — or cross at a shallow angle and lie on top of each other for
//! a long way — each take their own slice of the gap's depth.

use std::collections::HashMap;

use super::Pt;

/// A bend from column `a.0` at depth `a.1` to column `b.0` at depth `b.1`,
/// in the gap `gap` (known by its upper edge).
#[derive(Clone, Copy, Debug)]
struct Bend {
    pub a: Pt,
    pub b: Pt,
    pub gap: i64,
}

/// A bend runs shallow — and needs a track — once it goes this many times
/// further across than along the flow (about 32°).
const SHALLOW: f64 = 1.6;
/// The least depth a track should have to itself; any less and the gap is
/// laid out deeper.
const TRACK_ROOM: f64 = super::TRACK_GAP;
/// Columns closer than this run down the page as one.
const SAME_COLUMN: f64 = 8.0;
/// Longest stretch a track's corner is rounded over.
const CORNER: f64 = 16.0;
/// Bends whose spans come closer than this across never meet.
const APART: f64 = 24.0;

impl Bend {
    /// Its span across, `(left, right)`.
    fn span(&self) -> (f64, f64) {
        (self.a.0.min(self.b.0), self.a.0.max(self.b.0))
    }

    fn shallow(&self) -> bool {
        (self.b.0 - self.a.0).abs() > SHALLOW * (self.b.1 - self.a.1).abs()
    }

    /// Columns at the gap's upper and lower edge.
    fn ends(&self) -> (f64, f64) {
        if self.a.1 <= self.b.1 {
            (self.a.0, self.b.0)
        } else {
            (self.b.0, self.a.0)
        }
    }

    /// Bends that get the shallower track first. Heading right (top to
    /// bottom), the further left a bend leaves the deeper it turns, and
    /// mirrored heading left: staircases that never cross.
    fn shallow_first(&self) -> f64 {
        let (top, bottom) = self.ends();
        if bottom > top {
            -top
        } else {
            top
        }
    }
}

/// Give the shallow bends of every route their tracks: such a bend runs
/// along its track's line, straight across from column to column, so it
/// meets other bends only square-on. A bend is the slanted stretch between
/// two doubled points (`lanes::Lanes::shape`);
/// `gap_of` names the gap a depth lies in. Run once routes have their final
/// columns (frame ends spread, headers passed), each bend still spanning
/// its whole corridor. Returns, per crowded run of tracks, its depth (the
/// middle of the gap) and how much deeper the gap should be to give each
/// track `TRACK_ROOM`.
pub(super) fn retrack(
    routes: &mut [Option<Vec<Pt>>],
    gap_of: impl Fn(f64) -> i64,
) -> Vec<(f64, f64)> {
    let mut at: Vec<(usize, usize)> = Vec::new();
    let mut bends: Vec<Bend> = Vec::new();
    for (n, r) in routes.iter().enumerate() {
        let Some(r) = r else { continue };
        for i in 1..r.len().saturating_sub(2) {
            let (p, a, b, q) = (r[i - 1], r[i], r[i + 1], r[i + 2]);
            if p == a && b == q && (b.0 - a.0).abs() > 0.5 && (b.1 - a.1).abs() > 0.5 {
                at.push((n, i));
                bends.push(Bend {
                    a,
                    b,
                    gap: gap_of(a.1.min(b.1)),
                });
            }
        }
    }
    let (tracks, crowd) = assign(&bends);
    // Per route, its tracked bends in order: (index of the bend's start, its
    // track).
    let mut tracked: HashMap<usize, Vec<(usize, f64)>> = HashMap::new();
    for (&(n, i), track) in at.iter().zip(tracks) {
        if let Some(y) = track {
            tracked.entry(n).or_default().push((i, y));
        }
    }
    for (n, list) in tracked {
        let Some(r) = routes.get_mut(n).and_then(Option::as_mut) else {
            continue;
        };
        // Rebuilt front to back: two bends meeting at one doubled point (no
        // band between them) each take that point onto their own track.
        let mut out: Vec<Pt> = Vec::with_capacity(r.len() + 2 * list.len());
        let mut k = 0;
        for (i, y) in list {
            let (Some(&(a, _)), Some(&(b, _))) = (r.get(i), r.get(i + 1)) else {
                continue;
            };
            out.extend(r.get(k..i - 1).unwrap_or(&[]));
            // Short straight lead-ins keep the turns tight: a long run
            // between two doubled points alone would round each corner over
            // a sixth of its length.
            let c = ((b - a) / 4.0).clamp(-CORNER, CORNER);
            out.extend([(a, y), (a, y), (a + c, y), (b - c, y), (b, y), (b, y)]);
            k = i + 3;
        }
        out.extend(r.get(k..).unwrap_or(&[]));
        *r = out;
    }
    crowd
}

/// Whether two bends' spans overlap (or nearly).
fn meets(a: &Bend, b: &Bend) -> bool {
    let ((l, r), (bl, br)) = (a.span(), b.span());
    bl < r + APART && l < br + APART
}

/// Per bend that gets a track, the track's depth; and per crowded run of
/// tracks, where it lies and how much more depth it wanted. A steep bend keeps its
/// slant; the shallow ones of a gap take tracks in staircase order, each
/// one below every earlier one its span overlaps, spread evenly over the
/// depth all of a run of overlapping bends can use.
fn assign(bends: &[Bend]) -> (Vec<Option<f64>>, Vec<(f64, f64)>) {
    let mut out = vec![None; bends.len()];
    let mut crowd: Vec<(f64, f64)> = Vec::new();
    let mut gaps: HashMap<i64, Vec<usize>> = HashMap::new();
    for (i, b) in bends.iter().enumerate() {
        gaps.entry(b.gap).or_default().push(i);
    }
    for mut list in gaps.into_values() {
        if list.len() < 2 {
            continue;
        }
        list.sort_by(|&i, &j| {
            bends[i]
                .shallow_first()
                .total_cmp(&bends[j].shallow_first())
                .then(i.cmp(&j))
        });
        // A bend leaving the gap's top where another reaches its bottom
        // must run above it, or the two share that column between their
        // tracks.
        let under = |x: usize, y: usize| {
            let (xb, yt) = (bends[x].ends().1, bends[y].ends().0);
            (xb - yt).abs() < SAME_COLUMN && meets(&bends[x], &bends[y])
        };
        // Two bends each leaving where the other arrives (a swap between
        // aligned columns) cannot both hold that: they keep their slants,
        // which cross steeply in the middle.
        let swapped: Vec<usize> = list
            .iter()
            .copied()
            .filter(|&x| list.iter().any(|&y| under(x, y) && under(y, x)))
            .collect();
        list.retain(|x| !swapped.contains(x));
        if list.len() < 2 {
            continue;
        }
        for _ in 0..list.len() {
            let Some(k) =
                (0..list.len()).find(|&k| (k + 1..list.len()).any(|j| under(list[k], list[j])))
            else {
                break;
            };
            let x = list.remove(k);
            let last = (k..list.len())
                .rfind(|&j| under(x, list[j]))
                .map_or(k, |j| j + 1);
            list.insert(last, x);
        }
        // Depth from the gap's top.
        let mut depth: Vec<(usize, usize)> = Vec::with_capacity(list.len());
        for &i in &list {
            let d = depth
                .iter()
                .filter(|&&(j, _)| meets(&bends[i], &bends[j]))
                .map(|&(_, d)| d + 1)
                .max()
                .unwrap_or(0);
            depth.push((i, d));
        }
        let mut group: Vec<usize> = (0..depth.len()).collect();
        for a in 0..depth.len() {
            for b in 0..a {
                if meets(&bends[depth[a].0], &bends[depth[b].0]) {
                    let (ga, gb) = (group[a], group[b]);
                    for g in group.iter_mut().filter(|g| **g == ga) {
                        *g = gb;
                    }
                }
            }
        }
        for (k, &(i, d)) in depth.iter().enumerate() {
            let run: Vec<usize> = (0..depth.len()).filter(|&m| group[m] == group[k]).collect();
            let n = run.iter().map(|&m| depth[m].1 + 1).max().unwrap_or(1);
            // A run of steep bends keeps its slants; a steep bend among
            // shallow ones takes a track with them, so their corners never
            // meet it at a grazing angle.
            if n < 2 || !run.iter().any(|&m| bends[depth[m].0].shallow()) {
                continue;
            }
            let span = |m: usize| {
                let b = &bends[depth[m].0];
                (b.a.1.min(b.b.1), b.a.1.max(b.b.1))
            };
            let top = run.iter().map(|&m| span(m).0).fold(f64::MIN, f64::max);
            let bottom = run.iter().map(|&m| span(m).1).fold(f64::MAX, f64::min);
            // Bends whose own corridors share no depth keep their own.
            let (top, bottom) = if bottom > top { (top, bottom) } else { span(k) };
            let lack = n as f64 * TRACK_ROOM - (bottom - top);
            if lack > 0.0 {
                crowd.push(((top + bottom) / 2.0, lack));
            }
            let h = (bottom - top) / n as f64;
            out[i] = Some(top + h * (d as f64 + 0.5));
        }
    }
    (out, crowd)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bend(x0: f64, x1: f64) -> Bend {
        Bend {
            a: (x0, 0.0),
            b: (x1, 40.0),
            gap: 0,
        }
    }

    #[test]
    fn shallow_bends_side_by_side_take_staircase_tracks() {
        // Two long bends heading right, one steep one, one far off.
        let bends = [
            bend(0.0, 600.0),
            bend(50.0, 650.0),
            bend(300.0, 320.0),
            bend(2000.0, 2600.0),
        ];
        let t = assign(&bends).0;
        let depth = |k: usize| t[k].expect("a track");
        // The one leaving further left turns deeper; the steep one, among
        // them, takes a track too.
        assert!(depth(2) < depth(1) && depth(1) < depth(0), "{t:?}");
        assert_eq!(t[3], None, "nothing beside it: a slant");
    }

    #[test]
    fn a_bend_going_up_counts_its_track_from_below() {
        let mut up = bend(650.0, 50.0);
        (up.a.1, up.b.1) = (40.0, 0.0);
        let t = assign(&[bend(0.0, 600.0), up]).0;
        // Up-going, it meets the gap's top at 50: right of the other's 0, so
        // it takes the upper track.
        assert_eq!(t, vec![Some(30.0), Some(10.0)]);
    }

    #[test]
    fn bends_meeting_at_one_point_each_take_their_own_track() {
        // Two routes, each bending twice in a row (no band between), side
        // by side: every bend gets a track, and the routes stay whole.
        let route = |dx: f64| {
            vec![
                (dx, -10.0),
                (dx, 0.0),
                (dx, 0.0),
                (dx + 300.0, 40.0),
                (dx + 300.0, 40.0),
                (dx + 600.0, 80.0),
                (dx + 600.0, 80.0),
                (dx + 600.0, 90.0),
            ]
        };
        let mut routes = vec![Some(route(0.0)), Some(route(50.0))];
        retrack(&mut routes, |y| if y < 40.0 { 0 } else { 1 });
        for r in routes.iter().flatten() {
            assert_eq!(r.first(), Some(&(r[0].0, -10.0)));
            assert_eq!(r.last().map(|p| p.1), Some(90.0));
            for w in r.windows(2) {
                assert!(w[1].0 >= w[0].0 && w[1].1 >= w[0].1, "{r:?}");
            }
            let flat = r
                .windows(2)
                .filter(|w| w[0].1 == w[1].1 && w[0].0 != w[1].0);
            assert!(flat.count() >= 2, "both bends on tracks: {r:?}");
        }
    }
}
