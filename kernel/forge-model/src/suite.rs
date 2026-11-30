//! A set of benchmark parts unlike one another, so no single shape decides
//! what "fast" and "robust" mean, plus a random history generator.

use crate::{
    Coil, CoilSize, Combine, End, Extent, Feature, Head, Hole, Layout, Loft, Part, PathEnds, Row,
    ScrewThread, Source, Sweep, Target, Text, TextOn, Thread, ThreadLength, ThreadOn, ThreadSpec, Turn,
    torture,
};
use forge_font::Seg;
use forge_font::testing::{TestGlyph, build, square_ring};
use forge_geom::Circle;
use forge_math::rng::Rng;
use forge_math::{Frame, Point2, Point3, Vec2, Vec3, dmath};
use forge_ops::{Axis2, ChamferSize, Handed, LoftGuides, LoftKind, PathSeg, Profile, ProfileLoop, Segment};
use forge_topo::Name;

fn frame(o: Point3, z: Vec3, x: Vec3) -> Frame {
    let z = z.normalize().expect("nonzero axis");
    Frame::from_zx(o, z, x).unwrap_or_else(|| Frame::from_z(o, z))
}

fn up(o: Point3) -> Frame {
    Frame::WORLD.with_origin(o)
}

/// Rotated about world z by `a`.
fn turned(o: Point3, a: f64) -> Frame {
    let (s, c) = dmath::sin_cos(a);
    frame(o, Vec3::Z, Vec3::new(c, s, 0.0))
}

fn block(plane: Frame, corner: Point2, w: f64, h: f64, d: f64, op: Combine) -> Feature {
    Feature::Extrude {
        profile: Profile {
            plane,
            loops: vec![Profile::rectangle(corner, w, h, 0)],
        },
        extent: Extent::Distance(d),
        op,
    }
}

fn rounded(plane: Frame, corner: Point2, w: f64, h: f64, r: f64, d: f64, op: Combine) -> Feature {
    Feature::Extrude {
        profile: Profile {
            plane,
            loops: vec![Profile::rounded_rectangle(corner, w, h, r, 0)],
        },
        extent: Extent::Distance(d),
        op,
    }
}

fn rod(plane: Frame, r: f64, len: f64, op: Combine) -> Feature {
    Feature::Extrude {
        profile: Profile {
            plane,
            loops: vec![Profile::circle(Point2::ORIGIN, r, 0)],
        },
        extent: Extent::Distance(len),
        op,
    }
}

fn ball(c: Point3, r: f64, op: Combine) -> Feature {
    Feature::Ball {
        frame: frame(c, Vec3::Y, Vec3::X),
        radius: r,
        op,
    }
}

/// A closed polygon profile from points (segment ids are positions).
fn polygon(plane: Frame, pts: &[Point2]) -> Profile {
    let n = pts.len();
    let segs = (0..n)
        .map(|i| {
            (
                Segment::Line {
                    a: pts[i],
                    b: pts[(i + 1) % n],
                },
                i as u64,
            )
        })
        .collect();
    Profile {
        plane,
        loops: vec![ProfileLoop::new(segs)],
    }
}

fn revolve(profile: Profile, axis: Axis2, op: Combine) -> Feature {
    Feature::Revolve {
        profile,
        axis,
        extent: Turn::Angle(dmath::TAU),
        op,
    }
}

/// Sketch plane standing on (cx, cy, z0): sketch x is world x, sketch y is world -z,
/// so the sketch's y axis through (0, 0) is the vertical line through (cx, cy).
fn standing(cx: f64, cy: f64, z0: f64) -> Frame {
    frame(Point3::new(cx, cy, z0), Vec3::Y, Vec3::X)
}

const VERTICAL: Axis2 = Axis2 {
    origin: Point2::ORIGIN,
    dir: Vec2::Y,
};

/// `f` on every item, each on a thread of its own where there are threads, `each_at_once()` at a
/// time (a sweep of the suite takes about its slowest part, not their sum, and holds no more
/// parts at once than that), the answers in order. A panic comes back as the first panicking
/// item's, as a loop's would.
pub fn each<T: Sync, R: Send>(items: &[T], f: impl Fn(&T) -> R + Sync) -> Vec<R> {
    if cfg!(target_family = "wasm") || items.len() <= 1 {
        return items.iter().map(f).collect();
    }
    let f = &f;
    let mut done = Vec::with_capacity(items.len());
    for wave in items.chunks(each_at_once()) {
        forge_math::par::scope(|s| {
            let hs: Vec<_> = wave.iter().map(|x| s.spawn(move || f(x))).collect();
            done.extend(hs.into_iter().map(|h| h.join()));
        });
    }
    done.into_iter()
        .map(|r| r.unwrap_or_else(|e| std::panic::resume_unwind(e)))
        .collect()
}

/// How many of `each`'s items run at once: `FORGECAD_EACH` if set, else 4. The suite runs many
/// tests side by side already, and on a shared machine memory, not cores, is what runs out.
pub fn each_at_once() -> usize {
    std::env::var("FORGECAD_EACH")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(4)
        .max(1)
}

/// Every named benchmark part.
pub fn parts() -> Vec<(&'static str, Part)> {
    NAMES
        .iter()
        .map(|&n| (n, part(n).expect("a named part")))
        .collect()
}

/// The names of the benchmark parts.
pub const NAMES: [&str; 16] = [
    "plate",
    "shaft",
    "housing",
    "coplanar",
    "patterns",
    "mixed",
    "tour",
    "hole-grid",
    "upto",
    "upto-flat",
    "sweep",
    "coil",
    "loft",
    "thread",
    "text",
    "torture-2",
];

/// The benchmark part of that name, built alone.
pub fn part(name: &str) -> Option<Part> {
    Some(match name {
        "plate" => torture::part(usize::MAX),
        "shaft" => shaft(),
        "housing" => housing(),
        "coplanar" => coplanar(),
        "patterns" => patterns(),
        "mixed" => mixed(),
        "tour" => tour(),
        "hole-grid" => hole_grid(),
        "upto" => upto(false),
        "upto-flat" => upto(true),
        "sweep" => sweep(),
        "coil" => coil(),
        "loft" => loft(),
        "thread" => thread(),
        "text" => text(),
        "torture-2" => torture2(),
        _ => return None,
    })
}

/// A stepped shaft along world x: grooves, cross holes, flats, keyways and
/// rings of radial pin holes.
pub fn shaft() -> Part {
    let mut r = Rng::new(0x5_4af7);
    let steps = 10;
    let len = 30.0;
    let radii: Vec<f64> = (0..steps).map(|_| r.range(12.0, 25.0)).collect();
    let mut pts = vec![Point2::ORIGIN];
    for (i, &rad) in radii.iter().enumerate() {
        pts.push(Point2::new(i as f64 * len, rad));
        pts.push(Point2::new((i + 1) as f64 * len, rad));
    }
    pts.push(Point2::new(steps as f64 * len, 0.0));
    let axis = Axis2 {
        origin: Point2::ORIGIN,
        dir: Vec2::X,
    };
    let mut f = vec![revolve(polygon(Frame::WORLD, &pts), axis, Combine::New)];
    let total = steps as f64 * len;
    let radius_at = |x: f64| radii[((x / len) as usize).min(steps - 1)];
    for _ in 0..25 {
        let x = r.range(3.0, total - 6.0);
        let (w, d) = (r.range(1.0, 3.0), r.range(0.8, 3.0));
        let rad = radius_at(x).min(radius_at(x + w));
        let groove = [
            Point2::new(x, rad - d),
            Point2::new(x + w, rad - d),
            Point2::new(x + w, rad + 3.0),
            Point2::new(x, rad + 3.0),
        ];
        f.push(revolve(polygon(Frame::WORLD, &groove), axis, Combine::Cut));
    }
    for _ in 0..40 {
        let x = r.range(5.0, total - 5.0);
        let a = r.range(0.0, dmath::PI);
        let (s, c) = dmath::sin_cos(a);
        let dir = Vec3::new(0.0, c, s);
        f.push(rod(
            frame(Point3::new(x, 0.0, 0.0) - dir * 40.0, dir, Vec3::X),
            r.range(1.0, 4.0),
            80.0,
            Combine::Cut,
        ));
    }
    for _ in 0..20 {
        let x = r.range(0.0, total - 20.0);
        let depth = radius_at(x) - r.range(1.0, 4.0);
        let a = r.range(0.0, dmath::TAU);
        let (s, c) = dmath::sin_cos(a);
        let n = Vec3::new(0.0, c, s);
        let plane = frame(Point3::new(x, 0.0, 0.0) + n * depth, n, Vec3::X);
        f.push(block(
            plane,
            Point2::new(0.0, -30.0),
            r.range(8.0, 20.0),
            60.0,
            30.0,
            Combine::Cut,
        ));
    }
    for _ in 0..25 {
        let x = r.range(2.0, total - 25.0);
        let a = r.range(0.0, dmath::TAU);
        let (s, c) = dmath::sin_cos(a);
        let n = Vec3::new(0.0, c, s);
        let d = r.range(1.5, 4.0);
        let plane = frame(Point3::new(x, 0.0, 0.0) + n * (radius_at(x) - d), n, Vec3::X);
        let (kl, kw) = (r.range(8.0, 20.0), r.range(3.0, 6.0));
        f.push(rounded(
            plane,
            Point2::new(0.0, -kw / 2.0),
            kl,
            kw,
            kw * 0.49,
            d + 6.0,
            Combine::Cut,
        ));
    }
    for station in 0..8 {
        let x = 15.0 + station as f64 * 36.0 + r.range(-3.0, 3.0);
        let rad = radius_at(x);
        let phase = r.range(0.0, 1.0);
        for k in 0..8 {
            let a = phase + k as f64 * dmath::TAU / 8.0;
            let (s, c) = dmath::sin_cos(a);
            let n = Vec3::new(0.0, c, s);
            f.push(rod(
                frame(Point3::new(x, 0.0, 0.0) + n * (rad + 2.0), -n, Vec3::X),
                r.range(0.8, 1.8),
                r.range(4.0, 9.0),
                Combine::Cut,
            ));
        }
    }
    Part { features: f }
}

/// A hollow open box with bosses on floor and walls, screw holes in them,
/// ribs, and windows through the walls.
pub fn housing() -> Part {
    let mut r = Rng::new(0x40_051);
    let (w, h, d, t) = (200.0, 150.0, 80.0, 4.0);
    let mut f = vec![
        block(Frame::WORLD, Point2::ORIGIN, w, h, d, Combine::New),
        block(
            up(Point3::new(0.0, 0.0, t)),
            Point2::new(t, t),
            w - 2.0 * t,
            h - 2.0 * t,
            d,
            Combine::Cut,
        ),
    ];
    for _ in 0..40 {
        let (x, y) = (r.range(15.0, w - 15.0), r.range(15.0, h - 15.0));
        let (br, bh) = (r.range(3.0, 7.0), r.range(8.0, 30.0));
        f.push(rod(up(Point3::new(x, y, t - 1.0)), br, bh + 1.0, Combine::Add));
        f.push(rod(
            up(Point3::new(x, y, t + bh * 0.4)),
            br * 0.45,
            bh,
            Combine::Cut,
        ));
    }
    for _ in 0..30 {
        let (y, z) = (r.range(12.0, h - 12.0), r.range(12.0, d - 12.0));
        let (br, bl) = (r.range(3.0, 6.0), r.range(8.0, 20.0));
        f.push(rod(
            frame(Point3::new(t - 1.0, y, z), Vec3::X, Vec3::Y),
            br,
            bl + 1.0,
            Combine::Add,
        ));
        f.push(rod(
            frame(Point3::new(t + 2.0, y, z), Vec3::X, Vec3::Y),
            br * 0.45,
            bl,
            Combine::Cut,
        ));
    }
    for _ in 0..30 {
        let (x, y) = (r.range(20.0, w - 20.0), r.range(10.0, h - 10.0));
        let rh = r.range(5.0, 15.0);
        f.push(block(
            up(Point3::new(0.0, y - 0.9, t - 0.5)),
            Point2::new(t - 0.5, 0.0),
            x - t,
            1.8,
            rh,
            Combine::Add,
        ));
    }
    for _ in 0..15 {
        let (x, z) = (r.range(15.0, w - 40.0), r.range(12.0, d - 30.0));
        let wall = frame(Point3::new(x, -1.0, z), Vec3::Y, Vec3::X);
        f.push(block(
            wall,
            Point2::ORIGIN,
            r.range(8.0, 25.0),
            r.range(5.0, 15.0),
            t + 2.0,
            Combine::Cut,
        ));
    }
    Part { features: f }
}

/// Features that share planes on purpose: blocks stacked on the top face,
/// slots and pockets of equal depth, bosses standing exactly on the top face,
/// and a regular grid of equal holes.
pub fn coplanar() -> Part {
    let mut r = Rng::new(0xc0_91a);
    let (w, h, t) = (300.0, 200.0, 20.0);
    let mut f = vec![block(Frame::WORLD, Point2::ORIGIN, w, h, t, Combine::New)];
    for _ in 0..30 {
        let (x, y) = (r.range(5.0, w - 45.0), r.range(5.0, h - 45.0));
        f.push(block(
            up(Point3::new(x, y, t)),
            Point2::ORIGIN,
            r.range(10.0, 40.0),
            r.range(10.0, 40.0),
            10.0,
            Combine::Add,
        ));
    }
    for _ in 0..40 {
        let (x, y) = (r.range(15.0, w - 15.0), r.range(15.0, h - 15.0));
        let (sw, sh) = (r.range(10.0, 30.0), r.range(3.0, 7.0));
        f.push(block(
            turned(Point3::new(x, y, 12.0), r.range(0.0, 3.1)),
            Point2::new(-sw / 2.0, -sh / 2.0),
            sw,
            sh,
            20.0,
            Combine::Cut,
        ));
    }
    for _ in 0..40 {
        let (x, y) = (r.range(10.0, w - 10.0), r.range(10.0, h - 10.0));
        f.push(rod(
            up(Point3::new(x, y, t)),
            r.range(2.0, 6.0),
            r.range(4.0, 15.0),
            Combine::Add,
        ));
    }
    for _ in 0..40 {
        let (x, y) = (r.range(10.0, w - 10.0), r.range(10.0, h - 10.0));
        f.push(rod(
            up(Point3::new(x, y, t - 5.0)),
            r.range(2.0, 6.0),
            20.0,
            Combine::Cut,
        ));
    }
    for i in 0..10 {
        for j in 0..6 {
            f.push(rod(
                up(Point3::new(20.0 + i as f64 * 28.0, 20.0 + j as f64 * 32.0, -1.0)),
                2.0,
                t + 30.0,
                Combine::Cut,
            ));
        }
    }
    Part { features: f }
}

/// Rectangular and circular arrays of identical features, some overlapping
/// their neighbours, some rotated.
pub fn patterns() -> Part {
    let (w, t) = (250.0, 15.0);
    let mut f = vec![block(Frame::WORLD, Point2::ORIGIN, w, w, t, Combine::New)];
    for i in 0..10 {
        for j in 0..8 {
            f.push(rod(
                up(Point3::new(12.0 + i as f64 * 7.0, 12.0 + j as f64 * 7.0, -1.0)),
                3.0,
                t + 2.0,
                Combine::Cut,
            ));
        }
    }
    // overlapping neighbours: spacing below the diameter
    for i in 0..8 {
        f.push(rod(
            up(Point3::new(150.0 + i as f64 * 9.0, 30.0, t - 4.0)),
            4.8,
            10.0,
            Combine::Cut,
        ));
    }
    let centre = Point3::new(125.0, 150.0, 0.0);
    for k in 0..24 {
        let a = k as f64 * dmath::TAU / 24.0;
        let (s, c) = dmath::sin_cos(a);
        f.push(rod(
            up(centre + Vec3::new(80.0 * c, 80.0 * s, t - 1.0)),
            6.0,
            8.0,
            Combine::Add,
        ));
    }
    // radial slots meeting near the centre
    for k in 0..36 {
        let a = k as f64 * dmath::TAU / 36.0 + 0.013;
        f.push(rounded(
            turned(centre + Vec3::new(0.0, 0.0, t - 3.0), a),
            Point2::new(12.0, -2.0),
            40.0,
            4.0,
            1.9,
            10.0,
            Combine::Cut,
        ));
    }
    // a tight ring of small bosses that overlap each other
    for k in 0..30 {
        let a = k as f64 * dmath::TAU / 30.0 + 0.007;
        let (s, c) = dmath::sin_cos(a);
        f.push(rod(
            up(centre + Vec3::new(62.0 * c, 62.0 * s, t - 1.0)),
            7.0,
            5.0,
            Combine::Add,
        ));
    }
    // rotated slot grid
    for i in 0..6 {
        for j in 0..3 {
            let o = Point3::new(30.0 + i as f64 * 30.0, 210.0 + j as f64 * 12.0, t - 2.5);
            f.push(block(
                turned(o, 0.3 + 0.05 * i as f64),
                Point2::new(-10.0, -2.0),
                20.0,
                4.0,
                10.0,
                Combine::Cut,
            ));
        }
    }
    Part { features: f }
}

/// Revolved and spherical shapes mixed with extrudes: domes, spherical cuts,
/// rings, cones cut in, stepped revolved bosses, holes.
pub fn mixed() -> Part {
    let mut r = Rng::new(0x31_a3d);
    let (w, t) = (200.0, 20.0);
    let mut f = vec![block(Frame::WORLD, Point2::ORIGIN, w, w, t, Combine::New)];
    let spot = |r: &mut Rng, m: f64| (r.range(m, w - m), r.range(m, w - m));
    for _ in 0..40 {
        let (x, y) = spot(&mut r, 15.0);
        let rad = r.range(4.0, 12.0);
        f.push(ball(
            Point3::new(x, y, t - rad * r.range(0.1, 0.5)),
            rad,
            Combine::Add,
        ));
    }
    for _ in 0..40 {
        let (x, y) = spot(&mut r, 10.0);
        let rad = r.range(3.0, 8.0);
        f.push(ball(
            Point3::new(x, y, t + rad * r.range(0.2, 0.8)),
            rad,
            Combine::Cut,
        ));
    }
    for _ in 0..30 {
        let (x, y) = spot(&mut r, 25.0);
        let (big, tube) = (r.range(6.0, 15.0), r.range(1.0, 3.0));
        let ring = Profile {
            plane: standing(x, y, t),
            loops: vec![Profile::circle(Point2::new(big, -tube * 0.5), tube, 0)],
        };
        f.push(revolve(ring, VERTICAL, Combine::Add));
    }
    for _ in 0..40 {
        let (x, y) = spot(&mut r, 12.0);
        let (rb, hd) = (r.range(2.0, 7.0), r.range(4.0, 15.0));
        let tri = polygon(
            standing(x, y, t),
            &[
                Point2::new(0.0, -2.0),
                Point2::new(rb, -2.0),
                Point2::new(0.0, hd),
            ],
        );
        f.push(revolve(tri, VERTICAL, Combine::Cut));
    }
    for _ in 0..30 {
        let (x, y) = spot(&mut r, 15.0);
        let (r1, r2) = (r.range(5.0, 9.0), r.range(2.0, 4.5));
        let (h1, h2) = (r.range(3.0, 8.0), r.range(3.0, 10.0));
        let steps = [
            Point2::new(0.0, 1.0),
            Point2::new(r1, 1.0),
            Point2::new(r1, -h1),
            Point2::new(r2, -h1),
            Point2::new(r2, -h1 - h2),
            Point2::new(0.0, -h1 - h2),
        ];
        f.push(revolve(
            polygon(standing(x, y, t), &steps),
            VERTICAL,
            Combine::Add,
        ));
    }
    for _ in 0..20 {
        let (x, y) = spot(&mut r, 8.0);
        f.push(rod(
            up(Point3::new(x, y, -1.0)),
            r.range(1.5, 4.0),
            t + 30.0,
            Combine::Cut,
        ));
    }
    Part { features: f }
}

fn hole(at: Point3, diameter: f64, head: Head, end: End) -> Hole {
    Hole {
        at: frame(at, -Vec3::Z, Vec3::X),
        diameter,
        head,
        end,
        point: None,
        thread: None,
        standard: None,
        places: None,
    }
}

/// Every pattern and hole kind: tapped blind holes in bosses, patterned in a row and mirrored,
/// a ring of countersunk holes, then the whole part mirrored and drilled across the seam.
pub fn tour() -> Part {
    let (w, h, t) = (140.0, 90.0, 15.0);
    let row = |dir: Vec3, count: usize, spacing: f64| Row { dir, count, spacing };
    let features = vec![
        block(Frame::WORLD, Point2::ORIGIN, w, h, t, Combine::New),
        rod(up(Point3::new(20.0, 20.0, t - 1.0)), 6.0, 11.0, Combine::Add),
        Feature::Hole(Box::new(Hole {
            point: Some(118.0 / 180.0 * dmath::PI),
            thread: Some(Thread {
                size: 5.0,
                pitch: 0.8,
            }),
            ..hole(
                Point3::new(20.0, 20.0, t + 10.0),
                4.2,
                Head::Plain,
                End::Depth(12.0),
            )
        })),
        Feature::Pattern {
            of: Source::Features(vec![1, 2]),
            layout: Layout::Linear {
                first: row(Vec3::X, 3, 25.0),
                second: None,
            },
        },
        Feature::Hole(Box::new(hole(
            Point3::new(123.0, 55.0, t),
            5.0,
            Head::Countersink {
                diameter: 10.0,
                angle: dmath::FRAC_PI_2,
            },
            End::Through,
        ))),
        Feature::Pattern {
            of: Source::Features(vec![4]),
            layout: Layout::Circular {
                origin: Point3::new(105.0, 55.0, 0.0),
                axis: Vec3::Z,
                count: 6,
                angle: dmath::TAU,
                incremental: false,
            },
        },
        Feature::Pattern {
            of: Source::Features(vec![3]),
            layout: Layout::Mirror {
                plane: frame(Point3::new(0.0, h / 2.0, 0.0), Vec3::Y, Vec3::X),
            },
        },
        Feature::Pattern {
            of: Source::Body,
            layout: Layout::Mirror {
                plane: frame(Point3::new(w, 0.0, 0.0), Vec3::X, Vec3::Y),
            },
        },
        Feature::Hole(Box::new(hole(
            Point3::new(w, h / 2.0, t),
            8.0,
            Head::Counterbore {
                diameter: 14.0,
                depth: 5.0,
            },
            End::Through,
        ))),
    ];
    Part { features }
}

/// A plate drilled with a 20 x 20 grid of counterbored through holes: one hole, patterned.
pub fn hole_grid() -> Part {
    let (n, pitch, t) = (20, 20.0, 12.0);
    let w = n as f64 * pitch;
    let row = |dir: Vec3| Row {
        dir,
        count: n,
        spacing: pitch,
    };
    let counterbore = Head::Counterbore {
        diameter: 11.0,
        depth: 6.5,
    };
    let features = vec![
        block(Frame::WORLD, Point2::ORIGIN, w, w, t, Combine::New),
        Feature::Hole(Box::new(hole(
            Point3::new(pitch / 2.0, pitch / 2.0, t),
            6.6,
            counterbore,
            End::Through,
        ))),
        Feature::Pattern {
            of: Source::Features(vec![1]),
            layout: Layout::Linear {
                first: row(Vec3::X),
                second: Some(row(Vec3::Y)),
            },
        },
    ];
    Part { features }
}

/// Posts up to a dome and up to the underside of a rod lying over a plate, pockets down to a
/// tilted plane, holes down to the next face; or (`flat`) the same, each ending flat at about
/// the same place, to price ends on a surface.
pub fn upto(flat: bool) -> Part {
    let (w, h, t) = (120.0, 80.0, 10.0);
    let mut f = vec![
        block(Frame::WORLD, Point2::ORIGIN, w, h, t, Combine::New),
        ball(Point3::new(30.0, 40.0, t), 15.0, Combine::Add),
        rod(
            frame(Point3::new(60.0, 10.0, 35.0), Vec3::Y, Vec3::X),
            8.0,
            60.0,
            Combine::Add,
        ),
        Feature::Plane(frame(
            Point3::new(0.0, 0.0, 6.0),
            Vec3::new(0.05, 0.03, 1.0),
            Vec3::X,
        )),
    ];
    let dome = Name::feature(2).with_str("side").with(0).with(0);
    let under = Name::feature(3).with_str("side").with(0);
    let end = |e: Extent, d: f64| if flat { Extent::Distance(d) } else { e };
    let post = |x: f64, y: f64, e: Extent| Feature::Extrude {
        profile: Profile {
            plane: up(Point3::new(x, y, t)),
            loops: vec![Profile::circle(Point2::ORIGIN, 1.5, 0)],
        },
        extent: e,
        op: Combine::Add,
    };
    for k in 0..4 {
        let a = k as f64 * dmath::FRAC_PI_2 + 0.3;
        let (s, c) = dmath::sin_cos(a);
        let e = Extent::To {
            target: Target::Face {
                feature: 1,
                name: dome,
            },
            offset: 2.0,
        };
        f.push(post(30.0 + 8.0 * c, 40.0 + 8.0 * s, end(e, 14.0)));
    }
    for k in 0..4 {
        let e = Extent::To {
            target: Target::Face {
                feature: 2,
                name: under,
            },
            offset: 1.0,
        };
        f.push(post(
            60.0 + 2.0 * k as f64 - 3.0,
            20.0 + 12.0 * k as f64,
            end(e, 18.5),
        ));
    }
    for k in 0..4 {
        f.push(Feature::Extrude {
            profile: Profile {
                plane: up(Point3::new(80.0 + 8.0 * k as f64, 60.0, t)),
                loops: vec![Profile::rectangle(Point2::ORIGIN, 5.0, 8.0, 0)],
            },
            extent: end(
                Extent::To {
                    target: Target::Plane(3),
                    offset: 0.0,
                },
                -1.0,
            ),
            op: Combine::Cut,
        });
    }
    for k in 0..4 {
        f.push(Feature::Hole(Box::new(Hole {
            end: if flat { End::Through } else { End::ToNext },
            ..hole(
                Point3::new(90.0 + 8.0 * k as f64, 20.0, t),
                3.0,
                Head::Plain,
                End::Through,
            )
        })));
    }
    Part { features: f }
}

/// A sweep along `path`, its profile square to the path's start.
fn swept(
    profile_loops: Vec<ProfileLoop>,
    x: Vec3,
    path: Vec<PathSeg>,
    ends: PathEnds,
    op: Combine,
) -> Feature {
    let (o, t) = match path[0] {
        PathSeg::Line { a, b } => (a, b - a),
        PathSeg::Arc { .. } | PathSeg::Spline(_) => unreachable!("the suite's paths start straight"),
    };
    Feature::Sweep(Box::new(Sweep {
        profile: Profile {
            plane: frame(o, t, x),
            loops: profile_loops,
        },
        path,
        ends,
        op,
        corners: Default::default(),
    }))
}

/// A quarter arc from `a`, leaving along unit `t`, bending towards unit `n` with radius `r`.
fn bend(a: Point3, t: Vec3, n: Vec3, r: f64) -> (PathSeg, Point3) {
    let c = a + n * r;
    let circle = Circle {
        frame: frame(c, (-n).cross(t), -n),
        radius: r,
    };
    (
        PathSeg::Arc {
            circle,
            start: 0.0,
            sweep: dmath::FRAC_PI_2,
        },
        c + t * r,
    )
}

/// A block with a pipe swept through a bend out of its side and top, a square channel swept
/// round a corner across its top, and a lens-shaped groove round a bend too tight for a torus.
pub fn sweep() -> Part {
    let mut f = vec![block(
        Frame::WORLD,
        Point2::ORIGIN,
        120.0,
        80.0,
        20.0,
        Combine::New,
    )];
    // the pipe: in from the side, up through the top, cut off at a tilted work plane
    f.push(Feature::Plane(frame(
        Point3::new(50.0, 20.0, 45.0),
        Vec3::new(0.15, 0.0, 1.0),
        Vec3::Y,
    )));
    let a = Point3::new(-20.0, 20.0, 10.0);
    let b = Point3::new(30.0, 20.0, 10.0);
    let (arc, c) = bend(b, Vec3::X, Vec3::Z, 20.0);
    f.push(swept(
        vec![Profile::circle(Point2::ORIGIN, 6.0, 0)],
        Vec3::Y,
        vec![
            PathSeg::Line { a, b },
            arc,
            PathSeg::Line {
                a: c,
                b: c + Vec3::Z * 25.0,
            },
        ],
        PathEnds::To {
            target: Target::Plane(1),
            offset: 0.0,
        },
        Combine::Add,
    ));
    // the channel: along y, round a corner towards -x, half sunk in the top
    let a = Point3::new(90.0, -10.0, 20.0);
    let b = Point3::new(90.0, 30.0, 20.0);
    let (arc, c) = bend(b, Vec3::Y, -Vec3::X, 15.0);
    f.push(swept(
        vec![Profile::rectangle(Point2::new(-2.0, -2.0), 4.0, 4.0, 0)],
        Vec3::X,
        vec![
            PathSeg::Line { a, b },
            arc,
            PathSeg::Line {
                a: c,
                b: c - Vec3::X * 20.0,
            },
        ],
        PathEnds::Extended { start: 5.0, end: 3.0 },
        Combine::Cut,
    ));
    // the lens: the far arc's circle reaches past the bend's axis
    let half = dmath::atan(0.5);
    let (d, rad) = (2.0, 5f64.sqrt());
    let lens = ProfileLoop::new(vec![
        (
            Segment::Arc {
                center: Point2::new(-d, 0.0),
                radius: rad,
                start: -half,
                sweep: 2.0 * half,
            },
            0,
        ),
        (
            Segment::Arc {
                center: Point2::new(d, 0.0),
                radius: rad,
                start: dmath::PI - half,
                sweep: 2.0 * half,
            },
            1,
        ),
    ]);
    let a = Point3::new(40.0, 90.0, 20.0);
    let b = Point3::new(40.0, 60.0, 20.0);
    let (arc, c) = bend(b, -Vec3::Y, Vec3::X, 2.5);
    f.push(swept(
        vec![lens],
        Vec3::X,
        vec![
            PathSeg::Line { a, b },
            arc,
            PathSeg::Line {
                a: c,
                b: c + Vec3::X * 30.0,
            },
        ],
        PathEnds::Path,
        Combine::Cut,
    ));
    Part { features: f }
}

/// A rod on a plate with a thread cut round it, a spring wound about it with its first turn
/// sunk in the plate, a tapered left-handed spring beside it, and grooves cut round the rod's
/// top up to a tilted work plane.
pub fn coil() -> Part {
    let up_axis = Axis2 {
        origin: Point2::ORIGIN,
        dir: Vec2::new(0.0, -1.0),
    };
    let wound =
        |plane: Frame, loops: Vec<ProfileLoop>, size: CoilSize, taper: f64, handed: Handed, op: Combine| {
            Feature::Coil(Box::new(Coil {
                profile: Profile { plane, loops },
                axis: up_axis,
                size,
                taper,
                handed,
                op,
            }))
        };
    Part {
        features: vec![
            block(
                Frame::WORLD,
                Point2::new(-30.0, -30.0),
                100.0,
                60.0,
                5.0,
                Combine::New,
            ),
            rod(up(Point3::new(0.0, 0.0, 4.0)), 8.0, 56.0, Combine::Add),
            wound(
                standing(0.0, 0.0, 12.0),
                vec![Profile::rectangle(Point2::new(7.0, -0.8), 2.0, 1.6, 0)],
                CoilSize::TurnsHeight {
                    turns: 8.0,
                    height: 32.0,
                },
                0.0,
                Handed::Right,
                Combine::Cut,
            ),
            wound(
                standing(0.0, 0.0, 4.0),
                vec![Profile::circle(Point2::new(15.0, 0.0), 1.5, 0)],
                CoilSize::PitchTurns {
                    pitch: 6.0,
                    turns: 5.5,
                },
                0.0,
                Handed::Right,
                Combine::Add,
            ),
            wound(
                standing(45.0, 0.0, 4.0),
                vec![Profile::rectangle(Point2::new(10.0, -0.5), 2.0, 2.0, 0)],
                CoilSize::PitchHeight {
                    pitch: 5.0,
                    height: 20.0,
                },
                -0.15,
                Handed::Left,
                Combine::Add,
            ),
            Feature::Plane(frame(
                Point3::new(0.0, 0.0, 56.0),
                Vec3::new(0.1, 0.0, 1.0),
                Vec3::X,
            )),
            wound(
                standing(0.0, 0.0, 48.0),
                vec![Profile::rectangle(Point2::new(7.2, -0.6), 2.0, 1.2, 0)],
                CoilSize::To {
                    pitch: 3.0,
                    target: Target::Plane(5),
                    offset: 0.0,
                },
                0.0,
                Handed::Right,
                Combine::Cut,
            ),
        ],
    }
}

fn lofted(profiles: Vec<Profile>, kind: LoftKind, op: Combine) -> Feature {
    Feature::Loft(Box::new(Loft {
        profiles,
        kind,
        guides: LoftGuides::None,
        options: Default::default(),
        op,
    }))
}

/// A block with a twisted square loft standing out of it, an offset round loft cut through it,
/// a smooth loft through three squares, and a smooth round one following a bending centre line.
pub fn loft() -> Part {
    let square = |o: Point3, s: f64, turn: f64| Profile {
        plane: turned(o, turn),
        loops: vec![Profile::rectangle(Point2::new(-s, -s), 2.0 * s, 2.0 * s, 0)],
    };
    let round = |o: Point3, r: f64| Profile {
        plane: up(o),
        loops: vec![Profile::circle(Point2::ORIGIN, r, 0)],
    };
    Part {
        features: vec![
            block(Frame::WORLD, Point2::ORIGIN, 100.0, 60.0, 15.0, Combine::New),
            lofted(
                vec![
                    square(Point3::new(30.0, 30.0, 10.0), 15.0, 0.0),
                    square(Point3::new(30.0, 30.0, 40.0), 8.0, 0.5),
                ],
                LoftKind::Ruled,
                Combine::Add,
            ),
            lofted(
                vec![
                    round(Point3::new(75.0, 30.0, -1.0), 8.0),
                    round(Point3::new(80.0, 30.0, 16.0), 4.0),
                ],
                LoftKind::Ruled,
                Combine::Cut,
            ),
            lofted(
                vec![
                    square(Point3::new(75.0, 50.0, 10.0), 4.0, 0.0),
                    square(Point3::new(75.0, 50.0, 25.0), 6.0, 0.0),
                    square(Point3::new(75.0, 50.0, 35.0), 2.5, 0.0),
                ],
                LoftKind::Smooth {
                    start: None,
                    end: None,
                },
                Combine::Add,
            ),
            // a smooth round loft leaning off along a centre line that bends away
            Feature::Loft(Box::new(Loft {
                profiles: vec![
                    round(Point3::new(10.0, 45.0, 10.0), 4.0),
                    round(Point3::new(10.0, 45.0, 22.0), 3.0),
                    round(Point3::new(10.0, 45.0, 32.0), 3.5),
                ],
                kind: LoftKind::Smooth {
                    start: None,
                    end: Some(1.0),
                },
                guides: LoftGuides::CentreLine(vec![
                    PathSeg::Line {
                        a: Point3::new(10.0, 45.0, 8.0),
                        b: Point3::new(10.0, 45.0, 14.0),
                    },
                    PathSeg::Arc {
                        circle: Circle {
                            frame: frame(Point3::new(50.0, 45.0, 14.0), Vec3::Y, -Vec3::X),
                            radius: 40.0,
                        },
                        start: 0.0,
                        sweep: 0.6,
                    },
                ]),
                options: Default::default(),
                op: Combine::Add,
            })),
        ],
    }
}

/// A random history: a random block, then `count` features of random kind,
/// placement and orientation (sometimes tilted). Nothing is coincident on purpose.
pub fn fuzz(seed: u64, count: usize) -> Part {
    fuzz_with(seed, count, false)
}

/// `fuzz`'s histories with a large tool kept (an intersect) about one feature in eight: a block,
/// a rod or a ball over most of the part. The n-ary regen then has an `Intersect` among its tools,
/// which the corpus of `fuzz` never gives it (research/coverage-2026-11-23, group 6). Seed for
/// seed, the features before the first kept tool are `fuzz`'s.
pub fn fuzz_keep(seed: u64, count: usize) -> Part {
    fuzz_with(seed, count, true)
}

fn fuzz_with(seed: u64, count: usize, keep: bool) -> Part {
    let mut r = Rng::new(seed.wrapping_mul(0x9e37_79b9).wrapping_add(17));
    let (w, h, t) = (r.range(60.0, 200.0), r.range(60.0, 200.0), r.range(10.0, 40.0));
    let mut f = vec![block(Frame::WORLD, Point2::ORIGIN, w, h, t, Combine::New)];
    for _ in 0..count {
        // (drawn only for the kept family, so `fuzz`'s sequence is unchanged)
        if keep && r.below(8) == 0 {
            let (cx, cy, cz) = (w / 2.0, h / 2.0, t / 2.0);
            f.push(match r.below(3) {
                0 => {
                    let (a, b) = (w * r.range(0.75, 1.1), h * r.range(0.75, 1.1));
                    let (x0, y0) = (r.range(-0.1, 0.25) * w, r.range(-0.1, 0.25) * h);
                    block(
                        up(Point3::new(0.0, 0.0, -t)),
                        Point2::new(x0, y0),
                        a,
                        b,
                        2.0 * t + r.range(0.0, t),
                        Combine::Keep,
                    )
                }
                1 => {
                    let rad = 0.5 * w.max(h) * r.range(0.8, 1.2);
                    rod(
                        up(Point3::new(cx, cy, -t)),
                        rad,
                        2.0 * t + r.range(0.0, t),
                        Combine::Keep,
                    )
                }
                _ => ball(
                    Point3::new(cx, cy, cz),
                    0.5 * (w * w + h * h).sqrt() * r.range(0.75, 1.05),
                    Combine::Keep,
                ),
            });
            continue;
        }
        let (x, y) = (r.range(0.0, w), r.range(0.0, h));
        let z = r.range(-0.3 * t, 1.1 * t);
        let o = Point3::new(x, y, z);
        let op = if r.bool() { Combine::Cut } else { Combine::Add };
        let plane = if r.below(5) == 0 {
            let n = Vec3::new(r.range(-0.5, 0.5), r.range(-0.5, 0.5), 1.0);
            frame(o, n, Vec3::new(r.range(-1.0, 1.0), 1.0, 0.0))
        } else {
            turned(o, r.range(0.0, dmath::TAU))
        };
        let size = r.range(2.0, 0.25 * w.min(h));
        let depth = r.range(1.0, t);
        f.push(match r.below(10) {
            0..=2 => rod(plane, size * 0.5, depth, op),
            3..=4 => block(
                plane,
                Point2::new(-size / 2.0, -size / 3.0),
                size,
                size * 0.66,
                depth,
                op,
            ),
            5..=6 => {
                let (a, b) = (size, size * r.range(0.3, 1.0));
                rounded(
                    plane,
                    Point2::new(-a / 2.0, -b / 2.0),
                    a,
                    b,
                    b * r.range(0.1, 0.45),
                    depth,
                    op,
                )
            }
            7..=8 => ball(o, size * 0.4, op),
            _ => {
                let (big, tube) = (size * 0.5, size * r.range(0.05, 0.2));
                let ring = Profile {
                    plane: standing(x, y, z),
                    loops: vec![Profile::circle(Point2::new(big, 0.0), tube, 0)],
                };
                revolve(ring, VERTICAL, op)
            }
        });
    }
    Part { features: f }
}

/// A plate with a bolt standing on it, threaded M10 with a chamfered start, and a through hole
/// whose cosmetic M10 thread is modeled, left-handed.
pub fn thread() -> Part {
    let down = |o: Point3| frame(o, -Vec3::Z, Vec3::new(0.6, 0.8, 0.0));
    let m10 = ThreadSpec::Iso {
        major: 10.0,
        pitch: 1.5,
    };
    let threaded = |on: ThreadOn, length: ThreadLength, handed: Handed| {
        Feature::Thread(Box::new(ScrewThread {
            on,
            length,
            handed,
            chamfer: true,
            runout: false,
        }))
    };
    Part {
        features: vec![
            block(
                Frame::WORLD,
                Point2::new(-30.0, -15.0),
                60.0,
                30.0,
                8.0,
                Combine::New,
            ),
            rod(up(Point3::new(-15.0, 0.0, 8.0)), 5.0, 25.0, Combine::Add),
            threaded(
                ThreadOn::Axis {
                    at: down(Point3::new(-15.0, 0.0, 33.0)),
                    spec: m10,
                    internal: false,
                },
                ThreadLength::Distance(18.0),
                Handed::Right,
            ),
            Feature::Hole(Box::new(Hole {
                at: down(Point3::new(15.0, 0.0, 8.0)),
                diameter: 8.5,
                head: Head::Plain,
                end: End::Through,
                point: None,
                thread: Some(Thread {
                    size: 10.0,
                    pitch: 1.5,
                }),
                standard: None,
                places: None,
            })),
            threaded(ThreadOn::Hole(3), ThreadLength::Full, Handed::Left),
        ],
    }
}

/// A block with text embossed on top, engraved in its front, and wrapped round a boss.
pub fn text() -> Part {
    let p = Point2::new;
    let q = |a: (f64, f64), c: (f64, f64), b: (f64, f64)| Seg::Quad(p(a.0, a.1), p(c.0, c.1), p(b.0, b.1));
    // a D: a straight back and a bowl of two arcs, round a hole of the same
    let d = |s: f64, o: f64| {
        vec![
            Seg::Line(p(o, o), p(o, 700.0 - o)),
            q((o, 700.0 - o), (600.0 - o * s, 700.0 - o), (600.0 - o * s, 350.0)),
            q((600.0 - o * s, 350.0), (600.0 - o * s, o), (o, o)),
        ]
    };
    let mut hole = d(1.5, 150.0);
    hole.reverse();
    let hole: Vec<Seg> = hole.into_iter().map(|s| s.reversed()).collect();
    let glyphs = [
        ('I', TestGlyph::bar(100.0, 0.0, 200.0, 700.0, 300.0)),
        ('O', square_ring()),
        (
            'D',
            TestGlyph {
                contours: vec![d(1.0, 0.0), hole],
                advance: 700,
            },
        ),
    ];
    // a small font written here, under a name no file has
    let font = crate::FontRef {
        name: "forgecad-test.ttf".into(),
        font: Some(std::sync::Arc::new(
            forge_font::Font::parse(build(1000, &glyphs, &[('D', 'O', -40)])).expect("the test font"),
        )),
    };
    let text = |s: &str, size: f64, on: TextOn, depth: f64, op: Combine| {
        Feature::Text(Box::new(Text {
            text: s.into(),
            font: font.clone(),
            size,
            on,
            depth,
            op,
        }))
    };
    Part {
        features: vec![
            block(
                Frame::WORLD,
                Point2::new(-30.0, -15.0),
                60.0,
                30.0,
                8.0,
                Combine::New,
            ),
            rod(up(Point3::new(18.0, 0.0, 8.0)), 7.0, 20.0, Combine::Add),
            text(
                "DOI",
                9.0,
                TextOn::Plane(up(Point3::new(-27.0, -5.0, 8.0))),
                1.0,
                Combine::Add,
            ),
            text(
                "IODI",
                5.0,
                TextOn::Plane(frame(Point3::new(-25.0, -15.0, 1.5), -Vec3::Y, Vec3::X)),
                0.6,
                Combine::Cut,
            ),
            text(
                "DOI",
                5.0,
                TextOn::Cylinder {
                    axis: frame(Point3::new(18.0, 0.0, 16.0), Vec3::Z, Vec3::new(0.0, -1.0, 0.0)),
                    radius: 7.0,
                },
                0.5,
                Combine::Add,
            ),
        ],
    }
}

/// A face of feature `i` (its position in the history) by role.
fn face(i: usize, role: &str) -> Name {
    Name::feature(i as u64 + 1).with_str(role)
}

fn side(i: usize, k: u64) -> Name {
    face(i, "side").with(k)
}

/// The edge an extrude makes between two of its faces.
fn edge(a: Name, b: Name) -> Name {
    Name::NONE.with_set(&[a, b])
}

/// The second torture part: every feature kind in combination, as a machined housing. A
/// drafted, filleted, shelled box; bosses with counterbored holes patterned on its top, their
/// rims rounded; a drafted pocket with a variable fillet round its floor; a channel swept
/// round a bend into it; a threaded spigot (coil) with a chamfered rim, a flange and a ring
/// of tapped holes; a lofted port drilled through to the inside; a rib up to a work plane;
/// mirrored dimples, a slot across the spigot.
pub fn torture2() -> Part {
    let (w, d, h, t) = (160.0, 110.0, 40.0, 3.0);
    let (sx, sy) = (132.0, 55.0);
    let mut f: Vec<Feature> = Vec::new();
    let rims = |i: usize, copies: &[[u64; 2]], p: usize| {
        let rim = edge(face(i, "end"), side(i, 0));
        let mut out = vec![rim];
        out.extend(copies.iter().map(|&k| crate::instance_name(p as u64 + 1, k, rim)));
        out
    };
    // the box, its walls drafted, its top edge rounded, its foot bevelled, hollowed from below
    f.push(rounded(Frame::WORLD, Point2::ORIGIN, w, d, 12.0, h, Combine::New));
    f.push(Feature::Draft {
        faces: (0..8).map(|k| side(0, k)).collect(),
        neutral: Frame::WORLD,
        angle: 0.05,
    });
    f.push(Feature::Fillet {
        only: false,
        starts: vec![],
        setbacks: vec![],
        edges: (0..8)
            .map(|k| (edge(face(0, "end"), side(0, k)), 4.0.into()))
            .collect(),
        conic: None,
    });
    f.push(Feature::Chamfer {
        corner: Default::default(),
        edges: (0..8).map(|k| edge(face(0, "start"), side(0, k))).collect(),
        size: ChamferSize::Equal(1.5),
    });
    f.push(Feature::Shell {
        thickness: t,
        outward: false,
        open: vec![face(0, "start")],
        walls: Vec::new(),
    });
    // a boss and its counterbored hole, patterned 3 x 2, rims rounded
    let boss = f.len();
    f.push(rod(up(Point3::new(25.0, 25.0, h - 1.0)), 9.0, 12.0, Combine::Add));
    f.push(Feature::Hole(Box::new(hole(
        Point3::new(25.0, 25.0, h + 11.0),
        6.6,
        Head::Counterbore {
            diameter: 11.0,
            depth: 6.0,
        },
        End::Through,
    ))));
    f.push(Feature::Pattern {
        of: Source::Features(vec![boss, boss + 1]),
        layout: Layout::Linear {
            first: Row {
                dir: Vec3::X,
                count: 3,
                spacing: 55.0,
            },
            second: Some(Row {
                dir: Vec3::Y,
                count: 2,
                spacing: 60.0,
            }),
        },
    });
    let copies = [[1, 0], [2, 0], [0, 1], [1, 1], [2, 1]];
    f.push(Feature::Fillet {
        only: false,
        starts: vec![],
        setbacks: vec![],
        edges: rims(boss, &copies, boss + 2)
            .into_iter()
            .map(|e| (e, 1.5.into()))
            .collect(),
        conic: None,
    });
    // a pocket sketched on the top
    let pocket = f.len();
    f.push(Feature::Extrude {
        profile: Profile {
            plane: frame(Point3::new(80.0, 55.0, h), -Vec3::Z, Vec3::X),
            loops: vec![Profile::rounded_rectangle(
                Point2::new(-30.0, -7.0),
                60.0,
                14.0,
                4.0,
                0,
            )],
        },
        extent: Extent::Distance(2.0),
        op: Combine::Cut,
    });
    // its floor rounded by a radius varying round it
    f.push(Feature::Fillet {
        only: false,
        starts: vec![],
        setbacks: vec![],
        edges: (0..8)
            .map(|k| {
                // growing along the sides, shrinking round the corners: one law all round
                let law = if k % 2 == 0 { (0.6, 0.9) } else { (0.9, 0.6) };
                let r = forge_ops::Radius::Linear(law.0, law.1);
                (edge(face(pocket, "end"), side(pocket, k)), r)
            })
            .collect(),
        conic: None,
    });
    // a channel swept in over the edge and round a bend between the bosses
    let a = Point3::new(-10.0, 39.5, h + 0.5);
    let b = Point3::new(40.0, 39.5, h + 0.5);
    let (arc, c) = bend(b, Vec3::X, -Vec3::Y, 8.0);
    f.push(swept(
        vec![Profile::circle(Point2::ORIGIN, 2.0, 0)],
        Vec3::Y,
        vec![
            PathSeg::Line { a, b },
            arc,
            PathSeg::Line {
                a: c,
                b: c - Vec3::Y * 20.0,
            },
        ],
        PathEnds::Path,
        Combine::Cut,
    ));
    // a spigot with a thread cut round it, its rim chamfered, a flange at its foot
    let spigot = f.len();
    f.push(rod(up(Point3::new(sx, sy, h - 1.0)), 10.0, 25.0, Combine::Add));
    f.push(Feature::Coil(Box::new(Coil {
        profile: Profile {
            plane: standing(sx, sy, h + 8.0),
            loops: vec![Profile::rectangle(Point2::new(9.2, -0.6), 1.6, 1.2, 0)],
        },
        axis: Axis2 {
            origin: Point2::ORIGIN,
            dir: Vec2::new(0.0, -1.0),
        },
        size: CoilSize::TurnsHeight {
            turns: 4.0,
            height: 12.0,
        },
        taper: 0.0,
        handed: Handed::Right,
        op: Combine::Cut,
    })));
    f.push(Feature::Chamfer {
        corner: Default::default(),
        edges: vec![edge(face(spigot, "end"), side(spigot, 0))],
        size: ChamferSize::DistanceAngle {
            face: face(spigot, "end"),
            d: 1.0,
            angle: 0.6,
        },
    });
    f.push(revolve(
        polygon(
            standing(sx, sy, h),
            &[
                Point2::new(9.0, 1.0),
                Point2::new(14.0, 1.0),
                Point2::new(14.0, -2.0),
                Point2::new(9.0, -3.0),
            ],
        ),
        VERTICAL,
        Combine::Add,
    ));
    // the spigot drilled down to the inside, a ring of tapped blind holes round it
    f.push(Feature::Hole(Box::new(hole(
        Point3::new(sx, sy, h + 24.0),
        8.0,
        Head::Plain,
        End::Through,
    ))));
    let tapped = f.len();
    f.push(Feature::Hole(Box::new(Hole {
        point: Some(118.0 / 180.0 * dmath::PI),
        thread: Some(Thread {
            size: 3.0,
            pitch: 0.5,
        }),
        ..hole(Point3::new(sx + 18.0, sy, h), 2.5, Head::Plain, End::Depth(2.5))
    })));
    f.push(Feature::Pattern {
        of: Source::Features(vec![tapped]),
        layout: Layout::Circular {
            origin: Point3::new(sx, sy, 0.0),
            axis: Vec3::Z,
            count: 6,
            angle: dmath::TAU,
            incremental: false,
        },
    });
    // a port lofted out of the left wall, drilled through
    let square = |x: f64, s: f64| Profile {
        plane: frame(Point3::new(x, 55.0, 20.0), -Vec3::X, Vec3::Y),
        loops: vec![Profile::rectangle(Point2::new(-s, -s), 2.0 * s, 2.0 * s, 0)],
    };
    f.push(Feature::Loft(Box::new(Loft {
        profiles: vec![square(4.0, 11.0), square(-18.0, 6.0)],
        kind: LoftKind::Ruled,
        guides: LoftGuides::None,
        options: Default::default(),
        op: Combine::Add,
    })));
    f.push(Feature::Hole(Box::new(Hole {
        at: frame(Point3::new(-18.0, 55.0, 20.0), Vec3::X, Vec3::Y),
        ..hole(Point3::ORIGIN, 7.0, Head::Plain, End::Depth(30.0))
    })));
    // a rib up to a tilted work plane
    let plane = f.len();
    f.push(Feature::Plane(frame(
        Point3::new(107.0, 85.0, h + 9.0),
        Vec3::new(0.05, 0.0, 1.0),
        Vec3::X,
    )));
    f.push(Feature::Extrude {
        profile: Profile {
            plane: up(Point3::new(92.0, 83.5, h)),
            loops: vec![Profile::rectangle(Point2::ORIGIN, 30.0, 3.0, 0)],
        },
        extent: Extent::To {
            target: Target::Plane(plane),
            offset: 0.0,
        },
        op: Combine::Add,
    });
    // a countersunk hole between the bosses
    f.push(Feature::Hole(Box::new(hole(
        Point3::new(52.5, 85.0, h),
        4.5,
        Head::Countersink {
            diameter: 9.0,
            angle: dmath::FRAC_PI_2,
        },
        End::Through,
    ))));
    // a dimple, mirrored across the middle
    let dimple = f.len();
    f.push(ball(Point3::new(100.0, 15.0, h + 3.0), 5.0, Combine::Cut));
    f.push(Feature::Pattern {
        of: Source::Features(vec![dimple]),
        layout: Layout::Mirror {
            plane: frame(Point3::new(80.0, 0.0, 0.0), Vec3::X, Vec3::Y),
        },
    });
    // a slot across the spigot's top
    f.push(Feature::Extrude {
        profile: Profile {
            plane: frame(Point3::new(sx, sy, h + 21.0), -Vec3::Y, Vec3::X),
            loops: vec![Profile::rectangle(Point2::new(-6.0, 0.0), 12.0, 6.0, 0)],
        },
        extent: Extent::Symmetric(3.0),
        op: Combine::Cut,
    });
    Part { features: f }
}
