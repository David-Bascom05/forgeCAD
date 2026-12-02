//! An assembly (.fg) in the app, as Inventor's Model browser has it: the Origin and the
//! Relationships at the top, then the components in the order the file makes them, subassemblies
//! nested with their own Origin and Relationships, each occurrence holding the relationships that
//! hold it. An eye on every component and origin row; problems flagged on the rows that have them.
//! What Inventor puts in dialogs is in dialogs here: Parameters, Drive, iProperties, Analyze
//! Interference, the bill of materials, the explode controls.

use super::Shell;
use super::fg::{FgAct, From, Severity, short};
use super::icons;
use super::theme::{medium, mono, sans};
use crate::shell::placed::Placed;
use egui::{Align2, Color32, Rect, Sense, Stroke, Ui, pos2, vec2};
use forge_lang::asm::{ExpectOut, InstOut, Issue as AsmIssue, JointOut, LinkFamily, LinkOut};
use forge_lang::error::{Literal, Op};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};

/// What a restricted part's row says after its name.
pub const RESTRICTED_WORDS: &str = "geometry only";

/// A restricted part's row, on hover: why it is shown and not opened.
pub fn restricted_hint(at: Option<&str>) -> String {
    let what = "you can see its shape, place it and mate to it, but not open or edit its text";
    match at {
        Some(f) => format!("Restricted at {}/: {what}", f.trim_end_matches('/')),
        None => format!("Shared with you as geometry only: {what}"),
    }
}

/// Why a restricted part does not open (the status bar's words).
pub fn restricted_why(file: &str) -> String {
    let name = std::path::Path::new(file)
        .file_name()
        .map_or(file.to_string(), |n| n.to_string_lossy().into_owned());
    format!(
        "{name} is shared with you as geometry only: you can see it, place it and mate to it, \
         but not open or edit it"
    )
}

#[derive(Clone, Debug, PartialEq)]
pub struct OccRow {
    pub path: String,
    pub file: String,
    /// It has a solid to draw.
    pub drawn: bool,
    /// Its part has a thermoform: its mould is tooling, drawn only when its row's eye says.
    pub tooling: bool,
    /// A hosted part this user may not open: shown in full as the server built it, never
    /// opened or edited (research/hosted/DESIGN.md §17.10); what its row says on hover.
    pub restricted: Option<String>,
}

/// A problem on a row: Inventor's yellow and red.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Flag {
    Warning,
    Error,
}

/// What the issues flag: relationships by (owner, id), occurrences by path.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Flags {
    pub links: HashMap<(String, String), Flag>,
    pub occ: HashMap<String, Flag>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NodeKind {
    /// The assembly itself, everything under it; open until shut.
    Top,
    /// An Origin folder, the assembly's or a subassembly's.
    Origin,
    /// One of its planes, axes or the centre point, by its index in `origin::ITEMS`.
    OriginItem(usize),
    Relationships,
    /// One kind of relationship, under Relationships.
    LinkKind,
    /// A relationship, by its index into the panel's links: under Relationships, or under an
    /// occurrence it holds.
    Link(usize),
    Sub,
    /// One statement's occurrences in a loop: `stud_a ×4`.
    Pattern,
    Occ,
    /// A part occurrence's own Origin folder and its items, as the part's browser has them.
    PartOrigin,
    PartOriginItem(usize),
    /// One of a part occurrence's features (or a loop's group of them), its key
    /// `<occurrence>>f:<feature>`.
    Feature,
    /// A thermoformed occurrence's bodies, under it: the formed part (the occurrence's own eye)
    /// and its mould (tooling, hidden till shown).
    FormedPart,
    Mould,
    /// A wire harness (its eye: its tubes), and its folders and items: connectors, segments
    /// (with the wires through each), wires. Keys `h:<harness>`, `h:<harness>:s:<segment>`, ..
    Harness,
    HarnessItem,
    /// One of the assembly's URDF setups (`arm.urdf.fg` beside it, research/export/urdf-editor.md),
    /// under the top: its key `u:<file>`. Opening one enters the URDF environment on it.
    UrdfSetup,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Node {
    /// What it's chosen and named by: an occurrence's path, `s:<sub>`, `p:<pattern>`, `o:<sub>`,
    /// `r:<sub>`, `l:<link>`, `<occurrence>>l:<link>`.
    pub key: String,
    pub label: String,
    /// Words at its right: the part type, what a relationship ties.
    pub detail: String,
    pub kind: NodeKind,
    pub icon: &'static str,
    pub depth: usize,
    pub parent: Option<usize>,
    pub kids: Vec<usize>,
    /// The occurrences it stands for, by index into the panel's: a relationship's are its two.
    pub occ: Vec<usize>,
    pub flag: Option<Flag>,
    pub ground: bool,
    /// The subassembly occurrence it's in; empty for the top.
    pub at: String,
    /// What its row says on hover, if anything (a restricted part: why).
    pub hint: String,
}

/// The browser's rows, made again when the solve or its problems change; and each occurrence's
/// subsystem, subassembly and way out, for the exploded view.
#[derive(Clone, Debug, Default)]
pub struct AsmTree {
    pub nodes: Vec<Node>,
    pub roots: Vec<usize>,
    by_key: HashMap<String, usize>,
    /// Each occurrence's own row.
    pub home: Vec<usize>,
    /// Each occurrence's subsystem (its part file's folder), in the order they're listed.
    pub group: Vec<usize>,
    /// The top-level subassembly each is in, if any.
    pub sub: Vec<Option<usize>>,
    /// A fastener's way out along its own z: -1 a screw or stud (head at z < 0), +1 the rest.
    pub axis: Vec<Option<f32>>,
}

/// Hardware folders: what's in them is a fastener, and backs out along its axis.
const HARDWARE: [&str; 2] = ["hw", "hardware"];

/// A screw or a stud backs out towards its head (its z < 0); a nut or washer off the other way.
pub fn screw_like(file: &str) -> bool {
    let stem = part_word(file).to_ascii_lowercase();
    const SCREWS: [&str; 16] = [
        "iso4014", "iso4017", "iso4762", "iso7380", "iso7045", "iso7046", "iso7379", "iso10642", "iso1207",
        "iso4026", "iso4027", "iso4028", "iso4029", "iso14579", "iso14580", "iso14583",
    ];
    stem.contains("screw")
        || stem.contains("bolt")
        || stem.contains("stud")
        || stem.starts_with("pem_fh")
        || SCREWS.iter().any(|s| stem.starts_with(s))
}

/// Folder words and what the browser calls them, in the order it lists them.
const GROUPS: [(&str, &str); 7] = [
    ("frame", "Frame"),
    ("panels", "Panels & doors"),
    ("casters", "Casters"),
    ("fans", "Fan tray"),
    ("hw", "Hardware & fasteners"),
    ("hardware", "Hardware & fasteners"),
    ("dummy", "Dummies"),
];
const PARTS: &str = "Parts";

/// What a folder word is called, and where it sorts.
fn group_label(word: &str) -> (usize, String) {
    if let Some(k) = GROUPS.iter().position(|g| g.0 == word) {
        return (k, GROUPS[k].1.to_string());
    }
    if word.is_empty() {
        return (GROUPS.len() + 1, PARTS.to_string());
    }
    let mut c = word.chars();
    let first = c
        .next()
        .map(|f| f.to_uppercase().collect::<String>())
        .unwrap_or_default();
    (GROUPS.len(), format!("{first}{}", c.as_str().replace('_', " ")))
}

/// The folder a part file is in, as the assembly's folder sees it: the first folder past what
/// both share (`../hw/x.fg` is `hw`, `../fans/standin/y.fg` is `fans`); none beside it.
pub fn folder_word(file: &str, dir: Option<&Path>) -> String {
    let p = Path::new(file);
    let parent = match p.parent() {
        Some(q) if !q.as_os_str().is_empty() => q,
        _ => return String::new(),
    };
    let parent: PathBuf = match (parent.is_absolute(), dir) {
        (false, Some(d)) => d.join(parent),
        _ => parent.to_path_buf(),
    };
    let norm = |q: &Path| -> Vec<String> {
        let mut out: Vec<String> = vec![];
        for c in q.components() {
            match c {
                std::path::Component::ParentDir => {
                    out.pop();
                }
                std::path::Component::CurDir => {}
                c => out.push(c.as_os_str().to_string_lossy().to_string()),
            }
        }
        out
    };
    let a = norm(&parent);
    let Some(d) = dir else {
        return a.last().cloned().unwrap_or_default();
    };
    let b = norm(d);
    let common = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    a.get(common).cloned().unwrap_or_default()
}

/// A part file's name as the tree shows it: its stem.
pub fn part_word(file: &str) -> String {
    if let Some(d) = std_designation(file) {
        return d;
    }
    let n = file.rsplit('/').next().unwrap_or(file);
    n.trim_end_matches(".fg").to_string()
}

/// A standard part's designation from its key: `std:ISO 4762|M6|20` is "ISO 4762 M6x20".
fn std_designation(file: &str) -> Option<String> {
    let spec = forge_lang::stdparts::spec_of(file)?;
    Some(forge_lang::stdparts::generate(&spec).ok()?.designation)
}

/// A part type as a person reads it: `iso7380_m6x12` is "ISO 7380 M6×12", `cage_nut_m6` is
/// "Cage nut M6".
pub fn type_label(file: &str) -> String {
    // a component of this file: `#peg(d=6,h=30)` is "peg (d=6, h=30)", `#lid` a body of it
    if let Some(own) = file.strip_prefix('#') {
        return match own.split_once('(') {
            _ if file == forge_lang::asm::ROOT => "This file's bodies".into(),
            Some((name, args)) => format!("{name} ({}", args.replace(',', ", ")),
            None => format!("Body {own}"),
        };
    }
    if let Some(d) = std_designation(file) {
        return d.replace('x', "\u{d7}");
    }
    let stem = part_word(file);
    let words: Vec<String> = stem
        .split('_')
        .filter(|w| !w.is_empty())
        .map(|w| {
            let lower = w.to_ascii_lowercase();
            for std in ["iso", "din", "en"] {
                if let Some(n) = lower.strip_prefix(std)
                    && !n.is_empty()
                    && n.chars().all(|c| c.is_ascii_digit())
                {
                    return format!("{} {n}", std.to_ascii_uppercase());
                }
            }
            let times = |s: &str| {
                let b: Vec<char> = s.chars().collect();
                let mut out = String::new();
                for (k, c) in b.iter().enumerate() {
                    let digits = |i: Option<&char>| i.is_some_and(|c| c.is_ascii_digit());
                    if *c == 'x' && k > 0 && digits(b.get(k - 1)) && digits(b.get(k + 1)) {
                        out.push('×');
                    } else {
                        out.push(*c);
                    }
                }
                out
            };
            // a metric size: m6, m6x12, m4_0 stays as written
            if let Some(n) = lower.strip_prefix('m')
                && n.starts_with(|c: char| c.is_ascii_digit())
            {
                return format!("M{}", times(n));
            }
            if lower.starts_with(|c: char| c.is_ascii_digit()) {
                return times(&lower);
            }
            if lower == "pem" || (lower.len() <= 2 && lower.starts_with(|c: char| c.is_ascii_alphabetic())) {
                return lower.to_ascii_uppercase();
            }
            lower
        })
        .collect();
    let mut s = words.join(" ");
    if let Some(f) = s.chars().next()
        && f.is_ascii_lowercase()
    {
        s.replace_range(0..1, &f.to_ascii_uppercase().to_string());
    }
    s
}

/// A relationship kind as the browser heads it: `Revolute joints`, `Gear relations`.
pub fn kind_label(family: LinkFamily, kind: &str) -> String {
    let word = match kind {
        "pin_slot" => "Pin-slot".to_string(),
        "plane_plane" => "Mate".to_string(),
        "rack_pinion" => "Rack and pinion".to_string(),
        k => {
            let mut c = k.replace('_', " ").chars().collect::<Vec<char>>();
            if let Some(f) = c.first_mut() {
                *f = f.to_ascii_uppercase();
            }
            c.into_iter().collect()
        }
    };
    match family {
        LinkFamily::Joint => format!("{word} joints"),
        LinkFamily::Constraint => format!("{word} constraints"),
        LinkFamily::Relation => format!("{word} relations"),
        LinkFamily::Fit => "Fits".into(),
        LinkFamily::FitRule => "Fit rules".into(),
    }
}

/// Each kind its icon.
pub fn kind_icon(family: LinkFamily, kind: &str) -> &'static str {
    match (family, kind) {
        (LinkFamily::Joint, "fastened") => "jfastened",
        (LinkFamily::Joint, "revolute") => "jrevolute",
        (LinkFamily::Joint, "slider") => "jslider",
        (LinkFamily::Joint, "cylindrical") => "jcylindrical",
        (LinkFamily::Joint, "pin_slot") => "jpinslot",
        (LinkFamily::Joint, "planar") => "plane",
        (LinkFamily::Joint, "ball") => "ball",
        (LinkFamily::Joint, _) => "jrevolute",
        (LinkFamily::Constraint, "insert") => "jinsert",
        (LinkFamily::Constraint, "angle") => "jangle",
        (LinkFamily::Constraint, _) => "jmate",
        (LinkFamily::Relation, "rack_pinion") => "rackpinion",
        (LinkFamily::Relation, _) => "gear",
        (LinkFamily::Fit, _) => "fit",
        (LinkFamily::FitRule, _) => "rule",
    }
}

/// A path as seen from inside `owner`: `post_fl.post` from `post_fl` is `post`.
fn seen_from<'a>(path: &'a str, owner: &str) -> &'a str {
    if owner.is_empty() {
        return path;
    }
    path.strip_prefix(owner)
        .and_then(|r| r.strip_prefix('.'))
        .unwrap_or(path)
}

/// The id an occurrence path ends in, and the path it's in: `post_fl.stud_a[0]` is
/// (`post_fl`, `stud_a[0]`).
fn split_path(path: &str) -> (&str, &str) {
    match path.rfind('.') {
        Some(k) => (&path[..k], &path[k + 1..]),
        None => ("", path),
    }
}

/// One statement's name in a loop: `stud_a[0]` is `stud_a`.
fn stem(id: &str) -> &str {
    id.split('[').next().unwrap_or(id)
}

/// What the occurrences say when the solve gave no structure: each a top-level part, a
/// subassembly by its paths' first word.
fn insts_of(occ: &[OccRow]) -> Vec<InstOut> {
    let mut out: Vec<InstOut> = vec![];
    let mut seen: HashSet<String> = HashSet::new();
    for o in occ {
        let parts: Vec<&str> = o.path.split('.').collect();
        for d in 1..parts.len() {
            let p = parts[..d].join(".");
            if seen.insert(p.clone()) {
                out.push(InstOut {
                    path: p,
                    file: String::new(),
                    sub: true,
                    ground: false,
                    suppressed: false,
                    flexible: false,
                });
            }
        }
        if seen.insert(o.path.clone()) {
            out.push(InstOut {
                path: o.path.clone(),
                file: o.file.clone(),
                sub: false,
                ground: false,
                suppressed: false,
                flexible: false,
            });
        }
    }
    out
}

impl AsmTree {
    /// The occurrences alone: the browser as their paths give it.
    pub fn build(occ: &[OccRow], dir: Option<&Path>) -> AsmTree {
        AsmTree::build_with(occ, dir, &[], &[], &Flags::default())
    }

    pub fn build_with(
        occ: &[OccRow],
        dir: Option<&Path>,
        insts: &[InstOut],
        links: &[LinkOut],
        flags: &Flags,
    ) -> AsmTree {
        AsmTree::build_full(occ, dir, insts, links, flags, &HashMap::new())
    }

    /// With each part file's features read so far, under its occurrences.
    pub fn build_full(
        occ: &[OccRow],
        dir: Option<&Path>,
        insts: &[InstOut],
        links: &[LinkOut],
        flags: &Flags,
        feats: &HashMap<String, PartFeats>,
    ) -> AsmTree {
        let mut t = AsmTree {
            home: vec![usize::MAX; occ.len()],
            ..AsmTree::default()
        };
        t.explode_groups(occ, dir);
        let made;
        let insts = if insts.is_empty() {
            made = insts_of(occ);
            &made[..]
        } else {
            insts
        };
        let index: HashMap<&str, usize> = occ
            .iter()
            .enumerate()
            .map(|(k, o)| (o.path.as_str(), k))
            .collect();
        let occ_under = |p: &str| -> Vec<usize> {
            match index.get(p) {
                Some(&k) => vec![k],
                None => (0..occ.len()).filter(|&k| under(&occ[k].path, p)).collect(),
            }
        };
        // each relationship's occurrences: a relation's are its two joints'
        let mut ends: Vec<Vec<usize>> = links
            .iter()
            .map(|l| match l.family {
                LinkFamily::Joint | LinkFamily::Constraint | LinkFamily::Fit => {
                    let mut v = occ_under(&l.a.0);
                    v.extend(occ_under(&l.b.0));
                    v
                }
                _ => vec![],
            })
            .collect();
        let by_id: HashMap<String, usize> = links
            .iter()
            .enumerate()
            .map(|(k, l)| (join(&l.owner, &l.id), k))
            .collect();
        for (k, l) in links.iter().enumerate() {
            if l.family == LinkFamily::Relation {
                let mut v = vec![];
                for j in [&l.a.0, &l.b.0] {
                    if let Some(&i) = by_id.get(j) {
                        v.extend(ends[i].clone());
                    }
                }
                ends[k] = v;
            }
        }
        let link_flag: Vec<Option<Flag>> = links
            .iter()
            .map(|l| flags.links.get(&(l.owner.clone(), l.id.clone())).copied())
            .collect();
        // what holds each occurrence and subassembly: relationships written beside it
        let mut holds: HashMap<String, Vec<usize>> = HashMap::new();
        for (k, l) in links.iter().enumerate() {
            if !matches!(
                l.family,
                LinkFamily::Joint | LinkFamily::Constraint | LinkFamily::Fit
            ) {
                continue;
            }
            for p in [&l.a.0, &l.b.0] {
                // the occurrence, and the subassembly beside the link it's inside
                holds.entry(p.clone()).or_default().push(k);
                if let Some((first, _)) = seen_from(p, &l.owner).split_once('.') {
                    holds.entry(join(&l.owner, first)).or_default().push(k);
                }
            }
        }
        let cx = Cx {
            occ,
            insts,
            links,
            ends: &ends,
            link_flag: &link_flag,
            holds: &holds,
            index: &index,
            flags,
            feats,
        };
        let top = t.push(
            None,
            TOP.into(),
            "Assembly".into(),
            String::new(),
            NodeKind::Top,
            "subasm",
            "",
        );
        t.nodes[top].occ = (0..occ.len()).collect();
        t.doc(&cx, Some(top), "");
        // a problem shows on everything above it, so a shut row still says it
        for k in (0..t.nodes.len()).rev() {
            if let (Some(f), Some(p)) = (t.nodes[k].flag, t.nodes[k].parent) {
                t.nodes[p].flag = t.nodes[p].flag.max(Some(f));
            }
        }
        t
    }

    /// Subsystems by the part files' folders, the subassemblies, and the fasteners' ways out:
    /// what the exploded view moves together and how.
    fn explode_groups(&mut self, occ: &[OccRow], dir: Option<&Path>) {
        // files beside the assembly: by a stem's first word when others share it (dummy_d01)
        let mut words: Vec<String> = occ.iter().map(|o| folder_word(&o.file, dir)).collect();
        let mut first_words: HashMap<String, HashSet<&str>> = HashMap::new();
        for (o, w) in occ.iter().zip(&words) {
            if w.is_empty() {
                let stem = part_word(&o.file);
                if let Some((f, _)) = stem.split_once('_') {
                    first_words.entry(f.to_string()).or_default().insert(&o.file);
                }
            }
        }
        for (o, w) in occ.iter().zip(words.iter_mut()) {
            if w.is_empty()
                && let Some((f, _)) = part_word(&o.file).split_once('_')
                && first_words.get(f).is_some_and(|s| s.len() > 1)
            {
                *w = f.to_string();
            }
        }
        let mut groups: Vec<((usize, String), Vec<usize>)> = vec![];
        for (k, w) in words.iter().enumerate() {
            let g = group_label(w);
            match groups.iter_mut().find(|x| x.0.1 == g.1) {
                Some(x) => x.1.push(k),
                None => groups.push((g, vec![k])),
            }
        }
        groups.sort_by(|a, b| a.0.cmp(&b.0));
        let flat = groups.len() == 1;
        self.axis = occ
            .iter()
            .zip(&words)
            .map(|(o, w)| {
                HARDWARE
                    .contains(&w.as_str())
                    .then(|| if screw_like(&o.file) { -1.0 } else { 1.0 })
            })
            .collect();
        self.group = vec![0; occ.len()];
        for (g, (_, ks)) in groups.iter().enumerate() {
            for &k in ks {
                self.group[k] = if flat { k } else { g };
            }
        }
        let mut subs: Vec<&str> = vec![];
        self.sub = occ
            .iter()
            .map(|o| {
                let (inst, _) = o.path.split_once('.')?;
                Some(match subs.iter().position(|s| *s == inst) {
                    Some(u) => u,
                    None => {
                        subs.push(inst);
                        subs.len() - 1
                    }
                })
            })
            .collect();
    }

    #[allow(clippy::too_many_arguments)]
    fn push(
        &mut self,
        parent: Option<usize>,
        key: String,
        label: String,
        detail: String,
        kind: NodeKind,
        icon: &'static str,
        at: &str,
    ) -> usize {
        let depth = parent.map_or(0, |p| self.nodes[p].depth + 1);
        let k = self.nodes.len();
        self.by_key.insert(key.clone(), k);
        self.nodes.push(Node {
            key,
            label,
            detail,
            kind,
            icon,
            depth,
            parent,
            kids: vec![],
            occ: vec![],
            flag: None,
            ground: false,
            at: at.to_string(),
            hint: String::new(),
        });
        match parent {
            Some(p) => self.nodes[p].kids.push(k),
            None => self.roots.push(k),
        }
        k
    }

    /// One document's rows under `parent`: its Origin, its Relationships, what holds it in the
    /// document above, its components.
    fn doc(&mut self, cx: &Cx, parent: Option<usize>, owner: &str) {
        // the top's own document is the top's: nothing holds it
        let o = self.push(
            parent,
            format!("o:{owner}"),
            "Origin".into(),
            String::new(),
            NodeKind::Origin,
            "ucs",
            owner,
        );
        for (k, item) in crate::origin::ITEMS.into_iter().enumerate() {
            self.push(
                Some(o),
                format!("o:{owner}:{k}"),
                item.name().into(),
                String::new(),
                NodeKind::OriginItem(k),
                item.icon(),
                owner,
            );
        }
        // this file's own features, as its part browser lists them: Fusion's timeline beside
        // the components (a component of this file opens to its own share of them)
        if owner.is_empty()
            && let Some(Ok(feats)) = cx.feats.get(DOC)
            && !feats.is_empty()
        {
            let f = self.push(
                parent,
                format!("{DOC}>f:"),
                "Features".into(),
                String::new(),
                NodeKind::Feature,
                "pattern",
                owner,
            );
            let mut stack: Vec<usize> = vec![f];
            for r in super::fg::tree_rows(feats) {
                stack.truncate(r.depth + 1);
                let kind = r.feat.map(|k| feats[k].kind.as_str());
                let at = self.push(
                    stack.last().copied(),
                    format!("{DOC}>f:{}", r.key),
                    r.label.clone(),
                    kind.unwrap_or_default().to_string(),
                    NodeKind::Feature,
                    kind.map_or("pattern", super::panel::icon),
                    owner,
                );
                stack.push(at);
            }
        }
        // Relationships: by kind, problems first
        let mine: Vec<usize> = (0..cx.links.len())
            .filter(|&k| cx.links[k].owner == owner)
            .collect();
        if !mine.is_empty() {
            let r = self.push(
                parent,
                format!("r:{owner}"),
                "Relationships".into(),
                String::new(),
                NodeKind::Relationships,
                "relfolder",
                owner,
            );
            let mut kinds: Vec<((LinkFamily, &str), Vec<usize>)> = vec![];
            for &k in &mine {
                let l = &cx.links[k];
                let key = (l.family, l.kind.as_str());
                match kinds.iter_mut().find(|x| x.0 == key) {
                    Some(x) => x.1.push(k),
                    None => kinds.push((key, vec![k])),
                }
            }
            for x in &mut kinds {
                x.1.sort_by_key(|&k| std::cmp::Reverse(cx.link_flag[k]));
            }
            kinds.sort_by_key(|x| {
                (
                    std::cmp::Reverse(x.1.iter().map(|&k| cx.link_flag[k]).max().flatten()),
                    x.0.0,
                    std::cmp::Reverse(x.1.len()),
                )
            });
            for ((family, kind), ks) in kinds {
                let g = self.push(
                    Some(r),
                    format!("r:{owner}:{family:?}:{kind}"),
                    kind_label(family, kind),
                    String::new(),
                    NodeKind::LinkKind,
                    kind_icon(family, kind),
                    owner,
                );
                for k in ks {
                    self.link_row(cx, g, format!("l:{k}"), k, None);
                }
            }
        }
        if let Some(p) = parent.filter(|_| !owner.is_empty()) {
            self.held(cx, p, owner);
        }
        // components, in the order the file makes them; one statement's in a loop together
        let kids: Vec<&InstOut> = cx
            .insts
            .iter()
            .filter(|i| split_path(&i.path).0 == owner)
            .collect();
        let mut done: HashSet<usize> = HashSet::new();
        for (n, i) in kids.iter().enumerate() {
            if done.contains(&n) {
                continue;
            }
            let id = split_path(&i.path).1;
            let same: Vec<usize> = if i.sub || !id.contains('[') {
                vec![n]
            } else {
                (n..kids.len())
                    .filter(|&m| {
                        !kids[m].sub
                            && kids[m].file == i.file
                            && stem(split_path(&kids[m].path).1) == stem(id)
                    })
                    .collect()
            };
            done.extend(same.iter().copied());
            if same.len() > 1 {
                let p = self.push(
                    parent,
                    format!("p:{}", join(owner, stem(id))),
                    stem(id).into(),
                    type_label(&i.file),
                    NodeKind::Pattern,
                    "rect",
                    owner,
                );
                let mut all = vec![];
                for m in same {
                    let o = self.occ_row(cx, p, kids[m]);
                    all.extend(self.nodes[o].occ.clone());
                }
                self.nodes[p].occ = all;
            } else if i.sub {
                // a flexible one says so beside its file: the parent moves what it leaves free
                let word = part_word(&i.file);
                let detail = if i.flexible {
                    format!("{word} \u{b7} flexible")
                } else {
                    word
                };
                let s = self.push(
                    parent,
                    format!("s:{}", i.path),
                    id.into(),
                    detail,
                    NodeKind::Sub,
                    "subasm",
                    owner,
                );
                self.nodes[s].ground = i.ground;
                self.nodes[s].occ = (0..cx.occ.len())
                    .filter(|&k| under(&cx.occ[k].path, &i.path))
                    .collect();
                self.doc(cx, Some(s), &i.path);
            } else {
                self.occ_row(cx, parent.unwrap_or(usize::MAX), i);
            }
        }
    }

    /// A part occurrence's row, the relationships that hold it under it.
    fn occ_row(&mut self, cx: &Cx, parent: usize, i: &InstOut) -> usize {
        let parent = (parent != usize::MAX).then_some(parent);
        let (owner, id) = split_path(&i.path);
        // a part pinned to a version says which, and that a newer one is there
        let label = match forge_lang::pins::badge(&i.file) {
            Some((n, Some(m))) => format!("{} · v{n} · v{m} available", type_label(&i.file)),
            Some((n, None)) => format!("{} · v{n}", type_label(&i.file)),
            None => type_label(&i.file),
        };
        // a hosted part shared with this user as built geometry only: a lock, and the words
        let hint = cx
            .index
            .get(i.path.as_str())
            .and_then(|&k| cx.occ[k].restricted.clone());
        let restricted = hint.is_some();
        let label = if restricted {
            format!("{label} · {RESTRICTED_WORDS}")
        } else {
            label
        };
        let n = self.push(
            parent,
            i.path.clone(),
            id.into(),
            label,
            NodeKind::Occ,
            if restricted { "lock" } else { "part" },
            owner,
        );
        self.nodes[n].hint = hint.unwrap_or_default();
        self.nodes[n].ground = i.ground;
        if let Some(&k) = cx.index.get(i.path.as_str()) {
            self.nodes[n].occ = vec![k];
            self.home[k] = n;
        }
        self.nodes[n].flag = cx.flags.occ.get(&i.path).copied();
        if let Some(&k) = cx.index.get(i.path.as_str())
            && cx.occ[k].tooling
        {
            for (key, label, kind, icon) in [
                (
                    format!("{}>formed", i.path),
                    "Formed Part",
                    NodeKind::FormedPart,
                    "thicken",
                ),
                (format!("{}>mould", i.path), "Mould", NodeKind::Mould, "extrude"),
            ] {
                let b = self.push(Some(n), key, label.into(), String::new(), kind, icon, owner);
                self.nodes[b].occ = vec![k];
            }
        }
        self.held(cx, n, &i.path);
        // the file as the solve resolved it, which the features are read by
        let file = cx.index.get(i.path.as_str()).map(|&k| cx.occ[k].file.as_str());
        match file.and_then(|f| cx.feats.get(f)) {
            Some(Ok(feats)) => self.part_rows(n, &i.path, feats, owner),
            Some(Err(e)) => {
                let k = self.push(
                    Some(n),
                    format!("{}>f:", i.path),
                    "Features not read".into(),
                    e.clone(),
                    NodeKind::Feature,
                    "warning",
                    owner,
                );
                self.nodes[k].flag = Some(Flag::Warning);
            }
            None => {}
        }
        n
    }

    /// A part occurrence's own tree under its row, as the part's browser has it: its Origin,
    /// then its features in the order the file makes them, a loop's under its name.
    fn part_rows(&mut self, n: usize, path: &str, feats: &[super::fg::FeatRow], owner: &str) {
        let o = self.push(
            Some(n),
            format!("{path}>o"),
            "Origin".into(),
            String::new(),
            NodeKind::PartOrigin,
            "ucs",
            owner,
        );
        for (k, item) in crate::origin::ITEMS.into_iter().enumerate() {
            self.push(
                Some(o),
                format!("{path}>o:{k}"),
                item.name().into(),
                String::new(),
                NodeKind::PartOriginItem(k),
                item.icon(),
                owner,
            );
        }
        let mut stack: Vec<usize> = vec![n];
        for r in super::fg::tree_rows(feats) {
            stack.truncate(r.depth + 1);
            let kind = r.feat.map(|f| feats[f].kind.as_str());
            let at = self.push(
                stack.last().copied(),
                format!("{path}>f:{}", r.key),
                r.label.clone(),
                kind.unwrap_or_default().to_string(),
                NodeKind::Feature,
                kind.map_or("pattern", super::panel::icon),
                owner,
            );
            self.nodes[at].occ = self.nodes[n].occ.clone();
            stack.push(at);
        }
    }

    /// Under a component: the relationships that hold it, problems first.
    fn held(&mut self, cx: &Cx, n: usize, path: &str) {
        let mut ks: Vec<usize> = cx.holds.get(path).cloned().unwrap_or_default();
        ks.dedup();
        ks.sort_by_key(|&k| std::cmp::Reverse(cx.link_flag[k]));
        for k in ks {
            self.link_row(cx, n, format!("{path}>l:{k}"), k, Some(path));
        }
    }

    /// A relationship's row: its name, and what it ties (from a component, the other side).
    fn link_row(&mut self, cx: &Cx, parent: usize, key: String, k: usize, from: Option<&str>) -> usize {
        let l = &cx.links[k];
        let at = &self.nodes[parent].at.clone();
        let side = |s: &(String, String)| -> String {
            let p = seen_from(&s.0, at);
            match l.family {
                LinkFamily::Relation => format!("{p}.{}", s.1),
                _ => p.to_string(),
            }
        };
        let detail = match from {
            Some(me) => {
                let me_a = under(&l.a.0, me);
                let other = if me_a { &l.b } else { &l.a };
                format!("{} ({})", l.kind.replace('_', " "), side(other))
            }
            None if l.family == LinkFamily::FitRule => {
                format!("({}, {})", part_word(&l.a.0), part_word(&l.b.0))
            }
            None => format!("({}, {})", side(&l.a), side(&l.b)),
        };
        let n = self.push(
            Some(parent),
            key,
            l.id.clone(),
            detail,
            NodeKind::Link(k),
            kind_icon(l.family, &l.kind),
            &l.owner,
        );
        self.nodes[n].occ = cx.ends[k].clone();
        self.nodes[n].flag = cx.link_flag[k];
        n
    }

    pub fn find(&self, key: &str) -> Option<usize> {
        self.by_key.get(key).copied()
    }
}

/// What the browser is made from, once per build.
struct Cx<'a> {
    occ: &'a [OccRow],
    insts: &'a [InstOut],
    links: &'a [LinkOut],
    ends: &'a [Vec<usize>],
    link_flag: &'a [Option<Flag>],
    holds: &'a HashMap<String, Vec<usize>>,
    index: &'a HashMap<&'a str, usize>,
    flags: &'a Flags,
    feats: &'a HashMap<String, PartFeats>,
}

/// A part file's features as its browser lists them, or why they couldn't be read.
pub type PartFeats = Result<Vec<super::fg::FeatRow>, String>;

/// The occurrence and feature a feature row's key names: `<occurrence>>f:<feature>`.
pub fn feature_of(key: &str) -> Option<(&str, &str)> {
    key.split_once(">f:")
}

/// The top row's key.
pub const TOP: &str = "a:";

/// This file's own features, as `part_feats` holds them for the browser's Features folder.
pub const DOC: &str = "#doc";

fn join(owner: &str, id: &str) -> String {
    if owner.is_empty() {
        id.to_string()
    } else {
        format!("{owner}.{id}")
    }
}

#[derive(Default)]
pub struct AsmPanel {
    /// The assembly's URDF setups as last listed (the default first), and the file they were
    /// listed for (empty: list again, as after a setup is made or renamed).
    pub urdf_setups: Vec<String>,
    pub urdf_for: String,
    /// The document's wire harnesses, routed; each tube's placement (harness, segment,
    /// placement); the harnesses whose tubes are hidden; what the problems flag, by row key.
    pub harnesses: Vec<forge_lang::harness::HarnessOut>,
    pub harness_placed: Vec<(usize, crate::fg::HarnessPiece, usize)>,
    pub harness_hidden: HashSet<String>,
    pub harness_flags: HashMap<String, Flag>,
    pub occ: Vec<OccRow>,
    /// The browser's rows, made again when the solve or its problems change.
    pub tree: AsmTree,
    /// The assembly's folder: where its part files' folders are seen from.
    pub dir: Option<PathBuf>,
    /// Every occurrence and relationship through subassemblies, and what the issues flag.
    pub insts: Vec<InstOut>,
    pub links: Vec<LinkOut>,
    pub flags: Flags,
    /// Each top-level instance's pose: where a subassembly's origin is drawn.
    pub poses: Vec<(String, forge_math::Frame)>,
    pub joints: Vec<JointOut>,
    pub mobility: usize,
    pub bom: Vec<(String, usize)>,
    /// The BOM's lines, flat and top level (`bom::lines`).
    pub bom_lines: std::sync::Arc<[Vec<forge_lang::bom::Line>; 2]>,
    /// The columns and level the document asks for (`bom(..)`), else the default's.
    pub bom_spec: forge_lang::bom::Spec,
    /// The dialog's own choice, until it is saved to the document; None: the document's.
    pub bom_edit: Option<forge_lang::bom::Spec>,
    /// Replace Component, open on an occurrence.
    pub replacing: Option<super::asmreplace::ReplaceUi>,
    /// Assemble > Cut, open.
    pub cut_form: Option<super::asmcut::CutForm>,
    /// The document's saved exploded views, and the one the Explode window shows (None: the
    /// automatic one).
    pub explode_views: Vec<forge_lang::explode::View>,
    pub explode_view: Option<String>,
    /// The Explode window's next step: its direction (by `EXPLODE_DIRS`) and distance as typed.
    pub explode_dir: usize,
    pub explode_by: String,
    pub expects: Vec<ExpectOut>,
    /// The overlap check's counts once it ran: interferences, intended contacts.
    pub overlap: Option<(usize, usize)>,
    /// The overlap check is running.
    pub checking: bool,
    pub timings: String,
    /// The browser row chosen, by its key: an occurrence's path, or a row standing for several.
    pub selected: Option<String>,
    /// Hidden occurrences, by path: kept through a solve.
    pub hidden: HashSet<String>,
    /// Thermoformed occurrences whose mould is shown, by path.
    pub tooling: HashSet<String>,
    /// The same, by index: what the browser and the view read.
    hid: Vec<bool>,
    /// Only this row (and what's under it) shown.
    pub isolated: Option<String>,
    /// What an issue's Show picked out: occurrences, and joints or constraints by id.
    pub highlight: Vec<String>,
    pub highlight_items: Vec<String>,
    /// The chosen part's file and its anchors (or why not), when asked.
    pub anchors: Option<(String, Result<Vec<String>, String>)>,
    /// Browser rows opened: every row starts shut.
    pub expanded: HashSet<String>,
    /// The browser's filter, and which rows it keeps (made again when it changes).
    pub filter: String,
    kept: Option<(String, Vec<bool>)>,
    /// A row to scroll the browser to, once.
    pub reveal: Option<String>,
    /// Which lists are open in the dialogs (expects), once chosen.
    pub open: std::collections::HashMap<&'static str, bool>,
    /// A drive's slider value while it's moved, before it's let go.
    pub dragging: Option<(String, f64)>,
    /// How far apart the exploded view's asked to be: 0 home, 1 fully apart (the view follows).
    pub explode: f32,
    /// Trails from each exploded part's home.
    pub trails: bool,
    /// The grounded top-level instances: their group stays when exploding.
    pub grounded: Vec<String>,
    /// Subassemblies' origin items shown, by (subassembly, item).
    pub sub_origins: BTreeSet<(String, usize)>,
    /// The dialogs up: Drive (a relationship, by index), iProperties (an occurrence's path),
    /// Analyze Interference, the bill of materials, the explode controls.
    pub drive: Option<usize>,
    pub props: Option<String>,
    pub interference: bool,
    pub bom_open: bool,
    pub explode_open: bool,
    /// The authoring tool up: Place, Joint, Constrain, Pattern, Free Move or Free Rotate.
    pub tool: Option<super::asmtools::AsmTool>,
    /// What's under the pointer while a tool wants an origin (the host fills it each frame).
    pub hover: Option<super::asmtools::Hover>,
    /// Each part file's snap points, by its path as the solve names it (none yet: being found).
    pub snaps: HashMap<String, Result<std::sync::Arc<crate::snaps::PartSnaps>, String>>,
    /// Free Move's and Free Rotate's moves, by top-level instance: a world motion, not in the file.
    pub moved: std::collections::BTreeMap<String, forge_math::Frame>,
    /// The browser row last clicked, and when: a second click soon on it is a double click.
    pub last_click: Option<(String, f64)>,
    /// Each part file's features, by the file as the solve names it: read when one of its
    /// occurrences is first opened.
    pub part_feats: HashMap<String, PartFeats>,
    /// This file's own features (its bodies', its components' as `peg.shank`): what an
    /// in-file component's tree lists.
    pub doc_feats: Vec<super::fg::FeatRow>,
    /// Each body of this file and the features that made it.
    pub body_chains: Vec<(String, Vec<String>)>,
    /// A feature of an in-file component to edit in this file (Edit Feature), asked by an
    /// in-place edit: the host opens its dialog.
    pub host_edit: Option<String>,
    /// A part's feature edited in the assembly (Inventor's in-place edit).
    pub in_place: Option<super::asmpart::InPlace>,
    /// Where each relationship's two ends are, solved (`AsmOut::link_at`).
    pub link_at: Vec<[Option<forge_math::Frame>; 2]>,
    /// The relationships' glyphs in the view: which are off.
    pub glyphs: super::asmglyph::Glyphs,
    /// The relationship under the pointer, in the view or on its browser row.
    pub hover_link: Option<usize>,
    /// A drag's transient pose (asmdrag.rs): built in the file's place till kept or returned.
    pub posing: super::asmdrag::Posing,
    /// Where each interference is and the faces it touches (`fg query F interference`), once
    /// asked: none while it's found.
    pub located: Option<Option<Result<Vec<Located>, String>>>,
}

/// Each side of a clash, as Measure's two selections are drawn.
const SIDE_INK: [egui::Color32; 2] = [
    egui::Color32::from_rgb(0xF0, 0x90, 0x30),
    egui::Color32::from_rgb(0x40, 0xC8, 0x90),
];

/// A clash found by Locate: its pair, volume, centre and box (world, mm), the faces of each
/// part it touches by name, and those faces as the view's marks (placement, face, which side).
#[derive(Clone, Debug, PartialEq)]
pub struct Located {
    pub a: String,
    pub b: String,
    pub volume: f64,
    pub centre: [f64; 3],
    pub lo: [f64; 3],
    pub hi: [f64; 3],
    pub faces_a: Vec<String>,
    pub faces_b: Vec<String>,
    pub marks: Vec<(u32, u32, bool)>,
}

/// Whether `path` is the row `key` or under it.
pub fn under(path: &str, key: &str) -> bool {
    path == key || path.starts_with(&format!("{key}.")) || path.starts_with(&format!("{key}["))
}

/// A browser row's eye: all shown, some, or none.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Eye {
    Shown,
    Some,
    Hidden,
}

impl AsmPanel {
    /// Whether occurrence `k` is (in) a grounded instance.
    pub fn grounded(&self, k: usize) -> bool {
        self.grounded.iter().any(|g| under(&self.occ[k].path, g))
    }

    /// The solve's occurrences alone.
    pub fn set_occ(&mut self, occ: Vec<OccRow>, dir: Option<PathBuf>) {
        let (insts, links, flags) = (self.insts.clone(), self.links.clone(), self.flags.clone());
        self.set_structure(occ, dir, insts, links, flags);
    }

    /// The solve's occurrences, relationships and problems: the browser made again if they
    /// changed, what was hidden kept.
    pub fn set_structure(
        &mut self,
        occ: Vec<OccRow>,
        dir: Option<PathBuf>,
        insts: Vec<InstOut>,
        links: Vec<LinkOut>,
        flags: Flags,
    ) {
        if occ != self.occ
            || dir != self.dir
            || insts != self.insts
            || links != self.links
            || flags != self.flags
            || self.tree.home.len() != occ.len()
        {
            self.tree = AsmTree::build_full(&occ, dir.as_deref(), &insts, &links, &flags, &self.part_feats);
            self.tree.harness_rows(&self.harnesses, &self.harness_flags);
            self.tree.urdf_rows(&self.urdf_setups);
            self.occ = occ;
            self.dir = dir;
            self.insts = insts;
            self.links = links;
            self.flags = flags;
            self.kept = None;
            if self
                .selected
                .as_ref()
                .is_some_and(|k| self.tree.find(k).is_none())
            {
                self.selected = None;
            }
            if self
                .isolated
                .as_ref()
                .is_some_and(|k| self.tree.find(k).is_none())
            {
                self.isolated = None;
            }
            if self.drive.is_some_and(|k| k >= self.links.len()) {
                self.drive = None;
            }
        }
        self.sync();
    }

    /// A relationship's Joint or Constrain dialog, filled from its statement.
    pub fn edit_link(&mut self, source: &str, id: &str) -> Result<(), String> {
        let mut f = super::asmtools::LinkForm::edit(source, id).ok_or(format!(
            "{id}: made in a loop or a call; edit its statement in the file"
        ))?;
        // each end's occurrence: the longest path its reference starts with
        for p in f.picks.iter_mut().flatten() {
            p.occ = self
                .insts
                .iter()
                .map(|i| i.path.as_str())
                .filter(|i| p.reference.starts_with(&format!("{i}.")))
                .max_by_key(|i| i.len())
                .unwrap_or_default()
                .to_string();
        }
        self.tool = Some(super::asmtools::AsmTool::Link(Box::new(f)));
        self.drive = None;
        self.in_place = None;
        Ok(())
    }

    /// A Relationships row's eye: its glyphs' in the view (the folder all of them, a kind's
    /// row its kind, a relationship's its own); None for other rows.
    pub fn glyph_eye(&self, node: usize) -> Option<Eye> {
        let n = &self.tree.nodes[node];
        let g = &self.glyphs;
        let one = |l: usize| {
            let lk = &self.links[l];
            super::asmglyph::drawn(lk) && g.shown(lk)
        };
        let drawn = |l: usize| super::asmglyph::drawn(&self.links[l]);
        match n.kind {
            NodeKind::Relationships => Some(if g.hidden { Eye::Hidden } else { Eye::Shown }),
            NodeKind::LinkKind => {
                let ls: Vec<usize> = n
                    .kids
                    .iter()
                    .filter_map(|&c| match self.tree.nodes[c].kind {
                        NodeKind::Link(l) => Some(l),
                        _ => None,
                    })
                    .filter(|&l| drawn(l))
                    .collect();
                let on = ls.iter().filter(|&&l| one(l)).count();
                (!ls.is_empty()).then_some(match on {
                    0 => Eye::Hidden,
                    x if x == ls.len() => Eye::Shown,
                    _ => Eye::Some,
                })
            }
            NodeKind::Link(l) if drawn(l) => Some(if one(l) { Eye::Shown } else { Eye::Hidden }),
            _ => None,
        }
    }

    pub fn flip_glyph_eye(&mut self, node: usize) {
        let n = self.tree.nodes[node].clone();
        match n.kind {
            NodeKind::Relationships => self.glyphs.hidden = !self.glyphs.hidden,
            NodeKind::LinkKind => {
                if let Some(l) = n.kids.iter().find_map(|&c| match self.tree.nodes[c].kind {
                    NodeKind::Link(l) => Some(l),
                    _ => None,
                }) {
                    let lk = self.links[l].clone();
                    self.glyphs.flip_kind(lk.family, &lk.kind);
                    // a kind turned on shows each of its own again
                    if !self
                        .glyphs
                        .kinds_off
                        .contains(&super::asmglyph::kind_key(lk.family, &lk.kind))
                    {
                        for &c in &n.kids {
                            if let NodeKind::Link(l) = self.tree.nodes[c].kind {
                                let k = super::asmglyph::link_key(&self.links[l]);
                                self.glyphs.off.remove(&k);
                            }
                        }
                    }
                }
            }
            NodeKind::Link(l) => {
                let lk = self.links[l].clone();
                self.glyphs.flip_link(&lk);
            }
            _ => {}
        }
    }

    /// The browser made again from what it was made of (a part's features read since).
    pub fn remake_tree(&mut self) {
        self.tree = AsmTree::build_full(
            &self.occ,
            self.dir.as_deref(),
            &self.insts,
            &self.links,
            &self.flags,
            &self.part_feats,
        );
        self.tree.harness_rows(&self.harnesses, &self.harness_flags);
        self.tree.urdf_rows(&self.urdf_setups);
        self.kept = None;
    }

    /// The assembly's URDF setups (`shell::urdf::setups_of`), listed for the assembly at `file`:
    /// the browser's rows for them made again when they changed. `urdf_for` empty lists again.
    pub fn set_urdf_setups(&mut self, file: &str, setups: Vec<String>) {
        self.urdf_for = file.to_string();
        if setups != self.urdf_setups {
            self.urdf_setups = setups;
            self.remake_tree();
        }
    }

    /// The routed harnesses and their problems: the browser's Harness branch made again when
    /// they changed.
    pub fn set_harnesses(
        &mut self,
        hs: Vec<forge_lang::harness::HarnessOut>,
        placed: Vec<(usize, crate::fg::HarnessPiece, usize)>,
        issues: &[super::fg::Issue],
    ) {
        self.harness_placed = placed;
        let flags = harness_flags(&hs, issues);
        let same = |a: &forge_lang::harness::HarnessOut, b: &forge_lang::harness::HarnessOut| {
            a.id == b.id && a.connectors == b.connectors && a.segments == b.segments && a.wires == b.wires
        };
        if hs.len() != self.harnesses.len()
            || hs.iter().zip(&self.harnesses).any(|(a, b)| !same(a, b))
            || flags != self.harness_flags
        {
            self.harnesses = hs;
            self.harness_flags = flags;
            self.remake_tree();
        } else {
            self.harnesses = hs;
        }
    }

    /// The pieces a selected harness row lights: a segment's wires and sleeve, a wire, a
    /// harness's all; by (harness, piece).
    pub fn harness_lit(&self) -> Vec<(usize, crate::fg::HarnessPiece)> {
        use crate::fg::HarnessPiece as P;
        let Some(key) = self.selected.as_deref().and_then(|k| k.strip_prefix("h:")) else {
            return vec![];
        };
        let mut out = vec![];
        for (h, ho) in self.harnesses.iter().enumerate() {
            let Some(rest) = key.strip_prefix(ho.id.as_str()) else {
                continue;
            };
            let wire = |n: &str| ho.wires.iter().position(|w| w.name == n);
            let parts: Vec<&str> = rest.trim_start_matches(':').split(':').collect();
            match parts.as_slice() {
                [""] => {
                    out.extend((0..ho.wires.len()).map(|k| (h, P::Wire(k))));
                    out.extend((0..ho.segments.len()).map(|k| (h, P::Sleeve(k))));
                }
                ["s", name] => {
                    if let Some(k) = ho.segments.iter().position(|s| s.name == *name) {
                        out.push((h, P::Sleeve(k)));
                        out.extend(
                            ho.segments[k]
                                .wires
                                .iter()
                                .filter_map(|w| wire(w))
                                .map(|w| (h, P::Wire(w))),
                        );
                    }
                }
                ["s", _, w] | ["w", w] => out.extend(wire(w).map(|k| (h, P::Wire(k)))),
                _ => {}
            }
        }
        out
    }

    /// A covered segment's row (`h:<harness>:s:<segment>`): its harness and segment.
    pub fn covered_row(&self, key: &str) -> Option<(String, String)> {
        let rest = key.strip_prefix("h:")?;
        self.harnesses.iter().find_map(|h| {
            let seg = rest.strip_prefix(h.id.as_str())?.strip_prefix(":s:")?;
            h.segments
                .iter()
                .any(|s| s.name == seg && s.covering.is_some())
                .then(|| (h.id.clone(), seg.to_string()))
        })
    }

    /// Whether a covered segment's sleeve is hidden (its row's eye), by harness and segment.
    pub fn sleeve_hidden(&self, h: &str, seg: &str) -> bool {
        self.harness_hidden.contains(&format!("{h}:s:{seg}"))
    }

    fn sync(&mut self) {
        self.hid = self.occ.iter().map(|o| self.hidden.contains(&o.path)).collect();
    }

    /// The occurrences a row (or an occurrence path, or a path an issue names) stands for.
    pub fn occ_of(&self, key: &str) -> Vec<usize> {
        match self.tree.find(key) {
            Some(n) => self.tree.nodes[n].occ.clone(),
            None => (0..self.occ.len())
                .filter(|&k| under(&self.occ[k].path, key))
                .collect(),
        }
    }

    /// Hides (or shows) everything a row stands for.
    pub fn set_hidden(&mut self, key: &str, hide: bool) {
        for k in self.occ_of(key) {
            let p = self.occ[k].path.clone();
            if hide {
                self.hidden.insert(p);
            } else {
                self.hidden.remove(&p);
            }
        }
        self.sync();
    }

    /// What's hidden, isolated and selected: the view's state, for a look at it.
    pub fn clone_view(&self) -> (HashSet<String>, Option<String>, Option<String>) {
        (self.hidden.clone(), self.isolated.clone(), self.selected.clone())
    }

    pub fn show_all(&mut self) {
        self.hidden.clear();
        self.isolated = None;
        self.sync();
    }

    pub fn eye(&self, node: usize) -> Eye {
        let occ = &self.tree.nodes[node].occ;
        let hidden = occ
            .iter()
            .filter(|&&k| self.hid.get(k).copied().unwrap_or(false))
            .count();
        match hidden {
            0 => Eye::Shown,
            h if h == occ.len() => Eye::Hidden,
            _ => Eye::Some,
        }
    }

    /// The row's eye clicked: all hidden if any was shown, else all shown.
    pub fn flip_eye(&mut self, key: &str) {
        let hide = self.tree.find(key).is_none_or(|n| self.eye(n) != Eye::Hidden);
        self.set_hidden(key, hide);
    }

    /// Which occurrences are drawn: not hidden, and inside what's isolated.
    pub fn shown_mask(&self) -> Vec<bool> {
        let mut m: Vec<bool> = (0..self.occ.len())
            .map(|k| !self.hid.get(k).copied().unwrap_or(false))
            .collect();
        if let Some(i) = &self.isolated {
            let mut inside = vec![false; m.len()];
            for k in self.occ_of(i) {
                inside[k] = true;
            }
            for (a, b) in m.iter_mut().zip(inside) {
                *a &= b;
            }
        }
        m
    }

    pub fn picked_mask(&self) -> Vec<bool> {
        let mut m = vec![false; self.occ.len()];
        if let Some(s) = &self.selected {
            for k in self.occ_of(s) {
                m[k] = true;
            }
        }
        m
    }

    /// Whether the occurrence at `path` is drawn.
    pub fn shown(&self, path: &str) -> bool {
        let Some(k) = self.occ.iter().position(|o| o.path == path) else {
            return false;
        };
        self.shown_mask()[k]
    }

    pub fn picked(&self, path: &str) -> bool {
        self.selected
            .as_ref()
            .is_some_and(|k| self.occ_of(k).iter().any(|&i| self.occ[i].path == path))
    }

    pub fn flagged(&self, path: &str) -> bool {
        self.highlight.iter().any(|h| under(path, h))
    }

    /// An occurrence chosen in the view: chosen here too, its row opened to and scrolled to.
    pub fn reveal_occ(&mut self, k: Option<usize>) {
        let Some(k) = k else {
            self.selected = None;
            return;
        };
        let path = self.occ[k].path.clone();
        let mut at = self.tree.home.get(k).copied().filter(|&n| n != usize::MAX);
        let key = at.map_or(path.clone(), |n| self.tree.nodes[n].key.clone());
        while let Some(n) = at {
            at = self.tree.nodes[n].parent;
            if let Some(p) = at {
                if self.tree.nodes[p].kind == NodeKind::Top {
                    self.expanded.remove(TOP);
                } else {
                    self.expanded.insert(self.tree.nodes[p].key.clone());
                }
            }
        }
        self.selected = Some(key.clone());
        self.reveal = Some(key);
    }

    /// Which rows the filter keeps: those it finds and every row above them.
    fn kept(&mut self) -> Option<&Vec<bool>> {
        let f = self.filter.trim().to_lowercase();
        if f.is_empty() {
            return None;
        }
        if self.kept.as_ref().is_none_or(|k| k.0 != f) {
            let n = &self.tree.nodes;
            let mut keep: Vec<bool> = n
                .iter()
                .map(|x| x.label.to_lowercase().contains(&f) || x.detail.to_lowercase().contains(&f))
                .collect();
            // kids come after their parents: up from the leaves
            for k in (0..n.len()).rev() {
                if keep[k]
                    && let Some(p) = n[k].parent
                {
                    keep[p] = true;
                }
            }
            self.kept = Some((f, keep));
        }
        self.kept.as_ref().map(|k| &k.1)
    }

    /// The browser's rows in order, each with whether it's open: what's opened, and with a
    /// filter what holds a row it finds (a row it finds itself stays as it was).
    pub fn rows(&mut self) -> Vec<(usize, bool)> {
        let keep = self.kept().cloned();
        let f = self.filter.trim().to_lowercase();
        let mut out = vec![];
        let mut stack: Vec<usize> = self.tree.roots.iter().rev().copied().collect();
        while let Some(k) = stack.pop() {
            if keep.as_ref().is_some_and(|m| !m[k]) {
                continue;
            }
            let n = &self.tree.nodes[k];
            let found_under = keep
                .as_ref()
                .is_some_and(|m| n.kids.iter().any(|&c| m[c]) && !n.label.to_lowercase().contains(&f));
            // the top starts open: its key in `expanded` shuts it
            let open = !n.kids.is_empty()
                && (found_under || self.expanded.contains(&n.key) != (n.kind == NodeKind::Top));
            out.push((k, open));
            if open {
                stack.extend(n.kids.iter().rev());
            }
        }
        out
    }

    /// An origin row's state: an item's on or off; a folder's all, some or none.
    pub fn origin_eye(&self, n: usize, top: &[bool; 7]) -> Eye {
        let node = &self.tree.nodes[n];
        let on = |k: usize| {
            if node.at.is_empty() {
                top[k]
            } else {
                self.sub_origins.contains(&(node.at.clone(), k))
            }
        };
        let ks: Vec<usize> = match node.kind {
            NodeKind::OriginItem(k) => vec![k],
            _ => (0..7).collect(),
        };
        match ks.iter().filter(|&&k| on(k)).count() {
            0 => Eye::Hidden,
            c if c == ks.len() => Eye::Shown,
            _ => Eye::Some,
        }
    }

    /// The pose of a subassembly occurrence, when it's a top-level one.
    pub fn pose_of(&self, sub: &str) -> Option<forge_math::Frame> {
        self.poses.iter().find(|p| p.0 == sub).map(|p| p.1)
    }

    /// A relationship's id as issues name it: inside its subassembly, by its path.
    pub fn link_name(&self, k: usize) -> String {
        let l = &self.links[k];
        join(&l.owner, &l.id)
    }

    /// The joint as solved, when the top document writes it.
    /// The freedoms an occurrence has left: none grounded, its joints' free ones when held by
    /// joints, all six when nothing holds it.
    pub fn dof(&self, occ: &str) -> usize {
        let top = occ.split('.').next().unwrap_or(occ);
        if self.grounded.iter().any(|g| g == top) {
            return 0;
        }
        let held: Vec<&LinkOut> = self
            .links
            .iter()
            .filter(|l| l.owner.is_empty() && !l.suppressed)
            .filter(|l| matches!(l.family, LinkFamily::Joint | LinkFamily::Constraint))
            .filter(|l| under(&l.a.0, top) || under(&l.b.0, top))
            .collect();
        if held.is_empty() {
            return 6;
        }
        held.iter()
            .filter_map(|l| self.joints.iter().find(|j| j.id == l.id))
            .map(|j| j.free)
            .min()
            .unwrap_or(0)
    }

    pub fn joint_of(&self, k: usize) -> Option<&JointOut> {
        let l = &self.links[k];
        if !l.owner.is_empty() {
            return None;
        }
        self.joints.iter().find(|j| j.id == l.id)
    }
}

/// What the issues flag, Inventor's way: a sick relationship red or yellow, two parts that
/// interfere yellow.
pub fn issue_flags(issues: &[super::fg::Issue]) -> Flags {
    fn marks(issue: &AsmIssue, owner: &str, occ: &mut Vec<String>, items: &mut Vec<(String, String)>) {
        let mut item = |id: &str| items.push((owner.to_string(), id.to_string()));
        match issue {
            AsmIssue::Interference { a, b, .. } | AsmIssue::ShallowEngagement { a, b, .. } => {
                occ.push(join(owner, a));
                occ.push(join(owner, b));
            }
            AsmIssue::Conflict { items: is, .. } | AsmIssue::NotConverged { items: is, .. } => {
                for i in is {
                    item(&i.id);
                }
            }
            AsmIssue::Redundant { item: i, .. } => item(&i.id),
            AsmIssue::BrokenAnchor { item: i, .. }
            | AsmIssue::WrongReference { item: i, .. }
            | AsmIssue::SelfLink { item: i } => item(i),
            AsmIssue::LimitViolated { joint, .. } | AsmIssue::BadFreedom { joint, .. } => item(joint),
            AsmIssue::BadRelation { relation } => item(relation),
            AsmIssue::Inside { path, issue } => marks(issue, &join(owner, path), occ, items),
            AsmIssue::AtPastLimit { limit } => marks(limit, owner, occ, items),
            _ => {}
        }
    }
    let mut f = Flags::default();
    for is in issues {
        let Some(ai) = &is.asm else { continue };
        let flag = if is.severity == Severity::Error {
            Flag::Error
        } else {
            Flag::Warning
        };
        let (mut occ, mut items) = (vec![], vec![]);
        marks(ai, "", &mut occ, &mut items);
        for o in occ {
            let e = f.occ.entry(o).or_insert(flag);
            *e = (*e).max(flag);
        }
        for i in items {
            let e = f.links.entry(i).or_insert(flag);
            *e = (*e).max(flag);
        }
    }
    f
}

/// The harness rows a problem flags, by key: a bend's segment, a kink's or a missing path's wire.
pub fn harness_flags(
    hs: &[forge_lang::harness::HarnessOut],
    issues: &[super::fg::Issue],
) -> HashMap<String, Flag> {
    use forge_lang::harness::HarnessProblem as P;
    let mut out: HashMap<String, Flag> = HashMap::new();
    for is in issues {
        let Some(AsmIssue::Harness(p)) = &is.asm else {
            continue;
        };
        let flag = if is.severity == Severity::Error {
            Flag::Error
        } else {
            Flag::Warning
        };
        let key = match p {
            P::BendTooTight { harness, segment, .. } | P::SegmentEmpty { harness, segment } => {
                format!("h:{harness}:s:{segment}")
            }
            P::KinkAtNode { harness, wire, .. }
            | P::NoPath { harness, wire, .. }
            | P::PathBroken { harness, wire, .. } => format!("h:{harness}:w:{wire}"),
            P::PinUnknown {
                harness, connector, ..
            }
            | P::NoExitNode { harness, connector } => {
                format!("h:{harness}:c:{connector}")
            }
            P::BrokenRef { harness, .. } => format!("h:{harness}"),
            _ => continue,
        };
        if hs.iter().any(|h| key.starts_with(&format!("h:{}", h.id))) && !matches!(p, P::SegmentEmpty { .. })
        {
            let e = out.entry(key).or_insert(flag);
            *e = (*e).max(flag);
        }
    }
    out
}

impl AsmTree {
    /// The Harness branch under the top: each harness, its connectors, its segments (the wires
    /// through each beneath it) and its wires.
    /// The assembly's URDF setups, under the top, after its own rows: each its file's name, and
    /// "URDF" (the default's "URDF · default").
    pub fn urdf_rows(&mut self, setups: &[String]) {
        let Some(&top) = self.roots.first() else { return };
        for (k, f) in setups.iter().enumerate() {
            let name = Path::new(f)
                .file_name()
                .map_or_else(|| f.clone(), |n| n.to_string_lossy().into_owned());
            let detail = if k == 0 && name.ends_with(forge_lang::urdf::SETUP_SUFFIX) {
                "URDF · default"
            } else {
                "URDF"
            };
            self.push(
                Some(top),
                format!("u:{f}"),
                name,
                detail.into(),
                NodeKind::UrdfSetup,
                "urdf",
                "",
            );
        }
    }

    pub fn harness_rows(&mut self, hs: &[forge_lang::harness::HarnessOut], flags: &HashMap<String, Flag>) {
        let Some(&top) = self.roots.first() else { return };
        let mm = |x: f64| super::fg::short((x * 10.0).round() / 10.0);
        for h in hs {
            let base = format!("h:{}", h.id);
            let routed = h.wires.iter().filter(|w| w.routed.is_some()).count();
            let detail = if routed == h.wires.len() {
                format!("{} wires", h.wires.len())
            } else {
                format!("{routed} of {} wires routed", h.wires.len())
            };
            let hn = self.push(
                Some(top),
                base.clone(),
                h.id.clone(),
                detail,
                NodeKind::Harness,
                "harness",
                "",
            );
            let folder = |t: &mut AsmTree, k: &str, label: &str, n: usize| {
                t.push(
                    Some(hn),
                    format!("{base}:{k}"),
                    label.into(),
                    n.to_string(),
                    NodeKind::HarnessItem,
                    "open",
                    "",
                )
            };
            let cf = folder(self, "c", "Connectors", h.connectors.len());
            for c in &h.connectors {
                self.push(
                    Some(cf),
                    format!("{base}:c:{}", c.name),
                    c.name.clone(),
                    format!("{} · {} pins", c.face, c.pins.len()),
                    NodeKind::HarnessItem,
                    "connector",
                    "",
                );
            }
            let sf = folder(self, "s", "Segments", h.segments.len());
            for sg in &h.segments {
                let sk = format!("{base}:s:{}", sg.name);
                let n = self.push(
                    Some(sf),
                    sk.clone(),
                    sg.name.clone(),
                    match &sg.covering {
                        Some(c) => format!("{c} · Ø{} · R{} · {} mm", mm(sg.d), mm(sg.r_min), mm(sg.length)),
                        None => format!("Ø{} · R{} · {} mm", mm(sg.d), mm(sg.r_min), mm(sg.length)),
                    },
                    NodeKind::HarnessItem,
                    "sweep",
                    "",
                );
                for w in &sg.wires {
                    self.push(
                        Some(n),
                        format!("{sk}:{w}"),
                        w.clone(),
                        String::new(),
                        NodeKind::HarnessItem,
                        "wire",
                        "",
                    );
                }
            }
            let tf = folder(self, "t", "Wire types", h.types.len());
            for ty in &h.types {
                let g = |k: &str| ty.get(k).to_string();
                let size = if !g("awg").is_empty() {
                    format!("{} AWG", g("awg"))
                } else if !g("mm2").is_empty() {
                    format!("{} mm²", g("mm2"))
                } else {
                    format!("Ø{}", g("od"))
                };
                let detail = [size, g("conductor"), g("insulation"), g("spec")]
                    .into_iter()
                    .filter(|x| !x.is_empty())
                    .collect::<Vec<_>>()
                    .join(" · ");
                self.push(
                    Some(tf),
                    format!("{base}:t:{}", ty.name),
                    ty.name.clone(),
                    detail,
                    NodeKind::HarnessItem,
                    "wire",
                    "",
                );
            }
            let wf = folder(self, "w", "Wires", h.wires.len());
            for w in &h.wires {
                let detail = match &w.routed {
                    Some(o) => format!(
                        "{} · {} › {} · {} · {} mm",
                        w.colour,
                        w.from,
                        w.to,
                        w.ty,
                        mm(o.length)
                    ),
                    None => format!("{} · {} › {} · not routed", w.colour, w.from, w.to),
                };
                self.push(
                    Some(wf),
                    format!("{base}:w:{}", w.name),
                    w.name.clone(),
                    detail,
                    NodeKind::HarnessItem,
                    "wire",
                    "",
                );
            }
            for (k, f) in flags {
                if let Some(&n) = self.by_key.get(k) {
                    self.nodes[n].flag = self.nodes[n].flag.max(Some(*f));
                }
            }
            // a problem shows on the rows above it
            for k in (hn..self.nodes.len()).rev() {
                if let (Some(f), Some(p)) = (self.nodes[k].flag, self.nodes[k].parent) {
                    self.nodes[p].flag = self.nodes[p].flag.max(Some(f));
                }
            }
        }
    }
}

/// What an assembly issue names, to highlight: occurrences and items.
pub fn named(issue: &AsmIssue) -> (Vec<String>, Vec<String>) {
    match issue {
        AsmIssue::Interference { a, b, .. } | AsmIssue::ShallowEngagement { a, b, .. } => {
            (vec![a.clone(), b.clone()], vec![])
        }
        AsmIssue::IntendedContact { a, b, by } => (vec![a.clone(), b.clone()], vec![by.clone()]),
        AsmIssue::Conflict { items, .. } => (vec![], items.iter().map(|i| i.id.clone()).collect()),
        AsmIssue::Redundant { item, implied_by, .. } => (
            vec![],
            std::iter::once(item.id.clone())
                .chain(implied_by.iter().map(|i| i.id.clone()))
                .collect(),
        ),
        AsmIssue::NotConverged { items, .. } => (vec![], items.iter().map(|i| i.id.clone()).collect()),
        AsmIssue::BrokenAnchor { item, .. }
        | AsmIssue::WrongReference { item, .. }
        | AsmIssue::SelfLink { item } => (vec![], vec![item.clone()]),
        AsmIssue::LimitViolated { joint, .. } | AsmIssue::BadFreedom { joint, .. } => {
            (vec![], vec![joint.clone()])
        }
        AsmIssue::Inside { path, issue } => {
            let (occ, items) = named(issue);
            (occ.into_iter().map(|o| format!("{path}.{o}")).collect(), items)
        }
        _ => (vec![], vec![]),
    }
}

/// What a browser row's right-click menu asks.
enum MenuAct {
    Visibility(String),
    /// The occurrence's file, in a tab.
    Open(String),
    Isolate(String),
    Props(String),
    Drive(usize),
    Expand(String),
    /// An edit to the file: ground, suppress, delete.
    Ops(Vec<Op>),
    /// Another occurrence of this one's file.
    Again(String),
    Pattern(String),
    /// A relationship's dialog, filled from its statement.
    Edit(String),
    /// A part's feature, edited in the assembly.
    InPlace(String),
    /// A placed call of a component of this file: its params (Edit Occurrence).
    Occurrence(String),
    /// Move to Own File, Bring Into This File, Make Component.
    Refactor(forge_lang::refactor::Refactor),
    /// Replace Component: the occurrence and its file.
    Replace(String, String),
    /// A URDF setup of the assembly: one by its file (opened, the URDF environment on it), or a
    /// new one (None).
    Urdf(Option<String>),
}

const TOOLBAR_H: f32 = 34.0;
const INDENT: f32 = 14.0;
const WARN: Color32 = Color32::from_rgb(0xE0, 0xA0, 0x30);

/// A dialog's frame, as the feature dialogs have it.
pub(super) fn dialog_frame(t: &super::theme::Theme) -> egui::Frame {
    super::theme::panel_frame(t)
}

/// A dialog's title row with its close box: true when closed. The body under it gets the design
/// system's spacing, so the controls egui lays out don't touch.
pub(super) fn dialog_head(
    ui: &mut Ui,
    t: &super::theme::Theme,
    icon: &str,
    title: &str,
    name: &str,
    places: &mut Vec<(String, Rect)>,
) -> bool {
    ui.spacing_mut().item_spacing = vec2(super::theme::S2, super::theme::S1);
    let w = ui.available_width();
    let (head, _) = ui.allocate_exact_size(vec2(w, super::theme::TITLE_ROW_H), Sense::hover());
    icons::draw(
        ui.painter(),
        pos2(head.left(), head.center().y - 10.0),
        20.0,
        icon,
        1.5,
        t.ink,
    );
    ui.painter().text(
        pos2(head.left() + 28.0, head.center().y),
        Align2::LEFT_CENTER,
        title,
        super::theme::title(),
        t.ink,
    );
    let x = Rect::from_center_size(pos2(head.right() - 10.0, head.center().y), vec2(20.0, 20.0));
    let r = ui.interact(x, ui.scope_id().with(("close", name)), Sense::click());
    if r.hovered() {
        ui.painter().rect_filled(x, super::theme::R1, t.hover);
    }
    icons::draw(
        ui.painter(),
        x.left_top() + vec2(2.0, 2.0),
        16.0,
        "close",
        1.5,
        if r.hovered() { t.ink } else { t.ink2 },
    );
    places.push((format!("{name}:close"), x));
    // Esc, given to this dialog this frame (`escape_to`): its ×, as if clicked
    let escaped =
        ui.ctx().data(|d| d.get_temp::<String>(egui::Id::unique(ESCAPED))) == Some(name.to_string());
    r.clicked() || escaped
}

const ESCAPED: &str = "dialog-escaped";

/// Esc backs out of the dialog headed `name` (`dialog_head`'s): its × this frame.
pub(super) fn escape_to(ctx: &egui::Context, name: &str) {
    ctx.data_mut(|d| d.insert_temp(egui::Id::unique(ESCAPED), name.to_string()));
}

/// The frame's start: no Esc given to a dialog yet.
pub(super) fn escape_clear(ctx: &egui::Context) {
    ctx.data_mut(|d| d.remove::<String>(egui::Id::unique(ESCAPED)));
}

impl Shell {
    /// The assembly's Model browser, in the side panel's place: a filter and Show all above its rows.
    pub(super) fn asm_tree(&mut self, ui: &mut Ui, area: Rect) {
        let Some(mut fg) = self.fg.take() else { return };
        let source = fg.source.clone();
        let doc_path = fg.path.clone();
        let doc_path = doc_path.as_str();
        let mut pending: Vec<FgAct> = Vec::new();
        let Some(a) = &mut fg.asm else {
            self.fg = Some(fg);
            return;
        };
        // its URDF setups, listed again when the file is another or they changed
        if !fg.path.is_empty() && a.urdf_for != fg.path {
            let setups = super::urdf::setups_of(&fg.path);
            a.set_urdf_setups(&fg.path, setups);
        }
        let t = self.theme;
        let mut places: Vec<(String, Rect)> = Vec::new();
        let mut changed = false;
        // the filter, and Show all while anything's hidden or isolated
        let bar = Rect::from_min_size(area.min, vec2(area.width(), TOOLBAR_H));
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(bar.shrink2(vec2(8.0, 5.0))));
        child.horizontal(|ui| {
            let hiding = a.isolated.is_some() || !a.hidden.is_empty();
            let w = ui.available_width() - if hiding { 74.0 } else { 0.0 };
            let r = ui.add(
                egui::TextEdit::singleline(&mut a.filter)
                    .id(egui::Id::unique("asm-filter"))
                    .font(sans(12.0))
                    .hint_text("Filter")
                    .desired_width(w),
            );
            places.push(("asm:filter".into(), r.rect));
            if hiding && Self::fg_button(ui, "Show all", "asm:treeshowall".into(), &mut places) {
                a.show_all();
                changed = true;
            }
        });
        ui.painter()
            .hline(area.x_range(), bar.bottom() - 0.5, Stroke::new(1.0, t.line));
        let list = Rect::from_min_max(pos2(area.left(), bar.bottom()), area.max);
        let rows = a.rows();
        let mut chosen = None;
        let mut toggle = None;
        let mut eye = None;
        let mut menu: Option<MenuAct> = None;
        let mut row_hover: Option<usize> = None;
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(list));
        let mut scroll = egui::ScrollArea::vertical()
            .id_salt("fg-asm-tree")
            .auto_shrink([false, false]);
        if let Some(k) = a.reveal.take()
            && let Some(i) = rows.iter().position(|&(n, _)| a.tree.nodes[n].key == k)
        {
            let y = (i as f32 * super::ROW_H - list.height() * 0.4).max(0.0);
            scroll = scroll.vertical_scroll_offset(y);
        }
        // a second click on the same row soon after the first: a double click, however egui
        // counted it
        let last = std::cell::Cell::new(a.last_click.take());
        let second = |key: &str, now: f64| {
            let was = last.take();
            let double = was.as_ref().is_some_and(|(k, t)| k == key && now - t < 0.5);
            last.set(if double {
                None
            } else {
                Some((key.to_string(), now))
            });
            double
        };
        let shown_mask = a.isolated.as_ref().map(|_| a.shown_mask());
        let top_origin = self.origin_shown;
        let top_name = self.name.clone();
        scroll.show_rows(&mut child, super::ROW_H, rows.len(), |ui, range| {
            for &(k, open) in &rows[range] {
                let n = &a.tree.nodes[k];
                let (r, resp) = ui.allocate_exact_size(vec2(list.width(), super::ROW_H), Sense::click());
                let on = a.selected.as_deref() == Some(n.key.as_str());
                resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::TreeItem, true, on, &n.label));
                let resp = if n.hint.is_empty() {
                    resp
                } else {
                    resp.on_hover_text(&n.hint)
                };
                let p = ui.painter();
                // a relationship lit in the view lights its rows too
                let lit = matches!(n.kind, NodeKind::Link(l) if a.hover_link == Some(l));
                if on {
                    p.rect_filled(r, 0.0, t.on);
                    p.rect_filled(Rect::from_min_size(r.min, vec2(2.0, super::ROW_H)), 0.0, t.focus);
                } else if resp.hovered() || lit {
                    p.rect_filled(r, 0.0, t.hover);
                }
                if lit {
                    p.rect_filled(
                        Rect::from_min_size(r.min, vec2(2.0, super::ROW_H)),
                        0.0,
                        Color32::from_rgb(0x40, 0x9E, 0xF2),
                    );
                }
                let x = r.left() + 10.0 + n.depth as f32 * INDENT;
                // a part's own tree is read when its row first opens
                if !n.kids.is_empty() || n.kind == NodeKind::Occ {
                    let arrow = Rect::from_center_size(pos2(x, r.center().y), vec2(16.0, super::ROW_H));
                    let ar = ui.interact(arrow, ui.scope_id().with(("asm-open", &n.key)), Sense::click());
                    super::fg::disclosure(
                        ui.painter(),
                        arrow.center(),
                        open,
                        if ar.hovered() { t.ink } else { t.ink2 },
                    );
                    if ar.clicked() {
                        toggle = Some((n.key.clone(), open));
                    }
                    places.push((format!("asm:open:{}", n.key), arrow));
                }
                let origin = matches!(n.kind, NodeKind::Origin | NodeKind::OriginItem(_));
                let has_eye = origin
                    || (n.kind == NodeKind::HarnessItem && a.covered_row(&n.key).is_some())
                    || matches!(
                        n.kind,
                        NodeKind::Top
                            | NodeKind::Occ
                            | NodeKind::Pattern
                            | NodeKind::Sub
                            | NodeKind::FormedPart
                            | NodeKind::Mould
                            | NodeKind::Harness
                    );
                // a relationship row's eye is its glyph's in the view
                let glyph_eye = a.glyph_eye(k);
                let mould_of = |n: &Node| n.key.trim_end_matches(">mould").to_string();
                let state = if origin {
                    a.origin_eye(k, &top_origin)
                } else if n.kind == NodeKind::HarnessItem && a.covered_row(&n.key).is_some() {
                    if a.covered_row(&n.key)
                        .is_some_and(|(h, sg)| a.sleeve_hidden(&h, &sg))
                    {
                        Eye::Hidden
                    } else {
                        Eye::Shown
                    }
                } else if n.kind == NodeKind::Harness {
                    if a.harness_hidden.contains(n.key.trim_start_matches("h:")) {
                        Eye::Hidden
                    } else {
                        Eye::Shown
                    }
                } else if n.kind == NodeKind::Mould {
                    if a.tooling.contains(&mould_of(n)) && a.eye(k) != Eye::Hidden {
                        Eye::Shown
                    } else {
                        Eye::Hidden
                    }
                } else if has_eye {
                    a.eye(k)
                } else {
                    glyph_eye.unwrap_or(Eye::Shown)
                };
                let isolated_out =
                    !origin && has_eye && shown_mask.as_ref().is_some_and(|m| n.occ.iter().all(|&o| !m[o]));
                let off = match n.kind {
                    NodeKind::Link(l) => a.links[l].suppressed,
                    NodeKind::Occ | NodeKind::Sub => a.insts.iter().any(|i| i.path == n.key && i.suppressed),
                    _ => false,
                };
                let dim = (has_eye && !origin && state == Eye::Hidden) || isolated_out || off;
                let flag_ink = match n.flag {
                    Some(Flag::Error) => Some(t.error),
                    Some(Flag::Warning) => Some(WARN),
                    None => None,
                };
                let ink = if dim {
                    t.ink2.gamma_multiply(0.55)
                } else if on {
                    t.on_ink
                } else if n.flag == Some(Flag::Error) {
                    t.error
                } else {
                    t.ink
                };
                // the row's icon: its kind's, an origin item in its own colour, red or yellow if sick
                let ix = x + 9.0;
                let icon_ink = match n.kind {
                    NodeKind::OriginItem(i) => {
                        let c = crate::origin::ITEMS[i].colour();
                        Color32::from_rgb((c >> 16) as u8, (c >> 8) as u8, c as u8)
                    }
                    _ => flag_ink.unwrap_or(if dim { t.ink2.gamma_multiply(0.55) } else { t.ink2 }),
                };
                icons::draw(
                    ui.painter(),
                    pos2(ix, r.center().y - 8.0),
                    16.0,
                    n.icon,
                    1.25,
                    icon_ink,
                );
                if let Some(c) = flag_ink {
                    let at = pos2(ix + 14.0, r.center().y + 5.0);
                    ui.painter().circle_filled(at, 4.5, c);
                    ui.painter()
                        .text(at, Align2::CENTER_CENTER, "!", medium(8.0), Color32::BLACK);
                }
                if n.ground {
                    icons::draw(
                        ui.painter(),
                        pos2(ix - 2.0, r.center().y - 1.0),
                        11.0,
                        "pin",
                        1.5,
                        t.focus,
                    );
                }
                let font = match n.kind {
                    NodeKind::Top | NodeKind::Origin | NodeKind::Relationships => medium(13.0),
                    _ if on => medium(13.0),
                    _ => sans(13.0),
                };
                let lx = ix + 22.0;
                let label = if n.kind == NodeKind::Top && !top_name.is_empty() {
                    top_name.clone()
                } else {
                    n.label.clone()
                };
                let g = ui.fonts_mut(|f| f.layout_no_wrap(label, font, ink));
                let gw = g.size().x;
                ui.painter()
                    .galley(pos2(lx, r.center().y - g.size().y * 0.5), g, ink);
                // a count after a folder's, a kind's or a pattern's name
                let count = match n.kind {
                    NodeKind::Pattern => format!("×{}", n.kids.len()),
                    NodeKind::LinkKind => n.kids.len().to_string(),
                    NodeKind::Relationships => n
                        .kids
                        .iter()
                        .map(|&c| a.tree.nodes[c].kids.len())
                        .sum::<usize>()
                        .to_string(),
                    _ => String::new(),
                };
                let eye_r = Rect::from_center_size(pos2(r.right() - 16.0, r.center().y), vec2(20.0, 20.0));
                let mut used = lx + gw;
                if !count.is_empty() {
                    let c = ui.painter().text(
                        pos2(used + 6.0, r.center().y),
                        Align2::LEFT_CENTER,
                        count,
                        sans(11.0),
                        t.ink2,
                    );
                    used = c.right();
                }
                // the detail where it fits, cut at its start if it doesn't
                let has_eye = has_eye || glyph_eye.is_some();
                let room = (if has_eye { eye_r.left() } else { r.right() - 8.0 }) - 6.0 - (used + 10.0);
                if !n.detail.is_empty() && room > 30.0 {
                    let mut d = n.detail.clone();
                    let wide = |s: &str, ui: &mut Ui| {
                        ui.fonts_mut(|f| f.layout_no_wrap(s.to_string(), sans(11.0), t.ink2))
                            .size()
                            .x
                    };
                    while wide(&d, ui) > room && d.chars().count() > 2 {
                        d = format!("…{}", d.chars().skip(2).collect::<String>());
                    }
                    ui.painter().text(
                        pos2(used + 10.0 + room, r.center().y),
                        Align2::RIGHT_CENTER,
                        d,
                        sans(11.0),
                        t.ink2,
                    );
                }
                let mut eye_hit = false;
                if has_eye {
                    let er = ui.interact(eye_r, ui.scope_id().with(("asm-eye", &n.key)), Sense::click());
                    let tip = match (glyph_eye.is_some(), state == Eye::Hidden) {
                        (true, true) => "Show in the view",
                        (true, false) => "Hide in the view",
                        (false, true) => "Show",
                        (false, false) => "Hide",
                    };
                    let er = er.on_hover_text(tip);
                    let eink = match state {
                        _ if er.hovered() => t.ink,
                        Eye::Shown => t.ink2,
                        Eye::Some => t.ink2.gamma_multiply(0.7),
                        Eye::Hidden => t.ink2.gamma_multiply(0.5),
                    };
                    icons::draw(
                        ui.painter(),
                        pos2(eye_r.left() + 2.0, eye_r.top() + 2.0),
                        16.0,
                        if state == Eye::Hidden { "hide" } else { "eye" },
                        1.25,
                        eink,
                    );
                    places.push((format!("asm:eye:{}", n.key), eye_r));
                    eye_hit = er.clicked();
                }
                // a relationship's row lights it in the view
                if let NodeKind::Link(l) = n.kind
                    && resp.hovered()
                {
                    row_hover = Some(l);
                }
                // what Inventor shows on hover: the file, what a relationship ties
                let resp = resp.on_hover_ui_at_pointer(|ui| {
                    ui.set_max_width(360.0);
                    Self::asm_row_tip(ui, &t, a, k);
                });
                resp.context_menu(|ui| {
                    ui.set_min_width(150.0);
                    let mut item = |ui: &mut Ui, label: &str, name: &str| {
                        let b = ui.button(egui::RichText::new(label).font(sans(12.0)));
                        places.push((format!("asm:menu:{name}"), b.rect));
                        b.clicked()
                    };
                    match n.kind {
                        // the assembly's own: a URDF setup of it (research/export/urdf-editor.md)
                        NodeKind::Top => {
                            if item(ui, "New URDF Setup", "urdf-new") {
                                menu = Some(MenuAct::Urdf(None));
                                ui.close();
                            }
                        }
                        NodeKind::UrdfSetup => {
                            if item(ui, "Open in URDF", "urdf-open") {
                                menu = Some(MenuAct::Urdf(n.key.strip_prefix("u:").map(String::from)));
                                ui.close();
                            }
                        }
                        NodeKind::HarnessItem if n.kids.is_empty() => {
                            if item(ui, "Properties…", "props") {
                                menu = Some(MenuAct::Props(n.key.clone()));
                                ui.close();
                            }
                        }
                        NodeKind::Occ | NodeKind::Pattern | NodeKind::Sub => {
                            let vis = if state == Eye::Hidden {
                                "Show"
                            } else {
                                "Visibility off"
                            };
                            if item(ui, vis, "hide") {
                                menu = Some(MenuAct::Visibility(n.key.clone()));
                                ui.close();
                            }
                            let iso = a.isolated.as_deref() == Some(n.key.as_str());
                            if item(ui, if iso { "Undo Isolate" } else { "Isolate" }, "isolate") {
                                menu = Some(MenuAct::Isolate(n.key.clone()));
                                ui.close();
                            }
                            if n.kind == NodeKind::Occ && item(ui, "iProperties…", "props") {
                                menu = Some(MenuAct::Props(n.key.clone()));
                                ui.close();
                            }
                            // its part (or subassembly) in a tab of its own
                            if n.kind != NodeKind::Pattern && item(ui, "Open", "open") {
                                menu = Some(MenuAct::Open(n.key.clone()));
                                ui.close();
                            }
                            // a call of a component of this file: its own params
                            let call = a
                                .insts
                                .iter()
                                .any(|i| i.path == n.key && i.file.starts_with('#') && i.file.contains('('));
                            if n.kind == NodeKind::Occ && call && item(ui, "Edit Occurrence…", "edit-feature")
                            {
                                menu = Some(MenuAct::Occurrence(n.key.clone()));
                                ui.close();
                            }
                            // between this file and others: a component's own file, or back
                            if n.kind == NodeKind::Occ
                                && let Some(i) =
                                    a.insts.iter().find(|i| i.path == n.key && !i.path.contains('.'))
                            {
                                use forge_lang::refactor::Refactor;
                                let own = i.file.strip_prefix('#');
                                match own {
                                    Some(c) if c.contains('(') && !c.contains('/') => {
                                        let def = c.split('(').next().unwrap_or(c).to_string();
                                        if item(ui, "Move to Own File", "subasm") {
                                            menu = Some(MenuAct::Refactor(Refactor::ExtractComponent {
                                                file: format!("{def}.fg"),
                                                component: def,
                                            }));
                                            ui.close();
                                        }
                                    }
                                    Some(b)
                                        if !b.contains('(')
                                            && !b.contains('/')
                                            && i.file != forge_lang::asm::ROOT =>
                                    {
                                        let chain = a
                                            .body_chains
                                            .iter()
                                            .find(|c| c.0 == b)
                                            .map_or_else(|| vec![b.to_string()], |c| c.1.clone());
                                        if item(ui, "Make Component", "part") {
                                            menu = Some(MenuAct::Refactor(Refactor::MakeComponent {
                                                statements: chain,
                                                name: format!("{b}_part"),
                                            }));
                                            ui.close();
                                        }
                                    }
                                    None if i.file.ends_with(".fg") && !i.file.contains('|') => {
                                        let stem = std::path::Path::new(&i.file)
                                            .file_stem()
                                            .map_or_else(String::new, |s| s.to_string_lossy().to_string());
                                        if item(ui, "Bring Into This File", "folder") {
                                            menu = Some(MenuAct::Refactor(Refactor::InlineComponent {
                                                file: i.file.clone(),
                                                name: stem,
                                            }));
                                            ui.close();
                                        }
                                    }
                                    _ => {}
                                }
                            }
                            // a top-level subassembly: placed rigid, or solved here with its joints free
                            if n.kind == NodeKind::Sub
                                && let Some(i) = n
                                    .key
                                    .strip_prefix("s:")
                                    .and_then(|k| a.insts.iter().find(|i| i.path == k && !k.contains('.')))
                            {
                                ui.separator();
                                let label = if i.flexible { "Make Rigid" } else { "Make Flexible" };
                                if item(ui, label, "jrevolute") {
                                    menu = Some(MenuAct::Ops(vec![Op::SetArg {
                                        id: i.path.clone(),
                                        arg: "flexible".into(),
                                        text: (!i.flexible).to_string(),
                                    }]));
                                    ui.close();
                                }
                            }
                            // what the file says of a top-level component
                            if let Some(i) = a.insts.iter().find(|i| i.path == n.key && !i.path.contains('.'))
                            {
                                ui.separator();
                                let id = i.path.clone();
                                let ground = if i.ground { "Unground" } else { "Ground" };
                                if item(ui, ground, "ground") {
                                    menu =
                                        Some(MenuAct::Ops(vec![super::asmtools::ground_op(&id, !i.ground)]));
                                    ui.close();
                                }
                                let sup = if i.suppressed { "Unsuppress" } else { "Suppress" };
                                if item(ui, sup, "suppress") {
                                    menu = Some(MenuAct::Ops(super::asmtools::suppress_ops(
                                        a,
                                        &id,
                                        !i.suppressed,
                                    )));
                                    ui.close();
                                }
                                if item(ui, "Place again", "again") {
                                    menu = Some(MenuAct::Again(id.clone()));
                                    ui.close();
                                }
                                if !i.sub && item(ui, "Pattern…", "pattern") {
                                    menu = Some(MenuAct::Pattern(id.clone()));
                                    ui.close();
                                }
                                if !i.sub && i.file.ends_with(".fg") && item(ui, "Replace…", "replaceface")
                                {
                                    menu = Some(MenuAct::Replace(id.clone(), i.file.clone()));
                                    ui.close();
                                }
                                if item(ui, "Delete", "delete") {
                                    menu = Some(MenuAct::Ops(super::asmtools::delete_ops(a, &id)));
                                    ui.close();
                                }
                            }
                        }
                        NodeKind::Link(l) => {
                            let lk = &a.links[l];
                            let top = lk.owner.is_empty()
                                && matches!(
                                    lk.family,
                                    LinkFamily::Joint | LinkFamily::Constraint | LinkFamily::Relation
                                );
                            if top && item(ui, "Edit…", "edit") {
                                menu = Some(MenuAct::Edit(lk.id.clone()));
                                ui.close();
                            }
                            if item(ui, "Drive…", "drive") {
                                menu = Some(MenuAct::Drive(l));
                                ui.close();
                            }
                            if top && lk.family != LinkFamily::Relation {
                                let sup = if lk.suppressed { "Unsuppress" } else { "Suppress" };
                                if item(ui, sup, "suppress") {
                                    menu = Some(MenuAct::Ops(vec![super::asmtools::suppress_op(
                                        &lk.id,
                                        !lk.suppressed,
                                    )]));
                                    ui.close();
                                }
                            }
                            if lk.owner.is_empty() && item(ui, "Delete", "delete") {
                                let mut ops = vec![Op::DeleteFeature { id: lk.id.clone() }];
                                ops.extend(
                                    a.links
                                        .iter()
                                        .filter(|r| r.owner.is_empty() && r.family == LinkFamily::Relation)
                                        .filter(|r| r.a.0 == lk.id || r.b.0 == lk.id)
                                        .map(|r| Op::DeleteFeature { id: r.id.clone() }),
                                );
                                menu = Some(MenuAct::Ops(ops));
                                ui.close();
                            }
                        }
                        NodeKind::Feature if item(ui, "Edit Feature", "edit-feature") => {
                            menu = Some(MenuAct::InPlace(n.key.clone()));
                            ui.close();
                        }
                        _ => {}
                    }
                    if !n.kids.is_empty() && item(ui, if open { "Collapse" } else { "Expand" }, "expand") {
                        menu = Some(MenuAct::Expand(n.key.clone()));
                        ui.close();
                    }
                });
                if eye_hit {
                    eye = Some(k);
                } else if resp.double_clicked() || (resp.clicked() && second(&n.key, ui.input(|i| i.time))) {
                    match n.kind {
                        // Inventor's: a relationship's own dialog, filled; one in a subassembly drives
                        NodeKind::Link(l)
                            if a.links[l].owner.is_empty() && a.links[l].family != LinkFamily::Fit =>
                        {
                            menu = Some(MenuAct::Edit(a.links[l].id.clone()))
                        }
                        NodeKind::Link(l) => menu = Some(MenuAct::Drive(l)),
                        NodeKind::UrdfSetup => {
                            menu = Some(MenuAct::Urdf(n.key.strip_prefix("u:").map(String::from)))
                        }
                        NodeKind::Occ => menu = Some(MenuAct::Props(n.key.clone())),
                        NodeKind::HarnessItem if n.kids.is_empty() => {
                            menu = Some(MenuAct::Props(n.key.clone()))
                        }
                        // Inventor's: a part's feature edited where it sits in the assembly
                        NodeKind::Feature if feature_of(&n.key).is_some_and(|(_, f)| !f.is_empty()) => {
                            menu = Some(MenuAct::InPlace(n.key.clone()))
                        }
                        _ if !n.kids.is_empty() => {
                            toggle = Some((n.key.clone(), a.expanded.contains(&n.key)));
                        }
                        _ => {}
                    }
                } else if resp.clicked() {
                    chosen = Some(n.key.clone());
                }
                places.push((format!("asm:row:{}", n.key), r));
            }
        });
        a.last_click = last.take();
        a.glyphs.row = row_hover;
        // opened or shut: the row's key in or out (the top's means shut)
        if let Some((k, _)) = toggle
            && !a.expanded.remove(&k)
        {
            a.read_part(&k);
            a.expanded.insert(k);
        }
        if let Some(k) = eye {
            let n = &a.tree.nodes[k];
            match n.kind {
                NodeKind::Relationships | NodeKind::LinkKind | NodeKind::Link(_) => a.flip_glyph_eye(k),
                NodeKind::Origin | NodeKind::OriginItem(_) => {
                    let ks: Vec<usize> = match n.kind {
                        NodeKind::OriginItem(i) => vec![i],
                        _ => (0..7).collect(),
                    };
                    let turn_on = a.origin_eye(k, &self.origin_shown) == Eye::Hidden;
                    let at = n.at.clone();
                    for i in ks {
                        if at.is_empty() {
                            self.origin_shown[i] = turn_on;
                        } else if turn_on {
                            a.sub_origins.insert((at.clone(), i));
                        } else {
                            a.sub_origins.remove(&(at.clone(), i));
                        }
                    }
                }
                NodeKind::Mould => {
                    let p = n.key.trim_end_matches(">mould").to_string();
                    if !a.tooling.remove(&p) {
                        a.tooling.insert(p);
                    }
                }
                NodeKind::FormedPart => {
                    let p = n.key.trim_end_matches(">formed").to_string();
                    a.flip_eye(&p);
                }
                NodeKind::HarnessItem => {
                    if let Some((h, sg)) = a.covered_row(&n.key) {
                        let k = format!("{h}:s:{sg}");
                        if !a.harness_hidden.remove(&k) {
                            a.harness_hidden.insert(k);
                        }
                    }
                }
                NodeKind::Harness => {
                    let h = n.key.trim_start_matches("h:").to_string();
                    if !a.harness_hidden.remove(&h) {
                        a.harness_hidden.insert(h);
                    }
                }
                _ => {
                    let key = n.key.clone();
                    a.flip_eye(&key);
                }
            }
            changed = true;
        }
        match menu {
            Some(MenuAct::Visibility(k)) => {
                a.flip_eye(&k);
                changed = true;
            }
            Some(MenuAct::Open(k)) => {
                let file = a
                    .occ
                    .iter()
                    .find(|o| o.path == k || o.path.starts_with(&format!("{k}.")))
                    .map(|o| o.file.clone());
                let sub = a.insts.iter().find(|i| i.path == k).map(|i| i.file.clone());
                // a component of this file is this file; a subassembly file's, that file
                let f = sub.or(file).filter(|f| !f.starts_with('#'));
                let f = f.map(|f| {
                    f.split_once("|#")
                        .map_or(f.clone(), |(owner, _)| owner.to_string())
                });
                if let Some(f) = f {
                    let at = a.dir.as_ref().map_or_else(|| f.clone().into(), |d| d.join(&f));
                    pending.push(FgAct::OpenFile(at.to_string_lossy().into_owned()));
                }
            }
            Some(MenuAct::Isolate(k)) => {
                a.isolated = if a.isolated.as_deref() == Some(k.as_str()) {
                    None
                } else {
                    Some(k)
                };
                changed = true;
            }
            Some(MenuAct::Props(k)) => {
                a.props = Some(k.clone());
                a.anchors = None;
                a.selected = Some(k);
                changed = true;
            }
            Some(MenuAct::Drive(l)) => a.drive = Some(l),
            Some(MenuAct::Ops(ops)) => pending.push(FgAct::AsmOps(ops)),
            Some(MenuAct::Occurrence(id)) => pending.push(FgAct::EditFeature(id)),
            Some(MenuAct::Refactor(r)) => pending.push(FgAct::Refactor(r)),
            Some(MenuAct::Replace(id, file)) => {
                a.replacing = Some(super::asmreplace::ReplaceUi::new(&id, &file, doc_path));
            }
            Some(MenuAct::Urdf(None)) => self.out.push(super::Action::NewUrdfSetup),
            Some(MenuAct::Urdf(Some(f))) => pending.push(FgAct::OpenFile(f)),
            Some(MenuAct::Again(id)) => {
                let file = a
                    .insts
                    .iter()
                    .find(|i| i.path == id)
                    .map(|i| i.file.clone())
                    .unwrap_or_default();
                pending.push(FgAct::AsmPlace { file, like: Some(id) });
            }
            Some(MenuAct::Pattern(id)) => {
                a.tool = Some(super::asmtools::AsmTool::Pattern(super::asmtools::PatternForm {
                    inst: id,
                    count: "3".into(),
                    spacing: "50".into(),
                    dir: 0,
                }));
            }
            Some(MenuAct::Edit(id)) => {
                if let Err(e) = a.edit_link(&source, &id) {
                    self.status = e;
                }
            }
            Some(MenuAct::InPlace(k)) => match a.edit_in_place(&k) {
                // a component of this file: its feature's own Edit Feature, in this file
                Ok(()) if a.host_edit.is_some() => {
                    pending.extend(a.host_edit.take().map(FgAct::EditFeature));
                }
                Ok(()) => {
                    a.tool = None;
                    a.drive = None;
                    changed = true;
                    self.status = format!("Editing in place: {}", k.replace(">f:", " › "));
                }
                Err(e) => self.status = e,
            },
            Some(MenuAct::Expand(k)) if !a.expanded.remove(&k) => {
                a.read_part(&k);
                a.expanded.insert(k);
            }
            Some(MenuAct::Expand(_)) => {}
            None => {}
        }
        if let Some(k) = chosen {
            a.selected = if a.selected.as_deref() == Some(k.as_str()) {
                None
            } else {
                Some(k)
            };
            a.anchors = None;
            changed = true;
        }
        if changed {
            fg.out.push(FgAct::AsmShow);
        }
        fg.out.extend(pending);
        self.places.extend(places);
        self.fg = Some(fg);
    }

    /// A row's hover: an occurrence's file and how it's held, what a relationship ties.
    fn asm_row_tip(ui: &mut Ui, t: &super::theme::Theme, a: &AsmPanel, k: usize) {
        let n = &a.tree.nodes[k];
        let line = |ui: &mut Ui, s: String, c: Color32| {
            ui.label(egui::RichText::new(s).font(sans(12.0)).color(c));
        };
        match n.kind {
            NodeKind::Occ | NodeKind::Sub => {
                let file = a
                    .insts
                    .iter()
                    .find(|i| i.path == n.key || format!("s:{}", i.path) == n.key)
                    .map(|i| i.file.clone())
                    .or_else(|| n.occ.first().map(|&o| a.occ[o].file.clone()))
                    .unwrap_or_default();
                line(ui, n.key.trim_start_matches("s:").to_string(), t.ink);
                line(ui, file, t.ink2);
                let held = n
                    .kids
                    .iter()
                    .filter(|&&c| matches!(a.tree.nodes[c].kind, NodeKind::Link(_)))
                    .count();
                let mut s = format!("held by {held} relationship{}", if held == 1 { "" } else { "s" });
                if n.ground {
                    s.push_str(" · grounded");
                }
                line(ui, s, t.ink2);
            }
            NodeKind::Link(l) => {
                let lk = &a.links[l];
                line(
                    ui,
                    format!("{} · {}", a.link_name(l), lk.kind.replace('_', " ")),
                    t.ink,
                );
                for s in [&lk.a, &lk.b] {
                    let text = if s.1.is_empty() {
                        s.0.clone()
                    } else {
                        format!("{} · {}", s.0, s.1)
                    };
                    ui.label(egui::RichText::new(text).font(mono(11.0)).color(t.ink2));
                }
                if let Some(j) = a.joint_of(l) {
                    line(ui, joint_values(j), t.ink2);
                }
            }
            NodeKind::Pattern => line(ui, format!("{} × {}", n.kids.len(), n.detail), t.ink2),
            _ => {
                ui.label(egui::RichText::new(&n.label).font(sans(12.0)).color(t.ink));
            }
        }
    }

    /// The assembly's dialogs: Drive, iProperties, Analyze Interference, the bill of materials,
    /// the explode controls.
    pub(super) fn asm_windows(&mut self, ctx: &egui::Context) {
        let Some(mut fg) = self.fg.take() else { return };
        let t = self.theme;
        let v = self.view_rect;
        let mut places: Vec<(String, Rect)> = Vec::new();
        let mut out: Vec<FgAct> = Vec::new();
        let mut blocks: Vec<Rect> = Vec::new();
        let feats = fg.feats.clone();
        let issues = fg.issues.clone();
        let source = fg.source.clone();
        if let Some(a) = &mut fg.asm {
            // the joints and constraints in the view; the one under the pointer lights its parts
            let hit = self.asm_link_glyphs(ctx, a);
            let lit = hit.hover.or(a.glyphs.row);
            if lit != a.hover_link {
                a.hover_link = lit;
                out.push(FgAct::AsmShow);
            }
            if let Some(l) = hit.click.or(hit.double) {
                let key = a.link_row_key(l);
                let lk = &a.links[l];
                for open in [
                    format!("r:{}", lk.owner),
                    format!("r:{}:{:?}:{}", lk.owner, lk.family, lk.kind),
                ] {
                    a.expanded.insert(open);
                }
                a.selected = Some(key.clone());
                a.reveal = Some(key);
                out.push(FgAct::AsmShow);
            }
            if let Some(l) = hit.double {
                let id = a.links[l].id.clone();
                if a.links[l].owner.is_empty() {
                    if let Err(e) = a.edit_link(&source, &id) {
                        self.status = e;
                    }
                } else {
                    a.drive = Some(l);
                }
            }
            if a.drive.is_some() {
                blocks.extend(Self::drive_window(ctx, &t, v, a, &feats, &mut out, &mut places));
            }
            if a.props.is_some() {
                blocks.extend(Self::props_window(ctx, &t, v, a, &mut out, &mut places));
            }
            if a.interference {
                blocks.extend(Self::interference_window(
                    ctx,
                    &t,
                    v,
                    a,
                    &issues,
                    &mut out,
                    &mut places,
                ));
            }
            if a.bom_open {
                let mut export = None;
                blocks.extend(Self::bom_window(
                    ctx,
                    &t,
                    v,
                    a,
                    &mut out,
                    &mut places,
                    &mut export,
                ));
                if let Some(xlsx) = export {
                    self.offer = Some(bom_offer(a, xlsx, &self.name, Some(fg.path.as_str())));
                }
            }
            if a.explode_open {
                blocks.extend(Self::explode_window(ctx, &t, v, a, &mut out, &mut places));
            }
            if a.in_place.is_some() {
                blocks.extend(Self::in_place_window(ctx, &t, v, a, &mut out, &mut places));
            }
            if a.cut_form.is_some() {
                let taken: Vec<String> = fg.feats.iter().map(|f| f.id.clone()).collect();
                blocks.extend(Self::cut_window(ctx, &t, v, a, &taken, &mut out, &mut places));
            }
            if a.replacing.is_some() {
                blocks.extend(Self::replace_window(
                    ctx,
                    &t,
                    v,
                    a,
                    (&fg.source, &fg.path),
                    &mut out,
                    &mut places,
                ));
            }
        }
        self.view_blocks.extend(blocks);
        self.places.extend(places);
        fg.out.extend(out);
        self.fg = Some(fg);
        self.asm_tool_window(ctx);
    }

    pub(super) fn window<'a>(
        title: &'a str,
        id: &str,
        t: &super::theme::Theme,
        at: egui::Pos2,
        w: f32,
    ) -> egui::Window<'a> {
        egui::Window::new(title)
            .id(egui::Id::unique(("asm-window", id)))
            .title_bar(false)
            .collapsible(false)
            .resizable(false)
            .movable(true)
            .fade_in(false)
            .default_pos(at)
            .min_width(w)
            .max_width(w)
            .frame(dialog_frame(t))
    }

    fn drive_window(
        ctx: &egui::Context,
        t: &super::theme::Theme,
        v: Rect,
        a: &mut AsmPanel,
        feats: &[super::fg::FeatRow],
        out: &mut Vec<FgAct>,
        places: &mut Vec<(String, Rect)>,
    ) -> Option<Rect> {
        let l = a.drive?;
        let link = a.links.get(l)?.clone();
        let mut close = false;
        let r = Self::window("Drive", "drive", t, pos2(v.left() + 16.0, v.top() + 56.0), 340.0).show_placed(
            ctx,
            places,
            |ui, places| {
                close = dialog_head(
                    ui,
                    t,
                    kind_icon(link.family, &link.kind),
                    "Drive",
                    "asm:drive",
                    places,
                );
                ui.label(
                    egui::RichText::new(format!("{} · {}", a.link_name(l), link.kind.replace('_', " ")))
                        .font(medium(12.0))
                        .color(t.ink),
                );
                ui.label(
                    egui::RichText::new(format!("{}  ·  {}", link.a.0, link.b.0))
                        .font(mono(11.0))
                        .color(t.ink2),
                );
                let joint = a.joint_of(l).cloned();
                if let Some(j) = &joint {
                    ui.label(
                        egui::RichText::new(joint_values(j))
                            .font(sans(11.0))
                            .color(t.ink2),
                    );
                }
                // the joint's dimensions a param drives, each a slider
                let drives: Vec<(String, forge_lang::error::ParamKey, f64, forge_lang::values::Dim)> = feats
                    .iter()
                    .filter(|f| link.owner.is_empty() && f.id == link.id)
                    .flat_map(|f| &f.dims)
                    .filter_map(|d| match &d.from {
                        From::Driving(k) => Some((d.what.clone(), k.clone(), d.value, d.dim)),
                        _ => None,
                    })
                    .collect();
                if drives.is_empty() {
                    ui.add_space(4.0);
                    ui.label(
                        egui::RichText::new(if link.family == LinkFamily::Joint && link.owner.is_empty() {
                            "No param drives this joint: give it one (turn: a) to drive it here."
                        } else if link.family == LinkFamily::Joint {
                            "Driven from inside its subassembly: open that file to drive it."
                        } else {
                            "Only a joint's values can be driven."
                        })
                        .font(sans(12.0))
                        .color(t.ink2),
                    );
                }
                for (what, key, value, dim) in drives {
                    let angle = dim == forge_lang::values::Dim::Angle;
                    let (lo, hi) = joint
                        .as_ref()
                        .and_then(|j| j.limits.iter().find(|x| x.0 == what))
                        .map(|x| {
                            if angle {
                                (x.1.to_degrees(), x.2.to_degrees())
                            } else {
                                (x.1, x.2)
                            }
                        })
                        .unwrap_or(if angle {
                            (-180.0, 180.0)
                        } else {
                            (
                                value - 100.0f64.max(value.abs()),
                                value + 100.0f64.max(value.abs()),
                            )
                        });
                    let name = format!("{}:{what}", link.id);
                    let mut x = match &a.dragging {
                        Some((n, x)) if *n == name => *x,
                        _ => value,
                    };
                    let unit = if angle { "°" } else { " mm" };
                    let (lo, hi) = (lo.min(value), hi.max(value));
                    // its param and what it drives, the slider across the dialog, its range under it
                    ui.add_space(6.0);
                    ui.label(
                        egui::RichText::new(format!("{key} · {what}"))
                            .font(medium(12.0))
                            .color(t.ink),
                    );
                    ui.spacing_mut().slider_width = (ui.available_width() - 90.0).max(120.0);
                    ui.visuals_mut().widgets.inactive.bg_fill = t.ink2.gamma_multiply(0.35);
                    let resp = ui.add(
                        egui::Slider::new(&mut x, lo..=hi)
                            .trailing_fill(true)
                            .suffix(unit),
                    );
                    ui.horizontal(|ui| {
                        ui.set_width(ui.spacing().slider_width);
                        ui.label(
                            egui::RichText::new(format!("{}{unit}", short(lo)))
                                .font(sans(11.0))
                                .color(t.ink2),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(
                                egui::RichText::new(format!("{}{unit}", short(hi)))
                                    .font(sans(11.0))
                                    .color(t.ink2),
                            );
                        });
                    });
                    places.push((format!("asm:drive:{name}"), resp.rect));
                    // a transient pose, as a drag's: the solve follows the slider, Keep Position
                    // writes it
                    let rad = if angle { x.to_radians() } else { x };
                    if resp.dragged() && resp.changed() {
                        a.posing.live = vec![(link.id.clone(), what.clone(), rad)];
                        a.posing.set_param(key.clone(), Literal { value: x, dim });
                    }
                    if resp.dragged() {
                        a.dragging = Some((name.clone(), x));
                    }
                    let let_go = resp.drag_stopped() || (resp.changed() && !resp.dragged());
                    if let_go {
                        a.dragging = None;
                        if x != value {
                            a.posing.set_param(key.clone(), Literal { value: x, dim });
                            out.push(FgAct::AsmPreview(Some(a.posing.ops())));
                        }
                    }
                }
            },
        );
        if close {
            a.drive = None;
        }
        r.map(|r| r.response.rect)
    }

    fn props_window(
        ctx: &egui::Context,
        t: &super::theme::Theme,
        v: Rect,
        a: &mut AsmPanel,
        out: &mut Vec<FgAct>,
        places: &mut Vec<(String, Rect)>,
    ) -> Option<Rect> {
        let key = a.props.clone()?;
        // a harness row's: its wire, type or segment, every field
        if let Some((title, rows)) = super::harness_ui::item_props(&a.harnesses, &key) {
            let mut close = false;
            let laid = !key.contains(":s:") || key.matches(':').count() > 3;
            let r = Self::window(
                "Properties",
                "props",
                t,
                pos2(v.left() + 16.0, v.top() + 56.0),
                if laid { 560.0 } else { 380.0 },
            )
            .show_placed(ctx, places, |ui, places| {
                close = dialog_head(ui, t, "wire", "Properties", "asm:props", places);
                if laid && super::harness_look::props(ui, t, &a.harnesses, &key, v.height() - 120.0) {
                    return;
                }
                let _ = &title;
                egui::Grid::new("harness-props")
                    .num_columns(2)
                    .spacing(vec2(12.0, 4.0))
                    .show(ui, |ui| {
                        for (k, val) in &rows {
                            ui.label(egui::RichText::new(k).font(sans(12.0)).color(t.ink2));
                            ui.label(egui::RichText::new(val).font(mono(11.0)).color(t.ink));
                            ui.end_row();
                        }
                    });
            });
            if close {
                a.props = None;
            }
            return r.map(|r| r.response.rect);
        }
        let inst = a.insts.iter().find(|i| i.path == key).cloned();
        let file = inst
            .as_ref()
            .map(|i| i.file.clone())
            .or_else(|| a.occ.iter().find(|o| o.path == key).map(|o| o.file.clone()))
            .unwrap_or_default();
        let mut close = false;
        let r = Self::window(
            "iProperties",
            "props",
            t,
            pos2(v.left() + 16.0, v.top() + 56.0),
            360.0,
        )
        .show_placed(ctx, places, |ui, places| {
            close = dialog_head(ui, t, "part", &format!("{key} iProperties"), "asm:props", places);
            egui::Grid::new("asm-props")
                .num_columns(2)
                .spacing(vec2(12.0, 4.0))
                .show(ui, |ui| {
                    let row = |ui: &mut Ui, k: &str, val: String| {
                        ui.label(egui::RichText::new(k).font(sans(12.0)).color(t.ink2));
                        let r = ui.label(egui::RichText::new(val).font(mono(11.0)).color(t.ink));
                        ui.end_row();
                        r.rect
                    };
                    row(ui, "Occurrence", key.clone());
                    let r = row(ui, "File", file.clone());
                    places.push(("asm:file".into(), r));
                    row(ui, "Part", type_label(&file));
                    row(
                        ui,
                        "Grounded",
                        if inst.as_ref().is_some_and(|i| i.ground) {
                            "yes"
                        } else {
                            "no"
                        }
                        .into(),
                    );
                    let held = a.links.iter().filter(|l| l.a.0 == key || l.b.0 == key).count();
                    row(ui, "Relationships", held.to_string());
                });
            ui.add_space(6.0);
            if a.anchors.as_ref().is_none_or(|x| x.0 != file)
                && Self::fg_button(ui, "Anchors", "asm:anchors".into(), places)
            {
                out.push(FgAct::AsmAnchors(file.clone()));
            }
            if let Some((f, got)) = &a.anchors
                && *f == file
            {
                match got {
                    Ok(list) => {
                        let r = ui.label(
                            egui::RichText::new(format!("{} anchors", list.len()))
                                .font(medium(11.0))
                                .color(t.ink),
                        );
                        places.push(("asm:anchorlist".into(), r.rect));
                        egui::ScrollArea::vertical()
                            .auto_shrink([false, true])
                            .max_height(220.0)
                            .show(ui, |ui| {
                                for x in list.iter().take(400) {
                                    ui.label(egui::RichText::new(x).font(mono(11.0)).color(t.ink2));
                                }
                            });
                    }
                    Err(why) => {
                        ui.label(egui::RichText::new(why).font(sans(11.0)).color(t.error));
                    }
                }
            }
        });
        if close {
            a.props = None;
        }
        r.map(|r| r.response.rect)
    }

    #[allow(clippy::too_many_arguments)]
    fn interference_window(
        ctx: &egui::Context,
        t: &super::theme::Theme,
        v: Rect,
        a: &mut AsmPanel,
        issues: &[super::fg::Issue],
        out: &mut Vec<FgAct>,
        places: &mut Vec<(String, Rect)>,
    ) -> Option<Rect> {
        let mut close = false;
        let at = pos2(v.right() - 476.0, v.top() + 56.0);
        let r = Self::window("Analyze Interference", "interference", t, at, 440.0).show_placed(
            ctx,
            places,
            |ui, places| {
                close = dialog_head(ui, t, "check", "Analyze Interference", "asm:interference", places);
                ui.label(
                    egui::RichText::new("Every pair of parts, and every expect in the file.")
                        .font(sans(12.0))
                        .color(t.ink2),
                );
                ui.add_space(4.0);
                match (a.overlap, a.checking) {
                    (_, true) => {
                        ui.label(egui::RichText::new("Analyzing…").font(sans(12.0)).color(t.ink2));
                    }
                    (Some((n, c)), false) => {
                        ui.horizontal(|ui| {
                            ui.label(
                                egui::RichText::new(format!(
                                    "{} · {}",
                                    super::fg::plural(n, "interference"),
                                    super::fg::plural(c, "intended contact")
                                ))
                                .font(medium(12.0))
                                .color(if n > 0 { t.error } else { t.ink }),
                            );
                            if n > 0
                                && a.located.is_none()
                                && Self::fg_button(ui, "Locate", "asm:locate".into(), places)
                            {
                                a.located = Some(None);
                                out.push(FgAct::AsmLocate);
                            }
                        });
                    }
                    (None, false) => {
                        if Self::fg_button(ui, "Analyze", "asm:check".into(), places) {
                            a.checking = true;
                            out.push(FgAct::AsmCheck);
                        }
                    }
                }
                let found: Vec<(usize, &super::fg::Issue)> = issues
                    .iter()
                    .enumerate()
                    .filter(|(_, i)| {
                        matches!(
                            i.asm.as_ref().map(innermost),
                            Some(AsmIssue::Interference { .. } | AsmIssue::ShallowEngagement { .. })
                        )
                    })
                    .collect();
                if !found.is_empty() {
                    egui::ScrollArea::vertical()
                        .id_salt("asm-interf")
                        .auto_shrink([false, true])
                        .max_height(220.0)
                        .show(ui, |ui| {
                            for (k, is) in found {
                                ui.horizontal(|ui| {
                                    let r =
                                        ui.label(egui::RichText::new(&is.text).font(sans(11.0)).color(WARN));
                                    places.push((format!("asm:interf:{k}"), r.rect));
                                    if let Some(ai) = &is.asm {
                                        Self::asm_show_on(ui, a, ai, k, out, places);
                                    }
                                });
                            }
                        });
                }
                match &a.located {
                    Some(None) => {
                        ui.label(egui::RichText::new("Locating…").font(sans(11.0)).color(t.ink2));
                    }
                    Some(Some(Ok(found))) => {
                        egui::ScrollArea::vertical()
                            .id_salt("asm-located")
                            .auto_shrink([false, true])
                            .max_height(320.0)
                            .show(ui, |ui| {
                                for (k, c) in found.iter().enumerate() {
                                    if Self::located_card(ui, t, c, k, places) {
                                        out.push(FgAct::AsmZoom(k));
                                    }
                                }
                            });
                    }
                    Some(Some(Err(e))) => {
                        ui.label(egui::RichText::new(e).font(sans(11.0)).color(t.error));
                    }
                    None => {}
                }
                if !a.expects.is_empty() {
                    let fails = a.expects.iter().filter(|e| !e.ok).count();
                    let head = format!("Expects: {} of {} pass", a.expects.len() - fails, a.expects.len());
                    let open = *a.open.entry("expects").or_insert(fails > 0);
                    ui.add_space(4.0);
                    let r = super::fg::fold_head(ui, t, &head, open, if fails > 0 { t.error } else { t.ink });
                    places.push(("asm:expects".into(), r.rect));
                    if r.clicked() {
                        a.open.insert("expects", !open);
                    }
                    if open {
                        egui::ScrollArea::vertical()
                            .id_salt("asm-expects")
                            .auto_shrink([false, true])
                            .max_height(220.0)
                            .show(ui, |ui| {
                                for (k, e) in a.expects.iter().enumerate() {
                                    let m = e.measured.map_or("-".to_string(), short);
                                    let l = e.limit.map_or("-".to_string(), short);
                                    let r = ui.label(
                                        egui::RichText::new(format!(
                                            "{} line {}: {} {m} (limit {l})",
                                            if e.ok { "pass" } else { "FAIL" },
                                            e.line,
                                            e.metric
                                        ))
                                        .font(mono(11.0))
                                        .color(if e.ok {
                                            t.ink2
                                        } else {
                                            t.error
                                        }),
                                    );
                                    places.push((format!("asm:expect:{k}"), r.rect));
                                }
                            });
                    }
                }
            },
        );
        if close {
            a.interference = false;
        }
        r.map(|r| r.response.rect)
    }

    /// One clash: its pair and a Zoom (the view fits it, its faces marked in each part's
    /// selection colour), its volume, centre and box as a table, and its faces by part.
    fn located_card(
        ui: &mut Ui,
        t: &super::theme::Theme,
        c: &Located,
        k: usize,
        places: &mut Vec<(String, Rect)>,
    ) -> bool {
        let mut zoom = false;
        ui.add_space(4.0);
        egui::Frame::new()
            .fill(t.surface)
            .stroke(Stroke::new(1.0, t.ink2.gamma_multiply(0.25)))
            .corner_radius(4.0)
            .inner_margin(egui::Margin::same(8))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new(format!("{}  ×  {}", c.a, c.b))
                            .font(medium(12.0))
                            .color(t.ink),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        zoom = Self::fg_button(ui, "Zoom", format!("asm:zoom:{k}"), places);
                    });
                });
                let col = 64.0;
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    ui.add_sized(
                        vec2(col, 16.0),
                        egui::Label::new(egui::RichText::new("Volume").font(sans(11.0)).color(t.ink2)),
                    );
                    ui.label(
                        egui::RichText::new(format!("{:.3}", c.volume))
                            .font(mono(12.0))
                            .color(t.ink),
                    );
                    ui.label(egui::RichText::new("mm³").font(sans(11.0)).color(t.ink2));
                });
                super::measure_ui::coord_table(
                    ui,
                    t,
                    col,
                    "mm",
                    &[
                        ("Centre", c.centre, true),
                        ("Min", c.lo, true),
                        ("Max", c.hi, true),
                    ],
                    3,
                    places,
                );
                for (who, faces, ink) in [(&c.a, &c.faces_a, SIDE_INK[0]), (&c.b, &c.faces_b, SIDE_INK[1])] {
                    ui.horizontal_top(|ui| {
                        ui.add_sized(
                            vec2(col, 14.0),
                            egui::Label::new(egui::RichText::new(who.as_str()).font(sans(11.0)).color(ink)),
                        );
                        ui.vertical(|ui| {
                            for f in faces {
                                let short = f.strip_prefix(&format!("{who}/")).unwrap_or(f);
                                ui.label(egui::RichText::new(short).font(mono(11.0)).color(t.ink));
                            }
                        });
                    });
                }
            });
        let r = ui.min_rect();
        places.push((format!("asm:located:{k}"), r));
        zoom
    }

    fn bom_window(
        ctx: &egui::Context,
        t: &super::theme::Theme,
        v: Rect,
        a: &mut AsmPanel,
        out: &mut Vec<FgAct>,
        places: &mut Vec<(String, Rect)>,
        export: &mut Option<bool>,
    ) -> Option<Rect> {
        use forge_lang::bom::{self, Column, Level};
        let mut close = false;
        let at = pos2(v.center().x - 300.0, v.top() + 56.0);
        let mut spec = a.bom_edit.clone().unwrap_or_else(|| a.bom_spec.clone());
        let lines = &a.bom_lines[match spec.level {
            Level::Flat => 0,
            Level::Top => 1,
        }];
        // the columns offered: the words, then the custom properties the parts have
        let mut words = Column::words();
        for l in a.bom_lines.iter().flatten() {
            for c in &l.props.custom {
                let w = format!("custom.{}", c.0);
                if !words.contains(&w) {
                    words.push(w);
                }
            }
        }
        let mut changed = false;
        let mut save = false;
        let r =
            Self::window("Bill of Materials", "bom", t, at, 600.0).show_placed(ctx, places, |ui, places| {
                close = dialog_head(ui, t, "rule", "Bill of Materials", "asm:bomwin", places);
                let total: usize = lines.iter().map(|l| l.qty).sum();
                ui.label(
                    egui::RichText::new(format!(
                        "{} lines, {total} in all · {}",
                        lines.len(),
                        match spec.level {
                            Level::Flat => "every part, through subassemblies",
                            Level::Top => "this assembly's own: a subassembly is one line",
                        }
                    ))
                    .font(sans(12.0))
                    .color(t.ink2),
                );
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new("Level").font(sans(12.0)).color(t.ink));
                    for (lv, text) in [(Level::Flat, "All parts"), (Level::Top, "Top level")] {
                        let r = super::fgdialog::chip(ui, t, text, spec.level == lv);
                        if r.clicked() && spec.level != lv {
                            spec.level = lv;
                            changed = true;
                        }
                        places.push((format!("asm:bom:level:{}", lv.word()), r.rect));
                    }
                });
                ui.label(egui::RichText::new("Columns").font(sans(12.0)).color(t.ink));
                ui.horizontal_wrapped(|ui| {
                    for w in &words {
                        let Some(c) = Column::of(w) else { continue };
                        let on = spec.columns.contains(&c);
                        let r = super::fgdialog::chip(ui, t, &c.heading(), on)
                            .on_hover_text(format!("bom(columns: [\"{w}\", ..])"));
                        if r.clicked() {
                            if on {
                                // a table keeps a column
                                if spec.columns.len() > 1 {
                                    spec.columns.retain(|x| x != &c);
                                    changed = true;
                                }
                            } else {
                                spec.columns.push(c.clone());
                                changed = true;
                            }
                        }
                        places.push((format!("asm:bom:col:{w}"), r.rect));
                    }
                });
                ui.add_space(4.0);
                let table = bom::Table {
                    headings: spec.columns.iter().map(Column::heading).collect(),
                    rows: vec![],
                };
                egui::ScrollArea::both()
                    .auto_shrink([false, true])
                    .max_height(v.height() * 0.5)
                    .show(ui, |ui| {
                        egui::Grid::new("asm-bom")
                            .num_columns(table.headings.len())
                            .striped(true)
                            .spacing(vec2(14.0, 3.0))
                            .show(ui, |ui| {
                                for h in &table.headings {
                                    ui.label(egui::RichText::new(h).font(medium(11.0)).color(t.ink2));
                                }
                                ui.end_row();
                                for (k, l) in lines.iter().enumerate() {
                                    for c in &spec.columns {
                                        let num = matches!(c, Column::Item | Column::Qty | Column::Mass);
                                        let text = match (c, bom::cell(c, k, l)) {
                                            (Column::File, _) => {
                                                l.file.rsplit('/').next().unwrap_or(&l.file).to_string()
                                            }
                                            (Column::Mass, bom::Cell::Num(m)) => format!("{m:.3}"),
                                            (_, x) => x.text(),
                                        };
                                        let font = if num { mono(11.0) } else { sans(12.0) };
                                        let r = ui.label(egui::RichText::new(text).font(font).color(t.ink));
                                        if matches!(c, Column::File) {
                                            places.push((format!("asm:bom:{}", part_word(&l.file)), r.rect));
                                        }
                                    }
                                    ui.end_row();
                                }
                            });
                    });
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    let differs = spec != a.bom_spec;
                    let unnamed = a.bom_spec.span.is_some() && a.bom_spec.id.is_none();
                    let why = if unnamed {
                        "Its bom(..) has no name: write `bill = bom(..)` to save from here"
                    } else {
                        "The document already asks for these columns and this level"
                    };
                    let r = ui
                        .add_enabled(
                            differs && !unnamed,
                            egui::Button::new(egui::RichText::new("Save to Document").font(sans(12.0))),
                        )
                        .on_hover_text(if differs && !unnamed {
                            format!("writes {}", spec.text())
                        } else {
                            why.to_string()
                        })
                        .on_disabled_hover_text(why);
                    if r.clicked() {
                        save = true;
                    }
                    places.push(("asm:bom:save".into(), r.rect));
                    for (x, text, hover) in [
                        (false, "Export CSV…", "the table as comma-separated values"),
                        (true, "Export Excel…", "the table as an Excel workbook (.xlsx)"),
                    ] {
                        let r = ui
                            .add_enabled(
                                !lines.is_empty(),
                                egui::Button::new(egui::RichText::new(text).font(sans(12.0))),
                            )
                            .on_hover_text(hover)
                            .on_disabled_hover_text("No parts to list");
                        if r.clicked() {
                            *export = Some(x);
                        }
                        places.push((format!("asm:bom:{}", if x { "xlsx" } else { "csv" }), r.rect));
                    }
                });
            });
        if changed {
            a.bom_edit = (spec != a.bom_spec).then(|| spec.clone());
        }
        if save {
            out.push(FgAct::AsmOps(bom_ops(&a.bom_spec, &spec)));
        }
        if close {
            a.bom_open = false;
        }
        r.map(|r| r.response.rect)
    }

    fn explode_window(
        ctx: &egui::Context,
        t: &super::theme::Theme,
        v: Rect,
        a: &mut AsmPanel,
        out: &mut Vec<FgAct>,
        places: &mut Vec<(String, Rect)>,
    ) -> Option<Rect> {
        let mut close = false;
        let at = pos2(v.center().x - 170.0, v.bottom() - 16.0);
        let r = Self::window("Explode", "explode", t, at, 340.0)
            .pivot(Align2::LEFT_BOTTOM)
            .show_placed(ctx, places, |ui, places| {
                close = dialog_head(ui, t, "combine", "Explode", "asm:explodewin", places);
                ui.horizontal(|ui| {
                    let apart = a.explode >= 0.5;
                    if Self::fg_button(
                        ui,
                        if apart { "Collapse" } else { "Explode" },
                        "asm:explodeplay".into(),
                        places,
                    ) {
                        a.explode = if apart { 0.0 } else { 1.0 };
                    }
                    ui.label(egui::RichText::new("Amount").font(sans(12.0)).color(t.ink));
                    ui.spacing_mut().slider_width = 150.0;
                    ui.visuals_mut().widgets.inactive.bg_fill = t.ink2.gamma_multiply(0.35);
                    let r = ui.add(
                        egui::Slider::new(&mut a.explode, 0.0..=1.0)
                            .show_value(false)
                            .trailing_fill(true),
                    );
                    places.push(("asm:explode".into(), r.rect));
                    ui.label(
                        egui::RichText::new(format!("{:.0} %", a.explode * 100.0))
                            .font(super::theme::mono(11.0))
                            .color(t.ink2),
                    );
                    let r = ui.toggle_value(&mut a.trails, "Trails");
                    places.push(("asm:trails".into(), r.rect));
                });
                // which view: the automatic one, or one the document saves
                ui.horizontal_wrapped(|ui| {
                    ui.label(egui::RichText::new("View").font(sans(12.0)).color(t.ink));
                    let r = super::fgdialog::chip(ui, t, "Automatic", a.explode_view.is_none());
                    if r.clicked() {
                        a.explode_view = None;
                    }
                    places.push(("asm:explode:view:auto".into(), r.rect));
                    let names: Vec<String> = a.explode_views.iter().map(|v| v.name.clone()).collect();
                    for n in names {
                        let r =
                            super::fgdialog::chip(ui, t, &n, a.explode_view.as_deref() == Some(n.as_str()));
                        if r.clicked() {
                            a.explode_view = Some(n.clone());
                            if a.explode == 0.0 {
                                a.explode = 1.0;
                            }
                        }
                        places.push((format!("asm:explode:view:{n}"), r.rect));
                    }
                });
                // a step: the occurrence chosen in the browser, moved along an axis
                let occ = a
                    .selected
                    .as_deref()
                    .map(|k| k.split('.').next().unwrap_or(k).to_string());
                ui.label(
                    egui::RichText::new(match &occ {
                        Some(o) => format!("Add a step: move {o}"),
                        None => "Add a step: choose an occurrence in the browser".into(),
                    })
                    .font(sans(12.0))
                    .color(t.ink2),
                );
                ui.horizontal(|ui| {
                    for (k, (word, _)) in EXPLODE_DIRS.iter().enumerate() {
                        let r = super::fgdialog::chip(ui, t, word, a.explode_dir == k);
                        if r.clicked() {
                            a.explode_dir = k;
                        }
                        places.push((format!("asm:explode:dir:{word}"), r.rect));
                    }
                    let r = ui.add(
                        egui::TextEdit::singleline(&mut a.explode_by)
                            .desired_width(56.0)
                            .font(mono(11.0))
                            .hint_text("40"),
                    );
                    places.push(("asm:explode:by".into(), r.rect));
                    ui.label(egui::RichText::new("mm").font(sans(12.0)).color(t.ink2));
                    let by = a
                        .explode_by
                        .trim()
                        .parse::<f32>()
                        .ok()
                        .filter(|b| b.is_finite() && *b > 0.0);
                    let why = match (&occ, by) {
                        (None, _) => "Choose an occurrence in the browser",
                        (_, None) => "Type how far, in mm",
                        _ => "",
                    };
                    let r = ui
                        .add_enabled(
                            why.is_empty(),
                            egui::Button::new(egui::RichText::new("Add Step").font(sans(12.0))),
                        )
                        .on_disabled_hover_text(why);
                    places.push(("asm:explode:addstep".into(), r.rect));
                    if r.clicked()
                        && let (Some(o), Some(by)) = (occ.clone(), by)
                    {
                        let step = forge_lang::explode::Step {
                            occs: vec![o],
                            along: EXPLODE_DIRS[a.explode_dir].1,
                            by,
                        };
                        let op = match a
                            .explode_view
                            .as_ref()
                            .and_then(|n| a.explode_views.iter().find(|v| &v.name == n))
                        {
                            Some(v) => {
                                let mut v = v.clone();
                                v.steps.push(step);
                                Op::ReplaceFeature {
                                    id: v.name.clone(),
                                    text: v.text(),
                                }
                            }
                            None => {
                                let name = explode_name(&a.explode_views);
                                a.explode_view = Some(name.clone());
                                Op::AddFeature {
                                    before: None,
                                    text: forge_lang::explode::View {
                                        name,
                                        steps: vec![step],
                                    }
                                    .text(),
                                }
                            }
                        };
                        out.push(FgAct::AsmOps(vec![op]));
                        a.explode = 1.0;
                    }
                });
            });
        if close {
            a.explode_open = false;
            a.explode = 0.0;
        }
        r.map(|r| r.response.rect)
    }

    /// An assembly issue's Show: highlights what it names.
    pub(super) fn asm_show_button(
        ui: &mut Ui,
        fg_asm: &mut Option<AsmPanel>,
        issue: &AsmIssue,
        k: usize,
        out: &mut Vec<FgAct>,
        places: &mut Vec<(String, Rect)>,
    ) {
        if let Some(a) = fg_asm {
            Self::asm_show_on(ui, a, issue, k, out, places);
        }
    }

    fn asm_show_on(
        ui: &mut Ui,
        a: &mut AsmPanel,
        issue: &AsmIssue,
        k: usize,
        out: &mut Vec<FgAct>,
        places: &mut Vec<(String, Rect)>,
    ) {
        // a harness's problem: the wire lit and the view turned to where it is
        if let AsmIssue::Harness(p) = issue
            && let Some((key, at)) = super::harness_ui::locate(p)
        {
            if Self::fg_button(ui, "Show", format!("asm:show:{k}"), places) {
                a.selected = Some(key);
                out.push(FgAct::AsmShow);
                if let Some(at) = at {
                    out.push(FgAct::Locate(at, 30.0));
                }
            }
            return;
        }
        let (occ, items) = named(issue);
        if occ.is_empty() && items.is_empty() {
            return;
        }
        let on = a.highlight == occ && a.highlight_items == items;
        if Self::fg_button(
            ui,
            if on { "Hide highlight" } else { "Show" },
            format!("asm:show:{k}"),
            places,
        ) {
            if on {
                a.highlight.clear();
                a.highlight_items.clear();
            } else {
                a.highlight = occ;
                a.highlight_items = items;
            }
            out.push(FgAct::AsmShow);
        }
    }
}

/// An issue inside subassemblies, as it is where it happens.
fn innermost(i: &AsmIssue) -> &AsmIssue {
    match i {
        AsmIssue::Inside { issue, .. } => innermost(issue),
        i => i,
    }
}

/// A joint's values as solved: `turn 30°, free 1`.
pub fn joint_values(j: &JointOut) -> String {
    let mut vals: Vec<String> = j
        .values
        .iter()
        .map(|(w, v, ang)| {
            if *ang {
                format!("{w} {}°", short(v.to_degrees()))
            } else {
                format!("{w} {} mm", short(*v))
            }
        })
        .collect();
    vals.push(format!("free {}", j.free));
    vals.join(", ")
}

/// The ops that make the document ask for `want`: its `bom(..)`'s two arguments set, or a new
/// `bill = bom(..)` at its end.
pub fn bom_ops(doc: &forge_lang::bom::Spec, want: &forge_lang::bom::Spec) -> Vec<forge_lang::error::Op> {
    use forge_lang::error::Op;
    let cols = || {
        let w: Vec<String> = want.columns.iter().map(|c| format!("\"{}\"", c.word())).collect();
        format!("[{}]", w.join(", "))
    };
    match &doc.id {
        Some(id) => vec![
            Op::SetArg {
                id: id.clone(),
                arg: "columns".into(),
                text: cols(),
            },
            Op::SetArg {
                id: id.clone(),
                arg: "level".into(),
                text: format!("\"{}\"", want.level.word()),
            },
        ],
        None => vec![Op::AddFeature {
            before: None,
            text: format!("bill = {}", want.text()),
        }],
    }
}

/// The table the dialog shows, as a file to keep: `NAME-bom.csv` or `.xlsx`.
pub fn bom_offer(a: &AsmPanel, xlsx: bool, name: &str, path: Option<&str>) -> super::offer::Offer {
    use forge_lang::bom::{self, Level};
    let spec = a.bom_edit.clone().unwrap_or_else(|| a.bom_spec.clone());
    let lines = &a.bom_lines[match spec.level {
        Level::Flat => 0,
        Level::Top => 1,
    }];
    let t = bom::table_of(lines, &spec);
    let stem = name.trim_end_matches(".fg");
    let (bytes, kind, ext) = if xlsx {
        (bom::xlsx(&t, stem), "Excel workbook", "xlsx")
    } else {
        (bom::csv(&t).into_bytes(), "CSV", "csv")
    };
    super::offer::Offer {
        name: format!("{stem}-bom.{ext}"),
        kind,
        ext,
        bytes,
        dir: path.and_then(|p| std::path::Path::new(p).parent().map(std::path::Path::to_path_buf)),
        print: false,
    }
}

/// The Explode window's step directions: the word on its chip, the unit direction.
pub const EXPLODE_DIRS: [(&str, [f32; 3]); 6] = [
    ("+X", [1.0, 0.0, 0.0]),
    ("-X", [-1.0, 0.0, 0.0]),
    ("+Y", [0.0, 1.0, 0.0]),
    ("-Y", [0.0, -1.0, 0.0]),
    ("+Z", [0.0, 0.0, 1.0]),
    ("-Z", [0.0, 0.0, -1.0]),
];

/// A new view's name: `exploded`, else `exploded2`, ..
fn explode_name(views: &[forge_lang::explode::View]) -> String {
    (1..)
        .map(|k| {
            if k == 1 {
                "exploded".to_string()
            } else {
                format!("exploded{k}")
            }
        })
        .find(|n| !views.iter().any(|v| &v.name == n))
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_part_type_reads_as_a_person_names_it() {
        assert_eq!(type_label("/x/hw/iso7380_m6x12.fg"), "ISO 7380 M6×12");
        assert_eq!(type_label("hw/cage_nut_m6.fg"), "Cage nut M6");
        assert_eq!(type_label("nylon_spacer_8x14x8.fg"), "Nylon spacer 8×14×8");
        assert_eq!(type_label("pem_s_m6_0_t2.fg"), "PEM S M6 0 T2");
        assert_eq!(type_label("base_pan.fg"), "Base pan");
    }

    #[test]
    fn a_files_group_is_its_folder_seen_from_the_assembly() {
        let d = Path::new("/r/rack/asm");
        assert_eq!(folder_word("/r/rack/hw/a.fg", Some(d)), "hw");
        assert_eq!(folder_word("../fans/standin/b.fg", Some(d)), "fans");
        assert_eq!(folder_word("dummy_d01.fg", Some(d)), "");
        assert_eq!(folder_word("/r/rack/asm/sub/c.fg", Some(d)), "sub");
        assert_eq!(group_label("hw").1, "Hardware & fasteners");
        assert_eq!(group_label("brackets").1, "Brackets");
        assert_eq!(group_label("").1, "Parts");
    }

    #[test]
    fn screws_back_out_towards_their_heads() {
        assert!(
            screw_like("hw/iso7380_m6x12.fg")
                && screw_like("rack_screw_m6x16.fg")
                && screw_like("pem_fh_m6_20.fg")
        );
        assert!(
            !screw_like("hw/iso10511_m6.fg") && !screw_like("iso7089_6.fg") && !screw_like("cage_nut_m6.fg")
        );
    }

    fn occ(p: &str, f: &str) -> OccRow {
        OccRow {
            path: p.into(),
            file: f.into(),
            drawn: true,
            tooling: false,
            restricted: None,
        }
    }

    fn inst(p: &str, f: &str, sub: bool, ground: bool) -> InstOut {
        InstOut {
            path: p.into(),
            file: f.into(),
            sub,
            ground,
            suppressed: false,
            flexible: false,
        }
    }

    fn link(owner: &str, id: &str, kind: &str, a: &str, b: &str) -> LinkOut {
        LinkOut {
            owner: owner.into(),
            id: id.into(),
            family: LinkFamily::Joint,
            kind: kind.into(),
            a: (a.into(), "x".into()),
            b: (b.into(), "y".into()),
            suppressed: false,
        }
    }

    #[test]
    fn the_browser_is_inventors_origin_relationships_then_components() {
        let rows = vec![
            occ("base", "/a/frame/base.fg"),
            occ("bolt[0]", "/a/hw/iso4017_m8x20.fg"),
            occ("bolt[1]", "/a/hw/iso4017_m8x20.fg"),
            occ("kit.post", "/a/frame/post.fg"),
            occ("kit.nut", "/a/hw/iso10511_m8.fg"),
        ];
        let insts = vec![
            inst("base", "../frame/base.fg", false, true),
            inst("bolt[0]", "../hw/iso4017_m8x20.fg", false, false),
            inst("bolt[1]", "../hw/iso4017_m8x20.fg", false, false),
            inst("kit", "kit.fg", true, false),
            inst("kit.post", "../frame/post.fg", false, true),
            inst("kit.nut", "../hw/iso10511_m8.fg", false, false),
        ];
        let links = vec![
            link("", "j1", "revolute", "bolt[0]", "base"),
            link("", "j2", "fastened", "bolt[1]", "base"),
            link("", "j3", "fastened", "kit.post", "base"),
            link("kit", "at_nut", "fastened", "kit.nut", "kit.post"),
        ];
        let mut flags = Flags::default();
        flags.links.insert(("kit".into(), "at_nut".into()), Flag::Error);
        let t = AsmTree::build_with(&rows, Some(Path::new("/a/asm")), &insts, &links, &flags);
        let label = |n: usize| t.nodes[n].label.as_str();
        // one top row, the assembly, and everything under it
        assert_eq!(t.roots.len(), 1);
        assert_eq!(t.nodes[t.roots[0]].kind, NodeKind::Top);
        let top = t.nodes[t.roots[0]].kids.clone();
        let roots: Vec<&str> = top.iter().map(|&n| label(n)).collect();
        assert_eq!(roots, ["Origin", "Relationships", "base", "bolt", "kit"]);
        // the origin's seven, the relationships by kind with the most first
        assert_eq!(t.nodes[top[0]].kids.len(), 7);
        let rel = &t.nodes[top[1]];
        let kinds: Vec<(&str, usize)> = rel
            .kids
            .iter()
            .map(|&k| (label(k), t.nodes[k].kids.len()))
            .collect();
        assert_eq!(kinds, [("Fastened joints", 2), ("Revolute joints", 1)]);
        // a grounded part holds its relationships under it; one statement's loop is a pattern
        let base = &t.nodes[top[2]];
        assert!(base.ground && base.kind == NodeKind::Occ);
        let held: Vec<&str> = base.kids.iter().map(|&k| label(k)).collect();
        assert_eq!(held, ["j1", "j2", "j3"]);
        let bolts = &t.nodes[top[3]];
        assert_eq!(
            (bolts.kind, bolts.kids.len(), bolts.occ.len()),
            (NodeKind::Pattern, 2, 2)
        );
        // the subassembly: its own origin and relationships, what holds it, its parts; its sick
        // relationship flags it
        let kit = &t.nodes[top[4]];
        let kids: Vec<&str> = kit.kids.iter().map(|&k| label(k)).collect();
        assert_eq!(kids, ["Origin", "Relationships", "j3", "post", "nut"]);
        assert_eq!(kit.flag, Some(Flag::Error));
        assert_eq!(t.nodes[t.find("kit.nut").unwrap()].flag, Some(Flag::Error));
        // a relationship stands for its two occurrences
        let j1 = t.find("l:0").unwrap();
        assert_eq!(t.nodes[j1].occ, [1, 0]);
        assert!(t.home.iter().all(|&h| h != usize::MAX));
        // the exploded view's subsystems, subassemblies and fasteners as before
        assert_eq!(t.axis[1], Some(-1.0));
        assert_eq!(t.axis[4], Some(1.0));
        assert_eq!(t.axis[0], None);
        assert_eq!(t.sub[3], t.sub[4]);
        assert!(t.sub[3].is_some() && t.sub[0].is_none());
    }

    #[test]
    fn hiding_a_pattern_and_the_filter() {
        let mut a = AsmPanel::default();
        a.set_occ(
            vec![
                occ("base", "/a/frame/base.fg"),
                occ("bolt[0]", "/a/hw/iso4017_m8x20.fg"),
                occ("bolt[1]", "/a/hw/iso4017_m8x20.fg"),
            ],
            Some(PathBuf::from("/a/asm")),
        );
        a.flip_eye("p:bolt");
        assert_eq!(a.shown_mask(), [true, false, false]);
        let bolts = a.tree.find("p:bolt").unwrap();
        assert_eq!(a.eye(bolts), Eye::Hidden);
        a.set_hidden("bolt[0]", false);
        assert_eq!(a.eye(bolts), Eye::Some);
        a.isolated = Some("base".into());
        assert_eq!(a.shown_mask(), [true, false, false]);
        a.show_all();
        assert_eq!(a.shown_mask(), [true, true, true]);
        // the top open, the rest shut: it, Origin, base, the bolts; the filter opens what holds
        // what it finds
        assert_eq!(a.rows().len(), 4);
        a.filter = "BOLT[1".into();
        let rows: Vec<String> = a.rows().iter().map(|r| a.tree.nodes[r.0].key.clone()).collect();
        assert_eq!(rows, ["a:", "p:bolt", "bolt[1]"]);
        // the top shuts like any row
        a.filter.clear();
        a.expanded.insert(TOP.into());
        assert_eq!(a.rows().len(), 1);
    }

    #[test]
    fn issues_flag_relationships_and_parts_inside_subassemblies() {
        use forge_lang::asm::ItemName;
        let issue = |sev, i| super::super::fg::Issue {
            severity: sev,
            kind: String::new(),
            text: String::new(),
            line: 0,
            col: 0,
            fixes: vec![],
            feature: None,
            asm: Some(i),
            stale: false,
            detail: None,
        };
        let f = issue_flags(&[
            issue(
                Severity::Error,
                AsmIssue::Inside {
                    path: "kit".into(),
                    issue: Box::new(AsmIssue::Redundant {
                        item: ItemName {
                            id: "at_nut".into(),
                            part: None,
                        },
                        rows: 1,
                        implied_by: vec![],
                    }),
                },
            ),
            issue(
                Severity::Warning,
                AsmIssue::Interference {
                    a: "base".into(),
                    b: "bolt[0]".into(),
                    volume: None,
                    confirmed: true,
                    boolean_failed: None,
                },
            ),
        ]);
        assert_eq!(f.links.get(&("kit".into(), "at_nut".into())), Some(&Flag::Error));
        assert_eq!(f.occ.get("bolt[0]"), Some(&Flag::Warning));
    }

    /// A part occurrence opens to the part's own tree, its Origin then its features as the part's
    /// browser has them; a double click on one opens it in place, the rest of the assembly dimmed,
    /// and OK writes the part's file.
    #[test]
    fn a_part_opens_to_its_features_and_edits_one_in_place() {
        let dir = std::env::temp_dir().join(format!("fgasm-inplace-{}", std::process::id()));
        forge_dirs::fs::create_dir_all(&dir).unwrap();
        let part = "shared t = 6\nsketch s(on: xy) {\n  r = rect(center: (0, 0), size: (40, 20))\n}\nplate = extrude(s, t)\n";
        forge_dirs::fs::write(dir.join("plate.fg"), part).unwrap();
        let rows = vec![occ("a", "plate.fg"), occ("b", "plate.fg")];
        // the file as the document writes it, the solve's resolved name on the occurrences
        let insts = vec![
            inst("a", "./plate.fg", false, true),
            inst("b", "./plate.fg", false, false),
        ];
        let mut p = AsmPanel::default();
        p.set_structure(rows, Some(dir.clone()), insts, vec![], Flags::default());
        assert!(p.tree.find("a>f:plate").is_none());
        p.read_part("a");
        let n = p.tree.find("a").unwrap();
        let kids: Vec<&str> = p.tree.nodes[n]
            .kids
            .iter()
            .map(|&k| p.tree.nodes[k].key.as_str())
            .collect();
        assert_eq!(kids, ["a>o", "a>f:s", "a>f:plate"]);
        assert_eq!(p.tree.nodes[p.tree.find("a>f:plate").unwrap()].detail, "extrude");
        // the other occurrence of the file has it too, read once
        assert!(p.tree.find("b>f:plate").is_some());
        assert!(
            p.edit_in_place("a>f:s").is_err(),
            "a sketch is edited in its own window"
        );
        p.edit_in_place("a>f:plate").unwrap();
        assert!(!p.dimmed(0) && p.dimmed(1));
        let ip = p.in_place.as_mut().unwrap();
        // the extrude's own tool dialog, filled from its statement: its distance as written
        let tool = ip.tool.as_mut().expect("Extrude's form reads the statement back");
        let d = tool
            .params
            .iter_mut()
            .find(|q| q.text == "t")
            .expect("the distance, as written");
        d.text = "8".into();
        assert!(ip.write().unwrap());
        let text = forge_dirs::fs::read_to_string(dir.join("plate.fg")).unwrap();
        assert!(
            text.contains("param plate.d = 8\nplate = extrude(s, d)"),
            "{text}"
        );
        // a kind no tool writes: its dimensions, each set where it's written
        ip.source = text;
        ip.tool = None;
        let f = ip
            .fields
            .iter_mut()
            .find(|f| f.what == "depth")
            .expect("the extrude's depth");
        assert_eq!(
            f.write,
            super::super::asmpart::Write::Param(forge_lang::error::ParamKey::shared("t"))
        );
        f.text = "9".into();
        assert!(ip.write().unwrap());
        let text = forge_dirs::fs::read_to_string(dir.join("plate.fg")).unwrap();
        assert!(text.contains("shared t = 9"), "{text}");
        forge_dirs::fs::remove_dir_all(&dir).ok();
    }

    /// One file holding bodies and components: each in-file component opens to its own tree
    /// read from this file's features, and editing one edits this file (Edit Feature).
    #[test]
    fn in_file_components_open_to_their_trees_and_edit_this_file() {
        let src = forge_dirs::fs::read_to_string(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../examples/unified/peg_board.fg"
        ))
        .unwrap();
        let dir = std::path::PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/unified"));
        let opts = forge_lang::Options {
            dir: Some(dir.clone()),
            ..Default::default()
        };
        let run = forge_lang::run(&src, opts, Default::default()).0;
        assert!(run.ok());
        let a = run.asm.as_ref().unwrap();
        let rows: Vec<OccRow> = a
            .occurrences
            .iter()
            .map(|o| OccRow {
                path: o.0.clone(),
                file: o.1.clone(),
                drawn: true,
                tooling: false,
                restricted: None,
            })
            .collect();
        let mut p = AsmPanel::default();
        p.set_doc_feats(crate::fg::rows(&run, &src).0);
        p.set_structure(
            rows,
            Some(dir),
            a.insts.clone(),
            a.links.clone(),
            Flags::default(),
        );
        let kids = |p: &AsmPanel, k: &str| -> Vec<String> {
            let n = p.tree.find(k).unwrap();
            p.tree.nodes[n]
                .kids
                .iter()
                .map(|&k| p.tree.nodes[k].key.clone())
                .collect()
        };
        p.read_part("p1");
        let k = kids(&p, "p1");
        assert!(
            k.ends_with(&["p1>o".to_string(), "p1>f:s".to_string(), "p1>f:shank".to_string()]),
            "{k:?} {:?} {:?}",
            p.occ.iter().map(|o| &o.file).collect::<Vec<_>>(),
            p.part_feats.keys().collect::<Vec<_>>()
        );
        assert_eq!(p.tree.nodes[p.tree.find("p1").unwrap()].detail, "peg (d=6, h=30)");
        p.read_part("board");
        assert!(kids(&p, "board").contains(&"board>f:board".to_string()));
        // the document's other features are no body's and no component's: the root has none here
        // the file's own features beside the components, its sketches too
        assert!(p.tree.find("#doc>f:plan").is_some());
        assert!(
            p.tree.find("#doc>f:peg").is_none(),
            "a component is no feature row of its own here"
        );
        p.edit_in_place("#doc>f:board").unwrap();
        assert_eq!(p.host_edit.take().as_deref(), Some("board"));
        p.edit_in_place("p2>f:shank").unwrap();
        assert_eq!(p.host_edit.as_deref(), Some("peg.shank"));
        assert!(p.in_place.is_none());
    }

    /// Every joint and constraint has a glyph: the Relationships eye turns them all off, a kind's
    /// eye its kind, a row's its own; fits and fit rules have none.
    #[test]
    fn relationship_glyphs_show_when_called_for_and_turn_off_all_by_kind_or_one() {
        let rows = vec![occ("base", "base.fg"), occ("arm", "arm.fg"), occ("pin", "pin.fg")];
        let insts = vec![
            inst("base", "base.fg", false, true),
            inst("arm", "arm.fg", false, false),
            inst("pin", "pin.fg", false, false),
        ];
        let links = vec![
            link("", "j1", "revolute", "arm", "base"),
            link("", "j2", "revolute", "pin", "arm"),
            link("", "j3", "fastened", "pin", "base"),
        ];
        let mut p = AsmPanel::default();
        p.set_structure(rows, None, insts, links, Flags::default());
        let f = forge_math::Frame::WORLD;
        p.link_at = vec![[Some(f), Some(f)]; 3];
        let shown = |p: &AsmPanel| {
            p.glyph_list()
                .iter()
                .map(|g| p.links[g.0].id.clone())
                .collect::<Vec<_>>()
        };
        // none till called for: the chosen component's, then all of them
        assert!(shown(&p).is_empty());
        p.selected = Some("pin".into());
        assert_eq!(shown(&p), ["j2", "j3"]);
        p.selected = Some(p.link_row_key(0));
        assert_eq!(shown(&p), ["j1"]);
        p.selected = None;
        p.glyphs.all = true;
        assert_eq!(shown(&p), ["j1", "j2", "j3"]);
        let kind = p.tree.find("r::Joint:revolute").unwrap();
        p.flip_glyph_eye(kind);
        assert_eq!(shown(&p), ["j3"]);
        assert_eq!(p.glyph_eye(kind), Some(Eye::Hidden));
        p.flip_glyph_eye(kind);
        let one = p.tree.find("l:1").unwrap();
        p.flip_glyph_eye(one);
        assert_eq!(shown(&p), ["j1", "j3"]);
        assert_eq!(p.glyph_eye(kind), Some(Eye::Some));
        p.flip_glyph_eye(p.tree.find("r:").unwrap());
        assert!(shown(&p).is_empty());
        // hovering j2 lights the pin and the arm
        assert_eq!(p.tied(1), [1, 2]);
    }
}
