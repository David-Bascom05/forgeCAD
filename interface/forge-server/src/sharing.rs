//! Sharing (research/hosted/DESIGN.md §17.10, the owner's rulings): teams, roles granted at a
//! scope, restricted folders, the effective-permissions answer ("who can see this and why"),
//! and the audit log.
//!
//! **Scopes are paths** inside the served folder: `""` is the whole server (the org), `acme` a
//! project, `acme/purchased` a folder in it; a document `acme/purchased/bolt.fg` is in each of
//! them. A **grant** gives a role (viewer < commenter < editor < admin) to an account or a team at
//! a scope; it reaches every document below. A **restricted** folder stops the grants made above
//! it: inside it only grants at it or below it count (so "only team X sees `purchased/`" is: restrict
//! `purchased`, grant team X there). Site owners and admins (accounts.rs) are admins everywhere.
//!
//! The effective role is the highest role among the grants that reach the document; [`Sharing::why`]
//! returns those grants, which is the answer to "who can see this and why".
//!
//! The model of this rule, and its properties (monotone downward, restriction cuts exactly the
//! grants above, the effective role is the maximum), is research/hosted/lean/Grants.lean; the
//! tests below check this code against the same cases.

use crate::accounts::{Principal, SiteRole};
use crate::util::{hex, now_s, sha256};
use forge_agent::json::Json;
use std::io;
use std::path::PathBuf;
use std::sync::Mutex;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Role {
    Viewer,
    Commenter,
    Editor,
    Admin,
}

impl Role {
    pub fn word(self) -> &'static str {
        match self {
            Role::Viewer => "viewer",
            Role::Commenter => "commenter",
            Role::Editor => "editor",
            Role::Admin => "admin",
        }
    }
    pub fn parse(s: &str) -> Option<Role> {
        Some(match s {
            "viewer" => Role::Viewer,
            "commenter" => Role::Commenter,
            "editor" => Role::Editor,
            "admin" => Role::Admin,
            _ => return None,
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Who {
    Account(u64),
    Team(u64),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Grant {
    pub id: u64,
    pub scope: String,
    pub who: Who,
    pub role: Role,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Team {
    pub id: u64,
    pub name: String,
    pub members: Vec<u64>,
}

/// Everything sharing knows, as stored.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Model {
    pub teams: Vec<Team>,
    pub grants: Vec<Grant>,
    /// Restricted folders (scopes).
    pub restricted: Vec<String>,
    pub next: u64,
}

/// `scope` contains `path` (a document or a deeper scope): equal, or a whole-segment prefix.
pub fn contains(scope: &str, path: &str) -> bool {
    scope.is_empty() || path == scope || path.strip_prefix(scope).is_some_and(|r| r.starts_with('/'))
}

/// A scope's well-formed spelling: `/`-separated names, no empty, `.` or `..` parts.
pub fn scope_ok(s: &str) -> bool {
    s.is_empty()
        || (s.len() <= 512
            && s.split('/').all(|p| {
                !p.is_empty()
                    && !p.starts_with('.')
                    && p.bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"_-.".contains(&b))
            }))
}

/// One reason a person has a role on a path.
#[derive(Clone, Debug, PartialEq)]
pub struct Reason {
    pub role: Role,
    /// Where the grant is made ("" for the whole server).
    pub scope: String,
    /// The team it came through, if any.
    pub team: Option<String>,
    /// A site owner or admin (no grant needed).
    pub site: bool,
}

impl Model {
    /// The innermost restricted scope containing `path`, if any: grants made above it do not
    /// reach `path`.
    pub fn fence(&self, path: &str) -> Option<&str> {
        self.restricted
            .iter()
            .filter(|r| contains(r, path))
            .max_by_key(|r| r.len())
            .map(String::as_str)
    }

    /// The grants that reach `path` for `account` (directly or through a team), with why.
    pub fn reasons(&self, account: u64, path: &str) -> Vec<Reason> {
        let fence = self.fence(path);
        self.grants
            .iter()
            .filter(|g| contains(&g.scope, path))
            // a restriction cuts every grant made strictly above it
            .filter(|g| fence.is_none_or(|f| contains(f, &g.scope)))
            .filter_map(|g| match g.who {
                Who::Account(a) if a == account => Some(Reason {
                    role: g.role,
                    scope: g.scope.clone(),
                    team: None,
                    site: false,
                }),
                Who::Team(t) => {
                    let team = self.teams.iter().find(|x| x.id == t)?;
                    team.members.contains(&account).then(|| Reason {
                        role: g.role,
                        scope: g.scope.clone(),
                        team: Some(team.name.clone()),
                        site: false,
                    })
                }
                _ => None,
            })
            .collect()
    }

    /// Whether a grant that reaches `path` names someone besides `account`: another account, or
    /// a team (Home's "shared" badge).
    pub fn shared_beyond(&self, account: u64, path: &str) -> bool {
        let fence = self.fence(path);
        self.grants.iter().any(|g| {
            contains(&g.scope, path)
                && fence.is_none_or(|f| contains(f, &g.scope))
                && g.who != Who::Account(account)
        })
    }

    /// The effective role of `p` on `path`: the highest that reaches it (a site owner or admin is
    /// an admin everywhere), None: it does not see `path` at all.
    pub fn role(&self, p: &Principal, path: &str) -> Option<Role> {
        if p.role >= SiteRole::Admin {
            return Some(Role::Admin);
        }
        self.reasons(p.account, path).iter().map(|r| r.role).max()
    }
}

/// An audit record: who did what to what, chained by hash (each record's hash covers the one
/// before it), so a record changed or removed afterwards shows.
#[derive(Clone, Debug, PartialEq)]
pub struct Audit {
    pub seq: u64,
    pub at: u64,
    pub actor: String,
    pub action: String,
    pub target: String,
    pub detail: String,
    pub prev: String,
    pub hash: String,
}

pub fn audit_hash(
    prev: &str,
    seq: u64,
    at: u64,
    actor: &str,
    action: &str,
    target: &str,
    detail: &str,
) -> String {
    let mut b = Vec::new();
    for s in [
        prev,
        &seq.to_string(),
        &at.to_string(),
        actor,
        action,
        target,
        detail,
    ] {
        b.extend((s.len() as u64).to_be_bytes());
        b.extend(s.as_bytes());
    }
    hex(&sha256(&b))
}

/// The chain verified: Ok(records) or Err(the first seq that does not hold).
pub fn verify_chain(log: &[Audit]) -> Result<usize, u64> {
    let mut prev = String::new();
    for (k, a) in log.iter().enumerate() {
        if a.seq != k as u64 + 1
            || a.prev != prev
            || a.hash != audit_hash(&a.prev, a.seq, a.at, &a.actor, &a.action, &a.target, &a.detail)
        {
            return Err(a.seq);
        }
        prev = a.hash.clone();
    }
    Ok(log.len())
}

/// Where sharing lives (a JSON file in development; Postgres: pg.rs).
pub trait ShareDb: Send {
    fn load(&mut self) -> io::Result<Model>;
    fn save(&mut self, m: &Model) -> io::Result<()>;
    fn audit_tail(&mut self) -> io::Result<Option<Audit>>;
    fn audit_append(&mut self, a: &Audit) -> io::Result<()>;
    fn audit_read(&mut self, after: u64, limit: usize) -> io::Result<Vec<Audit>>;
}

#[derive(Debug, PartialEq)]
pub enum ShareError {
    Forbidden(&'static str),
    Invalid(String),
    Store(String),
}

impl ShareError {
    pub fn text(&self) -> String {
        match self {
            ShareError::Forbidden(w) => (*w).into(),
            ShareError::Invalid(w) => w.clone(),
            ShareError::Store(w) => format!("the sharing store failed: {w}"),
        }
    }
    pub fn status(&self) -> u16 {
        match self {
            ShareError::Forbidden(_) => 403,
            ShareError::Invalid(_) => 400,
            ShareError::Store(_) => 500,
        }
    }
}

fn st(e: io::Error) -> ShareError {
    ShareError::Store(e.to_string())
}

/// The sharing service: the model in memory (read on every check), every change written through
/// and audited.
pub struct Sharing {
    inner: Mutex<(Box<dyn ShareDb>, Model)>,
}

impl std::fmt::Debug for Sharing {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Sharing")
    }
}

impl Sharing {
    pub fn open(mut db: Box<dyn ShareDb>) -> io::Result<Sharing> {
        let m = db.load()?;
        Ok(Sharing {
            inner: Mutex::new((db, m)),
        })
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, (Box<dyn ShareDb>, Model)> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn model(&self) -> Model {
        self.lock().1.clone()
    }

    pub fn role(&self, p: &Principal, path: &str) -> Option<Role> {
        self.lock().1.role(p, path)
    }

    /// Appends an audit record (the chain continued).
    pub fn audit(&self, actor: &str, action: &str, target: &str, detail: &str) -> Result<(), ShareError> {
        let mut g = self.lock();
        let tail = g.0.audit_tail().map_err(st)?;
        let (seq, prev) = tail.map_or((1, String::new()), |a| (a.seq + 1, a.hash));
        let at = now_s();
        let hash = audit_hash(&prev, seq, at, actor, action, target, detail);
        g.0.audit_append(&Audit {
            seq,
            at,
            actor: actor.into(),
            action: action.into(),
            target: target.into(),
            detail: detail.into(),
            prev,
            hash,
        })
        .map_err(st)
    }

    pub fn audit_log(&self, by: &Principal, after: u64, limit: usize) -> Result<Vec<Audit>, ShareError> {
        if by.role < SiteRole::Admin && self.role(by, "") != Some(Role::Admin) {
            return Err(ShareError::Forbidden("only an admin reads the audit log"));
        }
        self.lock().0.audit_read(after, limit.min(1000)).map_err(st)
    }

    /// `by` may manage sharing at `scope` (an admin there, or a site owner or admin).
    fn admin_at(&self, m: &Model, by: &Principal, scope: &str) -> Result<(), ShareError> {
        if m.role(by, scope) == Some(Role::Admin) {
            Ok(())
        } else {
            Err(ShareError::Forbidden(
                "only an admin of this scope (or above) changes its sharing",
            ))
        }
    }

    fn change<T>(
        &self,
        by: &Principal,
        scope: &str,
        action: &str,
        detail: &str,
        f: impl FnOnce(&mut Model) -> Result<T, ShareError>,
    ) -> Result<T, ShareError> {
        if !scope_ok(scope) {
            return Err(ShareError::Invalid(format!("not a scope: {scope:?}")));
        }
        let out = {
            let mut g = self.lock();
            self.admin_at(&g.1, by, scope)?;
            let mut m = g.1.clone();
            let out = f(&mut m)?;
            g.0.save(&m).map_err(st)?;
            g.1 = m;
            out
        };
        self.audit(&by.name, action, scope, detail)?;
        Ok(out)
    }

    pub fn grant(
        &self,
        by: &Principal,
        scope: &str,
        who: Who,
        role: Role,
        label: &str,
    ) -> Result<u64, ShareError> {
        self.change(by, scope, "grant", &format!("{} {label}", role.word()), |m| {
            if let Who::Team(t) = who
                && !m.teams.iter().any(|x| x.id == t)
            {
                return Err(ShareError::Invalid("no such team".into()));
            }
            m.grants.retain(|g| !(g.scope == scope && g.who == who));
            m.next += 1;
            m.grants.push(Grant {
                id: m.next,
                scope: scope.into(),
                who,
                role,
            });
            Ok(m.next)
        })
    }

    pub fn revoke(&self, by: &Principal, grant: u64) -> Result<(), ShareError> {
        let scope = self
            .lock()
            .1
            .grants
            .iter()
            .find(|g| g.id == grant)
            .map(|g| g.scope.clone())
            .ok_or_else(|| ShareError::Invalid("no such grant".into()))?;
        self.change(by, &scope, "revoke", &grant.to_string(), |m| {
            m.grants.retain(|g| g.id != grant);
            Ok(())
        })
    }

    pub fn restrict(&self, by: &Principal, scope: &str, on: bool) -> Result<(), ShareError> {
        if scope.is_empty() {
            return Err(ShareError::Invalid(
                "the whole server cannot be restricted".into(),
            ));
        }
        // restricting cuts the grants above, so it takes an admin of the scope above
        let parent = scope.rsplit_once('/').map_or("", |x| x.0).to_string();
        self.change(
            by,
            &parent,
            if on { "restrict" } else { "unrestrict" },
            scope,
            |m| {
                m.restricted.retain(|r| r != scope);
                if on {
                    m.restricted.push(scope.into());
                }
                Ok(())
            },
        )
    }

    pub fn team_add(&self, by: &Principal, name: &str) -> Result<u64, ShareError> {
        if name.is_empty() || name.len() > 64 {
            return Err(ShareError::Invalid("a team's name is 1-64 characters".into()));
        }
        self.change(by, "", "team-add", name, |m| {
            if m.teams.iter().any(|t| t.name.eq_ignore_ascii_case(name)) {
                return Err(ShareError::Invalid(format!("there is a team {name} already")));
            }
            m.next += 1;
            m.teams.push(Team {
                id: m.next,
                name: name.into(),
                members: vec![],
            });
            Ok(m.next)
        })
    }

    pub fn team_member(
        &self,
        by: &Principal,
        team: u64,
        account: u64,
        member: bool,
        label: &str,
    ) -> Result<(), ShareError> {
        self.change(
            by,
            "",
            if member { "team-join" } else { "team-leave" },
            &format!("{team} {label}"),
            |m| {
                let t = m
                    .teams
                    .iter_mut()
                    .find(|t| t.id == team)
                    .ok_or_else(|| ShareError::Invalid("no such team".into()))?;
                t.members.retain(|a| *a != account);
                if member {
                    t.members.push(account);
                }
                Ok(())
            },
        )
    }

    pub fn team_remove(&self, by: &Principal, team: u64) -> Result<(), ShareError> {
        self.change(by, "", "team-remove", &team.to_string(), |m| {
            m.teams.retain(|t| t.id != team);
            m.grants.retain(|g| g.who != Who::Team(team));
            Ok(())
        })
    }

    /// An invite accepted (invites.rs, which checked the inviter's authority): the new account
    /// put in `teams` and given `grants`, all in one change of the model (one write: all or
    /// none), and audited as `invite-accept` by the new account.
    pub fn admit(
        &self,
        account: u64,
        name: &str,
        teams: &[u64],
        grants: &[(String, Role)],
        detail: &str,
    ) -> Result<(), ShareError> {
        if let Some((s, _)) = grants.iter().find(|(s, _)| !scope_ok(s)) {
            return Err(ShareError::Invalid(format!("not a scope: {s:?}")));
        }
        {
            let mut g = self.lock();
            let mut m = g.1.clone();
            for t in teams {
                let team = m
                    .teams
                    .iter_mut()
                    .find(|x| x.id == *t)
                    .ok_or_else(|| ShareError::Invalid("a team of this invite is gone".into()))?;
                team.members.retain(|a| *a != account);
                team.members.push(account);
            }
            for (scope, role) in grants {
                let who = Who::Account(account);
                m.grants.retain(|g| !(g.scope == *scope && g.who == who));
                m.next += 1;
                m.grants.push(Grant {
                    id: m.next,
                    scope: scope.clone(),
                    who,
                    role: *role,
                });
            }
            g.0.save(&m).map_err(st)?;
            g.1 = m;
        }
        self.audit(name, "invite-accept", name, detail)
    }

    /// Who can see `path` and why: every account with an effective role on it (site owners and
    /// admins included), each with the grants that give it. `accounts`: (id, name, site role).
    pub fn why(
        &self,
        by: &Principal,
        path: &str,
        accounts: &[(u64, String, SiteRole)],
    ) -> Result<Json, ShareError> {
        let m = self.model();
        if m.role(by, path).is_none() {
            return Err(ShareError::Forbidden("you cannot see this"));
        }
        let fence = m.fence(path).map(str::to_string);
        let mut rows = vec![];
        for (id, name, site) in accounts {
            let mut rs = m.reasons(*id, path);
            if *site >= SiteRole::Admin {
                rs.insert(
                    0,
                    Reason {
                        role: Role::Admin,
                        scope: String::new(),
                        team: None,
                        site: true,
                    },
                );
            }
            let Some(best) = rs.iter().map(|r| r.role).max() else {
                continue;
            };
            rows.push(Json::obj(vec![
                ("name", name.as_str().into()),
                ("role", best.word().into()),
                (
                    "because",
                    Json::Arr(
                        rs.iter()
                            .map(|r| {
                                Json::obj(vec![
                                    ("role", r.role.word().into()),
                                    ("scope", r.scope.as_str().into()),
                                    ("team", r.team.as_deref().map_or(Json::Null, Json::from)),
                                    ("site", r.site.into()),
                                ])
                            })
                            .collect(),
                    ),
                ),
            ]));
        }
        // the grants the restriction cuts (made above it, on the way to `path`), shown to an
        // admin of the path only: who was fenced out is the restriction's own business
        let mut out = vec![
            ("path", Json::from(path)),
            ("restricted_at", fence.as_deref().map_or(Json::Null, Json::from)),
            ("people", Json::Arr(rows)),
        ];
        if m.role(by, path) == Some(Role::Admin) {
            let name_of = |w: &Who| match w {
                Who::Account(a) => (
                    "account",
                    accounts
                        .iter()
                        .find(|x| x.0 == *a)
                        .map_or_else(|| format!("account {a}"), |x| x.1.clone()),
                ),
                Who::Team(t) => (
                    "team",
                    m.teams
                        .iter()
                        .find(|x| x.id == *t)
                        .map_or_else(|| format!("team {t}"), |x| x.name.clone()),
                ),
            };
            let cut: Vec<Json> = match fence.as_deref() {
                None => vec![],
                Some(f) => m
                    .grants
                    .iter()
                    .filter(|g| contains(&g.scope, path) && !contains(f, &g.scope))
                    .map(|g| {
                        let (kind, name) = name_of(&g.who);
                        Json::obj(vec![
                            ("id", (g.id as f64).into()),
                            ("scope", g.scope.as_str().into()),
                            ("role", g.role.word().into()),
                            ("kind", kind.into()),
                            ("name", name.into()),
                        ])
                    })
                    .collect(),
            };
            out.push(("cut", Json::Arr(cut)));
        }
        Ok(Json::obj(out))
    }
}

/// Sharing in JSON files (development): the model rewritten whole on a change, the audit log
/// appended one line per record.
pub struct FileShareDb {
    path: PathBuf,
    audit: PathBuf,
}

impl FileShareDb {
    pub fn new(dir: PathBuf) -> FileShareDb {
        FileShareDb {
            path: dir.join("sharing.json"),
            audit: dir.join("audit.jsonl"),
        }
    }
}

fn audit_json(a: &Audit) -> Json {
    Json::obj(vec![
        ("seq", (a.seq as f64).into()),
        ("at", (a.at as f64).into()),
        ("actor", a.actor.as_str().into()),
        ("action", a.action.as_str().into()),
        ("target", a.target.as_str().into()),
        ("detail", a.detail.as_str().into()),
        ("prev", a.prev.as_str().into()),
        ("hash", a.hash.as_str().into()),
    ])
}

pub fn audit_from(j: &Json) -> Option<Audit> {
    let s = |k: &str| j.get(k).and_then(Json::str).map(str::to_string);
    let n = |k: &str| j.get(k).and_then(Json::num).map(|x| x as u64);
    Some(Audit {
        seq: n("seq")?,
        at: n("at")?,
        actor: s("actor")?,
        action: s("action")?,
        target: s("target")?,
        detail: s("detail")?,
        prev: s("prev")?,
        hash: s("hash")?,
    })
}

pub fn audit_to_json(a: &Audit) -> Json {
    audit_json(a)
}

pub fn model_json(m: &Model) -> Json {
    let n = |x: u64| Json::from(x as f64);
    Json::obj(vec![
        ("next", n(m.next)),
        (
            "teams",
            Json::Arr(
                m.teams
                    .iter()
                    .map(|t| {
                        Json::obj(vec![
                            ("id", n(t.id)),
                            ("name", t.name.as_str().into()),
                            ("members", Json::Arr(t.members.iter().map(|a| n(*a)).collect())),
                        ])
                    })
                    .collect(),
            ),
        ),
        (
            "grants",
            Json::Arr(
                m.grants
                    .iter()
                    .map(|g| {
                        let (kind, id) = match g.who {
                            Who::Account(a) => ("account", a),
                            Who::Team(t) => ("team", t),
                        };
                        Json::obj(vec![
                            ("id", n(g.id)),
                            ("scope", g.scope.as_str().into()),
                            ("kind", kind.into()),
                            ("who", n(id)),
                            ("role", g.role.word().into()),
                        ])
                    })
                    .collect(),
            ),
        ),
        (
            "restricted",
            Json::Arr(m.restricted.iter().map(|r| r.as_str().into()).collect()),
        ),
    ])
}

pub fn model_from(j: &Json) -> Option<Model> {
    let n = |j: &Json, k: &str| j.get(k).and_then(Json::num).map(|x| x as u64);
    let s = |j: &Json, k: &str| j.get(k).and_then(Json::str).map(str::to_string);
    let mut m = Model {
        next: n(j, "next")?,
        ..Default::default()
    };
    for t in crate::util::arr(j.get("teams")?)? {
        m.teams.push(Team {
            id: n(t, "id")?,
            name: s(t, "name")?,
            members: crate::util::arr(t.get("members")?)?
                .iter()
                .map(|x| x.num().map(|v| v as u64))
                .collect::<Option<_>>()?,
        });
    }
    for g in crate::util::arr(j.get("grants")?)? {
        let id = n(g, "who")?;
        m.grants.push(Grant {
            id: n(g, "id")?,
            scope: s(g, "scope")?,
            who: match s(g, "kind")?.as_str() {
                "account" => Who::Account(id),
                "team" => Who::Team(id),
                _ => return None,
            },
            role: Role::parse(&s(g, "role")?)?,
        });
    }
    m.restricted = crate::util::arr(j.get("restricted")?)?
        .iter()
        .map(|x| x.str().map(str::to_string))
        .collect::<Option<_>>()?;
    Some(m)
}

impl ShareDb for FileShareDb {
    fn load(&mut self) -> io::Result<Model> {
        match std::fs::read_to_string(&self.path) {
            Ok(t) => forge_sync::wire::read(&t)
                .ok()
                .as_ref()
                .and_then(model_from)
                .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "sharing.json")),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Model::default()),
            Err(e) => Err(e),
        }
    }
    fn save(&mut self, m: &Model) -> io::Result<()> {
        if let Some(d) = self.path.parent() {
            std::fs::create_dir_all(d)?;
        }
        let tmp = self.path.with_extension("json.tmp");
        std::fs::write(&tmp, forge_sync::wire::write(&model_json(m)))?;
        std::fs::rename(&tmp, &self.path)
    }
    fn audit_tail(&mut self) -> io::Result<Option<Audit>> {
        Ok(self.audit_read(0, usize::MAX)?.pop())
    }
    fn audit_append(&mut self, a: &Audit) -> io::Result<()> {
        use std::io::Write;
        if let Some(d) = self.audit.parent() {
            std::fs::create_dir_all(d)?;
        }
        let mut f = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.audit)?;
        writeln!(f, "{}", forge_sync::wire::write(&audit_json(a)))?;
        f.sync_data()
    }
    fn audit_read(&mut self, after: u64, limit: usize) -> io::Result<Vec<Audit>> {
        let t = match std::fs::read_to_string(&self.audit) {
            Ok(t) => t,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(vec![]),
            Err(e) => return Err(e),
        };
        Ok(t.lines()
            .filter_map(|l| forge_sync::wire::read(l).ok().as_ref().and_then(audit_from))
            .filter(|a| a.seq > after)
            .take(limit)
            .collect())
    }
}

// files and the clock as a server has them: not all in WASI (the wasm suite runs the workspace
// there)
#[cfg(all(test, not(target_os = "wasi")))]
mod tests {
    use super::*;
    use crate::accounts::TokenKind;

    fn p(account: u64, role: SiteRole) -> Principal {
        Principal {
            account,
            name: format!("u{account}"),
            role,
            via: TokenKind::Session,
            token: 0,
        }
    }

    fn sharing(tag: &str) -> (Sharing, PathBuf) {
        let d = std::env::temp_dir().join(format!("forge-sharing-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        (Sharing::open(Box::new(FileShareDb::new(d.clone()))).unwrap(), d)
    }

    #[test]
    fn scopes_contain_by_whole_segments() {
        assert!(contains("", "a/b.fg"));
        assert!(contains("a", "a/b.fg"));
        assert!(contains("a/b.fg", "a/b.fg"));
        assert!(!contains("a", "ab/c.fg"), "a prefix of a name is not a folder");
        assert!(!contains("a/b", "a/c.fg"));
        assert!(
            scope_ok("acme/purchased") && !scope_ok("acme/../x") && !scope_ok("/abs") && !scope_ok("a//b")
        );
    }

    /// The owner's example: org-wide viewers, a project's editors, and `purchased/` restricted to
    /// team buyers: the grants above stop at it, the buyers' grant inside counts.
    #[test]
    fn inheritance_restriction_teams_and_the_why() {
        let (s, d) = sharing("model");
        let owner = p(1, SiteRole::Owner);
        let buyers = s.team_add(&owner, "buyers").unwrap();
        s.team_member(&owner, buyers, 4, true, "cy").unwrap();
        s.grant(&owner, "", Who::Account(2), Role::Viewer, "ada").unwrap();
        s.grant(&owner, "acme", Who::Account(3), Role::Editor, "bo")
            .unwrap();
        s.grant(
            &owner,
            "acme/purchased",
            Who::Team(buyers),
            Role::Editor,
            "buyers",
        )
        .unwrap();
        s.restrict(&owner, "acme/purchased", true).unwrap();
        let (ada, bo, cy) = (
            p(2, SiteRole::Member),
            p(3, SiteRole::Member),
            p(4, SiteRole::Member),
        );
        assert_eq!(s.role(&ada, "acme/frame.fg"), Some(Role::Viewer));
        assert_eq!(s.role(&bo, "acme/frame.fg"), Some(Role::Editor));
        assert_eq!(s.role(&cy, "acme/frame.fg"), None, "cy is only a buyer");
        // inside the restricted folder: only the buyers
        assert_eq!(s.role(&ada, "acme/purchased/bolt.fg"), None);
        assert_eq!(s.role(&bo, "acme/purchased/bolt.fg"), None);
        assert_eq!(s.role(&cy, "acme/purchased/bolt.fg"), Some(Role::Editor));
        assert_eq!(
            s.role(&owner, "acme/purchased/bolt.fg"),
            Some(Role::Admin),
            "a site owner"
        );
        // the highest of several grants
        s.grant(&owner, "acme", Who::Account(2), Role::Commenter, "ada")
            .unwrap();
        assert_eq!(s.role(&ada, "acme/frame.fg"), Some(Role::Commenter));
        // the why
        let accounts = vec![
            (1, "own".to_string(), SiteRole::Owner),
            (2, "ada".to_string(), SiteRole::Member),
            (3, "bo".to_string(), SiteRole::Member),
            (4, "cy".to_string(), SiteRole::Member),
        ];
        let why = s.why(&owner, "acme/purchased/bolt.fg", &accounts).unwrap();
        // the grants the restriction cuts: ada's and bo's at acme, for an admin of the path
        let cut = forge_sync::wire::write(why.get("cut").unwrap());
        assert!(
            cut.contains("\"name\":\"ada\"") && cut.contains("\"name\":\"bo\"") && !cut.contains("cy"),
            "{cut}"
        );
        let w = forge_sync::wire::write(&Json::obj(vec![
            ("restricted_at", why.get("restricted_at").unwrap().clone()),
            ("people", why.get("people").unwrap().clone()),
        ]));
        assert!(w.contains("\"restricted_at\":\"acme/purchased\""), "{w}");
        assert!(
            w.contains("\"name\":\"cy\"") && w.contains("\"team\":\"buyers\""),
            "{w}"
        );
        assert!(
            !w.contains("\"name\":\"ada\"") && !w.contains("\"name\":\"bo\""),
            "{w}"
        );
        // a member manages nothing; an admin of acme manages acme but not the server
        assert!(matches!(
            s.grant(&bo, "acme", Who::Account(4), Role::Viewer, "cy"),
            Err(ShareError::Forbidden(_))
        ));
        s.grant(&owner, "acme", Who::Account(3), Role::Admin, "bo")
            .unwrap();
        s.grant(&bo, "acme", Who::Account(4), Role::Viewer, "cy").unwrap();
        assert!(matches!(
            s.grant(&bo, "", Who::Account(4), Role::Viewer, "cy"),
            Err(ShareError::Forbidden(_))
        ));
        // bo, an admin of acme, does not reach into the restricted folder either
        assert!(matches!(
            s.grant(&bo, "acme/purchased", Who::Account(3), Role::Viewer, "bo"),
            Err(ShareError::Forbidden(_))
        ));
        // stored and read back; the audit chain holds and shows a tampered record
        let again = Sharing::open(Box::new(FileShareDb::new(d.clone()))).unwrap();
        assert_eq!(again.model(), s.model());
        let log = s.audit_log(&owner, 0, 100).unwrap();
        assert_eq!(verify_chain(&log), Ok(log.len()));
        assert!(
            log.iter()
                .any(|a| a.action == "restrict" && a.detail == "acme/purchased")
        );
        let mut bad = log.clone();
        bad[2].detail = "something else".into();
        assert_eq!(verify_chain(&bad), Err(3));
        assert!(matches!(s.audit_log(&cy, 0, 10), Err(ShareError::Forbidden(_))));
        let _ = std::fs::remove_dir_all(d);
    }
}
