//! The Inspect tools in the app, headless: Measure reads what's picked on the exact body, the
//! section's planes reach the renderer, the Physical tab's mass is the part's, a property typed
//! is an op on the file, and the Material Browser's Assign sets the part's material. GPU tests:
//! skipped where there is none.

use forge_render::gui::{Gui, Headless};
use forge_render::render::Entity;
use forge_render::shell::Action;
use forge_render::shell::inspect::{InspectCmd, SectionKind};

const BLOCK: &str = "properties(part_number: \"T-1\", material: \"6061-T6\")
shared a = 40
shared b = 20
shared c = 10
sketch plan(on: xy) {
  outline = rect(corner: (0, 0), size: (a, b))
}
block = extrude(plan, c)
";

fn ready(g: &Gui) -> bool {
    g.view.is_some()
        && g.fg
            .as_ref()
            .is_some_and(|s| s.done == s.seq && s.whole >= s.changed)
}

fn open(tag: &str) -> Option<(Headless, std::path::PathBuf)> {
    let dir = std::env::temp_dir().join(format!("fg-inspect-{}-{tag}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("block.fg");
    std::fs::write(&file, BLOCK).unwrap();
    let mut h = match Headless::new((1300.0, 900.0), 1.0) {
        Ok(h) => h,
        Err(e) => {
            eprintln!("skipped: {e}");
            return None;
        }
    };
    h.step();
    h.gui.open(file.to_str().unwrap());
    assert!(h.until(ready), "never ready: {}", h.gui.shell.status);
    for _ in 0..3 {
        h.step();
    }
    Some((h, file))
}

// no key ever ran Measure: the only keys were matched by hand in the window's event loop, M not
// among them; now the shortcut table runs it, in the app and headless alike
#[test]
fn m_opens_measure_and_settings_units_are_what_it_reads_in() {
    let Some((mut h, _)) = open("m-key") else { return };
    assert!(h.gui.shell.inspect.measure.is_none());
    h.key(egui::Key::M);
    h.step();
    h.step();
    let m = h.gui.shell.inspect.measure.as_ref().expect("M opens Measure");
    assert!(!m.wall);
    assert_eq!(m.unit, "mm");
    // Manage > Settings > Units: inches, radians, two places
    h.gui.shell.tab = 4;
    h.step();
    assert!(h.click("tool:Settings"));
    h.step();
    assert!(h.gui.shell.prefs.open);
    for _ in 0..3 {
        h.step();
    }
    assert!(h.click("settings:tab:Units"));
    h.step();
    for name in ["settings:length:in", "settings:angle:rad", "settings:decimals:2"] {
        assert!(h.click(name), "{name}");
        h.step();
    }
    h.step();
    assert_eq!(h.gui.shell.units, "in");
    let m = h.gui.shell.inspect.measure.as_ref().unwrap();
    assert_eq!((m.unit, m.angle, m.precision), ("in", "rad", 2));
    assert!(h.gui.shell.fg.as_ref().unwrap().refused.is_none());
    assert_eq!(
        forge_render::shell::inspect::shown(
            forge_agent::measure::Quantity::Length,
            25.4,
            (m.unit, m.angle),
            2
        ),
        "1.00 in"
    );
    // M again closes it, as its ribbon button does; a key moved in Settings runs it from there.
    // Settings is Home's page (research/hosted/HOME.md §6): closed, the part again
    h.gui.shell.prefs.open = false;
    h.step();
    h.step();
    assert!(!h.gui.shell.home_active());
    h.key(egui::Key::M);
    h.step();
    assert!(h.gui.shell.inspect.measure.is_none());
    h.gui.shell.prefs.open = true;
    h.step();
    h.step();
    assert!(h.click("settings:tab:Keyboard"));
    h.step();
    assert!(h.click("settings:key:measure"));
    h.step();
    h.key_with(egui::Key::M, egui::Modifiers::SHIFT);
    h.step();
    h.step();
    h.gui.shell.prefs.open = false;
    h.step();
    h.step();
    h.key(egui::Key::M);
    h.step();
    assert!(
        h.gui.shell.inspect.measure.is_none(),
        "plain M no longer measures"
    );
    h.key_with(egui::Key::M, egui::Modifiers::SHIFT);
    h.step();
    assert!(h.gui.shell.inspect.measure.is_some());
}

#[test]
fn measure_reads_a_picked_face_on_the_exact_body() {
    let Some((mut h, _)) = open("measure") else { return };
    h.gui.shell.out.push(Action::Inspect(InspectCmd::Measure));
    h.step();
    // the top face: the one whose area is 40 x 20
    let faces = h.gui.fg.as_ref().map_or(0, |_| 6);
    let mut found = false;
    for f in 0..faces {
        if let Some(m) = &mut h.gui.shell.inspect.measure {
            m.picks = vec![forge_render::shell::inspect::MPick::Ent(0, Entity::Face(f))];
        }
        h.until(|g| {
            g.shell
                .inspect
                .measure
                .as_ref()
                .is_some_and(|m| m.reading.is_some())
        });
        let m = h.gui.shell.inspect.measure.as_ref().unwrap();
        let r = m.reading.as_ref().unwrap().as_ref().unwrap();
        let area = r.get(forge_agent::measure::Quantity::Area).unwrap();
        assert!(!m.names.is_empty());
        if (area - 800.0).abs() < 1e-6 {
            found = true;
            break;
        }
    }
    assert!(found, "no face of 800 mm²");
    // the picks are what the view marks
    let v = h.gui.view.as_ref().unwrap();
    assert_eq!(v.nav.selected.len(), 1);
}

#[test]
fn a_section_reaches_the_renderer_and_ends() {
    let Some((mut h, _)) = open("section") else { return };
    h.gui.shell.out.push(Action::Inspect(InspectCmd::Section));
    h.step();
    h.step();
    let r = &h.gui.view.as_ref().unwrap().renderer;
    // the XZ plane through the block's middle, the near side cut away
    let s = r.section.expect("a plane");
    assert!((s[1] + 1.0).abs() < 1e-6 && (s[3] - 10.0).abs() < 1e-4, "{s:?}");
    assert!(r.section2.is_none() && !r.section_end);
    if let Some(c) = &mut h.gui.shell.inspect.cut {
        c.kind = SectionKind::Quarter;
    }
    h.step();
    h.step();
    let r = &h.gui.view.as_ref().unwrap().renderer;
    assert_eq!(r.section2.map(|x| x.1), Some(true));
    h.gui.shell.inspect.cut = None;
    h.step();
    h.step();
    assert!(h.gui.view.as_ref().unwrap().renderer.section.is_none());
}

#[test]
fn the_physical_tab_has_the_parts_mass_and_assign_changes_the_material() {
    let Some((mut h, file)) = open("physical") else {
        return;
    };
    h.gui.shell.out.push(Action::Inspect(InspectCmd::Mass));
    h.step();
    assert!(h.until(|g| g.shell.inspect.physical.is_some()));
    let p = h.gui.shell.inspect.physical.clone().unwrap().unwrap();
    let rho = forge_material::find("6061-T6").unwrap().density;
    assert!((p.mass.unwrap() - 8000.0 * rho * 1e-9).abs() < 1e-12);
    assert_eq!(h.gui.shell.inspect.doc.get("part_number"), Some("T-1"));
    // the browser's Assign: an op on the file, and the mass follows the new density
    h.gui.shell.inspect.props = None;
    h.gui.shell.out.push(Action::Inspect(InspectCmd::Materials));
    h.step();
    h.step();
    assert!(h.gui.shell.inspect.browser.is_some(), "the browser");
    assert!(h.click("materials:item:1018 cold drawn"), "no such row");
    h.step();
    assert!(h.click("materials:assign"), "no Assign button");
    h.step();
    let ok = h.until(|g| g.shell.inspect.doc.material.as_deref() == Some("1018 cold drawn") && ready(g));
    assert!(
        ok,
        "{:?} {:?} {}",
        h.gui.shell.inspect.doc.material,
        h.gui.shell.fg.as_ref().and_then(|f| f.refused.clone()),
        h.gui.shell.status
    );
    h.gui.shell.inspect.want_physical = true;
    h.step();
    let p = h.gui.shell.inspect.physical.clone().unwrap().unwrap();
    let steel = forge_material::find("1018 cold drawn").unwrap().density;
    assert!(
        (p.mass.unwrap() - 8000.0 * steel * 1e-9).abs() < 1e-12,
        "{:?}",
        p.mass
    );
    h.gui.fg_save();
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(text.contains("material: \"1018 cold drawn\""), "{text}");
}
