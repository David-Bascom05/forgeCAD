//! The Model view's transient state across modes (research/ui-audit/state-hunt.md): a section
//! view, set in the design, is the design's. An environment shows its own view (no cut it did not
//! ask for); Finish gives the design back exactly as it was, cut and all, its buttons saying so.
//! Every wait is on state, not on a count of frames.

use forge_render::gui::{Gui, Headless};
use forge_render::shell::Action;
use forge_render::shell::env::EnvId;
use forge_render::shell::inspect::{InspectCmd, SectionKind};
use std::path::PathBuf;

fn scratch(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("fg-viewstate-{}-{name}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    d
}

const PLATE: &str = "shared t = 6\nsketch plan(on: xy) {\n  outline = rect(corner: (0, 0), size: (60, 40))\n}\n\
plate = extrude(plan, t)\n";

const SHEET: &str = "shared t = 2\nshared r = 2\nshared k = ratio(0.4)\n\
sketch plan(on: xy) {\n  outline = rect(corner: (0, 0), size: (120, 60))\n}\n\
base = sheet(plan, t: t, r: r, bend: kfactor(k))\n\
up = flange(base.edge(plan.outline[1]), height: 30)\n\
down = flange(base.edge(plan.outline[3]), height: 20)\n";

fn settled(g: &Gui) -> bool {
    g.view.is_some() && g.fg.as_ref().is_some_and(|s| s.done == s.seq) && !g.loading()
}

fn headless() -> Option<Headless> {
    match Headless::new((1400.0, 860.0), 1.0) {
        Ok(mut h) => {
            h.step();
            Some(h)
        }
        Err(e) => {
            eprintln!("skipped: {e}");
            None
        }
    }
}

fn open(h: &mut Headless, name: &str, text: &str) -> PathBuf {
    let f = scratch(name).join(format!("{name}.fg"));
    std::fs::write(&f, text).unwrap();
    h.gui.open(f.to_str().unwrap());
    assert!(h.until(settled), "{name} never built: {}", h.gui.shell.status);
    f
}

/// What the view draws and what the buttons say, side by side.
#[derive(Clone, Debug, PartialEq)]
struct Snap {
    /// The renderer's cut, as drawn.
    drawn: Option<[f32; 4]>,
    drawn2: bool,
    /// The View tab's Section button, and the Inspect tab's.
    view_button: bool,
    inspect_button: bool,
}

fn snap(h: &mut Headless) -> Snap {
    let view_button = h.gui.shell.tool_on(3, "Section").unwrap_or(false);
    let inspect_button = h.gui.shell.tool_on(2, "Section").unwrap_or(false);
    let v = h.gui.view.as_ref().expect("a view");
    Snap {
        drawn: v.renderer.section,
        drawn2: v.renderer.section2.is_some(),
        view_button,
        inspect_button,
    }
}

/// Steps until the drawn cut is `want` (Some: any plane; None: none) and the buttons agree.
fn until_cut(h: &mut Headless, want: bool, why: &str) {
    let ok = h.until(|g| {
        let Some(v) = &g.view else { return false };
        v.renderer.section.is_some() == want
    });
    assert!(ok, "{why}: the drawn cut never became {want}: {:?}", snap(h));
}

fn act(h: &mut Headless, a: Action) {
    h.gui.shell.out.push(a);
    h.step();
}

fn enter(h: &mut Headless, id: EnvId) {
    act(h, Action::EnterEnv(id));
    assert!(
        h.until(|g| g.shell.env == Some(id)),
        "never in {id:?}: {}",
        h.gui.shell.status
    );
}

fn finish(h: &mut Headless) {
    act(h, Action::ExitEnv);
    assert!(h.until(|g| g.shell.env.is_none()), "never out");
}

/// The environments a plain part can be in, each shown with its own view.
const PART_ENVS: [EnvId; 2] = [EnvId::Thermoform, EnvId::RenderStudio];

#[test]
fn an_axis_section_is_the_designs_and_comes_back_with_it() {
    let Some(mut h) = headless() else { return };
    open(&mut h, "axis", PLATE);
    act(&mut h, Action::Section);
    until_cut(&mut h, true, "View > Section");
    let before = snap(&mut h);
    assert!(before.view_button, "{before:?}");
    for id in PART_ENVS {
        enter(&mut h, id);
        until_cut(&mut h, false, &format!("in {id:?}"));
        let s = snap(&mut h);
        assert!(
            !s.view_button && !s.inspect_button,
            "{id:?} says a cut is on: {s:?}"
        );
        finish(&mut h);
        until_cut(&mut h, true, &format!("back from {id:?}"));
        assert_eq!(snap(&mut h), before, "back from {id:?}");
    }
}

#[test]
fn a_section_view_is_the_designs_and_comes_back_with_it() {
    let Some(mut h) = headless() else { return };
    open(&mut h, "dialog", PLATE);
    act(&mut h, Action::Inspect(InspectCmd::Section));
    if let Some(c) = &mut h.gui.shell.inspect.cut {
        c.kind = SectionKind::Quarter;
    }
    until_cut(&mut h, true, "Inspect > Section");
    let before = snap(&mut h);
    assert!(before.inspect_button && before.drawn2, "{before:?}");
    for id in PART_ENVS {
        enter(&mut h, id);
        until_cut(&mut h, false, &format!("in {id:?}"));
        let s = snap(&mut h);
        assert!(
            !s.inspect_button && !s.view_button,
            "{id:?} says a cut is on: {s:?}"
        );
        assert!(
            !h.gui.shell.inspect.section_open,
            "the Section dialog stays with the design"
        );
        finish(&mut h);
        until_cut(&mut h, true, &format!("back from {id:?}"));
        assert_eq!(snap(&mut h), before, "back from {id:?}");
    }
    // ended in the design: off, and stays off through a round trip
    h.gui.shell.inspect.cut = None;
    until_cut(&mut h, false, "ended");
    let off = snap(&mut h);
    enter(&mut h, EnvId::RenderStudio);
    until_cut(&mut h, false, "in Render Studio, none set");
    finish(&mut h);
    until_cut(&mut h, false, "back, none set");
    assert_eq!(snap(&mut h), off);
}

#[test]
fn nested_switches_keep_the_designs_section() {
    let Some(mut h) = headless() else { return };
    open(&mut h, "nested", SHEET);
    act(&mut h, Action::Section);
    until_cut(&mut h, true, "View > Section");
    let before = snap(&mut h);
    // one environment straight into another, then into a third, then Finish
    enter(&mut h, EnvId::Thermoform);
    until_cut(&mut h, false, "Thermoform");
    enter(&mut h, EnvId::RenderStudio);
    until_cut(&mut h, false, "Render Studio after Thermoform");
    enter(&mut h, EnvId::BendSim);
    until_cut(&mut h, false, "Bend Simulation after Render Studio");
    finish(&mut h);
    until_cut(&mut h, true, "back");
    assert_eq!(snap(&mut h), before);
}

#[test]
fn a_section_turned_on_in_an_environment_is_not_the_designs() {
    let Some(mut h) = headless() else { return };
    open(&mut h, "inenv", PLATE);
    enter(&mut h, EnvId::RenderStudio);
    // the View tab stays in an environment: its Section cuts the environment's view
    act(&mut h, Action::Section);
    until_cut(&mut h, true, "Section in Render Studio");
    assert!(snap(&mut h).view_button);
    finish(&mut h);
    until_cut(&mut h, false, "the design had none");
    assert!(!snap(&mut h).view_button);
    // and the environment's own is there when it is entered again
    enter(&mut h, EnvId::RenderStudio);
    until_cut(&mut h, true, "Render Studio's own, kept");
    assert!(snap(&mut h).view_button);
    finish(&mut h);
    until_cut(&mut h, false, "the design still has none");
}

#[test]
fn switching_documents_mid_way_keeps_each_ones_section() {
    let Some(mut h) = headless() else { return };
    open(&mut h, "doca", PLATE);
    act(&mut h, Action::Section);
    until_cut(&mut h, true, "a: View > Section");
    let a = snap(&mut h);
    enter(&mut h, EnvId::RenderStudio);
    until_cut(&mut h, false, "a: in Render Studio");
    // a second document, with no cut, opened while the first is in an environment
    open(&mut h, "docb", PLATE);
    assert_eq!(h.gui.shell.env, None);
    until_cut(&mut h, false, "b: none");
    let b = snap(&mut h);
    assert!(!b.view_button && !b.inspect_button, "{b:?}");
    // back to the first: still in its environment, still uncut
    h.gui.activate(0);
    assert!(h.until(|g| g.shell.env == Some(EnvId::RenderStudio)));
    until_cut(&mut h, false, "a: back in Render Studio");
    assert!(!snap(&mut h).view_button);
    finish(&mut h);
    until_cut(&mut h, true, "a: back in the design");
    assert_eq!(snap(&mut h), a);
    // and the second still has none
    h.gui.activate(1);
    assert!(h.until(settled));
    until_cut(&mut h, false, "b: still none");
    assert_eq!(snap(&mut h), b);
}

/// The review set (docs/ux/STANDARD.md §11) for research/ui-audit/view-state/:
/// `FORGE_UI_SHOTS=DIR` writes them, at 1400×860 and at 480 wide.
#[test]
fn shots_for_ux_lead() {
    let Ok(dir) = std::env::var("FORGE_UI_SHOTS") else {
        return;
    };
    std::fs::create_dir_all(&dir).unwrap();
    for (w, h) in [(1400.0, 860.0), (480.0, 860.0)] {
        let Ok(mut x) = Headless::new((w, h), 1.0) else {
            eprintln!("skipped: no GPU");
            return;
        };
        x.step();
        let px = w as u32;
        let shot = |x: &mut Headless, tab: usize, name: &str| {
            x.gui.shell.tab = tab;
            for _ in 0..40 {
                x.step();
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            let f = format!("{dir}/native-{px}-{name}.png");
            std::fs::write(f, x.png().unwrap()).unwrap();
        };
        open(&mut x, &format!("shots{px}"), PLATE);
        // 1: the design cut, its Section dialog up
        act(&mut x, Action::Inspect(InspectCmd::Section));
        until_cut(&mut x, true, "the design's cut");
        shot(&mut x, 2, "1-design-cut-dialog");
        // 2: in Thermoform: its own view, uncut, both Section buttons off
        enter(&mut x, EnvId::Thermoform);
        until_cut(&mut x, false, "in Thermoform");
        shot(&mut x, 3, "2-environment-uncut-view-tab");
        shot(&mut x, 2, "2-environment-uncut-inspect-tab");
        // 3: Finish: the design's cut and dialog back
        finish(&mut x);
        until_cut(&mut x, true, "back");
        assert!(x.gui.shell.inspect.section_open);
        shot(&mut x, 2, "3-finish-design-cut-dialog-back");
        // 4: a cut made in the environment is the environment's
        x.gui.shell.inspect.cut = None;
        x.gui.shell.inspect.section_open = false;
        until_cut(&mut x, false, "ended in the design");
        enter(&mut x, EnvId::Thermoform);
        act(&mut x, Action::Section);
        until_cut(&mut x, true, "cut in Thermoform");
        shot(&mut x, 3, "4a-environment-own-cut");
        finish(&mut x);
        until_cut(&mut x, false, "the design uncut");
        shot(&mut x, 3, "4b-finish-design-uncut");
        enter(&mut x, EnvId::Thermoform);
        until_cut(&mut x, true, "Thermoform's own cut back");
        shot(&mut x, 3, "4c-reenter-environment-cut-back");
    }
}
