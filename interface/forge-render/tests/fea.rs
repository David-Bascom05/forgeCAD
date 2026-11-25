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
