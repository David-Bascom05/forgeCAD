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
        let src = format!("# Δ source\r\n{src}mesh_controls = ([ ])  # keep\r\n");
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
        // a new mesh (other sizes) still meshes: the swap reattaches by place or says why not
        for different in [
            written.replace("size_mm = 6", "size_mm = 5"),
            written.replace("hole_size_mm = 1", "hole_size_mm = 0.5"),
        ] {
            let remeshed = preview(&path, &different).unwrap();
            assert_eq!(remeshed.controls.len(), 1);
            assert!(remeshed.report.contains("mesh control 1 swap at"));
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
fn a_swap_anchored_by_place_follows_the_plate_through_a_gauge_change() {
    let dir = forge_dirs::temp_dir().join(format!("forge-fea-swap-gauge-{}", forge_dirs::process_id()));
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
    // the plan is the same, the midsurface moved: the swap lands on the same edge
    let thick = preview(&path, &edited).unwrap();
    assert!(thick.controls[0].applied(), "{:?}", thick.controls);
    fs::write(&cad, &native).unwrap();
    assert_eq!(
        preview(&path, &edited).unwrap().mesh.triangles,
        thick.mesh.triangles
    );
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn conforming_split_replays_after_a_swap_and_before_subsequent_edits() {
    use forge_fea_lang::append_edge_split;
    for name in ["shell_plate_study.fg", "imported_plate/study.fg"] {
        let path = example(name);
        let source = fs::read_to_string(&path).unwrap();
        let original = preview(&path, &source).unwrap();
        let (old, edge) = legal(&original);
        let legacy = append_edge_swap(&source, &original, old, edge).unwrap();
        let before = preview(&path, &legacy).unwrap();
        let (element, local, op) = (1..=before.mesh.triangles.len())
            .find_map(|id| (1..=3).find_map(|e| before.edge_split(id, e).ok().map(|op| (id, e, op))))
            .unwrap();
        let first = append_edge_split(&legacy, &before, element, local).unwrap();
        assert!(first.contains("mesh_controls = [(\"swap\", ("));
        assert!(first.contains("), (\"split\", ("));
        let split = preview(&path, &first).unwrap();
        let n = before.mesh.points.len();
        let count = before.mesh.triangles.len();
        assert_eq!(split.mesh.points.len(), n + 1);
        assert_eq!(&split.mesh.points[..n], &before.mesh.points);
        assert_eq!(op.new_node as usize, n + 1);
        assert_eq!(split.mesh.sets, before.mesh.sets);
        assert_eq!(split.mesh.triangles.len(), count + 2);
        let midpoint = split.mesh.points[n];
        let [u, v] = op.old_nodes.map(|i| before.mesh.points[(i - 1) as usize]);
        assert!(midpoint.distance(u + (v - u) * 0.5) < 1e-12);
        let mut touched = Vec::new();
        for (i, cell) in split.mesh.triangles.iter().enumerate() {
            if cell.contains(&(n as u32)) {
                touched.push(i + 1);
            } else {
                assert_eq!(cell, &before.mesh.triangles[i]);
            }
        }
        let mut expected = [element, op.neighbor, count + 1, count + 2];
        expected.sort();
        assert_eq!(touched, expected);
        // Address an appended element, which only exists after replaying the split.
        let (next, e) = (count + 1..=count + 2)
            .find_map(|id| {
                (1..=3)
                    .find(|&e| split.edge_split(id, e).is_ok())
                    .map(|e| (id, e))
            })
            .unwrap();
        let second = append_edge_split(&first, &split, next, e).unwrap();
        let twice = preview(&path, &second).unwrap();
        assert_eq!(twice.mesh.points.len(), n + 2);
        let (s, e) = legal(&twice);
        let mixed = append_edge_swap(&second, &twice, s, e).unwrap();
        assert!(mixed.contains(", (\"swap\","));
        assert_ne!(
            preview(&path, &mixed).unwrap().mesh.triangles,
            twice.mesh.triangles
        );
        // without the first swap the later edits still replay, each by its place
        let without = forge_fea_lang::mesh_control::remove(&mixed, 1).unwrap();
        assert!(!without.contains("(\"swap\", (") || without.matches("(\"swap\", (").count() == 1);
        let replayed = preview(&path, &without).unwrap();
        assert_eq!(replayed.controls.len(), 3);
        assert!(
            append_edge_split(&format!("{legacy}# changed"), &before, element, local)
                .unwrap_err()
                .contains("stale")
        );
        let resized = first.replace("size_mm = 6", "size_mm = 5");
        assert_eq!(preview(&path, &resized).unwrap().controls.len(), 2);
    }
}

#[test]
fn folded_shell_cannot_replay_or_offer_bisection() {
    let path = example("slotted_channel_study.fg");
    let src = fs::read_to_string(&path).unwrap();
    assert!(
        preview(&path, &src)
            .unwrap()
            .edge_split(1, 1)
            .unwrap_err()
            .contains("folded")
    );
    let forged = format!("{src}edge_edits = [(\"split\", \"00000000000000000000000000000000\", 1, 1)]\n");
    assert!(preview(&path, &forged).unwrap_err().contains("folded"));
}

#[test]
fn refined_native_and_step_plate_match_the_reference_mesh_bits() {
    use forge_fea_lang::append_edge_split;

    // Independent native Linux and WASI exports of the accepted four-child patch.
    for (name, element, edge, signature) in [
        (
            "shell_plate_study.fg",
            59,
            1,
            "forgecad.shell/1 258bd920dd3c6a121348f12189b0a671",
        ),
        (
            "imported_plate/study.fg",
            55,
            2,
            "forgecad.shell/1 4ae328ca5887d06a66c441334c3b75b4",
        ),
    ] {
        let path = example(name);
        let source = fs::read_to_string(&path).unwrap();
        let original = preview(&path, &source).unwrap();
        let recipe = append_edge_split(&source, &original, element, edge).unwrap();
        assert_eq!(preview(&path, &recipe).unwrap().signature(), signature, "{name}");
    }
}
