//! The machining document for lathes: turning in .fg (kernel/forge-turn).
//!
//! A turning document is a machining document (first statement `machining`) whose setup is a
//! `lathe_setup(..)`. `forgecad cam` sends it here (forge-cli: one branch on `is_turning`); the
//! milling document stays in forge-cam-lang. The statements are the language's own, read by the
//! same parser; the calls are turning's built-ins:
//!
//! ```text
//! machining
//! shared bar = 32
//! f     = part("shaft.fg")
//! t1    = lathe_tool("od-rough-cnmg", t: 1)
//! t2    = lathe_tool("od-finish-dnmg", t: 2)
//! jaws  = chuck(face: -70, grip: 30, jaw: 15)
//! op1   = lathe_setup(f, bar: bar, front: 2, chuck: jaws, machine: "generic-lathe",
//!                     at: 100, offsets: ((1, 0, 0), (2, 0, 0)))
//! face  = turn_face(op1, tool: t1, to: 0, step: 1)
//! rough = turn_rough(op1, tool: t1, leave: 0.3, step: 2, to: -56)
//! fin   = turn_finish(op1, tool: t2, to: -55)
//! prog  = lathe_program(op1, post: "fanuc-lathe", number: 1)   # units: "inch" posts in inches
//! ```
//!
//! Also `bore_rough(op, tool:, leave:, step:, to:, from: D)` (D the drilled hole's diameter; then
//! `turn_finish` with a boring tool finishes the bore), `turn_groove(op, tool:, from:, to:, r:)`
//! (with an ID grooving bar, also `bore:` the bore's diameter on the way in), `turn_thread(op,
//! tool:, d:, pitch:, from:, to:, passes:)` (an ID thread insert cuts an internal thread),
//! `part_off(op, tool:, at:)`, `turn_drill(op, tool:, to:, peck:)`; `turn_rough` and
//! `turn_finish` with a left-hand tool work up the profile, `from:` Z0 `to:` Z1. Every op is
//! posted, read back (the round trip), and the path the text means is what is certified
//! (forge_turn::ops::certify). The reply is `forgecad.cam/1` with `"process": "turning"`.
use forge_agent::json::Json;
use forge_lang::syntax::{self, Arg, BinOp, Expr, ExprKind, StmtKind};
use forge_tooling::{feeds, resolve};
use forge_turn::insert::{self, TurnTool};
use forge_turn::machine::{self, Place};
use forge_turn::ops::{self, Chuck, OpPath, Report, Setup};
use forge_turn::post;
use std::collections::BTreeMap;
use std::path::Path;

/// Whether a source is a turning document: a machining document with a `lathe_setup` call.
pub fn is_turning(src: &str) -> bool {
    let Ok(p) = syntax::parse(src) else { return false };
    let machining = matches!(p.first().map(|s| &s.kind), Some(StmtKind::Expr(Expr { kind: ExprKind::Name(n), .. })) if n == "machining");
    machining
        && p.iter().any(|s| {
            matches!(&s.kind, StmtKind::Assign { value: Expr { kind: ExprKind::Call(f, _), .. }, .. }
                if matches!(&f.kind, ExprKind::Name(n) if n == "lathe_setup"))
        })
}

#[derive(Clone, Debug)]
enum V {
    Num(f64),
    Str(String),
    Tuple(Vec<V>),
    Part(usize),
    Tool(usize),
    Chuck(Chuck),
    Setup(usize),
    LiveTool(usize),
    #[allow(dead_code)]
    Op(usize),
}

/// An op of the document, as built.
#[derive(Clone, Debug)]
pub struct OpOut {
    pub name: String,
    pub kind: String,
    /// "built" (certified) or "refused".
    pub status: String,
    pub moves: usize,
    pub refusal: Option<String>,
    /// The cutting data the op was planned at, where the part names its stock (`part(..,
    /// material:)` or `group:`) and the tool turns or bores; None: the tool's own data.
    pub cutting: Option<Cutting>,
}

/// An op's cutting data: m/min, mm/rev, mm, and where each came from.
#[derive(Clone, Debug, PartialEq)]
pub struct Cutting {
    pub vc: f64,
    pub f: f64,
    pub ap: f64,
    pub source: String,
}

/// A part's stock: its ISO 513 group, and the forge-material record where it names one.
#[derive(Clone, Debug)]
struct Stock {
    group: String,
    material: Option<String>,
    family: Option<String>,
}

#[derive(Clone, Debug)]
pub struct ProgramOut {
    pub name: String,
    pub post: String,
    pub number: u32,
    pub text: Option<String>,
    pub error: Option<String>,
}

/// The document's result.
pub struct TurnCam {
    pub ok: bool,
    pub errors: Vec<String>,
    pub warnings: Vec<String>,
    pub ops: Vec<OpOut>,
    pub programs: Vec<ProgramOut>,
    pub report: Option<Report>,
    /// The exact in-process stock and the G4 leftover (`cam F check`); otherwise the normal
    /// path: the stock as columns, no leftover.
    pub exact: bool,
    parts: Vec<forge_turn::profile::HalfProfile>,
    tools: Vec<(TurnTool, u32)>,
    setups: Vec<(String, Setup)>,
    paths: Vec<(String, usize, OpPath)>,
    /// The tooling library (read only: shared, the built-in one never copied).
    lib: std::sync::Arc<forge_tooling::Library>,
    /// Per part, its stock; per setup, its part; per tool, its library insert's id.
    stocks: Vec<Option<Stock>>,
    setup_part: Vec<usize>,
    tool_insert: Vec<Option<String>>,
    /// The cutting data of the tool `tool_of` last handed an op.
    pending_cut: Option<Cutting>,
    /// Per part, the finished part (with what live tools make), where it is not the turned part
    /// itself (`part(.., turned: FEATURE)`); else None and the turned part is the part.
    finished: Vec<Option<forge_topo::Body>>,
    /// Per part, the body the live ops are checked against (the finished part, or the part).
    bodies: Vec<forge_topo::Body>,
    /// Live tools: the library's tool, its station, its reach from the tip (stickout).
    live_tools: Vec<(forge_tooling::Tool, u32, f64)>,
}

/// A region's box: [ρ_min, z_min, ρ_max, z_max].
fn bbox_of(r: &forge_cam_geom::region::Region) -> [f64; 4] {
    let mut b = [f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY];
    for l in &r.loops {
        for sg in &l.segs {
            let (lo, hi) = forge_turn::ops::seg_box(sg);
            b = [b[0].min(lo[0]), b[1].min(lo[1]), b[2].max(hi[0]), b[3].max(hi[1])];
        }
    }
    b
}

fn named<'a>(a: &'a BTreeMap<String, V>, k: &str) -> Result<&'a V, String> {
    a.get(k).ok_or_else(|| format!("missing `{k}:`"))
}

fn num(a: &BTreeMap<String, V>, k: &str, default: Option<f64>) -> Result<f64, String> {
    match a.get(k) {
        Some(V::Num(x)) => Ok(*x),
        Some(v) => Err(format!("`{k}:` is not a number ({v:?})")),
        None => default.ok_or_else(|| format!("missing `{k}:`")),
    }
}

/// A clearance or tolerance: a finite length from 0 to `most`, its default `default`; anything
/// else refused with the fix (a negative clearance is not slack for a collision, a NaN passes
/// every comparison).
fn limit(a: &BTreeMap<String, V>, k: &str, default: f64, most: f64) -> Result<f64, String> {
    let v = num(a, k, Some(default))?;
    // a clearance is more than 0: every clearance statement the checks rest on (verify/forge-cam:
    // clear_of_frontier, G2open_of_closedForm, G3_of_closedForm, turn_clear) assumes 0 < c, and
    // at c = 0 none of them says anything; a tolerance may be 0
    let tol = k == "tol";
    if v.is_finite() && (v > 0.0 || tol && v == 0.0) && v <= most {
        return Ok(v);
    }
    Err(format!(
        "BadLimit: `{k}: {v}` must be a length {} {most} mm: a check never takes a negative, zero, infinite or NaN limit as slack. SetArg {k}: {default}",
        if tol { "from 0 to" } else { "over 0 and at most" }
    ))
}

/// `k: (z0, z1)` or `k: ((z0, z1), (z2, z3), ..)`: z ranges; none when absent.
fn ranges(a: &BTreeMap<String, V>, k: &str) -> Result<Vec<(f64, f64)>, String> {
    let pair = |v: &V| match v {
        V::Tuple(p) => match p.as_slice() {
            [V::Num(x), V::Num(y)] => Some((*x, *y)),
            _ => None,
        },
        _ => None,
    };
    match a.get(k) {
        None => Ok(vec![]),
        Some(v) => {
            if let Some(p) = pair(v) {
                return Ok(vec![p]);
            }
            match v {
                V::Tuple(xs) => xs
                    .iter()
                    .map(|x| pair(x).ok_or_else(|| format!("`{k}:` holds z ranges (z0, z1)")))
                    .collect(),
                _ => Err(format!("`{k}:` holds z ranges (z0, z1)")),
            }
        }
    }
}

fn text(a: &BTreeMap<String, V>, k: &str, default: Option<&str>) -> Result<String, String> {
    match a.get(k) {
        Some(V::Str(s)) => Ok(s.clone()),
        Some(v) => Err(format!("`{k}:` is not text ({v:?})")),
        None => default
            .map(str::to_string)
            .ok_or_else(|| format!("missing `{k}:`")),
    }
}

impl TurnCam {
    fn eval(&self, e: &Expr, env: &BTreeMap<String, V>) -> Result<V, String> {
        Ok(match &e.kind {
            ExprKind::Num(x, _) => V::Num(*x),
            ExprKind::Str(s) => V::Str(s.clone()),
            ExprKind::Name(n) => env.get(n).cloned().ok_or_else(|| format!("unknown name `{n}`"))?,
            ExprKind::Neg(x) => match self.eval(x, env)? {
                V::Num(v) => V::Num(-v),
                v => return Err(format!("minus of {v:?}")),
            },
            ExprKind::Tuple(xs) | ExprKind::List(xs) => {
                V::Tuple(xs.iter().map(|x| self.eval(x, env)).collect::<Result<_, _>>()?)
            }
            ExprKind::Bin(op, l, r) => match (self.eval(l, env)?, self.eval(r, env)?) {
                (V::Num(a), V::Num(b)) => V::Num(match op {
                    BinOp::Add => a + b,
                    BinOp::Sub => a - b,
                    BinOp::Mul => a * b,
                    BinOp::Div => a / b,
                    _ => return Err(format!("operator {op:?} in a turning document")),
                }),
                _ => return Err("arithmetic on a non-number".into()),
            },
            ExprKind::Call(f, args) => {
                let ExprKind::Name(fname) = &f.kind else {
                    return Err("a call of a non-built-in".into());
                };
                let a = self.named_args(args, env)?;
                match fname.as_str() {
                    "chuck" => {
                        // the chuck is an obstacle the checks keep clear of: its sizes are over 0
                        // (a negative jaw made a chuck smaller than the jaws), its face finite
                        let pos = |k: &str, d: Option<f64>| -> Result<f64, String> {
                            let v = num(&a, k, d)?;
                            if v.is_finite() && v > 0.0 {
                                Ok(v)
                            } else {
                                Err(format!(
                                    "BadValue: chuck(.., {k}: {v}) must be a length over 0 mm. SetArg {k}: the chuck's own"
                                ))
                            }
                        };
                        let face = num(&a, "face", None)?;
                        if !face.is_finite() {
                            return Err(format!("BadValue: chuck(face: {face}) is not a finite number"));
                        }
                        V::Chuck(Chuck {
                            z_face: face,
                            grip: pos("grip", None)?,
                            jaw_height: pos("jaw", None)?,
                            body_r: pos("body_r", Some(80.0))?,
                            body_len: pos("body_len", Some(60.0))?,
                        })
                    }
                    x => return Err(format!("`{x}(..)` inside an argument: only chuck(..) is")),
                }
            }
            _ => return Err("an expression a turning document does not take".into()),
        })
    }

    fn named_args(&self, args: &[Arg], env: &BTreeMap<String, V>) -> Result<BTreeMap<String, V>, String> {
        let mut out = BTreeMap::new();
        let mut pos = 0;
        for a in args {
            let v = self.eval(&a.value, env)?;
            match &a.name {
                Some((n, _)) => {
                    out.insert(n.clone(), v);
                }
                None => {
                    out.insert(format!("#{pos}"), v);
                    pos += 1;
                }
            }
        }
        Ok(out)
    }

    /// A second operation from lathe setup k (part pi): the part turned end for end
    /// (z ↦ zf − z, zf its back plus its front, so it keeps its z range), the stock the first
    /// left of it, and the radius the jaws grip. The first must part the piece off and be
    /// certified. Its exact stock is cut at the blade's far side and grown by 1 µm (twice the
    /// most the posted text's rounding, 0.5 µm at 3 decimals, moves a cut), so it holds the real
    /// piece.
    fn second_op(
        &self,
        k: usize,
        pi: usize,
        chuck: &forge_turn::ops::Chuck,
    ) -> Result<
        (
            forge_turn::profile::HalfProfile,
            forge_cam_geom::region::Region,
            f64,
        ),
        String,
    > {
        use forge_cam_geom::boolean::{Op, boolean, region_of};
        if self.setup_part[k] != pi {
            return Err("from: a lathe setup of the same part".into());
        }
        let (name, s1) = &self.setups[k];
        if s1.start.is_some() {
            return Err(format!(
                "from: `{name}` is itself a second operation: a third is not taken yet"
            ));
        }
        let job: Vec<forge_turn::ops::OpPath> = self
            .paths
            .iter()
            .filter(|p| p.1 == k)
            .map(|p| p.2.clone())
            .collect();
        let Some(cut) = job
            .iter()
            .rev()
            .find(|p| p.tool.kind == forge_turn::insert::Kind::Part)
        else {
            return Err(format!(
                "from: `{name}` does not part the piece off: end it with part_off(..) so the second operation has the piece to grip"
            ));
        };
        // the blade's far side: its reference point is its nose radius from it
        let zc = cut.start[1] - cut.tool.re;
        // the exact stock (booleans): the columns may stand a sliver proud of a turned diameter
        let rep = forge_turn::ops::certify(s1, &job, None)?;
        if !rep.ok() {
            return Err(format!(
                "from: `{name}` is refused, so what it leaves is not known"
            ));
        }
        let end = rep
            .stock_end
            .ok_or("from: the first operation's stock is not known")?;
        let big = s1.bar_r + 10.0;
        let piece_box = forge_cam_geom::region::Region {
            loops: vec![forge_turn::profile::rect(0.0, zc, big, s1.bar_front + 10.0)],
        };
        let piece =
            region_of(&boolean(&end, &piece_box, Op::Inter).map_err(|e| format!("the piece: {e:?}"))?);
        let (grown, _) =
            forge_cam_geom::offset::offset(&piece, -0.001).map_err(|e| format!("the piece: {e:?}"))?;
        // the axis stays the axis: what the growing put past it is cut back
        let right = forge_cam_geom::region::Region {
            loops: vec![forge_turn::profile::rect(
                0.0,
                zc - 1.0,
                big + 1.0,
                s1.bar_front + 11.0,
            )],
        };
        let piece = region_of(
            &boolean(&region_of(&grown), &right, Op::Inter).map_err(|e| format!("the piece: {e:?}"))?,
        );
        let pb = self.parts[pi].bbox;
        let zf = pb[1] + pb[3];
        let start = forge_turn::profile::flip_z(&piece, zf);
        // the jaws close on the widest of the piece in their band
        let band = forge_cam_geom::region::Region {
            loops: vec![forge_turn::profile::rect(
                0.0,
                chuck.z_face - chuck.grip,
                big + 1.0,
                chuck.z_face,
            )],
        };
        let held = region_of(&boolean(&start, &band, Op::Inter).map_err(|e| format!("the grip: {e:?}"))?);
        if held.loops.is_empty() {
            return Err(format!(
                "the jaws grip nothing: the piece turned end for end has no stock between z = {} and {}",
                chuck.z_face - chuck.grip,
                chuck.z_face
            ));
        }
        let grip_r = bbox_of(&held)[2];
        Ok((self.parts[pi].flipped(zf), start, grip_r))
    }

    fn setup_of(&self, a: &BTreeMap<String, V>) -> Result<usize, String> {
        match named(a, "#0")? {
            V::Setup(i) => Ok(*i),
            v => Err(format!("the first argument is a lathe_setup, not {v:?}")),
        }
    }

    /// The op's tool, at the cutting data for its setup's stock (`cut_for`).
    fn tool_of(&mut self, a: &BTreeMap<String, V>) -> Result<(TurnTool, u32), String> {
        let ti = match named(a, "tool")? {
            V::Tool(i) => *i,
            v => return Err(format!("`tool:` is a lathe_tool, not {v:?}")),
        };
        let (mut t, st) = self.tools[ti].clone();
        self.pending_cut = None;
        if let Ok(si) = self.setup_of(a)
            && let Some(mut c) = self.cut_for(ti, si)?
        {
            // the op's own `step:` is the depth it cuts at: reported as it is, not the data's ap
            if let Some(V::Num(step)) = a.get("step") {
                c.ap = *step;
                c.source = format!("{}; ap: the op's step", c.source);
            }
            t.vc = c.vc;
            t.f = c.f;
            t.ap = c.ap;
            t.source = c.source.clone();
            self.pending_cut = Some(c);
        }
        // the op's own cutting data, over the tool's or the data's: `feed:` mm/rev, `vc:` m/min
        let own = |k: &str| -> Result<Option<f64>, String> {
            match a.get(k) {
                None => Ok(None),
                Some(V::Num(x)) if x.is_finite() && *x > 0.0 => Ok(Some(*x)),
                Some(v) => Err(format!("`{k}:` is a number above 0, not {v:?}")),
            }
        };
        // with no data for the stock, the op's own values are its cutting data, said as the op's
        if (a.contains_key("feed") || a.contains_key("vc")) && self.pending_cut.is_none() {
            self.pending_cut = Some(Cutting {
                vc: t.vc,
                f: t.f,
                ap: t.ap,
                source: "the tool's".into(),
            });
        }
        if let Some(f) = own("feed")? {
            t.f = f;
            t.source = format!("{}; f: the op's feed", t.source);
            if let Some(c) = self.pending_cut.as_mut() {
                c.f = f;
                c.source = format!("{}; f: the op's feed", c.source);
            }
        }
        if let Some(vc) = own("vc")? {
            t.vc = vc;
            t.source = format!("{}; vc: the op's", t.source);
            if let Some(c) = self.pending_cut.as_mut() {
                c.vc = vc;
                c.source = format!("{}; vc: the op's", c.source);
            }
        }
        Ok((t, st))
    }

    /// A turning or boring tool's cutting data for its setup's stock: its library insert's
    /// maker row (forge_tooling Insert::preset_for: the grade's row naming the stock material,
    /// else its lead row; no grade stated, the slowest grade's), else the group's generic class
    /// (the 10th percentile of the makers' insert rows, data/generic.toml). None where the part
    /// names no stock, the tool grooves, parts, threads or drills, or no data covers the group.
    fn cut_for(&self, ti: usize, si: usize) -> Result<Option<Cutting>, String> {
        let Some(stock) = self.setup_part.get(si).and_then(|&p| self.stocks[p].as_ref()) else {
            return Ok(None);
        };
        let t = &self.tools[ti].0;
        if !matches!(t.kind, insert::Kind::Turn | insert::Kind::Bore) {
            return Ok(None);
        }
        let generic = || {
            self.lib
                .turn_generic(&stock.group, stock.family.as_deref())
                .map(|g| resolve::TurnData::from_generic(g, None))
        };
        let data = match self.tool_insert[ti]
            .as_deref()
            .and_then(|id| self.lib.inserts.iter().find(|i| i.id == id))
        {
            Some(ins) => {
                let grade = (!ins.grade.is_empty()).then_some(ins.grade.as_str());
                match ins.preset_for(&stock.group, grade, stock.material.as_deref()) {
                    Ok(Some(p)) => Some(resolve::TurnData::from_pick(&p, None)),
                    Ok(None) => generic(),
                    Err(gs) => {
                        return Err(format!(
                            "insert `{}`: no grade {} rows for group {}; its grades: {}",
                            ins.id,
                            grade.unwrap_or("?"),
                            stock.group,
                            gs.join(", ")
                        ));
                    }
                }
            }
            None => generic(),
        };
        Ok(data.map(|d| Cutting {
            vc: d.vc.unwrap_or(t.vc),
            f: d.f.unwrap_or(t.f),
            ap: d.ap.unwrap_or(t.ap),
            source: d.source,
        }))
    }

    /// `part(.., material: M)` or `part(.., group: G)`: the stock, by its forge-material record
    /// (its `machining.iso513`, else its family's ISO 513 group) or by an ISO 513 group alone.
    fn stock_of(a: &BTreeMap<String, V>, dir: &Path) -> Result<Option<Stock>, String> {
        if let Some(V::Str(name)) = a.get("material") {
            let libs = forge_material::Libraries::cached(Some(dir));
            let Some((_, m)) = libs.find(name) else {
                return Err(format!(
                    "no material `{name}` in the material libraries; near: {}",
                    libs.near(name).join(", ")
                ));
            };
            let group = match m.extra("machining.iso513") {
                Some(forge_material::Value::Str(g)) => g.clone(),
                _ => feeds::iso_group_of_family(&m.family)
                    .ok_or_else(|| {
                        format!("{} is family {}, which ISO 513 does not class", m.name, m.family)
                    })?
                    .to_string(),
            };
            return Ok(Some(Stock {
                group,
                material: Some(m.name.clone()),
                family: Some(m.family.clone()),
            }));
        }
        match a.get("group") {
            Some(V::Str(g)) if ["P", "M", "K", "N", "S", "H"].contains(&g.as_str()) => Ok(Some(Stock {
                group: g.clone(),
                material: None,
                family: None,
            })),
            Some(v) => Err(format!(
                "`group:` is an ISO 513 group (P, M, K, N, S, H), not {v:?}"
            )),
            None => Ok(None),
        }
    }

    fn call(&mut self, name: &str, f: &str, a: &BTreeMap<String, V>, dir: &Path) -> Result<V, String> {
        let op =
            |me: &mut TurnCam, kind: &str, r: Result<OpPath, ops::OpError>, s: usize| -> Result<V, String> {
                let mut p = r.map_err(|e| format!("{kind}: {e:?}"))?;
                // the op's own spindle speed (G97, constant rpm) and coolant
                match a.get("rpm") {
                    None => {}
                    Some(V::Num(n)) if n.is_finite() && *n >= 1.0 && n.fract() == 0.0 => {
                        p.spindle = ops::Spindle::Rpm(*n)
                    }
                    Some(v) => return Err(format!("`rpm:` is a whole number of rpm, not {v:?}")),
                }
                if let Some(c) = a.get("coolant") {
                    // by the words' table (forge-turn's), never a match on built-in-like words
                    let c = match c {
                        V::Str(w) => forge_turn::post::coolant_of_word(w)
                            .ok_or("coolant: \"flood\", \"mist\", \"through\" or \"off\"")?,
                        _ => return Err("coolant: \"flood\", \"mist\", \"through\" or \"off\"".into()),
                    };
                    let w = forge_turn::post::coolant_word(c);
                    if let Some(m) = &me.setups[s].1.machine
                        && c != forge_post::Coolant::Off
                        && !m.coolants.is_empty()
                        && !m.coolants.iter().any(|x| x == w)
                    {
                        return Err(format!(
                            "coolant: the machine `{}` has no {w} coolant (it has: {})",
                            m.name,
                            m.coolants.join(", ")
                        ));
                    }
                    p.coolant = Some(c);
                }
                me.paths.push((name.to_string(), s, p));
                me.ops.push(OpOut {
                    name: name.into(),
                    kind: kind.into(),
                    status: "planned".into(),
                    moves: me.paths.last().map_or(0, |p| {
                        p.2.live.as_ref().map_or(p.2.steps.len(), |l| l.moves.len())
                    }),
                    refusal: None,
                    cutting: me.pending_cut.take(),
                });
                Ok(V::Op(me.paths.len() - 1))
            };
        // an op's numbers: none infinite or NaN, the steps, feeds and counts over 0
        if f.starts_with("turn_") || f.starts_with("bore_") || f == "part_off" {
            for (k, v) in a {
                let V::Num(x) = v else { continue };
                if !x.is_finite() {
                    return Err(format!(
                        "BadValue: `{k}: {x}` is not a finite number. SetArg {k}: a number"
                    ));
                }
                if matches!(k.as_str(), "step" | "pitch" | "passes" | "d") && *x <= 0.0 {
                    return Err(format!(
                        "BadValue: `{k}: {x}` must be more than 0. SetArg {k}: a value over 0"
                    ));
                }
                if k == "peck" && *x < 0.0 {
                    return Err(format!(
                        "BadValue: `peck: {x}` is at least 0 (0: no pecks). SetArg peck: 0"
                    ));
                }
            }
        }
        match f {
            "part" => {
                let file = text(a, "#0", None)?;
                let path = dir.join(&file);
                let src =
                    forge_dirs::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
                let (run, _) = forge_lang::run(&src, forge_lang::Options::default(), Default::default());
                if !run.ok() {
                    return Err(format!(
                        "the part `{file}` does not build: {:?}",
                        run.errors.first()
                    ));
                }
                let body = run.body.ok_or("the part has no body")?;
                // `turned: FEATURE`: the part as it stood after that feature is what is turned;
                // the features after it (cross holes, flats) are the live tools', checked on the
                // finished part
                let (turned, finished) = match a.get("turned") {
                    None => (body.clone(), None),
                    Some(V::Str(feat)) => {
                        let (r, _) = forge_lang::run(
                            &src,
                            forge_lang::Options {
                                until: Some(feat.clone()),
                                ..Default::default()
                            },
                            Default::default(),
                        );
                        if !r.ok() {
                            return Err(format!(
                                "turned: `{feat}`: the part up to it does not build: {:?}",
                                r.errors.first()
                            ));
                        }
                        let b = r
                            .body
                            .ok_or_else(|| format!("turned: `{feat}`: the part has no body there"))?;
                        (b, Some(body.clone()))
                    }
                    Some(v) => {
                        return Err(format!(
                            "turned: the name of the part's last turned feature, not {v:?}"
                        ));
                    }
                };
                let hp = forge_turn::profile::half_profile(&turned).map_err(|e| {
                    format!(
                        "the part is not a turned part about its z axis: {e:?}{}",
                        if a.contains_key("turned") {
                            ""
                        } else {
                            " (a part with cross holes or flats: `turned:` names its last turned feature, and live ops make the rest)"
                        }
                    )
                })?;
                self.stocks.push(Self::stock_of(a, dir)?);
                self.parts.push(hp);
                self.finished.push(finished);
                self.bodies.push(body);
                Ok(V::Part(self.parts.len() - 1))
            }
            "lathe_tool" => {
                let t = if a.contains_key("blade") {
                    self.blade_of_records(a)?
                } else if a.contains_key("drill") {
                    self.drill_of_records(a)?
                } else if a.contains_key("holder") {
                    self.tool_of_records(a)?
                } else {
                    let id = text(a, "#0", None)?;
                    insert::builtin(&id).map_err(|e| e.to_string())?
                };
                let st = num(a, "t", None)? as u32;
                let lib_insert = (a.contains_key("holder"))
                    .then(|| text(a, "insert", None).ok())
                    .flatten();
                self.tool_insert.push(lib_insert);
                self.tools.push((t, st));
                Ok(V::Tool(self.tools.len() - 1))
            }
            "lathe_setup" => {
                let V::Part(pi) = named(a, "#0")? else {
                    return Err("lathe_setup's first argument is a part(..)".into());
                };
                let V::Chuck(chuck) = named(a, "chuck")?.clone() else {
                    return Err("`chuck:` is a chuck(..)".into());
                };
                let machine = match a.get("machine") {
                    Some(V::Str(m)) => Some(machine::builtin(m).map_err(|e| format!("{e:?}"))?),
                    None => None,
                    Some(v) => return Err(format!("`machine:` is a name, not {v:?}")),
                };
                let place = match (a.get("at"), a.get("offsets")) {
                    (Some(V::Num(z0)), Some(V::Tuple(offs))) => {
                        let mut tools = Vec::new();
                        for o in offs {
                            match o {
                                V::Tuple(t) if t.len() == 3 => match (&t[0], &t[1], &t[2]) {
                                    (V::Num(n), V::Num(x), V::Num(z)) => tools.push((*n as u32, [*x, *z])),
                                    _ => return Err("an offset is (station, x, z)".into()),
                                },
                                _ => return Err("an offset is (station, x, z)".into()),
                            }
                        }
                        Some(Place { z0: *z0, tools })
                    }
                    (None, None) => None,
                    _ => {
                        return Err(
                            "`at:` (the machine Z of the part's Z0) and `offsets:` go together".into(),
                        );
                    }
                };
                // a second operation: the part turned end for end, the stock what the first left
                // of it once parted off (its exact stock grown by 1 µm, from the blade's far side
                // on), the jaws on a diameter turned there
                let second =
                    match a.get("from") {
                        None => None,
                        Some(V::Setup(k)) => Some(self.second_op(*k, *pi, &chuck)?),
                        Some(_) => return Err(
                            "from: SETUP (the lathe setup this one continues, the part turned end for end)"
                                .into(),
                        ),
                    };
                let (part, bar_r, bar_front, start, grip_r) = match second {
                    Some((part, start, grip_r)) => {
                        let bb = bbox_of(&start);
                        let bar_r = match a.get("bar") {
                            Some(_) => 0.5 * num(a, "bar", None)?,
                            None => bb[2],
                        };
                        (part, bar_r, bb[3], Some(start), Some(grip_r))
                    }
                    None => (
                        self.parts[*pi].clone(),
                        0.5 * num(a, "bar", None)?,
                        num(a, "front", None)?,
                        None,
                        None,
                    ),
                };
                let s = Setup {
                    part,
                    bar_r,
                    bar_front,
                    chuck,
                    fixture_clearance: limit(a, "clearance", 1.0, 1000.0)?,
                    holder_clearance: limit(a, "holder_clearance", 0.25, 1000.0)?,
                    rapid_clearance: limit(a, "rapid_clearance", 0.2, 1000.0)?,
                    tol: limit(a, "tol", 0.002, 0.5)?,
                    machine,
                    place,
                    fixtures: Vec::new(),
                    start,
                    grip_r,
                };
                s.check().map_err(|forge_turn::ops::SetupError::Bad(m)| m)?;
                self.setup_part.push(*pi);
                self.setups.push((name.to_string(), s));
                Ok(V::Setup(self.setups.len() - 1))
            }
            "turn_face" => {
                let si = self.setup_of(a)?;
                let (t, st) = self.tool_of(a)?;
                let r = ops::face(
                    &self.setups[si].1,
                    &t,
                    st,
                    num(a, "to", None)?,
                    num(a, "step", Some(t.ap))?,
                );
                op(self, "face", r, si)
            }
            "turn_rough" => {
                let si = self.setup_of(a)?;
                let (t, st) = self.tool_of(a)?;
                let s = &self.setups[si].1;
                let (leave, step, to) = (
                    num(a, "leave", Some(0.3))?,
                    num(a, "step", Some(t.ap))?,
                    num(a, "to", None)?,
                );
                // a left-hand tool roughs up, from `from:` to `to:`
                let r = if t.left {
                    ops::rough_up(s, &t, st, leave, step, num(a, "from", None)?, to)
                } else {
                    ops::rough(s, &t, st, leave, step, to, num(a, "top", Some(s.part.bbox[3]))?)
                };
                op(self, "rough", r, si)
            }
            "bore_rough" => {
                let si = self.setup_of(a)?;
                let (t, st) = self.tool_of(a)?;
                let s = &self.setups[si].1;
                let top = num(a, "top", Some(s.part.bbox[3]))?;
                let r = ops::bore_rough(
                    s,
                    &t,
                    st,
                    num(a, "leave", Some(0.3))?,
                    num(a, "step", Some(t.ap))?,
                    num(a, "to", None)?,
                    top,
                    0.5 * num(a, "from", None)?,
                );
                op(self, "bore rough", r, si)
            }
            "turn_finish" => {
                let si = self.setup_of(a)?;
                let (t, st) = self.tool_of(a)?;
                let (s, leave, to) = (
                    &self.setups[si].1,
                    num(a, "leave", Some(0.0))?,
                    num(a, "to", None)?,
                );
                // a left-hand tool finishes up the profile, from `from:` to `to:`
                let r = if t.left {
                    ops::finish_up(s, &t, st, leave, num(a, "from", None)?, to)
                } else {
                    ops::finish_skip(s, &t, st, leave, to, &ranges(a, "skip")?)
                };
                op(self, "finish", r, si)
            }
            "turn_groove" => {
                let si = self.setup_of(a)?;
                let (t, st) = self.tool_of(a)?;
                let (s, z0, z1, rho) = (
                    &self.setups[si].1,
                    num(a, "from", None)?,
                    num(a, "to", None)?,
                    num(a, "r", None)?,
                );
                let r = if t.kind == insert::Kind::IdGroove {
                    ops::id_groove(s, &t, st, z0, z1, rho, 0.5 * num(a, "bore", None)?)
                } else {
                    ops::groove(s, &t, st, z0, z1, rho)
                };
                op(self, "groove", r, si)
            }
            "turn_thread" => {
                let si = self.setup_of(a)?;
                let (t, st) = self.tool_of(a)?;
                let thread = if t.kind == insert::Kind::IdThread {
                    ops::id_thread
                } else {
                    ops::thread
                };
                let r = thread(
                    &self.setups[si].1,
                    &t,
                    st,
                    num(a, "d", None)?,
                    num(a, "pitch", None)?,
                    num(a, "from", None)?,
                    num(a, "to", None)?,
                    num(a, "passes", Some(8.0))? as usize,
                );
                op(self, "thread", r, si)
            }
            "part_off" => {
                let si = self.setup_of(a)?;
                let (t, st) = self.tool_of(a)?;
                let r = ops::part_off(&self.setups[si].1, &t, st, num(a, "at", None)?);
                op(self, "part-off", r, si)
            }
            "live_tool" => {
                // a drill or end mill from the tooling library, driven in the turret: station t,
                // reach (its stickout from the turret, default its flutes + 5)
                let id = text(a, "#0", None)?;
                let t = self
                    .lib
                    .tools
                    .iter()
                    .find(|x| x.id == id)
                    .ok_or_else(|| format!("no tool `{id}` in the tooling library"))?
                    .clone();
                let st = num(a, "t", None)?;
                if !(st >= 1.0 && st.fract() == 0.0) {
                    return Err(format!("t: a turret station from 1, not {st}"));
                }
                let reach = num(a, "reach", Some(t.lcf + 5.0))?;
                if !(reach.is_finite() && reach >= t.lcf) {
                    return Err(format!(
                        "reach: {reach} is less than `{id}`'s flutes ({} mm): the tool sticks out at least that far",
                        t.lcf
                    ));
                }
                t.shape(reach, None).map_err(|e| format!("`{id}`: {e:?}"))?;
                self.live_tools.push((t, st as u32, reach));
                Ok(V::LiveTool(self.live_tools.len() - 1))
            }
            "cross_hole" | "face_hole" | "cross_flat" => {
                let si = self.setup_of(a)?;
                let ti = match named(a, "tool")? {
                    V::LiveTool(i) => *i,
                    v => return Err(format!("`tool:` is a live_tool, not {v:?}")),
                };
                if self.setups[si].1.start.is_some() {
                    return Err(format!(
                        "{f}: live ops on a second operation (`from:`) come later: make them in the first"
                    ));
                }
                for k in [
                    "rpm", "feed", "c", "to", "peck", "z", "r", "x", "from", "step", "over",
                ] {
                    if let Some(V::Num(x)) = a.get(k)
                        && !x.is_finite()
                    {
                        return Err(format!(
                            "BadValue: `{k}: {x}` is not a finite number. SetArg {k}: a number"
                        ));
                    }
                }
                let (t, st, reach) = self.live_tools[ti].clone();
                let rpm = num(a, "rpm", None).map_err(|_| {
                    format!(
                        "{f}: `rpm:`, the live tool's speed (rpm), is the op's: SetArg rpm: a whole number"
                    )
                })?;
                if !(rpm >= 1.0 && rpm.fract() == 0.0) {
                    return Err(format!("`rpm:` is a whole number of rpm, not {rpm}"));
                }
                let feed = num(a, "feed", None).map_err(|_| {
                    format!(
                        "{f}: `feed:`, the live tool's feed in mm/min, is the op's: SetArg feed: a number"
                    )
                })?;
                if !feed.is_finite() || feed <= 0.0 {
                    return Err(format!("`feed:` is mm/min above 0, not {feed}"));
                }
                let lt = forge_turn::live::LiveTool {
                    id: t.id.clone(),
                    d: t.dc,
                    len: reach,
                    rpm,
                    f: feed,
                };
                let c = num(a, "c", Some(0.0))?;
                let s = &self.setups[si].1;
                let r = match f {
                    "cross_hole" => {
                        if t.kind != forge_tooling::Kind::Drill {
                            return Err(format!("cross_hole: `{}` is not a drill", t.id));
                        }
                        forge_turn::live::hole(
                            s,
                            &lt,
                            st,
                            forge_turn::live::LiveKind::Radial,
                            num(a, "z", None)?,
                            c,
                            num(a, "to", None)?,
                            num(a, "peck", Some(0.0))?,
                        )
                    }
                    "face_hole" => {
                        if t.kind != forge_tooling::Kind::Drill {
                            return Err(format!("face_hole: `{}` is not a drill", t.id));
                        }
                        forge_turn::live::hole(
                            s,
                            &lt,
                            st,
                            forge_turn::live::LiveKind::Axial,
                            num(a, "r", None)?,
                            c,
                            num(a, "to", None)?,
                            num(a, "peck", Some(0.0))?,
                        )
                    }
                    _ => {
                        if t.kind == forge_tooling::Kind::Drill {
                            return Err(format!(
                                "cross_flat: `{}` is a drill: a flat needs an end mill",
                                t.id
                            ));
                        }
                        forge_turn::live::flat_op(
                            s,
                            &lt,
                            st,
                            c,
                            num(a, "x", None)?,
                            num(a, "from", None)?,
                            num(a, "to", None)?,
                            num(a, "step", Some(0.5 * t.dc))?,
                            num(a, "over", Some(0.5 * t.dc))?,
                        )
                    }
                };
                // the op's own rpm is the live tool's (not the turning spindle's G97)
                let kind = f.replace('_', "-");
                self.pending_cut = Some(Cutting {
                    vc: std::f64::consts::PI * t.dc * rpm / 1000.0,
                    f: feed / rpm,
                    ap: 0.0,
                    source: "the op's rpm: and feed:".into(),
                });
                op(self, &kind, r, si)
            }
            "turn_drill" => {
                let si = self.setup_of(a)?;
                let (t, st) = self.tool_of(a)?;
                let r = ops::drill(
                    &self.setups[si].1,
                    &t,
                    st,
                    num(a, "to", None)?,
                    num(a, "peck", Some(0.0))?,
                );
                op(self, "drill", r, si)
            }
            "lathe_program" => {
                let si = self.setup_of(a)?;
                let post_name = text(a, "post", None)?;
                let number = num(a, "number", Some(1.0))? as u32;
                let inch = match text(a, "units", Some("mm"))?.as_str() {
                    "mm" => false,
                    "inch" => true,
                    _ => return Err("units: \"mm\" or \"inch\"".into()),
                };
                // the turret's index point between ops: `index: (X diameter, Z)` of the
                // programmed point, by default 2 mm outside the bar and before its front by 2 mm or
                // by the tools' reach behind their tips (post::default_index)
                let s = &self.setups[si].1;
                let index = match a.get("index") {
                    None => {
                        let tools: Vec<&forge_turn::insert::TurnTool> = self
                            .paths
                            .iter()
                            .filter(|p| p.1 == si)
                            .map(|p| &p.2.tool)
                            .collect();
                        post::default_index(s, &tools)
                    }
                    Some(V::Tuple(t)) => match t.as_slice() {
                        [V::Num(x), V::Num(z)] if x.is_finite() && z.is_finite() && *x >= 0.0 => {
                            [0.5 * x, *z]
                        }
                        _ => {
                            return Err(
                                "index: (X, Z), the tool-change point: X a diameter of at least 0".into()
                            );
                        }
                    },
                    Some(_) => {
                        return Err("index: (X, Z), the tool-change point: X a diameter of at least 0".into());
                    }
                };
                self.program(name, si, &post_name, number, inch, index);
                Ok(V::Num(0.0))
            }
            x => Err(format!("`{x}` is not a turning built-in")),
        }
    }

    /// Posts the setup's ops, reads the text back, certifies the path it means.
    /// In inches (`units: "inch"`): lengths and the lead in inches, feeds in inch/rev, the
    /// surface speed in ft/min, read back to mm exactly before it is certified.
    fn program(&mut self, name: &str, si: usize, post_name: &str, number: u32, inch: bool, index: [f64; 2]) {
        let mut out = ProgramOut {
            name: name.into(),
            post: post_name.into(),
            number,
            text: None,
            error: None,
        };
        let idx: Vec<usize> = (0..self.paths.len()).filter(|&i| self.paths[i].1 == si).collect();
        let job: Vec<OpPath> = idx.iter().map(|&i| self.paths[i].2.clone()).collect();
        let s = &self.setups[si].1;
        let r = post::Dialect::get(post_name)
            .and_then(|d| if inch { d.inch() } else { Ok(d) })
            .map_err(|e| format!("{e:?}"))
            .and_then(|d| {
                if let Some(m) = &s.machine
                    && m.control != post_name
                {
                    self.warnings.push(format!(
                        "the machine `{}` speaks `{}`, the program is posted as `{post_name}`",
                        m.name, m.control
                    ));
                }
                // an inch step coarser than the tolerance: a coordinate exact in mm may post up
                // to half a step past it, which the certifier then refuses (rightly); say why
                let (un, ud) = d.mm_per_unit(d.decimals);
                let step = un / ud;
                if d.inch && step > s.tol {
                    self.warnings.push(format!(
                        "in inches `{post_name}` writes {} decimals, a step of {step} mm, coarser than the setup's tol: {} mm: a finish may post past the tolerance and be refused (tol: {} or more, or units: \"mm\")",
                        d.decimals, s.tol, (2.0 * step * 1000.0).ceil() / 1000.0
                    ));
                }
                let q = post::quantize_indexed(&job, number, name, &d, Some(index))
                    .map_err(|e| format!("{e:?}"))?;
                let (text, motions) = post::round_trip(&q, &d)?;
                let posted = post::posted_moves(&motions, &job, &d);
                // the first tool from the home to the index point, the last back: through the
                // region beyond the index point, which must be clear; and the home (the travel's
                // far end on both axes, when the setup is placed) beyond the index point
                for op in [job.first(), job.last()].into_iter().flatten() {
                    post::home_clear(s, &op.tool, index)
                        .map_err(|e| format!("IndexNotClear: {e}. SetArg index: (X, Z) farther out and in front"))?;
                    if let (Some(m), Some(pl)) = (&s.machine, &s.place)
                        && let (Some(x), Some(z)) = (m.x, m.z)
                        && let Some((_, off)) = pl.tools.iter().find(|(t, _)| *t == op.t)
                        && (index[0] + off[0] > x[1] || index[1] + pl.z0 + off[1] > z[1])
                    {
                        return Err(format!(
                            "IndexNotClear: the index point (X{} Z{}) is beyond the machine's home for T{} (travel X {:?} Z {:?}): the tool would not come to it from home along one axis at a time out of the work. SetArg index: within the travel",
                            2.0 * index[0],
                            index[1],
                            op.t,
                            x,
                            z
                        ));
                    }
                }
                let rep = certify_memo(s, &job, &posted, self.exact)?;
                let live = post::posted_live(&motions, job.len(), &d);
                Ok((text, rep, live))
            });
        match r {
            Ok((text, mut rep, live)) => {
                // the live ops' own moves, as the text means them: milling on the part turned to C
                for (k, lp) in live.iter().enumerate() {
                    let Some(lp) = lp else { continue };
                    match self.certify_live(si, &job[k], lp) {
                        Ok(refs) => rep.refusals.extend(refs.into_iter().map(|mut r| {
                            r.op = k;
                            r
                        })),
                        Err(e) => rep.refusals.push(ops::Refusal {
                            op: k,
                            step: 0,
                            body: "live tool".into(),
                            rule: "live".into(),
                            verdict: e,
                            at: [f64::NAN, f64::NAN],
                        }),
                    }
                }
                for (k, &i) in idx.iter().enumerate() {
                    let refs: Vec<_> = rep.refusals.iter().filter(|x| x.op == k).collect();
                    let o = &mut self.ops[i];
                    if refs.is_empty() {
                        o.status = "built".into();
                    } else {
                        o.status = "refused".into();
                        let r = refs[0];
                        o.refusal = Some(format!(
                            "{} ({}) at step {}, near ({:.4}, {:.4}): {} (and {} more)",
                            r.rule,
                            r.body,
                            r.step,
                            r.at[0],
                            r.at[1],
                            r.verdict,
                            refs.len() - 1
                        ));
                    }
                }
                if rep.ok() {
                    out.text = Some(text);
                } else {
                    out.error = Some(format!("{} refusals: no program is written", rep.refusals.len()));
                    self.ok = false;
                }
                self.report = Some(rep);
            }
            Err(e) => {
                out.error = Some(e.clone());
                self.errors.push(e);
                self.ok = false;
            }
        }
        self.programs.push(out);
    }

    /// A live op's own moves certified as a milling op (forge_cam::ops::certify_fixtured) in the
    /// frame whose +z is the tool's axis away from the work (forge_turn::live::frame): the part
    /// (the finished one) turned to C by the machine's C sign, its faces' mu grown by the turn's
    /// rounding (forge_cam::pose::grow); the stock as the box of the bar's cylinder (more than is
    /// there: rapids kept clear of it are clear of the real stock). The chuck and the other
    /// workholding by the turning check of the tool's section (below). The live tool's holder is
    /// not modelled: the tool is checked out to its reach.
    fn certify_live(
        &self,
        si: usize,
        op: &OpPath,
        posted: &([f64; 3], Vec<forge_turn::live::LStep>),
    ) -> Result<Vec<ops::Refusal>, String> {
        let lv = op.live.as_ref().ok_or("not a live op")?;
        use forge_cam::pose::{self, Turn};
        use forge_turn::live::{LStep, frame};
        let s = &self.setups[si].1;
        let pi = self.setup_part[si];
        let sign = s
            .machine
            .as_ref()
            .and_then(|m| m.c)
            .map(|c| c.0)
            .ok_or("a live op needs a machine with C")?;
        let q = frame(lv.kind);
        let turn = Turn::of(&q).after(&Turn::about_z(sign * lv.c));
        let col = |j: usize| forge_math::Vec3::new(turn.m[0][j], turn.m[1][j], turn.m[2][j]);
        let fr = forge_math::Frame::from_axes(forge_math::Point3::ORIGIN, col(0), col(1), col(2))
            .ok_or("the turn to C is not a rotation")?;
        let moved = forge_asm::check::rigid_copy(&self.bodies[pi], &fr);
        // faces the checker cannot take as they are (a curved face trimmed by another curved
        // face: a hole across the round) are taken whole: sound, and stricter
        let (mut part, whole) = match forge_cam::lower::lower(&moved) {
            Ok(f) => (f, false),
            Err(e) => forge_cam::lower3d::lower_surfacing(&moved)
                .map(|x| (x.0, !x.1.is_empty()))
                .map_err(|_| format!("the part turned to C {} cannot be checked yet: {e:?}", lv.c))?,
        };
        pose::grow(&mut part, &turn);
        // boxes in the machine's frame (x, y, z) taken into the check's, exactly (a permutation)
        let boxed = |lo: [f64; 3], hi: [f64; 3]| {
            let (a, b) = pose::map_box(&q, lo, hi);
            forge_cam::ops::Stock { min: a, max: b }.faces()
        };
        let rb = s.bar_r.max(s.grip_r.unwrap_or(0.0));
        let c = &s.chuck;
        let zb = c.z_face - c.grip - c.body_len;
        let stock = boxed([-rb, -rb, zb], [rb, rb, s.bar_front]);
        let tool = {
            let lt = self
                .live_tools
                .iter()
                .find(|(t, st, r)| t.id == op.tool.id && *st == op.t && *r == lv.len)
                .ok_or("the live tool")?;
            let shape = lt.0.shape(lt.2, None).map_err(|e| format!("{e:?}"))?;
            forge_cam::ops::ToolUse {
                t: lt.1,
                tool: lt.0.clone(),
                holder: None,
                stickout: lt.2,
                shape,
                probe: false,
            }
        };
        let to = |p: [f64; 3]| pose::apply(&q, p);
        let path = forge_cam::ops::OpPath {
            tool: 0,
            start: to(posted.0),
            moves: posted
                .1
                .iter()
                .map(|m| match *m {
                    LStep::Rapid(p) => forge_cam::ops::PMove::Rapid { to: to(p) },
                    LStep::Feed(p) => forge_cam::ops::PMove::Line {
                        to: to(p),
                        f: lv.f,
                        phase: forge_cam::ops::Phase::Cut,
                    },
                })
                .collect(),
            rpm: lv.rpm,
            coolant: forge_post::Coolant::Off,
        };
        let clearance = s.holder_clearance.max(s.rapid_clearance);
        let sum = forge_cam::ops::certify(&path, &tool, &part, &stock, s.tol, clearance);
        let mut out = Vec::new();
        // the chuck and the other workholding, as they turn: the tool's section at Y0 along each
        // move's (x, z), held to the fixture clearance (forge_turn::check). A point of the tool off
        // Y0 is farther from the spindle axis than its section's, and each holder is a union of
        // discs about the axis, so its distance is no less
        let mut holders = vec![(
            "chuck".to_string(),
            forge_turn::check::Obstacle::of("chuck", &s.chuck_region(), 0.0).map_err(|e| format!("{e:?}"))?,
        )];
        for (n, r) in &s.fixtures {
            holders.push((
                n.clone(),
                forge_turn::check::Obstacle::of(n, r, 0.0).map_err(|e| format!("{e:?}"))?,
            ));
        }
        // G5 for the live moves: Y against its travel; X and Z through the station's offsets when
        // the setup is placed (joint = tip + offset; X a radius), as the turning moves are
        let travel = |i: usize, p: [f64; 3]| -> Option<String> {
            let m = s.machine.as_ref()?;
            if let Some(Some([lo, hi])) = m.y
                && !(p[1] >= lo && p[1] <= hi)
            {
                return Some(format!(
                    "Y {} mm is outside the travel, {} to {} mm (move {i})",
                    mmw(p[1]),
                    mmw(lo),
                    mmw(hi)
                ));
            }
            let pl = s.place.as_ref()?;
            let (_, off) = pl.tools.iter().find(|(t, _)| *t == op.t)?;
            if let Some([lo, hi]) = m.x {
                let x = p[0] + off[0];
                if !(x >= lo && x <= hi) {
                    return Some(format!(
                        "X (radius) {} mm is outside the travel, {} to {} mm (move {i})",
                        mmw(x),
                        mmw(lo),
                        mmw(hi)
                    ));
                }
            }
            if let Some([lo, hi]) = m.z {
                let z = p[2] + pl.z0 + off[1];
                if !(z >= lo && z <= hi) {
                    return Some(format!(
                        "Z {} mm is outside the travel, {} to {} mm (move {i})",
                        mmw(z),
                        mmw(lo),
                        mmw(hi)
                    ));
                }
            }
            None
        };
        let mut at = [posted.0[0], posted.0[2]];
        for (i, m) in posted.1.iter().enumerate() {
            let (LStep::Rapid(p) | LStep::Feed(p)) = *m;
            if let Some(why) = travel(i, p) {
                out.push(ops::Refusal {
                    op: 0,
                    step: i,
                    body: "live tool".into(),
                    rule: "travel (live)".into(),
                    verdict: why,
                    at: [p[0], p[2]],
                });
            }
            let mv = forge_turn::check::Move::Line {
                a: at,
                b: [p[0], p[2]],
            };
            at = [p[0], p[2]];
            for (n, obs) in holders.iter_mut() {
                for b in &op.tool.bodies {
                    let v = forge_turn::check::clearance(b, &mv, obs, s.fixture_clearance);
                    if !matches!(v, forge_turn::check::Verdict::Clear { .. }) {
                        out.push(ops::Refusal {
                            op: 0,
                            step: i,
                            body: b.name.clone(),
                            rule: format!("{n} (live)"),
                            verdict: format!("{v:?}"),
                            at,
                        });
                    }
                }
            }
        }
        if sum.clear {
            return Ok(out);
        }
        let back = pose::inverse(&q);
        out.extend(sum
            .checks
            .iter()
            .map(|c| {
                let m = pose::apply(&back, c.at);
                ops::Refusal {
                    op: 0,
                    step: c.move_index,
                    body: c.tool_part.to_string(),
                    rule: format!("{} (live)", c.rule),
                    verdict: if whole && c.rule == "gouge" {
                        format!(
                            "{} {}: a face of the part is taken whole here (a round trimmed by a hole across it, which the checker cannot take yet), so this may be its extra: refused, never wrong. Drill from a flat, or wait for trimmed curved faces (gaps-plan 1c)",
                            c.verdict, c.other
                        )
                    } else {
                        format!("{} {}", c.verdict, c.other)
                    },
                    at: [m[0], m[2]],
                }
            }));
        Ok(out)
    }

    /// "full", "except G5" (no machine, or a machine but no placement: the spans only), or
    /// "refused".
    pub fn certification(&self) -> &str {
        if !self.ok {
            return "refused";
        }
        match &self.report {
            Some(r) if r.g5 == "full" => "full",
            Some(_) => "except G5",
            None => "refused",
        }
    }

    /// The program's text, when every op is certified.
    /// `lathe_tool(holder: H, insert: I, t: N)`: a holder or boring bar and an insert from the
    /// tooling library (records by id: the built-in makers' records and the user's and the
    /// project's, `run_with_library`), assembled by their ISO codes as the built-in tools are.
    fn tool_of_records(&self, a: &BTreeMap<String, V>) -> Result<TurnTool, String> {
        let hid = text(a, "holder", None)?;
        let iid = text(a, "insert", None)?;
        let h = self
            .lib
            .turn_holders
            .iter()
            .find(|h| h.id == hid)
            .ok_or_else(|| format!("no turning holder or bar `{hid}` in the tooling library"))?;
        let i = self
            .lib
            .inserts
            .iter()
            .find(|i| i.id == iid)
            .ok_or_else(|| format!("no insert `{iid}` in the tooling library"))?;
        let id = format!("{hid} + {iid}");
        let t = match h.kind {
            forge_tooling::turning::HolderKind::Holder => insert::turning_tool(&id, &i.code, &h.code, None),
            forge_tooling::turning::HolderKind::Bar => insert::boring_tool(&id, &i.code, &h.code, None),
        };
        t.map_err(|e| e.to_string())
    }

    /// `lathe_tool(blade: B, insert: I, block: K?, t: N)`: a parting blade and a grooving insert from the
    /// tooling library: the insert's width, corner, length and side clearance (2° when not
    /// stated), the blade's thickness, reach, height and largest bar. Its reach makes it a part-off
    /// blade when it reaches 20 or more, else a grooving one.
    fn blade_of_records(&self, a: &BTreeMap<String, V>) -> Result<TurnTool, String> {
        let bid = text(a, "blade", None)?;
        let iid = text(a, "insert", None)?;
        let b = self
            .lib
            .blades
            .iter()
            .find(|b| b.id == bid)
            .ok_or_else(|| format!("no blade `{bid}` in the tooling library"))?;
        let i = self
            .lib
            .groove_inserts
            .iter()
            .find(|i| i.id == iid)
            .ok_or_else(|| format!("no grooving insert `{iid}` in the tooling library"))?;
        let kind = if b.cdx >= 20.0 {
            insert::Kind::Part
        } else {
            insert::Kind::Groove
        };
        // the tool block, `block:` (its record), else generic
        let block = match a.get("block") {
            None => None,
            Some(_) => {
                let kid = text(a, "block", None)?;
                let k = self
                    .lib
                    .tool_blocks
                    .iter()
                    .find(|k| k.id == kid)
                    .ok_or_else(|| format!("no tool block `{kid}` in the tooling library"))?;
                Some([k.h, k.b, k.l1])
            }
        };
        insert::blade_tool(
            &format!("{bid} + {iid}"),
            kind,
            i.width,
            i.re,
            i.head.unwrap_or(6.0),
            i.clearance.unwrap_or(2.0),
            b.t_blade,
            b.cdx,
            b.h,
            b.max_bar,
            block,
        )
        .map_err(|e| e.to_string())
    }

    /// `lathe_tool(drill: D, t: N)`: a drill from the tooling library on the centre line: its
    /// diameter, point angle (180: flat-bottomed, an indexable drill), usable depth and shank.
    fn drill_of_records(&self, a: &BTreeMap<String, V>) -> Result<TurnTool, String> {
        let did = text(a, "drill", None)?;
        let d = self
            .lib
            .tools
            .iter()
            .find(|d| d.id == did)
            .ok_or_else(|| format!("no drill `{did}` in the tooling library"))?;
        if d.kind != forge_tooling::Kind::Drill {
            return Err(format!("`{did}` is not a drill"));
        }
        insert::drill_tool_len(
            &did,
            d.dc,
            d.angle,
            d.lcf,
            d.dcon.max(d.dc),
            (d.oal - d.lcf).max(1.0),
        )
        .map_err(|e| e.to_string())
    }

    /// The parts, each as its exact half-profile in (ρ, z) (read-only: for a view).
    pub fn parts(&self) -> &[forge_turn::profile::HalfProfile] {
        &self.parts
    }

    /// The setups by name: the part, the bar (`bar_r`, `bar_front`; `Setup::bar()` its region),
    /// the chuck (`Setup::chuck_region()` its envelope as it turns), the fixtures, Z0 the part's
    /// own z = 0, the machine and its placement.
    pub fn setups(&self) -> &[(String, Setup)] {
        &self.setups
    }

    /// The ops' paths as generated, in document order: (op name, index into `setups`, path). A
    /// path's points are the tool's reference point (the nose centre); `path.tool.tip` added
    /// gives the imaginary tip the program states. `forge_turn::ops::steps_to_moves` gives its
    /// moves.
    pub fn paths(&self) -> &[(String, usize, OpPath)] {
        &self.paths
    }

    pub fn program_text(&self) -> Option<&str> {
        self.programs.iter().find_map(|p| p.text.as_deref())
    }

    /// The reply, `forgecad.cam/1`.
    pub fn json(&self) -> Json {
        let ops = self
            .ops
            .iter()
            .map(|o| {
                Json::obj(vec![
                    ("name", Json::Str(o.name.clone())),
                    ("kind", Json::Str(o.kind.clone())),
                    ("status", Json::Str(o.status.clone())),
                    ("moves", Json::Num(o.moves as f64)),
                    ("refusal", o.refusal.clone().map(Json::Str).unwrap_or(Json::Null)),
                    (
                        "cutting",
                        o.cutting.as_ref().map_or(Json::Null, |c| {
                            Json::obj(vec![
                                ("vc", Json::Num(c.vc)),
                                ("f", Json::Num(c.f)),
                                ("ap", Json::Num(c.ap)),
                                ("source", Json::Str(c.source.clone())),
                            ])
                        }),
                    ),
                ])
            })
            .collect();
        let programs = self
            .programs
            .iter()
            .map(|p| {
                Json::obj(vec![
                    ("name", Json::Str(p.name.clone())),
                    ("post", Json::Str(p.post.clone())),
                    ("number", Json::Num(p.number as f64)),
                    (
                        "lines",
                        Json::Num(p.text.as_ref().map_or(0, |t| t.lines().count()) as f64),
                    ),
                    ("round_trip", Json::Bool(p.text.is_some())),
                    ("error", p.error.clone().map(Json::Str).unwrap_or(Json::Null)),
                ])
            })
            .collect();
        let (checks, leftover) = match &self.report {
            Some(r) => (
                r.checks,
                r.leftover
                    .iter()
                    .zip(&r.leftover_reasons)
                    .map(|(g, why)| {
                        let mut b = [f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY];
                        for l in &g.loops {
                            for sg in &l.segs {
                                for p in [sg.start(), sg.end()] {
                                    b = [b[0].min(p.x), b[1].min(p.y), b[2].max(p.x), b[3].max(p.y)];
                                }
                            }
                        }
                        Json::obj(vec![
                            ("reason", Json::Str(why.clone())),
                            ("rho", Json::Arr(vec![Json::Num(b[0]), Json::Num(b[2])])),
                            ("z", Json::Arr(vec![Json::Num(b[1]), Json::Num(b[3])])),
                        ])
                    })
                    .collect(),
            ),
            None => (0, vec![]),
        };
        Json::obj(vec![
            ("ok", self.ok.into()),
            ("schema", Json::Str("forgecad.cam/1".into())),
            ("process", Json::Str("turning".into())),
            ("certification", Json::Str(self.certification().into())),
            ("errors", Json::Arr(self.errors.iter().map(|e| Json::Str(e.clone())).collect())),
            ("warnings", Json::Arr(self.warnings.iter().map(|e| Json::Str(e.clone())).collect())),
            ("ops", Json::Arr(ops)),
            ("programs", Json::Arr(programs)),
            ("checks", Json::Num(checks as f64)),
            (
                "stock_model",
                Json::Str(self.report.as_ref().map_or(String::new(), |r| r.stock_model.clone())),
            ),
            (
                "leftover",
                Json::obj(vec![
                    ("computed", self.report.as_ref().is_some_and(|r| r.leftover_done).into()),
                    ("rule", Json::Str("G4: final stock ⊆ (part ⊕ B_tol) ∪ these regions ∪ the declared removals, in (ρ, z); computed by `cam F check`".into())),
                    ("regions", Json::Arr(leftover)),
                ]),
            ),
        ])
    }
}

/// Runs a turning document (its file's directory finds the part): the normal path.
/// The programs' certifications made by earlier runs in this process (forge-memo).
static CERTIFIED: forge_memo::Memo<Result<ops::Report, String>> = forge_memo::Memo::new();

/// `ops::certify` (exact) or `ops::certify_fast`, taken from an earlier run when every argument is
/// the same (each number the same number: the full Debug text, memo.rs): the certification is a
/// function of the setup, the ops' paths and the posted moves alone (no clock, file or other
/// state; an env switch only prints). A rerun, or an edit that leaves a program's paths as they
/// were, no longer certifies it again: nine tenths of a lathe document's run.
fn certify_memo(
    s: &ops::Setup,
    job: &[ops::OpPath],
    posted: &[Vec<ops::PMove>],
    exact: bool,
) -> Result<ops::Report, String> {
    let key = format!("turn-certify/1 {:?}", (s, job, posted, exact));
    CERTIFIED.get_or(key, || {
        if exact {
            ops::certify(s, job, Some(posted))
        } else {
            ops::certify_fast(s, job, Some(posted))
        }
    })
}

pub fn run(src: &str, dir: &Path) -> TurnCam {
    run_with(src, dir, false, forge_tooling::Library::builtin_shared())
}

/// `run` with the exact in-process stock and the G4 leftover (`forgecad cam F check`).
pub fn run_checked(src: &str, dir: &Path) -> TurnCam {
    run_with(src, dir, true, forge_tooling::Library::builtin_shared())
}

/// `run` (or, `exact`, `run_checked`) on a given tooling library: the one the user's levels make
/// (forge-tooling-builder's `library(project, user_cam)`: the project's records over the user's
/// over the built-in), so inserts and turning holders made in the builder reach
/// `lathe_tool(holder:, insert:)`.
pub fn run_with_library(src: &str, dir: &Path, exact: bool, lib: forge_tooling::Library) -> TurnCam {
    run_with(src, dir, exact, std::sync::Arc::new(lib))
}

fn run_with(src: &str, dir: &Path, exact: bool, lib: std::sync::Arc<forge_tooling::Library>) -> TurnCam {
    let mut cam = TurnCam {
        lib,
        exact,
        ok: true,
        errors: vec![],
        warnings: vec![],
        ops: vec![],
        programs: vec![],
        report: None,
        parts: vec![],
        tools: vec![],
        setups: vec![],
        paths: vec![],
        stocks: vec![],
        setup_part: vec![],
        tool_insert: vec![],
        pending_cut: None,
        finished: vec![],
        bodies: vec![],
        live_tools: vec![],
    };
    let prog = match syntax::parse(src) {
        Ok(p) => p,
        Err(e) => {
            cam.ok = false;
            cam.errors.push(format!("{e:?}"));
            return cam;
        }
    };
    if !is_turning(src) {
        cam.ok = false;
        cam.errors
            .push("not a turning document: `machining` first, and a lathe_setup(..)".into());
        return cam;
    }
    let mut env: BTreeMap<String, V> = BTreeMap::new();
    for st in prog.iter().skip(1) {
        let r: Result<(), String> = (|| {
            match &st.kind {
                StmtKind::Shared { name, value } => {
                    let v = cam.eval(value, &env)?;
                    env.insert(name.clone(), v);
                }
                StmtKind::Assign { name, value } => {
                    let v = match &value.kind {
                        ExprKind::Call(f, args) if matches!(&f.kind, ExprKind::Name(n) if n != "chuck") => {
                            let ExprKind::Name(fname) = &f.kind else {
                                unreachable!()
                            };
                            let a = cam.named_args(args, &env)?;
                            cam.call(name, fname, &a, dir)?
                        }
                        _ => cam.eval(value, &env)?,
                    };
                    env.insert(name.clone(), v);
                }
                // a bare call would be evaluated for nothing and report nothing: every operation
                // is named (the header, the first statement, is skipped above)
                StmtKind::Expr(e) => {
                    return Err(match &e.kind {
                        ExprKind::Call(f, _) => match &f.kind {
                            ExprKind::Name(n) => format!("an operation needs a name: `name = {n}(..)`"),
                            _ => "an operation needs a name: `name = f(..)`".into(),
                        },
                        _ => "a bare expression does nothing here: name it (`name = ..`)".into(),
                    });
                }
                _ => return Err("a statement a turning document does not take".into()),
            }
            Ok(())
        })();
        if let Err(e) = r {
            cam.ok = false;
            // the statement by its line, name and built-in, as a milling document's errors are
            // (the app reads which field a refusal is about from it)
            let who = match &st.kind {
                StmtKind::Assign { name, value } => match &value.kind {
                    ExprKind::Call(f, _) => match &f.kind {
                        ExprKind::Name(fname) => format!(", `{name}` ({fname})"),
                        _ => format!(", `{name}`"),
                    },
                    _ => format!(", `{name}`"),
                },
                _ => String::new(),
            };
            let line = src[..(st.span.lo as usize).min(src.len())]
                .bytes()
                .filter(|b| *b == b'\n')
                .count()
                + 1;
            cam.errors.push(format!("line {line}{who}: {e}"));
        }
    }
    if cam.programs.is_empty() && cam.ok {
        cam.warnings
            .push("no lathe_program(..): nothing is posted or certified".into());
    }
    cam
}

/// A length in mm as a person reads it: to 0.001, no trailing zeros, a true minus sign.
fn mmw(x: f64) -> String {
    let s = format!("{x:.3}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    let s = if s == "-0" { "0" } else { s };
    s.replace('-', "\u{2212}")
}

#[cfg(test)]
mod certify_memo_tests {
    use super::{ops, post};
    /// Every input of a lathe program's certification is in its memo key: an op's arguments, the
    /// chuck, the machine's placing and the part each certify it anew, and that run is the fresh
    /// one (every memo bypassed); the same text, and a comment, take it from the memo.
    #[test]
    fn each_input_class_certifies_anew() {
        let src_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/machined");
        // scratch under the workspace's target (wasm32-wasip1 has no temp_dir or pid)
        let dir =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/turn_certify_memo_test");
        forge_dirs::fs::create_dir_all(&dir).unwrap();
        let part = forge_dirs::fs::read_to_string(src_dir.join("shaft.fg")).unwrap();
        forge_dirs::fs::write(dir.join("shaft.fg"), &part).unwrap();
        let doc = forge_dirs::fs::read_to_string(src_dir.join("shaft_turn.fg")).unwrap();
        let reply = |tc: &super::TurnCam| {
            let mut t = tc.json().to_string();
            for p in &tc.programs {
                t.push_str(&format!("\n{:?}", p.text));
            }
            t
        };
        let run = |d: &str| {
            let before = super::CERTIFIED.computed();
            let tc = super::run(d, &dir);
            assert!(
                tc.programs.iter().any(|p| p.text.is_some()),
                "nothing posted: {}",
                reply(&tc)
            );
            (super::CERTIFIED.computed() - before, reply(&tc))
        };
        let fresh = |d: &str| {
            forge_memo::bypass(true);
            let tc = super::run(d, &dir);
            forge_memo::bypass(false);
            reply(&tc)
        };
        let (n, first) = run(&doc);
        assert_eq!(n, 1);
        assert_eq!(run(&doc), (0, first.clone()), "the same text certified again");
        assert_eq!(first, fresh(&doc), "the memo's run is not the fresh one");
        let c = run(&doc.replace("# shaft.fg on", "# the shaft on"));
        assert_eq!(c, (0, first.clone()), "a comment certified again");
        for (what, d) in [
            ("an op's argument", doc.replace("leave: 0.3", "leave: 0.25")),
            ("the chuck", doc.replace("grip: 30", "grip: 28")),
            ("the machine's placing", doc.replace("at: 100", "at: 110")),
        ] {
            assert_ne!(d, doc, "{what}: no edit");
            let (n, got) = run(&d);
            assert_eq!(n, 1, "{what}: not certified anew");
            assert_eq!(got, fresh(&d), "{what}: not the fresh run");
        }
        // what the moves do not carry: the job's own fields (the leave G1 holds, the tools'
        // bodies) are in the key too. The program's inputs as `program` makes them, its job's
        // leave changed alone: certified anew, and the certification it would make
        let tc = super::run(&doc, &dir);
        let job: Vec<ops::OpPath> = tc
            .paths
            .iter()
            .filter(|p| p.1 == 0)
            .map(|p| p.2.clone())
            .collect();
        let d = post::Dialect::get("fanuc-lathe").unwrap();
        let q = post::quantize(&job, 1, "prog", &d).unwrap();
        let (_, motions) = post::round_trip(&q, &d).unwrap();
        let posted = post::posted_moves(&motions, &job, &d);
        let s = &tc.setups[0].1;
        let mut other = job.clone();
        other[1].leave += 0.05;
        let before = super::CERTIFIED.computed();
        let got = super::certify_memo(s, &other, &posted, false);
        assert_eq!(
            super::CERTIFIED.computed() - before,
            1,
            "a job's leave alone: not certified anew"
        );
        assert_eq!(
            format!("{got:?}"),
            format!("{:?}", ops::certify_fast(s, &other, Some(&posted)))
        );
        // and which certification: the exact one is its own
        let before = super::CERTIFIED.computed();
        let got = super::certify_memo(s, &job, &posted, true);
        assert_eq!(
            super::CERTIFIED.computed() - before,
            1,
            "exact: taken from the fast one"
        );
        assert_eq!(
            format!("{got:?}"),
            format!("{:?}", ops::certify(s, &job, Some(&posted)))
        );
        // and the posted moves: one move's flags changed alone
        let mut moved = posted.clone();
        moved[0][0].1 = !moved[0][0].1;
        let before = super::CERTIFIED.computed();
        let got = super::certify_memo(s, &job, &moved, false);
        assert_eq!(
            super::CERTIFIED.computed() - before,
            1,
            "a posted move alone: not certified anew"
        );
        assert_eq!(
            format!("{got:?}"),
            format!("{:?}", ops::certify_fast(s, &job, Some(&moved)))
        );
        let edited = part.replacen("shared ds = 30", "shared ds = 29", 1);
        assert_ne!(edited, part);
        forge_dirs::fs::write(dir.join("shaft.fg"), &edited).unwrap();
        let (n, got) = run(&doc);
        assert_eq!(n, 1, "part: not certified anew");
        assert_eq!(got, fresh(&doc), "part: not the fresh run");
        let _ = forge_dirs::fs::remove_dir_all(&dir);
    }
}
