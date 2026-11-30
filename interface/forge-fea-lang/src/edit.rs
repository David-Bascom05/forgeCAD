//! Edit the named hole's mesh size in a shell study.
use crate::{fields, scalar, string};
use forge_lang::syntax::{self, ExprKind, StmtKind, TokKind, Unit};
use std::collections::BTreeSet;

/// Preserve source trivia and the identifier used to rebind the hole on CAD revisions.
/// Geometry resolution and mesh acceptance run on the returned source before publication.
pub fn set_hole_size(source: &str, value: f64) -> Result<String, String> {
    let program = syntax::parse(source).map_err(|e| format!("study syntax: {e:?}"))?;
    let fields = fields(&program)?;
    string(fields.get("part").ok_or("missing shell study part")?)?;
    crate::shell::ShellSelection::read(&fields)?.bore_center(&fields)?;
    let name = string(
        fields
            .get("hole_feature")
            .ok_or("set hole_feature to a named cut before editing its mesh size")?,
    )?;
    let mut names = BTreeSet::new();
    let mut add_name = |name: &str| {
        if name.len() > 70 || !name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
            return Err(format!("invalid authored cut name {name}"));
        }
        if !names.insert(name.to_ascii_uppercase()) {
            return Err(format!("ambiguous authored cut name {name}"));
        }
        Ok(())
    };
    add_name(&name)?;
    if let Some(boundaries) = fields.get("boundary_features") {
        let ExprKind::List(entries) = boundaries else {
            return Err("boundary_features requires a list of authored cut names".into());
        };
        for entry in entries {
            add_name(&string(&entry.kind)?)?;
        }
    }
    let global = scalar(fields.get("size_mm").ok_or("missing size_mm")?)?;
    if !value.is_finite() || value <= 0. || value > global {
        return Err(format!(
            "hole_size_mm must be positive, finite and no greater than size_mm ({global})"
        ));
    }

    let existing = program.iter().find_map(|st| match &st.kind {
        StmtKind::Assign { name, value } if name == "hole_size_mm" => Some(value),
        _ => None,
    });
    let Some(expr) = existing else {
        let mut edited = source.to_owned();
        let newline = if source
            .split_once('\n')
            .is_some_and(|(first, _)| first.ends_with('\r'))
        {
            "\r\n"
        } else {
            "\n"
        };
        if !source.ends_with('\n') {
            edited.push_str(newline);
        }
        edited.push_str(&format!("hole_size_mm = {value}"));
        if source.ends_with('\n') {
            edited.push_str(newline);
        }
        return Ok(edited);
    };
    replace_number(source, expr, value, "hole_size_mm")
}

pub(crate) fn replace_number(
    source: &str,
    expr: &syntax::Expr,
    value: f64,
    field: &str,
) -> Result<String, String> {
    let mut edited = source.to_owned();
    let prior = scalar(&expr.kind)?;
    if prior == value {
        return Ok(edited);
    }

    // A grouped number's AST span includes its parentheses. Find the numeric
    // token inside it so comments, spelling outside the token and nesting survive.
    let start = expr.span.lo as usize;
    let literal = &source[start..expr.span.hi as usize];
    let tokens = syntax::lex(literal).map_err(|e| format!("{field} syntax: {e:?}"))?;
    let number = tokens
        .iter()
        .find(|t| matches!(t.kind, TokKind::Num(_, Unit::None)))
        .ok_or_else(|| format!("expected numeric {field}"))?;
    // "-2" is a signed numeric token, but "-(2)" negates its numeric token
    // separately. Keep those authored operators intact when choosing the literal.
    let negations = tokens
        .iter()
        .filter(|t| matches!(t.kind, TokKind::Op("-")))
        .count();
    let number_value = if negations.is_multiple_of(2) {
        value
    } else {
        -value
    };
    edited.replace_range(
        start + number.span.lo as usize..start + number.span.hi as usize,
        &number_value.to_string(),
    );
    Ok(edited)
}

#[cfg(test)]
mod tests {
    use super::*;

    const STUDY: &str = "# Δύο holes — size_mm = 80\r\nstructural\r\npart = \"hélice.fg\"\r\nsheet = \"leg\"\r\nhole_feature = \"bore_A\"\r\nsize_mm = 4\r\n";

    #[test]
    fn only_the_numeric_token_changes_and_undo_restores_exact_source() {
        let original = format!(
            "{STUDY}# hole_size_mm = 100\r\nhole_size_mm   = (( 0.75 ))  # α hole_size_mm = 0.75\r\n"
        );
        let edited = set_hole_size(&original, 0.5).unwrap();
        assert_eq!(edited, original.replace("(( 0.75 ))", "(( 0.5 ))"));
        assert_eq!(set_hole_size(&edited, 0.75).unwrap(), original);
        let alternate = original.replace("(( 0.75 ))", "(( 7.5e-1 ))");
        assert_eq!(set_hole_size(&alternate, 0.75).unwrap(), alternate);
    }

    #[test]
    fn inserts_a_missing_assignment_without_touching_comments_or_eof_convention() {
        assert_eq!(
            set_hole_size(STUDY, 4.).unwrap(),
            format!("{STUDY}hole_size_mm = 4\r\n")
        );
        let lf = format!("{}# last comment", STUDY.replace("\r\n", "\n"));
        assert_eq!(
            set_hole_size(&lf, 0.25).unwrap(),
            format!("{lf}\nhole_size_mm = 0.25")
        );
    }

    #[test]
    fn repairs_negative_literals_and_retains_grouping() {
        for (prior, new) in [
            ("-2", "0.75"),
            ("-( 0.125 )", "-( -0.75 )"),
            ("-(-2)", "-(-0.75)"),
        ] {
            let old = format!("{STUDY}hole_size_mm = {prior}\n");
            let edited = set_hole_size(&old, 0.75).unwrap();
            assert_eq!(edited, format!("{STUDY}hole_size_mm = {new}\n"));
            let parsed = syntax::parse(&edited).unwrap();
            assert_eq!(scalar(fields(&parsed).unwrap()["hole_size_mm"]).unwrap(), 0.75);
        }
    }

    #[test]
    fn editing_an_imported_bore_requires_a_valid_geometric_selector() {
        let plate = STUDY.replace("sheet =", "imported_plate =");
        let valid = format!("{plate}bore_center_mm = (4,5,1.5)\r\n");
        assert_eq!(
            set_hole_size(&valid, 0.5).unwrap(),
            format!("{valid}hole_size_mm = 0.5\r\n")
        );
        for bad in [
            plate,
            valid.replace("(4,5,1.5)", "(4,5)"),
            valid.replace("(4,5,1.5)", "(4,5,1e400)"),
            format!("{valid}boundary_features = [\"other\"]\n"),
            format!("{valid}bend_feature = \"bend\"\n"),
        ] {
            assert!(set_hole_size(&bad, 0.5).is_err(), "{bad}");
        }
    }

    #[test]
    fn invalid_targets_sizes_and_expressions_fail_without_producing_an_edit() {
        for bad in [
            STUDY.replace("hole_feature = \"bore_A\"", ""),
            format!("{STUDY}hole_feature = \"bore_B\"\n"),
            format!("{STUDY}boundary_features = [\"bore_a\"]\n"),
            format!("{STUDY}hole_size_mm = size_mm / 2\n"),
            format!("{STUDY}hole_size_mm = 2mm\n"),
            format!("{STUDY}hole_size_mm = 2\nhole_size_mm = 1\n"),
            STUDY.replace("size_mm = 4", "size_mm = 4mm"),
        ] {
            assert!(set_hole_size(&bad, 1.).is_err(), "{bad}");
        }
        for value in [0., -1., 4.1, f64::NAN, f64::INFINITY] {
            assert!(set_hole_size(STUDY, value).is_err());
        }
    }
}
