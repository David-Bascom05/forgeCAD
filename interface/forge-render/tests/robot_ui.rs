//! The URDF environment (research/export/urdf-editor.md §6) in the app, headless: a URDF setup
//! opens its source assembly in the URDF environment; driving joints moves the parts as the robot's
//! own forward kinematics says (the panel's values held within limits, a frozen joint not
//! driven); selecting a joint shows its values. `FORGE_UI_SHOTS=DIR` writes the pictures
//! (research/export/urdf-ui/); without an adapter the test says so and stops.

use forge_render::gui::{Gui, Headless};
use forge_render::shell::robot::Sel;
use std::path::{Path, PathBuf};

const EXAMPLES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples");

fn ready(g: &Gui) -> bool {
    g.view.is_some()
        && g.fg
            .as_ref()
            .is_some_and(|s| s.done == s.seq && s.whole >= s.changed)
        && g.shell
            .robot
            .as_ref()
            .is_some_and(|r| r.view.is_some() && !r.stale)
}

fn settle(h: &mut Headless) {
    let t = std::time::Instant::now();
    while t.elapsed().as_secs_f64() < 60.0 {
        if h.until(ready) {
            break;
        }
    }
    // the view fitted to the robot on entering, and still
    let _ = h.until(|g| {
        g.shell.robot.as_ref().is_some_and(|r| r.framed) && g.view.as_ref().is_some_and(|v| !v.nav.moving())
    });
    for _ in 0..6 {
        h.step();
    }
}

fn shot(h: &mut Headless, name: &str) {
    for _ in 0..12 {
        h.step();
    }
    if let Ok(dir) = std::env::var("FORGE_UI_SHOTS") {
        std::fs::create_dir_all(&dir).unwrap();
        if let Ok(png) = h.png() {
            std::fs::write(Path::new(&dir).join(format!("{name}.png")), png).unwrap();
        }
    }
}

/// The robot example's folder copied (the app writes beside a file it opens).
fn copy(tag: &str) -> PathBuf {
    let src = Path::new(EXAMPLES).join("robot");
    let dir = std::env::temp_dir().join(format!("fg-robot-ui-{}-{tag}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    for e in std::fs::read_dir(&src).unwrap().flatten() {
        if e.path().is_file() {
            let _ = std::fs::copy(e.path(), dir.join(e.file_name()));
        }
    }
    dir.join("arm2_robot.fg")
}

/// Where the scene has the placement of the occurrence at `path`.
fn rows(h: &Headless, path: &str) -> [[f32; 4]; 3] {
    let (occ, _) = h.gui.fg_asm.as_ref().expect("an assembly");
    let pl = occ
        .iter()
        .find(|o| o.path == path)
        .and_then(|o| o.placement)
        .expect("placed");
    h.gui.view.as_ref().expect("a view").scene.placements[pl].rows
}

#[test]
fn a_robot_opens_with_its_panel_and_its_joints_move_the_parts() {
    let h = match Headless::new((1600.0, 1000.0), 1.0) {
        Ok(h) => h,
        Err(e) => {
            eprintln!("skipped: {e}");
            return;
        }
    };
    let mut h = h;
    h.step();
    let file = copy("open");
    h.gui.open(file.to_str().unwrap());
    settle(&mut h);
    let p = h.gui.shell.robot.as_ref().expect("the robot panel");
    assert!(p.error.is_none(), "{:?}", p.error);
    let view = p.view.as_ref().expect("the view");
    assert_eq!(view.root, "base");
    // the environment entered: its tab, and the view fitted to the robot
    assert_eq!(h.gui.shell.env, Some(forge_render::shell::env::EnvId::Urdf));
    assert_eq!(h.gui.shell.tab, forge_render::shell::env::URDF_TAB);
    assert!(p.framed, "the view is fitted to the robot on entering");
    assert!(
        p.q.is_empty(),
        "nothing moved the joints: the sliders only show them"
    );
    assert!(view.joints.iter().any(|j| j.name == "elbow"));
    shot(&mut h, "01-urdf-open");

    let before = rows(&h, "fore");
    let p = h.gui.shell.robot.as_mut().expect("panel");
    assert!(p.set("shoulder", 50f64.to_radians()));
    assert!(p.set("elbow", 300f64.to_radians()), "held within its limits");
    assert_eq!(p.q["elbow"], 90f64.to_radians(), "the robot's own limit (±90°)");
    // the frozen grip is fixed in the robot: not a joint to drive
    assert!(!p.set("grip", 0.005));
    p.sel = Some(Sel::Joint("elbow".into()));
    for _ in 0..4 {
        h.step();
    }
    let after = rows(&h, "fore");
    assert_ne!(before, after, "driving the shoulder and elbow moves the forearm");
    // where the robot's forward kinematics puts it
    let p = h.gui.shell.robot.as_ref().expect("panel");
    let v = p.view.as_ref().expect("view");
    let placed = v.occurrences(&v.place(&p.q));
    let f = placed.iter().find(|x| x.0 == "fore").expect("fore").1;
    let want = forge_render::fg::rows_of(&f);
    for i in 0..3 {
        for j in 0..4 {
            assert!((after[i][j] - want[i][j]).abs() < 1e-3, "rows {i}{j}");
        }
    }
    shot(&mut h, "02-urdf-driven-joint");

    let p = h.gui.shell.robot.as_mut().expect("panel");
    p.sel = Some(Sel::Link("forearm".into()));
    shot(&mut h, "03-urdf-link");
    let p = h.gui.shell.robot.as_mut().expect("panel");
    p.home();
    for _ in 0..4 {
        h.step();
    }
    assert_eq!(rows(&h, "fore"), before, "back to the export pose");
}

fn robot_text(file: &Path) -> String {
    std::fs::read_to_string(file).unwrap()
}

/// Steps until the panel has done what it was asked (its asks taken, the export run again).
fn settle_panel(h: &mut Headless) {
    for _ in 0..8 {
        h.step();
    }
    settle(h);
}

#[test]
fn the_panel_edits_the_robot_document_and_the_source() {
    let Ok(mut h) = Headless::new((1600.0, 1000.0), 1.0) else {
        eprintln!("skipped: no adapter");
        return;
    };
    h.step();
    let file = copy("edits");
    let source = file.parent().unwrap().join("arm2.fg");
    h.gui.open(file.to_str().unwrap());
    settle(&mut h);

    // the shoulder's limits overridden from the panel: a statement with the source's value kept
    let p = h.gui.shell.robot.as_mut().expect("panel");
    let shoulder = p
        .view
        .as_ref()
        .unwrap()
        .joints
        .iter()
        .find(|j| j.name == "shoulder")
        .unwrap()
        .clone();
    p.set_joint(
        &shoulder,
        "limit",
        "(-45deg, 45deg)".into(),
        Some("(-170deg, 170deg)".into()),
    );
    p.sel = Some(Sel::Joint("shoulder".into()));
    settle_panel(&mut h);
    let text = robot_text(&file);
    assert!(
        text.contains("joint(src.shoulder, limit: (-45deg, 45deg), limit_was: (-170deg, 170deg))"),
        "{text}"
    );
    let p = h.gui.shell.robot.as_ref().expect("panel");
    assert!(p.error.is_none(), "{:?}", p.error);
    let sh = p
        .view
        .as_ref()
        .unwrap()
        .joints
        .iter()
        .find(|j| j.name == "shoulder")
        .unwrap();
    assert!((sh.limit.unwrap().1 - 45f64.to_radians()).abs() < 1e-12);
    shot(&mut h, "04-urdf-override-limits");

    // undo: the document as it was
    h.gui
        .shell
        .robot
        .as_mut()
        .unwrap()
        .out
        .push(forge_render::shell::robot::RobotAct::Undo);
    settle_panel(&mut h);
    let said = h.gui.shell.robot.as_ref().unwrap().said.clone();
    assert!(
        !robot_text(&file).contains("joint(src.shoulder"),
        "{said}: {}",
        robot_text(&file)
    );

    // the source's elbow limits change under the robot's override: a conflict, kept
    let src = robot_text(&source).replace("param elbow.hi = 135deg", "param elbow.hi = 120deg");
    std::fs::write(&source, src).unwrap();
    h.gui.shell.robot.as_mut().unwrap().stale = true;
    settle_panel(&mut h);
    let p = h.gui.shell.robot.as_ref().expect("panel");
    assert_eq!(p.conflicts.len(), 1, "{:?}", p.error);
    assert_eq!(p.conflicts[0].now, "(-135deg, 120deg)");
    let c = p.conflicts[0].clone();
    shot(&mut h, "05-urdf-conflict");
    h.gui
        .shell
        .robot
        .as_mut()
        .unwrap()
        .out
        .push(forge_render::shell::robot::RobotAct::Edit(
            forge_urdf::robot::Edit::Set {
                line: Some(c.line),
                call: String::new(),
                target: String::new(),
                field: "limit_was".into(),
                text: c.now.clone(),
                was: None,
            },
        ));
    settle_panel(&mut h);
    let p = h.gui.shell.robot.as_ref().expect("panel");
    assert!(p.conflicts.is_empty() && p.error.is_none(), "{:?}", p.error);
    assert!(robot_text(&file).contains("limit_was: (-135deg, 120deg)"));

    // the shoulder's effort is the document's actuation(effort: eff), shown as such
    let p = h.gui.shell.robot.as_ref().expect("panel");
    let sh = p
        .view
        .as_ref()
        .unwrap()
        .joints
        .iter()
        .find(|j| j.name == "shoulder")
        .unwrap();
    assert_eq!((sh.effort, sh.velocity), (Some(5.0), Some(1.0)));

    // the elbow's robot limits written in the assembly: the source changes, the override goes
    let line = p
        .overrides
        .iter()
        .find(|o| o.1 == "joint(elbow)" && o.2 == "limit")
        .unwrap()
        .0;
    h.gui
        .shell
        .robot
        .as_mut()
        .unwrap()
        .out
        .push(forge_render::shell::robot::RobotAct::Assembly {
            joint: "elbow".into(),
            arg: "limit".into(),
            text: "(-100deg, 100deg)".into(),
            then: forge_urdf::robot::Edit::Reset {
                line,
                field: "limit".into(),
            },
        });
    settle_panel(&mut h);
    let said = h.gui.shell.robot.as_ref().unwrap().said.clone();
    assert!(robot_text(&source).contains("limit: (-100deg, 100deg)"), "{said}");
    let text = robot_text(&file);
    assert!(text.contains("joint(src.elbow, damping: 0.1)"), "{said}: {text}");
    let p = h.gui.shell.robot.as_ref().expect("panel");
    assert!(p.error.is_none(), "{:?}", p.error);
    let el = p
        .view
        .as_ref()
        .unwrap()
        .joints
        .iter()
        .find(|j| j.name == "elbow")
        .unwrap();
    assert!(
        (el.limit.unwrap().1 - 100f64.to_radians()).abs() < 1e-12,
        "the assembly's own now"
    );

    // export: the URDF beside the document
    h.gui
        .shell
        .robot
        .as_mut()
        .unwrap()
        .out
        .push(forge_render::shell::robot::RobotAct::Export);
    settle_panel(&mut h);
    let out = file.parent().unwrap().join("arm2_robot_urdf/arm2_robot.urdf");
    assert!(out.is_file(), "{}", h.gui.shell.robot.as_ref().unwrap().said);
}

#[test]
fn the_tree_is_edited_from_the_panel() {
    use forge_render::shell::robot::RobotAct;
    use forge_urdf::robot::Edit;
    let Ok(mut h) = Headless::new((1600.0, 1000.0), 1.0) else {
        eprintln!("skipped: no adapter");
        return;
    };
    h.step();
    let file = copy("tree");
    h.gui.open(file.to_str().unwrap());
    settle(&mut h);
    let ask = |h: &mut Headless, e: Edit| {
        h.gui.shell.robot.as_mut().unwrap().out.push(RobotAct::Edit(e));
        settle_panel(h);
        let p = h.gui.shell.robot.as_ref().unwrap();
        assert!(p.error.is_none(), "{:?}", p.error);
    };
    // the elbow frozen where the panel has it (-60deg), then the forearm merged into the upper arm
    ask(
        &mut h,
        Edit::Add {
            text: "freeze(src.elbow, at: -60deg)".into(),
        },
    );
    let v = h.gui.shell.robot.as_ref().unwrap().view.clone().unwrap();
    assert_eq!(v.joints.iter().find(|j| j.name == "elbow").unwrap().kind, "fixed");
    ask(
        &mut h,
        Edit::Add {
            text: "merge(src.upper, forearm)".into(),
        },
    );
    let v = h.gui.shell.robot.as_ref().unwrap().view.clone().unwrap();
    assert!(v.links.iter().all(|l| l.name != "forearm"));
    let upper = v.links.iter().find(|l| l.name == "upper").unwrap();
    assert!(upper.bodies.contains(&"fore".to_string()) && upper.bodies.contains(&"finger".to_string()));
    // the upper arm the root, a frame on it, its collision its hull
    ask(
        &mut h,
        Edit::Put {
            call: "root".into(),
            text: "root(src.upper)".into(),
        },
    );
    ask(
        &mut h,
        Edit::Add {
            text: "cam = frame(on: src.upper, at: pose(at: (60, 0, 20)))".into(),
        },
    );
    ask(
        &mut h,
        Edit::Add {
            text: "collision(src.upper, hull)".into(),
        },
    );
    let p = h.gui.shell.robot.as_ref().unwrap();
    let v = p.view.as_ref().unwrap();
    assert_eq!(v.root, "upper");
    assert!(v.joints.iter().any(|j| j.child == "cam" && j.parent == "upper"));
    let text = robot_text(&file);
    assert!(
        text.contains("root(src.upper)") && text.contains("merge(src.upper, forearm)"),
        "{text}"
    );
    // the parts still where the robot's kinematics puts them
    let placed = v.occurrences(&v.place(&p.q));
    let f = placed.iter().find(|x| x.0 == "fore").expect("fore").1;
    let want = forge_render::fg::rows_of(&f);
    for _ in 0..4 {
        h.step();
    }
    let got = rows(&h, "fore");
    for i in 0..3 {
        for j in 0..4 {
            assert!((got[i][j] - want[i][j]).abs() < 1e-3);
        }
    }
    h.gui.shell.robot.as_mut().unwrap().sel = Some(Sel::Link("upper".into()));
    shot(&mut h, "06-urdf-tree-edited");
}

/// Every file under `dir`, by its path there, with its bytes.
fn tree(dir: &Path) -> Vec<(String, Vec<u8>)> {
    fn walk(root: &Path, d: &Path, out: &mut Vec<(String, Vec<u8>)>) {
        for e in std::fs::read_dir(d).unwrap().flatten() {
            let p = e.path();
            if p.is_dir() {
                walk(root, &p, out);
            } else {
                let rel = p.strip_prefix(root).unwrap().to_string_lossy().into_owned();
                out.push((rel, std::fs::read(&p).unwrap()));
            }
        }
    }
    let mut out = vec![];
    walk(dir, dir, &mut out);
    out.sort();
    out
}

/// What `forgecad export F urdf` writes for `file`: its export (`forge_urdf::setup::export`, the
/// CLI's own call, with its defaults) as the files its folder gets.
fn cli_files(file: &Path) -> Vec<(String, Vec<u8>)> {
    let text = std::fs::read_to_string(file).unwrap();
    let name = forge_urdf::setup::name_of(&file.to_string_lossy(), &text);
    let mut read = |p: &Path| {
        std::fs::read_to_string(p)
            .map(|t| (p.to_path_buf(), t))
            .map_err(|e| e.to_string())
    };
    let e = forge_urdf::setup::export(
        file,
        &text,
        &name,
        &forge_urdf::Options::default(),
        None,
        &mut read,
    )
    .expect("read")
    .expect("exported");
    let mut out: Vec<(String, Vec<u8>)> = e.files().into_iter().map(|(n, b)| (n, b.to_vec())).collect();
    out.sort();
    out
}

fn app_settle(h: &mut Headless) {
    let t = std::time::Instant::now();
    while t.elapsed().as_secs_f64() < 60.0 {
        if h.until(|g| g.view.is_some() && g.fg.as_ref().is_some_and(|s| s.done == s.seq)) {
            break;
        }
    }
    for _ in 0..6 {
        h.step();
    }
}

#[test]
fn a_new_urdf_setup_from_the_assembly_saves_reopens_and_exports_as_the_cli() {
    use forge_render::shell::Action;
    use forge_render::shell::env::{EnvId, URDF_TAB};
    use forge_render::shell::robot::RobotAct;
    let Ok(mut h) = Headless::new((1600.0, 1000.0), 1.0) else {
        eprintln!("skipped: no adapter");
        return;
    };
    h.step();
    let dir = copy("new").parent().unwrap().to_path_buf();
    // the example's old robot document aside: this assembly has no setup of its own yet
    std::fs::remove_file(dir.join("arm2_robot.fg")).unwrap();
    let asm = dir.join("arm2.fg");
    h.gui.open(asm.to_str().unwrap());
    app_settle(&mut h);
    shot(&mut h, "07-assembly-browser");
    h.gui.shell.tab = forge_render::shell::env::ENV_TAB;
    shot(&mut h, "08-environments-tab");
    h.gui.shell.tab = forge_render::shell::ASM_TAB;

    // New URDF Setup, from the assembly's context menu: in the environment, nothing written yet
    h.gui.shell.out.push(Action::NewUrdfSetup);
    settle(&mut h);
    let setup = dir.join("arm2.urdf.fg");
    assert_eq!(h.gui.shell.env, Some(EnvId::Urdf));
    assert_eq!(h.gui.shell.tab, URDF_TAB);
    let p = h.gui.shell.robot.as_ref().expect("the setup's panel");
    assert_eq!(Path::new(&p.file), setup);
    assert!(
        p.pending.is_some() && !setup.exists(),
        "written on its first save only"
    );
    assert!(p.error.is_none(), "{:?}", p.error);
    assert!(
        h.gui
            .shell
            .robot_status()
            .is_some_and(|l| l.starts_with("URDF · "))
    );
    shot(&mut h, "09-urdf-new-setup");

    // a joint limit set: the first save writes the setup, `urdf` first
    let p = h.gui.shell.robot.as_mut().unwrap();
    let shoulder = p
        .view
        .as_ref()
        .unwrap()
        .joints
        .iter()
        .find(|j| j.name == "shoulder")
        .unwrap()
        .clone();
    p.set_joint(
        &shoulder,
        "limit",
        "(-45deg, 45deg)".into(),
        Some("(-170deg, 170deg)".into()),
    );
    settle_panel(&mut h);
    let text = robot_text(&setup);
    assert!(
        forge_lang::robot::is_robot(&text) && text.contains("\nurdf\n"),
        "{text}"
    );
    assert!(text.contains("src = source(\"arm2.fg\")"), "{text}");
    assert!(
        text.contains("joint(src.shoulder, limit: (-45deg, 45deg)"),
        "{text}"
    );
    assert!(h.gui.shell.robot.as_ref().unwrap().pending.is_none());
    // efforts and velocities, so the URDF can be written whole
    h.gui
        .shell
        .robot
        .as_mut()
        .unwrap()
        .out
        .push(RobotAct::Edit(forge_urdf::robot::Edit::Add {
            text: "actuation(effort: 5, velocity: 1)".into(),
        }));
    settle_panel(&mut h);
    // Save, then out and back in by opening the file: the same setup, the limit kept
    h.gui.shell.out.push(Action::Fg(forge_render::shell::FgCmd::Save));
    settle_panel(&mut h);
    h.gui.shell.out.push(Action::ExitEnv);
    settle_panel(&mut h);
    assert_eq!(h.gui.shell.env, None);
    // the browser lists the setup under the assembly
    let rows = &h.gui.shell.fg.as_ref().unwrap().asm.as_ref().unwrap().tree.nodes;
    assert!(
        rows.iter()
            .any(|n| n.kind == forge_render::shell::fgasm::NodeKind::UrdfSetup && n.label == "arm2.urdf.fg"),
        "the setup nested under its assembly"
    );
    shot(&mut h, "10-assembly-browser-with-setup");
    h.gui.open(setup.to_str().unwrap());
    settle(&mut h);
    assert_eq!(
        h.gui.shell.env,
        Some(EnvId::Urdf),
        "opening a setup enters the URDF environment"
    );
    let p = h.gui.shell.robot.as_ref().expect("panel");
    assert!(p.error.is_none(), "{:?}", p.error);
    let sh = p
        .view
        .as_ref()
        .unwrap()
        .joints
        .iter()
        .find(|j| j.name == "shoulder")
        .unwrap();
    assert!((sh.limit.unwrap().1 - 45f64.to_radians()).abs() < 1e-12);
    assert_eq!(p.name, "arm2", "named by its assembly");

    // Export URDF: the CLI's folder, the CLI's files
    h.gui.shell.robot.as_mut().unwrap().out.push(RobotAct::Export);
    settle_panel(&mut h);
    let said = h.gui.shell.robot.as_ref().unwrap().said.clone();
    let out = dir.join("arm2_urdf");
    assert!(out.is_dir(), "{said}");
    assert_eq!(
        tree(&out),
        cli_files(&setup),
        "the environment's export is the CLI's"
    );

    // a second setup, picked between
    h.gui.shell.robot.as_mut().unwrap().out.push(RobotAct::NewSetup);
    settle(&mut h);
    let p = h.gui.shell.robot.as_ref().unwrap();
    assert!(p.file.ends_with("arm2.setup2.urdf.fg"), "{}", p.file);
    assert_eq!(
        p.setups.first().map(Path::new),
        Some(setup.as_path()),
        "the default first"
    );
    let first = p.setups[0].clone();
    h.gui
        .shell
        .robot
        .as_mut()
        .unwrap()
        .out
        .push(RobotAct::Pick(first));
    settle(&mut h);
    assert_eq!(Path::new(&h.gui.shell.robot.as_ref().unwrap().file), setup);
    assert!(
        !dir.join("arm2.setup2.urdf.fg").exists(),
        "never saved: never written"
    );
}

#[test]
fn an_old_robot_document_still_opens_and_exports_as_it_did() {
    use forge_render::shell::robot::RobotAct;
    let Ok(mut h) = Headless::new((1600.0, 1000.0), 1.0) else {
        eprintln!("skipped: no adapter");
        return;
    };
    h.step();
    let file = copy("old");
    let before = robot_text(&file);
    h.gui.open(file.to_str().unwrap());
    settle(&mut h);
    assert_eq!(h.gui.shell.env, Some(forge_render::shell::env::EnvId::Urdf));
    let p = h.gui.shell.robot.as_ref().expect("panel");
    assert!(p.error.is_none(), "{:?}", p.error);
    assert_eq!(p.name, "arm2_robot", "named as it always was");
    shot(&mut h, "11-urdf-old-document");
    h.gui.shell.robot.as_mut().unwrap().out.push(RobotAct::Export);
    settle_panel(&mut h);
    let out = file.parent().unwrap().join("arm2_robot_urdf");
    assert_eq!(tree(&out), cli_files(&file), "the same files as the CLI's");
    assert_eq!(robot_text(&file), before, "opening and exporting changes nothing");
    // renamed when asked: the name setups go by now
    h.gui.shell.robot.as_mut().unwrap().out.push(RobotAct::Rename);
    settle_panel(&mut h);
    let new = file.with_file_name("arm2.urdf.fg");
    assert!(new.exists() && !file.exists());
    assert_eq!(robot_text(&new), before);
    assert_eq!(h.gui.shell.robot.as_ref().unwrap().name, "arm2");
}
