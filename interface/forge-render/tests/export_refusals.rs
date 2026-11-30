//! Export refusals in the app (research/kernel-audit/export-integrity.md): a part whose build
//! failed, or that is not a valid solid, exports nothing from any of the app's export commands.
//! The refusal is shown: the status says "Not exported" and why, never "Exported" or "Wrote".
//! The Issues window opens on the failed feature's error, its fixes as buttons there, and a fix
//! clicked makes the part build. No file is written. Headless: without a GPU adapter each test
//! says so and stops.

use forge_render::gui::{Gui, Headless};
use forge_render::shell::FgCmd;
use std::path::{Path, PathBuf};

const REPO: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");

/// Two bores of one size crossing, a round on the first's edges: the kernel refuses the round
/// (they touch tangent, the round shrinks to nothing), with DeleteFeature as its fix.
const CROSSING: &str = r#"shared L = 40
shared t = 20
param h1.d = 8
param h2.d = 8
param round.r = 2

sketch plan(on: xy) {
  outline = rect(corner: (0, 0), size: (L, L))
}
base = extrude(plan, t)
sketch s1(on: base.side(plan.outline[0])) {
  p = pt(L / 2, t / 2)
}
h1 = hole(at: s1.p, d: d, depth: thru)
sketch s2(on: base.side(plan.outline[1])) {
  p = pt(L / 2, t / 2)
}
h2 = hole(at: s2.p, d: d, depth: thru)
round = fillet(edges(of: h1, crease: "convex"), r)
"#;

/// An expectation no part meets: the build fails after every feature built.
const FAILS: &str = "\nshared wrong = 1\nexpect volume = wrong +- 1%\n";

fn ready(g: &Gui) -> bool {
    g.view.is_some()
        && g.fg
            .as_ref()
            .is_some_and(|s| s.done == s.seq && s.whole >= s.changed)
        && g.last_built.as_ref().is_some_and(|b| b.checked)
}

fn settle(h: &mut Headless) {
    let t = std::time::Instant::now();
    while t.elapsed().as_secs_f64() < 60.0 {
        if h.until(ready) {
            break;
        }
    }
    assert!(ready(&h.gui), "never ready: {}", h.gui.shell.status);
    for _ in 0..4 {
        h.step();
    }
}

/// A scratch folder holding `files` (name, text); the first opened in the app.
fn open(tag: &str, files: &[(&str, String)]) -> Option<(Headless, PathBuf)> {
    let dir = std::env::temp_dir().join(format!("fg-export-refusals-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    for (name, text) in files {
        std::fs::write(dir.join(name), text).unwrap();
    }
    let file = dir.join(files[0].0);
    let _ = std::fs::remove_file(forge_lang::undo::log_path(&file));
    let mut h = match Headless::new((1500.0, 1000.0), 1.0) {
        Ok(h) => h,
        Err(e) => {
            eprintln!("skipped: {e}");
            return None;
        }
    };
    h.step();
    h.gui.open(file.to_str().unwrap());
    settle(&mut h);
    Some((h, file))
}

fn names(dir: &Path) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|n| !n.starts_with('.'))
        .collect();
    v.sort();
    v
}

/// The refusal as shown: said, never as a success, and the Issues window up on an error.
fn shown_refused(h: &mut Headless, said: &str) {
    assert!(
        said.starts_with("Not exported") || said.starts_with("Not written"),
        "{said}"
    );
    assert!(
        !said.contains("Exported ") && !said.starts_with("Wrote"),
        "{said}"
    );
    for _ in 0..4 {
        h.step();
    }
    let fg = h.gui.shell.fg.as_ref().unwrap();
    assert!(fg.issues_list, "the Issues window is not up: {said}");
    assert!(h.gui.shell.place("fg:issue:0").is_some(), "no issue listed");
}

#[test]
fn a_refused_mesh_export_shows_the_failed_feature_with_its_fix_as_a_button() {
    let Some((mut h, file)) = open("mesh", &[("cross.fg", CROSSING.to_string())]) else {
        return;
    };
    let dir = file.parent().unwrap().to_path_buf();
    let before = names(&dir);
    // File > Export STL/3MF/OBJ: what the host runs off the window's thread, then hands back
    let src = std::fs::read_to_string(&file).unwrap();
    for f in [
        forge_lang::meshfile::Format::Stl,
        forge_lang::meshfile::Format::ThreeMf,
        forge_lang::meshfile::Format::Obj,
    ] {
        let out = dir.join(format!("cross.{}", f.ext()));
        let e = forge_render::fg::export_mesh(&src, file.to_str(), &out, f).expect_err("refused");
        assert!(e.contains("round"), "{e}");
        h.gui.export_said(format!("Not exported: {e}"));
        let said = h.gui.shell.status.clone();
        shown_refused(&mut h, &said);
        assert_eq!(names(&dir), before, "{f:?} wrote a file");
    }
    // the round's error, its fix (the part without the round) a button: clicked, the part builds
    let fg = h.gui.shell.fg.as_ref().unwrap();
    let k = fg
        .issues
        .iter()
        .position(|i| i.feature.as_deref() == Some("round") && !i.fixes.is_empty())
        .expect("the round's error, with a fix");
    let button = format!("fg:fix:{k}:0");
    assert!(h.gui.shell.place(&button).is_some(), "no fix button {button}");
    assert!(h.click(&button), "{button}");
    h.step();
    settle(&mut h);
    let b = h.gui.last_built.as_ref().unwrap();
    assert!(b.ok, "the fix did not build: {:?}", b.issues);
    assert!(b.measure.as_ref().is_some_and(|m| m.problems == 0));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_failed_sheet_parts_flat_pattern_is_not_written() {
    let l = std::fs::read_to_string(Path::new(REPO).join("interface/forge-lang/parts/sheet/l.fg")).unwrap();
    let Some((mut h, file)) = open("sheet", &[("l.fg", format!("{l}{FAILS}"))]) else {
        return;
    };
    let dir = file.parent().unwrap().to_path_buf();
    let before = names(&dir);
    for ext in ["dxf", "dwg"] {
        let c = forge_render::shell::sheet::DxfChoice::new("base", format!("l.{ext}"));
        let e = h.gui.sheet_write_dxf(&c).expect_err("refused");
        assert!(e.contains("did not build"), "{e}");
        let said = h.gui.shell.status.clone();
        shown_refused(&mut h, &said);
        assert_eq!(names(&dir), before, "{ext} written");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_failed_weldments_cut_list_is_not_written() {
    let text = format!(
        "shared W = 600\nshared D = 400\nsketch lay(on: xy) {{\n  r = rect(corner: (0, 0), size: (W, D))\n}}\nframe1 = members(lay.r, section: \"SHS 30x30x3\"){FAILS}"
    );
    let Some((mut h, file)) = open("weld", &[("frame.fg", text)]) else {
        return;
    };
    let dir = file.parent().unwrap().to_path_buf();
    let before = names(&dir);
    h.gui
        .shell
        .out
        .push(forge_render::shell::Action::Fg(FgCmd::CutList));
    for _ in 0..4 {
        h.step();
    }
    assert!(h.click("weld:cutlist:export"), "no Export on the cut list");
    h.step();
    let said = h.gui.shell.status.clone();
    shown_refused(&mut h, &said);
    assert_eq!(names(&dir), before, "the cut list was written");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_failed_thermoforms_exports_are_not_written() {
    let thermo = Path::new(REPO).join("examples/thermoform");
    let tray = std::fs::read_to_string(thermo.join("tray.fg")).unwrap();
    let Some((mut h, file)) = open("thermo", &[("tray.fg", format!("{tray}{FAILS}"))]) else {
        return;
    };
    let dir = file.parent().unwrap().to_path_buf();
    let before = names(&dir);
    use forge_render::shell::thermo_ui::Export;
    for e in [
        Export::MouldStep,
        Export::MouldStl,
        Export::TrimDxf,
        Export::ThicknessCsv,
    ] {
        h.gui.shell.fg.as_mut().unwrap().thermo.want_export = Some(("part".into(), e));
        h.step();
        let said = h.gui.shell.status.clone();
        shown_refused(&mut h, &said);
        assert_eq!(names(&dir), before, "{e:?} written");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_drawing_of_a_failed_part_exports_no_sheet() {
    // a feature the kernel refuses (a round larger than the plate): a drawing builds its model
    // for its shape (expects and checks are the part's own report), and a failed feature fails it
    let part = "sketch plan(on: xy) {\n  outline = rect(corner: (0, 0), size: (60, 30))\n}\nbase = extrude(plan, 6)\nshared big = 50\nround = fillet(edges(of: base), big)\n";
    let drawing = "drawing\nm = part(\"plate.fg\")\ns1 = sheet(\"A4\", standard: \"ASME\", title: \"PLATE\")\nfront = base_view(m, sheet: s1, dir: \"front\", scale: 1, at: (74.25, 79.8))\n";
    let dir = std::env::temp_dir().join(format!("fg-export-refusals-{}-drawing", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("plate.fg"), part).unwrap();
    let file = dir.join("plate_dwg.fg");
    std::fs::write(&file, drawing).unwrap();
    let Ok(mut h) = Headless::new((1280.0, 800.0), 1.0) else {
        eprintln!("no GPU adapter: skipped");
        return;
    };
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
    let before = names(&dir);
    use forge_render::shell::drawing::DwgCmd;
    for c in [DwgCmd::ExportPdf, DwgCmd::ExportDxf, DwgCmd::ExportDwg] {
        let d = h.gui.shell.drawing.as_mut().unwrap();
        d.start(c);
        assert!(d.message.starts_with("Not exported"), "{c:?}: {}", d.message);
        assert_eq!(names(&dir), before, "{c:?} wrote a sheet");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_robot_whose_part_failed_writes_no_urdf() {
    let robot = Path::new(REPO).join("examples/robot");
    let dir = std::env::temp_dir().join(format!("fg-export-refusals-{}-robot", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    for e in std::fs::read_dir(&robot).unwrap().flatten() {
        if e.path().is_file() {
            std::fs::copy(e.path(), dir.join(e.file_name())).unwrap();
        }
    }
    // the robot's source assembly with an expectation it fails
    let arm = dir.join("arm2.fg");
    let text = std::fs::read_to_string(&arm).unwrap();
    std::fs::write(&arm, format!("{text}{FAILS}")).unwrap();
    let before = names(&dir);
    let said = forge_render::gui::gui_robot::robot_write(dir.join("arm2_robot.fg").to_str().unwrap());
    assert!(said.starts_with("not exported"), "{said}");
    assert_eq!(names(&dir), before, "a URDF folder was written");
    let _ = std::fs::remove_dir_all(&dir);
}
