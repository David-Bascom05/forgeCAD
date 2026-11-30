//! The Robot workspace's panel (research/export/urdf-editor.md §6): a URDF setup's links
//! and joints as a tree from the root, a slider per moving joint (held within its limits; a
//! mimic follows its leader), the selected joint's or link's values with each field marked
//! linked or overridden, and what the export says (its refusal with fixes, warnings, notes).
//! The host (gui_urdf.rs) reads `q` and moves the parts; nothing here edits a document yet.

use crate::shell::Shell;
use crate::shell::icons;
use crate::shell::theme::{Theme, medium, mono, sans};
use crate::shell::ux;
use egui::{Align2, RichText, Sense, Stroke, Ui, pos2, vec2};
use forge_urdf::doc::Edit;
use forge_urdf::{Conflict, Exported, UrdfError, UrdfView, ViewJoint};
use std::collections::BTreeMap;

/// What the panel asks of the host, in order.
#[derive(Clone, Debug, PartialEq)]
pub enum UrdfAct {
    /// An edit of the URDF setup's text (the setup written first if it is not yet).
    Edit(Edit),
    /// A joint's argument written in the source assembly (`SetArg`), then the robot's override
    /// of it reset.
    Assembly {
        joint: String,
        arg: String,
        text: String,
        then: Edit,
    },
    /// the URDF setup's text as it was before the last edit.
    Undo,
    /// The URDF written beside the setup, as `forgecad export F urdf` writes it.
    Export,
    /// The robot for a simulator (SDF, MJCF) beside the setup, as `forgecad export F sdf|mjcf`.
    ExportSim(forge_urdf::sim::Format),
    /// The same with unknown effort and velocity written 0, marked as placeholders
    /// (`placeholder-limits`).
    ExportSimPlaceholders(forge_urdf::sim::Format),
    /// Solve the Reach target now (the sheet's Solve, a typed target).
    Solve,
    /// The setup written as it stands (the first save of one never written; Ctrl+S).
    Save,
    /// Another of the assembly's setups, by its file.
    Pick(String),
    /// A new setup of the assembly: `arm.NAME.urdf.fg`, made on its first save.
    NewSetup,
}

/// A change to the robot's tree, on the selected link or joint.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TreeOp {
    MakeRoot,
    Drop,
    Merge,
    Freeze,
    Frame,
    Hull,
}

impl TreeOp {
    pub fn label(self) -> &'static str {
        match self {
            TreeOp::MakeRoot => "Make root",
            TreeOp::Drop => "Drop",
            TreeOp::Merge => "Merge into parent",
            TreeOp::Freeze => "Freeze here",
            TreeOp::Frame => "Add frame",
            TreeOp::Hull => "Collision: hull",
        }
    }
    pub fn icon(self) -> &'static str {
        match self {
            TreeOp::MakeRoot => "groundplane",
            TreeOp::Drop => "delete",
            TreeOp::Merge => "combine",
            TreeOp::Freeze => "jfastened",
            TreeOp::Frame => "ucs",
            TreeOp::Hull => "solids",
        }
    }
    pub fn tip(self) -> &'static str {
        match self {
            TreeOp::MakeRoot => "the tree hung from this link",
            TreeOp::Drop => "out of the URDF: no visual, collision or mass",
            TreeOp::Merge => "one link with its parent (across a fixed joint)",
            TreeOp::Freeze => "a fixed joint in the URDF, at its value now",
            TreeOp::Frame => "a tool or sensor frame on this link",
            TreeOp::Hull => "its collision the convex hull of its meshes",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Sel {
    Link(String),
    Joint(String),
}

/// a URDF setup open in the workspace, and the panel's state.
#[derive(Default)]
pub struct UrdfPanel {
    /// The URDF setup and the source it shows.
    pub file: String,
    /// A setup not yet written: its text, written on its first save (an edit, Ctrl+S, Export),
    /// so a person never makes or names the file themselves.
    pub pending: Option<String>,
    /// The assembly's setups (the default first), for the picker: their files.
    pub setups: Vec<String>,
    /// Where the sheet's buttons were this frame, by name (`urdf:limit:override`, ..): the
    /// shell's places for the tests' clicks.
    pub hits: Vec<(String, egui::Rect)>,
    pub source: Option<String>,
    pub name: String,
    pub view: Option<UrdfView>,
    /// (line, statement, field, linked, set) as the export applied them.
    pub overrides: Vec<(usize, String, String, String, String)>,
    pub warnings: Vec<String>,
    pub notes: Vec<String>,
    /// The export's refusal: kind, text, fixes.
    pub error: Option<(String, String, Vec<String>)>,
    /// Each moving joint's value as the sliders have it (URDF units).
    pub q: BTreeMap<String, f64>,
    pub sel: Option<Sel>,
    /// The sliders moved: the host places the parts again.
    pub changed: bool,
    /// The source was solved again: the export runs again.
    pub stale: bool,
    /// Overrides the source moved under, each to keep or reset.
    pub conflicts: Vec<Conflict>,
    /// Asks for the host.
    pub out: Vec<UrdfAct>,
    /// The document's text before each edit, for Undo.
    pub undo: Vec<String>,
    /// Values typed in the selected joint's or link's fields, not yet sent.
    pub draft: BTreeMap<String, f64>,
    /// The last thing the host did, said.
    pub said: String,
    /// The environment's browser drew the tree this frame.
    pub side_drawn: bool,
    /// The 3D view's overlays: joint frames and axes, centres of mass.
    pub show_axes: bool,
    pub show_com: bool,
    pub open: bool,
    /// The view was fitted to the robot since the environment was entered.
    pub framed: bool,
    /// Each joint's name over the view this frame: (name, where in points from the view's
    /// corner, selected); the host puts them at the axis arrows' tips.
    pub labels: Vec<(String, [f32; 2], bool)>,
    /// Move Tool (IK): a link's tool point taken to a target, dragged in the view or typed.
    pub reach: Option<Reach>,
    /// The last export's refusal: its format, kind, the person's words, and the CLI's fixes (on
    /// its hover), shown in the sheet.
    pub export_refused: Option<(String, String, String, Vec<String>)>,
    /// The view to be framed on the robot and Move Tool's target (Move Tool on, a typed Solve).
    pub reach_frame: bool,
}

/// Move Tool's state: the link moved, its target (mm, the robot's frame; `rpy` its turn too,
/// degrees), and what the last solve said.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Reach {
    pub link: String,
    pub target: [f64; 3],
    pub rpy: Option<[f64; 3]>,
    /// The target where the drag began (mm).
    pub from: Option<[f64; 3]>,
    pub result: Option<ReachOut>,
}

/// One solve, as the sheet reads it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ReachOut {
    pub reachable: bool,
    /// The reason's kind and words when not.
    pub reason: Option<(String, String)>,
    /// mm and degrees off.
    pub pos_err: f64,
    pub rot_err_deg: f64,
    pub manipulability: f64,
    /// σ_min / σ_max: near 0, near a singularity.
    pub conditioning: f64,
    pub at_limits: Vec<String>,
    pub redundancy: usize,
}

impl UrdfPanel {
    pub fn new(file: &str) -> UrdfPanel {
        UrdfPanel {
            file: file.to_string(),
            open: true,
            show_axes: true,
            show_com: true,
            // the export runs when the host first sees it
            stale: true,
            ..UrdfPanel::default()
        }
    }

    /// The export's answer: the view and its notes, or its refusal (the last view stays).
    pub fn load(&mut self, r: Result<Exported, UrdfError>) {
        match r {
            Ok(e) => {
                self.name = e.name.clone();
                self.overrides = e.overrides.clone();
                self.warnings = e.warnings.clone();
                self.notes = e.notes.clone();
                self.error = None;
                self.conflicts.clear();
                // values kept for joints that are still there
                let keep: BTreeMap<String, f64> = self
                    .q
                    .iter()
                    .filter(|(k, _)| e.view.joints.iter().any(|j| j.name == **k))
                    .map(|(k, v)| (k.clone(), *v))
                    .collect();
                self.q = keep;
                self.view = Some(e.view);
                self.changed = true;
            }
            Err(e) => {
                self.conflicts = match &e {
                    UrdfError::Conflicts(cs) => cs.clone(),
                    _ => vec![],
                };
                self.error = Some((e.kind().to_string(), e.text(), e.fixes()));
            }
        }
    }

    /// A joint's value now: the slider's, a mimic's from its leader, else its export position.
    pub fn value(&self, j: &ViewJoint) -> f64 {
        if let Some((leader, m, off)) = &j.mimic {
            let l = self
                .view
                .as_ref()
                .and_then(|v| v.joints.iter().find(|x| x.name == *leader));
            let lv = l.map_or(0.0, |l| self.value(l));
            return m * lv + off;
        }
        self.q
            .get(&j.name)
            .copied()
            .unwrap_or_else(|| j.position.first().copied().unwrap_or(0.0))
    }

    /// Every slider back to the export pose.
    pub fn home(&mut self) {
        self.q.clear();
        self.changed = true;
    }

    /// A joint moved by hand (or by a test): held within its limits.
    pub fn set(&mut self, joint: &str, v: f64) -> bool {
        let Some(j) = self
            .view
            .as_ref()
            .and_then(|w| w.joints.iter().find(|j| j.name == joint))
        else {
            return false;
        };
        if j.mimic.is_some() || j.position.len() != 1 {
            return false;
        }
        let v = j.clamp(v);
        self.q.insert(joint.to_string(), v);
        self.changed = true;
        true
    }

    /// The line of the robot's statement overriding `what` (`joint(elbow)`), if it has one.
    fn line_of(&self, what: &str) -> Option<usize> {
        self.overrides.iter().find(|o| o.1 == what).map(|o| o.0)
    }

    /// How the document names a joint: `src.J` where it is one URDF joint of source joint J,
    /// else its URDF name as a string.
    fn joint_target(&self, j: &ViewJoint) -> String {
        let one = self
            .view
            .as_ref()
            .is_some_and(|v| v.joints.iter().filter(|x| x.of == j.of).count() == 1);
        if self.source.is_some() && one && !j.of.is_empty() {
            format!("src.{}", j.of)
        } else {
            format!("\"{}\"", j.name)
        }
    }

    /// A field of a joint set as an override: on its statement if it has one, else a new one;
    /// with the source's value recorded (`was`) when the field was linked till now.
    pub fn set_joint(&mut self, j: &ViewJoint, field: &str, text: String, was: Option<String>) {
        let what = format!("joint({})", j.name);
        let overridden = self.overridden(&what, field).is_some();
        self.out.push(UrdfAct::Edit(Edit::Set {
            line: self.line_of(&what),
            call: "joint".into(),
            target: self.joint_target(j),
            field: field.into(),
            text,
            was: if overridden { None } else { was },
        }));
    }

    /// The edit a tree operation is on the selection, or why it can't be.
    pub fn tree_edit(&self, op: TreeOp) -> Result<Edit, String> {
        let view = self.view.as_ref().ok_or("the URDF is not built yet")?;
        if op == TreeOp::Freeze {
            let Some(Sel::Joint(n)) = &self.sel else {
                return Err("select a joint".into());
            };
            let j = view.joints.iter().find(|j| j.name == *n).ok_or("no such joint")?;
            if j.position.len() != 1 || j.mimic.is_some() {
                return Err("a moving joint of one value".into());
            }
            if j.of != j.name || self.source.is_none() {
                return Err("a source joint of one freedom".into());
            }
            let v = self.value(j);
            let at = if j.kind == "prismatic" {
                format!("{}", (v * 1000.0 * 1e6).round() / 1e6)
            } else {
                format!("{}deg", (v.to_degrees() * 1e6).round() / 1e6)
            };
            return Ok(Edit::Add {
                text: format!("freeze(src.{}, at: {at})", j.of),
            });
        }
        let Some(Sel::Link(n)) = &self.sel else {
            return Err("select a link".into());
        };
        let l = view.links.iter().find(|l| l.name == *n).ok_or("no such link")?;
        let target = self.link_target(l);
        let up = view.joints.iter().find(|j| j.child == l.name);
        let has_kids = view.joints.iter().any(|j| j.parent == l.name);
        Ok(match op {
            TreeOp::MakeRoot => {
                if self.source.is_none() || l.bodies.is_empty() {
                    return Err("a link of the source".into());
                }
                if view.root == l.name {
                    return Err("it is the root".into());
                }
                Edit::Put {
                    call: "root".into(),
                    text: format!("root({target})"),
                }
            }
            TreeOp::Drop => {
                if view.root == l.name || has_kids {
                    return Err("a leaf, not the root".into());
                }
                Edit::Add {
                    text: format!("drop({target})"),
                }
            }
            TreeOp::Merge => {
                let j = up.ok_or("the root has no parent")?;
                if j.kind != "fixed" {
                    return Err("the joint above moves: freeze it first".into());
                }
                let parent = view
                    .links
                    .iter()
                    .find(|x| x.name == j.parent)
                    .ok_or("no parent")?;
                Edit::Add {
                    text: format!("merge({}, {target})", self.link_target(parent)),
                }
            }
            TreeOp::Hull => Edit::Add {
                text: format!("collision({target}, hull)"),
            },
            TreeOp::Frame => {
                let name = (0..)
                    .map(|k| {
                        if k == 0 {
                            "tool".to_string()
                        } else {
                            format!("tool{k}")
                        }
                    })
                    .find(|n| !view.links.iter().any(|x| x.name == *n))
                    .unwrap_or_default();
                Edit::Add {
                    text: format!("{name} = frame(on: {target}, at: pose())"),
                }
            }
            TreeOp::Freeze => unreachable!(),
        })
    }

    /// How the document names a link: `src.B` by a source instance it holds, else its name.
    pub fn link_target(&self, l: &forge_urdf::ViewLink) -> String {
        match l.bodies.first() {
            Some(b) if self.source.is_some() => format!("src.{b}"),
            _ => format!("\"{}\"", l.name),
        }
    }

    fn overridden(&self, what: &str, field: &str) -> Option<&str> {
        self.overrides
            .iter()
            .find(|o| o.1 == what && o.2 == field)
            .map(|o| o.3.as_str())
    }
}

/// Where a value shown came from (docs/ux/STANDARD.md §6).
#[derive(Clone, Debug, PartialEq)]
enum Prov {
    /// Linked: the source assembly's (its mass from its materials); the source's file.
    Linked(String),
    /// the URDF setup's own; with the source's value it replaced, if it had one.
    Yours(Option<String>),
    /// Not given anywhere.
    Unknown,
}

/// One badge, one column wide, the hover its detail: the shared widget (`shell::ux::badge`) for
/// the robot's own values and unknown ones; `from assembly` (which it has no word for) drawn
/// the same size, blue.
fn badge(ui: &mut Ui, t: &Theme, b: &Prov) {
    match b {
        Prov::Yours(Some(was)) => {
            ux::badge(
                ui,
                t,
                &ux::Source::User(format!(
                    "The URDF setup's override; the assembly has {}.",
                    pretty(was)
                )),
            );
        }
        Prov::Yours(None) => {
            ux::badge(
                ui,
                t,
                &ux::Source::User("The URDF setup's own value: the assembly has none.".into()),
            );
        }
        Prov::Unknown => {
            ux::badge(ui, t, &ux::Source::Unknown);
        }
        Prov::Linked(from) => {
            ux::badge(
                ui,
                t,
                &ux::Source::Linked(format!("From {from}: the source's value, linked.")),
            );
        }
    }
}

/// A value in the document's words made readable: `(-135deg, 135deg)` → `−135…135°`.
fn pretty(text: &str) -> String {
    let t = text.trim();
    let inner = t.strip_prefix('(').and_then(|x| x.strip_suffix(')')).unwrap_or(t);
    let parts: Vec<String> = inner
        .split(',')
        .map(|x| {
            let x = x.trim();
            let (n, deg) = match x.strip_suffix("deg") {
                Some(n) => (n.trim(), true),
                None => (x, false),
            };
            let n = n.replacen('-', "−", 1);
            if deg { format!("{n}°") } else { n }
        })
        .collect();
    match &parts[..] {
        [a, b] => match (a.strip_suffix('°'), b.strip_suffix('°')) {
            (Some(a), Some(_)) => format!("{a}…{b}"),
            _ => format!("{a}…{b}"),
        },
        _ => parts.join(", "),
    }
}

/// The first moving joint with no effort or velocity set: the one Set limits… opens.
fn unset_actuation(v: &UrdfView) -> Option<String> {
    v.joints
        .iter()
        .find(|j| j.position.len() == 1 && (j.effort.is_none() || j.velocity.is_none()))
        .map(|j| j.name.clone())
}

/// A number to the precision it carries, at most `dec` places, at least one.
fn num(x: f64, dec: usize) -> String {
    let s = format!("{x:.dec$}");
    let s = if s.contains('.') {
        let s = s.trim_end_matches('0');
        if s.ends_with('.') {
            format!("{s}0")
        } else {
            s.to_string()
        }
    } else {
        s
    };
    let s = if s == "-0.0" { "0.0".to_string() } else { s };
    s.replacen('-', "−", 1)
}

/// A length given in mm (the view's frames are the source's, in mm), in the user's unit.
fn len(mm: f64, inch: bool) -> String {
    ux::show(mm, ux::Qty::Length, sys(inch))
}

/// The user's unit system (the status bar's mm / in).
fn sys(inch: bool) -> ux::System {
    if inch {
        ux::System::Inch
    } else {
        ux::System::Metric
    }
}

/// An axis as a direction: `+Z` along a frame axis, else its components.
fn axis_text(a: [f64; 3]) -> String {
    for (k, n) in ["X", "Y", "Z"].iter().enumerate() {
        let other = (0..3).filter(|&i| i != k).all(|i| a[i].abs() < 1e-9);
        if other && (a[k].abs() - 1.0).abs() < 1e-9 {
            return format!("{}{n}", if a[k] > 0.0 { "+" } else { "−" });
        }
    }
    format!("({}, {}, {})", num(a[0], 4), num(a[1], 4), num(a[2], 4))
}

/// A joint type's human name.
fn kind_name(k: &str) -> &'static str {
    match k {
        "revolute" => "Revolute",
        "continuous" => "Continuous",
        "prismatic" => "Prismatic",
        "fixed" => "Fixed",
        "floating" => "Floating",
        "planar" => "Planar",
        _ => "Joint",
    }
}

/// A joint type's icon.
fn kind_icon(k: &str) -> &'static str {
    match k {
        "revolute" | "continuous" => "jrevolute",
        "prismatic" => "jslider",
        "fixed" => "jfastened",
        "planar" => "jmate",
        _ => "ball",
    }
}

/// Upper case first.
fn cap(s: &str) -> String {
    let mut c = s.chars();
    c.next()
        .map_or_else(String::new, |f| f.to_uppercase().chain(c).collect())
}

/// A titled section of the sheet.
fn section(ui: &mut Ui, t: &Theme, title: &str) {
    ui.add_space(10.0);
    ui.label(RichText::new(title).font(medium(12.0)).color(t.ink));
    ui.separator();
}

/// A sheet's row: label (its raw key on hover), the value right-aligned in a fixed column, a
/// badge. In a three-column grid.
fn row(ui: &mut Ui, t: &Theme, label: &str, key: &str, value: &str, prov: Option<&Prov>) {
    let l = ui.label(RichText::new(label).font(sans(12.0)).color(t.ink2));
    if !key.is_empty() {
        l.on_hover_text(RichText::new(key).font(mono(11.0)));
    }
    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
        ui.set_min_width(VALUE_W);
        ui.label(RichText::new(value).font(sans(12.0)).color(t.ink));
    });
    match prov {
        Some(b) => badge(ui, t, b),
        None => {
            ui.label("");
        }
    }
    ui.end_row();
}

/// The sheet's value column.
const VALUE_W: f32 = 120.0;
/// The browser's rows.
const ROW_H: f32 = 22.0;
const INDENT: f32 = 16.0;
/// Past this depth the tree steps in less, so a deep chain's names keep their room.
const DEEP: usize = 6;
const DEEP_INDENT: f32 = 8.0;

/// How far in the tree steps from depth `d` to the next.
fn step(d: usize) -> f32 {
    if d < DEEP { INDENT } else { DEEP_INDENT }
}

/// Where depth `d`'s rows start, from the tree's left edge.
fn indent(d: usize) -> f32 {
    (0..d).map(step).sum()
}

/// One of the browser's rows.
struct TreeRow {
    depth: usize,
    sel: Sel,
    name: String,
    icon: &'static str,
    /// At the right edge: a link's mass, a joint's type.
    right: String,
    badge: Option<&'static str>,
    /// Whether a sibling follows it (its tree line goes on down).
    more: bool,
}

impl Shell {
    /// The environment's browser: the robot's links and joints as a tree from the root, with tree
    /// lines, an icon per kind and each link's mass at the right.
    pub(in crate::shell) fn urdf_browser(&mut self, ui: &mut Ui, r: egui::Rect) -> bool {
        let Some(mut p) = self.urdf.take() else {
            return false;
        };
        let t = self.theme;
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(r));
        let width = r.width();
        let (head, _) = child.allocate_exact_size(vec2(width, ROW_H + 6.0), Sense::hover());
        icons::draw(
            child.painter(),
            pos2(head.left() + 10.0, head.top() + 6.0),
            16.0,
            "urdf",
            1.5,
            t.ink,
        );
        let title = if p.name.is_empty() {
            "URDF".to_string()
        } else {
            p.name.clone()
        };
        child.painter().text(
            pos2(head.left() + 32.0, head.center().y),
            Align2::LEFT_CENTER,
            title,
            medium(13.0),
            t.ink,
        );
        if let Some(v) = &p.view {
            let moving = v.joints.iter().filter(|j| j.position.len() == 1).count();
            child.painter().text(
                pos2(head.right() - 10.0, head.center().y),
                Align2::RIGHT_CENTER,
                format!(
                    "{} links · {moving} moving",
                    v.links.iter().filter(|l| !l.dummy).count()
                ),
                sans(11.0),
                t.ink2,
            );
        }
        match p.view.clone() {
            Some(view) => {
                let rows = tree_rows(&view);
                egui::ScrollArea::vertical()
                    .id_salt("urdf-side")
                    .auto_shrink([false, false])
                    .show(&mut child, |ui| {
                        // the tree lines still open at each depth
                        let mut open: Vec<bool> = vec![];
                        for row in &rows {
                            // open[d]: rows at depth d still to come, their line in column d - 1
                            open.truncate(row.depth);
                            open.resize(row.depth, false);
                            let (rr, resp) = ui.allocate_exact_size(vec2(width, ROW_H), Sense::click());
                            let on = p.sel.as_ref() == Some(&row.sel);
                            let pt = ui.painter();
                            if on {
                                pt.rect_filled(rr, 0.0, t.selection);
                            } else if resp.hovered() {
                                pt.rect_filled(rr, 0.0, t.hover);
                            }
                            let x0 = rr.left() + 12.0;
                            let line = Stroke::new(1.0, t.line);
                            for (d, &o) in open.iter().enumerate().skip(1) {
                                if o {
                                    let x = x0 + indent(d - 1) + 4.0;
                                    pt.vline(x, rr.y_range(), line);
                                }
                            }
                            if row.depth > 0 {
                                let x = x0 + indent(row.depth - 1) + 4.0;
                                let bottom = if row.more { rr.bottom() } else { rr.center().y };
                                pt.vline(x, rr.top()..=bottom, line);
                                pt.hline(x..=x + step(row.depth - 1) - 6.0, rr.center().y, line);
                            }
                            let ix = x0 + indent(row.depth);
                            icons::draw(pt, pos2(ix, rr.top() + 3.0), 16.0, row.icon, 1.3, t.ink);
                            // the name whole first: the kind or mass, then the badge, give way to it
                            // (on hover then), never drawn over it (docs/ux/STANDARD.md §5)
                            let name_x = ix + 22.0;
                            let name_w = pt.layout_no_wrap(row.name.clone(), sans(12.0), t.ink).size().x;
                            let rg = (!row.right.is_empty())
                                .then(|| pt.layout_no_wrap(row.right.clone(), sans(11.0), t.ink2));
                            let bg = row
                                .badge
                                .map(|b| pt.layout_no_wrap(b.to_string(), sans(10.0), t.ink2));
                            let right_w = rg.as_ref().map_or(0.0, |g| g.size().x + 8.0);
                            let badge_w = bg.as_ref().map_or(0.0, |g| g.size().x + 16.0);
                            let end = rr.right() - 10.0;
                            let fits = |w: f32| name_x + name_w + 8.0 + w <= end;
                            let (show_right, show_badge) = if fits(right_w + badge_w) {
                                (true, true)
                            } else if fits(badge_w) {
                                (false, true)
                            } else {
                                (false, false)
                            };
                            let mut hidden: Vec<String> = vec![];
                            let mut right_x = end;
                            match rg {
                                Some(g) if show_right => {
                                    pt.galley(
                                        pos2(right_x - g.size().x, rr.center().y - g.size().y / 2.0),
                                        g.clone(),
                                        t.ink2,
                                    );
                                    right_x -= g.size().x + 8.0;
                                }
                                Some(_) => hidden.push(row.right.clone()),
                                None => {}
                            }
                            match (bg, row.badge) {
                                (Some(g), _) if show_badge => {
                                    let pill = egui::Rect::from_min_size(
                                        pos2(right_x - g.size().x - 10.0, rr.center().y - 8.0),
                                        vec2(g.size().x + 10.0, 16.0),
                                    );
                                    pt.rect_filled(pill, 8.0, t.ink2.gamma_multiply(0.14));
                                    pt.galley(
                                        pos2(pill.left() + 5.0, pill.center().y - g.size().y / 2.0),
                                        g,
                                        t.ink2,
                                    );
                                    right_x = pill.left() - 6.0;
                                }
                                (Some(_), Some(b)) => hidden.push(b.to_string()),
                                _ => {}
                            }
                            let room = (right_x - name_x).max(0.0);
                            let job = egui::text::LayoutJob {
                                wrap: egui::text::TextWrapping::truncate_at_width(room),
                                ..egui::text::LayoutJob::simple_singleline(
                                    row.name.clone(),
                                    sans(12.0),
                                    t.ink,
                                )
                            };
                            let g = ui.fonts_mut(|f| f.layout_job(job));
                            let cut = g.elided;
                            ui.painter()
                                .galley(pos2(name_x, rr.center().y - g.size().y / 2.0), g, t.ink);
                            let resp = if cut || !hidden.is_empty() {
                                let mut tip = row.name.clone();
                                for h in &hidden {
                                    tip.push_str(" · ");
                                    tip.push_str(h);
                                }
                                resp.on_hover_text(tip)
                            } else {
                                resp
                            };
                            if resp.clicked() {
                                p.sel = if on { None } else { Some(row.sel.clone()) };
                            }
                            self.places.push((
                                match &row.sel {
                                    Sel::Link(n) => format!("urdf:link:{n}"),
                                    Sel::Joint(n) => format!("urdf:joint:{n}"),
                                },
                                rr,
                            ));
                            open.push(row.more);
                        }
                    });
            }
            None => {
                child.add_space(8.0);
                child.horizontal(|ui| {
                    ui.add_space(12.0);
                    ui.spinner();
                    ui.label(RichText::new("Building the URDF…").font(sans(12.0)).color(t.ink2));
                });
            }
        }
        p.side_drawn = true;
        self.urdf = Some(p);
        true
    }

    /// The environment's property sheet, docked at the right edge, full height, scrolling: the
    /// robot and its link, the selected link's or joint's sheet, the drive, the checks.
    pub(in crate::shell) fn urdf_properties(&mut self, ui: &mut Ui, r: egui::Rect) {
        let Some(mut p) = self.urdf.take() else { return };
        let t = self.theme;
        let inch = self.units == "in";
        let pt = ui.painter().clone();
        pt.rect_filled(r, 0.0, t.surface);
        pt.vline(r.left(), r.y_range(), Stroke::new(1.0, t.line));
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(r.shrink2(vec2(12.0, 8.0))));
        child.set_clip_rect(r);
        egui::ScrollArea::vertical()
            .id_salt("urdf-dock")
            .auto_shrink([false, false])
            .show(&mut child, |ui| {
                ui.spacing_mut().item_spacing.y = 4.0;
                // the robot: its name, what it is linked to
                let title = if p.name.is_empty() {
                    "URDF".to_string()
                } else {
                    p.name.clone()
                };
                ui.label(RichText::new(title).font(medium(15.0)).color(t.ink));
                Self::urdf_setup_row(ui, &t, &mut p);
                let doc = std::path::Path::new(&p.file)
                    .file_name()
                    .map_or_else(|| p.file.clone(), |n| n.to_string_lossy().into_owned());
                match &p.source {
                    Some(s) => ui.label(
                        RichText::new(format!("Linked to {s} · {doc}"))
                            .font(sans(11.0))
                            .color(t.ink2),
                    ),
                    None => ui.label(
                        RichText::new(format!("Unlinked · {doc}"))
                            .font(sans(11.0))
                            .color(t.ink2),
                    ),
                };
                Self::urdf_problems(ui, &t, &mut p);
                match p.view.clone() {
                    None => {
                        ui.add_space(8.0);
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.label(RichText::new("Building the URDF…").font(sans(12.0)).color(t.ink2));
                        });
                    }
                    Some(view) => {
                        Self::urdf_export_refused(ui, &t, &mut p);
                        Self::urdf_reach(ui, &t, &mut p, &view, inch);
                        Self::urdf_detail(ui, &t, &mut p, &view, inch);
                        Self::urdf_sliders(ui, &t, &mut p, &view, inch);
                        if !p.warnings.is_empty() || !p.notes.is_empty() {
                            section(ui, &t, "Checks");
                            for w in &p.warnings {
                                ui.label(RichText::new(w).font(sans(11.0)).color(t.warn));
                            }
                            // its fix (STANDARD §7): the first such joint's sheet, its Actuation
                            let unset = p
                                .warnings
                                .iter()
                                .any(|w| w.starts_with("Effort and velocity aren't set"));
                            if let Some(j) = unset.then(|| unset_actuation(&view)).flatten() {
                                let b = ui
                                    .button("Set limits…")
                                    .on_hover_text(format!("{j}'s sheet: its effort and velocity"));
                                p.hits.push(("urdf:set-limits".into(), b.rect));
                                if b.clicked() {
                                    p.sel = Some(Sel::Joint(j));
                                }
                            }
                            for n in &p.notes {
                                ui.label(RichText::new(n).font(sans(11.0)).color(t.ink2));
                            }
                        }
                    }
                }
            });
        self.places.push(("urdf:sheet".into(), r));
        self.places.append(&mut p.hits);
        p.side_drawn = false;
        self.urdf = Some(p);
    }

    /// The URDF environment is up (the framework's active one): its tab, browser and sheet.
    pub fn urdf_on(&self) -> bool {
        self.env == Some(crate::shell::env::EnvId::Urdf) && self.urdf.as_ref().is_some_and(|p| p.open)
    }

    /// Its properties panel's width (the Environment trait's `properties_width`): docked right
    /// while the environment is up.
    pub fn urdf_properties_width(&self) -> Option<f32> {
        self.urdf_on().then_some(super::PROPS_W)
    }

    /// Its line in the status bar (the trait's `status`): what you are in, and the robot.
    pub fn urdf_status(&self) -> Option<String> {
        let p = self.urdf.as_ref().filter(|p| p.open)?;
        let name = if p.name.is_empty() {
            "urdf"
        } else {
            p.name.as_str()
        };
        let what = match &p.view {
            Some(v) => {
                let links = v.links.iter().filter(|l| !l.dummy).count();
                let moving = v.joints.iter().filter(|j| j.position.len() == 1).count();
                format!("{links} links, {moving} moving joints")
            }
            None => "building".into(),
        };
        let state = if !p.conflicts.is_empty() {
            format!(" · {} changed in the assembly", p.conflicts.len())
        } else if p.error.is_some() {
            " · not exportable: see the sheet".into()
        } else {
            String::new()
        };
        let src = p
            .source
            .as_ref()
            .map_or_else(|| " · unlinked".to_string(), |s| format!(" · linked to {s}"));
        let unsaved = if p.pending.is_some() {
            " · not saved yet"
        } else {
            ""
        };
        Some(format!(
            "URDF · {name} · {what}{src}{state}{unsaved} · Finish URDF returns to the assembly"
        ))
    }

    /// What it draws over the view (the Environment trait's `draw`): the joints' names at their
    /// axis arrows' tips. It takes none of the view's pointer.
    pub(in crate::shell) fn urdf_draw(&mut self, ui: &mut Ui, view: egui::Rect) -> bool {
        let Some(p) = &self.urdf else { return false };
        if !p.open || p.labels.is_empty() {
            return false;
        }
        let t = self.theme;
        let v = view;
        let pt = ui.painter().with_clip_rect(v);
        for (name, at, chosen) in &p.labels {
            let a = v.min + vec2(at[0], at[1]);
            let ink = if *chosen { t.accent } else { t.ink };
            let g = pt.layout_no_wrap(name.clone(), sans(11.0), ink);
            let r = egui::Rect::from_min_size(a + vec2(6.0, -g.size().y - 6.0), g.size() + vec2(8.0, 4.0));
            pt.rect_filled(r, 3.0, t.surface.gamma_multiply(0.85));
            pt.galley(r.min + vec2(4.0, 2.0), g, ink);
        }
        false
    }

    /// Which of the assembly's setups this is (a picker when it has more than one, the default
    /// first), and one not yet written said so.
    fn urdf_setup_row(ui: &mut Ui, t: &Theme, p: &mut UrdfPanel) {
        let base = |f: &str| {
            std::path::Path::new(f)
                .file_name()
                .map_or_else(|| f.to_string(), |n| n.to_string_lossy().into_owned())
        };
        let cur = base(&p.file);
        if p.setups.len() > 1 {
            let default = p.source.as_deref().map(forge_lang::urdf::default_setup);
            let label = |f: &str| {
                let n = base(f);
                if default.as_deref() == Some(n.as_str()) {
                    format!("{n} (default)")
                } else {
                    n
                }
            };
            ui.horizontal(|ui| {
                ui.label(RichText::new("Setup").font(sans(11.0)).color(t.ink2));
                let r = egui::ComboBox::from_id_salt("urdf-setup")
                    .selected_text(label(&p.file))
                    .width(ui.available_width() - 8.0)
                    .show_ui(ui, |ui| {
                        for f in p.setups.clone() {
                            if ui.selectable_label(f == p.file, label(&f)).clicked() && f != p.file {
                                p.out.push(UrdfAct::Pick(f.clone()));
                            }
                        }
                    });
                r.response
                    .on_hover_text("this assembly's URDF setups: the default first");
            });
        }
        if p.pending.is_some() {
            ui.label(
                RichText::new(format!("New setup: {cur} is written on the first change or Save"))
                    .font(sans(11.0))
                    .color(t.ink2),
            );
        }
    }

    /// The export's refusal, inline: conflicts as sentences each with its two answers, any other
    /// refusal in its words with its fixes.
    /// The last SDF or MJCF export's refusal: what, why, and the export words that get past it.
    fn urdf_export_refused(ui: &mut Ui, t: &Theme, p: &mut UrdfPanel) {
        let Some((fmt, kind, words, fixes)) = p.export_refused.clone() else {
            return;
        };
        section(ui, t, &format!("{fmt} not exported"));
        egui::Frame::new()
            .fill(t.error.gamma_multiply(0.10))
            .corner_radius(4.0)
            .inner_margin(8.0)
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                let hover = if fixes.is_empty() {
                    kind.clone()
                } else {
                    format!("{kind} · on the command line: {}", fixes.join(" | "))
                };
                ui.add(egui::Label::new(RichText::new(&words).font(sans(12.0)).color(t.ink)).wrap())
                    .on_hover_text(hover);
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    let format = if fmt == "SDF" {
                        forge_urdf::sim::Format::Sdf
                    } else {
                        forge_urdf::sim::Format::Mjcf
                    };
                    if kind == "MissingLimits" {
                        if let Some(v) = &p.view
                            && let Some(j) = unset_actuation(v)
                        {
                            let b = ui
                                .button("Set limits…")
                                .on_hover_text(format!("{j}'s sheet: its effort and velocity"));
                            p.hits.push(("urdf:export-set-limits".into(), b.rect));
                            if b.clicked() {
                                p.sel = Some(Sel::Joint(j));
                            }
                        }
                        let b = ui.button("Export with placeholders").on_hover_text(
                            "write 0 for the unknown effort and velocity, each marked a placeholder (a planner reads 0 as can't move)",
                        );
                        p.hits.push(("urdf:export-placeholders".into(), b.rect));
                        if b.clicked() {
                            p.out.push(UrdfAct::ExportSimPlaceholders(format));
                        }
                    }
                    if kind == "Unsupported" {
                        let b = ui.button("Export MJCF instead").on_hover_text("MuJoCo has planar and free joints");
                        p.hits.push(("urdf:export-mjcf-instead".into(), b.rect));
                        if b.clicked() {
                            p.out.push(UrdfAct::ExportSim(forge_urdf::sim::Format::Mjcf));
                        }
                    }
                    let b = ui.small_button("Dismiss");
                    p.hits.push(("urdf:export-dismiss".into(), b.rect));
                    if b.clicked() {
                        p.export_refused = None;
                    }
                });
            });
    }

    /// Move Tool (inverse kinematics): the link, its target typed (or dragged in the view), and
    /// the answer: reached, or why not, with how near and how well conditioned.
    fn urdf_reach(ui: &mut Ui, t: &Theme, p: &mut UrdfPanel, view: &UrdfView, inch: bool) {
        let Some(mut r) = p.reach.clone() else { return };
        section(ui, t, "Move Tool");
        ui.label(
            RichText::new("Drag in the view to move the tool point; the joints follow within their limits.")
                .font(sans(11.0))
                .color(t.ink2),
        );
        let mut solve = false;
        ui.horizontal(|ui| {
            ui.add_sized(
                vec2(40.0, 18.0),
                egui::Label::new(RichText::new("Link").font(sans(12.0)).color(t.ink)),
            );
            egui::ComboBox::from_id_salt("urdf-reach-link")
                .selected_text(&r.link)
                .show_ui(ui, |ui| {
                    for l in view.links.iter().filter(|l| l.name != view.root) {
                        if ui
                            .selectable_value(&mut r.link, l.name.clone(), &l.name)
                            .changed()
                        {
                            // the new link's target: where it is
                            r.target = [f64::NAN; 3];
                            r.result = None;
                            solve = true;
                        }
                    }
                });
        });
        let unit = if inch { "in" } else { "mm" };
        let k = if inch { 25.4 } else { 1.0 };
        for (i, axis) in ["X", "Y", "Z"].iter().enumerate() {
            ui.horizontal(|ui| {
                ui.add_sized(
                    vec2(40.0, 18.0),
                    egui::Label::new(RichText::new(*axis).font(sans(12.0)).color(t.ink)),
                );
                let mut v = r.target[i] / k;
                let d = ui.add(egui::DragValue::new(&mut v).speed(0.5).suffix(format!(" {unit}")));
                p.hits
                    .push((format!("urdf:reach:{}", axis.to_lowercase()), d.rect));
                if d.changed() {
                    r.target[i] = v * k;
                    solve = true;
                }
            });
        }
        let mut pose = r.rpy.is_some();
        if ui
            .checkbox(&mut pose, "Orientation too")
            .on_hover_text("hold the link's turn as well (roll, pitch, yaw, degrees): a full pose")
            .changed()
        {
            r.rpy = pose.then_some([0.0; 3]);
            solve = true;
        }
        if let Some(rpy) = &mut r.rpy {
            for (i, axis) in ["Roll", "Pitch", "Yaw"].iter().enumerate() {
                ui.horizontal(|ui| {
                    ui.add_sized(
                        vec2(40.0, 18.0),
                        egui::Label::new(RichText::new(*axis).font(sans(12.0)).color(t.ink)),
                    );
                    if ui
                        .add(egui::DragValue::new(&mut rpy[i]).speed(0.5).suffix("°"))
                        .changed()
                    {
                        solve = true;
                    }
                });
            }
        }
        let b = ui
            .button("Solve")
            .on_hover_text("the joint values for this target, from where they are");
        p.hits.push(("urdf:reach:solve".into(), b.rect));
        solve |= b.clicked();
        if let Some(o) = &r.result {
            match &o.reason {
                None => {
                    ui.label(RichText::new("Reached").font(medium(13.0)).color(t.success));
                }
                Some((code, sentence)) => {
                    ui.add(
                        egui::Label::new(RichText::new(sentence).font(medium(12.5)).color(t.error)).wrap(),
                    )
                    .on_hover_text(code.as_str());
                }
            }
            let off = if inch {
                format!("{:.4} in", o.pos_err / 25.4)
            } else {
                format!("{:.3} mm", o.pos_err)
            };
            let mut line = format!("Off by {off}");
            if r.rpy.is_some() {
                line.push_str(&format!(", {:.3}°", o.rot_err_deg));
            }
            ui.label(RichText::new(line).font(sans(11.0)).color(t.ink2));
            let cond = if o.conditioning < 0.01 {
                "near a singularity"
            } else if o.conditioning < 0.1 {
                "poorly conditioned"
            } else {
                "well conditioned"
            };
            ui.label(
                RichText::new(format!("{} (conditioning {:.3})", cap(cond), o.conditioning))
                    .font(sans(11.0))
                    .color(t.ink2),
            )
            .on_hover_text("the Jacobian's smallest over largest singular value: 0 at a singularity");
            if o.redundancy > 0 {
                ui.label(
                    RichText::new(format!(
                        "{} spare freedom{}: used to keep the joints mid-range",
                        o.redundancy,
                        if o.redundancy == 1 { "" } else { "s" }
                    ))
                    .font(sans(11.0))
                    .color(t.ink2),
                );
            }
            if !o.at_limits.is_empty() {
                ui.label(
                    RichText::new(format!("At a limit: {}", o.at_limits.join(", ")))
                        .font(sans(11.0))
                        .color(t.warn),
                );
            }
        }
        if solve {
            p.out.push(UrdfAct::Solve);
            p.reach_frame = true;
        }
        p.reach = Some(r);
    }

    fn urdf_problems(ui: &mut Ui, t: &Theme, p: &mut UrdfPanel) {
        let src = p.source.clone().unwrap_or_else(|| "the source".into());
        if !p.conflicts.is_empty() {
            section(ui, t, "Changed in the assembly");
            for c in p.conflicts.clone() {
                let name = c
                    .what
                    .split_once('(')
                    .map_or(c.what.as_str(), |(_, x)| x.trim_end_matches(')'));
                let sentence = format!(
                    "{} {} changed in {src} from {} to {}. The URDF setup overrides it with {}.",
                    cap(name),
                    c.field,
                    pretty(&c.was),
                    pretty(&c.now),
                    pretty(&c.set)
                );
                egui::Frame::new()
                    .fill(t.warn.gamma_multiply(0.12))
                    .corner_radius(4.0)
                    .inner_margin(8.0)
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.label(RichText::new(sentence).font(sans(12.0)).color(t.ink))
                            .on_hover_text(format!(
                                "line {} of the URDF setup: {} {}",
                                c.line, c.what, c.field
                            ));
                        ui.horizontal(|ui| {
                            if ui
                                .button("Keep override")
                                .on_hover_text(format!(
                                    "keep {} over the assembly's new {}",
                                    pretty(&c.set),
                                    pretty(&c.now)
                                ))
                                .clicked()
                            {
                                p.out.push(UrdfAct::Edit(Edit::Set {
                                    line: Some(c.line),
                                    call: String::new(),
                                    target: String::new(),
                                    field: format!("{}_was", c.field),
                                    text: c.now.clone(),
                                    was: None,
                                }));
                            }
                            if ui
                                .button("Use source")
                                .on_hover_text(format!("drop the override: {} from {src}", pretty(&c.now)))
                                .clicked()
                            {
                                p.out.push(UrdfAct::Edit(Edit::Reset {
                                    line: c.line,
                                    field: c.field.clone(),
                                }));
                            }
                        });
                    });
            }
        } else if let Some((kind, text, fixes)) = p.error.clone() {
            ui.add_space(6.0);
            egui::Frame::new()
                .fill(t.error.gamma_multiply(0.12))
                .corner_radius(4.0)
                .inner_margin(8.0)
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(RichText::new(text).font(sans(12.0)).color(t.ink))
                        .on_hover_text(RichText::new(kind).font(mono(11.0)));
                    for f in fixes {
                        ui.label(RichText::new(format!("Fix: {f}")).font(sans(11.0)).color(t.ink2));
                    }
                });
        }
    }

    /// The drive: a slider per moving joint (a mimic follows its leader), in degrees or the
    /// user's length unit.
    fn urdf_sliders(ui: &mut Ui, t: &Theme, p: &mut UrdfPanel, view: &UrdfView, inch: bool) {
        let moving: Vec<&ViewJoint> = view.joints.iter().filter(|j| j.position.len() == 1).collect();
        if moving.is_empty() {
            return;
        }
        section(ui, t, "Drive");
        egui::Grid::new("urdf-drive")
            .num_columns(2)
            .spacing(vec2(8.0, 4.0))
            .show(ui, |ui| {
                for j in moving {
                    let angular = j.kind != "prismatic";
                    let (lo, hi) = j.limit.unwrap_or(if angular {
                        (-std::f64::consts::PI, std::f64::consts::PI)
                    } else {
                        (-0.1, 0.1)
                    });
                    let k = if angular {
                        180.0 / std::f64::consts::PI
                    } else if inch {
                        1.0 / 0.0254
                    } else {
                        1000.0
                    };
                    let label = if j.mimic.is_some() {
                        format!("{} (mimic)", j.name)
                    } else {
                        j.name.clone()
                    };
                    let l = ui.label(RichText::new(label).font(sans(12.0)).color(t.ink));
                    if let Some((leader, m, off)) = &j.mimic {
                        l.on_hover_text(format!("follows {leader} × {} + {}", num(*m, 4), num(*off, 4)));
                    }
                    let mut shown = p.value(j) * k;
                    let s = egui::Slider::new(&mut shown, lo * k..=hi * k)
                        .suffix(match (angular, inch) {
                            (true, _) => "°",
                            (false, true) => " in",
                            _ => " mm",
                        })
                        .fixed_decimals(1)
                        // a negative value with the minus sign, as ux::show writes one
                        .custom_formatter(|v, _| format!("{v:.1}").replace('-', "\u{2212}"))
                        .custom_parser(|t| t.trim().replace('\u{2212}', "-").parse().ok());
                    let r = ui.add_enabled(j.mimic.is_none(), s);
                    // (a slider says changed when it only shows the value again, rounded to its
                    // decimals: moved only when the person moved it, so a value Move Tool or
                    // the assembly set is never snapped to the slider's 0.1)
                    let was = p.value(j);
                    let touched = r.dragged() || r.has_focus() || r.clicked();
                    if r.changed() && touched && (shown / k - was).abs() > 1e-12 * (1.0 + was.abs()) {
                        p.set(&j.name, shown / k);
                    }
                    ui.end_row();
                }
            });
    }

    /// The selected joint's or link's sheet: titled sections, every value with its unit and where
    /// it came from.
    fn urdf_detail(ui: &mut Ui, t: &Theme, p: &mut UrdfPanel, view: &UrdfView, inch: bool) {
        match p.sel.clone() {
            Some(Sel::Joint(n)) => {
                if let Some(j) = view.joints.iter().find(|j| j.name == n).cloned() {
                    Self::joint_sheet(ui, t, p, view, &j, inch);
                }
            }
            Some(Sel::Link(n)) => {
                if let Some(l) = view.links.iter().find(|l| l.name == n).cloned() {
                    Self::link_sheet(ui, t, p, view, &l, inch);
                }
            }
            None => {
                ui.add_space(10.0);
                ui.label(
                    RichText::new("Select a link or a joint in the browser for its properties.")
                        .font(sans(12.0))
                        .color(t.ink2),
                );
            }
        }
    }

    fn joint_sheet(ui: &mut Ui, t: &Theme, p: &mut UrdfPanel, _view: &UrdfView, j: &ViewJoint, inch: bool) {
        let linked = Prov::Linked(p.source.clone().unwrap_or_else(|| "the source".into()));
        let what = format!("joint({})", j.name);
        let line = p.line_of(&what);
        let key = |f: &str| match line {
            Some(l) => format!("{what}.{f} · line {l}"),
            None => format!("{what}.{f}"),
        };
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            icons::draw(
                ui.painter(),
                ui.cursor().min + vec2(0.0, 1.0),
                18.0,
                kind_icon(j.kind),
                1.4,
                t.ink,
            );
            ui.add_space(24.0);
            ui.label(RichText::new(&j.name).font(medium(14.0)).color(t.ink));
            ui.add_space(6.0);
            ui.label(
                RichText::new(format!("{} joint", kind_name(j.kind)))
                    .font(sans(12.0))
                    .color(t.ink2),
            );
        });
        let angular = j.kind != "prismatic";
        section(ui, t, "Joint");
        egui::Grid::new("urdf-joint")
            .num_columns(3)
            .spacing(vec2(10.0, 4.0))
            .show(ui, |ui| {
                row(ui, t, "Type", &key("type"), kind_name(j.kind), Some(&linked));
                row(ui, t, "Parent link", "parent", &j.parent, None);
                row(ui, t, "Child link", "child", &j.child, None);
                if !j.of.is_empty() && j.of != j.name {
                    row(ui, t, "Source joint", "of", &j.of, None);
                }
                if let Some((l, m, off)) = &j.mimic {
                    row(
                        ui,
                        t,
                        "Follows",
                        "mimic",
                        &format!("{l} × {} + {}", num(*m, 4), num(*off, 4)),
                        Some(&linked),
                    );
                }
            });
        section(ui, t, "Placement");
        egui::Grid::new("urdf-joint-at")
            .num_columns(3)
            .spacing(vec2(10.0, 4.0))
            .show(ui, |ui| {
                let o = j.origin.origin;
                for (a, v) in [("X", o.x), ("Y", o.y), ("Z", o.z)] {
                    row(
                        ui,
                        t,
                        &format!("Origin {a}"),
                        "origin xyz (in the parent link)",
                        &len(v, inch),
                        None,
                    );
                }
                if let Some(a) = j.axis {
                    row(ui, t, "Axis", "axis (in the joint's frame)", &axis_text(a), None);
                }
            });
        // limits: shown in degrees or the user's unit, sent in the document's
        if matches!(j.kind, "revolute" | "prismatic" | "continuous") {
            let k = if angular {
                180.0 / std::f64::consts::PI
            } else if inch {
                1.0 / 0.0254
            } else {
                1000.0
            };
            let to_doc = |x: f64| {
                if angular {
                    format!("{}deg", (x * 1e6).round() / 1e6)
                } else {
                    // the document's lengths are mm
                    let mm = if inch { x * 25.4 } else { x };
                    format!("{}", (mm * 1e6).round() / 1e6)
                }
            };
            let txt = |lo: f64, hi: f64| format!("({}, {})", to_doc(lo), to_doc(hi));
            let unit = if angular {
                "°"
            } else if inch {
                " in"
            } else {
                " mm"
            };
            let (lo0, hi0) = j.limit.map_or((-180.0, 180.0), |(a, b)| (a * k, b * k));
            // a limit as shown: an angle by the shared units, a length in the unit it is in
            let lim = |x: f64| {
                if angular {
                    ux::show(x, ux::Qty::Angle, sys(inch))
                } else {
                    format!("{}{unit}", num(x, 3))
                }
            };
            let over = p.overridden(&what, "limit").map(str::to_string);
            let prov = match &over {
                Some(w) if w.is_empty() => Prov::Yours(None),
                Some(w) => Prov::Yours(Some(w.clone())),
                None if j.limit.is_some() => linked.clone(),
                None => Prov::Unknown,
            };
            section(ui, t, "Limits");
            let lo_key = format!("{}.lo", j.name);
            let hi_key = format!("{}.hi", j.name);
            // the range in one row; Override (Edit, once the robot's) opens its two fields
            let editing = p.draft.contains_key(&lo_key) || p.draft.contains_key(&hi_key);
            egui::Grid::new("urdf-joint-lim")
                .num_columns(3)
                .spacing(vec2(10.0, 4.0))
                .show(ui, |ui| match j.limit {
                    Some(_) => row(
                        ui,
                        t,
                        "Range",
                        &key("limit"),
                        &format!("{} … {}", lim(lo0), lim(hi0)),
                        Some(&prov),
                    ),
                    None => row(ui, t, "Range", &key("limit"), "none (turns freely)", Some(&prov)),
                });
            if editing {
                let mut lo = *p.draft.get(&lo_key).unwrap_or(&lo0);
                let mut hi = *p.draft.get(&hi_key).unwrap_or(&hi0);
                ui.horizontal(|ui| {
                    if ui
                        .add(egui::DragValue::new(&mut lo).speed(0.5).suffix(unit))
                        .changed()
                    {
                        p.draft.insert(lo_key.clone(), lo);
                    }
                    ui.label(RichText::new("…").font(sans(12.0)).color(t.ink2));
                    if ui
                        .add(egui::DragValue::new(&mut hi).speed(0.5).suffix(unit))
                        .changed()
                    {
                        p.draft.insert(hi_key.clone(), hi);
                    }
                    let apply = ui
                        .add_enabled(lo <= hi, egui::Button::new("Apply"))
                        .on_hover_text("this setup's own limits; the assembly keeps its")
                        .on_disabled_hover_text("lower above upper");
                    p.hits.push(("urdf:limit:apply".into(), apply.rect));
                    if apply.clicked() {
                        let was = j.limit.map(|_| txt(lo0, hi0));
                        p.set_joint(j, "limit", txt(lo, hi), was);
                        p.draft.remove(&lo_key);
                        p.draft.remove(&hi_key);
                    }
                    if ui.button("Cancel").clicked() {
                        p.draft.remove(&lo_key);
                        p.draft.remove(&hi_key);
                    }
                });
            } else {
                let b = ui
                    .button(if over.is_some() { "Edit…" } else { "Override…" })
                    .on_hover_text("this setup's own limits; the assembly keeps its");
                p.hits.push(("urdf:limit:override".into(), b.rect));
                if b.clicked() {
                    p.draft.insert(lo_key.clone(), lo0);
                    p.draft.insert(hi_key.clone(), hi0);
                }
            }
            if over.is_some()
                && let Some(l) = line
            {
                ui.horizontal(|ui| {
                    if ui
                        .button("Use source")
                        .on_hover_text("drop this setup's limits")
                        .clicked()
                    {
                        p.out.push(UrdfAct::Edit(Edit::Reset {
                            line: l,
                            field: "limit".into(),
                        }));
                    }
                    // a single-freedom joint's `limit:` (a chain's freedoms have their own words)
                    if p.source.is_some()
                        && j.of == j.name
                        && ui
                            .button("Apply to assembly")
                            .on_hover_text(
                                "write these limits in the source assembly, and drop this setup's override",
                            )
                            .clicked()
                    {
                        p.out.push(UrdfAct::Assembly {
                            joint: j.of.clone(),
                            arg: "limit".into(),
                            text: txt(lo0, hi0),
                            then: Edit::Reset {
                                line: l,
                                field: "limit".into(),
                            },
                        });
                    }
                });
            }
        }
        // what URDF adds: actuation and dynamics, the robot's own
        if j.position.len() == 1 {
            section(ui, t, "Actuation");
            let (eu, vu, du, fu) = if angular {
                ("N·m", "rad/s", "N·m·s/rad", "N·m")
            } else {
                ("N", "m/s", "N·s/m", "N")
            };
            egui::Grid::new("urdf-act")
                .num_columns(3)
                .spacing(vec2(10.0, 4.0))
                .show(ui, |ui| {
                    for (field, label, unit) in [
                        ("effort", "Effort", eu),
                        ("velocity", "Velocity", vu),
                        ("damping", "Damping", du),
                        ("friction", "Friction", fu),
                    ] {
                        let own = p.overrides.iter().any(|o| o.1 == what && o.2 == field);
                        let written = match field {
                            "effort" => j.effort,
                            "velocity" => j.velocity,
                            "damping" => j.dynamics.map(|d| d.0),
                            _ => j.dynamics.map(|d| d.1),
                        };
                        let prov = match (own, written) {
                            (true, _) => Prov::Yours(None),
                            (false, Some(_)) => Prov::Yours(None),
                            (false, None) => Prov::Unknown,
                        };
                        let k = format!("{what}.{field}");
                        let l = ui.label(RichText::new(label).font(sans(12.0)).color(t.ink2));
                        l.on_hover_text(
                            RichText::new(if own {
                                k.clone()
                            } else {
                                format!("{k} · actuation(..)")
                            })
                            .font(mono(11.0)),
                        );
                        let dk = format!("{}.{field}", j.name);
                        let dirty = p.draft.contains_key(&dk);
                        let mut v = *p.draft.get(&dk).unwrap_or(&written.unwrap_or(0.0));
                        // value column, then the badge, as every row has them: an unknown shows
                        // no number but a muted `unknown` and Set… (the field once asked for)
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.set_min_width(VALUE_W);
                            if written.is_some() || dirty {
                                if ui
                                    .add(
                                        egui::DragValue::new(&mut v)
                                            .speed(0.1)
                                            .range(0.0..=f64::MAX)
                                            .suffix(format!(" {unit}")),
                                    )
                                    .changed()
                                {
                                    p.draft.insert(dk.clone(), v);
                                }
                            } else {
                                if ui
                                    .small_button("Set…")
                                    .on_hover_text("give this setup's own value")
                                    .clicked()
                                {
                                    p.draft.insert(dk.clone(), 0.0);
                                }
                                ui.add_space(4.0);
                                ui.label(
                                    RichText::new("unknown ·")
                                        .font(sans(12.0))
                                        .italics()
                                        .color(t.ink2),
                                );
                            }
                        });
                        ui.horizontal(|ui| {
                            // an unknown says so once, in the value's own column (STANDARD §6)
                            if written.is_some() || dirty {
                                badge(ui, t, &prov);
                            }
                            if dirty {
                                if ui
                                    .small_button("Set")
                                    .on_hover_text("this setup's own value")
                                    .clicked()
                                {
                                    p.set_joint(j, field, format!("{v}"), None);
                                    p.draft.remove(&dk);
                                }
                                if ui.small_button("Cancel").clicked() {
                                    p.draft.remove(&dk);
                                }
                            } else if own
                                && let Some(l) = line
                                && ui
                                    .small_button("Clear")
                                    .on_hover_text("drop the joint's own value")
                                    .clicked()
                            {
                                p.out.push(UrdfAct::Edit(Edit::Reset {
                                    line: l,
                                    field: field.into(),
                                }));
                            }
                        });
                        ui.end_row();
                    }
                });
        }
        // fixed at its value now: a freeze, the robot's own (merging across it needs one)
        if let Ok(e) = p.tree_edit(TreeOp::Freeze) {
            ui.add_space(6.0);
            if ui
                .button(TreeOp::Freeze.label())
                .on_hover_text(TreeOp::Freeze.tip())
                .clicked()
            {
                p.out.push(UrdfAct::Edit(e));
            }
        }
    }

    fn link_sheet(
        ui: &mut Ui,
        t: &Theme,
        p: &mut UrdfPanel,
        view: &UrdfView,
        l: &forge_urdf::ViewLink,
        inch: bool,
    ) {
        let linked = Prov::Linked(p.source.clone().unwrap_or_else(|| "the source".into()));
        let what = format!("inertial({})", l.name);
        let line = p.line_of(&what);
        let key = |f: &str| match line {
            Some(n) => format!("{what}.{f} · line {n}"),
            None => format!("{what}.{f}"),
        };
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            icons::draw(
                ui.painter(),
                ui.cursor().min + vec2(0.0, 1.0),
                18.0,
                "part",
                1.4,
                t.ink,
            );
            ui.add_space(24.0);
            ui.label(RichText::new(&l.name).font(medium(14.0)).color(t.ink));
            ui.add_space(6.0);
            let kind = if view.root == l.name {
                "Root link"
            } else if l.dummy {
                "Massless link"
            } else {
                "Link"
            };
            ui.label(RichText::new(kind).font(sans(12.0)).color(t.ink2));
        });
        if !l.bodies.is_empty() {
            section(ui, t, "Bodies");
            for b in &l.bodies {
                ui.label(RichText::new(b).font(sans(12.0)).color(t.ink));
            }
        }
        section(ui, t, "Mass properties");
        let over = p.overridden(&what, "mass").map(str::to_string);
        let prov = match &over {
            Some(w) if w.is_empty() => Prov::Yours(None),
            Some(w) => Prov::Yours(Some(format!("{w} kg"))),
            None if l.dummy => linked.clone(),
            None if l.mass.is_some() => linked.clone(),
            None => Prov::Unknown,
        };
        egui::Grid::new("urdf-link")
            .num_columns(3)
            .spacing(vec2(10.0, 4.0))
            .show(ui, |ui| {
                let m = match l.mass {
                    Some(m) => ux::show(m, ux::Qty::Mass, sys(inch)),
                    None if l.dummy => "none (massless)".into(),
                    None => "unknown".into(),
                };
                row(ui, t, "Mass", &key("mass"), &m, Some(&prov));
                if !l.dummy {
                    let c = l.com;
                    for (a, v) in [("X", c[0]), ("Y", c[1]), ("Z", c[2])] {
                        row(
                            ui,
                            t,
                            &format!("Centre of mass {a}"),
                            "inertial origin (in the link)",
                            &len(v, inch),
                            Some(&prov),
                        );
                    }
                }
            });
        if !l.dummy {
            let dk = format!("{}.mass", l.name);
            let m0 = l.mass.unwrap_or(0.0);
            let mut m = *p.draft.get(&dk).unwrap_or(&m0);
            ui.horizontal(|ui| {
                if ui
                    .add(
                        egui::DragValue::new(&mut m)
                            .speed(0.001)
                            .range(1e-9..=f64::MAX)
                            .suffix(" kg"),
                    )
                    .changed()
                {
                    p.draft.insert(dk.clone(), m);
                }
                if ui
                    .button("Override")
                    .on_hover_text("this setup's own mass; the assembly keeps its")
                    .clicked()
                {
                    p.out.push(UrdfAct::Edit(Edit::Set {
                        line,
                        call: "inertial".into(),
                        target: p.link_target(l),
                        field: "mass".into(),
                        text: format!("{m}"),
                        was: if over.is_some() {
                            None
                        } else {
                            Some(format!("{m0}"))
                        },
                    }));
                    p.draft.remove(&dk);
                }
                if over.is_some()
                    && let Some(n) = line
                    && ui
                        .button("Use source")
                        .on_hover_text("the mass from the parts' materials")
                        .clicked()
                {
                    p.out.push(UrdfAct::Edit(Edit::Reset {
                        line: n,
                        field: "mass".into(),
                    }));
                }
            });
        }
        section(ui, t, "Geometry");
        egui::Grid::new("urdf-link-geo")
            .num_columns(3)
            .spacing(vec2(10.0, 4.0))
            .show(ui, |ui| {
                row(ui, t, "Visuals", "visual", &format!("{}", l.visuals.len()), None);
                let shapes: Vec<String> = l
                    .collisions
                    .iter()
                    .map(|c| match &c.shape {
                        forge_urdf::Shape::Mesh { file, .. } => {
                            if file.contains("hull") {
                                "convex hull".to_string()
                            } else {
                                "mesh".to_string()
                            }
                        }
                        forge_urdf::Shape::Box(_) => "box".into(),
                        forge_urdf::Shape::Cylinder { .. } => "cylinder".into(),
                        forge_urdf::Shape::Sphere(_) => "sphere".into(),
                    })
                    .collect();
                let c = if shapes.is_empty() {
                    "none".to_string()
                } else {
                    shapes.join(", ")
                };
                row(ui, t, "Collision", "collision", &c, None);
            });
        section(ui, t, "Structure");
        ui.horizontal_wrapped(|ui| {
            for op in [
                TreeOp::MakeRoot,
                TreeOp::Drop,
                TreeOp::Merge,
                TreeOp::Hull,
                TreeOp::Frame,
            ] {
                let e = p.tree_edit(op);
                let r = ui.add_enabled(e.is_ok(), egui::Button::new(op.label()));
                let r = match &e {
                    Ok(_) => r.on_hover_text(op.tip()),
                    Err(why) => r.on_disabled_hover_text(why.as_str()),
                };
                if r.clicked()
                    && let Ok(e) = e
                {
                    p.out.push(UrdfAct::Edit(e));
                }
            }
        });
    }
}

/// The browser's rows: depth first from the root, each joint then the link it carries, in
/// document order.
fn tree_rows(view: &UrdfView) -> Vec<TreeRow> {
    let mut rows = vec![];
    // (link, depth, more siblings after it)
    fn link(view: &UrdfView, name: &str, depth: usize, more: bool, rows: &mut Vec<TreeRow>) {
        let l = view.links.iter().find(|l| l.name == name);
        let (right, badge) = match l {
            Some(l) if l.dummy => (String::new(), Some("massless")),
            Some(l) => (
                l.mass.map_or(String::new(), |m| format!("{} kg", num(m, 3))),
                None,
            ),
            None => (String::new(), None),
        };
        let badge = if view.root == name { Some("root") } else { badge };
        rows.push(TreeRow {
            depth,
            sel: Sel::Link(name.to_string()),
            name: name.to_string(),
            icon: "part",
            right,
            badge,
            more,
        });
        let kids: Vec<&ViewJoint> = view.joints.iter().filter(|j| j.parent == name).collect();
        for (i, j) in kids.iter().enumerate() {
            let last = i + 1 == kids.len();
            rows.push(TreeRow {
                depth: depth + 1,
                sel: Sel::Joint(j.name.clone()),
                name: j.name.clone(),
                icon: kind_icon(j.kind),
                right: if j.mimic.is_some() {
                    format!("{} · mimic", j.kind)
                } else {
                    j.kind.to_string()
                },
                badge: None,
                more: !last,
            });
            link(view, &j.child, depth + 2, false, rows);
        }
    }
    link(view, &view.root, 0, false, &mut rows);
    rows
}
