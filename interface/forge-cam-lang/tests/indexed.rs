//! Indexed setups (3+2 and a 4th axis, research/cam/5axis.md §2): on a machine with rotary axes,
//! `setup(.., up:)` has the machine turn the part so the tool points along `up:` (an axis word, a
//! direction, or a hole's axis), the rotary values from forge-machine's orient solver; the part
//! is tilted in floating point, its faces' mu grown by the turn's eps; the post writes the
//! index (`G0 B30 C0`, RS274/NGC's rotary words) after a retract, each setup in its own work
//! offset computed from the record's pivots; the text is read back and certified, and the
//! machine run plays the swing. Refused, with why: a direction on a 3-axis machine, a normal
//! out of the rotaries' travel or reach, a post with no cited rotary words (naming its
//! tilted-plane function: G68.2, G254, CYCLE800, PLANE SPATIAL), a program mixing indexed and
//! unindexed setups.
mod common;
use common::dir;

fn tilted() -> String {
    std::fs::read_to_string(dir().join("tilted_cam.fg")).unwrap()
}

fn json(cam: &forge_cam_lang::Cam) -> String {
    cam.json().to_string()
}

#[test]
fn a_tilted_setup_is_indexed_posted_read_back_and_certified() {
    let cam = forge_cam_lang::run(&tilted(), &dir());
    assert!(cam.errors.is_empty(), "{:?}", cam.errors);
    let j = json(&cam);
    assert!(j.contains("\"words\":\"B 30° · C 0°\""), "{j}");
    assert!(j.contains("\"words\":\"B 0° · C 0°\""), "{j}");
    // the other solution, B −30 with C a half turn round
    assert!(j.contains("\"alternatives\":[{\"B\":-30,\"C\":-180}]"), "{j}");
    let p = &cam.programs[0];
    assert!(p.round_trip, "{:?}", p.error);
    let t = p.text.as_deref().unwrap();
    // each setup: a retract to Z home, the index, its own work offset; no stop between them
    let i0 = t.find("G0 B0 C0").expect("top's index");
    let i1 = t.find("G0 B30 C0").expect("side's index");
    assert!(i0 < t.find("G54").unwrap() && i1 < t.find("G55").unwrap(), "{t}");
    assert!(t[..i1].rfind("G53 G0 Z0").is_some_and(|k| k > i0), "{t}");
    assert!(!t.contains("M0\n"), "{t}");
    for o in &cam.ops {
        assert!(o.refusal.is_none(), "{}: {:?}", o.name, o.refusal);
    }
    // G4's leftover is not computed after a rotated pose: said so
    assert_eq!(cam.certification(), "full except G4 (leftover not computed)");
}

#[test]
fn the_rotary_solution_can_be_chosen_and_a_wrong_one_is_refused_with_the_solutions() {
    let src = tilted().replace("up: f.bore,", "up: f.bore, rotary: (-30, -180),");
    let cam = forge_cam_lang::run(&src, &dir());
    assert!(cam.errors.is_empty(), "{:?}", cam.errors);
    assert!(json(&cam).contains("\"words\":\"B -30° · C -180°\""));
    let src = tilted().replace("up: f.bore,", "up: f.bore, rotary: (45, 0),");
    let cam = forge_cam_lang::run(&src, &dir());
    let e = cam.errors.join("\n");
    assert!(
        e.contains("rotary: (45, 0) for B, C does not turn up")
            && e.contains("B 30° · C 0°; B -30° · C -180°")
            && e.contains("SetArg rotary: (30, 0)"),
        "{e}"
    );
}

#[test]
fn a_normal_out_of_the_rotaries_reach_is_refused_naming_the_joint() {
    // the UMC-750's B tilts −35° to 120°: the part's bottom (−z) up needs B 180°
    let src = tilted().replace("up: f.bore,", "up: \"-z\",");
    let e = forge_cam_lang::run(&src, &dir()).errors.join("\n");
    assert!(
        e.contains("up: (0, 0, -1) needs B 180°") && e.contains("B -35° to 120°"),
        "{e}"
    );
    // a 4th axis (B about y) turns the part only about its axis: +y is out of its reach
    let src = tilted()
        .replace("machine(\"haas-umc-750\")", "machine(\"makino-a51nx\")")
        .replace("up: f.bore,", "up: \"+y\",");
    let e = forge_cam_lang::run(&src, &dir()).errors.join("\n");
    assert!(
        e.contains("no rotary values of `makino-a51nx`") && e.contains("only about its axis"),
        "{e}"
    );
}

#[test]
fn a_direction_on_a_3_axis_machine_is_refused_with_the_fix() {
    let src = tilted().replace("machine(\"haas-umc-750\")", "machine(\"generic-vmc3\")");
    let src = src.replace("up: f.bore,", "up: (0.5, 0, 0.866),");
    let e = forge_cam_lang::run(&src, &dir()).errors.join("\n");
    assert!(
        e.contains("up: a direction tilts the part") && e.contains("haas-umc-750"),
        "{e}"
    );
    // spin: and at: are the rotaries' and the record's on an indexed setup
    let e = forge_cam_lang::run(&tilted().replace("up: f.bore,", "up: f.bore, spin: 90,"), &dir())
        .errors
        .join("\n");
    assert!(e.contains("spin: on an indexed setup"), "{e}");
    let e = forge_cam_lang::run(
        &tilted().replace("up: f.bore,", "up: f.bore, at: (0, 0, -300),"),
        &dir(),
    )
    .errors
    .join("\n");
    assert!(
        e.contains("at: an indexed setup's work offset is computed"),
        "{e}"
    );
}

#[test]
fn a_post_with_no_cited_rotary_words_refuses_naming_its_tilted_plane_function() {
    for (post, word) in [
        ("fanuc", "G68.2 is not posted"),
        ("haas", "G254 is not posted"),
        ("siemens", "CYCLE800 is not posted"),
        ("heidenhain", "PLANE SPATIAL is not posted"),
        ("grbl", "it cites no rotary words"),
    ] {
        let src = tilted().replace("post: \"linuxcnc\"", &format!("post: \"{post}\""));
        let cam = forge_cam_lang::run(&src, &dir());
        let p = &cam.programs[0];
        assert_eq!(p.code.as_deref(), Some("NoRotaryIndex"), "{post}: {:?}", p.error);
        let e = p.error.as_deref().unwrap_or("");
        assert!(e.contains(word) && e.contains("linuxcnc"), "{post}: {e}");
        assert!(p.text.is_none());
    }
}

#[test]
fn a_program_mixing_indexed_and_unindexed_setups_is_refused() {
    let src = tilted().replace("up: \"+z\", ", "");
    let cam = forge_cam_lang::run(&src, &dir());
    let p = &cam.programs[0];
    assert_eq!(p.code.as_deref(), Some("NotIndexed"), "{:?}", p.error);
    assert!(
        p.error
            .as_deref()
            .unwrap()
            .contains("SetArg up: \"+z\" on setup `top`")
    );
}

#[test]
fn an_index_block_is_known_and_a_contact_on_it_is_never_left_to_g2_g3() {
    use forge_cam_lang::release::is_index_block;
    assert!(is_index_block("G0 B30 C0"));
    assert!(is_index_block("N120 G00 B-30. C180. (index)"));
    assert!(!is_index_block("G0 X10 B30"));
    assert!(!is_index_block("G1 B30"));
    assert!(!is_index_block("G0 Z5"));
}
