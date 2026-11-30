//! The slow proof job (.github/workflows/machine-proofs.yml: nightly, and by hand): every pair a
//! record keeps `apart` too slowly proven for the unit tests' budget is proven again over its
//! joints' whole travel, and every pair proven on the makers' meshes is proven again on them,
//! where they are here (`git lfs pull` of the cited files; with FORGE_REQUIRE_MESHES set, their
//! absence fails). `cargo test -p forge-machine-lang --release --test apart_proofs -- --ignored`.
#[path = "common/apart.rs"]
mod apart;

/// The cited mesh files of a machine's shipped models that are here (downloaded, not LFS
/// pointers): the job fetches only these, not the machine's others.
fn cited(machine: &str, files: &[(String, String)]) -> forge_machine_lang::HostMeshes {
    let root =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../kernel/forge-machine/data/models");
    let mut out = forge_machine_lang::HostMeshes::new();
    for maker in std::fs::read_dir(root).unwrap() {
        let d = maker.unwrap().path().join(machine);
        for (f, _) in files {
            if let Ok(b) = std::fs::read(d.join(f))
                && !forge_machine_builder::models::is_lfs_pointer(&b)
            {
                out.insert(f.clone(), b);
            }
        }
    }
    out
}

#[test]
#[ignore = "slow: the slow proof job's (machine-proofs.yml)"]
fn slow_apart_pairs_are_proven_on_their_envelopes() {
    for &(m, a, b) in apart::SLOW {
        let def = forge_machine::library::builtin_named(m).unwrap();
        assert!(
            def.bodies
                .iter()
                .any(|x| x.name == a && x.apart.iter().any(|y| y == b)),
            "{m} {a} and {b}: listed slow, not kept apart"
        );
        let t = std::time::Instant::now();
        let r = apart::prove_on_envelopes(&def, a, b);
        eprintln!("{m} {a} and {b}: {r:?} in {:.1} s", t.elapsed().as_secs_f64());
        assert!(r.is_ok(), "{m} {a} and {b}: not proven apart, at {r:?}");
    }
}

#[test]
#[ignore = "slow: the slow proof job's (machine-proofs.yml)"]
fn mesh_proofs_are_proven_again_on_the_meshes() {
    let mut proven = 0;
    for (m, a, b, on_meshes) in apart::pairs() {
        if !on_meshes {
            continue;
        }
        let (_, files) = m
            .bodies
            .iter()
            .find(|x| x.name == a)
            .and_then(|x| x.apart_meshes.iter().find(|(o, _)| *o == b))
            .unwrap();
        let meshes = cited(&m.name, files);
        if !files.iter().all(|(f, _)| meshes.contains_key(f)) {
            assert!(
                std::env::var_os("FORGE_REQUIRE_MESHES").is_none(),
                "{} {a} and {b}: its meshes are not here",
                m.name
            );
            eprintln!(
                "{} {a} and {b}: its meshes are not here: not proven again",
                m.name
            );
            continue;
        }
        let t = std::time::Instant::now();
        let p = forge_machine_lang::apart::prove_apart_on_meshes(&m, &a, &b, &meshes, m.clearance, 0.05)
            .unwrap_or_else(|e| panic!("{} {a} and {b}: {e}", m.name));
        eprintln!(
            "{} {a} and {b}: {p:?} in {:.1} s",
            m.name,
            t.elapsed().as_secs_f64()
        );
        // on the meshes the record cites
        assert_eq!(&p.hashes, files, "{} {a} and {b}", m.name);
        proven += 1;
    }
    if std::env::var_os("FORGE_REQUIRE_MESHES").is_some() {
        assert!(proven >= 1, "{proven}");
    }
}
