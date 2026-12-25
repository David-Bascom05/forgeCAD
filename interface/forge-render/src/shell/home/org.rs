//! Home › Organization (research/hosted/HOME.md §5): for a server where the person is an admin,
//! its members, invites, teams, sharing (the folder tree with grants and restrictions), who can
//! see a path and why, and the audit log. Every request is the server's existing API (api.rs), on
//! the desktop with the token kept for the server and in a page with its session cookie; the
//! server checks each change, and every refusal is worded by the app. What an account may not
//! do is shown off, with its reason.
//!
//! The same page is the server's web console: `/console/` serves the app's web build and opens it
//! here (`?home=org`).

use super::super::Shell;
use super::super::theme::{self, S1, S2, S3};
use super::api::{self, Call, Flow, Got, Job, Target};
use super::{ago, count, now_s, when};
use egui::{Color32, Rect, RichText, Stroke, vec2};
use forge_agent::json::Json;

/// The page's parts, in the strip's order.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tab {
    #[default]
    Members,
    Invites,
    Teams,
    Sharing,
    Why,
    Audit,
}

impl Tab {
    pub const ALL: [Tab; 6] = [
        Tab::Members,
        Tab::Invites,
        Tab::Teams,
        Tab::Sharing,
        Tab::Why,
        Tab::Audit,
    ];

    /// Its place key's last part (`org:tab:KEY`).
    pub fn key(self) -> &'static str {
        match self {
            Tab::Members => "members",
            Tab::Invites => "invites",
            Tab::Teams => "teams",
            Tab::Sharing => "sharing",
            Tab::Why => "why",
            Tab::Audit => "audit",
        }
    }

    pub fn word(self) -> &'static str {
        match self {
            Tab::Members => "Members",
            Tab::Invites => "Invites",
            Tab::Teams => "Teams",
            Tab::Sharing => "Sharing",
            Tab::Why => "Permissions",
            Tab::Audit => "Audit log",
        }
    }
}

/// The site roles, as the server words them.
pub const SITE_ROLES: [&str; 3] = ["member", "admin", "owner"];
/// The roles a grant gives.
pub const ROLES: [&str; 4] = ["viewer", "commenter", "editor", "admin"];

fn rank(role: &str) -> usize {
    ROLES.iter().position(|r| *r == role).map_or(0, |k| k + 1)
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Member {
    pub name: String,
    pub role: String,
    pub disabled: bool,
    pub has_password: bool,
    pub teams: Vec<String>,
    /// The last sign-in the audit log has, if it shows one.
    pub last_signin: Option<u64>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Invite {
    pub id: u64,
    pub name: String,
    pub role: String,
    pub teams: Vec<String>,
    pub grants: Vec<(String, String)>,
    pub by: String,
    pub expires: u64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Team {
    pub id: u64,
    pub name: String,
    pub members: Vec<u64>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Grant {
    pub id: u64,
    pub scope: String,
    /// "account" or "team".
    pub kind: String,
    pub who: u64,
    pub role: String,
}

/// The sharing model as an admin reads it (`GET /api/sharing`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Model {
    pub teams: Vec<Team>,
    pub grants: Vec<Grant>,
    pub restricted: Vec<String>,
    pub accounts: Vec<(u64, String)>,
}

/// `scope` reaches `path`.
pub fn contains(scope: &str, path: &str) -> bool {
    scope.is_empty() || path == scope || path.starts_with(&format!("{scope}/"))
}

impl Model {
    /// The innermost restricted folder holding `path` (the server's `Model::fence`).
    pub fn fence(&self, path: &str) -> Option<&str> {
        self.restricted
            .iter()
            .filter(|r| contains(r, path))
            .max_by_key(|r| r.len())
            .map(String::as_str)
    }

    pub fn account(&self, id: u64) -> String {
        self.accounts
            .iter()
            .find(|a| a.0 == id)
            .map_or_else(|| format!("account {id}"), |a| a.1.clone())
    }

    pub fn id_of(&self, name: &str) -> Option<u64> {
        self.accounts.iter().find(|a| a.1 == name).map(|a| a.0)
    }

    pub fn team(&self, id: u64) -> String {
        self.teams
            .iter()
            .find(|t| t.id == id)
            .map_or_else(|| format!("team {id}"), |t| t.name.clone())
    }

    /// Whom a grant gives to, in words: "bo", "team buyers".
    pub fn who(&self, g: &Grant) -> String {
        if g.kind == "team" {
            format!("team {}", self.team(g.who))
        } else {
            self.account(g.who)
        }
    }

    /// `me`'s role at `path` from the model (as the server's `Model::role`), for showing or
    /// hiding controls only: the server decides.
    pub fn role_of(&self, me: Option<u64>, path: &str) -> Option<&'static str> {
        let me = me?;
        let fence = self.fence(path);
        self.grants
            .iter()
            .filter(|g| contains(&g.scope, path) && fence.is_none_or(|f| contains(f, &g.scope)))
            .filter(|g| {
                if g.kind == "account" {
                    g.who == me
                } else {
                    self.teams
                        .iter()
                        .any(|t| t.id == g.who && t.members.contains(&me))
                }
            })
            .map(|g| rank(&g.role))
            .max()
            .filter(|r| *r > 0)
            .map(|r| ROLES[r - 1])
    }
}

/// An audit record.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Record {
    pub seq: u64,
    pub at: u64,
    pub actor: String,
    pub action: String,
    pub target: String,
    pub detail: String,
}

/// Who can see a path and why (`GET /api/why`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Why {
    pub path: String,
    pub restricted_at: Option<String>,
    /// (name, effective role, the reasons in words)
    pub people: Vec<(String, String, Vec<String>)>,
    /// The grants the restriction cuts: (who, role, made at).
    pub cut: Vec<(String, String, String)>,
}

/// What the server answered to the page's load: each part, or why it is not shown.
#[derive(Clone, Debug)]
pub struct Data {
    pub me: String,
    pub role: String,
    pub members: Result<Vec<Member>, String>,
    pub invites: Result<Vec<Invite>, String>,
    pub model: Result<Model, String>,
    pub files: Vec<String>,
    pub audit: Result<(bool, Vec<Record>), String>,
}

/// What the page asks of the server.
#[derive(Clone, Debug, PartialEq)]
pub enum Ask {
    Load,
    /// A change: the call, and what to say when it is done.
    Do {
        call: Call,
        said: String,
    },
    Invite {
        body: String,
        name: String,
    },
    AddMember {
        name: String,
        role: String,
    },
    ResetCode {
        name: String,
    },
    Why {
        path: String,
    },
}

/// Shown once, until Done: a secret the server will not show again.
#[derive(Clone, Debug, PartialEq)]
pub enum Shown {
    Invite {
        name: String,
        link: String,
        code: String,
        expires: u64,
    },
    Code {
        name: String,
        code: String,
    },
}

#[derive(Clone, Debug)]
pub enum Reply {
    Loaded(Box<Data>),
    Done { said: String, shown: Option<Shown> },
    Why(Why),
    Failed(String),
}

fn strs(j: &Json, k: &str) -> Vec<String> {
    api::list(j, k)
        .iter()
        .filter_map(|x| x.str().map(str::to_string))
        .collect()
}

/// The sharing model's JSON.
pub fn model_of(j: &Json) -> Model {
    Model {
        teams: api::list(j, "teams")
            .iter()
            .map(|t| Team {
                id: api::num(t, "id"),
                name: api::text(t, "name"),
                members: api::list(t, "members")
                    .iter()
                    .filter_map(|m| m.num().map(|v| v as u64))
                    .collect(),
            })
            .collect(),
        grants: api::list(j, "grants")
            .iter()
            .map(|g| Grant {
                id: api::num(g, "id"),
                scope: api::text(g, "scope"),
                kind: api::text(g, "kind"),
                who: api::num(g, "who"),
                role: api::text(g, "role"),
            })
            .collect(),
        restricted: strs(j, "restricted"),
        accounts: api::list(j, "accounts")
            .iter()
            .map(|a| (api::num(a, "id"), api::text(a, "name")))
            .collect(),
    }
}

/// A reason of `/api/why` in words.
pub fn reason(b: &Json) -> String {
    let role = api::text(b, "role");
    if api::yes(b, "site") {
        return "the account is a site owner or admin: admin everywhere".into();
    }
    let at = shown_scope(&api::text(b, "scope"));
    match b.get("team").and_then(Json::str) {
        Some(t) => format!("the team {t} was granted {role} at {at}"),
        None => format!("the account was granted {role} at {at}"),
    }
}

/// An audit record in words (what was done, and the rest of its detail), its times local with
/// the zone. Every action the server writes (forge-server's `audit(..)` calls) has its words;
/// one it adds later reads as its code.
pub fn audit_words(r: &Record, m: Option<&Model>) -> (String, String) {
    let (t, d) = (r.target.as_str(), r.detail.as_str());
    let team = |id: &str| -> String {
        id.parse::<u64>()
            .ok()
            .and_then(|i| m.map(|m| m.team(i)))
            .unwrap_or_else(|| format!("team {id}"))
    };
    // the detail's first word and the rest ("editor bo", "4 cy")
    let (first, rest) = d.split_once(' ').unwrap_or((d, ""));
    let s = |x: &str| x.to_string();
    match r.action.as_str() {
        "signin" => (s("Signed in"), d.replace("password ", "with a password, from ")),
        "signin-failed" => (format!("Sign-in refused for {t}"), format!("from {d}")),
        "display" => (s("Changed their display name"), format!("to \u{201c}{d}\u{201d}")),
        "account-add" => (format!("Added {t} as {}", article(d)), String::new()),
        "account-reset" => (format!("Made a reset code for {t}"), String::new()),
        "account-disable" => (format!("Disabled {t}"), s("their sessions ended")),
        "account-enable" => (format!("Enabled {t}"), String::new()),
        "account-role" => (format!("Set {t}'s role to {d}"), String::new()),
        "token-mint" => (
            format!("Made a device token for {t}"),
            format!("\u{201c}{d}\u{201d}"),
        ),
        "token-revoke" => (
            format!("Revoked a device token of {t}"),
            format!("\u{201c}{d}\u{201d}"),
        ),
        "invite-add" => (format!("Invited {t}"), times(&format!("gives {d}"))),
        "invite-revoke" => (format!("Revoked the invite for {t}"), String::new()),
        "invite-accept" => (format!("Joined by invite as {t}"), times(d)),
        "release-key-rotate" => (s("Rotated the release key"), format!("now {t}; {d}")),
        "project-settings" => (format!("Changed the settings of {t}"), d.to_string()),
        "files-new-folder" => (format!("Made the folder {t}/"), String::new()),
        "files-copy" => (format!("Copied to {t}"), d.to_string()),
        "files-remove" => (format!("Deleted {t}"), d.to_string()),
        "files-write" => (format!("Added files at {t}"), d.to_string()),
        "grant" => (
            format!("Granted {first} at {} to {rest}", shown_scope(t)),
            String::new(),
        ),
        "revoke" => (
            format!("Revoked a grant at {}", shown_scope(t)),
            format!("grant {d}"),
        ),
        "restrict" => (
            format!("Restricted {d}/"),
            s("grants made above it no longer reach in"),
        ),
        "unrestrict" => (format!("Lifted the restriction on {d}/"), String::new()),
        "team-add" => (format!("Made the team {d}"), String::new()),
        "team-join" => (format!("Added {rest} to {}", team(first)), String::new()),
        "team-leave" => (format!("Took {rest} out of {}", team(first)), String::new()),
        "team-remove" => (format!("Removed {}", team(d)), s("and its grants")),
        _ => (format!("{} {t}", r.action), d.to_string()),
    }
}

/// A detail's times ("expires 1796772585") in local time with the zone.
pub fn times(d: &str) -> String {
    let mut out = vec![];
    let mut words = d.split(' ').peekable();
    while let Some(w) = words.next() {
        out.push(w.to_string());
        if matches!(w.trim_end_matches(':'), "expires" | "expired" | "at" | "until")
            && let Some(n) = words.peek()
            && let Some(secs) = n
                .trim_end_matches([';', ','])
                .parse::<f64>()
                .ok()
                .filter(|v| *v > 1e9)
        {
            let tail = if n.ends_with(';') || n.ends_with(',') {
                &n[n.len() - 1..]
            } else {
                ""
            };
            out.push(format!("{}{tail}", when::local(secs as u64)));
            words.next();
        }
    }
    out.join(" ")
}

fn why_of(j: &Json) -> Why {
    Why {
        path: api::text(j, "path"),
        restricted_at: j.get("restricted_at").and_then(Json::str).map(str::to_string),
        people: api::list(j, "people")
            .iter()
            .map(|p| {
                (
                    api::text(p, "name"),
                    api::text(p, "role"),
                    api::list(p, "because").iter().map(reason).collect(),
                )
            })
            .collect(),
        cut: api::list(j, "cut")
            .iter()
            .map(|c| {
                let who = if api::text(c, "kind") == "team" {
                    format!("team {}", api::text(c, "name"))
                } else {
                    api::text(c, "name")
                };
                (who, api::text(c, "role"), api::text(c, "scope"))
            })
            .collect(),
    }
}

/// The page's request to `server`, as a flow.
pub fn flow(server: &str, ask: Ask) -> Flow<Reply> {
    let sv = server.to_string();
    match ask {
        Ask::Load => api::once(
            vec![
                Call::get("/api/me"),
                Call::get("/api/accounts"),
                Call::get("/api/invites"),
                Call::get("/api/sharing"),
                Call::get("/api/files"),
                Call::get("/api/audit"),
            ],
            move |got| loaded(&sv, &got),
        ),
        Ask::Do { call, said } => api::once(vec![call], move |got| match api::first(&sv, &got) {
            Ok(_) => Reply::Done { said, shown: None },
            Err(e) => Reply::Failed(e),
        }),
        Ask::Invite { body, name } => api::once(
            vec![Call {
                method: "POST",
                path: "/api/invites".into(),
                body: Some(body),
            }],
            move |got| match api::first(&sv, &got) {
                Ok(j) => Reply::Done {
                    said: format!("An invite for {name} was made on {sv}."),
                    shown: Some(Shown::Invite {
                        name,
                        link: api::text(&j, "link"),
                        code: api::text(&j, "code"),
                        expires: api::num(&j, "expires"),
                    }),
                },
                Err(e) => Reply::Failed(e),
            },
        ),
        Ask::AddMember { name, role } => api::once(
            vec![Call::post(
                "/api/accounts",
                Json::obj(vec![
                    ("name", name.as_str().into()),
                    ("role", role.as_str().into()),
                ]),
            )],
            move |got| match api::first(&sv, &got) {
                Ok(j) => Reply::Done {
                    said: format!("{name} was added to {sv} as a {role}."),
                    shown: Some(Shown::Code {
                        name,
                        code: api::text(&j, "code"),
                    }),
                },
                Err(e) => Reply::Failed(e),
            },
        ),
        Ask::ResetCode { name } => api::once(
            vec![Call::post(
                format!("/api/accounts/{}/reset", api::q(&name)),
                Json::obj(vec![]),
            )],
            move |got| match api::first(&sv, &got) {
                Ok(j) => Reply::Done {
                    said: format!("A reset code for {name} was made."),
                    shown: Some(Shown::Code {
                        name,
                        code: api::text(&j, "code"),
                    }),
                },
                Err(e) => Reply::Failed(e),
            },
        ),
        Ask::Why { path } => api::once(
            vec![Call::get(format!("/api/why?path={}", api::q(&path)))],
            move |got| match api::first(&sv, &got) {
                Ok(j) => Reply::Why(why_of(&j)),
                Err(e) => Reply::Failed(e),
            },
        ),
    }
}

fn part<T>(server: &str, got: Option<&Got>, what: &str, f: impl FnOnce(&Json) -> T) -> Result<T, String> {
    match got {
        Some(Ok((403, _))) => Err(format!("Only an owner or admin of {server} sees its {what}.")),
        Some(Ok((404, body))) if body.contains("sharing is off") => Err(format!(
            "Sharing is off on {server}: there are no {what} to show."
        )),
        Some(g) => api::json(server, g).map(|j| f(&j)),
        None => Err(format!("{server} sent no {what}.")),
    }
}

fn loaded(server: &str, got: &[Got]) -> Reply {
    let me = match got.first().map(|g| api::json(server, g)) {
        Some(Ok(j)) => j,
        Some(Err(e)) => return Reply::Failed(e),
        None => return Reply::Failed(format!("{server} sent no answer. Try again.")),
    };
    let model = part(server, got.get(3), "sharing", model_of);
    let audit = part(server, got.get(5), "audit log", |j| {
        let mut rs: Vec<Record> = api::list(j, "records")
            .iter()
            .map(|r| Record {
                seq: api::num(r, "seq"),
                at: api::num(r, "at"),
                actor: api::text(r, "actor"),
                action: api::text(r, "action"),
                target: api::text(r, "target"),
                detail: api::text(r, "detail"),
            })
            .collect();
        rs.sort_by_key(|r| std::cmp::Reverse(r.seq));
        (api::yes(j, "chain_ok"), rs)
    });
    let members = part(server, got.get(1), "members", |j| {
        api::list(j, "accounts")
            .iter()
            .map(|a| {
                let name = api::text(a, "name");
                let id = model.as_ref().ok().and_then(|m| m.id_of(&name));
                Member {
                    teams: model
                        .as_ref()
                        .map(|m| {
                            m.teams
                                .iter()
                                .filter(|t| id.is_some_and(|i| t.members.contains(&i)))
                                .map(|t| t.name.clone())
                                .collect()
                        })
                        .unwrap_or_default(),
                    last_signin: audit.as_ref().ok().and_then(|(_, rs)| {
                        rs.iter()
                            .filter(|r| r.action == "signin" && r.target == name)
                            .map(|r| r.at)
                            .max()
                    }),
                    role: api::text(a, "role"),
                    disabled: api::yes(a, "disabled"),
                    has_password: api::yes(a, "has_password"),
                    name,
                }
            })
            .collect()
    });
    let invites = part(server, got.get(2), "invites", |j| {
        api::list(j, "invites")
            .iter()
            .map(|i| Invite {
                id: api::num(i, "id"),
                name: api::text(i, "name"),
                role: api::text(i, "role"),
                teams: strs(i, "teams"),
                grants: api::list(i, "grants")
                    .iter()
                    .map(|g| (api::text(g, "scope"), api::text(g, "role")))
                    .collect(),
                by: api::text(i, "by"),
                expires: api::num(i, "expires"),
            })
            .collect()
    });
    let files = part(server, got.get(4), "documents", |j| {
        api::list(j, "files")
            .iter()
            .map(|f| api::text(f, "path"))
            .collect::<Vec<_>>()
    })
    .unwrap_or_default();
    Reply::Loaded(Box::new(Data {
        me: api::text(&me, "name"),
        role: api::text(&me, "role"),
        members,
        invites,
        model,
        files,
        audit,
    }))
}

/// The folders under the served root, from its documents, the grants and the restrictions:
/// "" (the whole server) first, then each in order.
pub fn folders(files: &[String], m: Option<&Model>) -> Vec<String> {
    let mut out: Vec<String> = vec![String::new()];
    let mut add = |p: &str| {
        let parts: Vec<&str> = p.split('/').filter(|s| !s.is_empty()).collect();
        for k in 1..=parts.len() {
            let f = parts[..k].join("/");
            if !out.contains(&f) {
                out.push(f);
            }
        }
    };
    for f in files {
        if let Some((dir, _)) = f.rsplit_once('/') {
            add(dir);
        }
    }
    if let Some(m) = m {
        for s in m.grants.iter().map(|g| &g.scope).chain(&m.restricted) {
            if !s.ends_with(".fg") {
                add(s);
            }
        }
    }
    out.sort();
    out
}

/// The invite form, as it is filled.
#[derive(Clone, Debug)]
pub struct InviteForm {
    pub name: String,
    pub role: usize,
    pub teams: Vec<String>,
    pub grants: Vec<(String, String)>,
    /// The grant being added: its folder and role.
    pub folder: String,
    pub grant_role: usize,
    /// 0: 1 day, 1: 7 days, 2: 30 days.
    pub days: usize,
}

pub const DAYS: [(u64, &str); 3] = [(1, "1 day"), (7, "7 days"), (30, "30 days")];

impl Default for InviteForm {
    /// The server's own default life: 7 days.
    fn default() -> InviteForm {
        InviteForm {
            name: String::new(),
            role: 0,
            teams: vec![],
            grants: vec![],
            folder: String::new(),
            grant_role: 0,
            days: 1,
        }
    }
}

/// The audit log's filters.
#[derive(Clone, Debug, Default)]
pub struct AuditFilter {
    pub who: String,
    pub what: String,
    /// 0: any time, 1: the last day, 2: 7 days, 3: 30 days.
    pub when: usize,
}

pub const WHEN: [(u64, &str); 4] = [(0, "Any time"), (1, "Last day"), (7, "7 days"), (30, "30 days")];

impl AuditFilter {
    pub fn keeps(&self, r: &Record, now: u64) -> bool {
        let has = |hay: &str, needle: &str| hay.to_lowercase().contains(&needle.trim().to_lowercase());
        (self.who.trim().is_empty() || has(&r.actor, &self.who))
            && (self.what.trim().is_empty()
                || has(&r.action, &self.what)
                || has(&r.target, &self.what)
                || has(&r.detail, &self.what))
            && (self.when == 0 || r.at + WHEN[self.when.min(3)].0 * 86_400 >= now)
    }
}

#[derive(Default)]
pub struct Org {
    /// The server shown (remotes.toml's name); None: the first where the person is an admin.
    pub server: Option<String>,
    pub tab: Tab,
    pub data: Option<Data>,
    pub loaded: bool,
    pub busy: bool,
    pub error: Option<String>,
    pub said: Option<String>,
    /// A secret shown once.
    pub shown: Option<Shown>,
    pub invite: InviteForm,
    pub add_name: String,
    pub add_role: usize,
    pub team_name: String,
    /// Each team's add field.
    pub team_add: Vec<(String, String)>,
    /// A team whose removal is being confirmed.
    pub confirm_team: Option<String>,
    /// Sharing: the folder chosen, and the grant being made there.
    pub folder: String,
    pub grant_team: bool,
    pub grant_name: String,
    pub grant_role: usize,
    /// Permissions: the path and person asked about, and the answer.
    pub why_path: String,
    pub why_who: String,
    pub why: Option<Why>,
    pub filter: AuditFilter,
    want_load: bool,
    next: Vec<Ask>,
    job: Option<Job<Reply>>,
}

impl Org {
    pub fn reload(&mut self) {
        self.want_load = true;
    }

    /// The account's own id in the sharing model.
    pub fn my_id(&self) -> Option<u64> {
        let d = self.data.as_ref()?;
        d.model.as_ref().ok()?.id_of(&d.me)
    }

    pub fn site_admin(&self) -> bool {
        self.data
            .as_ref()
            .is_some_and(|d| d.role == "admin" || d.role == "owner")
    }

    pub fn owner(&self) -> bool {
        self.data.as_ref().is_some_and(|d| d.role == "owner")
    }

    /// An admin at `path` (a site owner or admin everywhere).
    pub fn admin_at(&self, path: &str) -> bool {
        self.site_admin()
            || self.data.as_ref().is_some_and(|d| {
                d.model
                    .as_ref()
                    .is_ok_and(|m| m.role_of(m.id_of(&d.me), path) == Some("admin"))
            })
    }
}

/// The scope a folder is shown as.
pub fn shown_scope(s: &str) -> String {
    if s.is_empty() {
        "the whole server".into()
    } else {
        format!("{s}/")
    }
}

/// A button whose rect is named; off with its reason on hover.
fn button(
    ui: &mut egui::Ui,
    places: &mut Vec<(String, Rect)>,
    key: String,
    text: &str,
    off: Option<&str>,
) -> bool {
    let b = ui.add_enabled(off.is_none(), egui::Button::new(text));
    let b = match off {
        Some(w) => b.on_disabled_hover_text(w),
        None => b,
    };
    places.push((key, b.rect));
    b.clicked()
}

fn primary(
    ui: &mut egui::Ui,
    t: &theme::Theme,
    places: &mut Vec<(String, Rect)>,
    key: String,
    text: &str,
    off: Option<&str>,
) -> bool {
    let b = ui.add_enabled(
        off.is_none(),
        egui::Button::new(RichText::new(text).color(Color32::WHITE)).fill(t.accent),
    );
    let b = match off {
        Some(w) => b.on_disabled_hover_text(w),
        None => b,
    };
    places.push((key, b.rect));
    b.clicked()
}

/// Chips, one of which is on; which was clicked. `off(k)`: chip k's reason it can't be chosen.
fn chips(
    ui: &mut egui::Ui,
    places: &mut Vec<(String, Rect)>,
    key: &str,
    items: &[&str],
    on: usize,
    off: &dyn Fn(usize) -> Option<String>,
) -> Option<usize> {
    let mut hit = None;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = S1;
        for (k, w) in items.iter().enumerate() {
            let why = off(k);
            let b = ui.add_enabled(why.is_none(), egui::Button::new(*w).selected(k == on));
            let b = match &why {
                Some(w) => b.on_disabled_hover_text(w),
                None => b,
            };
            places.push((format!("{key}:{}", w.to_lowercase().replace(' ', "_")), b.rect));
            if b.clicked() {
                hit = Some(k);
            }
        }
    });
    hit
}

fn edit(
    ui: &mut egui::Ui,
    places: &mut Vec<(String, Rect)>,
    key: String,
    v: &mut String,
    hint: &str,
    w: f32,
) {
    let r = ui.add(egui::TextEdit::singleline(v).hint_text(hint).desired_width(w));
    places.push((key, r.rect));
}

fn head(ui: &mut egui::Ui, t: &theme::Theme, s: &str) {
    ui.add_space(S3);
    ui.label(RichText::new(s).font(theme::title()).color(t.ink));
    ui.separator();
}

fn small(ui: &mut egui::Ui, t: &theme::Theme, s: &str) {
    ui.label(RichText::new(s).font(theme::small()).color(t.ink2));
}

/// The once-shown secret's box: the value, Copy, what it does and when it ends, Done.
fn secret(ui: &mut egui::Ui, t: &theme::Theme, places: &mut Vec<(String, Rect)>, shown: &Shown) -> bool {
    let (title, value, notes) = match shown {
        Shown::Invite {
            name,
            link,
            code,
            expires,
        } => (
            format!("Invite for {name}"),
            if link.is_empty() {
                code.clone()
            } else {
                link.clone()
            },
            vec![
                format!(
                    "Send it to {name} by your own channel: opening it sets their password and makes their account."
                ),
                when::expires(*expires),
            ],
        ),
        Shown::Code { name, code } => (
            format!("Reset code for {name}"),
            code.clone(),
            vec![format!(
                "Hand it to {name}: with it they set their password on the server's sign-in page. It works for 1 hour."
            )],
        ),
    };
    let mut done = false;
    egui::Frame::new()
        .fill(t.raised)
        .stroke(Stroke::new(1.0, t.accent))
        .corner_radius(theme::R1)
        .inner_margin(S2)
        .show(ui, |ui| {
            ui.label(RichText::new(&title).strong());
            let mut v = value.clone();
            let f = ui.add(
                egui::TextEdit::singleline(&mut v)
                    .font(theme::code())
                    .desired_width(f32::INFINITY),
            );
            places.push(("org:secret:value".into(), f.rect));
            for n in &notes {
                let l = ui.label(RichText::new(n).font(theme::small()).color(t.ink2));
                if n.starts_with("Expires") {
                    places.push(("org:secret:expires".into(), l.rect));
                }
            }
            ui.label(RichText::new("You won't see it again: copy it now.").color(t.warn));
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = S2;
                if button(ui, places, "org:secret:copy".into(), "Copy", None) {
                    ui.ctx().copy_text(value.clone());
                }
                done = button(ui, places, "org:secret:done".into(), "Done", None);
            });
        });
    done
}

impl Shell {
    /// The servers where this person is an admin somewhere (Organization's).
    pub fn org_servers(&self) -> Vec<String> {
        self.home
            .servers
            .iter()
            .flatten()
            .filter(|s| s.signed_in && self.home.admins.contains(&s.name))
            .map(|s| s.name.clone())
            .collect()
    }

    fn org_server(&self) -> Option<String> {
        let all = self.org_servers();
        let chosen = self.home.org.server.as_ref();
        all.iter().find(|s| Some(*s) == chosen).or(all.first()).cloned()
    }

    fn org_send(&mut self, ctx: &egui::Context, server: &str, ask: Ask) {
        let o = &mut self.home.org;
        if o.job.is_some() {
            if ask != Ask::Load {
                o.next.push(ask);
            }
            return;
        }
        o.busy = true;
        if ask != Ask::Load {
            o.error = None;
            o.said = None;
        }
        if matches!(ask, Ask::Why { .. }) {
            o.why = None;
        }
        o.job = Some(Job::start(
            ctx,
            Target::Named(server.to_string()),
            flow(server, ask),
        ));
    }

    fn org_poll(&mut self, ctx: &egui::Context, server: &str) {
        let o = &mut self.home.org;
        if let Some(j) = &mut o.job {
            match j.poll() {
                Some(r) => {
                    o.job = None;
                    o.busy = false;
                    match r {
                        Reply::Loaded(d) => {
                            o.data = Some(*d);
                            o.loaded = true;
                        }
                        Reply::Done { said, shown } => {
                            o.said = Some(said);
                            if shown.is_some() {
                                o.shown = shown;
                            }
                            o.want_load = true;
                        }
                        Reply::Why(w) => o.why = Some(w),
                        Reply::Failed(e) => {
                            o.error = Some(e);
                            o.loaded = o.data.is_some();
                        }
                    }
                }
                None => ctx.request_repaint_after(std::time::Duration::from_millis(30)),
            }
        }
        let o = &mut self.home.org;
        if o.job.is_none() && !o.next.is_empty() {
            let n = o.next.remove(0);
            self.org_send(ctx, server, n);
            return;
        }
        let o = &mut self.home.org;
        if o.job.is_none() && (o.want_load || (!o.loaded && o.error.is_none())) {
            o.want_load = false;
            self.org_send(ctx, server, Ask::Load);
        }
    }

    /// The Organization page.
    pub(super) fn org_ui(&mut self, ui: &mut egui::Ui, r: Rect) {
        let ctx = ui.ctx().clone();
        let t = self.theme;
        let mut child = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(r.shrink2(vec2(S3 + S2, S3)))
                .layout(egui::Layout::top_down(egui::Align::Min)),
        );
        let ui = &mut child;
        let Some(sv) = self.org_server() else {
            let mut places = vec![];
            crate::shell::ux::empty_state(
                ui,
                &t,
                "No organization to manage here",
                "Organization is for an owner or admin of a server you're signed in to.",
                &[],
                &mut places,
            );
            self.places.extend(places);
            return;
        };
        self.org_poll(&ctx, &sv);
        let servers = self.org_servers();
        let mut ask: Option<Ask> = None;
        let mut places: Vec<(String, Rect)> = vec![];
        let mut pick: Option<String> = None;
        let narrow = ui.available_width() < 640.0;
        // the head: the server, the strip of parts, what was said
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(format!("Organization on {sv}"))
                    .font(theme::heading())
                    .color(t.ink),
            );
            if self.home.org.busy {
                ui.add(egui::Spinner::new().size(14.0).color(t.ink2));
            }
            ui.add_space(S2);
            let b = ui.add_enabled(!self.home.org.busy, egui::Button::new("Refresh"));
            places.push(("org:refresh".into(), b.rect));
            if b.clicked() {
                self.home.org.reload();
            }
        });
        if servers.len() > 1 {
            ui.horizontal_wrapped(|ui| {
                for n in &servers {
                    let b = ui.add(egui::Button::new(n.as_str()).selected(*n == sv));
                    places.push((format!("org:server:{n}"), b.rect));
                    if b.clicked() {
                        pick = Some(n.clone());
                    }
                }
            });
        }
        ui.add_space(S1);
        let tabs: Vec<&str> = Tab::ALL.iter().map(|t| t.word()).collect();
        let on = Tab::ALL.iter().position(|x| *x == self.home.org.tab).unwrap_or(0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = S1;
            for (k, w) in tabs.iter().enumerate() {
                let tab = Tab::ALL[k];
                let b = ui.add(egui::Button::new(*w).selected(k == on));
                b.widget_info(|| egui::WidgetInfo::selected(egui::Role::Tab, true, k == on, *w));
                places.push((format!("org:tab:{}", tab.key()), b.rect));
                if b.clicked() {
                    self.home.org.tab = tab;
                }
            }
        });
        {
            let o = &self.home.org;
            if let Some(e) = &o.error {
                ui.label(RichText::new(e).color(t.error));
            }
            if let Some(s) = &o.said {
                let l = ui.label(RichText::new(s).color(t.success));
                places.push(("org:said".into(), l.rect));
            }
        }
        if self.home.org.shown.is_some() {
            let shown = self.home.org.shown.clone().unwrap();
            if secret(ui, &t, &mut places, &shown) {
                self.home.org.shown = None;
            }
        }
        let mut clip = Rect::EVERYTHING;
        // what the scroll area draws is named only where it can be seen
        let scrolled = places.len();
        if self.home.org.data.is_none() {
            if self.home.org.busy {
                crate::shell::ux::loading(ui, &t, &format!("Asking {sv} for its organization"));
            }
        } else {
            let tab = self.home.org.tab;
            egui::ScrollArea::vertical()
                .id_salt(("home-org", tab.key()))
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    // long rows wrap at any width (a 480 px window too)
                    ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Wrap);
                    ui.set_max_width(ui.available_width().min(1100.0));
                    ui.spacing_mut().item_spacing = vec2(S2, S2);
                    clip = ui.clip_rect();
                    let now = now_s();
                    match tab {
                        Tab::Members => members(ui, &t, &mut self.home.org, &sv, now, &mut places, &mut ask),
                        Tab::Invites => invites(ui, &t, &mut self.home.org, &sv, &mut places, &mut ask),
                        Tab::Teams => teams(ui, &t, &mut self.home.org, &mut places, &mut ask),
                        Tab::Sharing => sharing(ui, &t, &mut self.home.org, narrow, &mut places, &mut ask),
                        Tab::Why => why(ui, &t, &mut self.home.org, &sv, &mut places, &mut ask),
                        Tab::Audit => audit(ui, &t, &mut self.home.org, now, &mut places),
                    }
                    ui.add_space(S3);
                });
        }
        let inner = places.split_off(scrolled);
        self.places.extend(places);
        self.places.extend(
            inner
                .into_iter()
                .filter(|p| p.1.intersects(clip))
                .map(|(n, r)| (n, r.intersect(clip))),
        );
        if let Some(n) = pick {
            let o = &mut self.home.org;
            o.server = Some(n);
            o.data = None;
            o.loaded = false;
            o.reload();
        }
        if let Some(a) = ask {
            self.org_send(&ctx, &sv, a);
        }
    }
}

fn members(
    ui: &mut egui::Ui,
    t: &theme::Theme,
    o: &mut Org,
    sv: &str,
    now: u64,
    places: &mut Vec<(String, Rect)>,
    ask: &mut Option<Ask>,
) {
    let owner = o.owner();
    let site_admin = o.site_admin();
    let me = o.data.as_ref().map(|d| d.me.clone()).unwrap_or_default();
    let list = match o.data.as_ref().map(|d| &d.members) {
        Some(Ok(l)) => l.clone(),
        Some(Err(e)) => {
            small(ui, t, e);
            small(
                ui,
                t,
                "You can still invite people into the folders you administer (Invites).",
            );
            return;
        }
        None => return,
    };
    small(
        ui,
        t,
        &format!(
            "{} on {sv}. A disabled account cannot sign in; its documents and history stay.",
            count(list.len(), "member", "members")
        ),
    );
    let owners = list.iter().filter(|m| m.role == "owner" && !m.disabled).count();
    for m in &list {
        egui::Frame::new()
            .stroke(Stroke::new(1.0, t.line))
            .corner_radius(theme::R1)
            .inner_margin(S2)
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = S2;
                    let n = ui.label(RichText::new(&m.name).strong());
                    places.push((format!("org:member:{}", m.name), n.rect));
                    if m.name == me {
                        ui.label(RichText::new("you").color(t.accent));
                    }
                    let teams = if m.teams.is_empty() {
                        "no teams".to_string()
                    } else {
                        format!("teams {}", m.teams.join(", "))
                    };
                    let seen = m.last_signin.map_or("no sign-in in the log".to_string(), |s| {
                        format!("signed in {}", ago(now, s))
                    });
                    ui.label(RichText::new(format!("{teams} \u{b7} {seen}")).color(t.ink2))
                        .on_hover_text(match m.last_signin {
                            Some(s) => format!("Last sign-in {}", when::local(s)),
                            None => "The audit log has no sign-in for this account".into(),
                        });
                });
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = S2;
                    small(ui, t, "Role");
                    let at = SITE_ROLES.iter().position(|r| *r == m.role).unwrap_or(0);
                    let off = |k: usize| -> Option<String> {
                        if m.name == me {
                            Some("Your own role is changed by another owner".into())
                        } else if !site_admin {
                            Some("Only an owner or admin changes a role".into())
                        } else if !owner && (k > 0 || at > 0) {
                            Some("Only an owner makes or unmakes an owner or admin".into())
                        } else if at == 2 && k < 2 && owners <= 1 {
                            Some("The last owner stays an owner".into())
                        } else {
                            None
                        }
                    };
                    if let Some(k) = chips(
                        ui,
                        places,
                        &format!("org:member:role:{}", m.name),
                        &SITE_ROLES,
                        at,
                        &off,
                    ) && k != at
                    {
                        *ask = Some(Ask::Do {
                            call: Call::post(
                                format!("/api/accounts/{}/role", api::q(&m.name)),
                                Json::obj(vec![("role", SITE_ROLES[k].into())]),
                            ),
                            said: format!("{} is now {} on {sv}.", m.name, article(SITE_ROLES[k])),
                        });
                    }
                    let mut on = !m.disabled;
                    let off = if m.name == me {
                        Some("You can't disable yourself")
                    } else if m.role == "owner" && !owner {
                        Some("An owner is changed by an owner only")
                    } else if m.role == "owner" && !m.disabled && owners <= 1 {
                        Some("The last owner is never disabled")
                    } else {
                        None
                    };
                    let c = ui.add_enabled(off.is_none(), egui::Checkbox::new(&mut on, "Enabled"));
                    let c = match off {
                        Some(w) => c.on_disabled_hover_text(w),
                        None => c.on_hover_text("A disabled account cannot sign in"),
                    };
                    places.push((format!("org:member:enabled:{}", m.name), c.rect));
                    if c.changed() {
                        *ask = Some(Ask::Do {
                            call: Call::post(
                                format!("/api/accounts/{}/disabled", api::q(&m.name)),
                                Json::obj(vec![("disabled", (!on).into())]),
                            ),
                            said: if on {
                                format!("{} is enabled: they can sign in again.", m.name)
                            } else {
                                format!("{} is disabled: their sessions ended.", m.name)
                            },
                        });
                    }
                    let off =
                        (m.role == "owner" && !owner).then_some("An owner's password is reset by an owner");
                    if button(
                        ui,
                        places,
                        format!("org:member:reset:{}", m.name),
                        "Make a reset code",
                        off,
                    ) {
                        *ask = Some(Ask::ResetCode { name: m.name.clone() });
                    }
                });
            });
    }
    head(ui, t, "Add a member");
    small(
        ui,
        t,
        "The account is made at once, with a reset code to hand over. To let someone choose their own name and password, invite them instead.",
    );
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = S2;
        edit(
            ui,
            places,
            "org:add:name".into(),
            &mut o.add_name,
            "their name, e.g. cy",
            180.0,
        );
        let off = |k: usize| (k > 0 && !owner).then(|| "Only an owner adds an owner or admin".to_string());
        if let Some(k) = chips(ui, places, "org:add:role", &SITE_ROLES, o.add_role, &off) {
            o.add_role = k;
        }
        let off = if o.add_name.trim().is_empty() {
            Some("Type their name first")
        } else {
            None
        };
        if primary(ui, t, places, "org:add:make".into(), "Add", off) {
            *ask = Some(Ask::AddMember {
                name: o.add_name.trim().to_string(),
                role: SITE_ROLES[o.add_role].into(),
            });
            o.add_name.clear();
        }
    });
}

/// "a member", "an admin", "an owner".
fn article(role: &str) -> String {
    if role.starts_with(['a', 'e', 'i', 'o', 'u']) {
        format!("an {role}")
    } else {
        format!("a {role}")
    }
}

fn invites(
    ui: &mut egui::Ui,
    t: &theme::Theme,
    o: &mut Org,
    sv: &str,
    places: &mut Vec<(String, Rect)>,
    ask: &mut Option<Ask>,
) {
    let owner = o.owner();
    let site_admin = o.site_admin();
    let org_admin = o.admin_at("");
    let (model, files) = match &o.data {
        Some(d) => (d.model.as_ref().ok().cloned(), d.files.clone()),
        None => return,
    };
    let folders = folders(&files, model.as_ref());
    let admin_folders: Vec<String> = folders.iter().filter(|f| o.admin_at(f)).cloned().collect();
    head(ui, t, "Invite someone");
    small(
        ui,
        t,
        &format!(
            "The invite is a one-time link: opening it sets their password and makes their account on {sv}, with the role, teams and grants below."
        ),
    );
    let f = &mut o.invite;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = S2;
        small(ui, t, "Name");
        edit(
            ui,
            places,
            "org:invite:name".into(),
            &mut f.name,
            "their name, e.g. cy",
            180.0,
        );
    });
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = S2;
        small(ui, t, "Role");
        let off =
            |k: usize| (k > 0 && !owner).then(|| "Only an owner invites an owner or an admin".to_string());
        if let Some(k) = chips(ui, places, "org:invite:role", &SITE_ROLES, f.role, &off) {
            f.role = k;
        }
    });
    if let Some(m) = &model {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = S1;
            small(ui, t, "Teams");
            if m.teams.is_empty() {
                small(ui, t, "none yet: make one under Teams");
            }
            for tm in &m.teams {
                let on = f.teams.contains(&tm.name);
                let off = (!org_admin).then_some(
                    "Teams are the whole organization's: an admin of the whole server adds to them",
                );
                let b = ui.add_enabled(off.is_none(), egui::Button::new(&tm.name).selected(on));
                let b = match off {
                    Some(w) => b.on_disabled_hover_text(w),
                    None => b,
                };
                places.push((format!("org:invite:team:{}", tm.name), b.rect));
                if b.clicked() {
                    if on {
                        f.teams.retain(|x| *x != tm.name);
                    } else {
                        f.teams.push(tm.name.clone());
                    }
                }
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = S1;
            small(ui, t, "Grants");
            if f.grants.is_empty() {
                small(
                    ui,
                    t,
                    if site_admin {
                        "none: they see what their teams are granted"
                    } else {
                        "add one in a folder you administer"
                    },
                );
            }
            let mut drop = None;
            for (k, (s, r)) in f.grants.iter().enumerate() {
                if button(
                    ui,
                    places,
                    format!("org:invite:grant:remove:{s}"),
                    &format!("{r} at {} \u{d7}", shown_scope(s)),
                    None,
                ) {
                    drop = Some(k);
                }
            }
            if let Some(k) = drop {
                f.grants.remove(k);
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = S1;
            small(ui, t, "Folder");
            for fo in &admin_folders {
                let w = if fo.is_empty() {
                    "whole server".to_string()
                } else {
                    format!("{fo}/")
                };
                let b = ui.add(egui::Button::new(w).selected(f.folder == *fo));
                places.push((format!("org:invite:folder:{fo}"), b.rect));
                if b.clicked() {
                    f.folder = fo.clone();
                }
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = S2;
            if let Some(k) = chips(ui, places, "org:invite:grant_role", &ROLES, f.grant_role, &|_| {
                None
            }) {
                f.grant_role = k;
            }
            let off = (!admin_folders.contains(&f.folder)).then_some("Choose a folder you administer first");
            if button(ui, places, "org:invite:grant:add".into(), "Add grant", off) {
                let (s, r) = (f.folder.clone(), ROLES[f.grant_role].to_string());
                f.grants.retain(|g| g.0 != s);
                f.grants.push((s, r));
            }
        });
    }
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = S2;
        small(ui, t, "Lasts");
        let items: Vec<&str> = DAYS.iter().map(|d| d.1).collect();
        if let Some(k) = chips(ui, places, "org:invite:days", &items, f.days.min(2), &|_| None) {
            f.days = k;
        }
    });
    let off = if f.name.trim().is_empty() {
        Some("Type their name first")
    } else if !site_admin && f.grants.is_empty() {
        Some("Add a grant in a folder you administer first")
    } else {
        None
    };
    if primary(ui, t, places, "org:invite:make".into(), "Make invite", off) {
        let body = Json::obj(vec![
            ("name", f.name.trim().into()),
            ("role", SITE_ROLES[f.role].into()),
            (
                "teams",
                Json::Arr(f.teams.iter().map(|x| x.as_str().into()).collect()),
            ),
            (
                "grants",
                Json::Arr(
                    f.grants
                        .iter()
                        .map(|(s, r)| {
                            Json::obj(vec![("scope", s.as_str().into()), ("role", r.as_str().into())])
                        })
                        .collect(),
                ),
            ),
            ("days", (DAYS[f.days.min(2)].0 as f64).into()),
        ]);
        let mut s = String::new();
        body.write(&mut s);
        *ask = Some(Ask::Invite {
            body: s,
            name: f.name.trim().to_string(),
        });
        *f = InviteForm::default();
    }
    head(ui, t, "Pending invites");
    match o.data.as_ref().map(|d| &d.invites) {
        Some(Ok(list)) if list.is_empty() => small(ui, t, "No invites are waiting."),
        Some(Ok(list)) => {
            for i in list.clone() {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = S2;
                    let n = ui.label(RichText::new(&i.name).strong());
                    places.push((format!("org:invite:pending:{}", i.name), n.rect));
                    let mut gives = vec![article(&i.role)];
                    if !i.teams.is_empty() {
                        gives.push(format!("teams {}", i.teams.join(", ")));
                    }
                    for (s, r) in &i.grants {
                        gives.push(format!("{r} at {}", shown_scope(s)));
                    }
                    ui.label(
                        RichText::new(format!(
                            "{} \u{b7} by {} \u{b7} {}",
                            gives.join("; "),
                            i.by,
                            when::expires(i.expires)
                        ))
                        .color(t.ink2),
                    );
                    if button(
                        ui,
                        places,
                        format!("org:invite:revoke:{}", i.name),
                        "Revoke",
                        None,
                    ) {
                        *ask = Some(Ask::Do {
                            call: Call::post(format!("/api/invites/{}/revoke", i.id), Json::obj(vec![])),
                            said: format!("The invite for {} is revoked: its link no longer works.", i.name),
                        });
                    }
                });
            }
        }
        Some(Err(e)) => small(ui, t, e),
        None => {}
    }
}

fn teams(
    ui: &mut egui::Ui,
    t: &theme::Theme,
    o: &mut Org,
    places: &mut Vec<(String, Rect)>,
    ask: &mut Option<Ask>,
) {
    let org_admin = o.admin_at("");
    let model = match o.data.as_ref().map(|d| &d.model) {
        Some(Ok(m)) => m.clone(),
        Some(Err(e)) => {
            small(ui, t, e);
            return;
        }
        None => return,
    };
    let off = (!org_admin).then_some("Teams are changed by an admin of the whole server");
    small(
        ui,
        t,
        "A team is a group of accounts: grant a role to a team once, and each of its members has it.",
    );
    if model.teams.is_empty() {
        small(ui, t, "No teams yet.");
    }
    for tm in &model.teams {
        egui::Frame::new()
            .stroke(Stroke::new(1.0, t.line))
            .corner_radius(theme::R1)
            .inner_margin(S2)
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = S2;
                    let n = ui.label(RichText::new(&tm.name).strong());
                    places.push((format!("org:team:{}", tm.name), n.rect));
                    small(ui, t, &count(tm.members.len(), "member", "members"));
                    if o.confirm_team.as_deref() == Some(tm.name.as_str()) {
                        ui.label(RichText::new(format!("Remove {} and its grants?", tm.name)).color(t.warn));
                        if button(
                            ui,
                            places,
                            format!("org:team:{}:remove:yes", tm.name),
                            "Remove",
                            None,
                        ) {
                            *ask = Some(Ask::Do {
                                call: Call::post(format!("/api/teams/{}/remove", tm.id), Json::obj(vec![])),
                                said: format!("The team {} is removed.", tm.name),
                            });
                            o.confirm_team = None;
                        }
                        if button(
                            ui,
                            places,
                            format!("org:team:{}:remove:no", tm.name),
                            "Keep",
                            None,
                        ) {
                            o.confirm_team = None;
                        }
                    } else if button(
                        ui,
                        places,
                        format!("org:team:{}:remove", tm.name),
                        "Remove team",
                        off,
                    ) {
                        o.confirm_team = Some(tm.name.clone());
                    }
                });
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = S1;
                    for id in &tm.members {
                        let name = model.account(*id);
                        if button(
                            ui,
                            places,
                            format!("org:team:{}:out:{name}", tm.name),
                            &format!("{name} \u{d7}"),
                            off,
                        ) {
                            *ask = Some(Ask::Do {
                                call: Call::post(
                                    format!("/api/teams/{}/members", tm.id),
                                    Json::obj(vec![("name", name.as_str().into()), ("member", false.into())]),
                                ),
                                said: format!("{name} is out of {}.", tm.name),
                            });
                        }
                    }
                });
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = S2;
                    let k = match o.team_add.iter().position(|x| x.0 == tm.name) {
                        Some(k) => k,
                        None => {
                            o.team_add.push((tm.name.clone(), String::new()));
                            o.team_add.len() - 1
                        }
                    };
                    edit(
                        ui,
                        places,
                        format!("org:team:{}:name", tm.name),
                        &mut o.team_add[k].1,
                        "an account's name",
                        180.0,
                    );
                    let who = o.team_add[k].1.trim().to_string();
                    let off = off.or_else(|| who.is_empty().then_some("Type an account's name first"));
                    if button(
                        ui,
                        places,
                        format!("org:team:{}:add", tm.name),
                        &format!("Add to {}", tm.name),
                        off,
                    ) {
                        *ask = Some(Ask::Do {
                            call: Call::post(
                                format!("/api/teams/{}/members", tm.id),
                                Json::obj(vec![("name", who.as_str().into())]),
                            ),
                            said: format!("{who} is in {} now.", tm.name),
                        });
                        o.team_add[k].1.clear();
                    }
                });
            });
    }
    head(ui, t, "Make a team");
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = S2;
        edit(
            ui,
            places,
            "org:team:new:name".into(),
            &mut o.team_name,
            "e.g. machining",
            180.0,
        );
        let off = off.or_else(|| {
            o.team_name
                .trim()
                .is_empty()
                .then_some("Type the team's name first")
        });
        if primary(ui, t, places, "org:team:new".into(), "Make team", off) {
            let n = o.team_name.trim().to_string();
            *ask = Some(Ask::Do {
                call: Call::post("/api/teams", Json::obj(vec![("name", n.as_str().into())])),
                said: format!("The team {n} is made."),
            });
            o.team_name.clear();
        }
    });
}

fn sharing(
    ui: &mut egui::Ui,
    t: &theme::Theme,
    o: &mut Org,
    narrow: bool,
    places: &mut Vec<(String, Rect)>,
    ask: &mut Option<Ask>,
) {
    let (model, files) = match &o.data {
        Some(d) => match &d.model {
            Ok(m) => (m.clone(), d.files.clone()),
            Err(e) => {
                small(ui, t, e);
                return;
            }
        },
        None => return,
    };
    small(
        ui,
        t,
        "Pick a folder to see its grants. A grant reaches every document below it, unless a restricted folder stops it.",
    );
    let all = folders(&files, Some(&model));
    if !all.contains(&o.folder) {
        o.folder = String::new();
    }
    let tree = |ui: &mut egui::Ui, o: &mut Org, places: &mut Vec<(String, Rect)>| {
        for f in &all {
            let depth = if f.is_empty() {
                0
            } else {
                f.matches('/').count() + 1
            };
            ui.horizontal(|ui| {
                ui.add_space(depth as f32 * 14.0);
                let name = if f.is_empty() {
                    "Whole server".to_string()
                } else {
                    format!("{}/", f.rsplit('/').next().unwrap_or(f))
                };
                let b = ui.add(
                    egui::Button::new(name)
                        .selected(o.folder == *f)
                        .frame(o.folder == *f),
                );
                places.push((format!("org:folder:{f}"), b.rect));
                if b.clicked() {
                    o.folder = f.clone();
                }
                if model.restricted.contains(f) {
                    let (lock, _) = ui.allocate_exact_size(vec2(14.0, 14.0), egui::Sense::hover());
                    super::super::icons::draw(ui.painter(), lock.min, 14.0, "lock", 1.4, t.warn);
                    let r = ui
                        .label(RichText::new("restricted").font(theme::small()).color(t.warn))
                        .on_hover_text("Restricted: grants made above it do not reach in");
                    places.push((format!("org:folder:restricted:{f}"), r.rect.union(lock)));
                }
            });
        }
    };
    let detail = |ui: &mut egui::Ui, o: &mut Org, places: &mut Vec<(String, Rect)>, ask: &mut Option<Ask>| {
        let cur = o.folder.clone();
        let restricted = model.restricted.contains(&cur);
        let admin = o.admin_at(&cur);
        ui.label(
            RichText::new(if cur.is_empty() {
                "Whole server".into()
            } else {
                format!("{cur}/")
            })
            .font(theme::title())
            .color(t.ink),
        );
        let fence = model.fence(&cur).map(str::to_string);
        if restricted {
            let l = ui.label(
                RichText::new("This folder is restricted. Grants made above it do not reach in; only grants here or below count.")
                    .color(t.warn),
            );
            places.push(("org:sharing:restricted".into(), l.rect));
        } else if let Some(f) = &fence {
            small(ui, t, &format!("Inside the restricted folder {f}/."));
        }
        let parent = cur.rsplit_once('/').map_or(String::new(), |(p, _)| p.to_string());
        if !cur.is_empty() {
            let off =
                (!o.admin_at(&parent)).then_some("Only an admin of the folder above restricts this one");
            let word = if restricted {
                "Lift the restriction"
            } else {
                "Restrict this folder"
            };
            if button(ui, places, "org:sharing:restrict".into(), word, off) {
                *ask = Some(Ask::Do {
                    call: Call::post(
                        "/api/sharing/restrict",
                        Json::obj(vec![
                            ("scope", cur.as_str().into()),
                            ("restricted", (!restricted).into()),
                        ]),
                    ),
                    said: if restricted {
                        format!("{cur}/ is no longer restricted.")
                    } else {
                        format!("{cur}/ is restricted: grants made above it no longer reach in.")
                    },
                });
            }
        }
        ui.label(RichText::new("Grants here").strong());
        let here: Vec<&Grant> = model.grants.iter().filter(|g| g.scope == cur).collect();
        if here.is_empty() {
            small(ui, t, "No grants here.");
        }
        for g in here {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = S2;
                let who = model.who(g);
                ui.label(format!("{who}: {}", g.role));
                let off = (!admin).then_some("Only an admin of this folder revokes its grants");
                if button(
                    ui,
                    places,
                    format!("org:grant:revoke:{who}:{}", g.role),
                    "Revoke",
                    off,
                ) {
                    *ask = Some(Ask::Do {
                        call: Call::post(format!("/api/sharing/grants/{}/revoke", g.id), Json::obj(vec![])),
                        said: format!("Revoked {} for {who} at {}.", g.role, shown_scope(&cur)),
                    });
                }
            });
        }
        let above: Vec<&Grant> = model
            .grants
            .iter()
            .filter(|g| g.scope != cur && contains(&g.scope, &cur))
            .collect();
        if !above.is_empty() {
            ui.label(RichText::new("Grants from above").strong());
            for g in above {
                let cut = fence.as_deref().is_some_and(|f| !contains(f, &g.scope));
                let reach = if cut {
                    format!(
                        "no: cut by the restriction at {}/",
                        fence.as_deref().unwrap_or("")
                    )
                } else {
                    "reaches here".into()
                };
                let l = ui.label(
                    RichText::new(format!(
                        "{}: {}, made at {} \u{b7} {reach}",
                        model.who(g),
                        g.role,
                        shown_scope(&g.scope)
                    ))
                    .color(if cut { t.warn } else { t.ink2 }),
                );
                if cut {
                    places.push((format!("org:grant:cut:{}", model.who(g)), l.rect));
                }
            }
        }
        ui.label(RichText::new("Add a grant").strong());
        let off = (!admin).then_some("Only an admin of this folder grants roles in it");
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = S2;
            if let Some(k) = chips(
                ui,
                places,
                "org:grant:kind",
                &["account", "team"],
                usize::from(o.grant_team),
                &|_| off.map(str::to_string),
            ) {
                o.grant_team = k == 1;
                o.grant_name.clear();
            }
            edit(
                ui,
                places,
                "org:grant:name".into(),
                &mut o.grant_name,
                if o.grant_team {
                    "a team's name"
                } else {
                    "an account's name"
                },
                160.0,
            );
        });
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = S2;
            if let Some(k) = chips(ui, places, "org:grant:role", &ROLES, o.grant_role, &|_| {
                off.map(str::to_string)
            }) {
                o.grant_role = k;
            }
            let off = off.or_else(|| {
                o.grant_name
                    .trim()
                    .is_empty()
                    .then_some("Type whom to grant it to first")
            });
            if primary(ui, t, places, "org:grant:make".into(), "Grant the role", off) {
                let (who, role) = (o.grant_name.trim().to_string(), ROLES[o.grant_role]);
                *ask = Some(Ask::Do {
                    call: Call::post(
                        "/api/sharing/grants",
                        Json::obj(vec![
                            ("scope", cur.as_str().into()),
                            ("kind", if o.grant_team { "team" } else { "account" }.into()),
                            ("name", who.as_str().into()),
                            ("role", role.into()),
                        ]),
                    ),
                    said: format!(
                        "Granted {role} at {} to {}{who}.",
                        shown_scope(&cur),
                        if o.grant_team { "the team " } else { "" }
                    ),
                });
                o.grant_name.clear();
            }
        });
        if button(
            ui,
            places,
            "org:sharing:why".into(),
            &format!("See who can see {} and why", shown_scope(&cur)),
            None,
        ) {
            o.why_path = cur.clone();
            o.tab = Tab::Why;
            *ask = Some(Ask::Why { path: cur });
        }
    };
    if narrow {
        tree(ui, o, places);
        ui.separator();
        detail(ui, o, places, ask);
    } else {
        ui.columns(2, |cols| {
            let left = egui::Layout::top_down(egui::Align::Min);
            cols[0].with_layout(left, |ui| tree(ui, o, places));
            cols[1].with_layout(left, |ui| detail(ui, o, places, ask));
        });
    }
}

fn why(
    ui: &mut egui::Ui,
    t: &theme::Theme,
    o: &mut Org,
    sv: &str,
    places: &mut Vec<(String, Rect)>,
    ask: &mut Option<Ask>,
) {
    small(
        ui,
        t,
        "Who can see a folder or document, with what role, and the grants that make it so.",
    );
    let accounts: Vec<String> = match o.data.as_ref().map(|d| &d.model) {
        Some(Ok(m)) => m.accounts.iter().map(|a| a.1.clone()).collect(),
        _ => vec![],
    };
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = S2;
        small(ui, t, "Path");
        edit(
            ui,
            places,
            "org:why:path".into(),
            &mut o.why_path,
            "a folder or document; empty: the whole server",
            320.0,
        );
    });
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = S1;
        small(ui, t, "Person");
        let mut items: Vec<&str> = vec!["everyone"];
        items.extend(accounts.iter().map(String::as_str));
        let on = items.iter().position(|a| *a == o.why_who).unwrap_or(0);
        if let Some(k) = chips(ui, places, "org:why:who", &items, on, &|_| None) {
            o.why_who = if k == 0 {
                String::new()
            } else {
                items[k].to_string()
            };
        }
    });
    if primary(ui, t, places, "org:why:ask".into(), "Explain", None) {
        *ask = Some(Ask::Why {
            path: o.why_path.trim().trim_matches('/').to_string(),
        });
    }
    let Some(w) = &o.why else { return };
    let place = if w.path.is_empty() {
        "the whole server".to_string()
    } else {
        w.path.clone()
    };
    ui.label(RichText::new(&place).font(theme::title()).color(t.ink));
    if let Some(r) = &w.restricted_at {
        let l = ui.label(
            RichText::new(format!(
                "Restricted at {r}/: grants made above it do not reach here."
            ))
            .color(t.warn),
        );
        places.push(("org:why:restricted".into(), l.rect));
    }
    let only = o.why_who.trim();
    let rows: Vec<&(String, String, Vec<String>)> = w
        .people
        .iter()
        .filter(|p| only.is_empty() || p.0.eq_ignore_ascii_case(only))
        .collect();
    if !only.is_empty() && rows.is_empty() {
        let l = ui.label(RichText::new(format!("{only} cannot see {place} on {sv}.")).strong());
        places.push(("org:why:verdict".into(), l.rect));
    } else if rows.is_empty() {
        small(ui, t, "No one can see it.");
    }
    for (name, role, because) in rows {
        let l = ui.label(RichText::new(format!("{name} is {} of {place}", article(role))).strong());
        places.push((format!("org:why:person:{name}"), l.rect));
        for b in because {
            ui.label(RichText::new(format!("  because {b}")).color(t.ink2));
        }
    }
    if !w.cut.is_empty() {
        ui.label(RichText::new("Grants that do not reach it").strong());
        for (who, role, at) in &w.cut {
            let l = ui.label(
                RichText::new(format!(
                    "{who}: {role}, made at {}, cut by the restriction at {}/",
                    shown_scope(at),
                    w.restricted_at.as_deref().unwrap_or("")
                ))
                .color(t.warn),
            );
            places.push((format!("org:why:cut:{who}"), l.rect));
        }
    }
}

fn audit(ui: &mut egui::Ui, t: &theme::Theme, o: &mut Org, now: u64, places: &mut Vec<(String, Rect)>) {
    let (chain, records) = match o.data.as_ref().map(|d| &d.audit) {
        Some(Ok((c, r))) => (*c, r.clone()),
        Some(Err(e)) => {
            small(ui, t, e);
            return;
        }
        None => return,
    };
    let l = if chain {
        ui.label(RichText::new("The hash chain holds: no record was changed or removed.").color(t.success))
    } else {
        ui.label(
            RichText::new(
                "The hash chain is broken: a record was changed or removed. Tell the server's owner.",
            )
            .color(t.error),
        )
    };
    places.push(("org:audit:chain".into(), l.rect));
    let f = &mut o.filter;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = S2;
        small(ui, t, "Who");
        edit(ui, places, "org:audit:who".into(), &mut f.who, "anyone", 120.0);
        small(ui, t, "What");
        edit(
            ui,
            places,
            "org:audit:what".into(),
            &mut f.what,
            "e.g. grant, invite, acme",
            180.0,
        );
    });
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = S2;
        small(ui, t, "When");
        let items: Vec<&str> = WHEN.iter().map(|w| w.1).collect();
        if let Some(k) = chips(ui, places, "org:audit:when", &items, f.when, &|_| None) {
            f.when = k;
        }
    });
    let kept: Vec<&Record> = records.iter().filter(|r| f.keeps(r, now)).collect();
    let model = o.data.as_ref().and_then(|d| d.model.as_ref().ok().cloned());
    let (_, zone) = when::zone_at(now);
    let l = ui.label(
        RichText::new(format!(
            "{} of {} shown, newest first. Times are in {zone}.",
            count(kept.len(), "record", "records"),
            super::grouped(records.len() as u64)
        ))
        .font(theme::small())
        .color(t.ink2),
    );
    places.push(("org:audit:count".into(), l.rect));
    egui::Grid::new("org-audit")
        .num_columns(4)
        .striped(true)
        .spacing(vec2(S3, S1))
        .show(ui, |ui| {
            for h in ["When", "Who", "What", "Detail"] {
                ui.label(RichText::new(h).strong());
            }
            ui.end_row();
            for r in kept.iter().take(200) {
                // the time, who and what on one line each; the detail takes the rest and wraps
                let w = ui.add(egui::Label::new(when::local(r.at)).extend());
                places.push((format!("org:audit:row:{}", r.seq), w.rect));
                ui.add(egui::Label::new(&r.actor).extend());
                let (what, detail) = audit_words(r, model.as_ref());
                let l = ui
                    .add(egui::Label::new(what).extend())
                    .on_hover_text(format!("{} {}", r.action, r.target));
                places.push((format!("org:audit:what:{}", r.seq), l.rect));
                ui.add(egui::Label::new(RichText::new(detail).color(t.ink2)).wrap());
                ui.end_row();
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn m() -> Model {
        Model {
            teams: vec![Team {
                id: 9,
                name: "buyers".into(),
                members: vec![2],
            }],
            grants: vec![
                Grant {
                    id: 1,
                    scope: "pump".into(),
                    kind: "account".into(),
                    who: 2,
                    role: "editor".into(),
                },
                Grant {
                    id: 2,
                    scope: "pump/purchased".into(),
                    kind: "team".into(),
                    who: 9,
                    role: "viewer".into(),
                },
            ],
            restricted: vec!["pump/purchased".into()],
            accounts: vec![(1, "owner".into()), (2, "bo".into())],
        }
    }

    #[test]
    fn the_model_says_a_role_as_the_server_does() {
        let m = m();
        assert_eq!(m.role_of(Some(2), "pump/frame.fg"), Some("editor"));
        // the restriction cuts the editor grant: the team's viewer is what is left
        assert_eq!(m.role_of(Some(2), "pump/purchased/bolt.fg"), Some("viewer"));
        assert_eq!(m.role_of(Some(1), "pump"), None);
        assert_eq!(m.fence("pump/purchased/x.fg"), Some("pump/purchased"));
        assert_eq!(m.who(&m.grants[1]), "team buyers");
        assert_eq!(
            folders(&["pump/frame.fg".into(), "shared/spec.fg".into()], Some(&m)),
            ["", "pump", "pump/purchased", "shared"]
        );
    }

    #[test]
    fn the_audit_log_reads_in_words_with_local_times() {
        let r = |action: &str, target: &str, detail: &str| Record {
            action: action.into(),
            target: target.into(),
            detail: detail.into(),
            ..Default::default()
        };
        let m = m();
        let w = |x: Record| audit_words(&x, Some(&m));
        assert_eq!(
            w(r(
                "invite-add",
                "cy",
                "member; viewer at pump; expires 1796772585"
            ))
            .0,
            "Invited cy"
        );
        let d = w(r(
            "invite-add",
            "cy",
            "member; viewer at pump; expires 1796772585",
        ))
        .1;
        assert!(
            !d.contains("1796772585") && d.contains("Dec") && d.starts_with("gives member"),
            "{d}"
        );
        assert_eq!(
            w(r("grant", "pump", "viewer cy")).0,
            "Granted viewer at pump/ to cy"
        );
        assert_eq!(w(r("account-role", "cy", "admin")).0, "Set cy's role to admin");
        assert_eq!(w(r("team-join", "", "9 cy")).0, "Added cy to buyers");
        assert_eq!(
            w(r("restrict", "pump", "pump/purchased")).0,
            "Restricted pump/purchased/"
        );
        assert_eq!(
            times("at 5; expires 1796772585;"),
            format!("at 5; expires {};", when::local(1_796_772_585))
        );
    }

    #[test]
    fn the_audit_filter_keeps_who_what_and_when() {
        let r = Record {
            seq: 1,
            at: 1000,
            actor: "owner".into(),
            action: "grant".into(),
            target: "pump".into(),
            detail: "editor to bo".into(),
        };
        let mut f = AuditFilter::default();
        assert!(f.keeps(&r, 2000));
        f.who = "OWN".into();
        f.what = "bo".into();
        assert!(f.keeps(&r, 2000));
        f.when = 1;
        assert!(!f.keeps(&r, 1000 + 2 * 86_400));
        f.who = "ana".into();
        f.when = 0;
        assert!(!f.keeps(&r, 2000));
    }
}
