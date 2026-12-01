//! A clearance or tolerance is a limit the checks keep, never slack: a negative fixture clearance
//! once let a cut into the vise's jaws certify (the check's limit was the clearance as given, so
//! −50 allowed 50 mm of overlap). Each such value is refused as input, typed (`BadLimit`), with
//! the fix, and nothing is posted.
mod common;
use common::dir;

const JAWS: &str = "machining\nf = part(\"well_island.fg\", group: \"N\")\nm = machine(\"generic-vmc3\")\nt1 = tool(\"flat-10\", t: 1, stickout: 32, holder: \"bt40-er32\")\nop1 = setup(f, machine: m, stock: box(min: (-3, -3, 0), max: (63, 43, 13)), origin: \"top-corner\", tol: 0.01, at: (0, 0, -250), fixture: vise(\"generic-vise-150\", across: \"x\", clamp: 4))\nprof = contour(op1, tool: t1, side: \"outside\", from: 13, to: 0, step: 5)\np = program(op1, post: \"fanuc\", number: 1)\n";

fn refused(src: &str, arg: &str) {
    let cam = forge_cam_lang::run(src, &dir());
    assert!(
        !cam.ok,
        "{:?}",
        cam.ops.iter().map(|o| (&o.name, &o.status)).collect::<Vec<_>>()
    );
    let k = cam
        .errors
        .iter()
        .position(|e| e.contains(&format!("`{arg}: ")) && e.contains(&format!("SetArg {arg}: ")))
        .unwrap_or_else(|| panic!("{:?}", cam.errors));
    assert!(
        cam.error_codes.iter().any(|(i, c)| *i == k && c == "BadLimit"),
        "{:?}",
        cam.error_codes
    );
    assert!(
        cam.ops.iter().all(|o| o.status != "built"),
        "{:?}",
        cam.ops.iter().map(|o| (&o.name, &o.status)).collect::<Vec<_>>()
    );
    assert!(cam.programs.iter().all(|p| p.text.is_none()));
}

#[test]
fn the_cut_into_the_jaws_is_refused_at_the_default_clearance() {
    let cam = forge_cam_lang::run(JAWS, &dir());
    let o = cam.ops.iter().find(|o| o.name == "prof").unwrap();
    assert_eq!(o.code.as_deref(), Some("fixture_collision"), "{:?}", o.refusal);
}

#[test]
fn a_negative_fixture_clearance_is_refused_not_taken_as_slack() {
    let src = JAWS.replace("clamp: 4)", "clamp: 4, clearance: -50)");
    assert_ne!(src, JAWS);
    refused(&src, "clearance");
}

#[test]
fn a_nan_infinite_or_zero_clearance_is_refused() {
    // and 0: every clearance statement the checks rest on assumes a clearance over 0
    for v in ["0 / 0", "1 / 0", "-1 / 0", "0"] {
        let src = JAWS.replace("clamp: 4)", &format!("clamp: 4, clearance: {v})"));
        refused(&src, "clearance");
    }
}

#[test]
fn a_negative_setup_clearance_or_a_bad_tolerance_is_refused() {
    refused(
        &JAWS.replace("tol: 0.01,", "tol: 0.01, clearance: -1,"),
        "clearance",
    );
    refused(&JAWS.replace("tol: 0.01,", "tol: -0.01,"), "tol");
    // a tolerance as deep as a feature would certify a cutter that far into the part
    refused(&JAWS.replace("tol: 0.01,", "tol: 5,"), "tol");
}

#[test]
fn the_kernel_refuses_a_bad_limit_whoever_calls_it() {
    for (f, t, c) in [
        (-1.0, 0.01, 0.1),
        (1.0, f64::NAN, 0.1),
        (1.0, 0.01, -0.5),
        (f64::INFINITY, 0.0, 0.0),
    ] {
        let b = forge_cam::ops::bad_limits(f, t, c).expect("refused");
        assert_eq!(b.rule, "bad_limit");
    }
    assert!(forge_cam::ops::bad_limits(0.0, 0.0, 0.0).is_none());
}
