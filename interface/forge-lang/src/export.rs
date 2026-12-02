//! STEP for fabricators (`fg run --step OUT.step`), written as forgecad's `export F ap214` writes
//! it. A part: its folded body, without any flat pattern an `unfold` made, in OUT; each flat
//! pattern in a file of its own beside it (`OUT-<unfold>.step`). An assembly: its structure,
//! one product per part and per subassembly, each use placed where the solve put it.

use crate::Run;
use forge_topo::Body;

/// Why a run's part may not be exported: the rule every exporter keeps (research/kernel-audit/
/// export-integrity.md). A build that failed, or a body that is not a valid solid, writes no file
/// and reports no success.
#[derive(Clone, Debug)]
pub enum Refusal {
    /// A feature failed (or the document has an error): its error, with the fixes the build
    /// gives for it.
    BuildFailed {
        /// The failed feature's id, where the error names one.
        feature: Option<String>,
        error: crate::error::Error,
    },
    /// Every feature built, but the result fails forge-topo's check.
    Invalid {
        /// The problems the build's measure found, typed, on the faces and edges they name;
        /// empty where the part was not measured (then `count` problems from the check).
        problems: Vec<crate::validity::Invalid>,
        count: usize,
    },
}

impl Refusal {
    /// The refusal's kind: `BuildFailed` or `InvalidSolid`.
    pub fn kind(&self) -> &'static str {
        match self {
            Refusal::BuildFailed { .. } => "BuildFailed",
            Refusal::Invalid { .. } => "InvalidSolid",
        }
    }

    pub fn text(&self) -> String {
        match self {
            Refusal::BuildFailed { feature, error } => format!(
                "refused: the part didn't build{}: {}: {}",
                feature
                    .as_ref()
                    .map_or(String::new(), |f| format!(" ({f} failed)")),
                error.kind(),
                error.text()
            ),
            Refusal::Invalid { problems, count } => {
                let first = problems.first().map_or(String::new(), |p| {
                    let at = if p.at.is_empty() {
                        String::new()
                    } else {
                        format!(" (at {})", p.at.join("; "))
                    };
                    format!(": first {} on {}: {}{at}", p.kind, p.body, p.reason)
                });
                format!(
                    "refused: the part isn't a valid solid ({count} problem{}){first}",
                    if *count == 1 { "" } else { "s" }
                )
            }
        }
    }

    /// The fixes the build gives for it, as ops `edit` takes back.
    pub fn fixes(&self) -> Vec<crate::error::Op> {
        match self {
            Refusal::BuildFailed { error, .. } => error.fixes(),
            Refusal::Invalid { .. } => vec![],
        }
    }

    /// Typed: `{"kind":"ExportRefused","reason":KIND,"text",..,"feature"?,"cause"?,
    /// "problems"?,"fixes"}`; `src` the document's text, for the cause's span.
    pub fn json(&self, src: &str) -> forge_agent::json::Json {
        use forge_agent::json::Json;
        let mut f: Vec<(&str, Json)> = vec![
            ("kind", "ExportRefused".into()),
            ("reason", self.kind().into()),
            ("text", self.text().into()),
        ];
        match self {
            Refusal::BuildFailed { feature, error } => {
                if let Some(id) = feature {
                    f.push(("feature", id.as_str().into()));
                }
                f.push(("cause", error.json(src)));
            }
            Refusal::Invalid { problems, count } => {
                f.push(("count", (*count).into()));
                f.push((
                    "problems",
                    Json::Arr(
                        problems
                            .iter()
                            .map(|p| {
                                Json::obj(vec![
                                    ("kind", p.kind.into()),
                                    ("body", p.body.as_str().into()),
                                    ("reason", p.reason.as_str().into()),
                                    ("at", Json::Arr(p.at.iter().map(|a| a.as_str().into()).collect())),
                                ])
                            })
                            .collect(),
                    ),
                ));
            }
        }
        f.push((
            "fixes",
            Json::Arr(self.fixes().iter().map(|o| o.json()).collect()),
        ));
        Json::obj(f)
    }
}

/// Whether `run`'s part may be exported: `None`, or why not. The first error refuses (naming the
/// feature that failed, where it names one); then a body that fails forge-topo's check.
pub fn refusal(run: &Run) -> Option<Refusal> {
    if let Some(error) = run.errors.first() {
        let feature = run
            .feats
            .iter()
            .find(|f| f.status == crate::eval::Status::Failed)
            .map(|f| f.id.clone())
            .or_else(|| match error {
                crate::error::Error::Build { id, .. } => Some(id.clone()),
                _ => None,
            });
        return Some(Refusal::BuildFailed {
            feature,
            error: error.clone(),
        });
    }
    match (&run.measure, &run.body) {
        (Some(m), _) if m.problems > 0 => Some(Refusal::Invalid {
            problems: m.invalid.clone(),
            count: m.problems,
        }),
        (None, Some(b)) => {
            let count = forge_topo::check(b).len();
            (count > 0).then_some(Refusal::Invalid {
                problems: vec![],
                count,
            })
        }
        _ => None,
    }
}

/// `refusal` as an error's words, for an exporter that answers with text.
pub fn gate(run: &Run) -> Result<(), String> {
    refusal(run).map_or(Ok(()), |r| Err(r.text()))
}

/// One STEP file: what goes after OUT's stem (empty for OUT itself), and its text.
pub struct StepFile {
    pub suffix: String,
    pub text: String,
    pub solids: usize,
}

/// The part as it is made, less its flat patterns: what an assembly places of it too.
pub fn folded(run: &Run) -> Option<Body> {
    if run.sheets.iter().all(|s| s.unfolds.is_empty()) {
        return run.body.clone();
    }
    // a part that unfolds a sheet holds sheets only: the folded bodies are the part
    let mut out: Option<Body> = None;
    for b in run.sheets.iter().filter_map(|s| s.folded.as_ref()) {
        let b = forge_model::finish(b.clone());
        match &mut out {
            None => out = Some(b),
            Some(all) => all.append(&b),
        }
    }
    out
}

/// The part's colour for its STEP: its material's (the iProperty, else its sheet's), as
/// ForgeCAD's material library colours it; none when it names none the library has.
pub fn colour(run: &Run) -> Option<[f64; 3]> {
    let name = run
        .props
        .material
        .clone()
        .or_else(|| run.sheets.iter().find_map(|s| s.material.clone()))?;
    let m = forge_material::find(&name)?;
    Some(m.colour.map(|c| f64::from(c) / 255.0))
}

fn part(
    body: &Body,
    name: &str,
    schema: forge_step::Schema,
    colour: Option<[f64; 3]>,
) -> Result<forge_step::Export, String> {
    let opt = forge_step::Options {
        schema,
        colour,
        name: name.into(),
        ..forge_step::Options::default()
    };
    forge_step::export(body, &opt).map_err(|e| e.to_string())
}

/// The STEP files of a run, `name` the product's name (the file's stem).
pub fn step(run: &Run, name: &str) -> Result<Vec<StepFile>, String> {
    step_as(run, name, forge_step::Schema::Ap214)
}

/// `step` in a schema of the caller's choosing (AP214 or AP242). An assembly's structure is
/// written as its solve wrote it.
pub fn step_as(run: &Run, name: &str, schema: forge_step::Schema) -> Result<Vec<StepFile>, String> {
    gate(run)?;
    if let Some(a) = &run.asm {
        return match &a.step {
            Some(Ok(text)) => Ok(vec![StepFile {
                suffix: String::new(),
                text: text.clone(),
                solids: a.occurrences.len(),
            }]),
            Some(Err(e)) => Err(e.clone()),
            None => Err("the assembly was not solved, so it has no STEP".into()),
        };
    }
    let body = folded(run).ok_or_else(|| match run.errors.first() {
        Some(e) => format!("the part did not build: {}: {}", e.kind(), e.text()),
        None => "the part has no solid".to_string(),
    })?;
    let tint = colour(run);
    let e = part(&body, name, schema, tint)?;
    let mut out = vec![StepFile {
        suffix: String::new(),
        text: e.text,
        solids: e.solids,
    }];
    for s in &run.sheets {
        for (id, flat) in &s.unfolds {
            let Some(flat) = flat else { continue };
            let e = part(
                &forge_model::finish(flat.clone()),
                &format!("{name}-{id}"),
                schema,
                tint,
            )?;
            out.push(StepFile {
                suffix: format!("-{id}"),
                text: e.text,
                solids: e.solids,
            });
        }
    }
    Ok(out)
}
