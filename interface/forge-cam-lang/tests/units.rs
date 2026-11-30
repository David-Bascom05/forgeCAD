//! `program(.., units: "inch")`: lengths in inches and feeds in inch/min, at the dialect's inch
//! decimals, under its cited inch code; the text is read back to mm exactly and certified as
//! the mm program is. A dialect with no cited inch code refuses it, with the fix.
mod common;
use common::{dir, doc};

const OPS: &str = "skim = facing(op1, tool: t1, to: 18, step: 1)\nprof = contour(op1, tool: t1, side: \"outside\", from: 18, to: -0.5, step: 4)\n";

fn words(text: &str, letter: char) -> Vec<f64> {
    let mut v = vec![];
    for line in text.lines() {
        // comments out
        let line = line.split('(').next().unwrap_or("");
        for w in line.split_whitespace() {
            if let Some(r) = w.strip_prefix(letter)
                && let Ok(x) = r.parse::<f64>()
            {
                v.push(x);
            }
        }
    }
    v
}

fn run(post: &str, units: &str) -> forge_cam_lang::Cam {
    forge_cam_lang::run(
        &doc(&format!(
            "{OPS}p = program(op1, post: \"{post}\", number: 1{units})\n"
        )),
        &dir(),
    )
}

#[test]
fn an_inch_program_is_the_mm_program_in_inches_and_certifies_the_same() {
    let mm = run("fanuc", "");
    let inch = run("fanuc", ", units: \"inch\"");
    assert!(inch.errors.is_empty(), "{:?}", inch.errors);
    assert_eq!(mm.certification(), inch.certification());
    assert_eq!(inch.certification(), "full");
    for (a, b) in mm.ops.iter().zip(&inch.ops) {
        assert_eq!(a.status, b.status, "{}", a.name);
    }
    let tm = mm.programs[0].text.as_deref().unwrap();
    let ti = inch.programs[0].text.as_deref().unwrap();
    assert!(tm.contains("G21") && !tm.contains("G20"));
    assert!(ti.contains("G20") && !ti.contains("G21"), "{ti}");
    // every coordinate is the mm one in inches, at fanuc's 4 inch decimals (half a step), and
    // every feed at its 2 inch feed decimals
    for c in ['X', 'Y', 'Z'] {
        let (a, b) = (words(tm, c), words(ti, c));
        assert_eq!(a.len(), b.len(), "{c} words");
        for (x, y) in a.iter().zip(&b) {
            assert!(
                (x / 25.4 - y).abs() <= 0.5e-4 + 0.5e-3 / 25.4 + 1e-12,
                "{c}: {x} mm, {y} in"
            );
        }
    }
    let (fa, fb) = (words(tm, 'F'), words(ti, 'F'));
    assert_eq!(fa.len(), fb.len());
    for (x, y) in fa.iter().zip(&fb) {
        assert!(
            (x / 25.4 - y).abs() <= 0.5e-2 + 0.05 / 25.4 + 1e-12,
            "F: {x} mm/min, {y} in/min"
        );
    }
    // inch numbers carry 4 decimals at most
    for c in ['X', 'Y', 'Z'] {
        for line in ti.lines() {
            for w in line.split_whitespace() {
                if let Some(r) = w.strip_prefix(c)
                    && let Some((_, frac)) = r.split_once('.')
                    && r.parse::<f64>().is_ok()
                {
                    assert!(frac.len() <= 4, "{w}");
                }
            }
        }
    }
}

#[test]
fn every_inch_dialect_posts_and_reads_back() {
    // each milling dialect that cites an inch code posts the program in inches, read back and
    // certified (round_trip); one that does not refuses it with the fix
    for post in forge_post::DIALECTS.iter().map(|(n, _)| *n) {
        // a dialect whose mm program this document cannot post (pathpilot: no machine-home
        // retract) refuses the inch one too
        let mm = run(post, "");
        let cam = run(post, ", units: \"inch\"");
        let p = &cam.programs[0];
        if !mm.programs[0].round_trip {
            assert!(p.text.is_none() && p.error.is_some(), "{post}");
            continue;
        }
        let d = forge_post::Dialect::get(post).unwrap();
        let can = d
            .with(&forge_post::PostOptions {
                inch: true,
                ..Default::default()
            })
            .is_ok();
        if can {
            assert!(p.round_trip, "{post}: {:?}", p.error);
            assert!(p.text.is_some(), "{post}");
        } else {
            assert!(p.text.is_none(), "{post}");
            assert!(
                p.error.as_deref().is_some_and(|e| e.contains("units: \"mm\"")),
                "{post}: {:?}",
                p.error
            );
        }
    }
}

#[test]
fn a_dialect_with_no_cited_inch_code_refuses_inch() {
    let cam = run("heidenhain", ", units: \"inch\"");
    let p = &cam.programs[0];
    assert!(p.text.is_none());
    assert!(
        p.error
            .as_deref()
            .is_some_and(|e| e.contains("inch") && e.contains("units: \"mm\"")),
        "{:?}",
        p.error
    );
}

#[test]
fn units_takes_mm_or_inch() {
    let cam = run("fanuc", ", units: \"furlong\"");
    assert!(!cam.errors.is_empty());
    assert!(
        cam.errors.iter().any(|e| e.contains("units: \"mm\" or \"inch\"")),
        "{:?}",
        cam.errors
    );
    let mm = run("fanuc", ", units: \"mm\"");
    let plain = run("fanuc", "");
    assert_eq!(mm.programs[0].text, plain.programs[0].text);
}

#[test]
fn an_inch_step_coarser_than_the_tolerance_is_said() {
    // the flange's tol 0.01 mm takes fanuc's 0.0001 in step: no word; at 0.002 mm it says why a
    // cut may be refused, with the fixes
    let ok = run("fanuc", ", units: \"inch\"");
    assert!(
        !ok.warnings.iter().any(|w| w.contains("in inches")),
        "{:?}",
        ok.warnings
    );
    let src = doc(&format!(
        "{OPS}p = program(op1, post: \"fanuc\", number: 1, units: \"inch\")\n"
    ))
    .replace("tol: 0.01", "tol: 0.002");
    let cam = forge_cam_lang::run(&src, &dir());
    assert!(
        cam.warnings
            .iter()
            .any(|w| w.contains("in inches") && w.contains("0.00254") && w.contains("units: \"mm\"")),
        "{:?}",
        cam.warnings
    );
}

#[test]
fn an_inch_program_runs_on_its_machine_as_the_mm_one() {
    // the control reads it in inches: the same joint motion (to the inch rounding), no contact
    let mm = run("fanuc", "");
    let inch = run("fanuc", ", units: \"inch\"");
    assert!(inch.programs[0].inch && !mm.programs[0].inch);
    let a = mm.machine_run(0).expect("mm run");
    let b = inch.machine_run(0).expect("inch run");
    assert!(b.contacts.contacts.is_empty() && a.contacts.contacts.is_empty());
    assert!(b.tl.violations.is_empty(), "{:?}", b.tl.violations);
    assert!(b.contacts.pairs_checked > 0);
    let (ta, tb) = (a.tl.t_min, b.tl.t_min);
    assert!((ta - tb).abs() <= 0.01 * ta, "{ta} s in mm, {tb} s in inches");
}
