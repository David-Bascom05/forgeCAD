//! The URDF setup document (research/export/urdf-editor.md): a `.fg` whose first statement is
//! `urdf`, holding what a URDF of its assembly needs on top of it. What the language knows of it
//! itself — that a source is one, the words its statements and values are called by, and the file
//! names setups go by. Its reader, evaluator and edits are `forge_urdf::doc`, kept out of this
//! crate (the language's own code generation is the speed gate's).
//!
//! File names: an assembly `arm.fg`'s setups sit beside it as `arm.urdf.fg` (its default) and
//! `arm.NAME.urdf.fg` (more).

use crate::syntax::{self, Expr, ExprKind, StmtKind};

/// A URDF setup's first statement.
pub const HEADER: &str = "urdf";

/// The header a setup had before it was named URDF: no longer read, its refusal says so
/// (`retired_header`).
pub const RETIRED_HEADER: &str = "robot";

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

/// Names a setup's values are read as before any binding (`hull`, `none`): binding one
/// would be shadowed silently, so it is refused.
pub const RESERVED: [&str; 2] = ["hull", "none"];

/// Whether a source is a URDF setup (`urdf` first).
pub fn is_setup(src: &str) -> bool {
    match syntax::parse(src) {
        Ok(p) => matches!(
            p.first().map(|s| &s.kind),
            Some(StmtKind::Expr(Expr { kind: ExprKind::Name(n), .. })) if n == HEADER
        ),
        Err(_) => false,
    }
}

/// A source whose first statement is the bare name `robot`, the header URDF setups had before:
/// the refusal its build gives, saying what to write instead.
pub fn retired_header(src: &str) -> Option<String> {
    let p = syntax::parse(src).ok()?;
    let first = p.first()?;
    match &first.kind {
        StmtKind::Expr(Expr {
            kind: ExprKind::Name(n),
            ..
        }) if n == RETIRED_HEADER => Some(format!(
            "`{RETIRED_HEADER}` is not a document header: a URDF setup starts with `{HEADER}` (write `{HEADER}` in its place, and name the file ASSEMBLY{SETUP_SUFFIX})"
        )),
        _ => None,
    }
}

/// The default setup's suffix: `arm.fg`'s is `arm.urdf.fg`.
pub const SETUP_SUFFIX: &str = ".urdf.fg";

/// A setup file's robot name, its URDF's `<robot name>` and the stem of what it writes:
/// `arm.urdf.fg` → `arm`, `arm.sim.urdf.fg` → `arm.sim`; any other name, its stem.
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

/// Whether a file name (no folder) is one of `assembly`'s setups by name, and its rank in the
/// list a picker shows: the default first, then the named ones by name.
pub fn setup_rank(assembly: &str, file: &str) -> Option<(u8, String)> {
    let stem = assembly.strip_suffix(".fg").unwrap_or(assembly);
    if file == default_setup(assembly) {
        return Some((0, String::new()));
    }
    file.strip_prefix(stem)
        .and_then(|r| r.strip_prefix('.'))
        .and_then(|r| r.strip_suffix(SETUP_SUFFIX))
        .filter(|n| !n.is_empty() && !n.contains('.'))
        .map(|name| (1, name.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_setup_starts_with_urdf() {
        assert!(is_setup("urdf\nsrc = source(\"a.fg\")\n"));
        assert!(is_setup("# a comment\nurdf\n"));
        assert!(
            !is_setup("robot\nsrc = source(\"a.fg\")\n"),
            "the old header is not read"
        );
        assert!(!is_setup("shared urdf = 1\n"));
        assert!(!is_setup("sketch s(on: xy) {}\nurdf\n"));
        let why = retired_header("robot\nsrc = source(\"a.fg\")\n").expect("refused, with why");
        assert!(why.contains("starts with `urdf`"), "{why}");
        assert_eq!(retired_header("urdf\n"), None);
        assert_eq!(retired_header("shared robot = 1\n"), None);
    }

    #[test]
    fn setup_names() {
        assert_eq!(setup_name("/a/arm.urdf.fg"), "arm");
        assert_eq!(setup_name("arm.sim.urdf.fg"), "arm.sim");
        assert_eq!(setup_name("plain.fg"), "plain");
        assert_eq!(setup_name(".urdf.fg"), ".urdf");
        assert_eq!(default_setup("arm.fg"), "arm.urdf.fg");
        assert_eq!(named_setup("arm.fg", "sim"), "arm.sim.urdf.fg");
        assert_eq!(setup_rank("arm.fg", "arm.urdf.fg"), Some((0, String::new())));
        assert_eq!(setup_rank("arm.fg", "arm.sim.urdf.fg"), Some((1, "sim".into())));
        assert_eq!(setup_rank("arm.fg", "arm_robot.fg"), None);
        assert_eq!(setup_rank("arm.fg", "arm2.urdf.fg"), None);
        assert_eq!(setup_rank("arm.fg", "arm.a.b.urdf.fg"), None);
    }
}
