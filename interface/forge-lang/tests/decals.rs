//! Decals (`decal.rs`, research/render/decal.md): bound to faces by name, placed from the faces'
//! own surfaces, following them through edits, warned of when they lose them, the image an input
//! of the run, and nothing of the part's geometry changed.
#![cfg(not(target_family = "wasm"))]

use forge_lang::decal::{DecalOut, Map};
use forge_lang::error::Warning;
use forge_lang::{Options, Run};
use forge_math::Point3;
use std::path::PathBuf;

/// A folder with a 200 x 100 PNG's header in it (all a run reads of it), and the part's text.
fn place(name: &str, png: (u32, u32)) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("fg-decal-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("logo.png"), png_header(png)).unwrap();
    dir
}

fn png_header((w, h): (u32, u32)) -> Vec<u8> {
    let mut b = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR".to_vec();
    b.extend(w.to_be_bytes());
    b.extend(h.to_be_bytes());
    b.extend([8, 6, 0, 0, 0, 0, 0, 0, 0]);
    b
}

fn run_in(dir: &std::path::Path, src: &str) -> Run {
    let opts = Options {
        dir: Some(dir.into()),
        ..Options::default()
    };
    forge_lang::run(src, opts, Default::default()).0
}

const PLATE: &str = "shared L = 60
shared W = 30
shared t = 6
sketch plan(on: xy) {
  outline = rect(corner: (0, 0), size: (L, W))
}
base = extrude(plan, t)
";

fn plate(extra: &str) -> String {
    format!("{PLATE}{extra}")
}

fn decal_warnings(r: &Run) -> Vec<&'static str> {
    r.warnings
        .iter()
        .filter_map(|w| match w {
            Warning::Decal(n) => Some(n.issue.kind()),
            _ => None,
        })
        .collect()
}

fn near(a: Point3, b: Point3) -> bool {
    (a - b).length() < 1e-9
}

#[test]
fn a_decal_binds_to_its_face_and_takes_the_image_aspect() {
    let dir = place("bind", (200, 100));
    let r = run_in(
        &dir,
        &plate("logo = decal(\"logo.png\", on: base.end, at: (30, 15), width: 20)\n"),
    );
    assert!(r.ok(), "{:?}", r.errors);
    assert_eq!(r.decals.len(), 1);
    let d: &DecalOut = &r.decals[0];
    assert_eq!((d.id.as_str(), d.px, d.map), ("logo", (200, 100), Map::Planar));
    assert_eq!(d.faces.len(), 1);
    assert_eq!(d.size, [20.0, 10.0]);
    assert!(
        near(d.frame.origin, Point3::new(30.0, 15.0, 6.0)),
        "{:?}",
        d.frame.origin
    );
    // towards the eye: out of the top face
    assert!((d.frame.z().get().z - 1.0).abs() < 1e-12);
    assert!(decal_warnings(&r).is_empty(), "{:?}", r.warnings);
    // the face it names is the top: its centre maps to the image's
    let uv = d.uv(Point3::new(30.0, 15.0, 6.0));
    assert!((uv[0] - 0.5).abs() < 1e-12 && (uv[1] - 0.5).abs() < 1e-12);
    // seen from above, the image reads upright: its right along +x, its top towards +y
    assert!(d.uv(Point3::new(31.0, 15.0, 6.0))[0] > 0.5);
    assert!(d.uv(Point3::new(30.0, 16.0, 6.0))[1] < 0.5);
}

#[test]
fn a_decal_follows_its_face_through_an_edit() {
    let dir = place("edit", (200, 100));
    let decal = "logo = decal(\"logo.png\", on: base.end, at: (30, 15), height: 8, rotate: 30deg)\n";
    let a = run_in(&dir, &plate(decal));
    let thick = plate(decal).replace("shared t = 6", "shared t = 10");
    let b = run_in(&dir, &thick);
    assert!(a.ok() && b.ok());
    assert!(near(b.decals[0].frame.origin, Point3::new(30.0, 15.0, 10.0)));
    assert_eq!(b.decals[0].size, [16.0, 8.0]);
    assert!((b.decals[0].rotate - 30f64.to_radians()).abs() < 1e-12);
    // a hole through the face first: the same face (its index may move), the decal still on it
    let holed = format!(
        "{PLATE}sketch top(on: base.end) {{\n  h = pt(8, 8)\n}}\nbolt = hole(at: top.h, d: 4, depth: thru)\n{decal}"
    );
    let c = run_in(&dir, &holed);
    assert!(c.ok(), "{:?}", c.errors);
    let body = c.body.as_ref().unwrap();
    let ids: Vec<_> = body.face_ids().collect();
    let k = c.decals[0].faces[0] as usize;
    assert_eq!(body.face(ids[k]).name, a.decals[0].names[0]);
    assert!(decal_warnings(&c).is_empty(), "{:?}", c.warnings);
}

#[test]
fn a_decal_whose_faces_are_cut_away_is_warned_of() {
    let dir = place("gone", (200, 100));
    let src = plate(
        "sketch top(on: base.end) {\n  c = circle((30, 15), 8)\n}\nboss = extrude(top.c, 4)\n\
         logo = decal(\"logo.png\", on: boss.end, width: 10)\n\
         sketch over(on: boss.end) {\n  r = rect(corner: (10, 0), size: (40, 30))\n}\nshave = cut(over.r, 2)\n",
    );
    let r = run_in(&dir, &src);
    assert!(r.ok(), "{:?}", r.errors);
    assert!(r.decals[0].faces.is_empty());
    assert_eq!(decal_warnings(&r), ["DecalFacesGone"]);
}

#[test]
fn a_decal_off_its_face_and_a_wrong_map_are_warned_of() {
    let dir = place("off", (200, 100));
    let r = run_in(
        &dir,
        &plate("logo = decal(\"logo.png\", on: base.end, at: (200, 15), width: 10)\n"),
    );
    assert_eq!(decal_warnings(&r), ["DecalOffFace"]);
    let r = run_in(
        &dir,
        &plate("logo = decal(\"logo.png\", on: base.end, map: \"cylinder\", width: 10)\n"),
    );
    assert_eq!(decal_warnings(&r), ["DecalMap"]);
    let fix = r.warnings.iter().find_map(|w| match w {
        Warning::Decal(n) => n.fixes.first().cloned(),
        _ => None,
    });
    assert_eq!(
        fix.map(|f| f.json().to_string()),
        Some(r#"{"op":"SetArg","id":"logo","arg":"map","text":"\"planar\""}"#.to_string())
    );
}

#[test]
fn a_decal_wraps_a_cylinder_with_its_arc_length_true() {
    let dir = place("cyl", (300, 100));
    let src = "shared r = 20
shared h = 50
sketch plan(on: xy) {
  c = circle((0, 0), r)
}
can = extrude(plan.c, h)
label = decal(\"logo.png\", on: faces(of: can, shape: \"cyl\"), at: (90deg, 25), height: 20)
";
    let r = run_in(&dir, src);
    assert!(r.ok(), "{:?}", r.errors);
    let d = &r.decals[0];
    assert_eq!(d.map, Map::Cylinder { radius: 20.0 });
    assert_eq!(d.size, [60.0, 20.0]);
    let c = d.centre();
    // on the surface at a quarter turn from the cylinder's own x, half way up
    assert!(((c.x * c.x + c.y * c.y).sqrt() - 20.0).abs() < 1e-9 && (c.z - 25.0).abs() < 1e-9);
    let uv = d.uv(c);
    assert!((uv[0] - 0.5).abs() < 1e-9 && (uv[1] - 0.5).abs() < 1e-9);
    assert!(decal_warnings(&r).is_empty(), "{:?}", r.warnings);
}

#[test]
fn a_bad_image_is_a_file_error() {
    let dir = place("bad", (200, 100));
    std::fs::write(dir.join("not.png"), b"hello").unwrap();
    for f in ["missing.png", "not.png", "logo.gif"] {
        let r = run_in(&dir, &plate(&format!("logo = decal(\"{f}\", on: base.end)\n")));
        assert!(
            r.errors.iter().any(|e| format!("{e:?}").contains("File")),
            "{f}: {:?}",
            r.errors
        );
    }
}

#[test]
fn a_decal_changes_no_geometry() {
    let dir = place("bits", (200, 100));
    let without = run_in(&dir, PLATE);
    let with = run_in(
        &dir,
        &plate("logo = decal(\"logo.png\", on: base.end, width: 20)\n"),
    );
    assert!(without.ok() && with.ok());
    // the same history (no feature for the kernel), the same faces
    let kinds = |r: &Run| r.feats.iter().map(|f| (f.id.clone(), f.kind)).collect::<Vec<_>>();
    assert_eq!(kinds(&without), kinds(&with));
    let names = |r: &Run| {
        let b = r.body.as_ref().unwrap();
        b.face_ids().map(|f| b.face(f).name).collect::<Vec<_>>()
    };
    assert_eq!(names(&without), names(&with));
    let (a, b) = (without.measure.as_ref().unwrap(), with.measure.as_ref().unwrap());
    assert_eq!(a.volume.to_bits(), b.volume.to_bits());
    let step = |r: &Run| forge_lang::export::step(r, "plate").unwrap()[0].text.clone();
    assert_eq!(step(&without), step(&with));
}

#[test]
fn the_image_is_an_input_of_the_run() {
    let dir = place("deps", (200, 100));
    let src = plate("logo = decal(\"logo.png\", on: base.end, width: 20)\n");
    let seen = |dir: &std::path::Path| {
        let w = forge_lang::deps::watch();
        let r = run_in(dir, &src);
        assert!(r.ok());
        let d = w.done();
        let p = forge_dirs::fs::canonicalize(dir.join("logo.png")).unwrap();
        (*d.0.get(&p).expect("the image is recorded"), r.decals[0].hash)
    };
    let (a, ha) = seen(&dir);
    std::fs::write(dir.join("logo.png"), png_header((100, 100))).unwrap();
    let (b, hb) = seen(&dir);
    assert_ne!(a, b);
    assert_ne!(ha, hb);
}
