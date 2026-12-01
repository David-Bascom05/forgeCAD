//! `forgecad export F urdf` and `forgecad build ROBOT.fg` as a user runs them: the folder written
//! (the robot and its meshes), the ZIP as it is with `-o X.zip`, a URDF setup's build listing
//! its overrides, and refusals as a failing exit with the typed error.
//! Native only: they start `forgecad` as a process.
#![cfg(not(target_os = "wasi"))]

use std::path::{Path, PathBuf};
use std::process::Command;

fn repo(p: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").join(p)
}

fn scratch(name: &str) -> PathBuf {
    let d = forge_dirs::temp_dir().join(format!("forgecad-urdf-{name}-{}", forge_dirs::process_id()));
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

#[test]
fn an_assembly_exports_as_a_folder_or_a_zip_and_refuses_without_actuation() {
    let arm = repo("examples/urdf/arm2.fg");
    let arm = arm.to_str().unwrap();
    let d = scratch("arm");
    let out = d.join("arm");
    let (ok, text) = forgecad(&[
        "export",
        arm,
        "urdf",
        "effort",
        "5",
        "velocity",
        "1",
        "-o",
        out.to_str().unwrap(),
    ]);
    assert!(ok, "{text}");
    assert!(out.join("arm2.urdf").is_file());
    for m in ["base", "link", "finger"] {
        assert!(out.join(format!("meshes/{m}.stl")).is_file(), "{m}");
    }
    let zip = d.join("arm.zip");
    let (ok, text) = forgecad(&[
        "export",
        arm,
        "urdf",
        "--placeholder-limits",
        "-o",
        zip.to_str().unwrap(),
    ]);
    assert!(ok, "{text}");
    let members = forge_mesh::zip::read(&std::fs::read(&zip).unwrap(), 1 << 30).unwrap();
    let urdf = String::from_utf8(members[0].1.clone()).unwrap();
    assert_eq!(urdf.matches("PLACEHOLDER").count(), 3);
    let (ok, text) = forgecad(&[
        "export",
        arm,
        "urdf",
        "--json",
        "-o",
        d.join("x").to_str().unwrap(),
    ]);
    assert!(!ok);
    assert!(text.contains("\"kind\":\"MissingLimits\""), "{text}");
}

#[test]
fn a_urdf_setup_builds_and_exports() {
    let r = repo("examples/urdf/arm2.urdf.fg");
    let r = r.to_str().unwrap();
    let (ok, text) = forgecad(&["build", r, "--json"]);
    assert!(ok, "{text}");
    assert!(text.contains("\"field\":\"limit\""), "{text}");
    assert!(text.contains("\"linked\":\"(-135deg, 135deg)\""), "{text}");
    let out = scratch("setup").join("r");
    let (ok, text) = forgecad(&["export", r, "urdf", "-o", out.to_str().unwrap()]);
    assert!(ok, "{text}");
    let urdf = std::fs::read_to_string(out.join("arm2.urdf")).unwrap();
    assert!(urdf.contains("<link name=\"forearm\">"));
    assert!(urdf.contains("<link name=\"tool0\">"));
    assert!(out.join("meshes/upper_hull.stl").is_file());
}

#[test]
fn a_urdf_imports_as_a_setup_that_builds_and_exports() {
    let d = scratch("import");
    let out = d.join("arm");
    let arm = repo("examples/urdf/arm2.fg");
    let (ok, text) = forgecad(&[
        "export",
        arm.to_str().unwrap(),
        "urdf",
        "effort",
        "5",
        "velocity",
        "1",
        "-o",
        out.to_str().unwrap(),
    ]);
    assert!(ok, "{text}");
    let doc_dir = d.join("doc");
    let (ok, text) = forgecad(&[
        "import",
        out.join("arm2.urdf").to_str().unwrap(),
        "-o",
        doc_dir.to_str().unwrap(),
    ]);
    assert!(ok, "{text}");
    let doc = doc_dir.join("arm2.urdf.fg");
    let src = std::fs::read_to_string(&doc).unwrap();
    assert!(src.starts_with("# Imported from URDF robot arm2"), "{src}");
    let (ok, text) = forgecad(&["build", doc.to_str().unwrap()]);
    assert!(ok, "{text}");
    let again = d.join("again");
    let (ok, text) = forgecad(&[
        "export",
        doc.to_str().unwrap(),
        "urdf",
        "-o",
        again.to_str().unwrap(),
    ]);
    assert!(ok, "{text}");
    assert!(again.join("arm2.urdf").is_file());
}

#[test]
fn the_old_robot_header_is_refused_with_what_to_write() {
    let d = scratch("retired");
    let f = d.join("arm_robot.fg");
    std::fs::write(&f, "robot\nsrc = source(\"arm.fg\")\n").unwrap();
    let (ok, text) = forgecad(&["build", f.to_str().unwrap()]);
    assert!(!ok, "{text}");
    assert!(text.contains("a URDF setup starts with `urdf`"), "{text}");
}

#[test]
fn a_setup_exports_beside_itself_as_its_assembly() {
    let d = scratch("beside");
    for f in ["arm2.fg", "arm2.urdf.fg", "base.fg", "link.fg", "finger.fg"] {
        std::fs::copy(repo(&format!("examples/urdf/{f}")), d.join(f)).unwrap();
    }
    let (ok, text) = forgecad(&["export", d.join("arm2.urdf.fg").to_str().unwrap(), "urdf"]);
    assert!(ok, "{text}");
    assert!(d.join("arm2_urdf/arm2.urdf").is_file(), "{text}");
}
