//! Revision-guarded edits of interior Tet10 cells. Node and cell IDs in this file are zero based.
use super::{fields, string};
use forge_fea::{Mesh, split_tet};
use forge_lang::syntax::{self, ExprKind, StmtKind};
use forge_math::hash::Hash128;

pub(crate) fn read(expr: Option<&ExprKind>) -> Result<Vec<String>, String> {
    match expr {
        None => Ok(Vec::new()),
        Some(ExprKind::List(items)) => items.iter().map(|e| string(&e.kind)).collect(),
        _ => Err("tet_splits requires a list of quoted cell identities".into()),
    }
}

fn identity(mesh: &Mesh, cell: usize) -> Result<String, String> {
    let nodes = mesh
        .cells
        .get(cell)
        .ok_or("selected tetrahedron no longer exists")?;
    let mut hash = Hash128::new();
    hash.str("forgecad.tet-split/1");
    for &id in nodes {
        let p = mesh.points.get(id).ok_or("invalid tetrahedron node")?;
        hash.word(id as u64);
        for n in [p.x, p.y, p.z] {
            hash.f64(n);
        }
    }
    Ok(format!("{cell}/{:032x}", hash.finish()))
}

pub(crate) fn replay(mesh: &mut Mesh, edits: &[String]) -> Result<(), String> {
    for token in edits {
        let cell = token
            .split_once('/')
            .and_then(|(id, _)| id.parse::<usize>().ok())
            .ok_or_else(|| format!("invalid Tet10 split identity {token}"))?;
        if identity(mesh, cell).as_ref() != Ok(token) {
            return Err(format!(
                "stale Tet10 split on cell {cell}; reselect the element on the revised mesh"
            ));
        }
        split_tet(mesh, cell)?;
    }
    Ok(())
}

/// Append a split to the study's ordered operations, preserving existing comments and literals.
pub fn append_split(source: &str, mesh: &Mesh, cell: usize) -> Result<String, String> {
    let program = syntax::parse(source).map_err(|e| format!("study syntax: {e:?}"))?;
    let values = fields(&program)?;
    if !values.contains_key("domain") {
        return Err("a Tet10 split requires a solid study".into());
    }
    let prior = read(values.get("tet_splits").copied())?;
    let token = identity(mesh, cell)?;
    let mut result = source.to_owned();
    let quoted = format!("\"{token}\"");
    if let Some(value) = program.iter().find_map(|s| match &s.kind {
        StmtKind::Assign { name, value } if name == "tet_splits" => Some(value),
        _ => None,
    }) {
        let ExprKind::List(list) = &value.kind else {
            unreachable!()
        };
        if let Some(last) = list.last() {
            result.insert_str(last.span.hi as usize, &format!(", {quoted}"));
        } else {
            let start = value.span.lo as usize;
            let lex = syntax::lex(&source[start..value.span.hi as usize])
                .map_err(|e| format!("tet_splits syntax: {e:?}"))?;
            let open = lex
                .iter()
                .find(|tok| &source[start + tok.span.lo as usize..start + tok.span.hi as usize] == "[")
                .ok_or("invalid tet_splits list")?;
            result.insert_str(start + open.span.hi as usize, &quoted);
        }
    } else {
        debug_assert!(prior.is_empty());
        let newline = if source.contains("\r\n") { "\r\n" } else { "\n" };
        if !source.ends_with('\n') {
            result.push_str(newline);
        }
        result.push_str(&format!("tet_splits = [{quoted}]"));
        if source.ends_with('\n') {
            result.push_str(newline);
        }
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use forge_fea::EDGES;
    use forge_math::Vec3;

    fn tet() -> Mesh {
        let mut points = vec![Vec3::ZERO, Vec3::X, Vec3::Y, Vec3::Z];
        for (a, b) in EDGES {
            points.push((points[a] + points[b]) * 0.5);
        }
        Mesh {
            points,
            cells: vec![std::array::from_fn(|i| i)],
            fixed: vec![],
            loaded: vec![],
        }
    }

    fn edits(source: &str) -> Vec<String> {
        let p = syntax::parse(source).unwrap();
        read(fields(&p).unwrap().get("tet_splits").copied()).unwrap()
    }

    #[test]
    fn two_guarded_edits_replay_and_detect_changed_geometry_and_same_cell_id() {
        let mut mesh = tet();
        let study = "structural\r\ndomain = \"solid\"\r\n# exact Δ";
        let first = append_split(study, &mesh, 0).unwrap();
        assert!(first.starts_with(&format!("{study}\r\n")));
        replay(&mut mesh, &edits(&first)).unwrap();
        let second = append_split(&first, &mesh, 2).unwrap();
        let mut clean = tet();
        replay(&mut clean, &edits(&second)).unwrap();
        split_tet(&mut mesh, 2).unwrap();
        assert_eq!(clean.cells, mesh.cells);
        assert_eq!(clean.points, mesh.points);
        let mut changed = tet();
        changed.points[4].z += 1e-14;
        assert!(
            replay(&mut changed, &edits(&second))
                .unwrap_err()
                .contains("stale")
        );
        assert!(replay(&mut mesh, &edits(&first)).unwrap_err().contains("stale"));
        assert!(append_split(study, &mesh, 99).is_err());
    }

    #[test]
    fn append_to_authored_empty_and_commented_lists_preserves_text() {
        let source = "structural\ndomain = \"solid\"\ntet_splits = (([  ]))  # later\n";
        let mesh = tet();
        let token = identity(&mesh, 0).unwrap();
        let first = append_split(source, &mesh, 0).unwrap();
        assert_eq!(first, source.replace("[  ]", &format!("[\"{token}\"  ]")));
        assert_eq!(edits(&first), [token]);
    }
}
