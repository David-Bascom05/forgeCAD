//! Configurations: a part family in one file. `configs(default: ROW, ROW: {..}, ..)` is its
//! table; it evaluates to the chosen row. Another row is chosen by writing its name in
//! `default:` (`configs::choose`, what `--config` and an assembly's `part(F, config:)` do).

use forge_lang::configs::{ChooseError, choose};
use forge_lang::error::Error;
use forge_lang::{Options, Run};
use std::path::PathBuf;

fn run(src: &str) -> Run {
    forge_lang::run(src, Options::default(), Default::default()).0
}

fn volume(src: &str) -> f64 {
    let r = run(src);
    assert!(r.errors.is_empty(), "{}", forge_lang::report::text(&r, src));
    r.measure.as_ref().expect("measured").volume
}

/// The first error's kind (the names read from a refused table are unknown after it).
fn first(src: &str) -> &'static str {
    run(src).errors.first().map_or("none", Error::kind)
}

const PLATE: &str = "shared size = configs(default: \"small\",
  small: {L: 40, W: 20, t: 4},
  large: {L: 80, W: 40, t: 6})
shared L = size.L
shared W = size.W
shared t = size.t
sketch plan(on: xy) {
  o = rect(corner: (0, 0), size: (L, W))
}
base = extrude(plan, t)
";

#[test]
fn the_default_row_is_built_and_the_table_is_reported() {
    let r = run(PLATE);
    assert!(r.errors.is_empty(), "{}", forge_lang::report::text(&r, PLATE));
    assert!((r.measure.as_ref().unwrap().volume - 3200.0).abs() < 1e-9);
    let t = r.props.configs.as_ref().expect("a table");
    assert_eq!(t.rows, ["small", "large"]);
    assert_eq!(t.chosen, "small");
    assert_eq!(
        t.values[1],
        [
            ("L".into(), "80".into()),
            ("W".into(), "40".into()),
            ("t".into(), "6".into())
        ]
    );
}

#[test]
fn choosing_a_row_writes_it_as_the_default() {
    let large = choose(PLATE, "large").expect("a row");
    assert!(large.contains("default: \"large\""));
    assert!((volume(&large) - 19200.0).abs() < 1e-9);
    assert_eq!(
        choose(PLATE, "huge"),
        Err(ChooseError::NoRow {
            row: "huge".into(),
            rows: vec!["small".into(), "large".into()]
        })
    );
    assert_eq!(choose("shared t = 2\n", "large"), Err(ChooseError::NoTable));
}

#[test]
fn a_table_that_is_not_one_is_refused() {
    let unknown = PLATE.replace("default: \"small\"", "default: \"medium\"");
    assert_eq!(first(&unknown), "UnknownConfig");
    let ragged = PLATE.replace("large: {L: 80, W: 40, t: 6}", "large: {L: 80, W: 40}");
    assert_eq!(first(&ragged), "Configs");
    let twice = PLATE.replace("large: {", "small: {");
    assert_eq!(first(&twice), "Configs");
    let no_default = PLATE.replace("default: \"small\",\n  ", "");
    assert_eq!(first(&no_default), "MissingArg");
}

#[test]
fn an_assembly_places_each_configuration_as_its_own_part() {
    let d = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("configs-asm");
    let _ = std::fs::create_dir_all(&d);
    std::fs::write(d.join("plate.fg"), PLATE).unwrap();
    let asm = "assembly
a = part(\"plate.fg\", ground: true)
b = part(\"plate.fg\", config: \"large\", ground: true, at: pose(at: (0, 0, 50)))
c = part(\"plate.fg\", config: \"large\", ground: true, at: pose(at: (0, 0, 100)))
";
    let opts = Options {
        dir: Some(d.clone()),
        ..Options::default()
    };
    let r = forge_lang::run(asm, opts.clone(), Default::default()).0;
    assert!(r.errors.is_empty(), "{}", forge_lang::report::text(&r, asm));
    let bom = &r.asm.as_ref().expect("an assembly").bom;
    assert_eq!(bom.len(), 2, "{bom:?}");
    assert!(
        bom.iter().any(|(k, n)| k.contains("config:large") && *n == 2),
        "{bom:?}"
    );
    let bad = asm.replace("config: \"large\", ground", "config: \"huge\", ground");
    let r = forge_lang::run(&bad, opts, Default::default()).0;
    let text = forge_lang::report::text(&r, &bad);
    assert!(text.contains("no configuration huge"), "{text}");
}
