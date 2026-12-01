//! The Agent tab's backends, each on its own threads, saying what happens as `Event`s: Claude
//! Code (`claude.rs`) or Codex (`codex.rs`) run headless, or an OpenAI-compatible endpoint driven by ForgeCAD's own
//! loop and tools (`openai.rs`, `tools.rs`). `Turns` makes what an agent writes to the open file
//! one undo step a turn.

pub mod apptools;
pub mod bridge;
pub mod claude;
pub mod codex;
pub mod conversations;
#[cfg(not(target_arch = "wasm32"))]
pub mod keys;
#[cfg(target_arch = "wasm32")]
#[path = "keys_web.rs"]
pub mod keys;
pub mod mcp;
pub mod openai;
pub mod project;
pub mod tools;

pub use crate::shell::agent::Event;
use crate::shell::agent::{Line, diff};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::Sender;

pub type Waker = Arc<dyn Fn() + Send + Sync>;

/// Where a backend's events go, and the frame they wake.
#[derive(Clone)]
pub struct Out {
    pub tx: Sender<Event>,
    pub wake: Waker,
}

impl Out {
    pub fn send(&self, e: Event) {
        let _ = self.tx.send(e);
        (self.wake)();
    }
}

/// A picture sent with a message: the view (markup, or the view attached) or one pasted.
#[derive(Clone, PartialEq, Eq)]
pub struct Picture {
    /// Its type, for the model: image/png, image/jpeg, image/gif or image/webp.
    pub media: &'static str,
    pub bytes: Vec<u8>,
}

impl std::fmt::Debug for Picture {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Picture({}, {} bytes)", self.media, self.bytes.len())
    }
}

/// The most a pasted picture may be: the models' own limit is about 5 MB a picture.
pub const PICTURE_BYTES: usize = 5 << 20;
/// The most pictures one message takes.
pub const PICTURES: usize = 20;
/// The most they may add up to (as sent: a message's body holds a third more, as base64, under
/// forgecad web's 12 MB; room left for the view's picture).
pub const PICTURES_BYTES: usize = 7 << 20;

impl Picture {
    pub fn png(bytes: Vec<u8>) -> Picture {
        Picture {
            media: "image/png",
            bytes,
        }
    }

    /// A picture the models read, by its first bytes (not its name): None for anything else.
    pub fn sniff(bytes: Vec<u8>) -> Option<Picture> {
        let media = match bytes.as_slice() {
            [0x89, b'P', b'N', b'G', ..] => "image/png",
            [0xFF, 0xD8, 0xFF, ..] => "image/jpeg",
            [b'G', b'I', b'F', b'8', ..] => "image/gif",
            [b'R', b'I', b'F', b'F', _, _, _, _, b'W', b'E', b'B', b'P', ..] => "image/webp",
            _ => return None,
        };
        Some(Picture { media, bytes })
    }

    /// Its file name's extension.
    pub fn ext(&self) -> &'static str {
        self.media.strip_prefix("image/").unwrap_or("png")
    }
}

pub trait Backend: Send {
    /// A message from the person, and the pictures with it: a new turn.
    fn send(&mut self, prompt: String, pictures: Vec<Picture>);
    /// Stop the turn that's running; it ends with `Done { stopped: true }`.
    fn stop(&mut self);
    /// The document open in the app now, in the same folder.
    fn set_file(&mut self, _file: &Path) {}
    /// The person's answer to `Event::Permission { id, .. }`.
    fn answer(&mut self, _id: &str, _a: crate::shell::agent::Answer) {}
    /// What may run without asking, from now on.
    fn set_mode(&mut self, _m: crate::shell::agent::Mode) {}
    /// Back to the mode the person's own settings give (`bypassPermissions`, `auto`...), after
    /// choosing another here. Not in the page: a page may not turn a bypass back on.
    fn set_own_mode(&mut self, _flag: &str) {}
}

/// The project's source files, read recursively after each tool: changed or new since last
/// seen, with what it held before (None: it's new). A file whose size and modified time are as
/// last seen isn't read again, so a check costs a listing, not the project's bytes.
pub struct Watch {
    pub dir: PathBuf,
    seen: std::collections::HashMap<PathBuf, Seen>,
}

struct Seen {
    len: u64,
    modified: Option<std::time::SystemTime>,
    text: String,
}

/// Larger files are not watched. Project traversal also bounds the file count.
const WATCH_BYTES: u64 = 4 << 20;

/// A modified time this close to now is read anyway: a filesystem with coarse times (one or two
/// seconds) can give a quick second write of the same size the first write's time.
const FRESH: std::time::Duration = std::time::Duration::from_secs(3);

impl Watch {
    pub fn new(dir: &Path) -> Watch {
        let mut w = Watch {
            dir: dir.to_path_buf(),
            seen: Default::default(),
        };
        w.check();
        w
    }

    /// Changes to files that were there come first, then new files, each by name.
    pub fn check(&mut self) -> Vec<Event> {
        // the clock that runs in the page too (std's panics in wasm)
        let now = forge_math::clock::system_now();
        let mut files: Vec<(PathBuf, u64, Option<std::time::SystemTime>)> = project::files(&self.dir)
            .into_iter()
            .filter_map(|p| {
                let m = p
                    .metadata()
                    .ok()
                    .filter(|m| m.is_file() && m.len() <= WATCH_BYTES)?;
                Some((p, m.len(), m.modified().ok()))
            })
            .collect();
        files.sort_by_key(|(p, ..)| (!self.seen.contains_key(p), p.clone()));
        let mut out = Vec::new();
        for (p, len, modified) in files {
            if let Some(s) = self.seen.get(&p)
                && s.len == len
                && modified.is_some()
                && s.modified == modified
                && modified
                    .and_then(|m| now.duration_since(m).ok())
                    .is_some_and(|age| age > FRESH)
            {
                continue;
            }
            let Ok(text) = forge_dirs::fs::read_to_string(&p) else {
                continue;
            };
            let before = self.seen.insert(
                p.clone(),
                Seen {
                    len,
                    modified,
                    text: text.clone(),
                },
            );
            let before = before.map(|s| s.text);
            if before.as_deref() == Some(text.as_str()) {
                continue;
            }
            out.push(Event::FileChanged {
                path: p.display().to_string(),
                before,
                text,
            });
        }
        out
    }
}

/// What the agent is told it is, appended to its own system prompt.
pub fn system_prompt(file: &Path) -> String {
    let context = if file.is_dir() {
        "No saved CAD document is open. You can discuss the project, organize folders, and create the first document when requested. Do not require the user to open or save a part before talking.".to_string()
    } else {
        format!(
            "The open file is {}, a Forge (.fg) part, assembly or drawing.",
            file.display()
        )
    };
    let dir = project::root(file).display().to_string();
    let check = "Check your work with the app's fg tools (fg_run builds a file and lists its errors and warnings, \
                 fg_check checks without building, fg_edit applies a typed edit op as the errors' fixes give them, \
                 fg_handles lists the parameters, fg_query gives numbers (holes, sections, gaps, clashes, shared axes, sketch frames), fg_reference is the Forge language reference); \
                 each takes `file`, a .fg file's project-relative path. Prefer these tools for CAD validation; use your other tools for research, shell work and delegation as needed.";
    format!(
        "You are ForgeCAD's in-app agent, in the Agent tab beside the browser. \
         {context} \
         When a document is open, make the change asked by editing that file in place; the app reloads it as you write and shows your change as one undo step. \
         The project root is {dir}. All app file paths are relative to this root, including files in nested directories. A new .fg file is opened when you write it. Use project_enable_history only if the user asks to turn history on; never invent a name or email. \
         Use project_info, project_read, project_write and project_mkdir to inspect and organize parts/, assemblies/, drawings/ and docs/ when asked; project_import turns a FreeCAD .FCStd or a STEP model of the project into part files, as File > Import does. Existing project_write calls require the exact previous text in old. You may also use your file editing tools; don't make scratch copies (any you need go in a hidden .name.fg there). \
         The person may switch the open file between messages; a message then says which file is open now. \
         {check} \
         Ids like `cover.body.end` are Forge names in the open file: a feature, a face, an occurrence, a view. \
         Follow your normal user and project instructions and permission settings. \
         Use fg_history, fg_versions, fg_create_version, fg_compare, fg_restore, fg_releases, fg_release and fg_regenerate_release for history and releases. Agent changes are saved together at the end of a turn when history is enabled. Create named versions or restore only when requested. Release only after the user explicitly asks to issue a release: supply their reason, never invent an approver, and set confirmed=true. A release is not needed for ordinary edits. Use fg_run to validate changed designs first. \
         The view tools (forgecad MCP tools, or app_* functions) work the app; project_* and fg_* tools work the files and history. View tools: list the browser (tree), \
         show, hide or isolate rows, select, turn the view, visual style, section, thermoform analysis and numbers, drive a joint for a look, open a document, \
         and screenshot to see what the person sees. Use them for view requests: 'hide the outer panels', 'show me inside', \
         'open the door', 'move X', 'show it open' are view requests: drive_joint (return_to_design after), not a file edit, \
         unless the person asks to change the design or keep the position (keep_position). \
         You may correct a check (an expect) that is mis-specified, e.g. pin a state-dependent check to the state it was meant for, \
         but name each check you changed and why in your reply. Never loosen a tolerance, drop a check or change a requirement's value \
         to make a change pass: report the failure and ask. \
         Reply in one to three short sentences unless asked for more: what you changed, and any new error or warning the check found. \
         Don't recap warnings that were there before your change."
    )
}

/// The open document the agent works on: a part's or assembly's session, or a drawing.
pub trait Doc {
    fn text(&self) -> &str;
    /// Text from outside as one labelled undo step; `on_disk`: the file holds it already.
    fn external(&mut self, text: String, label: &str, key: u64, on_disk: bool);
    fn undo_tag(&self) -> Option<(&str, u64)>;
    fn undo_once(&mut self);
}

impl Doc for crate::fg::Session {
    fn text(&self) -> &str {
        &self.src
    }
    fn external(&mut self, text: String, label: &str, key: u64, on_disk: bool) {
        crate::fg::Session::external(self, text, label, key, on_disk);
    }
    fn undo_tag(&self) -> Option<(&str, u64)> {
        crate::fg::Session::undo_tag(self)
    }
    fn undo_once(&mut self) {
        self.undo();
    }
}

impl Doc for crate::shell::drawing::DrawingEnv {
    fn text(&self) -> &str {
        &self.src
    }
    fn external(&mut self, text: String, label: &str, key: u64, on_disk: bool) {
        crate::shell::drawing::DrawingEnv::external(self, text, label, key, on_disk);
    }
    fn undo_tag(&self) -> Option<(&str, u64)> {
        crate::shell::drawing::DrawingEnv::undo_tag(self)
    }
    fn undo_once(&mut self) {
        self.undo(false);
    }
}

/// A file's place in its turn and its diff.
pub type FileDiff = (usize, Vec<Line>);

/// One file a turn changed or made, kept to undo it and to show it.
#[derive(Clone, Debug, PartialEq)]
pub struct FileRec {
    pub path: String,
    /// None: the agent made it.
    pub before: Option<String>,
    pub after: String,
    pub key: u64,
    pub undone: bool,
    /// A made file's place while undone; the document open when the app switched to it.
    pub trash: Option<PathBuf>,
    pub opened_from: Option<String>,
    /// From a saved conversation: its Undo and Redo check the file is still as they'd leave it
    /// (the document's own undo steps aren't these any more).
    pub restored: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TurnRec {
    pub label: String,
    pub files: Vec<FileRec>,
}

/// The agent's writes, each file's in a turn as one undo step.
#[derive(Default)]
pub struct Turns {
    pub done: Vec<TurnRec>,
    /// The turn running: its label and the files it touched so far.
    pub open: Option<TurnRec>,
    next: u64,
}

impl Turns {
    pub fn start(&mut self, label: String) {
        self.open = Some(TurnRec { label, files: vec![] });
    }

    /// A file says this now. `doc`: it's the document open, which takes it as the turn's one
    /// step for it. True when this is the file's first change in the turn.
    pub fn changed(
        &mut self,
        doc: Option<&mut dyn Doc>,
        path: &str,
        before: Option<String>,
        text: String,
    ) -> bool {
        if self.open.is_none() {
            // written after the turn: a turn of its own
            self.start("Agent".into());
        }
        let t = self.open.as_mut().expect("a turn");
        let first = !t.files.iter().any(|f| f.path == path);
        if first {
            self.next += 1;
            t.files.push(FileRec {
                path: path.to_string(),
                before: before.or_else(|| doc.as_ref().map(|d| d.text().to_string())),
                after: text.clone(),
                key: self.next,
                undone: false,
                trash: None,
                opened_from: None,
                restored: false,
            });
        }
        let f = t.files.iter_mut().find(|f| f.path == path).expect("recorded");
        f.after = text.clone();
        if let Some(d) = doc {
            d.external(text, &t.label, f.key, true);
        }
        first
    }

    /// A saved conversation's turns, as its Diff cards name them: each file marked restored.
    pub fn restore(&mut self, mut done: Vec<TurnRec>) {
        for t in &mut done {
            for f in &mut t.files {
                self.next += 1;
                f.key = self.next;
                f.restored = true;
            }
        }
        self.done = done;
        self.open = None;
    }

    pub fn file_mut(&mut self, path: &str) -> Option<&mut FileRec> {
        self.open.as_mut()?.files.iter_mut().find(|f| f.path == path)
    }

    /// The turn's over: each file it really changed, as `done[index]` with its diff.
    pub fn finish(&mut self) -> Option<(usize, Vec<FileDiff>)> {
        let mut t = self.open.take()?;
        t.files.retain(|f| f.before.as_deref() != Some(f.after.as_str()));
        if t.files.is_empty() {
            return None;
        }
        let lines = t
            .files
            .iter()
            .enumerate()
            .map(|(k, f)| (k, diff(f.before.as_deref().unwrap_or(""), &f.after, 2)))
            .collect();
        self.done.push(t);
        Some((self.done.len() - 1, lines))
    }

    /// Takes a file's change back (`undo`) or puts it back in the document open: the
    /// document's own undo when it's the last step, else a step of its own.
    pub fn flip_doc(&mut self, d: &mut dyn Doc, turn: usize, file: usize, undo: bool) -> bool {
        self.next += 1;
        let next = self.next;
        let Some(t) = self.done.get_mut(turn) else {
            return false;
        };
        let label = t.label.clone();
        let Some(f) = t.files.get_mut(file) else {
            return false;
        };
        if f.undone == undo {
            return false;
        }
        let top = d.undo_tag().map(|x| x.1);
        if undo && top == Some(f.key) && d.text() == f.after {
            d.undo_once();
        } else {
            let (text, label) = if undo {
                (f.before.clone().unwrap_or_default(), format!("Undo {label}"))
            } else {
                (f.after.clone(), label)
            };
            d.external(text, &label, next, false);
        }
        f.undone = undo;
        true
    }
}

/// Where an undone new file goes: beside it, in `.forgecad-trash`, under a name not taken.
pub fn trash_path(file: &Path) -> PathBuf {
    let dir = file.parent().unwrap_or(Path::new(".")).join(".forgecad-trash");
    let name = file
        .file_name()
        .map_or_else(|| "file".into(), |n| n.to_string_lossy().to_string());
    let secs = forge_math::clock::system_now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    (0..)
        .map(|k| dir.join(format!("{name}.{secs}.{k}")))
        .find(|p| !p.exists())
        .expect("a free name")
}

/// The environment a child `claude` starts with: this process's, less what marks a session
/// inside another Claude Code (it would run unsaved, as a child).
/// The program to start for a CLI named `name` (`claude`, `codex`), as the shell would find it.
/// On Windows a bare name is looked up on PATH with each of PATHEXT's endings (`.exe`, then
/// `.cmd` and `.bat`: npm installs `codex.cmd`), which `Command` alone would not do for a script;
/// elsewhere, and for a path or a name not found, it is given as is.
pub fn program(name: &str) -> String {
    if !cfg!(windows) || name.contains(['/', '\\']) || std::path::Path::new(name).extension().is_some() {
        return name.to_string();
    }
    let exts = std::env::var("PATHEXT").unwrap_or_else(|_| ".EXE;.CMD;.BAT".into());
    let dirs = std::env::var_os("PATH").unwrap_or_default();
    // only absolute entries: a relative or empty one would search the current folder
    for dir in std::env::split_paths(&dirs).filter(|d| d.is_absolute()) {
        for ext in exts.split(';').filter(|e| !e.is_empty()) {
            let p = dir.join(format!("{name}{}", ext.to_ascii_lowercase()));
            if p.is_file() {
                return p.display().to_string();
            }
        }
    }
    name.to_string()
}

/// Start an agent's process. A program that a moment ago was written (an update being installed;
/// in the tests, a fake agent script) can still be open for writing in a process another thread
/// just forked, until that one runs its own program: exec then fails with "Text file busy"
/// (ETXTBSY). That passes in a moment, so it's tried again a few times before it's an error.
// (an agent's process is started only natively: a page never gets here, so the sleep is not the
// page's, as in codex.rs and claude.rs)
#[cfg_attr(target_arch = "wasm32", allow(clippy::disallowed_methods))]
pub fn spawn(c: &mut std::process::Command) -> std::io::Result<std::process::Child> {
    let mut tries = 0;
    loop {
        match c.spawn() {
            Err(e) if e.kind() == std::io::ErrorKind::ExecutableFileBusy && tries < 50 => {
                tries += 1;
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            r => return r,
        }
    }
}

pub fn clean_env(c: &mut std::process::Command) {
    // Drop only parent-session markers. Preserve user tool, provider and policy settings.
    for k in [
        "CLAUDECODE",
        "CLAUDE_CODE_ENTRYPOINT",
        "CLAUDE_CODE_SESSION_ID",
        "AI_AGENT",
    ] {
        c.env_remove(k);
    }
}
