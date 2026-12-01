//! Decals in the view (research/render/decal.md): the example plate's logo drawn on its face, and
//! a part with no decal drawn to the very pixels it was without them. A machine with no GPU (CI
//! without lavapipe) has nothing to test here and says so.

use forge_render::camera::Camera;
use forge_render::decal::{Decals, key_of, of_run};
use forge_render::mesh::PartMesh;
use forge_render::render::{self, Offscreen, Overlay, Renderer, part_info};
use forge_render::scene::{Placement, Scene};
use std::path::PathBuf;

fn examples() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../examples/decal")
}

fn built(file: &str) -> (PartMesh, Decals) {
    let dir = examples();
    let src = std::fs::read_to_string(dir.join(file)).unwrap();
    let opts = forge_lang::Options {
        dir: Some(dir),
        ..Default::default()
    };
    let run = forge_lang::run(&src, opts, Default::default()).0;
    assert!(run.ok(), "{:?}", run.errors);
    let mesh = forge_render::tess::build_part(run.body.as_ref().unwrap()).unwrap();
    let list = of_run(&run.decals);
    assert_eq!(list.len(), run.decals.len(), "every decal's image decodes");
    let decals = Decals {
        key: key_of(&list),
        list,
        outs: run.decals.clone(),
    };
    (mesh, decals)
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

/// `FORGE_UI_SHOTS=DIR`: the picture as a PNG there.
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

/// Pixels of the logo's orange rim (232, 118, 34), lit.
fn orange(rgb: &[u8]) -> usize {
    rgb.as_chunks::<3>()
        .0
        .iter()
        .filter(|p| p[0] as i32 > p[1] as i32 + 40 && p[1] as i32 > p[2] as i32 + 30)
        .count()
}

#[test]
fn the_plates_logo_is_drawn_on_its_face_and_only_there() {
    let (mesh, decals) = built("plate_logo.fg");
    let parts = [mesh];
    let mut scene = Scene::new(&part_info(&parts), vec![Placement::at(0, [0.0; 3])]);
    let size = (640, 480);
    let Some(mut r) = renderer(&parts, &scene, size) else {
        return;
    };
    let (center, radius) = scene.bounds();
    let mut cam = Camera::fit(center, radius);
    cam.pitch = 1.2;
    let plain = shot(&mut r, &mut scene, &cam, size);
    r.set_decals(0, &decals);
    let with = shot(&mut r, &mut scene, &cam, size);
    keep(&with, size, "native-decal-plate-gpu");
    assert_eq!(orange(&plain), 0);
    assert!(orange(&with) > 200, "{} orange pixels", orange(&with));
    // set to none again: the very pixels of before
    r.set_decals(0, &Decals::default());
    let again = shot(&mut r, &mut scene, &cam, size);
    assert_eq!(plain, again);
}

#[test]
fn the_cans_label_wraps_round_it() {
    let (mesh, decals) = built("can_label.fg");
    let parts = [mesh];
    let mut scene = Scene::new(&part_info(&parts), vec![Placement::at(0, [0.0; 3])]);
    let size = (240, 320);
    let Some(mut r) = renderer(&parts, &scene, size) else {
        return;
    };
    let (center, radius) = scene.bounds();
    // from four sides, level: the label faces one of them
    let mut best = 0;
    for k in 0..4 {
        let mut cam = Camera::fit(center, radius);
        cam.yaw = k as f32 * std::f32::consts::FRAC_PI_2;
        cam.pitch = 0.1;
        r.set_decals(0, &Decals::default());
        let plain = shot(&mut r, &mut scene, &cam, size);
        r.set_decals(0, &decals);
        let with = shot(&mut r, &mut scene, &cam, size);
        let differ = plain
            .as_chunks::<3>()
            .0
            .iter()
            .zip(with.as_chunks::<3>().0)
            .filter(|(a, b)| a != b)
            .count();
        if differ > best {
            keep(&with, size, "native-decal-can-gpu");
        }
        best = best.max(differ);
    }
    let differ = best;
    assert!(differ > 2000, "only {differ} pixels changed");
}
