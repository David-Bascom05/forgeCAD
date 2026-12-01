//! Camera paths (`campath.rs`). This checks:
//! - keys read from the text, with values held, views as eye directions, and turns
//! - each refusal, on the statement
//! - nothing of the part's geometry changed (same history, faces, volume bits, STEP)
//! - the build's JSON lists the paths, and a param a path reads counts as used by it

use forge_lang::Run;

const PLATE: &str = "shared L = 60
shared W = 30
shared t = 6
sketch plan(on: xy) {
  outline = rect(corner: (0, 0), size: (L, W))
}
base = extrude(plan, t)
";

fn run(extra: &str) -> Run {
    forge_lang::run(&format!("{PLATE}{extra}"), Default::default(), Default::default()).0
}

fn err_kind(r: &Run) -> String {
    r.errors.first().map(|e| e.kind().to_string()).unwrap_or_default()
}

#[test]
fn a_path_reads_its_keys() {
    let r = run(
        "tour = camera_path(seconds: 8, keys: [{t: 0, view: \"iso\", dist: 200},
      {t: 4, view: \"front\"}, {t: 8, yaw: 30deg, pitch: 10deg, dist: 400, turns: 1,
      target: (L / 2, W / 2, t), fov: 30deg}], ease: \"linear\")\n",
    );
    assert!(r.ok(), "{:?}", r.errors);
    let p = &r.campaths[0];
    assert_eq!(p.id, "tour");
    assert_eq!(p.seconds, 8.0);
    assert_eq!(p.keys.len(), 3);
    assert_eq!(p.keys[1].view, Some("front"));
    assert_eq!(p.keys[2].target, Some([30.0, 15.0, 6.0]));
    // front at 4 s, the distance held from the first key
    let s = p.sample(4.0);
    assert!((s.yaw.unwrap().to_degrees() + 90.0).abs() < 1e-9);
    assert!(s.pitch.unwrap().abs() < 1e-12);
    assert!((s.dist.unwrap() - 200.0).abs() < 1e-9);
    // the last key: its yaw is reached the short way (from -90 to 30), plus a whole turn
    let e = p.sample(8.0);
    assert!((e.yaw.unwrap().to_degrees() - (30.0 + 360.0)).abs() < 1e-9);
    assert!((e.fov.unwrap().to_degrees() - 30.0).abs() < 1e-9);
    // a target given only at the last key is the target throughout
    assert_eq!(p.sample(0.0).target, Some([30.0, 15.0, 6.0]));
}

#[test]
fn a_turntable_needs_no_keys() {
    let r = run("round = camera_path(turntable: 2)\n");
    assert!(r.ok(), "{:?}", r.errors);
    let p = &r.campaths[0];
    assert_eq!(p.seconds, forge_lang::campath::TURNTABLE_SECONDS);
    assert!((p.sample(p.seconds / 2.0).spin - std::f64::consts::TAU).abs() < 1e-12);
    assert_eq!(p.sample(1.0).yaw, None);
}

#[test]
fn the_length_defaults_to_the_last_key() {
    let r = run("p = camera_path(keys: [{t: 0, view: \"iso\"}, {t: 5, view: \"top\"}])\n");
    assert!(r.ok(), "{:?}", r.errors);
    assert_eq!(r.campaths[0].seconds, 5.0);
}

#[test]
fn each_refusal_is_on_the_statement() {
    let cases = [
        ("p = camera_path(seconds: 4)\n", "MissingArg"),
        (
            "p = camera_path(keys: [{t: 2, view: \"iso\"}, {t: 1, view: \"top\"}])\n",
            "BadValue",
        ),
        (
            "p = camera_path(seconds: 2, keys: [{t: 0}, {t: 3}])\n",
            "BadValue",
        ),
        (
            "p = camera_path(keys: [{t: 0, view: \"sideways\"}])\n",
            "UnknownWord",
        ),
        ("p = camera_path(keys: [{t: 0, zoom: 2}])\n", "UnknownArg"),
        ("p = camera_path(keys: [{view: \"iso\"}])\n", "MissingArg"),
        (
            "p = camera_path(keys: [{t: 0, view: \"iso\", yaw: 10deg}])\n",
            "BadValue",
        ),
        ("p = camera_path(keys: [{t: 0, pitch: 100deg}])\n", "BadValue"),
        ("p = camera_path(keys: [{t: 0, dist: 0}])\n", "BadValue"),
        ("p = camera_path(keys: [{t: 0, dist: 30deg}])\n", "WrongDim"),
        ("p = camera_path(turntable: 1, seconds: 0)\n", "BadValue"),
        ("p = camera_path(turntable: 1, ease: \"bouncy\")\n", "UnknownWord"),
        ("p = camera_path(keys: 3)\n", "WrongType"),
    ];
    for (src, want) in cases {
        let r = run(src);
        assert_eq!(err_kind(&r), want, "{src}: {:?}", r.errors);
        let line = PLATE.lines().count() as u32 + 1;
        let span = r.errors[0].span().expect("a span");
        let at = format!("{PLATE}{src}")[..span.lo as usize].matches('\n').count() as u32 + 1;
        assert_eq!(at, line, "{src}");
    }
}

#[test]
fn a_path_changes_nothing_of_the_part() {
    let without = run("");
    let with = run("tour = camera_path(turntable: 1, keys: [{t: 0, view: \"iso\", dist: 3 * L}])\n");
    assert!(without.ok() && with.ok(), "{:?}", with.errors);
    let kinds = |r: &Run| r.feats.iter().map(|f| (f.id.clone(), f.kind)).collect::<Vec<_>>();
    assert_eq!(kinds(&without), kinds(&with));
    let names = |r: &Run| {
        let b = r.body.as_ref().unwrap();
        b.face_ids().map(|f| b.face(f).name).collect::<Vec<_>>()
    };
    assert_eq!(names(&without), names(&with));
    let (a, b) = (without.measure.as_ref().unwrap(), with.measure.as_ref().unwrap());
    assert_eq!(a.volume.to_bits(), b.volume.to_bits());
    let step = |r: &Run| forge_lang::export::step(r, "plate").unwrap()[0].text.clone();
    assert_eq!(step(&without), step(&with));
}

#[test]
fn the_build_lists_paths_and_their_params() {
    let src = format!(
        "{PLATE}param tour.far = 300\ntour = camera_path(keys: [{{t: 0, view: \"iso\", dist: far}}, {{t: 2, view: \"top\"}}])\n"
    );
    let r = forge_lang::run(&src, Default::default(), Default::default()).0;
    assert!(r.ok(), "{:?}", r.errors);
    let j = forge_lang::report::json(&r, &src).to_string();
    assert!(j.contains("\"camera_paths\""), "{j}");
    assert!(j.contains("\"dist_mm\":300"), "{j}");
    let uses = forge_lang::report::uses(&r);
    assert!(uses.values().any(|v| v.contains(&"tour".to_string())), "{uses:?}");
}

#[test]
fn a_check_reads_the_path_too() {
    // `check` stops before the kernel; the path is all numbers, so it is the same
    let src = format!("{PLATE}p = camera_path(keys: [{{t: 0, view: \"iso\"}}, {{t: 3, view: \"left\"}}])\n");
    let opts = forge_lang::Options {
        build: false,
        ..Default::default()
    };
    let c = forge_lang::run(&src, opts, Default::default()).0;
    assert!(c.errors.is_empty(), "{:?}", c.errors);
    assert_eq!(c.campaths[0].seconds, 3.0);
}

#[test]
fn a_paths_numbers_are_not_design_numbers() {
    // like iProperties and written poses: where the camera goes, never a loose-literal lint
    let r = run(
        "p = camera_path(seconds: 7, keys: [{t: 0, yaw: 33deg, pitch: 21deg, dist: 345}, {t: 7, view: \"top\"}])\n",
    );
    assert!(r.ok(), "{:?}", r.errors);
    let loose = r
        .warnings
        .iter()
        .filter(|w| matches!(w, forge_lang::error::Warning::Lint(e) if e.kind() == "LooseLiteral"))
        .count();
    assert_eq!(loose, 0);
}

/// Every sampled number's bits, printed so a failure shows what to paste.
fn bits(r: &Run) -> Vec<u64> {
    let p = &r.campaths[0];
    let mut out = vec![];
    for k in 0..=16 {
        let s = p.sample(p.seconds * k as f64 / 16.0);
        for v in [
            s.yaw,
            s.pitch,
            s.dist,
            s.fov,
            s.target.map(|t| t[0]),
            Some(s.spin),
        ] {
            out.push(v.map_or(0, f64::to_bits));
        }
    }
    out
}

#[test]
fn the_samples_are_the_same_bits_everywhere() {
    // native = wasm: dmath only, so these bits hold on every target (the wasm job runs this)
    let r = run("tour = camera_path(seconds: 6, turntable: 0.5, keys: [{t: 0, view: \"iso\", dist: 120, fov: 30deg},
      {t: 2.5, yaw: 200deg, pitch: -20deg, dist: 400, target: (10, 0, 3)}, {t: 6, view: \"top\", turns: -1, fov: 50deg}])\n");
    assert!(r.ok(), "{:?}", r.errors);
    let b = bits(&r);
    let h = b
        .iter()
        .fold(0xcbf29ce484222325u64, |h, v| (h ^ v).wrapping_mul(0x100000001b3));
    assert_eq!(h, GOLDEN, "{h:#x}");
}
const GOLDEN: u64 = 0x183f78724c456e87;
