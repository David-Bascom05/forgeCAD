//! Home's clicks survive egui's discard pass: egui may run a frame's UI twice, the second time with
//! the input already taken, and what a click asked for in the first pass must stand (#167 found a
//! press lost that way in the FEA editor). The narrow Places chip and a place in its list, a
//! section chip and New's menu, each clicked with a discard pass forced on every click.
use forge_render::gui::Headless;
use forge_render::shell::home::documents::Place;

/// Asks for a discard pass at the end of every pass that saw a pointer button come up, and counts
/// them (a test that forced none would prove nothing).
struct DiscardOnRelease;

static FORCED: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

impl egui::Plugin for DiscardOnRelease {
    fn debug_name(&self) -> &'static str {
        "discard on release"
    }

    fn on_end_pass(&mut self, ui: &mut egui::Ui) {
        if ui.input(|i| i.pointer.any_released()) {
            ui.ctx().request_discard("a test's discard pass on a click");
            FORCED.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        }
    }
}

fn app(size: (f32, f32)) -> Option<Headless> {
    forge_render::plat::NO_PICKER.store(true, std::sync::atomic::Ordering::Relaxed);
    let mut h = Headless::new(size, 1.0).ok()?;
    for _ in 0..3 {
        h.step();
    }
    h.gui.ctx.add_plugin(DiscardOnRelease);
    Some(h)
}

#[test]
fn narrow_places_and_a_place_survive_a_discard_pass() {
    let Some(mut h) = app((480.0, 800.0)) else {
        eprintln!("no GPU adapter: skipped");
        return;
    };
    let d = forge_dirs::temp_dir().join(format!("forge-home-discard-{}", forge_dirs::process_id()));
    std::fs::create_dir_all(&d).unwrap();
    let root = d.to_string_lossy().into_owned();
    h.gui.shell.home.docs.folders.push(root.clone());
    h.step();
    assert!(h.gui.shell.home_active());
    // the chip opens the list, once
    assert!(h.click("docs:places"));
    h.step();
    assert!(
        h.gui.shell.home.docs.places_open,
        "the Places chip's press was lost"
    );
    // a place in it: taken, and the list closed behind it
    let key = format!("docs:place:folder:{}", d.file_name().unwrap().to_string_lossy());
    assert!(h.placed(&key).is_some(), "the folder in the list");
    assert!(h.click(&key));
    h.step();
    assert_eq!(
        h.gui.shell.home.docs.place,
        Place::Folder(root),
        "the place's press was lost"
    );
    // a section chip
    assert!(h.click("home:nav:account"));
    h.step();
    assert_eq!(
        format!("{:?}", h.gui.shell.home.section),
        "Account",
        "the section chip's press was lost"
    );
    assert!(forced() >= 3, "no discard pass was forced");
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn new_and_its_part_survive_a_discard_pass() {
    let Some(mut h) = app((1400.0, 860.0)) else {
        eprintln!("no GPU adapter: skipped");
        return;
    };
    assert!(h.click("docs:new"));
    h.step();
    assert!(h.gui.shell.home.docs.new_menu, "New's press was lost");
    assert!(h.placed("docs:new:part").is_some());
    assert!(h.click("docs:new:part"));
    for _ in 0..3 {
        h.step();
    }
    assert!(
        h.gui.fg.is_some(),
        "New › Part's press was lost: {}",
        h.gui.shell.status
    );
    assert!(!h.gui.shell.home_active());
    assert!(forced() >= 2, "no discard pass was forced");
}

fn forced() -> usize {
    FORCED.load(std::sync::atomic::Ordering::Relaxed)
}
