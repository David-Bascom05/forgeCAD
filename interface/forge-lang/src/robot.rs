//! The URDF setup document (research/export/urdf-editor.md): a `.fg` whose first statement is
//! `urdf` (or `robot`, its first spelling, read the same forever), holding what a URDF of its
//! assembly needs on top of it. What the language knows of it itself — that a source is one, the
//! words its statements and values are called by, and the file names setups go by. Its reader,
//! evaluator and edits are `forge_urdf::robot`, kept out of this crate (the language's own code
//! generation is the speed gate's).
//!
//! File names: an assembly `arm.fg`'s setups sit beside it as `arm.urdf.fg` (its default) and
//! `arm.NAME.urdf.fg` (more); `arm_robot.fg`, the first convention, is still read as one.

use crate::syntax::{self, Expr, ExprKind, StmtKind};

/// A URDF setup's first statement, as new setups are written.
pub const HEADER: &str = "urdf";

/// The first statement's first spelling: read as `urdf`, never written.
pub const LEGACY_HEADER: &str = "robot";

/// Its statement calls (`NAME = call(..)` or `call(..)`).
pub const STATEMENTS: [&str; 16] = [
    "source",
    "link",
    "frame",
    "joint",
    "root",
    "cut",
    "freeze",
    "merge",
    "drop",
    "visual",
    "collision",
    "collisions",
    "inertial",
    "transmission",
    "actuation",
    "shared",
];

/// Its value calls.
pub const VALUES: [&str; 6] = ["pose", "box", "cylinder", "sphere", "capsule", "mesh"];

/// Names a robot document's values are read as before any binding (`hull`, `none`): binding one
/// would be shadowed silently, so it is refused.
pub const RESERVED: [&str; 2] = ["hull", "none"];

/// Whether a source is a URDF setup (`urdf`, or the older `robot`, first).
pub fn is_robot(src: &str) -> bool {
    let Ok(p) = syntax::parse(src) else {
        return false;
    };
    match p.first().map(|s| &s.kind) {
        Some(StmtKind::Expr(Expr {
            kind: ExprKind::Name(n),
            ..
        })) if n == HEADER => true,
        Some(StmtKind::Expr(Expr {
            kind: ExprKind::Name(n),
            ..
        })) if n == "robot" => true,
        _ => false,
    }
}

/// `is_robot` by the name the document kind goes by now.
pub fn is_urdf_setup(src: &str) -> bool {
    is_robot(src)
}

/// The default setup's suffix: `arm.fg`'s is `arm.urdf.fg`.
pub const SETUP_SUFFIX: &str = ".urdf.fg";

/// The first convention's suffix: `arm.fg`'s robot document was `arm_robot.fg`.
pub const LEGACY_SUFFIX: &str = "_robot.fg";

/// A setup file's robot name, its URDF's `<robot name>` and the stem of what it writes:
/// `arm.urdf.fg` → `arm`, `arm.sim.urdf.fg` → `arm.sim`; any other name, its stem as it was
/// (`arm2_robot.fg` → `arm2_robot`, so an old document exports as it did).
pub fn setup_name(file: &str) -> String {
    let base = file.rsplit(['/', '\\']).next().unwrap_or(file);
    if let Some(s) = base.strip_suffix(SETUP_SUFFIX).filter(|s| !s.is_empty()) {
        return s.to_string();
    }
    base.strip_suffix(".fg").unwrap_or(base).to_string()
}

/// The default setup's file name for an assembly's: `arm.fg` → `arm.urdf.fg`.
pub fn default_setup(assembly: &str) -> String {
    let stem = assembly.strip_suffix(".fg").unwrap_or(assembly);
    format!("{stem}{SETUP_SUFFIX}")
}

/// Another setup's: `arm.fg`, `sim` → `arm.sim.urdf.fg`.
pub fn named_setup(assembly: &str, name: &str) -> String {
    let stem = assembly.strip_suffix(".fg").unwrap_or(assembly);
    format!("{stem}.{name}{SETUP_SUFFIX}")
}

/// The first convention's file name for an assembly's: `arm.fg` → `arm_robot.fg`.
pub fn legacy_setup(assembly: &str) -> String {
    let stem = assembly.strip_suffix(".fg").unwrap_or(assembly);
    format!("{stem}{LEGACY_SUFFIX}")
}

/// Whether a file name (no folder) is one of `assembly`'s setups by name, and its rank in the
/// list a picker shows: the default first, then the named ones by name, the old one last.
pub fn setup_rank(assembly: &str, file: &str) -> Option<(u8, String)> {
    let stem = assembly.strip_suffix(".fg").unwrap_or(assembly);
    if file == default_setup(assembly) {
        return Some((0, String::new()));
    }
    if let Some(name) = file
        .strip_prefix(stem)
        .and_then(|r| r.strip_prefix('.'))
        .and_then(|r| r.strip_suffix(SETUP_SUFFIX))
        .filter(|n| !n.is_empty() && !n.contains('.'))
    {
        return Some((1, name.to_string()));
    }
    (file == legacy_setup(assembly)).then(|| (2, String::new()))
}

/// The name a file of the first convention would go by now: `arm_robot.fg` → `arm.urdf.fg`.
/// None for a name already of the new one, or of neither.
pub fn renamed(file: &str) -> Option<String> {
    let stem = file.strip_suffix(LEGACY_SUFFIX).filter(|s| !s.is_empty())?;
    Some(format!("{stem}{SETUP_SUFFIX}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_headers_are_setups() {
        assert!(is_robot("urdf\nsrc = source(\"a.fg\")\n"));
        assert!(is_robot("robot\nsrc = source(\"a.fg\")\n"));
        assert!(is_urdf_setup("# a comment\nurdf\n"));
        assert!(!is_robot("shared urdf = 1\n"));
        assert!(!is_robot("sketch s(on: xy) {}\nurdf\n"));
    }

    #[test]
    fn setup_names() {
        assert_eq!(setup_name("/a/arm.urdf.fg"), "arm");
        assert_eq!(setup_name("arm.sim.urdf.fg"), "arm.sim");
        assert_eq!(setup_name("x/arm2_robot.fg"), "arm2_robot");
        assert_eq!(setup_name("plain.fg"), "plain");
        assert_eq!(setup_name(".urdf.fg"), ".urdf");
        assert_eq!(default_setup("arm.fg"), "arm.urdf.fg");
        assert_eq!(named_setup("arm.fg", "sim"), "arm.sim.urdf.fg");
        assert_eq!(legacy_setup("arm.fg"), "arm_robot.fg");
        assert_eq!(setup_rank("arm.fg", "arm.urdf.fg"), Some((0, String::new())));
        assert_eq!(setup_rank("arm.fg", "arm.sim.urdf.fg"), Some((1, "sim".into())));
        assert_eq!(setup_rank("arm.fg", "arm_robot.fg"), Some((2, String::new())));
        assert_eq!(setup_rank("arm.fg", "arm2.urdf.fg"), None);
        assert_eq!(setup_rank("arm.fg", "arm.a.b.urdf.fg"), None);
        assert_eq!(renamed("arm2_robot.fg").as_deref(), Some("arm2.urdf.fg"));
        assert_eq!(renamed("arm2.urdf.fg"), None);
    }
}
