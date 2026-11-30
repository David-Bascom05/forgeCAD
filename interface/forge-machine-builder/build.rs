//! Embeds the built-in machines' body parts (kernel/forge-machine/parts/**.fg) so a clone of a
//! built-in machine can carry its real parts to the user's or project's folder; and each shipped
//! model folder's index (kernel/forge-machine/data/models/<maker>/<machine>/models.toml, plain
//! text, its ledger of what the checked bodies leave out, each mesh's sag; not its envelopes,
//! which the records carry), so certification reads the same on every platform whether or not
//! the meshes are there.
use std::fmt::Write;
use std::path::Path;

fn walk(dir: &Path, rel: &str, out: &mut Vec<(String, String)>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    let mut es: Vec<_> = rd.filter_map(|e| e.ok()).collect();
    es.sort_by_key(|e| e.file_name());
    for e in es {
        let n = e.file_name().to_string_lossy().into_owned();
        let p = e.path();
        let r = if rel.is_empty() {
            n.clone()
        } else {
            format!("{rel}/{n}")
        };
        if p.is_dir() {
            walk(&p, &r, out);
        } else if n.ends_with(".fg") {
            out.push((format!("parts/{r}"), p.display().to_string()));
        }
    }
}

fn main() {
    let root =
        Path::new(&std::env::var("CARGO_MANIFEST_DIR").unwrap()).join("../../kernel/forge-machine/parts");
    println!("cargo:rerun-if-changed={}", root.display());
    let mut files = Vec::new();
    walk(&root, "", &mut files);
    let mut out = String::from("pub const PARTS: &[(&str, &str)] = &[\n");
    for (rel, abs) in &files {
        println!("cargo:rerun-if-changed={abs}");
        writeln!(out, "    ({rel:?}, include_str!({abs:?})),").unwrap();
    }
    out.push_str("];\n");
    std::fs::write(
        Path::new(&std::env::var("OUT_DIR").unwrap()).join("parts.rs"),
        out,
    )
    .unwrap();
    let models = Path::new(&std::env::var("CARGO_MANIFEST_DIR").unwrap())
        .join("../../kernel/forge-machine/data/models");
    println!("cargo:rerun-if-changed={}", models.display());
    let mut idx = String::from("pub const INDEXES: &[(&str, &str)] = &[\n");
    let mut makers: Vec<_> = std::fs::read_dir(&models)
        .map(|r| r.filter_map(|e| e.ok()).map(|e| e.path()).collect())
        .unwrap_or_default();
    makers.sort();
    for mk in makers.iter().filter(|p| p.is_dir()) {
        let mut ms: Vec<_> = std::fs::read_dir(mk)
            .map(|r| r.filter_map(|e| e.ok()).map(|e| e.path()).collect())
            .unwrap_or_default();
        ms.sort();
        for m in ms {
            let f = m.join("models.toml");
            // a clone from before the index was plain text holds an LFS pointer: left out
            let Ok(text) = std::fs::read_to_string(&f) else {
                continue;
            };
            if text.starts_with("version https://git-lfs") {
                continue;
            }
            println!("cargo:rerun-if-changed={}", f.display());
            let name = m.file_name().unwrap().to_string_lossy().into_owned();
            // without the envelopes and hulls: the records carry those (tools/machines/haas.py
            // writes them there), the index here gives each mesh's file, placement, sag, ledger
            let kept: String = text
                .lines()
                .filter(|l| !l.starts_with("envelope = ") && !l.starts_with("hull = "))
                .map(|l| format!("{l}\n"))
                .collect();
            writeln!(idx, "    ({name:?}, {kept:?}),").unwrap();
        }
    }
    idx.push_str("];\n");
    std::fs::write(
        Path::new(&std::env::var("OUT_DIR").unwrap()).join("indexes.rs"),
        idx,
    )
    .unwrap();
}
