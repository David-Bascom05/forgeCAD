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
fn corpus_guard_tilted_cam_is_indexed_posted_read_back_and_certified() {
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
    // (posted on a dialect that refuses the index: the setup's solution is what is asked here,
    // not a machine run)
    let src = tilted()
        .replace("up: f.bore,", "up: f.bore, rotary: (-30, -180),")
        .replace("post: \"linuxcnc\"", "post: \"grbl\"");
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

/// The machine plays the posted text, and the tool's tip it reaches, in the setup's frame, is the
/// certified path's: every end of a move of the tilted setup's ops is where the machine's tip
/// stops, to the post's 0.001 mm. Both ways to the tilted frame: post-side rotation (the UMC-750
/// on linuxcnc, the program in the machine's own X, Y, Z at B 30°, its work offset G55 computed
/// there) and SINUMERIK's frames (the U5-620 on sinumerik-840d: TRAORI, AROT Y30, G55 read with
/// the rotaries at 0).
fn plays_on_the_path(src: &str) {
    let cam = forge_cam_lang::run(src, &dir());
    assert!(cam.errors.is_empty(), "{:?}", cam.errors);
    let p = &cam.programs[0];
    assert!(p.round_trip, "{:?} {:?}", p.code, p.error);
    let run = cam.machine_run(1).expect("machine run");
    assert!(run.tl.violations.is_empty(), "{:?}", run.tl.violations);
    // no contact but a tool's body near the stock as first given (a superset, left to G2/G3:
    // certified against the in-process stock), and none on an index's swing
    let swing: Vec<usize> = run
        .text
        .lines()
        .enumerate()
        .filter(|(_, l)| forge_cam_lang::release::is_index_block(l))
        .map(|(i, _)| i + 1)
        .collect();
    assert_eq!(swing.len(), 2, "{}", run.text);
    for c in &run.contacts.contacts {
        assert!(
            c.b == "stock (as given)" && c.a.contains(" body ") && !swing.contains(&c.line),
            "{c:?}"
        );
    }
    // the side setup's ops' move ends, in its frame
    use forge_cam::ops::PMove;
    let mut ends: Vec<[f64; 3]> = vec![];
    for pp in cam
        .ops
        .iter()
        .filter(|o| o.setup == 1)
        .flat_map(|o| o.posted.iter())
    {
        ends.push(pp.start);
        for m in &pp.moves {
            match *m {
                PMove::Rapid { to }
                | PMove::Line { to, .. }
                | PMove::Arc { to, .. }
                | PMove::Probe { to, .. } => ends.push(to),
                // a canned cycle's stops: over the hole at its clearance, its R plane, its depth
                PMove::Cycle {
                    holes, z, r, clear, ..
                } => {
                    for h in [clear, r, z] {
                        ends.push([holes[0], holes[1], h]);
                    }
                }
            }
        }
    }
    assert!(ends.len() > 20);
    let text = p.text.as_deref().unwrap();
    let start = text.lines().position(|l| l.contains("G55")).unwrap() + 1;
    let mut checked = 0;
    for sg in run
        .tl
        .segments
        .iter()
        .filter(|g| g.line > start && g.tool.is_some())
    {
        let Some(tip) = run.tip(&sg.q1, sg.tool.unwrap()) else {
            continue;
        };
        // a move that stays above the part (the retract) need not be a path's end
        if tip[2] > 60.0 {
            continue;
        }
        let near = ends.iter().any(|e| (0..3).all(|k| (e[k] - tip[k]).abs() < 2e-3));
        assert!(
            near,
            "line {}: the machine's tip {tip:?} is no end of the certified path",
            sg.line
        );
        checked += 1;
    }
    assert!(checked > 20, "{checked}");
}

#[test]
fn corpus_guard_post_side_rotation_plays_the_certified_path() {
    plays_on_the_path(&tilted());
}

#[test]
fn corpus_guard_sinumerik_frames_play_the_certified_path() {
    let src = tilted()
        .replace("machine(\"haas-umc-750\")", "machine(\"spinner-u5-620\")")
        .replace(
            "post: \"linuxcnc\", number: 1)",
            "post: \"sinumerik-840d\", number: 1, coolant: \"off\")",
        );
    let cam = forge_cam_lang::run(&src, &dir());
    let t = cam.programs[0].text.as_deref().unwrap_or("");
    for w in [
        "TRAORI\nAROT Y30.\n",
        "G0 B30. C=DC(0.)",
        "TRAFOOF\nSUPA G0 Z0 D0",
        "T=\"T1\"\nM6\nD1",
    ] {
        assert!(t.contains(w), "{w}: {t}");
    }
    assert!(cam.json().to_string().contains("\"frame\":\"AROT Y30\""));
    plays_on_the_path(&src);
}

#[test]
fn sinumerik_frames_ask_no_coolant_they_cannot_write() {
    let src = tilted()
        .replace("machine(\"haas-umc-750\")", "machine(\"spinner-u5-620\")")
        .replace("post: \"linuxcnc\"", "post: \"sinumerik-840d\"");
    let cam = forge_cam_lang::run(&src, &dir());
    let p = &cam.programs[0];
    assert_eq!(p.code.as_deref(), Some("NoCoolant"), "{:?}", p.error);
    assert!(p.error.as_deref().unwrap().contains("SetArg coolant: \"off\""));
}
