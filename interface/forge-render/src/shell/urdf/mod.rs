//! The URDF environment's content (research/export/urdf-editor.md §6, research/ui/environments.md
//! §5): a URDF setup beside the assembly (or part) it is linked to, as Manufacture's machining
//! document sits beside its part. What the Environments framework's adapter calls:
//! - `open_for(source)`: the source's setup (`NAME.urdf.fg` beside it), opened, or a new one
//!   linked to it, written on its first save;
//! - `groups(s, act)`: its ribbon, each tool's action made by `act(command)`;
//! - `Shell::urdf_browser(ui, r)`: its browser, the tree of links and joints (`browser`);
//! - `Shell::urdf_properties_width()` / `urdf_properties(ui, r)`: its sheet, docked right
//!   (`properties_width`, `properties`);
//! - `Shell::urdf_status()`: its status line (`status`); `urdf_draw(ui, view)`: the joints'
//!   names over the view (`draw`); it keeps no part tree (`keeps_tree` false);
//! - `command(s, c)`: one of its ribbon commands.
//!
//! The host (gui_urdf.rs) runs the export when the panel is new or stale and moves the parts.

mod urdf_ui;

pub use urdf_ui::{Reach, ReachOut, Sel, TreeOp, UrdfAct, UrdfPanel};

use super::ribbon::{Group, Tool};
use super::{Action, Shell};
use forge_lang::urdf as names;
use std::path::Path;

/// The environment's state: the panel of the URDF setup open.
pub type UrdfWs = UrdfPanel;

fn file_name(p: &Path) -> Option<String> {
    p.file_name().map(|n| n.to_string_lossy().into_owned())
}

fn is_setup_file(p: &Path) -> bool {
    forge_dirs::fs::read_to_string(p).is_ok_and(|t| names::is_setup(&t))
}

/// The setups of the assembly (or part) at `source`, by their files beside it: its default
/// (`arm.urdf.fg`) first, then the named ones (`arm.NAME.urdf.fg`) by name; each a URDF setup by
/// its text too.
pub fn setups_of(source: &str) -> Vec<String> {
    let p = Path::new(source);
    let (Some(name), Some(dir)) = (file_name(p), p.parent()) else {
        return vec![];
    };
    let dir = if dir.as_os_str().is_empty() {
        Path::new(".")
    } else {
        dir
    };
    let mut found: Vec<((u8, String), String)> = vec![];
    if let Ok(rd) = forge_dirs::fs::read_dir(dir) {
        for e in rd.flatten() {
            let f = e.file_name().to_string_lossy().into_owned();
            if let Some(rank) = names::setup_rank(&name, &f) {
                let at = p.with_file_name(&f);
                if is_setup_file(&at) {
                    found.push((rank, at.to_string_lossy().into_owned()));
                }
            }
        }
    }
    found.sort();
    found.into_iter().map(|x| x.1).collect()
}

/// A new setup's text, linked to the source `name`.
pub fn setup_text(name: &str) -> String {
    format!(
        "# The URDF setup of {name}: linked to it, with what the URDF needs on top\n# (research/export/urdf-editor.md).\n{}\n\nsrc = source(\"{name}\")\n",
        names::HEADER
    )
}

/// A new setup of `source`, not written yet (`UrdfPanel::pending`): its default if it has none,
/// else the next `NAME.setupN.urdf.fg` free.
pub fn new_setup(source: &str) -> Result<UrdfWs, String> {
    let p = Path::new(source);
    let name = file_name(p).ok_or("a file with a name")?;
    let mut doc = p.with_file_name(names::default_setup(&name));
    let mut n = 2;
    while forge_dirs::fs::exists(&doc) {
        doc = p.with_file_name(names::named_setup(&name, &format!("setup{n}")));
        n += 1;
    }
    let mut w = UrdfPanel::new(&doc.to_string_lossy());
    w.pending = Some(setup_text(&name));
    w.source = Some(name);
    w.setups = setups_of(source);
    w.setups.push(w.file.clone());
    Ok(w)
}

/// The URDF setup that goes with a part or assembly: its first (`setups_of`), opened; with none,
/// a new one, written on its first save (`new_setup`). A setup itself is opened as it is.
pub fn open_for(source: &str) -> Result<UrdfWs, String> {
    let p = Path::new(source);
    if is_setup_file(p) {
        return Ok(UrdfPanel::new(source));
    }
    let name = file_name(p).ok_or("a file with a name")?;
    let setups = setups_of(source);
    match setups.first() {
        Some(first) => {
            let mut w = UrdfPanel::new(first);
            w.source = Some(name);
            w.setups = setups;
            Ok(w)
        }
        None => {
            // a file of the default's name that is not a setup is never overwritten
            let doc = p.with_file_name(names::default_setup(&name));
            if forge_dirs::fs::exists(&doc) {
                return Err(format!("{} is there and is not a URDF setup", doc.display()));
            }
            new_setup(source)
        }
    }
}

/// The property sheet's width, docked at the window's right.
pub const PROPS_W: f32 = 360.0;

/// May the environment be entered: a URDF setup open, or a part or assembly saved to a file
/// (its setup is opened, or made on its first save, `open_for`).
pub(in crate::shell) fn available(s: &Shell) -> Result<(), String> {
    if s.urdf.is_some() {
        return Ok(());
    }
    match s.fg.as_ref().map(|f| f.path.as_str()) {
        Some(p) if !p.is_empty() => Ok(()),
        Some(_) => Err("save the assembly first: its URDF setup is a file beside it".into()),
        None => Err("open an assembly (or a part) or its URDF setup first".into()),
    }
}

/// Into it: the URDF setup open (the open document's, a new one linked to it if it has none),
/// its panel up, the view to be fitted to it.
pub(in crate::shell) fn enter(s: &mut Shell) -> Result<(), String> {
    if s.urdf.is_none() {
        let path =
            s.fg.as_ref()
                .map(|f| f.path.clone())
                .filter(|p| !p.is_empty())
                .ok_or("save the assembly first")?;
        s.urdf = Some(open_for(&path)?);
    }
    if let Some(p) = &mut s.urdf {
        p.open = true;
        p.framed = false;
    }
    Ok(())
}

/// Out of it (Finish URDF): the source stays open in 3D Model; the setup kept for coming back.
pub(in crate::shell) fn exit(s: &mut Shell) {
    if let Some(p) = &mut s.urdf {
        p.open = false;
    }
}

/// Its ribbon commands.
pub const EXPORT: u16 = 1;
pub const UNDO: u16 = 2;
pub const HOME: u16 = 3;
pub const AXES: u16 = 4;
pub const COM: u16 = 5;
pub const NEW_SETUP: u16 = 6;
pub const SAVE: u16 = 7;
pub const EXPORT_SDF: u16 = 8;
pub const EXPORT_MJCF: u16 = 9;
pub const MOVE_TOOL: u16 = 16;
const TREE: [(u16, TreeOp); 6] = [
    (10, TreeOp::MakeRoot),
    (11, TreeOp::Drop),
    (12, TreeOp::Merge),
    (13, TreeOp::Freeze),
    (14, TreeOp::Frame),
    (15, TreeOp::Hull),
];

/// The environment's ribbon (docs/ux/STANDARD.md §1): URDF (export, save, undo), Setup (a new
/// setup of the assembly), Drive (the export pose, joint axes, centres of mass), Structure (the
/// tree's operations on the selection, off where they don't apply), Exit (Finish URDF).
pub(in crate::shell) fn groups(s: &Shell, act: &dyn Fn(u16) -> Action) -> Vec<Group> {
    let Some(p) = &s.urdf else { return vec![] };
    let tool = |name, icon, c: u16, on: bool, enabled: bool| Tool {
        name,
        icon,
        action: enabled.then(|| act(c)),
        on,
    };
    vec![
        Group {
            name: "URDF",
            big: vec![tool("Export URDF", "export", EXPORT, false, p.view.is_some())],
            small: vec![
                tool("Export SDF", "export", EXPORT_SDF, false, p.view.is_some()),
                tool("Export MJCF", "export", EXPORT_MJCF, false, p.view.is_some()),
                tool("Save", "save", SAVE, false, p.pending.is_some()),
                tool("Undo", "undo", UNDO, false, !p.undo.is_empty()),
            ],
            icons: vec![],
        },
        Group {
            name: "Setup",
            big: vec![tool(
                "New URDF Setup",
                "urdf",
                NEW_SETUP,
                false,
                p.source.is_some(),
            )],
            small: vec![],
            icons: vec![],
        },
        Group {
            name: "Drive",
            big: vec![
                tool("Export Pose", "home", HOME, false, !p.q.is_empty()),
                tool("Move Tool", "move", MOVE_TOOL, p.reach.is_some(), moves(p)),
            ],
            small: vec![
                tool("Joint axes", "axis", AXES, p.show_axes, true),
                tool("Centres of mass", "cg", COM, p.show_com, true),
            ],
            icons: vec![],
        },
        Group {
            name: "Structure",
            big: vec![],
            small: TREE
                .iter()
                .map(|&(c, op)| tool(op.label(), op.icon(), c, false, p.tree_edit(op).is_ok()))
                .collect(),
            icons: vec![],
        },
    ]
}

/// The robot has a joint that moves (Move Tool has something to solve for).
fn moves(p: &UrdfPanel) -> bool {
    p.view.as_ref().is_some_and(|v| {
        v.joints
            .iter()
            .any(|j| matches!(j.kind, "revolute" | "continuous" | "prismatic"))
    })
}

/// Why one of its ribbon's tools is drawn off, for its tooltip (docs/ux/STANDARD.md §7).
pub(in crate::shell) fn why_off(s: &Shell, name: &str) -> Option<String> {
    let p = s.urdf.as_ref()?;
    let why = match name {
        "Export URDF" if p.view.is_none() => "the URDF is not built: see the sheet for why".into(),
        "Save" if p.pending.is_none() => "saved: each change to the setup is written as it is made".into(),
        "Undo" if p.undo.is_empty() => "nothing to undo in this setup".into(),
        "New URDF Setup" if p.source.is_none() => {
            "an unlinked setup has no assembly to make another for".into()
        }
        "Export Pose" if p.q.is_empty() => "the joints are at the export pose".into(),
        "Export SDF" | "Export MJCF" if p.view.is_none() => {
            "the URDF is not built: see the sheet for why".into()
        }
        "Move Tool" if !moves(p) => "the robot has no revolute or prismatic joint to move".into(),
        _ => {
            let &(_, op) = TREE.iter().find(|t| t.1.label() == name)?;
            p.tree_edit(op).err()?
        }
    };
    Some(why)
}

/// One of the ribbon's commands.
pub fn command(s: &mut Shell, c: u16) {
    let Some(p) = &mut s.urdf else { return };
    match c {
        EXPORT => p.out.push(UrdfAct::Export),
        EXPORT_SDF => p.out.push(UrdfAct::ExportSim(forge_urdf::sim::Format::Sdf)),
        EXPORT_MJCF => p.out.push(UrdfAct::ExportSim(forge_urdf::sim::Format::Mjcf)),
        MOVE_TOOL => {
            if p.reach.take().is_none() {
                p.reach = Some(Reach::default());
                p.reach_frame = true;
                // the host puts the target where the last link's tool is, and solves
                p.out.push(UrdfAct::Solve);
            }
        }
        SAVE => p.out.push(UrdfAct::Save),
        NEW_SETUP => p.out.push(UrdfAct::NewSetup),
        UNDO => p.out.push(UrdfAct::Undo),
        HOME => p.home(),
        AXES => p.show_axes = !p.show_axes,
        COM => p.show_com = !p.show_com,
        _ => {
            if let Some(&(_, op)) = TREE.iter().find(|t| t.0 == c)
                && let Ok(e) = p.tree_edit(op)
            {
                p.out.push(UrdfAct::Edit(e));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn arm() -> Shell {
        let mut s = Shell::default();
        let mut p = UrdfPanel::new("arm.urdf.fg");
        p.source = Some("arm.fg".into());
        let view = forge_urdf::UrdfView {
            root: "base".into(),
            links: ["base", "upper"]
                .map(|n| forge_urdf::ViewLink {
                    name: n.into(),
                    bodies: vec![n.into()],
                    mass: Some(1.0),
                    com: [0.0; 3],
                    visuals: vec![],
                    collisions: vec![],
                    dummy: false,
                })
                .to_vec(),
            joints: vec![forge_urdf::ViewJoint {
                name: "shoulder".into(),
                kind: "revolute",
                of: "shoulder".into(),
                parent: "base".into(),
                child: "upper".into(),
                origin: forge_math::Frame::WORLD,
                axis: Some([0.0, 0.0, 1.0]),
                limit: Some((-1.0, 1.0)),
                position: vec![0.5],
                mimic: None,
                effort: None,
                velocity: None,
                dynamics: None,
            }],
        };
        p.view = Some(view);
        s.urdf = Some(p);
        s
    }

    /// Each ribbon command its own id: `command` matches the named ones before the tree's, so a
    /// shared id (Move Tool was 10, Make Root's) runs the wrong one.
    #[test]
    fn every_ribbon_command_has_its_own_id() {
        let mut ids = vec![
            EXPORT,
            UNDO,
            HOME,
            AXES,
            COM,
            NEW_SETUP,
            SAVE,
            EXPORT_SDF,
            EXPORT_MJCF,
            MOVE_TOOL,
        ];
        ids.extend(TREE.iter().map(|t| t.0));
        let n = ids.len();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), n, "{ids:?}");
    }

    #[test]
    fn the_ribbon_follows_the_selection() {
        let mut s = arm();
        let on = |s: &Shell, name: &str| {
            groups(s, &|_| Action::FitAll)
                .iter()
                .flat_map(|g| g.big.iter().chain(&g.small))
                .find(|t| t.name == name)
                .map(|t| t.action.is_some())
        };
        assert_eq!(on(&s, "Export URDF"), Some(true));
        assert_eq!(on(&s, "Make root"), Some(false), "nothing selected");
        s.urdf.as_mut().unwrap().sel = Some(Sel::Link("upper".into()));
        assert_eq!(on(&s, "Make root"), Some(true));
        assert_eq!(on(&s, "Merge into parent"), Some(false), "the shoulder moves");
        assert_eq!(on(&s, "Drop"), Some(true));
        command(&mut s, 10);
        let out = &s.urdf.as_ref().unwrap().out;
        assert_eq!(
            out[0],
            UrdfAct::Edit(forge_urdf::doc::Edit::Put {
                call: "root".into(),
                text: "root(src.upper)".into()
            })
        );
        s.urdf.as_mut().unwrap().sel = Some(Sel::Joint("shoulder".into()));
        command(&mut s, 13);
        assert_eq!(
            s.urdf.as_ref().unwrap().out[1],
            UrdfAct::Edit(forge_urdf::doc::Edit::Add {
                text: "freeze(src.shoulder, at: 28.64789deg)".into()
            })
        );
        command(&mut s, AXES);
        assert!(!s.urdf.as_ref().unwrap().show_axes);
        // what is drawn off says why
        assert!(why_off(&s, "Save").is_some_and(|w| w.starts_with("saved")));
        assert!(why_off(&s, "Undo").is_some());
        assert!(why_off(&s, "Export URDF").is_none());
    }

    fn scratch(tag: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("fg-urdf-open-{}-{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn a_new_setup_is_written_on_its_first_save_only() {
        let d = scratch("new");
        let src = d.join("arm.fg");
        std::fs::write(&src, "assembly\n").unwrap();
        let p = open_for(src.to_str().unwrap()).expect("made");
        let doc = d.join("arm.urdf.fg");
        assert_eq!(p.file, doc.to_string_lossy());
        assert!(!doc.exists(), "nothing written by entering");
        let text = p.pending.clone().expect("pending");
        assert!(forge_lang::urdf::is_setup(&text) && text.contains("\nurdf\n"));
        assert!(text.contains("src = source(\"arm.fg\")"));
        assert_eq!(p.source.as_deref(), Some("arm.fg"));
        // once written, it is the assembly's setup, and opened as it is
        std::fs::write(&doc, format!("{text}actuation(effort: 1, velocity: 1)\n")).unwrap();
        assert_eq!(
            setups_of(src.to_str().unwrap()),
            vec![doc.to_string_lossy().into_owned()]
        );
        let q = open_for(src.to_str().unwrap()).expect("opened");
        assert_eq!(q.file, p.file);
        assert!(q.pending.is_none());
        assert_eq!(
            open_for(doc.to_str().unwrap()).expect("itself").file,
            doc.to_string_lossy()
        );
        // a second: the next free name, the default listed first
        let n = new_setup(src.to_str().unwrap()).unwrap();
        assert!(n.file.ends_with("arm.setup2.urdf.fg"), "{}", n.file);
        assert_eq!(n.setups.first(), Some(&p.file));
    }

    #[test]
    fn the_setups_are_listed_the_default_first() {
        let d = scratch("list");
        let src = d.join("arm.fg");
        std::fs::write(&src, "assembly\n").unwrap();
        // neither is a setup: never listed
        std::fs::write(d.join("arm.other.urdf.fg"), "shared x = 1\n").unwrap();
        std::fs::write(d.join("arm_robot.fg"), "robot\nsrc = source(\"arm.fg\")\n").unwrap();
        let named = d.join("arm.sim.urdf.fg");
        std::fs::write(&named, "urdf\nsrc = source(\"arm.fg\")\n").unwrap();
        let def = d.join("arm.urdf.fg");
        std::fs::write(&def, "urdf\nsrc = source(\"arm.fg\")\n").unwrap();
        let all: Vec<String> = [&def, &named]
            .iter()
            .map(|p| p.to_string_lossy().into_owned())
            .collect();
        assert_eq!(setups_of(src.to_str().unwrap()), all, "the default first");
        assert_eq!(open_for(src.to_str().unwrap()).expect("opened").file, all[0]);
    }

    #[test]
    fn a_file_of_the_defaults_name_that_is_not_a_setup_is_left() {
        let d = scratch("taken");
        let src = d.join("arm.fg");
        std::fs::write(&src, "assembly\n").unwrap();
        std::fs::write(d.join("arm.urdf.fg"), "shared x = 1\n").unwrap();
        assert!(open_for(src.to_str().unwrap()).is_err());
    }

    #[test]
    fn it_is_an_environment_of_the_framework() {
        use crate::shell::env::{EnvId, URDF_TAB};
        // nothing open: off, with the reason
        let s = Shell::default();
        assert!(EnvId::Urdf.available(&s).is_err());
        // a URDF setup's panel: in, on its tab; Finish leaves it kept for coming back
        let mut s = arm();
        s.urdf.as_mut().unwrap().open = false;
        assert!(s.enter_env(EnvId::Urdf).is_ok());
        assert_eq!(s.env, Some(EnvId::Urdf));
        assert_eq!(s.tab, URDF_TAB);
        assert!(s.urdf_on() && s.urdf_properties_width().is_some());
        assert!(s.urdf_status().is_some_and(|l| l.starts_with("URDF · ")));
        s.exit_env();
        assert_eq!(s.env, None);
        assert!(s.urdf.as_ref().is_some_and(|p| !p.open));
        assert!(!s.urdf_on() && s.urdf_properties_width().is_none());
    }
}
