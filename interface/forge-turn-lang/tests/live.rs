//! Live tooling in a turning document (examples/machined/pin_turn.fg): a cross hole and a flat
//! with C held, certified on the finished part turned to C, posted on linuxcnc-lathe; a dialect
//! with no cited live codes refuses; a hole the part does not have is refused by the checker.
use std::path::Path;

fn dir() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/machined")
}

fn doc() -> String {
    std::fs::read_to_string(dir().join("pin_turn.fg")).unwrap()
}

fn show(cam: &forge_turn_lang::TurnCam) {
    for e in &cam.errors {
        eprintln!("ERROR {e}");
    }
    for o in &cam.ops {
        eprintln!("{} {} {} {:?}", o.name, o.kind, o.status, o.refusal);
    }
    for p in &cam.programs {
        eprintln!("program {} {:?}", p.name, p.error);
    }
}

#[test]
fn the_pin_s_flat_and_holes_are_certified_and_posted() {
    let cam = forge_turn_lang::run(&doc(), &dir());
    show(&cam);
    assert!(cam.ok, "{:?}", cam.errors);
    assert!(cam.ops.iter().all(|o| o.status == "built"));
    // placed: G5 in full, the live moves' travel too
    assert_eq!(cam.certification(), "full");
    let text = cam.program_text().unwrap();
    if std::env::var("FORGE_TURN_SHOW").is_ok() {
        eprintln!("{text}");
    }
    for w in [
        "G00 C0.",
        "G00 C-90.",
        "S1500 $1",
        "S4000 $1",
        "S1800 $1",
        "M3 $1",
        "M5 $1",
    ] {
        assert!(text.lines().any(|l| l == w), "{w}");
    }
}

#[test]
fn a_hole_where_the_part_has_none_is_refused() {
    // the face hole is on the part's +y side (C -90 on this lathe); at C 0 the drill would go
    // into the finished part where it is solid
    let src = doc().replace("r: 5, c: -90", "r: 5, c: 0");
    let cam = forge_turn_lang::run(&src, &dir());
    show(&cam);
    assert!(!cam.ok);
    let fh = cam.ops.iter().find(|o| o.name == "fh").unwrap();
    assert_eq!(fh.status, "refused");
    assert!(
        fh.refusal.as_deref().unwrap_or("").contains("gouge (live)"),
        "{:?}",
        fh.refusal
    );
}

#[test]
fn a_hole_across_the_round_is_refused_with_why() {
    // a part with a Ø5 hole across its round at z = -15 (along y): the round is trimmed by a
    // cylinder, which the checker takes whole (sound, stricter), and the refusal says so
    let tmp = forge_dirs::temp_dir().join(format!("forge-live-{}", forge_dirs::process_id()));
    std::fs::create_dir_all(&tmp).unwrap();
    let pin = std::fs::read_to_string(dir().join("pin.fg")).unwrap().replace(
        "expect valid",
        "sketch cr(on: prof.plane) {\n  c = circle((0, -15), 2.5)\n}\nch = cut(cr.c, sym(w))\n\nexpect valid",
    );
    std::fs::write(tmp.join("pin.fg"), pin).unwrap();
    let src = doc().replace(
        "prog  =",
        "xr    = cross_hole(op1, tool: d5, z: -15, c: -90, to: -9, rpm: 1500, feed: 120)\nprog  =",
    );
    let cam = forge_turn_lang::run(&src, &tmp);
    show(&cam);
    let xr = cam.ops.iter().find(|o| o.name == "xr").unwrap();
    assert_eq!(xr.status, "refused");
    let why = xr.refusal.as_deref().unwrap_or("");
    assert!(
        why.contains("taken whole") && why.contains("Drill from a flat"),
        "{why}"
    );
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn a_lathe_dialect_with_no_cited_live_codes_refuses_the_program() {
    let src = doc().replace("post: \"linuxcnc-lathe\"", "post: \"haas-lathe\"");
    let cam = forge_turn_lang::run(&src, &dir());
    assert!(!cam.ok);
    let e = cam.programs[0].error.as_deref().unwrap_or("");
    assert!(e.contains("no live-tool codes") && e.contains("M133"), "{e}");
}

#[test]
fn a_round_notched_by_a_flat_lowers_to_exactly_its_strips() {
    // pin.fg's round (r 10, z -40 to 0) less the flat's notch (|angle| < acos(0.8), z -35 to -25):
    // forge_cam::lower takes it as strips (more than two seams), whose union is the face
    let src = std::fs::read_to_string(dir().join("pin.fg")).unwrap();
    let (run, _) = forge_lang::run(&src, forge_lang::Options::default(), Default::default());
    let faces = forge_cam::lower::lower(&run.body.unwrap()).unwrap();
    let round: Vec<_> = faces
        .iter()
        .filter_map(|f| match f.surf {
            forge_cam_geom::check::Surf::Cyl { o, x, y, ax, r }
                if (r - 10.0).abs() < 1e-9 && ax[2].abs() == 1.0 =>
            {
                Some((o, x, y, ax, f.p, f.q))
            }
            _ => None,
        })
        .collect();
    assert!(round.len() > 1, "{}", round.len());
    let inside = |a: f64, h: f64| {
        round.iter().any(|&(o, x, y, ax, p, q)| {
            let (sa, ca) = forge_math::dmath::sin_cos(a);
            let pt = [10.0 * ca, 10.0 * sa, h];
            let d = [pt[0] - o[0], pt[1] - o[1], pt[2] - o[2]];
            let dot = |u: [f64; 3]| d[0] * u[0] + d[1] * u[1] + d[2] * u[2];
            let phi = forge_math::dmath::atan2(dot(y), dot(x));
            let (sh, ch) = forge_math::dmath::sin_cos(0.5 * phi);
            let t = sh / ch;
            t >= p.lo && t <= p.hi && dot(ax) >= q.lo && dot(ax) <= q.hi
        })
    };
    // acos(0.8) = atan2(0.6, 0.8)
    let alpha = forge_math::dmath::atan2(0.6, 0.8);
    for i in 0..72 {
        let a = -std::f64::consts::PI + (i as f64 + 0.5) * std::f64::consts::TAU / 72.0;
        for h in [-39.0, -34.0, -30.0, -26.0, -20.0, -1.0] {
            let notch = a.abs() < alpha - 1e-3 && h > -35.0 + 1e-3 && h < -25.0 - 1e-3;
            let edge = (a.abs() - alpha).abs() < 1e-3;
            if edge {
                continue;
            }
            assert_eq!(inside(a, h), !notch, "angle {a} height {h}");
        }
    }
}

#[test]
fn a_live_move_past_the_lathe_s_travel_is_refused() {
    // through the axis to radius -10.5: the generic live lathe's X (a radius) reaches -10
    let src = doc().replace(
        "prog  =",
        "xt    = cross_hole(op1, tool: d5, z: -30, c: 0, to: -10.5, rpm: 1500, feed: 120)\nprog  =",
    );
    let cam = forge_turn_lang::run(&src, &dir());
    let xt = cam.ops.iter().find(|o| o.name == "xt").unwrap();
    assert_eq!(xt.status, "refused");
    let why = xt.refusal.as_deref().unwrap_or("");
    assert!(
        why.contains("travel (live)") && why.contains("\u{2212}10 to 250 mm"),
        "{why}"
    );
}
