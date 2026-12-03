//! With nothing open the app is Home (research/hosted/HOME.md §2): no ribbon, its New and Open
//! in Documents; Settings still opens; and the commands that need a part, sent as the agent or a
//! key would, are refused without a dialog, a sketch pick or a panic.

use forge_render::gui::Headless;
use forge_render::shell::Action;

fn app() -> Option<Headless> {
    match Headless::new((1400.0, 900.0), 1.0) {
        Ok(mut h) => {
            for _ in 0..3 {
                h.step();
            }
            Some(h)
        }
        Err(e) => {
            eprintln!("skipped: {e}");
            None
        }
    }
}

#[test]
fn tools_that_need_a_part_are_off_and_refuse_cleanly_with_none_open() {
    let Some(mut h) = app() else { return };
    assert!(h.gui.shell.fg.is_none());
    // Home, not the ribbon: its tools are not there to click
    assert!(h.gui.shell.home_active());
    for tool in ["Extrude", "Fillet", "Start Sketch", "Hole"] {
        assert!(
            h.gui.shell.place(&format!("tool:{tool}")).is_none(),
            "{tool} shown over Home"
        );
    }
    // the old empty view's buttons are Documents' now
    for name in ["docs:new", "docs:open", "home:tab"] {
        assert!(h.gui.shell.place(name).is_some(), "no {name}");
    }
    // the commands themselves, as another caller sends them
    for a in [
        Action::NewFeature("extrude"),
        Action::NewFeature("fillet"),
        Action::StartSketch,
        Action::FinishSketch,
        Action::DialogOk,
        Action::Undo,
    ] {
        h.gui.shell.out.push(a);
        h.step();
        h.step();
        assert!(h.gui.shell.fg.is_none(), "{a:?} opened something");
        assert!(h.gui.shell.sketch.is_none(), "{a:?} began a sketch");
    }
    // Settings still opens, from Home's nav
    assert!(h.click("home:nav:settings"));
    for _ in 0..3 {
        h.step();
    }
    assert!(h.gui.shell.prefs.open);
}
