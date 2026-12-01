//! Open a STEP file in the app, headless: a part beside it that imports it is written
//! (`block.fg`, `body = import("block.step")`, as `forgecad import` writes) and opened, built.
//! Opened again, the same part comes back; a `block.fg` that is some other part is never written
//! over, the new one taking `block_2.fg`.

use forge_render::gui::{Gui, Headless};

const PLATE: &str = "sketch s(on: xy) {
  r = rect(corner: (0, 0), size: (60, 30))
}
plate = extrude(s, 6)
";

fn built(g: &Gui) -> bool {
    g.view.is_some() && g.fg.as_ref().is_some_and(|s| s.done == s.seq)
}

/// A STEP file of the plate, written as forgecad writes one.
fn step_of_plate() -> String {
    let (run, _) = forge_lang::run(PLATE, forge_lang::Options::default(), Default::default());
    forge_lang::export::step(&run, "block").unwrap().remove(0).text
}

/// `FORGE_UI_SHOTS=DIR` keeps the picture.
fn shot(h: &mut Headless, name: &str) {
    if let Some(d) = std::env::var("FORGE_UI_SHOTS").ok().map(std::path::PathBuf::from) {
        std::fs::create_dir_all(&d).unwrap();
        if let Ok(png) = h.png() {
            std::fs::write(d.join(format!("native-{name}.png")), png).unwrap();
        }
    }
}

fn active(h: &Headless) -> String {
    h.gui.documents()[h.gui.active_document()]
        .path
        .clone()
        .unwrap_or_default()
}

#[test]
fn a_step_file_opens_as_a_part_that_imports_it() {
    let Ok(mut h) = Headless::new((1200.0, 800.0), 1.0) else {
        eprintln!("no GPU adapter: skipped");
        return;
    };
    let d = std::env::temp_dir().join(format!("fg-open-step-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    let step = d.join("block.step");
    std::fs::write(&step, step_of_plate()).unwrap();
    h.step();
    h.gui.open(step.to_str().unwrap());
    assert!(h.until(built), "{}", h.gui.shell.status);
    let part = d.join("block.fg");
    assert_eq!(std::path::Path::new(&active(&h)), part);
    let text = std::fs::read_to_string(&part).unwrap();
    assert!(text.contains("body = import(\"block.step\")"), "{text}");
    // it built, valid: the plate's 10.8 cm³
    for _ in 0..3 {
        h.step();
    }
    let said = h.gui.shell.fg.as_ref().unwrap().summary.clone();
    assert!(said.starts_with("valid") && said.contains("10.8"), "{said}");
    assert!(
        h.gui
            .shell
            .status
            .starts_with("Opened block.step as block.fg, a new part that imports it"),
        "{}",
        h.gui.shell.status
    );
    shot(&mut h, "open-step");
    // again: the same part, nothing new written
    h.gui.open(step.to_str().unwrap());
    h.step();
    assert!(!d.join("block_2.fg").exists());
    // a block.fg that is some other part: kept, the new one beside it
    let other = d.join("other");
    std::fs::create_dir_all(&other).unwrap();
    std::fs::write(other.join("block.fg"), PLATE).unwrap();
    std::fs::write(other.join("block.step"), step_of_plate()).unwrap();
    h.gui.open(other.join("block.step").to_str().unwrap());
    assert!(h.until(built));
    assert_eq!(std::fs::read_to_string(other.join("block.fg")).unwrap(), PLATE);
    assert!(
        std::fs::read_to_string(other.join("block_2.fg"))
            .unwrap()
            .contains("import(\"block.step\")")
    );
    // a closed mesh opens the same way, a faceted solid: the plate as ForgeCAD writes its STL
    let (run, _) = forge_lang::run(PLATE, forge_lang::Options::default(), Default::default());
    let stl = forge_lang::meshfile::export(
        &run,
        "plate",
        None,
        &forge_lang::meshfile::Options::new(forge_lang::meshfile::Format::Stl),
    )
    .unwrap();
    std::fs::write(d.join("plate.stl"), &stl.bytes).unwrap();
    h.gui.open(d.join("plate.stl").to_str().unwrap());
    assert!(h.until(built), "{}", h.gui.shell.status);
    for _ in 0..3 {
        h.step();
    }
    let said = h.gui.shell.fg.as_ref().unwrap().summary.clone();
    assert!(said.starts_with("valid") && said.contains("10.8"), "{said}");
}
