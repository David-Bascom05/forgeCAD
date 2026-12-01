//! The electronics/PCB audit's picture set: every example in the window, at the review sizes,
//! with the File menu, the checks and a narrow window. Pictures go to FORGE_UI_SHOTS when set;
//! without it the test only proves each document opens in its workspace.
use forge_render::gui::Headless;
use std::path::{Path, PathBuf};

fn base() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/electronics")
}

fn shot(h: &mut Headless, name: &str) {
    if let Some(out) = std::env::var_os("FORGE_UI_SHOTS") {
        std::fs::create_dir_all(&out).unwrap();
        for _ in 0..3 {
            h.step();
        }
        std::fs::write(Path::new(&out).join(format!("{name}.png")), h.png().unwrap()).unwrap();
    }
}

#[test]
fn audit_every_electronics_example() {
    if std::env::var_os("FORGE_AUDIT_ALL").is_none() {
        return;
    }
    let mut files: Vec<PathBuf> = Vec::new();
    fn walk(d: &Path, out: &mut Vec<PathBuf>) {
        for e in std::fs::read_dir(d).unwrap().flatten() {
            let p = e.path();
            if p.is_dir() {
                walk(&p, out);
            } else if p.extension().is_some_and(|x| x == "fg") {
                out.push(p);
            }
        }
    }
    walk(&base(), &mut files);
    files.sort();
    for (w, h_px, tag) in [(1400., 860., "1400"), (480., 800., "480")] {
        for f in &files {
            let Ok(mut h) = Headless::new((w, h_px), 1.) else {
                return;
            };
            h.gui.open(f.to_str().unwrap());
            h.step();
            let rel = f
                .strip_prefix(base())
                .unwrap()
                .to_string_lossy()
                .replace(['/', '.'], "-");
            eprintln!(
                "{rel} @{tag}: pcb={} sch={} fg={} status={}",
                h.gui.shell.pcb.is_some(),
                h.gui.shell.electronics.is_some(),
                h.gui.fg.is_some(),
                h.gui.shell.status
            );
            shot(&mut h, &format!("{tag}-{rel}"));
        }
    }
}

#[test]
fn audit_states() {
    let Ok(mut h) = Headless::new((1400., 860.), 1.) else {
        return;
    };
    shot(&mut h, "state-00-empty");
    // nothing open is Home (HOME.md §2): a new board from its New menu
    assert!(h.click("docs:new"));
    h.step();
    shot(&mut h, "state-01-new-menu-empty");
    assert!(h.click("docs:new:pcb"));
    assert!(h.until(|g| g.shell.pcb.is_some()));
    shot(&mut h, "state-02-new-pcb");
    assert!(h.click("file"));
    h.step();
    shot(&mut h, "state-03-file-menu-pcb");
    h.key(egui::Key::Escape);
    h.step();
    assert!(h.click("file"));
    assert!(h.click("file-menu:New Schematic"));
    assert!(h.until(|g| g.shell.electronics.is_some()));
    shot(&mut h, "state-04-new-schematic");
    h.gui
        .open(base().join("analog/sensor-interface.fg").to_str().unwrap());
    h.step();
    shot(&mut h, "state-05-schematic");
    for tab in ["Draw", "Inspect", "View", "Manage", "Schematic"] {
        let ok = h.click(&format!("tab:{tab}"));
        eprintln!("schematic tab {tab}: {ok}");
        if ok {
            shot(&mut h, &format!("state-06-schematic-tab-{tab}"));
        }
    }
    h.gui
        .open(base().join("fan-controller/fan-controller.fg").to_str().unwrap());
    h.step();
    shot(&mut h, "state-07-board");
    for tab in ["Inspect", "View", "Manage", "PCB Layout"] {
        let ok = h.click(&format!("tab:{tab}"));
        eprintln!("board tab {tab}: {ok}");
        if ok {
            shot(&mut h, &format!("state-08-board-tab-{tab}"));
        }
    }
    if h.click("pcb:panel:DRC") {
        shot(&mut h, "state-09-board-drc");
    }
    if h.click("tool:Route Track") {
        let v = h.gui.shell.view_rect;
        h.click_at(v.center().x - 30., v.center().y);
        h.click_at(v.center().x + 60., v.center().y - 10.);
        shot(&mut h, "state-10-board-routing");
    }
    h.key(egui::Key::Escape);
    // the documents strip: back to the part-less schematic tab, then a part
    shot(&mut h, "state-11-doc-strip");
    let part = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples");
    if let Some(p) = std::fs::read_dir(&part)
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .find(|p| p.extension().is_some_and(|x| x == "fg"))
    {
        h.gui.open(p.to_str().unwrap());
        h.until(|g| g.fg.as_ref().is_some_and(|s| s.done == s.seq));
        shot(&mut h, "state-12-part-after-board");
    }
}

#[test]
fn audit_narrow() {
    let Ok(mut h) = Headless::new((480., 800.), 1.) else {
        return;
    };
    h.gui
        .open(base().join("fan-controller/fan-controller.fg").to_str().unwrap());
    h.step();
    shot(&mut h, "narrow-board");
    h.gui
        .open(base().join("analog/sensor-interface.fg").to_str().unwrap());
    h.step();
    shot(&mut h, "narrow-schematic");
    if h.click("electronics:component:U1") {
        shot(&mut h, "narrow-schematic-selected");
    }
    let Ok(mut h) = Headless::new((1024., 700.), 1.) else {
        return;
    };
    h.gui
        .open(base().join("fan-controller/fan-controller.fg").to_str().unwrap());
    h.step();
    shot(&mut h, "1024-board");
}
