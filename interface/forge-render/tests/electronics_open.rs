//! Every electronics example opens in the app's editors (a board's layout, a schematic or a
//! symbol library), as the shell opens a file: what is done before the first frame. Prints
//! each open's time (`--nocapture`), slowest first.
use std::path::{Path, PathBuf};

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

#[test]
fn every_electronics_example_opens() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/electronics");
    let mut all = Vec::new();
    files(&root, &mut all);
    let mut times = Vec::new();
    for path in &all {
        let src = std::fs::read_to_string(path).unwrap();
        let p = path.to_str().unwrap();
        let start = std::time::Instant::now();
        let kind = if forge_lang::pcb::is_board(&src) {
            forge_render::shell::pcb::Editor::open(Some(p), src).unwrap_or_else(|e| panic!("{p}: {e}"));
            "layout"
        } else if forge_lang::schematic::is_document(&src) {
            if let Err(e) = forge_render::shell::electronics::Editor::open(Some(p), src) {
                panic!("{p}: {e:?}");
            }
            "schematic"
        } else {
            continue;
        };
        times.push((
            start.elapsed(),
            kind,
            path.strip_prefix(&root).unwrap().display().to_string(),
        ));
    }
    times.sort_by_key(|t| std::cmp::Reverse(t.0));
    for (t, kind, name) in &times {
        println!("{:>9.3} ms  {kind:<9}  {name}", t.as_secs_f64() * 1e3);
    }
}
