//! Simplify, as Inventor users know the command (Assemble › Simplify, 3D Model › Convert): a property
//! panel over the browser in three sections, Input, Features to remove and Output; a live preview in the view (what goes tinted, what you keep in green, envelopes as
//! boxes); OK writes a derived document linked to its source. A derived document's browser shows
//! that link: its source, Update from source when the source changed, its rules to edit.
//!
//! The work is `forge_lang::simplify::doc`'s, the same code `forgecad simplify` and the MCP tool
//! run; the host (`gui_simplify.rs`) runs it in the background and gives back what it found.
//! What the engine cannot do yet (fillets, chamfers, embossed text) is shown off, with why.

use super::Shell;
use super::placed::Placed;
use super::placed::Places;
use super::theme::{self, S1, S2, S3};
use super::ux::{self, Qty, System};
use egui::{Color32, RichText, Sense, Ui, pos2, vec2};
use forge_lang::simplify::doc::Relink;
use forge_lang::simplify::{Change, Rules};
use forge_topo::Name;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

pub const PANEL_W: f32 = 320.0;

/// What a component of an assembly becomes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Include,
    /// Included as it is: no detail removed from it.
    Keep,
    Exclude,
    /// Its exact box in its place.
    Envelope,
    /// The least cylinder round it, along the part's x, y or z.
    Cylinder,
}

impl Mode {
    pub const ALL: [Mode; 5] = [
        Mode::Include,
        Mode::Keep,
        Mode::Exclude,
        Mode::Envelope,
        Mode::Cylinder,
    ];

    pub fn word(self) -> &'static str {
        match self {
            Mode::Include => "Include",
            Mode::Keep => "Keep as is",
            Mode::Exclude => "Exclude",
            Mode::Envelope => "Box envelope",
            Mode::Cylinder => "Cylinder envelope",
        }
    }
}

/// A size rule: on, and its limit in mm (the field's text kept between frames).
#[derive(Clone, Debug, PartialEq)]
pub struct Limit {
    pub on: bool,
    pub mm: f64,
    pub buf: String,
}

impl Limit {
    fn new(on: bool, mm: f64) -> Limit {
        Limit {
            on,
            mm,
            buf: String::new(),
        }
    }

    fn of(v: Option<f64>, default: f64) -> Limit {
        Limit::new(v.is_some(), v.unwrap_or(default))
    }

    fn get(&self) -> Option<f64> {
        self.on.then_some(self.mm)
    }

    /// The limit, in mm, when on.
    pub fn get_mm(&self) -> Option<f64> {
        self.get()
    }
}

/// A part of the source as the preview found it: its id, its exact box's corners in the
/// assembly's frame (what an envelope fills), and that box's diagonal.
#[derive(Clone, Debug, PartialEq)]
pub struct PartBox {
    pub id: String,
    pub corners: [[f64; 3]; 8],
    pub diagonal: f64,
    /// Its cylinder envelope, when the rules make one: the axis's two ends and the radius.
    pub cylinder: Option<([f64; 3], [f64; 3], f64)>,
}

/// What a preview found: the engine's changes, the source's parts, the face counts, and the
/// report as `simplify preview --json` prints it.
#[derive(Clone, Debug, PartialEq)]
pub struct Previewed {
    pub changes: Vec<Change>,
    pub parts: Vec<PartBox>,
    pub faces_before: usize,
    pub faces_after: usize,
    pub report: String,
    /// The source's states (its configurations) and the one its file chooses.
    pub states: Vec<String>,
    pub chosen: Option<String>,
    /// Every face of the source as built (by part): what a picked state has, so the view can
    /// grey what the state takes out.
    pub faces_in: BTreeSet<(String, Name)>,
}

/// What a refusal's fix button does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fix {
    ClearPicks,
    ResetComponents,
}

impl Fix {
    pub fn word(self) -> &'static str {
        match self {
            Fix::ClearPicks => "Clear picks",
            Fix::ResetComponents => "Include every component",
        }
    }
}

/// The engine's refusal: what happened and the fix in words, the engine's own words (on hover),
/// the faces it names and how many of them the view can draw.
#[derive(Clone, Debug, PartialEq)]
pub struct Refusal {
    pub said: String,
    pub fix: Option<Fix>,
    pub words: String,
    pub faces: Vec<Name>,
    /// Of `faces`, those found in the view's bodies (set by the host).
    pub shown: usize,
}

impl Refusal {
    /// `source`: the source's file name, for the words.
    pub fn of(words: String, source: &str) -> Refusal {
        // the faces it names: 16 hex digits standing alone (`face 3f0a…`)
        let faces: Vec<Name> = words
            .split(|c: char| !c.is_ascii_hexdigit())
            .filter(|w| w.len() == 16)
            .filter_map(|w| u64::from_str_radix(w, 16).ok())
            .map(Name)
            .collect();
        let n = faces.len().max(1);
        let one = n == 1;
        let (said, fix) = if words.contains("missing or ambiguous face") {
            (
                format!(
                    "{} you picked {} in {source} any more (the part changed since you picked {}). \
                     Clear picks, then pick again.",
                    if one { "One face" } else { "Faces" },
                    if one { "isn't" } else { "aren't" },
                    if one { "it" } else { "them" },
                ),
                Some(Fix::ClearPicks),
            )
        } else if words.contains("protected face was selected for removal") {
            (
                "A face is both kept and picked to remove. Clear picks, then pick again.".into(),
                Some(Fix::ClearPicks),
            )
        } else if words.contains("cannot heal selected faces") {
            (
                "The faces picked to remove can't be closed over: the part would be left open. \
                 Click the last one again to keep it, or clear picks."
                    .into(),
                Some(Fix::ClearPicks),
            )
        } else if words.contains("protected face") {
            (
                "Removing a detail would change a face you kept. Clear picks, or let that detail stay."
                    .into(),
                Some(Fix::ClearPicks),
            )
        } else if words.contains("is missing in the current source")
            || words.contains("conflicting component")
        {
            (
                format!(
                    "A component rule no longer fits {source}. Include every component, then set them again."
                ),
                Some(Fix::ResetComponents),
            )
        } else if words.contains("excluded every solid") {
            (
                "Every component is excluded: nothing would be left. Include at least one.".into(),
                Some(Fix::ResetComponents),
            )
        } else if words.starts_with("Source is incomplete") || words.contains("placements") {
            (
                format!("{source} could not be read whole, so Simplify can't trust it: {words}"),
                None,
            )
        } else {
            (words.clone(), None)
        };
        Refusal {
            said,
            fix,
            words,
            faces,
            shown: 0,
        }
    }
}

/// The Simplify panel's state.
#[derive(Clone, Debug)]
pub struct Panel {
    /// The source document's path.
    pub source: String,
    /// The state (configuration) simplified: None for the one the file chooses.
    pub state: Option<String>,
    /// The source's states, and the one its file chooses, as the last preview found them.
    pub states: Vec<String>,
    pub file_chosen: Option<String>,
    /// Editing a derived document's rules: its path (OK refreshes it by these rules).
    pub derived: Option<String>,
    pub assembly: bool,
    pub holes: Limit,
    pub blind_holes: Limit,
    pub counterbores: Limit,
    pub countersinks: Limit,
    pub pockets: Limit,
    pub curved_pockets: Limit,
    pub bosses: Limit,
    pub curved_bosses: Limit,
    pub fillets: Limit,
    pub chamfers: Limit,
    pub text: Limit,
    pub components: Limit,
    /// One solid out of every kept component.
    pub merge: bool,
    pub fill_voids: bool,
    /// Components wholly inside the others left out.
    pub remove_internal: bool,
    pub modes: BTreeMap<String, Mode>,
    pub keep_faces: BTreeMap<String, BTreeSet<Name>>,
    pub remove_faces: BTreeMap<String, BTreeSet<Name>>,
    /// The output's file name, in the source's folder.
    pub name: String,
    pub open_after: bool,
    pub break_link: bool,
    /// The last preview, kept on screen while the next runs.
    pub shown: Option<Result<Arc<Previewed>, Refusal>>,
    pub busy: bool,
    /// OK pressed: the document being written.
    pub writing: bool,
    /// OK's refusal.
    pub error: Option<Refusal>,
    /// The source has edits not saved: the preview is of the file.
    pub unsaved: bool,
    /// The detail row under the pointer (a change's index).
    pub hover: Option<usize>,
    /// The rules the panel has no row for (none today: a rule the engine gains later), as the
    /// document being edited has them: carried through unchanged.
    pub carried: Rules,
}

impl Panel {
    pub fn new(source: &str, assembly: bool) -> Panel {
        let stem = std::path::Path::new(source)
            .file_stem()
            .map_or("part".into(), |s| s.to_string_lossy().to_string());
        Panel {
            source: source.into(),
            state: None,
            states: Vec::new(),
            file_chosen: None,
            derived: None,
            assembly,
            holes: Limit::new(true, 5.0),
            blind_holes: Limit::new(false, 5.0),
            counterbores: Limit::new(false, 10.0),
            countersinks: Limit::new(false, 10.0),
            pockets: Limit::new(false, 10.0),
            curved_pockets: Limit::new(false, 10.0),
            bosses: Limit::new(false, 10.0),
            curved_bosses: Limit::new(false, 10.0),
            fillets: Limit::new(false, 2.0),
            chamfers: Limit::new(false, 2.0),
            text: Limit::new(false, 10.0),
            components: Limit::new(false, 20.0),
            merge: false,
            fill_voids: false,
            remove_internal: false,
            modes: BTreeMap::new(),
            keep_faces: BTreeMap::new(),
            remove_faces: BTreeMap::new(),
            name: format!("{stem}-simplified.fg"),
            open_after: true,
            break_link: false,
            shown: None,
            busy: false,
            writing: false,
            error: None,
            unsaved: false,
            hover: None,
            carried: Rules::default(),
        }
    }

    /// The panel for a derived document's rules, as its recipe has them.
    pub fn editing(derived: &str, source: &str, state: Option<String>, assembly: bool, r: &Rules) -> Panel {
        let mut p = Panel::new(source, assembly);
        p.state = state;
        p.derived = Some(derived.into());
        p.name = std::path::Path::new(derived)
            .file_name()
            .map_or(String::new(), |s| s.to_string_lossy().to_string());
        p.holes = Limit::of(r.hole_diameter, 5.0);
        p.blind_holes = Limit::of(r.blind_hole_diameter, 5.0);
        p.counterbores = Limit::of(r.counterbore_diameter, 10.0);
        p.countersinks = Limit::of(r.countersink_diameter, 10.0);
        p.pockets = Limit::of(r.pocket_diagonal, 10.0);
        p.curved_pockets = Limit::of(r.curved_pocket_diagonal, 10.0);
        p.bosses = Limit::of(r.boss_diagonal, 10.0);
        p.curved_bosses = Limit::of(r.curved_boss_diagonal, 10.0);
        p.fillets = Limit::of(r.fillet_radius, 2.0);
        p.chamfers = Limit::of(r.chamfer_size, 2.0);
        p.text = Limit::of(r.text_size, 10.0);
        p.components = Limit::of(r.component_diagonal, 20.0);
        p.merge = r.merge;
        p.fill_voids = r.fill_voids;
        p.remove_internal = r.remove_internal;
        for (set, m) in [
            (&r.keep, Mode::Keep),
            (&r.exclude, Mode::Exclude),
            (&r.envelopes, Mode::Envelope),
            (&r.cylinder_envelopes, Mode::Cylinder),
        ] {
            for id in set {
                p.modes.insert(id.clone(), m);
            }
        }
        p.keep_faces = r.keep_faces.clone();
        p.remove_faces = r.remove_faces.clone();
        p.carried = r.clone();
        p
    }

    /// The engine's rules, as the panel stands.
    pub fn rules(&self) -> Rules {
        let with = |m: Mode| -> BTreeSet<String> {
            self.modes
                .iter()
                .filter(|(_, v)| **v == m)
                .map(|(k, _)| k.clone())
                .collect()
        };
        let faces = |m: &BTreeMap<String, BTreeSet<Name>>| {
            m.iter()
                .filter(|(_, v)| !v.is_empty())
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect()
        };
        // every rule has its row today; a rule the engine gains later still rides through an
        // edit, as the document had it, until its row is added
        #[allow(clippy::needless_update)]
        Rules {
            hole_diameter: self.holes.get(),
            blind_hole_diameter: self.blind_holes.get(),
            counterbore_diameter: self.counterbores.get(),
            countersink_diameter: self.countersinks.get(),
            pocket_diagonal: self.pockets.get(),
            curved_pocket_diagonal: self.curved_pockets.get(),
            boss_diagonal: self.bosses.get(),
            curved_boss_diagonal: self.curved_bosses.get(),
            fillet_radius: self.fillets.get(),
            chamfer_size: self.chamfers.get(),
            text_size: self.text.get(),
            component_diagonal: if self.assembly {
                self.components.get()
            } else {
                None
            },
            // a part is one solid already, and has no components to merge or leave out
            merge: self.assembly && self.merge,
            fill_voids: self.fill_voids,
            remove_internal: self.assembly && self.remove_internal,
            keep: with(Mode::Keep),
            exclude: with(Mode::Exclude),
            envelopes: with(Mode::Envelope),
            cylinder_envelopes: with(Mode::Cylinder),
            keep_faces: faces(&self.keep_faces),
            remove_faces: faces(&self.remove_faces),
            ..self.carried.clone()
        }
    }

    /// The source as the engine is given it: the file, and `#ROW` for a state picked.
    pub fn named_source(&self) -> String {
        match &self.state {
            Some(row) => format!("{}#{row}", self.source),
            None => self.source.clone(),
        }
    }

    pub fn ready(&self) -> Option<&Previewed> {
        match &self.shown {
            Some(Ok(p)) => Some(p),
            _ => None,
        }
    }

    /// A face clicked in the view, or a detail row: a detail to be removed is kept; one kept by a
    /// pick goes again; one too big for its rule, or a plain face, is picked for removal; a face
    /// picked for removal is let go. Returns what happened, in words.
    pub fn toggle(&mut self, part: &str, face: Name) -> Option<String> {
        let p = self.ready()?.clone();
        let detail = p
            .changes
            .iter()
            .find(|c| *c.part == *part && c.faces.contains(&face) && is_detail(c.action));
        let group: Vec<Name> = detail.map_or(vec![face], |c| c.faces.clone());
        let what = detail.map_or("face", |c| kind(c.action));
        let remove = self.remove_faces.entry(part.into()).or_default();
        if remove.contains(&face) {
            for f in &group {
                remove.remove(f);
            }
            return Some(format!("The {what} stays"));
        }
        let keep = self.keep_faces.entry(part.into()).or_default();
        match detail.map(|c| c.action) {
            Some(a) if goes(a) => {
                keep.insert(face);
                Some(format!("The {what} is kept"))
            }
            Some(_) if group.iter().any(|f| keep.contains(f)) => {
                for f in &group {
                    keep.remove(f);
                }
                Some(format!("The {what} goes, as its rule says"))
            }
            _ => {
                remove.extend(group);
                Some(format!("The {what} is picked for removal"))
            }
        }
    }

    /// The preview's face colours by part and face: what goes, what's kept by a pick, what
    /// the pointer is on, what a refusal names.
    pub fn tints(&self) -> Vec<(String, Name, Tint)> {
        let mut out = vec![];
        if let Some(Err(r)) = &self.shown {
            for &f in &r.faces {
                out.push((String::new(), f, Tint::Refused));
            }
        }
        let Some(p) = self.ready() else { return out };
        for (k, c) in p.changes.iter().enumerate() {
            let tint = match c.action {
                a if goes(a) => Tint::Goes,
                a if refused(a) => Tint::Refused,
                a if kept(a) && self.kept_by_pick(c) => Tint::Kept,
                _ => continue,
            };
            let tint = if self.hover == Some(k) { Tint::Hover } else { tint };
            for &f in &c.faces {
                out.push((c.part.to_string(), f, tint));
            }
        }
        out
    }

    fn kept_by_pick(&self, c: &Change) -> bool {
        self.keep_faces
            .get(&*c.part)
            .is_some_and(|k| c.faces.iter().any(|f| k.contains(f)))
    }

    /// The cylinder envelopes to draw: each one's axis ends and radius.
    pub fn cylinders(&self) -> Vec<([f64; 3], [f64; 3], f64)> {
        self.ready()
            .map_or_else(Vec::new, |p| p.parts.iter().filter_map(|b| b.cylinder).collect())
    }

    /// The envelopes to draw: each enveloped component's box.
    pub fn envelopes(&self) -> Vec<[[f64; 3]; 8]> {
        let Some(p) = self.ready() else { return vec![] };
        let boxed: BTreeSet<&str> = p
            .changes
            .iter()
            .filter(|c| c.action == "envelope")
            .map(|c| &*c.part)
            .collect();
        p.parts
            .iter()
            .filter(|b| boxed.contains(b.id.as_str()))
            .map(|b| b.corners)
            .collect()
    }

    /// The components out of the result (excluded by pick or by size).
    pub fn excluded(&self) -> BTreeSet<String> {
        self.ready().map_or_else(BTreeSet::new, |p| {
            p.changes
                .iter()
                .filter(|c| matches!(c.action, "exclude" | "remove internal"))
                .map(|c| c.part.to_string())
                .collect()
        })
    }
}

/// How a face of the preview is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tint {
    /// Removed by a rule or a pick.
    Goes,
    /// Kept by your pick.
    Kept,
    /// The row or face under the pointer.
    Hover,
    /// Named by the engine's refusal.
    Refused,
}

/// An exclusion the source's state made (a component it hides), not a rule.
fn hidden_by_state(c: &Change) -> bool {
    c.why
        .as_deref()
        .is_some_and(|w| w.contains("hidden in configuration"))
}

/// The engine's actions that take something away.
fn goes(action: &str) -> bool {
    matches!(
        action,
        "fill bore"
            | "fill blind hole"
            | "fill counterbore"
            | "fill countersink"
            | "fill pocket"
            | "remove boss"
            | "remove fillet"
            | "remove chamfer"
            | "remove text"
            | "fill voids"
            | "heal"
    )
}

/// A detail within its rule the engine left: over the limit, or held by a kept face.
fn kept(action: &str) -> bool {
    action.starts_with("keep ")
}

/// A detail the engine could not take away (it says why).
fn refused(action: &str) -> bool {
    action.starts_with("refuse ")
}

/// A detail a row lists and a click keeps or lets go.
fn is_detail(action: &str) -> bool {
    (goes(action) && !matches!(action, "heal" | "fill voids")) || kept(action) || refused(action)
}

fn kind(action: &str) -> &'static str {
    match action {
        "fill bore" | "keep bore" | "keep hole" | "refuse hole" => "hole",
        "fill blind hole" => "blind hole",
        "fill counterbore" => "counterbore",
        "fill countersink" => "countersink",
        "fill pocket" => "pocket",
        "remove boss" => "boss",
        "remove fillet" | "keep fillet" | "refuse fillet" => "fillet",
        "remove chamfer" | "keep chamfer" | "refuse chamfer" => "chamfer",
        "remove text" => "letter",
        "fill voids" => "void",
        "keep detail" | "refuse detail" => "detail",
        _ => "face",
    }
}

fn plural(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// The preview's counts in words: `12 holes ≤ 5 mm · 3 fillets ≤ 2 mm`, then what's kept and
/// what the engine could not take away.
pub fn summary(p: &Previewed, rules: &Rules, sys: System) -> (String, String) {
    let n = |a: &str| p.changes.iter().filter(|c| c.action == a).count();
    let lim = |v: Option<f64>| v.map_or(String::new(), |v| format!(" ≤ {}", ux::show(v, Qty::Length, sys)));
    // a flat and a curved rule share their action: the one limit when only one is on
    let either = |a: Option<f64>, b: Option<f64>| match (a, b) {
        (Some(x), None) | (None, Some(x)) => Some(x),
        _ => None,
    };
    let mut goes = vec![];
    let rows: [(bool, &str, &str, &str, Option<f64>); 10] = [
        (
            rules.hole_diameter.is_some(),
            "fill bore",
            "hole",
            "holes",
            rules.hole_diameter,
        ),
        (
            rules.blind_hole_diameter.is_some(),
            "fill blind hole",
            "blind hole",
            "blind holes",
            rules.blind_hole_diameter,
        ),
        (
            rules.counterbore_diameter.is_some(),
            "fill counterbore",
            "counterbore",
            "counterbores",
            rules.counterbore_diameter,
        ),
        (
            rules.countersink_diameter.is_some(),
            "fill countersink",
            "countersink",
            "countersinks",
            rules.countersink_diameter,
        ),
        (
            rules.pocket_diagonal.is_some() || rules.curved_pocket_diagonal.is_some(),
            "fill pocket",
            "pocket",
            "pockets",
            either(rules.pocket_diagonal, rules.curved_pocket_diagonal),
        ),
        (
            rules.boss_diagonal.is_some() || rules.curved_boss_diagonal.is_some(),
            "remove boss",
            "boss",
            "bosses",
            either(rules.boss_diagonal, rules.curved_boss_diagonal),
        ),
        (
            rules.fillet_radius.is_some(),
            "remove fillet",
            "fillet",
            "fillets",
            rules.fillet_radius,
        ),
        (
            rules.chamfer_size.is_some(),
            "remove chamfer",
            "chamfer",
            "chamfers",
            rules.chamfer_size,
        ),
        (
            rules.text_size.is_some(),
            "remove text",
            "letter",
            "letters",
            rules.text_size,
        ),
        (
            rules.fill_voids,
            "fill voids",
            "void filled",
            "voids filled",
            None,
        ),
    ];
    for (on, action, one, many, limit) in rows {
        if on {
            goes.push(format!("{}{}", plural(n(action), one, many), lim(limit)));
        }
    }
    let picked: usize = p
        .changes
        .iter()
        .filter(|c| c.action == "heal")
        .map(|c| c.faces.len())
        .sum();
    if picked > 0 {
        goes.push(plural(picked, "picked face", "picked faces"));
    }
    let hidden_n = p
        .changes
        .iter()
        .filter(|c| c.action == "exclude" && hidden_by_state(c))
        .count();
    if hidden_n > 0 {
        goes.push(plural(
            hidden_n,
            "component hidden by the state",
            "components hidden by the state",
        ));
    }
    for (a, one, many) in [
        ("exclude", "component excluded", "components excluded"),
        (
            "remove internal",
            "internal component left out",
            "internal components left out",
        ),
        ("envelope", "box envelope", "box envelopes"),
        ("envelope cylinder", "cylinder envelope", "cylinder envelopes"),
        ("merge", "merged into one solid", "merged into one solid"),
    ] {
        // the state's hidden components are counted apart, above
        let k = if a == "exclude" { n(a) - hidden_n } else { n(a) };
        if k > 0 {
            goes.push(if a == "merge" {
                one.to_string()
            } else {
                plural(k, one, many)
            });
        }
    }
    let kept_n = p.changes.iter().filter(|c| kept(c.action)).count();
    let refused_n = p.changes.iter().filter(|c| refused(c.action)).count();
    let head = if goes.is_empty() {
        "Nothing to remove: turn on a rule or pick faces".to_string()
    } else {
        goes.join(" · ")
    };
    // components out of the feature rules, named: why a count may be lower than the view shows
    let out: Vec<String> = p
        .changes
        .iter()
        .filter_map(|c| match c.action {
            "exclude" if hidden_by_state(c) => Some(format!("{} hidden", c.part)),
            "exclude" => Some(format!("{} excluded", c.part)),
            "remove internal" => Some(format!("{} inside", c.part)),
            "envelope" | "envelope cylinder" => Some(format!("{} enveloped", c.part)),
            _ => None,
        })
        .collect();
    let head = match out.len() {
        0 => head,
        1..=3 => format!("{head} ({})", out.join(", ")),
        k => format!("{head} ({}, {} more)", out[..2].join(", "), k - 2),
    };
    let mut foot = format!("{} → {} faces", p.faces_before, p.faces_after);
    if kept_n > 0 {
        foot.push_str(&format!(" · {} kept", plural(kept_n, "detail", "details")));
    }
    if refused_n > 0 {
        foot.push_str(&format!(
            " · {} can't be removed",
            plural(refused_n, "detail", "details")
        ));
    }
    (head, foot)
}

/// A derived document's link, as its browser shows it.
#[derive(Clone, Debug, PartialEq)]
pub struct LinkView {
    /// The derived document's own path.
    pub path: String,
    /// The source's state, when the document was made from one (`plate.fg#bare`).
    pub state: Option<String>,
    /// Its source, as the recipe records it (relative to the document's folder), and absolute.
    pub source: String,
    pub source_abs: Option<String>,
    pub paused: bool,
    pub rules: Rules,
    /// Whether the source changed since the snapshot: None until checked.
    pub changed: Option<bool>,
    pub checking: bool,
    /// The recipe could not be read (edited by hand), or a check or an update failed.
    pub problem: Option<String>,
    pub busy: bool,
}

/// What the panel and the link ask the host for.
#[derive(Clone, Debug, PartialEq)]
pub enum Ask {
    /// OK: write the derived document (or refresh the edited one by the new rules).
    Ok,
    /// A derived document's link: Update from source, Pause, Resume, Break link.
    Relink(String, Relink),
    /// Look again whether a derived document's source changed.
    Check(String),
    /// Open this document.
    Open(String),
}

/// The Simplify command's state in the shell.
#[derive(Clone, Debug, Default)]
pub struct Simplify {
    pub panel: Option<Panel>,
    pub link: Option<LinkView>,
    pub asks: Vec<Ask>,
}

impl Shell {
    /// The ribbon's Simplify: the panel for the open part or assembly, up or down.
    pub(super) fn simplify_command(&mut self) {
        if self.simplify.panel.take().is_some() {
            return;
        }
        let Some(fg) = &self.fg else { return };
        // a derived document's Simplify edits its rules
        if let Some(l) = &self.simplify.link
            && l.problem.is_none()
            && let Some(src) = &l.source_abs
        {
            self.simplify.panel = Some(Panel::editing(
                &l.path,
                src,
                l.state.clone(),
                fg.assembly,
                &l.rules,
            ));
            return;
        }
        if fg.path.is_empty() {
            self.status = "Save the part first: Simplify reads it from its file".into();
            return;
        }
        self.simplify.panel = Some(Panel::new(&fg.path, fg.assembly));
    }

    fn sys(&self) -> System {
        System::of_doc(self.units)
    }

    /// The property panel, over the browser as Inventor's stands.
    pub(super) fn simplify_ui(&mut self, ctx: &egui::Context) {
        let Some(mut p) = self.simplify.panel.take() else {
            return;
        };
        let t = self.theme;
        let sys = self.sys();
        let v = self.view_rect;
        let mut places: Places = Vec::new();
        let mut close = false;
        let mut ok = false;
        let mut fix = None;
        let area_bottom = super::dialog_area(ctx).bottom();
        let shown = egui::Window::new("Simplify")
            .id(egui::Id::unique("simplify-panel"))
            .title_bar(false)
            .collapsible(false)
            .resizable(false)
            .movable(true)
            .fade_in(false)
            .default_pos(pos2(4.0, v.top() + 4.0))
            .fixed_size(vec2(PANEL_W, 0.0))
            .frame(theme::panel_frame(&t))
            .constrain_to(super::dialog_area(ctx))
            .show_placed(ctx, &mut places, |ui, places| {
                close = super::fgasm::dialog_head(ui, &t, "simplify", "Simplify", "simplify", places);
                // what the window can hold under the ribbon, less its head and foot: the window
                // never grows past the app (it would clip OK), the sections scroll instead
                let max_h = (area_bottom - v.top() - 230.0).max(160.0);
                egui::ScrollArea::vertical()
                    .max_height(max_h)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        ui.set_width(PANEL_W - 8.0);
                        input(ui, &t, &mut p, sys, places);
                        features(ui, &t, &mut p, sys, places);
                        output(ui, &t, &mut p, places);
                        // the last row clears the summary under the scroll
                        ui.add_space(S3);
                    });
                ui.add_space(S2);
                fix = preview_line(ui, &t, &p, sys, places);
                legend(ui, &t, places);
                ui.add_space(S2);
                ui.horizontal(|ui| {
                    let can = p.ready().is_some() && !p.busy && !p.writing && !p.unsaved;
                    let word = if p.derived.is_some() { "Update" } else { "OK" };
                    let b = ui
                        // the primary action, in the accent as the feature dialogs draw theirs
                        .add_enabled(
                            can,
                            egui::Button::new(
                                RichText::new(word)
                                    .font(theme::medium(13.0))
                                    .color(Color32::WHITE),
                            )
                            .fill(if can { t.accent } else { t.raised }),
                        )
                        .on_disabled_hover_text(if p.unsaved {
                            "Save the part first: Simplify reads it from its file"
                        } else if p.busy {
                            "Waiting for the preview"
                        } else {
                            "The preview has to succeed first"
                        });
                    places.push(("simplify:ok".into(), b.rect));
                    ok = b.clicked();
                    let c = ui.button(RichText::new("Cancel").font(theme::body()));
                    places.push(("simplify:cancel".into(), c.rect));
                    close |= c.clicked();
                    if p.writing {
                        ux::loading(ui, &t, "writing");
                    }
                });
                if let Some(e) = &p.error {
                    fix = fix.or(refusal(ui, &t, e, places));
                }
            });
        if let Some(r) = shown {
            self.view_blocks.push(r.response.rect);
            places.push(("simplify:panel".into(), r.response.rect));
        }
        // a picked state, said on the view itself: what is drawn is the file as saved, greyed
        // where the state leaves it out
        if let Some(row) = &p.state
            && p.derived.is_none()
        {
            let text =
                format!("Showing as saved, greyed where state {row} leaves out: the result is {row}'s");
            let painter = ctx.layer_painter(egui::LayerId::new(
                egui::Order::Foreground,
                egui::Id::unique("simplify-view-note"),
            ));
            let g = painter.layout_no_wrap(text, theme::small(), t.ink);
            let at = pos2(v.center().x - g.size().x * 0.5, v.top() + 44.0);
            let r = egui::Rect::from_min_size(at, g.size()).expand2(vec2(10.0, 5.0));
            painter.rect_filled(r, theme::R1, t.surface.gamma_multiply(0.92));
            painter.rect_stroke(
                r,
                theme::R1,
                egui::Stroke::new(1.0, t.warn),
                egui::StrokeKind::Inside,
            );
            painter.galley(at, g, t.ink);
            places.push(("simplify:view-note".into(), r));
        }
        self.places.extend(places);
        match fix {
            Some(Fix::ClearPicks) => {
                p.keep_faces.clear();
                p.remove_faces.clear();
                p.error = None;
            }
            Some(Fix::ResetComponents) => {
                p.modes.clear();
                p.error = None;
            }
            None => {}
        }
        if ok {
            p.writing = true;
            p.error = None;
            self.simplify.asks.push(Ask::Ok);
        }
        if !close {
            self.simplify.panel = Some(p);
        }
    }

    /// A derived document's link at the top of its browser: what it is from, whether that
    /// changed, and its commands. Returns the height it took.
    pub(super) fn simplify_link_ui(&mut self, ui: &mut Ui, area: egui::Rect) -> f32 {
        let Some(l) = self.simplify.link.clone() else {
            return 0.0;
        };
        let t = self.theme;
        // its source is looked at every few seconds (gui_simplify.rs): a page draws only when
        // asked, so ask for the frame that looks
        if l.problem.is_none() && !l.paused {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(1000));
        }
        let mut places: Places = Vec::new();
        let mut asks = vec![];
        let mut edit = false;
        let inner = area.shrink2(vec2(S2, S1));
        let r = ui
            .scope_builder(egui::UiBuilder::new().max_rect(inner), |ui| {
                ui.spacing_mut().item_spacing = vec2(S1, S1);
                ui.horizontal(|ui| {
                    super::icons::draw(ui.painter(), ui.cursor().min, 16.0, "simplify", 1.4, t.ink);
                    ui.add_space(20.0);
                    ui.label(
                        RichText::new("Simplified from")
                            .font(theme::small())
                            .color(t.ink2),
                    );
                });
                let src = ui
                    .add(
                        egui::Label::new(RichText::new(&l.source).font(theme::body()).color(t.ink))
                            .truncate()
                            .sense(Sense::click()),
                    )
                    .on_hover_text(format!(
                        "{} · open it",
                        l.source_abs.as_deref().unwrap_or(&l.source)
                    ));
                places.push(("simplify:link:source".into(), src.rect));
                if src.clicked()
                    && let Some(a) = &l.source_abs
                {
                    asks.push(Ask::Open(a.clone()));
                }
                let (words, ink) = if let Some(p) = &l.problem {
                    (p.clone(), t.error)
                } else if l.paused {
                    ("Link paused: updates are off".into(), t.ink2)
                } else if l.busy {
                    ("Updating…".into(), t.ink2)
                } else {
                    match l.changed {
                        None => ("Checking the source…".into(), t.ink2),
                        Some(true) => ("The source changed".into(), t.warn),
                        Some(false) => ("Up to date with the source".into(), t.success),
                    }
                };
                let w = ui.label(RichText::new(words).font(theme::small()).color(ink));
                places.push(("simplify:link:state".into(), w.rect));
                ui.horizontal_wrapped(|ui| {
                    let off = l.problem.is_some() && l.source_abs.is_none();
                    let changed = l.changed == Some(true) && !l.paused && !l.busy;
                    let b = ui
                        .add_enabled(
                            changed && !off,
                            egui::Button::new(RichText::new("Update from source").font(theme::small())),
                        )
                        .on_disabled_hover_text(if l.paused {
                            "The link is paused: Resume it first"
                        } else {
                            "The source has not changed"
                        });
                    places.push(("simplify:link:update".into(), b.rect));
                    if b.clicked() {
                        asks.push(Ask::Relink(l.path.clone(), Relink::Refresh(None)));
                    }
                    let b = ui.add_enabled(
                        !off && !l.busy,
                        egui::Button::new(RichText::new("Edit rules…").font(theme::small())),
                    );
                    places.push(("simplify:link:edit".into(), b.rect));
                    edit = b.clicked();
                    let (word, how) = if l.paused {
                        ("Resume", Relink::Resume)
                    } else {
                        ("Pause", Relink::Pause)
                    };
                    let b = ui.add_enabled(
                        !off && !l.busy,
                        egui::Button::new(RichText::new(word).font(theme::small())),
                    );
                    places.push((format!("simplify:link:{}", word.to_lowercase()), b.rect));
                    if b.clicked() {
                        asks.push(Ask::Relink(l.path.clone(), how));
                    }
                    let b = ui
                        .add_enabled(
                            !off && !l.busy,
                            egui::Button::new(RichText::new("Break link").font(theme::small())),
                        )
                        .on_hover_text(
                            "Keep the snapshot as a plain part: it no longer updates from the source",
                        );
                    places.push(("simplify:link:break".into(), b.rect));
                    if b.clicked() {
                        asks.push(Ask::Relink(l.path.clone(), Relink::Detach));
                    }
                });
            })
            .response;
        let h = r.rect.height() + 2.0 * S1 + S1;
        let line = area.top() + h;
        ui.painter()
            .hline(area.x_range(), line, egui::Stroke::new(1.0, t.line));
        places.push((
            "simplify:link".into(),
            egui::Rect::from_min_max(area.min, pos2(area.right(), line)),
        ));
        self.places.extend(places);
        if !asks.is_empty()
            && let Some(l) = &mut self.simplify.link
        {
            l.busy = asks.iter().any(|a| matches!(a, Ask::Relink(..)));
        }
        self.simplify.asks.extend(asks);
        if edit {
            self.simplify.panel = None;
            self.simplify_command();
        }
        h + S1
    }
}

fn section(ui: &mut Ui, t: &theme::Theme, title: &str) {
    ui.add_space(S2);
    ui.label(RichText::new(title).font(theme::semi(12.0)).color(t.ink2));
    ui.add(egui::Separator::default().spacing(S1));
}

fn note(ui: &mut Ui, t: &theme::Theme, words: &str) {
    ui.label(RichText::new(words).font(theme::caption()).color(t.ink2));
}

fn input(ui: &mut Ui, t: &theme::Theme, p: &mut Panel, sys: System, places: &mut Places) {
    section(ui, t, "Input");
    let name = std::path::Path::new(&p.source)
        .file_name()
        .map_or(p.source.clone(), |s| s.to_string_lossy().to_string());
    ui.horizontal(|ui| {
        ui.label(
            RichText::new(if p.assembly { "Assembly" } else { "Part" })
                .font(theme::body())
                .color(t.ink2),
        );
        ui.add(egui::Label::new(RichText::new(&name).font(theme::body()).color(t.ink)).truncate())
            .on_hover_text(&p.source);
    });
    if p.unsaved {
        ui.label(
            RichText::new("Unsaved edits: the preview is of the file as saved")
                .font(theme::small())
                .color(t.warn),
        );
    }
    state_row(ui, t, p, places);
    if !p.assembly {
        return;
    }
    let parts: Vec<(String, f64)> = p
        .ready()
        .map(|r| r.parts.iter().map(|b| (b.id.clone(), b.diagonal)).collect())
        .unwrap_or_default();
    ui.add_space(S1);
    if parts.is_empty() {
        note(ui, t, "Components are listed once the preview has run");
    }
    // the components the state hides (the engine leaves them out, saying so)
    let hidden: BTreeSet<String> = p.ready().map_or_else(BTreeSet::new, |r| {
        r.changes
            .iter()
            .filter(|c| c.action == "exclude" && hidden_by_state(c))
            .map(|c| c.part.to_string())
            .collect()
    });
    egui::Grid::new("simplify-components")
        .num_columns(3)
        .spacing(vec2(S2, S1))
        .show(ui, |ui| {
            for (k, (id, d)) in parts.iter().enumerate() {
                let r = ui
                    .add(egui::Label::new(RichText::new(id).font(theme::small()).color(t.ink)).truncate())
                    .on_hover_text(format!("{id} · box diagonal {}", ux::show(*d, Qty::Length, sys)));
                places.push((format!("simplify:component:{k}"), r.rect));
                // the state hides it: no mode to pick, and why on hover
                if hidden.contains(id) {
                    let row = p.state.clone().unwrap_or_default();
                    let r = ui
                        .add_enabled(
                            false,
                            egui::Button::new(RichText::new("Hidden by the state").font(theme::small())),
                        )
                        .on_disabled_hover_text(format!("{row} hides {id}; pick As saved to include it"));
                    places.push((format!("simplify:mode:{k}"), r.rect));
                    ui.end_row();
                    continue;
                }
                let mut m = p.modes.get(id).copied().unwrap_or(Mode::Include);
                let was = m;
                let c = egui::ComboBox::from_id_salt(("simplify-mode", id))
                    .width(110.0)
                    .selected_text(m.word())
                    .show_ui(ui, |ui| {
                        for x in Mode::ALL {
                            ui.selectable_value(&mut m, x, x.word());
                        }
                    });
                places.push((format!("simplify:mode:{k}"), c.response.rect));
                if m != was {
                    if m == Mode::Include {
                        p.modes.remove(id);
                    } else {
                        p.modes.insert(id.clone(), m);
                    }
                }
                ui.end_row();
            }
        });
    limit_row(
        ui,
        t,
        &mut p.components,
        "Remove components",
        "box diagonal",
        "components",
        sys,
        places,
    );
    let c = ui
        .checkbox(
            &mut p.remove_internal,
            RichText::new("Leave out internal components").font(theme::body()),
        )
        .on_hover_text("Components wholly inside the others, and the cavities they close");
    places.push(("simplify:internal".into(), c.rect));
}

/// The state (configuration) simplified: the file's own choice, or one of its rows. A derived
/// document keeps the state it was made from; another state is another document.
fn state_row(ui: &mut Ui, t: &theme::Theme, p: &mut Panel, places: &mut Places) {
    let as_saved = |c: &Option<String>| match c {
        Some(row) => format!("As saved ({row})"),
        None => "As saved".to_string(),
    };
    // a file with no configurations has nothing to pick: no row (none until the first preview)
    if p.derived.is_none() && p.states.is_empty() {
        return;
    }
    let word = |p: &Panel| match &p.state {
        Some(row) => row.clone(),
        None => as_saved(&p.file_chosen),
    };
    ui.horizontal(|ui| {
        ui.label(RichText::new("State").font(theme::body()).color(t.ink2));
        if p.derived.is_some() {
            let r = ui
                .add_enabled(
                    false,
                    egui::Button::new(RichText::new(word(p)).font(theme::body())),
                )
                .on_disabled_hover_text(
                    "The state this document was made from; for another state, make another document",
                );
            places.push(("simplify:state".into(), r.rect));
            return;
        }
        let mut pick = p.state.clone();
        let c = egui::ComboBox::from_id_salt("simplify-state")
            .width(170.0)
            .selected_text(word(p))
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut pick, None, as_saved(&p.file_chosen));
                for row in &p.states {
                    ui.selectable_value(&mut pick, Some(row.clone()), row);
                }
            });
        places.push(("simplify:state".into(), c.response.rect));
        if pick != p.state {
            // a default name follows the state: `plate-bare-simplified.fg`
            let stem = std::path::Path::new(&p.source)
                .file_stem()
                .map_or("part".into(), |s| s.to_string_lossy().to_string());
            let named = |st: &Option<String>| match st {
                Some(row) => format!("{stem}-{row}-simplified.fg"),
                None => format!("{stem}-simplified.fg"),
            };
            if p.name == named(&p.state) {
                p.name = named(&pick);
            }
            p.state = pick;
        }
    });
    if p.state.is_some() {
        note(
            ui,
            t,
            if p.assembly {
                "The view greys what this state leaves out of the assembly as saved"
            } else {
                "The view greys what this state leaves out of the part as saved"
            },
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn limit_row(
    ui: &mut Ui,
    t: &theme::Theme,
    l: &mut Limit,
    label: &str,
    what: &str,
    key: &str,
    sys: System,
    places: &mut Places,
) {
    ui.horizontal(|ui| {
        let c = ui.checkbox(&mut l.on, RichText::new(label).font(theme::body()));
        places.push((format!("simplify:{key}:on"), c.rect));
        ui.add_space((150.0 - c.rect.width()).max(0.0));
        ui.label(RichText::new("≤").font(theme::body()).color(t.ink2));
        let (shown, unit) = ux::convert(l.mm, Qty::Length, sys);
        let f = ui
            .add_enabled(
                l.on,
                egui::TextEdit::singleline(&mut l.buf)
                    .id_salt(("simplify-limit", key))
                    .desired_width(56.0)
                    .align(egui::Align2::RIGHT_CENTER),
            )
            .on_hover_text(format!("The {what} at most this size is removed"));
        places.push((format!("simplify:{key}:mm"), f.rect));
        if !f.has_focus() {
            l.buf = forge_lang::units::trim(shown);
        }
        if (f.changed() || f.lost_focus())
            && let Ok(n) = l.buf.trim().parse::<f64>()
            && n.is_finite()
            && n >= 0.0
        {
            l.mm = ux::unconvert(n, Qty::Length, sys);
        }
        ui.label(RichText::new(unit).font(theme::small()).color(t.ink2));
    });
}

/// A group of rows under a header that folds; held open while one of its rules is on.
fn collapsing(
    ui: &mut Ui,
    key: &str,
    title: &str,
    on: bool,
    places: &mut Places,
    body: impl FnOnce(&mut Ui, &mut Places),
) {
    let r = egui::CollapsingHeader::new(RichText::new(title).font(theme::small()))
        .id_salt(("simplify-group", key))
        .default_open(on)
        .open(on.then_some(true))
        .show(ui, |ui| body(ui, places));
    places.push((format!("simplify:group:{key}"), r.header_response.rect));
}

/// What you picked, and Clear picks: under the details, so they stay in view above it.
fn picks_line(ui: &mut Ui, t: &theme::Theme, p: &mut Panel, places: &mut Places) {
    let picked: usize = p.remove_faces.values().map(BTreeSet::len).sum();
    let kept: usize = p.keep_faces.values().map(BTreeSet::len).sum();
    if picked + kept > 0 {
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(format!(
                    "{} · {}",
                    plural(picked, "face picked to remove", "faces picked to remove"),
                    plural(kept, "kept", "kept")
                ))
                .font(theme::small())
                .color(t.ink),
            );
            let b = ui.small_button("Clear picks");
            places.push(("simplify:clear".into(), b.rect));
            if b.clicked() {
                p.remove_faces.clear();
                p.keep_faces.clear();
            }
        });
    }
}

fn features(ui: &mut Ui, t: &theme::Theme, p: &mut Panel, sys: System, places: &mut Places) {
    section(ui, t, "Features to remove");
    // three groups, each open while one of its rules is on (holes, by default), so the details
    // the rules find stay in view below them
    let o = [&p.holes, &p.blind_holes, &p.counterbores, &p.countersinks]
        .iter()
        .any(|l| l.on);
    collapsing(ui, "holes", "Holes, by diameter", o, places, |ui, places| {
        for (l, label, what, key) in [
            (
                &mut p.holes,
                "Through holes",
                "through holes of a diameter",
                "holes",
            ),
            (
                &mut p.blind_holes,
                "Blind holes",
                "blind holes of a diameter",
                "blind",
            ),
            (
                &mut p.counterbores,
                "Counterbored",
                "counterbored holes of a largest diameter",
                "counterbores",
            ),
            (
                &mut p.countersinks,
                "Countersunk",
                "countersunk holes of a largest diameter",
                "countersinks",
            ),
        ] {
            limit_row(ui, t, l, label, what, key, sys, places);
        }
    });
    let o = [
        &p.pockets,
        &p.curved_pockets,
        &p.bosses,
        &p.curved_bosses,
        &p.text,
    ]
    .iter()
    .any(|l| l.on);
    collapsing(
        ui,
        "details",
        "Pockets, bosses and text, by box diagonal",
        o,
        places,
        |ui, places| {
            for (l, label, what, key) in [
                (
                    &mut p.pockets,
                    "Flat pockets",
                    "pockets with flat faces and straight edges",
                    "pockets",
                ),
                (
                    &mut p.curved_pockets,
                    "Curved pockets",
                    "pockets with a curved face or edge",
                    "curved_pockets",
                ),
                (
                    &mut p.bosses,
                    "Flat bosses",
                    "bosses with flat faces and straight edges",
                    "bosses",
                ),
                (
                    &mut p.curved_bosses,
                    "Curved bosses",
                    "bosses with a curved face or edge",
                    "curved_bosses",
                ),
                (&mut p.text, "Embossed text", "letters", "text"),
            ] {
                limit_row(ui, t, l, label, what, key, sys, places);
            }
        },
    );
    let o = p.fillets.on || p.chamfers.on;
    collapsing(
        ui,
        "blends",
        "Fillets by radius, chamfers by distance",
        o,
        places,
        |ui, places| {
            for (l, label, what, key) in [
                (
                    &mut p.fillets,
                    "Fillets",
                    "fillets and rounds of a radius",
                    "fillets",
                ),
                (&mut p.chamfers, "Chamfers", "chamfers of a distance", "chamfers"),
            ] {
                limit_row(ui, t, l, label, what, key, sys, places);
            }
        },
    );
    ui.add_space(S1);
    // the details found, each to hover (lit in the view) and click (kept or removed)
    let rows: Vec<(usize, Change)> = p
        .ready()
        .map(|r| {
            r.changes
                .iter()
                .enumerate()
                .filter(|(_, c)| is_detail(c.action))
                .map(|(k, c)| (k, c.clone()))
                .collect()
        })
        .unwrap_or_default();
    // the hint under the details it is about (one line: the details stay in view)
    let hint = "Click a detail, here or in the view, to keep or remove it";
    if rows.is_empty() {
        note(ui, t, hint);
        picks_line(ui, t, p, places);
        return;
    }
    ui.add_space(S1);
    let mut hover = None;
    let mut click = None;
    // in the panel's own scroll (a second scroll area inside it took a click as a drag)
    ui.scope(|ui| {
        for (n, (k, c)) in rows.iter().enumerate() {
            let gone = goes(c.action);
            let size = c.size.map_or(String::new(), |s| {
                let sz = ux::show(s, Qty::Length, sys);
                if kind(c.action) == "hole" {
                    format!("Ø{sz}")
                } else {
                    sz
                }
            });
            let picked_off = p
                .remove_faces
                .get(&*c.part)
                .is_some_and(|r| c.faces.iter().any(|f| r.contains(f)));
            let state = if gone {
                "removed"
            } else if picked_off {
                "picked to remove"
            } else if refused(c.action) {
                "can't be removed"
            } else if p.kept_by_pick(c) {
                "kept by you"
            } else if c.why.is_some() {
                "kept"
            } else {
                "kept: over the limit"
            };
            let who = if p.assembly {
                format!(" · {}", c.part)
            } else {
                String::new()
            };
            let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 20.0), Sense::hover());
            let resp = ui.interact(r, ui.scope_id().with(("simplify-detail", n)), Sense::click());
            if resp.hovered() || p.hover == Some(*k) {
                ui.painter().rect_filled(r, theme::R1, t.hover);
            }
            let dot = if gone || picked_off {
                t.warn
            } else if refused(c.action) {
                t.error
            } else if p.kept_by_pick(c) {
                t.success
            } else {
                t.ink2
            };
            ui.painter()
                .circle_filled(pos2(r.left() + 6.0, r.center().y), 3.5, dot);
            ui.painter().text(
                pos2(r.left() + 16.0, r.center().y),
                egui::Align2::LEFT_CENTER,
                format!("{} {size}{who}", capital(kind(c.action))),
                theme::small(),
                t.ink,
            );
            ui.painter().text(
                pos2(r.right() - 4.0, r.center().y),
                egui::Align2::RIGHT_CENTER,
                state,
                theme::caption(),
                t.ink2,
            );
            if ui.clip_rect().contains_rect(r) {
                places.push((format!("simplify:detail:{n}"), r));
            }
            // why the engine kept or refused it, and the volume it takes away
            let mut tip = vec![];
            if let Some(w) = &c.why {
                tip.push(capital(w));
            }
            if let Some(v) = c.volume {
                tip.push(format!(
                    "{} {}",
                    if v < 0.0 { "Takes away" } else { "Adds" },
                    ux::show(v.abs(), Qty::Volume, sys)
                ));
            }
            let resp = if tip.is_empty() {
                resp
            } else {
                resp.on_hover_text(tip.join("\n"))
            };
            if resp.hovered() {
                hover = Some(*k);
            }
            if resp.clicked() {
                click = Some((c.part.clone(), c.faces[0]));
            }
        }
    });
    note(ui, t, hint);
    p.hover = hover;
    if let Some((part, face)) = click {
        p.toggle(&part, face);
    }
    picks_line(ui, t, p, places);
}

fn capital(s: &str) -> String {
    let mut c = s.chars();
    c.next()
        .map_or(String::new(), |f| f.to_uppercase().chain(c).collect())
}

fn output(ui: &mut Ui, t: &theme::Theme, p: &mut Panel, places: &mut Places) {
    section(ui, t, "Output");
    let editing = p.derived.is_some();
    ui.horizontal(|ui| {
        ui.label(RichText::new("Name").font(theme::body()).color(t.ink2));
        let f = ui.add_enabled(
            !editing,
            egui::TextEdit::singleline(&mut p.name)
                .id_salt("simplify-name")
                .desired_width(PANEL_W - 70.0),
        );
        places.push(("simplify:name".into(), f.rect));
    });
    let dir = std::path::Path::new(p.derived.as_deref().unwrap_or(&p.source)).parent();
    let folder = dir.map_or(String::new(), |d| d.display().to_string());
    // the folder's last part, the whole path on hover (the status bar's rule for paths)
    let short = dir
        .and_then(|d| d.file_name())
        .map_or(folder.clone(), |n| n.to_string_lossy().to_string());
    ui.horizontal(|ui| {
        ui.label(RichText::new("Folder").font(theme::body()).color(t.ink2));
        ui.add(egui::Label::new(RichText::new(&short).font(theme::small()).color(t.ink)).truncate())
            .on_hover_text(format!("{folder} · the source's folder, beside its snapshot"));
    });
    let c = ui
        .checkbox(
            &mut p.fill_voids,
            RichText::new("Fill internal voids").font(theme::body()),
        )
        .on_hover_text("Cavities closed inside a part, filled solid");
    places.push(("simplify:voids".into(), c.rect));
    if p.assembly {
        let c = ui
            .checkbox(
                &mut p.merge,
                RichText::new("Merge into one solid").font(theme::body()),
            )
            .on_hover_text("Every kept component fused into a single body; touching bodies join");
        places.push(("simplify:merge".into(), c.rect));
    }
    note(
        ui,
        t,
        if p.assembly && p.merge {
            "One solid, from a checked STEP snapshot beside it"
        } else {
            "One solid body per part, from a checked STEP snapshot beside it"
        },
    );
    if !editing {
        let c = ui.checkbox(
            &mut p.open_after,
            RichText::new("Open the result").font(theme::body()),
        );
        places.push(("simplify:open".into(), c.rect));
        let c = ui
            .checkbox(
                &mut p.break_link,
                RichText::new("Break link to the source").font(theme::body()),
            )
            .on_hover_text("A plain part: it never updates from the source");
        places.push(("simplify:break".into(), c.rect));
    }
}

/// The view's colours in words, one row: what each swatch means.
fn legend(ui: &mut Ui, t: &theme::Theme, places: &mut Places) {
    let r = ui
        .horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = S1;
            let excluded = Color32::from_rgb(0x4A, 0x4F, 0x57);
            for (k, (word, c)) in [
                ("Removed", t.warn),
                ("Kept by you", t.success),
                ("Refused", t.error),
                ("Excluded", excluded),
            ]
            .into_iter()
            .enumerate()
            {
                if k > 0 {
                    ui.add_space(S2);
                }
                let (sw, _) = ui.allocate_exact_size(vec2(10.0, 10.0), Sense::hover());
                ui.painter().rect_filled(sw, 2.0, c);
                ui.label(RichText::new(word).font(theme::caption()).color(t.ink2));
            }
        })
        .response;
    places.push(("simplify:legend".into(), r.rect));
}

fn preview_line(ui: &mut Ui, t: &theme::Theme, p: &Panel, sys: System, places: &mut Places) -> Option<Fix> {
    let mut fix = None;
    let r = ui
        .vertical(|ui| match &p.shown {
            None => ux::loading(ui, t, "previewing"),
            Some(Ok(r)) => {
                let (head, foot) = summary(r, &p.rules(), sys);
                // wrapped in the panel's width: a long count never widens the panel
                ui.set_max_width(PANEL_W - 8.0);
                ui.add(egui::Label::new(RichText::new(head).font(theme::body()).color(t.ink)).wrap());
                if p.busy {
                    ux::loading(ui, t, "previewing");
                }
                ui.add(egui::Label::new(RichText::new(foot).font(theme::small()).color(t.ink2)).wrap());
            }
            Some(Err(e)) => {
                if p.busy {
                    ux::loading(ui, t, "previewing");
                }
                fix = refusal(ui, t, e, places);
            }
        })
        .response;
    places.push(("simplify:preview".into(), r.rect));
    fix
}

/// A refusal in words, its fix as a button: the button pressed.
fn refusal(ui: &mut Ui, t: &theme::Theme, e: &Refusal, places: &mut Places) -> Option<Fix> {
    let mut hit = None;
    egui::Frame::new()
        .fill(t.error.gamma_multiply(0.10))
        .stroke(egui::Stroke::new(1.0, t.error.gamma_multiply(0.5)))
        .corner_radius(theme::R1)
        .inner_margin(S2)
        .show(ui, |ui| {
            ui.label(
                RichText::new("Simplify can't do this")
                    .font(theme::semi(12.0))
                    .color(t.error),
            );
            let r = ui
                .label(RichText::new(&e.said).font(theme::small()).color(t.ink))
                .on_hover_ui(|ui| {
                    ui.label(RichText::new(&e.words).font(theme::code()));
                });
            places.push(("simplify:refusal".into(), r.rect));
            if !e.faces.is_empty() {
                let n = e.faces.len();
                let words = if e.shown == n {
                    format!("Shown in red in the view ({})", plural(n, "face", "faces"))
                } else if e.shown > 0 {
                    format!(
                        "{} of {n} shown in red in the view; the rest can't be found in it",
                        e.shown
                    )
                } else if n == 1 {
                    "That face can't be shown: it isn't in the part as it stands".to_string()
                } else {
                    "Those faces can't be shown: they aren't in the part as it stands".to_string()
                };
                ui.label(RichText::new(words).font(theme::caption()).color(t.ink2));
            }
            if let Some(f) = e.fix {
                let b = ui.button(RichText::new(f.word()).font(theme::small()));
                places.push(("simplify:fix".into(), b.rect));
                if b.clicked() {
                    hit = Some(f);
                }
            }
        });
    hit
}

/// The colour of a tint, straight alpha over the surface.
pub fn rgba(t: &theme::Theme, tint: Tint) -> [u8; 4] {
    let c: Color32 = match tint {
        Tint::Goes => t.warn,
        Tint::Kept => t.success,
        Tint::Hover => t.selection,
        Tint::Refused => t.error,
    };
    [c.r(), c.g(), c.b(), 170]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn change(action: &'static str, faces: &[u64], size: f64) -> Change {
        Change {
            part: "part".into(),
            action,
            faces: faces.iter().map(|&n| Name(n)).collect(),
            size: Some(size),
            volume: None,
            why: None,
        }
    }

    fn ready(changes: Vec<Change>) -> Panel {
        let mut p = Panel::new("/p/plate.fg", false);
        p.shown = Some(Ok(Arc::new(Previewed {
            changes,
            parts: vec![],
            faces_before: 10,
            faces_after: 8,
            report: String::new(),
            states: vec![],
            chosen: None,
            faces_in: BTreeSet::new(),
        })));
        p
    }

    #[test]
    fn a_click_keeps_a_detail_lets_it_go_and_picks_a_plain_face() {
        let mut p = ready(vec![
            change("fill bore", &[1, 2], 2.0),
            change("keep bore", &[3], 6.0),
        ]);
        p.toggle("part", Name(2));
        assert_eq!(p.rules().keep_faces["part"], BTreeSet::from([Name(2)]));
        // the next preview says it's kept: a click lets it go again
        p.shown = Some(Ok(Arc::new(Previewed {
            changes: vec![change("keep bore", &[1, 2], 2.0), change("keep bore", &[3], 6.0)],
            ..p.ready().unwrap().clone()
        })));
        p.toggle("part", Name(1));
        assert!(p.rules().keep_faces.is_empty());
        // a hole over the limit: picked for removal, and back
        p.toggle("part", Name(3));
        assert_eq!(p.rules().remove_faces["part"], BTreeSet::from([Name(3)]));
        p.toggle("part", Name(3));
        assert!(p.rules().remove_faces.is_empty());
        // a face of no detail
        p.toggle("part", Name(9));
        assert_eq!(p.rules().remove_faces["part"], BTreeSet::from([Name(9)]));
    }

    #[test]
    fn the_summary_counts_by_kind_with_the_limits_in_the_users_unit() {
        let p = ready(vec![
            change("fill bore", &[1], 2.0),
            change("fill bore", &[2], 3.0),
            change("keep bore", &[3], 6.0),
            change("fill pocket", &[4, 5], 8.0),
        ]);
        let mut r = p.rules();
        r.pocket_diagonal = Some(10.0);
        let (head, foot) = summary(p.ready().unwrap(), &r, System::Metric);
        assert_eq!(head, "2 holes ≤ 5 mm · 1 pocket ≤ 10 mm");
        assert_eq!(foot, "10 → 8 faces · 1 detail kept");
    }

    #[test]
    fn a_refusal_names_the_faces_it_gives() {
        let r = Refusal::of(
            "part: missing or ambiguous face 00000000000000ff".into(),
            "plate.fg",
        );
        assert_eq!(r.faces, vec![Name(0xff)]);
        assert!(
            Refusal::of("Source is incomplete: entity #12 has no shape".into(), "plate.fg")
                .faces
                .is_empty()
        );
    }

    #[test]
    fn a_derived_documents_rules_open_the_panel_as_they_were() {
        let mut r = Rules {
            hole_diameter: Some(2.5),
            ..Rules::default()
        };
        r.envelopes.insert("bolt".into());
        let p = Panel::editing("/p/d.fg", "/p/a.fg", None, true, &r);
        assert_eq!(p.rules(), r);
        assert_eq!(p.name, "d.fg");
        // rules the panel has no row for yet come back as they were
        let r = Rules {
            fillet_radius: Some(1.5),
            countersink_diameter: Some(9.0),
            merge: true,
            ..r
        };
        assert_eq!(Panel::editing("/p/d.fg", "/p/a.fg", None, true, &r).rules(), r);
    }
}
