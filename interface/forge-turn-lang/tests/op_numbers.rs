//! A lathe op's numbers and the chuck's sizes are checked before use (research/cam/safety-audit.md):
//! a negative jaw once made the chuck an untyped region error; a NaN bar passed the bar checks.
use std::path::Path;

fn dir() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/machined")
}

fn refused(src: &str, what: &str) {
    let cam = forge_turn_lang::run(src, &dir());
    assert!(!cam.ok, "{what}");
    assert!(cam.program_text().is_none(), "{what}");
    assert!(
        cam.errors.iter().any(|e| e.contains(what)),
        "{what}: {:?}",
        cam.errors
    );
}

#[test]
fn bad_chuck_bar_and_op_numbers_are_refused() {
    let src = std::fs::read_to_string(dir().join("shaft_turn.fg")).unwrap();
    let r = |a: &str, b: &str| {
        let s = src.replace(a, b);
        assert_ne!(s, src, "{a}");
        s
    };
    refused(&r("jaw: 15", "jaw: -15"), "BadValue: chuck(.., jaw: -15)");
    refused(&r("grip: 30", "grip: 0"), "BadValue: chuck(.., grip: 0)");
    refused(&r("shared bar = 32", "shared bar = 0 / 0"), "the bar (radius NaN");
    refused(&r("step: 1)", "step: 0)"), "BadValue: `step: 0`");
    refused(&r("step: 1)", "step: 0 / 0)"), "BadValue: `step: NaN`");
}

#[test]
fn the_last_tool_goes_out_to_the_index_point_before_the_home() {
    let src = std::fs::read_to_string(dir().join("hub_turn.fg")).unwrap();
    let cam = forge_turn_lang::run(&src, &dir());
    assert_eq!(cam.certification(), "full", "{:?}", cam.ops);
    let t = cam.program_text().unwrap();
    let tail = &t[t.rfind("(op 14").unwrap()..];
    let home = tail.find("G28").unwrap();
    let before = &tail[..home];
    assert!(before.contains(" Z3.\n") && before.contains(" X70.\n"), "{tail}");
}
