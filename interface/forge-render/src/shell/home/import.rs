//! Documents' Import (research/hosted/HOME.md §3.5, with the UX lead's decisions): files picked or
//! dropped come into the folder shown (or the folder row they were dropped on), converted in the
//! app, never on a server:
//!
//! - STEP, IGES, Parasolid and BREP: `<stem>.fg` holding `body = import("<file>")` beside the file
//!   (`forge_import::model`, the importer the CLI shares);
//! - FreeCAD `.FCStd`: one `.fg` per body (`forge_import::fcstd`), each building or saying why;
//! - a zipped project: its files, paths checked (`forge_import::project`);
//! - `.fg`, DXF, DWG, STL, 3MF, OBJ and images: copied as they are.
//!
//! The original is always kept beside what was made from it, and nothing is overwritten. Each
//! source file is one `forge_lang::files::plan_write`, applied all or nothing, after a pre-check
//! (its type, its size, a name already there) that writes nothing: a clash offers "Keep both".
//! The work runs on a worker thread; the tray at the bottom of Documents shows each file's bar
//! and result, and a chip in the status bar says how it goes.

use super::super::Shell;
use super::super::theme::{self, S1, S2};
use super::{Section, count, size};
use crate::shell::docs::DocKind;
use egui::{Color32, Rect, RichText, Sense, Stroke, StrokeKind, pos2, vec2};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

/// The most one file and one import may be (the server's defaults, §3.5).
pub const FILE_MAX: u64 = 200 << 20;
pub const TOTAL_MAX: u64 = 1 << 30;

/// What Import reads, as its hover and a refusal list them.
pub const READS: &str = ".fg, STEP, IGES, Parasolid, BREP, FreeCAD (.FCStd), DXF, DWG, STL, 3MF, OBJ, PNG, JPEG, SVG and zipped projects (.zip)";

/// How a file comes in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum How {
    Model,
    Fcstd,
    Zip,
    Copy,
}

fn how(name: &str) -> Option<How> {
    if forge_import::model::is_model_name(name) {
        return Some(How::Model);
    }
    let ext = name
        .rsplit_once('.')
        .map(|(_, e)| e.to_ascii_lowercase())
        .unwrap_or_default();
    match ext.as_str() {
        "fcstd" => Some(How::Fcstd),
        "zip" => Some(How::Zip),
        "fg" | "dxf" | "dwg" | "stl" | "3mf" | "obj" | "png" | "jpg" | "jpeg" | "svg" => Some(How::Copy),
        _ => None,
    }
}

/// A file's state in the tray.
#[derive(Clone, Debug, PartialEq)]
pub enum State {
    Waiting,
    Working,
    /// Done: the documents made (path, kind), the files copied as they are, the lines of a fold
    /// (a FreeCAD file's bodies), and whether anything was converted (its original kept beside).
    Made {
        made: Vec<(String, DocKind)>,
        /// Documents copied as they are (a `.fg`): counted in `copied`, and opened from the row.
        kept: Vec<String>,
        copied: usize,
        fold: Vec<String>,
        converted: bool,
    },
    /// Refused before anything was written: why, and the name that would keep both.
    Refused {
        why: String,
        keep_both: Option<String>,
    },
    Cancelled,
}

impl State {
    pub fn finished(&self) -> bool {
        !matches!(self, State::Waiting | State::Working)
    }
}

/// One file of an import.
pub struct Row {
    /// This row's id (a page's upload reports by it).
    pub id: u64,
    pub src: PathBuf,
    pub name: String,
    pub size: u64,
    /// A server's folder (`dest` its path there).
    pub server: Option<String>,
    /// The folder it goes into, and the name it is written as there.
    pub dest: PathBuf,
    pub target: String,
    pub state: Arc<Mutex<State>>,
    /// Bytes done (read, converted, written).
    pub done: Arc<AtomicU64>,
    pub cancel: Arc<AtomicBool>,
    pub fold_open: bool,
}

impl Row {
    pub fn state(&self) -> State {
        self.state.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
}

#[derive(Default)]
pub struct Import {
    pub rows: Vec<Row>,
    /// The tray open (else its header only).
    pub open: bool,
    /// A result not yet seen: the status chip stays until the tray is looked at.
    pub unread: bool,
    /// Rows to start at the next frame (so a Cancel in between leaves nothing).
    queued: Vec<usize>,
    /// Rows finished when the tray last scrolled to its newest.
    scrolled: usize,
}

impl Import {
    /// Files to bring into `dest`, started at the next frame.
    pub fn add(&mut self, files: Vec<PathBuf>, dest: PathBuf) {
        self.add_to(files, dest, None);
    }

    /// Files to bring into a server's folder `dest`, uploaded in chunks.
    pub fn add_to(&mut self, files: Vec<PathBuf>, dest: PathBuf, server: Option<String>) {
        for src in files {
            let name = src
                .file_name()
                .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
            let size = forge_dirs::fs::metadata(&src).map_or(0, |m| m.len());
            self.queued.push(self.rows.len());
            static IDS: AtomicU64 = AtomicU64::new(1);
            self.rows.push(Row {
                id: IDS.fetch_add(1, Ordering::Relaxed),
                target: name.clone(),
                src,
                name,
                size,
                server: server.clone(),
                dest: dest.clone(),
                state: Arc::new(Mutex::new(State::Waiting)),
                done: Arc::default(),
                cancel: Arc::default(),
                fold_open: false,
            });
        }
        // the tray opens with its first files, and stays as it was left after that
        if self.rows.len() == self.queued.len() {
            self.open = true;
        }
        self.unread = true;
    }

    /// A page's uploads: how far each got, and how it ended.
    pub fn take_web(&mut self) {
        let cancelled: Vec<u64> = self
            .rows
            .iter()
            .filter(|r| r.cancel.load(Ordering::Relaxed))
            .map(|r| r.id)
            .collect();
        let (progress, done) = super::web::with(|w| {
            // the page asks between chunks (`app_import_cancelled`)
            w.cancelled = cancelled;
            (std::mem::take(&mut w.progress), std::mem::take(&mut w.done))
        });
        for r in &self.rows {
            if let Some(n) = progress.get(&r.id) {
                r.done.store(*n, Ordering::Relaxed);
            }
            if let Some(st) = done.get(&r.id) {
                *r.state.lock().unwrap_or_else(|e| e.into_inner()) = st.clone();
                r.done.store(r.size, Ordering::Relaxed);
            }
        }
    }

    pub fn running(&self) -> bool {
        self.rows.iter().any(|r| !r.state().finished())
    }

    /// Cancel one file, or all still to finish: a cancelled file leaves nothing behind.
    pub fn cancel(&self, k: usize) {
        if let Some(r) = self.rows.get(k) {
            r.cancel.store(true, Ordering::Relaxed);
        }
    }

    pub fn cancel_all(&self) {
        for r in &self.rows {
            r.cancel.store(true, Ordering::Relaxed);
        }
    }

    /// "Keep both": the refused file again, under the free name offered.
    pub fn keep_both(&mut self, k: usize) {
        let Some(r) = self.rows.get_mut(k) else { return };
        let State::Refused {
            keep_both: Some(name),
            ..
        } = r.state()
        else {
            return;
        };
        r.target = name;
        r.cancel.store(false, Ordering::Relaxed);
        r.done.store(0, Ordering::Relaxed);
        *r.state.lock().unwrap_or_else(|e| e.into_inner()) = State::Waiting;
        self.queued.push(k);
        self.unread = true;
    }

    /// Files added and not yet started (they start at the next frame: one is asked for).
    pub fn waiting(&self) -> bool {
        !self.queued.is_empty()
    }

    /// The queued rows started, on one worker thread, in turn.
    fn start(&mut self, ctx: &egui::Context) {
        if self.queued.is_empty() {
            return;
        }
        let jobs: Vec<Job> = std::mem::take(&mut self.queued)
            .into_iter()
            .filter_map(|k| self.rows.get(k))
            .map(|r| Job {
                id: r.id,
                src: r.src.clone(),
                dest: r.dest.clone(),
                server: r.server.clone(),
                target: r.target.clone(),
                size: r.size,
                state: r.state.clone(),
                done: r.done.clone(),
                cancel: r.cancel.clone(),
            })
            .collect();
        let waker = ctx.clone();
        let run = move || {
            let mut total = 0u64;
            for j in jobs {
                total += j.size;
                let st = if j.cancel.load(Ordering::Relaxed) {
                    State::Cancelled
                } else {
                    *j.state.lock().unwrap_or_else(|e| e.into_inner()) = State::Working;
                    j.run(total)
                };
                *j.state.lock().unwrap_or_else(|e| e.into_inner()) = st;
                waker.request_repaint();
            }
        };
        #[cfg(not(target_arch = "wasm32"))]
        {
            let _ = std::thread::Builder::new().name("home-import".into()).spawn(run);
        }
        #[cfg(target_arch = "wasm32")]
        run();
    }

    /// The result in words, plural-aware: "3 parts and 1 assembly made, originals kept beside
    /// them; 1 refused".
    pub fn summary(&self) -> String {
        let mut c = Counts::default();
        let (mut refused, mut cancelled, mut converted) = (0, 0, 0);
        for r in &self.rows {
            let st = r.state();
            let k = counts(&st);
            c.parts += k.parts;
            c.asms += k.asms;
            c.drawings += k.drawings;
            c.docs += k.docs;
            c.copied += k.copied;
            match st {
                State::Made { converted: true, .. } => converted += 1,
                State::Refused { .. } => refused += 1,
                State::Cancelled => cancelled += 1,
                _ => {}
            }
        }
        let mut out: Vec<String> = vec![];
        if let Some(list) = made_list(&c) {
            out.push(if converted == 1 {
                format!("{list} made, the original kept beside it")
            } else if converted > 1 {
                format!("{list} made, originals kept beside them")
            } else {
                format!("{list} made")
            });
        }
        if c.copied > 0 {
            out.push(format!("{} copied", count(c.copied, "file", "files")));
        }
        if refused > 0 {
            out.push(format!("{refused} refused"));
        }
        if cancelled > 0 {
            out.push(format!("{cancelled} cancelled"));
        }
        if out.is_empty() {
            "Nothing imported yet".into()
        } else {
            out.join("; ")
        }
    }
}

/// What one finished file made, counted as the tray's row and the summary both count it.
#[derive(Default)]
struct Counts {
    parts: usize,
    asms: usize,
    drawings: usize,
    docs: usize,
    copied: usize,
}

fn counts(st: &State) -> Counts {
    let mut c = Counts::default();
    if let State::Made { made, copied, .. } = st {
        c.copied = *copied;
        for (_, k) in made {
            match k {
                DocKind::Part | DocKind::SheetMetal => c.parts += 1,
                DocKind::Assembly => c.asms += 1,
                DocKind::Drawing => c.drawings += 1,
                _ => c.docs += 1,
            }
        }
    }
    c
}

/// "1 part and 1 assembly", "2 files".
fn made_list(c: &Counts) -> Option<String> {
    let made: Vec<String> = [
        (c.parts, "part", "parts"),
        (c.asms, "assembly", "assemblies"),
        (c.drawings, "drawing", "drawings"),
        (c.docs, "document", "documents"),
    ]
    .into_iter()
    .filter(|x| x.0 > 0)
    .map(|(n, one, many)| count(n, one, many))
    .collect();
    match made.len() {
        0 => None,
        1 => Some(made[0].clone()),
        n => Some(format!("{} and {}", made[..n - 1].join(", "), made[n - 1])),
    }
}

/// A finished row's words where its files went: "1 part made in fixtures", "Copied to fixtures"
/// (a `.fg` brought in as it is), and whether part of it failed (the warning colour).
pub fn row_words(st: &State, into: &str) -> (String, bool) {
    let (words, warn) = made_words(st);
    let c = counts(st);
    if made_list(&c).is_none() && c.copied > 0 && !warn {
        return if c.copied == 1 {
            (format!("Copied to {into}"), false)
        } else {
            (
                format!("{} copied to {into}", count(c.copied, "file", "files")),
                false,
            )
        };
    }
    (format!("{words} in {into}"), warn)
}

/// A finished row's words, and whether part of it failed (the warning colour): "1 part made",
/// "1 part made, 1 file copied", "→ 1 part (1 didn't build: why)".
pub fn made_words(st: &State) -> (String, bool) {
    let State::Made { fold, .. } = st else {
        return (String::new(), false);
    };
    let c = counts(st);
    let bad: Vec<&String> = fold.iter().filter(|f| f.contains("didn't build")).collect();
    let stopped: Vec<&String> = fold.iter().filter(|f| f.contains(" stopped: ")).collect();
    if !bad.is_empty() || !fold.is_empty() {
        let mut w = format!("\u{2192} {}", made_list(&c).unwrap_or_else(|| "nothing".into()));
        let why = |f: &String| f.split(": ").skip(1).collect::<Vec<_>>().join(": ");
        if let Some(first) = bad.first() {
            w.push_str(&format!(" ({} didn't build: {})", bad.len(), why(first)));
        }
        if let Some(first) = stopped.first() {
            w.push_str(&format!(" ({} built part way: {})", stopped.len(), why(first)));
        }
        return (w, !bad.is_empty() || !stopped.is_empty());
    }
    let mut parts: Vec<String> = vec![];
    if let Some(m) = made_list(&c) {
        parts.push(format!("{m} made"));
    }
    if c.copied > 0 {
        parts.push(format!("{} copied", count(c.copied, "file", "files")));
    }
    (parts.join(", "), false)
}

/// One file's work, on the worker thread.
struct Job {
    /// Its row's id (a page's upload reports by it).
    #[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
    id: u64,
    src: PathBuf,
    dest: PathBuf,
    /// A server's folder: `dest` is then its path there, and the files are uploaded.
    server: Option<String>,
    target: String,
    size: u64,
    state: Arc<Mutex<State>>,
    done: Arc<AtomicU64>,
    cancel: Arc<AtomicBool>,
}

/// The next free "frame-2.step" (and "frame-2.fg") in `dest`.
fn free_name(dest: &Path, name: &str, derived: &dyn Fn(&str) -> Vec<String>) -> Option<String> {
    let (stem, ext) = match name.split_once('.') {
        Some((s, e)) => (s.to_string(), format!(".{e}")),
        None => (name.to_string(), String::new()),
    };
    let there = |p: &str| forge_dirs::fs::exists(dest.join(p));
    (2..1000)
        .map(|n| format!("{stem}-{n}{ext}"))
        .find(|c| !there(c) && derived(c).iter().all(|d| !there(d)))
}

impl Job {
    fn run(&self, total: u64) -> State {
        let name = self.target.clone();
        let refuse = |why: String| State::Refused { why, keep_both: None };
        let Some(how) = how(&name) else {
            let ext = name
                .rsplit_once('.')
                .map_or(String::new(), |(_, e)| format!(".{e}"));
            return refuse(format!(
                "{name}: ForgeCAD can't read {}. It imports {READS}.",
                if ext.is_empty() {
                    "a file with no extension".to_string()
                } else {
                    ext
                }
            ));
        };
        if self.size > FILE_MAX {
            return refuse(format!(
                "{name} is {}: past the {} a file may be. Split it, or import it from the CLI.",
                size(self.size),
                size(FILE_MAX)
            ));
        }
        if total > TOTAL_MAX {
            return refuse(format!(
                "{name} would take this import past the {} an import may be. Import it on its own.",
                size(TOTAL_MAX)
            ));
        }
        // the names it would write, for the clash check and Keep both's offer
        let derived = |n: &str| -> Vec<String> {
            match how {
                How::Model => forge_import::model::part_name(n).into_iter().collect(),
                _ => vec![],
            }
        };
        let clash = std::iter::once(name.clone())
            .chain(derived(&name))
            .find(|n| self.server.is_none() && forge_dirs::fs::exists(self.dest.join(n)));
        if let Some(n) = clash {
            return State::Refused {
                why: format!("{n}: a file of that name is already here."),
                keep_both: free_name(&self.dest, &name, &derived),
            };
        }
        let data = match forge_dirs::fs::read(&self.src) {
            Ok(d) => d,
            Err(e) => {
                return refuse(format!(
                    "{name} could not be read: {e}. Check it is there and readable."
                ));
            }
        };
        self.done.store(self.size / 3, Ordering::Relaxed);
        let mut writes: Vec<(String, Vec<u8>)> = vec![];
        let mut made: Vec<(String, DocKind)> = vec![];
        let mut kept: Vec<String> = vec![];
        let mut fold: Vec<String> = vec![];
        let mut copied = 0;
        let converted = how != How::Copy;
        match how {
            How::Model => {
                let imp = match forge_import::model::read(&name, &data) {
                    Ok(i) => i,
                    Err(why) => return refuse(format!("{why}. Check it opens in the program that made it.")),
                };
                if let Err(why) = forge_import::model::part_name(&name) {
                    return refuse(why);
                }
                // a part reading it, or a STEP assembly's files: what `forgecad import` makes
                let docs = match forge_import::model::documents(&name, &imp) {
                    Ok(d) => d,
                    Err(why) => return refuse(format!("{name}: {why}.")),
                };
                if let Some(a) = &docs.assembly {
                    fold.extend(a.refused.iter().map(|r| format!("Left out {r}")));
                }
                writes.push((name.clone(), data));
                for (f, text) in docs.files {
                    made.push((f.clone(), forge_lang::doc_kind::doc_kind(&text)));
                    writes.push((f, text.into_bytes()));
                }
            }
            How::Fcstd => {
                // the entry point `forgecad import` and File > Import use: the same part files
                let imp = match forge_import::fcstd::import(&name, &data, None) {
                    Ok(i) => i,
                    Err(why) => return refuse(format!("{name}: FreeCAD's file would not read ({why}).")),
                };
                let bodies = &imp.bodies;
                for (b, f) in bodies.iter().zip(&imp.files) {
                    // a part file wherever the CLI writes one (`Imported::writes`), a body
                    // translated up to a feature included
                    match (&b.fail, &b.fg) {
                        (None, Some(fg)) => {
                            made.push((f.clone(), forge_lang::doc_kind::doc_kind(fg)));
                            writes.push((f.clone(), fg.clone().into_bytes()));
                            fold.push(format!("{}: {f}", b.name));
                        }
                        (Some(fail), Some(fg)) => {
                            made.push((f.clone(), forge_lang::doc_kind::doc_kind(fg)));
                            writes.push((f.clone(), fg.clone().into_bytes()));
                            fold.push(format!("{} stopped: {}", b.name, fail.why()));
                        }
                        (Some(fail), None) => fold.push(format!("{} didn't build: {}", b.name, fail.why())),
                        (None, None) => fold.push(format!("{} didn't build: nothing to make of it", b.name)),
                    }
                }
                if made.is_empty() {
                    return refuse(format!(
                        "{name}: none of its {} built. {}",
                        count(bodies.len(), "body", "bodies"),
                        fold.join("; ")
                    ));
                }
                writes.insert(0, (name.clone(), data));
            }
            How::Zip => {
                let entries = match forge_import::project::unpack(&name, &data) {
                    Ok(e) => e,
                    Err(why) => return refuse(format!("{why}. Nothing from it was written.")),
                };
                for (p, b) in &entries {
                    if p.to_ascii_lowercase().ends_with(".fg") {
                        made.push((
                            p.clone(),
                            forge_lang::doc_kind::doc_kind(&String::from_utf8_lossy(b)),
                        ));
                    } else {
                        copied += 1;
                    }
                }
                writes.push((name.clone(), data));
                writes.extend(entries);
            }
            How::Copy => {
                // as it is: copied, not made (a `.fg` opens from its row all the same)
                if name.to_ascii_lowercase().ends_with(".fg") {
                    kept.push(name.clone());
                }
                copied = 1;
                writes.push((name.clone(), data));
            }
        }
        self.done.store(self.size * 2 / 3, Ordering::Relaxed);
        // the last moment to stop: nothing has been written yet
        if self.cancel.load(Ordering::Relaxed) {
            return State::Cancelled;
        }
        if let Some(server) = &self.server {
            return match self.upload(
                server,
                &name,
                writes,
                &derived,
                (&made, &kept, copied, &fold, converted),
            ) {
                Ok(()) => State::Made {
                    made,
                    kept,
                    copied,
                    fold,
                    converted,
                },
                Err(st) => st,
            };
        }
        let mut tree = forge_lang::files::DiskTree::new(&self.dest);
        let done = forge_lang::files::plan_write(&tree, writes)
            .and_then(|p| forge_lang::files::apply(&mut tree, &p));
        if let Err(e) = done {
            let keep_both = matches!(e, forge_lang::files::FileError::Exists { .. })
                .then(|| free_name(&self.dest, &name, &derived))
                .flatten();
            return State::Refused {
                why: super::super::collab::sentence(&e.text()),
                keep_both,
            };
        }
        self.done.store(self.size, Ordering::Relaxed);
        let dest = self.dest.clone();
        State::Made {
            made: made
                .into_iter()
                .map(|(p, k)| (dest.join(p).to_string_lossy().into_owned(), k))
                .collect(),
            kept: kept
                .into_iter()
                .map(|p| dest.join(p).to_string_lossy().into_owned())
                .collect(),
            copied,
            fold,
            converted,
        }
    }
}

impl Job {
    /// The files into a server's folder: its pre-check (names, clashes, rights, limits) before
    /// any byte, then each in 1 MiB chunks (Cancel between them drops what was staged), then one
    /// write planned and applied there.
    #[cfg(not(target_arch = "wasm32"))]
    fn upload(
        &self,
        server: &str,
        name: &str,
        writes: Vec<(String, Vec<u8>)>,
        derived: &dyn Fn(&str) -> Vec<String>,
        _result: Result_<'_>,
    ) -> Result<(), State> {
        use super::fileops::{json_text, server_post};
        use forge_agent::json::Json;
        let dir = self.dest.to_string_lossy().replace('\\', "/");
        let at = |p: &str| {
            if dir.is_empty() {
                p.to_string()
            } else {
                format!("{dir}/{p}")
            }
        };
        let check = |files: &[(String, u64)]| -> Result<Vec<Option<String>>, String> {
            let body = Json::obj(vec![
                ("op", "check".into()),
                (
                    "files",
                    Json::Arr(
                        files
                            .iter()
                            .map(|(p, n)| {
                                Json::obj(vec![
                                    ("path", at(p).as_str().into()),
                                    ("size", (*n as f64).into()),
                                ])
                            })
                            .collect(),
                    ),
                ),
            ]);
            let got = server_post(server, "/api/files/plan", &json_text(&body))?;
            Ok(match got.get("files") {
                Some(Json::Arr(v)) => v
                    .iter()
                    .map(|f| f.get("refused").and_then(Json::str).map(str::to_string))
                    .collect(),
                _ => vec![],
            })
        };
        let sizes: Vec<(String, u64)> = writes.iter().map(|(p, b)| (p.clone(), b.len() as u64)).collect();
        let refused = check(&sizes).map_err(|why| State::Refused { why, keep_both: None })?;
        if let Some(why) = refused.into_iter().flatten().next() {
            // a clash offers the next name both it and what it makes are free under
            let keep_both = why.contains("already here").then(|| {
                let (stem, ext) = name
                    .split_once('.')
                    .map_or((name.to_string(), String::new()), |(s, e)| {
                        (s.to_string(), format!(".{e}"))
                    });
                (2..50).map(|n| format!("{stem}-{n}{ext}")).find(|c| {
                    let mut names = vec![(c.clone(), 0)];
                    names.extend(derived(c).into_iter().map(|d| (d, 0)));
                    check(&names).is_ok_and(|r| r.iter().all(Option::is_none))
                })
            });
            return Err(State::Refused {
                why,
                keep_both: keep_both.flatten(),
            });
        }
        let r = forge_remote::user_remotes()
            .into_iter()
            .find(|r| r.name == server)
            .ok_or_else(|| State::Refused {
                why: format!("You are signed out of {server}. Sign in, then import again."),
                keep_both: None,
            })?
            .remote();
        let all: u64 = writes.iter().map(|w| w.1.len() as u64).sum::<u64>().max(1);
        let mut sent = 0u64;
        let drop_staged = || {
            for (p, _) in &writes {
                let _ = forge_remote::http_bytes(
                    &r,
                    "DELETE",
                    &format!("/api/files/upload?path={}", forge_remote::query_value(&at(p))),
                    None,
                );
            }
        };
        for (p, bytes) in &writes {
            let mut off = 0usize;
            loop {
                if self.cancel.load(Ordering::Relaxed) {
                    drop_staged();
                    return Err(State::Cancelled);
                }
                let end = (off + (1 << 20)).min(bytes.len());
                let url = format!(
                    "/api/files/upload?path={}&offset={off}",
                    forge_remote::query_value(&at(p))
                );
                let (st, body) = forge_remote::http_bytes(
                    &r,
                    "POST",
                    &url,
                    Some(("application/octet-stream", &bytes[off..end])),
                )
                .map_err(|_| State::Refused {
                    why: format!(
                        "{server} could not be reached mid-upload. Import {name} again when it is back."
                    ),
                    keep_both: None,
                })?;
                if st != 200 {
                    drop_staged();
                    let why = Json::parse(&String::from_utf8_lossy(&body))
                        .ok()
                        .and_then(|j| j.get("error").and_then(Json::str).map(str::to_string))
                        .unwrap_or_else(|| format!("{server} refused {p} ({st})."));
                    return Err(State::Refused { why, keep_both: None });
                }
                sent += (end - off) as u64;
                self.done
                    .store(self.size * 2 / 3 + self.size / 3 * sent / all, Ordering::Relaxed);
                off = end;
                if off >= bytes.len() {
                    break;
                }
            }
        }
        if self.cancel.load(Ordering::Relaxed) {
            drop_staged();
            return Err(State::Cancelled);
        }
        let ask = Json::obj(vec![
            ("op", "write".into()),
            (
                "files",
                Json::Arr(
                    writes
                        .iter()
                        .map(|(p, _)| Json::obj(vec![("path", at(p).as_str().into())]))
                        .collect(),
                ),
            ),
        ]);
        let done = server_post(server, "/api/files/plan", &json_text(&ask)).and_then(|plan| {
            server_post(
                server,
                "/api/files/apply",
                &format!("{{\"plan\":{}}}", json_text(&plan)),
            )
        });
        if let Err(why) = done {
            drop_staged();
            return Err(State::Refused { why, keep_both: None });
        }
        self.done.store(self.size, Ordering::Relaxed);
        Ok(())
    }

    /// In a page: the files staged in the app's filesystem and handed to the page, which uploads
    /// them with the session cookie and says how it ended (`app_import_done`); the row works
    /// until then.
    #[cfg(target_arch = "wasm32")]
    fn upload(
        &self,
        server: &str,
        name: &str,
        writes: Vec<(String, Vec<u8>)>,
        derived: &dyn Fn(&str) -> Vec<String>,
        result: Result_<'_>,
    ) -> Result<(), State> {
        use forge_agent::json::Json;
        let Some(base) = super::web::base_of(server) else {
            return Err(State::Refused {
                why: format!("This page doesn't know {server} any more. Reload it, then import again."),
                keep_both: None,
            });
        };
        let mut files = vec![];
        for (p, b) in writes {
            let staged = format!("/.upload/{}/{p}", self.id);
            forge_dirs::fs::mem::load(&staged, b);
            files.push(Json::obj(vec![
                ("path", p.as_str().into()),
                ("staged", staged.as_str().into()),
            ]));
        }
        // the names Keep both would try: the page checks them on the server
        let (stem, ext) = name
            .split_once('.')
            .map_or((name.to_string(), String::new()), |(s, e)| {
                (s.to_string(), format!(".{e}"))
            });
        let tries: Vec<Json> = (2..20)
            .map(|n| {
                let c = format!("{stem}-{n}{ext}");
                let mut all = vec![Json::from(c.as_str())];
                all.extend(derived(&c).into_iter().map(Json::from));
                Json::Arr(all)
            })
            .collect();
        let job = Json::obj(vec![
            ("id", (self.id as f64).into()),
            ("server", server.into()),
            ("base", base.as_str().into()),
            ("dir", self.dest.to_string_lossy().as_ref().into()),
            ("name", name.into()),
            ("size", (self.size as f64).into()),
            ("files", Json::Arr(files)),
            ("keep_both", Json::Arr(tries)),
            // what the row says once the page has written it (its paths there)
            ("result", {
                let (made, kept, copied, fold, converted) = result;
                let dir = self.dest.to_string_lossy().replace('\\', "/");
                let at = |p: &str| {
                    if dir.is_empty() {
                        p.to_string()
                    } else {
                        format!("{dir}/{p}")
                    }
                };
                let strs = |v: Vec<String>| Json::Arr(v.into_iter().map(Json::from).collect());
                Json::obj(vec![
                    ("made", strs(made.iter().map(|(p, _)| at(p)).collect())),
                    ("kept", strs(kept.iter().map(|p| at(p)).collect())),
                    ("copied", (copied as f64).into()),
                    ("fold", strs(fold.to_vec())),
                    ("converted", converted.into()),
                ])
            }),
        ]);
        let mut text = String::new();
        job.write(&mut text);
        super::web::ask_upload(&text);
        Err(State::Working)
    }
}

/// What a row says once its files are written: made, kept, copied, fold, converted.
type Result_<'a> = (&'a [(String, DocKind)], &'a [String], usize, &'a [String], bool);

/// Where Import puts files now, and why it can't if it can't.
pub enum Dest {
    Here(PathBuf, String),
    /// A server's folder (its name, the folder's path there, in words).
    Server(String, String, String),
    Off(String),
}

impl Shell {
    /// Files brought into Documents' folder (what Import's picker and a drop do).
    pub fn home_import(&mut self, files: Vec<PathBuf>, dest: PathBuf) {
        self.home.docs.import.add(files, dest);
    }

    /// Where Import goes: the folder shown, named ("Import into fixtures › frames").
    pub fn import_dest(&self) -> Dest {
        let d = &self.home.docs;
        match (&d.place, &d.dir) {
            _ if d.everywhere && !d.search.trim().is_empty() => {
                Dest::Off("Clear the search first: Import goes into the folder shown.".into())
            }
            (super::documents::Place::Folder(root), Some(dir)) => {
                let base = Path::new(root)
                    .file_name()
                    .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
                let rel = Path::new(dir)
                    .strip_prefix(root)
                    .map(|r| r.to_string_lossy().replace('/', " \u{203a} "))
                    .unwrap_or_default();
                let words = if rel.is_empty() {
                    base
                } else {
                    format!("{base} \u{203a} {rel}")
                };
                Dest::Here(PathBuf::from(dir), words)
            }
            (super::documents::Place::Server(name), Some(dir)) => {
                let words = if dir.is_empty() {
                    name.clone()
                } else {
                    format!("{name} \u{203a} {}", dir.replace('/', " \u{203a} "))
                };
                let here = if dir.is_empty() {
                    name.clone()
                } else {
                    dir.rsplit('/').next().unwrap_or(dir).to_string()
                };
                match d.dir_role.as_deref() {
                    _ if cfg!(target_arch = "wasm32") && super::web::base_of(name).is_none() => {
                        Dest::Off(format!("This page doesn't know {name}: reload it from its link."))
                    }
                    Some("editor" | "admin") => Dest::Server(name.clone(), dir.clone(), words),
                    Some(r) => Dest::Off(format!("You can't add files to {here}: you're a {r}.")),
                    None => Dest::Off(format!(
                        "You can't add files to {here}: you're not an editor there."
                    )),
                }
            }
            _ => {
                Dest::Off("Choose a folder in Places first: Recent lists documents from many folders.".into())
            }
        }
    }

    /// The tray's height, for the listing above it.
    pub(super) fn import_tray_h(&self, room: f32) -> f32 {
        let im = &self.home.docs.import;
        if im.rows.is_empty() {
            0.0
        } else if im.open {
            // at least a row with a whole refusal under it (four lines wrapped, Keep both) and
            // the limits' own line when narrow
            (64.0 + 44.0 * im.rows.len() as f32)
                .min(room * 0.45)
                .max(200.0_f32.min(room * 0.6))
        } else {
            34.0
        }
    }

    /// The Import tray at the bottom of Documents: a header with the limits, a row per file, a
    /// total line with Cancel all.
    pub(super) fn import_tray(&mut self, ui: &mut egui::Ui, r: Rect) {
        let ctx = ui.ctx().clone();
        self.home.docs.import.start(&ctx);
        self.home.docs.import.take_web();
        if self.home.docs.import.running() {
            ctx.request_repaint_after(std::time::Duration::from_millis(50));
        }
        if self.home.docs.import.open {
            self.home.docs.import.unread = false;
        }
        let t = self.theme;
        ui.painter().rect_filled(r, theme::R1, t.surface);
        ui.painter()
            .rect_stroke(r, theme::R1, Stroke::new(1.0, t.line), StrokeKind::Inside);
        let mut child = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(r.shrink2(vec2(S2, S1)))
                .layout(egui::Layout::top_down(egui::Align::Min)),
        );
        let ui = &mut child;
        ui.spacing_mut().item_spacing = vec2(S2, S1);
        let mut places: Vec<(String, Rect)> = vec![];
        let im = &mut self.home.docs.import;
        let rows = im.rows.len();
        let finished = im.rows.iter().filter(|r| r.state().finished()).count();
        let all: u64 = im.rows.iter().map(|r| r.size).sum();
        let done: u64 = im.rows.iter().map(|r| r.done.load(Ordering::Relaxed)).sum();
        let mut asks: Vec<(usize, &'static str)> = vec![];
        let mut open_now: Option<String> = None;
        let narrow = ui.available_width() < 700.0;
        let limits = RichText::new(format!(
            "Up to {} a file, {} an import",
            size(FILE_MAX),
            size(TOTAL_MAX)
        ))
        .font(theme::small())
        .color(t.ink2);
        ui.horizontal(|ui| {
            ui.label(RichText::new("Import").strong());
            let h = ui.add(egui::Button::new(if im.open { "Hide" } else { "Show" }).frame(false));
            places.push(("import:tray".into(), h.rect));
            if h.clicked() {
                im.open = !im.open;
            }
            let line = if im.running() {
                format!(
                    "{finished} of {} \u{b7} {} of {}",
                    count(rows, "file", "files"),
                    size(done),
                    size(all)
                )
            } else {
                im.summary()
            };
            // the words in the room left of the button (cut, the whole on hover); the limits
            // under them when narrow
            let room = (ui.available_width() - 100.0).max(0.0);
            ui.allocate_ui_with_layout(
                vec2(room, 20.0),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    ui.add(egui::Label::new(RichText::new(line).color(t.ink2)).truncate());
                    if !narrow {
                        ui.add(egui::Label::new(limits.clone()).truncate());
                    }
                },
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if im.running() {
                    let c = ui.button("Cancel all");
                    places.push(("import:cancel_all".into(), c.rect));
                    if c.clicked() {
                        asks.push((usize::MAX, "cancel_all"));
                    }
                } else {
                    let c = ui.button("Clear");
                    places.push(("import:clear".into(), c.rect));
                    if c.clicked() {
                        asks.push((usize::MAX, "clear"));
                    }
                }
            });
        });
        if narrow {
            ui.label(limits);
        }
        if im.open {
            egui::ScrollArea::vertical()
                .id_salt("home-import")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    // the tray's width, so a row's words and buttons wrap inside it (never cut,
                    // and a button goes under its words when narrow)
                    let w = ui.available_width();
                    for (k, row) in im.rows.iter_mut().enumerate() {
                        let st = row.state();
                        ui.set_max_width(w);
                        ui.horizontal_wrapped(|ui| {
                            ui.set_max_width(w);
                            ui.allocate_ui_with_layout(
                                vec2(180.0, 18.0),
                                egui::Layout::left_to_right(egui::Align::Center),
                                |ui| {
                                    ui.set_min_width(180.0);
                                    ui.add(egui::Label::new(RichText::new(&row.target).strong()).truncate());
                                },
                            );
                            let got = row.done.load(Ordering::Relaxed);
                            let frac = if row.size == 0 {
                                if st.finished() { 1.0 } else { 0.0 }
                            } else {
                                got as f32 / row.size as f32
                            };
                            match &st {
                                State::Waiting | State::Working => {
                                    ui.label(
                                        RichText::new(format!("{} of {}", size(got), size(row.size)))
                                            .font(theme::small())
                                            .color(t.ink2),
                                    );
                                    ui.add(egui::ProgressBar::new(frac).desired_width(160.0));
                                    if row.cancel.load(Ordering::Relaxed) {
                                        // a server's upload stops between chunks, not inside one
                                        let w = if row.server.is_some() && st == State::Working {
                                            "Cancelling after the current 1 MB\u{2026}"
                                        } else {
                                            "Cancelling\u{2026}"
                                        };
                                        let l = ui.label(RichText::new(w).color(t.ink2));
                                        places.push((format!("import:cancelling:{}", row.target), l.rect));
                                    } else {
                                        let c = ui.button("Cancel");
                                        places.push((format!("import:cancel:{}", row.target), c.rect));
                                        if c.clicked() {
                                            asks.push((k, "cancel"));
                                        }
                                    }
                                }
                                State::Made { made, kept, fold, .. } => {
                                    let into = row
                                        .dest
                                        .file_name()
                                        .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
                                    let (words, warn) = row_words(&st, &into);
                                    ui.add(
                                        egui::Label::new(RichText::new(words).color(if warn {
                                            t.warn
                                        } else {
                                            t.success
                                        }))
                                        .wrap(),
                                    );
                                    if !fold.is_empty() {
                                        let f = ui.add(
                                            egui::Button::new(if row.fold_open { "Less" } else { "More" })
                                                .frame(false),
                                        );
                                        places.push((format!("import:fold:{}", row.target), f.rect));
                                        if f.clicked() {
                                            row.fold_open = !row.fold_open;
                                        }
                                    }
                                    // a server's files open from its project folder on this computer
                                    let opens = made.iter().map(|(p, _)| p).chain(kept.iter());
                                    for path in opens.filter(|_| row.server.is_none()).take(3) {
                                        let n = Path::new(path)
                                            .file_name()
                                            .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
                                        let o = ui.button(format!("Open {n}"));
                                        places.push((format!("import:open:{n}"), o.rect));
                                        if o.clicked() {
                                            open_now = Some(path.clone());
                                        }
                                    }
                                }
                                // a refusal's words wrap under the row (never cut), below
                                State::Refused { .. } => {
                                    ui.label(RichText::new("Refused").color(t.error));
                                }
                                State::Cancelled => {
                                    ui.label(RichText::new("Cancelled: nothing was written").color(t.ink2));
                                }
                            }
                        });
                        if let State::Refused { why, keep_both } = &st {
                            ui.scope(|ui| {
                                ui.set_max_width(w);
                                ui.add(egui::Label::new(RichText::new(why).color(t.error)).wrap());
                            });
                            if let Some(n) = keep_both {
                                let b = ui.button(format!("Keep both ({n})"));
                                places.push((format!("import:keep_both:{}", row.target), b.rect));
                                if b.clicked() {
                                    asks.push((k, "keep_both"));
                                }
                            }
                        }
                        if row.fold_open
                            && let State::Made { fold, .. } = &st
                        {
                            for l in fold {
                                ui.label(
                                    RichText::new(format!("    {l}"))
                                        .font(theme::small())
                                        .color(t.ink2),
                                );
                            }
                        }
                    }
                    // a row just finished (the newest, last): in view, its words whole
                    if finished != im.scrolled {
                        im.scrolled = finished;
                        ui.scroll_to_cursor(Some(egui::Align::BOTTOM));
                    }
                });
        }
        self.places.extend(places);
        if let Some(p) = open_now {
            self.open_paths.push(p);
        }
        for (k, what) in asks {
            let im = &mut self.home.docs.import;
            match what {
                "cancel_all" => im.cancel_all(),
                "cancel" => im.cancel(k),
                "keep_both" => im.keep_both(k),
                "clear" => {
                    im.rows.clear();
                    im.unread = false;
                }
                _ => {}
            }
        }
        self.home.docs.rescan_if_imported();
    }

    /// The status bar's chip while an import runs or has a result not seen: "Importing 3 of 5 ·
    /// 44 %", "Imported: 1 refused". A click opens Documents with the tray open.
    pub(in crate::shell) fn import_chip(&mut self, ui: &mut egui::Ui, right: f32, st: Rect) -> f32 {
        let im = &self.home.docs.import;
        if im.rows.is_empty() || !(im.running() || im.unread) {
            return right;
        }
        let words = if im.running() {
            let n = im.rows.len();
            let fin = im.rows.iter().filter(|r| r.state().finished()).count();
            let all: u64 = im.rows.iter().map(|r| r.size).sum::<u64>().max(1);
            let done: u64 = im.rows.iter().map(|r| r.done.load(Ordering::Relaxed)).sum();
            format!(
                "Importing {} of {n} \u{b7} {} %",
                (fin + 1).min(n),
                done * 100 / all
            )
        } else {
            format!("Imported: {}", im.summary())
        };
        let t = self.theme;
        let g = ui.fonts_mut(|f| f.layout_no_wrap(words.clone(), theme::small(), Color32::WHITE));
        let w = g.size().x + 2.0 * S2;
        let r = Rect::from_min_size(pos2(right - w - S2, st.top() + 2.0), vec2(w, st.height() - 4.0));
        let resp = ui.interact(r, ui.scope_id().with("import-chip"), Sense::click());
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &words));
        ui.painter().rect_filled(
            r,
            theme::R1,
            if resp.hovered() {
                t.accent.gamma_multiply(1.15)
            } else {
                t.accent
            },
        );
        ui.painter().galley(
            pos2(r.left() + S2, r.center().y - g.size().y * 0.5),
            g,
            Color32::WHITE,
        );
        self.note("import:chip", r);
        if resp.clicked() {
            self.home.show();
            self.home.section = Section::Documents;
            self.home.docs.import.open = true;
            self.home.docs.import.unread = false;
        }
        r.left()
    }
}

impl Shell {
    /// Files dragged over Documents: the highlight follows the pointer (a folder row, else the
    /// folder shown) and says where they would go, or why not in the refusal colour; a drop there
    /// imports them.
    pub(super) fn docs_drop(&mut self, ui: &mut egui::Ui) {
        let (mut hovered, mut dropped, mut at) = ui.ctx().input(|i| {
            (
                i.raw
                    .hovered_files
                    .iter()
                    .filter_map(|f| f.path.clone())
                    .collect::<Vec<_>>(),
                // a page's drop has the file's name only, not where it is: not imported from here
                i.raw
                    .dropped_files
                    .iter()
                    .map(|f| f.path().to_path_buf())
                    .filter(|p| p.is_absolute())
                    .collect::<Vec<_>>(),
                i.pointer.latest_pos(),
            )
        });
        // a page's: what its script saw dragged over it and dropped (with the bytes read in)
        let (hover, drops) = super::web::with(|w| (w.hover, std::mem::take(&mut w.dropped)));
        if let Some((x, y)) = hover {
            hovered.push(PathBuf::from("(dragged)"));
            at = Some(pos2(x, y));
        }
        if let Some((files, x, y)) = drops.into_iter().next() {
            dropped = files.into_iter().map(PathBuf::from).collect();
            at = Some(pos2(x, y));
        }
        if hovered.is_empty() && dropped.is_empty() {
            return;
        }
        let d = &self.home.docs;
        let on_row = at.and_then(|p| d.folder_rows.iter().find(|(r, _)| r.contains(p)).cloned());
        type Target = (PathBuf, Option<String>, String, Rect);
        let target: Result<Target, (String, Rect)> = match (on_row, self.import_dest()) {
            (Some((r, path)), Dest::Here(..)) => {
                let name = Path::new(&path)
                    .file_name()
                    .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
                Ok((PathBuf::from(path), None, name, r))
            }
            (_, Dest::Here(dir, words)) => Ok((dir, None, words, d.listing_rect.unwrap_or(Rect::NOTHING))),
            (_, Dest::Server(server, dir, words)) => Ok((
                PathBuf::from(dir),
                Some(server),
                words,
                d.listing_rect.unwrap_or(Rect::NOTHING),
            )),
            (_, Dest::Off(why)) => Err((why, d.listing_rect.unwrap_or(Rect::NOTHING))),
        };
        let t = self.theme;
        if !hovered.is_empty() {
            let (r, words, ink) = match &target {
                Ok((_, _, w, r)) => (*r, format!("Drop to import into {w}"), t.accent),
                Err((why, r)) => (*r, why.clone(), t.error),
            };
            let p = ui.painter();
            p.rect_filled(r, theme::R1, ink.gamma_multiply(0.12));
            p.rect_stroke(r, theme::R1, Stroke::new(2.0, ink), StrokeKind::Inside);
            let g = ui.fonts_mut(|f| {
                f.layout(
                    words,
                    theme::body(),
                    Color32::WHITE,
                    (r.width() - 4.0 * S2).max(80.0),
                )
            });
            let size = g.size() + vec2(2.0 * S2, S1 * 2.0);
            // centred in the listing, clear of its column headers; on a folder's row, at its
            // right end, clear of the name
            let chip = if r.height() > 3.0 * size.y {
                Rect::from_center_size(r.center(), size)
            } else {
                Rect::from_min_size(pos2(r.right() - S2 - size.x, r.center().y - size.y * 0.5), size)
            };
            ui.painter().rect_filled(chip, theme::R1, ink);
            ui.painter().galley(chip.min + vec2(S2, S1), g, Color32::WHITE);
            self.note("docs:drop", r);
        }
        if !dropped.is_empty() {
            match target {
                Ok((dest, server, _, _)) => self.home.docs.import.add_to(dropped, dest, server),
                Err((why, _)) => self.status = why,
            }
        }
    }
}

impl Shell {
    /// Files dragged over an open document's view: a drop there opens them in tabs of their own,
    /// as File › Open does, and the view says so (Home's Documents imports into a project).
    pub(in crate::shell) fn view_drop_note(&mut self, ui: &mut egui::Ui) {
        let hovering = ui.ctx().input(|i| !i.raw.hovered_files.is_empty());
        if !hovering || self.view_rect.width() < 10.0 {
            return;
        }
        let t = self.theme;
        let r = self.view_rect.shrink(S2);
        let p = ui.painter();
        p.rect_stroke(r, theme::R1, Stroke::new(2.0, t.accent), StrokeKind::Inside);
        let words = "Drop to open it in a tab of its own, as File \u{203a} Open does. To bring files into a project, drop them on Home \u{203a} Documents.";
        let g = ui.fonts_mut(|f| {
            f.layout(
                words.to_string(),
                theme::body(),
                Color32::WHITE,
                r.width() - 4.0 * S2,
            )
        });
        let chip = Rect::from_min_size(
            pos2(r.left() + S2, r.top() + S2),
            g.size() + vec2(2.0 * S2, 2.0 * S1),
        );
        p.rect_filled(chip, theme::R1, t.accent);
        p.galley(chip.min + vec2(S2, S1), g, Color32::WHITE);
        self.note("view:drop", chip);
    }
}
