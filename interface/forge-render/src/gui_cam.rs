//! The host's side of the Manufacture workspace (shell/cam): a machining document opened with its
//! part in the view, the document generated off the window's thread, the files it asks for
//! written, and in the view what the workspace has in focus: the setup's stock and work
//! offset and a located check's witness (the toolpath and its simulation are CAM-SIM's view,
//! hosted on the same tab, which reads `CamWs::focus()`).
use super::Gui;
use crate::origin::WorldVert;
use crate::shell::cam::{CamWs, run};

/// In a narrow view: the height the half-size cube takes at the top (its margin, half of
/// `viewcube::WIDGET_PX`, a margin), and the width of the tool strip at the right (its 32 px, its
/// 12 px from the edge, a margin).
const CUBE_HALF_COVER: f32 = 8.0 + 0.5 * crate::viewcube::WIDGET_PX + 8.0;
const STRIP_COVER: f32 = 32.0 + 12.0 + 8.0;

impl Gui {
    /// Opens a machining document: the workspace, over its part (opened as the view's model).
    pub(super) fn open_cam(&mut self, path: &str, text: &str) -> bool {
        let ws = CamWs::open(path, text);
        let part = ws.part_path();
        let shown = match &part {
            Some(p) if forge_dirs::fs::is_file(p) => self.open_fg(&p.display().to_string()),
            _ => false,
        };
        if !shown {
            // no part to show: the workspace alone, over an empty view
            self.fg = None;
            self.shell.fg = None;
        }
        let name = std::path::Path::new(path)
            .file_name()
            .map_or_else(|| path.to_string(), |n| n.to_string_lossy().into_owned());
        self.shell.cam = Some(ws);
        self.shell.tab = crate::shell::CAM_TAB;
        self.shell.name = name.clone();
        self.shell.status = match part {
            Some(p) if !shown => format!("{name}: its part {} could not be opened", p.display()),
            _ => format!("Opening {name}"),
        };
        true
    }

    /// Each frame: a run asked for is started, one finished is taken in, files are written.
    pub(super) fn cam_host(&mut self) {
        self.cam_reframe();
        let Some(w) = &mut self.shell.cam else { return };
        // a finished run
        let done = w.job.lock().unwrap_or_else(|e| e.into_inner()).take();
        let mut changed = false;
        // a run's quality, measured after it was taken in
        let measured = std::mem::take(&mut *w.quality_job.lock().unwrap_or_else(|e| e.into_inner()));
        let took = done.is_some();
        if let Some(r) = done {
            w.ran(r);
            changed = true;
            self.shell.status = crate::shell::cam::status_line(w);
        }
        // the one for the run shown, whichever order they ended in (the others are for texts
        // since changed)
        for (text, q) in measured {
            if let Some(r) = w.run.as_mut().filter(|r| r.text == text && r.quality.is_none()) {
                r.quality = Some(q);
                changed = true;
            }
        }
        if !took && self.shell.status.is_empty() && w.run.is_some() && w.running.is_none() {
            // nothing else to say (a view loaded after the run cleared it): the run's state
            self.shell.status = crate::shell::cam::status_line(w);
        }
        // a narrow window's turns: a sheet opened (an op's, a setup's) shows the column again
        let sheet = w.op_dlg.is_some() || w.setup_dlg.is_some();
        if sheet && !w.sheet_was {
            self.shell.column_shown = true;
        }
        w.sheet_was = sheet;
        // an export the host has not answered in 10 s: said so, with Try again
        w.export_wait(crate::viewer::now_ms());
        if let Some(a) = w.export_asked.as_ref().filter(|a| !a.waiting) {
            // a frame when the wait is up (nothing else may draw one meanwhile)
            let left = (a.at_ms + crate::shell::cam::nc::EXPORT_WAIT_MS - crate::viewer::now_ms()).max(0.0);
            self.ctx
                .request_repaint_after(std::time::Duration::from_millis(left as u64 + 20));
        }
        // what the workspace just said (an export asked, a refusal) is the shell's status too, as
        // drawn: the status bar draws the workspace's line, and what reads the shell's status
        // (the page's state, the UI audit) sees the same words
        // (once, when it is said: what comes after, "Generating", is not undone)
        if w.said != w.said_shown {
            if let Some(s) = &w.said {
                self.shell.status = s.clone();
            }
            w.said_shown = w.said.clone();
        }
        // a run asked for, none going
        if w.want_run && w.running.is_none() {
            w.want_run = false;
            let text = w.text.clone();
            let dir = w.dir.clone();
            let slot = w.job.clone();
            let waker = self.waker.clone();
            w.running = Some(text.clone());
            self.shell.status = "Generating: every op posted, read back and certified".into();
            let qslot = w.quality_job.clone();
            crate::plat::spawn("forge-cam", move || {
                // the paths shown first, then the quality measured on them (it can take longer
                // than the run): taken in only while the text is still the run's
                let r = run::run_unmeasured(&text, &dir);
                let cam = r.cam.clone();
                *slot.lock().unwrap_or_else(|e| e.into_inner()) = Some(r);
                waker();
                if let Some(cam) = cam {
                    let q = run::measure_cam(&cam);
                    qslot.lock().unwrap_or_else(|e| e.into_inner()).push((text, q));
                    waker();
                }
            });
        }
        // a check asked, none going: the run checked again off this thread
        let Some(w) = &mut self.shell.cam else { return };
        if w.want_check && w.running.is_none() {
            w.want_check = false;
            if let Some(r) = w.run.take() {
                let slot = w.job.clone();
                let waker = self.waker.clone();
                w.running = Some(r.text.clone());
                self.shell.status = "Checking: the posted paths certified again".into();
                crate::plat::spawn("forge-cam-check", move || {
                    let r = run::recheck(r);
                    *slot.lock().unwrap_or_else(|e| e.into_inner()) = Some(r);
                    waker();
                });
            }
        }
        // an adaptive op selected: clear's time on the same setup, tool and heights, off this
        // thread, once per op and run (TOOLPATH-QUALITY's alternative_clear)
        let Some(w) = &mut self.shell.cam else { return };
        if let Some(done) = w.alt_job.lock().unwrap_or_else(|e| e.into_inner()).take() {
            w.alt = Some(done);
        }
        if let (Some(op), Some(r), None) = (w.selected.clone(), w.run.as_ref(), w.running.as_ref())
            && w.stmt(&op).is_some_and(|s| s.func == "adaptive")
        {
            let key = (op.clone(), r.text.clone());
            if w.alt_asked.as_ref() != Some(&key) {
                w.alt_asked = Some(key);
                let (text, dir, slot, waker) = (
                    r.text.clone(),
                    w.dir.clone(),
                    w.alt_job.clone(),
                    self.waker.clone(),
                );
                crate::plat::spawn("forge-cam-alt", move || {
                    let q = forge_cam_quality::alternative_clear(
                        &text,
                        &dir,
                        &op,
                        &forge_cam_quality::Config::default(),
                    );
                    let got = q
                        .filter(|q| q.t_min > 0.0)
                        .map(|q| (q.t_min, q.t_scurve.max(q.t_min)));
                    *slot.lock().unwrap_or_else(|e| e.into_inner()) = Some((op, text, got));
                    waker();
                });
            }
        }
        for (path, text) in std::mem::take(&mut w.want_write) {
            w.write_gen += 1;
            // a program's `out:` folder made as it is posted
            if let Some(d) = std::path::Path::new(&path).parent()
                && !d.as_os_str().is_empty()
            {
                let _ = forge_dirs::fs::create_dir_all(d);
            }
            match forge_dirs::fs::write_atomic(&path, text.as_bytes()) {
                Ok(()) => {
                    if path == w.path {
                        w.saved = text;
                    }
                    w.said = Some(format!("Wrote {path}"));
                    self.shell.status = format!("Wrote {path}");
                }
                Err(e) => {
                    w.said = Some(format!("{path}: {e}"));
                    self.shell.status = format!("{path}: {e}");
                }
            }
        }
        if changed && let Some(v) = &mut self.view {
            v.dirty = true;
        }
    }

    /// What the view's extras depend on from the workspace.
    pub(super) fn cam_key(&self) -> usize {
        let Some(w) = &self.shell.cam else { return 0 };
        let mut h = std::hash::DefaultHasher::new();
        use std::hash::{Hash, Hasher};
        format!("{:?}", w.focus).hash(&mut h);
        w.run.as_ref().map(|r| r.text.len()).hash(&mut h);
        w.running.is_some().hash(&mut h);
        h.finish() as usize
    }

    /// The workspace's extras in the view, in the part's frame.
    pub(super) fn cam_overlay(&self, out: &mut Vec<WorldVert>, behind: &mut Vec<WorldVert>) {
        let (Some(v), Some(w)) = (&self.view, &self.shell.cam) else {
            return;
        };
        let Some(run) = &w.run else { return };
        let (cam, size, px) = (&v.nav.camera, v.size, self.pixels_per_point);
        let Some(su) = w.focus.setup.as_ref().and_then(|s| run.setup(s)) else {
            return;
        };
        // a setup that turns the part over, or machines another part (soft jaws), is not in the
        // frame the view shows
        // a lathe setup: in the part's own frame (z the spindle axis), a witness at (ρ, 0, z)
        if run.process == "turning" {
            if let Some(l) = &w.focus.locate {
                let q = [l.at[0] as f32, l.at[1] as f32, l.at[2] as f32];
                for (list, a) in [(&mut *out, 1.0), (&mut *behind, 0.9)] {
                    crate::origin::disc(q, px * 9.0, [0.05, 0.06, 0.08, a], cam, size, list);
                    crate::origin::disc(q, px * 6.0, [0.93, 0.27, 0.22, a], cam, size, list);
                }
            }
            return;
        }
        let turned = w.stmt(&su.name).is_some_and(|s| s.arg("from").is_some());
        let main = w.parts.first().map(|p| p.file.as_str());
        if turned || main != Some(su.part.as_str()) {
            return;
        }
        let o = su.origin;
        let p3 = |q: [f64; 3]| [(q[0] + o[0]) as f32, (q[1] + o[1]) as f32, (q[2] + o[2]) as f32];
        // the stock's box
        let (lo, hi) = (su.stock_min, su.stock_max);
        let c = |k: usize| {
            [
                if k & 1 == 0 { lo[0] } else { hi[0] } as f32,
                if k & 2 == 0 { lo[1] } else { hi[1] } as f32,
                if k & 4 == 0 { lo[2] } else { hi[2] } as f32,
            ]
        };
        let stock = [0.55, 0.62, 0.72, 0.9];
        for (a, b) in [
            (0, 1),
            (2, 3),
            (4, 5),
            (6, 7),
            (0, 2),
            (1, 3),
            (4, 6),
            (5, 7),
            (0, 4),
            (1, 5),
            (2, 6),
            (3, 7),
        ] {
            crate::origin::polyline(&[c(a), c(b)], px * 1.2, stock, cam, size, out);
            crate::origin::polyline(
                &[c(a), c(b)],
                px * 1.0,
                [stock[0], stock[1], stock[2], 0.35],
                cam,
                size,
                behind,
            );
        }
        // the work offset: its axes at the origin
        let len = ((hi[0] - lo[0]).max(hi[1] - lo[1]) * 0.18).max(5.0);
        for (k, col) in [
            [0.9, 0.3, 0.25, 1.0],
            [0.3, 0.75, 0.35, 1.0],
            [0.3, 0.5, 0.95, 1.0],
        ]
        .into_iter()
        .enumerate()
        {
            let mut e = [0.0; 3];
            e[k] = len;
            crate::origin::polyline(&[p3([0.0; 3]), p3(e)], px * 2.5, col, cam, size, out);
            crate::origin::polyline(
                &[p3([0.0; 3]), p3(e)],
                px * 2.0,
                [col[0], col[1], col[2], 0.5],
                cam,
                size,
                behind,
            );
        }
        // a located check's witness, seen through the part
        if let Some(l) = &w.focus.locate {
            let q = p3(l.at);
            for (list, a) in [(&mut *out, 1.0), (&mut *behind, 0.9)] {
                crate::origin::disc(q, px * 9.0, [0.05, 0.06, 0.08, a], cam, size, list);
                crate::origin::disc(q, px * 6.0, [0.93, 0.27, 0.22, a], cam, size, list);
            }
        }
    }
}

impl Gui {
    /// The properties column came or went (the view's width changed): the subject framed again
    /// in the new view, unless the camera was moved since this workspace last framed it (the
    /// user's view is theirs; the view's centre stays the projection's).
    fn cam_reframe(&mut self) {
        let vr = self.shell.view_rect;
        let free = self.shell.camsim_free(vr);
        let Some(w) = &mut self.shell.cam else { return };
        // what covers the view's bottom: the timeline, and the Document Text panel above it
        let text = if w.text_open {
            crate::shell::cam::text_panel_h(free.height()) + 4.0
        } else {
            0.0
        };
        let cover = vr.bottom() - free.bottom() + text;
        // the turning Section window over the view's bottom right: framed around as a right inset
        // or a bottom one, whichever leaves the more room (UX-LEAD: the part in what is left)
        let side = match w.section_at {
            Some(r) => {
                let right = (vr.right() - r.left()).max(0.0);
                let bottom = (vr.bottom() - r.top() - cover).max(0.0);
                let by_right = (vr.width() - right) * (vr.height() - cover);
                let by_bottom = vr.width() * (vr.height() - cover - bottom);
                if by_right >= by_bottom {
                    [right, 0.0]
                } else {
                    [0.0, bottom]
                }
            }
            None => [0.0, 0.0],
        };
        let side_changed = (w.view_side[0] - side[0]).abs() >= 1.0 || (w.view_side[1] - side[1]).abs() >= 1.0;
        if (w.view_w - vr.width()).abs() < 1.0 && (w.view_cover - cover).abs() < 1.0 && !side_changed {
            return;
        }
        let first = w.view_w == 0.0;
        // the width is taken only with a view to frame (a view made later is framed then)
        let Some(v) = &mut self.view else { return };
        w.view_w = vr.width();
        w.view_cover = cover;
        w.view_side = side;
        // moved since this workspace last framed it (by the user, or another framing): keep
        // that view and pan it so the subject's centre is the new view's (docs/ux/STANDARD.md
        // §2); else frame it whole. The first width seen with a view is framed whole: the view
        // was framed when made, maybe before the column narrowed it (a browser page builds its
        // view after the run).
        // (a window opened over it is framed around whole: the part fills what it leaves)
        let moved = !first && !side_changed && w.framed.is_some_and(|c| c != v.nav.heading_to());
        // the subject: what the scene shows (the part, the stock with the simulation's view)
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
        // a narrow view: its tool strip (the right edge) and its cube (half size, the top right)
        // cover the part where they are drawn, so it is framed clear of them (UX-LEAD)
        let (narrow_top, narrow_right) = if vr.width() < crate::nav::NARROW_VIEW_PX {
            (CUBE_HALF_COVER, STRIP_COVER)
        } else {
            (0.0, 0.0)
        };
        let view = crate::frame::ViewRect {
            width: vr.width(),
            height: vr.height(),
            // the simulation's panel is in the properties column (outside `vr`) whenever there is
            // one, docked or not yet: only its timeline covers the view
            covered: [0.0, narrow_top, side[0] + narrow_right, cover + side[1]],
        };
        // from the direction the view is seen from now, the subject at the standard's 70 %
        let (yaw, pitch) = (v.nav.camera.yaw.to_degrees(), v.nav.camera.pitch.to_degrees());
        let mut cam = crate::frame::frame_from(subject, view, 0.7, yaw, pitch);
        cam.parallel = v.nav.camera.parallel;
        if moved {
            // their zoom and direction, the subject's centre in the middle of the view
            let mut keep = v.nav.heading_to();
            keep.target = subject.center();
            cam = keep;
        }
        v.nav.go_to(cam);
        v.dirty = true;
        w.framed = Some(cam);
    }
}
