//! Home's file operations on a served root (research/hosted/HOME.md §3.4–§3.6): the server plans
//! and applies them itself with the gaps worker's `forge_lang::files`, over its root, under the
//! sharing model.
//!
//! - `POST /api/files/plan {op, ..}` → the plan, which is the preview: `new_folder {path}`, `copy
//!   {from, to}`, `remove {path}`, `write {files: [{path}]}` (bytes from the caller's staged
//!   uploads), and `check {files: [{path, size}]}` (Import's pre-check: names, clashes, rights and
//!   limits, before any byte is sent).
//! - `POST /api/files/apply {plan}`: planned again from the same ask and checked to be the same
//!   (its `digest`: else "changed since it was planned"), then refused unless the caller may change
//!   every path it touches (editor, a restriction's cut applying) and no one has a touched document
//!   open in a room; then applied all or nothing through a store that refuses, as the backstop, a
//!   path the caller may not change. Each apply is audited.
//! - `POST /api/files/upload?path=&offset=` (raw bytes, at most [`CHUNK_MAX`]) appends to the
//!   caller's staged file for `path` under `.forgecad/server/staging/`; `DELETE` the same drops it.
//!   A file is at most [`FILE_MAX`], an import (the caller's staged files together) [`TOTAL_MAX`];
//!   staged files are dropped after [`STAGE_SECS`].

use forge_agent::json::Json;
use forge_lang::files::{self, DiskTree, Entry, FileError, Plan, Tree, TreeMut};
use std::path::{Path, PathBuf};

/// A file's largest, and an import's (research/hosted/HOME.md §3.5's defaults).
pub const FILE_MAX: u64 = 200 << 20;
pub const TOTAL_MAX: u64 = 1 << 30;
/// One upload request's chunk.
pub const CHUNK_MAX: usize = 1 << 20;
/// A staged upload not applied in this long is dropped.
pub const STAGE_SECS: u64 = 3600;

/// A path's refusal for the caller, if any (its words): what the store asks before each change.
pub type Guard<'a> = &'a dyn Fn(&str) -> Option<String>;

/// The served root as a `forge_lang::files` store: dot names (the server's own `.forgecad`, `.git`)
/// are never listed, read or changed, and each change is asked of `guard` first.
pub struct Store<'a> {
    disk: DiskTree,
    guard: Guard<'a>,
}

impl<'a> Store<'a> {
    pub fn new(root: &Path, guard: Guard<'a>) -> Store<'a> {
        Store {
            disk: DiskTree::new(root),
            guard,
        }
    }

    fn may(&self, path: &str) -> Result<(), FileError> {
        if dotted(path) && !aside(path) {
            return Err(FileError::Refused {
                path: path.into(),
                why: "the server's own files are never changed this way".into(),
            });
        }
        match (self.guard)(path) {
            Some(why) => Err(FileError::Refused {
                path: path.into(),
                why,
            }),
            None => Ok(()),
        }
    }
}

/// Where `apply` puts a removed file aside until the rest is done (`.plate.fg.removing`): a dot
/// name the store lets it make and take away, in a folder that is not one.
fn aside(path: &str) -> bool {
    let (dir, name) = path.rsplit_once('/').unwrap_or(("", path));
    !dotted(dir) && name.starts_with('.') && name.contains(".removing")
}

/// A path with a part that starts with a dot.
pub fn dotted(path: &str) -> bool {
    path.split('/').any(|p| p.starts_with('.'))
}

impl Tree for Store<'_> {
    fn list(&self, dir: &str) -> Vec<Entry> {
        if dotted(dir) {
            return vec![];
        }
        self.disk
            .list(dir)
            .into_iter()
            .filter(|e| !dotted(&e.path))
            .collect()
    }
    fn read(&self, path: &str) -> Option<Vec<u8>> {
        if dotted(path) { None } else { self.disk.read(path) }
    }
    fn kind(&self, path: &str) -> Option<bool> {
        if dotted(path) { None } else { self.disk.kind(path) }
    }
}

impl TreeMut for Store<'_> {
    fn mkdir(&mut self, path: &str) -> Result<(), FileError> {
        self.may(path)?;
        self.disk.mkdir(path)
    }
    fn write(&mut self, path: &str, bytes: &[u8]) -> Result<(), FileError> {
        self.may(path)?;
        self.disk.write(path, bytes)
    }
    fn rename(&mut self, from: &str, to: &str) -> Result<(), FileError> {
        self.may(from)?;
        self.may(to)?;
        self.disk.rename(from, to)
    }
    fn copy(&mut self, from: &str, to: &str) -> Result<(), FileError> {
        self.may(to)?;
        self.disk.copy(from, to)
    }
    fn remove(&mut self, path: &str) -> Result<(), FileError> {
        self.may(path)?;
        self.disk.remove(path)
    }
}

/// The caller's staged upload of `path`.
pub fn staged(root: &Path, account: u64, path: &str) -> PathBuf {
    staging(root, account).join(format!(
        "{}.part",
        crate::util::hex(&crate::util::sha256(path.as_bytes()))
    ))
}

fn staging(root: &Path, account: u64) -> PathBuf {
    root.join(".forgecad/server/staging").join(account.to_string())
}

/// What the caller has staged, in bytes.
pub fn staged_total(root: &Path, account: u64) -> u64 {
    std::fs::read_dir(staging(root, account))
        .map(|rd| {
            rd.flatten()
                .filter_map(|e| e.metadata().ok())
                .map(|m| m.len())
                .sum()
        })
        .unwrap_or(0)
}

/// Staged files older than [`STAGE_SECS`] dropped (anyone's).
pub fn sweep(root: &Path) {
    let now = std::time::SystemTime::now();
    let Ok(accounts) = std::fs::read_dir(root.join(".forgecad/server/staging")) else {
        return;
    };
    for a in accounts.flatten() {
        let Ok(files) = std::fs::read_dir(a.path()) else {
            continue;
        };
        for f in files.flatten() {
            let old = f
                .metadata()
                .and_then(|m| m.modified())
                .ok()
                .and_then(|t| now.duration_since(t).ok())
                .is_some_and(|d| d.as_secs() > STAGE_SECS);
            if old {
                let _ = std::fs::remove_file(f.path());
            }
        }
    }
}

/// The ask, as a plan's JSON carries it (to plan it again on apply).
#[derive(Clone, Debug, PartialEq)]
pub enum Ask {
    NewFolder(String),
    Copy(String, String),
    Remove(String),
    Write(Vec<String>),
}

impl Ask {
    pub fn from_json(j: &Json) -> Result<Ask, String> {
        let s = |k: &str| j.get(k).and_then(Json::str).map(str::to_string);
        let need = |k: &str| s(k).ok_or_else(|| format!("send {k}"));
        Ok(match s("op").as_deref() {
            Some("new_folder") => Ask::NewFolder(need("path")?),
            Some("copy") => Ask::Copy(need("from")?, need("to")?),
            Some("remove") => Ask::Remove(need("path")?),
            Some("write") => Ask::Write(paths(j)),
            _ => return Err("op is new_folder, copy, remove, write or check".into()),
        })
    }

    fn json(&self) -> Vec<(&'static str, Json)> {
        match self {
            Ask::NewFolder(p) => vec![("op", "new_folder".into()), ("path", p.as_str().into())],
            Ask::Copy(a, b) => vec![
                ("op", "copy".into()),
                ("from", a.as_str().into()),
                ("to", b.as_str().into()),
            ],
            Ask::Remove(p) => vec![("op", "remove".into()), ("path", p.as_str().into())],
            Ask::Write(ps) => vec![
                ("op", "write".into()),
                (
                    "files",
                    Json::Arr(
                        ps.iter()
                            .map(|p| Json::obj(vec![("path", p.as_str().into())]))
                            .collect(),
                    ),
                ),
            ],
        }
    }
}

/// `{files: [{path}, ..]}`'s paths.
pub fn paths(j: &Json) -> Vec<String> {
    match j.get("files") {
        Some(Json::Arr(v)) => v
            .iter()
            .filter_map(|f| f.get("path").and_then(Json::str).map(str::to_string))
            .collect(),
        _ => vec![],
    }
}

/// The plan for an ask. A write's bytes are the caller's staged uploads, whole.
pub fn plan(t: &dyn Tree, root: &Path, account: u64, ask: &Ask) -> Result<Plan, FileError> {
    match ask {
        Ask::NewFolder(p) => files::plan_new_folder(t, p),
        Ask::Copy(a, b) => files::plan_copy(t, a, b, &[]),
        Ask::Remove(p) => files::plan_remove(t, p),
        Ask::Write(ps) => {
            let mut w = vec![];
            for p in ps {
                let bytes = std::fs::read(staged(root, account, p)).map_err(|_| FileError::Refused {
                    path: p.clone(),
                    why: "no upload of it is staged: send it first".into(),
                })?;
                w.push((p.clone(), bytes));
            }
            files::plan_write(t, w)
        }
    }
}

/// The paths a plan changes (made, written, moved, edited, removed): `touched` less what it only
/// reads (a copy's source).
pub fn changed(p: &Plan) -> Vec<String> {
    let mut out: Vec<String> = p.dirs.clone();
    out.extend(p.copies.iter().map(|c| c.1.clone()));
    for (a, b) in &p.moves {
        out.push(a.clone());
        out.push(b.clone());
    }
    out.extend(p.writes.iter().map(|w| w.0.clone()));
    out.extend(p.edits.iter().map(|e| e.file.clone()));
    out.extend(p.removes.iter().cloned());
    out.sort();
    out.dedup();
    out
}

/// A plan's fingerprint: what it would do, written bytes by their hash.
pub fn digest(p: &Plan) -> String {
    let mut s = String::new();
    for d in &p.dirs {
        s.push_str(&format!("d {d}\n"));
    }
    for (a, b) in p.copies.iter().chain(&p.moves) {
        s.push_str(&format!("c {a} {b}\n"));
    }
    for (path, b) in &p.writes {
        s.push_str(&format!(
            "w {path} {}\n",
            crate::util::hex(&crate::util::sha256(b))
        ));
    }
    for e in &p.edits {
        s.push_str(&format!("e {} {} {:x}\n", e.file, e.from, e.base));
    }
    for r in &p.removes {
        s.push_str(&format!("r {r}\n"));
    }
    // the users a remove would leave pointing at nothing: shown, so part of what was agreed
    for u in &p.warnings {
        s.push_str(&format!("u {} {}\n", u.file, u.line));
    }
    crate::util::hex(&crate::util::sha256(s.as_bytes()))
}

/// The plan as its preview: what it makes, copies, writes, edits, removes, and the uses it would
/// leave pointing at nothing, with the ask and its digest (what apply sends back).
pub fn preview(ask: &Ask, p: &Plan) -> Json {
    let strs = |v: &[String]| Json::Arr(v.iter().map(|x| x.as_str().into()).collect());
    let mut f = ask.json();
    f.extend([
        ("digest", digest(p).into()),
        ("dirs", strs(&p.dirs)),
        (
            "copies",
            Json::Arr(
                p.copies
                    .iter()
                    .map(|(a, b)| Json::Arr(vec![a.as_str().into(), b.as_str().into()]))
                    .collect(),
            ),
        ),
        (
            "writes",
            Json::Arr(p.writes.iter().map(|w| w.0.as_str().into()).collect()),
        ),
        (
            "edits",
            Json::Arr(p.edits.iter().map(|e| e.file.as_str().into()).collect()),
        ),
        ("removes", strs(&p.removes)),
        (
            "warnings",
            Json::Arr(
                p.warnings
                    .iter()
                    .map(|u| {
                        Json::obj(vec![
                            ("file", u.file.as_str().into()),
                            ("line", f64::from(u.line).into()),
                            ("text", u.text.as_str().into()),
                        ])
                    })
                    .collect(),
            ),
        ),
    ]);
    Json::obj(f)
}

/// A file operation's refusal, as a sentence with what to do.
pub fn worded(e: &FileError) -> (u16, String) {
    let code = match e {
        FileError::NotFound { .. } => 404,
        FileError::Exists { .. } | FileError::Stale { .. } => 409,
        FileError::Refused { .. } => 403,
        FileError::Io { .. } => 500,
        _ => 400,
    };
    let mut t = e.text();
    if let Some(c) = t.get(..1) {
        t = format!("{}{}", c.to_uppercase(), &t[1..]);
    }
    if !t.ends_with('.') {
        t.push('.');
    }
    (code, t)
}

/// The people who have `path` (or, a folder, a document under it) open, the caller left out:
/// "bo has plate.fg open. Ask them to close it, or try again once they have."
pub fn open_refusal(people: &[String], path: &str) -> Option<String> {
    let name = path.rsplit('/').next().unwrap_or(path);
    let who = match people {
        [] => return None,
        [one] => format!("{one} has"),
        [one, rest @ ..] => format!(
            "{one} and {} {} have",
            rest.len(),
            if rest.len() == 1 { "other" } else { "others" }
        ),
    };
    Some(format!(
        "{who} {name} open. Ask them to close it, or try again once they have."
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn open_documents_are_named_in_words() {
        assert_eq!(open_refusal(&[], "a/plate.fg"), None);
        assert_eq!(
            open_refusal(&["bo".into()], "a/plate.fg").unwrap(),
            "bo has plate.fg open. Ask them to close it, or try again once they have."
        );
        assert_eq!(
            open_refusal(&["bo".into(), "cy".into(), "di".into()], "plate.fg").unwrap(),
            "bo and 2 others have plate.fg open. Ask them to close it, or try again once they have."
        );
        assert!(dotted(".forgecad/x") && dotted("a/.git") && !dotted("a/b.fg"));
    }
}
