//! Freeform finishing (research/cam/gaps-plan.md 1c): a part whose walls are the kernel's
//! procedural surfaces (examples/machined/loft_core.fg, a loft's ruled walls), each lowered as a
//! patch. The example's parallel finish is certified; a line dropped onto the walls is certified
//! as made and refused 0.05 mm lower (more than the tolerance into the part).
use std::path::Path;

fn dir() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/machined")
}

#[test]
fn a_parallel_finish_over_a_lofted_wall_is_certified() {
    // the example's finish over a part of the loft's -y wall (examples/machined/loft_core_cam.fg
    // finishes more of it, in the release gate)
    let src = std::fs::read_to_string(dir().join("loft_core_cam.fg"))
        .unwrap()
        .replace(
            "stepover: 4, area: (-20, -12, 20, 12)",
            "stepover: 2, area: (-3, -19, 3, -13)",
        );
    let cam = forge_cam_lang::run(&src, &dir());
    assert!(cam.errors.is_empty(), "{:?}", cam.errors);
    let fin = cam.ops.iter().find(|o| o.name == "fin").unwrap();
    assert_eq!(fin.status, "built", "{:?}", fin.refusal);
    assert!(fin.moves > 10, "{}", fin.moves);
    assert!(cam.certification().starts_with("full"), "{}", cam.certification());
}

#[test]
fn a_path_into_a_lofted_wall_is_refused() {
    use forge_cam::ops::{OpPath, PMove, Phase, ToolUse};
    let src = std::fs::read_to_string(dir().join("loft_core.fg")).unwrap();
    let (run, _) = forge_lang::run(&src, forge_lang::Options::default(), Default::default());
    let (faces, _) = forge_cam::lower3d::lower_surfacing(&run.body.unwrap()).unwrap();
    assert!(
        faces.iter().filter(|f| f.patch.is_some()).count() >= 4,
        "the loft's walls as patches"
    );
    let lib = forge_tooling::Library::builtin_shared();
    let t = lib.tools.iter().find(|t| t.id == "ball-6").unwrap().clone();
    let shape = t.shape(40.0, None).unwrap();
    let cutter = shape
        .bodies
        .iter()
        .find(|b| b.part == forge_cam_geom::tool::Part::Cutter)
        .unwrap()
        .clone();
    let tol = 0.01;
    let sf = forge_cam::surf::Surfacer::new(&faces, &cutter, 0.0, tol, 8.0).unwrap();
    // up the loft's -y wall, along x = 4
    let pts = sf.drop_polyline(&[[4.0, -16.0], [4.0, -13.5]], 0.5).unwrap();
    assert!(pts.iter().any(|p| p[2] > 11.0), "the line climbs the wall");
    let tool = ToolUse {
        t: 2,
        tool: t,
        holder: None,
        stickout: 40.0,
        shape,
        probe: false,
    };
    let path = |dz: f64| OpPath {
        tool: 0,
        start: [pts[0][0], pts[0][1], pts[0][2] + dz],
        moves: pts[1..]
            .iter()
            .map(|p| PMove::Line {
                to: [p[0], p[1], p[2] + dz],
                f: 1000.0,
                phase: Phase::Cut,
            })
            .collect(),
        rpm: 8000.0,
        coolant: forge_post::Coolant::Off,
    };
    let none: Vec<forge_cam_geom::check::Face> = vec![];
    let made = forge_cam::ops::certify_with(
        &path(0.0),
        &tool,
        &faces,
        &[(0, none.clone())],
        &[],
        0.0,
        tol,
        1.0,
        true,
    );
    assert!(made.clear, "{:?}", made.checks.iter().take(3).collect::<Vec<_>>());
    let into = forge_cam::ops::certify_with(
        &path(-0.05),
        &tool,
        &faces,
        &[(0, none)],
        &[],
        0.0,
        tol,
        1.0,
        true,
    );
    assert!(!into.clear, "0.05 mm into the wall must not be certified");
    assert!(
        into.checks.iter().any(|c| c.rule == "gouge"),
        "{:?}",
        into.checks.iter().take(3).collect::<Vec<_>>()
    );
}
