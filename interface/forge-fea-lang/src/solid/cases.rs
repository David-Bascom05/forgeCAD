//! Resolve one named load case into the same bindings and load fields as a standalone study.
use super::{Fields, Study, fields, read_one, string, syntax};
use std::collections::BTreeSet;

pub(super) fn read(mut shared: Fields<'_>) -> Result<Study, String> {
    let declared = shared.remove("solid_cases");
    let active = shared.remove("active_case");
    let Some(declared) = declared else {
        if active.is_some() {
            return Err("active_case requires solid_cases".into());
        }
        return read_one(shared);
    };
    let active = string(active.ok_or("solid_cases requires an explicit active_case")?)?;
    if ["loaded", "pressure_mpa", "force_n"]
        .iter()
        .any(|key| shared.contains_key(key))
    {
        return Err("declare loaded and force_n or pressure_mpa inside each solid case".into());
    }
    let syntax::ExprKind::Map(rows) = declared else {
        return Err("solid_cases requires a nonempty map".into());
    };
    if rows.is_empty() {
        return Err("solid_cases requires a nonempty map".into());
    }
    let mut seen = BTreeSet::new();
    let mut names = Vec::new();
    let mut selected = None;
    for (name, entry) in rows {
        if name.is_empty() || name.len() > 70 || !name.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_')
        {
            return Err(format!("invalid solid case name {name}"));
        }
        if !seen.insert(name) {
            return Err(format!("duplicate solid case {name}"));
        }
        names.push(name.clone());
        let syntax::ExprKind::Map(items) = &entry.kind else {
            return Err(format!("solid case {name} requires a map"));
        };
        let mut row = shared.clone();
        let mut keys = BTreeSet::new();
        for (key, value) in items {
            if !keys.insert(key.as_str()) {
                return Err(format!("duplicate field {key} in solid case {name}"));
            }
            if !matches!(
                key.as_str(),
                "loaded" | "fixed" | "fixed_z" | "coupled_z" | "pressure_mpa" | "force_n"
            ) {
                return Err(format!("unknown solid case {name} field {key}"));
            }
            row.insert(key.as_str(), &value.kind);
        }
        if keys.contains("force_n") == keys.contains("pressure_mpa") {
            return Err(format!(
                "solid case {name} requires exactly one of force_n and pressure_mpa"
            ));
        }
        let study = read_one(row).map_err(|e| format!("solid case {name}: {e}"))?;
        if *name == active {
            selected = Some(study);
        }
    }
    let mut study = selected.ok_or_else(|| format!("unknown active solid case {active}"))?;
    study.case_names = names;
    study.active_case = Some(active);
    Ok(study)
}

/// Change only the quoted name. CAD selection, mesh acceptance and edit guards are re-evaluated by prepare.
pub fn set_active_case(source: &str, name: &str) -> Result<String, String> {
    let program = syntax::parse(source).map_err(|e| format!("study syntax: {e:?}"))?;
    let study = read(fields(&program)?)?;
    if !study.case_names.iter().any(|n| n == name) {
        return Err(format!("unknown solid case {name}"));
    }
    if study.active_case.as_deref() == Some(name) {
        return Ok(source.into());
    }
    let expr = program
        .iter()
        .find_map(|st| match &st.kind {
            syntax::StmtKind::Assign { name, value } if name == "active_case" => Some(value),
            _ => None,
        })
        .ok_or("missing active_case")?;
    let start = expr.span.lo as usize;
    let tokens = syntax::lex(&source[start..expr.span.hi as usize])
        .map_err(|e| format!("active_case syntax: {e:?}"))?;
    let literal = tokens
        .iter()
        .find(|t| matches!(t.kind, syntax::TokKind::Str(_)))
        .ok_or("expected a quoted active_case")?;
    let mut result = source.to_owned();
    result.replace_range(
        start + literal.span.lo as usize..start + literal.span.hi as usize,
        &format!("\"{name}\""),
    );
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    const SOURCE: &str = include_str!("../../../../examples/structural/bracket_cases.fg");
    #[test]
    fn case_switch_changes_only_the_token_and_honors_support_override() {
        let src = SOURCE
            .replace("active_case = \"pull\"", "active_case = ((\"pull\"))  # keep")
            .replace(
                "bearing: {loaded:",
                "bearing: {fixed: \"alternate.face\", loaded:",
            )
            .replace('\n', "\r\n");
        let revised = set_active_case(&src, "bearing").unwrap();
        assert_eq!(revised, src.replace("((\"pull\"))", "((\"bearing\"))"));
        let study = super::super::parse(&revised).unwrap();
        assert_eq!(study.case_names, ["pull", "bearing"]);
        assert_eq!(study.fixed, "alternate.face");
        assert_eq!(study.pressure, Some(10.));
        assert_eq!(set_active_case(&revised, "pull").unwrap(), src);
    }
    #[test]
    fn conflicting_or_incomplete_cases_are_rejected_even_when_inactive() {
        for (text, error) in [
            (format!("{SOURCE}\nforce_n = (1,0,0)"), "inside each solid case"),
            (
                SOURCE.replace("pressure_mpa: 10", "pressure_mpa: 10, force_n: (1,0,0)"),
                "exactly one",
            ),
            (SOURCE.replace(", pressure_mpa: 10", ""), "exactly one"),
            (
                SOURCE.replace("pressure_mpa: 10", "pressure_mpa: 10, pressure_mpa: 11"),
                "duplicate",
            ),
            (SOURCE.replace("bearing: {", "pull: {"), "duplicate"),
            (SOURCE.replace("pressure_mpa: 10", "pressure_mpa: 0"), "positive"),
            (
                SOURCE.replace("pressure_mpa: 10", "pressure_mpa: 10, size_mm: 3"),
                "unknown",
            ),
            (
                SOURCE.replace("active_case = \"pull\"", ""),
                "explicit active_case",
            ),
            (
                SOURCE.replace("active_case = \"pull\"", "active_case = \"none\""),
                "unknown active",
            ),
            (format!("{SOURCE}\nmax_relative_volume_error = 0.001001"), "0.001"),
        ] {
            assert!(super::super::parse(&text).unwrap_err().contains(error), "{text}");
        }
    }
}
