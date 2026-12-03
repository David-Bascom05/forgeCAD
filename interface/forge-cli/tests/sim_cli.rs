//! `forgecad export F sdf|mjcf` as a user runs it. This checks:
//! - the folder written (the model and its meshes), and the ZIP with `-o X.zip`
//! - URDF's refusals, the same and typed, with nothing written
//! - both files passing tools/simcheck/check.py (their published schemas), where Python is here
//!
//! Native only: they start `forgecad` as a process.
#![cfg(not(target_os = "wasi"))]

use std::path::{Path, PathBuf};
use std::process::Command;

fn repo(p: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").join(p)
}

fn scratch(name: &str) -> PathBuf {
    let d = forge_dirs::temp_dir().join(format!("forgecad-sim-{name}-{}", forge_dirs::process_id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn forgecad(args: &[&str]) -> (bool, String) {
    let o = Command::new(env!("CARGO_BIN_EXE_forgecad"))
        .args(args)
        .output()
        .unwrap();
    (
        o.status.success(),
        String::from_utf8_lossy(&o.stdout).into_owned() + &String::from_utf8_lossy(&o.stderr),
    )
}

/// tools/simcheck/check.py on the files, when a Python that can run it is here.
fn simcheck(kind: &str, file: &Path) {
    let venv = std::env::var("FORGECAD_SIMCHECK_VENV")
        .ok()
        .or_else(|| {
            std::env::var("HOME")
                .ok()
                .map(|h| format!("{h}/.local/share/forgecad-simcheck/venv"))
        })
        .map(|v| format!("{v}/bin/python"));
    let probe = if kind == "sdf" {
        "import lxml"
    } else {
        "import xml"
    };
    let py = venv.into_iter().chain(["python3".into()]).find(|p| {
        Command::new(p)
            .args(["-I", "-c", probe])
            .output()
            .is_ok_and(|o| o.status.success())
    });
    let Some(py) = py else {
        eprintln!(
            "skipped the {kind} schema check: no python{}",
            if kind == "sdf" { " with lxml" } else { "" }
        );
        return;
    };
    let check = repo("tools/simcheck/check.py");
    let o = Command::new(py)
        .arg("-I")
        .arg(check)
        .arg(kind)
        .arg(file)
        .output()
        .unwrap();
    assert!(
        o.status.success(),
        "{kind}: {}{}",
        String::from_utf8_lossy(&o.stdout),
        String::from_utf8_lossy(&o.stderr)
    );
}

/// A URDF setup exports for both simulators: the folder (model and meshes) and the ZIP, each
/// model passing its schema. (The two-joint arm: the desk arm's own exports are forge-render's
/// tests/urdf_reach.rs and forge-urdf's tests/sim.rs, in the library, with no process to start.)
#[test]
fn a_robot_exports_for_both_simulators() {
    let arm = repo("examples/urdf/arm2.urdf.fg");
    let arm = arm.to_str().unwrap();
    let d = scratch("arm2");
    for (fmt, file) in [("sdf", "arm2.sdf"), ("mjcf", "arm2.xml")] {
        let out = d.join(fmt);
        let (ok, text) = forgecad(&["export", arm, fmt, "-o", out.to_str().unwrap()]);
        assert!(ok, "{text}");
        assert!(out.join(file).is_file(), "{text}");
        assert!(out.join("meshes").is_dir());
        simcheck(fmt, &out.join(file));
        // the ZIP as it is
        let zip = d.join(format!("{fmt}.zip"));
        let (ok, text) = forgecad(&["export", arm, fmt, "--json", "-o", zip.to_str().unwrap()]);
        assert!(ok, "{text}");
        assert!(text.contains(&format!("\"format\":\"{fmt}\"")), "{text}");
        let members = forge_mesh::zip::read(&std::fs::read(&zip).unwrap(), 1 << 30).unwrap();
        assert_eq!(members[0].0, file);
        assert!(members.len() > 1, "meshes");
        // the reply names this export's files (not the URDF's it was made from), once
        let reply = forge_agent::json::Json::parse(text.trim()).unwrap();
        let files: Vec<String> = match reply.get("files") {
            Some(forge_agent::json::Json::Arr(xs)) => {
                xs.iter().filter_map(|x| x.str().map(String::from)).collect()
            }
            _ => panic!("{text}"),
        };
        let zipped: Vec<String> = members.iter().map(|m| m.0.clone()).collect();
        assert_eq!(files, zipped, "{text}");
        assert_eq!(text.matches("\"format\":").count(), 1, "{text}");
    }
}

#[test]
fn urdfs_refusals_come_first_and_nothing_is_written() {
    let arm = repo("examples/urdf/arm2.fg");
    let arm = arm.to_str().unwrap();
    let d = scratch("refuse");
    for fmt in ["sdf", "mjcf"] {
        let out = d.join(fmt);
        let (ok, text) = forgecad(&["export", arm, fmt, "--json", "-o", out.to_str().unwrap()]);
        assert!(!ok, "{text}");
        assert!(text.contains("\"kind\":\"MissingLimits\""), "{text}");
        assert!(text.contains("\"fixes\":[\"effort N velocity V\""), "{text}");
        assert!(!out.exists(), "nothing written on a refusal");
        // the fix gets past it
        let (ok, text) = forgecad(&[
            "export",
            arm,
            fmt,
            "effort",
            "5",
            "velocity",
            "1",
            "-o",
            out.to_str().unwrap(),
        ]);
        assert!(ok, "{text}");
    }
}

#[test]
fn the_ik_query_answers_typed() {
    // the two-joint arm: the CLI's typed answers and refusals (the solver itself, on the desk arm
    // and on closed forms, is forge-urdf's tests/ik.rs and ik_view.rs)
    let arm = repo("examples/urdf/arm2.urdf.fg");
    let arm = arm.to_str().unwrap();
    let (ok, text) = forgecad(&["query", arm, "ik", "tool0", "to", "200", "50", "35", "--json"]);
    assert!(ok, "{text}");
    assert!(
        text.contains("\"schema\":\"forgecad.ik/1\"") && text.contains("\"reachable\":true"),
        "{text}"
    );
    let (ok, text) = forgecad(&["query", arm, "ik", "tool0", "to", "3000", "0", "0", "--json"]);
    assert!(ok, "an unreachable target is an answer: {text}");
    assert!(text.contains("\"kind\":\"OutOfReach\""), "{text}");
    let (ok, text) = forgecad(&["query", arm, "ik", "nope", "to", "0", "0", "0", "--json"]);
    assert!(!ok && text.contains("\"kind\":\"NoChain\""), "{text}");
    let (ok, text) = forgecad(&["query", arm, "ik", "tool0", "to", "1"]);
    assert!(!ok && text.contains("error Query"), "{text}");
}
