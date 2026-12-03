//! Home's grid thumbnails (research/hosted/HOME.md §3.3), made by the client after a save and
//! kept beside the project: `<project>/.forgecad/thumbs/<path>.png`, with the hash of the text it
//! was drawn from in `<path>.png.hash`. The grid shows one only while its hash is the file's;
//! otherwise the type's icon, on a tile of the same size.
//!
//! H1 draws parts, assemblies and sheet metal (their meshes, the standard ¾ view, by `thumb.rs`
//! on a worker thread). Drawings, schematics, PCBs, symbol and footprint libraries, robots, CAM
//! documents, DWGs and other files get the type icon's tile on purpose until their 2D and
//! toolpath thumbnails land (§3.3's later rows).

use crate::shell::docs::DocKind;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

/// The thumbnail's side, in pixels.
pub const SIDE: u32 = 256;

/// How many thumbnails this process has written: Home looks again when it changes.
static MADE: AtomicU64 = AtomicU64::new(0);

pub fn made() -> u64 {
    MADE.load(Ordering::Relaxed)
}

/// A kind H1 draws a thumbnail of.
pub fn thumbable(k: DocKind) -> bool {
    matches!(k, DocKind::Part | DocKind::SheetMetal | DocKind::Assembly)
}

/// The text's hash, as the sidecar keeps it.
pub fn text_hash(bytes: &[u8]) -> u128 {
    crate::cache::hash(&[bytes])
}

/// The project a file belongs to: the repository it is in, else its own folder.
pub fn project_of(file: &Path) -> Option<PathBuf> {
    let dir = file.parent()?;
    let repo = dir.ancestors().find(|a| forge_dirs::fs::exists(a.join(".git")));
    Some(repo.unwrap_or(dir).to_path_buf())
}

/// The thumbnail's file and its sidecar's, for a document's file.
pub fn paths(file: &str) -> Option<(PathBuf, PathBuf)> {
    let f = Path::new(file);
    let root = project_of(f)?;
    let rel = f.strip_prefix(&root).ok()?.to_string_lossy().into_owned();
    let base = root.join(".forgecad").join("thumbs");
    Some((
        base.join(format!("{rel}.png")),
        base.join(format!("{rel}.png.hash")),
    ))
}

/// The thumbnail kept for this file, if it was drawn from the text the file holds now: its hash
/// and the picture.
pub fn lookup(file: &str) -> Option<(u128, crate::thumb::Image)> {
    let (png, side) = paths(file)?;
    let kept = forge_dirs::fs::read_to_string(&side).ok()?;
    let kept = u128::from_str_radix(kept.trim(), 16).ok()?;
    let text = forge_dirs::fs::read(file).ok()?;
    if text_hash(&text) != kept {
        return None;
    }
    let bytes = forge_dirs::fs::read(&png).ok()?;
    Some((kept, decode(&bytes)?))
}

/// An RGBA PNG of a square, back to its pixels.
pub fn decode(bytes: &[u8]) -> Option<crate::thumb::Image> {
    let mut d = png::Decoder::new(std::io::Cursor::new(bytes));
    d.set_transformations(png::Transformations::EXPAND);
    let mut r = d.read_info().ok()?;
    let mut buf = vec![0; r.output_buffer_size()?];
    let info = r.next_frame(&mut buf).ok()?;
    if info.width != info.height || info.bit_depth != png::BitDepth::Eight {
        return None;
    }
    let rgba = match info.color_type {
        png::ColorType::Rgba => buf[..info.buffer_size()].to_vec(),
        png::ColorType::Rgb => buf[..info.buffer_size()]
            .chunks(3)
            .flat_map(|c| [c[0], c[1], c[2], 255])
            .collect(),
        _ => return None,
    };
    Some(crate::thumb::Image {
        side: info.width,
        rgba,
    })
}

fn encode(img: &crate::thumb::Image) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    let mut e = png::Encoder::new(&mut out, img.side, img.side);
    e.set_color(png::ColorType::Rgba);
    e.set_depth(png::BitDepth::Eight);
    let mut w = e.write_header().map_err(|e| e.to_string())?;
    w.write_image_data(&img.rgba).map_err(|e| e.to_string())?;
    drop(w);
    Ok(out)
}

/// A binary STL's triangles as a mesh `thumb.rs` draws.
fn stl_mesh(b: &[u8]) -> (Vec<[f32; 3]>, Vec<[u32; 3]>) {
    let n = b
        .get(80..84)
        .map_or(0, |c| u32::from_le_bytes([c[0], c[1], c[2], c[3]])) as usize;
    let mut pos = Vec::with_capacity(n * 3);
    let mut tri = Vec::with_capacity(n);
    for k in 0..n {
        let Some(t) = b.get(84 + k * 50..84 + k * 50 + 50) else {
            break;
        };
        let f = |o: usize| f32::from_le_bytes([t[o], t[o + 1], t[o + 2], t[o + 3]]);
        let base = pos.len() as u32;
        for v in 0..3 {
            let o = 12 + v * 12;
            pos.push([f(o), f(o + 4), f(o + 8)]);
        }
        tri.push([base, base + 1, base + 2]);
    }
    (pos, tri)
}

/// Draws a saved document's thumbnail and keeps it (the picture first, then the sidecar, so a
/// half-made one never matches). Builds the text again: run on a worker thread only.
pub fn make(file: &str, src: &str) -> Result<(), String> {
    let kind = forge_lang::doc_kind::doc_kind(src);
    if !thumbable(kind) {
        return Ok(());
    }
    let (png_path, side_path) = paths(file).ok_or("no project folder for the thumbnail")?;
    let dir = Path::new(file).parent().map(Path::to_path_buf);
    let opts = forge_lang::Options {
        dir: dir.clone(),
        render: true,
        ..forge_lang::Options::default()
    };
    let (run, _) = forge_lang::run(src, opts, forge_lang::build::Cache::default());
    let mut o = forge_lang::meshfile::Options::new(forge_lang::meshfile::Format::Stl);
    // a thumbnail's tolerance: a 256 px picture shows nothing finer
    o.tol = 0.1;
    o.angle = 20.0;
    let stem = Path::new(file)
        .file_stem()
        .map_or_else(|| "part".into(), |s| s.to_string_lossy().into_owned());
    let e = forge_lang::meshfile::export(&run, &stem, dir.as_deref(), &o)?;
    let (pos, tri) = stl_mesh(&e.bytes);
    let grey = [0.62, 0.66, 0.72];
    let img = crate::thumb::render(
        &[crate::thumb::Mesh {
            pos: &pos,
            tri: &tri,
            colour: grey,
        }],
        SIDE,
        0.85,
    )
    .ok_or("nothing to draw")?;
    let bytes = encode(&img)?;
    if let Some(d) = png_path.parent() {
        forge_dirs::fs::create_dir_all(d).map_err(|e| format!("{}: {e}", d.display()))?;
    }
    let tmp = png_path.with_extension("png.tmp");
    forge_dirs::fs::write(&tmp, &bytes).map_err(|e| format!("{}: {e}", tmp.display()))?;
    forge_dirs::fs::rename(&tmp, &png_path).map_err(|e| format!("{}: {e}", png_path.display()))?;
    forge_dirs::fs::write(&side_path, format!("{:032x}\n", text_hash(src.as_bytes())))
        .map_err(|e| format!("{}: {e}", side_path.display()))?;
    MADE.fetch_add(1, Ordering::Relaxed);
    Ok(())
}

/// A served document's thumbnail sent to its server (`PUT /api/thumbs?path=&hash=`) with the hash
/// of the text saved, so the server's listing shows it to everyone who sees the file. Quiet when
/// the project is not served or the server can't be reached (the next save sends it again).
#[cfg(not(target_arch = "wasm32"))]
pub fn upload(file: &str, src: &str) {
    let f = Path::new(file);
    let Some(root) = f
        .ancestors()
        .skip(1)
        .find(|d| d.join(".forgecad").join("remote.toml").is_file())
    else {
        return;
    };
    let Some(Ok(remote)) = forge_remote::remote(root) else {
        return;
    };
    let Some((png, _)) = paths(file) else { return };
    let Ok(bytes) = std::fs::read(png) else { return };
    let Ok(rel) = f.strip_prefix(root) else { return };
    let rel = rel
        .components()
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .collect::<Vec<_>>()
        .join("/");
    let path = format!(
        "/api/thumbs?path={}&hash={:032x}",
        forge_remote::query_value(&rel),
        text_hash(src.as_bytes())
    );
    crate::tls::install();
    match forge_remote::http_bytes(&remote, "PUT", &path, Some(("image/png", &bytes))) {
        Ok((200, _)) => {}
        Ok((st, _)) => eprintln!("forge-app: {rel}'s thumbnail not stored on {}: {st}", remote.name),
        Err(why) => eprintln!("forge-app: {rel}'s thumbnail not sent: {why}"),
    }
}

/// After a save: the thumbnail drawn on a worker thread (never the UI's), so a save is no slower.
pub fn after_save(file: &str, src: &str) {
    #[cfg(not(target_arch = "wasm32"))]
    {
        let (file, src) = (file.to_string(), src.to_string());
        let _ = std::thread::Builder::new()
            .name("home-thumb".into())
            .spawn(move || match make(&file, &src) {
                Ok(()) => upload(&file, &src),
                Err(why) => eprintln!("forge-app: no thumbnail for {file}: {why}"),
            });
    }
    #[cfg(target_arch = "wasm32")]
    let _ = (file, src);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_thumbnail_is_kept_beside_the_project_and_matches_only_its_text() {
        let dir = std::env::temp_dir().join(format!("forge-home-thumb-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("plate.fg");
        let src =
            "sketch plan(on: xy) {\n  o = rect(corner: (0, 0), size: (60, 30))\n}\nbase = extrude(plan, 6)\n";
        std::fs::write(&file, src).unwrap();
        let f = file.to_str().unwrap();
        make(f, src).unwrap();
        let (png, side) = paths(f).unwrap();
        assert!(png.starts_with(dir.join(".forgecad/thumbs")), "{}", png.display());
        assert!(side.exists());
        let (_, img) = lookup(f).expect("a thumbnail for the text saved");
        assert_eq!(img.side, SIDE);
        assert!(img.rgba.chunks(4).any(|p| p[3] > 0), "something drawn");
        // the text changed since: no thumbnail shows
        std::fs::write(&file, format!("{src}# changed\n")).unwrap();
        assert!(lookup(f).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
