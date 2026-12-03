//! Replace Component in the app, headless: the occurrence's dialog lists the folder's other
//! parts, a choice shows what carries over (kept, remapped old → new, to pick), Replace stays off
//! with its reason until every reference has a name, then sends one `ReplaceOccurrence` and the
//! assembly builds from the new part. `FORGE_UI_SHOTS=DIR` keeps the pictures.

use forge_lang::error::Op;
use forge_render::gui::{Gui, Headless};
use forge_render::shell::asmreplace::ReplaceUi;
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
const STEM: &str = "sketch s(on: xy) {
  c = circle((0, 0), 4)
}
stem = extrude(s.c, 24)
";
const TWO: &str = "sketch s(on: xy) {
  c = circle((0, 0), 4)
  d = circle((20, 0), 6)
}
shank = extrude(s.c, 20)
head = extrude(s.d, 3)
";
const TOP: &str = "assembly

base = part(\"plate.fg\", ground: true)
peg = part(\"pin.fg\", at: pose(at: (0, 0, 40)))
j = fastened(peg.pin.start.center, base.plate.end.center, flip: true)
";

fn project(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("fg-replace-{}-{tag}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    for (f, t) in [
        ("plate.fg", PLATE),
        ("pin.fg", PIN),
        ("stem.fg", STEM),
        ("two.fg", TWO),
        ("top.fg", TOP),
    ] {
        std::fs::write(d.join(f), t).unwrap();
    }
    let f = d.join("top.fg");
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
    let a = h.gui.shell.fg.as_mut().unwrap().asm.as_mut().unwrap();
    a.replacing = Some(ReplaceUi::new("peg", "pin.fg", file.to_str().unwrap()));
    h.step();
    h.step();
    Some(h)
}

fn click(h: &mut Headless, place: &str) {
    assert!(h.click(place), "no {place}");
    h.step();
    h.step();
}

fn shot(h: &mut Headless, name: &str) {
    for _ in 0..3 {
        h.step();
    }
    if let Some(d) = std::env::var("FORGE_UI_SHOTS").ok().map(PathBuf::from) {
        std::fs::create_dir_all(&d).unwrap();
        if let Ok(png) = h.png() {
            std::fs::write(d.join(format!("native-{name}.png")), png).unwrap();
        }
    }
}

fn ui(h: &Headless) -> &ReplaceUi {
    h.gui
        .shell
        .fg
        .as_ref()
        .unwrap()
        .asm
        .as_ref()
        .unwrap()
        .replacing
        .as_ref()
        .unwrap()
}

#[test]
fn a_part_of_the_same_kind_is_remapped_and_replaced_in_one_op() {
    let Some(mut h) = open(&project("remap")) else {
        return;
    };
    // the folder's other parts: not the assembly, not the one it is now
    assert_eq!(ui(&h).files, ["plate.fg", "stem.fg", "two.fg"]);
    click(&mut h, "asm:replace:file:stem.fg");
    assert!(
        h.gui
            .shell
            .place("asm:replace:remapped:pin.start.center")
            .is_some()
    );
    shot(&mut h, "asm-replace-remapped");
    click(&mut h, "asm:replace:ok");
    let ops = h.gui.fg.as_ref().unwrap().ops.clone();
    assert_eq!(
        ops,
        [Op::ReplaceOccurrence {
            id: "peg".into(),
            file: "stem.fg".into(),
            remap: vec![("pin.start.center".into(), "stem.start.center".into())]
        }],
        "{}",
        h.gui.shell.status
    );
    settle(&mut h);
    let src = &h.gui.fg.as_ref().unwrap().src;
    assert!(src.contains("peg = part(\"stem.fg\""), "{src}");
    assert!(
        h.gui
            .shell
            .fg
            .as_ref()
            .unwrap()
            .asm
            .as_ref()
            .unwrap()
            .replacing
            .is_none()
    );
}

#[test]
fn a_reference_with_no_match_is_picked_before_replace() {
    let Some(mut h) = open(&project("pick")) else {
        return;
    };
    click(&mut h, "asm:replace:file:two.fg");
    assert_eq!(ui(&h).missing(), ["pin.start.center"]);
    assert!(ui(&h).op().is_none());
    // Replace stays where it is, off: a click sends nothing
    click(&mut h, "asm:replace:ok");
    assert!(h.gui.fg.as_ref().unwrap().ops.is_empty());
    shot(&mut h, "asm-replace-pick");
    click(&mut h, "asm:replace:pick:pin.start.center:shank.start.center");
    assert!(ui(&h).op().is_some());
    click(&mut h, "asm:replace:ok");
    let ops = h.gui.fg.as_ref().unwrap().ops.clone();
    assert_eq!(
        ops,
        [Op::ReplaceOccurrence {
            id: "peg".into(),
            file: "two.fg".into(),
            remap: vec![("pin.start.center".into(), "shank.start.center".into())]
        }]
    );
}
