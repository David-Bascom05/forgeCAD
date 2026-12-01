//! Toolpath quality: what forge-cam's certified paths are like to run. Per op and per program:
//!
//! - cycle time on a machine's timeline (forge-machine: `t_min`, a lower bound from the feeds and
//!   rapid rates, and `t_stop`, exact stops with trapezoidal acceleration), tool changes included;
//! - radial engagement (engagement angle φ and ae/D) through every cutting piece, its maximum and
//!   its time distribution; climb, conventional and slotting time;
//! - the chip: the maximum chip thickness the programmed feed gives at that engagement
//!   (hex = fz · max cos θ over the engaged edge, i.e. after radial chip thinning), against the
//!   cutting data's feed per tooth for the tool's diameter;
//! - material removal: volume, MRR, and the share of feed time spent in air;
//! - links: rapid distance, retracts, straight plunges into material, ramps, sharp corners at feed;
//! - load: Kienzle (kc = kc1.1 · hm^−mc) tangential force per tooth and spindle power, against
//!   the spindle's power curve.
//!
//! The stock is a height map (map.rs) over the setup's stock box: a measurement model within
//! about a cell of the exact sweep. Spindle rotation is taken as M03 (clockwise from above), so
//! material right of the direction of travel is climb. Everything here is deterministic.
pub mod crazy;
use forge_math::ipow::Powi as _;
pub mod endstate;
pub mod foreign;
pub mod map;

use forge_cam::ops::{PMove, Phase};
use forge_cam_lang::Cam;
use forge_tooling::Kind;
use map::{HeightMap, Profile};
use std::fmt::Write as _;
use std::path::Path;

/// What the harness is asked.
#[derive(Clone, Debug, Default)]
pub struct Config {
    /// Cell size of the height map (mm); None: from the smallest tool (D/60, in [0.02, 0.1]).
    pub cell: Option<f64>,
    /// The machine whose timeline gives cycle time; None: the setup's own.
    pub machine: Option<String>,
    /// Feeds to run ops at instead of their own, by op name: (name, cut mm/min, plunge mm/min).
    /// Straight-down feed moves take the plunge feed, every other feed move the cut feed; the
    /// planned moves and the posted text alike (to compare paths at another program's feeds).
    pub feeds: Vec<(String, f64, f64)>,
    /// The lookahead planner's settings for t_la (None: forge-machine's grbl defaults).
    pub lookahead: Option<forge_machine::lookahead::LookAhead>,
}

/// `moves` with every feed set from (cut, plunge): straight-down moves the plunge feed.
pub fn override_moves(start: [f64; 3], moves: &[PMove], cut: f64, plunge: f64) -> Vec<PMove> {
    let mut at = start;
    moves
        .iter()
        .map(|m| {
            let out = match *m {
                PMove::Line { to, phase, .. } => {
                    let down = to[2] < at[2] && (to[0] - at[0]).abs() < 1e-9 && (to[1] - at[1]).abs() < 1e-9;
                    PMove::Line {
                        to,
                        f: if down { plunge } else { cut },
                        phase,
                    }
                }
                PMove::Arc { to, c, cw, .. } => PMove::Arc { to, c, cw, f: cut },
                PMove::Cycle { .. } | PMove::Rapid { .. } | PMove::Probe { .. } => *m,
            };
            match *m {
                PMove::Rapid { to } | PMove::Line { to, .. } | PMove::Arc { to, .. } => at = to,
                PMove::Probe { to, back: false, .. } => at = to,
                _ => {}
            }
            out
        })
        .collect()
}

/// A posted program's text with the feeds of the lines `who` gives an override for (by 1-based
/// line) set to it: on every feed motion line (G1 G2 G3 modal) its F replaced, straight-down Z
/// moves at the plunge feed. Comments and rapids are left as they are.
pub fn override_text(text: &str, who: &dyn Fn(usize) -> Option<(f64, f64)>) -> String {
    let mut out = String::with_capacity(text.len() + text.len() / 8);
    let mut g = 0u32;
    let mut z = f64::INFINITY;
    for (i, line) in text.lines().enumerate() {
        // the words outside comments
        let mut code = String::new();
        let mut depth = 0;
        for ch in line.chars() {
            match ch {
                '(' => depth += 1,
                ')' => depth -= 1,
                _ if depth == 0 => code.push(ch),
                _ => {}
            }
        }
        if code.contains(';') {
            code.truncate(code.find(';').unwrap());
        }
        let up = code.to_uppercase();
        let words: Vec<(char, String)> = {
            let mut w = Vec::new();
            let cs: Vec<char> = up.chars().collect();
            let mut k = 0;
            while k < cs.len() {
                if cs[k].is_ascii_alphabetic() {
                    let l = cs[k];
                    let mut v = String::new();
                    k += 1;
                    while k < cs.len()
                        && (cs[k].is_ascii_digit() || cs[k] == '.' || cs[k] == '-' || cs[k] == '+')
                    {
                        v.push(cs[k]);
                        k += 1;
                    }
                    w.push((l, v));
                } else {
                    k += 1;
                }
            }
            w
        };
        for (l, v) in &words {
            if *l == 'G'
                && let Ok(n) = v.parse::<f64>()
                && (n == 0.0 || n == 1.0 || n == 2.0 || n == 3.0)
            {
                g = n as u32;
            }
        }
        let has = |c: char| words.iter().any(|(l, _)| *l == c);
        let nz = words
            .iter()
            .find(|(l, _)| *l == 'Z')
            .and_then(|(_, v)| v.parse::<f64>().ok());
        let motion = has('X') || has('Y') || has('Z');
        let ov = who(i + 1);
        if let (Some((cut, plunge)), true, true) = (ov, motion, g >= 1) {
            let down = !has('X') && !has('Y') && nz.is_some_and(|v| v < z) && g == 1;
            // the line without its F word
            let mut kept = String::new();
            let cs: Vec<char> = line.chars().collect();
            let mut k = 0;
            let mut depth = 0;
            while k < cs.len() {
                let ch = cs[k];
                if ch == '(' {
                    depth += 1;
                }
                if ch == ')' {
                    depth -= 1;
                }
                if depth == 0 && (ch == 'F' || ch == 'f') {
                    k += 1;
                    while k < cs.len() && (cs[k].is_ascii_digit() || cs[k] == '.') {
                        k += 1;
                    }
                    continue;
                }
                kept.push(ch);
                k += 1;
            }
            let f = if down { plunge } else { cut };
            out.push_str(kept.trim_end());
            out.push_str(&format!(" F{f:.1}"));
        } else {
            out.push_str(line);
        }
        out.push('\n');
        if let Some(v) = nz {
            z = v;
        }
    }
    out
}

/// Engagement-angle bins (degrees), upper ends: air is φ = 0.
pub const PHI_BINS: [f64; 6] = [30.0, 60.0, 90.0, 120.0, 150.0, 180.0 + 1e-9];

/// One move of an op's path, for colouring it: the heaviest engagement its cutting pieces met.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct MoveQ {
    /// Which of the op's paths (`OpOut::paths`) and which move of it (`OpPath::moves`).
    pub path: usize,
    pub mv: usize,
    /// Engagement angle, degrees (0: air or not a side-cutting tool).
    pub phi: f64,
    /// Max chip thickness after thinning, mm.
    pub hex: f64,
    /// hex / the cutting data's fz (1 = the target chip).
    pub load: f64,
    /// The move's length in plan (mm, along an arc) and whether it keeps one height (a level
    /// move: not a plunge, ramp or helix turn that descends).
    pub len_xy: f64,
    pub level: bool,
}

#[derive(Clone, Debug, Default)]
pub struct OpQ {
    pub name: String,
    /// The setup it belongs to (as `OpOut::setup`).
    pub setup: usize,
    pub kind: String,
    pub status: String,
    /// Why it was refused (as the op reports it).
    pub refusal: Option<String>,
    pub tool: String,
    pub d: f64,
    pub flutes: u32,
    pub rpm: f64,
    pub moves: usize,
    /// Path lengths (mm): at feed meeting material, at feed in air, at rapid.
    pub len_cut: f64,
    pub len_air: f64,
    pub len_rapid: f64,
    /// Of len_air: at feed on a cutting move (not a link, hop or plunge), and of that, where the
    /// tool's axis stood in stock when the op began (passing again over what the op itself cut).
    pub len_air_cut: f64,
    pub len_recut: f64,
    /// Links and hops at feed (mm), material met or not.
    pub len_link: f64,
    /// Times from length / feed (s).
    pub t_cut: f64,
    pub t_air: f64,
    /// Timeline times of the op's blocks (s), tool change included.
    pub t_min: f64,
    pub t_stop: f64,
    /// The lookahead planner's estimate (forge-machine lookahead: grbl's planner), op's blocks.
    pub t_la: f64,
    /// The cycle-time ESTIMATE of the op's blocks (s): forge-machine's jerk-limited planner
    /// (`seg_scurve`), tool change included. Shown only beside `t_min`, the lower bound.
    pub t_scurve: f64,
    pub retracts: usize,
    pub plunges: usize,
    pub ramps: usize,
    pub cycles: usize,
    /// Direction changes at feed of more than 30° and more than 90°, and the largest (degrees).
    pub corners30: usize,
    pub corners90: usize,
    pub turn_max: f64,
    /// Whether the side-engagement numbers apply (a side-cutting mill).
    pub side: bool,
    pub phi_max: f64,
    pub phi_mean: f64,
    /// Time share of cutting in each PHI_BINS bin.
    pub phi_hist: [f64; 6],
    /// Time shares of side cutting: climb, conventional, slotting (material at both extremes of the
    /// front half: the tool cuts both walls).
    pub climb: f64,
    pub conventional: f64,
    pub slotting: f64,
    /// Feed per tooth the cutting data asks for this diameter (mm).
    pub fz_target: f64,
    /// The op's own resolved chip targets (forge-cam-lang `resolved`): the chip held at a full
    /// cut (`chip`, its class factor already in for finish), and for a rough op the slot chip
    /// times its class factor, the target where a sample engages under 90° (engagement feed's
    /// rule). 0: not resolved (thin/thick then fall back to fz_target).
    pub fz_class: f64,
    pub fz_class_rough: f64,
    /// Max chip thickness after thinning: min, time-weighted mean, max (mm).
    pub hex_min: f64,
    pub hex_mean: f64,
    pub hex_max: f64,
    /// The chip that 99% of the side-cutting time is at or under (mm): hex_max without the
    /// slivers a few cells wide.
    pub hex_p99: f64,
    /// Time shares with hex < 0.5 fz_target (rubbing) and > 1.25 fz_target (overload).
    pub thin: f64,
    pub thick: f64,
    pub removed: f64,
    /// Mean MRR over the cutting time (mm³/min).
    pub mrr: f64,
    /// Kienzle tangential force per tooth, peak (N); spindle power peak (kW) and the spindle's
    /// power at the op's speed (kW, 0 = unknown).
    pub fc_max: f64,
    pub p_max: f64,
    pub p_avail: f64,
    /// Rapid pieces that met material (a certified path has none).
    pub rapid_cuts: usize,
    /// Feed pieces at FAST_FEED or more that met material (a link or hop at the link feed
    /// meeting stock the planner's map did not show), and the first such piece's end.
    pub fast_cuts: usize,
    pub fast_cut_at: Option<[f64; 3]>,
    /// Per move with feed (rapids and cycles left out), in path order.
    pub moves_q: Vec<MoveQ>,
    /// Hole cycles: the feed per spindle revolution (mm/rev), the least over the op's tools
    /// (spot, drill, tap).
    pub f_rev: f64,
}

#[derive(Clone, Debug, Default)]
pub struct ProgQ {
    pub name: String,
    /// The setups it runs (as `ProgramOut::setups`).
    pub setups: Vec<usize>,
    pub machine: String,
    pub t_min: f64,
    pub t_stop: f64,
    pub t_la: f64,
    /// The estimate (forge-machine's `t_scurve`: tool changes, dwells, indexes counted).
    pub t_scurve: f64,
    pub tool_changes: usize,
    pub accel_missing: bool,
    pub violations: usize,
    pub error: Option<String>,
}

#[derive(Clone, Debug, Default)]
pub struct JobQ {
    pub file: String,
    pub ok: bool,
    pub cell: f64,
    pub ops: Vec<OpQ>,
    pub progs: Vec<ProgQ>,
    pub errors: Vec<String>,
    /// The stock after every op, per setup (as `OpQ::setup`; a foreign program's is setup 0).
    pub ends: Vec<Option<HeightMap>>,
}

fn dist(a: [f64; 3], b: [f64; 3]) -> f64 {
    ((a[0] - b[0]).ipow(2) + (a[1] - b[1]).ipow(2) + (a[2] - b[2]).ipow(2)).sqrt()
}

/// A path move cut into straight pieces no longer than `l` (arcs by chords).
fn pieces(from: [f64; 3], m: &PMove, l: f64) -> Vec<[f64; 3]> {
    match *m {
        PMove::Rapid { to } | PMove::Line { to, .. } => {
            let n = (dist(from, to) / l).ceil().max(1.0) as usize;
            (1..=n)
                .map(|k| {
                    let s = k as f64 / n as f64;
                    [
                        from[0] + s * (to[0] - from[0]),
                        from[1] + s * (to[1] - from[1]),
                        from[2] + s * (to[2] - from[2]),
                    ]
                })
                .collect()
        }
        PMove::Arc { to, c, cw, .. } => {
            let r = ((from[0] - c[0]).ipow(2) + (from[1] - c[1]).ipow(2)).sqrt();
            let a0 = forge_math::dmath::atan2(from[1] - c[1], from[0] - c[0]);
            let a1 = forge_math::dmath::atan2(to[1] - c[1], to[0] - c[0]);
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
            // same point: a full turn; otherwise sw in (−2π, 0) or (0, 2π)
            let n = ((sw.abs() * r).max(dist(from, to)) / l).ceil().max(1.0) as usize;
            (1..=n)
                .map(|k| {
                    let s = k as f64 / n as f64;
                    if k == n {
                        return to;
                    }
                    let (sn, cs) = forge_math::dmath::sin_cos(a0 + s * sw);
                    [c[0] + r * cs, c[1] + r * sn, from[2] + s * (to[2] - from[2])]
                })
                .collect()
        }
        PMove::Cycle { .. } => vec![],
        // a probe cuts nothing
        PMove::Probe { .. } => vec![],
    }
}

fn profile(t: &forge_tooling::Tool) -> Profile {
    let r = 0.5 * t.dc;
    match t.kind {
        Kind::Ball => Profile::Ball { r },
        Kind::Bull => Profile::Bull { r, re: t.re.min(r) },
        Kind::Chamfer | Kind::Spot | Kind::Countersink | Kind::Engrave | Kind::Drill => {
            let half = if t.angle > 0.0 { 0.5 * t.angle } else { 59.0 };
            Profile::Cone {
                r,
                tip: 0.5 * t.tip_d,
                half: half.to_radians(),
            }
        }
        _ => Profile::Bull { r, re: t.re.min(r) },
    }
}

pub(crate) fn side_mill(k: Kind) -> bool {
    matches!(k, Kind::Flat | Kind::Bull | Kind::Ball | Kind::Slot)
}

/// Power (kW) of a spindle curve at rpm, linear between points; 0 if the curve is empty.
fn power_at(curve: &[[f64; 2]], rpm: f64) -> f64 {
    if curve.is_empty() {
        return 0.0;
    }
    if rpm <= curve[0][0] {
        return curve[0][1];
    }
    for w in curve.windows(2) {
        if rpm <= w[1][0] {
            let f = (rpm - w[0][0]) / (w[1][0] - w[0][0]).max(1e-12);
            return w[0][1] + f * (w[1][1] - w[0][1]);
        }
    }
    curve[curve.len() - 1][1]
}

/// The material threshold: a piece that removes less is in air (mm³).
const AIR_VOL: f64 = 1e-4;

/// A feed at or above this (mm/min) is a link's, not a cut's: no piece at it may meet material.
pub const FAST_FEED: f64 = 5000.0;
/// A point of the edge is in material if the stock there is this far above the tip (mm).
const EPS_Z: f64 = 1e-3;

/// Measures one machining document.
pub fn measure(path: &Path, cfg: &Config) -> JobQ {
    let file = path.display().to_string();
    let src = match std::fs::read_to_string(path) {
        Ok(s) => s,
        Err(e) => {
            return JobQ {
                file,
                errors: vec![e.to_string()],
                ..JobQ::default()
            };
        }
    };
    let dir = path.parent().unwrap_or(Path::new("."));
    if forge_turn_lang::is_turning(&src) {
        return measure_turn(&forge_turn_lang::run(&src, dir), file);
    }
    let cam = forge_cam_lang::run(&src, dir);
    measure_cam(&cam, file, cfg)
}

/// A turning document: its ops as built or refused (coverage); the path measures here are
/// milling's (engagement round a cutter), so a turned op's numbers are left at zero.
pub fn measure_turn(cam: &forge_turn_lang::TurnCam, file: String) -> JobQ {
    let mut job = JobQ {
        file,
        ok: cam.ok,
        errors: cam.errors.clone(),
        ..JobQ::default()
    };
    for o in &cam.ops {
        job.ops.push(OpQ {
            name: o.name.clone(),
            kind: o.kind.clone(),
            status: o.status.clone(),
            refusal: o.refusal.clone(),
            moves: o.moves,
            ..OpQ::default()
        });
    }
    for p in &cam.programs {
        job.progs.push(ProgQ {
            name: p.name.clone(),
            error: p
                .error
                .clone()
                .or_else(|| p.text.is_none().then(|| "no program text".into())),
            ..ProgQ::default()
        });
    }
    job
}

/// Coverage: per document, the ops certified of all, and each refusal with its reason.
pub fn coverage(jobs: &[JobQ]) -> String {
    let mut o = String::new();
    let (mut built, mut all) = (0, 0);
    for j in jobs {
        let b = j.ops.iter().filter(|q| q.status == "built").count();
        built += b;
        all += j.ops.len();
        let _ = writeln!(o, "{}: {b} of {} ops certified", j.file, j.ops.len());
        for q in j.ops.iter().filter(|q| q.status != "built") {
            let _ = writeln!(
                o,
                "  {} {} {}: {}",
                q.name,
                q.kind,
                q.status,
                q.refusal.as_deref().unwrap_or("(no reason given)")
            );
        }
        for e in &j.errors {
            let _ = writeln!(o, "  error: {e}");
        }
    }
    let _ = writeln!(o, "all: {built} of {all} ops certified");
    o
}

pub fn measure_cam(cam: &Cam, file: String, cfg: &Config) -> JobQ {
    measure_cam_unless(cam, file, cfg, &|| false).expect("never stopped")
}

/// `measure_cam`, given up (None) once `stop` says so, asked before each op and before the
/// timeline: the app measures a run after showing it, and a measure of a run an edit has
/// replaced is not wanted (nor should it hold the cores the new run needs). Not stopped, it is
/// `measure_cam`'s job, exactly.
/// What measuring reads of a run, all of it (`measure_view` and `timeline` see nothing else):
/// its `Debug` text is a complete key for a memo of the measure. Borrowed from the `Cam`, by the
/// names `Cam` gives them, so the measuring code reads it as it read the `Cam`; a read of
/// anything more fails to compile until it is added here, and with it to the key.
#[derive(Clone, Debug)]
pub struct CamView<'a> {
    pub ok: bool,
    pub errors: &'a [String],
    pub ops: Vec<OpView<'a>>,
    pub programs: Vec<ProgView<'a>>,
    tools: &'a [forge_cam::ops::ToolUse],
    setups: Vec<forge_cam_lang::SetupView<'a>>,
    /// Each setup's material group's cutting data (`cutting_group`), by name.
    groups: Vec<(&'a str, Option<&'a forge_tooling::feeds::Group>)>,
}

/// An op as measuring reads it (`Cam::ops`).
#[derive(Clone, Debug)]
pub struct OpView<'a> {
    pub name: &'a str,
    pub kind: &'a str,
    pub setup: usize,
    pub tool: Option<usize>,
    pub paths: &'a [forge_cam::ops::OpPath],
    pub feeds: Option<forge_tooling::feeds::Feeds>,
    pub resolved: Option<&'a forge_tooling::resolve::Resolved>,
    pub status: &'a str,
    pub refusal: Option<&'a str>,
    pub moves: usize,
}

/// A program as measuring reads it (`Cam::programs`).
#[derive(Clone, Debug)]
pub struct ProgView<'a> {
    pub name: &'a str,
    pub setups: &'a [usize],
    pub post: &'a str,
    pub text: Option<&'a str>,
    pub error: Option<&'a str>,
    /// Posted in inches: the control reads it in inches.
    pub inch: bool,
    /// The user's own post's source, when the program was posted with one.
    pub post_src: Option<&'a str>,
}

impl<'a> CamView<'a> {
    pub fn of(cam: &'a Cam) -> CamView<'a> {
        let setups: Vec<_> = (0..).map_while(|i| cam.setup_view(i)).collect();
        let mut groups: Vec<(&'a str, Option<&'a forge_tooling::feeds::Group>)> = vec![];
        for sv in &setups {
            if !groups.iter().any(|(g, _)| *g == sv.group) {
                groups.push((sv.group, cam.cutting_group(sv.group)));
            }
        }
        CamView {
            ok: cam.ok,
            errors: &cam.errors,
            ops: cam
                .ops
                .iter()
                .map(|o| OpView {
                    name: &o.name,
                    kind: o.kind,
                    setup: o.setup,
                    tool: o.tool,
                    paths: &o.paths,
                    feeds: o.feeds,
                    resolved: o.resolved.as_ref(),
                    status: o.status,
                    refusal: o.refusal.as_deref(),
                    moves: o.moves,
                })
                .collect(),
            programs: cam
                .programs
                .iter()
                .map(|p| ProgView {
                    name: &p.name,
                    setups: &p.setups,
                    post: &p.post,
                    text: p.text.as_deref(),
                    error: p.error.as_deref(),
                    inch: p.inch,
                    post_src: p.post_file.as_ref().map(|(_, s)| s.as_str()),
                })
                .collect(),
            tools: cam.tool_uses(),
            setups,
            groups,
        }
    }

    pub fn tool_uses(&self) -> &'a [forge_cam::ops::ToolUse] {
        self.tools
    }

    pub fn setup_view(&self, i: usize) -> Option<forge_cam_lang::SetupView<'a>> {
        self.setups.get(i).copied()
    }

    /// A setup's group's cutting data (only setups' groups are asked: each is kept above).
    pub fn cutting_group(&self, g: &str) -> Option<&'a forge_tooling::feeds::Group> {
        let k = self.groups.iter().find(|(n, _)| *n == g);
        debug_assert!(k.is_some(), "cutting_group({g}): not a setup's group");
        k.and_then(|(_, x)| *x)
    }
}

/// `measure_view` of the run's view.
pub fn measure_cam_unless(cam: &Cam, file: String, cfg: &Config, stop: &dyn Fn() -> bool) -> Option<JobQ> {
    measure_view(&CamView::of(cam), file, cfg, stop)
}

/// `measure_cam_unless` of what it reads of the run (`CamView`): the same answer.
pub fn measure_view(cam: &CamView, file: String, cfg: &Config, stop: &dyn Fn() -> bool) -> Option<JobQ> {
    let tools = cam.tool_uses();
    let dmin = cam
        .ops
        .iter()
        .filter_map(|o| o.tool.map(|t| tools[t].tool.dc))
        .fold(f64::INFINITY, f64::min);
    let cell = cfg.cell.unwrap_or_else(|| {
        if dmin.is_finite() {
            (dmin / 60.0).clamp(0.02, 0.1)
        } else {
            0.1
        }
    });
    let mut job = JobQ {
        file,
        ok: cam.ok,
        cell,
        errors: cam.errors.to_vec(),
        ..JobQ::default()
    };
    let mlib = forge_machine::library::Library::with_builtin();
    let mut maps: Vec<Option<HeightMap>> = Vec::new();
    for op in &cam.ops {
        if stop() {
            return None;
        }
        let Some(sv) = cam.setup_view(op.setup) else {
            continue;
        };
        if maps.len() <= op.setup {
            maps.resize_with(op.setup + 1, || None);
        }
        if std::env::var_os("FORGE_QUALITY_STOCK").is_some() {
            eprintln!("stock {:?} {:?}", sv.stock.min, sv.stock.max);
        }
        let m = maps[op.setup].get_or_insert_with(|| HeightMap::new(sv.stock.min, sv.stock.max, cell));
        let group = cam.cutting_group(sv.group);
        let mdef = mlib.get(cfg.machine.as_deref().unwrap_or(sv.machine)).ok();
        let curve: Vec<[f64; 2]> = mdef
            .and_then(|d| d.spindles.first())
            .map(|s| s.power.clone())
            .unwrap_or_default();
        let mut q = OpQ {
            name: op.name.to_string(),
            setup: op.setup,
            kind: op.kind.to_string(),
            status: op.status.to_string(),
            refusal: op.refusal.map(str::to_string),
            moves: op.moves,
            hex_min: f64::INFINITY,
            ..OpQ::default()
        };
        if let Some(ti) = op.tool {
            let t = &tools[ti].tool;
            q.tool = t.id.clone();
            q.d = t.dc;
            q.flutes = t.nof.max(1);
            q.side = side_mill(t.kind);
            q.fz_target = group.map(|g| g.fz_at(t.dc)).unwrap_or(0.0);
        }
        if let Some(r) = op.resolved.as_ref().filter(|r| r.held_chip) {
            q.fz_class = r.chip.v;
            q.fz_class_rough = match &r.class {
                Some((name, f)) if name == "rough" && r.slot_chip.is_finite() => r.slot_chip * f,
                _ => r.chip.v,
            };
        }
        let ov = cfg
            .feeds
            .iter()
            .find(|(n, ..)| *n == op.name)
            .map(|(_, c, p)| (*c, *p));
        let owned: Vec<Vec<PMove>> = op
            .paths
            .iter()
            .map(|p| match ov {
                Some((c, pl)) => override_moves(p.start, &p.moves, c, pl),
                None => p.moves.clone(),
            })
            .collect();
        let paths: Vec<PathIn> = op
            .paths
            .iter()
            .zip(&owned)
            .map(|(p, mvs)| PathIn {
                tool: &tools[p.tool].tool,
                // as the post does (forge-cam-lang): the path's speed, else the op's feeds', else 3000
                rpm: if p.rpm > 0.0 {
                    p.rpm
                } else {
                    op.feeds.map(|f| f.rpm).unwrap_or(3000.0)
                },
                start: p.start,
                moves: mvs,
            })
            .collect();
        job.ops
            .push(measure_op_unless(q, &paths, m, group, &curve, cell, stop)?);
    }
    if stop() {
        return None;
    }
    timeline(cam, cfg, &mlib, &mut job);
    job.ends = maps;
    Some(job)
}

/// One op's paths as measurement needs them.
pub struct PathIn<'a> {
    pub tool: &'a forge_tooling::Tool,
    /// The spindle speed the post gives the path (rpm).
    pub rpm: f64,
    pub start: [f64; 3],
    pub moves: &'a [PMove],
}

/// Measures one op's paths on the stock `m` (lowered as they cut), `q` holding its name, tool and
/// target already.
pub fn measure_op(
    q: OpQ,
    paths: &[PathIn],
    m: &mut HeightMap,
    group: Option<&forge_tooling::feeds::Group>,
    curve: &[[f64; 2]],
    cell: f64,
) -> OpQ {
    measure_op_unless(q, paths, m, group, curve, cell, &|| false).expect("never stopped")
}

/// `measure_op`, given up (None, the map left part cut) once `stop` says so, asked every 64
/// moves. Not stopped, `measure_op`'s answer exactly.
pub fn measure_op_unless(
    mut q: OpQ,
    paths: &[PathIn],
    m: &mut HeightMap,
    group: Option<&forge_tooling::feeds::Group>,
    curve: &[[f64; 2]],
    cell: f64,
    stop: &dyn Fn() -> bool,
) -> Option<OpQ> {
    let mut phi_t = 0.0; // Σ φ dt
    let mut side_t = 0.0; // time of side-engaged cutting
    let mut hex_t = 0.0;
    let mut hex_tt = 0.0;
    let mut hexes: Vec<(f64, f64)> = Vec::new();
    let mut tiles = map::Tiles::of(m);
    // the stock as the op found it: a cutting move's air over it is a re-cut
    let m0 = m.clone();
    for (pi, p) in paths.iter().enumerate() {
        let prof = profile(p.tool);
        let r = prof.r();
        let flutes = p.tool.nof.max(1) as f64;
        let rpm = p.rpm;
        q.rpm = rpm;
        q.p_avail = power_at(curve, rpm);
        let l = cell.max((0.25 * r).min(0.5));
        let mut at = p.start;
        // the last feed direction (xy), for corners
        let mut last_dir: Option<[f64; 2]> = None;
        let mut was_descending = false;
        for (mi, mv) in p.moves.iter().enumerate() {
            if mi % 64 == 63 && stop() {
                return None;
            }
            let (f, phase) = match *mv {
                PMove::Rapid { .. } => (0.0, Phase::Rapid),
                PMove::Line { f, phase, .. } => (f, phase),
                PMove::Arc { f, .. } => (f, Phase::Cut),
                PMove::Cycle { holes, z, f, .. } => {
                    q.cycles += 1;
                    if rpm > 0.0 {
                        q.f_rev = if q.f_rev > 0.0 {
                            q.f_rev.min(f / rpm)
                        } else {
                            f / rpm
                        };
                    }
                    let top = [holes[0], holes[1], m.top(holes[0], holes[1]).max(z)];
                    q.removed += m.sweep_in(top, [holes[0], holes[1], z], &prof, Some(&mut tiles));
                    continue;
                }
                // a probe cuts nothing: no quality measure
                PMove::Probe { to, back, .. } => {
                    if !back {
                        at = to;
                    }
                    continue;
                }
            };
            let to = match *mv {
                PMove::Rapid { to } | PMove::Line { to, .. } | PMove::Arc { to, .. } => to,
                PMove::Cycle { .. } | PMove::Probe { .. } => unreachable!(),
            };
            let dxy = ((to[0] - at[0]).ipow(2) + (to[1] - at[1]).ipow(2)).sqrt();
            let dz = to[2] - at[2];
            if dxy < 1e-9 && dz > 0.5 {
                q.retracts += 1;
            }
            if phase == Phase::Rapid {
                q.len_rapid += dist(at, to);
                let mut a = at;
                for b in pieces(at, mv, l) {
                    if m.sweep_in(a, b, &prof, Some(&mut tiles)) > AIR_VOL {
                        q.rapid_cuts += 1;
                    }
                    a = b;
                }
                at = to;
                last_dir = None;
                was_descending = false;
                continue;
            }
            // a direction change at feed, at the move's start
            let start_dir = match *mv {
                PMove::Arc { c, cw, .. } => {
                    let (rx, ry) = (at[0] - c[0], at[1] - c[1]);
                    let n = (rx * rx + ry * ry).sqrt().max(1e-12);
                    Some(if cw { [ry / n, -rx / n] } else { [-ry / n, rx / n] })
                }
                _ if dxy > 1e-9 => Some([(to[0] - at[0]) / dxy, (to[1] - at[1]) / dxy]),
                _ => None,
            };
            if let (Some(u), Some(v)) = (last_dir, start_dir) {
                let turn = forge_math::dmath::acos_clamped(u[0] * v[0] + u[1] * v[1]).to_degrees();
                q.turn_max = q.turn_max.max(turn);
                if turn > 30.0 {
                    q.corners30 += 1;
                }
                if turn > 90.0 {
                    q.corners90 += 1;
                }
            }
            let mut moved_in = false;
            let mut mq = MoveQ {
                path: pi,
                mv: mi,
                level: dz == 0.0,
                ..MoveQ::default()
            };
            let mut mq_target: f64 = 0.0;
            let mut a = at;
            for b in pieces(at, mv, l) {
                let len = dist(a, b);
                let dt = if f > 0.0 { 60.0 * len / f } else { 0.0 };
                let pxy = ((b[0] - a[0]).ipow(2) + (b[1] - a[1]).ipow(2)).sqrt();
                mq.len_xy += pxy;
                let eng = if q.side && pxy > 1e-9 {
                    let u = [(b[0] - a[0]) / pxy, (b[1] - a[1]) / pxy];
                    Some((map::engage(m, b, u, r, EPS_Z), u))
                } else {
                    None
                };
                let removed = m.sweep_in(a, b, &prof, Some(&mut tiles));
                q.removed += removed;
                let link = matches!(phase, Phase::Link | Phase::Hop);
                if link {
                    q.len_link += len;
                }
                if removed > AIR_VOL {
                    if f >= FAST_FEED {
                        q.fast_cuts += 1;
                        q.fast_cut_at.get_or_insert(b);
                        if std::env::var_os("FORGE_QUALITY_FAST").is_some() {
                            eprintln!(
                                "fast {} f={f:.1} removed={removed:.6} a={a:?} b={b:?} mv={mv:?} side={:?}",
                                q.name,
                                eng.map(|e| (e.0.phi, e.0.ap))
                            );
                        }
                    }
                    moved_in = true;
                    q.len_cut += len;
                    q.t_cut += dt;
                    let fz = if rpm > 0.0 { f / (rpm * flutes) } else { 0.0 };
                    if let Some((e, _)) = eng.filter(|(e, _)| e.phi > 0.0) {
                        phi_t += e.phi * dt;
                        q.phi_max = q.phi_max.max(e.phi);
                        let bin = PHI_BINS.iter().position(|&hi| e.phi <= hi).unwrap_or(5);
                        q.phi_hist[bin] += dt;
                        side_t += dt;
                        // M03: material right of the travel is climb (the tooth enters
                        // it at full chip and leaves at the wall at none)
                        if e.edge_r && e.edge_l {
                            q.slotting += dt;
                        } else if e.edge_r || (!e.edge_l && e.right >= e.left) {
                            q.climb += dt;
                        } else {
                            q.conventional += dt;
                        }
                        let hex = fz * e.cos_max;
                        mq.phi = mq.phi.max(e.phi);
                        mq.hex = mq.hex.max(hex);
                        if std::env::var_os("FORGE_QUALITY_PIECES").is_some() {
                            eprintln!(
                                "piece {} f={f:.1} dt={dt:.4} phi={:.1} r={:.1} l={:.1} hex={hex:.4} ap={:.3} at={:?}",
                                q.name, e.phi, e.right, e.left, e.ap, b
                            );
                        }
                        q.hex_min = q.hex_min.min(hex);
                        q.hex_max = q.hex_max.max(hex);
                        hex_t += hex * dt;
                        hex_tt += dt;
                        hexes.push((hex, dt));
                        // the target at this sample: the op's own (rough's class chip under
                        // 90°), else the group's slot chip
                        let target = if q.fz_class > 0.0 {
                            if e.phi < 90.0 {
                                q.fz_class_rough
                            } else {
                                q.fz_class
                            }
                        } else {
                            q.fz_target
                        };
                        if hex < 0.5 * target {
                            q.thin += dt;
                        }
                        if hex > 1.25 * target {
                            q.thick += dt;
                        }
                        mq_target = mq_target.max(target);
                        if let Some(g) = group {
                            let ap = e.ap.min(p.tool.lcf.max(1e-3));
                            let hm = (fz * e.cos_mean).max(1e-4);
                            let kc = g.kc1_1 * forge_math::dmath::powf(hm, -g.mc);
                            // the width of material across the travel: r (sin θhi − sin θlo)
                            // for one arc; ae of a side cut, D for a slot
                            let ae = r * (1.0 - forge_math::dmath::cos(e.phi.to_radians())).clamp(0.0, 2.0);
                            let mrr = ap * ae * f; // mm³/min
                            q.p_max = q.p_max.max(mrr * kc / 6.0e7);
                            if hex > 0.0 {
                                let fc = g.kc1_1 * ap * forge_math::dmath::powf(hex, 1.0 - g.mc);
                                q.fc_max = q.fc_max.max(fc);
                            }
                        }
                    }
                } else {
                    q.len_air += len;
                    q.t_air += dt;
                    if !link && phase != Phase::Plunge {
                        q.len_air_cut += len;
                        if m0.top(b[0], b[1]) > b[2] + EPS_Z {
                            q.len_recut += len;
                        }
                    }
                    if std::env::var_os("FORGE_QUALITY_AIR").is_some() {
                        eprintln!("air {} {:?} f={f:.0} dt={dt:.4} at={:?}", q.name, phase, b);
                    }
                }
                a = b;
            }
            let t = if mq_target > 0.0 { mq_target } else { q.fz_target };
            if t > 0.0 {
                mq.load = mq.hex / t;
            }
            q.moves_q.push(mq);
            let descending = dz < -1e-9 && dxy >= 1e-9;
            if moved_in && dz < -1e-9 {
                if dxy < 1e-9 {
                    q.plunges += 1;
                    if std::env::var_os("FORGE_QUALITY_TRACE").is_some() {
                        eprintln!("{} plunge into material at {:?} -> {:?}", q.name, at, to);
                    }
                } else if !was_descending {
                    // a ramp entry: a run of descending moves with xy (a helix's arcs) counts once
                    q.ramps += 1;
                }
            }
            was_descending = descending;
            let end_dir = match *mv {
                PMove::Arc { c, cw, .. } => {
                    let (rx, ry) = (to[0] - c[0], to[1] - c[1]);
                    let n = (rx * rx + ry * ry).sqrt().max(1e-12);
                    Some(if cw { [ry / n, -rx / n] } else { [-ry / n, rx / n] })
                }
                _ => start_dir,
            };
            if end_dir.is_some() {
                last_dir = end_dir;
            } else if dxy < 1e-9 {
                // a pure z move breaks the run of feed moves: no corner across it
                last_dir = None;
            }
            at = to;
        }
    }
    if phi_t > 0.0 && side_t > 0.0 {
        q.phi_mean = phi_t / side_t;
        for h in &mut q.phi_hist {
            *h /= side_t;
        }
        q.climb /= side_t;
        q.conventional /= side_t;
        q.slotting /= side_t;
        q.thin /= side_t;
        q.thick /= side_t;
    }
    if hex_tt > 0.0 {
        q.hex_mean = hex_t / hex_tt;
        hexes.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut acc = 0.0;
        for (h, dt) in &hexes {
            acc += dt;
            q.hex_p99 = *h;
            if acc >= 0.99 * hex_tt {
                break;
            }
        }
    }
    if !q.hex_min.is_finite() {
        q.hex_min = 0.0;
    }
    if q.t_cut > 0.0 {
        q.mrr = q.removed / (q.t_cut / 60.0);
    }
    Some(q)
}

/// Each program on the machine: its timeline, the ops' shares by their blocks.
fn timeline(cam: &CamView, cfg: &Config, mlib: &forge_machine::library::Library, job: &mut JobQ) {
    use forge_machine::sim::{self, Cut, Happening, Setup, SimTool};
    for p in &cam.programs {
        let mut pq = ProgQ {
            name: p.name.to_string(),
            setups: p.setups.to_vec(),
            ..ProgQ::default()
        };
        let Some(text) = p.text else {
            pq.error = Some(
                p.error
                    .map(str::to_string)
                    .unwrap_or_else(|| "no program text".into()),
            );
            job.progs.push(pq);
            continue;
        };
        let mname = cfg.machine.clone().unwrap_or_else(|| {
            p.setups
                .first()
                .and_then(|&s| cam.setup_view(s))
                .map(|v| v.machine.to_string())
                .unwrap_or_default()
        });
        pq.machine = mname.clone();
        let res = (|| -> Result<sim::Timeline, String> {
            let def = mlib.get(&mname).map_err(|e| e.to_string())?;
            let dsrc = match p.post_src {
                Some(s) => s,
                None => forge_machine::gcode::Control::dialect_src(p.post)
                    .ok_or_else(|| format!("no dialect `{}`", p.post))?,
            };
            let control =
                forge_machine::gcode::Control::for_machine(def, dsrc, 1).map_err(|e| e.to_string())?;
            let control = if p.inch { control.in_inches()? } else { control };
            let mut s = Setup::new(def, control).map_err(|e| e.to_string())?;
            let letters = s.control.letters.clone();
            // G54..G59: word 0 at the machine's tip 500 − Z − H above its zero (as the generic
            // VMC's example setup); travel limits do not bear on the time
            for n in 54..=59 {
                let v = letters
                    .iter()
                    .map(|&l| if l == 'Z' { -500.0 } else { 0.0 })
                    .collect();
                s.wcs.push((n, v));
            }
            for tu in cam.tool_uses() {
                let r = 0.5 * tu.tool.dc;
                s.tools.push(SimTool {
                    t: tu.t,
                    name: tu.tool.id.clone(),
                    tip: [0.0, 0.0, -100.0],
                    body: vec![(r, 0.0, tu.tool.lcf.max(1.0))],
                    cut: Cut::Mill {
                        r,
                        corner: tu.tool.re.min(r),
                    },
                });
                s.h.push((tu.t, 100.0));
                // the wear register a compensated path (comp: "wear") is run with: nominally 0
                s.radius.push((tu.t, 0.0));
            }
            if cfg.feeds.is_empty() {
                return sim::simulate(text, &s).map_err(|e| e.to_string());
            }
            // the ops' feeds overridden: their blocks from their "(name kind)" comments on
            let heads: Vec<(String, (f64, f64))> = cam
                .ops
                .iter()
                .filter(|o| p.setups.contains(&o.setup))
                .filter_map(|o| {
                    let (_, c, pl) = cfg.feeds.iter().find(|(n, ..)| *n == o.name)?;
                    Some((format!("({} {})", o.name, o.kind), (*c, *pl)))
                })
                .collect();
            let all: Vec<String> = cam
                .ops
                .iter()
                .filter(|o| p.setups.contains(&o.setup))
                .map(|o| format!("({} {})", o.name, o.kind))
                .collect();
            let mut cur: Vec<Option<(f64, f64)>> = vec![None];
            let mut now = None;
            for line in text.lines() {
                if all.iter().any(|h| line.contains(h.as_str())) {
                    now = heads
                        .iter()
                        .find(|(h, _)| line.contains(h.as_str()))
                        .map(|(_, v)| *v);
                }
                cur.push(now);
            }
            let t2 = override_text(text, &|l| cur.get(l).copied().flatten());
            sim::simulate(&t2, &s).map_err(|e| e.to_string())
        })();
        match res {
            Ok(tl) => {
                pq.t_min = tl.t_min;
                pq.t_stop = tl.t_stop;
                // the lookahead estimate: the timeline's (grbl defaults), or re-planned with the
                // settings asked for
                let (seg_la, t_la) = match (&cfg.lookahead, mlib.get(&mname)) {
                    (Some(la), Ok(def)) => forge_machine::lookahead::plan(def, &tl, la),
                    _ => (tl.seg_la.clone(), tl.t_la),
                };
                pq.t_la = t_la;
                pq.t_scurve = tl.t_scurve;
                pq.accel_missing = tl.accel_missing;
                pq.violations = tl.violations.len();
                // text line (1-based) → op: the op whose comment "(name kind)" came last
                let names: Vec<(String, usize)> = job
                    .ops
                    .iter()
                    .enumerate()
                    .filter(|(i, _)| p.setups.contains(&cam.ops[*i].setup))
                    .map(|(i, o)| (format!("({} {})", o.name, o.kind), i))
                    .collect();
                let mut op_of = vec![None; text.lines().count() + 2];
                let mut cur = None;
                for (i, line) in text.lines().enumerate() {
                    if let Some((_, k)) = names.iter().find(|(n, _)| line.contains(n.as_str())) {
                        cur = Some(*k);
                    }
                    op_of[i + 1] = cur;
                }
                // FORGE_QUALITY_BREAKDOWN=OP: where that op's time goes, by kind of move
                if let Ok(want) = std::env::var("FORGE_QUALITY_BREAKDOWN") {
                    let mut acc: std::collections::BTreeMap<&str, (usize, f64, f64, f64)> =
                        Default::default();
                    for (si, sg) in tl.segments.iter().enumerate() {
                        let Some(Some(k)) = op_of.get(sg.line) else {
                            continue;
                        };
                        if job.ops[*k].name != want {
                            continue;
                        }
                        let dz = (sg.q1.get(2).copied().unwrap_or(0.0)
                            - sg.q0.get(2).copied().unwrap_or(0.0))
                        .abs();
                        let dxy = ((sg.q1[0] - sg.q0[0]).ipow(2) + (sg.q1[1] - sg.q0[1]).ipow(2)).sqrt();
                        let cat = match sg.kind {
                            forge_machine::sim::SegKind::Rapid => "rapid",
                            forge_machine::sim::SegKind::Arc => "arc",
                            forge_machine::sim::SegKind::Feed if dz > 1e-6 && dxy < 1e-6 => "feed z",
                            forge_machine::sim::SegKind::Feed if dxy < 1.0 => "feed xy <1",
                            forge_machine::sim::SegKind::Feed if dxy < 5.0 => "feed xy 1-5",
                            forge_machine::sim::SegKind::Feed => "feed xy >5",
                        };
                        let e = acc.entry(cat).or_default();
                        e.0 += 1;
                        e.1 += sg.t_min;
                        e.2 += seg_la.get(si).copied().unwrap_or(sg.t_stop);
                        e.3 += dxy + dz;
                    }
                    for (c, (n, tm, tl, l)) in acc {
                        eprintln!(
                            "breakdown {want} {c:12} n {n:6} len {l:8.0} t_min {tm:7.1} t_plan {tl:7.1} over {:6.1}",
                            tl - tm
                        );
                    }
                }
                for (si, sg) in tl.segments.iter().enumerate() {
                    if let Some(Some(k)) = op_of.get(sg.line) {
                        job.ops[*k].t_min += sg.t_min;
                        job.ops[*k].t_stop += sg.t_stop;
                        job.ops[*k].t_la += seg_la.get(si).copied().unwrap_or(sg.t_stop);
                        job.ops[*k].t_scurve += tl.seg_scurve.get(si).copied().unwrap_or(sg.t_stop);
                    }
                }
                for mk in &tl.marks {
                    let secs = match mk.what {
                        Happening::ToolChange { seconds, .. } => {
                            pq.tool_changes += 1;
                            seconds
                        }
                        Happening::Index { seconds, .. }
                        | Happening::Dwell { seconds }
                        | Happening::PalletChange { seconds } => seconds,
                        _ => 0.0,
                    };
                    if let Some(Some(k)) = op_of.get(mk.line) {
                        job.ops[*k].t_min += secs;
                        job.ops[*k].t_stop += secs;
                        job.ops[*k].t_la += secs;
                        job.ops[*k].t_scurve += secs;
                    }
                }
            }
            Err(e) => pq.error = Some(e),
        }
        job.progs.push(pq);
    }
}

fn f(x: f64, d: usize) -> String {
    format!("{x:.d$}")
}

fn pct(x: f64) -> String {
    format!("{:.0}%", 100.0 * x)
}

/// The table, one row per op and a line per program.
pub fn table(jobs: &[JobQ]) -> String {
    let mut o = String::new();
    let _ = writeln!(
        o,
        "{:<22} {:<10} {:<8} {:>6} {:>7} {:>7} {:>5} {:>5} {:>4} {:>4} {:>4} {:>5} {:>5} {:>5} {:>5} {:>6} {:>6} {:>6} {:>6} {:>5} {:>5} {:>7} {:>6} {:>5} {:>6}",
        "job/op",
        "kind",
        "tool",
        "t_stop",
        "t_min",
        "cut_s",
        "air",
        "rapid",
        "retr",
        "plng",
        "c>90",
        "phiMx",
        "phiAv",
        "climb",
        "slot",
        "hexMx",
        "hex99",
        "hexAv",
        "fzTgt",
        "thin",
        "thick",
        "MRR",
        "Fc_N",
        "P_kW",
        "f/rev"
    );
    for j in jobs {
        let stem = Path::new(&j.file)
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        for q in &j.ops {
            let side = |s: String| if q.side { s } else { "-".into() };
            let air = if q.t_cut + q.t_air > 0.0 {
                pct(q.t_air / (q.t_cut + q.t_air))
            } else {
                "-".into()
            };
            let _ = writeln!(
                o,
                "{:<22} {:<10} {:<8} {:>6} {:>7} {:>7} {:>5} {:>5} {:>4} {:>4} {:>4} {:>5} {:>5} {:>5} {:>5} {:>6} {:>6} {:>6} {:>6} {:>5} {:>5} {:>7} {:>6} {:>5} {:>6}",
                format!("{stem}/{}", q.name),
                q.kind,
                q.tool.chars().take(8).collect::<String>(),
                f(q.t_stop, 1),
                f(q.t_min, 1),
                f(q.t_cut, 1),
                air,
                f(q.len_rapid, 0),
                q.retracts,
                q.plunges,
                q.corners90,
                side(f(q.phi_max, 0)),
                side(f(q.phi_mean, 0)),
                side(pct(q.climb)),
                side(pct(q.slotting)),
                side(f(q.hex_max, 3)),
                side(f(q.hex_p99, 3)),
                side(f(q.hex_mean, 3)),
                f(q.fz_target, 3),
                side(pct(q.thin)),
                side(pct(q.thick)),
                f(q.mrr, 0),
                side(f(q.fc_max, 0)),
                side(f(q.p_max, 2)),
                if q.cycles > 0 { f(q.f_rev, 4) } else { "-".into() },
            );
        }
        for p in &j.progs {
            match &p.error {
                Some(e) => {
                    let _ = writeln!(o, "{stem}: program {} on {}: {e}", p.name, p.machine);
                }
                None => {
                    let _ = writeln!(
                        o,
                        "{stem}: program {} on {}: t_stop {} s, t_la {} s, t_min {} s, {} tool changes, {} violations{}",
                        p.name,
                        p.machine,
                        f(p.t_stop, 1),
                        f(p.t_la, 1),
                        f(p.t_min, 1),
                        p.tool_changes,
                        p.violations,
                        if p.accel_missing {
                            " (accel unknown: t_stop = t_min on some joint)"
                        } else {
                            ""
                        }
                    );
                }
            }
        }
        for e in &j.errors {
            let _ = writeln!(o, "{stem}: error: {e}");
        }
    }
    o
}

fn jn(x: f64) -> String {
    if x.is_finite() {
        format!("{x:.6}")
    } else {
        "null".into()
    }
}

fn js(s: &str) -> String {
    let mut o = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            '\n' => o.push_str("\\n"),
            c if (c as u32) < 0x20 => {
                let _ = write!(o, "\\u{:04x}", c as u32);
            }
            c => o.push(c),
        }
    }
    o.push('"');
    o
}

/// `forgecad.cam-quality/1`: every number of every op and program.
pub fn json(jobs: &[JobQ]) -> String {
    let mut o = String::from("{\"format\":\"forgecad.cam-quality/1\",\"jobs\":[");
    for (ji, j) in jobs.iter().enumerate() {
        if ji > 0 {
            o.push(',');
        }
        let _ = write!(
            o,
            "{{\"file\":{},\"ok\":{},\"cell\":{},\"errors\":[{}],\"ops\":[",
            js(&j.file),
            j.ok,
            jn(j.cell),
            j.errors.iter().map(|e| js(e)).collect::<Vec<_>>().join(",")
        );
        for (i, q) in j.ops.iter().enumerate() {
            if i > 0 {
                o.push(',');
            }
            let _ = write!(
                o,
                "{{\"name\":{},\"setup\":{},\"kind\":{},\"status\":{},\"tool\":{},\"d\":{},\"flutes\":{},\"rpm\":{},\"moves\":{},\
\"len_cut\":{},\"len_air\":{},\"len_rapid\":{},\"len_air_cut\":{},\"len_recut\":{},\"len_link\":{},\"t_cut\":{},\"t_air\":{},\"t_min\":{},\"t_stop\":{},\"t_la\":{},\"t_scurve\":{},\
\"retracts\":{},\"plunges\":{},\"ramps\":{},\"cycles\":{},\"corners30\":{},\"corners90\":{},\"turn_max\":{},\
\"side\":{},\"phi_max\":{},\"phi_mean\":{},\"phi_hist\":[{}],\"climb\":{},\"conventional\":{},\"slotting\":{},\
\"fz_target\":{},\"fz_class\":{},\"fz_class_rough\":{},\"hex_min\":{},\"hex_mean\":{},\"hex_max\":{},\"hex_p99\":{},\"thin\":{},\"thick\":{},\"removed\":{},\"mrr\":{},\
\"fc_max\":{},\"p_max\":{},\"p_avail\":{},\"rapid_cuts\":{},\"fast_cuts\":{},\"f_rev\":{}}}",
                js(&q.name),
                q.setup,
                js(&q.kind),
                js(&q.status),
                js(&q.tool),
                jn(q.d),
                q.flutes,
                jn(q.rpm),
                q.moves,
                jn(q.len_cut),
                jn(q.len_air),
                jn(q.len_rapid),
                jn(q.len_air_cut),
                jn(q.len_recut),
                jn(q.len_link),
                jn(q.t_cut),
                jn(q.t_air),
                jn(q.t_min),
                jn(q.t_stop),
                jn(q.t_la),
                jn(q.t_scurve),
                q.retracts,
                q.plunges,
                q.ramps,
                q.cycles,
                q.corners30,
                q.corners90,
                jn(q.turn_max),
                q.side,
                jn(q.phi_max),
                jn(q.phi_mean),
                q.phi_hist.iter().map(|x| jn(*x)).collect::<Vec<_>>().join(","),
                jn(q.climb),
                jn(q.conventional),
                jn(q.slotting),
                jn(q.fz_target),
                jn(q.fz_class),
                jn(q.fz_class_rough),
                jn(q.hex_min),
                jn(q.hex_mean),
                jn(q.hex_max),
                jn(q.hex_p99),
                jn(q.thin),
                jn(q.thick),
                jn(q.removed),
                jn(q.mrr),
                jn(q.fc_max),
                jn(q.p_max),
                jn(q.p_avail),
                q.rapid_cuts,
                q.fast_cuts,
                jn(q.f_rev)
            );
        }
        o.push_str("],\"programs\":[");
        for (i, p) in j.progs.iter().enumerate() {
            if i > 0 {
                o.push(',');
            }
            let _ = write!(
                o,
                "{{\"name\":{},\"setups\":[{}],\"machine\":{},\"t_min\":{},\"t_stop\":{},\"t_la\":{},\"t_scurve\":{},\"tool_changes\":{},\"accel_missing\":{},\"violations\":{},\"error\":{}}}",
                js(&p.name),
                p.setups
                    .iter()
                    .map(|x| x.to_string())
                    .collect::<Vec<_>>()
                    .join(","),
                js(&p.machine),
                jn(p.t_min),
                jn(p.t_stop),
                jn(p.t_la),
                jn(p.t_scurve),
                p.tool_changes,
                p.accel_missing,
                p.violations,
                p.error.as_deref().map(js).unwrap_or_else(|| "null".into())
            );
        }
        o.push_str("]}");
    }
    o.push_str("]}\n");
    o
}

/// What `clear` would take where an `adaptive` op stands: the document with that op's statement
/// rewritten as `clear(SETUP, tool:, from:, to:, leave:, leave_axial:)` (the same setup, tool,
/// heights and stock left; clear's own defaults otherwise), measured like any document, and
/// that op's figures returned (its `t_min`, its estimates). None if `op` is not an `adaptive`
/// statement of `src`, or the rewritten document does not build the op. For showing beside an
/// adaptive op, so a user sees where clear is the faster choice (CAM-UI).
pub fn alternative_clear(src: &str, dir: &Path, op: &str, cfg: &Config) -> Option<OpQ> {
    let alt = clear_for_adaptive(src, op)?;
    let cam = forge_cam_lang::run(&alt, dir);
    let job = measure_cam(&cam, format!("{op} as clear"), cfg);
    job.ops.into_iter().find(|q| q.name == op && q.kind == "clear")
}

/// `src` with the statement `op = adaptive(..)` rewritten as clear (see `alternative_clear`).
pub fn clear_for_adaptive(src: &str, op: &str) -> Option<String> {
    let bytes = src.as_bytes();
    let mut search = 0;
    while let Some(i) = src[search..].find(op).map(|k| k + search) {
        search = i + op.len();
        // the name standing alone at a statement's start
        let before_ok = i == 0 || matches!(bytes[i - 1], b'\n' | b' ' | b'\t');
        let line_start = src[..i].rfind('\n').map_or(0, |k| k + 1);
        if !before_ok || !src[line_start..i].trim().is_empty() {
            continue;
        }
        let rest = &src[i + op.len()..];
        let rest_t = rest.trim_start();
        let Some(after_eq) = rest_t.strip_prefix('=') else {
            continue;
        };
        let after_eq = after_eq.trim_start();
        let Some(args0) = after_eq.strip_prefix("adaptive") else {
            continue;
        };
        let args0 = args0.trim_start();
        if !args0.starts_with('(') {
            continue;
        }
        // the call's extent, by balanced parentheses
        let call_start = src.len() - args0.len();
        let mut depth = 0i32;
        let mut end = None;
        for (k, c) in src[call_start..].char_indices() {
            match c {
                '(' => depth += 1,
                ')' => {
                    depth -= 1;
                    if depth == 0 {
                        end = Some(call_start + k);
                        break;
                    }
                }
                _ => {}
            }
        }
        let end = end?;
        let inner = &src[call_start + 1..end];
        // top-level arguments
        let mut args = Vec::new();
        let (mut d, mut from) = (0i32, 0usize);
        for (k, c) in inner.char_indices() {
            match c {
                '(' | '[' => d += 1,
                ')' | ']' => d -= 1,
                ',' if d == 0 => {
                    args.push(inner[from..k].trim().to_string());
                    from = k + 1;
                }
                _ => {}
            }
        }
        args.push(inner[from..].trim().to_string());
        let keep: Vec<String> = args
            .into_iter()
            .enumerate()
            .filter(|(n, a)| {
                !a.is_empty()
                    && (*n == 0 && !a.contains(':')
                        || ["tool", "from", "to", "leave", "leave_axial"]
                            .iter()
                            .any(|k| a.split(':').next().map(str::trim) == Some(k)))
            })
            .map(|(_, a)| a)
            .collect();
        return Some(format!(
            "{}{} = clear({}){}",
            &src[..i],
            op,
            keep.join(", "),
            &src[end + 1..]
        ));
    }
    None
}

#[cfg(test)]
mod alt_tests {
    use super::*;

    #[test]
    fn adaptive_rewritten_as_clear() {
        let src = "machining\nrough = adaptive(op1, tool: t1, from: 25, to: 10.2, step: 15, engagement: 40,\n  passes: \"two_way\")\nfin = contour(op1, tool: t1)\n";
        let got = clear_for_adaptive(src, "rough").unwrap();
        assert_eq!(
            got,
            "machining\nrough = clear(op1, tool: t1, from: 25, to: 10.2)\nfin = contour(op1, tool: t1)\n"
        );
        assert!(clear_for_adaptive(src, "fin").is_none());
        assert!(clear_for_adaptive(src, "nope").is_none());
    }

    #[test]
    fn deep_boss_adaptive_beside_clear() {
        let f = Path::new(env!("CARGO_MANIFEST_DIR")).join("parts/deep_boss_p_adaptive_cam.fg");
        let src = std::fs::read_to_string(&f).unwrap();
        let cfg = Config {
            cell: Some(0.1),
            ..Config::default()
        };
        let q = alternative_clear(&src, f.parent().unwrap(), "rough", &cfg).expect("clear's figures");
        assert_eq!(q.kind, "clear");
        assert!(q.t_min > 0.0 && q.status == "built", "{} {}", q.t_min, q.status);
    }
}
