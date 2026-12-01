//! `fs::write_atomic`: the whole file or the one that was there, and nothing left beside it.
#![cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]

use forge_dirs::fs;

fn dir(name: &str) -> std::path::PathBuf {
    let d = forge_dirs::temp_dir().join(format!("forge-dirs-atomic-{name}-{}", forge_dirs::process_id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn names(d: &std::path::Path) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(d)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    v.sort();
    v
}

#[test]
fn a_file_is_made_and_replaced_whole_with_nothing_left_beside_it() {
    let d = dir("replace");
    let p = d.join("part.step");
    fs::write_atomic(&p, b"first").unwrap();
    assert_eq!(std::fs::read(&p).unwrap(), b"first");
    fs::write_atomic(&p, b"second, longer").unwrap();
    assert_eq!(std::fs::read(&p).unwrap(), b"second, longer");
    assert_eq!(names(&d), vec!["part.step".to_string()]);
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn a_write_that_fails_leaves_no_file_and_no_temporary() {
    let d = dir("fail");
    // a directory where the file would go: the rename over it fails
    let p = d.join("taken");
    std::fs::create_dir(&p).unwrap();
    std::fs::write(p.join("inside"), b"x").unwrap();
    assert!(fs::write_atomic(&p, b"bytes").is_err());
    assert_eq!(names(&d), vec!["taken".to_string()]);
    assert!(p.is_dir());
    let _ = std::fs::remove_dir_all(&d);
}
