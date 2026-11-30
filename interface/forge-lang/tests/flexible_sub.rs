//! `subassembly(.., flexible: true)`: the parent solves the subassembly's joints. A parent joint
//! on the door's leaf turns the door's hinge, where the rigid door can't meet it; the leaf keeps
//! its occurrence name (`door.leaf`); `flexible:` on a part is refused, and a flexible door with
//! nothing grounded in it stays rigid with a warning saying why.

use forge_lang::{Options, Run};
use std::path::{Path, PathBuf};

const FRAME: &str = "sketch plan(on: xy) {
  outline = rect(center: (0, 0), size: (40, 40))
}
plinth = extrude(plan, 20)
sketch top(on: plinth.end) {
  p = pt(0, 0)
}
o = anchor(plane(at: top.p, normal: top.plane.normal, x: plan.outline[0].dir))
";
const LEAF: &str = "sketch plan(on: xy) {
  outline = rect(corner: (-5, -5), size: (100, 10))
  p0 = pt(0, 0)
}
bar = extrude(plan, 4)
a = anchor(plane(at: plan.p0, normal: plan.plane.normal, x: plan.outline[0].dir))
";
const DOOR: &str = "assembly
frame = part(\"frame.fg\", ground: true)
leaf = part(\"leaf.fg\")
hinge = revolute(leaf.a, frame.o)
";
const LOOSE: &str = "assembly
frame = part(\"frame.fg\")
leaf = part(\"leaf.fg\", at: pose(at: (0, 0, 50)))
";

fn top(flexible: bool) -> String {
    format!(
        "assembly
door = subassembly(\"door.fg\", ground: true{})
guide = part(\"leaf.fg\", ground: true, at: pose(at: (0, 0, 20), z: (0, 0, 1), x: (0.5, 0.8660254037844386, 0)))
hold = fastened(door.leaf.a, guide.a)
",
        if flexible { ", flexible: true" } else { "" }
    )
}

fn project(tag: &str) -> PathBuf {
    let d = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("flexible-{tag}"));
    let _ = std::fs::create_dir_all(&d);
    for (n, s) in [
        ("frame.fg", FRAME),
        ("leaf.fg", LEAF),
        ("door.fg", DOOR),
        ("loose.fg", LOOSE),
    ] {
        std::fs::write(d.join(n), s).unwrap();
    }
    d
}

fn run_in(d: &Path, src: &str) -> Run {
    let opts = Options {
        dir: Some(d.to_path_buf()),
        ..Options::default()
    };
    forge_lang::run(src, opts, Default::default()).0
}

fn errors(r: &Run) -> Vec<String> {
    r.errors
        .iter()
        .map(|e| format!("{} {}", e.kind(), e.text()))
        .collect()
}

fn leaf_x(r: &Run) -> (f64, f64) {
    let a = r.asm.as_ref().unwrap();
    let (_, _, pose) = a
        .occurrences
        .iter()
        .find(|o| o.0 == "door.leaf")
        .expect("door.leaf");
    let x = pose.x().get();
    (x.x, x.y)
}

#[test]
fn a_parent_joint_turns_a_flexible_doors_hinge() {
    let d = project("turn");
    // rigid: the leaf can't turn to meet the guide
    let rigid = run_in(&d, &top(false));
    assert!(!errors(&rigid).is_empty(), "the rigid door met the guide");
    // flexible: it turns sixty degrees, the frame stays
    let flex = run_in(&d, &top(true));
    assert!(errors(&flex).is_empty(), "{:?}", errors(&flex));
    let (x, y) = leaf_x(&flex);
    assert!((x - 0.5).abs() < 1e-6 && (y - 0.8660254).abs() < 1e-6, "{x} {y}");
    let a = flex.asm.as_ref().unwrap();
    let frame = a.occurrences.iter().find(|o| o.0 == "door.frame").unwrap();
    assert!(frame.2.origin.to_vec().length() < 1e-9);
    // and the door as a whole is where it was placed
    assert!(
        a.poses
            .iter()
            .any(|(n, p)| n == "door" && p.origin.to_vec().length() < 1e-9),
        "{:?}",
        a.poses
    );
}

#[test]
fn flexible_is_a_subassemblys_and_says_when_it_cant_be() {
    let d = project("refuse");
    let r = run_in(
        &d,
        "assembly\nb = part(\"leaf.fg\", ground: true, flexible: true)\n",
    );
    let e = r.errors.first().expect("refused");
    assert_eq!(e.kind(), "BadValue");
    assert!(
        e.text().contains("only a subassembly can be flexible"),
        "{}",
        e.text()
    );
    // nothing grounded inside: placed rigid, with a warning that says so
    let src = "assembly\nl = subassembly(\"loose.fg\", ground: true, flexible: true)\n";
    let r = run_in(&d, src);
    assert!(errors(&r).is_empty(), "{:?}", errors(&r));
    let w: Vec<String> = r.warnings.iter().map(|w| w.json(src).to_string()).collect();
    assert!(
        w.iter()
            .any(|t| t.contains("FlexibleRigid") && t.contains("nothing in it is grounded")),
        "{w:?}"
    );
    // flexible: false is the rigid placement, as before
    let a = run_in(
        &d,
        &top(false).replace("ground: true)", "ground: true, flexible: false)"),
    );
    assert_eq!(errors(&a), errors(&run_in(&d, &top(false))));
}
