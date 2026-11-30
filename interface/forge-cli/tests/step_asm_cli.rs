//! A STEP assembly brought in as an assembly: our own assembly of 37 part occurrences (6 distinct
//! parts, a subassembly used 4 times) written as STEP, `forgecad import`ed, and built again. Each
//! distinct product becomes one part file, each use an occurrence where the file placed it, and
//! the occurrences, their placements and their volumes come back as they went out, with no
//! overlap the original did not have. Native only: it starts `forgecad` as a process.
#![cfg(not(target_os = "wasi"))]

use forge_agent::json::Json;
use std::path::{Path, PathBuf};
use std::process::Command;

fn scratch(name: &str) -> PathBuf {
    let d = forge_dirs::temp_dir().join(format!("forgecad-stepasm-{name}-{}", forge_dirs::process_id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn forgecad(dir: &Path, args: &[&str]) -> (bool, String) {
    let o = Command::new(env!("CARGO_BIN_EXE_forgecad"))
        .current_dir(dir)
        .args(args)
        .output()
        .unwrap();
    (
        o.status.success(),
        String::from_utf8_lossy(&o.stdout).into_owned() + &String::from_utf8_lossy(&o.stderr),
    )
}

/// No directory of the exporting machine in a STEP file's text: not the project's, not the
/// temporary folder's, not any absolute path.
fn no_paths(step: &str, project: &Path) {
    let p = project.display().to_string();
    let tmp = forge_dirs::temp_dir().display().to_string();
    let quoted: Vec<&str> = step.split('\'').skip(1).step_by(2).collect();
    for s in quoted {
        assert!(!s.contains(&p) && !s.contains(&tmp), "a path in the STEP: {s}");
        assert!(!s.contains('/') && !s.contains('\\'), "a path in the STEP: {s}");
    }
}

/// A block `w` by `d` by `h` from the origin, or a round bar.
fn block(w: f64, d: f64, h: f64) -> String {
    format!(
        "shared w = {w}\nshared d = {d}\nshared h = {h}\nsketch s(on: xy) {{\n  o = rect(corner: (0, 0), size: (w, d))\n}}\nb = extrude(s, h)\n"
    )
}

fn bar(r: f64, h: f64) -> String {
    format!(
        "shared r = {r}\nshared h = {h}\nsketch s(on: xy) {{\n  c = circle((0, 0), r)\n}}\nb = extrude(s, h)\n"
    )
}

/// The assembly: a base plate, 4 posts (a subassembly of a column, a cap and a pin), 10 bolts, 10
/// washers and 4 spacers (the washer again, on its side): 1 + 4 * 3 + 10 + 10 + 4 = 37 part
/// occurrences of 6 parts.
fn project(d: &Path) {
    let w = |f: &str, t: String| std::fs::write(d.join(f), t).unwrap();
    w("plate.fg", block(400.0, 300.0, 10.0));
    w("column.fg", block(20.0, 20.0, 100.0));
    w("cap.fg", block(30.0, 30.0, 5.0));
    w("pin.fg", bar(3.0, 12.0));
    w("bolt.fg", bar(4.0, 20.0));
    w("washer.fg", block(12.0, 12.0, 2.0));
    let mut post = String::from("assembly\n\n");
    post.push_str("column = part(\"column.fg\", ground: true)\n");
    post.push_str("cap = part(\"cap.fg\", ground: true, at: pose(at: (-5, -5, 100)))\n");
    post.push_str(
        "pin = part(\"pin.fg\", ground: true, at: pose(at: (10, 10, 112), z: (0, 1, 0), x: (1, 0, 0)))\n",
    );
    w("post.fg", post);
    let mut top = String::from("assembly\n\nplate = part(\"plate.fg\", ground: true)\n");
    for (k, (x, y)) in [(20.0, 20.0), (360.0, 20.0), (360.0, 260.0), (20.0, 260.0)]
        .iter()
        .enumerate()
    {
        top.push_str(&format!(
            "post{k} = subassembly(\"post.fg\", ground: true, at: pose(at: ({x}, {y}, 10), rz: {}deg))\n",
            30 * k
        ));
    }
    for k in 0..10 {
        let x = 70.0 + 26.0 * f64::from(k);
        top.push_str(&format!(
            "bolt{k} = part(\"bolt.fg\", ground: true, at: pose(at: ({x}, 150, 10)))\n"
        ));
        top.push_str(&format!(
            "washer{k} = part(\"washer.fg\", ground: true, at: pose(at: ({x}, 100, 10), z: (0, 0, 1), x: (0, 1, 0)))\n"
        ));
    }
    // the spacers: the washer again, turned on its side, where nothing else is
    for k in 0..4 {
        let x = 100.0 + 40.0 * f64::from(k);
        top.push_str(&format!(
            "spacer{k} = part(\"washer.fg\", ground: true, at: pose(at: ({x}, 220, 10), z: (1, 0, 0), x: (0, 1, 0)))\n"
        ));
    }
    w("top.fg", top);
}

/// Each part occurrence of an assembly as built: its volume and its placed centroid, sorted.
fn occurrences(dir: &Path, file: &str) -> (Vec<[f64; 4]>, usize, usize) {
    let text = std::fs::read_to_string(dir.join(file)).unwrap();
    let run = forge_lang::run(
        &text,
        forge_lang::Options {
            dir: Some(dir.to_path_buf()),
            overlap: true,
            render: true,
            ..Default::default()
        },
        Default::default(),
    )
    .0;
    assert!(run.errors.is_empty(), "{file}: {:?}", run.errors);
    let asm = run.asm.expect("an assembly");
    let mut out: Vec<[f64; 4]> = asm
        .draw
        .iter()
        .map(|(b, f)| {
            let m = forge_topo::mass::mass(b).expect("measured");
            assert!(
                forge_topo::check::check(b).is_empty(),
                "{file}: a part is invalid"
            );
            let c = f.point_to_world(m.centroid);
            [m.volume, c.x, c.y, c.z]
        })
        .collect();
    out.sort_by(|a, b| a.partial_cmp(b).unwrap());
    (out, asm.occurrences.len(), asm.interferences)
}

#[test]
fn a_step_assembly_imports_as_the_assembly_it_was() {
    let d = scratch("roundtrip");
    project(&d);
    // ours, as STEP
    let text = std::fs::read_to_string(d.join("top.fg")).unwrap();
    let run = forge_lang::run(
        &text,
        forge_lang::Options {
            dir: Some(d.clone()),
            step: Some("top".into()),
            ..Default::default()
        },
        Default::default(),
    )
    .0;
    let files = forge_lang::export::step(&run, "top").unwrap();
    let out = scratch("roundtrip-in");
    std::fs::write(out.join("top.step"), &files[0].text).unwrap();
    let step = &files[0].text;
    // product names are the documents' names, never this machine's paths (nor any header field)
    no_paths(step, &d);
    for n in ["'top'", "'post'", "'plate'", "'washer'"] {
        assert!(step.contains(n), "{n} named");
    }
    assert_eq!(
        step.matches("NEXT_ASSEMBLY_USAGE_OCCURRENCE(").count(),
        1 + 4 + 10 + 10 + 4 + 3
    );

    let (ok, said) = forgecad(&out, &["import", "top.step", "--json"]);
    assert!(ok, "{said}");
    let reply = Json::parse(said.trim()).unwrap();
    assert_eq!(reply.get("assembly"), Some(&Json::Bool(true)), "{said}");
    assert_eq!(reply.get("occurrences").and_then(Json::num), Some(37.0), "{said}");
    assert_eq!(reply.get("parts").and_then(Json::num), Some(6.0), "{said}");
    assert_eq!(reply.get("solids").and_then(Json::num), Some(6.0), "{said}");
    // one part file per product, the subassembly its own file, each part read by its solid
    let top = std::fs::read_to_string(out.join("top.fg")).unwrap();
    assert!(top.starts_with("assembly\n"), "{top}");
    assert_eq!(top.matches("subassembly(\"top-post.fg\"").count(), 4, "{top}");
    assert_eq!(top.matches("part(\"top-washer.fg\"").count(), 14, "{top}");
    let post = std::fs::read_to_string(out.join("top-post.fg")).unwrap();
    assert_eq!(post.matches(" = part(").count(), 3, "{post}");
    let washer = std::fs::read_to_string(out.join("top-washer.fg")).unwrap();
    assert!(
        washer.contains("body = import(\"top.step\", solids: ["),
        "{washer}"
    );

    // the same occurrences, where they were, the same volumes, no new overlap
    let (want, n0, i0) = occurrences(&d, "top.fg");
    let (got, n1, i1) = occurrences(&out, "top.fg");
    assert_eq!((n0, n1), (37, 37));
    assert_eq!((want.len(), got.len()), (37, 37));
    assert_eq!((i0, i1), (0, 0));
    for (a, b) in want.iter().zip(&got) {
        assert!((a[0] - b[0]).abs() <= 1e-6 * a[0], "volume {a:?} {b:?}");
        for k in 1..4 {
            assert!((a[k] - b[k]).abs() < 1e-6, "placement {a:?} {b:?}");
        }
    }

    // the whole file as one part: every use placed, not the parts laid over each other
    std::fs::write(out.join("whole.fg"), "body = import(\"top.step\")\n").unwrap();
    let (ok, built) = forgecad(&out, &["build", "whole.fg", "--json"]);
    assert!(ok, "{built}");
    let built = Json::parse(built.trim()).unwrap();
    let part = built.get("part").unwrap();
    assert_eq!(part.get("valid"), Some(&Json::Bool(true)), "{built}");
    let volume: f64 = want.iter().map(|o| o[0]).sum();
    let v = part.get("volume").and_then(Json::num).unwrap();
    assert!((v - volume).abs() <= 1e-6 * volume, "{v} {volume}");

    // again: nothing overwritten
    let (ok, said) = forgecad(&out, &["import", "top.step"]);
    assert!(!ok && said.contains("not overwritten"), "{said}");

    // a use whose placement is gone: refused, by the walk, not placed wrongly
    let partial = step.replacen("CONTEXT_DEPENDENT_SHAPE_REPRESENTATION(", "MISSING_PLACEMENT(", 1);
    let cut = scratch("roundtrip-cut");
    std::fs::write(cut.join("top.step"), partial).unwrap();
    let (ok, said) = forgecad(&cut, &["import", "top.step"]);
    assert!(!ok && said.contains("placements could not all be read"), "{said}");
    std::fs::write(cut.join("whole.fg"), "body = import(\"top.step\")\n").unwrap();
    let (ok, said) = forgecad(&cut, &["build", "whole.fg"]);
    assert!(!ok && said.contains("placements could not all be read"), "{said}");

    // a part's STEP, from the command line, names no path either
    let (ok, said) = forgecad(
        &d,
        &["export", d.join("plate.fg").to_str().unwrap(), "-o", "plate.step"],
    );
    assert!(ok, "{said}");
    no_paths(&std::fs::read_to_string(d.join("plate.step")).unwrap(), &d);
    let opt = forge_step::Options {
        name: d.join("plate.fg").display().to_string(),
        ..forge_step::Options::default()
    };
    let body = forge_lang::run(
        &block(10.0, 10.0, 10.0),
        forge_lang::Options::default(),
        Default::default(),
    )
    .0
    .body
    .unwrap();
    no_paths(&forge_step::export(&body, &opt).unwrap().text, &d);

    for x in [d, out, cut] {
        let _ = std::fs::remove_dir_all(x);
    }
}
