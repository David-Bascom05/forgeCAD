//! A program of several setups runs each in its own work offset, with a program stop before each
//! setup but the first, for the refixture. It once wrote one G54 at the top and nothing between
//! the setups: the second setup's moves ran in the first's offset, where its part is not, and
//! the program was certified. Now the setups must have their own offsets (refused, typed, with
//! the fix, when two share one); the post writes each setup's offset and an M00 between them,
//! and the text read back is checked to do so.
mod common;
use common::dir;

/// bracket_cam.fg's three setups (vise, soft jaws, the part turned over), posted as one program.
fn combined(wcs: [u32; 3]) -> String {
    let src = std::fs::read_to_string(dir().join("bracket_cam.fg")).unwrap();
    let mut out = String::new();
    for l in src.lines() {
        if l.starts_with("p1 ") || l.starts_with("pj ") || l.starts_with("p2 ") {
            continue;
        }
        let l = match l.split_whitespace().next() {
            Some("op1") => l.replace("tol: tol,", &format!("tol: tol, wcs: {},", wcs[0])),
            Some("opj") => l.replace("tol: tol,", &format!("tol: tol, wcs: {},", wcs[1])),
            Some("op2") => l.replace("tol: tol,", &format!("tol: tol, wcs: {},", wcs[2])),
            _ => l.to_string(),
        };
        out.push_str(&l);
        out.push('\n');
    }
    out.push_str("p    = program((op1, opj, op2), post: \"fanuc\", number: 2000)\n");
    out
}

#[test]
fn three_setups_on_one_work_offset_are_refused_with_the_fix() {
    let cam = forge_cam_lang::run(&combined([0, 0, 0]), &dir());
    let p = &cam.programs[0];
    assert_eq!(p.code.as_deref(), Some("SameWorkOffset"), "{:?}", p.error);
    let e = p.error.as_deref().unwrap();
    assert!(e.contains("SetArg wcs: 1 on setup `opj` (G55)"), "{e}");
    assert!(p.text.is_none());
    assert!(!cam.ok);
}

#[test]
fn three_setups_post_their_own_offsets_with_a_stop_between() {
    let cam = forge_cam_lang::run(&combined([0, 1, 2]), &dir());
    let p = &cam.programs[0];
    assert!(p.error.is_none(), "{:?} {:?}", p.code, p.error);
    assert!(cam.ok, "{:?}", cam.errors);
    let t = p.text.as_deref().unwrap();
    let word = |w: &str| t.lines().filter(|l| l.split_whitespace().any(|x| x == w)).count();
    assert_eq!((word("G54"), word("G55"), word("G56")), (1, 1, 1), "{t}");
    assert_eq!(word("M00"), 2, "{t}");
    // in order: G54 .. M00 .. G55 .. M00 .. G56, each stop after the spindle is off and Z home,
    // each offset before its setup's first tool change
    let at = |w: &str, from: usize| {
        t.lines()
            .enumerate()
            .skip(from)
            .find(|(_, l)| l.split_whitespace().any(|x| x == w))
            .map(|(i, _)| i)
            .unwrap()
    };
    let g54 = at("G54", 0);
    let s1 = at("M00", g54);
    let g55 = at("G55", s1);
    let s2 = at("M00", g55);
    let g56 = at("G56", s2);
    let lines: Vec<&str> = t.lines().collect();
    for s in [s1, s2] {
        let before = lines[..s].join("\n");
        let tail = &before[before.rfind("M06").unwrap()..];
        assert!(
            tail.contains("M05") && tail.contains("M09") && tail.contains("G28 Z0."),
            "{tail}"
        );
    }
    assert!(at("M06", g55) > g55 && at("M06", g56) > g56);
    // every op certified on the text
    assert!(
        cam.ops.iter().all(|o| o.status == "built"),
        "{:?}",
        cam.ops.iter().map(|o| (&o.name, &o.status)).collect::<Vec<_>>()
    );
}

#[test]
fn a_work_offset_out_of_range_is_refused() {
    for w in ["6", "-1", "1.5"] {
        let src = combined([0, 1, 2]).replace("wcs: 1,", &format!("wcs: {w},"));
        let cam = forge_cam_lang::run(&src, &dir());
        assert!(
            cam.errors.iter().any(|e| e.contains("SetArg wcs: 0")),
            "{w}: {:?}",
            cam.errors
        );
        assert!(!cam.ok);
    }
}

#[test]
fn a_post_with_no_stop_or_no_offsets_refuses_the_setups_together() {
    for (post, code) in [("grbl", "NoProgramStop"), ("heidenhain", "NoWorkOffsets")] {
        let src = combined([0, 1, 2]).replace(
            "post: \"fanuc\", number: 2000",
            &format!("post: \"{post}\", number: 2000"),
        );
        let cam = forge_cam_lang::run(&src, &dir());
        let p = &cam.programs[0];
        assert_eq!(p.code.as_deref(), Some(code), "{post}: {:?}", p.error);
        assert!(p.text.is_none());
    }
}
