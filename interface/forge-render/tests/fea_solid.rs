//! Exercise refinement and an interior volume-cell edit through the desktop controls.
use forge_render::gui::Headless;
use std::{fs, path::Path};

const CAD: &str = include_str!("../../../examples/machined/bracket.fg");
const STUDY: &str = include_str!("../../../examples/structural/bracket_pressure_study.fg");

fn click(h: &mut Headless, key: &str) {
    assert!(
        h.click(&format!("fea:{key}")),
        "missing {key}, {}",
        h.gui.shell.status
    );
    h.step();
}

fn input(h: &mut Headless, key: &str, value: &str) {
    click(h, key);
    h.key_with(egui::Key::A, egui::Modifiers::COMMAND);
    h.text(value);
    h.step();
}

fn expect(h: &mut Headless, path: &Path, text: &str) {
    let expected = forge_fea_lang::solid::prepare(path, text).unwrap().signature();
    assert!(
        h.until(
            |g| g.fea_mesh_signature().as_ref() == Some(&expected) && g.shell.place("fea:sample").is_some()
        ),
        "expected {expected}, {}",
        h.gui.shell.status
    );
}

#[test]
fn isolate_pick_split_and_resize_a_real_solid_study() {
    let Ok(mut h) = Headless::new((1400., 1100.), 1.) else {
        eprintln!("no GPU adapter: skipped");
        return;
    };
    // every click's frame runs twice, the second pass with no input
    h.discard_on_release();
    let dir = std::env::temp_dir().join(format!("forge-solid-inspector-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("bracket.fg"), CAD).unwrap();
    let path = dir.join("study.fg");
    let original = STUDY.replace("../machined/bracket.fg", "bracket.fg");
    fs::write(&path, &original).unwrap();
    let fresh = forge_fea_lang::solid::prepare(&path, &original).unwrap();
    let boundary_cells: std::collections::HashSet<usize> =
        fresh.inspection.boundary.iter().map(|f| f.cell).collect();
    let interior = (0..fresh.domain.mesh.cells.len())
        .find(|c| !boundary_cells.contains(c))
        .expect("bracket has an enclosed tetrahedron");
    h.gui.open(path.to_str().unwrap());
    expect(&mut h, &path, &original);
    input(&mut h, "element-id", &(interior + 1).to_string());
    click(&mut h, "select-element");
    click(&mut h, "isolate");
    click(&mut h, "nodes");
    assert!(h.until(|g| g.shell.place("fea:sample").is_some()));
    click(&mut h, "sample");
    assert!(h.until(
        |g| g.shell.place("fea:selected-node").is_some() && g.shell.place("fea:interior-face").is_some()
    ));
    let edit = forge_fea_lang::solid_edit::append_split(&original, &fresh.domain.mesh, interior).unwrap();
    click(&mut h, "split");
    expect(&mut h, &path, &edit);
    assert!(
        h.gui
            .shell
            .status
            .contains(&format!("Split Tet10 {}", interior + 1)),
        "{}",
        h.gui.shell.status
    );
    assert_eq!(fs::read_to_string(&path).unwrap(), original);
    click(&mut h, "undo");
    expect(&mut h, &path, &original);
    click(&mut h, "redo");
    expect(&mut h, &path, &edit);
    click(&mut h, "save");
    assert!(h.until(|_| fs::read_to_string(&path).ok().as_ref() == Some(&edit)));
    click(&mut h, "undo");
    expect(&mut h, &path, &original);
    let resized = forge_fea_lang::solid::set_size(&original, "local_mm", 2.5).unwrap();
    input(&mut h, "local-size", "2.5");
    click(&mut h, "apply-local");
    expect(&mut h, &path, &resized);
    let named = include_str!("../../../examples/structural/bracket_cases.fg")
        .replace("../machined/bracket.fg", "bracket.fg");
    let cases = dir.join("cases.fg");
    fs::write(&cases, &named).unwrap();
    h.gui.open(cases.to_str().unwrap());
    expect(&mut h, &cases, &named);
    click(&mut h, "case:bearing");
    let bearing = forge_fea_lang::solid::set_active_case(&named, "bearing").unwrap();
    expect(&mut h, &cases, &bearing);
    click(&mut h, "save");
    assert!(h.until(|_| fs::read_to_string(&cases).ok().as_ref() == Some(&bearing)));
    click(&mut h, "undo");
    expect(&mut h, &cases, &named);
    h.gui.check_files();
    fs::write(dir.join("bracket.fg"), "broken =").unwrap();
    h.gui.check_files();
    assert!(
        h.until(|g| g.last_built.as_ref().is_some_and(|r| r.checked && !r.ok)
            && g.fea_mesh_signature().is_none()
            && g.shell.place("fea:sample").is_none())
    );
    fs::remove_dir_all(dir).unwrap();
}
