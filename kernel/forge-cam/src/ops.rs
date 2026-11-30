//! Operations: pure functions from (setup, tool, parameters) to a toolpath, every move then
//! certified against the part (G1), the shank and holder against the part and the stock (G2), and
//! rapids against both (G3). A path is shipped only when every check is `Clear`; otherwise the
//! op is refused with the check that failed, where, and a fix.
//!
//! Linking is by retract: up to the retract height (above everything the op cuts), across at it,
//! and down at the plunge feed. Rapids run at the clearance height, above the stock.
use crate::leads::{self, Leads};
use crate::movememo::{self, MoveMemo};
use crate::tabs::{self, TabShape, Tabs};
use forge_cam_geom::check::{self, Face, Move, Verdict};
use forge_cam_geom::offset::offset;
use forge_cam_geom::region::{Loop, P2, Region, Seg};
use forge_cam_geom::tool::{Part, Shape};
use forge_math::dmath;
use forge_math::ipow::Powi as _;
use forge_tooling::Tool;

/// The stock: a box in the part's frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stock {
    pub min: [f64; 3],
    pub max: [f64; 3],
}

impl Stock {
    /// The box's six faces, lowered like the part's (planes; prisms all).
    pub fn faces(&self) -> Vec<Face> {
        use forge_cam_geom::check::{Surf, TSeg, Trim};
        use forge_cam_geom::ival::Ival;
        let (a, b) = (self.min, self.max);
        let rect = |w: f64, h: f64| Trim {
            segs: vec![
                TSeg::Line {
                    a: [0.0, 0.0],
                    b: [w, 0.0],
                },
                TSeg::Line {
                    a: [w, 0.0],
                    b: [w, h],
                },
                TSeg::Line {
                    a: [w, h],
                    b: [0.0, h],
                },
                TSeg::Line {
                    a: [0.0, h],
                    b: [0.0, 0.0],
                },
            ],
        };
        let (dx, dy, dz) = (b[0] - a[0], b[1] - a[1], b[2] - a[2]);
        // mu 0 when the faces are the box exactly: each is spanned by two coordinate axes from a
        // corner, out to corner + (max − min); that sum is max exactly when the difference is
        // (its rounding error, by TwoSum, is 0). Then a tool exactly at a fixture's clearance, or
        // touching a modelled plate, can be proven (axisplane.rs). Otherwise 1e-9 covers the ulp
        let exact = |hi: f64, lo: f64| {
            let s = hi - lo;
            let bv = s - hi;
            let av = s - bv;
            (hi - av) + (-lo - bv) == 0.0 && s.is_finite()
        };
        let mu = if (0..3).all(|i| exact(b[i], a[i])) {
            0.0
        } else {
            1e-9
        };
        let mk = |o: [f64; 3], u: [f64; 3], v: [f64; 3], w: f64, h: f64, id: u32| {
            Face::new(
                Surf::Plane { o, u, v },
                Ival::new(0.0, w),
                Ival::new(0.0, h),
                Some(rect(w, h)),
                mu,
                id,
            )
        };
        vec![
            mk([a[0], a[1], a[2]], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0], dx, dy, 1000),
            mk([a[0], a[1], b[2]], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0], dx, dy, 1001),
            mk([a[0], a[1], a[2]], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0], dx, dz, 1002),
            mk([a[0], b[1], a[2]], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0], dx, dz, 1003),
            mk([a[0], a[1], a[2]], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0], dy, dz, 1004),
            mk([b[0], a[1], a[2]], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0], dy, dz, 1005),
        ]
    }
}

/// A tool as the program holds it.
#[derive(Clone, Debug)]
pub struct ToolUse {
    pub t: u32,
    pub tool: Tool,
    pub holder: Option<String>,
    pub stickout: f64,
    pub shape: Shape,
    /// A touch probe, not a cutter: every move of it is non-cutting (its bodies keep the rapid
    /// clearance from part and stock), except its stylus ball (the `Cutter` body) on the contact
    /// window of a `PMove::Probe`. Decided by the tool, never by a move's phase.
    pub probe: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Cut,
    Plunge,
    Link,
    /// A hop (forge_cam::hop): a link up over the material and down, in place of a retract;
    /// checked and fed as a link, posted with a comment so a reader can tell it from a cut.
    Hop,
    Rapid,
    /// A probe move's approach: from its start to its contact window (nothing may touch).
    Probe,
    /// A probe move's contact window: from `entry` before the nominal contact to `over` past it
    /// (only the stylus ball may meet the part or stock).
    Touch,
}

impl Phase {
    pub fn name(self) -> &'static str {
        match self {
            Phase::Cut => "cut",
            Phase::Plunge => "plunge",
            Phase::Link => "link",
            Phase::Hop => "hop",
            Phase::Rapid => "rapid",
            Phase::Probe => "probe",
            Phase::Touch => "touch",
        }
    }
}

/// One move of a path, in the part's frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PMove {
    Rapid {
        to: [f64; 3],
    },
    Line {
        to: [f64; 3],
        f: f64,
        phase: Phase,
    },
    /// In the xy plane about c (xy), clockwise or not.
    Arc {
        to: [f64; 3],
        c: [f64; 2],
        cw: bool,
        f: f64,
    },
    /// A probe (skip) move toward `to`, the stylus ball tip's nominal contact with the surface,
    /// at feed `f`: the machine stops where the probe triggers, so the move is certified as its
    /// whole segment to `over` past `to` along its direction. The ball may meet the part or
    /// stock only within the contact window, from `entry` before `to` to `over` past it.
    /// `back`: after it stops the probe returns along the same line to where the move started
    /// (a back-off that retraces positions the move's own check covers), so the path goes on
    /// from there; without it, from `to`.
    Probe {
        to: [f64; 3],
        f: f64,
        over: f64,
        entry: f64,
        back: bool,
    },
    /// A canned hole cycle at each place.
    Cycle {
        kind: forge_post::CycleKind,
        holes: [f64; 2],
        z: f64,
        r: f64,
        clear: f64,
        q: f64,
        dwell: f64,
        f: f64,
    },
}

#[derive(Clone, Debug)]
pub struct OpPath {
    pub tool: usize,
    pub start: [f64; 3],
    pub moves: Vec<PMove>,
    pub rpm: f64,
    pub coolant: forge_post::Coolant,
}

/// The check's limits as given, refused unless each is a finite length of at least zero (a
/// fixture clearance, the gouge tolerance, the clearance): the first that is not, as the check
/// that refused the path (rule `bad_limit`, its value, the least it may be: 0).
pub fn bad_limits(fclear: f64, tol: f64, clearance: f64) -> Option<CheckOut> {
    let (what, v) = [
        ("fixture clearance", fclear),
        ("tolerance", tol),
        ("clearance", clearance),
    ]
    .into_iter()
    .find(|(_, v)| !(v.is_finite() && *v >= 0.0))?;
    Some(CheckOut {
        rule: "bad_limit",
        verdict: "refused",
        value: v,
        limit: 0.0,
        at: [0.0; 3],
        tool_part: "",
        other: what.into(),
        phase: "",
        move_index: 0,
        path: 0,
    })
}

/// What a check found, for the reply.
#[derive(Clone, Debug, PartialEq)]
pub struct CheckOut {
    pub rule: &'static str,
    pub verdict: &'static str,
    pub value: f64,
    pub limit: f64,
    pub at: [f64; 3],
    pub tool_part: &'static str,
    pub other: String,
    pub phase: &'static str,
    pub move_index: usize,
    /// Which of the op's paths `move_index` counts in (a hole plan posts one path per tool); 0
    /// for a single path. `certify` checks one path and leaves it 0; the caller sets it.
    pub path: usize,
}

#[derive(Clone, Debug, Default)]
pub struct CheckSummary {
    pub checks: Vec<CheckOut>,
    pub pairs: usize,
    pub cells: usize,
    pub clear: bool,
    pub least: f64,
}

/// A level arc (`Move::Arc`) proven clear at `limit` by its chords on the column route, or None:
/// cut evenly in its parameter t into pieces of sagitta s ≤ tol/8 (a piece spans at most 2h of
/// angle, so it lies within r h²/2 of its chord); each chord, per face, cleared by the closed
/// form at limit + s, or by the column grown by s (which holds the body anywhere within s of the
/// chord, so its vertical gap bounds the arc's) at limit on a small budget. The lower bound: s
/// under the chords' least.
fn arc_by_chords(
    col: &forge_cam_geom::drop::Column,
    body: &forge_cam_geom::tool::Body,
    f: &Face,
    m: &Move,
    limit: f64,
    tol: f64,
) -> Option<f64> {
    use forge_cam_geom::drop::Gap;
    use forge_cam_geom::ival::Ival;
    let Move::Arc { c, x, y, r, t0, t1 } = *m else {
        return None;
    };
    let ok = |v: f64| v.is_finite() && v.abs() <= 1e100;
    if !(ok(r)
        && r > 0.0
        && ok(t0)
        && ok(t1)
        && t0 <= t1
        && ok(limit)
        && ok(tol)
        && tol > 0.0
        && forge_cam_geom::contact::arc_frame_ok(x, y))
    {
        return None;
    }
    let h_max = (0.25 * tol / r).sqrt();
    let n = ((t1 - t0) / h_max).ceil().max(1.0);
    // (a NaN or an overlong cut: not proven)
    if n.is_nan() || n > 4096.0 {
        return None;
    }
    let n = n as usize;
    let h = (t1 - t0) / n as f64;
    let scale = 1.0 + r + c.iter().fold(0.0f64, |a, v| a.max(v.abs()));
    let sag = 1.01 * 0.5 * r * h * h + 1e-12 * scale;
    let grown = col.grow(sag)?;
    let at = |t: f64| -> [f64; 3] {
        let d = 1.0 + t * t;
        let (u, v) = ((1.0 - t * t) / d, 2.0 * t / d);
        [
            c[0] + r * (x[0] * u + y[0] * v),
            c[1] + r * (x[1] * u + y[1] * v),
            c[2] + r * (x[2] * u + y[2] * v),
        ]
    };
    // outward-rounded, as `contact::clear_arc`
    let lim = Ival::pt(limit).add(Ival::pt(sag)).hi;
    let mut least = f64::INFINITY;
    let mut a = at(t0);
    for k in 1..=n {
        let e = if k == n { at(t1) } else { at(t0 + h * k as f64) };
        let ch = Move::Line { a, b: e };
        match forge_cam_geom::contact::clear(body, f, &ch, lim) {
            Some(Verdict::Clear { lower }) => least = least.min(lower),
            _ => match forge_cam_geom::drop::gap_move(&grown, f, &ch, limit, tol / 4.0, 2_000).0 {
                Gap::Clear { lower } => least = least.min(lower),
                _ => return None,
            },
        }
        a = e;
    }
    Some(Ival::pt(least).sub(Ival::pt(sag)).lo)
}

/// The moves of a path as the checker's (arcs cut into pieces of at most a quarter turn, cycles
/// expanded into their motion), each with its phase.
pub fn checker_moves(p: &OpPath) -> Vec<(Move, Phase, usize)> {
    let mut out = Vec::new();
    let mut at = p.start;
    for (i, m) in p.moves.iter().enumerate() {
        match *m {
            PMove::Rapid { to } => {
                out.push((Move::Line { a: at, b: to }, Phase::Rapid, i));
                at = to;
            }
            PMove::Line { to, phase, .. } => {
                out.push((Move::Line { a: at, b: to }, phase, i));
                at = to;
            }
            PMove::Arc { to, c, cw, .. } => {
                let r = ((at[0] - c[0]).ipow(2) + (at[1] - c[1]).ipow(2)).sqrt();
                let a0 = dmath::atan2(at[1] - c[1], at[0] - c[0]);
                let mut a1 = dmath::atan2(to[1] - c[1], to[0] - c[0]);
                let tau = std::f64::consts::TAU;
                if cw {
                    while a1 >= a0 {
                        a1 -= tau;
                    }
                } else {
                    while a1 <= a0 {
                        a1 += tau;
                    }
                }
                let n = (((a1 - a0).abs() / (0.5 * std::f64::consts::PI)).ceil() as usize).max(1);
                for k in 0..n {
                    let (u0, u1) = (
                        a0 + (a1 - a0) * k as f64 / n as f64,
                        a0 + (a1 - a0) * (k + 1) as f64 / n as f64,
                    );
                    let um = 0.5 * (u0 + u1);
                    let (sm, cm) = dmath::sin_cos(um);
                    let h = 0.5 * (u1 - u0).abs();
                    let th = dmath::sin(0.5 * h) / dmath::cos(0.5 * h);
                    // the planar arc's frame turns with the travel: x at the middle, y forward
                    let (x, y) = if cw {
                        ([cm, sm, 0.0], [sm, -cm, 0.0])
                    } else {
                        ([cm, sm, 0.0], [-sm, cm, 0.0])
                    };
                    let mv = if to[2] == at[2] {
                        Move::Arc {
                            c: [c[0], c[1], at[2]],
                            x,
                            y,
                            r,
                            t0: -th,
                            t1: th,
                        }
                    } else {
                        // helical: the height is linear in the angle; this piece's share, its
                        // ends computed in f64 and the range widened past their rounding
                        let za = at[2] + (to[2] - at[2]) * k as f64 / n as f64;
                        let zb = at[2] + (to[2] - at[2]) * (k + 1) as f64 / n as f64;
                        let w = 1e-9 * (1.0 + at[2].abs().max(to[2].abs()));
                        Move::Helix {
                            c: [c[0], c[1], 0.0],
                            x,
                            y,
                            r,
                            t0: -th,
                            t1: th,
                            z0: za.min(zb) - w,
                            z1: za.max(zb) + w,
                        }
                    };
                    out.push((mv, Phase::Cut, i));
                }
                at = to;
            }
            PMove::Probe {
                to,
                over,
                entry,
                back,
                ..
            } => {
                let from = at;
                let d = [to[0] - at[0], to[1] - at[1], to[2] - at[2]];
                let len = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
                if len > 0.0 {
                    let u = [d[0] / len, d[1] / len, d[2] / len];
                    let e = entry.min(len);
                    let w0 = [to[0] - e * u[0], to[1] - e * u[1], to[2] - e * u[2]];
                    let w1 = [to[0] + over * u[0], to[1] + over * u[1], to[2] + over * u[2]];
                    if e < len {
                        out.push((Move::Line { a: at, b: w0 }, Phase::Probe, i));
                    }
                    out.push((Move::Line { a: w0, b: w1 }, Phase::Touch, i));
                }
                // the machine stops somewhere in the window; the path goes on from the nominal
                // contact, or from where it started when it backs off along the same line
                at = if back { from } else { to };
            }
            PMove::Cycle {
                holes, z, r, clear, ..
            } => {
                let (x, y) = (holes[0], holes[1]);
                out.push((
                    Move::Line {
                        a: at,
                        b: [x, y, clear],
                    },
                    Phase::Rapid,
                    i,
                ));
                out.push((
                    Move::Line {
                        a: [x, y, clear],
                        b: [x, y, r],
                    },
                    Phase::Rapid,
                    i,
                ));
                out.push((
                    Move::Line {
                        a: [x, y, r],
                        b: [x, y, z],
                    },
                    Phase::Cut,
                    i,
                ));
                out.push((
                    Move::Line {
                        a: [x, y, z],
                        b: [x, y, clear],
                    },
                    Phase::Rapid,
                    i,
                ));
                at = [x, y, clear];
            }
        }
    }
    out
}

/// Certifies a path: each move, each tool body, each nearby face of the part and the stock.
pub fn certify(
    p: &OpPath,
    tool: &ToolUse,
    part: &[Face],
    stock: &[Face],
    tol: f64,
    clearance: f64,
) -> CheckSummary {
    certify_staged(p, tool, part, &[(0, stock.to_vec())], tol, clearance)
}

/// `certify` with the stock as it stands at each move: `stages[k] = (first move, faces)`, in
/// increasing order of first move (an op's own completed levels clear what is above them).
pub fn certify_staged(
    p: &OpPath,
    tool: &ToolUse,
    part: &[Face],
    stages: &[(usize, Vec<Face>)],
    tol: f64,
    clearance: f64,
) -> CheckSummary {
    certify_fixtured(p, tool, part, stages, &[], 0.0, tol, clearance)
}

/// `certify_staged` with a fixture: every body of the tool (cutter included), on every piece of
/// the path, keeps the fixture clearance `fclear` from the fixture's faces (G2, corrected).
#[allow(clippy::too_many_arguments)]
pub fn certify_fixtured(
    p: &OpPath,
    tool: &ToolUse,
    part: &[Face],
    stages: &[(usize, Vec<Face>)],
    fixture: &[Face],
    fclear: f64,
    tol: f64,
    clearance: f64,
) -> CheckSummary {
    certify_with(p, tool, part, stages, fixture, fclear, tol, clearance, false)
}

/// `certify_fixtured`, and with `column` the 3-axis surfacing route for the cutter (and a shank
/// inside its column) against the part on cuts: the vertical gap of the tool's column
/// (forge_cam_geom::drop) is tried first, and only what it cannot prove goes to the
/// branch and bound. A proven gap v ≥ −tol bounds every such body's signed distance by the same
/// (drop.rs's statement), so the verdict is the check's own.
#[allow(clippy::too_many_arguments)]
pub fn certify_with(
    p: &OpPath,
    tool: &ToolUse,
    part: &[Face],
    stages: &[(usize, Vec<Face>)],
    fixture: &[Face],
    fclear: f64,
    tol: f64,
    clearance: f64,
    column: bool,
) -> CheckSummary {
    // the limits are inputs a person typed: a negative clearance or tolerance (or a NaN, which
    // every comparison passes) would turn a collision into slack the check allows, so none is
    // used: the path is refused as unchecked, with the bad value named
    if let Some(bad) = bad_limits(fclear, tol, clearance) {
        return CheckSummary {
            checks: vec![bad],
            clear: false,
            least: f64::NEG_INFINITY,
            ..Default::default()
        };
    }
    let col = if column {
        tool.shape
            .bodies
            .iter()
            .find(|b| b.part == Part::Cutter)
            .and_then(forge_cam_geom::drop::Column::of)
    } else {
        None
    };
    let mut sum = CheckSummary {
        clear: true,
        least: f64::INFINITY,
        ..Default::default()
    };
    let pad = clearance.max(0.0) + 1e-6;
    let pgrid = check::Grid::new(part, pad);
    // the fixture's faces carry their own mu (a maker's model meshed within a chord carries
    // that chord): the grid's pad and the z test take the largest, so a face `apart` would keep
    // (within limit + its mu) is never left out of a cell or skipped
    let fmu = fixture.iter().map(|f| f.mu).fold(0.0f64, f64::max);
    let fgap = fclear.max(0.0) + fmu;
    let fgrid = check::Grid::new(fixture, fgap + 1e-6);
    let sgrids: Vec<check::Grid> = stages.iter().map(|s| check::Grid::new(&s.1, pad)).collect();
    // the one point outside: the tool's top (an axis point of a body) is above every face it is
    // checked against, at every instant (G1-G3 need one point of the moved tool outside the set,
    // the faces' distances do the rest)
    let mut zmax = f64::NEG_INFINITY;
    for f in part
        .iter()
        .chain(stages.iter().flat_map(|s| s.1.iter()))
        .chain(fixture.iter())
    {
        zmax = zmax.max(f.bbox[2].hi);
    }
    let top = tool.shape.top();
    let mv = checker_moves(p);
    let cutter_r = tool
        .shape
        .bodies
        .iter()
        .filter(|b| b.part == Part::Cutter)
        .map(|b| b.rmax)
        .fold(0.0, f64::max);
    // G1in (verify/forge-cam Spec.lean, core_disjoint_of_frontier): the face checks at −tol bound
    // the gouge by tol when the cutter's tol-core is connected, which a rising-side cutter (tool.rs)
    // has when it is wider than the tolerance. A cutter no wider is refused: its gouge is unbounded
    if !tool.probe && cutter_r > 0.0 && cutter_r <= tol {
        return CheckSummary {
            checks: vec![CheckOut {
                rule: "bad_limit",
                verdict: "refused",
                value: tol,
                limit: cutter_r,
                at: [0.0; 3],
                tool_part: "cutter",
                other: "tolerance".into(),
                phase: "",
                move_index: 0,
                path: 0,
            }],
            clear: false,
            least: f64::NEG_INFINITY,
            ..Default::default()
        };
    }
    // the moves are independent: chunks of them are checked on all cores (forge_math::par),
    // each with its own scratch, and merged in move order with the sequential rules below
    // (stop at a containment failure, or after the 21st failing check, counting what was
    // counted up to there), so the summary is the same at any thread count. Chunks are small:
    // a move's cost varies by orders of magnitude (a cutter tangent to a torus takes thousands of
    // cells, a rapid in the clear none) and the costly moves of a pass sit together, so large
    // chunks left one core with all of them (manifold's `shal`: 3 chunks of 64, one with every
    // costly move); a chunk's scratch is reset per move, so the size changes no result
    // the per-move memo (movememo.rs): the tool's text and each face's, interned once per call
    let tool_id = if movememo::on() {
        MOVES.intern(format!("{:?}", (tool, column, tol, clearance, fclear)))
    } else {
        None
    };
    let lazy = |n: usize| -> Vec<std::sync::OnceLock<Option<u64>>> {
        (0..n).map(|_| std::sync::OnceLock::new()).collect()
    };
    let part_ids = lazy(part.len());
    let fix_ids = lazy(fixture.len());
    let stage_ids: Vec<Vec<std::sync::OnceLock<Option<u64>>>> =
        stages.iter().map(|s| lazy(s.1.len())).collect();
    const CHUNK: usize = 8;
    let nchunks = mv.len().div_ceil(CHUNK);
    let nstock = stages.iter().map(|s| s.1.len()).max().unwrap_or(0);
    let chunks: Vec<Vec<MoveOut>> = forge_math::par::map(nchunks, |c| {
        let mut cand: Vec<u32> = Vec::new();
        let mut seen = check::Seen::default();
        // each move's distance to each face's section, shared by the tool's bodies (one per
        // face set and face, reset after the move)
        let mut shared: [Vec<Option<(forge_cam_geom::ival::Ival, f64)>>; 3] = [
            vec![None; part.len()],
            vec![None; nstock],
            vec![None; fixture.len()],
        ];
        let mut touched: Vec<(usize, usize)> = Vec::new();
        let mut outs = Vec::new();
        for (m, phase, idx) in &mv[c * CHUNK..((c + 1) * CHUNK).min(mv.len())] {
            for (k, i) in touched.drain(..) {
                shared[k][i] = None;
            }
            let mut o = MoveOut::default();
            let tip_lo = m.at(forge_cam_geom::ival::Ival::new(0.0, 1.0))[2].lo;
            // proven above (a NaN is not)
            let above = forge_cam_geom::ival::Ival::pt(tip_lo)
                .add(forge_cam_geom::ival::Ival::pt(top))
                .lo
                > zmax;
            if !above {
                o.containment = Some(CheckOut {
                    rule: "containment",
                    verdict: "undecided",
                    value: tip_lo + top,
                    limit: zmax,
                    at: [f64::NAN; 3],
                    tool_part: "holder",
                    other: "the tool's top is not above the part and stock".into(),
                    phase: phase.name(),
                    move_index: *idx,
                    path: 0,
                });
                outs.push(o);
                continue;
            }
            let mut st = 0;
            while st + 1 < stages.len() && stages[st + 1].0 <= *idx {
                st += 1;
            }
            let stock: &[Face] = &stages[st].1;
            let sgrid = &sgrids[st];
            // the plan: for each body, each face set it is checked against, the limit, and the
            // faces near it in the order they are checked (a pure function of the move, the tool
            // and the faces; the checks below follow it, and the memo is keyed by it)
            let mut plan: Vec<(usize, usize, f64, Vec<u32>)> = Vec::new();
            for (bi, b) in tool.shape.bodies.iter().enumerate() {
                let sb = check::swept_box_body(m, b);
                // the part: the cutter may touch it within tol on a cut; nothing else may touch it
                for (set, (faces, what, grid)) in [
                    (part, "part", &pgrid),
                    (stock, "stock", sgrid),
                    (fixture, "fixture", &fgrid),
                ]
                .into_iter()
                .enumerate()
                {
                    if faces.is_empty() {
                        continue;
                    }
                    // a probe's ball in its contact window may meet the part and the stock
                    if tool.probe && b.part == Part::Cutter && *phase == Phase::Touch && what != "fixture" {
                        continue;
                    }
                    if !tool.probe
                        && what == "stock"
                        && !(b.part == Part::NonCutting || *phase == Phase::Rapid)
                    {
                        // the cutter cuts the stock: that is the point
                        continue;
                    }
                    // a shank no wider than the cutter rides in the cutter's own cut: it is held
                    // to the cutter's rule (within tol), never to a clearance it cannot have; the
                    // holder and any wider shank keep the clearance
                    let narrow = b.part == Part::NonCutting && b.rmax <= cutter_r;
                    let limit = if what == "fixture" {
                        fclear
                    } else if tool.probe {
                        // a probe cuts nothing: every body keeps the clearance everywhere else
                        clearance
                    } else if (b.part == Part::Cutter && what == "part" || narrow) && *phase != Phase::Rapid {
                        -tol
                    } else {
                        clearance
                    };
                    if what == "fixture" {
                        grid.near_z(&sb, fgap, &mut cand, &mut seen);
                    } else {
                        grid.near(&sb, &mut cand, &mut seen);
                    }
                    let near: Vec<u32> = cand
                        .iter()
                        .copied()
                        .filter(|&fi| {
                            !check::apart(
                                &sb,
                                &faces[fi as usize].bbox,
                                limit.max(0.0) + faces[fi as usize].mu,
                            )
                        })
                        .collect();
                    plan.push((bi, set, limit, near));
                }
            }
            // the memo's key: the move, its phase, the tool, and the plan with each face by its
            // interned text (and which visits share a face's scratch: the same set and face)
            let mut slots: Vec<(usize, u32)> = Vec::new();
            let slot_of = |slots: &mut Vec<(usize, u32)>, set: usize, fi: u32| match slots
                .iter()
                .position(|&x| x == (set, fi))
            {
                Some(k) => k,
                None => {
                    slots.push((set, fi));
                    slots.len() - 1
                }
            };
            for (_, set, _, near) in &plan {
                for &fi in near {
                    slot_of(&mut slots, *set, fi);
                }
            }
            let key = tool_id.and_then(|tid| {
                let mut visits: Vec<Visit> = Vec::with_capacity(plan.len());
                for (bi, set, limit, near) in &plan {
                    let mut v = Vec::with_capacity(near.len());
                    for &fi in near {
                        let slot = slots
                            .iter()
                            .position(|&x| x == (*set, fi))
                            .expect("every visit has a slot");
                        let gid = match set {
                            0 => face_id(&part_ids, part, fi)?,
                            1 => face_id(&stage_ids[st], stock, fi)?,
                            _ => face_id(&fix_ids, fixture, fi)?,
                        };
                        v.push((slot, gid));
                    }
                    visits.push((*bi, *set, *limit, v));
                }
                Some(format!("move/1 {:?} {:?} {tid} {:?}", m, phase, visits))
            });
            if let Some(k) = &key
                && let Some(mut hit) = MOVES.get(k)
            {
                for (f, &k) in hit.fails.iter_mut().zip(&hit.fail_slot) {
                    f.0.move_index = *idx;
                    // the face's name as this call numbers it
                    let (set, fi) = slots[k];
                    f.0.other = match set {
                        0 => format!("part face {}", part[fi as usize].id),
                        1 => format!("stock face {}", stock[fi as usize].id),
                        _ => format!("fixture face {}", fixture[fi as usize].id),
                    };
                }
                outs.push(hit);
                continue;
            }
            let mut last_here = 0usize;
            'plan: for (bi, set, limit, near) in &plan {
                let b = &tool.shape.bodies[*bi];
                let (faces, what) = match set {
                    0 => (part, "part"),
                    1 => (stock, "stock"),
                    _ => (fixture, "fixture"),
                };
                let limit = *limit;
                for &fi in near {
                    // on the surfacing route a move that has failed is not checked further (its
                    // failure is reported; the rest of its faces could only add to it)
                    if col.is_some() && !o.fails.is_empty() {
                        break 'plan;
                    }
                    let f = &faces[fi as usize];
                    // the checks the last visit failed are that visit's face's
                    let here = slots
                        .iter()
                        .position(|&x| x == (*set, fi))
                        .expect("every visit has a slot");
                    while o.fail_slot.len() < o.fails.len() {
                        o.fail_slot.push(last_here);
                    }
                    last_here = here;
                    o.pairs += 1;
                    let slot = &mut shared[*set][fi as usize];
                    if slot.is_none() {
                        touched.push((*set, fi as usize));
                    }
                    if let Some(col) = &col
                        && what == "part"
                        && limit <= 0.0
                        && *phase != Phase::Rapid
                        && col.holds_or_is(b)
                    {
                        // the certifier's closed forms first (contact.rs: a ball's
                        // line, or level arc by its chords, against a curved or sloped face): a
                        // Clear there is the body's own signed distance, the certifier's measure
                        // (prisms too: this route has no slab path for them, and a level arc
                        // against a prism wall is the search's slowest case)
                        let cf = match f.surf {
                            forge_cam_geom::check::Surf::Plane { .. } if m.planar().is_some() => None,
                            _ => match m {
                                Move::Arc { .. } => forge_cam_geom::contact::clear_arc(b, f, m, limit),
                                _ => forge_cam_geom::contact::clear(b, f, m, limit),
                            },
                        };
                        if let Some(Verdict::Clear { lower }) = cf {
                            if b.part == Part::Cutter {
                                o.least = o.least.min(lower);
                            }
                            continue;
                        }
                        // a level arc the closed form does not clear (a face's full surface near it): its
                        // chords, each by the closed form or the column grown by their sagitta (it holds the
                        // cutter anywhere within that of a chord); undecided, the arc's own search below
                        if let Some(lower) = arc_by_chords(col, b, f, m, limit, tol) {
                            if b.part == Part::Cutter {
                                o.least = o.least.min(lower);
                            }
                            continue;
                        }
                        let (g, n) = forge_cam_geom::drop::gap_move(col, f, m, limit, tol / 4.0, 200_000);
                        o.cells += n;
                        match g {
                            forge_cam_geom::drop::Gap::Clear { lower } => {
                                if b.part == Part::Cutter {
                                    o.least = o.least.min(lower);
                                }
                                continue;
                            }
                            forge_cam_geom::drop::Gap::Over { s, p, q, .. } => {
                                // the column's witness: this body's own signed distance there,
                                // proven below the limit (by mu more), is a real violation
                                let (pi, qi) = (
                                    forge_cam_geom::ival::Ival::pt(p),
                                    forge_cam_geom::ival::Ival::pt(q),
                                );
                                let y = f.surf.eval(pi, qi);
                                let t = m.at(forge_cam_geom::ival::Ival::pt(s));
                                let sd = b.sd(y[0].sub(t[0]), y[1].sub(t[1]), y[2].sub(t[2]));
                                let d = sd.add(forge_cam_geom::ival::Ival::pt(f.mu)).hi;
                                if f.holds(pi, qi) == 1 && d < limit {
                                    let at = [y[0].mid(), y[1].mid(), y[2].mid()];
                                    o.fails.push((
                                        CheckOut {
                                            rule: if b.part == Part::Cutter {
                                                "gouge"
                                            } else {
                                                "holder_collision"
                                            },
                                            verdict: "fail",
                                            value: d,
                                            limit,
                                            at,
                                            tool_part: if b.part == Part::Cutter {
                                                "cutter"
                                            } else {
                                                "shank/holder"
                                            },
                                            other: format!("{what} face {}", f.id),
                                            phase: phase.name(),
                                            move_index: *idx,
                                            path: 0,
                                        },
                                        o.pairs,
                                        o.cells,
                                        o.least,
                                    ));
                                    continue;
                                }
                            }
                            forge_cam_geom::drop::Gap::Unknown => {}
                        }
                    }
                    let (v, n) = check::certify_shared(b, f, m, limit, tol / 4.0, 200_000, slot);
                    o.cells += n;
                    let rule = match (b.part, *phase, what) {
                        (_, _, "fixture") => "fixture_collision",
                        _ if tool.probe => "probe_clear",
                        (_, Phase::Rapid, _) => "rapid_clear",
                        (Part::Cutter, _, "part") => "gouge",
                        _ => "holder_collision",
                    };
                    let tool_part = if b.part == Part::Cutter {
                        "cutter"
                    } else {
                        "shank/holder"
                    };
                    let (verdict, value, at) = match v {
                        Verdict::Clear { lower } => {
                            if what == "part" && b.part == Part::Cutter {
                                o.least = o.least.min(lower);
                            }
                            continue;
                        }
                        Verdict::Hit { d, at, .. } => ("fail", d, at),
                        Verdict::Undecided { lower, .. } => ("undecided", lower, [f64::NAN; 3]),
                    };
                    o.fails.push((
                        CheckOut {
                            rule,
                            verdict,
                            value,
                            limit,
                            at,
                            tool_part,
                            other: format!("{what} face {}", f.id),
                            phase: phase.name(),
                            move_index: *idx,
                            path: 0,
                        },
                        o.pairs,
                        o.cells,
                        o.least,
                    ));
                }
            }
            while o.fail_slot.len() < o.fails.len() {
                o.fail_slot.push(last_here);
            }
            if let Some(k) = key {
                MOVES.put(k, o.clone());
            }
            outs.push(o);
        }
        outs
    });
    for o in chunks.into_iter().flatten() {
        if let Some(c) = o.containment {
            sum.clear = false;
            sum.checks.push(c);
            return sum;
        }
        let (p0, c0, l0) = (sum.pairs, sum.cells, sum.least);
        for (c, pairs, cells, least) in o.fails {
            sum.clear = false;
            sum.checks.push(c);
            if sum.checks.len() > 20 {
                sum.pairs = p0 + pairs;
                sum.cells = c0 + cells;
                sum.least = l0.min(least);
                return sum;
            }
        }
        sum.pairs = p0 + o.pairs;
        sum.cells = c0 + o.cells;
        sum.least = l0.min(o.least);
    }
    sum
}

/// A move's visits as its memo key holds them: (body, face set, limit, [(the face's scratch slot,
/// its interned text)]).
type Visit = (usize, usize, f64, Vec<(usize, u64)>);

/// The moves' checks made by earlier certifications in this process (movememo.rs).
static MOVES: MoveMemo<MoveOut> = MoveMemo::new();

/// A face's interned text (its `Debug`, every field but its id), once per certification call.
/// The id is only the name a check's `other` gives it, put back on the way out: an edit that
/// renumbers the faces leaves the others' checks in the memo.
fn face_id(ids: &[std::sync::OnceLock<Option<u64>>], faces: &[Face], fi: u32) -> Option<u64> {
    *ids[fi as usize].get_or_init(|| {
        let mut f = faces[fi as usize].clone();
        f.id = 0;
        MOVES.intern(format!("{f:?}"))
    })
}

/// (moves worked out, moves taken from the memo) by this process's certifications (tests).
#[doc(hidden)]
pub fn move_memo_counts() -> (u64, u64) {
    MOVES.counts()
}

/// One move's checks, as the merge needs them: its counts, its least cutter distance, each
/// failing check with the counts and least as they stood when it was found.
#[derive(Clone)]
struct MoveOut {
    pairs: usize,
    cells: usize,
    least: f64,
    fails: Vec<(CheckOut, usize, usize, f64)>,
    /// Each failing check's face, by its place in the move's visits (first seen first).
    fail_slot: Vec<usize>,
    containment: Option<CheckOut>,
}

impl Default for MoveOut {
    fn default() -> MoveOut {
        MoveOut {
            pairs: 0,
            cells: 0,
            least: f64::INFINITY,
            fails: vec![],
            fail_slot: vec![],
            containment: None,
        }
    }
}

/// Heights an op links at.
#[derive(Clone, Copy, Debug)]
pub struct Heights {
    /// Rapids between ops and features: above the stock.
    pub clear: f64,
    /// Links within an op.
    pub retract: f64,
}

/// What an op cuts with: the tool, its slot, the heights it links at, and its feeds (cut,
/// plunge; the ramp's and the lead-in's where they are their own, else None: the ramp's helix
/// is cut at the cut feed, a lead at the cut feed).
#[derive(Clone, Copy)]
pub struct Cut<'a> {
    pub tool: &'a ToolUse,
    pub tidx: usize,
    pub h: Heights,
    pub feed: (f64, f64),
    /// A helical or linear ramp's feed (FEEDS-SPEEDS' `ramp_feed`).
    pub ramp_feed: Option<f64>,
    /// A lead-in's (and lead-out's) feed (FEEDS-SPEEDS' `lead_in_feed`).
    pub lead_feed: Option<f64>,
}

/// Levels from `top` down to `bottom`, at most `step` apart.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Span {
    pub top: f64,
    pub bottom: f64,
    pub step: f64,
}

fn push_loop(out: &mut Vec<PMove>, segs: &[Seg], z: f64, f: f64) {
    for s in segs {
        match *s {
            Seg::Line { b, .. } => out.push(PMove::Line {
                to: [b.x, b.y, z],
                f,
                phase: Phase::Cut,
            }),
            Seg::Arc { b, c, ccw, .. } => out.push(PMove::Arc {
                to: [b.x, b.y, z],
                c: [c.x, c.y],
                cw: !ccw,
                f,
            }),
        }
    }
}

/// Half-width of the band a pocket's link at depth is tested in (mm).
const LINK_EPS: f64 = 1e-6;

/// The depths from top down to bottom in steps of at most `step` (equal steps).
pub fn levels(top: f64, bottom: f64, step: f64) -> Vec<f64> {
    let n = ((top - bottom) / step - 1e-9).ceil().max(1.0) as usize;
    (1..=n)
        .map(|k| top - (top - bottom) * k as f64 / n as f64)
        .collect()
}

#[derive(Clone, Debug, PartialEq)]
pub enum OpError {
    /// The region or its offset is not usable: why.
    Region(String),
    /// Nothing to cut (the offset is empty: the tool does not fit).
    ToolTooBig { tool_d: f64, why: String },
    /// No tool in the library for this: what is needed.
    NeedTool { what: String },
}

/// A contour's passes: its cut direction, its radial finishing passes and spring passes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Passes {
    /// Climb (the part on the tool's right, with the spindle clockwise, M03), else
    /// conventional.
    pub climb: bool,
    /// Radial passes (at least 1): the last at the contour's own offset, each earlier one
    /// `finish_step` further from the part.
    pub finish: usize,
    pub finish_step: f64,
    /// The last pass again, this many times.
    pub spring: usize,
}

impl Default for Passes {
    fn default() -> Passes {
        Passes {
            climb: true,
            finish: 1,
            finish_step: 0.0,
            spring: 0,
        }
    }
}

/// Contour: the region's boundary, offset by the tool radius plus `leave` (outside for the
/// part's outline: `outside` true), climb, each loop through all its levels in turn.
pub fn contour(rg: &Region, c: Cut, sp: Span, leave: f64, outside: bool) -> Result<OpPath, OpError> {
    contour_passes(rg, c, sp, leave, outside, Passes::default(), &Finish2d::default())
}

/// A contour's 2D finishing (leads.rs, tabs.rs): each loop's entry, leads and overlap, and its
/// holding tabs. The default is none: the path is the contour's passes alone.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Finish2d {
    pub leads: Leads,
    pub tabs: Option<Tabs>,
}

/// `contour` with its passes: the radial passes from the farthest in to the contour's own,
/// then the spring passes, each loop of each through all its levels; every loop in the
/// direction asked. With `fin`'s leads, each level comes down at the lead-in's start, runs the
/// lead-in, the loop, the overlap and the lead-out; with its tabs, the levels below the tabs'
/// top lift over each tab.
pub fn contour_passes(
    rg: &Region,
    c: Cut,
    sp: Span,
    leave: f64,
    outside: bool,
    ps: Passes,
    fin: &Finish2d,
) -> Result<OpPath, OpError> {
    let Cut {
        tool,
        tidx,
        h,
        feed,
        lead_feed,
        ..
    } = c;
    let Span { top, bottom, step } = sp;
    let n = ps.finish.max(1);
    // the loops of each radial pass, the contour's own last
    let mut passes: Vec<Vec<Vec<Seg>>> = Vec::with_capacity(n);
    for k in 0..n {
        let r = 0.5 * tool.tool.dc + leave + (n - 1 - k) as f64 * ps.finish_step;
        let d = if outside { -r } else { r };
        let (loops, _) = offset(rg, d).map_err(|e| OpError::Region(format!("{e:?}")))?;
        // an offset loop has its region on the left: inside, the region is where the tool goes
        // (the part on the right: climb); outside, it is the part grown (conventional), so
        // climb runs the outside loops backwards and conventional the inside ones
        let loops: Vec<Vec<Seg>> = loops
            .into_iter()
            .filter(|l| !(l.segs.len() == 1 && matches!(l.segs[0], Seg::Line { a, b } if a == b)))
            .map(|l| {
                if ps.climb == outside {
                    Loop { segs: l.segs }.reversed().segs
                } else {
                    l.segs
                }
            })
            .collect();
        if loops.is_empty() {
            return Err(OpError::ToolTooBig {
                tool_d: tool.tool.dc,
                why: "the tool does not fit the contour".into(),
            });
        }
        passes.push(loops);
    }
    for _ in 0..ps.spring {
        passes.push(passes[n - 1].clone());
    }
    if !fin.leads.is_none() || fin.tabs.is_some() {
        return led(
            &passes,
            tidx,
            tool.tool.dc,
            h,
            sp,
            feed,
            lead_feed.unwrap_or(feed.0),
            ps.climb,
            &fin.leads,
            fin.tabs.as_ref(),
        );
    }
    let mut mv = Vec::new();
    let first = passes[0][0][0].start();
    let start = [first.x, first.y, h.clear];
    // each loop through all its levels: down at its start from the retract height, then from
    // each level straight down at the start to the next (the column the plunge from the retract
    // height would pass through), and up once at the end
    for loops in &passes {
        for l in loops {
            let s = l[0].start();
            mv.push(PMove::Rapid {
                to: [s.x, s.y, h.retract],
            });
            for z in levels(top, bottom, step) {
                mv.push(PMove::Line {
                    to: [s.x, s.y, z],
                    f: feed.1,
                    phase: Phase::Plunge,
                });
                push_loop(&mut mv, l, z, feed.0);
            }
            mv.push(PMove::Line {
                to: [s.x, s.y, h.retract],
                f: feed.0,
                phase: Phase::Link,
            });
        }
    }
    mv.push(PMove::Rapid {
        to: [first.x, first.y, h.clear],
    });
    Ok(OpPath {
        tool: tidx,
        start,
        moves: mv,
        rpm: 0.0,
        coolant: forge_post::Coolant::Flood,
    })
}

/// The contour's passes with leads and tabs: per loop, down at the lead-in's start (in the air)
/// from the retract height, then per level: lead-in, loop (lifting over each tab on the levels
/// below the tabs' top), overlap, lead-out, and across at that level from the lead-out's end
/// back to the lead-in's start (both off the wall, on the air side) and down to the next level
/// there; up once at the end. The loop stays down through its levels, as without leads. The
/// link back is certified as every move is.
#[allow(clippy::too_many_arguments)]
fn led(
    passes: &[Vec<Vec<Seg>>],
    tidx: usize,
    tool_d: f64,
    h: Heights,
    sp: Span,
    feed: (f64, f64),
    lead_f: f64,
    climb: bool,
    ld: &Leads,
    tabs: Option<&Tabs>,
) -> Result<OpPath, OpError> {
    let mut mv = Vec::new();
    let mut first = None;
    for loops in passes {
        for l in loops {
            let (li, body, ov, lo) = leads::wrap(l, climb, ld, 1e-6);
            let s = li.first().unwrap_or(&body[0]).start();
            let e = lo.last().or(ov.last()).unwrap_or(&body[body.len() - 1]).end();
            first.get_or_insert(s);
            // the loop cut at its tabs' ends: even pieces cut, odd ones lifted
            // a loop with no length or width (the tool exactly fits a hole or slot) holds no tab
            let total: f64 = body.iter().map(leads::seg_len).sum();
            let solid = total > 1e-6 && 2.0 * leads::area(&body).abs() > 1e-6 * total;
            let tabbed = match tabs {
                Some(t) if solid => {
                    let iv = tabs::intervals(&body, t, tool_d, ld.overlap.max(0.0) + 1e-6)
                        .map_err(OpError::Region)?;
                    let cuts: Vec<f64> = iv.iter().flat_map(|&(a, b)| [a, b]).collect();
                    Some((tabs::cut(&body, &cuts), sp.bottom + t.height, t.shape))
                }
                _ => None,
            };
            mv.push(PMove::Rapid {
                to: [s.x, s.y, h.retract],
            });
            let zs = levels(sp.top, sp.bottom, sp.step);
            for (k, &z) in zs.iter().enumerate() {
                if k > 0 {
                    // back to the lead-in's start at the level just cut
                    mv.push(PMove::Line {
                        to: [s.x, s.y, zs[k - 1]],
                        f: feed.0,
                        phase: Phase::Link,
                    });
                }
                mv.push(PMove::Line {
                    to: [s.x, s.y, z],
                    f: feed.1,
                    phase: Phase::Plunge,
                });
                push_loop(&mut mv, &li, z, lead_f);
                match &tabbed {
                    Some((pieces, ztab, shape)) if z < *ztab => {
                        for (k, p) in pieces.iter().enumerate() {
                            if k % 2 == 0 {
                                push_loop(&mut mv, p, z, feed.0);
                            } else {
                                push_tab(&mut mv, p, z, *ztab, *shape, feed);
                            }
                        }
                    }
                    _ => push_loop(&mut mv, &body, z, feed.0),
                }
                push_loop(&mut mv, &ov, z, feed.0);
                push_loop(&mut mv, &lo, z, lead_f);
            }
            mv.push(PMove::Line {
                to: [e.x, e.y, h.retract],
                f: feed.0,
                phase: Phase::Link,
            });
        }
    }
    let first = first.unwrap_or(P2 { x: 0.0, y: 0.0 });
    mv.push(PMove::Rapid {
        to: [first.x, first.y, h.clear],
    });
    Ok(OpPath {
        tool: tidx,
        start: [first.x, first.y, h.clear],
        moves: mv,
        rpm: 0.0,
        coolant: forge_post::Coolant::Flood,
    })
}

/// One tab's piece of the loop at level z: a rectangle goes straight up to `ztab` at its start,
/// along at `ztab`, and straight down at its end (into the uncut level: at the plunge feed); a
/// triangle ramps up to its middle and down to its end, its height linear in the length along.
fn push_tab(mv: &mut Vec<PMove>, p: &[Seg], z: f64, ztab: f64, shape: TabShape, feed: (f64, f64)) {
    let Some(a) = p.first().map(|x| x.start()) else {
        return;
    };
    let b = p[p.len() - 1].end();
    match shape {
        TabShape::Rect => {
            mv.push(PMove::Line {
                to: [a.x, a.y, ztab],
                f: feed.0,
                phase: Phase::Link,
            });
            push_loop(mv, p, ztab, feed.0);
            mv.push(PMove::Line {
                to: [b.x, b.y, z],
                f: feed.1,
                phase: Phase::Plunge,
            });
        }
        TabShape::Triangle => {
            let total: f64 = p.iter().map(leads::seg_len).sum();
            let halves = tabs::cut(p, &[0.5 * total]);
            let mut done = 0.0;
            for (k, half) in halves.iter().enumerate() {
                for sg in half {
                    done += leads::seg_len(sg);
                    let u = (done / (0.5 * total)).min(2.0);
                    let zz = if k == 0 {
                        z + (ztab - z) * u.min(1.0)
                    } else {
                        ztab - (ztab - z) * (u - 1.0).max(0.0)
                    };
                    let (f, phase) = if k == 0 {
                        (feed.0, Phase::Cut)
                    } else {
                        (feed.1, Phase::Plunge)
                    };
                    match *sg {
                        Seg::Line { b, .. } => mv.push(PMove::Line {
                            to: [b.x, b.y, zz],
                            f,
                            phase,
                        }),
                        Seg::Arc { b, c, ccw, .. } => mv.push(PMove::Arc {
                            to: [b.x, b.y, zz],
                            c: [c.x, c.y],
                            cw: !ccw,
                            f,
                        }),
                    }
                }
            }
        }
    }
}

/// Pocket: the region cleared by offset passes, each offset from the original boundary at
/// r + leave + k · stepover, innermost first, at each level. Within a level the tool stays down
/// from one pass to the next where the straight link lies in the tool centres' region (the
/// outermost pass's region); elsewhere it retracts and enters again (a helix where it fits).
pub fn pocket(
    rg: &Region,
    c: Cut,
    sp: Span,
    stepover: f64,
    leave: f64,
    ramp: Option<f64>,
) -> Result<OpPath, OpError> {
    pocket_in(rg, c, sp, stepover, leave, ramp, None, false)
}

/// `pocket`, with the stock's xy box S given: with stepover ≤ r, a pass is left out when all
/// it could cut in S is cut by the passes inside it. Passes are offsets at r + k·s; Rₖ the region pass k bounds
/// (islands as holes), the passes from k inward cover Rₖ ⊕ r (passes_cover applied to
/// rg ⊖ (k·s)), and pass k's swept band lies in Rₖ ⊕ r. Deciding from the innermost pass out,
/// pass k is left out when (Rₖ ⊕ r) ∩ S ⊆ Rₖ₊₁ ⊕ r (exact booleans), Rₖ₊₁ the next pass in:
/// the kept passes from k inward then still cover (Rₖ ⊕ r) ∩ S (induction), so the opening the
/// op claims is cleared within S, and outside S there is no stock. (A clear's region reaches
/// 2r past the stock, so its outer passes run in air.)
/// How far the tool's disk keeps from the stock's box for a side entry (mm): rapids are
/// certified 0.1 mm clear of the stock.
const SIDE_CLEAR: f64 = 0.6;
/// The last part of a side entry's way down, at the plunge feed (mm).
const SIDE_IN: f64 = 1.0;

/// The way down from the retract height to `to`, the level above the one being entered. Below
/// the first level (`cleared`) it is air: the passes are entered in the same order and the same
/// way at every level, so at the level above the tool stood at this very point at that depth (the
/// helix ends where it starts; a plunge is at the pass's start), and its body swept the column
/// above it. A link at the feed, not a plunge. At the first level the stock before the op is
/// above it: a plunge.
fn air_down(to: [f64; 3], cleared: bool, feed: (f64, f64)) -> PMove {
    if cleared {
        PMove::Line {
            to,
            f: feed.0,
            phase: Phase::Link,
        }
    } else {
        PMove::Line {
            to,
            f: feed.1,
            phase: Phase::Plunge,
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub fn pocket_in(
    rg: &Region,
    c: Cut,
    sp: Span,
    stepover: f64,
    leave: f64,
    ramp: Option<f64>,
    within: Option<&Region>,
    blend: bool,
) -> Result<OpPath, OpError> {
    let Cut {
        tool, tidx, h, feed, ..
    } = c;
    let Span { top, bottom, step } = sp;
    let r = 0.5 * tool.tool.dc + leave;
    let mut passes = Vec::new();
    let mut k = 0;
    loop {
        let (loops, _) =
            offset(rg, r + k as f64 * stepover).map_err(|e| OpError::Region(format!("{e:?}")))?;
        if loops.is_empty() {
            break;
        }
        passes.push(loops);
        k += 1;
        if k > 10_000 {
            return Err(OpError::Region("too many passes".into()));
        }
    }
    if passes.is_empty() {
        return Err(OpError::ToolTooBig {
            tool_d: tool.tool.dc,
            why: "the tool does not fit the pocket".into(),
        });
    }
    // a helical entry about a pass's start, of radius half the tool's, where that disk lies in
    // the tool centres' region (exactly: then the helix stays where the passes go); else a
    // plunge
    let rh = 0.25 * tool.tool.dc;
    let c0 = forge_cam_geom::boolean::region_of(&passes[0]);
    // (only where the passes cover the opening: stepover ≤ r, Pocket.passes_cover)
    if let Some(sx) = within.filter(|_| stepover <= r) {
        use forge_cam_geom::boolean::{Op, boolean, region_of};
        // passes[k] is at r + k s, outermost first here. Only passes whose loops can run
        // outside the stock are tried: a clear's region reaches 2r past it, so pass k's
        // centres can be outside S only while k s < 2r (deeper passes cut material).
        for k in (0..passes.len().saturating_sub(1)).rev() {
            if k as f64 * stepover >= 2.0 * r {
                continue;
            }
            // R_{k+1} ⊕ r
            let Some(gin) = offset(&region_of(&passes[k + 1]), -r)
                .ok()
                .map(|(g, _)| region_of(&g))
            else {
                continue;
            };
            let gin = &gin;
            passes[k].retain(|l| {
                // only an outer loop (its region alone a bounded one); its swept band is
                // (L ⊕ r) ∖ (L ⊖ r), L the region it bounds
                if !loop_ccw_approx(&l.segs) {
                    return true;
                }
                // only a loop round the whole stock box (an air ring) is tried: keeping a loop is
                // always sound, and the exact test can be slow where boundaries nearly meet
                let (lo, hi) = loop_box(&l.segs);
                let (blo, bhi) = region_box(sx);
                if !(lo[0] <= blo[0] && lo[1] <= blo[1] && hi[0] >= bhi[0] && hi[1] >= bhi[1]) {
                    return true;
                }
                let lr = region_of(std::slice::from_ref(l));
                let Ok((out, _)) = offset(&lr, -r) else {
                    return true;
                };
                let band = match offset(&lr, r) {
                    Ok((inn, _)) if !inn.is_empty() => {
                        boolean(&region_of(&out), &region_of(&inn), Op::Diff).map(|b| region_of(&b))
                    }
                    Ok(_) => Ok(region_of(&out)),
                    Err(e) => Err(e),
                };
                let left = band
                    .and_then(|b| boolean(&b, sx, Op::Inter))
                    .and_then(|i| boolean(&region_of(&i), gin, Op::Diff));
                !matches!(left, Ok(d) if d.is_empty())
            });
        }
        passes.retain(|ls| !ls.is_empty());
    }
    if blend {
        blend_corners(&mut passes, r);
    }
    passes.reverse();
    let helix_fits = |s: forge_cam_geom::region::P2| -> bool {
        let a = forge_cam_geom::region::p2(s.x + rh, s.y);
        let disk = Region {
            loops: vec![forge_cam_geom::region::Loop {
                segs: vec![Seg::Arc {
                    a,
                    b: a,
                    c: s,
                    ccw: true,
                }],
            }],
        };
        matches!(
            forge_cam_geom::boolean::boolean(&disk, &c0, forge_cam_geom::boolean::Op::Diff),
            Ok(d) if d.is_empty()
        )
    };
    // a link at depth from one pass's start to the next's: when the straight segment lies in
    // the tool centres' region (then the tool stays in the pocket as on the passes). Tested
    // exactly, as a rectangle of half-width LINK_EPS about the segment shortened by 2 LINK_EPS
    // at each end (the ends lie on passes, in the region) less the region being empty.
    let link_ok = |a: forge_cam_geom::region::P2, b: forge_cam_geom::region::P2| -> bool {
        let (dx, dy) = (b.x - a.x, b.y - a.y);
        let l = (dx * dx + dy * dy).sqrt();
        if l <= 8.0 * LINK_EPS {
            return false;
        }
        let (ux, uy) = (dx / l, dy / l);
        let (nx, ny) = (-uy * LINK_EPS, ux * LINK_EPS);
        let a1 = (a.x + 2.0 * LINK_EPS * ux, a.y + 2.0 * LINK_EPS * uy);
        let b1 = (b.x - 2.0 * LINK_EPS * ux, b.y - 2.0 * LINK_EPS * uy);
        let q = [
            forge_cam_geom::region::p2(a1.0 - nx, a1.1 - ny),
            forge_cam_geom::region::p2(b1.0 - nx, b1.1 - ny),
            forge_cam_geom::region::p2(b1.0 + nx, b1.1 + ny),
            forge_cam_geom::region::p2(a1.0 + nx, a1.1 + ny),
        ];
        let band = Region {
            loops: vec![forge_cam_geom::region::Loop {
                segs: (0..4)
                    .map(|i| Seg::Line {
                        a: q[i],
                        b: q[(i + 1) % 4],
                    })
                    .collect(),
            }],
        };
        matches!(
            forge_cam_geom::boolean::boolean(&band, &c0, forge_cam_geom::boolean::Op::Diff),
            Ok(d) if d.is_empty()
        )
    };
    // a point the tool's centre may stand at: a square of half-width LINK_EPS about it inside
    // the tool centres' region (exact)
    let point_ok = |q: forge_cam_geom::region::P2| -> bool {
        let c = [
            forge_cam_geom::region::p2(q.x - LINK_EPS, q.y - LINK_EPS),
            forge_cam_geom::region::p2(q.x + LINK_EPS, q.y - LINK_EPS),
            forge_cam_geom::region::p2(q.x + LINK_EPS, q.y + LINK_EPS),
            forge_cam_geom::region::p2(q.x - LINK_EPS, q.y + LINK_EPS),
        ];
        let sq = Region {
            loops: vec![forge_cam_geom::region::Loop {
                segs: (0..4)
                    .map(|i| Seg::Line {
                        a: c[i],
                        b: c[(i + 1) % 4],
                    })
                    .collect(),
            }],
        };
        matches!(
            forge_cam_geom::boolean::boolean(&sq, &c0, forge_cam_geom::boolean::Op::Diff),
            Ok(d) if d.is_empty()
        )
    };
    // an entry from beside the stock (a clear's open region): the stock and the part lie within
    // the box of `within` (its loops all lines: then that box bounds them). From q, straight out
    // along x or y from the pass's start s with the tool's disk SIDE_CLEAR beyond the box, the
    // tool comes down rapid to SIDE_IN above the level and feeds in sideways to s, instead of
    // plunging into the stock. The way in: up to e, where the centre is r inside the box's
    // outline grown by r, the disk meets nothing in the box (it is beyond it); from e to s, a
    // link the tool centres' region holds (exact, as at depth). The nearest such q within 4r.
    let sbox = within.filter(|sx| {
        sx.loops
            .iter()
            .all(|l| l.segs.iter().all(|sg| matches!(sg, Seg::Line { .. })))
    });
    let side_entry = |s: forge_cam_geom::region::P2| -> Option<forge_cam_geom::region::P2> {
        let (blo, bhi) = region_box(sbox?);
        let m = r + SIDE_CLEAR;
        // q, and e a hair (1e-3) inside the box grown by r, along each of the four ways out
        let ways = [
            (
                [blo[0] - m, s.y],
                [blo[0] - r + 1e-3, s.y],
                s.x > blo[0] - r + 1e-3,
            ),
            (
                [bhi[0] + m, s.y],
                [bhi[0] + r - 1e-3, s.y],
                s.x < bhi[0] + r - 1e-3,
            ),
            (
                [s.x, blo[1] - m],
                [s.x, blo[1] - r + 1e-3],
                s.y > blo[1] - r + 1e-3,
            ),
            (
                [s.x, bhi[1] + m],
                [s.x, bhi[1] + r - 1e-3],
                s.y < bhi[1] + r - 1e-3,
            ),
        ];
        let mut best: Option<(f64, forge_cam_geom::region::P2)> = None;
        for (q, e, beyond) in ways {
            if !beyond {
                continue;
            }
            let (q, e) = (
                forge_cam_geom::region::p2(q[0], q[1]),
                forge_cam_geom::region::p2(e[0], e[1]),
            );
            let d = ((q.x - s.x) * (q.x - s.x) + (q.y - s.y) * (q.y - s.y)).sqrt();
            if d > 4.0 * r || best.is_some_and(|(bd, _)| bd <= d) {
                continue;
            }
            if point_ok(e) && link_ok(e, s) {
                best = Some((d, q));
            }
        }
        best.map(|(_, q)| q)
    };
    let fits: Vec<Vec<bool>> = passes
        .iter()
        .map(|ls| {
            ls.iter()
                .map(|l| ramp.is_some() && helix_fits(l.segs[0].start()))
                .collect()
        })
        .collect();
    // the order the passes are cut in, the same at every level, and whether each is reached
    // from the one before at depth: greedily the innermost pass that is ready (no uncut pass
    // starts inside it) and linkable at depth, else the first ready pass, entered from above
    let order = pass_order(&passes, &link_ok);
    let mut mv = Vec::new();
    let s0 = passes[order[0].0][order[0].1].segs[0].start();
    let start = [s0.x, s0.y, h.clear];
    let mut above = top;
    // one pass a level and no ramp: the next level starts where this one ended, so the tool
    // goes straight down there (the column the plunge from the retract height would take)
    // instead of up to the retract height and back
    let stay = order.len() == 1 && ramp.is_none();
    let zs = levels(top, bottom, step);
    let mut carried: Option<forge_cam_geom::region::P2> = None;
    for (zi, &z) in zs.iter().enumerate() {
        // where the tool is when it stayed down after a pass (each pass ends at its start)
        let mut down: Option<forge_cam_geom::region::P2> = None;
        for &(li, lj, link) in &order {
            let l = &passes[li][lj];
            let s = l.segs[0].start();
            // (a carried point that is not this pass's start — impossible while the passes are
            // the same at every level — goes up first, as without staying down)
            let held = carried.take();
            if let Some(p) = held.filter(|p| *p != s) {
                mv.push(PMove::Line {
                    to: [p.x, p.y, h.retract],
                    f: feed.0,
                    phase: Phase::Link,
                });
            } else if let Some(p) = held {
                mv.push(PMove::Line {
                    to: [p.x, p.y, z],
                    f: feed.1,
                    phase: Phase::Plunge,
                });
                let point = l.segs.len() == 1 && matches!(l.segs[0], Seg::Line { a, b } if a == b);
                if !point {
                    push_loop(&mut mv, &l.segs, z, feed.0);
                }
                down = Some(s);
                continue;
            }
            let linked = match down {
                Some(p) if link => {
                    if p != s {
                        mv.push(PMove::Line {
                            to: [s.x, s.y, z],
                            f: feed.0,
                            phase: Phase::Link,
                        });
                    }
                    true
                }
                Some(p) => {
                    mv.push(PMove::Line {
                        to: [p.x, p.y, h.retract],
                        f: feed.0,
                        phase: Phase::Link,
                    });
                    false
                }
                None => false,
            };
            if linked {
                // at the pass's start, at depth
            } else if let (true, Some(deg)) = (fits[li][lj], ramp) {
                // down to the level above in air (it, and this disk, were cleared there),
                // then turns of the helix at the ramp angle, then in to the pass's start
                let p = [s.x + rh, s.y];
                mv.push(PMove::Rapid {
                    to: [p[0], p[1], h.retract],
                });
                mv.push(air_down([p[0], p[1], above], above < top, feed));
                let (sa, ca) = dmath::sin_cos(deg.to_radians());
                let per_turn = std::f64::consts::TAU * rh * sa / ca;
                let turns = ((above - z) / per_turn - 1e-9).ceil().max(1.0) as usize;
                let quarters = 4 * turns;
                for k in 1..=quarters {
                    let a = std::f64::consts::FRAC_PI_2 * k as f64;
                    let (sn, cs) = dmath::sin_cos(a);
                    // the quarter points, the last exactly the start (a whole number of turns)
                    let (x, y) = if k % 4 == 0 {
                        (p[0], p[1])
                    } else {
                        (s.x + rh * cs, s.y + rh * sn)
                    };
                    let zk = above + (z - above) * k as f64 / quarters as f64;
                    mv.push(PMove::Arc {
                        to: [x, y, if k == quarters { z } else { zk }],
                        c: [s.x, s.y],
                        cw: false,
                        f: feed.1,
                    });
                }
                mv.push(PMove::Line {
                    to: [s.x, s.y, z],
                    f: feed.0,
                    phase: Phase::Cut,
                });
            } else if let Some(q) = side_entry(s) {
                // beside the stock: rapid down clear of it, the last SIDE_IN at the plunge feed,
                // then in sideways
                mv.push(PMove::Rapid {
                    to: [q.x, q.y, h.retract],
                });
                if z + SIDE_IN < h.retract {
                    mv.push(PMove::Rapid {
                        to: [q.x, q.y, z + SIDE_IN],
                    });
                }
                mv.push(PMove::Line {
                    to: [q.x, q.y, z],
                    f: feed.1,
                    phase: Phase::Plunge,
                });
                if q != s {
                    mv.push(PMove::Line {
                        to: [s.x, s.y, z],
                        f: feed.0,
                        phase: Phase::Cut,
                    });
                }
            } else {
                mv.push(PMove::Rapid {
                    to: [s.x, s.y, h.retract],
                });
                if above < top {
                    mv.push(air_down([s.x, s.y, above], true, feed));
                }
                mv.push(PMove::Line {
                    to: [s.x, s.y, z],
                    f: feed.1,
                    phase: Phase::Plunge,
                });
            }
            let point = l.segs.len() == 1 && matches!(l.segs[0], Seg::Line { a, b } if a == b);
            if !point {
                push_loop(&mut mv, &l.segs, z, feed.0);
            }
            down = Some(s);
        }
        if let Some(p) = down {
            if stay && zi + 1 < zs.len() {
                carried = Some(p);
            } else {
                mv.push(PMove::Line {
                    to: [p.x, p.y, h.retract],
                    f: feed.0,
                    phase: Phase::Link,
                });
            }
        }
        above = z;
    }
    mv.push(PMove::Rapid {
        to: [s0.x, s0.y, h.clear],
    });
    if let Some(sx) = sbox {
        mv = trim_air(&mv, start, region_box(sx), r, h.retract, feed);
    }
    Ok(OpPath {
        tool: tidx,
        start,
        moves: mv,
        rpm: 0.0,
        coolant: forge_post::Coolant::Flood,
    })
}

/// How far beyond the radius a point's tool disk keeps from the stock's box for `trim_air` to go
/// up or down there by rapid (mm): rapids are certified 0.1 mm clear of the stock.
const AIR_CLEAR: f64 = 0.6;

/// The least distance from the segment a → b to the box [lo, hi] (0 if they meet): the distance
/// to a convex set is least at an end, or where the segment is nearest a corner, or it crosses.
fn seg_box_dist(a: [f64; 2], b: [f64; 2], lo: [f64; 2], hi: [f64; 2]) -> f64 {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let ll = dx * dx + dy * dy;
    // the segment's points on the box's edge lines, inside the edge: a crossing
    for (k, v) in [(0, lo[0]), (0, hi[0]), (1, lo[1]), (1, hi[1])] {
        let (d, o) = if k == 0 { (dx, 1) } else { (dy, 0) };
        if d != 0.0 {
            let t = (v - a[k]) / d;
            if (0.0..=1.0).contains(&t) {
                let w = a[o] + t * if o == 0 { dx } else { dy };
                if w >= lo[o] && w <= hi[o] {
                    return 0.0;
                }
            }
        }
    }
    let mut best = box_dist(a[0], a[1], lo, hi).min(box_dist(b[0], b[1], lo, hi));
    for q in [[lo[0], lo[1]], [hi[0], lo[1]], [hi[0], hi[1]], [lo[0], hi[1]]] {
        if ll > 0.0 {
            let t = (((q[0] - a[0]) * dx + (q[1] - a[1]) * dy) / ll).clamp(0.0, 1.0);
            best = best.min(box_dist(a[0] + t * dx, a[1] + t * dy, lo, hi));
        }
    }
    best
}

/// The least distance from an arc (from a about c, sweep `sw` radians, + counter-clockwise) to the
/// box: at an end, at a point where the arc's normal is along an axis (nearest an edge), on the
/// ray from c to a corner (nearest the corner), or 0 where it crosses an edge.
fn arc_box_dist(a: [f64; 2], c: [f64; 2], sw: f64, lo: [f64; 2], hi: [f64; 2]) -> f64 {
    let rr = ((a[0] - c[0]).ipow(2) + (a[1] - c[1]).ipow(2)).sqrt();
    let a0 = dmath::atan2(a[1] - c[1], a[0] - c[0]);
    let tau = std::f64::consts::TAU;
    let within = |th: f64| {
        let mut d = (th - a0) * sw.signum();
        while d < 0.0 {
            d += tau;
        }
        while d >= tau {
            d -= tau;
        }
        d <= sw.abs()
    };
    let at = |th: f64| {
        let (sn, cs) = dmath::sin_cos(th);
        [c[0] + rr * cs, c[1] + rr * sn]
    };
    // crossings of the edge lines, inside the edge and the sweep
    for (k, v) in [(0, lo[0]), (0, hi[0]), (1, lo[1]), (1, hi[1])] {
        let o = 1 - k;
        let h = v - c[k];
        let q = rr * rr - h * h;
        if q < 0.0 {
            continue;
        }
        for sgn in [-1.0, 1.0] {
            let w = c[o] + sgn * q.sqrt();
            if w >= lo[o] && w <= hi[o] {
                let p = if k == 0 { [v, w] } else { [w, v] };
                if within(dmath::atan2(p[1] - c[1], p[0] - c[0])) {
                    return 0.0;
                }
            }
        }
    }
    let end = at(a0 + sw);
    let mut best = box_dist(a[0], a[1], lo, hi).min(box_dist(end[0], end[1], lo, hi));
    let mut cands: Vec<f64> = (0..4).map(|k| k as f64 * std::f64::consts::FRAC_PI_2).collect();
    for q in [[lo[0], lo[1]], [hi[0], lo[1]], [hi[0], hi[1]], [lo[0], hi[1]]] {
        cands.push(dmath::atan2(q[1] - c[1], q[0] - c[0]));
    }
    for th in cands {
        if within(th) {
            let p = at(th);
            best = best.min(box_dist(p[0], p[1], lo, hi));
        }
    }
    best
}

/// Distance from (x, y) to the box [lo, hi] (0 inside).
fn box_dist(x: f64, y: f64, lo: [f64; 2], hi: [f64; 2]) -> f64 {
    let dx = (lo[0] - x).max(0.0).max(x - hi[0]);
    let dy = (lo[1] - y).max(0.0).max(y - hi[1]);
    (dx * dx + dy * dy).sqrt()
}

/// The open region's air taken out: a run of level feed moves (cuts and links at one depth) whose
/// tool disk keeps at least r from the stock's box all along (tangent to it at most) removes
/// nothing (the stock and the part lie in the box), so it is replaced by up, across at the
/// retract height, and down, when the run is longer than that detour is worth (4r): rapid up and
/// down (the last `SIDE_IN` at the plunge feed) where the disk is `AIR_CLEAR` beyond the box,
/// else at the feed (air beside the box). The box distance is sampled every `AIR_SAMPLE` along the moves; it moves
/// at most as fast as the point, so the sampled least, less half a sample, bounds it. What the op
/// clears is unchanged: only moves that remove nothing go. A clear round a part that fills the
/// stock (rings mostly outside it, a slot between) is then left with what cuts.
fn trim_air(
    mv: &[PMove],
    start: [f64; 3],
    (lo, hi): ([f64; 2], [f64; 2]),
    r: f64,
    retract: f64,
    feed: (f64, f64),
) -> Vec<PMove> {
    // air: the disk at least r from the box (tangent to it at most: it removes nothing), less a
    // rounding allowance far under any cut
    let need = r - 1e-6;
    let rapid_ok = |p: [f64; 3]| box_dist(p[0], p[1], lo, hi) >= r + AIR_CLEAR;
    // each move: (from, to, air at depth, length)
    let mut info: Vec<([f64; 3], [f64; 3], bool, f64)> = Vec::with_capacity(mv.len());
    let mut at = start;
    // the straight level moves cut so far: one that repeats a segment already cut at its depth
    // (either way, each end within REPEAT_EPS of that segment's: the offsets that make two
    // passes of one line round apart by under a micrometre, and −0 is not +0) is air: the
    // tool's body swept those places, to a sliver far under any tolerance, and what replaces the
    // run is certified as every move is. Kept by midpoint on a grid of REPEAT_CELL, so a repeat
    // is looked for in the neighbouring cells only.
    const REPEAT_EPS: f64 = 1e-5;
    const REPEAT_CELL: f64 = 1e-3;
    let cell = |a: [f64; 3], b: [f64; 3]| {
        (
            (0.5 * (a[0] + b[0]) / REPEAT_CELL).floor() as i64,
            (0.5 * (a[1] + b[1]) / REPEAT_CELL).floor() as i64,
            a[2].to_bits(),
        )
    };
    let near =
        |p: [f64; 3], q: [f64; 3]| (p[0] - q[0]).abs() <= REPEAT_EPS && (p[1] - q[1]).abs() <= REPEAT_EPS;
    // the segments cut, by their midpoint's cell and their depth
    type Done = std::collections::BTreeMap<(i64, i64, u64), Vec<([f64; 3], [f64; 3])>>;
    let mut done = Done::new();
    let repeats = |done: &Done, a: [f64; 3], b: [f64; 3]| {
        let (i, j, z) = cell(a, b);
        (-1..=1).any(|di| {
            (-1..=1).any(|dj| {
                done.get(&(i + di, j + dj, z)).is_some_and(|v| {
                    v.iter()
                        .any(|&(p, q)| (near(a, p) && near(b, q)) || (near(a, q) && near(b, p)))
                })
            })
        })
    };
    for m in mv {
        let to = match *m {
            PMove::Rapid { to } | PMove::Line { to, .. } | PMove::Arc { to, .. } => to,
            PMove::Cycle { .. } => {
                info.push((at, at, false, 0.0));
                continue;
            }
            // a probe move is never air to trim (probing ops do not come here)
            PMove::Probe { to, back, .. } => {
                let end = if back { at } else { to };
                info.push((at, end, false, 0.0));
                at = end;
                continue;
            }
        };
        let level = to[2] == at[2];
        let (air, len) = match *m {
            PMove::Line { phase, .. } if level && matches!(phase, Phase::Cut | Phase::Link | Phase::Hop) => {
                let l = ((to[0] - at[0]).ipow(2) + (to[1] - at[1]).ipow(2)).sqrt();
                let again = at[2] == to[2] && repeats(&done, at, to);
                if phase == Phase::Cut {
                    done.entry(cell(at, to)).or_default().push((at, to));
                }
                (
                    again || seg_box_dist([at[0], at[1]], [to[0], to[1]], lo, hi) >= need,
                    l,
                )
            }
            PMove::Arc { c, cw, .. } if level => {
                let rr = ((at[0] - c[0]).ipow(2) + (at[1] - c[1]).ipow(2)).sqrt();
                let a0 = dmath::atan2(at[1] - c[1], at[0] - c[0]);
                let a1 = dmath::atan2(to[1] - c[1], to[0] - c[0]);
                let tau = std::f64::consts::TAU;
                let mut sw = a1 - a0;
                if cw {
                    while sw >= 0.0 {
                        sw -= tau;
                    }
                } else {
                    while sw <= 0.0 {
                        sw += tau;
                    }
                }
                let _ = a1;
                (arc_box_dist([at[0], at[1]], c, sw, lo, hi) >= need, sw.abs() * rr)
            }
            _ => (false, 0.0),
        };
        info.push((at, to, air, len));
        at = to;
    }
    let mut out = Vec::with_capacity(mv.len());
    let mut i = 0;
    while i < mv.len() {
        if !info[i].2 {
            out.push(mv[i]);
            i += 1;
            continue;
        }
        let mut j = i;
        let mut len = 0.0;
        while j < mv.len() && info[j].2 {
            len += info[j].3;
            j += 1;
        }
        let (a, b) = (info[i].0, info[j - 1].1);
        if len > 4.0 * r && a[2] + SIDE_IN < retract {
            // came straight down to a just before: take that descent back instead of going up
            let mut came_down = false;
            while let Some(PMove::Rapid { to } | PMove::Line { to, .. }) = out.last().copied() {
                let prev_at = out_prev(&out, start);
                if to[0] == a[0]
                    && to[1] == a[1]
                    && prev_at[0] == a[0]
                    && prev_at[1] == a[1]
                    && prev_at[2] > to[2]
                {
                    out.pop();
                    came_down = true;
                } else {
                    break;
                }
            }
            if came_down {
                let p = out_prev_end(&out, start);
                if p[2] < retract {
                    out.push(PMove::Rapid {
                        to: [p[0], p[1], retract],
                    });
                }
            }
            // up: rapid where the disk is clear of the box by the rapids' margin, else at the feed
            // (beside the box, tangent at most: air either way)
            if came_down {
            } else if rapid_ok(a) {
                out.push(PMove::Rapid {
                    to: [a[0], a[1], retract],
                });
            } else {
                out.push(PMove::Line {
                    to: [a[0], a[1], retract],
                    f: feed.0,
                    phase: Phase::Link,
                });
            }
            out.push(PMove::Rapid {
                to: [b[0], b[1], retract],
            });
            if rapid_ok(b) {
                out.push(PMove::Rapid {
                    to: [b[0], b[1], b[2] + SIDE_IN],
                });
                out.push(PMove::Line {
                    to: b,
                    f: feed.1,
                    phase: Phase::Plunge,
                });
            } else {
                out.push(PMove::Line {
                    to: b,
                    f: feed.0,
                    phase: Phase::Link,
                });
            }
        } else {
            out.extend_from_slice(&mv[i..j]);
        }
        i = j;
    }
    // a visit that goes straight down and straight back up where it came (nothing between) cuts
    // nothing it had not: both go
    loop {
        let mut k = None;
        let mut prev = start;
        for i in 0..out.len().saturating_sub(1) {
            let (a, b) = match (out[i], out[i + 1]) {
                (
                    PMove::Rapid { to: a } | PMove::Line { to: a, .. },
                    PMove::Rapid { to: b } | PMove::Line { to: b, .. },
                ) => (a, b),
                _ => {
                    prev = out_prev_end(&out[..=i], start);
                    continue;
                }
            };
            let vertical = |p: [f64; 3], q: [f64; 3]| p[0] == q[0] && p[1] == q[1];
            if vertical(prev, a) && a[2] < prev[2] && vertical(a, b) && b[2] > a[2] {
                k = Some((i, prev, b));
                break;
            }
            prev = a;
        }
        let Some((i, p, b)) = k else { break };
        // down from p to a, up to b: one vertical move from p to b (or none)
        out.remove(i + 1);
        out.remove(i);
        if b[2] > p[2] {
            out.insert(i, PMove::Rapid { to: b });
        } else if b[2] < p[2] {
            // ends lower than it began: keep the descent to there as it was taken (feed)
            out.insert(
                i,
                PMove::Line {
                    to: b,
                    f: feed.1,
                    phase: Phase::Plunge,
                },
            );
        }
    }
    // rapids one after another at one height (the ends of runs taken out above, each its own
    // way across) go straight: a → b → c at the retract height becomes a → c, as the passes'
    // own rapids between loops go (the posted rapids are certified as every move is)
    let mut merged: Vec<PMove> = Vec::with_capacity(out.len());
    let mut from: Vec<[f64; 3]> = Vec::with_capacity(out.len());
    let mut at = start;
    for m in out {
        if let PMove::Rapid { to } = m
            && let (Some(PMove::Rapid { to: p }), Some(&a)) = (merged.last().copied(), from.last())
            && a[2] == p[2]
            && p[2] == to[2]
        {
            // a → p → to, all at one height: a → to (none at all if it comes back to a)
            merged.pop();
            from.pop();
            if to != a {
                merged.push(PMove::Rapid { to });
                from.push(a);
            }
            at = to;
            continue;
        }
        let end = match m {
            PMove::Rapid { to } | PMove::Line { to, .. } | PMove::Arc { to, .. } => to,
            PMove::Probe { to, back, .. } => {
                if back {
                    at
                } else {
                    to
                }
            }
            PMove::Cycle { .. } => at,
        };
        merged.push(m);
        from.push(at);
        at = end;
    }
    merged
}

/// Where the tool is after the moves `out` (the start if none).
fn out_prev_end(out: &[PMove], start: [f64; 3]) -> [f64; 3] {
    match out.last() {
        Some(PMove::Rapid { to } | PMove::Line { to, .. } | PMove::Arc { to, .. }) => *to,
        _ => start,
    }
}

/// Where the tool is before the last of `out`.
fn out_prev(out: &[PMove], start: [f64; 3]) -> [f64; 3] {
    out_prev_end(&out[..out.len().saturating_sub(1)], start)
}

/// A loop's box from its segments' ends (arcs may bulge past it): for choosing loops only.
fn loop_box(segs: &[Seg]) -> ([f64; 2], [f64; 2]) {
    let (mut lo, mut hi) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
    let mut add = |x: f64, y: f64| {
        lo = [lo[0].min(x), lo[1].min(y)];
        hi = [hi[0].max(x), hi[1].max(y)];
    };
    for sg in segs {
        match *sg {
            Seg::Line { a, b } => {
                add(a.x, a.y);
                add(b.x, b.y);
            }
            Seg::Arc { a, b, .. } => {
                // the ends only: the box is used to choose loops to test, never as a bound
                add(a.x, a.y);
                add(b.x, b.y);
            }
        }
    }
    (lo, hi)
}

fn region_box(r: &Region) -> ([f64; 2], [f64; 2]) {
    let (mut lo, mut hi) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
    for l in &r.loops {
        let (a, b) = loop_box(&l.segs);
        lo = [lo[0].min(a[0]), lo[1].min(a[1])];
        hi = [hi[0].max(b[0]), hi[1].max(b[1])];
    }
    (lo, hi)
}

/// Whether a closed loop runs counter-clockwise (its signed area, arcs as chords): for choosing
/// which loops to test, never for a check.
/// The convex corners of each pass's outer loops rounded, from the second pass in (outermost
/// first; the first, a wall or an air ring, stays sharp): a loop L is replaced by its opening
/// (L ⊖ ρ) ⊕ ρ, which rounds exactly its convex corners to radius ρ, for the largest ρ of r,
/// r/2, r/4 such that what the rounded loop no longer sweeps of what L swept (the band within
/// r of the loop) lies in the band the pass outside it sweeps (as kept). By induction from the
/// sharp first pass, the passes together sweep all they swept before: a pocket's opening, and
/// what it claims cleared, are unchanged. A corner no ρ passes for stays sharp. (`clear` only:
/// in a pocket the outer pass is the wall's, cut last, and taking the corners' leftovers there
/// cost more than the corners saved on pocket_islands, +8.5 %.)
fn blend_corners(passes: &mut [Vec<forge_cam_geom::offset::OLoop>], r: f64) {
    use forge_cam_geom::boolean::{Op, boolean, region_of};
    // the band within r of a set of loops: (R ⊕ r) ∖ (R ⊖ r), R the region they bound
    let band = |rg: &Region| -> Option<Region> {
        let (out, _) = offset(rg, -r).ok()?;
        match offset(rg, r) {
            Ok((inn, _)) if !inn.is_empty() => boolean(&region_of(&out), &region_of(&inn), Op::Diff)
                .ok()
                .map(|b| region_of(&b)),
            Ok(_) => Some(region_of(&out)),
            Err(_) => None,
        }
    };
    for k in 1..passes.len() {
        let Some(prev) = band(&region_of(&passes[k - 1])) else {
            continue;
        };
        for li in 0..passes[k].len() {
            if !loop_ccw_approx(&passes[k][li].segs) {
                continue;
            }
            let lr = region_of(std::slice::from_ref(&passes[k][li]));
            // L ⊕ r: what the loop's band reaches out to (its inner edge, L ⊖ r, is the opening's
            // too: ((L ⊖ ρ) ⊕ ρ) ⊖ r = L ⊖ r for ρ ≤ r)
            let Ok((grown, _)) = offset(&lr, -r) else {
                continue;
            };
            let grown = region_of(&grown);
            for rho in [r, 0.5 * r, 0.25 * r] {
                let Ok((inner, _)) = offset(&lr, rho) else {
                    continue;
                };
                if inner.is_empty() {
                    continue;
                }
                let Ok((opened, _)) = offset(&region_of(&inner), -rho) else {
                    continue;
                };
                if opened.len() != 1 {
                    continue;
                }
                let Ok((og, _)) = offset(&region_of(&opened), -r) else {
                    continue;
                };
                // L ⊕ r within (L' ⊕ r) ∪ (the outer pass's band): what the rounding gives up,
                // the outer pass sweeps
                let left = boolean(&region_of(&og), &prev, Op::Union)
                    .and_then(|u| boolean(&grown, &region_of(&u), Op::Diff));
                if matches!(left, Ok(d) if d.is_empty()) {
                    passes[k][li] = opened.into_iter().next().unwrap();
                    break;
                }
            }
        }
    }
}

fn loop_ccw_approx(segs: &[Seg]) -> bool {
    let mut pts: Vec<(f64, f64)> = Vec::new();
    for sg in segs {
        match *sg {
            Seg::Line { a, .. } => pts.push((a.x, a.y)),
            Seg::Arc { a, b, c, ccw } => {
                pts.push((a.x, a.y));
                // the arc's middle, so a half or whole turn counts
                let a0 = dmath::atan2(a.y - c.y, a.x - c.x);
                let a1 = dmath::atan2(b.y - c.y, b.x - c.x);
                let tau = std::f64::consts::TAU;
                let mut sw = a1 - a0;
                if ccw {
                    while sw <= 0.0 {
                        sw += tau;
                    }
                } else {
                    while sw >= 0.0 {
                        sw -= tau;
                    }
                }
                let r = ((a.x - c.x) * (a.x - c.x) + (a.y - c.y) * (a.y - c.y)).sqrt();
                for q in 1..4 {
                    let (sn, cs) = dmath::sin_cos(a0 + sw * q as f64 / 4.0);
                    pts.push((c.x + r * cs, c.y + r * sn));
                }
            }
        }
    }
    let n = pts.len();
    let mut area = 0.0;
    for i in 0..n {
        let (x0, y0) = pts[i];
        let (x1, y1) = pts[(i + 1) % n];
        area += x0 * y1 - x1 * y0;
    }
    area > 0.0
}

/// Whether q is inside a closed loop (even–odd, arcs as 32 chords a turn): for ordering passes
/// only, never for a check.
fn inside_loop_approx(segs: &[Seg], q: forge_cam_geom::region::P2) -> bool {
    let mut pts: Vec<(f64, f64)> = Vec::new();
    for sg in segs {
        match *sg {
            Seg::Line { a, .. } => pts.push((a.x, a.y)),
            Seg::Arc { a, b, c, ccw } => {
                let r = ((a.x - c.x) * (a.x - c.x) + (a.y - c.y) * (a.y - c.y)).sqrt();
                let a0 = dmath::atan2(a.y - c.y, a.x - c.x);
                let a1 = dmath::atan2(b.y - c.y, b.x - c.x);
                let tau = std::f64::consts::TAU;
                let mut sw = a1 - a0;
                if ccw {
                    while sw <= 0.0 {
                        sw += tau;
                    }
                } else {
                    while sw >= 0.0 {
                        sw -= tau;
                    }
                }
                let n = ((sw.abs() / tau * 32.0).ceil() as usize).max(1);
                for k in 0..n {
                    let (sn, cs) = dmath::sin_cos(a0 + sw * k as f64 / n as f64);
                    pts.push((c.x + r * cs, c.y + r * sn));
                }
            }
        }
    }
    let mut inside = false;
    let n = pts.len();
    for i in 0..n {
        let (x0, y0) = pts[i];
        let (x1, y1) = pts[(i + 1) % n];
        if (y0 > q.y) != (y1 > q.y) && q.x < x0 + (q.y - y0) * (x1 - x0) / (y1 - y0) {
            inside = !inside;
        }
    }
    inside
}

/// The order of a pocket's passes (innermost first as given): each step the innermost ready
/// pass (no uncut pass starts inside it) linkable at depth from where the last ended (nearest
/// among equals), else the first ready pass. (ring, loop, reached at depth).
fn pass_order(
    passes: &[Vec<forge_cam_geom::offset::OLoop>],
    link_ok: &dyn Fn(forge_cam_geom::region::P2, forge_cam_geom::region::P2) -> bool,
) -> Vec<(usize, usize, bool)> {
    let all: Vec<(usize, usize)> = passes
        .iter()
        .enumerate()
        .flat_map(|(i, ls)| (0..ls.len()).map(move |j| (i, j)))
        .collect();
    let start = |(i, j): (usize, usize)| passes[i][j].segs[0].start();
    // inner[k]: the passes of smaller ring index starting inside pass k
    let inner: Vec<Vec<usize>> = all
        .iter()
        .map(|&(i, j)| {
            all.iter()
                .enumerate()
                .filter(|&(_, &(i2, _))| i2 < i)
                .filter(|&(_, &o)| inside_loop_approx(&passes[i][j].segs, start(o)))
                .map(|(k, _)| k)
                .collect()
        })
        .collect();
    let mut done = vec![false; all.len()];
    let mut order = Vec::with_capacity(all.len());
    let mut at: Option<forge_cam_geom::region::P2> = None;
    while order.len() < all.len() {
        let ready = |k: usize| !done[k] && inner[k].iter().all(|&m| done[m]);
        let mut pick: Option<(usize, bool)> = None;
        if let Some(p) = at {
            let mut best: Option<(usize, usize, f64)> = None;
            for (k, &o) in all.iter().enumerate() {
                if !ready(k) {
                    continue;
                }
                let s = start(o);
                let d = (s.x - p.x) * (s.x - p.x) + (s.y - p.y) * (s.y - p.y);
                let better = match best {
                    None => true,
                    Some((_, bi, bd)) => o.0 < bi || (o.0 == bi && d < bd),
                };
                if better && (s == p || link_ok(p, s)) {
                    best = Some((k, o.0, d));
                }
            }
            pick = best.map(|(k, _, _)| (k, true));
        }
        let (k, linked) = pick.unwrap_or_else(|| ((0..all.len()).find(|&k| ready(k)).unwrap_or(0), false));
        done[k] = true;
        order.push((all[k].0, all[k].1, linked));
        at = Some(start(all[k]));
    }
    order
}

/// Facing: zig-zag passes across the stock's top region from `top` down to `z`, the tool
/// overhanging the stock by its radius each side.
/// `sp.bottom` is the faced height.
pub fn facing(st: &Stock, c: Cut, sp: Span) -> OpPath {
    let Cut {
        tool, tidx, h, feed, ..
    } = c;
    let Span { top, bottom: z, step } = sp;
    let d = tool.tool.dc;
    let over = 0.7 * d;
    let (x0, x1) = (st.min[0] - 0.5 * d - 1.0, st.max[0] + 0.5 * d + 1.0);
    let (y0, y1) = (st.min[1], st.max[1]);
    let n = (((y1 - y0) / over).ceil() as usize).max(1);
    let mut mv = Vec::new();
    let start = [x0, y0, h.clear];
    for zl in levels(top, z, step) {
        mv.push(PMove::Rapid {
            to: [x0, y0, h.retract],
        });
        mv.push(PMove::Line {
            to: [x0, y0, zl],
            f: feed.1,
            phase: Phase::Plunge,
        });
        for i in 0..=n {
            let y = y0 + (y1 - y0) * i as f64 / n as f64;
            let (xa, xb) = if i % 2 == 0 { (x0, x1) } else { (x1, x0) };
            if i > 0 {
                // the turn between passes: a half circle through the air beyond the stock (the
                // tool's edge further out than at the pass's end, at least 1 mm clear), not two
                // right-angle corners, each a stop
                let yp = y0 + (y1 - y0) * (i - 1) as f64 / n as f64;
                mv.push(PMove::Arc {
                    to: [xa, y, zl],
                    c: [xa, 0.5 * (yp + y)],
                    // out past x1 (counter-clockwise from below) or past x0 (clockwise)
                    cw: xa == x0,
                    f: feed.0,
                });
            }
            mv.push(PMove::Line {
                to: [xb, y, zl],
                f: feed.0,
                phase: Phase::Cut,
            });
        }
        let last = if n.is_multiple_of(2) { x1 } else { x0 };
        mv.push(PMove::Line {
            to: [last, y1, h.retract],
            f: feed.0,
            phase: Phase::Link,
        });
        mv.push(PMove::Rapid {
            to: [x0, y0, h.retract],
        });
    }
    mv.push(PMove::Rapid {
        to: [x0, y0, h.clear],
    });
    OpPath {
        tool: tidx,
        start,
        moves: mv,
        rpm: 0.0,
        coolant: forge_post::Coolant::Flood,
    }
}

/// A canned cycle at each place (drilling straight down, along −z of the part).
/// The cycle's feed is `c.feed.0`.
pub fn holes(
    places: &[[f64; 3]],
    kind: forge_post::CycleKind,
    c: Cut,
    depth_below_mouth: f64,
    q: f64,
) -> OpPath {
    let Cut {
        tool, tidx, h, feed, ..
    } = c;
    let f = feed.0;
    let mut mv = Vec::new();
    let start = [places[0][0], places[0][1], h.clear];
    for p in places {
        // the tip's depth: the wall's depth plus the point's length for drills
        let tip = match tool.tool.kind {
            forge_tooling::Kind::Drill => 0.5 * tool.tool.dc / (0.5 * tool.tool.angle).to_radians_tan(),
            _ => 0.0,
        };
        mv.push(PMove::Rapid {
            to: [p[0], p[1], h.clear],
        });
        mv.push(PMove::Cycle {
            kind,
            holes: [p[0], p[1]],
            z: p[2] - depth_below_mouth - tip,
            r: p[2] + 2.0,
            clear: h.clear,
            q,
            dwell: 0.0,
            f,
        });
    }
    OpPath {
        tool: tidx,
        start,
        moves: mv,
        rpm: 0.0,
        coolant: forge_post::Coolant::Flood,
    }
}

trait TanDeg {
    fn to_radians_tan(self) -> f64;
}
impl TanDeg for f64 {
    fn to_radians_tan(self) -> f64 {
        let r = self.to_radians();
        dmath::sin(r) / dmath::cos(r)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use forge_cam_geom::check::Surf;
    use forge_cam_geom::drop::{Column, Gap, gap_move};
    use forge_cam_geom::ival::Ival;
    use forge_cam_geom::tool::{Cutter, assemble};

    /// `arc_by_chords` keeps the chords' sagitta: a long shallow arc over a horizontal
    /// cylinder's ridge whose one chord is clear of the ridge (by about 0.015) while the arc
    /// itself dips into it (by about 0.015) is not cleared. With the sagitta dropped from the
    /// closed form's limit, or the column not grown by it, the chord alone would clear it.
    #[test]
    fn arc_by_chords_keeps_the_sagitta() {
        let body = assemble(&Cutter::Ball { d: 6.0 }, 18.0, 6.0, 24.0, None)
            .unwrap()
            .bodies[0]
            .clone();
        let col = Column::of(&body).unwrap();
        let f = Face::new(
            Surf::Cyl {
                o: [0.0, 0.0, -5.0],
                x: [0.0, 1.0, 0.0],
                y: [0.0, 0.0, 1.0],
                ax: [1.0, 0.0, 0.0],
                r: 5.0,
            },
            Ival::new(-1.0, 1.0),
            Ival::new(-20.0, 20.0),
            None,
            0.0,
            1,
        );
        // the ball's centre must stay 8 from the cylinder's axis (y, z) = (0, -5); the arc, of
        // radius 20 about (0, 21), comes to y = 1 at its middle and its chord to y = 21 - 20 cos φ
        let phi: f64 = 0.15;
        let y_chord = 21.0 - 20.0 * forge_math::dmath::cos(phi);
        // the centre's height over the axis where the clearance is 0 halfway between them
        let ym = 0.5 * (1.0 + y_chord);
        let zc = (64.0 - ym * ym).sqrt();
        let clear_at = |y: f64| (y * y + zc * zc).sqrt() - 8.0;
        assert!(
            clear_at(1.0) < -1e-3 && clear_at(y_chord) > 1e-3,
            "{} {}",
            clear_at(1.0),
            clear_at(y_chord)
        );
        let th = forge_math::dmath::sin(0.5 * phi) / forge_math::dmath::cos(0.5 * phi);
        let m = Move::Arc {
            c: [0.0, 21.0, zc - 5.0 - 3.0],
            x: [0.0, -1.0, 0.0],
            y: [1.0, 0.0, 0.0],
            r: 20.0,
            t0: -th,
            t1: th,
        };
        // one chord (the sagitta bound r h²/2 with h = 2 tan(φ/2) is within tol/8 at tol 2)
        assert!(arc_by_chords(&col, &body, &f, &m, 0.0, 2.0).is_none());
        // and the chord alone, as a line, is clear at the limit: only the sagitta refuses the arc
        let ch = Move::Line {
            a: [-20.0 * forge_math::dmath::sin(phi), y_chord, zc - 8.0],
            b: [20.0 * forge_math::dmath::sin(phi), y_chord, zc - 8.0],
        };
        let by_form = matches!(
            forge_cam_geom::contact::clear(&body, &f, &ch, 0.0),
            Some(Verdict::Clear { .. })
        );
        let by_col = matches!(gap_move(&col, &f, &ch, 0.0, 0.002, 200_000).0, Gap::Clear { .. });
        assert!(by_form || by_col, "the chord itself should be clear at the limit");
    }

    /// The column route's arc fallback (`arc_by_chords`): where it clears a level arc, the
    /// column's own search on the whole arc never finds it over the bound; an arc moved into
    /// the face is not cleared.
    #[test]
    fn an_arc_cleared_by_its_chords_is_never_over_by_the_search() {
        let body = assemble(&Cutter::Ball { d: 6.0 }, 18.0, 6.0, 24.0, None)
            .unwrap()
            .bodies[0]
            .clone();
        let col = Column::of(&body).unwrap();
        let mut seed = 0x853c49e6748fea9bu64;
        let mut rnd = || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed >> 11) as f64 / (1u64 << 53) as f64
        };
        let (mut cleared, mut k) = (0, 0);
        while k < 60 {
            let rc = 3.0 + rnd() * 8.0;
            let f = Face::new(
                Surf::Cyl {
                    o: [0.0, 0.0, -5.0],
                    x: [0.0, 1.0, 0.0],
                    y: [0.0, 0.0, 1.0],
                    ax: [1.0, 0.0, 0.0],
                    r: rc,
                },
                Ival::new(-1.0, 1.0),
                Ival::new(-20.0, 20.0),
                None,
                0.0,
                1,
            );
            let (ux, uy) = (rnd() - 0.5, rnd() - 0.5);
            let l = (ux * ux + uy * uy).sqrt().max(1e-3);
            let (cs, sn) = (ux / l, uy / l);
            // a tip height from just over the cylinder's top to well above it
            let z = -5.0 + rc + rnd() * 3.0 - 0.2;
            let m = Move::Arc {
                c: [rnd() * 16.0 - 8.0, rnd() * 16.0 - 8.0, z],
                x: [cs, sn, 0.0],
                y: [-sn, cs, 0.0],
                r: 0.5 + rnd() * 8.0,
                t0: -rnd() * 0.9,
                t1: rnd() * 0.9,
            };
            if let Some(lower) = arc_by_chords(&col, &body, &f, &m, -0.01, 0.01) {
                assert!(lower >= -0.01 - 1e-9, "k={k}: cleared below the limit: {lower}");
                let (g, _) = gap_move(&col, &f, &m, lower - 1e-6, 0.002, 200_000);
                assert!(
                    !matches!(g, Gap::Over { .. }),
                    "k={k}: chords clear at {lower}, the search is over: {g:?}"
                );
                cleared += 1;
            }
            k += 1;
        }
        assert!(cleared > 10, "{cleared}");
        // straight through the cylinder's top: never cleared
        let f = Face::new(
            Surf::Cyl {
                o: [0.0, 0.0, -5.0],
                x: [0.0, 1.0, 0.0],
                y: [0.0, 0.0, 1.0],
                ax: [1.0, 0.0, 0.0],
                r: 5.0,
            },
            Ival::new(-1.0, 1.0),
            Ival::new(-20.0, 20.0),
            None,
            0.0,
            1,
        );
        let m = Move::Arc {
            c: [0.0, 0.0, -0.5],
            x: [1.0, 0.0, 0.0],
            y: [0.0, 1.0, 0.0],
            r: 4.0,
            t0: -0.8,
            t1: 0.8,
        };
        assert!(arc_by_chords(&col, &body, &f, &m, -0.01, 0.01).is_none());
        // non-finite data: never cleared (a NaN tolerance once made no chords and a Clear)
        let clear = Move::Arc {
            c: [0.0, 0.0, 20.0],
            x: [1.0, 0.0, 0.0],
            y: [0.0, 1.0, 0.0],
            r: 4.0,
            t0: -0.8,
            t1: 0.8,
        };
        assert!(arc_by_chords(&col, &body, &f, &clear, -0.01, 0.01).is_some());
        for bad in [f64::NAN, f64::INFINITY, -1.0, 0.0] {
            assert!(
                arc_by_chords(&col, &body, &f, &clear, -0.01, bad).is_none(),
                "tol {bad}"
            );
        }
        for bad in [f64::NAN, f64::INFINITY] {
            assert!(
                arc_by_chords(&col, &body, &f, &clear, bad, 0.01).is_none(),
                "limit {bad}"
            );
        }
    }

    /// trim_air: a slot exactly one tool wide between two islands is one centre line that each
    /// island's offset loop runs, one each way (rptu1's nut). The second pass, its ends off the
    /// first's by a fraction of a micrometre and at −0 where the first is at +0, removes nothing:
    /// it goes (up, across, down), and the rapids that leaves at one height go straight.
    #[test]
    fn a_line_cut_again_the_other_way_is_air_and_rapids_go_straight() {
        let (z, r, retract) = (-4.0, 3.0, 3.0);
        let lo = [0.0, 0.0];
        let hi = [80.0, 80.0];
        let cut = |to: [f64; 3]| PMove::Line {
            to,
            f: 400.0,
            phase: Phase::Cut,
        };
        let start = [80.0, 40.0, retract];
        let mv = vec![
            PMove::Line {
                to: [80.0, 40.0, z],
                f: 100.0,
                phase: Phase::Plunge,
            },
            cut([0.0, 40.0 + 4.5e-8, z]),
            // up, across and down: the start of the next island's loop
            PMove::Line {
                to: [0.0, 40.0, retract],
                f: 400.0,
                phase: Phase::Link,
            },
            PMove::Rapid {
                to: [-20.0, 60.0, retract],
            },
            PMove::Rapid {
                to: [-6e-7, 40.0 - 4.5e-8, retract],
            },
            PMove::Line {
                to: [-6e-7, 40.0 - 4.5e-8, z],
                f: 100.0,
                phase: Phase::Plunge,
            },
            // the same line the other way
            cut([80.0, -0.0 + 40.0 - 4.5e-8, z]),
        ];
        let out = trim_air(&mv, start, (lo, hi), r, retract, (400.0, 100.0));
        let mut at = start;
        let mut cuts = 0;
        let mut last_rapid_z: Option<f64> = None;
        for m in &out {
            let to = match *m {
                PMove::Rapid { to } | PMove::Line { to, .. } | PMove::Arc { to, .. } => to,
                _ => continue,
            };
            if let PMove::Line {
                phase: Phase::Cut, ..
            } = *m
                && to[2] == at[2]
                && to[2] == z
            {
                cuts += 1;
                assert!(
                    to[0] < at[0],
                    "the slot cut again, from {at:?} to {to:?}: {out:?}"
                );
            }
            if let PMove::Rapid { .. } = *m {
                assert!(
                    !(last_rapid_z == Some(to[2]) && at[2] == to[2]),
                    "two rapids one after another at z {}: {out:?}",
                    to[2]
                );
                last_rapid_z = Some(to[2]);
            } else {
                last_rapid_z = None;
            }
            at = to;
        }
        assert_eq!(cuts, 1, "{out:?}");
    }
}
