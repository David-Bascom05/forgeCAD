//! Mesh native sheet definitions once and bind each mesh to its solved physical occurrences.
use super::{assembly, fields, shell, string};
use forge_lang::syntax::{self, ExprKind, Stmt};
use forge_math::Frame;
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt::Write,
    fs,
    path::{Path, PathBuf},
};

pub(super) struct PlacedSheet {
    pub(super) name: String,
    pub(super) definition: usize,
    pub(super) pose: Frame,
}

#[derive(Default)]
pub(super) struct Scene {
    pub(super) definitions: Vec<shell::ShellMesh>,
    pub(super) occurrences: Vec<PlacedSheet>,
}

struct Recipe {
    definition: usize,
    label: String,
    path: PathBuf,
    program: Vec<Stmt>,
    slots: BTreeSet<usize>,
    count: usize,
}

fn program(path: &Path) -> Result<Vec<Stmt>, String> {
    let src = fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    syntax::parse(&src).map_err(|e| format!("{}: {e:?}", path.display()))
}

fn canonical(path: &Path) -> Result<PathBuf, String> {
    forge_dirs::fs::canonicalize(path).map_err(|e| format!("{}: {e}", path.display()))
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
        let prog = program(&path)?;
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
    Ok((canonical(&parent(path).join(document))?, recipes))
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

pub(super) fn run(path: &Path, list: bool) -> Result<String, String> {
    prepare(path, &program(path)?, list, None)
}

pub(super) fn scene(path: &Path, manifest: &[Stmt]) -> Result<Scene, String> {
    let mut scene = Scene::default();
    prepare(path, manifest, false, Some(&mut scene))?;
    scene.occurrences.sort_unstable_by(|a, b| a.name.cmp(&b.name));
    Ok(scene)
}

fn prepare(
    path: &Path,
    manifest: &[Stmt],
    list: bool,
    mut scene: Option<&mut Scene>,
) -> Result<String, String> {
    let (assembly_path, mut recipes) = read_manifest(path, manifest, scene.is_some())?;
    let root = parent(&assembly_path);
    let run = assembly::evaluate_for_connections(&assembly_path, true)?;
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
                    if let Some(scene) = scene.as_mut() {
                        scene.occurrences.push(PlacedSheet {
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
                    if scene.is_some() {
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
        if let Some(state) = excluded_state {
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
        if let Some(scene) = scene.as_mut() {
            let mesh = shell::build_mesh(&recipe.path, fields(&recipe.program)?, expected)
                .map_err(|e| format!("shell study {}: {e}", recipe.label))?;
            nodes = instanced(nodes, recipe.count, mesh.points.len())?;
            elements = instanced(elements, recipe.count, mesh.triangles.len())?;
            super::assembly_seam::check_budget(nodes, elements)?;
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
    if scene.is_some() {
        return Ok(String::new());
    }
    for ((state, doc, body), count) in excluded {
        writeln!(report, "{state} source {doc} body {body} occurrences {count}").unwrap();
    }
    writeln!(report,"meshed definitions {}\nassigned occurrences {assigned}\nunassigned occurrences {unassigned}\nreference occurrences {reference}\nsuppressed occurrences {inactive}\ninstanced nodes {nodes}\ninstanced S3 elements {elements}",recipes.len()).unwrap();
    report.push_str(&names);
    Ok(report)
}
