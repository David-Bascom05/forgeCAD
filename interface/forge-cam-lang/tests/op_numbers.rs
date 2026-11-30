//! An op's numbers are checked before any is used (research/cam/safety-audit.md, class a): a
//! step of 0 once aborted the whole run (an endless list of passes), and a NaN passes every
//! comparison it meets. Each is refused, typed (`BadValue`), with the fix.
mod common;
use common::dir;

const JAWS: &str = "machining\nf = part(\"well_island.fg\", group: \"N\")\nm = machine(\"generic-vmc3\")\nt1 = tool(\"flat-10\", t: 1, stickout: 32, holder: \"bt40-er32\")\nop1 = setup(f, machine: m, stock: box(min: (-3, -3, 0), max: (63, 43, 13)), origin: \"top-corner\", tol: 0.01, at: (0, 0, -250), fixture: vise(\"generic-vise-150\", across: \"x\", clamp: 4))\nprof = contour(op1, tool: t1, side: \"outside\", from: 13, to: 0, step: 5)\np = program(op1, post: \"fanuc\", number: 1)\n";

#[test]
fn a_zero_negative_or_nan_step_feed_or_speed_is_refused() {
    for (k, v) in [
        ("step", "0"),
        ("step", "-5"),
        ("step", "0 / 0"),
        ("feed", "0"),
        ("feed", "-100"),
        ("fz", "0"),
        ("rpm", "0"),
        ("rpm", "-1000"),
        ("to", "1 / 0"),
    ] {
        let src = if k == "step" {
            JAWS.replace("step: 5)", &format!("step: {v})"))
        } else if k == "to" {
            JAWS.replace("to: 0,", &format!("to: {v},"))
        } else {
            JAWS.replace("step: 5)", &format!("step: 5, {k}: {v})"))
        };
        assert_ne!(src, JAWS);
        let cam = forge_cam_lang::run(&src, &dir());
        assert!(!cam.ok, "{k}: {v}");
        let i = cam
            .errors
            .iter()
            .position(|e| e.contains(&format!("`{k}: ")) && e.contains(&format!("SetArg {k}:")))
            .unwrap_or_else(|| panic!("{k}: {v}: {:?}", cam.errors));
        assert!(cam.error_codes.iter().any(|(j, c)| *j == i && c == "BadValue"));
        assert!(cam.ops.iter().all(|o| o.status != "built"));
    }
}
