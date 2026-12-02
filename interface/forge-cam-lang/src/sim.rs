//! What a run holds, read-only, for the app's toolpath and stock simulation (forge-render's
//! camsim): each setup's part, stock, frame and workholding, and each tool's shape. Nothing here
//! decides anything: the verdicts stay the certified checks' (`OpOut::checks`, `Cam::leftover`).

use crate::{Cam, OpPath, mm, split_code};
use forge_cam::ops::{Stock, ToolUse};
use std::path::PathBuf;

/// One setup as the simulation draws it.
#[derive(Clone, Debug)]
pub struct SimSetup {
    pub name: String,
    /// The part's source and its directory (to build and mesh it for display).
    pub part_src: String,
    pub part_dir: PathBuf,
    pub part_file: String,
    /// The part turned over about x for this setup: its frame maps the part's (x, y, z) to
    /// (x, −y, h − z) with this h. None: the part as drawn.
    pub turned: Option<f64>,
    /// The part posed by a quarter turn for this setup (`setup(.., up:, spin:)`): its frame maps
    /// the part's point p to `forge_cam::pose::apply(pose, p)`. None: not posed.
    pub pose: Option<forge_cam::pose::Rot>,
    /// The part tilted for an indexed setup (3+2): its frame maps the part's point p to
    /// `Turn::apply(p)`, and the rotaries in words ("B 30° · C 0°"). None: not indexed.
    pub tilt: Option<(forge_cam::pose::Turn, String)>,
    /// The part's box in this setup's frame.
    pub part_box: ([f64; 3], [f64; 3]),
    pub stock: Stock,
    /// The WCS origin in the part's frame (the posted text's zero).
    pub origin: [f64; 3],
    pub tol: f64,
    /// The workholding's pieces as boxes (name, min, max), in this setup's frame.
    pub fixture: Vec<(String, [f64; 3], [f64; 3])>,
    /// Per piece of `fixture`: a body of the device (its base, a riser, a plate), not a jaw or
    /// a parallel, by the workholding library's role where the device is one of its own (else
    /// an old vise's "bed").
    pub fixture_body: Vec<bool>,
    /// The plane the workholding stands on (the machine table), in this setup's frame, when
    /// known: a workholding library device's mount. None: no workholding, or an old record's
    /// boxes, which stop at the bed and say nothing of the table.
    pub table_z: Option<f64>,
    /// The workholding library's placed device, a body each, for drawing: its real part (a
    /// mesh relative to forge-workholding's data/models, posed into this setup's frame) where
    /// it has one, else its own tight primitives. Empty for an old record's boxes.
    pub holding: Vec<HoldingBody>,
    /// Its name, if it has one.
    pub fixture_name: Option<String>,
    /// The setup this one continues, turned over.
    pub from: Option<usize>,
    /// A setup that cuts soft jaws (its part is the jaws, held in their vise): the setup that
    /// then grips the part in them. The two share one frame (forge_cam::fixture::soft_jaws: the
    /// gripping setup's), so the part as that setup holds it is where it will sit in the jaws:
    /// a reference while they are cut, never material.
    pub jaws_for: Option<usize>,
}

impl Cam {
    /// Every setup, in order.
    /// For a setup that cuts soft jaws (its part is a `soft_jaw`'s jaws: no source of its own,
    /// held in their vise), the later setup held in the same named jaws whose part is a real one.
    fn jaws_for(&self, s: &crate::SetupIn) -> Option<usize> {
        let jaws = &self.parts[s.part];
        if !(jaws.src.is_empty() && jaws.hold.is_some()) {
            return None;
        }
        let name = &s.fixture.as_ref()?.name;
        self.setups.iter().position(|t| {
            t.from.is_some()
                && !std::ptr::eq(t, s)
                && t.fixture.as_ref().is_some_and(|f| &f.name == name)
                && !self.parts[t.part].src.is_empty()
        })
    }

    pub fn sim_setups(&self) -> Vec<SimSetup> {
        self.setups
            .iter()
            .map(|s| {
                let p = &self.parts[s.part];
                let (src_part, turned) = match p.turn_of {
                    Some(k) => (&self.parts[k], Some(self.parts[k].h())),
                    None => (
                        p.pose_of
                            .map(|x| x.0)
                            .or(p.tilt_of.map(|x| x.0))
                            .map_or(p, |k| &self.parts[k]),
                        None,
                    ),
                };
                let pose = p.pose_of.map(|x| x.1);
                let tilt = s
                    .index
                    .as_ref()
                    .map(|ix| (ix.turn, crate::rotary_words(&ix.joints)));
                SimSetup {
                    name: s.name.clone(),
                    part_src: src_part.src.clone(),
                    part_dir: src_part.pdir.clone(),
                    part_file: src_part.file.clone(),
                    turned,
                    pose,
                    tilt,
                    part_box: p.bbox,
                    stock: s.stock,
                    origin: s.origin,
                    tol: s.tol,
                    fixture: s.fixture.as_ref().map(|f| f.boxes()).unwrap_or_default(),
                    fixture_body: s.fixture.as_ref().map(body_pieces).unwrap_or_default(),
                    table_z: s.fixture.as_ref().and_then(|f| f.table_z),
                    holding: s.fixture.as_ref().map(holding_bodies).unwrap_or_default(),
                    fixture_name: s.fixture.as_ref().map(|f| f.name.clone()),
                    from: s.from,
                    jaws_for: self.jaws_for(s),
                }
            })
            .collect()
    }

    /// The tools the document holds, by the index an op's paths name.
    pub fn sim_tools(&self) -> &[ToolUse] {
        &self.tools
    }

    /// The paths of op `i` the simulation plays: as posted where a program posted it (what the
    /// checks were run on and their `move_index` counts), else as planned.
    pub fn sim_paths(&self, i: usize) -> &[OpPath] {
        let op = &self.ops[i];
        if op.posted.len() == op.paths.len() && !op.posted.is_empty() {
            &op.posted
        } else {
            &op.paths
        }
    }
}

/// A setup's posted program run on its machine (forge-machine): the machine as data, the
/// posted text interpreted to joint motion and timed, and every body checked through it. What
/// the machine does is the posted text's, not the toolpath's: the check Fusion leaves out.
pub struct MachineRun {
    pub def: forge_machine::MachineDef,
    /// The program it ran, and its dialect.
    pub program: String,
    pub dialect: String,
    pub text: String,
    /// The part's frame on the machine is the document's moved by `shift`: where the setup's
    /// `at:` (the WCS origin in machine coordinates) puts it; with none, the stock (or the
    /// workholding under it) centred on the part mount's datum, its bottom on it.
    pub shift: [f64; 3],
    /// The work offset used (per control letter), and whether it was the setup's own (`at:`)
    /// or placed here (the WCS origin over the datum, as above).
    pub wcs: Vec<f64>,
    pub wcs_given: bool,
    /// An indexed setup: the part's frame to the setup's (the document's frame for the setup's
    /// paths). The machine holds the part as modelled; `tip` answers in the setup's frame.
    pub turn: Option<forge_cam::pose::Turn>,
    pub tools: Vec<forge_machine::sim::SimTool>,
    pub h: Vec<(u32, f64)>,
    pub control: forge_machine::gcode::Control,
    pub tl: forge_machine::sim::Timeline,
    pub contacts: forge_machine::collide::Report,
    /// The workholding as the check took it (part frame on the machine); the stock is left
    /// to the certified checker (it changes as it is cut).
    pub work: Vec<forge_machine::collide::CBody>,
    /// The workholding's base above the part mount's datum (the table), mm, in the part's frame
    /// on the machine: 0 where it is seated (as it is placed with no `at:`), positive floating
    /// above the table, negative sunk into it. None: the setup has no workholding, or one whose
    /// table plane is unknown (`Fixture::table_z`: an old record's boxes).
    pub seat: Option<f64>,
    /// The workholding's extent in the document's part frame (lowest corner, highest).
    pub holding: Option<([f64; 3], [f64; 3])>,
    /// What holds the work: its record's name (its pieces' names begin with it) and its kind in
    /// words ("vise"; "workholding" where the library does not say).
    pub holder: Option<(String, String)>,
    /// What each checked machine body was checked on (forge_machine_lang::collision_trees).
    pub geometry: std::collections::BTreeMap<String, forge_machine_lang::Geometry>,
}

impl MachineRun {
    /// A body of the run as a person calls it: a machine body by its record's label ("right
    /// trunnion support"), a piece of the workholding as its kind's ("the vise's base"), the
    /// stock, a tool's piece.
    pub fn called(&self, raw: &str) -> String {
        if let Some(b) = self.def.bodies.iter().find(|b| b.name == raw) {
            return b.called().to_string();
        }
        if raw == "stock (as given)" {
            return "the stock".into();
        }
        if let Some((name, kind)) = &self.holder
            && let Some(piece) = raw.strip_prefix(&format!("{name} "))
        {
            let piece = piece.split(" (").next().unwrap_or(piece);
            return format!("the {kind}'s {piece}");
        }
        format!("the tool's {raw}")
    }
}

impl MachineRun {
    /// The forge-machine setup (it borrows the definition).
    pub fn setup(&self) -> forge_machine::sim::Setup<'_> {
        let mut s =
            forge_machine::sim::Setup::new(&self.def, self.control.clone()).expect("made once already");
        s.wcs = vec![(54, self.wcs.clone())];
        s.tools = self.tools.clone();
        s.h = self.h.clone();
        s.radius = self.tools.iter().map(|t| (t.t, 0.0)).collect();
        s
    }

    /// The tool tip in the document's part frame at joint values q, tool t.
    pub fn tip(&self, q: &[f64], t: u32) -> Option<[f64; 3]> {
        let (p, _) = self.setup().tip_in_part(q, t)?;
        let p = [p[0] - self.shift[0], p[1] - self.shift[1], p[2] - self.shift[2]];
        Some(self.turn.map_or(p, |t| t.apply(p)))
    }
}

fn solve3(m: [[f64; 3]; 3], b: [f64; 3]) -> Option<[f64; 3]> {
    let det = |m: [[f64; 3]; 3]| {
        m[0][0] * (m[1][1] * m[2][2] - m[1][2] * m[2][1]) - m[0][1] * (m[1][0] * m[2][2] - m[1][2] * m[2][0])
            + m[0][2] * (m[1][0] * m[2][1] - m[1][1] * m[2][0])
    };
    let d = det(m);
    if d.abs() < 1e-12 {
        return None;
    }
    let mut x = [0.0; 3];
    for (k, xk) in x.iter_mut().enumerate() {
        let mut mk = m;
        for r in 0..3 {
            mk[r][k] = b[r];
        }
        *xk = det(mk) / d;
    }
    Some(x)
}

impl Cam {
    /// Runs setup `si`'s posted program on its machine (a built-in forge-machine definition of
    /// the setup's machine name): Err says why it can't (no program posted, no such machine, a
    /// letter the control lacks, ...).
    pub fn machine_run(&self, si: usize) -> Result<MachineRun, String> {
        self.machine_run_pairs(si, false)
    }

    /// `machine_run`; `machine_only`: its check on the pairs with a machine body only.
    fn machine_run_pairs(&self, si: usize, machine_only: bool) -> Result<MachineRun, String> {
        use forge_machine::{collide, gcode, sim};
        let s = self.setups.get(si).ok_or("no such setup")?;
        let prog = self
            .programs
            .iter()
            .find(|p| p.setups.contains(&si) && p.text.is_some())
            .ok_or_else(|| format!("setup {}: no program posted for it", s.name))?;
        let text = prog.text.clone().expect("found with text");
        // the one machine list's record (read once), not the built-ins parsed again
        let mut def = crate::machines::record(&s.machine)
            .cloned()
            .ok_or_else(|| format!("machine `{}` is not one forge-machine defines", s.machine))?;
        // a pair proven apart on meshes that are not the shipped ones is checked per job
        // (said by machine_checks)
        forge_machine_lang::apart::standing(&mut def, &forge_machine_lang::host_meshes(&s.machine));
        let control = match &prog.post_file {
            // the user's own post: the control reads the program with it
            Some((_, src)) => gcode::Control::for_machine(&def, src, 1)?,
            None => gcode::Control::for_dialect(&def, &prog.post, 1)?,
        };
        // an inch program is read by the control in inches (its inch decimals)
        let mut control = if prog.inch { control.in_inches()? } else { control };
        // a post that turns the program into an indexed setup's frame (TRAORI): its work
        // offsets are read with the rotaries at 0 (`IndexIn::at_traori`); its tools by name,
        // T="T<n>", as it names them
        let frames = prog.post_file.is_none()
            && forge_post::Dialect::get(&prog.post).is_ok_and(|d| !d.template("frame_rot").is_empty());
        if frames {
            control.tool_names = self.tools.iter().map(|t| (format!("T{}", t.t), t.t)).collect();
        }
        let at_of = |so: &crate::SetupIn| -> Option<[f64; 3]> {
            match (&so.index, frames) {
                (Some(ix), true) => Some(ix.at_traori),
                _ => so.at,
            }
        };
        // the tools, as stacked cylinders from the tip; their gauge length is the assembly's top
        let mut tools = vec![];
        let mut h = vec![];
        for tu in &self.tools {
            let top = tu.shape.top();
            let mut body: Vec<(f64, f64, f64)> = tu
                .shape
                .bodies
                .iter()
                .map(|b| (b.rmax, b.z0.max(0.0), b.z1))
                .filter(|(r, a, b)| *r > 0.0 && b > a)
                .collect();
            body.sort_by(|a, b| a.1.total_cmp(&b.1));
            let r = 0.5 * tu.tool.dc;
            let corner = match tu.tool.kind {
                forge_tooling::Kind::Ball => r,
                forge_tooling::Kind::Bull => tu.tool.re,
                _ => 0.0,
            };
            let m = def
                .mounts
                .iter()
                .find(|m| m.kind == forge_machine::def::MountKind::Tool)
                .ok_or("the machine has no tool mount")?;
            tools.push(sim::SimTool {
                t: tu.t,
                name: tu.tool.id.clone(),
                tip: [m.dir[0] * top, m.dir[1] * top, m.dir[2] * top],
                body,
                // a touch probe removes nothing: its ball's contact on a skip move is the trigger
                cut: if tu.probe {
                    sim::Cut::Probe { r }
                } else {
                    sim::Cut::Mill { r, corner }
                },
            });
            h.push((tu.t, top));
        }
        // an indexed setup: the part as it sits on the table, as modelled (its stock and
        // workholding in the part's frame), placed where the setup's computed work offset says
        let (stock_box, fixture) = match &s.index {
            Some(ix) => ((ix.part_stock.min, ix.part_stock.max), ix.part_fixture.as_ref()),
            None => ((s.stock.min, s.stock.max), s.fixture.as_ref()),
        };
        // the part on the machine: centred on the datum, its lowest (stock or workholding) on it
        let mut lo = stock_box.0;
        let hi = stock_box.1;
        // (a library device stands on its table plane; an old record's boxes, on their lowest)
        if let Some(f) = fixture {
            match f.table_z {
                Some(z) => lo[2] = z,
                None => {
                    for (_, a, _) in f.boxes() {
                        lo[2] = lo[2].min(a[2]);
                    }
                }
            }
        }
        let mut shift = [-0.5 * (lo[0] + hi[0]), -0.5 * (lo[1] + hi[1]), -lo[2]];
        let mut setup = sim::Setup::new(&def, control.clone()).map_err(|e| e.to_string())?;
        setup.tools = tools.clone();
        setup.h = h.clone();
        // the radius registers: the posted path is the tool centre's (comp: "wear"), so the
        // control adds the wear alone, nominally 0 (certified for any wear up to `wear:`)
        setup.radius = tools.iter().map(|t| (t.t, 0.0)).collect();
        // the work offset: the setup's own, else the joint values that put the first tool's tip
        // on the WCS origin, less its length register (the linear X, Y, Z of a 3-axis head)
        let (wcs, given) = match at_of(s) {
            // indexed: placed by the record (index_place), each setup's offset at its rotaries
            // (or at 0, under TRAORI)
            Some(a) if s.index.is_some() => {
                shift = s.index.as_ref().expect("indexed").shift;
                let mut w = vec![0.0; control.letters.len()];
                for (k, l) in control.letters.iter().enumerate() {
                    if let Some(i) = "XYZ".find(*l) {
                        w[k] = a[i];
                    }
                }
                (w, true)
            }
            Some(a) => {
                let mut w = vec![0.0; control.letters.len()];
                for (k, l) in control.letters.iter().enumerate() {
                    if let Some(i) = "XYZ".find(*l) {
                        w[k] = a[i];
                    }
                }
                // the part is where the offset puts it, not where a placement would: the WCS
                // origin is the first tool's tip at the offset's joint values, its length (H)
                // added on the length joint, as the control does
                let t0 = tools.first().ok_or("no tools")?;
                let mut q: Vec<f64> = def.joints.iter().map(|j| j.home).collect();
                for (k, wk) in w
                    .iter()
                    .enumerate()
                    .filter(|(k, _)| "XYZ".contains(control.letters[*k]))
                {
                    let j = setup.joint_of[k];
                    q[j] = *wk;
                    if def.length_joint.as_deref() == Some(def.joints[j].name.as_str()) {
                        q[j] += t0.tip.iter().map(|v| v * v).sum::<f64>().sqrt();
                    }
                }
                let o = setup
                    .tip_in_part(&q, t0.t)
                    .ok_or("the tool's tip is not in the part's frame")?
                    .0;
                shift = [o[0] - s.origin[0], o[1] - s.origin[1], o[2] - s.origin[2]];
                (w, true)
            }
            None => {
                let t0 = tools.first().map(|t| t.t).ok_or("no tools")?;
                let n = def.joints.len();
                let home: Vec<f64> = def.joints.iter().map(|j| j.home).collect();
                let tip = |q: &[f64]| setup.tip_in_part(q, t0).map(|x| x.0);
                let base = tip(&home).ok_or("the tool's tip is not in the part's frame")?;
                let lin: Vec<(usize, usize)> = control
                    .letters
                    .iter()
                    .enumerate()
                    .filter(|(_, l)| "XYZ".contains(**l))
                    .map(|(k, _)| (k, setup.joint_of[k]))
                    .collect();
                if lin.len() != 3 {
                    return Err("placing the work offset needs X, Y and Z".into());
                }
                let mut m = [[0.0; 3]; 3];
                for (c, &(_, j)) in lin.iter().enumerate() {
                    let mut q = home.clone();
                    q[j] += 1.0;
                    let p = tip(&q).ok_or("no tip")?;
                    for r in 0..3 {
                        m[r][c] = p[r] - base[r];
                    }
                }
                let want = [
                    s.origin[0] + shift[0],
                    s.origin[1] + shift[1],
                    s.origin[2] + shift[2],
                ];
                let x = solve3(m, [want[0] - base[0], want[1] - base[1], want[2] - base[2]])
                    .ok_or("the machine's X, Y and Z do not span space")?;
                let mut w = vec![0.0; control.letters.len()];
                for (c, &(k, j)) in lin.iter().enumerate() {
                    w[k] = home[j] + x[c];
                    if def.length_joint.as_deref() == Some(def.joints[j].name.as_str()) {
                        w[k] -= tools[0].tip.iter().map(|v| v * v).sum::<f64>().sqrt();
                    }
                }
                let _ = n;
                (w, false)
            }
        };
        setup.wcs = vec![(if s.index.is_some() { 54 + s.wcs } else { 54 }, wcs.clone())];
        // an indexed program: every setup's own offset (each computed where its part sits)
        for &o in &prog.setups {
            let so = &self.setups[o];
            if o == si || so.index.is_none() {
                continue;
            }
            if let Some(a) = at_of(so) {
                let mut w = vec![0.0; control.letters.len()];
                for (k, l) in control.letters.iter().enumerate() {
                    if let Some(i) = "XYZ".find(*l) {
                        w[k] = a[i];
                    }
                }
                setup.wcs.push((54 + so.wcs, w));
            }
        }
        let mv = |p: [f64; 3]| [p[0] + shift[0], p[1] + shift[1], p[2] + shift[2]];
        let tl = sim::simulate(&text, &setup).map_err(|e| e.to_string())?;
        // the workholding only: the stock changes as it is cut, and its box would call every
        // rapid over a cleared region a hit; the tool against the in-process stock is the
        // certified checker's (G2, G3), not this one's
        let mut work = vec![];
        if let Some(f) = fixture {
            for (i, (name, a, b)) in f.boxes().into_iter().enumerate() {
                // named by the device (its name, then the piece's): a vise's `base` is not
                // the machine's
                let mut body = collide::part_body(
                    &setup,
                    &format!("{} {name}", f.name),
                    &[forge_machine::def::Prim::Box {
                        min: mv(a),
                        max: mv(b),
                    }],
                    collide::Role::Fixture,
                );
                // a shaped piece (a modelled jaw, its exact faces) is here its bounding box, a
                // superset: a contact with it is possible, never claimed a Hit (the tool against
                // its exact faces is the certified checker's, G2/G3)
                body.superset = i >= f.pieces.len();
                work.push(body);
            }
        }
        // the stock as given, against the machine and the tool's holder and shank (never the
        // cutter, which cuts it): the in-process stock is always inside it, so a contact is
        // possible (collide's `superset`: never claimed a Hit); at no clearance, touching only
        let mut stock = collide::part_body(
            &setup,
            "stock (as given)",
            &[forge_machine::def::Prim::Box {
                min: mv(stock_box.0),
                max: mv(stock_box.1),
            }],
            collide::Role::Stock,
        );
        stock.superset = true;
        stock.clearance = Some(0.0);
        let mut checked = work.clone();
        checked.push(stock);
        // the machine's bodies by their collision geometry: the maker's meshes grown by their
        // sag where the host has them, else their containing envelopes; a body forgecad ships
        // no model of by its part (forge_machine_lang::collision_trees)
        let (trees, geometry) =
            forge_machine_lang::collision_trees(&def, &forge_machine_lang::host_meshes(&def.name));
        let contacts = if machine_only {
            // certification's machine check: the pairs with a machine body (the tool against
            // the stock and the workholding is the exact checker's, G2 and G3)
            let m = collide::Role::Machine;
            let keep = |a: &collide::CBody, b: &collide::CBody| a.role == m || b.role == m;
            let pairs = collide::Pairs {
                keep: &keep,
                first_only: true,
                max_spans: Some(MACHINE_SPANS),
            };
            collide::check_pairs(&setup, &tl, &checked, &trees, &pairs)
        } else {
            collide::check_with(&setup, &tl, &checked, &trees)
        };
        let holding = fixture.map(|f| {
            f.boxes().iter().fold(
                ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]),
                |(lo, hi), (_, a, b)| {
                    (
                        [lo[0].min(a[0]), lo[1].min(a[1]), lo[2].min(a[2])],
                        [hi[0].max(b[0]), hi[1].max(b[1]), hi[2].max(b[2])],
                    )
                },
            )
        });
        // the table plane where the device gives one: an old record's boxes give none (their
        // lowest is the bed's slab, not the base on the table), so nothing is said of it
        let seat = fixture.and_then(|f| f.table_z).map(|z| z + shift[2]);
        let holder = fixture.map(|f| {
            let kind = self
                .wh
                .get(&f.name)
                .map_or("workholding".to_string(), |r| r.kind.name().to_string());
            (f.name.clone(), kind)
        });

        Ok(MachineRun {
            program: prog.name.clone(),
            dialect: prog.post.clone(),
            text,
            shift,
            wcs,
            wcs_given: given,
            turn: s.index.as_ref().map(|ix| ix.turn),
            tools,
            h,
            control,
            tl,
            contacts,
            work,
            seat,
            holding,
            holder,
            geometry,
            def,
        })
    }
}

impl Cam {
    /// The rapid rates (mm/min) of setup `si`'s machine along X, Y and Z, from its forge-machine
    /// record (each linear axis's `rapid`): None when the machine is not one forge-machine defines
    /// or a rate is not published, and the simulation plays rapids at its own speed.
    pub fn sim_rapids(&self, si: usize) -> Option<[f64; 3]> {
        let s = self.setups.get(si)?;
        let def = crate::machines::record(&s.machine)?;
        let mut out = [0.0; 3];
        for (k, l) in ["X", "Y", "Z"].iter().enumerate() {
            let j = def
                .joints
                .iter()
                .find(|j| j.letter == *l && j.ty == forge_machine::def::JointType::Linear)?;
            out[k] = j.rapid.filter(|r| *r > 0.0)?;
        }
        Some(out)
    }

    /// Setup `si`'s machine's tool change, chip to chip, seconds, from its forge-machine record
    /// (`changer.change_s`); None where the machine is not one forge-machine defines or the
    /// time is not cited.
    pub fn sim_tool_change(&self, si: usize) -> Option<f64> {
        let s = self.setups.get(si)?;
        crate::machines::record(&s.machine)?.changer.as_ref()?.change_s
    }
}

/// Per piece of a fixture's boxes: a body of the device (base, riser, plate, column, module,
/// a chuck's body), not what holds (jaws, parallels, clamps, studs), by the workholding
/// library's roles where it placed the device, else an old vise's "bed".
fn body_pieces(f: &forge_cam::fixture::Fixture) -> Vec<bool> {
    use forge_workholding::Role;
    f.boxes()
        .iter()
        .map(|(name, _, _)| match &f.placed {
            Some(p) => p.bodies.iter().find(|b| &b.name == name).is_some_and(|b| {
                matches!(
                    b.role,
                    Role::Base | Role::Riser | Role::Plate | Role::Column | Role::Module | Role::ChuckBody
                )
            }),
            None => name == "bed",
        })
        .collect()
}

/// A body of a placed workholding device, as the simulation draws it.
#[derive(Clone, Debug)]
pub struct HoldingBody {
    pub name: String,
    /// The device's body (base, riser, plate..), not what holds (jaws, parallels..).
    pub body: bool,
    /// Its real part: a path relative to forge-workholding's data/models (an STL) or its parts
    /// folder (a `.fg`), and the pose from the part's own frame into the setup's (rows of the
    /// rotation, then the shift).
    pub part: Option<(String, [[f64; 3]; 3], [f64; 3])>,
    /// Its primitives' bounds (the body's own tight boxes): drawn where the part is not there.
    pub boxes: Vec<([f64; 3], [f64; 3])>,
}

fn holding_bodies(f: &forge_cam::fixture::Fixture) -> Vec<HoldingBody> {
    use forge_workholding::Role;
    let Some(p) = &f.placed else { return vec![] };
    p.bodies
        .iter()
        .map(|b| HoldingBody {
            name: b.name.clone(),
            body: matches!(
                b.role,
                Role::Base | Role::Riser | Role::Plate | Role::Column | Role::Module | Role::ChuckBody
            ),
            part: match (&b.part, &b.part_pose) {
                (Some(part), Some(pose)) => Some((part.clone(), pose.m, pose.t)),
                _ => None,
            },
            boxes: b.prims.iter().map(|q| q.grown(b.keepout).bounds()).collect(),
        })
        .collect()
}

/// What a placed setup's machine check took (`Cam::machines`): the machine, the geometry its
/// bodies were checked as, and what of the maker's model of the machine that geometry does not
/// hold (the shipped index's ledger: each checked body the model reaches outside of, how far).
#[derive(Clone, Debug, PartialEq)]
pub struct MachineNote {
    pub setup: String,
    pub machine: String,
    /// In words: "meshes, each grown 6.3 mm to hold the real surface between their facets" (every
    /// checked body by
    /// the maker's mesh), "containing envelopes (...)" (the meshes not here), "measured bodies"
    /// (a record measured on a maker's model, with no mesh of it), "record's bodies".
    pub against: String,
    /// What each checked machine body was checked on: "mesh" (the maker's, grown by its sag),
    /// "envelope" (holding that), "part" (its `.fg` part), "prims" (its record's envelope).
    pub geometry: Vec<(String, String)>,
    /// (body, mm): where the maker's model reaches outside the checked body, and how far.
    pub gaps: Vec<(String, f64)>,
    /// The work offset that seats its workholding on the table, where `at:` does not
    /// (WorkholdingOffTable, or the warning above the table): the fix, as `with_at` applies it.
    pub fix_at: Option<[f64; 3]>,
    /// The machine's bodies a contact refused the program on (MachineCollision), and what met
    /// them, in words: ("right trunnion support", "the vise's base"), each pair once.
    pub contacts: Vec<(String, String)>,
    /// What a person calls the machine ("Haas UMC-750"), and its bodies (name, label).
    pub machine_label: String,
    pub labels: Vec<(String, String)>,
    /// What holds the work, in words ("vise", "workholding"), and its label (the record's
    /// `label` word, else its name).
    pub device: String,
    pub device_label: String,
    /// How far `fix_at` moves the work offset in z, mm (up: positive).
    pub seat_by: f64,
}

/// `src` with setup `setup`'s work offset set to `at` (its `at: (..)` replaced, or added after
/// its `tol:`/last argument where it has none): the fix a MachineNote offers. None where the
/// setup's statement is not found.
pub fn with_at(src: &str, setup: &str, at: [f64; 3]) -> Option<String> {
    let new = format!("at: ({}, {}, {})", mm(at[0]), mm(at[1]), mm(at[2]));
    let mut out = String::with_capacity(src.len() + 32);
    let mut done = false;
    for line in src.split_inclusive('\n') {
        let head = line.trim_start();
        let is_setup = !done
            && head.starts_with(setup)
            && head[setup.len()..].trim_start().starts_with('=')
            && head.contains("setup(");
        if !is_setup {
            out.push_str(line);
            continue;
        }
        done = true;
        if let Some(i) = line.find("at: (") {
            let j = i + line[i..].find(')')? + 1;
            out.push_str(&line[..i]);
            out.push_str(&new);
            out.push_str(&line[j..]);
        } else {
            // before the statement's closing parenthesis
            let j = line.rfind(')')?;
            out.push_str(&line[..j]);
            out.push_str(&format!(", {new}"));
            out.push_str(&line[j..]);
        }
    }
    done.then_some(out)
}

impl MachineNote {
    /// Whether a body was checked on its containing envelope (its maker's mesh not here): a
    /// plan the mesh would clear may be refused.
    pub fn on_envelopes(&self) -> bool {
        self.geometry.iter().any(|(_, g)| g == "envelope")
    }

    /// What it was checked against, short (a chip): "meshes (each grown 6.3 mm for their facets)",
    /// "containing envelopes (meshes not here)", else `against`.
    pub fn short(&self) -> String {
        if self.on_envelopes() {
            "containing envelopes (meshes not here)".into()
        } else if self.geometry.iter().any(|(_, g)| g == "mesh") {
            let grown = self
                .against
                .split("grown ")
                .nth(1)
                .and_then(|x| x.split(' ').next())
                .unwrap_or("");
            format!("meshes (each grown {grown} mm for their facets)")
        } else {
            self.against.clone()
        }
    }

    /// What a person calls body `b` of the machine.
    pub fn called<'a>(&'a self, b: &'a str) -> &'a str {
        self.labels
            .iter()
            .find(|(n, _)| n == b)
            .map_or(b, |(_, l)| l.as_str())
    }

    /// For a person: what certified this setup on its machine, and what that does not cover.
    pub fn words(&self) -> String {
        let held = if self.device_label.is_empty() {
            String::new()
        } else {
            format!(", the work held in the {}", self.device_label)
        };
        if self.gaps.is_empty() {
            return format!("checked against {}'s {}{held}", self.machine_label, self.against);
        }
        let g: Vec<String> = self
            .gaps
            .iter()
            .map(|(b, mm)| format!("{} (up to {} mm outside)", self.called(b), mm_up(*mm)))
            .collect();
        format!(
            "checked against {}'s {}{held}; known uncontained machine regions (the maker's model reaches outside the checked bodies there, unchecked): {}",
            self.machine_label,
            self.against,
            g.join(", ")
        )
    }
}

/// What a machine was checked against, in words, from each body's geometry (`MachineNote`).
fn against(g: &std::collections::BTreeMap<String, forge_machine_lang::Geometry>, unshipped: bool) -> String {
    use forge_machine_lang::Geometry;
    let sag = g
        .values()
        .filter_map(|x| match x {
            Geometry::Mesh { sag } => Some(*sag),
            _ => None,
        })
        .fold(0.0f64, f64::max);
    let mesh = g.values().filter(|x| matches!(x, Geometry::Mesh { .. })).count();
    let env: Vec<&str> = g
        .iter()
        .filter(|(_, x)| **x == Geometry::Envelope)
        .map(|(b, _)| b.as_str())
        .collect();
    match (mesh, env.is_empty()) {
        (0, true) if unshipped => "record's bodies".into(),
        (0, true) => "measured bodies".into(),
        (0, false) => "containing envelopes (boxes holding the maker's meshes, each grown to hold the real surface between their facets: the meshes are not here)".into(),
        (_, true) => format!(
            "meshes, each grown {} mm to hold the real surface between their facets",
            mm1(sag)
        ),
        (_, false) => format!(
            "meshes, each grown {} mm to hold the real surface between their facets, and the containing envelopes of {}",
            mm1(sag),
            env.join(", ")
        ),
    }
}

/// A length for a sentence: to 0.1 mm, no trailing zero.
fn mm1(x: f64) -> String {
    let s = format!("{:.1}", (x * 10.0).round() / 10.0);
    s.trim_end_matches(".0").to_string()
}

/// A length for a note: whole mm from 10 up, else one decimal.
fn mm_up(x: f64) -> String {
    if x >= 10.0 {
        format!("{}", x.ceil())
    } else {
        format!("{:.1}", (x * 10.0).ceil() / 10.0)
    }
}

/// How far a workholding device's base may sit off the table (the part mount's datum) before a
/// placed setup is refused, mm (the simulation's marker uses the same: forge-render camsim).
pub const SEAT_TOL: f64 = 0.01;

/// The spans certification's machine check may spend on a setup (forge_machine::collide's
/// work unit; a few seconds' worth): past it, the moves left are not checked and the reply says
/// so (a warning, `machine_collision` unfinished), never a pass of them.
pub const MACHINE_SPANS: usize = 4_000_000;

/// A machine body's label, else its name.
fn called_body(d: &forge_machine::MachineDef, name: &str) -> String {
    d.bodies
        .iter()
        .find(|x| x.name == name)
        .map_or(name.to_string(), |x| x.called().to_string())
}

impl Cam {
    /// machine_collision (G5, a placed setup on a machine forge-machine defines): each setup's
    /// posted program played on its machine (`machine_run`), the machine's bodies by their real
    /// parts (forge_machine_lang::real_trees) against the tool, its holder, the workholding and
    /// the stock as given; and the workholding seated on the table where the work offset (`at:`)
    /// puts it. A contact or a device off the table refuses the program, with where and a fix. A
    /// machine's own bodies meeting where its crash zones are not published is a warning (the
    /// simulation's possible contact, not checked). An unplaced setup is not played here (its
    /// positions are unknown: `except G5`).
    pub(crate) fn machine_checks(&mut self) {
        use forge_machine::collide::Verdict;
        // a machine forgecad ships a maker's model of, not downloaded (a clone's Git LFS
        // pointers): drawing only, so nothing checked changes; said, with how to get it
        let mut said = std::collections::BTreeSet::new();
        for s in &self.setups {
            if said.insert(s.machine.to_string())
                && let Some((_, how)) = forge_machine_builder::models::not_downloaded(&s.machine)
            {
                let called = crate::machines::record(&s.machine)
                    .map_or(s.machine.to_string(), |d| d.called().to_string());
                self.warnings.push(format!(
                    "{called}'s meshes (the maker's, Git LFS) are not downloaded: it is drawn and checked as the envelopes holding them, which may refuse what the meshes would clear (`{how}` gets them)"
                ));
            }
            // a pair its record proves apart on the maker's meshes, those meshes changed since:
            // checked in every program instead, which takes longer
            if let Some(d) = crate::machines::record(&s.machine)
                && said.insert(format!("{} apart", s.machine))
            {
                let mut def = d.clone();
                for (a, b) in forge_machine_lang::apart::standing(
                    &mut def,
                    &forge_machine_lang::host_meshes(&s.machine),
                ) {
                    self.warnings.push(format!(
                        "{}: its {} and {} were proven apart on meshes other than these, so they are checked against each other along the program (`forgecad machine model apart {} {a} {b}` proves them again)",
                        d.called(),
                        called_body(d, &a),
                        called_body(d, &b),
                        s.machine
                    ));
                }
            }
        }
        for si in 0..self.setups.len() {
            let Some(at) = self.setups[si].at else { continue };
            let Some(pi) = self
                .programs
                .iter()
                .position(|p| p.setups.contains(&si) && p.text.is_some())
            else {
                continue;
            };
            let Some(def) = crate::machines::record(&self.setups[si].machine) else {
                continue;
            };
            // GRBL changes tools by hand, the operator setting Z for each: no length register, so
            // where the head stands over the work is not in the program (forge-machine plays its
            // Z as the gauge point's)
            if self.programs[pi].post == "grbl" {
                self.warnings.push(format!(
                    "setup `{}`: machine_collision unchecked: a `grbl` program sets each tool's length by hand, so the head's place over the work is not known from it",
                    self.setups[si].name
                ));
                continue;
            }
            let own: Vec<String> = def.bodies.iter().map(|b| b.name.clone()).collect();
            let unpublished = def.zones_unpublished();
            let run = match self.machine_run_pairs(si, true) {
                Ok(r) => r,
                Err(e) => {
                    self.warnings.push(format!(
                        "setup `{}`: its program was not played on `{}` (machine_collision unchecked): {e}",
                        self.setups[si].name, self.setups[si].machine
                    ));
                    continue;
                }
            };
            let name = self.setups[si].name.clone();
            let mut refusals = Vec::new();
            // what holds the work, as a person calls it: the library's kind and label
            let fixture = self.setups[si].fixture.as_ref().map(|f| f.name.clone());
            let device = match fixture.as_deref().and_then(|f| self.wh.get(f).ok()) {
                Some(r) => (
                    r.kind.name().to_string(),
                    r.words.get("label").cloned().unwrap_or_else(|| r.name.clone()),
                ),
                None => ("workholding".to_string(), fixture.clone().unwrap_or_default()),
            };
            let machine = run.def.called().to_string();
            let what_words = |what: &str| -> String { run.called(what) };
            // what it was checked against, and what of the maker's model it does not hold
            let index = forge_machine_builder::models::shipped_index(&run.def.name).unwrap_or_default();
            let mut gaps: Vec<(String, f64, Vec<[f64; 6]>)> = Vec::new();
            for m in &index {
                if let (Some(b), Some(mm)) = (&m.body, m.uncontained) {
                    gaps.push((b.clone(), mm, m.outside.clone()));
                }
            }
            self.machines.push(MachineNote {
                setup: name.clone(),
                machine: run.def.name.clone(),
                against: against(&run.geometry, index.is_empty()),
                geometry: run
                    .geometry
                    .iter()
                    .map(|(b, g)| {
                        let k = match g {
                            forge_machine_lang::Geometry::Mesh { .. } => "mesh",
                            forge_machine_lang::Geometry::Envelope => "envelope",
                            forge_machine_lang::Geometry::Part => "part",
                            forge_machine_lang::Geometry::Prims => "prims",
                        };
                        (b.clone(), k.to_string())
                    })
                    .collect(),
                gaps: gaps.iter().map(|(b, mm, _)| (b.clone(), *mm)).collect(),
                fix_at: None,
                contacts: vec![],
                machine_label: run.def.called().to_string(),
                labels: run
                    .def
                    .bodies
                    .iter()
                    .map(|b| (b.name.clone(), b.called().to_string()))
                    .collect(),
                device: device.0.clone(),
                device_label: device.1.clone(),
                seat_by: 0.0,
            });
            // a web page carries no machine meshes (its host supplies none): said, with where to
            // get them (a page cannot run `forgecad machine model fetch`)
            if cfg!(target_arch = "wasm32")
                && run
                    .geometry
                    .values()
                    .any(|g| *g == forge_machine_lang::Geometry::Envelope)
                && !self
                    .warnings
                    .iter()
                    .any(|w| w.starts_with(&format!("{machine}'s meshes")))
            {
                self.warnings.push(format!(
                    "{machine}'s meshes are not in this page: it is drawn and checked as the envelopes holding them, which may refuse what the meshes would clear (the desktop app can fetch them)"
                ));
            }
            for w in gap_warnings(&run, &name, &gaps, &what_words) {
                self.warnings.push(w);
            }
            if let Some(g) = run.contacts.cut_short {
                let line = run.tl.segments.get(g).map_or(0, |x| x.line);
                self.warnings.push(format!(
                    "setup `{name}`: machine_collision unfinished: its check on `{}` spent its budget ({MACHINE_SPANS} spans) and stopped at line {line} of program `{}`; the moves from there on are not checked against the machine",
                    run.def.name, run.program
                ));
            }
            // the workholding into the table: its base inside the real table is a contact; above
            // it, the part is held in the air where the offset says (no contact: a warning)
            if let Some(g) = run.seat
                && g.abs() > SEAT_TOL
            {
                let fix_at = [at[0], at[1], ((at[2] - g) * 1000.0).round() / 1000.0];
                let syntax = format!(
                    "on {machine} (`{}`); in the document: `at: ({}, {}, {})`",
                    run.def.name,
                    mm(fix_at[0]),
                    mm(fix_at[1]),
                    mm(fix_at[2])
                );
                if let Some(n) = self.machines.last_mut() {
                    // to the 0.001 mm the fix is written with
                    n.fix_at = Some(fix_at);
                    n.seat_by = -g;
                }
                if g < 0.0 {
                    refusals.push((
                        "WorkholdingOffTable",
                        format!(
                            "WorkholdingOffTable: {name}: the {}'s base is {} mm into the table. Seat it on the table: raise the work offset {} mm ({syntax})",
                            device.0,
                            mm1(-g),
                            mm1(-g)
                        ),
                    ));
                } else {
                    self.warnings.push(format!(
                        "{name}: the {}'s base is {} mm above the table: the part is held in the air. Seat it on the table: lower the work offset {} mm ({syntax})",
                        device.0,
                        mm1(g),
                        mm1(g)
                    ));
                }
            }
            let mut seen = std::collections::BTreeSet::new();
            for c in &run.contacts.contacts {
                let word = match c.verdict {
                    Verdict::Hit { .. } => "hits".to_string(),
                    Verdict::Near { gap_lo, .. } if gap_lo < 0.0 => {
                        format!("may reach {} mm into", mm1(-gap_lo))
                    }
                    Verdict::Near { .. } => format!("comes within {} mm of", mm1(run.def.clearance)),
                    Verdict::Clear => continue,
                };
                if !seen.insert((c.a.clone(), c.b.clone())) {
                    continue;
                }
                let called = |n: &str| {
                    run.def
                        .bodies
                        .iter()
                        .find(|b| b.name == n)
                        .map_or(n.to_string(), |b| b.called().to_string())
                };
                let (mine_a, mine_b) = (own.contains(&c.a), own.contains(&c.b));
                if unpublished && mine_a && mine_b {
                    self.warnings.push(format!(
                        "{name}: the machine's {} {word} its {}, a possible contact the maker does not publish limits for: not checked (line {} of program `{}` on {machine}, `{}`)",
                        called(&c.b),
                        called(&c.a),
                        c.line,
                        run.program,
                        run.def.name
                    ));
                    continue;
                }
                // the machine's body named, and what of the job meets it
                let (body, what) = if mine_a { (&c.a, &c.b) } else { (&c.b, &c.a) };
                let is_work = what.as_str() == "stock (as given)" || run.work.iter().any(|w| &w.name == what);
                let (body_h, what_h) = (called(body), what_words(what));
                if let Some(n) = self.machines.last_mut() {
                    n.contacts.push((body_h.clone(), what_h.clone()));
                }
                let (fix, syntax) = if is_work && device.0 == "vise" {
                    (
                        "Move the work along the table, or turn the vise across",
                        "`at:` elsewhere, or `across:`",
                    )
                } else if is_work {
                    ("Move the work along the table", "`at:` elsewhere")
                } else {
                    (
                        "Use a longer tool or holder, or another op",
                        "`stickout:`, `holder:`",
                    )
                };
                refusals.push((
                    "MachineCollision",
                    format!(
                        "MachineCollision: {name}: {what_h} {word} the machine's {body_h}. {fix} (line {} of program `{}` on {machine} (`{}`): `{what}` against `{body}`; in the document: {syntax})",
                        c.line,
                        run.program,
                        run.def.name
                    ),
                ));
            }
            if refusals.is_empty() {
                continue;
            }
            // not released (certified "no"; export refuses it), its text kept so the simulation
            // plays it and shows the contact
            let p = &mut self.programs[pi];
            let (code, first) = refusals[0].clone();
            p.code = Some(code.into());
            p.error = Some(split_code(&first).1);
            self.ok = false;
            for (code, e) in refusals {
                let (_, words) = split_code(&e);
                self.error_codes.push((self.errors.len(), code.into()));
                self.errors.push(words);
            }
        }
    }
}

/// The run's tool and workholding against the regions of the maker's model its checked bodies
/// do not hold (`gaps`: body, how far, boxes in the base frame at home): each region a body on
/// its body's link, checked against what is not the machine's; a contact is a warning (near a
/// known gap, not checked), never a refusal or a pass of it.
fn gap_warnings(
    run: &MachineRun,
    setup: &str,
    gaps: &[(String, f64, Vec<[f64; 6]>)],
    what_words: &dyn Fn(&str) -> String,
) -> Vec<String> {
    use forge_machine::collide::{self, CBody, Role, Verdict};
    use forge_machine::def::Prim;
    let mut work = run.work.clone();
    let mut names = Vec::new();
    for (b, _, boxes) in gaps {
        let Some(body) = run.def.bodies.iter().find(|x| &x.name == b) else {
            continue;
        };
        if boxes.is_empty() {
            continue;
        }
        let name = format!("{b} (the maker's model outside it)");
        names.push((name.clone(), b.clone()));
        let bx: Vec<([f64; 3], [f64; 3])> = boxes
            .iter()
            .map(|x| ([x[0], x[1], x[2]], [x[3], x[4], x[5]]))
            .collect();
        // a tree over the boxes (the check's box-volume tree, not each box against each piece),
        // a corner of each for the probes, each box's faces for the inside test
        let probes: Vec<[f64; 3]> = bx.iter().map(|(lo, _)| *lo).collect();
        let mut tris = Vec::new();
        for (lo, hi) in &bx {
            let c = |i: usize| [0, 1, 2].map(|k| if i >> k & 1 == 1 { hi[k] } else { lo[k] });
            for f in [
                [0, 1, 3, 2],
                [4, 6, 7, 5],
                [0, 4, 5, 1],
                [2, 3, 7, 6],
                [0, 2, 6, 4],
                [1, 5, 7, 3],
            ] {
                tris.push([c(f[0]), c(f[1]), c(f[2])]);
                tris.push([c(f[0]), c(f[2]), c(f[3])]);
            }
        }
        let tree = forge_machine::mesh::Tree::new(bx.clone(), probes, tris)
            .ok()
            .map(std::sync::Arc::new);
        // its envelope: the boxes' hull (it holds them, as a body's envelope holds its part)
        let lo = [0, 1, 2].map(|k| bx.iter().map(|b| b.0[k]).fold(f64::INFINITY, f64::min));
        let hi = [0, 1, 2].map(|k| bx.iter().map(|b| b.1[k]).fold(f64::NEG_INFINITY, f64::max));
        work.push(CBody {
            name,
            link: run.def.joint_index(&body.link),
            prims: vec![Prim::Box { min: lo, max: hi }],
            ignore: vec![],
            apart: Vec::new(),
            role: Role::Machine,
            clearance: None,
            passes_stock: false,
            tree,
            superset: true,
        });
    }
    if names.is_empty() {
        return vec![];
    }
    let gap = |c: &CBody| names.iter().any(|(n, _)| *n == c.name);
    let keep =
        |a: &CBody, b: &CBody| (gap(a) && b.role != Role::Machine) || (gap(b) && a.role != Role::Machine);
    let pairs = collide::Pairs {
        keep: &keep,
        first_only: true,
        max_spans: Some(MACHINE_SPANS),
    };
    let setup_m = run.setup();
    // no machine bodies of its own here: only the regions, the tools and the workholding
    let mut bare = run.def.clone();
    bare.bodies.clear();
    let s2 = forge_machine::sim::Setup {
        def: &bare,
        ..setup_m
    };
    let rep = collide::check_pairs(&s2, &run.tl, &work, &collide::Trees::new(), &pairs);
    let mut out = Vec::new();
    for c in &rep.contacts {
        if matches!(c.verdict, Verdict::Clear) {
            continue;
        }
        let is_gap = |n: &str| names.iter().any(|(x, _)| x == n);
        let (g, what) = if is_gap(&c.a) { (&c.a, &c.b) } else { (&c.b, &c.a) };
        let body = names
            .iter()
            .find(|(n, _)| n == g)
            .map_or(g.as_str(), |(_, b)| b.as_str());
        let called = run
            .def
            .bodies
            .iter()
            .find(|x| x.name == body)
            .map_or(body, |x| x.called());
        out.push(format!(
            "{setup}: {} comes near where the real {called} of the {} reaches outside its checked body, a known region the check does not hold. Look at it in the simulation (line {} of program `{}`: `{what}` near `{body}`'s outside)",
            what_words(what),
            run.def.called(),
            c.line,
            run.program
        ));
    }
    if rep.cut_short.is_some() {
        out.push(format!(
            "{setup}: the check near the known uncontained regions of the {} spent its budget: not finished",
            run.def.called()
        ));
    }
    out
}
