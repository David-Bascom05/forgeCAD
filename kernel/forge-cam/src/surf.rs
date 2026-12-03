//! 3-axis surfacing: toolpaths over the part's faces by the certified drop-cutter
//! (forge_cam_geom::drop).
//!
//! The generators here need not be proven correct, only safe (design.md §5.3, L4): every path
//! they make is certified afterwards by the checker (`ops::certify_with`, column route on), and an
//! op is shipped only when every check is Clear. To make that likely, each generator checks its
//! own cutting moves with the same vertical-gap test at half the op's tolerance, and splits a
//! move (with a new drop-cutter point at its middle) where it cannot prove it.
//!
//! - `parallel`: raster (zig-zag) finishing, rows at a stepover along a direction.
//! - `waterline`: constant-z contours of the column's reach: the boundary, at height z, of
//!   {(x, y) : CL(x, y) > z}, found by certified bisection of the drop-cutter (push-cutter).
//! - `zlevel`: z-level roughing (offset clearing at each level of the tool-centre region the
//!   column leaves free, from a grid of CL heights: not adaptive / constant engagement).
//! - `pencil`: the creases of the CL surface (where the tool touches two faces at once).
//! - `rest`: parallel passes only where a larger earlier tool's CL stood more than a threshold
//!   above this tool's.
//! - `ZMap`: the in-process stock as a height map whose every cell's top is at or above the
//!   material there (so a clearance against it is sound); its faces for the checker.
use crate::ops::{Cut, OpError, OpPath, PMove, Phase};
use forge_cam_geom::check::{Face, Move, Surf, TSeg, Trim};
use forge_cam_geom::drop::{self, Cl, Column, Gap};
use forge_cam_geom::ival::Ival;
use forge_math::ipow::Powi as _;

/// The faces whose xy box meets a cell of a uniform grid.
#[derive(Clone, Debug)]
pub struct XyGrid {
    x0: f64,
    y0: f64,
    h: f64,
    nx: usize,
    ny: usize,
    cells: Vec<Vec<u32>>,
}

impl XyGrid {
    pub fn new(faces: &[Face], pad: f64) -> XyGrid {
        let (mut lo, mut hi) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
        for f in faces {
            for k in 0..2 {
                lo[k] = lo[k].min(f.bbox[k].lo - pad - f.mu);
                hi[k] = hi[k].max(f.bbox[k].hi + pad + f.mu);
            }
        }
        if !(lo[0] < hi[0] && lo[1] < hi[1]) {
            return XyGrid {
                x0: 0.0,
                y0: 0.0,
                h: 1.0,
                nx: 1,
                ny: 1,
                cells: vec![Vec::new()],
            };
        }
        let ext = (hi[0] - lo[0]).max(hi[1] - lo[1]);
        let h = (ext / 64.0).max(pad).max(1e-6);
        let nx = (((hi[0] - lo[0]) / h).ceil() as usize).max(1);
        let ny = (((hi[1] - lo[1]) / h).ceil() as usize).max(1);
        let mut g = XyGrid {
            x0: lo[0],
            y0: lo[1],
            h,
            nx,
            ny,
            cells: vec![Vec::new(); nx * ny],
        };
        for (i, f) in faces.iter().enumerate() {
            let (a, b) = g.range(
                f.bbox[0].lo - pad - f.mu,
                f.bbox[1].lo - pad - f.mu,
                f.bbox[0].hi + pad + f.mu,
                f.bbox[1].hi + pad + f.mu,
            );
            for iy in a[1]..=b[1] {
                for ix in a[0]..=b[0] {
                    g.cells[iy * nx + ix].push(i as u32);
                }
            }
        }
        g
    }

    fn range(&self, x0: f64, y0: f64, x1: f64, y1: f64) -> ([usize; 2], [usize; 2]) {
        let c = |v: f64, o: f64, n: usize| -> usize {
            let k = ((v - o) / self.h).floor();
            if k < 0.0 {
                0
            } else if k >= n as f64 {
                n - 1
            } else {
                k as usize
            }
        };
        (
            [c(x0, self.x0, self.nx), c(y0, self.y0, self.ny)],
            [c(x1, self.x0, self.nx), c(y1, self.y0, self.ny)],
        )
    }

    /// The faces registered in cells meeting the box (a superset of those whose padded box
    /// meets it), sorted, without repeats.
    pub fn near(&self, x0: f64, y0: f64, x1: f64, y1: f64) -> Vec<u32> {
        let (a, b) = self.range(x0, y0, x1, y1);
        let mut out = Vec::new();
        for iy in a[1]..=b[1] {
            for ix in a[0]..=b[0] {
                out.extend_from_slice(&self.cells[iy * self.nx + ix]);
            }
        }
        out.sort_unstable();
        out.dedup();
        out
    }
}

/// Why a surfacing op could not be made.
#[derive(Clone, Debug, PartialEq)]
pub enum SurfError {
    /// The tool's cutter has no column (not a flat, ball, bull, chamfer or drill end).
    NoColumn,
    /// A move the generator could not prove clear even after splitting it to `len`: where.
    Stuck { at: [f64; 3], len: f64 },
    /// A parameter out of range: which.
    Bad(&'static str),
}

impl From<SurfError> for OpError {
    fn from(e: SurfError) -> OpError {
        OpError::Region(format!("surfacing: {e:?}"))
    }
}

/// The drop-cutter over a part, for one tool.
pub struct Surfacer<'a> {
    pub faces: &'a [Face],
    /// The cutter's body (for the Euclidean check where the column's is too strict: side contact).
    pub cutter: forge_cam_geom::tool::Body,
    /// The cutter's own column (for the checks).
    pub check: Column,
    /// The column the paths are made with: the cutter grown by the leave.
    pub make: Column,
    pub leave: f64,
    grid: XyGrid,
    /// The CL resolution (hi − lo ≤ res).
    pub res: f64,
    /// The lowest the tool goes where no face is in reach.
    pub floor: f64,
    /// The op's tolerance (the cutter may come within it of the part).
    pub tol: f64,
    pub budget: usize,
    /// Fitting each run of cutting points into longer lines and arcs before it is emitted
    /// (crate::fit); None (the default from `new`): the points as moves.
    pub fit: Option<crate::fit::Fit>,
}

impl<'a> Surfacer<'a> {
    pub fn new(
        faces: &'a [Face],
        cutter: &forge_cam_geom::tool::Body,
        leave: f64,
        tol: f64,
        floor: f64,
    ) -> Result<Surfacer<'a>, SurfError> {
        let check = Column::of(cutter).ok_or(SurfError::NoColumn)?;
        if tol.is_nan() || tol <= 0.0 {
            return Err(SurfError::Bad("tol"));
        }
        // the path is made with the cutter grown by the leave and widened a quarter of the
        // tolerance past its rim: a tool exactly tangent to a wall would make the drop jump (the
        // footprint is closed at R, and intervals cannot tell ρ = R) and its moves along the wall
        // unprovable; this keeps it a little off tall walls instead
        let grown = check.grow(leave).ok_or(SurfError::Bad("leave"))?;
        // (an off-round width, so grids laid out from round numbers do not land on its rim)
        let make = grown.widened(0.2371 * tol).ok_or(SurfError::Bad("tol"))?;
        let grid = XyGrid::new(faces, make.r);
        Ok(Surfacer {
            faces,
            cutter: cutter.clone(),
            check,
            make,
            leave,
            grid,
            res: tol / 8.0,
            floor,
            tol,
            budget: 200_000,
            fit: None,
        })
    }

    /// This surfacer, its runs fitted within `f` (`crate::fit`).
    pub fn with_fit(mut self, f: crate::fit::Fit) -> Surfacer<'a> {
        self.fit = Some(f);
        self
    }

    /// Whether the checker's moves `mvs` (over the xy box [lo, hi]) are proven clear at `limit`
    /// for a fitted piece: per face near them, the cutter's closed form (`contact::clear`), else
    /// the column's gap on a small budget; undecided is not proven (the fitter backs off to a
    /// shorter piece, which the generator's own pieces already are).
    fn fit_clear(&self, mvs: &[Move], lo: [f64; 2], hi: [f64; 2], limit: f64) -> bool {
        let r = self.check.r;
        let idx = self.grid.near(lo[0] - r, lo[1] - r, hi[0] + r, hi[1] + r);
        for mv in mvs {
            for &i in &idx {
                let f = &self.faces[i as usize];
                // no fitting over a patch: its points are kept as made (a fitted piece's proof
                // on its boxes costs more than the blocks it saves)
                if f.patch.is_some() {
                    return false;
                }
                if matches!(
                    forge_cam_geom::contact::clear(&self.cutter, f, mv, limit),
                    Some(forge_cam_geom::check::Verdict::Clear { .. })
                ) {
                    continue;
                }
                match drop::gap_move(&self.check, f, mv, limit, self.res, FIT_BUDGET).0 {
                    Gap::Clear { .. } => {}
                    _ => return false,
                }
            }
        }
        true
    }

    /// A fitted line a → b proven clear at `limit` (`fit_clear`).
    pub fn fit_line(&self, a: [f64; 3], b: [f64; 3], limit: f64) -> bool {
        self.fit_clear(
            &[Move::Line { a, b }],
            [a[0].min(b[0]), a[1].min(b[1])],
            [a[0].max(b[0]), a[1].max(b[1])],
            limit,
        )
    }

    /// A fitted arc from a to `to` about c (xy; height linear in the angle) proven clear at
    /// `limit`, by its chords. The cutter's signed distance to a face is 1-Lipschitz in the
    /// tool's position, and each point of the arc is within `s` of its chord's point at the same
    /// fraction (the arc's sweep cut into n equal angles, s ≤ r Δ²/8 widened, at most tol/8).
    /// So each chord proven, against every face near the arc, by the closed form
    /// (`contact::clear`) at `limit + s`, or by the column grown by s (`Column::grow`: it holds
    /// the cutter anywhere within s) at `limit`, proves the arc at `limit`. Undecided: not proven
    /// (the fitter backs off).
    pub fn fit_arc(&self, a: [f64; 3], to: [f64; 3], c: [f64; 2], cw: bool, limit: f64) -> bool {
        let r = ((a[0] - c[0]).ipow(2) + (a[1] - c[1]).ipow(2)).sqrt();
        if !(r.is_finite() && r > 0.0 && to.iter().all(|v| v.is_finite()) && limit.is_finite()) {
            return false;
        }
        let tau = std::f64::consts::TAU;
        let a0 = forge_math::dmath::atan2(a[1] - c[1], a[0] - c[0]);
        let mut a1 = forge_math::dmath::atan2(to[1] - c[1], to[0] - c[0]);
        if cw {
            while a1 >= a0 {
                a1 -= tau;
            }
        } else {
            while a1 <= a0 {
                a1 += tau;
            }
        }
        let sweep = a1 - a0;
        // chords of at most Δ = √(tol / r) (sagitta ≤ tol/8), at least one per quarter turn
        let dmax = (self.tol / r).sqrt().min(0.5 * std::f64::consts::PI);
        let n = ((sweep.abs() / dmax).ceil() as usize).max(1);
        if n > 4096 {
            return false;
        }
        let d = sweep.abs() / n as f64;
        let sag = 1.01 * r * d * d / 8.0 + 1e-12 * (1.0 + r + c[0].abs().max(c[1].abs()));
        let at = |k: usize| -> [f64; 3] {
            if k == 0 {
                return a;
            }
            if k == n {
                return to;
            }
            let t = k as f64 / n as f64;
            let (sn, cs) = forge_math::dmath::sin_cos(a0 + sweep * t);
            [c[0] + r * cs, c[1] + r * sn, a[2] + (to[2] - a[2]) * t]
        };
        // the column grown by the sagitta (its Minkowski sum with a ball of that radius) holds
        // the cutter anywhere within it of the chord's point: its gap along the chord bounds the
        // arc's from below
        let Some(grown) = self.check.grow(sag) else {
            return false;
        };
        let w = r + grown.r;
        let idx = self.grid.near(c[0] - w, c[1] - w, c[0] + w, c[1] + w);
        // outward-rounded, as `contact::clear_arc`
        let lim = forge_cam_geom::ival::Ival::pt(limit)
            .add(forge_cam_geom::ival::Ival::pt(sag))
            .hi;
        for k in 0..n {
            let mv = Move::Line {
                a: at(k),
                b: at(k + 1),
            };
            for &i in &idx {
                let f = &self.faces[i as usize];
                if matches!(
                    forge_cam_geom::contact::clear(&self.cutter, f, &mv, lim),
                    Some(forge_cam_geom::check::Verdict::Clear { .. })
                ) {
                    continue;
                }
                match drop::gap_move(&grown, f, &mv, limit, self.res, FIT_BUDGET).0 {
                    Gap::Clear { .. } => {}
                    _ => return false,
                }
            }
        }
        true
    }

    /// A run of cutting points, from its first, as cutting moves at feed `f`: fitted when `fit`
    /// is set, each fitted piece proven as the generator proves a piece (the column's gap at
    /// −tol/2; an arc by `gap_arc`) before it is kept; else a line to each point after the first.
    fn cut_moves(&self, pts: &[[f64; 3]], f: f64) -> Vec<PMove> {
        match self.fit {
            None => pts[1..]
                .iter()
                .map(|&to| PMove::Line {
                    to,
                    f,
                    phase: Phase::Cut,
                })
                .collect(),
            Some(fit) => {
                let lim = -0.5 * self.tol;
                // in pieces of FIT_CHUNK points on all cores (forge_math::par, in order), each
                // piece's end the next one's start: a piece never spans two chunks
                let n = pts.len() - 1;
                let chunks = n.div_ceil(FIT_CHUNK);
                let parts = forge_math::par::map(chunks, |k| {
                    let s = k * FIT_CHUNK;
                    let e = (s + FIT_CHUNK).min(n);
                    crate::fit::fit(&pts[s..=e], fit, &mut |a, pc| match *pc {
                        crate::fit::Piece::Line { to } => self.fit_line(a, to, lim),
                        crate::fit::Piece::Arc { to, c, cw } => self.fit_arc(a, to, c, cw, lim),
                    })
                });
                let ps: Vec<crate::fit::Piece> = parts.into_iter().flatten().collect();
                crate::fit::to_moves(&ps, f, Phase::Cut)
            }
        }
    }

    /// The certified CL height of the generating column at (x, y), at least the floor.
    pub fn cl(&self, x: f64, y: f64) -> Cl {
        let r = self.make.r;
        let idx = self.grid.near(x - r, y - r, x + r, y + r);
        // patches under a ball: their contact by their distance bounds (`patch_cl`), the other
        // faces dropped onto as ever
        let (patches, others): (Vec<u32>, Vec<u32>) =
            idx.iter().partition(|&&i| self.faces[i as usize].patch.is_some());
        if !patches.is_empty()
            && let Some(z) = self.patch_cl(&patches, x, y)
        {
            let mut c = if others.is_empty() {
                drop::Cl {
                    lo: f64::NEG_INFINITY,
                    hi: f64::NEG_INFINITY,
                    cells: 0,
                }
            } else {
                drop::drop_above(
                    &self.make,
                    self.faces,
                    &others,
                    x,
                    y,
                    self.floor,
                    self.res,
                    self.budget / 10,
                )
            };
            c.lo = c.lo.max(z);
            c.hi = c.hi.max(z);
            c.lo = c.lo.max(self.floor);
            c.hi = c.hi.max(self.floor);
            return c;
        }
        // a patch (a procedural face, known by enclosures only) is dropped onto to tol/4, not
        // tol/8: its boxes narrow only with their size, and the path takes the upper bound, so
        // at worst it leaves tol/4 more (the certifier decides the path as posted); a drape's
        // chords are accepted within half the tolerance of the drop's lower bound, so no
        // coarser
        let res = if idx.iter().any(|&i| self.faces[i as usize].patch.is_some()) {
            self.res.max(0.25 * self.tol)
        } else {
            self.res
        };
        // a drop left unresolved keeps its upper bound: safe, at worst high (a rim exactly
        // tangent to a wall, which intervals cannot settle)
        let mut c = drop::drop_above(
            &self.make,
            self.faces,
            &idx,
            x,
            y,
            self.floor,
            res,
            self.budget / 10,
        );
        if c.hi < self.floor {
            c.hi = self.floor;
        }
        if c.lo < self.floor {
            c.lo = self.floor;
        }
        c
    }

    /// The tip's height at (x, y) where a ball cutter, grown by the leave, first meets the patches
    /// `idx` coming down from above them, by each face's nearest point (`Patch::nearest`): its
    /// core (the axis from the ball's centre up) marched down a quarter of its radius at a time
    /// until a point of it is within the radius of a face, then the last step bisected to tol/16,
    /// the upper end taken. Not a proof: the certifier decides the path as posted. None for a
    /// cutter that is not a ball, or a patch with no nearest point.
    fn patch_cl(&self, idx: &[u32], x: f64, y: f64) -> Option<f64> {
        let cap = forge_cam_geom::contact::capsule(&self.cutter)?;
        if cap.a != 0.0 {
            return None;
        }
        let r = cap.rho + self.leave;
        let faces: Vec<&Face> = idx.iter().map(|&i| &self.faces[i as usize]).collect();
        let top = faces
            .iter()
            .map(|f| f.bbox[2].hi)
            .fold(f64::NEG_INFINITY, f64::max);
        if !top.is_finite() {
            return None;
        }
        // the core's points a third of the radius apart, from the ball's centre up
        let n = (((cap.z1 - cap.zc) / (r / 3.0)).ceil().max(0.0) as usize).min(64);
        // the distance to each face's own nearest point (its surface's projection, the
        // parameters clamped to the face's): the face, not the surface it lies on extended
        // whether the ball at tip height zt meets a face, and, where every core point was shown
        // away by the surface's implicit alone, by how much more than the radius (its slack: the
        // implicit's absolute value is 1-Lipschitz, so the ball that much lower is away too)
        let meets_by = |zt: f64| -> Option<(bool, f64)> {
            let mut slack = f64::INFINITY;
            for f in &faces {
                let p = f.patch.as_ref()?;
                for k in 0..=n {
                    let zc = zt + cap.zc + (cap.z1 - cap.zc) * k as f64 / n.max(1) as f64;
                    let c = [x, y, zc];
                    // away from the face's box (it holds the face): away from the face
                    let gap = {
                        let mut g2 = Ival::pt(0.0);
                        for (i, ci) in c.iter().enumerate() {
                            let b = f.bbox[i];
                            let d = if *ci < b.lo {
                                Ival::pt(b.lo).sub(Ival::pt(*ci))
                            } else if *ci > b.hi {
                                Ival::pt(*ci).sub(Ival::pt(b.hi))
                            } else {
                                Ival::pt(0.0)
                            };
                            g2 = g2.add(d.sqr());
                        }
                        g2.sqrt().lo
                    };
                    if gap >= r {
                        slack = slack.min(gap - r);
                        continue;
                    }
                    // away from the whole surface: away from the face
                    if let Some(l) = p.0.dist_lower(c)
                        && l >= r
                    {
                        slack = slack.min(l - r);
                        continue;
                    }
                    slack = 0.0;
                    let q = p.0.nearest(c, f.p, f.q)?;
                    let d = ((c[0] - q[0]).ipow(2) + (c[1] - q[1]).ipow(2) + (c[2] - q[2]).ipow(2)).sqrt();
                    if d < r {
                        return Some((true, 0.0));
                    }
                    // the projection may land on another branch: a face it says is away must be
                    // shown away by its own boxes (a small search); else it is taken as met (the
                    // path higher, never lower)
                    let cb = [Ival::pt(c[0]), Ival::pt(c[1]), Ival::pt(c[2])];
                    if forge_cam_geom::contact::box_clear(p, f.p, f.q, cb, r, 400).is_none() {
                        return Some((true, 0.0));
                    }
                }
            }
            Some((false, slack))
        };
        let meets = |zt: f64| meets_by(zt).map(|m| m.0);
        let step = 0.25 * r;
        let mut z = top + r;
        let (met, mut slack) = meets_by(z)?;
        if met {
            return Some(z);
        }
        loop {
            let zn = z - step;
            if zn < self.floor - step {
                return Some(self.floor);
            }
            // a height the last one's slack already shows away (less a margin for the implicit's
            // own rounding): not met, as `meets` would say, without asking the surface
            if slack.is_finite() && step + 1e-6 * (1.0 + r) <= slack {
                slack -= step;
                z = zn;
                continue;
            }
            let (met, s) = meets_by(zn)?;
            if met {
                let (mut lo, mut hi) = (zn, z);
                while hi - lo > self.tol / 16.0 {
                    let m = 0.5 * (lo + hi);
                    if meets(m)? {
                        lo = m;
                    } else {
                        hi = m;
                    }
                }
                return Some(hi);
            }
            slack = s;
            z = zn;
        }
    }

    /// `cl`, but only as far as deciding whether CL is above z (`drop_decide`): the push-cutter's
    /// question. A decided answer (hi ≤ z, or lo > z) is true; else the bounds are within `res`.
    pub fn cl_vs(&self, x: f64, y: f64, z: f64) -> Cl {
        let r = self.make.r;
        let idx = self.grid.near(x - r, y - r, x + r, y + r);
        let mut c = drop::drop_decide(
            &self.make,
            self.faces,
            &idx,
            x,
            y,
            z,
            self.floor,
            self.res,
            self.budget / 10,
        );
        if c.hi < self.floor {
            c.hi = self.floor;
        }
        if c.lo < self.floor {
            c.lo = self.floor;
        }
        c
    }

    /// The vertical-gap check of one cutting move against every face near it, at `limit`.
    pub fn gap(&self, a: [f64; 3], b: [f64; 3], limit: f64) -> Gap {
        self.gap_at(a, b, limit).0
    }

    /// `gap`, and the face that decided it (the first not proven clear).
    pub fn gap_at(&self, a: [f64; 3], b: [f64; 3], limit: f64) -> (Gap, Option<usize>) {
        let r = self.check.r;
        let idx = self.grid.near(
            a[0].min(b[0]) - r,
            a[1].min(b[1]) - r,
            a[0].max(b[0]) + r,
            a[1].max(b[1]) + r,
        );
        let mv = Move::Line { a, b };
        let mut least = 0.0f64;
        for &i in &idx {
            let f = &self.faces[i as usize];
            // a patch is not proven here: its piece is the drops' (upper bounds), and the
            // certifier decides it, once, on the path as posted (the generator's own proof would
            // split every piece again on enclosures that narrow only with their size)
            if f.patch.is_some() {
                continue;
            }
            let (g, _) = drop::gap_move(&self.check, f, &mv, limit, self.res, self.budget);
            match g {
                Gap::Clear { lower } => least = least.min(lower),
                // a proven penetration of the column: the piece is split (the cutter may still
                // be clear, but the generator does not spend a search to find out)
                Gap::Over { .. } => return (g, Some(i as usize)),
                Gap::Unknown => {
                    // the cutter's own signed distance, as the certifier then checks it, on a
                    // tenth of the budget
                    match forge_cam_geom::check::certify(
                        &self.cutter,
                        f,
                        &mv,
                        limit,
                        self.res,
                        self.budget / 10,
                    )
                    .0
                    {
                        forge_cam_geom::check::Verdict::Clear { lower } => least = least.min(lower),
                        _ => return (g, Some(i as usize)),
                    }
                }
            }
        }
        (Gap::Clear { lower: least }, None)
    }

    /// A 2D polyline dropped onto the part: samples at most `step` apart, then each piece split
    /// at its middle (a new drop) until its chord is within tol/4 of the surface at the middle
    /// and its own vertical gap is proven at tol/2.
    pub fn drop_polyline(&self, pts: &[[f64; 2]], step: f64) -> Result<Vec<[f64; 3]>, SurfError> {
        if step.is_nan() || step <= 0.0 {
            return Err(SurfError::Bad("step"));
        }
        let mut out: Vec<[f64; 3]> = Vec::new();
        let mut i = 0;
        while i < pts.len() {
            let p = pts[i];
            if i == 0 {
                out.push([p[0], p[1], self.cl(p[0], p[1]).hi]);
                i += 1;
                continue;
            }
            let q = pts[i - 1];
            let len = ((p[0] - q[0]).ipow(2) + (p[1] - q[1]).ipow(2)).sqrt();
            let n = ((len / step).ceil() as usize).max(1);
            for k in 1..=n {
                let t = k as f64 / n as f64;
                let (x, y) = if k == n {
                    (p[0], p[1])
                } else {
                    (q[0] + t * (p[0] - q[0]), q[1] + t * (p[1] - q[1]))
                };
                let z = self.cl(x, y).hi;
                let a = out[out.len() - 1];
                self.refine(a, [x, y, z], 0, &mut out)?;
            }
            i += 1;
        }
        Ok(out)
    }

    fn refine(
        &self,
        a: [f64; 3],
        b: [f64; 3],
        depth: usize,
        out: &mut Vec<[f64; 3]>,
    ) -> Result<(), SurfError> {
        let m2 = [0.5 * (a[0] + b[0]), 0.5 * (a[1] + b[1])];
        let len = ((b[0] - a[0]).ipow(2) + (b[1] - a[1]).ipow(2)).sqrt();
        let small = len <= self.tol || depth >= 24;
        if !small {
            let cm = self.cl(m2[0], m2[1]);
            let chord = 0.5 * (a[2] + b[2]);
            if (cm.hi - chord).abs() > 0.25 * self.tol {
                let m = [m2[0], m2[1], cm.hi];
                self.refine(a, m, depth + 1, out)?;
                return self.refine(m, b, depth + 1, out);
            }
        }
        // a steep piece (the CL falling off a rounded wall's side): the step first (straight up
        // at the lower end, then level, or level then straight down), which the column proves
        // where it touches only from the side
        if (b[2] - a[2]).abs() > 4.0 * len && len <= 4.0 * self.tol {
            let mid = if b[2] > a[2] {
                [a[0], a[1], b[2]]
            } else {
                [b[0], b[1], a[2]]
            };
            if matches!(self.gap(a, mid, -0.5 * self.tol), Gap::Clear { .. })
                && matches!(self.gap(mid, b, -0.5 * self.tol), Gap::Clear { .. })
            {
                out.push(mid);
                out.push(b);
                return Ok(());
            }
        }
        match self.gap(a, b, -0.5 * self.tol) {
            Gap::Clear { .. } => {
                out.push(b);
                Ok(())
            }
            _ if !small => {
                let cm = self.cl(m2[0], m2[1]);
                let m = [m2[0], m2[1], cm.hi];
                self.refine(a, m, depth + 1, out)?;
                self.refine(m, b, depth + 1, out)
            }
            _ => {
                // a cliff (a vertical wall between the ends): straight up at the lower end, then
                // across at the higher height (or across, then straight down)
                let mid = if b[2] > a[2] {
                    [a[0], a[1], b[2]]
                } else {
                    [b[0], b[1], a[2]]
                };
                if matches!(self.gap(a, mid, -0.5 * self.tol), Gap::Clear { .. })
                    && matches!(self.gap(mid, b, -0.5 * self.tol), Gap::Clear { .. })
                {
                    out.push(mid);
                    out.push(b);
                    return Ok(());
                }
                if std::env::var("FORGE_CAM_DEBUG").is_ok() {
                    let (g, fi) = self.gap_at(a, b, -0.5 * self.tol);
                    eprintln!(
                        "stuck {a:?} -> {b:?}: {g:?} face {:?}",
                        fi.map(|i| &self.faces[i])
                    );
                }
                Err(SurfError::Stuck { at: b, len })
            }
        }
    }
}

/// The gap budget of one face in a fitted piece's proof (cells): undecided is not proven.
const FIT_BUDGET: usize = 2_000;

/// Points per chunk a run is fitted in (the chunks on all cores).
const FIT_CHUNK: usize = 256;

/// A path of cutting points as an op: rapid to above the first, plunge, cut through them, retract.
fn as_path(sf: &Surfacer, c: Cut, pts: &[[f64; 3]]) -> OpPath {
    let cuts = sf.cut_moves(pts, c.feed.0);
    as_path_cuts(c, pts, cuts)
}

/// `as_path` with the run's cutting moves made already.
fn as_path_cuts(c: Cut, pts: &[[f64; 3]], cuts: Vec<PMove>) -> OpPath {
    let Cut { tidx, h, feed, .. } = c;
    let p0 = pts[0];
    let mut mv = vec![
        PMove::Rapid {
            to: [p0[0], p0[1], h.retract],
        },
        PMove::Line {
            to: p0,
            f: feed.1,
            phase: Phase::Plunge,
        },
    ];
    mv.extend(cuts);
    let pl = pts[pts.len() - 1];
    mv.push(PMove::Line {
        to: [pl[0], pl[1], h.retract],
        f: feed.0,
        phase: Phase::Link,
    });
    mv.push(PMove::Rapid {
        to: [pl[0], pl[1], h.clear],
    });
    OpPath {
        tool: tidx,
        start: [p0[0], p0[1], h.clear],
        moves: mv,
        rpm: 0.0,
        coolant: forge_post::Coolant::Flood,
    }
}

/// Several cutting polylines as one op, each entered from the retract height.
fn as_paths(sf: &Surfacer, c: Cut, runs: &[Vec<[f64; 3]>]) -> Option<OpPath> {
    let runs: Vec<&Vec<[f64; 3]>> = runs.iter().filter(|r| !r.is_empty()).collect();
    if runs.is_empty() {
        return None;
    }
    // every run's cutting moves on all cores (in order): a run's fit is its own
    let mut cuts = forge_math::par::map(runs.len(), |k| sf.cut_moves(runs[k], c.feed.0)).into_iter();
    let mut p = as_path_cuts(c, runs[0], cuts.next().expect("a run"));
    for r in &runs[1..] {
        let q = as_path_cuts(c, r, cuts.next().expect("a run"));
        // drop the previous run's final rapid to clear: link at the retract height instead
        p.moves.pop();
        p.moves.extend(q.moves);
    }
    Some(p)
}

/// The rows of a raster over an xy box: along the direction at `angle_deg`, `stepover` apart,
/// zig-zag, each joined to the next along the box's edge.
pub fn raster(area: [f64; 4], stepover: f64, angle_deg: f64) -> Result<Vec<[f64; 2]>, SurfError> {
    if stepover.is_nan() || stepover <= 0.0 {
        return Err(SurfError::Bad("stepover"));
    }
    let (s, c) = forge_math::dmath::sin_cos(angle_deg.to_radians());
    let d = [c, s];
    let n = [-s, c];
    let corners = [
        [area[0], area[1]],
        [area[2], area[1]],
        [area[2], area[3]],
        [area[0], area[3]],
    ];
    let (mut u0, mut u1, mut v0, mut v1) =
        (f64::INFINITY, f64::NEG_INFINITY, f64::INFINITY, f64::NEG_INFINITY);
    for p in corners {
        let u = p[0] * d[0] + p[1] * d[1];
        let v = p[0] * n[0] + p[1] * n[1];
        u0 = u0.min(u);
        u1 = u1.max(u);
        v0 = v0.min(v);
        v1 = v1.max(v);
    }
    let rows = (((v1 - v0) / stepover - 1e-9).ceil().max(0.0) as usize) + 1;
    let mut out = Vec::new();
    for k in 0..rows {
        let v = if rows == 1 {
            0.5 * (v0 + v1)
        } else {
            v0 + (v1 - v0) * k as f64 / (rows - 1) as f64
        };
        let (ua, ub) = if k % 2 == 0 { (u0, u1) } else { (u1, u0) };
        out.push([ua * d[0] + v * n[0], ua * d[1] + v * n[1]]);
        out.push([ub * d[0] + v * n[0], ub * d[1] + v * n[1]]);
    }
    // keep within the box where the rotation's rounding strays
    for p in out.iter_mut() {
        p[0] = p[0]
            .max(area[0].min(area[2]) - 1e-9 * (1.0 + area[0].abs()))
            .min(area[2].max(area[0]) + 1e-9 * (1.0 + area[2].abs()));
        p[1] = p[1]
            .max(area[1].min(area[3]) - 1e-9 * (1.0 + area[1].abs()))
            .min(area[3].max(area[1]) + 1e-9 * (1.0 + area[3].abs()));
    }
    Ok(out)
}

/// Parallel (raster) finishing over `area` (x0, y0, x1, y1: tool centres), rows `stepover`
/// apart along `angle_deg`, samples at most `step` apart along them.
pub fn parallel(
    sf: &Surfacer,
    c: Cut,
    area: [f64; 4],
    stepover: f64,
    angle_deg: f64,
    step: f64,
) -> Result<OpPath, OpError> {
    let rows = raster(area, stepover, angle_deg)?;
    // each row and the link after it dropped on its own (on all cores), joined in order
    let n = rows.len() / 2;
    let parts: Vec<Result<Vec<[f64; 3]>, SurfError>> = forge_math::par::map(n, |k| {
        let mut pl = vec![rows[2 * k], rows[2 * k + 1]];
        if 2 * k + 2 < rows.len() {
            pl.push(rows[2 * k + 2]);
        }
        sf.drop_polyline(&pl, step)
    });
    let mut pts: Vec<[f64; 3]> = Vec::new();
    for part in parts {
        let mut part = part?;
        if !pts.is_empty() {
            // the next row starts where this link ended
            part.remove(0);
        }
        pts.extend(part);
    }
    Ok(as_path(sf, c, &pts))
}

/// A certified push-cutter along a fibre at tool-tip height z: on the segment a → b (xy), the
/// first s where the column at height z is proven to meet the part (CL.lo > z), bracketed to
/// `res` in xy length by bisection after samples at most `step` apart: Some((s_free, s_hit)), the
/// last sample proven free (CL.hi ≤ z) before it and the first proven blocked. None when no sample
/// is proven blocked.
pub fn push(sf: &Surfacer, a: [f64; 2], b: [f64; 2], z: f64, step: f64) -> Option<(f64, f64)> {
    let len = ((b[0] - a[0]).ipow(2) + (b[1] - a[1]).ipow(2)).sqrt();
    let n = ((len / step).ceil() as usize).max(1);
    let at = |t: f64| [a[0] + t * (b[0] - a[0]), a[1] + t * (b[1] - a[1])];
    let mut free = None;
    for k in 0..=n {
        let t = k as f64 / n as f64;
        let p = at(t);
        let c = sf.cl_vs(p[0], p[1], z);
        if c.lo > z {
            let mut lo = free?;
            let mut hi = t;
            while (hi - lo) * len > sf.res {
                let m = 0.5 * (lo + hi);
                let pm = at(m);
                let cm = sf.cl_vs(pm[0], pm[1], z);
                if cm.lo > z {
                    hi = m;
                } else if cm.hi <= z {
                    lo = m;
                } else {
                    // within the drop's resolution of z: call it blocked (the free side stays proven)
                    hi = m;
                }
            }
            return Some((lo, hi));
        }
        if c.hi <= z {
            free = Some(t);
        }
    }
    None
}

/// The tool-centre grid of CL heights over an area at spacing h: `cl[iy * nx + ix]` the
/// certified upper bound at (x0 + ix h, y0 + iy h).
pub struct ClGrid {
    pub x0: f64,
    pub y0: f64,
    pub h: f64,
    pub nx: usize,
    pub ny: usize,
    pub hi: Vec<f64>,
    pub lo: Vec<f64>,
}

impl ClGrid {
    pub fn new(sf: &Surfacer, area: [f64; 4], h: f64) -> Result<ClGrid, SurfError> {
        if h.is_nan() || h <= 0.0 {
            return Err(SurfError::Bad("grid"));
        }
        let nx = (((area[2] - area[0]) / h).ceil() as usize).max(1) + 1;
        let ny = (((area[3] - area[1]) / h).ceil() as usize).max(1) + 1;
        let rows: Vec<Vec<Cl>> = forge_math::par::map(ny, |iy| {
            (0..nx)
                .map(|ix| sf.cl(area[0] + ix as f64 * h, area[1] + iy as f64 * h))
                .collect()
        });
        let mut hi = Vec::with_capacity(nx * ny);
        let mut lo = Vec::with_capacity(nx * ny);
        for r in rows {
            for c in r {
                hi.push(c.hi);
                lo.push(c.lo);
            }
        }
        Ok(ClGrid {
            x0: area[0],
            y0: area[1],
            h,
            nx,
            ny,
            hi,
            lo,
        })
    }

    pub fn at(&self, ix: usize, iy: usize) -> [f64; 2] {
        [self.x0 + ix as f64 * self.h, self.y0 + iy as f64 * self.h]
    }
}

/// Waterline (constant-z) finishing: at each height, the closed contours where the column's CL
/// crosses z, traced by marching squares over a CL grid at spacing `h`, each crossing found by
/// the push-cutter's bisection, then dropped as a constant-z path (each move's gap proven by the
/// generator, split where not).
pub fn waterline(sf: &Surfacer, c: Cut, area: [f64; 4], zs: &[f64], h: f64) -> Result<OpPath, OpError> {
    let g = ClGrid::new(sf, area, h)?;
    // every loop of every level traced (`trace`), kept in order
    let mut jobs: Vec<(f64, Contour)> = Vec::new();
    for &z in zs {
        for lp in contours(&g, z) {
            jobs.push((z, lp));
        }
    }
    let runs: Vec<Vec<[f64; 3]>> = trace(sf, &jobs, h, 0.25 * sf.tol)?
        .into_iter()
        .filter(|r| !r.is_empty())
        .collect();
    as_paths(sf, c, &runs).ok_or(OpError::ToolTooBig {
        tool_d: 2.0 * sf.check.r,
        why: "no waterline at these heights".into(),
    })
}

/// Contours traced at their levels: each loop's vertices pushed to the free side of their grid
/// edges, then each piece between consecutive vertices refined (`level_refine`, proven at
/// tol/2), closed. A run per job, in order (empty: a loop of fewer than three vertices). The
/// vertices, then the pieces, are made on all cores (forge_math::par) as flat lists over every
/// loop, so a few long loops do not leave cores idle.
fn trace(sf: &Surfacer, jobs: &[(f64, Contour)], h: f64, fit: f64) -> Result<Vec<Vec<[f64; 3]>>, SurfError> {
    // each vertex: the crossing on its grid edge, bisected to the free side
    let edges: Vec<(usize, usize)> = jobs
        .iter()
        .enumerate()
        .flat_map(|(j, (_, lp))| (0..lp.len()).map(move |e| (j, e)))
        .collect();
    let verts: Vec<[f64; 3]> = forge_math::par::map(edges.len(), |i| {
        let (j, e) = edges[i];
        let (z, lp) = &jobs[j];
        let (a, b) = lp[e];
        let p = match push(sf, a, b, *z, h) {
            Some((s, _)) => [a[0] + s * (b[0] - a[0]), a[1] + s * (b[1] - a[1])],
            None => a,
        };
        [p[0], p[1], *z]
    });
    // each loop's vertices, closed (a loop of fewer than three is dropped)
    let mut loops: Vec<Vec<[f64; 3]>> = Vec::with_capacity(jobs.len());
    let mut k = 0;
    for (_, lp) in jobs {
        let mut pts = verts[k..k + lp.len()].to_vec();
        k += lp.len();
        if pts.len() >= 3 {
            let first = pts[0];
            pts.push(first);
        } else {
            pts.clear();
        }
        loops.push(pts);
    }
    // each piece refined from its start (the vertex before it: a refinement ends at its end)
    let pieces: Vec<(usize, usize)> = loops
        .iter()
        .enumerate()
        .flat_map(|(j, pts)| (1..pts.len()).map(move |i| (j, i)))
        .collect();
    let refined: Vec<Result<Vec<[f64; 3]>, SurfError>> = forge_math::par::map(pieces.len(), |i| {
        let (j, k) = pieces[i];
        let mut out = Vec::new();
        level_refine(sf, loops[j][k - 1], loops[j][k], fit, 0, &mut out)?;
        Ok(out)
    });
    let mut runs: Vec<Vec<[f64; 3]>> = Vec::with_capacity(loops.len());
    let mut refined = refined.into_iter();
    for pts in &loops {
        if pts.is_empty() {
            runs.push(Vec::new());
            continue;
        }
        let mut run = vec![pts[0]];
        for _ in 1..pts.len() {
            run.extend(refined.next().expect("a piece per pair")?);
        }
        runs.push(run);
    }
    Ok(runs)
}

/// A traced contour: its grid edges as (free node, blocked node).
type Contour = Vec<([f64; 2], [f64; 2])>;

/// A constant-z piece proven at tol/2, else split at its middle pushed out to the free side
/// (along the piece's normal, toward lower CL); also split where that middle strays more than
/// `fit` from the chord (the path's fit to the contour; its safety is the tol/2 proof).
fn level_refine(
    sf: &Surfacer,
    a: [f64; 3],
    b: [f64; 3],
    fit: f64,
    depth: usize,
    out: &mut Vec<[f64; 3]>,
) -> Result<(), SurfError> {
    let len = ((b[0] - a[0]).ipow(2) + (b[1] - a[1]).ipow(2)).sqrt();
    // the middle pushed out to the free side's boundary (along the piece's normal, toward lower
    // CL): split there when the boundary strays from the chord, before any proof is tried
    let mid = |sf: &Surfacer| -> [f64; 3] {
        let m = [0.5 * (a[0] + b[0]), 0.5 * (a[1] + b[1])];
        let n = [-(b[1] - a[1]) / len, (b[0] - a[0]) / len];
        let e = 0.25 * len;
        let c1 = sf.cl(m[0] + e * n[0], m[1] + e * n[1]).hi;
        let c2 = sf.cl(m[0] - e * n[0], m[1] - e * n[1]).hi;
        let dir = if c1 <= c2 { n } else { [-n[0], -n[1]] };
        let far = [m[0] + len * dir[0], m[1] + len * dir[1]];
        let p = match push(sf, far, m, a[2], 0.25 * len) {
            Some((s, _)) => [far[0] + s * (m[0] - far[0]), far[1] + s * (m[1] - far[1])],
            None => m,
        };
        [p[0], p[1], a[2]]
    };
    if len > sf.tol && depth < 24 {
        let mm = mid(sf);
        let off = ((mm[0] - 0.5 * (a[0] + b[0])).ipow(2) + (mm[1] - 0.5 * (a[1] + b[1])).ipow(2)).sqrt();
        if off > fit {
            level_refine(sf, a, mm, fit, depth + 1, out)?;
            return level_refine(sf, mm, b, fit, depth + 1, out);
        }
    }
    if let Gap::Clear { .. } = sf.gap(a, b, -0.5 * sf.tol) {
        out.push(b);
        return Ok(());
    }
    if len <= sf.res || depth >= 24 {
        return Err(SurfError::Stuck { at: b, len });
    }
    let mm = mid(sf);
    level_refine(sf, a, mm, fit, depth + 1, out)?;
    level_refine(sf, mm, b, fit, depth + 1, out)
}

/// Marching squares on the grid at level z: closed loops of grid edges (each edge from a node
/// with CL ≤ z, free, to one with CL > z, blocked), in order around each blocked component,
/// free side on the right. Ambiguous saddles are split so blocked cells connect.
fn contours(g: &ClGrid, z: f64) -> Vec<Vec<([f64; 2], [f64; 2])>> {
    contours_closed(g, z).into_iter().map(|(lp, _)| lp).collect()
}

/// `contours`, each loop with whether it closed (one reaching the grid's edge does not).
fn contours_closed(g: &ClGrid, z: f64) -> Vec<(Contour, bool)> {
    let (nx, ny) = (g.nx, g.ny);
    let blocked = |ix: usize, iy: usize| g.hi[iy * nx + ix] > z;
    // directed segments between edge midpoints, keyed by edge id; an edge id is
    // (node a, node b) with a < b in index order
    let node = |ix: usize, iy: usize| iy * nx + ix;
    let mut next: std::collections::BTreeMap<(usize, usize), (usize, usize)> =
        std::collections::BTreeMap::new();
    let ekey = |a: usize, b: usize| if a < b { (a, b) } else { (b, a) };
    for iy in 0..ny.saturating_sub(1) {
        for ix in 0..nx.saturating_sub(1) {
            // corners counter-clockwise: 0 (ix,iy) 1 (ix+1,iy) 2 (ix+1,iy+1) 3 (ix,iy+1)
            let cs = [
                node(ix, iy),
                node(ix + 1, iy),
                node(ix + 1, iy + 1),
                node(ix, iy + 1),
            ];
            let bs = [
                blocked(ix, iy),
                blocked(ix + 1, iy),
                blocked(ix + 1, iy + 1),
                blocked(ix, iy + 1),
            ];
            // the cell's crossing edges in counter-clockwise order; each entering (free→blocked
            // going ccw) pairs with the next leaving one
            let mut cross: Vec<(usize, bool)> = Vec::new();
            for k in 0..4 {
                let (a, b) = (bs[k], bs[(k + 1) % 4]);
                if a != b {
                    cross.push((k, !a && b));
                }
            }
            // pair them so the blocked side is on the left of each segment: from an edge where
            // going ccw enters blocked, to the next edge (ccw) where it leaves
            let m = cross.len();
            for i in 0..m {
                let (k, enters) = cross[i];
                if !enters {
                    continue;
                }
                // the next leaving edge ccw (saddles: blocked corners connect through the cell)
                let mut j = (i + 1) % m;
                while cross[j].1 {
                    j = (j + 1) % m;
                }
                let (k2, _) = cross[j];
                let e1 = ekey(cs[k], cs[(k + 1) % 4]);
                let e2 = ekey(cs[k2], cs[(k2 + 1) % 4]);
                next.insert(e1, e2);
            }
        }
    }
    // the edge's two nodes as (free, blocked) points
    let pt = |n: usize| [g.x0 + (n % nx) as f64 * g.h, g.y0 + (n / nx) as f64 * g.h];
    let fb = |e: (usize, usize)| {
        let (a, b) = e;
        let ab = g.hi[a] > z;
        if ab { (pt(b), pt(a)) } else { (pt(a), pt(b)) }
    };
    let mut loops = Vec::new();
    while let Some((&start, _)) = next.iter().next() {
        let mut lp = Vec::new();
        let mut e = start;
        let mut closed = false;
        loop {
            lp.push(fb(e));
            let Some(n) = next.remove(&e) else {
                break;
            };
            e = n;
            if e == start {
                closed = true;
                break;
            }
        }
        next.remove(&start);
        loops.push((lp, closed));
    }
    loops
}

// pencil, rest and scallop finishing live in forge-cam-3d (pencil.rs, rest.rs, geodesic.rs),
// on this module's Surfacer through its DropCutter adapter (surfdrop.rs).

/// The in-process stock as a height map: cell (ix, iy) is the square [x0 + ix h, + h] ×
/// [y0 + iy h, + h]; `top` is at or above the material's highest point in it, `bottom` the
/// stock's floor. Cutting lowers a cell only to a height every point of the cell is proven cut
/// down to, so the map always contains the true stock.
#[derive(Clone, Debug, PartialEq)]
pub struct ZMap {
    pub x0: f64,
    pub y0: f64,
    pub h: f64,
    pub nx: usize,
    pub ny: usize,
    pub bottom: f64,
    pub top: Vec<f64>,
}

impl ZMap {
    /// A box of stock, cells `h` wide.
    pub fn new(min: [f64; 3], max: [f64; 3], h: f64) -> ZMap {
        let nx = (((max[0] - min[0]) / h).ceil() as usize).max(1);
        let ny = (((max[1] - min[1]) / h).ceil() as usize).max(1);
        ZMap {
            x0: min[0],
            y0: min[1],
            h,
            nx,
            ny,
            bottom: min[2],
            top: vec![max[2]; nx * ny],
        }
    }

    fn cell(&self, ix: usize, iy: usize) -> [Ival; 2] {
        let x = Ival::pt(self.x0).add(Ival::pt(ix as f64).mul(Ival::pt(self.h)));
        let y = Ival::pt(self.y0).add(Ival::pt(iy as f64).mul(Ival::pt(self.h)));
        [
            Ival {
                lo: x.lo,
                hi: x.add(Ival::pt(self.h)).hi,
            },
            Ival {
                lo: y.lo,
                hi: y.add(Ival::pt(self.h)).hi,
            },
        ]
    }

    /// Cuts the map with a tool (its cutter's column) along a straight move a → b: a cell is
    /// lowered to an upper bound of the tool's bottom over it when every point of the cell is
    /// proven within the column's reach at the instant nearest to it (its foot on the move), the
    /// bound being that instant's tip height plus the profile at the farthest such reach.
    pub fn cut(&mut self, col: &Column, a: [f64; 3], b: [f64; 3]) {
        let r = col.r;
        let (xa, xb) = (a[0].min(b[0]) - r, a[0].max(b[0]) + r);
        let (ya, yb) = (a[1].min(b[1]) - r, a[1].max(b[1]) + r);
        let ix0 = (((xa - self.x0) / self.h).floor().max(0.0)) as usize;
        let iy0 = (((ya - self.y0) / self.h).floor().max(0.0)) as usize;
        let ix1 = ((((xb - self.x0) / self.h).ceil()).max(0.0) as usize).min(self.nx);
        let iy1 = ((((yb - self.y0) / self.h).ceil()).max(0.0) as usize).min(self.ny);
        let (dx, dy) = (
            Ival::pt(b[0]).sub(Ival::pt(a[0])),
            Ival::pt(b[1]).sub(Ival::pt(a[1])),
        );
        let dd = dx.sqr().add(dy.sqr());
        for iy in iy0..iy1 {
            for ix in ix0..ix1 {
                let [cx, cy] = self.cell(ix, iy);
                // the farthest the cell's points are from the move's xy path: each corner's
                // distance to the segment (the cell is convex and the distance to a segment is
                // convex, so its maximum over the cell is at a corner)
                let mut far = Ival::pt(0.0);
                let mut tz = Ival::pt(f64::NEG_INFINITY);
                for (px, py) in [(cx.lo, cy.lo), (cx.hi, cy.lo), (cx.hi, cy.hi), (cx.lo, cy.hi)] {
                    let rx = Ival::pt(px).sub(Ival::pt(a[0]));
                    let ry = Ival::pt(py).sub(Ival::pt(a[1]));
                    let (d, s) = if dd.hi == 0.0 {
                        (rx.sqr().add(ry.sqr()).sqrt(), Ival::pt(0.0))
                    } else {
                        let t = rx.mul(dx).add(ry.mul(dy)).div(dd);
                        let t = Ival {
                            lo: t.lo.clamp(0.0, 1.0),
                            hi: t.hi.clamp(0.0, 1.0),
                        };
                        let ex = rx.sub(t.mul(dx));
                        let ey = ry.sub(t.mul(dy));
                        (ex.sqr().add(ey.sqr()).sqrt(), t)
                    };
                    far = far.max(d);
                    // the tip's height at the feet of the cell's points: a hull over the corners'
                    // feet holds every point's foot (the foot is monotone along the move)
                    let z = Ival::pt(a[2]).add(s.mul(Ival::pt(b[2]).sub(Ival::pt(a[2]))));
                    tz = if tz.lo == f64::NEG_INFINITY { z } else { tz.hull(z) };
                }
                if far.hi.is_nan() || far.hi > r {
                    continue;
                }
                let Some(bz) = col.b(Ival { lo: 0.0, hi: far.hi }) else {
                    continue;
                };
                let floor = tz.add(Ival::pt(bz.hi)).hi;
                let k = iy * self.nx + ix;
                if floor < self.top[k] {
                    self.top[k] = floor.max(self.bottom);
                }
            }
        }
    }

    /// Cuts the map with every cutting move of a path.
    pub fn cut_path(&mut self, col: &Column, p: &OpPath) {
        let mut at = p.start;
        for m in &p.moves {
            match *m {
                PMove::Rapid { to } => at = to,
                PMove::Line { to, .. } => {
                    self.cut(col, at, to);
                    at = to;
                }
                PMove::Arc { to, .. } => at = to,
                PMove::Cycle { holes, clear, .. } => at = [holes[0], holes[1], clear],
                // a probe cuts nothing
                PMove::Probe { to, back, .. } => {
                    if !back {
                        at = to
                    }
                }
            }
        }
    }

    /// The map as the checker's faces: each cell's top, and the walls where a cell stands above
    /// its neighbour (or the map's edge).
    pub fn faces(&self, id0: u32) -> Vec<Face> {
        let mut out = Vec::new();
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
        let mut id = id0;
        let mut mk = |o: [f64; 3], u: [f64; 3], v: [f64; 3], w: f64, hh: f64, out: &mut Vec<Face>| {
            if w > 0.0 && hh > 0.0 {
                out.push(Face::new(
                    Surf::Plane { o, u, v },
                    Ival::new(0.0, w),
                    Ival::new(0.0, hh),
                    Some(rect(w, hh)),
                    1e-9,
                    id,
                ));
                id += 1;
            }
        };
        for iy in 0..self.ny {
            for ix in 0..self.nx {
                let k = iy * self.nx + ix;
                let t = self.top[k];
                if t <= self.bottom {
                    continue;
                }
                let x = self.x0 + ix as f64 * self.h;
                let y = self.y0 + iy as f64 * self.h;
                let h = self.h;
                mk([x, y, t], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0], h, h, &mut out);
                // walls down to the neighbour's top (or the floor at the edge)
                let nb = |jx: i64, jy: i64| -> f64 {
                    if jx < 0 || jy < 0 || jx >= self.nx as i64 || jy >= self.ny as i64 {
                        self.bottom
                    } else {
                        self.top[jy as usize * self.nx + jx as usize].max(self.bottom)
                    }
                };
                let (ixs, iys) = (ix as i64, iy as i64);
                let w = nb(ixs - 1, iys);
                if w < t {
                    mk([x, y, w], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0], h, t - w, &mut out);
                }
                let w = nb(ixs + 1, iys);
                if w < t {
                    mk(
                        [x + h, y, w],
                        [0.0, 1.0, 0.0],
                        [0.0, 0.0, 1.0],
                        h,
                        t - w,
                        &mut out,
                    );
                }
                let w = nb(ixs, iys - 1);
                if w < t {
                    mk([x, y, w], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0], h, t - w, &mut out);
                }
                let w = nb(ixs, iys + 1);
                if w < t {
                    mk(
                        [x, y + h, w],
                        [1.0, 0.0, 0.0],
                        [0.0, 0.0, 1.0],
                        h,
                        t - w,
                        &mut out,
                    );
                }
            }
        }
        out
    }
}

/// Z-level roughing: at each level from `top` down to `bottom` (at most `down` apart), the tool
/// centres the generating column leaves free at that height (CL ≤ z on a grid at spacing h, the
/// blocked nodes' cells grown by one cell), cleared by contour-parallel passes `stepover` apart
/// along the free region's boundary loops. Offset clearing, not adaptive.
#[allow(clippy::too_many_arguments)]
pub fn zlevel(
    sf: &Surfacer,
    c: Cut,
    area: [f64; 4],
    top: f64,
    bottom: f64,
    down: f64,
    stepover: f64,
    h: f64,
) -> Result<OpPath, OpError> {
    zlevel_voids(sf, c, area, top, bottom, down, stepover, h).map(|x| x.0)
}

/// Each level's blocked tool-centre region bounded by its traced contours (`trace`: vertices on
/// the free side of the CL = z crossing to within res, pieces proven at tol/2), each loop turned
/// so the blocked side is on its left. None for a level where a contour reaches the grid's
/// edge or traces to fewer than three vertices, or where every node is blocked (no contour at
/// all): that level takes the grid's cells.
fn traced_blocked(
    sf: &Surfacer,
    g: &ClGrid,
    zs: &[f64],
    h: f64,
) -> Result<Vec<Option<forge_cam_geom::region::Region>>, OpError> {
    use forge_cam_geom::region::{Loop, Region, Seg, p2};
    let mut jobs: Vec<(f64, Contour)> = Vec::new();
    let mut of: Vec<Vec<usize>> = Vec::with_capacity(zs.len());
    let mut ok = vec![true; zs.len()];
    for (li, &z) in zs.iter().enumerate() {
        let cs = contours_closed(g, z);
        // no contour: every node on one side. All free is an empty blocked region; all blocked
        // (the level under the part's floor, or the whole area over it) is the grid's cells,
        // every one blocked. A node decides which.
        let all_blocked = cs.is_empty() && g.hi.first().is_some_and(|&h| h > z);
        if all_blocked || cs.iter().any(|(_, closed)| !closed) {
            ok[li] = false;
            of.push(Vec::new());
            continue;
        }
        let mut idx = Vec::new();
        for (lp, _) in cs {
            idx.push(jobs.len());
            jobs.push((z, lp));
        }
        of.push(idx);
    }
    // roughing: fitted to a quarter of the leave (or of tol), not of tol alone
    let runs = trace(sf, &jobs, h, 0.25 * sf.tol.max(sf.leave))?;
    let mut out = Vec::with_capacity(zs.len());
    for li in 0..zs.len() {
        if !ok[li] {
            out.push(None);
            continue;
        }
        let mut loops = Vec::new();
        let mut good = true;
        for &j in &of[li] {
            let run = &runs[j];
            let mut segs = Vec::new();
            for w in run.windows(2) {
                if w[0][0] != w[1][0] || w[0][1] != w[1][1] {
                    segs.push(Seg::Line {
                        a: p2(w[0][0], w[0][1]),
                        b: p2(w[1][0], w[1][1]),
                    });
                }
            }
            if segs.len() < 3 {
                good = false;
                break;
            }
            // (traced with the free side on the left: the blocked region's loops run the other way)
            loops.push(Loop { segs }.reversed());
        }
        out.push(if good { Some(Region { loops }) } else { None });
    }
    Ok(out)
}

/// The tool-centre region blocked at level z on the CL grid: every cell with a corner not proven
/// free, grown by a cell, saddles closed, as loops of cell sides (a staircase inside the truly
/// blocked region's complement: conservative by up to two cells).
fn grid_blocked(g: &ClGrid, z: f64) -> forge_cam_geom::region::Region {
    use forge_cam_geom::region::{Loop, Region, Seg, p2};
    // blocked cells: a cell any of whose corners is not proven free
    let (cx, cy) = (g.nx - 1, g.ny - 1);
    let mut blk = vec![false; cx * cy];
    for iy in 0..cy {
        for ix in 0..cx {
            let k = |x: usize, y: usize| g.hi[y * g.nx + x] > z;
            blk[iy * cx + ix] = k(ix, iy) || k(ix + 1, iy) || k(ix, iy + 1) || k(ix + 1, iy + 1);
        }
    }
    // grown by a cell, and saddles closed, so the boundary is a set of simple loops
    let mut grown = blk.clone();
    for iy in 0..cy {
        for ix in 0..cx {
            if !blk[iy * cx + ix] {
                continue;
            }
            for dy in -1i64..=1 {
                for dx in -1i64..=1 {
                    let (x, y) = (ix as i64 + dx, iy as i64 + dy);
                    if x >= 0 && y >= 0 && x < cx as i64 && y < cy as i64 {
                        grown[y as usize * cx + x as usize] = true;
                    }
                }
            }
        }
    }
    loop {
        let mut changed = false;
        for iy in 0..cy.saturating_sub(1) {
            for ix in 0..cx.saturating_sub(1) {
                let a = grown[iy * cx + ix];
                let b = grown[iy * cx + ix + 1];
                let c2 = grown[(iy + 1) * cx + ix];
                let d = grown[(iy + 1) * cx + ix + 1];
                if (a && d && !b && !c2) || (b && c2 && !a && !d) {
                    grown[iy * cx + ix] = true;
                    grown[iy * cx + ix + 1] = true;
                    grown[(iy + 1) * cx + ix] = true;
                    grown[(iy + 1) * cx + ix + 1] = true;
                    changed = true;
                }
            }
        }
        if !changed {
            break;
        }
    }
    // the blocked cells' union as loops: every cell side between blocked and free (or the
    // area's edge is free: the area is the tool centres' bound) as a directed edge with
    // the blocked cell on its left, chained
    let corner = |ix: usize, iy: usize| (ix, iy);
    let mut edges: std::collections::BTreeMap<(usize, usize), (usize, usize)> =
        std::collections::BTreeMap::new();
    let b = |ix: i64, iy: i64| {
        ix >= 0 && iy >= 0 && ix < cx as i64 && iy < cy as i64 && grown[iy as usize * cx + ix as usize]
    };
    for iy in 0..cy as i64 {
        for ix in 0..cx as i64 {
            if !b(ix, iy) {
                continue;
            }
            let (x, y) = (ix as usize, iy as usize);
            if !b(ix, iy - 1) {
                edges.insert(corner(x, y), corner(x + 1, y));
            }
            if !b(ix + 1, iy) {
                edges.insert(corner(x + 1, y), corner(x + 1, y + 1));
            }
            if !b(ix, iy + 1) {
                edges.insert(corner(x + 1, y + 1), corner(x, y + 1));
            }
            if !b(ix - 1, iy) {
                edges.insert(corner(x, y + 1), corner(x, y));
            }
        }
    }
    let pt = |c: (usize, usize)| p2(g.x0 + c.0 as f64 * g.h, g.y0 + c.1 as f64 * g.h);
    let mut blocked = Region { loops: Vec::new() };
    while let Some((&s, _)) = edges.iter().next() {
        let mut cs = vec![s];
        let mut e = s;
        while let Some(n) = edges.remove(&e) {
            if n == s {
                break;
            }
            cs.push(n);
            e = n;
        }
        // merge collinear runs
        let mut keep = Vec::new();
        let m = cs.len();
        for i in 0..m {
            let (p, q, r) = (cs[(i + m - 1) % m], cs[i], cs[(i + 1) % m]);
            let d1 = (q.0 as i64 - p.0 as i64, q.1 as i64 - p.1 as i64);
            let d2 = (r.0 as i64 - q.0 as i64, r.1 as i64 - q.1 as i64);
            if d1.0 * d2.1 - d1.1 * d2.0 != 0 {
                keep.push(q);
            }
        }
        let n = keep.len();
        if n < 4 {
            continue;
        }
        blocked.loops.push(Loop {
            segs: (0..n)
                .map(|i| Seg::Line {
                    a: pt(keep[i]),
                    b: pt(keep[(i + 1) % n]),
                })
                .collect(),
        });
    }
    blocked
}

/// The part's bands above a height where every face reaching above it is a prism (a vertical
/// wall or a level flat): for each band between consecutive face heights, (its bottom, its top,
/// the section there). None when such a face is neither, or a section is refused.
fn prism_bands(faces: &[Face], above: f64) -> Option<Vec<(f64, f64, forge_cam_geom::region::Region)>> {
    use forge_cam_geom::slab::Prism;
    // the faces' own heights (their boxes are widened by mu)
    let mut hs: Vec<f64> = Vec::new();
    for f in faces {
        // a face wholly below the lowest level is no part of any band
        if f.bbox[2].hi <= above {
            continue;
        }
        let pair = match &f.prism {
            Some(Prism::Wall { z0, z1, .. }) => [*z0, *z1],
            Some(Prism::Flat { z, .. }) => [*z, *z],
            None => return None,
        };
        for h in pair {
            if h > above {
                hs.push(h);
            }
        }
    }
    hs.sort_by(|a, b| a.total_cmp(b));
    hs.dedup_by(|a, b| (*a - *b).abs() <= 1e-6);
    let mut out = Vec::new();
    let mut lo = above;
    for &hi in &hs {
        // (a band thinner than the section's own tolerance holds no section of its own)
        if hi - lo > 1e-4 {
            let sec = crate::section::section(faces, 0.5 * (lo + hi), 1e-5).ok()?;
            out.push((lo, hi, sec));
        }
        lo = hi;
    }
    Some(out)
}

/// The tool-centre region blocked at a level (material above `z`): the union of the sections of
/// the bands reaching above z, grown by the column's radius `r` (exact for a flat end: a point of
/// material above z within r of the axis lifts it; conservative for other profiles).
fn exact_blocked(
    bands: &[(f64, f64, forge_cam_geom::region::Region)],
    z: f64,
    r: f64,
) -> Result<forge_cam_geom::region::Region, OpError> {
    use forge_cam_geom::boolean::{Op, boolean, region_of};
    use forge_cam_geom::offset::offset;
    use forge_cam_geom::region::Region;
    let err = |e: String| OpError::Region(e);
    let mut acc: Option<Region> = None;
    for (_, hi, sec) in bands {
        if *hi <= z || sec.loops.is_empty() {
            continue;
        }
        acc = Some(match acc {
            None => sec.clone(),
            Some(a) => region_of(&boolean(&a, sec, Op::Union).map_err(|e| err(format!("{e:?}")))?),
        });
    }
    match acc {
        None => Ok(Region { loops: Vec::new() }),
        Some(a) => {
            let (o, _) = offset(&a, -r).map_err(|e| err(format!("{e:?}")))?;
            Ok(region_of(&o))
        }
    }
}

/// `zlevel`, and what each level provably cleared, for the in-process stock: where the cutter
/// has a flat bottom of radius rf ≥ stepover, the level's free tool-centre region C grown by rf,
/// down to the level (the passes, k·stepover apart, cover it: passes_cover).
#[allow(clippy::too_many_arguments)]
pub fn zlevel_voids(
    sf: &Surfacer,
    c: Cut,
    area: [f64; 4],
    top: f64,
    bottom: f64,
    down: f64,
    stepover: f64,
    h: f64,
) -> Result<(OpPath, Vec<(forge_cam_geom::region::Region, f64)>), OpError> {
    use forge_cam_geom::boolean::{Op, boolean, region_of};
    use forge_cam_geom::offset::offset;
    use forge_cam_geom::region::{Loop, Region, Seg, p2};
    // passes k·stepover apart cover the free region's opening only for stepover ≤ the tool's
    // radius (passes_cover, verify/forge-cam Pocket.lean)
    if !(stepover > 0.0 && stepover <= sf.check.r && down > 0.0) {
        return Err(SurfError::Bad("stepover").into());
    }
    // the part's material above each level exactly, where its faces are prisms (each band
    // between face heights one section); else the CL grid's cells
    let bands = prism_bands(sf.faces, bottom - sf.leave);
    // off it, the contours are traced with the tool grown 2·tol more: each traced piece then
    // has that much room to be proven at tol/2 (a contour exactly at the tool's tangency to a
    // curved face, its rim on a fillet, leaves the proof none), for at most that much left
    let wide;
    let sg: &Surfacer = if bands.is_some() {
        sf
    } else {
        wide = Surfacer::new(sf.faces, &sf.cutter, sf.leave + 2.0 * sf.tol, sf.tol, sf.floor)?;
        &wide
    };
    let g = if bands.is_some() {
        None
    } else {
        Some(ClGrid::new(sg, area, h)?)
    };
    let mut runs: Vec<([f64; 3], Vec<PMove>)> = Vec::new();
    let mut voids = Vec::new();
    // the cutter's flat bottom: its first profile piece, if level
    let rf = match sf.check.segs[0] {
        drop::CSeg::Line { a, b } if a[1] == b[1] => b[0],
        _ => 0.0,
    };
    // the levels, and the part's own top within them (its highest CL), so the stock above the
    // part's top is taken down to it
    let mut zs = crate::ops::levels(top, bottom, down);
    let peak = match (&g, &bands) {
        (Some(g), _) => g.hi.iter().cloned().fold(f64::NEG_INFINITY, f64::max),
        (None, Some(b)) => b.iter().map(|x| x.1).fold(f64::NEG_INFINITY, f64::max) + sf.leave,
        (None, None) => f64::NEG_INFINITY,
    };
    if peak > bottom && peak < top && !zs.iter().any(|&z| (z - peak).abs() <= sf.tol) {
        zs.push(peak);
        zs.sort_by(|a, b| b.total_cmp(a));
    }
    // off the prism route: each level's blocked region bounded by its traced contours (the
    // waterline's, to within res of the CL = z contour on the free side), where they close
    let traced = match &g {
        Some(g) => traced_blocked(sg, g, &zs, h)?,
        None => Vec::new(),
    };
    // each level on its own (its blocked region, free region, void and passes depend on no other
    // level's): on all cores (forge_math::par), then taken in order as one pass would (the
    // voids' merging of equal neighbours, the runs, and the first error in that order)
    type Level = Option<(
        Option<forge_cam_geom::region::Region>,
        Vec<([f64; 3], Vec<PMove>)>,
    )>;
    let levels: Vec<Result<Level, OpError>> = forge_math::par::map(zs.len(), |li| {
        let z = zs[li];
        let mut lvoid: Option<forge_cam_geom::region::Region> = None;
        let mut lruns: Vec<([f64; 3], Vec<PMove>)> = Vec::new();
        let mut blocked = match (&bands, &g) {
            (Some(b), _) => exact_blocked(b, z - sf.leave, sf.make.r)?,
            (None, Some(g)) => match &traced[li] {
                Some(r) => r.clone(),
                None => grid_blocked(g, z),
            },
            (None, None) => Region { loops: Vec::new() },
        };
        let outer = Region {
            loops: vec![Loop {
                segs: vec![
                    Seg::Line {
                        a: p2(area[0], area[1]),
                        b: p2(area[2], area[1]),
                    },
                    Seg::Line {
                        a: p2(area[2], area[1]),
                        b: p2(area[2], area[3]),
                    },
                    Seg::Line {
                        a: p2(area[2], area[3]),
                        b: p2(area[0], area[3]),
                    },
                    Seg::Line {
                        a: p2(area[0], area[3]),
                        b: p2(area[0], area[1]),
                    },
                ],
            }],
        };
        // (traced loops that meet each other, where two blocked parts nearly touch, are not a
        // region the boolean takes: that level falls back to the grid's cells)
        let free = if blocked.loops.is_empty() {
            outer
        } else {
            let d = match boolean(&outer, &blocked, Op::Diff) {
                Ok(d) => d,
                Err(_) if bands.is_none() && g.is_some() && traced[li].is_some() => {
                    blocked = grid_blocked(g.as_ref().expect("the grid"), z);
                    if blocked.loops.is_empty() {
                        Vec::new()
                    } else {
                        boolean(&outer, &blocked, Op::Diff).map_err(|e| OpError::Region(format!("{e:?}")))?
                    }
                }
                Err(e) => return Err(OpError::Region(format!("{e:?}"))),
            };
            if blocked.loops.is_empty() {
                outer
            } else {
                region_of(&d)
            }
        };
        if free.loops.is_empty() {
            return Ok(None);
        }
        if rf > 0.0
            && stepover <= rf
            && let Ok((v, _)) = offset(&free, -rf)
        {
            lvoid = Some(region_of(&v));
        }
        // passes: the free region's boundary, then its offsets inward by k·stepover
        let mut k = 0usize;
        loop {
            let loops: Vec<Vec<Seg>> = if k == 0 {
                free.loops.iter().map(|l| l.segs.clone()).collect()
            } else {
                let (o, _) =
                    offset(&free, k as f64 * stepover).map_err(|e| OpError::Region(format!("{e:?}")))?;
                o.into_iter()
                    .filter(|l| !(l.segs.len() == 1 && matches!(l.segs[0], Seg::Line { a, b } if a == b)))
                    .map(|l| l.segs)
                    .collect()
            };
            if loops.is_empty() {
                break;
            }
            for l in loops {
                // the loop as it is, arcs as arcs (the stock's void rests on the exact loops)
                let st = l[0].start();
                let mut mv = Vec::new();
                for sg in &l {
                    match *sg {
                        Seg::Line { b, .. } => mv.push(PMove::Line {
                            to: [b.x, b.y, z],
                            f: c.feed.0,
                            phase: Phase::Cut,
                        }),
                        Seg::Arc { b, c: ctr, ccw, .. } => mv.push(PMove::Arc {
                            to: [b.x, b.y, z],
                            c: [ctr.x, ctr.y],
                            cw: !ccw,
                            f: c.feed.0,
                        }),
                    }
                }
                lruns.push(([st.x, st.y, z], mv));
            }
            k += 1;
            if k > 10_000 {
                return Err(OpError::Region("too many passes".into()));
            }
        }
        Ok(Some((lvoid, lruns)))
    });
    for (li, lv) in levels.into_iter().enumerate() {
        let Some((v, lr)) = lv? else {
            continue;
        };
        let z = zs[li];
        if let Some(v) = v {
            // the same region as the level above's: it is cleared down to this level, which
            // holds the higher one's void (V above z ⊇ V above the higher floor); the stock then
            // takes one void, not a run of equal ones (equal boundaries are an exact boolean's
            // costliest case)
            match voids.last_mut() {
                Some((last, f)) if *last == v && z <= *f => *f = z,
                _ => voids.push((v, z)),
            }
        }
        runs.extend(lr);
    }
    if runs.is_empty() {
        return Err(OpError::ToolTooBig {
            tool_d: 2.0 * sf.check.r,
            why: "nothing to rough between these heights".into(),
        });
    }
    // each loop entered from the retract height, left back up to it
    let h = c.h;
    let s0 = runs[0].0;
    let mut mv = Vec::new();
    for (st, ms) in runs {
        mv.push(PMove::Rapid {
            to: [st[0], st[1], h.retract],
        });
        mv.push(PMove::Line {
            to: st,
            f: c.feed.1,
            phase: Phase::Plunge,
        });
        let end = match ms.last() {
            Some(PMove::Line { to, .. }) | Some(PMove::Arc { to, .. }) => *to,
            _ => st,
        };
        mv.extend(ms);
        mv.push(PMove::Line {
            to: [end[0], end[1], h.retract],
            f: c.feed.0,
            phase: Phase::Link,
        });
    }
    mv.push(PMove::Rapid {
        to: [s0[0], s0[1], h.clear],
    });
    let p = OpPath {
        tool: c.tidx,
        start: [s0[0], s0[1], h.clear],
        moves: mv,
        rpm: 0.0,
        coolant: forge_post::Coolant::Flood,
    };
    Ok((p, voids))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn raster_covers_the_box() {
        let r = raster([0.0, 0.0, 10.0, 4.0], 1.0, 0.0).unwrap();
        assert_eq!(r.len(), 10);
        assert_eq!(r[0], [0.0, 0.0]);
        assert_eq!(r[8], [0.0, 4.0]);
        assert_eq!(r[9], [10.0, 4.0]);
    }
}
