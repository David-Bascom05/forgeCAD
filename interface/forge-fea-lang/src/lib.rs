//! First-party shell preprocessing shared by native command-line and interactive study tools.
pub mod assembly;
pub mod ccx;
mod edge_swap;
mod edit;
pub mod mesh_control;
pub use edge_swap::{
    EdgeSplit, EdgeSwap, EdgeSwapState, ShellEdgeEdit, append_edge_split, append_edge_swap, apply_edge_edit,
};
/// How a model of this many free unknowns solves, in words: see `forge_fea::general::solve_method`.
pub use forge_fea::general::solve_method;
pub mod imported_plate;
mod imported_solid;
pub mod shell;
mod signature;
pub mod solid;
pub mod solid_edit;
pub use assembly::{AssemblyCache, AssemblyDefinition, AssemblyPreview, PlacedSheet};
pub use edit::set_hole_size;
use forge_lang::syntax::{self, ExprKind, StmtKind, Unit};
use forge_math::Vec3;
pub use shell::{Patch, Preview, ShellMesh, preview, source_part};
use std::collections::BTreeMap;

pub type Fields<'a> = BTreeMap<&'a str, &'a ExprKind>;

pub fn fields(prog: &[syntax::Stmt]) -> Result<Fields<'_>, String> {
    if !matches!(prog.first().map(|s|&s.kind),Some(StmtKind::Expr(e)) if matches!(&e.kind,ExprKind::Name(s) if s=="structural"))
    {
        return Err("study must start with structural".into());
    }
    let mut fields = BTreeMap::new();
    for st in prog.iter().skip(1) {
        let StmtKind::Assign { name, value } = &st.kind else {
            return Err("expected a study field assignment".into());
        };
        if fields.insert(name.as_str(), &value.kind).is_some() {
            return Err(format!("duplicate field {name}"));
        }
    }
    Ok(fields)
}

pub fn scalar(v: &ExprKind) -> Result<f64, String> {
    match v {
        ExprKind::Num(x, Unit::None) if x.is_finite() => Ok(*x),
        ExprKind::Neg(e) => Ok(-scalar(&e.kind)?),
        _ => Err("expected a finite number in the field's stated units".into()),
    }
}
pub fn force_vector(v: &ExprKind, label: &str) -> Result<Vec3, String> {
    if let ExprKind::Tuple(components) = v
        && let [x, y, z] = components.as_slice()
    {
        return Ok(Vec3::new(scalar(&x.kind)?, scalar(&y.kind)?, scalar(&z.kind)?));
    }
    Err(format!("{label} requires three components"))
}

pub fn string(v: &ExprKind) -> Result<String, String> {
    match v {
        ExprKind::Str(s) if !s.is_empty() => Ok(s.clone()),
        _ => Err("expected a nonempty quoted name, selector or path".into()),
    }
}
