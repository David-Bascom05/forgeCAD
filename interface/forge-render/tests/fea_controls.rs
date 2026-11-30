//! Manual mesh controls through the desktop editor: Smooth here, Lock here and Collapse are
//! written into the study as anchored controls, listed with their status, marked in the view
//! when selected, removed again, and the saved text replays to the very mesh the editor shows.
//! `FORGE_UI_SHOTS=DIR` keeps native-fea-controls-*.png for the UX review.
use forge_render::gui::Headless;
use std::{fs, path::Path};

const PART: &str = include_str!("../../../examples/structural/shell_plate.fg");
const STUDY: &str = include_str!("../../../examples/structural/shell_plate_study.fg");

fn click(h: &mut Headless, name: &str) {
    assert!(
        h.until(|g| g.shell.place(name).is_some()),
        "missing {name}: {}",
        h.gui.shell.status
    );
    assert!(h.click(name), "missing {name}: {}", h.gui.shell.status);
    h.step();
}

fn shot(h: &mut Headless, name: &str, size: (f32, f32)) {
    for _ in 0..8 {
        h.step();
    }
    if let Ok(dir) = std::env::var("FORGE_UI_SHOTS") {
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            Path::new(&dir).join(format!(
                "native-fea-controls-{name}-{}x{}.png",
                size.0 as u32, size.1 as u32
            )),
            h.png().unwrap(),
        )
        .unwrap();
    }
}

/// The editor's mesh is the one a fresh preparation of `text` gives.
fn shows(h: &mut Headless, path: &Path, text: &str) {
    let expected = forge_fea_lang::preview(path, text).unwrap().signature();
    assert!(
        h.until(|g| g.fea_mesh_signature().as_deref() == Some(expected.as_str())
            && g.shell.place("fea:sample").is_some()),
        "expected {expected}: {}",
        h.gui.shell.status
    );
}

#[test]
fn smooth_lock_and_collapse_are_written_listed_marked_and_removed() {
    // the three review sizes of docs/ux/STANDARD.md
    for size in [(1400., 860.), (1600., 1000.), (1024., 700.)] {
        if !at(size) {
            return;
        }
    }
}

fn at(size: (f32, f32)) -> bool {
    let Ok(mut h) = Headless::new(size, 1.) else {
        eprintln!("no GPU adapter: skipped");
        return false;
    };
    let dir = forge_dirs::temp_dir().join(format!(
        "forge-fea-controls-{}-{}",
        forge_dirs::process_id(),
        size.0
    ));
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("shell_plate.fg"), PART).unwrap();
    let path = dir.join("study.fg");
    fs::write(&path, STUDY).unwrap();
    h.gui.open(path.to_str().unwrap());
    shows(&mut h, &path, STUDY);

    // Smooth here on the worst element: one control, applied, listed
    click(&mut h, "fea:worst");
    click(&mut h, "fea:smooth-here");
    assert!(
        h.until(|g| g.shell.place("fea:control-1").is_some()),
        "{}",
        h.gui.shell.status
    );
    click(&mut h, "fea:save");
    let smoothed = fs::read_to_string(&path).unwrap();
    assert!(smoothed.contains("mesh_controls = [(\"smooth\", ("), "{smoothed}");
    shows(&mut h, &path, &smoothed);

    // select it: its place is marked in the view, with its account and Remove
    click(&mut h, "fea:control-1");
    assert!(h.until(|g| g.shell.place("fea:control-mark").is_some()));
    shot(&mut h, "smooth-selected", size);

    // Collapse: offered only on an edge where the replay will apply it; the worst element sits
    // on the bore's rim, so none of its edges is offered
    click(&mut h, "fea:worst");
    click(&mut h, "fea:edit-edge");
    click(&mut h, "fea:collapse-mode");
    for edge in 1..=3 {
        click(&mut h, &format!("fea:edge-{edge}"));
        assert!(
            h.gui.shell.place("fea:collapse").is_none(),
            "offered a refused collapse"
        );
    }
    // one that can, by number (Go to element), as found on a fresh preview of the same text
    let fresh = forge_fea_lang::preview(&path, &smoothed).unwrap();
    let (id, edge) = (1..=fresh.mesh.triangles.len())
        .flat_map(|c| (1..=3).map(move |e| (c, e)))
        .find(|&(c, e)| fresh.edge_collapse(c, e).is_ok())
        .expect("the plate has a collapsible edge");
    click(&mut h, "fea:goto");
    h.text(&id.to_string());
    click(&mut h, "fea:go");
    assert!(h.until(|g| g.shell.place("fea:edge-1").is_some()));
    click(&mut h, &format!("fea:edge-{edge}"));
    assert!(
        h.until(|g| g.shell.place("fea:collapse").is_some()),
        "collapse not offered on S3 {id} edge {edge}"
    );
    shot(&mut h, "collapse-offered", size);
    click(&mut h, "fea:collapse");
    assert!(
        h.until(|g| g.shell.place("fea:control-2").is_some()),
        "{}",
        h.gui.shell.status
    );

    // then Lock here: three controls in order
    click(&mut h, "fea:worst");
    click(&mut h, "fea:lock-here");
    assert!(h.until(|g| g.shell.place("fea:control-3").is_some()));
    click(&mut h, "fea:save");
    let three = fs::read_to_string(&path).unwrap();
    assert_eq!(three.matches("(\"lock\", (").count(), 1);
    assert_eq!(three.matches("(\"collapse\", (").count(), 1);
    shows(&mut h, &path, &three);
    let replayed = forge_fea_lang::preview(&path, &three).unwrap();
    assert!(
        replayed.controls.iter().all(|c| c.applied()),
        "{:?}",
        replayed.controls
    );
    click(&mut h, "fea:control-3");
    shot(&mut h, "three-listed", size);

    // remove the first: the other two stay, renumbered, and the text says so
    click(&mut h, "fea:control-1");
    click(&mut h, "fea:remove-control");
    assert!(
        h.until(|g| g.shell.place("fea:control-3").is_none() && g.shell.place("fea:control-2").is_some())
    );
    click(&mut h, "fea:save");
    let two = fs::read_to_string(&path).unwrap();
    assert!(!two.contains("\"smooth\""));
    shows(&mut h, &path, &two);

    // undo brings the smoothing back
    click(&mut h, "fea:undo");
    assert!(h.until(|g| g.shell.place("fea:control-3").is_some()));
    fs::remove_dir_all(dir).unwrap();
    true
}
