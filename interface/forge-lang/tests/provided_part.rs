//! A part provided as built geometry (research/hosted/DESIGN.md §17.10, hidden parts): an
//! assembly whose part file this client cannot read builds with the server's STEP body and
//! anchors in its place, mates to its anchors, and knows it is provided (reference only).
#![cfg(not(target_os = "wasi"))] // temp folders and the examples beside them: not in WASI

use std::path::PathBuf;

fn arm(tag: &str) -> PathBuf {
    let src = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../examples/robot");
    let d = std::env::temp_dir().join(format!("forge-provided-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    for f in ["arm2.fg", "base.fg", "link.fg", "finger.fg"] {
        std::fs::copy(src.join(f), d.join(f)).unwrap();
    }
    d.canonicalize().unwrap()
}

fn run(d: &std::path::Path) -> forge_lang::Run {
    let text = std::fs::read_to_string(d.join("arm2.fg")).unwrap();
    let opts = forge_lang::Options {
        dir: Some(d.to_path_buf()),
        ..Default::default()
    };
    forge_lang::run(&text, opts, Default::default()).0
}

#[test]
fn an_assembly_builds_with_a_provided_part_in_place_of_its_file() {
    let d = arm("ok");
    let full = run(&d);
    assert!(full.errors.is_empty(), "{:?}", full.errors);
    let full_occ = full.asm.as_ref().unwrap().occurrences.clone();
    assert_eq!(full_occ.len(), 4);
    // the server's side: the finger as STEP and its anchors
    let finger = std::fs::read_to_string(d.join("finger.fg")).unwrap();
    let (step, refs) = forge_lang::asm::part_as_step(&finger, Some(d.clone())).unwrap();
    assert!(
        refs.iter().any(|(n, _)| n == "glide"),
        "the anchor the slider mates to"
    );
    assert!(!step.contains("glide ="), "no source in the geometry");
    // this client cannot read finger.fg: without the provided part the assembly says so
    std::fs::remove_file(d.join("finger.fg")).unwrap();
    let missing = run(&d);
    assert!(
        missing.errors.iter().any(|e| e.kind() == "PartFile"),
        "{:?}",
        missing.errors
    );
    // with it: the same assembly, the same occurrences, no errors
    let p = forge_lang::asm::provided_from_step(step.as_bytes(), refs, 7).unwrap();
    forge_lang::asm::provide_part(d.join("finger.fg"), Some(p));
    let with = run(&d);
    forge_lang::asm::provide_part(d.join("finger.fg"), None);
    assert!(with.errors.is_empty(), "{:?}", with.errors);
    // the same occurrences, each at the same pose (the finger mated by its provided anchor)
    let occ = &with.asm.as_ref().unwrap().occurrences;
    assert_eq!(occ.len(), full_occ.len());
    for ((n, f, a), (n2, f2, b)) in occ.iter().zip(&full_occ) {
        assert_eq!((n, f), (n2, f2));
        let d = (a.origin - b.origin).length()
            + (a.z().get() - b.z().get()).length()
            + (a.x().get() - b.x().get()).length();
        assert!(d < 1e-9, "{n}: {a:?} vs {b:?}");
    }
    assert_eq!(
        with.asm.as_ref().unwrap().mobility,
        full.asm.as_ref().unwrap().mobility
    );
    let _ = std::fs::remove_dir_all(&d);
}
