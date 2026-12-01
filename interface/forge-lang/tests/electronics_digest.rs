//! Every example under examples/electronics, opened as the CLI and the app open it, digested:
//! a board's report (DRC included) and each fabrication file (Gerber, drill, BOM, pick and
//! place, review), a footprint library's report, a schematic's or symbol library's report,
//! ERC, netlist, BOM, BOM CSV and board hand-off. One FNV-1a hash per answer, kept in
//! tests/electronics_digest.txt: a speed-up must leave every one the same.
//!
//! `FG_DIGEST_WRITE=1` rewrites the file (only when an answer changes on purpose).
use forge_lang::{pcb, schematic};
use std::path::{Path, PathBuf};

const DIGEST_PATH: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/electronics_digest.txt");

fn examples() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/electronics")
}

fn files(dir: &Path, out: &mut Vec<PathBuf>) {
    let mut entries: Vec<_> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    entries.sort();
    for p in entries {
        if p.is_dir() {
            files(&p, out);
        } else if p.extension().is_some_and(|e| e == "fg") {
            out.push(p);
        }
    }
}

fn fnv(bytes: &[u8]) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    for &b in bytes {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h
}

/// Each answer of one example: (what was asked, its text).
fn answers(path: &Path) -> Vec<(String, String)> {
    let src = std::fs::read_to_string(path).unwrap();
    let dir = path.parent();
    let mut out = Vec::new();
    if pcb::is_board(&src) {
        let report = pcb::query(&src, dir, None, &[]).map(|j| j.to_string());
        out.push(("pcb".into(), format!("{report:?}")));
        match pcb::compile(&src, dir, None).and_then(|b| b.fabrication_files(None)) {
            Ok(files) => {
                for (name, data) in files {
                    out.push((format!("fab {name}"), data));
                }
            }
            Err(e) => out.push(("fab".into(), format!("{}: {}", e.kind, e.message))),
        }
    } else if pcb::is_document(&src) {
        let report = pcb::query(&src, dir, None, &[]).map(|j| j.to_string());
        out.push(("pcb".into(), format!("{report:?}")));
    } else {
        let mut cache = schematic::Cache::default();
        for words in [
            &[][..],
            &["erc"],
            &["netlist"],
            &["bom"],
            &["bom-csv"],
            &["board"],
        ] {
            let words: Vec<String> = words.iter().map(|w| (*w).to_owned()).collect();
            let answer = cache
                .query(path, None, &src, &words)
                .map(|j| j.to_string())
                .unwrap_or_else(|e| e.json().to_string());
            out.push((format!("schematic {}", words.join(" ")).trim_end().into(), answer));
        }
    }
    out
}

#[test]
fn electronics_examples_answer_as_kept() {
    let root = examples();
    let mut all = Vec::new();
    files(&root, &mut all);
    let lines: Vec<String> = forge_lang::par::map(all.len(), |i| {
        let rel = all[i]
            .strip_prefix(&root)
            .unwrap()
            .to_string_lossy()
            .replace('\\', "/");
        answers(&all[i])
            .into_iter()
            .map(|(what, text)| format!("{rel} | {what} | {:016x}", fnv(text.as_bytes())))
            .collect::<Vec<_>>()
    })
    .into_iter()
    .flatten()
    .collect();
    let got = lines.join("\n") + "\n";
    if std::env::var_os("FG_DIGEST_WRITE").is_some() {
        std::fs::write(DIGEST_PATH, &got).unwrap();
        return;
    }
    let kept = std::fs::read_to_string(DIGEST_PATH).unwrap_or_default();
    if kept != got {
        let kept: Vec<_> = kept.lines().collect();
        let changed: Vec<_> = got.lines().filter(|l| !kept.contains(l)).collect();
        panic!(
            "{} answers differ from tests/electronics_digest.txt (FG_DIGEST_WRITE=1 rewrites it):\n{}",
            changed.len(),
            changed.join("\n")
        );
    }
}
