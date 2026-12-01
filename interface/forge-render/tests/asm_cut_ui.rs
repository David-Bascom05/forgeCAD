//! Assemble > Cut, headless: the dialog lists the assembly's occurrences; OK stays off with its
//! reason until a tool and something to cut are chosen, then writes `cut1 = cut(TOOL, through:
//! [..])`, and the assembly builds with the cut. `FORGE_UI_SHOTS=DIR` keeps the picture.

use forge_lang::error::Op;
use forge_render::gui::{Gui, Headless};
use std::path::PathBuf;

const PLATE: &str = "sketch s(on: xy) {
  r = rect(corner: (-20, -20), size: (40, 40))
}
plate = extrude(s, 5)
";
const BAR: &str = "sketch s(on: xy) {
  r = rect(corner: (-5, -5), size: (10, 10))
}
bar = extrude(s, 30)
";
const TOP: &str = "assembly

a = part(\"plate.fg\", ground: true)
cutter = part(\"bar.fg\", at: pose(at: (0, 0, -10)), ground: true, reference: true)
";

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

fn click(h: &mut Headless, place: &str) {
    assert!(h.click(place), "no {place}");
    h.step();
    h.step();
}

#[test]
fn a_cut_is_chosen_and_written() {
    let Ok(mut h) = Headless::new((1400.0, 900.0), 1.0) else {
        eprintln!("no GPU adapter: skipped");
        return;
    };
    let d = std::env::temp_dir().join(format!("fg-asm-cut-{}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    std::fs::write(d.join("plate.fg"), PLATE).unwrap();
    std::fs::write(d.join("bar.fg"), BAR).unwrap();
    let f = d.join("top.fg");
    std::fs::write(&f, TOP).unwrap();
    let _ = std::fs::remove_file(forge_lang::undo::log_path(&f));
    h.step();
    h.gui.open(f.to_str().unwrap());
    settle(&mut h);
    h.gui.shell.fg_command(forge_render::shell::FgCmd::AsmCut);
    h.step();
    h.step();
    // off until both are chosen: a click sends nothing
    click(&mut h, "asm:cut:ok");
    assert!(h.gui.fg.as_ref().unwrap().ops.is_empty());
    click(&mut h, "asm:cut:tool:cutter");
    click(&mut h, "asm:cut:through:a");
    if let Some(dir) = std::env::var("FORGE_UI_SHOTS").ok().map(PathBuf::from) {
        for _ in 0..3 {
            h.step();
        }
        std::fs::create_dir_all(&dir).unwrap();
        if let Ok(png) = h.png() {
            std::fs::write(dir.join("native-asm-cut.png"), png).unwrap();
        }
    }
    click(&mut h, "asm:cut:ok");
    assert_eq!(
        h.gui.fg.as_ref().unwrap().ops,
        [Op::AddFeature {
            before: None,
            text: "cut1 = cut(cutter, through: [a])".into()
        }],
        "{}",
        h.gui.shell.status
    );
    settle(&mut h);
    assert!(
        h.gui
            .fg
            .as_ref()
            .unwrap()
            .src
            .contains("cut1 = cut(cutter, through: [a])")
    );
    assert!(
        h.gui
            .shell
            .fg
            .as_ref()
            .unwrap()
            .asm
            .as_ref()
            .unwrap()
            .cut_form
            .is_none()
    );
}
