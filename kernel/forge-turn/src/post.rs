//! Lathe posts: the ops to NC text through a dialect table (data/lathe-*.toml), numbers printed
//! from exact integer quantisation (forge_post::quant, digits), and a reader of our own output.
//!
//! The program states the imaginary tip (G40): the nose centre plus the tool's tip vector, the
//! point a lathe's tool offset is set to. X is a diameter (G18, diameter mode), so X is quantised
//! as 2ρ; an arc's I is a radius increment, so its centre's X is rounded to the start's parity
//! (I then is whole in the last digit). Arcs are ccw in (ρ, z) ⇔ G02: the G18 plane read from +Y,
//! Z to the right and X up, reverses the (ρ, z) sense.
//!
//! G6 for turning: `round_trip` reads the text back and compares it with `motions` of the
//! quantised program; `posted_moves` turns those motions back into reference-point moves, and
//! certify checks them (the path the posted text means, not the path planned).
use crate::check::Move;
use crate::ops::{OpPath, PMove, Spindle, Step};
use forge_math::ipow::Powi as _;
use forge_post::{Point, Q, digits, quant, quant_ratio};
use forge_tooling::toml::{self, Table, Val};

/// A lathe dialect: its templates and number formats.
#[derive(Clone, Debug, PartialEq)]
pub struct Dialect {
    pub name: String,
    pub extension: String,
    pub decimals: u32,
    pub feed_decimals: u32,
    pub pitch_decimals: u32,
    pub point: Point,
    /// Lengths in inches, feeds in inch/rev, the surface speed in ft/min (`Dialect::inch`):
    /// the decimals are then the inch ones and the integer units 10^-k inch.
    pub inch: bool,
    t: Table,
}

pub const DIALECTS: [(&str, &str); 3] = [
    ("fanuc-lathe", include_str!("../data/lathe-fanuc.toml")),
    ("haas-lathe", include_str!("../data/lathe-haas.toml")),
    ("linuxcnc-lathe", include_str!("../data/lathe-linuxcnc.toml")),
];

#[derive(Clone, Debug, PartialEq)]
pub enum PostError {
    Dialect(String),
    Range(String),
}

impl Dialect {
    pub fn get(name: &str) -> Result<Dialect, PostError> {
        for (n, src) in DIALECTS {
            if n == name {
                return Dialect::parse(src);
            }
        }
        Err(PostError::Dialect(format!(
            "no lathe dialect `{name}`; there are {}",
            DIALECTS.iter().map(|d| d.0).collect::<Vec<_>>().join(", ")
        )))
    }

    pub fn parse(src: &str) -> Result<Dialect, PostError> {
        let root =
            toml::parse(src).map_err(|e| PostError::Dialect(format!("line {}: {}", e.line, e.what)))?;
        let t = match root.get("dialect") {
            Some(Val::Table(t)) => t.clone(),
            _ => return Err(PostError::Dialect("no [dialect] table".into())),
        };
        let s = |k: &str| {
            toml::text(&t, k)
                .map(|x| x.to_string())
                .ok_or(PostError::Dialect(format!("missing `{k}`")))
        };
        let n = |k: &str| toml::num(&t, k).ok_or(PostError::Dialect(format!("missing `{k}`")));
        let d = |k: &str| n(k).and_then(|v| forge_post::decimals_of(k, v).map_err(PostError::Dialect));
        let point = match s("point")?.as_str() {
            "always" => Point::Always,
            "never" => Point::Never,
            "full" => Point::Full,
            x => return Err(PostError::Dialect(format!("point `{x}`"))),
        };
        Ok(Dialect {
            name: s("name")?,
            extension: s("extension")?,
            decimals: d("decimals")?,
            feed_decimals: d("feed_decimals")?,
            pitch_decimals: d("pitch_decimals")?,
            point,
            inch: false,
            t,
        })
    }

    /// The dialect posting in inches: its `units_inch` code in place of `units_mm` (`{units}`
    /// in `safe_start`), lengths and the thread lead at its inch decimals, feeds in inch/rev,
    /// the constant surface speed in ft/min. Refused where the dialect states no inch code.
    pub fn inch(&self) -> Result<Dialect, PostError> {
        if self.s("units_inch").is_empty() || self.s("units_mm").is_empty() {
            return Err(PostError::Dialect(format!(
                "{} states no inch code: post in mm (units: \"mm\")",
                self.name
            )));
        }
        let mut d = self.clone();
        let k = |key: &str, mm: u32| match toml::num(&self.t, key) {
            Some(x) => forge_post::decimals_of(key, x).map_err(PostError::Dialect),
            None => Ok((mm + 1).min(6)),
        };
        d.decimals = k("inch_decimals", self.decimals)?;
        d.feed_decimals = k("inch_feed_decimals", self.feed_decimals)?;
        d.pitch_decimals = k("inch_pitch_decimals", self.pitch_decimals)?;
        d.inch = true;
        Ok(d)
    }

    /// The code for a coolant (`coolant_flood`, `coolant_mist`, `coolant_through`,
    /// `coolant_off`); empty where the dialect has none.
    pub fn coolant(&self, c: forge_post::Coolant) -> &str {
        self.s(match c {
            forge_post::Coolant::Flood => "coolant_flood",
            forge_post::Coolant::Mist => "coolant_mist",
            forge_post::Coolant::Through => "coolant_through",
            forge_post::Coolant::Off => "coolant_off",
        })
    }

    /// The code that sets the program's units (`{units}` in `safe_start`).
    fn units(&self) -> &str {
        if self.inch {
            self.s("units_inch")
        } else {
            self.s("units_mm")
        }
    }

    /// One length unit of the text in mm, exactly (numerator, denominator), at k decimals.
    pub fn mm_per_unit(&self, k: u32) -> (f64, f64) {
        let p = 10f64.ipow(k as i32);
        if self.inch { (254.0, 10.0 * p) } else { (1.0, p) }
    }

    fn s(&self, k: &str) -> &str {
        toml::text(&self.t, k).unwrap_or("")
    }

    fn lines(&self, k: &str) -> Vec<String> {
        toml::texts(&self.t, k).unwrap_or_default()
    }
}

fn fill(tpl: &str, vars: &[(&str, String)]) -> String {
    let mut s = tpl.to_string();
    for (k, v) in vars {
        s = s.replace(&format!("{{{k}}}"), v);
    }
    s
}

/// A quantised program record. Positions are (X as a diameter, Z) in units of 10^-decimals.
#[derive(Clone, Debug, PartialEq)]
pub enum QRec {
    /// The start of op n (a comment with its name).
    Op(usize, String),
    Tool {
        t: u32,
        name: String,
    },
    Css {
        vc: Q,
        max_rpm: Q,
    },
    Rpm(Q),
    /// The op's coolant (the dialect's `coolant_flood` .. `coolant_off`).
    Coolant(forge_post::Coolant),
    Rapid([Q; 2]),
    Feed([Q; 2], Q),
    /// The centre's X is a diameter too, of the start's parity.
    Arc {
        to: [Q; 2],
        c: [Q; 2],
        cw: bool,
        f: Q,
    },
    Thread {
        to: [Q; 2],
        pitch: Q,
    },
    Stop,
    Home,
    /// A live op's start: the spindle to its C axis (`c_on`), turned to C (`c_index`, degrees
    /// at the length decimals), the live tool on at rpm with feeds per minute (`live_on`).
    LiveOn {
        c: Q,
        rpm: Q,
    },
    /// A live op's move of the tip: (X as a diameter, Y, Z); a feed's F in length per minute.
    Rapid3([Q; 3]),
    Feed3([Q; 3], Q),
    /// A live op's end: the live tool off, feeds per revolution again (`live_off`), the spindle
    /// out of its C axis (`c_off`).
    LiveOff,
}

#[derive(Clone, Debug, PartialEq)]
pub struct QProgram {
    pub number: u32,
    pub title: String,
    pub recs: Vec<QRec>,
}

/// What the control does, in integer units.
#[derive(Clone, Debug, PartialEq)]
pub enum Motion {
    Op(usize),
    Tool(u32),
    Css(Q, Q),
    Rpm(Q),
    Coolant(forge_post::Coolant),
    Rapid([Q; 2]),
    Feed([Q; 2], Q),
    Arc { to: [Q; 2], c: [Q; 2], cw: bool, f: Q },
    Thread { to: [Q; 2], pitch: Q },
    Stop,
    Home,
    LiveOn { c: Q, rpm: Q },
    Rapid3([Q; 3]),
    Feed3([Q; 3], Q),
    LiveOff,
}

/// The coolants as the language says them.
pub const COOLANT_WORDS: [(&str, forge_post::Coolant); 4] = [
    ("flood", forge_post::Coolant::Flood),
    ("mist", forge_post::Coolant::Mist),
    ("through", forge_post::Coolant::Through),
    ("off", forge_post::Coolant::Off),
];

/// A coolant as the language says it.
pub fn coolant_word(c: forge_post::Coolant) -> &'static str {
    COOLANT_WORDS
        .iter()
        .find(|(_, k)| *k == c)
        .map_or("off", |(w, _)| w)
}

/// The coolant a word names.
pub fn coolant_of_word(w: &str) -> Option<forge_post::Coolant> {
    COOLANT_WORDS.iter().find(|(n, _)| *n == w).map(|(_, k)| *k)
}

fn q(x: f64, k: u32) -> Result<Q, PostError> {
    quant(x, k).map_err(|e| PostError::Range(format!("{e:?}")))
}

/// A length or feed in mm (mm/rev) in the program's units, exactly: in inches x · 10 / 254.
fn ql(x: f64, k: u32, inch: bool) -> Result<Q, PostError> {
    if inch {
        quant_ratio(x, k, 10, 254).map_err(|e| PostError::Range(format!("{e:?}")))
    } else {
        q(x, k)
    }
}

/// The region a tool may pass through between the machine's home and the index point `index`
/// (ρ, z of the programmed point): every point at or beyond the index point in both ρ and z, the
/// rectangle any rapid between two such points stays in, in any axis order. Clear when each of
/// the setup's obstacles (part, bar, chuck, other workholding) lies, with the rapid clearance,
/// below that region in ρ or behind it in z, for the tool's bodies reaching from its reference
/// point. Err names what reaches in. (The home itself, at or beyond the index point on both
/// axes, is the machine's: checked against the travel when the setup is placed, by the caller.)
pub fn home_clear(
    s: &crate::ops::Setup,
    tool: &crate::insert::TurnTool,
    index: [f64; 2],
) -> Result<(), String> {
    use crate::check::Obstacle;
    // each body's least reach from the reference point, in ρ and z: over the region, the body
    // stays at ρ ≥ a and z ≥ b, its own a and b
    let mut reach: Vec<(String, f64, f64)> = vec![];
    for b in &tool.bodies {
        let (lo_r, lo_z) = match &b.cyl {
            Some(c) => (c.dx - c.r, c.z[0].min(c.z[1])),
            None => b.core.iter().fold((f64::INFINITY, f64::INFINITY), |(r, z), p| {
                (r.min(p[0] - b.r), z.min(p[1] - b.r))
            }),
        };
        let (a, bz) = (index[0] - tool.tip[0] + lo_r, index[1] - tool.tip[1] + lo_z);
        if !(a.is_finite() && bz.is_finite()) {
            return Err(format!("the tool's {} is not known", b.name));
        }
        reach.push((b.name.clone(), a, bz));
    }
    let c = s.rapid_clearance;
    let mut obs: Vec<(String, [f64; 4])> = vec![
        ("the part".into(), s.part.bbox),
        (
            "the bar".into(),
            [0.0, s.chuck.z_face - s.chuck.grip, s.bar_r, s.bar_front],
        ),
    ];
    let ch = Obstacle::of("chuck", &s.chuck_region(), 0.0).map_err(|e| format!("chuck: {e:?}"))?;
    obs.push(("the chuck".into(), ch.bbox));
    for (n, r) in &s.fixtures {
        let o = Obstacle::of(n, r, 0.0).map_err(|e| format!("{n}: {e:?}"))?;
        obs.push((n.clone(), o.bbox));
    }
    for (n, b) in obs {
        // bbox: [ρ lo, z lo, ρ hi, z hi]
        for (bn, a, bz) in &reach {
            if !(b[2] + c < *a || b[3] + c < *bz) {
                return Err(format!(
                    "{n} reaches ρ {:.3}, z {:.3}: the tool's {bn} between its home and the index point sweeps ρ ≥ {a:.3} and z ≥ {bz:.3}",
                    b[2], b[3]
                ));
            }
        }
    }
    Ok(())
}

/// The default index point (ρ, z of the programmed point) for the tools: 2 mm outside the bar,
/// and in front of the bar by 2 mm or, where a tool's bodies reach farther behind its tip, by that
/// reach and the rapid clearance and 1 mm more, so each tool's bodies there lie in front of the
/// work (`home_clear`).
pub fn default_index(s: &crate::ops::Setup, tools: &[&crate::insert::TurnTool]) -> [f64; 2] {
    let mut z = s.bar_front + 2.0;
    for t in tools {
        for b in &t.bodies {
            let lo_z = match &b.cyl {
                Some(c) => c.z[0].min(c.z[1]),
                None => b.core.iter().map(|p| p[1] - b.r).fold(f64::INFINITY, f64::min),
            };
            let behind = t.tip[1] - lo_z;
            if behind.is_finite() {
                z = z.max(s.bar_front + behind + s.rapid_clearance + 1.0);
            }
        }
    }
    [s.bar_r + 2.0, z.ceil()]
}

/// The program for the ops: each op's tool change, spindle, and steps, as the imaginary tip.
/// The ops are joined as planned (each op's first rapid from where the last one left the tip);
/// `quantize_indexed` joins them through a tool-change point.
pub fn quantize(ops: &[OpPath], number: u32, title: &str, d: &Dialect) -> Result<QProgram, PostError> {
    quantize_indexed(ops, number, title, d, None)
}

/// `quantize`, and with `index` = (ρ, z) of the programmed point (the imaginary tip, X as a
/// radius) the turret indexes there, clear of the work: after each op but the last the tip goes
/// out along Z to the index plane at the X it ended on, then across to the index point; the next
/// tool comes back across the plane to its start's X and in along Z to its start. Every leg is
/// one axis at a time, so a control's non-linear (dog-leg) G00 moves along the same line, and
/// each leg is read back and certified with the tool that makes it.
pub fn quantize_indexed(
    ops: &[OpPath],
    number: u32,
    title: &str,
    d: &Dialect,
    index: Option<[f64; 2]>,
) -> Result<QProgram, PostError> {
    let k = d.decimals;
    let inch = d.inch;
    let mut recs = Vec::new();
    let index = match index {
        Some(p) => Some([ql(2.0 * p[0], k, inch)?, ql(p[1], k, inch)?]),
        None => None,
    };
    // the last programmed point (X as a diameter), where the next op's tool starts
    let mut last: Option<[Q; 2]> = None;
    for (i, op) in ops.iter().enumerate() {
        if let (Some(ix), Some(e)) = (index, last) {
            // out of the work with the tool that is in it: Z first, then X (both before M05; a
            // live op's tool is stopped and the spindle out of C before its legs out)
            let stop = if matches!(recs.last(), Some(QRec::Stop)) {
                recs.pop()
            } else {
                None
            };
            let mut at = e;
            for p in [[e[0], e[1].max(ix[1])], ix] {
                if p != at {
                    recs.push(QRec::Rapid(p));
                    at = p;
                }
            }
            recs.extend(stop);
            last = Some(ix);
        }
        recs.push(QRec::Op(i, op.name.clone()));
        recs.push(QRec::Tool {
            t: op.t,
            name: op.tool.id.clone(),
        });
        if let Some(lv) = &op.live {
            if d.lines("live_on").is_empty() || d.s("c_index").is_empty() || d.lines("live_off").is_empty() {
                return Err(PostError::Dialect(format!(
                    "{} states no live-tool codes (live_on, c_index, live_off), so op {} ({}) is not posted: {}",
                    d.name,
                    i + 1,
                    op.name,
                    d.s("live_why")
                )));
            }
            // the C index and the live tool's start come at the op's start (below)
            let _ = lv;
        } else {
            match op.spindle {
                // m/min, or ft/min in inches (vc / 0.3048 = vc · 1250 / 381, exactly)
                Spindle::Css { vc, max_rpm } => recs.push(QRec::Css {
                    vc: if inch {
                        quant_ratio(vc, 0, 1250, 381).map_err(|e| PostError::Range(format!("{e:?}")))?
                    } else {
                        q(vc, 0)?
                    },
                    max_rpm: q(max_rpm, 0)?,
                }),
                Spindle::Rpm(r) => recs.push(QRec::Rpm(q(r, 0)?)),
            }
        }
        let coolant_rec = |recs: &mut Vec<QRec>| -> Result<(), PostError> {
            if let Some(c) = op.coolant {
                if d.coolant(c).is_empty() {
                    return Err(PostError::Dialect(format!(
                        "{} has no code for {} coolant (coolant: \"off\", or another)",
                        d.name,
                        coolant_word(c)
                    )));
                }
                recs.push(QRec::Coolant(c));
            }
            Ok(())
        };
        if op.live.is_none()
            && let Some(c) = op.coolant
        {
            if d.coolant(c).is_empty() {
                return Err(PostError::Dialect(format!(
                    "{} has no code for {} coolant (coolant: \"off\", or another)",
                    d.name,
                    coolant_word(c)
                )));
            }
            recs.push(QRec::Coolant(c));
        }
        let tip = op.tool.tip;
        let pos = |p: [f64; 2]| -> Result<[Q; 2], PostError> {
            Ok([ql(2.0 * (p[0] + tip[0]), k, inch)?, ql(p[1] + tip[1], k, inch)?])
        };
        let f = ql(op.f, d.feed_decimals, inch)?;
        let mut at = pos(op.start)?;
        if let (Some(ix), None) = (index, last) {
            // the first tool comes from the machine's home to the index point (home_clear: the
            // region beyond it is clear of the work), then in as the others
            recs.push(QRec::Rapid(ix));
            last = Some(ix);
        }
        if let (Some(ix), Some(from)) = (index, last) {
            // in from the index point: across the plane to the start's X, then along Z
            let via = [at[0], ix[1].max(at[1])];
            if via != from && via != at {
                recs.push(QRec::Rapid(via));
            }
        }
        recs.push(QRec::Rapid(at));
        if let Some(lv) = &op.live {
            // at the start, clear of the stock (live::CLEAR outside its radius, or in front of its
            // face): the spindle turns to C there (the stock turns within its own envelope), the
            // live tool starts, then its coolant
            recs.push(QRec::LiveOn {
                c: q(lv.c, k)?,
                rpm: q(lv.rpm, 0)?,
            });
            coolant_rec(&mut recs)?;
            let fm = ql(lv.f, d.feed_decimals, inch)?;
            let mut at3 = [at[0], 0, at[1]];
            for st in &lv.moves {
                let (p, feed) = match *st {
                    crate::live::LStep::Rapid(p) => (p, None),
                    crate::live::LStep::Feed(p) => (p, Some(fm)),
                };
                let qp = [ql(2.0 * p[0], k, inch)?, ql(p[1], k, inch)?, ql(p[2], k, inch)?];
                if qp == at3 {
                    continue;
                }
                at3 = qp;
                recs.push(match feed {
                    None => QRec::Rapid3(qp),
                    Some(f) => QRec::Feed3(qp, f),
                });
            }
            if at3[1] != 0 {
                return Err(PostError::Range(format!(
                    "op {} ({}) ends off Y0: a live op's moves end at Y0",
                    i + 1,
                    op.name
                )));
            }
            at = [at3[0], at3[2]];
        }
        for st in &op.steps {
            let r = match *st {
                Step::Rapid(p) => QRec::Rapid(pos(p)?),
                Step::Feed(p) => QRec::Feed(pos(p)?, f),
                Step::Thread { to, pitch } => QRec::Thread {
                    to: pos(to)?,
                    pitch: ql(pitch, d.pitch_decimals, inch)?,
                },
                Step::Arc { to, c, ccw } => {
                    let to = pos(to)?;
                    let cz = ql(c[1] + tip[1], k, inch)?;
                    let mut cx = ql(2.0 * (c[0] + tip[0]), k, inch)?;
                    if (cx - at[0]).rem_euclid(2) != 0 {
                        // to the start's parity, the nearer way to the true centre
                        let (un, ud) = d.mm_per_unit(k);
                        let exact = 2.0 * (c[0] + tip[0]) * ud / un;
                        cx += if (exact - cx as f64) >= 0.0 { 1 } else { -1 };
                    }
                    if to == at {
                        // a vanishing arc (its chord under the quantum): a control would read
                        // a whole turn; it is the point it rounds to
                        continue;
                    }
                    QRec::Arc {
                        to,
                        c: [cx, cz],
                        cw: ccw,
                        f,
                    }
                }
            };
            match &r {
                QRec::Rapid(p) | QRec::Feed(p, _) => {
                    if *p == at {
                        continue;
                    }
                    at = *p;
                }
                QRec::Arc { to, .. } | QRec::Thread { to, .. } => at = *to,
                _ => {}
            }
            recs.push(r);
        }
        // the op's coolant off with its spindle
        if op.coolant.is_some_and(|c| c != forge_post::Coolant::Off)
            && !d.coolant(forge_post::Coolant::Off).is_empty()
        {
            recs.push(QRec::Coolant(forge_post::Coolant::Off));
        }
        recs.push(if op.live.is_some() {
            QRec::LiveOff
        } else {
            QRec::Stop
        });
        last = Some(at);
    }
    // the last tool out to the index point the same way before the home (the home's own move is
    // the machine's, from a known point clear of the work)
    if let (Some(ix), Some(e)) = (index, last) {
        let stop = if matches!(recs.last(), Some(QRec::Stop)) {
            recs.pop()
        } else {
            None
        };
        let mut at = e;
        for p in [[e[0], e[1].max(ix[1])], ix] {
            if p != at {
                recs.push(QRec::Rapid(p));
                at = p;
            }
        }
        recs.extend(stop);
    }
    recs.push(QRec::Home);
    Ok(QProgram {
        number,
        title: title.to_string(),
        recs,
    })
}

/// What the program makes the control do.
pub fn motions(p: &QProgram) -> Vec<Motion> {
    p.recs
        .iter()
        .map(|r| match r {
            QRec::Op(i, _) => Motion::Op(*i),
            QRec::Tool { t, .. } => Motion::Tool(*t),
            QRec::Css { vc, max_rpm } => Motion::Css(*vc, *max_rpm),
            QRec::Rpm(r) => Motion::Rpm(*r),
            QRec::Coolant(c) => Motion::Coolant(*c),
            QRec::Rapid(p) => Motion::Rapid(*p),
            QRec::Feed(p, f) => Motion::Feed(*p, *f),
            QRec::Arc { to, c, cw, f } => Motion::Arc {
                to: *to,
                c: *c,
                cw: *cw,
                f: *f,
            },
            QRec::Thread { to, pitch } => Motion::Thread {
                to: *to,
                pitch: *pitch,
            },
            QRec::Stop => Motion::Stop,
            QRec::Home => Motion::Home,
            QRec::LiveOn { c, rpm } => Motion::LiveOn { c: *c, rpm: *rpm },
            QRec::Rapid3(p) => Motion::Rapid3(*p),
            QRec::Feed3(p, f) => Motion::Feed3(*p, *f),
            QRec::LiveOff => Motion::LiveOff,
        })
        .collect()
}

/// Writes the program in the dialect.
pub fn print(p: &QProgram, d: &Dialect) -> String {
    let k = d.decimals;
    let num = |v: Q| digits(v, k, d.point);
    let fnum = |v: Q, kk: u32| {
        digits(
            v,
            kk,
            if d.point == Point::Full {
                Point::Never
            } else {
                d.point
            },
        )
    };
    let mut lines: Vec<String> = Vec::new();
    let numbered = toml::boolean(&d.t, "line_numbers") == Some(true);
    let step = toml::num(&d.t, "line_step").unwrap_or(10.0) as i64;
    let mut n = toml::num(&d.t, "line_start").unwrap_or(10.0) as i64;
    let mut emit = |s: String, lines: &mut Vec<String>| {
        if s.is_empty() {
            return;
        }
        if numbered && s != "%" {
            lines.push(format!("N{n} {s}"));
            n += step;
        } else {
            lines.push(s);
        }
    };
    let strip = d.s("comment_strip").to_string();
    let clean = |t: &str| -> String { t.chars().filter(|c| !strip.contains(*c) && *c != '\n').collect() };
    for l in d.lines("program_open") {
        emit(
            fill(
                &l,
                &[("num", format!("{:04}", p.number)), ("title", clean(&p.title))],
            ),
            &mut lines,
        );
    }
    for l in d.lines("safe_start") {
        emit(fill(&l, &[("units", d.units().to_string())]), &mut lines);
    }
    let mut pos: [Option<Q>; 2] = [None, None];
    let mut posy: Option<Q> = None;
    let mut feed: Option<Q> = None;
    let mut motion: Option<&str> = None;
    let thread_g = d.s("thread").to_string();
    let thread_word = d.s("thread_word").to_string();
    for r in &p.recs {
        match r {
            QRec::Op(i, name) => emit(
                fill(
                    d.s("comment"),
                    &[("text", format!("op {}: {}", i + 1, clean(name)))],
                ),
                &mut lines,
            ),
            QRec::Tool { t, name } => {
                for l in d.lines("tool_change") {
                    emit(
                        fill(
                            &l,
                            &[
                                ("tt", format!("{t:02}")),
                                ("t", t.to_string()),
                                ("name", clean(name)),
                            ],
                        ),
                        &mut lines,
                    );
                }
                pos = [None, None];
                motion = None;
            }
            QRec::Css { vc, max_rpm } => {
                for l in d.lines("css") {
                    emit(
                        fill(&l, &[("vc", vc.to_string()), ("max", max_rpm.to_string())]),
                        &mut lines,
                    );
                }
            }
            QRec::Rpm(r) => {
                for l in d.lines("rpm") {
                    emit(fill(&l, &[("rpm", r.to_string())]), &mut lines);
                }
            }
            QRec::Coolant(c) => emit(d.coolant(*c).to_string(), &mut lines),
            QRec::Rapid(v) | QRec::Feed(v, _) | QRec::Thread { to: v, .. } | QRec::Arc { to: v, .. } => {
                let (g, force) = match r {
                    QRec::Rapid(_) => ("G00", false),
                    QRec::Feed(..) => ("G01", false),
                    QRec::Thread { .. } => (thread_g.as_str(), true),
                    QRec::Arc { cw, .. } => (if *cw { "G02" } else { "G03" }, true),
                    _ => unreachable!(),
                };
                let mut w: Vec<String> = Vec::new();
                if motion != Some(g) || force {
                    w.push(g.to_string());
                    motion = Some(g);
                }
                let start = pos;
                for (i, letter) in [(0, 'X'), (1, 'Z')] {
                    if force || pos[i] != Some(v[i]) {
                        w.push(format!("{letter}{}", num(v[i])));
                        pos[i] = Some(v[i]);
                    }
                }
                match r {
                    QRec::Arc { c, f, .. } => {
                        let (sx, sz) = (start[0].unwrap_or(0), start[1].unwrap_or(0));
                        w.push(format!("I{}", num((c[0] - sx) / 2)));
                        w.push(format!("K{}", num(c[1] - sz)));
                        if feed != Some(*f) {
                            w.push(format!("F{}", fnum(*f, d.feed_decimals)));
                            feed = Some(*f);
                        }
                    }
                    QRec::Feed(_, f) => {
                        if feed != Some(*f) {
                            w.push(format!("F{}", fnum(*f, d.feed_decimals)));
                            feed = Some(*f);
                        }
                    }
                    QRec::Thread { pitch, .. } => {
                        w.push(format!("{thread_word}{}", fnum(*pitch, d.pitch_decimals)));
                        // a control's F after a thread is the lead: the next feed restates its own
                        feed = None;
                    }
                    _ => {}
                }
                if w.len() > 1 || (w.len() == 1 && !w[0].starts_with('G')) {
                    emit(w.join(" "), &mut lines);
                }
            }
            QRec::Stop => emit(d.s("spindle_stop").to_string(), &mut lines),
            QRec::Home => {
                for l in d.lines("home") {
                    emit(l, &mut lines);
                }
            }
            QRec::LiveOn { c, rpm } => {
                for l in d.lines("c_on") {
                    emit(l, &mut lines);
                }
                emit(fill(d.s("c_index"), &[("c", num(*c))]), &mut lines);
                for l in d.lines("live_on") {
                    emit(fill(&l, &[("rpm", rpm.to_string())]), &mut lines);
                }
                // a live op's moves start at Y0 (every live op ends there; turning is on centre)
                posy = Some(0);
                motion = None;
                feed = None;
            }
            QRec::LiveOff => {
                for l in d.lines("live_off") {
                    emit(l, &mut lines);
                }
                for l in d.lines("c_off") {
                    emit(l, &mut lines);
                }
                motion = None;
                feed = None;
            }
            QRec::Rapid3(v) | QRec::Feed3(v, _) => {
                let g = if matches!(r, QRec::Rapid3(_)) {
                    "G00"
                } else {
                    "G01"
                };
                let mut w: Vec<String> = Vec::new();
                if motion != Some(g) {
                    w.push(g.to_string());
                    motion = Some(g);
                }
                if pos[0] != Some(v[0]) {
                    w.push(format!("X{}", num(v[0])));
                    pos[0] = Some(v[0]);
                }
                if posy != Some(v[1]) {
                    w.push(format!("Y{}", num(v[1])));
                    posy = Some(v[1]);
                }
                if pos[1] != Some(v[2]) {
                    w.push(format!("Z{}", num(v[2])));
                    pos[1] = Some(v[2]);
                }
                if let QRec::Feed3(_, f) = r
                    && feed != Some(*f)
                {
                    w.push(format!("F{}", fnum(*f, d.feed_decimals)));
                    feed = Some(*f);
                }
                if w.len() > 1 || (w.len() == 1 && !w[0].starts_with('G')) {
                    emit(w.join(" "), &mut lines);
                }
            }
        }
    }
    for l in d.lines("program_close") {
        emit(l, &mut lines);
    }
    let mut out = lines.join("\n");
    out.push('\n');
    out
}

#[derive(Clone, Debug, PartialEq)]
pub struct ReadError {
    pub line: usize,
    pub what: String,
}

/// Parses a number as the dialect writes it, to an integer at k decimals (exactly: digits only).
fn parse_q(s: &str, k: u32) -> Option<Q> {
    let (neg, s) = match s.strip_prefix('-') {
        Some(r) => (true, r),
        None => (false, s),
    };
    let (ip, fp) = match s.split_once('.') {
        Some((a, b)) => (a, b),
        None => (s, ""),
    };
    if fp.len() > k as usize || (ip.is_empty() && fp.is_empty()) {
        return None;
    }
    if !ip.chars().all(|c| c.is_ascii_digit()) || !fp.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let mut v: i64 = if ip.is_empty() { 0 } else { ip.parse().ok()? };
    let mut frac = fp.to_string();
    while frac.len() < k as usize {
        frac.push('0');
    }
    for _ in 0..k {
        v = v.checked_mul(10)?;
    }
    let f: i64 = if frac.is_empty() { 0 } else { frac.parse().ok()? };
    v += f;
    Some(if neg { -v } else { v })
}

/// Reads a program this post wrote back to the control's motions (op markers from its
/// comments). Anything it does not know is an error with its line: never a guess.
pub fn read(text: &str, d: &Dialect) -> Result<Vec<Motion>, ReadError> {
    let k = d.decimals;
    let err = |line: usize, what: &str| ReadError {
        line,
        what: what.to_string(),
    };
    let thread_g = d.s("thread").to_string();
    let thread_word = d.s("thread_word").chars().next().unwrap_or('F');
    let mut out = Vec::new();
    let mut pos: [Option<Q>; 2] = [None, None];
    let mut feed: Option<Q> = None;
    let mut motion: Option<String> = None;
    let mut ops = 0usize;
    let mut last_max: Option<Q> = None;
    // live tooling: the blocks as the dialect writes them, matched line by line in order
    let c_on = d.lines("c_on");
    let c_off = d.lines("c_off");
    let live_on = d.lines("live_on");
    let live_off = d.lines("live_off");
    let c_index = d.s("c_index").to_string();
    let mut live = false;
    let mut posy: Option<Q> = None;
    let mut pend_c: Option<Q> = None;
    let mut pend_rpm: Option<Q> = None;
    let mut on_at = 0usize;
    let mut off_at = 0usize;
    for (ln, raw) in text.lines().enumerate() {
        let ln = ln + 1;
        let mut s = raw.trim().to_string();
        if s.is_empty() || s == "%" {
            continue;
        }
        // a comment: an op's start when it stands alone after the line number
        let mut comment = None;
        if let Some(i) = s.find('(') {
            let j = s[i..]
                .find(')')
                .map(|j| i + j)
                .ok_or(err(ln, "an unclosed comment"))?;
            comment = Some(s[i + 1..j].to_string());
            s = format!("{}{}", &s[..i], &s[j + 1..]);
        }
        if let Some(i) = s.find(';') {
            comment = Some(s[i + 1..].trim().to_string());
            s.truncate(i);
        }
        let words: Vec<&str> = s.split_whitespace().collect();
        let words: Vec<&str> = words.into_iter().filter(|w| !w.starts_with('N')).collect();
        {
            let line = words.join(" ");
            if !line.is_empty() {
                // the live blocks: c_on, then the C index, then live_on; live_off, then c_off
                if !live && pend_c.is_none() && on_at == 0 && c_on.contains(&line) {
                    continue;
                }
                if !live
                    && on_at == 0
                    && !c_index.is_empty()
                    && let Some(v) = capture(&c_index, &line, "c")
                {
                    pend_c = Some(parse_q(&v, k).ok_or(err(ln, &format!("C `{v}`")))?);
                    continue;
                }
                if !live
                    && pend_c.is_some()
                    && on_at < live_on.len()
                    && let Some(v) = capture(&live_on[on_at], &line, "rpm")
                {
                    if !v.is_empty() {
                        pend_rpm = Some(parse_q(&v, 0).ok_or(err(ln, &format!("live rpm `{v}`")))?);
                    }
                    on_at += 1;
                    if on_at == live_on.len() {
                        out.push(Motion::LiveOn {
                            c: pend_c.take().unwrap_or(0),
                            rpm: pend_rpm
                                .take()
                                .ok_or(err(ln, "a live tool started with no speed"))?,
                        });
                        live = true;
                        on_at = 0;
                        posy = Some(0);
                        motion = None;
                        feed = None;
                    }
                    continue;
                }
                if live && off_at < live_off.len() && live_off[off_at] == line {
                    off_at += 1;
                    if off_at == live_off.len() {
                        out.push(Motion::LiveOff);
                        live = false;
                        off_at = 0;
                        posy = None;
                        motion = None;
                        feed = None;
                    }
                    continue;
                }
                if !live && c_off.contains(&line) && matches!(out.last(), Some(Motion::LiveOff)) {
                    continue;
                }
                if pend_c.is_some() {
                    return Err(err(ln, "a C index not followed by the live tool's start"));
                }
            }
        }
        if words.is_empty() {
            if let Some(c) = &comment
                && is_op_comment(raw)
                && let Some(rest) = c.strip_prefix("op ")
                && let Some((n, _)) = rest.split_once(':')
            {
                let n: usize = n.trim().parse().map_err(|_| err(ln, "an op comment's number"))?;
                if n != ops + 1 {
                    return Err(err(ln, &format!("op {n} after op {ops}")));
                }
                out.push(Motion::Op(ops));
                ops += 1;
            }
            continue;
        }
        let mut x: Option<Q> = None;
        let mut y: Option<Q> = None;
        let mut z: Option<Q> = None;
        let mut i_: Option<Q> = None;
        let mut k_: Option<Q> = None;
        let mut f: Option<String> = None;
        let mut pitch: Option<Q> = None;
        let mut gm: Option<String> = None;
        let mut s_word: Option<Q> = None;
        let mut others: Vec<String> = Vec::new();
        for w in &words {
            let (l, v) = w.split_at(1);
            match l {
                "G" => match v {
                    "00" | "01" | "02" | "03" => gm = Some(format!("G{v}")),
                    _ if format!("G{v}") == thread_g => gm = Some(thread_g.clone()),
                    _ => others.push(w.to_string()),
                },
                "X" => x = Some(parse_q(v, k).ok_or(err(ln, &format!("X `{v}`")))?),
                "Z" => z = Some(parse_q(v, k).ok_or(err(ln, &format!("Z `{v}`")))?),
                "Y" if live => y = Some(parse_q(v, k).ok_or(err(ln, &format!("Y `{v}`")))?),
                "Y" => return Err(err(ln, "a Y move outside a live op")),
                "I" => i_ = Some(parse_q(v, k).ok_or(err(ln, &format!("I `{v}`")))?),
                "K" if thread_word != 'K' || gm.as_deref() != Some(thread_g.as_str()) => {
                    k_ = Some(parse_q(v, k).ok_or(err(ln, &format!("K `{v}`")))?)
                }
                "S" => s_word = Some(parse_q(v, 0).ok_or(err(ln, &format!("S `{v}`")))?),
                _ if l.starts_with(thread_word) && gm.as_deref() == Some(thread_g.as_str()) => {
                    pitch = Some(parse_q(v, d.pitch_decimals).ok_or(err(ln, &format!("pitch `{v}`")))?)
                }
                "F" => f = Some(v.to_string()),
                _ => others.push(w.to_string()),
            }
        }
        // spindle and tool words
        let line = words.join(" ");
        if let Some(t) = tool_of(&line, d) {
            out.push(Motion::Tool(t));
            pos = [None, None];
            motion = None;
            continue;
        }
        if others.iter().any(|w| w == "G50") {
            last_max = Some(s_word.ok_or(err(ln, "G50 without S"))?);
            continue;
        }
        if others.iter().any(|w| w == "G96") {
            let max = css_max(&line, d)
                .or(last_max)
                .ok_or(err(ln, "constant surface speed without its top speed"))?;
            out.push(Motion::Css(s_word.ok_or(err(ln, "G96 without S"))?, max));
            continue;
        }
        if others.iter().any(|w| w == "G97") {
            out.push(Motion::Rpm(s_word.ok_or(err(ln, "G97 without S"))?));
            continue;
        }
        if line == d.s("spindle_stop") {
            out.push(Motion::Stop);
            continue;
        }
        // a coolant code, as the dialect writes it
        if let Some(c) = [
            forge_post::Coolant::Flood,
            forge_post::Coolant::Mist,
            forge_post::Coolant::Through,
            forge_post::Coolant::Off,
        ]
        .into_iter()
        .find(|c| !d.coolant(*c).is_empty() && line == d.coolant(*c))
        {
            out.push(Motion::Coolant(c));
            continue;
        }
        // the units: the dialect's code for the other system is a program this post did not
        // write (its numbers would be read in the wrong unit)
        let other = if d.inch {
            d.s("units_mm")
        } else {
            d.s("units_inch")
        };
        if !other.is_empty() && others.iter().any(|w| w == other) {
            return Err(err(ln, &format!("`{other}`: the program is not in those units")));
        }
        if gm.is_none() && x.is_none() && y.is_none() && z.is_none() {
            // a setting or a home line
            if d.lines("home").iter().any(|h| h == &line) && !matches!(out.last(), Some(Motion::Home)) {
                out.push(Motion::Home);
            }
            continue;
        }
        if let Some(g) = gm {
            motion = Some(g);
        }
        let g = motion.clone().ok_or(err(ln, "a move with no motion mode"))?;
        let start = pos;
        let to = [
            x.or(pos[0]).ok_or(err(ln, "no X yet"))?,
            z.or(pos[1]).ok_or(err(ln, "no Z yet"))?,
        ];
        if let Some(fv) = &f {
            feed = Some(parse_q(fv, d.feed_decimals).ok_or(err(ln, &format!("F `{fv}`")))?);
        }
        pos = [Some(to[0]), Some(to[1])];
        if live {
            let to3 = [to[0], y.or(posy).ok_or(err(ln, "no Y yet"))?, to[1]];
            posy = Some(to3[1]);
            match g.as_str() {
                "G00" => out.push(Motion::Rapid3(to3)),
                "G01" => out.push(Motion::Feed3(to3, feed.ok_or(err(ln, "a feed with no F"))?)),
                _ => return Err(err(ln, &format!("motion `{g}` in a live op"))),
            }
            continue;
        }
        match g.as_str() {
            "G00" => out.push(Motion::Rapid(to)),
            "G01" => out.push(Motion::Feed(to, feed.ok_or(err(ln, "a feed with no F"))?)),
            "G02" | "G03" => {
                let (sx, sz) = (
                    start[0].ok_or(err(ln, "an arc with no start"))?,
                    start[1].ok_or(err(ln, "an arc with no start"))?,
                );
                let c = [
                    sx + 2 * i_.ok_or(err(ln, "an arc without I"))?,
                    sz + k_.ok_or(err(ln, "an arc without K"))?,
                ];
                out.push(Motion::Arc {
                    to,
                    c,
                    cw: g == "G02",
                    f: feed.ok_or(err(ln, "an arc with no F"))?,
                });
            }
            _ if g == thread_g => {
                out.push(Motion::Thread {
                    to,
                    pitch: pitch.ok_or(err(ln, "a thread pass without its lead"))?,
                });
                feed = None;
            }
            _ => return Err(err(ln, &format!("motion `{g}`"))),
        }
    }
    Ok(out)
}

/// The value a template's `{key}` stands for in a line it matches (empty for a template without
/// it); None: the line is not the template's.
fn capture(tpl: &str, line: &str, key: &str) -> Option<String> {
    let mark = format!("{{{key}}}");
    match tpl.split_once(&mark) {
        None => (tpl == line).then(String::new),
        Some((a, b)) => {
            let mid = line.strip_prefix(a)?.strip_suffix(b)?;
            (!mid.is_empty() && !mid.contains(' ')).then(|| mid.to_string())
        }
    }
}

fn is_op_comment(raw: &str) -> bool {
    // an op's comment stands alone on its line (after a line number)
    let s = raw.trim();
    let s = match s.split_once(' ') {
        Some((n, r)) if n.starts_with('N') => r,
        _ => s,
    };
    (s.starts_with('(') && s.ends_with(')')) || s.starts_with(';')
}

fn tool_of(line: &str, d: &Dialect) -> Option<u32> {
    let tpl = d.lines("tool_change");
    let first = tpl.first()?;
    if first.contains("{tt}{tt}") {
        // T0101
        let w = line.split_whitespace().next()?;
        let v = w.strip_prefix('T')?;
        if v.len() == 4 && v.chars().all(|c| c.is_ascii_digit()) && v[..2] == v[2..] {
            return v[..2].parse().ok();
        }
        None
    } else {
        // T1 M06 ...
        let mut it = line.split_whitespace();
        let w = it.next()?;
        let v = w.strip_prefix('T')?;
        if it.next()?.starts_with("M6") || line.contains("M06") {
            return v.parse().ok();
        }
        None
    }
}

/// The top speed of CSS when the dialect states it on the G96 line (LinuxCNC's D word); else
/// it came on a G50 line before.
fn css_max(line: &str, d: &Dialect) -> Option<Q> {
    if d.s("css_max_word") != "D" {
        return None;
    }
    for w in line.split_whitespace() {
        if let Some(v) = w.strip_prefix('D') {
            return parse_q(v, 0);
        }
    }
    None
}

/// G6: the text, read back, is the program's motions.
pub fn round_trip(p: &QProgram, d: &Dialect) -> Result<(String, Vec<Motion>), String> {
    let text = print(p, d);
    let back = read(&text, d).map_err(|e| format!("line {}: {}", e.line, e.what))?;
    let want = motions(p);
    if back != want {
        let i = back
            .iter()
            .zip(want.iter())
            .position(|(a, b)| a != b)
            .unwrap_or(back.len().min(want.len()));
        return Err(format!(
            "the text does not read back as the program: at motion {i}, read {:?}, meant {:?}",
            back.get(i),
            want.get(i)
        ));
    }
    Ok((text, back))
}

/// A live op's posted moves, as the text means them, per op (None for a turning op): its start
/// (the tip where its first own move begins, at Y0) and its moves, (x radius, y, z) in mm.
pub fn posted_live(
    ms: &[Motion],
    n_ops: usize,
    d: &Dialect,
) -> Vec<Option<([f64; 3], Vec<crate::live::LStep>)>> {
    let (un, ud) = d.mm_per_unit(d.decimals);
    let mm = |p: [Q; 3]| {
        [
            p[0] as f64 * un / (2.0 * ud),
            p[1] as f64 * un / ud,
            p[2] as f64 * un / ud,
        ]
    };
    let mut out: Vec<Option<([f64; 3], Vec<crate::live::LStep>)>> = vec![None; n_ops];
    let mut cur: Option<usize> = None;
    let mut last: Option<[Q; 3]> = None;
    for m in ms {
        match m {
            Motion::Op(i) => cur = Some(*i),
            Motion::Home => last = None,
            Motion::Rapid(p) | Motion::Feed(p, _) => last = Some([p[0], 0, p[1]]),
            Motion::Arc { to, .. } | Motion::Thread { to, .. } => last = Some([to[0], 0, to[1]]),
            Motion::Rapid3(p) | Motion::Feed3(p, _) => {
                if let (Some(oi), Some(from)) = (cur, last)
                    && oi < n_ops
                {
                    let e = out[oi].get_or_insert_with(|| (mm(from), Vec::new()));
                    e.1.push(match m {
                        Motion::Rapid3(_) => crate::live::LStep::Rapid(mm(*p)),
                        _ => crate::live::LStep::Feed(mm(*p)),
                    });
                }
                last = Some(*p);
            }
            _ => {}
        }
    }
    out
}

/// The posted motions as reference-point moves per op, for certify: (move, cutting, rapid,
/// step); the step indices count the op's posted moves.
pub fn posted_moves(ms: &[Motion], ops: &[OpPath], d: &Dialect) -> Vec<Vec<PMove>> {
    // one unit in mm, num / den (for mm the division by 10^k, bit for bit)
    let (un, ud) = d.mm_per_unit(d.decimals);
    let mut out: Vec<Vec<PMove>> = vec![Vec::new(); ops.len()];
    let mut cur: Option<usize> = None;
    // the programmed point (the imaginary tip) where the last motion left it: it carries over a
    // tool change, so each op's first rapid is a move of the new tool from where the last tool
    // stopped (it was once dropped there, and the move from one op to the next went unchecked:
    // hub_turn's part-off came out of the bore straight through the wall). After a home its
    // position is the machine's, not the program's: unknown here, so not a move checked
    let mut last: Option<[Q; 2]> = None;
    for m in ms {
        match m {
            Motion::Op(i) => {
                cur = Some(*i);
                continue;
            }
            Motion::Home => {
                last = None;
                continue;
            }
            _ => {}
        }
        let Some(oi) = cur else { continue };
        let tip = ops[oi].tool.tip;
        let refp = |p: [Q; 2]| {
            [
                p[0] as f64 * un / (2.0 * ud) - tip[0],
                p[1] as f64 * un / ud - tip[1],
            ]
        };
        if let Motion::Rapid3(p) | Motion::Feed3(p, _) = m {
            // a live op's own move: certified on the part turned to C (posted_live); the tip
            // ends it at Y0, where the next leg starts
            last = Some([p[0], p[2]]);
            continue;
        }
        let at = last.map(refp);
        let (mv, cut, rapid) = match m {
            Motion::Rapid(p) => {
                let b = refp(*p);
                (at.map(|a| Move::Line { a, b }), false, true)
            }
            Motion::Feed(p, _) => {
                let b = refp(*p);
                (at.map(|a| Move::Line { a, b }), true, false)
            }
            Motion::Thread { to, .. } => {
                let b = refp(*to);
                (at.map(|a| Move::Line { a, b }), true, false)
            }
            Motion::Arc { to, c, cw, .. } => {
                let b = refp(*to);
                let cc = refp(*c);
                (
                    at.map(|a| Move::Arc {
                        a,
                        b,
                        c: cc,
                        ccw: *cw,
                    }),
                    true,
                    false,
                )
            }
            _ => continue,
        };
        if let Some(mv) = mv {
            let n = out[oi].len();
            out[oi].push((mv, cut, rapid, n));
        }
        last = Some(match m {
            Motion::Rapid(p) | Motion::Feed(p, _) => *p,
            Motion::Thread { to, .. } | Motion::Arc { to, .. } => *to,
            _ => unreachable!("only motions reach here"),
        });
    }
    out
}
