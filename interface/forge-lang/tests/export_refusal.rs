//! The export rule (research/kernel-audit/export-integrity.md) in forge-lang's own exporters: a
//! run with an error, or whose part is not a valid solid, is refused by `export::refusal` and by
//! every byte producer built on it (`meshfile::export`, `export::step`); the build's report says
//! the invalid part failed (`ok: false`, `valid: false`) up front. An invalid result the kernel
//! cannot make on purpose is made here by hand: a valid run's measure given a check problem, or
//! its body a face taken away.

use forge_lang::export::{self, Refusal};
use forge_lang::{Options, Run, meshfile, report};

const BLOCK: &str = "shared w = 20\nsketch plan(on: xy) {\n  o = rect(corner: (0, 0), size: (w, w))\n}\nbase = extrude(plan, w)\n";

fn built(src: &str) -> Run {
    forge_lang::run(src, Options::default(), Default::default()).0
}

fn mesh(run: &Run) -> Result<meshfile::Exported, String> {
    meshfile::export(run, "p", None, &meshfile::Options::new(meshfile::Format::Stl))
}

#[test]
fn a_valid_run_exports() {
    let run = built(BLOCK);
    assert!(run.succeeded());
    assert!(export::refusal(&run).is_none());
    assert!(mesh(&run).is_ok());
    assert!(export::step(&run, "p").is_ok());
}

#[test]
fn a_failed_feature_is_refused_by_name_with_the_builds_fixes() {
    // a round bigger than the block: the kernel refuses it, the fit finds the largest that builds
    let src = format!("{BLOCK}param round.r = 50\nround = fillet(edges(of: base), r)\n");
    let (run, _) = forge_lang::run(
        &src,
        Options {
            fit_sizes: true,
            ..Options::default()
        },
        Default::default(),
    );
    assert!(!run.ok());
    let r = export::refusal(&run).expect("refused");
    let Refusal::BuildFailed { feature, .. } = &r else {
        panic!("{r:?}")
    };
    assert_eq!(feature.as_deref(), Some("round"));
    assert!(!r.fixes().is_empty(), "the build's SetParam fix carried: {r:?}");
    let j = r.json(&src);
    assert_eq!(j.get("kind").and_then(|k| k.str()), Some("ExportRefused"));
    assert!(mesh(&run).err().expect("refused").contains("round failed"));
    assert!(export::step(&run, "p").is_err());
}

#[test]
fn a_part_with_check_problems_is_refused_and_its_build_fails() {
    let mut run = built(BLOCK);
    let m = run.measure.as_mut().expect("measured");
    m.problems = 1;
    m.invalid = vec![forge_lang::validity::Invalid {
        body: "base".into(),
        kind: "EdgeDegenerate",
        reason: "an edge has no length".into(),
        at: vec![],
    }];
    assert!(run.ok() && !run.valid() && !run.succeeded());
    let r = export::refusal(&run).expect("refused");
    assert_eq!(r.kind(), "InvalidSolid");
    assert!(r.text().contains("EdgeDegenerate"), "{}", r.text());
    assert!(mesh(&run).is_err());
    assert!(export::step(&run, "p").is_err());
    let j = report::json(&run, BLOCK);
    assert_eq!(j.get("ok"), Some(&forge_agent::json::Json::Bool(false)));
    assert_eq!(j.get("valid"), Some(&forge_agent::json::Json::Bool(false)));
    assert!(report::text(&run, BLOCK).contains("FAILED (the part is not a valid solid)"));
}

#[test]
fn an_unmeasured_body_is_checked_itself() {
    let mut run = built(BLOCK);
    run.measure = None;
    assert!(run.valid(), "the block's own check passes");
    let body = run.body.as_mut().expect("built");
    body.kill_face(forge_topo::FaceId(0));
    assert!(!run.valid());
    assert_eq!(export::refusal(&run).map(|r| r.kind()), Some("InvalidSolid"));
    assert!(mesh(&run).is_err());
    assert!(export::step(&run, "p").is_err());
}
