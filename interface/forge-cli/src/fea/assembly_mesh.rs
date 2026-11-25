//! The CLI couples only fully assigned meshes within its realization budget.
pub(super) use forge_fea_lang::assembly::{PlacedSheet, Scene, run};
use forge_lang::syntax::Stmt;
use std::path::Path;

pub(super) fn scene(path: &Path, manifest: &[Stmt]) -> Result<Scene, String> {
    forge_fea_lang::assembly::scene(path, manifest, super::assembly_seam::check_budget)
}
