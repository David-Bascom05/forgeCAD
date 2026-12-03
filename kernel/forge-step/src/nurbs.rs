//! A tensor-product rational B-spline surface, as STEP files state them: a `Procedural` surface
//! private to import. The kernel has no surface splines otherwise (research/step/README.md).

use forge_geom::curve::Domain1;
use forge_geom::surface::{Proc, Procedural, SurfDeriv};
use forge_geom::{Domain2, Surface};
use forge_math::{Box2, Box3, Frame, Interval, Point2, Point3, UnitVec3, Vec3};
use std::sync::{Arc, OnceLock};

/// The highest degree taken: as the kernel's curves'. STEP has no limit; none surveyed passes 8.
pub const MAX_DEGREE: usize = forge_geom::spline::MAX_DEGREE;
/// The most control points taken.
pub const MAX_CTRL: usize = 4 << 20;

#[derive(Debug, Clone)]
pub struct Nurbs {
    p: usize,
    q: usize,
    /// Expanded knots.
    u: Vec<f64>,
    v: Vec<f64>,
    /// Homogeneous points by rows of constant u index, `nv` to a row.
    net: Arc<Vec<[f64; 4]>>,
    nu: usize,
    nv: usize,
    closed: (bool, bool),
    seeds: Arc<OnceLock<Seeds>>,
    tree: Arc<OnceLock<Tree>>,
    poles: Arc<OnceLock<(Vec<Point3>, f64)>>,
}

/// A tree of boxes over the surface's knot cells, for the nearest point anywhere on it: a net can
/// have thousands of cells on a part that winds near itself, like a thread.
#[derive(Debug)]
struct Tree {
    /// Node i's box, and its children (0: a leaf, whose cell is `leaf`).
    nodes: Vec<(Box3, u32, u32, (u32, u32))>,
    us: Vec<(f64, f64, usize)>,
    vs: Vec<(f64, f64, usize)>,
    /// Each cell's grid of degree + 2 points each way (`nearest`'s second starts), cell (i, j) at
    /// `i * vs.len() + j`, made the first time it is asked for: they depend on the cell alone.
    grids: Vec<OnceLock<Box<[Point3]>>>,
    /// Each cell's middle, wrapped, and the surface there: Newton's first start in it.
    middles: Vec<OnceLock<(Point2, SurfDeriv)>>,
}

#[derive(Debug)]
struct Seeds {
    /// What a grid of surface points shows: the radius of curvature and lengths per parameter.
    radius: f64,
    scale: (f64, f64),
}

#[allow(clippy::needless_range_loop)]
/// The live basis functions at `t` and their first `want` (0, 1 or 2) derivatives, from Cox and
/// de Boor's recurrence: `out[d][j]` is derivative d of function `span - p + j`. `N` is room for
/// degree `N - 1` at most: sized to the degree, the work is not mostly zeroing arrays made for
/// degree 15. Each number is made by the same operations in the same order at any `N` and `want`.
#[inline(always)]
fn basis<const N: usize>(knots: &[f64], p: usize, span: usize, t: f64, want: usize, out: &mut [[f64; N]; 3]) {
    // a triangle of values for each degree, kept for the derivative formulas
    let mut ndu = [[0.0; N]; N];
    let (mut left, mut right) = ([0.0; N], [0.0; N]);
    ndu[0][0] = 1.0;
    for j in 1..=p {
        left[j] = t - knots[span + 1 - j];
        right[j] = knots[span + j] - t;
        let mut saved = 0.0;
        for r in 0..j {
            ndu[j][r] = right[r + 1] + left[j - r];
            let w = if ndu[j][r] != 0.0 {
                ndu[r][j - 1] / ndu[j][r]
            } else {
                0.0
            };
            ndu[r][j] = saved + right[r + 1] * w;
            saved = left[j - r] * w;
        }
        ndu[j][j] = saved;
    }
    for (o, n) in out[0].iter_mut().zip(ndu.iter()).take(p + 1) {
        *o = n[p];
    }
    if want == 0 {
        return;
    }
    // N'[i, k] = k (N[i, k - 1] / (u[i + k] - u[i]) - N[i + 1, k - 1] / (u[i + k + 1] - u[i + 1]));
    // the second derivative is the same over the degree below's first derivatives. Function j's
    // second quotient is function j + 1's first (the same numbers divided: with i = span - k + j,
    // N[i + 1, k - 1] / (u[i + k + 1] - u[i + 1]) both), so each quotient is worked out once
    // q[j] = vals[j] / (u[span + j + 1] - u[span - k + j + 1]) for j in 0..k: the quotient function
    // j's derivative subtracts, and function j + 1's adds
    #[inline(always)]
    fn quotients<const N: usize>(
        knots: &[f64],
        span: usize,
        k: usize,
        vals: impl Fn(usize) -> f64,
        q: &mut [f64; N],
    ) {
        for j in 0..k {
            let d = knots[span + j + 1] - knots[span - k + j + 1];
            q[j] = if d != 0.0 { vals(j) / d } else { 0.0 };
        }
    }
    // k (q[j - 1] - q[j]), the missing ends 0
    let derivs = |k: usize, q: &[f64; N], out: &mut [f64; N]| {
        for j in 0..=k {
            let a = if j >= 1 { q[j - 1] } else { 0.0 };
            let b = if j < k { q[j] } else { 0.0 };
            out[j] = k as f64 * (a - b);
        }
    };
    let mut q = [0.0; N];
    quotients(knots, span, p, |j| ndu[j][p - 1], &mut q);
    derivs(p, &q, &mut out[1]);
    if want == 1 {
        return;
    }
    // the degree below's first derivatives (none at degree 0: there they are 0)
    let mut below = [0.0; N];
    if p >= 2 {
        quotients(knots, span, p - 1, |j| ndu[j][p - 2], &mut q);
        derivs(p - 1, &q, &mut below);
    }
    quotients(knots, span, p, |j| below[j], &mut q);
    derivs(p, &q, &mut out[2]);
}

/// The span holding `t`: `knots[s] <= t < knots[s + 1]`, the last span taking the domain's end.
fn span_of(knots: &[f64], p: usize, n: usize, t: f64) -> usize {
    if t >= knots[n] {
        let mut s = n - 1;
        while s > p && knots[s] >= knots[s + 1] {
            s -= 1;
        }
        return s;
    }
    if t <= knots[p] {
        let mut s = p;
        while s + 1 < n && knots[s + 1] <= knots[s] {
            s += 1;
        }
        return s;
    }
    let (mut lo, mut hi) = (p, n);
    while hi - lo > 1 {
        let m = (lo + hi) / 2;
        if t < knots[m] {
            hi = m;
        } else {
            lo = m;
        }
    }
    lo
}

impl Nurbs {
    /// None when the data does not make a surface: knots out of order or too few, weights not
    /// positive, a number not finite, or over the limits.
    pub fn new(
        (p, q): (usize, usize),
        (u, v): (Vec<f64>, Vec<f64>),
        (nu, nv): (usize, usize),
        pts: &[Point3],
        weights: Option<&[f64]>,
    ) -> Option<Nurbs> {
        if p == 0 || q == 0 || p > MAX_DEGREE || q > MAX_DEGREE {
            return None;
        }
        if nu <= p || nv <= q || nu.checked_mul(nv)? > MAX_CTRL || pts.len() != nu * nv {
            return None;
        }
        if u.len() != nu + p + 1 || v.len() != nv + q + 1 {
            return None;
        }
        let good = |k: &[f64], d: usize, n: usize| {
            k.iter().all(|x| x.is_finite()) && k.windows(2).all(|w| w[1] >= w[0]) && k[n] > k[d]
        };
        if !good(&u, p, nu) || !good(&v, q, nv) {
            return None;
        }
        if weights.is_some_and(|w| w.len() != pts.len() || w.iter().any(|&x| !(x > 0.0 && x.is_finite()))) {
            return None;
        }
        let mut net = Vec::with_capacity(pts.len());
        for (i, c) in pts.iter().enumerate() {
            if !(c.x.is_finite() && c.y.is_finite() && c.z.is_finite()) {
                return None;
            }
            let w = weights.map_or(1.0, |w| w[i]);
            net.push([c.x * w, c.y * w, c.z * w, w]);
        }
        let mut n = Nurbs {
            p,
            q,
            u,
            v,
            net: Arc::new(net),
            nu,
            nv,
            closed: (false, false),
            seeds: Arc::new(OnceLock::new()),
            tree: Arc::new(OnceLock::new()),
            poles: Arc::new(OnceLock::new()),
        };
        n.closed = n.find_closed();
        Some(n)
    }

    pub fn surface(self) -> Surface {
        Surface::Procedural(Proc(Arc::new(self)))
    }

    /// Whether p is at a side of the net that is all one point (a revolved face reaching its axis),
    /// as near as a file's edges come: its parameter there means nothing, and rounding's normal
    /// is noise. Edges a little off the axis would otherwise take any angle from there.
    fn on_pole(&self, p: Point3) -> bool {
        let (poles, r) = self.poles.get_or_init(|| {
            forge_geom::budget::uncounted(|| {
                let at = |i: usize, j: usize| {
                    let c = self.net[i * self.nv + j];
                    Point3::new(c[0] / c[3], c[1] / c[3], c[2] / c[3])
                };
                let tol = forge_math::tol::LINEAR;
                let one = |pts: Vec<Point3>| pts.iter().all(|q| q.distance(pts[0]) <= tol).then(|| pts[0]);
                let sides = [
                    one((0..self.nu).map(|i| at(i, 0)).collect()),
                    one((0..self.nu).map(|i| at(i, self.nv - 1)).collect()),
                    one((0..self.nv).map(|j| at(0, j)).collect()),
                    one((0..self.nv).map(|j| at(self.nu - 1, j)).collect()),
                ];
                let size = Box3::from_points(
                    (0..self.nu)
                        .flat_map(|i| (0..self.nv).map(move |j| (i, j)))
                        .map(|(i, j)| at(i, j)),
                )
                .diagonal();
                (sides.into_iter().flatten().collect(), (1e-5 * size).max(tol))
            })
        });
        poles.iter().any(|q| q.distance(p) <= *r)
    }

    /// Whether the surface's ends in a parameter are one curve, taken as periodic there. Checked
    /// on the surface, not the flags in the file: those are often wrong.
    fn find_closed(&self) -> (bool, bool) {
        let d = self.dom();
        let tol = forge_math::tol::LINEAR;
        let same = |a: Point2, b: Point2| self.point_at(a).distance(self.point_at(b)) <= tol;
        let at = |k: usize| k as f64 / 8.0;
        let cu = (0..=8).all(|k| {
            let v = d.1.lo + d.1.width() * at(k);
            same(Point2::new(d.0.lo, v), Point2::new(d.0.hi, v))
        });
        let cv = (0..=8).all(|k| {
            let u = d.0.lo + d.0.width() * at(k);
            same(Point2::new(u, d.1.lo), Point2::new(u, d.1.hi))
        });
        (cu, cv)
    }

    fn dom(&self) -> (Interval, Interval) {
        (
            Interval::new(self.u[self.p], self.u[self.nu]),
            Interval::new(self.v[self.q], self.v[self.nv]),
        )
    }

    fn wrap(&self, uv: Point2) -> Point2 {
        let (du, dv) = self.dom();
        let w = |x: f64, d: Interval, c: bool| {
            if c && !(d.lo..=d.hi).contains(&x) && x.is_finite() {
                let k = ((x - d.lo) / d.width()).floor();
                x - k * d.width()
            } else {
                x.clamp(d.lo, d.hi)
            }
        };
        Point2::new(w(uv.x, du, self.closed.0), w(uv.y, dv, self.closed.1))
    }

    /// `eval_all(uv).p`, bit for bit and spending the same, without the derivatives: the same
    /// basis values summed in the same order.
    fn point_at(&self, uv: Point2) -> Point3 {
        self.eval(uv, 0).p
    }

    fn eval_all(&self, uv: Point2) -> SurfDeriv {
        self.eval(uv, 2)
    }

    /// The point and its first `want` (0, 1 or 2) derivatives, those not wanted left zero; each
    /// wanted one is the same bits whatever `want` is. One evaluation spent, at any `want`. The
    /// degrees up to 3 each way, and `want`, are made constants (the loops then unrolled): the
    /// same operations in the same order as the general path.
    #[inline]
    fn eval(&self, uv: Point2, want: usize) -> SurfDeriv {
        macro_rules! by_want {
            ($p:literal, $q:literal) => {
                match want {
                    0 => self.eval_n::<4>(uv, $p, $q, 0),
                    1 => self.eval_n::<4>(uv, $p, $q, 1),
                    _ => self.eval_n::<4>(uv, $p, $q, 2),
                }
            };
        }
        match (self.p, self.q) {
            (1, 1) => by_want!(1, 1),
            (1, 2) => by_want!(1, 2),
            (1, 3) => by_want!(1, 3),
            (2, 1) => by_want!(2, 1),
            (2, 2) => by_want!(2, 2),
            (2, 3) => by_want!(2, 3),
            (3, 1) => by_want!(3, 1),
            (3, 2) => by_want!(3, 2),
            (3, 3) => by_want!(3, 3),
            (p, q) => match p.max(q) {
                4 => self.eval_n::<5>(uv, p, q, want),
                5 => self.eval_n::<6>(uv, p, q, want),
                _ => self.eval_n::<{ MAX_DEGREE + 1 }>(uv, p, q, want),
            },
        }
    }

    #[inline(always)]
    fn eval_n<const N: usize>(&self, uv: Point2, p: usize, q: usize, want: usize) -> SurfDeriv {
        forge_geom::budget::spend();
        let uv = self.wrap(uv);
        let (su, sv) = (
            span_of(&self.u, p, self.nu, uv.x),
            span_of(&self.v, q, self.nv, uv.y),
        );
        let (mut bu, mut bv) = ([[0.0; N]; 3], [[0.0; N]; 3]);
        basis::<N>(&self.u, p, su, uv.x, want, &mut bu);
        basis::<N>(&self.v, q, sv, uv.y, want, &mut bv);
        // homogeneous value and derivatives, A with weight w: each sum over the net in the
        // same order, i then j
        let mut s = [[[0.0_f64; 4]; 3]; 3];
        for i in 0..=p {
            let row = (su - p + i) * self.nv;
            for j in 0..=q {
                let c = self.net[row + sv - q + j];
                for (du, b) in bu.iter().enumerate().take(want + 1) {
                    for (dv, a) in bv.iter().enumerate().take(want + 1 - du) {
                        let k = b[i] * a[j];
                        for x in 0..4 {
                            s[du][dv][x] += k * c[x];
                        }
                    }
                }
            }
        }
        let v3 = |a: [f64; 4]| Vec3::new(a[0], a[1], a[2]);
        let w = s[0][0][3];
        let c = v3(s[0][0]) / w;
        let mut d = SurfDeriv {
            p: Point3::ORIGIN + c,
            du: Vec3::ZERO,
            dv: Vec3::ZERO,
            duu: Vec3::ZERO,
            duv: Vec3::ZERO,
            dvv: Vec3::ZERO,
        };
        if want == 0 {
            return d;
        }
        let (wu, wv) = (s[1][0][3], s[0][1][3]);
        d.du = (v3(s[1][0]) - c * wu) / w;
        d.dv = (v3(s[0][1]) - c * wv) / w;
        if want == 1 {
            return d;
        }
        let (du, dv) = (d.du, d.dv);
        d.duu = (v3(s[2][0]) - du * (2.0 * wu) - c * s[2][0][3]) / w;
        d.duv = (v3(s[1][1]) - du * wv - dv * wu - c * s[1][1][3]) / w;
        d.dvv = (v3(s[0][2]) - dv * (2.0 * wv) - c * s[0][2][3]) / w;
        d
    }

    fn seeds(&self) -> &Seeds {
        self.seeds.get_or_init(|| {
            forge_geom::budget::uncounted(|| {
                let (du, dv) = self.dom();
                // about two points a control point's span, within reason
                let grid = |n: usize, p: usize| (2 * (n - p) + 1).clamp(9, 65);
                let (a, b) = (grid(self.nu, self.p), grid(self.nv, self.q));
                let (mut radius, mut lu, mut lv) = (f64::INFINITY, 0.0_f64, 0.0_f64);
                for i in 0..a {
                    let u = du.lo + du.width() * i as f64 / (a - 1) as f64;
                    for j in 0..b {
                        let v = dv.lo + dv.width() * j as f64 / (b - 1) as f64;
                        let uv = Point2::new(u, v);
                        let d = self.eval_all(uv);
                        let (n, area) = {
                            let c = d.du.cross(d.dv);
                            let l = c.length();
                            (if l > 0.0 { c / l } else { Vec3::ZERO }, l)
                        };
                        lu = lu.max(d.du.length());
                        lv = lv.max(d.dv.length());
                        if area > 0.0 {
                            // normal curvature along each parameter line
                            let (e, g) = (d.du.dot(d.du), d.dv.dot(d.dv));
                            let k =
                                (n.dot(d.duu).abs() / e.max(1e-300)).max(n.dot(d.dvv).abs() / g.max(1e-300));
                            if k > 0.0 {
                                radius = radius.min(1.0 / k);
                            }
                        }
                    }
                }
                Seeds {
                    radius: radius.max(forge_math::tol::LINEAR),
                    scale: (lu.max(forge_math::tol::LINEAR), lv.max(forge_math::tol::LINEAR)),
                }
            })
        })
    }

    /// Newton on the distance from `start`, kept in the domain.
    fn newton(&self, p: Point3, start: Point2) -> (Point2, f64) {
        let uv = self.wrap(start);
        self.newton_at(p, uv, self.eval_all(uv))
    }

    /// `newton` from the wrapped start `uv`, `d` its evaluation.
    fn newton_at(&self, p: Point3, uv: Point2, d: SurfDeriv) -> (Point2, f64) {
        let (mut uv, mut d) = (uv, d);
        let mut best = (uv, d.p.distance_sq(p));
        for _ in 0..12 {
            let r = d.p - p;
            let (f, g) = (r.dot(d.du), r.dot(d.dv));
            let (a, b, c) = (
                d.du.dot(d.du) + r.dot(d.duu),
                d.du.dot(d.dv) + r.dot(d.duv),
                d.dv.dot(d.dv) + r.dot(d.dvv),
            );
            let det = a * c - b * b;
            let (mut x, mut y) = if det > 1e-14 * (a * c).abs() && a > 0.0 {
                ((c * f - b * g) / det, (a * g - b * f) / det)
            } else {
                // Gauss-Newton's diagonal where the Hessian is not positive
                let (e, h) = (d.du.dot(d.du).max(1e-300), d.dv.dot(d.dv).max(1e-300));
                (f / e, g / h)
            };
            // never step past a third of the domain
            let (du, dv) = self.dom();
            x = x.clamp(-du.width() / 3.0, du.width() / 3.0);
            y = y.clamp(-dv.width() / 3.0, dv.width() / 3.0);
            let next = self.wrap(Point2::new(uv.x - x, uv.y - y));
            let moved = (next.x - uv.x).abs() / du.width() + (next.y - uv.y).abs() / dv.width();
            uv = next;
            // the last step's point is all that is used of it
            let last = moved < 1e-13;
            d = self.eval(uv, if last { 0 } else { 2 });
            let q = d.p.distance_sq(p);
            if q < best.1 {
                best = (uv, q);
            }
            if last {
                break;
            }
        }
        best
    }

    fn tree(&self) -> &Tree {
        self.tree.get_or_init(|| {
            forge_geom::budget::uncounted(|| {
                // the non-empty knot spans of a direction: (lo, hi, span index)
                let spans = |k: &[f64], d: usize, n: usize| -> Vec<(f64, f64, usize)> {
                    (d..n)
                        .filter(|&i| k[i + 1] > k[i])
                        .map(|i| (k[i], k[i + 1], i))
                        .collect()
                };
                let (us, vs) = (spans(&self.u, self.p, self.nu), spans(&self.v, self.q, self.nv));
                let mut nodes = Vec::with_capacity(2 * us.len() * vs.len());
                self.build(&us, &vs, (0, us.len()), (0, vs.len()), &mut nodes);
                let cells = us.len() * vs.len();
                let grids = (0..cells).map(|_| OnceLock::new()).collect();
                let middles = (0..cells).map(|_| OnceLock::new()).collect();
                Tree {
                    nodes,
                    us,
                    vs,
                    grids,
                    middles,
                }
            })
        })
    }

    /// The node over cells [a, b) x [c, d): its children first, so its box is their hull.
    fn build(
        &self,
        us: &[(f64, f64, usize)],
        vs: &[(f64, f64, usize)],
        (a, b): (usize, usize),
        (c, d): (usize, usize),
        out: &mut Vec<(Box3, u32, u32, (u32, u32))>,
    ) -> u32 {
        let (l, r, leaf, bx);
        if b - a == 1 && d - c == 1 {
            let (si, sj) = (us[a].2, vs[c].2);
            let (mut lo, mut hi) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
            for i in si - self.p..=si {
                for j in sj - self.q..=sj {
                    let q = self.net[i * self.nv + j];
                    for x in 0..3 {
                        let v = q[x] / q[3];
                        lo[x] = lo[x].min(v);
                        hi[x] = hi[x].max(v);
                    }
                }
            }
            bx = Box3 {
                x: Interval::new(lo[0], hi[0]),
                y: Interval::new(lo[1], hi[1]),
                z: Interval::new(lo[2], hi[2]),
            };
            (l, r, leaf) = (0, 0, (a as u32, c as u32));
        } else {
            let (x, y) = if b - a >= d - c {
                let m = a + (b - a) / 2;
                (
                    self.build(us, vs, (a, m), (c, d), out),
                    self.build(us, vs, (m, b), (c, d), out),
                )
            } else {
                let m = c + (d - c) / 2;
                (
                    self.build(us, vs, (a, b), (c, m), out),
                    self.build(us, vs, (a, b), (m, d), out),
                )
            };
            bx = out[x as usize].0.hull(&out[y as usize].0);
            (l, r, leaf) = (x, y, (0, 0));
        }
        out.push((bx, l, r, leaf));
        out.len() as u32 - 1
    }

    /// The nearest point of the whole surface: cells in order of their boxes' distance, Newton
    /// from each middle, until no box left can beat what was found.
    fn nearest(&self, p: Point3) -> (Point2, f64) {
        self.nearest_until(p, None)
    }

    /// `nearest`, but done as soon as its distance is known to be at most `stop`: the best so far
    /// only shrinks, so `nearest(p).1.sqrt() <= stop` is then already true. Otherwise its answer.
    fn nearest_until(&self, p: Point3, stop: Option<f64>) -> (Point2, f64) {
        let t = self.tree();
        let gap = |b: &Box3| {
            let d = |i: Interval, x: f64| (i.lo - x).max(x - i.hi).max(0.0);
            let (a, c, e) = (d(b.x, p.x), d(b.y, p.y), d(b.z, p.z));
            a * a + c * c + e * e
        };
        let mut best = (Point2::new(t.us[0].0, t.vs[0].0), f64::INFINITY);
        let mut stack: Vec<(f64, u32)> = Vec::with_capacity(32);
        stack.push((0.0, t.nodes.len() as u32 - 1));
        // Newton's cost bounds the search on a net all at one place
        let mut tries = 0;
        while let Some((g, n)) = stack.pop() {
            if g >= best.1 || tries >= 64 {
                continue;
            }
            if best.1 <= 1e-20 {
                break;
            }
            let (b, l, r, leaf) = &t.nodes[n as usize];
            let _ = b;
            if *l == 0 && *r == 0 {
                // Newton from the span's middle. Where that ends further than the span's box
                // (a bound below on the distance to it) by more than LINEAR, also from the nearest
                // of a grid of degree + 2 points each way: a polynomial piece of degree p turns at
                // most p - 1 times along a line, so its nearest basin holds one of them (from the
                // middle alone, a point opposite a closed span's middle sat on the far side, the
                // distance stationary there). The grid's answer is kept only if nearer by more
                // than LINEAR: a tie, as at a closed span's two ends, keeps the middle's.
                let (i, j) = (leaf.0 as usize, leaf.1 as usize);
                let ((u0, u1), (v0, v1)) = ((t.us[i].0, t.us[i].1), (t.vs[j].0, t.vs[j].1));
                // the start a cell's alone, made once (each later use spending its evaluation)
                let mut made = false;
                let (uv, d) = *t.middles[i * t.vs.len() + j].get_or_init(|| {
                    made = true;
                    let uv = self.wrap(Point2::new(0.5 * (u0 + u1), 0.5 * (v0 + v1)));
                    (uv, self.eval_all(uv))
                });
                if !made {
                    forge_geom::budget::spend();
                }
                let mut found = self.newton_at(p, uv, d);
                let lin = forge_math::tol::LINEAR;
                if found.1.sqrt() > g.sqrt() + lin {
                    let (nu, nv) = (self.p + 1, self.q + 1);
                    let at = |a: usize, c: usize| {
                        Point2::new(
                            u0 + (u1 - u0) * (a as f64 / nu as f64),
                            v0 + (v1 - v0) * (c as f64 / nv as f64),
                        )
                    };
                    // made once a cell; each later use spends what making it spent, so a budget
                    // runs out where it did
                    let mut made = false;
                    let grid = t.grids[i * t.vs.len() + j].get_or_init(|| {
                        made = true;
                        (0..=nu)
                            .flat_map(|a| (0..=nv).map(move |c| (a, c)))
                            .map(|(a, c)| self.point_at(at(a, c)))
                            .collect()
                    });
                    if !made {
                        forge_geom::budget::spend_many(grid.len() as u64);
                    }
                    let mut start = (found.0, found.1);
                    for a in 0..=nu {
                        for c in 0..=nv {
                            let d = grid[a * (nv + 1) + c].distance_sq(p);
                            if d < start.1 {
                                start = (at(a, c), d);
                            }
                        }
                    }
                    if start.1.sqrt() + lin < found.1.sqrt() {
                        let again = self.newton(p, start.0);
                        if again.1.sqrt() + lin < found.1.sqrt() {
                            found = again;
                        }
                    }
                }
                tries += 1;
                if found.1 < best.1 {
                    best = found;
                    if stop.is_some_and(|r| best.1.sqrt() <= r) {
                        break;
                    }
                }
            } else {
                let (gl, gr) = (gap(&t.nodes[*l as usize].0), gap(&t.nodes[*r as usize].0));
                // the nearer box on top
                if gl <= gr {
                    stack.push((gr, *r));
                    stack.push((gl, *l));
                } else {
                    stack.push((gl, *l));
                    stack.push((gr, *r));
                }
            }
        }
        best
    }
}

/// A knot vector's values strictly inside `r`, each once.
fn distinct_inside(knots: &[f64], r: Interval) -> Vec<f64> {
    let mut out: Vec<f64> = knots.iter().copied().filter(|&k| k > r.lo && k < r.hi).collect();
    out.dedup();
    out
}

impl Procedural for Nurbs {
    fn kind(&self) -> &'static str {
        "nurbs"
    }
    fn v_kinks(&self, v: Interval) -> Vec<f64> {
        distinct_inside(&self.v[self.q + 1..self.nv], v)
    }
    fn deriv(&self, uv: Point2) -> SurfDeriv {
        self.eval_all(uv)
    }
    fn deriv1(&self, uv: Point2) -> SurfDeriv {
        self.eval(uv, 1)
    }
    fn point(&self, uv: Point2) -> Point3 {
        self.eval(uv, 0).p
    }
    fn normal(&self, uv: Point2) -> Option<UnitVec3> {
        // (asked of every point a loop is drawn through, `Surface::singular`: no second derivatives)
        let d = self.eval(uv, 1);
        if self.on_pole(d.p) {
            return None;
        }
        d.du.cross(d.dv).normalize()
    }
    fn domain(&self) -> Domain2 {
        let (du, dv) = self.dom();
        let d = |i: Interval, c: bool| Domain1 {
            lo: i.lo,
            hi: i.hi,
            period: c.then(|| i.width()),
        };
        Domain2 {
            u: d(du, self.closed.0),
            v: d(dv, self.closed.1),
        }
    }
    fn project(&self, p: Point3) -> Point2 {
        self.nearest(p).0
    }
    fn project_near(&self, p: Point3, near: Point2) -> Point2 {
        let (uv, d) = self.newton(p, near);
        // a poor walk from there: the search over the whole surface (a point a file left beside
        // the surface, by up to its own tolerance, is a fair walk)
        if d > 1e-4 {
            let (w, e) = self.nearest(p);
            if e < d {
                return w;
            }
        }
        uv
    }
    fn value_near(&self, p: Point3, uv: Option<Point2>) -> Option<(f64, Vec3, Point2)> {
        let (at, d2) = match uv.map(|near| self.newton(p, near)) {
            // a poor walk from there: the search over the whole surface
            Some((at, d2)) if d2 <= 1e-8 => (at, d2),
            _ => self.nearest(p),
        };
        let q = self.eval(at, 1);
        let n = q.du.cross(q.dv);
        let side = n.dot(p - q.p);
        let d = d2.sqrt();
        let g = n.normalize().map_or(Vec3::ZERO, Vec3::from);
        Some((if side < 0.0 { -d } else { d }, g, at))
    }
    /// The hull of the control points live over the box, which holds the surface where the
    /// weights are positive (as `new` makes sure).
    fn bbox(&self, uv: Box2) -> Box3 {
        let span = |k: &[f64], d: usize, n: usize, t: Interval, closed: bool| -> (usize, usize) {
            let (dl, dh) = (k[d], k[n]);
            if closed && (t.lo < dl || t.hi > dh) {
                return (0, n - 1);
            }
            (span_of(k, d, n, t.lo.max(dl)) - d, span_of(k, d, n, t.hi.min(dh)))
        };
        let (a0, a1) = span(&self.u, self.p, self.nu, uv.u, self.closed.0);
        let (b0, b1) = span(&self.v, self.q, self.nv, uv.v, self.closed.1);
        let (mut lo, mut hi) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
        for i in a0..=a1.min(self.nu - 1) {
            for j in b0..=b1.min(self.nv - 1) {
                // straight in v with one weight along it (an extrusion, its net a long way past
                // any part): the points where the box's v ends fall, not the net's far ends
                let c = self.net[i * self.nv + j];
                let mut one = |c: [f64; 4]| {
                    for x in 0..3 {
                        let v = c[x] / c[3];
                        lo[x] = lo[x].min(v);
                        hi[x] = hi[x].max(v);
                    }
                };
                if (self.q, self.nv) == (1, 2) && self.net[i * 2][3] == self.net[i * 2 + 1][3] {
                    let (a, b) = (self.net[i * 2], self.net[i * 2 + 1]);
                    let (v0, v1) = (self.v[1], self.v[2]);
                    let at = |t: f64| {
                        let s = (t.clamp(v0, v1) - v0) / (v1 - v0);
                        [0, 1, 2, 3].map(|k| a[k] + (b[k] - a[k]) * s)
                    };
                    one(at(uv.v.lo));
                    one(at(uv.v.hi));
                } else {
                    one(c);
                }
            }
        }
        Box3 {
            x: Interval::new(lo[0], hi[0]),
            y: Interval::new(lo[1], hi[1]),
            z: Interval::new(lo[2], hi[2]),
        }
    }
    fn implicit(&self, p: Point3) -> f64 {
        let (uv, d2) = self.nearest(p);
        let q = self.eval(uv, 1);
        let n = q.du.cross(q.dv);
        let side = n.dot(p - q.p);
        let d = d2.sqrt();
        if side < 0.0 { -d } else { d }
    }
    fn gradient(&self, p: Point3) -> Vec3 {
        let (uv, _) = self.nearest(p);
        let q = self.eval(uv, 1);
        let n = q.du.cross(q.dv);
        n.normalize().map_or(Vec3::ZERO, Vec3::from)
    }
    /// `(implicit(p), gradient(p))` from one search: both take the same nearest point, so the
    /// second's search is the first's again. What it would have spent is spent all the same, so
    /// a budget runs out where it did.
    fn implicit_gradient(&self, p: Point3) -> (f64, Vec3) {
        let (before, was) = (forge_geom::budget::left(), forge_geom::budget::spent());
        let (uv, d2) = self.nearest(p);
        let q = self.eval_all(uv);
        // (a read's limit as it was; an op's count from its own, which no limit saturates and no
        // fill counts in)
        let (l, s) = (
            before - forge_geom::budget::left(),
            forge_geom::budget::spent().wrapping_sub(was),
        );
        forge_geom::budget::spend_many(l);
        forge_geom::budget::charge(s.wrapping_sub(l));
        let n = q.du.cross(q.dv);
        let side = n.dot(p - q.p);
        let d = d2.sqrt();
        (
            if side < 0.0 { -d } else { d },
            n.normalize().map_or(Vec3::ZERO, Vec3::from),
        )
    }
    /// `implicit(p).abs() <= r`, the search stopped once a point that near is found, and no side
    /// asked. Under a budget, `implicit`'s whole cost, as before.
    fn within(&self, p: Point3, r: f64) -> bool {
        if forge_geom::budget::limited() {
            return self.implicit(p).abs() <= r;
        }
        self.nearest_until(p, Some(r)).1.sqrt() <= r
    }
    fn transformed(&self, f: &Frame) -> Proc {
        let net = self
            .net
            .iter()
            .map(|c| {
                let q = f.point_to_world(Point3::new(c[0] / c[3], c[1] / c[3], c[2] / c[3]));
                [q.x * c[3], q.y * c[3], q.z * c[3], c[3]]
            })
            .collect();
        let mut n = self.clone();
        n.net = Arc::new(net);
        n.poles = Arc::new(OnceLock::new());
        n.seeds = Arc::new(OnceLock::new());
        n.tree = Arc::new(OnceLock::new());
        Proc(Arc::new(n))
    }
    fn uv_scale(&self) -> (f64, f64) {
        self.seeds().scale
    }
    fn mesh_radius(&self) -> f64 {
        self.seeds().radius
    }
    fn exact_d1(&self) -> bool {
        true
    }
    fn u_kinks(&self, u: Interval) -> Vec<f64> {
        distinct_inside(&self.u[self.p + 1..self.nu], u)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use forge_geom::SurfaceGeom;

    /// A side of the net all at one point: no normal there or near it, whatever rounding says.
    #[test]
    fn a_pole_has_no_normal_near_it() {
        let mut pts = Vec::new();
        for i in 0..4 {
            let (s, c) = forge_math::dmath::sin_cos(i as f64);
            pts.push(Point3::new(1e-17 * c, 1e-17 * s, 1.0));
            pts.push(Point3::new(c, s, 0.0));
        }
        let n = Nurbs::new(
            (1, 1),
            (vec![0., 0., 1., 2., 3., 3.], vec![0., 0., 1., 1.]),
            (4, 2),
            &pts,
            None,
        )
        .unwrap();
        assert!(Procedural::normal(&n, Point2::new(1.5, 0.0)).is_none());
        assert!(Procedural::normal(&n, Point2::new(1.5, 1e-7)).is_none());
        assert!(Procedural::normal(&n, Point2::new(1.5, 0.5)).is_some());
    }

    /// A band closed round in one span (a Bézier loop, its ends one control point): the point at
    /// the span's ends, opposite its middle, projects to itself (from the middle alone, Newton
    /// sat on the far side, the distance stationary there by symmetry).
    #[test]
    fn a_closed_spans_seam_projects_to_itself() {
        let mut pts = Vec::new();
        for (r, z) in [(2.0, 0.5), (1.5, 0.0)] {
            for j in 0..7 {
                let (sn, c) = forge_math::dmath::sin_cos(forge_math::dmath::TAU * (j % 6) as f64 / 6.0);
                pts.push(Point3::new(r * c, r * sn, z));
            }
        }
        let n = Nurbs::new(
            (1, 6),
            (
                vec![0., 0., 1., 1.],
                vec![0., 0., 0., 0., 0., 0., 0., 1., 1., 1., 1., 1., 1., 1.],
            ),
            (2, 7),
            &pts,
            None,
        )
        .unwrap();
        for uv in [(0.0, 0.0), (1.0, 0.0), (0.5, 1.0), (0.3, 0.02)] {
            let p = Procedural::point(&n, Point2::new(uv.0, uv.1));
            let q = Procedural::point(&n, Procedural::project(&n, p));
            assert!(q.distance(p) < 1e-9, "{uv:?}: {p:?} projects to {q:?}");
        }
    }

    /// An extrusion's net reaches far past any part: a box over a little of it is that little.
    #[test]
    fn an_extrusions_box_is_of_the_part_not_its_net() {
        let reach = 1e6;
        let mut pts = Vec::new();
        for x in [0.0, 1.0, 2.0] {
            pts.push(Point3::new(x, x * x, -reach));
            pts.push(Point3::new(x, x * x, reach));
        }
        let n = Nurbs::new(
            (2, 1),
            (vec![0., 0., 0., 1., 1., 1.], vec![-reach, -reach, reach, reach]),
            (3, 2),
            &pts,
            None,
        )
        .unwrap();
        let b = Procedural::bbox(&n, Box2::new(Interval::new(0.0, 1.0), Interval::new(0.25, 0.5)));
        assert!(
            (b.z.lo - 0.25).abs() < 1e-9 && (b.z.hi - 0.5).abs() < 1e-9,
            "{b:?}"
        );
        assert!(b.x.lo == 0.0 && b.x.hi == 2.0 && b.y.hi == 4.0, "{b:?}");
    }

    /// A bicubic patch with knots inside and a weight off one, and a sphere octant's rational net.
    fn patch() -> Nurbs {
        let mut pts = Vec::new();
        let mut w = Vec::new();
        for i in 0..5 {
            for j in 0..4 {
                let (x, y) = (i as f64 * 2.0, j as f64 * 3.0);
                pts.push(Point3::new(x, y, ((i * j) % 3) as f64 + 0.3 * x));
                w.push(if i == 2 && j == 1 { 2.5 } else { 1.0 });
            }
        }
        Nurbs::new(
            (3, 2),
            (
                vec![0., 0., 0., 0., 0.4, 1., 1., 1., 1.],
                vec![0., 0., 0., 0.5, 2., 2., 2.],
            ),
            (5, 4),
            &pts,
            Some(&w),
        )
        .unwrap()
    }

    /// A wavy rational patch of degrees (p, q), its knots clamped and uneven.
    fn wavy(p: usize, q: usize) -> Nurbs {
        let (nu, nv) = (p + 3, q + 2);
        let knots = |d: usize, n: usize, len: f64| {
            let mut k = vec![0.0; d + 1];
            for i in 1..n - d {
                k.push(len * (i as f64 + 0.3 * (i % 2) as f64) / (n - d) as f64);
            }
            k.extend(vec![len; d + 1]);
            k
        };
        let (mut pts, mut w) = (Vec::new(), Vec::new());
        for i in 0..nu {
            for j in 0..nv {
                let (x, y) = (i as f64 * 1.7, j as f64 * 2.3);
                pts.push(Point3::new(x, y, ((i * 7 + j * 3) % 5) as f64 * 0.6 - 0.2 * y));
                w.push(1.0 + 0.4 * ((i + 2 * j) % 3) as f64);
            }
        }
        Nurbs::new(
            (p, q),
            (knots(p, nu, 1.0), knots(q, nv, 2.0)),
            (nu, nv),
            &pts,
            Some(&w),
        )
        .unwrap()
    }

    fn same(a: SurfDeriv, b: SurfDeriv) -> bool {
        let v = |x: Vec3| [x.x, x.y, x.z].map(f64::to_bits);
        let p = |x: Point3| [x.x, x.y, x.z].map(f64::to_bits);
        p(a.p) == p(b.p)
            && [a.du, a.dv, a.duu, a.duv, a.dvv]
                .iter()
                .zip([b.du, b.dv, b.duu, b.duv, b.dvv].iter())
                .all(|(x, y)| v(*x) == v(*y))
    }

    /// What a call spends of a budget.
    fn spent<T>(f: impl FnOnce() -> T) -> (T, u64) {
        let _b = forge_geom::budget::scoped(u64::MAX >> 1);
        let before = forge_geom::budget::left();
        let t = f();
        (t, before - forge_geom::budget::left())
    }

    /// The scratch sized to the degree, the point alone, one search for the value and the
    /// gradient, `within`'s early stop and the cells' kept starts: each the same bits as the whole
    /// sums, the second search, the whole search and a cold surface, and each spending the same.
    #[test]
    fn the_short_ways_give_the_long_ways_bits() {
        let points = [
            Point3::new(3.1, 2.2, 0.4),
            Point3::new(-1.0, 7.5, 3.0),
            Point3::new(6.0, 0.1, -2.5),
            Point3::new(0.0, 0.0, 0.0),
            Point3::new(4.4, 3.3, 1.9),
        ];
        for (p, q) in [(1, 1), (2, 3), (3, 2), (5, 4), (8, 6)] {
            let n = wavy(p, q);
            let uvs = (0..=12)
                .flat_map(|i| (0..=12).map(move |j| Point2::new(i as f64 / 12.0, 2.0 * j as f64 / 12.0)));
            for uv in uvs.chain([Point2::new(1.7, -0.3), Point2::new(0.41, 0.5)]) {
                let (d, a) = spent(|| n.eval_all(uv));
                let (e, b) = spent(|| n.eval_n::<{ MAX_DEGREE + 1 }>(uv, n.p, n.q, 2));
                assert!(same(d, e), "({p}, {q}) {uv:?}");
                let (x, c) = spent(|| n.point_at(uv));
                assert_eq!(
                    [x.x, x.y, x.z].map(f64::to_bits),
                    [d.p.x, d.p.y, d.p.z].map(f64::to_bits)
                );
                assert_eq!((a, b, c), (1, 1, 1));
            }
            for &x in &points {
                // a cold surface each time: no cell's start or grid kept from before
                let cold = || wavy(p, q);
                let ((f, g), a) = spent(|| cold().implicit_gradient(x));
                let (f0, b) = spent(|| {
                    let c = cold();
                    (c.implicit(x), c.gradient(x))
                });
                assert_eq!(
                    (f.to_bits(), [g.x, g.y, g.z].map(f64::to_bits)),
                    (f0.0.to_bits(), [f0.1.x, f0.1.y, f0.1.z].map(f64::to_bits))
                );
                assert_eq!(a, b, "({p}, {q}) {x:?}");
                // warm: the kept starts and grids, the same answers and spending
                let warm = cold();
                let first = spent(|| warm.nearest(x));
                for _ in 0..2 {
                    let again = spent(|| warm.nearest(x));
                    assert_eq!(
                        (again.0.0, again.0.1.to_bits(), again.1),
                        (first.0.0, first.0.1.to_bits(), first.1)
                    );
                }
                let d = f.abs();
                for r in [0.0, d * 0.5, d, d * 1.0000001, d * 2.0, 1e9, -1.0, f64::NAN] {
                    assert_eq!(
                        warm.within(x, r),
                        warm.implicit(x).abs() <= r,
                        "({p}, {q}) {x:?} {r}"
                    );
                    assert_eq!(cold().within(x, r), d <= r, "({p}, {q}) {x:?} {r}");
                    // under a budget, the whole cost
                    let (w, s) = spent(|| cold().within(x, r));
                    let (_, t) = spent(|| cold().implicit(x));
                    assert_eq!((w, s), (d <= r, t));
                }
            }
        }
    }

    #[test]
    fn derivatives_match_differences() {
        let n = patch();
        for &(u, v) in &[(0.2, 0.3), (0.7, 1.4), (0.41, 0.51), (0.99, 1.9)] {
            let h = 1e-5;
            let d = n.eval_all(Point2::new(u, v));
            let g = |a: f64, b: f64| n.eval_all(Point2::new(a, b));
            let du = (g(u + h, v).p - g(u - h, v).p) / (2.0 * h);
            let dv = (g(u, v + h).p - g(u, v - h).p) / (2.0 * h);
            let duu = (g(u + h, v).du - g(u - h, v).du) / (2.0 * h);
            let duv = (g(u + h, v).dv - g(u - h, v).dv) / (2.0 * h);
            let dvv = (g(u, v + h).dv - g(u, v - h).dv) / (2.0 * h);
            assert!((d.du - du).length() < 1e-6, "{u} {v}");
            assert!((d.dv - dv).length() < 1e-6, "{u} {v}");
            assert!((d.duu - duu).length() < 1e-4, "{u} {v}");
            assert!((d.duv - duv).length() < 1e-4, "{u} {v}");
            assert!((d.dvv - dvv).length() < 1e-4, "{u} {v}");
        }
    }

    #[test]
    fn project_inverts_eval_and_boxes_hold() {
        let n = patch();
        let s = n.clone().surface();
        for &(u, v) in &[(0.2, 0.3), (0.7, 1.4), (0.0, 0.0), (1.0, 2.0)] {
            let q = s.eval(Point2::new(u, v));
            assert!(s.distance(q) < 1e-9);
            let w = Interval::new(u - 0.1, u + 0.1);
            let b = s.bbox(Box2 {
                u: w,
                v: Interval::new(v - 0.1, v + 0.1),
            });
            assert!(
                q.x >= b.x.lo - 1e-12
                    && q.x <= b.x.hi + 1e-12
                    && q.z >= b.z.lo - 1e-12
                    && q.z <= b.z.hi + 1e-12
            );
        }
    }

    #[test]
    fn a_bad_net_is_refused() {
        let pts = vec![Point3::new(0., 0., 0.); 4];
        let knots = (vec![0., 0., 1., 1.], vec![0., 0., 1., 1.]);
        assert!(Nurbs::new((1, 1), knots.clone(), (2, 2), &pts, None).is_some());
        assert!(Nurbs::new((1, 1), knots.clone(), (2, 2), &pts[..3], None).is_none());
        assert!(Nurbs::new((1, 1), knots.clone(), (2, 2), &pts, Some(&[1., 1., 0., 1.])).is_none());
        assert!(Nurbs::new((1, 1), (vec![0., 1., 0., 1.], knots.1), (2, 2), &pts, None).is_none());
    }
}
