//! Face sizes on solids, anchored by place: the CAD face nearest the point meshes at the size,
//! with the general mesher; a place off the part, or on an edge between two faces, says why not;
//! a revolved quarter says it sizes its refine face only.
use forge_fea_lang::mesh_control::{self, Control, Kind, Outcome};
use forge_fea_lang::solid;
use forge_math::Point3;
use std::{fs, path::PathBuf};

const POCKET: &str = include_str!("../../../examples/structural/general_solid/blind_pocket.fg");
const STUDY: &str = include_str!("../../../examples/structural/general_solid/blind_pocket_study.fg");

struct Dir(PathBuf);
impl Drop for Dir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn face_size(at: (f64, f64, f64), size: f64) -> Control {
    Control {
        kind: Kind::FaceSize { size },
        at: Point3::new(at.0, at.1, at.2),
    }
}

#[test]
fn a_face_size_meshes_its_face_finer_or_says_why_not() {
    let dir = Dir(forge_dirs::temp_dir().join(format!("forge-face-size-{}", forge_dirs::process_id())));
    fs::create_dir_all(&dir.0).unwrap();
    fs::write(dir.0.join("blind_pocket.fg"), POCKET).unwrap();
    let path = dir.0.join("study.fg");
    let base = solid::prepare(&path, STUDY).unwrap();

    // the pocket floor at 3 mm: more cells, the quality limit kept, and the replay is exact
    let text = mesh_control::append(STUDY, &face_size((6., 15., 8.), 3.)).unwrap();
    let sized = solid::prepare(&path, &text).unwrap();
    match &sized.domain.controls[0].outcome {
        Outcome::Applied(what) => assert!(what.contains("meshed at 3 mm"), "{what}"),
        Outcome::NotAttached(why) => panic!("{why}"),
    }
    assert!(sized.domain.mesh.cells.len() > base.domain.mesh.cells.len());
    assert!(sized.quality_issue.is_none());
    assert!(
        sized
            .report
            .contains("mesh control 1 face_size at (6, 15, 8): applied")
    );
    let again = solid::prepare(&path, &text).unwrap();
    assert_eq!(again.domain.mesh.points, sized.domain.mesh.points);
    assert_eq!(again.domain.mesh.cells, sized.domain.mesh.cells);

    // past size_mm it is capped and says so
    let capped = solid::prepare(
        &path,
        &mesh_control::append(STUDY, &face_size((6., 15., 8.), 20.)).unwrap(),
    )
    .unwrap();
    match &capped.domain.controls[0].outcome {
        Outcome::Applied(what) => assert!(what.contains("capped at size_mm 8"), "{what}"),
        Outcome::NotAttached(why) => panic!("{why}"),
    }

    // why not: off the part, and on the edge between the floor and a wall
    for (at, says) in [
        ((20., 40., 8.), "no CAD face within"),
        ((0., 0., 0.), "equally near"),
    ] {
        let view = solid::prepare(&path, &mesh_control::append(STUDY, &face_size(at, 3.)).unwrap()).unwrap();
        match &view.domain.controls[0].outcome {
            Outcome::NotAttached(why) => assert!(why.contains(says), "{at:?}: {why}"),
            Outcome::Applied(what) => panic!("{at:?} applied: {what}"),
        }
    }
}

#[test]
fn an_automatic_study_with_a_face_size_meshes_with_the_general_mesher() {
    let examples = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../examples/structural");
    let path = examples.join("bracket_pressure_study.fg");
    let text = fs::read_to_string(&path).unwrap();
    let base = solid::prepare(&path, &text).unwrap();
    assert!(
        !base.report.contains("mesher unstructured"),
        "the base study is swept"
    );
    // a face size on the face nearest the first mesh node: the study meshes unstructured
    let p = base.domain.mesh.points[0];
    let sized = solid::prepare(
        &path,
        &mesh_control::append(&text, &face_size((p.x, p.y, p.z), 2.)).unwrap(),
    );
    let view = sized.unwrap();
    assert!(view.report.contains("mesher unstructured"), "{}", view.report);
    assert_eq!(view.domain.controls.len(), 1);

    // a revolved quarter: refused with the reason
    let quarter = examples.join("pressure_cylinder_study.fg");
    let text = fs::read_to_string(&quarter).unwrap();
    let view = solid::prepare(
        &quarter,
        &mesh_control::append(&text, &face_size((0., 0., 0.), 1.)).unwrap(),
    )
    .unwrap();
    match &view.domain.controls[0].outcome {
        Outcome::NotAttached(why) => assert!(why.contains("revolved quarter"), "{why}"),
        Outcome::Applied(what) => panic!("a quarter applied a face size: {what}"),
    }
}
