//! `import("f.dxf", layer: ..)` in a sketch: a DXF's curves laid on the sketch, fixed, in mm
//! whatever the file's units; chosen by layer; a profile to extrude like any other. A layer it
//! hasn't is refused naming the ones it has; outside a sketch, `import` is the solid import as
//! before.

use forge_lang::{Options, Run};
use std::path::{Path, PathBuf};

/// A 40 x 20 plate outline (a closed polyline, layer CUT), an 8 mm hole (layer HOLE) and a note.
fn dxf(units: i32, s: f64) -> String {
    let v = |x: f64| format!("{}", x / s);
    format!(
        "0\nSECTION\n2\nHEADER\n9\n$INSUNITS\n70\n{units}\n0\nENDSEC\n0\nSECTION\n2\nENTITIES\n\
0\nLWPOLYLINE\n8\nCUT\n90\n4\n70\n1\n10\n0\n20\n0\n10\n{w}\n20\n0\n10\n{w}\n20\n{h}\n10\n0\n20\n{h}\n\
0\nCIRCLE\n8\nHOLE\n10\n{cx}\n20\n{cy}\n40\n{r}\n\
0\nTEXT\n8\nNOTES\n1\nPLATE\n0\nENDSEC\n0\nEOF\n",
        w = v(40.0),
        h = v(20.0),
        cx = v(20.0),
        cy = v(10.0),
        r = v(4.0)
    )
}

fn project(tag: &str, units: i32, s: f64) -> PathBuf {
    let d = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("dxf-{tag}"));
    let _ = std::fs::create_dir_all(&d);
    std::fs::write(d.join("plate.dxf"), dxf(units, s)).unwrap();
    d
}

fn run_in(d: &Path, src: &str) -> Run {
    let opts = Options {
        dir: Some(d.to_path_buf()),
        ..Options::default()
    };
    forge_lang::run(src, opts, Default::default()).0
}

const PART: &str = "sketch s(on: xy) {
  outline = import(\"plate.dxf\", layer: \"CUT\")
  bore = import(\"plate.dxf\", layer: \"HOLE\")
}
plate = extrude(s, 5)
";

fn volume(r: &Run) -> f64 {
    r.measure.as_ref().expect("measured").volume
}

#[test]
fn a_dxf_outline_and_hole_make_the_plate() {
    let want = 40.0 * 20.0 * 5.0 - std::f64::consts::PI * 16.0 * 5.0;
    for (tag, units, s) in [("mm", 4, 1.0), ("in", 1, 25.4)] {
        let r = run_in(&project(tag, units, s), PART);
        assert!(
            r.ok(),
            "{tag}: {:?}",
            r.errors.iter().map(|e| e.text()).collect::<Vec<_>>()
        );
        assert!((volume(&r) - want).abs() < 1e-3, "{tag}: {}", volume(&r));
    }
}

#[test]
fn a_layer_it_hasnt_is_refused_with_the_ones_it_has() {
    let d = project("bad", 4, 1.0);
    let r = run_in(
        &d,
        "sketch s(on: xy) {\n  o = import(\"plate.dxf\", layer: \"FOLD\")\n}\n",
    );
    let e = r.errors.first().expect("refused");
    assert!(
        e.text().contains("nothing on layer FOLD") && e.text().contains("CUT, HOLE"),
        "{}",
        e.text()
    );
    // all layers: the outline's four lines and the circle
    let r = run_in(
        &d,
        "sketch s(on: xy) {\n  all = import(\"plate.dxf\")\n}\nplate = extrude(s, 5)\n",
    );
    assert!(
        r.ok(),
        "{:?}",
        r.errors.iter().map(|e| e.text()).collect::<Vec<_>>()
    );
    // outside a sketch, a DXF is no solid to import
    let r = run_in(&d, "p = import(\"plate.dxf\")\n");
    assert_eq!(r.errors.first().map(|e| e.kind()), Some("File"));
}
