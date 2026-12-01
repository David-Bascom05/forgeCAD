//! A G00 is certified as the control may move it (research/cam/safety-audit.md, class b). A
//! control's G00 may be a dog-leg, each axis at its own rate. So a rapid wholly above everything
//! the tool must miss is posted as one move (clear in any axis order, Heights.lean), and one below
//! that is posted one axis at a time. Every path is entered from its clear height over its start:
//! the move from a tool change's Z home, or from the last path's end, stays above everything. The
//! clear height must be above everything (`LowClear`, with the fix).
mod common;
use common::dir;

/// A position as the text knows it (an axis not yet stated is unknown).
type Pos = [Option<f64>; 3];

/// The text's moves: whether a G0, from, to, and the block.
fn moves(t: &str) -> Vec<(bool, Pos, Pos, String)> {
    let mut out = vec![];
    let (mut g0, mut pos) = (false, [None; 3]);
    for l in t.lines() {
        let w: Vec<&str> = l.split_whitespace().collect();
        if w.iter().any(|x| x.starts_with("G28") || *x == "M06") {
            pos = [None; 3];
        }
        for x in &w {
            match *x {
                "G0" | "G00" => g0 = true,
                "G1" | "G01" | "G2" | "G02" | "G3" | "G03" => g0 = false,
                _ => {}
            }
        }
        let mut to = pos;
        let mut any = false;
        for (k, c) in ['X', 'Y', 'Z'].into_iter().enumerate() {
            if let Some(v) = w.iter().find_map(|x| x.strip_prefix(c)) {
                to[k] = v
                    .trim_end_matches('.')
                    .parse::<f64>()
                    .ok()
                    .or_else(|| v.parse().ok());
                any = true;
            }
        }
        if any && !w.iter().any(|x| x.starts_with("G28") || x.starts_with("G8")) {
            out.push((g0, pos, to, l.to_string()));
            pos = to;
        }
    }
    out
}

#[test]
fn a_rapid_below_everything_is_posted_one_axis_at_a_time() {
    for f in [
        "flange_cam.fg",
        "bracket_cam.fg",
        "plate_break_cam.fg",
        "well_island_cam.fg",
    ] {
        let src = std::fs::read_to_string(dir().join(f)).unwrap();
        let cam = forge_cam_lang::run(&src, &dir());
        assert!(cam.ok, "{f}: {:?}", cam.errors);
        for p in &cam.programs {
            let t = p.text.as_deref().unwrap();
            for (g0, from, to, l) in moves(t) {
                if !g0 {
                    continue;
                }
                let changed = (0..3).filter(|&k| from[k] != to[k]).count();
                // (the stock's top is Z0 in these documents' work offsets, every obstacle at or
                // under it but the vise's jaws, which are lower)
                let low = from[2].is_none_or(|z| z <= 0.0) || to[2].is_some_and(|z| z <= 0.0);
                assert!(
                    changed <= 1 || !low || from[2].is_none(),
                    "{f} {}: {l}\n{t}",
                    p.name
                );
            }
        }
    }
}

#[test]
fn every_path_is_entered_from_its_clear_height() {
    let src = std::fs::read_to_string(dir().join("flange_cam.fg")).unwrap();
    let cam = forge_cam_lang::run(&src, &dir());
    let t = cam.programs[0].text.as_deref().unwrap();
    let ms = moves(t);
    // the first move after each tool change is to the clear height (stock top + 10: Z10.)
    let mut after_change = false;
    for l in t.lines() {
        if l.contains("M06") {
            after_change = true;
            continue;
        }
        if after_change && (l.contains(" X") || l.contains(" Z")) && !l.contains("G43") {
            assert!(l.contains("Z10."), "{l}\n{t}");
            after_change = false;
        }
    }
    assert!(!ms.is_empty());
}

/// A project of its own: the flange, and a post of workholding (a 20 square block, 80 tall)
/// standing well away from it.
fn project() -> std::path::PathBuf {
    let d = forge_dirs::temp_dir().join(format!("forge-cam-lowclear-{}", forge_dirs::process_id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(d.join("cam/workholding")).unwrap();
    std::fs::copy(dir().join("flange.fg"), d.join("flange.fg")).unwrap();
    let post = "sketch plan(on: xy) {\n  outline = rect(corner: (-10, -10), size: (20, 20))\n}\npost = extrude(plan, 80)\n";
    std::fs::write(d.join("post.fg"), post).unwrap();
    std::fs::write(
        d.join("cam/workholding/mine.toml"),
        "[[workholding]]\nname = \"my-post\"\nkind = \"custom\"\nvendor = \"me\"\nproduct = \"a tall post\"\nmodel_file = \"post.fg\"\n",
    )
    .unwrap();
    d
}

#[test]
fn a_clear_height_under_the_workholding_is_refused_with_the_fix() {
    // a post standing well away from the part, taller than the clear height: no checked move
    // comes near it, but the moves between paths (in any axis order from a tool change's Z home)
    // are clear only above everything
    let d = project();
    let src = "machining\nf = part(\"flange.fg\", group: \"N\")\nm = machine(\"generic-vmc3\")\nt1 = tool(\"flat-10\", t: 1, stickout: 32, holder: \"bt40-er32\")\nop1 = setup(f, machine: m, stock: box(margin: (3, 3, 2)), origin: \"top-center\", tol: 0.01, fixture: workholding(\"my-post\", at: (300, 0, -20)))\nskim = facing(op1, tool: t1, to: 19.95, step: 1)\nprog = program(op1, post: \"fanuc\")\n";
    let cam = forge_cam_lang::run(src, &d);
    let p = &cam.programs[0];
    assert_eq!(
        p.code.as_deref(),
        Some("LowClear"),
        "{:?} {:?} {:?}",
        p.error,
        cam.errors,
        cam.ops
            .iter()
            .map(|o| (&o.name, &o.status, &o.refusal))
            .collect::<Vec<_>>()
    );
    let e = p.error.as_deref().unwrap();
    assert!(e.contains("SetArg clear: "), "{e}");
    assert!(p.text.is_none() && !cam.ok);
    // at the clear height the fix names, it is posted
    let n: String = e
        .rsplit("SetArg clear: ")
        .next()
        .unwrap()
        .chars()
        .take_while(|c| c.is_ascii_digit() || *c == '.')
        .collect();
    let fixed = src.replace("tol: 0.01,", &format!("tol: 0.01, clear: {n},"));
    let cam = forge_cam_lang::run(&fixed, &d);
    assert!(
        cam.programs[0].text.is_some(),
        "{:?} {:?}",
        cam.programs[0].error,
        cam.errors
    );
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn the_legs_of_a_rapid() {
    use forge_cam_lang::rapid_legs;
    // above everything (z ≥ 5 at both ends): one move, any axis order is clear
    assert_eq!(
        rapid_legs([0.0, 0.0, 10.0], [5.0, 6.0, 8.0], 5.0),
        vec![[5.0, 6.0, 8.0]]
    );
    // down below it: X, then Y at the higher z, then down
    assert_eq!(
        rapid_legs([0.0, 0.0, 10.0], [5.0, 6.0, 1.0], 5.0),
        vec![[5.0, 0.0, 10.0], [5.0, 6.0, 10.0], [5.0, 6.0, 1.0]]
    );
    // up from below it: up first, then X, then Y
    assert_eq!(
        rapid_legs([5.0, 6.0, 1.0], [0.0, 0.0, 10.0], 5.0),
        vec![[5.0, 6.0, 10.0], [0.0, 6.0, 10.0], [0.0, 0.0, 10.0]]
    );
    // level below it: X then Y
    assert_eq!(
        rapid_legs([0.0, 0.0, 1.0], [5.0, 6.0, 1.0], 5.0),
        vec![[5.0, 0.0, 1.0], [5.0, 6.0, 1.0]]
    );
    // one axis: itself
    assert_eq!(
        rapid_legs([0.0, 0.0, 1.0], [0.0, 0.0, 9.0], 5.0),
        vec![[0.0, 0.0, 9.0]]
    );
}
