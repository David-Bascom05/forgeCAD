//! `Repo::merge_base`: the nearest commit two commits share, as `git merge-base` finds it, through
//! a fork, a merge and an unrelated history.
#![cfg(not(target_os = "wasi"))]

use forge_git::{HashKind, Oid, Repo};
use std::path::{Path, PathBuf};
use std::process::Command;

fn tmp(name: &str) -> PathBuf {
    let d = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("forge-git-mb-{name}-{}", forge_dirs::process_id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn git(dir: &Path, args: &[&str]) -> String {
    let o = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_AUTHOR_NAME", "T")
        .env("GIT_AUTHOR_EMAIL", "t@x")
        .env("GIT_COMMITTER_NAME", "T")
        .env("GIT_COMMITTER_EMAIL", "t@x")
        .output()
        .unwrap();
    assert!(
        o.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&o.stderr)
    );
    String::from_utf8_lossy(&o.stdout).trim().to_string()
}

fn commit(d: &Path, file: &str, text: &str) -> String {
    std::fs::write(d.join(file), text).unwrap();
    git(d, &["add", file]);
    git(d, &["commit", "-q", "-m", text]);
    git(d, &["rev-parse", "HEAD"])
}

fn oid(s: &str) -> Oid {
    Oid::from_hex(HashKind::Sha1, s).unwrap()
}

#[test]
fn the_base_of_a_fork_and_of_a_merge_is_gits() {
    let d = tmp("fork");
    git(&d, &["init", "-q", "-b", "main"]);
    commit(&d, "a.fg", "one");
    let fork = commit(&d, "a.fg", "two");
    git(&d, &["checkout", "-q", "-b", "side"]);
    let side1 = commit(&d, "b.fg", "side one");
    git(&d, &["checkout", "-q", "main"]);
    let main1 = commit(&d, "a.fg", "three");
    let r = Repo::discover(&d).unwrap();
    assert_eq!(
        r.merge_base(&oid(&main1), &oid(&side1)).unwrap(),
        Some(oid(&fork))
    );
    assert_eq!(git(&d, &["merge-base", &main1, &side1]), fork);
    // after merging side into main, side's tip is the base of main and side
    git(&d, &["merge", "-q", "--no-edit", "side"]);
    let merged = git(&d, &["rev-parse", "HEAD"]);
    git(&d, &["checkout", "-q", "side"]);
    let side2 = commit(&d, "b.fg", "side two");
    let r = Repo::discover(&d).unwrap();
    assert_eq!(
        r.merge_base(&oid(&merged), &oid(&side2)).unwrap(),
        Some(oid(&side1))
    );
    assert_eq!(git(&d, &["merge-base", &merged, &side2]), side1);
    // one commit and its ancestor: the ancestor
    assert_eq!(r.merge_base(&oid(&main1), &oid(&fork)).unwrap(), Some(oid(&fork)));
}

#[test]
fn unrelated_histories_have_none() {
    let d = tmp("orphan");
    git(&d, &["init", "-q", "-b", "main"]);
    let a = commit(&d, "a.fg", "one");
    git(&d, &["checkout", "-q", "--orphan", "other"]);
    git(&d, &["rm", "-q", "-rf", "."]);
    let b = commit(&d, "c.fg", "elsewhere");
    let r = Repo::discover(&d).unwrap();
    assert_eq!(r.merge_base(&oid(&a), &oid(&b)).unwrap(), None);
}
