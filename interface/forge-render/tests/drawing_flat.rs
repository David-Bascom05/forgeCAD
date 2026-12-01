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
base = sheet(plan, t: t, r: t, bend: kfactor(ratio(0.4)))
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
        "drawing\nm = part(\"{part}\")\ns1 = sheet(\"A3\", standard: \"ASME\", title: \"Channel\")\nfront = base_view(m, sheet: s1, dir: \"front\", scale: 1, at: (100, 100))\n"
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
        h.until(|g| g
            .shell
            .drawing
            .as_ref()
            .is_some_and(|d| d.made.is_some() && !d.busy)),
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
    let Some((mut h, file)) = open("on", "channel.fg", CHANNEL) else {
        return;
    };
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
        h.until(|g| g
            .shell
            .drawing
            .as_ref()
            .is_some_and(|d| d.made.is_some() && !d.busy)),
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
    let Some((mut h, _)) = open("off", "plate.fg", PLATE) else {
        return;
    };
    assert!(h.gui.shell.drawing.as_ref().unwrap().sheet_model().is_none());
    // drawn, but off: a click picks no tool
    let _ = h.click("tool:Flat Pattern");
    h.step();
    assert_eq!(h.gui.shell.drawing.as_ref().unwrap().tool, None);
}

/// Where a view's middle is on the screen.
fn view_middle(h: &Headless, view: &str) -> (f32, f32) {
    let env = h.gui.shell.drawing.as_ref().unwrap();
    let v = env.made.as_ref().unwrap().view(view).unwrap();
    let m = forge_math::Point2::new((v.lo.x + v.hi.x) / 2.0, (v.lo.y + v.hi.y) / 2.0);
    let p = env.to_screen(m);
    (p.x, p.y)
}

fn settled(h: &mut Headless) {
    assert!(
        h.until(|g| g
            .shell
            .drawing
            .as_ref()
            .is_some_and(|d| d.made.is_some() && !d.busy)),
        "{}",
        h.gui.shell.status
    );
    for _ in 0..3 {
        h.step();
    }
}

#[test]
fn the_tables_are_placed_from_the_ribbon() {
    let Some((mut h, file)) = open("tables", "channel.fg", CHANNEL) else {
        return;
    };
    // Annotate > Table: Hole Table on the front view (the channel has none: an empty table)
    h.gui.shell.tab = 1;
    h.step();
    h.step();
    assert!(h.click("tool:Hole Table"), "no Hole Table tool");
    h.step();
    let (x, y) = view_middle(&h, "front");
    h.move_to(x, y);
    h.step();
    h.click_at(x, y);
    settled(&mut h);
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(text.contains("holes1 = hole_table(front)"), "{text}");
    // Bend Table: a view that isn't a flat pattern is refused with its reason
    assert!(h.click("tool:Bend Table"));
    h.step();
    let (x, y) = view_middle(&h, "front");
    h.click_at(x, y);
    for _ in 0..3 {
        h.step();
    }
    assert!(
        h.gui
            .shell
            .drawing
            .as_ref()
            .unwrap()
            .message
            .contains("not a flat pattern view"),
        "{}",
        h.gui.shell.drawing.as_ref().unwrap().message
    );
    // Revision Table: a click places it, its rows the model's releases
    assert!(h.click("tool:Revision Table"));
    h.step();
    h.move_to(1100.0, 300.0);
    h.step();
    h.click_at(1100.0, 300.0);
    settled(&mut h);
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(
        text.contains("revs1 = rev_table(from: \"history\", sheet: s1, at: ("),
        "{text}"
    );
}

#[test]
fn export_pdf_and_print_hand_the_host_the_sheets() {
    let Some((mut h, _)) = open("pdf", "plate.fg", PLATE) else {
        return;
    };
    h.gui.shell.tab = 3;
    h.step();
    h.step();
    assert!(h.click("tool:Export PDF"), "no Export PDF");
    h.step();
    let o = h.gui.shell.offer.take().expect("a PDF offered");
    assert_eq!(o.name, "d.pdf");
    assert!(!o.print);
    assert_eq!(&o.bytes[..5], b"%PDF-");
    assert!(h.click("tool:Print"), "no Print");
    h.step();
    let o = h.gui.shell.offer.take().expect("a PDF to print");
    assert!(o.print);
}

#[test]
fn the_title_block_is_made_the_drawings_own() {
    let Some((mut h, file)) = open("title", "plate.fg", PLATE) else {
        return;
    };
    assert!(h.click("tool:Title Block"), "no Title Block tool");
    settled(&mut h);
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(
        text.contains("tb1 = title_block([(0, 24, 135, 12, \"TITLE\""),
        "{text}"
    );
    assert!(text.contains("title_block: \"tb1\""), "{text}");
    let env = h.gui.shell.drawing.as_ref().unwrap();
    let d = env.made.as_ref().unwrap();
    assert!(d.errors.is_empty(), "{:?}", d.errors);
    assert!(d.pages[0].texts.iter().any(|t| t.text == "PART NUMBER"));
    if let Some(dir) = std::env::var("FORGE_UI_SHOTS").ok().map(PathBuf::from) {
        std::fs::create_dir_all(&dir).unwrap();
        if let Ok(png) = h.png() {
            std::fs::write(dir.join("native-drawing-title-block.png"), png).unwrap();
        }
    }
    // a second click: it has one, said so
    assert!(h.click("tool:Title Block"));
    h.step();
    assert!(
        h.gui
            .shell
            .drawing
            .as_ref()
            .unwrap()
            .message
            .contains("has a title block of its own")
    );
}
