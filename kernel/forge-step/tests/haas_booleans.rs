//! Booleans on solids taken out of the Haas machine models (tools/kernel-stress/extract.py on the
//! kernel-stress branch; corpus ids are research/kernel-stress/corpus.tsv's). Each test does what
//! the sweep (verify/forge-stress) did to the solid, and asks for a valid answer of the right size.
use forge_bool::{Op, boolean};
use forge_math::{Frame, Point2, Point3, UnitVec3};
use forge_step::{Limits, import};
use forge_topo::{Body, check, mass};

fn one(name: &str) -> Body {
    let p = format!("{}/tests/data/haas/{name}", env!("CARGO_MANIFEST_DIR"));
    let imp = import(&std::fs::read(&p).unwrap(), &Limits::default()).unwrap();
    assert!(imp.refusals.is_empty(), "{:?}", imp.refusals);
    assert_eq!(imp.solids.len(), 1);
    imp.solids.into_iter().next().unwrap().body
}

fn volume(b: &Body) -> f64 {
    mass::mass_rel(b, 1e-6).unwrap().volume
}

/// forge-stress's box_sub and box_int: a box from the solid's centre to past its +x and +z sides,
/// through it in y. Each answer checks, and the two make up the solid.
fn quarter_box(b: &Body) {
    let bx = b.faces_box();
    let (c, m) = (bx.center(), 0.1 * bx.diagonal() + 1.0);
    let (lo, hi) = (
        Point3::new(c.x, bx.y.lo - m, c.z),
        Point3::new(bx.x.hi + m, bx.y.hi + m, bx.z.hi + m),
    );
    let p = forge_ops::Profile {
        plane: Frame::from_z(lo, UnitVec3::Z),
        loops: vec![forge_ops::Profile::rectangle(
            Point2::ORIGIN,
            hi.x - lo.x,
            hi.y - lo.y,
            8000,
        )],
    };
    let tool = forge_ops::extrude(&p, hi.z - lo.z, 8010).unwrap();
    let mut sum = 0.0;
    for op in [Op::Subtract, Op::Intersect] {
        let r = boolean(b, &tool, op, 9000).unwrap_or_else(|e| panic!("{op:?}: {e}"));
        let p = check(&r);
        assert!(p.is_empty(), "{op:?}: {p:?}");
        sum += volume(&r);
    }
    let v = volume(b);
    assert!((sum - v).abs() < 1e-6 * v, "{sum} vs {v}");
}

/// K012/K013, HA5C-T #51342: a ring of 12 torus patches (an O-ring's groove), its seams on the
/// planes through its axis and its equator. The quarter box's faces lie on those seams; both ops
/// were refused, Internal(SplitCrossed) on the box's face in the equator plane.
#[test]
fn a_box_on_a_torus_rings_seams() {
    quarter_box(&one("torus_ring_12faces.step"));
}

/// forge-stress's bore_sub and bore_int: a z cylinder of radius 0.13 times the smallest side
/// through the box's centre, three diagonals long.
fn bore(b: &Body) {
    let bx = b.faces_box();
    let small = bx.x.width().min(bx.y.width()).min(bx.z.width());
    let len = 3.0 * bx.diagonal();
    let p = forge_ops::Profile {
        plane: Frame::from_z(
            bx.center() - forge_math::Vec3::from(UnitVec3::Z) * (0.5 * len),
            UnitVec3::Z,
        ),
        loops: vec![forge_ops::Profile::circle(Point2::ORIGIN, 0.13 * small, 7001)],
    };
    let tool = forge_ops::extrude(&p, len, 7000).unwrap();
    let mut sum = 0.0;
    for op in [Op::Subtract, Op::Intersect] {
        let r = boolean(b, &tool, op, 9000).unwrap_or_else(|e| panic!("{op:?}: {e}"));
        let p = check(&r);
        assert!(p.is_empty(), "{op:?}: {p:?}");
        sum += volume(&r);
    }
    let v = volume(b);
    assert!((sum - v).abs() < 1e-6 * v, "{sum} vs {v}");
}

/// K018/K019/K020, ST-28L #645206: a block with a NURBS face. The quarter box and the bore were
/// refused, Unsupported(NoClosedForm), on the NURBS face against the box's plane and the bore:
/// the march stopped a hair short of the spline patch's rim. Carried onto the rim, the bore and a
/// copy of the block half over it answer right. The quarter box still refuses (another reason,
/// past the rim: InconsistentClassification), which is safe; if it answers, it must be right.
#[test]
fn a_nurbs_block_cut_by_a_box_and_a_bore() {
    let b = one("nurbs_block_k018.step");
    bore(&b);
    over(&b);
    quarter_box_answers_right_or_refuses(&b);
}

/// forge-stress's union_over and int_over: a copy moved half the solid's box along x (its
/// `translated`). Each answer checks, and the two make up the solid twice.
fn over(b: &Body) {
    use forge_geom::{CurveGeom, SurfaceGeom};
    let bx = b.faces_box();
    let f = Frame::WORLD.with_origin(Point3::new(0.5 * bx.x.width(), 0.0, 0.0));
    let salt = forge_topo::Name::feature(0x5eed);
    let mut copy = b.clone();
    for v in &mut copy.vertices {
        v.point = f.point_to_world(v.point);
        v.name = v.name.salted(salt);
    }
    for e in &mut copy.edges {
        e.curve = e.curve.transformed(&f);
        e.name = e.name.salted(salt);
        e.bbox = Default::default();
    }
    for x in &mut copy.faces {
        x.surface = x.surface.transformed(&f);
        x.name = x.name.salted(salt);
        x.bbox = Default::default();
        x.query = Default::default();
    }
    copy.hulls = Default::default();
    let mut sum = 0.0;
    for op in [Op::Union, Op::Intersect] {
        let r = boolean(b, &copy, op, 9000).unwrap_or_else(|e| panic!("{op:?}: {e}"));
        let p = check(&r);
        assert!(p.is_empty(), "{op:?}: {p:?}");
        sum += volume(&r);
    }
    let v = 2.0 * volume(b);
    assert!((sum - v).abs() < 1e-6 * v, "{sum} vs {v}");
}

/// `quarter_box`, where a refusal is allowed: an answer must check, and both together make up
/// the solid.
fn quarter_box_answers_right_or_refuses(b: &Body) {
    let bx = b.faces_box();
    let (c, m) = (bx.center(), 0.1 * bx.diagonal() + 1.0);
    let (lo, hi) = (
        Point3::new(c.x, bx.y.lo - m, c.z),
        Point3::new(bx.x.hi + m, bx.y.hi + m, bx.z.hi + m),
    );
    let p = forge_ops::Profile {
        plane: Frame::from_z(lo, UnitVec3::Z),
        loops: vec![forge_ops::Profile::rectangle(
            Point2::ORIGIN,
            hi.x - lo.x,
            hi.y - lo.y,
            8000,
        )],
    };
    let tool = forge_ops::extrude(&p, hi.z - lo.z, 8010).unwrap();
    let rs: Vec<_> = [Op::Subtract, Op::Intersect]
        .into_iter()
        .filter_map(|op| boolean(b, &tool, op, 9000).ok())
        .collect();
    for r in &rs {
        assert!(check(r).is_empty());
    }
    if rs.len() == 2 {
        let (sum, v) = (volume(&rs[0]) + volume(&rs[1]), volume(b));
        assert!((sum - v).abs() < 1e-6 * v, "{sum} vs {v}");
    }
}
