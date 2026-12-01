//! `forgecad cam F certify [--strict] [--json]`: the release check (forge_cam_lang::release) of
//! a machining document read from a file: a turning document with the exact in-process stock,
//! a milling one with each placed setup's program run on its machine.
use forge_cam_lang::release::{self, Release};
use std::path::Path;

/// The document at `path`, checked whole.
pub fn certify(path: &Path) -> Result<Release, String> {
    let src = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let dir = path.parent().map(Path::to_path_buf).unwrap_or_default();
    let file = path.display().to_string();
    if forge_turn_lang::is_turning(&src) {
        let cam = forge_turn_lang::run_checked(&src, &dir);
        let ops: Vec<_> = cam
            .ops
            .iter()
            .map(|o| (o.name.clone(), o.status.clone(), o.refusal.clone()))
            .collect();
        let progs: Vec<_> = cam
            .programs
            .iter()
            .map(|p| (p.name.clone(), p.text.is_some(), p.error.clone()))
            .collect();
        return Ok(release::of_turning(
            file,
            cam.certification(),
            &cam.errors,
            &ops,
            &progs,
        ));
    }
    let cam = forge_cam_lang::run(&src, &dir);
    Ok(release::of_milling(&cam, file))
}
