//! Invites (research/hosted/HOME.md §5, §7): an admin makes an invite for a person who has no
//! account yet (a name, a site role, optional teams and grants), and hands its one-time code (or
//! the link carrying it) over by their own channel; there is no email. Using the code sets a
//! password and makes the account with exactly the invite's teams and grants, at once.
//!
//! - **The code** is reset codes' machinery (accounts.rs): 256 random bits, kept as its SHA-256
//!   only, single use (a second acceptance finds it gone), expiring ([`DAYS`] by default, at most
//!   [`MAX_DAYS`]), and never a sign-in token (`fgi_`).
//! - **Who may invite**: a site owner or admin, anyone; an admin by a grant (of a folder, or of
//!   the whole server), only with grants at scopes they administer, at least one, and teams only
//!   when they administer the whole server (sharing.rs: teams are the org's). A site role above
//!   member is an owner's to give (as for accounts made directly). The rule is
//!   research/hosted/lean/Grants.lean's `invite_within` and `accept_exact`.
//! - **Accepting** checks the rule again with the inviter as they are now (a demoted or disabled
//!   inviter's invite no longer holds), then makes the account and applies its teams and grants
//!   in one change of the sharing model; if that fails, the account is removed and the invite is
//!   pending again: nothing is left half done.
//! - Every invite made, revoked and accepted is audited.

use crate::accounts::{Account, Accounts, AuthError, Invite, Principal, SiteRole, TokenKind};
use crate::sharing::{Model, Role, Sharing, scope_ok};
use forge_agent::json::Json;

/// An invite's life when the asker does not say.
pub const DAYS: u64 = 7;
/// The longest an invite may live.
pub const MAX_DAYS: u64 = 30;

/// A refusal: the HTTP status and the sentence.
pub type Refusal = (u16, String);

fn auth(e: AuthError) -> Refusal {
    if let AuthError::Store(why) = &e {
        eprintln!("forge-server: accounts: {why}");
        return (500, "the account store failed".into());
    }
    (e.status(), e.text())
}

fn no(code: u16, why: impl Into<String>) -> Refusal {
    (code, why.into())
}

/// What an invite asks for, as sent.
#[derive(Clone, Debug, PartialEq)]
pub struct Ask {
    pub name: String,
    pub role: SiteRole,
    pub teams: Vec<String>,
    pub grants: Vec<(String, Role)>,
    pub days: u64,
}

impl Ask {
    /// `{name, role?, teams?: [NAME], grants?: [{scope, role}], days?}`.
    pub fn from_json(j: &Json) -> Result<Ask, Refusal> {
        let s = |k: &str| j.get(k).and_then(Json::str).map(str::to_string);
        let name = s("name").unwrap_or_default();
        let role = SiteRole::parse(&s("role").unwrap_or_else(|| "member".into()))
            .ok_or_else(|| no(400, "role is member, admin or owner"))?;
        let mut teams = vec![];
        if let Some(ts) = j.get("teams").filter(|t| !matches!(t, Json::Null)) {
            for t in crate::util::arr(ts).ok_or_else(|| no(400, "teams is a list of team names"))? {
                teams.push(
                    t.str()
                        .ok_or_else(|| no(400, "teams is a list of team names"))?
                        .to_string(),
                );
            }
        }
        let mut grants = vec![];
        if let Some(gs) = j.get("grants").filter(|g| !matches!(g, Json::Null)) {
            let bad = || no(400, "grants is a list of {scope, role}");
            for g in crate::util::arr(gs).ok_or_else(bad)? {
                let scope = g.get("scope").and_then(Json::str).ok_or_else(bad)?;
                let scope = scope.trim_matches('/').to_string();
                if !scope_ok(&scope) {
                    return Err(no(400, format!("{scope:?} is not a folder of this server")));
                }
                let role = g
                    .get("role")
                    .and_then(Json::str)
                    .and_then(Role::parse)
                    .ok_or_else(|| no(400, "a grant's role is viewer, commenter, editor or admin"))?;
                grants.retain(|(s, _): &(String, Role)| *s != scope);
                grants.push((scope, role));
            }
        }
        let days = match j.get("days").and_then(Json::num) {
            None => DAYS,
            Some(d) if d >= 1.0 && d <= MAX_DAYS as f64 => d as u64,
            Some(_) => return Err(no(400, format!("days is 1 to {MAX_DAYS}"))),
        };
        Ok(Ask {
            name,
            role,
            teams,
            grants,
            days,
        })
    }
}

/// Why `by` may not make (or may no longer hold) an invite giving `role`, `teams` and `grants`,
/// if not. `model`: sharing's, None when sharing is off.
pub fn may_invite(
    by: &Principal,
    model: Option<&Model>,
    role: SiteRole,
    teams: &[u64],
    grants: &[(String, Role)],
) -> Result<(), Refusal> {
    if role > SiteRole::Member && by.role < SiteRole::Owner {
        return Err(no(403, "Only an owner invites an owner or an admin."));
    }
    let Some(m) = model else {
        if by.role < SiteRole::Admin {
            return Err(no(403, "Only an owner or admin invites people."));
        }
        if !teams.is_empty() || !grants.is_empty() {
            return Err(no(
                400,
                "Sharing is off on this server: an invite here has no teams or grants.",
            ));
        }
        return Ok(());
    };
    if by.role >= SiteRole::Admin {
        return Ok(());
    }
    let admin = |scope: &str| m.role(by, scope) == Some(Role::Admin);
    if grants.is_empty() {
        return Err(no(
            403,
            "You can invite someone into the folders you administer: add a grant in one of them.",
        ));
    }
    if let Some((scope, _)) = grants.iter().find(|(s, _)| !admin(s)) {
        let at = if scope.is_empty() {
            "the whole server".to_string()
        } else {
            scope.clone()
        };
        return Err(no(
            403,
            format!("You can't grant at {at}: you're not an admin there. Ask an admin of it."),
        ));
    }
    if !teams.is_empty() && !admin("") {
        return Err(no(
            403,
            "Only an admin of the whole server puts people in teams: leave the teams out, or ask one.",
        ));
    }
    Ok(())
}

/// The team ids of `names` (case-insensitive), or which one there is not.
fn team_ids(m: Option<&Model>, names: &[String]) -> Result<Vec<u64>, Refusal> {
    names
        .iter()
        .map(|n| {
            m.and_then(|m| m.teams.iter().find(|t| t.name.eq_ignore_ascii_case(n)))
                .map(|t| t.id)
                .ok_or_else(|| no(400, format!("There is no team {n}.")))
        })
        .collect()
}

fn team_names(m: Option<&Model>, ids: &[u64]) -> Vec<String> {
    ids.iter()
        .map(|id| {
            m.and_then(|m| m.teams.iter().find(|t| t.id == *id))
                .map_or_else(|| format!("team {id}"), |t| t.name.clone())
        })
        .collect()
}

/// What an invite gives, in a line (the audit's detail).
fn gives(i: &Invite, m: Option<&Model>) -> String {
    let mut out = i.role.word().to_string();
    let teams = team_names(m, &i.teams);
    if !teams.is_empty() {
        out.push_str(&format!("; teams {}", teams.join(", ")));
    }
    if !i.grants.is_empty() {
        let gs: Vec<String> = i
            .grants
            .iter()
            .map(|(s, r)| format!("{} at {}", r.word(), if s.is_empty() { "/" } else { s }))
            .collect();
        out.push_str(&format!("; {}", gs.join(", ")));
    }
    out
}

/// An invite as listed (never its code).
pub fn invite_json(i: &Invite, m: Option<&Model>, by: &str) -> Json {
    Json::obj(vec![
        ("id", (i.id as f64).into()),
        ("name", i.name.as_str().into()),
        ("role", i.role.word().into()),
        (
            "teams",
            Json::Arr(team_names(m, &i.teams).into_iter().map(Json::from).collect()),
        ),
        (
            "grants",
            Json::Arr(
                i.grants
                    .iter()
                    .map(|(s, r)| Json::obj(vec![("scope", s.as_str().into()), ("role", r.word().into())]))
                    .collect(),
            ),
        ),
        ("by", by.into()),
        ("created", (i.created as f64).into()),
        ("expires", (i.expires as f64).into()),
    ])
}

/// `by` may see and revoke invites: a site owner or admin (every invite), or an admin by a grant
/// (the invites they made).
fn may_manage(by: &Principal, sh: Option<&Sharing>, i: Option<&Invite>) -> bool {
    by.role >= SiteRole::Admin
        || (sh.is_some_and(|sh| {
            let m = sh.model();
            m.role(by, "") == Some(Role::Admin)
                || m.grants.iter().any(|g| m.role(by, &g.scope) == Some(Role::Admin))
        }) && i.is_none_or(|i| i.by == by.account))
}

/// `POST /api/invites`: the invite made; its code (shown once) and its expiry (unix seconds).
/// `link`: the server's address the link is made from (None: no link, the code only). Returns the
/// answer and the audit's (target, detail).
pub fn create(
    accounts: &Accounts,
    sh: Option<&Sharing>,
    by: &Principal,
    ask: &Ask,
    link: Option<&str>,
) -> Result<(Json, String), Refusal> {
    let model = sh.map(Sharing::model);
    let teams = team_ids(model.as_ref(), &ask.teams)?;
    may_invite(by, model.as_ref(), ask.role, &teams, &ask.grants)?;
    let now = crate::util::now_s();
    let (code, inv) = accounts
        .invite_add(Invite {
            id: 0,
            sha: [0; 32],
            name: ask.name.clone(),
            role: ask.role,
            teams,
            grants: ask.grants.clone(),
            by: by.account,
            created: now,
            expires: now + ask.days * 86400,
        })
        .map_err(auth)?;
    let mut j = invite_json(&inv, model.as_ref(), &by.name);
    if let Json::Obj(f) = &mut j {
        f.push(("code".into(), code.as_str().into()));
        f.push((
            "link".into(),
            link.map_or(Json::Null, |base| {
                format!("{}/console/?home=invite#code={code}", base.trim_end_matches('/')).into()
            }),
        ));
    }
    Ok((j, gives(&inv, model.as_ref())))
}

/// `GET /api/invites`: the pending invites `by` may see.
pub fn list(accounts: &Accounts, sh: Option<&Sharing>, by: &Principal) -> Result<Json, Refusal> {
    if !may_manage(by, sh, None) {
        return Err(no(403, "Only an admin sees invites."));
    }
    let model = sh.map(Sharing::model);
    let all = accounts.invites().map_err(auth)?;
    let names = accounts
        .list(&Principal {
            role: SiteRole::Owner,
            ..by.clone()
        })
        .map_err(auth)?;
    let name_of = |id: u64| {
        names
            .iter()
            .find(|a| a.id == id)
            .map_or_else(|| format!("account {id}"), |a| a.name.clone())
    };
    Ok(Json::obj(vec![(
        "invites",
        Json::Arr(
            all.iter()
                .filter(|i| may_manage(by, sh, Some(i)))
                .map(|i| invite_json(i, model.as_ref(), &name_of(i.by)))
                .collect(),
        ),
    )]))
}

/// `POST /api/invites/ID/revoke`: the invite's code dies. Returns the invite's name (the audit's
/// target).
pub fn revoke(accounts: &Accounts, sh: Option<&Sharing>, by: &Principal, id: u64) -> Result<String, Refusal> {
    let all = accounts.invites().map_err(auth)?;
    let i = all
        .iter()
        .find(|i| i.id == id)
        .filter(|i| may_manage(by, sh, Some(i)))
        .ok_or_else(|| no(404, "There is no such pending invite."))?;
    if !accounts.invite_revoke(i.id).map_err(auth)? {
        return Err(no(404, "There is no such pending invite."));
    }
    Ok(i.name.clone())
}

/// `POST /api/invites/accept {code, password}` (no sign-in): the account made with the invite's
/// site role, teams and grants, or nothing at all. Without sharing the acceptance is not
/// audited (there is no audit log then), as no other change is.
pub fn accept(
    accounts: &Accounts,
    sh: Option<&Sharing>,
    code: &str,
    password: &str,
) -> Result<Account, Refusal> {
    let gone = || {
        no(
            401,
            "This invite isn't valid: it was used, revoked or has expired. Ask for a new one.",
        )
    };
    let inv = accounts.invite_by_code(code).map_err(|e| match e {
        AuthError::Denied => gone(),
        e => auth(e),
    })?;
    // the rule again, with the inviter as they are now
    let inviter = accounts
        .account(inv.by)
        .map_err(auth)?
        .filter(|a| !a.disabled)
        .ok_or_else(|| {
            no(
                403,
                "This invite no longer holds: the account that made it is gone or disabled. Ask for a new one.",
            )
        })?;
    let p = Principal {
        account: inviter.id,
        name: inviter.name.clone(),
        role: inviter.role,
        via: TokenKind::Device,
        token: 0,
    };
    let model = sh.map(Sharing::model);
    if may_invite(&p, model.as_ref(), inv.role, &inv.teams, &inv.grants).is_err() {
        return Err(no(
            403,
            format!(
                "This invite no longer holds: {} can no longer give what it grants. Ask for a new one.",
                inviter.name
            ),
        ));
    }
    if let Some(m) = &model
        && inv.teams.iter().any(|t| !m.teams.iter().any(|x| x.id == *t))
    {
        return Err(no(
            409,
            "A team this invite puts you in is gone. Ask for a new invite.",
        ));
    }
    let a = accounts.invite_take(&inv, password).map_err(|e| match e {
        AuthError::Denied => gone(),
        e => auth(e),
    })?;
    if let Some(sh) = sh {
        let detail = format!("invited by {}: {}", inviter.name, gives(&inv, model.as_ref()));
        if let Err(e) = sh.admit(a.id, &a.name, &inv.teams, &inv.grants, &detail) {
            if let Err(u) = accounts.invite_undo(a.id, &inv) {
                eprintln!("forge-server: invite {}: undo: {}", inv.id, u.text());
            }
            eprintln!("forge-server: invite {}: {}", inv.id, e.text());
            return Err(no(
                500,
                "Your account could not be given its access, so it was not made. Try again.",
            ));
        }
    }
    Ok(a)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sharing::{Grant, Team, Who};

    fn p(account: u64, role: SiteRole) -> Principal {
        Principal {
            account,
            name: format!("a{account}"),
            role,
            via: TokenKind::Session,
            token: 0,
        }
    }

    fn model() -> Model {
        Model {
            teams: vec![Team {
                id: 9,
                name: "machining".into(),
                members: vec![],
            }],
            grants: vec![
                Grant {
                    id: 1,
                    scope: "acme".into(),
                    who: Who::Account(2),
                    role: Role::Admin,
                },
                Grant {
                    id: 2,
                    scope: "".into(),
                    who: Who::Account(3),
                    role: Role::Admin,
                },
                Grant {
                    id: 3,
                    scope: "acme".into(),
                    who: Who::Account(4),
                    role: Role::Editor,
                },
            ],
            restricted: vec!["acme/secret".into()],
            next: 10,
        }
    }

    #[test]
    fn who_may_invite_what() {
        let m = model();
        let g = |s: &str, r| vec![(s.to_string(), r)];
        // site roles above member: an owner's
        assert!(may_invite(&p(1, SiteRole::Owner), Some(&m), SiteRole::Admin, &[], &[]).is_ok());
        assert_eq!(
            may_invite(&p(1, SiteRole::Admin), Some(&m), SiteRole::Admin, &[], &[])
                .unwrap_err()
                .0,
            403
        );
        // a site admin: anything for a member
        assert!(
            may_invite(
                &p(1, SiteRole::Admin),
                Some(&m),
                SiteRole::Member,
                &[9],
                &g("other", Role::Admin)
            )
            .is_ok()
        );
        // a folder admin: grants in their folder (and below), not above, not elsewhere; no teams
        let fa = p(2, SiteRole::Member);
        assert!(may_invite(&fa, Some(&m), SiteRole::Member, &[], &g("acme", Role::Editor)).is_ok());
        assert!(may_invite(&fa, Some(&m), SiteRole::Member, &[], &g("acme/x", Role::Admin)).is_ok());
        let e = may_invite(&fa, Some(&m), SiteRole::Member, &[], &g("other", Role::Viewer)).unwrap_err();
        assert!(e.1.contains("other") && e.1.contains("not an admin"), "{e:?}");
        assert!(may_invite(&fa, Some(&m), SiteRole::Member, &[], &g("", Role::Viewer)).is_err());
        assert!(may_invite(&fa, Some(&m), SiteRole::Member, &[9], &g("acme", Role::Viewer)).is_err());
        // a restriction cuts their admin grant as it cuts any other
        assert!(
            may_invite(
                &fa,
                Some(&m),
                SiteRole::Member,
                &[],
                &g("acme/secret", Role::Viewer)
            )
            .is_err()
        );
        // with no grant at all: not theirs to make
        assert!(may_invite(&fa, Some(&m), SiteRole::Member, &[], &[]).is_err());
        // an org admin by grant: teams too
        assert!(
            may_invite(
                &p(3, SiteRole::Member),
                Some(&m),
                SiteRole::Member,
                &[9],
                &g("x", Role::Viewer)
            )
            .is_ok()
        );
        // an editor is not an admin
        assert!(
            may_invite(
                &p(4, SiteRole::Member),
                Some(&m),
                SiteRole::Member,
                &[],
                &g("acme", Role::Viewer)
            )
            .is_err()
        );
        // sharing off: site admins only, no teams or grants
        assert!(may_invite(&p(1, SiteRole::Admin), None, SiteRole::Member, &[], &[]).is_ok());
        assert!(
            may_invite(
                &p(1, SiteRole::Admin),
                None,
                SiteRole::Member,
                &[],
                &g("a", Role::Viewer)
            )
            .is_err()
        );
        assert!(may_invite(&fa, None, SiteRole::Member, &[], &[]).is_err());
    }

    #[test]
    fn the_ask_is_read_strictly() {
        let j = |t: &str| forge_sync::wire::read(t).unwrap();
        let a = Ask::from_json(&j(
            r#"{"name":"cy","grants":[{"scope":"/acme/","role":"viewer"},{"scope":"acme","role":"editor"}],"teams":["machining"]}"#,
        ))
        .unwrap();
        assert_eq!(a.role, SiteRole::Member);
        assert_eq!(a.days, DAYS);
        assert_eq!(a.grants, vec![("acme".to_string(), Role::Editor)]);
        assert_eq!(a.teams, vec!["machining".to_string()]);
        assert!(Ask::from_json(&j(r#"{"name":"cy","days":31}"#)).is_err());
        assert!(Ask::from_json(&j(r#"{"name":"cy","days":0}"#)).is_err());
        assert!(Ask::from_json(&j(r#"{"name":"cy","role":"god"}"#)).is_err());
        assert!(Ask::from_json(&j(r#"{"name":"cy","grants":[{"scope":"../x","role":"viewer"}]}"#)).is_err());
        assert!(Ask::from_json(&j(r#"{"name":"cy","grants":[{"scope":"x","role":"boss"}]}"#)).is_err());
    }
}
