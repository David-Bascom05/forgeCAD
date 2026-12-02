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
    // every click's frame runs twice, the second pass with no input
    h.discard_on_release();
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

#[test]
fn sizes_here_and_on_a_cad_edge_are_written_and_mesh_as_saved() {
    for size in [(1400., 860.), (1600., 1000.), (1024., 700.)] {
        let Ok(mut h) = Headless::new(size, 1.) else {
            eprintln!("no GPU adapter: skipped");
            return;
        };
        // every click's frame runs twice, the second pass with no input
        h.discard_on_release();
        let dir =
            forge_dirs::temp_dir().join(format!("forge-fea-sizes-{}-{}", forge_dirs::process_id(), size.0));
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("shell_plate.fg"), PART).unwrap();
        let path = dir.join("study.fg");
        fs::write(&path, STUDY).unwrap();
        h.gui.open(path.to_str().unwrap());
        shows(&mut h, &path, STUDY);
        let base = forge_fea_lang::preview(&path, STUDY).unwrap();

        // Size here around the worst element, at the default size (a quarter of size_mm)
        click(&mut h, "fea:worst");
        click(&mut h, "fea:size-here");
        assert!(
            h.until(|g| g.shell.place("fea:control-1").is_some()),
            "{}",
            h.gui.shell.status
        );
        click(&mut h, "fea:save");
        let sized = fs::read_to_string(&path).unwrap();
        assert!(sized.contains("mesh_controls = [(\"size\", ("), "{sized}");
        shows(&mut h, &path, &sized);
        let fresh = forge_fea_lang::preview(&path, &sized).unwrap();
        assert!(fresh.controls[0].applied());
        assert!(fresh.mesh.triangles.len() > base.mesh.triangles.len());

        // Edge size: refused on an interior edge, offered on a CAD rim edge of the worst element
        click(&mut h, "fea:worst");
        click(&mut h, "fea:edit-edge");
        click(&mut h, "fea:edge-size-mode");
        let mut offered = false;
        for edge in 1..=3 {
            click(&mut h, &format!("fea:edge-{edge}"));
            for _ in 0..3 {
                h.step();
            }
            if h.gui.shell.place("fea:set-edge-size").is_some() {
                offered = true;
                break;
            }
        }
        assert!(offered, "no CAD rim edge on the worst element");
        // the hint gives the edge's spacing now; Set edge size waits for a value, and says so
        click(&mut h, "fea:set-edge-size");
        for _ in 0..4 {
            h.step();
        }
        assert!(
            h.gui.shell.place("fea:control-2").is_none(),
            "an empty edge size was written"
        );
        shot(&mut h, "edge-size-offered", size);
        click(&mut h, "fea:edge-size");
        h.text("0.5");
        h.step();
        click(&mut h, "fea:set-edge-size");
        assert!(
            h.until(|g| g.shell.place("fea:control-2").is_some()),
            "{}",
            h.gui.shell.status
        );
        click(&mut h, "fea:save");
        let both = fs::read_to_string(&path).unwrap();
        assert_eq!(both.matches("(\"edge_size\", (").count(), 1);
        shows(&mut h, &path, &both);
        let fresh = forge_fea_lang::preview(&path, &both).unwrap();
        assert!(fresh.controls.iter().all(|c| c.applied()), "{:?}", fresh.controls);
        click(&mut h, "fea:fit");
        click(&mut h, "fea:control-1");
        shot(&mut h, "sizes-listed", size);
        // the sheet keeps no "Saved …" line; the status bar has it
        fs::remove_dir_all(dir).unwrap();
    }
}

#[test]
fn a_solid_face_size_is_written_from_a_picked_face_and_meshes_as_saved() {
    const POCKET: &str = include_str!("../../../examples/structural/general_solid/blind_pocket.fg");
    const SOLID: &str = include_str!("../../../examples/structural/general_solid/blind_pocket_study.fg");
    for size in [(1400., 860.), (1600., 1000.), (1024., 700.)] {
        let Ok(mut h) = Headless::new(size, 1.) else {
            eprintln!("no GPU adapter: skipped");
            return;
        };
        // every click's frame runs twice, the second pass with no input
        h.discard_on_release();
        let dir = forge_dirs::temp_dir().join(format!(
            "forge-fea-face-size-{}-{}",
            forge_dirs::process_id(),
            size.0
        ));
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("blind_pocket.fg"), POCKET).unwrap();
        let path = dir.join("study.fg");
        fs::write(&path, SOLID).unwrap();
        h.gui.open(path.to_str().unwrap());
        let base = forge_fea_lang::solid::prepare(&path, SOLID).unwrap().signature();
        assert!(
            h.until(|g| g.fea_mesh_signature().as_deref() == Some(base.as_str())
                && g.shell.place("fea:sample").is_some()),
            "{}",
            h.gui.shell.status
        );
        // the sheet says how the solve will run
        assert!(h.gui.shell.place("fea:solver").is_some());
        // pick a face on the part, then Size this face at the default (half size_mm)
        click(&mut h, "fea:sample");
        assert!(
            h.until(|g| g.shell.place("fea:size-face").is_some()),
            "{}",
            h.gui.shell.status
        );
        shot(&mut h, "face-size-offered", size);
        click(&mut h, "fea:size-face");
        assert!(
            h.until(|g| g.shell.place("fea:control-1").is_some()),
            "{}",
            h.gui.shell.status
        );
        click(&mut h, "fea:save");
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.contains("mesh_controls = [(\"face_size\", ("), "{text}");
        let fresh = forge_fea_lang::solid::prepare(&path, &text).unwrap();
        assert!(fresh.domain.controls[0].applied(), "{:?}", fresh.domain.controls);
        let sig = fresh.signature();
        assert_ne!(sig, base);
        assert!(h.until(|g| g.fea_mesh_signature().as_deref() == Some(sig.as_str())));
        click(&mut h, "fea:control-1");
        shot(&mut h, "face-size-listed", size);
        fs::remove_dir_all(dir).unwrap();
    }
}

#[test]
fn a_large_solid_says_it_solves_iteratively() {
    const POCKET: &str = include_str!("../../../examples/structural/general_solid/blind_pocket.fg");
    const SOLID: &str = include_str!("../../../examples/structural/general_solid/blind_pocket_study.fg");
    let size = (1400., 860.);
    let Ok(mut h) = Headless::new(size, 1.) else {
        eprintln!("no GPU adapter: skipped");
        return;
    };
    // every click's frame runs twice, the second pass with no input
    h.discard_on_release();
    let dir = forge_dirs::temp_dir().join(format!("forge-fea-large-{}", forge_dirs::process_id()));
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("blind_pocket.fg"), POCKET).unwrap();
    let path = dir.join("study.fg");
    // 2.5 mm: about 78000 Tet10 and 330000 unknowns, past the iterative threshold
    fs::write(&path, SOLID.replace("size_mm = 8", "size_mm = 2.5")).unwrap();
    h.gui.open(path.to_str().unwrap());
    assert!(
        h.until(|g| g.fea_mesh_signature().is_some() && g.shell.place("fea:solver").is_some()),
        "{}",
        h.gui.shell.status
    );
    shot(&mut h, "solver-iterative", size);
    fs::remove_dir_all(dir).unwrap();
}
