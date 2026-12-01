//! 3D Model › Import DXF, headless: the dialog lists the DXF beside the part and its layers with
//! how many curves each, and says its units; OK is off with its reason for a bad depth; choosing
//! a layer and a depth writes the sketch (`import("plate.dxf", layer: "CUT")`) and its extrude,
//! the depth a param, as one edit that builds. `FORGE_UI_SHOTS=DIR` keeps the picture.

use forge_render::gui::{Gui, Headless};
use std::path::PathBuf;

const PART: &str = "sketch s(on: xy) {
  c = circle((100, 0), 5)
}
peg = extrude(s.c, 10)
";

/// A 40 x 20 outline on layer CUT (a closed polyline), in inches, and a note.
fn dxf() -> String {
    let v = |x: f64| format!("{}", x / 25.4);
    format!(
        "0\nSECTION\n2\nHEADER\n9\n$INSUNITS\n70\n1\n0\nENDSEC\n0\nSECTION\n2\nENTITIES\n\
0\nLWPOLYLINE\n8\nCUT\n90\n4\n70\n1\n10\n0\n20\n0\n10\n{w}\n20\n0\n10\n{w}\n20\n{h}\n10\n0\n20\n{h}\n\
0\nTEXT\n8\nNOTES\n1\nPLATE\n0\nENDSEC\n0\nEOF\n",
        w = v(40.0),
        h = v(20.0)
    )
}

fn built(g: &Gui) -> bool {
    g.view.is_some() && g.fg.as_ref().is_some_and(|s| s.done == s.seq)
}

fn click(h: &mut Headless, place: &str) {
    assert!(h.click(place), "no {place}");
    h.step();
    h.step();
}

#[test]
fn a_dxf_is_laid_as_a_sketch_and_extruded() {
    let Ok(mut h) = Headless::new((1400.0, 900.0), 1.0) else {
        eprintln!("no GPU adapter: skipped");
        return;
    };
    let d = std::env::temp_dir().join(format!("fg-dxf-ui-{}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    std::fs::write(d.join("plate.dxf"), dxf()).unwrap();
    let f = d.join("peg.fg");
    std::fs::write(&f, PART).unwrap();
    let _ = std::fs::remove_file(forge_lang::undo::log_path(&f));
    h.step();
    h.gui.open(f.to_str().unwrap());
    assert!(h.until(built), "{}", h.gui.shell.status);
    click(&mut h, "tab:3D Model");
    click(&mut h, "tool:Import DXF");
    h.step();
    let ui = h.gui.shell.fg.as_ref().unwrap().dxf.clone().expect("the dialog");
    assert_eq!(ui.files, ["plate.dxf"]);
    assert_eq!(ui.layers, [("CUT".to_string(), 4)]);
    assert_eq!(ui.units, "inches, scaled to mm");
    assert_eq!(ui.skipped, "1 text");
    click(&mut h, "fg:dxf:layer:CUT");
    // a depth that isn't one: OK off, with why
    h.gui.shell.fg.as_mut().unwrap().dxf.as_mut().unwrap().depth = "-3".into();
    h.step();
    h.step();
    assert!(h.gui.shell.place("fg:dxf:why").is_some());
    click(&mut h, "fg:dxf:ok");
    assert!(
        h.gui.shell.fg.as_ref().unwrap().dxf.is_some(),
        "a bad depth sent nothing"
    );
    h.gui.shell.fg.as_mut().unwrap().dxf.as_mut().unwrap().depth = "5".into();
    h.step();
    h.step();
    if let Some(dir) = std::env::var("FORGE_UI_SHOTS").ok().map(PathBuf::from) {
        std::fs::create_dir_all(&dir).unwrap();
        if let Ok(png) = h.png() {
            std::fs::write(dir.join("native-import-dxf.png"), png).unwrap();
        }
    }
    click(&mut h, "fg:dxf:ok");
    for _ in 0..4 {
        h.step();
    }
    assert!(h.until(built));
    let src = h.gui.fg.as_ref().unwrap().src.clone();
    assert!(
        src.contains("sketch dxf1(on: xy) {\n  all = import(\"plate.dxf\", layer: \"CUT\")\n}"),
        "{src}\n{}",
        h.gui.shell.status
    );
    assert!(src.contains("dxf1_body = extrude(dxf1, d)"), "{src}");
    assert!(src.contains("param dxf1_body.d = 5"), "{src}");
    for _ in 0..3 {
        h.step();
    }
    let errors: Vec<String> = h
        .gui
        .shell
        .fg
        .as_ref()
        .unwrap()
        .issues
        .iter()
        .filter(|i| i.severity == forge_render::shell::fg::Severity::Error)
        .map(|i| i.text.clone())
        .collect();
    assert!(errors.is_empty(), "{errors:?}");
}
