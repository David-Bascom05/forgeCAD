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
        let healed = remove_blends(&rounded, "part", 5.0, &BTreeSet::new(), &mut changes)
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
        remove_blends(&rounded, "part", 1.0, &BTreeSet::new(), &mut changes)
            .unwrap()
            .is_none()
    );
    assert_eq!(removed(&changes), vec![("keep fillet", 1, 2.0)]);
    let mut changes = Vec::new();
    let healed = remove_blends(&rounded, "part", 2.0, &BTreeSet::new(), &mut changes)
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
        let healed = remove_chamfers(&cut, "part", 2.0, &BTreeSet::new(), &mut changes)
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
        remove_chamfers(&cut, "part", 1.0, &BTreeSet::new(), &mut changes)
            .unwrap()
            .is_none()
    );
}

const DIGEST_CHAMFERED: u64 = 0x6a40507765a79744;
const DIGEST_RIM: u64 = 0x4fbe968f4c6ecb34;
