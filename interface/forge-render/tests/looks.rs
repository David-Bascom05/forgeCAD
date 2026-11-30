//! Looks in the view and in Render Studio (`look(..)`, decal.rs, render.wgsl, trace.wgsl). This
//! checks:
//! - the example's red top drawn red, its brass boss in the library's brass, its checker sides
//!   textured
//! - the decal over the red look blended into the look's red, not the part's grey
//! - a part without looks drawn to the very pixels it was
//! - the records as forge-lang placed them
//! - Render Studio's Looks fold listing them, and Paint Faces writing a look into the document
//!
//! A machine with no GPU has nothing to test here and says so.

use forge_render::camera::Camera;
use forge_render::decal::{Decals, draws_of, key_of, of_run_all};
use forge_render::gui::{Gui, Headless};
use forge_render::mesh::PartMesh;
use forge_render::render::{self, Offscreen, Overlay, Renderer, part_info};
use forge_render::scene::{Placement, Scene};
use std::path::PathBuf;

fn examples() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../examples/looks")
}

fn built() -> (PartMesh, Decals, forge_lang::Run) {
    let dir = examples();
    let src = std::fs::read_to_string(dir.join("looks_plate.fg")).unwrap();
    let opts = forge_lang::Options {
        dir: Some(dir.clone()),
        ..Default::default()
    };
    let run = forge_lang::run(&src, opts, Default::default()).0;
    assert!(run.ok(), "{:?}", run.errors);
    let mesh = forge_render::tess::build_part(run.body.as_ref().unwrap()).unwrap();
    let (lib, _) = forge_render::studio::appearance::Appearances::load(Some(&dir));
    let list = of_run_all(&run.looks, &run.decals, &lib);
    let decals = Decals {
        key: key_of(&list),
        list,
        outs: run.decals.clone(),
    };
    (mesh, decals, run)
}

fn renderer(parts: &[PartMesh], scene: &Scene, size: (u32, u32)) -> Option<Renderer> {
    let instance = render::native_instance();
    let (device, queue, adapter) = match render::block_on(render::open_device(&instance, None)) {
        Ok(x) => x,
        Err(e) => {
            eprintln!("skipped: {e}");
            return None;
        }
    };
    Some(Renderer::new(
        device,
        queue,
        adapter.get_info(),
        render::OFFSCREEN,
        size,
        parts,
        scene,
    ))
}

fn keep(rgb: &[u8], size: (u32, u32), name: &str) {
    let Ok(dir) = std::env::var("FORGE_UI_SHOTS") else {
        return;
    };
    std::fs::create_dir_all(&dir).unwrap();
    let f = std::fs::File::create(std::path::Path::new(&dir).join(format!("{name}.png"))).unwrap();
    let mut e = png::Encoder::new(std::io::BufWriter::new(f), size.0, size.1);
    e.set_color(png::ColorType::Rgb);
    e.set_depth(png::BitDepth::Eight);
    e.write_header().unwrap().write_image_data(rgb).unwrap();
}

fn shot(r: &mut Renderer, scene: &mut Scene, cam: &Camera, size: (u32, u32)) -> Vec<u8> {
    let target = Offscreen::new(&r.device, size);
    r.frame(&target.view, scene, cam, Overlay::default());
    r.wait();
    target.read_rgb(r)
}

fn count(rgb: &[u8], f: impl Fn(i32, i32, i32) -> bool) -> usize {
    rgb.as_chunks::<3>()
        .0
        .iter()
        .filter(|p| f(p[0] as i32, p[1] as i32, p[2] as i32))
        .count()
}

/// Red: the look's #B02020, lit.
fn red(r: i32, g: i32, b: i32) -> bool {
    r > g + 50 && r > b + 50 && (g - b).abs() < 40
}

/// The checker's blue squares.
fn blue(r: i32, g: i32, b: i32) -> bool {
    b > r + 50 && b > g + 20
}

#[test]
fn the_records_are_forge_langs() {
    let (_, decals, run) = built();
    // red, brass, the checker (box: one placement), then the logo
    assert_eq!(decals.list.len(), 4);
    assert!(decals.list[..3].iter().all(|d| d.look));
    assert!(!decals.list[3].look);
    assert_eq!(decals.list[0].faces, run.looks[0].faces);
    // the decal lies over the red look: drawn with it beneath (its index + 1 above bit 8)
    let draws = draws_of(&decals.list);
    let logo = draws.iter().find(|d| d.1 & 255 == 3).unwrap();
    assert_eq!(logo.1 >> 8, 1, "the red look under the logo");
    // a look with no texture carries no image; the checker's does
    assert!(decals.list[0].image.is_none());
    assert!(decals.list[2].image.is_some());
}

#[test]
fn looks_are_drawn_on_their_faces_and_only_there() {
    let (mesh, decals, _) = built();
    let parts = [mesh];
    let mut scene = Scene::new(&part_info(&parts), vec![Placement::at(0, [0.0; 3])]);
    let size = (640, 480);
    let Some(mut r) = renderer(&parts, &scene, size) else {
        return;
    };
    let (center, radius) = scene.bounds();
    let mut cam = Camera::fit(center, radius);
    cam.pitch = 0.6;
    cam.yaw = 0.4;
    let plain = shot(&mut r, &mut scene, &cam, size);
    r.set_decals(0, &decals);
    let with = shot(&mut r, &mut scene, &cam, size);
    keep(&with, size, "native-looks-plate-gpu");
    assert_eq!(count(&plain, red), 0);
    assert!(count(&with, red) > 2000, "{} red", count(&with, red));
    assert!(
        count(&with, blue) > 100,
        "{} blue: the checker on the sides",
        count(&with, blue)
    );
    // the boss: brass, yellower than the grey part
    // (brass's yellow: red and green near, blue well below; not the logo's orange)
    let yellow = |r: i32, g: i32, b: i32| r > b + 40 && g > b + 25 && (r - g).abs() < 45;
    assert!(count(&with, yellow) > count(&plain, yellow) + 300);
    // none again: the very pixels of before
    r.set_decals(0, &Decals::default());
    assert_eq!(plain, shot(&mut r, &mut scene, &cam, size));
}

fn settled(g: &Gui) -> bool {
    g.view.is_some() && g.fg.as_ref().is_some_and(|s| s.done == s.seq) && !g.loading()
}

/// The example copied (the app writes beside a file it opens).
fn copy(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("fg-looks-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    for e in std::fs::read_dir(examples()).unwrap().flatten() {
        std::fs::copy(e.path(), dir.join(e.file_name())).unwrap();
    }
    dir.join("looks_plate.fg")
}

#[test]
fn render_studio_lists_the_looks_and_paints_faces_into_the_document() {
    let mut h = match Headless::new((1400.0, 860.0), 1.0) {
        Ok(h) => h,
        Err(e) => {
            eprintln!("skipped: {e}");
            return;
        }
    };
    h.step();
    let file = copy("studio");
    h.gui.open(file.to_str().unwrap());
    assert!(h.until(settled), "never built: {}", h.gui.shell.status);
    assert_eq!(h.gui.shell.fg.as_ref().unwrap().looks.len(), 3);
    // each look is a row of the browser, where its statement is, under its own word
    let feats = &h.gui.shell.fg.as_ref().unwrap().feats;
    let at = |id: &str| feats.iter().position(|f| f.id == id).expect(id);
    for id in ["red", "brass", "sides"] {
        assert_eq!(feats[at(id)].kind, "look", "{id}");
    }
    assert!(at("boss") < at("red") && at("sides") < at("logo"));
    // its row double-clicked: Render Studio, the red look chosen in Looks; a shot for the review
    h.gui.fg_edit_feature("red");
    for _ in 0..10 {
        h.step();
    }
    assert_eq!(
        h.gui.shell.env,
        Some(forge_render::shell::env::EnvId::RenderStudio)
    );
    assert_eq!(h.gui.shell.studio.look_sel.as_deref(), Some("red"));
    for _ in 0..20 {
        h.step();
        std::thread::sleep(std::time::Duration::from_millis(15));
    }
    if let Ok(dir) = std::env::var("FORGE_UI_SHOTS") {
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(format!("{dir}/looks-studio-1400.png"), h.png().unwrap()).unwrap();
    }
    // a control's edit: one SetArg in the document
    h.gui.shell.studio.look_ops.push(forge_lang::error::Op::SetArg {
        id: "red".into(),
        arg: "rough".into(),
        text: "0.8".into(),
    });
    h.step();
    assert!(h.until(settled));
    let src = std::fs::read_to_string(&file).unwrap_or_default();
    let shown = &h.gui.shell.fg.as_ref().unwrap().source;
    assert!(
        shown.contains("rough: 0.8") || src.contains("rough: 0.8"),
        "{shown}"
    );
    // Paint Faces: a face clicked becomes a look of the brush's appearance
    let st = &mut h.gui.shell.studio;
    st.brush = Some("Brass".into());
    st.painting = true;
    st.paint_faces = true;
    let anchors = h.gui.fg_anchors.clone().expect("anchors");
    let k = anchors
        .faces
        .iter()
        .position(|a| a.as_deref() == Some("base.start"))
        .expect("the plate's bottom is named") as u32;
    h.gui
        .view
        .as_mut()
        .unwrap()
        .nav
        .selected
        .push((0, forge_render::render::Entity::Face(k)));
    h.step();
    assert!(h.until(settled));
    let src = &h.gui.shell.fg.as_ref().unwrap().source;
    // the brush's own look (brass, nothing else changed) took the face
    assert!(
        src.contains("brass = look(\"Brass\", on: faces(of: boss) + base.start)"),
        "{src}"
    );
}
