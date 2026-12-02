//! A setup's pose of the part: a quarter-turn rotation, a signed permutation of the axes with
//! determinant +1 (24 of them), taking the part's frame to the setup's (research/cam/gaps-plan.md
//! 1a, side-face setups). Applied to a point it only moves and negates coordinates, so it is exact:
//! a clearance shown in the setup's frame is the same clearance in the part's
//! (verify/forge-cam Pose.lean).

use forge_cam_geom::region::{Loop, P2, Region, Seg, p2};

/// Rows of the rotation: setup coordinate i = Σ r[i][j] · part coordinate j.
pub type Rot = [[i8; 3]; 3];

pub const IDENTITY: Rot = [[1, 0, 0], [0, 1, 0], [0, 0, 1]];

/// The rotation applied to a point or a direction (exact: each coordinate is one of the
/// part's, negated or not).
pub fn apply(r: &Rot, v: [f64; 3]) -> [f64; 3] {
    let row = |i: usize| -> f64 {
        let mut s = 0.0;
        for (j, &k) in r[i].iter().enumerate() {
            match k {
                1 => s = v[j],
                -1 => s = -v[j],
                _ => {}
            }
        }
        s
    };
    [row(0), row(1), row(2)]
}

/// `a` after `b`.
pub fn compose(a: &Rot, b: &Rot) -> Rot {
    let mut out = [[0i8; 3]; 3];
    for (i, row) in out.iter_mut().enumerate() {
        for (j, x) in row.iter_mut().enumerate() {
            *x = (0..3).map(|k| a[i][k] * b[k][j]).sum();
        }
    }
    out
}

/// The inverse (the transpose).
pub fn inverse(r: &Rot) -> Rot {
    let mut out = [[0i8; 3]; 3];
    for (i, row) in r.iter().enumerate() {
        for (j, &x) in row.iter().enumerate() {
            out[j][i] = x;
        }
    }
    out
}

/// Whether `r` is a signed permutation with determinant +1.
pub fn is_rotation(r: &Rot) -> bool {
    let perm = (0..3)
        .all(|i| r[i].iter().filter(|&&x| x != 0).count() == 1 && r[i].iter().all(|&x| x.abs() <= 1))
        && (0..3).all(|j| (0..3).filter(|&i| r[i][j] != 0).count() == 1);
    let det = r[0][0] as i32 * (r[1][1] as i32 * r[2][2] as i32 - r[1][2] as i32 * r[2][1] as i32)
        - r[0][1] as i32 * (r[1][0] as i32 * r[2][2] as i32 - r[1][2] as i32 * r[2][0] as i32)
        + r[0][2] as i32 * (r[1][0] as i32 * r[2][1] as i32 - r[1][1] as i32 * r[2][0] as i32);
    perm && det == 1
}

/// The axis word (`+x`, `-y`, ..) as its unit direction.
pub fn axis(word: &str) -> Option<[i8; 3]> {
    Some(match word {
        "+x" | "x" => [1, 0, 0],
        "-x" => [-1, 0, 0],
        "+y" | "y" => [0, 1, 0],
        "-y" => [0, -1, 0],
        "+z" | "z" => [0, 0, 1],
        "-z" => [0, 0, -1],
        _ => return None,
    })
}

/// The pose whose up (setup +z) is the part's direction `up`, turned `quarters` quarter turns
/// about it (counter-clockwise seen from above). With no turn, the setup's +x is the part's +x
/// where `up` is not along x, else the part's +y.
pub fn from_up(up: [i8; 3], quarters: i32) -> Rot {
    // the setup's x and z in part coordinates; y = z × x
    let x0: [i8; 3] = if up[0] != 0 { [0, 1, 0] } else { [1, 0, 0] };
    let z = up;
    let cross = |a: [i8; 3], b: [i8; 3]| -> [i8; 3] {
        [
            a[1] * b[2] - a[2] * b[1],
            a[2] * b[0] - a[0] * b[2],
            a[0] * b[1] - a[1] * b[0],
        ]
    };
    let mut x = x0;
    let mut y = cross(z, x);
    for _ in 0..quarters.rem_euclid(4) {
        // a quarter turn about z, counter-clockwise: the new x is the old y
        let nx = y;
        y = cross(z, nx);
        x = nx;
    }
    // rows: the setup's axes in part coordinates
    [x, y, z]
}

/// A region moved by the rotation's xy part, for a rotation that keeps z or reverses it (`r[2]`
/// is ±z): its loops reversed where that part mirrors, so the inside stays on the left.
pub fn map_region(r: &Rot, rg: &Region) -> Region {
    let m = |q: P2| {
        let v = apply(r, [q.x, q.y, 0.0]);
        p2(v[0], v[1])
    };
    let mirror = (r[0][0] as i32 * r[1][1] as i32 - r[0][1] as i32 * r[1][0] as i32) < 0;
    Region {
        loops: rg
            .loops
            .iter()
            .map(|l| {
                let segs: Vec<Seg> = l
                    .segs
                    .iter()
                    .map(|s| match *s {
                        Seg::Line { a, b } => Seg::Line { a: m(a), b: m(b) },
                        Seg::Arc { a, b, c, ccw } => Seg::Arc {
                            a: m(a),
                            b: m(b),
                            c: m(c),
                            ccw: ccw != mirror,
                        },
                    })
                    .collect();
                let lp = Loop { segs };
                if mirror { lp.reversed() } else { lp }
            })
            .collect(),
    }
}

/// The box of a box rotated.
pub fn map_box(r: &Rot, lo: [f64; 3], hi: [f64; 3]) -> ([f64; 3], [f64; 3]) {
    let (a, b) = (apply(r, lo), apply(r, hi));
    (
        [a[0].min(b[0]), a[1].min(b[1]), a[2].min(b[2])],
        [a[0].max(b[0]), a[1].max(b[1]), a[2].max(b[2])],
    )
}

/// A rotation that is not a quarter turn (a lathe's C angle, a 3+2 tilt): its rows in f64, from
/// `dmath`'s sines and cosines, so a point it moves is rounded. `eps` bounds that rounding, and
/// the faces of a part moved by it carry it in their mu (`grow`): a clearance proven against the
/// computed part by mu more holds against the true one (verify/forge-cam Rotated.lean).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Turn {
    /// Rows: setup coordinate i = Σ m[i][j] · part coordinate j.
    pub m: [[f64; 3]; 3],
}

impl Turn {
    /// `deg` about the part's +z, counter-clockwise seen from +z.
    pub fn about_z(deg: f64) -> Turn {
        // a whole number of quarter turns is exact (as the 24 poses are)
        let q = deg / 90.0;
        let (s, c) = if q == q.round() && q.abs() < 1e15 {
            match (q.round() as i64).rem_euclid(4) {
                0 => (0.0, 1.0),
                1 => (1.0, 0.0),
                2 => (0.0, -1.0),
                _ => (-1.0, 0.0),
            }
        } else {
            forge_math::dmath::sin_cos(deg.to_radians())
        };
        Turn {
            m: [[c, -s, 0.0], [s, c, 0.0], [0.0, 0.0, 1.0]],
        }
    }

    /// A quarter turn as a `Turn` (exact: its entries are 0 and ±1).
    pub fn of(r: &Rot) -> Turn {
        let mut m = [[0.0; 3]; 3];
        for (i, row) in m.iter_mut().enumerate() {
            for (j, x) in row.iter_mut().enumerate() {
                *x = r[i][j] as f64;
            }
        }
        Turn { m }
    }

    /// `self` after `b`.
    pub fn after(&self, b: &Turn) -> Turn {
        let mut m = [[0.0; 3]; 3];
        for (i, row) in m.iter_mut().enumerate() {
            for (j, x) in row.iter_mut().enumerate() {
                *x = (0..3).map(|k| self.m[i][k] * b.m[k][j]).sum();
            }
        }
        Turn { m }
    }

    pub fn apply(&self, v: [f64; 3]) -> [f64; 3] {
        let row = |i: usize| self.m[i][0] * v[0] + self.m[i][1] * v[1] + self.m[i][2] * v[2];
        [row(0), row(1), row(2)]
    }

    /// The inverse, as the transpose (of the computed rows: its own rounding is in `eps`).
    pub fn inverse(&self) -> Turn {
        let mut m = [[0.0; 3]; 3];
        for (i, row) in m.iter_mut().enumerate() {
            for (j, x) in row.iter_mut().enumerate() {
                *x = self.m[j][i];
            }
        }
        Turn { m }
    }

    /// A bound on |computed − true| for a point, or a surface's point, of coordinates within
    /// `reach` of the origin, moved by this turn (and by a copy of the part moved by it, whose
    /// surfaces are given by points and unit directions each moved so).
    ///
    /// Each entry is within 4 ulps of 1 of the true rotation's (the degrees to radians rounds
    /// once, |θ| ≤ 2π·k turns, sin and cos within 1 ulp, two products composed); a row times a
    /// vector rounds by at most 3 ulps of the sum of |terms|. A surface's point is an origin plus
    /// directions scaled by at most `reach` each (at most three of them), so its error is that of
    /// four moved vectors. The bound takes 64 ulps of 1 for each of the 12 entries it can meet,
    /// over 3·reach, and one ulp of reach for the sum: about 3.5e-13 mm for a 1 m part, against
    /// the part's own LINEAR of 1e-5 mm.
    pub fn eps(&self, reach: f64) -> f64 {
        let reach = reach.abs().max(1.0);
        let worst = self.m.iter().flatten().fold(1.0f64, |a, &x| a.max(x.abs()));
        (64.0 * 12.0 * worst * 3.0 + 1.0) * f64::EPSILON * reach
    }

    /// Whether it is a rotation to within its own rounding: rows unit and orthogonal, det +1.
    pub fn is_rotation(&self) -> bool {
        let d = |a: [f64; 3], b: [f64; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
        let t = 1e-12;
        let m = self.m;
        let det = m[0][0] * (m[1][1] * m[2][2] - m[1][2] * m[2][1])
            - m[0][1] * (m[1][0] * m[2][2] - m[1][2] * m[2][0])
            + m[0][2] * (m[1][0] * m[2][1] - m[1][1] * m[2][0]);
        (0..3).all(|i| (d(m[i], m[i]) - 1.0).abs() < t)
            && (d(m[0], m[1]).abs() < t && d(m[0], m[2]).abs() < t && d(m[1], m[2]).abs() < t)
            && (det - 1.0).abs() < t
    }
}

/// The faces of a part moved by a `Turn`, their mu grown by its `eps` over their reach: a
/// clearance proven against them by mu more holds against the part as truly turned.
pub fn grow(faces: &mut [forge_cam_geom::check::Face], t: &Turn) {
    let reach = faces
        .iter()
        .flat_map(|f| f.bbox.iter().map(|b| b.lo.abs().max(b.hi.abs())))
        .fold(0.0f64, f64::max);
    let e = t.eps(3f64.sqrt() * reach);
    for f in faces {
        f.mu += e;
    }
}

/// Faces moved by a `Turn` (a fixture's pieces onto an indexed setup's frame): each surface's
/// origin and directions turned, its mu grown by the turn's eps over the faces' reach. None for
/// a patch face (known by enclosures only: not turned here).
pub fn turn_faces(
    faces: &[forge_cam_geom::check::Face],
    t: &Turn,
) -> Option<Vec<forge_cam_geom::check::Face>> {
    use forge_cam_geom::check::{Face, Surf};
    let reach = faces
        .iter()
        .flat_map(|f| f.bbox.iter().map(|b| b.lo.abs().max(b.hi.abs())))
        .fold(0.0f64, f64::max);
    let e = t.eps(3f64.sqrt() * reach);
    let a = |v: [f64; 3]| t.apply(v);
    faces
        .iter()
        .map(|f| {
            let surf = match f.surf {
                Surf::Plane { o, u, v } => Surf::Plane {
                    o: a(o),
                    u: a(u),
                    v: a(v),
                },
                Surf::Cyl { o, x, y, ax, r } => Surf::Cyl {
                    o: a(o),
                    x: a(x),
                    y: a(y),
                    ax: a(ax),
                    r,
                },
                Surf::Cone { o, x, y, ax, r0, k } => Surf::Cone {
                    o: a(o),
                    x: a(x),
                    y: a(y),
                    ax: a(ax),
                    r0,
                    k,
                },
                Surf::Sphere { o, x, y, ax, r } => Surf::Sphere {
                    o: a(o),
                    x: a(x),
                    y: a(y),
                    ax: a(ax),
                    r,
                },
                Surf::Torus {
                    o,
                    x,
                    y,
                    ax,
                    big,
                    r,
                    cm,
                    sm,
                } => Surf::Torus {
                    o: a(o),
                    x: a(x),
                    y: a(y),
                    ax: a(ax),
                    big,
                    r,
                    cm,
                    sm,
                },
                Surf::Patch => return None,
            };
            Some(Face::new(surf, f.p, f.q, f.trim.clone(), f.mu + e, f.id))
        })
        .collect()
}

/// The faces of a part moved by a `Turn`, each direction of its surface whose components are
/// within 1e-12 of 0 or ±1 snapped to them (a hole turned up the spindle is then exactly
/// vertical, so it is a prism and drilled as one), the face's mu grown by how far that moves
/// any of its points (each snapped vector's change times the most it is scaled by over the
/// face's parameter box): a clearance proven against the snapped face by mu more holds against
/// the face before it.
pub fn snap(faces: &mut [forge_cam_geom::check::Face]) {
    use forge_cam_geom::check::{Face, Surf};
    type V3 = [f64; 3];
    fn sn(v: V3) -> (V3, f64) {
        let mut d = 0.0f64;
        let out = v.map(|x| {
            let y = if x.abs() < 1e-12 {
                0.0
            } else if (x.abs() - 1.0).abs() < 1e-12 {
                x.signum()
            } else {
                x
            };
            d += (y - x).abs();
            y
        });
        (out, d)
    }
    let mag = |i: forge_cam_geom::ival::Ival| i.lo.abs().max(i.hi.abs());
    for f in faces.iter_mut() {
        if f.patch.is_some() {
            continue;
        }
        let (p, q) = (mag(f.p), mag(f.q));
        let (surf, moved) = match f.surf {
            Surf::Plane { o, u, v } => {
                let ((u, du), (v, dv)) = (sn(u), sn(v));
                (Surf::Plane { o, u, v }, du * p + dv * q)
            }
            Surf::Cyl { o, x, y, ax, r } => {
                let ((x, dx), (y, dy), (ax, da)) = (sn(x), sn(y), sn(ax));
                (Surf::Cyl { o, x, y, ax, r }, (dx + dy) * r.abs() + da * q)
            }
            Surf::Cone { o, x, y, ax, r0, k } => {
                let ((x, dx), (y, dy), (ax, da)) = (sn(x), sn(y), sn(ax));
                (
                    Surf::Cone { o, x, y, ax, r0, k },
                    (dx + dy) * (r0.abs() + q * k.abs()) + da * q,
                )
            }
            Surf::Sphere { o, x, y, ax, r } => {
                let ((x, dx), (y, dy), (ax, da)) = (sn(x), sn(y), sn(ax));
                (Surf::Sphere { o, x, y, ax, r }, (dx + dy + da) * r.abs())
            }
            Surf::Torus {
                o,
                x,
                y,
                ax,
                big,
                r,
                cm,
                sm,
            } => {
                let ((x, dx), (y, dy), (ax, da)) = (sn(x), sn(y), sn(ax));
                (
                    Surf::Torus {
                        o,
                        x,
                        y,
                        ax,
                        big,
                        r,
                        cm,
                        sm,
                    },
                    (dx + dy) * (big.abs() + r.abs()) + da * r.abs(),
                )
            }
            Surf::Patch => continue,
        };
        if moved == 0.0 {
            continue;
        }
        // (the change bound, one rounding up)
        let mu = f.mu + moved * (1.0 + 4.0 * f64::EPSILON);
        *f = Face::new(surf, f.p, f.q, f.trim.clone(), mu, f.id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_up_and_turn_is_a_rotation_taking_up_to_z() {
        for w in ["+x", "-x", "+y", "-y", "+z", "-z"] {
            let up = axis(w).unwrap();
            for q in 0..4 {
                let r = from_up(up, q);
                assert!(is_rotation(&r), "{w} {q}: {r:?}");
                let u = apply(&r, [up[0] as f64, up[1] as f64, up[2] as f64]);
                assert_eq!(u, [0.0, 0.0, 1.0], "{w} {q}");
                assert_eq!(compose(&inverse(&r), &r), IDENTITY);
            }
        }
        // the four turns about one up are four different poses
        let all: std::collections::BTreeSet<Rot> = (0..4).map(|q| from_up([0, -1, 0], q)).collect();
        assert_eq!(all.len(), 4);
        assert_eq!(from_up([0, 0, 1], 0), IDENTITY);
    }

    #[test]
    fn a_region_keeps_its_inside_on_the_left() {
        let sq = Region {
            loops: vec![Loop {
                segs: vec![
                    Seg::Line {
                        a: p2(0.0, 0.0),
                        b: p2(2.0, 0.0),
                    },
                    Seg::Line {
                        a: p2(2.0, 0.0),
                        b: p2(2.0, 1.0),
                    },
                    Seg::Line {
                        a: p2(2.0, 1.0),
                        b: p2(0.0, 1.0),
                    },
                    Seg::Line {
                        a: p2(0.0, 1.0),
                        b: p2(0.0, 0.0),
                    },
                ],
            }],
        };
        for q in 0..4 {
            for up in [[0, 0, 1], [0, 0, -1]] {
                let r = from_up(up, q);
                let m = map_region(&r, &sq);
                assert!(crate::leads::area(&m.loops[0].segs) > 0.0, "{up:?} {q}");
            }
        }
    }

    #[test]
    fn a_turn_about_z_is_a_rotation_and_quarter_turns_are_exact() {
        for deg in [0.0, 30.0, 45.0, 90.0, 137.5, -60.0, 359.0] {
            let t = Turn::about_z(deg);
            assert!(t.is_rotation(), "{deg}");
            let back = t.inverse().apply(t.apply([3.0, -4.0, 5.0]));
            let e = t.eps(10.0);
            for (a, b) in back.iter().zip([3.0, -4.0, 5.0]) {
                assert!((a - b).abs() <= 2.0 * e, "{deg}: {back:?}");
            }
        }
        // a quarter turn as a Turn moves points exactly
        let r = from_up([0, -1, 0], 1);
        let t = Turn::of(&r);
        assert_eq!(t.apply([1.5, 2.25, -7.0]), apply(&r, [1.5, 2.25, -7.0]));
        // whole quarter turns about z are exact
        assert_eq!(Turn::about_z(90.0).apply([10.0, 0.0, 0.0]), [0.0, 10.0, 0.0]);
        assert_eq!(Turn::about_z(-180.0).apply([10.0, 2.0, 0.0]), [-10.0, -2.0, 0.0]);
    }

    #[test]
    fn eps_is_far_below_the_part_s_own_tolerance() {
        let t = Turn::about_z(33.0).after(&Turn::of(&from_up([1, 0, 0], 0)));
        assert!(t.is_rotation());
        let e = t.eps(1000.0 * 3f64.sqrt());
        assert!(e > 0.0 && e < 1e-9, "{e}");
    }
}
