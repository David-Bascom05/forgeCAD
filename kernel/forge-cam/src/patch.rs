//! Procedural faces for the checker (research/cam/gaps-plan.md 1c): the kernel's procedural
//! surfaces (blends, a loft's walls, pipes, NURBS) as `forge_cam_geom::check::Patch`es, known
//! by the boxes `Procedural::bbox` guarantees over parameter boxes; and a patch moved by an
//! exact signed permutation and a shift (a part turned over, a fixture placed), its boxes moved
//! the same way, the shift added outward.
use forge_cam_geom::check::{Patch, PatchRef, V3};
use forge_cam_geom::ival::Ival;
use forge_geom::surface::Proc;
use forge_math::{Box2, Interval, Point2};

/// A procedural surface, enclosed by its own `bbox` (the kernel's guarantee: "a box guaranteed
/// to contain the surface over the parameter box"), widened by an ulp of its size each way.
#[derive(Debug)]
pub struct ProcPatch {
    pub proc_: Proc,
    /// A digest of the surface: its points on a grid of its domain, bit for bit.
    digest: u64,
}

impl ProcPatch {
    pub fn new(proc_: Proc) -> ProcPatch {
        let d = proc_.domain();
        let (u, v) = (d.u, d.v);
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        let mut eat = |x: f64| {
            for b in x.to_bits().to_le_bytes() {
                h ^= b as u64;
                h = h.wrapping_mul(0x0100_0000_01b3);
            }
        };
        eat(proc_.kind().len() as f64);
        for i in 0..5 {
            for j in 0..5 {
                let uu = u.lo + (u.hi - u.lo) * i as f64 / 4.0;
                let vv = v.lo + (v.hi - v.lo) * j as f64 / 4.0;
                let p = proc_.point(Point2::new(uu, vv));
                eat(p.x);
                eat(p.y);
                eat(p.z);
            }
        }
        ProcPatch { proc_, digest: h }
    }
}

impl Patch for ProcPatch {
    fn kind(&self) -> &'static str {
        self.proc_.kind()
    }
    fn enclose(&self, p: Ival, q: Ival) -> [Ival; 3] {
        let b = self
            .proc_
            .bbox(Box2::new(Interval::new(p.lo, p.hi), Interval::new(q.lo, q.hi)));
        let w = |lo: f64, hi: f64| {
            // a box from the kernel's own arithmetic: widened by an ulp of its size each way
            let e = f64::EPSILON * lo.abs().max(hi.abs()).max(1.0);
            Ival::new(lo - e, hi + e)
        };
        [w(b.x.lo, b.x.hi), w(b.y.lo, b.y.hi), w(b.z.lo, b.z.hi)]
    }
    fn point(&self, p: f64, q: f64) -> V3 {
        let x = self.proc_.point(Point2::new(p, q));
        [x.x, x.y, x.z]
    }
    fn digest(&self) -> u64 {
        self.digest
    }
    /// |implicit(x)|: the kernel's implicit is zero on the surface and 1-Lipschitz (its contract,
    /// `Procedural::implicit`), so this is at most the distance to the surface.
    fn dist_lower(&self, x: V3) -> Option<f64> {
        let v = self.proc_.implicit(forge_math::Point3::new(x[0], x[1], x[2]));
        v.is_finite().then(|| v.abs())
    }
    /// The surface's projection of x, its parameters clamped to (p, q).
    fn nearest(&self, x: V3, p: Ival, q: Ival) -> Option<V3> {
        let uv = self.proc_.project(forge_math::Point3::new(x[0], x[1], x[2]));
        if !(uv.x.is_finite() && uv.y.is_finite()) {
            return None;
        }
        let (u, v) = (uv.x.clamp(p.lo, p.hi), uv.y.clamp(q.lo, q.hi));
        Some(self.point(u, v))
    }
}

/// A patch moved: setup coordinate i = sign_i · coordinate perm_i, plus t_i (exact but for the
/// shift, which interval addition rounds outward).
#[derive(Debug)]
pub struct Mapped {
    pub inner: PatchRef,
    pub perm: [(usize, f64); 3],
    pub t: V3,
}

impl Patch for Mapped {
    fn kind(&self) -> &'static str {
        self.inner.0.kind()
    }
    fn enclose(&self, p: Ival, q: Ival) -> [Ival; 3] {
        let b = self.inner.0.enclose(p, q);
        let one = |i: usize| {
            let (k, s) = self.perm[i];
            let v = if s < 0.0 {
                Ival::new(-b[k].hi, -b[k].lo)
            } else {
                b[k]
            };
            v.add(Ival::pt(self.t[i]))
        };
        [one(0), one(1), one(2)]
    }
    fn point(&self, p: f64, q: f64) -> V3 {
        let x = self.inner.0.point(p, q);
        let one = |i: usize| self.perm[i].1 * x[self.perm[i].0] + self.t[i];
        [one(0), one(1), one(2)]
    }
    /// The point moved back (each coordinate's shift taken off, then the permutation undone:
    /// exact but for the subtraction, which `dist_lower` pays for in a few ulps of its size).
    fn dist_lower(&self, x: V3) -> Option<f64> {
        let y = self.back(x);
        let big = x.iter().chain(self.t.iter()).fold(0.0f64, |m, v| m.max(v.abs()));
        let l = self.inner.0.dist_lower(y)?;
        Some((l - 4.0 * f64::EPSILON * big).max(0.0))
    }
    fn nearest(&self, x: V3, p: Ival, q: Ival) -> Option<V3> {
        let y = self.back(x);
        let n = self.inner.0.nearest(y, p, q)?;
        let one = |i: usize| self.perm[i].1 * n[self.perm[i].0] + self.t[i];
        Some([one(0), one(1), one(2)])
    }
    fn digest(&self) -> u64 {
        let mut h = self.inner.0.digest();
        for (k, s) in self.perm {
            h = h.rotate_left(7) ^ (k as u64) ^ s.to_bits();
        }
        for x in self.t {
            h = h.rotate_left(11) ^ x.to_bits();
        }
        h
    }
}

impl Mapped {
    /// A point of the setup's frame back in the patch's: the shift taken off, the permutation
    /// undone.
    fn back(&self, x: V3) -> V3 {
        let mut y = [0.0; 3];
        for ((k, s), (xi, ti)) in self.perm.iter().zip(x.iter().zip(self.t.iter())) {
            y[*k] = s * (xi - ti);
        }
        y
    }
}

/// A patch face moved as `Mapped` does, over the same parameters.
pub fn mapped(
    f: &forge_cam_geom::check::Face,
    perm: [(usize, f64); 3],
    t: V3,
    mu: f64,
    id: u32,
) -> Option<forge_cam_geom::check::Face> {
    let inner = f.patch.clone()?;
    let pr = PatchRef::new(std::sync::Arc::new(Mapped { inner, perm, t }));
    Some(forge_cam_geom::check::Face::new_patch(pr, f.p, f.q, mu, id))
}
