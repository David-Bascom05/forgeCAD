//! Fillet removal in Simplify, from parts built in memory: every removed group is checked
//! (a valid solid, untouched faces exactly as they were, the volume accounted for), and the
//! healed solid's exact bits are pinned, so a run under WASI gives the same solids as native.
use forge_lang::simplify::{Change, remove_blends};
use forge_lang::{Options, drawing::Model, run};
use forge_topo::{Body, Name};
use std::collections::BTreeSet;

fn body(text: &str) -> Body {
    let options = Options {
        render: true,
        checks: false,
        meshes: false,
        ..Options::default()
    };
    let (out, _) = run(text, options, Default::default());
    assert!(out.ok(), "{text}");
    let model = Model::of(&out).unwrap();
    (*model.bodies[0].0).clone()
}

const BOX: &str = "
sketch plan(on: xy) {
  outline = rect(corner: (0, 0), size: (60, 30))
}
base = extrude(plan, 10)
";

/// The exact bits of a solid: its faces' names and surfaces' kinds, its vertices' coordinates.
fn digest(b: &Body) -> u64 {
    let mut n = Name::NONE;
    for f in b.face_ids() {
        n = n.with_name(b.face(f).name).with_str(b.face(f).surface.kind());
    }
    for v in &b.vertices {
        n = n
            .with(v.point.x.to_bits())
            .with(v.point.y.to_bits())
            .with(v.point.z.to_bits());
    }
    n.0
}

fn removed(changes: &[Change]) -> Vec<(&'static str, usize, f64)> {
    changes
        .iter()
        .map(|c| (c.action, c.faces.len(), c.size.unwrap_or(0.0)))
        .collect()
}

#[test]
fn rounds_mitres_balls_and_rings_come_off_exactly() {
    let sharp = body(BOX);
    let cases = [
        ("round = fillet(edges(of: base.end), 2)", 6, 4, DIGEST_TOP),
        ("round = fillet(edges(of: base), 2)", 6, 20, DIGEST_ALL),
    ];
    for (line, faces, gone, bits) in cases {
        let rounded = body(&format!("{BOX}{line}\n"));
        let mut changes = Vec::new();
        let healed = remove_blends(&rounded, &"part".into(), 5.0, &BTreeSet::new(), &mut changes)
            .unwrap()
            .unwrap();
        assert_eq!(removed(&changes), vec![("remove fillet", gone, 2.0)], "{line}");
        assert_eq!(healed.face_ids().count(), faces);
        let v = forge_topo::mass::mass(&healed).unwrap().volume;
        assert!((v - 18000.0).abs() < 1e-6, "{line}: {v}");
        // the same box, face for face
        assert!(
            sharp
                .face_ids()
                .all(|f| healed.face_by_name(sharp.face(f).name).is_some())
        );
        assert_eq!(digest(&healed), bits, "{line}: {:#x}", digest(&healed));
    }
    // a ring at a boss's foot, and a limit that keeps it
    let boss = format!(
        "{BOX}sketch top(on: base.end) {{\n  c = circle((30, 15), 8)\n}}\nboss = extrude(top.c, 6)\nround = fillet(edges(of: boss, crease: \"concave\"), 2)\n"
    );
    let rounded = body(&boss);
    let mut changes = Vec::new();
    assert!(
        remove_blends(&rounded, &"part".into(), 1.0, &BTreeSet::new(), &mut changes)
            .unwrap()
            .is_none()
    );
    assert_eq!(removed(&changes), vec![("keep fillet", 1, 2.0)]);
    let mut changes = Vec::new();
    let healed = remove_blends(&rounded, &"part".into(), 2.0, &BTreeSet::new(), &mut changes)
        .unwrap()
        .unwrap();
    // Pappus: the fillet's section r^2 (1 - pi/4) about the boss's axis at its centroid
    let r: f64 = 2.0;
    let area = r * r * (1.0 - std::f64::consts::FRAC_PI_4);
    let x = r * (10.0 - 3.0 * std::f64::consts::PI) / (3.0 * (4.0 - std::f64::consts::PI));
    let expect = -area * std::f64::consts::TAU * (8.0 + x);
    let got = changes[0].volume.unwrap();
    assert!((got - expect).abs() < 1e-9 * 20000.0, "{got} {expect}");
    assert_eq!(digest(&healed), DIGEST_BOSS, "{:#x}", digest(&healed));
}

/// The healed solids' bits, native and WASI alike.
const DIGEST_BOSS: u64 = 0xa26213c62625799a;
const DIGEST_TOP: u64 = 0xf29ec3cfa97e295e;
const DIGEST_ALL: u64 = 0x1e3ff10da277af3e;

#[test]
fn chamfers_come_off_exactly() {
    use forge_lang::simplify::remove_chamfers;
    // every edge of the box, and a bore's rim (a cone)
    let cases = [
        (
            "edge = chamfer(edges(of: base), 1.5)",
            20,
            432.0,
            DIGEST_CHAMFERED,
        ),
        (
            "sketch h(on: base.end) {\n  p = pt(30, 15)\n}\nbore = hole(at: h.p, d: 8, depth: thru)\nrim = chamfer(edges(of: base.end, shape: \"circle\"), 1)",
            1,
            std::f64::consts::PI * (4.0 + 1.0 / 3.0),
            DIGEST_RIM,
        ),
    ];
    for (line, gone, added, bits) in cases {
        let cut = body(&format!("{BOX}{line}\n"));
        let mut changes = Vec::new();
        let healed = remove_chamfers(&cut, &"part".into(), 2.0, &BTreeSet::new(), &mut changes)
            .unwrap()
            .unwrap();
        assert_eq!(changes.len(), 1, "{line}");
        assert_eq!(
            (changes[0].action, changes[0].faces.len()),
            ("remove chamfer", gone)
        );
        let v = changes[0].volume.unwrap();
        assert!((v - added).abs() < 1e-9 * 18000.0, "{line}: {v} {added}");
        assert_eq!(digest(&healed), bits, "{line}: {:#x}", digest(&healed));
    }
    // a limit below their size keeps them
    let cut = body(&format!("{BOX}edge = chamfer(edges(of: base), 1.5)\n"));
    let mut changes = Vec::new();
    assert!(
        remove_chamfers(&cut, &"part".into(), 1.0, &BTreeSet::new(), &mut changes)
            .unwrap()
            .is_none()
    );
}

const DIGEST_CHAMFERED: u64 = 0x6a40507765a79744;
const DIGEST_RIM: u64 = 0x4fbe968f4c6ecb34;

#[test]
fn hole_kinds_are_filled_whole() {
    use forge_lang::simplify::{Rules, remove_holes};
    let holes = "sketch top(on: base.end) {\n  a = pt(10, 15)\n  b = pt(25, 15)\n  c = pt(40, 15)\n  d = pt(52, 15)\n}\n\
flat = hole(at: top.a, d: 5, depth: 8)\npointed = hole(at: top.b, d: 6, depth: 6, point: 118deg)\n\
cb = hole(at: top.c, d: 5, depth: thru, cbore: (9, 4))\ncs = hole(at: top.d, d: 5, depth: thru, csink: (9, 90deg))\n";
    let drilled = body(&format!("{BOX}{holes}"));
    let pi = std::f64::consts::PI;
    let half = 59.0 * pi / 180.0;
    let point = 3.0 * forge_math::dmath::cos(half) / forge_math::dmath::sin(half);
    let cases: [(Rules, &[(&str, f64)]); 3] = [
        (
            Rules {
                blind_hole_diameter: Some(6.0),
                ..Rules::default()
            },
            &[
                ("fill blind hole", pi * 2.5 * 2.5 * 8.0),
                ("fill blind hole", pi * 9.0 * (6.0 + point / 3.0)),
            ],
        ),
        (
            Rules {
                counterbore_diameter: Some(9.0),
                ..Rules::default()
            },
            &[("fill counterbore", pi * (4.5 * 4.5 * 4.0 + 2.5 * 2.5 * 6.0))],
        ),
        (
            Rules {
                countersink_diameter: Some(9.0),
                ..Rules::default()
            },
            &[(
                "fill countersink",
                pi * (2.5 * 2.5 * 8.0 + 2.0 / 3.0 * (4.5 * 4.5 + 4.5 * 2.5 + 2.5 * 2.5)),
            )],
        ),
    ];
    let before = forge_topo::mass::mass(&drilled).unwrap().volume;
    for (rules, want) in cases {
        let mut changes = Vec::new();
        let filled = remove_holes(&drilled, &"part".into(), &rules, &BTreeSet::new(), &mut changes)
            .unwrap()
            .unwrap();
        let mut got: Vec<&str> = changes.iter().map(|c| c.action).collect();
        got.sort_unstable();
        let mut names: Vec<&str> = want.iter().map(|w| w.0).collect();
        names.sort_unstable();
        assert_eq!(got, names);
        // holes on one face share it: their sum is what is known, and what the solid shows
        let added = forge_topo::mass::mass(&filled).unwrap().volume - before;
        let expect: f64 = want.iter().map(|w| w.1).sum();
        assert!((added - expect).abs() < 1e-6, "{got:?}: {added} {expect}");
        if let [one] = &changes[..] {
            assert!((one.volume.unwrap() - expect).abs() < 1e-6);
        }
    }
    // all of them at once: back to the box, bit for bit
    let all = Rules {
        blind_hole_diameter: Some(6.0),
        counterbore_diameter: Some(9.0),
        countersink_diameter: Some(9.0),
        ..Rules::default()
    };
    let mut changes = Vec::new();
    let filled = remove_holes(&drilled, &"part".into(), &all, &BTreeSet::new(), &mut changes)
        .unwrap()
        .unwrap();
    assert_eq!(filled.face_ids().count(), 6);
    assert!((forge_topo::mass::mass(&filled).unwrap().volume - 18000.0).abs() < 1e-6);
    assert_eq!(digest(&filled), DIGEST_HOLES, "{:#x}", digest(&filled));
    // a limit below a hole's largest diameter keeps it
    let small = Rules {
        counterbore_diameter: Some(8.0),
        ..Rules::default()
    };
    assert!(
        remove_holes(
            &drilled,
            &"part".into(),
            &small,
            &BTreeSet::new(),
            &mut Vec::new()
        )
        .unwrap()
        .is_none()
    );
}

const DIGEST_HOLES: u64 = 0x3b3759be65b2c40;

#[test]
fn curved_details_and_text_come_off() {
    use forge_lang::simplify::{Rules, remove_details};
    let curved = format!(
        "{BOX}sketch top(on: base.end) {{\n  ob = hull(disc((15, 15), 5), disc((30, 15), 5))\n  round = circle((48, 15), 6)\n}}\npocket = cut(top.ob, 4)\nboss = extrude(top.round, 3)\n"
    );
    let shaped = body(&curved);
    let rules = Rules {
        curved_pocket_diagonal: Some(30.0),
        curved_boss_diagonal: Some(30.0),
        ..Rules::default()
    };
    let mut changes = Vec::new();
    let plain = remove_details(&shaped, &"part".into(), &rules, &BTreeSet::new(), &mut changes)
        .unwrap()
        .unwrap();
    let mut acts: Vec<&str> = changes.iter().map(|c| c.action).collect();
    acts.sort_unstable();
    assert_eq!(acts, vec!["fill pocket", "remove boss"]);
    assert_eq!(plain.face_ids().count(), 6);
    assert!((forge_topo::mass::mass(&plain).unwrap().volume - 18000.0).abs() < 1e-6);
    // the boss alone: a limit below the pocket's size keeps it
    let rules = Rules {
        curved_pocket_diagonal: Some(10.0),
        curved_boss_diagonal: Some(30.0),
        ..Rules::default()
    };
    let mut changes = Vec::new();
    remove_details(&shaped, &"part".into(), &rules, &BTreeSet::new(), &mut changes).unwrap();
    let pi = std::f64::consts::PI;
    assert_eq!(changes.len(), 1);
    assert!((changes[0].volume.unwrap() + pi * 36.0 * 3.0).abs() < 1e-9 * 18000.0);
    // engraved and embossed letters, back to the box bit for bit
    let text = format!(
        "{BOX}sketch top(on: base.end) {{\n  label = text(\"AB-1\", at: (10, 10), size: 8, font: \"Open Sans\")\n}}\nengraved = cut(top.label, 1)\n\
sketch under(on: base.start) {{\n  tag = text(\"XO\", at: (20, -25), size: 8, font: \"Open Sans\")\n}}\nembossed = extrude(under.tag, 1)\n"
    );
    let lettered = body(&text);
    let rules = Rules {
        text_size: Some(15.0),
        ..Rules::default()
    };
    let mut changes = Vec::new();
    let plain = remove_details(&lettered, &"part".into(), &rules, &BTreeSet::new(), &mut changes)
        .unwrap()
        .unwrap();
    assert_eq!(changes.len(), 6, "{changes:?}");
    assert!(changes.iter().all(|c| c.action == "remove text"));
    assert!((forge_topo::mass::mass(&plain).unwrap().volume - 18000.0).abs() < 1e-6);
    assert_eq!(digest(&plain), DIGEST_TEXT, "{:#x}", digest(&plain));
    // one letter alone on a face is not text
    let one = body(&format!(
        "{BOX}sketch top(on: base.end) {{\n  label = text(\"I\", at: (10, 10), size: 8, font: \"Open Sans\")\n}}\nengraved = cut(top.label, 1)\n"
    ));
    assert!(
        remove_details(&one, &"part".into(), &rules, &BTreeSet::new(), &mut Vec::new())
            .unwrap()
            .is_none()
    );
}

const DIGEST_TEXT: u64 = 0xb1a5d223b8d36d09;
