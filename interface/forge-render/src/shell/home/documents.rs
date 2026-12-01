//! Home › Documents (research/hosted/HOME.md §3): places on the left (This computer: Recent, the
//! added folders, Add folder…; each server), the place's documents as a list or a grid of
//! thumbnails, search, and the actions. What a place holds is read off the UI thread and kept
//! until it is asked for again: a frame of Home reads no file.

use super::super::theme::{self, S1, S2, S3};
use super::super::{Action, Shell, sheet};
use super::{ago, now_s, size};
use crate::shell::docs::{DocKind, kind_icon};
use egui::{Align2, Color32, Rect, Sense, Stroke, StrokeKind, pos2, vec2};
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::mpsc::Receiver;

/// Where the listing is.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Place {
    /// The last documents opened on this computer.
    #[default]
    Recent,
    /// A folder added to Home (its root, as added).
    Folder(String),
    /// A server in remotes.toml, by name.
    Server(String),
}

/// One row of the listing.
#[derive(Clone)]
pub struct Entry {
    pub name: String,
    pub path: String,
    pub dir: bool,
    pub kind: DocKind,
    pub size: u64,
    /// Seconds since 1970.
    pub modified: Option<u64>,
    /// Where it is, for Recent and search everywhere ("This computer › parts", "acme › pump").
    pub place: String,
    /// A Recent entry that is gone: it reads "Not found" and does not open.
    pub missing: bool,
    /// Its thumbnail, when the one kept matches the file (its text's hash).
    pub thumb: Option<(u128, Arc<crate::thumb::Image>)>,
    /// What a server says of it: who changed it last, the restriction over it, its sharing, who
    /// has it open, the caller's role.
    pub badges: Badges,
}

/// A server entry's badges (§3.2); none for a file on this computer.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Badges {
    /// The server it is on (its path is then relative to the server's root).
    pub server: Option<String>,
    pub by: Option<String>,
    pub restricted_at: Option<String>,
    pub shared: bool,
    pub here: u32,
    pub role: Option<String>,
}

/// A listing, and why its server could not be reached (if it could not).
/// A page's server listing asked for and not yet handed in: what was shown stays meanwhile.
const PENDING: &str = "\u{0}pending";

/// A listing, why its server could not be reached (if not), and the caller's role on the folder
/// (a server's: what may be added there).
type Scanned = (Vec<Entry>, Option<String>, Option<String>);

/// What a scan was asked for: a listing is made again only when this changes (or is asked).
#[derive(Clone, Debug, Default, PartialEq)]
struct Want {
    place: Place,
    dir: Option<String>,
    /// Search everywhere: the words, and every place's documents.
    everywhere: Option<String>,
    recent: Vec<String>,
    folders: Vec<String>,
    /// Bumped to look again (Home shown, a save, a thumbnail made).
    nonce: u64,
}

/// The actions that stay off (§3.4) until the gaps worker's dialogs land (their PR C: Rename/Move,
/// Pack and Go, Where used): shown, never hidden, each with its reason.
pub const OFF: [(&str, &str, &str); 3] = [
    (
        "docs:rename",
        "Rename or move",
        "Not in this version yet: renaming and moving files is coming. Rename it in your file manager for now.",
    ),
    (
        "docs:pack",
        "Pack and Go",
        "Not in this version yet: Pack and Go is coming. Copy the document's folder for now.",
    ),
    (
        "docs:where_used",
        "Where used",
        "Not in this version yet: Where used is coming. Delete shows a document's users meanwhile.",
    ),
];

/// The reason an off action gives on hover.
pub fn why_off(name: &str) -> Option<&'static str> {
    OFF.iter().find(|o| o.0 == name).map(|o| o.2)
}

/// In a page, a server's files are not yet changed from here (the desktop uses the server's plan
/// and apply routes, §3.6).
pub const SERVER_OPS_WHY: &str =
    "Not in this version of the page yet: use the desktop app or the server's page.";

/// New's kinds: today's File menu.
const NEW: [(&str, &str, Action); 5] = [
    ("docs:new:part", "Part", Action::New),
    (
        "docs:new:sheet",
        "Sheet metal part\u{2026}",
        Action::Sheet(sheet::SheetCmd::NewPart),
    ),
    ("docs:new:pcb", "PCB", Action::NewPcb),
    ("docs:new:schematic", "Schematic", Action::NewElectronics(false)),
    ("docs:new:symbols", "Symbol library", Action::NewElectronics(true)),
];

#[derive(Default)]
pub struct Docs {
    pub place: Place,
    /// The folder shown, in a `Place::Folder` (its root or under it).
    pub dir: Option<String>,
    pub grid: bool,
    pub search: String,
    /// "Search everywhere" is on: every place's documents whose names match.
    pub everywhere: bool,
    /// The added folders, and the recent documents (newest first).
    pub folders: Vec<String>,
    pub recent: Vec<String>,
    /// The listing as last read, and which row is chosen (of those the search shows).
    pub entries: Vec<Entry>,
    pub selected: Option<usize>,
    pub scanning: bool,
    /// The Delete confirmation: what would go, and who uses it.
    pub confirm: Option<super::fileops::Confirm>,
    /// New folder's name being typed (its dialog is up while Some).
    pub new_folder: Option<(String, Option<String>)>,
    /// Another place or folder was asked for: Home's last word is about where it was (cleared).
    pub moved: bool,
    /// A server place that can't be listed: why, in words.
    pub offline: Option<String>,
    /// The servers last found unreachable (their where row reads Offline until one answers).
    pub unreachable: std::collections::BTreeSet<String>,
    /// The caller's role on the server folder shown ("editor", "viewer"; None: seen only for what
    /// is inside, or not a server's).
    pub dir_role: Option<String>,
    /// A server file operation under way, and its answer.
    pub server_job: Option<std::sync::mpsc::Receiver<super::fileops::ServerReply>>,
    /// Folder rows as drawn last frame (where a drop lands), and the listing's rect.
    pub folder_rows: Vec<(Rect, String)>,
    pub listing_rect: Option<Rect>,
    /// Home › Documents' Import (its tray, its jobs).
    pub import: super::import::Import,
    /// The breadcrumbs as last drawn ("acme", "pump", "purchased").
    pub crumbs: Vec<String>,
    /// Imported files seen finished: the listing looks again when more are.
    imported_seen: usize,
    /// New's menu is open; the narrow Places list is open.
    pub new_menu: bool,
    pub places_open: bool,
    /// Ctrl+F asked for the search field.
    focus_search: bool,
    /// Scroll the chosen row into sight (a key moved it).
    reveal: bool,
    /// How many tiles a grid row held last frame (the arrows' step).
    grid_cols: usize,
    /// The last click on a row, and when (a second soon after opens it).
    last_click: Option<(usize, f64)>,
    want: Want,
    asked: Option<Want>,
    job: Option<Receiver<(Want, Scanned)>>,
    nonce: u64,
    /// The thumbnails seen made: a new one looks again.
    made_seen: u64,
    /// The page's hand-ins seen (in a page).
    web_seen: u64,
    textures: HashMap<String, (u128, egui::TextureHandle)>,
}

impl Docs {
    /// Look again (off the UI thread) at the next frame.
    pub fn rescan(&mut self) {
        self.nonce += 1;
        // in a page, a server folder's listing is asked for again, not the one handed in before
        if let (Place::Server(name), Some(dir)) = (&self.place, &self.dir) {
            super::web::with(|w| w.listings.remove(&(name.clone(), dir.clone())));
        }
    }

    /// An import finished more files since last looked: the listing again.
    pub fn rescan_if_imported(&mut self) {
        let n = self.import.rows.iter().filter(|r| r.state().finished()).count();
        if n != self.imported_seen {
            self.imported_seen = n;
            self.rescan();
        }
    }

    /// The rows the search shows, as indices into `entries`.
    pub fn shown(&self) -> Vec<usize> {
        (0..self.entries.len())
            .filter(|&k| matches(&self.entries[k].name, &self.search))
            .collect()
    }

    /// A place chosen: its listing, from its top.
    pub fn go(&mut self, p: Place) {
        self.dir = match &p {
            Place::Folder(f) => Some(f.clone()),
            Place::Server(_) => Some(String::new()),
            Place::Recent => None,
        };
        self.place = p;
        self.selected = None;
        self.everywhere = false;
        self.places_open = false;
    }

    /// Up a folder (Backspace): never above the place's root.
    pub fn up(&mut self) {
        if let (Place::Server(_), Some(d)) = (&self.place, &self.dir)
            && !d.is_empty()
        {
            self.dir = Some(d.rsplit_once('/').map_or(String::new(), |x| x.0.to_string()));
            self.selected = None;
            return;
        }
        if let (Place::Folder(root), Some(d)) = (&self.place, &self.dir)
            && d != root
            && let Some(parent) = std::path::Path::new(d).parent()
        {
            self.dir = Some(parent.to_string_lossy().into_owned());
            self.selected = None;
        }
    }

    /// The scan asked for now; a new one starts if it changed (and none is running).
    fn poll(&mut self, ctx: &egui::Context) {
        let made = crate::home_thumb::made();
        if made != self.made_seen {
            self.made_seen = made;
            self.nonce += 1;
        }
        // the page handed something in (a listing): look again, keeping it
        let news = super::web::news();
        if news != self.web_seen {
            self.web_seen = news;
            self.nonce += 1;
        }
        self.want = Want {
            place: self.place.clone(),
            dir: self.dir.clone(),
            everywhere: (self.everywhere && !self.search.trim().is_empty()).then(|| self.search.clone()),
            recent: self.recent.clone(),
            folders: self.folders.clone(),
            nonce: self.nonce,
        };
        if let Some(rx) = &self.job {
            match rx.try_recv() {
                Ok((w, (_, Some(p), _))) if p == PENDING => {
                    // the page is fetching it: the listing as it was until it comes
                    self.job = None;
                    self.asked = Some(w);
                    return;
                }
                Ok((w, (entries, offline, role))) => {
                    if let Place::Server(n) = &w.place {
                        if offline.as_deref() == Some(unreachable_words(n).as_str()) {
                            self.unreachable.insert(n.clone());
                        } else {
                            self.unreachable.remove(n);
                        }
                    }
                    self.offline = offline;
                    self.dir_role = role;
                    self.job = None;
                    self.scanning = false;
                    if self
                        .asked
                        .as_ref()
                        .is_some_and(|a| a.place != w.place || a.dir != w.dir)
                    {
                        self.selected = None;
                    }
                    self.entries = entries;
                    self.asked = Some(w);
                    if self.selected.is_some_and(|s| s >= self.entries.len()) {
                        self.selected = None;
                    }
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => {
                    ctx.request_repaint_after(std::time::Duration::from_millis(30));
                    return;
                }
                Err(_) => {
                    self.job = None;
                    self.scanning = false;
                }
            }
        }
        if self.asked.as_ref() == Some(&self.want) {
            return;
        }
        let w = self.want.clone();
        self.moved |= self
            .asked
            .as_ref()
            .is_some_and(|a| a.place != w.place || a.dir != w.dir);
        self.scanning = true;
        self.asked = Some(w.clone());
        let (tx, rx) = std::sync::mpsc::channel();
        let waker = ctx.clone();
        #[cfg(not(target_arch = "wasm32"))]
        std::thread::Builder::new()
            .name("home-scan".into())
            .spawn(move || {
                let got = scan(&w);
                let _ = tx.send((w, got));
                waker.request_repaint();
            })
            .ok();
        // a page's files are in memory: read at once
        #[cfg(target_arch = "wasm32")]
        {
            let got = scan(&w);
            let _ = tx.send((w, got));
            waker.request_repaint();
        }
        self.asked = None;
        self.job = Some(rx);
        ctx.request_repaint_after(std::time::Duration::from_millis(30));
    }

    /// A thumbnail's texture, made once per file and hash.
    fn texture(&mut self, ctx: &egui::Context, e: &Entry) -> Option<egui::TextureId> {
        let (hash, img) = e.thumb.as_ref()?;
        if let Some((h, t)) = self.textures.get(&e.path)
            && h == hash
        {
            return Some(t.id());
        }
        let ci = egui::ColorImage::from_rgba_unmultiplied([img.side as usize, img.side as usize], &img.rgba);
        let t = ctx.load_texture(format!("home-thumb-{}", e.path), ci, egui::TextureOptions::LINEAR);
        let id = t.id();
        self.textures.insert(e.path.clone(), (*hash, t));
        Some(id)
    }
}

/// A name matches a search: every word of it, case-insensitively, anywhere in the name.
pub fn matches(name: &str, search: &str) -> bool {
    let n = name.to_lowercase();
    search.split_whitespace().all(|w| n.contains(&w.to_lowercase()))
}

/// A path as kept: absolute (relative to the working folder it was opened from).
pub fn absolute(path: &str) -> String {
    let p = std::path::Path::new(path);
    if p.is_absolute() {
        return path.to_string();
    }
    std::env::current_dir()
        .map(|d| d.join(p).to_string_lossy().into_owned())
        .unwrap_or_else(|_| path.to_string())
}

/// `dir` is `root` or under it.
pub fn inside(dir: &str, root: &str) -> bool {
    std::path::Path::new(dir).starts_with(root)
}

fn file_name(path: &str) -> String {
    std::path::Path::new(path)
        .file_name()
        .map_or_else(|| path.to_string(), |n| n.to_string_lossy().into_owned())
}

/// A file's place in words: its served project's ("acme › pump"), else its folder on this
/// computer ("This computer › parts").
pub fn place_of(path: &str) -> String {
    let p = std::path::Path::new(path);
    let folder = p
        .parent()
        .and_then(|d| d.file_name())
        .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
    #[cfg(not(target_arch = "wasm32"))]
    for d in p.ancestors().skip(1) {
        if let Some(remote) = forge_remote::project_remote(d) {
            let project = d
                .file_name()
                .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
            return format!("{remote} \u{203a} {project}");
        }
    }
    // a page's files are this browser's
    let here = if cfg!(target_arch = "wasm32") {
        "This browser"
    } else {
        "This computer"
    };
    if folder.is_empty() {
        here.into()
    } else {
        format!("{here} \u{203a} {folder}")
    }
}

/// A document's row: its kind from its first 4 KB (forge_lang's one rule), its size and time,
/// and its thumbnail if the one kept is for this text.
fn entry(path: &str, with_place: bool) -> Entry {
    let name = file_name(path);
    let place = if with_place { place_of(path) } else { String::new() };
    let Ok(m) = forge_dirs::fs::metadata(path) else {
        return Entry {
            name,
            path: path.to_string(),
            dir: false,
            kind: forge_lang::doc_kind::doc_kind_of(path, b""),
            size: 0,
            modified: None,
            place,
            missing: true,
            thumb: None,
            badges: Badges::default(),
        };
    };
    let modified = m
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        // a page's files carry no time (the epoch): none shown, not "1 Jan 1970"
        .filter(|s| *s > 0);
    if m.is_dir() {
        return Entry {
            name,
            path: path.to_string(),
            dir: true,
            kind: DocKind::Other,
            size: 0,
            modified,
            place,
            missing: false,
            thumb: None,
            badges: Badges::default(),
        };
    }
    let head = head(path);
    let kind = forge_lang::doc_kind::doc_kind_of(path, &head);
    let thumb = if crate::home_thumb::thumbable(kind) {
        crate::home_thumb::lookup(path).map(|(h, i)| (h, Arc::new(i)))
    } else {
        None
    };
    Entry {
        name,
        path: path.to_string(),
        dir: false,
        kind,
        size: m.len(),
        modified,
        place,
        missing: false,
        thumb,
        badges: Badges::default(),
    }
}

/// A file's first 4 KB: enough for a document's header.
fn head(path: &str) -> Vec<u8> {
    #[cfg(not(target_arch = "wasm32"))]
    {
        use std::io::Read;
        let mut b = Vec::with_capacity(4096);
        if let Ok(f) = std::fs::File::open(path) {
            let _ = f.take(4096).read_to_end(&mut b);
        }
        b
    }
    #[cfg(target_arch = "wasm32")]
    {
        let mut b = forge_dirs::fs::read(path).unwrap_or_default();
        b.truncate(4096);
        b
    }
}

/// A folder's own listing: its folders (not hidden ones), then the documents the app opens.
fn list_dir(dir: &str) -> Vec<Entry> {
    let Ok(rd) = forge_dirs::fs::read_dir(dir) else {
        return vec![];
    };
    let mut out: Vec<Entry> = vec![];
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') || name == "target" || name == "node_modules" {
            continue;
        }
        let path = e.path().to_string_lossy().into_owned();
        let is_dir = e.file_type().is_ok_and(|t| t.is_dir());
        if !is_dir && forge_lang::doc_kind::doc_kind_of(&name, b"drawing\n") == DocKind::Other {
            continue;
        }
        out.push(entry(&path, false));
    }
    out.sort_by(|a, b| {
        b.dir
            .cmp(&a.dir)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    out
}

/// Every document under `root` whose name matches, a bounded walk (so a home folder added by
/// mistake does not hold the search).
fn find_under(root: &str, words: &str, out: &mut Vec<Entry>) {
    let mut stack = vec![(root.to_string(), 0)];
    let mut seen = 0;
    while let Some((d, depth)) = stack.pop() {
        let Ok(rd) = forge_dirs::fs::read_dir(&d) else {
            continue;
        };
        for e in rd.flatten() {
            seen += 1;
            if seen > 20_000 {
                return;
            }
            let name = e.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') || name == "target" || name == "node_modules" {
                continue;
            }
            let path = e.path().to_string_lossy().into_owned();
            if e.file_type().is_ok_and(|t| t.is_dir()) {
                if depth < 8 {
                    stack.push((path, depth + 1));
                }
                continue;
            }
            if forge_lang::doc_kind::doc_kind_of(&name, b"drawing\n") != DocKind::Other
                && matches(&name, words)
            {
                out.push(entry(&path, true));
            }
        }
    }
}

/// The listing a `Want` asks for (off the UI thread).
fn scan(w: &Want) -> Scanned {
    if let Some(words) = &w.everywhere {
        let mut out: Vec<Entry> = w
            .recent
            .iter()
            .filter(|p| matches(&file_name(p), words))
            .map(|p| entry(p, true))
            .collect();
        for f in &w.folders {
            find_under(f, words, &mut out);
        }
        let mut seen = std::collections::HashSet::new();
        out.retain(|e| seen.insert(e.path.clone()));
        return (out, None, None);
    }
    match &w.place {
        Place::Recent => (w.recent.iter().map(|p| entry(p, true)).collect(), None, None),
        Place::Folder(root) => (list_dir(w.dir.as_deref().unwrap_or(root)), None, None),
        Place::Server(name) => match server_list(name, w.dir.as_deref().unwrap_or("")) {
            Ok((v, role)) => (v, None, role),
            Err(why) => (vec![], Some(why), None),
        },
    }
}

/// Why a server place shows nothing when its server could not be reached (the page's script says
/// the same words): the title says it is offline.
pub fn unreachable_words(name: &str) -> String {
    format!("{name} could not be reached. Its documents show again when it is back.")
}

/// A server folder's listing (`GET /api/files?dir=`): what the account sees, with its badges and
/// thumbnails. Err: why it can't be listed now, in words (it is offline, or signed out).
#[cfg(not(target_arch = "wasm32"))]
fn server_list(name: &str, dir: &str) -> Result<(Vec<Entry>, Option<String>), String> {
    let Some(r) = forge_remote::user_remotes().into_iter().find(|r| r.name == name) else {
        return Err(format!(
            "{name} is not among this computer's servers any more. Sign in to it again."
        ));
    };
    if !r.signed_in() {
        return Err(format!(
            "You are signed out of {name}. Sign in to see its documents."
        ));
    }
    crate::tls::install();
    let remote = r.remote();
    let q = forge_remote::query_value(dir);
    let (status, body) = forge_remote::http_send(&remote, "GET", &format!("/api/files?dir={q}"), None)
        .map_err(|_| unreachable_words(name))?;
    if status == 401 {
        return Err(format!(
            "Your sign-in to {name} has ended. Sign in again to see its documents."
        ));
    }
    if status != 200 {
        return Err(format!(
            "{name} did not list {}: it answered {status}.",
            if dir.is_empty() { "its projects" } else { dir }
        ));
    }
    let thumb = |path: &str| -> Option<crate::thumb::Image> {
        let (st, png) = forge_remote::http_bytes(
            &remote,
            "GET",
            &format!("/api/thumbs?path={}", forge_remote::query_value(path)),
            None,
        )
        .ok()?;
        (st == 200).then(|| crate::home_thumb::decode(&png)).flatten()
    };
    parse_listing(name, &body, &thumb)
}

/// A server folder's listing (`GET /api/files?dir=`'s answer) as rows with their badges, and the
/// caller's role on the folder; `thumb` fetches a stored thumbnail.
fn parse_listing(
    name: &str,
    body: &str,
    thumb: &dyn Fn(&str) -> Option<crate::thumb::Image>,
) -> Result<(Vec<Entry>, Option<String>), String> {
    use forge_agent::json::Json;
    let j = Json::parse(body)
        .map_err(|_| format!("{name}'s listing was not understood. Ask its owner which version it runs."))?;
    let dir_role = j.get("role").and_then(Json::str).map(str::to_string);
    let Some(Json::Arr(list)) = j.get("entries") else {
        return Ok((vec![], dir_role));
    };
    let text = |e: &Json, k: &str| e.get(k).and_then(Json::str).map(str::to_string);
    let mut out = vec![];
    for e in list.iter().take(5000) {
        let path = text(e, "path").unwrap_or_default();
        let dir = matches!(e.get("is_dir"), Some(Json::Bool(true)));
        let name_ = text(e, "name").unwrap_or_else(|| file_name(&path));
        let kind = if dir {
            DocKind::Other
        } else {
            forge_lang::doc_kind::doc_kind_of(&path, b"")
        };
        // a .fg's kind as the server read its header
        let kind = match text(e, "kind").as_deref() {
            Some("assembly") => DocKind::Assembly,
            Some("drawing") => DocKind::Drawing,
            Some("sheet_metal") => DocKind::SheetMetal,
            Some("schematic") => DocKind::Schematic,
            Some("symbol_library") => DocKind::SymbolLibrary,
            Some("footprint_library") => DocKind::FootprintLibrary,
            Some("pcb") => DocKind::Pcb,
            Some("urdf") => DocKind::Urdf,
            Some("structural") => DocKind::Structural,
            Some("machining") => DocKind::Machining,
            _ => kind,
        };
        let thumb = text(e, "thumb").and_then(|h| {
            Some((
                crate::home_thumb::text_hash(h.as_bytes()),
                Arc::new(thumb(&path)?),
            ))
        });
        out.push(Entry {
            name: name_,
            path,
            dir,
            kind,
            size: e.get("size").and_then(Json::num).unwrap_or(0.0) as u64,
            modified: e.get("modified").and_then(Json::num).map(|m| m as u64),
            place: String::new(),
            missing: false,
            thumb,
            badges: Badges {
                server: Some(name.to_string()),
                by: text(e, "by"),
                restricted_at: text(e, "restricted_at"),
                shared: matches!(e.get("shared"), Some(Json::Bool(true))),
                here: e.get("here").and_then(Json::num).unwrap_or(0.0) as u32,
                role: text(e, "role"),
            },
        });
    }
    Ok((out, dir_role))
}

#[cfg(target_arch = "wasm32")]
fn server_list(name: &str, dir: &str) -> Result<(Vec<Entry>, Option<String>), String> {
    // the page fetches it with the session cookie and hands it in; until then, nothing
    let got = super::web::with(|w| w.listings.get(&(name.to_string(), dir.to_string())).cloned());
    match got {
        Some(Ok(body)) => parse_listing(name, &body, &|_| None),
        Some(Err(why)) => Err(why),
        None => {
            super::web::ask_listing(name, dir);
            Err(PENDING.into())
        }
    }
}

/// What the listing's chrome asked, done after it's drawn.
enum Ask {
    Open(usize),
    /// A click on a row, and when.
    Select(usize, f64),
    Go(Place),
    Crumb(String),
    AddFolder,
    Act(Action),
    /// New folder, Copy or Delete.
    Op(&'static str),
    /// Import's picker.
    Import,
}

impl Shell {
    /// Documents: places, the toolbar, the listing.
    pub(super) fn documents_ui(&mut self, ui: &mut egui::Ui, r: Rect) {
        let ctx = ui.ctx().clone();
        self.home.docs.poll(&ctx);
        // somewhere else now: the last word was about where it was ("Deleted frame-copy.fg.")
        if std::mem::take(&mut self.home.docs.moved) {
            self.status.clear();
        }
        self.docs_server_poll(&ctx);
        // files the page's picker read: into the folder Import names now
        for files in super::web::with(|w| std::mem::take(&mut w.picked)) {
            let files = files.into_iter().map(std::path::PathBuf::from).collect();
            match self.import_dest() {
                super::import::Dest::Here(d, _) => self.home.docs.import.add_to(files, d, None),
                super::import::Dest::Server(s, d, _) => {
                    self.home.docs.import.add_to(files, d.into(), Some(s))
                }
                super::import::Dest::Off(why) => self.status = why,
            }
        }
        let t = self.theme;
        let narrow = self.home.narrow;
        let mut asks: Vec<Ask> = vec![];
        let list_r = if narrow {
            r
        } else {
            let col = Rect::from_min_size(r.min, vec2(220.0, r.height()));
            ui.painter().rect_filled(col, 0.0, t.bg);
            ui.painter()
                .vline(col.right(), col.y_range(), Stroke::new(1.0, t.line));
            self.places_column(ui, col.shrink2(vec2(S2, S2)), &mut asks);
            Rect::from_min_max(pos2(col.right() + 1.0, r.top()), r.max)
        };
        let inner = list_r.shrink2(vec2(S3, S2));
        let toolbar_h = self.docs_toolbar(ui, inner, &mut asks);
        let body = Rect::from_min_max(pos2(inner.left(), inner.top() + toolbar_h + S2), inner.max);
        let tray_h = self.import_tray_h(body.height());
        let listing = Rect::from_min_max(
            body.min,
            pos2(
                body.right(),
                body.bottom() - tray_h - if tray_h > 0.0 { S2 } else { 0.0 },
            ),
        );
        self.docs_keys(&ctx, &mut asks);
        self.docs_listing(ui, listing, &mut asks);
        self.home.docs.listing_rect = Some(listing);
        if tray_h > 0.0 {
            self.import_tray(
                ui,
                Rect::from_min_max(pos2(body.left(), body.bottom() - tray_h), body.max),
            );
        }
        self.docs_drop(ui);
        if narrow && self.home.docs.places_open {
            self.places_popup(&ctx, inner, &mut asks);
        }
        for a in asks {
            self.docs_ask(a);
        }
    }

    fn docs_ask(&mut self, a: Ask) {
        let d = &mut self.home.docs;
        match a {
            // a second click on the same row soon after the first opens it, as a double click
            Ask::Select(k, at) => {
                if d.selected == Some(k) && d.last_click.is_some_and(|(j, t0)| j == k && at - t0 < 0.5) {
                    d.last_click = None;
                    return self.docs_ask(Ask::Open(k));
                }
                d.selected = Some(k);
                d.last_click = Some((k, at));
            }
            Ask::Go(p) => d.go(p),
            Ask::Crumb(dir) => {
                d.dir = Some(dir);
                d.selected = None;
            }
            Ask::AddFolder => {
                if let Some(f) = crate::plat::pick_folder("Add a folder to Home") {
                    if !d.folders.contains(&f) {
                        d.folders.push(f.clone());
                    }
                    d.go(Place::Folder(f));
                }
            }
            Ask::Act(a) => {
                d.new_menu = false;
                self.out.push(a);
            }
            Ask::Op("new_folder") => self.docs_new_folder(),
            Ask::Op("copy") => self.docs_copy(),
            Ask::Op(_) => self.docs_delete(),
            Ask::Import => {
                let (dest, server, words) = match self.import_dest() {
                    super::import::Dest::Here(d, w) => (d, None, w),
                    super::import::Dest::Server(s, d, w) => (std::path::PathBuf::from(d), Some(s), w),
                    super::import::Dest::Off(_) => return,
                };
                #[cfg(target_arch = "wasm32")]
                {
                    let _ = (dest, server, words);
                    super::web::ask_pick();
                }
                #[cfg(not(target_arch = "wasm32"))]
                let files = crate::plat::pick_files(&format!("Import into {words}"));
                #[cfg(not(target_arch = "wasm32"))]
                if !files.is_empty() {
                    let files = files.into_iter().map(std::path::PathBuf::from).collect();
                    self.home.docs.import.add_to(files, dest, server);
                }
            }
            Ask::Open(k) => {
                let Some(e) = d.entries.get(k).cloned() else {
                    return;
                };
                if e.missing {
                    self.status = format!(
                        "{} was not found: it was moved or deleted. Open it from where it is now.",
                        e.name
                    );
                } else if e.dir {
                    d.dir = Some(e.path);
                    d.selected = None;
                } else if let Some(server) = &e.badges.server {
                    // a served document opens from its project's folder on this computer
                    // (in a page synced with the server, its project is the page's own)
                    let page = cfg!(target_arch = "wasm32");
                    let mut projects: Vec<String> = super::servers()
                        .into_iter()
                        .find(|s| s.name == *server)
                        .map(|s| s.projects)
                        .unwrap_or_default();
                    if page {
                        projects.push("/project".into());
                    }
                    match projects
                        .iter()
                        .map(|p| std::path::Path::new(p).join(&e.path))
                        .find(|p| forge_dirs::fs::is_file(p))
                    {
                        Some(local) => self.open_paths.push(local.to_string_lossy().into_owned()),
                        None if page => {
                            self.status = format!(
                                "{} is on {server} but not in this page's project. Open it from {server}'s page.",
                                e.name
                            )
                        }
                        None => {
                            self.status = format!(
                                "{} is on {server} but not in its project folder on this computer. Get the project there first, then open it.",
                                e.name
                            )
                        }
                    }
                } else if e.kind.is_forge() || e.kind == DocKind::Dwg {
                    // a document already open gets its tab; a second copy never opens
                    self.open_paths.push(e.path);
                } else {
                    self.status = format!(
                        "{} is a {}: ForgeCAD opens Forge documents (.fg) and DWG drawings. Import it from a part instead.",
                        e.name,
                        e.kind.word().to_lowercase()
                    );
                }
            }
        }
    }

    /// The places: This computer's Recent and folders, Add folder…, then each server.
    fn places_column(&mut self, ui: &mut egui::Ui, r: Rect, asks: &mut Vec<Ask>) {
        let t = self.theme;
        let p = ui.painter().clone();
        let mut y = r.top();
        p.text(
            pos2(r.left(), y),
            Align2::LEFT_TOP,
            if cfg!(target_arch = "wasm32") {
                "This browser"
            } else {
                "This computer"
            },
            theme::caption(),
            t.ink2,
        );
        y += 20.0;
        let d = &self.home.docs;
        let mut rows: Vec<(String, String, Place, String)> = vec![(
            "docs:place:recent".into(),
            "Recent".into(),
            Place::Recent,
            "The last 50 documents opened on this computer".into(),
        )];
        for f in &d.folders {
            rows.push((
                format!("docs:place:folder:{}", file_name(f)),
                file_name(f),
                Place::Folder(f.clone()),
                f.clone(),
            ));
        }
        let servers = self.home.servers.clone().unwrap_or_default();
        let current = d.place.clone();
        for (name, word, place, tip) in rows {
            let row = Rect::from_min_size(pos2(r.left(), y), vec2(r.width(), 28.0));
            let icon = if place == Place::Recent { "undo" } else { "folder" };
            if place_row(
                ui,
                &t,
                row,
                &name,
                icon,
                &word,
                current == place && !d.everywhere,
                &tip,
            ) {
                asks.push(Ask::Go(place));
            }
            self.places.push((name, row));
            y += 30.0;
        }
        let add = Rect::from_min_size(pos2(r.left(), y), vec2(r.width(), 28.0));
        if place_row(
            ui,
            &t,
            add,
            "docs:add_folder",
            "plus",
            "Add folder\u{2026}",
            false,
            "Add a folder of this computer's to Home's places",
        ) {
            asks.push(Ask::AddFolder);
        }
        self.places.push(("docs:add_folder".into(), add));
        y += 30.0 + S3;
        for sv in servers {
            p.text(
                pos2(r.left(), y),
                Align2::LEFT_TOP,
                &sv.name,
                theme::caption(),
                t.ink2,
            );
            y += 20.0;
            let row = Rect::from_min_size(pos2(r.left(), y), vec2(r.width(), 28.0));
            let name = format!("docs:place:server:{}", sv.name);
            let place = Place::Server(sv.name.clone());
            let offline = current == place && self.home.docs.offline.is_some();
            let state = if !sv.signed_in {
                "Sign in"
            } else if offline {
                "Offline"
            } else {
                "Synced"
            };
            let tip = match &self.home.docs.offline {
                Some(why) if offline => why.clone(),
                _ => format!("{}'s projects, as your account there sees them", sv.name),
            };
            if place_row(
                ui,
                &t,
                row,
                &name,
                "folder",
                &format!("Projects \u{b7} {state}"),
                current == place,
                &tip,
            ) {
                asks.push(Ask::Go(place));
            }
            self.places.push((name, row));
            y += 30.0 + S2;
        }
    }

    /// Narrow: the places as a list under the Places chip.
    fn places_popup(&mut self, ctx: &egui::Context, inner: Rect, asks: &mut Vec<Ask>) {
        let t = self.theme;
        let at = pos2(inner.left(), inner.top() + 36.0);
        let mut places = std::mem::take(&mut self.places);
        let mut close = false;
        let d = &self.home.docs;
        let mut rows: Vec<(String, String, Place)> =
            vec![("docs:place:recent".into(), "Recent".into(), Place::Recent)];
        for f in &d.folders {
            rows.push((
                format!("docs:place:folder:{}", file_name(f)),
                file_name(f),
                Place::Folder(f.clone()),
            ));
        }
        for sv in self.home.servers.iter().flatten() {
            rows.push((
                format!("docs:place:server:{}", sv.name),
                sv.name.clone(),
                Place::Server(sv.name.clone()),
            ));
        }
        let r = egui::Area::new(egui::Id::unique("home-places"))
            .fixed_pos(at)
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                theme::panel_frame(&t).show(ui, |ui| {
                    ui.set_min_width(220.0);
                    for (name, word, place) in &rows {
                        let b = ui.selectable_label(d.place == *place, word.as_str());
                        places.push((name.clone(), b.rect));
                        if b.clicked() {
                            asks.push(Ask::Go(place.clone()));
                            close = true;
                        }
                    }
                    let b = ui.button("Add folder\u{2026}");
                    places.push(("docs:add_folder".into(), b.rect));
                    if b.clicked() {
                        asks.push(Ask::AddFolder);
                        close = true;
                    }
                });
            });
        self.places = places;
        if close
            || (ctx.input(|i| i.pointer.any_pressed())
                && !r
                    .response
                    .rect
                    .contains(ctx.input(|i| i.pointer.interact_pos()).unwrap_or_default())
                && !self
                    .place("docs:places")
                    .is_some_and(|c| c.contains(ctx.input(|i| i.pointer.interact_pos()).unwrap_or_default())))
        {
            self.home.docs.places_open = false;
        }
    }

    /// The toolbar: breadcrumbs, search, the view toggle, then the actions. Returns its height.
    fn docs_toolbar(&mut self, ui: &mut egui::Ui, r: Rect, asks: &mut Vec<Ask>) -> f32 {
        let t = self.theme;
        let import_dest = self.import_dest();
        let op_whys: Vec<(&str, Option<String>)> = ["new_folder", "copy", "delete"]
            .into_iter()
            .map(|o| (o, self.docs_op_why(o)))
            .collect();
        let narrow = self.home.narrow;
        let h = theme::CONTROL_H;
        let mut child = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(r)
                .layout(egui::Layout::top_down(egui::Align::Min)),
        );
        let ui = &mut child;
        ui.spacing_mut().item_spacing = vec2(S2, S2);
        let mut places: Vec<(String, Rect)> = vec![];
        let mut crumb_words: Vec<String> = vec![];
        // the crumbs: place › folder › folder
        ui.horizontal(|ui| {
            ui.set_min_height(h);
            if narrow {
                let b = ui.add(egui::Button::new("Places").selected(self.home.docs.places_open));
                places.push(("docs:places".into(), b.rect));
                if b.clicked() {
                    self.home.docs.places_open = !self.home.docs.places_open;
                }
            }
            let d = &self.home.docs;
            let mut crumbs: Vec<(String, Option<String>)> = vec![];
            match &d.place {
                _ if d.everywhere && !d.search.trim().is_empty() => crumbs.push(("Everywhere".into(), None)),
                Place::Recent => crumbs.push(("Recent".into(), None)),
                Place::Server(s) => {
                    crumbs.push((s.clone(), Some(String::new())));
                    let mut at = String::new();
                    for c in d
                        .dir
                        .as_deref()
                        .unwrap_or("")
                        .split('/')
                        .filter(|c| !c.is_empty())
                    {
                        at = if at.is_empty() {
                            c.to_string()
                        } else {
                            format!("{at}/{c}")
                        };
                        crumbs.push((c.to_string(), Some(at.clone())));
                    }
                }
                Place::Folder(root) => {
                    crumbs.push((file_name(root), Some(root.clone())));
                    if let Some(dir) = &d.dir
                        && let Ok(rel) = std::path::Path::new(dir).strip_prefix(root)
                    {
                        let mut at = std::path::PathBuf::from(root);
                        for c in rel.components() {
                            at.push(c);
                            crumbs.push((
                                c.as_os_str().to_string_lossy().into_owned(),
                                Some(at.to_string_lossy().into_owned()),
                            ));
                        }
                    }
                }
            }
            let n = crumbs.len();
            crumb_words = crumbs.iter().map(|c| c.0.clone()).collect();
            for (k, (word, dir)) in crumbs.into_iter().enumerate() {
                if k > 0 {
                    ui.label(egui::RichText::new("\u{203a}").color(t.ink2));
                }
                let last = k + 1 == n;
                let b = ui.add(
                    egui::Button::new(egui::RichText::new(&word).font(if last {
                        theme::medium(13.0)
                    } else {
                        theme::body()
                    }))
                    .frame(false),
                );
                places.push((format!("docs:crumb:{k}"), b.rect));
                if b.clicked()
                    && !last
                    && let Some(dir) = dir
                {
                    asks.push(Ask::Crumb(dir));
                }
            }
            if self.home.docs.scanning {
                ui.add(egui::Spinner::new().size(14.0).color(t.ink2));
            }
        });
        // search, everywhere, list or grid (wrapping in a narrow window)
        ui.horizontal_wrapped(|ui| {
            let d = &mut self.home.docs;
            let w = if narrow {
                (r.width() - 16.0).clamp(120.0, 260.0)
            } else {
                260.0
            };
            let s = ui.add(
                egui::TextEdit::singleline(&mut d.search)
                    .hint_text("Search this place")
                    .desired_width(w),
            );
            places.push(("docs:search".into(), s.rect));
            if std::mem::take(&mut d.focus_search) {
                s.request_focus();
            }
            if s.changed() {
                d.selected = None;
            }
            let e = ui
                .add(egui::Button::new("Search everywhere").selected(d.everywhere))
                .on_hover_text(
                    "Look in every place's documents for names with these words, not only this place's",
                );
            places.push(("docs:everywhere".into(), e.rect));
            if e.clicked() {
                d.everywhere = !d.everywhere;
                d.selected = None;
            }
            let l = ui.add(egui::Button::new("List").selected(!d.grid));
            places.push(("docs:view:list".into(), l.rect));
            if l.clicked() {
                d.grid = false;
            }
            let g = ui.add(egui::Button::new("Grid").selected(d.grid));
            places.push(("docs:view:grid".into(), g.rect));
            if g.clicked() {
                d.grid = true;
            }
        });
        // the actions: New and Open on, the rest off with why (never hidden)
        ui.horizontal_wrapped(|ui| {
            let n =
                ui.add(egui::Button::new(egui::RichText::new("New").color(Color32::WHITE)).fill(t.accent));
            places.push(("docs:new".into(), n.rect));
            if n.clicked() {
                self.home.docs.new_menu = !self.home.docs.new_menu;
            }
            if self.home.docs.new_menu {
                let at = n.rect.left_bottom() + vec2(0.0, 4.0);
                let ctx = ui.ctx().clone();
                let mut chose = None;
                egui::Area::new(egui::Id::unique("home-new-menu"))
                    .fixed_pos(at)
                    .order(egui::Order::Foreground)
                    .show(&ctx, |ui| {
                        theme::panel_frame(&t).show(ui, |ui| {
                            ui.set_min_width(200.0);
                            for (name, word, a) in NEW {
                                let b = ui.add(egui::Button::new(word).frame(false));
                                places.push((name.into(), b.rect));
                                if b.clicked() {
                                    chose = Some(a);
                                }
                            }
                        });
                    });
                if let Some(a) = chose {
                    asks.push(Ask::Act(a));
                }
            }
            let o = ui.button("Open\u{2026}");
            places.push(("docs:open".into(), o.rect));
            if o.clicked() {
                asks.push(Ask::Act(Action::Open));
            }
            // Import into the folder shown, named; off (with why) where there is none
            match &import_dest {
                super::import::Dest::Here(_, words) | super::import::Dest::Server(_, _, words) => {
                    let b = ui
                        .button("Import\u{2026}")
                        .on_hover_text(format!("Import into {words}. It reads {}.", super::import::READS));
                    places.push(("docs:import".into(), b.rect));
                    if b.clicked() {
                        asks.push(Ask::Import);
                    }
                }
                super::import::Dest::Off(why) => {
                    let b = ui
                        .add_enabled(false, egui::Button::new("Import\u{2026}"))
                        .on_disabled_hover_text(why.as_str());
                    places.push(("docs:import".into(), b.rect));
                }
            }
            for (name, op, word) in [
                ("docs:new_folder", "new_folder", "New folder"),
                ("docs:copy", "copy", "Copy"),
                ("docs:delete", "delete", "Delete"),
            ] {
                let why = op_whys.iter().find(|w| w.0 == op).and_then(|w| w.1.clone());
                let b = ui.add_enabled(why.is_none(), egui::Button::new(word));
                let b = match &why {
                    Some(w) => b.on_disabled_hover_text(w.as_str()),
                    None => b,
                };
                places.push((name.into(), b.rect));
                if b.clicked() {
                    asks.push(Ask::Op(op));
                }
            }
            for (name, word, why) in OFF {
                let b = ui
                    .add_enabled(false, egui::Button::new(word))
                    .on_disabled_hover_text(why);
                places.push((name.into(), b.rect));
            }
        });
        let used = ui.min_rect().height();
        self.places.extend(places);
        self.home.docs.crumbs = crumb_words;
        used
    }

    /// Arrows, Enter, Backspace, Delete and Ctrl+F (a field being typed in keeps its keys).
    fn docs_keys(&mut self, ctx: &egui::Context, asks: &mut Vec<Ask>) {
        use egui::{Key, Modifiers};
        if ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::F)) {
            self.home.docs.focus_search = true;
        }
        if ctx.egui_wants_keyboard_input() || self.home.docs.confirm.is_some() || self.signin.is_some() {
            return;
        }
        let d = &mut self.home.docs;
        let shown = d.shown();
        let cols = if d.grid { d.grid_cols.max(1) } else { 1 };
        let at = d.selected.and_then(|s| shown.iter().position(|&k| k == s));
        let step = |delta: isize| -> Option<usize> {
            if shown.is_empty() {
                return None;
            }
            let k = match at {
                None => 0,
                Some(a) => (a as isize + delta).clamp(0, shown.len() as isize - 1) as usize,
            };
            Some(shown[k])
        };
        let (down, up, left, right, enter, back, del) = ctx.input_mut(|i| {
            (
                i.consume_key(Modifiers::NONE, Key::ArrowDown),
                i.consume_key(Modifiers::NONE, Key::ArrowUp),
                i.consume_key(Modifiers::NONE, Key::ArrowLeft),
                i.consume_key(Modifiers::NONE, Key::ArrowRight),
                i.consume_key(Modifiers::NONE, Key::Enter),
                i.consume_key(Modifiers::NONE, Key::Backspace),
                i.consume_key(Modifiers::NONE, Key::Delete),
            )
        });
        let mut moved = None;
        if down {
            moved = step(cols as isize);
        }
        if up {
            moved = step(-(cols as isize));
        }
        if d.grid && left {
            moved = step(-1);
        }
        if d.grid && right {
            moved = step(1);
        }
        if let Some(k) = moved {
            d.selected = Some(k);
            d.reveal = true;
        }
        if enter && let Some(k) = d.selected {
            asks.push(Ask::Open(k));
        }
        if back {
            d.up();
        }
        if del && d.selected.is_some() {
            self.docs_delete();
        }
    }

    /// The listing: rows or tiles, or the empty state.
    fn docs_listing(&mut self, ui: &mut egui::Ui, r: Rect, asks: &mut Vec<Ask>) {
        let t = self.theme;
        let mut child = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(r)
                .layout(egui::Layout::top_down(egui::Align::Min)),
        );
        let ui = &mut child;
        // 8 pt between buttons (the empty state's too)
        ui.spacing_mut().item_spacing.x = S2;
        if let Some(file) = self.waiting.clone() {
            ui.horizontal(|ui| {
                ui.add(egui::Spinner::new().size(16.0).color(t.ink2));
                ui.label(egui::RichText::new(super::super::empty::waiting_words(&file)).color(t.ink2));
            });
            ui.ctx().request_repaint();
        }
        if let Some(why) = self.home.docs.offline.clone()
            && !self.home.docs.everywhere
        {
            let name = match &self.home.docs.place {
                Place::Server(n) => n.clone(),
                _ => String::new(),
            };
            let mut places = vec![];
            // one title, one reason
            let title = if self.home.docs.unreachable.contains(&name) {
                format!("{name} is offline")
            } else {
                format!("{name} can't be listed now")
            };
            let hit = crate::shell::ux::empty_state(ui, &t, &title, &why, &["Try again"], &mut places);
            self.places.extend(places);
            if hit.is_some() {
                self.home.docs.rescan();
            }
            return;
        }
        let shown = self.home.docs.shown();
        if shown.is_empty() {
            if self.home.docs.scanning {
                return;
            }
            let searching = !self.home.docs.search.trim().is_empty();
            let (what, hint) = if searching {
                (
                    "No documents match".to_string(),
                    if self.home.docs.everywhere {
                        "No document anywhere has those words in its name. Try fewer words.".to_string()
                    } else {
                        "None here has those words in its name. Try Search everywhere, or fewer words."
                            .to_string()
                    },
                )
            } else {
                (
                    "No documents here yet".to_string(),
                    "Make a new one, or open a Forge file (.fg) or a DWG drawing.".to_string(),
                )
            };
            let mut places = vec![];
            let hit = crate::shell::ux::empty_state(
                ui,
                &t,
                &what,
                &hint,
                &["New part", "Open\u{2026}"],
                &mut places,
            );
            self.places.extend(places);
            match hit {
                Some(0) => asks.push(Ask::Act(Action::New)),
                Some(_) => asks.push(Ask::Act(Action::Open)),
                None => {}
            }
            return;
        }
        let entries: Vec<Entry> = shown.iter().map(|&k| self.home.docs.entries[k].clone()).collect();
        let with_place = matches!(self.home.docs.place, Place::Recent) || self.home.docs.everywhere;
        let now = now_s();
        let narrow = self.home.narrow;
        let grid = self.home.docs.grid;
        let selected = self.home.docs.selected;
        let reveal = std::mem::take(&mut self.home.docs.reveal);
        let ctx = ui.ctx().clone();
        let textures: Vec<Option<egui::TextureId>> = if grid {
            entries.iter().map(|e| self.home.docs.texture(&ctx, e)).collect()
        } else {
            vec![None; entries.len()]
        };
        let mut places: Vec<(String, Rect)> = vec![];
        let mut folder_rows: Vec<(Rect, String)> = vec![];
        let clip = ui.max_rect();
        if !grid {
            // the columns' heads
            let head = ui.allocate_exact_size(vec2(r.width(), 20.0), Sense::hover()).0;
            let p = ui.painter();
            p.text(
                pos2(head.left() + 34.0, head.center().y),
                Align2::LEFT_CENTER,
                "Name",
                theme::caption(),
                t.ink2,
            );
            if !narrow {
                p.text(
                    pos2(head.right() - 250.0, head.center().y),
                    Align2::LEFT_CENTER,
                    "Modified",
                    theme::caption(),
                    t.ink2,
                );
                p.text(
                    pos2(head.right() - 12.0, head.center().y),
                    Align2::RIGHT_CENTER,
                    "Size",
                    theme::caption(),
                    t.ink2,
                );
            } else {
                p.text(
                    pos2(head.right() - 12.0, head.center().y),
                    Align2::RIGHT_CENTER,
                    "Modified",
                    theme::caption(),
                    t.ink2,
                );
            }
            p.hline(head.x_range(), head.bottom(), Stroke::new(1.0, t.line));
        }
        let cols = ((r.width() + S3) / (TILE_W + S3)).floor().max(1.0) as usize;
        self.home.docs.grid_cols = cols;
        egui::ScrollArea::vertical()
            .id_salt("home-docs")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                if grid {
                    for (row, chunk) in entries.chunks(cols).enumerate() {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = S3;
                            for (c, e) in chunk.iter().enumerate() {
                                let k = shown[row * cols + c];
                                let tex = textures[row * cols + c];
                                let resp = tile(ui, &t, e, tex, selected == Some(k));
                                if resp.rect.intersects(clip) {
                                    places.push((format!("docs:tile:{}", e.name), resp.rect.intersect(clip)));
                                    if e.dir && e.badges.server.is_none() {
                                        folder_rows.push((resp.rect.intersect(clip), e.path.clone()));
                                    }
                                }
                                if reveal && selected == Some(k) {
                                    resp.scroll_to_me(None);
                                }
                                row_asks(&resp, k, asks);
                            }
                        });
                        ui.add_space(S3 - ui.spacing().item_spacing.y);
                    }
                } else {
                    for (i, e) in entries.iter().enumerate() {
                        let k = shown[i];
                        let resp = row(ui, &t, e, selected == Some(k), with_place, narrow, now);
                        if resp.rect.intersects(clip) {
                            places.push((format!("docs:row:{}", e.name), resp.rect.intersect(clip)));
                            if e.dir && e.badges.server.is_none() {
                                folder_rows.push((resp.rect.intersect(clip), e.path.clone()));
                            }
                        }
                        if reveal && selected == Some(k) {
                            resp.scroll_to_me(None);
                        }
                        row_asks(&resp, k, asks);
                    }
                }
            });
        self.places.extend(places);
        // the lock badges, for their hover (a test finds them by name)
        for e in &entries {
            if let Some(r) = ui
                .ctx()
                .data(|d| d.get_temp::<Rect>(egui::Id::unique(("home-lock", e.name.clone()))))
            {
                self.places.push((format!("docs:lock:{}", e.name), r));
            }
        }
        self.home.docs.folder_rows = folder_rows;
    }
}

const TILE_W: f32 = 150.0;

fn row_asks(resp: &egui::Response, k: usize, asks: &mut Vec<Ask>) {
    if resp.double_clicked() {
        asks.push(Ask::Open(k));
    } else if resp.clicked() {
        asks.push(Ask::Select(k, resp.ctx.input(|i| i.time)));
    }
}

/// A place in the column: its icon and word, chosen or not.
#[allow(clippy::too_many_arguments)]
fn place_row(
    ui: &mut egui::Ui,
    t: &theme::Theme,
    r: Rect,
    id: &str,
    icon: &str,
    word: &str,
    on: bool,
    tip: &str,
) -> bool {
    let resp = ui.interact(r, ui.scope_id().with(id), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, word));
    let p = ui.painter();
    let fill = if on {
        t.on
    } else if resp.hovered() {
        t.hover
    } else {
        Color32::TRANSPARENT
    };
    p.rect_filled(r, theme::R1, fill);
    let ink = if on { t.on_ink } else { t.ink };
    super::super::icons::draw(p, pos2(r.left() + S1, r.center().y - 7.0), 14.0, icon, 1.25, ink);
    let g = ui.fonts_mut(|f| {
        let mut job = egui::text::LayoutJob::simple_singleline(word.to_string(), theme::body(), ink);
        job.wrap = egui::text::TextWrapping::truncate_at_width(r.width() - 28.0);
        f.layout_job(job)
    });
    p.galley(pos2(r.left() + 24.0, r.center().y - g.size().y * 0.5), g, ink);
    resp.on_hover_text(tip).clicked()
}

/// A list row: the type icon, the name (and its place in Recent), modified and size.
fn row(
    ui: &mut egui::Ui,
    t: &theme::Theme,
    e: &Entry,
    on: bool,
    with_place: bool,
    narrow: bool,
    now: u64,
) -> egui::Response {
    let h = if with_place { 40.0 } else { 30.0 };
    let w = ui.available_width();
    let (r, resp) = ui.allocate_exact_size(vec2(w, h), Sense::click());
    let p = ui.painter().clone();
    let fill = if on {
        t.selection.gamma_multiply(0.35)
    } else if resp.hovered() {
        t.hover
    } else {
        Color32::TRANSPARENT
    };
    p.rect_filled(r, theme::R1, fill);
    if on {
        p.rect_stroke(r, theme::R1, Stroke::new(1.0, t.focus), StrokeKind::Inside);
    }
    let ink = if e.missing { t.ink2 } else { t.ink };
    let icon = if e.dir { "folder" } else { kind_icon(e.kind) };
    super::super::icons::draw(&p, pos2(r.left() + S2, r.center().y - 9.0), 18.0, icon, 1.4, ink);
    let right = if narrow {
        r.right() - 130.0
    } else {
        r.right() - 260.0
    };
    let name_w = (right - r.left() - 34.0 - S2).max(40.0);
    let cut = |text: &str, font: egui::FontId, c: Color32| {
        ui.fonts_mut(|f| {
            let mut job = egui::text::LayoutJob::simple_singleline(text.to_string(), font, c);
            job.wrap = egui::text::TextWrapping::truncate_at_width(name_w);
            f.layout_job(job)
        })
    };
    if with_place {
        let g = cut(&e.name, theme::body(), ink);
        p.galley(pos2(r.left() + 34.0, r.top() + 4.0), g, ink);
        let g = cut(&e.place, theme::small(), t.ink2);
        p.galley(pos2(r.left() + 34.0, r.top() + 22.0), g, t.ink2);
    } else {
        let g = cut(&e.name, theme::body(), ink);
        let end = r.left() + 34.0 + g.size().x;
        p.galley(pos2(r.left() + 34.0, r.center().y - g.size().y * 0.5), g, ink);
        badges(ui, t, &e.badges, pos2(end + S2, r.center().y), &e.name);
    }
    let when = if e.missing {
        "Not found".to_string()
    } else {
        let at = e.modified.map_or_else(String::new, |m| ago(now, m));
        match &e.badges.by {
            Some(by) => format!("{at} \u{b7} {by}"),
            None => at,
        }
    };
    if narrow {
        p.text(
            pos2(r.right() - 12.0, r.center().y),
            Align2::RIGHT_CENTER,
            &when,
            theme::small(),
            if e.missing { t.warn } else { t.ink2 },
        );
    } else {
        p.text(
            pos2(r.right() - 250.0, r.center().y),
            Align2::LEFT_CENTER,
            &when,
            theme::small(),
            if e.missing { t.warn } else { t.ink2 },
        );
        if !e.dir && !e.missing {
            p.text(
                pos2(r.right() - 12.0, r.center().y),
                Align2::RIGHT_CENTER,
                size(e.size),
                theme::small(),
                t.ink2,
            );
        }
    }
    let word = if e.dir { "Folder" } else { e.kind.word() };
    let tip = if e.missing {
        format!("Not found: {} was moved or deleted", e.path)
    } else {
        format!("{word} \u{b7} {}", e.path)
    };
    resp.on_hover_text(tip)
}

/// The lock's hover: where the restriction is set, from the server down. "Restricted at
/// acme/pump/purchased/: you see shapes only".
pub fn lock_tip(b: &Badges, at: &str) -> String {
    let srv = b.server.as_deref().map_or(String::new(), |s| format!("{s}/"));
    format!(
        "Restricted at {srv}{}/: you see shapes only",
        at.trim_end_matches('/')
    )
}

/// A server entry's badges after its name, left to right from `at` (its middle): a lock on a
/// restricted one (its hover says where), Shared, and who has it open ("2 here"). Each is a word or
/// carries one; the lock's place key is `docs:lock:NAME`.
fn badges(ui: &mut egui::Ui, t: &theme::Theme, b: &Badges, at: egui::Pos2, name: &str) {
    let mut x = at.x;
    let p = ui.painter().clone();
    if let Some(r) = &b.restricted_at {
        let rr = Rect::from_center_size(pos2(x + 8.0, at.y), vec2(16.0, 16.0));
        super::super::icons::draw(&p, rr.min, 16.0, "lock", 1.4, t.warn);
        let resp = ui.interact(rr, ui.scope_id().with(("lock", name)), Sense::hover());
        resp.on_hover_text(lock_tip(b, r));
        ui.ctx()
            .data_mut(|d| d.insert_temp(egui::Id::unique(("home-lock", name.to_string())), rr));
        x += 16.0 + S1;
    }
    let mut chip = |word: String, ink: Color32| {
        let g = ui.fonts_mut(|f| f.layout_no_wrap(word, theme::caption(), ink));
        let r = Rect::from_min_size(pos2(x, at.y - 9.0), vec2(g.size().x + 2.0 * S1 + 2.0, 18.0));
        p.rect_stroke(
            r,
            9.0,
            Stroke::new(1.0, ink.gamma_multiply(0.6)),
            StrokeKind::Inside,
        );
        p.galley(pos2(r.left() + S1 + 1.0, r.center().y - g.size().y * 0.5), g, ink);
        x = r.right() + S1;
    };
    if b.shared {
        chip("Shared".into(), t.ink2);
    }
    if b.here > 0 {
        chip(format!("{} here", b.here), t.success);
    }
}

/// A grid tile: the thumbnail, or the type's icon on a tile of the same size (never blank), and
/// the name.
fn tile(
    ui: &mut egui::Ui,
    t: &theme::Theme,
    e: &Entry,
    tex: Option<egui::TextureId>,
    on: bool,
) -> egui::Response {
    let (r, resp) = ui.allocate_exact_size(vec2(TILE_W, TILE_W + 24.0), Sense::click());
    let p = ui.painter();
    let pic = Rect::from_min_size(r.min, vec2(TILE_W, TILE_W));
    p.rect_filled(pic, theme::R2, t.raised);
    match tex {
        Some(tex) => {
            let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
            p.image(tex, pic.shrink(4.0), uv, Color32::WHITE);
        }
        None => {
            let icon = if e.dir { "folder" } else { kind_icon(e.kind) };
            let ink = if e.missing {
                t.ink2.gamma_multiply(0.6)
            } else {
                t.ink2
            };
            super::super::icons::draw(p, pic.center() - vec2(28.0, 28.0), 56.0, icon, 2.0, ink);
        }
    }
    let stroke = if on {
        Stroke::new(2.0, t.focus)
    } else if resp.hovered() {
        Stroke::new(1.0, t.ink2)
    } else {
        Stroke::new(1.0, t.line)
    };
    p.rect_stroke(pic, theme::R2, stroke, StrokeKind::Inside);
    if e.badges.restricted_at.is_some() || e.badges.here > 0 || e.badges.shared {
        badges(ui, t, &e.badges, pos2(pic.left() + S1, pic.top() + 14.0), &e.name);
    }
    let p = ui.painter();
    if e.missing {
        p.text(
            pic.center_bottom() - vec2(0.0, 8.0),
            Align2::CENTER_BOTTOM,
            "Not found",
            theme::small(),
            t.warn,
        );
    }
    let g = ui.fonts_mut(|f| {
        let mut job = egui::text::LayoutJob::simple_singleline(e.name.clone(), theme::small(), t.ink);
        job.wrap = egui::text::TextWrapping::truncate_at_width(TILE_W);
        f.layout_job(job)
    });
    p.galley(
        pos2(r.center().x - g.size().x * 0.5, pic.bottom() + 4.0),
        g,
        t.ink,
    );
    let word = if e.dir { "Folder" } else { e.kind.word() };
    resp.on_hover_text(format!("{word} \u{b7} {}", e.path))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_matches_every_word_any_case() {
        assert!(matches("Pump Housing.fg", "pump"));
        assert!(matches("Pump Housing.fg", "HOUSING pump"));
        assert!(!matches("Pump Housing.fg", "pump lid"));
        assert!(matches("anything.fg", "  "));
    }

    #[test]
    fn every_off_action_says_why_in_a_sentence() {
        for (name, _, why) in OFF {
            assert!(why.starts_with("Not in this version yet: "), "{name}");
            assert!(why.ends_with('.'), "{name}");
            assert_eq!(why_off(name), Some(why));
        }
    }
}
