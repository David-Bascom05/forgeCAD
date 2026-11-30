//! Replace a component: a placed part's file swapped, every reference into it kept where the new
//! part has it, remapped to the same role on the new part's one feature of the old one's kind,
//! else reported with what it could be; the op applied and written back.

use forge_lang::error::Op;
use forge_lang::{Options, Run, replace};
use std::path::{Path, PathBuf};

fn dir(name: &str) -> PathBuf {
    let d = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("replace-{name}"));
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

fn errors(r: &Run) -> Vec<String> {
    r.errors
        .iter()
        .map(|e| format!("{} {}", e.kind(), e.text()))
        .collect()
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

/// The same peg, its feature called `stem` and a little longer.
const STEM: &str = "sketch s(on: xy) {
  c = circle((0, 0), 4)
}
stem = extrude(s.c, 24)
";

/// Two extrudes: which one the pin's face is on is the person's to say.
const TWO: &str = "sketch s(on: xy) {
  c = circle((0, 0), 4)
  d = circle((20, 0), 6)
}
shank = extrude(s.c, 20)
head = extrude(s.d, 3)
";

const TOP: &str = "assembly

base = part(\"plate.fg\", ground: true)
peg = part(\"pin.fg\", at: pose(at: (0, 0, 40)))
j = fastened(peg.pin.start.center, base.plate.end.center, flip: true)
";

fn project(tag: &str) -> PathBuf {
    let d = dir(tag);
    for (f, t) in [
        ("plate.fg", PLATE),
        ("pin.fg", PIN),
        ("stem.fg", STEM),
        ("two.fg", TWO),
    ] {
        std::fs::write(d.join(f), t).unwrap();
    }
    d
}

#[test]
fn the_references_into_an_occurrence_are_found_by_their_text() {
    let prog = forge_lang::syntax::parse(TOP).unwrap();
    let refs = replace::references(&prog, "peg");
    assert_eq!(refs.keys().collect::<Vec<_>>(), ["pin.start.center"]);
    let sp = refs["pin.start.center"][0];
    assert_eq!(&TOP[sp.lo as usize..sp.hi as usize], "pin.start.center");
}

#[test]
fn a_feature_of_the_same_kind_takes_the_reference_and_the_op_applies_and_undoes() {
    let d = project("remap");
    assert!(run_in(&d, TOP).ok());
    let plan = replace::plan(TOP, Some(&d), "peg", "stem.fg").unwrap();
    assert_eq!(plan.from, "pin.fg");
    assert_eq!(
        plan.remapped,
        [("pin.start.center".to_string(), "stem.start.center".to_string())]
    );
    assert!(plan.unmapped.is_empty(), "{:?}", plan.unmapped);
    let op = plan.op(&[]);
    let after = forge_lang::edit::apply(TOP, &op).unwrap();
    assert!(
        after.contains("peg = part(\"stem.fg\", at: pose(at: (0, 0, 40)))"),
        "{after}"
    );
    assert!(
        after.contains("fastened(peg.stem.start.center, base.plate.end.center"),
        "{after}"
    );
    let r = run_in(&d, &after);
    assert!(r.ok(), "{:?}", errors(&r));
    // its JSON round-trips, and the reverse op writes the document back
    assert_eq!(Op::from_json(&op.json()), Some(op.clone()));
    let back = Op::ReplaceOccurrence {
        id: "peg".into(),
        file: replace::file_of(TOP, "peg").unwrap(),
        remap: vec![("stem.start.center".into(), "pin.start.center".into())],
    };
    assert_eq!(forge_lang::edit::apply(&after, &back).unwrap(), TOP);
}

#[test]
fn a_reference_with_no_one_match_is_reported_with_its_candidates() {
    let d = project("unmapped");
    let plan = replace::plan(TOP, Some(&d), "peg", "two.fg").unwrap();
    assert!(plan.remapped.is_empty());
    assert_eq!(plan.unmapped.len(), 1);
    let u = &plan.unmapped[0];
    assert_eq!(u.reference, "pin.start.center");
    assert_eq!(u.candidates, ["head.start.center", "shank.start.center"]);
    // the person's pick is part of the op
    let op = plan.op(&[("pin.start.center".into(), "shank.start.center".into())]);
    let after = forge_lang::edit::apply(TOP, &op).unwrap();
    assert!(after.contains("peg.shank.start.center"), "{after}");
    assert!(run_in(&d, &after).ok());
}

#[test]
fn a_reference_the_new_part_has_is_kept_as_written() {
    let d = project("kept");
    // the same feature name in a copy: nothing to remap
    std::fs::write(d.join("pin2.fg"), PIN.replace("20)", "30)")).unwrap();
    let plan = replace::plan(TOP, Some(&d), "peg", "pin2.fg").unwrap();
    assert_eq!(plan.kept, ["pin.start.center"]);
    assert!(plan.remapped.is_empty() && plan.unmapped.is_empty());
}

#[test]
fn only_a_placed_part_is_replaced_and_only_by_one_that_builds() {
    let d = project("refused");
    let e = replace::plan(TOP, Some(&d), "j", "stem.fg").unwrap_err();
    assert_eq!(e.kind(), "UnknownFeature");
    std::fs::write(d.join("bad.fg"), "x = extrude(nothing, 3)\n").unwrap();
    let e = replace::plan(TOP, Some(&d), "peg", "bad.fg").unwrap_err();
    assert_eq!(e.kind(), "PartFile", "{}", e.text());
}
