//! One conforming full-face bond, one global force and one exterior clamp.
use super::{PlacedSheet, SolidDefinition};
use crate::{Fields, force_vector, solid, string};
use forge_fea::{Mesh, ResultField, bonded_pair, solve};
use forge_lang::syntax::ExprKind;
use forge_math::Vec3;
use std::collections::BTreeMap;

pub struct BondedSolution {
    pub mesh: Mesh,
    pub field: ResultField,
    pub material: solid::Study,
    pub report: String,
}

pub(super) struct Case {
    name: String,
    left: String,
    right: String,
    force: Vec3,
}

impl Case {
    pub fn read(fields: &Fields<'_>, name: &str) -> Result<Self, String> {
        let Some(ExprKind::List(interfaces)) = fields.get("solid_interfaces") else {
            return Err(
                "a solid case requires solid_interfaces = [(left.loaded, right.fixed)] with quoted endpoints"
                    .into(),
            );
        };
        let [interface] = interfaces.as_slice() else {
            return Err("the solid case requires exactly one fully matching interface".into());
        };
        let ExprKind::Tuple(ends) = &interface.kind else {
            return Err("solid interface requires an endpoint pair".into());
        };
        let [first, second] = ends.as_slice() else {
            return Err("solid interface requires two endpoints".into());
        };
        let left = string(&first.kind)?
            .strip_suffix(".loaded")
            .filter(|s| !s.is_empty())
            .ok_or("first solid interface endpoint must select occurrence.loaded")?
            .to_owned();
        let right = string(&second.kind)?
            .strip_suffix(".fixed")
            .filter(|s| !s.is_empty())
            .ok_or("second solid interface endpoint must select occurrence.fixed")?
            .to_owned();
        if left == right {
            return Err("a solid bond must connect distinct physical occurrences".into());
        }
        let Some(ExprKind::Map(cases)) = fields.get("solid_cases") else {
            return Err("solid_cases requires a named case map".into());
        };
        let mut all = BTreeMap::new();
        for (label, expr) in cases {
            if all.insert(label.as_str(), &expr.kind).is_some() {
                return Err(format!("duplicate solid case {label}"));
            }
        }
        let Some(ExprKind::Map(values)) = all.remove(name) else {
            return Err(format!("unknown or invalid solid case {name}"));
        };
        let mut opts = BTreeMap::new();
        for (label, value) in values {
            if opts.insert(label.as_str(), &value.kind).is_some() {
                return Err(format!("duplicate solid case field {label}"));
            }
        }
        let Some(ExprKind::List(fixed)) = opts.remove("fixed") else {
            return Err("solid case requires a fixed list".into());
        };
        let [support] = fixed.as_slice() else {
            return Err("solid case needs one exterior clamp".into());
        };
        if string(&support.kind)? != format!("{left}.fixed") {
            return Err(format!("solid case clamp must be {left}.fixed"));
        }
        if string(opts.remove("loaded").ok_or("missing solid case loaded patch")?)?
            != format!("{right}.loaded")
        {
            return Err(format!("solid case load must be {right}.loaded"));
        }
        let force = force_vector(
            opts.remove("force_n").ok_or("missing solid case force_n")?,
            "force_n",
        )?;
        if !force.length().is_finite() || force.length() == 0. {
            return Err("solid case requires a finite nonzero global force".into());
        }
        if let Some(unknown) = opts.keys().next() {
            return Err(format!("unknown solid case field {unknown}"));
        }
        Ok(Self {
            name: name.to_owned(),
            left,
            right,
            force,
        })
    }

    pub fn solve(
        &self,
        places: &[PlacedSheet],
        models: &[SolidDefinition],
        unassigned: usize,
    ) -> Result<BondedSolution, String> {
        if places.len() != 2 || unassigned != 0 {
            return Err("a bonded pair requires exactly two fully assigned physical occurrences".into());
        }
        let find = |name: &str| {
            places
                .iter()
                .find(|p| p.name == name)
                .ok_or_else(|| format!("solid bond occurrence {name} is not assigned"))
        };
        let lp = find(&self.left)?;
        let rp = find(&self.right)?;
        let left = &models[lp.definition].preview;
        let right = &models[rp.definition].preview;
        let mat = &left.study;
        let other = &right.study;
        if mat.e != other.e || mat.nu != other.nu {
            return Err("the bonded pair requires one homogeneous material".into());
        }
        let joined = bonded_pair(&left.domain.mesh, lp.pose, &right.domain.mesh, rp.pose)?;
        let field = solve(&joined.mesh, mat.e, mat.nu, self.force)?;
        let energy = 0.5 * self.force.dot(field.mean_loaded_u);
        let report = format!(
            "solid bonded case {}\ninterface {}.loaded to {}.fixed\nshared Tri6 faces {}\nshared nodes {}\nTet10 elements {}\nnodes {}\nyoung MPa {}\npoisson {}\nworld force N {:?}\nreaction N {:?}\nmean loaded displacement mm {:?}\nstrain energy N mm {:.12}\nfree residual N {:.6e}\nmoment imbalance N mm {:?}\n",
            self.name,
            self.left,
            self.right,
            joined.shared_faces,
            joined.shared_nodes,
            joined.mesh.cells.len(),
            joined.mesh.points.len(),
            mat.e,
            mat.nu,
            self.force,
            field.reaction,
            field.mean_loaded_u,
            energy,
            field.free_residual_n,
            field.moment_error
        );
        let mut material = mat.clone();
        material.force = self.force;
        Ok(BondedSolution {
            mesh: joined.mesh,
            field,
            material,
            report,
        })
    }
}
