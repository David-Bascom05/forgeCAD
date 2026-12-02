//! The URDF environment's Move Tool (inverse kinematics) and its SDF and MJCF exports in the app,
//! headless, on the desk arm example. This checks:
//! - Move Tool's target starting at the deepest link, a typed target reached and the parts moved
//!   there by the robot's forward kinematics
//! - a drag in the view moving the target and the joints
//! - a target out of reach said with its reason
//! - Export SDF and Export MJCF writing the CLI's folders, and an unexportable robot refused in the
//!   sheet with its fixes
//!
//! `FORGE_UI_SHOTS=DIR` writes the pictures for the UX review.

use forge_render::gui::{Gui, Headless};
use forge_render::shell::urdf::UrdfAct;
use forge_urdf::sim::Format;
use std::path::{Path, PathBuf};

const EXAMPLES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples");

fn ready(g: &Gui) -> bool {
    g.view.is_some()
        && g.fg
            .as_ref()
            .is_some_and(|s| s.done == s.seq && s.whole >= s.changed)
        && g.shell
            .urdf
            .as_ref()
            .is_some_and(|r| r.view.is_some() && !r.stale)
}

fn settle(h: &mut Headless) {
    let t = std::time::Instant::now();
    while t.elapsed().as_secs_f64() < 90.0 {
        if h.until(ready) {
            break;
        }
    }
    let _ = h.until(|g| {
        g.shell.urdf.as_ref().is_some_and(|r| r.framed) && g.view.as_ref().is_some_and(|v| !v.nav.moving())
    });
    for _ in 0..8 {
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

/// The desk arm's folder copied (the app writes beside a file it opens).
fn copy(tag: &str) -> PathBuf {
    let src = Path::new(EXAMPLES).join("urdf/desk_arm");
    let dir = std::env::temp_dir().join(format!("fg-urdf-reach-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("materials")).unwrap();
    for sub in ["", "materials"] {
        for e in std::fs::read_dir(src.join(sub)).unwrap().flatten() {
            if e.path().is_file() {
                std::fs::copy(e.path(), dir.join(sub).join(e.file_name())).unwrap();
            }
        }
    }
    dir.join("desk_arm.urdf.fg")
}

fn open(size: (f32, f32), tag: &str) -> Option<(Headless, PathBuf)> {
    let mut h = match Headless::new(size, 1.0) {
        Ok(h) => h,
        Err(e) => {
            eprintln!("skipped: {e}");
            return None;
        }
    };
    h.step();
    let file = copy(tag);
    h.gui.open(file.to_str().unwrap());
    settle(&mut h);
    assert_eq!(h.gui.shell.env, Some(forge_render::shell::env::EnvId::Urdf));
    Some((h, file))
}

/// The tool link's frame where the panel's values put it.
fn tool_at(h: &Headless, link: &str) -> forge_math::Point3 {
    let p = h.gui.shell.urdf.as_ref().unwrap();
    p.view.as_ref().unwrap().place(&p.q)[link].origin
}

#[test]
fn move_tool_reaches_a_typed_target_and_says_why_not() {
    let Some((mut h, _)) = open((1600.0, 1000.0), "typed") else {
        return;
    };
    forge_render::shell::urdf::command(&mut h.gui.shell, forge_render::shell::urdf::MOVE_TOOL);
    settle(&mut h);
    let p = h.gui.shell.urdf.as_ref().unwrap();
    let r = p.reach.as_ref().expect("Move Tool on");
    assert_eq!(r.link, "tool0", "the deepest link");
    let at = tool_at(&h, "tool0");
    assert!((at - forge_math::Point3::new(r.target[0], r.target[1], r.target[2])).length() < 1e-6);
    // a target near it: reached, and the tool is there by the robot's own kinematics
    let want = [at.x + 30.0, at.y - 20.0, at.z + 15.0];
    let p = h.gui.shell.urdf.as_mut().unwrap();
    p.reach.as_mut().unwrap().target = want;
    p.out.push(UrdfAct::Solve);
    settle(&mut h);
    let o = h
        .gui
        .shell
        .urdf
        .as_ref()
        .unwrap()
        .reach
        .as_ref()
        .unwrap()
        .result
        .clone()
        .unwrap();
    assert!(o.reachable, "{:?}", o.reason);
    let got = tool_at(&h, "tool0");
    assert!((got - forge_math::Point3::new(want[0], want[1], want[2])).length() < 1e-3);
    shot(&mut h, "reach-01-reached");
    // far away: not reachable, the reason said, the nearest pose kept
    let p = h.gui.shell.urdf.as_mut().unwrap();
    p.reach.as_mut().unwrap().target = [3000.0, 0.0, 0.0];
    p.out.push(UrdfAct::Solve);
    settle(&mut h);
    let o = h
        .gui
        .shell
        .urdf
        .as_ref()
        .unwrap()
        .reach
        .as_ref()
        .unwrap()
        .result
        .clone()
        .unwrap();
    assert!(!o.reachable);
    assert_eq!(o.reason.as_ref().map(|r| r.0.as_str()), Some("OutOfReach"));
    shot(&mut h, "reach-02-out-of-reach");
    // off again
    forge_render::shell::urdf::command(&mut h.gui.shell, forge_render::shell::urdf::MOVE_TOOL);
    assert!(h.gui.shell.urdf.as_ref().unwrap().reach.is_none());
}

#[test]
fn a_drag_in_the_view_moves_the_target_and_the_arm() {
    let Some((mut h, _)) = open((1600.0, 1000.0), "drag") else {
        return;
    };
    forge_render::shell::urdf::command(&mut h.gui.shell, forge_render::shell::urdf::MOVE_TOOL);
    settle(&mut h);
    let before = h.gui.shell.urdf.as_ref().unwrap().reach.as_ref().unwrap().target;
    let r = h.placed("urdf:sheet").map(|s| s.left()).unwrap_or(1200.0);
    // press in the view's middle, move, let go
    let (x, y) = (r * 0.5, 450.0);
    h.move_to(x, y);
    h.step();
    h.button(true);
    h.step();
    for k in 1..=10 {
        h.move_to(x + 6.0 * k as f32, y - 3.0 * k as f32);
        h.step();
    }
    h.button(false);
    settle(&mut h);
    let p = h.gui.shell.urdf.as_ref().unwrap();
    let r = p.reach.as_ref().unwrap();
    assert_ne!(r.target, before, "the drag moved the target");
    assert!(r.result.as_ref().is_some_and(|o| o.reachable), "{:?}", r.result);
    let got = tool_at(&h, "tool0");
    assert!((got - forge_math::Point3::new(r.target[0], r.target[1], r.target[2])).length() < 1e-3);
}

#[test]
fn sdf_and_mjcf_export_as_the_cli_and_refusals_show_their_fixes() {
    let Some((mut h, file)) = open((1600.0, 1000.0), "export") else {
        return;
    };
    let dir = file.parent().unwrap().to_path_buf();
    for (fmt, folder, model) in [
        (Format::Sdf, "desk_arm_sdf", "desk_arm.sdf"),
        (Format::Mjcf, "desk_arm_mjcf", "desk_arm.xml"),
    ] {
        h.gui
            .shell
            .urdf
            .as_mut()
            .unwrap()
            .out
            .push(UrdfAct::ExportSim(fmt));
        settle(&mut h);
        let p = h.gui.shell.urdf.as_ref().unwrap();
        assert!(p.export_refused.is_none(), "{:?}", p.export_refused);
        assert!(dir.join(folder).join(model).is_file(), "{}", p.said);
        assert!(dir.join(folder).join("meshes").is_dir());
    }
    // the setup's effort and velocity taken out: refused, the fix shown
    let text = std::fs::read_to_string(&file).unwrap();
    let bare: String = text
        .lines()
        .filter(|l| !l.contains("effort") && !l.contains("velocity"))
        .map(|l| format!("{l}\n"))
        .collect();
    if bare != text {
        std::fs::write(&file, bare).unwrap();
        h.gui.shell.urdf.as_mut().unwrap().stale = true;
        settle(&mut h);
        let _ = std::fs::remove_dir_all(dir.join("desk_arm_sdf"));
        h.gui
            .shell
            .urdf
            .as_mut()
            .unwrap()
            .out
            .push(UrdfAct::ExportSim(Format::Sdf));
        settle(&mut h);
        let p = h.gui.shell.urdf.as_ref().unwrap();
        let (fmt, kind, _, fixes) = p.export_refused.clone().expect("refused");
        assert_eq!((fmt.as_str(), kind.as_str()), ("SDF", "MissingLimits"));
        assert!(fixes.iter().any(|f| f == "effort N velocity V"), "{fixes:?}");
        assert!(!dir.join("desk_arm_sdf").exists(), "nothing written");
        shot(&mut h, "reach-03-sdf-refused");
    }
}

/// The shot set for the UX review (STANDARD.md §10-11), at the three sizes: Move Tool reached
/// and out of reach, and an export refused with its fixes. Only with FORGE_UI_SHOTS.
#[test]
fn shots_at_the_standard_sizes() {
    let Ok(dir) = std::env::var("FORGE_UI_SHOTS") else {
        return;
    };
    for (w, hgt) in [(1400.0, 860.0), (1600.0, 1000.0), (1024.0, 700.0)] {
        let tag = format!("{}", w as u32);
        let Some((mut h, file)) = open((w, hgt), &format!("shots{tag}")) else {
            return;
        };
        forge_render::shell::urdf::command(&mut h.gui.shell, forge_render::shell::urdf::MOVE_TOOL);
        settle(&mut h);
        let at = tool_at(&h, "tool0");
        let p = h.gui.shell.urdf.as_mut().unwrap();
        p.reach.as_mut().unwrap().target = [at.x + 40.0, at.y - 30.0, at.z + 20.0];
        p.out.push(UrdfAct::Solve);
        p.reach_frame = true;
        settle(&mut h);
        shot(&mut h, &format!("move-tool-reached-{tag}"));
        let p = h.gui.shell.urdf.as_mut().unwrap();
        p.reach.as_mut().unwrap().target = [900.0, 0.0, 300.0];
        p.out.push(UrdfAct::Solve);
        p.reach_frame = true;
        settle(&mut h);
        shot(&mut h, &format!("move-tool-out-of-reach-{tag}"));
        // the setup without its actuation: Export SDF refused, its fixes in the sheet
        let text = std::fs::read_to_string(&file).unwrap();
        let bare: String = text
            .lines()
            .filter(|l| !l.contains("effort") && !l.contains("velocity"))
            .map(|l| format!("{l}\n"))
            .collect();
        std::fs::write(&file, bare).unwrap();
        forge_render::shell::urdf::command(&mut h.gui.shell, forge_render::shell::urdf::MOVE_TOOL);
        h.gui.shell.urdf.as_mut().unwrap().stale = true;
        settle(&mut h);
        h.gui
            .shell
            .urdf
            .as_mut()
            .unwrap()
            .out
            .push(UrdfAct::ExportSim(Format::Sdf));
        settle(&mut h);
        shot(&mut h, &format!("export-sdf-refused-{tag}"));
    }
    let _ = dir;
}
