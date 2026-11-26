//! Eliminate one common axial displacement exactly by a scalar Schur complement.
use forge_thermo::sparse::{Blocks, FixedFactor};

pub(super) struct TiedFactor {
    fixed: FixedFactor,
    g: Vec<[f64; 3]>,
    response: Vec<[f64; 3]>,
    tied: Vec<bool>,
    reduced: f64,
}

impl TiedFactor {
    pub(super) fn new(k: &Blocks, xy: &[[f64; 2]], free: &[u8], tied: &[bool]) -> Option<Self> {
        if tied.len() != free.len() || xy.len() != free.len() {
            return None;
        }
        let fixed = FixedFactor::new(k, xy, &effective_mask(free, tied))?;
        Self::with_fixed(k, fixed, tied)
    }

    /// Recompute the numeric Schur data for a new stiffness matrix.
    pub(super) fn with_fixed(k: &Blocks, fixed: FixedFactor, tied: &[bool]) -> Option<Self> {
        // c is a unit Z displacement at all tied nodes. g = K c.
        let mut g = vec![[0.; 3]; tied.len()];
        let mut stiffness = 0.;
        for (i, row) in g.iter_mut().enumerate() {
            for (slot, j) in k.row(i) {
                if tied[j] {
                    for (v, block) in row.iter_mut().zip(k.val[slot].as_chunks::<3>().0) {
                        *v += block[2];
                    }
                }
            }
            if tied[i] {
                stiffness += row[2];
            }
        }
        let response = fixed.solve(&g)?;
        let mut reduced = stiffness;
        for (g, v) in g.iter().flatten().zip(response.iter().flatten()) {
            reduced -= g * v;
        }
        if !reduced.is_finite() || reduced <= 128. * f64::EPSILON * stiffness.abs() {
            return None;
        }
        Some(Self {
            fixed,
            g,
            response,
            tied: tied.to_vec(),
            reduced,
        })
    }

    pub(super) fn solve(&self, loads: &[[f64; 3]]) -> Option<Vec<[f64; 3]>> {
        let mut u = self.fixed.solve(loads)?;
        let mut applied = 0.;
        for (load, &on) in loads.iter().zip(&self.tied) {
            if on {
                applied += load[2];
            }
        }
        for (g, u) in self.g.iter().flatten().zip(u.iter().flatten()) {
            applied -= g * u;
        }
        let axial = applied / self.reduced;
        for ((row, v), &on) in u.iter_mut().zip(&self.response).zip(&self.tied) {
            for (value, delta) in row.iter_mut().zip(v) {
                *value -= delta * axial;
            }
            if on {
                row[2] = axial;
            }
        }
        Some(u)
    }
}

pub(super) fn effective_mask(free: &[u8], tied: &[bool]) -> Vec<u8> {
    free.iter()
        .zip(tied)
        .map(|(&mask, &on)| if on { mask & !4 } else { mask })
        .collect()
}

#[cfg(test)]
fn solve(
    k: &Blocks,
    xy: &[[f64; 2]],
    free: &[u8],
    loads: &[[f64; 3]],
    tied: &[bool],
) -> Option<Vec<[f64; 3]>> {
    TiedFactor::new(k, xy, free, tied)?.solve(loads)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn common_coordinate_follows_the_sum_of_its_loads() {
        // For (x0,z0,z1), diagonals (4,3,5), couplings K_xz=(1,2). Tying
        // z0=z1 gives the dense matrix [[4,3],[3,8]] and RHS [7,8].
        let mut k = Blocks::new(2, &[&[0, 1]]);
        let aa = k.at(0, 0);
        let ab = k.at(0, 1);
        let ba = k.at(1, 0);
        let bb = k.at(1, 1);
        k.val[aa] = [4., 0., 1., 0., 1., 0., 1., 0., 3.];
        k.val[ab][2] = 2.;
        k.val[ba][6] = 2.;
        k.val[bb][8] = 5.;
        let u = solve(
            &k,
            &[[0., 0.], [1., 0.]],
            &[5, 4],
            &[[7., 0., 6.], [0., 0., 2.]],
            &[true, true],
        )
        .unwrap();
        assert!((u[0][0] - 32. / 23.).abs() < 1e-14);
        assert!((u[0][2] - 11. / 23.).abs() < 1e-14);
        assert_eq!(u[0][2], u[1][2]);
        let xy = [[0., 0.], [1., 0.]];
        let factor = TiedFactor::new(&k, &xy, &[5, 4], &[true, true]).unwrap();
        // These bit patterns follow the original scalar Schur update, including
        // its subtractions and the contribution of each individual tied load.
        for (loads, x, z) in [
            (
                [[7., 0., 6.], [0., 0., 2.]],
                0x3ff642c8590b2164,
                0x3fde9bd37a6f4dea,
            ),
            (
                [[-2.3, 0., 8.1], [0., 0., -3.7]],
                0xbff5fb8c3e54975f,
                0x3ff10b21642c8590,
            ),
            (
                [[17.25, 0., -12.5], [0., 0., 19.25]],
                0x40147a6f4de9bd38,
                0xbff137a6f4de9bd3,
            ),
        ] {
            let expected = [[x, 0, z], [0, 0, z]];
            let replay = factor.solve(&loads).unwrap();
            let once = solve(&k, &xy, &[5, 4], &loads, &[true, true]).unwrap();
            for solution in [replay, once] {
                assert_eq!(
                    solution
                        .iter()
                        .map(|row| row.map(f64::to_bits))
                        .collect::<Vec<_>>(),
                    expected
                );
            }
        }
        assert!(factor.solve(&[]).is_none());
    }
}
