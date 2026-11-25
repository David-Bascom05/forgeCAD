//! Mesh native sheet definitions once and bind each mesh to its solved physical occurrences.
use crate::{fields, shell, string};
use forge_lang::deps::{self, Deps};
use forge_lang::syntax::{self, ExprKind, Stmt};
use forge_math::Frame;
use forge_topo::Body;
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt::Write,
    path::{Path, PathBuf},
    sync::Arc,
};

#[derive(Clone, Debug)]
pub struct PlacedSheet {
    pub name: String,
    pub definition: usize,
    pub pose: Frame,
}

#[derive(Default)]
pub struct Scene {
    pub definitions: Vec<shell::ShellMesh>,
    pub occurrences: Vec<PlacedSheet>,
}

/// An assembly study's assigned geometry, in definition-local coordinates.
#[derive(Debug)]
pub struct AssemblyDefinition {
    pub label: String,
    pub study: PathBuf,
    pub preview: Arc<shell::Preview>,
}

/// A solved placement per active assigned occurrence. Coupled seam and case
/// semantics belong to deck generation and are not certified by this snapshot.
#[derive(Debug, Default)]
pub struct AssemblyPreview {
    pub assembly: PathBuf,
    pub definitions: Vec<AssemblyDefinition>,
    pub occurrences: Vec<PlacedSheet>,
    pub remeshed: usize,
    pub reused: usize,
    pub unassigned: usize,
    pub reference: usize,
    pub suppressed: usize,
    pub dependencies: Deps,
}

struct Cached {
    study: PathBuf,
    source: Arc<str>,
    placed: Arc<Body>,
    preview: Arc<shell::Preview>,
}

type Entries = BTreeMap<PathBuf, Arc<Cached>>;

/// Definitions from the last successful revision. Clones share immutable meshes
/// and exact placed bodies; failed updates never publish a partial revision.
#[derive(Clone, Default)]
pub struct AssemblyCache {
    entries: Arc<Entries>,
}

impl AssemblyCache {
    pub fn update(&mut self, path: &Path, source: &str) -> Result<AssemblyPreview, String> {
        self.update_current(path, source)?
            .ok_or_else(|| "assembly mesh inputs changed during preparation".into())
    }

    /// A changed input during preparation returns `Ok(None)`: start a fresh revision.
    /// A stable invalid study returns its diagnostic. Neither case replaces the cache.
    pub fn update_current(&mut self, path: &Path, source: &str) -> Result<Option<AssemblyPreview>, String> {
        let mut phases = Vec::with_capacity(2);
        let mut snapshot = AssemblyPreview::default();
        let mut next = Entries::new();
        let observation = deps::watch();
        let prepared = syntax::parse(source)
            .map_err(|e| format!("{}: {e:?}", path.display()))
            .and_then(|manifest| {
                prepare(
                    path,
                    &manifest,
                    Output::Preview {
                        phases: &mut phases,
                        previous: &self.entries,
                        next: &mut next,
                        snapshot: &mut snapshot,
                    },
                )
            });
        snapshot.dependencies = observation.done();
        self.publish(snapshot, next, &phases, prepared)
    }

    fn publish(
        &mut self,
        snapshot: AssemblyPreview,
        next: Entries,
        phases: &[Deps],
        prepared: Result<String, String>,
    ) -> Result<Option<AssemblyPreview>, String> {
        // The most recent read wins in a combined watch. Earlier assembly/recipe
        // reads can thus be stale even if all files in the combined watch match.
        // Check this on errors too: a mixed generation can fail exact body binding.
        if !snapshot.dependencies.current()
            || !phases.iter().all(Deps::current)
            || !snapshot
                .definitions
                .iter()
                .all(|d| d.preview.dependencies.current())
        {
            return Ok(None);
        }
        prepared?;
        self.entries = Arc::new(next);
        Ok(Some(snapshot))
    }
}

enum Output<'a> {
    Audit {
        list: bool,
    },
    Deck {
        scene: &'a mut Scene,
        budget: fn(u64, u64) -> Result<(), String>,
    },
    Preview {
        phases: &'a mut Vec<Deps>,
        previous: &'a Entries,
        next: &'a mut Entries,
        snapshot: &'a mut AssemblyPreview,
    },
}

impl Output<'_> {
    fn observe<T>(&mut self, read: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
        let Self::Preview { phases, .. } = self else {
            return read();
        };
        let watch = deps::watch();
        let result = read();
        phases.push(watch.done());
        result
    }
}

struct Recipe {
    definition: usize,
    label: String,
    path: PathBuf,
    program: Vec<Stmt>,
    source: Arc<str>,
    slots: BTreeSet<usize>,
    count: usize,
}

impl Recipe {
    /// Reuse requires an exact body comparison independently of the path and file stamps.
    fn preview(
        &self,
        source: &Path,
        placed: &Arc<Body>,
        previous: &Entries,
    ) -> Result<(Arc<Cached>, bool), String> {
        if let Some(cached) = previous.get(source)
            && cached.study == self.path
            && cached.source == self.source
            && &cached.placed == placed
            && cached.preview.dependencies.current()
        {
            deps::merge(&cached.preview.dependencies);
            return Ok((Arc::clone(cached), true));
        }
        let preview = shell::preview_bound(&self.path, fields(&self.program)?, Some(placed))
            .map_err(|e| format!("shell study {}: {e}", self.label))?;
        if canonical(&preview.part)? != source {
            return Err(format!(
                "part source for {} changed during preparation",
                self.label
            ));
        }
        Ok((
            Arc::new(Cached {
                study: self.path.clone(),
                source: Arc::clone(&self.source),
                placed: Arc::clone(placed),
                preview: Arc::new(preview),
            }),
            false,
        ))
    }
}

fn read_source(path: &Path) -> Result<String, String> {
    if !deps::watching() {
        return forge_dirs::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()));
    }
    let bytes = deps::read_source(path).map_err(|e| format!("{}: {e}", path.display()))?;
    String::from_utf8(bytes).map_err(|e| format!("{}: {e}", path.display()))
}

fn program(path: &Path, source: &str) -> Result<Vec<Stmt>, String> {
    syntax::parse(source).map_err(|e| format!("{}: {e:?}", path.display()))
}

fn canonical(path: &Path) -> Result<PathBuf, String> {
    deps::canonicalize(path).map_err(|e| format!("{}: {e}", path.display()))
}

fn parent(path: &Path) -> &Path {
    path.parent().unwrap_or(Path::new("."))
}

fn read_manifest(
    path: &Path,
    manifest: &[Stmt],
    coupled: bool,
) -> Result<(PathBuf, BTreeMap<PathBuf, Recipe>), String> {
    let mut f = fields(manifest)?;
    let document = string(f.remove("assembly").ok_or("missing assembly")?)?;
    let Some(ExprKind::Map(entries)) = f.remove("shell_studies") else {
        return Err("shell_studies requires a map of names to shell study files".into());
    };
    if coupled {
        // The coupled case reader validates the entities attached to these meshes.
        f.remove("seams");
        f.remove("static_cases");
    }
    if let Some(key) = f.keys().next() {
        return Err(format!("unknown assembly mesh manifest field {key}"));
    }
    if entries.is_empty() {
        return Err("shell_studies is empty".into());
    }
    let mut labels = BTreeSet::new();
    let mut recipes = BTreeMap::new();
    for (label, expr) in entries {
        if !labels.insert(label) {
            return Err(format!("duplicate shell study label {label}"));
        }
        let path = parent(path).join(string(&expr.kind)?);
        let text = read_source(&path)?;
        let prog = program(&path, &text)?;
        let f = fields(&prog)?;
        if !f.contains_key("sheet") {
            return Err(format!("{label} must be a native sheet study"));
        }
        let source = canonical(&parent(&path).join(string(f.get("part").ok_or("missing study part")?)?))?;
        let recipe = Recipe {
            definition: 0,
            label: label.clone(),
            path,
            program: prog,
            source: text.into(),
            slots: BTreeSet::new(),
            count: 0,
        };
        if recipes.insert(source.clone(), recipe).is_some() {
            return Err(format!(
                "multiple shell studies target the same part {}",
                source.display()
            ));
        }
    }
    for (index, recipe) in recipes.values_mut().enumerate() {
        recipe.definition = index;
    }
    Ok((parent(path).join(document), recipes))
}

// Assembly document keys name canonical source files, relative to the top assembly directory
// where possible. Generated parts and variants retain distinct non-file keys.
fn recipe_source(root: &Path, doc: &str) -> Option<(PathBuf, bool)> {
    if doc.starts_with(['#', '?']) || doc.starts_with(forge_lang::stdparts::KEY) {
        return None;
    }
    let (source, variant) = doc.split_once('|').map_or((doc, false), |(path, _)| (path, true));
    Some((root.join(source), variant))
}

fn pose_text(out: &mut String, frame: Frame) {
    let p = frame.origin;
    let x = frame.x().get();
    let z = frame.z().get();
    write!(
        out,
        " origin mm ({}, {}, {}) x ({}, {}, {}) z ({}, {}, {})",
        p.x, p.y, p.z, x.x, x.y, x.z, z.x, z.y, z.z
    )
    .unwrap();
}

pub fn run(path: &Path, list: bool) -> Result<String, String> {
    prepare(path, &program(path, &read_source(path)?)?, Output::Audit { list })
}

pub fn scene(
    path: &Path,
    manifest: &[Stmt],
    budget: fn(u64, u64) -> Result<(), String>,
) -> Result<Scene, String> {
    let mut scene = Scene::default();
    prepare(
        path,
        manifest,
        Output::Deck {
            scene: &mut scene,
            budget,
        },
    )?;
    scene.occurrences.sort_unstable_by(|a, b| a.name.cmp(&b.name));
    Ok(scene)
}

/// Evaluate the exact bodies and solved placements consumed by structural bindings.
pub fn evaluate(source: &str, dir: Option<PathBuf>, geometry: bool) -> forge_lang::Run {
    let options = forge_lang::Options {
        dir,
        render: geometry,
        comp_anchors: geometry,
        meshes: false,
        overlap: false,
        expects: false,
        checks: false,
        ..Default::default()
    };
    forge_lang::run(source, options, Default::default()).0
}

fn prepare(path: &Path, manifest: &[Stmt], mut output: Output<'_>) -> Result<String, String> {
    let list = matches!(output, Output::Audit { list: true });
    let coupled_fields = !matches!(output, Output::Audit { .. });
    let (authored, mut recipes) = output.observe(|| read_manifest(path, manifest, coupled_fields))?;
    let (assembly_path, run) = output.observe(|| {
        let src = read_source(&authored)?;
        let assembly_path = canonical(&authored)?;
        let run = evaluate(&src, assembly_path.parent().map(Path::to_owned), true);
        Ok::<_, String>((assembly_path, run))
    })?;
    let root = parent(&assembly_path);
    if !run.ok() {
        return Err(format!(
            "assembly evaluation: {}",
            run.errors.iter().map(|e| e.text()).collect::<Vec<_>>().join("\n")
        ));
    }
    let asm = run
        .asm
        .as_ref()
        .ok_or("expected an assembly for mesh assignments")?;
    let mut placed = BTreeSet::new();
    let mut excluded = BTreeMap::<(&str, &str, u64), usize>::new();
    let mut unassigned = 0;
    let mut reference = 0;
    let mut assigned = 0;
    let mut names = String::new();

    // Resolve each distinct document just once. Many occurrences share the same source.
    let mut documents = BTreeMap::new();
    for (i, (name, doc, pose)) in asm.occurrences.iter().enumerate() {
        if !placed.insert(name.as_str()) {
            return Err(format!("duplicate solved occurrence {name}"));
        }
        let (body, ref_only) = asm.occ_body[i];
        let (assignment, excluded_state) = if ref_only {
            reference += 1;
            (None, Some("reference"))
        } else {
            let source = documents
                .entry(doc.as_str())
                .or_insert_with(|| recipe_source(root, doc));
            match source
                .as_ref()
                .and_then(|(p, v)| recipes.get_mut(p).map(|r| (r, *v)))
            {
                Some((recipe, true)) => {
                    return Err(format!(
                        "occurrence {name} uses variant {doc}; shell study {} describes the default source",
                        recipe.label
                    ));
                }
                Some((recipe, false)) => {
                    let slot = asm.occ_part[i].ok_or_else(|| {
                        format!("assigned occurrence {name} of {doc} has no exact placed body")
                    })?;
                    let occurrences = match &mut output {
                        Output::Deck { scene, .. } => Some(&mut scene.occurrences),
                        Output::Preview { snapshot, .. } => Some(&mut snapshot.occurrences),
                        Output::Audit { .. } => None,
                    };
                    if let Some(occurrences) = occurrences {
                        occurrences.push(PlacedSheet {
                            name: name.clone(),
                            definition: recipe.definition,
                            pose: *pose,
                        });
                    }
                    recipe.slots.insert(slot);
                    recipe.count += 1;
                    assigned += 1;
                    (Some(recipe.label.as_str()), None)
                }
                None => {
                    if matches!(output, Output::Deck { .. }) {
                        return Err(format!(
                            "unassigned physical occurrence {name} of {doc} in coupled shell deck"
                        ));
                    }
                    unassigned += 1;
                    (
                        None,
                        Some(if asm.occ_part[i].is_none() {
                            "unresolved"
                        } else {
                            "unassigned"
                        }),
                    )
                }
            }
        };
        if matches!(output, Output::Audit { .. })
            && let Some(state) = excluded_state
        {
            *excluded.entry((state, doc, body)).or_default() += 1;
        }
        if list {
            if let Some(label) = assignment {
                write!(names, "occurrence {name} assigned {label} source {doc}").unwrap();
            } else if let Some(state) = excluded_state {
                write!(names, "occurrence {name} {state} source {doc}").unwrap();
            }
            pose_text(&mut names, *pose);
            names.push('\n');
        }
    }
    let suppressed: BTreeSet<_> = asm
        .insts
        .iter()
        .filter(|inst| inst.suppressed)
        .map(|inst| inst.path.as_str())
        .collect();
    let mut inactive = 0;
    for inst in asm.insts.iter().filter(|inst| !inst.sub) {
        let name = inst.path.as_str();
        if suppressed.contains(name)
            || name
                .match_indices('.')
                .any(|(i, _)| suppressed.contains(&name[..i]))
        {
            if placed.contains(name) {
                return Err(format!(
                    "suppressed occurrence {name} appears in the solved inventory"
                ));
            }
            inactive += 1;
            if list {
                writeln!(names, "occurrence {name} suppressed declaration {}", inst.file).unwrap();
            }
        } else if !placed.contains(name) {
            return Err(format!(
                "physical occurrence {name} of {} lacks a solved placement",
                inst.file
            ));
        }
    }

    let mut report = String::new();
    let mut nodes = 0_u64;
    let mut elements = 0_u64;
    let instanced = |total: u64, count: usize, each: usize| {
        (count as u64)
            .checked_mul(each as u64)
            .and_then(|n| total.checked_add(n))
            .ok_or("instanced mesh count overflow")
    };
    for (source, recipe) in &recipes {
        let mut slots = recipe.slots.iter();
        let first = slots.next().ok_or_else(|| {
            format!(
                "shell study {} has no live physical occurrence of {}",
                recipe.label,
                source.display()
            )
        })?;
        let expected = &asm.parts[*first];
        // Explicit body selections and default placements can expose raw or finished copies
        // of the same exact solid. A different body from this file needs its own assignment.
        let mut finished = None;
        for &slot in slots {
            let candidate = &asm.parts[slot];
            if expected != candidate
                && finished.get_or_insert_with(|| forge_model::finish((**expected).clone()))
                    != &forge_model::finish((**candidate).clone())
            {
                return Err(format!(
                    "shell study {} matches different placed bodies of {}",
                    recipe.label,
                    source.display()
                ));
            }
        }
        if let Output::Preview {
            previous,
            next,
            snapshot,
            ..
        } = &mut output
        {
            let (entry, reused) = recipe.preview(source, expected, previous)?;
            if reused {
                snapshot.reused += 1;
            } else {
                snapshot.remeshed += 1;
            }
            snapshot.definitions.push(AssemblyDefinition {
                label: recipe.label.clone(),
                study: recipe.path.clone(),
                preview: Arc::clone(&entry.preview),
            });
            next.insert(source.clone(), entry);
            continue;
        }
        if let Output::Deck { scene, budget } = &mut output {
            let mesh = shell::build_mesh(&recipe.path, fields(&recipe.program)?, expected)
                .map_err(|e| format!("shell study {}: {e}", recipe.label))?;
            nodes = instanced(nodes, recipe.count, mesh.points.len())?;
            elements = instanced(elements, recipe.count, mesh.triangles.len())?;
            budget(nodes, elements)?;
            scene.definitions.push(mesh);
            continue;
        }
        let mesh = shell::inspect_mesh(&recipe.path, fields(&recipe.program)?, Some(expected))
            .map_err(|e| format!("shell study {}: {e}", recipe.label))?;
        let display = source.strip_prefix(root).unwrap_or(source);
        writeln!(
            report,
            "assigned {} occurrences {} nodes {} S3 elements {} source {}",
            recipe.label,
            recipe.count,
            mesh.nodes,
            mesh.elements,
            display.display()
        )
        .unwrap();
        nodes = instanced(nodes, recipe.count, mesh.nodes)?;
        elements = instanced(elements, recipe.count, mesh.elements)?;
    }
    if let Output::Preview { snapshot, .. } = &mut output {
        snapshot.assembly = assembly_path;
        snapshot.unassigned = unassigned;
        snapshot.reference = reference;
        snapshot.suppressed = inactive;
        return Ok(String::new());
    }
    if matches!(output, Output::Deck { .. }) {
        return Ok(String::new());
    }
    for ((state, doc, body), count) in excluded {
        writeln!(report, "{state} source {doc} body {body} occurrences {count}").unwrap();
    }
    writeln!(report,"meshed definitions {}\nassigned occurrences {assigned}\nunassigned occurrences {unassigned}\nreference occurrences {reference}\nsuppressed occurrences {inactive}\ninstanced nodes {nodes}\ninstanced S3 elements {elements}",recipes.len()).unwrap();
    report.push_str(&names);
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_overwritten_read_requeues_early_binding_errors_and_successes() {
        let path = std::env::temp_dir().join(format!("forge-fea-mixed-generation-{}.fg", std::process::id()));
        let mut cache = AssemblyCache::default();
        for prepared in [Err("placed body differs".into()), Ok(String::new())] {
            std::fs::write(&path, "first geometry revision").unwrap();
            let mut snapshot = AssemblyPreview::default();
            let mut next = Entries::new();
            let mut phases = Vec::new();
            let outer = deps::watch();
            let mut output = Output::Preview {
                phases: &mut phases,
                previous: &cache.entries,
                next: &mut next,
                snapshot: &mut snapshot,
            };
            output.observe(|| read_source(&path)).unwrap();
            // Write a new revision between the assembly evaluation and recipe preparation.
            std::fs::write(&path, "second geometry revision").unwrap();
            read_source(&path).unwrap();
            snapshot.dependencies = outer.done();
            assert!(snapshot.dependencies.current());
            assert!(
                cache
                    .publish(snapshot, next, &phases, prepared)
                    .unwrap()
                    .is_none()
            );
        }
        let outer = deps::watch();
        read_source(&path).unwrap();
        let snapshot = AssemblyPreview {
            dependencies: outer.done(),
            ..Default::default()
        };
        assert!(
            cache
                .publish(snapshot, Entries::new(), &[], Ok(String::new()))
                .unwrap()
                .is_some()
        );
        std::fs::remove_file(path).unwrap();
    }
}
