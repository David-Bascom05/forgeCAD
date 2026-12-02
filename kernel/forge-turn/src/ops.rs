//! The lathe setup and its ops.
//!
//! Every op is a path of the tool's reference point (the nose centre; a blade's left corner
//! centre; a drill's tip) in the (ρ, z) half-plane: rapids, feeds, arcs and thread passes. The
//! finishing path is the exact nose-radius compensation: the boundary of H ⊕ B_{r_ε + leave},
//! the exact offset of the half-profile (forge-cam-geom's offset, its vertices on a 2^-32 grid),
//! so the nose disc rolls on the part exactly; the program states the imaginary tip (G40), the
//! nose centre plus the tool's fixed tip vector, so the control adds nothing of its own.
//!
//! `certify` checks every move of every op, as posted (the quantised program read back), with
//! check.rs: the cutter's bodies against the part grown by the op's leave (G1), every body against
//! the chuck by the fixture clearance (G2), every body on a rapid and the non-cutting bodies on
//! every move against the in-process stock (G3), each axis position against the machine's
//! travel (G5). The stock is the bar less what each cut provably cleared (convex polygons inside
//! the cutter's outline swept along each piece of at most SUB of the cut): a superset of the true
//! stock, so a clearance from it is sound. The bodies that trail the cutter are checked piece by
//! piece against the stock as the pieces before left it. At the end, the leftover (G4): the final stock less the part grown by tol, exactly,
//! each region listed.
use crate::check::{self, Move, Obstacle, Verdict};
use crate::insert::{Body, Kind, TurnTool, tan};
use crate::machine::{Lathe, Place};
use crate::profile::{HalfProfile, poly, rect};
use forge_cam_geom::boolean::{self, Op};
use forge_cam_geom::ival::Ival;
use forge_cam_geom::offset::offset;
use forge_cam_geom::region::{Loop, Region, Seg};
use forge_math::dmath;
use forge_math::ipow::Powi as _;

/// The work holding: a three-jaw chuck's envelope as it turns (a region of revolution).
#[derive(Clone, Debug, PartialEq)]
pub struct Chuck {
    /// The jaws' face (their +z end), in part coordinates.
    pub z_face: f64,
    /// How far the jaws grip along the bar (−z from the face).
    pub grip: f64,
    /// The jaws stand this far out from the bar's surface.
    pub jaw_height: f64,
    /// The chuck body: radius, and length behind the jaws.
    pub body_r: f64,
    pub body_len: f64,
}

/// A lathe setup: the part's half-profile, the bar, the chuck and the clearances.
#[derive(Debug)]
pub struct Setup {
    pub part: HalfProfile,
    /// The bar's radius, its front face (z), the chuck.
    pub bar_r: f64,
    pub bar_front: f64,
    pub chuck: Chuck,
    /// The fixture clearance (G2), the holder clearance (non-cutting bodies from part and stock),
    /// the rapid clearance (every body from the stock on a rapid), the gouge tolerance.
    pub fixture_clearance: f64,
    pub holder_clearance: f64,
    pub rapid_clearance: f64,
    pub tol: f64,
    /// The lathe (CAM-MACHINE's definition, machine.rs) and where the work and the tools sit on
    /// it: G5 is checked in full when both are given, by spans only when the place is not.
    pub machine: Option<Lathe>,
    pub place: Option<Place>,
    /// Other workholding as it turns (a tailstock's centre and quill, a steady rest's jaws): each
    /// a named envelope of revolution, its half-profile in (ρ, z) in the part's frame. Checked as
    /// the chuck is (G2: every body keeps the fixture clearance from it, on every move).
    pub fixtures: Vec<(String, Region)>,
    /// A second operation's stock as it starts (`lathe_setup(.., from:)`): what the first left,
    /// turned end for end into this setup's frame, in place of the bar. None: the bar.
    pub start: Option<Region>,
    /// The radius the jaws grip, where it is not the bar's (a second operation gripping a turned
    /// diameter).
    pub grip_r: Option<f64>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum SetupError {
    Bad(String),
}

impl Setup {
    /// The chuck's envelope: its body and the jaws round the bar.
    pub fn chuck_region(&self) -> Region {
        let c = &self.chuck;
        let zb1 = c.z_face - c.grip;
        let zb0 = zb1 - c.body_len;
        let gr = self.grip_r.unwrap_or(self.bar_r);
        let rj = gr + c.jaw_height;
        Region {
            loops: vec![poly(&[
                [0.0, zb0],
                [c.body_r.max(rj), zb0],
                [c.body_r.max(rj), zb1],
                [rj, zb1],
                [rj, c.z_face],
                [gr, c.z_face],
                [gr, zb1],
                [0.0, zb1],
            ])],
        }
    }

    /// The bar as loaded: from the jaws' back to its front face.
    pub fn bar(&self) -> Region {
        if let Some(r) = &self.start {
            return r.clone();
        }
        Region {
            loops: vec![rect(
                0.0,
                self.chuck.z_face - self.chuck.grip,
                self.bar_r,
                self.bar_front,
            )],
        }
    }

    pub fn check(&self) -> Result<(), SetupError> {
        // the limits: a negative clearance or tolerance (or a NaN, which passes every
        // comparison) would let a collision through as slack; none is used
        for (what, v) in [
            ("fixture clearance", self.fixture_clearance),
            ("holder clearance", self.holder_clearance),
            ("rapid clearance", self.rapid_clearance),
            ("tolerance", self.tol),
        ] {
            if !(v.is_finite() && v >= 0.0) {
                return Err(SetupError::Bad(format!(
                    "the {what} is {v}: a finite length of at least 0 mm"
                )));
            }
        }
        // the bar (a NaN radius passes the comparisons below)
        if !(self.bar_r.is_finite() && self.bar_r > 0.0 && self.bar_front.is_finite()) {
            return Err(SetupError::Bad(format!(
                "the bar (radius {}, front {}): a finite radius over 0 and a finite front",
                self.bar_r, self.bar_front
            )));
        }
        let hb = self.part.bbox;
        if hb[2] > self.bar_r {
            return Err(SetupError::Bad(format!(
                "the part (radius {}) is larger than the bar (radius {})",
                hb[2], self.bar_r
            )));
        }
        if hb[3] > self.bar_front {
            return Err(SetupError::Bad("the part stands past the bar's front".into()));
        }
        if let Some(st) = &self.start {
            // a second operation holds the part itself: in the jaws, never behind them
            self.check_grip(st)?;
            let back = self.chuck.z_face - self.chuck.grip;
            if hb[1] < back {
                return Err(SetupError::Bad(format!(
                    "the part reaches z = {} behind the jaws (their back at {back}): grip less of it, or set the jaws' face further out",
                    hb[1]
                )));
            }
            return Ok(());
        }
        if hb[1] < self.chuck.z_face + self.fixture_clearance {
            return Err(SetupError::Bad(format!(
                "the part reaches z = {} but the jaws' face is at {}: pull the bar out to at least {} past the jaws",
                hb[1], self.chuck.z_face, self.fixture_clearance
            )));
        }
        Ok(())
    }
}

impl Setup {
    /// A second operation's grip: the jaws hold a diameter already turned. In the gripped band
    /// (from the jaws' face back by the grip), the stock is the part to within the tolerance and
    /// no wider than the jaws' radius: a grip on stock not yet turned is refused, said where.
    fn check_grip(&self, st: &Region) -> Result<(), SetupError> {
        let c = &self.chuck;
        let gr = self.grip_r.unwrap_or(self.bar_r);
        let (z0, z1) = (c.z_face - c.grip, c.z_face);
        let band = Region {
            loops: vec![rect(0.0, z0, self.bar_r + 1.0, z1)],
        };
        let bad = |e| SetupError::Bad(format!("the grip: {e:?}"));
        let held = boolean::region_of(&boolean::boolean(st, &band, Op::Inter).map_err(bad)?);
        if held.loops.is_empty() {
            return Err(SetupError::Bad(format!(
                "the jaws grip nothing: no stock between z = {z0} and {z1}"
            )));
        }
        // stock past the jaws' radius, or past the part grown by the tolerance
        let wide = Region {
            loops: vec![rect(gr, z0 - 1.0, self.bar_r + 2.0, z1 + 1.0)],
        };
        let (grown, _) = offset(&self.part.region, -self.tol).map_err(bad)?;
        for (what, keep) in [
            ("wider than the jaws' grip", wide),
            ("not turned yet", boolean::region_of(&grown)),
        ] {
            let out = if what.starts_with("wider") {
                boolean::boolean(&held, &keep, Op::Inter).map_err(bad)?
            } else {
                boolean::boolean(&held, &keep, Op::Diff).map_err(bad)?
            };
            if let Some(l) = out.first() {
                let q = l.segs[0].start();
                return Err(SetupError::Bad(format!(
                    "the jaws grip stock {what} (at radius {:.3}, z = {:.3}): grip a turned diameter, or turn it in the first operation",
                    q.x, q.y
                )));
            }
        }
        Ok(())
    }
}

/// A segment's box ([ρ, z] low and high): a line's ends, an arc's whole circle (a superset).
pub fn seg_box(sg: &Seg) -> ([f64; 2], [f64; 2]) {
    let (a, b) = (sg.start(), sg.end());
    let mut lo = [a.x.min(b.x), a.y.min(b.y)];
    let mut hi = [a.x.max(b.x), a.y.max(b.y)];
    if let Seg::Arc { c, .. } = *sg {
        let r = Ival::pt(a.x)
            .sub(Ival::pt(c.x))
            .sqr()
            .add(Ival::pt(a.y).sub(Ival::pt(c.y)).sqr())
            .sqrt()
            .hi;
        lo = [
            lo[0].min(Ival::pt(c.x).sub(Ival::pt(r)).lo),
            lo[1].min(Ival::pt(c.y).sub(Ival::pt(r)).lo),
        ];
        hi = [
            hi[0].max(Ival::pt(c.x).add(Ival::pt(r)).hi),
            hi[1].max(Ival::pt(c.y).add(Ival::pt(r)).hi),
        ];
    }
    (lo, hi)
}

/// One step of a path (positions of the reference point).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Step {
    Rapid([f64; 2]),
    Feed([f64; 2]),
    /// An arc to `to` about `c`, counter-clockwise in (ρ, z) when `ccw`.
    Arc {
        to: [f64; 2],
        c: [f64; 2],
        ccw: bool,
    },
    /// A thread pass to `to` at `pitch` per revolution.
    Thread {
        to: [f64; 2],
        pitch: f64,
    },
}

impl Step {
    pub fn to(&self) -> [f64; 2] {
        match *self {
            Step::Rapid(p) | Step::Feed(p) => p,
            Step::Arc { to, .. } | Step::Thread { to, .. } => to,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Spindle {
    /// Constant surface speed (m/min), with a top speed.
    Css {
        vc: f64,
        max_rpm: f64,
    },
    Rpm(f64),
}

/// An op's path, ready to certify and post.
#[derive(Clone, Debug, PartialEq)]
pub struct OpPath {
    pub name: String,
    pub tool: TurnTool,
    /// The turret station (and offset number).
    pub t: u32,
    pub spindle: Spindle,
    /// Feed per revolution.
    pub f: f64,
    /// The part's leave for this op (G1 holds the cutter that far from the part).
    pub leave: f64,
    pub start: [f64; 2],
    pub steps: Vec<Step>,
    /// A declared removal (a thread's band): the part as this op is held to is P ∖ Δ.
    pub removal: Option<Region>,
    /// The op's coolant (`coolant:` on the op), posted after its spindle; None: none written.
    pub coolant: Option<forge_post::Coolant>,
    /// A live op (forge_turn::live): its own moves, posted after `start` with the spindle at C;
    /// `steps` is then empty and `tool` the live tool's section.
    pub live: Option<crate::live::Live>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum OpError {
    Tool(String),
    Geometry(String),
}

/// How far ahead of the stock a pass starts.
pub const APPROACH: f64 = 1.0;
/// A pass's retract, at 45° away from the cut.
pub const RETRACT: f64 = 0.5;

/// The G50 top speed when none is asked: the machine's turning spindle's ceiling, or, with no
/// machine, a generic 3000 rpm.
pub const DEFAULT_MAX_RPM: f64 = 3000.0;

fn top_rpm(s: &Setup) -> f64 {
    s.machine
        .as_ref()
        .and_then(|m| m.rpm)
        .map_or(DEFAULT_MAX_RPM, |r| r[1])
}

fn css(s: &Setup, t: &TurnTool) -> Spindle {
    Spindle::Css {
        vc: t.vc,
        max_rpm: top_rpm(s),
    }
}

/// Facing: passes of depth ≤ ap from the bar's front down to z_face, the nose from outside the
/// bar to the centre line (its centre on ρ = 0).
pub fn face(s: &Setup, tool: &TurnTool, t: u32, z_face: f64, ap: f64) -> Result<OpPath, OpError> {
    if tool.kind != Kind::Turn {
        return Err(OpError::Tool(format!(
            "facing needs a turning tool, not `{}`",
            tool.id
        )));
    }
    if tool.left {
        return Err(OpError::Tool(format!(
            "`{}` is a left-hand tool: it feeds +z (finish_up), not toward the chuck",
            tool.id
        )));
    }
    if !(z_face < s.bar_front) {
        return Err(OpError::Geometry(
            "nothing to face: the face is at or past the bar's front".into(),
        ));
    }
    let re = tool.re;
    let x_out = s.bar_r + APPROACH + re;
    let n = ((s.bar_front - z_face) / ap).ceil().max(1.0) as usize;
    let start = [x_out, s.bar_front + APPROACH + re];
    let mut steps = vec![Step::Rapid(start)];
    for k in 1..=n {
        let z = if k == n {
            z_face
        } else {
            s.bar_front - (s.bar_front - z_face) * k as f64 / n as f64
        };
        let zc = z + re;
        steps.push(Step::Rapid([x_out, zc]));
        steps.push(Step::Feed([0.0, zc]));
        steps.push(Step::Feed([RETRACT, zc + RETRACT]));
        steps.push(Step::Rapid([x_out, zc + RETRACT]));
    }
    steps.push(Step::Rapid(start));
    Ok(OpPath {
        name: format!("face to z = {z_face}"),
        tool: tool.clone(),
        t,
        spindle: css(s, tool),
        f: tool.f,
        leave: 0.0,
        start,
        steps,
        removal: None,
        coolant: None,
        live: None,
    })
}

/// The loop of the offset H ⊕ B_d with the largest area (the outer boundary), counter-clockwise.
fn grown(s: &Setup, d: f64) -> Result<Loop, OpError> {
    let (loops, _) = offset(&s.part.region, -d).map_err(|e| OpError::Geometry(format!("offset: {e:?}")))?;
    let mut best: Option<(f64, Loop)> = None;
    for l in loops {
        let lp = Loop { segs: l.segs };
        let a = crate::profile::area2(&lp);
        if best.as_ref().is_none_or(|(b, _)| a.abs() > *b) {
            best = Some((a.abs(), lp));
        }
    }
    let (_, lp) = best.ok_or(OpError::Geometry("the grown part is empty".into()))?;
    Ok(if crate::profile::area2(&lp) < 0.0 {
        lp.reversed()
    } else {
        lp
    })
}

/// The left end of the grown part's front cap: its horizontal line above the part's top (the front
/// face grown by d). On a hollow part it is where the front face's inner edge is grown to: an OD
/// op starts there, an inside op stays left of it. None when the front has no flat face.
fn cap_left(c: &Loop, top: f64) -> Option<f64> {
    c.segs
        .iter()
        .filter_map(|sg| match *sg {
            Seg::Line { a, b } if a.y == b.y && a.y > top => Some(a.x.min(b.x)),
            _ => None,
        })
        .fold(None, |m: Option<f64>, x| Some(m.map_or(x, |m| m.min(x))))
}

/// The heights where the vertical line ρ = x meets a piece (f64; the checker certifies).
fn meet_vertical(s: &Seg, x: f64, out: &mut Vec<f64>) {
    match *s {
        Seg::Line { a, b } => {
            if (a.x - x) * (b.x - x) <= 0.0 && a.x != b.x {
                let t = (x - a.x) / (b.x - a.x);
                out.push(a.y + t * (b.y - a.y));
            } else if a.x == x && b.x == x {
                out.push(a.y.max(b.y));
            }
        }
        Seg::Arc { a, b, c, ccw } => {
            let r = ((a.x - c.x).ipow(2) + (a.y - c.y).ipow(2)).sqrt();
            let dx = x - c.x;
            if dx.abs() > r {
                return;
            }
            let h = (r * r - dx * dx).sqrt();
            for y in [c.y + h, c.y - h] {
                if on_arc(a, b, c, ccw, [x, y]) {
                    out.push(y);
                }
            }
        }
    }
}

fn on_arc(
    a: forge_cam_geom::region::P2,
    b: forge_cam_geom::region::P2,
    c: forge_cam_geom::region::P2,
    ccw: bool,
    p: [f64; 2],
) -> bool {
    let ang = |x: f64, y: f64| dmath::atan2(y - c.y, x - c.x);
    let (t0, t1, tp) = (ang(a.x, a.y), ang(b.x, b.y), ang(p[0], p[1]));
    let tau = std::f64::consts::TAU;
    let norm = |t: f64| ((t % tau) + tau) % tau;
    if ccw {
        let span = if a == b { tau } else { norm(t1 - t0) };
        norm(tp - t0) <= span + 1e-12
    } else {
        let span = if a == b { tau } else { norm(t0 - t1) };
        norm(t0 - tp) <= span + 1e-12
    }
}

/// Roughing along −z (a G71-like cycle, expanded): passes at depth ap, each from ahead of the
/// stock down to the grown part H ⊕ B_{r_ε + leave} or to z_lo, retracting at 45°.
pub fn rough(
    s: &Setup,
    tool: &TurnTool,
    t: u32,
    leave: f64,
    ap: f64,
    z_lo: f64,
    z_top: f64,
) -> Result<OpPath, OpError> {
    if !(leave >= 0.0) {
        return Err(OpError::Geometry(format!(
            "a leave of {leave}: below the part (G1 holds the cutter from P ⊕ B_leave, leave ≥ 0)"
        )));
    }
    if tool.kind != Kind::Turn {
        return Err(OpError::Tool(format!(
            "roughing needs a turning tool, not `{}`",
            tool.id
        )));
    }
    if tool.left {
        return Err(OpError::Tool(format!(
            "`{}` is a left-hand tool: it feeds +z (finish_up), not toward the chuck",
            tool.id
        )));
    }
    let re = tool.re;
    let c = grown(s, re + leave)?;
    let z_start = z_top + APPROACH + re;
    let x_out = s.bar_r + APPROACH + re;
    let start = [x_out, z_start];
    let mut steps = vec![Step::Rapid(start)];
    // the pass radii: every ap from the bar, and every radius where the grown part has a
    // cylinder (so a step's band is not left between two levels)
    let mut xs: Vec<f64> = Vec::new();
    let mut k = 1;
    loop {
        let x = s.bar_r - ap * k as f64 + re;
        if x - re <= 0.0 {
            break;
        }
        xs.push(x);
        k += 1;
    }
    for sg in &c.segs {
        if let Seg::Line { a, b } = *sg
            && a.x == b.x
            && a.x - re > 0.0
            && a.x - re < s.bar_r - 1e-6
        {
            // just off the grown part's cylinder, so the pass runs down beside it rather than
            // stopping where the line first touches it
            xs.push(a.x + 1e-7 * (1.0 + a.x.abs()));
        }
    }
    xs.sort_by(|a, b| b.total_cmp(a));
    xs.dedup_by(|a, b| (*a - *b).abs() < 1e-6);
    // a hollow part: no OD pass inside its front face's inner edge (that is the bore's)
    let inner = cap_left(&c, s.part.bbox[3]).unwrap_or(f64::NEG_INFINITY);
    for x in xs {
        if x < inner {
            continue;
        }
        let mut zs = Vec::new();
        for sg in &c.segs {
            meet_vertical(sg, x, &mut zs);
        }
        let hit = zs
            .iter()
            .copied()
            .filter(|z| *z < z_start)
            .fold(f64::NEG_INFINITY, f64::max);
        let z_end = hit.max(z_lo);
        if z_end >= z_top {
            // the pass would cut nothing below the stock's top
            continue;
        }
        steps.push(Step::Rapid([x, z_start]));
        steps.push(Step::Feed([x, z_end]));
        steps.push(Step::Feed([x + RETRACT, z_end + RETRACT]));
        steps.push(Step::Rapid([x + RETRACT, z_start]));
    }
    steps.push(Step::Rapid(start));
    Ok(OpPath {
        name: format!("rough OD, leave {leave}"),
        tool: tool.clone(),
        t,
        spindle: css(s, tool),
        f: tool.f,
        leave,
        start,
        steps,
        removal: None,
        coolant: None,
        live: None,
    })
}

/// Roughing up with a left-hand tool: axial passes feeding +z from z_lo (in room already cut, a
/// neck or groove), at every ap from the bar and at every cylinder of the grown part, each up to
/// the part grown by the nose radius and leave, or to z_hi, retracting at 45° away from it. For
/// the stock under a flank that faces the chuck, before `finish_up`. A pass whose start lies
/// inside the grown part is left out.
pub fn rough_up(
    s: &Setup,
    tool: &TurnTool,
    t: u32,
    leave: f64,
    ap: f64,
    z_lo: f64,
    z_hi: f64,
) -> Result<OpPath, OpError> {
    if !(leave >= 0.0) {
        return Err(OpError::Geometry(format!(
            "a leave of {leave}: below the part (G1 holds the cutter from P ⊕ B_leave, leave ≥ 0)"
        )));
    }
    if !(tool.kind == Kind::Turn && tool.left) {
        return Err(OpError::Tool(format!(
            "roughing up needs a left-hand turning tool, not `{}`",
            tool.id
        )));
    }
    if !(z_hi > z_lo) {
        return Err(OpError::Geometry(format!(
            "from z = {z_lo} up to z = {z_hi}: the end must lie above the start"
        )));
    }
    let re = tool.re;
    let c = grown(s, re + leave)?;
    let x_out = s.bar_r + APPROACH + re;
    let start = [x_out, z_lo];
    let mut steps = vec![Step::Rapid(start)];
    let mut xs: Vec<f64> = Vec::new();
    let mut k = 1;
    loop {
        let x = s.bar_r - ap * k as f64 + re;
        if x - re <= 0.0 {
            break;
        }
        xs.push(x);
        k += 1;
    }
    for sg in &c.segs {
        if let Seg::Line { a, b } = *sg
            && a.x == b.x
            && a.x - re > 0.0
            && a.x - re < s.bar_r - 1e-6
        {
            xs.push(a.x + 1e-7 * (1.0 + a.x.abs()));
        }
    }
    xs.sort_by(|a, b| b.total_cmp(a));
    xs.dedup_by(|a, b| (*a - *b).abs() < 1e-6);
    for x in xs {
        let mut zs = Vec::new();
        for sg in &c.segs {
            meet_vertical(sg, x, &mut zs);
        }
        let above: Vec<f64> = zs.iter().copied().filter(|z| *z > z_lo).collect();
        // an odd count of crossings above: the start is inside the grown part
        if above.len() % 2 == 1 {
            continue;
        }
        let z_end = above.iter().copied().fold(f64::INFINITY, f64::min).min(z_hi);
        if z_end <= z_lo {
            continue;
        }
        // in and back down at feed: the room below (a neck or a groove) is tight against the
        // band being roughed, with no space for a rapid's clearance
        steps.push(Step::Feed([x, z_lo]));
        steps.push(Step::Feed([x, z_end]));
        steps.push(Step::Feed([x + RETRACT, z_end - RETRACT]));
        steps.push(Step::Feed([x + RETRACT, z_lo]));
    }
    // out of the room at feed too: the column stock (the normal path's superset) cannot hold a
    // room under an overhang, so a rapid there would be refused against stock that is gone
    steps.push(Step::Feed(start));
    Ok(OpPath {
        name: format!("rough up z {z_lo}..{z_hi}, leave {leave}"),
        tool: tool.clone(),
        t,
        spindle: css(s, tool),
        f: tool.f,
        leave,
        start,
        steps,
        removal: None,
        coolant: None,
        live: None,
    })
}

/// Boring, rough: a hole of radius r0 (drilled) opened outward in axial passes at every ap and
/// at every bore diameter of the part, each down to the part grown by the nose radius and leave
/// (from inside), or to z_lo, retracting at 45° toward the axis.
pub fn bore_rough(
    s: &Setup,
    tool: &TurnTool,
    t: u32,
    leave: f64,
    ap: f64,
    z_lo: f64,
    z_top: f64,
    r0: f64,
) -> Result<OpPath, OpError> {
    if !(leave >= 0.0) {
        return Err(OpError::Geometry(format!(
            "a leave of {leave}: below the part (G1 holds the cutter from P ⊕ B_leave, leave ≥ 0)"
        )));
    }
    if tool.kind != Kind::Bore {
        return Err(OpError::Tool(format!(
            "boring needs a boring bar, not `{}`",
            tool.id
        )));
    }
    if tool.left {
        return Err(OpError::Tool(format!(
            "`{}` is a left-hand bar: it feeds +z, not toward the chuck",
            tool.id
        )));
    }
    let re = tool.re;
    let c = grown(s, re + leave)?;
    let z_start = z_top + APPROACH + re;
    let x_in = (r0 - APPROACH).max(0.0);
    let start = [x_in, z_start];
    let mut steps = vec![Step::Rapid(start)];
    let mut xs: Vec<f64> = Vec::new();
    let mut k = 1;
    loop {
        let x = r0 + ap * k as f64 - re;
        if x + re >= s.part.bbox[2] {
            break;
        }
        xs.push(x);
        k += 1;
    }
    for sg in &c.segs {
        if let Seg::Line { a, b } = *sg
            && a.x == b.x
            && a.x + re > r0 + 1e-6
            && a.x + re < s.part.bbox[2]
        {
            xs.push(a.x - 1e-7 * (1.0 + a.x.abs()));
        }
    }
    xs.sort_by(|a, b| a.total_cmp(b));
    xs.dedup_by(|a, b| (*a - *b).abs() < 1e-6);
    // no bore pass outside the front face's inner edge (that is the outside's)
    let outer = cap_left(&c, s.part.bbox[3]).unwrap_or(f64::INFINITY);
    xs.retain(|x| *x < outer);
    for x in xs {
        let mut zs = Vec::new();
        for sg in &c.segs {
            meet_vertical(sg, x, &mut zs);
        }
        let hit = zs
            .iter()
            .copied()
            .filter(|z| *z < z_start)
            .fold(f64::NEG_INFINITY, f64::max);
        let z_end = hit.max(z_lo);
        if z_end >= z_top {
            continue;
        }
        steps.push(Step::Rapid([x, z_start]));
        steps.push(Step::Feed([x, z_end]));
        steps.push(Step::Feed([x - RETRACT, z_end + RETRACT]));
        steps.push(Step::Rapid([x - RETRACT, z_start]));
    }
    steps.push(Step::Rapid(start));
    Ok(OpPath {
        name: format!("rough bore, leave {leave}"),
        tool: tool.clone(),
        t,
        spindle: css(s, tool),
        f: tool.f,
        leave,
        start,
        steps,
        removal: None,
        coolant: None,
        live: None,
    })
}

/// Splits a piece at parameter points where it crosses z = z0, keeping the part above (or the
/// whole piece if it does not cross). Returns the kept piece and whether it ended at the line.
fn clip_above(s: &Seg, z0: f64) -> Option<(Seg, bool)> {
    let (a, b) = (s.start(), s.end());
    if a.y >= z0 && b.y >= z0 {
        // an arc may still dip below between its ends: refuse to clip there (rare: the path then
        // runs the whole arc, and the checker decides)
        return Some((*s, false));
    }
    if a.y < z0 {
        return None;
    }
    match *s {
        Seg::Line { a, b } => {
            let t = (a.y - z0) / (a.y - b.y);
            let p = forge_cam_geom::region::p2(a.x + t * (b.x - a.x), z0);
            if p == a {
                return None;
            }
            Some((Seg::Line { a, b: p }, true))
        }
        Seg::Arc { a, c, ccw, .. } => {
            let r = ((a.x - c.x).ipow(2) + (a.y - c.y).ipow(2)).sqrt();
            let dz = z0 - c.y;
            if dz.abs() > r {
                return Some((*s, false));
            }
            let w = (r * r - dz * dz).sqrt();
            for x in [c.x + w, c.x - w] {
                if on_arc(a, s.end(), c, ccw, [x, z0]) {
                    if forge_cam_geom::region::p2(x, z0) == a || (x - a.x).abs() + (z0 - a.y).abs() < 1e-9 {
                        return None;
                    }
                    return Some((
                        Seg::Arc {
                            a,
                            b: forge_cam_geom::region::p2(x, z0),
                            c,
                            ccw,
                        },
                        true,
                    ));
                }
            }
            Some((*s, false))
        }
    }
}

/// Finishing: the nose centre along the boundary of H ⊕ B_{r_ε + leave}, clockwise from where
/// it crosses ρ = ρ_min of the part (over the front face) down to z = z_lo.
pub fn finish(s: &Setup, tool: &TurnTool, t: u32, leave: f64, z_lo: f64) -> Result<OpPath, OpError> {
    finish_skip(s, tool, t, leave, z_lo, &[])
}

/// The path's pieces with each z range in `skip` bridged: from where the path first goes below
/// the range's top (A) to where it first goes below its bottom after that (B), on the far side of
/// the gap from the part: an outside path goes out to B's radius at A's height and down (or down
/// at A's radius, then in), an inside one the mirror (a straight chord across the groove can cut
/// the corner it lands on). For a groove the path would otherwise dive into, cut by its own op.
/// The bridge is checked like any other move.
fn bridge(segs: Vec<Seg>, skip: &[(f64, f64)], inside: bool) -> Vec<Seg> {
    let mut segs = segs;
    for &(lo, hi) in skip {
        let (lo, hi) = (lo.min(hi), lo.max(hi));
        let Some(k) = segs.iter().position(|sg| sg.end().y < hi) else {
            continue;
        };
        let Some(m) = (k..segs.len()).find(|&i| segs[i].end().y < lo) else {
            continue;
        };
        // the piece at k up to the crossing of z = hi; the piece at m from its crossing of lo
        let head = if segs[k].start().y >= hi {
            clip_above(&segs[k], hi).map(|(p, _)| p)
        } else {
            None
        };
        let tail = clip_below(&segs[m].reversed(), lo).map(|(p, _)| p.reversed());
        let a = head.map_or(segs[k].start(), |h| h.end());
        let b = tail.map_or(segs[m].end(), |t| t.start());
        let mut out: Vec<Seg> = segs[..k].to_vec();
        out.extend(head);
        // the elbow: on the far side from the part (outside: the larger radius first)
        let far = if inside { b.x <= a.x } else { b.x >= a.x };
        let e = if far {
            forge_cam_geom::region::p2(b.x, a.y)
        } else {
            forge_cam_geom::region::p2(a.x, b.y)
        };
        for (p, q) in [(a, e), (e, b)] {
            if p != q {
                out.push(Seg::Line { a: p, b: q });
            }
        }
        out.extend(tail);
        out.extend_from_slice(&segs[m + 1..]);
        segs = out;
    }
    segs
}

/// `finish`, with z ranges bridged (`bridge`): the grooves the profile has that their own ops cut.
pub fn finish_skip(
    s: &Setup,
    tool: &TurnTool,
    t: u32,
    leave: f64,
    z_lo: f64,
    skip: &[(f64, f64)],
) -> Result<OpPath, OpError> {
    if !(leave >= 0.0) {
        return Err(OpError::Geometry(format!(
            "a leave of {leave}: below the part (G1 holds the cutter from P ⊕ B_leave, leave ≥ 0)"
        )));
    }
    if !matches!(tool.kind, Kind::Turn | Kind::Bore) {
        return Err(OpError::Tool(format!(
            "finishing needs a turning tool or a boring bar, not `{}`",
            tool.id
        )));
    }
    if tool.left {
        return Err(OpError::Tool(format!(
            "`{}` is a left-hand tool: it feeds +z (finish_up), not toward the chuck",
            tool.id
        )));
    }
    let inside = tool.kind == Kind::Bore;
    let re = tool.re;
    // outside: clockwise round the grown part from over the front face at its least radius;
    // inside (a bore): counter-clockwise from over the front face, just outside the bore's mouth
    let c = if inside {
        grown(s, re + leave)?
    } else {
        grown(s, re + leave)?.reversed()
    };
    let x0 = if inside {
        let (lo, hi) = (s.part.bbox[0], s.part.bbox[2]);
        lo + (0.5 * (hi - lo)).min(1.0)
    } else {
        // over the front face from its inner edge (the axis for a solid part)
        cap_left(&c, s.part.bbox[3]).unwrap_or(s.part.bbox[0]).max(0.0)
    };
    let n = c.segs.len();
    let mut start_at = None;
    for (i, sg) in c.segs.iter().enumerate() {
        let (a, b) = (sg.start(), sg.end());
        let crosses = if inside {
            a.x >= x0 && b.x < x0
        } else {
            a.x <= x0 && b.x > x0
        };
        if crosses && a.y > s.part.bbox[3] {
            start_at = Some(i);
            break;
        }
    }
    let i0 = start_at.ok_or(OpError::Geometry(
        "the finish path finds no start over the front face".into(),
    ))?;
    let mut segs = Vec::new();
    // the first piece from x0 on
    let first = c.segs[i0];
    let p0 = match first {
        Seg::Line { a, b } => {
            let t = (x0 - a.x) / (b.x - a.x);
            forge_cam_geom::region::p2(x0, a.y + t * (b.y - a.y))
        }
        Seg::Arc { .. } => first.start(),
    };
    segs.push(match first {
        Seg::Line { b, .. } => Seg::Line { a: p0, b },
        x => x,
    });
    for k in 1..n {
        let sg = c.segs[(i0 + k) % n];
        match clip_above(&sg, z_lo) {
            None => break,
            Some((p, ended)) => {
                segs.push(p);
                if ended {
                    break;
                }
            }
        }
    }
    let segs = bridge(segs, skip, inside);
    let p0 = [p0.x, p0.y];
    // rapid no nearer than APPROACH before the front face, then feed in: a bore's first point
    // lies down its entry chamfer, beside the stock the roughing left on it, where a rapid
    // ending APPROACH over the point would end within the rapid clearance of that stock
    let start = [p0[0], p0[1].max(s.part.bbox[3]) + APPROACH];
    let mut steps = vec![Step::Rapid(start), Step::Feed(p0)];
    for sg in &segs {
        let a = sg.start();
        match *sg {
            Seg::Line { b, .. } => {
                if a == b {
                    continue;
                }
                steps.push(Step::Feed([b.x, b.y]));
            }
            Seg::Arc { b, c, ccw, .. } => {
                if a == b {
                    continue;
                }
                steps.push(Step::Arc {
                    to: [b.x, b.y],
                    c: [c.x, c.y],
                    ccw,
                });
            }
        }
    }
    let last = steps.last().unwrap().to();
    if inside {
        // toward the axis, then straight up out of the bore
        steps.push(Step::Feed([last[0] - RETRACT, last[1] + RETRACT]));
        steps.push(Step::Rapid([last[0] - RETRACT, start[1]]));
    } else {
        steps.push(Step::Feed([last[0] + RETRACT, last[1] + RETRACT]));
        let out = [s.bar_r + APPROACH + re, last[1] + RETRACT];
        steps.push(Step::Rapid(out));
        steps.push(Step::Rapid([out[0], start[1]]));
    }
    Ok(OpPath {
        name: format!("finish {}, leave {leave}", if inside { "bore" } else { "OD" }),
        tool: tool.clone(),
        t,
        spindle: css(s, tool),
        f: tool.f,
        leave,
        start,
        steps,
        removal: None,
        coolant: None,
        live: None,
    })
}

fn flip(s: &Seg) -> Seg {
    let f = |p: forge_cam_geom::region::P2| forge_cam_geom::region::p2(p.x, -p.y);
    match *s {
        Seg::Line { a, b } => Seg::Line { a: f(a), b: f(b) },
        Seg::Arc { a, b, c, ccw } => Seg::Arc {
            a: f(a),
            b: f(b),
            c: f(c),
            ccw: !ccw,
        },
    }
}

/// The part of a piece from its start while it stays below z = z0 (clip_above mirrored).
fn clip_below(s: &Seg, z0: f64) -> Option<(Seg, bool)> {
    clip_above(&flip(s), -z0).map(|(p, e)| (flip(&p), e))
}

/// Finishing up the profile with a left-hand tool: the nose centre along the boundary of
/// H ⊕ B_{r_ε + leave} counter-clockwise (up, +z, on the outside), from where it crosses
/// z = z_lo farthest from the axis to z = z_hi. For the flanks a right-hand tool cannot follow:
/// those facing the chuck (a collar's back chamfer, a ball's underside), reached from a groove
/// or a neck cut first.
pub fn finish_up(
    s: &Setup,
    tool: &TurnTool,
    t: u32,
    leave: f64,
    z_lo: f64,
    z_hi: f64,
) -> Result<OpPath, OpError> {
    if !(leave >= 0.0) {
        return Err(OpError::Geometry(format!(
            "a leave of {leave}: below the part (G1 holds the cutter from P ⊕ B_leave, leave ≥ 0)"
        )));
    }
    if !(tool.kind == Kind::Turn && tool.left) {
        return Err(OpError::Tool(format!(
            "finishing up the profile needs a left-hand turning tool, not `{}`",
            tool.id
        )));
    }
    if !(z_hi > z_lo) {
        return Err(OpError::Geometry(format!(
            "from z = {z_lo} up to z = {z_hi}: the end must lie above the start"
        )));
    }
    let re = tool.re;
    let c = grown(s, re + leave)?;
    let n = c.segs.len();
    // the crossing of z = z_lo going up, farthest from the axis: the piece from there on
    let mut best: Option<(usize, Seg)> = None;
    for (i, sg) in c.segs.iter().enumerate() {
        if !(sg.start().y < z_lo && sg.end().y >= z_lo) {
            continue;
        }
        if let Some((back, true)) = clip_above(&sg.reversed(), z_lo) {
            let tail = back.reversed();
            if best.as_ref().is_none_or(|(_, b)| tail.start().x > b.start().x) {
                best = Some((i, tail));
            }
        }
    }
    let (i0, tail) = best.ok_or(OpError::Geometry(format!(
        "the finish path finds no start on the profile at z = {z_lo}"
    )))?;
    let mut segs = Vec::new();
    let mut piece = tail;
    let mut k = 0;
    loop {
        match clip_below(&piece, z_hi) {
            None => break,
            Some((p, ended)) => {
                segs.push(p);
                if ended {
                    break;
                }
            }
        }
        k += 1;
        if k >= n {
            break;
        }
        piece = c.segs[(i0 + k) % n];
    }
    let p0 = tail.start();
    let x_out = s.bar_r + APPROACH + re;
    let start = [x_out, p0.y];
    let mut steps = vec![Step::Rapid(start), Step::Feed([p0.x, p0.y])];
    for sg in &segs {
        let a = sg.start();
        match *sg {
            Seg::Line { b, .. } => {
                if a != b {
                    steps.push(Step::Feed([b.x, b.y]));
                }
            }
            Seg::Arc { b, c, ccw, .. } => {
                if a != b {
                    steps.push(Step::Arc {
                        to: [b.x, b.y],
                        c: [c.x, c.y],
                        ccw,
                    });
                }
            }
        }
    }
    let last = steps.last().unwrap().to();
    steps.push(Step::Feed([last[0] + RETRACT, last[1] - RETRACT]));
    steps.push(Step::Rapid([x_out, last[1] - RETRACT]));
    Ok(OpPath {
        name: format!("finish up z {z_lo}..{z_hi}, leave {leave}"),
        tool: tool.clone(),
        t,
        spindle: css(s, tool),
        f: tool.f,
        leave,
        start,
        steps,
        removal: None,
        coolant: None,
        live: None,
    })
}

/// An OD groove between z0 and z1 down to radius rho: plunges no wider apart than 0.8 of the
/// blade, the first and last at the walls.
pub fn groove(s: &Setup, tool: &TurnTool, t: u32, z0: f64, z1: f64, rho: f64) -> Result<OpPath, OpError> {
    if !matches!(tool.kind, Kind::Groove | Kind::Part) {
        return Err(OpError::Tool(format!(
            "grooving needs a blade, not `{}`",
            tool.id
        )));
    }
    let (w, rc) = (tool.width, tool.re);
    if z1 - z0 < w {
        return Err(OpError::Geometry(format!(
            "the groove ({}) is narrower than the blade ({w})",
            z1 - z0
        )));
    }
    let x_out = s.bar_r + APPROACH + rc;
    let (zr0, zr1) = (z0 + rc, z1 - (w - rc));
    let n = ((zr1 - zr0) / (0.8 * w)).ceil() as usize;
    let mut zs: Vec<f64> = (0..=n)
        .map(|i| {
            if n == 0 {
                zr0
            } else {
                zr0 + (zr1 - zr0) * i as f64 / n as f64
            }
        })
        .collect();
    zs.dedup();
    let start = [x_out, zr0];
    let mut steps = vec![Step::Rapid(start)];
    for z in zs {
        steps.push(Step::Rapid([x_out, z]));
        steps.push(Step::Feed([rho + rc, z]));
        // out of its own groove at feed: the blade's sides have no room for a rapid's clearance
        steps.push(Step::Feed([x_out, z]));
    }
    Ok(OpPath {
        name: format!("groove z {z0}..{z1} to radius {rho}"),
        tool: tool.clone(),
        t,
        spindle: css(s, tool),
        f: tool.f,
        leave: 0.0,
        start,
        steps,
        removal: None,
        coolant: None,
        live: None,
    })
}

/// Part-off: the blade's +z side on the part's back face (z = z_back), plunged past the centre.
pub fn part_off(s: &Setup, tool: &TurnTool, t: u32, z_back: f64) -> Result<OpPath, OpError> {
    if tool.kind != Kind::Part {
        return Err(OpError::Tool(format!(
            "parting needs a part-off blade, not `{}`",
            tool.id
        )));
    }
    let (w, rc) = (tool.width, tool.re);
    if let Some(m) = tool.max_bar
        && 2.0 * s.bar_r > m
    {
        return Err(OpError::Tool(format!(
            "a Ø{} bar is over the blade's largest (Ø{m}, its maker's)",
            2.0 * s.bar_r
        )));
    }
    if tool.l < s.bar_r + rc {
        // the fix: the library's part-off blades that reach
        let reach: Vec<String> = crate::insert::library(crate::insert::BUILTIN)
            .unwrap_or_default()
            .into_iter()
            .filter(|b| b.kind == Kind::Part && b.l >= s.bar_r + b.re)
            .map(|b| format!("{} (reach {})", b.id, b.l))
            .collect();
        return Err(OpError::Tool(format!(
            "the blade's reach ({}) is short of the bar's radius ({}): a blade reaching {} or more{}",
            tool.l,
            s.bar_r,
            s.bar_r + rc,
            if reach.is_empty() {
                String::new()
            } else {
                format!(", in the library: {}", reach.join(", "))
            }
        )));
    }
    let z = z_back - (w - rc);
    let x_out = s.bar_r + APPROACH + rc;
    let start = [x_out, z];
    let steps = vec![
        Step::Rapid(start),
        Step::Feed([-rc - 0.2, z]),
        Step::Feed([x_out, z]),
    ];
    Ok(OpPath {
        name: format!("part off at z = {z_back}"),
        tool: tool.clone(),
        t,
        spindle: Spindle::Css {
            vc: tool.vc,
            max_rpm: top_rpm(s).min(2000.0),
        },
        f: tool.f,
        leave: 0.0,
        start,
        steps,
        removal: None,
        coolant: None,
        live: None,
    })
}

/// An external ISO metric thread (60°): major diameter d, pitch p, from z_start (ahead of the
/// part) to z_end, in `passes` radial infeeds of equal chip area (depth h·√(k/n), h = 0.6134 p).
/// The part as modelled shows the major diameter: the thread is a declared removal Δ, the band
/// [d/2 − h, d/2] over the thread's length and the insert's half width past its end, and G1 holds
/// the tool from P ∖ Δ (research/cam/design.md §7b).
pub fn thread(
    s: &Setup,
    tool: &TurnTool,
    t: u32,
    d: f64,
    p: f64,
    z_start: f64,
    z_end: f64,
    passes: usize,
) -> Result<OpPath, OpError> {
    if tool.kind != Kind::Thread {
        return Err(OpError::Tool(format!(
            "threading needs a thread insert, not `{}`",
            tool.id
        )));
    }
    if !(p >= tool.pitch[0] && p <= tool.pitch[1]) {
        return Err(OpError::Tool(format!(
            "pitch {p} is outside the insert's range {:?}",
            tool.pitch
        )));
    }
    let h = 0.6134 * p;
    let rt = tool.re;
    let rmaj = 0.5 * d;
    let x_out = s.bar_r + APPROACH + rt;
    let n = passes.max(1);
    let start = [x_out, z_start];
    let mut steps = vec![Step::Rapid(start)];
    for k in 1..=n {
        let depth = h * (k as f64 / n as f64).sqrt();
        let x = rmaj - depth + rt;
        steps.push(Step::Rapid([x, z_start]));
        steps.push(Step::Thread {
            to: [x, z_end],
            pitch: p,
        });
        // the pull-out at the thread's end cuts (it leaves through the groove): a feed
        steps.push(Step::Feed([x_out, z_end]));
        steps.push(Step::Rapid([x_out, z_start]));
    }
    // the band: the insert's flanks at ±30° from +ρ about the tip centre reach half width
    // (h + margin)·tan 30° + rt past the reference's end
    let half = (h + 0.2) * tan(30f64.to_radians()) + rt;
    let band = Region {
        loops: vec![rect(rmaj - h, z_end - half, s.bar_r + 1.0, s.part.bbox[3] + 1.0)],
    };
    Ok(OpPath {
        name: format!("thread M{d} x {p}"),
        tool: tool.clone(),
        t,
        spindle: Spindle::Rpm((1000.0 * tool.vc / (std::f64::consts::PI * d)).floor()),
        f: p,
        leave: 0.0,
        start,
        steps,
        removal: Some(band),
        coolant: None,
        live: None,
    })
}

/// An internal groove between z0 and z1 out to radius rho, in a bore of radius r_in on the way in
/// (the smallest radius between the bar's front and the groove): the blade enters along the
/// axis at r_in less the approach, then plunges +ρ no wider apart than 0.8 of the blade, the
/// first and last at the walls, each out of its own groove at feed.
pub fn id_groove(
    s: &Setup,
    tool: &TurnTool,
    t: u32,
    z0: f64,
    z1: f64,
    rho: f64,
    r_in: f64,
) -> Result<OpPath, OpError> {
    if tool.kind != Kind::IdGroove {
        return Err(OpError::Tool(format!(
            "internal grooving needs an ID grooving bar, not `{}`",
            tool.id
        )));
    }
    let (w, rc) = (tool.width, tool.re);
    if z1 - z0 < w {
        return Err(OpError::Geometry(format!(
            "the groove ({}) is narrower than the blade ({w})",
            z1 - z0
        )));
    }
    if !(rho > r_in) {
        return Err(OpError::Geometry(format!(
            "an internal groove to radius {rho} in a bore of radius {r_in}: it must lie outside the bore"
        )));
    }
    let x_in = r_in - APPROACH - rc;
    let z_entry = s.bar_front + APPROACH + rc;
    let (zr0, zr1) = (z0 + rc, z1 - (w - rc));
    let n = ((zr1 - zr0) / (0.8 * w)).ceil() as usize;
    let mut zs: Vec<f64> = (0..=n)
        .map(|i| {
            if n == 0 {
                zr0
            } else {
                zr0 + (zr1 - zr0) * i as f64 / n as f64
            }
        })
        .collect();
    zs.dedup();
    let start = [x_in, z_entry];
    let mut steps = vec![Step::Rapid(start)];
    for z in zs {
        steps.push(Step::Rapid([x_in, z]));
        steps.push(Step::Feed([rho - rc, z]));
        steps.push(Step::Feed([x_in, z]));
    }
    steps.push(Step::Rapid(start));
    Ok(OpPath {
        name: format!("ID groove z {z0}..{z1} to radius {rho}"),
        tool: tool.clone(),
        t,
        spindle: css(s, tool),
        f: tool.f,
        leave: 0.0,
        start,
        steps,
        removal: None,
        coolant: None,
        live: None,
    })
}

/// An internal ISO metric thread (60°): nominal (major) diameter d, pitch p, from z_start (ahead
/// of the part) to z_end, in `passes` radial infeeds of equal chip area out from the minor radius
/// r1 = d/2 − 5H/8 (H = p·√3/2) to d/2. The part as modelled shows the minor diameter: the thread
/// is a declared removal Δ, the band [r1, d/2] over the thread's length and the insert's half
/// width past its end, and G1 holds the tool from P ∖ Δ (as for the external thread).
pub fn id_thread(
    s: &Setup,
    tool: &TurnTool,
    t: u32,
    d: f64,
    p: f64,
    z_start: f64,
    z_end: f64,
    passes: usize,
) -> Result<OpPath, OpError> {
    if tool.kind != Kind::IdThread {
        return Err(OpError::Tool(format!(
            "internal threading needs an ID thread insert, not `{}`",
            tool.id
        )));
    }
    if !(p >= tool.pitch[0] && p <= tool.pitch[1]) {
        return Err(OpError::Tool(format!(
            "pitch {p} is outside the insert's range {:?}",
            tool.pitch
        )));
    }
    let h = 0.625 * p * 0.75f64.sqrt();
    let rt = tool.re;
    let rmaj = 0.5 * d;
    let r1 = rmaj - h;
    let x_in = r1 - APPROACH - rt;
    let n = passes.max(1);
    let start = [x_in, z_start];
    let mut steps = vec![Step::Rapid(start)];
    for k in 1..=n {
        let depth = h * (k as f64 / n as f64).sqrt();
        let x = r1 + depth - rt;
        steps.push(Step::Rapid([x, z_start]));
        steps.push(Step::Thread {
            to: [x, z_end],
            pitch: p,
        });
        // the pull-out at the thread's end cuts: a feed
        steps.push(Step::Feed([x_in, z_end]));
        steps.push(Step::Rapid([x_in, z_start]));
    }
    let half = (h + 0.2) * tan(30f64.to_radians()) + rt;
    let band = Region {
        loops: vec![rect(r1, z_end - half, rmaj, s.part.bbox[3] + 1.0)],
    };
    Ok(OpPath {
        name: format!("ID thread M{d} x {p}"),
        tool: tool.clone(),
        t,
        spindle: Spindle::Rpm((1000.0 * tool.vc / (std::f64::consts::PI * d)).floor()),
        f: p,
        leave: 0.0,
        start,
        steps,
        removal: Some(band),
        coolant: None,
        live: None,
    })
}

/// A drill on the centre line to depth z_end (its tip), pecking by `peck` (0: one feed).
pub fn drill(s: &Setup, tool: &TurnTool, t: u32, z_end: f64, peck: f64) -> Result<OpPath, OpError> {
    if tool.kind != Kind::Drill {
        return Err(OpError::Tool(format!(
            "drilling needs a drill, not `{}`",
            tool.id
        )));
    }
    let z0 = s.part.bbox[3] + APPROACH;
    let start = [0.0, z0];
    let mut steps = vec![Step::Rapid(start)];
    let mut z = z0;
    let step = if peck > 0.0 { peck } else { z0 - z_end };
    while z > z_end {
        let zn = (z - step).max(z_end);
        steps.push(Step::Feed([0.0, zn]));
        if zn > z_end {
            // out of the hole and back in at feed: the drill's margins ride its own wall, where
            // a rapid's clearance cannot be proven
            steps.push(Step::Feed([0.0, z0]));
            steps.push(Step::Feed([0.0, zn + 0.5]));
        }
        z = zn;
    }
    steps.push(Step::Feed(start));
    Ok(OpPath {
        name: format!("drill to z = {z_end}"),
        tool: tool.clone(),
        t,
        spindle: Spindle::Rpm((1000.0 * tool.vc / (std::f64::consts::PI * tool.width)).floor()),
        f: tool.f,
        leave: 0.0,
        start,
        steps,
        removal: None,
        coolant: None,
        live: None,
    })
}

/// One move that failed its check.
#[derive(Clone, Debug, PartialEq)]
pub struct Refusal {
    pub op: usize,
    pub step: usize,
    pub body: String,
    /// part (G1), chuck (G2), stock (G3) or travel (G5).
    pub rule: String,
    pub verdict: String,
    pub at: [f64; 2],
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Report {
    pub checks: usize,
    pub least: f64,
    pub refusals: Vec<Refusal>,
    /// The leftover (G4): regions of the final stock outside the part grown by tol.
    pub leftover: Vec<Region>,
    /// Why each leftover region is there: "nose radius r" (it lies within the finishing tool's
    /// nose radius of the part: a sharp inside corner no nose of that radius reaches) or "uncut"
    /// (no op reached it).
    pub leftover_reasons: Vec<String>,
    /// Declared removals (threads), by op.
    pub removals: Vec<(usize, Region)>,
    /// Stock removals left out because their boolean would not round to a valid region (the
    /// stock model is then larger than it could be: sound, and the G4 leftover may list more).
    pub stock_skipped: usize,
    /// "exact" (booleans: the oracle, and G4) or "columns" (the normal path: stair.rs).
    pub stock_model: String,
    /// Whether the G4 leftover was computed (the exact model only).
    pub leftover_done: bool,
    /// "full" (every joint position checked), "except G5" (a machine but no placement: the
    /// spans only), or "no machine".
    pub g5: String,
    /// The stock as the ops leave it (the exact model's, or the columns': a superset), for a
    /// second operation to start from.
    pub stock_end: Option<Region>,
}

impl Report {
    pub fn ok(&self) -> bool {
        self.refusals.is_empty()
    }
}

/// One checked move: the move, whether it cuts, whether it is a rapid, and the step it is.
pub type PMove = (Move, bool, bool, usize);

pub fn steps_to_moves(op: &OpPath) -> Vec<PMove> {
    let mut v = Vec::new();
    let mut at = op.start;
    for (i, st) in op.steps.iter().enumerate() {
        let to = st.to();
        let (mv, cut, rapid) = match *st {
            Step::Rapid(p) => (Move::Line { a: at, b: p }, false, true),
            Step::Feed(p) => (Move::Line { a: at, b: p }, true, false),
            Step::Thread { to, .. } => (Move::Line { a: at, b: to }, true, false),
            Step::Arc { to, c, ccw } => (Move::Arc { a: at, b: to, c, ccw }, true, false),
        };
        if at != to {
            v.push((mv, cut, rapid, i));
        }
        at = to;
    }
    v
}

/// The grid cleared polygons are snapped to (2^-24 mm): coarse beside the booleans' 2^-32, so
/// their meets are not near-ties.
const SNAP: f64 = 1.0 / 16777216.0;

/// A convex polygon pulled in toward its centroid by `pull` SNAP (≥ 1), then each vertex rounded to SNAP:
/// every rounded vertex moves at most SNAP/√2 per axis, so the result stays inside the original.
fn snap_inside(q: &[[f64; 2]], pull: f64) -> Vec<[f64; 2]> {
    let n = q.len() as f64;
    let m = [
        q.iter().map(|p| p[0]).sum::<f64>() / n,
        q.iter().map(|p| p[1]).sum::<f64>() / n,
    ];
    let mut out: Vec<[f64; 2]> = Vec::new();
    for p in q {
        let v = [m[0] - p[0], m[1] - p[1]];
        let l = (v[0] * v[0] + v[1] * v[1]).sqrt();
        if !(l > 4.0 * pull * SNAP) {
            return Vec::new();
        }
        let k = pull * SNAP / l;
        let r = [
            ((p[0] + v[0] * k) / SNAP).round() * SNAP,
            ((p[1] + v[1] * k) / SNAP).round() * SNAP,
        ];
        if out.last() != Some(&r) {
            out.push(r);
        }
    }
    while out.len() > 1 && out.first() == out.last() {
        out.pop();
    }
    // a sliver (no area at this grid) is left out
    let mut a2 = 0.0;
    for i in 0..out.len() {
        let (u, v) = (out[i], out[(i + 1) % out.len()]);
        a2 += u[0] * v[1] - v[0] * u[1];
    }
    if !(a2 > 64.0 * SNAP * SNAP) {
        return Vec::new();
    }
    out
}

fn region_diff(a: &Region, b: &Region) -> Result<Region, String> {
    if b.loops.is_empty() {
        return Ok(a.clone());
    }
    boolean::boolean(a, b, Op::Diff)
        .map(|l| boolean::region_of(&l))
        .map_err(|e| format!("{e:?}"))
}

fn region_union(a: &Region, b: &Region) -> Result<Region, String> {
    if a.loops.is_empty() {
        return Ok(b.clone());
    }
    boolean::boolean(a, b, Op::Union)
        .map(|l| boolean::region_of(&l))
        .map_err(|e| format!("{e:?}"))
}

/// Points of a body's outline at depth 0, K ⊕ B_r', placed at p: each core vertex, and for
/// r' > 0 the points r' from it along its normal cone (three directions across it). Their convex
/// hull lies inside the outline (it is convex). r' is r less the margin `less`, and less a
/// relative 1e-6 (far more than the f64 rounding of the sums), so the points are strictly
/// inside.
fn outline_points(b: &Body, p: [f64; 2], less: f64, dense: Option<bool>, out: &mut Vec<[f64; 2]>) {
    let k = &b.core;
    let n = k.len();
    let rr = (b.r - less).max(0.0) * (1.0 - 1e-6);
    let c = [
        k.iter().map(|v| v[0]).sum::<f64>() / n as f64,
        k.iter().map(|v| v[1]).sum::<f64>() / n as f64,
    ];
    let xmin = k.iter().map(|v| v[0]).fold(f64::INFINITY, f64::min);
    let xmax = k.iter().map(|v| v[0]).fold(f64::NEG_INFINITY, f64::max);
    // the cutting side: an inside tool cuts at its greatest x, an outside one at its least
    let side = if dense == Some(true) { xmax } else { xmin };
    for i in 0..n {
        // the vertex, pulled a relative 1e-9 toward the centroid (inside under rounding)
        let v = [
            k[i][0] + (c[0] - k[i][0]) * 1e-9,
            k[i][1] + (c[1] - k[i][1]) * 1e-9,
        ];
        out.push([p[0] + v[0], p[1] + v[1]]);
        if rr > 0.0 && n >= 2 {
            let (u, w) = (k[(i + n - 1) % n], k[(i + 1) % n]);
            // outward normals of the edges into and out of the vertex (counter-clockwise core)
            let e1 = [k[i][0] - u[0], k[i][1] - u[1]];
            let e2 = [w[0] - k[i][0], w[1] - k[i][1]];
            let t1 = dmath::atan2(e1[1], e1[0]) - std::f64::consts::FRAC_PI_2;
            let mut t2 = dmath::atan2(e2[1], e2[0]) - std::f64::consts::FRAC_PI_2;
            while t2 < t1 {
                t2 += std::f64::consts::TAU;
            }
            // for a finishing cut (leave 0), the cutting corners (the core's vertices on the
            // cutting side, and the reference vertex: a nose) densely
            // enough that the polygon falls short of the disc by under SAMPLE_GAP, so the stock
            // model leaves no sliver on the finished surface; elsewhere three directions
            let m = if dense.is_some() && (k[i][0] == side || k[i] == [0.0, 0.0]) {
                let step = 2.0 * dmath::acos_clamped(1.0 - SAMPLE_GAP / rr.max(SAMPLE_GAP));
                (((t2 - t1) / step).ceil() as usize).clamp(2, 64)
            } else {
                2
            };
            for j in 0..=m {
                let t = t1 + (t2 - t1) * j as f64 / m as f64;
                out.push([p[0] + v[0] + rr * dmath::cos(t), p[1] + v[1] + rr * dmath::sin(t)]);
            }
        }
    }
}

/// How far the cleared polygon may fall short of a cutting corner's disc (mm): under the usual
/// tolerance, so the stock model leaves no sliver the G4 leftover would list.
const SAMPLE_GAP: f64 = 5e-4;

/// The convex hull (counter-clockwise) of points.
fn hull2(mut p: Vec<[f64; 2]>) -> Vec<[f64; 2]> {
    p.sort_by(|a, b| a[0].total_cmp(&b[0]).then(a[1].total_cmp(&b[1])));
    p.dedup();
    if p.len() < 3 {
        return p;
    }
    let cr =
        |o: [f64; 2], a: [f64; 2], b: [f64; 2]| (a[0] - o[0]) * (b[1] - o[1]) - (a[1] - o[1]) * (b[0] - o[0]);
    let mut lo: Vec<[f64; 2]> = Vec::new();
    for &q in &p {
        while lo.len() >= 2 && cr(lo[lo.len() - 2], lo[lo.len() - 1], q) <= 0.0 {
            lo.pop();
        }
        lo.push(q);
    }
    let mut hi: Vec<[f64; 2]> = Vec::new();
    for &q in p.iter().rev() {
        while hi.len() >= 2 && cr(hi[hi.len() - 2], hi[hi.len() - 1], q) <= 0.0 {
            hi.pop();
        }
        hi.push(q);
    }
    lo.pop();
    hi.pop();
    lo.extend(hi);
    lo
}

/// A convex polygon inside what the body's outline sweeps along the chord a → b, when the path
/// it stands for lies within `sag` of the chord (0 for a straight move): the hull of the outline
/// points shrunk by sag at both ends. The hull of two translates of a convex set K' is K' ⊕
/// [a, b]; each chord point lies within sag of a path point, and K' = K ⊕ B_{r − sag}.
fn swept_inner(b: &Body, a: [f64; 2], e: [f64; 2], sag: f64, dense: Option<bool>) -> Vec<[f64; 2]> {
    let mut pts = Vec::new();
    outline_points(b, a, sag, dense, &mut pts);
    outline_points(b, e, sag, dense, &mut pts);
    hull2(pts)
}

/// The longest piece a cut is checked in, for the bodies that trail the cutter through what it
/// has just cleared.
pub const SUB: f64 = 2.0;

/// A move as pieces of at most SUB (arcs as chords of at most 10° too), each with the sagitta
/// bound of its chord from the true path (0 for a line).
fn pieces(mv: &Move) -> Vec<(Move, [f64; 2], [f64; 2], f64)> {
    match *mv {
        Move::Line { a, b } => {
            let l = ((b[0] - a[0]).ipow(2) + (b[1] - a[1]).ipow(2)).sqrt();
            let n = (l / SUB).ceil().max(1.0) as usize;
            let mut v = Vec::new();
            let mut prev = a;
            for i in 1..=n {
                let p = if i == n {
                    b
                } else {
                    let t = i as f64 / n as f64;
                    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]
                };
                v.push((Move::Line { a: prev, b: p }, prev, p, 0.0));
                prev = p;
            }
            v
        }
        Move::Arc { a, b, c, ccw } => {
            let r = ((a[0] - c[0]).ipow(2) + (a[1] - c[1]).ipow(2)).sqrt();
            let rb = ((b[0] - c[0]).ipow(2) + (b[1] - c[1]).ipow(2)).sqrt();
            let ang = |p: [f64; 2]| dmath::atan2(p[1] - c[1], p[0] - c[0]);
            let (t0, mut t1) = (ang(a), ang(b));
            if ccw {
                while t1 <= t0 {
                    t1 += std::f64::consts::TAU;
                }
            } else {
                while t1 >= t0 {
                    t1 -= std::f64::consts::TAU;
                }
            }
            let sweep = (t1 - t0).abs();
            let n = (sweep / 10f64.to_radians())
                .ceil()
                .max((sweep * r / SUB).ceil())
                .max(1.0) as usize;
            let mut v = Vec::new();
            let mut prev = a;
            for i in 1..=n {
                let t = t0 + (t1 - t0) * i as f64 / n as f64;
                let p = if i == n {
                    b
                } else {
                    [c[0] + r * dmath::cos(t), c[1] + r * dmath::sin(t)]
                };
                let half = 0.5 * ((p[0] - prev[0]).ipow(2) + (p[1] - prev[1]).ipow(2)).sqrt();
                let rm = r.max(rb);
                // the sagitta, the radius mismatch at the ends, and a relative margin for the
                // f64 points on the circle
                let sag = rm - (rm * rm - half * half).max(0.0).sqrt()
                    + (r - rb).abs()
                    + 1e-12 * (1.0 + rm + c[0].abs() + c[1].abs());
                let sub = Move::Arc {
                    a: prev,
                    b: p,
                    c,
                    ccw,
                };
                v.push((sub, prev, p, sag * 1.01));
                prev = p;
            }
            v
        }
    }
}

/// Removes a convex polygon from the stock: the polygon snapped inside on a coarse grid, retried
/// smaller if the exact boolean would pinch; left out (counted) if it never makes a valid region.
fn remove(stock: &mut Region, obs: &mut Obstacle, q: &[[f64; 2]], rep: &mut Report) {
    let mut last = String::new();
    for pull in [4.0, 256.0, 16384.0] {
        let q = snap_inside(q, pull);
        if q.len() < 3 {
            return;
        }
        // the obstacle validates the region exactly; an invalid result keeps the old stock
        let next = region_diff(
            stock,
            &Region {
                loops: vec![poly(&q)],
            },
        )
        .and_then(|r| {
            Obstacle::of("stock", &r, 0.0)
                .map(|o| (r, o))
                .map_err(|e| format!("{e:?}"))
        });
        match next {
            Ok((r, o)) => {
                if r != *stock {
                    *stock = r;
                    *obs = o;
                }
                return;
            }
            Err(e) => last = e,
        }
    }
    if std::env::var("FORGE_TURN_TRACE").is_ok() {
        eprintln!("stock removal skipped: {last}");
    }
    rep.stock_skipped += 1;
}

/// The box of a move's path: a line's ends; an arc's circle box (a superset).
fn move_box(mv: &Move) -> ([f64; 2], [f64; 2]) {
    match *mv {
        Move::Line { a, b } => ([a[0].min(b[0]), a[1].min(b[1])], [a[0].max(b[0]), a[1].max(b[1])]),
        Move::Arc { a, c, .. } => {
            let r = Ival::pt(a[0])
                .sub(Ival::pt(c[0]))
                .sqr()
                .add(Ival::pt(a[1]).sub(Ival::pt(c[1])).sqr())
                .sqrt()
                .hi;
            (
                [
                    Ival::pt(c[0]).sub(Ival::pt(r)).lo,
                    Ival::pt(c[1]).sub(Ival::pt(r)).lo,
                ],
                [
                    Ival::pt(c[0]).add(Ival::pt(r)).hi,
                    Ival::pt(c[1]).add(Ival::pt(r)).hi,
                ],
            )
        }
    }
}

/// Certifies the ops in order on the setup (see the module doc). `posted`: each op's moves as
/// the posted program states them, read back (post.rs); None certifies the ops' own paths.
pub fn certify(s: &Setup, ops: &[OpPath], posted: Option<&[Vec<PMove>]>) -> Result<Report, String> {
    certify_with(s, ops, posted, true)
}

/// `certify` for the normal path: the in-process stock as columns (stair.rs: a superset by
/// construction, so G3 against it is sound, with no booleans), and no G4 leftover (the exact
/// stock and the leftover are `certify`'s, on demand and as the test oracle).
pub fn certify_fast(s: &Setup, ops: &[OpPath], posted: Option<&[Vec<PMove>]>) -> Result<Report, String> {
    certify_with(s, ops, posted, false)
}

/// The stock as certify keeps it.
enum StockModel {
    Exact(Region),
    Columns(crate::stair::Stair),
}

impl StockModel {
    fn region(&self) -> Region {
        match self {
            StockModel::Exact(r) => r.clone(),
            StockModel::Columns(c) => c.region(),
        }
    }

    fn remove(&mut self, obs: &mut Obstacle, q: &[[f64; 2]], rep: &mut Report) {
        match self {
            StockModel::Exact(r) => remove(r, obs, q, rep),
            StockModel::Columns(c) => {
                if c.clear_poly(q) {
                    match Obstacle::of_stair("stock", c) {
                        Ok(o) => *obs = o,
                        Err(_) => rep.stock_skipped += 1,
                    }
                }
            }
        }
    }
}

fn certify_with(
    s: &Setup,
    ops: &[OpPath],
    posted: Option<&[Vec<PMove>]>,
    exact: bool,
) -> Result<Report, String> {
    s.check().map_err(|e| format!("{e:?}"))?;
    let mut rep = Report {
        least: f64::INFINITY,
        ..Default::default()
    };
    let mut part = Obstacle::of("part", &s.part.region, s.part.mu).map_err(|e| format!("{e:?}"))?;
    // G1 for a cutter: dist(tool, P) ≥ leave − tol is checked as dist(tool, P ⊖ B_tol) ≥ leave
    // (the same set of placements: a point y of P ⊖ B_tol has B(y, tol) ⊆ P, so |x − y| ≥
    // dist(x, P) + tol; and P ⊆ (P ⊖ B_tol) ⊕ B_tol). A tool that touches the part (a drill the
    // size of its hole) is then tol clear, which the checker can prove; at gap zero it cannot.
    let shrunk = |r: &Region, name: &str| -> Result<Obstacle, String> {
        let (l, _) = offset(r, s.tol).map_err(|e| format!("{name} less tol: {e:?}"))?;
        Obstacle::of(name, &boolean::region_of(&l), s.part.mu).map_err(|e| format!("{e:?}"))
    };
    let mut part_in = shrunk(&s.part.region, "part")?;
    let mut chuck = Obstacle::of("chuck", &s.chuck_region(), 0.0).map_err(|e| format!("{e:?}"))?;
    let mut fixtures = s
        .fixtures
        .iter()
        .map(|(n, r)| Obstacle::of(n, r, 0.0).map(|o| (n.clone(), o)))
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("{e:?}"))?;
    let mut stock_model = if exact {
        StockModel::Exact(s.bar())
    } else {
        match &s.start {
            // a second operation's stock: columns that hold it (a superset)
            Some(r) => StockModel::Columns(crate::stair::Stair::cover(r)),
            None => StockModel::Columns(crate::stair::Stair::bar(
                s.bar_r,
                s.bar_front,
                s.chuck.z_face - s.chuck.grip,
            )),
        }
    };
    rep.stock_model = if exact { "exact" } else { "columns" }.into();
    for (oi, op) in ops.iter().enumerate() {
        let moves = match posted {
            Some(p) => p[oi].clone(),
            None => steps_to_moves(op),
        };
        // the machine: the station on the turret, the spindle within its range (CSS under the
        // G50 clamp), and the station's offsets when the setup is placed
        let mut span = [f64::INFINITY, f64::NEG_INFINITY, f64::INFINITY, f64::NEG_INFINITY];
        let mut offsets: Option<[f64; 2]> = None;
        if let Some(m) = &s.machine {
            let mut refuse = |why: String| {
                rep.refusals.push(Refusal {
                    op: oi,
                    step: 0,
                    body: "machine".into(),
                    rule: "machine".into(),
                    verdict: why,
                    at: op.start,
                })
            };
            // a value the definition leaves unknown is not checked (listed in rep.g5)
            if let Some(n) = m.stations
                && (op.t == 0 || op.t > n)
            {
                refuse(format!("station {} on a turret of {n}", op.t));
            }
            if let Some(rpm) = m.rpm {
                match op.spindle {
                    Spindle::Css { max_rpm, .. } if max_rpm > rpm[1] => refuse(format!(
                        "a top speed of {max_rpm} rpm over the spindle's {}",
                        rpm[1]
                    )),
                    Spindle::Rpm(r) if r < rpm[0] || r > rpm[1] => {
                        refuse(format!("{r} rpm outside the spindle's {rpm:?}"))
                    }
                    _ => {}
                }
            }
            if let Some(p) = &s.place {
                offsets = p.tools.iter().find(|(t, _)| *t == op.t).map(|x| x.1);
                if offsets.is_none() {
                    refuse(format!("no offsets for station {} in the placement", op.t));
                }
            }
        }
        let mut stock =
            Obstacle::of("stock", &stock_model.region(), 0.0).map_err(|e| format!("stock: {e:?}"))?;
        let mut target = match &op.removal {
            Some(d) => {
                rep.removals.push((oi, d.clone()));
                let pr = region_diff(&s.part.region, d)?;
                Some((
                    Obstacle::of("part less the declared removal", &pr, s.part.mu)
                        .map_err(|e| format!("{e:?}"))?,
                    shrunk(&pr, "part less the declared removal")?,
                ))
            }
            None => None,
        };
        for (si, (mv, cut, rapid, _step)) in moves.iter().enumerate() {
            // G5: the joints through the move (a line by its ends, an arc by its circle's box)
            if let Some(m) = &s.machine {
                let tip = op.tool.tip;
                let (lo, hi) = move_box(mv);
                let tlo = [
                    Ival::pt(lo[0]).add(Ival::pt(tip[0])),
                    Ival::pt(lo[1]).add(Ival::pt(tip[1])),
                ];
                let thi = [
                    Ival::pt(hi[0]).add(Ival::pt(tip[0])),
                    Ival::pt(hi[1]).add(Ival::pt(tip[1])),
                ];
                span[0] = span[0].min(tlo[0].lo);
                span[1] = span[1].max(thi[0].hi);
                span[2] = span[2].min(tlo[1].lo);
                span[3] = span[3].max(thi[1].hi);
                if let Some(off) = offsets {
                    let jx = [tlo[0].add(Ival::pt(off[0])).lo, thi[0].add(Ival::pt(off[0])).hi];
                    let z0 = s.place.as_ref().map_or(0.0, |p| p.z0);
                    let jz = [
                        tlo[1].add(Ival::pt(z0)).add(Ival::pt(off[1])).lo,
                        thi[1].add(Ival::pt(z0)).add(Ival::pt(off[1])).hi,
                    ];
                    let out =
                        |j: [f64; 2], r: Option<[f64; 2]>| r.is_some_and(|r| j[0] < r[0] || j[1] > r[1]);
                    if out(jx, m.x) || out(jz, m.z) {
                        rep.refusals.push(Refusal {
                            op: oi,
                            step: si,
                            body: "joints".into(),
                            rule: "travel".into(),
                            verdict: format!(
                                "the joints reach X {jx:?} Z {jz:?}; the travel is X {:?} Z {:?}",
                                m.x, m.z
                            ),
                            at: mv.start(),
                        });
                    }
                }
            }
            let run = |b: &Body, m: &Move, obs: &mut Obstacle, need: f64, rule: &str, rep: &mut Report| {
                rep.checks += 1;
                let v = check::clearance(b, m, obs, need);
                let at = match v {
                    Verdict::Clear { lower } => {
                        rep.least = rep.least.min(lower - need);
                        return;
                    }
                    Verdict::Hit { at, .. } => at,
                    Verdict::Undecided { .. } => m.start(),
                };
                if std::env::var("FORGE_TURN_TRACE").is_ok() {
                    eprintln!(
                        "REFUSED op {oi} step {si} {} vs {}: {v:?} on {m:?}",
                        b.name, obs.name
                    );
                }
                rep.refusals.push(Refusal {
                    op: oi,
                    step: si,
                    body: b.name.clone(),
                    rule: rule.into(),
                    verdict: format!("{v:?}"),
                    at,
                });
            };
            for b in &op.tool.bodies {
                // G1 (the part, or the part less the declared removal)
                match (target.as_mut(), b.cutter) {
                    (Some((_, t)), true) => run(b, mv, t, op.leave, "part", &mut rep),
                    (Some((t, _)), false) => run(b, mv, t, s.holder_clearance, "part", &mut rep),
                    (None, true) => run(b, mv, &mut part_in, op.leave, "part", &mut rep),
                    (None, false) => run(b, mv, &mut part, s.holder_clearance, "part", &mut rep),
                }
                // G2
                run(b, mv, &mut chuck, s.fixture_clearance, "chuck", &mut rep);
                for (n, f) in fixtures.iter_mut() {
                    run(b, mv, f, s.fixture_clearance, n, &mut rep);
                }
                // G3 on a rapid: every body off the stock
                if *rapid {
                    run(b, mv, &mut stock, s.rapid_clearance, "stock", &mut rep);
                }
            }
            if !*cut {
                continue;
            }
            // a cut: the non-cutting bodies against the stock as it stood before the move; where
            // that is not proven (a body trailing the cutter through what it has just cut),
            // piece by piece against the stock as the pieces before left it. Then the cut's
            // removal (none for a thread pass: the teeth stay, so the stock of revolution keeps
            // them).
            let clears = !matches!(op.tool.kind, Kind::Thread | Kind::IdThread);
            // a finishing cut's corners sampled densely, on the side it cuts (Some(inside))
            let dense = (op.leave == 0.0).then_some(matches!(
                op.tool.kind,
                Kind::Bore | Kind::IdGroove | Kind::IdThread
            ));
            let cutters: Vec<&Body> = op
                .tool
                .bodies
                .iter()
                .filter(|b| b.cutter && b.depth[0] == 0.0)
                .collect();
            let mut whole = true;
            for b in op.tool.bodies.iter().filter(|b| !b.cutter) {
                rep.checks += 1;
                match check::clearance(b, mv, &mut stock, s.holder_clearance) {
                    Verdict::Clear { lower } => rep.least = rep.least.min(lower - s.holder_clearance),
                    _ => whole = false,
                }
            }
            if whole {
                if clears {
                    for (_, pa, pb, sag) in match mv {
                        Move::Line { a, b } => vec![(*mv, *a, *b, 0.0)],
                        Move::Arc { .. } => pieces(mv),
                    } {
                        for b in &cutters {
                            let q = swept_inner(b, pa, pb, sag, dense);
                            stock_model.remove(&mut stock, &q, &mut rep);
                        }
                    }
                }
                continue;
            }
            for (pm, pa, pb, sag) in pieces(mv) {
                for b in op.tool.bodies.iter().filter(|b| !b.cutter) {
                    run(b, &pm, &mut stock, s.holder_clearance, "stock", &mut rep);
                }
                if clears {
                    for b in &cutters {
                        let q = swept_inner(b, pa, pb, sag, dense);
                        stock_model.remove(&mut stock, &q, &mut rep);
                    }
                }
            }
        }
        if let (Some(m), None) = (&s.machine, offsets)
            && span[0] <= span[1]
            && (m.x.is_some_and(|x| span[1] - span[0] > x[1] - x[0])
                || m.z.is_some_and(|z| span[3] - span[2] > z[1] - z[0]))
        {
            rep.refusals.push(Refusal {
                op: oi,
                step: 0,
                body: "joints".into(),
                rule: "travel".into(),
                verdict: format!(
                    "the tip spans X {:?} Z {:?}, wider than the travel",
                    [span[0], span[1]],
                    [span[2], span[3]]
                ),
                at: op.start,
            });
        }
        // a part-off ends the chain: the bar behind it is no longer the part's
        if op.tool.kind == Kind::Part {
            break;
        }
    }
    rep.g5 = match (&s.machine, &s.place) {
        (Some(m), place) => {
            // the definition's unknown values: their checks were not made
            let unknown: Vec<&str> = [
                (m.x.is_none(), "X travel"),
                (m.z.is_none(), "Z travel"),
                (m.rpm.is_none(), "spindle speed range"),
                (m.stations.is_none(), "turret stations"),
            ]
            .iter()
            .filter(|(u, _)| *u)
            .map(|(_, w)| *w)
            .collect();
            match (place, unknown.is_empty()) {
                (Some(_), true) => "full".into(),
                (None, true) => "except G5 (no placement: the spans only)".into(),
                (p, false) => format!(
                    "except G5 ({}not checked, unknown in the machine's definition: {})",
                    if p.is_none() {
                        "no placement: the spans only; "
                    } else {
                        ""
                    },
                    unknown.join(", ")
                ),
            }
        }
        (None, _) => "no machine".into(),
    };
    rep.stock_end = Some(stock_model.region());
    let StockModel::Exact(stock_region) = stock_model else {
        return Ok(rep);
    };
    rep.leftover_done = true;
    // G4: the final stock less the part grown by tol (and less the declared removals)
    let (grown, _) = offset(&s.part.region, -s.tol).map_err(|e| format!("{e:?}"))?;
    let mut keep = boolean::region_of(&grown);
    for (_, d) in &rep.removals {
        keep = region_union(&keep, d)?;
    }
    // what lies behind the part's back face (the bar left in the chuck after part-off) is not
    // leftover of this part
    let behind = Region {
        loops: vec![rect(
            0.0,
            s.chuck.z_face - s.chuck.grip - 1.0,
            s.bar_r + 1.0,
            s.part.bbox[1],
        )],
    };
    let left = region_diff(&region_diff(&stock_region, &keep)?, &behind)?;
    // the corner radii of the finishing ops (leave 0: turning and boring noses, grooving blades),
    // decided exactly per region
    let mut radii: Vec<f64> = ops
        .iter()
        .filter(|o| {
            matches!(
                o.tool.kind,
                Kind::Turn | Kind::Bore | Kind::Groove | Kind::IdGroove
            ) && o.leave == 0.0
        })
        .map(|o| o.tool.re)
        .filter(|r| *r > 0.0)
        .collect();
    radii.sort_by(|a, b| a.total_cmp(b));
    radii.dedup();
    // what a finishing corner of radius r leaves: a disc's centres lie in the free region F_r =
    // box ∖ (P ⊕ B_r) (the box the bar and the tool's approach lie in, at ρ ≥ 0: the centre line is
    // as far as a nose goes), so a region R with R ∩ F_r = ∅ and every piece of its boundary at
    // least r − 2 tol from F_r is a corner no disc of radius r reaches (an inside corner), to
    // within 2 tol; one nearer (a band left by a leave) is "uncut". The distance is the checker's
    // certified bound, a point swept along each piece (no offset of an offset: shrinking a grown
    // region collapses its corner arcs, the offset's slow case).
    let point = Body {
        name: "leftover".into(),
        cutter: false,
        core: vec![[0.0, 0.0]],
        r: 0.0,
        depth: [0.0, 0.0],
        relief: 0.0,
        on_axis: true,
        cyl: None,
    };
    let mut near: Vec<(f64, Region, Obstacle)> = radii
        .iter()
        .filter(|&&r| r > 2.0 * s.tol)
        .filter_map(|&r| {
            let bx = Region {
                loops: vec![rect(
                    0.0,
                    s.chuck.z_face - s.chuck.grip - 2.0 - r,
                    s.bar_r + r + 1.0,
                    s.bar_front.max(s.part.bbox[3]) + r + 1.0,
                )],
            };
            let (g, _) = offset(&s.part.region, -r).ok()?;
            let free = region_diff(&bx, &boolean::region_of(&g)).ok()?;
            let obs = Obstacle::of_full("free", &free, s.part.mu).ok()?;
            Some((r, free, obs))
        })
        .collect();
    for l in left.loops {
        let rg = Region { loops: vec![l] };
        let mut reason = "uncut".to_string();
        for (r, free, obs) in near.iter_mut() {
            let held = boolean::boolean(&rg, free, Op::Inter).is_ok_and(|l| l.is_empty())
                && rg.loops.iter().flat_map(|l| &l.segs).all(|sg| {
                    let mv = match *sg {
                        Seg::Line { a, b } => Move::Line {
                            a: [a.x, a.y],
                            b: [b.x, b.y],
                        },
                        Seg::Arc { a, b, c, ccw } => Move::Arc {
                            a: [a.x, a.y],
                            b: [b.x, b.y],
                            c: [c.x, c.y],
                            ccw,
                        },
                    };
                    matches!(
                        check::clearance(&point, &mv, obs, *r - 2.0 * s.tol),
                        Verdict::Clear { .. }
                    )
                });
            if held {
                reason = format!("nose radius {r}: an inside corner the finishing nose cannot reach");
                break;
            }
        }
        rep.leftover.push(rg);
        rep.leftover_reasons.push(reason);
    }
    Ok(rep)
}
