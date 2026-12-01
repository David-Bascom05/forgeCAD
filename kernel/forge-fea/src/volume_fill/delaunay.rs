//! Point location and connected conflict cavity for incremental 3-D Delaunay.
//! Monotone IDs keep the same ordering after retired tetrahedra are discarded.
use super::*;

const EMPTY: usize = usize::MAX;
struct Complex {
    cells: Vec<Option<Tet>>,
    sides: BTreeMap<Face, [usize; 2]>,
    last: usize,
}
impl Complex {
    fn insert(&mut self, tet: Tet) -> Result<(), String> {
        let id = self.cells.len();
        for face in tet_faces(tet) {
            let sides = self.sides.entry(key(face)).or_insert([EMPTY; 2]);
            let free = sides
                .iter_mut()
                .find(|i| **i == EMPTY)
                .ok_or("nonmanifold insertion cavity")?;
            *free = id;
        }
        self.last = id;
        self.cells.push(Some(tet));
        Ok(())
    }

    fn neighbor(&self, at: usize, face: Face) -> Option<usize> {
        self.sides[&key(face)]
            .into_iter()
            .find(|&i| i != EMPTY && i != at)
    }

    fn remove(&mut self, id: usize) {
        let tet = self.cells[id].take().expect("active cavity tetrahedron");
        for face in tet_faces(tet) {
            let k = key(face);
            let sides = self.sides.get_mut(&k).expect("active cavity face");
            *sides.iter_mut().find(|s| **s == id).expect("incident cell") = EMPTY;
            if *sides == [EMPTY; 2] {
                self.sides.remove(&k);
            }
        }
    }

    fn locate(&self, points: &[Point3], p: Point3, work: &mut usize) -> Result<usize, String> {
        let mut visited = BTreeSet::new();
        let mut at = self.last;
        while visited.insert(at) {
            charge(work)?;
            let t = self.cells[at].expect("point-location cell");
            let outside = tet_faces(t)
                .into_iter()
                .find(|&f| relative_orientation(points, f, p) > 0.);
            let Some(f) = outside else { return Ok(at) };
            at = self
                .neighbor(at, f)
                .ok_or("point lies outside the enclosing tetrahedron")?;
        }
        // A straight visibility walk can cycle at degeneracies. A containing
        // cell remains an exact starting witness on a face or edge.
        for (id, entry) in self.cells.iter().enumerate() {
            let Some(t) = *entry else { continue };
            charge(work)?;
            if tet_faces(t)
                .into_iter()
                .all(|f| relative_orientation(points, f, p) <= 0.)
            {
                return Ok(id);
            }
        }
        Err("could not locate point in the embedded tetrahedral complex".into())
    }
}

fn charge(work: &mut usize) -> Result<(), String> {
    *work += 1;
    if *work > MAX_CERTIFICATE_TESTS {
        return Err("Delaunay search exceeds the volume fill work budget; use a coarser boundary".into());
    }
    Ok(())
}

pub(super) fn triangulate(
    points: &[Point3],
    seed: Tet,
    order: Vec<u32>,
    work: &mut usize,
) -> Result<Vec<Tet>, String> {
    let mut complex = Complex {
        cells: Vec::new(),
        sides: BTreeMap::new(),
        last: 0,
    };
    complex.insert(seed)?;
    for node in order {
        let p = points[node as usize];
        let witness = complex.locate(points, p, work)?;
        let mut todo = vec![witness];
        let mut visited = BTreeSet::new();
        let mut cavity = BTreeSet::new();
        while let Some(id) = todo.pop() {
            if !visited.insert(id) {
                continue;
            }
            charge(work)?;
            let t = complex.cells[id].expect("active cavity neighbor");
            let [a, b, c, d] = t.map(|v| points[v as usize]);
            if insphere(a, b, c, d, p) <= 0. {
                continue;
            }
            cavity.insert(id);
            todo.extend(tet_faces(t).into_iter().filter_map(|f| complex.neighbor(id, f)));
        }
        if cavity.is_empty() {
            return Err(format!(
                "unresolved Delaunay cavity while inserting boundary vertex {node}"
            ));
        }
        let mut boundary = BTreeMap::new();
        for &id in &cavity {
            for f in tet_faces(complex.cells[id].unwrap()) {
                if complex.neighbor(id, f).is_none_or(|j| !cavity.contains(&j)) {
                    if relative_orientation(points, f, p) >= 0. {
                        return Err(format!(
                            "insertion cavity is not strictly visible from boundary vertex {node}"
                        ));
                    }
                    boundary.insert(key(f), f);
                }
            }
        }
        for id in cavity {
            complex.remove(id);
        }
        for f in boundary.into_values() {
            let [a, b, c] = opposite(f);
            complex.insert([a, b, c, node])?;
        }
    }
    Ok(complex.cells.into_iter().flatten().collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_spheres_hold_for_every_site_in_a_cospherical_grid() {
        let mut sites = Vec::new();
        for x in 0..4 {
            for y in 0..4 {
                for z in 0..4 {
                    sites.push(Vec3::new(x as f64, y as f64, z as f64));
                }
            }
        }
        sites.push(Vec3::new(1.4, 1.75, 1.5));
        let mut work = 0;
        let cells = super::super::delaunay(&sites, &mut work).unwrap();
        let mut p = sites.iter().copied().map(point).collect::<Vec<_>>();
        p.extend(super_tet(&sites).unwrap().map(point));
        let mut used = BTreeSet::new();
        for t in &cells {
            used.extend(*t);
            let [a, b, c, d] = t.map(|i| p[i as usize]);
            assert!(orient3d(a, b, c, d) > 0.);
            for (i, &q) in p.iter().enumerate() {
                if !t.contains(&(i as u32)) {
                    assert!(insphere(a, b, c, d, q) <= 0., "nonempty sphere in {t:?} at {i}");
                }
            }
        }
        assert_eq!(used.len(), p.len());
        let complex = incidence(&cells).unwrap();
        assert_eq!(complex.values().filter(|(_, s)| s.is_none()).count(), 4);
    }
}
