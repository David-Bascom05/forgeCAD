//! The editor's CalculiX comparison against a real CalculiX, where one is installed: the blind
//! pocket's deck, run as a separate process, agrees with our solve to solver precision.
use std::fs;

const POCKET: &str = include_str!("../../../examples/structural/general_solid/blind_pocket.fg");
const STUDY: &str = include_str!("../../../examples/structural/general_solid/blind_pocket_study.fg");

#[test]
fn the_blind_pocket_agrees_with_calculix() {
    if forge_fea_lang::solid::calculix::program().is_none() {
        eprintln!("no CalculiX: skipped");
        return;
    }
    let dir = forge_dirs::temp_dir().join(format!("forge-fea-calculix-{}", forge_dirs::process_id()));
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("blind_pocket.fg"), POCKET).unwrap();
    let path = dir.join("study.fg");
    fs::write(&path, STUDY).unwrap();
    let p = forge_fea_lang::solid::prepare(&path, STUDY).unwrap();
    let ours = forge_fea_lang::solid::results::solve(&p.study, &p.domain).unwrap();
    let c =
        forge_fea_lang::solid::calculix::run(&p.study, &p.domain.mesh, p.domain.restraints.as_ref(), &ours)
            .unwrap();
    eprintln!("{c:?}");
    assert_eq!(c.nodes, p.domain.mesh.points.len());
    assert!(c.max_over_peak() < 1e-5 && c.relative_l2 < 1e-5, "{c:?}");
    assert!(
        (c.reaction - c.reaction_ccx).length() < 1e-4 * c.reaction.length().max(1.),
        "{c:?}"
    );
    let report =
        forge_fea_lang::solid::results::report("study.fg", &p.study, &p.domain.mesh, &ours, Some(&c));
    eprintln!("{report}");
    assert!(
        report.contains("## CalculiX") && report.contains("| Support reaction | (0, 0, 528.0) N |"),
        "{report}"
    );
    let _ = fs::remove_dir_all(&dir);
}
