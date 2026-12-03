//! Structured Tet10 meshes of mapped blocks. A unit parameter cube is cut into `n` cells per
//! direction, each cell into six Kuhn tetrahedra that share its main diagonal, so neighbouring
//! cells conform. Every node, midside nodes included, is placed by the map. Curved boundaries are
//! therefore interpolated at the quadratic nodes, as a CAD-bound mesher would place them.
use forge_fea::EDGES;
use forge_math::Vec3;
use std::collections::BTreeMap;

pub struct Block {
    pub points: Vec<Vec3>,
    /// Parameter coordinates of each node in [0, 1]^3.
    pub params: Vec<[f64; 3]>,
    pub cells: Vec<[usize; 10]>,
    /// Boundary Tri6 faces wound outward, keyed by (axis, side): side 0 at parameter 0, 1 at 1.
    pub faces: BTreeMap<(usize, usize), Vec<[usize; 6]>>,
    pub n: [usize; 3],
}

impl Block {
    pub fn new(n: [usize; 3], map: impl Fn([f64; 3]) -> Vec3) -> Self {
        let size = n.map(|k| 2 * k + 1);
        let index = |p: [usize; 3]| (p[2] * size[1] + p[1]) * size[0] + p[0];
        let mut ids = vec![usize::MAX; size[0] * size[1] * size[2]];
        let mut lattice = Vec::new();
        let mut raw = Vec::new();
        let perms = [[0, 1, 2], [0, 2, 1], [1, 0, 2], [1, 2, 0], [2, 0, 1], [2, 1, 0]];
        for k in 0..n[2] {
            for j in 0..n[1] {
                for i in 0..n[0] {
                    for perm in perms {
                        let mut v = [[2 * i, 2 * j, 2 * k]; 4];
                        for s in 0..3 {
                            v[s + 1] = v[s];
                            v[s + 1][perm[s]] += 2;
                        }
                        // orientation in parameter space: an even permutation is positive
                        let even = matches!(perm, [0, 1, 2] | [1, 2, 0] | [2, 0, 1]);
                        if !even {
                            v.swap(1, 2);
                        }
                        let mut cell = [[0; 3]; 10];
                        cell[..4].copy_from_slice(&v);
                        for (e, (a, b)) in EDGES.into_iter().enumerate() {
                            cell[4 + e] = std::array::from_fn(|c| (v[a][c] + v[b][c]) / 2);
                        }
                        raw.push(cell);
                    }
                }
            }
        }
        // number nodes in lattice order, so the numbering never depends on visiting order
        for cell in &raw {
            for p in cell {
                ids[index(*p)] = 0;
            }
        }
        for z in 0..size[2] {
            for y in 0..size[1] {
                for x in 0..size[0] {
                    let at = index([x, y, z]);
                    if ids[at] == 0 {
                        ids[at] = lattice.len();
                        lattice.push([x, y, z]);
                    }
                }
            }
        }
        let params: Vec<[f64; 3]> = lattice
            .iter()
            .map(|p| std::array::from_fn(|c| p[c] as f64 / (2 * n[c]) as f64))
            .collect();
        let points = params.iter().map(|&p| map(p)).collect();
        let cells: Vec<[usize; 10]> = raw.iter().map(|c| c.map(|p| ids[index(p)])).collect();
        // boundary faces: the three corners share an extreme lattice coordinate
        let sides = [[0, 1, 2], [0, 1, 3], [1, 2, 3], [2, 0, 3]];
        let mut faces = BTreeMap::<(usize, usize), Vec<[usize; 6]>>::new();
        for (c, cell) in raw.iter().zip(&cells) {
            for side in sides {
                for axis in 0..3 {
                    let v = side.map(|s| c[s][axis]);
                    if v[0] != v[1] || v[1] != v[2] || (v[0] != 0 && v[0] != 2 * n[axis]) {
                        continue;
                    }
                    let opposite = (0..4).find(|s| !side.contains(s)).unwrap_or(3);
                    let face_param = side.map(|s| c[s].map(|x| x as f64));
                    let o = c[opposite].map(|x| x as f64);
                    let sub = |a: [f64; 3], b: [f64; 3]| [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
                    let (e1, e2, e3) = (
                        sub(face_param[1], face_param[0]),
                        sub(face_param[2], face_param[0]),
                        sub(o, face_param[0]),
                    );
                    let normal = [
                        e1[1] * e2[2] - e1[2] * e2[1],
                        e1[2] * e2[0] - e1[0] * e2[2],
                        e1[0] * e2[1] - e1[1] * e2[0],
                    ];
                    let inward = normal[0] * e3[0] + normal[1] * e3[1] + normal[2] * e3[2] > 0.;
                    let corners = if inward { [side[0], side[2], side[1]] } else { side };
                    let mid = |a: usize, b: usize| {
                        let e = EDGES
                            .iter()
                            .position(|&(p, q)| (p, q) == (a, b) || (q, p) == (a, b));
                        cell[4 + e.unwrap_or(0)]
                    };
                    let face = [
                        cell[corners[0]],
                        cell[corners[1]],
                        cell[corners[2]],
                        mid(corners[0], corners[1]),
                        mid(corners[1], corners[2]),
                        mid(corners[2], corners[0]),
                    ];
                    faces
                        .entry((axis, usize::from(v[0] != 0)))
                        .or_default()
                        .push(face);
                }
            }
        }
        Self {
            points,
            params,
            cells,
            faces,
            n,
        }
    }

    /// Nodes whose parameter coordinate `axis` equals `value` (0 or 1, or a lattice value).
    pub fn nodes_at(&self, axis: usize, value: f64) -> Vec<usize> {
        (0..self.points.len())
            .filter(|&i| (self.params[i][axis] - value).abs() < 1e-12)
            .collect()
    }

    pub fn face(&self, axis: usize, side: usize) -> &[[usize; 6]] {
        self.faces.get(&(axis, side)).map_or(&[], Vec::as_slice)
    }

    /// Move every midside node to the midpoint of its corners (straight-sided elements).
    pub fn straighten(&mut self) {
        for cell in &self.cells {
            for (e, (a, b)) in EDGES.into_iter().enumerate() {
                self.points[cell[4 + e]] = (self.points[cell[a]] + self.points[cell[b]]) * 0.5;
            }
        }
    }

    /// Shift interior corner nodes by up to `amount` of a parameter cell, deterministically, then
    /// straighten: a distorted straight-sided mesh for patch tests.
    pub fn distort(&mut self, amount: f64, map: impl Fn([f64; 3]) -> Vec3) {
        let mut state = 0x9e37_79b9_7f4a_7c15_u64;
        let mut next = || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state >> 11) as f64 / (1u64 << 53) as f64 - 0.5
        };
        let corner = |p: [f64; 3], n: [usize; 3]| {
            (0..3).all(|c| {
                let v = p[c] * n[c] as f64;
                (v - v.round()).abs() < 1e-9
            })
        };
        for i in 0..self.points.len() {
            let p = self.params[i];
            let interior = p.iter().all(|&v| v > 1e-12 && v < 1. - 1e-12);
            let shift: [f64; 3] = std::array::from_fn(|_| next());
            if interior && corner(p, self.n) {
                let q = std::array::from_fn(|c| p[c] + amount * shift[c] / self.n[c] as f64);
                self.points[i] = map(q);
            }
        }
        self.straighten();
    }

    /// Smallest and largest certified Tet10 volumes (None if a cell is not positive).
    pub fn certified(&self) -> Option<(f64, f64)> {
        let mut range = (f64::INFINITY, 0_f64);
        for cell in &self.cells {
            let v = forge_fea::positive_volume(&cell.map(|i| self.points[i]))?;
            range = (range.0.min(v), range.1.max(v));
        }
        Some(range)
    }
}
