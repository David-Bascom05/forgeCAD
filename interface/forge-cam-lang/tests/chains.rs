//! A contour along a chain of the part's own edges: `contour(op1, .., chain: chain(f, "EDGES"))`,
//! the edges named by the part's expression (`edges(of: boss)`, `'` for a quote) or by their
//! handles as picked or listed by `query`. One closed loop in one horizontal plane, its height the
//! contour's default bottom; certified as any contour (the path against the whole model).
mod common;
use common::{dir, doc};

fn run(body: &str) -> forge_cam_lang::Cam {
    forge_cam_lang::run(&doc(body), &dir())
}

const ROUGH: &str = "skim = facing(op1, tool: t1, to: 18, step: 1)\ntop = clear(op1, tool: t1, from: 18, to: 12, step: 3, stepover: 4)\n";

#[test]
fn a_contour_follows_the_bosss_base_edge() {
    // the flange's boss: a circle r = 20 meeting the plate's top at z = 12
    let cam = run(&format!(
        "{ROUGH}boss = contour(op1, tool: t1, side: \"outside\", from: 18, step: 3, chain: chain(f, \"edges(of: boss, between: (boss, plate))\"))\np = program(op1, post: \"fanuc\", number: 1)\n"
    ));
    assert!(cam.errors.is_empty(), "{:?}", cam.errors);
    let op = cam.ops.iter().find(|o| o.name == "boss").unwrap();
    assert_ne!(op.status, "refused", "{:?}", op.refusal);
    assert_eq!(cam.certification(), "full");
    // the tool's centre on the circle r = 20 + 5 (the 10 mm tool outside it)
    let t = cam.programs[0].text.as_deref().unwrap();
    assert!(
        t.contains("X25.") || t.contains("X-25.") || t.contains("Y25.") || t.contains("Y-25."),
        "{t}"
    );
}

#[test]
fn the_same_chain_by_handles() {
    let a = run(&format!(
        "{ROUGH}boss = contour(op1, tool: t1, from: 18, step: 3, chain: chain(f, \"edges(of: boss, between: (boss, plate))\"))\np = program(op1, post: \"fanuc\", number: 1)\n"
    ));
    // the handle `query edges circle` lists for that edge (r = 20 at z = 12)
    let h = handle_of("flange.fg", "circle r=20 len=125.664 axis +z at 0,0,12");
    let b = run(&format!(
        "{ROUGH}boss = contour(op1, tool: t1, from: 18, step: 3, chain: chain(f, \"{h}\"))\np = program(op1, post: \"fanuc\", number: 1)\n"
    ));
    assert!(b.errors.is_empty(), "{:?}", b.errors);
    assert_eq!(a.programs[0].text, b.programs[0].text);
}

/// The handle of the edge described as `desc` (as `query` describes it).
fn handle_of(file: &str, desc: &str) -> String {
    let src = std::fs::read_to_string(dir().join(file)).unwrap();
    let (run, _) = forge_lang::run(
        &src,
        forge_lang::Options {
            dir: Some(dir()),
            ..Default::default()
        },
        Default::default(),
    );
    let body = run.body.unwrap();
    let hs = forge_agent::select::handles(&body);
    for e in body.edge_ids() {
        let ent = forge_agent::select::Ent::Edge(e);
        if forge_agent::select::describe(&body, ent) == desc {
            return hs[&forge_agent::select::name(&body, ent)].clone();
        }
    }
    panic!("no edge {desc}")
}

#[test]
fn a_chain_that_is_not_one_closed_horizontal_loop_is_refused() {
    for (text, says) in [
        // every edge of the boss: two circles at two heights, and its seam
        ("edges(of: boss)", "one height"),
        ("faces(of: boss)", "is not edges"),
        ("@e000000000", "is not an edge of the part"),
        // the bolt holes. bottom edges: four loops
        ("edges(between: (plate.start, bolts))", "more than one loop"),
    ] {
        let cam = run(&format!(
            "{ROUGH}c = contour(op1, tool: t1, chain: chain(f, \"{text}\"))\n"
        ));
        assert!(
            cam.errors
                .iter()
                .any(|e| e.contains("chain(..)") && e.contains(says)),
            "{text}: {:?}",
            cam.errors
        );
    }
    let cam = run(&format!("{ROUGH}c = contour(op1, tool: t1, chain: 3)\n"));
    assert!(
        cam.errors.iter().any(|e| e.contains("`chain:` takes")),
        "{:?}",
        cam.errors
    );
}

#[test]
fn a_chain_in_a_setup_turned_over() {
    // the plate's bottom outline (z = 0 in the part), machined from the second setup, the part
    // turned over: there it is the top of the plate, at the part's height (18) from its top
    let cam = run(&format!(
        "{ROUGH}op2 = setup(f, machine: m, from: op1, stock: box(margin: (3, 3, 2), below: 3), origin: \"top-center\", tol: 0.01, at: (0, 0, -250))\nback = contour(op2, tool: t1, from: 18, to: 8, step: 5, chain: chain(f, \"edges(between: (plate.start, plate))\"))\n"
    ));
    assert!(cam.errors.is_empty(), "{:?}", cam.errors);
    let op = cam.ops.iter().find(|o| o.name == "back").unwrap();
    assert_ne!(op.status, "refused", "{:?}", op.refusal);
}

/// The op dialog's words for a picked chain: what it is once closed, what is missing while open.
#[test]
fn a_picked_chain_in_words() {
    let src = std::fs::read_to_string(dir().join("flange.fg")).unwrap();
    let h = handle_of("flange.fg", "circle r=20 len=125.664 axis +z at 0,0,12");
    assert_eq!(
        forge_cam_lang::chain_words(&src, &dir(), &h),
        (true, "1 edge \u{b7} closed loop at z = 12 mm".to_string())
    );
    // drawn where it was picked: the whole circle, r = 20 at z = 12
    let lines = forge_cam_lang::chain_lines(&src, &dir(), &h);
    assert_eq!(lines.len(), 1);
    assert_eq!(lines[0].len(), 65);
    for p in &lines[0] {
        assert!(
            ((p[0] * p[0] + p[1] * p[1]).sqrt() - 20.0).abs() < 1e-9 && p[2] == 12.0,
            "{p:?}"
        );
    }
    // one straight edge of the plate's top: open at both its ends
    let (run, _) = forge_lang::run(
        &src,
        forge_lang::Options {
            dir: Some(dir()),
            ..Default::default()
        },
        Default::default(),
    );
    let body = run.body.unwrap();
    let hs = forge_agent::select::handles(&body);
    let line = body
        .edge_ids()
        .find(|&e| {
            let ed = body.edge(e);
            let (a, b) = (body.vertex(ed.start).point, body.vertex(ed.end).point);
            matches!(ed.curve, forge_geom::curve::Curve::Line(_)) && a.z == 12.0 && b.z == 12.0
        })
        .expect("a straight edge of the plate's top");
    let lh = hs[&forge_agent::select::name(&body, forge_agent::select::Ent::Edge(line))].clone();
    let (closed, words) = forge_cam_lang::chain_words(&src, &dir(), &lh);
    assert!(!closed);
    assert!(
        words.starts_with("1 edge \u{b7} not a closed loop yet: open at ("),
        "{words}"
    );
    // an expression counts its edges only once joined
    let (closed, words) = forge_cam_lang::chain_words(&src, &dir(), "edges(of: boss)");
    assert!(!closed);
    assert!(
        words.starts_with("the chain \u{b7} its edges are not at one height"),
        "{words}"
    );
}
