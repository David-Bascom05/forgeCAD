//! The Explode window with saved views, headless: a document's view is offered beside the
//! automatic one and plays its steps (the parts' offsets are the steps'), a step is added from
//! the browser's occurrence, a direction and a distance (ReplaceFeature on the view, or a new
//! `exploded = explode(..)`), and Add Step stays off with its reason until both are chosen.
//! `FORGE_UI_SHOTS=DIR` keeps the picture.

use forge_lang::error::Op;
use forge_render::gui::{Gui, Headless};
use std::path::{Path, PathBuf};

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
peg = part(\"pin.fg\", at: pose(at: (0, 0, 5)), ground: true)
";

fn project(tag: &str, top: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("fg-explode-ui-{}-{tag}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    std::fs::write(d.join("plate.fg"), PLATE).unwrap();
    std::fs::write(d.join("pin.fg"), PIN).unwrap();
    let f = d.join("top.fg");
    std::fs::write(&f, top).unwrap();
    let _ = std::fs::remove_file(forge_lang::undo::log_path(&f));
    f
}

fn ready(g: &Gui) -> bool {
    g.view.is_some()
        && g.fg.as_ref().is_some_and(|s| s.done == s.seq)
        && g.shell.fg.as_ref().is_some_and(|p| p.asm.is_some())
}

fn settle(h: &mut Headless) {
    let t = std::time::Instant::now();
    while t.elapsed().as_secs_f64() < 30.0 {
        if h.until(ready) {
            break;
        }
    }
    assert!(ready(&h.gui), "never ready: {}", h.gui.shell.status);
    for _ in 0..3 {
        h.step();
    }
}

fn open(file: &Path) -> Option<Headless> {
    let mut h = match Headless::new((1400.0, 900.0), 1.0) {
        Ok(h) => h,
        Err(e) => {
            eprintln!("skipped: {e}");
            return None;
        }
    };
    h.step();
    h.gui.open(file.to_str().unwrap());
    settle(&mut h);
    h.gui.shell.fg_command(forge_render::shell::FgCmd::Explode);
    for _ in 0..3 {
        h.step();
    }
    Some(h)
}

fn click(h: &mut Headless, place: &str) {
    assert!(h.click(place), "no {place}");
    h.step();
    h.step();
}

fn asm(h: &mut Headless) -> &mut forge_render::shell::fgasm::AsmPanel {
    h.gui.shell.fg.as_mut().unwrap().asm.as_mut().unwrap()
}

#[test]
fn a_saved_view_is_played_and_a_step_added_to_it() {
    let top = format!("{TOP}service = explode(step(peg, along: Z, by: 40))\n");
    let Some(mut h) = open(&project("saved", &top)) else { return };
    assert_eq!(asm(&mut h).explode_views.len(), 1);
    click(&mut h, "asm:explode:view:service");
    assert_eq!(asm(&mut h).explode_view.as_deref(), Some("service"));
    // played to the end: the peg 40 up, the plate home
    let t = std::time::Instant::now();
    while t.elapsed().as_secs_f64() < 5.0 {
        h.step();
    }
    let v = h.gui.view.as_ref().unwrap();
    let offs: Vec<[f32; 3]> = (0..v.scene.placements.len()).map(|k| v.scene.offset_of(k)).collect();
    assert!(offs.contains(&[0.0, 0.0, 40.0]), "{offs:?}");
    assert!(offs.contains(&[0.0, 0.0, 0.0]), "{offs:?}");
    // Add Step: off until an occurrence is chosen and a distance typed
    asm(&mut h).explode_by.clear();
    click(&mut h, "asm:explode:addstep");
    assert!(h.gui.fg.as_ref().unwrap().ops.is_empty());
    asm(&mut h).selected = Some("peg".into());
    asm(&mut h).explode_by = "15".into();
    click(&mut h, "asm:explode:dir:-X");
    if let Some(d) = std::env::var("FORGE_UI_SHOTS").ok().map(PathBuf::from) {
        for _ in 0..3 {
            h.step();
        }
        std::fs::create_dir_all(&d).unwrap();
        if let Ok(png) = h.png() {
            std::fs::write(d.join("native-asm-explode-view.png"), png).unwrap();
        }
    }
    click(&mut h, "asm:explode:addstep");
    let ops = h.gui.fg.as_ref().unwrap().ops.clone();
    assert_eq!(
        ops,
        [Op::ReplaceFeature {
            id: "service".into(),
            text: "service = explode(step(peg, along: Z, by: 40), step(peg, along: -X, by: 15))".into()
        }],
        "{}",
        h.gui.shell.status
    );
    settle(&mut h);
    assert_eq!(asm(&mut h).explode_views[0].steps.len(), 2);
}

#[test]
fn a_first_step_makes_a_view() {
    let Some(mut h) = open(&project("first", TOP)) else { return };
    assert!(asm(&mut h).explode_views.is_empty());
    asm(&mut h).selected = Some("peg".into());
    asm(&mut h).explode_by = "30".into();
    click(&mut h, "asm:explode:dir:+Y");
    click(&mut h, "asm:explode:addstep");
    let ops = h.gui.fg.as_ref().unwrap().ops.clone();
    assert_eq!(
        ops,
        [Op::AddFeature {
            before: None,
            text: "exploded = explode(step(peg, along: Y, by: 30))".into()
        }]
    );
    settle(&mut h);
    assert_eq!(asm(&mut h).explode_view.as_deref(), Some("exploded"));
}
