//! The sketcher's gap tools in the app, driven as a person would, headless, on a Forge part:
//! geometry dragged with the solver (live, then written back as minimal edits at Finish Sketch),
//! chosen geometry flipped to construction, and Trim on a circle and a rectangle's side. Each
//! writes Forge; `FORGE_UI_SHOTS=DIR` keeps the pictures the UX review reads.

use forge_render::gui::{Gui, Headless};
use forge_render::shell::Action;
use forge_render::shell::sketching::SkTool;
use forge_render::shell::sketching::rows::Row;

/// A plate, and on its top a free line, a circle and a square.
const PART: &str = "sketch plan(on: xy) {
  outline = rect(corner: (-30, -30), size: (60, 60))
}
base = extrude(plan, 20)
sketch top(on: base.end) {
  l1 = line((-20, -20), (0, -20))
  c = circle((10, 10), 6)
  sq = rect(corner: (-20, 0), size: (10, 10))
  knife = line((-15, -5), (-15, 15))
}
";

fn ready(g: &Gui) -> bool {
    g.fg_anchors.is_some()
        && g.view.is_some()
        && g.fg
            .as_ref()
            .is_some_and(|s| s.done == s.seq && s.whole >= s.changed)
}

fn shots() -> Option<std::path::PathBuf> {
    let d = std::path::PathBuf::from(std::env::var("FORGE_UI_SHOTS").ok()?);
    std::fs::create_dir_all(&d).unwrap();
    Some(d)
}

fn shot(h: &mut Headless, name: &str) {
    for _ in 0..3 {
        h.step();
    }
    if let Some(d) = shots()
        && let Ok(png) = h.png()
    {
        std::fs::write(d.join(format!("native-{name}.png")), png).unwrap();
    }
}

fn open(tag: &str) -> Option<Headless> {
    let dir = std::env::temp_dir().join(format!("fg-sketch-gaps-{}-{tag}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("p.fg");
    std::fs::write(&file, PART).unwrap();
    let _ = std::fs::remove_file(forge_lang::undo::log_path(&file));
    let mut h = match Headless::new((1400.0, 860.0), 1.0) {
        Ok(h) => h,
        Err(e) => {
            eprintln!("skipped: {e}");
            return None;
        }
    };
    h.step();
    h.gui.open(file.to_str().unwrap());
    assert!(h.until(ready), "never ready: {}", h.gui.shell.status);
    h.gui
        .shell
        .fg
        .as_mut()
        .unwrap()
        .out
        .push(forge_render::shell::fg::FgAct::EditSketch("top".into()));
    for _ in 0..40 {
        h.step();
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert!(h.gui.shell.sketch.is_some(), "{}", h.gui.shell.status);
    Some(h)
}

/// Where a point of the sketch's plane (the plate's top, z = 20) is on the screen.
fn screen(h: &Headless, x: f64, y: f64) -> egui::Pos2 {
    let (cam, size) = h.gui.shell.camera.unwrap();
    let on = cam.pixel_of([x as f32, y as f32, 20.0], size.0, size.1).unwrap();
    h.gui.shell.view_rect.min + egui::vec2(on.0, on.1)
}

fn steps(h: &mut Headless, n: usize) {
    for _ in 0..n {
        h.step();
    }
}

fn rows(h: &Headless) -> Vec<Row> {
    h.gui.shell.sketch.as_ref().unwrap().rows.clone()
}

fn finish(h: &mut Headless) -> String {
    h.gui.shell.out.push(Action::FinishSketch);
    h.step();
    assert!(
        h.gui.shell.sketch.is_none(),
        "{:?}",
        h.gui.shell.fg.as_ref().unwrap().refused
    );
    assert!(h.until(ready), "{}", h.gui.shell.status);
    h.gui.fg.as_ref().unwrap().src.clone()
}

#[test]
fn a_line_end_dragged_follows_live_and_finish_writes_only_its_numbers() {
    let Some(mut h) = open("drag") else { return };
    let camera = h.gui.view.as_ref().unwrap().nav.camera;
    let from = screen(&h, 0.0, -20.0);
    let to = screen(&h, 5.0, -25.0);
    h.move_to(from.x, from.y);
    steps(&mut h, 2);
    h.button(true);
    steps(&mut h, 2);
    let mid = from + (to - from) * 0.5;
    h.move_to(mid.x, mid.y);
    steps(&mut h, 2);
    h.move_to(to.x, to.y);
    steps(&mut h, 3);
    // drawn where it's dragged, said in the status line, the view not orbiting nor windowing
    let m = h.gui.shell.sketch.as_ref().unwrap();
    assert!(m.drag.is_some());
    let words = m.drag_words().unwrap();
    assert!(words.starts_with("Dragging l1.b"), "{words}");
    assert!(words.contains("degrees of freedom"), "{words}");
    assert_eq!(
        h.gui.view.as_ref().unwrap().nav.camera,
        camera,
        "the view held still"
    );
    assert!(h.gui.view.as_ref().unwrap().nav.window_box().is_none());
    shot(&mut h, "sketch-drag-live");
    h.button(false);
    steps(&mut h, 3);
    let Row::Line(_, b) = &rows(&h)[0] else {
        panic!("{:?}", rows(&h))
    };
    let b = format!("{b:?}");
    assert!(b.contains('5') && b.contains("-25"), "{b}");
    let src = finish(&mut h);
    assert!(src.contains("  l1 = line((-20, -20), (5, -25))\n"), "{src}");
    // everything else as it was, to the byte
    let rest = |s: &str| s.replace("(5, -25)", "(0, -20)");
    assert_eq!(rest(&src), PART, "{src}");
}

#[test]
fn chosen_geometry_flips_to_construction_and_back() {
    let Some(mut h) = open("cons") else { return };
    let rim = screen(&h, 16.0, 10.0);
    h.click_at(rim.x, rim.y);
    steps(&mut h, 2);
    assert_eq!(h.gui.shell.sketch.as_ref().unwrap().more.sel, ["c1"]);
    h.gui.shell.out.push(Action::SketchTool(SkTool::Construction));
    steps(&mut h, 3);
    assert!(
        rows(&h)
            .iter()
            .any(|r| r.is_cons() && matches!(r.plain(), Row::Circle(..))),
        "{:?}",
        rows(&h)
    );
    // let go of it, to see it drawn as construction
    h.key(egui::Key::Escape);
    steps(&mut h, 2);
    assert!(h.gui.shell.sketch.as_ref().unwrap().more.sel.is_empty());
    assert!(
        h.gui.shell.sketch.is_some(),
        "Esc lets go of the choice, the sketch stays open"
    );
    shot(&mut h, "sketch-construction-circle");
    let src = finish(&mut h);
    assert!(
        src.contains("  c = circle((10, 10), 6, construction: true)\n"),
        "{src}"
    );
    let run = forge_lang::run(&src, Default::default(), Default::default()).0;
    assert!(run.errors.is_empty(), "{src}");
}

#[test]
fn trim_cuts_a_rectangles_side_and_ctrl_z_takes_it_back_whole() {
    let Some(mut h) = open("trim") else { return };
    let before = rows(&h);
    h.gui.shell.out.push(Action::SketchTool(SkTool::Trim));
    steps(&mut h, 2);
    // the square's bottom, left of the line crossing it
    let at = screen(&h, -18.0, 0.0);
    h.click_at(at.x, at.y);
    steps(&mut h, 3);
    let m = h.gui.shell.sketch.as_ref().unwrap();
    assert!(m.error.is_none(), "{:?}", m.error);
    assert_eq!(m.note.as_deref(), Some("the rectangle became 4 lines"));
    assert!(
        h.gui.shell.status.contains("the rectangle became 4 lines"),
        "{}",
        h.gui.shell.status
    );
    assert!(!rows(&h).iter().any(|r| matches!(r, Row::Rect(..))));
    shot(&mut h, "sketch-trim-rect-side");
    h.gui.shell.sketch.as_mut().unwrap().set_tool(None);
    steps(&mut h, 1);
    h.key_with(egui::Key::Z, egui::Modifiers::COMMAND);
    steps(&mut h, 3);
    assert_eq!(rows(&h), before, "one undo, the whole trim");
}

/// A plate, and on it a rectangle and a circle that cross: no profile as a whole.
const CROSSING: &str = "sketch plan(on: xy) {
  outline = rect(corner: (-30, -30), size: (60, 60))
}
base = extrude(plan, 20)
sketch top(on: base.end) {
  o = rect(corner: (-20, -10), size: (30, 20))
  c = circle((10, 0), 8)
}
";

#[test]
fn a_click_inside_crossing_curves_picks_that_region_for_an_extrude() {
    let dir = std::env::temp_dir().join(format!("fg-sketch-gaps-{}-region", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("p.fg");
    std::fs::write(&file, CROSSING).unwrap();
    let _ = std::fs::remove_file(forge_lang::undo::log_path(&file));
    let mut h = match Headless::new((1400.0, 860.0), 1.0) {
        Ok(h) => h,
        Err(e) => {
            eprintln!("skipped: {e}");
            return;
        }
    };
    h.step();
    h.gui.open(file.to_str().unwrap());
    assert!(h.until(ready), "never ready: {}", h.gui.shell.status);
    // the sketch's faces are offered: the rectangle less the bite, the bite, the rest of the disc
    let faces = h
        .gui
        .shell
        .fg
        .as_ref()
        .unwrap()
        .sketches
        .iter()
        .find(|s| s.id == "top")
        .unwrap()
        .faces
        .len();
    assert_eq!(faces, 3);
    assert!(h.click("tool:Extrude"));
    assert!(h.until(|g| g.shell.fg.as_ref().is_some_and(|p| p.tool.is_some())));
    steps(&mut h, 3);
    // the dialog offers the faces, not the crossing loops (which no profile can take)
    let chips: Vec<String> = h
        .gui
        .shell
        .places
        .iter()
        .filter(|p| p.0.starts_with("fg:choice:Profile:"))
        .map(|p| p.0.clone())
        .collect();
    assert!(chips.iter().any(|c| c.contains("top.region(at: (")), "{chips:?}");
    assert!(
        !chips.iter().any(|c| c.ends_with("top.c") || c.ends_with("top.o")),
        "{chips:?}"
    );
    // inside the circle, outside the rectangle
    let at = screen(&h, 15.0, 0.0);
    h.move_to(at.x, at.y);
    steps(&mut h, 4);
    assert!(
        h.gui.shell.status.contains("top.region(at: ("),
        "{}",
        h.gui.shell.status
    );
    shot(&mut h, "sketch-region-hover");
    h.button(true);
    h.step();
    h.button(false);
    steps(&mut h, 6);
    let t = h.gui.shell.fg.as_ref().unwrap().tool.as_ref().unwrap();
    let picks = t
        .slots
        .iter()
        .find(|s| s.label == "Profile")
        .unwrap()
        .picks
        .clone();
    assert_eq!(picks.len(), 1, "{picks:?}");
    assert!(picks[0].starts_with("top.region(at: ("), "{picks:?}");
    assert!(h.until(ready));
    steps(&mut h, 3);
    assert!(h.click("fg:tool:ok"));
    h.step();
    assert!(h.until(ready), "{}", h.gui.shell.status);
    let src = h.gui.fg.as_ref().unwrap().src.clone();
    assert!(
        src.contains(&format!("extrude1 = extrude({}, ", picks[0])),
        "{src}"
    );
    let run = forge_lang::run(&src, Default::default(), Default::default()).0;
    assert!(run.ok(), "{:?}\n{src}", run.errors);
}

/// Where a point of the part's frame is on the screen.
fn screen3(h: &Headless, w: [f64; 3]) -> egui::Pos2 {
    let (cam, size) = h.gui.shell.camera.unwrap();
    let on = cam.pixel_of(w.map(|v| v as f32), size.0, size.1).unwrap();
    h.gui.shell.view_rect.min + egui::vec2(on.0, on.1)
}

#[test]
fn a_3d_sketch_drawn_with_axis_locks_writes_a_held_run_a_sweep_takes() {
    let Some(mut h) = open("space") else { return };
    // the open sketch closed: the part as it is
    h.gui.shell.out.push(Action::CancelSketch);
    steps(&mut h, 3);
    // from the 3/4 view, where all three axes show
    h.gui.shell.out.push(Action::Home);
    assert!(h.until(|g| g.view.as_ref().is_some_and(|v| !v.nav.moving())));
    steps(&mut h, 3);
    assert!(h.click("tool:3D Sketch"), "a 3D Sketch button");
    steps(&mut h, 2);
    assert!(h.gui.shell.space_draw.is_some());
    // on the XY plane: the first point, then along X, then up Z
    for (w, key) in [
        ([-20.0, 40.0, 0.0], None),
        ([25.0, 40.0, 0.0], Some(egui::Key::X)),
        ([25.0, 40.0, 30.0], Some(egui::Key::Z)),
    ] {
        if let Some(k) = key {
            h.key(k);
            steps(&mut h, 1);
        }
        let at = screen3(&h, w);
        h.click_at(at.x, at.y);
        steps(&mut h, 2);
    }
    let d = h.gui.shell.space_draw.clone().unwrap();
    assert_eq!(d.pts.len(), 3, "{d:?}");
    assert!(h.gui.shell.status.contains("along Z"), "{}", h.gui.shell.status);
    for (got, want) in d
        .pts
        .iter()
        .zip([[-20.0, 40.0, 0.0], [25.0, 40.0, 0.0], [25.0, 40.0, 30.0]])
    {
        for k in 0..3 {
            assert!((got[k] - want[k]).abs() < 0.6, "{:?} vs {want:?}", d.pts);
        }
    }
    shot(&mut h, "sketch3d-drawing");
    h.key(egui::Key::Enter);
    steps(&mut h, 3);
    assert!(h.gui.shell.space_draw.is_none());
    assert!(h.until(ready), "{}", h.gui.shell.status);
    let src = h.gui.fg.as_ref().unwrap().src.clone();
    assert!(
        src.contains("sketch sk3d1(on: space) {\n  p1 = pt3(x1, y1, z1)\n"),
        "{src}"
    );
    assert!(
        src.contains("  along(l1, X)\n") && src.contains("  along(l2, Z)\n"),
        "{src}"
    );
    let run = forge_lang::run(&src, Default::default(), Default::default()).0;
    assert!(run.errors.is_empty(), "{:?}\n{src}", run.errors);
    // a sweep's path pick offers the run's lines in the view
    let refs = h
        .gui
        .shell
        .fg
        .as_ref()
        .unwrap()
        .sketches
        .iter()
        .find(|s| s.id == "sk3d1")
        .cloned();
    let refs = refs.expect("the 3D sketch among the part's sketches");
    assert_eq!(refs.lines, ["sk3d1.l1", "sk3d1.l2"]);
    shot(&mut h, "sketch3d-written");
}
