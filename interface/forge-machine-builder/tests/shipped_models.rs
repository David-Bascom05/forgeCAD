//! forgecad's own models of its built-in machines (kernel/forge-machine/data/models, the makers'
//! published models, Git LFS): every folder's index is complete in every clone (models.toml is
//! plain text, not LFS), each model names a body of its machine's record and a file beside it,
//! and where the meshes are downloaded each is drawn where its body is checked: a collision-checked
//! body's model inside that body's envelope (drawn = checked). Where they are not downloaded
//! (a normal clone, CI), the machine says so, and how to fetch them, instead of passing silently.
use forge_machine_builder::{model_files, models};
use std::path::{Path, PathBuf};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../kernel/forge-machine/data/models")
}

/// Every shipped machine folder: (maker, machine, folder).
fn shipped() -> Vec<(String, String, PathBuf)> {
    let mut out = Vec::new();
    let mut makers: Vec<_> = std::fs::read_dir(root())
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    makers.sort();
    for mk in makers {
        let mut ms: Vec<_> = std::fs::read_dir(&mk)
            .unwrap()
            .map(|e| e.unwrap().path())
            .collect();
        ms.sort();
        for d in ms {
            let maker = mk.file_name().unwrap().to_string_lossy().into_owned();
            let name = d.file_name().unwrap().to_string_lossy().into_owned();
            out.push((maker, name, d));
        }
    }
    out
}

fn is_pointer(p: &Path) -> bool {
    let b = std::fs::read(p).unwrap();
    models::is_lfs_pointer(&b[..b.len().min(64)])
}

/// The index of every shipped folder, read in any clone: the machine is a built-in of that maker,
/// every model names one of its bodies (no two the same file), and every file in the folder is a
/// listed model (nothing stray, nothing missing).
#[test]
fn every_shipped_index_is_complete() {
    let all = shipped();
    assert!(all.len() >= 13, "{} shipped machines", all.len());
    for (maker, name, d) in &all {
        let def = forge_machine::library::builtin_named(name)
            .unwrap_or_else(|| panic!("{maker}/{name}: not a built-in machine"));
        assert!(
            name.starts_with(&format!("{maker}-")),
            "{maker}/{name}: in its maker's folder"
        );
        let idx = d.join(models::INDEX);
        assert!(
            !is_pointer(&idx),
            "{name}: models.toml is an LFS pointer (.gitattributes keeps it text)"
        );
        let ms = models::load_in(d).unwrap();
        assert!(!ms.is_empty(), "{name}: no models");
        let mut files: Vec<String> = std::fs::read_dir(d)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .filter(|f| f != models::INDEX)
            .collect();
        files.sort();
        let mut listed: Vec<String> = ms.iter().map(|m| m.file.clone()).collect();
        listed.sort();
        assert_eq!(files, listed, "{name}: the folder's files against its index");
        listed.dedup();
        assert_eq!(listed.len(), ms.len(), "{name}: a file listed twice");
        for m in &ms {
            let b = m
                .body
                .as_deref()
                .unwrap_or_else(|| panic!("{name} {}: no body", m.file));
            assert!(
                def.bodies.iter().any(|x| x.name == b),
                "{name} {}: body `{b}` not in the record",
                m.file
            );
            assert!(
                m.from.contains("Haas") || !maker.eq("haas"),
                "{name} {}: its source (`from`)",
                m.file
            );
            assert!(m.scale > 0.0, "{name} {}: scale", m.file);
        }
    }
}

/// How far each collision-checked body's drawn model reaches outside that body (mm, rounded up),
/// where it does: the parts of Haas's model the record's checked geometry does not hold. Heads:
/// Haas's head model is the whole Z casting and spindle (drive keys below the nose face); the
/// records check the housing over the nose. The VF-2's saddle model carries the X way covers; its
/// base and the UMC-750's the castings round the work zone. Pinned so that it can only shrink
/// (research/machines/STATUS.md lists them as follow-ups); a model or record change that grows one
/// fails here.
const OUTSIDE_CHECKED: &[(&str, &str, f64)] = &[
    ("haas-dm-1", "head.stl", 466.4),
    ("haas-dm-2", "head.stl", 466.4),
    ("haas-dt-2", "head.stl", 466.4),
    ("haas-mini-mill", "head.stl", 372.9),
    ("haas-tm-1", "head.stl", 373.4),
    ("haas-tm-2", "head.stl", 373.4),
    ("haas-umc-750", "base.stl", 1300.3),
    ("haas-umc-750", "column.stl", 0.5),
    ("haas-umc-750", "cradle.stl", 48.3),
    ("haas-umc-750", "head.stl", 9.0),
    ("haas-umc-750", "platter.stl", 33.4),
    ("haas-umc-750", "support-r.stl", 30.7),
    ("haas-vf-1", "head.stl", 846.0),
    ("haas-vf-2", "base.stl", 196.3),
    ("haas-vf-2", "column.stl", 52.6),
    ("haas-vf-2", "head.stl", 9.4),
    ("haas-vf-2", "saddle.stl", 693.0),
    ("haas-vf-2yt", "head.stl", 698.7),
    ("haas-vf-3", "head.stl", 839.9),
    ("haas-vf-4", "head.stl", 856.0),
    ("haas-vf-5-40", "head.stl", 10.8),
];

/// Where the meshes are here, each is drawn where its body is checked: the part mount's body
/// (table, platter) is drawn with its top on the mount's datum, the plane work is checked resting
/// on, and inside its checked body; every other collision-checked body's model is inside its body
/// or reaches out no further than OUTSIDE_CHECKED; display-only bodies (enclosures, castings drawn,
/// `check = false`) are reported, never failures. Where the meshes are not here, the machine
/// reports them not downloaded with the fetch command: the clear fallback.
#[test]
fn every_shipped_model_is_drawn_where_its_body_is_checked() {
    use forge_machine::def::MountKind;
    let mut checked = 0;
    let mut missing = Vec::new();
    let mut bad = Vec::new();
    let mut found = Vec::new();
    for (_, name, d) in shipped() {
        let def = forge_machine::library::builtin_named(&name).unwrap();
        let ms = models::load_in(&d).unwrap();
        if ms.iter().any(|m| is_pointer(&d.join(&m.file))) {
            let (_, how) =
                models::not_downloaded(&name).unwrap_or_else(|| panic!("{name}: pointers, yet not reported"));
            assert_eq!(how, format!("forgecad machine model fetch {name}"));
            assert!(
                models::shipped_dir(&name).is_none(),
                "{name}: pointers taken as downloaded"
            );
            missing.push(name);
            continue;
        }
        assert!(
            models::shipped_dir(&name).is_some(),
            "{name}: downloaded, not found"
        );
        let mount = def.mounts.iter().find(|m| m.kind == MountKind::Part).unwrap();
        for m in &ms {
            let (o, display) = model_files::check(&def, &d, m).unwrap().unwrap();
            if display {
                continue;
            }
            let b = m.body.as_deref().unwrap();
            assert!(o.points > 100, "{name} {}: {} points", m.file, o.points);
            checked += 1;
            let body = def.bodies.iter().find(|x| x.name == b).unwrap();
            if body.link == mount.link && mount.dir == [0.0, 0.0, 1.0] {
                // the work's seat: the drawn top is the datum, to the mesh's float rounding
                let all = model_files::Piece::join(&model_files::read_file(&d.join(&m.file)).unwrap());
                let pts = model_files::placed_points(&all.pos, m);
                let (_, hi) = models::bounds(pts.iter().copied()).unwrap();
                let datum = mount.at[2];
                if (hi[2] - datum).abs() > models::TOL {
                    bad.push(format!(
                        "{name} {b}: drawn top {:.3}, the part mount's datum {datum}",
                        hi[2]
                    ));
                }
                if o.out > 0 && b == "table" {
                    bad.push(format!(
                        "{name} table: drawn outside its checked body by {:.2} mm at {:?}",
                        o.worst, o.at
                    ));
                }
            }
            if o.out > 0 {
                found.push((name.clone(), m.file.clone(), o.worst));
            }
        }
    }
    for (n, f, w) in &found {
        println!("{n} {f}: up to {w:.2} mm outside its checked body");
        match OUTSIDE_CHECKED.iter().find(|(a, b, _)| a == n && b == f) {
            Some((.., most)) if w <= most => {}
            Some((.., most)) => bad.push(format!(
                "{n} {f}: {w:.2} mm outside its checked body, pinned {most}"
            )),
            None => bad.push(format!("{n} {f}: {w:.2} mm outside its checked body, not pinned")),
        }
    }
    for (n, f, _) in OUTSIDE_CHECKED {
        if !missing.iter().any(|m| m == n) && !found.iter().any(|(a, b, _)| a == n && b == f) {
            bad.push(format!("{n} {f}: pinned, now inside its checked body (unpin it)"));
        }
    }
    assert!(bad.is_empty(), "drawn against checked:\n{}", bad.join("\n"));
    println!("{checked} checked bodies' models; not downloaded: {missing:?}");
}
