//! Sketches in space: points, lines, arcs and splines held by constraints in three dimensions,
//! for paths (a pipe run, a rail, a space frame's members) no plane holds.
//!
//! The planar solver (`solve.rs`) is untouched; this is its own Newton solve: every constraint a
//! residual row, the step the least change that meets them (a damped least-squares step, so a
//! free point stays where it was written), halved while it makes things worse. Degrees of freedom
//! are the parameters less the rank of the constraints' Jacobian where it solved.

use forge_math::linalg::solve_least_squares;
use forge_math::{Point3, Vec3, dmath};

/// Residual below which a constraint counts as met (mm).
pub const SOLVED: f64 = 1e-10;
const MAX_ITERATIONS: usize = 100;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Id(pub u32);

#[derive(Clone, Debug, PartialEq)]
pub enum Ent3 {
    /// Its x, y, z are parameters `p`, `p + 1`, `p + 2`.
    Point {
        p: usize,
    },
    Line {
        a: Id,
        b: Id,
    },
    /// From `a` round to `b` about the centre `c`, counter-clockwise about the unit normal held in
    /// parameters `n..n + 3`.
    Arc {
        c: Id,
        a: Id,
        b: Id,
        n: usize,
    },
    /// The cubic through its points, natural at its ends.
    Spline {
        pts: Vec<Id>,
    },
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Con3 {
    Fixed(Id, Point3),
    Coincident(Id, Id),
    /// A point on a line's whole line.
    OnLine(Id, Id),
    /// A point on the plane through `at` square to `normal`.
    OnPlane(Id, Point3, Vec3),
    /// A line along a direction.
    Along(Id, Vec3),
    Parallel(Id, Id),
    Perpendicular(Id, Id),
    Distance(Id, Id, f64),
    Length(Id, f64),
    /// The angle between two lines' directions.
    Angle(Id, Id, f64),
    /// Two lines of one length, or two arcs of one radius.
    Equal(Id, Id),
    /// A line and an arc tangent where they share an end.
    Tangent(Id, Id),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Solved,
    NotConverged,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Report {
    pub status: Status,
    pub iterations: usize,
    pub max_residual: f64,
    /// The constraints left unmet, by index, when it did not solve.
    pub unmet: Vec<usize>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Error3 {
    Unknown(Id),
    WrongKind(Id),
    BadValue,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Space {
    params: Vec<f64>,
    ents: Vec<(Ent3, bool)>,
    cons: Vec<Con3>,
}

fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
fn norm(a: [f64; 3]) -> f64 {
    dot(a, a).sqrt()
}
fn unit(a: [f64; 3]) -> [f64; 3] {
    let l = norm(a).max(1e-300);
    [a[0] / l, a[1] / l, a[2] / l]
}
fn arr(p: Point3) -> [f64; 3] {
    [p.x, p.y, p.z]
}

impl Space {
    pub fn new() -> Space {
        Space::default()
    }

    fn id(&mut self, e: Ent3) -> Id {
        self.ents.push((e, false));
        Id(self.ents.len() as u32 - 1)
    }

    fn ent(&self, id: Id) -> Result<&Ent3, Error3> {
        self.ents
            .get(id.0 as usize)
            .map(|e| &e.0)
            .ok_or(Error3::Unknown(id))
    }

    pub fn entity(&self, id: Id) -> Option<&Ent3> {
        self.ent(id).ok()
    }

    pub fn ids(&self) -> impl Iterator<Item = Id> + '_ {
        (0..self.ents.len() as u32).map(Id)
    }

    pub fn add_point(&mut self, p: Point3) -> Id {
        let k = self.params.len();
        self.params.extend(arr(p));
        self.id(Ent3::Point { p: k })
    }

    fn need_point(&self, p: Id) -> Result<usize, Error3> {
        match self.ent(p)? {
            Ent3::Point { p } => Ok(*p),
            _ => Err(Error3::WrongKind(p)),
        }
    }

    fn need_line(&self, l: Id) -> Result<(Id, Id), Error3> {
        match self.ent(l)? {
            Ent3::Line { a, b } => Ok((*a, *b)),
            _ => Err(Error3::WrongKind(l)),
        }
    }

    pub fn add_line(&mut self, a: Id, b: Id) -> Result<Id, Error3> {
        self.need_point(a)?;
        self.need_point(b)?;
        Ok(self.id(Ent3::Line { a, b }))
    }

    /// An arc about `c` from `a` to `b`, counter-clockwise about `normal` (its starting guess:
    /// the solve keeps it square to the arc's radii).
    pub fn add_arc(&mut self, c: Id, a: Id, b: Id, normal: Vec3) -> Result<Id, Error3> {
        for p in [c, a, b] {
            self.need_point(p)?;
        }
        let v = [normal.x, normal.y, normal.z];
        if !v.iter().all(|t| t.is_finite()) || norm(v) == 0.0 {
            return Err(Error3::BadValue);
        }
        let n = self.params.len();
        self.params.extend(unit(v));
        Ok(self.id(Ent3::Arc { c, a, b, n }))
    }

    pub fn add_spline(&mut self, pts: &[Id]) -> Result<Id, Error3> {
        if pts.len() < 2 {
            return Err(Error3::BadValue);
        }
        for p in pts {
            self.need_point(*p)?;
        }
        Ok(self.id(Ent3::Spline { pts: pts.to_vec() }))
    }

    pub fn set_construction(&mut self, id: Id, on: bool) -> Result<(), Error3> {
        self.ents.get_mut(id.0 as usize).ok_or(Error3::Unknown(id))?.1 = on;
        Ok(())
    }

    pub fn is_construction(&self, id: Id) -> bool {
        self.ents.get(id.0 as usize).is_some_and(|e| e.1)
    }

    pub fn add_constraint(&mut self, c: Con3) -> Result<usize, Error3> {
        use Con3::*;
        let finite = |v: f64| {
            if v.is_finite() {
                Ok(())
            } else {
                Err(Error3::BadValue)
            }
        };
        match c {
            Fixed(p, at) => {
                self.need_point(p)?;
                finite(at.x + at.y + at.z)?;
            }
            Coincident(p, q) | Distance(p, q, _) => {
                self.need_point(p)?;
                self.need_point(q)?;
            }
            OnLine(p, l) => {
                self.need_point(p)?;
                self.need_line(l)?;
            }
            OnPlane(p, _, n) => {
                self.need_point(p)?;
                if norm(arr_v(n)) == 0.0 {
                    return Err(Error3::BadValue);
                }
            }
            Along(l, d) => {
                self.need_line(l)?;
                if norm(arr_v(d)) == 0.0 {
                    return Err(Error3::BadValue);
                }
            }
            Parallel(l, m) | Perpendicular(l, m) | Angle(l, m, _) => {
                self.need_line(l)?;
                self.need_line(m)?;
            }
            Length(l, _) => {
                self.need_line(l)?;
            }
            Equal(a, b) => match (self.ent(a)?, self.ent(b)?) {
                (Ent3::Line { .. }, Ent3::Line { .. }) | (Ent3::Arc { .. }, Ent3::Arc { .. }) => {}
                _ => return Err(Error3::WrongKind(b)),
            },
            Tangent(l, a) => {
                self.need_line(l)?;
                if !matches!(self.ent(a)?, Ent3::Arc { .. }) {
                    return Err(Error3::WrongKind(a));
                }
            }
        }
        if let Distance(_, _, d) | Length(_, d) | Angle(_, _, d) = c {
            finite(d)?;
        }
        self.cons.push(c);
        Ok(self.cons.len() - 1)
    }

    pub fn constraints(&self) -> &[Con3] {
        &self.cons
    }

    pub fn point(&self, p: Id) -> Point3 {
        let Ok(k) = self.need_point(p) else {
            panic!("{p:?} is not a point")
        };
        Point3::new(self.params[k], self.params[k + 1], self.params[k + 2])
    }

    pub fn move_point(&mut self, p: Id, to: Point3) -> Result<(), Error3> {
        let k = self.need_point(p)?;
        self.params[k..k + 3].copy_from_slice(&arr(to));
        Ok(())
    }

    /// An arc's centre, radius, unit normal and sweep (counter-clockwise about the normal from
    /// its start).
    pub fn arc(&self, id: Id) -> Option<(Point3, f64, Vec3, f64)> {
        let Ent3::Arc { c, a, b, n } = *self.ent(id).ok()? else {
            return None;
        };
        let (c, a, b) = (self.point(c), self.point(a), self.point(b));
        let nn = unit([self.params[n], self.params[n + 1], self.params[n + 2]]);
        let (u, v) = (sub(arr(a), arr(c)), sub(arr(b), arr(c)));
        let s = dot(cross(u, v), nn);
        let sweep = dmath::wrap_tau(dmath::atan2(s, dot(u, v)));
        let sweep = if sweep <= 0.0 { dmath::TAU } else { sweep };
        Some((c, norm(u), Vec3::new(nn[0], nn[1], nn[2]), sweep))
    }

    /// Every constraint's residuals at `x`, and which constraint each row came from (an arc's own
    /// rows `usize::MAX`).
    fn residuals(&self, x: &[f64], out: &mut Vec<f64>, of: &mut Vec<usize>) {
        out.clear();
        of.clear();
        let pt = |id: Id| -> [f64; 3] {
            match self.ents[id.0 as usize].0 {
                Ent3::Point { p } => [x[p], x[p + 1], x[p + 2]],
                _ => [0.0; 3],
            }
        };
        let ends = |l: Id| -> ([f64; 3], [f64; 3]) {
            match self.ents[l.0 as usize].0 {
                Ent3::Line { a, b } => (pt(a), pt(b)),
                _ => ([0.0; 3], [0.0; 3]),
            }
        };
        let dir = |l: Id| {
            let (a, b) = ends(l);
            sub(b, a)
        };
        // the arcs hold themselves round, square to their normals
        for (e, _) in &self.ents {
            if let Ent3::Arc { c, a, b, n } = *e {
                let (c, a, b) = (pt(c), pt(a), pt(b));
                let nn = [x[n], x[n + 1], x[n + 2]];
                out.extend([
                    norm(sub(a, c)) - norm(sub(b, c)),
                    dot(nn, sub(a, c)),
                    dot(nn, sub(b, c)),
                    dot(nn, nn) - 1.0,
                ]);
                of.extend([usize::MAX; 4]);
            }
        }
        for (k, c) in self.cons.iter().enumerate() {
            let before = out.len();
            match *c {
                Con3::Fixed(p, at) => out.extend(sub(pt(p), arr(at))),
                Con3::Coincident(p, q) => out.extend(sub(pt(p), pt(q))),
                Con3::OnLine(p, l) => {
                    let (a, b) = ends(l);
                    out.extend(cross(sub(pt(p), a), unit(sub(b, a))));
                }
                Con3::OnPlane(p, at, nrm) => out.push(dot(sub(pt(p), arr(at)), unit(arr_v(nrm)))),
                Con3::Along(l, d) => out.extend(cross(dir(l), unit(arr_v(d)))),
                Con3::Parallel(l, m) => {
                    let (u, v) = (dir(l), dir(m));
                    out.extend(cross(u, unit(v)));
                }
                Con3::Perpendicular(l, m) => {
                    let (u, v) = (dir(l), dir(m));
                    out.push(dot(u, unit(v)));
                }
                Con3::Distance(p, q, d) => out.push(norm(sub(pt(p), pt(q))) - d),
                Con3::Length(l, d) => out.push(norm(dir(l)) - d),
                Con3::Angle(l, m, a) => {
                    let (u, v) = (unit(dir(l)), unit(dir(m)));
                    let (s, k) = dmath::sin_cos(a);
                    // sin(between - a), as a length along the first line
                    out.push((norm(cross(u, v)) * k - dot(u, v) * s) * norm(dir(l)));
                }
                Con3::Equal(a, b) => match (&self.ents[a.0 as usize].0, &self.ents[b.0 as usize].0) {
                    (Ent3::Line { .. }, Ent3::Line { .. }) => out.push(norm(dir(a)) - norm(dir(b))),
                    (Ent3::Arc { c: ca, a: aa, .. }, Ent3::Arc { c: cb, a: ab, .. }) => {
                        out.push(norm(sub(pt(*aa), pt(*ca))) - norm(sub(pt(*ab), pt(*cb))))
                    }
                    _ => {}
                },
                Con3::Tangent(l, arc) => {
                    let Ent3::Line { a: la, b: lb } = self.ents[l.0 as usize].0 else {
                        continue;
                    };
                    let Ent3::Arc { c, a, b, n } = self.ents[arc.0 as usize].0 else {
                        continue;
                    };
                    // at the end they share, the line along the arc's tangent there (the normal
                    // across the radius), as a length: in space that is two rows, so the bend's
                    // plane holds the line
                    let shared = [a, b].into_iter().find(|e| *e == la || *e == lb).unwrap_or(a);
                    let radius = sub(pt(shared), pt(c));
                    let tangent = unit(cross([x[n], x[n + 1], x[n + 2]], radius));
                    let w = cross(unit(dir(l)), tangent);
                    out.extend(w.map(|t| t * norm(radius)));
                }
            }
            of.extend(std::iter::repeat_n(k, out.len() - before));
        }
    }

    fn worst(r: &[f64]) -> f64 {
        r.iter().fold(0.0f64, |m, v| m.max(v.abs()))
    }

    /// The residuals' Jacobian at `x`, row-major, by central differences.
    fn jacobian(&self, x: &[f64], m: usize) -> Vec<f64> {
        let n = x.len();
        let mut j = vec![0.0; m * n];
        let (mut rp, mut rm, mut of) = (vec![], vec![], vec![]);
        let mut y = x.to_vec();
        for c in 0..n {
            let h = 1e-6 * x[c].abs().max(1.0);
            y[c] = x[c] + h;
            self.residuals(&y, &mut rp, &mut of);
            y[c] = x[c] - h;
            self.residuals(&y, &mut rm, &mut of);
            y[c] = x[c];
            for r in 0..m {
                j[r * n + c] = (rp[r] - rm[r]) / (2.0 * h);
            }
        }
        j
    }

    /// Moves the parameters as little as it can till every constraint holds; each of `pull`
    /// (a parameter, the value it is drawn to, a weight) only pulls.
    fn solve_with(&mut self, pull: &[(usize, f64, f64)]) -> Report {
        let n = self.params.len();
        let (mut r, mut of) = (vec![], vec![]);
        let mut x = self.params.clone();
        // fixed points are where they are fixed, exactly, and never move
        let mut pinned = vec![false; n];
        for c in &self.cons {
            if let Con3::Fixed(p, at) = *c
                && let Ok(k) = self.need_point(p)
            {
                x[k..k + 3].copy_from_slice(&arr(at));
                pinned[k..k + 3].fill(true);
            }
        }
        let mut iterations = 0;
        let full = |s: &Space, x: &[f64], r: &mut Vec<f64>, of: &mut Vec<usize>| {
            s.residuals(x, r, of);
            let m = r.len();
            r.extend(pull.iter().map(|&(k, v, w)| (x[k] - v) * w));
            m
        };
        for _ in 0..MAX_ITERATIONS {
            let m = full(self, &x, &mut r, &mut of);
            if Space::worst(&r[..m]) < SOLVED && pull.is_empty() {
                break;
            }
            iterations += 1;
            let rows = r.len();
            let mut a = self.jacobian(&x, m);
            a.resize(rows * n, 0.0);
            for (i, &(k, _, w)) in pull.iter().enumerate() {
                a[(m + i) * n + k] = w;
            }
            // the least change: each parameter drawn faintly toward staying put
            let mu = 1e-6;
            for c in (0..n).filter(|&c| pinned[c]) {
                for row in 0..rows {
                    a[row * n + c] = 0.0;
                }
            }
            let pinned = &pinned;
            a.extend((0..n).flat_map(|i| {
                (0..n).map(move |j| match (i == j, pinned[j]) {
                    (true, true) => 1.0,
                    (true, false) => mu,
                    _ => 0.0,
                })
            }));
            let mut b: Vec<f64> = r.iter().map(|v| -v).collect();
            b.extend(std::iter::repeat_n(0.0, n));
            let Some(step) = solve_least_squares(&a, rows + n, n, &b) else {
                break;
            };
            let before = r.iter().map(|v| v * v).sum::<f64>();
            let mut t = 1.0;
            let mut moved = false;
            for _ in 0..30 {
                let y: Vec<f64> = x.iter().zip(&step).map(|(a, s)| a + t * s).collect();
                full(self, &y, &mut r, &mut of);
                if r.iter().map(|v| v * v).sum::<f64>() <= before {
                    x = y;
                    moved = true;
                    break;
                }
                t *= 0.5;
            }
            if !moved || step.iter().all(|s| (t * s).abs() < 1e-14) {
                break;
            }
        }
        let m = full(self, &x, &mut r, &mut of);
        let status = if Space::worst(&r[..m]) < SOLVED {
            Status::Solved
        } else {
            Status::NotConverged
        };
        self.params = x;
        let mut unmet: Vec<usize> = (0..m)
            .filter(|&i| r[i].abs() >= 1e-7 && of[i] != usize::MAX)
            .map(|i| of[i])
            .collect();
        unmet.dedup();
        Report {
            status,
            iterations,
            max_residual: Space::worst(&r[..m]),
            unmet,
        }
    }

    pub fn solve(&mut self) -> Report {
        self.solve_with(&[])
    }

    /// Puts points at targets and solves, everything else moving as little as it can; targets
    /// the constraints don't allow only pull.
    pub fn drag_all(&mut self, targets: &[(Id, Point3)]) -> Result<Report, Error3> {
        let before = self.params.clone();
        let held = self.cons.len();
        for &(p, at) in targets {
            self.move_point(p, at)?;
            self.cons.push(Con3::Fixed(p, at));
        }
        let exact = self.solve();
        self.cons.truncate(held);
        if exact.status == Status::Solved {
            return Ok(exact);
        }
        self.params = before;
        let mut pull = vec![];
        for &(p, at) in targets {
            let k = self.need_point(p)?;
            pull.extend([(k, at.x, 1e-3), (k + 1, at.y, 1e-3), (k + 2, at.z, 1e-3)]);
        }
        self.solve_with(&pull);
        Ok(self.solve())
    }

    /// The freedom left where it stands: its parameters less the rank of its constraints.
    pub fn dof(&self) -> usize {
        let (mut r, mut of) = (vec![], vec![]);
        self.residuals(&self.params, &mut r, &mut of);
        let (m, n) = (r.len(), self.params.len());
        if m == 0 {
            return n;
        }
        n - rank(self.jacobian(&self.params, m), m, n)
    }
}

fn arr_v(v: Vec3) -> [f64; 3] {
    [v.x, v.y, v.z]
}

/// The rank of a dense row-major m × n matrix (Householder with column pivoting).
fn rank(mut a: Vec<f64>, m: usize, n: usize) -> usize {
    let col = |a: &[f64], j: usize, from: usize| (from..m).map(|i| a[i * n + j] * a[i * n + j]).sum::<f64>();
    let max0 = (0..n).map(|j| col(&a, j, 0)).fold(0.0, f64::max).sqrt();
    let tol = max0 * 1e-7;
    let mut r = 0;
    for k in 0..m.min(n) {
        let (bj, best) = (k..n)
            .map(|j| (j, col(&a, j, k)))
            .fold((k, -1.0), |b, c| if c.1 > b.1 { c } else { b });
        if best.sqrt() <= tol {
            break;
        }
        for i in 0..m {
            a.swap(i * n + k, i * n + bj);
        }
        let alpha = best.sqrt();
        let s = if a[k * n + k] >= 0.0 { -alpha } else { alpha };
        let mut v: Vec<f64> = (k..m).map(|i| a[i * n + k]).collect();
        v[0] -= s;
        let vv: f64 = v.iter().map(|x| x * x).sum();
        if vv > 0.0 {
            for j in k..n {
                let d: f64 = (k..m).map(|i| v[i - k] * a[i * n + j]).sum();
                let f = 2.0 * d / vv;
                for i in k..m {
                    a[i * n + j] -= f * v[i - k];
                }
            }
        }
        r += 1;
    }
    r
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(x: f64, y: f64, z: f64) -> Point3 {
        Point3::new(x, y, z)
    }

    #[test]
    fn a_free_line_has_six_freedoms_and_constraints_take_them() {
        let mut s = Space::new();
        let (a, b) = (s.add_point(p(0.0, 0.0, 0.0)), s.add_point(p(10.0, 1.0, 2.0)));
        let l = s.add_line(a, b).unwrap();
        assert_eq!(s.dof(), 6);
        s.add_constraint(Con3::Fixed(a, p(0.0, 0.0, 0.0))).unwrap();
        s.add_constraint(Con3::Along(l, Vec3::new(1.0, 0.0, 0.0)))
            .unwrap();
        assert_eq!(s.solve().status, Status::Solved);
        assert_eq!(s.dof(), 1);
        s.add_constraint(Con3::Length(l, 25.0)).unwrap();
        assert_eq!(s.solve().status, Status::Solved);
        assert_eq!(s.dof(), 0);
        let q = s.point(b);
        assert!(
            (q.x - 25.0).abs() < 1e-9 && q.y.abs() < 1e-9 && q.z.abs() < 1e-9,
            "{q:?}"
        );
    }

    #[test]
    fn a_pipe_run_out_of_any_plane_solves_to_its_dimensions() {
        // three legs: along x 100, up z 50, along y 80
        let mut s = Space::new();
        let pts = [
            p(0.0, 0.0, 0.0),
            p(90.0, 3.0, 1.0),
            p(95.0, 2.0, 60.0),
            p(92.0, 70.0, 55.0),
        ]
        .map(|q| s.add_point(q));
        let ls: Vec<Id> = (0..3).map(|i| s.add_line(pts[i], pts[i + 1]).unwrap()).collect();
        s.add_constraint(Con3::Fixed(pts[0], p(0.0, 0.0, 0.0))).unwrap();
        for (l, d, len) in [
            (ls[0], Vec3::new(1.0, 0.0, 0.0), 100.0),
            (ls[1], Vec3::new(0.0, 0.0, 1.0), 50.0),
            (ls[2], Vec3::new(0.0, 1.0, 0.0), 80.0),
        ] {
            s.add_constraint(Con3::Along(l, d)).unwrap();
            s.add_constraint(Con3::Length(l, len)).unwrap();
        }
        let r = s.solve();
        assert_eq!(r.status, Status::Solved, "{r:?}");
        let end = s.point(pts[3]);
        assert!(end.distance(p(100.0, 80.0, 50.0)) < 1e-8, "{end:?}");
        assert_eq!(s.dof(), 0);
    }

    #[test]
    fn an_arc_stays_round_and_square_to_its_normal() {
        let mut s = Space::new();
        let c = s.add_point(p(0.0, 0.0, 0.0));
        let a = s.add_point(p(10.0, 0.0, 0.5));
        let b = s.add_point(p(0.0, 9.0, -0.5));
        let arc = s.add_arc(c, a, b, Vec3::new(0.0, 0.1, 1.0)).unwrap();
        s.add_constraint(Con3::Fixed(c, p(0.0, 0.0, 0.0))).unwrap();
        assert_eq!(s.solve().status, Status::Solved);
        let (_, r, n, sweep) = s.arc(arc).unwrap();
        let (pa, pb) = (s.point(a), s.point(b));
        assert!((pa.distance(p(0.0, 0.0, 0.0)) - r).abs() < 1e-9);
        assert!((pb.distance(p(0.0, 0.0, 0.0)) - r).abs() < 1e-9);
        assert!((pa.x * n.x + pa.y * n.y + pa.z * n.z).abs() < 1e-9);
        assert!(sweep > 0.0 && sweep < std::f64::consts::PI, "{sweep}");
    }

    #[test]
    fn drag_holds_what_is_fixed_and_conflicts_say_which() {
        let mut s = Space::new();
        let (a, b) = (s.add_point(p(0.0, 0.0, 0.0)), s.add_point(p(10.0, 0.0, 0.0)));
        let l = s.add_line(a, b).unwrap();
        s.add_constraint(Con3::Fixed(a, p(0.0, 0.0, 0.0))).unwrap();
        s.add_constraint(Con3::Along(l, Vec3::new(1.0, 0.0, 0.0)))
            .unwrap();
        assert_eq!(s.solve().status, Status::Solved);
        // the free end follows along x, held on its line
        let r = s.drag_all(&[(b, p(30.0, 5.0, 0.0))]).unwrap();
        assert_eq!(r.status, Status::Solved);
        let q = s.point(b);
        assert!((q.x - 30.0).abs() < 1e-3 && q.y.abs() < 1e-8, "{q:?}");
        assert_eq!(s.point(a), p(0.0, 0.0, 0.0));
        let k = s.add_constraint(Con3::Distance(a, b, 5.0)).unwrap();
        let k2 = s.add_constraint(Con3::Length(l, 7.0)).unwrap();
        let r = s.solve();
        assert_eq!(r.status, Status::NotConverged);
        assert!(r.unmet.contains(&k) || r.unmet.contains(&k2), "{r:?}");
    }

    #[test]
    fn a_bend_tangent_to_two_legs_holds_them_in_its_plane() {
        let mut s = Space::new();
        let a = s.add_point(p(0.0, 0.0, 0.0));
        let b = s.add_point(p(88.0, 1.0, 0.0));
        let o = s.add_point(p(90.0, 0.0, 9.0));
        let d = s.add_point(p(99.0, 0.0, 11.0));
        let e = s.add_point(p(101.0, 0.0, 58.0));
        let l1 = s.add_line(a, b).unwrap();
        let bend = s.add_arc(o, b, d, Vec3::new(0.0, -1.0, 0.0)).unwrap();
        let l2 = s.add_line(d, e).unwrap();
        for c in [
            Con3::Fixed(a, p(0.0, 0.0, 0.0)),
            Con3::Along(l1, Vec3::new(1.0, 0.0, 0.0)),
            Con3::Along(l2, Vec3::new(0.0, 0.0, 1.0)),
            Con3::OnPlane(o, p(0.0, 0.0, 0.0), Vec3::new(0.0, 1.0, 0.0)),
            Con3::Tangent(l1, bend),
            Con3::Tangent(l2, bend),
            Con3::Length(l1, 90.0),
            Con3::Length(l2, 50.0),
            Con3::Distance(b, o, 10.0),
        ] {
            s.add_constraint(c).unwrap();
        }
        assert_eq!(s.solve().status, Status::Solved);
        assert_eq!(s.dof(), 0);
        assert!(
            s.point(e).distance(p(100.0, 0.0, 60.0)) < 1e-8,
            "{:?}",
            s.point(e)
        );
    }

    #[test]
    fn angle_perpendicular_and_tangent_hold() {
        let mut s = Space::new();
        let o = s.add_point(p(0.0, 0.0, 0.0));
        let (x, y) = (s.add_point(p(10.0, 0.0, 0.0)), s.add_point(p(3.0, 8.0, 2.0)));
        let (l1, l2) = (s.add_line(o, x).unwrap(), s.add_line(o, y).unwrap());
        s.add_constraint(Con3::Fixed(o, p(0.0, 0.0, 0.0))).unwrap();
        s.add_constraint(Con3::Along(l1, Vec3::new(1.0, 0.0, 0.0)))
            .unwrap();
        s.add_constraint(Con3::Angle(l1, l2, 60f64.to_radians())).unwrap();
        assert_eq!(s.solve().status, Status::Solved);
        let (u, v) = (s.point(x), s.point(y));
        let c = (u.x * v.x + u.y * v.y + u.z * v.z) / (norm(arr(u)) * norm(arr(v)));
        assert!((c - 0.5).abs() < 1e-9, "{c}");
        // a bend: an arc from the first line's end, tangent to it
        let c0 = s.add_point(p(10.0, 5.0, 0.0));
        let e = s.add_point(p(15.0, 5.0, 0.0));
        let arc = s.add_arc(c0, x, e, Vec3::new(0.0, 0.0, 1.0)).unwrap();
        s.add_constraint(Con3::Tangent(l1, arc)).unwrap();
        assert_eq!(s.solve().status, Status::Solved);
        let (cc, _, _, _) = s.arc(arc).unwrap();
        // the centre square off the line's end
        assert!((cc.x - s.point(x).x).abs() < 1e-9, "{cc:?}");
    }
}
