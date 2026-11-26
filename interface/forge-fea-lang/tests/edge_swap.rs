use forge_fea_lang::{Preview, append_edge_swap, preview};
use std::{
    fs,
    path::{Path, PathBuf},
};

fn example(study: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples/structural")
        .join(study)
}

fn legal(view: &Preview) -> (usize, usize) {
    (1..=view.mesh.triangles.len())
        .flat_map(|c| (1..=3).map(move |e| (c, e)))
        .find(|&(c, e)| view.edge_swap(c, e).is_ok())
        .expect("fixture has an eligible interior edge")
}

#[test]
fn real_native_and_imported_plates_replay_edit_and_keep_rims_ids_and_source_trivia() {
    for study in ["shell_plate_study.fg", "imported_plate/study.fg"] {
        let path = example(study);
        let src = fs::read_to_string(&path).unwrap().replace('\n', "\r\n");
        // Exercise insertion into an explicitly authored empty list and an existing list.
        let src = format!("# Δ source\r\n{src}edge_swaps = ([ ])  # keep\r\n");
        let original = preview(&path, &src).unwrap();
        let (cell, edge) = legal(&original);
        let op = original.edge_swap(cell, edge).unwrap();
        let written = append_edge_swap(&src, &original, cell, edge).unwrap();
        assert!(written.starts_with(src.split_once("])").unwrap().0));
        assert!(written.ends_with("])  # keep\r\n"));
        let changed = preview(&path, &written).unwrap();
        let ids: Vec<_> = original
            .mesh
            .triangles
            .iter()
            .zip(&changed.mesh.triangles)
            .enumerate()
            .filter(|(_, (a, b))| a != b)
            .map(|(i, _)| i + 1)
            .collect();
        let mut expected = [op.neighbor, cell];
        expected.sort();
        assert_eq!(ids, expected);
        assert_eq!(original.mesh.points, changed.mesh.points);
        assert_eq!(original.mesh.sets, changed.mesh.sets);
        assert!(changed.mesh.triangles[cell - 1].contains(&(op.new_nodes[0] - 1)));
        assert!(changed.mesh.triangles[cell - 1].contains(&(op.new_nodes[1] - 1)));
        assert!(changed.quality_issue.is_none());
        let (c, e) = legal(&changed);
        let twice = append_edge_swap(&written, &changed, c, e).unwrap();
        assert!(twice.ends_with("])  # keep\r\n"));
        let after = preview(&path, &twice).unwrap();
        assert_ne!(after.mesh.triangles, changed.mesh.triangles);
        let properties = written
            .replace("210000", "90000")
            .replace("120, 0, 0", "80, 20, 0");
        assert_eq!(
            preview(&path, &properties).unwrap().mesh.triangles,
            changed.mesh.triangles
        );
        for different in [
            written.replace("size_mm = 6", "size_mm = 5"),
            written.replace("hole_size_mm = 1", "hole_size_mm = 0.5"),
        ] {
            assert!(
                preview(&path, &different)
                    .unwrap_err()
                    .contains("stale edge swap")
            );
        }
        assert!(
            append_edge_swap(&format!("{src}# other"), &original, cell, edge)
                .unwrap_err()
                .contains("stale")
        );
        assert_eq!(preview(&path, &src).unwrap().signature(), original.signature());
    }
}

#[test]
fn folded_preview_and_authored_record_refuse_before_touching_any_patch() {
    let path = example("slotted_channel_study.fg");
    let src = fs::read_to_string(&path).unwrap();
    let folded = preview(&path, &src).unwrap();
    assert!(folded.edge_swap(1, 1).unwrap_err().contains("folded"));
    let forged = format!("{src}edge_swaps = [(\"00000000000000000000000000000000\", 1, 1)]\n");
    assert!(preview(&path, &forged).unwrap_err().contains("folded"));
}

#[test]
fn same_numbered_triangles_on_different_gauge_cannot_inherit_an_authored_swap() {
    let dir = std::env::temp_dir().join(format!("forge-fea-swap-gauge-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("study.fg");
    let cad = dir.join("shell_plate.fg");
    let native = fs::read_to_string(example("shell_plate.fg")).unwrap();
    let src = fs::read_to_string(example("shell_plate_study.fg")).unwrap();
    fs::write(&cad, &native).unwrap();
    let before = preview(&path, &src).unwrap();
    let (c, e) = legal(&before);
    let edited = append_edge_swap(&src, &before, c, e).unwrap();
    fs::write(&cad, native.replace("shared t = 2", "shared t = 3")).unwrap();
    let changed = preview(&path, &src).unwrap();
    assert_eq!(changed.mesh.triangles, before.mesh.triangles);
    assert_ne!(changed.mesh.material[2], before.mesh.material[2]);
    assert!(preview(&path, &edited).unwrap_err().contains("stale edge swap 1"));
    fs::write(&path, &edited).unwrap();
    let previous = dir.join("previous.inp");
    fs::write(&previous, "verified deck").unwrap();
    assert!(
        forge_fea_lang::shell::export(&path, &previous, None)
            .unwrap_err()
            .contains("stale edge swap")
    );
    assert_eq!(fs::read_to_string(&previous).unwrap(), "verified deck");
    fs::remove_dir_all(dir).unwrap();
}
