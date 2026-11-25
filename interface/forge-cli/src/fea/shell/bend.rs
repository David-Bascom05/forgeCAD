//! Conforming midsurface of two trimmed planar walls and one constant-width cylindrical bend.
use super::{Controls, CutSet, skin_mesh};
use forge_geom::{Curve, Cylinder, Surface};
use forge_lang::sheet::SheetOut;
use forge_math::{Point3, dmath, tol};
use forge_topo::{Body, EdgeId, FaceId, mass::MassProps};
use std::collections::{BTreeMap, BTreeSet};

pub(super) struct Folded {
    pub points: Vec<Point3>,
    pub triangles: Vec<[u32; 3]>,
    pub sets: Vec<(String, Vec<u32>)>,
    holes: usize,
    cad_area: f64,
    sag: f64,
    radius: f64,
}

fn band_edges(
    body: &Body,
    walls: [FaceId; 2],
    bend: FaceId,
    angle: f64,
    cylinder: Cylinder,
) -> Result<[EdgeId; 2], String> {
    let face = body.face(bend);
    if face.loops.len() != 1 || body.lp(face.loops[0]).coedges().count() != 4 {
        return Err(
            "bend must have two straight tangent edges and two circular ends; trimmed bend unsupported"
                .into(),
        );
    }
    let mut seams = [None; 2];
    let mut ends = 0;
    for c in body.lp(face.loops[0]).coedges() {
        let co = body.coedge(c);
        let edge = body.edge(co.edge);
        let other = edge
            .coedges
            .iter()
            .find(|&&o| o != c)
            .ok_or("open bend skin edge")?;
        if let Some(w) = walls.iter().position(|&w| w == body.coedge_face(*other)) {
            if !matches!(&edge.curve,Curve::Line(l) if l.dir.dot(cylinder.frame.z().get()).abs() > 1.-1e-12)
                || seams[w].replace(co.edge).is_some()
            {
                return Err("expected one axial tangent edge per wall".into());
            }
        } else if matches!(&edge.curve,Curve::Circle(cc) if (cc.radius-cylinder.radius).abs() <= tol::LINEAR && cc.frame.z().dot(cylinder.frame.z().get()).abs() > 1.-1e-12)
            && (edge.range.hi - edge.range.lo - angle).abs() < 1e-9
        {
            ends += 1;
        } else {
            return Err("bend ends must be complete constant-station circular arcs".into());
        }
    }
    let [Some(a), Some(b)] = seams else {
        return Err("bend does not join the two selected wall skins".into());
    };
    if ends != 2 {
        return Err("expected two circular bend ends".into());
    }
    Ok([a, b])
}

fn add_band(
    model: &mut Folded,
    cylinder: Cylinder,
    seams: [Vec<u32>; 2],
    angle: f64,
    radius: f64,
    controls: &Controls,
    outward: bool,
) -> Result<(), String> {
    let [first, mut last] = seams;
    last.reverse();
    if first.len() < 2 || first.len() != last.len() {
        return Err("tangent edge subdivisions disagree".into());
    }
    let axis = cylinder.frame;
    let station = |p| axis.point_to_local(p);
    let a = station(model.points[first[0] as usize]);
    let b = station(model.points[last[0] as usize]);
    let turn = dmath::atan2(a.x * b.y - a.y * b.x, a.x * b.x + a.y * b.y);
    if (turn.abs() - angle).abs() > 1e-9 {
        return Err("bend angle disagrees with tangent wall placements".into());
    }
    let start = dmath::atan2(a.y, a.x);
    let radial_point = |theta: f64, z| {
        axis.point_to_world(Point3::new(
            radius * dmath::cos(theta),
            radius * dmath::sin(theta),
            z,
        ))
    };
    for (&i, &j) in first.iter().zip(&last) {
        let p = model.points[i as usize];
        let q = model.points[j as usize];
        let z = station(p).z;
        if p.distance(radial_point(start, z)) > tol::LINEAR
            || q.distance(radial_point(start + turn, z)) > tol::LINEAR
        {
            return Err("midsurface tangent nodes do not coincide with the analytical bend".into());
        }
    }
    let chord_step = 4. * dmath::asin((controls.chord / radius / 2.).min(1.).sqrt());
    let rows = (angle / chord_step)
        .ceil()
        .max((radius * angle * 2_f64.sqrt() / controls.size).ceil())
        .max(1.) as usize;
    if rows.saturating_mul(first.len()) > 200000 {
        return Err("bend subdivisions exceed the mesh budget".into());
    }
    let sine = dmath::sin(angle / (4. * rows as f64));
    model.sag = model.sag.max(2. * radius * sine * sine);
    let mut prev = first.clone();
    for k in 1..=rows {
        let theta = start + turn * k as f64 / rows as f64;
        let next = if k == rows {
            last.clone()
        } else {
            first
                .iter()
                .map(|&v| {
                    let q = radial_point(theta, station(model.points[v as usize]).z);
                    let id = model.points.len() as u32;
                    model.points.push(q);
                    id
                })
                .collect()
        };
        for (p, q) in prev.windows(2).zip(next.windows(2)) {
            for tri in [[p[1], p[0], q[0]], [p[1], q[0], q[1]]] {
                let [a, b, c] = tri.map(|v| model.points[v as usize]);
                let v = station(a);
                let radial = axis.vec_to_world(forge_math::Vec3::new(v.x, v.y, 0.));
                let dot = (b - a).cross(c - a).dot(radial);
                if !dot.is_finite() || dot == 0. || (dot > 0.) != outward {
                    return Err("bend triangle orientation disagrees with its CAD skin".into());
                }
                model.triangles.push(tri);
            }
        }
        prev = next;
    }
    Ok(())
}

pub(super) struct Domain<'a> {
    pub sheet: &'a SheetOut,
    pub body: &'a Body,
    pub faces: [FaceId; 3],
    pub feature: &'a str,
    pub mass: &'a MassProps,
}

pub(super) fn build(
    domain: Domain<'_>,
    controls: &Controls,
    selected: Option<&BTreeSet<FaceId>>,
    hole: Option<&str>,
    mut cut_sets: Vec<CutSet>,
) -> Result<Folded, String> {
    let Domain {
        sheet,
        body,
        faces,
        feature,
        mass,
    } = domain;
    if !matches!(sheet.sheet.joints.as_slice(), [joint] if matches!(joint.kind, forge_sheet::JointKind::Bend{..}))
    {
        return Err(
            "folded shell requires a single ordinary bend; hems and other joint types are unsupported".into(),
        );
    }
    let layout = sheet.layout.as_ref().ok_or("missing folded placements")?;
    let [bend] = layout.bends.as_slice() else {
        return Err("bend_feature requires exactly one cylindrical bend".into());
    };
    if layout.walls.len() != 2
        || sheet.sheet.joints.len() != 1
        || sheet.sheet.walls.len() != 2
        || !sheet
            .joints
            .iter()
            .any(|(id, name)| *id == bend.joint && name == feature)
    {
        return Err("bend_feature must name the joint of the selected two-wall sheet".into());
    }
    let [base, flange, band] = faces;
    let angle = bend.angle.abs();
    let Surface::Cylinder(cylinder) = body.face(band).surface else {
        return Err("selected bend skin must be cylindrical".into());
    };
    let thickness = sheet.sheet.gauge.thickness;
    let radius = bend.radius + thickness / 2.;
    let outward = body.face(band).same_sense;
    let expected_radius = cylinder.radius + if outward { -thickness / 2. } else { thickness / 2. };
    if (expected_radius - radius).abs() > tol::LINEAR || !(angle > 0. && angle < dmath::PI) {
        return Err("unsupported bend radius or angle".into());
    }
    let walls = [base, flange];
    let tangent_edges = band_edges(body, walls, band, angle, cylinder)?;
    // Both skins use one subdivision count even when the two edge spans round differently.
    let axial_length = tangent_edges
        .iter()
        .map(|&id| {
            let e = body.edge(id);
            e.range.hi - e.range.lo
        })
        .fold(0_f64, f64::max);
    let axial_steps = (axial_length / (controls.size / 2_f64.sqrt())).ceil().max(1.) as usize;
    let area = |f| {
        mass.faces
            .iter()
            .find(|(id, _)| *id == f)
            .map(|&(_, a)| a)
            .ok_or("missing CAD skin area")
    };
    let cad_area = area(base)? + area(flange)? + area(band)? * radius / cylinder.radius;
    if !(cad_area > 0. && (cad_area * thickness - mass.volume).abs() <= 1e-8 * mass.volume) {
        return Err("folded midsurface area times gauge disagrees with solid volume".into());
    }
    if cad_area / controls.size / controls.size > 100000. {
        return Err("folded shell exceeds the meshing budget".into());
    }
    let mut model = Folded {
        points: vec![],
        triangles: vec![],
        sets: vec![],
        holes: 0,
        cad_area,
        sag: 0.,
        radius,
    };
    let mut seams = [Vec::new(), Vec::new()];
    let mut selected_count = 0;
    for (i, wall) in walls.into_iter().enumerate() {
        let id = [bend.a, bend.b][i];
        let frame = layout
            .walls
            .iter()
            .find(|w| w.wall == id)
            .ok_or("missing folded wall frame")?
            .frame;
        let Surface::Plane(plane) = body.face(wall).surface else {
            return Err("folded wall must be planar".into());
        };
        let sign = if body.face(wall).same_sense { 1. } else { -1. };
        if sign * plane.frame.z().dot(frame.z().get()) < 1. - 1e-12 {
            return Err("wall reference normals disagree".into());
        }
        let skin = skin_mesh(
            body,
            wall,
            frame,
            controls,
            selected,
            Some((tangent_edges[i], axial_steps)),
        )?;
        let shift = model.points.len() as u32;
        for cut in &mut cut_sets {
            cut.collect(body, wall, &skin.loops, shift)?;
        }
        model.points.extend(
            skin.mesh
                .points
                .iter()
                .map(|p| frame.point_to_world(Point3::new(p.x, p.y, -thickness / 2.))),
        );
        model
            .triangles
            .extend(skin.mesh.triangles.iter().map(|tri| tri.map(|id| id + shift)));
        seams[i] = skin.tangent_nodes.iter().map(|v| v + shift).collect();
        model.sag = model.sag.max(skin.max_sag);
        for (k, lp) in skin.loops.iter().enumerate().skip(1) {
            model.holes += 1;
            let name = if skin.selected_loop == Some(k) {
                selected_count += 1;
                format!("CUT_{}", hole.ok_or("missing cut name")?)
            } else {
                format!("LOOP_{}", model.holes)
            };
            model.sets.push((name, lp.iter().map(|v| v + shift).collect()));
        }
    }
    if hole.is_some() && selected_count != 1 {
        return Err("hole_feature must own exactly one complete inner contour on the folded sheet".into());
    }
    add_band(&mut model, cylinder, seams, angle, radius, controls, outward)?;
    model.boundary()?;
    for cut in cut_sets {
        model.sets.push(cut.finish()?);
    }
    Ok(model)
}

impl Folded {
    fn boundary(&mut self) -> Result<(), String> {
        let mut edges = BTreeMap::new();
        for &[a, b, c] in &self.triangles {
            for (i, j) in [(a, b), (b, c), (c, a)] {
                let counts = edges.entry((i.min(j), i.max(j))).or_insert([0u32; 2]);
                counts[usize::from(i > j)] += 1;
            }
        }
        let mut next = BTreeMap::new();
        for (&(a, b), &uses) in &edges {
            let (i, j) = match uses {
                [1, 1] => continue,
                [1, 0] => (a, b),
                [0, 1] => (b, a),
                _ => return Err("nonmanifold or inconsistently oriented shell edge".into()),
            };
            if next.insert(i, j).is_some() {
                return Err("branching shell boundary".into());
            }
        }
        // Remove each exact CAD hole cycle. What remains must be one closed outer cycle.
        for (_, nodes) in &self.sets {
            for (&a, &b) in nodes.iter().zip(nodes.iter().cycle().skip(1)) {
                if next.remove(&a) != Some(b) {
                    return Err("mesh boundary disagrees with a CAD inner contour".into());
                }
            }
        }
        let start = *next.keys().next().ok_or("missing outer shell boundary")?;
        let mut outer = Vec::new();
        let mut v = start;
        loop {
            outer.push(v);
            v = next.remove(&v).ok_or("open outer shell contour")?;
            if v == start {
                break;
            }
        }
        if !next.is_empty()
            || self.points.len() as i64 - edges.len() as i64 + self.triangles.len() as i64
                != 1 - self.holes as i64
        {
            return Err("shell connectivity disagrees with the source sheet".into());
        }
        self.sets.insert(0, ("OUTER".into(), outer));
        Ok(())
    }

    pub(super) fn check(
        &self,
        sheet: &str,
        t: f64,
        size: f64,
        area_limit: f64,
        quality_limit: f64,
    ) -> Result<String, String> {
        let mut total = 0.;
        let mut min_q = f64::INFINITY;
        let mut worst = 0;
        let mut longest = 0_f64;
        for (i, tri) in self.triangles.iter().enumerate() {
            let [a, b, c] = tri.map(|id| self.points[id as usize]);
            let twice = (b - a).cross(c - a).length();
            let q =
                2. * 3_f64.sqrt() * twice / ((b - a).length_sq() + (c - b).length_sq() + (a - c).length_sq());
            if !(q > 0. && q.is_finite()) {
                return Err("degenerate shell triangle".into());
            }
            if q < min_q {
                min_q = q;
                worst = i + 1;
            }
            longest = longest.max(a.distance(b)).max(b.distance(c)).max(c.distance(a));
            total += twice / 2.;
        }
        let err = (total / self.cad_area - 1.).abs();
        if err > area_limit || min_q < quality_limit || longest > size * (1. + 1e-10) {
            return Err(format!(
                "folded mesh failed acceptance: area error {err:.8}, minimum quality {min_q:.8} at element {worst}, maximum edge {longest:.8} mm"
            ));
        }
        Ok(format!(
            "sheet {sheet}\ngauge {t} mm\nwalls 2\nbends 1\nbend midsurface radius {:.6} mm\nholes {}\nnodes {}\nS3 triangles {}\nCAD midsurface area {:.6} mm2\nmesh area {total:.6} mm2\nmaximum edge {longest:.6} mm\nmaximum arc chord deviation {:.8} mm\nminimum triangle quality {min_q:.6} at element {worst}\n",
            self.radius,
            self.holes,
            self.points.len(),
            self.triangles.len(),
            self.cad_area,
            self.sag
        ))
    }
}
