//! Inspect › Analysis: Zebra, Draft and Curvature drawn on the faces, headless, on a part with
//! flat, round and drafted faces. Each is one button, on and off; Draft's pull and angle are set
//! in its panel. `FORGE_UI_SHOTS=DIR` keeps the pictures the UX review reads.

use forge_render::gui::{Gui, Headless};
use forge_render::render::Analysis;
use forge_render::shell::Action;

/// A block with a boss on top, its top edges rounded, and a drafted side.
const PART: &str = "shared w = 60
shared h = 20
shared r = 12
shared fr = 4
sketch plan(on: xy) {
  o = rect(center: (0, 0), size: (w, w))
}
base = extrude(plan, h)
sketch top(on: base.end) {
  c = circle((0, 0), r)
}
boss = extrude(top.c, h)
round = fillet(edges(of: boss, crease: \"convex\"), fr)
lean = draft(base.side(plan.o[0]), 5deg, neutral: xy)
";

fn ready(g: &Gui) -> bool {
    g.view.is_some() && g.fg.as_ref().is_some_and(|s| s.done == s.seq)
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

fn analysis(h: &Headless) -> Analysis {
    h.gui.view.as_ref().unwrap().renderer.analysis
}

#[test]
fn each_analysis_is_drawn_on_the_faces_and_goes_off_again() {
    let dir = std::env::temp_dir().join(format!("fg-analysis-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("p.fg");
    std::fs::write(&file, PART).unwrap();
    let mut h = match Headless::new((1400.0, 900.0), 1.0) {
        Ok(h) => h,
        Err(e) => {
            eprintln!("skipped: {e}");
            return;
        }
    };
    h.step();
    h.gui.open(file.to_str().unwrap());
    assert!(h.until(ready), "never built: {}", h.gui.shell.status);
    let fg = h.gui.shell.fg.as_ref().unwrap();
    assert!(fg.issues.iter().all(|i| i.kind != "Build"), "{:?}", fg.issues);
    h.gui.shell.out.push(Action::Home);
    assert!(h.until(|g| g.view.as_ref().is_some_and(|v| !v.nav.moving())));
    assert!(h.click("tab:Inspect"));
    steps(&mut h, 2);

    assert!(h.click("tool:Zebra"), "a Zebra button");
    steps(&mut h, 2);
    assert_eq!(analysis(&h), Analysis::Zebra);
    shot(&mut h, "analysis-zebra");

    // Draft: one at a time, so Zebra goes off; pulled along z, at least 1 degree
    assert!(h.click("tool:Draft"));
    steps(&mut h, 2);
    let Analysis::Draft { pull, angle } = analysis(&h) else {
        panic!("{:?}", analysis(&h))
    };
    assert_eq!(pull, [0.0, 0.0, 1.0]);
    assert!((angle - 1f32.to_radians()).abs() < 1e-6);
    // pulled along x instead
    assert!(h.click("analysis:pullX"));
    steps(&mut h, 2);
    assert!(matches!(
        analysis(&h),
        Analysis::Draft {
            pull: [1.0, 0.0, 0.0],
            ..
        }
    ));
    assert!(h.click("analysis:pullZ"));
    steps(&mut h, 2);
    shot(&mut h, "analysis-draft");

    assert!(h.click("tool:Curvature"));
    steps(&mut h, 2);
    assert_eq!(analysis(&h), Analysis::Curvature);
    shot(&mut h, "analysis-curvature");

    // its button again: off, the faces shaded as before
    assert!(h.click("tool:Curvature"));
    steps(&mut h, 2);
    assert_eq!(analysis(&h), Analysis::None);
    assert!(h.gui.shell.place("analysis:close").is_none());
}
