//! A second operation on a lathe: `lathe_setup(f, chuck: .., from: op1)` turns the parted-off
//! piece end for end and grips it on a diameter the first operation turned. Its stock is what the
//! first left of the piece (its exact stock, grown by 1 µm), so the facing of
//! the back is certified against it; a grip on stock not yet turned is refused, and so is a first
//! operation that does not part the piece off.
use std::path::Path;

fn dir() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/machined")
}

/// collar.fg (Ø16 front to z = -10, Ø24 collar, neck, Ø24 shoulder, back at -40) from a Ø26 bar:
/// the outside turned and parted off at the back in op1; op2 grips the Ø16 front (the piece
/// turned end for end: z ↦ -40 - z, so the front is now -40..-30) and faces the back. The jaws
/// stop 1 mm short of the collar's shoulder: the finishing tool's nose leaves a fillet in that
/// inside corner, stock not on the Ø16, which the grip check refuses.
fn doc(op1_tail: &str, op2: &str) -> String {
    format!(
        "machining\nf = part(\"collar.fg\")\nt1 = lathe_tool(\"od-rough-cnmg\", t: 1)\nt2 = lathe_tool(\"od-profile-vbmt\", t: 2)\nt5 = lathe_tool(\"part-3\", t: 5)\njaws = chuck(face: -55, grip: 30, jaw: 15)\nop1 = lathe_setup(f, bar: 26, front: 1, chuck: jaws)\nface = turn_face(op1, tool: t1, to: 0, step: 1)\nrough = turn_rough(op1, tool: t1, leave: 0.3, step: 2, to: -41)\nfin = turn_finish(op1, tool: t2, to: -16)\n{op1_tail}p1 = lathe_program(op1, post: \"fanuc-lathe\", number: 1)\n{op2}"
    )
}

const CUT: &str = "off = part_off(op1, tool: t5, at: -40)\n";

const OP2: &str = "soft = chuck(face: -31, grip: 9, jaw: 10)\nop2 = lathe_setup(f, chuck: soft, from: op1)\nback = turn_face(op2, tool: t1, to: 0, step: 1)\np2 = lathe_program(op2, post: \"fanuc-lathe\", number: 2)\n";

#[test]
fn the_back_is_faced_in_a_second_operation() {
    let cam = forge_turn_lang::run(&doc(CUT, OP2), &dir());
    assert!(cam.ok, "{:?} {:?}", cam.errors, cam.ops);
    assert!(cam.ops.iter().all(|o| o.status == "built"), "{:?}", cam.ops);
    assert_eq!(cam.programs.len(), 2);
    assert!(
        cam.programs.iter().all(|p| p.text.is_some()),
        "{:?}",
        cam.programs
    );
}

#[test]
fn a_first_operation_that_does_not_part_off_is_refused() {
    let cam = forge_turn_lang::run(&doc("", OP2), &dir());
    assert!(
        cam.errors
            .iter()
            .any(|e| e.contains("does not part the piece off")),
        "{:?}",
        cam.errors
    );
}

#[test]
fn a_grip_on_stock_not_turned_is_refused() {
    // the first operation finishes only to -5: the Ø16 front is turned there, not back to -10;
    // gripping -40..-31 in op2 (the front's first 9 mm) holds stock still at the rough's 0.3
    let cam = forge_turn_lang::run(
        &doc(CUT, OP2).replace(
            "fin = turn_finish(op1, tool: t2, to: -16)",
            "fin = turn_finish(op1, tool: t2, to: -5)",
        ),
        &dir(),
    );
    assert!(
        cam.errors.iter().any(|e| e.contains("not turned yet")),
        "{:?}",
        cam.errors
    );
}

#[test]
fn a_part_behind_the_jaws_is_refused() {
    let cam = forge_turn_lang::run(&doc(CUT, &OP2.replace("grip: 9", "grip: 5")), &dir());
    assert!(
        cam.errors.iter().any(|e| e.contains("behind the jaws")),
        "{:?}",
        cam.errors
    );
}
