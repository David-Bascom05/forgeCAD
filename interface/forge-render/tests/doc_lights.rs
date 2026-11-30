//! A document's lights (`lights(..)`, look.rs, gui.rs, shell/studio_env.rs). This checks:
//! - forge-lang's style words are this crate's lighting styles
//! - a style with its changes, as the viewport's lighting
//! - Render Studio's word for each of its lighting choices, both ways
//! - headless: the view takes the document's lights; with none, the app's own (unchanged); a
//!   part with lights draws differently; double-clicking the browser row opens Render Studio
//!
//! With FORGE_UI_SHOTS=DIR it also saves the view lit both ways and Render Studio's Lighting fold.

use forge_render::gui::{Gui, Headless};
use forge_render::look;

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
";

#[test]
fn the_languages_styles_are_the_renderers() {
    let ids: Vec<&str> = look::lightings().iter().map(|l| l.id.as_str()).collect();
    assert_eq!(ids, forge_lang::lights::STYLES);
}

#[test]
fn a_style_with_its_changes() {
    let src = format!(
        "{PART}scene = lights(style: \"two_lights\", key: {{dir: (0, 0, 1), frame: \"world\"}}, fill: {{colour: \"#FF0000\", strength: 0.4}})\n"
    );
    let r = forge_lang::run(&src, Default::default(), Default::default()).0;
    assert!(r.ok(), "{:?}", r.errors);
    let l = look::doc_lighting(r.lights.as_ref().unwrap());
    let base = look::lighting("two_lights");
    assert_eq!(l.key.dir, [0.0, 0.0, 1.0]);
    assert!(!l.key.eye);
    assert_eq!(l.key.colour, base.key.colour, "the style's where not given");
    assert_eq!(l.key.strength, base.key.strength);
    assert_eq!(l.fill.colour, [1.0, 0.0, 0.0]);
    assert_eq!(l.fill.strength, 0.4);
    assert_eq!((l.room_low, l.spec), (base.room_low, base.spec));
}

#[test]
fn studio_words_go_both_ways() {
    use forge_render::shell::studio_env::{light_index, light_word, lights};
    let n = lights().len();
    assert_eq!(light_index("softbox"), (0, None));
    assert_eq!(light_index("SoftBox"), (0, None));
    for k in 0..n - 1 {
        let w = light_word(k, "");
        assert_eq!(light_index(&w).0, k, "{w}");
    }
    assert_eq!(light_index("/tmp/x.hdr"), (n - 1, Some("/tmp/x.hdr".to_string())));
    assert_eq!(light_word(n - 1, "/tmp/x.hdr"), "/tmp/x.hdr");
}

fn settled(g: &Gui) -> bool {
    g.view.is_some() && g.fg.as_ref().is_some_and(|s| s.done == s.seq) && !g.loading()
}

fn open(src: &str, name: &str) -> Option<Headless> {
    let mut h = match Headless::new((1400.0, 860.0), 1.0) {
        Ok(h) => h,
        Err(e) => {
            eprintln!("skipped: {e}");
            return None;
        }
    };
    let dir = std::env::temp_dir().join(format!("fg-lights-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("part.fg");
    std::fs::write(&file, src).unwrap();
    h.step();
    h.gui.open(&file.to_string_lossy());
    assert!(h.until(settled), "never built: {}", h.gui.shell.status);
    for _ in 0..3 {
        h.step();
    }
    Some(h)
}

#[test]
fn the_view_takes_the_documents_lights() {
    let Some(plain) = open(PART, "plain") else { return };
    let app = plain.gui.shell.settings.look();
    let seen = |h: &Headless| h.gui.view.as_ref().unwrap().renderer.look.clone();
    // none: the app's own, exactly as before
    assert_eq!(seen(&plain).lighting, app.lighting);
    let lit_src = format!("{PART}scene = lights(style: \"dark_sky\")\n");
    let Some(mut lit) = open(&lit_src, "lit") else {
        return;
    };
    assert_eq!(seen(&lit).lighting, *look::lighting("dark_sky"));
    let (a, b) = (plain.png().unwrap(), lit.png().unwrap());
    assert_ne!(a, b, "lit otherwise");
    if let Ok(out) = std::env::var("FORGE_UI_SHOTS") {
        std::fs::create_dir_all(&out).unwrap();
        std::fs::write(format!("{out}/lights-app.png"), &a).unwrap();
        std::fs::write(format!("{out}/lights-document-dark-sky.png"), &b).unwrap();
    }
    // the browser lists them; a double click opens Render Studio, where they are set
    let rows = &lit.gui.shell.fg.as_ref().unwrap().feats;
    assert!(
        rows.iter().any(|r| r.id == "scene" && r.kind == "lights"),
        "a browser row"
    );
    lit.gui.fg_edit_feature("scene");
    for _ in 0..8 {
        lit.step();
    }
    assert_eq!(
        lit.gui.shell.env,
        Some(forge_render::shell::env::EnvId::RenderStudio),
        "{}",
        lit.gui.shell.status
    );
    assert_eq!(lit.gui.shell.studio.doc_style, "dark_sky");
    if let Ok(out) = std::env::var("FORGE_UI_SHOTS") {
        lit.step();
        assert!(lit.click("studio:fold:light"), "the Lighting fold");
        for _ in 0..20 {
            lit.step();
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        std::fs::write(format!("{out}/lights-render-studio.png"), lit.png().unwrap()).unwrap();
    }
}

#[test]
fn the_studio_takes_the_documents_studio_lighting() {
    let src = format!("{PART}scene = lights(studio: \"softbox\", turn: 45deg, strength: 2, exposure: -1)\n");
    let Some(mut h) = open(&src, "studio") else { return };
    h.gui.shell.studio.light = 1;
    h.gui.shell.out.push(forge_render::shell::Action::EnterEnv(
        forge_render::shell::env::EnvId::RenderStudio,
    ));
    for _ in 0..8 {
        h.step();
    }
    let st = &h.gui.shell.studio;
    assert_eq!(st.light, 0, "the softbox");
    assert!((st.turn_deg - 45.0).abs() < 1e-4);
    assert_eq!((st.strength, st.exposure), (2.0, -1.0));
}
