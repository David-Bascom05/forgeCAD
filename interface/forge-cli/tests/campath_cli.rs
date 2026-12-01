//! `forgecad query F campath` as a user runs it: the typed camera at a time, every second, and the
//! refusals (no such path, a document that does not build) as a failing exit with the typed error.
//! Native only: they start `forgecad` as a process.
#![cfg(not(target_os = "wasi"))]

use std::path::{Path, PathBuf};
use std::process::Command;

fn repo(p: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").join(p)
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

#[test]
fn the_query_answers_the_camera_at_a_time() {
    let f = repo("examples/demo/camera_tour.fg");
    let f = f.to_str().unwrap();
    let (ok, text) = forgecad(&["query", f, "campath", "tour", "at", "3", "--json"]);
    assert!(ok, "{text}");
    assert!(text.contains("\"schema\":\"forgecad.campath/1\""), "{text}");
    // front at 3 s, at the distance the key gives (4 L)
    assert!(text.contains("\"t\":3,\"yaw_deg\":-90,\"pitch_deg\":0"), "{text}");
    assert!(text.contains("\"dist_mm\":240"), "{text}");
    // every second and each key: 0..6
    let (ok, text) = forgecad(&["query", f, "campath", "tour"]);
    assert!(ok, "{text}");
    assert_eq!(text.lines().filter(|l| l.starts_with("t ")).count(), 7, "{text}");
    // the turntable: no keys, the spin
    let (ok, text) = forgecad(&["query", f, "campath", "orbit", "at", "6", "--json"]);
    assert!(ok, "{text}");
    assert!(text.contains("\"spin_deg\":180"), "{text}");
}

#[test]
fn the_query_refuses_with_a_typed_error() {
    let f = repo("examples/demo/camera_tour.fg");
    let f = f.to_str().unwrap();
    let (ok, text) = forgecad(&["query", f, "campath", "nope", "--json"]);
    assert!(!ok, "{text}");
    assert!(text.contains("\"kind\":\"NoSuchPath\""), "{text}");
    // two paths, none named
    let (ok, text) = forgecad(&["query", f, "campath", "--json"]);
    assert!(!ok && text.contains("NoSuchPath"), "{text}");
    let (ok, text) = forgecad(&["query", f, "campath", "tour", "at", "soon"]);
    assert!(!ok && text.contains("error Query"), "{text}");
}
