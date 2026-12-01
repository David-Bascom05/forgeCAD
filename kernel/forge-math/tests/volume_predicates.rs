//! A homogeneous integer determinant oracle independent of the translated
//! minors used by the production volume predicates.
use forge_math::{
    Point3,
    predicates::{insphere, orient3d},
};

fn power_of_two(exponent: i32) -> f64 {
    f64::from_bits(((exponent + 1023) as u64) << 52)
}

fn sign(x: f64) -> i128 {
    assert!(x.is_finite());
    i128::from(x > 0.) - i128::from(x < 0.)
}

fn determinant<const N: usize>(m: [[i128; N]; N]) -> i128 {
    fn expand<const N: usize>(m: &[[i128; N]; N], cols: &mut [usize; N], k: usize, term: i128) -> i128 {
        if k == N {
            return term;
        }
        let mut sum = 0;
        for i in k..N {
            cols.swap(i, k);
            let next = term * m[k][cols[k]];
            sum += expand(m, cols, k + 1, if i == k { next } else { -next });
            cols.swap(i, k);
        }
        sum
    }
    expand(&m, &mut std::array::from_fn(|i| i), 0, 1)
}

#[test]
fn filtered_and_exact_paths_match_integer_oracle_at_each_scale() {
    let mut rng = 0xB07D_0351_u64;
    let mut coordinate = || {
        rng = rng.wrapping_mul(6364136223846793005).wrapping_add(1);
        i128::from((rng >> 32) % 47) - 23
    };
    for sample in 0..180 {
        let mut points: [[i128; 3]; 5] = std::array::from_fn(|_| std::array::from_fn(|_| coordinate()));
        if sample % 7 == 0 {
            points[3] = points[1];
        }
        if sample % 11 == 0 {
            points[4] = points[0];
        }
        let tetra: [[_; 4]; 4] = std::array::from_fn(|i| {
            let [x, y, z] = points[i];
            [x, y, z, 1]
        });
        let lifted = points.map(|[x, y, z]| [x, y, z, x * x + y * y + z * z, 1]);
        let orientation = (-determinant(tetra)).signum();
        let sphere = (-determinant(lifted)).signum();
        for k in [-1020, -160, -120, -40, 0, 80, 120, 133, 990] {
            let s = power_of_two(k);
            let [a, b, c, d, e] = points.map(|p| {
                let [x, y, z] = p.map(|n| n as f64 * s);
                Point3::new(x, y, z)
            });
            assert_eq!(
                sign(orient3d(a, b, c, d)),
                orientation,
                "sample {sample} scale {k}"
            );
            assert_eq!(sign(insphere(a, b, c, d, e)), sphere, "sample {sample} scale {k}");
        }
    }
}

#[test]
fn cancellation_coplanarity_cosphericity_and_adjacent_doubles() {
    let p = Point3::new;
    let o = Point3::ORIGIN;
    let n = power_of_two(40);
    // The exact 2×2 minor is 1 while both rounded products are identical.
    let a = p(n, n - 1., 0.);
    let b = p(n + 1., n, 0.);
    let c = p(0., 0., 1.);
    assert_eq!(sign(orient3d(o, a, b, c)), 1);
    assert_eq!(sign(orient3d(o, b, a, c)), -1);
    assert_eq!(sign(orient3d(o, a, b, p(3., 2., 0.))), 0);
    let (a, b, c) = (p(1., 0., 0.), p(0., 1., 0.), p(0., 0., 1.));
    for (z, expected) in [(1_f64.next_down(), 1), (1., 0), (1_f64.next_up(), -1)] {
        let q = p(1., 1., z);
        assert_eq!(sign(insphere(o, a, b, c, q)), expected);
        assert_eq!(sign(insphere(a, o, b, c, q)), -expected);
    }
    // These differences all round to identical components when taken from the
    // off-plane vertex; only exact subtraction retains the tiny triangle.
    let h = power_of_two(60);
    assert_eq!(sign(orient3d(p(h, h, h), o, a, b)), -1);
}

#[test]
fn opposing_binary64_extremes_and_duplicate_points() {
    let p = Point3::new;
    let o = Point3::ORIGIN;
    let h = f64::MAX;
    let t = f64::from_bits(1);
    let [a, b, c] = [p(h, 0., 0.), p(0., h, 0.), p(0., 0., h)];
    assert_eq!(sign(orient3d(p(-h, 0., 0.), a, b, c)), 1);
    assert_eq!(sign(orient3d(o, p(t, 0., 0.), p(0., t, 0.), p(0., 0., t))), 1);
    assert_eq!(sign(insphere(o, a, b, c, p(t, 0., 0.))), 1);
    assert_eq!(sign(insphere(o, a, b, c, p(-t, 0., 0.))), -1);
    assert_eq!(sign(insphere(o, a, b, c, p(h, h, h))), 0);
    assert_eq!(sign(insphere(a, a, c, b, p(t, 0., 0.))), 0);
    assert!(orient3d(o, a, b, p(f64::INFINITY, 0., 0.)).is_nan());
    assert!(insphere(o, a, b, c, p(f64::NAN, 0., 0.)).is_nan());
}

#[test]
fn translated_sphere_keeps_exact_ties_and_one_ulp_perturbations() {
    let lattice = [[3, 4, 0], [0, -3, 4], [-4, 0, -3], [4, 3, 0], [0, 4, 3]];
    let orientation = -determinant(std::array::from_fn::<[i128; 4], 4, _>(|i| {
        let [x, y, z] = lattice[i];
        [x, y, z, 1]
    }))
    .signum();
    assert_ne!(orientation, 0);
    for k in [-100, 0, 75] {
        let scale = power_of_two(k);
        for offset in [0., power_of_two(49)] {
            let [a, b, c, d, e] = lattice.map(|p| {
                let [x, y, z] = p.map(|n| (offset + n as f64) * scale);
                Point3::new(x, y, z)
            });
            assert_eq!(sign(orient3d(a, b, c, d)), orientation);
            assert_eq!(sign(insphere(a, b, c, d, e)), 0);
            assert_eq!(
                sign(insphere(a, b, c, d, Point3::new(e.x, e.y, e.z.next_down()))),
                orientation
            );
            assert_eq!(
                sign(insphere(a, b, c, d, Point3::new(e.x, e.y, e.z.next_up()))),
                -orientation
            );
        }
    }
}
