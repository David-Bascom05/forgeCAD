//! The structural documents as a person sees them, for the UX review set: a native sheet shell
//! study, a solid study and a meshed rack assembly, each opened, meshed and framed, at the three
//! review sizes (1400×860, 1600×1000, 1024×700). `FORGE_UI_SHOTS=DIR` keeps the pictures
//! (`native-fea-*.png`); without it the test still opens and meshes each one.
use forge_render::gui::Headless;
use std::path::{Path, PathBuf};

const SIZES: [(f32, f32); 3] = [(1400., 860.), (1600., 1000.), (1024., 700.)];

fn examples() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples")
}

fn shot(h: &mut Headless, name: &str, size: (f32, f32)) {
    for _ in 0..12 {
        h.step();
    }
    if let Ok(dir) = std::env::var("FORGE_UI_SHOTS") {
        let png = h.png().expect("read back the frame");
        std::fs::create_dir_all(&dir).unwrap();
        let file = format!("native-fea-{name}-{}x{}.png", size.0 as u32, size.1 as u32);
        std::fs::write(Path::new(&dir).join(file), png).unwrap();
    }
}

fn open(study: &Path, size: (f32, f32), ready: impl Fn(&forge_render::gui::Gui) -> bool) -> Option<Headless> {
    let mut h = match Headless::new(size, 1.) {
        Ok(h) => h,
        Err(e) => {
            eprintln!("no GPU adapter: skipped ({e})");
            return None;
        }
    };
    // every click's frame runs twice, the second pass with no input
    h.discard_on_release();
    h.step();
    h.gui.open(study.to_str().unwrap());
    assert!(
        h.until(&ready),
        "{} never meshed: {}",
        study.display(),
        h.gui.shell.status
    );
    Some(h)
}

#[test]
fn structural_documents_open_meshed_and_framed_at_every_review_size() {
    let shell = examples().join("structural/shell_plate_study.fg");
    let solid = examples().join("structural/bracket_pressure_study.fg");
    let rack = examples().join("structural/rack_assembly_mesh.fg");
    for size in SIZES {
        let Some(mut h) = open(&shell, size, |g| {
            g.last_built.as_ref().is_some_and(|b| b.checked && b.ok) && g.shell.place("fea:sample").is_some()
        }) else {
            return;
        };
        shot(&mut h, "shell", size);
        // the worst element selected: its quality and source in the inspector
        if h.click("fea:worst") {
            h.step();
            assert!(h.until(|g| g.shell.place("fea:selected").is_some()));
            shot(&mut h, "shell-worst", size);
        }
        let Some(mut h) = open(&solid, size, |g| {
            g.fea_mesh_signature().is_some() && g.shell.place("fea:sample").is_some()
        }) else {
            return;
        };
        shot(&mut h, "solid", size);
        let Some(mut h) = open(&rack, size, |g| {
            g.fea_mesh_signature().is_some() && g.shell.place("fea:sample").is_some()
        }) else {
            return;
        };
        shot(&mut h, "assembly", size);
    }
}
