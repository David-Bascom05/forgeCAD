//! `import("f.stl")` (or a 3MF, an OBJ): a closed, oriented mesh is made a faceted solid, its
//! coplanar triangles one planar face, to model on like any import; an open mesh is refused
//! saying so. One of ForgeCAD's own STL exports reads back as a solid of its volume.

use forge_lang::meshfile::{Format, Options as MeshOptions};
use forge_lang::{Options, Run};
use std::path::{Path, PathBuf};

fn dir(tag: &str) -> PathBuf {
    let d = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("mesh-import-{tag}"));
    let _ = std::fs::create_dir_all(&d);
    d
}

fn run_in(d: &Path, src: &str) -> Run {
    let opts = Options {
        dir: Some(d.to_path_buf()),
        ..Options::default()
    };
    forge_lang::run(src, opts, Default::default()).0
}

/// An ASCII STL of a 10 mm cube, outward; `drop` triangles left out.
fn cube_stl(drop: usize) -> String {
    let p = |x: f64, y: f64, z: f64| [x * 10.0, y * 10.0, z * 10.0];
    let v = [
        p(0.0, 0.0, 0.0),
        p(1.0, 0.0, 0.0),
        p(1.0, 1.0, 0.0),
        p(0.0, 1.0, 0.0),
        p(0.0, 0.0, 1.0),
        p(1.0, 0.0, 1.0),
        p(1.0, 1.0, 1.0),
        p(0.0, 1.0, 1.0),
    ];
    let t = [
        [0, 2, 1],
        [0, 3, 2],
        [4, 5, 6],
        [4, 6, 7],
        [0, 1, 5],
        [0, 5, 4],
        [1, 2, 6],
        [1, 6, 5],
        [2, 3, 7],
        [2, 7, 6],
        [3, 0, 4],
        [3, 4, 7],
    ];
    let mut s = String::from("solid cube\n");
    for tri in &t[..t.len() - drop] {
        s.push_str("facet normal 0 0 0\nouter loop\n");
        for &i in tri {
            s.push_str(&format!("vertex {} {} {}\n", v[i][0], v[i][1], v[i][2]));
        }
        s.push_str("endloop\nendfacet\n");
    }
    s.push_str("endsolid cube\n");
    s
}

fn volume(r: &Run) -> f64 {
    r.measure.as_ref().expect("measured").volume
}

#[test]
fn a_closed_mesh_is_a_solid_to_model_on() {
    let d = dir("cube");
    std::fs::write(d.join("cube.stl"), cube_stl(0)).unwrap();
    let r = run_in(&d, "c = import(\"cube.stl\")\n");
    assert!(
        r.ok(),
        "{:?}",
        r.errors.iter().map(|e| e.text()).collect::<Vec<_>>()
    );
    assert!((volume(&r) - 1000.0).abs() < 1e-6, "{}", volume(&r));
    // its faces are planes: six of them, a fillet goes on its edges
    let r = run_in(&d, "c = import(\"cube.stl\")\nr = fillet(edges(of: c), 1)\n");
    assert!(
        r.ok(),
        "{:?}",
        r.errors.iter().map(|e| e.text()).collect::<Vec<_>>()
    );
    assert!(volume(&r) < 1000.0);
}

#[test]
fn an_open_mesh_is_refused_saying_so() {
    let d = dir("open");
    std::fs::write(d.join("open.stl"), cube_stl(1)).unwrap();
    let r = run_in(&d, "c = import(\"open.stl\")\n");
    let e = r.errors.first().expect("refused");
    assert!(e.text().contains("is no solid: not closed"), "{}", e.text());
}

#[test]
fn a_forgecad_stl_reads_back_as_its_solid() {
    let d = dir("round");
    let part = "sketch s(on: xy) {\n  r = rect(corner: (0, 0), size: (30, 20))\n}\nplate = extrude(s, 5)\n";
    let (run, _) = forge_lang::run(part, Options::default(), Default::default());
    let e = forge_lang::meshfile::export(&run, "plate", None, &MeshOptions::new(Format::Stl)).unwrap();
    std::fs::write(d.join("plate.stl"), &e.bytes).unwrap();
    let r = run_in(&d, "p = import(\"plate.stl\")\n");
    assert!(
        r.ok(),
        "{:?}",
        r.errors.iter().map(|e| e.text()).collect::<Vec<_>>()
    );
    assert!((volume(&r) - 3000.0).abs() < 1e-3, "{}", volume(&r));
}
