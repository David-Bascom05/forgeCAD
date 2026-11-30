//! Create › Decal as a person uses it (research/render/decal.md): the button, the face picked on
//! the part, the image chosen beside it, OK; then the decal in the browser, selected, its grips on
//! the model, and a drag of its centre written as params. `FORGE_UI_SHOTS=DIR` writes the shots
//! (research/ui-audit/decal/ holds a set). A machine with no GPU has nothing to test here.

use forge_render::gui::Headless;
use std::path::{Path, PathBuf};

const PLATE: &str = "shared L = 60
shared W = 30
shared t = 6
sketch plan(on: xy) {
  outline = rect(corner: (0, 0), size: (L, W))
}
base = extrude(plan, t)
";

fn examples() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../examples/decal")
}

fn ready(g: &forge_render::gui::Gui) -> bool {
    g.fg_anchors.is_some()
        && g.view.is_some()
        && g.fg
            .as_ref()
            .is_some_and(|s| s.done == s.seq && s.whole >= s.changed)
}

fn open(text: &str, tag: &str, size: (f32, f32)) -> Option<(Headless, PathBuf)> {
    let dir = std::env::temp_dir().join(format!("fg-decal-ui-{}-{tag}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    for f in ["logo.png", "label.png"] {
        std::fs::copy(examples().join(f), dir.join(f)).unwrap();
    }
    let file = dir.join("p.fg");
    std::fs::write(&file, text).unwrap();
    let mut h = match Headless::new(size, 1.0) {
        Ok(h) => h,
        Err(e) => {
            eprintln!("skipped: {e}");
            return None;
        }
    };
    h.step();
    h.gui.open(file.to_str().unwrap());
    assert!(h.until(ready), "never ready: {}", h.gui.shell.status);
    for _ in 0..3 {
        h.step();
    }
    Some((h, file))
}

fn shot(h: &Headless, name: &str) {
    if let Ok(dir) = std::env::var("FORGE_UI_SHOTS") {
        std::fs::create_dir_all(&dir).unwrap();
        if let Ok(png) = h.png() {
            std::fs::write(Path::new(&dir).join(format!("{name}.png")), png).unwrap();
        }
    }
}

/// Clicks where this place in the world is on screen, once the view knows what's under it.
fn point_at(h: &mut Headless, world: [f32; 3]) {
    assert!(h.until(|g| g.view.as_ref().is_some_and(|v| !v.nav.moving())));
    let (cam, size) = h.gui.shell.camera.unwrap();
    let on = cam.pixel_of(world, size.0, size.1).unwrap();
    let r = h.gui.shell.view_rect;
    h.move_to(r.min.x + on.0, r.min.y + on.1);
    assert!(h.settle_hover(), "no pick: {}", h.gui.shell.status);
    h.button(true);
    h.step();
    h.button(false);
    for _ in 0..10 {
        h.step();
    }
}

fn src(h: &Headless) -> String {
    h.gui.fg.as_ref().unwrap().src.clone()
}

#[test]
fn create_decal_places_the_logo_on_the_face_picked() {
    for (size, tag) in [((1400.0, 860.0), "1400"), ((1024.0, 700.0), "1024")] {
        let Some((mut h, file)) = open(PLATE, tag, size) else {
            return;
        };
        // the ribbon's Create group, folded into its menu where the window is narrow
        if !h.click("tool:Decal") {
            assert!(h.click("ribbon:group:Create"), "no Create group");
            h.step();
            assert!(h.click("tool:Decal"), "no Decal button");
        }
        assert!(
            h.until(|g| g.shell.fg.as_ref().is_some_and(|p| p.tool.is_some())),
            "no form: {}",
            h.gui.shell.status
        );
        h.step();
        // the top face, then the image beside the part
        point_at(&mut h, [40.0, 20.0, 6.0]);
        {
            let t = h.gui.shell.fg.as_mut().unwrap().tool.as_mut().unwrap();
            assert_eq!(t.slots[0].picks, ["base.end"], "{:?}", t.slots);
            assert!(
                t.options_of("image")
                    .is_some_and(|o| o.contains(&"logo.png".to_string())),
                "the images beside the part are offered"
            );
            t.words.iter_mut().find(|w| w.0 == "image").unwrap().1 = "logo.png".into();
            t.params.iter_mut().find(|p| p.name == "width").unwrap().text = "16".into();
        }
        // the preview's decal is the logo, drawn
        assert!(h.until(|g| ready(g) && g.fg_decals.outs.first().is_some_and(|d| d.file == "logo.png")));
        for _ in 0..4 {
            h.step();
        }
        shot(&h, &format!("native-decal-dialog-{tag}"));
        assert!(h.click("fg:tool:ok"));
        h.step();
        assert!(h.until(ready));
        let text = src(&h);
        assert!(
            text.contains(
                "decal1 = decal(\"logo.png\", on: base.end, width: width, rotate: turn, opacity: opacity)"
            ),
            "{text}"
        );
        assert!(text.contains("param decal1.width = 16"), "{text}");
        // the browser lists it; selected, its grips are on the model
        let p = h.gui.shell.fg.as_ref().unwrap();
        assert!(p.feats.iter().any(|f| f.id == "decal1" && f.kind == "decal"));
        h.gui.shell.fg.as_mut().unwrap().selected = Some("decal1".into());
        for _ in 0..4 {
            h.step();
        }
        assert!(h.gui.shell.fg_decal.is_some(), "no grips");
        shot(&h, &format!("native-decal-selected-{tag}"));
        // the build is the plate's: nothing of its geometry changed
        let dir = file.parent().unwrap().to_path_buf();
        let run = forge_lang::run(
            &text,
            forge_lang::Options {
                dir: Some(dir),
                ..Default::default()
            },
            Default::default(),
        )
        .0;
        assert_eq!(run.decals.len(), 1);
        assert!((run.measure.unwrap().volume - 60.0 * 30.0 * 6.0).abs() < 1e-6);
    }
}

#[test]
fn dragging_the_centre_grip_writes_the_decals_own_params() {
    let text = format!("{PLATE}logo = decal(\"logo.png\", on: base.end, width: 12)\n");
    let Some((mut h, _)) = open(&text, "drag", (1400.0, 860.0)) else {
        return;
    };
    h.gui.shell.fg.as_mut().unwrap().selected = Some("logo".into());
    for _ in 0..4 {
        h.step();
    }
    assert!(h.gui.shell.fg_decal.is_some(), "no grips");
    let at = h.placed("decal:move").expect("the centre grip").center();
    h.move_to(at.x, at.y);
    h.step();
    h.button(true);
    h.step();
    for k in 1..=10 {
        h.move_to(at.x + 6.0 * k as f32, at.y);
        h.step();
    }
    h.button(false);
    h.step();
    assert!(h.until(ready));
    let text = src(&h);
    assert!(text.contains("at: (at_x, at_y)"), "{text}");
    assert!(text.contains("param logo.at_x = "), "{text}");
    shot(&h, "native-decal-dragged-1400");
}
