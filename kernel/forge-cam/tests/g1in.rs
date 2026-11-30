//! G1in's runtime half (verify/forge-cam Spec.lean, core_disjoint_of_frontier): the face checks at
//! −tol bound a gouge by tol only when the cutter's tol-core is connected, which a rising-side
//! cutter has when it is wider than the tolerance. A cutter no wider is refused before any check.
use forge_cam::ops::{self, OpPath, PMove, Phase, Stock, ToolUse};
use forge_tooling::Library;

fn tool(id: &str) -> ToolUse {
    let t = Library::builtin().tool(id).unwrap().clone();
    let shape = t.shape(30.0, None).unwrap();
    ToolUse {
        t: 1,
        tool: t,
        holder: None,
        stickout: 30.0,
        shape,
        probe: false,
    }
}

#[test]
fn a_cutter_no_wider_than_the_tolerance_is_refused() {
    let p = OpPath {
        tool: 0,
        start: [0.0, 0.0, 30.0],
        moves: vec![PMove::Line {
            to: [10.0, 0.0, 30.0],
            f: 600.0,
            phase: Phase::Cut,
        }],
        rpm: 1000.0,
        coolant: forge_post::Coolant::Off,
    };
    let part = Stock {
        min: [-5.0, -5.0, 0.0],
        max: [5.0, 5.0, 5.0],
    }
    .faces();
    let t = tool("flat-3");
    // radius 1.5: a tolerance of 1.5 is refused, 1.49 is checked (and clear, far above the part)
    let s = ops::certify_with(&p, &t, &part, &[(0, vec![])], &[], 0.0, 1.5, 0.1, false);
    assert!(!s.clear && s.checks[0].rule == "bad_limit", "{:?}", s.checks);
    let s = ops::certify_with(&p, &t, &part, &[(0, vec![])], &[], 0.0, 1.49, 0.1, false);
    assert!(s.clear, "{:?}", s.checks);
}
