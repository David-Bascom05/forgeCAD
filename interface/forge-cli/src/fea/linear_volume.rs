//! Inspect the intermediate material Tet4 complex before sizing and Tet10 elevation.
use super::*;
use forge_fea_lang::solid::boundary::Boundary;
use forge_math::hash::Hash128;
use std::io::{BufWriter, Write};

pub(super) fn inspect(boundary: &Boundary, output: Option<&Path>) -> Result<String, String> {
    if output.is_some_and(|p| p.extension().is_none_or(|s| s != "vtk")) {
        return Err("linear volume output must use .vtk".into());
    }
    let mesh = boundary.fill()?;
    let mut hash = Hash128::new();
    hash.str("forgecad.linear-volume/1");
    hash.word(mesh.points.len() as u64);
    for p in &mesh.points {
        hash.f64(p.x);
        hash.f64(p.y);
        hash.f64(p.z);
    }
    hash.word(mesh.cells.len() as u64);
    let mut volume = 0.;
    let mut correction = 0.;
    for &cell in &mesh.cells {
        for v in cell {
            hash.word(v as u64);
        }
        let [a, b, c, d] = cell.map(|v| mesh.points[v as usize]);
        let term = (b - a).dot((c - a).cross(d - a)) / 6. - correction;
        let next = volume + term;
        correction = (next - volume) - term;
        volume = next;
    }
    hash.word(mesh.boundary.len() as u64);
    for f in &mesh.boundary {
        for v in f.nodes {
            hash.word(v as u64);
        }
        hash.word(boundary.original_faces[boundary.face_of[f.parent].index()].index() as u64);
    }
    if let Some(path) = output {
        assembly_deck::publish(path, |f| {
            let mut out = BufWriter::new(f);
            let mut write = || -> std::io::Result<()> {
                writeln!(
                    out,
                    "# vtk DataFile Version 3.0\nForgeCAD material Tet4 mesh (mm)\nASCII\nDATASET UNSTRUCTURED_GRID\nPOINTS {} double",
                    mesh.points.len()
                )?;
                for p in &mesh.points {
                    writeln!(out, "{} {} {}", p.x, p.y, p.z)?;
                }
                writeln!(out, "CELLS {} {}", mesh.cells.len(), 5 * mesh.cells.len())?;
                for [a, b, c, d] in &mesh.cells {
                    writeln!(out, "4 {a} {b} {c} {d}")?;
                }
                writeln!(out, "CELL_TYPES {}", mesh.cells.len())?;
                for _ in &mesh.cells {
                    writeln!(out, "10")?;
                }
                out.flush()
            };
            write().map_err(|e| e.to_string())
        })?;
    }
    let mut report = boundary.report();
    writeln!(report, "material tetrahedra {}\nrecovered boundary triangles {}\nlinear mesh volume mm3 {volume:.12}\nlinear mesh signature {:032x}", mesh.cells.len(),mesh.boundary.len(),hash.finish()).unwrap();
    Ok(report)
}
