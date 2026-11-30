use crate::*;
use forge_math::rng::Rng;
use forge_math::{Frame, Point2, dmath};

fn p(x: f64, y: f64) -> Point2 {
    Point2::new(x, y)
}

fn line_ends(s: &Sketch, l: EntityId) -> (EntityId, EntityId) {
    match s.entity(l) {
        Some(Entity::Line { a, b }) => (a, b),
        _ => panic!(),
    }
}

/// Four lines with their own end points, joined by coincident constraints.
fn rectangle(s: &mut Sketch, w: f64, h: f64, lengths: bool) -> [EntityId; 4] {
    // rough corners so the solver has work to do
    let c = [
        p(0.3, -0.2),
        p(w - 0.4, 0.5),
        p(w + 0.2, h + 0.3),
        p(-0.5, h - 0.1),
    ];
    let lines: Vec<EntityId> = (0..4).map(|i| s.add_line_points(c[i], c[(i + 1) % 4])).collect();
    for i in 0..4 {
        let (_, end) = line_ends(s, lines[i]);
        let (start, _) = line_ends(s, lines[(i + 1) % 4]);
        s.add_constraint(Constraint::Coincident(end, start)).unwrap();
    }
    s.add_constraint(Constraint::Horizontal(lines[0])).unwrap();
    s.add_constraint(Constraint::Horizontal(lines[2])).unwrap();
    s.add_constraint(Constraint::Vertical(lines[1])).unwrap();
    s.add_constraint(Constraint::Vertical(lines[3])).unwrap();
    if lengths {
        s.add_constraint(Constraint::Length(lines[0], w)).unwrap();
        s.add_constraint(Constraint::Length(lines[1], h)).unwrap();
    }
    [lines[0], lines[1], lines[2], lines[3]]
}

fn all_met(s: &Sketch) -> bool {
    s.analyze().conflicting.is_empty()
}

#[test]
fn fully_constrained_rectangle() {
    let mut s = Sketch::new(Frame::WORLD);
    let l = rectangle(&mut s, 40.0, 25.0, true);
    let corner = line_ends(&s, l[0]).0;
    s.move_point(corner, p(0.0, 0.0)).unwrap();
    s.add_constraint(Constraint::Fixed(corner)).unwrap();
    let r = s.solve();
    assert_eq!(r.status, Status::Solved, "{r:?}");
    let a = s.analyze();
    assert_eq!(a.dof, 0);
    assert!(a.redundant.is_empty(), "{a:?}");
    assert_eq!(a.fully_constrained.len(), s.entity_ids().count());
    let far = line_ends(&s, l[1]).1;
    assert!(s.point(far).distance(p(40.0, 25.0)) < 1e-9, "{:?}", s.point(far));
    assert!(s.is_fully_constrained());
}

#[test]
fn under_constrained_triangle_moves_little() {
    let mut s = Sketch::new(Frame::WORLD);
    let pts = [
        s.add_point(p(0.0, 0.0)),
        s.add_point(p(10.0, 0.0)),
        s.add_point(p(4.0, 7.0)),
    ];
    let lines: Vec<EntityId> = (0..3)
        .map(|i| s.add_line(pts[i], pts[(i + 1) % 3]).unwrap())
        .collect();
    s.add_constraint(Constraint::Fixed(pts[0])).unwrap();
    s.add_constraint(Constraint::Length(lines[0], 12.0)).unwrap();
    let r = s.solve();
    assert_eq!(r.status, Status::Solved);
    let a = s.analyze();
    assert_eq!(a.dof, 3);
    assert!(a.fully_constrained.contains(&pts[0]));
    assert!(!a.fully_constrained.contains(&pts[2]));
    // only the constrained line stretched; the apex stayed where it was
    assert_eq!(s.point(pts[2]), p(4.0, 7.0));
    assert!(
        s.point(pts[1]).distance(p(12.0, 0.0)) < 1e-9,
        "{:?}",
        s.point(pts[1])
    );
}

#[test]
fn redundant_constraint_is_named() {
    let mut s = Sketch::new(Frame::WORLD);
    let l = rectangle(&mut s, 20.0, 10.0, true);
    let par = s.add_constraint(Constraint::Parallel(l[0], l[2])).unwrap();
    assert_eq!(s.solve().status, Status::Solved);
    let a = s.analyze();
    assert!(a.redundant.contains(&par), "{a:?}");
    assert!(a.conflicting.is_empty());
}

#[test]
fn conflicting_constraints_are_named() {
    let mut s = Sketch::new(Frame::WORLD);
    let l = s.add_line_points(p(0.0, 0.0), p(10.0, 0.0));
    let a = s.add_constraint(Constraint::Length(l, 10.0)).unwrap();
    let b = s.add_constraint(Constraint::Length(l, 12.0)).unwrap();
    assert_eq!(s.solve().status, Status::NotConverged);
    let an = s.analyze();
    assert!(
        an.conflicting.contains(&a) && an.conflicting.contains(&b),
        "{an:?}"
    );
    assert!(an.redundant.contains(&a) && an.redundant.contains(&b));
}

/// A slot: two horizontal lines tangent to two equal end arcs.
fn slot(s: &mut Sketch, len: f64, r: f64) -> Vec<EntityId> {
    let c1 = s.add_point(p(0.2, 0.1));
    let c2 = s.add_point(p(len + 0.5, -0.3));
    let tl = s.add_point(p(0.0, r + 0.4));
    let tr = s.add_point(p(len - 0.3, r));
    let br = s.add_point(p(len + 0.2, -r + 0.2));
    let bl = s.add_point(p(-0.1, -r - 0.3));
    let top = s.add_line(tr, tl).unwrap();
    let bottom = s.add_line(bl, br).unwrap();
    let right = s.add_arc(c2, br, tr, true).unwrap();
    let left = s.add_arc(c1, tl, bl, true).unwrap();
    for (line, arc) in [(top, right), (top, left), (bottom, right), (bottom, left)] {
        s.add_constraint(Constraint::Tangent(line, arc)).unwrap();
    }
    s.add_constraint(Constraint::Fixed(c1)).unwrap();
    s.add_constraint(Constraint::Distance(c1, c2, len)).unwrap();
    s.add_constraint(Constraint::Horizontal(top)).unwrap();
    s.add_constraint(Constraint::Radius(left, r)).unwrap();
    s.add_constraint(Constraint::Equal(left, right)).unwrap();
    vec![top, bottom, right, left, c1, c2]
}

#[test]
fn tangent_slot_becomes_a_profile() {
    let (len, r) = (30.0, 6.0);
    let mut s = Sketch::new(Frame::WORLD);
    slot(&mut s, len, r);
    let rep = s.solve();
    assert_eq!(rep.status, Status::Solved, "{rep:?}");
    let a = s.analyze();
    assert_eq!(a.dof, 0, "{a:?}");
    let ps = profiles(&s).unwrap();
    assert_eq!(ps.len(), 1);
    assert_eq!(ps[0].loops.len(), 1);
    assert!(ps[0].normalized().is_ok());
    let want = 2.0 * r * len + dmath::PI * r * r;
    assert!((ps[0].area() - want).abs() < 1e-7, "{} vs {want}", ps[0].area());
}

#[test]
fn plate_with_hole_and_island() {
    let mut s = Sketch::new(Frame::WORLD);
    rectangle(&mut s, 50.0, 30.0, true);
    let c = s.add_point(p(25.0, 15.0));
    s.add_circle(c, 8.0).unwrap();
    let c2 = s.add_point(p(25.0, 15.0));
    let island = s.add_circle(c2, 3.0).unwrap();
    let construction = s.add_line_points(p(-10.0, -10.0), p(100.0, 100.0));
    s.set_construction(construction, true).unwrap();
    assert_eq!(s.solve().status, Status::Solved);
    let ps = profiles(&s).unwrap();
    assert_eq!(ps.len(), 2, "plate with a hole, plus the island inside the hole");
    let plate = ps.iter().find(|p| p.loops.len() == 2).unwrap();
    assert!((plate.area() - (50.0 * 30.0 - dmath::PI * 64.0)).abs() < 1e-6);
    let isl = ps.iter().find(|p| p.loops.len() == 1).unwrap();
    assert_eq!(isl.loops[0].segments[0].1, island.0);
}

#[test]
fn extraction_errors() {
    let mut s = Sketch::new(Frame::WORLD);
    let a = s.add_point(p(0.0, 0.0));
    let b = s.add_point(p(10.0, 0.0));
    let c = s.add_point(p(5.0, 8.0));
    s.add_line(a, b).unwrap();
    let l2 = s.add_line(b, c).unwrap();
    assert!(matches!(profiles(&s), Err(ExtractError::OpenChain { .. })));
    // a bow tie crosses itself
    let mut t = Sketch::new(Frame::WORLD);
    let q = [
        t.add_point(p(0.0, 0.0)),
        t.add_point(p(10.0, 10.0)),
        t.add_point(p(10.0, 0.0)),
        t.add_point(p(0.0, 10.0)),
    ];
    for i in 0..4 {
        t.add_line(q[i], q[(i + 1) % 4]).unwrap();
    }
    assert!(matches!(profiles(&t), Err(ExtractError::SelfIntersection { .. })));
    let _ = l2;
    assert_eq!(profiles(&Sketch::new(Frame::WORLD)), Err(ExtractError::Empty));
}

#[test]
fn drag_follows_the_mouse() {
    let mut s = Sketch::new(Frame::WORLD);
    let l = rectangle(&mut s, 20.0, 10.0, false);
    let corner = line_ends(&s, l[0]).0;
    s.add_constraint(Constraint::Fixed(corner)).unwrap();
    assert_eq!(s.solve().status, Status::Solved);
    let far = line_ends(&s, l[1]).1;
    let target = p(35.0, 18.0);
    let r = s.drag(far, target).unwrap();
    assert_eq!(r.status, Status::Solved);
    assert!(s.point(far).distance(target) < 1e-9, "{:?}", s.point(far));
    assert!(all_met(&s));
    let fixed = s.point(corner);
    // the fixed corner did not move and the others squared up
    let (a, b) = line_ends(&s, l[0]);
    assert!((s.point(a).y - s.point(b).y).abs() < 1e-9);
    assert!(fixed.distance(s.point(corner)) == 0.0);
    // dragging a fixed point snaps back
    let r = s.drag(corner, p(-5.0, -5.0)).unwrap();
    assert_eq!(r.status, Status::Solved);
    assert!(s.point(corner).distance(fixed) < 1e-9);
}

#[test]
fn drag_all_carries_a_line_and_pulls_a_rim() {
    // a free line carried whole: both ends land where they were sent, it stays level
    let mut s = Sketch::new(Frame::WORLD);
    let (a, b) = (s.add_point(p(0.0, 0.0)), s.add_point(p(10.0, 0.0)));
    let l = s.add_line(a, b).unwrap();
    s.add_constraint(Constraint::Horizontal(l)).unwrap();
    assert_eq!(s.solve().status, Status::Solved);
    let r = s.drag_all(&[(a, p(5.0, 7.0)), (b, p(15.0, 7.0))], None).unwrap();
    assert_eq!(r.status, Status::Solved);
    assert!(s.point(a).distance(p(5.0, 7.0)) < 1e-9);
    assert!(s.point(b).distance(p(15.0, 7.0)) < 1e-9);
    assert!(all_met(&s));
    // a rim pulled out: the radius follows, the centre stays
    let c = s.add_point(p(30.0, 0.0));
    let k = s.add_circle(c, 4.0).unwrap();
    s.add_constraint(Constraint::Fixed(c)).unwrap();
    assert_eq!(s.solve().status, Status::Solved);
    let r = s.drag_all(&[], Some((k, 9.0))).unwrap();
    assert_eq!(r.status, Status::Solved);
    assert!((s.radius(k) - 9.0).abs() < 1e-9);
    assert!(s.point(c).distance(p(30.0, 0.0)) < 1e-9);
    // a radius held by its constraint stays: the pull can't win
    s.add_constraint(Constraint::Radius(k, 9.0)).unwrap();
    s.drag_all(&[], Some((k, 2.0))).unwrap();
    assert!((s.radius(k) - 9.0).abs() < 1e-6, "{}", s.radius(k));
    assert!(all_met(&s));
    // no constraint left behind
    assert_eq!(s.constraint_ids().count(), 3);
    assert!(s.drag_all(&[], Some((l, 2.0))).is_err());
    assert_eq!(s.constraint_ids().count(), 3);
}

#[test]
fn perturbed_sketches_resolve() {
    let mut r = Rng::new(900);
    let mut base = Sketch::new(Frame::WORLD);
    slot(&mut base, 25.0, 5.0);
    let l = rectangle(&mut base, 80.0, 40.0, true);
    let c = base.add_point(p(60.0, 20.0));
    let circ = base.add_circle(c, 4.0).unwrap();
    base.add_constraint(Constraint::Tangent(l[1], circ)).unwrap();
    let mid = base.add_point(p(40.0, 0.0));
    base.add_constraint(Constraint::Midpoint(mid, l[0])).unwrap();
    let ang = base.add_line_points(p(10.0, 10.0), p(20.0, 15.0));
    base.add_constraint(Constraint::Angle(l[0], ang, 0.5)).unwrap();
    let pl = base.add_point(p(15.0, 30.0));
    base.add_constraint(Constraint::PointOnLine(pl, ang)).unwrap();
    assert_eq!(base.solve().status, Status::Solved);
    for _ in 0..40 {
        let mut s = base.clone();
        let jittered: Vec<f64> = s.params().iter().map(|&v| v + r.range(-0.5, 0.5)).collect();
        s.set_params(&jittered).unwrap();
        let rep = s.solve();
        assert_eq!(rep.status, Status::Solved, "{rep:?}");
        assert!(all_met(&s));
    }
}

#[test]
fn every_constraint_kind_solves() {
    let mut s = Sketch::new(Frame::WORLD);
    let a = s.add_line_points(p(0.0, 0.0), p(10.0, 1.0));
    let b = s.add_line_points(p(2.0, 5.0), p(9.0, 9.0));
    let (a0, a1) = line_ends(&s, a);
    let (b0, b1) = line_ends(&s, b);
    let c1 = s.add_point(p(20.0, 20.0));
    let k1 = s.add_circle(c1, 3.0).unwrap();
    let c2 = s.add_point(p(27.0, 21.0));
    let k2 = s.add_circle(c2, 2.0).unwrap();
    let c3 = s.add_point(p(20.5, 19.5));
    let k3 = s.add_circle(c3, 1.0).unwrap();
    let q = s.add_point(p(5.0, -3.0));
    let m1 = s.add_point(p(1.0, 8.0));
    let m2 = s.add_point(p(-1.0, 12.0));
    let on = s.add_point(p(23.5, 20.0));
    use Constraint::*;
    for c in [
        Fixed(a0),
        Horizontal(a),
        Length(a, 12.0),
        Perpendicular(a, b),
        Distance(a1, b0, 5.0),
        Equal(a, b),
        DistancePointLine(q, a, 4.0),
        HorizontalDistance(a0, q, 3.0),
        Diameter(k1, 7.0),
        Tangent(k1, k2),
        Concentric(k1, k3),
        Radius(k3, 1.5),
        VerticalDistance(a0, c1, 20.0),
        HorizontalDistance(a0, c1, 20.0),
        Symmetric(m1, m2, b),
        PointOnCircle(on, k2),
        Vertical(b),
        Coincident(b1, m1),
    ] {
        s.add_constraint(c).unwrap();
    }
    let rep = s.solve();
    assert_eq!(rep.status, Status::Solved, "{rep:?}");
    assert!(all_met(&s));
    assert!((s.point(q).y + 4.0).abs() < 1e-9, "kept the side q was on");
    let d = s.point(c1).distance(s.point(c2));
    assert!(
        (d - (s.radius(k1) + s.radius(k2))).abs() < 1e-9,
        "outer tangency kept"
    );
    assert!(s.point(m1).distance(s.point(b1)) < 1e-9);
}

#[test]
fn deterministic() {
    let build = || {
        let mut s = Sketch::new(Frame::WORLD);
        slot(&mut s, 20.0, 4.0);
        rectangle(&mut s, 50.0, 30.0, true);
        s.solve();
        s.params().iter().map(|v| v.to_bits()).collect::<Vec<_>>()
    };
    assert_eq!(build(), build());
}

#[test]
fn rejects_bad_constraints() {
    let mut s = Sketch::new(Frame::WORLD);
    let pt = s.add_point(p(0.0, 0.0));
    let l = s.add_line_points(p(0.0, 0.0), p(1.0, 0.0));
    assert_eq!(
        s.add_constraint(Constraint::Horizontal(pt)),
        Err(SketchError::WrongKind(pt))
    );
    assert_eq!(
        s.add_constraint(Constraint::Length(l, -1.0)),
        Err(SketchError::BadValue)
    );
    assert_eq!(
        s.add_constraint(Constraint::Coincident(pt, EntityId(99))),
        Err(SketchError::UnknownEntity(EntityId(99)))
    );
    let c = s.add_constraint(Constraint::Length(l, 2.0)).unwrap();
    s.remove_constraint(c).unwrap();
    assert_eq!(s.remove_constraint(c), Err(SketchError::UnknownConstraint(c)));
}

#[test]
fn implied_constraints_are_named_in_order() {
    let mut s = Sketch::new(Frame::WORLD);
    let l = rectangle(&mut s, 20.0, 10.0, true);
    let corner = line_ends(&s, l[0]).0;
    s.add_constraint(Constraint::Fixed(corner)).unwrap();
    assert_eq!(s.solve().status, Status::Solved);
    assert!(s.implied().is_empty());
    let par = s.add_constraint(Constraint::Parallel(l[0], l[2])).unwrap();
    let len = s.add_constraint(Constraint::Length(l[2], 20.0)).unwrap();
    let hor = s.add_constraint(Constraint::Horizontal(l[0])).unwrap();
    let fix = s.add_constraint(Constraint::Fixed(corner)).unwrap();
    assert_eq!(s.solve().status, Status::Solved);
    assert_eq!(s.implied(), vec![par, len, hor, fix]);
}

/// Solving after an earlier solve takes the groups that did not change and ends exactly where
/// a solve from scratch does.
#[test]
fn unchanged_groups_are_taken_from_the_last_solve() {
    let make = |w: f64| {
        let mut s = Sketch::new(Frame::WORLD);
        let a = rectangle(&mut s, 20.0, 10.0, true);
        let b = rectangle(&mut s, w, 5.0, true);
        s.add_constraint(Constraint::Fixed(line_ends(&s, a[0]).0))
            .unwrap();
        s.add_constraint(Constraint::Fixed(line_ends(&s, b[0]).0))
            .unwrap();
        s
    };
    let mut prev = make(30.0);
    assert_eq!(prev.solve().status, Status::Solved);
    for w in [30.0, 31.5] {
        let (mut fresh, mut warm) = (make(w), make(w));
        let r = fresh.solve();
        let rw = warm.solve_after(Some(&prev));
        assert_eq!(rw.status, Status::Solved);
        assert_eq!(
            fresh.params().iter().map(|v| v.to_bits()).collect::<Vec<_>>(),
            warm.params().iter().map(|v| v.to_bits()).collect::<Vec<_>>()
        );
        assert!(rw.iterations <= r.iterations);
        if w == 30.0 {
            assert_eq!(rw.iterations, 0, "nothing changed");
        }
    }
}

#[test]
fn a_spline_on_ordinary_points_solves_and_extracts() {
    let mut s = Sketch::new(Frame::WORLD);
    let pts: Vec<_> = [(0.0, 0.0), (10.0, 8.0), (20.0, 3.0), (30.0, 0.0)]
        .iter()
        .map(|&(x, y)| s.add_point(Point2::new(x, y)))
        .collect();
    let e = s.add_spline(&pts, false).unwrap();
    s.add_line(pts[3], pts[0]).unwrap();
    s.add_constraint(Constraint::Fixed(pts[0])).unwrap();
    s.add_constraint(Constraint::Distance(pts[0], pts[1], 15.0))
        .unwrap();
    assert_eq!(s.solve().status, Status::Solved);
    assert!((s.point(pts[0]).distance(s.point(pts[1])) - 15.0).abs() < 1e-9);
    // the curve follows its moved point
    let d = s.spline_samples(e, 200);
    let near = d
        .iter()
        .map(|p| p.distance(s.point(pts[1])))
        .fold(f64::MAX, f64::min);
    assert!(near < 0.2, "{near}");
    let ps = profiles(&s).unwrap();
    assert_eq!(ps.len(), 1);
    assert_eq!(ps[0].loops[0].segments.len(), 2);
}

#[test]
fn a_through_spline_takes_its_ends_slope_from_a_line() {
    let mut s = Sketch::new(Frame::WORLD);
    let (a, b) = (s.add_point(Point2::new(-5.0, 0.0)), s.add_point(Point2::ORIGIN));
    let l = s.add_line(a, b).unwrap();
    let (m, q) = (
        s.add_point(Point2::new(4.0, 3.0)),
        s.add_point(Point2::new(9.0, 1.0)),
    );
    let e = s.add_spline(&[b, m, q], false).unwrap();
    let dof = s.analyze().dof;
    assert_eq!(
        s.tangent_spline(e, l).unwrap(),
        None,
        "no row: its end slope is free"
    );
    assert_eq!(s.analyze().dof, dof);
    let c = s.curve(e).unwrap();
    let d = c.c.deriv(c.c.domain().lo).d1;
    assert!(d.y.abs() < 1e-12 && d.x > 0.0, "{d:?}");
}

#[test]
fn a_control_spline_keeps_its_first_leg_on_the_line() {
    let mut s = Sketch::new(Frame::WORLD);
    let (a, b) = (s.add_point(Point2::new(-5.0, 0.0)), s.add_point(Point2::ORIGIN));
    let l = s.add_line(a, b).unwrap();
    let pts = [
        b,
        s.add_point(Point2::new(3.0, 1.0)),
        s.add_point(Point2::new(6.0, 4.0)),
        s.add_point(Point2::new(9.0, 1.0)),
    ];
    let e = s.add_bspline(3, &pts, None, None, false).unwrap();
    s.tangent_spline(e, l).unwrap().unwrap();
    s.add_constraint(Constraint::Fixed(a)).unwrap();
    s.add_constraint(Constraint::Fixed(b)).unwrap();
    assert_eq!(s.solve().status, Status::Solved);
    let c = s.curve(e).unwrap();
    let d = c.c.deriv(c.c.domain().lo).d1;
    assert!(d.y.abs() < 1e-8 && d.x > 0.0, "{d:?}");
}

#[test]
fn an_elliptical_arc_holds_its_ends_and_a_line_touches_an_ellipse() {
    let mut s = Sketch::new(Frame::WORLD);
    let (c, m) = (s.add_point(Point2::ORIGIN), s.add_point(Point2::new(5.0, 0.0)));
    let (p, q) = (
        s.add_point(Point2::new(5.0, 0.2)),
        s.add_point(Point2::new(0.2, 3.0)),
    );
    let e = s.add_ellipse_arc(c, m, 3.0, p, q, true).unwrap();
    s.add_constraint(Constraint::Fixed(c)).unwrap();
    s.add_constraint(Constraint::Fixed(m)).unwrap();
    assert_eq!(s.solve().status, Status::Solved);
    let a = s.curve(e).unwrap();
    assert!(a.start().distance(s.point(p)) < 1e-9 && a.end().distance(s.point(q)) < 1e-9);

    let mut t = Sketch::new(Frame::WORLD);
    let (c, m) = (t.add_point(Point2::ORIGIN), t.add_point(Point2::new(5.0, 0.0)));
    let e = t.add_ellipse(c, m, 3.0).unwrap();
    let (a, b) = (
        t.add_point(Point2::new(-8.0, 4.0)),
        t.add_point(Point2::new(8.0, 4.0)),
    );
    let l = t.add_line(a, b).unwrap();
    for f in [c, m] {
        t.add_constraint(Constraint::Fixed(f)).unwrap();
    }
    t.add_constraint(Constraint::Horizontal(l)).unwrap();
    t.add_constraint(Constraint::EllipseMinor(e, 3.0)).unwrap();
    t.tangent_ellipse(l, e).unwrap();
    assert_eq!(t.solve().status, Status::Solved);
    assert!((t.point(a).y - 3.0).abs() < 1e-8, "{:?}", t.point(a));
}

/// Block-wise analysis is the dense one: on a sketch with a constrained rectangle, a slot, a
/// conflict, free points and lines, and circles fixed or loose, before and after solving.
#[test]
fn block_analysis_is_the_dense_analysis() {
    let mut rng = Rng::new(7);
    for round in 0..6 {
        let mut s = Sketch::new(Frame::WORLD);
        rectangle(&mut s, 40.0, 25.0, round % 2 == 0);
        slot(&mut s, 30.0, 6.0);
        let l = s.add_line_points(p(0.0, 50.0), p(10.0, 50.0));
        s.add_constraint(Constraint::Length(l, 10.0)).unwrap();
        if round % 3 == 0 {
            s.add_constraint(Constraint::Length(l, 12.0)).unwrap();
        }
        s.add_point(p(-5.0, -5.0));
        for k in 0..8 {
            let c = s.add_point(p(rng.range(-50.0, 50.0), rng.range(-50.0, 50.0)));
            let circle = s.add_circle(c, rng.range(1.0, 5.0)).unwrap();
            if (k + round) % 3 != 0 {
                s.add_constraint(Constraint::Fixed(c)).unwrap();
                s.add_constraint(Constraint::Radius(circle, 2.0)).unwrap();
            }
            if k % 4 == 1 {
                s.add_constraint(Constraint::Radius(circle, 2.0)).unwrap();
            }
        }
        assert_eq!(s.analyze(), s.analyze_dense(), "round {round}, before solving");
        s.solve();
        assert_eq!(s.analyze(), s.analyze_dense(), "round {round}, solved");
    }
}

/// Independent entities are analysed block by block: 400 fixed circles, which the dense
/// analysis took hours over, are one small block each.
#[test]
fn many_independent_circles_analyse_quickly() {
    let mut s = Sketch::new(Frame::WORLD);
    for i in 0..400 {
        let c = s.add_point(p(10.0 * i as f64, 0.0));
        let circle = s.add_circle(c, 2.0).unwrap();
        s.add_constraint(Constraint::Fixed(c)).unwrap();
        s.add_constraint(Constraint::Radius(circle, 2.0)).unwrap();
    }
    let a = s.analyze();
    assert_eq!(a.dof, 0);
    assert_eq!(a.fully_constrained.len(), 800);
}

/// A slot whose top arc runs the long way, so it dips into the slot and comes back up to its corner
/// 2° off the side line (the scale-programs session's classify-near-tangent.fg, from 8 DeepCAD
/// parts): the arc crosses the side 0.77 below the corner and meets it again there, a lobe 0.005
/// wide. The outline's chords sag past it, and the loop went on as simple; the solid's face crossed
/// itself, and a later join found it classified both ways. The exact crossing is the refusal.
#[test]
fn an_arc_crossing_its_side_just_short_of_their_corner_crosses_itself() {
    let mut s = Sketch::new(Frame::WORLD);
    let a = s.add_point(p(-20.0, 3.0));
    let b = s.add_point(p(-10.5, 65.0));
    let c = s.add_point(p(10.5, 65.0));
    let d = s.add_point(p(20.0, 3.0));
    let top = s.add_point(p(0.0, 63.0));
    let bottom = s.add_point(p(0.0, 0.0));
    s.add_line(a, b).unwrap();
    s.add_arc(top, b, c, true).unwrap();
    s.add_line(c, d).unwrap();
    s.add_arc(bottom, d, a, true).unwrap();
    assert!(
        matches!(profiles(&s), Err(ExtractError::SelfIntersection { .. })),
        "{:?}",
        profiles(&s).map(|p| p.len())
    );
}

mod arrangement {
    use super::*;
    use crate::arrange::{RegionError, faces, region_at};

    fn area(p: &forge_ops::Profile) -> f64 {
        p.area()
    }

    /// A w × h rectangle from the origin, its corners shared.
    fn rectangle(s: &mut Sketch, w: f64, h: f64, _: bool) -> [EntityId; 4] {
        let c = [p(0.0, 0.0), p(w, 0.0), p(w, h), p(0.0, h)].map(|q| s.add_point(q));
        [0, 1, 2, 3].map(|i| s.add_line(c[i], c[(i + 1) % 4]).unwrap())
    }

    /// A 40 × 20 rectangle and a circle of 8 about its right side's middle: the crossing
    /// `profiles` refuses, its three faces by a point in each.
    fn crossing() -> Sketch {
        let mut s = Sketch::new(Frame::WORLD);
        rectangle(&mut s, 40.0, 20.0, false);
        let c = s.add_point(p(40.0, 10.0));
        s.add_circle(c, 8.0).unwrap();
        s
    }

    #[test]
    fn overlapping_curves_give_the_face_a_point_is_in() {
        let s = crossing();
        assert!(crate::profiles(&s).is_err(), "profiles refuses the crossing");
        let pi = std::f64::consts::PI;
        let half = pi * 64.0 / 2.0;
        // the rectangle less the half-disc inside it
        let r = region_at(&s, &|_| true, p(10.0, 10.0)).unwrap();
        assert!((area(&r) - (800.0 - half)).abs() < 1e-6, "{}", area(&r));
        // the half-disc inside the rectangle
        let r = region_at(&s, &|_| true, p(37.0, 10.0)).unwrap();
        assert!((area(&r) - half).abs() < 1e-6, "{}", area(&r));
        // the half-disc outside it
        let r = region_at(&s, &|_| true, p(44.0, 10.0)).unwrap();
        assert!((area(&r) - half).abs() < 1e-6, "{}", area(&r));
        assert_eq!(
            region_at(&s, &|_| true, p(-5.0, 10.0)),
            Err(RegionError::Outside { at: p(-5.0, 10.0) })
        );
        assert_eq!(faces(&s, &|_| true).unwrap().len(), 3);
    }

    #[test]
    fn a_face_keeps_the_islands_inside_it_as_holes_and_dangling_lines_go() {
        let mut s = Sketch::new(Frame::WORLD);
        rectangle(&mut s, 40.0, 20.0, false);
        // a circle well inside, a line sticking in from the left edge, ending in the open
        let c = s.add_point(p(20.0, 10.0));
        s.add_circle(c, 3.0).unwrap();
        let (a, b) = (s.add_point(p(0.0, 5.0)), s.add_point(p(10.0, 5.0)));
        s.add_line(a, b).unwrap();
        let r = region_at(&s, &|_| true, p(30.0, 15.0)).unwrap();
        assert_eq!(r.loops.len(), 2, "the circle is a hole");
        let want = 800.0 - std::f64::consts::PI * 9.0;
        assert!((area(&r) - want).abs() < 1e-6, "{}", area(&r));
        // inside the island: the disc
        let r = region_at(&s, &|_| true, p(20.0, 10.0)).unwrap();
        assert!((area(&r) - std::f64::consts::PI * 9.0).abs() < 1e-6);
    }

    #[test]
    fn a_line_across_splits_the_face_and_pieces_keep_the_curves_id() {
        let mut s = Sketch::new(Frame::WORLD);
        let l = rectangle(&mut s, 40.0, 20.0, false);
        let (a, b) = (s.add_point(p(15.0, -5.0)), s.add_point(p(15.0, 25.0)));
        let cut = s.add_line(a, b).unwrap();
        let left = region_at(&s, &|_| true, p(5.0, 5.0)).unwrap();
        assert!((area(&left) - 300.0).abs() < 1e-9, "{}", area(&left));
        let ids: Vec<u64> = left.loops[0].segments.iter().map(|g| g.1).collect();
        const PIECE: u64 = 0xffff << 48;
        // the bottom's first piece keeps its plain id; the knife's piece inside, its second
        assert!(ids.contains(&l[0].0), "{ids:?}");
        assert!(
            ids.iter().any(|&i| i & !PIECE == cut.0 && i & PIECE != 0),
            "{ids:?}"
        );
        let right = region_at(&s, &|_| true, p(30.0, 5.0)).unwrap();
        assert!((area(&right) - 500.0).abs() < 1e-9);
        // construction takes no part
        s.set_construction(cut, true).unwrap();
        let whole = region_at(&s, &|_| true, p(5.0, 5.0)).unwrap();
        assert!((area(&whole) - 800.0).abs() < 1e-9);
    }

    #[test]
    fn lines_lying_along_each_other_are_refused() {
        let mut s = Sketch::new(Frame::WORLD);
        rectangle(&mut s, 40.0, 20.0, false);
        let (a, b) = (s.add_point(p(10.0, 0.0)), s.add_point(p(30.0, 0.0)));
        s.add_line(a, b).unwrap();
        assert!(matches!(
            region_at(&s, &|_| true, p(5.0, 5.0)),
            Err(RegionError::Overlap { .. })
        ));
    }
}
