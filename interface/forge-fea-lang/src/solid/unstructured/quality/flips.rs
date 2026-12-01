//! Local retriangulation of a volume cavity. Its complete oriented boundary is held fixed.
use std::collections::{BTreeMap, BTreeSet};
type Tet = [u32; 4];
type Face = [u32; 3];
type Edge = [u32; 2];
fn edge(a: u32, b: u32) -> Edge {
    [a.min(b), a.max(b)]
}
fn edges(t: Tet) -> [Edge; 6] {
    [[0, 1], [0, 2], [0, 3], [1, 2], [1, 3], [2, 3]].map(|[i, j]| edge(t[i], t[j]))
}
fn faces([a, b, c, d]: Tet) -> [Face; 4] {
    [[b, c, d], [a, d, c], [a, b, d], [a, c, b]]
}
fn signed(f: Face) -> (Face, i8) {
    let [a, b, c] = f;
    let sign = if (a > b) ^ (b > c) ^ (a > c) { -1 } else { 1 };
    let mut k = f;
    k.sort_unstable();
    (k, sign)
}
fn surface(ts: &[Tet]) -> BTreeMap<Face, i8> {
    let mut m = BTreeMap::new();
    for t in ts {
        for f in faces(*t) {
            let (k, s) = signed(f);
            *m.entry(k).or_default() += s;
        }
    }
    m.retain(|_, v| *v != 0);
    m
}
struct Index {
    by_edge: BTreeMap<Edge, Vec<usize>>,
    by_face: BTreeMap<Face, Vec<usize>>,
}
impl Index {
    fn new(cells: &[Tet]) -> Self {
        let mut i = Self {
            by_edge: BTreeMap::new(),
            by_face: BTreeMap::new(),
        };
        for (n, t) in cells.iter().enumerate() {
            for e in edges(*t) {
                i.by_edge.entry(e).or_default().push(n);
            }
            for f in faces(*t) {
                i.by_face.entry(signed(f).0).or_default().push(n);
            }
        }
        i
    }
}
struct Trial {
    old: Vec<usize>,
    new: Vec<Tet>,
    quality: f64,
    fresh: BTreeSet<Edge>,
    internal: BTreeSet<Face>,
}
struct Search<'a, F> {
    cells: &'a [Tet],
    idx: &'a Index,
    used: &'a [bool],
    created: &'a BTreeSet<Edge>,
    internal: &'a BTreeSet<Face>,
    grade: &'a mut F,
    best: Option<Trial>,
    budget: &'a mut usize,
}
impl<F: FnMut(Tet) -> f64> Search<'_, F> {
    fn consider(&mut self, old: &[usize], mut new: Vec<Tet>) {
        if *self.budget < new.len() || old.iter().any(|&i| self.used[i]) {
            return;
        }
        *self.budget -= new.len();
        let original = old.iter().map(|&i| self.cells[i]).collect::<Vec<_>>();
        let old_edges = original.iter().flat_map(|t| edges(*t)).collect::<BTreeSet<_>>();
        let mut quality = f64::INFINITY;
        let mut fresh = BTreeSet::new();
        for t in &mut new {
            let mut q = (self.grade)(*t);
            if q <= 0. {
                t.swap(0, 1);
                q = (self.grade)(*t);
            }
            if !q.is_finite() || q <= 0. {
                return;
            }
            quality = quality.min(q);
            for e in edges(*t) {
                if !old_edges.contains(&e) {
                    if self.idx.by_edge.contains_key(&e) || self.created.contains(&e) {
                        return;
                    }
                    fresh.insert(e);
                }
            }
        }
        let outer = surface(&original);
        if self.best.as_ref().is_some_and(|b| b.quality >= quality) || outer != surface(&new) {
            return;
        }
        // Removing a three-tet edge creates a ring face without creating an edge.
        // A face already owned by another cavity must not acquire a third incident tet.
        let internal: BTreeSet<_> = new
            .iter()
            .flat_map(|&t| faces(t))
            .map(|f| signed(f).0)
            .filter(|f| !outer.contains_key(f))
            .collect();
        if internal.iter().any(|f| {
            self.internal.contains(f)
                || self
                    .idx
                    .by_face
                    .get(f)
                    .is_some_and(|uses| uses.iter().any(|i| !old.contains(i)))
        }) {
            return;
        }
        self.best = Some(Trial {
            old: old.to_vec(),
            new,
            quality,
            fresh,
            internal,
        });
    }
    fn around_face(&mut self, f: Face) {
        let old = &self.idx.by_face[&signed(f).0];
        if old.len() != 2 {
            return;
        }
        let [a, b] = [old[0], old[1]].map(|i| *self.cells[i].iter().find(|v| !f.contains(v)).unwrap());
        let [i, j, k] = f;
        self.consider(old, vec![[a, b, i, j], [a, b, j, k], [a, b, k, i]]);
    }
    fn around_edge(&mut self, e: Edge) {
        let old = &self.idx.by_edge[&e];
        if !(3..=8).contains(&old.len()) || old.iter().any(|&i| self.used[i]) {
            return;
        }
        let mut neighbours = BTreeMap::<u32, Vec<u32>>::new();
        for &i in old {
            let mut v = self.cells[i].into_iter().filter(|n| !e.contains(n));
            let (a, b) = (v.next().unwrap(), v.next().unwrap());
            neighbours.entry(a).or_default().push(b);
            neighbours.entry(b).or_default().push(a);
        }
        if neighbours.values().any(|v| v.len() != 2) {
            return;
        }
        let mut ring = vec![*neighbours.keys().next().unwrap()];
        let mut prev = u32::MAX;
        loop {
            let v = *ring.last().unwrap();
            let n = neighbours[&v].iter().copied().find(|n| *n != prev).unwrap();
            if n == ring[0] {
                break;
            }
            if ring.contains(&n) {
                return;
            }
            ring.push(n);
            prev = v;
        }
        if ring.len() != old.len() {
            return;
        }
        for _ in 0..if ring.len() == 3 { 1 } else { ring.len() } {
            let mut new = Vec::new();
            for i in 1..ring.len() - 1 {
                let (a, b, c) = (ring[0], ring[i], ring[i + 1]);
                new.push([e[0], a, b, c]);
                new.push([e[1], a, c, b]);
            }
            self.consider(old, new);
            ring.rotate_left(1);
        }
    }
}
/// Returns the number of uncertified cells remaining. A candidate must certify every
/// replacement element using its actual CAD midsides and preserve the complete oriented cavity.
pub(super) fn repair(cells: &mut Vec<Tet>, mut grade: impl FnMut(Tet) -> f64, limit: usize) -> usize {
    let mut budget = 250_000usize;
    for _ in 0..12 {
        let bad = (0..cells.len())
            .filter(|&i| grade(cells[i]) <= 0.)
            .collect::<Vec<_>>();
        if bad.is_empty() {
            return 0;
        }
        let idx = Index::new(cells);
        let mut used = vec![false; cells.len()];
        let mut created = BTreeSet::new();
        let mut internal = BTreeSet::new();
        let mut appended = Vec::new();
        let mut count = cells.len();
        for &i in &bad {
            if used[i] || budget == 0 {
                continue;
            }
            let t = cells[i];
            let mut s = Search {
                cells,
                idx: &idx,
                used: &used,
                created: &created,
                internal: &internal,
                grade: &mut grade,
                best: None,
                budget: &mut budget,
            };
            for f in faces(t) {
                s.around_face(f);
            }
            for e in edges(t) {
                s.around_edge(e);
            }
            if let Some(best) = s.best {
                let n = count - best.old.len() + best.new.len();
                if n > limit {
                    continue;
                }
                count = n;
                for i in best.old {
                    used[i] = true;
                }
                created.extend(best.fresh);
                internal.extend(best.internal);
                appended.extend(best.new);
            }
        }
        if appended.is_empty() {
            return bad.len();
        }
        let mut i = 0;
        cells.retain(|_| {
            i += 1;
            !used[i - 1]
        });
        cells.extend(appended);
    }
    cells.iter().filter(|&&t| grade(t) <= 0.).count()
}

#[cfg(test)]
mod tests {
    use super::*;
    use forge_math::Vec3;

    #[test]
    fn replaces_flat_tet_without_changing_any_boundary_triangle() {
        let p = [
            Vec3::ZERO,
            Vec3::X * 2.,
            Vec3::Y * 2.,
            Vec3::new(0.6, 0.6, 1e-17),
            Vec3::new(0.6, 0.6, -1.),
        ];
        let mut cells = vec![[0, 1, 2, 3], [0, 2, 1, 4]];
        let boundary = surface(&cells);
        let grade = |t: Tet| {
            let n = t.map(|n| p[n as usize]);
            let mut x = [Vec3::ZERO; 10];
            x[..4].copy_from_slice(&n);
            for (k, (i, j)) in forge_fea::EDGES.into_iter().enumerate() {
                x[4 + k] = (n[i] + n[j]) * 0.5;
            }
            forge_fea::positive_volume(&x).unwrap_or(-1.)
        };
        assert!(grade(cells[0]) < 0.);
        assert!(grade(cells[1]) > 0.);
        let before = cells.clone();
        assert_eq!(repair(&mut cells, grade, 2), 1);
        assert_eq!(cells, before);
        assert_eq!(repair(&mut cells, grade, 3), 0);
        assert_eq!(surface(&cells), boundary);
        assert_eq!(cells.len(), 3);
        assert!(cells.iter().all(|&t| grade(t) > 0.));
    }
}
