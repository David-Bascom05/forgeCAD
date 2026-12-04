//! A machining document in the app: opened into the toolpath and stock simulation (the CAM run,
//! a view of its own with no part scene: everything is drawn from the simulation), played on
//! each frame, its geometry made for the view. The chrome is `gui_camsim_panel.rs`.

use super::Gui;
use crate::camsim::Sim;
use crate::camsim::draw::{self, Eye, PathShow, StockColour};
use crate::gui_camsim_panel::{CamSimUi, PartShow};
use crate::origin::WorldVert;
use forge_math::ipow::Powi as _;

impl Gui {
    /// The workspace's document simulated off the window's thread whenever its run is new; a
    /// finished one taken in (keeping the time shown), the workspace's focus followed.
    fn camsim_follow(&mut self) {
        let Some(w) = &self.shell.cam else {
            self.shell.camsim = None;
            return;
        };
        // a turning document is not a milling run (its removal comes later, through this
        // interface): no simulation of it, and none finished for it taken in. Its run says so
        // (the workspace ran it as turning), else its text does
        let turning = w.turning()
            || w.run.as_ref().is_some_and(|r| r.process != "milling")
            || forge_turn_lang::is_turning(&w.text);
        let job = &mut self.shell.camsim_job;
        if turning {
            crate::plat::lock(&job.slot).take();
            job.running = None;
            if self.shell.camsim.take().is_some() {
                self.shell.camsim_job.focus = None;
                if let Some(v) = &mut self.view {
                    v.dirty = true;
                }
            }
            return;
        }
        // a finished simulation
        let done = crate::plat::lock(&job.slot).take();
        if let Some((text, sim)) = done {
            job.running = None;
            let mut ui = CamSimUi::new(sim, &w.path);
            ui.src = text;
            if let Some(old) = self.shell.camsim.as_deref() {
                // the user's choices and the time carry over a regeneration
                ui.rapids = old.rapids;
                ui.played_only = old.played_only;
                ui.stock = old.stock;
                ui.colour = old.colour;
                ui.part = old.part;
                ui.tool = old.tool;
                ui.fixture = old.fixture;
                ui.checked = old.checked;
                ui.follow = old.follow;
                ui.shop_eye = old.shop_eye;
                ui.detail = old.detail;
                ui.jaw_part = old.jaw_part;
                ui.path_width = old.path_width;
                ui.tab = old.tab;
                ui.folded = old.folded;
                ui.speed = old.speed;
                ui.jump(old.t);
            } else {
                // the workspace shows the part itself
                ui.part = if self.fg.is_some() {
                    PartShow::Hidden
                } else {
                    PartShow::Ghost
                };
            }
            let first = self.shell.camsim.is_none();
            self.shell.camsim = Some(Box::new(ui));
            self.shell.camsim_job.focus = None;
            // no view to draw in (the workspace's part isn't open): one of the simulation's own
            if self.view.is_none() && self.fg.is_none() {
                self.camsim_view();
            } else if first {
                // entering the simulation frames its subject (the stock and the tool), with the
                // part's document open or not (STANDARD §2)
                self.camsim_fit();
            }
            if let Some(v) = &mut self.view {
                v.dirty = true;
            }
        }
        let Some(w) = &self.shell.cam else { return };
        // a lathe document: the simulation is milling's (forge-cam-lang): nothing to show, rather
        // than milling's refusals of every turning built-in (the section view is turning's)
        if w.turning() {
            if self.shell.camsim.take().is_some() {
                self.shell.camsim_job.focus = None;
                if let Some(v) = &mut self.view {
                    v.dirty = true;
                }
            }
            return;
        }
        // the workspace has a run of text the simulation is not of: simulate it
        if let Some(run) = &w.run {
            // keyed by the text and what its run came to: the same text run again with the
            // files it reads now there (a browser page's arrive after it opens) is simulated again
            let key = format!("{}\u{1}{}\u{1}{}", run.text, run.certification, run.ops.len());
            let have = self.shell.camsim.as_deref().map(|s| s.src.as_str());
            let job = &mut self.shell.camsim_job;
            if have != Some(key.as_str()) && job.running.as_deref() != Some(key.as_str()) {
                let (text, dir) = (run.text.clone(), w.dir.clone());
                job.running = Some(key.clone());
                let slot = job.slot.clone();
                let waker = self.waker.clone();
                crate::plat::spawn("forge-camsim", move || {
                    let sim = Sim::open(&text, &dir);
                    *crate::plat::lock(&slot) = Some((key, sim));
                    waker();
                });
            }
        }
        // the workspace's focus, when it changes
        let f = w.focus().clone();
        if self.shell.camsim_job.focus.as_ref() != Some(&f)
            && let Some(st) = self.shell.camsim.as_deref_mut()
        {
            st.take_focus(&f);
            self.shell.camsim_job.focus = Some(f);
            if let Some(v) = &mut self.view {
                v.dirty = true;
            }
        }
        // the toolpath coloured by what the workspace chose, from its run's quality measurement
        // (forge-cam-quality's per-move MoveQ): again when the choice, the simulation or the
        // measurement changes (the measurement can arrive after the choice)
        let q = w.run.as_ref().and_then(|r| r.quality.as_ref());
        if let Some(st) = self.shell.camsim.as_deref_mut() {
            let by = w.focus().colour_by;
            let key = format!("{by:?}\u{1}{}\u{1}{}", st.src, q.is_some());
            if self.shell.camsim_job.colour.as_deref() != Some(key.as_str()) {
                st.values = by.map(|c| colour_values(&st.sim, c, q));
                self.shell.camsim_job.colour = Some(key);
                if let Some(v) = &mut self.view {
                    v.dirty = true;
                }
            }
        }
    }

    /// A view with no part in it: the simulation draws everything.
    fn camsim_view(&mut self) {
        use crate::render::{self, Renderer, part_info};
        use crate::scene::{Placement, Scene};
        let parts = vec![crate::mesh::PartMesh::empty()];
        let scene = Scene::new(&part_info(&parts), vec![Placement::at(0, [0.0; 3])]);
        let renderer = Renderer::new(
            self.device.clone(),
            self.queue.clone(),
            self.adapter.clone(),
            render::OFFSCREEN,
            (16, 16),
            &parts,
            &scene,
        );
        let name = self.shell.name.clone();
        self.show_loaded(super::Loaded {
            file: None,
            name: name.clone(),
            empty: false,
            scene,
            renderer,
        });
        self.shell.name = name;
        self.camsim_fit();
    }

    /// The view fitted to what the setups' stocks hold.
    fn camsim_fit(&mut self) {
        let Some(st) = self.shell.camsim.as_deref() else {
            return;
        };
        // the subject: the stock (every setup's) and the tool's tip now
        let (mut lo, mut hi) = ([f32::INFINITY; 3], [f32::NEG_INFINITY; 3]);
        let mut grow = |p: [f64; 3]| {
            for k in 0..3 {
                lo[k] = lo[k].min(p[k] as f32);
                hi[k] = hi[k].max(p[k] as f32);
            }
        };
        for s in &st.sim.setups {
            grow(s.stock.min);
            grow(s.stock.max);
        }
        if let Some((_, tip, _)) = st.tool_now() {
            grow(tip);
        }
        // the view not under the panel (right) and the timeline (bottom), as fractions
        let vr = self.shell.view_rect;
        let free = self.shell.camsim_free(vr);
        let fx = ((vr.right() - free.right()) / vr.width().max(1.0)).clamp(0.0, 0.6);
        let fy = ((vr.bottom() - free.bottom()) / vr.height().max(1.0)).clamp(0.0, 0.6);
        if lo[0].is_finite()
            && let Some(v) = &mut self.view
        {
            let c = [0, 1, 2].map(|k| 0.5 * (lo[k] + hi[k]));
            let r =
                0.5 * ((hi[0] - lo[0]).ipow(2) + (hi[1] - lo[1]).ipow(2) + (hi[2] - lo[2]).ipow(2)).sqrt();
            // the subject's sphere at 70 % of the uncovered area's shorter side (STANDARD §2:
            // 60–75 %), from the app's 3/4 view
            let free = (
                ((v.size.0 as f32) * (1.0 - fx)).max(1.0) as u32,
                ((v.size.1 as f32) * (1.0 - fy)).max(1.0) as u32,
            );
            let mut cam = super::view_camera(c, r, self.shell.view.parallel, free);
            cam.fit_to(r / 0.7, free.0, free.1);
            // centred in the uncovered area: the target moved so the subject sits left of the
            // panel and above the timeline
            let (_, right, up) = cam.axes();
            let h_world = 2.0 * cam.dist * (cam.fovy * 0.5).tan();
            let w_world = h_world * v.size.0 as f32 / v.size.1.max(1) as f32;
            let (dx, dy) = (0.5 * fx * w_world, 0.5 * fy * h_world);
            for k in 0..3 {
                cam.target[k] += right[k] * dx - up[k] * dy;
            }
            v.nav.camera = cam;
            v.nav.home_view = Some(v.nav.camera);
            v.dirty = true;
        }
    }

    /// Every open document made again from its files as they are now: the page asks once the
    /// project's files have all come (a deep-linked file opened before them), so a part, a
    /// machining document's parts and a drawing's part that were not there yet are read.
    pub fn rebuild_open(&mut self) {
        if let Some(s) = &mut self.fg {
            s.rebuild();
        }
        // a machining document reads its parts: run again with what arrived
        self.camsim_reload();
        // a drawing's part: it read "no such file", and nothing watched the file that wasn't there
        if let Some(d) = &mut self.shell.drawing {
            d.rebuild();
        }
    }

    /// Simulates the document again (its files changed), keeping the time shown.
    pub fn camsim_reload(&mut self) {
        if let Some(st) = self.shell.camsim.as_deref_mut() {
            st.src.clear();
        }
        // the workspace's run read the files as they were: generate again with what arrived
        if let Some(w) = &mut self.shell.cam {
            w.want_run = true;
        }
        // and a frame to start it in
        (self.waker)();
    }

    /// Plays the simulation on; true while it moves.
    pub(super) fn camsim_tick(&mut self) -> bool {
        self.camsim_follow();
        let Some(st) = self.shell.camsim.as_deref_mut() else {
            return false;
        };
        let now = crate::viewer::now_ms();
        let dt = st.last_ms.map_or(0.0, |t| (now - t) / 1000.0).min(0.1);
        st.last_ms = Some(now);
        let moved = st.tick(dt);
        if let Some(v) = &mut self.view {
            if st.follow
                && let Some((_, p, _)) = st.tool_now()
            {
                v.nav.camera.target = [p[0] as f32, p[1] as f32, p[2] as f32];
            } else if st.shop_eye
                && let Some(mv) = st.sim.machine()
            {
                // the operator's view: the target fixed in the machine's base frame
                let to_part = mv.to_part(&mv.q_at(st.t));
                let cur = v.nav.camera.target;
                let base = match st.eye_anchor {
                    // still where it was last put: the same place in the machine
                    Some((b, last)) if last == cur => b,
                    // panned (or first): anchored where it is now
                    _ => to_part
                        .inverse()
                        .apply([cur[0] as f64, cur[1] as f64, cur[2] as f64]),
                };
                let p = to_part.apply(base);
                let p = [p[0] as f32, p[1] as f32, p[2] as f32];
                if p != cur {
                    v.nav.camera.target = p;
                    v.dirty = true;
                }
                st.eye_anchor = Some((base, p));
            } else {
                st.eye_anchor = None;
            }
            // the picture follows the time shown
            let key = (st.t.to_bits(), st.sim.cells(), st.colour, st.stock);
            if st.drawn_key != Some(key) || moved {
                v.dirty = true;
            }
        }
        if !st.playing {
            st.last_ms = None;
        }
        moved
    }
}

/// The simulation's triangles for this frame: opaque ones returned, translucent ones added to
/// `world`.
/// Polylines in the part's frame (a CAM op dialog's chain of edges) drawn over the simulation in
/// a setup's frame (turned over or posed as its part is), in the chosen colour.
pub fn part_lines(
    st: &CamSimUi,
    eye: &Eye,
    setup: &str,
    lines: &[Vec<[f64; 3]>],
    c: [f32; 4],
    world: &mut Vec<WorldVert>,
    behind: &mut Vec<WorldVert>,
) {
    let Some(s) = st.sim.setups.iter().find(|s| s.name == setup) else {
        return;
    };
    let map = |p: [f64; 3]| -> [f32; 3] {
        let q = match (s.turned, s.pose, &s.tilt) {
            (Some(h), _, _) => [p[0], -p[1], h - p[2]],
            (None, Some(r), _) => forge_cam::pose::apply(&r, p),
            (None, None, Some((t, _))) => t.apply(p),
            _ => p,
        };
        let q = q.map(|x| x as f32);
        // lifted two pixels toward the eye: drawn over the face it lies on, not into it
        let d = if eye.parallel {
            eye.forward
        } else {
            let v = [q[0] - eye.at[0], q[1] - eye.at[1], q[2] - eye.at[2]];
            let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt().max(1e-6);
            v.map(|x| x / l)
        };
        let k = 2.0
            * eye.mm_px
            * if eye.parallel {
                1.0
            } else {
                (q[0] - eye.at[0]).hypot(q[1] - eye.at[1]).hypot(q[2] - eye.at[2])
            };
        [q[0] - d[0] * k, q[1] - d[1] * k, q[2] - d[2] * k]
    };
    // where the stock or a body covers it, seen dimly through
    let dim = [c[0], c[1], c[2], c[3] * 0.45];
    for l in lines {
        for w in l.windows(2) {
            let (a, b) = (map(w[0]), map(w[1]));
            draw::ribbon(eye, a, b, 4.0, c, world);
            draw::ribbon(eye, a, b, 4.0, dim, behind);
        }
    }
}

/// The camera as the simulation's drawing sees it: where the eye is, and a pixel's size.
pub fn eye_of(cam: &crate::camera::Camera, size: (u32, u32)) -> Eye {
    let (forward, _, _) = cam.axes();
    let px = cam.dist * (cam.fovy * 0.5).tan() * 2.0 / size.1.max(1) as f32;
    Eye {
        at: cam.eye(),
        forward,
        parallel: cam.parallel,
        mm_px: if cam.parallel { px } else { px / cam.dist.max(1e-6) },
    }
}

pub fn geometry(
    st: &mut CamSimUi,
    cam: &crate::camera::Camera,
    size: (u32, u32),
    world: &mut Vec<WorldVert>,
) -> Vec<WorldVert> {
    let mut solid = Vec::new();
    let (forward, _, _) = cam.axes();
    let px = cam.dist * (cam.fovy * 0.5).tan() * 2.0 / size.1.max(1) as f32;
    let eye = Eye {
        at: cam.eye(),
        forward,
        parallel: cam.parallel,
        mm_px: if cam.parallel { px } else { px / cam.dist.max(1e-6) },
    };
    let setup = st.setup_now();
    // the stock, as played to now (its mesh kept until the time or the colouring changes)
    if st.stock {
        let key = (st.t.to_bits(), st.sim.cells(), st.colour, true);
        if st.drawn_key != Some(key) {
            let colour = st.colour;
            let tol = st.sim.setups.get(setup).map_or(0.01, |s| s.tol) as f32;
            let t = st.t;
            let mut mesh = std::mem::take(&mut st.stock_mesh);
            mesh.clear();
            if st.sim.stock_at(t).is_some() {
                // the detail window about the tool (the material's own look: its cusps and
                // stepover), drawn in place of the whole grid's columns under it
                let hole = if st.detail && (colour == StockColour::Material || colour.tinted()) {
                    st.sim.detail_near(t, !st.playing).map(|(z, cols)| {
                        draw::stock(z, None, colour, tol, &mut mesh);
                        cols
                    })
                } else {
                    None
                };
                if let Some((z, s)) = st.sim.stock_shown() {
                    draw::stock_but(
                        z,
                        st.sim.part_maps.get(s).and_then(|m| m.as_ref()),
                        colour,
                        tol,
                        hole,
                        &mut mesh,
                    );
                }
            }
            st.stock_mesh = mesh;
            st.drawn_key = Some(key);
        }
        solid.extend_from_slice(&st.stock_mesh);
    } else {
        st.drawn_key = None;
    }
    // the part
    if let Some(tris) = st.sim.part_tris.get(setup) {
        match st.part {
            PartShow::Hidden => {}
            PartShow::Ghost => draw::part(tris, 0.22, world),
            PartShow::Solid => draw::part(tris, 1.0, &mut solid),
        }
    }
    // cutting soft jaws: the part they will hold is not there. It is where it will sit in them
    // (the gripping setup's part, in the same frame): faint, only if asked, while they are cut;
    // seated, solid, once the setup's last op is done
    if let Some(grip) = st.sim.setups.get(setup).and_then(|s| s.jaws_for)
        && let Some(tris) = st.sim.part_tris.get(grip)
    {
        let done = st
            .sim
            .tl
            .ops
            .iter()
            .filter(|o| o.setup == setup)
            .map(|o| o.t1)
            .fold(f64::NEG_INFINITY, f64::max);
        if st.t >= done - 1e-9 {
            draw::part(tris, 1.0, &mut solid);
        } else if st.jaw_part {
            draw::part(tris, 0.15, world);
        }
    }
    // the workholding
    if st.fixture
        && let Some(s) = st.sim.setups.get(setup)
    {
        let colour = |body: bool| {
            if body {
                draw::look::VISE_BODY
            } else {
                draw::look::FIXTURE
            }
        };
        if s.holding.is_empty() {
            // an old record's boxes, as the checks hold them: the bed (painted iron), its jaws and
            // parallels (steel)
            for (k, (_, lo, hi)) in s.fixture.iter().enumerate() {
                draw::solid_box(*lo, *hi, colour(s.fixture_body.get(k) == Some(&true)), &mut solid);
            }
        } else {
            // a library device: each body its real part, posed, where it is downloaded; else its
            // own tight primitives (never the checker's enclosing boxes, which reach past it)
            for b in &s.holding {
                let mesh = b.part.as_ref().and_then(|(p, m, t)| {
                    let tr = crate::camsim::machine::holding_part(p)?;
                    Some((tr, *m, *t))
                });
                match mesh {
                    Some((tr, m, t)) => {
                        let c = colour(b.body);
                        let ap = |v: [f64; 3]| {
                            [
                                m[0][0] * v[0] + m[0][1] * v[1] + m[0][2] * v[2],
                                m[1][0] * v[0] + m[1][1] * v[1] + m[1][2] * v[2],
                                m[2][0] * v[0] + m[2][1] * v[1] + m[2][2] * v[2],
                            ]
                        };
                        solid.reserve(tr.tri.len() * 3);
                        for tri in &tr.tri {
                            for &k in tri {
                                let p = ap(tr.pos[k as usize]);
                                let n = ap(tr.nrm[k as usize]);
                                solid.push(crate::origin::WorldVert {
                                    at: [(p[0] + t[0]) as f32, (p[1] + t[1]) as f32, (p[2] + t[2]) as f32],
                                    colour: draw::shade_pub(c, [n[0] as f32, n[1] as f32, n[2] as f32]),
                                });
                            }
                        }
                    }
                    None => {
                        for (lo, hi) in &b.boxes {
                            draw::solid_box(*lo, *hi, colour(b.body), &mut solid);
                        }
                    }
                }
            }
        }
    }
    // the tool at the time shown, red where a failed check's move now names it
    if st.tool
        && let Some((tool, p, i)) = st.tool_now()
        && let Some(tu) = st.sim.cam.sim_tools().get(tool)
    {
        let g = st.sim.tl.segs[i];
        // which part of it: the cutter alone, the shank and holder alone, or the whole
        let fail = st
            .sim
            .markers
            .iter()
            .filter(|m| m.severe() && m.op == Some(g.op as usize) && (m.t - st.t).abs() <= g.dt.max(1e-6))
            .fold(crate::camsim::tools::Hit::None, |h, m| {
                h.and(crate::camsim::tools::Hit::of(&m.part))
            });
        match st.sim.looks.get(tool) {
            Some(lk) => {
                crate::camsim::tools::draw(lk, p, st.spin, fail, &mut solid);
                crate::camsim::tools::edges(lk, p, st.spin, &eye, world);
                crate::camsim::tools::ghost(lk, p, world);
            }
            None => draw::tool(&tu.shape, p, fail != crate::camsim::tools::Hit::None, &mut solid),
        }
    }
    // the machine about the part, when its run plays; a body in a collision now, red
    if st.machine
        && let Some(mv) = st.sim.machine()
    {
        let hit: Vec<String> = mv
            .run
            .contacts
            .contacts
            .iter()
            .filter(|c| {
                let g = &mv.run.tl.segments[c.segment];
                st.t >= g.t0 && st.t <= g.t0 + g.t_stop.max(g.t_min)
            })
            .flat_map(|c| [c.a.clone(), c.b.clone()])
            .collect();
        mv.draw_with(st.t, &hit, &mut solid, world);
        if st.checked {
            mv.draw_checked(st.t, world);
        }
    }
    // the toolpath
    let show = PathShow {
        setup: Some(setup),
        ops: &st.show_ops,
        rapids: st.rapids,
        upto: Some(st.t),
        played_only: st.played_only,
        width: st.path_width,
        picked: st.picked,
        values: st.values.as_ref(),
        selected: st.selected_op,
    };
    draw::toolpath(&st.sim.tl, &eye, &show, world);
    // the leftover regions (G4, exact), once their setup is done
    for m in &st.sim.markers {
        if let Some((b, z0, z1)) = m.region
            && m.setup == setup
            && st.t + 1e-9 >= m.t
        {
            draw::box_edges(
                &eye,
                [b[0], b[1], z0],
                [b[2], b[3], z1],
                1.5,
                draw::lin(0xF08A24, 0.9),
                world,
            );
        }
    }
    solid
}

impl Gui {
    /// Drives the simulation by words (the page's `app_camsim`, tests, a host): `t=SECONDS`,
    /// `at=FRACTION`, `play`, `pause`, `colour=material|compare`, `part=hidden|ghost|solid`,
    /// `tab=program|display|checks|moves`, `follow=0|1`, `rapids=0|1`, `played=0|1`,
    /// `stock=0|1`, `cells=N`, `speed=X`, `op=N` (to op N's start), `marker=N` (to marker N),
    /// `locate=OP,PATH,MOVE,S`; several separated by `;`.
    pub fn camsim_command(&mut self, cmds: &str) -> Result<(), String> {
        let st = self
            .shell
            .camsim
            .as_deref_mut()
            .ok_or("no machining document is open")?;
        let mut refit = false;
        for cmd in cmds.split(';').map(str::trim).filter(|c| !c.is_empty()) {
            let (k, v) = cmd.split_once('=').unwrap_or((cmd, ""));
            let num = || {
                v.parse::<f64>()
                    .map_err(|_| format!("`{cmd}`: a number after `=`"))
            };
            let on = || Ok::<bool, String>(matches!(v, "1" | "true" | "on"));
            match k {
                "t" => st.jump(num()?),
                "at" => {
                    let total = st.total();
                    st.jump(num()? * total);
                }
                "play" => st.playing = true,
                "pause" => st.playing = false,
                "colour" | "color" => {
                    st.colour = match v {
                        "compare" => StockColour::Compare,
                        "material" | "off" => StockColour::Material,
                        "tool" => StockColour::ByTool,
                        "op" => StockColour::ByOp,
                        "surface" => StockColour::BySurface,
                        _ => return Err(format!("`{cmd}`: material, tool, op, surface or compare")),
                    }
                }
                "part" => {
                    st.part = match v {
                        "hidden" => PartShow::Hidden,
                        "ghost" => PartShow::Ghost,
                        "solid" => PartShow::Solid,
                        _ => return Err(format!("`{cmd}`: hidden, ghost or solid")),
                    }
                }
                "tab" => {
                    use crate::gui_camsim_panel::Tab;
                    st.tab = match v {
                        "program" => Tab::Program,
                        "display" => Tab::Display,
                        "checks" => Tab::Checks,
                        "moves" => Tab::Moves,
                        _ => return Err(format!("`{cmd}`: program, display, checks or moves")),
                    }
                }
                "follow" => st.follow = on()?,
                // the finer grid about the tool
                "detail" => {
                    st.detail = on()?;
                    st.drawn_key = None;
                }
                // the operator's view on a machine (`eye=shop`), or the part held still
                "eye" => match v {
                    "shop" => st.shop_eye = true,
                    "part" => st.shop_eye = false,
                    _ => return Err(format!("`{cmd}`: shop or part")),
                },
                // the part where it will sit in soft jaws, faint, while they are cut
                "jawpart" => st.jaw_part = on()?,
                // the tool's label while paused, pointer or not (for review shots)
                "label" => st.label_always = on()?,
                "source" => {
                    let want = match v {
                        "toolpath" => None,
                        "machine" => {
                            Some(st.sim.machines.iter().position(|m| m.is_ok()).ok_or_else(|| {
                                st.sim
                                    .machines
                                    .iter()
                                    .find_map(|m| m.as_ref().err().cloned())
                                    .unwrap_or_else(|| "no machine run".into())
                            })?)
                        }
                        _ => return Err(format!("`{cmd}`: toolpath or machine")),
                    };
                    let f = st.t / st.total().max(1e-9);
                    st.sim.set_source(want)?;
                    st.drawn_key = None;
                    let total = st.total();
                    st.jump(f * total);
                }
                "machine" => st.machine = on()?,
                // what the collision check takes for each body, see-through
                "checked" => st.checked = on()?,
                // the simulation's own framing: the stock and the tool's tip now (STANDARD §2)
                "fit" if v == "sim" => refit = true,
                "fit" => {
                    // the view on the stock, or on the whole machine about it
                    let mut tris = vec![];
                    match v {
                        "machine" => {
                            let mv = st.sim.machine().ok_or("`fit=machine`: no machine run plays")?;
                            mv.draw(st.t, &[], &mut tris);
                        }
                        // the tool now, close: its cutting end and the stock about it
                        "tool" => {
                            let (tool, p, _) = st.tool_now().ok_or("`fit=tool`: no tool plays now")?;
                            let tl = &st.sim.cam.sim_tools()[tool].tool;
                            let r = (0.5 * tl.dc).max(2.0);
                            let up = tl.lcf.max(4.0 * r);
                            draw::solid_box(
                                [p[0] - 1.6 * r, p[1] - 1.6 * r, p[2] - 1.5 * r],
                                [p[0] + 1.6 * r, p[1] + 1.6 * r, p[2] + up],
                                [1.0; 3],
                                &mut tris,
                            );
                        }
                        // the stock and what holds it (the vise on the table)
                        "holding" => {
                            let s = st.sim.setups.get(st.setup_now()).ok_or("no setup")?;
                            draw::solid_box(s.stock.min, s.stock.max, [1.0; 3], &mut tris);
                            for (_, lo, hi) in &s.fixture {
                                draw::solid_box(*lo, *hi, [1.0; 3], &mut tris);
                            }
                        }
                        _ => {
                            let s = st.sim.setups.get(st.setup_now()).ok_or("no setup")?;
                            draw::solid_box(s.stock.min, s.stock.max, [1.0; 3], &mut tris);
                        }
                    }
                    let (mut lo, mut hi) = ([f32::INFINITY; 3], [f32::NEG_INFINITY; 3]);
                    for w in &tris {
                        for k in 0..3 {
                            lo[k] = lo[k].min(w.at[k]);
                            hi[k] = hi[k].max(w.at[k]);
                        }
                    }
                    if let Some(view) = &mut self.view
                        && lo[0].is_finite()
                    {
                        let c = [0, 1, 2].map(|k| 0.5 * (lo[k] + hi[k]));
                        let r = 0.5
                            * ((hi[0] - lo[0]).ipow(2) + (hi[1] - lo[1]).ipow(2) + (hi[2] - lo[2]).ipow(2))
                                .sqrt();
                        view.nav.camera = super::view_camera(c, r, self.shell.view.parallel, view.size);
                        view.dirty = true;
                    }
                }
                "rapids" => st.rapids = on()?,
                "played" => st.played_only = on()?,
                // every op's path shown or not (the Display tab's per-op boxes, all at once)
                "paths" => {
                    let v = on()?;
                    st.show_ops.iter_mut().for_each(|s| *s = v);
                }
                "stock" => st.stock = on()?,
                "fixture" => st.fixture = on()?,
                "tool" => st.tool = on()?,
                "fold" => st.folded = on()?,
                "cells" => {
                    st.sim.set_cells(num()? as usize);
                    st.drawn_key = None;
                }
                "speed" => st.speed = num()?,
                "op" => st.select_op(num()? as usize),
                "marker" => {
                    let m = st
                        .sim
                        .markers
                        .get(num()? as usize)
                        .ok_or(format!("`{cmd}`: no such marker"))?;
                    let t = m.t;
                    st.issue = Some(num()? as usize);
                    st.issue_new = true;
                    st.jump(t);
                }
                "locate" => {
                    let n: Vec<f64> = v.split(',').filter_map(|x| x.trim().parse().ok()).collect();
                    if n.len() != 4 || !st.locate(n[0] as usize, n[1] as usize, n[2] as usize, n[3]) {
                        return Err(format!(
                            "`{cmd}`: locate=OP,PATH,MOVE,S of a move the program has"
                        ));
                    }
                }
                _ => return Err(format!("`{cmd}`: not a simulation word")),
            }
        }
        if refit {
            self.camsim_fit();
        }
        if let Some(v) = &mut self.view {
            v.dirty = true;
        }
        Ok(())
    }

    /// The simulation's state for a host: the time, the op, the tool's place, the verdict.
    pub fn camsim_state(&self) -> Option<forge_agent::json::Json> {
        use forge_agent::json::Json;
        let st = self.shell.camsim.as_deref()?;
        let n = |x: f64| Json::Num(x);
        let now = st.tool_now();
        let refused = st.sim.cam.ops.iter().filter(|o| o.status != "built").count();
        Some(Json::obj(vec![
            ("t", n(st.t)),
            ("total", n(st.total())),
            ("playing", st.playing.into()),
            ("ops", n(st.sim.tl.ops.len() as f64)),
            ("moves", n(st.sim.tl.segs.len() as f64)),
            ("op", st.sim.tl.op_at(st.t).map_or(Json::Null, |o| n(o as f64))),
            ("piece", now.map_or(Json::Null, |(_, _, i)| n(i as f64))),
            (
                "tip",
                now.map_or(Json::Null, |(_, p, _)| {
                    Json::Arr(p.iter().map(|x| n(*x)).collect())
                }),
            ),
            ("markers", n(st.sim.markers.len() as f64)),
            // a failed check or a machine issue (the rest: what G4 leaves, e.g. under the part)
            (
                "severe",
                n(st.sim.markers.iter().filter(|m| m.severe()).count() as f64),
            ),
            ("refused", n(refused as f64)),
            ("ok", st.sim.cam.ok.into()),
            ("certification", st.sim.cam.certification().into()),
            (
                "source",
                st.sim
                    .machine()
                    .map_or(Json::from("toolpath"), |m| Json::from(m.run.def.name.clone())),
            ),
            (
                "machine_errors",
                Json::Arr(
                    st.sim
                        .machines
                        .iter()
                        .filter_map(|m| m.as_ref().err().map(|e| Json::from(e.clone())))
                        .collect(),
                ),
            ),
        ]))
    }
}

/// The toolpath's colours for `by`: each op's measured feed moves (found by the op's name),
/// laid onto the moves played; ops not measured stay grey.
fn colour_values(
    sim: &crate::camsim::Sim,
    by: crate::shell::cam::ColourBy,
    q: Option<&forge_cam_quality::JobQ>,
) -> crate::camsim::draw::Values {
    use crate::camsim::draw::Values;
    use crate::shell::cam::ColourBy;
    let (name, unit, bands) = match by {
        ColourBy::ChipLoad => ("chip load", "mm, against the op's fz", Values::chip_bands()),
        ColourBy::Engagement => ("engagement", "degrees", Values::engagement_bands()),
    };
    let cam = &sim.cam;
    Values::of_feeds(cam, &sim.tl, name, unit, bands, &|i| {
        let o = q?.ops.iter().find(|o| o.name == cam.ops[i].name)?;
        Some(
            o.moves_q
                .iter()
                .map(|m| {
                    let v = match by {
                        ColourBy::ChipLoad => m.load,
                        ColourBy::Engagement => m.phi,
                    };
                    (m.path, v as f32, 1.0)
                })
                .collect(),
        )
    })
}
