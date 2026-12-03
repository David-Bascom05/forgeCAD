//! Structural document tabs retain their own study edits and watch the referenced CAD part.
use forge_render::gui::Headless;
use std::{fs, path::Path};

const PART: &str = include_str!("../../../examples/structural/shell_plate.fg");
const STUDY: &str = include_str!("../../../examples/structural/shell_plate_study.fg");

fn click(h: &mut Headless, name: &str) {
    assert!(h.click(name), "missing {name}: {}", h.gui.shell.status);
    h.step();
}

fn wait_mesh(h: &mut Headless, study_path: &Path, source: &str) -> usize {
    let preview = forge_fea_lang::preview(study_path, source).unwrap();
    let elements = preview.mesh.triangles.len();
    assert!(preview.quality_issue.is_none());
    let count = format!("{elements} elements");
    assert!(
        h.until(|g| g.last_built.as_ref().is_some_and(|b| b.checked && b.ok)
            && g.shell.status.contains(&count)
            && g.shell.place("fea:sample").is_some()),
        "expected {count}: {}",
        h.gui.shell.status
    );
    elements
}

#[test]
fn study_tab_remeshes_the_changed_part_and_retains_its_undo_across_tabs() {
    let Ok(mut h) = Headless::new((1280., 800.), 1.) else {
        eprintln!("no GPU adapter: skipped");
        return;
    };
    // every click's frame runs twice, the second pass with no input
    h.discard_on_release();
    let dir = std::env::temp_dir().join(format!("forge-fea-tab-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let part = dir.join("shell_plate.fg");
    let study = dir.join("plate_study.fg");
    let other = dir.join("other.fg");
    let coarse = STUDY.replace("min_quality = 0.18", "min_quality = 0.10");
    let fine = coarse.replace("hole_size_mm = 1", "hole_size_mm = 0.5");
    fs::write(&part, PART).unwrap();
    fs::write(&study, &coarse).unwrap();
    fs::write(&other, "shared t = 4\nsketch base(on: xy) { r = rect(corner: (0,0), size: (10,12)) }\nsolid = extrude(base, t)\n").unwrap();

    h.gui.open(study.to_str().unwrap());
    let before = wait_mesh(&mut h, &study, &coarse);
    click(&mut h, "fea:worst");
    assert!(h.until(|g| g.shell.place("fea:selected").is_some()));
    click(&mut h, "fea:size");
    h.key_with(egui::Key::A, egui::Modifiers::COMMAND);
    h.text("0.5");
    h.step();
    click(&mut h, "fea:apply");
    assert!(wait_mesh(&mut h, &study, &fine) > before);
    assert_eq!(
        fs::read_to_string(&study).unwrap(),
        coarse,
        "unsaved mesh edit reached disk"
    );

    h.gui.open(other.to_str().unwrap());
    assert!(h.until(|g| g.fg.as_ref().is_some_and(|s| s.done == s.seq) && g.view.is_some()));
    assert_eq!(h.gui.active_document(), 1);
    assert!(h.gui.documents()[0].dirty);
    assert!(!h.gui.documents()[1].dirty);
    assert!(h.gui.shell.place("fea:size").is_none());
    click(&mut h, "doc:tab:plate_study.fg");
    assert_eq!(h.gui.active_document(), 0);
    wait_mesh(&mut h, &study, &fine);
    click(&mut h, "fea:undo");
    wait_mesh(&mut h, &study, &coarse);
    click(&mut h, "fea:redo");
    wait_mesh(&mut h, &study, &fine);

    // The real file watcher must invalidate the active mesh without discarding the unsaved recipe.
    h.gui.check_files();
    let revised = PART.replace("shared bore_r = 4", "shared bore_r = 5.2");
    fs::write(&part, &revised).unwrap();
    h.gui.check_files();
    wait_mesh(&mut h, &study, &fine);
    h.gui.check_files();
    fs::write(
        &part,
        revised.replace("clearance = cutout", "other_hole = cutout"),
    )
    .unwrap();
    h.gui.check_files();
    assert!(
        h.until(|g| g.last_built.as_ref().is_some_and(|b| b.checked && !b.ok)
            && g.shell.status.contains("clearance")
            && g.shell.place("fea:sample").is_none()
            && g.shell.place("fea:selected").is_none()),
        "stale cut: {}",
        h.gui.shell.status
    );
    assert_eq!(fs::read_to_string(&study).unwrap(), coarse);
    assert!(!h.gui.documents()[1].dirty);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn desktop_allows_successive_local_edits_while_a_different_cell_fails_quality() {
    let Ok(mut h) = Headless::new((1280., 800.), 1.) else {
        eprintln!("no GPU adapter: skipped");
        return;
    };
    // every click's frame runs twice, the second pass with no input
    h.discard_on_release();
    let dir = std::env::temp_dir().join(format!("forge-fea-edge-edit-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let study = dir.join("draft.fg");
    fs::write(dir.join("shell_plate.fg"), PART).unwrap();
    let original = STUDY.replace("min_quality = 0.18", "min_quality = 0.25");
    let mut source = original.clone();
    fs::write(&study, &source).unwrap();
    h.gui.open(study.to_str().unwrap());
    let mut previous = Vec::new();
    for split in [false, true] {
        let p = forge_fea_lang::preview(&study, &source).unwrap();
        assert!(p.quality_issue.is_some());
        let expected = p.signature();
        assert!(
            h.until(|g| g.fea_mesh_signature().as_ref() == Some(&expected)
                && g.shell.place("fea:sample").is_some())
        );
        // The second patch permits splitting but refuses a diagonal swap. Both edits leave the failing cell untouched.
        let (id, edge, adjacent) = (1..=p.mesh.triangles.len())
            .filter(|id| *id != p.worst_element && !previous.contains(id))
            .find_map(|id| {
                (1..=3).find_map(|edge| {
                    let other = if split {
                        if p.edge_swap(id, edge).is_ok() {
                            return None;
                        }
                        p.edge_split(id, edge).ok()?.neighbor
                    } else {
                        p.edge_swap(id, edge).ok()?.neighbor
                    };
                    (other != p.worst_element && !previous.contains(&other)).then_some((id, edge, other))
                })
            })
            .unwrap();
        click(&mut h, "fea:xy");
        assert!(h.until(|g| g.shell.place("fea:sample").is_some()));
        let rect = h.placed("fea:mesh").unwrap();
        // This fixture fits a 60 x 32 mm XY rectangle about (30,16); both pixel dimensions fit the raster budget.
        let scale = (rect.width() / 60.).min(rect.height() / 32.) * 0.92;
        let tri = p.mesh.triangles[id - 1].map(|i| p.mesh.points[i as usize]);
        let cx = tri.iter().map(|p| p.x).sum::<f64>() as f32 / 3.;
        let cy = tri.iter().map(|p| p.y).sum::<f64>() as f32 / 3.;
        h.click_at(
            rect.center().x + (cx - 30.) * scale,
            rect.center().y - (cy - 16.) * scale,
        );
        h.step();
        if h.placed("fea:edge-1").is_none() {
            click(&mut h, "fea:edit-edge");
        }
        click(&mut h, &format!("fea:edge-{edge}"));
        let revision = h.gui.last_built.as_ref().unwrap().seq;
        if split {
            click(&mut h, "fea:split-mode");
            click(&mut h, "fea:split");
            source = forge_fea_lang::append_edge_split(&source, &p, id, edge).unwrap();
        } else {
            click(&mut h, "fea:swap");
            source = forge_fea_lang::append_edge_swap(&source, &p, id, edge).unwrap();
        }
        let published = h.gui.last_built.as_ref().unwrap();
        assert!(
            published.checked,
            "click must publish the accepted edit immediately"
        );
        assert_eq!(
            published.seq,
            revision + 1,
            "a cold mesh preparation would require another revision"
        );
        previous.extend([id, adjacent]);
    }
    let final_mesh = forge_fea_lang::preview(&study, &source).unwrap();
    assert!(final_mesh.quality_issue.is_some());
    let expected = final_mesh.signature();
    assert!(h.until(|g| g.fea_mesh_signature().as_ref() == Some(&expected)
        && g.last_built.as_ref().is_some_and(|b| b.checked && !b.ok)));
    assert_eq!(fs::read_to_string(&study).unwrap(), original);
    click(&mut h, "fea:save");
    assert_eq!(fs::read_to_string(&study).unwrap(), source);
    fs::remove_dir_all(dir).unwrap();
}
