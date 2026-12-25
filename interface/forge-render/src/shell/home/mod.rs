//! Home (research/hosted/HOME.md §2): a tab pinned first in the document strip that fills the
//! window under the title bar with Documents, Account, Organization and Settings. No document
//! open means Home. It is left by opening a file or clicking any document's tab; the documents
//! behind it keep their state, unsaved marks and all.
//!
//! What it keeps between sessions is `settings.toml`'s `[home]` table: the last section, place,
//! folder and view, the added folders and the recent documents.

pub mod account;
pub mod api;
pub mod documents;
pub mod fileops;
pub mod import;
pub mod invite;
pub mod org;
pub mod settings;
pub mod web;
pub mod when;

use super::theme::{self, S1, S2, S3};
use super::{Action, DOCS_H, STATUS_H, Shell, TITLE_H};
use egui::{Align2, Color32, Rect, Sense, Stroke, StrokeKind, pos2, vec2};

/// The nav column's width.
pub const NAV_W: f32 = 200.0;
/// At this width and narrower the nav is a row of chips (UX-LEAD).
pub const NARROW_W: f32 = 850.0;
/// The most recent documents kept.
pub const RECENT_MAX: usize = 50;
/// The side column collapsed to its tab strip, beside Home.
pub const RAIL_W: f32 = 34.0;
/// What `[home]`'s lists are split by (a tab never is in a path a person makes).
const SEP: char = '\t';

/// Home's sections, in the nav's order.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Section {
    #[default]
    Documents,
    Account,
    Org,
    Settings,
}

impl Section {
    pub const ALL: [Section; 4] = [
        Section::Documents,
        Section::Account,
        Section::Org,
        Section::Settings,
    ];

    /// Its place key's last part (`home:nav:KEY`) and its word in `[home] section`.
    pub fn key(self) -> &'static str {
        match self {
            Section::Documents => "documents",
            Section::Account => "account",
            Section::Org => "org",
            Section::Settings => "settings",
        }
    }

    pub fn word(self) -> &'static str {
        match self {
            Section::Documents => "Documents",
            Section::Account => "Account",
            Section::Org => "Organization",
            Section::Settings => "Settings",
        }
    }

    fn icon(self) -> &'static str {
        match self {
            Section::Documents => "folder",
            Section::Account => "lock",
            Section::Org => "relfolder",
            Section::Settings => "gear",
        }
    }

    fn from_key(k: &str) -> Option<Section> {
        Section::ALL.into_iter().find(|s| s.key() == k)
    }
}

/// A server in the user's remotes.toml, as the "where" row shows it.
#[derive(Clone, Debug, PartialEq)]
pub struct Server {
    pub name: String,
    /// Its web address (`https://forge.example.com`).
    pub web: String,
    pub signed_in: bool,
    /// The project folders it serves (what a fresh sign-in keeps it for).
    pub projects: Vec<String>,
}

/// The servers this computer knows (none in a page: its session is the page's own).
pub fn servers() -> Vec<Server> {
    #[cfg(not(target_arch = "wasm32"))]
    {
        forge_remote::user_remotes()
            .into_iter()
            .map(|r| Server {
                signed_in: r.signed_in(),
                web: r.web(),
                name: r.name,
                projects: r.projects,
            })
            .collect()
    }
    // in a page: the server it was told of (`?sync=`), signed in by its cookie
    #[cfg(target_arch = "wasm32")]
    {
        web::with(|w| {
            w.servers
                .iter()
                .map(|(name, base, signed_in)| Server {
                    name: name.clone(),
                    web: base.clone(),
                    signed_in: *signed_in,
                    projects: vec![],
                })
                .collect()
        })
    }
}

/// A server's answer to "an admin here?": (somewhere, of the site), None when it did not say.
type AdminAnswer = Option<(bool, bool)>;

/// Home's own state: an app's, not a document's.
#[derive(Default)]
pub struct Home {
    /// Shown though documents are open (its tab, File › Home, the key).
    pub shown: bool,
    pub section: Section,
    pub docs: documents::Docs,
    pub account: account::Account,
    /// remotes.toml's servers: read when Home comes up and after a sign-in or sign out, never
    /// each frame.
    pub servers: Option<Vec<Server>>,
    /// Drawn narrow last frame (≤ `NARROW_W`): the nav as chips.
    pub narrow: bool,
    /// Home was up last frame; the status line of the side not shown (a document's while Home
    /// is up, Home's own while a document is), swapped back when it is shown again.
    pub was_on: bool,
    pub other_status: String,
    /// A frame has been drawn: `was_on` holds where the last one was.
    pub started: bool,
    /// `[home]` read from the settings once.
    loaded: bool,
    /// `[home]` as last written: written again only when it changed.
    kept: Vec<(String, String)>,
    /// The page's hand-ins seen (in a page).
    web_seen: u64,
    pub org: org::Org,
    pub settings: settings::Page,
    /// An invite being accepted: its page in place of the section.
    pub invite: Option<invite::Accept>,
    /// The signed-in servers where the person is an admin somewhere (Organization's), and a site
    /// owner or admin (Settings › Server's), as each one's `/api/info` says.
    pub admins: Vec<String>,
    pub site_admins: Vec<String>,
    /// Each signed-in server was asked (again once its list is read again).
    pub admin_asked: bool,
    admin_jobs: Vec<(String, api::Job<AdminAnswer>)>,
    /// The most recent documents kept (`[home] recent_max`; 0: [`RECENT_MAX`]).
    pub recent_max: usize,
    /// The side column, while Home is up: open on a tab (else collapsed to its tab strip).
    pub side_open: bool,
    /// The Agent tab was chosen for Home with nothing open, not by a person: a document opened
    /// next shows its Model.
    pub agent_auto: bool,
    /// The side tab last frame Home drew (a change opens the column).
    pub(crate) tab_seen: Option<super::agent::SideTab>,
    /// Settings was asked for (`prefs.open`) and Home is showing it; where Home was before.
    pub settings_seen: bool,
    settings_back: Option<(bool, Section)>,
}

impl Home {
    /// Home brought up: what it lists is looked at again (off the UI thread).
    pub fn show(&mut self) {
        self.shown = true;
        self.servers = None;
        self.docs.rescan();
    }

    /// Someone with an admin role somewhere (a site admin or owner, or an admin grant on any
    /// scope) sees Organization: each signed-in server's `/api/info` says (`me.role`, `shares`).
    pub fn admin_somewhere(&self) -> bool {
        !self.admins.is_empty()
    }

    /// `server` is being asked (its first answer since Home read its servers not yet in).
    pub fn checking(&self, server: &str) -> bool {
        self.admin_jobs.iter().any(|(n, _)| n == server)
    }

    /// The servers are still being asked whether the person is an admin there.
    pub fn admin_pending(&self) -> bool {
        !self.admin_asked || !self.admin_jobs.is_empty()
    }

    /// The most recent documents kept.
    pub fn recent_cap(&self) -> usize {
        if self.recent_max == 0 {
            RECENT_MAX
        } else {
            self.recent_max
        }
    }

    fn sections(&self) -> Vec<Section> {
        Section::ALL
            .into_iter()
            .filter(|s| *s != Section::Org || self.admin_somewhere())
            .collect()
    }
}

/// A count and its noun, plural-aware: "1 file", "3 files".
pub fn count(n: usize, one: &str, many: &str) -> String {
    format!("{} {}", grouped(n as u64), if n == 1 { one } else { many })
}

/// A number with thin-space thousands: "12 345".
pub fn grouped(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (k, c) in s.chars().enumerate() {
        if k > 0 && (s.len() - k).is_multiple_of(3) {
            out.push('\u{2009}');
        }
        out.push(c);
    }
    out
}

/// Seconds since 1970, now.
pub fn now_s() -> u64 {
    #[cfg(not(target_arch = "wasm32"))]
    {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs())
    }
    #[cfg(target_arch = "wasm32")]
    {
        (js_sys::Date::now() / 1000.0) as u64
    }
}

/// How long ago `t` was (both seconds since 1970), in words: "just now", "5 minutes ago",
/// "2 hours ago", "3 days ago", else the date ("12 Nov 2026").
pub fn ago(now: u64, t: u64) -> String {
    let d = now.saturating_sub(t);
    if d < 60 {
        return "just now".into();
    }
    if d < 3600 {
        return format!("{} ago", count((d / 60) as usize, "minute", "minutes"));
    }
    if d < 86_400 {
        return format!("{} ago", count((d / 3600) as usize, "hour", "hours"));
    }
    if d < 30 * 86_400 {
        return format!("{} ago", count((d / 86_400) as usize, "day", "days"));
    }
    date(t)
}

/// A day as "12 Nov 2026" (Hinnant's civil-from-days).
pub fn date(t: u64) -> String {
    let z = (t / 86_400) as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    format!("{d} {} {y}", MONTHS[(m - 1) as usize])
}

/// A size with its unit: "1 byte", "640 bytes", "12.5 KB", "3.1 MB", "200 MB", "1 GB".
pub fn size(n: u64) -> String {
    let one = |v: f64, unit: &str| {
        if v >= 100.0 || v.fract() == 0.0 {
            format!("{v:.0} {unit}")
        } else {
            format!("{v:.1} {unit}")
        }
    };
    if n < 1024 {
        count(n as usize, "byte", "bytes")
    } else if n < 1 << 20 {
        one(n as f64 / 1024.0, "KB")
    } else if n < 1 << 30 {
        one(n as f64 / f64::from(1u32 << 20), "MB")
    } else {
        one(n as f64 / f64::from(1u32 << 30), "GB")
    }
}

impl Shell {
    /// Home fills the window: asked for, or nothing is open.
    pub fn home_active(&self) -> bool {
        self.home.shown
            || (self.doc_tabs.is_empty()
                && self.fg.is_none()
                && self.drawing.is_none()
                && self.dwgdoc.is_none()
                && self.pcb.is_none()
                && self.electronics.is_none()
                && self.cam.is_none()
                && self.machine.is_none())
    }

    /// A document was opened (or saved where asked): first in Recent, which keeps 50.
    pub fn home_opened(&mut self, path: &str) {
        self.home_read();
        let p = documents::absolute(path);
        let r = &mut self.home.docs.recent;
        r.retain(|q| *q != p);
        r.insert(0, p);
        let cap = self.home.recent_cap();
        let r = &mut self.home.docs.recent;
        r.truncate(cap);
        if self.home.docs.place == documents::Place::Recent {
            self.home.docs.rescan();
        }
        self.home_keep();
    }

    /// `[home]` read from the settings, once.
    fn home_read(&mut self) {
        if self.home.loaded {
            return;
        }
        self.home.loaded = true;
        let x = &self.settings.extra;
        let get = |k: &str| x.get("home", k).unwrap_or("").to_string();
        let list = |k: &str| -> Vec<String> {
            get(k)
                .split(SEP)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .collect()
        };
        let h = &mut self.home;
        h.recent_max = get("recent_max").parse().unwrap_or(0);
        h.section = Section::from_key(&get("section")).unwrap_or_default();
        if h.section == Section::Org && !h.admin_somewhere() || h.section == Section::Settings {
            h.section = Section::Documents;
        }
        let d = &mut h.docs;
        d.grid = get("view") == "grid";
        d.folders = list("folders");
        // in a page, its project's files (kept in this browser, or the folder `forgecad web`
        // serves) are a place of their own
        if cfg!(target_arch = "wasm32") && !d.folders.iter().any(|f| f == "/project") {
            d.folders.insert(0, "/project".into());
        }
        d.recent = list("recent");
        let cap = if h.recent_max == 0 {
            RECENT_MAX
        } else {
            h.recent_max
        };
        let d = &mut h.docs;
        d.recent.truncate(cap);
        let place = get("place");
        d.place = match place.strip_prefix("folder:") {
            Some(f) if d.folders.iter().any(|x| x == f) => documents::Place::Folder(f.to_string()),
            _ => documents::Place::Recent,
        };
        let dir = get("folder");
        d.dir = match &d.place {
            documents::Place::Folder(root) if !dir.is_empty() && documents::inside(&dir, root) => Some(dir),
            documents::Place::Folder(root) => Some(root.clone()),
            _ => None,
        };
        d.rescan();
    }

    /// `[home]` written to the settings when it changed (they are saved as any setting is).
    fn home_keep(&mut self) {
        let h = &self.home;
        let d = &h.docs;
        let join = |v: &[String]| v.join(&SEP.to_string());
        let place = match &d.place {
            documents::Place::Folder(f) => format!("folder:{f}"),
            _ => "recent".into(),
        };
        let now: Vec<(String, String)> = vec![
            ("section".into(), h.section.key().into()),
            ("place".into(), place),
            ("folder".into(), d.dir.clone().unwrap_or_default()),
            ("view".into(), if d.grid { "grid" } else { "list" }.into()),
            ("folders".into(), join(&d.folders)),
            ("recent".into(), join(&d.recent)),
        ]
        .into_iter()
        .chain((h.recent_max > 0).then(|| ("recent_max".to_string(), h.recent_max.to_string())))
        .collect();
        if now == self.home.kept {
            return;
        }
        let x = &mut self.settings.extra;
        x.entries.retain(|e| e.0 != "home");
        for (k, v) in &now {
            x.set("home", k, v.clone());
        }
        self.home.kept = now;
    }

    /// Home, filling the window under the title bar: the nav (or its chips), the section, the
    /// document strip and status bar; the menus, Settings and Sign in over them.
    pub(super) fn home_ui(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let t = self.theme;
        let s = ctx.content_rect();
        self.home_read();
        // in a page, what its script handed in (the server it signed in to) since: read again
        let news = web::news();
        if news != self.home.web_seen {
            self.home.web_seen = news;
            self.home.servers = None;
        }
        if self.home.servers.is_none() {
            self.home.servers = Some(servers());
            self.home.admin_asked = false;
        }
        self.home_admins(&ctx);
        // a document behind Home keeps its view's size; with none yet, the view's place as the
        // model's layout has it, so the first part opens at its size
        if self.view_rect.width() < 2.0 {
            let top = TITLE_H + super::TABS_H + super::RIBBON_H;
            let bottom = s.height() - DOCS_H - STATUS_H;
            self.view_rect = Rect::from_min_max(pos2(self.side_w() + 1.0, top), pos2(s.width(), bottom));
        }
        // the view behind takes no pointer
        self.view_blocks.push(s);
        // the agent's dictation key, as over a document: what is said lands in its box
        self.voice_keys(&ctx);
        self.home_keys(&ctx);
        let bottom = s.height() - DOCS_H - STATUS_H;
        self.home.narrow = s.width() <= NARROW_W;
        // the side column (Browser, Agent, Versions) stays at Home's left: the agent is the
        // app's, not a document's, and an empty project is chatted into its first part from
        // there. It starts collapsed to its tab strip, and a tab opens it (UX lead, H2). A
        // phone-wide window has room for Home only.
        // the side tab changed by anything else (the agent asking for Versions, a script): the
        // column opens on it
        let tab = self.agent.tab;
        if self.home.tab_seen.is_some_and(|t| t != tab) {
            self.home.side_open = true;
            self.home.agent_auto = false;
        }
        self.home.tab_seen = Some(tab);
        let side_w = if self.home.narrow {
            0.0
        } else if self.home.side_open {
            self.side_w()
        } else {
            RAIL_W
        };
        let side = Rect::from_min_max(pos2(0.0, TITLE_H), pos2(side_w, bottom));
        let left = if side_w > 0.0 { side_w + 1.0 } else { 0.0 };
        let area = Rect::from_min_max(pos2(left, TITLE_H), pos2(s.width(), bottom));
        ui.painter().rect_filled(area, 0.0, t.bg);
        self.title_bar(ui, s.width());
        if side_w > 0.0 && self.home.side_open {
            self.side(ui, side);
            self.side_splitter(ui, side, s.width());
            self.side_fold(ui, side);
        } else if side_w > 0.0 {
            self.side_rail(ui, side);
        }
        let body = if self.home.narrow {
            let chips = self.home_chips(ui, area);
            Rect::from_min_max(pos2(area.left(), chips), area.max)
        } else {
            let nav = Rect::from_min_size(area.min, vec2(NAV_W, area.height()));
            self.home_nav(ui, nav);
            Rect::from_min_max(pos2(nav.right() + 1.0, area.top()), area.max)
        };
        if self.home.invite.is_some() {
            self.invite_ui(ui, body);
        } else {
            match self.home.section {
                Section::Account => self.account_ui(ui, body),
                Section::Org if self.home.admin_somewhere() => self.org_ui(ui, body),
                Section::Settings => self.settings_ui(ui, body),
                _ => self.documents_ui(ui, body),
            }
        }
        self.docs_and_status(ui, s, bottom);
        self.menus(&ctx);
        self.docs_confirm(&ctx);
        self.signin_window(&ctx);
        // the agent's markup over Home too: what is marked is what is seen
        self.markup_ui(ui);
        self.home_keep();
    }

    /// Home's keys: Esc closes a confirmation or a menu and is otherwise nothing; the shortcuts
    /// that make sense here (Open, Save, Home) run; the rest wait for a document.
    fn home_keys(&mut self, ctx: &egui::Context) {
        if self.prefs.capture.is_some() {
            // Settings is taking a key for a command: it gets it
            self.shortcuts(ctx);
            return;
        }
        // the side column's agent: its windows and its running turn take Esc first, as over a
        // document
        if ctx.input(|i| i.key_pressed(egui::Key::Escape))
            && (self.markup_escape(ctx) || self.agent.takes_escape(ctx))
        {
            return;
        }
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            let consume = if self.file_menu {
                self.file_menu = false;
                true
            } else if self.home.docs.confirm.is_some() || self.home.docs.new_folder.is_some() {
                self.home.docs.confirm = None;
                self.home.docs.new_folder = None;
                true
            } else if self.home.docs.new_menu || self.home.docs.places_open {
                self.home.docs.new_menu = false;
                self.home.docs.places_open = false;
                true
            } else if self.home.org.confirm_team.is_some() || self.home.settings.server.confirm {
                // a confirmation on Organization or Settings: closed, nothing done
                self.home.org.confirm_team = None;
                self.home.settings.server.confirm = false;
                true
            } else if self.import_escape() {
                // File > Import's dialog over Home: as its ×
                true
            } else {
                // the Sign in window closes itself; nothing else does anything
                self.signin.is_none()
            };
            if consume {
                ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
            }
        }
        if ctx.egui_wants_keyboard_input() {
            return;
        }
        let keys: Vec<(egui::Key, egui::Modifiers)> = ctx.input(|i| {
            i.events
                .iter()
                .filter_map(|e| match e {
                    egui::Event::Key {
                        key,
                        pressed: true,
                        repeat: false,
                        modifiers,
                        ..
                    } => Some((*key, *modifiers)),
                    _ => None,
                })
                .collect()
        });
        use super::settings::KeyCmd;
        for (key, m) in keys {
            let Some(id) = self.settings.keys.command_for(&self.prefs.cmds, key, m) else {
                continue;
            };
            if let Some(c @ (KeyCmd::Open | KeyCmd::Save | KeyCmd::HomePage)) = KeyCmd::from_id(&id) {
                self.out.push(Action::Key(c));
            }
        }
    }

    /// The nav column: the "where" row, then the sections.
    fn home_nav(&mut self, ui: &mut egui::Ui, r: Rect) {
        let t = self.theme;
        let p = ui.painter().clone();
        p.rect_filled(r, 0.0, t.surface);
        p.vline(r.right(), r.y_range(), Stroke::new(1.0, t.line));
        let mut y = r.top() + S2;
        y = self.where_row(
            ui,
            Rect::from_min_max(pos2(r.left() + S2, y), pos2(r.right() - S2, r.bottom())),
        );
        y += S2;
        p.hline(r.left() + S2..=r.right() - S2, y, Stroke::new(1.0, t.line));
        y += S2;
        for sec in self.home.sections() {
            let row = Rect::from_min_size(pos2(r.left() + S1, y), vec2(r.width() - 2.0 * S1, 32.0));
            let on = self.home.section == sec && self.home.invite.is_none();
            if self.nav_button(ui, row, sec, on) {
                self.home_go(sec);
            }
            y += 34.0;
        }
    }

    /// A section chosen (the nav, a chip, a page's `?home=`).
    pub fn home_go(&mut self, sec: Section) {
        self.home.invite = None;
        if sec == Section::Settings {
            // the page Manage › Settings opens too: `prefs.open` while it is shown
            self.prefs.open = true;
            self.home.settings_seen = true;
            self.home.settings_back = None;
        }
        if sec == Section::Account && self.home.section != Section::Account {
            self.home.account.reload();
        }
        if sec == Section::Org && self.home.section != Section::Org {
            self.home.org.reload();
        }
        if sec != self.home.section {
            // the last word was about the other section
            self.status.clear();
        }
        self.home.section = sec;
    }

    fn nav_button(&mut self, ui: &mut egui::Ui, r: Rect, sec: Section, on: bool) -> bool {
        let t = self.theme;
        let name = format!("home:nav:{}", sec.key());
        let resp = ui.interact(r, ui.scope_id().with(&name), Sense::click());
        resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Tab, true, on, sec.word()));
        let p = ui.painter();
        let fill = if on {
            t.on
        } else if resp.hovered() {
            t.hover
        } else {
            Color32::TRANSPARENT
        };
        p.rect_filled(r, theme::R1, fill);
        if resp.has_focus() {
            p.rect_stroke(r, theme::R1, Stroke::new(2.0, t.focus), StrokeKind::Inside);
        }
        let ink = if on { t.on_ink } else { t.ink };
        super::icons::draw(
            p,
            pos2(r.left() + S2, r.center().y - 8.0),
            16.0,
            sec.icon(),
            1.5,
            ink,
        );
        p.text(
            pos2(r.left() + S2 + 16.0 + S2, r.center().y),
            Align2::LEFT_CENTER,
            sec.word(),
            theme::body(),
            ink,
        );
        self.note(name, r);
        resp.clicked()
    }

    /// The "where" row: each server this computer knows with a dot (green: signed in), or Sign
    /// in. Returns the y under it.
    fn where_row(&mut self, ui: &mut egui::Ui, r: Rect) -> f32 {
        let t = self.theme;
        let p = ui.painter().clone();
        let servers = self.home.servers.clone().unwrap_or_default();
        let mut y = r.top();
        p.text(
            pos2(r.left(), y),
            Align2::LEFT_TOP,
            "Where",
            theme::caption(),
            t.ink2,
        );
        y += 18.0;
        let top = y;
        let mut asks: Vec<(String, bool)> = vec![];
        if servers.is_empty() {
            p.text(
                pos2(r.left(), y + 2.0),
                Align2::LEFT_TOP,
                if cfg!(target_arch = "wasm32") {
                    "This browser only"
                } else {
                    "This computer only"
                },
                theme::small(),
                t.ink,
            );
            y += 20.0;
            let b = Rect::from_min_size(pos2(r.left(), y), vec2(88.0, theme::CONTROL_H));
            let resp = ui.put(b, egui::Button::new("Sign in"));
            let resp = resp
                .on_hover_text("Sign in to a ForgeCAD server to see its documents and your account there");
            self.note("home:where:signin", b);
            if resp.clicked() {
                asks.push((String::new(), false));
            }
            y += theme::CONTROL_H;
        }
        for sv in &servers {
            let row = Rect::from_min_size(pos2(r.left(), y), vec2(r.width(), 26.0));
            let dot = pos2(row.left() + 6.0, row.center().y);
            // a dot of 10 px and a word beside it: never colour alone. Offline (its last listing
            // could not reach it) wins over signed in: a green dot there would say it works
            let offline = sv.signed_in && self.home.docs.unreachable.contains(&sv.name);
            // grey only while its answer is awaited
            let checking = sv.signed_in && self.home.checking(&sv.name);
            let (colour, state) = if offline {
                (t.warn, "Offline")
            } else if checking {
                (t.ink2, "Checking\u{2026}")
            } else if sv.signed_in {
                (t.success, "Signed in")
            } else {
                (t.ink2, "Signed out")
            };
            p.circle_filled(dot, 5.0, colour);
            let g = ui.fonts_mut(|f| f.layout_no_wrap(sv.name.clone(), theme::small(), t.ink));
            p.galley(
                pos2(row.left() + 16.0, row.center().y - g.size().y * 0.5),
                g,
                t.ink,
            );
            if sv.signed_in {
                let resp = ui.interact(row, ui.scope_id().with(("where", &sv.name)), Sense::click());
                resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &sv.name));
                let resp = resp.on_hover_text(format!("{}: {state} at {}", sv.name, sv.web));
                // the word in the dot's colour too: the state reads at a glance
                p.text(
                    row.right_center(),
                    Align2::RIGHT_CENTER,
                    state,
                    theme::caption(),
                    if checking { t.ink2 } else { colour },
                );
                self.note(format!("home:where:{}", sv.name), row);
                if offline {
                    self.note(format!("home:where:offline:{}", sv.name), row);
                }
                if resp.clicked() {
                    asks.push((sv.name.clone(), true));
                }
            } else {
                let b = Rect::from_min_size(pos2(row.right() - 64.0, row.top()), vec2(64.0, 24.0));
                let resp = ui
                    .put(b, egui::Button::new("Sign in"))
                    .on_hover_text(format!("{}: {state}. Sign in to use it here", sv.name));
                self.note(format!("home:where:signin:{}", sv.name), b);
                if resp.clicked() {
                    asks.push((sv.name.clone(), false));
                }
            }
            y += 28.0;
        }
        self.note(
            "home:where",
            Rect::from_min_max(pos2(r.left(), top), pos2(r.right(), y)),
        );
        for (name, signed_in) in asks {
            if signed_in {
                self.home.account.server = Some(name);
                self.home.account.reload();
                self.home.section = Section::Account;
            } else {
                self.home_sign_in(&name);
            }
        }
        y
    }

    /// The Sign in window for a server Home lists (or a new one): the same form a served part
    /// asks with (`signin.rs`).
    pub(super) fn home_sign_in(&mut self, name: &str) {
        // in a page: the server's own sign-in page (its cookie is this page's session)
        if cfg!(target_arch = "wasm32") {
            let base = web::base_of(name).unwrap_or_default();
            crate::plat::open_url(&format!("{base}/"));
            self.status = format!(
                "Sign in on {}'s page, then come back here.",
                if name.is_empty() { "the server" } else { name }
            );
            return;
        }
        let sv = self
            .home
            .servers
            .iter()
            .flatten()
            .find(|s| s.name == name)
            .cloned();
        self.signin = Some(super::signin::SignInForm {
            remote: name.to_string(),
            project: sv
                .as_ref()
                .and_then(|s| s.projects.first())
                .map(std::path::PathBuf::from)
                .unwrap_or_default(),
            server: sv.map(|s| s.web).unwrap_or_default(),
            ..Default::default()
        });
    }

    /// In a page: what its address asked of Home (`?home=org`, an invite's link), taken at the
    /// next frame whatever is open: Home comes up there.
    pub(super) fn home_page_asks(&mut self) {
        if web::with(|w| w.go.is_none() && w.invite.is_none()) {
            return;
        }
        // what was kept is read first, so it doesn't overwrite what was asked
        self.home_read();
        if let Some(go) = web::with(|w| w.go.take())
            && let Some(sec) = Section::from_key(&go)
        {
            self.home.show();
            self.home_go(sec);
        }
        if let Some((base, code)) = web::with(|w| w.invite.take())
            .and_then(|c| c.split_once('\n').map(|(a, b)| (a.to_string(), b.to_string())))
        {
            self.home.show();
            self.home.invite = Some(invite::Accept {
                server: base,
                code,
                ..Default::default()
            });
        }
    }

    /// Each signed-in server asked (off the UI thread) whether the person is an admin there
    /// (`/api/info`: `me.role`, `shares`): Organization and Settings › Server follow.
    fn home_admins(&mut self, ctx: &egui::Context) {
        let h = &mut self.home;
        if !h.admin_asked {
            h.admin_asked = true;
            h.admin_jobs.clear();
            let signed: Vec<String> = h
                .servers
                .iter()
                .flatten()
                .filter(|s| s.signed_in)
                .map(|s| s.name.clone())
                .collect();
            h.admins.retain(|a| signed.contains(a));
            h.site_admins.retain(|a| signed.contains(a));
            for name in signed {
                let job = api::Job::start(
                    ctx,
                    api::Target::Named(name.clone()),
                    api::once(vec![api::Call::get("/api/info")], |got: Vec<api::Got>| {
                        let j = match got.first() {
                            Some(Ok((200, b))) => forge_agent::json::Json::parse(b).ok()?,
                            _ => return None,
                        };
                        let role = j.get("me").map(|m| api::text(m, "role")).unwrap_or_default();
                        let site = role == "admin" || role == "owner";
                        Some((site || api::yes(&j, "shares"), site))
                    }),
                );
                h.admin_jobs.push((name, job));
            }
        }
        let mut done = vec![];
        for (k, (name, job)) in h.admin_jobs.iter_mut().enumerate() {
            if let Some(r) = job.poll() {
                done.push(k);
                h.admins.retain(|a| a != name);
                h.site_admins.retain(|a| a != name);
                if let Some((admin, site)) = r {
                    if admin {
                        h.admins.push(name.clone());
                    }
                    if site {
                        h.site_admins.push(name.clone());
                    }
                }
            }
        }
        for k in done.into_iter().rev() {
            h.admin_jobs.remove(k);
        }
        if !h.admin_jobs.is_empty() {
            ctx.request_repaint_after(std::time::Duration::from_millis(50));
        }
        // Organization asked for but not (or no longer) an admin anywhere: Documents. (In a page
        // the server is told of after the first frames: until then Organization waits, drawn
        // as Documents.)
        if h.section == Section::Org
            && !h.admin_somewhere()
            && h.admin_jobs.is_empty()
            && (!cfg!(target_arch = "wasm32") || h.servers.as_ref().is_some_and(|s| !s.is_empty()))
        {
            h.section = Section::Documents;
        }
    }

    /// `prefs.open` (Manage › Settings, the agent, a script) and Home › Settings kept as one: set,
    /// Home shows Settings; Settings left (another section, a document's tab), it is unset; unset
    /// while shown, Home goes back to where it was. Before the frame is drawn.
    pub(super) fn settings_route(&mut self) {
        let on_page =
            self.home_active() && self.home.section == Section::Settings && self.home.invite.is_none();
        let h = &mut self.home;
        if self.prefs.open && !h.settings_seen {
            if !on_page {
                h.settings_back = Some((h.shown, h.section));
                h.shown = true;
                h.section = Section::Settings;
                h.invite = None;
            }
            h.settings_seen = true;
            h.settings.scope = settings::Scope::App;
        } else if !self.prefs.open && h.settings_seen {
            h.settings_seen = false;
            if on_page && let Some((shown, sec)) = h.settings_back.take() {
                h.shown = shown;
                h.section = sec;
            }
        } else if self.prefs.open && !on_page {
            self.prefs.open = false;
            self.prefs.capture = None;
            h.settings_seen = false;
            h.settings_back = None;
        }
    }

    /// The side column collapsed to its tab strip: Model, Agent and Versions down a rail; a tab
    /// opens the column on it.
    fn side_rail(&mut self, ui: &mut egui::Ui, side: Rect) {
        use super::agent::SideTab;
        let t = self.theme;
        let p = ui.painter().clone();
        p.rect_filled(side, 0.0, t.raised);
        p.vline(side.right(), side.y_range(), Stroke::new(1.0, t.line));
        let mut y = side.top() + S1;
        for (tab, word) in [
            (SideTab::Model, "Model"),
            (SideTab::Agent, "Agent"),
            (SideTab::Versions, "Versions"),
        ] {
            let g = ui.fonts_mut(|f| f.layout_no_wrap(word.to_string(), theme::small(), t.ink));
            let r = Rect::from_min_size(
                pos2(side.left() + 2.0, y),
                vec2(side.width() - 4.0, g.size().x + 2.0 * S3),
            );
            y = r.bottom() + 2.0;
            let resp = ui.interact(r, ui.scope_id().with(("side-rail", word)), Sense::click());
            resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Tab, true, false, word));
            let resp = resp.on_hover_text(format!("Open the side column on {word}"));
            if resp.hovered() {
                p.rect_filled(r, theme::R1, t.hover);
            }
            let ink = if resp.hovered() { t.ink } else { t.ink2 };
            // the word up the rail, read from the bottom
            let at = pos2(r.center().x - g.size().y * 0.5, r.bottom() - S3);
            p.add(egui::epaint::TextShape::new(at, g, ink).with_angle(-std::f32::consts::FRAC_PI_2));
            if tab == SideTab::Agent && self.agent.waiting().is_some() {
                p.circle_filled(pos2(r.right() - 6.0, r.top() + 6.0), 5.0, t.warn);
            } else if tab == SideTab::Agent && self.agent.running {
                p.circle_filled(pos2(r.right() - 6.0, r.top() + 6.0), 5.0, t.focus);
            }
            self.note(format!("side:tab:{word}"), r);
            if resp.clicked() {
                if tab == SideTab::Versions && self.agent.tab != tab {
                    self.versions.out.push(super::versions::VersionsAct::Load);
                }
                self.agent.tab = tab;
                self.home.side_open = true;
                self.home.agent_auto = false;
            }
        }
        self.note("side:rail", side);
        self.view_blocks.push(side);
    }

    /// The open side column's fold, at its strip's right: back to the rail.
    fn side_fold(&mut self, ui: &mut egui::Ui, side: Rect) {
        let t = self.theme;
        let x = if self.agent.tab == super::agent::SideTab::Agent {
            side.right() - 58.0
        } else {
            side.right() - 30.0
        };
        let r = Rect::from_min_size(pos2(x, side.top() + 3.0), vec2(24.0, 24.0));
        let resp = ui
            .interact(r, ui.scope_id().with("side-fold"), Sense::click())
            .on_hover_text("Fold the side column to its tabs");
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Fold"));
        let p = ui.painter();
        if resp.hovered() {
            p.rect_filled(r, 4.0, t.hover);
        }
        let ink = if resp.hovered() { t.ink } else { t.ink2 };
        let c = r.center();
        for dx in [-3.0, 2.0] {
            p.line_segment(
                [pos2(c.x + dx + 3.0, c.y - 5.0), pos2(c.x + dx - 2.0, c.y)],
                Stroke::new(1.5, ink),
            );
            p.line_segment(
                [pos2(c.x + dx - 2.0, c.y), pos2(c.x + dx + 3.0, c.y + 5.0)],
                Stroke::new(1.5, ink),
            );
        }
        self.note("side:fold", r);
        if resp.clicked() {
            self.home.side_open = false;
        }
    }

    /// Narrow: the sections as chips across the top. Returns the y under them.
    fn home_chips(&mut self, ui: &mut egui::Ui, area: Rect) -> f32 {
        let t = self.theme;
        let p = ui.painter().clone();
        let h = 40.0;
        let bar = Rect::from_min_size(area.min, vec2(area.width(), h));
        p.rect_filled(bar, 0.0, t.surface);
        p.hline(bar.x_range(), bar.bottom(), Stroke::new(1.0, t.line));
        let mut x = bar.left() + S2;
        for sec in self.home.sections() {
            let g = ui.fonts_mut(|f| f.layout_no_wrap(sec.word().to_string(), theme::small(), t.ink));
            let r = Rect::from_min_size(pos2(x, bar.top() + 7.0), vec2(g.size().x + 2.0 * S3, 26.0));
            let on = self.home.section == sec && self.home.invite.is_none();
            let name = format!("home:nav:{}", sec.key());
            let resp = ui.interact(r, ui.scope_id().with(&name), Sense::click());
            resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Tab, true, on, sec.word()));
            let fill = if on {
                t.on
            } else if resp.hovered() {
                t.hover
            } else {
                t.raised
            };
            p.rect_filled(r, 13.0, fill);
            p.rect_stroke(r, 13.0, Stroke::new(1.0, t.line), StrokeKind::Inside);
            p.text(
                r.center(),
                Align2::CENTER_CENTER,
                sec.word(),
                theme::small(),
                if on { t.on_ink } else { t.ink },
            );
            self.note(name, r);
            if resp.clicked() {
                self.home_go(sec);
            }
            x = r.right() + S2;
        }
        // the where row's gist, last: the first server's state, or Sign in
        let servers = self.home.servers.clone().unwrap_or_default();
        let (word, signed) = match servers.iter().find(|s| s.signed_in).or(servers.first()) {
            Some(s) if s.signed_in => (s.name.clone(), Some(s.name.clone())),
            Some(s) => (format!("Sign in to {}", s.name), None),
            None => ("Sign in".to_string(), None),
        };
        let g = ui.fonts_mut(|f| f.layout_no_wrap(word.clone(), theme::small(), t.ink));
        let w = g.size().x + 2.0 * S3 + 14.0;
        let r = Rect::from_min_size(
            pos2((bar.right() - S2 - w).max(x), bar.top() + 7.0),
            vec2(w, 26.0),
        );
        let resp = ui.interact(r, ui.scope_id().with("home-where-chip"), Sense::click());
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &word));
        p.rect_filled(r, 13.0, if resp.hovered() { t.hover } else { t.raised });
        p.rect_stroke(r, 13.0, Stroke::new(1.0, t.line), StrokeKind::Inside);
        p.circle_filled(
            pos2(r.left() + S3, r.center().y),
            5.0,
            match &signed {
                Some(n) if !self.home.checking(n) => t.success,
                _ => t.ink2,
            },
        );
        p.galley(
            pos2(r.left() + S3 + 10.0, r.center().y - g.size().y * 0.5),
            g,
            t.ink,
        );
        self.note("home:where", r);
        if resp.clicked() {
            match signed {
                Some(name) => {
                    self.home.account.server = Some(name);
                    self.home.account.reload();
                    self.home.section = Section::Account;
                }
                None => {
                    let name = servers.first().map(|s| s.name.clone()).unwrap_or_default();
                    self.home_sign_in(&name);
                }
            }
        }
        bar.bottom() + 1.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_have_units_and_plurals() {
        assert_eq!(count(1, "file", "files"), "1 file");
        assert_eq!(count(2, "file", "files"), "2 files");
        assert_eq!(grouped(12345), "12\u{2009}345");
        assert_eq!(size(1), "1 byte");
        assert_eq!(size(640), "640 bytes");
        assert_eq!(size(2048), "2 KB");
        assert_eq!(size(2560), "2.5 KB");
        assert_eq!(size(200 << 20), "200 MB");
        assert_eq!(size(1 << 30), "1 GB");
        assert_eq!(ago(1000, 990), "just now");
        assert_eq!(ago(10_000, 10_000 - 120), "2 minutes ago");
        assert_eq!(ago(100_000, 100_000 - 3600), "1 hour ago");
        assert_eq!(date(0), "1 Jan 1970");
        assert_eq!(date(1_795_000_000), "18 Nov 2026");
    }
}
