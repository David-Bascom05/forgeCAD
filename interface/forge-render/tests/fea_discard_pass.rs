//! A press in a study's view survives egui's discard pass: egui may run a frame's UI twice, the
//! second time with the input already taken, and the view's answer from the first pass (Solve
//! here) is the one the editor acts on. A layout change in the frame of a click asks for that
//! second pass; the threaded web build met it by chance (train 14's browser e2e).
use forge_render::gui::Headless;
use std::fs;

const POCKET: &str = include_str!("../../../examples/structural/general_solid/blind_pocket.fg");
const STUDY: &str = include_str!("../../../examples/structural/general_solid/blind_pocket_study.fg");

/// Asks for a discard pass at the end of every pass that saw a pointer button come up.
struct DiscardOnRelease;

impl egui::Plugin for DiscardOnRelease {
    fn debug_name(&self) -> &'static str {
        "discard on release"
    }

    fn on_end_pass(&mut self, ui: &mut egui::Ui) {
        if ui.input(|i| i.pointer.any_released()) {
            ui.ctx().request_discard("a test's discard pass on a click");
        }
    }
}

#[test]
fn a_press_survives_a_discard_pass() {
    let Ok(mut h) = Headless::new((1400., 860.), 1.) else {
        eprintln!("no GPU adapter: skipped");
        return;
    };
    let dir = forge_dirs::temp_dir().join(format!("forge-fea-discard-{}", forge_dirs::process_id()));
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("blind_pocket.fg"), POCKET).unwrap();
    let path = dir.join("study.fg");
    fs::write(&path, STUDY).unwrap();
    h.gui.open(path.to_str().unwrap());
    assert!(h.until(|g| g.fea_mesh_signature().is_some() && g.shell.place("fea:solve").is_some()));

    h.gui.ctx.add_plugin(DiscardOnRelease);
    assert!(h.click("fea:solve"), "{}", h.gui.shell.status);
    h.step();
    assert!(
        h.until(|g| g.shell.place("fea:result-max-stress").is_some()),
        "the press was lost to the discard pass: {}",
        h.gui.shell.status
    );
    assert!(
        h.gui.shell.status.starts_with("Solved in"),
        "{}",
        h.gui.shell.status
    );
    let _ = fs::remove_dir_all(&dir);
}
