//! A file's URDF by the one path every caller takes: `forgecad export F urdf`, `build` of a URDF
//! setup, and the app's URDF environment (its view and its Export URDF). A part or an assembly is
//! exported as it is; a URDF setup (`forge_lang::urdf`) has its source built and its overrides
//! put on top, or, unlinked (`source(none)`), its own links and joints.

use crate::{Exported, Options, UrdfError, doc};
use std::path::{Path, PathBuf};

/// How a caller reads a file: its path as read (canonical, or as given) and its text. The CLI's
/// session reads through its own cache; the app through its filesystem (a page's is in memory).
pub type Read<'a> = &'a mut dyn FnMut(&Path) -> Result<(PathBuf, String), String>;

/// The robot's name for a file (its URDF's `<robot name>`): a URDF setup's by its file name
/// (`arm.urdf.fg` → `arm`), anything else's its stem.
pub fn name_of(file: &str, src: &str) -> String {
    if doc::is_setup(src) {
        return forge_lang::urdf::setup_name(file);
    }
    Path::new(file)
        .file_stem()
        .map_or_else(|| "part".into(), |n| n.to_string_lossy().into_owned())
}

/// The folder a URDF is written to beside its file, as `forgecad export F urdf` writes it:
/// `arm.fg` and its default setup `arm.urdf.fg` both → `arm_urdf`.
pub fn out_dir(file: &str) -> String {
    let stem = file
        .strip_suffix(forge_lang::urdf::SETUP_SUFFIX)
        .filter(|s| !s.is_empty() && !s.ends_with(['/', '\\']))
        .or_else(|| file.strip_suffix(".fg"))
        .unwrap_or(file);
    format!("{stem}_urdf")
}

/// The file at `path` (text `src`) as URDF, named `name`. The outer error is the reader's (a file
/// it cannot read); the inner the export's typed refusal.
pub fn export(
    path: &Path,
    src: &str,
    name: &str,
    o: &Options,
    root: Option<PathBuf>,
    read: Read,
) -> Result<Result<Exported, UrdfError>, String> {
    let doc_dir = path.parent().map(Path::to_path_buf);
    let (doc, src_path, src_text) = if doc::is_setup(src) {
        let r = match doc::read(src, doc_dir.as_deref()) {
            Ok(r) => r,
            Err(es) => {
                let t: Vec<String> = es.iter().map(ToString::to_string).collect();
                return Ok(Err(UrdfError::Setup(t.join("; "))));
            }
        };
        let Some(sp) = r.source_path.clone() else {
            return Ok(crate::export_unlinked(name, o, &r));
        };
        let (sp, text) = read(&sp)?;
        (Some(r), sp, text)
    } else {
        (None, path.to_path_buf(), src.to_string())
    };
    let dir = src_path.parent().map(Path::to_path_buf);
    let opts = forge_lang::Options {
        dir: dir.clone(),
        root,
        render: true,
        kin: true,
        overlap: false,
        ..forge_lang::Options::default()
    };
    let run = forge_lang::run(&src_text, opts, Default::default()).0;
    Ok(crate::export_setup(&run, name, dir.as_deref(), o, doc.as_ref()))
}

impl Exported {
    /// The files its ZIP holds, by their paths in it (`NAME.urdf`, `meshes/*.stl`): what a
    /// folder written from it holds, byte for byte.
    pub fn files(&self) -> Vec<(String, &[u8])> {
        let mut out = vec![(format!("{}.urdf", self.name), self.urdf.as_bytes())];
        out.extend(self.meshes.iter().map(|(n, b)| (n.clone(), b.as_slice())));
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_and_folders() {
        let setup = "urdf\nsrc = source(\"arm.fg\")\n";
        assert_eq!(name_of("d/arm.urdf.fg", setup), "arm");
        // not a setup: named by its stem
        assert_eq!(name_of("d/old_robot.fg", "robot\n"), "old_robot");
        assert_eq!(name_of("d/plate.fg", "sketch s(on: xy) {}\n"), "plate");
        assert_eq!(out_dir("d/arm.urdf.fg"), "d/arm_urdf");
        assert_eq!(out_dir("d/arm.fg"), "d/arm_urdf");
        assert_eq!(out_dir("d/.urdf.fg"), "d/.urdf_urdf");
    }
}
