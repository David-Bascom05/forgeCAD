//! A three-way merge of Forge files by statement (`forge_lang::merge`): each side's changes kept
//! where the other left a statement alone, new statements placed after the one they follow, both
//! changing one statement a conflict written as ours, and a merge that doesn't build said as
//! `Broken`. What it writes always parses.

use forge_lang::merge::{ConflictKind, merge};

const BASE: &str = "# a plate
shared w = 60
shared t = 6
sketch s(on: xy) {
  r = rect(corner: (0, 0), size: (w, 30))
}
plate = extrude(s, t)
";

fn kinds(m: &forge_lang::merge::Merged) -> Vec<(ConflictKind, String)> {
    m.conflicts.iter().map(|c| (c.kind, c.key.clone())).collect()
}

#[test]
fn edits_to_different_statements_both_land() {
    let ours = BASE.replace("shared w = 60", "shared w = 80");
    let theirs = BASE.replace("shared t = 6", "shared t = 8");
    let m = merge(BASE, &ours, &theirs, None).unwrap();
    assert!(m.conflicts.is_empty(), "{:?}", kinds(&m));
    assert!(
        m.text.contains("shared w = 80") && m.text.contains("shared t = 8"),
        "{}",
        m.text
    );
    assert!(m.text.starts_with("# a plate\n"));
}

#[test]
fn a_statement_theirs_adds_goes_after_the_one_it_follows() {
    let ours = format!("{BASE}expect valid\n");
    let theirs = BASE.replace(
        "plate = extrude(s, t)\n",
        "plate = extrude(s, t)\nedge = chamfer(edges(of: plate, crease: \"convex\"), 1)\n",
    );
    let m = merge(BASE, &ours, &theirs, None).unwrap();
    assert!(m.conflicts.is_empty(), "{:?}", kinds(&m));
    let (a, b) = (
        m.text.find("edge = chamfer").unwrap(),
        m.text.find("expect valid").unwrap(),
    );
    assert!(a < b, "{}", m.text);
    // a sketch is a statement: one side's change of it comes whole
    let theirs = BASE.replace("size: (w, 30)", "size: (w, 40)");
    let m = merge(BASE, &ours, &theirs, None).unwrap();
    assert!(
        m.conflicts.is_empty() && m.text.contains("size: (w, 40)"),
        "{}",
        m.text
    );
}

#[test]
fn both_changing_one_statement_is_a_conflict_written_as_ours() {
    let ours = BASE.replace("shared w = 60", "shared w = 80");
    let theirs = BASE.replace("shared w = 60", "shared w = 70");
    let m = merge(BASE, &ours, &theirs, None).unwrap();
    assert_eq!(kinds(&m), [(ConflictKind::BothChanged, "shared w".to_string())]);
    let c = &m.conflicts[0];
    assert_eq!(
        (c.base.as_deref(), c.ours.as_deref(), c.theirs.as_deref()),
        (
            Some("shared w = 60"),
            Some("shared w = 80"),
            Some("shared w = 70")
        )
    );
    assert!(m.text.contains("shared w = 80"));
    // the same change on both sides is none
    let m = merge(BASE, &ours, &ours, None).unwrap();
    assert!(m.conflicts.is_empty());
}

#[test]
fn removals_against_changes_and_a_broken_merge_are_said() {
    // ours removes the extrude, theirs changes it
    let ours = BASE.replace("plate = extrude(s, t)\n", "");
    let theirs = BASE.replace("extrude(s, t)", "extrude(s, 2 * t)");
    let m = merge(BASE, &ours, &theirs, None).unwrap();
    assert!(
        kinds(&m).iter().any(|k| k.0 == ConflictKind::RemovedChanged),
        "{:?}",
        kinds(&m)
    );
    // ours removes `t`, theirs adds a feature reading it: the merge doesn't build
    let ours = BASE
        .replace("shared t = 6\n", "")
        .replace("extrude(s, t)", "extrude(s, 6)");
    let theirs = format!("{BASE}lid = extrude(s, t)\n");
    let m = merge(BASE, &ours, &theirs, None).unwrap();
    let broken: Vec<_> = m
        .conflicts
        .iter()
        .filter(|c| c.kind == ConflictKind::Broken)
        .collect();
    assert_eq!(broken.len(), 1, "{:?}", kinds(&m));
    assert!(broken[0].why.contains('t'), "{}", broken[0].why);
    // what it wrote parses all the same
    assert!(forge_lang::syntax::parse(&m.text).is_ok());
}

#[test]
fn a_side_that_doesnt_parse_is_refused() {
    let e = merge(BASE, "shared = (", BASE, None).unwrap_err();
    assert!(matches!(e, forge_lang::merge::MergeError::Unparsed("ours", _)));
}
