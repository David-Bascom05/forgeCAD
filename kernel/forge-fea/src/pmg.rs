//! Preconditioned conjugate gradients for Tet10 elasticity, with a two-level p-multigrid
//! preconditioner: Chebyshev smoothing (3×3 block Jacobi) on the quadratic level and an exact
//! solve of the Galerkin linear (corner-node) problem, about an eighth of the unknowns.
//!
//! The direct factor of the coarse level is far smaller than one of the whole problem, which
//! is what keeps memory low. Every sum runs in a fixed order, so the result is the same on any
//! thread count and on wasm32.
use forge_thermo::sparse::{Blocks, FixedFactor, FixedPlan};

/// Stop when the residual falls this far below the right-hand side.
pub const TOLERANCE: f64 = 1e-11;
const MAX_ITERATIONS: usize = 500;
/// Chebyshev degree and the band of D⁻¹A it damps, as fractions of its largest eigenvalue.
const DEGREE: usize = 4;
const BAND: (f64, f64) = (0.06, 1.1);

type V = [f64; 3];

/// How a solve went, for reports and benchmarks.
#[derive(Clone, Copy, Debug)]
pub struct Stats {
    pub iterations: usize,
    pub relative_residual: f64,
    pub coarse_nodes: usize,
    /// Levels of the algebraic multigrid on the linear level; zero when it was factored.
    pub amg_levels: usize,
}

/// How the linear level is solved: exactly by a sparse factor, or past [`AMG_ABOVE`] corner
/// nodes by one smoothed-aggregation V-cycle ([`crate::amg`]), whose memory grows with the
/// problem rather than with a factor's fill.
enum Coarse {
    Exact(FixedFactor),
    Amg {
        amg: crate::amg::Amg,
        free: Vec<[bool; 3]>,
    },
}

/// Past this many corner nodes the linear level is solved by algebraic multigrid.
pub const AMG_ABOVE: usize = 12_000;

pub(crate) struct Pmg {
    free: Vec<[bool; 3]>,
    dinv: Vec<[f64; 9]>,
    band: (f64, f64),
    /// For each fine node: one or two coarse parents and their weights.
    parents: Vec<[(u32, f64); 2]>,
    coarse_nodes: usize,
    coarse: Coarse,
}

fn masked(b: &[f64; 9], fi: [bool; 3], fj: [bool; 3]) -> [f64; 9] {
    std::array::from_fn(|e| if fi[e / 3] && fj[e % 3] { b[e] } else { 0. })
}

fn invert(m: &[f64; 9]) -> Option<[f64; 9]> {
    let [a, b, c, d, e, f, g, h, i] = *m;
    let (x, y, z) = (e * i - f * h, f * g - d * i, d * h - e * g);
    let det = a * x + b * y + c * z;
    if !(det.is_finite() && det > 0.) {
        return None;
    }
    let r = 1. / det;
    Some([
        x * r,
        (c * h - b * i) * r,
        (b * f - c * e) * r,
        y * r,
        (a * i - c * g) * r,
        (c * d - a * f) * r,
        z * r,
        (b * g - a * h) * r,
        (a * e - b * d) * r,
    ])
}

fn apply(b: &[f64; 9], v: V) -> V {
    [
        b[0] * v[0] + b[1] * v[1] + b[2] * v[2],
        b[3] * v[0] + b[4] * v[1] + b[5] * v[2],
        b[6] * v[0] + b[7] * v[1] + b[8] * v[2],
    ]
}

/// Rows per piece of work. Fixed, so every sum has the same order on any thread count.
const CHUNK: usize = 2048;

fn dot(a: &[V], b: &[V]) -> f64 {
    let pieces = a.len().div_ceil(CHUNK);
    let parts = forge_math::par::map(pieces, |c| {
        let r = c * CHUNK..((c + 1) * CHUNK).min(a.len());
        let mut s = 0.;
        for (x, y) in a[r.clone()].iter().zip(&b[r]) {
            s += x[0] * y[0] + x[1] * y[1] + x[2] * y[2];
        }
        s
    });
    parts.into_iter().fold(0., |s, p| s + p)
}

fn axpy(y: &mut [V], a: f64, x: &[V]) {
    for (y, x) in y.iter_mut().zip(x) {
        for c in 0..3 {
            y[c] += a * x[c];
        }
    }
}

impl Pmg {
    /// Build the levels for `k` on the Tet10 `cells` with the free-DOF bit mask `free`. None
    /// when the mesh is not a conforming Tet10 (a node both corner and midside), or the coarse
    /// level will not factor: the caller then solves directly.
    pub(crate) fn new(
        k: &Blocks,
        cells: &[[usize; 10]],
        points: &[[f64; 3]],
        free: &[u8],
        amg_above: usize,
    ) -> Option<Self> {
        let n = free.len();
        let free: Vec<[bool; 3]> = free
            .iter()
            .map(|&m| std::array::from_fn(|c| m & (1 << c) != 0))
            .collect();
        // corners become the coarse nodes, numbered in order of first appearance
        const NONE: u32 = u32::MAX;
        let mut coarse = vec![NONE; n];
        let mut corners = Vec::new();
        for cell in cells {
            for &a in &cell[..4] {
                if coarse[a] == NONE {
                    coarse[a] = corners.len() as u32;
                    corners.push(a);
                }
            }
        }
        let mut parents = vec![[(NONE, 0.); 2]; n];
        for (&a, c) in corners.iter().zip(0u32..) {
            parents[a] = [(c, 1.), (NONE, 0.)];
        }
        for cell in cells {
            for (e, &(i, j)) in crate::EDGES.iter().enumerate() {
                let m = cell[4 + e];
                if coarse[m] != NONE {
                    return None;
                }
                parents[m] = [(coarse[cell[i]], 0.5), (coarse[cell[j]], 0.5)];
            }
        }
        if parents.iter().any(|p| p[0].0 == NONE) {
            return None;
        }
        // the Galerkin coarse operator, Pᵀ (M K M) P, on the Tet4 pattern of the corners
        let groups: Vec<[usize; 4]> = cells
            .iter()
            .map(|c| [0, 1, 2, 3].map(|i| coarse[c[i]] as usize))
            .collect();
        let refs: Vec<&[usize]> = groups.iter().map(|g| g.as_slice()).collect();
        let mut kc = Blocks::new(corners.len(), &refs);
        for i in 0..n {
            for (slot, j) in k.row(i) {
                let b = masked(&k.val[slot], free[i], free[j]);
                for &(pi, wi) in &parents[i] {
                    if pi == NONE {
                        continue;
                    }
                    for &(pj, wj) in &parents[j] {
                        if pj == NONE {
                            continue;
                        }
                        let w = wi * wj;
                        let at = kc.at(pi as usize, pj as usize);
                        for (t, s) in kc.val[at].iter_mut().zip(b) {
                            *t += w * s;
                        }
                    }
                }
            }
        }
        let coarse_free: Vec<u8> = corners
            .iter()
            .map(|&a| (0..3).filter(|&c| free[a][c]).map(|c| 1 << c).sum())
            .collect();
        let xyz: Vec<[f64; 3]> = corners.iter().map(|&a| points[a]).collect();
        let coarse = if corners.len() > amg_above {
            let cfree: Vec<[bool; 3]> = coarse_free
                .iter()
                .map(|&m| std::array::from_fn(|c| m & (1 << c) != 0))
                .collect();
            let amg = crate::amg::Amg::new(crate::amg::from_blocks(&kc, &cfree), &xyz, &cfree)?;
            Coarse::Amg { amg, free: cfree }
        } else {
            Coarse::Exact(FixedPlan::spatial(&kc, &xyz, &coarse_free)?.factor(&kc)?)
        };
        // block Jacobi: the inverse of each node's masked 3×3 diagonal (identity where fixed)
        let mut dinv = Vec::with_capacity(n);
        for (i, f) in free.iter().enumerate() {
            let mut d = masked(&k.val[k.at(i, i)], *f, *f);
            for c in 0..3 {
                if !f[c] {
                    d[c * 4] = 1.;
                }
            }
            let mut inv = invert(&d)?;
            for e in 0..9 {
                if !(f[e / 3] && f[e % 3]) {
                    inv[e] = 0.;
                }
            }
            dinv.push(inv);
        }
        let mut pmg = Self {
            free,
            dinv,
            band: (0., 0.),
            parents,
            coarse_nodes: corners.len(),
            coarse,
        };
        let lmax = pmg.largest_eigenvalue(k);
        pmg.band = (BAND.0 * lmax, BAND.1 * lmax);
        Some(pmg)
    }

    /// y = M K M x: the free rows and columns of the stiffness, rows in fixed pieces across
    /// threads, each row summed in its own order.
    fn product(&self, k: &Blocks, x: &[V], y: &mut [V]) {
        let n = y.len();
        let parts = forge_math::par::map(n.div_ceil(CHUNK), |c| {
            (c * CHUNK..((c + 1) * CHUNK).min(n))
                .map(|i| {
                    let mut s = [0.; 3];
                    for (slot, j) in k.row(i) {
                        let b = &k.val[slot];
                        let xj = x[j];
                        for r in 0..3 {
                            s[r] += b[r * 3] * xj[0] + b[r * 3 + 1] * xj[1] + b[r * 3 + 2] * xj[2];
                        }
                    }
                    std::array::from_fn(|c| if self.free[i][c] { s[c] } else { 0. })
                })
                .collect::<Vec<V>>()
        });
        for (c, part) in parts.into_iter().enumerate() {
            y[c * CHUNK..c * CHUNK + part.len()].copy_from_slice(&part);
        }
    }

    fn jacobi(&self, r: &[V], out: &mut [V]) {
        for ((o, d), r) in out.iter_mut().zip(&self.dinv).zip(r) {
            *o = apply(d, *r);
        }
    }

    /// The largest eigenvalue of D⁻¹ K by power iteration from a fixed start.
    fn largest_eigenvalue(&self, k: &Blocks) -> f64 {
        let n = self.free.len();
        let mut x: Vec<V> = (0..n)
            .map(|i| {
                std::array::from_fn(|c| {
                    if self.free[i][c] {
                        1. + ((i * 3 + c) % 7) as f64 / 7.
                    } else {
                        0.
                    }
                })
            })
            .collect();
        let norm = dot(&x, &x).sqrt();
        for v in x.iter_mut() {
            *v = v.map(|e| e / norm);
        }
        let (mut ax, mut y) = (vec![[0.; 3]; n], vec![[0.; 3]; n]);
        let mut lambda = 0.;
        for _ in 0..30 {
            self.product(k, &x, &mut ax);
            self.jacobi(&ax, &mut y);
            let norm = dot(&y, &y).sqrt();
            if !(norm.is_finite() && norm > 0.) {
                break;
            }
            lambda = norm;
            for (xi, yi) in x.iter_mut().zip(&y) {
                *xi = yi.map(|v| v / norm);
            }
        }
        lambda
    }

    /// Chebyshev smoothing of K x = b from x over the band, D⁻¹ preconditioned.
    fn smooth(&self, k: &Blocks, b: &[V], x: &mut [V]) {
        let n = b.len();
        let (lo, hi) = self.band;
        let theta = (hi + lo) / 2.;
        let delta = (hi - lo) / 2.;
        let sigma = theta / delta;
        let mut rho = 1. / sigma;
        let mut r = vec![[0.; 3]; n];
        let mut ax = vec![[0.; 3]; n];
        self.product(k, x, &mut ax);
        for ((r, b), a) in r.iter_mut().zip(b).zip(&ax) {
            *r = std::array::from_fn(|c| b[c] - a[c]);
        }
        let mut d = vec![[0.; 3]; n];
        self.jacobi(&r, &mut d);
        for v in d.iter_mut() {
            *v = v.map(|e| e / theta);
        }
        let mut z = vec![[0.; 3]; n];
        for step in 0..DEGREE {
            axpy(x, 1., &d);
            if step + 1 == DEGREE {
                break;
            }
            self.product(k, &d, &mut ax);
            axpy(&mut r, -1., &ax);
            let next = 1. / (2. * sigma - rho);
            self.jacobi(&r, &mut z);
            for (d, z) in d.iter_mut().zip(&z) {
                for c in 0..3 {
                    d[c] = next * rho * d[c] + 2. * next / delta * z[c];
                }
            }
            rho = next;
        }
    }

    /// One V-cycle: smooth, correct on the linear level exactly, smooth again.
    fn precondition(&self, k: &Blocks, r: &[V], z: &mut [V]) {
        let n = r.len();
        z.iter_mut().for_each(|v| *v = [0.; 3]);
        self.smooth(k, r, z);
        let mut res = vec![[0.; 3]; n];
        self.product(k, z, &mut res);
        for (q, r) in res.iter_mut().zip(r) {
            *q = std::array::from_fn(|c| r[c] - q[c]);
        }
        let mut rc = vec![[0.; 3]; self.coarse_nodes];
        for (p, q) in self.parents.iter().zip(&res) {
            for &(c, w) in p {
                if c != u32::MAX {
                    for k in 0..3 {
                        rc[c as usize][k] += w * q[k];
                    }
                }
            }
        }
        let ec = match &self.coarse {
            Coarse::Exact(factor) => factor.solve(&rc).expect("coarse solve has the coarse size"),
            Coarse::Amg { amg, free } => {
                // the exact factor never sees fixed dofs: neither does the cycle
                let flat: Vec<f64> = rc
                    .iter()
                    .zip(free)
                    .flat_map(|(v, f)| (0..3).map(move |c| if f[c] { v[c] } else { 0. }))
                    .collect();
                let x = amg.cycle(&flat);
                (0..rc.len())
                    .map(|i| std::array::from_fn(|c| if free[i][c] { x[3 * i + c] } else { 0. }))
                    .collect()
            }
        };
        for ((p, zi), f) in self.parents.iter().zip(z.iter_mut()).zip(&self.free) {
            for &(c, w) in p {
                if c != u32::MAX {
                    for k in 0..3 {
                        if f[k] {
                            zi[k] += w * ec[c as usize][k];
                        }
                    }
                }
            }
        }
        self.smooth(k, r, z);
    }

    /// Solve M K M x = M b by preconditioned conjugate gradients from x = 0.
    pub(crate) fn solve(&self, k: &Blocks, b: &[V]) -> Result<(Vec<V>, Stats), String> {
        let n = b.len();
        let b: Vec<V> = b
            .iter()
            .zip(&self.free)
            .map(|(v, f)| std::array::from_fn(|c| if f[c] { v[c] } else { 0. }))
            .collect();
        let norm_b = dot(&b, &b).sqrt();
        let mut x = vec![[0.; 3]; n];
        let stats = |iterations, relative_residual| Stats {
            iterations,
            relative_residual,
            coarse_nodes: self.coarse_nodes,
            amg_levels: match &self.coarse {
                Coarse::Exact(_) => 0,
                Coarse::Amg { amg, .. } => amg.levels(),
            },
        };
        if norm_b == 0. {
            return Ok((x, stats(0, 0.)));
        }
        let mut r = b.clone();
        let mut z = vec![[0.; 3]; n];
        self.precondition(k, &r, &mut z);
        let mut p = z.clone();
        let mut rz = dot(&r, &z);
        let mut ap = vec![[0.; 3]; n];
        for it in 1..=MAX_ITERATIONS {
            self.product(k, &p, &mut ap);
            let pap = dot(&p, &ap);
            if !(pap.is_finite() && pap > 0.) {
                return Err("stiffness is not positive definite; check restraints and mesh".into());
            }
            let alpha = rz / pap;
            axpy(&mut x, alpha, &p);
            axpy(&mut r, -alpha, &ap);
            let rel = dot(&r, &r).sqrt() / norm_b;
            if rel <= TOLERANCE {
                return Ok((x, stats(it, rel)));
            }
            self.precondition(k, &r, &mut z);
            let next = dot(&r, &z);
            let beta = next / rz;
            rz = next;
            for (p, z) in p.iter_mut().zip(&z) {
                for c in 0..3 {
                    p[c] = z[c] + beta * p[c];
                }
            }
        }
        Err(format!(
            "the iterative solve did not converge in {MAX_ITERATIONS} iterations"
        ))
    }
}
