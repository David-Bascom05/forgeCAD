//! Reusable sparse Cholesky factors for a system with prescribed zero displacements.
pub use crate::newton::Blocks;
use crate::newton::{Chol, dissect};
use std::sync::Arc;

/// Symbolic Cholesky plan for an indexed block graph, fixed free-DOF mask and
/// the permutation computed from its original spatial coordinates.
pub struct FixedPlan {
    chol: Arc<Chol>,
    start: Vec<usize>,
    col: Vec<u32>,
}

impl FixedPlan {
    pub fn new(k: &Blocks, xy: &[[f64; 2]], free: &[u8]) -> Option<Self> {
        Self::from_points(k, xy, free)
    }

    /// Use all three spatial coordinates for the volume mesh separator planes.
    pub fn spatial(k: &Blocks, xyz: &[[f64; 3]], free: &[u8]) -> Option<Self> {
        Self::from_points(k, xyz, free)
    }

    fn from_points<const D: usize>(k: &Blocks, positions: &[[f64; D]], free: &[u8]) -> Option<Self> {
        let (start, col) = k.graph();
        if positions.len() != k.nodes() || free.len() != k.nodes() {
            return None;
        }
        let chol = Chol::symbolic(free, &dissect(positions, k), k);
        Some(Self {
            chol: Arc::new(chol),
            start: start.to_vec(),
            col: col.to_vec(),
        })
    }

    /// Bytes for numeric Cholesky panels, including fill, at the prepared restraint mask.
    pub fn numeric_panel_bytes(&self) -> u64 {
        self.chol.numeric_panel_bytes()
    }

    /// Build an independent numeric factor. A graph mismatch or failed pivot
    /// leaves both the plan and previously returned factors usable.
    pub fn factor(&self, k: &Blocks) -> Option<FixedFactor> {
        self.try_factor(k).ok().flatten()
    }

    /// Distinguish insufficient panel storage from an unusable stiffness matrix.
    pub fn try_factor(&self, k: &Blocks) -> Result<Option<FixedFactor>, std::collections::TryReserveError> {
        if k.graph() != (self.start.as_slice(), self.col.as_slice()) || k.val.len() != self.col.len() {
            return Ok(None);
        }
        Ok(self.chol.numeric_panel(&k.val)?.map(|panel| FixedFactor {
            chol: self.chol.clone(),
            panel,
            nodes: k.nodes(),
        }))
    }
}

/// Factorization and coordinate permutation for a single stiffness matrix and free-DOF mask.
pub struct FixedFactor {
    chol: Arc<Chol>,
    panel: Vec<f64>,
    nodes: usize,
}

impl FixedFactor {
    /// XY coordinates supply the nested dissection ordering.
    pub fn new(k: &Blocks, xy: &[[f64; 2]], free: &[u8]) -> Option<Self> {
        let nodes = k.nodes();
        if xy.len() != nodes || free.len() != nodes {
            return None;
        }
        let mut chol = Chol::default();
        chol.pattern(free, &dissect(xy, k), k);
        if !chol.factor(&k.val, None, 0.) {
            return None;
        }
        let (layout, panel) = chol.into_solve_only();
        Some(Self {
            chol: Arc::new(layout),
            panel,
            nodes,
        })
    }

    pub fn solve(&self, loads: &[[f64; 3]]) -> Option<Vec<[f64; 3]>> {
        (loads.len() == self.nodes).then(|| self.solve_rhs(loads))
    }

    fn solve_rhs(&self, loads: &[[f64; 3]]) -> Vec<[f64; 3]> {
        let mut rhs = self
            .chol
            .dofs()
            .iter()
            .map(|&(a, i)| loads[a as usize][i as usize])
            .collect::<Vec<_>>();
        self.chol.solve_panel(&self.panel, &mut rhs);
        let mut disp = vec![[0.; 3]; self.nodes];
        for (&(a, i), v) in self.chol.dofs().iter().zip(rhs) {
            disp[a as usize][i as usize] = v;
        }
        disp
    }
}

/// Solve a positive-definite system with prescribed zero displacements.
pub fn solve_fixed(k: &Blocks, xy: &[[f64; 2]], free: &[u8], loads: &[[f64; 3]]) -> Option<Vec<[f64; 3]>> {
    FixedFactor::new(k, xy, free)?.solve(loads)
}

/// Solve multiple load vectors using the same ordering, pattern and numeric factor.
pub fn solve_fixed_many<const N: usize>(
    k: &Blocks,
    xy: &[[f64; 2]],
    free: &[u8],
    loads: [&[[f64; 3]]; N],
) -> Option<[Vec<[f64; 3]>; N]> {
    let factor = FixedFactor::new(k, xy, free)?;
    if loads.iter().any(|rhs| rhs.len() != factor.nodes) {
        return None;
    }
    Some(loads.map(|rhs| factor.solve_rhs(rhs)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numeric_revisions_preserve_old_factor_and_reject_different_graph() {
        let mut k = Blocks::new(3, &[&[0, 2], &[0, 1]]);
        let xy = [[0., 2.], [1., 0.], [4., 1.]];
        let mask = [5, 3, 7];
        let loads = [[-0.17, 1.2, -0.3], [2.2, -4.1, 0.], [-1.1, 0.6, 3.7]];
        let bits = |f: &FixedFactor| {
            f.solve(&loads)
                .unwrap()
                .into_iter()
                .map(|v| v.map(f64::to_bits))
                .collect::<Vec<_>>()
        };

        let plan = FixedPlan::new(&k, &xy, &mask).unwrap();
        for i in 0..3 {
            let pos = k.at(i, i);
            k.val[pos] = [3.1, 0.1, 0.2, 0.1, 2.8, -0.3, 0.2, -0.3, 4.2];
        }
        let old = plan.factor(&k).unwrap();
        assert_eq!(
            plan.numeric_panel_bytes(),
            std::mem::size_of_val(old.panel.as_slice()) as u64
        );
        let initial = bits(&FixedFactor::new(&k, &xy, &mask).unwrap());
        assert_eq!(bits(&old), initial);
        let mut next = k.zeroed_like();
        assert!(plan.factor(&next).is_none());
        for (dst, src) in next.val.iter_mut().zip(&k.val) {
            *dst = src.map(|v| 1.7 * v);
        }
        let revised = plan.factor(&next).unwrap();
        assert_eq!(
            bits(&revised),
            bits(&FixedFactor::new(&next, &xy, &mask).unwrap())
        );
        assert_ne!(bits(&revised), initial);
        assert_eq!(bits(&old), initial);
        let different = Blocks::new(3, &[&[0, 1], &[1, 2]]);
        assert_eq!(different.val.len(), k.val.len());
        assert!(plan.factor(&different).is_none());
        next.val.pop();
        assert!(plan.factor(&next).is_none());
        assert_eq!(bits(&plan.factor(&k).unwrap()), initial);
    }

    #[test]
    fn retained_factor_replays_original_cholesky_order_for_multiple_loads() {
        // Fully coupled positive definite blocks with selected fixed coordinates.
        let xy = [[2., 1.], [0., 3.], [1., 0.]];
        let free = [3, 4, 5];
        let mut k = Blocks::new(3, &[&[0, 1, 2]]);
        for i in 0..3 {
            for j in 0..3 {
                let slot = k.at(i, j);
                for a in 0..3 {
                    for b in 0..3 {
                        k.val[slot][3 * a + b] = if i == j && a == b {
                            19. + (i + a) as f64
                        } else {
                            0.15 * (1 + i + j + a + b) as f64
                        };
                    }
                }
            }
        }
        let a = [[-1., 3.5, 1.], [3.7, 18., -5.], [0.01, 0., -12.]];
        let b = [[2.8, 0.1, -5.], [0., 1., 4.], [-3.2, 8., 6.]];
        let retained = FixedFactor::new(&k, &xy, &free).unwrap();
        let many = solve_fixed_many(&k, &xy, &free, [&a, &b, &a]).unwrap();
        // Direct reference to the pre-extraction operations, including gather and scatter.
        let mut original = Chol::default();
        original.pattern(&free, &dissect(&xy, &k), &k);
        assert!(original.factor(&k.val, None, 0.));
        for (load, batched) in [&a, &b, &a].into_iter().zip(many) {
            let mut rhs: Vec<_> = original
                .dofs()
                .iter()
                .map(|&(i, j)| load[i as usize][j as usize])
                .collect();
            original.solve(&mut rhs);
            let mut expected = [[0_u64; 3]; 3];
            for (&(i, j), x) in original.dofs().iter().zip(rhs) {
                expected[i as usize][j as usize] = x.to_bits();
            }
            for result in [
                retained.solve(load).unwrap(),
                solve_fixed(&k, &xy, &free, load).unwrap(),
                batched,
            ] {
                assert_eq!(
                    result.iter().map(|row| row.map(f64::to_bits)).collect::<Vec<_>>(),
                    expected
                );
            }
        }
        assert!(retained.solve(&[]).is_none());
    }
}
