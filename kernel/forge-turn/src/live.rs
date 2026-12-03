//! Live tooling (research/cam/gaps-plan.md 2b): a driven tool in the turret makes a cross hole, a
//! hole in the face off the centre line, or a flat, with the main spindle held at an angle C.
//!
//! The op's path is the tool tip's, in machine terms: X as a radius (the post writes a diameter),
//! Y across the spindle axis (a flat needs it), Z along it; the spindle at C. Two kinds:
//! - radial: the tool's axis along X, pointing at the spindle axis (a cross hole, a flat);
//! - axial: the tool's axis along Z, pointing at the face (a hole in the face at radius r).
//!
//! What is certified where:
//! - the moves in and out (the turret's index legs, at Y0 with C held) are turning moves of the
//!   tool's section in the (ρ, z) half-plane (`section_tool`): the section at Y0 is the tool's
//!   nearest to the spindle axis, so a section clear of the turned envelope is a tool clear of it
//!   (forge_turn::check, as every turning move);
//! - the op's own moves are a milling op on the part turned to C (forge-cam's checker, in a frame
//!   whose +z is the tool's axis away from the work: `frame`), done by the caller (forge-turn-lang).
use crate::insert::{Body, Kind, TurnTool};
use crate::ops::{OpError, OpPath, Setup, Spindle};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LiveKind {
    Radial,
    Axial,
}

/// One move of the tool tip: (x radius, y, z), mm.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum LStep {
    Rapid([f64; 3]),
    Feed([f64; 3]),
}

/// A live op's own part of its path.
#[derive(Clone, Debug, PartialEq)]
pub struct Live {
    pub kind: LiveKind,
    /// The spindle's angle, degrees, held through the op (C).
    pub c: f64,
    /// The live tool's speed (rpm) and feed (mm/min).
    pub rpm: f64,
    pub f: f64,
    /// The cutter's diameter, and the tool's length from its tip to the turret (its bodies'
    /// reach, for the section).
    pub d: f64,
    pub len: f64,
    /// From the op's start (x, 0, z) on: every move ends at Y0 (the index legs are in Y0).
    pub moves: Vec<LStep>,
}

/// The tool as the turning checks see it: its section in the (ρ, z) half-plane at Y0, relative
/// to the tip. Radial: from the tip out along +ρ, `d` wide in z; axial: from the tip back along
/// +z, `d` wide in ρ about the tip. Every point of the tool off Y0 is farther from the spindle
/// axis than its section's point (ρ = √(x² + y²) ≥ x), so the section's clearance from the
/// turned envelope bounds the tool's.
pub fn section_tool(id: &str, kind: LiveKind, d: f64, len: f64) -> TurnTool {
    let r = 0.5 * d;
    let core = match kind {
        LiveKind::Radial => vec![[0.0, -r], [len, -r], [len, r], [0.0, r]],
        LiveKind::Axial => vec![[-r, 0.0], [r, 0.0], [r, len], [-r, len]],
    };
    TurnTool {
        id: id.into(),
        kind: Kind::Live,
        code: format!("live {d}"),
        re: 0.0,
        edges: [0.0, 0.0],
        l: len,
        width: d,
        pitch: [0.0, 0.0],
        tip: [0.0, 0.0],
        tip_number: 0,
        left: false,
        max_bar: None,
        bodies: vec![Body {
            name: "live tool".into(),
            // the turning checks hold a cutter to the part's leave; the legs are rapids, where
            // every body keeps the rapid clearance
            cutter: true,
            core,
            r: 0.0,
            depth: [0.0, 0.0],
            relief: 0.0,
            on_axis: false,
            cyl: None,
        }],
        vc: 0.0,
        f: 0.0,
        ap: 0.0,
        source: "live tool (its section at Y0)".into(),
    }
}

/// A drilled hole: radial (a cross hole at z, from radius `top` down to radius `to`), or axial
/// (at radius `at` in the face, from z `top` down to z `to`). `clear` above the top it starts
/// and ends; a peck backs out at feed to the start and comes back to 0.5 above where it was (the
/// drill's margins ride its own wall, where a rapid's clearance cannot be proven).
pub fn drill(kind: LiveKind, at: f64, top: f64, to: f64, clear: f64, peck: f64) -> (Vec<LStep>, [f64; 2]) {
    // positions along the tool's axis turned into (x, y, z)
    let p = |s: f64| match kind {
        LiveKind::Radial => [s, 0.0, at],
        LiveKind::Axial => [at, 0.0, s],
    };
    let s0 = top + clear;
    let mut out = Vec::new();
    let step = if peck > 0.0 { peck } else { s0 - to };
    let mut s = s0;
    while s > to {
        let sn = (s - step).max(to);
        out.push(LStep::Feed(p(sn)));
        if sn > to {
            out.push(LStep::Feed(p(s0)));
            out.push(LStep::Feed(p(sn + 0.5)));
        }
        s = sn;
    }
    out.push(LStep::Feed(p(s0)));
    let start = match kind {
        LiveKind::Radial => [s0, at],
        LiveKind::Axial => [at, s0],
    };
    (out, start)
}

/// A flat at distance `x` from the spindle axis, from z0 to z1 (z0 < z1), milled with the end of
/// an end mill on a radial axis: levels from `top` (the stock's radius) down by at most `ap`,
/// each a zigzag across Y (the flat's chord on a bar of radius `top`, plus the cutter, past both
/// sides) stepping at most `over` in z, the cutter's centre from z0 + r to z1 − r so its side
/// meets the flat's end walls and goes no further. Needs Y. None when the flat is narrower than
/// the cutter.
pub fn flat(
    top: f64,
    x: f64,
    z0: f64,
    z1: f64,
    d: f64,
    ap: f64,
    over: f64,
    clear: f64,
) -> Option<(Vec<LStep>, [f64; 2])> {
    let r = 0.5 * d;
    let (za, zb) = (z0 + r, z1 - r);
    if za > zb {
        return None;
    }
    // the flat's half chord on the bar, and the cutter past it on both sides
    let half = (top * top - x * x).max(0.0).sqrt() + r + clear;
    let s0 = top + clear;
    let n = ((top - x) / ap).ceil().max(1.0) as usize;
    let nz = (((zb - za) / over).ceil().max(0.0) as usize) + 1;
    let mut out = Vec::new();
    for k in 1..=n {
        let xl = if k == n {
            x
        } else {
            top - (top - x) * k as f64 / n as f64
        };
        out.push(LStep::Rapid([s0, -half, za]));
        out.push(LStep::Feed([xl, -half, za]));
        for j in 0..nz {
            let z = if j + 1 == nz {
                zb
            } else {
                za + (zb - za) * j as f64 / (nz - 1).max(1) as f64
            };
            let y = if j.is_multiple_of(2) { half } else { -half };
            if j > 0 {
                out.push(LStep::Feed([xl, -y, z]));
            }
            out.push(LStep::Feed([xl, y, z]));
        }
        let yend = if (nz - 1).is_multiple_of(2) { half } else { -half };
        out.push(LStep::Feed([s0, yend, zb]));
        out.push(LStep::Rapid([s0, 0.0, zb]));
    }
    Some((out, [s0, za]))
}

/// A live tool as an op uses it: its library id, cutter diameter, reach from its tip, speed
/// (rpm) and feed (mm/min).
#[derive(Clone, Debug, PartialEq)]
pub struct LiveTool {
    pub id: String,
    pub d: f64,
    pub len: f64,
    pub rpm: f64,
    pub f: f64,
}

/// How far from the stock a live op starts and ends.
pub const CLEAR: f64 = 2.0;

/// The lathe must turn the spindle to C and drive the tool (and, for a flat, move in Y): the
/// machine's record says so, and the sign of its C, without which the hole's angle on the part
/// is not known. Refused otherwise, with what is missing.
fn machine_ok(s: &Setup, tool: &LiveTool, c: f64, needs_y: bool) -> Result<(), OpError> {
    let m = s.machine.as_ref().ok_or_else(|| {
        OpError::Geometry(
            "a live op needs the setup's `machine:`, a lathe whose record has a C axis on its spindle and live tools: the angle the hole is made at depends on its C"
                .into(),
        )
    })?;
    let (_, range) = m.c.ok_or_else(|| {
        OpError::Geometry(format!(
            "the machine `{}` has no C axis on its spindle (`c_joint`)",
            m.name
        ))
    })?;
    let rpm = m.live.ok_or_else(|| {
        OpError::Geometry(format!(
            "the machine `{}` has no live tools (its turret's `live`)",
            m.name
        ))
    })?;
    if needs_y && m.y.is_none() {
        return Err(OpError::Geometry(format!(
            "the machine `{}` has no Y axis: a flat needs one (polar interpolation, G112, comes later)",
            m.name
        )));
    }
    if let Some([lo, hi]) = range
        && !(c >= lo && c <= hi)
    {
        return Err(OpError::Geometry(format!(
            "C {c} is outside the machine's C travel {lo} to {hi}"
        )));
    }
    if let Some([lo, hi]) = rpm
        && !(tool.rpm >= lo && tool.rpm <= hi)
    {
        return Err(OpError::Tool(format!(
            "{} rpm is outside the live tools' {lo} to {hi} rpm",
            tool.rpm
        )));
    }
    if !(tool.d > 0.0 && tool.len > 0.0 && tool.rpm > 0.0 && tool.f > 0.0) {
        return Err(OpError::Tool(format!(
            "`{}`: its diameter, reach, speed and feed must be above 0",
            tool.id
        )));
    }
    Ok(())
}

fn path(
    name: String,
    tool: &LiveTool,
    t: u32,
    kind: LiveKind,
    c: f64,
    start: [f64; 2],
    moves: Vec<LStep>,
) -> OpPath {
    OpPath {
        name,
        tool: section_tool(&tool.id, kind, tool.d, tool.len),
        t,
        spindle: Spindle::Rpm(tool.rpm),
        f: 0.0,
        leave: 0.0,
        start,
        steps: vec![],
        removal: None,
        coolant: None,
        live: Some(Live {
            kind,
            c,
            rpm: tool.rpm,
            f: tool.f,
            d: tool.d,
            len: tool.len,
            moves,
        }),
    }
}

/// A drilled hole with C held at `c`: radial at z = `at`, to radius `to` (0: to the axis; below
/// 0: through, past the axis); axial at radius `at` in the face, to z = `to`.
pub fn hole(
    s: &Setup,
    tool: &LiveTool,
    t: u32,
    kind: LiveKind,
    at: f64,
    c: f64,
    to: f64,
    peck: f64,
) -> Result<OpPath, OpError> {
    machine_ok(s, tool, c, false)?;
    let top = match kind {
        LiveKind::Radial => s.bar_r.max(s.grip_r.unwrap_or(0.0)),
        LiveKind::Axial => s.bar_front,
    };
    if !(to < top) {
        return Err(OpError::Geometry(format!(
            "nothing to drill: {to} is not inside the stock ({top})"
        )));
    }
    if kind == LiveKind::Radial && !(to > -top) {
        return Err(OpError::Geometry(format!(
            "the hole goes past the stock's far side ({to} below {})",
            -top
        )));
    }
    let (moves, start) = drill(kind, at, top, to, CLEAR, peck);
    let what = match kind {
        LiveKind::Radial => format!("cross hole at z = {at}, C {c}"),
        LiveKind::Axial => format!("face hole at r = {at}, C {c}"),
    };
    Ok(path(what, tool, t, kind, c, start, moves))
}

/// A flat at distance `x` from the axis from z0 to z1, C held at `c` (needs Y).
pub fn flat_op(
    s: &Setup,
    tool: &LiveTool,
    t: u32,
    c: f64,
    x: f64,
    z0: f64,
    z1: f64,
    ap: f64,
    over: f64,
) -> Result<OpPath, OpError> {
    machine_ok(s, tool, c, true)?;
    let top = s.bar_r.max(s.grip_r.unwrap_or(0.0));
    if !(x >= 0.0 && x < top) {
        return Err(OpError::Geometry(format!(
            "the flat at {x} is not inside the stock's radius {top}"
        )));
    }
    let (z0, z1) = (z0.min(z1), z0.max(z1));
    if !(ap > 0.0 && over > 0.0 && over <= tool.d) {
        return Err(OpError::Geometry(format!(
            "step: and over: must be above 0, over: at most the cutter's {} mm",
            tool.d
        )));
    }
    let (moves, start) = flat(top, x, z0, z1, tool.d, ap, over, CLEAR).ok_or_else(|| {
        OpError::Geometry(format!(
            "the flat from z = {z0} to {z1} is narrower than the cutter's {} mm",
            tool.d
        ))
    })?;
    Ok(path(
        format!("flat at {x} from z = {z0} to {z1}, C {c}"),
        tool,
        t,
        LiveKind::Radial,
        c,
        start,
        moves,
    ))
}

/// The checker's frame for a live op, as rows taking the part's (x, y, z) to it, given the part
/// turned by C first (`pose::Turn::about_z(c)`, done by the caller): radial: setup x = Y,
/// y = Z, z = X (the tool's axis up, a quarter turn, exact); axial: the identity. And a point of
/// the tool's path (x, y, z) in that frame, exactly (a permutation).
pub fn frame(kind: LiveKind) -> [[i8; 3]; 3] {
    match kind {
        LiveKind::Radial => [[0, 1, 0], [0, 0, 1], [1, 0, 0]],
        LiveKind::Axial => [[1, 0, 0], [0, 1, 0], [0, 0, 1]],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cross_hole_pecks_and_ends_where_it_started() {
        let (m, start) = drill(LiveKind::Radial, -10.0, 12.0, 0.0, 2.0, 5.0);
        assert_eq!(start, [14.0, -10.0]);
        assert_eq!(m.last(), Some(&LStep::Feed([14.0, 0.0, -10.0])));
        let deepest = m
            .iter()
            .map(|s| match s {
                LStep::Feed(p) | LStep::Rapid(p) => p[0],
            })
            .fold(f64::INFINITY, f64::min);
        assert_eq!(deepest, 0.0);
        // every move along the hole's axis: y 0, z at the hole
        assert!(
            m.iter()
                .all(|s| matches!(s, LStep::Feed(p) if p[1] == 0.0 && p[2] == -10.0))
        );
    }

    #[test]
    fn a_flat_ends_at_y0_above_the_bar() {
        let (m, _) = flat(10.0, 7.0, -20.0, -5.0, 8.0, 2.0, 3.0, 1.0).unwrap();
        // the cutter's side stays within the flat's ends
        assert!(m.iter().all(|s| match s {
            LStep::Feed(p) | LStep::Rapid(p) => p[2] >= -16.0 && p[2] <= -9.0,
        }));
        assert!(flat(10.0, 7.0, -20.0, -15.0, 8.0, 2.0, 3.0, 1.0).is_none());
        match m.last() {
            Some(LStep::Rapid(p)) => assert_eq!((p[0], p[1]), (11.0, 0.0)),
            x => panic!("{x:?}"),
        }
        let low = m
            .iter()
            .map(|s| match s {
                LStep::Feed(p) | LStep::Rapid(p) => p[0],
            })
            .fold(f64::INFINITY, f64::min);
        assert_eq!(low, 7.0);
    }

    #[test]
    fn the_section_of_a_radial_tool_reaches_out_from_its_tip() {
        let t = section_tool("d6", LiveKind::Radial, 6.0, 40.0);
        assert_eq!(
            t.bodies[0].core,
            vec![[0.0, -3.0], [40.0, -3.0], [40.0, 3.0], [0.0, 3.0]]
        );
    }
}
