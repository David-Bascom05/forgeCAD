//! In-context design: a part's plane from the assembly it is placed in. The frame is worked out
//! from the assembly (`incontext::frame_of`), written into the part as `in_context(..)`'s cached
//! at/normal/x, so the part builds on its own; a sketch sits on it; when the assembly moves,
//! Update in Context's ops bring it up to date.

use forge_lang::{Options, Run, incontext};
use std::path::{Path, PathBuf};

fn dir(name: &str) -> PathBuf {
    let d = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("in-context-{name}"));
    let _ = std::fs::create_dir_all(&d);
    d
}

fn run_in(d: &Path, src: &str) -> Run {
    let opts = Options {
        dir: Some(d.to_path_buf()),
        ..Options::default()
    };
    forge_lang::run(src, opts, Default::default()).0
}

const PLATE: &str = "sketch s(on: xy) {
  r = rect(corner: (-20, -20), size: (40, 40))
}
plate = extrude(s, 5)
";
const PIN: &str = "sketch s(on: xy) {
  c = circle((0, 0), 4)
}
pin = extrude(s.c, 20)
";
const TOP: &str = "assembly

base = part(\"plate.fg\", ground: true)
peg = part(\"pin.fg\", at: pose(at: (10, 0, 40)), ground: true)
";

fn project(tag: &str) -> PathBuf {
    let d = dir(tag);
    std::fs::write(d.join("plate.fg"), PLATE).unwrap();
    std::fs::write(d.join("pin.fg"), PIN).unwrap();
    std::fs::write(d.join("top.fg"), TOP).unwrap();
    d
}

#[test]
fn a_reference_in_the_assembly_is_brought_into_the_parts_space() {
    let d = project("frame");
    let f = incontext::frame_of(&d.join("pin.fg"), &d.join("top.fg"), "base.plate.end").unwrap();
    // the plate's top, z = 5 in the world: 35 below the pin's origin, 10 to its -x
    assert!((f.origin.z + 35.0).abs() < 1e-9, "{f:?}");
    assert!((f.z().get().z - 1.0).abs() < 1e-9, "{f:?}");
    let e = incontext::frame_of(&d.join("pin.fg"), &d.join("top.fg"), "nope.plate.end").unwrap_err();
    assert!(e.contains("no occurrence"), "{e}");
    let e = incontext::frame_of(&d.join("plate.fg"), &d.join("pin.fg"), "base.plate.end").unwrap_err();
    assert!(e.contains("not an assembly"), "{e}");
}

#[test]
fn the_part_builds_on_its_own_from_the_cached_frame_and_is_brought_up_to_date() {
    let d = project("cached");
    let st = incontext::statement("ctx", &d.join("pin.fg"), "top.fg", "base.plate.end").unwrap();
    assert!(
        st.starts_with("ctx = in_context(\"top.fg\", \"base.plate.end\", at: ("),
        "{st}"
    );
    // a lug sketched on the plate's top, in the pin's file
    let src = format!(
        "{PIN}{st}\nsketch lugp(on: ctx) {{\n  r = rect(corner: (-3, -3), size: (6, 6))\n}}\nlug = extrude(lugp, 2)\n"
    );
    std::fs::write(d.join("pin.fg"), &src).unwrap();
    let r = run_in(&d, &src);
    assert!(
        r.ok(),
        "{:?}",
        r.errors.iter().map(|e| e.text()).collect::<Vec<_>>()
    );
    // up to date: Update in Context writes the same numbers
    let (ops, failed) = incontext::update_ops(&src, &d.join("pin.fg"));
    assert!(failed.is_empty(), "{failed:?}");
    let same = ops
        .iter()
        .try_fold(src.clone(), |s, op| forge_lang::edit::apply(&s, op))
        .unwrap();
    assert_eq!(same, src);
    // the peg moved up 10 in the assembly: the plate's top is 10 further below it
    std::fs::write(d.join("top.fg"), TOP.replace("(10, 0, 40)", "(10, 0, 50)")).unwrap();
    let (ops, _) = incontext::update_ops(&src, &d.join("pin.fg"));
    let moved = ops
        .iter()
        .try_fold(src.clone(), |s, op| forge_lang::edit::apply(&s, op))
        .unwrap();
    assert!(moved.contains("at: (-10, 0, -45)"), "{moved}");
    assert!(run_in(&d, &moved).ok());
}

#[test]
fn a_plane_with_no_frame_yet_says_so() {
    let d = project("none");
    let r = run_in(
        &d,
        &format!("{PIN}ctx = in_context(\"top.fg\", \"base.plate.end\")\n"),
    );
    let e = r.errors.first().map(|e| e.text()).unwrap_or_default();
    assert!(e.contains("Update in Context"), "{e}");
}
