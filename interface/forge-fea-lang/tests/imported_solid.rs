use forge_fea_lang::solid;
use forge_math::{Vec3, dmath};
use std::{fs, path::PathBuf};

const FORCE: &str = include_str!("../../../examples/structural/imported_plate/solid_force.fg");
const PRESSURE: &str = include_str!("../../../examples/structural/imported_plate/solid_pressure.fg");
const WRAPPER: &str = include_str!("../../../examples/structural/imported_plate/imported.fg");
const STEP: &str = include_str!("../../../examples/structural/imported_plate/plate.step");

struct Project(PathBuf);

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn imported_step_tets_carry_force_and_pressure_and_follow_exact_bore_revisions() {
    let project = Project(
        forge_dirs::temp_dir().join(format!("forge-fea-imported-solid-{}", forge_dirs::process_id())),
    );
    fs::create_dir_all(&project.0).unwrap();
    fs::write(project.0.join("imported.fg"), WRAPPER).unwrap();
    let step = project.0.join("plate.step");
    fs::write(&step, STEP).unwrap();
    let study = project.0.join("study.fg");

    let force = solid::prepare(&study, FORCE).unwrap();
    assert!(force.quality_issue.is_none(), "{}", force.report);
    assert!(
        force
            .report
            .contains("loaded side(1,0,0): 1 face(s), 108.000000 mm2")
    );
    let expected = (64. * 36. - 16. * dmath::PI) * 3.;
    assert!((force.domain.cad_volume - expected).abs() < 1e-8);
    assert!((force.inspection.volume / expected - 1.).abs() < 0.003);
    let pull = forge_fea::solve(
        &force.domain.mesh,
        force.study.e,
        force.study.nu,
        force.study.force,
    )
    .unwrap();
    assert!((pull.reaction + Vec3::X * 120.).length() < 1e-7);
    assert!(pull.mean_loaded_u.x > 0.);

    let pressure = solid::prepare(&study, PRESSURE).unwrap();
    assert!(pressure.quality_issue.is_none(), "{}", pressure.report);
    assert!((pressure.domain.loaded_area - 24. * dmath::PI).abs() < 1e-8);
    let mesh = &pressure.domain.mesh;
    let mut free = vec![7; mesh.points.len()];
    for &node in &mesh.fixed {
        free[node] = 0;
    }
    let field =
        forge_fea::solve_pressure(mesh, pressure.study.e, pressure.study.nu, &free, 12., &[]).unwrap();
    assert!(field.reaction.length() < 1e-7);
    assert!(field.mean_inward_mm > 0.);

    // Move the exact walls, both closed rims and their cylindrical seam.
    let moved = STEP
        .replace("(29.,6.,", "(29.,9.,")
        .replace("(33.,6.,", "(33.,9.,");
    assert_eq!(moved.len(), STEP.len());
    assert_ne!(moved, STEP);
    fs::write(&step, moved).unwrap();
    assert!(!pressure.dependencies.current());
    let stale = solid::prepare(&study, PRESSURE).err().unwrap();
    assert!(stale.contains("bore(29,6,1.5)"), "{stale}");
    let rebound = solid::prepare(&study, &PRESSURE.replace("29,6,1.5", "29,9,1.5")).unwrap();
    assert!(rebound.quality_issue.is_none(), "{}", rebound.report);
    assert!((pressure.domain.loaded_area - rebound.domain.loaded_area).abs() < 1e-8);
    assert_ne!(pressure.signature(), rebound.signature());
}

#[test]
fn curved_caps_use_outward_pressure_and_bore_or_cap_clamps() {
    let folder = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../examples/structural/imported_plate");
    let cad_area = 64. * 36. - 16. * dmath::PI;
    for name in ["solid_cap_pressure.fg", "solid_cap_authored.fg"] {
        let path = folder.join(name);
        let source = fs::read_to_string(&path).unwrap();
        let cap = solid::prepare(&path, &source).unwrap();
        assert!(cap.quality_issue.is_none(), "{}", cap.report);
        assert!((cap.domain.loaded_area - cad_area).abs() < 1e-8);
        assert!((cap.inspection.loaded_area / cad_area - 1.).abs() < 1e-3);
        assert_eq!(cap.inspection.reversed_load_faces, 0);
        let mesh = &cap.domain.mesh;
        let mut free = vec![7; mesh.points.len()];
        for &node in &mesh.fixed {
            free[node] = 0;
        }
        if name == "solid_cap_pressure.fg" {
            assert!(mesh.fixed.iter().all(|&i| {
                let p = mesh.points[i];
                (forge_math::Vec2::new(p.x - 29., p.y - 6.).length() - 4.).abs() < 1e-8
            }));
        } else {
            assert!(mesh.fixed.iter().all(|&i| mesh.points[i].z.abs() < 1e-8));
        }
        assert!(
            mesh.loaded
                .iter()
                .flatten()
                .all(|&i| (mesh.points[i].z - 3.).abs() < 1e-8)
        );
        let field = forge_fea::solve_pressure(mesh, cap.study.e, cap.study.nu, &free, 4., &[]).unwrap();
        assert!((field.reaction - Vec3::Z * (4. * field.loaded_area)).length() < 1e-6);
        assert!(field.mean_inward_mm > 0.);
        let force = source.replace("pressure_mpa = 4", "force_n = (0,0,-4)");
        let cap = solid::prepare(&path, &force).unwrap();
        assert!(cap.quality_issue.is_none(), "{}", cap.report);
        let field = forge_fea::solve(&cap.domain.mesh, cap.study.e, cap.study.nu, cap.study.force).unwrap();
        assert!((field.reaction - Vec3::Z * 4.).length() < 1e-7);
        assert!((field.loaded_area - cad_area).abs() < 1e-3 * cad_area);
    }
}
