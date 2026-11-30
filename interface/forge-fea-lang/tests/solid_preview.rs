use forge_fea::Mesh;
use forge_fea_lang::{solid, solid_edit};
use forge_lang::deps;
use std::{
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
};

const BRACKET: &str = include_str!("../../../examples/machined/bracket.fg");
const STUDY: &str = include_str!("../../../examples/machined/bracket_fea.fg");
const PRESSURE: &str = include_str!("../../../examples/structural/bracket_pressure_study.fg");

struct Fixture(PathBuf);
impl Fixture {
    fn new(tag: &str) -> Self {
        let dir =
            forge_dirs::temp_dir().join(format!("forge-solid-review-{tag}-{}", forge_dirs::process_id()));
        fs::create_dir(&dir).unwrap();
        fs::write(dir.join("bracket.fg"), BRACKET).unwrap();
        Self(dir)
    }
    fn path(&self) -> PathBuf {
        self.0.join("unsaved.fg")
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

// Word-wise FNV on every coordinate bit pattern and connectivity ID in VTK order.
// Goldens come from the CLI's original, independent --vtk path at 01320ca7e.
fn shape(mesh: &Mesh) -> (usize, usize, u64) {
    let mut hash = 0xcbf29ce484222325u64;
    for word in mesh
        .points
        .iter()
        .flat_map(|p| [p.x, p.y, p.z].map(f64::to_bits))
        .chain(mesh.cells.iter().flatten().map(|&n| n as u64))
    {
        hash = (hash ^ word).wrapping_mul(0x100000001b3);
    }
    (mesh.points.len(), mesh.cells.len(), hash)
}

#[test]
fn bracket_sizing_and_tied_quarter_match_the_original_solver_meshes() {
    let f = Fixture::new("sizing");
    let original = solid::prepare(&f.path(), STUDY).unwrap();
    assert_eq!(shape(&original.domain.mesh), (2115, 1146, 0x29308fcca4c5ff1f));
    let edited = solid::set_size(STUDY, "local_mm", 2.5).unwrap();
    let resized = solid::prepare(&f.path(), &edited).unwrap();
    assert_eq!(shape(&resized.domain.mesh), (1750, 936, 0x7ea55a78071c5593));
    assert_ne!(resized.signature(), original.signature());

    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/structural/vm25");
    let path = dir.join("internal_pressure.fg");
    let tied = solid::prepare(&path, &fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(shape(&tied.domain.mesh), (2405, 1296, 0x82692fcd16730acb));
    let (free, tied_z) = tied.domain.restraints.as_ref().unwrap();
    assert_eq!(free.len(), tied.domain.mesh.points.len());
    assert!(!tied_z.is_empty());
    assert_loads_outward(&tied.domain.mesh, &tied.inspection);
}

fn corners(face: &[usize; 6]) -> [usize; 3] {
    let mut key = [face[0], face[1], face[2]];
    key.sort_unstable();
    key
}

fn assert_loads_outward(mesh: &Mesh, inspected: &forge_fea::TetInspection) {
    assert!(!mesh.loaded.is_empty());
    for face in &mesh.loaded {
        let hit = inspected
            .boundary
            .binary_search_by_key(&corners(face), |f| corners(&f.nodes))
            .unwrap();
        let outer = inspected.boundary[hit].nodes;
        let start = outer[..3].iter().position(|&n| n == face[0]).unwrap();
        assert_eq!(face[1], outer[(start + 1) % 3]);
    }
}

#[test]
fn selected_pressure_cell_split_preserves_all_external_faces_loads_and_supports() {
    let f = Fixture::new("pressure");
    let study = PRESSURE.replace("../machined/bracket.fg", "bracket.fg");
    let original = solid::prepare(&f.path(), &study).unwrap();
    let mesh = &original.domain.mesh;
    assert_loads_outward(mesh, &original.inspection);
    let loaded = mesh.loaded.iter().map(corners).collect::<BTreeSet<_>>();
    let cell = original
        .inspection
        .boundary
        .iter()
        .find(|f| loaded.contains(&corners(&f.nodes)))
        .unwrap()
        .cell;
    let edited = solid_edit::append_split(&study, mesh, cell).unwrap();
    let revised = solid::prepare(&f.path(), &edited).unwrap();
    let after = &revised.domain.mesh;
    assert_eq!(&after.points[..mesh.points.len()], mesh.points.as_slice());
    assert_eq!(after.points.len(), mesh.points.len() + 5);
    assert_eq!(after.cells.len(), mesh.cells.len() + 3);
    assert_ne!(after.cells[cell], mesh.cells[cell]);
    for (i, &tet) in mesh.cells.iter().enumerate() {
        if i != cell {
            assert_eq!(after.cells[i], tet);
        }
    }
    assert_eq!(after.fixed, mesh.fixed);
    assert_eq!(after.loaded, mesh.loaded);
    assert_loads_outward(after, &revised.inspection);
    let faces = |inspect: &forge_fea::TetInspection| {
        inspect.boundary.iter().map(|f| f.nodes).collect::<BTreeSet<_>>()
    };
    assert_eq!(faces(&original.inspection), faces(&revised.inspection));
    assert_eq!(
        original.inspection.loaded_area.to_bits(),
        revised.inspection.loaded_area.to_bits()
    );
    assert!((original.inspection.volume - revised.inspection.volume).abs() < 1e-8);
    let second = solid_edit::append_split(&edited, after, cell).unwrap();
    let twice = solid::prepare(&f.path(), &second).unwrap();
    assert_eq!(twice.domain.mesh.cells.len(), mesh.cells.len() + 6);
    assert_eq!(twice.domain.mesh.loaded, mesh.loaded);

    // a remesh no longer fails the study: the split reattaches by place or says why not
    let remeshed = solid::set_size(&edited, "local_mm", 2.5).unwrap();
    let resized = solid::prepare(&f.path(), &remeshed).unwrap();
    assert_eq!(resized.domain.controls.len(), 1);
    assert!(
        resized.report.contains("mesh control 1 split at"),
        "{}",
        resized.report
    );
    assert_eq!(
        solid::prepare(&f.path(), &edited).unwrap().signature(),
        revised.signature()
    );
}

#[test]
fn rejected_quality_and_wrong_placed_body_retain_a_locatable_bracket() {
    let f = Fixture::new("guards");
    let path = f.path();
    let cad = f.0.join("bracket.fg");
    let watch = deps::watch();
    let good = solid::prepare(&path, STUDY).unwrap();
    assert_eq!(watch.done(), good.dependencies);
    assert!(good.dependencies.current());
    let worst = good.inspection.worst_cell;
    let minimum = good.inspection.cells[worst].mean_ratio;
    assert!(minimum > 0. && minimum < 1.);
    let accepted = solid::prepare(&path, &format!("{STUDY}\nmin_quality = {minimum}\n")).unwrap();
    assert!(accepted.quality_issue.is_none());
    let limit = f64::from_bits(minimum.to_bits() + 1);
    let rejected = solid::prepare(&path, &format!("{STUDY}\nmin_quality = {limit}\n")).unwrap();
    let issue = rejected
        .quality_issue
        .as_ref()
        .expect("next representable threshold should fail");
    assert_eq!(rejected.inspection.worst_cell, worst);
    assert!(issue.contains(&(worst + 1).to_string()), "{issue}");
    assert_eq!(shape(&rejected.domain.mesh), shape(&good.domain.mesh));
    let volume_rejected =
        solid::prepare(&path, &format!("{STUDY}\nmax_relative_volume_error = 0\n")).unwrap();
    assert!(
        volume_rejected
            .quality_issue
            .as_ref()
            .is_some_and(|issue| issue.contains("volume"))
    );
    assert_eq!(shape(&volume_rejected.domain.mesh), shape(&good.domain.mesh));

    let changed = BRACKET.replace("shared L = 70", "shared L = 72");
    let wrong = forge_lang::run(&changed, Default::default(), Default::default()).0;
    assert!(wrong.ok());
    let error = solid::prepare_bound(&path, STUDY, Some(wrong.body.as_ref().unwrap()))
        .err()
        .unwrap();
    assert!(error.contains("placed assembly body differs"), "{error}");
    fs::write(&cad, changed).unwrap();
    assert!(!good.dependencies.current());
    let revised = solid::prepare(&path, STUDY).unwrap();
    assert_ne!(shape(&revised.domain.mesh), shape(&good.domain.mesh));
    fs::remove_file(&cad).unwrap();
    let missing = deps::watch();
    assert!(solid::prepare(&path, STUDY).is_err());
    let missing = missing.done();
    assert!(!revised.dependencies.current());
    assert!(missing.current());
    fs::write(&cad, BRACKET).unwrap();
    assert!(!missing.current());
    assert_eq!(
        solid::prepare(&path, STUDY).unwrap().signature(),
        good.signature()
    );
}

#[test]
fn a_reversed_bore_facet_refuses_pressure_even_when_its_area_matches() {
    let f = Fixture::new("winding");
    let study = PRESSURE.replace("../machined/bracket.fg", "bracket.fg");
    let mut bracket = solid::prepare(&f.path(), &study).unwrap();
    assert!(bracket.quality_issue.is_none());
    let [a, b, c, ab, bc, ca] = bracket.domain.mesh.loaded[0];
    bracket.domain.mesh.loaded[0] = [a, c, b, ca, bc, ab];
    let changed = forge_fea::inspect_tets(&bracket.domain.mesh).unwrap();
    assert_eq!(changed.reversed_load_faces, 1);
    assert!((changed.loaded_area - bracket.inspection.loaded_area).abs() < 1e-10);
    let issue = solid::quality_issue(&bracket.study, &bracket.domain, &changed).unwrap();
    assert!(issue.contains("outward"), "{issue}");
}

#[test]
fn named_bracket_cases_rebind_the_force_and_pressure_faces_exactly() {
    let f = Fixture::new("cases");
    let pressure = PRESSURE.replace("../machined/bracket.fg", "bracket.fg");
    let mut named = STUDY
        .lines()
        .filter(|s| !s.starts_with("force_n") && !s.starts_with("loaded"))
        .collect::<Vec<_>>()
        .join("\n");
    named.push_str("\nsolid_cases = {bearing: {loaded: \"bore_h.wall\", pressure_mpa: 10}, pull: {loaded: \"plate.side(plan.outline[1])\", force_n: (1000, 0, 0)}}\nactive_case = \"bearing\" # retain this comment\n");
    for (active, single) in [("pull", STUDY), ("bearing", pressure.as_str())] {
        let source = solid::set_active_case(&named, active).unwrap();
        assert!(source.contains("# retain this comment"));
        assert_eq!(solid::set_active_case(&source, active).unwrap(), source);
        let current = solid::prepare(&f.path(), &source).unwrap();
        let legacy = solid::prepare(&f.path(), single).unwrap();
        assert!(current.quality_issue.is_none());
        assert_eq!(current.study.active_case.as_deref(), Some(active));
        assert_eq!(current.study.loaded, legacy.study.loaded);
        assert_eq!(current.study.pressure, legacy.study.pressure);
        assert_eq!(current.study.force, legacy.study.force);
        assert_eq!(current.domain.mesh.fixed, legacy.domain.mesh.fixed);
        assert_eq!(current.domain.mesh.loaded, legacy.domain.mesh.loaded);
        assert_eq!(shape(&current.domain.mesh), shape(&legacy.domain.mesh));
        // The named snapshot includes the authored case identity as well as the mesh.
        assert_ne!(current.signature(), legacy.signature());
    }
    assert!(solid::set_active_case(&named, "missing").is_err());
    let invalid = named.replace("pressure_mpa: 10", "force_n: (1,0,0), pressure_mpa: 10");
    assert!(solid::prepare(&f.path(), &invalid).is_err());
}
