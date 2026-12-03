//! The moves between ops are the program's too: each op's first rapid starts where the last
//! op's tool stopped, and is certified with the new tool. They once went unchecked (the reader
//! forgot the position at each op), and hub_turn's part-off came out of the bore mouth at
//! X26.376 Z2 and went straight to X68 Z-83, through the hub's wall, certified in full.
use forge_turn::post;
use std::path::Path;

fn dir() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/machined")
}

/// The hub's ops posted as planned, joined straight (no index point), certified on the text.
#[test]
fn the_hubs_ops_joined_straight_are_refused_where_the_link_crosses_the_part() {
    let d = dir();
    let src = std::fs::read_to_string(d.join("hub_turn.fg")).unwrap();
    let cam = forge_turn_lang::run(&src, &d);
    assert!(cam.ok, "{:?}", cam.errors);
    let (_, s) = &cam.setups()[0];
    let job: Vec<_> = cam.paths().iter().map(|p| p.2.clone()).collect();
    let dl = post::Dialect::get("fanuc-lathe").unwrap();
    let q = post::quantize(&job, 4, "prog", &dl).unwrap();
    let (text, motions) = post::round_trip(&q, &dl).unwrap();
    // the crossing itself, as it was posted
    assert!(
        text.contains("X26.376 Z2.\n") || text.contains("G00 X26.376 Z2."),
        "{text}"
    );
    let posted = post::posted_moves(&motions, &job, &dl);
    // every op's first move is there now: from where the last op left the tip
    for (i, p) in posted.iter().enumerate().skip(1) {
        assert!(p[0].2, "op {i}'s first move is its approach rapid");
    }
    let rep = forge_turn::ops::certify_fast(s, &job, Some(&posted)).unwrap();
    let cut = job
        .iter()
        .position(|o| o.tool.kind == forge_turn::insert::Kind::Part)
        .unwrap();
    assert!(
        rep.refusals
            .iter()
            .any(|r| r.op == cut && r.step == 0 && r.rule == "part"),
        "{:?}",
        rep.refusals
    );
}

#[test]
fn the_hub_certifies_through_its_index_point_one_axis_at_a_time() {
    let d = dir();
    let src = std::fs::read_to_string(d.join("hub_turn.fg")).unwrap();
    let cam = forge_turn_lang::run(&src, &d);
    assert!(cam.ok, "{:?} {:?}", cam.errors, cam.ops);
    assert_eq!(cam.certification(), "full");
    let text = cam.program_text().unwrap();
    // out of the thread with T8, across, and the blade in from the index point
    assert!(text.contains(" X70.\n"), "{text}");
    let i = text.find("(op 14").unwrap();
    let tail = &text[i..];
    assert!(tail.contains("G00 X68. Z3.") && tail.contains("Z-83."), "{tail}");
}

#[test]
fn an_index_point_whose_links_cross_the_part_is_refused() {
    let d = dir();
    let src = std::fs::read_to_string(d.join("hub_turn.fg")).unwrap();
    // an index plane behind the front: the links run across the hub at z = -40
    let bad = src.replace("index: (70, 3)", "index: (70, -40)");
    assert_ne!(bad, src);
    let cam = forge_turn_lang::run(&bad, &d);
    assert!(!cam.ok);
    assert_eq!(cam.certification(), "refused");
    assert!(cam.program_text().is_none());
}

#[test]
fn the_first_tool_comes_to_the_index_point_and_the_region_beyond_it_is_clear() {
    let d = dir();
    let src = std::fs::read_to_string(d.join("hub_turn.fg")).unwrap();
    let cam = forge_turn_lang::run(&src, &d);
    let t = cam.program_text().unwrap();
    // from the home: to the index point first, then across and in
    let first = t.lines().find(|l| l.contains("G00")).unwrap();
    assert!(first.ends_with("G00 X70. Z3."), "{t}");
    // an index point inside the bar's radius and behind its front: the tools between it and the
    // home would sweep the bar's front corner; refused before anything is posted
    let bad = src.replace("index: (70, 3)", "index: (40, 0.5)");
    let cam = forge_turn_lang::run(&bad, &d);
    assert!(!cam.ok && cam.program_text().is_none());
    assert!(
        cam.errors
            .iter()
            .any(|e| e.contains("IndexNotClear") && e.contains("SetArg index")),
        "{:?}",
        cam.errors
    );
}
