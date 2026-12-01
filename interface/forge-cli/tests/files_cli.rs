//! `forgecad files ..`: where-used, moves and removes that keep a project's references true, and
//! Pack and Go, from the command line (`--json` for the typed reply).
#![cfg(not(target_os = "wasi"))]

use std::path::{Path, PathBuf};
use std::process::Command;

fn forgecad(dir: &Path, args: &[&str]) -> (bool, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_forgecad"))
        .current_dir(dir)
        .args(args)
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&out.stdout).into_owned() + &String::from_utf8_lossy(&out.stderr);
    (out.status.success(), text)
}

fn project(tag: &str) -> PathBuf {
    let d = forge_dirs::temp_dir().join(format!("forgecad-files-{tag}-{}", forge_dirs::process_id()));
    let _ = std::fs::remove_dir_all(&d);
    let p = d.join("proj");
    std::fs::create_dir_all(p.join("parts")).unwrap();
    std::fs::write(
        p.join("parts/pin.fg"),
        "sketch s(on: xy) {\n  c = circle((0, 0), 4)\n}\npin = extrude(s.c, 20)\n",
    )
    .unwrap();
    std::fs::write(
        p.join("top.fg"),
        "a = part(\"parts/pin.fg\", ground: true)\nb = part(\"parts/pin.fg\", at: (20, 0, 0), ground: true)\n",
    )
    .unwrap();
    d
}

#[test]
fn where_used_then_a_move_with_its_references_and_a_guarded_remove() {
    let d = project("move");
    let (ok, text) = forgecad(&d, &["files", "used", "proj", "parts/pin.fg"]);
    assert!(ok, "{text}");
    assert_eq!(
        text,
        "top.fg:1: a = part(\"parts/pin.fg\", ground: true)\ntop.fg:2: b = part(\"parts/pin.fg\", at: (20, 0, 0), ground: true)\n"
    );
    // a dry run changes nothing
    let (ok, text) = forgecad(
        &d,
        &["files", "move", "proj", "parts/pin.fg", "lib/pin.fg", "--dry-run"],
    );
    assert!(
        ok && text.contains("rewrite     top.fg: \"parts/pin.fg\" -> \"lib/pin.fg\""),
        "{text}"
    );
    assert!(d.join("proj/parts/pin.fg").exists());
    let (ok, text) = forgecad(
        &d,
        &["files", "move", "proj", "parts/pin.fg", "lib/pin.fg", "--json"],
    );
    assert!(ok && text.contains("\"applied\":true"), "{text}");
    assert!(d.join("proj/lib/pin.fg").exists() && !d.join("proj/parts/pin.fg").exists());
    assert!(
        std::fs::read_to_string(d.join("proj/top.fg"))
            .unwrap()
            .contains("part(\"lib/pin.fg\"")
    );
    // the assembly still builds
    let (ok, text) = forgecad(&d.join("proj"), &["build", "top.fg"]);
    assert!(ok, "{text}");
    // removing a used file needs --force
    let (ok, text) = forgecad(&d, &["files", "rm", "proj", "lib/pin.fg"]);
    assert!(
        !ok && text.contains("still used") && text.contains("top.fg:1"),
        "{text}"
    );
    assert!(d.join("proj/lib/pin.fg").exists());
    // a refusal is typed
    let (ok, text) = forgecad(&d, &["files", "move", "proj", "top.fg", "lib/pin.fg", "--json"]);
    assert!(!ok && text.contains("\"error\":\"Exists\""), "{text}");
}

#[test]
fn pack_and_go_writes_a_zip_or_a_folder() {
    let d = project("pack");
    let (ok, text) = forgecad(&d, &["files", "pack", "proj", "top.fg", "--flatten"]);
    assert!(ok && text.starts_with("packed 2 files"), "{text}");
    let z = std::fs::read(d.join("top-pack.zip")).unwrap();
    let files = forge_mesh::zip::read(&z, 1 << 20).unwrap();
    let names: Vec<&str> = files.iter().map(|f| f.0.as_str()).collect();
    assert_eq!(names, ["top.fg", "pin.fg"]);
    // flattened: the top names the pin beside it
    assert!(String::from_utf8_lossy(&files[0].1).contains("part(\"pin.fg\""));
    let (ok, text) = forgecad(&d, &["files", "pack", "proj", "top.fg", "--flatten", "-o", "out"]);
    assert!(ok, "{text}");
    let (ok, text) = forgecad(&d.join("out"), &["build", "top.fg"]);
    assert!(ok, "{text}");
}

#[test]
fn merge_three_ways_as_gits_driver_does() {
    let d = project("merge");
    let base = "shared w = 60\nshared t = 6\nsketch s(on: xy) {\n  r = rect(corner: (0, 0), size: (w, 30))\n}\nplate = extrude(s, t)\n";
    std::fs::write(d.join("base.fg"), base).unwrap();
    std::fs::write(d.join("ours.fg"), base.replace("w = 60", "w = 80")).unwrap();
    std::fs::write(d.join("theirs.fg"), base.replace("t = 6", "t = 8")).unwrap();
    let (ok, text) = forgecad(&d, &["merge", "base.fg", "ours.fg", "theirs.fg"]);
    assert!(ok, "{text}");
    let merged = std::fs::read_to_string(d.join("ours.fg")).unwrap();
    assert!(
        merged.contains("shared w = 80") && merged.contains("shared t = 8"),
        "{merged}"
    );
    // both changing one: exit 1, ours kept, the conflict said
    std::fs::write(d.join("ours.fg"), base.replace("w = 60", "w = 80")).unwrap();
    std::fs::write(d.join("theirs.fg"), base.replace("w = 60", "w = 70")).unwrap();
    let (ok, text) = forgecad(&d, &["merge", "base.fg", "ours.fg", "theirs.fg", "--json"]);
    assert!(
        !ok && text.contains("\"kind\":\"BothChanged\"") && text.contains("\"key\":\"shared w\""),
        "{text}"
    );
}
