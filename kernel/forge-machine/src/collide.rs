//! Collision of every body through the simulated motion.
//!
//! The bodies: the machine's (each on its link), the tool in the spindle (stacked cylinders on
//! the tool mount), and the workpiece's (stock and fixture, on the part mount). Two bodies on one
//! link never move relative to each other and are not checked; nor are pairs a body `ignore`s.
//! The tool's cutting cylinder is not checked against the stock on feed moves (that is cutting).
//!
//! For a span of a segment's parameter s ∈ [s0, s1] every link's placement is enclosed with
//! interval arithmetic (kin::ipose over the joint values' enclosure on the span: a line's hull,
//! an arc's circle over the angle interval). A body's primitives are carried by those enclosures,
//! and for a direction n the gap between two primitives is bounded below by the separation of
//! their projections on n: min over B of y·n minus max over A of x·n, each from the primitive's
//! support function evaluated in intervals (a box: c·n + Σ hᵢ|eᵢ·n|; a cylinder of unit axis a:
//! c·n + (h/2)|a·n| plus r√(|n|² − (a·n)²)). Any n gives a lower bound on the distance (divided by |n|), so
//! the directions (face normals, axes, their cross products, centre to centre) are chosen in
//! floating point at the span's middle without affecting soundness.
//!
//! Verdicts per pair and segment:
//! - **Clear**: every span's bound is ≥ the clearance: proven, given forge-math's interval
//!   contracts (outward rounding; dmath sin/cos within 1 ulp).
//! - **Hit**: at some s, a point of one body lies inside the other by more than 1e-6 mm, found in
//!   floating point (a witness, checked with a margin far above the rounding of mm-scale numbers;
//!   not an interval proof).
//! - **Near**: not proven clear down to the resolution, and no witness: the bodies come within the
//!   clearance (or overlap without a vertex inside). Treated as a failure by the caller.
use crate::def::{MachineDef, MountKind, Prim};
use crate::kin::{self, IRigid, Rigid, V3};
use crate::sim::{Path, SegKind, Segment, Setup, Timeline};
use forge_math::interval::Interval;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Machine,
    /// The tool: `cutting` for its first cylinder (the flutes or insert).
    Tool {
        cutting: bool,
    },
    Stock,
    Fixture,
}

/// A body ready for the check: primitives in the base frame at home, carried by `link`.
#[derive(Clone, Debug, PartialEq)]
pub struct CBody {
    pub name: String,
    /// def.joints index, or None for the base.
    pub link: Option<usize>,
    pub prims: Vec<Prim>,
    pub ignore: Vec<String>,
    /// Machine bodies its record keeps apart from it through the whole travel (`apart`): not
    /// checked per job (the record's own sweep checks them).
    pub apart: Vec<String>,
    pub role: Role,
    /// Its own least gap (a machine body's `clearance`), else the machine's.
    pub clearance: Option<f64>,
    /// The stock runs through it (a guide bushing): no contact with Role::Stock.
    pub passes_stock: bool,
    /// Its real geometry (mesh.rs: a box per compiled face under a tree), checked in place of
    /// `prims` where it proves more; `prims` stay its envelope (they hold its solid: the inside
    /// test, and every check that takes only primitives). None: the primitives alone.
    pub tree: Option<std::sync::Arc<crate::mesh::Tree>>,
    /// A superset of the body (the stock as first given, while the in-process stock is cut
    /// inside it): a contact with it is possible, never claimed a Hit.
    pub superset: bool,
}

/// Real geometry for named machine bodies (`check_with`).
pub type Trees = std::collections::BTreeMap<String, std::sync::Arc<crate::mesh::Tree>>;

/// The least gap a pair keeps: the smaller of their own, else the machine's.
fn pair_clearance(def: &MachineDef, a: &CBody, b: &CBody) -> f64 {
    match (a.clearance, b.clearance) {
        (Some(x), Some(y)) => x.min(y),
        (Some(x), None) | (None, Some(x)) => x,
        (None, None) => def.clearance,
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Verdict {
    Clear,
    Hit { s: f64, witness: V3 },
    Near { s0: f64, s1: f64, gap_lo: f64 },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Contact {
    pub line: usize,
    pub segment: usize,
    pub a: String,
    pub b: String,
    pub verdict: Verdict,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Report {
    pub pairs_checked: usize,
    /// Spans evaluated (the work).
    pub spans: usize,
    pub contacts: Vec<Contact>,
    /// On a machine whose crash zones are not published (`MachineDef::zones_unpublished`), each
    /// pair of its own bodies a move does not prove clear: a possible contact, not checked
    /// (the contact itself is in `contacts` too).
    pub unchecked: Vec<crate::sim::Unchecked>,
    /// Skip moves whose following moves were checked for every place the probe can stop
    /// (`check_after_skip`) and kept every pair clear: their lines.
    pub skips_proven: Vec<usize>,
    /// `check_pairs` with a span budget that ran out: the segment it stopped before (the moves
    /// from it on were not checked). None: every move checked.
    pub cut_short: Option<usize>,
}

/// The joint-space cell of `cells_clear`: mm for a linear joint, degrees for a rotary.
const OWN_CELL_MM: f64 = 25.0;
const OWN_CELL_DEG: f64 = 5.0;
/// How many times `cells_clear` doubles a cell to prove it whole before its own size (4: 16
/// cells a side, 400 mm or 80°).
const CELL_LEVELS: u32 = 4;

/// Whether two bodies are proven clear through segment `seg` by the joint-space cells it passes
/// through: the joints that move one against the other (the rest held at their home: they move
/// both alike), each cell's poses enclosed by interval arithmetic (kin::ipose), the bodies'
/// trees (and, where one is a surface, not nested at the cell's centre) at least the clearance
/// apart over the whole cell. Each (machine, pair of shapes, cell) is proven once a process; a
/// cell not proven leaves the move to the move-by-move check. Not for a body whose pose moves
/// otherwise (a tool's: its offsets): none here.
fn cells_clear(
    def: &MachineDef,
    seg: &Segment,
    a: &CBody,
    b: &CBody,
    clearance: f64,
    spans: &mut usize,
    shapes: &mut std::collections::HashMap<String, u64>,
) -> bool {
    use std::collections::HashMap;
    use std::sync::{Mutex, OnceLock};
    type Key = (String, u64, u64, u64, Vec<i64>);
    static PROVEN: OnceLock<Mutex<HashMap<Key, bool>>> = OnceLock::new();
    let proven = PROVEN.get_or_init(Default::default);
    let name = |l: Option<usize>| l.map_or("base", |i| def.joints[i].name.as_str());
    let (Some(ca), Some(cb)) = (def.chain(name(a.link)), def.chain(name(b.link))) else {
        return false;
    };
    let mut js: Vec<usize> = ca.iter().filter(|j| !cb.contains(j)).copied().collect();
    js.extend(cb.iter().filter(|j| !ca.contains(j)));
    js.sort_unstable();
    if js.is_empty() {
        return false;
    }
    let cell = |j: usize| match def.joints[j].ty {
        crate::def::JointType::Rotary => OWN_CELL_DEG,
        _ => OWN_CELL_MM,
    };
    // each body's shape (its name, primitives, link, role, and its tree's content, never its
    // address: a freed tree's address may be another's), hashed once a check
    let mut shape = |c: &CBody| -> u64 {
        if let Some(h) = shapes.get(&c.name) {
            return *h;
        }
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        format!(
            "{:?} {:?} {:?} {:?} {}",
            c.name, c.prims, c.link, c.role, c.superset
        )
        .hash(&mut h);
        c.tree.as_ref().map_or(0, |t| t.content_hash()).hash(&mut h);
        let v = h.finish();
        shapes.insert(c.name.clone(), v);
        v
    };
    let (sa, sb) = (shape(a), shape(b));
    // the machine as it moves (its joints: a record edited in this process is another machine)
    let kin = *shapes.entry("\0joints".into()).or_insert_with(|| {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        format!("{:?}", def.joints).hash(&mut h);
        h.finish()
    });
    let machine = format!("{} {kin:016x}", def.name);
    // the pair over the whole travel of those joints at once, first: proven, every move inside
    // the travel is
    let whole = q_span(seg, 0.0, 1.0);
    let inside = js.iter().all(|&j| {
        def.joints[j]
            .range
            .is_some_and(|r| r[0] <= whole[j].lo && whole[j].hi <= r[1])
    });
    if inside {
        let key: Key = (machine.clone(), sa, sb, clearance.to_bits(), vec![i64::MIN]);
        let hit = proven.lock().unwrap().get(&key).copied();
        let ok = match hit {
            Some(ok) => ok,
            None => {
                let mut qb: Vec<Interval> =
                    def.joints.iter().map(|j| Interval::new(j.home, j.home)).collect();
                for &j in &js {
                    let r = def.joints[j].range.expect("inside its range");
                    qb[j] = Interval::new(r[0], r[1]);
                }
                *spans += 1;
                let pose = kin::ipose(def, &qb);
                let (ta, tb) = (ilink(&pose, a.link), ilink(&pose, b.link));
                let env = |c: &CBody| CBody {
                    tree: None,
                    ..c.clone()
                };
                let ok = pair_gap(&env(a), &ta, &env(b), &tb, clearance).0 >= clearance;
                proven.lock().unwrap().insert(key, ok);
                ok
            }
        };
        if ok {
            return true;
        }
    }
    // the move in pieces about a cell long along each joint, each covering a few cells
    let pieces = js
        .iter()
        .map(|&j| ((whole[j].hi - whole[j].lo) / cell(j)).ceil() as usize)
        .max()
        .unwrap_or(1)
        .clamp(1, 4096);
    let mut boxes: Vec<(Vec<i64>, Vec<i64>)> = Vec::with_capacity(pieces);
    for k in 0..pieces {
        let q = q_span(seg, k as f64 / pieces as f64, (k + 1) as f64 / pieces as f64);
        let lo: Vec<i64> = js.iter().map(|&j| (q[j].lo / cell(j)).floor() as i64).collect();
        let hi: Vec<i64> = js.iter().map(|&j| (q[j].hi / cell(j)).floor() as i64).collect();
        if lo.iter().zip(&hi).map(|(l, h)| h - l + 1).product::<i64>() > 64 {
            return false;
        }
        boxes.push((lo, hi));
    }

    // a cell at `level` is 2^level cells a side (level 0: the cell itself), at index `idx` on
    // that level's grid; proven, every cell inside it is
    let mut cell_ok = |level: u32, idx: &[i64]| -> bool {
        let mut k_idx = idx.to_vec();
        k_idx.push(level as i64);
        let key: Key = (machine.clone(), sa, sb, clearance.to_bits(), k_idx);
        if let Some(ok) = proven.lock().unwrap().get(&key).copied() {
            return ok;
        }
        let mut qb: Vec<Interval> = def.joints.iter().map(|j| Interval::new(j.home, j.home)).collect();
        let mut mid: Vec<f64> = def.joints.iter().map(|j| j.home).collect();
        for (k, &j) in js.iter().enumerate() {
            let c = cell(j) * (1i64 << level) as f64;
            qb[j] = Interval::new(idx[k] as f64 * c, (idx[k] + 1) as f64 * c);
            mid[j] = (idx[k] as f64 + 0.5) * c;
        }
        *spans += 1;
        let pose = kin::ipose(def, &qb);
        let (ta, tb) = (ilink(&pose, a.link), ilink(&pose, b.link));
        // the primitives first (they hold the trees: clear there is clear), then the trees
        let env = |c: &CBody| CBody {
            tree: None,
            ..c.clone()
        };
        // an enclosing cell on the primitives only (a wide pose on the trees costs more than
        // the cells it would spare)
        let ok = pair_gap(&env(a), &ta, &env(b), &tb, clearance).0 >= clearance
            || level == 0 && {
                let solid = |c: &CBody| c.tree.as_ref().is_none_or(|t| t.solid);
                let apart = (solid(a) && solid(b)) || not_nested(a, b, &kin::pose(def, &mid));
                apart && pair_gap(a, &ta, b, &tb, clearance).0 >= clearance
            };
        proven.lock().unwrap().insert(key, ok);
        ok
    };
    for (lo, hi) in boxes {
        let mut idx = lo.clone();
        loop {
            // the cell, or the largest of its enclosing cells proven (each tried once a process,
            // largest first: away from a contact a coarse cell proves many)
            let ok = (0..=CELL_LEVELS).rev().any(|l| {
                let up: Vec<i64> = idx.iter().map(|i| i.div_euclid(1 << l)).collect();
                cell_ok(l, &up)
            });
            if !ok {
                return false;
            }
            // the next cell of the piece
            let mut k = 0;
            loop {
                if k == idx.len() {
                    break;
                }
                if idx[k] < hi[k] {
                    idx[k] += 1;
                    break;
                }
                idx[k] = lo[k];
                k += 1;
            }
            if k == idx.len() {
                break;
            }
        }
    }
    true
}

/// How deep the primitives' try before the trees splits a move (segment_pair).
const PRIMS_DEPTH: u32 = 6;

/// Whether two bodies are proven apart (at least `clearance`) over the whole travel of the joints
/// that move one against the other (the rest at their home: they move both alike): the travel
/// box bisected, widest joint first (by its range over `step_mm` for a linear joint, over
/// `step_deg` for a rotary), until each box is proven on the bodies' primitives or their trees
/// (and, where a tree is a surface, not nested at the box's centre). Ok with the boxes it took;
/// Err with the centre of a box no smaller than a step it could not prove (or of the first box
/// left when `max_boxes` ran out). A joint without a range is not proven over.
pub fn prove_apart(
    def: &MachineDef,
    a: &CBody,
    b: &CBody,
    clearance: f64,
    step_mm: f64,
    step_deg: f64,
    max_boxes: usize,
) -> Result<usize, Vec<f64>> {
    let name = |l: Option<usize>| l.map_or("base", |i| def.joints[i].name.as_str());
    let home: Vec<f64> = def.joints.iter().map(|j| j.home).collect();
    let (Some(ca), Some(cb)) = (def.chain(name(a.link)), def.chain(name(b.link))) else {
        return Err(home);
    };
    let mut js: Vec<usize> = ca.iter().filter(|j| !cb.contains(j)).copied().collect();
    js.extend(cb.iter().filter(|j| !ca.contains(j)));
    js.sort_unstable();
    let mut start = Vec::new();
    for &j in &js {
        let Some(r) = def.joints[j].range else {
            return Err(home);
        };
        start.push((r[0], r[1]));
    }
    let step = |j: usize| match def.joints[j].ty {
        crate::def::JointType::Rotary => step_deg,
        _ => step_mm,
    };
    let env = |c: &CBody| CBody {
        tree: None,
        ..c.clone()
    };
    let (ea, eb) = (env(a), env(b));
    let solid = |c: &CBody| c.tree.as_ref().is_none_or(|t| t.solid);
    let mut stack = vec![start];
    let mut boxes = 0;
    while let Some(bx) = stack.pop() {
        boxes += 1;
        let mut q: Vec<Interval> = home.iter().map(|h| Interval::new(*h, *h)).collect();
        let mut mid = home.clone();
        for (k, &j) in js.iter().enumerate() {
            q[j] = Interval::new(bx[k].0, bx[k].1);
            mid[j] = 0.5 * (bx[k].0 + bx[k].1);
        }
        if boxes > max_boxes {
            return Err(mid);
        }
        let pose = kin::ipose(def, &q);
        let (ta, tb) = (ilink(&pose, a.link), ilink(&pose, b.link));
        let ok = pair_gap(&ea, &ta, &eb, &tb, clearance).0 >= clearance
            || ((a.tree.is_some() || b.tree.is_some())
                && ((solid(a) && solid(b)) || not_nested(a, b, &kin::pose(def, &mid)))
                && pair_gap(a, &ta, b, &tb, clearance).0 >= clearance);
        if ok {
            continue;
        }
        // the widest joint, in steps
        let (k, w) = js
            .iter()
            .enumerate()
            .map(|(k, &j)| (k, (bx[k].1 - bx[k].0) / step(j)))
            .fold((0, 0.0), |m, x| if x.1 > m.1 { x } else { m });
        if w <= 1.0 {
            return Err(mid);
        }
        let m = 0.5 * (bx[k].0 + bx[k].1);
        let (mut lo, mut hi) = (bx.clone(), bx);
        lo[k].1 = m;
        hi[k].0 = m;
        stack.push(lo);
        stack.push(hi);
    }
    Ok(boxes)
}

/// One pair through segment si: through its own path, or, when it follows a skip move with
/// joints at the skip's unknown stop, for every stop.
#[allow(clippy::too_many_arguments)]
fn segment_pair(
    def: &MachineDef,
    tl: &Timeline,
    si: usize,
    a: &CBody,
    b: &CBody,
    clearance: f64,
    spans: &mut usize,
) -> Verdict {
    let seg = &tl.segments[si];
    // real geometry where neither body can be wholly inside the other at the segment's start
    // (not_nested: then for the whole segment when it comes out clear); else, and on the moves
    // after a skip (their own span logic), the envelopes
    let env = |c: &CBody| CBody {
        tree: None,
        ..c.clone()
    };
    let real = a.tree.is_some() || b.tree.is_some();
    let after = tl.after_skip.iter().any(|d| d.segment == si);
    // the primitives first where there are trees: they hold them, so clear there is clear (a
    // tight hull clears most moves at once; the trees decide the rest)
    if real && !after {
        let (pa, pb) = (env(a), env(b));
        let mut tries = 0;
        if check_span(def, seg, &pa, &pb, 0.0, 1.0, clearance, PRIMS_DEPTH, &mut tries) == Verdict::Clear {
            *spans += tries;
            return Verdict::Clear;
        }
        *spans += tries;
    }
    let (ea, eb);
    let (a, b) = if real && (after || !not_nested(a, b, &kin::pose(def, &seg.at(0.0)))) {
        (ea, eb) = (env(a), env(b));
        (&ea, &eb)
    } else {
        (a, b)
    };
    match tl.after_skip.iter().find(|d| d.segment == si) {
        Some(d) => check_after_skip(
            def,
            &tl.segments[d.skip],
            seg,
            &d.start,
            &d.end,
            a,
            b,
            clearance,
            spans,
        ),
        None => check_span(def, seg, a, b, 0.0, 1.0, clearance, MAX_DEPTH, spans),
    }
}

/// The skip moves (their lines) whose dependent moves all came out clear for every stop.
fn skips_proven(tl: &Timeline, contacts: &[Contact]) -> Vec<usize> {
    let mut skips: Vec<usize> = tl.after_skip.iter().map(|d| d.skip).collect();
    skips.dedup();
    skips
        .into_iter()
        .filter(|k| {
            let line = tl.segments[*k].line;
            !tl.skip_unmodelled.contains(&line)
                && !tl
                    .after_skip
                    .iter()
                    .filter(|d| d.skip == *k)
                    .any(|d| contacts.iter().any(|c| c.segment == d.segment))
        })
        .map(|k| tl.segments[k].line)
        .collect()
}

/// What `sim::unchecked` says of the moves after skip moves (`skip.end`), narrowed by a report:
/// when every skip move's following moves were proven clear for every stop, only the material
/// removal after it (from the stock model's trigger) is left unchecked.
pub fn narrow_skip_unchecked(unchecked: &mut [crate::sim::Unchecked], tl: &Timeline, rep: &Report) {
    let lines: Vec<usize> = tl
        .marks
        .iter()
        .filter(|m| matches!(m.what, crate::sim::Happening::Skip { .. }))
        .map(|m| m.line)
        .collect();
    if lines.is_empty() || !lines.iter().all(|l| rep.skips_proven.contains(l)) {
        return;
    }
    for u in unchecked.iter_mut().filter(|u| u.path == "skip.end") {
        u.check = "material removal after a skip move, from where the simulation stops it (collisions proven for every stop)";
    }
}

/// The machine's bodies (a body with no envelope, cited unknown, or display only, `check =
/// false`, is left out: sim::unchecked reports it), each checked on its record's `envelope`
/// boxes where it has them.
pub fn machine_bodies(def: &MachineDef) -> Vec<CBody> {
    def.bodies
        .iter()
        .filter(|b| !b.prims.is_empty() && b.check)
        .map(|b| CBody {
            name: b.name.clone(),
            link: def.joint_index(&b.link),
            prims: b.prims.clone(),
            ignore: b.ignore.clone(),
            apart: b.apart.clone(),
            role: Role::Machine,
            clearance: b.clearance,
            passes_stock: b.passes_stock,
            tree: b.solid.clone(),
            superset: false,
        })
        .collect()
}

/// `machine_bodies` with real geometry where `trees` has it (else its record's envelope). A display-only body (`check =
/// false`) stays out: its model is a stand-in too (the Haas enclosure's part is a solid block,
/// the way covers deform), until a real model replaces it and the record checks it.
pub fn machine_bodies_with(def: &MachineDef, trees: &Trees) -> Vec<CBody> {
    def.bodies
        .iter()
        .filter(|b| !b.prims.is_empty() && b.check)
        .map(|b| CBody {
            name: b.name.clone(),
            link: def.joint_index(&b.link),
            prims: b.prims.clone(),
            ignore: b.ignore.clone(),
            apart: b.apart.clone(),
            role: Role::Machine,
            clearance: b.clearance,
            passes_stock: b.passes_stock,
            tree: trees.get(&b.name).cloned().or_else(|| b.solid.clone()),
            superset: false,
        })
        .collect()
}

/// A tool's bodies on the setup's tool mount: one cylinder per stacked piece.
pub fn tool_bodies(s: &Setup, t: u32) -> Vec<CBody> {
    let def = s.def;
    let Some(tool) = s.tool(t) else { return Vec::new() };
    let Some(m) = s.mount_for(t) else {
        return Vec::new();
    };
    let tip = kin::add(m.at, tool.tip);
    let u = kin::scale(m.dir, -1.0);
    tool.body
        .iter()
        .enumerate()
        .map(|(i, (r, a, b))| CBody {
            name: if i == 0 {
                format!("T{t} cutter")
            } else {
                format!("T{t} body {i}")
            },
            link: def.joint_index(&m.link),
            prims: vec![Prim::Cyl {
                base: kin::add(tip, kin::scale(u, *a)),
                axis: u,
                r: *r,
                h: b - a,
            }],
            ignore: Vec::new(),
            apart: Vec::new(),
            role: Role::Tool { cutting: i == 0 },
            clearance: None,
            passes_stock: false,
            tree: None,
            superset: false,
        })
        .collect()
}

/// A workpiece body given in the part's coordinates, carried by the setup's part mount.
pub fn part_body(s: &Setup, name: &str, prims_in_part: &[Prim], role: Role) -> CBody {
    let def = s.def;
    let m = def
        .mounts
        .iter()
        .find(|m| m.name == s.part_mount && m.kind == MountKind::Part)
        .unwrap();
    let pose0 = kin::pose(def, &vec![0.0; def.joints.len()]);
    // the part frame at the home pose, relative to its link (the link is the identity at home)
    let f = kin::part_frame(def, &pose0, &m.name).unwrap();
    let prims = prims_in_part
        .iter()
        .flat_map(|p| match p {
            Prim::Box { min, max } => {
                // a box in the part frame is an oriented box in the base frame: a box again when
                // the frame is axis-aligned, else an oriented box
                let a = f.apply(*min);
                let b = f.apply(*max);
                let axis_aligned =
                    f.r.iter()
                        .all(|row| row.iter().filter(|x| **x != 0.0).count() == 1);
                if axis_aligned {
                    vec![Prim::Box {
                        min: [a[0].min(b[0]), a[1].min(b[1]), a[2].min(b[2])],
                        max: [a[0].max(b[0]), a[1].max(b[1]), a[2].max(b[2])],
                    }]
                } else {
                    vec![Prim::OBox {
                        o: a,
                        axes: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]].map(|d| f.dir(d)),
                        size: [max[0] - min[0], max[1] - min[1], max[2] - min[2]],
                    }]
                }
            }
            Prim::Cyl { base, axis, r, h } => vec![Prim::Cyl {
                base: f.apply(*base),
                axis: f.dir(*axis),
                r: *r,
                h: *h,
            }],
            Prim::OBox { o, axes, size } => vec![Prim::OBox {
                o: f.apply(*o),
                axes: axes.map(|a| f.dir(a)),
                size: *size,
            }],
        })
        .collect();
    CBody {
        name: name.into(),
        link: def.joint_index(&m.link),
        prims,
        ignore: Vec::new(),
        apart: Vec::new(),
        role,
        clearance: None,
        passes_stock: false,
        tree: None,
        superset: false,
    }
}

// ------------------------------------------------------------------------------------------

/// A primitive placed by an interval placement.
#[derive(Clone, Copy, Debug)]
enum IPrim {
    /// centre, the three (unit) edge directions, half-lengths
    Box {
        c: [Interval; 3],
        e: [[Interval; 3]; 3],
        h: [f64; 3],
    },
    /// centre of the axis segment, unit axis, radius, half height
    Cyl {
        c: [Interval; 3],
        a: [Interval; 3],
        r: f64,
        hh: f64,
    },
}

fn ip(v: V3) -> [Interval; 3] {
    [
        Interval::point(v[0]),
        Interval::point(v[1]),
        Interval::point(v[2]),
    ]
}

fn place(p: &Prim, t: &IRigid) -> IPrim {
    match p {
        Prim::Box { min, max } => {
            let c = [
                (min[0] + max[0]) * 0.5,
                (min[1] + max[1]) * 0.5,
                (min[2] + max[2]) * 0.5,
            ];
            let h = [
                (max[0] - min[0]) * 0.5,
                (max[1] - min[1]) * 0.5,
                (max[2] - min[2]) * 0.5,
            ];
            // the halves and centre of a box with float corners: exact (a halving and a sum of two
            // floats of like size can round; widen by an ulp each side to stay sound)
            let cc = ip(c).map(|x| Interval::new(x.lo.next_down(), x.hi.next_up()));
            let h = h.map(|x| x.next_up());
            let e = [0, 1, 2].map(|i| [t.r[0][i], t.r[1][i], t.r[2][i]]);
            IPrim::Box {
                c: t.apply(&cc),
                e,
                h,
            }
        }
        Prim::OBox { o, axes, size } => {
            // the centre in interval arithmetic (sound for float axes); the axes as given, so the
            // support function Σ h_i |e_i · n| is exact for the parallelepiped they span
            let mut c = ip(*o);
            for k in 0..3 {
                let half = Interval::point(size[k]) * Interval::point(0.5);
                for i in 0..3 {
                    c[i] = c[i] + half * Interval::point(axes[k][i]);
                }
            }
            let e = axes.map(|a| {
                let ia = ip(a);
                [0, 1, 2].map(|i| t.r[i][0] * ia[0] + t.r[i][1] * ia[1] + t.r[i][2] * ia[2])
            });
            IPrim::Box {
                c: t.apply(&c),
                e,
                h: size.map(|x| (x * 0.5).next_up()),
            }
        }
        Prim::Cyl { base, axis, r, h } => {
            let mid = kin::add(*base, kin::scale(*axis, h * 0.5));
            let mc = ip(mid).map(|x| Interval::new(x.lo.next_down().next_down(), x.hi.next_up().next_up()));
            let a = ip(*axis);
            let ra = [0, 1, 2].map(|i| t.r[i][0] * a[0] + t.r[i][1] * a[1] + t.r[i][2] * a[2]);
            IPrim::Cyl {
                c: t.apply(&mc),
                a: ra,
                r: *r,
                hh: (h * 0.5).next_up(),
            }
        }
    }
}

fn idot(a: &[Interval; 3], n: &[Interval; 3]) -> Interval {
    a[0] * n[0] + a[1] * n[1] + a[2] * n[2]
}

fn iabs_hi(x: Interval) -> f64 {
    x.lo.abs().max(x.hi.abs())
}

/// Upper bound of max over the primitive of x·n.
fn support_hi(p: &IPrim, n: &[Interval; 3], n2: Interval) -> f64 {
    match p {
        IPrim::Box { c, e, h } => {
            let mut s = idot(c, n).hi;
            for i in 0..3 {
                s = (s + (h[i] * iabs_hi(idot(&e[i], n))).next_up()).next_up();
            }
            s
        }
        IPrim::Cyl { c, a, r, hh } => {
            let an = idot(a, n);
            // |n|² − (a·n)² over the enclosures; the true value is ≥ 0 for the true unit a
            let rad = (n2 - an.sqr()).sqrt();
            let s = idot(c, n).hi;
            let s = (s + (hh * iabs_hi(an)).next_up()).next_up();
            (s + (r * rad.hi).next_up()).next_up()
        }
    }
}

/// Lower bound of min over the primitive of x·n.
fn support_lo(p: &IPrim, n: &[Interval; 3], n2: Interval) -> f64 {
    let m = [-n[0], -n[1], -n[2]];
    -support_hi(p, &m, n2)
}

/// A lower bound on the distance between two placed primitives along direction n (f64, nonzero).
fn sep(a: &IPrim, b: &IPrim, n: V3) -> f64 {
    let ni = ip(n);
    let n2 = idot(&ni, &ni);
    let nn = n2.sqrt();
    let g1 = (support_lo(b, &ni, n2) - support_hi(a, &ni, n2)).next_down();
    let g2 = (support_lo(a, &ni, n2) - support_hi(b, &ni, n2)).next_down();
    let g = g1.max(g2);
    // divide by |n|: by its upper bound when g > 0, by its lower when g < 0 (a negative bound
    // only says "no separation shown" and is never used to clear)
    if g > 0.0 {
        (g / nn.hi).next_down()
    } else {
        g / nn.lo.max(f64::MIN_POSITIVE)
    }
}

fn mid3(v: &[Interval; 3]) -> V3 {
    [v[0].mid(), v[1].mid(), v[2].mid()]
}

/// The candidate directions for a pair, from the enclosures' midpoints.
fn axes(a: &IPrim, b: &IPrim) -> Vec<V3> {
    let dirs = |p: &IPrim| -> (V3, Vec<V3>) {
        match p {
            IPrim::Box { c, e, .. } => (mid3(c), e.iter().map(mid3).collect()),
            IPrim::Cyl { c, a, .. } => (mid3(c), vec![mid3(a)]),
        }
    };
    let (ca, da) = dirs(a);
    let (cb, db) = dirs(b);
    let mut out: Vec<V3> = Vec::new();
    out.extend(&da);
    out.extend(&db);
    for x in &da {
        for y in &db {
            let c = kin::cross(*x, *y);
            if kin::norm(c) > 1e-9 {
                out.push(c);
            }
        }
    }
    let d = kin::sub(cb, ca);
    if kin::norm(d) > 0.0 {
        out.push(d);
        // a cylinder's direction from its axis toward the other centre, square to the axis
        for (p, u, w) in [(a, da[0], d), (b, db[0], kin::scale(d, -1.0))] {
            if let IPrim::Cyl { .. } = p {
                let perp = kin::sub(w, kin::scale(u, kin::dot(w, u)));
                if kin::norm(perp) > 1e-9 {
                    out.push(perp);
                }
            }
        }
    }
    out
}

fn gap_lo(a: &IPrim, b: &IPrim) -> f64 {
    axes(a, b)
        .into_iter()
        .map(|n| sep(a, b, n))
        .fold(f64::NEG_INFINITY, f64::max)
}

/// One side of a pair in the gap search: a tree node, one of its face boxes, or a primitive.
#[derive(Clone, Copy)]
enum Item {
    Node(usize),
    Face(usize),
    Prim(usize),
}

fn items(b: &CBody) -> Vec<Item> {
    match &b.tree {
        Some(_) => vec![Item::Node(0)],
        None => (0..b.prims.len()).map(Item::Prim).collect(),
    }
}

fn placed(b: &CBody, it: Item, t: &IRigid) -> IPrim {
    let bx = |lo: V3, hi: V3| place(&Prim::Box { min: lo, max: hi }, t);
    match (it, &b.tree) {
        (Item::Node(n), Some(tr)) => bx(tr.nodes[n].lo, tr.nodes[n].hi),
        (Item::Face(f), Some(tr)) => bx(tr.boxes[f].0, tr.boxes[f].1),
        (Item::Prim(p), _) => place(&b.prims[p], t),
        _ => unreachable!("a node or face of a body with no tree"),
    }
}

/// An item's children (none: a face or a primitive).
fn split(b: &CBody, it: Item) -> Vec<Item> {
    match (it, &b.tree) {
        (Item::Node(n), Some(tr)) => match tr.nodes[n].kids {
            Some((l, r)) => vec![Item::Node(l), Item::Node(r)],
            None => {
                let nd = &tr.nodes[n];
                (nd.first..nd.first + nd.count).map(Item::Face).collect()
            }
        },
        _ => Vec::new(),
    }
}

/// The least gap between two bodies at posed intervals `ta`, `tb` (their trees where they have
/// them, else their primitives), searched down to what is closer than `clearance`: the least
/// gap found (a lower bound over everything pruned, since a node holds all below it) and the
/// widest pair under the clearance.
fn pair_gap(a: &CBody, ta: &IRigid, b: &CBody, tb: &IRigid, clearance: f64) -> (f64, f64) {
    let mut worst = f64::INFINITY;
    let mut wide = 0.0f64;
    let mut stack: Vec<(Item, Item)> = Vec::new();
    for x in items(a) {
        for y in items(b) {
            stack.push((x, y));
        }
    }
    while let Some((x, y)) = stack.pop() {
        let (px, py) = (placed(a, x, ta), placed(b, y, tb));
        let g = gap_lo(&px, &py);
        if g >= clearance {
            worst = worst.min(g);
            continue;
        }
        // the wider side splits (a node first: its children are tighter)
        let (sx, sy) = (split(a, x), split(b, y));
        let into_x = !sx.is_empty() && (sy.is_empty() || width(&px) >= width(&py));
        if into_x {
            stack.extend(sx.into_iter().map(|c| (c, y)));
        } else if !sy.is_empty() {
            stack.extend(sy.into_iter().map(|c| (x, c)));
        } else {
            worst = worst.min(g);
            wide = wide.max(width(&px) + width(&py));
        }
    }
    (worst, wide)
}

/// Whether, at the exact pose `pose`, neither body can be wholly inside the other where the
/// other is checked by its tree: each connected piece of a tree body (one probe each) is outside
/// the other's solid, and a primitive body (one piece: a tool, a stock) has some primitive's
/// centre outside it, by the other's mesh parity away from its surface (mesh.rs `inside`; a
/// point near the surface, or a ray that grazes, is not taken as outside). A body checked by its
/// primitives needs nothing: being inside a solid touches it. With the surfaces apart over a
/// whole segment this holds for all of it (a connected body partly outside another, touching
/// none of its surface, stays outside it); a segment whose surfaces meet is not clear anyway.
fn not_nested(a: &CBody, b: &CBody, pose: &[Rigid]) -> bool {
    let at = |c: &CBody| match c.link {
        Some(i) => pose[i],
        None => Rigid::ID,
    };
    let outside = |inner: &CBody, outer: &CBody| -> bool {
        let Some(t) = &outer.tree else { return true };
        let (ti, back) = (at(inner), at(outer).inverse());
        let out = |p: &V3| t.inside(back.apply(ti.apply(*p))) == Some(false);
        match &inner.tree {
            Some(it) => !it.probes.is_empty() && it.probes.iter().all(out),
            None => inner.prims.iter().map(prim_centre).any(|p| out(&p)),
        }
    };
    outside(a, b) && outside(b, a)
}

fn prim_centre(p: &Prim) -> V3 {
    match p {
        Prim::Box { min, max } => [0, 1, 2].map(|k| 0.5 * (min[k] + max[k])),
        Prim::OBox { o, axes, size } => Prim::obox_at(o, axes, size, [0.5; 3]),
        Prim::Cyl { base, axis, h, .. } => kin::add(*base, kin::scale(*axis, 0.5 * h)),
    }
}

/// Joint values over s ∈ [s0, s1] of a segment, enclosed.
fn q_span(seg: &Segment, s0: f64, s1: f64) -> Vec<Interval> {
    let n = seg.q0.len();
    let mut q: Vec<Interval> = (0..n)
        .map(|j| {
            let (a, b) = (seg.q0[j], seg.q1[j]);
            let x0 = a + s0 * (b - a);
            let x1 = a + s1 * (b - a);
            // the lerp's rounding: widen by a relative 4 ulps of the magnitude
            let w = 4.0 * f64::EPSILON * (a.abs().max(b.abs()));
            Interval::new(x0.min(x1) - w, x0.max(x1) + w)
        })
        .collect();
    if let Path::Arc {
        a,
        b,
        c,
        r,
        r1,
        a0,
        sweep,
    } = &seg.path
    {
        // Segment::at: angle a0 + s·sweep, radius r + s·(r1 − r); each computed in f64, so widen
        // by a few ulps of the magnitudes involved
        let t0 = a0 + s0 * sweep;
        let t1 = a0 + s1 * sweep;
        let w = 4.0 * f64::EPSILON * (a0.abs() + sweep.abs());
        let th = Interval::new(t0.min(t1) - w, t0.max(t1) + w);
        let (ra, rb) = (r + s0 * (r1 - r), r + s1 * (r1 - r));
        let wr = 4.0 * f64::EPSILON * r.abs().max(r1.abs());
        let ri = Interval::new(ra.min(rb) - wr, ra.max(rb) + wr);
        let wc = 4.0 * f64::EPSILON * (c[0].abs().max(c[1].abs()) + r.abs().max(r1.abs()));
        q[*a] = (Interval::point(c[0]) + ri * th.cos()).grow(wc);
        q[*b] = (Interval::point(c[1]) + ri * th.sin()).grow(wc);
    }
    q
}

fn ilink(pose: &[IRigid], link: Option<usize>) -> IRigid {
    match link {
        Some(i) => pose[i],
        None => IRigid::id(),
    }
}

/// Points of a primitive (f64, placed) that witness penetration if inside the other.
fn samples(p: &Prim, t: &Rigid) -> Vec<V3> {
    let mut out = Vec::new();
    match p {
        Prim::Box { min, max } => {
            for i in 0..27 {
                let pick = |k: usize, d: usize| match (i / [1, 3, 9][d]) % 3 {
                    0 => min[k],
                    1 => (min[k] + max[k]) * 0.5,
                    _ => max[k],
                };
                out.push(t.apply([pick(0, 0), pick(1, 1), pick(2, 2)]));
            }
        }
        Prim::OBox { o, axes, size } => {
            for i in 0..27 {
                let f = [0, 1, 2].map(|d| ((i / [1, 3, 9][d]) % 3) as f64 * 0.5);
                out.push(t.apply(Prim::obox_at(o, axes, size, f)));
            }
        }
        Prim::Cyl { base, axis, r, h } => {
            let u = if axis[0].abs() < 0.9 {
                kin::cross(*axis, [1.0, 0.0, 0.0])
            } else {
                kin::cross(*axis, [0.0, 1.0, 0.0])
            };
            let u = kin::scale(u, 1.0 / kin::norm(u));
            let v = kin::cross(*axis, u);
            for hk in [0.0, 0.5, 1.0] {
                let c = kin::add(*base, kin::scale(*axis, h * hk));
                out.push(t.apply(c));
                for k in 0..8 {
                    let (sn, cs) = kin::sin_cos_deg(45.0 * k as f64);
                    out.push(t.apply(kin::add(
                        c,
                        kin::add(kin::scale(u, r * cs), kin::scale(v, r * sn)),
                    )));
                }
            }
        }
    }
    out
}

/// Depth of x inside a placed primitive (positive inside).
fn depth(p: &Prim, t: &Rigid, x: V3) -> f64 {
    let l = t.inverse().apply(x);
    match p {
        Prim::Box { min, max } => (0..3)
            .map(|k| (l[k] - min[k]).min(max[k] - l[k]))
            .fold(f64::INFINITY, f64::min),
        Prim::OBox { o, axes, size } => {
            let w = kin::sub(l, *o);
            (0..3)
                .map(|k| {
                    let s = kin::dot(w, axes[k]);
                    s.min(size[k] - s)
                })
                .fold(f64::INFINITY, f64::min)
        }
        Prim::Cyl { base, axis, r, h } => {
            let w = kin::sub(l, *base);
            let z = kin::dot(w, *axis);
            let radial = kin::norm(kin::sub(w, kin::scale(*axis, z)));
            (r - radial).min(z).min(h - z)
        }
    }
}

fn witness(a: &CBody, b: &CBody, pose: &[Rigid]) -> Option<V3> {
    let tl = |l: Option<usize>| match l {
        Some(i) => pose[i],
        None => Rigid::ID,
    };
    let (ta, tb) = (tl(a.link), tl(b.link));
    for (x, tx, y, ty) in [(a, ta, b, tb), (b, tb, a, ta)] {
        for px in &x.prims {
            for pt in samples(px, &tx) {
                for py in &y.prims {
                    if depth(py, &ty, pt) > 1e-6 {
                        return Some(pt);
                    }
                }
            }
        }
    }
    None
}

/// Resolution: a span is not split once every enclosure is this narrow (mm).
pub const RES: f64 = 0.01;
const MAX_DEPTH: u32 = 30;

fn width(p: &IPrim) -> f64 {
    let wc = |c: &[Interval; 3]| c.iter().map(|x| x.width()).fold(0.0, f64::max);
    match p {
        IPrim::Box { c, e, h } => {
            let we = e
                .iter()
                .flat_map(|v| v.iter().map(|x| x.width()))
                .fold(0.0, f64::max);
            wc(c) + we * (h[0] + h[1] + h[2])
        }
        IPrim::Cyl { c, a, r, hh } => wc(c) + a.iter().map(|x| x.width()).fold(0.0, f64::max) * (r + hh),
    }
}

#[allow(clippy::too_many_arguments)]
fn check_span(
    def: &MachineDef,
    seg: &Segment,
    a: &CBody,
    b: &CBody,
    s0: f64,
    s1: f64,
    clearance: f64,
    depth_left: u32,
    spans: &mut usize,
) -> Verdict {
    *spans += 1;
    let q = q_span(seg, s0, s1);
    let pose = kin::ipose(def, &q);
    let (ta, tb) = (ilink(&pose, a.link), ilink(&pose, b.link));
    let real = a.tree.is_some() || b.tree.is_some() || a.superset || b.superset;
    let (worst, wide) = pair_gap(a, &ta, b, &tb, clearance);
    if worst >= clearance {
        return Verdict::Clear;
    }
    if wide <= RES || depth_left == 0 {
        let sm = 0.5 * (s0 + s1);
        let p = kin::pose(def, &seg.at(sm));
        // a witness from the primitives would be the envelope's, not the real body's: with real
        // geometry a contact stays possible (Near) until an exact check confirms it
        if !real && let Some(w) = witness(a, b, &p) {
            return Verdict::Hit { s: sm, witness: w };
        }
        return Verdict::Near {
            s0,
            s1,
            gap_lo: worst,
        };
    }
    let sm = 0.5 * (s0 + s1);
    // the worse of the two halves: a Hit anywhere beats a Near found earlier (a Near is often the
    // approach to a Hit)
    let first = check_span(def, seg, a, b, s0, sm, clearance, depth_left - 1, spans);
    if matches!(first, Verdict::Hit { .. }) {
        return first;
    }
    let second = check_span(def, seg, a, b, sm, s1, clearance, depth_left - 1, spans);
    match (&first, &second) {
        (_, Verdict::Hit { .. }) | (Verdict::Clear, _) => second,
        _ => first,
    }
}

fn may_pair(a: &CBody, b: &CBody, kind: SegKind) -> bool {
    if a.link == b.link
        || a.ignore.contains(&b.name)
        || b.ignore.contains(&a.name)
        || a.apart.contains(&b.name)
        || b.apart.contains(&a.name)
    {
        return false;
    }
    let cut = |x: &CBody, y: &CBody| {
        // a cutting tool in the stock on a feed move cuts it; in a superset of it (the stock as
        // first given) on any move, it may be over a region already cut
        matches!(x.role, Role::Tool { cutting: true })
            && y.role == Role::Stock
            && (kind != SegKind::Rapid || y.superset)
    };
    let through = |x: &CBody, y: &CBody| x.passes_stock && y.role == Role::Stock;
    !(cut(a, b) || cut(b, a) || through(a, b) || through(b, a))
}

/// Checks every pair of bodies through every segment. `work` are the workpiece bodies (stock,
/// fixture); the tool's bodies follow the tool each segment carries.
pub fn check(s: &Setup, tl: &Timeline, work: &[CBody]) -> Report {
    check_with(s, tl, work, &Trees::new())
}

/// `check` with the machine bodies' real geometry where `trees` gives it (mesh.rs).
pub fn check_with(s: &Setup, tl: &Timeline, work: &[CBody], trees: &Trees) -> Report {
    check_pairs(s, tl, work, trees, &Pairs::default())
}

/// Which pairs `check_pairs` checks, and how far.
pub struct Pairs<'a> {
    /// The pairs to check (each as `may_pair` gives it, in the same order): all by default.
    pub keep: &'a dyn Fn(&CBody, &CBody) -> bool,
    /// A pair is not checked again after its first contact (its first is reported).
    pub first_only: bool,
    /// The spans the check may spend: once over, it stops before the next move
    /// (`Report::cut_short`). None: no bound.
    pub max_spans: Option<usize>,
}

impl Default for Pairs<'_> {
    fn default() -> Self {
        Pairs {
            keep: &|_, _| true,
            first_only: false,
            max_spans: None,
        }
    }
}

/// `check_with` on the pairs `p` keeps, as far as its budget goes: e.g. a CAM job's machine
/// check, which leaves the tool against the stock and the fixture to its exact checker, checks
/// the pairs with a machine body, and reports each pair's first contact.
pub fn check_pairs(s: &Setup, tl: &Timeline, work: &[CBody], trees: &Trees, p: &Pairs) -> Report {
    let def = s.def;
    let machine = machine_bodies_with(def, trees);
    let mut rep = Report::default();
    let mut tool_cache: Vec<(u32, Vec<CBody>)> = Vec::new();
    let mut met: Vec<(String, String)> = Vec::new();
    let mut shapes = std::collections::HashMap::new();
    for (si, seg) in tl.segments.iter().enumerate() {
        if p.max_spans.is_some_and(|m| rep.spans > m) {
            rep.cut_short = Some(si);
            break;
        }
        let tools: Vec<CBody> = match seg.tool {
            Some(t) => {
                if !tool_cache.iter().any(|(n, _)| *n == t) {
                    tool_cache.push((t, tool_bodies(s, t)));
                }
                tool_cache.iter().find(|(n, _)| *n == t).unwrap().1.clone()
            }
            None => Vec::new(),
        };
        let all: Vec<&CBody> = machine.iter().chain(tools.iter()).chain(work.iter()).collect();
        for i in 0..all.len() {
            for j in i + 1..all.len() {
                let (a, b) = (all[i], all[j]);
                if !may_pair(a, b, seg.kind)
                    || !(p.keep)(a, b)
                    || (p.first_only && met.iter().any(|(x, y)| *x == a.name && *y == b.name))
                {
                    continue;
                }
                rep.pairs_checked += 1;
                let real = a.tree.is_some() || b.tree.is_some();
                // a pair with real geometry on a move (not a pose: that is checked as it is):
                // proven clear over joint-space cells, each once (two
                // bodies' relative pose depends on the joints between their links only, and a
                // program revisits the same cells), else move by move
                if real
                    && seg.q0 != seg.q1
                    && tl.after_skip.iter().all(|d| d.segment != si)
                    && cells_clear(
                        def,
                        seg,
                        a,
                        b,
                        pair_clearance(def, a, b),
                        &mut rep.spans,
                        &mut shapes,
                    )
                {
                    continue;
                }
                let v = segment_pair(def, tl, si, a, b, pair_clearance(def, a, b), &mut rep.spans);
                if v != Verdict::Clear {
                    if a.role == Role::Machine && b.role == Role::Machine && def.zones_unpublished() {
                        let path = format!("zones ({} / {})", a.name, b.name);
                        if !rep.unchecked.iter().any(|u| u.path == path) {
                            rep.unchecked.push(crate::sim::Unchecked {
                                path,
                                why: "unknown",
                                line: seg.line,
                                check: "possible contact: crash zones not published for this machine",
                            });
                        }
                    }
                    rep.contacts.push(Contact {
                        line: seg.line,
                        segment: si,
                        a: a.name.clone(),
                        b: b.name.clone(),
                        verdict: v,
                    });
                    if p.first_only {
                        met.push((a.name.clone(), b.name.clone()));
                    }
                }
            }
        }
    }
    rep.skips_proven = skips_proven(tl, &rep.contacts);
    rep
}

/// The machine's bodies at one pose, checked pairwise (a static pose: home, a tool-change
/// position). Used to validate a definition: at home nothing may collide.
pub fn check_pose(def: &MachineDef, q: &[f64]) -> Vec<(String, String, Verdict)> {
    let seg = Segment {
        line: 0,
        kind: SegKind::Rapid,
        q0: q.to_vec(),
        q1: q.to_vec(),
        path: Path::Line,
        t0: 0.0,
        t_min: 0.0,
        t_stop: 0.0,
        tool: None,
        spindle: None,
    };
    let bodies = machine_bodies(def);
    let mut out = Vec::new();
    let mut spans = 0;
    for i in 0..bodies.len() {
        for j in i + 1..bodies.len() {
            let (a, b) = (&bodies[i], &bodies[j]);
            if !may_pair(a, b, SegKind::Rapid) {
                continue;
            }
            let v = check_span(
                def,
                &seg,
                a,
                b,
                0.0,
                1.0,
                pair_clearance(def, a, b),
                4,
                &mut spans,
            );
            if v != Verdict::Clear {
                out.push((a.name.clone(), b.name.clone(), v));
            }
        }
    }
    out
}

/// A dense sampling test for overlap (tests only: a grid of points through each primitive of a,
/// checked inside b, and the other way). Not a proof of anything; the soundness test uses it to
/// look for a contradiction of `Clear`.
pub fn dense_overlap(a: &CBody, b: &CBody, pose: &[Rigid]) -> bool {
    let tl = |l: Option<usize>| match l {
        Some(i) => pose[i],
        None => Rigid::ID,
    };
    let (ta, tb) = (tl(a.link), tl(b.link));
    let grid = |p: &Prim, t: &Rigid| -> Vec<V3> {
        let n = 9;
        let mut out = Vec::new();
        match p {
            Prim::Box { min, max } => {
                for i in 0..n {
                    for j in 0..n {
                        for k in 0..n {
                            let f = |m: usize, lo: f64, hi: f64| lo + (hi - lo) * m as f64 / (n - 1) as f64;
                            out.push(t.apply([
                                f(i, min[0], max[0]),
                                f(j, min[1], max[1]),
                                f(k, min[2], max[2]),
                            ]));
                        }
                    }
                }
            }
            Prim::OBox { o, axes, size } => {
                for i in 0..n {
                    for j in 0..n {
                        for k in 0..n {
                            let f = [i, j, k].map(|m| m as f64 / (n - 1) as f64);
                            out.push(t.apply(Prim::obox_at(o, axes, size, f)));
                        }
                    }
                }
            }
            Prim::Cyl { base, axis, r, h } => {
                let u = if axis[0].abs() < 0.9 {
                    kin::cross(*axis, [1.0, 0.0, 0.0])
                } else {
                    kin::cross(*axis, [0.0, 1.0, 0.0])
                };
                let u = kin::scale(u, 1.0 / kin::norm(u));
                let v = kin::cross(*axis, u);
                for i in 0..n {
                    for j in 0..n {
                        for k in 0..2 * n {
                            let z = h * i as f64 / (n - 1) as f64;
                            let rr = r * j as f64 / (n - 1) as f64;
                            let (sn, cs) = kin::sin_cos_deg(360.0 * k as f64 / (2 * n) as f64);
                            let p = kin::add(
                                kin::add(*base, kin::scale(*axis, z)),
                                kin::add(kin::scale(u, rr * cs), kin::scale(v, rr * sn)),
                            );
                            out.push(t.apply(p));
                        }
                    }
                }
            }
        }
        out
    };
    for (x, tx, y, ty) in [(a, ta, b, tb), (b, tb, a, ta)] {
        for px in &x.prims {
            for pt in grid(px, &tx) {
                if y.prims.iter().any(|py| depth(py, &ty, pt) > 0.0) {
                    return true;
                }
            }
        }
    }
    false
}

// ------------------------------------------------------------------------------------------
// Two channels (sim::multi): a pair of bodies, each moved by one channel's segment, with the two
// segments' parameters independent (any relative timing).

/// The channels (joint letter digits: Z2 is channel 2, Z channel 1) whose joints move a body.
pub fn body_channels(def: &MachineDef, b: &CBody) -> Vec<u8> {
    let mut out: Vec<u8> = Vec::new();
    let Some(l) = b.link else { return out };
    for j in def.chain(&def.joints[l].name).unwrap_or_default() {
        let letter = &def.joints[j].letter;
        let base = letter.trim_end_matches(|c: char| c.is_ascii_digit());
        let ch: u8 = letter[base.len()..].parse().unwrap_or(1);
        if !out.contains(&ch) {
            out.push(ch);
        }
    }
    out
}

/// The joints channel `ch` drives.
pub fn channel_joints(def: &MachineDef, ch: u8) -> Vec<usize> {
    (0..def.joints.len())
        .filter(|&j| {
            let letter = &def.joints[j].letter;
            let base = letter.trim_end_matches(|c: char| c.is_ascii_digit());
            letter[base.len()..].parse::<u8>().unwrap_or(1) == ch
        })
        .collect()
}

/// Body `a` moved by segment `sa` (channel A's joints `ja`) against body `b` moved by `sb` (the
/// other joints), over every pair of times: Clear only if the pair keeps `clearance` for all
/// sa ∈ [0, 1] and sb ∈ [0, 1] independently. A Hit's `s` is sa's.
#[allow(clippy::too_many_arguments)]
pub fn check_two(
    def: &MachineDef,
    sa: &Segment,
    sb: &Segment,
    ja: &[usize],
    a: &CBody,
    b: &CBody,
    clearance: f64,
    spans: &mut usize,
) -> Verdict {
    let mut budget = TWO_BUDGET;
    two_span(
        def,
        sa,
        sb,
        ja,
        a,
        b,
        [0.0, 1.0],
        [0.0, 1.0],
        clearance,
        TWO_DEPTH,
        spans,
        &mut budget,
    )
}

/// Two parameters split one at a time: this deep reaches 2^-12 of each segment. Past the
/// budget of spans a pair is left Near (not proven clear), never Clear.
const TWO_DEPTH: u32 = 24;
const TWO_BUDGET: usize = 4096;

#[allow(clippy::too_many_arguments)]
fn two_span(
    def: &MachineDef,
    sa: &Segment,
    sb: &Segment,
    ja: &[usize],
    a: &CBody,
    b: &CBody,
    ra: [f64; 2],
    rb: [f64; 2],
    clearance: f64,
    depth_left: u32,
    spans: &mut usize,
    budget: &mut usize,
) -> Verdict {
    *spans += 1;
    let qa = q_span(sa, ra[0], ra[1]);
    let qb = q_span(sb, rb[0], rb[1]);
    let q: Vec<Interval> = (0..qa.len())
        .map(|j| if ja.contains(&j) { qa[j] } else { qb[j] })
        .collect();
    let pose = kin::ipose(def, &q);
    let (ta, tb) = (ilink(&pose, a.link), ilink(&pose, b.link));
    let pa: Vec<IPrim> = a.prims.iter().map(|p| place(p, &ta)).collect();
    let pb: Vec<IPrim> = b.prims.iter().map(|p| place(p, &tb)).collect();
    let mut worst = f64::INFINITY;
    let mut wide = 0.0f64;
    for x in &pa {
        for y in &pb {
            let g = gap_lo(x, y);
            worst = worst.min(g);
            if g < clearance {
                wide = wide.max(width(x) + width(y));
            }
        }
    }
    if worst >= clearance {
        return Verdict::Clear;
    }
    let (ma, mb) = (0.5 * (ra[0] + ra[1]), 0.5 * (rb[0] + rb[1]));
    *budget = budget.saturating_sub(1);
    if wide <= RES || depth_left == 0 || *budget == 0 {
        let (xa, xb) = (sa.at(ma), sb.at(mb));
        let qm: Vec<f64> = (0..xa.len())
            .map(|j| if ja.contains(&j) { xa[j] } else { xb[j] })
            .collect();
        if let Some(w) = witness(a, b, &kin::pose(def, &qm)) {
            return Verdict::Hit { s: ma, witness: w };
        }
        return Verdict::Near {
            s0: ra[0],
            s1: ra[1],
            gap_lo: worst,
        };
    }
    // split the parameter whose segment moves more over its span
    let move_of = |sg: &Segment, r: [f64; 2]| -> f64 {
        sg.q0
            .iter()
            .zip(&sg.q1)
            .map(|(x, y)| (y - x).abs())
            .fold(0.0, f64::max)
            * (r[1] - r[0])
    };
    let halves: [([f64; 2], [f64; 2]); 2] = if move_of(sa, ra) >= move_of(sb, rb) {
        [([ra[0], ma], rb), ([ma, ra[1]], rb)]
    } else {
        [(ra, [rb[0], mb]), (ra, [mb, rb[1]])]
    };
    let first = two_span(
        def,
        sa,
        sb,
        ja,
        a,
        b,
        halves[0].0,
        halves[0].1,
        clearance,
        depth_left - 1,
        spans,
        budget,
    );
    if matches!(first, Verdict::Hit { .. }) {
        return first;
    }
    let second = two_span(
        def,
        sa,
        sb,
        ja,
        a,
        b,
        halves[1].0,
        halves[1].1,
        clearance,
        depth_left - 1,
        spans,
        budget,
    );
    match (&first, &second) {
        (_, Verdict::Hit { .. }) | (Verdict::Clear, _) => second,
        _ => first,
    }
}

/// A move after a skip (probe) move, for every place the probe can stop: the skip moved along
/// `skip` (a line) and stopped at an unknown u ∈ [0, 1]; on `seg`, joint j starts at the skip's
/// point P_j(u) where `start[j]`, ends there where `end[j]`, and is the segment's own value
/// otherwise. Clear only if the pair keeps `clearance` for every (u, s) ∈ [0, 1]²; a Hit's `s` is
/// the segment's.
#[allow(clippy::too_many_arguments)]
pub fn check_after_skip(
    def: &MachineDef,
    skip: &Segment,
    seg: &Segment,
    start: &[bool],
    end: &[bool],
    a: &CBody,
    b: &CBody,
    clearance: f64,
    spans: &mut usize,
) -> Verdict {
    if !matches!(skip.path, Path::Line) || !matches!(seg.path, Path::Line) {
        return Verdict::Near {
            s0: 0.0,
            s1: 1.0,
            gap_lo: f64::NEG_INFINITY,
        };
    }
    let mut budget = TWO_BUDGET;
    after_skip_span(
        def,
        skip,
        seg,
        start,
        end,
        a,
        b,
        [0.0, 1.0],
        [0.0, 1.0],
        clearance,
        TWO_DEPTH,
        spans,
        &mut budget,
    )
}

/// The joint values over u ∈ ru (the skip's stop) and s ∈ rs (along the move after it).
fn after_skip_q(
    skip: &Segment,
    seg: &Segment,
    start: &[bool],
    end: &[bool],
    ru: [f64; 2],
    rs: [f64; 2],
) -> Vec<Interval> {
    let p = q_span(skip, ru[0], ru[1]);
    let own = q_span(seg, rs[0], rs[1]);
    let sv = Interval::new(rs[0], rs[1]);
    let one_s = Interval::new(1.0 - rs[1], 1.0 - rs[0]);
    (0..own.len())
        .map(|j| match (start[j], end[j]) {
            (false, false) => own[j],
            (true, true) => p[j],
            // from the stop to the segment's own end: P (1 − s) + s T
            (true, false) => p[j] * one_s + sv * seg.q1[j],
            // from the segment's own start to the stop
            (false, true) => one_s * seg.q0[j] + sv * p[j],
        })
        .collect()
}

#[allow(clippy::too_many_arguments)]
fn after_skip_span(
    def: &MachineDef,
    skip: &Segment,
    seg: &Segment,
    start: &[bool],
    end: &[bool],
    a: &CBody,
    b: &CBody,
    ru: [f64; 2],
    rs: [f64; 2],
    clearance: f64,
    depth_left: u32,
    spans: &mut usize,
    budget: &mut usize,
) -> Verdict {
    *spans += 1;
    let q = after_skip_q(skip, seg, start, end, ru, rs);
    let pose = kin::ipose(def, &q);
    let (ta, tb) = (ilink(&pose, a.link), ilink(&pose, b.link));
    let pa: Vec<IPrim> = a.prims.iter().map(|p| place(p, &ta)).collect();
    let pb: Vec<IPrim> = b.prims.iter().map(|p| place(p, &tb)).collect();
    let mut worst = f64::INFINITY;
    let mut wide = 0.0f64;
    for x in &pa {
        for y in &pb {
            let g = gap_lo(x, y);
            worst = worst.min(g);
            if g < clearance {
                wide = wide.max(width(x) + width(y));
            }
        }
    }
    if worst >= clearance {
        return Verdict::Clear;
    }
    let (mu, ms) = (0.5 * (ru[0] + ru[1]), 0.5 * (rs[0] + rs[1]));
    *budget = budget.saturating_sub(1);
    if wide <= RES || depth_left == 0 || *budget == 0 {
        // a witness at the midpoint pose
        let pu = skip.at(mu);
        let qm: Vec<f64> = (0..pu.len())
            .map(|j| {
                let a0 = if start[j] { pu[j] } else { seg.q0[j] };
                let a1 = if end[j] { pu[j] } else { seg.q1[j] };
                a0 + ms * (a1 - a0)
            })
            .collect();
        if let Some(w) = witness(a, b, &kin::pose(def, &qm)) {
            return Verdict::Hit { s: ms, witness: w };
        }
        return Verdict::Near {
            s0: rs[0],
            s1: rs[1],
            gap_lo: worst,
        };
    }
    // split the parameter that moves the joints more over its span
    let moves = |sg: &Segment| -> f64 {
        sg.q0
            .iter()
            .zip(&sg.q1)
            .map(|(x, y)| (y - x).abs())
            .fold(0.0, f64::max)
    };
    let halves: [([f64; 2], [f64; 2]); 2] =
        if moves(skip) * (ru[1] - ru[0]) >= (moves(seg) + moves(skip)) * (rs[1] - rs[0]) {
            [([ru[0], mu], rs), ([mu, ru[1]], rs)]
        } else {
            [(ru, [rs[0], ms]), (ru, [ms, rs[1]])]
        };
    let mut out = Verdict::Clear;
    for (hu, hs) in halves {
        let v = after_skip_span(
            def,
            skip,
            seg,
            start,
            end,
            a,
            b,
            hu,
            hs,
            clearance,
            depth_left - 1,
            spans,
            budget,
        );
        match v {
            Verdict::Hit { .. } => return v,
            Verdict::Clear => {}
            _ => out = v,
        }
    }
    out
}

/// `check` over the pairs `keep` admits (a multi-channel run checks each channel's own pairs
/// with this, the cross-channel ones with check_two).
pub fn check_where(
    s: &Setup,
    tl: &Timeline,
    work: &[CBody],
    keep: &dyn Fn(&CBody, &CBody) -> bool,
) -> Report {
    let def = s.def;
    let machine = machine_bodies(def);
    let mut rep = Report::default();
    for (si, seg) in tl.segments.iter().enumerate() {
        let tools: Vec<CBody> = seg.tool.map(|t| tool_bodies(s, t)).unwrap_or_default();
        let all: Vec<&CBody> = machine.iter().chain(tools.iter()).chain(work.iter()).collect();
        for i in 0..all.len() {
            for j in i + 1..all.len() {
                let (a, b) = (all[i], all[j]);
                if !may_pair(a, b, seg.kind) || !keep(a, b) {
                    continue;
                }
                rep.pairs_checked += 1;
                let v = segment_pair(def, tl, si, a, b, pair_clearance(def, a, b), &mut rep.spans);
                if v != Verdict::Clear {
                    rep.contacts.push(Contact {
                        line: seg.line,
                        segment: si,
                        a: a.name.clone(),
                        b: b.name.clone(),
                        verdict: v,
                    });
                }
            }
        }
    }
    rep.skips_proven = skips_proven(tl, &rep.contacts);
    rep
}

/// may_pair and the pair's clearance, for sim::multi.
pub fn pair_rule(def: &MachineDef, a: &CBody, b: &CBody, kind: SegKind) -> Option<f64> {
    may_pair(a, b, kind).then(|| pair_clearance(def, a, b))
}
