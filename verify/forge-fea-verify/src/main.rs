//! forge-fea-verify [--quick] [--out DIR]
//!
//! Solves every verification case, prints one line per check, and writes DIR/report.json with
//! the CalculiX decks (ccx/), Code_Aster studies (aster/) and our own fields (ours/) of the same
//! discrete problems. Exits nonzero if any check fails or a case cannot be solved.
use std::path::PathBuf;

fn main() {
    let mut quick = false;
    let mut out = None;
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--quick" => quick = true,
            "--out" => out = args.next().map(PathBuf::from),
            _ => {
                eprintln!("usage: forge-fea-verify [--quick] [--out DIR]");
                std::process::exit(2);
            }
        }
    }
    if let Some(dir) = &out {
        for sub in ["ccx", "aster", "ours"] {
            std::fs::create_dir_all(dir.join(sub)).expect("create the output folder");
        }
    }
    let mut ok = true;
    let mut json = Vec::new();
    for case in forge_fea_verify::cases::all(quick) {
        let case = match case {
            Ok(c) => c,
            Err(e) => {
                println!("FAIL  {e}");
                ok = false;
                continue;
            }
        };
        for c in &case.checks {
            println!(
                "{}  {:<28} {:<52} {:>14.6e} target {:>12.6e} err {:.2e} tol {:.1e}",
                if c.pass() { "ok  " } else { "FAIL" },
                case.name,
                c.quantity,
                c.value,
                c.target,
                c.error(),
                c.tolerance
            );
        }
        ok &= case.pass();
        json.push(case.json());
        if let Some(dir) = &out {
            let m = &case.model;
            let write = |sub: &str, ext: &str, text: String| {
                std::fs::write(dir.join(sub).join(format!("{}.{ext}", case.name)), text)
                    .expect("write a deck");
            };
            write("ccx", "inp", m.ccx_deck());
            write("aster", "mail", m.aster_mesh());
            write("aster", "comm", m.aster_comm());
            write("ours", "txt", m.results(&case.solution));
        }
    }
    if let Some(dir) = &out {
        std::fs::write(dir.join("report.json"), format!("[\n{}\n]\n", json.join(",\n")))
            .expect("write the report");
    }
    std::process::exit(if ok { 0 } else { 1 });
}
