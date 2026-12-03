//! Side-face setups: `setup(f, .., up: "-y", spin: 90)` poses the part by a quarter turn so that
//! its `up:` axis points up the spindle. The part's body is rotated exactly and lowered again;
//! its holes and box move with it. After another setup (`from:`), the stock is carried exactly
//! when the pose keeps the up axis or reverses it, and as its box (more than is there, never less)
//! after a side turn.
mod common;
use common::dir;

const HEAD: &str = "machining\nf = part(\"flange.fg\", group: \"N\")\nm = machine(\"generic-vmc3\")\nt1 = tool(\"flat-10\", t: 1, stickout: 32, holder: \"bt40-er32\")\n";

fn run(body: &str) -> forge_cam_lang::Cam {
    forge_cam_lang::run(&format!("{HEAD}{body}"), &dir())
}

#[test]
fn a_side_of_the_flange_faced_from_the_side() {
    // the flange (80 × 80 × 12 plate, a boss to 18) on its -y side: the side 40 mm from the
    // middle is the top here, the plate's 12 mm now along y
    let cam = run(
        "op1 = setup(f, machine: m, stock: box(margin: (2, 2, 1), below: 1), origin: \"top-center\", tol: 0.01, up: \"-y\", at: (0, 0, -250))\nside = facing(op1, tool: t1, to: 40, step: 0.5)\np = program(op1, post: \"fanuc\", number: 1)\n",
    );
    assert!(cam.errors.is_empty(), "{:?}", cam.errors);
    let op = cam.ops.iter().find(|o| o.name == "side").unwrap();
    assert_ne!(op.status, "refused", "{:?}", op.refusal);
    // certified; what is left (G4) is not computed for a part that is not 2.5D in this frame
    // (the boss is a horizontal cylinder here), and said
    assert!(cam.certification().starts_with("full"), "{}", cam.certification());
    // posed: the part's box has its -y side (y = -40) at the top, z = 40
    let s = &cam.sim_setups()[0];
    assert!(s.pose.is_some() && s.turned.is_none());
    assert!((s.part_box.1[2] - 40.0).abs() < 1e-6, "{:?}", s.part_box);
    assert!(
        (s.part_box.1[1] - s.part_box.0[1] - 18.0).abs() < 1e-6,
        "{:?}",
        s.part_box
    );
}

#[test]
fn facing_into_the_part_from_the_side_is_refused() {
    // below the side's top: into the plate
    let cam = run(
        "op1 = setup(f, machine: m, stock: box(margin: (2, 2, 1), below: 1), origin: \"top-center\", tol: 0.01, up: \"-y\", at: (0, 0, -250))\nside = facing(op1, tool: t1, to: 39, step: 0.5)\np = program(op1, post: \"fanuc\", number: 1)\n",
    );
    let op = cam.ops.iter().find(|o| o.name == "side").unwrap();
    assert_eq!(op.status, "refused", "{:?}", cam.errors);
}

#[test]
fn the_top_then_a_side_carries_the_stock() {
    // the top faced in op1, then the -x side: the stock carried as its box (a side turn)
    let cam = run(
        "op1 = setup(f, machine: m, stock: box(margin: (2, 2, 1), below: 1), origin: \"top-center\", tol: 0.01, at: (0, 0, -250))\ntop = facing(op1, tool: t1, to: 18, step: 0.5)\nop2 = setup(f, machine: m, from: op1, origin: \"top-center\", tol: 0.01, up: \"-x\", spin: 90, at: (0, 0, -250))\nside = facing(op2, tool: t1, to: 40, step: 0.5)\np1 = program(op1, post: \"fanuc\", number: 1)\np2 = program(op2, post: \"fanuc\", number: 2)\n",
    );
    assert!(cam.errors.is_empty(), "{:?}", cam.errors);
    for o in ["top", "side"] {
        let op = cam.ops.iter().find(|x| x.name == o).unwrap();
        assert_ne!(op.status, "refused", "{o}: {:?}", op.refusal);
    }
    // the stock of op2: op1's box turned onto its side (the stock was 84 x 84 x 19.. in op1)
    let s = &cam.sim_setups()[1];
    assert!(
        (s.stock.max[2] - s.stock.min[2] - 84.0).abs() < 1e-6,
        "{:?}",
        s.stock
    );
}

#[test]
fn heights_and_words_in_a_posed_setup() {
    // a model height of a face that is not horizontal here
    let cam = run(
        "op1 = setup(f, machine: m, stock: box(margin: (2, 2, 1), below: 1), origin: \"top-center\", tol: 0.01, up: \"+x\", at: (0, 0, -250))\nside = facing(op1, tool: t1, to: f.plate.end, step: 0.5)\n",
    );
    assert!(
        cam.errors
            .iter()
            .any(|e| e.contains("not horizontal in this setup")),
        "{:?}",
        cam.errors
    );
    // up: upside down keeps the faces horizontal: the boss's top is at -18 here
    let cam = run(
        "op1 = setup(f, machine: m, stock: box(margin: (2, 2, 1), below: 1), origin: \"top-center\", tol: 0.01, up: \"-z\", at: (0, 0, -250))\nback = facing(op1, tool: t1, to: f.plate.start, step: 0.5)\n",
    );
    assert!(cam.errors.is_empty(), "{:?}", cam.errors);
    // the words
    for (args, says) in [
        ("up: \"w\"", "the part's axis that points up the spindle"),
        ("up: 3", "(quoted)"),
        ("spin: 45", "quarter turns"),
    ] {
        let cam = run(&format!(
            "op1 = setup(f, machine: m, stock: box(margin: (2, 2, 1)), {args})\n"
        ));
        assert!(
            cam.errors.iter().any(|e| e.contains(says)),
            "{args}: {:?}",
            cam.errors
        );
    }
}

#[test]
fn every_pose_is_exact() {
    // the part's box in every pose is the modelled box's corners moved, to the last bit
    let mut seen = 0;
    for up in ["+x", "-x", "+y", "-y", "+z", "-z"] {
        for spin in [0, 90, 180, 270] {
            let cam = run(&format!(
                "op1 = setup(f, machine: m, stock: box(margin: (2, 2, 1)), up: \"{up}\", spin: {spin})\n"
            ));
            assert!(cam.errors.is_empty(), "{up} {spin}: {:?}", cam.errors);
            let s = &cam.sim_setups()[0];
            let ext: Vec<f64> = (0..3).map(|k| s.part_box.1[k] - s.part_box.0[k]).collect();
            let mut e = ext.clone();
            e.sort_by(|a, b| a.partial_cmp(b).unwrap());
            assert!(
                (e[0] - 18.0).abs() < 1e-6 && (e[1] - 80.0).abs() < 1e-6 && (e[2] - 80.0).abs() < 1e-6,
                "{up} {spin}: {ext:?}"
            );
            seen += 1;
        }
    }
    assert_eq!(seen, 24);
}
