// The records' `apart` pairs, how each is proven, and the slow ones (included by
// tests/real_self_collision.rs, which re-proves the fast ones, and tests/apart_proofs.rs, the slow
// proof job's: .github/workflows/machine-proofs.yml).

/// Pairs proven apart on their envelopes too slowly for the unit tests' budget (seconds each):
/// re-proven by tests/apart_proofs.rs.
pub const SLOW: &[(&str, &str, &str)] = &[
    ("haas-umc-750", "head", "base"),
    ("haas-umc-750", "platter", "base"),
    ("haas-umc-750", "platter", "support-r"),
];

/// Every `apart` pair of the built-in records: (machine, a, b, proven on meshes).
pub fn pairs() -> Vec<(forge_machine::MachineDef, String, String, bool)> {
    let mut out = Vec::new();
    for m in forge_machine::library::builtin() {
        for b in &m.bodies {
            for x in &b.apart {
                let on_meshes = b.apart_meshes.iter().any(|(o, _)| o == x);
                out.push((m.clone(), b.name.clone(), x.clone(), on_meshes));
            }
        }
    }
    out
}

/// Bodies `a` and `b` of `m` proven apart on their envelopes over the joints' whole travel.
pub fn prove_on_envelopes(m: &forge_machine::MachineDef, a: &str, b: &str) -> Result<usize, Vec<f64>> {
    use forge_machine::collide;
    let (trees, _) = forge_machine_lang::collision_trees(m, &forge_machine_lang::HostMeshes::new());
    let mut def = m.clone();
    for x in &mut def.bodies {
        x.apart.clear();
        x.apart_meshes.clear();
    }
    let bodies = collide::machine_bodies_with(&def, &trees);
    let x = bodies.iter().find(|c| c.name == a).unwrap();
    let y = bodies.iter().find(|c| c.name == b).unwrap();
    collide::prove_apart(&def, x, y, def.clearance, 5.0, 2.0, 20_000)
}
