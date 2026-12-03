//! CAD-bound Tet10 preprocessing shared by the CLI and interactive workbench.
pub mod boundary;
pub mod calculix;
mod cases;
pub mod deck;
mod face_size;
pub mod results;
pub use cases::set_active_case;
pub use forge_fea::cell_faces;
mod prism;
mod probe;
mod revolved;
mod selection;
mod unstructured;
use crate::{Fields, fields, force_vector, scalar, string};
use forge_fea::{Mesh, TetInspection};
use forge_lang::{Options, anchors::Asked, deps, syntax};
use forge_math::{Vec3, hash::Hash128};
use forge_topo::{Body, FaceId, Name};
use std::{
    fmt::Write as _,
    path::{Path, PathBuf},
};

#[derive(Clone, Debug)]
pub struct BoreProbe {
    pub wall: String,
    pub offset: f64,
    pub width: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mesher {
    Automatic,
    Unstructured,
}

#[derive(Clone, Debug)]
pub struct Study {
    pub active_case: Option<String>,
    pub case_names: Vec<String>,
    pub part: String,
    pub domain: String,
    pub mesher: Mesher,
    pub fixed: String,
    pub coupled_z: Option<String>,
    pub loaded: String,
    pub refine: Option<String>,
    pub h: f64,
    pub circumferential: Option<f64>,
    pub local_h: f64,
    pub e: f64,
    pub nu: f64,
    pub force: Vec3,
    pub pressure: Option<f64>,
    pub probe: Option<BoreProbe>,
    pub min_quality: f64,
    pub max_relative_volume_error: f64,
    pub tet_splits: Vec<String>,
    /// Manual controls anchored by place; a solid study takes splits and face sizes.
    pub mesh_controls: Vec<crate::mesh_control::Control>,
    /// Face sizes resolved on the part, mm by CAD face: set when the study meshes.
    pub face_sizes: std::collections::BTreeMap<forge_topo::FaceId, f64>,
}

impl Study {
    /// Identify an error from either preprocessing or the downstream linear solve.
    pub fn case_error(&self, error: String) -> String {
        if let Some(case) = &self.active_case {
            let prefix = format!("solid case {case}: ");
            if !error.starts_with(&prefix) {
                return prefix + &error;
            }
        }
        error
    }
}

pub fn read(fields: Fields<'_>) -> Result<Study, String> {
    cases::read(fields)
}

fn read_one(mut fields: Fields<'_>) -> Result<Study, String> {
    let has_pressure = fields.contains_key("pressure_mpa");
    let mut take = |k: &str| fields.remove(k).ok_or_else(|| format!("missing study field {k}"));
    let part = string(take("part")?)?;
    let domain = string(take("domain")?)?;
    let quarter = domain == "revolved_quarter";
    let fixed = string(take(if quarter { "fixed_z" } else { "fixed" })?)?;
    let loaded = string(take("loaded")?)?;
    let e = scalar(take("young_mpa")?)?;
    let nu = scalar(take("poisson")?)?;
    let h = scalar(take("size_mm")?)?;
    let (force, pressure) = if quarter || has_pressure {
        let p = scalar(take("pressure_mpa")?)?;
        if p <= 0. {
            return Err("pressure_mpa must be positive".into());
        }
        (Vec3::ZERO, Some(p))
    } else {
        (force_vector(take("force_n")?, "force_n")?, None)
    };
    let mesher = match fields.remove("mesher").map(string).transpose()?.as_deref() {
        None => Mesher::Automatic,
        Some("unstructured") if domain == "solid" => Mesher::Unstructured,
        _ => return Err("mesher = \"unstructured\" requires a full solid domain".into()),
    };
    let circumferential = fields.remove("circumferential_mm").map(scalar).transpose()?;
    if circumferential.is_some_and(|h| !quarter || h <= 0.) {
        return Err("circumferential_mm requires a positive size in a quarter-revolution study".into());
    }
    let coupled_z = fields.remove("coupled_z").map(string).transpose()?;
    if coupled_z.is_some() && !quarter {
        return Err("coupled_z currently requires a revolved quarter".into());
    }
    let (refine, local_h) = match (fields.remove("refine"), fields.remove("local_mm")) {
        (Some(r), Some(s)) => (Some(string(r)?), scalar(s)?),
        (None, None) => (None, h),
        _ => return Err("refine and local_mm must appear together".into()),
    };
    let probe = match (
        fields.remove("probe_wall"),
        fields.remove("probe_offset_mm"),
        fields.remove("probe_width_mm"),
    ) {
        (None, None, None) => None,
        (Some(wall), Some(offset), Some(width)) => {
            let (offset, width) = (scalar(offset)?, scalar(width)?);
            if width <= 0. || offset <= width / 2. {
                return Err("probe cube must lie outside the bore".into());
            }
            Some(BoreProbe {
                wall: string(wall)?,
                offset,
                width,
            })
        }
        _ => return Err("probe_wall, probe_offset_mm and probe_width_mm must appear together".into()),
    };
    let min_quality = fields
        .remove("min_quality")
        .map(scalar)
        .transpose()?
        .unwrap_or(0.);
    let max_relative_volume_error = fields
        .remove("max_relative_volume_error")
        .map(scalar)
        .transpose()?
        .unwrap_or(1e-3);
    if !(0. ..=1.).contains(&min_quality) {
        return Err("invalid solid quality or volume tolerance".into());
    }
    if !(0. ..=1e-3).contains(&max_relative_volume_error) {
        return Err("max_relative_volume_error must be between 0 and 0.001".into());
    }
    let tet_splits = crate::solid_edit::read(fields.remove("tet_splits"))?;
    let mesh_controls = crate::mesh_control::read(fields.remove("mesh_controls"))?;
    if let Some(c) = mesh_controls.iter().position(|c| {
        !matches!(
            c.kind,
            crate::mesh_control::Kind::Split | crate::mesh_control::Kind::FaceSize { .. }
        )
    }) {
        return Err(format!(
            "mesh control {}: a solid study takes split and face_size controls; swap, collapse, smooth, lock, size and edge_size are for shell studies",
            c + 1
        ));
    }
    if let Some(k) = fields.keys().next() {
        return Err(format!("unknown study field {k}"));
    }
    if !(h > 0.
        && local_h > 0.
        && local_h <= h
        && e > 0.
        && nu > -1.
        && nu < 0.5
        && force.length().is_finite()
        && (force.length() > 0. || pressure.is_some()))
    {
        return Err("invalid material, force, or element sizes".into());
    }
    Ok(Study {
        active_case: None,
        case_names: Vec::new(),
        part,
        domain,
        mesher,
        fixed,
        coupled_z,
        loaded,
        refine,
        h,
        circumferential,
        local_h,
        e,
        nu,
        force,
        pressure,
        probe,
        min_quality,
        max_relative_volume_error,
        tet_splits,
        mesh_controls,
        face_sizes: Default::default(),
    })
}

pub struct Domain {
    pub restraints: Option<(Vec<u8>, Vec<usize>)>,
    pub mesh: Mesh,
    pub probe: Option<(Vec3, [Vec3; 8])>,
    pub fraction: f64,
    pub cad_volume: f64,
    pub loaded_area: f64,
    /// CAD area comparison allows quadratic approximation for curved supports or trims.
    pub loaded_area_tolerance: f64,
    /// What became of each manual mesh control, in `mesh_controls` order.
    pub controls: Vec<crate::mesh_control::Status>,
    /// What each face size did when the mesh was made, by its one-based index.
    pub sized: std::collections::BTreeMap<usize, crate::mesh_control::Outcome>,
}

pub struct Binding {
    /// Final topology and cell checks, when already computed for the general mesher.
    pub inspection: Option<TetInspection>,
    pub domain: Option<Domain>,
    pub report: String,
}

pub fn bind(
    study: &Study,
    src: &str,
    dir: Option<&Path>,
    expected: Option<&Body>,
    inspect_only: bool,
) -> Result<Binding, String> {
    let mut binding =
        bind_domain(study, src, dir, expected, inspect_only).map_err(|e| study.case_error(e))?;
    if let Some(name) = &study.active_case {
        binding.report.insert_str(0, &format!("solid case {name}\n"));
    }
    Ok(binding)
}

fn bind_domain(
    study: &Study,
    src: &str,
    dir: Option<&Path>,
    expected: Option<&Body>,
    inspect_only: bool,
) -> Result<Binding, String> {
    let mut sources = vec![study.fixed.as_str(), study.loaded.as_str()];
    sources.extend(study.refine.as_deref());
    sources.extend(study.probe.as_ref().map(|p| p.wall.as_str()));
    sources.extend(study.coupled_z.as_deref());
    let imported = study.domain == "imported_solid";
    let selectors = sources
        .iter()
        .map(|s| selection::Selector::parse(s))
        .collect::<Result<Vec<_>, _>>()?;
    let geometric = selectors.iter().any(Option::is_some);
    if geometric && study.domain != "solid" {
        return Err("plane_at and cylinder_at require the solid domain".into());
    }
    let opts = Options {
        asks: sources
            .iter()
            .zip(&selectors)
            .filter(|(_, selector)| !imported && selector.is_none())
            .map(|(source, _)| (*source).to_owned())
            .collect(),
        dir: dir.map(Path::to_owned),
        ..Default::default()
    };
    let (run, cache) = forge_lang::run(src, opts, Default::default());
    if !run.ok() {
        return Err(format!("part evaluation: {:?}", run.errors));
    }
    let quarter = study.domain == "revolved_quarter";
    let folded;
    let body = if study.domain == "solid" || quarter || imported {
        if run.solids.len() != 1 || run.asm.is_some() || !run.sheets.is_empty() {
            return Err(
                "solid domain requires one authored solid; select a folded sheet by name for inspection"
                    .into(),
            );
        }
        run.body.as_ref()
    } else {
        // The selector saw the finished faces, including a bore made from two half-cylinders.
        folded = run
            .sheets
            .iter()
            .find(|s| s.id == study.domain)
            .and_then(|s| s.folded.clone())
            .map(forge_model::finish);
        folded.as_ref()
    }
    .ok_or_else(|| format!("unavailable physical domain {}", study.domain))?;
    // The single part's final unfused solid and its finished selectable face body
    // are the two representations that can be supplied by the assembly checker.
    let final_solid = cache
        .stage_rcs()
        .last()
        .and_then(|stage| (stage.solids.len() == 1).then(|| &stage.solids[0].body));
    if expected.is_some_and(|placed| placed != body && final_solid != Some(placed)) {
        return Err("placed assembly body differs from the solid used by this mesh recipe".into());
    }
    let mass = forge_topo::mass::mass(body).map_err(|e| format!("domain mass properties: {e}"))?;
    if imported {
        let mut physical = cache.history().0.iter().filter(|f| {
            !matches!(
                f,
                forge_model::Feature::Param(_)
                    | forge_model::Feature::Sketch(_)
                    | forge_model::Feature::Plane(_)
                    | forge_model::Feature::Work(_)
            )
        });
        if !matches!(physical.next(), Some(forge_model::Feature::Import(_))) || physical.next().is_some() {
            return Err("imported_solid requires one unmodified imported solid".into());
        }
        let mut binding = prism::imported(study, body, &mass, inspect_only)?;
        if let Some(domain) = &mut binding.domain {
            replay(study, domain)?;
        }
        return Ok(binding);
    }
    let mut areas = Vec::new();
    let mut face_groups = Vec::new();
    let mut names = Vec::new();
    let mut report = format!("part {}\ndomain {}\n", study.part, study.domain);
    let labels = [if quarter { "fixed_z" } else { "fixed" }, "loaded"]
        .into_iter()
        .chain(study.refine.as_ref().map(|_| "refine"))
        .chain(study.probe.as_ref().map(|_| "probe"))
        .chain(study.coupled_z.as_ref().map(|_| "coupled_z"));
    let index = geometric.then(|| forge_bool::Index::new(body));
    let mut answered = run.asked.iter();
    for ((expr, selector), label) in sources.into_iter().zip(selectors).zip(labels) {
        let actual = if let Some(selector) = selector {
            selector.resolve(expr, body, index.as_ref().unwrap())?
        } else {
            let Some((asked, Asked::Faces(roles, _))) = answered.next() else {
                return Err(format!("selection {expr} did not resolve to faces"));
            };
            if asked != expr {
                return Err("part did not return the requested CAD selection".into());
            }
            let mut faces = std::collections::BTreeSet::new();
            for &role in roles {
                let resolved = forge_lang::build::role_faces(body, role);
                if resolved.is_empty() {
                    return Err(format!(
                        "selection {expr} has an unresolved face in domain {}",
                        study.domain
                    ));
                }
                faces.extend(resolved);
            }
            faces
        };
        if actual.is_empty() {
            return Err(format!("selection {expr} is empty in domain {}", study.domain));
        }
        let area = mass
            .faces
            .iter()
            .filter(|(id, _)| actual.contains(id))
            .map(|(_, a)| a)
            .sum::<f64>();
        writeln!(report, "{label} {expr}: {} face(s), {area:.6} mm2", actual.len()).unwrap();
        areas.push(area);
        names.push(
            actual
                .iter()
                .map(|&id| body.face(id).name)
                .collect::<std::collections::BTreeSet<Name>>(),
        );
        face_groups.push(actual);
    }
    if !face_groups[0].is_disjoint(&face_groups[1]) {
        return Err("fixed and loaded faces overlap".into());
    }
    if inspect_only {
        return Ok(Binding {
            report,
            domain: None,
            inspection: None,
        });
    }
    if study.domain != "solid" && !quarter {
        return Err("folded sheet inspection available; shell solve is unimplemented".into());
    }
    let mut unstructured = false;
    // Face sizes: each names the CAD face nearest its place; the general mesher sizes any face,
    // so a study that asks for one meshes with it. A revolved quarter sizes its refine face only.
    let face_sized = study
        .mesh_controls
        .iter()
        .any(|c| matches!(c.kind, crate::mesh_control::Kind::FaceSize { .. }));
    let mut sized = std::collections::BTreeMap::new();
    let mut resized = None;
    if face_sized && quarter {
        for (i, c) in study.mesh_controls.iter().enumerate() {
            if matches!(c.kind, crate::mesh_control::Kind::FaceSize { .. }) {
                sized.insert(
                    i + 1,
                    crate::mesh_control::Outcome::NotAttached(
                        "a revolved quarter sizes only its refine face (refine and local_mm)".into(),
                    ),
                );
            }
        }
    } else if face_sized {
        let mut with = study.clone();
        for (i, size, found) in face_size::resolve(body, &study.mesh_controls, study.h)? {
            let outcome = match found {
                Ok(face) => {
                    let s = size.min(study.h);
                    let t = with.face_sizes.entry(face).or_insert(s);
                    *t = t.min(s);
                    let area = mass
                        .faces
                        .iter()
                        .find(|(f, _)| *f == face)
                        .map_or(0., |(_, a)| *a);
                    let capped = if size > study.h {
                        format!(" (capped at size_mm {})", study.h)
                    } else {
                        String::new()
                    };
                    crate::mesh_control::Outcome::Applied(format!(
                        "CAD face of {area:.2} mm2 meshed at {} mm{capped}",
                        s
                    ))
                }
                Err(why) => crate::mesh_control::Outcome::NotAttached(why),
            };
            sized.insert(i, outcome);
        }
        resized = Some(with);
    }
    let study = resized.as_ref().unwrap_or(study);
    let (mesh, probe, restraints, fraction) = if quarter {
        let sector = revolved::mesh(study, &cache, body, &names)?;
        (
            sector.mesh,
            sector.probe,
            Some((sector.free, sector.tied_z)),
            0.25,
        )
    } else {
        let swept = if study.mesher == Mesher::Automatic && !geometric && !face_sized {
            prism::try_mesh(study, &cache, body, &names)
        } else {
            Ok(None)
        };
        let (mesh, samples) = match swept {
            Ok(Some(pair)) => pair,
            other => {
                let samples = study
                    .probe
                    .as_ref()
                    .map(|p| {
                        probe::samples(
                            p,
                            body,
                            &face_groups[2 + usize::from(study.refine.is_some())],
                            &cache,
                        )
                    })
                    .transpose()?;
                let mesh = unstructured::mesh(study, body, &face_groups).map_err(|e| match other {
                    Err(swept_failure) => format!("{e}; swept mesh also declined: {swept_failure}"),
                    _ => e,
                })?;
                unstructured = true;
                report.push_str("mesher unstructured\n");
                (mesh, samples)
            }
        };
        (mesh, samples, None, 1.)
    };
    let mut domain = Domain {
        restraints,
        mesh,
        probe,
        fraction,
        cad_volume: mass.volume * fraction,
        loaded_area: areas[1] * fraction,
        loaded_area_tolerance: cad_area_tolerance(body, face_groups[1].iter().copied()),
        controls: Vec::new(),
        sized,
    };
    replay(study, &mut domain)?;
    let inspection = if unstructured {
        let checked = forge_fea::inspect_tets(&domain.mesh)?;
        forge_fea::check_surface_clearance(&domain.mesh.points, &checked.boundary)?;
        Some(checked)
    } else {
        None
    };
    Ok(Binding {
        inspection,
        report,
        domain: Some(domain),
    })
}

fn replay(study: &Study, domain: &mut Domain) -> Result<(), String> {
    crate::solid_edit::replay(&mut domain.mesh, &study.tet_splits)?;
    domain.controls =
        crate::solid_edit::replay_controls(&mut domain.mesh, &study.mesh_controls, &domain.sized);
    if let Some((free, _)) = &mut domain.restraints {
        free.resize(domain.mesh.points.len(), 7);
    }
    Ok(())
}

fn parse(source: &str) -> Result<Study, String> {
    let program = syntax::parse(source).map_err(|e| format!("study syntax: {e:?}"))?;
    read(fields(&program)?)
}

/// Resolve the exact authored part relative to the study's location.
pub fn source_part(path: &Path, source: &str) -> Result<PathBuf, String> {
    Ok(path.parent().unwrap_or(Path::new(".")).join(parse(source)?.part))
}

pub struct SolidPreview {
    pub study: Study,
    pub part: PathBuf,
    pub domain: Domain,
    pub inspection: TetInspection,
    pub quality_issue: Option<String>,
    pub dependencies: deps::Deps,
    pub report: String,
}

impl std::fmt::Debug for SolidPreview {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SolidPreview")
            .field("part", &self.part)
            .field("study", &self.study)
            .field("nodes", &self.domain.mesh.points.len())
            .field("cells", &self.domain.mesh.cells.len())
            .field("quality_issue", &self.quality_issue)
            .finish_non_exhaustive()
    }
}

impl SolidPreview {
    /// A portable fingerprint of the published mesh, its assigned nodes and material.
    pub fn signature(&self) -> String {
        let m = &self.domain.mesh;
        let mut h = Hash128::new();
        h.str("forgecad.tet10/1");
        h.str(&self.study.domain);
        h.str(&self.study.fixed);
        h.str(&self.study.loaded);
        h.word(m.points.len() as u64);
        for p in &m.points {
            h.f64(p.x);
            h.f64(p.y);
            h.f64(p.z);
        }
        h.word(m.cells.len() as u64);
        for t in &m.cells {
            for &v in t {
                h.word(v as u64);
            }
        }
        h.word(m.fixed.len() as u64);
        for &v in &m.fixed {
            h.word(v as u64);
        }
        h.word(m.loaded.len() as u64);
        for t in &m.loaded {
            for &v in t {
                h.word(v as u64);
            }
        }
        h.word(u64::from(self.domain.restraints.is_some()));
        if let Some((free, tied)) = &self.domain.restraints {
            h.bytes(free);
            h.word(tied.len() as u64);
            for &v in tied {
                h.word(v as u64);
            }
        }
        h.f64(self.study.e);
        h.f64(self.study.nu);
        if let Some(case) = &self.study.active_case {
            h.str("solid_case");
            h.str(case);
            h.str(self.study.coupled_z.as_deref().unwrap_or(""));
            if let Some(pressure) = self.study.pressure {
                h.str("pressure");
                h.f64(pressure);
            } else {
                h.str("force");
                for x in [self.study.force.x, self.study.force.y, self.study.force.z] {
                    h.f64(x);
                }
            }
        }
        format!("forgecad.tet10/1 {:032x}", h.finish())
    }
}

fn cad_area_tolerance(body: &Body, faces: impl IntoIterator<Item = FaceId>) -> f64 {
    use forge_geom::{Curve, Surface};
    let curved = faces.into_iter().any(|id| {
        let face = body.face(id);
        !matches!(face.surface, Surface::Plane(_))
            || face.loops.iter().any(|&lp| {
                body.lp(lp)
                    .coedges()
                    .any(|ce| !matches!(body.edge(body.coedge(ce).edge).curve, Curve::Line(_)))
            })
    });
    if curved { 1e-3 } else { 1e-8 }
}

/// An inspectable acceptance diagnostic on a geometrically valid discretization.
pub fn quality_issue(study: &Study, domain: &Domain, inspection: &TetInspection) -> Option<String> {
    if study.pressure.is_some() && inspection.reversed_load_faces != 0 {
        return Some("pressure requires outward-wound loaded faces".into());
    }
    let worst = inspection.worst_cell;
    let q = inspection.cells[worst].mean_ratio;
    let mut issues = Vec::new();
    if q < study.min_quality {
        issues.push(format!(
            "minimum tetrahedron quality {q:.8} at element {} is below the study minimum {:.8}",
            worst + 1,
            study.min_quality
        ));
    }
    let error = ((inspection.volume - domain.cad_volume) / domain.cad_volume).abs();
    if !error.is_finite() || error > study.max_relative_volume_error {
        issues.push(format!(
            "mesh relative volume error {error:.8} exceeds maximum {:.8}",
            study.max_relative_volume_error
        ));
    }
    let tolerance = domain.loaded_area_tolerance;
    if !domain.loaded_area.is_finite()
        || !inspection.loaded_area.is_finite()
        || (inspection.loaded_area - domain.loaded_area).abs() > tolerance * domain.loaded_area
    {
        issues.push("loaded mesh area disagrees with the selected CAD faces".into());
    }
    (!issues.is_empty()).then(|| issues.join("; "))
}

pub fn prepare(path: &Path, source: &str) -> Result<SolidPreview, String> {
    prepare_bound(path, source, None)
}

/// Prepare without assembling stiffness. A caller matching an assembly occurrence
/// can supply its exact local body. Dependencies include the part and nested imports.
pub fn prepare_bound(path: &Path, source: &str, expected: Option<&Body>) -> Result<SolidPreview, String> {
    let study = parse(source)?;
    let part = path.parent().unwrap_or(Path::new(".")).join(&study.part);
    let watch = deps::watch();
    let bound = (|| {
        let bytes = deps::read_source(&part).map_err(|e| format!("{}: {e}", part.display()))?;
        let source = std::str::from_utf8(&bytes)
            .map_err(|_| format!("{}: stream did not contain valid UTF-8", part.display()))?;
        bind(&study, source, part.parent(), expected, false)
    })();
    let dependencies = watch.done();
    let Binding {
        domain,
        mut report,
        inspection,
    } = bound?;
    let domain = domain.ok_or("missing solid mesh")?;
    let inspection = inspection
        .map_or_else(|| forge_fea::inspect_tets(&domain.mesh), Ok)
        .map_err(|e| study.case_error(e))?;
    let quality_issue = quality_issue(&study, &domain, &inspection);
    writeln!(report,"Tet10 elements {}\nnodes {}\nCAD volume mm3 {:.9}\nmesh volume mm3 {:.9}\nloaded area mm2 {:.9}\nminimum tetrahedron quality {:.8} at element {}",
        domain.mesh.cells.len(),domain.mesh.points.len(),domain.cad_volume,inspection.volume,inspection.loaded_area,inspection.cells[inspection.worst_cell].mean_ratio,inspection.worst_cell+1).unwrap();
    if let Some(issue) = &quality_issue {
        writeln!(report, "mesh quality: {issue}").unwrap();
    }
    for status in &domain.controls {
        writeln!(report, "{}", status.line()).unwrap();
    }
    Ok(SolidPreview {
        study,
        part,
        domain,
        inspection,
        quality_issue,
        dependencies,
        report,
    })
}

/// Replace an authored sizing literal, preserving its surrounding text and CAD selector.
pub fn set_size(source: &str, field: &str, value: f64) -> Result<String, String> {
    if !matches!(field, "size_mm" | "local_mm" | "circumferential_mm") || !value.is_finite() || value <= 0. {
        return Err("expected a positive finite solid mesh size".into());
    }
    let program = syntax::parse(source).map_err(|e| format!("study syntax: {e:?}"))?;
    let expr = program
        .iter()
        .find_map(|s| match &s.kind {
            syntax::StmtKind::Assign { name, value } if name == field => Some(value),
            _ => None,
        })
        .ok_or_else(|| format!("no authored {field} field"))?;
    let edited = crate::edit::replace_number(source, expr, value, field)?;
    parse(&edited)?;
    Ok(edited)
}
