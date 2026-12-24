//! Typed errors, warnings and the edit operations that fix them. Nothing here is a free-text
//! message: every variant carries a span and the data a caller needs, and every error lists the
//! typed edits (`Op`) that would remove it. The text an agent reads is rendered from the data.

use crate::syntax::{Key, Seg, Span, Unit};
use crate::values::{Dim, Ty};
use forge_agent::json::Json;

/// A param: shared (no owner) or local to the feature path `owner` (`boss`, `lug.hub`, `bolt[2]`).
#[derive(Clone, Debug, Eq)]
pub struct ParamKey {
    pub owner: Vec<Seg>,
    pub name: String,
}

// by owner, then name; one key (a set's, shared) is itself at once
impl std::hash::Hash for ParamKey {
    fn hash<H: std::hash::Hasher>(&self, h: &mut H) {
        self.owner.hash(h);
        self.name.hash(h);
    }
}
impl PartialEq for ParamKey {
    fn eq(&self, o: &ParamKey) -> bool {
        std::ptr::eq(self, o) || (self.owner == o.owner && self.name == o.name)
    }
}
impl PartialOrd for ParamKey {
    fn partial_cmp(&self, o: &ParamKey) -> Option<std::cmp::Ordering> {
        Some(self.cmp(o))
    }
}
impl Ord for ParamKey {
    fn cmp(&self, o: &ParamKey) -> std::cmp::Ordering {
        if std::ptr::eq(self, o) {
            return std::cmp::Ordering::Equal;
        }
        (&self.owner, &self.name).cmp(&(&o.owner, &o.name))
    }
}

impl PartialOrd for Seg {
    fn partial_cmp(&self, o: &Seg) -> Option<std::cmp::Ordering> {
        Some(self.cmp(o))
    }
}
impl Ord for Seg {
    fn cmp(&self, o: &Seg) -> std::cmp::Ordering {
        (&self.name, &self.index).cmp(&(&o.name, &o.index))
    }
}

pub fn path_text(p: &[Seg]) -> String {
    p.iter()
        .map(|s| {
            if s.index.is_empty() {
                s.name.clone()
            } else {
                let i: Vec<String> = s.index.iter().map(Key::to_string).collect();
                format!("{}[{}]", s.name, i.join(","))
            }
        })
        .collect::<Vec<_>>()
        .join(".")
}

impl std::fmt::Display for ParamKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.owner.is_empty() {
            write!(f, "{}", self.name)
        } else {
            write!(f, "{}.{}", path_text(&self.owner), self.name)
        }
    }
}

impl ParamKey {
    pub fn shared(name: &str) -> ParamKey {
        ParamKey {
            owner: vec![],
            name: name.into(),
        }
    }
    pub fn is_shared(&self) -> bool {
        self.owner.is_empty()
    }
    /// Parses `wall`, `boss.d`, `bolt[2].d`, `lug.hub.r`.
    pub fn parse(s: &str) -> Option<ParamKey> {
        let mut segs = parse_path(s)?;
        let last = segs.pop()?;
        if !last.index.is_empty() {
            return None;
        }
        Some(ParamKey {
            owner: segs,
            name: last.name,
        })
    }
}

/// `bolt[2].hub` as segments.
pub fn parse_path(s: &str) -> Option<Vec<Seg>> {
    let mut out = Vec::new();
    for part in s.split('.') {
        let (name, index) = match part.split_once('[') {
            Some((n, rest)) => {
                let inner = rest.strip_suffix(']')?;
                let idx: Vec<Key> = inner
                    .split(',')
                    .map(|x| {
                        let x = x.trim();
                        x.parse()
                            .map(Key::Ix)
                            .unwrap_or_else(|_| Key::Label(x.to_string()))
                    })
                    .collect();
                (n, idx)
            }
            None => (part, vec![]),
        };
        if name.is_empty() || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
            return None;
        }
        out.push(Seg {
            name: name.into(),
            index,
        });
    }
    Some(out)
}

/// Handles (`@e..`) a refusal names (`Error::Build::at`).
#[derive(Clone, Debug, PartialEq)]
pub struct Handles(pub Vec<String>);

/// A refused size's fix (`Options::fit_sizes`): the param driving it, a value built with it,
/// and, when the search met a refusal below a size that built, where the kernel's answer was
/// not monotone in the size.
#[derive(Clone, Debug, PartialEq)]
pub struct Fit {
    pub param: ParamKey,
    pub value: Literal,
    pub intermittent: Option<Intermittent>,
}

/// Sizes the search found refused below one that built: from `from` (the least such) up to
/// `to` (the least refused above the largest built), refused here and there, so the fix is
/// the largest the search built, not a limit. `why` is the kernel's refusal at `from`.
#[derive(Clone, Debug, PartialEq)]
pub struct Intermittent {
    pub from: f64,
    pub to: f64,
    pub why: String,
}

/// A literal value as a param definition writes it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Literal {
    pub value: f64,
    pub dim: Dim,
}

impl Literal {
    pub fn text(&self) -> String {
        let v = crate::values::fmt(self.value);
        match self.dim {
            Dim::Angle => format!("{v}deg"),
            Dim::Count => format!("count({v})"),
            Dim::Ratio => format!("ratio({v})"),
            _ => v,
        }
    }
}

/// Where a lifted literal's new param lives.
#[derive(Clone, Debug, PartialEq)]
pub enum Scope {
    Shared,
    Local(Vec<Seg>),
}

/// A typed edit of a document. Each is a pure function of (document, op): it changes one
/// defined span (or inserts at one point) and leaves every other byte as it was.
#[derive(Clone, Debug, PartialEq)]
pub enum Op {
    /// The param's whole right-hand side becomes this literal.
    SetParam { param: ParamKey, value: Literal },
    /// The param's whole right-hand side becomes this expression, as written: an equation
    /// (`w / 2 + 1in`, checked to parse and to read only what is bound above it), or what isn't
    /// one number (a section's designation `"SHS 50x50x3"`, a list). SetParam's for a number.
    SetParamText { param: ParamKey, text: String },
    /// `param FEATURE.name = value`, put in above the feature's statement.
    AddLocalParam {
        feature: Vec<Seg>,
        name: String,
        value: Literal,
    },
    /// `param F.x = v` becomes `shared x = v`; uses inside F read the shared param by the same name.
    MakeShared { param: ParamKey },
    /// `param bolt[2].d = <bolt.d's value>` below `param bolt.d`: that instance then has its own.
    SplitInstance { id: Vec<Seg>, param: ParamKey },
    /// A statement put in above the statement making `before` (None: at the end).
    AddFeature { before: Option<String>, text: String },
    /// The statement making `id` taken out.
    DeleteFeature { id: String },
    /// The statement making `id` (and its own params just above it) replaced by `text`, in its
    /// place: a dialog's edit of a statement.
    ReplaceFeature { id: String, text: String },
    /// The statement making `id` moved above the one making `before` (None: to the end).
    MoveFeature { id: String, before: Option<String> },
    /// A loose number replaced by a new param's name, the param defined above.
    LiftLiteral { span: Span, name: String, scope: Scope },
    /// The keyword argument `arg` of the call making feature `id` becomes `text` (put in if the
    /// call has none).
    SetArg { id: String, arg: String, text: String },
    /// A top-level name and every use of it renamed to `to`.
    Rename { from: String, to: String },
    /// The argument `key` of the document's `properties(..)` becomes `text` (put in, and the
    /// statement made, where missing), or with no text is taken out.
    SetProperty { key: String, text: Option<String> },
    /// The statement making `id`, its params, and every statement reading it out of the build,
    /// their lines kept as comments `#~ID ..`.
    Suppress { id: String },
    /// The lines `Suppress {id}` kept as comments put back.
    Unsuppress { id: String },
    /// The name at `span` (a misspelt one) written `to`.
    Respell { span: Span, to: String },
    /// The occurrence `id = part(..)` placed from `file`, and each reference into it written
    /// with the new part's name for it (`remap`: `boss.end` to `knob.end`), as `replace::plan`
    /// proposes and the person accepts.
    ReplaceOccurrence {
        id: String,
        file: String,
        remap: Vec<(String, String)>,
    },
}

impl Op {
    pub fn json(&self) -> Json {
        let lit = |l: &Literal| Json::obj(vec![("value", l.value.into()), ("dim", l.dim.name().into())]);
        let path = |p: &[Seg]| Json::Str(path_text(p));
        let opt = |s: &Option<String>| s.clone().map_or(Json::Null, Json::Str);
        match self {
            Op::SetParam { param, value } => Json::obj(vec![
                ("op", "SetParam".into()),
                ("param", param.to_string().into()),
                ("value", lit(value)),
            ]),
            Op::SetParamText { param, text } => Json::obj(vec![
                ("op", "SetParamText".into()),
                ("param", param.to_string().into()),
                ("text", text.as_str().into()),
            ]),
            Op::AddLocalParam { feature, name, value } => Json::obj(vec![
                ("op", "AddLocalParam".into()),
                ("feature", path(feature)),
                ("name", name.as_str().into()),
                ("value", lit(value)),
            ]),
            Op::MakeShared { param } => Json::obj(vec![
                ("op", "MakeShared".into()),
                ("param", param.to_string().into()),
            ]),
            Op::SplitInstance { id, param } => Json::obj(vec![
                ("op", "SplitInstance".into()),
                ("id", path(id)),
                ("param", param.to_string().into()),
            ]),
            Op::AddFeature { before, text } => Json::obj(vec![
                ("op", "AddFeature".into()),
                ("before", opt(before)),
                ("text", text.as_str().into()),
            ]),
            Op::DeleteFeature { id } => {
                Json::obj(vec![("op", "DeleteFeature".into()), ("id", id.as_str().into())])
            }
            Op::ReplaceFeature { id, text } => Json::obj(vec![
                ("op", "ReplaceFeature".into()),
                ("id", id.as_str().into()),
                ("text", text.as_str().into()),
            ]),
            Op::MoveFeature { id, before } => Json::obj(vec![
                ("op", "MoveFeature".into()),
                ("id", id.as_str().into()),
                ("before", opt(before)),
            ]),
            Op::SetArg { id, arg, text } => Json::obj(vec![
                ("op", "SetArg".into()),
                ("id", id.as_str().into()),
                ("arg", arg.as_str().into()),
                ("text", text.as_str().into()),
            ]),
            Op::SetProperty { key, text } => Json::obj(vec![
                ("op", "SetProperty".into()),
                ("key", key.as_str().into()),
                ("text", opt(text)),
            ]),
            Op::Suppress { id } => Json::obj(vec![("op", "Suppress".into()), ("id", id.as_str().into())]),
            Op::Unsuppress { id } => Json::obj(vec![("op", "Unsuppress".into()), ("id", id.as_str().into())]),
            Op::Respell { span, to } => Json::obj(vec![
                ("op", "Respell".into()),
                ("span", span_json(*span)),
                ("to", to.as_str().into()),
            ]),
            Op::ReplaceOccurrence { id, file, remap } => Json::obj(vec![
                ("op", "ReplaceOccurrence".into()),
                ("id", id.as_str().into()),
                ("file", file.as_str().into()),
                (
                    "remap",
                    Json::Arr(
                        remap
                            .iter()
                            .map(|(a, b)| {
                                Json::obj(vec![("from", a.as_str().into()), ("to", b.as_str().into())])
                            })
                            .collect(),
                    ),
                ),
            ]),
            Op::Rename { from, to } => Json::obj(vec![
                ("op", "Rename".into()),
                ("from", from.as_str().into()),
                ("to", to.as_str().into()),
            ]),
            Op::LiftLiteral { span, name, scope } => Json::obj(vec![
                ("op", "LiftLiteral".into()),
                ("span", span_json(*span)),
                ("name", name.as_str().into()),
                (
                    "scope",
                    match scope {
                        Scope::Shared => "shared".into(),
                        Scope::Local(p) => path(p),
                    },
                ),
            ]),
        }
    }

    /// Reads an op from its JSON form (what `json` writes).
    pub fn from_json(j: &Json) -> Option<Op> {
        let s = |k: &str| j.get(k).and_then(Json::str).map(str::to_string);
        let lit = |k: &str| {
            let v = j.get(k)?;
            Some(Literal {
                value: v.get("value")?.num()?,
                dim: Dim::from_name(v.get("dim")?.str()?)?,
            })
        };
        Some(match s("op")?.as_str() {
            "SetParam" => Op::SetParam {
                param: ParamKey::parse(&s("param")?)?,
                value: lit("value")?,
            },
            "SetParamText" => Op::SetParamText {
                param: ParamKey::parse(&s("param")?)?,
                text: s("text")?,
            },
            "AddLocalParam" => Op::AddLocalParam {
                feature: parse_path(&s("feature")?)?,
                name: s("name")?,
                value: lit("value")?,
            },
            "MakeShared" => Op::MakeShared {
                param: ParamKey::parse(&s("param")?)?,
            },
            "SplitInstance" => Op::SplitInstance {
                id: parse_path(&s("id")?)?,
                param: ParamKey::parse(&s("param")?)?,
            },
            "AddFeature" => Op::AddFeature {
                before: s("before"),
                text: s("text")?,
            },
            "DeleteFeature" => Op::DeleteFeature { id: s("id")? },
            "ReplaceFeature" => Op::ReplaceFeature {
                id: s("id")?,
                text: s("text")?,
            },
            "SetArg" => Op::SetArg {
                id: s("id")?,
                arg: s("arg")?,
                text: s("text")?,
            },
            "SetProperty" => Op::SetProperty {
                key: s("key")?,
                text: s("text"),
            },
            "Rename" => Op::Rename {
                from: s("from")?,
                to: s("to")?,
            },
            "Suppress" => Op::Suppress { id: s("id")? },
            "Unsuppress" => Op::Unsuppress { id: s("id")? },
            "MoveFeature" => Op::MoveFeature {
                id: s("id")?,
                before: s("before"),
            },
            "ReplaceOccurrence" => Op::ReplaceOccurrence {
                id: j.get("id")?.str()?.to_string(),
                file: j.get("file")?.str()?.to_string(),
                remap: match j.get("remap") {
                    Some(Json::Arr(xs)) => xs
                        .iter()
                        .map(|x| Some((x.get("from")?.str()?.to_string(), x.get("to")?.str()?.to_string())))
                        .collect::<Option<Vec<_>>>()?,
                    _ => vec![],
                },
            },
            "Respell" => {
                let sp = j.get("span")?;
                Op::Respell {
                    span: Span {
                        lo: sp.get("lo")?.num()? as u32,
                        hi: sp.get("hi")?.num()? as u32,
                    },
                    to: s("to")?,
                }
            }
            "LiftLiteral" => {
                let sp = j.get("span")?;
                let span = Span {
                    lo: sp.get("lo")?.num()? as u32,
                    hi: sp.get("hi")?.num()? as u32,
                };
                let scope = match s("scope")?.as_str() {
                    "shared" => Scope::Shared,
                    p => Scope::Local(parse_path(p)?),
                };
                Op::LiftLiteral {
                    span,
                    name: s("name")?,
                    scope,
                }
            }
            _ => return None,
        })
    }
}

pub fn span_json(s: Span) -> Json {
    Json::obj(vec![("lo", (s.lo as f64).into()), ("hi", (s.hi as f64).into())])
}

#[derive(Clone, Debug, PartialEq)]
pub enum SyntaxError {
    BadNumber {
        span: Span,
    },
    UnknownUnit {
        span: Span,
    },
    OpenString {
        span: Span,
    },
    BadChar {
        span: Span,
    },
    Expected {
        what: &'static str,
        expected: crate::syntax::TermSet,
        span: Span,
    },
    ParamWithoutOwner {
        span: Span,
        name: String,
    },
    AssignToNonName {
        span: Span,
    },
    /// Expressions or blocks nested deeper than the parser goes (`syntax::fast::MAX_DEPTH`).
    TooDeep {
        span: Span,
    },
    KeywordNotName {
        span: Span,
    },
    PositionalAfterKeyword {
        span: Span,
    },
    /// A word that became a keyword (`at`) used as a name: fix `Rename`.
    ReservedWord {
        span: Span,
        word: &'static str,
    },
}

/// The static rules. Each can be switched off (`Rules`), so loosening one is a small change.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rule {
    /// Numbers live only in `shared` and `param` definitions.
    LiteralsInParams,
    /// A local param is seen only by its feature and what that makes.
    ScopedParams,
    /// World planes and coordinates only for the first feature.
    WorldOnlyFirst,
    /// No function calls itself, directly or through others.
    NoRecursion,
    /// Every feature is named by an assignment.
    NamedFeatures,
    /// Loop instances are keyed by a range's index or a keyed loop's label, never a list position.
    KeyedIds,
    /// No selection by where things lie (extreme along a direction).
    NoPositionalSelection,
    /// No name is bound twice, in any enclosing scope.
    SingleAssignment,
}

impl Rule {
    pub fn name(self) -> &'static str {
        match self {
            Rule::LiteralsInParams => "literals-in-params",
            Rule::ScopedParams => "scoped-params",
            Rule::WorldOnlyFirst => "world-only-first",
            Rule::NoRecursion => "no-recursion",
            Rule::NamedFeatures => "named-features",
            Rule::KeyedIds => "keyed-ids",
            Rule::NoPositionalSelection => "no-positional-selection",
            Rule::SingleAssignment => "single-assignment",
        }
    }
}

/// A sketch entity's kind, for errors about what a constraint takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EntKind {
    Point,
    Line,
    Circle,
    Arc,
    Spline,
    Loop,
    /// A face of the sketch's arrangement, by a point in it (`S.region(at:)`).
    Region,
}

/// What an expect line measures.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Metric {
    Volume,
    Area,
    Faces,
    Edges,
    Bodies,
    Valid,
    Mass,
    BboxSize,
    /// Round holes in the finished part (`forge_agent::features::holes`).
    Holes,
    /// The material's area in a section at z = V (`forge_agent::features::section`).
    SectionArea,
}

impl Metric {
    pub fn name(self) -> &'static str {
        match self {
            Metric::Volume => "volume",
            Metric::Area => "area",
            Metric::Faces => "faces",
            Metric::Edges => "edges",
            Metric::Bodies => "bodies",
            Metric::Valid => "valid",
            Metric::Mass => "mass",
            Metric::BboxSize => "bbox",
            Metric::Holes => "holes",
            Metric::SectionArea => "section_area",
        }
    }
}

/// An anchor role a feature exports.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Start,
    End,
    Side,
    Axis,
    Faces,
    Edges,
    Floor,
    Wall,
    /// A counterbore's wall and floor, a countersink's cone.
    Bore,
    Seat,
    Sink,
    /// A thread's flanks, root flat and chamfer.
    Flanks,
    RootFlat,
    Chamfer,
    /// A text's letter tops (embossed).
    Top,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Error {
    /// The document changed after the editor checked an edit.
    StaleEdit,
    Syntax(SyntaxError),
    /// A static rule broken.
    LooseLiteral {
        span: Span,
        value: f64,
        unit: Unit,
        owner: Option<Vec<Seg>>,
        rule: Rule,
    },
    WorldAfterFirst {
        span: Span,
        first: String,
        rule: Rule,
    },
    Recursion {
        span: Span,
        func: String,
        rule: Rule,
    },
    UnnamedFeature {
        span: Span,
        kind: &'static str,
        rule: Rule,
    },
    /// A feature or entity made in a loop over a plain list: its position is no id.
    PositionalId {
        span: Span,
        rule: Rule,
    },
    /// A selection by where things lie, which an unrelated edit can retarget.
    PositionalSelection {
        span: Span,
        rule: Rule,
    },
    /// A function that ran out of its call budget (recursion allowed).
    Fuel {
        span: Span,
        func: String,
        budget: usize,
    },
    ParamOutOfScope {
        span: Span,
        param: ParamKey,
        used_in: Vec<Seg>,
        value: Literal,
        rule: Rule,
    },
    /// A type error: the value is not of the type the place needs.
    WrongType {
        span: Span,
        what: &'static str,
        want: Ty,
        found: Ty,
    },
    /// Two dimensions that do not combine (a Length plus an Angle, a size as a count).
    DimMismatch {
        span: Span,
        op: &'static str,
        left: Dim,
        right: Dim,
    },
    WrongDim {
        span: Span,
        what: &'static str,
        want: Dim,
        found: Dim,
    },
    NotWhole {
        span: Span,
        value: f64,
    },
    BadValue {
        span: Span,
        what: &'static str,
        value: f64,
    },
    /// A through-spline's points `index` and the next (the first, closing a closed one) within the
    /// kernel's tolerance of each other: the curve through them has no parameter between them.
    SplinePointsMeet {
        span: Span,
        index: usize,
    },
    UnknownName {
        span: Span,
        name: String,
        /// The nearest name in reach (two edits or fewer), the fix's respelling.
        near: Option<String>,
    },
    UnknownMember {
        span: Span,
        ty: Ty,
        member: String,
    },
    UnknownArg {
        span: Span,
        func: &'static str,
        arg: String,
    },
    MissingArg {
        span: Span,
        func: &'static str,
        arg: &'static str,
    },
    TooManyArgs {
        span: Span,
        func: String,
        max: usize,
    },
    NotCallable {
        span: Span,
        found: Ty,
    },
    Rebind {
        span: Span,
        name: String,
        first: Span,
    },
    /// A param or name that would hide a built-in function or constant.
    ShadowsBuiltin {
        span: Span,
        name: String,
    },
    ParamTwice {
        span: Span,
        param: ParamKey,
        first: Span,
    },
    DuplicateId {
        span: Span,
        id: String,
        first: Span,
    },
    /// Two features whose ids the kernel names by one number (`build::history_id`): each would
    /// select and round the other's entities as its own. `first` made `other`.
    HistoryIdClash {
        span: Span,
        id: String,
        other: String,
        first: Span,
    },
    /// Respell at a span that is not exactly one read of a name: a binder (Rename's), a member,
    /// or a part of a token.
    NotARead {
        span: Span,
        text: String,
    },
    IndexOut {
        span: Span,
        index: i64,
        len: usize,
    },
    ReturnOutsideFn {
        span: Span,
    },
    /// A sketch-only call outside a sketch block, or a 3D one inside.
    WrongPlace {
        span: Span,
        func: &'static str,
        needs_sketch: bool,
    },
    OtherSketch {
        span: Span,
        sketch: String,
        here: String,
    },
    WrongEntity {
        span: Span,
        want: EntKind,
        found: EntKind,
    },
    /// The sketch's regions: none, or several when the feature names none.
    Regions {
        span: Span,
        sketch: String,
        count: usize,
    },
    SketchConflict {
        span: Span,
        sketch: String,
        rows: Vec<Span>,
    },
    SketchNotSolved {
        span: Span,
        sketch: String,
        residual: f64,
    },
    SketchKernel {
        span: Span,
        sketch: String,
        error: forge_sketch::SketchError,
    },
    SketchProfile {
        span: Span,
        sketch: String,
        error: forge_sketch::ExtractError,
    },
    /// `S.region(at:)` found no region there, or the curves round it can't be cut.
    SketchRegion {
        span: Span,
        sketch: String,
        error: forge_sketch::RegionError,
    },
    /// The kernel refused the feature.
    Build {
        span: Span,
        id: String,
        error: forge_model::RegenError,
        /// The largest value of the param driving a refused size that builds (`Options::fit_sizes`).
        fit: Option<Box<Fit>>,
        /// The edges the kernel named in its refusal, as handles (`@e..`) on the part as it stood
        /// before the feature: `query F '@e..' --at` the feature before finds them. Boxed: the
        /// error stays small.
        at: Option<Box<Handles>>,
    },
    /// A tapered extrude whose outline closes up before its depth (a lint): built to where it
    /// closes, the pyramid or ridge its walls make, `at` from its sketch where `depth` was asked.
    /// The fixes, `[depth, angle]`: the param driving the depth set to `at`, or the one driving
    /// the taper set to the largest angle that reaches the depth.
    TaperCloses {
        span: Span,
        id: String,
        at: f64,
        depth: f64,
        fixes: [Option<Box<(ParamKey, Literal)>>; 2],
    },
    /// A role anchor whose faces the part no longer has.
    NoFace {
        span: Span,
        id: String,
        role: Role,
    },
    NotPlanar {
        span: Span,
        id: String,
        role: Role,
    },
    /// A table of configurations that is not one (a row unnamed or twice, rows of different
    /// keys, two tables).
    Configs {
        span: Span,
        why: String,
    },
    /// An assembly's `bom(..)` the table can't be made from: a column or level it has no word
    /// for, or a second one.
    Bom {
        span: Span,
        why: String,
    },
    /// A configuration chosen that the table has no row for.
    UnknownConfig {
        span: Span,
        name: String,
        rows: Vec<String>,
    },
    /// `SetParam` on a param that measures the part: its value follows the geometry.
    MeasuredParam {
        param: ParamKey,
    },
    /// A measured value (`A.distance(B)`, `F.area`, ..) that cannot be read off the part.
    Measure {
        span: Span,
        what: &'static str,
    },
    /// A face taken as a loft's profile that cannot be one: not flat, bounded by curves other
    /// than lines and arcs, or (tangent) with neighbours that lean off square to it.
    FaceProfile {
        span: Span,
        why: &'static str,
    },
    /// A selection that picked nothing.
    EmptySelection {
        span: Span,
    },
    /// An expect line the part fails.
    ExpectFailed {
        span: Span,
        metric: Metric,
        measured: f64,
        cmp: crate::syntax::Cmp,
        limit: f64,
        tol: f64,
    },
    UnknownMetric {
        span: Span,
        metric: String,
    },
    /// An expect line whose limit is the measured value to the last digit: copied from a run, so
    /// it checks nothing the author meant.
    ExpectCopied {
        span: Span,
        metric: Metric,
        value: f64,
    },
    /// An edit op naming a param or feature the document lacks, or a name already taken.
    UnknownParam {
        param: ParamKey,
    },
    UnknownFeature {
        id: String,
    },
    NotAStatement {
        id: String,
    },
    NameTaken {
        name: String,
    },
    /// Adding, deleting or moving statements would change what a reader reads: `reader` (the
    /// statement at `span`) mentions `name`.
    StillRead {
        name: String,
        reader: String,
        span: Span,
    },
    /// A sketch's edit takes out an entity a later statement (`reader`, at `span`) reads as
    /// `sketch.entity`.
    EntityStillRead {
        sketch: String,
        entity: String,
        reader: String,
        span: Span,
    },
    /// A function's local, a loop variable or a sketch's entity named as a top-level name.
    ShadowsTopLevel {
        span: Span,
        name: String,
    },
    /// The op's value has another dimension than the param it sets.
    EditDim {
        param: ParamKey,
        want: Dim,
        found: Dim,
    },
    /// A value no part has: not finite, or past `eval::MAX_MAGNITUDE` (1e12 mm or a count) or
    /// `eval::MAX_ANGLE` (1e5 radians). The kernel's measures and its loops mean nothing there.
    TooLarge {
        span: Span,
        value: f64,
    },
    /// An edit's value is NaN or infinite: no literal writes it.
    NotFinite {
        param: ParamKey,
        value: f64,
    },
    /// Sheet metal: the kernel's refusals and the language's own (`sheet.rs`).
    Sheet(Box<crate::sheet::SheetErr>),
    /// Thermoforming: the kernel's refusals and the language's own (`thermo.rs`).
    Thermo(Box<crate::thermo::ThermoErr>),
    /// Weldments: the frame rule's refusals and the language's own (`weld.rs`).
    Weld(Box<crate::weld::WeldErr>),
    /// A used file (`uses.rs`): missing, cyclic, misplaced, failing, or the target of an edit.
    Use(Box<crate::uses::UseErr>),
    // ---- shapes (sweep, coil, loft, shell, draft, offset, rib, face fillets, balls) ----
    /// An option that cannot apply with another the call was given (a taper with a through
    /// extent, a sweep both extended and cut off at a face, three of a coil's sizes).
    NotWith {
        span: Span,
        func: &'static str,
        arg: &'static str,
        with: &'static str,
    },
    /// A taper on an outline with a free curve (spline) side: the kernel's draft has no exact
    /// leaning form for it.
    TaperOnCurve {
        span: Span,
        sketch: String,
    },
    /// Path piece `index` does not start where the one before it ends.
    PathGap {
        span: Span,
        index: usize,
    },
    /// Profile `profile` of a loft has `got` loops (outline and holes) where the first has `want`.
    LoftLoops {
        span: Span,
        profile: usize,
        want: usize,
        got: usize,
    },
    /// A loft profile whose segment count cannot be matched by splitting (only free curves).
    LoftCurves {
        span: Span,
        profile: usize,
    },
    /// A rail's point that is not a corner of the loft's first profile.
    NotAVertex {
        span: Span,
    },
    /// A hole's or bore's mouth a later fillet rounded: its rim is smooth, nothing to chamfer.
    MouthRounded {
        span: Span,
        id: String,
    },
    /// A face set that must be one face (a full round's sides and middle).
    OneFace {
        span: Span,
        what: &'static str,
        count: usize,
    },
    /// An error of a wired feature (holes, threads, patterns, work features, bodies, text,
    /// imports, projections): feat_error.rs.
    Feat(crate::feat_error::FeatError),
    /// A standard part asked for that the tables do not hold (`std(..)`).
    Std(Box<crate::stdparts::Located>),
    /// An assembly's typed error (`asm.rs`).
    Asm(Box<crate::asm::AsmNote>),
    /// iProperties and materials (`props.rs`).
    Props(Box<crate::props::PropErr>),
    Schematic(Box<crate::schematic::Fault>),
}

impl Error {
    pub fn span(&self) -> Option<Span> {
        use Error::*;
        match self {
            Syntax(s) => Some(match s {
                SyntaxError::BadNumber { span }
                | SyntaxError::UnknownUnit { span }
                | SyntaxError::OpenString { span }
                | SyntaxError::BadChar { span }
                | SyntaxError::Expected { span, .. }
                | SyntaxError::ParamWithoutOwner { span, .. }
                | SyntaxError::AssignToNonName { span }
                | SyntaxError::TooDeep { span }
                | SyntaxError::KeywordNotName { span }
                | SyntaxError::PositionalAfterKeyword { span }
                | SyntaxError::ReservedWord { span, .. } => *span,
            }),
            LooseLiteral { span, .. }
            | WorldAfterFirst { span, .. }
            | Recursion { span, .. }
            | UnnamedFeature { span, .. }
            | PositionalId { span, .. }
            | PositionalSelection { span, .. }
            | Fuel { span, .. }
            | TooLarge { span, .. }
            | ParamOutOfScope { span, .. }
            | WrongType { span, .. }
            | DimMismatch { span, .. }
            | WrongDim { span, .. }
            | NotWhole { span, .. }
            | BadValue { span, .. }
            | SplinePointsMeet { span, .. }
            | UnknownName { span, .. }
            | UnknownMember { span, .. }
            | UnknownArg { span, .. }
            | MissingArg { span, .. }
            | TooManyArgs { span, .. }
            | NotCallable { span, .. }
            | Rebind { span, .. }
            | ShadowsBuiltin { span, .. }
            | ParamTwice { span, .. }
            | DuplicateId { span, .. }
            | HistoryIdClash { span, .. }
            | NotARead { span, .. }
            | IndexOut { span, .. }
            | ReturnOutsideFn { span }
            | WrongPlace { span, .. }
            | OtherSketch { span, .. }
            | WrongEntity { span, .. }
            | Regions { span, .. }
            | SketchConflict { span, .. }
            | SketchNotSolved { span, .. }
            | SketchKernel { span, .. }
            | SketchProfile { span, .. }
            | SketchRegion { span, .. }
            | Build { span, .. }
            | TaperCloses { span, .. }
            | NoFace { span, .. }
            | NotPlanar { span, .. }
            | FaceProfile { span, .. }
            | Measure { span, .. }
            | Configs { span, .. }
            | Bom { span, .. }
            | UnknownConfig { span, .. }
            | EmptySelection { span }
            | ExpectFailed { span, .. }
            | UnknownMetric { span, .. }
            | ExpectCopied { span, .. }
            | StillRead { span, .. }
            | EntityStillRead { span, .. }
            | ShadowsTopLevel { span, .. }
            | NotWith { span, .. }
            | TaperOnCurve { span, .. }
            | PathGap { span, .. }
            | LoftLoops { span, .. }
            | LoftCurves { span, .. }
            | NotAVertex { span }
            | MouthRounded { span, .. }
            | OneFace { span, .. } => Some(*span),
            Feat(e) => Some(e.span()),
            Std(e) => Some(e.span()),
            Asm(n) => Some(n.span),
            UnknownParam { .. }
            | UnknownFeature { .. }
            | NotAStatement { .. }
            | NameTaken { .. }
            | EditDim { .. }
            | StaleEdit
            | NotFinite { .. }
            | MeasuredParam { .. } => None,
            Sheet(e) => e.span(),
            Thermo(e) => e.span(),
            Weld(e) => e.span(),
            Use(e) => e.span(),
            Props(e) => e.span(),
            Schematic(e) => {
                if e.file.is_none() {
                    Some(e.span)
                } else {
                    None
                }
            }
        }
    }

    /// The variant's name: what tests and callers match on.
    pub fn kind(&self) -> &'static str {
        use Error::*;
        match self {
            Syntax(SyntaxError::ReservedWord { .. }) => "ReservedWord",
            Syntax(_) => "Syntax",
            LooseLiteral { .. } => "LooseLiteral",
            WorldAfterFirst { .. } => "WorldAfterFirst",
            Recursion { .. } => "Recursion",
            UnnamedFeature { .. } => "UnnamedFeature",
            PositionalId { .. } => "PositionalId",
            PositionalSelection { .. } => "PositionalSelection",
            Fuel { .. } => "Fuel",
            ParamOutOfScope { .. } => "ParamOutOfScope",
            WrongType { .. } => "WrongType",
            DimMismatch { .. } => "DimMismatch",
            WrongDim { .. } => "WrongDim",
            NotWhole { .. } => "NotWhole",
            BadValue { .. } => "BadValue",
            SplinePointsMeet { .. } => "SplinePointsMeet",
            UnknownName { .. } => "UnknownName",
            UnknownMember { .. } => "UnknownMember",
            UnknownArg { .. } => "UnknownArg",
            MissingArg { .. } => "MissingArg",
            TooManyArgs { .. } => "TooManyArgs",
            NotCallable { .. } => "NotCallable",
            Rebind { .. } => "Rebind",
            ShadowsBuiltin { .. } => "ShadowsBuiltin",
            ParamTwice { .. } => "ParamTwice",
            DuplicateId { .. } => "DuplicateId",
            HistoryIdClash { .. } => "HistoryIdClash",
            NotARead { .. } => "NotARead",
            IndexOut { .. } => "IndexOut",
            ReturnOutsideFn { .. } => "ReturnOutsideFn",
            WrongPlace { .. } => "WrongPlace",
            OtherSketch { .. } => "OtherSketch",
            WrongEntity { .. } => "WrongEntity",
            Regions { .. } => "Regions",
            SketchConflict { .. } => "SketchConflict",
            SketchNotSolved { .. } => "SketchNotSolved",
            SketchKernel { .. } => "SketchKernel",
            SketchProfile { .. } => "SketchProfile",
            SketchRegion { .. } => "SketchRegion",
            Build { .. } => "Build",
            TaperCloses { .. } => "TaperCloses",
            NoFace { .. } => "NoFace",
            NotPlanar { .. } => "NotPlanar",
            FaceProfile { .. } => "FaceProfile",
            Measure { .. } => "Measure",
            MeasuredParam { .. } => "MeasuredParam",
            Configs { .. } => "Configs",
            Bom { .. } => "Bom",
            UnknownConfig { .. } => "UnknownConfig",
            EmptySelection { .. } => "EmptySelection",
            ExpectFailed { .. } => "ExpectFailed",
            UnknownMetric { .. } => "UnknownMetric",
            ExpectCopied { .. } => "ExpectCopied",
            UnknownParam { .. } => "UnknownParam",
            UnknownFeature { .. } => "UnknownFeature",
            NotAStatement { .. } => "NotAStatement",
            NameTaken { .. } => "NameTaken",
            StillRead { .. } => "StillRead",
            EntityStillRead { .. } => "EntityStillRead",
            ShadowsTopLevel { .. } => "ShadowsTopLevel",
            StaleEdit => "StaleEdit",
            EditDim { .. } => "EditDim",
            NotFinite { .. } => "NotFinite",
            TooLarge { .. } => "TooLarge",
            Sheet(e) => e.kind(),
            Thermo(e) => e.kind(),
            Weld(e) => e.kind(),
            Use(e) => e.kind(),
            Props(e) => e.kind(),
            Schematic(e) => e.kind,
            NotWith { .. } => "NotWith",
            TaperOnCurve { .. } => "TaperOnCurve",
            PathGap { .. } => "PathGap",
            LoftLoops { .. } => "LoftLoops",
            LoftCurves { .. } => "LoftCurves",
            NotAVertex { .. } => "NotAVertex",
            OneFace { .. } => "OneFace",
            MouthRounded { .. } => "MouthRounded",
            Feat(e) => e.kind(),
            Std(e) => e.kind(),
            Asm(n) => n.kind(),
        }
    }

    /// The typed edits that would remove this error (possibly none).
    pub fn fixes(&self) -> Vec<Op> {
        use Error::*;
        match self {
            Syntax(SyntaxError::ReservedWord { word, .. }) => vec![Op::Rename {
                from: (*word).into(),
                to: format!("{word}_1"),
            }],
            LooseLiteral {
                span, owner, value, ..
            } => {
                let name = format!("v{}", crate::values::fmt(*value).replace(['.', '-'], "_"));
                let mut out = vec![];
                if let Some(o) = owner {
                    out.push(Op::LiftLiteral {
                        span: *span,
                        name: name.clone(),
                        scope: Scope::Local(o.clone()),
                    });
                }
                out.push(Op::LiftLiteral {
                    span: *span,
                    name,
                    scope: Scope::Shared,
                });
                out
            }
            ParamOutOfScope {
                param,
                used_in,
                value,
                ..
            } => vec![
                Op::AddLocalParam {
                    feature: used_in.clone(),
                    name: param.name.clone(),
                    value: *value,
                },
                Op::MakeShared { param: param.clone() },
            ],
            // what reads the entity goes too, or the edit keeps it
            EntityStillRead { reader, .. } => vec![Op::DeleteFeature { id: reader.clone() }],
            // a size too big for where it goes: as large as builds
            Build { fit: Some(fit), .. } => vec![Op::SetParam {
                param: fit.param.clone(),
                value: fit.value,
            }],
            // a round that shrinks to nothing builds at no size: the part as it was without it
            Build {
                id,
                error:
                    forge_model::RegenError::Fillet {
                        error: forge_ops::FilletError::Tangency { .. },
                        ..
                    },
                fit: None,
                ..
            } => vec![Op::DeleteFeature { id: id.clone() }],
            // as deep as it closes, or as steep as reaches the depth
            TaperCloses { fixes, .. } => fixes
                .iter()
                .flatten()
                .map(|f| Op::SetParam {
                    param: f.0.clone(),
                    value: f.1,
                })
                .collect(),
            // a misspelt name: the nearest in reach
            UnknownName {
                span, near: Some(n), ..
            } if span.hi > span.lo => vec![Op::Respell {
                span: *span,
                to: n.clone(),
            }],
            ShadowsBuiltin { name, .. } => vec![Op::Rename {
                from: name.clone(),
                to: format!("{name}_1"),
            }],
            Sheet(e) => e.fixes(),
            Thermo(e) => e.fixes(),
            Weld(e) => e.fixes(),
            Feat(e) => e.fixes(),
            Std(e) => e.fixes(),
            Asm(n) => n.fixes(),
            Props(e) => e.fixes(),
            Schematic(_) => Vec::new(),
            _ => vec![],
        }
    }

    /// What a person may want under the text, on hover or in a detail: a failed expect's line as
    /// written (`expect interferences = 0`), its text being in words.
    pub fn detail(&self) -> Option<String> {
        match self {
            Error::ExpectFailed {
                metric,
                cmp,
                limit,
                tol,
                ..
            } => Some(format!(
                "expect {}",
                crate::expect_words::raw(metric.name(), *cmp, *limit, *tol)
            )),
            Error::Asm(n) => n.issue.detail(),
            _ => None,
        }
    }

    /// A one-line rendering of the data, for people and agents reading text.
    pub fn text(&self) -> String {
        use Error::*;
        match self {
            Syntax(s) => match s {
                SyntaxError::BadNumber { .. } => "a malformed number".into(),
                SyntaxError::UnknownUnit { .. } => "unknown unit (mm, in, deg)".into(),
                SyntaxError::OpenString { .. } => "a string not closed".into(),
                SyntaxError::BadChar { .. } => "a character Forge does not use".into(),
                SyntaxError::Expected { what, .. } => format!("expected {what}"),
                SyntaxError::ParamWithoutOwner { name, .. } => {
                    format!("param {name} has no owner: `param FEATURE.{name} = ..` or `shared {name} = ..`")
                }
                SyntaxError::AssignToNonName { .. } => "only a name can be assigned".into(),
                SyntaxError::TooDeep { .. } => {
                    "nested too deep: an expression or block deeper than 400 levels (a chain `a + b + ..` counts each link)".into()
                }
                SyntaxError::KeywordNotName { .. } => "a keyword argument is a name".into(),
                SyntaxError::PositionalAfterKeyword { .. } => {
                    "a positional argument after a keyword one".into()
                }
                SyntaxError::ReservedWord { word, .. } => {
                    format!("`{word}` is a keyword now and cannot be a name: rename it")
                }
            },
            TaperCloses { id, at, depth, .. } => format!(
                "{id}: the taper closes at depth {} before {}: built to where its walls meet",
                crate::values::fmt(*at),
                crate::values::fmt(*depth)
            ),
            LooseLiteral { value, rule, .. } => format!(
                "loose number {}: numbers live in shared/param definitions [{}]",
                crate::values::fmt(*value),
                rule.name()
            ),
            WorldAfterFirst { first, rule, .. } => {
                format!(
                    "world placement after the first feature ({first}); place on an anchor [{}]",
                    rule.name()
                )
            }
            Recursion { func, rule, .. } => format!("{func} calls itself [{}]", rule.name()),
            PositionalId { rule, .. } => format!(
                "made in a loop over a plain list: loop over a range (ids name[i]) or a keyed map {{a: .., b: ..}} (ids name[a]) [{}]",
                rule.name()
            ),
            PositionalSelection { rule, .. } => format!(
                "selection by position (extreme) retargets when unrelated features move; select by role or between faces [{}]",
                rule.name()
            ),
            Fuel { func, budget, .. } => match func.as_str() {
                "statements" | "features" => format!("the run makes more than {budget} {func}"),
                "subassembly text" => format!("the subassemblies placed hold more than {budget} bytes of text"),
                "nested placements" => format!("files place one another more than {budget} deep"),
                "nested evaluation" => format!("expressions nest more than {budget} deep in evaluation"),
                _ => format!("{func} ran past its budget of {budget} calls"),
            },
            UnnamedFeature { kind, rule, .. } => {
                format!(
                    "a {kind} feature needs a name: `name = {kind}(..)` [{}]",
                    rule.name()
                )
            }
            ParamOutOfScope {
                param, used_in, rule, ..
            } => format!(
                "{param} is local to {}, used in {} [{}]",
                path_text(&param.owner),
                if used_in.is_empty() {
                    "top level".into()
                } else {
                    path_text(used_in)
                },
                rule.name()
            ),
            WrongType {
                what, want, found, ..
            } => format!("{what}: needs {want:?}, found {found:?}"),
            DimMismatch { op, left, right, .. } => format!("{left:?} {op} {right:?}: dimensions differ"),
            WrongDim {
                what, want, found, ..
            } => format!("{what}: needs a {want:?}, found a {found:?}"),
            NotWhole { value, .. } => format!("{value} is not a whole number"),
            BadValue { what, value, .. } => format!("{what} cannot be {}", crate::values::fmt(*value)),
            SplinePointsMeet { index, .. } => {
                format!("the spline's points {index} and {} are one point", index + 1)
            }
            // the header URDF setups had before: what to write instead
            UnknownName { name, .. } if name == crate::urdf::RETIRED_HEADER => format!(
                "unknown name {name}: `{name}` is not a document header; a URDF setup starts with `{}` (name the file ASSEMBLY{})",
                crate::urdf::HEADER,
                crate::urdf::SETUP_SUFFIX
            ),
            UnknownName { name, .. } => format!("unknown name {name}"),
            UnknownMember { ty, member, .. } => format!("{ty:?} has no member {member}"),
            UnknownArg { func, arg, .. } => format!("{func} takes no argument {arg}"),
            MissingArg { func, arg, .. } => format!("{func} needs {arg}"),
            TooManyArgs { func, max, .. } => format!("{func} takes at most {max} arguments"),
            NotCallable { found, .. } => format!("a {found:?} is not a function"),
            Rebind { name, .. } => format!("{name} is already defined"),
            ShadowsBuiltin { name, .. } => {
                format!("{name} would hide the built-in {name}; pick another name")
            }
            ParamTwice { param, .. } => format!("{param} is defined twice"),
            DuplicateId { id, .. } => format!("feature id {id} is made twice"),
            HistoryIdClash { id, other, .. } => {
                format!("features {other} and {id} have one kernel name (history id); rename one")
            }
            NotARead { text, .. } => {
                format!("Respell takes a whole read of a name, not `{text}`; Rename renames a binder")
            }
            IndexOut { index, len, .. } => format!("index {index} out of 0..{len}"),
            ReturnOutsideFn { .. } => "return outside a function".into(),
            WrongPlace {
                func, needs_sketch, ..
            } => {
                if *needs_sketch {
                    format!("{func} belongs in a sketch block")
                } else {
                    format!("{func} does not belong in a sketch block")
                }
            }
            OtherSketch { sketch, here, .. } => format!("a point of sketch {sketch} used in sketch {here}"),
            WrongEntity { want, found, .. } => format!("needs a {want:?}, found a {found:?}"),
            Regions { sketch, count, .. } => format!("sketch {sketch} has {count} regions; name one"),
            SketchConflict { sketch, rows, .. } => format!("sketch {sketch}: {} rows conflict", rows.len()),
            SketchNotSolved { sketch, residual, .. } => {
                format!("sketch {sketch} does not solve ({residual:e})")
            }
            SketchKernel { sketch, error, .. } => format!("sketch {sketch}: {}", words(error)),
            SketchProfile { sketch, error, .. } => format!("sketch {sketch}: {}", words(error)),
            SketchRegion { sketch, error, .. } => format!("sketch {sketch}: {}", region_words(error)),
            Build { id, error, fit, at, .. } => {
                let mut t = format!("{id}: the kernel refused it: {}", regen_text(error));
                if let Some(at) = at {
                    t.push_str(&format!(" (at {}, on the part before {id})", at.0.join(" ")));
                }
                if let Some(Intermittent { from, to, why }) = fit.as_ref().and_then(|f| f.intermittent.as_ref()) {
                    let (n, v) = (forge_agent::short, fit.as_ref().map_or(0.0, |f| f.value.value));
                    t.push_str(&format!(
                        "; the search for the largest that builds met refusals below sizes that built, the least at {} \
                         (the kernel: {why}), so up to {} the kernel's answer is not monotone in \
                         the size: {} is the largest verified, not a limit",
                        n(*from), n(*to), n(v)
                    ));
                }
                t
            }
            NoFace { id, role, .. } => format!("{id}.{role:?}: no such face on the part here"),
            NotPlanar { id, role, .. } => format!("{id}.{role:?} is not planar"),
            FaceProfile { why, .. } => format!("the face can't be a loft's profile: {why}"),
            Measure { what, .. } => format!("can't measure it: {what}"),
            MeasuredParam { param } => format!(
                "{param} measures the part, so its value follows the geometry: edit what it measures, or replace its definition by hand"
            ),
            Configs { why, .. } => format!("configurations: {why}"),
            Bom { why, .. } => format!("the bill of materials: {why}"),
            UnknownConfig { name, rows, .. } => {
                format!("no configuration {name:?}: the table has {}", rows.join(", "))
            }
            EmptySelection { .. } => "the selection picks nothing".into(),
            ExpectFailed {
                metric,
                measured,
                cmp,
                limit,
                tol,
                ..
            } => crate::expect_words::words(metric.name(), *cmp, *limit, *tol, *measured),
            UnknownMetric { metric, .. } => format!("unknown metric {metric}"),
            ExpectCopied { metric, value, .. } => format!(
                "expect {} is the measured {} exactly: state the intended value and a tolerance",
                metric.name(),
                crate::values::fmt(*value)
            ),
            UnknownParam { param } => format!("no param {param}"),
            UnknownFeature { id } => format!("no feature {id}"),
            NotAStatement { id } => format!("{id} is made inside a loop or call, not by its own statement"),
            NameTaken { name } => format!("{name} is taken"),
            StillRead { name, reader, .. } => {
                format!("{reader} reads {name}: the edit would change what it reads")
            }
            EntityStillRead {
                sketch,
                entity,
                reader,
                ..
            } => {
                format!(
                    "{reader} reads {sketch}.{entity}: keep {entity} in the sketch, or change what reads it"
                )
            }
            ShadowsTopLevel { name, .. } => format!("{name} is a top-level name; a local may not hide it"),
            StaleEdit => "The document changed. Apply the edit again on the current version.".into(),
            EditDim { param, want, found } => format!("{param} is a {want:?}; the value is a {found:?}"),
            NotFinite { param, value } => {
                format!("{param} cannot be set to {value}: only a finite number is written")
            }
            TooLarge { value, .. } => {
                format!("{value:e} is past any part's size or count (at most 1e12 mm or items, 1e5 radians)")
            }
            Sheet(e) => e.text(),
            Thermo(e) => e.text(),
            Weld(e) => e.text(),
            Use(e) => e.text(),
            Props(e) => e.text(),
            Schematic(e) => e.message.clone(),
            NotWith { func, arg, with, .. } => format!("{func}: {arg} does not apply with {with}"),
            TaperOnCurve { sketch, .. } => format!(
                "sketch {sketch}'s outline has a spline side: a taper has no exact form on it (draw it of lines and arcs, or loft to a smaller outline)"
            ),
            PathGap { index, .. } => format!("path piece {index} does not start where the one before ends"),
            LoftLoops {
                profile, want, got, ..
            } => format!("loft profile {profile} has {got} loops, the first {want}"),
            LoftCurves { profile, .. } => {
                format!("loft profile {profile}: too few segments, and only splines to split")
            }
            NotAVertex { .. } => "a rail starts at a corner of the first profile".into(),
            OneFace { what, count, .. } => format!("{what} must be one face, found {count}"),
            MouthRounded { id, .. } => format!(
                "{id}'s mouth was rounded by a later fillet: its rim is smooth (leave the mouth's edge out of that fillet's selection)"
            ),
            Feat(e) => e.text(),
            Std(e) => e.text(),
            Asm(n) => n.text(),
        }
    }

    pub fn json(&self, src: &str) -> Json {
        let mut f: Vec<(&str, Json)> = vec![("kind", self.kind().into())];
        if let Some(sp) = self.span() {
            let (l0, c0, l1, c1) = sp.lines(src);
            f.push((
                "span",
                Json::obj(vec![
                    ("lo", (sp.lo as f64).into()),
                    ("hi", (sp.hi as f64).into()),
                    ("line", (l0 as f64).into()),
                    ("col", (c0 as f64).into()),
                    ("end_line", (l1 as f64).into()),
                    ("end_col", (c1 as f64).into()),
                ]),
            ));
        }
        f.extend(self.data());
        f.push(("text", self.text().into()));
        f.push(("fixes", Json::Arr(self.fixes().iter().map(Op::json).collect())));
        Json::obj(f)
    }

    /// The variant's fields as JSON.
    fn data(&self) -> Vec<(&'static str, Json)> {
        use Error::*;
        let s = |x: &str| Json::Str(x.into());
        match self {
            TaperCloses { id, at, depth, .. } => {
                vec![("id", s(id)), ("at", (*at).into()), ("depth", (*depth).into())]
            }
            LooseLiteral { value, rule, .. } => vec![("value", (*value).into()), ("rule", s(rule.name()))],
            WorldAfterFirst { first, rule, .. } => vec![("first", s(first)), ("rule", s(rule.name()))],
            Recursion { func, rule, .. } => vec![("func", s(func)), ("rule", s(rule.name()))],
            UnnamedFeature { kind, rule, .. } => vec![("feature_kind", s(kind)), ("rule", s(rule.name()))],
            ParamOutOfScope {
                param, used_in, rule, ..
            } => vec![
                ("param", s(&param.to_string())),
                ("used_in", s(&path_text(used_in))),
                ("rule", s(rule.name())),
            ],
            WrongType {
                what, want, found, ..
            } => vec![
                ("what", s(what)),
                ("want", s(&format!("{want:?}"))),
                ("found", s(&format!("{found:?}"))),
            ],
            DimMismatch { op, left, right, .. } => {
                vec![
                    ("op", s(op)),
                    ("left", s(left.name())),
                    ("right", s(right.name())),
                ]
            }
            WrongDim {
                what, want, found, ..
            } => {
                vec![
                    ("what", s(what)),
                    ("want", s(want.name())),
                    ("found", s(found.name())),
                ]
            }
            NotWhole { value, .. } => vec![("value", (*value).into())],
            BadValue { what, value, .. } => vec![("what", s(what)), ("value", (*value).into())],
            SplinePointsMeet { index, .. } => vec![("index", (*index as f64).into())],
            UnknownName { name, .. } => vec![("name", s(name))],
            UnknownMember { ty, member, .. } => vec![("type", s(&format!("{ty:?}"))), ("member", s(member))],
            UnknownArg { func, arg, .. } => vec![("func", s(func)), ("arg", s(arg))],
            MissingArg { func, arg, .. } => vec![("func", s(func)), ("arg", s(arg))],
            DuplicateId { id, .. } => vec![("id", s(id))],
            Build { id, at: Some(at), .. } => vec![
                ("id", s(id)),
                ("edges", Json::Arr(at.0.iter().map(|a| s(a)).collect())),
            ],
            Build { id, .. } => vec![("id", s(id))],
            HistoryIdClash { id, other, .. } => vec![("id", s(id)), ("other", s(other))],
            NotARead { text, .. } => vec![("text", s(text))],
            NoFace { id, role, .. } | NotPlanar { id, role, .. } => {
                vec![("id", s(id)), ("role", s(&format!("{role:?}")))]
            }
            ExpectFailed {
                metric,
                measured,
                cmp,
                limit,
                tol,
                ..
            } => vec![
                ("metric", s(metric.name())),
                ("measured", (*measured).into()),
                ("limit", (*limit).into()),
                ("tol", (*tol).into()),
                (
                    "expect",
                    s(&crate::expect_words::raw(metric.name(), *cmp, *limit, *tol)),
                ),
            ],
            Regions { sketch, count, .. } => vec![("sketch", s(sketch)), ("count", (*count as f64).into())],
            SketchConflict { sketch, rows, .. } => vec![
                ("sketch", s(sketch)),
                ("rows", Json::Arr(rows.iter().map(|r| span_json(*r)).collect())),
            ],
            UnknownParam { param } | EditDim { param, .. } => vec![("param", s(&param.to_string()))],
            NotFinite { param, value } => {
                vec![("param", s(&param.to_string())), ("value", s(&value.to_string()))]
            }
            TooLarge { value, .. } => vec![("value", s(&value.to_string()))],
            UnknownFeature { id } | NotAStatement { id } => vec![("id", s(id))],
            StillRead { name, reader, .. } => vec![("name", s(name)), ("reader", s(reader))],
            EntityStillRead {
                sketch,
                entity,
                reader,
                ..
            } => vec![
                ("sketch", s(sketch)),
                ("entity", s(entity)),
                ("reader", s(reader)),
            ],
            ShadowsTopLevel { name, .. } => vec![("name", s(name))],
            Sheet(e) => e.data(),
            Thermo(e) => e.data(),
            Weld(e) => e.data(),
            Use(e) => e.data(),
            Props(e) => e.data(),
            Schematic(e) => vec![
                ("file", e.file.clone().map_or(Json::Null, Into::into)),
                ("source_span", span_json(e.span)),
            ],
            NotWith { func, arg, with, .. } => vec![("func", s(func)), ("arg", s(arg)), ("with", s(with))],
            TaperOnCurve { sketch, .. } => vec![("sketch", s(sketch))],
            PathGap { index, .. } => vec![("index", (*index as f64).into())],
            LoftLoops {
                profile, want, got, ..
            } => vec![
                ("profile", (*profile as f64).into()),
                ("want", (*want as f64).into()),
                ("got", (*got as f64).into()),
            ],
            LoftCurves { profile, .. } => vec![("profile", (*profile as f64).into())],
            OneFace { what, count, .. } => vec![("what", s(what)), ("count", (*count as f64).into())],
            MouthRounded { id, .. } => vec![("id", s(id))],
            Feat(e) => e.data(),
            Std(e) => e.data(),
            Asm(n) => n.data(),
            _ => vec![],
        }
    }
}

/// Typed warnings: the build went on.
#[derive(Clone, Debug, PartialEq)]
pub enum Warning {
    /// A rule set to lint: the same typed data and fixes as the error, not blocking.
    Lint(Error),
    /// A sketch with freedom left: its points that can still move.
    UnderConstrained { span: Span, sketch: String, dof: usize },
    /// A param nothing reads.
    UnusedParam { span: Span, param: ParamKey },
    /// A feature that changed nothing (a cut that misses, an add inside the part).
    NoEffect { span: Span, id: String },
    /// A sheet's kernel warning or shop violation, with fixes (`sheet.rs`).
    Sheet(Box<crate::sheet::SheetNote>),
    /// A thermoform's shop check, with fixes (`thermo.rs`).
    Thermo(Box<crate::thermo::ThermoNote>),
    /// An assembly's warning (redundancy, interference) or information (intended contact).
    Asm(Box<crate::asm::AsmNote>),
    /// A decal's faces gone, its centre off them, its map wrong for them (`decal.rs`).
    Decal(Box<crate::decal::DecalNote>),
}

impl Warning {
    pub fn json(&self, src: &str) -> Json {
        if let Warning::Lint(e) = self {
            let mut j = e.json(src);
            if let Json::Obj(f) = &mut j {
                f.insert(1, ("severity".into(), "lint".into()));
            }
            return j;
        }
        if let Warning::Sheet(n) = self {
            return n.json(src);
        }
        if let Warning::Asm(n) = self {
            return n.json(src);
        }
        if let Warning::Thermo(n) = self {
            return n.json(src);
        }
        if let Warning::Decal(n) = self {
            let (l, c, ..) = n.span.lines(src);
            return Json::obj(vec![
                ("kind", n.issue.kind().into()),
                ("severity", "warning".into()),
                ("id", n.id.as_str().into()),
                ("message", n.issue.words().into()),
                ("line", (l as f64).into()),
                ("col", (c as f64).into()),
                ("fixes", Json::Arr(n.fixes.iter().map(Op::json).collect())),
            ]);
        }
        let (kind, span, mut data): (&str, Span, Vec<(&str, Json)>) = match self {
            Warning::Lint(_)
            | Warning::Sheet(_)
            | Warning::Asm(_)
            | Warning::Thermo(_)
            | Warning::Decal(_) => {
                unreachable!("above")
            }
            Warning::UnderConstrained { span, sketch, dof } => (
                "UnderConstrained",
                *span,
                vec![("sketch", sketch.as_str().into()), ("dof", (*dof as f64).into())],
            ),
            Warning::UnusedParam { span, param } => {
                ("UnusedParam", *span, vec![("param", param.to_string().into())])
            }
            Warning::NoEffect { span, id } => ("NoEffect", *span, vec![("id", id.as_str().into())]),
        };
        let (l, c, ..) = span.lines(src);
        data.insert(0, ("kind", kind.into()));
        data.insert(1, ("severity", "warning".into()));
        data.push(("line", (l as f64).into()));
        data.push(("col", (c as f64).into()));
        data.push(("fixes", Json::Arr(vec![])));
        Json::obj(data)
    }
}

/// A kernel refusal in words: the boolean's own text, else the error's variant names.
pub(crate) fn regen_text(e: &forge_model::RegenError) -> String {
    use forge_model::{EditError, RegenError as G};
    match e {
        G::Boolean { error, .. }
        | G::Edit {
            error: EditError::Boolean(error),
            ..
        } => error.to_string(),
        G::Import { file, .. } => format!("no solid in {file:?}"),
        G::NotClosed { what, .. } => format!("{what} is gone, so the part is no closed solid"),
        G::MissingEdge { name, .. } => format!("the part has no edge {name:?}"),
        G::Bodies { count } => format!("the part ends as {count} bodies, not one"),
        G::Body {
            error: forge_model::BodyError::Pieces { pieces },
            ..
        } => format!(
            "the end trim would leave the member in {pieces} pieces: trim it to what lies across its end"
        ),
        G::Body {
            error: forge_model::BodyError::Unsupported(what),
            ..
        } => format!("{what} is not supported"),
        G::Extent { error, .. } => extent_text(error),
        G::Sweep {
            error: forge_ops::SweepError::RoundCorner { .. },
            ..
        } => "a round corner takes a profile that is one circle centred on the path: give corners: \"miter\""
            .into(),
        G::Sweep {
            error: forge_ops::SweepError::Kink { .. },
            ..
        } => "the path has a gap, or turns straight back on itself, where one piece meets the next".into(),
        G::Sweep {
            error: forge_ops::SweepError::SelfIntersecting,
            ..
        } => "the path runs the sweep into itself".into(),
        G::Pattern {
            error: forge_model::PatternError::Unsupported(what),
            ..
        } => format!("{what} is not supported"),
        G::Fillet {
            error: forge_ops::FilletError::Tangency { .. },
            ..
        } => "fillet: tangency: the round shrinks to nothing where the edge's two faces turn \
              tangent (as where two bores of one size cross): no radius rounds it; pick the edges \
              without it, or make the bores differ in size"
            .into(),
        G::Fillet { error, .. } => format!("fillet: {}", words(error)),
        _ => words(e),
    }
}

/// Why a feature's end could not be found, in words. Exhaustive: a new variant needs its words.
fn extent_text(e: &forge_model::ExtentError) -> String {
    use forge_model::ExtentError as X;
    match e {
        X::NoNextFace => "nothing lies ahead of it to end at".into(),
        X::NotAhead => "the face it ends at is not wholly ahead of the sketch".into(),
        X::NeverHits => "it runs along the face it should end at, so never meets it".into(),
        X::NotCovered => "the face it ends at doesn't cover the whole profile".into(),
        X::Ambiguous => "the profile meets different faces first, so its end isn't one face".into(),
        X::ThroughJoins => "through all, joined to the part, has no end".into(),
        X::NoFace => "the face or plane it ends at is not an earlier one".into(),
        X::NotPlanar => "a revolve can end only at a flat face".into(),
        X::NotSquare => "the plane it ends at isn't square to its travel".into(),
        X::AlreadyThere => "the sketch already lies on that plane".into(),
        X::AlongSketch => "its direction lies in the sketch's plane".into(),
        X::BadSize => "its distance or angle must be above zero, and at most a whole turn".into(),
        X::Unsupported(w) => format!("{w} is not supported"),
    }
}

/// What `S.region(at:)` couldn't do, in words with its place.
fn region_words(e: &forge_sketch::RegionError) -> String {
    use forge_sketch::RegionError as E;
    match e {
        E::Outside { at } => format!(
            "({}, {}) lies in no closed region; put `at:` inside the curves that bound the one you mean",
            forge_agent::short(at.x),
            forge_agent::short(at.y)
        ),
        E::CrossesSpline { .. } => {
            "a spline or ellipse crosses another curve: a region can't be cut from it yet; trim it to meet at its ends"
                .into()
        }
        E::Overlap { .. } => "two curves lie along each other: delete or trim one".into(),
        o => words(o),
    }
}

/// An error's Debug text as words, without its data: `Boolean { .. }` is "boolean",
/// `Profile(NotClosed)` is "profile: not closed", `Unsupported("a cone")` is "unsupported: a cone".
pub fn words(e: &impl std::fmt::Debug) -> String {
    let d = format!("{e:?}");
    let mut out: Vec<String> = vec![];
    let mut rest = d.as_str();
    loop {
        if let Some(q) = rest.strip_prefix('"') {
            out.push(q.split('"').next().unwrap_or("").to_string());
            break;
        }
        let n = rest
            .find(|c: char| !c.is_ascii_alphanumeric() && c != '_')
            .unwrap_or(rest.len());
        let (id, tail) = rest.split_at(n);
        if !id.starts_with(|c: char| c.is_ascii_uppercase()) {
            break;
        }
        let mut w = String::new();
        for c in id.chars() {
            if c.is_ascii_uppercase() && !w.is_empty() {
                w.push(' ');
            }
            w.push(c.to_ascii_lowercase());
        }
        out.push(w);
        // a field-less wrapper goes on into what it wraps; fields are data, not words
        match tail.strip_prefix('(') {
            Some(t) => rest = t,
            None => break,
        }
    }
    out.join(": ")
}
