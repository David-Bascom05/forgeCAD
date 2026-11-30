//! The host's side of the URDF environment (shell/robot/): a URDF setup opens its source
//! assembly as the document (all of its views and tools as they are) with the setup's panel
//! beside it; the setup's export runs on each solve of the source; and each frame the panel's
//! joint values are put on the parts through the URDF's own forward kinematics
//! (`RobotView::place`), so what a setup overrides (a freeze, a re-root, a joint's axis) shows,
//! which the assembly's solver knows nothing of. Its export is `forgecad export F urdf`'s own
//! (`forge_urdf::setup::export`), so the two write the same files.

use super::Gui;
use crate::origin::WorldVert;
use crate::shell::robot::{RobotAct, RobotPanel};
use forge_urdf::{self as urdf, Exported, UrdfError};
use std::path::{Path, PathBuf};

/// The app's way of reading a file for the export: through its filesystem.
fn read_file(p: &Path) -> Result<(PathBuf, String), String> {
    forge_dirs::fs::read_to_string(p)
        .map(|t| (p.to_path_buf(), t))
        .map_err(|e| format!("{}: {e}", p.display()))
}

/// The setup's text: as it is on disk, or, not written yet, as it will be.
fn setup_text(file: &str, pending: Option<&str>) -> Result<String, String> {
    match pending {
        Some(t) => Ok(t.to_string()),
        None => forge_dirs::fs::read_to_string(file).map_err(|e| format!("{file}: {e}")),
    }
}

/// A setup's URDF by `forgecad export F urdf`'s path: `placeholder` leaves unknown effort and
/// velocity as placeholders (the panel's view), else refuses on them (a file to write).
pub fn setup_export(
    file: &str,
    pending: Option<&str>,
    placeholder: bool,
) -> Result<Result<Exported, UrdfError>, String> {
    let text = setup_text(file, pending)?;
    let name = urdf::setup::name_of(file, &text);
    let o = urdf::Options {
        placeholder,
        ..urdf::Options::default()
    };
    urdf::setup::export(Path::new(file), &text, &name, &o, None, &mut read_file)
}

/// The setup's export, as the panel shows it: the source built with its structure, the
/// overrides on top, unknown effort and velocity left as placeholders (a view, not a file).
pub fn robot_export(file: &str) -> Result<Result<Exported, UrdfError>, String> {
    setup_export(file, None, true)
}

fn f3(p: forge_math::Point3) -> [f32; 3] {
    [p.x as f32, p.y as f32, p.z as f32]
}

fn v3(v: forge_math::Vec3) -> [f32; 3] {
    [v.x as f32, v.y as f32, v.z as f32]
}

impl Gui {
    /// What the robot's overlays depend on: its joint values, selection and switches.
    pub(super) fn robot_key(&self) -> u64 {
        let Some(p) = &self.shell.robot else { return 0 };
        let mut h: u64 = 0x9E37_79B9_7F4A_7C15;
        for (k, v) in &p.q {
            for b in k.bytes() {
                h = (h ^ b as u64).wrapping_mul(0x100_0000_01B3);
            }
            h = (h ^ v.to_bits()).wrapping_mul(0x100_0000_01B3);
        }
        let sel = format!("{:?}{}{}", p.sel, p.show_axes, p.show_com);
        for b in sel.bytes() {
            h = (h ^ b as u64).wrapping_mul(0x100_0000_01B3);
        }
        h
    }

    /// Each joint's frame (a triad) and axis (a line, the selected joint's longer and in the
    /// accent), each link's centre of mass (a dot, seen through the parts).
    #[allow(clippy::too_many_arguments)]
    pub(super) fn robot_overlay(
        &self,
        r: f32,
        cam: &crate::camera::Camera,
        size: (u32, u32),
        px: f32,
        out: &mut Vec<WorldVert>,
        behind: &mut Vec<WorldVert>,
    ) {
        let Some(p) = &self.shell.robot else { return };
        let Some(view) = &p.view else { return };
        if !p.open || (!p.show_axes && !p.show_com) {
            return;
        }
        let frames = view.place(&p.q);
        let mut through = vec![];
        if p.show_axes {
            let accent = self.shell.theme.accent;
            let acc = [
                accent.r() as f32 / 255.0,
                accent.g() as f32 / 255.0,
                accent.b() as f32 / 255.0,
            ];
            for j in &view.joints {
                let Some(pf) = frames.get(&j.parent) else { continue };
                let jf = pf.compose(&j.origin);
                let at = f3(jf.origin);
                let axes = [v3(jf.x().get()), v3(jf.y().get()), v3(jf.z().get())];
                crate::overlay::triad(at, axes, r * 0.05, cam, size, px, &mut through);
                if let Some(a) = j.axis {
                    let d = jf.vec_to_world(forge_math::Vec3::new(a[0], a[1], a[2]));
                    let chosen = p.sel == Some(crate::shell::robot::Sel::Joint(j.name.clone()));
                    let len = if chosen { r * 0.3 } else { r * 0.15 };
                    let (w, c) = if chosen {
                        (px * 4.0, [acc[0], acc[1], acc[2], 1.0])
                    } else {
                        (px * 2.5, [0.98, 0.72, 0.22, 1.0])
                    };
                    // an arrow along the axis, from the joint's origin: the way positive turns
                    // or slides (its name at the tip, `robot_labels`)
                    let (tip, head) = arrow(at, d, len);
                    crate::origin::polyline(&[at, tip], w, c, cam, size, &mut through);
                    crate::origin::polyline(&[head[0], tip, head[1]], w, c, cam, size, &mut through);
                }
            }
        }
        if p.show_com {
            for l in view.links.iter().filter(|l| l.mass.is_some()) {
                let Some(f) = frames.get(&l.name) else { continue };
                let c = f3(f.point_to_world(forge_math::Point3::new(l.com[0], l.com[1], l.com[2])));
                crate::origin::disc(c, px * 6.0, [0.05, 0.06, 0.08, 1.0], cam, size, &mut through);
                crate::origin::disc(c, px * 4.0, [0.95, 0.95, 0.95, 1.0], cam, size, &mut through);
            }
        }
        for w in &through {
            behind.push(WorldVert {
                at: w.at,
                colour: [w.colour[0], w.colour[1], w.colour[2], w.colour[3] * 0.6],
            });
        }
        out.extend(through);
    }

    /// Where each joint's name goes over the view this frame: at its axis arrow's tip, in points
    /// from the view's corner (the shell paints them, `Shell::robot_labels`).
    fn robot_labels(&mut self) {
        let ppp = self.pixels_per_point;
        let (Some(p), Some(v)) = (&mut self.shell.robot, &self.view) else {
            return;
        };
        p.labels.clear();
        let Some(view) = &p.view else { return };
        if !p.open || !p.show_axes {
            return;
        }
        let r = v.scene.bounds().1;
        let frames = view.place(&p.q);
        for j in &view.joints {
            let (Some(pf), Some(a)) = (frames.get(&j.parent), j.axis) else {
                continue;
            };
            let jf = pf.compose(&j.origin);
            let d = jf.vec_to_world(forge_math::Vec3::new(a[0], a[1], a[2]));
            let chosen = p.sel == Some(crate::shell::robot::Sel::Joint(j.name.clone()));
            let len = if chosen { r * 0.3 } else { r * 0.15 };
            let (tip, _) = arrow(f3(jf.origin), d, len);
            if let Some((x, y)) = v.nav.camera.pixel_of(tip, v.size.0, v.size.1) {
                p.labels.push((j.name.clone(), [x / ppp, y / ppp], chosen));
            }
        }
    }

    /// Opens a URDF setup: its source as the document, its panel beside it, the environment on.
    pub(super) fn open_robot(&mut self, path: &str) -> bool {
        let text = match forge_dirs::fs::read_to_string(path) {
            Ok(t) => t,
            Err(e) => {
                self.shell.status = format!("{path}: {e}");
                return false;
            }
        };
        let dir = Path::new(path).parent().map(Path::to_path_buf);
        let r = match forge_urdf::robot::read(&text, dir.as_deref()) {
            Ok(r) => r,
            Err(es) => {
                self.shell.status = es.iter().map(ToString::to_string).collect::<Vec<_>>().join("; ");
                return false;
            }
        };
        let mut panel = RobotPanel::new(path);
        panel.source = r.source.clone();
        if let Some(sp) = &r.source_path {
            if !self.open_fg(&sp.to_string_lossy()) {
                return false;
            }
            panel.setups = crate::shell::robot::setups_of(&sp.to_string_lossy());
        }
        self.robot_reload(&mut panel);
        self.shell.robot = Some(panel);
        // into the environment: its tab, browser and sheet; the view framed once the parts are placed
        let _ = self.shell.enter_env(crate::shell::env::EnvId::Urdf);
        true
    }

    fn robot_reload(&mut self, panel: &mut RobotPanel) {
        panel.stale = false;
        let t = crate::viewer::now_ms();
        match setup_export(&panel.file, panel.pending.as_deref(), true) {
            Ok(r) => panel.load(r),
            Err(why) => panel.error = Some(("URDF".into(), why, vec![])),
        }
        eprintln!("forge-app: URDF export in {:.0} ms", crate::viewer::now_ms() - t);
    }

    /// A setup not yet written, written (its first save): the file a person never made by hand.
    fn setup_save(&mut self, p: &mut RobotPanel) -> Result<(), String> {
        let Some(t) = p.pending.take() else {
            return Ok(());
        };
        if let Err(e) = forge_dirs::fs::write(&p.file, &t) {
            p.pending = Some(t);
            return Err(format!("{}: {e}", p.file));
        }
        self.setups_changed(p);
        Ok(())
    }

    /// The assembly's setups listed again: the panel's picker and the browser's rows.
    fn setups_changed(&mut self, p: &mut RobotPanel) {
        if let Some(f) = &mut self.shell.fg {
            if let Some(a) = &mut f.asm {
                a.urdf_for.clear();
            }
            if !f.path.is_empty() {
                let mut list = crate::shell::robot::setups_of(&f.path);
                if !list.contains(&p.file) {
                    list.push(p.file.clone());
                }
                p.setups = list;
            }
        }
    }

    /// Another setup of the assembly in the environment: the panel swapped where it is linked to
    /// the assembly open, else opened as any setup is.
    fn setup_pick(&mut self, file: &str) {
        let same = forge_dirs::fs::read_to_string(file).ok().and_then(|t| {
            let dir = Path::new(file).parent().map(Path::to_path_buf);
            forge_urdf::robot::read(&t, dir.as_deref()).ok()
        });
        let open = self.shell.fg.as_ref().map(|f| PathBuf::from(&f.path));
        match same {
            Some(r) if r.source_path.is_some() && r.source_path == open => {
                let mut panel = RobotPanel::new(file);
                panel.source = r.source.clone();
                panel.setups = self
                    .shell
                    .robot
                    .as_ref()
                    .map(|p| p.setups.clone())
                    .unwrap_or_default();
                self.robot_reload(&mut panel);
                self.shell.robot = Some(panel);
                let _ = self.shell.enter_env(crate::shell::env::EnvId::Urdf);
            }
            _ => {
                let _ = self.open_robot(file);
            }
        }
    }

    /// New URDF Setup (the assembly's browser, the environment's ribbon): one more setup of the
    /// assembly open, the environment on it, written on its first save.
    pub(super) fn urdf_new_setup(&mut self) {
        let Some(path) = self
            .shell
            .fg
            .as_ref()
            .map(|f| f.path.clone())
            .filter(|p| !p.is_empty())
        else {
            self.shell.status =
                "New URDF Setup: save the assembly first: its setup is a file beside it".into();
            return;
        };
        match crate::shell::robot::new_setup(&path) {
            Ok(mut panel) => {
                self.robot_reload(&mut panel);
                panel.said = format!(
                    "new setup {}: written on its first change or Save",
                    base(&panel.file)
                );
                self.shell.robot = Some(panel);
                if self.shell.env == Some(crate::shell::env::EnvId::Urdf) {
                    let _ = self.shell.enter_env(crate::shell::env::EnvId::Urdf);
                } else {
                    self.env_enter(crate::shell::env::EnvId::Urdf);
                }
            }
            Err(why) => self.shell.status = format!("New URDF Setup: {why}"),
        }
    }

    /// The source solved again: the robot's export again (next frame), the parts placed again.
    pub(super) fn robot_solved(robot: &mut Option<RobotPanel>) {
        if let Some(p) = robot {
            p.stale = true;
            p.changed = true;
        }
    }

    /// The panel's asks: edits of the robot document (each undoable), a limit written in the
    /// source assembly, the URDF written out.
    fn robot_acts(&mut self) {
        let Some(mut p) = self.shell.robot.take() else {
            return;
        };
        let acts = std::mem::take(&mut p.out);
        let mut reload = false;
        for a in acts {
            // every act but a pick, a new setup and Undo saves: a setup not yet written is first
            if !matches!(a, RobotAct::Pick(_) | RobotAct::NewSetup | RobotAct::Undo)
                && let Err(why) = self.setup_save(&mut p)
            {
                p.said = why;
                continue;
            }
            match a {
                RobotAct::Save => p.said = format!("saved {}", base(&p.file)),
                RobotAct::Rename => match setup_rename(&mut p) {
                    Ok(said) => {
                        p.said = said;
                        self.setups_changed(&mut p);
                        reload = true;
                    }
                    Err(why) => p.said = why,
                },
                RobotAct::Pick(f) => {
                    self.shell.robot = Some(p);
                    self.setup_pick(&f);
                    return;
                }
                RobotAct::NewSetup => {
                    self.shell.robot = Some(p);
                    self.urdf_new_setup();
                    return;
                }
                RobotAct::Edit(e) => match robot_edit(&p.file, &e) {
                    Ok(before) => {
                        p.undo.push(before);
                        p.said = "edited".into();
                        reload = true;
                    }
                    Err(why) => p.said = why,
                },
                RobotAct::Undo => {
                    if let Some(before) = p.undo.pop() {
                        match forge_dirs::fs::write(&p.file, before) {
                            Ok(()) => {
                                p.said = "undone".into();
                                reload = true;
                            }
                            Err(e) => p.said = e.to_string(),
                        }
                    }
                }
                RobotAct::Assembly {
                    joint,
                    arg,
                    text,
                    then,
                } => {
                    let op = forge_lang::error::Op::SetArg {
                        id: joint.clone(),
                        arg,
                        text,
                    };
                    let done = match &mut self.fg {
                        Some(s) => s
                            .apply(op)
                            .map(|_| ())
                            .map_err(|e| format!("{}: {}", e.kind(), e.text())),
                        None => Err("the source is not open".into()),
                    };
                    match done.and_then(|()| self.save_source()) {
                        Ok(()) => match robot_edit(&p.file, &then) {
                            Ok(before) => {
                                p.undo.push(before);
                                p.said = format!("{joint}'s limits written in the assembly");
                                reload = true;
                            }
                            Err(why) => p.said = why,
                        },
                        Err(why) => p.said = why,
                    }
                }
                RobotAct::Export => p.said = robot_write(&p.file),
            }
        }
        if reload {
            self.robot_reload(&mut p);
        }
        self.shell.robot = Some(p);
    }

    /// The source assembly saved, so the robot's export (which reads the file) sees the edit.
    fn save_source(&mut self) -> Result<(), String> {
        match &mut self.fg {
            Some(s) => s.save(),
            None => Ok(()),
        }
    }

    /// Each frame: the parts where the panel's joint values put them. True when the view moved.
    pub(super) fn robot_tick(&mut self) -> bool {
        let moved = self.robot_step();
        // the joints' names where the arrows are now: after this tick's framing and placing (an
        // idle page draws no frame after this one to put them right)
        self.robot_labels();
        moved
    }

    fn robot_step(&mut self) -> bool {
        if self.shell.robot.as_ref().is_some_and(|p| !p.out.is_empty()) {
            self.robot_acts();
        }
        if self.shell.robot.as_ref().is_some_and(|p| p.stale)
            && let Some(mut p) = self.shell.robot.take()
        {
            p.stale = false;
            self.robot_reload(&mut p);
            self.shell.robot = Some(p);
        }
        let want = self.view_px();
        let Some(p) = &mut self.shell.robot else {
            return false;
        };
        // framed on entering (docs/ux/STANDARD.md §2): the robot at its drive pose, in the view
        // its browser and sheet leave, once that view has its size and the parts their places
        if p.open
            && !p.framed
            && !p.changed
            && p.view.is_some()
            && let Some(v) = &mut self.view
            && v.nav.size == want
        {
            p.framed = true;
            // the robot at its drive pose framed by the shared helper (docs/ux/STANDARD.md §2):
            // the view is already what the browser and the sheet leave, so nothing is covered
            match v.scene.shown_box() {
                Some((lo, hi)) => {
                    let (w, h) = (v.nav.size.0 as f32, v.nav.size.1 as f32);
                    let b = crate::frame::Bounds::new(lo, hi);
                    let mut c = crate::frame::frame(
                        b,
                        crate::frame::ViewRect::full(w, h),
                        crate::frame::Framing::default(),
                        &[],
                    )
                    .camera;
                    // the same picture by the user's parallel lens, if theirs is one
                    if v.nav.camera.parallel {
                        c.set_parallel(true, b.radius());
                    }
                    // the robot itself, not its box, spanning the fill: its parts' corners as
                    // seen from that direction, centred, the lens (or distance) made to fit them
                    tighten(
                        &mut c,
                        &v.scene.shown_corners(),
                        w / h.max(1.0),
                        crate::frame::Framing::default().fill,
                    );
                    v.nav.cut_to(c);
                }
                None => v.nav.fit_all(&v.scene),
            }
            v.dirty = true;
            return true;
        }
        if !p.changed {
            return false;
        }
        let (Some(view), Some((occ, _)), Some(v)) = (&p.view, &self.fg_asm, &mut self.view) else {
            return false;
        };
        let frames = view.place(&p.q);
        let mut moved = 0;
        for (path, f) in view.occurrences(&frames) {
            if let Some(pl) = occ.iter().find(|o| o.path == path).and_then(|o| o.placement)
                && pl < v.scene.placements.len()
            {
                v.scene.set_rows(pl, &crate::fg::rows_of(&f));
                moved += 1;
            }
        }
        if moved > 0 {
            v.dirty = true;
            p.changed = false;
        }
        moved > 0
    }
}

/// An edit of the URDF setup on disk: the text before it, for Undo.
pub fn robot_edit(file: &str, e: &forge_urdf::robot::Edit) -> Result<String, String> {
    let before = forge_dirs::fs::read_to_string(file).map_err(|e| format!("{file}: {e}"))?;
    let after = forge_urdf::robot::edit(&before, e)?;
    forge_dirs::fs::write(file, &after).map_err(|e| format!("{file}: {e}"))?;
    Ok(before)
}

/// The setup's URDF written beside it, as `forgecad export F urdf` writes it: the same export
/// (`setup_export`) into the same folder (`forge_urdf::setup::out_dir`), the same files byte for
/// byte. Unknown effort and velocity refuse here as there (not written as placeholders).
pub fn robot_write(file: &str) -> String {
    let e = match setup_export(file, None, false) {
        Ok(Ok(e)) => e,
        Ok(Err(e)) => return format!("not exported: {}: {}", e.kind(), e.text()),
        Err(e) => return e,
    };
    let out = PathBuf::from(urdf::setup::out_dir(file));
    for (n, b) in e.files() {
        let p = out.join(n);
        if let Some(d) = p.parent()
            && let Err(e) = forge_dirs::fs::create_dir_all(d)
        {
            return e.to_string();
        }
        if let Err(e) = forge_dirs::fs::write(&p, b) {
            return e.to_string();
        }
    }
    format!("wrote {}", out.display())
}

fn base(file: &str) -> String {
    Path::new(file)
        .file_name()
        .map_or_else(|| file.to_string(), |n| n.to_string_lossy().into_owned())
}

/// A setup of the first convention's name renamed to the name now (`arm2_robot.fg` →
/// `arm2.urdf.fg`), beside it; refused where that name is taken.
fn setup_rename(p: &mut RobotPanel) -> Result<String, String> {
    let from = Path::new(&p.file);
    let new = forge_lang::robot::renamed(&base(&p.file)).ok_or("already named as setups are")?;
    let to = from.with_file_name(&new);
    if forge_dirs::fs::exists(&to) {
        return Err(format!("{new} is there already: not renamed"));
    }
    forge_dirs::fs::rename(from, &to).map_err(|e| format!("{}: {e}", from.display()))?;
    let old = base(&p.file);
    p.file = to.to_string_lossy().into_owned();
    p.undo.clear();
    Ok(format!("renamed {old} to {new}"))
}

/// An axis arrow from `at` along unit `d`, `len` long: its tip, and its head's two barbs.
fn arrow(at: [f32; 3], d: forge_math::Vec3, len: f32) -> ([f32; 3], [[f32; 3]; 2]) {
    let d = [d.x as f32, d.y as f32, d.z as f32];
    let tip = [0, 1, 2].map(|i| at[i] + d[i] * len);
    // a direction across the axis: world x, or y where the axis is near x
    let side = if d[0].abs() < 0.9 {
        [1.0, 0.0, 0.0]
    } else {
        [0.0, 1.0, 0.0]
    };
    let k = side[0] * d[0] + side[1] * d[1] + side[2] * d[2];
    let mut n = [0, 1, 2].map(|i| side[i] - d[i] * k);
    let m = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt().max(1e-6);
    n = n.map(|x| x / m);
    let (back, wide) = (len * 0.22, len * 0.1);
    let barb = |s: f32| [0, 1, 2].map(|i| tip[i] - d[i] * back + n[i] * wide * s);
    (tip, [barb(1.0), barb(-1.0)])
}

/// A framed camera brought to its subject's points: centred on them as seen, and the parallel
/// lens's field (or the eye's distance) set so they span `fill` of the view's shorter side.
fn tighten(c: &mut crate::camera::Camera, pts: &[[f32; 3]], aspect: f32, fill: f32) {
    use crate::camera::dot;
    if pts.is_empty() {
        return;
    }
    let (_, right, up) = c.axes();
    let (mut x0, mut x1, mut y0, mut y1) = (f32::MAX, f32::MIN, f32::MAX, f32::MIN);
    for p in pts {
        let q = [0, 1, 2].map(|i| p[i] - c.target[i]);
        let (x, y) = (dot(q, right), dot(q, up));
        (x0, x1, y0, y1) = (x0.min(x), x1.max(x), y0.min(y), y1.max(y));
    }
    let (dx, dy) = ((x0 + x1) * 0.5, (y0 + y1) * 0.5);
    c.target = [0, 1, 2].map(|i| c.target[i] + right[i] * dx + up[i] * dy);
    // half the height the view must show: the points' height, or their width over the aspect
    let half = ((y1 - y0) * 0.5).max((x1 - x0) * 0.5 / aspect.max(1e-3)) / fill.clamp(0.05, 1.0);
    if half <= 0.0 {
        return;
    }
    if c.parallel {
        c.fovy = (half / c.dist).atan() * 2.0;
    } else {
        // the eye outside every point of the subject
        let reach = pts
            .iter()
            .map(|p| [0, 1, 2].map(|i| p[i] - c.target[i]))
            .map(|q| dot(q, q).sqrt())
            .fold(0.0_f32, f32::max);
        c.dist = (half / (c.fovy * 0.5).tan()).max(reach * 1.1);
    }
}
