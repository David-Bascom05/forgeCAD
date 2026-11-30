//! Camera paths in the app (`camera_path`, gui_record.rs, shell/capture.rs), headless:
//! - a recording follows the path: as many frames as its seconds at the rate, the same twice
//! - the preview puts the view where the path is, from a strip at the view's foot (Done, Esc)
//! - Add Key Here writes the view's camera into the path's keys as one edit
//! - New Path adds a path
//!
//! With FORGE_UI_SHOTS=DIR it also saves the Capture settings with a path chosen, at the three
//! STANDARD.md sizes, for the UX review (§11).

use forge_render::gui::{Gui, Headless};
use forge_render::shell::capture::{Capture, Format, Size};

const PART: &str = "shared L = 60
shared W = 30
shared t = 6
sketch plan(on: xy) {
  outline = rect(corner: (0, 0), size: (L, W))
}
base = extrude(plan, t)
sketch top(on: base.end) {
  c = circle((L / 2, W / 2), 8)
}
boss = extrude(top.c, 10)
tour = camera_path(seconds: 2, keys: [{t: 0, view: \"iso\"}, {t: 1, view: \"front\"},
                                      {t: 2, view: \"iso\", turns: 1}])
";

fn settled(g: &Gui) -> bool {
    g.view.is_some() && g.fg.as_ref().is_some_and(|s| s.done == s.seq) && !g.loading()
}

fn scratch(name: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("fg-campath-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn open(size: (f32, f32), name: &str) -> Option<(Headless, std::path::PathBuf)> {
    let mut h = match Headless::new(size, 1.0) {
        Ok(h) => h,
        Err(e) => {
            eprintln!("skipped: {e}");
            return None;
        }
    };
    let dir = scratch(name);
    let file = dir.join("tour.fg");
    std::fs::write(&file, PART).unwrap();
    h.step();
    h.gui.open(&file.to_string_lossy());
    assert!(h.until(settled), "never built: {}", h.gui.shell.status);
    assert_eq!(
        h.gui.shell.fg.as_ref().unwrap().campaths.len(),
        1,
        "the path is read"
    );
    Some((h, dir))
}

fn until_done(h: &mut Headless) {
    let start = std::time::Instant::now();
    h.step();
    while h.gui.capture_busy() {
        h.step();
        assert!(start.elapsed().as_secs() < 300, "capture never ended");
    }
}

fn listed(dir: &std::path::Path) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|n| n.contains("frames"))
        .collect();
    v.sort();
    v
}

#[test]
fn a_recording_follows_the_path() {
    let Some((mut h, dir)) = open((1000.0, 700.0), "record") else {
        return;
    };
    let out = dir.join("out");
    std::fs::create_dir_all(&out).unwrap();
    let before = h.gui.view.as_ref().unwrap().nav.camera;
    for _ in 0..2 {
        h.gui
            .capture_command(&format!(
                "record 160x96 fps=10 frames path=tour out={}/run",
                out.display()
            ))
            .unwrap();
        // a second run to a fresh folder, to compare
        until_done(&mut h);
        std::fs::rename(
            out.join("run"),
            out.join(format!("frames-{}", listed(&out).len())),
        )
        .unwrap();
    }
    let runs = listed(&out);
    assert_eq!(runs.len(), 2, "{runs:?}");
    let read = |k: usize| {
        let d = out.join(&runs[k]);
        let mut names: Vec<String> = std::fs::read_dir(&d)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
            .iter()
            .map(|n| std::fs::read(d.join(n)).unwrap())
            .collect::<Vec<_>>()
    };
    let (a, b) = (read(0), read(1));
    // 2 s at 10 fps
    assert_eq!(a.len(), 20);
    assert_eq!(a, b, "a path's recording is deterministic");
    assert_ne!(a[0], a[10], "iso then front");
    assert!(
        h.gui.shell.capture.last.starts_with("Recorded 20 frames"),
        "{}",
        h.gui.shell.capture.last
    );
    // the view given back as it was
    assert_eq!(h.gui.view.as_ref().unwrap().nav.camera, before);
    // a path the document doesn't have is refused, nothing written
    h.gui.capture_command("record frames path=nope").unwrap();
    until_done(&mut h);
    assert!(
        h.gui.shell.capture.last.contains("no camera path \"nope\""),
        "{}",
        h.gui.shell.capture.last
    );
}

#[test]
fn the_preview_puts_the_view_on_the_path() {
    let Some((mut h, _dir)) = open((1000.0, 700.0), "preview") else {
        return;
    };
    let c = &mut h.gui.shell.capture;
    c.path = Some("tour".into());
    c.preview_t = 1.0;
    c.preview_seek = true;
    h.step();
    let cam = h.gui.view.as_ref().unwrap().nav.camera;
    // front: the eye on -y, level
    assert!(
        (cam.yaw.to_degrees() + 90.0).abs() < 1e-3,
        "{}",
        cam.yaw.to_degrees()
    );
    assert!(cam.pitch.abs() < 1e-5);
    // the browser lists the path where its statement is; its double click opens Capture on it
    let rows = &h.gui.shell.fg.as_ref().unwrap().feats;
    let at = rows.iter().position(|r| r.id == "tour").expect("a browser row");
    assert_eq!(rows[at].kind, "camera_path");
    assert_eq!(at, rows.len() - 1, "after boss, as written");
    h.gui.shell.capture.path = None;
    h.gui.fg_edit_feature("tour");
    assert!(h.gui.shell.capture.settings_open);
    assert_eq!(h.gui.shell.capture.path.as_deref(), Some("tour"));
    // the preview is a strip at the view's foot, not the settings window over the view
    assert!(h.gui.shell.capture.strip);
    for _ in 0..3 {
        h.step();
    }
    let place = |h: &Headless, n: &str| h.gui.shell.places.iter().find(|p| p.0 == n).map(|p| p.1);
    let strip = place(&h, "capture:strip").expect("the strip");
    let v = h.gui.shell.view_rect;
    assert!(place(&h, "capture:settings").is_none(), "the window is hidden");
    assert!(strip.bottom() <= v.bottom() && strip.top() > v.center().y + v.height() * 0.3);
    // Done: the settings again; choosing the path again opens the strip; Esc steps back
    assert!(h.click("capture:done"));
    h.step();
    assert!(!h.gui.shell.capture.strip && h.gui.shell.capture.settings_open);
    h.step();
    assert!(place(&h, "capture:settings").is_some());
    h.gui.fg_edit_feature("tour");
    h.step();
    h.key(egui::Key::Escape);
    h.step();
    assert!(!h.gui.shell.capture.strip && h.gui.shell.capture.settings_open);
}

#[test]
fn add_key_here_writes_the_view_into_the_keys() {
    let Some((mut h, dir)) = open((1000.0, 700.0), "addkey") else {
        return;
    };
    let c = &mut h.gui.shell.capture;
    c.path = Some("tour".into());
    c.preview_t = 0.5;
    c.asks.push(Capture::AddKey);
    h.step();
    assert!(h.until(settled), "never rebuilt: {}", h.gui.shell.status);
    let src = h.gui.shell.fg.as_ref().unwrap().source.clone();
    let p = &h.gui.shell.fg.as_ref().unwrap().campaths[0];
    assert_eq!(p.keys.len(), 4, "{src}");
    assert_eq!(p.keys[1].t, 0.5);
    assert!(p.keys[1].yaw.is_some() && p.keys[1].dist.is_some(), "{src}");
    // the others as written
    assert!(src.contains("{t: 1, view: \"front\"}"), "{src}");
    // New Path: a second path, chosen
    h.gui.shell.capture.asks.push(Capture::NewPath);
    h.step();
    assert!(h.until(settled), "never rebuilt: {}", h.gui.shell.status);
    let f = h.gui.shell.fg.as_ref().unwrap();
    assert_eq!(f.campaths.len(), 2, "{}", f.source);
    assert_eq!(f.campaths[1].id, "camera1");
    assert_eq!(h.gui.shell.capture.path.as_deref(), Some("camera1"));
    drop(dir);
}

#[test]
fn shots_of_camera_paths() {
    let Ok(out) = std::env::var("FORGE_UI_SHOTS") else {
        return;
    };
    std::fs::create_dir_all(&out).unwrap();
    for (w, hh) in [(1400.0, 860.0), (1600.0, 1000.0), (1024.0, 700.0)] {
        let Some((mut h, _dir)) = open((w, hh), &format!("shot{w}")) else {
            return;
        };
        let c = &mut h.gui.shell.capture;
        c.settings_open = true;
        c.size = Size::Hd;
        c.format = Format::Mp4;
        for _ in 0..20 {
            h.step();
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        std::fs::write(format!("{out}/campath-turntable-{w}.png"), h.png().unwrap()).unwrap();
        let c = &mut h.gui.shell.capture;
        c.path = Some("tour".into());
        (c.strip, c.preview_t, c.preview_seek) = (true, 0.6, true);
        for _ in 0..20 {
            h.step();
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        std::fs::write(format!("{out}/campath-preview-{w}.png"), h.png().unwrap()).unwrap();
    }
}
