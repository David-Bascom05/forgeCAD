//! Idealize one native flat sheet from its gauge, reference frame and finished, trimmed skin.
use super::{Fields, fields, scalar, string};
use forge_geom::{Curve, CurveGeom, Surface};
use forge_lang::{Options, anchors::Asked, build::role_faces, syntax};
use forge_math::{Frame, Point2, Point3, dmath};
use forge_mesh::{
    Triangulation,
    cdt::{Refine, triangulate_refined},
};
use forge_topo::{Body, FaceId};
use std::{collections::BTreeSet, fmt::Write, fs, path::Path};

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
) -> Result<SkinMesh, String> {
    let Controls {
        size,
        hole_size,
        chord,
        smoothing,
    } = *controls;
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
        for c in body.lp(lp).coedges() {
            let co = body.coedge(c);
            let edge = body.edge(co.edge);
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
            if !count.is_finite() || points.len() as f64 + count > 50000. {
                return Err("shell boundary exceeds the 50000 node budget".into());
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
        loops.push((start..points.len() as u32).collect());
    }
    if selected_sides.is_some() && selected_loop.is_none() {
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
    })
}

pub(super) fn export(path: &Path, output: &Path) -> Result<String, String> {
    if output.extension().and_then(|s| s.to_str()) != Some("inp") {
        return Err("shell model output must end in .inp".into());
    }
    let src = fs::read_to_string(path).map_err(|e| e.to_string())?;
    let prog = syntax::parse(&src).map_err(|e| format!("study syntax: {e:?}"))?;
    prepare(path, fields(&prog)?, Some(output))
}

pub(super) fn prepare(path: &Path, mut f: Fields<'_>, output: Option<&Path>) -> Result<String, String> {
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
    if let Some(name) = &hole_feature
        && (name.len() > 70 || !name.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_'))
    {
        return Err("hole_feature requires a simple authored feature name up to 70 characters".into());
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
    let part_path = path.parent().unwrap_or(Path::new(".")).join(&part);
    let src = fs::read_to_string(&part_path).map_err(|err| format!("{}: {err}", part_path.display()))?;
    let (run, cache) = forge_lang::run(
        &src,
        Options {
            asks: std::iter::once(format!("{sheet}.top"))
                .chain(hole_feature.iter().map(|n| format!("{n}.faces")))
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
    if graph.walls.len() != 1
        || !graph.joints.is_empty()
        || !graph.forms.is_empty()
        || !graph.mounts.is_empty()
        || !graph.punches.is_empty()
    {
        return Err("shell preparation requires one flat wall without formed or hardware features".into());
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
    let Some((_, Asked::Faces(names, _))) = run.asked.first() else {
        return Err("sheet reference skin did not resolve".into());
    };
    let faces: BTreeSet<_> = names.iter().flat_map(|&n| role_faces(&body, n)).collect();
    let mut faces = faces.into_iter();
    let (Some(face), None) = (faces.next(), faces.next()) else {
        return Err("expected one connected reference skin".into());
    };
    if !matches!(body.face(face).surface, Surface::Plane(_)) {
        return Err("sheet skin must be planar".into());
    }
    let mass = forge_topo::mass::mass(&body).map_err(|e| e.to_string())?;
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
    let selected_sides = if hole_feature.is_some() {
        let Some((_, Asked::Faces(names, _))) = run.asked.get(1) else {
            return Err("hole_feature did not resolve to sheet side faces".into());
        };
        Some(names.iter().flat_map(|&n| role_faces(&body, n)).collect())
    } else {
        None
    };
    let controls = Controls {
        size,
        hole_size,
        chord,
        smoothing: smoothing as usize,
    };
    let SkinMesh {
        mesh,
        loops,
        selected_loop,
        max_sag,
    } = skin_mesh(&body, face, frame, &controls, selected_sides.as_ref())?;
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
    if let Some(path) = output {
        let mut deck = String::from(
            "** ForgeCAD flat sheet midsurface (mm, N, MPa)\n** LOOP_n node sets are local to this mesh revision.\n*NODE\n",
        );
        for (i, p) in mesh.points.iter().enumerate() {
            let q = frame.point_to_world(Point3::new(p.x, p.y, -thickness / 2.));
            writeln!(deck, "{}, {}, {}, {}", i + 1, q.x, q.y, q.z).unwrap();
        }
        deck.push_str("*ELEMENT, TYPE=S3, ELSET=SHEET\n");
        for (i, tri) in mesh.triangles.iter().enumerate() {
            let [a, b, c] = tri.map(|v| v + 1);
            writeln!(deck, "{}, {a}, {b}, {c}", i + 1).unwrap();
        }
        for (i, lp) in loops.iter().enumerate() {
            let name = if Some(i) == selected_loop {
                format!("CUT_{}", hole_feature.as_deref().unwrap())
            } else if i == 0 {
                "OUTER".into()
            } else {
                format!("LOOP_{i}")
            };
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
        writeln!(deck,"*MATERIAL, NAME=STOCK\n*ELASTIC\n{e}, {nu}\n*SHELL SECTION, ELSET=SHEET, MATERIAL=STOCK\n{thickness}").unwrap();
        fs::write(path, deck).map_err(|e| format!("{}: {e}", path.display()))?;
    }
    Ok(format!(
        "sheet {sheet}\ngauge {thickness} mm\nholes {}\nnodes {}\nS3 triangles {}\nCAD skin area {cad_area:.6} mm2\nmesh area {area:.6} mm2\nmaximum edge {max_edge:.6} mm\nmaximum arc chord deviation {max_sag:.8} mm\nminimum triangle quality {min_quality:.6} at element {worst_element}\n",
        loops.len() - 1,
        mesh.points.len(),
        mesh.triangles.len()
    ))
}
