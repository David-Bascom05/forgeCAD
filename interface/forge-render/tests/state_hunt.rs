//! The state hunt's harness (research/ui-audit/state-hunt.md): the view's transient state and
//! what its buttons say, snapshotted side by side, before and after each round trip through a
//! mode (an environment, another document). What the design set comes back as it was; what an
//! environment shows is its own; no button says other than what is drawn. Waits are on state.

use forge_render::gui::{Gui, Headless};
use forge_render::nav::NavTool;
use forge_render::shell::Action;
use forge_render::shell::env::EnvId;
use forge_render::shell::inspect::InspectCmd;
use forge_render::shell::settings::KeyCmd;
use std::path::PathBuf;

fn scratch(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("fg-hunt-{}-{name}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    d
}

const SHEET: &str = "shared t = 2\nshared r = 2\nshared k = ratio(0.4)\n\
sketch plan(on: xy) {\n  outline = rect(corner: (0, 0), size: (120, 60))\n}\n\
base = sheet(plan, t: t, r: r, bend: kfactor(k))\n\
up = flange(base.edge(plan.outline[1]), height: 30)\n\
down = flange(base.edge(plan.outline[3]), height: 20)\n";

const PLATE: &str = "shared t = 6\nsketch plan(on: xy) {\n  outline = rect(corner: (0, 0), size: (60, 40))\n}\n\
plate = extrude(plan, t)\n";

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

fn open(h: &mut Headless, dir: &str, name: &str, text: &str) -> PathBuf {
    let f = scratch(dir).join(format!("{name}.fg"));
    std::fs::write(&f, text).unwrap();
    h.gui.open(f.to_str().unwrap());
    assert!(h.until(settled), "{name} never built: {}", h.gui.shell.status);
    f
}

/// Each piece of transient view state: what the UI says of it and what the view does.
#[derive(Clone, Debug, PartialEq)]
struct Snap {
    section_drawn: bool,
    section_view_button: bool,
    section_inspect_button: bool,
    explode: f32,
    measure_open: bool,
    style_said: forge_render::render::VisualStyle,
    style_drawn: forge_render::render::VisualStyle,
    parallel_said: bool,
    parallel_drawn: bool,
    tool_said: NavTool,
    tool_used: NavTool,
    ao_said: bool,
    ao_drawn: bool,
    geometry: u64,
    tints: Vec<[u32; 4]>,
}

fn snap(h: &mut Headless) -> Snap {
    let view_button = h.gui.shell.tool_on(3, "Section").unwrap_or(false);
    let inspect_button = h.gui.shell.tool_on(2, "Section").unwrap_or(false);
    let g = &h.gui;
    let v = g.view.as_ref().expect("a view");
    Snap {
        section_drawn: v.renderer.section.is_some(),
        section_view_button: view_button,
        section_inspect_button: inspect_button,
        explode: v.nav.explode_to,
        measure_open: g.shell.inspect.measure.is_some(),
        style_said: g.shell.view.style,
        style_drawn: v.renderer.style,
        parallel_said: g.shell.view.parallel,
        parallel_drawn: v.nav.camera.parallel,
        tool_said: g.shell.view.tool,
        tool_used: v.nav.tool,
        ao_said: g.shell.settings.ambient_shadows,
        ao_drawn: v.renderer.ao && v.renderer.look.ambient_shadows,
        geometry: v.renderer.geometry(),
        tints: v
            .scene
            .placements
            .iter()
            .map(|p| p.tint.map(f32::to_bits))
            .collect(),
    }
}

/// No indicator disagrees with what the view does.
fn honest(s: &Snap, why: &str) {
    assert_eq!(
        s.section_drawn,
        s.section_view_button || s.section_inspect_button,
        "{why}: section {s:?}"
    );
    assert_eq!(s.style_said, s.style_drawn, "{why}: style");
    assert_eq!(s.parallel_said, s.parallel_drawn, "{why}: projection");
    assert_eq!(s.tool_said, s.tool_used, "{why}: nav tool");
    assert_eq!(s.ao_said, s.ao_drawn, "{why}: ambient shadows");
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
    assert!(
        h.until(|g| g.shell.env.is_none()),
        "never out: {}",
        h.gui.shell.status
    );
}

/// Steps until the snapshot (less what an environment may change: the camera is not in it)
/// is `want`, or says how it differs.
fn until_snap(h: &mut Headless, want: &Snap, why: &str) {
    let end = std::time::Instant::now() + std::time::Duration::from_secs(60);
    loop {
        h.step();
        let s = snap(h);
        // the scene's generation is no part of what is shown (Flat Pattern's Finish shows the
        // folded part again, a new generation of the same mesh)
        if (Snap {
            geometry: want.geometry,
            ..s.clone()
        }) == *want
        {
            return;
        }
        assert!(
            std::time::Instant::now() < end,
            "{why}:\n  was {want:?}\n  now {s:?}"
        );
    }
}

/// The design with every piece of view state set away from its default.
fn set_everything(h: &mut Headless) {
    act(h, Action::Section);
    act(h, Action::Inspect(InspectCmd::Measure));
    act(h, Action::Parallel(false));
    act(h, Action::Tool(NavTool::Pan));
    act(
        h,
        Action::VisualStyle(forge_render::render::VisualStyle::Wireframe),
    );
    h.gui.view.as_mut().unwrap().nav.explode_to = 1.0;
    assert!(h.until(|g| g.view.as_ref().is_some_and(|v| {
        v.renderer.section.is_some() && !v.nav.camera.parallel && g.shell.inspect.measure.is_some()
    })));
}

#[test]
fn every_environment_round_trip_gives_the_design_back() {
    let Some(mut h) = headless() else { return };
    open(&mut h, "rt", "sheet", SHEET);
    set_everything(&mut h);
    let before = snap(&mut h);
    honest(&before, "the design");
    for id in [
        EnvId::Thermoform,
        EnvId::RenderStudio,
        EnvId::FlatPattern,
        EnvId::BendSim,
    ] {
        enter(&mut h, id);
        h.until(|g| g.view.as_ref().is_some_and(|v| v.renderer.section.is_none()));
        let s = snap(&mut h);
        honest(&s, &format!("in {id:?}"));
        assert!(
            !s.section_drawn && s.explode == 0.0 && !s.measure_open,
            "{id:?} took the design's: {s:?}"
        );
        finish(&mut h);
        until_snap(&mut h, &before, &format!("back from {id:?}"));
    }
    // the Machine Builder shows a machine in the view; Finish gives the part back
    enter(&mut h, EnvId::MachineBuilder);
    assert!(h.until(|g| {
        g.view
            .as_ref()
            .is_some_and(|v| v.renderer.geometry() != before.geometry)
    }));
    honest(&snap(&mut h), "in the Machine Builder");
    finish(&mut h);
    until_snap(&mut h, &before, "back from the Machine Builder");
}

#[test]
fn a_document_switch_keeps_each_ones_state_and_the_buttons_follow() {
    let Some(mut h) = headless() else { return };
    // both open first, in the defaults: then a is changed, b is not
    open(&mut h, "docs", "a", PLATE);
    open(&mut h, "docs", "b", PLATE);
    let b = snap(&mut h);
    honest(&b, "b, fresh");
    h.gui.activate(0);
    h.until(settled);
    set_everything(&mut h);
    let a = snap(&mut h);
    honest(&a, "a, changed");
    // the visual style is the app's setting (honest in each): the rest is b's own
    let b = Snap {
        style_said: a.style_said,
        style_drawn: a.style_drawn,
        ..b
    };
    h.gui.activate(1);
    until_snap(&mut h, &b, "b as it was, its buttons saying so");
    h.gui.activate(0);
    until_snap(&mut h, &a, "back to a");
}

#[test]
fn esc_on_the_explode_dialog_puts_the_parts_back() {
    let Some(mut h) = headless() else { return };
    let d = scratch("esc");
    std::fs::write(d.join("p.fg"), PLATE).unwrap();
    let asm = d.join("two.fg");
    std::fs::write(
        &asm,
        "assembly\n\na = part(\"p.fg\", ground: true)\nb = part(\"p.fg\", ground: true, at: pose(at: (0, 0, 10)))\n",
    )
    .unwrap();
    h.gui.open(asm.to_str().unwrap());
    assert!(
        h.until(|g| settled(g) && g.fg_asm.is_some()),
        "{}",
        h.gui.shell.status
    );
    {
        let x = h.gui.shell.fg.as_mut().unwrap().asm.as_mut().unwrap();
        x.explode_open = true;
        x.explode = 1.0;
    }
    h.step();
    assert_eq!(h.gui.shell.tool_on(3, "Explode"), Some(true));
    h.key(egui::Key::Escape);
    h.step();
    let x = h.gui.shell.fg.as_ref().unwrap().asm.as_ref().unwrap();
    assert!(
        !x.explode_open && x.explode == 0.0,
        "the button says off: so must the parts"
    );
    assert_eq!(h.gui.shell.tool_on(3, "Explode"), Some(false));
    // E in an assembly is the Explode button: the button says so
    let a = h
        .gui
        .key_command(KeyCmd::Explode)
        .expect("the assembly's Explode");
    act(&mut h, a);
    assert_eq!(h.gui.shell.tool_on(3, "Explode"), Some(true));
    assert_eq!(
        h.gui.view.as_ref().unwrap().nav.explode_to,
        0.0,
        "not a second explode beside it"
    );
}

#[test]
fn the_ambient_shadows_key_is_the_setting() {
    let Some(mut h) = headless() else { return };
    open(&mut h, "ao", "p", PLATE);
    let was = h.gui.shell.settings.ambient_shadows;
    h.gui.key_command(KeyCmd::Ao);
    h.step();
    let s = snap(&mut h);
    assert_eq!(s.ao_said, !was);
    honest(&s, "after the key");
    h.gui.key_command(KeyCmd::Ao);
    h.step();
    assert_eq!(h.gui.shell.settings.ambient_shadows, was);
}

#[test]
fn pastel_reaches_a_document_switched_to() {
    let Some(mut h) = headless() else { return };
    open(&mut h, "pastel", "a", PLATE);
    let a = snap(&mut h).tints;
    open(&mut h, "pastel", "b", PLATE);
    let b = snap(&mut h).tints;
    let pastel = !h.gui.shell.view.pastel;
    act(&mut h, Action::PartColours(pastel));
    assert_ne!(snap(&mut h).tints, b, "b recoloured");
    // a, switched to, as the setting has it now (a part's colour is its name's)
    h.gui.activate(0);
    h.step();
    assert_ne!(snap(&mut h).tints, a, "a recoloured on the switch");
    act(&mut h, Action::PartColours(!pastel));
    assert_eq!(snap(&mut h).tints, a, "and back");
}

#[test]
fn the_machine_builder_gives_each_document_its_own_part_back() {
    let Some(mut h) = headless() else { return };
    // what a view shows, by its size: a generation number may change on a rebuild of the same
    let size = |g: &Gui| g.view.as_ref().map(|v| v.scene.bounds().1);
    let is = |r: f32| move |g: &Gui| size(g).is_some_and(|s| (s - r).abs() < 1e-3 * r.max(1.0));
    open(&mut h, "mb", "a", PLATE);
    let a = size(&h.gui).unwrap();
    open(&mut h, "mb", "b", SHEET);
    let b = size(&h.gui).unwrap();
    assert!((a - b).abs() > 1.0, "the two parts differ in size: {a} {b}");
    h.gui.activate(0);
    h.step();
    enter(&mut h, EnvId::MachineBuilder);
    assert!(h.until(|g| !is(a)(g)), "the machine shown over a");
    // the builder is the window's: it follows to b, and a keeps its part
    h.gui.activate(1);
    assert!(h.until(|g| g.shell.env == Some(EnvId::MachineBuilder)));
    assert!(h.until(|g| !is(b)(g)), "the machine shown over b");
    finish(&mut h);
    assert!(h.until(is(b)), "b's part back: {:?}", size(&h.gui));
    h.gui.activate(0);
    assert!(h.until(is(a)), "a's own part, not b's: {:?}", size(&h.gui));
}

#[test]
fn no_environment_over_an_open_sketch_or_dialog() {
    let Some(mut h) = headless() else { return };
    open(&mut h, "sk", "p", PLATE);
    h.gui.fg_open_tool("fillet");
    assert!(h.until(|g| g.shell.fg.as_ref().is_some_and(|f| f.tool.is_some())));
    let why = h.gui.env_named("render").expect_err("refused");
    h.step();
    assert_eq!(h.gui.shell.env, None, "refused");
    assert_eq!(why, "Render Studio: Finish or cancel the Fillet dialog first");
    // every tile off, its hover saying why in words
    assert_eq!(
        h.gui.shell.env_why_off("Render Studio").as_deref(),
        Some("Finish or cancel the Fillet dialog first")
    );
}

/// The review set (docs/ux/STANDARD.md §11) for research/ui-audit/state-hunt/:
/// `FORGE_UI_SHOTS=DIR` writes them, at 1400×860 and at 480 wide.
#[test]
fn shots_for_ux_lead() {
    let Ok(dir) = std::env::var("FORGE_UI_SHOTS") else {
        return;
    };
    std::fs::create_dir_all(&dir).unwrap();
    for (w, ht) in [(1400.0, 860.0), (480.0, 860.0)] {
        let Ok(mut h) = Headless::new((w, ht), 1.0) else {
            eprintln!("skipped: no GPU");
            return;
        };
        h.step();
        let px = w as u32;
        let shot = |h: &mut Headless, tab: Option<usize>, name: &str| {
            if let Some(t) = tab {
                h.gui.shell.tab = t;
            }
            for _ in 0..40 {
                h.step();
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            std::fs::write(format!("{dir}/native-{px}-{name}.png"), h.png().unwrap()).unwrap();
        };
        // the assembly's Explode, then Esc: the parts back, the button off
        let d = scratch(&format!("shots{px}"));
        std::fs::write(d.join("p.fg"), PLATE).unwrap();
        let asm = d.join("two.fg");
        std::fs::write(
            &asm,
            "assembly\n\na = part(\"p.fg\", ground: true)\nb = part(\"p.fg\", ground: true, at: pose(at: (0, 0, 10)))\n",
        )
        .unwrap();
        h.gui.open(asm.to_str().unwrap());
        assert!(h.until(|g| settled(g) && g.fg_asm.is_some()));
        act(&mut h, Action::Fg(forge_render::shell::FgCmd::Explode));
        shot(&mut h, Some(3), "1a-explode-open");
        h.key(egui::Key::Escape);
        shot(&mut h, Some(3), "1b-esc-parts-back-button-off");
        // a part in perspective, Pan; then a second document: its own projection and tool shown
        open(&mut h, &format!("shots{px}"), "a", PLATE);
        open(&mut h, &format!("shots{px}"), "b", SHEET);
        h.gui.activate(1);
        h.until(settled);
        act(&mut h, Action::Parallel(false));
        act(&mut h, Action::Tool(NavTool::Pan));
        shot(&mut h, Some(3), "2a-perspective-pan");
        h.gui.activate(2);
        h.until(settled);
        shot(&mut h, Some(3), "2b-other-document-its-own-tool");
        // the Machine Builder opened over a, closed over b: b shows its own part
        h.gui.activate(1);
        h.until(settled);
        enter(&mut h, EnvId::MachineBuilder);
        h.gui.activate(2);
        assert!(h.until(|g| g.shell.env == Some(EnvId::MachineBuilder)));
        finish(&mut h);
        shot(&mut h, Some(0), "3-machine-builder-closed-over-b-b-part");
        // a dialog open: the Environments tiles off, saying why
        h.gui.fg_open_tool("fillet");
        assert!(h.until(|g| g.shell.fg.as_ref().is_some_and(|f| f.tool.is_some())));
        shot(
            &mut h,
            Some(forge_render::shell::env::ENV_TAB),
            "4-environments-off-dialog-open",
        );
    }
}

#[test]
fn finish_gives_the_design_its_camera_back() {
    let Some(mut h) = headless() else { return };
    open(&mut h, "cam", "p", PLATE);
    // the design looked at from straight above, unlike any environment's framing
    let mut c = h.gui.view.as_ref().unwrap().nav.camera;
    c.yaw = 0.3;
    c.pitch = 80f32.to_radians();
    h.gui.view.as_mut().unwrap().nav.camera = c;
    h.step();
    let want = h.gui.view.as_ref().unwrap().nav.camera;
    let near = |g: &Gui| {
        let k = g.view.as_ref().unwrap().nav.camera;
        (k.yaw - want.yaw).abs() < 1e-3 && (k.pitch - want.pitch).abs() < 1e-3
    };
    for id in [EnvId::Thermoform, EnvId::RenderStudio, EnvId::MachineBuilder] {
        enter(&mut h, id);
        // the environment frames its subject from its own view (STANDARD §2)
        assert!(h.until(|g| !near(g)), "{id:?} framed its subject");
        finish(&mut h);
        assert!(h.until(near), "back from {id:?}: the design's camera");
    }
}

#[test]
fn render_studio_left_through_a_document_switch_gives_the_colours_back() {
    let Some(mut h) = headless() else { return };
    open(&mut h, "studio", "a", PLATE);
    let a = snap(&mut h).tints;
    enter(&mut h, EnvId::RenderStudio);
    assert!(
        h.until(|g| g.view.as_ref().is_some_and(|v| v
            .scene
            .placements
            .iter()
            .map(|p| p.tint.map(f32::to_bits))
            .collect::<Vec<_>>()
            != a)),
        "the Studio's looks on the view"
    );
    // away to another document and back, still in the Studio, then Finish
    open(&mut h, "studio", "b", PLATE);
    h.gui.activate(0);
    assert!(h.until(|g| g.shell.env == Some(EnvId::RenderStudio)));
    for _ in 0..10 {
        h.step();
    }
    finish(&mut h);
    assert!(
        h.until(|g| g.view.as_ref().is_some_and(|v| v
            .scene
            .placements
            .iter()
            .map(|p| p.tint.map(f32::to_bits))
            .collect::<Vec<_>>()
            == a)),
        "the design's own colours back: {:?} vs {a:?}",
        snap(&mut h).tints
    );
}
