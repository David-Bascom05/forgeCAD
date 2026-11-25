//! Idealize a native sheet from its gauge, folded geometry and trimmed reference skins.
mod bend;
mod case;
use super::{Fields, fields, scalar, string};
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
    fmt::Write,
    fs,
    path::Path,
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
}

struct Controls {
    size: f64,
    hole_size: f64,
    chord: f64,
    smoothing: usize,
}

// Mean-ratio triangle quality, signed so a flipped triangle cannot pass an improvement test.
fn quality([a, b, c]: [Point2; 3]) -> f64 {
    let sum = (a - b).length_sq() + (b - c).length_sq() + (c - a).length_sq();
    2. * 3_f64.sqrt() * (b - a).cross(c - a) / sum
}

// Keep all CAD boundary nodes fixed. Accept a relaxation only when every incident cell stays
// within the size bound and the worst quality in the node's star increases.
fn smooth(mesh: &mut Triangulation, boundary: usize, size: f64, passes: usize) {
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
                pts.iter().all(|p| candidate.distance(*p) <= size) && quality(pts) > worst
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
    } = *controls;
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
        let spacing = if selected { hole_size } else { size };
        let start = points.len() as u32;
        let mut ranges = Vec::new();
        for c in body.lp(lp).coedges() {
            let co = body.coedge(c);
            let edge = body.edge(co.edge);
            let tangent_steps = tangents.and_then(|t| t.get(&co.edge)).copied();
            let span = edge.range.hi - edge.range.lo;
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
    let mut mesh = triangulate_refined(&points, &loops, &interior, Some(&Size(size)))
        .map_err(|e| format!("shell triangulation: {e:?}"))?;
    if smoothing > 0 {
        smooth(&mut mesh, points.len(), size, smoothing);
    }
    Ok(SkinMesh {
        mesh,
        loops,
        selected_loop,
        max_sag,
        edge_nodes,
    })
}

pub(super) fn export(path: &Path, output: &Path, selected_case: Option<&str>) -> Result<String, String> {
    if output.extension().and_then(|s| s.to_str()) != Some("inp") {
        return Err("shell model output must end in .inp".into());
    }
    let src = fs::read_to_string(path).map_err(|e| e.to_string())?;
    let prog = syntax::parse(&src).map_err(|e| format!("study syntax: {e:?}"))?;
    prepare(path, fields(&prog)?, Some(output), selected_case, None).map(|s| s.report)
}

pub(super) struct ShellSummary {
    pub(super) nodes: usize,
    pub(super) elements: usize,
    pub(super) report: String,
}

pub(super) fn inspect_mesh(
    path: &Path,
    fields: Fields<'_>,
    expected: Option<&Body>,
) -> Result<ShellSummary, String> {
    prepare(path, fields, None, None, expected)
}

fn prepare(
    path: &Path,
    mut f: Fields<'_>,
    output: Option<&Path>,
    selected_case: Option<&str>,
    expected: Option<&Body>,
) -> Result<ShellSummary, String> {
    let mut take = |key: &str| {
        f.remove(key)
            .ok_or_else(|| format!("missing shell study field {key}"))
    };
    let part = string(take("part")?)?;
    let sheet = string(take("sheet")?)?;
    let size = scalar(take("size_mm")?)?;
    let e = scalar(take("young_mpa")?)?;
    let nu = scalar(take("poisson")?)?;
    let hole_size = f.remove("hole_size_mm").map(scalar).transpose()?.unwrap_or(size);
    let hole_feature = f.remove("hole_feature").map(string).transpose()?;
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
    let bends = match (f.remove("bend_feature"), f.remove("bend_features")) {
        (None, None) => vec![],
        (Some(name), None) => vec![string(name)?],
        (None, Some(syntax::ExprKind::List(names))) if !names.is_empty() => names
            .iter()
            .map(|e| string(&e.kind))
            .collect::<Result<Vec<_>, _>>()?,
        _ => return Err("use bend_feature or a nonempty bend_features list".into()),
    };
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
    let part_path = path.parent().unwrap_or(Path::new(".")).join(&part);
    let src = fs::read_to_string(&part_path).map_err(|err| format!("{}: {err}", part_path.display()))?;
    let (run, cache) = forge_lang::run(
        &src,
        Options {
            asks: std::iter::once(format!("{sheet}.top"))
                .chain(
                    bends
                        .iter()
                        .flat_map(|n| [format!("{n}.top"), format!("{n}.bend_top")]),
                )
                .chain(hole_feature.iter().chain(&groups).map(|n| format!("{n}.faces")))
                .collect(),
            dir: part_path.parent().map(Path::to_owned),
            ..Default::default()
        },
        Default::default(),
    );
    if !run.ok() {
        return Err(format!("part evaluation: {:?}", run.errors));
    }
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
    let frame = graph.frame;
    let thickness = graph.gauge.thickness;
    let folded = s.folded.as_ref().ok_or("missing finished sheet")?;
    let physical = cache
        .stage_rcs()
        .last()
        .and_then(|stage| stage.solids.iter().find(|v| v.id == s.solid_id));
    if !physical.is_some_and(|v| &v.body == folded) {
        return Err(
            "final physical solid differs from the native sheet graph; check subsequent solid operations"
                .into(),
        );
    }
    let body = forge_model::finish(folded.clone());
    if expected.is_some_and(|placed| placed != folded && placed != &body) {
        return Err("placed assembly body differs from the native sheet used by this mesh recipe".into());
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
    let selected_sides = hole_feature.as_deref().map(&mut take_sides).transpose()?;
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
    // A sizing selector may also carry a case assignment. Check the entire
    // authored feature against physical contours before accepting that assignment.
    let verify_selected = hole_feature.as_ref().is_some_and(|name| {
        cases
            .iter()
            .flat_map(case::Case::targets)
            .any(|target| target == name)
    });
    if let (true, Some(name), Some(sides)) = (verify_selected, &hole_feature, &selected_sides) {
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
    let face = wall_at(0)?;
    if !bends.is_empty() {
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
        )?;
        if verify_selected {
            check_selected_group(&mut model.sets)?;
        }
        let mut report = model.check(&sheet, thickness, size, area_limit, quality_limit)?;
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
    let SkinMesh {
        mesh,
        loops,
        selected_loop,
        max_sag,
        ..
    } = skin_mesh(&body, face, frame, &controls, selected_sides.as_ref(), None)?;
    for cut in &mut cut_sets {
        cut.collect(&body, face, &loops, 0)?;
    }
    let extra_sets = cut_sets
        .into_iter()
        .map(CutSet::finish)
        .collect::<Result<Vec<_>, _>>()?;
    let mut area = 0.;
    let mut min_quality = f64::INFINITY;
    let mut worst_element = 0;
    let mut max_edge = 0_f64;
    for (i, tri) in mesh.triangles.iter().enumerate() {
        let [a, b, c] = tri.map(|i| mesh.points[i as usize]);
        let twice_area = (b - a).cross(c - a);
        let lengths = [a.distance(b), b.distance(c), c.distance(a)];
        let quality = quality([a, b, c]);
        if !quality.is_finite() || quality <= 0. {
            return Err("invalid shell triangle".into());
        }
        area += twice_area / 2.;
        if quality < min_quality {
            min_quality = quality;
            worst_element = i + 1;
        }
        max_edge = lengths.into_iter().fold(max_edge, f64::max);
    }
    let error = ((area - cad_area) / cad_area).abs();
    if mesh.triangles.is_empty()
        || error > area_limit
        || min_quality < quality_limit
        || max_edge > size * (1. + 1e-10)
    {
        return Err(format!(
            "shell mesh failed acceptance: area error {error:.8}, minimum quality {min_quality:.8} at element {worst_element}, maximum edge {max_edge:.8} mm"
        ));
    }
    let mut case_report = String::new();
    if output.is_some() || !cases.is_empty() || selected_case.is_some() {
        let points = mesh
            .points
            .iter()
            .map(|p| frame.point_to_world(Point3::new(p.x, p.y, -thickness / 2.)))
            .collect::<Vec<_>>();
        let mut sets = loops
            .iter()
            .enumerate()
            .map(|(i, lp)| {
                let name = if Some(i) == selected_loop {
                    format!("CUT_{}", hole_feature.as_deref().unwrap())
                } else if i == 0 {
                    "OUTER".into()
                } else {
                    format!("LOOP_{i}")
                };
                (name, lp.clone())
            })
            .chain(extra_sets)
            .collect::<Vec<_>>();
        if verify_selected {
            check_selected_group(&mut sets)?;
        }
        let cards = case::prepare(
            &cases,
            selected_case,
            &points,
            &sets,
            loops.len(),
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
    }
    let report = format!(
        "sheet {sheet}\ngauge {thickness} mm\nholes {}\nnodes {}\nS3 triangles {}\nCAD skin area {cad_area:.6} mm2\nmesh area {area:.6} mm2\nmaximum edge {max_edge:.6} mm\nmaximum arc chord deviation {max_sag:.8} mm\nminimum triangle quality {min_quality:.6} at element {worst_element}\n{case_report}",
        loops.len() - 1,
        mesh.points.len(),
        mesh.triangles.len()
    );
    Ok(ShellSummary {
        nodes: mesh.points.len(),
        elements: mesh.triangles.len(),
        report,
    })
}

// The last group independently resolves all contours owned by the sizing cut.
fn check_selected_group(sets: &mut Vec<(String, Vec<u32>)>) -> Result<(), String> {
    let (name, mut group) = sets.pop().ok_or("missing verified hole assignment")?;
    let (_, single) = sets
        .iter()
        .find(|(n, _)| *n == name)
        .ok_or("missing selected hole")?;
    let mut nodes = single.clone();
    nodes.sort_unstable();
    group.sort_unstable();
    if nodes != group {
        return Err(format!("{name} does not bind the complete authored hole group"));
    }
    Ok(())
}

// CalculiX reads only the first 20 characters of each real data field.
fn write_real(out: &mut String, value: f64) -> Result<(), String> {
    if !value.is_finite() {
        return Err("nonfinite solver deck field".into());
    }
    let start = out.len();
    write!(out, "{value}").unwrap();
    if out.len() - start <= 20 {
        return Ok(());
    }
    out.truncate(start);
    write!(out, "{value:e}").unwrap();
    if out.len() - start <= 20 {
        return Ok(());
    }
    for precision in (12..=16).rev() {
        out.truncate(start);
        write!(out, "{value:.precision$e}").unwrap();
        if out.len() - start <= 20 && out[start..].parse::<f64>().is_ok_and(|n| n.is_finite()) {
            return Ok(());
        }
    }
    Err("real value exceeds solver field precision or range".into())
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
    for (i, q) in points.iter().enumerate() {
        write!(deck, "{}", i + 1).unwrap();
        for value in [q.x, q.y, q.z] {
            deck.push_str(", ");
            write_real(&mut deck, value)?;
        }
        deck.push('\n');
    }
    deck.push_str("*ELEMENT, TYPE=S3, ELSET=SHEET\n");
    for (i, tri) in triangles.iter().enumerate() {
        let [a, b, c] = tri.map(|v| v + 1);
        writeln!(deck, "{}, {a}, {b}, {c}", i + 1).unwrap();
    }
    for (name, lp) in sets {
        writeln!(deck, "*NSET, NSET={name}").unwrap();
        for chunk in lp.chunks(16) {
            let line = chunk
                .iter()
                .map(|v| (v + 1).to_string())
                .collect::<Vec<_>>()
                .join(", ");
            writeln!(deck, "{line}").unwrap();
        }
    }
    deck.push_str("*MATERIAL, NAME=STOCK\n*ELASTIC\n");
    write_real(&mut deck, e)?;
    deck.push_str(", ");
    write_real(&mut deck, nu)?;
    deck.push_str("\n*SHELL SECTION, ELSET=SHEET, MATERIAL=STOCK\n");
    write_real(&mut deck, thickness)?;
    deck.push('\n');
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
