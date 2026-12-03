//! Electronics in the shared shell: File > New PCB, place, route, check, save, reopen; the
//! Manage tab (exports, the board's schematic, its 3D blank, Settings); the Issues chip; a
//! footprint library's refusal; and the narrow window. Every wait is on state, not a frame count.
//! FORGE_UI_SHOTS=DIR keeps the review pictures (research/ui-audit/electronics/).
use forge_render::gui::Headless;
use forge_render::shell::{Action, eda::Cmd};
use std::path::{Path, PathBuf};

fn examples() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/electronics")
}

fn shot(h: &mut Headless, name: &str) {
    if let Some(out) = std::env::var_os("FORGE_UI_SHOTS") {
        std::fs::create_dir_all(&out).unwrap();
        // a menu or popup fades in: shoot once it is whole (the picture only; no test waits on this)
        for _ in 0..8 {
            h.step();
        }
        std::fs::write(
            Path::new(&out).join(format!("native-{name}.png")),
            h.png().unwrap(),
        )
        .unwrap();
    }
}

/// A click on a placed control, typing into it.
fn type_into(h: &mut Headless, name: &str, text: &str) {
    assert!(h.click(name), "no {name}");
    h.step();
    h.key_with(egui::Key::A, egui::Modifiers::COMMAND);
    h.text(text);
    h.step();
}

/// A click whose action goes to the host (a file dialog, a download): the actions it asked for.
fn click_host(h: &mut Headless, name: &str) -> Vec<Action> {
    let r = h.placed(name).unwrap_or_else(|| panic!("no {name}"));
    h.move_to(r.center().x, r.center().y);
    h.step();
    h.button(true);
    let mut host = h.step().host;
    h.button(false);
    host.extend(h.step().host);
    host
}

fn scratch(tag: &str) -> PathBuf {
    let dir = forge_dirs::temp_dir().join(format!("forge-eda-{tag}-{}", forge_dirs::process_id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("footprints")).unwrap();
    dir
}

#[test]
fn new_pcb_place_route_check_save_reopen() {
    let Ok(mut h) = Headless::new((1400., 860.), 1.) else {
        eprintln!("No GPU adapter");
        return;
    };
    let dir = scratch("new");
    std::fs::copy(
        examples().join("footprints/filter-bank.fg"),
        dir.join("footprints/filter-bank.fg"),
    )
    .unwrap();
    // nothing open is Home (HOME.md §2): its New > PCB, the board in its own document tab, then
    // the File menu its exports
    assert!(h.click("docs:new"));
    assert!(h.placed("docs:new:pcb").is_some());
    assert!(h.placed("docs:new:schematic").is_some());
    assert!(h.click("docs:new:pcb"));
    assert!(h.until(|g| g.shell.pcb.is_some()));
    assert!(h.click("file"));
    assert!(
        h.placed(&format!("file-menu:{}", Cmd::ExportFabrication.label()))
            .is_some()
    );
    // the part's meshes aren't offered for a board (they were off, "for want of a part")
    assert!(h.gui.shell.place("file-menu:Export STL…").is_none());
    shot(&mut h, "01-file-menu-board");
    // Esc closes the menu, not the board's tool
    h.key(egui::Key::Escape);
    assert!(h.until(|g| !g.shell.file_menu));
    let path = dir.join("board.fg");
    h.gui.save_as(path.to_str().unwrap());
    assert!(path.exists(), "{}", h.gui.shell.status);

    // place: link the library, a net, the footprint, its reference and pads, then a click
    assert!(h.click("tool:Place Footprint"));
    h.step();
    type_into(&mut h, "pcb:library-path", "footprints/filter-bank.fg");
    assert!(h.click("pcb:link"));
    assert!(h.until(|g| g.shell.pcb.as_ref().unwrap().text().contains("library(file:")));
    type_into(&mut h, "pcb:new-net", "VIN");
    assert!(h.click("pcb:add-net"));
    assert!(h.until(|g| g.shell.pcb.as_ref().unwrap().text().contains("\"VIN\"")));
    assert!(h.click("pcb:package"));
    assert!(h.until(|g| g.shell.place("pcb:footprint:lib1.chip0805").is_some()));
    let fp = h
        .gui
        .shell
        .places
        .iter()
        .map(|(k, _)| k.clone())
        .find(|k| k.starts_with("pcb:footprint:") && k.ends_with("chip0805"))
        .expect("the library's chip0805 offered");
    assert!(h.click(&fp));
    h.step();
    type_into(&mut h, "pcb:reference", "R1");
    for pad in ["1", "2"] {
        assert!(h.click(&format!("pcb:pad:{pad}")), "pad {pad}");
        let key = format!("pcb:pad-net:{pad}:");
        assert!(h.until(|g| g.shell.places.iter().any(|(k, _)| k.starts_with(&key))));
        let net = h
            .gui
            .shell
            .places
            .iter()
            .map(|(k, _)| k.clone())
            .find(|k| k.starts_with(&format!("pcb:pad-net:{pad}:")))
            .expect("a net offered");
        assert!(h.click(&net));
        h.step();
    }
    let v = h.gui.shell.view_rect;
    h.click_at(v.center().x, v.center().y);
    assert!(
        h.until(|g| g.shell.pcb.as_ref().unwrap().counts().0 == 1),
        "{}",
        h.gui.shell.status
    );
    // the browser lists it, by reference
    assert!(h.click("pcb:browser:Footprints"));
    assert!(
        h.placed("pcb:component:part1").is_some()
            || h.gui
                .shell
                .places
                .iter()
                .any(|(k, _)| k.starts_with("pcb:component:"))
    );
    shot(&mut h, "02-board-placed");

    // route: the net, two points, Enter
    assert!(h.click("tool:Route Track"));
    h.step();
    let v = h.gui.shell.view_rect;
    h.click_at(v.center().x - 60., v.center().y + 40.);
    h.click_at(v.center().x + 60., v.center().y + 40.);
    h.key(egui::Key::Enter);
    assert!(
        h.until(|g| g.shell.pcb.as_ref().unwrap().counts().1 == 1),
        "{}",
        h.gui.shell.status
    );

    // check: the Issues chip opens the findings
    assert!(h.click("eda:issues"));
    assert!(h.until(|g| g.shell.pcb.as_ref().unwrap().checks_shown()));
    shot(&mut h, "03-board-checks");

    // save, reopen in a fresh window: what was placed and routed is there
    h.gui.fg_save();
    assert!(h.until(|g| !g.shell.pcb.as_ref().unwrap().dirty()));
    let Ok(mut again) = Headless::new((1400., 860.), 1.) else {
        return;
    };
    again.gui.open(path.to_str().unwrap());
    assert!(
        again.until(|g| g.shell.pcb.is_some()),
        "{}",
        again.gui.shell.status
    );
    assert_eq!(again.gui.shell.pcb.as_ref().unwrap().counts(), (1, 1));
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn manage_tab_exports_links_and_settings() {
    let Ok(mut h) = Headless::new((1400., 860.), 1.) else {
        return;
    };
    let dir = scratch("manage");
    h.gui.open(
        examples()
            .join("fan-controller/fan-controller.fg")
            .to_str()
            .unwrap(),
    );
    assert!(
        h.until(|g| g.shell.pcb.is_some() && g.shell.place("tab:PCB Layout").is_some()),
        "{}",
        h.gui.shell.status
    );
    // the shell's tabs: Manage is there as in a part
    assert!(h.click("tab:Manage"));
    assert!(h.until(|g| g.shell.place("tool:Fabrication Files").is_some()));
    for t in [
        "tool:Save",
        "tool:Open",
        "tool:Settings",
        "tool:Open Schematic",
        "tool:Board as 3D Part",
    ] {
        assert!(h.placed(t).is_some(), "{t}");
    }
    shot(&mut h, "04-board-manage");
    // the export goes to the host's dialog; the bytes are the kernel's fabrication package
    let host = click_host(&mut h, "tool:Fabrication Files");
    assert!(host.contains(&Action::Eda(Cmd::ExportFabrication)), "{host:?}");
    let zip = dir.join("fab.zip");
    h.gui.eda_export_to(Cmd::ExportFabrication, zip.to_str().unwrap());
    assert!(h.gui.shell.status.starts_with("Wrote "), "{}", h.gui.shell.status);
    let bytes = std::fs::read(&zip).unwrap();
    assert!(bytes.starts_with(b"PK"), "a zip");
    assert!(h.gui.shell.status.contains("Gerber"));

    // the board's 3D blank: a new part document whose text builds
    assert!(h.click("tool:Board as 3D Part"));
    assert!(h.until(|g| g.fg.is_some() && g.shell.pcb.is_none()));
    assert!(h.settle_worker());
    let src = h.gui.fg.as_ref().unwrap().src.clone();
    assert!(src.contains("board = extrude(outline, t)"), "{src}");
    assert!(h.gui.shell.name.ends_with("-blank.fg"));
    shot(&mut h, "05-board-as-part");

    // back to the board by its document tab, then its schematic
    assert!(
        h.click("doc:tab:fan-controller.fg") || {
            h.gui.open(
                examples()
                    .join("fan-controller/fan-controller.fg")
                    .to_str()
                    .unwrap(),
            );
            true
        }
    );
    assert!(h.until(|g| g.shell.pcb.is_some() && g.shell.place("tab:PCB Layout").is_some()));
    assert!(h.click("tab:Manage"));
    assert!(h.until(|g| g.shell.place("tool:Open Schematic").is_some()));
    assert!(h.click("tool:Open Schematic"));
    assert!(
        h.until(|g| g.shell.electronics.is_some()),
        "{}",
        h.gui.shell.status
    );
    assert_eq!(h.gui.shell.name, "controller.fg");
    // the schematic's own tabs drawn before one is clicked (the board's were where they stood)
    assert!(h.until(|g| g.shell.place("tab:Draw").is_some()));
    // a schematic's Manage: its PDF, and Settings
    assert!(h.click("tab:Manage"));
    h.step();
    assert!(h.placed("tool:PDF").is_some());
    let host = click_host(&mut h, "tool:PDF");
    assert!(host.contains(&Action::Eda(Cmd::ExportPdf)), "{host:?}");
    let pdf = dir.join("sheets.pdf");
    h.gui.eda_export_to(Cmd::ExportPdf, pdf.to_str().unwrap());
    assert!(
        std::fs::read(&pdf).unwrap().starts_with(b"%PDF"),
        "{}",
        h.gui.shell.status
    );
    shot(&mut h, "06-schematic-manage");
    assert!(h.click("tool:Settings"));
    assert!(h.until(|g| g.shell.prefs.open));
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn schematic_issues_chip_and_grid_strip() {
    let Ok(mut h) = Headless::new((1400., 860.), 1.) else {
        return;
    };
    h.gui
        .open(examples().join("analog/sensor-interface.fg").to_str().unwrap());
    assert!(h.until(|g| g.shell.electronics.is_some()));
    // the grid strip whole, inside the window above the document tabs
    let grid = h.placed("electronics:grid").expect("grid control");
    assert!(grid.bottom() <= h.gui.shell.view_rect.bottom() + 32.0);
    shot(&mut h, "07-schematic");
    assert!(h.click("eda:issues"));
    assert!(h.until(|g| g.shell.electronics.as_ref().unwrap().checks_shown()));
    shot(&mut h, "08-schematic-checks");
}

#[test]
fn footprint_library_is_refused_with_words() {
    let Ok(mut h) = Headless::new((1400., 860.), 1.) else {
        return;
    };
    h.gui
        .open(examples().join("footprints/filter-bank.fg").to_str().unwrap());
    h.step();
    assert!(h.gui.fg.is_none() && h.gui.shell.pcb.is_none());
    assert!(
        h.gui.shell.status.contains("footprint library"),
        "{}",
        h.gui.shell.status
    );
    shot(&mut h, "09-footprint-library");
}

#[test]
fn narrow_board_reaches_its_column() {
    let Ok(mut h) = Headless::new((480., 800.), 1.) else {
        return;
    };
    h.gui.open(examples().join("filter-bank.fg").to_str().unwrap());
    assert!(h.until(|g| g.shell.pcb.is_some()));
    shot(&mut h, "10-narrow-board");
    assert!(h.click("pcb:properties"));
    assert!(h.click("pcb:narrow-browser"));
    assert!(h.until(|g| g.shell.place("pcb:browser:Footprints").is_some()));
    shot(&mut h, "11-narrow-board-column");
    assert!(h.click("pcb:back"));
    assert!(h.until(|g| g.shell.place("pcb:properties").is_some()));
    // Manage reachable at 480 too (behind » if it doesn't fit)
    assert!(h.click("tab:Manage") || h.click("tabs:more"));
}
