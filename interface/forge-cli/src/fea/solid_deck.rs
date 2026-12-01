//! Standalone CalculiX small-strain, isotropic elastic C3D10 case (mm, N, MPa); the text is
//! forge_fea_lang::solid::deck's, published atomically here.
use forge_fea::Mesh;
use forge_fea_lang::solid::{Study, deck};
use std::{io::Write as _, path::Path};

pub(super) fn export(
    path: &Path,
    mesh: &Mesh,
    study: &Study,
    restraints: Option<(&[u8], &[usize])>,
) -> Result<(), String> {
    if path.extension().and_then(|s| s.to_str()) != Some("inp") {
        return Err("--solid-deck output requires .inp extension".into());
    }
    let out = deck::text(mesh, study, restraints)?;
    super::assembly_deck::publish(path, |f| f.write_all(out.as_bytes()).map_err(|e| e.to_string()))
}
