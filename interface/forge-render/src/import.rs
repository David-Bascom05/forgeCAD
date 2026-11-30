//! File > Import: another system's file made into part files of the project. A FreeCAD `.FCStd`
//! goes through `forge_import::fcstd::import`, the translation `forgecad import` runs, and its
//! part files are written as the CLI writes them (`Imported::writes`, byte for byte). A model file
//! (STEP, IGES, .brep, Parasolid) becomes what `forgecad import` makes of one: the model kept in
//! the folder and `<stem>.fg` beside it reading it (`body = import("<file>")`). Nothing here runs
//! the other system: a file is data.

use forge_agent::json::Json;
use forge_import::fcstd::{self, BodyInfo};
use std::path::{Path, PathBuf};

/// The extensions of a model file, as `forgecad import` and a part's `import()` take them.
pub const MODEL_EXTS: &[&str] = &[
    "step", "stp", "brep", "igs", "iges", "x_t", "x_b", "xmt_txt", "xmt_bin",
];

/// The largest file Import reads.
pub const MAX_BYTES: u64 = 512 << 20;

/// What kind of file Import was given.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// A FreeCAD document: its bodies' feature histories, translated.
    FreeCad,
    /// A B-rep model (STEP and the rest): read as solids by a part.
    Model,
}

fn ext(name: &str) -> String {
    Path::new(name)
        .extension()
        .and_then(|x| x.to_str())
        .unwrap_or("")
        .to_ascii_lowercase()
}

/// The kind of file `name` is, by its extension; None: not one Import reads.
pub fn kind_of(name: &str) -> Option<Kind> {
    let e = ext(name);
    if e == "fcstd" {
        Some(Kind::FreeCad)
    } else if MODEL_EXTS.contains(&e.as_str()) {
        Some(Kind::Model)
    } else {
        None
    }
}

/// A file's name, without its folder.
pub fn base_name(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}

/// One import asked for: the file, where its part files go, and (FreeCAD) which bodies.
#[derive(Clone, Debug)]
pub struct Job {
    /// The file's name (`Bracket.FCStd`): the part files' first word.
    pub file: String,
    pub data: std::sync::Arc<Vec<u8>>,
    pub dir: PathBuf,
    /// The bodies by name (`BodyInfo::name`); None: every body.
    pub only: Option<Vec<String>>,
}

/// How one body (or model) came in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Translated,
    /// Translated up to a feature: its part file builds as far as that.
    Stopped,
    /// No part file.
    Refused,
}

/// One body of the report, in words.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    /// What its user calls it: `Bracket`, with FreeCAD's own name where that differs.
    pub title: String,
    pub outcome: Outcome,
    /// `12 of 12 features translated · 2 linked params`.
    pub detail: String,
    /// The part file written, if one was.
    pub part: Option<String>,
    /// Why it stopped or was refused, in words, the FreeCAD feature first: `Not translated: Vent
    /// (Pocket001) runs Up to face, which isn't translated yet: ..`.
    pub problem: Option<String>,
    /// The file's raw value behind the problem (`Type = 3`), for a hover.
    pub raw: Option<String>,
    /// What to do where no part file was written: `its 1 translated feature isn't saved; import
    /// again after changing Vent`.
    pub remedy: Option<String>,
    /// What was kept as a number though the file relates it, and the like.
    pub notes: Vec<String>,
}

/// What an import did.
#[derive(Clone, Debug, PartialEq)]
pub struct Report {
    pub file: String,
    pub dir: String,
    pub rows: Vec<Row>,
    /// `Imported 2 of 3 bodies · 14 of 17 features translated · 3 linked params`.
    pub summary: String,
    /// The part files written, in the file's order: what opens after.
    pub parts: Vec<String>,
    /// Every file written (the part files, and a model kept beside its part).
    pub written: Vec<String>,
    /// Each row as `forgecad import --json` prints it (the agent's tool answers with these).
    pub json: Vec<Json>,
}

fn plural(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// The part file names each body of the file gets, as `fcstd::import` names them.
pub fn part_names(file: &str, bodies: &[BodyInfo]) -> Vec<String> {
    let bs: Vec<forge_import::Body> = bodies
        .iter()
        .map(|b| forge_import::Body {
            name: b.name.clone(),
            ..Default::default()
        })
        .collect();
    fcstd::part_files(&fcstd::stem(file), &bs)
}

/// A FreeCAD body's report row.
pub fn row(b: &forge_import::Body, part: Option<String>) -> Row {
    let title = if b.label != b.name && !b.label.is_empty() {
        format!("{} ({})", b.label, b.name)
    } else {
        b.name.clone()
    };
    let outcome = match b.status() {
        "translated" => Outcome::Translated,
        "stopped" => Outcome::Stopped,
        _ => Outcome::Refused,
    };
    // a body translated whole made every feature, whatever count the reader kept
    let done = if outcome == Outcome::Translated {
        b.done.max(b.features.len())
    } else {
        b.done
    };
    let mut detail = format!(
        "{done} of {} translated",
        plural(b.features.len(), "feature", "features")
    );
    if !b.links.is_empty() {
        detail += &format!(" · {}", plural(b.links.len(), "linked param", "linked params"));
    }
    // the importer's words, the feature at fault first (`Body::problem`)
    let (problem, raw) = match b.problem() {
        Some((text, raw)) => (
            Some(match outcome {
                Outcome::Stopped => format!("Stopped: {text}"),
                _ => format!("Not translated: {text}"),
            }),
            raw,
        ),
        None => (None, None),
    };
    // no part file: what was translated is lost until the feature at fault is changed
    let remedy = (outcome == Outcome::Refused && b.fg.is_none()).then(|| {
        // `Vent (Pocket001)`: its Label
        let what =
            b.at.as_deref()
                .map(|a| a.split(" (").next().unwrap_or(a).trim_matches('"'));
        let again = match what {
            Some(w) => format!("import again after changing {w}"),
            None => "import again after changing it in FreeCAD".to_string(),
        };
        match b.done {
            0 => format!("Nothing of it is saved; {again}"),
            1 => format!("Its 1 translated feature isn't saved; {again}"),
            n => format!("Its {n} translated features aren't saved; {again}"),
        }
    });
    let mut notes = b.warnings.clone();
    if b.approx {
        notes.push("Splines read as fine polylines".into());
    }
    Row {
        title,
        outcome,
        detail,
        part,
        problem,
        raw,
        remedy,
        notes,
    }
}

/// The import done: the part files written into `job.dir`, and what was made of each body.
pub fn run(job: &Job) -> Result<Report, String> {
    match kind_of(&job.file) {
        Some(Kind::FreeCad) => run_fcstd(job),
        Some(Kind::Model) => run_model(job),
        None => Err(format!("{}: not a file Import reads", job.file)),
    }
}

fn shown(p: &Path) -> String {
    p.display().to_string()
}

fn run_fcstd(job: &Job) -> Result<Report, String> {
    let imp =
        fcstd::import(&job.file, &job.data, job.only.as_deref()).map_err(|e| format!("{}: {e}", job.file))?;
    forge_dirs::fs::create_dir_all(&job.dir).map_err(|e| format!("{}: {e}", shown(&job.dir)))?;
    let mut written = Vec::new();
    // exactly what `forgecad import` writes: each name's bytes, in the folder and nowhere else
    for (name, fg) in imp.writes() {
        let out = job.dir.join(name);
        if out.parent() != Some(job.dir.as_path()) {
            return Err(format!("{}: not in {}", shown(&out), shown(&job.dir)));
        }
        forge_dirs::fs::write(&out, fg).map_err(|e| format!("{}: {e}", shown(&out)))?;
        written.push(shown(&out));
    }
    let rows: Vec<Row> = imp
        .bodies
        .iter()
        .zip(&imp.files)
        .map(|(b, f)| row(b, b.fg.as_ref().map(|_| shown(&job.dir.join(f)))))
        .collect();
    let made = rows.iter().filter(|r| r.part.is_some()).count();
    let done: usize = imp
        .bodies
        .iter()
        .map(|b| {
            if b.fail.is_none() {
                b.done.max(b.features.len())
            } else {
                b.done
            }
        })
        .sum();
    let all: usize = imp.bodies.iter().map(|b| b.features.len()).sum();
    let links: usize = imp.bodies.iter().map(|b| b.links.len()).sum();
    let mut summary = format!(
        "Imported {made} of {} · {done} of {} translated",
        plural(rows.len(), "body", "bodies"),
        plural(all, "feature", "features")
    );
    if links > 0 {
        summary += &format!(" · {}", plural(links, "linked param", "linked params"));
    }
    Ok(Report {
        file: job.file.clone(),
        dir: shown(&job.dir),
        rows,
        summary,
        parts: written.clone(),
        written,
        json: (0..imp.bodies.len()).map(|i| imp.json(i)).collect(),
    })
}

/// A model file as `forgecad import` makes one a part: the file kept in the folder (unless the
/// same bytes are there already) and `<stem>.fg` beside it, its text as the CLI writes it.
/// Nothing is overwritten.
fn run_model(job: &Job) -> Result<Report, String> {
    let file = base_name(&job.file);
    let imp =
        forge_step::import(&job.data, &forge_step::Limits::default()).map_err(|e| format!("{file}: {e}"))?;
    if imp.solids.is_empty() {
        let why: Vec<String> = imp
            .refusals
            .iter()
            .take(3)
            .map(|r| format!("{} #{}: {}", r.kind, r.entity, r.why))
            .collect();
        return Err(format!("{file}: no solid it reads ({})", why.join("; ")));
    }
    if file.contains('"') || file.contains('\\') {
        return Err(format!("{file}: a name a part file can quote is needed"));
    }
    let stem: String = file
        .split('.')
        .next()
        .unwrap_or("part")
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    let stem = if stem.is_empty() { "part".to_string() } else { stem };
    forge_dirs::fs::create_dir_all(&job.dir).map_err(|e| format!("{}: {e}", shown(&job.dir)))?;
    let beside = job.dir.join(file);
    let part = job.dir.join(format!("{stem}.fg"));
    let there = |p: &Path| forge_dirs::fs::symlink_metadata(p).is_ok();
    if there(&part) {
        return Err(format!("{}: there already; not overwritten", shown(&part)));
    }
    let mut written = Vec::new();
    if there(&beside) {
        // the same model there already (imported from where it is): kept, not copied
        if forge_dirs::fs::read(&beside).ok().as_deref() != Some(&job.data[..]) {
            return Err(format!("{}: there already; not overwritten", shown(&beside)));
        }
    } else {
        forge_dirs::fs::write(&beside, &job.data[..]).map_err(|e| format!("{}: {e}", shown(&beside)))?;
        written.push(shown(&beside));
    }
    let text = format!(
        "# {file}: {} solid(s){}\nbody = import(\"{file}\")\n",
        imp.solids.len(),
        if imp.system.is_empty() {
            String::new()
        } else {
            format!(" from {}", imp.system)
        }
    );
    forge_dirs::fs::write(&part, text).map_err(|e| format!("{}: {e}", shown(&part)))?;
    written.push(shown(&part));
    let mut detail = plural(imp.solids.len(), "solid", "solids");
    if !imp.system.is_empty() {
        detail += &format!(" from {}", imp.system);
    }
    let notes: Vec<String> = imp
        .refusals
        .iter()
        .take(5)
        .map(|r| format!("Left out {} #{}: {}", r.kind, r.entity, r.why))
        .collect();
    let json = Json::obj(vec![
        ("ok", true.into()),
        ("part", shown(&part).into()),
        ("model", shown(&beside).into()),
        ("solids", (imp.solids.len() as f64).into()),
        (
            "refused",
            Json::Arr(
                imp.refusals
                    .iter()
                    .map(|r| {
                        Json::obj(vec![
                            ("entity", (r.entity as f64).into()),
                            ("kind", r.kind.as_str().into()),
                            ("why", r.why.as_str().into()),
                        ])
                    })
                    .collect(),
            ),
        ),
        ("system", imp.system.as_str().into()),
        ("schema", imp.schema.as_str().into()),
    ]);
    let row = Row {
        title: file.to_string(),
        outcome: Outcome::Translated,
        detail,
        part: Some(shown(&part)),
        problem: None,
        raw: None,
        remedy: None,
        notes,
    };
    Ok(Report {
        file: file.to_string(),
        dir: shown(&job.dir),
        summary: format!(
            "Imported {} as a part that reads it{}",
            file,
            if imp.refusals.is_empty() {
                String::new()
            } else {
                format!(" · {} left out", plural(imp.refusals.len(), "entity", "entities"))
            }
        ),
        rows: vec![row],
        parts: vec![shown(&part)],
        written,
        json: vec![json],
    })
}
