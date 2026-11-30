//! Filtered predicates for signed volume and Delaunay tetrahedra.
//! Both filters enclose rounding in coordinate differences as well as products.
//! When the filter cannot certify a sign, evaluate the original input exactly.
use crate::{Point3, Vec3};
use forge_num_core::Dy;

// Every nonzero input in this window is a multiple of 2^-180. Differences of
// inputs are at most 2^129. Even the degree-five permanent (72 monomials)
// remains below 2^653. Intermediate results and the final error threshold
// therefore stay normal or zero: no overflow, and no inexact underflow.
const LOW: f64 = f64::from_bits((1023 - 128) << 52);
const HIGH: f64 = f64::from_bits((1023 + 128) << 52);

fn in_window(p: Point3) -> bool {
    [p.x, p.y, p.z]
        .into_iter()
        .all(|x| x == 0. || (LOW..=HIGH).contains(&x.abs()))
}

fn finite(p: Point3) -> bool {
    p.x.is_finite() && p.y.is_finite() && p.z.is_finite()
}

// Sum the same six monomials both with their signs and with absolute values.
// The second result bounds the absolute sum before cancellation.
fn triple(a: Vec3, b: Vec3, c: Vec3) -> (f64, f64) {
    let (p, q) = (b.y * c.z, b.z * c.y);
    let (r, s) = (b.z * c.x, b.x * c.z);
    let (t, u) = (b.x * c.y, b.y * c.x);
    (
        a.x * (p - q) + a.y * (r - s) + a.z * (t - u),
        a.x.abs() * (p.abs() + q.abs()) + a.y.abs() * (r.abs() + s.abs()) + a.z.abs() * (t.abs() + u.abs()),
    )
}

// For the larger filter, expanding each monomial gives at most 17 accumulated
// rounding factors: 5 coordinate differences, 4 multiplies, 1 cross-product
// subtraction, 2 additions each in the lift and triple, and 3 outer additions.
// With unit roundoff u, absolute error is at most gamma(17)*P, where P is the
// exact absolute monomial sum. Its computed bound is at least (1-u)^17*P.
// 64u exceeds gamma(17)/(1-u)^17, including rounding of the comparison bound.
const ERROR_FACTOR: f64 = 32.0 * f64::EPSILON;

/// Sign of det[b-a, c-a, d-a]. Positive for (origin, X, Y, Z), zero for
/// exact coplanarity. The magnitude is unspecified. Nonfinite input returns NaN.
pub fn orient3d(a: Point3, b: Point3, c: Point3, d: Point3) -> f64 {
    if [a, b, c, d].into_iter().all(in_window) {
        let (det, permanent) = triple(b - a, c - a, d - a);
        if det.abs() > ERROR_FACTOR * permanent {
            return det;
        }
    }
    orient_exact(a, b, c, d)
}

/// Positive when e is inside the sphere through positively oriented a,b,c,d.
/// Reordering the defining points multiplies the sign by the permutation sign.
/// Exact cosphericity gives zero. With coplanar a,b,c,d the lifted determinant
/// is still computed, but does not define a unique sphere. Nonfinite input returns NaN.
pub fn insphere(a: Point3, b: Point3, c: Point3, d: Point3, e: Point3) -> f64 {
    if [a, b, c, d, e].into_iter().all(in_window) {
        let [a, b, c, d] = [a, b, c, d].map(|p| p - e);
        let lift = |v: Vec3| v.dot(v);
        let (bcd, pbcd) = triple(b, c, d);
        let (acd, pacd) = triple(a, c, d);
        let (abd, pabd) = triple(a, b, d);
        let (abc, pabc) = triple(a, b, c);
        let [aa, bb, cc, dd] = [a, b, c, d].map(lift);
        let det = aa * bcd - bb * acd + cc * abd - dd * abc;
        let permanent = aa * pbcd + bb * pacd + cc * pabd + dd * pabc;
        if det.abs() > ERROR_FACTOR * permanent {
            return det;
        }
    }
    insphere_exact(a, b, c, d, e)
}

fn difference(a: Point3, b: &[Dy; 3]) -> [Dy; 3] {
    std::array::from_fn(|k| Dy::from_f64([a.x, a.y, a.z][k]).sub(&b[k]))
}

fn exact_triple(a: &[Dy; 3], b: &[Dy; 3], c: &[Dy; 3]) -> Dy {
    let minor = |i: usize, j: usize| b[i].mul(&c[j]).sub(&b[j].mul(&c[i]));
    a[0].mul(&minor(1, 2))
        .add(&a[1].mul(&minor(2, 0)))
        .add(&a[2].mul(&minor(0, 1)))
}

#[cold]
fn orient_exact(a: Point3, b: Point3, c: Point3, d: Point3) -> f64 {
    if ![a, b, c, d].into_iter().all(finite) {
        return f64::NAN;
    }
    let origin = [a.x, a.y, a.z].map(Dy::from_f64);
    let [b, c, d] = [b, c, d].map(|p| difference(p, &origin));
    exact_triple(&b, &c, &d).signum() as f64
}

#[cold]
fn insphere_exact(a: Point3, b: Point3, c: Point3, d: Point3, e: Point3) -> f64 {
    if ![a, b, c, d, e].into_iter().all(finite) {
        return f64::NAN;
    }
    let origin = [e.x, e.y, e.z].map(Dy::from_f64);
    let [a, b, c, d] = [a, b, c, d].map(|p| difference(p, &origin));
    let lift = |v: &[Dy; 3]| v[0].mul(&v[0]).add(&v[1].mul(&v[1])).add(&v[2].mul(&v[2]));
    lift(&a)
        .mul(&exact_triple(&b, &c, &d))
        .sub(&lift(&b).mul(&exact_triple(&a, &c, &d)))
        .add(&lift(&c).mul(&exact_triple(&a, &b, &d)))
        .sub(&lift(&d).mul(&exact_triple(&a, &b, &c)))
        .signum() as f64
}
