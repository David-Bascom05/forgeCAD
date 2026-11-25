//! Conforming midsurface of planar walls joined by rectangular pieces of cylindrical bends.
use super::{Controls, CutSet, skin_mesh};
use forge_geom::{Curve, Cylinder, Surface};
use forge_lang::sheet::SheetOut;
use forge_math::{Point2, Point3, dmath, tol};
use forge_topo::{Body, EdgeId, FaceId, mass::MassProps};
use std::collections::{BTreeMap, BTreeSet};

pub(super) struct Folded {
    pub points: Vec<Point3>,
    pub triangles: Vec<[u32; 3]>,
    pub sets: Vec<(String, Vec<u32>)>,
    pub(super) holes: usize,
    cad_area: f64,
    sag: f64,
    radii: Vec<f64>,
    wall_count: usize,
    developed: Vec<Point2>,
    // The thickness face on the other side of each free boundary segment.
    trim_faces: BTreeMap<(u32, u32), FaceId>,
}

struct Band {
    joint: forge_sheet::JointId,
    cylinder: Cylinder,
    angle: f64,
    radius: f64,
    outward: bool,
    tangents: [EdgeId; 2],
    ends: [FaceId; 2],
}

fn adjacent_face(body: &Body, face: FaceId, edge: EdgeId) -> Result<FaceId, String> {
    let uses = &body.edge(edge).coedges;
    if uses.len() != 2 {
        return Err("bend trim does not have two incident skins".into());
    }
    uses.iter()
        .map(|&c| body.coedge_face(c))
        .find(|&f| f != face)
        .ok_or("missing adjacent trim face".into())
}

fn band_edges(
    body: &Body,
    walls: [FaceId; 2],
    bend: FaceId,
    angle: f64,
    cylinder: Cylinder,
) -> Result<([EdgeId; 2], [FaceId; 2]), String> {
    let face = body.face(bend);
    if face.loops.len() != 1 || body.lp(face.loops[0]).coedges().count() != 4 {
        return Err(
            "each surviving bend face requires two straight tangent edges and two circular ends".into(),
        );
    }
    let mut seams = [None; 2];
    let mut ends = Vec::new();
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
            ends.push((co.edge, body.coedge_face(*other)));
        } else {
            return Err("bend ends must be complete constant-station circular arcs".into());
        }
    }
    let [Some(a), Some(b)] = seams else {
        return Err("bend does not join the two selected wall skins".into());
    };
    if ends.len() != 2 {
        return Err("expected two circular bend ends".into());
    }
    let a_edge = body.edge(a);
    let wall_use = a_edge
        .coedges
        .iter()
        .find(|&&c| body.coedge_face(c) == walls[0])
        .ok_or("missing tangent wall")?;
    let start = if body.coedge(*wall_use).forward {
        a_edge.start
    } else {
        a_edge.end
    };
    let end_faces = if body.edge(ends[0].0).start == start || body.edge(ends[0].0).end == start {
        [ends[0].1, ends[1].1]
    } else {
        [ends[1].1, ends[0].1]
    };
    Ok(([a, b], end_faces))
}

fn add_band(
    model: &mut Folded,
    band: &Band,
    seams: [Vec<u32>; 2],
    controls: &Controls,
) -> Result<(), String> {
    let Band {
        cylinder,
        angle,
        radius,
        outward,
        ..
    } = *band;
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
    model.reserve_patch((rows - 1) * first.len(), 2 * rows * (first.len() - 1))?;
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
                .zip(&last)
                .map(|(&v, &w)| {
                    let q = radial_point(theta, station(model.points[v as usize]).z);
                    let id = model.points.len() as u32;
                    model.points.push(q);
                    model.developed.push(
                        model.developed[v as usize].lerp(model.developed[w as usize], k as f64 / rows as f64),
                    );
                    id
                })
                .collect()
        };
        for (end, side) in [0, prev.len() - 1].into_iter().zip(band.ends) {
            model.tag(prev[end], next[end], side)?;
        }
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

pub(super) struct Flange<'a> {
    pub name: &'a str,
    pub wall: FaceId,
    pub bands: BTreeSet<FaceId>,
}

pub(super) struct Domain<'a> {
    pub sheet: &'a SheetOut,
    pub body: &'a Body,
    pub base: FaceId,
    pub flanges: Vec<Flange<'a>>,
    pub mass: &'a MassProps,
}

pub(super) fn build(
    domain: Domain<'_>,
    controls: &Controls,
    selected: Option<&BTreeSet<FaceId>>,
    hole: Option<&str>,
    mut cut_sets: Vec<CutSet>,
    mut preview: Option<&mut super::InspectionData>,
) -> Result<Folded, String> {
    let Domain {
        sheet,
        body,
        base,
        flanges,
        mass,
    } = domain;
    let layout = sheet.layout.as_ref().ok_or("missing folded placements")?;
    if !sheet
        .sheet
        .joints
        .iter()
        .all(|j| matches!(j.kind, forge_sheet::JointKind::Bend { .. }))
    {
        return Err("hems and other non-bend joints are unsupported".into());
    }
    if layout.bends.len() != flanges.len()
        || layout.walls.len() != flanges.len() + 1
        || sheet.sheet.joints.len() != flanges.len()
    {
        return Err("the study must name every ordinary bend of the sheet exactly once".into());
    }
    let mut walls = BTreeMap::from([(sheet.sheet.walls[0].id, base)]);
    let mut joints = BTreeMap::new();
    for flange in flanges {
        let id = sheet
            .joints
            .iter()
            .find(|(_, name)| name == flange.name)
            .ok_or("bend feature belongs to a different sheet")?
            .0;
        let bend = layout
            .bends
            .iter()
            .find(|b| b.joint == id)
            .ok_or("missing bend layout")?;
        if walls.insert(bend.b, flange.wall).is_some() || joints.insert(id, flange.bands).is_some() {
            return Err("bend features must name distinct flanges".into());
        }
    }
    let area = |f| {
        mass.faces
            .iter()
            .find(|(id, _)| *id == f)
            .map(|(_, a)| *a)
            .ok_or("missing CAD skin area")
    };
    let thickness = sheet.sheet.gauge.thickness;
    let mut cad_area = 0.;
    for &face in walls.values() {
        cad_area += area(face)?;
    }
    let mut bands = Vec::new();
    let mut radii = Vec::new();
    let mut steps = BTreeMap::new();
    for bend in &layout.bends {
        let angle = bend.angle.abs();
        let radius = bend.radius + thickness / 2.;
        radii.push(radius);
        let wall_pair = [
            *walls.get(&bend.a).ok_or("missing parent wall")?,
            *walls.get(&bend.b).ok_or("missing flange wall")?,
        ];
        for &face in joints.get(&bend.joint).ok_or("missing bend feature")? {
            let Surface::Cylinder(cylinder) = body.face(face).surface else {
                return Err("selected bend skin must be cylindrical".into());
            };
            let outward = body.face(face).same_sense;
            let expected = cylinder.radius + if outward { -thickness / 2. } else { thickness / 2. };
            if (expected - radius).abs() > tol::LINEAR || !(angle > 0. && angle < dmath::PI) {
                return Err("unsupported bend radius or angle".into());
            }
            let (tangents, ends) = band_edges(body, wall_pair, face, angle, cylinder)?;
            let axial = tangents
                .iter()
                .map(|&edge| {
                    let e = body.edge(edge);
                    e.range.hi - e.range.lo
                })
                .fold(0_f64, f64::max);
            let n = (axial / (controls.size / 2_f64.sqrt())).ceil().max(1.) as usize;
            for edge in tangents {
                if steps.insert(edge, n).is_some() {
                    return Err("overlapping bend seams".into());
                }
            }
            cad_area += area(face)? * radius / cylinder.radius;
            bands.push(Band {
                joint: bend.joint,
                cylinder,
                angle,
                radius,
                outward,
                tangents,
                ends,
            });
        }
    }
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
        radii,
        wall_count: walls.len(),
        developed: vec![],
        trim_faces: BTreeMap::new(),
    };
    let mut seams = BTreeMap::new();
    let mut selected_count = 0;
    for placement in &layout.walls {
        let wall = *walls.get(&placement.wall).ok_or("missing source wall")?;
        let frame = placement.frame;
        let Surface::Plane(plane) = body.face(wall).surface else {
            return Err("folded wall must be planar".into());
        };
        let sign = if body.face(wall).same_sense { 1. } else { -1. };
        if sign * plane.frame.z().dot(frame.z().get()) < 1. - 1e-12 {
            return Err("wall reference normals disagree".into());
        }
        let skin = skin_mesh(body, wall, frame, controls, selected, Some(&steps))?;
        model.reserve_patch(skin.mesh.points.len(), skin.mesh.triangles.len())?;
        if let Some(data) = preview.as_mut() {
            let feature = &sheet
                .walls
                .iter()
                .find(|(id, _)| *id == placement.wall)
                .ok_or("missing wall provenance")?
                .1;
            let start = model.triangles.len();
            data.patches.push(super::Patch {
                feature: feature.clone(),
                bend: false,
                elements: start..start + skin.mesh.triangles.len(),
            });
        }
        let shift = model.points.len() as u32;
        for (id, local) in skin.edge_nodes {
            let nodes = local.into_iter().map(|i| i + shift).collect::<Vec<_>>();
            if steps.contains_key(&id) {
                seams.insert(id, nodes);
            } else {
                let side = adjacent_face(body, wall, id)?;
                for pair in nodes.windows(2) {
                    model.tag(pair[0], pair[1], side)?;
                }
            }
        }
        model.points.extend(
            skin.mesh
                .points
                .iter()
                .map(|p| frame.point_to_world(Point3::new(p.x, p.y, -thickness / 2.))),
        );
        model
            .developed
            .extend(skin.mesh.points.iter().map(|&p| placement.developed.apply(p)));
        model
            .triangles
            .extend(skin.mesh.triangles.iter().map(|tri| tri.map(|id| id + shift)));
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
    let expected_holes = model.holes + bands.len() - layout.bends.len();
    for band in bands {
        let [a, b] = band.tangents;
        let mut take = |edge| seams.remove(&edge).ok_or("missing tangent nodes");
        let start = model.triangles.len();
        add_band(&mut model, &band, [take(a)?, take(b)?], controls)?;
        if let Some(data) = preview.as_mut() {
            let feature = &sheet
                .joints
                .iter()
                .find(|(id, _)| *id == band.joint)
                .ok_or("missing bend provenance")?
                .1;
            data.patches.push(super::Patch {
                feature: feature.clone(),
                bend: true,
                elements: start..model.triangles.len(),
            });
        }
    }
    model.boundary(expected_holes, &mut cut_sets)?;
    for cut in cut_sets {
        model.sets.push(cut.finish()?);
    }
    Ok(model)
}

impl Folded {
    fn reserve_patch(&mut self, nodes: usize, cells: usize) -> Result<(), String> {
        if self.points.len().saturating_add(nodes) > 600000
            || self.triangles.len().saturating_add(cells) > 1000000
        {
            return Err("cumulative folded shell budget exceeded; increase size_mm or max_chord_mm".into());
        }
        self.points.reserve(nodes);
        self.developed.reserve(nodes);
        self.triangles.reserve(cells);
        Ok(())
    }

    fn tag(&mut self, a: u32, b: u32, side: FaceId) -> Result<(), String> {
        if self.trim_faces.insert((a.min(b), a.max(b)), side).is_some() {
            return Err("duplicate boundary face assignment".into());
        }
        Ok(())
    }

    fn boundary(&mut self, expected_holes: usize, cut_sets: &mut [CutSet]) -> Result<(), String> {
        // Sort contiguous edge uses once. Only the free edges need a node-to-node map.
        let mut uses = Vec::with_capacity(self.triangles.len() * 3);
        for &[a, b, c] in &self.triangles {
            for (u, v) in [(a, b), (b, c), (c, a)] {
                uses.push((u.min(v), u.max(v), u < v));
            }
        }
        uses.sort_unstable();
        let mut edge_count = 0;
        let mut next = BTreeMap::new();
        for group in uses.chunk_by(|a, b| a.0 == b.0 && a.1 == b.1) {
            edge_count += 1;
            let (u, v, forward) = group[0];
            match group {
                [_, other] if other.2 != forward => continue,
                [_] => {
                    let (i, j) = if forward { (u, v) } else { (v, u) };
                    if next.insert(i, j).is_some() {
                        return Err("branching shell boundary".into());
                    }
                }
                _ => return Err("nonmanifold or inconsistently oriented shell edge".into()),
            }
        }
        if self.trim_faces.len() != next.len() {
            return Err("mesh boundary count disagrees with the source trims".into());
        }
        // Keep the established starting vertex of a planar hole. A slot crossing a fold
        // instead closes through two or more wall and bend patches.
        let mut outer = None;
        let known = std::mem::take(&mut self.sets);
        let mut known = known.into_iter();
        loop {
            let named = known.next();
            let first = match &named {
                Some((_, nodes)) => nodes[0],
                None => match next.first_key_value() {
                    Some((&v, _)) => v,
                    None => break,
                },
            };
            let mut nodes = Vec::new();
            let mut sides = Vec::new();
            let mut winding = 0.;
            let mut a = first;
            loop {
                let b = next.remove(&a).ok_or("open or repeated trim boundary")?;
                let side = self
                    .trim_faces
                    .remove(&(a.min(b), a.max(b)))
                    .ok_or("missing CAD side on a free shell edge")?;
                nodes.push(a);
                sides.push(side);
                winding += (self.developed[a as usize] - self.developed[first as usize])
                    .cross(self.developed[b as usize] - self.developed[first as usize]);
                if b == first {
                    break;
                }
                a = b;
            }
            let exterior = winding > 0.;
            if winding == 0. || !winding.is_finite() {
                return Err("degenerate developed boundary".into());
            }
            for cut in cut_sets.iter_mut() {
                cut.bind_loop(&sides, exterior, &nodes, 0)?;
            }
            if let Some((name, original)) = named {
                if exterior || original != nodes {
                    return Err("mesh boundary disagrees with CAD hole".into());
                }
                self.sets.push((name, nodes));
            } else if exterior {
                if outer.replace(nodes).is_some() {
                    return Err("multiple outer shell contours".into());
                }
            } else {
                self.holes += 1;
                self.sets.push((format!("LOOP_{}", self.holes), nodes));
            }
        }
        if self.holes != expected_holes
            || self.points.len() as i64 - edge_count + self.triangles.len() as i64 != 1 - self.holes as i64
        {
            return Err("shell connectivity disagrees with CAD wall and bend patches".into());
        }
        self.sets.insert(
            0,
            ("OUTER".into(), outer.ok_or("missing exterior shell contour")?),
        );
        Ok(())
    }

    pub(super) fn check(
        &self,
        sheet: &str,
        t: f64,
        size: f64,
        area_limit: f64,
        quality_limit: f64,
        mut preview: Option<&mut super::InspectionData>,
    ) -> Result<String, String> {
        if let Some(data) = preview.as_mut() {
            data.qualities.reserve_exact(self.triangles.len());
        }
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
            if let Some(data) = preview.as_mut() {
                data.qualities.push(q);
            }
            if q < min_q {
                min_q = q;
                worst = i + 1;
            }
            longest = longest.max(a.distance(b)).max(b.distance(c)).max(c.distance(a));
            total += twice / 2.;
        }
        let err = (total / self.cad_area - 1.).abs();
        super::check_acceptance(
            err <= area_limit && longest <= size * (1. + 1e-10),
            min_q,
            quality_limit,
            worst,
            preview,
            || {
                format!(
                    "folded mesh failed acceptance: area error {err:.8}, minimum quality {min_q:.8} at element {worst}, maximum edge {longest:.8} mm"
                )
            },
        )?;
        let radii = self
            .radii
            .iter()
            .map(|r| format!("{r:.6}"))
            .collect::<Vec<_>>()
            .join(", ");
        Ok(format!(
            "sheet {sheet}\ngauge {t} mm\nwalls {}\nbends {}\nbend midsurface radius {} mm\nholes {}\nnodes {}\nS3 triangles {}\nCAD midsurface area {:.6} mm2\nmesh area {total:.6} mm2\nmaximum edge {longest:.6} mm\nmaximum arc chord deviation {:.8} mm\nminimum triangle quality {min_q:.6} at element {worst}\n",
            self.wall_count,
            self.radii.len(),
            radii,
            self.holes,
            self.points.len(),
            self.triangles.len(),
            self.cad_area,
            self.sag
        ))
    }
}
