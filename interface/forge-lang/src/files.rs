//! A project's files as a whole: which files use a file (where-used), and the operations that keep
//! those uses true: move or rename a file or folder with every reference to it rewritten, copy
//! one (Save As), remove one (warned of its users), make a folder, write new files in (Import),
//! and Pack and Go (a document and everything it reads, as a zip).
//!
//! Every operation is planned first, as a pure function of the files (`Tree`): the plan is the
//! preview, every change it will make with the text it replaces. `apply` then carries a plan out
//! on a `TreeMut`, all or nothing: each file it edits is checked first to be as it was planned
//! (else `Stale`), and a failure part way undoes what was done. The same code runs on the disk
//! (`DiskTree`, through `forge_dirs::fs`, so in a page too) and on a server's store.
//!
//! A reference is a string in a Forge file that names another file of the project, relative to
//! the naming file's folder: `part("plate.fg")`, `subassembly("../frame/rail.fg|with: ..")`,
//! `use("shop.fg")`, `import("well.step")`, `source("arm.fg")`, a drawing's `assembly(..)`. Strings
//! are read by the language's own lexer, so a comment's never counts, and only a string that names
//! a file that is there is taken for one.
//!
//! Paths are relative to the project's root, `/`-separated, with no `.`, `..`, or empty parts.

use crate::syntax::{Tok, TokKind};
use std::collections::{BTreeMap, BTreeSet};

/// A file or folder in a listing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub path: String,
    pub is_dir: bool,
}

/// A project's files, read.
pub trait Tree {
    /// What is directly in folder `dir` (`""` is the root), links left out.
    fn list(&self, dir: &str) -> Vec<Entry>;
    /// A plain file's bytes; `None` for no file, a folder, a link, or a file too big to read.
    fn read(&self, path: &str) -> Option<Vec<u8>>;
    /// `Some(true)` for a folder, `Some(false)` for a file, `None` for nothing (or a link).
    fn kind(&self, path: &str) -> Option<bool> {
        if path.is_empty() {
            return Some(true);
        }
        let (dir, _) = split(path);
        self.list(dir)
            .into_iter()
            .find(|e| e.path == path)
            .map(|e| e.is_dir)
    }
}

/// A project's files, changed. Each call is one step; `apply` undoes steps itself.
pub trait TreeMut: Tree {
    fn mkdir(&mut self, path: &str) -> Result<(), FileError>;
    fn write(&mut self, path: &str, bytes: &[u8]) -> Result<(), FileError>;
    /// A file or folder to a place where nothing is.
    fn rename(&mut self, from: &str, to: &str) -> Result<(), FileError>;
    fn copy(&mut self, from: &str, to: &str) -> Result<(), FileError>;
    /// A file, or a folder and all in it.
    fn remove(&mut self, path: &str) -> Result<(), FileError>;
}

/// Why an operation can't be planned or carried out. Nothing was changed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FileError {
    NotFound {
        path: String,
    },
    /// Something is there already; `with` is the other path of a clash within the plan.
    Exists {
        path: String,
        with: Option<String>,
    },
    /// Out of the project (`..` past its root, or an absolute path).
    Outside {
        path: String,
    },
    /// A link on the way: never followed, never moved.
    Link {
        path: String,
    },
    /// Not a name a file can have here (empty, a `"`, `|` or newline, `.`/`..` as a part).
    BadName {
        path: String,
    },
    /// Changed since the plan was made: plan again.
    Stale {
        path: String,
    },
    /// The store said no (a permission, a document open elsewhere): its words.
    Refused {
        path: String,
        why: String,
    },
    Io {
        path: String,
        why: String,
    },
}

impl FileError {
    pub fn kind(&self) -> &'static str {
        match self {
            FileError::NotFound { .. } => "NotFound",
            FileError::Exists { .. } => "Exists",
            FileError::Outside { .. } => "Outside",
            FileError::Link { .. } => "Link",
            FileError::BadName { .. } => "BadName",
            FileError::Stale { .. } => "Stale",
            FileError::Refused { .. } => "Refused",
            FileError::Io { .. } => "Io",
        }
    }

    pub fn path(&self) -> &str {
        match self {
            FileError::NotFound { path }
            | FileError::Exists { path, .. }
            | FileError::Outside { path }
            | FileError::Link { path }
            | FileError::BadName { path }
            | FileError::Stale { path }
            | FileError::Refused { path, .. }
            | FileError::Io { path, .. } => path,
        }
    }

    pub fn text(&self) -> String {
        match self {
            FileError::NotFound { path } => format!("{path} isn't there"),
            FileError::Exists { path, with: None } => format!("{path} is there already"),
            FileError::Exists { path, with: Some(w) } => format!("{path} and {w} would be the same file"),
            FileError::Outside { path } => format!("{path} is outside the project"),
            FileError::Link { path } => format!("{path} is a link: links are never moved or followed"),
            FileError::BadName { path } => format!("{path:?} isn't a name a file can have here"),
            FileError::Stale { path } => format!("{path} changed since this was planned: plan it again"),
            FileError::Refused { path, why } => format!("{path}: {why}"),
            FileError::Io { path, why } => format!("{path}: {why}"),
        }
    }
}

/// What a use is, by the call that makes it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// `part(..)` in a part or an assembly.
    Part,
    Subassembly,
    /// `use(..)`: another file's shared values and functions.
    Use,
    /// A drawing's `part(..)` or `assembly(..)`.
    Drawing,
    /// `in_context(..)`: a plane from an assembly.
    InContext,
    /// A robot's `source(..)`.
    RobotSource,
    /// Anything else a file reads by name: `import`, a font, a schematic or its library, a rule.
    Data,
}

impl Kind {
    pub fn word(self) -> &'static str {
        match self {
            Kind::Part => "part",
            Kind::Subassembly => "subassembly",
            Kind::Use => "use",
            Kind::Drawing => "drawing",
            Kind::InContext => "in_context",
            Kind::RobotSource => "source",
            Kind::Data => "data",
        }
    }
}

/// One file's use of another.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Use {
    /// The file that uses it.
    pub file: String,
    pub kind: Kind,
    /// The call it is in (`part`, `import`, `text`, ..), `""` for none.
    pub call: String,
    /// The file it names, from the root.
    pub target: String,
    /// The string's bytes in `file`, quotes and all.
    pub span: (u32, u32),
    /// 1-based.
    pub line: u32,
    pub col: u32,
    /// The line it is on, trimmed.
    pub text: String,
}

/// One string rewritten in a file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Change {
    /// In the file's text as it was.
    pub span: (u32, u32),
    pub old: String,
    pub new: String,
}

/// A file's new text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Edit {
    /// Where the new text goes (after the plan's moves and copies).
    pub file: String,
    /// The file whose text this is made from, and that text's hash: checked before anything is
    /// written.
    pub from: String,
    pub base: u128,
    pub text: String,
    pub changes: Vec<Change>,
}

/// What an operation will do, in the order `apply` does it: folders made, files copied, moved,
/// written new, edited, removed.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Plan {
    pub dirs: Vec<String>,
    pub copies: Vec<(String, String)>,
    pub moves: Vec<(String, String)>,
    pub writes: Vec<(String, Vec<u8>)>,
    pub edits: Vec<Edit>,
    pub removes: Vec<String>,
    /// Uses that the plan leaves pointing at nothing (a removed file's users).
    pub warnings: Vec<Use>,
}

impl Plan {
    /// Every path the plan reads, writes, moves or removes: what a store checks its rights on.
    pub fn touched(&self) -> Vec<String> {
        let mut out = BTreeSet::new();
        out.extend(self.dirs.iter().cloned());
        for (a, b) in self.copies.iter().chain(&self.moves) {
            out.insert(a.clone());
            out.insert(b.clone());
        }
        out.extend(self.writes.iter().map(|w| w.0.clone()));
        for e in &self.edits {
            out.insert(e.file.clone());
            out.insert(e.from.clone());
        }
        out.extend(self.removes.iter().cloned());
        out.into_iter().collect()
    }

    pub fn is_empty(&self) -> bool {
        self.dirs.is_empty()
            && self.copies.is_empty()
            && self.moves.is_empty()
            && self.writes.is_empty()
            && self.edits.is_empty()
            && self.removes.is_empty()
    }
}

// ---- paths ----

/// `a/b/c.fg` → (`a/b`, `c.fg`); a root file's folder is `""`.
fn split(path: &str) -> (&str, &str) {
    path.rsplit_once('/').unwrap_or(("", path))
}

fn dir_of(path: &str) -> &str {
    split(path).0
}

fn join(dir: &str, name: &str) -> String {
    if dir.is_empty() {
        name.to_string()
    } else {
        format!("{dir}/{name}")
    }
}

/// A path as the project names it: `/`-separated, `.` and `..` resolved; `None` if it leaves the
/// root, is absolute, or is empty.
pub fn norm(path: &str) -> Option<String> {
    let p = path.replace('\\', "/");
    if p.starts_with('/') || p.contains(':') {
        return None;
    }
    let mut parts: Vec<&str> = Vec::new();
    for s in p.split('/') {
        match s {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            s => parts.push(s),
        }
    }
    (!parts.is_empty()).then(|| parts.join("/"))
}

/// A path the plan may make: plain names only.
fn checked(path: &str) -> Result<String, FileError> {
    let bad = || FileError::BadName {
        path: path.to_string(),
    };
    if path.is_empty() || path.contains(['"', '|', '\n', '\r', '\0']) {
        return Err(bad());
    }
    if path.starts_with('/') || path.contains(':') {
        return Err(FileError::Outside {
            path: path.to_string(),
        });
    }
    if path.replace('\\', "/").split('/').any(|s| s == "..") {
        return Err(FileError::Outside {
            path: path.to_string(),
        });
    }
    norm(path).ok_or_else(bad)
}

/// The text a file in `from_dir` names `to` by: the shortest relative path.
pub fn relative(from_dir: &str, to: &str) -> String {
    let a: Vec<&str> = from_dir.split('/').filter(|s| !s.is_empty()).collect();
    let b: Vec<&str> = to.split('/').collect();
    let common = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let mut out: Vec<&str> = vec![".."; a.len() - common];
    out.extend(&b[common..]);
    out.join("/")
}

fn under(path: &str, dir: &str) -> bool {
    path.len() > dir.len() && path.starts_with(dir) && path.as_bytes()[dir.len()] == b'/'
}

fn hash(b: &[u8]) -> u128 {
    forge_math::hash::hash128(b)
}

/// Every file under `dir` (recursively), and every folder.
fn walk(t: &dyn Tree, dir: &str, files: &mut Vec<String>, dirs: &mut Vec<String>) {
    for e in t.list(dir) {
        // a hidden folder (.git, .forge) holds no project's files
        if split(&e.path).1.starts_with('.') && e.is_dir {
            continue;
        }
        if e.is_dir {
            dirs.push(e.path.clone());
            walk(t, &e.path, files, dirs);
        } else {
            files.push(e.path);
        }
    }
}

fn all_files(t: &dyn Tree) -> Vec<String> {
    let (mut f, mut d) = (Vec::new(), Vec::new());
    walk(t, "", &mut f, &mut d);
    f.sort();
    f
}

// ---- references ----

/// A string in a Forge file that names a file: where, what it says, and the call it is in.
struct Ref {
    span: (u32, u32),
    /// The path as written, its `|variant` cut off.
    path: String,
    /// The `|variant`, if any, kept as it is.
    rest: String,
    call: String,
}

/// The strings in `src` that could name files: every string in a call's arguments.
fn refs(src: &str) -> Vec<Ref> {
    let Ok(toks) = crate::syntax::lex(src) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for (k, t) in toks.iter().enumerate() {
        let TokKind::Str(s) = &t.kind else { continue };
        let Some(call) = call_of(&toks[..k]) else { continue };
        if s.is_empty() || s.contains('\n') {
            continue;
        }
        let (path, rest) = match s.split_once('|') {
            Some((p, r)) => (p.to_string(), format!("|{r}")),
            None => (s.clone(), String::new()),
        };
        out.push(Ref {
            span: (t.span.lo, t.span.hi),
            path,
            rest,
            call,
        });
    }
    out
}

/// The call whose arguments the tokens end inside: the name before the open bracket.
fn call_of(before: &[Tok]) -> Option<String> {
    let mut depth = 0i32;
    for (k, t) in before.iter().enumerate().rev() {
        match &t.kind {
            TokKind::Op(")") | TokKind::Op("]") | TokKind::Op("}") => depth += 1,
            TokKind::Op("[") | TokKind::Op("{") => {
                if depth == 0 {
                    // a list or record argument: still the call's
                    continue;
                }
                depth -= 1;
            }
            TokKind::Op("(") => {
                if depth == 0 {
                    return match k.checked_sub(1).map(|j| &before[j].kind) {
                        Some(TokKind::Id(n)) => Some(n.clone()),
                        _ => Some(String::new()),
                    };
                }
                depth -= 1;
            }
            TokKind::Nl if depth == 0 => return None,
            _ => {}
        }
    }
    None
}

fn kind_of(call: &str, drawing: bool) -> Kind {
    match call {
        "part" | "assembly" if drawing => Kind::Drawing,
        "part" => Kind::Part,
        "subassembly" => Kind::Subassembly,
        "use" => Kind::Use,
        "in_context" => Kind::InContext,
        "source" => Kind::RobotSource,
        _ => Kind::Data,
    }
}

fn is_forge(path: &str) -> bool {
    path.ends_with(".fg")
}

/// A Forge file's text, if it is one and reads.
fn text_of(t: &dyn Tree, path: &str) -> Option<String> {
    if !is_forge(path) {
        return None;
    }
    String::from_utf8(t.read(path)?).ok()
}

fn line_col(src: &str, at: u32) -> (u32, u32, String) {
    let at = (at as usize).min(src.len());
    let start = src[..at].rfind('\n').map_or(0, |i| i + 1);
    let end = src[at..].find('\n').map_or(src.len(), |i| at + i);
    let line = src[..at].matches('\n').count() as u32 + 1;
    let col = src[start..at].chars().count() as u32 + 1;
    (line, col, src[start..end].trim().to_string())
}

/// The uses in one file of files that are there.
fn uses_in(file: &str, src: &str, exists: &dyn Fn(&str) -> bool) -> Vec<Use> {
    let drawing = crate::drawing::is_drawing(src);
    let dir = dir_of(file);
    refs(src)
        .into_iter()
        .filter_map(|r| {
            let target = norm(&join(dir, &r.path))?;
            if !exists(&target) {
                return None;
            }
            let (line, col, text) = line_col(src, r.span.0);
            Some(Use {
                file: file.to_string(),
                kind: kind_of(&r.call, drawing),
                call: r.call,
                target,
                span: r.span,
                line,
                col,
                text,
            })
        })
        .collect()
}

/// Every use of `path` (a file, or anything in a folder) by any Forge file of the project, in
/// file order. Direct uses only: ask again of each user for theirs.
pub fn where_used(t: &dyn Tree, path: &str) -> Vec<Use> {
    let Some(path) = norm(path) else { return Vec::new() };
    let files = all_files(t);
    let set: BTreeSet<&str> = files.iter().map(String::as_str).collect();
    let mut out = Vec::new();
    for f in &files {
        let Some(src) = text_of(t, f) else { continue };
        out.extend(
            uses_in(f, &src, &|p| set.contains(p))
                .into_iter()
                .filter(|u| u.target == path || under(&u.target, &path)),
        );
    }
    out
}

/// What a Forge file uses, of files that are there, in text order.
pub fn uses_of(t: &dyn Tree, file: &str) -> Vec<Use> {
    let Some(src) = text_of(t, file) else {
        return Vec::new();
    };
    uses_in(file, &src, &|p| t.kind(p) == Some(false))
}

// ---- rewriting ----

/// The edits that keep every reference true when files go from where `map`'s keys say to its
/// values (a file not in `map` stays). `only`, if given, limits the files whose text is rewritten
/// (by where they were).
fn rewrites(
    t: &dyn Tree,
    files: &[String],
    map: &BTreeMap<String, String>,
    only: Option<&BTreeSet<String>>,
) -> Vec<Edit> {
    let set: BTreeSet<&str> = files.iter().map(String::as_str).collect();
    let mut out = Vec::new();
    for f in files {
        if only.is_some_and(|o| !o.contains(f)) {
            continue;
        }
        let Some(src) = text_of(t, f) else { continue };
        let now = map.get(f).cloned().unwrap_or_else(|| f.clone());
        let mut changes = Vec::new();
        for r in refs(&src) {
            let Some(target) = norm(&join(dir_of(f), &r.path)) else {
                continue;
            };
            if !set.contains(target.as_str()) {
                continue;
            }
            let to = map.get(&target).cloned().unwrap_or_else(|| target.clone());
            // still names the same file from where it now is: left as written
            if norm(&join(dir_of(&now), &r.path)).as_deref() == Some(to.as_str()) {
                continue;
            }
            let new = format!("\"{}{}\"", relative(dir_of(&now), &to), r.rest);
            let old = src[r.span.0 as usize..r.span.1 as usize].to_string();
            changes.push(Change {
                span: r.span,
                old,
                new,
            });
        }
        if changes.is_empty() {
            continue;
        }
        let mut text = src.clone();
        for c in changes.iter().rev() {
            text.replace_range(c.span.0 as usize..c.span.1 as usize, &c.new);
        }
        out.push(Edit {
            file: now,
            from: f.clone(),
            base: hash(src.as_bytes()),
            text,
            changes,
        });
    }
    out
}

/// The folders to make so `path`'s folder is there, outermost first, beyond those in `made`.
fn parents(t: &dyn Tree, path: &str, made: &mut Vec<String>) -> Result<(), FileError> {
    let mut need = Vec::new();
    let mut d = dir_of(path);
    while !d.is_empty() {
        match t.kind(d) {
            Some(true) => break,
            Some(false) => {
                return Err(FileError::Exists {
                    path: d.to_string(),
                    with: None,
                });
            }
            None if made.iter().any(|m| m == d) => break,
            None => need.push(d.to_string()),
        }
        d = dir_of(d);
    }
    made.extend(need.into_iter().rev());
    Ok(())
}

fn there(t: &dyn Tree, path: &str) -> Result<bool, FileError> {
    t.kind(path).ok_or_else(|| FileError::NotFound {
        path: path.to_string(),
    })
}

fn free(t: &dyn Tree, path: &str) -> Result<(), FileError> {
    match t.kind(path) {
        None => Ok(()),
        Some(_) => Err(FileError::Exists {
            path: path.to_string(),
            with: None,
        }),
    }
}

/// Where each file goes when `from` (a file, or a folder and all in it) goes to `to`.
fn mapping(files: &[String], from: &str, to: &str, is_dir: bool) -> BTreeMap<String, String> {
    if !is_dir {
        return BTreeMap::from([(from.to_string(), to.to_string())]);
    }
    files
        .iter()
        .filter(|f| under(f, from))
        .map(|f| (f.clone(), format!("{to}{}", &f[from.len()..])))
        .collect()
}

/// Move or rename `from` (a file or a folder) to `to`, every reference to what moves rewritten,
/// and every reference out of what moves too.
pub fn plan_move(t: &dyn Tree, from: &str, to: &str) -> Result<Plan, FileError> {
    let from = checked(from)?;
    let to = checked(to)?;
    let is_dir = there(t, &from)?;
    if to == from {
        return Ok(Plan::default());
    }
    if is_dir && under(&to, &from) {
        return Err(FileError::BadName { path: to });
    }
    free(t, &to)?;
    let mut plan = Plan::default();
    parents(t, &to, &mut plan.dirs)?;
    let files = all_files(t);
    let map = mapping(&files, &from, &to, is_dir);
    plan.moves.push((from, to));
    plan.edits = rewrites(t, &files, &map, None);
    Ok(plan)
}

/// Copy `from` (a file or a folder) to `to` (Save As): the copy's references out rewritten for
/// where it is, and each file in `retarget` (its users that should use the copy) pointed at it.
pub fn plan_copy(t: &dyn Tree, from: &str, to: &str, retarget: &[String]) -> Result<Plan, FileError> {
    let from = checked(from)?;
    let to = checked(to)?;
    let is_dir = there(t, &from)?;
    if is_dir && (under(&to, &from) || to == from) {
        return Err(FileError::BadName { path: to });
    }
    free(t, &to)?;
    let mut plan = Plan::default();
    parents(t, &to, &mut plan.dirs)?;
    let files = all_files(t);
    let map = mapping(&files, &from, &to, is_dir);
    plan.copies.push((from.clone(), to.clone()));
    // the copies' own text, for where they are: moved as far as they know, the rest stays
    let copied: BTreeSet<String> = map.keys().cloned().collect();
    plan.edits = rewrites(t, &files, &map, Some(&copied));
    // the users asked to use the copy instead: their references to the original rewritten
    let mut users = BTreeSet::new();
    for r in retarget {
        let r = checked(r)?;
        there(t, &r)?;
        users.insert(r);
    }
    if !users.is_empty() {
        let mut edits = Vec::new();
        for e in rewrites_to(t, &files, &map, &users) {
            edits.push(e);
        }
        plan.edits.extend(edits);
    }
    Ok(plan)
}

/// Edits of `users` (staying where they are) so their references to `map`'s keys name its values.
fn rewrites_to(
    t: &dyn Tree,
    files: &[String],
    map: &BTreeMap<String, String>,
    users: &BTreeSet<String>,
) -> Vec<Edit> {
    let set: BTreeSet<&str> = files.iter().map(String::as_str).collect();
    let mut out = Vec::new();
    for f in users {
        let Some(src) = text_of(t, f) else { continue };
        let mut changes = Vec::new();
        for r in refs(&src) {
            let Some(target) = norm(&join(dir_of(f), &r.path)) else {
                continue;
            };
            let Some(to) = set.contains(target.as_str()).then(|| map.get(&target)).flatten() else {
                continue;
            };
            let new = format!("\"{}{}\"", relative(dir_of(f), to), r.rest);
            let old = src[r.span.0 as usize..r.span.1 as usize].to_string();
            changes.push(Change {
                span: r.span,
                old,
                new,
            });
        }
        if changes.is_empty() {
            continue;
        }
        let mut text = src.clone();
        for c in changes.iter().rev() {
            text.replace_range(c.span.0 as usize..c.span.1 as usize, &c.new);
        }
        out.push(Edit {
            file: f.clone(),
            from: f.clone(),
            base: hash(src.as_bytes()),
            text,
            changes,
        });
    }
    out
}

/// Remove `path` (a file, or a folder and all in it); its users outside it are the warnings.
pub fn plan_remove(t: &dyn Tree, path: &str) -> Result<Plan, FileError> {
    let path = checked(path)?;
    there(t, &path)?;
    let warnings = where_used(t, &path)
        .into_iter()
        .filter(|u| u.file != path && !under(&u.file, &path))
        .collect();
    Ok(Plan {
        removes: vec![path],
        warnings,
        ..Plan::default()
    })
}

/// A new folder, and any folders on the way to it.
pub fn plan_new_folder(t: &dyn Tree, path: &str) -> Result<Plan, FileError> {
    let path = checked(path)?;
    free(t, &path)?;
    let mut plan = Plan::default();
    parents(t, &path, &mut plan.dirs)?;
    plan.dirs.push(path);
    Ok(plan)
}

/// New files from outside the project (an import, a zip's members): none may be there already,
/// none may be the same file as another (paths equal ignoring case), and folders they need are
/// made.
pub fn plan_write(t: &dyn Tree, files: Vec<(String, Vec<u8>)>) -> Result<Plan, FileError> {
    let mut plan = Plan::default();
    let mut seen: BTreeMap<String, String> = BTreeMap::new();
    for (p, bytes) in files {
        let p = checked(&p)?;
        free(t, &p)?;
        if let Some(other) = seen.insert(p.to_lowercase(), p.clone()) {
            return Err(FileError::Exists {
                path: p,
                with: Some(other),
            });
        }
        parents(t, &p, &mut plan.dirs)?;
        plan.writes.push((p, bytes));
    }
    // a folder one file needs can't be a file another writes
    if let Some(w) = plan.writes.iter().find(|w| plan.dirs.contains(&w.0)) {
        return Err(FileError::Exists {
            path: w.0.clone(),
            with: None,
        });
    }
    Ok(plan)
}

/// What a plan does to files, one by one (a folder's files each): to see before it's applied, for
/// a history to record and for open documents to follow.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Effects {
    /// Files there after, new or with new text.
    pub written: Vec<String>,
    /// Files gone after (moved away or removed).
    pub gone: Vec<String>,
    /// Each moved file, from and to.
    pub moved: Vec<(String, String)>,
}

/// `plan`'s effects on `t` as it is before the plan is applied.
pub fn effects(t: &dyn Tree, plan: &Plan) -> Effects {
    let files = all_files(t);
    let each = |p: &str| -> Vec<(String, String)> {
        match t.kind(p) {
            Some(true) => files
                .iter()
                .filter(|f| under(f, p))
                .map(|f| (f.clone(), f[p.len()..].to_string()))
                .collect(),
            _ => vec![(p.to_string(), String::new())],
        }
    };
    let mut e = Effects::default();
    for (a, b) in &plan.copies {
        e.written
            .extend(each(a).into_iter().map(|(_, rest)| format!("{b}{rest}")));
    }
    for (a, b) in &plan.moves {
        for (f, rest) in each(a) {
            let to = format!("{b}{rest}");
            e.gone.push(f.clone());
            e.written.push(to.clone());
            e.moved.push((f, to));
        }
    }
    e.written.extend(plan.writes.iter().map(|w| w.0.clone()));
    e.written.extend(plan.edits.iter().map(|x| x.file.clone()));
    for r in &plan.removes {
        e.gone.extend(each(r).into_iter().map(|(f, _)| f));
    }
    e.written.sort();
    e.written.dedup();
    e.gone.retain(|g| !e.written.contains(g));
    e.gone.sort();
    e.gone.dedup();
    e
}

// ---- applying ----

/// One step done, to be undone if a later one fails.
enum Done {
    Dir(String),
    Copy(String),
    Move(String, String),
    /// Written over: what was there (`None`: nothing).
    Wrote(String, Option<Vec<u8>>),
    /// Removed: put aside at the second path until everything is done.
    Aside(String, String),
}

/// Carry `plan` out, all or nothing: every edited file is checked first to be as planned, and a
/// step that fails undoes the steps before it.
pub fn apply(tm: &mut dyn TreeMut, plan: &Plan) -> Result<(), FileError> {
    // first, nothing changed since the plan
    for e in &plan.edits {
        let now = tm
            .read(&e.from)
            .ok_or_else(|| FileError::Stale { path: e.from.clone() })?;
        if hash(&now) != e.base {
            return Err(FileError::Stale { path: e.from.clone() });
        }
    }
    for (a, b) in plan.copies.iter().chain(&plan.moves) {
        there(tm, a)?;
        free(tm, b)?;
    }
    for w in &plan.writes {
        free(tm, &w.0)?;
    }
    for r in &plan.removes {
        there(tm, r)?;
    }
    let mut done: Vec<Done> = Vec::new();
    let r = steps(tm, plan, &mut done);
    match r {
        Ok(()) => {
            // what was removed was only put aside: gone now
            for d in &done {
                if let Done::Aside(_, aside) = d {
                    let _ = tm.remove(aside);
                }
            }
            Ok(())
        }
        Err(e) => {
            for d in done.into_iter().rev() {
                let _ = match d {
                    Done::Dir(p) | Done::Copy(p) => tm.remove(&p),
                    Done::Move(a, b) => tm.rename(&b, &a),
                    Done::Wrote(p, Some(old)) => tm.write(&p, &old),
                    Done::Wrote(p, None) => tm.remove(&p),
                    Done::Aside(p, aside) => tm.rename(&aside, &p),
                };
            }
            Err(e)
        }
    }
}

fn steps(tm: &mut dyn TreeMut, plan: &Plan, done: &mut Vec<Done>) -> Result<(), FileError> {
    for d in &plan.dirs {
        tm.mkdir(d)?;
        done.push(Done::Dir(d.clone()));
    }
    for (a, b) in &plan.copies {
        tm.copy(a, b)?;
        done.push(Done::Copy(b.clone()));
    }
    for (a, b) in &plan.moves {
        tm.rename(a, b)?;
        done.push(Done::Move(a.clone(), b.clone()));
    }
    for (p, bytes) in &plan.writes {
        tm.write(p, bytes)?;
        done.push(Done::Wrote(p.clone(), None));
    }
    for e in &plan.edits {
        let old = tm.read(&e.file);
        tm.write(&e.file, e.text.as_bytes())?;
        done.push(Done::Wrote(e.file.clone(), old));
    }
    for (k, r) in plan.removes.iter().enumerate() {
        let (dir, name) = split(r);
        let aside = (0..)
            .map(|n| {
                join(
                    dir,
                    &format!(
                        ".{name}.removing{}",
                        if n == 0 { String::new() } else { n.to_string() }
                    ),
                )
            })
            .find(|p| tm.kind(p).is_none())
            .unwrap_or_else(|| format!(".removing{k}"));
        tm.rename(r, &aside)?;
        done.push(Done::Aside(r.clone(), aside));
    }
    Ok(())
}

// ---- Pack and Go ----

/// What goes into a pack besides the document and what it uses.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PackOpts {
    /// Every file in one folder, its references rewritten (names that clash take `_2`, `_3`..).
    pub flatten: bool,
    /// The drawings that use any packed file, and what they use.
    pub with_drawings: bool,
    /// Put before and after each packed file's name (its extension kept), references rewritten.
    pub prefix: String,
    pub suffix: String,
}

/// A document and everything it reads, as files to hand on.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Pack {
    /// Path in the pack, bytes.
    pub files: Vec<(String, Vec<u8>)>,
    /// The pack's files whose text was rewritten for their new names.
    pub rewritten: Vec<String>,
    /// Files the pack's files name that aren't there.
    pub missing: Vec<Use>,
}

/// Every file `doc` reads, itself first, then in the order found: what it uses, and what those
/// use; with `with_drawings`, the drawings of any of them too; and each folder's material
/// libraries (`*.toml`) beside a packed Forge file.
pub fn pack(t: &dyn Tree, doc: &str, opts: &PackOpts) -> Result<Pack, FileError> {
    let doc = checked(doc)?;
    if there(t, &doc)? {
        return Err(FileError::BadName { path: doc });
    }
    let files = all_files(t);
    let set: BTreeSet<&str> = files.iter().map(String::as_str).collect();
    let mut order: Vec<String> = Vec::new();
    let mut missing = Vec::new();
    let mut queue = vec![doc.clone()];
    let mut seen: BTreeSet<String> = BTreeSet::from([doc.clone()]);
    order.push(doc.clone());
    let mut add = |p: String, queue: &mut Vec<String>, order: &mut Vec<String>| {
        if seen.insert(p.clone()) {
            order.push(p.clone());
            queue.push(p);
        }
    };
    while let Some(f) = queue.pop() {
        let Some(src) = text_of(t, &f) else { continue };
        let dir = dir_of(&f).to_string();
        for r in refs(&src) {
            let Some(target) = norm(&join(&dir, &r.path)) else {
                continue;
            };
            if set.contains(target.as_str()) {
                add(target, &mut queue, &mut order);
            } else if looks_like_file(&r.path) && !r.path.starts_with(crate::stdparts::KEY) {
                let (line, col, text) = line_col(&src, r.span.0);
                missing.push(Use {
                    file: f.clone(),
                    kind: kind_of(&r.call, false),
                    call: r.call.clone(),
                    target,
                    span: r.span,
                    line,
                    col,
                    text,
                });
            }
        }
        for lib in files.iter().filter(|p| dir_of(p) == dir && p.ends_with(".toml")) {
            add(lib.clone(), &mut queue, &mut order);
        }
        if opts.with_drawings {
            for u in where_used(t, &f) {
                if u.kind == Kind::Drawing {
                    add(u.file, &mut queue, &mut order);
                }
            }
        }
    }
    // where each goes in the pack
    let mut map: BTreeMap<String, String> = BTreeMap::new();
    let mut taken: BTreeSet<String> = BTreeSet::new();
    for p in &order {
        let (dir, name) = split(p);
        let (stem, ext) = match name.rfind('.') {
            Some(i) if i > 0 => (&name[..i], &name[i..]),
            _ => (name, ""),
        };
        let renamed = format!("{}{stem}{}{ext}", opts.prefix, opts.suffix);
        let mut at = if opts.flatten {
            renamed.clone()
        } else {
            join(dir, &renamed)
        };
        let mut n = 2;
        while !taken.insert(at.to_lowercase()) {
            let r = format!("{}{stem}{}_{n}{ext}", opts.prefix, opts.suffix);
            at = if opts.flatten { r } else { join(dir, &r) };
            n += 1;
        }
        map.insert(p.clone(), at);
    }
    let edits: BTreeMap<String, Edit> = rewrites(t, &files, &map, Some(&order.iter().cloned().collect()))
        .into_iter()
        .map(|e| (e.from.clone(), e))
        .collect();
    let mut out = Pack {
        missing,
        ..Pack::default()
    };
    for p in &order {
        let to = map[p].clone();
        match edits.get(p) {
            Some(e) => {
                out.files.push((to.clone(), e.text.clone().into_bytes()));
                out.rewritten.push(to);
            }
            None => {
                let bytes = t.read(p).ok_or_else(|| FileError::NotFound { path: p.clone() })?;
                out.files.push((to, bytes));
            }
        }
    }
    Ok(out)
}

/// A name with a file's extension: a use that should be a file, when it isn't there.
fn looks_like_file(s: &str) -> bool {
    let name = split(s).1;
    name.rfind('.').is_some_and(|i| {
        let ext = &name[i + 1..];
        i > 0 && !ext.is_empty() && ext.len() <= 9 && ext.chars().all(|c| c.is_ascii_alphanumeric())
    })
}

/// A pack as a zip (stored, the in-tree writer).
pub fn pack_zip(p: &Pack) -> Result<Vec<u8>, FileError> {
    let members: Vec<(&str, &[u8])> = p.files.iter().map(|(n, b)| (n.as_str(), b.as_slice())).collect();
    forge_mesh::zip::write(&members).map_err(|e| FileError::Io {
        path: "pack.zip".into(),
        why: format!("{e:?}"),
    })
}

// ---- the command ----

use forge_agent::json::Json;

impl Use {
    pub fn json(&self) -> Json {
        Json::obj(vec![
            ("file", self.file.as_str().into()),
            ("kind", self.kind.word().into()),
            ("call", self.call.as_str().into()),
            ("target", self.target.as_str().into()),
            ("line", (self.line as usize).into()),
            ("col", (self.col as usize).into()),
            (
                "span",
                Json::Arr(vec![(self.span.0 as usize).into(), (self.span.1 as usize).into()]),
            ),
            ("text", self.text.as_str().into()),
        ])
    }

    /// `top.fg:3: base = part("plate.fg")`.
    pub fn line_text(&self) -> String {
        format!("{}:{}: {}", self.file, self.line, self.text)
    }
}

impl FileError {
    pub fn json(&self) -> Json {
        Json::obj(vec![
            ("ok", false.into()),
            ("error", self.kind().into()),
            ("path", self.path().into()),
            ("why", self.text().into()),
        ])
    }
}

impl Plan {
    pub fn json(&self) -> Json {
        let strs = |v: &[String]| Json::Arr(v.iter().map(|s| s.as_str().into()).collect());
        let pairs = |v: &[(String, String)]| {
            Json::Arr(
                v.iter()
                    .map(|(a, b)| Json::obj(vec![("from", a.as_str().into()), ("to", b.as_str().into())]))
                    .collect(),
            )
        };
        Json::obj(vec![
            ("dirs", strs(&self.dirs)),
            ("copies", pairs(&self.copies)),
            ("moves", pairs(&self.moves)),
            (
                "writes",
                Json::Arr(self.writes.iter().map(|w| w.0.as_str().into()).collect()),
            ),
            (
                "edits",
                Json::Arr(
                    self.edits
                        .iter()
                        .map(|e| {
                            Json::obj(vec![
                                ("file", e.file.as_str().into()),
                                ("from", e.from.as_str().into()),
                                (
                                    "changes",
                                    Json::Arr(
                                        e.changes
                                            .iter()
                                            .map(|c| {
                                                Json::obj(vec![
                                                    ("old", c.old.as_str().into()),
                                                    ("new", c.new.as_str().into()),
                                                ])
                                            })
                                            .collect(),
                                    ),
                                ),
                            ])
                        })
                        .collect(),
                ),
            ),
            ("removes", strs(&self.removes)),
            (
                "warnings",
                Json::Arr(self.warnings.iter().map(Use::json).collect()),
            ),
        ])
    }

    /// What it will do, a line each: the preview a person reads.
    pub fn text(&self) -> String {
        let mut t = String::new();
        for d in &self.dirs {
            t.push_str(&format!("new folder  {d}\n"));
        }
        for (a, b) in &self.copies {
            t.push_str(&format!("copy        {a} -> {b}\n"));
        }
        for (a, b) in &self.moves {
            t.push_str(&format!("move        {a} -> {b}\n"));
        }
        for w in &self.writes {
            t.push_str(&format!("write       {}\n", w.0));
        }
        for e in &self.edits {
            for c in &e.changes {
                t.push_str(&format!("rewrite     {}: {} -> {}\n", e.file, c.old, c.new));
            }
        }
        for r in &self.removes {
            t.push_str(&format!("remove      {r}\n"));
        }
        for w in &self.warnings {
            t.push_str(&format!("still used  {}\n", w.line_text()));
        }
        t
    }
}

/// `forgecad files ..`, run in `here`: `used ROOT PATH`, `uses ROOT FILE`, `move ROOT FROM TO`,
/// `copy ROOT FROM TO [--retarget F]..`, `rm ROOT PATH [--force]`, `mkdir ROOT PATH`, each with
/// `--dry-run` to plan only, and `pack ROOT DOC [-o OUT.zip|DIR] [--flatten] [--drawings]
/// [--prefix P] [--suffix S]`. The reply as JSON, and as text.
pub fn tool(args: &[String], here: &std::path::Path) -> Result<(Json, String), (Json, String)> {
    let usage = "files used|uses|move|copy|rm|mkdir|pack ROOT ..";
    let fail = |why: String| {
        (
            Json::obj(vec![
                ("ok", false.into()),
                ("error", "Usage".into()),
                ("why", why.as_str().into()),
            ]),
            why,
        )
    };
    let flag = |k: &str| {
        args.iter()
            .position(|a| a == k)
            .and_then(|i| args.get(i + 1))
            .cloned()
    };
    let flags = |k: &str| -> Vec<String> {
        args.iter()
            .enumerate()
            .filter(|(_, a)| *a == k)
            .filter_map(|(i, _)| args.get(i + 1).cloned())
            .collect()
    };
    let has = |k: &str| args.iter().any(|a| a == k);
    // the words, without the flags and their values
    let mut words: Vec<&str> = Vec::new();
    let mut skip = false;
    for a in args {
        if skip {
            skip = false;
            continue;
        }
        if matches!(a.as_str(), "--retarget" | "-o" | "--prefix" | "--suffix") {
            skip = true;
            continue;
        }
        if !a.starts_with("--") {
            words.push(a);
        }
    }
    let [cmd, root, rest @ ..] = words.as_slice() else {
        return Err(fail(usage.into()));
    };
    let root = here.join(root);
    if !forge_dirs::fs::is_dir(&root) {
        return Err(fail(format!("{} is no folder", root.display())));
    }
    let mut t = DiskTree::new(&root);
    let err = |e: FileError| (e.json(), e.text());
    let one = |n: usize| -> Result<Vec<&str>, (Json, String)> {
        (rest.len() == n)
            .then(|| rest.to_vec())
            .ok_or_else(|| fail(format!("{cmd} takes {n} path(s) after the root: {usage}")))
    };
    let uses = |u: Vec<Use>| {
        let text: String = u.iter().map(|u| format!("{}\n", u.line_text())).collect();
        (
            Json::obj(vec![
                ("ok", true.into()),
                ("uses", Json::Arr(u.iter().map(Use::json).collect())),
            ]),
            text,
        )
    };
    let plan = match *cmd {
        "used" => return Ok(uses(where_used(&t, one(1)?[0]))),
        "uses" => return Ok(uses(uses_of(&t, one(1)?[0]))),
        "move" => {
            let p = one(2)?;
            plan_move(&t, p[0], p[1]).map_err(err)?
        }
        "copy" => {
            let p = one(2)?;
            plan_copy(&t, p[0], p[1], &flags("--retarget")).map_err(err)?
        }
        "rm" => {
            let plan = plan_remove(&t, one(1)?[0]).map_err(err)?;
            if !plan.warnings.is_empty() && !has("--force") && !has("--dry-run") {
                let why = format!(
                    "{} is still used (--force to remove it anyway):\n{}",
                    plan.removes[0],
                    plan.text()
                );
                return Err((
                    Json::obj(vec![
                        ("ok", false.into()),
                        ("error", "StillUsed".into()),
                        ("plan", plan.json()),
                    ]),
                    why,
                ));
            }
            plan
        }
        "mkdir" => plan_new_folder(&t, one(1)?[0]).map_err(err)?,
        "pack" => {
            let doc = one(1)?[0];
            let opts = PackOpts {
                flatten: has("--flatten"),
                with_drawings: has("--drawings"),
                prefix: flag("--prefix").unwrap_or_default(),
                suffix: flag("--suffix").unwrap_or_default(),
            };
            let p = pack(&t, doc, &opts).map_err(err)?;
            let stem = split(doc).1.trim_end_matches(".fg").to_string();
            let out = here.join(flag("-o").unwrap_or_else(|| format!("{stem}-pack.zip")));
            let io = |e: std::io::Error| fail(format!("{}: {e}", out.display()));
            if out.extension().is_some_and(|x| x == "zip") {
                forge_dirs::fs::write(&out, pack_zip(&p).map_err(err)?).map_err(io)?;
            } else {
                if forge_dirs::fs::exists(&out) {
                    return Err(err(FileError::Exists {
                        path: out.display().to_string(),
                        with: None,
                    }));
                }
                for (n, b) in &p.files {
                    let f = out.join(n);
                    if let Some(d) = f.parent() {
                        forge_dirs::fs::create_dir_all(d).map_err(io)?;
                    }
                    forge_dirs::fs::write(&f, b).map_err(io)?;
                }
            }
            let mut text = format!("packed {} files into {}\n", p.files.len(), out.display());
            for m in &p.missing {
                text.push_str(&format!("missing     {} (from {})\n", m.target, m.line_text()));
            }
            let j = Json::obj(vec![
                ("ok", true.into()),
                ("out", out.display().to_string().into()),
                (
                    "files",
                    Json::Arr(p.files.iter().map(|f| f.0.as_str().into()).collect()),
                ),
                (
                    "rewritten",
                    Json::Arr(p.rewritten.iter().map(|f| f.as_str().into()).collect()),
                ),
                ("missing", Json::Arr(p.missing.iter().map(Use::json).collect())),
            ]);
            return Ok((j, text));
        }
        other => return Err(fail(format!("no files command {other:?}: {usage}"))),
    };
    let dry = has("--dry-run");
    if !dry {
        apply(&mut t, &plan).map_err(err)?;
    }
    let text = format!(
        "{}{}",
        plan.text(),
        if dry { "(dry run: nothing changed)\n" } else { "" }
    );
    Ok((
        Json::obj(vec![
            ("ok", true.into()),
            ("applied", (!dry).into()),
            ("plan", plan.json()),
        ]),
        text,
    ))
}

// ---- the disk ----

/// The largest file read whole (a pack's STEP, a mesh).
pub const READ_LIMIT: u64 = 256 << 20;

/// A project on the disk (or a page's files), under `root`: links never followed or moved.
pub struct DiskTree {
    root: std::path::PathBuf,
}

impl DiskTree {
    pub fn new(root: impl Into<std::path::PathBuf>) -> DiskTree {
        DiskTree { root: root.into() }
    }

    fn at(&self, path: &str) -> std::path::PathBuf {
        if path.is_empty() {
            self.root.clone()
        } else {
            self.root.join(path)
        }
    }

    /// Whether any part of the path (below the root) is a link.
    fn linked(&self, path: &str) -> bool {
        let mut p = self.root.clone();
        path.split('/').filter(|s| !s.is_empty()).any(|s| {
            p.push(s);
            forge_dirs::fs::symlink_metadata(&p).is_ok_and(|m| m.is_symlink())
        })
    }

    fn io(path: &str, e: std::io::Error) -> FileError {
        FileError::Io {
            path: path.to_string(),
            why: e.to_string(),
        }
    }

    fn guard(&self, path: &str) -> Result<std::path::PathBuf, FileError> {
        let p = checked(path)?;
        if self.linked(&p) {
            return Err(FileError::Link { path: p });
        }
        Ok(self.at(&p))
    }
}

impl Tree for DiskTree {
    fn list(&self, dir: &str) -> Vec<Entry> {
        if !dir.is_empty() && self.linked(dir) {
            return Vec::new();
        }
        let Ok(rd) = forge_dirs::fs::read_dir(self.at(dir)) else {
            return Vec::new();
        };
        let mut out: Vec<Entry> = rd
            .filter_map(|e| e.ok())
            .filter_map(|e| {
                let name = e.file_name().to_string_lossy().into_owned();
                let m = forge_dirs::fs::symlink_metadata(e.path()).ok()?;
                if m.is_symlink() {
                    return None;
                }
                Some(Entry {
                    path: join(dir, &name),
                    is_dir: m.is_dir(),
                })
            })
            .collect();
        out.sort_by(|a, b| a.path.cmp(&b.path));
        out
    }

    fn read(&self, path: &str) -> Option<Vec<u8>> {
        let p = self.guard(path).ok()?;
        let m = forge_dirs::fs::symlink_metadata(&p).ok()?;
        if !m.is_file() || m.len() > READ_LIMIT {
            return None;
        }
        forge_dirs::fs::read(&p).ok()
    }

    fn kind(&self, path: &str) -> Option<bool> {
        if path.is_empty() {
            return Some(true);
        }
        let p = self.guard(path).ok()?;
        let m = forge_dirs::fs::symlink_metadata(&p).ok()?;
        (!m.is_symlink()).then(|| m.is_dir())
    }
}

impl TreeMut for DiskTree {
    fn mkdir(&mut self, path: &str) -> Result<(), FileError> {
        let p = self.guard(path)?;
        forge_dirs::fs::create_dir(&p).map_err(|e| Self::io(path, e))
    }

    fn write(&mut self, path: &str, bytes: &[u8]) -> Result<(), FileError> {
        let p = self.guard(path)?;
        // beside it first, then into place: a reader never sees half a file
        let tmp = p.with_file_name(format!(
            ".{}.writing",
            p.file_name()
                .map_or(String::new(), |n| n.to_string_lossy().into_owned())
        ));
        forge_dirs::fs::write(&tmp, bytes).map_err(|e| Self::io(path, e))?;
        forge_dirs::fs::rename(&tmp, &p).map_err(|e| {
            let _ = forge_dirs::fs::remove_file(&tmp);
            Self::io(path, e)
        })
    }

    fn rename(&mut self, from: &str, to: &str) -> Result<(), FileError> {
        let a = self.guard(from)?;
        let b = self.guard(to)?;
        if forge_dirs::fs::symlink_metadata(&b).is_ok() {
            return Err(FileError::Exists {
                path: to.to_string(),
                with: None,
            });
        }
        forge_dirs::fs::rename(&a, &b).map_err(|e| Self::io(from, e))
    }

    fn copy(&mut self, from: &str, to: &str) -> Result<(), FileError> {
        let a = self.guard(from)?;
        let b = self.guard(to)?;
        if forge_dirs::fs::symlink_metadata(&b).is_ok() {
            return Err(FileError::Exists {
                path: to.to_string(),
                with: None,
            });
        }
        if self.kind(from) == Some(true) {
            forge_dirs::fs::create_dir(&b).map_err(|e| Self::io(to, e))?;
            for e in self.list(from) {
                let name = split(&e.path).1.to_string();
                if let Err(err) = self.copy(&e.path, &join(to, &name)) {
                    let _ = forge_dirs::fs::remove_dir_all(&b);
                    return Err(err);
                }
            }
            return Ok(());
        }
        forge_dirs::fs::copy(&a, &b)
            .map(|_| ())
            .map_err(|e| Self::io(from, e))
    }

    fn remove(&mut self, path: &str) -> Result<(), FileError> {
        let p = self.guard(path)?;
        let r = if self.kind(path) == Some(true) {
            forge_dirs::fs::remove_dir_all(&p)
        } else {
            forge_dirs::fs::remove_file(&p)
        };
        r.map_err(|e| Self::io(path, e))
    }
}

/// A project in memory: what the tests and a server's dry runs plan over.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MemTree {
    pub files: BTreeMap<String, Vec<u8>>,
    pub dirs: BTreeSet<String>,
}

impl MemTree {
    /// Files by path, their folders made.
    pub fn of(files: &[(&str, &str)]) -> MemTree {
        let mut t = MemTree::default();
        for (p, s) in files {
            let mut d = dir_of(p);
            while !d.is_empty() {
                t.dirs.insert(d.to_string());
                d = dir_of(d);
            }
            t.files.insert(p.to_string(), s.as_bytes().to_vec());
        }
        t
    }

    pub fn text(&self, path: &str) -> Option<&str> {
        self.files.get(path).and_then(|b| std::str::from_utf8(b).ok())
    }
}

impl Tree for MemTree {
    fn list(&self, dir: &str) -> Vec<Entry> {
        let direct = |p: &String| dir_of(p) == dir;
        let mut out: Vec<Entry> = self
            .dirs
            .iter()
            .filter(|p| direct(p))
            .map(|p| Entry {
                path: p.clone(),
                is_dir: true,
            })
            .chain(self.files.keys().filter(|p| direct(p)).map(|p| Entry {
                path: p.clone(),
                is_dir: false,
            }))
            .collect();
        out.sort_by(|a, b| a.path.cmp(&b.path));
        out
    }

    fn read(&self, path: &str) -> Option<Vec<u8>> {
        self.files.get(path).cloned()
    }

    fn kind(&self, path: &str) -> Option<bool> {
        if path.is_empty() || self.dirs.contains(path) {
            Some(true)
        } else {
            self.files.contains_key(path).then_some(false)
        }
    }
}

impl TreeMut for MemTree {
    fn mkdir(&mut self, path: &str) -> Result<(), FileError> {
        if self.kind(path).is_some() {
            return Err(FileError::Exists {
                path: path.into(),
                with: None,
            });
        }
        self.dirs.insert(path.to_string());
        Ok(())
    }

    fn write(&mut self, path: &str, bytes: &[u8]) -> Result<(), FileError> {
        if self.dirs.contains(path) || self.kind(dir_of(path)) != Some(true) {
            return Err(FileError::Io {
                path: path.into(),
                why: "no folder".into(),
            });
        }
        self.files.insert(path.to_string(), bytes.to_vec());
        Ok(())
    }

    fn rename(&mut self, from: &str, to: &str) -> Result<(), FileError> {
        if self.kind(to).is_some() {
            return Err(FileError::Exists {
                path: to.into(),
                with: None,
            });
        }
        match self.kind(from) {
            None => Err(FileError::NotFound { path: from.into() }),
            Some(false) => {
                let b = self.files.remove(from).unwrap_or_default();
                self.files.insert(to.to_string(), b);
                Ok(())
            }
            Some(true) => {
                let moved =
                    |p: &str| (p == from || under(p, from)).then(|| format!("{to}{}", &p[from.len()..]));
                self.dirs = self
                    .dirs
                    .iter()
                    .map(|d| moved(d).unwrap_or_else(|| d.clone()))
                    .collect();
                self.files = std::mem::take(&mut self.files)
                    .into_iter()
                    .map(|(p, b)| (moved(&p).unwrap_or(p), b))
                    .collect();
                Ok(())
            }
        }
    }

    fn copy(&mut self, from: &str, to: &str) -> Result<(), FileError> {
        if self.kind(to).is_some() {
            return Err(FileError::Exists {
                path: to.into(),
                with: None,
            });
        }
        match self.kind(from) {
            None => Err(FileError::NotFound { path: from.into() }),
            Some(false) => {
                let b = self.files[from].clone();
                self.files.insert(to.to_string(), b);
                Ok(())
            }
            Some(true) => {
                let moved =
                    |p: &str| (p == from || under(p, from)).then(|| format!("{to}{}", &p[from.len()..]));
                let dirs: Vec<String> = self.dirs.iter().filter_map(|d| moved(d)).collect();
                let files: Vec<(String, Vec<u8>)> = self
                    .files
                    .iter()
                    .filter_map(|(p, b)| moved(p).map(|q| (q, b.clone())))
                    .collect();
                self.dirs.extend(dirs);
                self.files.extend(files);
                Ok(())
            }
        }
    }

    fn remove(&mut self, path: &str) -> Result<(), FileError> {
        match self.kind(path) {
            None => Err(FileError::NotFound { path: path.into() }),
            Some(false) => {
                self.files.remove(path);
                Ok(())
            }
            Some(true) => {
                self.dirs.retain(|d| d != path && !under(d, path));
                self.files.retain(|p, _| !under(p, path));
                Ok(())
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_are_normed_and_made_relative() {
        assert_eq!(norm("a/./b/../c.fg").as_deref(), Some("a/c.fg"));
        assert_eq!(norm("../x.fg"), None);
        assert_eq!(norm("/etc/passwd"), None);
        assert_eq!(relative("asm", "parts/plate.fg"), "../parts/plate.fg");
        assert_eq!(relative("", "plate.fg"), "plate.fg");
        assert_eq!(relative("a/b", "a/c/d.fg"), "../c/d.fg");
        assert!(matches!(checked("a/\"b"), Err(FileError::BadName { .. })));
        assert!(matches!(checked("../b"), Err(FileError::Outside { .. })));
    }

    #[test]
    fn a_string_knows_its_call() {
        let r = refs(
            "a = part(\"x.fg\", at: (0, 0, 0))\nb = steps([\"y.fg\", 2])\n# part(\"z.fg\")\nc = \"w.fg\"\n",
        );
        let got: Vec<(String, String)> = r.into_iter().map(|r| (r.call, r.path)).collect();
        assert_eq!(
            got,
            [("part".into(), "x.fg".into()), ("steps".into(), "y.fg".into())]
        );
    }
}
