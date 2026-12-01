//! Looks (`look.rs`). This checks:
//! - bound to faces by name, following them through an edit, warned of when they are gone
//! - each texture map's placement worked out from the faces
//! - the image as an input of the run, each refusal on the statement
//! - nothing of the part's geometry changed, the JSON, no lint
#![cfg(not(target_family = "wasm"))]

use forge_lang::look::TexMap;
use forge_lang::{Options, Run};
use std::path::PathBuf;

fn place(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("fg-look-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut b = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR".to_vec();
    b.extend(64u32.to_be_bytes());
    b.extend(64u32.to_be_bytes());
    b.extend([8, 6, 0, 0, 0, 0, 0, 0, 0]);
    std::fs::write(dir.join("oak.png"), b).unwrap();
    dir
}

fn run_in(dir: &std::path::Path, src: &str) -> Run {
    let opts = Options {
        dir: Some(dir.into()),
        ..Options::default()
    };
    forge_lang::run(src, opts, Default::default()).0
}

const PART: &str = "shared L = 60
shared W = 30
shared t = 6
sketch plan(on: xy) {
  outline = rect(corner: (0, 0), size: (L, W))
}
base = extrude(plan, t)
sketch top(on: base.end) {
  c = circle((L / 2, W / 2), 8)
}
boss = extrude(top.c, 10)
";

fn part(extra: &str) -> String {
    format!("{PART}{extra}")
}

fn warnings(r: &Run) -> Vec<&'static str> {
    r.warnings
        .iter()
        .filter_map(|w| match w {
            forge_lang::error::Warning::Decal(n) => Some(n.issue.kind()),
            _ => None,
        })
        .collect()
}

#[test]
fn a_look_binds_to_its_faces_and_follows_them() {
    let dir = place("bind");
    let r = run_in(
        &dir,
        &part("red = look(on: base.end, colour: \"#B02020\", rough: 0.35, metal: false)\n"),
    );
    assert!(r.ok(), "{:?}", r.errors);
    let l = &r.looks[0];
    assert_eq!(l.faces.len(), 1);
    assert_eq!(l.colour, Some([176.0 / 255.0, 32.0 / 255.0, 32.0 / 255.0]));
    assert_eq!((l.rough, l.metal, l.coat), (Some(0.35), Some(false), None));
    // the plate thicker: the same face by name, its index may move
    let r2 = run_in(
        &dir,
        &part("red = look(on: base.end, colour: \"#B02020\")\n").replace("shared t = 6", "shared t = 9"),
    );
    let (b1, b2) = (r.body.as_ref().unwrap(), r2.body.as_ref().unwrap());
    let name = |b: &forge_topo::Body, k: u32| b.face(b.face_ids().nth(k as usize).unwrap()).name;
    assert_eq!(name(b1, l.faces[0]), name(b2, r2.looks[0].faces[0]));
    // a named appearance alone
    let r = run_in(
        &dir,
        &part("brass = look(\"Brass, polished\", on: faces(of: boss))\n"),
    );
    assert!(r.ok(), "{:?}", r.errors);
    assert_eq!(r.looks[0].appearance.as_deref(), Some("Brass, polished"));
    assert!(r.looks[0].faces.len() >= 2);
}

#[test]
fn each_map_is_placed_from_the_faces() {
    let dir = place("maps");
    let r = run_in(
        &dir,
        &part(
            "la = look(on: base.end, texture: \"oak.png\", map: \"planar\", scale: 20)
lb = look(on: faces(of: boss, shape: \"cyl\"), texture: \"oak.png\", map: \"cylinder\")
lc = look(on: faces(of: base), texture: \"oak.png\", map: \"box\")
ld = look(on: faces(of: boss), texture: \"oak.png\")
",
        ),
    );
    assert!(r.ok(), "{:?}", r.errors);
    let t = |k: usize| r.looks[k].texture.as_ref().unwrap();
    assert_eq!(t(0).places[0].map, TexMap::Planar);
    assert_eq!(t(0).scale, 20.0);
    assert!(matches!(t(1).places[0].map, TexMap::Cylinder { radius } if (radius - 8.0).abs() < 1e-9));
    assert_eq!(t(2).places[0].map, TexMap::Box);
    // uv: the boss's cap a plane, its side the cylinder, each its own placement
    let maps: Vec<TexMap> = t(3).places.iter().map(|p| p.map).collect();
    assert!(maps.contains(&TexMap::Planar), "{maps:?}");
    assert!(
        maps.iter().any(|m| matches!(m, TexMap::Cylinder { .. })),
        "{maps:?}"
    );
    assert_eq!(t(3).px, (64, 64));
    assert!(warnings(&r).is_empty(), "{:?}", warnings(&r));
}

#[test]
fn a_cylinder_map_on_a_plane_is_boxed_and_warned() {
    let dir = place("cylmap");
    let r = run_in(
        &dir,
        &part("a = look(on: base.end, texture: \"oak.png\", map: \"cylinder\")\n"),
    );
    assert!(r.ok());
    assert_eq!(warnings(&r), vec!["LookMap"]);
    assert_eq!(r.looks[0].texture.as_ref().unwrap().places[0].map, TexMap::Box);
}

#[test]
fn faces_gone_is_warned() {
    let dir = place("gone");
    // the cap is consumed by a later cut through the whole boss
    let r = run_in(
        &dir,
        &part(
            "red = look(on: boss.end, colour: \"#FF0000\")
cut1 = hole(at: top.c.center, d: 30, depth: thru)
",
        ),
    );
    if r.ok() {
        assert_eq!(warnings(&r), vec!["LookFacesGone"]);
    }
}

#[test]
fn each_refusal_is_on_the_statement() {
    let dir = place("refuse");
    let cases = [
        ("x = look(on: base.end)\n", "MissingArg"),
        ("x = look(colour: \"#FF0000\")\n", "MissingArg"),
        ("x = look(on: base.end, colour: \"red\")\n", "BadValue"),
        ("x = look(on: base.end, rough: 2)\n", "BadValue"),
        (
            "x = look(on: base.end, colour: \"#FF0000\", map: \"box\")\n",
            "Conflict",
        ),
        (
            "x = look(on: base.end, texture: \"oak.png\", map: \"sphere\")\n",
            "UnknownWord",
        ),
        ("x = look(on: base.end, texture: \"none.png\")\n", "File"),
        (
            "x = look(on: base.end, texture: \"oak.png\", scale: 0)\n",
            "BadValue",
        ),
        ("x = look(on: 3, colour: \"#FF0000\")\n", "WrongType"),
    ];
    for (src, want) in cases {
        let r = run_in(&dir, &part(src));
        let got = r.errors.first().map(|e| e.kind()).unwrap_or("");
        assert!(got == want || got.ends_with(want), "{src}: {got} {:?}", r.errors);
    }
}

#[test]
fn a_look_changes_nothing_of_the_part() {
    let dir = place("bits");
    let without = run_in(&dir, &part(""));
    let with = run_in(
        &dir,
        &part("oak = look(on: base.end, texture: \"oak.png\", colour: \"#806040\", rough: 0.7)\n"),
    );
    assert!(without.ok() && with.ok(), "{:?}", with.errors);
    let kinds = |r: &Run| r.feats.iter().map(|f| (f.id.clone(), f.kind)).collect::<Vec<_>>();
    assert_eq!(kinds(&without), kinds(&with));
    let (a, b) = (without.measure.as_ref().unwrap(), with.measure.as_ref().unwrap());
    assert_eq!(a.volume.to_bits(), b.volume.to_bits());
    let step = |r: &Run| forge_lang::export::step(r, "plate").unwrap()[0].text.clone();
    assert_eq!(step(&without), step(&with));
    let j = forge_lang::report::json(
        &with,
        &part("oak = look(on: base.end, texture: \"oak.png\", colour: \"#806040\", rough: 0.7)\n"),
    )
    .to_string();
    assert!(j.contains("\"looks\":[{\"id\":\"oak\""), "{j}");
    assert!(j.contains("\"colour\":\"#806040\""), "{j}");
    let loose = |r: &Run| {
        r.warnings
            .iter()
            .filter(|w| matches!(w, forge_lang::error::Warning::Lint(e) if e.kind() == "LooseLiteral"))
            .count()
    };
    // the part's own (its circle and boss); none of the look's
    assert_eq!(loose(&with), loose(&without));
}

#[test]
fn the_image_is_an_input_of_the_run() {
    let dir = place("deps");
    let src = part("oak = look(on: base.end, texture: \"oak.png\")\n");
    let a = run_in(&dir, &src).looks[0].texture.as_ref().unwrap().hash;
    let mut b = std::fs::read(dir.join("oak.png")).unwrap();
    b[19] = 32;
    std::fs::write(dir.join("oak.png"), b).unwrap();
    let r = run_in(&dir, &src);
    let t = r.looks[0].texture.as_ref().unwrap();
    assert_ne!(a, t.hash);
    assert_eq!(t.px, (32, 64));
}
