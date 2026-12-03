//! A solid's colour out to STEP and back: written as AP214's presentation styles it
//! (STYLED_ITEM down to COLOUR_RGB, presented in the solids' context), read back onto the solid;
//! a file without one gives none, and an export without one writes nothing of it.
use forge_math::{Frame, Point2};
use forge_ops::{Profile, extrude};
use forge_step::{Limits, Options, export, import};

fn block() -> forge_topo::Body {
    let p = Profile {
        plane: Frame::WORLD,
        loops: vec![Profile::rectangle(Point2::new(0.0, 0.0), 20.0, 10.0, 0)],
    };
    extrude(&p, 5.0, 1).unwrap()
}

#[test]
fn a_colour_goes_out_and_comes_back() {
    let red = [0.8, 0.1, 0.05];
    let e = export(
        &block(),
        &Options {
            colour: Some(red),
            ..Options::default()
        },
    )
    .unwrap();
    for name in [
        "COLOUR_RGB(",
        "SURFACE_STYLE_USAGE(.BOTH.,",
        "STYLED_ITEM('color',",
        "MECHANICAL_DESIGN_GEOMETRIC_PRESENTATION_REPRESENTATION(",
    ] {
        assert!(e.text.contains(name), "no {name}");
    }
    let back = import(e.text.as_bytes(), &Limits::default()).unwrap();
    assert_eq!(back.solids.len(), 1);
    let c = back.solids[0].colour.expect("its colour");
    for k in 0..3 {
        assert!((c[k] - red[k]).abs() < 1e-9, "{c:?}");
    }
}

#[test]
fn no_colour_writes_none_and_reads_none() {
    let plain = export(&block(), &Options::default()).unwrap();
    assert!(!plain.text.contains("COLOUR_RGB") && !plain.text.contains("STYLED_ITEM"));
    let back = import(plain.text.as_bytes(), &Limits::default()).unwrap();
    assert_eq!(back.solids[0].colour, None);
}
