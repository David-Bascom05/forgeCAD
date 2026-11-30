//! A document's lights (`lights.rs`). This checks:
//! - the style, each light's changes and Render Studio's lighting, read from the text
//! - one per document, and each refusal, on the statement
//! - nothing of the part's geometry changed (same history, faces, volume bits, STEP)
//! - the build's JSON lists them, a param they read counts as used, and they are not linted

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
fn the_lights_read_from_the_text() {
    let r = run("scene = lights(style: \"warm_light\", key: {dir: (0, 0, 2), frame: \"world\", colour: \"#FF8000\", strength: 0.7},
      fill: {strength: 0.1}, studio: \"softbox\", turn: 30deg, strength: 1.5, exposure: -0.5)\n");
    assert!(r.ok(), "{:?}", r.errors);
    let l = r.lights.as_ref().expect("the document's lights");
    assert_eq!(l.id, "scene");
    assert_eq!(l.style, "warm_light");
    assert_eq!(l.key.dir, Some([0.0, 0.0, 1.0]), "made unit");
    assert_eq!(l.key.eye, Some(false));
    assert_eq!(l.key.colour, Some([1.0, 128.0 / 255.0, 0.0]));
    assert_eq!(l.key.strength, Some(0.7));
    assert_eq!(l.fill.strength, Some(0.1));
    assert_eq!(l.fill.dir, None, "the style's");
    assert_eq!(l.studio.as_deref(), Some("softbox"));
    assert!((l.turn.unwrap().to_degrees() - 30.0).abs() < 1e-12);
    assert_eq!((l.strength, l.exposure), (Some(1.5), Some(-0.5)));
    // its numbers are presentation: no loose-literal lint
    let loose = r
        .warnings
        .iter()
        .filter(|w| matches!(w, forge_lang::error::Warning::Lint(e) if e.kind() == "LooseLiteral"))
        .count();
    assert_eq!(loose, 0);
}

#[test]
fn a_style_alone_is_the_studio_set_by_default() {
    let r = run("scene = lights()\n");
    assert!(r.ok(), "{:?}", r.errors);
    let l = r.lights.as_ref().unwrap();
    assert_eq!(l.style, "studio");
    assert_eq!(l.key, Default::default());
    assert_eq!(l.studio, None);
    // none: the app's own
    assert!(run("").lights.is_none());
}

#[test]
fn each_refusal_is_on_the_statement() {
    let cases = [
        ("a = lights()\nb = lights()\n", "DuplicateId"),
        ("s = lights(style: \"disco\")\n", "UnknownWord"),
        ("s = lights(key: {dir: (0, 0, 0)})\n", "BadValue"),
        ("s = lights(key: {frame: \"room\"})\n", "UnknownWord"),
        ("s = lights(key: {colour: \"red\"})\n", "BadValue"),
        ("s = lights(key: {strength: 9})\n", "BadValue"),
        ("s = lights(key: {glow: 1})\n", "UnknownArg"),
        ("s = lights(key: 3)\n", "WrongType"),
        ("s = lights(strength: 20)\n", "BadValue"),
        ("s = lights(exposure: 9)\n", "BadValue"),
        ("s = lights(studio: 3)\n", "WrongType"),
        ("s = lights(turn: 5mm)\n", "WrongDim"),
    ];
    for (src, want) in cases {
        let r = run(src);
        assert_eq!(err_kind(&r), want, "{src}: {:?}", r.errors);
        let span = r.errors[0].span().expect("a span");
        let full = format!("{PLATE}{src}");
        let line = full[..span.lo as usize].matches('\n').count();
        let last = full.lines().count() - 1;
        assert_eq!(line, last, "{src}: on its own (the last) statement");
    }
}

#[test]
fn lights_change_nothing_of_the_part() {
    let without = run("");
    let with = run("scene = lights(style: \"dark_sky\", studio: \"softbox\")\n");
    assert!(without.ok() && with.ok(), "{:?}", with.errors);
    let kinds = |r: &Run| r.feats.iter().map(|f| (f.id.clone(), f.kind)).collect::<Vec<_>>();
    assert_eq!(kinds(&without), kinds(&with));
    let (a, b) = (without.measure.as_ref().unwrap(), with.measure.as_ref().unwrap());
    assert_eq!(a.volume.to_bits(), b.volume.to_bits());
    let step = |r: &Run| forge_lang::export::step(r, "plate").unwrap()[0].text.clone();
    assert_eq!(step(&without), step(&with));
}

#[test]
fn the_build_lists_them_and_their_params() {
    let src = format!("{PLATE}param scene.k = ratio(0.6)\nscene = lights(key: {{strength: k}})\n");
    let r = forge_lang::run(&src, Default::default(), Default::default()).0;
    assert!(r.ok(), "{:?}", r.errors);
    let j = forge_lang::report::json(&r, &src).to_string();
    assert!(
        j.contains("\"lights\":{\"id\":\"scene\",\"style\":\"studio\""),
        "{j}"
    );
    let uses = forge_lang::report::uses(&r);
    assert!(
        uses.values().any(|v| v.contains(&"scene".to_string())),
        "{uses:?}"
    );
}
