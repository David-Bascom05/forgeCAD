//! `forgecad cam F certify [--strict] [--json]`: the whole document as a release gate
//! (`forgecad.certify/1`): exit 0 clean and certified in full, 3 clean but in part (`--strict`:
//! 1), 1 any violation (a refused op, an unposted program, a machine collision), 2 unreadable.
//! Native only: they start `forgecad` as a process.
#![cfg(not(target_os = "wasi"))]

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn repo(p: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").join(p)
}

fn scratch(name: &str, files: &[&str]) -> PathBuf {
    let d = forge_dirs::temp_dir().join(format!("forgecad-certify-{name}-{}", forge_dirs::process_id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    for f in files {
        std::fs::copy(repo(&format!("examples/machined/{f}")), d.join(f)).unwrap();
    }
    std::fs::canonicalize(d).unwrap()
}

fn certify(doc: &Path, words: &[&str]) -> (u8, String) {
    let o: Output = Command::new(env!("CARGO_BIN_EXE_forgecad"))
        .arg("cam")
        .arg(doc)
        .arg("certify")
        .args(words)
        .output()
        .unwrap();
    (
        o.status.code().unwrap_or(-1) as u8,
        String::from_utf8_lossy(&o.stdout).into_owned(),
    )
}

#[test]
fn a_certified_document_exits_0_with_its_machine_run() {
    let d = scratch("flange", &["flange_cam.fg", "flange.fg"]);
    let (code, out) = certify(&d.join("flange_cam.fg"), &["--json"]);
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("\"schema\":\"forgecad.certify/1\""), "{out}");
    assert!(out.contains("\"violations\":[]"), "{out}");
    assert!(out.contains("\"pairs_checked\""), "{out}");
    assert!(out.contains("\"ok\":true"), "{out}");
}

#[test]
fn a_document_certified_in_part_exits_3() {
    let (code, out) = certify(&unplaced("unplaced"), &[]);
    assert_eq!(code, 3, "{out}");
    assert!(out.contains("except G5"), "{out}");
}

#[test]
fn strict_refuses_a_document_certified_in_part() {
    let (code, out) = certify(&unplaced("strict"), &["--strict", "--json"]);
    assert_eq!(code, 1, "{out}");
    assert!(
        out.contains("\"ok\":false") && out.contains("\"strict\":true"),
        "{out}"
    );
}

/// The flange unplaced: G5 checks the spans only.
fn unplaced(tag: &str) -> std::path::PathBuf {
    let d = scratch(tag, &["flange_cam.fg", "flange.fg"]);
    let doc = d.join("flange_cam.fg");
    let t = std::fs::read_to_string(&doc)
        .unwrap()
        .replace(", at: (0, 0, -250)", "");
    std::fs::write(&doc, t).unwrap();
    doc
}

#[test]
fn a_refused_op_is_a_violation_exit_1() {
    // a flat-10 asked to cut below the stock's bottom into the table side: the op is refused
    let d = scratch("refused", &["flange_cam.fg", "flange.fg"]);
    let doc = d.join("flange_cam.fg");
    let src = std::fs::read_to_string(&doc).unwrap();
    let t = format!("{src}\nbad = contour(op1, tool: t1, side: \"inside\", from: 12, to: -0.5, step: 4)\n");
    std::fs::write(&doc, t).unwrap();
    let (code, out) = certify(&doc, &["--json"]);
    assert_eq!(code, 1, "{out}");
    assert!(
        out.contains("\"rule\":") && !out.contains("\"violations\":[]"),
        "{out}"
    );
}

#[test]
fn an_inch_program_runs_on_its_machine() {
    let d = scratch("inch", &["flange_cam.fg", "flange.fg"]);
    let doc = d.join("flange_cam.fg");
    let t = std::fs::read_to_string(&doc)
        .unwrap()
        .replace("number: 1001)", "number: 1001, units: \"inch\")");
    assert!(t.contains("units: \"inch\""));
    std::fs::write(&doc, t).unwrap();
    let (code, out) = certify(&doc, &["--json"]);
    assert_eq!(code, 0, "{out}");
    assert!(
        out.contains("\"pairs_checked\"") && !out.contains("machine run:"),
        "{out}"
    );
}

#[test]
fn a_turning_document_is_certified_with_the_exact_stock() {
    let d = scratch("shaft", &["shaft_turn.fg", "shaft.fg"]);
    let (code, out) = certify(&d.join("shaft_turn.fg"), &[]);
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("(turning): certification full"), "{out}");
}

#[test]
fn an_unreadable_document_exits_2() {
    let (code, _) = certify(Path::new("/nonexistent/x_cam.fg"), &[]);
    assert_eq!(code, 2);
}

/// A tool body near a vise's modelled jaw: the machine run gives the jaw's bounding box (a
/// superset) as Near, never Hit, and the release gate leaves it to G2/G3, which check every tool
/// body against the workholding as modelled on every posted move. Said under not_checked, never
/// counted as passed.
#[test]
fn a_tool_near_the_workholdings_box_is_left_to_the_certifier_and_said() {
    let (code, out) = certify(&repo("examples/machined/clamp_bar_cam.fg"), &["--json"]);
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("\"violations\":[]"), "{out}");
    assert!(out.contains("near the workholding's boxes"), "{out}");
    assert!(out.contains("fixture_collision; certified"), "{out}");
}

/// The same contour taken 5 mm deeper, into the fixed jaw: G2/G3 refuse it (fixture_collision),
/// a violation, exit 1. The workholding's box being left to G2/G3 never lets a real contact
/// through.
#[test]
fn a_contour_into_the_jaw_is_refused_exit_1() {
    let d = scratch("clamp-bar-jaw", &["clamp_bar_cam.fg", "clamp_bar.fg"]);
    let f = d.join("clamp_bar_cam.fg");
    let src = std::fs::read_to_string(&f).unwrap();
    let deep = src.replace(
        "side: \"outside\", from: 12, to: -0.5,",
        "side: \"outside\", from: 12, to: -5,",
    );
    assert_ne!(deep, src);
    std::fs::write(&f, deep).unwrap();
    let (code, out) = certify(&f, &[]);
    assert_eq!(code, 1, "{out}");
    assert!(out.contains("fixture_collision"), "{out}");
}
