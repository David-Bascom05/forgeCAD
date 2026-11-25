//! Inspect the physical endpoints of every assembly joint and constraint in one evaluation.
//! A structural manifest can add exact CAD-to-bore checks from existing occurrence studies.
use super::{assembly, fields, string};
use forge_lang::{
    asm::LinkFamily,
    syntax::{self, ExprKind},
};
use forge_math::Frame;
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt::Write,
    fs,
    path::{Path, PathBuf},
    sync::Arc,
};

#[derive(Clone, Debug, PartialEq)]
enum State {
    Resolved,
    Suppressed,
    Reference,
    Declaration,
    Issue(String),
}

#[derive(Clone, PartialEq)]
struct Endpoint {
    name: (String, String),
    frame: Option<Frame>,
    source_hash: Option<String>,
    body_slot: Option<u64>,
    source: Option<String>,
    pose: Option<Frame>,
}

#[derive(Clone, PartialEq)]
struct Row {
    kind: String,
    state: State,
    ends: Vec<Endpoint>,
    // Full metrics returned by an explicitly declared FEA binding study.
    measurements: String,
}

struct PartGeometry {
    body: Arc<forge_topo::Body>,
    anchors: Option<Arc<forge_lang::anchors::Anchors>>,
}

impl PartGeometry {
    fn same(&self, other: &Self) -> bool {
        self.body == other.body
            && self.anchors.as_ref().map(|a| &a.role_faces) == other.anchors.as_ref().map(|a| &a.role_faces)
    }
}

#[derive(Default)]
struct Audit {
    rows: BTreeMap<String, Row>,
    parts: BTreeMap<usize, PartGeometry>,
    part_of: BTreeMap<String, usize>,
    errors: Vec<String>,
    warnings: Vec<String>,
    occurrences: usize,
    study_sources: BTreeMap<String, String>,
    reused: BTreeSet<String>,
}

fn qualified(owner: &str, name: &str) -> String {
    if name.is_empty() {
        return owner.into();
    }
    if owner.is_empty() {
        name.into()
    } else {
        format!("{owner}.{name}")
    }
}

fn inactive(path: &str, suppressed: &BTreeSet<&str>) -> bool {
    suppressed.contains(path)
        || path
            .match_indices('.')
            .any(|(i, _)| suppressed.contains(&path[..i]))
}

fn manifest(path: &Path) -> Result<(PathBuf, Vec<(String, PathBuf)>), String> {
    let src = fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    // The regular assembly evaluator handles arbitrary Forge syntax (including in-file assemblies).
    if src
        .lines()
        .map(|l| l.split('#').next().unwrap_or("").trim())
        .find(|l| !l.is_empty())
        != Some("structural")
    {
        return Ok((path.to_owned(), vec![]));
    }
    let program = syntax::parse(&src).map_err(|e| format!("manifest syntax: {e:?}"))?;
    let mut fs = fields(&program)?;
    let file = string(fs.remove("assembly").ok_or("missing assembly")?)?;
    let ExprKind::List(list) = fs
        .remove("studies")
        .ok_or("connection manifest requires studies")?
    else {
        return Err("studies requires a list of occurrence study paths".into());
    };
    if let Some(key) = fs.keys().next() {
        return Err(format!("unknown connection manifest field {key}"));
    }
    let dir = path.parent().unwrap_or(Path::new("."));
    let mut studies = BTreeMap::new();
    for item in list {
        let name = string(&item.kind)?;
        if studies.insert(name.clone(), dir.join(&name)).is_some() {
            return Err(format!("duplicate study {name}"));
        }
    }
    Ok((dir.join(file), studies.into_iter().collect()))
}

fn load(path: &Path, baseline: Option<&Audit>) -> Result<Audit, String> {
    let (source, studies) = manifest(path)?;
    // Endpoint-only audits can discard render geometry. Studies request their shared bodies and face roles.
    let run = assembly::evaluate_for_connections(&source, !studies.is_empty())?;
    let mut audit = Audit {
        errors: run.errors.iter().map(|e| e.text()).collect(),
        warnings: run
            .warnings
            .iter()
            .filter_map(|w| match w {
                forge_lang::error::Warning::Asm(n) => Some(n.text()),
                _ => None,
            })
            .collect(),
        ..Default::default()
    };
    let Some(asm) = run.asm.as_ref() else {
        return Err(format!(
            "assembly inventory unavailable for {}\n{}",
            source.display(),
            audit.errors.join("\n")
        ));
    };
    audit.occurrences = asm.occurrences.len();
    let mut index = assembly::AssemblyIndex::new(asm);
    // Only the study's selected body is inspected geometrically. Its peer inputs
    // are solved frames and occurrence metadata, including reference status.
    for (i, (name, _, _)) in asm.occurrences.iter().enumerate() {
        if let Some(part) = asm.occ_part[i] {
            audit.parts.entry(part).or_insert_with(|| PartGeometry {
                body: asm.parts[part].clone(),
                anchors: asm.occ_anchors[i].clone(),
            });
            audit.part_of.insert(name.clone(), part);
        }
    }
    let hashes: BTreeMap<_, _> = asm
        .hashes
        .iter()
        .map(|(doc, hash)| (doc.as_str(), hash))
        .collect();
    let mut equivalent: BTreeMap<(usize, usize), bool> = BTreeMap::new();
    let instances: BTreeMap<_, _> = asm.insts.iter().map(|i| (i.path.as_str(), i)).collect();
    let suppressed: BTreeSet<_> = asm
        .insts
        .iter()
        .filter(|i| i.suppressed)
        .map(|i| i.path.as_str())
        .collect();
    let joints: BTreeSet<_> = asm
        .links
        .iter()
        .filter(|l| l.family == LinkFamily::Joint)
        .map(|l| qualified(&l.owner, &l.id))
        .collect();
    for (link, frames) in asm.links.iter().zip(&asm.link_at) {
        let family = match link.family {
            LinkFamily::Joint => "joint",
            LinkFamily::Constraint => "constraint",
            LinkFamily::Relation => "relation",
            LinkFamily::Fit => "fit",
            LinkFamily::FitRule => "fit rule",
        };
        let key = format!("{family} {}", qualified(&link.owner, &link.id));
        let is_joint = matches!(link.family, LinkFamily::Joint | LinkFamily::Constraint);
        let physical_pair = is_joint || link.family == LinkFamily::Fit;
        let mut reference = false;
        let skipped = link.suppressed
            || inactive(&link.owner, &suppressed)
            || (physical_pair && [&link.a, &link.b].iter().any(|e| inactive(&e.0, &suppressed)));
        let mut problems = Vec::new();
        let mut ends = Vec::new();
        for (end, frame) in [&link.a, &link.b].into_iter().zip(frames) {
            // A relation names a joint, and a fit rule names matchers; neither names an occurrence.
            let i = if physical_pair {
                index.placed.get(end.0.as_str()).copied()
            } else {
                None
            };
            let source_hash = i
                .and_then(|i| hashes.get(asm.occurrences[i].1.as_str()).copied())
                .cloned();
            if link.family == LinkFamily::Relation && !skipped && !joints.contains(&end.0) {
                problems.push(format!("unknown joint {}", end.0));
            }
            if physical_pair && !skipped {
                match i {
                    None if link.family == LinkFamily::Fit
                        && instances.get(end.0.as_str()).is_some_and(|i| i.sub) => {}
                    None => problems.push(format!("{} has no placed physical part", end.0)),
                    Some(i) if asm.occ_body[i].1 => reference = true,
                    _ if is_joint && frame.is_none() => {
                        problems.push(format!("{} has no resolved frame", qualified(&end.0, &end.1)))
                    }
                    _ => {}
                }
            }
            ends.push(Endpoint {
                name: end.clone(),
                pose: i.map(|i| asm.occurrences[i].2),
                frame: *frame,
                source_hash,
                body_slot: i.map(|i| asm.occ_body[i].0),
                source: if physical_pair {
                    instances.get(end.0.as_str()).map(|i| i.file.clone())
                } else {
                    None
                },
            });
        }
        let state = if skipped {
            State::Suppressed
        } else if !problems.is_empty() {
            State::Issue(problems.join(", "))
        } else if reference {
            State::Reference
        } else if is_joint {
            State::Resolved
        } else {
            State::Declaration
        };
        if audit
            .rows
            .insert(
                key.clone(),
                Row {
                    kind: link.kind.clone(),
                    ends,
                    state,
                    measurements: String::new(),
                },
            )
            .is_some()
        {
            audit.errors.push(format!("duplicate connection path {key}"));
        }
    }
    for (name, path) in studies {
        let key = format!("study {name}");
        let mut check = || -> Result<(Row, String, bool), String> {
            let text = fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
            let program = syntax::parse(&text).map_err(|e| format!("study syntax: {e:?}"))?;
            let fields = fields(&program)?;
            let file = string(fields.get("assembly").ok_or("missing assembly")?)?;
            let declared = path.parent().unwrap_or(Path::new(".")).join(file);
            if declared != source
                && !forge_dirs::fs::canonicalize(&declared)
                    .ok()
                    .zip(forge_dirs::fs::canonicalize(&source).ok())
                    .is_some_and(|(a, b)| a == b)
            {
                return Err(format!(
                    "study targets {}, expected {}",
                    declared.display(),
                    source.display()
                ));
            }
            let target = string(fields.get("occurrence").ok_or("missing occurrence")?)?;
            if let Some(old) = baseline
                && old.errors.is_empty()
                && audit.errors.is_empty()
                && old.study_sources.get(&key) == Some(&text)
                && let Some(previous) = old.rows.get(&key)
                && previous.state == State::Resolved
                && let (Some(&old_part), Some(&part)) = (old.part_of.get(&target), audit.part_of.get(&target))
                && *equivalent
                    .entry((old_part, part))
                    .or_insert_with(|| old.parts[&old_part].same(&audit.parts[&part]))
                && let Some(required) = assembly::required_joints(&fields)
                && required.iter().all(|k| {
                    audit
                        .rows
                        .get(k)
                        .is_some_and(|row| row.state == State::Resolved && Some(row) == old.rows.get(k))
                })
            {
                return Ok((previous.clone(), text, true));
            }
            let inspection = assembly::inspect_loaded(fields, &mut index)?;
            Ok((
                Row {
                    kind: "bore bindings".into(),
                    state: State::Resolved,
                    ends: vec![],
                    measurements: inspection.report(),
                },
                text,
                false,
            ))
        };
        match check() {
            Ok((row, text, reused)) => {
                audit.study_sources.insert(key.clone(), text);
                if reused {
                    audit.reused.insert(key.clone());
                }
                audit.rows.insert(key, row);
            }
            Err(e) => {
                audit.rows.insert(
                    key,
                    Row {
                        kind: "bore bindings".into(),
                        state: State::Issue(e),
                        ends: vec![],
                        measurements: String::new(),
                    },
                );
            }
        }
    }
    Ok(audit)
}

impl Audit {
    fn report(&self, list: bool) -> (String, bool) {
        let mut out = String::new();
        let mut reference = 0;
        let (mut resolved, mut suppressed, mut declarations, mut problems, mut studies) = (0, 0, 0, 0, 0);
        for (key, row) in &self.rows {
            let status = match &row.state {
                State::Resolved => {
                    if key.starts_with("study ") {
                        studies += 1
                    } else {
                        resolved += 1
                    };
                    "resolved"
                }
                State::Reference => {
                    reference += 1;
                    "reference-only"
                }
                State::Suppressed => {
                    suppressed += 1;
                    "suppressed"
                }
                State::Declaration => {
                    declarations += 1;
                    "declared"
                }
                State::Issue(e) => {
                    problems += 1;
                    writeln!(out, "issue {key}: {e}").unwrap();
                    continue;
                }
            };
            if list {
                write!(out, "{status} {key} ({})", row.kind).unwrap();
                for end in &row.ends {
                    write!(out, " {}", qualified(&end.name.0, &end.name.1)).unwrap();
                }
                writeln!(out).unwrap();
            }
        }
        for warning in &self.warnings {
            writeln!(out, "assembly warning: {warning}").unwrap();
        }
        for e in &self.errors {
            writeln!(out, "assembly error: {e}").unwrap();
        }
        let summary = format!(
            "{} placed occurrences; {resolved} resolved joints/constraints; {reference} reference-only; {suppressed} suppressed; {declarations} other declarations; {studies} passed geometry studies; {problems} issue rows; {} assembly errors\n",
            self.occurrences,
            self.errors.len()
        );
        (summary + &out, problems == 0 && self.errors.is_empty())
    }

    fn changes(&self, old: &Self) -> String {
        let mut out = String::new();
        let mut unchanged = 0;
        for key in self.rows.keys().chain(old.rows.keys()).collect::<BTreeSet<_>>() {
            let label = match (old.rows.get(key), self.rows.get(key)) {
                (Some(a), Some(b)) if a == b => {
                    unchanged += 1;
                    continue;
                }
                (Some(a), Some(b))
                    if matches!(a.state, State::Issue(_)) && matches!(b.state, State::Resolved) =>
                {
                    "repaired"
                }
                (Some(_), Some(_)) => "changed",
                (None, Some(_)) => "added",
                (Some(_), None) => "removed",
                _ => unreachable!(),
            };
            writeln!(out, "{label} {key}").unwrap();
        }
        writeln!(out, "{unchanged} unchanged rows").unwrap();
        out
    }
}

pub(super) fn run(path: &Path, list: bool, baseline: Option<&Path>) -> Result<String, String> {
    let old = baseline
        .map(|p| load(p, None))
        .transpose()
        .map_err(|e| format!("baseline: {e}"))?;
    let current = load(path, old.as_ref())?;
    let (mut report, ok) = current.report(list);
    if let Some(old) = old {
        report.push_str(&current.changes(&old));
        for key in current.rows.keys().filter(|k| k.starts_with("study ")) {
            let action = if current.reused.contains(key) {
                "reused"
            } else {
                "rechecked"
            };
            writeln!(report, "{action} {key}").unwrap();
        }
    }
    if ok { Ok(report) } else { Err(report) }
}
