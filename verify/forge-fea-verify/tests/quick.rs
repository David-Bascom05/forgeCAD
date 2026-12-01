//! Every verification case on its quick mesh, as an ordinary test. The reporting meshes run in
//! the verification workflow (`forge-fea-verify --out DIR`).

#[test]
fn every_case_passes_on_its_quick_mesh() {
    let mut failed = Vec::new();
    for case in forge_fea_verify::cases::all(true) {
        match case {
            Ok(c) => {
                for k in c.checks.iter().filter(|k| !k.pass()) {
                    failed.push(format!(
                        "{}: {} = {:e}, target {:e}",
                        c.name, k.quantity, k.value, k.target
                    ));
                }
            }
            Err(e) => failed.push(e),
        }
    }
    assert!(failed.is_empty(), "{}", failed.join("\n"));
}

#[test]
fn decks_name_every_node_and_condition() {
    let case = forge_fea_verify::cases::patch_linear_traction().expect("solve");
    let deck = case.model.ccx_deck();
    assert_eq!(deck.matches("C3D10").count(), 1);
    assert!(deck.contains("*CLOAD") && deck.contains("*BOUNDARY"));
    // CalculiX reads at most 20 characters a field
    assert!(
        deck.lines()
            .filter(|l| !l.starts_with('*'))
            .all(|l| l.split(',').all(|f| f.trim().len() <= 20))
    );
    let mesh = case.model.aster_mesh();
    assert!(mesh.matches("\nN").count() >= case.model.points.len());
}

#[test]
fn the_iterative_solver_matches_the_direct_one_and_repeats_exactly() {
    use forge_fea::general::Method;
    // LE11's curved cells, thermal load and mixed restraints, on its quick mesh
    let case = forge_fea_verify::cases::le11([4, 10, 6], 0.07).expect("solve");
    let model = &case.model;
    forge_fea_verify::set_method(Method::Direct);
    let direct = model.solve().expect("direct");
    forge_fea_verify::set_method(Method::Iterative);
    let iterative = model.solve().expect("iterative");
    let (_, stats) = forge_fea_verify::last_solve().unwrap();
    let stats = stats.expect("the iterative solver ran");
    assert!(stats.iterations < 100, "{stats:?}");
    let scale = direct.u.iter().map(|u| u.length()).fold(0., f64::max);
    let worst = direct
        .u
        .iter()
        .zip(&iterative.u)
        .map(|(a, b)| (*a - *b).length())
        .fold(0., f64::max);
    assert!(worst <= 1e-8 * scale, "{worst:e} of {scale:e}");
    // the same bits every time
    let again = model.solve().expect("iterative");
    assert!(
        iterative
            .u
            .iter()
            .zip(&again.u)
            .all(|(a, b)| [a.x, a.y, a.z].map(f64::to_bits) == [b.x, b.y, b.z].map(f64::to_bits))
    );
    forge_fea_verify::set_method(Method::Automatic);
}

#[test]
fn the_algebraic_multigrid_linear_level_matches_the_direct_solve() {
    use forge_fea::general::Method;
    // forced onto LE11's quick mesh, which is far below the size that would choose it
    let case = forge_fea_verify::cases::le11([4, 10, 6], 0.07).expect("solve");
    let model = &case.model;
    forge_fea_verify::set_method(Method::Direct);
    let direct = model.solve().expect("direct");
    forge_fea_verify::set_method(Method::IterativeAmg);
    let amg = model.solve().expect("amg");
    let (_, stats) = forge_fea_verify::last_solve().unwrap();
    let stats = stats.expect("the iterative solver ran");
    assert!(stats.amg_levels >= 1, "{stats:?}");
    assert!(stats.iterations < 150, "{stats:?}");
    let scale = direct.u.iter().map(|u| u.length()).fold(0., f64::max);
    let worst = direct
        .u
        .iter()
        .zip(&amg.u)
        .map(|(a, b)| (*a - *b).length())
        .fold(0., f64::max);
    assert!(worst <= 1e-8 * scale, "{worst:e} of {scale:e}");
    let again = model.solve().expect("amg");
    assert!(
        amg.u
            .iter()
            .zip(&again.u)
            .all(|(a, b)| [a.x, a.y, a.z].map(f64::to_bits) == [b.x, b.y, b.z].map(f64::to_bits))
    );
    forge_fea_verify::set_method(Method::Automatic);
}
