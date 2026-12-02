//! Another system's model file (STEP, IGES, OpenCascade .brep, Parasolid .x_t/.x_b) brought in
//! as a part, or turned into STEP: read by `forge_step::import`, which knows each by what it
//! holds, as a part file's `import()` reads it.
use forge_agent::json::Json;
use std::path::{Path, PathBuf};

pub fn is_model_name(p: &Path) -> bool {
    p.file_name()
        .and_then(|x| x.to_str())
        .is_some_and(forge_import::model::is_model_name)
}

/// A file's solids, or why there are none: the shared importer's (forge_import::model).
fn read(src: &Path) -> Result<forge_step::Imported, String> {
    let name = src.display().to_string();
    let data = std::fs::read(src).map_err(|e| format!("{name}: {e}"))?;
    forge_import::model::read(&name, &data)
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
    forge_import::model::part_name(file)?;
    let made =
        forge_import::model::documents(file, &imp).map_err(|why| format!("{}: {why}", src.display()))?;
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let beside: PathBuf = dir.join(file);
    let same = match (std::fs::canonicalize(src), std::fs::canonicalize(&beside)) {
        (Ok(a), Ok(b)) => a == b,
        _ => false,
    };
    // a link there (even one leading nowhere) is never written through
    let there = |p: &Path| std::fs::symlink_metadata(p).is_ok();
    // the top: `<stem>.fg`, a part or an assembly
    let part = dir.join(&made.files[0].0);
    if let Some((f, _)) = made.files.iter().find(|(f, _)| there(&dir.join(f))) {
        return Err(format!(
            "{}: there already; not overwritten",
            dir.join(f).display()
        ));
    }
    if !same {
        if there(&beside) {
            return Err(format!("{}: there already; not overwritten", beside.display()));
        }
        std::fs::copy(src, &beside).map_err(|e| format!("{}: {e}", beside.display()))?;
    }
    for (f, text) in &made.files {
        let p = dir.join(f);
        std::fs::write(&p, text).map_err(|e| format!("{}: {e}", p.display()))?;
    }
    if let Some(d) = made.assembly {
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
                    made.files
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
