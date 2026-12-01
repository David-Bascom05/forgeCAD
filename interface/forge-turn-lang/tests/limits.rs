//! A lathe setup's clearances and tolerance are limits, never slack: a negative, infinite or NaN
//! one is refused as input (`BadLimit`, with the fix), and no program is written.
use std::path::Path;

fn dir() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/machined")
}

#[test]
fn a_negative_or_nan_clearance_is_refused() {
    let d = dir();
    let src = std::fs::read_to_string(d.join("shaft_turn.fg")).unwrap();
    for (arg, v) in [
        ("clearance", "-5"),
        ("holder_clearance", "-0.25"),
        ("rapid_clearance", "0 / 0"),
        ("clearance", "0"),
        ("tol", "-0.002"),
        ("tol", "3"),
    ] {
        let bad = src.replace("at: 100,", &format!("at: 100, {arg}: {v},"));
        assert_ne!(bad, src);
        let cam = forge_turn_lang::run(&bad, &d);
        assert!(!cam.ok, "{arg}: {v}");
        assert!(
            cam.errors
                .iter()
                .any(|e| e.contains("BadLimit") && e.contains(&format!("SetArg {arg}: "))),
            "{arg}: {v}: {:?}",
            cam.errors
        );
        assert!(cam.program_text().is_none());
    }
}
