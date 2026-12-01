//! File › Export STEP, headless: a part is offered as `NAME.step` (AP214, or AP242 when asked;
//! the host then asks where natively, or downloads in a page); a sheet part with a flat pattern
//! as one zip of its STEP files; a part that doesn't build is not exported, and says why.

use forge_render::gui::{Gui, Headless};
use forge_render::shell::Action;

const PLATE: &str = "sketch s(on: xy) {
  r = rect(corner: (0, 0), size: (60, 30))
}
plate = extrude(s, 6)
";
const SHEET: &str = "shared t = 2
sketch plan(on: xy) {
  outline = rect(corner: (0, 0), size: (40, 30))
}
base = sheet(plan, t: t, r: 2, bend: kfactor(ratio(0.4)))
up = flange(base.edge(plan.outline[1]), height: 30)
flat = unfold(base, on: offset(base.bottom, 80))
";
const BROKEN: &str = "sketch s(on: xy) {
  r = rect(corner: (0, 0), size: (60, 30))
}
plate = extrude(s, 6)
round = fillet(edges(of: plate), 50)
";

fn built(g: &Gui) -> bool {
    g.view.is_some() && g.fg.as_ref().is_some_and(|s| s.done == s.seq)
}

fn open(h: &mut Headless, d: &std::path::Path, name: &str, text: &str) {
    let f = d.join(name);
    std::fs::write(&f, text).unwrap();
    let _ = std::fs::remove_file(forge_lang::undo::log_path(&f));
    h.gui.open(f.to_str().unwrap());
    assert!(h.until(built), "{}", h.gui.shell.status);
}

/// `FORGE_UI_SHOTS=DIR` keeps the picture.
fn shot(h: &mut Headless, name: &str) {
    if let Some(d) = std::env::var("FORGE_UI_SHOTS").ok().map(std::path::PathBuf::from) {
        std::fs::create_dir_all(&d).unwrap();
        if let Ok(png) = h.png() {
            std::fs::write(d.join(format!("native-{name}.png")), png).unwrap();
        }
    }
}

fn export(h: &mut Headless, ap242: bool) {
    h.gui.shell.offer = None;
    h.gui.shell.out.push(Action::ExportStep(ap242));
    h.step();
    h.step();
}

#[test]
fn a_part_is_offered_as_step_and_a_broken_one_says_why() {
    let Ok(mut h) = Headless::new((1200.0, 800.0), 1.0) else {
        eprintln!("no GPU adapter: skipped");
        return;
    };
    let d = std::env::temp_dir().join(format!("fg-export-step-{}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    h.step();
    open(&mut h, &d, "plate.fg", PLATE);
    // File › Export STEP… and its AP242 twin, offered for the part
    assert!(h.click("file"), "no File menu");
    for _ in 0..20 {
        h.step();
    }
    assert!(h.gui.shell.place("file-menu:Export STEP…").is_some());
    shot(&mut h, "file-export-step");
    h.gui.shell.file_menu = false;
    h.step();
    export(&mut h, false);
    let o = h.gui.shell.offer.clone().expect("the STEP offered");
    assert_eq!((o.name.as_str(), o.ext), ("plate.step", "step"));
    let text = String::from_utf8(o.bytes.clone()).unwrap();
    assert!(text.starts_with("ISO-10303-21;"), "{}", &text[..40]);
    assert!(text.contains("AUTOMOTIVE_DESIGN"), "AP214's schema");
    export(&mut h, true);
    let o = h.gui.shell.offer.clone().expect("the AP242 STEP offered");
    assert!(String::from_utf8_lossy(&o.bytes).contains("AP242_MANAGED_MODEL_BASED_3D_ENGINEERING"));
    // a sheet with its flat pattern: both, in one zip
    open(&mut h, &d, "bracket.fg", SHEET);
    export(&mut h, false);
    let o = h.gui.shell.offer.clone().expect("the zip offered");
    assert_eq!((o.name.as_str(), o.ext), ("bracket-step.zip", "zip"));
    let files = forge_mesh::zip::read(&o.bytes, 1 << 24).unwrap();
    let names: Vec<&str> = files.iter().map(|f| f.0.as_str()).collect();
    assert_eq!(names, ["bracket.step", "bracket-flat.step"]);
    // a part that doesn't build: nothing offered, and why
    open(&mut h, &d, "broken.fg", BROKEN);
    export(&mut h, false);
    assert!(h.gui.shell.offer.is_none());
    assert!(
        h.gui.shell.status.starts_with("Not exported: "),
        "{}",
        h.gui.shell.status
    );
}
