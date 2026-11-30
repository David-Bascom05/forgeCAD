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
