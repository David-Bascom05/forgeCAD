//! Eliminate one common axial displacement exactly by a scalar Schur complement.
use forge_thermo::sparse::{Blocks, solve_fixed_many};

pub(super) fn solve(
    k: &Blocks,
    xy: &[[f64; 2]],
    free: &[u8],
    loads: &[[f64; 3]],
    tied: &[bool],
) -> Option<Vec<[f64; 3]>> {
    // c is a unit Z displacement at all tied nodes. g = K c; c^T K c is its stiffness.
    let mut g = vec![[0.; 3]; free.len()];
    let mut masks = free.to_vec();
    let (mut stiffness, mut applied) = (0., 0.);
    for (i, row) in g.iter_mut().enumerate() {
        for (slot, j) in k.row(i) {
            if tied[j] {
                for (v, block) in row.iter_mut().zip(k.val[slot].as_chunks::<3>().0) {
                    *v += block[2];
                }
            }
        }
        if tied[i] {
            masks[i] &= !4;
            stiffness += row[2];
            applied += loads[i][2];
        }
    }
    let [mut u, response] = solve_fixed_many(k, xy, &masks, [loads, &g])?;
    let mut reduced = stiffness;
    for ((g, u), v) in g
        .iter()
        .flatten()
        .zip(u.iter().flatten())
        .zip(response.iter().flatten())
    {
        applied -= g * u;
        reduced -= g * v;
    }
    if !reduced.is_finite() || reduced <= 128. * f64::EPSILON * stiffness.abs() {
        return None;
    }
    let axial = applied / reduced;
    for ((row, v), &on) in u.iter_mut().zip(response).zip(tied) {
        for (value, delta) in row.iter_mut().zip(v) {
            *value -= delta * axial;
        }
        if on {
            row[2] = axial;
        }
    }
    Some(u)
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
    }
}
