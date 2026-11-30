//! Inverse kinematics: the joint values that put a chain's tool at a target position, or pose,
//! within the joints' limits; or why there are none (research/gaps/robotics-rendering-plan.md §5).
//!
//! The method is damped least squares (Levenberg-Marquardt) on the chain's analytic Jacobian
//! (each joint's axis and origin in the world):
//!
//! - **Singularities.** The damping grows as the smallest singular value falls below a fraction
//!   of the largest (Maciejewski and Klein's rule). The step stays bounded through a singular
//!   configuration instead of blowing up; the singular values come from a Jacobi eigen solve of
//!   J Jᵀ (at most 6 × 6).
//! - **Limits.** Limits are an active set. A value that would leave its range is held at the
//!   bound and its column dropped, then the step is solved again for the rest. A revolute joint
//!   with no limit is continuous.
//! - **Redundancy.** With more joints than the task's rows (a 7-joint arm at a pose, any arm at a
//!   position alone), a null-space step moves each limited joint toward the middle of its range
//!   without moving the tool: the remaining freedom is used and never fights the task.
//! - **Restarts.** From the starting values, then from Halton points inside the limits: a
//!   deterministic set, so native and wasm give the same answer. Of the seeds that reach the
//!   target, the answer is the one nearest the start (a drag moves continuously).
//!
//! Units are URDF's for the joint values (rad, m) and mm for positions. Trig goes through dmath
//! only.

use forge_math::{Frame, Point3, UnitVec3, Vec3, dmath};

/// A joint of a chain, in its parent's frame (mm), as the URDF view has it: the child's frame
/// is `parent ∘ origin ∘ motion(q)`.
#[derive(Clone, Debug, PartialEq)]
pub struct ChainJoint {
    pub name: String,
    pub kind: JointKind,
    pub origin: Frame,
    /// Unit, in the joint's frame.
    pub axis: [f64; 3],
    /// (lo, hi) in rad or m; None on a revolute joint: continuous.
    pub limit: Option<(f64, f64)>,
    /// Follows another joint of the chain (its index, multiplier, offset): not a variable.
    pub mimic: Option<(usize, f64, f64)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JointKind {
    Revolute,
    Prismatic,
    Fixed,
}

/// A serial chain from its base (the world) to its tool, the joints in order.
#[derive(Clone, Debug, PartialEq)]
pub struct Chain {
    pub joints: Vec<ChainJoint>,
    /// The tool's frame in the last link's.
    pub tool: Frame,
}

/// Where the tool should be: a position (mm), and with `rot` a full pose.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Target {
    pub pos: Point3,
    pub rot: Option<Frame>,
}

/// Why a target has no solution.
#[derive(Clone, Debug, PartialEq)]
pub enum Reason {
    /// Farther from the base than the chain reaches (mm).
    OutOfReach { distance: f64, reach: f64 },
    /// Reached only past these joints' limits: the nearest within them stops there.
    JointLimits { joints: Vec<String> },
    /// The chain cannot move the tool that way here (its smallest singular value, and the joints
    /// whose axes line up).
    Singular { sigma: f64, joints: Vec<String> },
    /// None of the seeds converged, for no reason above.
    NoConvergence,
}

impl Reason {
    pub fn kind(&self) -> &'static str {
        match self {
            Reason::OutOfReach { .. } => "OutOfReach",
            Reason::JointLimits { .. } => "JointLimits",
            Reason::Singular { .. } => "Singular",
            Reason::NoConvergence => "NoConvergence",
        }
    }
    pub fn words(&self) -> String {
        match self {
            Reason::OutOfReach { distance, reach } => format!(
                "the target is {} mm from the base; the chain reaches {} mm",
                short(*distance),
                short(*reach)
            ),
            Reason::JointLimits { joints } => {
                format!("reached only past the limits of {}", joints.join(", "))
            }
            Reason::Singular { sigma, joints } => format!(
                "singular here (smallest singular value {}): {} cannot move the tool that way",
                short(*sigma),
                if joints.is_empty() {
                    "the chain".to_string()
                } else {
                    joints.join(", ")
                }
            ),
            Reason::NoConvergence => "no seed converged on the target".into(),
        }
    }
}

fn short(v: f64) -> String {
    let s = format!("{v:.3}");
    let s = s.trim_end_matches('0').trim_end_matches('.').to_string();
    if s == "-0" { "0".into() } else { s }
}

/// What a solve found.
#[derive(Clone, Debug, PartialEq)]
pub struct Solved {
    pub reachable: bool,
    /// Every joint's value (mimics included), in the chain's order: the answer, or the nearest
    /// found when unreachable.
    pub q: Vec<f64>,
    /// The tool's distance from the target (mm) and its turn from the target's (rad).
    pub pos_err: f64,
    pub rot_err: f64,
    pub reason: Option<Reason>,
    /// At the answer: the Jacobian's smallest and largest singular values, and Yoshikawa's
    /// manipulability (their product).
    pub sigma_min: f64,
    pub sigma_max: f64,
    pub manipulability: f64,
    /// The joints at a limit at the answer.
    pub at_limits: Vec<String>,
    /// Variables beyond the task's rows (the null space's size).
    pub redundancy: usize,
    pub iterations: usize,
}

/// How close is reached.
#[derive(Clone, Copy, Debug)]
pub struct Tolerance {
    pub pos_mm: f64,
    pub rot_rad: f64,
}

impl Default for Tolerance {
    fn default() -> Tolerance {
        Tolerance {
            pos_mm: 1e-6,
            rot_rad: 1e-9,
        }
    }
}

/// A turn by `t` about the unit axis `u` (Rodrigues), as a frame at the origin: the URDF view's.
pub fn turn(u: [f64; 3], t: f64) -> Frame {
    let (s, c) = dmath::sin_cos(t);
    let k = 1.0 - c;
    let (x, y, z) = (u[0], u[1], u[2]);
    let ex = Vec3::new(c + x * x * k, y * x * k + z * s, z * x * k - y * s);
    let ez = Vec3::new(x * z * k + y * s, y * z * k - x * s, c + z * z * k);
    let ez = ez.normalize().unwrap_or(UnitVec3::Z);
    Frame::from_zx(Point3::ORIGIN, ez, ex).unwrap_or(Frame::WORLD)
}

impl ChainJoint {
    fn motion(&self, v: f64) -> Frame {
        let a = self.axis;
        match self.kind {
            JointKind::Revolute => turn(a, v),
            JointKind::Prismatic => Frame::WORLD.with_origin(Point3::new(
                a[0] * v * 1000.0,
                a[1] * v * 1000.0,
                a[2] * v * 1000.0,
            )),
            JointKind::Fixed => Frame::WORLD,
        }
    }
    fn moves(&self) -> bool {
        self.kind != JointKind::Fixed && self.mimic.is_none()
    }
}

/// A joint's world origin and axis at some values.
struct Placed {
    at: Point3,
    axis: Vec3,
}

impl Chain {
    /// The variables: the joints that move and follow no other, by index.
    pub fn variables(&self) -> Vec<usize> {
        (0..self.joints.len())
            .filter(|k| self.joints[*k].moves())
            .collect()
    }

    /// Every joint's value from the variables' (mimics from their leaders, fixed 0).
    pub fn expand(&self, vars: &[f64]) -> Vec<f64> {
        let ix = self.variables();
        let mut q = vec![0.0; self.joints.len()];
        for (k, v) in ix.iter().zip(vars) {
            q[*k] = *v;
        }
        for k in 0..self.joints.len() {
            if let Some((l, m, off)) = self.joints[k].mimic {
                q[k] = m * q.get(l).copied().unwrap_or(0.0) + off;
            }
        }
        q
    }

    /// The tool's frame in the world at these joint values (every joint's).
    pub fn tool_at(&self, q: &[f64]) -> Frame {
        self.forward(q).0
    }

    fn forward(&self, q: &[f64]) -> (Frame, Vec<Placed>) {
        let mut f = Frame::WORLD;
        let mut placed = Vec::with_capacity(self.joints.len());
        for (j, v) in self.joints.iter().zip(q) {
            let at = f.compose(&j.origin);
            placed.push(Placed {
                at: at.origin,
                axis: at.vec_to_world(Vec3::new(j.axis[0], j.axis[1], j.axis[2])),
            });
            f = at.compose(&j.motion(*v));
        }
        (f.compose(&self.tool), placed)
    }

    /// The Jacobian's columns (one per variable): the tool point's velocity (mm per rad or per
    /// m) and the angular velocity (times ROT_MM, as the error weights it), per unit of the
    /// variable.
    fn jacobian(&self, q: &[f64], tool: Point3, placed: &[Placed], vars: &[usize]) -> Vec<[f64; 6]> {
        let _ = q;
        let col = |k: usize| -> [f64; 6] {
            let p = &placed[k];
            match self.joints[k].kind {
                JointKind::Revolute => {
                    let v = p.axis.cross(tool - p.at);
                    // the turn's rows weighted as the error's are (ROT_MM a radian)
                    let w = p.axis * ROT_MM;
                    [v.x, v.y, v.z, w.x, w.y, w.z]
                }
                JointKind::Prismatic => {
                    let v = p.axis * 1000.0;
                    [v.x, v.y, v.z, 0.0, 0.0, 0.0]
                }
                JointKind::Fixed => [0.0; 6],
            }
        };
        vars.iter()
            .map(|&k| {
                let mut c = col(k);
                // a mimic of this joint moves with it, its multiplier times
                for (m, j) in self.joints.iter().enumerate() {
                    if let Some((l, mult, _)) = j.mimic
                        && l == k
                    {
                        let d = col(m);
                        for r in 0..6 {
                            c[r] += mult * d[r];
                        }
                    }
                }
                c
            })
            .collect()
    }

    /// The farthest the tool can be from the base: every link's length, each slide's travel and
    /// the tool's offset, added.
    pub fn reach(&self) -> f64 {
        let mut r = 0.0;
        for j in &self.joints {
            r += (j.origin.origin - Point3::ORIGIN).length();
            if j.kind == JointKind::Prismatic {
                let (lo, hi) = j.limit.unwrap_or((0.0, 0.0));
                r += lo.abs().max(hi.abs()) * 1000.0;
            }
        }
        r + (self.tool.origin - Point3::ORIGIN).length()
    }

    /// The base's position: the first joint's origin (the chain's reach is measured from it).
    fn base(&self) -> Point3 {
        self.joints.first().map_or(Point3::ORIGIN, |j| j.origin.origin)
    }
}

/// The turn (axis times angle, rad) that takes frame `from`'s axes to `to`'s.
fn rot_error(to: &Frame, from: &Frame) -> Vec3 {
    // R = To · Fromᵀ, columns of world axes
    let (tx, ty, tz) = (to.x().get(), to.y().get(), to.z().get());
    let (fx, fy, fz) = (from.x().get(), from.y().get(), from.z().get());
    // R v = Σ t_i (f_i · v): rows of R are R[r][c] = Σ_i t_i[r] f_i[c]
    let t = [tx, ty, tz];
    let f = [fx, fy, fz];
    let g = |v: Vec3, k: usize| [v.x, v.y, v.z][k];
    let mut r = [[0.0; 3]; 3];
    for (row, rr) in r.iter_mut().enumerate() {
        for (c, x) in rr.iter_mut().enumerate() {
            *x = (0..3).map(|i| g(t[i], row) * g(f[i], c)).sum();
        }
    }
    let v = Vec3::new(r[2][1] - r[1][2], r[0][2] - r[2][0], r[1][0] - r[0][1]) * 0.5;
    let s = v.length();
    let c = (r[0][0] + r[1][1] + r[2][2] - 1.0) * 0.5;
    let angle = dmath::atan2(s, c);
    if s > 1e-12 {
        return v * (angle / s);
    }
    if c > 0.0 {
        return Vec3::ZERO;
    }
    // a half turn: the axis is the largest column of (R + I) / 2
    let cols = [
        Vec3::new(r[0][0] + 1.0, r[1][0], r[2][0]),
        Vec3::new(r[0][1], r[1][1] + 1.0, r[2][1]),
        Vec3::new(r[0][2], r[1][2], r[2][2] + 1.0),
    ];
    let best = cols
        .iter()
        .copied()
        .max_by(|a, b| a.length().total_cmp(&b.length()))
        .unwrap_or(Vec3::X);
    best.normalize()
        .map_or(Vec3::ZERO, |u| u.get() * std::f64::consts::PI)
}

/// The symmetric m × m matrix's eigenvalues (cyclic Jacobi), deterministic.
fn eigenvalues(mut a: Vec<Vec<f64>>) -> Vec<f64> {
    let n = a.len();
    for _ in 0..64 {
        let off: f64 = (0..n)
            .flat_map(|i| (0..n).filter(move |j| *j != i).map(move |j| (i, j)))
            .map(|(i, j)| a[i][j] * a[i][j])
            .sum();
        if off < 1e-30 {
            break;
        }
        for p in 0..n {
            for q in p + 1..n {
                if a[p][q].abs() < 1e-300 {
                    continue;
                }
                let theta = (a[q][q] - a[p][p]) / (2.0 * a[p][q]);
                let t = theta.signum().max(0.0) * 2.0 - 1.0;
                let t = if theta == 0.0 {
                    1.0
                } else {
                    t / (theta.abs() + (theta * theta + 1.0).sqrt())
                };
                let c = 1.0 / (t * t + 1.0).sqrt();
                let s = t * c;
                for row in a.iter_mut() {
                    let (akp, akq) = (row[p], row[q]);
                    row[p] = c * akp - s * akq;
                    row[q] = s * akp + c * akq;
                }
                let (rp, rq) = (a[p].clone(), a[q].clone());
                for k in 0..n {
                    a[p][k] = c * rp[k] - s * rq[k];
                    a[q][k] = s * rp[k] + c * rq[k];
                }
            }
        }
    }
    (0..n).map(|i| a[i][i].max(0.0)).collect()
}

/// x with A x = b, A symmetric positive definite (Cholesky); None if it is not.
fn spd_solve(a: &[Vec<f64>], b: &[f64]) -> Option<Vec<f64>> {
    let n = b.len();
    let mut l = vec![vec![0.0; n]; n];
    for i in 0..n {
        for j in 0..=i {
            let s: f64 = (0..j).map(|k| l[i][k] * l[j][k]).sum();
            if i == j {
                let d = a[i][i] - s;
                if d <= 0.0 || !d.is_finite() {
                    return None;
                }
                l[i][j] = d.sqrt();
            } else {
                l[i][j] = (a[i][j] - s) / l[j][j];
            }
        }
    }
    let mut y = vec![0.0; n];
    for i in 0..n {
        y[i] = (b[i] - (0..i).map(|k| l[i][k] * y[k]).sum::<f64>()) / l[i][i];
    }
    let mut x = vec![0.0; n];
    for i in (0..n).rev() {
        x[i] = (y[i] - (i + 1..n).map(|k| l[k][i] * x[k]).sum::<f64>()) / l[i][i];
    }
    Some(x)
}

/// The radical inverse of k in base b (a Halton coordinate).
fn halton(mut k: usize, b: usize) -> f64 {
    let (mut f, mut r) = (1.0, 0.0);
    while k > 0 {
        f /= b as f64;
        r += f * (k % b) as f64;
        k /= b;
    }
    r
}

const PRIMES: [usize; 12] = [2, 3, 5, 7, 11, 13, 17, 19, 23, 29, 31, 37];

/// A rotation error's weight against mm: a turn of one radian counts as this many mm.
const ROT_MM: f64 = 100.0;

struct Run {
    vars: Vec<f64>,
    pos_err: f64,
    rot_err: f64,
    iterations: usize,
}

impl Chain {
    /// The rows of the error (position mm, then turn × ROT_MM) at these variables.
    fn error(&self, vars: &[f64], t: &Target) -> ([f64; 6], f64, f64) {
        let tool = self.tool_at(&self.expand(vars));
        let d = t.pos - tool.origin;
        let w = t.rot.map_or(Vec3::ZERO, |r| rot_error(&r, &tool));
        (
            [d.x, d.y, d.z, w.x * ROT_MM, w.y * ROT_MM, w.z * ROT_MM],
            d.length(),
            w.length(),
        )
    }

    fn bounds(&self, k: usize) -> Option<(f64, f64)> {
        self.joints[k].limit
    }

    /// One seed's solve.
    fn descend(&self, seed: &[f64], t: &Target, tol: Tolerance, max_iter: usize) -> Run {
        let ix = self.variables();
        let rows = if t.rot.is_some() { 6 } else { 3 };
        let mut vars: Vec<f64> = seed.to_vec();
        let (mut e, mut pe, mut re) = self.error(&vars, t);
        let mut it = 0;
        while it < max_iter {
            if pe <= tol.pos_mm && (t.rot.is_none() || re <= tol.rot_rad) {
                break;
            }
            it += 1;
            let q = self.expand(&vars);
            let (tool, placed) = self.forward(&q);
            let all = self.jacobian(&q, tool.origin, &placed, &ix);
            // the active set: a variable at a bound the step would push past is held
            let mut active: Vec<bool> = vec![true; ix.len()];
            let mut step = vec![0.0; ix.len()];
            for _round in 0..=ix.len() {
                let cols: Vec<usize> = (0..ix.len()).filter(|c| active[*c]).collect();
                step = vec![0.0; ix.len()];
                if cols.is_empty() {
                    break;
                }
                let jj = |r: usize, c: usize| all[cols[c]][r];
                // A = J Jᵀ + λ² I
                let mut a = vec![vec![0.0; rows]; rows];
                for (r1, row) in a.iter_mut().enumerate() {
                    for (r2, x) in row.iter_mut().enumerate() {
                        *x = (0..cols.len()).map(|c| jj(r1, c) * jj(r2, c)).sum();
                    }
                }
                let eig = eigenvalues(a.clone());
                let smax = eig.iter().copied().fold(0.0, f64::max).sqrt();
                // a row no joint can ever move (a planar chain's tilt) is not a singularity:
                // the smallest singular value among those the chain has
                let floor = 1e-20 * smax * smax;
                let smin = eig
                    .iter()
                    .copied()
                    .filter(|e| *e > floor)
                    .fold(f64::INFINITY, f64::min)
                    .sqrt()
                    .min(smax);
                let eps = 1e-2 * smax.max(1e-12);
                let lmax = 1e-1 * smax.max(1e-12);
                let lambda2 = if smin >= eps {
                    1e-12 * smax * smax
                } else {
                    (1.0 - (smin / eps) * (smin / eps)) * lmax * lmax + 1e-12 * smax * smax
                };
                for (k, row) in a.iter_mut().enumerate() {
                    row[k] += lambda2;
                }
                let Some(y) = spd_solve(&a, &e[..rows]) else { break };
                for (c, &v) in cols.iter().enumerate() {
                    step[v] = (0..rows).map(|r| jj(r, c) * y[r]).sum();
                }
                // the null space: toward each limited variable's middle, the task untouched
                if cols.len() > rows {
                    let z: Vec<f64> = cols
                        .iter()
                        .map(|&v| match self.bounds(ix[v]) {
                            Some((lo, hi)) if hi > lo => 0.1 * ((lo + hi) * 0.5 - vars[v]) / (hi - lo),
                            _ => 0.0,
                        })
                        .collect();
                    let jz: Vec<f64> = (0..rows)
                        .map(|r| (0..cols.len()).map(|c| jj(r, c) * z[c]).sum())
                        .collect();
                    if let Some(w) = spd_solve(&a, &jz) {
                        for (c, &v) in cols.iter().enumerate() {
                            step[v] += z[c] - (0..rows).map(|r| jj(r, c) * w[r]).sum::<f64>();
                        }
                    }
                }
                // a bound passed: hold that variable and solve again without it
                let mut held = false;
                for (c, &v) in cols.iter().enumerate() {
                    let _ = c;
                    if let Some((lo, hi)) = self.bounds(ix[v]) {
                        let next = vars[v] + step[v];
                        if (next < lo && vars[v] <= lo + 1e-12) || (next > hi && vars[v] >= hi - 1e-12) {
                            active[v] = false;
                            held = true;
                        }
                    }
                }
                if !held {
                    break;
                }
            }
            // bounded steps, then halved until the error falls
            let biggest = step
                .iter()
                .zip(&ix)
                .map(|(s, &k)| match self.joints[k].kind {
                    JointKind::Prismatic => s.abs() / 0.05,
                    _ => s.abs() / 0.5,
                })
                .fold(0.0, f64::max);
            let scale = if biggest > 1.0 { 1.0 / biggest } else { 1.0 };
            let size = |e: &[f64; 6]| e[..rows].iter().map(|x| x * x).sum::<f64>();
            let now = size(&e);
            let mut h = scale;
            let mut moved = false;
            for _ in 0..12 {
                let trial: Vec<f64> = vars
                    .iter()
                    .zip(&step)
                    .enumerate()
                    .map(|(v, (x, s))| {
                        let n = x + s * h;
                        match self.bounds(ix[v]) {
                            Some((lo, hi)) => n.clamp(lo, hi),
                            None => n,
                        }
                    })
                    .collect();
                let (e2, p2, r2) = self.error(&trial, t);
                if size(&e2) < now {
                    (vars, e, pe, re) = (trial, e2, p2, r2);
                    moved = true;
                    break;
                }
                h *= 0.5;
            }
            if !moved {
                break;
            }
        }
        Run {
            vars,
            pos_err: pe,
            rot_err: re,
            iterations: it,
        }
    }

    /// The joint values (every joint's, as `expand` gives them) that put the tool at `t`,
    /// starting from `start` (every joint's; a variable's is taken from it).
    pub fn solve(&self, t: &Target, start: &[f64], tol: Tolerance) -> Solved {
        let ix = self.variables();
        let rows = if t.rot.is_some() { 6 } else { 3 };
        let start_vars: Vec<f64> = ix
            .iter()
            .map(|&k| {
                let v = start.get(k).copied().unwrap_or(0.0);
                match self.joints[k].limit {
                    Some((lo, hi)) => v.clamp(lo, hi),
                    None => v,
                }
            })
            .collect();
        let mut seeds = vec![start_vars.clone()];
        for s in 1..=24 {
            seeds.push(
                ix.iter()
                    .enumerate()
                    .map(|(c, &k)| {
                        let u = halton(s, PRIMES[c % PRIMES.len()]);
                        let (lo, hi) = match (self.joints[k].limit, self.joints[k].kind) {
                            (Some(b), _) => b,
                            (None, JointKind::Revolute) => (-std::f64::consts::PI, std::f64::consts::PI),
                            (None, _) => (-0.5, 0.5),
                        };
                        lo + (hi - lo) * u
                    })
                    .collect(),
            );
        }
        let close =
            |r: &Run| r.pos_err <= tol.pos_mm * 10.0 && (t.rot.is_none() || r.rot_err <= tol.rot_rad * 1e3);
        let dist = |v: &[f64]| -> f64 { v.iter().zip(&start_vars).map(|(a, b)| (a - b) * (a - b)).sum() };
        let mut best: Option<Run> = None;
        let mut found: Option<Run> = None;
        let mut iterations = 0;
        for (n, seed) in seeds.iter().enumerate() {
            let r = self.descend(seed, t, tol, 200);
            iterations += r.iterations;
            if close(&r) {
                let nearer = found
                    .as_ref()
                    .is_none_or(|f| dist(&r.vars) < dist(&f.vars) - 1e-12);
                if nearer {
                    found = Some(r);
                }
                // the start's own answer is the continuous one: no need to look further
                if n == 0 {
                    break;
                }
                continue;
            }
            let worse = best
                .as_ref()
                .is_none_or(|b| r.pos_err + r.rot_err * ROT_MM < b.pos_err + b.rot_err * ROT_MM);
            if worse {
                best = Some(r);
            }
            // a few seeds past the first answer are enough to prefer the nearest
            if found.is_some() && n >= 8 {
                break;
            }
        }
        let reachable = found.is_some();
        let r = found.or(best).expect("one seed ran");
        let q = self.expand(&r.vars);
        // the Jacobian's spread at the answer
        let (tool, placed) = self.forward(&q);
        let cols = self.jacobian(&q, tool.origin, &placed, &ix);
        let mut a = vec![vec![0.0; rows]; rows];
        for (r1, row) in a.iter_mut().enumerate() {
            for (r2, x) in row.iter_mut().enumerate() {
                *x = cols.iter().map(|c| c[r1] * c[r2]).sum();
            }
        }
        let mut eig = eigenvalues(a);
        eig.sort_by(f64::total_cmp);
        // a task of more rows than variables: those rows are never full rank
        let rank_rows = rows.min(ix.len());
        let top: Vec<f64> = eig.iter().rev().take(rank_rows).map(|v| v.sqrt()).collect();
        let sigma_max = top.first().copied().unwrap_or(0.0);
        let sigma_min = top.last().copied().unwrap_or(0.0);
        let manipulability = top.iter().product::<f64>();
        let at_limits: Vec<String> = ix
            .iter()
            .zip(&r.vars)
            .filter(|(k, v)| {
                self.joints[**k]
                    .limit
                    .is_some_and(|(lo, hi)| (**v - lo).abs() < 1e-9 || (**v - hi).abs() < 1e-9)
            })
            .map(|(k, _)| self.joints[*k].name.clone())
            .collect();
        let reason = (!reachable).then(|| {
            let distance = (t.pos - self.base()).length();
            let reach = self.reach();
            if distance > reach + tol.pos_mm {
                Reason::OutOfReach { distance, reach }
            } else if !at_limits.is_empty() {
                Reason::JointLimits {
                    joints: at_limits.clone(),
                }
            } else if sigma_min < 1e-6 * sigma_max.max(1e-12) {
                Reason::Singular {
                    sigma: sigma_min,
                    joints: aligned(&placed, &ix, &self.joints),
                }
            } else {
                Reason::NoConvergence
            }
        });
        Solved {
            reachable,
            q,
            pos_err: r.pos_err,
            rot_err: r.rot_err,
            reason,
            sigma_min,
            sigma_max,
            manipulability,
            at_limits,
            redundancy: ix.len().saturating_sub(rows),
            iterations,
        }
    }
}

/// The revolute joints whose axes lie on one line with another's (the cause of a singularity).
fn aligned(placed: &[Placed], ix: &[usize], joints: &[ChainJoint]) -> Vec<String> {
    let mut out = vec![];
    for (a, &i) in ix.iter().enumerate() {
        for &j in &ix[a + 1..] {
            if joints[i].kind != JointKind::Revolute || joints[j].kind != JointKind::Revolute {
                continue;
            }
            let (p, q) = (&placed[i], &placed[j]);
            let parallel = p.axis.cross(q.axis).length() < 1e-9;
            let on_line = p.axis.cross(q.at - p.at).length() < 1e-6;
            if parallel && on_line {
                for k in [i, j] {
                    if !out.contains(&joints[k].name) {
                        out.push(joints[k].name.clone());
                    }
                }
            }
        }
    }
    out
}
