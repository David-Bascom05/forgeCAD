//! The part-modelling gaps' tools in the app, driven as a person would, headless: Scale on a
//! body chosen in its form, Shell with a thicker wall picked in the view, Loft from a face of
//! the part, Sweep's corners, and a part family's configuration chosen in the Parameters dialog.
//! Each writes Forge; `FORGE_UI_SHOTS=DIR` keeps the pictures the UX review reads.

use forge_render::gui::{Gui, Headless};
use forge_render::shell::Action;

const BLOCK: &str = "sketch plan(on: xy) {
  o = rect(corner: (0, 0), size: (60, 40))
}
base = extrude(plan, 20)
sketch top(on: offset(base.end, 20)) {
  s = rect(center: (30, 20), size: (20, 10))
}
";

fn ready(g: &Gui) -> bool {
    g.fg_anchors.is_some() && g.view.is_some() && g.fg.as_ref().is_some_and(|s| s.done == s.seq)
}

fn steps(h: &mut Headless, n: usize) {
    for _ in 0..n {
        h.step();
    }
}

fn shot(h: &mut Headless, name: &str) {
    steps(h, 3);
    if let Some(d) = std::env::var("FORGE_UI_SHOTS").ok().map(std::path::PathBuf::from) {
        std::fs::create_dir_all(&d).unwrap();
        if let Ok(png) = h.png() {
            std::fs::write(d.join(format!("native-{name}.png")), png).unwrap();
        }
    }
}

fn open(text: &str, tag: &str) -> Option<Headless> {
    let dir = std::env::temp_dir().join(format!("fg-model-gaps-{}-{tag}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("p.fg");
    std::fs::write(&file, text).unwrap();
    let _ = std::fs::remove_file(forge_lang::undo::log_path(&file));
    let mut h = match Headless::new((1400.0, 900.0), 1.0) {
        Ok(h) => h,
        Err(e) => {
            eprintln!("skipped: {e}");
            return None;
        }
    };
    h.step();
    h.gui.open(file.to_str().unwrap());
    assert!(h.until(ready), "never ready: {}", h.gui.shell.status);
    h.gui.shell.out.push(Action::Home);
    assert!(h.until(|g| g.view.as_ref().is_some_and(|v| !v.nav.moving())));
    steps(&mut h, 3);
    Some(h)
}

fn src(h: &Headless) -> String {
    h.gui.fg.as_ref().unwrap().src.clone()
}

fn volume(h: &Headless) -> f64 {
    let r = forge_lang::run(&src(h), forge_lang::Options::default(), Default::default()).0;
    assert!(r.errors.is_empty(), "{:?}\n{}", r.errors, src(h));
    r.measure.unwrap().volume
}

fn click(h: &mut Headless, place: &str) {
    assert!(h.click(place), "no {place}");
    steps(h, 2);
}

fn button(h: &mut Headless, tool: &str) {
    click(h, &format!("tool:{tool}"));
    assert!(
        h.until(|g| g.shell.fg.as_ref().is_some_and(|p| p.tool.is_some())),
        "{tool}: no form"
    );
    steps(h, 2);
}

fn set(h: &mut Headless, param: &str, text: &str) {
    let t = h.gui.shell.fg.as_mut().unwrap().tool.as_mut().unwrap();
    t.params.iter_mut().find(|p| p.name == param).unwrap().text = text.into();
    h.step();
}

fn point_at(h: &mut Headless, world: [f32; 3]) {
    assert!(h.until(|g| g.view.as_ref().is_some_and(|v| !v.nav.moving())));
    let (cam, size) = h.gui.shell.camera.unwrap();
    let on = cam.pixel_of(world, size.0, size.1).unwrap();
    let r = h.gui.shell.view_rect;
    h.move_to(r.min.x + on.0, r.min.y + on.1);
    assert!(h.settle_hover(), "the pointer's pick never came");
    h.button(true);
    h.step();
    h.button(false);
    steps(h, 10);
}

fn ok(h: &mut Headless, name: &str) {
    assert!(h.until(ready));
    shot(h, name);
    click(h, "fg:tool:ok");
    let p = h.gui.shell.fg.as_ref().unwrap();
    assert!(
        p.tool.is_none(),
        "the tool stayed open: {:?} {:?}",
        p.tool.as_ref().and_then(|t| t.error.clone()),
        p.refused
    );
    assert!(h.until(ready));
    steps(h, 3);
}

#[test]
fn scale_a_body_chosen_in_its_form() {
    let Some(mut h) = open(BLOCK, "scale") else { return };
    button(&mut h, "Scale");
    click(&mut h, "fg:tool:slot:Bodies");
    click(&mut h, "fg:choice:Bodies:base");
    set(&mut h, "k", "1.5");
    ok(&mut h, "tool-scale");
    assert!(src(&h).contains("scale(of: base, by: k)"), "{}", src(&h));
    assert!((volume(&h) - 48000.0 * 3.375).abs() < 1e-6);
}

#[test]
fn shell_with_a_thicker_wall_picked_in_the_view() {
    let Some(mut h) = open(BLOCK, "shell") else { return };
    button(&mut h, "Shell");
    // the top taken off, the front wall 5 thick, the rest 2
    point_at(&mut h, [30.0, 20.0, 20.0]);
    click(&mut h, "fg:tool:slot:Thicker Faces");
    point_at(&mut h, [30.0, 0.0, 10.0]);
    set(&mut h, "t2", "5");
    ok(&mut h, "tool-shell-walls");
    assert!(src(&h).contains("walls: [("), "{}", src(&h));
    let cavity = 56.0 * 33.0 * 18.0;
    assert!((volume(&h) - (48000.0 - cavity)).abs() < 1e-6, "{}", volume(&h));
}

#[test]
fn loft_from_a_face_of_the_part() {
    let Some(mut h) = open(BLOCK, "loft") else { return };
    button(&mut h, "Loft");
    point_at(&mut h, [30.0, 20.0, 20.0]);
    click(&mut h, "fg:tool:slot:Profiles");
    click(&mut h, "fg:choice:Profiles:top");
    ok(&mut h, "tool-loft-face");
    assert!(src(&h).contains("loft([base.end, top]"), "{}", src(&h));
    let neck = 20.0 / 6.0 * (2400.0 + 4.0 * 40.0 * 25.0 + 200.0);
    assert!((volume(&h) - (48000.0 + neck)).abs() < 1e-6, "{}", volume(&h));
}

#[test]
fn sweeps_corners_are_a_choice() {
    let Some(mut h) = open(BLOCK, "sweep") else { return };
    button(&mut h, "Sweep");
    click(&mut h, "fg:tool:choice:Corners:Round");
    let t = h.gui.shell.fg.as_ref().unwrap().tool.as_ref().unwrap();
    assert_eq!(t.choice("Corners"), "Round");
    shot(&mut h, "tool-sweep-corners");
}

#[test]
fn a_configuration_is_chosen_in_the_parameters_dialog() {
    let part = "shared size = configs(default: \"small\",
  small: {L: 40},
  large: {L: 80})
shared L = size.L
sketch plan(on: xy) {
  o = rect(corner: (0, 0), size: (L, 20))
}
base = extrude(plan, 10)
";
    let Some(mut h) = open(part, "config") else { return };
    h.gui.shell.fg_command(forge_render::shell::FgCmd::Parameters);
    steps(&mut h, 3);
    click(&mut h, "fg:config");
    shot(&mut h, "params-configuration");
    click(&mut h, "fg:config:1");
    assert!(h.until(ready));
    steps(&mut h, 3);
    assert!(src(&h).contains("default: \"large\""), "{}", src(&h));
    assert!((volume(&h) - 16000.0).abs() < 1e-9);
    assert_eq!(
        h.gui.shell.fg.as_ref().unwrap().configs.as_ref().unwrap().chosen,
        "large"
    );
}
