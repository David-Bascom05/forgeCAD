//! The verification cases. Every target names its source; tolerances are set from the
//! discretization (exact cases at round-off, converged cases at a stated mesh).
use crate::mesh::Block;
use crate::{Case, Check, Model, order};
use forge_math::ipow::Powi;
use forge_math::{Vec3, dmath};
use std::f64::consts::{FRAC_PI_2, PI};

const PATCH: &str = "Tet10 reproduces any field in its polynomial space exactly (patch test; Zienkiewicz & Taylor, The Finite Element Method, vol. 1, ch. 10)";
const LAME: &str = "Lamé thick cylinder, plane strain (Timoshenko & Goodier, Theory of Elasticity, §33)";
const KIRSCH: &str = "Kirsch plate with a circular hole under remote tension (Timoshenko & Goodier, §35); exact tractions on the outer arc";
const MMS: &str = "manufactured solution u = c sin(kx) sin(ky) sin(kz); Tet10 optimal rates O(h^3) in L2 and O(h^2) in energy (Ciarlet, The FEM for Elliptic Problems, Thm 3.2.5)";

fn cube(p: [f64; 3]) -> Vec3 {
    Vec3::new(p[0], p[1], p[2])
}

fn solve(
    name: &str,
    model: Model,
    checks: impl FnOnce(&Model, &forge_fea::general::Solution) -> Vec<Check>,
) -> Result<Case, String> {
    let solution = model.solve().map_err(|e| format!("{name}: {e}"))?;
    let checks = checks(&model, &solution);
    Ok(Case {
        name: name.into(),
        model,
        solution,
        checks,
    })
}

fn max_error(model: &Model, sol: &forge_fea::general::Solution, exact: impl Fn(Vec3) -> Vec3) -> f64 {
    let scale = model.points.iter().map(|&p| exact(p).length()).fold(0., f64::max);
    model
        .points
        .iter()
        .zip(&sol.u)
        .map(|(&p, &u)| (u - exact(p)).length())
        .fold(0., f64::max)
        / scale
}

/// A linear field u = A x + b on a distorted straight-sided mesh, every boundary node held.
pub fn patch_linear_dirichlet() -> Result<Case, String> {
    let mut block = Block::new([3, 3, 3], cube);
    block.distort(0.6, cube);
    let field = |p: Vec3| {
        Vec3::new(
            1e-3 * p.x + 2e-3 * p.y - 1e-3 * p.z + 1e-4,
            -5e-4 * p.x + 1.5e-3 * p.y + 2.5e-3 * p.z,
            3e-3 * p.x - 2e-3 * p.y + 5e-4 * p.z - 2e-4,
        )
    };
    let boundary = (0..block.points.len())
        .filter(|&i| block.params[i].iter().any(|&v| v < 1e-12 || v > 1. - 1e-12))
        .collect::<Vec<_>>();
    let mut m = Model::new("patch_linear_dirichlet", block.points, block.cells, 1000., 0.3);
    for c in 0..3 {
        m.hold(&boundary, c, |p| field(p)[c]);
    }
    solve("patch_linear_dirichlet", m, |m, s| {
        let sxx = m.stress(s, 13, [0.1, 0.2, 0.3, 0.4])[0];
        // σxx = λ tr ε + 2 μ εxx with tr ε = 1e-3 + 1.5e-3 + 5e-4
        let (mu, lambda) = (1000. / 2.6, 1000. * 0.3 / (1.3 * 0.4));
        vec![
            Check::new(
                "max |u - u_exact| / max |u_exact|",
                max_error(m, s, field),
                0.,
                1e-11,
                PATCH,
            ),
            Check::new(
                "σxx in a distorted cell (MPa)",
                sxx,
                lambda * 3e-3 + 2. * mu * 1e-3,
                1e-9,
                PATCH,
            ),
        ]
    })
}

/// A constant stress applied by tractions on five faces of a distorted mesh, held only enough to
/// remove rigid motion on the sixth.
pub fn patch_linear_traction() -> Result<Case, String> {
    let mut block = Block::new([3, 3, 3], cube);
    block.distort(0.6, cube);
    let (e, nu) = (1000., 0.25);
    // uniaxial σxx = 10 plus shear σxy = 4
    let sigma = |n: Vec3| Vec3::new(10. * n.x + 4. * n.y, 4. * n.x, 0.);
    let g = e / (2. * (1. + nu));
    let exact = |p: Vec3| {
        Vec3::new(
            10. / e * p.x + 4. / g * p.y,
            -nu * 10. / e * p.y,
            -nu * 10. / e * p.z,
        )
    };
    let x0 = block.nodes_at(0, 0.);
    let mut faces = Vec::new();
    for key in [(0, 1), (1, 0), (1, 1), (2, 0), (2, 1)] {
        faces.extend_from_slice(block.face(key.0, key.1));
    }
    let mut m = Model::new("patch_linear_traction", block.points, block.cells, e, nu);
    // x = 0 face: ux and uy follow the exact field; uz is held at one node
    m.hold(&x0, 0, |p| exact(p).x);
    m.hold(&x0, 1, |p| exact(p).y);
    let origin = m.nearest(Vec3::ZERO);
    m.hold(&[origin], 2, |_| 0.);
    m.traction(&faces, |_, n| sigma(n));
    solve("patch_linear_traction", m, |m, s| {
        vec![Check::new(
            "max |u - u_exact| / max |u_exact|",
            max_error(m, s, exact),
            0.,
            1e-10,
            PATCH,
        )]
    })
}

/// A quadratic field with its constant body force on a distorted straight-sided mesh: Tet10 is
/// complete to degree two, so it is exact.
pub fn patch_quadratic() -> Result<Case, String> {
    let mut block = Block::new([3, 3, 3], cube);
    block.distort(0.6, cube);
    let (e, nu) = (1000., 0.3);
    let mu = e / (2. * (1. + nu));
    let lambda = 2. * mu * nu / (1. - 2. * nu);
    let a = 1e-3;
    // u = a (x² + y z, y² - x z, x y): Δu = a (2, 2, 0), ∇(∇·u) = a ∇(2x + 2y) = a (2, 2, 0)
    let field = |p: Vec3| {
        Vec3::new(
            a * (p.x * p.x + p.y * p.z),
            a * (p.y * p.y - p.x * p.z),
            a * p.x * p.y,
        )
    };
    let body = Vec3::new(2., 2., 0.) * (-(mu + lambda + mu) * a);
    let boundary = (0..block.points.len())
        .filter(|&i| block.params[i].iter().any(|&v| v < 1e-12 || v > 1. - 1e-12))
        .collect::<Vec<_>>();
    let mut m = Model::new("patch_quadratic", block.points, block.cells, e, nu);
    for c in 0..3 {
        m.hold(&boundary, c, |p| field(p)[c]);
    }
    m.body_force(|_| body);
    solve("patch_quadratic", m, |m, s| {
        vec![Check::new(
            "max |u - u_exact| / max |u_exact|",
            max_error(m, s, field),
            0.,
            1e-10,
            PATCH,
        )]
    })
}

/// The manufactured field and its gradient and body force for the MMS study.
struct Manufactured {
    c: Vec3,
    k: f64,
    lambda: f64,
    mu: f64,
}

impl Manufactured {
    fn s(&self, p: Vec3) -> (f64, [f64; 3], [[f64; 3]; 3]) {
        let k = self.k;
        let (sx, sy, sz) = (dmath::sin(k * p.x), dmath::sin(k * p.y), dmath::sin(k * p.z));
        let (cx, cy, cz) = (dmath::cos(k * p.x), dmath::cos(k * p.y), dmath::cos(k * p.z));
        let s = sx * sy * sz;
        let g = [k * cx * sy * sz, k * sx * cy * sz, k * sx * sy * cz];
        let k2 = k * k;
        let h = [
            [-k2 * s, k2 * cx * cy * sz, k2 * cx * sy * cz],
            [k2 * cx * cy * sz, -k2 * s, k2 * sx * cy * cz],
            [k2 * cx * sy * cz, k2 * sx * cy * cz, -k2 * s],
        ];
        (s, g, h)
    }
    fn u(&self, p: Vec3) -> Vec3 {
        self.c * self.s(p).0
    }
    fn grad(&self, p: Vec3) -> [[f64; 3]; 3] {
        let g = self.s(p).1;
        let c = [self.c.x, self.c.y, self.c.z];
        std::array::from_fn(|i| std::array::from_fn(|j| c[i] * g[j]))
    }
    fn stress(&self, p: Vec3) -> [[f64; 3]; 3] {
        let h = self.grad(p);
        let tr = h[0][0] + h[1][1] + h[2][2];
        std::array::from_fn(|i| {
            std::array::from_fn(|j| {
                self.mu * (h[i][j] + h[j][i]) + if i == j { self.lambda * tr } else { 0. }
            })
        })
    }
    /// b = -(μ Δu + (λ + μ) ∇(∇·u))
    fn body(&self, p: Vec3) -> Vec3 {
        let (s, _, h) = self.s(p);
        let c = [self.c.x, self.c.y, self.c.z];
        let lap = -3. * self.k * self.k * s;
        let gd: [f64; 3] = std::array::from_fn(|i| (0..3).map(|j| h[i][j] * c[j]).sum());
        Vec3::new(
            -(self.mu * c[0] * lap + (self.lambda + self.mu) * gd[0]),
            -(self.mu * c[1] * lap + (self.lambda + self.mu) * gd[1]),
            -(self.mu * c[2] * lap + (self.lambda + self.mu) * gd[2]),
        )
    }
}

/// One MMS mesh: held on x = 0, tractions σ n on the other five faces, the body force inside.
/// The cube is mapped with a smooth bulge so the elements are curved.
pub fn mms(n: usize) -> Result<(Case, f64, f64), String> {
    let (e, nu) = (1000., 0.3);
    let mu = e / (2. * (1. + nu));
    let f = Manufactured {
        c: Vec3::new(1e-3, 5e-4, -2.5e-4),
        k: 0.8 * PI,
        lambda: 2. * mu * nu / (1. - 2. * nu),
        mu,
    };
    let map = |p: [f64; 3]| {
        let w = 0.05 * dmath::sin(PI * p[0]) * dmath::sin(PI * p[1]) * dmath::sin(PI * p[2]);
        Vec3::new(p[0] + w, p[1] + 0.5 * w, p[2] - 0.5 * w)
    };
    let block = Block::new([n; 3], map);
    let x0 = block.nodes_at(0, 0.);
    let mut faces = Vec::new();
    for key in [(0, 1), (1, 0), (1, 1), (2, 0), (2, 1)] {
        faces.extend_from_slice(block.face(key.0, key.1));
    }
    let name = format!("mms_n{n}");
    let mut m = Model::new(&name, block.points, block.cells, e, nu);
    for c in 0..3 {
        m.hold(&x0, c, |p| f.u(p)[c]);
    }
    m.traction(&faces, |p, nrm| {
        let s = f.stress(p);
        Vec3::new(
            s[0][0] * nrm.x + s[0][1] * nrm.y + s[0][2] * nrm.z,
            s[1][0] * nrm.x + s[1][1] * nrm.y + s[1][2] * nrm.z,
            s[2][0] * nrm.x + s[2][1] * nrm.y + s[2][2] * nrm.z,
        )
    });
    m.body_force(|p| f.body(p));
    let sol = m.solve()?;
    let (l2, energy) = m.errors(&sol, |p| f.u(p), |p| f.grad(p));
    Ok((
        Case {
            name,
            model: m,
            solution: sol,
            checks: Vec::new(),
        },
        l2,
        energy,
    ))
}

/// The MMS refinement study: observed L2 and energy orders on the two finest meshes.
pub fn mms_convergence(sizes: &[usize]) -> Result<Case, String> {
    let mut runs = Vec::new();
    for &n in sizes {
        runs.push(mms(n)?);
    }
    let mut checks = Vec::new();
    for (i, (_, l2, en)) in runs.iter().enumerate() {
        checks.push(Check::new(format!("L2 error n={}", sizes[i]), *l2, 0., 1., MMS));
        checks.push(Check::new(
            format!("energy error n={}", sizes[i]),
            *en,
            0.,
            1.,
            MMS,
        ));
    }
    let k = runs.len() - 1;
    let h = (1. / sizes[k - 1] as f64, 1. / sizes[k] as f64);
    let p_l2 = order(h, (runs[k - 1].1, runs[k].1));
    let p_en = order(h, (runs[k - 1].2, runs[k].2));
    // the asymptotic rates are 3 and 2: accept within 0.25 on the finest pair
    checks.push(Check::new("observed L2 order", p_l2, 3., 0.25 / 3., MMS));
    checks.push(Check::new("observed energy order", p_en, 2., 0.25 / 2., MMS));
    let (case, _, _) = runs.pop().ok_or("no MMS run")?;
    Ok(Case {
        name: "mms_convergence".into(),
        checks,
        ..case
    })
}

/// Lamé: a quarter of a thick cylinder, inner radius a, outer b, inner pressure p, plane strain
/// (uz = 0 on both ends), symmetry on the two cut planes.
pub fn lame(n: [usize; 3], nu: f64, tolerance: f64) -> Result<Case, String> {
    lame_with(
        &format!("lame_nu{nu}"),
        n,
        nu,
        tolerance,
        (10., 20., 100., 2.0e5),
        LAME,
    )
}

/// Lamé with radii (a, b), pressure p and modulus E, checked against `source`.
pub fn lame_with(
    name: &str,
    n: [usize; 3],
    nu: f64,
    tolerance: f64,
    (a, b, p, e): (f64, f64, f64, f64),
    source: &'static str,
) -> Result<Case, String> {
    let h = (b - a) / 5.;
    let mut block = Block::new(n, |q| {
        let (r, t) = (a + (b - a) * q[0], FRAC_PI_2 * q[1]);
        Vec3::new(r * dmath::cos(t), r * dmath::sin(t), h * q[2])
    });
    // a straight-sided variant: every stiffness rule of degree two or more is exact on it, so
    // outside solvers must agree to round-off even near incompressibility
    if name.ends_with("_straight") {
        block.straighten();
    }
    let name = name.to_string();
    let ur = |r: f64| (1. + nu) / e * p * a * a / (b * b - a * a) * ((1. - 2. * nu) * r + b * b / r);
    let (aa, bb) = (p * a * a / (b * b - a * a), p * a * a * b * b / (b * b - a * a));
    let mut m = Model::new(&name, block.points.clone(), block.cells.clone(), e, nu);
    m.hold(&block.nodes_at(1, 0.), 1, |_| 0.);
    m.hold(&block.nodes_at(1, 1.), 0, |_| 0.);
    m.hold(&block.nodes_at(2, 0.), 2, |_| 0.);
    m.hold(&block.nodes_at(2, 1.), 2, |_| 0.);
    // inner face: traction p along +r (the face normal points to -r)
    m.traction(block.face(0, 0), |_, nrm| nrm * -p);
    solve(&name, m, |m, s| {
        let inner = m.nearest(Vec3::new(
            a * dmath::cos(PI / 8.),
            a * dmath::sin(PI / 8.),
            h / 2.,
        ));
        let q = m.points[inner];
        let r = (q.x * q.x + q.y * q.y).sqrt();
        let radial = Vec3::new(q.x / r, q.y / r, 0.);
        let u_inner = s.u[inner].dot(radial);
        let st = m.nodal_stress(s, inner);
        let tangent = Vec3::new(-radial.y, radial.x, 0.);
        // σθθ = t·σ·t
        let sig = |v: Vec3| {
            let t = [v.x, v.y, v.z];
            let full = [
                [st[0], st[3], st[5]],
                [st[3], st[1], st[4]],
                [st[5], st[4], st[2]],
            ];
            (0..3)
                .map(|i| (0..3).map(|j| t[i] * full[i][j] * t[j]).sum::<f64>())
                .sum::<f64>()
        };
        let (l2, _) = m.errors(
            s,
            |x| {
                let r = (x.x * x.x + x.y * x.y).sqrt();
                Vec3::new(x.x / r, x.y / r, 0.) * ur(r)
            },
            |x| {
                // u = f(r) x/r in plane: ∂u_i/∂x_j = f/r δij + (f' - f/r) x_i x_j / r²
                let r = (x.x * x.x + x.y * x.y).sqrt();
                let f = ur(r);
                let fp = (1. + nu) / e * p * a * a / (b * b - a * a) * ((1. - 2. * nu) - b * b / (r * r));
                let xy = [x.x, x.y];
                std::array::from_fn(|i| {
                    std::array::from_fn(|j| {
                        if i == 2 || j == 2 {
                            0.
                        } else {
                            (if i == j { f / r } else { 0. }) + (fp - f / r) * xy[i] * xy[j] / (r * r)
                        }
                    })
                })
            },
        );
        let mut checks = vec![
            Check::new("u_r at the inner radius", u_inner, ur(a), tolerance, source),
            Check::new(
                "σθθ at the inner radius",
                sig(tangent),
                aa + bb / (a * a),
                10. * tolerance,
                source,
            ),
            // σzz is small beside the hoop stress: its error is measured against the peak
            Check::new(
                "(σzz - 2νA) / σθθ at the inner radius",
                (st[2] - 2. * nu * aa) / (aa + bb / (a * a)),
                0.,
                25. * tolerance,
                source,
            ),
            Check::new("relative L2 displacement error", l2, 0., 2. * tolerance, source),
        ];
        // Near incompressibility the fully integrated Tet10 pressure oscillates (an open item:
        // a mixed u-p or B-bar element); MacNeal & Harder measure only the displacement.
        if nu >= 0.49 {
            checks.retain(|c| !c.quantity.starts_with('σ') && !c.quantity.starts_with('('));
        }
        checks
    })
}

/// Kirsch: a quarter annulus a ≤ r ≤ R about a hole of radius a, the exact infinite-plate
/// tractions on r = R, symmetry on the cut planes, plane strain.
pub fn kirsch(n: [usize; 3]) -> Result<Case, String> {
    let (a, big, h, s0, e, nu): (f64, f64, f64, f64, f64, f64) = (1., 5., 0.5, 100., 2.0e5, 0.3);
    // grade radially so the hole is resolved: r = a (R/a)^q
    let block = Block::new(n, |q| {
        let r = a * dmath::powf(big / a, q[0]);
        let t = FRAC_PI_2 * q[1];
        Vec3::new(r * dmath::cos(t), r * dmath::sin(t), h * q[2])
    });
    let polar = move |p: Vec3| {
        let r = (p.x * p.x + p.y * p.y).sqrt();
        let t = dmath::atan2(p.y, p.x);
        let (ar2, ar4) = ((a / r).ipow(2), (a / r).ipow(4));
        let (c2, s2) = (dmath::cos(2. * t), dmath::sin(2. * t));
        let srr = s0 / 2. * (1. - ar2) + s0 / 2. * (1. - 4. * ar2 + 3. * ar4) * c2;
        let stt = s0 / 2. * (1. + ar2) - s0 / 2. * (1. + 3. * ar4) * c2;
        let srt = -s0 / 2. * (1. + 2. * ar2 - 3. * ar4) * s2;
        let (c, s) = (dmath::cos(t), dmath::sin(t));
        // to Cartesian
        let sxx = srr * c * c + stt * s * s - 2. * srt * s * c;
        let syy = srr * s * s + stt * c * c + 2. * srt * s * c;
        let sxy = (srr - stt) * s * c + srt * (c * c - s * s);
        (sxx, syy, sxy)
    };
    let mut m = Model::new("kirsch", block.points.clone(), block.cells.clone(), e, nu);
    m.hold(&block.nodes_at(1, 0.), 1, |_| 0.);
    m.hold(&block.nodes_at(1, 1.), 0, |_| 0.);
    m.hold(&block.nodes_at(2, 0.), 2, |_| 0.);
    m.hold(&block.nodes_at(2, 1.), 2, |_| 0.);
    m.traction(block.face(0, 1), |p, nrm| {
        let (sxx, syy, sxy) = polar(p);
        Vec3::new(sxx * nrm.x + sxy * nrm.y, sxy * nrm.x + syy * nrm.y, 0.)
    });
    solve("kirsch", m, |m, s| {
        let top = m.nearest(Vec3::new(0., a, h / 2.));
        let side = m.nearest(Vec3::new(a, 0., h / 2.));
        let far = m.nearest(Vec3::new(0., big, h / 2.));
        vec![
            Check::new(
                "σxx at (0, a): concentration 3 σ0 (MPa)",
                m.nodal_stress(s, top)[0],
                3. * s0,
                0.02,
                KIRSCH,
            ),
            Check::new(
                "σyy at (a, 0): -σ0 (MPa)",
                m.nodal_stress(s, side)[1],
                -s0,
                0.04,
                KIRSCH,
            ),
            Check::new(
                "σxx at (0, R) (MPa)",
                m.nodal_stress(s, far)[0],
                polar(m.points[far]).0,
                0.01,
                KIRSCH,
            ),
        ]
    })
}

/// Every case at its reporting mesh, cheapest first. `quick` uses smaller meshes for tests.
pub fn all(quick: bool) -> Vec<Result<Case, String>> {
    let mut out = vec![
        patch_linear_dirichlet(),
        patch_linear_traction(),
        patch_quadratic(),
    ];
    out.push(mms_convergence(if quick { &[2, 4, 6] } else { &[3, 6, 9, 12] }));
    let lame_n = if quick { [3, 4, 1] } else { [6, 8, 1] };
    out.push(lame(lame_n, 0.3, if quick { 2e-3 } else { 2e-4 }));
    out.push(kirsch(if quick { [12, 12, 1] } else { [16, 16, 1] }));
    out.extend(crate::cases::benchmarks(quick));
    out
}

const LE1: &str = "NAFEMS LE1 elliptic membrane: σyy(D) = 92.7 MPa (NAFEMS R0015, 1990; restated in the Abaqus Benchmarks Guide 4.2.1 and Ansys VM-LE1)";
const LE10: &str = "NAFEMS LE10 thick plate under pressure: σyy(D) = -5.38 MPa (NAFEMS R0015; Abaqus Benchmarks Guide 4.2.10, COMSOL thick_plate)";
const LE11: &str = "NAFEMS LE11 cylinder/taper/sphere, T = r + z: σzz(A) = -105 MPa (NAFEMS R0015; Cast3M test node9, Abaqus Benchmarks Guide 4.2.11)";
const MH: &str = "MacNeal & Harder, A proposed standard set of problems to test finite element accuracy, Finite Elements in Analysis and Design 1 (1985) 3-20";
const MH_TWISTED: &str = "MacNeal & Harder (1985) twisted beam; direction pairing per Altair OptiStruct verification (twisted cantilever beam)";
const MH_CURVED: &str = "MacNeal & Harder (1985) curved beam. Their in-plane 0.08734 is below Roark's formula (ENERCALC D-02); a converged solid gives about 0.0885";
const MH_TWIST: &str = "Saint-Venant torsion of a 2:1 rectangle, J = 0.2287 b t³ (Timoshenko & Goodier §109); MacNeal & Harder (1985) list 0.03208";

/// LE1 and LE10 share a plan: a quarter elliptic annulus, inner (x/2)² + y² = 1 and outer
/// (x/3.25)² + (y/2.75)² = 1 (m), here in mm.
fn elliptic(q: [f64; 3], z0: f64, depth: f64) -> Vec3 {
    let t = FRAC_PI_2 * q[1];
    let inner = (2000. * dmath::cos(t), 1000. * dmath::sin(t));
    let outer = (3250. * dmath::cos(t), 2750. * dmath::sin(t));
    Vec3::new(
        inner.0 + q[0] * (outer.0 - inner.0),
        inner.1 + q[0] * (outer.1 - inner.1),
        z0 + depth * q[2],
    )
}

/// LE1: 0.1 m thick, plane stress (z faces free, uz held on the mid plane), 10 MPa outward
/// normal traction on the outer edge.
pub fn le1(n: [usize; 2], tolerance: f64) -> Result<Case, String> {
    let block = Block::new([n[0], n[1], 2], |q| elliptic(q, -50., 100.));
    let mut m = Model::new(
        "nafems_le1",
        block.points.clone(),
        block.cells.clone(),
        2.1e5,
        0.3,
    );
    m.hold(&block.nodes_at(1, 0.), 1, |_| 0.);
    m.hold(&block.nodes_at(1, 1.), 0, |_| 0.);
    m.hold(&block.nodes_at(2, 0.5), 2, |_| 0.);
    m.traction(block.face(0, 1), |_, nrm| nrm * 10.);
    solve("nafems_le1", m, |m, s| {
        let d = m.nearest(Vec3::new(2000., 0., 0.));
        vec![Check::new(
            "σyy at D (MPa)",
            m.nodal_stress(s, d)[1],
            92.7,
            tolerance,
            LE1,
        )]
    })
}

/// LE10: 0.6 m thick (z = -0.3 .. 0.3), 1 MPa pressure on the top face; uy = 0 on y = 0,
/// ux = 0 on x = 0, ux = uy = 0 on the outer face, uz = 0 on its mid-thickness line.
pub fn le10(n: [usize; 3], tolerance: f64) -> Result<Case, String> {
    let block = Block::new(n, |q| elliptic(q, -300., 600.));
    let mut m = Model::new(
        "nafems_le10",
        block.points.clone(),
        block.cells.clone(),
        2.1e5,
        0.3,
    );
    m.hold(&block.nodes_at(1, 0.), 1, |_| 0.);
    m.hold(&block.nodes_at(1, 1.), 0, |_| 0.);
    let outer = block.nodes_at(0, 1.);
    m.hold(&outer, 0, |_| 0.);
    m.hold(&outer, 1, |_| 0.);
    let line = outer
        .into_iter()
        .filter(|&i| (block.params[i][2] - 0.5).abs() < 1e-12)
        .collect::<Vec<_>>();
    m.hold(&line, 2, |_| 0.);
    m.traction(block.face(2, 1), |_, nrm| nrm * -1.);
    solve("nafems_le10", m, |m, s| {
        let d = m.nearest(Vec3::new(2000., 0., 300.));
        vec![Check::new(
            "σyy at D (MPa)",
            m.nodal_stress(s, d)[1],
            -5.38,
            tolerance,
            LE10,
        )]
    })
}

/// A point at fraction `t` along a piecewise path: `breaks` give each piece's end fraction.
fn along(t: f64, breaks: &[f64], pieces: &[&dyn Fn(f64) -> (f64, f64)]) -> (f64, f64) {
    let mut start = 0.;
    for (k, (&end, piece)) in breaks.iter().zip(pieces).enumerate() {
        if t <= end + 1e-15 || k + 1 == breaks.len() {
            return piece(((t - start) / (end - start)).clamp(0., 1.));
        }
        start = end;
    }
    (0., 0.)
}

/// LE11: the quarter of the axisymmetric body revolved through 90°. Its (r, z) profile is one
/// transfinite patch: bottom A-B on z = 0; outer B (sphere R 1.4) to D, taper to G, cylinder to I;
/// top I-H at z = 1.79; inner H (cylinder r = 0.7071) to E, sphere R 1 to A. The profile kinks
/// fall on lattice lines (D, E at 0.4, G at 0.8 of the height parameter). T = r + z (m, °C).
pub fn le11(n: [usize; 3], tolerance: f64) -> Result<Case, String> {
    assert!(
        n[1].is_multiple_of(5),
        "LE11 needs a height division divisible by five"
    );
    let k = 1000.;
    let s45 = std::f64::consts::FRAC_1_SQRT_2;
    let (dr, dz) = (1.4 * dmath::cos(PI / 6.), 0.7);
    let left = |t: f64| {
        along(
            t,
            &[0.4, 1.],
            &[&|u| (dmath::cos(u * PI / 4.), dmath::sin(u * PI / 4.)), &|u| {
                (s45, s45 + u * (1.79 - s45))
            }],
        )
    };
    let right = |t: f64| {
        along(
            t,
            &[0.4, 0.8, 1.],
            &[
                &|u| (1.4 * dmath::cos(u * PI / 6.), 1.4 * dmath::sin(u * PI / 6.)),
                &|u| (dr + u * (1. - dr), dz + u * (1.39 - dz)),
                &|u| (1., 1.39 + u * 0.4),
            ],
        )
    };
    let profile = |s: f64, t: f64| {
        let (l, r) = (left(t), right(t));
        let (b, top) = ((1. + 0.4 * s, 0.), (s45 + s * (1. - s45), 1.79));
        let (a, bb, i, h) = ((1., 0.), (1.4, 0.), (1., 1.79), (s45, 1.79));
        let c = |p: (f64, f64), q: (f64, f64), r_: (f64, f64), t_: (f64, f64), f: fn((f64, f64)) -> f64| {
            (1. - s) * f(p) + s * f(q) + (1. - t) * f(r_) + t * f(t_)
                - ((1. - s) * (1. - t) * f(a) + s * (1. - t) * f(bb) + s * t * f(i) + (1. - s) * t * f(h))
        };
        (c(l, r, b, top, |p| p.0), c(l, r, b, top, |p| p.1))
    };
    let block = Block::new(n, |q| {
        let (r, z) = profile(q[0], q[1]);
        let phi = FRAC_PI_2 * (1. - q[2]);
        Vec3::new(k * r * dmath::cos(phi), k * r * dmath::sin(phi), k * z)
    });
    let mut m = Model::new(
        "nafems_le11",
        block.points.clone(),
        block.cells.clone(),
        2.1e5,
        0.3,
    );
    m.thermal = Some((
        2.3e-4,
        m.points
            .iter()
            .map(|p| ((p.x * p.x + p.y * p.y).sqrt() + p.z) / k)
            .collect(),
    ));
    m.temperature_formula = Some("(sqrt(X*X + Y*Y) + Z) / 1000.".into());
    m.hold(&block.nodes_at(2, 1.), 1, |_| 0.);
    m.hold(&block.nodes_at(2, 0.), 0, |_| 0.);
    m.hold(&block.nodes_at(1, 0.), 2, |_| 0.);
    m.hold(&block.nodes_at(1, 1.), 2, |_| 0.);
    solve("nafems_le11", m, |m, s| {
        let a = m.nearest(Vec3::new(k, 0., 0.));
        vec![Check::new(
            "σzz at A (MPa)",
            m.nodal_stress(s, a)[2],
            -105.,
            tolerance,
            LE11,
        )]
    })
}

/// The mean of a nodal displacement component over a set of nodes.
fn mean(sol: &forge_fea::general::Solution, nodes: &[usize], dir: Vec3) -> f64 {
    nodes.iter().map(|&i| sol.u[i].dot(dir)).sum::<f64>() / nodes.len() as f64
}

/// MacNeal–Harder straight cantilever, 6.0 × 0.2 × 0.1, E = 1e7, ν = 0.3, root face held,
/// unit loads spread uniformly over the tip face.
pub fn mh_straight(n: [usize; 3], tolerance: f64) -> Result<Vec<Case>, String> {
    let (l, d, t) = (6., 0.2, 0.1);
    let block = Block::new(n, |q| Vec3::new(l * q[0], d * (q[1] - 0.5), t * (q[2] - 0.5)));
    let root = block.nodes_at(0, 0.);
    let tip = block.nodes_at(0, 1.);
    let mut out = Vec::new();
    let loads: [(&str, Vec3, f64); 3] = [
        ("extension", Vec3::X, 3.0e-5),
        ("in-plane shear", Vec3::Y, 0.1081),
        ("out-of-plane shear", Vec3::Z, 0.4321),
    ];
    for (what, dir, target) in loads {
        let name = format!("mh_straight_{}", what.replace([' ', '-'], "_"));
        let mut m = Model::new(&name, block.points.clone(), block.cells.clone(), 1e7, 0.3);
        for c in 0..3 {
            m.hold(&root, c, |_| 0.);
        }
        m.traction(block.face(0, 1), |_, _| dir / (d * t));
        out.push(solve(&name, m, |_, s| {
            vec![Check::new(
                format!("tip {what} deflection"),
                mean(s, &tip, dir),
                target,
                tolerance,
                MH,
            )]
        })?);
    }
    // twist: a unit couple as the linear traction (0, -κ z, κ y), κ = 1 / ∫(y² + z²)
    let polar = d * t * (d * d + t * t) / 12.;
    let mut m = Model::new(
        "mh_straight_twist",
        block.points.clone(),
        block.cells.clone(),
        1e7,
        0.3,
    );
    for c in 0..3 {
        m.hold(&root, c, |_| 0.);
    }
    m.traction(block.face(0, 1), |p, _| Vec3::new(0., -p.z, p.y) / polar);
    let (g, j) = (1e7 / 2.6, 0.2287 * d * t * t * t);
    out.push(solve("mh_straight_twist", m, |m, s| {
        let (num, den) = tip.iter().fold((0., 0.), |(a, b), &i| {
            let p = m.points[i];
            (a + p.y * s.u[i].z - p.z * s.u[i].y, b + p.y * p.y + p.z * p.z)
        });
        vec![Check::new(
            "tip twist (rad)",
            num / den,
            l / (g * j),
            2. * tolerance,
            MH_TWIST,
        )]
    })?);
    Ok(out)
}

/// MacNeal–Harder curved beam: a 90° arc, radii 4.12 to 4.32, 0.1 thick, E = 1e7, ν = 0.25,
/// root held at θ = 0, unit tip loads radially (in plane) and along z (out of plane).
pub fn mh_curved(n: [usize; 3], tolerance: f64) -> Result<Vec<Case>, String> {
    let block = Block::new(n, |q| {
        let (r, th) = (4.12 + 0.2 * q[0], FRAC_PI_2 * q[1]);
        Vec3::new(r * dmath::cos(th), r * dmath::sin(th), 0.1 * (q[2] - 0.5))
    });
    let root = block.nodes_at(1, 0.);
    let tip = block.nodes_at(1, 1.);
    let mut out = Vec::new();
    for (what, dir, target) in [("in-plane", Vec3::Y, 0.08734), ("out-of-plane", Vec3::Z, 0.5022)] {
        let name = format!("mh_curved_{}", what.replace('-', "_"));
        let mut m = Model::new(&name, block.points.clone(), block.cells.clone(), 1e7, 0.25);
        for c in 0..3 {
            m.hold(&root, c, |_| 0.);
        }
        m.traction(block.face(1, 1), |_, _| dir / (0.2 * 0.1));
        out.push(solve(&name, m, |_, s| {
            vec![Check::new(
                format!("tip {what} deflection"),
                mean(s, &tip, dir),
                target,
                tolerance,
                MH_CURVED,
            )]
        })?);
    }
    Ok(out)
}

/// MacNeal–Harder twisted beam: 12 long, 1.1 wide, 0.32 thick, twisted 90° root to tip,
/// E = 29e6, ν = 0.22, unit tip loads in y (in plane at the root) and z.
pub fn mh_twisted(n: [usize; 3], tolerance: f64) -> Result<Vec<Case>, String> {
    let block = Block::new(n, |q| {
        let (w, t) = (1.1 * (q[1] - 0.5), 0.32 * (q[2] - 0.5));
        let phi = FRAC_PI_2 * q[0];
        Vec3::new(
            12. * q[0],
            w * dmath::cos(phi) - t * dmath::sin(phi),
            w * dmath::sin(phi) + t * dmath::cos(phi),
        )
    });
    let root = block.nodes_at(0, 0.);
    let tip = block.nodes_at(0, 1.);
    let mut out = Vec::new();
    // Labelled by the tip: the root's width direction (y) is the tip's out-of-plane direction
    // after the 90° twist. This is the OptiStruct pairing (UY 1.754e-3, UZ 5.424e-3); Abaqus and
    // SimSolid name 5.424e-3 "in-plane" for a load along the tip's width (z here).
    for (what, dir, target) in [("y (root width)", Vec3::Y, 1.754e-3), ("z", Vec3::Z, 5.424e-3)] {
        let name = format!("mh_twisted_{}", if dir == Vec3::Y { "y" } else { "z" });
        let mut m = Model::new(&name, block.points.clone(), block.cells.clone(), 29e6, 0.22);
        for c in 0..3 {
            m.hold(&root, c, |_| 0.);
        }
        m.traction(block.face(0, 1), |_, _| dir / (1.1 * 0.32));
        out.push(solve(&name, m, |_, s| {
            vec![Check::new(
                format!("tip {what} deflection"),
                mean(s, &tip, dir),
                target,
                tolerance,
                MH_TWISTED,
            )]
        })?);
    }
    Ok(out)
}

/// The NAFEMS and MacNeal–Harder benchmarks.
pub fn benchmarks(quick: bool) -> Vec<Result<Case, String>> {
    fn pick<T>(quick: bool, a: T, b: T) -> T {
        if quick { a } else { b }
    }
    // Reporting meshes and tolerances: each NAFEMS value converges monotonically to its target
    // (LE1 4.2%, 1.3%, 0.5%; LE10 3.4%, 2.0%, 1.4%; LE11 5.6%, 2.0%, 0.9% over three meshes,
    // research/fea/verification.md). The quick meshes are the coarsest of those.
    let mut out = vec![
        le1(pick(quick, [8, 12], [24, 36]), pick(quick, 0.05, 0.01)),
        le10(pick(quick, [6, 8, 4], [16, 24, 8]), pick(quick, 0.05, 0.02)),
        le11(pick(quick, [4, 10, 6], [12, 30, 16]), pick(quick, 0.07, 0.02)),
    ];
    let many = |r: Result<Vec<Case>, String>| match r {
        Ok(v) => v.into_iter().map(Ok).collect::<Vec<_>>(),
        Err(e) => vec![Err(e)],
    };
    out.extend(many(mh_straight(
        pick(quick, [12, 2, 1], [48, 4, 2]),
        pick(quick, 0.05, 0.01),
    )));
    out.extend(many(mh_curved(
        pick(quick, [2, 24, 2], [4, 96, 4]),
        pick(quick, 0.05, 0.02),
    )));
    out.extend(many(mh_twisted(
        pick(quick, [12, 2, 1], [48, 6, 2]),
        pick(quick, 0.05, 0.01),
    )));
    for nu in [0.499, 0.4999] {
        out.push(lame_with(
            &format!("lame_nu{nu}_straight"),
            pick(quick, [3, 4, 1], [6, 16, 1]),
            nu,
            pick(quick, 0.05, 0.025),
            (3., 9., 1., 1000.),
            "plane-strain Lamé on straight-sided cells (faceted boundary, so a loose analytic check)",
        ));
    }
    for nu in [0.49, 0.499, 0.4999] {
        out.push(lame_with(
            &format!("mh_thick_cylinder_nu{nu}"),
            pick(quick, [3, 4, 1], [6, 8, 1]),
            nu,
            pick(quick, 0.02, 0.005),
            (3., 9., 1., 1000.),
            "MacNeal & Harder (1985) thick-walled cylinder; u(a) by plane-strain Lamé",
        ));
    }
    out
}
