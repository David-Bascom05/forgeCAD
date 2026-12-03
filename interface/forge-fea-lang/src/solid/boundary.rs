//! Check connectivity and geometric embedding of the evaluated solid's linear CAD boundary.
mod intersections;
use forge_math::Point3;
use forge_mesh::tessellate::{
    MESH, Quality, tessellate_with_parameters, tessellate_with_solver_sizing,
    tessellate_with_straight_chord_limit,
};
use forge_topo::{Body, FaceId, Name};

#[derive(Clone, Debug)]
pub struct BoundaryEdge {
    pub name: Name,
    pub nodes: Vec<u32>,
    /// Exact curve parameters of `nodes`, in start-to-end order including both endpoints.
    pub parameters: Vec<f64>,
    pub faces: [FaceId; 2],
}

#[derive(Clone, Debug)]
pub struct Boundary {
    pub body: Body,
    /// Original input FaceId for each compact face, including faces with duplicate names.
    pub original_faces: Vec<FaceId>,
    pub nodes: Vec<Point3>,
    pub triangles: Vec<[u32; 3]>,
    pub face_of: Vec<FaceId>,
    pub face_names: Vec<Name>,
    pub edges: Vec<BoundaryEdge>,
    pub chord_mm: f64,
    pub cad_volume: f64,
    pub surface_volume: f64,
    pub cad_area: f64,
    pub surface_area: f64,
}

impl Boundary {
    /// Fill the labeled linear boundary. Sizing and projection to curved elements follow separately.
    pub fn fill(&self) -> Result<forge_fea::VolumeFill, String> {
        let labels = self.face_of.iter().map(|f| f.index() as u32).collect::<Vec<_>>();
        let points = self.nodes.iter().map(|p| p.to_vec()).collect::<Vec<_>>();
        forge_fea::fill_cad_boundary(&points, &self.triangles, &labels, forge_math::tol::LINEAR)
    }

    pub fn report(&self) -> String {
        format!(
            "boundary nodes {}\nboundary triangles {}\nCAD faces {}\nCAD edges {}\nclosed surface edges {}\nchord mm {}\nCAD volume mm3 {:.12}\nsurface volume mm3 {:.12}\nCAD area mm2 {:.12}\nsurface area mm2 {:.12}\nrelative volume error {:.12}\nrelative area error {:.12}\ntopology check closed oriented manifold\nlinear surface intersection check passed\n",
            self.nodes.len(),
            self.triangles.len(),
            self.face_names.len(),
            self.edges.len(),
            self.triangles.len() * 3 / 2,
            self.chord_mm,
            self.cad_volume,
            self.surface_volume,
            self.cad_area,
            self.surface_area,
            (self.surface_volume - self.cad_volume).abs() / self.cad_volume,
            (self.surface_area - self.cad_area).abs() / self.cad_area
        )
    }
}

#[derive(Default)]
struct Sum {
    sum: f64,
    correction: f64,
}
impl Sum {
    fn add(&mut self, value: f64) {
        let next = self.sum + value;
        self.correction += if self.sum.abs() >= value.abs() {
            (self.sum - next) + value
        } else {
            (value - next) + self.sum
        };
        self.sum = next;
    }
    fn value(&self) -> f64 {
        self.sum + self.correction
    }
}

pub(super) fn check_embedding(points: &[Point3], triangles: &[[u32; 3]]) -> Result<(), String> {
    intersections::check(points, triangles)
}

pub fn prepare(input: &Body, chord_mm: f64) -> Result<Boundary, String> {
    prepare_inner(input, chord_mm, None, None)
}

pub(super) fn prepare_sized(input: &Body, chord_mm: f64, max_line: f64) -> Result<Boundary, String> {
    if !max_line.is_finite() || max_line <= 0. {
        return Err("expected a finite positive CAD line edge target".into());
    }
    prepare_inner(input, chord_mm, Some(max_line), None)
}

pub(super) fn prepare_solver_sized(
    input: &Body,
    chord_mm: f64,
    max_line: Option<f64>,
    cylinder_axial_mm: f64,
) -> Result<Boundary, String> {
    prepare_inner(input, chord_mm, max_line, Some(cylinder_axial_mm))
}

fn prepare_inner(
    input: &Body,
    chord_mm: f64,
    max_line: Option<f64>,
    cylinder_axial_mm: Option<f64>,
) -> Result<Boundary, String> {
    if !chord_mm.is_finite() || chord_mm <= 0.0 {
        return Err("boundary chord must be finite and positive".into());
    }
    if input.unplaced || input.unverified.is_some() || input.left_out.is_some() {
        return Err("boundary requires a completely placed and verified CAD body".into());
    }
    if input.faces.len() > 100_000
        || input.edges.len() > 500_000
        || input.vertices.len() > 500_000
        || input.coedges.len() > 1_000_000
    {
        return Err("CAD boundary exceeds the inspection budget".into());
    }
    let original_faces: Vec<_> = input.face_ids().collect();
    let body = input.compact();
    if body.faces.is_empty() || body.edges.iter().any(|e| e.coedges.len() != 2) {
        return Err("CAD boundary is empty or has an open/nonmanifold edge".into());
    }
    let _budget = (!forge_geom::budget::limited()).then(|| forge_geom::budget::scoped(MESH));
    let quality = Quality {
        chord: chord_mm,
        ..Quality::default()
    };
    let (mesh, parameters) = match (max_line, cylinder_axial_mm) {
        (max_line, Some(axial)) => tessellate_with_solver_sizing(&body, &quality, max_line, axial),
        (Some(max_line), None) => tessellate_with_straight_chord_limit(&body, &quality, max_line),
        (None, None) => tessellate_with_parameters(&body, &quality),
    }
    .map_err(|e| format!("strict CAD boundary tessellation: {e:?}"))?;
    if !mesh.unsettled.is_empty()
        || mesh.triangles.is_empty()
        || mesh
            .positions
            .iter()
            .any(|p| !p.x.is_finite() || !p.y.is_finite() || !p.z.is_finite())
    {
        return Err("empty, unsettled or non-finite boundary".into());
    }
    let mass = forge_topo::mass::mass(&body).map_err(|e| format!("CAD boundary mass: {e}"))?;
    let mut chords = Vec::new();
    let mut edges = Vec::new();
    for ((id, nodes), parameters) in body.edge_ids().zip(mesh.edges.iter()).zip(parameters) {
        let e = body.edge(id);
        if nodes.len() != parameters.len()
            || nodes.len() < 2
            || parameters.first() != Some(&e.range.lo)
            || parameters.last() != Some(&e.range.hi)
            || parameters.windows(2).any(|w| w[0] >= w[1])
            || parameters.iter().any(|t| !t.is_finite())
            || nodes.first() != Some(&e.start.0)
            || nodes.last() != Some(&e.end.0)
        {
            return Err(format!("inconsistent CAD curve samples on edge {}", id.0));
        }
        let faces = [body.coedge_face(e.coedges[0]), body.coedge_face(e.coedges[1])];
        for pair in nodes.windows(2) {
            chords.push((pair[0].min(pair[1]), pair[0].max(pair[1]), id.0));
        }
        edges.push(BoundaryEdge {
            name: e.name,
            nodes: nodes.clone(),
            parameters,
            faces,
        });
    }
    chords.sort_unstable();
    let mut uses = Vec::with_capacity(mesh.triangles.len() * 3);
    let mut covered = vec![false; body.faces.len()];
    let mut area = Sum::default();
    let mut volume = Sum::default();
    let mut face_of = Vec::with_capacity(mesh.triangles.len());
    for (triangle, (&t, &f)) in mesh.triangles.iter().zip(&mesh.face_of).enumerate() {
        covered[f as usize] = true;
        face_of.push(FaceId(f));
        let [a, b, c] = t.map(|v| mesh.positions[v as usize]);
        let normal = (b - a).cross(c - a);
        let twice_area = normal.length();
        if !twice_area.is_finite() || twice_area <= 0.0 {
            return Err(format!("degenerate boundary triangle on face {f}"));
        }
        area.add(twice_area * 0.5);
        volume.add((a - mass.centroid).dot(normal) / 6.0);
        for (side, [u, v]) in [[t[0], t[1]], [t[1], t[2]], [t[2], t[0]]].into_iter().enumerate() {
            uses.push((u.min(v), u.max(v), u < v, (3 * triangle + side) as u32));
        }
    }
    if covered.contains(&false) {
        return Err("boundary omits a CAD face".into());
    }

    uses.sort_unstable();
    let mut curves = chords.into_iter().peekable();
    let mut fan_next = vec![u32::MAX; uses.len()];
    for pair in uses.chunk_by(|a, b| (a.0, a.1) == (b.0, b.1)) {
        if pair.len() != 2 || pair[0].2 == pair[1].2 {
            return Err("boundary edge does not have two opposed triangle uses".into());
        }
        let (lo, hi, _, a) = pair[0];
        let b = pair[1].3;
        // Cross the edge, then advance one corner to return to the same vertex in its neighbour.
        let advance = |corner: u32| corner / 3 * 3 + (corner % 3 + 1) % 3;
        fan_next[a as usize] = advance(b);
        fan_next[b as usize] = advance(a);
        let (f, g) = (mesh.face_of[a as usize / 3], mesh.face_of[b as usize / 3]);
        if curves.peek().is_some_and(|c| (c.0, c.1) < (lo, hi)) {
            return Err("CAD edge segment lacks unique surface incidence".into());
        }
        if let Some((_, _, id)) = curves.next_if(|c| (c.0, c.1) == (lo, hi)) {
            let [a, b] = edges[id as usize].faces.map(|f| f.0);
            if (f.min(g), f.max(g)) != (a.min(b), a.max(b)) {
                return Err(format!("CAD edge {id} has incorrect incident surface faces"));
            }
        } else if f != g {
            return Err(format!(
                "surface crosses CAD faces {f} and {g} without a CAD edge"
            ));
        }
    }
    if curves.next().is_some() {
        return Err("unmatched CAD boundary edge".into());
    }
    // Each used vertex must have exactly one closed triangle fan. The edge pairs above
    // make fan_next a permutation, including at high-valence nodes.
    let mut visited_vertex = vec![false; mesh.positions.len()];
    for start in 0..fan_next.len() {
        if fan_next[start] == u32::MAX {
            continue;
        }
        let node = mesh.triangles[start / 3][start % 3] as usize;
        if std::mem::replace(&mut visited_vertex[node], true) {
            return Err(format!("pinched boundary vertex {node}"));
        }
        let mut corner = start;
        while fan_next[corner] != u32::MAX {
            corner = std::mem::replace(&mut fan_next[corner], u32::MAX) as usize;
        }
    }
    if visited_vertex.contains(&false) {
        return Err("boundary has a vertex outside the triangle mesh".into());
    }
    let surface_volume = volume.value();
    let surface_area = area.value();
    if [surface_volume, surface_area, mass.area, mass.volume]
        .iter()
        .any(|x| !x.is_finite() || *x <= 0.)
    {
        return Err("boundary has nonpositive or nonfinite volume or area".into());
    }
    check_embedding(&mesh.positions, &mesh.triangles)?;
    let face_names = body.faces.iter().map(|f| f.name).collect();
    Ok(Boundary {
        body,
        original_faces,
        nodes: mesh.positions,
        triangles: mesh.triangles,
        face_of,
        face_names,
        edges,
        chord_mm,
        cad_volume: mass.volume,
        surface_volume,
        cad_area: mass.area,
        surface_area,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn communicating_bores_keep_their_exact_cad_boundary() {
        let (run, _) = forge_lang::run(
            include_str!("../../../../examples/structural/general_solid/housing.fg"),
            Default::default(),
            Default::default(),
        );
        assert!(run.ok(), "{:?}", run.errors);
        let body = run.body.as_ref().unwrap();
        for chord in [0.1, 0.02] {
            let b = prepare(body, chord).unwrap();
            assert_eq!(b.face_names.len(), 15);
            assert!((b.cad_volume - 12056.684429805116).abs() < 1e-3);
            assert!((b.cad_area - 4655.716754404114).abs() < 1e-3);
            // Dropping an optional cylinder-grid site must leave every shared
            // trim station, including its node identity and CAD position, intact.
            let ordinary = forge_mesh::tessellate(
                &b.body,
                &Quality {
                    chord,
                    ..Quality::default()
                },
            )
            .unwrap();
            assert_eq!(b.edges.len(), ordinary.edges.len());
            for (trace, nodes) in b.edges.iter().zip(&ordinary.edges) {
                assert_eq!(&trace.nodes, nodes);
                for &n in nodes {
                    assert_eq!(b.nodes[n as usize], ordinary.positions[n as usize]);
                }
            }
        }
        for invalid in [f64::NAN, 0.0, -1.0] {
            assert!(prepare(body, invalid).is_err());
        }
    }

    #[test]
    fn solver_sized_housing_keeps_trim_and_face_identity() {
        let (run, _) = forge_lang::run(
            include_str!("../../../../examples/structural/general_solid/housing.fg"),
            Default::default(),
            Default::default(),
        );
        assert!(run.ok(), "{:?}", run.errors);
        let body = run.body.as_ref().unwrap();
        let chord = 0.09182;
        let baseline = prepare(body, chord).unwrap();
        let axial = prepare_solver_sized(body, chord, None, 3.5).unwrap();
        assert!(axial.triangles.len() * 2 < baseline.triangles.len());
        assert_eq!(axial.original_faces, baseline.original_faces);
        assert_eq!(axial.face_names, baseline.face_names);
        assert_eq!(axial.edges.len(), baseline.edges.len());
        for (old, new) in baseline.edges.iter().zip(&axial.edges) {
            assert_eq!(old.parameters, new.parameters);
            assert_eq!(old.nodes, new.nodes);
            for &node in &new.nodes {
                assert_eq!(baseline.nodes[node as usize], axial.nodes[node as usize]);
            }
        }
        let mut areas = vec![0.; axial.face_names.len()];
        for (&triangle, &face) in axial.triangles.iter().zip(&axial.face_of) {
            let [a, b, c] = triangle.map(|i| axial.nodes[i as usize]);
            areas[face.index()] += (b - a).cross(c - a).length() * 0.5;
        }
        let mass = forge_topo::mass::mass(&axial.body).unwrap();
        for (face, area) in mass.faces {
            let mesh_area = areas[face.index()];
            assert!(
                (mesh_area - area).abs() / area < 0.003,
                "face {}: {mesh_area} vs {area}",
                face.0
            );
        }
        assert!((axial.surface_area - axial.cad_area).abs() / axial.cad_area < 0.0003);
        assert!((axial.surface_volume - axial.cad_volume).abs() / axial.cad_volume < 0.001);
    }

    #[test]
    fn chamfered_bracket_preserves_exact_curve_samples_and_faces() {
        let source = format!(
            "{}\nlip = chamfer(edges(of: bore_h, crease: \"convex\"), 1)\n",
            include_str!("../../../../examples/machined/bracket.fg")
        );
        let (run, _) = forge_lang::run(&source, Default::default(), Default::default());
        assert!(run.ok(), "{:?}", run.errors);
        let body = run.body.as_ref().unwrap();
        let mut previous = None;
        for chord in [0.1, 0.01] {
            let boundary = prepare(body, chord).unwrap();
            let legacy = forge_mesh::tessellate(
                &boundary.body,
                &Quality {
                    chord,
                    ..Quality::default()
                },
            )
            .unwrap();
            assert_eq!(boundary.nodes, legacy.positions);
            assert_eq!(boundary.triangles, legacy.triangles);
            assert!(boundary.face_of.iter().map(|id| id.0).eq(legacy.face_of));
            assert_eq!(boundary.face_names.len(), body.face_ids().count());
            assert!(boundary.surface_volume > 0.);
            let error = (boundary.surface_volume - boundary.cad_volume).abs();
            if let Some(prior) = previous {
                assert!(error <= prior);
            }
            previous = Some(error);
            for (id, edge) in boundary.body.edge_ids().zip(&boundary.edges) {
                let curve = boundary.body.edge(id);
                for (&node, &t) in edge.nodes.iter().zip(&edge.parameters) {
                    use forge_geom::CurveGeom;
                    let evaluated = curve.curve.eval(t);
                    assert!((evaluated - boundary.nodes[node as usize]).length() < 1e-7);
                }
            }
        }
    }
}
