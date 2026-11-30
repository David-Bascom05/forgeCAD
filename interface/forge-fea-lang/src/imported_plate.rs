//! Midsurfaces of exact, rectangular, constant-thickness solids. Every boundary
//! face must belong to a skin, a straight perimeter wall or a full through-bore.
use forge_geom::{Curve, CurveGeom, Cylinder, Surface};
use forge_math::{Frame, Point3, UnitVec3, dmath, tol};
use forge_topo::{Body, CoedgeId, FaceId, LoopId, mass::MassProps};
use std::{cmp::Ordering, collections::BTreeSet};

#[derive(Debug)]
pub struct Plate {
    /// Outside skin used for trimming. Its outward normal is the frame's +Z.
    pub skin: FaceId,
    /// World frame on the skin. The midsurface is local z = -thickness/2.
    pub frame: Frame,
    pub thickness: f64,
    pub(crate) perimeter: [(Point3, FaceId); 4],
    pub(crate) bottom: FaceId,
    pub bores: Vec<Bore>,
}

#[derive(Debug)]
pub struct Bore {
    pub side: FaceId,
    /// World-space intersection of the bore axis with the midsurface, in mm.
    pub center: Point3,
    pub radius: f64,
}

fn point_order(a: &Point3, b: &Point3) -> Ordering {
    a.x.total_cmp(&b.x)
        .then(a.y.total_cmp(&b.y))
        .then(a.z.total_cmp(&b.z))
}

fn positive(n: UnitVec3) -> bool {
    let v = n.get();
    let mut dominant = v.x;
    for component in [v.y, v.z] {
        if component.abs() > dominant.abs() {
            dominant = component;
        }
    }
    dominant > 0.
}

fn parallel(a: UnitVec3, b: UnitVec3) -> bool {
    a.cross(b).length() <= tol::ANGULAR
}

fn outward(body: &Body, face: FaceId) -> UnitVec3 {
    let f = body.face(face);
    let Surface::Plane(p) = f.surface else {
        unreachable!()
    };
    if f.same_sense { p.frame.z() } else { -p.frame.z() }
}

fn neighbor(body: &Body, coedge: CoedgeId) -> Result<FaceId, String> {
    let edge = body.edge(body.coedge(coedge).edge);
    let [a, b] = &edge.coedges[..] else {
        return Err("imported plate requires a closed two-sided edge".into());
    };
    Ok(body.coedge_face(if *a == coedge { *b } else { *a }))
}

struct Rectangle {
    corners: [Point3; 4],
    walls: BTreeSet<FaceId>,
    side_faces: [FaceId; 4],
    widths: [f64; 2],
}

fn rectangle(body: &Body, face: FaceId) -> Result<Rectangle, String> {
    let f = body.face(face);
    let Surface::Plane(p) = f.surface else {
        unreachable!()
    };
    let edges: Vec<_> = body.lp(f.loops[0]).coedges().collect();
    if edges.len() != 4 {
        return Err("imported plate needs exactly four straight outer skin edges".into());
    }
    let mut corners = [Point3::ORIGIN; 4];
    let mut walls = BTreeSet::new();
    let mut side_faces = [face; 4];
    for (i, c) in edges.into_iter().enumerate() {
        let Curve::Line(line) = body.edge(body.coedge(c).edge).curve else {
            return Err("imported plate outer trim must be straight".into());
        };
        let corner = body.vertex(body.coedge_start(c)).point;
        if p.frame.point_to_local(corner).z.abs() > tol::LINEAR
            || p.frame.z().dot(line.dir).abs() > tol::ANGULAR
        {
            return Err("imported plate outer trim leaves its skin plane".into());
        }
        corners[i] = corner;
        let side = neighbor(body, c)?;
        walls.insert(side);
        side_faces[i] = side;
    }
    let sides = std::array::from_fn::<_, 4, _>(|i| corners[(i + 1) % 4] - corners[i]);
    if walls.len() != 4
        || sides.iter().any(|v| v.length() <= tol::MIN_LENGTH)
        || (sides[0] + sides[2]).length() > tol::LINEAR
        || (sides[1] + sides[3]).length() > tol::LINEAR
        || sides[0].dot(sides[1]).abs() > tol::ANGULAR * sides[0].length() * sides[1].length()
    {
        return Err("imported plate outer trim must be a rectangle".into());
    }
    Ok(Rectangle {
        corners,
        walls,
        side_faces,
        widths: [sides[0].length(), sides[1].length()],
    })
}

/// A skin rim must traverse one full circle monotonically. Split arcs are valid
/// when all of them lie on this cylinder and join through the same side face.
fn rim(body: &Body, lp: LoopId, frame: Frame) -> Result<(FaceId, Point3), String> {
    let mut edges = body.lp(lp).coedges();
    let first = edges.next().ok_or("imported plate has an empty bore rim")?;
    let side = neighbor(body, first)?;
    let f = body.face(side);
    let Surface::Cylinder(cyl) = f.surface else {
        return Err("imported plate requires cylindrical through-bores".into());
    };
    if f.same_sense
        || !cyl.radius.is_finite()
        || cyl.radius <= tol::MIN_LENGTH
        || !parallel(cyl.frame.z(), frame.z())
    {
        return Err("imported plate bore must be inward-facing, straight and normal to both skins".into());
    }
    let center = axis_at(&cyl, frame);
    let mut angle = 0.;
    let mut previous_sign = None;
    for c in std::iter::once(first).chain(edges) {
        let co = body.coedge(c);
        let edge = body.edge(co.edge);
        let Curve::Circle(circle) = edge.curve else {
            return Err("imported plate bore rims must consist of exact circular arcs".into());
        };
        let span = edge.range.hi - edge.range.lo;
        let sign = (circle.frame.z().dot(frame.z()) > 0.) == co.forward;
        if neighbor(body, c)? != side
            || !parallel(circle.frame.z(), frame.z())
            || !tol::same_point(circle.frame.origin, center)
            || (circle.radius - cyl.radius).abs() > tol::LINEAR
            || !(span > 0. && span <= dmath::TAU + tol::ANGULAR)
            || previous_sign.is_some_and(|value| value != sign)
        {
            return Err("imported plate has a partial, displaced or split-wall bore rim".into());
        }
        previous_sign = Some(sign);
        angle += span;
    }
    if (angle - dmath::TAU).abs() > tol::ANGULAR {
        return Err("imported plate bore rim must make exactly one revolution".into());
    }
    Ok((side, center))
}

fn axis_at(cyl: &Cylinder, plane: Frame) -> Point3 {
    let axis = cyl.frame.z();
    cyl.frame.origin + axis * (plane.z().dot(plane.origin - cyl.frame.origin) / plane.z().dot(axis))
}

fn check_walls(body: &Body, plate: &Plate, opposite: FaceId, rect: &Rectangle) -> Result<(), String> {
    let on_skin = |p: Point3| {
        let z = plate.frame.point_to_local(p).z;
        [z.abs() <= tol::LINEAR, (z + plate.thickness).abs() <= tol::LINEAR]
    };
    for &side in rect.walls.iter().chain(plate.bores.iter().map(|b| &b.side)) {
        let f = body.face(side);
        let is_bore = matches!(f.surface, Surface::Cylinder(_));
        if !is_bore
            && (!matches!(f.surface, Surface::Plane(_))
                || outward(body, side).dot(plate.frame.z()).abs() > tol::ANGULAR
                || f.loops.len() != 1
                || body.lp(f.loops[0]).coedges().len() != 4)
        {
            return Err("imported plate perimeter wall is stepped, tapered or split".into());
        }
        for &lp in &f.loops {
            for c in body.lp(lp).coedges() {
                if let Surface::Plane(p) = f.surface {
                    let point = body.vertex(body.coedge_start(c)).point;
                    if p.frame.point_to_local(point).z.abs() > tol::LINEAR {
                        return Err("imported plate perimeter edge is off its wall plane".into());
                    }
                }
                let other = neighbor(body, c)?;
                if other == plate.skin || other == opposite {
                    continue;
                }
                let edge = body.edge(body.coedge(c).edge);
                let Curve::Line(line) = edge.curve else {
                    return Err("imported plate has an unsupported side trim".into());
                };
                let a = on_skin(body.vertex(edge.start).point);
                let b = on_skin(body.vertex(edge.end).point);
                if (is_bore && other != side)
                    || (!is_bore && !rect.walls.contains(&other))
                    || !parallel(line.dir, plate.frame.z())
                    || !((a[0] && b[1]) || (a[1] && b[0]))
                {
                    return Err("imported plate wall does not connect its two skins directly".into());
                }
            }
        }
    }
    Ok(())
}

fn check_bore_clearance(bores: &[Bore], rect: &Rectangle) -> Result<(), String> {
    let [w, h] = rect.widths;
    let x = (rect.corners[1] - rect.corners[0]) / w;
    let y = (rect.corners[3] - rect.corners[0]) / h;
    let mut disks = Vec::with_capacity(bores.len());
    for bore in bores {
        let p = bore.center - rect.corners[0];
        let (a, b, r) = (p.dot(x), p.dot(y), bore.radius);
        if a.min(w - a).min(b).min(h - b) <= r + tol::LINEAR {
            return Err("imported plate bore touches or leaves the rectangular perimeter".into());
        }
        disks.push((a, b, r));
    }
    disks.sort_by(|a, b| (a.0 - a.2).total_cmp(&(b.0 - b.2)));
    for (i, &(x, y, r)) in disks.iter().enumerate() {
        for &(a, b, s) in &disks[i + 1..] {
            if a - s > x + r + tol::LINEAR {
                break;
            }
            let (dx, dy) = (a - x, b - y);
            let clearance = r + s + tol::LINEAR;
            if dx * dx + dy * dy <= clearance * clearance {
                return Err("imported plate through-bores intersect or touch".into());
            }
        }
    }
    Ok(())
}

fn certify_pair(
    body: &Body,
    top: FaceId,
    bottom: FaceId,
    holes: usize,
    mass: &MassProps,
    thin: bool,
) -> Result<Plate, String> {
    let n = outward(body, top);
    let upper = rectangle(body, top)?;
    let lower = rectangle(body, bottom)?;
    let Surface::Plane(upper_plane) = body.face(top).surface else {
        unreachable!()
    };
    let Surface::Plane(lower_plane) = body.face(bottom).surface else {
        unreachable!()
    };
    let corner = *upper.corners.iter().min_by(|a, b| point_order(a, b)).unwrap();
    // The decoded analytic planes define the gauge; tolerant trim vertices only
    // choose its in-plane origin.
    let origin = corner - n * n.dot(corner - upper_plane.frame.origin);
    let frame = Frame::from_z(origin, n);
    let thickness = n.dot(origin - lower_plane.frame.origin);
    if !thickness.is_finite() || thickness <= tol::MIN_LENGTH {
        return Err("imported prism cap separation is invalid".into());
    }
    if thin && thickness + tol::LINEAR >= upper.widths[0].min(upper.widths[1]) {
        return Err("imported plate requires a unique thin axis".into());
    }
    if upper.walls != lower.walls
        || !upper
            .walls
            .iter()
            .all(|&w| w != top && w != bottom && matches!(body.face(w).surface, Surface::Plane(_)))
        || !upper.corners.iter().all(|p| {
            lower
                .corners
                .iter()
                .any(|q| tol::same_point(*p - n * thickness, *q))
        })
    {
        return Err("imported plate skins do not have matching translated rectangular trims".into());
    }
    let mut upper_sides = BTreeSet::new();
    let mut bores = Vec::with_capacity(holes);
    for &lp in body.face(top).loops.iter().skip(1) {
        let (side, center) = rim(body, lp, frame)?;
        let Surface::Cylinder(cyl) = body.face(side).surface else {
            unreachable!()
        };
        if !upper_sides.insert(side) {
            return Err("imported plate has a repeated bore wall".into());
        }
        bores.push(Bore {
            side,
            center: center - n * (thickness / 2.),
            radius: cyl.radius,
        });
    }
    let lower_frame = Frame::from_z(origin - n * thickness, n);
    let mut lower_sides = BTreeSet::new();
    for &lp in body.face(bottom).loops.iter().skip(1) {
        lower_sides.insert(rim(body, lp, lower_frame)?.0);
    }
    if upper_sides != lower_sides {
        return Err("imported plate bore does not join both skins".into());
    }
    bores.sort_by(|a, b| point_order(&a.center, &b.center));
    check_bore_clearance(&bores, &upper)?;
    let area = upper.widths[0] * upper.widths[1]
        - bores.iter().map(|b| dmath::PI * b.radius * b.radius).sum::<f64>();
    let agrees = |actual: f64, expected: f64| (actual - expected).abs() <= 1e-8 * expected;
    if !(area > 0.
        && agrees(mass.volume, area * thickness)
        && [top, bottom]
            .iter()
            .all(|id| mass.faces.iter().any(|(f, a)| f == id && agrees(*a, area))))
    {
        return Err(
            "imported plate analytic skin area or gauge disagrees with exact solid mass properties".into(),
        );
    }
    let plate = Plate {
        skin: top,
        frame,
        thickness,
        perimeter: std::array::from_fn(|i| (upper.corners[i], upper.side_faces[i])),
        bottom,
        bores,
    };
    check_walls(body, &plate, bottom, &upper)?;
    Ok(plate)
}

/// Extract the trimmed plate using the mass properties of this same exact solid.
pub fn extract_with_mass(body: &Body, mass: &MassProps) -> Result<Plate, String> {
    let mut results = collect_axes(body, mass, true)?;
    if results.len() != 1 {
        return Err("imported plate has ambiguous skin pairs".into());
    }
    Ok(results.pop().unwrap())
}

pub(crate) fn collect_axes(body: &Body, mass: &MassProps, thin: bool) -> Result<Vec<Plate>, String> {
    if body.shells.len() != 1 {
        return Err("imported plate requires one connected closed shell".into());
    }
    let mut planes = Vec::new();
    let mut holes = 0usize;
    for id in body.face_ids() {
        match body.face(id).surface {
            Surface::Plane(_) => planes.push(id),
            Surface::Cylinder(_) => holes += 1,
            ref s => return Err(format!("imported plate does not support {} surfaces", s.kind())),
        }
    }
    if planes.len() != 6 {
        return Err("imported plate requires six planar faces and only complete cylindrical through-bores; blind bores and extra walls are unsupported".into());
    }
    if let Some(problem) = forge_topo::check(body).first() {
        return Err(format!("invalid imported plate solid: {}", problem.reason()));
    }
    // Imported topology can carry enlarged edge/vertex tolerances. Certify the
    // actual trim endpoints against the extraction tolerance before using them.
    for id in body.edge_ids() {
        let edge = body.edge(id);
        if !matches!(edge.curve, Curve::Line(_) | Curve::Circle(_))
            || !tol::same_point(edge.curve.eval(edge.range.lo), body.vertex(edge.start).point)
            || !tol::same_point(edge.curve.eval(edge.range.hi), body.vertex(edge.end).point)
        {
            return Err("imported plate has unsupported or off-vertex analytic trims".into());
        }
    }
    let mut results = Vec::new();
    let mut reason =
        String::from("imported plate needs opposed parallel skins with one rim per through-bore");
    for &top in &planes {
        let n = outward(body, top);
        if !positive(n) || body.face(top).loops.len() != holes + 1 {
            continue;
        }
        for &bottom in &planes {
            let m = outward(body, bottom);
            if n.dot(m) >= 0. || !parallel(n, m) || body.face(bottom).loops.len() != holes + 1 {
                continue;
            }
            match certify_pair(body, top, bottom, holes, mass, thin) {
                Ok(plate) => results.push(plate),
                Err(e) => reason = e,
            }
        }
    }
    if results.is_empty() {
        return Err(reason);
    }
    Ok(results)
}

pub fn extract(body: &Body) -> Result<Plate, String> {
    let mass = forge_topo::mass::mass(body).map_err(|e| format!("imported plate mass properties: {e}"))?;
    extract_with_mass(body, &mass)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn build(src: &str) -> Body {
        let run = forge_lang::run(src, Default::default(), Default::default()).0;
        assert!(run.ok(), "{:?}", run.errors);
        run.body.unwrap()
    }

    fn slab(plane: &str, depth: f64, circles: &str) -> Body {
        build(&format!(
            "sketch p(on: {plane}) {{\n perimeter = rect(corner: (-4,-6), size: (30,20))\n{circles}}}\nblank = extrude(p, {depth})\n"
        ))
    }

    #[test]
    fn tilted_skins_and_two_through_bores_give_world_centers_and_gauge() {
        let doc = "sketch datum(on: xz) {\n a = pt(0,0)\n b = pt(1,1)\n}\n";
        let features = "sketch p(on: plane(at: datum.a, normal: axis(datum.a, datum.b), x: Y)) {\n rim = rect(corner: (-4,-6), size: (30,20))\n first = circle((1,2),2)\n second = circle((12,3),3)\n}\nblank = extrude(p, 2)\n";
        let body = build(&format!("{doc}{features}"));
        let plate = extract(&body).unwrap();
        assert!((plate.thickness - 2.).abs() < 1e-9);
        assert!(plate.frame.z().get().x.abs() > 0.6 && plate.frame.z().get().z.abs() > 0.6);
        assert_eq!(plate.bores.len(), 2);
        let a = plate
            .bores
            .iter()
            .find(|b| (b.radius - 2.).abs() < tol::LINEAR)
            .unwrap();
        let b = plate
            .bores
            .iter()
            .find(|b| (b.radius - 3.).abs() < tol::LINEAR)
            .unwrap();
        assert!((a.center.distance(b.center) - 122_f64.sqrt()).abs() < 1e-9);
        for bore in &plate.bores {
            assert!((plate.frame.point_to_local(bore.center).z + 1.).abs() < 1e-9);
        }
    }

    #[test]
    fn thin_boxes_use_the_unique_small_dimension_and_positive_outward_skin() {
        let plate = extract(&slab("xy", -2., "")).unwrap();
        assert_eq!(plate.frame.z(), UnitVec3::Z);
        assert_eq!(plate.frame.origin, Point3::new(-4., -6., 0.));
        assert!((plate.thickness - 2.).abs() < 1e-9);
        assert!(plate.bores.is_empty());
        let tied = slab("xy", 20., "");
        assert!(extract(&tied).unwrap_err().contains("unique thin axis"));
    }

    #[test]
    fn blind_stepped_and_tapered_bores_cannot_supply_a_midsurface() {
        let src = "sketch p(on: xy) {\n rim = rect(corner: (0,0), size: (32,24))\n}\nblank = extrude(p, 4)\nsketch s(on: blank.end) {\n a = pt(12,10)\n}\n";
        for cut in [
            "depth: 2",
            "depth: thru, csink: (9,90deg)",
            "depth: thru, cbore: (9,1)",
        ] {
            let body = build(&format!("{src}bore = hole(at: s.a, d: 6, {cut})\n"));
            assert!(extract(&body).is_err(), "{cut}");
        }
    }

    #[test]
    fn a_wedge_with_two_nonparallel_broad_faces_is_refused() {
        let body =
            build("sketch p(on: xz) {\n r = poly([(0,0),(30,0),(30,4),(0,2)])\n}\nblank = extrude(p, 20)\n");
        assert!(extract(&body).is_err());
    }

    #[test]
    fn split_circular_trim_arcs_still_bound_one_complete_through_bore() {
        let mut body = slab("xy", 2., " aperture = circle((3,2),3)\n");
        let before = extract(&body).unwrap();
        let ring = body
            .edge_ids()
            .find(|&id| matches!(body.edge(id).curve, Curve::Circle(_)))
            .unwrap();
        let edge = body.edge(ring).clone();
        let t = (edge.range.lo + edge.range.hi) / 2.;
        let v = body.add_vertex(edge.curve.eval(t), edge.name.with_str("middle"));
        let a = body.add_edge(
            edge.curve.clone(),
            forge_math::Interval::new(edge.range.lo, t),
            edge.start,
            v,
            edge.name.with(1),
        );
        let b = body.add_edge(
            edge.curve.clone(),
            forge_math::Interval::new(t, edge.range.hi),
            v,
            edge.end,
            edge.name.with(2),
        );
        for &c in &edge.coedges {
            let l = body.coedge(c).lp;
            let f = body.lp(l).face;
            let mut uses = Vec::new();
            for k in body.lp(l).coedges() {
                let co = body.coedge(k);
                if co.edge != ring {
                    uses.push((co.edge, co.forward));
                } else if co.forward {
                    uses.extend([(a, true), (b, true)]);
                } else {
                    uses.extend([(b, false), (a, false)]);
                }
            }
            body.replace_loop(f, l, &uses);
        }
        let reordered = body.compact().into_canonical();
        let after = extract(&reordered).unwrap();
        assert_eq!(after.frame, before.frame);
        assert_eq!(after.thickness, before.thickness);
        assert_eq!(
            (after.bores[0].center, after.bores[0].radius),
            (before.bores[0].center, before.bores[0].radius)
        );
    }

    #[test]
    fn valid_opening_and_both_skins_must_agree_with_the_exact_solid() {
        let body = slab("xy", 2., " aperture = circle((3,2),3)\n");
        let mut mass = forge_topo::mass::mass(&body).unwrap();
        mass.volume *= 1.0001;
        assert!(
            extract_with_mass(&body, &mass)
                .unwrap_err()
                .contains("mass properties")
        );
    }
}
