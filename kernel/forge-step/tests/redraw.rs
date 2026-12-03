//! A body drawn again after its first drawing (faces whose coarsened intersection curves take
//! their old samples again: `forge_mesh::tessellate`) draws only the faces that changes and takes
//! the others from the first drawing: the mesh must be the one drawing every face again gives,
//! bit for bit (positions, triangles and their order, faces, unsettled faces, edges), and so must
//! a failure be.
use forge_mesh::tessellate::{faces_taken_again, tessellate_tolerant_whole};
use forge_mesh::tessellate_tolerant;
use forge_step::{Limits, Solid, import};

/// One test at a time: the count of faces taken again is the process's.
static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[test]
fn a_drawing_again_takes_faces_as_drawing_them_again_gives() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let dir = format!("{}/tests/data/haas", env!("CARGO_MANIFEST_DIR"));
    let mut names: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .filter(|n| n.ends_with(".step"))
        .collect();
    names.sort();
    let (mut taken, mut here_taken) = (0, 0);
    for name in names {
        let imp = import(
            &std::fs::read(format!("{dir}/{name}")).unwrap(),
            &Limits::default(),
        )
        .unwrap();
        for s in &imp.solids {
            let q = Solid::display_quality(&s.body);
            let before = faces_taken_again();
            let partial = tessellate_tolerant(&s.body, &q);
            let n = faces_taken_again() - before;
            let whole = tessellate_tolerant_whole(&s.body, &q);
            assert_eq!(
                faces_taken_again() - before,
                n,
                "{name}: the whole drawing took a face"
            );
            eprintln!(
                "{name} #{}: {} faces, {n} taken again",
                s.entity,
                s.body.faces.len()
            );
            assert!(
                partial == whole,
                "{name} #{}: drawn again in part, not as whole",
                s.entity
            );
            taken += n;
            // as a body made here (faces one by one, crossings an error): the same
            let mut here = s.body.clone();
            here.from_file = false;
            let before = faces_taken_again();
            let partial = tessellate_tolerant(&here, &q);
            let n = faces_taken_again() - before;
            assert!(
                partial == tessellate_tolerant_whole(&here, &q),
                "{name} #{} made here",
                s.entity
            );
            eprintln!(
                "  made here: {n} taken again, {}",
                if partial.is_ok() { "drawn" } else { "refused" }
            );
            here_taken += n;
        }
    }
    assert!(here_taken > 0, "no face of a body made here taken again");
    // some body here is drawn again, most of its faces taken
    assert!(taken > 0, "no face taken again");
}

/// Under any budget, a drawing again in part spends what a whole one would, and runs out where it
/// would: the same mesh or the same failure, and the same left after. (Where the first drawing
/// runs out, the last draws again from it: its faces before the failure taken.)
#[test]
fn a_drawing_again_spends_as_drawing_it_whole() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let dir = format!("{}/tests/data/haas", env!("CARGO_MANIFEST_DIR"));
    let imp = import(
        &std::fs::read(format!("{dir}/sliver_sphere_309faces.step")).unwrap(),
        &Limits::default(),
    )
    .unwrap();
    let body = &imp.solids[0].body;
    let q = Solid::display_quality(body);
    let spent = {
        let _b = forge_geom::budget::scoped(u64::MAX / 2);
        tessellate_tolerant(body, &q).unwrap();
        u64::MAX / 2 - forge_geom::budget::left()
    };
    let (mut failed, mut taken) = (0, 0);
    for k in 1..=40u64 {
        let most = spent * k / 32;
        let before = faces_taken_again();
        let partial = {
            let _b = forge_geom::budget::scoped(most);
            (tessellate_tolerant(body, &q), forge_geom::budget::left())
        };
        taken += faces_taken_again() - before;
        let whole = {
            let _b = forge_geom::budget::scoped(most);
            (tessellate_tolerant_whole(body, &q), forge_geom::budget::left())
        };
        assert!(
            partial == whole,
            "{most} of {spent}: drawn again in part, not as whole"
        );
        failed += partial.0.is_err() as u32;
    }
    eprintln!("{spent} spent; {failed} of 40 budgets ran out, {taken} faces taken again");
    assert!(failed > 0 && failed < 40 && taken > 0);
}
