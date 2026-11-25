//! Export a single linear static case on a connected, conforming shell assembly.
use super::{
    assembly_mesh::{self, Scene},
    assembly_seam::{self, Model},
    ccx, fields,
    shell::case,
    string,
};
use forge_lang::syntax::{self, ExprKind};
use forge_math::Vec3;
use std::{
    fmt::Write as _,
    fs,
    io::{self, Write},
    path::Path,
    sync::atomic::{AtomicUsize, Ordering},
};

fn seams(input: Option<&&ExprKind>) -> Result<Vec<(String, String)>, String> {
    let Some(ExprKind::List(pairs)) = input else {
        return Err("missing seams list in shell assembly".into());
    };
    if pairs.is_empty() {
        return Err("empty shell assembly seams list".into());
    }
    pairs
        .iter()
        .map(|p| {
            if let ExprKind::Tuple(items) = &p.kind
                && let [a, b] = items.as_slice()
            {
                return Ok((string(&a.kind)?, string(&b.kind)?));
            }
            Err("seams requires pairs of quoted occurrence:feature endpoints".into())
        })
        .collect()
}

// Weight loads and certify elements in precisely the coordinates represented by solver fields.
// A large translation can erase a short edge even when the original local mesh was valid.
fn solver_geometry(scene: &Scene, model: &mut Model) -> Result<(), String> {
    let mut field = String::new();
    for point in &mut model.points {
        for coord in [&mut point.x, &mut point.y, &mut point.z] {
            field.clear();
            ccx::write_real(&mut field, *coord)?;
            *coord = field.parse().map_err(|_| "invalid serialized shell coordinate")?;
        }
    }
    for (occ, cells) in scene.occurrences.iter().zip(&model.triangles) {
        let mesh = &scene.definitions[occ.definition];
        for (i, (&local, &global)) in mesh.triangles.iter().zip(cells).enumerate() {
            let [a, b, c] = local.map(|v| mesh.points[v as usize]);
            let [p, q, r] = global.map(|v| model.points[v as usize]);
            let reference = [b - a, c - a, c - b].map(|v| occ.pose.vec_to_world(v));
            let placed = [q - p, r - p, r - q];
            if reference.into_iter().zip(placed).any(|(x, y)| !preserved(x, y))
                || !preserved(reference[0].cross(reference[1]), placed[0].cross(placed[1]))
            {
                return Err(format!(
                    "placement or solver precision changes shell geometry at {} element {}",
                    occ.name,
                    i + 1
                ));
            }
        }
    }
    Ok(())
}

fn preserved(reference: Vec3, placed: Vec3) -> bool {
    let magnitude = reference.abs_max();
    magnitude > 0.
        && reference.is_finite()
        && placed.is_finite()
        && (reference - placed).abs_max() <= 1e-8 * magnitude
}

fn write_model(
    file: &mut fs::File,
    scene: &Scene,
    model: &Model,
    selected: &str,
    cards: &str,
) -> Result<(), String> {
    let mut buf =
        format!("*HEADING\nForgeCAD conforming shell assembly (mm, N, MPa)\n** Case {selected}\n*NODE\n");
    let mut flush = |buf: &mut String| -> Result<(), String> {
        file.write_all(buf.as_bytes()).map_err(|e| e.to_string())?;
        buf.clear();
        Ok(())
    };
    for (i, &p) in model.points.iter().enumerate() {
        ccx::node(&mut buf, i + 1, p)?;
        if buf.len() >= 65536 {
            flush(&mut buf)?;
        }
    }
    let mut element = 1;
    for (i, (occ, cells)) in scene.occurrences.iter().zip(&model.triangles).enumerate() {
        writeln!(
            buf,
            "** Occurrence {}\n*ELEMENT, TYPE=S3, ELSET=P{}",
            occ.name,
            i + 1
        )
        .unwrap();
        for &tri in cells {
            ccx::element(&mut buf, element, tri);
            element += 1;
            if buf.len() >= 65536 {
                flush(&mut buf)?;
            }
        }
    }
    for (endpoint, set) in &model.targets {
        writeln!(buf, "** {set} = {endpoint}").unwrap();
    }
    for (name, ids) in &model.sets {
        ccx::node_set(&mut buf, name, ids);
        if buf.len() >= 65536 {
            flush(&mut buf)?;
        }
    }
    for (i, def) in scene.definitions.iter().enumerate() {
        let [e, nu, _] = def.material;
        ccx::elastic(&mut buf, &format!("M{}", i + 1), e, nu)?;
    }
    for (i, occ) in scene.occurrences.iter().enumerate() {
        ccx::section(
            &mut buf,
            &format!("P{}", i + 1),
            &format!("M{}", occ.definition + 1),
            scene.definitions[occ.definition].material[2],
        )?;
    }
    flush(&mut buf)?;
    file.write_all(cards.as_bytes()).map_err(|e| e.to_string())
}

// Keep the last complete analysis deck when I/O fails or concurrent exports target one path.
fn publish(path: &Path, write: impl FnOnce(&mut fs::File) -> Result<(), String>) -> Result<(), String> {
    static SEQUENCE: AtomicUsize = AtomicUsize::new(0);
    let (tmp, mut file) = loop {
        let id = SEQUENCE.fetch_add(1, Ordering::Relaxed);
        let tmp = path.with_file_name(format!(
            ".forgecad-assembly-{}-{id}.tmp",
            forge_dirs::process_id()
        ));
        match fs::File::create_new(&tmp) {
            Ok(file) => break (tmp, file),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(format!("{}: {e}", path.display())),
        }
    };
    let result = write(&mut file).and_then(|()| file.flush().map_err(|e| e.to_string()));
    drop(file);
    let result = result.and_then(|()| fs::rename(&tmp, path).map_err(|e| e.to_string()));
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result.map_err(|e| format!("{}: {e}", path.display()))
}

pub(super) fn export(path: &Path, selected: &str, output: &Path) -> Result<String, String> {
    if output.extension().and_then(|s| s.to_str()) != Some("inp") {
        return Err("assembly case output must end in .inp".into());
    }
    let text = fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let manifest = syntax::parse(&text).map_err(|e| format!("assembly manifest syntax: {e:?}"))?;
    let declared = fields(&manifest)?;
    let seams = seams(declared.get("seams"))?;
    let cases = case::parse(declared.get("static_cases").copied())?;
    let scene = assembly_mesh::scene(path, &manifest)?;
    let mut model = assembly_seam::realize(&scene, &seams)?;
    solver_geometry(&scene, &mut model)?;
    let mut report = format!(
        "shell occurrences {}\nconforming seams {}\nnodes {}\nS3 triangles {}\n",
        scene.occurrences.len(),
        seams.len(),
        model.points.len(),
        model.triangles.iter().map(Vec::len).sum::<usize>()
    );
    let cards =
        case::prepare_with_sets(
            &cases,
            Some(selected),
            &model.points,
            &model.sets,
            model.loops,
            &mut report,
            |target| {
                model.targets.get(target).cloned().ok_or_else(|| {
                    format!("{target} does not select a complete open rim of a meshed occurrence")
                })
            },
        )?;
    publish(output, |file| write_model(file, &scene, &model, selected, &cards))?;
    Ok(report)
}
