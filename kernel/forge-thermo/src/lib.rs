//! Thermoforming: the user models the part's shape, and the rest is generated from it. The
//! shape's surface is the part's inner skin (a male mould) or its outer one (female); the formed
//! part is that surface offset by the sheet's thickness, trimmed, with its flange; the mould is the
//! shape grown by the shrink, on a base or in a block, vented. The shop's checks and the wall's
//! thickness run on every build. Sources: research/thermoform/.
pub mod build;
pub mod checks;
pub mod field;
pub mod fit;
pub mod material;
mod newton;

/// First-party sparse block factorization shared with structural analysis.
pub mod sparse {
    pub use crate::newton::Blocks;
    use crate::newton::{Chol, dissect};

    /// Solve a positive-definite system with prescribed zero displacement at fixed nodes.
    /// XY coordinates supply the dissection ordering. Each call builds its own symbolic pattern.
    pub fn solve_fixed(
        k: &Blocks,
        xy: &[[f64; 2]],
        free: &[u8],
        loads: &[[f64; 3]],
    ) -> Option<Vec<[f64; 3]>> {
        solve_fixed_many(k, xy, free, [loads]).map(|[x]| x)
    }

    /// Solve multiple load vectors using the same ordering, pattern and numeric factor.
    pub fn solve_fixed_many<const N: usize>(
        k: &Blocks,
        xy: &[[f64; 2]],
        free: &[u8],
        loads: [&[[f64; 3]]; N],
    ) -> Option<[Vec<[f64; 3]>; N]> {
        let mut chol = Chol::default();
        chol.pattern(free, &dissect(xy, k), k);
        if !chol.factor(&k.val, None, 0.) {
            return None;
        }
        Some(loads.map(|loads| {
            let mut rhs = chol
                .dofs()
                .iter()
                .map(|&(a, i)| loads[a as usize][i as usize])
                .collect::<Vec<_>>();
            chol.solve(&mut rhs);
            let mut disp = vec![[0.; 3]; free.len()];
            for (&(a, i), v) in chol.dofs().iter().zip(rhs) {
                disp[a as usize][i as usize] = v;
            }
            disp
        }))
    }
}
pub mod prepare;
pub mod scale;
pub mod sdf;
pub mod simulated;
pub mod stretch;
pub mod surface;

pub use build::{FormError, Formed, Report, Spec, Tool, analyse, form, plane_frame};
pub use checks::{Violation, check};
pub use field::{Field, Region, Valley};
pub use material::{
    Curve, DataError, Fit, FormShop, LawAt, Machine, Material, PerT, from_record, placeholder, shop_of,
    unsourced,
};
pub use prepare::{Given, Prepared, prepare};
pub use scale::{Unscalable, scaled};
pub use simulated::{
    MeshMass, OnTool, PartMesh, Simulated, ToolSide, WallField, blank, mesh_mass, part_mesh, simulated,
    simulated_from, simulated_on, simulated_part,
};
pub use stretch::{Clamp, Heat, Law, Plug, Process, Shift, Step, Stretch, Surface, plug_fits, stretch};

#[cfg(test)]
mod bench;
#[cfg(test)]
mod tests;
