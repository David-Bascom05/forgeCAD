//! A project's files as a whole (`forge_lang::files`): where-used, and moving, copying, removing,
//! writing and packing files with every reference kept true, each planned first and applied all
//! or nothing.

use forge_lang::files::{self, FileError, Kind, MemTree, PackOpts, Plan, Tree, TreeMut};
use std::path::PathBuf;

const PLATE: &str = "sketch s(on: xy) {
  r = rect(corner: (-20, -20), size: (40, 40))
}
plate = extrude(s, 5)
";
const PIN: &str = "sketch s(on: xy) {
  c = circle((0, 0), 4)
}
pin = extrude(s.c, 20)
";
const PAIR: &str = "a = part(\"../parts/pin.fg\", ground: true)
b = part(\"../parts/pin.fg\", at: (10, 0, 0), ground: true)
";
const TOP: &str = "# part(\"parts/plate.fg\") in a comment is no use
base = part(\"parts/plate.fg\", ground: true)
peg = part(\"parts/pin.fg\", at: (0, 0, 5), ground: true)
s1 = subassembly(\"sub/pair.fg\", at: (0, 60, 0), ground: true)
";
const DWG: &str = "drawing
m = part(\"parts/plate.fg\")
s = sheet(\"A3\")
v = base_view(m, sheet: s, dir: \"top\", at: (120, 150))
";

fn project() -> MemTree {
    MemTree::of(&[
        ("parts/plate.fg", PLATE),
        ("parts/pin.fg", PIN),
        ("sub/pair.fg", PAIR),
        ("top.fg", TOP),
        ("plate_dwg.fg", DWG),
        ("parts/steel.toml", "[x]\n"),
    ])
}

/// Every reference in the project names a file that is there.
fn all_resolve(t: &MemTree) {
    for f in t.files.keys().filter(|f| f.ends_with(".fg")) {
        let src = t.text(f).unwrap();
        let dir = f.rsplit_once('/').map_or("", |d| d.0);
        for name in src
            .lines()
            .filter(|l| !l.trim_start().starts_with('#'))
            .flat_map(|l| l.split('"').skip(1).step_by(2))
            .filter(|s| s.ends_with(".fg"))
        {
            let p = files::norm(&if dir.is_empty() {
                name.to_string()
            } else {
                format!("{dir}/{name}")
            });
            assert!(
                p.as_ref().is_some_and(|p| t.files.contains_key(p)),
                "{f} names {name}, not there: {:?}",
                t.files.keys()
            );
        }
    }
}

#[test]
fn where_used_finds_each_use_with_its_kind_and_line() {
    let t = project();
    let u = files::where_used(&t, "parts/plate.fg");
    let got: Vec<(&str, Kind, u32)> = u.iter().map(|u| (u.file.as_str(), u.kind, u.line)).collect();
    // the comment's is none
    assert_eq!(
        got,
        [("plate_dwg.fg", Kind::Drawing, 2), ("top.fg", Kind::Part, 2)]
    );
    assert_eq!(u[1].text, "base = part(\"parts/plate.fg\", ground: true)");
    assert_eq!(u[1].call, "part");
    // the pin: from the top and (twice) from the pair, by its own relative path
    let pin = files::where_used(&t, "parts/pin.fg");
    assert_eq!(pin.iter().filter(|u| u.file == "sub/pair.fg").count(), 2);
    // a folder's users: every use of anything in it
    let parts = files::where_used(&t, "parts");
    assert_eq!(parts.len(), 5, "{parts:?}");
    assert_eq!(files::where_used(&t, "sub/pair.fg")[0].kind, Kind::Subassembly);
    // what a file uses
    let uses: Vec<String> = files::uses_of(&t, "top.fg")
        .into_iter()
        .map(|u| u.target)
        .collect();
    assert_eq!(uses, ["parts/plate.fg", "parts/pin.fg", "sub/pair.fg"]);
}

#[test]
fn moving_a_file_rewrites_its_users_and_its_own_references() {
    let mut t = project();
    let plan = files::plan_move(&t, "sub/pair.fg", "asm/deep/pair2.fg").unwrap();
    assert_eq!(plan.dirs, ["asm", "asm/deep"]);
    assert_eq!(
        plan.moves,
        [("sub/pair.fg".to_string(), "asm/deep/pair2.fg".to_string())]
    );
    // the preview: the top's one string, and the pair's own two
    let by: Vec<(&str, Vec<&str>)> = plan
        .edits
        .iter()
        .map(|e| {
            (
                e.file.as_str(),
                e.changes.iter().map(|c| c.new.as_str()).collect(),
            )
        })
        .collect();
    assert_eq!(
        by,
        [
            (
                "asm/deep/pair2.fg",
                vec!["\"../../parts/pin.fg\"", "\"../../parts/pin.fg\""]
            ),
            ("top.fg", vec!["\"asm/deep/pair2.fg\""]),
        ]
    );
    assert!(plan.touched().contains(&"sub/pair.fg".to_string()));
    files::apply(&mut t, &plan).unwrap();
    assert!(!t.files.contains_key("sub/pair.fg"));
    all_resolve(&t);
    // the comment is as it was
    assert!(
        t.text("top.fg")
            .unwrap()
            .starts_with("# part(\"parts/plate.fg\")")
    );
}

#[test]
fn moving_a_folder_keeps_references_inside_it_and_rewrites_those_across() {
    let mut t = project();
    let plan = files::plan_move(&t, "parts", "lib/parts").unwrap();
    // the pair's and the top's and the drawing's: none inside the folder (they're plain parts)
    let edited: Vec<&str> = plan.edits.iter().map(|e| e.file.as_str()).collect();
    assert_eq!(edited, ["plate_dwg.fg", "sub/pair.fg", "top.fg"]);
    files::apply(&mut t, &plan).unwrap();
    assert!(t.files.contains_key("lib/parts/steel.toml"));
    all_resolve(&t);
    assert!(t.text("sub/pair.fg").unwrap().contains("\"../lib/parts/pin.fg\""));
    // a folder into itself is refused
    assert!(matches!(
        files::plan_move(&t, "lib", "lib/x"),
        Err(FileError::BadName { .. })
    ));
}

#[test]
fn a_move_is_refused_when_it_cant_be_done() {
    let t = project();
    let k = |r: Result<Plan, FileError>| r.unwrap_err().kind();
    assert_eq!(k(files::plan_move(&t, "nope.fg", "x.fg")), "NotFound");
    assert_eq!(k(files::plan_move(&t, "top.fg", "parts/pin.fg")), "Exists");
    assert_eq!(k(files::plan_move(&t, "top.fg", "../top.fg")), "Outside");
    assert_eq!(k(files::plan_move(&t, "top.fg", "a\"b.fg")), "BadName");
    assert_eq!(k(files::plan_move(&t, "top.fg", "parts/pin.fg/x.fg")), "Exists");
}

#[test]
fn a_file_changed_since_the_plan_is_stale_and_nothing_is_written() {
    let mut t = project();
    let plan = files::plan_move(&t, "parts/plate.fg", "plate.fg").unwrap();
    t.files
        .insert("top.fg".into(), format!("{TOP}# edited\n").into_bytes());
    let before = t.clone();
    let e = files::apply(&mut t, &plan).unwrap_err();
    assert_eq!(
        e,
        FileError::Stale {
            path: "top.fg".into()
        }
    );
    assert_eq!(t, before);
}

/// A tree that fails its `n`th change.
struct Failing {
    t: MemTree,
    n: usize,
}

impl Failing {
    fn step(&mut self, path: &str) -> Result<(), FileError> {
        if self.n == 0 {
            // once: the undo that follows goes through
            self.n = usize::MAX;
            return Err(FileError::Refused {
                path: path.into(),
                why: "open in a room".into(),
            });
        }
        self.n -= 1;
        Ok(())
    }
}

impl Tree for Failing {
    fn list(&self, dir: &str) -> Vec<files::Entry> {
        self.t.list(dir)
    }
    fn read(&self, path: &str) -> Option<Vec<u8>> {
        self.t.read(path)
    }
    fn kind(&self, path: &str) -> Option<bool> {
        self.t.kind(path)
    }
}

impl TreeMut for Failing {
    fn mkdir(&mut self, path: &str) -> Result<(), FileError> {
        self.step(path)?;
        self.t.mkdir(path)
    }
    fn write(&mut self, path: &str, bytes: &[u8]) -> Result<(), FileError> {
        self.step(path)?;
        self.t.write(path, bytes)
    }
    fn rename(&mut self, from: &str, to: &str) -> Result<(), FileError> {
        self.step(from)?;
        self.t.rename(from, to)
    }
    fn copy(&mut self, from: &str, to: &str) -> Result<(), FileError> {
        self.step(from)?;
        self.t.copy(from, to)
    }
    fn remove(&mut self, path: &str) -> Result<(), FileError> {
        self.t.remove(path)
    }
}

#[test]
fn a_step_that_fails_undoes_the_steps_before_it() {
    let t = project();
    let plan = files::plan_move(&t, "sub/pair.fg", "asm/deep/pair2.fg").unwrap();
    // two folders, the move, two edits: fail at each
    for n in 0..5 {
        let mut f = Failing { t: t.clone(), n };
        let e = files::apply(&mut f, &plan).unwrap_err();
        assert_eq!(e.kind(), "Refused", "{n}");
        assert_eq!(f.t, t, "after failing step {n}");
    }
    let mut f = Failing { t: t.clone(), n: 5 };
    files::apply(&mut f, &plan).unwrap();
}

#[test]
fn save_as_copies_and_points_the_asked_users_at_the_copy() {
    let mut t = project();
    let plan = files::plan_copy(&t, "sub/pair.fg", "pair_b.fg", &["top.fg".into()]).unwrap();
    files::apply(&mut t, &plan).unwrap();
    // the original as it was, the copy's references for where it is, the top on the copy
    assert_eq!(t.text("sub/pair.fg"), Some(PAIR));
    assert!(t.text("pair_b.fg").unwrap().contains("\"parts/pin.fg\""));
    assert!(t.text("top.fg").unwrap().contains("subassembly(\"pair_b.fg\""));
    all_resolve(&t);
    // without users to repoint, only the copy
    let mut t = project();
    let plan = files::plan_copy(&t, "parts/plate.fg", "parts/plate_v2.fg", &[]).unwrap();
    assert!(plan.edits.is_empty());
    files::apply(&mut t, &plan).unwrap();
    assert_eq!(t.text("parts/plate_v2.fg"), Some(PLATE));
}

#[test]
fn removing_a_used_file_warns_with_its_users() {
    let mut t = project();
    let plan = files::plan_remove(&t, "parts/pin.fg").unwrap();
    let users: Vec<&str> = plan.warnings.iter().map(|u| u.file.as_str()).collect();
    assert_eq!(users, ["sub/pair.fg", "sub/pair.fg", "top.fg"]);
    files::apply(&mut t, &plan).unwrap();
    assert!(!t.files.contains_key("parts/pin.fg"));
    // nothing left aside
    assert!(
        t.files.keys().all(|k| !k.contains("removing")),
        "{:?}",
        t.files.keys()
    );
    // a folder: its own files' uses of each other aren't warnings
    let t = project();
    let plan = files::plan_remove(&t, "sub").unwrap();
    assert_eq!(
        plan.warnings.iter().map(|u| u.file.as_str()).collect::<Vec<_>>(),
        ["top.fg"]
    );
}

#[test]
fn new_folders_and_files_written_in() {
    let mut t = project();
    let plan = files::plan_new_folder(&t, "a/b").unwrap();
    assert_eq!(plan.dirs, ["a", "a/b"]);
    files::apply(&mut t, &plan).unwrap();
    assert_eq!(files::plan_new_folder(&t, "a").unwrap_err().kind(), "Exists");
    let plan = files::plan_write(
        &t,
        vec![
            ("imp/x/well.step".into(), b"ISO".to_vec()),
            ("imp/well.fg".into(), PLATE.into()),
        ],
    )
    .unwrap();
    assert_eq!(plan.dirs, ["imp", "imp/x"]);
    files::apply(&mut t, &plan).unwrap();
    assert_eq!(t.read("imp/x/well.step").as_deref(), Some(&b"ISO"[..]));
    // never over a file; two that are one file (by case) refused, naming both
    assert_eq!(
        files::plan_write(&t, vec![("top.fg".into(), vec![])])
            .unwrap_err()
            .kind(),
        "Exists"
    );
    let e = files::plan_write(&t, vec![("z/A.fg".into(), vec![]), ("z/a.fg".into(), vec![])]).unwrap_err();
    assert_eq!(
        e,
        FileError::Exists {
            path: "z/a.fg".into(),
            with: Some("z/A.fg".into())
        }
    );
    assert_eq!(
        files::plan_write(&t, vec![("/etc/x".into(), vec![])])
            .unwrap_err()
            .kind(),
        "Outside"
    );
}

#[test]
fn pack_and_go_takes_what_the_document_reads() {
    let t = project();
    let p = files::pack(&t, "top.fg", &PackOpts::default()).unwrap();
    let names: Vec<&str> = p.files.iter().map(|f| f.0.as_str()).collect();
    assert_eq!(names[0], "top.fg");
    let mut sorted = names.clone();
    sorted.sort();
    assert_eq!(
        sorted,
        [
            "parts/pin.fg",
            "parts/plate.fg",
            "parts/steel.toml",
            "sub/pair.fg",
            "top.fg"
        ]
    );
    assert!(p.rewritten.is_empty() && p.missing.is_empty());
    // with the drawings that use any of it
    let p = files::pack(
        &t,
        "top.fg",
        &PackOpts {
            with_drawings: true,
            ..Default::default()
        },
    )
    .unwrap();
    assert!(p.files.iter().any(|f| f.0 == "plate_dwg.fg"));
    // flat, renamed: the references rewritten to match, and the pack reads whole
    let p = files::pack(
        &t,
        "top.fg",
        &PackOpts {
            flatten: true,
            prefix: "x-".into(),
            ..Default::default()
        },
    )
    .unwrap();
    let flat = MemTree::of(
        &p.files
            .iter()
            .map(|(n, b)| (n.as_str(), std::str::from_utf8(b).unwrap()))
            .collect::<Vec<_>>(),
    );
    assert!(
        flat.files.keys().all(|k| !k.contains('/') && k.starts_with("x-")),
        "{:?}",
        flat.files.keys()
    );
    all_resolve(&flat);
    assert!(flat.text("x-pair.fg").unwrap().contains("\"x-pin.fg\""));
    // as a zip
    let z = files::pack_zip(&p).unwrap();
    let back = forge_mesh::zip::read(&z, 1 << 20).unwrap();
    assert_eq!(back.len(), p.files.len());
    // a use of a file that isn't there is said
    let mut t = project();
    t.files.remove("parts/pin.fg");
    let p = files::pack(&t, "top.fg", &PackOpts::default()).unwrap();
    assert!(
        p.missing
            .iter()
            .any(|u| u.target == "parts/pin.fg" && u.file == "top.fg"),
        "{:?}",
        p.missing
    );
}

fn disk(name: &str) -> PathBuf {
    let d = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("files-{name}"));
    let _ = std::fs::remove_dir_all(&d);
    for (p, s) in [
        ("parts/plate.fg", PLATE),
        ("parts/pin.fg", PIN),
        ("sub/pair.fg", PAIR),
        ("top.fg", TOP),
    ] {
        let f = d.join(p);
        std::fs::create_dir_all(f.parent().unwrap()).unwrap();
        std::fs::write(f, s).unwrap();
    }
    d
}

fn builds(dir: &std::path::Path, file: &str) -> bool {
    let src = std::fs::read_to_string(dir.join(file)).unwrap();
    let path = dir.join(file);
    let opts = forge_lang::Options {
        dir: path.parent().map(|p| p.to_path_buf()),
        ..forge_lang::Options::default()
    };
    let r = forge_lang::run(&src, opts, Default::default()).0;
    let ok = r.ok() && r.asm.is_some();
    if !ok {
        eprintln!(
            "{file}: {:?}",
            r.errors.iter().map(|e| e.text()).collect::<Vec<_>>()
        );
    }
    ok
}

#[test]
fn on_the_disk_a_moved_assembly_still_builds() {
    let d = disk("move");
    assert!(builds(&d, "top.fg"));
    let mut t = files::DiskTree::new(&d);
    let plan = files::plan_move(&t, "parts", "lib/parts").unwrap();
    files::apply(&mut t, &plan).unwrap();
    let plan = files::plan_move(&t, "top.fg", "asm/top.fg").unwrap();
    files::apply(&mut t, &plan).unwrap();
    assert!(!d.join("parts").exists() && d.join("lib/parts/pin.fg").exists());
    assert!(builds(&d, "asm/top.fg"));
    assert!(builds(&d, "sub/pair.fg"));
    // and the check means it: a reference to nothing doesn't build
    std::fs::rename(d.join("lib/parts/pin.fg"), d.join("lib/parts/pin2.fg")).unwrap();
    assert!(!builds(&d, "asm/top.fg"));
    std::fs::rename(d.join("lib/parts/pin2.fg"), d.join("lib/parts/pin.fg")).unwrap();
    // nothing left beside the files
    let mut stray = Vec::new();
    for e in walk(&d) {
        if e.file_name().unwrap().to_string_lossy().starts_with('.') {
            stray.push(e);
        }
    }
    assert!(stray.is_empty(), "{stray:?}");
}

fn walk(d: &std::path::Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for e in std::fs::read_dir(d).unwrap().flatten() {
        let p = e.path();
        if p.is_dir() {
            out.extend(walk(&p));
        }
        out.push(p);
    }
    out
}

#[cfg(unix)]
#[test]
fn a_link_is_never_listed_followed_or_moved() {
    let d = disk("link");
    let outside = d.with_file_name("files-link-outside");
    let _ = std::fs::remove_dir_all(&outside);
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::write(outside.join("secret.fg"), PLATE).unwrap();
    std::os::unix::fs::symlink(&outside, d.join("ext")).unwrap();
    let t = files::DiskTree::new(&d);
    assert!(t.list("").iter().all(|e| e.path != "ext"));
    assert_eq!(t.read("ext/secret.fg"), None);
    assert_eq!(
        files::plan_move(&t, "ext", "ext2").unwrap_err().kind(),
        "NotFound"
    );
    // a move through it: refused as it is carried out, nothing changed
    let mut t = t;
    let plan = files::plan_move(&t, "top.fg", "ext/top.fg").unwrap();
    assert_eq!(files::apply(&mut t, &plan).unwrap_err().kind(), "Link");
    assert!(d.join("top.fg").exists() && !outside.join("top.fg").exists());
}
