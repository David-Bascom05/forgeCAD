//! Environments' host side (shell/env): into and out of one with the view's selection dropped,
//! and an environment asked by name (a deep link, `--env`, the agent) entered once the document
//! it is for has built.

use super::Gui;
use crate::shell::env::EnvId;
use crate::shell::mode_view::ModeView;
use crate::shell::sheet::SheetCmd;

impl Gui {
    /// Into an environment: the view's selection dropped, as a dialog drops it.
    pub fn env_enter(&mut self, id: EnvId) {
        if id == EnvId::FlatPattern {
            return self.sheet_cmd(SheetCmd::FlatPattern);
        }
        // the Machine Builder takes the view for its machine's scene: the host opens it
        if id == EnvId::MachineBuilder && self.shell.machine.is_none() {
            if let Some(why) = self.shell.env_blocked() {
                self.shell.status = format!("{}: {why}", id.name());
                return;
            }
            if self.shell.env.is_some() {
                self.env_exit();
            }
            self.machine_toggle();
            self.shell.env_sync();
            return;
        }
        if self.shell.enter_env(id).is_ok()
            && let Some(v) = &mut self.view
        {
            v.nav.selected.clear();
            v.clicked.clear();
            v.dirty = true;
            self.env_frame_view();
        }
    }

    /// The subject framed from the 3/4 view as an environment opens (docs/ux/STANDARD.md §2):
    /// centred in the view, the projection kept as it was.
    fn env_frame_view(&mut self) {
        let Some(v) = &mut self.view else { return };
        // the box the scene shows (as Fit All frames it), else its bounding sphere's
        let subject = match v.scene.shown_box() {
            Some((lo, hi)) => crate::frame::Bounds::new(lo, hi),
            None => {
                let (c, r) = v.scene.bounds();
                if r.is_nan() || r <= 0.0 {
                    return;
                }
                crate::frame::Bounds::new([c[0] - r, c[1] - r, c[2] - r], [c[0] + r, c[1] + r, c[2] + r])
            }
        };
        let (w, h) = v.nav.size;
        let view = crate::frame::ViewRect::full(w as f32, h as f32);
        let mut cam = crate::frame::frame(subject, view, crate::frame::Framing::default(), &[]).camera;
        cam.parallel = v.nav.camera.parallel;
        v.nav.go_to(cam);
        v.dirty = true;
    }

    /// Out of the environment in.
    pub fn env_exit(&mut self) {
        if self.shell.env == Some(EnvId::FlatPattern) {
            return self.sheet_cmd(SheetCmd::Folded);
        }
        if self.shell.env == Some(EnvId::MachineBuilder) {
            self.machine_toggle();
            self.shell.env_sync();
            return;
        }
        self.shell.exit_env();
        if let Some(v) = &mut self.view {
            v.dirty = true;
        }
    }

    /// An environment by its key or name ("exit" leaves the one in): what is in after, or why
    /// not. The agent's `environment` tool and `env_asked` come here.
    pub fn env_named(&mut self, name: &str) -> Result<Option<EnvId>, String> {
        match name.trim().to_lowercase().as_str() {
            "exit" | "none" | "design" | "" => {
                self.env_exit();
                return Ok(None);
            }
            _ => {}
        }
        let id = EnvId::parse(name).ok_or_else(|| {
            format!(
                "no environment `{name}`; there are: {}",
                EnvId::ALL.map(EnvId::key).join(", ")
            )
        })?;
        id.available(&self.shell)?;
        self.env_enter(id);
        match self.shell.env {
            Some(e) if e == id => Ok(Some(id)),
            // a drawing: a document of its own
            _ if id == EnvId::Drawing => Ok(None),
            _ => Err(self.shell.status.clone()),
        }
    }

    /// Each frame: the environment asked for, once the document has built (an environment
    /// reads the built part: its sheets, its thermoforms).
    pub(super) fn env_frame(&mut self) {
        let Some(name) = self.env_asked.clone() else {
            return;
        };
        // a document open and built (a file that failed to open leaves none: still waiting)
        if self.loading() || self.shell.fg.is_none() || self.fg.as_ref().is_none_or(|s| s.done != s.seq) {
            return;
        }
        self.env_asked = None;
        if let Err(why) = self.env_named(&name) {
            self.shell.status = format!("--env {name}: {why}");
        }
    }

    /// Each frame, before the chrome is drawn and after anything that may change the mode: the
    /// view's state put away for the mode left and given back for the one now shown
    /// (`shell/mode_view.rs`), and the View tab's Section button read from the view.
    pub(super) fn mode_view_frame(&mut self) {
        let now = self.shell.env;
        let Some(v) = &mut self.view else {
            self.shell.view.section = false;
            return;
        };
        let (views, i) = (&mut self.shell.mode_views, &mut self.shell.inspect);
        let camera_was = views.last_camera.unwrap_or(v.nav.camera);
        let back = views.switch(now, || ModeView {
            axis: v.nav.section.take(),
            cut: i.cut.take(),
            section_open: std::mem::take(&mut i.section_open),
            explode: std::mem::take(&mut v.nav.explode_to),
            measure: i.measure.take(),
            camera: Some(camera_was),
        });
        if let Some(back) = back {
            i.pick_plane = None;
            v.nav.section = back.axis;
            i.cut = back.cut;
            i.section_open = back.section_open;
            v.nav.explode_to = back.explode;
            i.measure = back.measure;
            if now.is_none()
                && let Some(c) = back.camera
            {
                v.nav.go_to(c);
            }
            v.dirty = true;
        }
        views.last_camera = Some(v.nav.camera);
        // the buttons that show the view's state read the view (the one value), each frame
        self.shell.view.section = v.nav.section.is_some();
        // a sketch is drawn by a parallel lens for its own while it is open (sketch-ortho): the
        // projection shown stays the user's own choice, given back to the view after it closes
        if self.shell.sketch.is_none() && v.sketch_return.is_none() {
            // where a view change is heading: a glide flips its lens only as it lands
            self.shell.view.parallel = v.nav.heading_to().parallel;
        }
        self.shell.view.tool = v.nav.tool;
    }
}
