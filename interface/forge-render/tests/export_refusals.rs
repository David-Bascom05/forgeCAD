//! Export refusals in the app (research/kernel-audit/export-integrity.md). A part whose build
//! failed, or that isn't a valid solid, exports nothing from any of the app's export commands, and
//! the refusal is shown:
//! - the status says "Not exported" and why, never "Exported" or "Wrote";
//! - the Issues window opens on the failed feature's error, with its fixes as buttons; a fix
//!   clicked makes the part build, and the export then succeeds;
//! - no file is written.
//!
//! A drawing of a part whose expect fails is made, with expects off, and says so.
//!
//! Headless: without a GPU adapter each test says so and stops. `FORGE_UI_SHOTS=DIR` keeps a
//! picture of each step (the set in research/ui-audit/export-refusals/).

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

/// A part that builds an invalid solid today: a round whose spring runs tangent to a hole's rim
/// (research/fillets/conic/LEFT.md), FaceWrongSide.
const INVALID: &str = "research/fillets/conic/repro/spring_touches_hole.fg";

/// An expectation no part meets: the build fails after every feature built.
const FAILS: &str = "\nshared wrong = 1\nexpect volume = wrong +- 1%\n";

/// The two sizes the shots are taken at: the desktop's, and a narrow 480 px window.
const WIDE: (f32, f32) = (1500.0, 1000.0);
const NARROW: (f32, f32) = (480.0, 800.0);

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

/// A picture of the app as it is, to FORGE_UI_SHOTS/NAME.png.
fn shot(h: &mut Headless, name: &str) {
    let Ok(dir) = std::env::var("FORGE_UI_SHOTS") else {
        return;
    };
    // windows fade in: the picture once they're done
    for _ in 0..12 {
        h.step();
    }
    std::fs::create_dir_all(&dir).unwrap();
    if let Ok(png) = h.png() {
        std::fs::write(Path::new(&dir).join(format!("{name}.png")), png).unwrap();
    }
}

fn scratch(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("fg-export-refusals-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// A scratch folder holding `files` (name, text); the first opened in the app at `size`.
fn open(tag: &str, size: (f32, f32), files: &[(&str, String)]) -> Option<(Headless, PathBuf)> {
    let dir = scratch(tag);
    for (name, text) in files {
        std::fs::write(dir.join(name), text).unwrap();
    }
    let file = dir.join(files[0].0);
    let _ = std::fs::remove_file(forge_lang::undo::log_path(&file));
    let mut h = match Headless::new(size, 1.0) {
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
    assert!(said.starts_with("Not exported"), "{said}");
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

/// File > Export STL as the host runs it (off the window's thread), its reply handed back.
fn export_stl(h: &mut Headless, file: &Path) -> Result<String, String> {
    // the app's text, as the host takes it (`Action::ExportMesh`): an edit not yet saved too
    let src = h.gui.fg.as_ref().expect("a part open").src.clone();
    let out = file.with_extension("stl");
    let got = forge_render::fg::export_mesh(&src, file.to_str(), &out, forge_lang::meshfile::Format::Stl);
    let said = got.clone().unwrap_or_else(|e| format!("Not exported: {e}"));
    h.gui.export_said(said);
    got
}

/// Shots 1 and 2: File > Export STL refused on a part that didn't build, the Issues window up
/// with the fix as a button; the fix clicked, the part builds and the export succeeds.
fn failed_build_then_fixed(size: (f32, f32), tag: &str) {
    // its own folder: the invalid-solid tests run beside it with the same size tags
    let Some((mut h, file)) = open(
        &format!("refused-{tag}"),
        size,
        &[("cross.fg", CROSSING.to_string())],
    ) else {
        return;
    };
    let dir = file.parent().unwrap().to_path_buf();
    let before = names(&dir);
    let e = export_stl(&mut h, &file).expect_err("refused");
    assert!(e.contains("didn't build") && e.contains("round"), "{e}");
    let said = h.gui.shell.status.clone();
    // said once, in a sentence; the exporter's whole chain on the line's hover
    assert_eq!(
        said,
        "Not exported: round didn't build. The round shrinks to nothing where the edge's two faces \
         turn tangent (as where two bores of one size cross); see Issues."
    );
    assert!(
        h.gui
            .shell
            .status_detail
            .as_ref()
            .is_some_and(|(l, d)| *l == said && d.contains("the kernel refused it")),
        "{:?}",
        h.gui.shell.status_detail
    );
    shown_refused(&mut h, &said);
    assert_eq!(names(&dir), before, "a file was written");
    shot(&mut h, &format!("1-stl-refused-{tag}"));
    if size == NARROW {
        return;
    }
    // the other mesh formats refuse the same way
    let src = std::fs::read_to_string(&file).unwrap();
    for f in [
        forge_lang::meshfile::Format::ThreeMf,
        forge_lang::meshfile::Format::Obj,
    ] {
        let out = dir.join(format!("cross.{}", f.ext()));
        assert!(forge_render::fg::export_mesh(&src, file.to_str(), &out, f).is_err());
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
    // and now the export succeeds
    let said = export_stl(&mut h, &file).expect("exports");
    assert!(said.starts_with("Exported"), "{said}");
    assert!(file.with_extension("stl").is_file());
    if let Some(fg) = &mut h.gui.shell.fg {
        fg.issues_list = false;
    }
    shot(&mut h, &format!("2-stl-after-fix-{tag}"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_refused_mesh_export_shows_the_failed_feature_with_its_fix_as_a_button() {
    failed_build_then_fixed(WIDE, "wide");
}

#[test]
fn a_refused_mesh_export_at_480_px() {
    failed_build_then_fixed(NARROW, "480");
}

/// Shot 3: a part that builds an invalid solid. The banner says the build failed and the issue
/// row names the check problem; File > Export STL is refused with the Issues window up.
fn invalid_solid(size: (f32, f32), tag: &str) {
    let text = std::fs::read_to_string(Path::new(REPO).join(INVALID)).unwrap();
    let Some((mut h, file)) = open(&format!("invalid-{tag}"), size, &[("spring.fg", text)]) else {
        return;
    };
    let dir = file.parent().unwrap().to_path_buf();
    let before = names(&dir);
    let fg = h.gui.shell.fg.as_ref().unwrap();
    let k = fg
        .issues
        .iter()
        .position(|i| i.kind == "InvalidSolid")
        .unwrap_or_else(|| {
            panic!(
                "no InvalidSolid issue: {:?}",
                fg.issues.iter().map(|i| &i.text).collect::<Vec<_>>()
            )
        });
    // in plain words, the check's kind on the issue's chip; no automatic fix, and it says so
    assert_eq!(
        fg.issues[k].text,
        "A face of plate lies on the wrong side of its boundary (where plate meets round); it won't \
         export. No automatic fix: edit round or plate"
    );
    assert!(fg.summary.starts_with("Not a valid solid"), "{}", fg.summary);
    // the view's banner: Build failed
    assert!(
        h.gui.shell.place("build-banner").is_some(),
        "no Build failed banner"
    );
    shot(&mut h, &format!("3a-invalid-banner-{tag}"));
    let e = export_stl(&mut h, &file).expect_err("refused");
    assert!(e.contains("isn't a valid solid"), "{e}");
    let said = h.gui.shell.status.clone();
    assert_eq!(
        said,
        "Not exported: plate isn't a valid solid. A face of plate lies on the wrong side of its \
         boundary (where plate meets round); see Issues."
    );
    shown_refused(&mut h, &said);
    assert_eq!(names(&dir), before, "a file was written");
    shot(&mut h, &format!("3b-invalid-refused-{tag}"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn an_invalid_solid_is_a_failed_build_and_exports_nothing() {
    invalid_solid(WIDE, "wide");
}

#[test]
fn an_invalid_solid_at_480_px() {
    invalid_solid(NARROW, "480");
}

#[test]
fn a_failed_sheet_parts_flat_pattern_is_not_written() {
    let l = std::fs::read_to_string(Path::new(REPO).join("interface/forge-lang/parts/sheet/l.fg")).unwrap();
    let Some((mut h, file)) = open("sheet", WIDE, &[("l.fg", format!("{l}{FAILS}"))]) else {
        return;
    };
    let dir = file.parent().unwrap().to_path_buf();
    let before = names(&dir);
    for ext in ["dxf", "dwg"] {
        let c = forge_render::shell::sheet::DxfChoice::new("base", format!("l.{ext}"));
        let e = h.gui.sheet_write_dxf(&c).expect_err("refused");
        assert!(e.contains("didn't build"), "{e}");
        let said = h.gui.shell.status.clone();
        shown_refused(&mut h, &said);
        assert_eq!(names(&dir), before, "{ext} written");
    }
    shot(&mut h, "4-sheet-dxf-refused");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_failed_weldments_cut_list_is_not_written() {
    let text = format!(
        "shared W = 600\nshared D = 400\nsketch lay(on: xy) {{\n  r = rect(corner: (0, 0), size: (W, D))\n}}\nframe1 = members(lay.r, section: \"SHS 30x30x3\"){FAILS}"
    );
    let Some((mut h, file)) = open("weld", WIDE, &[("frame.fg", text)]) else {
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
    let Some((mut h, file)) = open("thermo", WIDE, &[("tray.fg", format!("{tray}{FAILS}"))]) else {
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

const PLATE: &str =
    "sketch plan(on: xy) {\n  outline = rect(corner: (0, 0), size: (60, 30))\n}\nbase = extrude(plan, 6)\n";
const DRAWING: &str = "drawing\nm = part(\"plate.fg\")\ns1 = sheet(\"A4\", standard: \"ASME\", title: \"PLATE\")\nfront = base_view(m, sheet: s1, dir: \"front\", scale: 1, at: (74.25, 79.8))\n";

/// A drawing of `part` opened in the app: the folder and the app, once its sheet is made.
fn drawing(tag: &str, part: &str) -> Option<(Headless, PathBuf)> {
    let dir = scratch(tag);
    std::fs::write(dir.join("plate.fg"), part).unwrap();
    let file = dir.join("plate_dwg.fg");
    std::fs::write(&file, DRAWING).unwrap();
    let Ok(mut h) = Headless::new(WIDE, 1.0) else {
        eprintln!("no GPU adapter: skipped");
        return None;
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
    Some((h, dir))
}

#[test]
fn a_drawing_of_a_failed_part_exports_no_sheet() {
    // a feature the kernel refuses (a round larger than the plate): a drawing builds its model
    // for its shape (expects and checks are the part's own report), and a failed feature fails it
    let part = format!("{PLATE}shared big = 50\nround = fillet(edges(of: base), big)\n");
    let Some((mut h, dir)) = drawing("drawing", &part) else {
        return;
    };
    let before = names(&dir);
    use forge_render::shell::drawing::DwgCmd;
    for c in [DwgCmd::ExportPdf, DwgCmd::ExportDxf, DwgCmd::ExportDwg] {
        let d = h.gui.shell.drawing.as_mut().unwrap();
        d.start(c);
        assert!(d.message.starts_with("Not exported"), "{c:?}: {}", d.message);
        assert_eq!(names(&dir), before, "{c:?} wrote a sheet");
    }
    shot(&mut h, "5b-drawing-refused");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_drawing_of_a_part_whose_expect_fails_says_it_was_made_with_expects_off() {
    let Some((mut h, dir)) = drawing("drawing-expect", &format!("{PLATE}{FAILS}")) else {
        return;
    };
    use forge_render::shell::drawing::DwgCmd;
    let d = h.gui.shell.drawing.as_mut().unwrap();
    // Export PDF asks where (the host's save dialog, gaps 5g): the PDF is offered, and the
    // expects it was made without are said with it
    d.start(DwgCmd::ExportPdf);
    assert!(
        d.message
            .contains("made with expects off: plate.fg has 1 failed expect"),
        "{}",
        d.message
    );
    h.step();
    let o = h.gui.shell.offer.take().expect("the PDF offered");
    assert_eq!(&o.bytes[..5], b"%PDF-");
    shot(&mut h, "5c-drawing-expects-off");
    let _ = std::fs::remove_dir_all(&dir);
}

fn robot_ready(g: &Gui) -> bool {
    g.view.is_some()
        && g.shell
            .urdf
            .as_ref()
            .is_some_and(|r| r.view.is_some() && !r.stale)
}

#[test]
fn a_robot_whose_part_failed_writes_no_urdf() {
    let robot = Path::new(REPO).join("examples/urdf");
    let dir = scratch("robot");
    for e in std::fs::read_dir(&robot).unwrap().flatten() {
        if e.path().is_file() {
            std::fs::copy(e.path(), dir.join(e.file_name())).unwrap();
        }
    }
    let Ok(mut h) = Headless::new(WIDE, 1.0) else {
        eprintln!("no GPU adapter: skipped");
        return;
    };
    h.step();
    let file = dir.join("arm2.urdf.fg");
    h.gui.open(file.to_str().unwrap());
    let t = std::time::Instant::now();
    while t.elapsed().as_secs_f64() < 60.0 && !h.until(robot_ready) {}
    assert!(
        robot_ready(&h.gui),
        "the robot never opened: {}",
        h.gui.shell.status
    );
    // the robot's source assembly then fails an expectation; Export reads it as it is
    let arm = dir.join("arm2.fg");
    let text = std::fs::read_to_string(&arm).unwrap();
    std::fs::write(&arm, format!("{text}{FAILS}")).unwrap();
    let before = names(&dir);
    h.gui
        .shell
        .urdf
        .as_mut()
        .unwrap()
        .out
        .push(forge_render::shell::urdf::UrdfAct::Export);
    for _ in 0..8 {
        h.step();
    }
    let said = h.gui.shell.urdf.as_ref().unwrap().said.clone();
    assert!(said.starts_with("Not exported"), "{said}");
    assert_eq!(names(&dir), before, "a URDF folder was written");
    shot(&mut h, "5a-robot-refused");
    let _ = std::fs::remove_dir_all(&dir);
}
