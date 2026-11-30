//! Size control for an initially anisotropic volume. Each insertion replaces a
//! connected set of tetrahedra by cones from a site to its visible shell. The
//! induced exterior is unchanged except for the explicitly selected CAD edge.
use super::{EDGES, Edge, Geometry, MAX_CELLS, Patch, Region, Study, Tet, edge, edges};
use forge_math::{
    Box3, Point3,
    predicates::{insphere, orient3d},
};
use forge_topo::FaceId;
use std::collections::{BTreeMap, BTreeSet, VecDeque};

type Face = [u32; 3];
fn faces([a, b, c, d]: Tet) -> [Face; 4] {
    [[b, c, d], [a, d, c], [a, b, d], [a, c, b]]
}
fn key(mut f: Face) -> Face {
    f.sort_unstable();
    f
}
fn orientation(p: Point3, face: Face, points: &[Point3]) -> f64 {
    let [a, b, c] = face.map(|v| points[v as usize]);
    orient3d(p, a, b, c)
}
fn penalty(a: Point3, b: Point3, h: f64) -> f64 {
    let excess = (a.distance_sq(b) / (h * h) - 1.).max(0.);
    excess * excess
}
struct Adjacency(BTreeMap<Face, Vec<usize>>);
impl Adjacency {
    fn new(cells: &[Tet]) -> Self {
        let mut map = BTreeMap::<Face, Vec<usize>>::new();
        for (i, t) in cells.iter().enumerate() {
            for f in faces(*t) {
                map.entry(key(f)).or_default().push(i);
            }
        }
        Self(map)
    }
    fn conflicts(&self, r: &Region, initial: &[usize], p: Point3) -> BTreeSet<usize> {
        let mut cavity: BTreeSet<_> = initial.iter().copied().collect();
        let mut tested = cavity.clone();
        let mut queue: VecDeque<_> = initial.iter().copied().collect();
        while let Some(i) = queue.pop_front() {
            for f in faces(r.cells[i]) {
                for &j in &self.0[&key(f)] {
                    if tested.insert(j) {
                        let [a, b, c, d] = r.cells[j].map(|v| r.points[v as usize]);
                        if insphere(a, b, c, d, p) > 0. {
                            cavity.insert(j);
                            queue.push_back(j);
                        }
                    }
                }
            }
        }
        cavity
    }
    fn shell(&self, r: &Region, cavity: &BTreeSet<usize>) -> Vec<Face> {
        let mut shell = Vec::new();
        for &i in cavity {
            for f in faces(r.cells[i]) {
                if self.0[&key(f)].iter().filter(|v| cavity.contains(v)).count() == 1 {
                    shell.push(f);
                }
            }
        }
        shell
    }
    /// A previously recovered Delaunay edge can have an obstructed star. Cross
    /// interior faces until visible, while keeping every unrelated CAD triangle.
    fn make_visible(
        &self,
        r: &Region,
        cavity: &mut BTreeSet<usize>,
        used: &BTreeSet<usize>,
        e: Edge,
        p: Point3,
    ) -> bool {
        loop {
            let mut expand = BTreeSet::new();
            for f in self.shell(r, cavity) {
                if f.contains(&e.0) && f.contains(&e.1) || orientation(p, f, &r.points) > 0. {
                    continue;
                }
                let Some(&j) = self.0[&key(f)]
                    .iter()
                    .find(|j| !cavity.contains(j) && !used.contains(j))
                else {
                    return false;
                };
                expand.insert(j);
            }
            if expand.is_empty() {
                return true;
            }
            cavity.extend(expand);
            // Try the unexpanded incident star instead of constructing a new element
            // across a deep concavity. No failed candidate changes the mesh.
            if cavity.len() > 512 {
                return false;
            }
        }
    }
}
// The new cones contain exactly the shell vertices and the inserted site. Removing
// all incident cells of a CAD site would lose its load, support or trim identity.
fn retains_cad_vertices<const N: usize>(
    protected: &BTreeSet<u32>,
    cells: &[Tet],
    cavity: &BTreeSet<usize>,
    replacement: &[[u32; N]],
) -> bool {
    let surviving: BTreeSet<_> = replacement.iter().flatten().copied().collect();
    cavity.iter().all(|&i| {
        cells[i]
            .iter()
            .all(|v| !protected.contains(v) || surviving.contains(v))
    })
}
struct Batch {
    used: BTreeSet<usize>,
    next: Vec<Tet>,
}
impl Batch {
    fn new() -> Self {
        Self {
            used: BTreeSet::new(),
            next: Vec::new(),
        }
    }
    fn fits(&self, limit: usize, n: usize, removed: usize, added: usize) -> bool {
        n + self.next.len() + added <= limit + self.used.len() + removed
    }
    fn apply(self, cells: &mut Vec<Tet>) {
        let mut i = 0;
        cells.retain(|_| {
            let keep = !self.used.contains(&i);
            i += 1;
            keep
        });
        cells.extend(self.next);
    }
}
impl Region {
    // A free volume site can be enclosed completely by a later cavity. Such a
    // site carries no load, constraint or trim. Compact its row only after
    // proving the surviving elements still realize both requested edge bounds.
    pub(super) fn compact_free(
        &mut self,
        h: f64,
        local_h: f64,
        is_local: impl Fn(FaceId) -> bool,
    ) -> Result<(), String> {
        let mut live = vec![false; self.points.len()];
        for t in &self.cells {
            for &n in t {
                live[n as usize] = true;
            }
        }
        if live.iter().all(|&v| v) {
            return Ok(());
        }
        let removed = |n: u32| !live[n as usize];
        if self.facets.iter().any(|p| p.nodes.iter().any(|&n| removed(n)))
            || self.trims.keys().any(|&(a, b)| removed(a) || removed(b))
        {
            return Err("solid cavity removed a protected CAD boundary site".into());
        }
        let too_long = |a: u32, b: u32, target: f64| {
            self.points[a as usize].distance(self.points[b as usize]) > target * (1. + 16. * f64::EPSILON)
        };
        if self
            .cells
            .iter()
            .any(|t| EDGES.iter().any(|&(a, b)| too_long(t[a], t[b], h)))
            || self
                .facets
                .iter()
                .any(|p| is_local(p.face) && edges(p.nodes).iter().any(|&(a, b)| too_long(a, b, local_h)))
        {
            return Err("retiring a free site would leave an oversized solid mesh edge".into());
        }
        let mut rows = vec![0; live.len()];
        let mut i = 0;
        let mut next = 0;
        self.points.retain(|_| {
            let keep = live[i];
            if keep {
                rows[i] = next;
                next += 1;
            }
            i += 1;
            keep
        });
        let remap = |n| rows[n as usize];
        for t in &mut self.cells {
            *t = t.map(remap);
        }
        for p in &mut self.facets {
            p.nodes = p.nodes.map(remap);
        }
        self.trims = std::mem::take(&mut self.trims)
            .into_iter()
            .map(|((a, b), trim)| ((remap(a), remap(b)), trim))
            .collect();
        Ok(())
    }
    /// Place deterministic interior sites only when the replacement lowers the
    /// squared excess in edge length. The cavity shell edges cancel from this
    /// comparison. Points on an actual exterior face cannot pass visibility.
    pub(super) fn seed_interior(&mut self, geo: &Geometry, h: f64) {
        let protected: BTreeSet<_> = self.facets.iter().flat_map(|p| p.nodes).collect();
        let bounds = Box3::from_points(self.points.iter().copied());
        let delta = 0.6 * h;
        let ex = [bounds.x, bounds.y, bounds.z];
        let intervals = ex.map(|l| (l.width() / delta).ceil().max(1.) as usize);
        if intervals
            .into_iter()
            .try_fold(1usize, |v, n| v.checked_mul(n))
            .is_none_or(|n| n > MAX_CELLS)
        {
            return;
        }
        let mut pending = Vec::new();
        for k in 0..intervals[2] {
            for j in 0..intervals[1] {
                for i in 0..intervals[0] {
                    let xyz = std::array::from_fn(|d| {
                        ex[d].lo + ex[d].width() * (([i, j, k][d] as f64 + 0.5) / intervals[d] as f64)
                    });
                    let [x, y, z] = xyz;
                    pending.push(Point3::new(x, y, z));
                }
            }
        }
        let spacing = delta * 0.3;
        while !pending.is_empty() {
            let adj = Adjacency::new(&self.cells);
            let bounds: Vec<_> = self
                .cells
                .iter()
                .map(|t| Box3::from_points(t.map(|v| self.points[v as usize])))
                .collect();
            let mut batch = Batch::new();
            let mut retry = Vec::new();
            for p in pending {
                if self.points.iter().any(|q| q.distance_sq(p) < spacing * spacing) {
                    continue;
                }
                let Some(start) = bounds.iter().enumerate().find_map(|(i, b)| {
                    (b.contains(p)
                        && faces(self.cells[i])
                            .into_iter()
                            .all(|f| orientation(p, f, &self.points) >= 0.))
                    .then_some(i)
                }) else {
                    continue;
                };
                if batch.used.contains(&start) {
                    retry.push(p);
                    continue;
                }
                let cavity = adj.conflicts(self, &[start], p);
                if !batch.used.is_disjoint(&cavity) {
                    retry.push(p);
                    continue;
                }
                let shell = adj.shell(self, &cavity);
                if !retains_cad_vertices(&protected, &self.cells, &cavity, &shell)
                    || !batch.fits(self.max_cells, self.cells.len(), cavity.len(), shell.len())
                    || shell.iter().any(|&f| orientation(p, f, &self.points) <= 0.)
                {
                    continue;
                }
                let mut old_edges = BTreeSet::new();
                for &i in &cavity {
                    let t = self.cells[i];
                    for (a, b) in EDGES {
                        old_edges.insert(edge(t[a], t[b]));
                    }
                }
                let mut nodes = BTreeSet::new();
                for &f in &shell {
                    for e in edges(f) {
                        old_edges.remove(&e);
                    }
                    nodes.extend(f);
                }
                let before: f64 = old_edges
                    .iter()
                    .map(|&(a, b)| penalty(self.points[a as usize], self.points[b as usize], h))
                    .sum();
                let after: f64 = nodes
                    .iter()
                    .map(|&v| penalty(self.points[v as usize], p, h))
                    .sum();
                if before == 0. || after >= before || geo.index.classify(p) != forge_bool::Where::Inside {
                    continue;
                }
                let id = self.points.len() as u32;
                self.points.push(p);
                batch.used.extend(cavity);
                batch
                    .next
                    .extend(shell.into_iter().map(|[a, b, c]| [id, a, b, c]));
            }
            if batch.next.is_empty() {
                break;
            }
            batch.apply(&mut self.cells);
            pending = retry;
        }
    }
    pub(super) fn cavity_size(
        &mut self,
        g: &Geometry,
        study: &Study,
        local: &BTreeSet<FaceId>,
    ) -> Result<(), String> {
        loop {
            let owners = self.owners()?;
            let protected: BTreeSet<_> = self.facets.iter().flat_map(|p| p.nodes).collect();
            let local_edges: BTreeSet<_> = self
                .facets
                .iter()
                .filter(|p| local.contains(&g.boundary.original_faces[p.face.index()]))
                .flat_map(|p| edges(p.nodes))
                .collect();
            let mut stars = BTreeMap::<Edge, Vec<usize>>::new();
            for (i, t) in self.cells.iter().enumerate() {
                for (a, b) in EDGES {
                    stars.entry(edge(t[a], t[b])).or_default().push(i);
                }
            }
            let mut over = Vec::new();
            for (&e, star) in &stars {
                let h = if local_edges.contains(&e) {
                    study.local_h
                } else {
                    study.h
                };
                let l = self.points[e.0 as usize].distance(self.points[e.1 as usize]);
                if l > h * (1. + 16. * f64::EPSILON) {
                    over.push((l / h, e, star));
                }
            }
            if over.is_empty() {
                return Ok(());
            }
            over.sort_unstable_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
            let adj = Adjacency::new(&self.cells);
            let mut batch = Batch::new();
            let mut split = BTreeMap::new();
            for (_, e, star) in over {
                if star.iter().any(|i| batch.used.contains(i)) {
                    continue;
                }
                let m = self.points.len() as u32;
                let p = g.midpoint(self, e, owners.get(&e).copied())?;
                let initial = adj.conflicts(self, star, p);
                if !batch.used.is_disjoint(&initial) {
                    continue;
                }
                for mut cavity in [initial, star.iter().copied().collect()] {
                    if !adj.make_visible(self, &mut cavity, &batch.used, e, p) {
                        continue;
                    }
                    let mut cut = Vec::new();
                    let mut removed = Vec::new();
                    for f in adj.shell(self, &cavity) {
                        if f.contains(&e.0) && f.contains(&e.1) {
                            if adj.0[&key(f)].len() != 1 {
                                return Err("incomplete incident tetrahedron star".into());
                            }
                            removed.push(f);
                        } else {
                            cut.push([m, f[0], f[1], f[2]]);
                        }
                    }
                    if owners.contains_key(&e) && removed.len() != 2
                        || !owners.contains_key(&e) && !removed.is_empty()
                    {
                        continue;
                    }
                    if !batch.fits(self.max_cells, self.cells.len(), cavity.len(), cut.len()) {
                        return Err("cavity refinement exceeds the tetrahedron solve budget".into());
                    }
                    if !retains_cad_vertices(&protected, &self.cells, &cavity, &cut) {
                        continue;
                    }
                    verify_midpoint_star(&cut, m, e, &removed)?;
                    batch.used.extend(cavity);
                    batch.next.extend(cut);
                    self.points.push(p);
                    self.split_trim(e, m, 0.5);
                    split.insert(e, m);
                    break;
                }
            }
            if split.is_empty() {
                return Err("no certified tetrahedral cavity can satisfy the requested edge sizes".into());
            }
            batch.apply(&mut self.cells);
            for i in 0..self.facets.len() {
                let patch = self.facets[i];
                let n = patch.nodes;
                for j in 0..3 {
                    let (a, b, c) = (n[j], n[(j + 1) % 3], n[(j + 2) % 3]);
                    if let Some(&m) = split.get(&edge(a, b)) {
                        self.facets[i].nodes = [a, m, c];
                        self.facets.push(Patch {
                            nodes: [m, b, c],
                            ..patch
                        });
                        break;
                    }
                }
            }
        }
    }
}

// Every face through the new node must be paired with opposite orientation, apart from
// the two correct halves of each original boundary triangle incident to the bisected edge.
fn verify_midpoint_star(cells: &[Tet], m: u32, e: Edge, removed: &[Face]) -> Result<(), String> {
    let mut uses = BTreeMap::<Face, (usize, i32)>::new();
    let winding = |[a, b, c]: Face| if (a > b) ^ (b > c) ^ (a > c) { -1 } else { 1 };
    for &t in cells {
        for f in faces(t) {
            if f.contains(&m) {
                let (count, sign) = uses.entry(key(f)).or_default();
                *count += 1;
                *sign += winding(f);
            }
        }
    }
    for &f in removed {
        let j = (0..3).find(|&j| edge(f[j], f[(j + 1) % 3]) == e).unwrap();
        let (a, b, c) = (f[j], f[(j + 1) % 3], f[(j + 2) % 3]);
        for half in [[a, m, c], [m, b, c]] {
            if uses.remove(&key(half)) != Some((1, winding(half))) {
                return Err("new cavity does not preserve its CAD boundary".into());
            }
        }
    }
    if uses.values().any(|&v| v != (2, 0)) {
        return Err("nonmanifold cavity around the inserted edge node".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn preserving_a_cad_site_prevents_erasing_its_whole_star() {
        let sides = faces([0, 1, 2, 3]);
        let cells = sides.map(|[a, b, c]| [4, a, b, c]);
        let cavity = BTreeSet::from([0, 1, 2, 3]);
        assert!(!retains_cad_vertices(
            &BTreeSet::from([4]),
            &cells,
            &cavity,
            &sides
        ));
        assert!(retains_cad_vertices(
            &BTreeSet::from([0, 1, 2, 3]),
            &cells,
            &cavity,
            &sides
        ));
    }
    #[test]
    fn retired_free_row_is_removed_only_after_size_recheck() {
        let mut region = Region {
            max_cells: MAX_CELLS,
            points: vec![
                Point3::ORIGIN,
                Point3::new(0.1, 0.1, 0.1),
                Point3::new(1., 0., 0.),
                Point3::new(0., 1., 0.),
                Point3::new(0., 0., 1.),
            ],
            cells: vec![[0, 2, 3, 4]],
            facets: vec![],
            trims: BTreeMap::new(),
        };
        assert!(region.compact_free(1., 1., |_| false).is_err());
        region.compact_free(2., 2., |_| false).unwrap();
        assert_eq!(region.cells, vec![[0, 1, 2, 3]]);
        assert_eq!(region.points.len(), 4);
        assert_eq!(region.points[1], Point3::new(1., 0., 0.));
    }
}
