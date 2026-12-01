//! Smoothed-aggregation algebraic multigrid for the linear (corner-node) elasticity level of
//! [`crate::pmg`], used in place of its exact factor when that level is large: memory then
//! grows with the problem, not with a factor's fill.
//!
//! Nodes are aggregated by the strength of their 3×3 (or coarser k×k) couplings; each
//! aggregate's tentative prolongator spans the six rigid-body modes, orthonormalised (modes
//! an aggregate cannot carry, as a single node's rotations, are dropped). One damped-Jacobi
//! step smooths it, coarse operators are Galerkin products, and the coarsest level is solved
//! by a dense Cholesky factor. A V-cycle smooths with Chebyshev–Jacobi before and after, so it
//! is a fixed symmetric positive operator: conjugate gradients stay valid around it. Every loop
//! runs in a fixed order.

/// Square sparse matrix in compressed rows, columns sorted within a row.
#[derive(Clone, Debug, Default)]
pub(crate) struct Csr {
    rows: usize,
    cols: usize,
    ptr: Vec<usize>,
    col: Vec<u32>,
    val: Vec<f64>,
}

impl Csr {
    fn from_rows(cols: usize, rows: Vec<Vec<(u32, f64)>>) -> Self {
        let mut ptr = Vec::with_capacity(rows.len() + 1);
        ptr.push(0);
        let (mut col, mut val) = (Vec::new(), Vec::new());
        for row in &rows {
            for &(c, v) in row {
                col.push(c);
                val.push(v);
            }
            ptr.push(col.len());
        }
        Self {
            rows: rows.len(),
            cols,
            ptr,
            col,
            val,
        }
    }

    fn row(&self, i: usize) -> impl Iterator<Item = (usize, f64)> + '_ {
        (self.ptr[i]..self.ptr[i + 1]).map(|k| (self.col[k] as usize, self.val[k]))
    }

    fn mul(&self, x: &[f64], y: &mut [f64]) {
        for (i, yi) in y.iter_mut().enumerate().take(self.rows) {
            let mut s = 0.;
            for (j, v) in self.row(i) {
                s += v * x[j];
            }
            *yi = s;
        }
    }

    fn transpose(&self) -> Self {
        let mut rows = vec![Vec::new(); self.cols];
        for i in 0..self.rows {
            for (j, v) in self.row(i) {
                rows[j].push((i as u32, v));
            }
        }
        Self::from_rows(self.rows, rows)
    }

    /// self · other, by rows with a dense accumulator (Gustavson), columns sorted.
    fn times(&self, other: &Self) -> Self {
        let mut acc = vec![0.; other.cols];
        let mut seen = vec![false; other.cols];
        let mut rows = Vec::with_capacity(self.rows);
        for i in 0..self.rows {
            let mut touched = Vec::new();
            for (k, a) in self.row(i) {
                for (j, b) in other.row(k) {
                    if !seen[j] {
                        seen[j] = true;
                        touched.push(j as u32);
                    }
                    acc[j] += a * b;
                }
            }
            touched.sort_unstable();
            let row = touched
                .iter()
                .map(|&j| {
                    let v = acc[j as usize];
                    acc[j as usize] = 0.;
                    seen[j as usize] = false;
                    (j, v)
                })
                .collect();
            rows.push(row);
        }
        Self::from_rows(other.cols, rows)
    }

    fn diagonal(&self) -> Vec<f64> {
        (0..self.rows)
            .map(|i| self.row(i).find(|&(j, _)| j == i).map_or(0., |(_, v)| v))
            .collect()
    }
}

fn dot(a: &[f64], b: &[f64]) -> f64 {
    let mut s = 0.;
    for (x, y) in a.iter().zip(b) {
        s += x * y;
    }
    s
}

/// Chebyshev–Jacobi smoothing over a band of D⁻¹A.
struct Smoother {
    dinv: Vec<f64>,
    band: (f64, f64),
}

const DEGREE: usize = 3;
const RATIO: f64 = 30.;

impl Smoother {
    fn new(a: &Csr) -> Self {
        let dinv: Vec<f64> = a
            .diagonal()
            .iter()
            .map(|&d| if d > 0. { 1. / d } else { 0. })
            .collect();
        // the largest eigenvalue of D⁻¹A, by power iteration from a fixed start
        let n = a.rows;
        let mut x: Vec<f64> = (0..n).map(|i| 1. + (i % 7) as f64 / 7.).collect();
        let norm = dot(&x, &x).sqrt();
        x.iter_mut().for_each(|v| *v /= norm);
        let mut y = vec![0.; n];
        let mut lambda = 1.;
        for _ in 0..20 {
            a.mul(&x, &mut y);
            for (v, d) in y.iter_mut().zip(&dinv) {
                *v *= d;
            }
            let norm = dot(&y, &y).sqrt();
            if !(norm.is_finite() && norm > 0.) {
                break;
            }
            lambda = norm;
            for (xi, yi) in x.iter_mut().zip(&y) {
                *xi = yi / norm;
            }
        }
        Self {
            dinv,
            band: (1.1 * lambda / RATIO, 1.1 * lambda),
        }
    }

    fn smooth(&self, a: &Csr, b: &[f64], x: &mut [f64]) {
        let n = b.len();
        let (lo, hi) = self.band;
        let (theta, delta) = ((hi + lo) / 2., (hi - lo) / 2.);
        let sigma = theta / delta;
        let mut rho = 1. / sigma;
        let mut ax = vec![0.; n];
        a.mul(x, &mut ax);
        let mut r: Vec<f64> = b.iter().zip(&ax).map(|(b, a)| b - a).collect();
        let mut d: Vec<f64> = r.iter().zip(&self.dinv).map(|(r, d)| r * d / theta).collect();
        for step in 0..DEGREE {
            for (x, d) in x.iter_mut().zip(&d) {
                *x += d;
            }
            if step + 1 == DEGREE {
                break;
            }
            a.mul(&d, &mut ax);
            for (r, a) in r.iter_mut().zip(&ax) {
                *r -= a;
            }
            let next = 1. / (2. * sigma - rho);
            for ((d, r), dinv) in d.iter_mut().zip(&r).zip(&self.dinv) {
                *d = next * rho * *d + 2. * next / delta * r * dinv;
            }
            rho = next;
        }
    }
}

struct Level {
    a: Csr,
    smoother: Smoother,
    /// fine dofs × coarse dofs, and its transpose
    p: Csr,
    r: Csr,
}

/// The hierarchy below the linear level, and the coarsest level's dense factor.
pub(crate) struct Amg {
    levels: Vec<Level>,
    coarsest: Csr,
    chol: Vec<f64>,
}

/// Stop coarsening at this many unknowns, or after this many levels.
const COARSEST: usize = 1500;
const MAX_LEVELS: usize = 12;
const THETA: f64 = 0.08;


impl Amg {
    /// `a`: the linear level, three dofs a node in node order, fixed dofs already identity rows
    /// and columns; `points`: its node coordinates; `free`: per node, which dofs are free.
    pub(crate) fn new(a: Csr, points: &[[f64; 3]], free: &[[bool; 3]]) -> Option<Self> {
        // near-null space: per dof, its six rigid-body components (zero on fixed dofs)
        let mut nodes: Vec<usize> = (0..=points.len()).map(|i| 3 * i).collect();
        let centre = {
            let mut c = [0.; 3];
            for p in points {
                for k in 0..3 {
                    c[k] += p[k] / points.len() as f64;
                }
            }
            c
        };
        let mut b: Vec<[f64; 6]> = Vec::with_capacity(3 * points.len());
        for (p, f) in points.iter().zip(free) {
            let r = [p[0] - centre[0], p[1] - centre[1], p[2] - centre[2]];
            let rows = [
                [1., 0., 0., 0., r[2], -r[1]],
                [0., 1., 0., -r[2], 0., r[0]],
                [0., 0., 1., r[1], -r[0], 0.],
            ];
            for (k, row) in rows.into_iter().enumerate() {
                b.push(if f[k] { row } else { [0.; 6] });
            }
        }
        let mut levels = Vec::new();
        let mut a = a;
        while a.rows > COARSEST && levels.len() < MAX_LEVELS {
            let aggregates = aggregate(&a, &nodes);
            let (tentative, coarse_nodes, coarse_b) = tentative(&aggregates, &nodes, &b, a.rows);
            if coarse_nodes.last().copied().unwrap_or(0) >= a.rows {
                break;
            }
            let smoother = Smoother::new(&a);
            // P = (I − ω D⁻¹ A) T, ω = 4 / (3 λmax)
            let omega = 4. / (3. * smoother.band.1 / 1.1);
            let at = a.times(&tentative);
            let mut rows = Vec::with_capacity(a.rows);
            for i in 0..a.rows {
                let mut row: Vec<(u32, f64)> = tentative.row(i).map(|(j, v)| (j as u32, v)).collect();
                for (j, v) in at.row(i) {
                    let s = -omega * smoother.dinv[i] * v;
                    match row.binary_search_by_key(&(j as u32), |e| e.0) {
                        Ok(k) => row[k].1 += s,
                        Err(k) => row.insert(k, (j as u32, s)),
                    }
                }
                rows.push(row);
            }
            let p = Csr::from_rows(tentative.cols, rows);
            let r = p.transpose();
            let coarse = r.times(&a).times(&p);
            levels.push(Level { a, smoother, p, r });
            a = coarse;
            nodes = coarse_nodes;
            b = coarse_b;
        }
        let chol = dense_cholesky(&a)?;
        Some(Self {
            levels,
            coarsest: a,
            chol,
        })
    }

    /// One V-cycle for A x = b from zero.
    pub(crate) fn cycle(&self, b: &[f64]) -> Vec<f64> {
        self.cycle_at(0, b)
    }

    fn cycle_at(&self, l: usize, b: &[f64]) -> Vec<f64> {
        let Some(level) = self.levels.get(l) else {
            return dense_solve(&self.chol, self.coarsest.rows, b);
        };
        let n = b.len();
        let mut x = vec![0.; n];
        level.smoother.smooth(&level.a, b, &mut x);
        let mut ax = vec![0.; n];
        level.a.mul(&x, &mut ax);
        let res: Vec<f64> = b.iter().zip(&ax).map(|(b, a)| b - a).collect();
        let mut rc = vec![0.; level.r.rows];
        level.r.mul(&res, &mut rc);
        let ec = self.cycle_at(l + 1, &rc);
        let mut e = vec![0.; n];
        level.p.mul(&ec, &mut e);
        for (x, e) in x.iter_mut().zip(&e) {
            *x += e;
        }
        level.smoother.smooth(&level.a, b, &mut x);
        x
    }

    pub(crate) fn levels(&self) -> usize {
        self.levels.len() + 1
    }
}

/// Greedy aggregation of nodes (dof ranges `nodes`) by the strength of their block couplings.
fn aggregate(a: &Csr, nodes: &[usize]) -> Vec<Vec<usize>> {
    let count = nodes.len() - 1;
    let mut node_of = vec![0usize; a.rows];
    for n in 0..count {
        node_of[nodes[n]..nodes[n + 1]].iter_mut().for_each(|v| *v = n);
    }
    // block Frobenius norms between nodes, and each node's own
    let mut strong: Vec<Vec<usize>> = vec![Vec::new(); count];
    let mut own = vec![0.; count];
    let mut blocks: Vec<std::collections::BTreeMap<usize, f64>> = vec![Default::default(); count];
    for n in 0..count {
        for i in nodes[n]..nodes[n + 1] {
            for (j, v) in a.row(i) {
                *blocks[n].entry(node_of[j]).or_insert(0.) += v * v;
            }
        }
        own[n] = blocks[n].get(&n).copied().unwrap_or(0.).sqrt();
    }
    for n in 0..count {
        for (&m, &s) in &blocks[n] {
            if m != n && s.sqrt() > THETA * (own[n] * own[m]).sqrt() {
                strong[n].push(m);
            }
        }
    }
    drop(blocks);
    const NONE: usize = usize::MAX;
    let mut agg = vec![NONE; count];
    let mut out: Vec<Vec<usize>> = Vec::new();
    // 1: a node whose strong neighbours are all free roots an aggregate of them
    for n in 0..count {
        if agg[n] == NONE && strong[n].iter().all(|&m| agg[m] == NONE) {
            let id = out.len();
            let mut members = vec![n];
            agg[n] = id;
            for &m in &strong[n] {
                agg[m] = id;
                members.push(m);
            }
            out.push(members);
        }
    }
    // 2: the rest join a strongly connected aggregate, the first one found
    for n in 0..count {
        if agg[n] == NONE
            && let Some(&m) = strong[n].iter().find(|&&m| agg[m] != NONE)
        {
            agg[n] = agg[m];
            out[agg[m]].push(n);
        }
    }
    // 3: what is left gathers with its unaggregated strong neighbours, or stands alone
    for n in 0..count {
        if agg[n] == NONE {
            let id = out.len();
            let mut members = vec![n];
            agg[n] = id;
            for &m in &strong[n] {
                if agg[m] == NONE {
                    agg[m] = id;
                    members.push(m);
                }
            }
            out.push(members);
        }
    }
    for members in &mut out {
        members.sort_unstable();
    }
    out
}

/// The tentative prolongator: per aggregate, its rows of the near-null space B made
/// orthonormal (modified Gram–Schmidt; dependent modes dropped). Returns T, the coarse nodes'
/// dof ranges, and the coarse near-null space (the R factors).
fn tentative(
    aggregates: &[Vec<usize>],
    nodes: &[usize],
    b: &[[f64; 6]],
    fine: usize,
) -> (Csr, Vec<usize>, Vec<[f64; 6]>) {
    let mut rows: Vec<Vec<(u32, f64)>> = vec![Vec::new(); fine];
    let mut coarse_nodes = vec![0];
    let mut coarse_b = Vec::new();
    for members in aggregates {
        let dofs: Vec<usize> = members.iter().flat_map(|&n| nodes[n]..nodes[n + 1]).collect();
        // columns of B over this aggregate
        let mut q: Vec<Vec<f64>> = (0..6).map(|c| dofs.iter().map(|&d| b[d][c]).collect()).collect();
        let scale = q.iter().map(|c| dot(c, c)).fold(0., f64::max).sqrt();
        let mut kept: Vec<usize> = Vec::new();
        let mut r = [[0.; 6]; 6];
        for c in 0..6 {
            for &k in &kept {
                let proj = dot(&q[k], &q[c]);
                r[k][c] = proj;
                let (head, tail) = q.split_at_mut(c);
                for (v, w) in tail[0].iter_mut().zip(&head[k]) {
                    *v -= proj * w;
                }
            }
            let norm = dot(&q[c], &q[c]).sqrt();
            if norm > 1e-8 * scale.max(f64::MIN_POSITIVE) {
                q[c].iter_mut().for_each(|v| *v /= norm);
                r[c][c] = norm;
                kept.push(c);
            }
        }
        let base = *coarse_nodes.last().unwrap();
        for (slot, &k) in kept.iter().enumerate() {
            for (i, &d) in dofs.iter().enumerate() {
                let v = q[k][i];
                if v != 0. {
                    rows[d].push(((base + slot) as u32, v));
                }
            }
            coarse_b.push(r[k]);
        }
        coarse_nodes.push(base + kept.len());
    }
    let cols = *coarse_nodes.last().unwrap();
    for row in &mut rows {
        row.sort_unstable_by_key(|e| e.0);
    }
    (Csr::from_rows(cols, rows), coarse_nodes, coarse_b)
}

/// Lower Cholesky factor of a small SPD matrix, dense row-major. A zero row (an unknown no
/// mode reaches) is held as identity.
fn dense_cholesky(a: &Csr) -> Option<Vec<f64>> {
    let n = a.rows;
    let mut l = vec![0.; n * n];
    for i in 0..n {
        for (j, v) in a.row(i) {
            l[i * n + j] = v;
        }
    }
    for i in 0..n {
        if l[i * n..(i + 1) * n].iter().all(|&v| v == 0.) {
            l[i * n + i] = 1.;
        }
    }
    for j in 0..n {
        let mut d = l[j * n + j];
        for k in 0..j {
            d -= l[j * n + k] * l[j * n + k];
        }
        if !(d.is_finite() && d > 0.) {
            return None;
        }
        let d = d.sqrt();
        l[j * n + j] = d;
        for i in j + 1..n {
            let mut s = l[i * n + j];
            for k in 0..j {
                s -= l[i * n + k] * l[j * n + k];
            }
            l[i * n + j] = s / d;
        }
        for k in j + 1..n {
            l[j * n + k] = 0.;
        }
    }
    Some(l)
}

fn dense_solve(l: &[f64], n: usize, b: &[f64]) -> Vec<f64> {
    let mut y = b.to_vec();
    for i in 0..n {
        for k in 0..i {
            y[i] -= l[i * n + k] * y[k];
        }
        y[i] /= l[i * n + i];
    }
    for i in (0..n).rev() {
        for k in i + 1..n {
            y[i] -= l[k * n + i] * y[k];
        }
        y[i] /= l[i * n + i];
    }
    y
}

/// The linear level as a scalar CSR with fixed dofs as identity rows and columns, from the
/// Galerkin 3×3 blocks.
pub(crate) fn from_blocks(k: &forge_thermo::sparse::Blocks, free: &[[bool; 3]]) -> Csr {
    let n = free.len();
    let mut rows = vec![Vec::new(); 3 * n];
    for i in 0..n {
        for (slot, j) in k.row(i) {
            let b = &k.val[slot];
            for r in 0..3 {
                for c in 0..3 {
                    let v = if free[i][r] && free[j][c] {
                        b[r * 3 + c]
                    } else if i == j && r == c {
                        1.
                    } else {
                        0.
                    };
                    if v != 0. {
                        rows[3 * i + r].push(((3 * j + c) as u32, v));
                    }
                }
            }
        }
    }
    for row in &mut rows {
        row.sort_unstable_by_key(|e| e.0);
    }
    Csr::from_rows(3 * n, rows)
}
