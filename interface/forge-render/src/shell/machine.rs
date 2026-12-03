//! The Machine Builder workspace (research/cam/machine-builder.md §4): the machines the search
//! order sees, a machine's definition edited field by field, its joints jogged through travel
//! with self-collision shown live, the check, and saving to the user's or the project's folder.
//!
//! The panels edit a `MachineDef` here; the host (gui_machine.rs) shows its bodies in the view,
//! rebuilding the meshes when `geom` moves and placing them when `pose` moves.
//!
//! Provenance: a value copied from a template or another machine is cited unknown ("copied");
//! editing it drops its cites, making it the user's own. "?" marks a value unknown (a cite with
//! the number kept as a stand-in until the format can hold UNKNOWN: request F1).
use super::Shell;
use super::placed::Placed as _;
use super::theme::{Theme, mono, sans, semi};
use egui::{Color32, RichText, Ui, pos2, vec2};
use forge_machine::collide::{self, Verdict};
use forge_machine::def::{
    Body, Changer, Cite, CiteStatus, JointType, Kind, MachineDef, MountKind, Prim, Reset, Side,
};
use forge_machine_builder::catalog::{self, Catalog, Level};
use forge_machine_builder::check::{self, CheckReport, EnvelopeCheck, Travel};
use forge_machine_builder::make::{self, Copied, Template};
use forge_machine_builder::models::{self, Model, Outside};
use std::path::PathBuf;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tab {
    Machine,
    Joints,
    Spindles,
    Changer,
    Mounts,
    Bodies,
    Check,
}

impl Tab {
    pub const ALL: [Tab; 7] = [
        Tab::Machine,
        Tab::Joints,
        Tab::Spindles,
        Tab::Changer,
        Tab::Mounts,
        Tab::Bodies,
        Tab::Check,
    ];
    pub fn name(self) -> &'static str {
        match self {
            Tab::Machine => "Machine",
            Tab::Joints => "Joints",
            Tab::Spindles => "Spindles",
            Tab::Changer => "Changer",
            Tab::Mounts => "Mounts",
            Tab::Bodies => "Bodies",
            Tab::Check => "Check",
        }
    }
}

/// The basis of a value the user marks unknown.
pub const USER_UNKNOWN: &str = "not known: the number is a stand-in entered in the machine builder";

pub struct MachineUi {
    /// The project's folder (the open document's), if any: `cam/machines` under it.
    pub project: Option<PathBuf>,
    pub user: Option<PathBuf>,
    pub cat: Catalog,
    cat_gen: u64,
    /// The machine being edited.
    pub def: Option<MachineDef>,
    /// Where it was loaded from (None: made here, not saved yet).
    pub origin: Option<(Level, String)>,
    /// Part files a made machine brings: written with it.
    pub parts: Vec<(String, String)>,
    /// Unsaved changes.
    pub changed: bool,
    pub tab: Tab,
    /// Joint values (def.joints order).
    pub q: Vec<f64>,
    /// Moves when the bodies or the tree change: the host rebuilds the meshes.
    pub geom: u64,
    /// Moves when q or the live verdicts change: the host places and tints the bodies.
    pub pose: u64,
    /// Moves when another machine is loaded: the host fits the view to it.
    pub fit: u64,
    /// Pairs not clear at q: (a, b, verdict).
    pub live: Vec<(String, String, bool)>,
    /// The definition's refusal (validate, validate_cites), if any.
    pub problem: Option<String>,
    pub report: Option<CheckReport>,
    pub new_name: String,
    pub template: Template,
    pub level: Level,
    pub copied: Copied,
    /// What the last action said.
    pub message: String,
    /// The joint / body / spindle / mount chosen in its tab.
    pub pick: usize,
    /// YYYY-MM-DD, for `taken`.
    pub today: String,
    /// The Bodies tab's file to attach (a path).
    pub file_in: String,
    /// The library list's search.
    pub filter: String,
    /// Hosted by the Machine Builder environment: the library is drawn in its browser
    /// (`Shell::machine_side`), not in a floating panel.
    pub in_env: bool,
    /// A library preview's ghost labels where they are on the screen (the host's, each frame).
    pub view_labels: Vec<(egui::Pos2, String)>,
    /// A long tool's section and dimensions, drawn to scale beside the view.
    pub inset: Option<crate::library_mesh::Inset>,
    /// Which library the workspace edits: "machine", or a tooling kind ("tool", "holder", ...).
    pub lib: &'static str,
    /// The tooling tab's state, while a tooling kind is chosen.
    pub tooling: Option<super::machine_tooling::ToolingUi>,
    /// The workholding tab's state, while it is chosen.
    pub workholding: Option<super::machine_workholding::WorkholdingUi>,
    /// The press-brake tab's state (punch, die or press), while one is chosen.
    pub brake: Option<super::machine_brake::BrakeUi>,
    /// The tooling record last shown (its text): the host is told when it changes.
    tooling_seen: String,
    /// Models the user attached to this machine (their own files, kept in their library:
    /// forge_machine_builder::models), and each one's check against its body's envelope.
    pub models: Vec<Model>,
    /// Where `models` were read from when they are forgecad's own (models::shipped_dir: none
    /// attached in the user's library); the first change copies them there.
    pub models_shipped: Option<PathBuf>,
    pub model_checks: Vec<Result<ModelCheck, String>>,
    /// The note the next attach carries: where the file came from and the user's right to use it
    /// (required: forge_machine_builder::model_files::require_from).
    pub model_from: String,
    /// Where the Attach model… button was last drawn (tests point at it).
    pub attach_at: Option<egui::Rect>,
    /// A whole-machine model being split.
    pub split: Option<Split>,
    /// The chosen body's envelope boxes on the screen (8 corners each, bit 0 x, 1 y, 2 z) while
    /// its model is drawn in its place, and where the model is farthest outside it (the host's,
    /// each frame).
    pub envelope_px: Vec<[egui::Pos2; 8]>,
    pub out_px: Option<(egui::Pos2, f64)>,
}

fn today() -> String {
    #[cfg(not(target_arch = "wasm32"))]
    {
        forge_machine_builder::cli::today_utc()
    }
    #[cfg(target_arch = "wasm32")]
    {
        let ms = js_sys::Date::now();
        forge_machine_builder::cli::date_of_days((ms / 86_400_000.0).floor() as i64)
    }
}

impl MachineUi {
    pub fn new(project: Option<PathBuf>) -> MachineUi {
        let user = catalog::user_dir();
        let cat = Catalog::load(project.as_deref(), user.as_deref());
        let mut m = MachineUi {
            level: if project.is_some() {
                Level::Project
            } else {
                Level::User
            },
            project,
            user,
            cat,
            cat_gen: catalog::generation(),
            def: None,
            origin: None,
            parts: Vec::new(),
            changed: false,
            tab: Tab::Joints,
            q: Vec::new(),
            geom: 1,
            pose: 1,
            fit: 1,
            live: Vec::new(),
            problem: None,
            report: None,
            new_name: "my-machine".into(),
            template: Template::Vmc3,
            copied: Copied::Mark,
            message: String::new(),
            pick: 0,
            today: today(),
            file_in: String::new(),
            filter: String::new(),
            in_env: false,
            view_labels: Vec::new(),
            inset: None,
            lib: "machine",
            tooling: None,
            workholding: None,
            brake: None,
            tooling_seen: String::new(),
            models: Vec::new(),
            models_shipped: None,
            model_checks: Vec::new(),
            // the last source the user gave, to start from
            model_from: crate::plat::kv_get(MODEL_SOURCE).unwrap_or_default(),
            attach_at: None,
            split: None,
            envelope_px: Vec::new(),
            out_px: None,
        };
        if let Some(e) = m.cat.entries.first() {
            let (d, l, f) = (e.def.clone(), e.level, e.file.clone());
            m.load(d, Some((l, f)), Vec::new());
        }
        m
    }

    pub fn reload_catalog(&mut self) {
        self.cat = Catalog::load(self.project.as_deref(), self.user.as_deref());
        self.cat_gen = catalog::generation();
    }

    /// Puts a machine in the editor, at home.
    pub fn load(&mut self, def: MachineDef, origin: Option<(Level, String)>, parts: Vec<(String, String)>) {
        self.q = def.joints.iter().map(|j| j.home).collect();
        self.def = Some(def);
        self.origin = origin;
        self.parts = parts;
        self.changed = false;
        self.report = None;
        self.pick = 0;
        self.fit += 1;
        // the user's own models, else forgecad's for a built-in machine
        let user = self.models_dir();
        let drawn = self
            .def
            .as_ref()
            .and_then(|d| models::drawn_dir(self.user.as_deref(), &d.name));
        self.models_shipped = drawn.clone().filter(|d| Some(d) != user.as_ref());
        // forgecad's own models of it, left out of this clone (Git LFS): drawn from the
        // envelopes until fetched
        if drawn.is_none()
            && let Some((_, how)) = self.def.as_ref().and_then(|d| models::not_downloaded(&d.name))
        {
            self.message = format!("Model not downloaded: drawn from its envelopes. To get it, run {how}");
        }
        self.models = drawn
            .map(|d| models::load_in(&d))
            .transpose()
            .unwrap_or_else(|e| {
                self.message = e;
                None
            })
            .unwrap_or_default();
        self.check_models();
        self.edited(true);
    }

    /// The folder this machine's attached models are kept in (the user's library).
    pub fn models_dir(&self) -> Option<PathBuf> {
        Some(models::dir_in(self.user.as_ref()?, &self.def.as_ref()?.name))
    }

    /// The folder the models' files are read from: forgecad's own, or the user's library.
    pub fn models_read_dir(&self) -> Option<PathBuf> {
        self.models_shipped.clone().or_else(|| self.models_dir())
    }

    /// A model's triangles in its file's coordinates.
    pub fn model_tris(&self, m: &Model) -> Result<std::sync::Arc<crate::machine_mesh::Tris>, String> {
        let d = self
            .models_read_dir()
            .ok_or("no folder for your library on this system")?;
        crate::machine_model::file_tris(&d.join(&m.file))
    }

    /// Each model against its body's envelope (a whole-machine model is not checked).
    pub fn check_models(&mut self) {
        let Some(d) = &self.def else {
            self.model_checks.clear();
            return;
        };
        self.model_checks = self
            .models
            .iter()
            .map(|m| {
                let path = self
                    .models_read_dir()
                    .ok_or("no folder for your library on this system")?
                    .join(&m.file);
                let model = crate::machine_model::file_model(&path)?;
                let outside = match m
                    .body
                    .as_ref()
                    .and_then(|b| d.bodies.iter().find(|x| &x.name == b))
                {
                    Some(b) => models::outside(
                        &b.prims,
                        crate::machine_model::placed_points(&model.triangles, m).into_iter(),
                    ),
                    None => Outside::default(),
                };
                Ok(ModelCheck {
                    outside,
                    notes: model.notes,
                })
            })
            .collect();
    }

    /// forgecad's own models, about to be changed: the user's from now on, files and all.
    fn own_models(&mut self) {
        let (Some(from), Some(dir)) = (self.models_shipped.clone(), self.models_dir()) else {
            return;
        };
        let _ = forge_dirs::fs::create_dir_all(&dir);
        for m in &self.models {
            if let Err(e) = forge_dirs::fs::copy(from.join(&m.file), dir.join(&m.file)) {
                self.message = format!("{}: {e}", m.file);
                return;
            }
        }
        self.models_shipped = None;
    }

    /// After the models changed: written to the user's library, checked, redrawn.
    pub fn models_changed(&mut self) {
        self.own_models();
        match self.models_dir() {
            Some(dir) => {
                if let Err(e) = models::save_in(&dir, &self.models) {
                    self.message = e;
                }
            }
            None => {
                self.message = "no folder for your library on this system: the models are not kept".into()
            }
        }
        self.check_models();
        self.geom += 1;
    }

    /// Attaches the file at `path` to `body` (None: the whole machine), placed on its envelope
    /// (or on the machine's bounds), with inch or metre units when its size says so.
    pub fn attach_model(&mut self, body: Option<String>, path: &str) -> Result<String, String> {
        self.own_models();
        let def = self.def.as_ref().ok_or("no machine")?;
        let dir = self
            .models_dir()
            .ok_or("no folder for your library on this system")?;
        let (m, said) = forge_machine_builder::model_files::attach(
            def,
            &dir,
            &self.models,
            body.as_deref(),
            std::path::Path::new(path.trim()),
            &self.model_from,
            &forge_machine_builder::model_files::Placing::default(),
        )?;
        crate::plat::kv_set(MODEL_SOURCE, self.model_from.trim());
        self.models.push(m);
        self.models_changed();
        Ok(said)
    }

    /// Opens the split of model `i`: its parts read, each with a guessed body.
    pub fn open_split(&mut self, i: usize) -> Result<(), String> {
        let m = self.models.get(i).ok_or("no such model")?.clone();
        let def = self.def.as_ref().ok_or("no machine")?;
        // read where the models are (forgecad's own are copied to the user's only on apply)
        let dir = self
            .models_read_dir()
            .ok_or("no folder for your library on this system")?;
        let ps = forge_machine_builder::model_files::read_file(&dir.join(&m.file))?;
        let parts = ps
            .into_iter()
            .map(|piece| {
                let bounds =
                    models::bounds(piece.pos.iter().map(|p| m.place(*p))).unwrap_or(([0.0; 3], [0.0; 3]));
                let guess = guess_body(def, bounds);
                SplitPart {
                    piece,
                    bounds,
                    suggested: guess.is_some(),
                    dest: guess.map(Some),
                }
            })
            .collect();
        self.split = Some(Split {
            model: i,
            parts,
            hover: None,
            rows: Vec::new(),
            fresh: true,
            screen: Vec::new(),
            picked: None,
            scroll_pick: false,
        });
        Ok(())
    }

    /// Applies the open split: each part given a body becomes that body's model.
    pub fn apply_split(&mut self) -> Result<String, String> {
        let sp = self.split.take().ok_or("no split open")?;
        if !sp.decided() {
            let n = sp.parts.iter().filter(|p| p.dest.is_none()).count();
            self.split = Some(sp);
            return Err(format!(
                "{n} parts are not decided: give each a body or leave it out"
            ));
        }
        let to: Vec<Option<String>> = sp.parts.iter().map(|p| p.dest.clone().flatten()).collect();
        self.own_models();
        let dir = self
            .models_dir()
            .ok_or("no folder for your library on this system")?;
        let file = self
            .models
            .get(sp.model)
            .map(|m| m.file.clone())
            .ok_or("no such model")?;
        // a body given a part loses the model it had
        for b in to.iter().flatten() {
            self.models.retain(|m| m.body.as_deref() != Some(b.as_str()));
        }
        let i = self
            .models
            .iter()
            .position(|m| m.file == file)
            .ok_or("no such model")?;
        let made = forge_machine_builder::model_files::split(&dir, &mut self.models, i, &to)?;
        self.models_changed();
        Ok(format!(
            "split into {}: {}",
            made.len(),
            made.iter()
                .map(|m| format!("{} from {}", m.body.as_deref().unwrap_or("unassigned"), m.file))
                .collect::<Vec<_>>()
                .join(", ")
        ))
    }

    /// After any edit: the refusal, the live verdicts, and what the host must redo.
    pub fn edited(&mut self, geometry: bool) {
        let Some(d) = &mut self.def else { return };
        canon(d);
        self.problem = d
            .validate()
            .and_then(|_| d.validate_cites())
            .err()
            .map(|e| e.to_string());
        if self.q.len() != d.joints.len() {
            self.q = d.joints.iter().map(|j| j.home).collect();
        }
        for (q, j) in self.q.iter_mut().zip(&d.joints) {
            if let Some(r) = j.range {
                *q = q.clamp(r[0].min(r[1]), r[1].max(r[0]));
            }
        }
        if geometry {
            self.geom += 1;
        }
        self.jogged();
    }

    /// The live verdicts at q (only when the definition is valid: the kinematics need its tree).
    pub fn jogged(&mut self) {
        self.live.clear();
        if let (Some(d), None) = (&self.def, &self.problem) {
            for (a, b, v) in collide::check_pose(d, &self.q) {
                self.live.push((a, b, matches!(v, Verdict::Hit { .. })));
            }
        }
        self.pose += 1;
    }

    /// A new machine from the chosen template.
    pub fn make_template(&mut self) {
        match make::from_template(self.template, &self.new_name, &self.today) {
            Ok(m) => {
                self.message = format!(
                    "New `{}` from the {} template: every value copied, cited unknown",
                    m.def.name,
                    self.template.title()
                );
                self.load(m.def, None, m.parts);
                self.changed = true;
            }
            Err(e) => self.message = e,
        }
    }

    /// A clone of the machine in the editor under the new name.
    pub fn make_clone(&mut self) {
        let Some(src) = self.def.clone() else { return };
        let (from, builtin, dir) = match &self.origin {
            Some((l, f)) => (
                format!("{} ({}, {f})", src.name, l.name()),
                *l == Level::Builtin,
                std::path::Path::new(f).parent().map(|p| p.to_path_buf()),
            ),
            None => (src.name.clone(), false, None),
        };
        let parts = self.parts.clone();
        let got = make::clone_machine(&src, &from, &self.new_name, self.copied, &self.today, &|p| {
            if builtin {
                make::builtin_part(p).map(str::to_string)
            } else if let Some((_, t)) = parts.iter().find(|(rel, _)| rel == p) {
                Some(t.clone())
            } else {
                dir.as_ref()
                    .and_then(|d| forge_dirs::fs::read_to_string(d.join(p)).ok())
            }
        });
        match got {
            Ok(m) => {
                self.message = format!("New `{}`, a clone of `{}`", m.def.name, src.name);
                self.load(m.def, None, m.parts);
                self.changed = true;
            }
            Err(e) => self.message = e,
        }
    }

    pub fn level_dir(&self) -> Option<PathBuf> {
        match self.level {
            Level::Project => self.project.as_ref().map(|p| catalog::project_dir(p)),
            Level::User => self.user.clone(),
            Level::Builtin => None,
        }
    }

    /// Saves to the chosen level: a machine loaded from there is overwritten in place.
    pub fn save(&mut self) {
        let Some(d) = &self.def else { return };
        if let Some(p) = &self.problem {
            self.message = format!("Not saved: {p}");
            return;
        }
        let Some(dir) = self.level_dir() else {
            self.message = "Not saved: no folder for that level (open a part for its project)".into();
            return;
        };
        // a machine loaded from this level's own file: its parts are beside it already
        let same = matches!(&self.origin, Some((l, f)) if *l == self.level
            && std::path::Path::new(f) == make::file_for(&dir, &d.name));
        let mut parts = self.parts.clone();
        if !same && let Some((Level::User | Level::Project, f)) = &self.origin {
            // a user or project machine saved to another level: bring its parts
            let src = std::path::Path::new(f)
                .parent()
                .map(|p| p.to_path_buf())
                .unwrap_or_default();
            for b in &d.bodies {
                if let Some(p) = &b.part
                    && !parts.iter().any(|(r, _)| r == p)
                    && let Ok(t) = forge_dirs::fs::read_to_string(src.join(p))
                {
                    parts.push((p.clone(), t));
                }
            }
        }
        let made = make::Made {
            def: d.clone(),
            parts,
        };
        match make::save(
            &made,
            &dir,
            self.level,
            same || self.origin.is_none() && self.changed,
        ) {
            Ok(f) => {
                self.message = format!("Saved {} ({} level)", f.display(), self.level.name());
                self.origin = Some((self.level, f.display().to_string()));
                self.parts.clear();
                self.changed = false;
                self.reload_catalog();
            }
            Err(e) => self.message = format!("Not saved: {e}"),
        }
    }

    /// The check (structure, home, travel, provenance; parts in envelopes where they build).
    pub fn run_check(&mut self) {
        let Some(d) = &self.def else { return };
        let (level, file) = match &self.origin {
            Some((l, f)) => (Some(*l), f.clone()),
            None => (Some(self.level), "(not saved)".to_string()),
        };
        let mut r = check::check(d, level, &file);
        if let Some((Level::User | Level::Project, f)) = &self.origin {
            let dir = std::path::Path::new(f)
                .parent()
                .map(|p| p.to_path_buf())
                .unwrap_or_default();
            for (b, e) in forge_machine_lang::envelope_checks(d, &dir) {
                r.envelopes.retain(|(x, _)| *x != b);
                r.envelopes.push((b, e));
            }
        }
        self.report = Some(r);
        self.tab = Tab::Check;
    }
}

/// Attaches a file (.fg, .step, .stl) to body `b` of a machine saved in `dir` and fits the
/// envelope to its part (the Bodies tab's Attach).
pub fn attach_and_fit(
    d: &mut MachineDef,
    b: usize,
    dir: &std::path::Path,
    file: &std::path::Path,
) -> Result<String, String> {
    let m = super::machine_parts::attach(d, b, dir, file)?;
    // the envelope is the user's now
    let path = format!("body.{}", d.bodies[b].name);
    d.cites.retain(|c| c.path != path);
    if d.bodies[b].part.is_some() {
        let m2 = super::machine_parts::fit(d, b, dir)?;
        Ok(format!("{m}; {m2}"))
    } else {
        Ok(m)
    }
}

/// Unit axes and directions (the reader normalises them; the writer must write what it reads).
fn canon(d: &mut MachineDef) {
    let unit = |a: &mut [f64; 3]| {
        let n = (a[0] * a[0] + a[1] * a[1] + a[2] * a[2]).sqrt();
        if n > 0.0 && n.is_finite() && (n - 1.0).abs() > 0.0 {
            for x in a.iter_mut() {
                *x /= n;
            }
        }
    };
    for j in &mut d.joints {
        unit(&mut j.axis);
    }
    for s in &mut d.spindles {
        unit(&mut s.axis);
    }
    for m in &mut d.mounts {
        unit(&mut m.dir);
        unit(&mut m.xdir);
    }
    for b in &mut d.bodies {
        for p in &mut b.prims {
            if let Prim::Cyl { axis, .. } = p {
                unit(axis);
            }
        }
    }
}

/// Where each value stands, by cite path: (status word, colour).
fn badge(t: &Theme, d: &MachineDef, path: &str, own: bool) -> (String, Color32) {
    let cs: Vec<&Cite> = d.cites.iter().filter(|c| c.path == path).collect();
    match cs.first() {
        None => {
            if own {
                ("user".into(), t.success)
            } else {
                ("uncited".into(), t.ink2)
            }
        }
        Some(c) => match c.status {
            CiteStatus::Unknown if c.basis.starts_with("copied from") => ("copied".into(), t.warn),
            CiteStatus::Unknown => ("UNKNOWN".into(), t.error),
            CiteStatus::Published => ("published".into(), t.accent),
            CiteStatus::Estimate => ("estimate".into(), t.warn),
            CiteStatus::Conflict => ("conflict".into(), t.error),
            CiteStatus::User => ("user".into(), t.success),
        },
    }
}

/// What a frame's widgets asked to change in the definition's cites.
#[derive(Default)]
struct Touch {
    /// Values the user changed: their cites go (the value is the user's now).
    edited: Vec<String>,
    /// Values the user marked unknown.
    unknown: Vec<String>,
    geometry: bool,
    any: bool,
    /// Bodies tab: attach this file to the chosen body / fit its envelope to its part / drop it.
    attach: Option<String>,
    fit: bool,
    detach: bool,
    /// Bodies tab, models: attach a file to a body (None: the whole machine); the models were
    /// edited; drop one; place one on its envelope again; fit its body's envelope to it.
    attach_model: Option<(Option<String>, String)>,
    /// Open the split of a whole-machine model / apply it / cancel it.
    open_split: Option<usize>,
    apply_split: bool,
    cancel_split: bool,
    models: bool,
    drop_model: Option<usize>,
    replace_model: Option<usize>,
    fit_to_model: Option<usize>,
}

struct Ctx<'a> {
    t: &'a Theme,
    cites: &'a MachineDef,
    own: bool,
}

fn small(t: &Theme, s: impl Into<String>) -> RichText {
    RichText::new(s.into()).font(sans(11.0)).color(t.ink2)
}

fn label_w(ui: &mut Ui, t: &Theme, s: &str) {
    ui.add_sized(
        vec2(84.0, 18.0),
        egui::Label::new(RichText::new(s).font(sans(12.0)).color(t.ink2)),
    );
}

/// The provenance chip and the "?" (mark unknown) of a value.
fn chip(ui: &mut Ui, c: &Ctx, path: &str, touch: &mut Touch) {
    let (w, _) = badge(c.t, c.cites, path, c.own);
    let detail = c
        .cites
        .cites
        .iter()
        .filter(|x| x.path == path)
        .map(|x| {
            [
                x.source.as_str(),
                x.taken.as_str(),
                x.basis.as_str(),
                x.note.as_str(),
            ]
            .into_iter()
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(" · ")
        })
        .collect::<Vec<_>>()
        .join("\n");
    let detail = format!("{path}\n{detail}");
    if super::lib_form::chip(ui, c.t, super::lib_form::Prov::of(Some(&w)), detail.trim(), true) {
        touch.unknown.push(path.to_string());
        touch.any = true;
    }
}

fn num_row(ui: &mut Ui, c: &Ctx, name: &str, path: &str, v: &mut f64, speed: f64, touch: &mut Touch) {
    ui.horizontal(|ui| {
        label_w(ui, c.t, name);
        if ui
            .add(egui::DragValue::new(v).speed(speed).max_decimals(4))
            .changed()
        {
            touch.edited.push(path.to_string());
            touch.any = true;
        }
        chip(ui, c, path, touch);
    });
}

/// An optional number (F1): known, shown and edited with its provenance and "?" to make it
/// UNKNOWN (no value, cited unknown); UNKNOWN, said so with "set" to give it.
#[allow(clippy::too_many_arguments)]
fn opt_num_row(
    ui: &mut Ui,
    c: &Ctx,
    name: &str,
    path: &str,
    v: &mut Option<f64>,
    dflt: f64,
    speed: f64,
    touch: &mut Touch,
) {
    ui.horizontal(|ui| {
        label_w(ui, c.t, name);
        match v {
            Some(x) => {
                if ui
                    .add(egui::DragValue::new(x).speed(speed).max_decimals(4))
                    .changed()
                {
                    touch.edited.push(path.to_string());
                    touch.any = true;
                }
                let (w, col) = badge(c.t, c.cites, path, c.own);
                ui.label(RichText::new(w).font(sans(10.0)).color(col))
                    .on_hover_text(path);
                if ui
                    .small_button("?")
                    .on_hover_text("I don't know this value: make it UNKNOWN")
                    .clicked()
                {
                    *v = None;
                    touch.unknown.push(path.to_string());
                    touch.any = true;
                }
            }
            None => {
                ui.label(RichText::new("UNKNOWN").font(sans(11.0)).color(c.t.error))
                    .on_hover_text(format!("{path}: no value; checks against it say \"not checked\""));
                if ui
                    .small_button("set")
                    .on_hover_text("enter this value (yours)")
                    .clicked()
                {
                    *v = Some(dflt);
                    touch.edited.push(path.to_string());
                    touch.any = true;
                    touch.geometry = true;
                }
            }
        }
    });
}

#[allow(clippy::too_many_arguments)]
fn opt_vec_row<const N: usize>(
    ui: &mut Ui,
    c: &Ctx,
    name: &str,
    path: &str,
    v: &mut Option<[f64; N]>,
    dflt: [f64; N],
    speed: f64,
    touch: &mut Touch,
) {
    match v {
        Some(x) => {
            let mut gone = false;
            ui.horizontal(|ui| {
                vec_row(ui, c, name, path, x, speed, touch);
                if ui
                    .small_button("unknown")
                    .on_hover_text("I don't know this value: make it UNKNOWN")
                    .clicked()
                {
                    gone = true;
                }
            });
            if gone {
                *v = None;
                touch.unknown.push(path.to_string());
                touch.any = true;
                touch.geometry = true;
            }
        }
        None => {
            ui.horizontal(|ui| {
                label_w(ui, c.t, name);
                ui.label(RichText::new("UNKNOWN").font(sans(11.0)).color(c.t.error))
                    .on_hover_text(format!("{path}: no value; checks against it say \"not checked\""));
                if ui
                    .small_button("set")
                    .on_hover_text("enter this value (yours)")
                    .clicked()
                {
                    *v = Some(dflt);
                    touch.edited.push(path.to_string());
                    touch.any = true;
                    touch.geometry = true;
                }
            });
        }
    }
}

fn vec_row<const N: usize>(
    ui: &mut Ui,
    c: &Ctx,
    name: &str,
    path: &str,
    v: &mut [f64; N],
    speed: f64,
    touch: &mut Touch,
) {
    ui.horizontal(|ui| {
        label_w(ui, c.t, name);
        let mut ch = false;
        for x in v.iter_mut() {
            ch |= ui
                .add(egui::DragValue::new(x).speed(speed).max_decimals(4))
                .changed();
        }
        if ch {
            touch.edited.push(path.to_string());
            touch.any = true;
        }
        if !path.is_empty() {
            chip(ui, c, path, touch);
        }
    });
}

fn text_row(ui: &mut Ui, t: &Theme, name: &str, v: &mut String, touch: &mut Touch) {
    ui.horizontal(|ui| {
        label_w(ui, t, name);
        if ui
            .add(egui::TextEdit::singleline(v).desired_width(180.0))
            .changed()
        {
            touch.any = true;
        }
    });
}

fn pick_row<T: Copy + PartialEq>(
    ui: &mut Ui,
    t: &Theme,
    name: &str,
    id: &str,
    v: &mut T,
    all: &[(&str, T)],
    touch: &mut Touch,
) {
    ui.horizontal(|ui| {
        label_w(ui, t, name);
        let cur = all.iter().find(|(_, x)| x == v).map(|(n, _)| *n).unwrap_or("?");
        egui::ComboBox::from_id_salt(id)
            .selected_text(cur)
            .show_ui(ui, |ui| {
                for (n, x) in all {
                    if ui.selectable_label(x == v, *n).clicked() && x != v {
                        *v = *x;
                        touch.any = true;
                        touch.geometry = true;
                    }
                }
            });
    });
}

fn link_row(
    ui: &mut Ui,
    t: &Theme,
    name: &str,
    id: &str,
    v: &mut String,
    links: &[String],
    touch: &mut Touch,
) {
    ui.horizontal(|ui| {
        label_w(ui, t, name);
        egui::ComboBox::from_id_salt(id)
            .selected_text(v.as_str())
            .show_ui(ui, |ui| {
                for l in links {
                    if ui.selectable_label(l == v, l).clicked() && l != v {
                        *v = l.clone();
                        touch.any = true;
                        touch.geometry = true;
                    }
                }
            });
    });
}

/// The users of a link (by name), for refusing to delete a joint something rides on.
fn link_users(d: &MachineDef, name: &str) -> Vec<String> {
    let mut u = Vec::new();
    for j in &d.joints {
        if j.parent == name {
            u.push(format!("joint {}", j.name));
        }
    }
    for s in &d.spindles {
        if s.link == name {
            u.push(format!("spindle {}", s.name));
        }
    }
    for s in &d.turrets {
        if s.link == name {
            u.push(format!("turret {}", s.name));
        }
    }
    for m in &d.mounts {
        if m.link == name {
            u.push(format!("mount {}", m.name));
        }
    }
    for b in &d.bodies {
        if b.link == name {
            u.push(format!("body {}", b.name));
        }
    }
    if d.length_joint.as_deref() == Some(name) {
        u.push("length_joint".into());
    }
    u
}

/// A joint renamed: every reference to it follows.
fn rename_joint(d: &mut MachineDef, from: &str, to: &str) {
    for j in &mut d.joints {
        if j.parent == from {
            j.parent = to.into();
        }
        if j.name == from {
            if j.letter == from {
                j.letter = to.into();
            }
            j.name = to.into();
        }
    }
    for s in &mut d.spindles {
        if s.link == from {
            s.link = to.into();
        }
        if s.c_joint.as_deref() == Some(from) {
            s.c_joint = Some(to.into());
        }
    }
    for s in &mut d.turrets {
        if s.link == from {
            s.link = to.into();
        }
    }
    for m in &mut d.mounts {
        if m.link == from {
            m.link = to.into();
        }
    }
    for b in &mut d.bodies {
        if b.link == from {
            b.link = to.into();
        }
    }
    if d.length_joint.as_deref() == Some(from) {
        d.length_joint = Some(to.into());
    }
    let pre = format!("joint.{from}.");
    for c in &mut d.cites {
        if let Some(rest) = c.path.strip_prefix(&pre) {
            c.path = format!("joint.{to}.{rest}");
        }
    }
}

/// The Machine Builder's commands, as its ribbon groups and the environment send them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MachineCmd {
    /// A new machine from the chosen template, under the name in the panel.
    FromTemplate,
    /// A clone of the machine in the editor, under the name in the panel.
    Clone,
    Save,
    /// The travel check.
    Check,
    /// Every joint at home.
    Home,
    Close,
}

/// The Machine Builder's ribbon groups (its environment's tab; research/ui/environments.md §5):
/// Library (new, derive, save), Check, and for machines Motion. Exit is the environment's own
/// Finish button.
pub(in crate::shell) fn groups(s: &Shell) -> Vec<super::ribbon::Group> {
    use super::ribbon::{Group, Tool};
    let Some(m) = s.machine.as_ref() else {
        return Vec::new();
    };
    let tool = |name, icon, cmd, on: bool| Tool {
        name,
        icon,
        action: on.then_some(super::Action::Machine(cmd)),
        on: false,
    };
    let group = |name, big: Vec<Tool>| Group {
        name,
        big,
        small: vec![],
        icons: vec![],
    };
    let (has, valid) = m.record_state();
    let templates = m.lib == "machine" || super::machine_brake::is_brake(m.lib);
    let mut v = vec![
        group(
            "Library",
            vec![
                tool("New from Template", "new", MachineCmd::FromTemplate, templates),
                tool("Derive Copy", "copy", MachineCmd::Clone, has),
                tool("Save", "save", MachineCmd::Save, valid && m.dirty()),
            ],
        ),
        group("Check", vec![tool("Check", "check", MachineCmd::Check, valid)]),
    ];
    if m.lib == "machine" {
        v.push(group(
            "Motion",
            vec![tool("Home Axes", "home", MachineCmd::Home, valid && !m.at_home())],
        ));
    }
    v
}

/// Why one of the Machine Builder's tools is off (its tooltip's "Off: ..."), in words.
pub fn why_off(m: &MachineUi, name: &str) -> Option<String> {
    let (has, valid) = m.record_state();
    let what = if m.lib == "machine" { "machine" } else { "record" };
    let pick = if m.lib == "machine" {
        "Open or make a machine first: pick one in the library, or New from Template".to_string()
    } else {
        format!(
            "Pick a {} in the library first",
            lib_title(m.lib).to_lowercase().trim_end_matches('s')
        )
    };
    Some(match name {
        "New from Template" => {
            "Templates are for machines and press-brake tooling; derive a copy of a record instead".into()
        }
        "Derive Copy" | "Home Axes" | "Check" | "Save" if !has => pick,
        "Home Axes" | "Check" | "Save" if !valid => {
            format!("The {what} is refused as it stands: fix what the sheet says first")
        }
        "Save" => "Nothing to save: no change since it was read or saved".into(),
        "Home Axes" if m.at_home() => {
            "The axes are at home already: jog one in Motion, then Home brings it back".into()
        }
        _ => return None,
    })
}

/// The status bar's line: where the user is and what is chosen.
pub fn status_line(m: &MachineUi) -> String {
    let kind = lib_title(m.lib);
    let rec = m.record_name().unwrap_or_else(|| "nothing chosen".into());
    let unsaved = if m.dirty() { " · not saved" } else { "" };
    format!("Machine Builder · {kind} · {rec}{unsaved}")
}

fn lib_title(w: &str) -> &'static str {
    if w == "machine" {
        "Machines"
    } else if w == "workholding" {
        "Workholding"
    } else if let Some((_, t)) = forge_brake_builder::KINDS.iter().find(|(k, _)| *k == w) {
        t
    } else {
        forge_tooling_builder::KINDS
            .iter()
            .find(|(k, _, _)| *k == w)
            .map_or("Library", |(_, _, t)| *t)
    }
}

impl MachineUi {
    /// (a record is chosen, it reads as valid).
    pub fn record_state(&self) -> (bool, bool) {
        match self.lib {
            "machine" => (self.def.is_some(), self.def.is_some() && self.problem.is_none()),
            "workholding" => {
                let c = self.workholding.as_ref().is_some_and(|w| w.cur.is_some());
                (c, c)
            }
            w if super::machine_brake::is_brake(w) => self.brake.as_ref().map_or((false, false), |b| {
                (b.cur.is_some(), b.cur.is_some() && b.problem.is_none())
            }),
            _ => self.tooling.as_ref().map_or((false, false), |t| {
                (t.cur.is_some(), t.cur.is_some() && t.problem.is_none())
            }),
        }
    }

    /// Every joint at its home value (Home Axes would change nothing).
    pub fn at_home(&self) -> bool {
        self.def.as_ref().is_none_or(|d| {
            d.joints.len() == self.q.len()
                && d.joints
                    .iter()
                    .zip(&self.q)
                    .all(|(j, q)| (j.home - q).abs() < 1e-9)
        })
    }

    /// Edited since it was read or saved.
    pub fn dirty(&self) -> bool {
        match self.lib {
            "machine" => self.changed,
            "workholding" => self.workholding.as_ref().is_some_and(|w| w.changed),
            w if super::machine_brake::is_brake(w) => self.brake.as_ref().is_some_and(|b| b.changed),
            _ => self.tooling.as_ref().is_some_and(|t| t.changed),
        }
    }

    /// The chosen record's display name.
    pub fn record_name(&self) -> Option<String> {
        match self.lib {
            "machine" => self.def.as_ref().map(|d| d.name.clone()),
            "workholding" => self.workholding.as_ref()?.cur.as_ref().map(|r| r.name.clone()),
            w if super::machine_brake::is_brake(w) => self.brake.as_ref()?.cur.as_ref().map(|r| r.id.clone()),
            _ => self.tooling.as_ref()?.cur.as_ref().map(|r| r.id.clone()),
        }
    }

    /// Chooses a record of the library being edited, by its id (a machine by its name).
    pub fn pick_record(&mut self, id: &str) -> Result<(), String> {
        let missing = || format!("no `{id}` in {}", lib_title(self.lib));
        match self.lib {
            "machine" => {
                let e = self.cat.get(id).ok_or_else(missing)?;
                let (d, l, f) = (e.def.clone(), e.level, e.file.clone());
                self.load(d, Some((l, f)), Vec::new());
            }
            "workholding" => {
                let w = self.workholding.as_mut().ok_or_else(missing)?;
                let e = w
                    .entries
                    .iter()
                    .find(|e| e.def.name == id)
                    .cloned()
                    .ok_or_else(missing)?;
                w.pick(e);
            }
            x if super::machine_brake::is_brake(x) => {
                let b = self.brake.as_mut().ok_or_else(missing)?;
                let e = b
                    .entries
                    .iter()
                    .find(|e| e.def.id == id)
                    .cloned()
                    .ok_or_else(missing)?;
                b.pick(e);
            }
            _ => {
                let t = self.tooling.as_mut().ok_or_else(missing)?;
                let e = t
                    .entries
                    .iter()
                    .find(|e| e.def.id == id)
                    .cloned()
                    .ok_or_else(missing)?;
                t.pick(e);
            }
        }
        Ok(())
    }

    /// A ribbon command, for the library being edited.
    pub fn command(&mut self, c: MachineCmd) {
        let project = self.project.clone();
        let level = self.level;
        match self.lib {
            "machine" => match c {
                MachineCmd::FromTemplate => self.make_template(),
                MachineCmd::Clone => self.make_clone(),
                MachineCmd::Save => self.save(),
                MachineCmd::Check => self.run_check(),
                MachineCmd::Home => {
                    if let Some(d) = &self.def {
                        self.q = d.joints.iter().map(|j| j.home).collect();
                        self.jogged();
                    }
                }
                MachineCmd::Close => {}
            },
            "workholding" => {
                if let Some(w) = &mut self.workholding {
                    match c {
                        MachineCmd::Clone => w.derive(),
                        MachineCmd::Save => w.save(level, project.as_deref()),
                        MachineCmd::Check => w.check(),
                        _ => {}
                    }
                }
            }
            x if super::machine_brake::is_brake(x) => {
                if let Some(b) = &mut self.brake {
                    match c {
                        MachineCmd::FromTemplate => b.from_template(),
                        MachineCmd::Clone => b.derive(),
                        MachineCmd::Save => b.save(level, project.as_deref()),
                        MachineCmd::Check => b.check(),
                        _ => {}
                    }
                }
            }
            _ => {
                if let Some(t) = &mut self.tooling {
                    match c {
                        MachineCmd::Clone => t.derive(project.as_deref()),
                        MachineCmd::Save => t.save(level, project.as_deref()),
                        MachineCmd::Check => t.check(project.as_deref()),
                        _ => {}
                    }
                }
            }
        }
    }
}

impl Shell {
    /// The environment's browser: the machine library (search, by level and vendor), new and save.
    pub fn machine_side(&mut self, ui: &mut Ui, r: egui::Rect) {
        let Some(mut st) = self.machine.take() else { return };
        let t = self.theme;
        let mut places = vec![("env:machine-builder:browser".to_string(), r)];
        ui.scope_builder(egui::UiBuilder::new().max_rect(r.shrink2(vec2(8.0, 6.0))), |ui| {
            lib_choice(ui, &mut st, &mut places);
            ui.add_space(4.0);
            if st.lib == "machine" {
                library(ui, &t, &mut st, &mut places);
            } else if st.lib == "workholding" {
                workholding_library(ui, &t, &mut st, &mut places);
            } else if super::machine_brake::is_brake(st.lib) {
                brake_library(ui, &t, &mut st, &mut places);
            } else {
                tooling_library(ui, &t, &mut st, &mut places);
            }
        });
        self.places.extend(places);
        self.machine = Some(st);
    }

    /// The environment's properties panel: the chosen record's sheet (and its checks).
    pub fn machine_props(&mut self, ui: &mut Ui, r: egui::Rect) {
        let Some(mut st) = self.machine.take() else { return };
        super::lib_form::set_doc_units(self.units);
        let t = self.theme;
        let mut places = Vec::new();
        ui.scope_builder(
            egui::UiBuilder::new().max_rect(r.shrink2(vec2(10.0, 8.0))),
            |ui| {
                if st.lib == "machine" {
                    editor(ui, &t, &mut st, &mut places, true);
                } else if let Some(tu) = &mut st.tooling {
                    super::machine_tooling::editor(ui, &t, tu)
                } else if let Some(w) = &mut st.workholding {
                    super::machine_workholding::editor(ui, &t, w)
                } else if let Some(b) = &mut st.brake {
                    super::machine_brake::editor(ui, &t, b)
                }
            },
        );
        self.places.extend(places);
        self.machine = Some(st);
    }

    /// The workspace's panels, while it is open.
    pub fn machine_ui(&mut self, ctx: &egui::Context) {
        let Some(mut st) = self.machine.take() else { return };
        // the tooling record changed: the host draws it again
        let shown = match (&st.tooling, &st.workholding, &st.brake) {
            (Some(tu), _, _) => Some(format!("{:?}", tu.cur.as_ref().map(|r| &r.typed))),
            (None, Some(w), _) => Some(format!("{:?}", w.cur.as_ref().map(|r| (&r.name, &r.vals)))),
            (None, None, Some(b)) => Some(format!("{:?}", b.cur.as_ref().map(|r| (&r.id, &r.table)))),
            _ => None,
        };
        if let Some(k) = shown
            && k != st.tooling_seen
        {
            // another record (not an edit of this one): the view fits it
            let id = |x: &str| {
                x.split("id: \"")
                    .nth(1)
                    .or_else(|| x.split("((\"").nth(1))
                    .and_then(|r| r.split('"').next())
                    .map(str::to_string)
            };
            if id(&k) != id(&st.tooling_seen) {
                st.fit += 1;
            }
            st.tooling_seen = k;
            st.geom += 1;
            st.pose += 1;
        }
        if st.cat_gen != catalog::generation() {
            st.reload_catalog();
        }
        let t = self.theme;
        let v = self.view_rect;
        let mut close = false;
        let mut places: Vec<(String, egui::Rect)> = Vec::new();
        // in its environment: the library is the browser, the sheet the properties panel; only
        // a machine's jog bar stays over the view (its transport)
        if self.env == Some(super::env::EnvId::MachineBuilder) {
            if st.lib != "machine" {
                overlay(ctx, &t, &st, v);
            } else {
                // a click in the view on a split's part chooses its row
                if let Some(sp) = st.split.as_mut()
                    && let Some(p) = ctx.input(|i| {
                        i.pointer
                            .primary_clicked()
                            .then(|| i.pointer.interact_pos())
                            .flatten()
                    })
                    && v.contains(p)
                    // not on a window or a control over the view
                    && ctx.layer_id_at(p).is_none_or(|l| l.order == egui::Order::Background)
                    && let Some(k) = sp.part_at(p)
                {
                    sp.picked = Some(k);
                    sp.scroll_pick = true;
                }
                envelope_overlay(ctx, &t, &st, v);
            }
            // a machine's jog is the sheet's Motion section (nothing floats over the view, §1)
            self.places.extend(places);
            self.machine = Some(st);
            return;
        }
        if !st.in_env {
            egui::Window::new("Machines")
                .id(egui::Id::unique("machine:library"))
                .title_bar(false)
                .resizable(false)
                .collapsible(false)
                .fixed_pos(pos2(v.left() + 8.0, v.top() + 8.0))
                .fixed_size(vec2(250.0, (v.height() - 140.0).max(200.0)))
                .frame(super::theme::panel_frame(&t))
                .show_fit(ctx, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Machine Builder").font(semi(14.0)).color(t.ink));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let r = ui.button("Close");
                            places.push(("machine:close".into(), r.rect));
                            if r.clicked() {
                                close = true;
                            }
                        });
                    });
                    ui.add_space(4.0);
                    lib_choice(ui, &mut st, &mut places);
                    if st.lib == "machine" {
                        library(ui, &t, &mut st, &mut places);
                    } else if st.lib == "workholding" {
                        workholding_library(ui, &t, &mut st, &mut places);
                    } else if super::machine_brake::is_brake(st.lib) {
                        brake_library(ui, &t, &mut st, &mut places);
                    } else {
                        tooling_library(ui, &t, &mut st, &mut places);
                    }
                });
        }
        // the editor
        egui::Window::new("Machine editor")
            .id(egui::Id::unique("machine:editor"))
            .title_bar(false)
            .resizable(false)
            .collapsible(false)
            .fixed_pos(pos2(v.right() - 438.0, v.top() + 8.0))
            .fixed_size(vec2(430.0, (v.height() - 140.0).max(200.0)))
            .frame(super::theme::panel_frame(&t))
            .show_fit(ctx, |ui| {
                if st.lib == "machine" {
                    editor(ui, &t, &mut st, &mut places, false)
                } else if let Some(tu) = &mut st.tooling {
                    super::machine_tooling::editor(ui, &t, tu)
                } else if let Some(w) = &mut st.workholding {
                    super::machine_workholding::editor(ui, &t, w)
                } else if let Some(b) = &mut st.brake {
                    super::machine_brake::editor(ui, &t, b)
                }
            });
        // the jog bar
        egui::Window::new("Jog")
            .id(egui::Id::unique("machine:jog"))
            .title_bar(false)
            .resizable(false)
            .collapsible(false)
            .fixed_pos(pos2(v.left() + 8.0, v.bottom() - 124.0))
            .fixed_size(vec2((v.width() - 16.0).max(200.0), 108.0))
            .frame(super::theme::panel_frame(&t))
            .show_fit(ctx, |ui| {
                if st.lib == "machine" {
                    jog(ui, &t, &mut st, &mut places)
                } else if st.lib == "workholding" {
                    workholding_bar(ui, &t, &mut st, &mut places)
                } else if super::machine_brake::is_brake(st.lib) {
                    brake_bar(ui, &t, &mut st, &mut places)
                } else {
                    tooling_bar(ui, &t, &mut st, &mut places)
                }
            });
        self.places.extend(places);
        if close {
            self.status = "Machine Builder closed".into();
        } else {
            self.machine = Some(st);
        }
    }
}

/// The library the workspace edits: machines, or one of forge-tooling's kinds.
fn lib_choice(ui: &mut Ui, st: &mut MachineUi, places: &mut Vec<(String, egui::Rect)>) {
    let title = |w: &str| {
        if w == "machine" {
            "Machines"
        } else if w == "workholding" {
            "Workholding"
        } else if let Some((_, t)) = forge_brake_builder::KINDS.iter().find(|(k, _)| *k == w) {
            t
        } else {
            forge_tooling_builder::KINDS
                .iter()
                .find(|(k, _, _)| *k == w)
                .map_or("?", |(_, _, t)| *t)
        }
    };
    let mut want = st.lib;
    let r = egui::ComboBox::from_id_salt("machine:lib")
        .selected_text(title(st.lib))
        .width(ui.available_width() - 8.0)
        .show_ui(ui, |ui| {
            ui.selectable_value(&mut want, "machine", "Machines");
            for (w, _, t) in forge_tooling_builder::KINDS {
                ui.selectable_value(&mut want, *w, *t);
            }
            ui.selectable_value(&mut want, "workholding", "Workholding");
            for (w, t) in forge_brake_builder::KINDS {
                ui.selectable_value(&mut want, *w, *t);
            }
        });
    places.push(("machine:lib".into(), r.response.rect));
    if want != st.lib {
        st.set_lib(want);
    }
}

impl MachineUi {
    /// Switches the library edited: "machine" or a tooling kind.
    pub fn set_lib(&mut self, word: &'static str) {
        self.lib = word;
        let brake = super::machine_brake::is_brake(word);
        self.tooling = (word != "machine" && word != "workholding" && !brake)
            .then(|| super::machine_tooling::ToolingUi::new(word, self.project.as_deref()));
        self.brake = brake.then(|| super::machine_brake::BrakeUi::new(word, self.project.as_deref()));
        self.workholding = (word == "workholding")
            .then(|| super::machine_workholding::WorkholdingUi::new(self.project.as_deref()));
        self.tooling_seen.clear();
        self.geom += 1;
        self.pose += 1;
        self.fit += 1;
    }
}

fn tooling_library(ui: &mut Ui, t: &Theme, st: &mut MachineUi, places: &mut Vec<(String, egui::Rect)>) {
    let project = st.project.clone();
    let Some(tu) = &mut st.tooling else { return };
    super::machine_tooling::library(ui, t, tu, project.as_deref(), places);
    ui.separator();
    ui.horizontal(|ui| {
        label_w(ui, t, "Save to");
        ui.selectable_value(&mut st.level, Level::User, "User");
        ui.add_enabled_ui(st.project.is_some(), |ui| {
            ui.selectable_value(&mut st.level, Level::Project, "Project");
        });
    });
    let Some(tu) = &mut st.tooling else { return };
    let r = ui.add_enabled(
        tu.cur.is_some(),
        egui::Button::new(if tu.changed { "Save *" } else { "Save" }),
    );
    places.push(("tooling:save".into(), r.rect));
    if r.clicked() {
        tu.save(st.level, project.as_deref());
    }
    if !tu.message.is_empty() {
        ui.label(RichText::new(&tu.message).font(sans(11.0)).color(t.ink2));
    }
}

impl MachineUi {
    /// The preview of the chosen library record, built from its own dimensions (None:
    /// machines, drawn from their bodies).
    pub fn library_preview(&self) -> Option<crate::library_mesh::Preview> {
        use crate::library_mesh as lm;
        let none = || {
            let mut p = lm::Preview::default();
            p.ghosts.push(lm::Ghost {
                bounds: Some(([-20.0; 3], [20.0; 3])),
                edges: Vec::new(),
                at: [20.0, 0.0, 20.0],
                label: "no geometry to draw".into(),
            });
            p
        };
        Some(match self.lib {
            "machine" => return None,
            w if super::machine_brake::is_brake(w) => self
                .brake
                .as_ref()
                .and_then(|b| b.library_preview())
                .unwrap_or_else(none),
            "workholding" => self
                .workholding
                .as_ref()
                .and_then(|w| w.library_preview())
                .unwrap_or_else(none),
            _ => self
                .tooling
                .as_ref()
                .and_then(|t| t.library_preview())
                .unwrap_or_else(none),
        })
    }

    /// The preview's solid bodies (tests, thumbnails).
    pub fn preview_bodies(&self) -> Option<Vec<crate::machine_mesh::Tris>> {
        self.library_preview()
            .map(|p| p.parts.into_iter().map(|(t, _)| t).collect())
    }
}

fn workholding_library(ui: &mut Ui, t: &Theme, st: &mut MachineUi, places: &mut Vec<(String, egui::Rect)>) {
    let project = st.project.clone();
    let Some(w) = &mut st.workholding else { return };
    super::machine_workholding::library(ui, t, w, project.as_deref(), places);
    ui.separator();
    ui.horizontal(|ui| {
        label_w(ui, t, "Save to");
        ui.selectable_value(&mut st.level, Level::User, "User");
        ui.add_enabled_ui(st.project.is_some(), |ui| {
            ui.selectable_value(&mut st.level, Level::Project, "Project");
        });
    });
    let Some(w) = &mut st.workholding else { return };
    let r = ui.add_enabled(
        w.cur.is_some(),
        egui::Button::new(if w.changed { "Save *" } else { "Save" }),
    );
    places.push(("workholding:save".into(), r.rect));
    if r.clicked() {
        w.save(st.level, project.as_deref());
    }
    if !w.message.is_empty() {
        ui.label(RichText::new(&w.message).font(sans(11.0)).color(t.ink2));
    }
}

fn workholding_bar(ui: &mut Ui, t: &Theme, st: &mut MachineUi, places: &mut Vec<(String, egui::Rect)>) {
    let Some(w) = &mut st.workholding else { return };
    ui.horizontal(|ui| {
        ui.label(RichText::new("Checks").font(semi(12.0)).color(t.ink));
        let r = ui.add_enabled(w.cur.is_some(), egui::Button::new("Check"));
        places.push(("workholding:check".into(), r.rect));
        if r.clicked() {
            w.check();
        }
        ui.label(RichText::new(&w.message).font(sans(11.0)).color(t.ink2));
    });
    ui.label(small(
        t,
        "The preview places the record as its check does (a mill device on a reference stock, a lathe device about +z from the chuck face).",
    ));
}

fn tooling_bar(ui: &mut Ui, t: &Theme, st: &mut MachineUi, places: &mut Vec<(String, egui::Rect)>) {
    let project = st.project.clone();
    let Some(tu) = &mut st.tooling else { return };
    ui.horizontal(|ui| {
        ui.label(RichText::new("Checks").font(semi(12.0)).color(t.ink));
        let r = ui.add_enabled(
            tu.cur.is_some() && tu.problem.is_none(),
            egui::Button::new("Check"),
        );
        places.push(("tooling:check".into(), r.rect));
        if r.clicked() {
            tu.check(project.as_deref());
        }
        let (txt, col) = match (&tu.problem, tu.findings.is_empty()) {
            (Some(p), _) => (format!("refused: {p}"), t.error),
            (None, false) => (
                format!("{} problems (see the editor)", tu.findings.len()),
                t.error,
            ),
            (None, true) => (tu.message.clone(), t.ink2),
        };
        ui.label(RichText::new(txt).font(sans(11.0)).color(col));
    });
    ui.label(small(
        t,
        "The preview is the record's turned outline about its axis (z from the tip or nose); inserts and turning holders have none yet.",
    ));
}

/// An entry's group in the list: its vendor (`builtin/<vendor>.toml`) or its file's name.
fn group_of(e: &catalog::Entry) -> String {
    std::path::Path::new(&e.file)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("?")
        .to_string()
}

fn library(ui: &mut Ui, t: &Theme, st: &mut MachineUi, places: &mut Vec<(String, egui::Rect)>) {
    ui.horizontal(|ui| {
        let r = ui.add(
            egui::TextEdit::singleline(&mut st.filter)
                .hint_text("search: name, kind, control, vendor")
                .desired_width(ui.available_width()),
        );
        places.push(("machine:search".into(), r.rect));
    });
    let mut chosen = None;
    egui::ScrollArea::vertical()
        .id_salt("machine:list")
        .max_height((ui.available_height() - 230.0).max(80.0))
        .show(ui, |ui| {
            let want = st.filter.trim().to_lowercase();
            let matches = |e: &catalog::Entry| {
                want.is_empty()
                    || [
                        e.def.name.as_str(),
                        e.def.kind.name(),
                        e.def.control.as_str(),
                        group_of(e).as_str(),
                    ]
                    .iter()
                    .any(|x| x.to_lowercase().contains(&want))
            };
            let shown = super::lib_form::level_filter(
                ui,
                t,
                "machines",
                super::lib_form::level_counts(st.cat.entries.iter().map(|e| e.level)),
            );
            super::lib_form::empty_levels(ui, t, st.cat.entries.iter().any(|e| e.level != Level::Builtin));
            for lv in [Level::Project, Level::User, Level::Builtin] {
                if !super::lib_form::level_shown(shown, lv) {
                    continue;
                }
                let here: Vec<_> = st
                    .cat
                    .entries
                    .iter()
                    .filter(|e| e.level == lv && matches(e))
                    .collect();
                if here.is_empty() {
                    continue;
                }
                super::lib_form::level_head(ui, t, lv.name(), here.len());
                // by vendor (a built-in file) or by file (the user's, the project's)
                let mut groups: Vec<String> = here.iter().map(|e| group_of(e)).collect();
                groups.dedup();
                for g in groups {
                    let inner: Vec<_> = here.iter().filter(|e| group_of(e) == g).collect();
                    let picked = inner.iter().any(|e| {
                        st.def.as_ref().is_some_and(|d| d.name == e.def.name)
                            && st.origin.as_ref().is_some_and(|(l, _)| *l == e.level)
                    });
                    egui::CollapsingHeader::new(
                        RichText::new(format!("{g} ({})", inner.len())).font(sans(11.0)),
                    )
                    .id_salt(("machine:group", lv.name(), g.as_str()))
                    .default_open(picked || !want.is_empty() || inner.len() <= 6)
                    .show(ui, |ui| {
                        for e in inner {
                            let on = st.def.as_ref().is_some_and(|d| d.name == e.def.name)
                                && st.origin.as_ref().is_some_and(|(l, _)| *l == e.level);
                            let mut txt = format!("{}  ·  {}", e.def.name, e.def.kind.name());
                            if e.def.real {
                                txt.push_str("  · real");
                            }
                            if !e.hides.is_empty() {
                                txt.push_str("  (hides ");
                                txt.push_str(
                                    &e.hides
                                        .iter()
                                        .map(|(l, _)| l.name())
                                        .collect::<Vec<_>>()
                                        .join(", "),
                                );
                                txt.push(')');
                            }
                            let r = ui
                                .horizontal(|ui| {
                                    super::lib_form::thumb(
                                        ui,
                                        t,
                                        &super::lib_form::machine_thumb(&e.def),
                                        26.0,
                                    );
                                    ui.selectable_label(on, RichText::new(txt).font(sans(12.0)))
                                })
                                .inner;
                            places.push((format!("machine:pick:{}", e.def.name), r.rect));
                            if r.clicked() {
                                chosen = Some((e.def.clone(), e.level, e.file.clone()));
                            }
                        }
                    });
                }
            }
            for (l, f, e) in &st.cat.errors {
                ui.label(
                    RichText::new(format!("not loaded ({}): {f}: {e}", l.name()))
                        .font(sans(10.0))
                        .color(t.error),
                );
            }
        });
    if let Some((d, l, f)) = chosen {
        if st.changed {
            st.message = format!(
                "Unsaved changes to `{}` dropped",
                st.def.as_ref().map_or("", |d| d.name.as_str())
            );
        }
        st.load(d, Some((l, f)), Vec::new());
    }
    ui.separator();
    ui.label(RichText::new("New machine").font(semi(12.0)).color(t.ink));
    ui.horizontal(|ui| {
        label_w(ui, t, "Name");
        let r = ui.add(egui::TextEdit::singleline(&mut st.new_name).desired_width(140.0));
        places.push(("machine:name".into(), r.rect));
    });
    ui.horizontal(|ui| {
        label_w(ui, t, "Template");
        egui::ComboBox::from_id_salt("machine:template")
            .selected_text(st.template.title())
            .show_ui(ui, |ui| {
                for tp in Template::ALL {
                    ui.selectable_value(&mut st.template, tp, tp.title());
                }
            });
    });
    ui.horizontal(|ui| {
        let r = ui.button("From template");
        places.push(("machine:from-template".into(), r.rect));
        if r.clicked() {
            st.make_template();
        }
        let r = ui
            .add_enabled(st.def.is_some(), egui::Button::new("Clone this one"))
            .on_hover_text("a copy of the machine in the editor under the new name");
        places.push(("machine:clone".into(), r.rect));
        if r.clicked() {
            st.make_clone();
        }
    });
    ui.horizontal(|ui| {
        label_w(ui, t, "Copied values");
        egui::ComboBox::from_id_salt("machine:copied")
            .selected_text(match st.copied {
                Copied::Mark => "cite as copied",
                Copied::KeepCites => "keep source cites",
                Copied::Own => "take as mine",
            })
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut st.copied, Copied::Mark, "cite as copied");
                ui.selectable_value(&mut st.copied, Copied::KeepCites, "keep source cites");
                ui.selectable_value(&mut st.copied, Copied::Own, "take as mine");
            });
    });
    ui.separator();
    ui.horizontal(|ui| {
        label_w(ui, t, "Save to");
        ui.selectable_value(&mut st.level, Level::User, "User");
        ui.add_enabled_ui(st.project.is_some(), |ui| {
            ui.selectable_value(&mut st.level, Level::Project, "Project");
        });
    });
    ui.horizontal(|ui| {
        let r = ui.add_enabled(
            st.def.is_some(),
            egui::Button::new(if st.changed { "Save *" } else { "Save" }),
        );
        places.push(("machine:save".into(), r.rect));
        if r.clicked() {
            st.save();
        }
    });
    if !st.message.is_empty() {
        said(ui, &st.message, t.ink2);
    }
}

/// A message: its first line, the reader's reason after it on hover.
fn said(ui: &mut Ui, msg: &str, color: Color32) {
    let (head, why) = crate::machine_model::headline(msg);
    let r = ui.label(RichText::new(head).font(sans(11.0)).color(color));
    if !why.is_empty() {
        r.on_hover_text(why);
    }
}

/// The machine's sheet; `docked`: in the environment's properties panel, where the jog is its
/// Motion section (the floating workspace has its jog bar instead).
fn editor(ui: &mut Ui, t: &Theme, st: &mut MachineUi, places: &mut Vec<(String, egui::Rect)>, docked: bool) {
    let Some(d) = st.def.clone() else {
        ui.label(small(t, "No machine: pick one, or make one from a template"));
        return;
    };
    // the head: name, where it is from, its refusal
    ui.horizontal(|ui| {
        ui.label(RichText::new(&d.name).font(semi(14.0)).color(t.ink));
        ui.add_space(6.0);
        let from = match &st.origin {
            Some((l, f)) => format!("{} · {f}", l.name()),
            None => "not saved".into(),
        };
        ui.label(small(t, from));
    });
    match &st.problem {
        Some(p) => {
            ui.label(
                RichText::new(format!("refused: {p}"))
                    .font(sans(11.0))
                    .color(t.error),
            );
        }
        None => {
            ui.label(
                RichText::new("valid definition")
                    .font(sans(11.0))
                    .color(t.success),
            );
        }
    }
    // the tabs on two fixed rows (seven do not fit the sheet's width on one): none cut, none
    // hidden behind a scroll
    for row in [&Tab::ALL[..4], &Tab::ALL[4..]] {
        ui.horizontal(|ui| {
            for &tab in row {
                let r = ui.selectable_label(st.tab == tab, RichText::new(tab.name()).font(sans(12.0)));
                places.push((format!("machine:tab:{}", tab.name()), r.rect));
                if r.clicked() {
                    st.tab = tab;
                    st.pick = 0;
                }
            }
        });
    }
    // the jog under the tabs, so the title and the tabs lead the sheet
    if docked {
        egui::CollapsingHeader::new(RichText::new("MOTION").font(semi(10.5)).color(t.ink2))
            .id_salt("machine:motion")
            .default_open(true)
            .show(ui, |ui| motion(ui, t, st, places));
    }
    ui.separator();
    let own = matches!(st.origin, Some((Level::User | Level::Project, _)) | None);
    let mut d2 = d.clone();
    let mut touch = Touch::default();
    let c = Ctx { t, cites: &d, own };
    egui::ScrollArea::vertical()
        .id_salt("machine:edit-scroll")
        .show(ui, |ui| match st.tab {
            Tab::Machine => tab_machine(ui, &c, &mut d2, &mut touch),
            Tab::Joints => tab_joints(ui, &c, &mut d2, &mut st.pick, &mut touch),
            Tab::Spindles => tab_spindles(ui, &c, &mut d2, &mut st.pick, &mut touch),
            Tab::Changer => tab_changer(ui, &c, &mut d2, &mut touch),
            Tab::Mounts => tab_mounts(ui, &c, &mut d2, &mut st.pick, &mut touch),
            Tab::Bodies => {
                let ms = ModelsCtx {
                    models: &mut st.models,
                    checks: &st.model_checks,
                    kept: st.user.is_some(),
                    from: &mut st.model_from,
                    split: &mut st.split,
                    attach_at: &mut st.attach_at,
                };
                tab_bodies(ui, &c, &mut d2, &mut st.pick, &mut st.file_in, ms, &mut touch)
            }
            Tab::Check => tab_check(ui, t, st.report.as_ref(), &d, &st.q),
        });
    // a body's geometry from a file: beside the saved machine
    if touch.attach.is_some() || touch.fit || touch.detach {
        let dir = match &st.origin {
            Some((Level::User | Level::Project, f)) => {
                std::path::Path::new(f).parent().map(|p| p.to_path_buf())
            }
            _ => None,
        };
        let b = st.pick;
        let not_part = touch
            .attach
            .as_ref()
            .is_some_and(|f| !f.trim().to_ascii_lowercase().ends_with(".fg"));
        let got = if b >= d2.bodies.len() {
            Err("no body chosen".to_string())
        } else if not_part {
            Err("a maker's STEP, IGES, Parasolid or STL file is attached as the body's Model (below): kept in your own library, never beside the machine in a project".into())
        } else if touch.detach {
            d2.bodies[b].part = None;
            Ok(format!(
                "`{}`: no part (its envelope is the body)",
                d2.bodies[b].name
            ))
        } else if let Some(dir) = dir {
            match &touch.attach {
                Some(f) => super::machine_parts::attach(&mut d2, b, &dir, std::path::Path::new(f.trim()))
                    .and_then(|m| {
                        if d2.bodies[b].part.is_some() {
                            super::machine_parts::fit(&mut d2, b, &dir).map(|m2| format!("{m}; {m2}"))
                        } else {
                            Ok(m)
                        }
                    }),
                None => super::machine_parts::fit(&mut d2, b, &dir),
            }
        } else {
            Err("save the machine to the user or project level first: its part files go beside it".into())
        };
        match got {
            Ok(m) => {
                st.message = m;
                touch.edited.push(format!("body.{}", d2.bodies[b].name));
                touch.any = true;
                touch.geometry = true;
            }
            Err(e) => st.message = e,
        }
    }
    if let Some(i) = touch.open_split.take()
        && let Err(e) = st.open_split(i)
    {
        st.message = e;
    }
    if touch.cancel_split {
        st.split = None;
    }
    if touch.apply_split {
        st.message = st.apply_split().unwrap_or_else(|e| e);
    }
    if let Some((body, f)) = touch.attach_model.take() {
        let saved_def = st.def.replace(d2.clone());
        st.message = st.attach_model(body, &f).unwrap_or_else(|e| e);
        st.def = saved_def;
    }
    if let Some(i) = touch.drop_model.filter(|i| *i < st.models.len()) {
        let m = st.models.remove(i);
        st.message = format!("{} removed (and its copy in your library)", m.file);
        st.models_changed();
    }
    if let Some(i) = touch.replace_model.filter(|i| *i < st.models.len()) {
        let m = st.models[i].clone();
        let target = match &m.body {
            Some(b) => d2
                .bodies
                .iter()
                .find(|x| &x.name == b)
                .and_then(|b| models::prims_bounds(&b.prims)),
            None => models::bounds(
                d2.bodies
                    .iter()
                    .filter_map(|b| models::prims_bounds(&b.prims))
                    .flat_map(|(lo, hi)| [lo, hi]),
            ),
        };
        if let (Some(target), Ok(t)) = (target, st.model_tris(&m)) {
            st.models[i].sit_on(&t.pos, target);
            st.message = format!("{} placed on its envelope again", m.file);
        }
        st.models_changed();
    } else if touch.models {
        st.models_changed();
    }
    if let Some(i) = touch.fit_to_model.filter(|i| *i < st.models.len()) {
        let m = st.models[i].clone();
        let at = m
            .body
            .as_ref()
            .and_then(|b| d2.bodies.iter().position(|x| &x.name == b));
        match (at, st.model_tris(&m)) {
            (Some(b), Ok(t)) => {
                if let Some((lo, hi)) =
                    models::bounds(crate::machine_model::placed_points(&t, &m).into_iter())
                {
                    d2.bodies[b].prims = vec![super::machine_parts::fitted(lo, hi)];
                    st.message = format!(
                        "`{}`: envelope = the model's bounds + {} mm ({:.1} x {:.1} x {:.1}); a box: it covers more than the model where the model is not boxy",
                        d2.bodies[b].name,
                        super::machine_parts::FIT_MARGIN,
                        hi[0] - lo[0],
                        hi[1] - lo[1],
                        hi[2] - lo[2]
                    );
                    touch.edited.push(format!("body.{}", d2.bodies[b].name));
                    touch.any = true;
                    touch.geometry = true;
                }
            }
            (_, Err(e)) => st.message = e,
            (None, _) => st.message = "a whole-machine model has no envelope of its own".into(),
        }
    }
    if touch.any {
        for p in &touch.edited {
            d2.cites.retain(|c| &c.path != p);
        }
        for p in &touch.unknown {
            d2.cites.retain(|c| &c.path != p);
            d2.cites.push(Cite {
                path: p.clone(),
                status: CiteStatus::Unknown,
                source: String::new(),
                taken: String::new(),
                value: String::new(),
                basis: USER_UNKNOWN.into(),
                note: String::new(),
            });
        }
        st.def = Some(d2);
        st.changed = true;
        st.report = None;
        st.edited(touch.geometry || !touch.edited.is_empty());
        if touch.geometry {
            st.check_models();
        }
    }
}

const KINDS: [(&str, Kind); Kind::ALL.len()] = Kind::ALL;

fn tab_machine(ui: &mut Ui, c: &Ctx, d: &mut MachineDef, touch: &mut Touch) {
    let t = c.t;
    text_row(ui, t, "Name", &mut d.name, touch);
    pick_row(ui, t, "Kind", "machine:kind", &mut d.kind, &KINDS, touch);
    ui.horizontal(|ui| {
        label_w(ui, t, "Control");
        if ui
            .add(egui::TextEdit::singleline(&mut d.control).desired_width(120.0))
            .changed()
        {
            touch.any = true;
        }
        egui::ComboBox::from_id_salt("machine:dialect")
            .selected_text("dialects")
            .show_ui(ui, |ui| {
                for x in ["fanuc", "haas", "linuxcnc", "grbl", "fanuc-lathe"] {
                    if ui.selectable_label(d.control == x, x).clicked() {
                        d.control = x.into();
                        touch.any = true;
                    }
                }
            });
    });
    let joints: Vec<String> = d
        .joints
        .iter()
        .filter(|j| j.ty == JointType::Linear)
        .map(|j| j.name.clone())
        .collect();
    ui.horizontal(|ui| {
        label_w(ui, t, "Length joint");
        let cur = d.length_joint.clone().unwrap_or_else(|| "(none: lathe)".into());
        egui::ComboBox::from_id_salt("machine:lj")
            .selected_text(cur)
            .show_ui(ui, |ui| {
                if ui
                    .selectable_label(d.length_joint.is_none(), "(none: lathe)")
                    .clicked()
                {
                    d.length_joint = None;
                    touch.any = true;
                }
                for j in &joints {
                    if ui
                        .selectable_label(d.length_joint.as_ref() == Some(j), j)
                        .clicked()
                    {
                        d.length_joint = Some(j.clone());
                        touch.any = true;
                    }
                }
            });
    });
    ui.horizontal(|ui| {
        label_w(ui, t, "Coolants");
        for k in ["flood", "mist", "through", "air"] {
            let mut on = d.coolants.iter().any(|x| x == k);
            if ui.checkbox(&mut on, k).changed() {
                if on {
                    d.coolants.push(k.into());
                } else {
                    d.coolants.retain(|x| x != k);
                }
                touch.any = true;
            }
        }
    });
    ui.horizontal(|ui| {
        label_w(ui, t, "Clearance");
        if ui
            .add(
                egui::DragValue::new(&mut d.clearance)
                    .speed(0.1)
                    .range(0.0..=100.0)
                    .suffix(" mm"),
            )
            .changed()
        {
            touch.any = true;
        }
    });
    text_row(ui, t, "Source", &mut d.source, touch);
    text_row(ui, t, "Taken", &mut d.taken, touch);
    text_row(ui, t, "Note", &mut d.note, touch);
    ui.label(small(
        t,
        "real = false: a machine you made (a real maker's model cites every value)",
    ));
}

fn tab_joints(ui: &mut Ui, c: &Ctx, d: &mut MachineDef, pick: &mut usize, touch: &mut Touch) {
    let t = c.t;
    // the tree: each joint under its parent
    fn rows(ui: &mut Ui, t: &Theme, d: &MachineDef, parent: &str, depth: usize, pick: &mut usize) {
        for (i, j) in d.joints.iter().enumerate() {
            if j.parent == parent {
                let txt = format!(
                    "{}{} {} ({}, {})",
                    "    ".repeat(depth),
                    "-",
                    j.name,
                    if j.ty == JointType::Linear {
                        "linear"
                    } else {
                        "rotary"
                    },
                    if j.side == Side::Head { "head" } else { "table" }
                );
                if ui
                    .selectable_label(*pick == i, RichText::new(txt).font(mono(12.0)).color(t.ink))
                    .clicked()
                {
                    *pick = i;
                }
                if depth < 16 {
                    rows(ui, t, d, &j.name, depth + 1, pick);
                }
            }
        }
    }
    ui.label(RichText::new("base").font(mono(12.0)).color(t.ink2));
    rows(ui, t, d, "base", 0, pick);
    ui.horizontal(|ui| {
        if ui.button("+ child joint").clicked() {
            let parent = d.joints.get(*pick).map_or("base".to_string(), |j| j.name.clone());
            let side = d.joints.get(*pick).map_or(Side::Head, |j| j.side);
            let used: Vec<&str> = d.joints.iter().map(|j| j.letter.as_str()).collect();
            let name = ["U", "V", "W", "X", "Y", "Z"]
                .into_iter()
                .find(|l| !used.contains(l))
                .unwrap_or("W")
                .to_string();
            d.joints.push(forge_machine::def::Joint {
                letter: name.clone(),
                name: name.clone(),
                parent,
                side,
                ty: JointType::Linear,
                axis: [1.0, 0.0, 0.0],
                pivot: [0.0; 3],
                range: Some([-100.0, 100.0]),
                home: 0.0,
                rapid: Some(1000.0),
                max_feed: Some(1000.0),
                accel: None,
                cyclic: false,
                tcp: false,
                preference: 0,
                reset: Reset::Never,
                diameter: false,
                reference: None,
            });
            for f in ["range", "rapid", "max_feed"] {
                touch.unknown.push(format!("joint.{name}.{f}"));
            }
            *pick = d.joints.len() - 1;
            touch.any = true;
            touch.geometry = true;
        }
        if let Some(j) = d.joints.get(*pick) {
            let users = link_users(d, &j.name);
            let r = ui.add_enabled(users.is_empty(), egui::Button::new("Delete"));
            let r = if users.is_empty() {
                r
            } else {
                r.on_disabled_hover_text(format!("used by {}", users.join(", ")))
            };
            if r.clicked() {
                let n = j.name.clone();
                d.joints.remove(*pick);
                d.cites.retain(|c| !c.path.starts_with(&format!("joint.{n}.")));
                *pick = 0;
                touch.any = true;
                touch.geometry = true;
            }
        }
    });
    let Some(j) = d.joints.get(*pick).cloned() else {
        return;
    };
    ui.separator();
    let mut jj = j.clone();
    let p = |f: &str| format!("joint.{}.{f}", j.name);
    let mut name = jj.name.clone();
    ui.horizontal(|ui| {
        label_w(ui, t, "Name");
        if ui
            .add(egui::TextEdit::singleline(&mut name).desired_width(60.0))
            .changed()
        {
            touch.any = true;
        }
        label_w(ui, t, "Letter");
        if ui
            .add(egui::TextEdit::singleline(&mut jj.letter).desired_width(40.0))
            .changed()
        {
            touch.any = true;
        }
    });
    let mut links: Vec<String> = vec!["base".into()];
    links.extend(
        d.joints
            .iter()
            .filter(|x| x.name != j.name)
            .map(|x| x.name.clone()),
    );
    link_row(ui, t, "Parent", "machine:j-parent", &mut jj.parent, &links, touch);
    pick_row(
        ui,
        t,
        "Type",
        "machine:j-type",
        &mut jj.ty,
        &[("linear", JointType::Linear), ("rotary", JointType::Rotary)],
        touch,
    );
    pick_row(
        ui,
        t,
        "Side",
        "machine:j-side",
        &mut jj.side,
        &[("head", Side::Head), ("table", Side::Table)],
        touch,
    );
    vec_row(ui, c, "Axis", &p("axis"), &mut jj.axis, 0.01, touch);
    if jj.ty == JointType::Rotary {
        vec_row(ui, c, "Pivot", &p("pivot"), &mut jj.pivot, 1.0, touch);
    }
    opt_vec_row(
        ui,
        c,
        "Range",
        &p("range"),
        &mut jj.range,
        [-100.0, 100.0],
        1.0,
        touch,
    );
    num_row(ui, c, "Home", &p("home"), &mut jj.home, 1.0, touch);
    let u = if jj.ty == JointType::Linear {
        "mm/min"
    } else {
        "deg/min"
    };
    opt_num_row(
        ui,
        c,
        &format!("Rapid {u}"),
        &p("rapid"),
        &mut jj.rapid,
        1000.0,
        10.0,
        touch,
    );
    opt_num_row(
        ui,
        c,
        "Max feed",
        &p("max_feed"),
        &mut jj.max_feed,
        1000.0,
        10.0,
        touch,
    );
    ui.horizontal(|ui| {
        label_w(ui, t, "Accel");
        let mut has = jj.accel.is_some();
        if ui.checkbox(&mut has, "").changed() {
            jj.accel = if has { Some(1000.0) } else { None };
            touch.edited.push(p("accel"));
            touch.any = true;
        }
        if let Some(a) = &mut jj.accel {
            if ui.add(egui::DragValue::new(a).speed(10.0)).changed() {
                touch.edited.push(p("accel"));
                touch.any = true;
            }
            chip(ui, c, &p("accel"), touch);
        } else {
            ui.label(small(t, "absent: times assume infinite acceleration"));
        }
    });
    ui.horizontal(|ui| {
        if jj.ty == JointType::Rotary {
            touch.any |= ui.checkbox(&mut jj.cyclic, "cyclic").changed();
            touch.any |= ui.checkbox(&mut jj.tcp, "tcp").changed();
        } else {
            touch.any |= ui.checkbox(&mut jj.diameter, "diameter (lathe X)").changed();
        }
    });
    if jj != j {
        if jj.ty == JointType::Linear {
            jj.cyclic = false;
            jj.tcp = false;
        } else {
            jj.diameter = false;
        }
        d.joints[*pick] = jj;
    }
    if name != j.name && !name.is_empty() && name != "base" && !d.joints.iter().any(|x| x.name == name) {
        rename_joint(d, &j.name, &name);
        touch.geometry = true;
    }
}

fn tab_spindles(ui: &mut Ui, c: &Ctx, d: &mut MachineDef, pick: &mut usize, touch: &mut Touch) {
    let t = c.t;
    ui.horizontal_wrapped(|ui| {
        for (i, s) in d.spindles.iter().enumerate() {
            if ui.selectable_label(*pick == i, &s.name).clicked() {
                *pick = i;
            }
        }
    });
    let links: Vec<String> = std::iter::once("base".to_string())
        .chain(d.joints.iter().map(|j| j.name.clone()))
        .collect();
    let Some(s) = d.spindles.get_mut(*pick) else {
        ui.label(small(t, "No spindle"));
        return;
    };
    let p = |f: &str| format!("spindle.{}.{f}", s.name);
    let (pr, pn, pm, pa, pc) = (p("rpm"), p("nose"), p("max"), p("axis"), p("curve"));
    link_row(ui, t, "Link", "machine:s-link", &mut s.link, &links, touch);
    pick_row(
        ui,
        t,
        "Kind",
        "machine:s-kind",
        &mut s.kind,
        &[
            ("milling", forge_machine::def::SpindleKind::Milling),
            ("turning", forge_machine::def::SpindleKind::Turning),
        ],
        touch,
    );
    vec_row(ui, c, "Axis", &pa, &mut s.axis, 0.01, touch);
    vec_row(ui, c, "Nose", &pn, &mut s.nose, 1.0, touch);
    opt_vec_row(ui, c, "rpm", &pr, &mut s.rpm, [100.0, 10000.0], 10.0, touch);
    opt_vec_row(ui, c, "Max", &pm, &mut s.max, [100.0, 20.0], 1.0, touch);
    ui.label(small(
        t,
        "Max: [tool length, diameter] (milling) or [swing, part length] (turning)",
    ));
    text_row(ui, t, "Interface", &mut s.interface, touch);
    ui.label(
        RichText::new("Power curve (rpm, kW)")
            .font(semi(12.0))
            .color(t.ink),
    );
    let mut del = None;
    let mut ch = false;
    for (i, pt) in s.power.iter_mut().enumerate() {
        ui.horizontal(|ui| {
            ch |= ui
                .add(egui::DragValue::new(&mut pt[0]).speed(10.0).suffix(" rpm"))
                .changed();
            ch |= ui
                .add(egui::DragValue::new(&mut pt[1]).speed(0.1).suffix(" kW"))
                .changed();
            if ui.small_button("x").clicked() {
                del = Some(i);
            }
        });
    }
    ui.horizontal(|ui| {
        if ui.button("+ point").clicked() {
            let last = s.power.last().copied().unwrap_or([0.0, 0.0]);
            s.power.push([last[0] + 1000.0, last[1]]);
            ch = true;
        }
        if s.power.is_empty() {
            ui.label(small(t, "none: no power check"));
        } else {
            chip(ui, c, &pc, touch);
        }
    });
    if let Some(i) = del {
        s.power.remove(i);
        ch = true;
    }
    if ch {
        touch.edited.push(pc);
        touch.any = true;
    }
}

fn tab_changer(ui: &mut Ui, c: &Ctx, d: &mut MachineDef, touch: &mut Touch) {
    let t = c.t;
    let mut has = d.changer.is_some();
    if ui.checkbox(&mut has, "Tool changer").changed() {
        // a new changer's numbers are UNKNOWN until the user gives them
        d.changer = has.then_some(Changer {
            manual: false,
            pockets: None,
            change_s: None,
            max_tool_kg: None,
            position: Vec::new(),
        });
        if has {
            for f in ["pockets", "change_s", "max_tool_kg"] {
                touch.unknown.push(format!("changer.{f}"));
            }
        } else {
            d.cites.retain(|c| !c.path.starts_with("changer."));
        }
        touch.any = true;
    }
    if let Some(ch) = &mut d.changer {
        ui.checkbox(&mut ch.manual, "manual (the operator changes tools at M6)");
        let mut p = ch.pockets.map(|p| p as f64);
        opt_num_row(ui, c, "Pockets", "changer.pockets", &mut p, 12.0, 1.0, touch);
        ch.pockets = p.map(|p| p.max(1.0).round() as u32);
        opt_num_row(
            ui,
            c,
            "Change s",
            "changer.change_s",
            &mut ch.change_s,
            3.0,
            0.1,
            touch,
        );
        opt_num_row(
            ui,
            c,
            "Max tool kg",
            "changer.max_tool_kg",
            &mut ch.max_tool_kg,
            5.0,
            0.1,
            touch,
        );
        if !ch.position.is_empty() {
            let pos: Vec<String> = ch.position.iter().map(|(j, v)| format!("{j}={v}")).collect();
            ui.label(small(t, format!("Tool-change position: {}", pos.join(" "))));
        }
    } else {
        ui.label(small(t, "None: tools are changed by hand"));
    }
    for tu in &mut d.turrets {
        ui.separator();
        ui.label(
            RichText::new(format!("Turret {}", tu.name))
                .font(semi(12.0))
                .color(t.ink),
        );
        let p = |f: &str| format!("turret.{}.{f}", tu.name);
        let mut s = tu.stations.map(|s| s as f64);
        opt_num_row(ui, c, "Stations", &p("stations"), &mut s, 8.0, 1.0, touch);
        tu.stations = s.map(|s| s.max(1.0).round() as u32);
        opt_num_row(ui, c, "Index s", &p("index_s"), &mut tu.index_s, 0.5, 0.05, touch);
        vec_row(ui, c, "Center", &p("center"), &mut tu.center, 1.0, touch);
    }
}

fn tab_mounts(ui: &mut Ui, c: &Ctx, d: &mut MachineDef, pick: &mut usize, touch: &mut Touch) {
    let t = c.t;
    ui.horizontal_wrapped(|ui| {
        for (i, m) in d.mounts.iter().enumerate() {
            let k = if m.kind == MountKind::Tool { "tool" } else { "part" };
            if ui
                .selectable_label(*pick == i, format!("{} ({k})", m.name))
                .clicked()
            {
                *pick = i;
            }
        }
    });
    let links: Vec<String> = std::iter::once("base".to_string())
        .chain(d.joints.iter().map(|j| j.name.clone()))
        .collect();
    let Some(m) = d.mounts.get_mut(*pick) else { return };
    let pa = format!("mount.{}.at", m.name);
    link_row(ui, t, "Link", "machine:m-link", &mut m.link, &links, touch);
    vec_row(ui, c, "At", &pa, &mut m.at, 1.0, touch);
    vec_row(ui, c, "Dir", "", &mut m.dir, 0.01, touch);
    if m.kind == MountKind::Part {
        vec_row(ui, c, "X dir", "", &mut m.xdir, 0.01, touch);
    }
    ui.label(small(
        t,
        if m.kind == MountKind::Tool {
            "at: the gauge point; dir: from it to the tool tip"
        } else {
            "at: the fixture datum; dir: the part's +Z; X dir: its +X"
        },
    ));
}

/// Where the last source the user gave for a model is kept (plat::kv).
const MODEL_SOURCE: &str = "machine-model-source";

/// A whole-machine model being split (the Bodies tab's dialog).
#[derive(Clone, Debug)]
pub struct Split {
    /// The model's index.
    pub model: usize,
    pub parts: Vec<SplitPart>,
    /// The row under the pointer: its part is lit in the view.
    pub hover: Option<usize>,
    /// Each row where it was last drawn (tests point at them).
    pub rows: Vec<egui::Rect>,
    /// Just opened: the sheet scrolls it into view on its first frame.
    pub fresh: bool,
    /// Each part's placed bounds on the screen (the host's, each frame).
    pub screen: Vec<Option<egui::Rect>>,
    /// The part last clicked in the view: its row is marked and scrolled to.
    pub picked: Option<usize>,
    /// The picked row is still to be scrolled into view.
    pub scroll_pick: bool,
}

impl Split {
    /// The part under a click in the view: of the parts whose screen bounds hold it, the one with
    /// the smallest (the most specific).
    pub fn part_at(&self, p: egui::Pos2) -> Option<usize> {
        self.screen
            .iter()
            .enumerate()
            .filter_map(|(k, r)| r.filter(|r| r.contains(p)).map(|r| (k, r.area())))
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|x| x.0)
    }
}

#[derive(Clone, Debug)]
pub struct SplitPart {
    /// Its triangles in the file's coordinates (for its picture).
    pub piece: forge_machine_builder::model_files::Piece,
    /// Its bounds placed in the machine's frame at home (mm).
    pub bounds: ([f64; 3], [f64; 3]),
    /// None: not decided; Some(None): left out; Some(Some(body)).
    pub dest: Option<Option<String>>,
    /// The destination is forgecad's guess, not the user's yet.
    pub suggested: bool,
}

impl Split {
    /// "12 parts · 9 assigned · 3 left out" (and how many are still to decide).
    pub fn count_line(&self) -> String {
        let n = self.parts.len();
        let given = self
            .parts
            .iter()
            .filter(|p| matches!(p.dest, Some(Some(_))))
            .count();
        let out = self.parts.iter().filter(|p| matches!(p.dest, Some(None))).count();
        let open = n - given - out;
        let mut s = format!("{n} parts · {given} assigned · {out} left out");
        if open > 0 {
            s.push_str(&format!(" · {open} to decide"));
        }
        s
    }

    pub fn decided(&self) -> bool {
        self.parts.iter().all(|p| p.dest.is_some())
    }
}

/// A guess at the body a part belongs to: the body whose envelope at home overlaps the part's
/// placed bounds most (by the shared volume over the part's), if any overlaps at all.
pub fn guess_body(def: &MachineDef, part: ([f64; 3], [f64; 3])) -> Option<String> {
    let vol = |lo: [f64; 3], hi: [f64; 3]| (0..3).map(|k| (hi[k] - lo[k]).max(0.0)).product::<f64>();
    let own = vol(part.0, part.1).max(1e-9);
    def.bodies
        .iter()
        .filter_map(|b| {
            let (lo, hi) = models::prims_bounds(&b.prims)?;
            let ilo: [f64; 3] = std::array::from_fn(|k| lo[k].max(part.0[k]));
            let ihi: [f64; 3] = std::array::from_fn(|k| hi[k].min(part.1[k]));
            let shared = vol(ilo, ihi) / own;
            (shared > 0.05).then_some((shared, b.name.clone()))
        })
        .max_by(|a, b| a.0.total_cmp(&b.0))
        .map(|x| x.1)
}

/// A model's envelope check and warnings from loading its geometry.
pub struct ModelCheck {
    pub outside: Outside,
    pub notes: std::sync::Arc<[String]>,
}

/// The Bodies tab's view of the attached models.
struct ModelsCtx<'a> {
    models: &'a mut Vec<Model>,
    checks: &'a [Result<ModelCheck, String>],
    /// The note the next attach carries (required).
    from: &'a mut String,
    split: &'a mut Option<Split>,
    attach_at: &'a mut Option<egui::Rect>,
    /// The user's library has a folder here (models are kept in it).
    kept: bool,
}

/// A model file to attach, from the platform's picker (every format forgecad reads as a model).
fn pick_model() -> Option<String> {
    let exts: Vec<&str> = models::Format::EXTS.to_vec();
    crate::plat::pick_file(
        Some("A model of this body (STEP, IGES, Parasolid or STL)"),
        "STEP, IGES, Parasolid or STL",
        &exts,
    )
}

/// One attached model's rows: units, turn, move, and how it sits in the envelope.
fn model_rows(
    ui: &mut Ui,
    t: &Theme,
    i: usize,
    m: &mut Model,
    check: Option<&Result<ModelCheck, String>>,
    display_only: bool,
    touch: &mut Touch,
) {
    let mut ch = false;
    ui.horizontal(|ui| {
        label_w(ui, t, "Model");
        ui.add(egui::Label::new(RichText::new(&m.file).font(sans(12.0)).color(t.ink)).truncate()).on_hover_text(
            "Your own copy, kept in your library (not in the project): the body is drawn as this model; collisions are still found on the envelope.",
        );
        ui.add_space(6.0);
        if ui.small_button("Remove").clicked() {
            touch.drop_model = Some(i);
        }
    });
    ui.horizontal(|ui| {
        label_w(ui, t, "");
        // its provenance: the user's own statement, as a badge; click the words to change them
        let shown = format!("from {}", m.from);
        if let Some(v) =
            super::lib_form::text_cell_as(ui, t, ("machine:model-from", i), &m.from, Some(&shown), 170.0)
            && !v.trim().is_empty()
        {
            m.from = v;
            ch = true;
        }
        super::ux::badge(
            ui,
            t,
            &super::ux::Source::User(
                "your statement of where the file came from and your right to use it".into(),
            ),
        );
    });
    ui.horizontal(|ui| {
        label_w(ui, t, "Units");
        for (w, s) in [("mm", 1.0), ("in", 25.4), ("m", 1000.0)] {
            if ui.selectable_label(m.scale == s, w).clicked() && m.scale != s {
                m.scale = s;
                touch.replace_model = Some(i);
            }
        }
    });
    // one row per axis: the angle, and a quarter turn that re-places it on the envelope
    for (k, a) in ["X", "Y", "Z"].iter().enumerate() {
        ui.horizontal(|ui| {
            label_w(ui, t, &format!("Turn {a}"));
            ch |= ui
                .add_sized(
                    [80.0, 20.0],
                    egui::DragValue::new(&mut m.rotate[k])
                        .speed(1.0)
                        .suffix("°")
                        .max_decimals(2),
                )
                .changed();
            if ui
                .button("+90°")
                .on_hover_text(format!(
                    "a quarter turn about {a}, then placed on the envelope again"
                ))
                .clicked()
            {
                m.rotate[k] = (m.rotate[k] + 90.0) % 360.0;
                touch.replace_model = Some(i);
            }
        });
    }
    for (k, a) in ["X", "Y", "Z"].iter().enumerate() {
        ui.horizontal(|ui| {
            label_w(ui, t, &format!("Move {a}"));
            ch |= super::lib_form::num_edit_in(ui, &mut m.offset[k], "mm", "", Some(110.0));
        });
    }
    ui.horizontal(|ui| {
        label_w(ui, t, "");
        if ui
            .small_button("Place on envelope")
            .on_hover_text("centred over the body's envelope, its bottom on the envelope's bottom")
            .clicked()
        {
            touch.replace_model = Some(i);
        }
    });
    if m.body.is_none() {
        ui.label(small(
            t,
            "Drawn as one piece on the base: it does not move with the axes. Split it to give each of its parts to a body.",
        ));
        if ui
            .button("Split into parts…")
            .on_hover_text("its separate parts (an STL's pieces that share no corner, a STEP's solids), each given to a body, with this placement")
            .clicked()
        {
            touch.open_split = Some(i);
        }
    }
    if let Some(Ok(model)) = check {
        for note in model.notes.iter() {
            said(ui, note, t.warn);
        }
    }
    match check.map(|r| r.as_ref().map(|c| &c.outside)) {
        Some(Ok(o)) if m.body.is_some() && o.out == 0 => {
            ui.label(
                RichText::new(format!(
                    "Inside the collision envelope ({} points checked)",
                    o.points
                ))
                .font(sans(11.0))
                .color(t.success),
            );
        }
        Some(Ok(o)) if m.body.is_some() && display_only => {
            ui.label(
                RichText::new(format!(
                    "{} of {} points outside the envelope: {}",
                    o.out,
                    o.points,
                    forge_machine_builder::model_files::DISPLAY_ONLY
                ))
                .font(sans(11.0))
                .color(t.ink2),
            );
        }
        Some(Ok(o)) if m.body.is_some() => {
            ui.label(
                RichText::new(format!(
                    "Sticks out of the collision envelope by up to {:.1} mm ({} of {} points). Collisions there are not found.",
                    o.worst, o.out, o.points
                ))
                .font(sans(11.0))
                .color(t.warn),
            )
            .on_hover_text(format!(
                "farthest out at ({:.1}, {:.1}, {:.1}) in the machine's frame at home",
                o.at[0], o.at[1], o.at[2]
            ));
            if ui
                .button("Fit envelope to model")
                .on_hover_text("the body's envelope becomes one box around the model")
                .clicked()
            {
                touch.fit_to_model = Some(i);
            }
        }
        Some(Err(e)) => said(ui, e, t.error),
        _ => {}
    }
    if ch {
        touch.models = true;
    }
}

fn tab_bodies(
    ui: &mut Ui,
    c: &Ctx,
    d: &mut MachineDef,
    pick: &mut usize,
    file_in: &mut String,
    ms: ModelsCtx,
    touch: &mut Touch,
) {
    let t = c.t;
    ui.horizontal_wrapped(|ui| {
        for (i, b) in d.bodies.iter().enumerate() {
            if ui.selectable_label(*pick == i, &b.name).clicked() {
                *pick = i;
            }
        }
        if ui.button("+ body").clicked() {
            let n = (1..)
                .map(|k| format!("body{k}"))
                .find(|n| !d.bodies.iter().any(|b| &b.name == n))
                .unwrap();
            d.bodies.push(Body {
                name: n.clone(),
                link: "base".into(),
                prims: vec![Prim::Box {
                    min: [-50.0; 3],
                    max: [50.0; 3],
                }],
                part: None,
                ignore: Vec::new(),
                apart: Vec::new(),
                apart_meshes: Vec::new(),
                clearance: None,
                passes_stock: false,
                check: true,
                label: String::new(),
                envelope: Default::default(),
                solid: None,
            });
            touch.unknown.push(format!("body.{n}"));
            *pick = d.bodies.len() - 1;
            touch.any = true;
            touch.geometry = true;
        }
    });
    // the note every attach carries: where the file came from and the user's right to use it
    let noted = !ms.from.trim().is_empty();
    let why_off = if !ms.kept {
        "no folder for your library on this system"
    } else {
        "First fill in Source: where the file came from and your right to use it."
    };
    ui.horizontal(|ui| {
        label_w(ui, t, "Source");
        ui.add(
            egui::TextEdit::singleline(ms.from)
                .hint_text("e.g. Haas download, my licence")
                .desired_width(200.0),
        )
        .on_hover_text("Required to attach a model: where the file came from and your right to use it. Kept with the model, in your library only.");
    });
    // the whole machine's model, if any, or the button to attach one
    let whole: Vec<usize> = (0..ms.models.len())
        .filter(|&i| ms.models[i].body.is_none())
        .collect();
    for &i in &whole {
        model_rows(ui, t, i, &mut ms.models[i], ms.checks.get(i), false, touch);
    }
    if whole.is_empty()
        && ui
            .add_enabled(ms.kept && noted, egui::Button::new("Attach a model of the whole machine…"))
            .on_hover_text("your own STEP, IGES, Parasolid or STL of the machine; split it afterwards to give its parts to the bodies; kept in your library, never in the project")
            .on_disabled_hover_text(why_off)
            .clicked()
        && let Some(f) = pick_model()
    {
        touch.attach_model = Some((None, f));
    }
    // a split being set up: each part's picture, its size, the body it goes to
    if let Some(sp) = ms.split.as_mut() {
        ui.add_space(4.0);
        let head = ui.label(RichText::new("Split into parts").font(semi(12.0)).color(t.ink));
        if sp.fresh {
            // the dialog opens below the fold: bring it into view, or the click seems to do nothing
            ui.scroll_to_rect(head.rect, Some(egui::Align::TOP));
            sp.fresh = false;
        }
        ui.label(small(
            t,
            "Largest first. Give each part the body it moves with, or leave it out. Point at a row to see its part in the view.",
        ));
        let doc = super::lib_form::doc_units();
        let per = forge_units::lookup(doc).map_or(1.0, |(_, top, bottom)| top / bottom);
        let bodies: Vec<String> = d.bodies.iter().map(|b| b.name.clone()).collect();
        let mut hover = None;
        let mut rows = Vec::new();
        for (k, part) in sp.parts.iter_mut().enumerate() {
            let row = ui
                .horizontal(|ui| {
                    // its picture: the part alone, drawn by the CPU thumbnail renderer
                    let key = super::lib_form::row_key(&[
                        "split",
                        &k.to_string(),
                        &part.piece.tri.len().to_string(),
                        &format!("{:?}", part.bounds),
                    ]);
                    super::ux::thumbnail(ui, t, key, 48.0, || {
                        let pos: Vec<[f32; 3]> = part.piece.pos.iter().map(|q| q.map(|x| x as f32)).collect();
                        crate::thumb::render(
                            &[crate::thumb::Mesh {
                                pos: &pos,
                                tri: &part.piece.tri,
                                colour: [0.62, 0.64, 0.68],
                            }],
                            96,
                            0.82,
                        )
                    });
                    ui.vertical(|ui| {
                        let (lo, hi) = part.bounds;
                        let dim = |k: usize| forge_units::trim(((hi[k] - lo[k]) / per * 10.0).round() / 10.0);
                        ui.label(
                            RichText::new(format!(
                                "Part {} · {} × {} × {} {doc}",
                                k + 1,
                                dim(0),
                                dim(1),
                                dim(2)
                            ))
                            .font(sans(11.5))
                            .color(t.ink),
                        )
                        .on_hover_text(format!("{} triangles", part.piece.tri.len()));
                        ui.horizontal(|ui| {
                            let shown = match &part.dest {
                                None => "choose…".to_string(),
                                Some(None) => "Leave out".to_string(),
                                Some(Some(b)) => b.clone(),
                            };
                            let mut dest = part.dest.clone();
                            egui::ComboBox::from_id_salt(("machine:split", k))
                                .width(110.0)
                                .selected_text(shown)
                                .show_ui(ui, |ui| {
                                    ui.selectable_value(&mut dest, Some(None), "Leave out");
                                    for b in &bodies {
                                        ui.selectable_value(&mut dest, Some(Some(b.clone())), b);
                                    }
                                });
                            if dest != part.dest {
                                part.dest = dest;
                                part.suggested = false;
                            }
                            if part.suggested {
                                ui.label(
                                    RichText::new("suggested")
                                        .font(sans(10.5))
                                        .color(t.ink2.gamma_multiply(0.8)),
                                )
                                .on_hover_text(
                                    "forgecad's guess: the body whose envelope this part overlaps most",
                                );
                            }
                        });
                    });
                })
                .response;
            if ui.rect_contains_pointer(row.rect) {
                hover = Some(k);
            }
            if sp.picked == Some(k) {
                ui.painter().rect_stroke(
                    row.rect.expand(2.0),
                    4.0,
                    egui::Stroke::new(1.5, t.accent),
                    egui::StrokeKind::Outside,
                );
                if sp.scroll_pick {
                    ui.scroll_to_rect(row.rect, Some(egui::Align::Center));
                }
            }
            rows.push(row.rect);
        }
        sp.hover = hover;
        sp.rows = rows;
        sp.scroll_pick = false;
        ui.label(small(t, sp.count_line()));
        let ready = sp.decided();
        ui.horizontal(|ui| {
            if ui
                .add_enabled(ready, egui::Button::new("Split"))
                .on_disabled_hover_text("give every part a body or leave it out")
                .clicked()
            {
                touch.apply_split = true;
            }
            if ui.button("Cancel").clicked() {
                touch.cancel_split = true;
            }
        });
    }
    ui.separator();
    let links: Vec<String> = std::iter::once("base".to_string())
        .chain(d.joints.iter().map(|j| j.name.clone()))
        .collect();
    let names: Vec<String> = d.bodies.iter().map(|b| b.name.clone()).collect();
    if *pick >= d.bodies.len() {
        return;
    }
    let path = format!("body.{}", d.bodies[*pick].name);
    let b = &mut d.bodies[*pick];
    link_row(ui, t, "Link", "machine:b-link", &mut b.link, &links, touch);
    ui.horizontal(|ui| {
        label_w(ui, t, "Envelope");
        // its size first (the boxes' and cylinders' bounds), then where it comes from
        if let Some((lo, hi)) = models::prims_bounds(&b.prims) {
            let doc = super::lib_form::doc_units();
            let per = forge_units::lookup(doc).map_or(1.0, |(_, top, bottom)| top / bottom);
            let d = |k: usize| forge_units::trim(((hi[k] - lo[k]) / per * 100.0).round() / 100.0);
            ui.label(
                RichText::new(format!("{} × {} × {} {doc}", d(0), d(1), d(2)))
                    .font(sans(12.0))
                    .color(t.ink),
            )
            .on_hover_text("the envelope's bounds (x × y × z): collisions are found on it");
        }
        chip(ui, c, &path, touch);
    });
    ui.horizontal(|ui| {
        label_w(ui, t, "Part");
        ui.label(small(
            t,
            b.part
                .clone()
                .unwrap_or_else(|| "none (the envelope is the body)".into()),
        ));
    });
    // the model drawn as this body (the user's own file)
    let bname = b.name.clone();
    match ms
        .models
        .iter()
        .position(|m| m.body.as_deref() == Some(bname.as_str()))
    {
        Some(i) => model_rows(ui, t, i, &mut ms.models[i], ms.checks.get(i), !b.check, touch),
        None => {
            ui.horizontal(|ui| {
                label_w(ui, t, "Model");
                let r = ui.add_enabled(ms.kept && noted, egui::Button::new("Attach model…"));
                *ms.attach_at = Some(r.rect);
                if r
                    .on_hover_text("your own STEP, IGES, Parasolid or STL of this body (the maker's, say): drawn in its place, placed on its envelope; kept in your library, never in the project")
                    .on_disabled_hover_text(why_off)
                    .clicked()
                    && let Some(f) = pick_model()
                {
                    touch.attach_model = Some((Some(bname.clone()), f));
                }
            });
        }
    }
    ui.horizontal(|ui| {
        label_w(ui, t, "Part file");
        ui.add(
            egui::TextEdit::singleline(file_in)
                .hint_text("a forgecad .fg part")
                .desired_width(170.0),
        );
        if ui.button("Browse").clicked()
            && let Some(f) = crate::plat::pick_file(Some("A body's part"), "forgecad part", &["fg"])
        {
            *file_in = f;
        }
    });
    ui.horizontal(|ui| {
        if ui
            .add_enabled(!file_in.trim().is_empty(), egui::Button::new("Attach"))
            .clicked()
        {
            touch.attach = Some(file_in.clone());
        }
        if ui
            .add_enabled(b.part.is_some(), egui::Button::new("Fit envelope to part"))
            .clicked()
        {
            touch.fit = true;
        }
        if ui
            .add_enabled(b.part.is_some(), egui::Button::new("Detach"))
            .clicked()
        {
            touch.detach = true;
        }
    });
    let mut del = None;
    let mut ch = false;
    let mut add: Option<Prim> = None;
    egui::CollapsingHeader::new(RichText::new("Envelope (advanced)").font(sans(12.0)))
        .id_salt(("machine:envelope", *pick))
        .default_open(false)
        .show(ui, |ui| {
            for (i, p) in b.prims.iter_mut().enumerate() {
                match p {
                    Prim::Box { min, max } => {
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(format!("Box {}", i + 1))
                                    .font(semi(11.0))
                                    .color(t.ink),
                            );
                            if super::ux::icon_button(ui, t, "delete", "Remove this box", false).clicked() {
                                del = Some(i);
                            }
                        });
                        for (w, v) in [("Min", min), ("Max", max)] {
                            for (k, a) in ["X", "Y", "Z"].iter().enumerate() {
                                ui.horizontal(|ui| {
                                    label_w(ui, t, &format!("{w} {a}"));
                                    ch |= super::lib_form::num_edit_in(ui, &mut v[k], "mm", "", Some(110.0));
                                });
                            }
                        }
                    }
                    Prim::Cyl { base, axis, r, h } => {
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(format!("Cylinder {}", i + 1))
                                    .font(semi(11.0))
                                    .color(t.ink),
                            );
                            if super::ux::icon_button(ui, t, "delete", "Remove this cylinder", false)
                                .clicked()
                            {
                                del = Some(i);
                            }
                        });
                        for (k, a) in ["X", "Y", "Z"].iter().enumerate() {
                            ui.horizontal(|ui| {
                                label_w(ui, t, &format!("Base {a}"));
                                ch |= super::lib_form::num_edit_in(ui, &mut base[k], "mm", "", Some(110.0));
                            });
                        }
                        ui.horizontal(|ui| {
                            label_w(ui, t, "Axis");
                            for x in axis.iter_mut() {
                                ch |= ui
                                    .add_sized(
                                        [52.0, 20.0],
                                        egui::DragValue::new(x).speed(0.01).max_decimals(3),
                                    )
                                    .changed();
                            }
                        });
                        for (w, v) in [("Radius", r), ("Height", h)] {
                            ui.horizontal(|ui| {
                                label_w(ui, t, w);
                                ch |= super::lib_form::num_edit_in(ui, v, "mm", "", Some(110.0));
                            });
                        }
                    }
                    Prim::OBox { o, axes, size } => {
                        // an oriented box (a fixture's angled block): its corner and sides edited;
                        // its axes shown, set in the record (they must stay orthonormal)
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(format!("Oriented box {}", i + 1))
                                    .font(semi(11.0))
                                    .color(t.ink),
                            );
                            if super::ux::icon_button(ui, t, "delete", "Remove this box", false).clicked() {
                                del = Some(i);
                            }
                        });
                        for (k, a) in ["X", "Y", "Z"].iter().enumerate() {
                            ui.horizontal(|ui| {
                                label_w(ui, t, &format!("Corner {a}"));
                                ch |= super::lib_form::num_edit_in(ui, &mut o[k], "mm", "", Some(110.0));
                            });
                        }
                        for (k, a) in ["X", "Y", "Z"].iter().enumerate() {
                            ui.horizontal(|ui| {
                                label_w(ui, t, &format!("Side {a}"));
                                ch |= super::lib_form::num_edit_in(ui, &mut size[k], "mm", "", Some(110.0));
                            });
                        }
                        ui.label(small(t, format!("Axes {axes:?} (set in the record)")));
                    }
                }
            }
            ui.horizontal(|ui| {
                if ui.button("+ Add box").clicked() {
                    add = Some(Prim::Box {
                        min: [-50.0; 3],
                        max: [50.0; 3],
                    });
                }
                if ui.button("+ Add cylinder").clicked() {
                    add = Some(Prim::Cyl {
                        base: [0.0; 3],
                        axis: [0.0, 0.0, 1.0],
                        r: 50.0,
                        h: 100.0,
                    });
                }
            });
        });
    if let Some(i) = del {
        b.prims.remove(i);
        ch = true;
    }
    if let Some(p) = add {
        b.prims.push(p);
        ch = true;
    }
    // boxes before cylinders: the reader's order
    if ch {
        b.prims.sort_by_key(|p| matches!(p, Prim::Cyl { .. }));
        touch.edited.push(path);
        touch.any = true;
        touch.geometry = true;
    }
    ui.label(
        RichText::new("Touches by construction (not checked)")
            .font(semi(12.0))
            .color(t.ink),
    );
    ui.horizontal_wrapped(|ui| {
        for n in &names {
            if *n == b.name {
                continue;
            }
            let mut on = b.ignore.contains(n);
            if ui.checkbox(&mut on, n).changed() {
                if on {
                    b.ignore.push(n.clone());
                } else {
                    b.ignore.retain(|x| x != n);
                }
                touch.any = true;
            }
        }
    });
}

fn tab_check(ui: &mut Ui, t: &Theme, r: Option<&CheckReport>, d: &MachineDef, _q: &[f64]) {
    let Some(r) = r else {
        ui.label(small(
            t,
            "Not checked yet: \"Check travel\" in the jog bar runs it",
        ));
        return;
    };
    let good = |ok: bool, s: &str| {
        RichText::new(s)
            .font(sans(12.0))
            .color(if ok { t.success } else { t.error })
    };
    ui.label(good(
        r.ok(),
        if r.ok() {
            "no problem found"
        } else {
            "problems found"
        },
    ));
    if let Some(e) = &r.structure {
        ui.label(good(false, &format!("structure: {e}")));
        return;
    }
    ui.label(good(
        r.home.is_empty(),
        if r.home.is_empty() {
            "home pose: every pair clear"
        } else {
            "home pose: contact"
        },
    ));
    for (a, b, v) in &r.home {
        ui.label(good(false, &format!("  {a} / {b}: {v}")));
    }
    ui.label(
        RichText::new("Self-collision through travel")
            .font(semi(12.0))
            .color(t.ink),
    );
    let names: Vec<&str> = d.joints.iter().map(|j| j.name.as_str()).collect();
    for p in &r.pairs {
        let (txt, col) = match &p.travel {
            Travel::Proven => ("proven clear".to_string(), t.success),
            Travel::Hit { q, .. } => (
                format!(
                    "HIT at {}",
                    q.iter()
                        .zip(&names)
                        .map(|(x, n)| format!("{n}={x:.1}"))
                        .collect::<Vec<_>>()
                        .join(" ")
                ),
                t.error,
            ),
            Travel::Near { gap_lo, .. } => (format!("NEAR (bound {gap_lo:.2} mm)"), t.error),
            Travel::Sampled { lines } => (format!("{lines} lines clear, between them not proven"), t.warn),
            Travel::Skipped(w) => (format!("not checked ({w})"), t.ink2),
        };
        let unk = if p.unknown_envelope.is_empty() {
            ""
        } else {
            "  [envelope UNKNOWN]"
        };
        ui.label(
            RichText::new(format!("{} / {}: {txt}{unk}", p.a, p.b))
                .font(sans(11.0))
                .color(col),
        );
    }
    if !r.envelopes.is_empty() {
        ui.label(RichText::new("Parts in envelopes").font(semi(12.0)).color(t.ink));
        for (b, e) in &r.envelopes {
            let (s, col) = match e {
                EnvelopeCheck::Inside { .. } => ("inside".to_string(), t.success),
                EnvelopeCheck::Outside { outside, worst, .. } => {
                    (format!("OUTSIDE ({outside} vertices, {worst:.2} mm)"), t.error)
                }
                EnvelopeCheck::NotChecked(w) => (format!("not checked ({w})"), t.ink2),
            };
            ui.label(RichText::new(format!("{b}: {s}")).font(sans(11.0)).color(col));
        }
    }
    ui.label(RichText::new("Provenance").font(semi(12.0)).color(t.ink));
    for v in &r.values {
        let s = v.status.join(", ");
        let col = if s.contains("unknown") { t.warn } else { t.ink2 };
        ui.label(
            RichText::new(format!("{}: {s}", v.path))
                .font(mono(10.5))
                .color(col),
        );
    }
    for n in &r.notes {
        ui.label(small(t, format!("note: {n}")));
    }
}

fn jog(ui: &mut Ui, t: &Theme, st: &mut MachineUi, places: &mut Vec<(String, egui::Rect)>) {
    let Some(d) = st.def.clone() else { return };
    let mut moved = false;
    ui.horizontal(|ui| {
        ui.label(RichText::new("Jog").font(semi(12.0)).color(t.ink));
        let r = ui.button("Home");
        places.push(("machine:home".into(), r.rect));
        if r.clicked() {
            st.q = d.joints.iter().map(|j| j.home).collect();
            moved = true;
        }
        let r = ui.add_enabled(st.problem.is_none(), egui::Button::new("Check travel"));
        places.push(("machine:check".into(), r.rect));
        if r.clicked() {
            st.run_check();
        }
        if st.problem.is_some() {
            ui.label(
                RichText::new("fix the definition to jog and check")
                    .font(sans(11.0))
                    .color(t.error),
            );
        } else if st.live.is_empty() {
            ui.label(
                RichText::new("no contact at this pose")
                    .font(sans(11.0))
                    .color(t.success),
            );
        } else {
            let s: Vec<String> = st
                .live
                .iter()
                .map(|(a, b, hit)| format!("{a} / {b} {}", if *hit { "HIT" } else { "near" }))
                .collect();
            ui.label(
                RichText::new(format!("contact: {}", s.join(", ")))
                    .font(sans(11.0))
                    .color(t.error),
            );
        }
    });
    ui.spacing_mut().slider_width = 150.0;
    ui.horizontal_wrapped(|ui| {
        for (i, j) in d.joints.iter().enumerate() {
            if i >= st.q.len() {
                break;
            }
            let Some(r) = j.range else {
                ui.label(
                    RichText::new(format!("{}: travel UNKNOWN", j.name))
                        .font(sans(11.0))
                        .color(t.error),
                );
                continue;
            };
            let (lo, hi) = (r[0].min(r[1]), r[0].max(r[1]));
            ui.label(RichText::new(&j.name).font(semi(12.0)).color(t.ink));
            let u = if j.ty == JointType::Linear { " mm" } else { "°" };
            // a copy: the slider rounds what it shows, and only a move by the user may change q
            let mut x = st.q[i];
            let r = ui.add(egui::Slider::new(&mut x, lo..=hi).suffix(u).max_decimals(3));
            places.push((format!("machine:jog:{}", j.name), r.rect));
            if r.changed() && (r.dragged() || r.has_focus() || r.clicked()) {
                st.q[i] = x;
                moved = true;
            }
            ui.add_space(8.0);
        }
    });
    if moved {
        st.jogged();
    }
}

/// The docked sheet's Motion section: Home and Check travel, what touches at this pose, then a
/// row per joint (its name, a slider over its range, the value with its unit).
fn motion(ui: &mut Ui, t: &Theme, st: &mut MachineUi, places: &mut Vec<(String, egui::Rect)>) {
    let Some(d) = st.def.clone() else { return };
    let mut moved = false;
    ui.horizontal(|ui| {
        let r = ui.button("Home");
        places.push(("machine:home".into(), r.rect));
        if r.clicked() {
            st.q = d.joints.iter().map(|j| j.home).collect();
            moved = true;
        }
        let r = ui.add_enabled(st.problem.is_none(), egui::Button::new("Check travel"));
        places.push(("machine:check".into(), r.rect));
        if r.clicked() {
            st.run_check();
        }
    });
    let (line, col) = if st.problem.is_some() {
        ("fix the definition to jog and check".to_string(), t.error)
    } else if st.live.is_empty() {
        ("No contact at this pose".to_string(), t.success)
    } else {
        let s: Vec<String> = st
            .live
            .iter()
            .map(|(a, b, hit)| format!("{a} / {b} {}", if *hit { "touch" } else { "near" }))
            .collect();
        (format!("Contact: {}", s.join(", ")), t.error)
    };
    ui.label(RichText::new(line).font(sans(11.0)).color(col));
    let w = (ui.available_width() - 84.0 - 16.0).max(120.0);
    for (i, j) in d.joints.iter().enumerate() {
        if i >= st.q.len() {
            break;
        }
        let Some(r) = j.range else {
            ui.horizontal(|ui| {
                label_w(ui, t, &j.name);
                ui.label(RichText::new("travel UNKNOWN").font(sans(11.0)).color(t.error));
            });
            continue;
        };
        let (lo, hi) = (r[0].min(r[1]), r[0].max(r[1]));
        ui.horizontal(|ui| {
            label_w(ui, t, &j.name);
            ui.spacing_mut().slider_width = (w - 90.0).max(60.0);
            let u = if j.ty == JointType::Linear { " mm" } else { "°" };
            // a copy: the slider rounds what it shows, and only a move by the user may change q
            let mut x = st.q[i];
            let r = ui.add(egui::Slider::new(&mut x, lo..=hi).suffix(u).max_decimals(3));
            places.push((format!("machine:jog:{}", j.name), r.rect));
            if r.changed() && (r.dragged() || r.has_focus() || r.clicked()) {
                st.q[i] = x;
                moved = true;
            }
        });
    }
    if moved {
        st.jogged();
    }
}

fn brake_library(ui: &mut Ui, t: &Theme, st: &mut MachineUi, places: &mut Vec<(String, egui::Rect)>) {
    let project = st.project.clone();
    let Some(b) = &mut st.brake else { return };
    super::machine_brake::library(ui, t, b, project.as_deref(), places);
    ui.separator();
    ui.horizontal(|ui| {
        label_w(ui, t, "Save to");
        ui.selectable_value(&mut st.level, Level::User, "User");
        ui.add_enabled_ui(st.project.is_some(), |ui| {
            ui.selectable_value(&mut st.level, Level::Project, "Project");
        });
    });
    let Some(b) = &mut st.brake else { return };
    let r = ui.add_enabled(
        b.cur.is_some(),
        egui::Button::new(if b.changed { "Save *" } else { "Save" }),
    );
    places.push(("brake:save".into(), r.rect));
    if r.clicked() {
        b.save(st.level, project.as_deref());
    }
    if !b.message.is_empty() {
        ui.label(RichText::new(&b.message).font(sans(11.0)).color(t.ink2));
    }
}

fn brake_bar(ui: &mut Ui, t: &Theme, st: &mut MachineUi, places: &mut Vec<(String, egui::Rect)>) {
    let Some(b) = &mut st.brake else { return };
    ui.horizontal(|ui| {
        ui.label(RichText::new("Checks").font(semi(12.0)).color(t.ink));
        let r = ui.add_enabled(b.cur.is_some() && b.problem.is_none(), egui::Button::new("Check"));
        places.push(("brake:check".into(), r.rect));
        if r.clicked() {
            b.check();
        }
        let (txt, col) = match &b.problem {
            Some(p) => (format!("refused: {p}"), t.error),
            None => (b.message.clone(), t.ink2),
        };
        ui.label(RichText::new(txt).font(sans(11.0)).color(col));
    });
    ui.label(small(
        t,
        "The preview is the record's exact section (forge-brake's) drawn along the bed (over its longest segment, at most four times the section's size); a press: its ram, bed and housing as blocks. Amber: stand-in values for unknown ones.",
    ));
}

/// Over a machine's view, while the chosen body is drawn as the user's model: its collision
/// envelope dashed on top (the model would hide it), and where the model is farthest outside it.
fn envelope_overlay(ctx: &egui::Context, t: &Theme, st: &MachineUi, v: egui::Rect) {
    if st.envelope_px.is_empty() {
        return;
    }
    let p = ctx
        .layer_painter(egui::LayerId::new(
            egui::Order::Foreground,
            egui::Id::unique("machine:envelope"),
        ))
        .with_clip_rect(v);
    let col = if st.out_px.is_some() { t.warn } else { t.ink2 };
    let stroke = egui::Stroke::new(1.5, col);
    for c in &st.envelope_px {
        for a in 0..8usize {
            for bit in [1usize, 2, 4] {
                if a & bit == 0 {
                    p.extend(egui::Shape::dashed_line(&[c[a], c[a | bit]], stroke, 6.0, 4.0));
                }
            }
        }
    }
    if let Some((at, d)) = st.out_px {
        p.circle_filled(at, 4.5, t.warn);
        let text = format!("{d:.1} mm outside the envelope");
        let g = p.layout_no_wrap(text, sans(11.0), t.ink);
        let r = egui::Rect::from_min_size(
            at + vec2(10.0, -g.size().y / 2.0 - 3.0),
            g.size() + vec2(10.0, 6.0),
        );
        p.rect_filled(r, 3.0, t.raised);
        p.rect_stroke(r, 3.0, egui::Stroke::new(1.0, t.warn), egui::StrokeKind::Inside);
        p.galley(r.min + vec2(5.0, 3.0), g, t.ink);
    }
}

/// Over the view of a library record: the ghosts' labels (what the record does not give), and a
/// long tool's section to scale with its dimensions (docs/ux/STANDARD.md §4).
fn overlay(ctx: &egui::Context, t: &Theme, st: &MachineUi, v: egui::Rect) {
    let p = ctx.layer_painter(egui::LayerId::new(
        egui::Order::Foreground,
        egui::Id::unique("machine:overlay"),
    ));
    let p = p.with_clip_rect(v);
    // the labels in two columns at the view's sides (the side nearer each one's anchor),
    // stacked down from their anchors so none overlaps another, each with a leader to its anchor
    let inset_top = st
        .inset
        .as_ref()
        .map(|_| v.bottom() - (v.width().min(v.height()) / 3.0).clamp(140.0, 220.0) - 24.0);
    let wrap = (v.width() * 0.26).clamp(150.0, 260.0);
    let mut sides: [Vec<(egui::Pos2, &String)>; 2] = [Vec::new(), Vec::new()];
    for (at, words) in st.view_labels.iter().filter(|(_, w)| !w.is_empty()) {
        sides[usize::from(at.x > v.center().x)].push((*at, words));
    }
    for (side, list) in sides.iter_mut().enumerate() {
        list.sort_by(|a, b| a.0.y.total_cmp(&b.0.y));
        let mut next = v.top() + 44.0;
        for (at, words) in list.iter() {
            let g = p.layout(words.to_string(), sans(11.0), t.ink, wrap);
            let size = g.size() + vec2(12.0, 8.0);
            let mut y = at.y.max(next) - size.y / 2.0;
            y = y.max(next);
            let bottom = if side == 0 {
                inset_top.unwrap_or(v.bottom() - 12.0)
            } else {
                v.bottom() - 12.0
            };
            y = y.min(bottom - size.y);
            let x = if side == 0 {
                v.left() + 12.0
            } else {
                v.right() - 12.0 - size.x
            };
            let box_ = egui::Rect::from_min_size(pos2(x, y), size);
            next = box_.bottom() + 6.0;
            let foot = if side == 0 {
                box_.right_center()
            } else {
                box_.left_center()
            };
            p.line_segment([*at, foot], egui::Stroke::new(1.0, t.ink2.gamma_multiply(0.8)));
            p.circle_filled(*at, 2.5, t.ink2);
            p.rect_filled(box_, 4.0, t.surface.gamma_multiply(0.94));
            p.rect_stroke(
                box_,
                4.0,
                egui::Stroke::new(1.0, t.line),
                egui::StrokeKind::Inside,
            );
            p.galley(box_.min + vec2(6.0, 4.0), g, t.ink);
        }
    }
    if let Some((outline, dims)) = &st.inset {
        // a corner of the view: a third of its shorter side, 140 to 220 px
        let side = (v.width().min(v.height()) / 3.0).clamp(140.0, 220.0);
        let r = egui::Rect::from_min_size(pos2(v.left() + 12.0, v.bottom() - side - 12.0), vec2(side, side));
        p.rect_filled(r, 6.0, t.surface.gamma_multiply(0.95));
        p.rect_stroke(r, 6.0, egui::Stroke::new(1.0, t.line), egui::StrokeKind::Inside);
        p.text(
            r.min + vec2(10.0, 8.0),
            egui::Align2::LEFT_TOP,
            "Section (to scale)",
            semi(11.0),
            t.ink,
        );
        let area = egui::Rect::from_min_max(
            r.min + vec2(10.0, 28.0),
            pos2(r.max.x - 10.0, r.max.y - 18.0 - 15.0 * dims.len() as f32),
        );
        let (mut lo, mut hi) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
        for q in outline {
            lo = [lo[0].min(q[0]), lo[1].min(q[1])];
            hi = [hi[0].max(q[0]), hi[1].max(q[1])];
        }
        if lo[0].is_finite() {
            let s = (area.width() as f64 / (hi[0] - lo[0]).max(1e-9))
                .min(area.height() as f64 / (hi[1] - lo[1]).max(1e-9));
            let c = area.center();
            let mid = [(lo[0] + hi[0]) / 2.0, (lo[1] + hi[1]) / 2.0];
            let pts: Vec<egui::Pos2> = outline
                .iter()
                .map(|q| {
                    pos2(
                        c.x + ((q[0] - mid[0]) * s) as f32,
                        c.y - ((q[1] - mid[1]) * s) as f32,
                    )
                })
                .collect();
            p.add(egui::Shape::closed_line(pts, egui::Stroke::new(1.5, t.ink)));
        }
        for (k, (l, val)) in dims.iter().enumerate() {
            p.text(
                pos2(
                    r.left() + 10.0,
                    r.bottom() - 10.0 - 15.0 * (dims.len() - 1 - k) as f32,
                ),
                egui::Align2::LEFT_BOTTOM,
                format!("{l}  {val}"),
                sans(11.0),
                if val == "unknown" { t.error } else { t.ink2 },
            );
        }
    }
}

#[cfg(test)]
mod off_tests {
    use super::*;

    fn home_on(m: MachineUi) -> bool {
        let sh = Shell {
            machine: Some(m),
            ..Shell::default()
        };
        groups(&sh)
            .iter()
            .flat_map(|g| g.big.iter())
            .any(|t| t.name == "Home Axes" && t.action.is_some())
    }

    /// With no machine loaded, Home Axes and the record's tools say why they are off (the button
    /// audit found Home Axes silent); a loaded valid machine's Home Axes is on.
    #[test]
    fn the_builders_tools_say_why_they_are_off() {
        let mut m = MachineUi::new(None);
        m.def = None;
        m.problem = None;
        let w = why_off(&m, "Home Axes").unwrap();
        assert!(w.starts_with("Open or make a machine first"), "{w}");
        assert!(!home_on(m));
        let mut m = MachineUi::new(None);
        m.load(
            forge_machine::library::builtin_named("generic-vmc3").unwrap(),
            None,
            Vec::new(),
        );
        assert!(m.problem.is_none(), "{:?}", m.problem);
        assert!(why_off(&m, "Save").unwrap().starts_with("Nothing to save"));
        // at home already: off, saying so (a click would change nothing)
        assert!(
            why_off(&m, "Home Axes")
                .unwrap()
                .starts_with("The axes are at home already")
        );
        let mut jogged = MachineUi::new(None);
        jogged.load(
            forge_machine::library::builtin_named("generic-vmc3").unwrap(),
            None,
            Vec::new(),
        );
        assert!(!home_on(m));
        jogged.q[0] += 10.0;
        assert!(home_on(jogged));
    }
}
