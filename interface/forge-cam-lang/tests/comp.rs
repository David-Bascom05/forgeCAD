//! Cutter radius compensation (`contour(.., comp: "wear", wear: W)`): the tool centre's path
//! posted under G41/G42 with the tool's number as D, on before each loop's lead-in line and off
//! before its lead-out's last; certified as posted and again with every body grown by what the
//! wear register can move it (the cutter by 2W, the rest by W) against the in-process stock and
//! the fixture. A dialect that cites no compensation refuses it; so does a lead too short for the
//! control's entry move, tabs, and `comp: "control"`.
mod common;
use common::{dir, doc};

fn prof(extra: &str) -> String {
    format!(
        "skim = facing(op1, tool: t1, to: 18, step: 1)\ntop = clear(op1, tool: t1, from: 18, to: 12, step: 3, stepover: 4)\nprof = contour(op1, tool: t1, side: \"outside\", from: 12, to: -0.5, step: 4{extra})\n"
    )
}

fn run(extra: &str, post: &str) -> forge_cam_lang::Cam {
    forge_cam_lang::run(
        &doc(&format!(
            "{}p = program(op1, post: \"{post}\", number: 1)\n",
            prof(extra)
        )),
        &dir(),
    )
}

const LEADS: &str = ", lead: \"arc\", lead_radius: 3, lead_length: 2";

#[test]
fn wear_compensation_posts_g41_around_each_loop_and_certifies() {
    let cam = run(&format!(", comp: \"wear\", wear: 0.125{LEADS}"), "fanuc");
    assert!(cam.errors.is_empty(), "{:?}", cam.errors);
    let p = &cam.programs[0];
    assert!(p.round_trip, "{:?}", p.error);
    assert_eq!(
        cam.certification(),
        "full",
        "{:?}",
        cam.ops.iter().map(|o| &o.refusal).collect::<Vec<_>>()
    );
    let t = p.text.as_deref().unwrap();
    // climb on an outside contour: the part on the tool's right, the tool left of its path
    let on = t.lines().filter(|l| l.contains("G41 D1")).count();
    let off = t
        .lines()
        .filter(|l| l.split_whitespace().any(|w| w == "G40"))
        .count();
    // one per level (4 levels), and the safe start's G40
    assert!(on >= 4, "{on} G41: {t}");
    assert_eq!(off, on + 1, "{t}");
    // each G41 directly before a feed in XY (the lead-in's line)
    let lines: Vec<&str> = t.lines().collect();
    for (k, l) in lines.iter().enumerate() {
        if l.contains("G41") {
            let next = lines[k + 1];
            assert!(next.contains('X') || next.contains('Y'), "after G41: {next}");
        }
    }
    // the same path as without compensation, word for word, but for the G41/G40 lines
    let plain = run(LEADS, "fanuc");
    let strip = |t: &str| -> Vec<String> {
        t.lines()
            // the modal G1 is restated after a G41 line: compared without it
            .map(|l| l.split_once(' ').map_or(l, |x| x.1))
            .map(|l| l.strip_prefix("G1 ").unwrap_or(l).to_string())
            .filter(|l| !l.starts_with("G41") && l != "G40")
            .collect()
    };
    let (a, b) = (strip(t), strip(plain.programs[0].text.as_deref().unwrap()));
    if let Some(k) = (0..a.len().min(b.len())).find(|&k| a[k] != b[k]) {
        panic!(
            "line {k}: {:?} vs {:?}",
            &a[k.saturating_sub(2)..k + 2],
            &b[k.saturating_sub(2)..k + 2]
        );
    }
    assert_eq!(a.len(), b.len());
    // the machine runs it (its control compensating with a zero wear register): no contact
    let r = cam.machine_run(0).expect("machine run");
    assert!(
        r.contacts.contacts.is_empty() && r.tl.violations.is_empty(),
        "{:?}",
        r.tl.violations
    );
}

#[test]
fn inverse_wear_is_the_other_side() {
    let cam = run(&format!(", comp: \"inverse_wear\", wear: 0.125{LEADS}"), "fanuc");
    let t = cam.programs[0].text.as_deref().unwrap();
    assert!(t.contains("G42 D1") && !t.contains("G41"), "{t}");
}

#[test]
fn compensation_is_refused_where_it_cannot_be_certified() {
    // no lead, or a lead line no longer than the wear
    for extra in [
        ", comp: \"wear\"",
        ", comp: \"wear\", wear: 2, lead: \"arc\", lead_radius: 3, lead_length: 2",
    ] {
        let cam = run(extra, "fanuc");
        assert!(
            cam.errors
                .iter()
                .any(|e| e.contains("needs a lead whose line is longer than the wear")),
            "{extra}: {:?}",
            cam.errors
        );
    }
    // the control's own offset of the part's edge
    let cam = run(&format!(", comp: \"control\"{LEADS}"), "fanuc");
    assert!(
        cam.errors.iter().any(|e| e.contains("comp: \"control\"")),
        "{:?}",
        cam.errors
    );
    // tabs
    let cam = run(&format!(", comp: \"wear\"{LEADS}, tabs: 2"), "fanuc");
    assert!(
        cam.errors.iter().any(|e| e.contains("tab's vertical move")),
        "{:?}",
        cam.errors
    );
    // `wear:` without compensation
    let cam = run(", wear: 0.1", "fanuc");
    assert!(
        cam.errors.iter().any(|e| e.contains("`wear:` is for")),
        "{:?}",
        cam.errors
    );
    // a dialect that cites no compensation: the program is refused, with the fix
    let cam = run(&format!(", comp: \"wear\"{LEADS}"), "haas");
    let p = &cam.programs[0];
    assert!(p.text.is_none());
    assert!(
        p.error
            .as_deref()
            .is_some_and(|e| e.contains("cutter compensation")),
        "{:?}",
        p.error
    );
}

#[test]
fn the_grown_pass_is_checked() {
    // a contour down to 0.5 mm over the vise's jaws (clamp 2: their top 1 mm below the stock's
    // bottom... the stock's bottom at -3, the jaws' top at -1), inside the fixture clearance (1):
    // refused as posted, and the grown pass finds the jaws too, said as under compensation
    let src = doc(&format!(
        "{}p = program(op1, post: \"fanuc\", number: 1)\n",
        prof(&format!(", comp: \"wear\", wear: 0.125{LEADS}"))
    ))
    .replace(
        "origin: \"top-center\", tol: 0.01, at: (0, 0, -250))",
        "origin: \"top-center\", tol: 0.01, at: (0, 0, -250), fixture: vise(\"generic-vise-150\", across: \"y\", clamp: 2))",
    );
    assert!(src.contains("vise("));
    let cam = forge_cam_lang::run(&src, &dir());
    let prof = cam.ops.iter().find(|o| o.name == "prof").unwrap();
    assert_eq!(prof.status, "refused", "{:?}", cam.errors);
    assert!(
        prof.checks
            .iter()
            .any(|c| c.rule == "fixture_collision" && c.other.starts_with("under compensation")),
        "{:?}",
        prof.checks.iter().map(|c| (c.rule, &c.other)).collect::<Vec<_>>()
    );
}
