//! Place Views > Flat Pattern in a drawing: on a sheet metal model's drawing the tool places a
//! `flat_view` where the sheet is clicked; on a drawing of a part that isn't sheet metal it is
//! off (its tooltip says why) and a click on it does nothing. `FORGE_UI_SHOTS=DIR` keeps the
//! picture.

use forge_render::gui::Headless;
use std::path::PathBuf;

const CHANNEL: &str = "shared t = 2
shared W = 30
shared L = 120
shared H = 25
sketch plan(on: xy) {
  outline = rect(corner: (0, 0), size: (W, L))
}
base = sheet(plan, t: t, r: t)
right = flange(base.edge(plan.outline[1]), height: H)
left = flange(base.edge(plan.outline[3]), height: H)
";

const PLATE: &str = "sketch plan(on: xy) {
  outline = rect(corner: (0, 0), size: (60, 30))
}
base = extrude(plan, 6)
";

fn drawing(part: &str) -> String {
    format!(
        "drawing\nm = part(\"{part}\")\ns1 = sheet(\"A3\", standard: \"ASME\", title: \"T\")\nfront = base_view(m, sheet: s1, dir: \"front\", scale: 1, at: (100, 100))\n"
    )
}

fn open(tag: &str, part: &str, text: &str) -> Option<(Headless, PathBuf)> {
    let Ok(mut h) = Headless::new((1400.0, 900.0), 1.0) else {
        eprintln!("no GPU adapter: skipped");
        return None;
    };
    let dir = std::env::temp_dir().join(format!("forge-drawing-flat-{}-{tag}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join(part), text).unwrap();
    let file = dir.join("d.fg");
    std::fs::write(&file, drawing(part)).unwrap();
    h.gui.open(file.to_str().unwrap());
    assert!(
        h.until(|g| g.shell.drawing.as_ref().is_some_and(|d| d.made.is_some() && !d.busy)),
        "the sheet never made: {}",
        h.gui.shell.status
    );
    for _ in 0..3 {
        h.step();
    }
    Some((h, file))
}

#[test]
fn a_sheet_metal_models_flat_pattern_is_placed_by_a_click() {
    let Some((mut h, file)) = open("on", "channel.fg", CHANNEL) else { return };
    let env = h.gui.shell.drawing.as_ref().unwrap();
    assert_eq!(env.sheet_model().as_deref(), Some("m"));
    assert!(h.click("tool:Flat Pattern"), "no Flat Pattern tool");
    h.step();
    assert_eq!(
        h.gui.shell.drawing.as_ref().unwrap().tool,
        Some(forge_render::shell::drawing::DwgCmd::FlatView)
    );
    // the sheet's right half, clear of the front view
    h.move_to(1050.0, 500.0);
    h.step();
    h.click_at(1050.0, 500.0);
    for _ in 0..5 {
        h.step();
    }
    assert!(
        h.until(|g| g.shell.drawing.as_ref().is_some_and(|d| d.made.is_some() && !d.busy)),
        "{}",
        h.gui.shell.status
    );
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(text.contains("flat1 = flat_view(m, sheet: s1, at: ("), "{text}");
    if let Some(d) = std::env::var("FORGE_UI_SHOTS").ok().map(PathBuf::from) {
        for _ in 0..3 {
            h.step();
        }
        std::fs::create_dir_all(&d).unwrap();
        if let Ok(png) = h.png() {
            std::fs::write(d.join("native-drawing-flat-pattern.png"), png).unwrap();
        }
    }
}

#[test]
fn a_part_that_isnt_sheet_metal_has_the_tool_off() {
    let Some((mut h, _)) = open("off", "plate.fg", PLATE) else { return };
    assert!(h.gui.shell.drawing.as_ref().unwrap().sheet_model().is_none());
    // drawn, but off: a click picks no tool
    let _ = h.click("tool:Flat Pattern");
    h.step();
    assert_eq!(h.gui.shell.drawing.as_ref().unwrap().tool, None);
}
