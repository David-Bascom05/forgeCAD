//! forge-post: toolpaths to NC text through a data dialect, and back.
//!
//! One fixed engine, no scripting. A dialect (data/*.toml) says which words and codes exist,
//! their templates, the digits, and for each canned cycle whether the control has it (a template),
//! or it is expanded into moves (`expand`), or refused (`refuse`, a typed error with a fix).
//!
//! Numbers are printed from exact integer quantisation: each coordinate is the nearest integer
//! multiple of 10^-decimals (ties to even), computed from the f64's exact binary value, and then
//! its digits are written. No float formatting is involved, so the text is the same bits on every
//! target.
//!
//! The round trip (G6 of research/cam/design.md): `quantize` gives the program in integer
//! units; `motions` is what a control does with it (cycles expanded by the one expansion
//! below); `print` writes it; `read` parses our own text back to motions. The obligation, tested
//! on every dialect: read(print(q)) = motions(q), exactly. The path the checks must hold for is
//! therefore motions(quantize(g)), the rounded path, never g itself.
//!
//! A post's options (`PostOptions`, `Dialect::with`) change the dialect itself:
//! - fewer decimals, never more than the control's increment;
//! - line numbers on or off (off refused where every block is numbered);
//! - no safe start, with the modes it would have set in `assumes_modes`;
//! - inches: the dialect's cited `units_inch` code in place of `units_mm` (`{units}` in its header
//!   templates), lengths and feeds quantised exactly from mm (x · 10^k · 10 / 254, ties to even)
//!   at its `inch_decimals` and `inch_feed_decimals`. Integer units are then 10^-k inch
//!   (`QProgram::mm_per_unit`), and the reader refuses the other unit's code.
//!
//! The round trip holds for the dialect they return.
use forge_cam_geom::big::Nat;
use forge_cam_geom::real::Dy;
use forge_tooling::toml::{self, Table, num, text, texts};

pub const DIALECTS: [(&str, &str); 13] = [
    ("fanuc", include_str!("../data/fanuc.toml")),
    ("haas", include_str!("../data/haas.toml")),
    ("haas-hsm", include_str!("../data/haas-hsm.toml")),
    ("linuxcnc", include_str!("../data/linuxcnc.toml")),
    ("grbl", include_str!("../data/grbl.toml")),
    ("siemens", include_str!("../data/siemens.toml")),
    ("heidenhain", include_str!("../data/heidenhain.toml")),
    ("pathpilot", include_str!("../data/pathpilot.toml")),
    ("mach3", include_str!("../data/mach3.toml")),
    ("mach4", include_str!("../data/mach4.toml")),
    ("centroid-cnc12", include_str!("../data/centroid-cnc12.toml")),
    ("masso", include_str!("../data/masso.toml")),
    ("sinumerik-840d", include_str!("../data/sinumerik-840d.toml")),
];

/// Controls whose dialect we cannot restate: no openly published programming manual gives the
/// codes a post needs (research/cam/posts/BLOCKED.md). Asking for one is a typed refusal with
/// the reason, never a guessed dialect.
pub const UNAVAILABLE: [(&str, &str); 5] = [
    (
        "brother",
        "no open programming manual for Brother CNC-C00/D00 (it ships with the machine); Brother's public FAQs give 19 of 31 codes but not spindle M3/M4/M5, arcs, dwell or the drilling cycles",
    ),
    (
        "mazak-eia",
        "Mazak's EIA/ISO programming manuals are behind the MPower customer login; no open source gives the codes",
    ),
    (
        "mazak-eia-lathe",
        "Mazak's EIA/ISO programming manuals are behind the MPower customer login; no open source gives the codes",
    ),
    (
        "syntec",
        "Syntec's programming manuals need a syntecclub.com login; no open source gives the codes",
    ),
    (
        "okuma-osp",
        "Okuma OSP programming manuals come through distributors or on the control; no open source gives the codes",
    ),
];

/// The most decimals a dialect may give a word: more than any control writes, and 10^k stays
/// exact in f64 (so a value's scaling is the same bits on every target, whatever powi does).
pub const MAX_DECIMALS: u32 = 6;

/// A dialect's decimal count `key`: a whole number from 0 to [`MAX_DECIMALS`], else why not.
pub fn decimals_of(key: &str, v: f64) -> Result<u32, String> {
    if v.fract() == 0.0 && (0.0..=MAX_DECIMALS as f64).contains(&v) {
        Ok(v as u32)
    } else {
        Err(format!("`{key}` is {v}: a whole number from 0 to {MAX_DECIMALS}"))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum PostError {
    Dialect(String),
    /// A real control whose dialect is not available, and why.
    Unavailable {
        name: String,
        reason: String,
    },
    UnknownDialect {
        name: String,
        known: Vec<String>,
    },
    /// The dialect cannot do this: what, and the fix.
    Unsupported {
        what: String,
        fix: String,
    },
    /// A number past what the dialect's words can hold.
    Range {
        what: String,
        value: f64,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Point {
    Always,
    Never,
    Full,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Dialect {
    pub name: String,
    pub extension: String,
    pub decimals: u32,
    pub feed_decimals: u32,
    pub point: Point,
    /// Where each code comes from (`[[dialect.cite]]`): a dialect restated from a control maker's
    /// manual cites every code it uses (`cite_required = true`).
    pub cites: Vec<Cite>,
    /// The modes this dialect's program assumes the control is in at its start, because the
    /// safe start that would set them is left out (`PostOptions::safe_start = Some(false)`): the
    /// safe start's lines. Empty when the program sets them itself.
    pub assumes_modes: Vec<String>,
    /// Lengths and feeds in inches (`PostOptions::inch`): `decimals` and `feed_decimals` are then
    /// the inch ones, and the program's integer units 10^-decimals inch.
    pub inch: bool,
    /// A user's own post (`Dialect::user`, a project's `cam/posts/NAME.toml`): its codes are the
    /// user's, cited by no source; the program says so in its reply.
    pub user: bool,
    t: Table,
}

/// The most a user's post file may hold, in bytes.
pub const USER_MAX: usize = 64 * 1024;

/// Every `{name}` in a template.
fn placeholders(s: &str) -> Vec<&str> {
    let mut out = vec![];
    let mut rest = s;
    while let Some(i) = rest.find('{') {
        let Some(j) = rest[i..].find('}') else { break };
        out.push(&rest[i + 1..i + j]);
        rest = &rest[i + j + 1..];
    }
    out
}

/// The strings of a value (a template or a list of them).
fn strings(v: &toml::Val) -> Vec<&str> {
    match v {
        toml::Val::Str(s) => vec![s.as_str()],
        toml::Val::Arr(a) => a.iter().flat_map(strings).collect(),
        _ => vec![],
    }
}

/// The keys the built-in dialects set, and the placeholders their templates use: what a user's
/// post may say (nothing else is read, so nothing else may be written).
fn builtin_words() -> (
    std::collections::BTreeSet<String>,
    std::collections::BTreeSet<String>,
) {
    let mut keys: std::collections::BTreeSet<String> = KEYS.iter().map(|k| k.to_string()).collect();
    let mut holes = std::collections::BTreeSet::new();
    for (_, src) in DIALECTS {
        let Ok(root) = toml::parse(src) else { continue };
        let Some(toml::Val::Table(t)) = root.get("dialect") else {
            continue;
        };
        for (k, v) in t {
            keys.insert(k.clone());
            for s in strings(v) {
                for h in placeholders(s) {
                    holes.insert(h.to_string());
                }
            }
        }
    }
    (keys, holes)
}

/// What a post may change of its dialect (`Dialect::with`). None keeps the dialect's own.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PostOptions {
    /// Inch: the dialect's cited inch code (`units_inch`) in place of its mm one, lengths and
    /// feeds in inches at its inch decimals (refused where no source gives the code).
    pub inch: bool,
    /// Coordinate digits after the point, at most the dialect's (its control's increment).
    pub decimals: Option<u32>,
    /// Feed digits after the point, at most the dialect's.
    pub feed_decimals: Option<u32>,
    /// N-words on or off (off refused where the control numbers every block).
    pub line_numbers: Option<bool>,
    /// The dialect's safe start written, or left out (then `assumes_modes` lists its lines).
    pub safe_start: Option<bool>,
}

/// One code's source: the dialect key (`dwell`, `cycle_peck`, ...), the document and where in it.
#[derive(Clone, Debug, PartialEq)]
pub struct Cite {
    pub key: String,
    /// `published` (the manual states it) or `refused` (not in any open manual: the post refuses it)
    pub status: String,
    pub source: String,
    pub taken: String,
    pub r#where: String,
    pub note: String,
}

/// The template keys a dialect may set; with `cite_required`, each one it sets is cited.
pub const KEYS: [&str; 61] = [
    "program_open",
    "program_close",
    "comment",
    "line_numbers",
    "block_end",
    "safe_start",
    "tool_change",
    "length_comp",
    "spindle_cw",
    "spindle_ccw",
    "spindle_stop",
    "wcs",
    "arc",
    "retract_home",
    "program_stop",
    "optional_stop",
    "coolant_flood",
    "coolant_mist",
    "coolant_through",
    "coolant_off",
    "dwell",
    "cycle_drill",
    "cycle_dwell",
    "cycle_peck",
    "cycle_chipbreak",
    "cycle_tap",
    "cycle_ream",
    "cycle_next",
    "cycle_cancel",
    "point",
    "decimals",
    "comment_eol",
    "read_g_ignore",
    "read_g_skip",
    "read_words",
    "coolant_through_off",
    "sign",
    "g_digits",
    "tool_word",
    "line_numbers_required",
    "units_mm",
    "units_inch",
    "inch_decimals",
    "inch_feed_decimals",
    // cutter radius compensation (CAM-2D-FINISH): G41/G42 with the register, G40, and what the
    // control does at an outside corner under it (`arc` or `intersection`), where the first move
    // under it ends (`comp_entry`: `norm`, displaced perpendicular to the next block; or
    // `perpendicular`, to the entry move itself) and the turn below which a corner gets neither
    // (`comp_corner_tolerance`, radians); comp is posted only where the first five are set and cited (no tolerance: exact)
    "comp_left",
    "comp_right",
    "comp_off",
    "comp_corner",
    "comp_entry",
    "comp_corner_tolerance",
    "probe_move",
    "probe_on",
    "probe_off",
    "probe_protected",
    "probe_surface",
    // indexing (3+2): the rotary axes' rapid block (`{abc}`: B30. C90.), and a tilted-plane
    // function the dialect's control has that no source has been read for (refused, named)
    "rotary_index",
    "rotary_modulo",
    "work_plane",
    // a tilted frame (SINUMERIK: TRAORI, AROT per axis, TRAFOOF)
    "frame_on",
    "frame_rot",
    "frame_off",
];

impl Dialect {
    pub fn get(name: &str) -> Result<Dialect, PostError> {
        for (n, s) in DIALECTS {
            if n == name {
                return Dialect::parse(s);
            }
        }
        if let Some((_, why)) = UNAVAILABLE.iter().find(|(n, _)| *n == name) {
            return Err(PostError::Unavailable {
                name: name.to_string(),
                reason: why.to_string(),
            });
        }
        Err(PostError::UnknownDialect {
            name: name.to_string(),
            known: DIALECTS.iter().map(|d| d.0.to_string()).collect(),
        })
    }

    /// A user's own post: a `[dialect]` table in the built-ins' format (docs/posts.md), read as
    /// data only. Sandboxed: at most `USER_MAX` bytes; only the keys the built-in dialects set
    /// and only the placeholders their templates use (anything else would be ignored, or printed
    /// as it stands, so it is refused); its name is no built-in's or refused control's. No code
    /// runs and nothing else is read. Its programs are posted, read back and certified as any.
    pub fn user(src: &str) -> Result<Dialect, PostError> {
        if src.len() > USER_MAX {
            return Err(PostError::Dialect(format!(
                "the file is {} bytes, more than a post's {USER_MAX}",
                src.len()
            )));
        }
        let mut d = Dialect::parse(src)?;
        if DIALECTS.iter().any(|(n, _)| *n == d.name) || UNAVAILABLE.iter().any(|(n, _)| *n == d.name) {
            return Err(PostError::Dialect(format!(
                "name = \"{}\" is a built-in post's: give your own post a name of its own",
                d.name
            )));
        }
        let (keys, holes) = builtin_words();
        for (k, v) in &d.t {
            if !keys.contains(k) {
                return Err(PostError::Dialect(format!(
                    "`{k}` is not a post key (docs/posts.md lists them)"
                )));
            }
            for s in strings(v) {
                for h in placeholders(s) {
                    if !holes.contains(h) {
                        return Err(PostError::Dialect(format!(
                            "`{k}` uses {{{h}}}, which no post fills (docs/posts.md lists them)"
                        )));
                    }
                }
            }
        }
        d.user = true;
        Ok(d)
    }

    /// The source text of a built-in dialect (a user's post starts from a copy of one).
    pub fn builtin_src(name: &str) -> Option<&'static str> {
        DIALECTS.iter().find(|(n, _)| *n == name).map(|(_, s)| *s)
    }

    pub fn parse(src: &str) -> Result<Dialect, PostError> {
        let root =
            toml::parse(src).map_err(|e| PostError::Dialect(format!("line {}: {}", e.line, e.what)))?;
        let t = match root.get("dialect") {
            Some(toml::Val::Table(t)) => t.clone(),
            _ => return Err(PostError::Dialect("no [dialect] table".into())),
        };
        let name = text(&t, "name")
            .ok_or_else(|| PostError::Dialect("no name".into()))?
            .to_string();
        let decimals = num(&t, "decimals").ok_or_else(|| PostError::Dialect("no decimals".into()))?;
        let decimals = decimals_of("decimals", decimals).map_err(PostError::Dialect)?;
        let point = match text(&t, "point").unwrap_or("always") {
            "always" => Point::Always,
            "never" => Point::Never,
            "full" => Point::Full,
            p => return Err(PostError::Dialect(format!("point = `{p}`"))),
        };
        let mut cites = Vec::new();
        for c in toml::tables(&t, "cite") {
            let key = text(c, "key").ok_or_else(|| PostError::Dialect("a cite with no key".into()))?;
            if !KEYS.contains(&key) {
                return Err(PostError::Dialect(format!("cite `{key}` names no dialect key")));
            }
            let status = text(c, "status").unwrap_or("published");
            if !["published", "refused"].contains(&status) {
                return Err(PostError::Dialect(format!("cite `{key}`: status `{status}`")));
            }
            let source = text(c, "source").unwrap_or("");
            if status == "published" && (source.is_empty() || text(c, "taken").is_none()) {
                return Err(PostError::Dialect(format!(
                    "cite `{key}`: a published code needs source and taken"
                )));
            }
            cites.push(Cite {
                key: key.to_string(),
                status: status.to_string(),
                source: source.to_string(),
                taken: text(c, "taken").unwrap_or("").to_string(),
                r#where: text(c, "where").unwrap_or("").to_string(),
                note: text(c, "note").unwrap_or("").to_string(),
            });
        }
        if t.get("cite_required") == Some(&toml::Val::Bool(true)) {
            for k in KEYS {
                if t.contains_key(k) && !cites.iter().any(|c| c.key == k) {
                    return Err(PostError::Dialect(format!("`{k}` is set but not cited")));
                }
            }
        }
        Ok(Dialect {
            cites,
            assumes_modes: Vec::new(),
            inch: false,
            user: false,
            extension: text(&t, "extension").unwrap_or("nc").to_string(),
            feed_decimals: decimals_of("feed_decimals", num(&t, "feed_decimals").unwrap_or(1.0))
                .map_err(PostError::Dialect)?,
            name,
            decimals,
            point,
            t,
        })
    }

    /// The dialect with a post's options: every change is one the dialect allows, else a typed
    /// refusal with its fix; the result is what `quantize`, `print`, `read` and `round_trip` take,
    /// so the certified text is the one written.
    pub fn with(&self, o: &PostOptions) -> Result<Dialect, PostError> {
        let mut d = self.clone();
        if o.inch && !self.inch {
            let code = self.s("units_inch");
            let refused = self
                .cites
                .iter()
                .find(|c| c.key == "units_inch" && c.status == "refused");
            if code.is_empty() || refused.is_some() || self.s("units_mm").is_empty() {
                let why = refused.map(|c| format!(": {}", c.note)).unwrap_or_default();
                return Err(PostError::Unsupported {
                    what: format!("inch output ({}{why})", self.name),
                    fix: "post in mm (units: \"mm\")".into(),
                });
            }
            d.inch = true;
            // as every decimal count, at most MAX_DECIMALS (the default one more than the mm's)
            let k = |key: &str, mm: u32| match self.n(key) {
                Some(x) => decimals_of(key, x).map_err(PostError::Dialect),
                None => Ok((mm + 1).min(MAX_DECIMALS)),
            };
            d.decimals = k("inch_decimals", self.decimals)?;
            d.feed_decimals = k("inch_feed_decimals", self.feed_decimals)?;
        }
        let (dk, fk) = (d.decimals, d.feed_decimals);
        if let Some(k) = o.decimals {
            if k > dk {
                return Err(PostError::Unsupported {
                    what: format!("{k} decimals: {} writes at most {dk}", self.name),
                    fix: format!("decimals: {dk} or fewer"),
                });
            }
            d.decimals = k;
        }
        if let Some(k) = o.feed_decimals {
            if k > fk {
                return Err(PostError::Unsupported {
                    what: format!("{k} feed decimals: {} writes at most {fk}", self.name),
                    fix: format!("feed_decimals: {fk} or fewer"),
                });
            }
            d.feed_decimals = k;
        }
        if let Some(on) = o.line_numbers {
            if !on && self.t.get("line_numbers_required") == Some(&toml::Val::Bool(true)) {
                return Err(PostError::Unsupported {
                    what: format!("no line numbers: {} numbers every block", self.name),
                    fix: "line_numbers: true".into(),
                });
            }
            d.t.insert("line_numbers".into(), toml::Val::Bool(on));
        }
        if o.safe_start == Some(false) {
            d.assumes_modes = self.lines("safe_start");
            d.t.remove("safe_start");
        }
        Ok(d)
    }

    fn s(&self, k: &str) -> &str {
        text(&self.t, k).unwrap_or("")
    }
    /// The code that sets the program's units (`{units}` in the header templates).
    fn units(&self) -> &str {
        if self.inch {
            self.s("units_inch")
        } else {
            self.s("units_mm")
        }
    }
    /// A template as the dialect sets it ("" if unset; "refuse" / "expand" for cycles).
    pub fn template(&self, k: &str) -> &str {
        self.s(k)
    }
    /// Whether the dialect writes a multi-line key (program_open, retract_home, ...).
    pub fn has_lines(&self, k: &str) -> bool {
        !self.lines(k).is_empty()
    }
    /// A coordinate word's digits: `sign = "always"` writes + on non-negative values (X+10).
    fn coord(&self, q: Q) -> String {
        let s = digits(q, self.decimals, self.point);
        if self.s("sign") == "always" && q >= 0 {
            format!("+{s}")
        } else {
            s
        }
    }
    /// A motion G word: `g_digits = 2` writes G00 .. G03.
    fn g(&self, g: u32) -> String {
        if self.n("g_digits") == Some(2.0) {
            format!("G{g:02}")
        } else {
            format!("G{g}")
        }
    }
    /// A template that may be one line or several (an array).
    fn tpl_lines(&self, k: &str) -> Vec<String> {
        match self.t.get(k) {
            Some(toml::Val::Str(x)) => vec![x.clone()],
            _ => self.lines(k),
        }
    }
    fn lines(&self, k: &str) -> Vec<String> {
        texts(&self.t, k).unwrap_or_default()
    }
    fn n(&self, k: &str) -> Option<f64> {
        num(&self.t, k)
    }
}

/// Canned hole cycles.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CycleKind {
    Drill,
    Dwell,
    Peck,
    ChipBreak,
    Tap,
    Ream,
}

impl CycleKind {
    fn key(self) -> &'static str {
        match self {
            CycleKind::Drill => "cycle_drill",
            CycleKind::Dwell => "cycle_dwell",
            CycleKind::Peck => "cycle_peck",
            CycleKind::ChipBreak => "cycle_chipbreak",
            CycleKind::Tap => "cycle_tap",
            CycleKind::Ream => "cycle_ream",
        }
    }
    #[allow(dead_code)]
    fn gcode(self) -> u32 {
        match self {
            CycleKind::Drill => 81,
            CycleKind::Dwell => 82,
            CycleKind::Peck => 83,
            CycleKind::ChipBreak => 73,
            CycleKind::Tap => 84,
            CycleKind::Ream => 85,
        }
    }
    fn from_g(g: u32) -> Option<CycleKind> {
        Some(match g {
            81 => CycleKind::Drill,
            82 => CycleKind::Dwell,
            83 => CycleKind::Peck,
            73 => CycleKind::ChipBreak,
            84 => CycleKind::Tap,
            85 => CycleKind::Ream,
            _ => return None,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Coolant {
    Flood,
    Mist,
    Through,
    Off,
}

/// The side cutter radius compensation puts the tool on, as it travels (G41 left, G42 right).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CompSide {
    Left,
    Right,
}

/// A program record, in mm, mm/min, rpm, seconds.
#[derive(Clone, Debug, PartialEq)]
pub enum Rec {
    Comment(String),
    /// Cutter radius compensation on (the side and the offset register D), or off (G40). The
    /// path around it is the tool centre's for a zero register: the control adds the
    /// register's value (wear). It turns on and off only before a straight feed move in XY.
    Comp(Option<(CompSide, u32)>),
    Wcs(u32),
    ToolChange {
        t: u32,
        h: u32,
        name: String,
    },
    Spindle {
        rpm: f64,
        cw: bool,
    },
    SpindleStop,
    Coolant(Coolant),
    Rapid([f64; 3]),
    Line([f64; 3], f64),
    /// To `to` about `c` (absolute), in the xy plane, clockwise or not; helical if z changes.
    Arc {
        to: [f64; 3],
        c: [f64; 2],
        cw: bool,
        f: f64,
    },
    /// Holes at (x, y): from the clearance height down to `z` from the plane `r`; q the peck,
    /// dwell seconds, f the feed (for a tap: pitch × rpm).
    Cycle {
        kind: CycleKind,
        holes: Vec<[f64; 2]>,
        z: f64,
        r: f64,
        clear: f64,
        q: f64,
        dwell: f64,
        f: f64,
    },
    Dwell(f64),
    Home,
    /// A program stop (the dialect's `program_stop`, M00): the control stops, spindle and
    /// coolant off, until the operator presses cycle start (between setups: to refixture).
    Stop,
    /// An optional stop (the dialect's `optional_stop`, M01): the control stops only with its
    /// optional-stop switch on (an op's `optional_stop: "message"`). Never a setup's stop.
    OptionalStop,
    /// A probe (skip) move toward `to` at feed `f`: the control stops where the probe triggers
    /// and alarms if it reaches `to` untriggered (LinuxCNC G38.2, Grbl G38.2). The dialect's
    /// `probe_move` writes it, all three axis words; afterwards the position is unknown to the
    /// program, so the next move writes every axis.
    Probe {
        to: [f64; 3],
        f: f64,
    },
    /// A probing macro control's probe switched on (true) or off: the dialect's `probe_on` /
    /// `probe_off` (Renishaw Inspection Plus on Haas: G65 P9832 / P9833, each with a small Z
    /// move of unpublished size inside: afterwards Z is unknown to the program).
    ProbeOn(bool),
    /// A protected positioning move (`probe_protected`, Inspection Plus O9810): a feed move to
    /// `to` that stops with an alarm if the probe triggers on the way.
    ProbeProtected {
        to: [f64; 3],
        f: f64,
    },
    /// A single-surface measure (`probe_surface`, Inspection Plus O9811) along axis 0/1/2 (X Y
    /// Z) toward the surface expected at `at`, searching `q` past it, then back to the start;
    /// `wcs` (54..59) the work offset it sets from the error, if any.
    ProbeSurface {
        axis: u8,
        at: f64,
        q: f64,
        wcs: Option<u32>,
    },
    /// An index of the rotary axes (an indexed setup, 3+2): each axis letter (A, B, C), its
    /// value in degrees, and whether the axis is a modulo (cyclic) one, in one rapid block (the
    /// dialect's `rotary_index`; a modulo axis's word by `rotary_modulo` where the dialect has
    /// it), the tool already retracted. A dialect with no cited rotary words refuses it, with
    /// its `work_plane` why.
    Index(Vec<(char, f64, bool)>),
    /// The tilted frame on (an indexed setup's programmable frame, `frame_on` then one
    /// `frame_rot` block per rotation, each about the frame's own axis as it stands: SINUMERIK's
    /// TRAORI and AROT), or off (`frame_off`). Programs on a dialect without them never carry one.
    Frame(Option<Vec<(char, f64)>>),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Program {
    pub number: u32,
    pub title: String,
    pub recs: Vec<Rec>,
}

/// Integer units: coordinates in 10^-decimals mm, feeds in 10^-feed_decimals mm/min, rpm whole,
/// dwell in ms.
pub type Q = i64;

#[derive(Clone, Debug, PartialEq)]
pub enum QRec {
    Comment(String),
    Comp(Option<(CompSide, u32)>),
    Wcs(u32),
    ToolChange {
        t: u32,
        h: u32,
        name: String,
    },
    Spindle {
        rpm: Q,
        cw: bool,
    },
    SpindleStop,
    Coolant(Coolant),
    Rapid([Q; 3]),
    Line([Q; 3], Q),
    /// `full`: the arc is meant as a whole turn (its end's X and Y are its start's).
    Arc {
        to: [Q; 3],
        c: [Q; 2],
        cw: bool,
        f: Q,
        full: bool,
    },
    Cycle {
        kind: CycleKind,
        holes: Vec<[Q; 2]>,
        z: Q,
        r: Q,
        clear: Q,
        q: Q,
        dwell: Q,
        f: Q,
    },
    Dwell(Q),
    Home,
    Stop,
    OptionalStop,
    Probe([Q; 3], Q),
    ProbeOn(bool),
    ProbeProtected([Q; 3], Q),
    ProbeSurface {
        axis: u8,
        at: Q,
        q: Q,
        wcs: Option<u32>,
    },
    /// Rotary axes to degrees, at `decimals` (no unit conversion: degrees in mm or inch), as
    /// written (a modulo axis's by `rotary_modulo`: within 0 to 360), and whether it is modulo.
    Index(Vec<(char, Q, bool)>),
    /// The frame on (its rotations, degrees at `decimals`) or off.
    Frame(Option<Vec<(char, Q)>>),
}

/// What the control does: the motion and the machine-state events, in integer units.
#[derive(Clone, Debug, PartialEq)]
pub enum Motion {
    /// Cutter radius compensation on or off: the motions around it are the programmed path.
    Comp(Option<(CompSide, u32)>),
    Rapid([Q; 3]),
    Feed([Q; 3], Q),
    /// `full`: a whole turn (helical if Z moves). A control decides it from X and Y alone:
    /// an arc block whose end's X and Y are its start's is a full circle.
    Arc {
        to: [Q; 3],
        c: [Q; 2],
        cw: bool,
        f: Q,
        full: bool,
    },
    Dwell(Q),
    Tool(u32),
    Spindle(Q, bool),
    SpindleStop,
    Coolant(Coolant),
    Home,
    /// The work offset the next motions are in (0 = the dialect's first, G54).
    Wcs(u32),
    /// A program stop: the control waits for the operator (M00).
    Stop,
    OptionalStop,
    /// A probe (skip) move toward the point at the feed: it stops where the probe triggers.
    Probe([Q; 3], Q),
    /// The probe switched on or off (a macro whose small Z move is not published).
    ProbeOn(bool),
    /// A protected positioning move to the point at the feed.
    ProbeProtected([Q; 3], Q),
    /// A single-surface measure along an axis toward `at`, `q` past it, back to its start.
    ProbeSurface {
        axis: u8,
        at: Q,
        q: Q,
        wcs: Option<u32>,
    },
    /// The rotary axes indexed (each letter to its value as written, degrees at `decimals`):
    /// the position in X, Y, Z is the program's to state again after it.
    Index(Vec<(char, Q)>),
    /// The tilted frame on (its rotations in order, each about the frame's axis as it stands)
    /// or off.
    Frame(Option<Vec<(char, Q)>>),
}

/// The nearest integer to x · 10^k, ties to even, exactly.
pub fn quant(x: f64, k: u32) -> Result<Q, PostError> {
    if !x.is_finite() {
        return Err(PostError::Range {
            what: "a non-finite number".into(),
            value: x,
        });
    }
    let d = Dy::from_f64(x);
    let mut m = d.mag.clone();
    let mut i = 0;
    while i < k {
        m = m.mul_small(10);
        i += 1;
    }
    let n = if d.exp >= 0 {
        m.shl(d.exp as u64)
    } else {
        let s = (-d.exp) as u64;
        let fl = m.shr(s);
        // the remainder against a half: bit s−1 and the bits below it
        let half = m.bit(s - 1);
        let below = m.low_bits_nonzero(s - 1);
        let odd = fl.bit(0);
        if half && (below || odd) {
            fl.add(&Nat::from_u64(1))
        } else {
            fl
        }
    };
    if n.bits() > 62 {
        return Err(PostError::Range {
            what: "a coordinate".into(),
            value: x,
        });
    }
    let mut v2 = 0i64;
    let mut j = n.limbs.len();
    while j > 0 {
        j -= 1;
        v2 = (v2 << 32) | n.limbs[j] as i64;
    }
    Ok(if d.neg { -v2 } else { v2 })
}

/// The nearest integer to x · 10^k · num / den, ties to even, exactly (x in mm to inches:
/// num 10, den 254).
pub fn quant_ratio(x: f64, k: u32, num: u32, den: u32) -> Result<Q, PostError> {
    if !x.is_finite() {
        return Err(PostError::Range {
            what: "a non-finite number".into(),
            value: x,
        });
    }
    let d = Dy::from_f64(x);
    let mut m = d.mag.mul_small(num);
    let mut i = 0;
    while i < k {
        m = m.mul_small(10);
        i += 1;
    }
    // x · 10^k · num / den = m · 2^exp / den
    let (top, bot) = if d.exp >= 0 {
        (m.shl(d.exp as u64), Nat::from_u64(den as u64))
    } else {
        (m, Nat::from_u64(den as u64).shl((-d.exp) as u64))
    };
    let (q, r) = top.divrem(&bot);
    // round half to even: 2r against the divisor
    let twice = r.shl(1);
    let n = match twice.cmp(&bot) {
        core::cmp::Ordering::Greater => q.add(&Nat::from_u64(1)),
        core::cmp::Ordering::Equal if q.bit(0) => q.add(&Nat::from_u64(1)),
        _ => q,
    };
    if n.bits() > 62 {
        return Err(PostError::Range {
            what: "a coordinate".into(),
            value: x,
        });
    }
    let mut v2 = 0i64;
    let mut j = n.limbs.len();
    while j > 0 {
        j -= 1;
        v2 = (v2 << 32) | n.limbs[j] as i64;
    }
    Ok(if d.neg { -v2 } else { v2 })
}

/// A length or feed in the program's units: mm as they are, or in inches.
fn qlen(x: f64, k: u32, inch: bool) -> Result<Q, PostError> {
    if inch {
        quant_ratio(x, k, 10, 254)
    } else {
        quant(x, k)
    }
}

fn pow10(k: u32) -> i64 {
    let mut p = 1i64;
    let mut i = 0;
    while i < k {
        p *= 10;
        i += 1;
    }
    p
}

/// The digits of q · 10^-k as the dialect writes them.
pub fn digits(q: Q, k: u32, point: Point) -> String {
    let p = pow10(k);
    let a = q.unsigned_abs();
    let (ip, fp) = (a / p as u64, a % p as u64);
    let mut s = String::new();
    if q < 0 {
        s.push('-');
    }
    s.push_str(&ip.to_string());
    if k == 0 {
        if point == Point::Always {
            s.push('.');
        }
        return s;
    }
    let mut frac = format!("{:0width$}", fp, width = k as usize);
    if point != Point::Full {
        while frac.ends_with('0') {
            frac.pop();
        }
    }
    if frac.is_empty() {
        if point == Point::Always {
            s.push('.');
        }
    } else {
        s.push('.');
        s.push_str(&frac);
    }
    s
}

/// Cutter compensation's rules, as controls state them (RS274/NGC and LinuxCNC's reference):
/// it turns on and off only immediately before a straight feed move (G1) that moves in X or Y
/// (no arc, rapid, Z-only move or cycle in between: comments may be); while it is on, no tool
/// change, cycle, dwell or machine-home move; and it is off when the program ends.
/// Conservative: G1 only, where LinuxCNC also allows a rapid lead-in and a G0 after G40.
/// The probe switch macros' rules (Renishaw H-2000-6222, p. 9-23, O9833): the probe is
/// switched off before a tool change, and the motion record after switching it off is a home
/// return (its macro moves Z: "the G28 reference return must be done following this macro").
fn probe_rules(p: &Program) -> Result<(), PostError> {
    let mut on = false;
    let mut off_pending = false;
    for r in &p.recs {
        let motion = matches!(
            r,
            Rec::Rapid(_)
                | Rec::Line(..)
                | Rec::Arc { .. }
                | Rec::Cycle { .. }
                | Rec::Probe { .. }
                | Rec::ProbeProtected { .. }
                | Rec::ProbeSurface { .. }
        );
        match r {
            Rec::ProbeOn(true) => {
                on = true;
                off_pending = false;
            }
            Rec::ProbeOn(false) => {
                on = false;
                off_pending = true;
            }
            Rec::Home => off_pending = false,
            Rec::ToolChange { .. } if on => {
                return Err(PostError::Unsupported {
                    what: "a tool change while the probe is on".into(),
                    fix: "switch the probe off first (Renishaw H-2000-6222 p. 9-23)".into(),
                });
            }
            _ if motion && off_pending => {
                return Err(PostError::Unsupported {
                    what: "a move after the probe is switched off that is not a home return".into(),
                    fix: "turn the probe off, then return Z home (Renishaw H-2000-6222 p. 9-23)".into(),
                });
            }
            _ => {}
        }
    }
    Ok(())
}

fn comp_rules(p: &Program) -> Result<(), PostError> {
    let bad = |what: &str| {
        PostError::Unsupported {
        what: format!("cutter compensation: {what}"),
        fix: "turn compensation on and off on a straight lead line in XY, and off before tool changes, cycles and the end".into(),
    }
    };
    let mut on = false;
    let mut at: Option<[f64; 3]> = None;
    let mut want_line = false;
    for r in &p.recs {
        match r {
            Rec::Comment(_) => continue,
            Rec::Comp(c) => {
                if c.is_some() == on {
                    return Err(bad(if on {
                        "turned on while on"
                    } else {
                        "turned off while off"
                    }));
                }
                on = c.is_some();
                want_line = true;
                continue;
            }
            Rec::Line(v, _) if want_line => {
                let moves_xy = at.is_none_or(|a| a[0] != v[0] || a[1] != v[1]);
                if !moves_xy {
                    return Err(bad("the move after G41/G42/G40 does not move in X or Y"));
                }
                want_line = false;
            }
            _ if want_line => return Err(bad("the move after G41/G42/G40 is not a straight feed move")),
            Rec::ToolChange { .. }
            | Rec::Cycle { .. }
            | Rec::Dwell(_)
            | Rec::Home
            | Rec::Index(_)
            | Rec::Frame(_)
            | Rec::Probe { .. }
            | Rec::ProbeOn(_)
            | Rec::ProbeProtected { .. }
            | Rec::ProbeSurface { .. }
                if on =>
            {
                return Err(bad(
                    "a tool change, cycle, dwell, home or probe move while it is on",
                ));
            }
            _ => {}
        }
        if let Rec::Rapid(v) | Rec::Line(v, _) | Rec::Arc { to: v, .. } = r {
            at = Some(*v);
        }
    }
    if on || want_line {
        return Err(bad("still on at the program's end"));
    }
    Ok(())
}

pub fn quantize(p: &Program, d: &Dialect) -> Result<QProgram, PostError> {
    quantize_mapped(p, d).map(|(q, _)| q)
}

/// `quantize`, with where each of `p.recs` went: the index in the quantised records of the one
/// it was written as (at most one each), one per record and one past the last. A record the
/// dialect writes as nothing (a `Wcs(0)` where it has no work offset word: Heidenhain's) maps
/// to the next one written.
pub fn quantize_mapped(p: &Program, d: &Dialect) -> Result<(QProgram, Vec<usize>), PostError> {
    let k = d.decimals;
    let fk = d.feed_decimals;
    let inch = d.inch;
    let q3 = |v: [f64; 3]| -> Result<[Q; 3], PostError> {
        Ok([qlen(v[0], k, inch)?, qlen(v[1], k, inch)?, qlen(v[2], k, inch)?])
    };
    let mut out = Vec::new();
    // where the tool is, as the program states it (an arc's start)
    let mut at: Option<[f64; 3]> = None;
    comp_rules(p)?;
    probe_rules(p)?;
    let mut map = Vec::with_capacity(p.recs.len() + 1);
    for r in &p.recs {
        map.push(out.len());
        let from = at;
        match r {
            Rec::Rapid(v) | Rec::Line(v, _) | Rec::Arc { to: v, .. } => at = Some(*v),
            Rec::Cycle { .. } => at = None,
            _ => {}
        }
        // a control reads an arc block whose end's X and Y are its start's as a full circle
        // (a full helix if Z moves). An arc meant as less than a whole turn whose end's X and Y
        // round onto its start's: under a half turn it is a vanishing arc (its chord under the
        // quantum), written as the line it rounds to (a G1, with its Z); over a half turn it is
        // a whole turn but for less than the quantum, and is one. An arc whose X and Y end where
        // they start is a whole turn as meant.
        let mut full = false;
        if let (Rec::Arc { to, c, cw, f }, Some(s)) = (r, from) {
            let xy_same = to[0] == s[0] && to[1] == s[1];
            let q_same = qlen(to[0], k, inch)? == qlen(s[0], k, inch)?
                && qlen(to[1], k, inch)? == qlen(s[1], k, inch)?;
            if xy_same {
                full = true;
            } else if q_same {
                // less than a half turn: the end is on the turning side of the start (or on its line)
                let cross = (s[0] - c[0]) * (to[1] - c[1]) - (s[1] - c[1]) * (to[0] - c[0]);
                let short = if *cw { cross <= 0.0 } else { cross >= 0.0 };
                if short {
                    out.push(QRec::Line(q3(*to)?, qlen(*f, fk, inch)?));
                    continue;
                }
                full = true;
            }
        }
        out.push(match r {
            Rec::Comment(s) => QRec::Comment(s.clone()),
            Rec::Comp(c) => QRec::Comp(*c),
            // a dialect that writes no work-offset word (one datum) says nothing for its first: no
            // record (another is refused when printed)
            Rec::Wcs(0) if d.s("wcs").is_empty() => continue,
            Rec::Wcs(n) => QRec::Wcs(*n),
            Rec::ToolChange { t, h, name } => QRec::ToolChange {
                t: *t,
                h: *h,
                name: name.clone(),
            },
            Rec::Spindle { rpm, cw } => QRec::Spindle {
                rpm: quant(*rpm, 0)?,
                cw: *cw,
            },
            Rec::SpindleStop => QRec::SpindleStop,
            Rec::Coolant(c) => QRec::Coolant(*c),
            Rec::Rapid(v) => QRec::Rapid(q3(*v)?),
            Rec::Line(v, f) => QRec::Line(q3(*v)?, qlen(*f, fk, inch)?),
            Rec::Probe { to, f } => QRec::Probe(q3(*to)?, qlen(*f, fk, inch)?),
            Rec::ProbeOn(on) => QRec::ProbeOn(*on),
            Rec::ProbeProtected { to, f } => QRec::ProbeProtected(q3(*to)?, qlen(*f, fk, inch)?),
            Rec::ProbeSurface { axis, at, q, wcs } => {
                if *axis > 2 {
                    return Err(PostError::Range {
                        what: "a probe surface axis (0 X, 1 Y, 2 Z)".into(),
                        value: *axis as f64,
                    });
                }
                if wcs.is_some_and(|n| !(54..=59).contains(&n)) {
                    return Err(PostError::Range {
                        what: "a probed work offset (G54..G59)".into(),
                        value: wcs.unwrap_or(0) as f64,
                    });
                }
                QRec::ProbeSurface {
                    axis: *axis,
                    at: qlen(*at, k, inch)?,
                    q: qlen(*q, k, inch)?,
                    wcs: *wcs,
                }
            }
            Rec::Arc { to, c, cw, f } => QRec::Arc {
                to: q3(*to)?,
                c: [qlen(c[0], k, inch)?, qlen(c[1], k, inch)?],
                cw: *cw,
                f: qlen(*f, fk, inch)?,
                full,
            },
            Rec::Cycle {
                kind,
                holes,
                z,
                r,
                clear,
                q,
                dwell,
                f,
            } => QRec::Cycle {
                kind: *kind,
                holes: holes
                    .iter()
                    .map(|h| Ok([qlen(h[0], k, inch)?, qlen(h[1], k, inch)?]))
                    .collect::<Result<_, PostError>>()?,
                z: qlen(*z, k, inch)?,
                r: qlen(*r, k, inch)?,
                clear: qlen(*clear, k, inch)?,
                q: qlen(*q, k, inch)?,
                dwell: quant(*dwell * 1000.0, 0)?,
                f: qlen(*f, fk, inch)?,
            },
            Rec::Dwell(s) => QRec::Dwell(quant(*s * 1000.0, 0)?),
            Rec::Home => QRec::Home,
            Rec::Index(v) => {
                if d.s("rotary_index").is_empty() {
                    return Err(PostError::Unsupported {
                        what: format!(
                            "an indexed setup's rotary move on {}: {}",
                            d.name,
                            work_plane_why(d)
                        ),
                        fix: "post it on `linuxcnc` (RS274/NGC's A, B, C words) or `sinumerik-840d` (TRAORI and AROT frames)".into(),
                    });
                }
                let modulo = !d.s("rotary_modulo").is_empty();
                let turn = quant(360.0, k)?;
                QRec::Index(
                    v.iter()
                        .map(|(c, x, cyc)| {
                            let q = quant(*x, k)?;
                            // a modulo axis by its own word: its position within 0 to 360
                            Ok((*c, if *cyc && modulo { q.rem_euclid(turn) } else { q }, *cyc))
                        })
                        .collect::<Result<_, PostError>>()?,
                )
            }
            Rec::Frame(f) => {
                if d.s("frame_rot").is_empty() || !d.has_lines("frame_on") || !d.has_lines("frame_off") {
                    return Err(PostError::Unsupported {
                        what: format!("a tilted frame on {} (it states no frame_on, frame_rot, frame_off)", d.name),
                        fix: "post the indexed setup with its rotary words alone (post-side rotation)".into(),
                    });
                }
                QRec::Frame(match f {
                    None => None,
                    Some(v) => Some(
                        v.iter()
                            .map(|(c, x)| Ok((*c, quant(*x, k)?)))
                            .collect::<Result<_, PostError>>()?,
                    ),
                })
            }
            Rec::Stop => QRec::Stop,
            Rec::OptionalStop => QRec::OptionalStop,
        });
    }
    map.push(out.len());
    Ok((
        QProgram {
            number: p.number,
            title: p.title.clone(),
            recs: out,
            decimals: k,
            feed_decimals: fk,
            inch,
        },
        map,
    ))
}

#[derive(Clone, Debug, PartialEq)]
pub struct QProgram {
    pub number: u32,
    pub title: String,
    pub recs: Vec<QRec>,
    pub decimals: u32,
    pub feed_decimals: u32,
    /// Integer units of 10^-decimals inch (feeds 10^-feed_decimals inch/min), not mm.
    pub inch: bool,
}

impl QProgram {
    /// One length unit in mm, exactly: (numerator, denominator).
    pub fn mm_per_unit(&self) -> (i64, i64) {
        if self.inch {
            (254, pow10(self.decimals) * 10)
        } else {
            (1, pow10(self.decimals))
        }
    }
}

/// The peck cycles' retract clearance and chip-break lift, mm (the controls' usual parameters,
/// fixed here so the expansion is one definition).
pub const PECK_CLEAR: f64 = 0.5;
pub const CHIP_LIFT: f64 = 0.2;

/// One hole of a cycle as motion, from (x, y) at the current height (the expansion every
/// dialect and the reader share). G98 semantics: return to the clearance height.
#[allow(clippy::too_many_arguments)]
fn expand_hole(
    kind: CycleKind,
    h: [Q; 2],
    z: Q,
    r: Q,
    clear: Q,
    q: Q,
    dwell: Q,
    f: Q,
    k: u32,
    inch: bool,
    params: (f64, f64),
    out: &mut Vec<Motion>,
) {
    let (x, y) = (h[0], h[1]);
    out.push(Motion::Rapid([x, y, clear]));
    out.push(Motion::Rapid([x, y, r]));
    match kind {
        CycleKind::Drill | CycleKind::Dwell | CycleKind::Ream | CycleKind::Tap => {
            out.push(Motion::Feed([x, y, z], f));
            if kind == CycleKind::Dwell && dwell > 0 {
                out.push(Motion::Dwell(dwell));
            }
            if kind == CycleKind::Ream || kind == CycleKind::Tap {
                out.push(Motion::Feed([x, y, r], f));
            }
        }
        CycleKind::Peck | CycleKind::ChipBreak => {
            let step = if q > 0 { q } else { r - z };
            let pc = qlen(params.0, k, inch).unwrap_or(0);
            let lift = qlen(params.1, k, inch).unwrap_or(0);
            let mut depth = r;
            while depth > z {
                let next = if depth - step > z { depth - step } else { z };
                out.push(Motion::Feed([x, y, next], f));
                depth = next;
                if depth > z {
                    if kind == CycleKind::Peck {
                        out.push(Motion::Rapid([x, y, r]));
                        out.push(Motion::Rapid([x, y, depth + pc]));
                    } else {
                        out.push(Motion::Rapid([x, y, depth + lift]));
                    }
                }
            }
        }
    }
    out.push(Motion::Rapid([x, y, clear]));
}

/// What the program does (cycles expanded), in integer units.
pub fn motions(p: &QProgram) -> Vec<Motion> {
    motions_with(p, (PECK_CLEAR, CHIP_LIFT))
}

/// `motions` for a control whose peck cycle retracts to `params.0` above the depth reached and
/// whose chip-break cycle lifts `params.1` (mm): each control sets these as a parameter.
pub fn motions_with(p: &QProgram, params: (f64, f64)) -> Vec<Motion> {
    let mut out = Vec::new();
    for r in &p.recs {
        match r {
            QRec::Comment(_) => {}
            QRec::Wcs(n) => out.push(Motion::Wcs(*n)),
            QRec::Stop => out.push(Motion::Stop),
            QRec::OptionalStop => out.push(Motion::OptionalStop),
            QRec::Comp(c) => out.push(Motion::Comp(*c)),
            QRec::ToolChange { t, .. } => out.push(Motion::Tool(*t)),
            QRec::Spindle { rpm, cw } => out.push(Motion::Spindle(*rpm, *cw)),
            QRec::SpindleStop => out.push(Motion::SpindleStop),
            QRec::Coolant(c) => out.push(Motion::Coolant(*c)),
            QRec::Rapid(v) => out.push(Motion::Rapid(*v)),
            QRec::Line(v, f) => out.push(Motion::Feed(*v, *f)),
            QRec::Probe(v, f) => out.push(Motion::Probe(*v, *f)),
            QRec::ProbeOn(on) => out.push(Motion::ProbeOn(*on)),
            QRec::ProbeProtected(v, f) => out.push(Motion::ProbeProtected(*v, *f)),
            QRec::ProbeSurface { axis, at, q, wcs } => out.push(Motion::ProbeSurface {
                axis: *axis,
                at: *at,
                q: *q,
                wcs: *wcs,
            }),
            QRec::Arc { to, c, cw, f, full } => out.push(Motion::Arc {
                to: *to,
                c: *c,
                cw: *cw,
                f: *f,
                full: *full,
            }),
            QRec::Cycle {
                kind,
                holes,
                z,
                r,
                clear,
                q,
                dwell,
                f,
            } => {
                for h in holes {
                    expand_hole(
                        *kind, *h, *z, *r, *clear, *q, *dwell, *f, p.decimals, p.inch, params, &mut out,
                    );
                }
            }
            QRec::Dwell(ms) => out.push(Motion::Dwell(*ms)),
            QRec::Home => out.push(Motion::Home),
            QRec::Index(v) => out.push(Motion::Index(v.iter().map(|(c, q, _)| (*c, *q)).collect())),
            QRec::Frame(f) => out.push(Motion::Frame(f.clone())),
        }
    }
    out
}

/// Why a dialect posts no rotary index: its keyed `work_plane` (a tilted-plane function no
/// source has been read for), else that it cites no rotary words.
pub fn work_plane_why(d: &Dialect) -> String {
    match d.s("work_plane") {
        "" => "it cites no rotary words (A, B, C) for its control".into(),
        w => format!(
            "{w} is not posted: no source for its motion has been read; post-side rotation (RS274/NGC's rotary words) or SINUMERIK frames reach the same plane"
        ),
    }
}

/// Fills a template: `{name}` or `{name:04}` (zero-padded integer).
fn fill(tpl: &str, vars: &[(&str, String)]) -> String {
    let mut out = String::new();
    let b = tpl.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'{'
            && let Some(j) = tpl[i..].find('}')
        {
            let key = &tpl[i + 1..i + j];
            let (name, pad) = match key.split_once(':') {
                Some((n, p)) => (n, p.parse::<usize>().ok()),
                None => (key, None),
            };
            if let Some((_, v)) = vars.iter().find(|(n, _)| *n == name) {
                match pad {
                    Some(w) => out.push_str(&format!("{:0>w$}", v, w = w % 100)),
                    None => out.push_str(v),
                }
            }
            i += j + 1;
            continue;
        }
        out.push(b[i] as char);
        i += 1;
    }
    out
}

struct Writer<'a> {
    d: &'a Dialect,
    lines: Vec<String>,
    n: i64,
}

impl Writer<'_> {
    fn emit(&mut self, s: &str) {
        if s.is_empty() {
            return;
        }
        let numbered = self.d.t.get("line_numbers") == Some(&toml::Val::Bool(true)) && s != "%";
        // a comment runs to the end of its line: no terminator after it
        let eol = self.d.s("comment_eol");
        let end = if !eol.is_empty() && s.contains(eol) {
            ""
        } else {
            self.d.s("block_end")
        };
        if numbered {
            self.lines.push(format!("N{} {}{end}", self.n, s));
            self.n += self.d.n("line_step").unwrap_or(10.0) as i64;
        } else {
            self.lines.push(format!("{s}{end}"));
        }
    }
    fn comment(&mut self, text: &str) {
        let strip = self.d.s("comment_strip");
        let clean: String = text
            .chars()
            .filter(|c| !strip.contains(*c) && *c != '\n')
            .collect();
        let tpl = self.d.s("comment").to_string();
        self.emit(&fill(&tpl, &[("text", clean)]));
    }
}

/// Writes the program in the dialect.
/// A probing record the dialect does not cite.
fn no_probe(d: &Dialect, key: &str) -> PostError {
    PostError::Unsupported {
        what: format!(
            "`{key}` on {} (no openly published probing cycle is cited for it)",
            d.name
        ),
        fix: "probe by hand, or post for a control whose probing cycles are cited".into(),
    }
}

pub fn print(p: &QProgram, d: &Dialect) -> Result<String, PostError> {
    print_mapped(p, d).map(|(s, _)| s)
}

/// `print`, with where each record begins: the text's 1-based line its output starts on, one
/// per record of `p.recs` and one more past the last (a record that writes nothing starts where
/// the next does). The text is `print`'s, byte for byte.
pub fn print_mapped(p: &QProgram, d: &Dialect) -> Result<(String, Vec<usize>), PostError> {
    let k = d.decimals;
    let num_ = |q: Q| d.coord(q);
    let fnum = |q: Q| {
        digits(
            q,
            d.feed_decimals,
            if d.point == Point::Full {
                Point::Never
            } else {
                d.point
            },
        )
    };
    let mut w = Writer {
        d,
        lines: Vec::new(),
        n: d.n("line_start").unwrap_or(10.0) as i64,
    };
    let title: String = p
        .title
        .chars()
        .filter(|c| !d.s("comment_strip").contains(*c))
        .collect();
    let units = d.units().to_string();
    for l in d.lines("program_open") {
        let s = fill(
            &l,
            &[
                ("num", p.number.to_string()),
                ("title", title.clone()),
                ("units", units.clone()),
            ],
        );
        // a `%` line (a tape mark, or a header such as `%NAME G71 *`) is written as it is
        if s.contains('%') {
            w.lines.push(s)
        } else {
            w.emit(&s)
        }
    }
    for l in d.lines("safe_start") {
        w.emit(&fill(&l, &[("units", units.clone())]));
    }
    // modal state
    let mut pos: [Option<Q>; 3] = [None; 3];
    let mut feed: Option<Q> = None;
    let mut motion: Option<u32> = None;
    let word = |w: &mut Vec<String>, letter: char, v: Q, slot: &mut Option<Q>, force: bool| {
        if force || *slot != Some(v) {
            w.push(format!("{letter}{}", num_(v)));
            *slot = Some(v);
        }
    };
    // the text lines written so far (a line may hold a newline of its template's)
    let mut starts: Vec<usize> = Vec::with_capacity(p.recs.len() + 1);
    let (mut counted, mut text_lines) = (0usize, 0usize);
    let mut line_now = |lines: &[String]| -> usize {
        for l in &lines[counted..] {
            text_lines += 1 + l.matches('\n').count();
        }
        counted = lines.len();
        text_lines + 1
    };
    for r in &p.recs {
        starts.push(line_now(&w.lines));
        match r {
            QRec::Comment(s) => w.comment(s),
            QRec::Comp(c) => {
                // a control's corner behaviour under compensation must be declared (and cited)
                // for the checks' claim to hold: without it, refused
                let key = match c {
                    Some((CompSide::Left, _)) => "comp_left",
                    Some((CompSide::Right, _)) => "comp_right",
                    None => "comp_off",
                };
                let tpl = d.s(key).to_string();
                let refused = ["comp_left", "comp_right", "comp_off", "comp_corner", "comp_entry"]
                    .iter()
                    .any(|k| d.cites.iter().any(|c| c.key == *k && c.status == "refused"));
                if tpl.is_empty()
                    || tpl == "refuse"
                    || d.s("comp_corner").is_empty()
                    || d.s("comp_entry").is_empty()
                    || refused
                {
                    return Err(PostError::Unsupported {
                        what: format!("cutter compensation on {} (no cited G41/G42/G40, corner or entry behaviour)", d.name),
                        fix: "post the tool centre (comp: \"computer\"), or a dialect that declares compensation".into(),
                    });
                }
                let dd = c.map(|(_, d)| d).unwrap_or(0);
                // a standalone block, as LinuxCNC takes it; a Fanuc-family control (start-up
                // type A/B) wants G41/G42 in the block of the first move: such a dialect will need a
                // same-block template when it declares compensation
                w.emit(&fill(&tpl, &[("d", dd.to_string())]));
                // the next move states its G word again
                motion = None;
            }
            QRec::Wcs(n) => {
                let first = d.n("wcs_first").unwrap_or(54.0) as u32;
                let count = d.n("wcs_count").unwrap_or(6.0) as u32;
                if *n >= count {
                    return Err(PostError::Unsupported {
                        what: format!("work offset {n} (the dialect has {count})"),
                        fix: "use a lower work offset".into(),
                    });
                }
                w.emit(&fill(d.s("wcs"), &[("n", (first + n).to_string())]));
                // the axis words after an offset mean another place: every axis and the G word
                // stated again (verify/forge-cam Post.lean's `wcs`)
                pos = [None; 3];
                motion = None;
            }
            QRec::ToolChange { t, h, name } => {
                for l in d.lines("tool_change") {
                    w.emit(&fill(
                        &l,
                        &[("t", t.to_string()), ("h", h.to_string()), ("name", name.clone())],
                    ));
                }
                let lc = d.s("length_comp").to_string();
                if !lc.is_empty() {
                    // the length offset goes with the first move after the change: here alone
                    w.emit(&fill(&lc, &[("h", h.to_string())]));
                }
                pos = [None; 3];
                motion = None;
            }
            QRec::Spindle { rpm, cw } => {
                let key = if *cw { "spindle_cw" } else { "spindle_ccw" };
                for l in d.tpl_lines(key) {
                    w.emit(&fill(&l, &[("rpm", rpm.to_string())]));
                }
            }
            QRec::SpindleStop => w.emit(d.s("spindle_stop")),
            QRec::Coolant(c) => {
                let key = match c {
                    Coolant::Flood => "coolant_flood",
                    Coolant::Mist => "coolant_mist",
                    Coolant::Through => "coolant_through",
                    Coolant::Off => "coolant_off",
                };
                let code = d.s(key);
                if code.is_empty() {
                    return Err(PostError::Unsupported {
                        what: format!("coolant {c:?}"),
                        fix: format!(
                            "the {} dialect has no `{key}`: choose a coolant it posts, or none",
                            d.s("name")
                        ),
                    });
                }
                w.emit(code);
            }
            QRec::Rapid(v) | QRec::Line(v, _) => {
                // a null move (no axis changes) is not written, and changes no modal state: the
                // G and F of a block are committed only with the block (a dropped null move must
                // not leave the mode it would have set)
                let g = if matches!(r, QRec::Rapid(_)) { 0 } else { 1 };
                let mut axes = Vec::new();
                for (i, letter) in ['X', 'Y', 'Z'].into_iter().enumerate() {
                    word(&mut axes, letter, v[i], &mut pos[i], false);
                }
                if !axes.is_empty() {
                    let mut ws = Vec::new();
                    if motion != Some(g) {
                        ws.push(d.g(g));
                        motion = Some(g);
                    }
                    ws.extend(axes);
                    if let QRec::Line(_, f) = r
                        && feed != Some(*f)
                    {
                        ws.push(format!("F{}", fnum(*f)));
                        feed = Some(*f);
                    }
                    w.emit(&ws.join(" "));
                }
            }
            QRec::ProbeOn(on) => {
                let key = if *on { "probe_on" } else { "probe_off" };
                let tpl = d.s(key).to_string();
                if tpl.is_empty() {
                    return Err(no_probe(d, key));
                }
                w.emit(&tpl);
                // its small Z move is not published: Z is written again
                pos[2] = None;
                motion = None;
            }
            QRec::ProbeProtected(v, f) => {
                let tpl = d.s("probe_protected").to_string();
                if tpl.is_empty() {
                    return Err(no_probe(d, "probe_protected"));
                }
                w.emit(&fill(
                    &tpl,
                    &[
                        ("x", num_(v[0])),
                        ("y", num_(v[1])),
                        ("z", num_(v[2])),
                        ("f", fnum(*f)),
                    ],
                ));
                pos = [Some(v[0]), Some(v[1]), Some(v[2])];
                motion = None;
                feed = None;
            }
            QRec::ProbeSurface { axis, at, q, wcs } => {
                let tpl = d.s("probe_surface").to_string();
                if tpl.is_empty() {
                    return Err(no_probe(d, "probe_surface"));
                }
                let letter = ['X', 'Y', 'Z'][*axis as usize];
                let set = wcs.map(|n| format!(" S{}", n - 53)).unwrap_or_default();
                w.emit(&fill(
                    &tpl,
                    &[
                        ("axis", letter.to_string()),
                        ("at", num_(*at)),
                        ("q", digits(*q, k, d.point)),
                        ("set", set),
                    ],
                ));
                // it returns to its start: the position is as before; the motion mode is the macro's
                motion = None;
                feed = None;
            }
            QRec::Probe(v, f) => {
                let tpl = d.s("probe_move").to_string();
                if tpl.is_empty() {
                    return Err(PostError::Unsupported {
                        what: format!(
                            "a probe move on {} (no openly published probe move is cited for it)",
                            d.name
                        ),
                        fix:
                            "probe by hand, or post for a control whose probe move is cited (linuxcnc, grbl)"
                                .into(),
                    });
                }
                w.emit(&fill(
                    &tpl,
                    &[
                        ("x", num_(v[0])),
                        ("y", num_(v[1])),
                        ("z", num_(v[2])),
                        ("f", fnum(*f)),
                    ],
                ));
                // where it stopped is not known: every axis and the motion mode are written again
                pos = [None; 3];
                motion = None;
                feed = Some(*f);
            }
            QRec::Arc { to, c, cw, f, .. } => {
                let (sx, sy) = match (pos[0], pos[1]) {
                    (Some(x), Some(y)) => (x, y),
                    _ => {
                        return Err(PostError::Unsupported {
                            what: "an arc from an unknown position".into(),
                            fix: "move to the arc's start first".into(),
                        });
                    }
                };
                let g = if *cw { 2 } else { 3 };
                let centre_first = d.s("arc") == "centre_abs";
                if centre_first {
                    // the centre as its own block, absolute (HEIDENHAIN ISO: I J, then G02/G03)
                    w.emit(&format!("I{} J{}", num_(c[0]), num_(c[1])));
                }
                let mut ws = vec![d.g(g)];
                motion = Some(g);
                // an arc always states its end, so a full circle is unambiguous
                word(&mut ws, 'X', to[0], &mut pos[0], true);
                word(&mut ws, 'Y', to[1], &mut pos[1], true);
                word(&mut ws, 'Z', to[2], &mut pos[2], false);
                if !centre_first {
                    ws.push(format!("I{}", num_(c[0] - sx)));
                    ws.push(format!("J{}", num_(c[1] - sy)));
                }
                if feed != Some(*f) {
                    ws.push(format!("F{}", fnum(*f)));
                    feed = Some(*f);
                }
                w.emit(&ws.join(" "));
            }
            QRec::Cycle {
                kind,
                holes,
                z,
                r,
                clear,
                q,
                dwell,
                f,
            } => {
                let tpl = d.s(kind.key()).to_string();
                if tpl == "refuse" || tpl.is_empty() {
                    return Err(PostError::Unsupported {
                        what: format!("the {kind:?} cycle on {}", d.name),
                        fix: if *kind == CycleKind::Tap {
                            "thread mill the hole instead, or post for a control with rigid tapping".into()
                        } else {
                            "use a dialect with the cycle".into()
                        },
                    });
                }
                if tpl == "expand" {
                    let mut ms = Vec::new();
                    for h in holes {
                        expand_hole(
                            *kind,
                            *h,
                            *z,
                            *r,
                            *clear,
                            *q,
                            *dwell,
                            *f,
                            k,
                            d.inch,
                            (PECK_CLEAR, CHIP_LIFT),
                            &mut ms,
                        );
                    }
                    for m in ms {
                        let rr = match m {
                            Motion::Rapid(v) => QRec::Rapid(v),
                            Motion::Feed(v, f) => QRec::Line(v, f),
                            Motion::Dwell(ms) => QRec::Dwell(ms),
                            _ => continue,
                        };
                        // recursion on one record: write it as the main loop would
                        let one = QProgram {
                            number: 0,
                            title: String::new(),
                            recs: vec![rr],
                            decimals: k,
                            feed_decimals: d.feed_decimals,
                            inch: d.inch,
                        };
                        write_moves(&one, d, &mut w, &mut pos, &mut feed, &mut motion)?;
                    }
                    continue;
                }
                // the program has put the tool over the first hole at the clearance height
                let first = holes[0];
                if pos != [Some(first[0]), Some(first[1]), Some(*clear)] {
                    return Err(PostError::Unsupported {
                        what: "a cycle not started over its first hole at the clearance height".into(),
                        fix: "rapid to the first hole at the clearance height before the cycle".into(),
                    });
                }
                let vars = |h: [Q; 2]| {
                    vec![
                        ("x", num_(h[0])),
                        ("y", num_(h[1])),
                        ("z", num_(*z)),
                        ("r", num_(*r)),
                        ("q", num_(*q)),
                        ("f", fnum(*f)),
                        ("ms", dwell.to_string()),
                        ("s", digits(*dwell, 3, Point::Never)),
                    ]
                };
                w.emit(&fill(&tpl, &vars(first)));
                for h in &holes[1..] {
                    w.emit(&fill(d.s("cycle_next"), &vars(*h)));
                }
                w.emit(d.s("cycle_cancel"));
                let last = holes[holes.len() - 1];
                pos = [Some(last[0]), Some(last[1]), Some(*clear)];
                feed = None;
                motion = None;
            }
            QRec::Dwell(ms) => {
                let tpl = d.s("dwell").to_string();
                if tpl.is_empty() {
                    return Err(PostError::Unsupported {
                        what: format!("a dwell on {} (no open source gives its units)", d.name),
                        fix: "leave the dwell out, or post for a control whose dwell is known".into(),
                    });
                }
                w.emit(&fill(
                    &tpl,
                    &[("ms", ms.to_string()), ("s", digits(*ms, 3, Point::Never))],
                ));
            }
            QRec::OptionalStop => {
                let st = d.s("optional_stop");
                if st.is_empty() {
                    return Err(PostError::Unsupported {
                        what: format!("an optional stop on {} (it states none)", d.name),
                        fix: "a program stop instead (`stop:`), or no stop".into(),
                    });
                }
                w.emit(st);
            }
            QRec::Stop => {
                let st = d.s("program_stop");
                if st.is_empty() {
                    return Err(PostError::Unsupported {
                        what: format!("a program stop on {} (it states none)", d.name),
                        fix: "post each setup as its own program".into(),
                    });
                }
                w.emit(st);
            }
            QRec::Index(v) => {
                let words: Vec<String> = v
                    .iter()
                    .map(|(c, q, cyc)| {
                        if *cyc && !d.s("rotary_modulo").is_empty() {
                            fill(d.s("rotary_modulo"), &[("a", c.to_string()), ("v", d.coord(*q))])
                        } else {
                            format!("{c}{}", d.coord(*q))
                        }
                    })
                    .collect();
                w.emit(&fill(d.s("rotary_index"), &[("abc", words.join(" "))]));
                pos = [None; 3];
                motion = None;
            }
            QRec::Frame(f) => {
                match f {
                    Some(v) => {
                        for l in d.lines("frame_on") {
                            w.emit(&l);
                        }
                        for (c, q) in v {
                            w.emit(&fill(
                                d.s("frame_rot"),
                                &[("axis", c.to_string()), ("deg", d.coord(*q))],
                            ));
                        }
                    }
                    None => {
                        for l in d.lines("frame_off") {
                            w.emit(&l);
                        }
                    }
                }
                pos = [None; 3];
                motion = None;
            }
            QRec::Home => {
                if d.lines("retract_home").is_empty() {
                    return Err(PostError::Unsupported {
                        what: format!("a machine-home retract on {}", d.name),
                        fix: "end with a rapid to the clearance height instead".into(),
                    });
                }
                for l in d.lines("retract_home") {
                    w.emit(&l);
                }
                pos = [None; 3];
                motion = None;
            }
        }
    }
    // past the last record: where the program's close begins
    starts.push(line_now(&w.lines));
    for l in d.lines("program_close") {
        let l = fill(
            &l,
            &[
                ("num", p.number.to_string()),
                ("title", title.clone()),
                ("units", units.clone()),
            ],
        );
        if l.contains('%') {
            w.lines.push(l)
        } else {
            w.emit(&l)
        }
    }
    let mut s = w.lines.join("\n");
    s.push('\n');
    Ok((s, starts))
}

fn write_moves(
    p: &QProgram,
    d: &Dialect,
    w: &mut Writer,
    pos: &mut [Option<Q>; 3],
    feed: &mut Option<Q>,
    motion: &mut Option<u32>,
) -> Result<(), PostError> {
    let num_ = |q: Q| d.coord(q);
    let fnum = |q: Q| {
        digits(
            q,
            d.feed_decimals,
            if d.point == Point::Full {
                Point::Never
            } else {
                d.point
            },
        )
    };
    for r in &p.recs {
        match r {
            QRec::Rapid(v) | QRec::Line(v, _) => {
                let g = if matches!(r, QRec::Rapid(_)) { 0 } else { 1 };
                let mut axes = Vec::new();
                for (i, letter) in ['X', 'Y', 'Z'].into_iter().enumerate() {
                    if pos[i] != Some(v[i]) {
                        axes.push(format!("{letter}{}", num_(v[i])));
                        pos[i] = Some(v[i]);
                    }
                }
                // as in print: modal state only moves with a written block
                if !axes.is_empty() {
                    let mut ws = Vec::new();
                    if *motion != Some(g) {
                        ws.push(d.g(g));
                        *motion = Some(g);
                    }
                    ws.extend(axes);
                    if let QRec::Line(_, f) = r
                        && *feed != Some(*f)
                    {
                        ws.push(format!("F{}", fnum(*f)));
                        *feed = Some(*f);
                    }
                    w.emit(&ws.join(" "));
                }
            }
            QRec::Dwell(ms) => {
                let tpl = d.s("dwell").to_string();
                if tpl.is_empty() {
                    return Err(PostError::Unsupported {
                        what: format!("a dwell on {} (no open source gives its units)", d.name),
                        fix: "leave the dwell out, or post for a control whose dwell is known".into(),
                    });
                }
                w.emit(&fill(
                    &tpl,
                    &[("ms", ms.to_string()), ("s", digits(*ms, 3, Point::Never))],
                ));
            }
            _ => {}
        }
    }
    Ok(())
}

#[derive(Clone, Debug, PartialEq)]
pub struct ReadError {
    pub line: usize,
    pub what: String,
}

/// A decimal word's value in integer units of 10^-k, exactly; more digits than k is an error.
fn parse_q(s: &str, k: u32, line: usize) -> Result<Q, ReadError> {
    let e = |w: &str| ReadError {
        line,
        what: format!("{w}: `{s}`"),
    };
    let (neg, body) = match s.strip_prefix('-') {
        Some(b) => (true, b),
        None => (false, s.strip_prefix('+').unwrap_or(s)),
    };
    let (ip, fp) = match body.split_once('.') {
        Some((a, b)) => (a, b),
        None => (body, ""),
    };
    if fp.len() > k as usize
        || (ip.is_empty() && fp.is_empty())
        || !ip.chars().all(|c| c.is_ascii_digit())
        || !fp.chars().all(|c| c.is_ascii_digit())
    {
        return Err(e("not a number in this dialect's digits"));
    }
    let mut v: i64 = if ip.is_empty() {
        0
    } else {
        ip.parse().map_err(|_| e("too large"))?
    };
    v = v.checked_mul(pow10(k)).ok_or_else(|| e("too large"))?;
    let mut f = 0i64;
    if !fp.is_empty() {
        f = fp.parse::<i64>().map_err(|_| e("bad fraction"))? * pow10(k - fp.len() as u32);
    }
    let r = v + f;
    Ok(if neg { -r } else { r })
}

/// Reads our own output back into motion (the dialect's subset; anything else is an error).
pub fn read(text_: &str, d: &Dialect) -> Result<Vec<Motion>, ReadError> {
    let k = d.decimals;
    let fk = d.feed_decimals;
    let mut out = Vec::new();
    let mut pos: [Option<Q>; 3] = [None; 3];
    let mut feed: Q = 0;
    let mut motion: Option<u32> = None;
    let mut cycle: Option<(CycleKind, Q, Q, Q, Q, Q)> = None; // kind, z, r, q, dwell ms, clear
    // the dialect's probing macros: each template's P number (G65 P9811 ...)
    let macro_p = |key: &str| -> Option<u32> {
        let t = d.s(key);
        if !t.contains("G65") {
            return None;
        }
        t.split_whitespace()
            .find_map(|w| w.strip_prefix('P').and_then(|p| p.parse::<u32>().ok()))
    };
    let macros: Vec<(&str, u32)> = ["probe_on", "probe_off", "probe_protected", "probe_surface"]
        .into_iter()
        .filter_map(|k| macro_p(k).map(|p| (k, p)))
        .collect();
    // the dialect's probe move: its template's leading G word (G38.2, G31)
    let probe_g: Option<f64> = d
        .s("probe_move")
        .split_whitespace()
        .find_map(|w| w.strip_prefix('G').and_then(|g| g.parse::<f64>().ok()));
    let mut rpm: Q = 0;
    // cutter compensation: on (G41/G42) until G40; a G40 with it off (a safe start) is no event
    let mut comp_on = false;
    // the dialect's extras: an end-of-line comment mark, a block terminator, G codes that carry
    // no motion (ignored) or that make the block carry none (skipped), more word letters
    let eol = d.s("comment_eol").chars().next();
    let block_end = d.s("block_end").trim().to_string();
    let g_ignore_f: Vec<f64> = toml::nums(&d.t, "read_g_ignore").unwrap_or_default();
    let g_ignore: Vec<u32> = g_ignore_f
        .iter()
        .filter(|x| x.fract() == 0.0)
        .map(|x| *x as u32)
        .collect();
    let g_skip: Vec<u32> = toml::nums(&d.t, "read_g_skip")
        .unwrap_or_default()
        .into_iter()
        .map(|x| x as u32)
        .collect();
    let more_words = d.s("read_words").to_string();
    let centre_first = d.s("arc") == "centre_abs";
    let tool_word = d.t.get("tool_word") == Some(&toml::Val::Bool(true));
    let mut centre: Option<(Q, Q)> = None;
    // the dwell's word: the letter before the dwell template's `{ms}` or `{s}`
    let word_of = |tpl: &str| -> char {
        tpl.find("{ms}")
            .or_else(|| tpl.find("{s}"))
            .and_then(|i| tpl[..i].chars().last())
            .filter(|c| c.is_ascii_alphabetic())
            .unwrap_or('P')
    };
    let dwell_letter = word_of(d.s("dwell"));
    let cycle_dwell_letter = word_of(d.s("cycle_dwell"));
    // the program stop's M number (M00 is 0), when the dialect states one
    let stop_m: Option<u32> = d
        .s("program_stop")
        .trim()
        .strip_prefix('M')
        .and_then(|m| m.parse().ok());
    // the optional stop's M number (M01 is 1), when the dialect states one
    let opt_m: Option<u32> = d
        .s("optional_stop")
        .trim()
        .strip_prefix('M')
        .and_then(|m| m.parse().ok());
    // the work offsets as G words (G54 ..): their numbers, when the dialect writes them so
    let wcs_g: Option<(u32, u32)> = (d.s("wcs") == "G{n}").then(|| {
        (
            d.n("wcs_first").unwrap_or(54.0) as u32,
            d.n("wcs_count").unwrap_or(6.0) as u32,
        )
    });
    // any other work-offset template (G15 H{n}, ..): its blocks, word for word, and their numbers
    let wcs_blocks: Vec<(Vec<String>, u32)> = if wcs_g.is_none() && !d.s("wcs").is_empty() {
        let first = d.n("wcs_first").unwrap_or(54.0) as u32;
        (0..d.n("wcs_count").unwrap_or(6.0) as u32)
            .map(|i| {
                let b = fill(d.s("wcs"), &[("n", (first + i).to_string())]);
                (b.split_whitespace().map(|w| w.to_ascii_uppercase()).collect(), i)
            })
            .collect()
    } else {
        vec![]
    };
    // a header line that is a work-offset block (a program_open's `G15 H1`) is the dialect's
    // opening, not a record: skipped while nothing else has been read
    let tok = |b: &str| -> Vec<String> { b.split_whitespace().map(|w| w.to_ascii_uppercase()).collect() };
    let mut header_wcs = d
        .lines("program_open")
        .iter()
        .chain(d.lines("safe_start").iter())
        .filter(|l| wcs_blocks.iter().any(|(b, _)| *b == tok(l)))
        .count();
    // a native SINUMERIK program (`native = "840d"`): its own whole blocks, as the dialect
    // writes them
    let native = d.s("native") == "840d";
    let blocks = |key: &str| -> Vec<Vec<String>> { d.lines(key).iter().map(|l| tok(l)).collect() };
    let home_blocks = blocks("retract_home");
    let frame_on = blocks("frame_on");
    let frame_off = blocks("frame_off");
    let rot_head: Option<String> = d
        .s("frame_rot")
        .split_whitespace()
        .next()
        .filter(|h| !h.contains('{'))
        .map(|h| h.to_ascii_uppercase());
    let modulo = !d.s("rotary_modulo").is_empty();
    // the tool a T block selected, for an M6 in a block of its own
    let mut selected_t: Option<u32> = None;
    for (n, raw) in text_.lines().enumerate() {
        let ln = n + 1;
        let raw = match eol.and_then(|c| raw.find(c)) {
            Some(i) => &raw[..i],
            None => raw,
        };
        let raw = if block_end.is_empty() {
            raw
        } else {
            raw.trim_end().strip_suffix(block_end.as_str()).unwrap_or(raw)
        };
        // comments and the program brackets (a native SINUMERIK program's comments are `;` to
        // the line's end, its parentheses a call's: `C=DC(90.)`)
        let mut s = String::new();
        let mut depth = 0;
        for ch in raw.chars() {
            match ch {
                '(' if !native => depth += 1,
                ')' if !native => depth -= 1,
                _ if depth == 0 => s.push(ch),
                _ => {}
            }
        }
        let s = s.trim();
        // a tape mark or a `%` header/last block (`%NAME G71 *`, `N99999999 %NAME G71 *`); any
        // other `%` is refused as an unknown word
        if s.is_empty() || pct_block(s) {
            continue;
        }
        // a native program's own whole blocks: its home retract (`SUPA G0 Z0 D0`), the frame
        // on (`TRAORI`) and off (`TRAFOOF`), and a frame rotation (`AROT Y30.`)
        if native {
            let b: Vec<String> = tok(s)
                .into_iter()
                .filter(|w| {
                    !(w.starts_with('N') && w.len() > 1 && w[1..].bytes().all(|c| c.is_ascii_digit()))
                })
                .collect();
            if home_blocks.contains(&b) {
                if !out.ends_with(&[Motion::Home]) {
                    out.push(Motion::Home);
                }
                pos = [None; 3];
                motion = None;
                continue;
            }
            if frame_on.contains(&b) {
                out.push(Motion::Frame(Some(vec![])));
                pos = [None; 3];
                motion = None;
                continue;
            }
            if frame_off.contains(&b) {
                out.push(Motion::Frame(None));
                pos = [None; 3];
                motion = None;
                continue;
            }
            if let (Some(head), 2) = (&rot_head, b.len())
                && b[0] == *head
            {
                let mut cs = b[1].chars();
                let ax = cs
                    .next()
                    .filter(|c| matches!(c, 'X' | 'Y' | 'Z'))
                    .ok_or_else(|| ReadError {
                        line: ln,
                        what: format!("`{s}`: a frame rotation about X, Y or Z"),
                    })?;
                let q = parse_q(cs.as_str(), k, ln)?;
                match out.last_mut() {
                    Some(Motion::Frame(Some(v))) => v.push((ax, q)),
                    _ => {
                        return Err(ReadError {
                            line: ln,
                            what: format!("`{s}`: a frame rotation not after the frame's start"),
                        });
                    }
                }
                continue;
            }
        }
        let mut words: Vec<(char, String)> = Vec::new();
        for w in s.split_whitespace() {
            let mut cs = w.chars();
            let l = cs.next().unwrap().to_ascii_uppercase();
            let mut v = cs.as_str().to_string();
            // a native tool by name, T="T<n>" (the post names tool n so): its number
            if native
                && l == 'T'
                && let Some(n) = v.strip_prefix("=\"T").and_then(|r| r.strip_suffix('"'))
            {
                v = n.to_string();
            }
            words.push((l, v));
        }
        let get = |c: char| words.iter().find(|(l, _)| *l == c).map(|(_, v)| v.clone());
        if !wcs_blocks.is_empty() {
            let block: Vec<String> = words
                .iter()
                .filter(|(l, _)| *l != 'N')
                .map(|(l, v)| format!("{l}{}", v.to_ascii_uppercase()))
                .collect();
            if let Some((_, i)) = wcs_blocks.iter().find(|(b, _)| *b == block) {
                if header_wcs > 0 && out.is_empty() {
                    header_wcs -= 1;
                } else {
                    out.push(Motion::Wcs(*i));
                    pos = [None; 3];
                    motion = None;
                }
                continue;
            }
        }
        let mut gs: Vec<u32> = Vec::new();
        let mut ms: Vec<u32> = Vec::new();
        let mut probe = false;
        for (l, v) in &words {
            match l {
                'G' => {
                    // G43.4 and the like are not ours: only whole G codes
                    let g: f64 = v.parse().map_err(|_| ReadError {
                        line: ln,
                        what: format!("G{v}"),
                    })?;
                    if probe_g == Some(g) {
                        probe = true;
                    } else if g.fract() == 0.0 {
                        gs.push(g as u32)
                    } else if g_ignore_f.contains(&g) {
                        // a decimal G the dialect lists as carrying no motion (G91.1)
                    } else {
                        gs.push(10_000)
                    }
                }
                'M' => ms.push(v.parse().map_err(|_| ReadError {
                    line: ln,
                    what: format!("M{v}"),
                })?),
                'N' | 'O' | 'X' | 'Y' | 'Z' | 'I' | 'J' | 'F' | 'R' | 'Q' | 'P' | 'S' | 'T' | 'H' | 'K' => {}
                'D' if d.s("comp_left").contains("D{d}") => {}
                'A' | 'B' | 'C' if !d.s("rotary_index").is_empty() => {}
                c if more_words.contains(*c) => {}
                c => {
                    return Err(ReadError {
                        line: ln,
                        what: format!("an unknown word `{c}{v}`"),
                    });
                }
            }
        }
        // an index of the rotary axes: G0 and A, B, C words alone
        if words.iter().any(|(l, _)| matches!(l, 'A' | 'B' | 'C')) && !d.s("rotary_index").is_empty() {
            if !(gs == [0]
                && ms.is_empty()
                && words
                    .iter()
                    .all(|(l, _)| matches!(l, 'N' | 'G' | 'A' | 'B' | 'C')))
            {
                return Err(ReadError {
                    line: ln,
                    what:
                        "a rotary word (A, B, C) in a block that is not an index (G0 and rotary words alone)"
                            .into(),
                });
            }
            let mut v = vec![];
            for (l, x) in &words {
                if matches!(l, 'A' | 'B' | 'C') {
                    // a modulo axis's word (`C=DC(90.)`): its value
                    let x = match (modulo, x.strip_prefix("=DC(").and_then(|r| r.strip_suffix(')'))) {
                        (true, Some(inner)) => inner,
                        _ => x.as_str(),
                    };
                    v.push((*l, parse_q(x, k, ln)?));
                }
            }
            out.push(Motion::Index(v));
            pos = [None; 3];
            motion = Some(0);
            continue;
        }
        if let Some(t) = get('T').and_then(|t| t.parse::<u32>().ok()) {
            selected_t = Some(t);
        }
        // (a probing macro's S is the work offset it sets, not a speed)
        if let Some(sv) = get('S')
            && !gs.contains(&65)
        {
            rpm = parse_q(&sv, 0, ln)?;
        }
        // a dwell written with F (G4 F seconds) is not a feed
        if let Some(fv) = get('F')
            && !(dwell_letter == 'F' && gs.contains(&4))
        {
            feed = parse_q(&fv, fk, ln)?;
        }
        for m in &ms {
            match m {
                3 | 4 => out.push(Motion::Spindle(rpm, *m == 3)),
                5 => out.push(Motion::SpindleStop),
                6 => out.push(Motion::Tool(
                    get('T').and_then(|t| t.parse().ok()).or(selected_t).unwrap_or(0),
                )),
                7 => out.push(Motion::Coolant(Coolant::Mist)),
                8 => out.push(Motion::Coolant(Coolant::Flood)),
                88 => out.push(Motion::Coolant(Coolant::Through)),
                9 | 89 => out.push(Motion::Coolant(Coolant::Off)),
                m if stop_m == Some(*m) => out.push(Motion::Stop),
                m if opt_m == Some(*m) => out.push(Motion::OptionalStop),
                0 | 2 | 30 => {}
                m => {
                    return Err(ReadError {
                        line: ln,
                        what: format!("M{m}"),
                    });
                }
            }
        }
        // a control whose T block is the tool change (no M6): T with a number; a bare T changes
        // only the speed
        if tool_word
            && !ms.contains(&6)
            && let Some(t) = get('T')
            && let Ok(t) = t.parse::<u32>()
        {
            out.push(Motion::Tool(t));
        }
        // grbl's tool change is a pause with the tool in a comment: the comment named it
        if ms.contains(&0) && !ms.contains(&6) && stop_m != Some(0) {
            let t = raw_tool(text_, ln);
            out.push(Motion::Tool(t));
        }
        // a probing macro call: G65 P<number> the dialect's templates name
        if gs.contains(&65) {
            let p: Option<u32> = get('P').and_then(|v| v.trim_end_matches('.').parse().ok());
            let Some(&(key, _)) = macros.iter().find(|(_, n)| Some(*n) == p) else {
                return Err(ReadError {
                    line: ln,
                    what: format!(
                        "G65 P{} is not a probing macro this dialect writes",
                        p.unwrap_or(0)
                    ),
                });
            };
            let coord =
                |c: char| -> Result<Option<Q>, ReadError> { get(c).map(|v| parse_q(&v, k, ln)).transpose() };
            match key {
                "probe_on" | "probe_off" => {
                    out.push(Motion::ProbeOn(key == "probe_on"));
                    pos[2] = None;
                }
                "probe_protected" => {
                    let mut to = pos;
                    for (i, c) in ['X', 'Y', 'Z'].into_iter().enumerate() {
                        if let Some(v) = coord(c)? {
                            to[i] = Some(v);
                        }
                    }
                    let (Some(x), Some(y), Some(z)) = (to[0], to[1], to[2]) else {
                        return Err(ReadError {
                            line: ln,
                            what: "a protected positioning move from an unknown position".into(),
                        });
                    };
                    out.push(Motion::ProbeProtected([x, y, z], feed));
                    pos = [Some(x), Some(y), Some(z)];
                }
                _ => {
                    let axes: Vec<(u8, Q)> = ['X', 'Y', 'Z']
                        .into_iter()
                        .enumerate()
                        .filter_map(|(i, c)| coord(c).transpose().map(|v| v.map(|v| (i as u8, v))))
                        .collect::<Result<_, _>>()?;
                    let [(axis, at)] = axes[..] else {
                        return Err(ReadError {
                            line: ln,
                            what: "a single-surface measure names one axis".into(),
                        });
                    };
                    let q = coord('Q')?.ok_or_else(|| ReadError {
                        line: ln,
                        what: "a single-surface measure with no Q (its default is not assumed)".into(),
                    })?;
                    let wcs = match get('S') {
                        None => None,
                        Some(v) => match v.trim_end_matches('.').parse::<u32>() {
                            Ok(n) if (1..=6).contains(&n) => Some(n + 53),
                            _ => {
                                return Err(ReadError {
                                    line: ln,
                                    what: format!("S{v}: only S1..S6 (G54..G59) are read"),
                                });
                            }
                        },
                    };
                    out.push(Motion::ProbeSurface { axis, at, q, wcs });
                }
            }
            motion = None;
            continue;
        }
        let mut home = false;
        let mut skip_motion = false;
        for g in &gs {
            match g {
                0..=3 => {
                    motion = Some(*g);
                    cycle = None;
                }
                81 | 82 | 83 | 73 | 84 | 85 => {
                    let kind = CycleKind::from_g(*g).unwrap();
                    let z = parse_q(
                        &get('Z').ok_or_else(|| ReadError {
                            line: ln,
                            what: "a cycle with no Z".into(),
                        })?,
                        k,
                        ln,
                    )?;
                    let r = parse_q(
                        &get('R').ok_or_else(|| ReadError {
                            line: ln,
                            what: "a cycle with no R".into(),
                        })?,
                        k,
                        ln,
                    )?;
                    let q = match get('Q') {
                        Some(v) => parse_q(&v, k, ln)?,
                        None => 0,
                    };
                    let dw = match get(cycle_dwell_letter) {
                        Some(v) => parse_q(&v, if d.s("cycle_dwell").contains("{ms}") { 0 } else { 3 }, ln)?,
                        None => 0,
                    };
                    let clear = pos[2].ok_or_else(|| ReadError {
                        line: ln,
                        what: "a cycle from an unknown height".into(),
                    })?;
                    cycle = Some((kind, z, r, q, dw, clear));
                    motion = Some(80);
                }
                80 => {
                    cycle = None;
                    motion = None;
                }
                4 => {
                    let p = get(dwell_letter).ok_or_else(|| ReadError {
                        line: ln,
                        what: format!("G4 with no {dwell_letter}"),
                    })?;
                    // milliseconds (integer P) or seconds (with a point), as the dialect writes it
                    let ms = if d.s("dwell").contains("{ms}") {
                        parse_q(&p, 0, ln)?
                    } else {
                        parse_q(&p, 3, ln)?
                    };
                    out.push(Motion::Dwell(ms));
                    skip_motion = true;
                }
                // the program's units: its own code, never the other's
                20 | 21 if (*g == 20) != d.inch => {
                    return Err(ReadError {
                        line: ln,
                        what: format!(
                            "G{g}: this program is in {}",
                            if d.inch { "inches" } else { "mm" }
                        ),
                    });
                }
                41 | 42 => {
                    let dv = get('D').ok_or_else(|| ReadError {
                        line: ln,
                        what: format!("G{g} with no D"),
                    })?;
                    let dn: u32 = dv.parse().map_err(|_| ReadError {
                        line: ln,
                        what: format!("D{dv}"),
                    })?;
                    let side = if *g == 41 { CompSide::Left } else { CompSide::Right };
                    out.push(Motion::Comp(Some((side, dn))));
                    comp_on = true;
                    skip_motion = true;
                }
                40 if comp_on => {
                    out.push(Motion::Comp(None));
                    comp_on = false;
                    skip_motion = true;
                }
                g if wcs_g.is_some_and(|(f, c)| (f..f + c).contains(g)) => {
                    out.push(Motion::Wcs(g - wcs_g.unwrap().0));
                    pos = [None; 3];
                    motion = None;
                }
                90 | 94 | 17 | 20 | 21 | 40 | 49 | 98 | 64 | 54..=59 | 187 => {}
                43 => skip_motion = true,
                g if g_ignore.contains(g) => {}
                g if g_skip.contains(g) => skip_motion = true,
                28 | 53 | 91 => {
                    home = true;
                    skip_motion = true;
                }
                g => {
                    return Err(ReadError {
                        line: ln,
                        what: format!("G{g} is not in our subset"),
                    });
                }
            }
        }
        if home {
            if !out.ends_with(&[Motion::Home]) {
                out.push(Motion::Home);
            }
            pos = [None; 3];
            motion = None;
            continue;
        }
        if skip_motion {
            continue;
        }
        if probe {
            let mut p = [0; 3];
            for (i, c) in ['X', 'Y', 'Z'].into_iter().enumerate() {
                let v = get(c).ok_or_else(|| ReadError {
                    line: ln,
                    what: format!("a probe move with no {c} (the dialect writes all three)"),
                })?;
                p[i] = parse_q(&v, k, ln)?;
            }
            out.push(Motion::Probe(p, feed));
            pos = [None; 3];
            motion = None;
            continue;
        }
        if centre_first && (get('I').is_some() || get('J').is_some()) {
            let need = |c: char| {
                get(c).ok_or_else(|| ReadError {
                    line: ln,
                    what: format!("a centre with no {c}"),
                })
            };
            centre = Some((parse_q(&need('I')?, k, ln)?, parse_q(&need('J')?, k, ln)?));
        }
        let has_xyz = get('X').is_some() || get('Y').is_some() || get('Z').is_some();
        if !has_xyz {
            continue;
        }
        let mut to = pos;
        for (i, c) in ['X', 'Y', 'Z'].into_iter().enumerate() {
            if let Some(v) = get(c) {
                to[i] = Some(parse_q(&v, k, ln)?);
            }
        }
        match motion {
            Some(80) => {
                let (kind, z, r, q, dw, clear) = cycle.unwrap();
                let (x, y) = (to[0].unwrap_or(0), to[1].unwrap_or(0));
                expand_hole(
                    kind,
                    [x, y],
                    z,
                    r,
                    clear,
                    q,
                    dw,
                    feed,
                    k,
                    d.inch,
                    (PECK_CLEAR, CHIP_LIFT),
                    &mut out,
                );
                pos = [Some(x), Some(y), Some(clear)];
                continue;
            }
            Some(g @ (0 | 1)) => {
                let p = [to[0], to[1], to[2]];
                if p.iter().any(|x| x.is_none()) {
                    return Err(ReadError {
                        line: ln,
                        what: "a move from an unknown position".into(),
                    });
                }
                let p = [p[0].unwrap(), p[1].unwrap(), p[2].unwrap()];
                out.push(if g == 0 {
                    Motion::Rapid(p)
                } else {
                    Motion::Feed(p, feed)
                });
            }
            Some(g @ (2 | 3)) => {
                let (sx, sy) = (
                    pos[0].ok_or_else(|| ReadError {
                        line: ln,
                        what: "an arc from nowhere".into(),
                    })?,
                    pos[1].unwrap(),
                );
                let (i, j) = if centre_first {
                    let (cx, cy) = centre.ok_or_else(|| ReadError {
                        line: ln,
                        what: "an arc with no centre defined".into(),
                    })?;
                    (cx - sx, cy - sy)
                } else {
                    let i = parse_q(
                        &get('I').ok_or_else(|| ReadError {
                            line: ln,
                            what: "an arc with no I".into(),
                        })?,
                        k,
                        ln,
                    )?;
                    let j = parse_q(
                        &get('J').ok_or_else(|| ReadError {
                            line: ln,
                            what: "an arc with no J".into(),
                        })?,
                        k,
                        ln,
                    )?;
                    (i, j)
                };
                let p = [
                    to[0].unwrap(),
                    to[1].unwrap(),
                    to[2].ok_or_else(|| ReadError {
                        line: ln,
                        what: "an arc from an unknown height".into(),
                    })?,
                ];
                out.push(Motion::Arc {
                    to: p,
                    c: [sx + i, sy + j],
                    cw: g == 2,
                    f: feed,
                    // as a control decides it
                    full: p[0] == sx && p[1] == sy,
                });
            }
            _ => {
                return Err(ReadError {
                    line: ln,
                    what: "coordinates with no motion mode".into(),
                });
            }
        }
        pos = to;
    }
    Ok(out)
}

/// A block that is a tape mark or a `%` header: `%`, `%NAME ...`, or `N<digits> %NAME ...`.
fn pct_block(s: &str) -> bool {
    strip_n(s).starts_with('%')
}

/// A block without its leading `N<digits>` (and the spaces around it).
fn strip_n(s: &str) -> &str {
    let t = s.trim_start();
    match t.strip_prefix(['N', 'n']) {
        Some(r) if r.starts_with(|c: char| c.is_ascii_digit()) => {
            r.trim_start_matches(|c: char| c.is_ascii_digit()).trim_start()
        }
        _ => t,
    }
}

/// The motion without its null moves (a rapid or feed to where the tool already is), which
/// change nothing and which a modal writer leaves out.
pub fn normalize(m: &[Motion]) -> Vec<Motion> {
    let mut out = Vec::new();
    let mut at: Option<[Q; 3]> = None;
    for x in m {
        match x {
            Motion::Rapid(p) | Motion::Feed(p, _) => {
                if at == Some(*p) {
                    continue;
                }
                at = Some(*p);
            }
            Motion::Arc { to, .. } => at = Some(*to),
            Motion::Home
            | Motion::Index(_)
            | Motion::Frame(_)
            | Motion::Tool(_)
            | Motion::Probe(..)
            | Motion::ProbeOn(_) => at = None,
            Motion::ProbeProtected(p, _) => at = Some(*p),
            _ => {}
        }
        out.push(x.clone());
    }
    out
}

/// The tool a GRBL pause names, in the comment just before it: `(TOOL n: ...)`.
fn raw_tool(text_: &str, ln: usize) -> u32 {
    let lines: Vec<&str> = text_.lines().collect();
    if ln >= 2
        && let Some(r) = strip_n(lines[ln - 2]).trim_end().strip_prefix("(TOOL ")
    {
        return r
            .split(':')
            .next()
            .and_then(|t| t.trim().parse().ok())
            .unwrap_or(0);
    }
    0
}

/// A program using every record a post writes: a face pass, arcs (a full circle, a helix), a
/// peck and a dwell cycle, a tap with `with_tap`, coolant and a dwell (tests and `post check`).
pub fn sample_program(with_tap: bool) -> Program {
    let mut recs = vec![
        Rec::Comment("op1 (face)".into()),
        Rec::Wcs(0),
        Rec::ToolChange {
            t: 1,
            h: 1,
            name: "flat-6".into(),
        },
        Rec::Spindle {
            rpm: 9549.3,
            cw: true,
        },
        Rec::Coolant(Coolant::Flood),
        Rec::Rapid([-43.0, -43.0, 25.0]),
        Rec::Rapid([-43.0, -43.0, 2.0]),
        Rec::Line([-43.0, -43.0, -1.0], 300.0),
        Rec::Line([43.0, -43.0, -1.0], 1200.0),
        Rec::Arc {
            to: [46.0, -40.0, -1.0],
            c: [43.0, -40.0],
            cw: false,
            f: 1200.0,
        },
        Rec::Line([46.0, 40.0, -1.0], 1200.0),
        // a full circle, then a helix down
        Rec::Arc {
            to: [46.0, 40.0, -1.0],
            c: [40.0, 40.0],
            cw: true,
            f: 1000.0,
        },
        Rec::Arc {
            to: [34.0, 40.0, -2.5],
            c: [40.0, 40.0],
            cw: true,
            f: 1000.0,
        },
        Rec::Line([0.1 + 0.2, 1.0 / 3.0, -2.5], 1000.0),
        Rec::Rapid([0.3, 0.3333333333333333, 25.0]),
        Rec::Rapid([30.0, 0.0, 25.0]),
        Rec::Cycle {
            kind: CycleKind::Peck,
            holes: vec![[30.0, 0.0], [0.0, 30.0], [-30.0, 0.0]],
            z: -14.0,
            r: 2.0,
            clear: 25.0,
            q: 4.0,
            dwell: 0.0,
            f: 150.0,
        },
        Rec::Rapid([0.0, -30.0, 25.0]),
        Rec::Cycle {
            kind: CycleKind::Dwell,
            holes: vec![[0.0, -30.0]],
            z: -3.0,
            r: 2.0,
            clear: 25.0,
            q: 0.0,
            dwell: 0.25,
            f: 120.0,
        },
    ];
    if with_tap {
        recs.push(Rec::Cycle {
            kind: CycleKind::Tap,
            holes: vec![[0.0, -30.0]],
            z: -10.0,
            r: 2.0,
            clear: 25.0,
            q: 0.0,
            dwell: 0.0,
            f: 1000.0,
        });
    }
    recs.extend([Rec::Dwell(0.5), Rec::Coolant(Coolant::Off), Rec::SpindleStop]);
    Program {
        number: 1001,
        title: "flange (op 1)".into(),
        recs,
    }
}

/// The test program without what the dialect refuses by design (a dwell whose units no open
/// source gives, a coolant whose code is machine-configured): those refusals are tested apart.
pub fn sample_for(d: &Dialect, tap: bool) -> Program {
    let mut p = sample_program(tap);
    if d.s("dwell").is_empty() {
        p.recs.retain(|r| {
            !matches!(
                r,
                Rec::Dwell(_)
                    | Rec::Cycle {
                        kind: CycleKind::Dwell,
                        ..
                    }
            )
        });
    }
    if d.s("coolant_flood").is_empty() {
        p.recs.retain(|r| !matches!(r, Rec::Coolant(_)));
    }
    p
}

/// A user's post checked (`forgecad post check`): the sample program, ended by the machine-home
/// retract where the post has one, posted, printed and read back to the same motion.
pub fn check_user(d: &Dialect) -> Result<String, String> {
    let mut p = sample_for(d, false);
    if !d.lines("retract_home").is_empty() {
        p.recs.push(Rec::Home);
    }
    let q = quantize(&p, d).map_err(|e| format!("{e:?}"))?;
    round_trip(&q, d).map(|(t, _)| t)
}

/// The round trip (G6): the motion our text means is exactly the program's.
pub fn round_trip(p: &QProgram, d: &Dialect) -> Result<(String, Vec<Motion>), String> {
    let txt = print(p, d).map_err(|e| format!("{e:?}"))?;
    let back = read(&txt, d).map_err(|e| format!("line {}: {}", e.line, e.what))?;
    let (back, want) = (normalize(&back), normalize(&motions(p)));
    // the control's view drops nothing we emit; tool events in GRBL come from its pause
    if back != want {
        let i = back
            .iter()
            .zip(want.iter())
            .position(|(a, b)| a != b)
            .unwrap_or(back.len().min(want.len()));
        return Err(format!(
            "round trip differs at motion {i}: read {:?}, meant {:?}",
            back.get(i),
            want.get(i)
        ));
    }
    Ok((txt, back))
}

#[cfg(test)]
mod tests;
