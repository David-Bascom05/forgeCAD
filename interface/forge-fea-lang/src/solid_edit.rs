//! Revision-guarded edits of interior Tet10 cells. Node and cell IDs in this file are zero based.
use super::{fields, string};
use crate::mesh_control::{Control, Kind, Outcome, Status};
use forge_fea::{Mesh, split_tet};
use forge_lang::syntax::{self, ExprKind};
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

/// The place a Tet10 split is written at: the cell's corner centroid in the part frame.
pub fn split_anchor(mesh: &Mesh, cell: usize) -> Result<forge_math::Point3, String> {
    let nodes = mesh
        .cells
        .get(cell)
        .ok_or("selected tetrahedron no longer exists")?;
    let mut c = forge_math::Vec3::ZERO;
    for &id in &nodes[..4] {
        c += *mesh.points.get(id).ok_or("invalid tetrahedron node")?;
    }
    let c = c / 4.;
    Ok(forge_math::Point3::new(c.x, c.y, c.z))
}

/// Split by place: each control takes the Tet10 whose corner centroid is nearest its point, if
/// within a quarter of that cell's longest corner edge. One that cannot reattach, or whose cell
/// will not split (the boundary, an inverted child), is reported and skipped.
pub(crate) fn replay_controls(
    mesh: &mut Mesh,
    controls: &[Control],
    sized: &std::collections::BTreeMap<usize, Outcome>,
) -> Vec<Status> {
    controls
        .iter()
        .enumerate()
        .map(|(i, control)| {
            if let Some(outcome) = sized.get(&(i + 1)) {
                return Status {
                    index: i + 1,
                    control: *control,
                    outcome: outcome.clone(),
                };
            }
            let outcome = match nearest_cell(mesh, control.at) {
                Err(why) => Outcome::NotAttached(why),
                Ok(cell) => match split_tet(mesh, cell) {
                    Ok(()) => Outcome::Applied(format!("Tet10 {} split at its centroid", cell + 1)),
                    Err(why) => Outcome::NotAttached(why),
                },
            };
            Status {
                index: i + 1,
                control: *control,
                outcome,
            }
        })
        .collect()
}

fn nearest_cell(mesh: &Mesh, at: forge_math::Point3) -> Result<usize, String> {
    let mut best: Option<(f64, usize)> = None;
    let mut second = f64::INFINITY;
    for cell in 0..mesh.cells.len() {
        let d = (split_anchor(mesh, cell)? - at).length();
        match best {
            Some((bd, _)) if d >= bd => second = second.min(d),
            _ => {
                if let Some((bd, _)) = best {
                    second = second.min(bd);
                }
                best = Some((d, cell));
            }
        }
    }
    let (d, cell) = best.ok_or("the mesh has no cells")?;
    let corners = &mesh.cells[cell][..4];
    let longest = (0..4)
        .flat_map(|a| (a + 1..4).map(move |b| (a, b)))
        .map(|(a, b)| (mesh.points[corners[a]] - mesh.points[corners[b]]).length())
        .fold(0., f64::max);
    if d > 0.25 * longest {
        return Err(format!(
            "no Tet10 centroid within a quarter of its longest edge (nearest {:.4} mm away)",
            d
        ));
    }
    if second - d <= 1e-9 * longest.max(1.) {
        return Err("two Tet10 centroids are equally near; move the control onto one".into());
    }
    Ok(cell)
}

/// Append a split to the study's mesh controls at the cell's centroid. It reattaches by place
/// after a CAD change and replays to exactly this split on the same mesh.
pub fn append_split(source: &str, mesh: &Mesh, cell: usize) -> Result<String, String> {
    let program = syntax::parse(source).map_err(|e| format!("study syntax: {e:?}"))?;
    let values = fields(&program)?;
    if !values.contains_key("domain") {
        return Err("a Tet10 split requires a solid study".into());
    }
    crate::mesh_control::append(
        source,
        &Control {
            kind: Kind::Split,
            at: split_anchor(mesh, cell)?,
        },
    )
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

    fn controls(source: &str) -> Vec<Control> {
        let p = syntax::parse(source).unwrap();
        crate::mesh_control::read(fields(&p).unwrap().get("mesh_controls").copied()).unwrap()
    }

    #[test]
    fn legacy_identity_splits_still_replay_and_refuse_changed_geometry() {
        let mut mesh = tet();
        let first = identity(&mesh, 0).unwrap();
        replay(&mut mesh, std::slice::from_ref(&first)).unwrap();
        let second = identity(&mesh, 2).unwrap();
        let mut clean = tet();
        replay(&mut clean, &[first.clone(), second.clone()]).unwrap();
        split_tet(&mut mesh, 2).unwrap();
        assert_eq!(clean.cells, mesh.cells);
        assert_eq!(clean.points, mesh.points);
        let mut changed = tet();
        changed.points[4].z += 1e-14;
        assert!(
            replay(&mut changed, &[first, second])
                .unwrap_err()
                .contains("stale")
        );
    }

    #[test]
    fn splits_written_by_place_replay_exactly_and_survive_a_small_move() {
        let mut mesh = tet();
        let study = "structural\r\ndomain = \"solid\"\r\n# exact Δ";
        let first = append_split(study, &mesh, 0).unwrap();
        assert!(first.starts_with(&format!("{study}\r\n")));
        let applied = replay_controls(&mut mesh, &controls(&first), &Default::default());
        assert!(applied[0].applied());
        let second = append_split(&first, &mesh, 2).unwrap();
        let mut clean = tet();
        let statuses = replay_controls(&mut clean, &controls(&second), &Default::default());
        assert!(statuses.iter().all(Status::applied), "{statuses:?}");
        split_tet(&mut mesh, 2).unwrap();
        assert_eq!(clean.cells, mesh.cells);
        assert_eq!(clean.points, mesh.points);
        // a nudged node: the splits still find their cells
        let mut moved = tet();
        moved.points[4].z += 1e-6;
        assert!(
            replay_controls(&mut moved, &controls(&second), &Default::default())
                .iter()
                .all(Status::applied)
        );
        assert!(append_split(study, &mesh, 99).is_err());
    }

    #[test]
    fn append_to_authored_empty_and_commented_lists_preserves_text() {
        let source = "structural\ndomain = \"solid\"\nmesh_controls = (([  ]))  # later\n";
        let mesh = tet();
        let first = append_split(source, &mesh, 0).unwrap();
        let entry = crate::mesh_control::entry(&Control {
            kind: Kind::Split,
            at: split_anchor(&mesh, 0).unwrap(),
        });
        assert_eq!(first, source.replace("[  ]", &format!("[  {entry}]")));
        assert_eq!(controls(&first).len(), 1);
    }
}
