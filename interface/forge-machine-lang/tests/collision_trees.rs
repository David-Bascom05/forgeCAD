//! The collision geometry of a machine forgecad ships a maker's model of: the meshes a host
//! supplies, grown by their measured sag, inside their containing envelopes; without them the
//! envelopes themselves. The check reads no file: the same bytes give the same trees (native =
//! wasm).

use forge_machine_builder::model_files::Piece;
use forge_machine_lang::{Geometry, HostMeshes, collision_trees};

fn vf2() -> forge_machine::MachineDef {
    forge_machine::library::builtin_named("haas-vf-2").unwrap()
}

/// A 20 mm cube's mesh, as a file a host supplies.
fn cube_stl() -> Vec<u8> {
    let c = |k: usize| -> [f64; 3] { std::array::from_fn(|a| if k >> a & 1 == 1 { 20.0 } else { 0.0 }) };
    let faces = [
        [0, 2, 3, 1],
        [4, 5, 7, 6],
        [0, 1, 5, 4],
        [2, 6, 7, 3],
        [0, 4, 6, 2],
        [1, 3, 7, 5],
    ];
    Piece {
        pos: (0..8).map(c).collect(),
        tri: faces
            .iter()
            .flat_map(|f| [[f[0], f[1], f[2]], [f[0], f[2], f[3]]])
            .collect(),
        name: String::new(),
    }
    .to_stl("cube")
}

#[test]
fn without_meshes_each_shipped_body_is_checked_on_its_envelope() {
    let def = vf2();
    let index = forge_machine_builder::models::shipped_index(&def.name).unwrap();
    let (trees, how) = collision_trees(&def, &HostMeshes::new());
    for b in def.bodies.iter().filter(|b| b.check) {
        let shipped = index
            .iter()
            .any(|m| m.body.as_deref() == Some(b.name.as_str()) && !m.envelope.is_empty());
        if !shipped {
            continue;
        }
        assert_eq!(how[&b.name], Geometry::Envelope, "{}", b.name);
        let t = &trees[&b.name];
        assert!(t.solid, "{}", b.name);
        // the envelope holds the record's own part's inside: a probe is inside it
        assert_eq!(t.inside(t.probes[0]), Some(true));
    }
    assert!(how.values().any(|g| *g == Geometry::Envelope));
}

#[test]
fn a_supplied_mesh_is_checked_grown_by_its_sag_inside_its_envelope() {
    let def = vf2();
    let index = forge_machine_builder::models::shipped_index(&def.name).unwrap();
    let table = index.iter().find(|m| m.body.as_deref() == Some("table")).unwrap();
    let sag = table.sag.expect("the table's sag measured");
    let mut meshes = HostMeshes::new();
    meshes.insert(table.file.clone(), cube_stl());
    let (trees, how) = collision_trees(&def, &meshes);
    assert_eq!(how["table"], Geometry::Mesh { sag });
    let t = &trees["table"];
    assert!(!t.solid && t.fill.is_some());
    assert_eq!(t.boxes.len(), 12);
    // each triangle's box grown by the sag
    for (lo, hi) in &t.boxes {
        assert!((0..3).any(|k| hi[k] - lo[k] >= 2.0 * sag - 1e-9));
    }
    // the others, not supplied, on their envelopes
    assert_eq!(how["head"], Geometry::Envelope);
    // the same bytes, the same tree
    let (again, _) = collision_trees(&def, &meshes);
    assert_eq!(*again["table"], **t);
}

/// Natively, with the meshes downloaded (Git LFS): every shipped body by its mesh.
#[test]
fn the_downloaded_meshes_are_the_collision_geometry() {
    let def = vf2();
    let meshes = forge_machine_builder::models::shipped_meshes(&def.name);
    if meshes.is_empty() {
        assert!(
            forge_machine_builder::models::not_downloaded(&def.name).is_some()
                || cfg!(target_arch = "wasm32")
        );
        return;
    }
    let (_, how) = collision_trees(&def, &meshes);
    for (b, g) in &how {
        if forge_machine_builder::models::shipped_index(&def.name)
            .unwrap()
            .iter()
            .any(|m| m.body.as_deref() == Some(b.as_str()) && !m.envelope.is_empty())
        {
            assert!(matches!(g, Geometry::Mesh { .. }), "{b}: {g:?}");
        }
    }
}
