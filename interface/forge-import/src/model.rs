//! Another system's model file (STEP, IGES, OpenCascade .brep, Parasolid .x_t/.x_b) brought in as
//! a part: read by `forge_step::import`, which knows each by what it holds, as a part file's
//! `import()` reads it. The part is `<stem>.fg` beside the file, holding `body = import("<file>")`;
//! a STEP file whose products use others is an assembly instead (`crate::step_asm`): `<stem>.fg`
//! the top, a file per product beside it. The CLI's `import`, Home's Import
//! (research/hosted/HOME.md §3.5) and File > Import all make them here.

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

/// What a model file is made into beside it: the documents, and an assembly's counts.
pub struct Made {
    /// The documents to write, by file name, the top (`<stem>.fg`) first.
    pub files: Vec<(String, String)>,
    /// A STEP assembly's: None for a part.
    pub assembly: Option<Assembly>,
}

/// A STEP assembly's counts, as `forgecad import` reports them.
pub struct Assembly {
    /// Uses written (occurrences of part files, at every level).
    pub uses: usize,
    /// Distinct part files written.
    pub parts: usize,
    /// Products (with their uses) left out, and why.
    pub refused: Vec<String>,
}

/// The documents model file `file` (read as `imp`) is made into: one part reading it, or, where
/// its products use others, the assembly as it is. Err (the reason, without the file's name)
/// where the assembly can't be written as one without placing something wrongly.
pub fn documents(file: &str, imp: &forge_step::Imported) -> Result<Made, String> {
    use crate::step_asm::{self, NotAssembly};
    let part = part_name(file)?;
    let stem = part.trim_end_matches(".fg");
    match step_asm::documents(imp, file, stem) {
        Ok(d) => Ok(Made {
            files: d.files,
            assembly: Some(Assembly {
                uses: d.uses,
                parts: d.parts,
                refused: d.refused,
            }),
        }),
        Err(NotAssembly::NoUses) => Ok(Made {
            files: vec![(part, part_text(file, imp))],
            assembly: None,
        }),
        Err(NotAssembly::Incomplete) if imp.stats.assembly == 0 => Ok(Made {
            files: vec![(part, part_text(file, imp))],
            assembly: None,
        }),
        Err(NotAssembly::Incomplete) => Err(
            "its assembly's placements could not all be read (a use skipped, or the walk's bound reached): not imported, rather than placed wrongly"
                .into(),
        ),
        Err(NotAssembly::Cycle(p)) => Err(format!("product {p:?} uses itself: not an assembly")),
    }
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
