//! Numbers FreeCAD relates, written as Forge params that relate them the same way: a property its
//! ExpressionEngine binds (`Pad.Length = Sketch.Constraints.height`) reads the params its
//! expression reads, and what it reads (a spreadsheet's cell, a sketch's constraint, another
//! feature's property) is one `shared` param, so an edit to it drives every use. Numbers FreeCAD
//! does not relate stay apart; equal ones are reported as hints. An expression Forge cannot say
//! keeps FreeCAD's value, with a warning that names it.

use super::{Doc, Tr, kid, kids};
use crate::fcexpr::{self, D, Ex, Q, Ref, W};
use crate::{Link, Named};
use std::collections::{BTreeMap, HashMap, HashSet};

/// Something of the file a number can come from.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(super) enum Src {
    /// An object's property (`Pad`, `Length`).
    Prop(String, String),
    /// A sketch's constraint, by its place in the sketch's list.
    Con(String, usize),
    /// A spreadsheet's cell, by its address (`B3`).
    Cell(String, String),
}

/// Where an expression is read: an object's ExpressionEngine, or a spreadsheet's cell.
#[derive(Clone, Copy)]
enum Ctx<'s> {
    Obj(&'s str),
    Sheet(&'s str),
}

/// A sketch constraint as the file stores it.
pub(super) struct Con {
    pub name: String,
    pub ty: i64,
    pub value: f64,
    pub first: i64,
}

/// The file's relations, read once: every expression, and what each reads.
#[derive(Default)]
pub(super) struct Rel {
    /// Each object's bound paths (`Length`, `Constraints[3]`) and their expressions.
    pub ee: HashMap<String, Vec<(String, String)>>,
    /// Every source some expression reads.
    pub read: HashSet<Src>,
    /// A plain number read whole where a count, or an angle, is wanted: that is what it is.
    pub wants: HashMap<Src, D>,
    /// Labels to names.
    pub by_label: HashMap<String, String>,
}

/// FreeCAD's sketch constraint kinds (Sketcher::ConstraintType) that hold a number.
const DISTANCE: i64 = 6;
const DISTANCE_X: i64 = 7;
const DISTANCE_Y: i64 = 8;
const ANGLE: i64 = 9;
const RADIUS: i64 = 11;
const DIAMETER: i64 = 18;

impl Doc<'_, '_> {
    pub(super) fn rel(&self) -> &Rel {
        self.rel.get_or_init(|| relations(self))
    }

    pub(super) fn constraints(&self, sk: &str) -> Vec<Con> {
        let Some(list) = self
            .props
            .get(sk)
            .and_then(|p| p.get("Constraints"))
            .and_then(|p| kid(*p, "ConstraintList"))
        else {
            return vec![];
        };
        kids(list, "Constrain")
            .map(|c| Con {
                name: c.attribute("Name").unwrap_or("").to_string(),
                ty: c.attribute("Type").and_then(|t| t.parse().ok()).unwrap_or(0),
                value: c.attribute("Value").and_then(|t| t.parse().ok()).unwrap_or(0.0),
                first: c.attribute("First").and_then(|t| t.parse().ok()).unwrap_or(-2000),
            })
            .collect()
    }

    /// A spreadsheet's cells: address, content, alias.
    fn cells(&self, sheet: &str) -> Vec<(String, String, String)> {
        let Some(cs) = self
            .props
            .get(sheet)
            .and_then(|p| p.get("cells"))
            .and_then(|p| kid(*p, "Cells"))
        else {
            return vec![];
        };
        kids(cs, "Cell")
            .map(|c| {
                let a = |k| c.attribute(k).unwrap_or("").to_string();
                (a("address"), a("content"), a("alias"))
            })
            .collect()
    }

    fn sheet(&self, o: &str) -> bool {
        self.ty(o) == Some("Spreadsheet::Sheet")
    }

    /// The object an expression names: by Name, else by Label (FreeCAD reads both).
    fn object(&self, rel: &Rel, r: &Ref, ctx: Ctx) -> Option<String> {
        match (&r.obj, ctx) {
            (None, Ctx::Obj(o)) | (None, Ctx::Sheet(o)) => Some(o.to_string()),
            (Some(n), _) if !r.by_label && self.types.contains_key(n) => Some(n.clone()),
            (Some(l), _) => rel.by_label.get(l).cloned(),
        }
    }

    /// What `r` reads, read where `ctx` is.
    fn source(&self, rel: &Rel, r: &Ref, ctx: Ctx) -> Result<Src, String> {
        let Some(o) = self.object(rel, r, ctx) else {
            return Err(format!("{}: no such object", r.text()));
        };
        let p = &r.path;
        if self.sheet(&o) {
            let [k] = &p[..] else {
                return Err(format!("{}: a cell's member", r.text()));
            };
            let cells = self.cells(&o);
            return match cells.iter().find(|c| c.2 == *k || c.0 == *k) {
                Some(c) => Ok(Src::Cell(o, c.0.clone())),
                None => Err(format!("{}: no such cell", r.text())),
            };
        }
        match &p[..] {
            [c, k] if c == "Constraints" => {
                let cs = self.constraints(&o);
                let i = match k.strip_prefix('[').and_then(|k| k.strip_suffix(']')) {
                    Some(i) => i.parse::<usize>().ok().filter(|&i| i < cs.len()),
                    None => cs.iter().position(|c| c.name == *k),
                };
                i.map(|i| Src::Con(o, i))
                    .ok_or_else(|| format!("{}: no such constraint", r.text()))
            }
            [k] if self.props.get(&o).is_some_and(|ps| ps.contains_key(k)) => Ok(Src::Prop(o, k.clone())),
            _ => Err(format!("{}: not a number this reads", r.text())),
        }
    }
}

/// The kind a property's number is, by its type and name.
fn prop_q(ty: &str, name: &str, v: f64) -> Q {
    if ty.contains("Angle") || name.contains("Angle") {
        Q::angle(v)
    } else if ty.contains("Integer") || name == "Occurrences" {
        Q::plain(v)
    } else if ty.contains("Length")
        || ty.contains("Distance")
        || matches!(
            name,
            "Length" | "Length2" | "Radius" | "Size" | "Height" | "Depth" | "Diameter" | "Value" | "Width"
        )
    {
        Q::length(v)
    } else {
        Q::plain(v)
    }
}

fn con_q(c: &Con) -> Q {
    match c.ty {
        ANGLE => Q::angle(c.value * (180.0 / std::f64::consts::PI)),
        DISTANCE | DISTANCE_X | DISTANCE_Y | RADIUS | DIAMETER => Q::length(c.value),
        _ => Q::plain(c.value),
    }
}

/// The dimension Forge holds a number of this kind in.
fn q_dim(q: Q, want: Option<D>) -> D {
    if q.ang == 1 && q.len == 0 {
        D::Ang
    } else if q.unitless() {
        match want {
            Some(D::Count) if q.v.fract() == 0.0 && q.v >= 0.0 => D::Count,
            Some(D::Ang) => D::Ang,
            _ => D::Len,
        }
    } else {
        D::Len
    }
}

/// Read once a file: every ExpressionEngine and spreadsheet formula, and what each reads.
pub(super) fn relations(doc: &Doc) -> Rel {
    let mut rel = Rel::default();
    for n in &doc.names {
        let l = doc.label(n);
        rel.by_label.entry(l).or_insert_with(|| n.clone());
    }
    for n in &doc.names {
        let Some(e) = doc
            .props
            .get(n)
            .and_then(|p| p.get("ExpressionEngine"))
            .and_then(|p| kid(*p, "ExpressionEngine"))
        else {
            continue;
        };
        let mut v = vec![];
        for x in kids(e, "Expression") {
            let (Some(p), Some(t)) = (x.attribute("path"), x.attribute("expression")) else {
                continue;
            };
            v.push((p.trim_start_matches('.').to_string(), t.to_string()));
        }
        if !v.is_empty() {
            rel.ee.insert(n.clone(), v);
        }
    }
    let mut reads: Vec<(Ctx, String, Option<D>)> = vec![];
    for (o, v) in &rel.ee {
        for (p, t) in v {
            let want = if p == "Occurrences" {
                Some(D::Count)
            } else if p.contains("Angle") {
                Some(D::Ang)
            } else if let Some(i) = con_index(p) {
                doc.constraints(o).get(i).map(|c| q_dim(con_q(c), None))
            } else {
                None
            };
            reads.push((Ctx::Obj(o), t.clone(), want));
        }
    }
    for n in doc.names.iter().filter(|n| doc.sheet(n)) {
        for (_, c, _) in doc.cells(n) {
            if let Some(f) = c.strip_prefix('=') {
                reads.push((Ctx::Sheet(n), f.to_string(), None));
            }
        }
    }
    for (ctx, t, want) in reads {
        let Ok(e) = fcexpr::parse(&t) else { continue };
        let mut rs = vec![];
        fcexpr::refs(&e, &mut rs);
        for r in &rs {
            if let Ok(s) = doc.source(&rel, r, ctx) {
                rel.read.insert(s.clone());
                if let (Ex::Ref(_), Some(w)) = (&e, want) {
                    rel.wants.insert(s, w);
                }
            }
        }
    }
    rel
}

/// `Constraints[3]` (or `Constraints.[3]`): 3.
fn con_index(p: &str) -> Option<usize> {
    p.strip_prefix("Constraints")
        .map(|r| r.trim_start_matches('.'))
        .and_then(|r| r.strip_prefix('['))
        .and_then(|r| r.strip_suffix(']'))
        .and_then(|r| r.parse().ok())
}

/// A param name the importer writes inside features (`p`, `d`, `seat_a`, a row `l3`): a shared
/// param of that name would be hidden there by the feature's own.
fn internal(s: &str) -> bool {
    const WORDS: &[&str] = &[
        "p",
        "r",
        "d",
        "a",
        "back",
        "pitch",
        "h",
        "q",
        "n",
        "step",
        "t",
        "depth",
        "seat_d",
        "seat_depth",
        "seat_a",
        "point",
        "ax",
        "ref",
    ];
    if WORDS.contains(&s) {
        return true;
    }
    let (head, tail) = s.split_at(s.find(|c: char| c.is_ascii_digit()).unwrap_or(s.len()));
    !tail.is_empty()
        && tail.chars().all(|c| c.is_ascii_digit())
        && matches!(
            head,
            "l" | "a" | "c" | "s" | "h" | "e" | "sd" | "sk" | "sw" | "q" | "rc"
        )
}

/// What a body's translation has written of the file's relations.
#[derive(Default)]
pub(super) struct Lk {
    /// `shared NAME = ..` lines, each after what it reads.
    pub shared: Vec<(String, String)>,
    pub decl: HashMap<Src, W>,
    pub busy: HashSet<Src>,
    pub links: Vec<Link>,
    pub warnings: Vec<String>,
    /// Numbers written as they are: param, value, and the feature.
    pub lits: Vec<(String, String)>,
    /// Off: every number as it is (the translation tried again without links).
    pub off: bool,
}

impl Lk {
    /// Which shared params the program reads: those a feature reads, and what those read. One
    /// declared for a link that then kept its number is left out (it would be unused).
    pub fn used(&self, blocks: &[String]) -> Vec<bool> {
        let reads = |text: &str, name: &str| {
            text.match_indices(name).any(|(i, _)| {
                let before = text[..i].chars().next_back();
                let after = text[i + name.len()..].chars().next();
                let word =
                    |c: Option<char>| c.is_some_and(|c| c.is_ascii_alphanumeric() || c == '_' || c == '.');
                !word(before) && !word(after)
            })
        };
        let mut used = vec![false; self.shared.len()];
        for i in (0..self.shared.len()).rev() {
            let name = &self.shared[i].0;
            used[i] = blocks.iter().any(|b| reads(b, name))
                || (i + 1..self.shared.len())
                    .any(|j| used[j] && reads(self.shared[j].1.split('\n').nth(1).unwrap_or(""), name));
        }
        used
    }
}

struct Res<'t, 'd, 'a, 'i, 'c> {
    tr: &'t mut Tr<'d, 'a, 'i>,
    ctx: Ctx<'c>,
}

impl fcexpr::Resolve for Res<'_, '_, '_, '_, '_> {
    fn resolve(&mut self, r: &Ref) -> Result<W, String> {
        let src = self.tr.doc.source(self.tr.doc.rel(), r, self.ctx)?;
        self.tr.declare(&src)
    }
}

impl<'d, 'a, 'i> Tr<'d, 'a, 'i> {
    /// A source's own value, as FreeCAD stored it.
    fn stored(&self, src: &Src) -> Result<Q, String> {
        let d = self.doc;
        match src {
            Src::Prop(o, p) => {
                let Ok(Some(n)) = d.prop(o, p) else {
                    return Err(format!("{o}.{p}: no such property"));
                };
                let ty = n.attribute("type").unwrap_or("");
                let v = ["Float", "Integer"]
                    .iter()
                    .find_map(|k| kid(n, k))
                    .and_then(|e| e.attribute("value"))
                    .and_then(|v| v.parse::<f64>().ok())
                    .ok_or_else(|| format!("{o}.{p}: not a number"))?;
                Ok(prop_q(ty, p, v))
            }
            Src::Con(s, i) => d
                .constraints(s)
                .get(*i)
                .map(con_q)
                .ok_or_else(|| format!("{s}: no constraint {i}")),
            Src::Cell(..) => Err("a cell has no stored value".into()),
        }
    }

    /// The expression that sets `src`, and where it is read.
    fn formula(&self, src: &Src) -> Option<(Ctx<'d>, String)> {
        let d: &'d Doc = self.doc;
        match src {
            Src::Prop(o, p) => {
                let (o, v) = d.rel().ee.get_key_value(o)?;
                v.iter()
                    .find(|x| x.0 == *p)
                    .map(|x| (Ctx::Obj(o.as_str()), x.1.clone()))
            }
            Src::Con(s, i) => {
                let (s, v) = d.rel().ee.get_key_value(s)?;
                let name = d
                    .constraints(s)
                    .get(*i)
                    .map(|c| c.name.clone())
                    .unwrap_or_default();
                v.iter()
                    .find(|x| {
                        con_index(&x.0) == Some(*i)
                            || (!name.is_empty() && x.0 == format!("Constraints.{name}"))
                    })
                    .map(|x| (Ctx::Obj(s.as_str()), x.1.clone()))
            }
            Src::Cell(sh, a) => {
                let names = &d.names;
                let sh = names.iter().find(|n| *n == sh)?;
                let c = d.cells(sh).into_iter().find(|c| c.0 == *a)?;
                // a cell holds a formula, a number (with its unit), or text
                match c.1.strip_prefix('=') {
                    Some(f) => Some((Ctx::Sheet(sh.as_str()), f.to_string())),
                    None if c.1.starts_with('\'') => None,
                    None => Some((Ctx::Sheet(sh.as_str()), c.1.clone())),
                }
            }
        }
    }

    /// The name the shared param of `src` takes: an alias, a constraint's name, else where it is.
    fn shared_name(&mut self, src: &Src) -> String {
        let d = self.doc;
        let (first, then) = match src {
            Src::Cell(sh, a) => {
                let alias = d
                    .cells(sh)
                    .into_iter()
                    .find(|c| c.0 == *a)
                    .map(|c| c.2)
                    .unwrap_or_default();
                (alias, format!("{} {a}", d.label(sh)))
            }
            Src::Con(s, i) => {
                let n = d
                    .constraints(s)
                    .get(*i)
                    .map(|c| c.name.clone())
                    .unwrap_or_default();
                (n, format!("{} c{i}", d.label(s)))
            }
            Src::Prop(o, p) => (String::new(), format!("{} {p}", d.label(o))),
        };
        self.ids.claim_avoiding(&[&first, &then, "value"], &internal)
    }

    /// The source as a shared param, declared once (what it reads first): its name, dimension and value.
    pub(super) fn declare(&mut self, src: &Src) -> Result<W, String> {
        if let Some(w) = self.lk.decl.get(src) {
            return Ok(w.clone());
        }
        if !self.lk.busy.insert(src.clone()) {
            return Err("an expression that reads itself".into());
        }
        let r = self.declare_new(src);
        self.lk.busy.remove(src);
        r
    }

    fn declare_new(&mut self, src: &Src) -> Result<W, String> {
        let stored = self.stored(src);
        let want = self.doc.rel().wants.get(src).copied();
        let mut text = None;
        let mut q = stored.clone().ok();
        if let Some((ctx, f)) = self.formula(src) {
            match self.write_in(ctx, &f) {
                Ok(w) => {
                    let agrees = q.is_none_or(|s| close(s.v, w.q.v));
                    if agrees {
                        // a cell's own number (with its unit), or an expression of others
                        q = Some(w.q);
                        let wd = if w.d == D::Any { q_dim(w.q, want) } else { w.d };
                        if reads_a_name(&w.text) && (w.d != D::Any || wd == D::Len) {
                            text = Some((w.text.clone(), wd, f.clone(), true));
                        }
                    } else {
                        self.lk.warnings.push(format!(
                            "{}: `{f}` gives {} here, FreeCAD stored {}: kept as stored",
                            self.src_text(src),
                            crate::py::num(w.q.v),
                            crate::py::num(q.map_or(0.0, |s| s.v))
                        ));
                    }
                }
                Err(why) => self
                    .lk
                    .warnings
                    .push(format!("{}: `{f}` kept as its value ({why})", self.src_text(src))),
            }
        }
        let Some(q) = q else {
            return Err(format!("{}: no value", self.src_text(src)));
        };
        let (text, dd, from, expr) = match text {
            Some(t) => t,
            None => {
                let dd = q_dim(q, want);
                let t = match dd {
                    D::Ang => format!("{}deg", crate::py::num(q.v)),
                    D::Count => format!("count({})", q.v as i64),
                    _ if q.len == 1 || q.unitless() => crate::py::num(q.v),
                    _ => {
                        return Err(format!(
                            "{}: a number of a unit Forge has no word for",
                            self.src_text(src)
                        ));
                    }
                };
                (t, dd, String::new(), false)
            }
        };
        let name = self.shared_name(src);
        let line = format!("# {}\nshared {name} = {text}\n", self.src_text(src));
        self.lk.shared.push((name.clone(), line));
        if expr {
            self.lk.links.push(Link {
                param: name.clone(),
                forge: text,
                source: format!("{} = {from}", self.src_text(src)),
            });
        }
        let w = W::atom(name, dd, q);
        self.lk.decl.insert(src.clone(), w.clone());
        Ok(w)
    }

    fn write_in(&mut self, ctx: Ctx, f: &str) -> Result<W, String> {
        let e = fcexpr::parse(f)?;
        let mut r = Res { tr: self, ctx };
        fcexpr::write(&e, &mut r)
    }

    /// `Pad.Length`, `Sketch.Constraints.height`, `Spreadsheet.B3 (di)`: a source as a person reads it.
    pub(super) fn src_text(&self, src: &Src) -> String {
        let d = self.doc;
        match src {
            Src::Prop(o, p) => format!("{}.{p}", d.label(o)),
            Src::Con(s, i) => {
                let n = d
                    .constraints(s)
                    .get(*i)
                    .map(|c| c.name.clone())
                    .unwrap_or_default();
                if n.is_empty() {
                    format!("{}.Constraints[{i}]", d.label(s))
                } else {
                    format!("{}.Constraints.{n}", d.label(s))
                }
            }
            Src::Cell(sh, a) => {
                let alias = d
                    .cells(sh)
                    .into_iter()
                    .find(|c| c.0 == *a)
                    .map(|c| c.2)
                    .unwrap_or_default();
                format!("{}.{}", d.label(sh), if alias.is_empty() { a } else { &alias })
            }
        }
    }

    /// The text to write for `param`, FreeCAD's `src` (stored `v`, written `lit`), as Forge's
    /// `want`: an expression of params where the file relates it to others, else `lit` (noted,
    /// for the hints).
    pub(super) fn val_src(&mut self, src: Src, want: D, v: f64, param: &str, lit: String) -> String {
        match self.link_src(&src, want, v) {
            Ok(Some((w, from))) => {
                self.lk.links.push(Link {
                    param: param.into(),
                    forge: w.text.clone(),
                    source: from,
                });
                w.text
            }
            Ok(None) => {
                self.lk.lits.push((param.into(), lit.clone()));
                lit
            }
            Err(why) => {
                self.lk.warnings.push(why);
                self.lk.lits.push((param.into(), lit.clone()));
                lit
            }
        }
    }

    /// As `val_src`, for `obj`'s property `prop`.
    pub(super) fn val(&mut self, obj: &str, prop: &str, want: D, v: f64, param: &str, lit: String) -> String {
        self.val_src(Src::Prop(obj.into(), prop.into()), want, v, param, lit)
    }

    /// `src` as Forge's `want`, where the file relates it: read by another expression (then it is
    /// a shared param), or set by one. Err with a warning where the relation cannot be written.
    fn link_src(&mut self, src: &Src, want: D, v: f64) -> Result<Option<(W, String)>, String> {
        if self.lk.off {
            return Ok(None);
        }
        let read = self.doc.rel().read.contains(src);
        let formula = self.formula(src);
        if !read && formula.is_none() {
            return Ok(None);
        }
        let what = self.src_text(src);
        let (w, from) = if read {
            let w = self.declare(src)?;
            let from = match &formula {
                Some((_, f)) => format!("{what} = {f}"),
                None => format!("{what}, which other expressions read"),
            };
            (w, from)
        } else {
            let (ctx, f) = formula.unwrap_or((Ctx::Obj(""), String::new()));
            match self.write_in(ctx, &f) {
                Ok(w) if close(w.q.v, v) || !want_matches_stored(src) => (w, format!("{what} = {f}")),
                Ok(w) => {
                    return Err(format!(
                        "{what}: `{f}` gives {} here, FreeCAD stored {}: kept as stored",
                        crate::py::num(w.q.v),
                        crate::py::num(v)
                    ));
                }
                Err(why) => return Err(format!("{what}: `{f}` kept as its value ({why})")),
            }
        };
        if !close(w.q.v, v) {
            return Err(format!(
                "{what}: its param gives {}, the feature has {}: kept as a number",
                crate::py::num(w.q.v),
                crate::py::num(v)
            ));
        }
        // an expression of numbers alone relates nothing: the number, as it was
        if !reads_a_name(&w.text) {
            return Ok(None);
        }
        match w.as_dim(want) {
            Some(w) => Ok(Some((w, from))),
            None => Err(format!(
                "{what}: its units do not carry into Forge: kept as a number"
            )),
        }
    }

    /// Likely coincidences: numbers written as they are that are equal, in more than one feature.
    pub(super) fn hints(&self) -> Vec<String> {
        let mut by: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
        for (p, v) in &self.lk.lits {
            if v != "0" && v != "0deg" {
                by.entry(v.as_str()).or_default().push(p.as_str());
            }
        }
        let mut out = vec![];
        for (v, ps) in by {
            let feats: HashSet<&str> = ps.iter().map(|p| p.split('.').next().unwrap_or(p)).collect();
            if feats.len() > 1 {
                out.push(format!(
                    "{} are each {v}: the same dimension? FreeCAD does not relate them",
                    ps.join(", ")
                ));
            }
        }
        out
    }

    /// The object a sketch is attached to, and its offset along the face's normal (None where the
    /// offset turns it or moves it in its plane).
    fn support(&self, sk: &str) -> Option<(String, f64)> {
        let d = self.doc;
        let ps = d.props.get(sk)?;
        let p = ps.get("AttachmentSupport").or(ps.get("Support"))?;
        let obj = p
            .descendants()
            .find_map(|n| match n.tag_name().name() {
                "Link" => n.attribute("obj").or(n.attribute("value")),
                "LinkSub" => n.attribute("value"),
                _ => None,
            })
            .unwrap_or("")
            .to_string();
        let oz = match ps
            .get("AttachmentOffset")
            .and_then(|p| kid(*p, "PropertyPlacement"))
        {
            Some(e) => {
                let f = |k| e.attribute(k).and_then(|v| v.parse::<f64>().ok()).unwrap_or(0.0);
                let flat = f("Px").abs() < 1e-12
                    && f("Py").abs() < 1e-12
                    && f("Q0").abs() < 1e-12
                    && f("Q1").abs() < 1e-12
                    && f("Q2").abs() < 1e-12;
                if !flat {
                    return None;
                }
                f("Pz")
            }
            None => 0.0,
        };
        Some((obj, oz))
    }

    /// Where a sketch's plane is, as the file relates it: on the far face of an extrude so far (its
    /// offset `pad_sketch.d + pad.d`), or off a plane by an offset an expression sets. The text
    /// and what the file says, or None where neither holds.
    pub(super) fn attach_d(&mut self, sk: &str, at: &super::Placed) -> Option<(String, String)> {
        if self.lk.off || at.d.is_none() || self.doc.ty(sk) != Some("Sketcher::SketchObject") {
            return None;
        }
        let (obj, oz) = self.support(sk)?;
        let path = "AttachmentOffset.Base.z";
        let src = Src::Prop(sk.into(), path.into());
        let zt = if oz != 0.0 {
            match self.link_src(&src, D::Len, oz) {
                Ok(Some((w, _))) => Some(w.text),
                Ok(None) => Some(crate::fcexpr::lit(oz)),
                Err(why) => {
                    self.lk.warnings.push(why);
                    Some(crate::fcexpr::lit(oz))
                }
            }
        } else {
            None
        };
        let same = |a: super::V3, b: super::V3| a.0 == b.0 && a.1 == b.1 && a.2 == b.2;
        let opp = |a: super::V3, b: super::V3| a.0 == -b.0 && a.1 == -b.1 && a.2 == -b.2;
        let with_z = |t: &str| match &zt {
            Some(z) if z.starts_with('-') => format!("{t} - {}", z.trim_start_matches('-')),
            Some(z) => format!("{t} + {z}"),
            None => t.to_string(),
        };
        let lab = self.doc.label(sk);
        if let Some(e) = self.ends.get(&obj).cloned() {
            let face = format!("{lab} lies on {}'s far face", self.doc.label(&obj));
            if same(at.tip, e.tip) && close(at.v, e.v + oz) {
                return Some((with_z(&e.text), face));
            }
            if opp(at.tip, e.tip) && close(at.v, -(e.v + oz)) {
                return Some((negate(&with_z(&e.text)), face));
            }
            return None;
        }
        // off a plane of the file's origin, by an offset an expression sets
        let z = zt.filter(|z| reads_a_name(z))?;
        let src = format!(
            "{lab}.{path} = {}",
            self.formula(&src).map(|f| f.1).unwrap_or_default()
        );
        if close(at.v, oz) {
            return Some((z, src));
        }
        if close(at.v, -oz) {
            return Some((negate(&z), src));
        }
        None
    }

    /// A sketch's whole circles whose radius a constraint the file relates (or names) sets: by
    /// curve, the radius param's name and value.
    pub(super) fn circle_radii(
        &mut self,
        sk: &str,
        ents: &[crate::arrangement::Ent],
    ) -> HashMap<usize, Vec<(String, String)>> {
        let mut out = HashMap::new();
        if self.lk.off || self.doc.ty(sk) != Some("Sketcher::SketchObject") {
            return out;
        }
        for (ci, c) in self.doc.constraints(sk).iter().enumerate() {
            if !matches!(c.ty, RADIUS | DIAMETER) || c.first < 0 {
                continue;
            }
            let id = format!("e{}", c.first);
            let Some(i) = ents.iter().position(|e| e.id == id) else {
                continue;
            };
            let crate::arrangement::Shape::Circle { radius, .. } = ents[i].shape else {
                continue;
            };
            let half = if c.ty == DIAMETER { 2.0 } else { 1.0 };
            if !close(c.value / half, radius) {
                continue;
            }
            let src = Src::Con(sk.into(), ci);
            let lit = crate::py::num(c.value);
            let named = crate::names::ident(&c.name);
            let pname = match &named {
                Some(n) => self.ids.claim_avoiding(&[n], &internal),
                None => {
                    let k = if c.ty == DIAMETER { "dc" } else { "rc" };
                    self.ids.claim(&[&format!("{k}{}", c.first)])
                }
            };
            let t = match self.link_src(&src, D::Len, c.value) {
                Ok(Some((w, from))) => {
                    self.lk.links.push(Link {
                        param: pname.clone(),
                        forge: w.text.clone(),
                        source: from,
                    });
                    w.text
                }
                Ok(None) if named.is_some() => lit,
                Ok(None) => continue,
                Err(why) => {
                    self.lk.warnings.push(why);
                    if named.is_none() {
                        continue;
                    }
                    lit
                }
            };
            // a diameter is its own param, the circle's radius half of it
            let defs = if half == 2.0 {
                let r = self.ids.claim(&[&format!("{pname}_r")]);
                vec![(pname.clone(), t), (r, format!("{pname} / 2"))]
            } else {
                vec![(pname, t)]
            };
            out.insert(i, defs);
        }
        out
    }

    /// A Forge id for a FreeCAD object: its Label, else its Name, else `role`; recorded with both.
    pub(super) fn claim_obj(&mut self, obj: &str, role: &str) -> String {
        let label = self.doc.label(obj);
        let id = self.ids.claim(&[&label, obj, role]);
        self.named.push(Named {
            forge: id.clone(),
            name: obj.into(),
            label,
        });
        id
    }
}

/// Whether the stored value is what a formula must give (it is, but for a cell: none is stored).
fn want_matches_stored(src: &Src) -> bool {
    !matches!(src, Src::Cell(..))
}

pub(super) fn close(a: f64, b: f64) -> bool {
    (a - b).abs() <= 1e-9 * 1f64.max(a.abs()).max(b.abs())
}

/// `-t`: a sign taken off where `t` has one, else put on (bracketing a sum).
fn negate(t: &str) -> String {
    let atom = |x: &str| !x.contains(' ');
    match t.strip_prefix('-') {
        Some(r) if atom(r) => r.into(),
        _ if atom(t) => format!("-{t}"),
        _ => format!("-({t})"),
    }
}

/// Whether a Forge text reads a param: a name not glued to a number as its unit, not a call, not `pi`.
fn reads_a_name(t: &str) -> bool {
    let cs: Vec<char> = t.chars().collect();
    let mut i = 0;
    while i < cs.len() {
        if cs[i].is_ascii_alphabetic() || cs[i] == '_' {
            let st = i;
            while i < cs.len() && (cs[i].is_ascii_alphanumeric() || cs[i] == '_' || cs[i] == '.') {
                i += 1;
            }
            let glued = st > 0 && (cs[st - 1].is_ascii_digit() || cs[st - 1] == '.');
            let call = cs.get(i) == Some(&'(');
            let w: String = cs[st..i].iter().collect();
            if !glued && !call && w != "pi" {
                return true;
            }
        } else {
            i += 1;
        }
    }
    false
}
