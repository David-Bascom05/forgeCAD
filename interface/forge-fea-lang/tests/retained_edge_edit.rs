use forge_fea_lang::{Preview, ShellEdgeEdit, append_edge_split, append_edge_swap, apply_edge_edit, preview};
use std::fs;
use std::path::{Path, PathBuf};

fn example(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples/structural")
        .join(name)
}

fn same_preview(actual: &Preview, cold: &Preview) {
    assert_eq!(actual.report.as_bytes(), cold.report.as_bytes());
    assert_eq!(actual.signature(), cold.signature());
    assert_eq!(actual.part, cold.part);
    assert_eq!(actual.dependencies, cold.dependencies);
    assert_eq!(actual.quality_issue, cold.quality_issue);
    assert_eq!(actual.worst_element, cold.worst_element);
    assert_eq!(actual.minimum_quality.to_bits(), cold.minimum_quality.to_bits());
    assert!(
        actual
            .qualities
            .iter()
            .map(|q| q.to_bits())
            .eq(cold.qualities.iter().map(|q| q.to_bits()))
    );
    assert_eq!(actual.patches.len(), cold.patches.len());
    for (a, b) in actual.patches.iter().zip(&cold.patches) {
        assert_eq!(
            (&a.feature, a.bend, &a.elements),
            (&b.feature, b.bend, &b.elements)
        );
    }
}

fn select(view: &Preview, op: ShellEdgeEdit, first: usize) -> (usize, usize) {
    (first..=view.mesh.triangles.len())
        .flat_map(|element| (1..=3).map(move |edge| (element, edge)))
        .find(|&(element, edge)| match op {
            ShellEdgeEdit::Swap => view.edge_swap(element, edge).is_ok(),
            ShellEdgeEdit::Split => view.edge_split(element, edge).is_ok(),
        })
        .expect("fixture has an admissible interior edge")
}

fn advance(
    path: &Path,
    source: &str,
    actual: &mut Preview,
    cold: &Preview,
    op: ShellEdgeEdit,
    (element, edge): (usize, usize),
) -> (String, Preview) {
    let expected_source = match op {
        ShellEdgeEdit::Swap => append_edge_swap(source, cold, element, edge),
        ShellEdgeEdit::Split => append_edge_split(source, cold, element, edge),
    }
    .unwrap();
    let enclosing = forge_lang::deps::watch();
    let revised = apply_edge_edit(actual, source, op, element, edge).unwrap();
    assert_eq!(enclosing.done(), cold.dependencies);
    assert_eq!(revised.as_bytes(), expected_source.as_bytes());
    let rebuilt = preview(path, &revised).unwrap();
    same_preview(actual, &rebuilt);
    (revised, rebuilt)
}

#[test]
fn retained_mixed_histories_match_fresh_native_and_step_previews() {
    use ShellEdgeEdit::{Split, Swap};
    for name in ["shell_plate_study.fg", "imported_plate/study.fg"] {
        let path = example(name);
        let mut source = format!(
            "# Δ\r\n{}",
            fs::read_to_string(&path).unwrap().replace('\n', "\r\n")
        );
        let mut actual = preview(&path, &source).unwrap();
        let mut cold = preview(&path, &source).unwrap();
        let mut appended = 1;
        for (op, use_appended) in [
            (Swap, false),
            (Split, false),
            (Split, true),
            (Swap, false),
            (Split, false),
        ] {
            let pick = select(&cold, op, if use_appended { appended } else { 1 });
            appended = cold.mesh.triangles.len() + 1;
            (source, cold) = advance(&path, &source, &mut actual, &cold, op, pick);
        }
        assert_eq!(source.matches("(\"swap\", (").count(), 2);
        assert_eq!(source.matches("(\"split\", (").count(), 3);
    }
}

#[test]
fn failed_edits_preserve_the_revision_and_detect_changes_to_observed_cad() {
    use ShellEdgeEdit::Split;
    let root = forge_dirs::temp_dir().join(format!("forge-retained-edge-deps-{}", forge_dirs::process_id()));
    fs::create_dir_all(&root).unwrap();
    let path = root.join("study.fg");
    let source = fs::read_to_string(example("imported_plate/study.fg")).unwrap();
    for file in ["plate.step", "imported.fg"] {
        fs::copy(example(&format!("imported_plate/{file}")), root.join(file)).unwrap();
    }
    let mut view = preview(&path, &source).unwrap();
    let cold = preview(&path, &source).unwrap();
    let first = select(&cold, Split, 1);
    let (source, cold) = advance(&path, &source, &mut view, &cold, Split, first);
    let pick = select(&cold, Split, 1);
    let rim = &cold.mesh.sets[0].1[..2];
    let rim_pick = cold
        .mesh
        .triangles
        .iter()
        .enumerate()
        .find_map(|(cell, tri)| {
            (0..3)
                .find(|&i| {
                    let edge = [tri[i], tri[(i + 1) % 3]];
                    edge == rim || [edge[1], edge[0]] == rim
                })
                .map(|i| (cell + 1, i + 1))
        })
        .unwrap();
    for (text, (elem, edge)) in [
        (&format!("{source}# revised\n"), pick),
        (&source, rim_pick),
        (&source, (0, 1)),
    ] {
        assert!(apply_edge_edit(&mut view, text, Split, elem, edge).is_err());
        same_preview(&view, &cold);
    }

    for file in ["plate.step", "imported.fg"] {
        let dependency = root.join(file);
        let original = fs::read(&dependency).unwrap();
        let mut changed = original.clone();
        // A same-length save exercises byte validation on both the imported asset and its .fg wrapper.
        changed[0] ^= 1;
        fs::write(&dependency, changed).unwrap();
        assert!(!view.dependencies.current());
        assert!(apply_edge_edit(&mut view, &source, Split, pick.0, pick.1).is_err());
        same_preview(&view, &cold);
        fs::write(dependency, original).unwrap();
        assert!(view.dependencies.current());
    }
    advance(&path, &source, &mut view, &cold, Split, pick);
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn retained_quality_reports_and_refusals_follow_the_same_threshold_as_replay() {
    use ShellEdgeEdit::Split;
    let path = example("shell_plate_study.fg");
    let source = fs::read_to_string(&path).unwrap();
    let initial = preview(&path, &source).unwrap();
    // Pick a high-quality split so an unrelated low-quality element still controls global acceptance.
    let strict = source.replace("min_quality = 0.18", "min_quality = 0.45");
    let pick = select(&preview(&path, &strict).unwrap(), Split, 1);
    let (cell, edge) = pick;
    let neighbor = initial.edge_split(cell, edge).unwrap().neighbor;
    let written = append_edge_split(&source, &initial, cell, edge).unwrap();
    let after = preview(&path, &written).unwrap();
    let old_count = initial.mesh.triangles.len();
    let floor = [cell - 1, neighbor - 1, old_count, old_count + 1]
        .map(|i| after.qualities[i])
        .into_iter()
        .fold(f64::INFINITY, f64::min);

    for threshold in [floor - 1e-12, floor + 1e-12] {
        let src = source.replace("min_quality = 0.18", &format!("min_quality = {threshold}"));
        let mut retained = preview(&path, &src).unwrap();
        let cold = preview(&path, &src).unwrap();
        assert!(cold.quality_issue.is_some());
        if threshold < floor {
            let (_, revised) = advance(&path, &src, &mut retained, &cold, Split, pick);
            assert!(revised.quality_issue.is_some());
        } else {
            assert!(append_edge_split(&src, &cold, cell, edge).is_err());
            assert!(apply_edge_edit(&mut retained, &src, Split, cell, edge).is_err());
            same_preview(&retained, &cold);
        }
    }
}

#[test]
fn a_one_ulp_area_change_is_checked_before_publishing_the_edit() {
    let root = forge_dirs::temp_dir().join(format!("forge-retained-edge-area-{}", forge_dirs::process_id()));
    fs::create_dir_all(&root).unwrap();
    let path = root.join("study.fg");
    fs::write(
        root.join("rectangle.fg"),
        concat!(
            "sketch plan(on: xy) { outline = rect(corner: (0, 0), size: (12, 6)) }\n",
            "plate = sheet(plan, t: 0.5, r: 0.5, bend: kfactor(ratio(0.44)))\n",
        ),
    )
    .unwrap();
    let study = "structural\npart = \"rectangle.fg\"\nsheet = \"plate\"\nsize_mm = 3\nyoung_mpa = 210000\npoisson = 0.3\n";
    // The two meshes cover the same rectangle. Summing the cells in solver ID order gives
    // exactly 72 mm² before splitting element 3 and the preceding binary64 number afterward.
    let area = 72_f64;
    let relative = (area - area.next_down()) / area;
    for limit in [relative.next_down(), relative] {
        let source = format!("{study}max_relative_area_error = {limit}\n");
        let mut held = preview(&path, &source).unwrap();
        let cold = preview(&path, &source).unwrap();
        if limit < relative {
            let recipe = append_edge_split(&source, &cold, 3, 1).unwrap();
            let expected = preview(&path, &recipe).unwrap_err();
            assert!(expected.contains("failed acceptance"), "{expected}");
            let actual = apply_edge_edit(&mut held, &source, ShellEdgeEdit::Split, 3, 1).unwrap_err();
            assert_eq!(actual, expected);
            same_preview(&held, &cold);
            assert_eq!(append_edge_split(&source, &held, 3, 1).unwrap(), recipe);
        } else {
            advance(&path, &source, &mut held, &cold, ShellEdgeEdit::Split, (3, 1));
        }
    }
    fs::remove_dir_all(root).unwrap();
}
