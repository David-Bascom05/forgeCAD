//! Home › Settings (research/hosted/HOME.md §6): one page with a segmented control at the top,
//! **App · Project · Server**, and a search box that finds a setting in any scope and goes to it.
//!
//! - **App** is what the Settings window was (`shell/settings.rs`'s sections, unchanged in
//!   content and storage, `settings.toml`), and a Files section: capture's sizes and folder, the
//!   CAM export folder, the machine models' source, and Home's own (recent count, added folders,
//!   list or grid). Its scope: this computer, for you.
//! - **Project** is the open document's project: `.forgecad/project.toml` (default units, release
//!   policy; a served project's through the server, which checks editor or admin), what it is
//!   served by, and its libraries' files with Open. Off, saying so, with no document open.
//! - **Server** (a site owner or admin): the server's version, storage, backups, how this request
//!   came (TLS and proxy), the certificate this computer saw, and the release key with Rotate.
//!
//! Each group's header carries its scope note. A typed value that is not one stays in its field
//! with the reason under it, and nothing is kept; what is kept is said, with where it applies.

use super::super::settings::{SCOPE_NOTE, SCOPE_PLACES, SECTIONS, Settings};
use super::super::theme::{self, S1, S2, S3};
use super::super::{Shell, capture::Size};
use super::api::{self, Call, Got, Job, Target};
use super::{ago, now_s, size, when};
use egui::{Color32, Rect, RichText, Stroke, pos2, vec2};
use forge_agent::json::Json;
use forge_lang::project_settings::{FILE, ProjectSettings, Release};

/// The page's scopes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Scope {
    #[default]
    App,
    Project,
    Server,
}

impl Scope {
    pub const ALL: [Scope; 3] = [Scope::App, Scope::Project, Scope::Server];

    pub fn key(self) -> &'static str {
        match self {
            Scope::App => "app",
            Scope::Project => "project",
            Scope::Server => "server",
        }
    }

    pub fn word(self) -> &'static str {
        match self {
            Scope::App => "App",
            Scope::Project => "Project",
            Scope::Server => "Server",
        }
    }
}

/// The App scope's note.
pub const APP_NOTE: &str = "This computer, for you";
/// The App scope's tab after the old window's sections.
pub const FILES_TAB: &str = "Files";

/// Where a search result goes: a scope, an App tab, and the key list's filter.
#[derive(Clone, Debug, PartialEq)]
pub struct Hit {
    pub words: String,
    pub scope: Scope,
    pub tab: Option<usize>,
    pub keys: Option<String>,
}

/// Every setting's words, by where it is.
const INDEX: &[(&str, Scope, Option<usize>)] = &[
    ("Theme: dark or light", Scope::App, Some(0)),
    ("Part colours", Scope::App, Some(0)),
    ("Colour scheme", Scope::App, Some(0)),
    ("Background: colour, gradient, image", Scope::App, Some(0)),
    ("Lighting style", Scope::App, Some(0)),
    ("Environment (Realistic)", Scope::App, Some(0)),
    ("Ground and shadows", Scope::App, Some(0)),
    ("Visual style", Scope::App, Some(1)),
    ("Projection: parallel or perspective", Scope::App, Some(1)),
    ("Shown when a file opens", Scope::App, Some(1)),
    ("Tooltips: delay", Scope::App, Some(1)),
    ("Units: length", Scope::App, Some(2)),
    ("Units: angle", Scope::App, Some(2)),
    ("Precision: decimals", Scope::App, Some(2)),
    ("Keyboard shortcuts", Scope::App, Some(3)),
    ("Mouse preset", Scope::App, Some(4)),
    ("Mouse buttons", Scope::App, Some(4)),
    ("Wheel: invert zoom", Scope::App, Some(4)),
    ("Agent: backend and model", Scope::App, Some(5)),
    ("Agent: API key", Scope::App, Some(5)),
    ("Dictation key", Scope::App, Some(5)),
    ("Capture: photo and video size", Scope::App, Some(6)),
    ("Capture folder", Scope::App, Some(6)),
    ("CAM export folder", Scope::App, Some(6)),
    ("Machine models' source", Scope::App, Some(6)),
    ("Home: recent documents kept", Scope::App, Some(6)),
    ("Home: added folders", Scope::App, Some(6)),
    ("Home: list or grid", Scope::App, Some(6)),
    ("Default length unit of a new document", Scope::Project, None),
    ("Default angle unit of a new document", Scope::Project, None),
    ("Release policy: who may release", Scope::Project, None),
    (
        "Server the project is served by (remote.toml)",
        Scope::Project,
        None,
    ),
    ("Materials library", Scope::Project, None),
    ("Vendors", Scope::Project, None),
    ("CAM libraries", Scope::Project, None),
    ("Wires", Scope::Project, None),
    ("Server version", Scope::Server, None),
    ("Storage and free disk", Scope::Server, None),
    ("Backups and restore drill", Scope::Server, None),
    ("TLS and proxy", Scope::Server, None),
    ("Release signing key: rotate", Scope::Server, None),
];

/// The settings `q` finds, in the scopes shown (`server`: the person is a site admin somewhere),
/// and the keyboard's commands by name.
pub fn search(q: &str, server: bool, commands: &[crate::bindings::KeyCommand]) -> Vec<Hit> {
    let words: Vec<String> = q.split_whitespace().map(str::to_lowercase).collect();
    if words.is_empty() {
        return vec![];
    }
    let fits = |s: &str| {
        let s = s.to_lowercase();
        words.iter().all(|w| s.contains(w.as_str()))
    };
    let mut out: Vec<Hit> = INDEX
        .iter()
        .filter(|(w, sc, _)| (server || *sc != Scope::Server) && fits(w))
        .map(|(w, sc, tab)| Hit {
            words: format!("{w} \u{b7} {}", sc.word()),
            scope: *sc,
            tab: *tab,
            keys: None,
        })
        .collect();
    out.extend(commands.iter().filter(|c| fits(&c.name)).take(6).map(|c| Hit {
        words: format!("Key for {} \u{b7} App", c.name),
        scope: Scope::App,
        tab: Some(3),
        keys: Some(c.name.clone()),
    }));
    out.truncate(10);
    out
}

/// A typed value and the reason it is not one, if it is not.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Typed {
    pub text: String,
    pub why: Option<String>,
    /// Read from what is kept once.
    pub read: bool,
}

/// Whether `s` is a folder to keep: empty (the default), or one that is there.
fn folder_ok(s: &str) -> Result<(), String> {
    let s = s.trim();
    if s.is_empty() {
        return Ok(());
    }
    if s.chars().any(char::is_control) {
        return Err("A folder's name has no line breaks.".into());
    }
    if cfg!(target_arch = "wasm32") {
        return Ok(());
    }
    if !std::path::Path::new(s).is_absolute() {
        return Err(format!(
            "\u{201c}{s}\u{201d} is not a whole path: start it at / (or a drive)."
        ));
    }
    if !std::path::Path::new(s).is_dir() {
        return Err(format!(
            "There is no folder {s} on this computer. Make it first, or choose another."
        ));
    }
    Ok(())
}

/// A custom capture size from its text ("1600 × 1200", "1600x1200"): each side 16 to 8192 px.
pub fn custom_ok(s: &str) -> Result<(u32, u32), String> {
    let t = s.trim().replace(['\u{d7}', 'X'], "x");
    let bad = || {
        format!(
            "\u{201c}{}\u{201d} is not a size: type its width and height in pixels, as 1600 \u{d7} 1200.",
            s.trim()
        )
    };
    let (a, b) = t.split_once('x').ok_or_else(bad)?;
    let (w, h): (u32, u32) = (
        a.trim()
            .trim_end_matches("px")
            .trim()
            .parse()
            .map_err(|_| bad())?,
        b.trim()
            .trim_end_matches("px")
            .trim()
            .parse()
            .map_err(|_| bad())?,
    );
    if !(16..=8192).contains(&w) || !(16..=8192).contains(&h) {
        return Err(format!("{w} \u{d7} {h} px is outside 16 to 8192 px a side."));
    }
    Ok((w, h))
}

/// Recent's length from its text: a whole number from 1 to 200.
pub fn recent_ok(s: &str) -> Result<usize, String> {
    match s.trim().parse::<usize>() {
        Ok(n) if (1..=200).contains(&n) => Ok(n),
        Ok(_) => Err("Keep from 1 to 200 recent documents.".into()),
        Err(_) => Err(format!(
            "\u{201c}{}\u{201d} is not a number of documents: type a whole number from 1 to 200.",
            s.trim()
        )),
    }
}

/// A capture size's word in `[capture]`.
fn size_word(s: Size) -> String {
    match s {
        Size::Window => "window".into(),
        Size::Hd => "hd".into(),
        Size::Uhd => "uhd".into(),
        Size::Square => "square".into(),
        Size::Custom(w, h) => format!("{w}x{h}"),
    }
}

fn size_of(w: &str) -> Option<Size> {
    Some(match w {
        "window" => Size::Window,
        "hd" => Size::Hd,
        "uhd" => Size::Uhd,
        "square" => Size::Square,
        _ => {
            let (a, b) = w.split_once('x')?;
            Size::Custom(a.parse().ok()?, b.parse().ok()?)
        }
    })
}

/// The open document's project, as Settings › Project shows it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Project {
    /// The project's folder on this computer (in a page, the browser's).
    pub root: String,
    /// Served: the server (remotes.toml's name), its address, and the project's folder there.
    pub served: Option<(String, String, String)>,
}

/// The project a document's file is in: the nearest folder above it with a `.forgecad`, else
/// the repository it is in, else its own folder; served when its `.forgecad/remote.toml` names a
/// server.
pub fn project_of(doc: &str) -> Option<Project> {
    let f = std::path::Path::new(doc);
    let dir = f.parent()?;
    let root = dir
        .ancestors()
        .find(|a| forge_dirs::fs::exists(a.join(".forgecad")))
        .map(std::path::Path::to_path_buf)
        .or_else(|| crate::home_thumb::project_of(f))?;
    #[cfg(not(target_arch = "wasm32"))]
    let served = forge_remote::project_remote(&root).map(|name| {
        let web = forge_remote::user_remotes()
            .into_iter()
            .find(|r| r.name == name)
            .map(|r| r.web())
            .unwrap_or_default();
        let top = f
            .strip_prefix(&root)
            .ok()
            .and_then(|r| r.components().next())
            .map(|c| c.as_os_str().to_string_lossy().into_owned())
            .filter(|t| !t.ends_with(".fg"))
            .unwrap_or_default();
        (name, web, top)
    });
    #[cfg(target_arch = "wasm32")]
    let served = None;
    Some(Project {
        root: root.to_string_lossy().into_owned(),
        served,
    })
}

/// A project's settings as the server answered: (length, angle, release, what changed).
type ProjectRead = Result<(String, String, Release, String), String>;
/// `GET /api/server`'s answer, and what to say when it was a change.
type ServerRead = (Result<Json, String>, Option<String>);

/// The project's settings as read, and as being chosen.
#[derive(Default)]
pub struct ProjectPane {
    pub project: Option<Project>,
    /// The settings as kept (or why they could not be read).
    pub kept: Option<Result<(String, String, Release), String>>,
    pub length: String,
    pub angle: String,
    pub release: Release,
    /// Its files: (the list's name, the files relative to the project).
    pub files: Vec<(&'static str, Vec<String>)>,
    pub busy: bool,
    job: Option<Job<ProjectRead>>,
}

/// The server's settings (`GET /api/server`).
#[derive(Default)]
pub struct ServerPane {
    pub server: Option<String>,
    pub info: Option<Result<Json, String>>,
    pub confirm: bool,
    pub busy: bool,
    job: Option<Job<ServerRead>>,
}

#[derive(Default)]
pub struct Page {
    pub scope: Scope,
    pub search: String,
    pub said: Option<String>,
    pub error: Option<String>,
    pub recent: Typed,
    pub capture_folder: Typed,
    pub cam_dir: Typed,
    pub model_source: Typed,
    /// Capture's custom photo and video sizes, as typed.
    pub photo_custom: Typed,
    pub video_custom: Typed,
    pub project: ProjectPane,
    pub server: ServerPane,
}

/// A segmented control of words, each named `KEY:word`; which was clicked.
fn chips(
    ui: &mut egui::Ui,
    places: &mut Vec<(String, Rect)>,
    key: &str,
    items: &[&str],
    on: usize,
    off: Option<&str>,
) -> Option<usize> {
    let mut hit = None;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = S1;
        for (k, w) in items.iter().enumerate() {
            let b = ui.add_enabled(off.is_none(), egui::Button::new(*w).selected(k == on));
            let b = match off {
                Some(why) => b.on_disabled_hover_text(why),
                None => b,
            };
            let word = w.to_lowercase().replace([' ', '\u{d7}'], "_");
            places.push((format!("{key}:{word}"), b.rect));
            if b.clicked() {
                hit = Some(k);
            }
        }
    });
    hit
}

/// A group's header with its scope note, named `settings:scope:TITLE`.
fn group(ui: &mut egui::Ui, t: &theme::Theme, title: &str, note: &str) {
    SCOPE_NOTE.with(|c| *c.borrow_mut() = Some(note.to_string()));
    // the header measures itself with no space between its parts
    let gap = ui.spacing().item_spacing.y;
    ui.spacing_mut().item_spacing.y = 0.0;
    super::super::settings::section(ui, t, title);
    ui.spacing_mut().item_spacing.y = gap;
    SCOPE_NOTE.with(|c| *c.borrow_mut() = None);
}

/// A typed field and the reason under it; true when its text changed.
fn typed(
    ui: &mut egui::Ui,
    t: &theme::Theme,
    places: &mut Vec<(String, Rect)>,
    key: &str,
    label: &str,
    v: &mut Typed,
    hint: &str,
) -> bool {
    let mut changed = false;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = S2;
        ui.label(RichText::new(label).color(t.ink2));
        let r = ui.add(
            egui::TextEdit::singleline(&mut v.text)
                .hint_text(hint)
                .desired_width(300.0)
                .text_color_opt(v.why.as_ref().map(|_| t.error)),
        );
        places.push((key.to_string(), r.rect));
        changed = r.changed();
    });
    if let Some(w) = &v.why {
        let l = ui.label(RichText::new(w).font(theme::small()).color(t.error));
        places.push((format!("{key}:why"), l.rect));
    }
    changed
}

/// The lines of a settings.toml that differ, as "table key = value".
fn changed_lines(was: &Settings, now: &Settings) -> Vec<String> {
    let lines = |s: &Settings| -> Vec<(String, String)> {
        let mut table = String::new();
        let mut out = vec![];
        for l in s.to_toml().lines() {
            let l = l.trim();
            if let Some(tb) = l.strip_prefix('[').and_then(|x| x.strip_suffix(']')) {
                table = tb.to_string();
            } else if let Some((k, v)) = l.split_once('=') {
                out.push((
                    format!("{table} {}", k.trim()),
                    v.trim().trim_matches('"').to_string(),
                ));
            }
        }
        out
    };
    let (a, b) = (lines(was), lines(now));
    b.iter()
        .filter(|kv| !a.contains(kv))
        .map(|(k, v)| setting_words(k.trim(), v))
        .take(3)
        .collect()
}

/// A project's library files: the list's name and the files in it (relative paths).
fn library_files(root: &str) -> Vec<(&'static str, Vec<String>)> {
    let root = std::path::Path::new(root);
    let list = |dir: &str, ext: &str, deep: bool| -> Vec<String> {
        let mut out = vec![];
        let mut stack = vec![root.join(dir)];
        while let Some(d) = stack.pop() {
            let Ok(rd) = forge_dirs::fs::read_dir(&d) else {
                continue;
            };
            for e in rd.flatten() {
                let p = e.path();
                if p.is_dir() && deep {
                    stack.push(p);
                } else if p.extension().is_some_and(|x| x == ext) {
                    out.push(p.strip_prefix(root).unwrap_or(&p).to_string_lossy().into_owned());
                }
            }
        }
        out.sort();
        out
    };
    vec![
        ("Materials", list("materials", "toml", false)),
        ("Vendors", list("vendors", "toml", false)),
        ("CAM libraries", list("cam", "toml", true)),
        ("Wires", list("wires", "csv", false)),
    ]
}

/// A served project's settings from `GET|PUT /api/project-settings`.
fn project_json(server: &str, got: &[Got]) -> Result<(String, String, Release, String), String> {
    let j = api::first(server, got)?;
    let u = j.get("units").cloned().unwrap_or(Json::Null);
    Ok((
        api::text(&u, "length"),
        api::text(&u, "angle"),
        Release::parse(&api::text(&j, "release")).unwrap_or_default(),
        api::text(&j, "changed"),
    ))
}

impl Shell {
    /// Someone is a site owner or admin of a signed-in server: Settings shows Server.
    pub fn site_admin_somewhere(&self) -> bool {
        !self.home.site_admins.is_empty()
    }

    /// The open document's path (the active tab's, else the part's).
    pub fn doc_path(&self) -> Option<String> {
        self.doc_tabs
            .get(self.active_doc)
            .and_then(|d| d.path.clone())
            .or_else(|| self.fg.as_ref().map(|f| f.path.clone()).filter(|p| !p.is_empty()))
    }

    /// The page's scopes go where they are asked: `Manage › Settings` and the agent ask for App.
    pub fn settings_go(&mut self, scope: Scope) {
        self.home.settings.scope = scope;
    }

    /// A capture size chosen on the page: Capture's, kept by `capture_keep`, and said.
    fn set_capture_size(&mut self, video: bool, z: Size) {
        if video {
            self.capture.size = z;
        } else {
            self.capture.photo_size = z;
        }
        self.home.settings.said = Some(format!(
            "Saved: {} at {}. It applies on this computer, for you.",
            if video { "videos" } else { "photos" },
            z.words()
        ));
    }

    /// `[capture]` read into Capture (at start, and when Settings changes it).
    pub fn capture_read(&mut self) {
        let x = &self.settings.extra;
        if let Some(s) = x.get("capture", "photo").and_then(size_of) {
            self.capture.photo_size = s;
        }
        if let Some(s) = x.get("capture", "video").and_then(size_of) {
            self.capture.size = s;
        }
        if let Some(f) = x.get("capture", "folder") {
            self.capture.folder = f.to_string();
        }
    }

    /// Capture's sizes and folder kept in `[capture]` when they changed (in Capture's own window
    /// too), so they are there next time.
    pub fn capture_keep(&mut self) {
        let want = [
            ("photo", size_word(self.capture.photo_size)),
            ("video", size_word(self.capture.size)),
            ("folder", self.capture.folder.trim().to_string()),
        ];
        let x = &mut self.settings.extra;
        if want
            .iter()
            .all(|(k, v)| x.get("capture", k).unwrap_or_default() == v.as_str())
        {
            return;
        }
        // nothing to keep while every one is the default and none was ever kept
        if x.get("capture", "photo").is_none()
            && want[0].1 == "hd"
            && want[1].1 == "hd"
            && want[2].1.is_empty()
        {
            return;
        }
        for (k, v) in want {
            x.set("capture", k, v);
        }
    }

    /// The Settings page.
    pub(super) fn settings_ui(&mut self, ui: &mut egui::Ui, r: Rect) {
        let ctx = ui.ctx().clone();
        let t = self.theme;
        let mut places: Vec<(String, Rect)> = vec![];
        let mut child = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(r.shrink2(vec2(S3 + S2, S3)))
                .layout(egui::Layout::top_down(egui::Align::Min)),
        );
        let ui = &mut child;
        let narrow = ui.available_width() < 640.0;
        let server_shown = self.site_admin_somewhere();
        if !server_shown && self.home.settings.scope == Scope::Server {
            self.home.settings.scope = Scope::App;
        }
        let doc = self.doc_path();
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = S2;
            ui.label(RichText::new("Settings").font(theme::heading()).color(t.ink));
            ui.add_space(S2);
            // the scopes, Server only for an admin
            for sc in Scope::ALL {
                if sc == Scope::Server && !server_shown {
                    continue;
                }
                let off =
                    (sc == Scope::Project && doc.is_none()).then_some("Open a project's document first");
                let on = self.home.settings.scope == sc;
                let b = ui.add_enabled(off.is_none(), egui::Button::new(sc.word()).selected(on));
                let b = match off {
                    Some(w) => b.on_disabled_hover_text(w),
                    None => b,
                };
                b.widget_info(|| egui::WidgetInfo::selected(egui::Role::Tab, off.is_none(), on, sc.word()));
                places.push((format!("settings:scope:{}", sc.key()), b.rect));
                if b.clicked() {
                    self.home.settings.scope = sc;
                    self.home.settings.said = None;
                    self.home.settings.error = None;
                }
            }
        });
        // the search: what it finds, in any scope shown, each a jump there
        let hits = search(&self.home.settings.search, server_shown, &self.prefs.cmds);
        ui.horizontal(|ui| {
            let s = ui.add(
                egui::TextEdit::singleline(&mut self.home.settings.search)
                    .hint_text("Search settings")
                    .desired_width(if narrow { ui.available_width() } else { 360.0 }),
            );
            places.push(("settings:search".into(), s.rect));
        });
        let mut jump: Option<Hit> = None;
        if !self.home.settings.search.trim().is_empty() {
            egui::Frame::new()
                .fill(t.raised)
                .stroke(Stroke::new(1.0, t.line))
                .corner_radius(theme::R1)
                .inner_margin(S1)
                .show(ui, |ui| {
                    if hits.is_empty() {
                        ui.label(
                            RichText::new(format!(
                                "No setting matches \u{201c}{}\u{201d}.",
                                self.home.settings.search.trim()
                            ))
                            .color(t.ink2),
                        );
                    }
                    for (k, h) in hits.iter().enumerate() {
                        let b = ui.add(egui::Button::new(&h.words).frame(false));
                        places.push((format!("settings:search:hit:{k}"), b.rect));
                        if b.clicked() {
                            jump = Some(h.clone());
                        }
                    }
                });
        }
        if let Some(h) = jump {
            let p = &mut self.home.settings;
            p.scope = h.scope;
            p.search.clear();
            if let Some(tab) = h.tab {
                self.prefs.tab = tab;
            }
            if let Some(k) = h.keys {
                self.prefs.search = k;
            }
        }
        {
            let p = &self.home.settings;
            if let Some(e) = &p.error {
                let l = ui.label(RichText::new(e).color(t.error));
                places.push(("settings:error".into(), l.rect));
            }
            if let Some(s) = &p.said {
                let l = ui.label(RichText::new(s).color(t.success));
                places.push(("settings:said".into(), l.rect));
            }
        }
        ui.add_space(S1);
        let body = Rect::from_min_max(pos2(ui.min_rect().left(), ui.cursor().top()), ui.max_rect().max);
        match self.home.settings.scope {
            Scope::App => self.settings_app(ui, body, narrow, &mut places),
            Scope::Project => self.settings_project(ui, &ctx, doc, &mut places),
            Scope::Server => self.settings_server(ui, &ctx, &mut places),
        }
        // the groups' scope notes Project and Server drew (App's are its own)
        places.extend(SCOPE_PLACES.with(|v| std::mem::take(&mut *v.borrow_mut())));
        self.places.extend(places);
    }

    /// App: the old window's sections and Files, side by side with their list (narrow: a row).
    fn settings_app(
        &mut self,
        ui: &mut egui::Ui,
        body: Rect,
        narrow: bool,
        places: &mut Vec<(String, Rect)>,
    ) {
        let t = self.theme;
        let n = SECTIONS.len() + 1;
        let names: Vec<&str> = SECTIONS
            .iter()
            .map(|s| s.0)
            .chain(std::iter::once(FILES_TAB))
            .collect();
        let tab = self.prefs.tab.min(n - 1);
        let list_w = if narrow { 0.0 } else { 160.0 };
        if narrow {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = S1;
                for (k, name) in names.iter().enumerate() {
                    let b = ui.add(egui::Button::new(*name).selected(k == tab));
                    places.push((format!("settings:tab:{name}"), b.rect));
                    if b.clicked() {
                        self.prefs.tab = k;
                        self.prefs.capture = None;
                    }
                }
            });
        }
        let top = ui.cursor().top();
        let list = Rect::from_min_size(pos2(body.left(), top), vec2(list_w, body.bottom() - top));
        if !narrow {
            let p = ui.painter().clone();
            let mut y = list.top();
            for (k, name) in names.iter().enumerate() {
                let on = k == tab;
                let r = Rect::from_min_size(pos2(list.left(), y), vec2(list_w - S2, 32.0));
                y += 34.0;
                let resp = ui.interact(r, ui.scope_id().with(("settings-tab", k)), egui::Sense::click());
                resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Tab, true, on, *name));
                if on {
                    p.rect_filled(r, theme::R1, t.on);
                } else if resp.hovered() {
                    p.rect_filled(r, theme::R1, t.hover);
                }
                p.text(
                    pos2(r.left() + S3, r.center().y),
                    egui::Align2::LEFT_CENTER,
                    *name,
                    theme::body(),
                    if on { t.on_ink } else { t.ink },
                );
                places.push((format!("settings:tab:{name}"), r));
                if resp.clicked() {
                    self.prefs.tab = k;
                    self.prefs.capture = None;
                }
            }
        }
        let main = Rect::from_min_max(
            pos2(list.right() + if narrow { 0.0 } else { S3 }, top),
            pos2(body.right(), body.bottom()),
        );
        let foot_h = 40.0;
        let mut child = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(Rect::from_min_max(
                    main.min,
                    pos2(main.right(), main.bottom() - foot_h),
                ))
                .layout(egui::Layout::top_down(egui::Align::Min)),
        );
        let title = names[tab];
        child.horizontal(|ui| {
            ui.label(RichText::new(title).font(theme::title()).color(t.ink));
            ui.add_space(S2);
            let l = ui.label(RichText::new(APP_NOTE).font(theme::small()).color(t.ink2));
            places.push((format!("settings:scope:tab:{title}"), l.rect));
        });
        let was = self.settings.clone();
        let mut s = self.settings.clone();
        let mut inner: Vec<(String, Rect)> = vec![];
        let mut clip = Rect::EVERYTHING;
        child.spacing_mut().scroll = theme::solid_scroll();
        SCOPE_PLACES.with(|v| v.borrow_mut().clear());
        egui::ScrollArea::vertical()
            .id_salt(("settings-page", tab))
            .auto_shrink([false, false])
            .show(&mut child, |ui| {
                // long rows wrap at any width (a 480 px window too)
                ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Wrap);
                ui.set_max_width(ui.available_width().min(760.0));
                clip = ui.clip_rect();
                ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
                if tab < SECTIONS.len() {
                    SCOPE_NOTE.with(|c| *c.borrow_mut() = Some(APP_NOTE.to_string()));
                    (SECTIONS[tab].1)(ui, &t, &mut s, &mut self.prefs, &mut inner);
                    SCOPE_NOTE.with(|c| *c.borrow_mut() = None);
                } else {
                    ui.spacing_mut().item_spacing = vec2(S2, S2);
                    self.settings_files(ui, &mut s, &mut inner);
                }
                ui.add_space(S3);
            });
        inner.extend(SCOPE_PLACES.with(|v| std::mem::take(&mut *v.borrow_mut())));
        places.extend(
            inner
                .into_iter()
                .filter(|p| p.1.intersects(clip))
                .map(|(n, r)| (n, r.intersect(clip))),
        );
        // the foot: Reset All, for the old sections (the agent's own table kept)
        let foot = Rect::from_min_max(pos2(main.left(), main.bottom() - foot_h + S1), main.max);
        let defaults = Settings {
            extra: s.extra.clone(),
            ..Settings::default()
        };
        let b = ui.put(
            Rect::from_min_size(foot.min + vec2(0.0, S1), vec2(96.0, theme::CONTROL_H + 4.0)),
            egui::Button::new("Reset All"),
        );
        let b = if s == defaults {
            b.on_hover_text("Everything is as it comes")
        } else {
            b.on_hover_text("The app's settings back to how they come; the agent's are kept")
        };
        places.push(("settings:reset-all".into(), b.rect));
        if b.clicked() && s != defaults {
            s = Settings {
                extra: std::mem::take(&mut s.extra),
                ..Settings::default()
            };
            self.prefs.capture = None;
        }
        if s != was {
            let what = changed_lines(&was, &s);
            self.settings = s;
            self.settings_changed(&was);
            self.capture_read();
            let p = &mut self.home.settings;
            p.error = None;
            p.said = Some(if what.is_empty() {
                "Saved. It applies on this computer, for you.".to_string()
            } else {
                format!(
                    "Saved: {}. It applies on this computer, for you.",
                    what.join(", ")
                )
            });
        }
    }

    /// App › Files: capture, CAM, machine models, Home.
    fn settings_files(&mut self, ui: &mut egui::Ui, s: &mut Settings, places: &mut Vec<(String, Rect)>) {
        let t = self.theme;
        let p = &mut self.home.settings;
        // the typed fields read once from what is kept
        if !p.recent.read {
            p.recent = Typed {
                text: self.home.recent_max.to_string(),
                why: None,
                read: true,
            };
            p.capture_folder = Typed {
                text: self.capture.folder.clone(),
                why: None,
                read: true,
            };
            p.cam_dir = Typed {
                text: crate::plat::kv_get("cam-export-dir").unwrap_or_default(),
                why: None,
                read: true,
            };
            p.model_source = Typed {
                text: crate::plat::kv_get("machine-model-source").unwrap_or_default(),
                why: None,
                read: true,
            };
        }
        group(ui, &t, "Capture", APP_NOTE);
        // the presets, and Custom with its size typed (16 to 8192 px a side, as Capture's own)
        let mut sizes: Vec<String> = Size::PRESETS.iter().map(|z| z.words()).collect();
        sizes.push("Custom".into());
        let words: Vec<&str> = sizes.iter().map(String::as_str).collect();
        for video in [false, true] {
            let (label, key) = if video {
                ("Video size", "settings:capture:video")
            } else {
                ("Photo size", "settings:capture:photo")
            };
            let now = if video {
                self.capture.size
            } else {
                self.capture.photo_size
            };
            let mut want = None;
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(label).color(t.ink2));
                let on = Size::PRESETS
                    .iter()
                    .position(|z| *z == now)
                    .unwrap_or(Size::PRESETS.len());
                if let Some(k) = chips(ui, places, key, &words, on, None) {
                    want = Some(Size::PRESETS.get(k).copied().unwrap_or(match now {
                        Size::Custom(..) => now,
                        _ => Size::Custom(1600, 1200),
                    }));
                }
            });
            if let Some(z) = want {
                self.set_capture_size(video, z);
            }
            let now = if video {
                self.capture.size
            } else {
                self.capture.photo_size
            };
            if let Size::Custom(w, h) = now {
                let p = &mut self.home.settings;
                let f = if video {
                    &mut p.video_custom
                } else {
                    &mut p.photo_custom
                };
                if !f.read {
                    *f = Typed {
                        text: format!("{w} \u{d7} {h}"),
                        why: None,
                        read: true,
                    };
                }
                if typed(ui, &t, places, &format!("{key}:size"), "Custom", f, "1600 × 1200") {
                    match custom_ok(&f.text) {
                        Ok((w, h)) => {
                            f.why = None;
                            let z = Size::Custom(w, h);
                            self.set_capture_size(video, z);
                        }
                        Err(e) => f.why = Some(e),
                    }
                }
            }
        }
        let p = &mut self.home.settings;
        if typed(
            ui,
            &t,
            places,
            "settings:capture:folder",
            "Folder",
            &mut p.capture_folder,
            "empty: the document's own folder",
        ) {
            match folder_ok(&p.capture_folder.text) {
                Ok(()) => {
                    p.capture_folder.why = None;
                    self.capture.folder = p.capture_folder.text.trim().to_string();
                }
                Err(w) => p.capture_folder.why = Some(w),
            }
        }
        group(ui, &t, "CAM and machines", APP_NOTE);
        let p = &mut self.home.settings;
        if typed(
            ui,
            &t,
            places,
            "settings:cam:dir",
            "CAM export folder",
            &mut p.cam_dir,
            "where programs are saved first",
        ) {
            match folder_ok(&p.cam_dir.text) {
                Ok(()) => {
                    p.cam_dir.why = None;
                    crate::plat::kv_set("cam-export-dir", p.cam_dir.text.trim());
                    p.said =
                        Some("Saved: the CAM export folder. It applies on this computer, for you.".into());
                }
                Err(w) => p.cam_dir.why = Some(w),
            }
        }
        if typed(
            ui,
            &t,
            places,
            "settings:machine:source",
            "Machine models from",
            &mut p.model_source,
            "a maker's model file or folder",
        ) {
            let v = p.model_source.text.trim().to_string();
            let ok = if v.chars().any(char::is_control) {
                Err("A file's name has no line breaks.".to_string())
            } else if !v.is_empty() && !cfg!(target_arch = "wasm32") && !std::path::Path::new(&v).exists() {
                Err(format!("There is no file or folder {v} on this computer."))
            } else {
                Ok(())
            };
            match ok {
                Ok(()) => {
                    p.model_source.why = None;
                    crate::plat::kv_set("machine-model-source", &v);
                    p.said = Some(
                        "Saved: where machine models come from. It applies on this computer, for you.".into(),
                    );
                }
                Err(w) => p.model_source.why = Some(w),
            }
        }
        group(ui, &t, "Home", APP_NOTE);
        let p = &mut self.home.settings;
        if typed(
            ui,
            &t,
            places,
            "settings:home:recent",
            "Recent documents kept",
            &mut p.recent,
            "50",
        ) {
            match recent_ok(&p.recent.text) {
                Ok(n) => {
                    p.recent.why = None;
                    s.extra.set("home", "recent_max", n.to_string());
                    self.home.recent_max = n;
                }
                Err(w) => p.recent.why = Some(w),
            }
        }
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("Documents shown as").color(t.ink2));
            if let Some(k) = chips(
                ui,
                places,
                "settings:home:view",
                &["List", "Grid"],
                usize::from(self.home.docs.grid),
                None,
            ) {
                self.home.docs.grid = k == 1;
            }
        });
        ui.label(RichText::new("Added folders").color(t.ink2));
        let folders = self.home.docs.folders.clone();
        if folders.is_empty() {
            ui.label(
                RichText::new("None: add one from Documents' places.")
                    .font(theme::small())
                    .color(t.ink2),
            );
        }
        for f in folders {
            ui.horizontal(|ui| {
                ui.label(&f);
                let off = (f == "/project").then_some("This browser's project is always a place");
                let b = ui.add_enabled(off.is_none(), egui::Button::new("Remove"));
                let b = match off {
                    Some(w) => b.on_disabled_hover_text(w),
                    None => b.on_hover_text("Takes it off Home's places; its files stay"),
                };
                places.push((format!("settings:home:folder:remove:{f}"), b.rect));
                if b.clicked() {
                    self.home.docs.folders.retain(|x| *x != f);
                    self.home.settings.said = Some(format!(
                        "{f} is off Home's places; its files stay. It applies on this computer, for you."
                    ));
                }
            });
        }
    }

    /// Project: the open document's project's settings and files.
    fn settings_project(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        doc: Option<String>,
        places: &mut Vec<(String, Rect)>,
    ) {
        let t = self.theme;
        let Some(doc) = doc else {
            let l = ui.label(RichText::new("Open a project's document first.").color(t.ink2));
            places.push(("settings:project:off".into(), l.rect));
            return;
        };
        let want = project_of(&doc);
        let pp = &mut self.home.settings.project;
        if pp.project != want {
            pp.project = want.clone();
            pp.kept = None;
            pp.job = None;
            pp.files = want.as_ref().map(|p| library_files(&p.root)).unwrap_or_default();
        }
        let Some(pr) = want else {
            ui.label(RichText::new("This document is in no project folder.").color(t.ink2));
            return;
        };
        // where it applies, in words
        let scope_words: String = match &pr.served {
            Some((sv, _, top)) if !top.is_empty() => format!("Everyone in {sv}/{top}"),
            Some((sv, _, _)) => format!("Everyone on {sv}"),
            None => format!("Everyone who opens {}", pr.root),
        };
        let note = scope_words.as_str();
        // read what is kept: the file here, or the server's
        if pp.kept.is_none() && pp.job.is_none() {
            match &pr.served {
                Some((sv, _, top)) if !top.is_empty() => {
                    pp.busy = true;
                    let s = sv.clone();
                    pp.job = Some(Job::start(
                        ctx,
                        Target::Named(sv.clone()),
                        api::once(
                            vec![Call::get(format!("/api/project-settings?root={}", api::q(top)))],
                            move |got| project_json(&s, &got),
                        ),
                    ));
                }
                _ => {
                    let f = std::path::Path::new(&pr.root).join(FILE);
                    let read = match forge_dirs::fs::read_to_string(&f) {
                        Ok(text) => ProjectSettings::parse(&text),
                        Err(_) => Ok(ProjectSettings::default()),
                    };
                    pp.kept = Some(read.map(|s| (s.length, s.angle, s.release)));
                    if let Some(Ok((l, a, r))) = &pp.kept {
                        (pp.length, pp.angle, pp.release) = (l.clone(), a.clone(), *r);
                    }
                }
            }
        }
        if let Some(j) = &mut pp.job
            && let Some(r) = j.poll()
        {
            pp.job = None;
            pp.busy = false;
            let before = pp.kept.clone();
            let saved = pp.kept.is_some();
            pp.kept = Some(r.map(|(l, a, rel, _)| (l, a, rel)));
            if let Some(Ok((l, a, r))) = &pp.kept {
                (pp.length, pp.angle, pp.release) = (l.clone(), a.clone(), *r);
            }
            if saved {
                match &pp.kept {
                    Some(Ok(_)) => {
                        let what = match (&before, &pp.kept) {
                            (Some(Ok(a)), Some(Ok(b))) => project_words(a, b),
                            _ => vec![],
                        };
                        self.home.settings.said = Some(if what.is_empty() {
                            format!("Saved. It applies to {}.", lower(&scope_words))
                        } else {
                            format!(
                                "Saved: {}. It applies to {}.",
                                what.join(", "),
                                lower(&scope_words)
                            )
                        })
                    }
                    Some(Err(e)) => self.home.settings.error = Some(e.clone()),
                    None => {}
                }
            }
        }
        if pp.job.is_some() {
            ctx.request_repaint_after(std::time::Duration::from_millis(30));
        }
        let pp = &mut self.home.settings.project;
        let mut save = false;
        egui::ScrollArea::vertical()
            .id_salt("settings-project")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                // long rows wrap at any width (a 480 px window too)
                ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Wrap);
                ui.set_max_width(ui.available_width().min(760.0));
                ui.spacing_mut().item_spacing = vec2(S2, S2);
                ui.label(RichText::new(&pr.root).font(theme::small()).color(t.ink2));
                group(ui, &t, "New documents", note);
                match &pp.kept {
                    None => crate::shell::ux::loading(ui, &t, "Reading the project's settings"),
                    Some(Err(e)) => {
                        let l = ui.label(RichText::new(e).color(t.error));
                        places.push(("settings:project:error".into(), l.rect));
                    }
                    Some(Ok(_)) => {
                        let lengths = forge_lang::units::DOC_LENGTHS;
                        ui.horizontal_wrapped(|ui| {
                            ui.label(RichText::new("Length unit").color(t.ink2));
                            let on = lengths.iter().position(|l| *l == pp.length).unwrap_or(0);
                            if let Some(k) = chips(ui, places, "settings:project:length", &lengths, on, None) {
                                pp.length = lengths[k].into();
                            }
                        });
                        ui.horizontal_wrapped(|ui| {
                            ui.label(RichText::new("Angle unit").color(t.ink2));
                            let on = usize::from(pp.angle == "rad");
                            if let Some(k) = chips(ui, places, "settings:project:angle", &["deg", "rad"], on, None) {
                                pp.angle = ["deg", "rad"][k].into();
                            }
                        });
                        group(ui, &t, "Releasing", note);
                        ui.horizontal_wrapped(|ui| {
                            ui.label(RichText::new("Who may release").color(t.ink2));
                            let on = usize::from(pp.release == Release::Admins);
                            if let Some(k) = chips(
                                ui,
                                places,
                                "settings:project:release",
                                &["Anyone with editor", "Admins only"],
                                on,
                                None,
                            ) {
                                pp.release = if k == 1 { Release::Admins } else { Release::AnyoneEditor };
                            }
                        });
                        let kept = pp.kept.as_ref().and_then(|k| k.as_ref().ok()).cloned();
                        let same = kept.is_some_and(|(l, a, r)| l == pp.length && a == pp.angle && r == pp.release);
                        let off = if same {
                            Some("Nothing has changed")
                        } else if pp.busy {
                            Some("Saving")
                        } else {
                            None
                        };
                        let b = ui.add_enabled(
                            off.is_none(),
                            egui::Button::new(RichText::new("Save").color(Color32::WHITE)).fill(t.accent),
                        );
                        let b = match off {
                            Some(w) => b.on_disabled_hover_text(w),
                            None => b.on_hover_text(format!("Writes {FILE}: {}", lower(&scope_words))),
                        };
                        places.push(("settings:project:save".into(), b.rect));
                        save = b.clicked();
                    }
                }
                group(ui, &t, "Served", note);
                let served = match &pr.served {
                    Some((sv, web, top)) => format!(
                        "Served by {sv}{}{}: its settings are the server's, and it checks who changes them.",
                        if web.is_empty() { String::new() } else { format!(" ({web})") },
                        if top.is_empty() { String::new() } else { format!(" as {top}") }
                    ),
                    None => "Not served: this project's files are on this computer only (.forgecad/remote.toml names no server).".into(),
                };
                let l = ui.label(RichText::new(served).color(t.ink2));
                places.push(("settings:project:served".into(), l.rect));
                group(ui, &t, "Libraries", note);
                for (name, files) in pp.files.clone() {
                    ui.label(RichText::new(name).strong());
                    if files.is_empty() {
                        ui.label(RichText::new("None in this project.").font(theme::small()).color(t.ink2));
                    }
                    for f in files {
                        ui.horizontal(|ui| {
                            ui.label(&f);
                            let b = ui.button("Open").on_hover_text("Opens the file in your system's editor");
                            places.push((format!("settings:project:open:{f}"), b.rect));
                            if b.clicked() {
                                let p = std::path::Path::new(&pr.root).join(&f);
                                crate::plat::open_url(&format!("file://{}", p.display()));
                            }
                        });
                    }
                }
            });
        if save {
            let pp = &mut self.home.settings.project;
            self.home.settings.said = None;
            self.home.settings.error = None;
            match &pr.served {
                Some((sv, _, top)) if !top.is_empty() => {
                    pp.busy = true;
                    let s = sv.clone();
                    let body = Json::obj(vec![
                        (
                            "units",
                            Json::obj(vec![
                                ("length", pp.length.as_str().into()),
                                ("angle", pp.angle.as_str().into()),
                            ]),
                        ),
                        ("release", pp.release.word().into()),
                    ]);
                    pp.job = Some(Job::start(
                        ctx,
                        Target::Named(sv.clone()),
                        api::once(
                            vec![Call::put(
                                format!("/api/project-settings?root={}", api::q(top)),
                                body,
                            )],
                            move |got| project_json(&s, &got),
                        ),
                    ));
                }
                _ => {
                    let f = std::path::Path::new(&pr.root).join(FILE);
                    let mut ps = forge_dirs::fs::read_to_string(&f)
                        .ok()
                        .and_then(|t| ProjectSettings::parse(&t).ok())
                        .unwrap_or_default();
                    let r = ps
                        .set("units.length", &pp.length)
                        .and_then(|()| ps.set("units.angle", &pp.angle))
                        .and_then(|()| ps.set("release", pp.release.word()))
                        .and_then(|()| {
                            if let Some(d) = f.parent() {
                                forge_dirs::fs::create_dir_all(d)
                                    .map_err(|e| format!("{}: {e}", d.display()))?;
                            }
                            forge_dirs::fs::write(&f, ps.to_toml())
                                .map_err(|e| format!("{}: {e}", f.display()))
                        });
                    match r {
                        Ok(()) => {
                            let was = pp.kept.clone();
                            pp.kept = Some(Ok((pp.length.clone(), pp.angle.clone(), pp.release)));
                            let what = match (&was, &pp.kept) {
                                (Some(Ok(a)), Some(Ok(b))) => project_words(a, b),
                                _ => vec![],
                            };
                            self.home.settings.said = Some(format!(
                                "Saved: {} (in {FILE}). It applies to {}.",
                                what.join(", "),
                                lower(&scope_words)
                            ));
                        }
                        Err(e) => self.home.settings.error = Some(format!("Not saved: {e}.")),
                    }
                }
            }
        }
    }

    /// Server: what `GET /api/server` says, for a site admin.
    fn settings_server(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, places: &mut Vec<(String, Rect)>) {
        let t = self.theme;
        let all = self.home.site_admins.clone();
        let sp = &mut self.home.settings.server;
        let sv = match sp
            .server
            .clone()
            .filter(|s| all.contains(s))
            .or(all.first().cloned())
        {
            Some(s) => s,
            None => return,
        };
        if sp.server.as_ref() != Some(&sv) {
            sp.server = Some(sv.clone());
            sp.info = None;
        }
        if all.len() > 1 {
            ui.horizontal_wrapped(|ui| {
                for n in &all {
                    let b = ui.add(egui::Button::new(n.as_str()).selected(*n == sv));
                    places.push((format!("settings:server:pick:{n}"), b.rect));
                    if b.clicked() {
                        sp.server = Some(n.clone());
                        sp.info = None;
                    }
                }
            });
        }
        let mut ask_rotate = false;
        if sp.info.is_none() && sp.job.is_none() {
            sp.busy = true;
            let s = sv.clone();
            sp.job = Some(Job::start(
                ctx,
                Target::Named(sv.clone()),
                api::once(vec![Call::get("/api/server")], move |got| {
                    (api::first(&s, &got), None)
                }),
            ));
        }
        if let Some(j) = &mut sp.job
            && let Some((r, said)) = j.poll()
        {
            sp.job = None;
            sp.busy = false;
            if said.is_some() {
                match &r {
                    Ok(_) => {
                        self.home.settings.said = said;
                        sp.info = None;
                    }
                    Err(e) => self.home.settings.error = Some(e.clone()),
                }
            } else {
                sp.info = Some(r);
            }
        }
        if sp.job.is_some() {
            ctx.request_repaint_after(std::time::Duration::from_millis(30));
        }
        const NOTE: &str = "This server";
        egui::ScrollArea::vertical()
            .id_salt("settings-server")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                // long rows wrap at any width (a 480 px window too)
                ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Wrap);
                ui.set_max_width(ui.available_width().min(760.0));
                ui.spacing_mut().item_spacing = vec2(S2, S2);
                let j = match &sp.info {
                    None => {
                        crate::shell::ux::loading(ui, &t, &format!("Asking {sv} for its settings"));
                        return;
                    }
                    Some(Err(e)) => {
                        let l = ui.label(RichText::new(e).color(t.error));
                        places.push(("settings:server:error".into(), l.rect));
                        return;
                    }
                    Some(Ok(j)) => j.clone(),
                };
                let now = now_s();
                let row = |ui: &mut egui::Ui, places: &mut Vec<(String, Rect)>, key: &str, label: &str, value: String| {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(RichText::new(label).color(t.ink2));
                        let l = ui.label(value);
                        places.push((format!("settings:server:{key}"), l.rect));
                    });
                };
                // a row whose how-and-why (a flag, the server's own note) is on hover
                let tipped = |ui: &mut egui::Ui,
                              places: &mut Vec<(String, Rect)>,
                              key: &str,
                              label: &str,
                              value: String,
                              tip: String| {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(RichText::new(label).color(t.ink2));
                        let l = ui.label(value).on_hover_text(tip);
                        places.push((format!("settings:server:{key}"), l.rect));
                    });
                };
                group(ui, &t, "Version", NOTE);
                row(
                    ui,
                    places,
                    "version",
                    "ForgeCAD server",
                    format!("{} \u{b7} kernel {}", api::text(&j, "version"), api::text(&j, "kernel")),
                );
                group(ui, &t, "Storage", NOTE);
                let st = j.get("storage").cloned().unwrap_or(Json::Null);
                row(ui, places, "documents", "Documents", size(api::num(&st, "documents")));
                row(ui, places, "history", "History", size(api::num(&st, "history")));
                let srv = st.get("server").cloned().unwrap_or(Json::Null);
                let mut parts = vec![];
                if let Json::Obj(f) = &srv {
                    for (k, v) in f.iter().filter(|(k, _)| k != "total") {
                        parts.push(format!("{k} {}", size(v.num().unwrap_or(0.0) as u64)));
                    }
                }
                row(
                    ui,
                    places,
                    "server",
                    ".forgecad/server",
                    format!("{} ({})", size(api::num(&srv, "total")), parts.join(", ")),
                );
                match st.get("free").and_then(Json::num) {
                    Some(f) => row(ui, places, "free", "Free disk", size(f as u64)),
                    None => tipped(
                        ui,
                        places,
                        "free",
                        "Free disk",
                        "Not measured by the server: check with df on the machine.".into(),
                        format!("Why: {}", api::text(&st, "free_why")),
                    ),
                }
                group(ui, &t, "Backups", NOTE);
                let b = j.get("backups").cloned().unwrap_or(Json::Null);
                let stamp = |k: &str, never: &str| -> String {
                    match b.get(k) {
                        Some(s @ Json::Obj(_)) => {
                            let at = api::num(s, "time");
                            format!(
                                "{} \u{b7} {} ({})",
                                if api::yes(s, "ok") { "passed" } else { "FAILED" },
                                when::local(at),
                                ago(now, at)
                            )
                        }
                        _ => never.to_string(),
                    }
                };
                row(
                    ui,
                    places,
                    "backup",
                    "Last backup",
                    stamp("last", "never: run deploy/backup.sh (it writes the stamp read here)"),
                );
                row(
                    ui,
                    places,
                    "drill",
                    "Restore drill",
                    stamp("restore_drill", "never: run deploy/test-backup.sh as a drill"),
                );
                group(ui, &t, "TLS and proxy", NOTE);
                let tls = j.get("tls").cloned().unwrap_or(Json::Null);
                tipped(ui, places, "tls", "This request", tls_words(&tls), {
                    let note = api::text(&tls, "note");
                    format!(
                        "{note} (--proxy is {})",
                        if api::yes(&tls, "proxy") { "on" } else { "off" }
                    )
                });
                let origins: Vec<String> = api::list(&tls, "origins").iter().filter_map(|o| o.str().map(str::to_string)).collect();
                tipped(
                    ui,
                    places,
                    "origins",
                    "Other addresses allowed",
                    if origins.is_empty() {
                        "None: pages from other addresses are refused.".into()
                    } else {
                        origins.join(", ")
                    },
                    "The server's --origin list: the addresses whose pages may use it".into(),
                );
                row(ui, places, "certificate", "Certificate", cert_words(&sv));
                let web = j.get("web").cloned().unwrap_or(Json::Null);
                tipped(
                    ui,
                    places,
                    "web",
                    "The app in a browser",
                    if api::yes(&web, "served") {
                        "Served at /console/: the admin screens in a browser.".into()
                    } else {
                        "Not served: this copy of the server has no web build beside it.".into()
                    },
                    if api::yes(&web, "served") {
                        format!("From {}", api::text(&web, "dir"))
                    } else {
                        "Started with --no-web, or installed without share/forgecad/web (deploy/install.sh puts it there)".into()
                    },
                );
                group(ui, &t, "Release signing key", NOTE);
                let k = j.get("release_key").cloned().unwrap_or(Json::Null);
                let created = k.get("created").and_then(Json::num).map_or("when: not recorded".into(), |c| {
                    format!("made {}", when::local(c as u64))
                });
                row(ui, places, "key", "Fingerprint", format!("{} \u{b7} {created}", api::text(&k, "fingerprint")));
                let retired = api::list(&k, "retired").len();
                if retired > 0 {
                    row(
                        ui,
                        places,
                        "retired",
                        "Retired",
                        format!("{} (older releases still verify with them)", super::count(retired, "key", "keys")),
                    );
                }
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = S2;
                    if sp.confirm {
                        ui.label(
                            RichText::new("Rotate the key? New releases are signed with a new one; the old one is kept to verify older releases.")
                                .color(t.warn),
                        );
                        let b = ui.add(egui::Button::new(RichText::new("Rotate").color(Color32::WHITE)).fill(t.error));
                        places.push(("settings:server:rotate:yes".into(), b.rect));
                        if b.clicked() {
                            ask_rotate = true;
                            sp.confirm = false;
                        }
                        let b = ui.button("Keep");
                        places.push(("settings:server:rotate:no".into(), b.rect));
                        if b.clicked() {
                            sp.confirm = false;
                        }
                    } else {
                        let b = ui.button("Rotate key");
                        places.push(("settings:server:rotate".into(), b.rect));
                        if b.clicked() {
                            sp.confirm = true;
                        }
                    }
                });
            });
        if ask_rotate && sp.job.is_none() {
            sp.busy = true;
            let s = sv.clone();
            sp.job = Some(Job::start(
                ctx,
                Target::Named(sv.clone()),
                api::once(
                    vec![Call::post("/api/server/release-key/rotate", Json::obj(vec![]))],
                    move |got| {
                        let r = api::first(&s, &got);
                        let said = r.as_ref().ok().map(|j| {
                            format!(
                                "The release key of {s} is rotated: new releases are signed by {}; {} is kept to verify older ones. It applies to this server.",
                                api::text(j, "fingerprint"),
                                api::text(j, "was")
                            )
                        });
                        (r, said.or(Some(String::new())))
                    },
                ),
            ));
        }
    }
}

/// The certificate this computer saw from `server` when it connected (§6.3), in words.
fn cert_words(server: &str) -> String {
    #[cfg(not(target_arch = "wasm32"))]
    {
        let Some(r) = forge_remote::user_remotes()
            .into_iter()
            .find(|r| r.name == server)
        else {
            return "not known: sign in to the server again".into();
        };
        if r.url.starts_with("ws://") {
            return "None: this computer reaches the server over plain http (this machine or a test only)"
                .into();
        }
        let host = r
            .url
            .split("://")
            .nth(1)
            .and_then(|x| x.split('/').next())
            .map(|h| h.rsplit_once(':').map_or(h, |(a, _)| a))
            .unwrap_or_default()
            .to_string();
        match crate::tls::seen(&host) {
            Some((who, until)) if until < now_s() => {
                format!("issued by {who}, EXPIRED {}", when::local(until))
            }
            Some((who, until)) => format!("issued by {who}, valid until {}", when::local(until)),
            None => "not seen yet: it is read when this app next connects over https".into(),
        }
    }
    #[cfg(target_arch = "wasm32")]
    {
        let _ = server;
        "checked by your browser when it opened this page (a page is not told who issued it)".into()
    }
}

/// How the request for the server's settings came, in words (§6.3: the TLS and proxy check).
fn tls_words(tls: &Json) -> String {
    let (proxy, via, https) = (
        api::yes(tls, "proxy"),
        api::yes(tls, "via_proxy"),
        api::yes(tls, "https"),
    );
    if via && https {
        "Through the proxy, over https: as it should be.".into()
    } else if via {
        "Through the proxy, but not over https: check the proxy's certificate.".into()
    } else if proxy {
        "Not through the proxy: this request reached the server on its own machine.".into()
    } else {
        "No proxy: this server answers this machine only, over plain http.".into()
    }
}

/// A project's settings changed, in words: "new documents' lengths in centimetres".
fn project_words(was: &(String, String, Release), now: &(String, String, Release)) -> Vec<String> {
    let mut out = vec![];
    if was.0 != now.0 {
        out.push(format!(
            "new documents' {}",
            setting_words("units length", &now.0)
        ));
    }
    if was.1 != now.1 {
        out.push(format!("new documents' {}", setting_words("units angle", &now.1)));
    }
    if was.2 != now.2 {
        out.push(match now.2 {
            Release::Admins => "releases by admins only".into(),
            Release::AnyoneEditor => "releases by anyone with editor".into(),
        });
    }
    out
}

/// A setting's change in words: "lengths in inches", "the light theme".
fn setting_words(key: &str, v: &str) -> String {
    let unit = |u: &str| {
        match u {
            "mm" => "millimetres",
            "cm" => "centimetres",
            "m" => "metres",
            "in" => "inches",
            "ft" => "feet",
            "deg" => "degrees",
            "rad" => "radians",
            other => other,
        }
        .to_string()
    };
    let on = |what: &str| format!("{what} {}", if v == "true" { "on" } else { "off" });
    match key {
        "units length" => format!("lengths in {}", unit(v)),
        "units angle" => format!("angles in {}", unit(v)),
        "units decimals" => format!("{v} decimal places"),
        "appearance theme" => format!("the {v} theme"),
        "appearance part_colours" => {
            if v == "pastel" {
                "a pastel colour per part".into()
            } else {
                "parts in neutral grey".into()
            }
        }
        "appearance background" => format!("a {v} background"),
        "appearance scheme" => format!("the {} colour scheme", v.replace('_', " ")),
        "appearance lighting" => format!("{} lighting", v.replace('_', " ")),
        "appearance environment" => format!("the {} environment", v.replace('_', " ")),
        "display visual_style" => format!("the {} visual style", v.replace('_', " ")),
        "display projection" => format!("{v} projection"),
        "display tooltip_delay" => format!("tooltips after {v} s"),
        "display tooltip_long" => format!("longer tooltips after {v} s"),
        "mouse preset" => format!("the {} mouse", v.replace('_', " ")),
        "mouse invert_zoom" => on("inverted zoom"),
        _ => {
            let (_, name) = key.split_once(' ').unwrap_or(("", key));
            let name = name.replace('_', " ");
            match v {
                "true" | "false" => on(&name),
                "" => format!("{name} cleared"),
                _ => format!("{name}: {v}"),
            }
        }
    }
}

/// "Everyone in acme/pump" as said inside a sentence.
fn lower(s: &str) -> String {
    let mut c = s.chars();
    c.next()
        .map_or_else(String::new, |f| f.to_lowercase().chain(c).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_finds_across_scopes_and_hides_server_from_others() {
        let hits = search("release", true, &[]);
        assert!(hits.iter().any(|h| h.scope == Scope::Project));
        assert!(hits.iter().any(|h| h.scope == Scope::Server));
        assert!(
            search("release", false, &[])
                .iter()
                .all(|h| h.scope != Scope::Server)
        );
        assert_eq!(search("units length", false, &[])[0].tab, Some(2));
        assert!(search("", true, &[]).is_empty());
    }

    #[test]
    fn typed_values_say_why_not() {
        assert_eq!(recent_ok(" 20 "), Ok(20));
        assert!(recent_ok("abc").unwrap_err().contains("whole number"));
        assert!(recent_ok("0").is_err() && recent_ok("500").is_err());
        assert!(folder_ok("").is_ok());
        #[cfg(unix)]
        {
            assert!(folder_ok("/").is_ok());
            assert!(
                folder_ok("/no/such/folder/here")
                    .unwrap_err()
                    .contains("no folder")
            );
            assert!(folder_ok("relative").unwrap_err().contains("whole path"));
        }
        assert_eq!(
            size_of(&size_word(Size::Custom(800, 600))),
            Some(Size::Custom(800, 600))
        );
        assert_eq!(size_of("uhd"), Some(Size::Uhd));
        assert_eq!(custom_ok("1600 \u{d7} 1200"), Ok((1600, 1200)));
        assert_eq!(custom_ok(" 800x600px"), Ok((800, 600)));
        assert!(custom_ok("big").unwrap_err().contains("not a size"));
        assert!(custom_ok("9000 x 10").unwrap_err().contains("outside"));
    }
}
