//! An op's own coolant (`coolant:` on any milling op): over the program's (`program(..,
//! coolant:)`) and the path's own; checked against the setup's machine; posted at the op's tool
//! start and read back like any coolant code.
mod common;
use common::{dir, doc};

fn coolants(text: &str) -> Vec<&str> {
    text.lines()
        .filter_map(|l| {
            ["M07", "M08", "M09"]
                .into_iter()
                .find(|c| l.split_whitespace().any(|w| w == *c))
        })
        .collect()
}

fn run(body: &str) -> forge_cam_lang::Cam {
    forge_cam_lang::run(&doc(body), &dir())
}

#[test]
fn an_ops_coolant_is_over_the_programs() {
    // skim mists, prof floods by default, the program says nothing
    let cam = run(
        "skim = facing(op1, tool: t1, to: 18, step: 1, coolant: \"mist\")\nprof = contour(op1, tool: t1, side: \"outside\", from: 18, to: -0.5, step: 4)\np = program(op1, post: \"fanuc\", number: 1)\n",
    );
    assert!(cam.errors.is_empty(), "{:?}", cam.errors);
    assert_eq!(cam.certification(), "full");
    let t = cam.programs[0].text.as_deref().unwrap();
    let c = coolants(t);
    assert_eq!(c.first(), Some(&"M07"), "{c:?}");
    assert!(c.contains(&"M08"), "{c:?}");
    // the program's coolant applies where the op has none, the op's where it has one
    let cam = run(
        "skim = facing(op1, tool: t1, to: 18, step: 1, coolant: \"flood\")\nprof = contour(op1, tool: t1, side: \"outside\", from: 18, to: -0.5, step: 4)\np = program(op1, post: \"fanuc\", number: 1, coolant: \"mist\")\n",
    );
    let c = coolants(cam.programs[0].text.as_deref().unwrap());
    assert_eq!(c.first(), Some(&"M08"), "{c:?}");
    assert!(c.contains(&"M07"), "{c:?}");
    // off: the op runs dry
    let cam = run(
        "skim = facing(op1, tool: t1, to: 18, step: 1, coolant: \"off\")\np = program(op1, post: \"fanuc\", number: 1)\n",
    );
    let c = coolants(cam.programs[0].text.as_deref().unwrap());
    assert!(!c.contains(&"M08") && !c.contains(&"M07"), "{c:?}");
}

#[test]
fn a_coolant_the_machine_lacks_or_no_coolant_is_refused() {
    let cam = run("skim = facing(op1, tool: t1, to: 18, step: 1, coolant: \"through\")\n");
    assert!(
        cam.errors.iter().any(|e| e.contains("has no through coolant")),
        "{:?}",
        cam.errors
    );
    let cam = run("skim = facing(op1, tool: t1, to: 18, step: 1, coolant: \"lots\")\n");
    assert!(
        cam.errors
            .iter()
            .any(|e| e.contains("coolant: \"flood\", \"mist\", \"through\" or \"off\"")),
        "{:?}",
        cam.errors
    );
}
