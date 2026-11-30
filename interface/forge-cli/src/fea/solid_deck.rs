//! Standalone CalculiX small-strain, isotropic elastic C3D10 case (mm, N, MPa).
use super::Study;
use forge_fea::{EDGES, Mesh, positive_volume};
use forge_fea_lang::ccx;
use forge_math::Point3;
use std::{collections::BTreeMap, fmt::Write as _, io::Write as _, path::Path};

// CalculiX P1..P4 faces, wound away from the opposite vertex of a positive tetrahedron.
const FACES: [[usize; 3]; 4] = [[0, 2, 1], [0, 1, 3], [1, 2, 3], [2, 0, 3]];

fn face_nodes(cell: &[usize; 10], corners: [usize; 3]) -> [usize; 6] {
    let mut nodes = [0; 6];
    for (k, &a) in corners.iter().enumerate() {
        let b = corners[(k + 1) % 3];
        let edge = EDGES.iter().position(|&e| e == (a, b) || e == (b, a)).unwrap();
        nodes[k] = cell[a];
        nodes[3 + k] = cell[4 + edge];
    }
    nodes
}

fn key(mut corners: [usize; 3]) -> [usize; 3] {
    corners.sort_unstable();
    corners
}

// Map every loaded Tri6 to exactly one C3D10 face. Interior faces, duplicate loads,
// inconsistent midside nodes and reversed pressure faces must not become a different load.
fn loaded_faces(mesh: &Mesh, pressure: bool) -> Result<Vec<(usize, usize)>, String> {
    let mut selected = BTreeMap::new();
    let mut owners = vec![None; mesh.loaded.len()];
    for (i, &[a, b, c, ..]) in mesh.loaded.iter().enumerate() {
        if selected.insert(key([a, b, c]), i).is_some() {
            return Err("duplicate loaded Tet10 face".into());
        }
    }
    for (id, tet) in mesh.cells.iter().enumerate() {
        for (side, corners) in FACES.into_iter().enumerate() {
            let Some(&i) = selected.get(&key(corners.map(|k| tet[k]))) else {
                continue;
            };
            if owners[i].replace((id + 1, side + 1)).is_some() {
                return Err("loaded Tet10 face is interior".into());
            }
            let face = mesh.loaded[i];
            let nodes = face_nodes(tet, corners);
            let start = nodes[..3].iter().position(|&n| n == face[0]).unwrap();
            let forward = nodes[(start + 1) % 3] == face[1];
            if pressure && !forward {
                return Err("loaded pressure face is not outward-wound".into());
            }
            for k in 0..3 {
                let at = if forward {
                    (start + k) % 3
                } else {
                    (start + 5 - k) % 3
                };
                if nodes[3 + at] != face[3 + k] {
                    return Err("loaded Tet10 face has inconsistent midside connectivity".into());
                }
            }
        }
    }
    owners
        .into_iter()
        .map(|o| o.ok_or_else(|| "loaded triangle does not identify an exterior Tet10 face".into()))
        .collect()
}

fn coordinates(mesh: &Mesh, out: &mut String) -> Result<(), String> {
    let mut stored = Vec::with_capacity(mesh.points.len());
    let mut scratch = String::new();
    for (i, p) in mesh.points.iter().enumerate() {
        let point = Point3::new(p.x, p.y, p.z);
        ccx::node(out, i + 1, point)?;
        stored.push(ccx::solver_point(&mut scratch, point)?.to_vec());
    }
    out.push_str("*ELEMENT,TYPE=C3D10,ELSET=SOLID\n");
    for (i, cell) in mesh.cells.iter().enumerate() {
        let original = cell.map(|n| mesh.points[n]);
        let parsed = cell.map(|n| stored[n]);
        if parsed != original {
            // The original solver already certifies the input. Repeat the certificate on the actual
            // deck coordinates and check local shape/volume, especially on a distant small feature.
            let a = positive_volume(&original);
            let b = positive_volume(&parsed);
            if !a.zip(b).is_some_and(|(a, b)| (a - b).abs() <= 1e-8 * a)
                || (0..10).any(|j| {
                    (0..j).any(|k| {
                        let d = original[j] - original[k];
                        ((parsed[j] - parsed[k]) - d).abs_max() > 1e-8 * d.abs_max()
                    })
                })
            {
                return Err(format!(
                    "solver field precision changes Tet10 geometry at element {}",
                    i + 1
                ));
            }
        }
        write!(out, "{}", i + 1).unwrap();
        for &n in cell {
            write!(out, ",{}", n + 1).unwrap();
        }
        out.push('\n');
    }
    Ok(())
}

fn supports(out: &mut String, mesh: &Mesh, restraints: Option<(&[u8], &[usize])>) -> Result<(), String> {
    out.push_str("*BOUNDARY\n");
    if let Some((free, tied)) = restraints {
        if free.len() != mesh.points.len() {
            return Err("Tet10 restraint mask length mismatch".into());
        }
        for (node, &mask) in free.iter().enumerate() {
            for axis in 0..3 {
                if mask & (1 << axis) == 0 {
                    writeln!(out, "{},{},{}", node + 1, axis + 1, axis + 1).unwrap();
                }
            }
        }
        if let Some((&master, rest)) = tied.split_first() {
            for &node in rest {
                writeln!(out, "*EQUATION\n2\n{},3,1,{},3,-1", node + 1, master + 1).unwrap();
            }
        }
    } else {
        for &node in &mesh.fixed {
            writeln!(out, "{},1,3", node + 1).unwrap();
        }
    }
    Ok(())
}

fn loads(out: &mut String, mesh: &Mesh, study: &Study) -> Result<(), String> {
    let faces = loaded_faces(mesh, study.pressure.is_some())?;
    if let Some(pressure) = study.pressure {
        out.push_str("*DLOAD\n");
        for (id, side) in faces {
            write!(out, "{id},P{side},").unwrap();
            ccx::write_real(out, pressure)?;
            out.push('\n');
        }
    } else {
        let mut weights = BTreeMap::new();
        let mut area = 0.;
        for &face in &mesh.loaded {
            let (da, w) = forge_fea::traction_weights(face.map(|n| mesh.points[n]));
            for (node, contribution) in face.into_iter().zip(w) {
                *weights.entry(node).or_insert(0.) += contribution;
            }
            area += da;
        }
        out.push_str("*CLOAD\n");
        for (node, weight) in weights {
            let force = study.force * (weight / area);
            for axis in 0..3 {
                if force[axis] != 0. {
                    write!(out, "{},{},", node + 1, axis + 1).unwrap();
                    ccx::write_real(out, force[axis])?;
                    out.push('\n');
                }
            }
        }
    }
    Ok(())
}

pub(super) fn export(
    path: &Path,
    mesh: &Mesh,
    study: &Study,
    restraints: Option<(&[u8], &[usize])>,
) -> Result<(), String> {
    if path.extension().and_then(|s| s.to_str()) != Some("inp") {
        return Err("--solid-deck output requires .inp extension".into());
    }
    if mesh.points.len() > 999_999_999 || mesh.cells.len() > 999_999_999 {
        return Err("solid deck exceeds solver ID range".into());
    }
    let mut out = String::from("*HEADING\nForgeCAD solid static case");
    if let Some(name) = &study.active_case {
        write!(out, " {name}").unwrap();
    }
    out.push_str(" (mm, N, MPa)\n*NODE,NSET=NALL\n");
    coordinates(mesh, &mut out)?;
    ccx::elastic(&mut out, "STOCK", study.e, study.nu)?;
    out.push_str("*SOLID SECTION,ELSET=SOLID,MATERIAL=STOCK\n");
    supports(&mut out, mesh, restraints)?;
    out.push_str("*STEP\n*STATIC\n");
    loads(&mut out, mesh, study)?;
    out.push_str("*NODE PRINT,NSET=NALL\nU,RF\n*EL PRINT,ELSET=SOLID\nS\n*END STEP\n");
    super::assembly_deck::publish(path, |f| f.write_all(out.as_bytes()).map_err(|e| e.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use forge_math::Vec3;

    #[test]
    fn four_solver_pressure_faces_resolve_under_cyclic_triangle_reorderings() {
        // Node numbering deliberately independent of the global generated IDs.
        let cell = [4, 6, 8, 0, 1, 2, 3, 5, 7, 9];
        let mesh = Mesh {
            points: vec![Vec3::ZERO; 10],
            cells: vec![cell],
            fixed: vec![],
            loaded: vec![
                [8, 6, 4, 2, 1, 3],
                [6, 0, 4, 7, 5, 1],
                [8, 0, 6, 9, 7, 2],
                [4, 0, 8, 5, 9, 3],
            ],
        };
        assert_eq!(
            loaded_faces(&mesh, true).unwrap(),
            [(1, 1), (1, 2), (1, 3), (1, 4)]
        );
        let mut bad = mesh;
        bad.loaded[0] = [8, 4, 6, 3, 1, 2];
        assert!(loaded_faces(&bad, true).unwrap_err().contains("outward"));
        assert!(loaded_faces(&bad, false).is_ok());
        bad.loaded[0][4] = 5;
        assert!(loaded_faces(&bad, false).unwrap_err().contains("midside"));
        bad.loaded.clear();
        bad.loaded.push(face_nodes(&cell, FACES[0]));
        bad.cells.push(cell);
        assert!(loaded_faces(&bad, true).unwrap_err().contains("interior"));
    }
}
