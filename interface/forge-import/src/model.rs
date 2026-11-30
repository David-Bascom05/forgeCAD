//! Another system's model file (STEP, IGES, OpenCascade .brep, Parasolid .x_t/.x_b) brought in as
//! a part: read by `forge_step::import`, which knows each by what it holds, as a part file's
//! `import()` reads it. The part is `<stem>.fg` beside the file, holding `body = import("<file>")`.
//! The CLI's `import` and the app's Import (research/hosted/HOME.md §3.5) both make it here.

/// The extensions a model file goes by: the same as `import()` finds beside a part.
pub const MODEL_EXTS: &[&str] = &[
    "step", "stp", "brep", "igs", "iges", "x_t", "x_b", "xmt_txt", "xmt_bin",
];

/// A file name with a model file's extension.
pub fn is_model_name(name: &str) -> bool {
    name.rsplit_once('.')
        .is_some_and(|(_, x)| MODEL_EXTS.contains(&x.to_ascii_lowercase().as_str()))
}

/// A file's solids, or why there are none: the reader's refusals as they are. `name` is what the
/// words call it.
pub fn read(name: &str, data: &[u8]) -> Result<forge_step::Imported, String> {
    let imp = forge_step::import(data, &forge_step::Limits::default()).map_err(|e| format!("{name}: {e}"))?;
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

/// The part file's name for model file `file`: its first stem, `[A-Za-z0-9_-]` only, `.fg`.
/// Err for a name a part cannot quote.
pub fn part_name(file: &str) -> Result<String, String> {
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
    Ok(format!("{stem}.fg"))
}

/// The part file's text: what it reads, and from what.
pub fn part_text(file: &str, imp: &forge_step::Imported) -> String {
    format!(
        "# {file}: {} solid(s){}\nbody = import(\"{file}\")\n",
        imp.solids.len(),
        if imp.system.is_empty() {
            String::new()
        } else {
            format!(" from {}", imp.system)
        }
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_kept_quotable() {
        assert!(is_model_name("Frame.STEP"));
        assert!(!is_model_name("frame.fg"));
        assert_eq!(part_name("frame rail.v2.step").unwrap(), "frame_rail.fg");
        assert!(part_name("a\"b.step").is_err());
    }
}
