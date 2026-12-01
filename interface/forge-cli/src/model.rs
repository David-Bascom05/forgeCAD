//! Another system's model file (STEP, IGES, OpenCascade .brep, Parasolid .x_t/.x_b) brought in
//! as a part, or turned into STEP: read by `forge_step::import`, which knows each by what it
//! holds, as a part file's `import()` reads it.
use forge_agent::json::Json;
use std::path::{Path, PathBuf};

/// The extensions a model file goes by: the same as `import()` finds beside a part.
pub const MODEL_EXTS: &[&str] = &[
    "step", "stp", "brep", "igs", "iges", "x_t", "x_b", "xmt_txt", "xmt_bin",
];

pub fn is_model_name(p: &Path) -> bool {
    p.extension()
        .and_then(|x| x.to_str())
        .is_some_and(|x| MODEL_EXTS.contains(&x.to_ascii_lowercase().as_str()))
}

/// A file's solids, or why there are none: the reader's refusals as they are.
fn read(src: &Path) -> Result<forge_step::Imported, String> {
    let name = src.display();
    let data = std::fs::read(src).map_err(|e| format!("{name}: {e}"))?;
    let imp =
        forge_step::import(&data, &forge_step::Limits::default()).map_err(|e| format!("{name}: {e}"))?;
    if imp.solids.is_empty() {
        let why: Vec<String> = imp
            .refusals
            .iter()
            .take(3)
            .map(|r| format!("{} #{}: {}", r.kind, r.entity, r.why))
            .collect();
        return Err(format!("{name}: no solid it reads ({})", why.join("; ")));
    }
    Ok(imp)
}

fn report(imp: &forge_step::Imported) -> Vec<(&'static str, Json)> {
    let refusals: Vec<Json> = imp
        .refusals
        .iter()
        .map(|r| {
            Json::obj(vec![
                ("entity", (r.entity as f64).into()),
                ("kind", r.kind.as_str().into()),
                ("why", r.why.as_str().into()),
            ])
        })
        .collect();
    // each solid's name and colour as the file gives them (#rrggbb), for what the import keeps
    let each: Vec<Json> = imp
        .solids
        .iter()
        .map(|s| {
            let colour = s.colour.map_or(Json::Null, |c| {
                let b = |x: f64| (x * 255.0).round().clamp(0.0, 255.0) as u8;
                format!("#{:02x}{:02x}{:02x}", b(c[0]), b(c[1]), b(c[2])).into()
            });
            Json::obj(vec![("name", s.name.as_str().into()), ("colour", colour)])
        })
        .collect();
    vec![
        ("solids", (imp.solids.len() as f64).into()),
        ("bodies", Json::Arr(each)),
        ("refused", Json::Arr(refusals)),
        ("system", imp.system.as_str().into()),
        ("schema", imp.schema.as_str().into()),
    ]
}

/// `src` as a part in `dir`: the file copied there (if not there already) and `<stem>.fg`
/// beside it holding `body = import("<file>")`. Nothing is overwritten.
pub fn import(src: &Path, dir: &Path) -> Result<(Json, String), String> {
    let imp = read(src)?;
    let file = src
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or("a file name is needed")?;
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
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let beside: PathBuf = dir.join(file);
    let same = match (std::fs::canonicalize(src), std::fs::canonicalize(&beside)) {
        (Ok(a), Ok(b)) => a == b,
        _ => false,
    };
    // a link there (even one leading nowhere) is never written through
    let there = |p: &Path| std::fs::symlink_metadata(p).is_ok();
    let part = dir.join(format!("{stem}.fg"));
    // an assembly: a part file per product, an assembly file per product using others
    let docs = match forge_import::step_asm::documents(&imp, file, &stem) {
        Ok(d) => Some(d),
        Err(forge_import::step_asm::NotAssembly::NoUses) => None,
        Err(forge_import::step_asm::NotAssembly::Incomplete) if imp.stats.assembly == 0 => None,
        Err(forge_import::step_asm::NotAssembly::Incomplete) => {
            return Err(format!(
                "{}: its assembly's placements could not all be read (a use skipped, or the walk's bound reached): not imported, rather than placed wrongly",
                src.display()
            ));
        }
        Err(forge_import::step_asm::NotAssembly::Cycle(p)) => {
            return Err(format!(
                "{}: product {p:?} uses itself: not an assembly",
                src.display()
            ));
        }
    };
    if let Some(d) = &docs {
        if let Some((f, _)) = d.files.iter().find(|(f, _)| there(&dir.join(f))) {
            return Err(format!(
                "{}: there already; not overwritten",
                dir.join(f).display()
            ));
        }
    } else if there(&part) {
        return Err(format!("{}: there already; not overwritten", part.display()));
    }
    if !same {
        if there(&beside) {
            return Err(format!("{}: there already; not overwritten", beside.display()));
        }
        std::fs::copy(src, &beside).map_err(|e| format!("{}: {e}", beside.display()))?;
    }
    if let Some(d) = docs {
        for (f, text) in &d.files {
            let p = dir.join(f);
            std::fs::write(&p, text).map_err(|e| format!("{}: {e}", p.display()))?;
        }
        let mut out = vec![
            ("ok", true.into()),
            ("part", part.display().to_string().into()),
            ("model", beside.display().to_string().into()),
            ("assembly", true.into()),
            ("occurrences", (d.uses as f64).into()),
            ("parts", (d.parts as f64).into()),
            (
                "files",
                Json::Arr(
                    d.files
                        .iter()
                        .map(|(f, _)| dir.join(f).display().to_string().into())
                        .collect(),
                ),
            ),
            (
                "refused_products",
                Json::Arr(d.refused.iter().map(|r| r.as_str().into()).collect()),
            ),
        ];
        out.extend(report(&imp));
        let line = format!(
            "{}: an assembly of {} occurrence(s) of {} part(s), {} refused -> {}{}",
            src.display(),
            d.uses,
            d.parts,
            imp.refusals.len(),
            part.display(),
            d.refused
                .iter()
                .map(|r| format!("\n  refused: {r}"))
                .collect::<String>()
        );
        return Ok((Json::obj(out), line));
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
    std::fs::write(&part, text).map_err(|e| format!("{}: {e}", part.display()))?;
    let mut f = vec![
        ("ok", true.into()),
        ("part", part.display().to_string().into()),
        ("model", beside.display().to_string().into()),
    ];
    f.extend(report(&imp));
    let line = format!(
        "{}: {} solid(s), {} refused -> {}",
        src.display(),
        imp.solids.len(),
        imp.refusals.len(),
        part.display()
    );
    Ok((Json::obj(f), line))
}

/// `src` written as a STEP file at `out`, its solids together (AP214, or AP242 with `ap242`).
pub fn convert(src: &Path, out: &Path, ap242: bool) -> Result<(Json, String), String> {
    let imp = read(src)?;
    // an assembly's uses placed where it puts them, as a part's `import()` takes the file
    let body = forge_lang::media::whole(&imp).map_err(|e| match e {
        forge_lang::feat_error::FileProblem::Unreadable(why) => format!("{}: {why}", src.display()),
        other => format!("{}: {other:?}", src.display()),
    })?;
    let mut opt = forge_step::Options {
        name: src
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("part")
            .to_string(),
        ..forge_step::Options::default()
    };
    if ap242 {
        opt.schema = forge_step::Schema::Ap242;
    }
    let e = forge_step::export(&body, &opt).map_err(|e| format!("{}: {e}", src.display()))?;
    std::fs::write(out, &e.text).map_err(|e| format!("{}: {e}", out.display()))?;
    let mut f = vec![("ok", true.into()), ("wrote", out.display().to_string().into())];
    f.extend(report(&imp));
    let line = format!(
        "wrote {} ({} solid(s), {} refused)",
        out.display(),
        imp.solids.len(),
        imp.refusals.len()
    );
    Ok((Json::obj(f), line))
}
