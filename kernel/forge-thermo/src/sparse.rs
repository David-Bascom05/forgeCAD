//! Reusable sparse Cholesky factors for a system with prescribed zero displacements.
pub use crate::newton::Blocks;
use crate::newton::{Chol, dissect};

/// Factorization and coordinate permutation for a single stiffness matrix and free-DOF mask.
pub struct FixedFactor {
    chol: Chol,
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
        Some(Self {
            chol: chol.into_solve_only(),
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
        self.chol.solve(&mut rhs);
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
