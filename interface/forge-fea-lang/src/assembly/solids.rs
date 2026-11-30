//! Tet10 and mixed shell/solid assignment audits. Each definition is meshed once in its own frame.
use super::{
    Output, PlacedSheet, Recipe,
    bonded::{BondedSolution, Case},
    canonical, prepare, program, read_source,
};
use crate::{shell, solid};
use forge_lang::deps::{self, Deps};
use forge_math::{Box3, Frame, Point3, hash::Hash128};
use forge_topo::Body;
use std::{
    fmt::Write,
    path::{Path, PathBuf},
    sync::Arc,
};

#[derive(Debug)]
pub struct SolidDefinition {
    pub label: String,
    pub study: PathBuf,
    pub preview: Arc<solid::SolidPreview>,
}

/// Local Tet10 definitions and solved rigid occurrence transforms. No per-copy mesh expansion.
#[derive(Default, Debug)]
pub struct SolidScene {
    pub assembly: PathBuf,
    pub definitions: Vec<SolidDefinition>,
    pub occurrences: Vec<PlacedSheet>,
    pub unassigned: usize,
    pub reference: usize,
    pub suppressed: usize,
    pub report: String,
    pub dependencies: Deps,
}

#[derive(Default)]
pub(super) struct Audit {
    case: Option<Case>,
    models: Vec<SolidDefinition>,
    pub scene: Option<SolidScene>,
    solution: Option<BondedSolution>,
    pub list: bool,
    pub signature: bool,
    pub phases: Vec<Deps>,
    definitions: Vec<(String, String, Box3)>,
    pub solid_elements: u64,
}

pub(super) struct Definition {
    pub nodes: usize,
    pub elements: usize,
    pub issue: Option<String>,
}

impl Audit {
    pub fn solving(&self) -> bool {
        self.case.is_some()
    }
    pub fn definition(
        &mut self,
        recipe: &Recipe,
        source: &Path,
        expected: &Body,
    ) -> Result<Definition, String> {
        let (nodes, elements, issue, signature, bounds, part, inputs) = if recipe.solid {
            let model = solid::prepare_bound(&recipe.path, &recipe.source, Some(expected))?;
            let mesh = &model.domain.mesh;
            let bounds = if self.list {
                Box3::from_points(mesh.points.iter().map(|p| Point3::new(p.x, p.y, p.z)))
            } else {
                Box3::EMPTY
            };
            let (nodes, cells) = (mesh.points.len(), mesh.cells.len());
            let signature = self.signature.then(|| model.signature());
            if self.solving() {
                if let Some(issue) = &model.quality_issue {
                    return Err(issue.clone());
                }
                if model.domain.restraints.is_some() || model.study.pressure.is_some() {
                    return Err(
                        "a bonded force case requires solid studies with a fixed patch and a total force"
                            .into(),
                    );
                }
            }
            let info = (
                nodes,
                cells,
                model.quality_issue.clone(),
                signature,
                bounds,
                model.part.clone(),
                model.dependencies.clone(),
            );
            if self.solving() || self.scene.is_some() {
                self.models.push(SolidDefinition {
                    label: recipe.label.clone(),
                    study: recipe.path.clone(),
                    preview: Arc::new(model),
                });
            }
            info
        } else {
            if self.solving() {
                return Err("a bonded solid case cannot use shell definitions".into());
            }
            let model = shell::preview_bound(
                &recipe.path,
                &recipe.source,
                crate::fields(&recipe.program)?,
                Some(expected),
            )?;
            let bounds = if self.list {
                Box3::from_points(model.mesh.points.iter().copied())
            } else {
                Box3::EMPTY
            };
            (
                model.mesh.points.len(),
                model.mesh.triangles.len(),
                model.quality_issue.clone(),
                self.signature.then(|| model.signature()),
                bounds,
                model.part,
                model.dependencies,
            )
        };
        if canonical(&part)? != source {
            return Err(format!(
                "part source for {} changed during preparation",
                recipe.label
            ));
        }
        self.phases.push(inputs);
        self.definitions
            .push((recipe.label.clone(), signature.unwrap_or_default(), bounds));
        Ok(Definition {
            nodes,
            elements,
            issue,
        })
    }

    pub fn finish(
        &mut self,
        placements: &mut Vec<PlacedSheet>,
        counts: [usize; 3],
        report: &mut String,
    ) -> Result<(), String> {
        if let Some(case) = &self.case {
            self.solution = Some(case.solve(placements, &self.models, counts[0])?);
        } else if let Some(scene) = &mut self.scene {
            scene.occurrences = std::mem::take(placements);
            scene.definitions = std::mem::take(&mut self.models);
            [scene.unassigned, scene.reference, scene.suppressed] = counts;
        } else if self.signature {
            *report = placed_signature(
                self.definitions
                    .iter()
                    .map(|(label, sig, _)| (label.as_str(), sig.clone())),
                placements,
                counts,
            );
            report.push('\n');
        } else if self.list {
            for placed in placements {
                let (label, _, local) = &self.definitions[placed.definition];
                // Transform the eight corners of the definition's mesh box. A rotated
                // irregular solid need not fill its enclosing box.
                let mut world = Box3::EMPTY;
                for x in [local.x.lo, local.x.hi] {
                    for y in [local.y.lo, local.y.hi] {
                        for z in [local.z.lo, local.z.hi] {
                            let p = placed.pose.point_to_world(Point3::new(x, y, z));
                            if !p.is_finite() {
                                return Err(format!("nonfinite placed mesh for {}", placed.name));
                            }
                            world.include(p);
                        }
                    }
                }
                writeln!(
                    report,
                    "mesh envelope {} definition {label} world mm ({}, {}, {}) to ({}, {}, {})",
                    placed.name, world.x.lo, world.y.lo, world.z.lo, world.x.hi, world.y.hi, world.z.hi
                )
                .unwrap();
            }
        }
        Ok(())
    }
}

impl SolidScene {
    /// Fingerprint the published definition meshes and placements without re-reading CAD.
    pub fn signature(&self) -> String {
        placed_signature(
            self.definitions
                .iter()
                .map(|d| (d.label.as_str(), d.preview.signature())),
            &self.occurrences,
            [self.unassigned, self.reference, self.suppressed],
        )
    }
}

fn placed_signature<'a>(
    definitions: impl Iterator<Item = (&'a str, String)>,
    placements: &[PlacedSheet],
    counts: [usize; 3],
) -> String {
    let definitions: Vec<_> = definitions.collect();
    let mut hash = Hash128::new();
    hash.str("forgecad.structural-assembly/1");
    let mut order: Vec<_> = definitions.iter().collect();
    order.sort_unstable_by_key(|d| d.0);
    hash.word(order.len() as u64);
    for (label, sig) in order {
        hash.str(label);
        hash.str(sig);
    }
    let mut sorted: Vec<_> = placements.iter().collect();
    sorted.sort_unstable_by_key(|occ| &occ.name);
    hash.word(sorted.len() as u64);
    for occ in sorted {
        hash.str(&occ.name);
        hash.str(definitions[occ.definition].0);
        hash_frame(&mut hash, occ.pose);
    }
    for n in counts {
        hash.word(n as u64);
    }
    format!("forgecad.structural-assembly/1 {:032x}", hash.finish())
}

fn hash_frame(hash: &mut Hash128, frame: Frame) {
    for v in [
        frame.origin.to_vec(),
        frame.x().get(),
        frame.y().get(),
        frame.z().get(),
    ] {
        hash.f64(v.x);
        hash.f64(v.y);
        hash.f64(v.z);
    }
}

fn run(path: &Path, source: Option<&str>, audit: &mut Audit, case: Option<&str>) -> Result<String, String> {
    let watch = deps::watch();
    let result = (|| {
        let manifest = match source {
            Some(src) => program(path, src)?,
            None => program(path, &read_source(path)?)?,
        };
        if audit.scene.is_some() && crate::fields(&manifest)?.contains_key("shell_studies") {
            return Err("mixed shell and Tet10 assemblies use --assembly-mesh for inspection".into());
        }
        if let Some(name) = case {
            audit.case = Some(Case::read(&crate::fields(&manifest)?, name)?);
        }
        prepare(path, &manifest, Output::Solids(audit))
    })();
    let outer = watch.done();
    if !Deps::current_many(std::iter::once(&outer).chain(&audit.phases)) {
        return Err(
            "assembly inputs changed during solid mesh inspection; retry on the current model".into(),
        );
    }
    if let Some(scene) = &mut audit.scene {
        scene.dependencies = outer;
    }
    result
}

pub(super) fn inspect(path: &Path, list: bool, signature: bool) -> Result<String, String> {
    run(
        path,
        None,
        &mut Audit {
            list,
            signature,
            ..Default::default()
        },
        None,
    )
}

pub(super) fn solve_case(path: &Path, name: &str) -> Result<BondedSolution, String> {
    let mut audit = Audit::default();
    run(path, None, &mut audit, Some(name))?;
    audit.solution.ok_or_else(|| "missing bonded pair solve".into())
}

/// Prepare the supplied (possibly unsaved) solid-only assembly manifest.
pub fn solid_scene(path: &Path, source: &str) -> Result<SolidScene, String> {
    let mut audit = Audit {
        scene: Some(SolidScene::default()),
        ..Default::default()
    };
    let report = run(path, Some(source), &mut audit, None)?;
    let mut scene = audit.scene.expect("solid scene was requested");
    scene.report = report;
    Ok(scene)
}
