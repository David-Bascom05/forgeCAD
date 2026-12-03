//! Idealize a native sheet from its gauge, folded geometry and trimmed reference skins.
mod bend;
pub mod case;
mod sizing;
use super::{Fields, ccx, fields, scalar, string};
use forge_dirs::fs;
use forge_geom::{Curve, CurveGeom, Surface};
use forge_lang::{Options, anchors::Asked, build::role_faces, syntax};
use forge_math::{Frame, Point2, Point3, dmath};
use forge_mesh::{
    Triangulation,
    cdt::{Refine, triangulate_refined},
};
use forge_topo::{Body, EdgeId, FaceId};
use std::{
    collections::{BTreeMap, BTreeSet},
    ops::Range,
    path::{Path, PathBuf},
};

fn complete_faces(
    body: &Body,
    names: &[forge_topo::Name],
    selector: &str,
) -> Result<BTreeSet<FaceId>, String> {
    let mut faces = BTreeSet::new();
    for &role in names {
        let resolved = role_faces(body, role);
        if resolved.is_empty() {
            return Err(format!("{selector} has an unresolved face on this sheet"));
        }
        faces.extend(resolved);
    }
    if faces.is_empty() {
        return Err(format!("{selector} did not resolve to any sheet faces"));
    }
    Ok(faces)
}

struct CutSet {
    name: String,
    sides: BTreeSet<FaceId>,
    seen: BTreeSet<FaceId>,
    nodes: Vec<u32>,
}

impl CutSet {
    // The side faces on every edge must cover a complete physical hole. A cut operation
    // may own several holes; the export keeps that authored group across CAD revisions.
    fn collect(&mut self, body: &Body, wall: FaceId, loops: &[Vec<u32>], shift: u32) -> Result<(), String> {
        for (i, (&lp, nodes)) in body.face(wall).loops.iter().zip(loops).enumerate() {
            let lp = body.lp(lp);
            let sides = lp
                .coedges()
                .map(|c| {
                    body.edge(body.coedge(c).edge)
                        .coedges
                        .iter()
                        .find(|&&other| other != c)
                        .map(|&other| body.coedge_face(other))
                        .ok_or("missing side face at shell boundary")
                })
                .collect::<Result<Vec<_>, _>>()?;
            self.bind_loop(&sides, i == 0, nodes, shift)?;
        }
        Ok(())
    }

    fn bind_loop(
        &mut self,
        sides: &[FaceId],
        exterior: bool,
        nodes: &[u32],
        shift: u32,
    ) -> Result<(), String> {
        let hits = sides.iter().filter(|id| self.sides.contains(id)).count();
        if hits > 0 {
            if exterior || hits != sides.len() {
                return Err(format!("{} selects a partial or exterior cut contour", self.name));
            }
            self.seen.extend(sides);
            self.nodes.extend(nodes.iter().map(|v| v + shift));
        }
        Ok(())
    }

    fn finish(self) -> Result<(String, Vec<u32>), String> {
        if self.nodes.is_empty() || self.seen != self.sides {
            return Err(format!(
                "{} does not map completely to inner contours on this sheet",
                self.name
            ));
        }
        Ok((format!("CUT_{}", self.name), self.nodes))
    }
}

struct Size(f64);
impl Refine for Size {
    fn edge(&self, _: u32, _: u32, a: Point2, b: Point2) -> bool {
        a.distance(b) > self.0
    }
    fn triangles(&self) -> bool {
        false
    }
    fn triangle(&self, _: [u32; 3], _: [Point2; 3]) -> bool {
        false
    }
}

struct SkinMesh {
    mesh: Triangulation,
    loops: Vec<Vec<u32>>,
    selected_loop: Option<usize>,
    max_sag: f64,
    edge_nodes: BTreeMap<EdgeId, Vec<u32>>,
    /// What each size control did, by its one-based place in `mesh_controls`.
    sized: BTreeMap<usize, crate::mesh_control::Outcome>,
}

struct Controls {
    size: f64,
    hole_size: f64,
    chord: f64,
    smoothing: usize,
    /// Local sizes from `mesh_controls`; empty on folded sheets.
    field: sizing::SizeField,
}

/// Split an edge longer than the local size at its middle.
struct Graded<'a>(f64, &'a sizing::SizeField);
impl Refine for Graded<'_> {
    fn edge(&self, _: u32, _: u32, a: Point2, b: Point2) -> bool {
        a.distance(b) > self.1.at(self.0, Point2::new((a.x + b.x) / 2., (a.y + b.y) / 2.))
    }
    fn triangles(&self) -> bool {
        false
    }
    fn triangle(&self, _: [u32; 3], _: [Point2; 3]) -> bool {
        false
    }
}

// Mean-ratio triangle quality, signed so a flipped triangle cannot pass an improvement test.
pub(crate) fn quality([a, b, c]: [Point2; 3]) -> f64 {
    let sum = (a - b).length_sq() + (b - c).length_sq() + (c - a).length_sq();
    2. * 3_f64.sqrt() * (b - a).cross(c - a) / sum
}

// Keep all CAD boundary nodes fixed. Accept a relaxation only when every incident cell stays
// within the size bound and the worst quality in the node's star increases.
fn smooth(mesh: &mut Triangulation, boundary: usize, size: &dyn Fn(Point2) -> f64, passes: usize) {
    let mut stars = vec![Vec::new(); mesh.points.len()];
    for (cell, tri) in mesh.triangles.iter().enumerate() {
        for &v in tri {
            stars[v as usize].push(cell);
        }
    }
    for _ in 0..passes {
        let mut moved = false;
        for (v, cells) in stars.iter().enumerate().skip(boundary) {
            let here = mesh.points[v];
            let mut offset = forge_math::Vec2::ZERO;
            let mut worst = 1_f64;
            for &cell in cells {
                let pts = mesh.triangles[cell].map(|id| mesh.points[id as usize]);
                worst = worst.min(quality(pts));
                for p in pts {
                    offset += p - here;
                }
            }
            if cells.is_empty() {
                continue;
            }
            let candidate = here + offset / (2 * cells.len()) as f64;
            let acceptable = cells.iter().all(|&cell| {
                let tri = mesh.triangles[cell];
                let pts = tri.map(|id| {
                    if id as usize == v {
                        candidate
                    } else {
                        mesh.points[id as usize]
                    }
                });
                pts.iter().all(|p| {
                    candidate.distance(*p)
                        <= size(Point2::new((candidate.x + p.x) / 2., (candidate.y + p.y) / 2.))
                }) && quality(pts) > worst
            });
            if acceptable {
                mesh.points[v] = candidate;
                moved = true;
            }
        }
        if !moved {
            break;
        }
    }
}

fn skin_mesh(
    body: &Body,
    face: FaceId,
    frame: Frame,
    controls: &Controls,
    selected_sides: Option<&BTreeSet<FaceId>>,
    tangents: Option<&BTreeMap<EdgeId, usize>>,
) -> Result<SkinMesh, String> {
    let Controls {
        size,
        hole_size,
        chord,
        smoothing,
        ref field,
    } = *controls;
    let mut sized = BTreeMap::new();
    // CAD edges named by edge sizes: the nearest edge to each anchor, as sampled polylines
    let mut edge_found = Vec::new();
    let mut edge_counts: BTreeMap<EdgeId, (f64, f64)> = BTreeMap::new();
    let edge_sizes = if field.edges.is_empty() {
        BTreeMap::new()
    } else {
        let mut lines = Vec::new();
        for &lp in &body.face(face).loops {
            for c in body.lp(lp).coedges() {
                let e = body.coedge(c).edge;
                let edge = body.edge(e);
                let line = (0..=32)
                    .map(|k| {
                        let t = edge.range.lo + (edge.range.hi - edge.range.lo) * k as f64 / 32.;
                        let p = frame.point_to_local(edge.curve.eval(t));
                        Point2::new(p.x, p.y)
                    })
                    .collect::<Vec<_>>();
                lines.push((e, line));
            }
        }
        let (sizes, found) = sizing::resolve_edges(field, size, &lines);
        edge_found = found;
        sizes
    };
    let mut edge_nodes = BTreeMap::new();
    let mut selected_loop = None;
    let mut max_sag = 0_f64;
    let mut points = Vec::new();
    let mut loops = Vec::new();
    for (i, &lp) in body.face(face).loops.iter().enumerate() {
        let selected = if let Some(sides) = selected_sides {
            let lp = body.lp(lp);
            let hits = lp
                .coedges()
                .filter(|&c| {
                    body.edge(body.coedge(c).edge)
                        .coedges
                        .iter()
                        .any(|&other| other != c && sides.contains(&body.coedge_face(other)))
                })
                .count();
            if hits > 0 {
                if i == 0 || hits != lp.coedges().count() || selected_loop.is_some() {
                    return Err("hole_feature must own exactly one complete inner contour".into());
                }
                selected_loop = Some(i);
            }
            hits > 0
        } else {
            i > 0
        };
        let loop_spacing = if selected { hole_size } else { size };
        let start = points.len() as u32;
        let mut ranges = Vec::new();
        for c in body.lp(lp).coedges() {
            let co = body.coedge(c);
            let edge = body.edge(co.edge);
            let tangent_steps = tangents.and_then(|t| t.get(&co.edge)).copied();
            let span = edge.range.hi - edge.range.lo;
            // this CAD edge's own size if one names it (finer or coarser than its loop's, never past
            // size_mm, the bound every element keeps), then the
            // smallest region size along it
            let mut spacing = edge_sizes
                .get(&co.edge)
                .map_or(loop_spacing, |&s: &f64| s.min(size));
            if field.has_regions() {
                for k in 0..=32 {
                    let p = frame.point_to_local(edge.curve.eval(edge.range.lo + span * k as f64 / 32.));
                    spacing = spacing.min(field.at(size, Point2::new(p.x, p.y)));
                }
            }
            let count = match &edge.curve {
                Curve::Line(_) => (span / spacing).ceil(),
                Curve::Circle(circle) => {
                    // sagitta = 2 R sin²(step/4), stable for shallow arcs.
                    let step = 4. * dmath::asin((chord / circle.radius / 2.).min(1.).sqrt());
                    let n = (span * circle.radius / spacing)
                        .ceil()
                        .max((span / step).ceil())
                        .max((32. * span / dmath::TAU).ceil());
                    let sin = dmath::sin(span / (4. * n));
                    max_sag = max_sag.max(circle.radius * (2. * sin * sin));
                    n
                }
                _ => return Err("shell contour requires line or circular edges".into()),
            }
            .max(1.);
            let count = tangent_steps.map_or(count, |steps| steps as f64);
            if edge_sizes.contains_key(&co.edge) {
                let length = match &edge.curve {
                    Curve::Circle(circle) => span * circle.radius,
                    _ => span,
                };
                edge_counts.insert(co.edge, (count, length / count));
            }
            if !count.is_finite() || points.len() as f64 + count > 50000. {
                return Err("shell boundary exceeds the 50000 node budget".into());
            }
            if tangents.is_some() {
                ranges.push((co.edge, points.len() as u32, points.len() as u32 + count as u32));
            }
            for j in 0..count as usize {
                let world = if j == 0 {
                    body.vertex(if co.forward { edge.start } else { edge.end }).point
                } else {
                    let fraction = if co.forward {
                        j as f64 / count
                    } else {
                        1. - j as f64 / count
                    };
                    edge.curve.eval(edge.range.lo + fraction * span)
                };
                let p = frame.point_to_local(world);
                if !p.z.is_finite() || p.z.abs() > forge_math::tol::LINEAR {
                    return Err("selected skin leaves the sheet reference plane".into());
                }
                points.push(Point2::new(p.x, p.y));
            }
        }
        let end = points.len() as u32;
        for (edge, a, b) in ranges {
            let nodes = (a..b)
                .chain(std::iter::once(if b == end { start } else { b }))
                .collect();
            if edge_nodes.insert(edge, nodes).is_some() {
                return Err("repeated wall trim edge".into());
            }
        }
        loops.push((start..end).collect());
    }
    if tangents.is_none() && selected_sides.is_some() && selected_loop.is_none() {
        return Err("hole_feature has no complete inner contour on this sheet".into());
    }
    // A staggered lattice supplies well-spaced interior nodes before edge-length refinement.
    // The CDT retains only sites inside the trimmed region. For a long diagonal strip the
    // bounding box can dwarf its material area, so fall back to refinement alone in that case.
    let mut interior = Vec::new();
    let bounds = |coord: fn(&Point2) -> f64| {
        points
            .iter()
            .map(coord)
            .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), x| {
                (lo.min(x), hi.max(x))
            })
    };
    let (xmin, xmax) = bounds(|p| p.x);
    let (ymin, ymax) = bounds(|p| p.y);
    let dx = 0.8 * size;
    let dy = 0.5 * 3_f64.sqrt() * dx;
    let nx = ((xmax - xmin) / dx).ceil() as usize;
    let ny = ((ymax - ymin) / dy).ceil() as usize;
    if nx.saturating_mul(ny) <= 150000 {
        for j in 0..ny {
            let shift = if j % 2 == 0 { 0.25 } else { 0.75 };
            for i in 0..nx {
                interior.push(Point2::new(
                    xmin + (i as f64 + shift) * dx,
                    ymin + (j as f64 + 0.5) * dy,
                ));
            }
        }
    }
    // Edge sizes: what each did, or why it found no edge.
    for (i, found) in edge_found {
        let outcome = match found {
            Ok(e) => {
                let (n, step) = edge_counts.get(&e).copied().unwrap_or((0., 0.));
                let asked = field.edges.iter().find(|c| c.0 == i).map_or(0., |c| c.2);
                let capped = if asked > size {
                    format!(" (capped at size_mm {})", sizing_short(size))
                } else {
                    String::new()
                };
                crate::mesh_control::Outcome::Applied(format!(
                    "CAD edge in {n} segments of {} mm{capped}",
                    sizing_short(step)
                ))
            }
            Err(why) => crate::mesh_control::Outcome::NotAttached(why),
        };
        sized.insert(i, outcome);
    }
    let mut mesh = if field.has_regions() {
        // a graded interior: finer seeds inside each region's reach, and edges split to the
        // local size; with no region the mesh is exactly the one made before sizes existed
        let lo = Point2::new(xmin, ymin);
        let hi = Point2::new(xmax, ymax);
        let seeds = field.seeds(size, &points, &interior, (lo, hi))?;
        triangulate_refined(&points, &loops, &seeds, Some(&Graded(size, field)))
    } else {
        triangulate_refined(&points, &loops, &interior, Some(&Size(size)))
    }
    .map_err(|e| format!("shell triangulation: {e:?}"))?;
    if smoothing > 0 {
        smooth(&mut mesh, points.len(), &|p| field.at(size, p), smoothing);
    }
    sized.extend(field.region_outcomes(&mesh.points, &mesh.triangles));
    Ok(SkinMesh {
        mesh,
        loops,
        selected_loop,
        max_sag,
        edge_nodes,
        sized,
    })
}

fn sizing_short(v: f64) -> String {
    let s = format!("{v:.4}");
    s.trim_end_matches('0').trim_end_matches('.').to_owned()
}

pub fn export(path: &Path, output: &Path, selected_case: Option<&str>) -> Result<String, String> {
    if output.extension().and_then(|s| s.to_str()) != Some("inp") {
        return Err("shell model output must end in .inp".into());
    }
    let src = fs::read_to_string(path).map_err(|e| e.to_string())?;
    let prog = syntax::parse(&src).map_err(|e| format!("study syntax: {e:?}"))?;
    prepare(
        path,
        fields(&prog)?,
        Some(output),
        selected_case,
        None,
        false,
        None,
    )
    .map(|s| s.report)
}

/// Mesh in the native part frame, with zero-based indices. The first `loops` sets
/// are individually ordered physical rims; later sets may group several complete rims.
#[derive(Debug)]
pub struct ShellMesh {
    pub points: Vec<Point3>,
    pub triangles: Vec<[u32; 3]>,
    pub sets: Vec<(String, Vec<u32>)>,
    pub loops: usize,
    /// Young's modulus in MPa, Poisson's ratio, thickness in mm.
    pub material: [f64; 3],
}

/// A contiguous range of triangles emitted by the mesher for a named CAD wall or bend.
#[derive(Debug)]
pub struct Patch {
    pub feature: String,
    pub bend: bool,
    /// Zero-based indices in `mesh.triangles`.
    pub elements: Range<usize>,
}

#[derive(Debug)]
pub struct Preview {
    pub part: PathBuf,
    pub sheet: String,
    pub mesh: ShellMesh,
    /// Signed mean-ratio quality on flats and mean-ratio quality on folded shell triangles.
    pub qualities: Vec<f64>,
    pub minimum_quality: f64,
    /// A quality-only refusal, inspectable in the editor. Solver export enforces the threshold.
    pub quality_issue: Option<String>,
    /// One-based solver element ID, also printed in the acceptance report.
    pub worst_element: usize,
    pub patches: Vec<Patch>,
    pub size_mm: f64,
    pub hole_size_mm: f64,
    pub hole_feature: Option<String>,
    pub report: String,
    pub dependencies: forge_lang::deps::Deps,
    pub edge_swap_state: Option<crate::EdgeSwapState>,
    /// What became of each manual mesh control, in `mesh_controls` order.
    pub controls: Vec<crate::mesh_control::Status>,
}

#[derive(Default)]
struct InspectionData {
    edge_swap_state: Option<crate::EdgeSwapState>,
    controls: Vec<crate::mesh_control::Status>,
    part: PathBuf,
    sheet: String,
    size_mm: f64,
    hole_size_mm: f64,
    hole_feature: Option<String>,
    patches: Vec<Patch>,
    qualities: Vec<f64>,
    quality_issue: Option<String>,
}

fn check_acceptance(
    geometry_ok: bool,
    quality: f64,
    threshold: f64,
    worst: usize,
    preview: Option<&mut InspectionData>,
    failure: impl FnOnce() -> String,
) -> Result<(), String> {
    if !geometry_ok {
        return Err(failure());
    }
    if quality < threshold {
        if let Some(view) = preview {
            view.quality_issue = Some(format!(
                "minimum triangle quality {quality:.8} at element {worst} is below the study minimum {threshold:.8}"
            ));
        } else {
            return Err(failure());
        }
    }
    Ok(())
}

fn part_path(path: &Path, part: &str) -> PathBuf {
    path.parent().unwrap_or(Path::new(".")).join(part)
}

/// A shell recipe selects either a native sheet or a solid from an exact import.
pub fn is_study(fields: &Fields<'_>) -> bool {
    fields.contains_key("sheet") || fields.contains_key("imported_plate")
}

pub(super) enum ShellSelection {
    Native(String),
    ImportedPlate(String),
}

impl ShellSelection {
    pub(super) fn read(fields: &Fields<'_>) -> Result<Self, String> {
        match (fields.get("sheet"), fields.get("imported_plate")) {
            (Some(name), None) => Ok(Self::Native(string(name)?)),
            (None, Some(name)) => Ok(Self::ImportedPlate(string(name)?)),
            _ => Err("choose exactly one sheet or imported_plate for a shell study".into()),
        }
    }

    pub(super) fn bore_center(&self, fields: &Fields<'_>) -> Result<Option<Point3>, String> {
        let center = fields.get("bore_center_mm");
        match self {
            Self::Native(_) if center.is_some() => {
                return Err("bore_center_mm requires imported_plate".into());
            }
            Self::ImportedPlate(_) => {
                if center.is_some() != fields.contains_key("hole_feature") {
                    return Err(
                        "pair hole_feature with bore_center_mm to name an imported through-bore".into(),
                    );
                }
                if ["boundary_features", "bend_feature", "bend_features"]
                    .iter()
                    .any(|k| fields.contains_key(k))
                {
                    return Err("imported_plate supports the exterior and a bore named by hole_feature and bore_center_mm".into());
                }
            }
            _ => {}
        }
        center
            .map(|expr| {
                let v = super::force_vector(expr, "bore_center_mm")?;
                Ok(Point3::new(v.x, v.y, v.z))
            })
            .transpose()
    }
}

pub fn source_part(path: &Path, source: &str) -> Result<PathBuf, String> {
    let program = syntax::parse(source).map_err(|e| format!("study syntax: {e:?}"))?;
    let fields = fields(&program)?;
    ShellSelection::read(&fields)?;
    Ok(part_path(
        path,
        &string(fields.get("part").ok_or("missing shell study field part")?)?,
    ))
}

/// Prepare the supplied (possibly unsaved) study, using the study path for relative CAD paths.
pub fn preview(path: &Path, source: &str) -> Result<Preview, String> {
    let program = syntax::parse(source).map_err(|e| format!("study syntax: {e:?}"))?;
    preview_bound(path, source, fields(&program)?, None)
}

pub(crate) fn preview_bound(
    path: &Path,
    source: &str,
    fields: Fields<'_>,
    expected: Option<&Body>,
) -> Result<Preview, String> {
    let mut data = InspectionData::default();
    let watch = forge_lang::deps::watch();
    let result = prepare(path, fields, None, None, expected, true, Some(&mut data));
    // Finish even on a refusal so an enclosing UI watch receives failed/missing input paths.
    let dependencies = watch.done();
    let summary = result?;
    let (i, &minimum_quality) = data
        .qualities
        .iter()
        .enumerate()
        .min_by(|(_, a), (_, b)| a.total_cmp(b))
        .ok_or("empty preview mesh")?;
    if let Some(state) = &mut data.edge_swap_state {
        state.source = forge_math::hash::hash128(source.as_bytes());
    }
    Ok(Preview {
        edge_swap_state: data.edge_swap_state,
        controls: data.controls,
        part: data.part,
        sheet: data.sheet,
        mesh: summary.mesh.ok_or("missing preview mesh")?,
        qualities: data.qualities,
        minimum_quality,
        quality_issue: data.quality_issue,
        worst_element: i + 1,
        patches: data.patches,
        size_mm: data.size_mm,
        hole_size_mm: data.hole_size_mm,
        hole_feature: data.hole_feature,
        report: summary.report,
        dependencies,
    })
}

pub struct ShellSummary {
    pub nodes: usize,
    pub elements: usize,
    pub report: String,
    mesh: Option<ShellMesh>,
}

pub fn inspect_mesh(
    path: &Path,
    fields: Fields<'_>,
    expected: Option<&Body>,
) -> Result<ShellSummary, String> {
    prepare(path, fields, None, None, expected, false, None)
}

pub fn build_mesh(path: &Path, fields: Fields<'_>, expected: &Body) -> Result<ShellMesh, String> {
    prepare(path, fields, None, None, Some(expected), true, None)?
        .mesh
        .ok_or_else(|| "missing prepared shell mesh".into())
}

fn prepare(
    path: &Path,
    mut f: Fields<'_>,
    output: Option<&Path>,
    selected_case: Option<&str>,
    expected: Option<&Body>,
    collect_mesh: bool,
    mut preview: Option<&mut InspectionData>,
) -> Result<ShellSummary, String> {
    let selection = ShellSelection::read(&f)?;
    let bore_center = selection.bore_center(&f)?;
    let (sheet, imported) = match selection {
        ShellSelection::Native(name) => (name, false),
        ShellSelection::ImportedPlate(name) => (name, true),
    };
    f.remove("sheet");
    f.remove("imported_plate");
    let mut take = |key: &str| {
        f.remove(key)
            .ok_or_else(|| format!("missing shell study field {key}"))
    };
    let part = string(take("part")?)?;
    let size = scalar(take("size_mm")?)?;
    let e = scalar(take("young_mpa")?)?;
    let nu = scalar(take("poisson")?)?;
    let hole_size = f.remove("hole_size_mm").map(scalar).transpose()?.unwrap_or(size);
    let hole_feature = f.remove("hole_feature").map(string).transpose()?;
    f.remove("bore_center_mm");
    let mut groups = match f.remove("boundary_features") {
        None => Vec::new(),
        Some(syntax::ExprKind::List(exprs)) => exprs
            .iter()
            .map(|e| string(&e.kind))
            .collect::<Result<Vec<_>, _>>()?,
        Some(_) => return Err("boundary_features requires a list of authored cut names".into()),
    };
    let cases = case::parse(f.remove("static_cases"))?;
    let mut required = BTreeSet::new();
    for target in cases.iter().flat_map(case::Case::targets) {
        if target != "@outer" && Some(target) != hole_feature.as_ref() && !groups.contains(target) {
            required.insert(target.clone());
        }
    }
    groups.extend(required);
    let mut labels = BTreeSet::new();
    for name in hole_feature.iter().chain(&groups) {
        if name.len() > 70
            || !name.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_')
            || !labels.insert(name.to_ascii_uppercase())
        {
            return Err("cut features require distinct simple authored names up to 70 characters".into());
        }
    }
    let mut swaps = crate::edge_swap::read(f.remove("edge_swaps"), false)?;
    swaps.extend(crate::edge_swap::read(f.remove("edge_edits"), true)?);
    let mesh_controls = crate::mesh_control::read(f.remove("mesh_controls"))?;
    let bends = match (f.remove("bend_feature"), f.remove("bend_features")) {
        (None, None) => vec![],
        (Some(name), None) => vec![string(name)?],
        (None, Some(syntax::ExprKind::List(names))) if !names.is_empty() => names
            .iter()
            .map(|e| string(&e.kind))
            .collect::<Result<Vec<_>, _>>()?,
        _ => return Err("use bend_feature or a nonempty bend_features list".into()),
    };
    if !bends.is_empty() && (!swaps.is_empty() || !mesh_controls.is_empty()) {
        return Err("edge edits require a planar shell; folded and curved patches are unsupported".into());
    }
    if imported && !groups.is_empty() {
        return Err(
            "imported_plate supports the exterior and a bore named by hole_feature and bore_center_mm".into(),
        );
    }
    let chord = f.remove("max_chord_mm").map(scalar).transpose()?.unwrap_or(0.02);
    let smoothing = f.remove("smooth_passes").map(scalar).transpose()?.unwrap_or(5.);
    if !(0. ..=20.).contains(&smoothing) || smoothing.fract() != 0. {
        return Err("smooth_passes must be an integer between 0 and 20".into());
    }
    let quality_limit = f.remove("min_quality").map(scalar).transpose()?.unwrap_or(0.);
    let area_limit = f
        .remove("max_relative_area_error")
        .map(scalar)
        .transpose()?
        .unwrap_or(0.005);
    if let Some(k) = f.keys().next() {
        return Err(format!("unknown shell study field {k}"));
    }
    if !(size > 0.
        && chord > 0.
        && hole_size > 0.
        && hole_size <= size
        && e > 0.
        && nu > -1.
        && nu < 0.5
        && (0. ..=1.).contains(&quality_limit)
        && (0. ..1.).contains(&area_limit))
    {
        return Err("invalid shell size, quality limit, area tolerance or material".into());
    }
    let part_path = part_path(path, &part);
    if let Some(data) = preview.as_mut() {
        data.part = part_path.clone();
        data.sheet = sheet.clone();
        data.size_mm = size;
        data.hole_size_mm = hole_size;
        data.hole_feature = hole_feature.clone();
    }
    let bytes =
        forge_lang::deps::read_source(&part_path).map_err(|err| format!("{}: {err}", part_path.display()))?;
    let src = std::str::from_utf8(&bytes)
        .map_err(|_| format!("{}: stream did not contain valid UTF-8", part_path.display()))?;
    let (run, cache) = forge_lang::run(
        src,
        Options {
            asks: if imported {
                Vec::new()
            } else {
                std::iter::once(format!("{sheet}.top"))
                    .chain(
                        bends
                            .iter()
                            .flat_map(|n| [format!("{n}.top"), format!("{n}.bend_top")]),
                    )
                    .chain(hole_feature.iter().chain(&groups).map(|n| format!("{n}.faces")))
                    .collect()
            },
            dir: part_path.parent().map(Path::to_owned),
            ..Default::default()
        },
        Default::default(),
    );
    if !run.ok() {
        return Err(format!("part evaluation: {:?}", run.errors));
    }
    let last = cache.stage_rcs().last().ok_or("missing final solid stage")?;
    let (native, physical) = if imported {
        let mut matching = run.feats.iter().filter(|f| f.id == sheet && f.kind == "import");
        let feature = matching
            .next()
            .ok_or_else(|| format!("imported solid {sheet} not found"))?;
        if matching.next().is_some() {
            return Err(format!("ambiguous imported solid {sheet}"));
        }
        let solid = last
            .solids
            .iter()
            .find(|s| s.id == feature.idx)
            .ok_or_else(|| format!("imported solid {sheet} is absent from the final part"))?;
        (None, &solid.body)
    } else {
        let s = run
            .sheets
            .iter()
            .find(|s| s.id == sheet)
            .ok_or("named native sheet not found")?;
        let graph = &s.sheet;
        if !graph.forms.is_empty() || !graph.mounts.is_empty() || !graph.punches.is_empty() {
            return Err("shell preparation cannot yet represent forming, punches or hardware".into());
        }
        if bends.is_empty() && (graph.walls.len() != 1 || !graph.joints.is_empty()) {
            return Err("select a flat wall or name each flange with bend_feature or bend_features".into());
        }
        let folded = s.folded.as_ref().ok_or("missing finished sheet")?;
        if !last
            .solids
            .iter()
            .any(|v| v.id == s.solid_id && &v.body == folded)
        {
            return Err(
                "final physical solid differs from the native sheet graph; check subsequent solid operations"
                    .into(),
            );
        }
        (Some(s), folded)
    };
    let body = forge_model::finish(physical.clone());
    if expected.is_some_and(|placed| placed != physical && placed != &body) {
        return Err("placed assembly body differs from the solid used by this mesh recipe".into());
    }
    let mass = forge_topo::mass::mass(&body).map_err(|e| e.to_string())?;
    let selector_offset = 1 + 2 * bends.len();
    let mut resolved = run.asked.iter().skip(selector_offset);
    let mut take_sides = |name: &str| -> Result<BTreeSet<FaceId>, String> {
        let Some((_, Asked::Faces(names, _))) = resolved.next() else {
            return Err(format!("cut feature {name} did not resolve to sheet side faces"));
        };
        complete_faces(&body, names, name)
    };
    let faces_at = |i: usize| -> Result<BTreeSet<FaceId>, String> {
        let Some((selector, Asked::Faces(names, _))) = run.asked.get(i) else {
            return Err("sheet skin selector did not resolve".into());
        };
        complete_faces(&body, names, selector)
    };
    let wall_at = |i| {
        let faces = faces_at(i)?;
        if faces.len() != 1 {
            return Err("expected one connected planar wall skin".to_owned());
        }
        Ok(*faces.first().unwrap())
    };
    let (face, frame, thickness, selected_sides) = if let Some(s) = native {
        let sides = hole_feature.as_deref().map(&mut take_sides).transpose()?;
        (wall_at(0)?, s.sheet.frame, s.sheet.gauge.thickness, sides)
    } else {
        let plate = crate::imported_plate::extract_with_mass(&body, &mass)?;
        let sides = bore_center
            .map(|center| {
                let mut matches = plate
                    .bores
                    .iter()
                    .filter(|b| b.center.distance(center) <= forge_math::tol::LINEAR);
                let side = matches
                    .next()
                    .ok_or("bore_center_mm does not match a through-bore midpoint")?
                    .side;
                if matches.next().is_some() {
                    return Err("bore_center_mm matches multiple through-bores");
                }
                Ok(BTreeSet::from([side]))
            })
            .transpose()?;
        (plate.skin, plate.frame, plate.thickness, sides)
    };
    let mut cut_sets = Vec::new();
    for name in groups {
        let sides = take_sides(&name)?;
        cut_sets.push(CutSet {
            name,
            sides,
            seen: BTreeSet::new(),
            nodes: Vec::new(),
        });
    }
    // The named sizing rim is a public CAD assignment. Certify its complete
    // face group in inspection, standalone decks and assembled meshes.
    if let (Some(name), Some(sides)) = (&hole_feature, &selected_sides) {
        cut_sets.push(CutSet {
            name: name.clone(),
            sides: sides.clone(),
            seen: BTreeSet::new(),
            nodes: vec![],
        });
    }
    let controls = Controls {
        size,
        hole_size,
        chord,
        smoothing: smoothing as usize,
        field: sizing::SizeField::new(&mesh_controls, frame),
    };
    if let Some(s) = native.filter(|_| !bends.is_empty()) {
        let mut flanges = Vec::new();
        for (i, name) in bends.iter().enumerate() {
            flanges.push(bend::Flange {
                name,
                wall: wall_at(1 + i * 2)?,
                bands: faces_at(2 + i * 2)?,
            });
        }
        let domain = bend::Domain {
            sheet: s,
            body: &body,
            base: face,
            flanges,
            mass: &mass,
        };
        let mut model = bend::build(
            domain,
            &controls,
            selected_sides.as_ref(),
            hole_feature.as_deref(),
            cut_sets,
            preview.as_deref_mut(),
        )?;
        if hole_feature.is_some() {
            check_selected_group(&mut model.sets, None)?;
        }
        let mut report = model.check(&sheet, thickness, size, area_limit, quality_limit, preview)?;
        let cards = case::prepare(
            &cases,
            selected_case,
            &model.points,
            &model.sets,
            model.holes + 1,
            &mut report,
        )?;
        if let Some(path) = output {
            write_deck(
                path,
                &model.points,
                &model.triangles,
                &model.sets,
                [e, nu, thickness],
                true,
                &cards,
            )?;
        }
        return Ok(ShellSummary {
            nodes: model.points.len(),
            elements: model.triangles.len(),
            mesh: collect_mesh.then_some(ShellMesh {
                points: model.points,
                triangles: model.triangles,
                sets: model.sets,
                loops: model.holes + 1,
                material: [e, nu, thickness],
            }),
            report,
        });
    }
    if !matches!(body.face(face).surface, Surface::Plane(_)) {
        return Err("sheet skin must be planar".into());
    }
    let cad_area = mass
        .faces
        .iter()
        .find(|(f, _)| *f == face)
        .ok_or("missing reference area")?
        .1;
    if !(cad_area > 0. && (thickness * cad_area - mass.volume).abs() <= 1e-8 * mass.volume) {
        return Err("skin area times gauge disagrees with sheet volume".into());
    }
    if cad_area / size / size > 100000. {
        return Err("shell area exceeds the meshing budget for size_mm".into());
    }
    if cad_area / size / size + controls.field.extra_elements(size) > 200000. {
        return Err(
            "mesh size controls exceed the meshing budget: use a larger size or a smaller region".into(),
        );
    }
    let SkinMesh {
        mut mesh,
        loops,
        selected_loop,
        max_sag,
        sized,
        ..
    } = skin_mesh(&body, face, frame, &controls, selected_sides.as_ref(), None)?;
    for cut in &mut cut_sets {
        cut.collect(&body, face, &loops, 0)?;
    }
    let mut extra_sets = cut_sets
        .into_iter()
        .map(CutSet::finish)
        .collect::<Result<Vec<_>, _>>()?;
    if let Some(i) = selected_loop {
        check_selected_group(&mut extra_sets, Some(&loops[i]))?;
    }
    if preview.is_some() || !swaps.is_empty() {
        if let Some(seed) = crate::edge_swap::cad_seed(&body, face, frame, thickness, (&part, &sheet)) {
            let state = crate::edge_swap::replay(
                seed,
                &mut mesh,
                &loops,
                &swaps,
                crate::edge_swap::EditGeometry {
                    frame,
                    depth: -thickness / 2.,
                    size,
                    minimum: quality_limit,
                },
                preview.is_some(),
            )?;
            if let Some(data) = preview.as_mut() {
                data.edge_swap_state = state;
            }
        } else if !swaps.is_empty() {
            return Err("edge edits require validated planar line and circular trims".into());
        }
    }
    // Manual mesh controls, anchored by place: each reattaches or says why not, never failing
    // the study (crate::mesh_control).
    let mut control_statuses = Vec::new();
    if !mesh_controls.is_empty() {
        if crate::edge_swap::cad_seed(&body, face, frame, thickness, (&part, &sheet)).is_none() {
            return Err("mesh controls require validated planar line and circular trims".into());
        }
        let mut planar = crate::mesh_control::Planar {
            mesh: &mut mesh,
            loops: &loops,
            geometry: crate::edge_swap::EditGeometry {
                frame,
                depth: -thickness / 2.,
                size,
                minimum: quality_limit,
            },
        };
        control_statuses = crate::mesh_control::replay_planar(&mut planar, &mesh_controls, &sized);
        if let Some(data) = preview.as_mut() {
            if let Some(state) = data.edge_swap_state.as_mut() {
                state.invalidate();
            }
            data.controls.clone_from(&control_statuses);
        }
    }
    if let Some(data) = preview.as_mut() {
        data.patches.push(Patch {
            feature: sheet.clone(),
            bend: false,
            elements: 0..mesh.triangles.len(),
        });
        data.qualities.reserve_exact(mesh.triangles.len());
    }
    let metrics = FlatMetrics::scan(
        mesh.triangles.iter().copied(),
        |i| mesh.points[i as usize],
        preview.as_mut().map(|data| &mut data.qualities),
    )?;
    metrics.accept(cad_area, area_limit, size, quality_limit, preview.as_deref_mut())?;
    let mut case_report = String::new();
    let nodes = mesh.points.len();
    let elements = mesh.triangles.len();
    let loop_count = loops.len();
    let mut prepared_mesh = None;
    if collect_mesh || output.is_some() || !cases.is_empty() || selected_case.is_some() {
        let points = mesh
            .points
            .iter()
            .map(|p| frame.point_to_world(Point3::new(p.x, p.y, -thickness / 2.)))
            .collect::<Vec<_>>();
        if let Some(state) = preview
            .as_deref_mut()
            .and_then(|data| data.edge_swap_state.as_mut())
        {
            state.points = mesh.points;
        }
        let sets = loops
            .into_iter()
            .enumerate()
            .map(|(i, lp)| {
                let name = if Some(i) == selected_loop {
                    format!("CUT_{}", hole_feature.as_deref().unwrap())
                } else if i == 0 {
                    "OUTER".into()
                } else {
                    format!("LOOP_{i}")
                };
                (name, lp)
            })
            .chain(extra_sets)
            .collect::<Vec<_>>();
        let cards = case::prepare(
            &cases,
            selected_case,
            &points,
            &sets,
            loop_count,
            &mut case_report,
        )?;
        if let Some(path) = output {
            write_deck(
                path,
                &points,
                &mesh.triangles,
                &sets,
                [e, nu, thickness],
                false,
                &cards,
            )?;
        }
        if collect_mesh {
            prepared_mesh = Some(ShellMesh {
                points,
                triangles: mesh.triangles,
                sets,
                loops: loop_count,
                material: [e, nu, thickness],
            });
        }
    }
    let reference = FlatReference {
        cad_area,
        area_limit,
        max_sag,
        case_report,
    };
    let report = reference.report(
        &sheet,
        thickness,
        [loop_count, nodes, elements],
        &metrics,
        &control_statuses,
    );
    if let Some(state) = preview.and_then(|data| data.edge_swap_state.as_mut()) {
        state.reference = Some(reference);
    }
    Ok(ShellSummary {
        nodes,
        elements,
        mesh: prepared_mesh,
        report,
    })
}

#[derive(Debug)]
pub(crate) struct FlatReference {
    pub cad_area: f64,
    pub area_limit: f64,
    max_sag: f64,
    case_report: String,
}

impl FlatReference {
    pub(crate) fn report(
        &self,
        sheet: &str,
        thickness: f64,
        [loop_count, nodes, elements]: [usize; 3],
        metrics: &FlatMetrics,
        controls: &[crate::mesh_control::Status],
    ) -> String {
        let Self {
            cad_area,
            max_sag,
            case_report,
            ..
        } = self;
        let FlatMetrics {
            area,
            min_quality,
            worst_element,
            max_edge,
        } = metrics;
        let controls: String = controls.iter().map(|c| c.line() + "\n").collect();
        format!(
            "sheet {sheet}\ngauge {thickness} mm\nholes {}\nnodes {}\nS3 triangles {}\nCAD skin area {cad_area:.6} mm2\nmesh area {area:.6} mm2\nmaximum edge {max_edge:.6} mm\nmaximum arc chord deviation {max_sag:.8} mm\nminimum triangle quality {min_quality:.6} at element {worst_element}\n{controls}{case_report}",
            loop_count - 1,
            nodes,
            elements
        )
    }
}

pub(crate) struct FlatMetrics {
    area: f64,
    pub min_quality: f64,
    pub worst_element: usize,
    max_edge: f64,
}

impl FlatMetrics {
    pub(crate) fn scan(
        triangles: impl Iterator<Item = [u32; 3]>,
        point: impl Fn(u32) -> Point2,
        mut qualities: Option<&mut Vec<f64>>,
    ) -> Result<Self, String> {
        let mut area = 0.;
        let mut min_quality = f64::INFINITY;
        let mut worst_element = 0;
        let mut max_edge = 0_f64;
        for (i, tri) in triangles.enumerate() {
            let [a, b, c] = tri.map(&point);
            let twice_area = (b - a).cross(c - a);
            let lengths = [a.distance(b), b.distance(c), c.distance(a)];
            let quality = quality([a, b, c]);
            if !quality.is_finite() || quality <= 0. {
                return Err("invalid shell triangle".into());
            }
            if let Some(data) = qualities.as_mut() {
                data.push(quality);
            }
            area += twice_area / 2.;
            if quality < min_quality {
                min_quality = quality;
                worst_element = i + 1;
            }
            max_edge = lengths.into_iter().fold(max_edge, f64::max);
        }
        Ok(Self {
            area,
            min_quality,
            worst_element,
            max_edge,
        })
    }

    fn accept(
        &self,
        cad_area: f64,
        area_limit: f64,
        size: f64,
        quality_limit: f64,
        preview: Option<&mut InspectionData>,
    ) -> Result<(), String> {
        let Self {
            area,
            min_quality,
            worst_element,
            max_edge,
        } = *self;
        let error = ((area - cad_area) / cad_area).abs();
        check_acceptance(
            worst_element != 0 && error <= area_limit && max_edge <= size * (1. + 1e-10),
            min_quality,
            quality_limit,
            worst_element,
            preview,
            || {
                format!(
                    "shell mesh failed acceptance: area error {error:.8}, minimum quality {min_quality:.8} at element {worst_element}, maximum edge {max_edge:.8} mm"
                )
            },
        )
    }

    pub(crate) fn accept_edit(
        &self,
        reference: &FlatReference,
        size: f64,
        minimum: f64,
    ) -> Result<Option<String>, String> {
        let mut draft = InspectionData::default();
        self.accept(
            reference.cad_area,
            reference.area_limit,
            size,
            minimum,
            Some(&mut draft),
        )?;
        Ok(draft.quality_issue)
    }
}

// The last group independently resolves all contours owned by the sizing cut.
fn check_selected_group(
    sets: &mut Vec<(String, Vec<u32>)>,
    planar_rim: Option<&[u32]>,
) -> Result<(), String> {
    let (name, mut group) = sets.pop().ok_or("missing verified hole assignment")?;
    let single = planar_rim
        .or_else(|| sets.iter().find(|(n, _)| *n == name).map(|(_, v)| v.as_slice()))
        .ok_or("missing selected hole")?;
    if single == group {
        return Ok(());
    }
    let mut nodes = single.to_vec();
    nodes.sort_unstable();
    group.sort_unstable();
    if nodes != group {
        return Err(format!("{name} does not bind the complete authored hole group"));
    }
    Ok(())
}

fn write_deck(
    path: &Path,
    points: &[Point3],
    triangles: &[[u32; 3]],
    sets: &[(String, Vec<u32>)],
    material: [f64; 3],
    folded: bool,
    cards: &str,
) -> Result<(), String> {
    let [e, nu, thickness] = material;
    let mut deck = format!(
        "** ForgeCAD {}sheet midsurface (mm, N, MPa)\n** LOOP_n node sets are local to this mesh revision.\n*NODE\n",
        if folded { "folded " } else { "flat " },
    );
    if !cards.is_empty() {
        deck.insert_str(0, "*HEADING\nForgeCAD shell static case (mm, N, MPa)\n");
    }
    for (i, &q) in points.iter().enumerate() {
        ccx::node(&mut deck, i + 1, q)?;
    }
    deck.push_str("*ELEMENT, TYPE=S3, ELSET=SHEET\n");
    for (i, &tri) in triangles.iter().enumerate() {
        ccx::element(&mut deck, i + 1, tri);
    }
    for (name, ids) in sets {
        ccx::node_set(&mut deck, name, ids);
    }
    ccx::elastic(&mut deck, "STOCK", e, nu)?;
    ccx::section(&mut deck, "SHEET", "STOCK", thickness)?;
    deck.push_str(cards);
    fs::write(path, deck).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use forge_topo::Name;

    #[test]
    fn mixed_resolved_and_missing_face_roles_refuse_the_whole_selection() {
        let mut body = Body::default();
        let shell = body.add_shell();
        let role = Name::feature(17);
        let plane = Surface::Plane(forge_geom::Plane { frame: Frame::WORLD });
        let face = body.add_face(shell, plane, true, role);
        assert_eq!(
            complete_faces(&body, &[role, role], "mount").unwrap(),
            BTreeSet::from([face])
        );
        assert!(
            complete_faces(&body, &[role, Name::feature(18)], "mount")
                .unwrap_err()
                .contains("unresolved face")
        );
    }
}
