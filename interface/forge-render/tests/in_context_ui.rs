//! Manage > In Context, headless: in a part an assembly places, the dialog lists that assembly;
//! Add writes `ctx1 = in_context(..)` with the frame worked out now (off with its reason until
//! a reference is typed); when the assembly moves, Update in Context sets the frame again in one
//! undo step. `FORGE_UI_SHOTS=DIR` keeps the picture.

use forge_lang::error::Op;
use forge_render::gui::{Gui, Headless};
use std::path::PathBuf;

const PLATE: &str = "sketch s(on: xy) {
  r = rect(corner: (-20, -20), size: (40, 40))
}
plate = extrude(s, 5)
";
const PIN: &str = "sketch s(on: xy) {
  c = circle((0, 0), 4)
}
pin = extrude(s.c, 20)
";
const TOP: &str = "assembly

base = part(\"plate.fg\", ground: true)
peg = part(\"pin.fg\", at: pose(at: (10, 0, 40)), ground: true)
";

fn built(g: &Gui) -> bool {
    g.view.is_some() && g.fg.as_ref().is_some_and(|s| s.done == s.seq)
}

fn click(h: &mut Headless, place: &str) {
    assert!(h.click(place), "no {place}");
    h.step();
    h.step();
}

#[test]
fn a_plane_is_taken_from_the_assembly_and_brought_up_to_date() {
    let Ok(mut h) = Headless::new((1400.0, 900.0), 1.0) else {
        eprintln!("no GPU adapter: skipped");
        return;
    };
    let d = std::env::temp_dir().join(format!("fg-in-context-{}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    std::fs::write(d.join("plate.fg"), PLATE).unwrap();
    std::fs::write(d.join("top.fg"), TOP).unwrap();
    let f = d.join("pin.fg");
    std::fs::write(&f, PIN).unwrap();
    let _ = std::fs::remove_file(forge_lang::undo::log_path(&f));
    h.step();
    h.gui.open(f.to_str().unwrap());
    assert!(h.until(built), "{}", h.gui.shell.status);
    h.gui.shell.fg_command(forge_render::shell::FgCmd::InContext);
    h.step();
    h.step();
    let ui = h
        .gui
        .shell
        .fg
        .as_ref()
        .unwrap()
        .in_context
        .clone()
        .expect("the dialog");
    assert_eq!(ui.assemblies, ["top.fg"]);
    assert_eq!(ui.asm.as_deref(), Some("top.fg"));
    // Add: off until a reference is typed
    click(&mut h, "fg:incontext:add");
    assert!(h.gui.fg.as_ref().unwrap().ops.is_empty());
    h.gui
        .shell
        .fg
        .as_mut()
        .unwrap()
        .in_context
        .as_mut()
        .unwrap()
        .reference = "base.plate.end".into();
    h.step();
    click(&mut h, "fg:incontext:add");
    let ops = h.gui.fg.as_ref().unwrap().ops.clone();
    let [Op::AddFeature { before: None, text }] = ops.as_slice() else {
        panic!("{ops:?} {}", h.gui.shell.status)
    };
    assert!(
        text.starts_with("ctx1 = in_context(\"top.fg\", \"base.plate.end\", at: (-10, 0, -35)"),
        "{text}"
    );
    assert!(h.until(built));
    for _ in 0..3 {
        h.step();
    }
    assert!(h.gui.shell.place("fg:incontext:row:ctx1").is_some());
    if let Some(dir) = std::env::var("FORGE_UI_SHOTS").ok().map(PathBuf::from) {
        std::fs::create_dir_all(&dir).unwrap();
        if let Ok(png) = h.png() {
            std::fs::write(dir.join("native-in-context.png"), png).unwrap();
        }
    }
    // the peg moved up 10 in the assembly: Update in Context
    std::fs::write(d.join("top.fg"), TOP.replace("(10, 0, 40)", "(10, 0, 50)")).unwrap();
    click(&mut h, "fg:incontext:update");
    assert!(h.until(built));
    let src = &h.gui.fg.as_ref().unwrap().src;
    assert!(src.contains("at: (-10, 0, -45)"), "{src}");
}
