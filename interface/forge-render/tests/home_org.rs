//! Home › Organization (research/hosted/HOME.md §5, §9), headless against an in-process server:
//! an owner invites cy (the link shown once, with its expiry in local time, the zone written),
//! cy accepts, the owner makes cy an admin, puts cy in a team, restricts a folder and grants cy
//! a role there, and Permissions explains why (the grant a restriction cuts too); the audit log
//! filters, its times local with the zone. A member has no Organization. An invite accepted on
//! the desktop (Account › Use an invite) makes the account and signs this computer in; a used
//! link is refused in words. At 1400×860 and 480×800; `FORGE_SHOTS=DIR` saves `home-org-*.png`
//! and `home-invite-*.png` at 2x. Tests wait on state, never on time.

use forge_render::gui::{Gui, Headless};
use forge_render::shell::home::Section;
use forge_render::shell::home::org::{Shown, Tab};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

const PLATE: &str = "shared t = 6
sketch plan(on: xy) {
  outline = rect(corner: (0, 0), size: (60, 40))
}
plate = extrude(plan, t)
";
const OWNER_PW: &str = "correct horse battery staple";
const ANA_PW: &str = "a long walk by the harbour";
const CY_PW: &str = "cy's own long password";

/// remotes.toml is the process's: one test at a time holds it.
static REMOTES: Mutex<()> = Mutex::new(());

fn scale() -> f32 {
    if std::env::var("FORGE_SHOTS").is_ok() {
        2.0
    } else {
        1.0
    }
}

fn app(size: (f32, f32)) -> Option<Headless> {
    forge_render::plat::NO_PICKER.store(true, std::sync::atomic::Ordering::Relaxed);
    match Headless::new(size, scale()) {
        Ok(mut h) => {
            for _ in 0..3 {
                h.step();
            }
            Some(h)
        }
        Err(e) => {
            eprintln!("skipped: {e}");
            None
        }
    }
}

fn shot(h: &mut Headless, name: &str) {
    let Ok(dir) = std::env::var("FORGE_SHOTS") else {
        return;
    };
    for _ in 0..20 {
        h.step();
    }
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(Path::new(&dir).join(format!("{name}.png")), h.png().unwrap()).unwrap();
}

fn wait(h: &mut Headless, what: &str, f: impl Fn(&Gui) -> bool) {
    assert!(
        h.until(f),
        "timed out: {what} (status: {}; org error {:?}, said {:?}; invite {:?})",
        h.gui.shell.status,
        h.gui.shell.home.org.error,
        h.gui.shell.home.org.said,
        h.gui.shell.home.invite.as_ref().map(|a| (&a.error, &a.made)),
    );
}

fn click(h: &mut Headless, name: &str) {
    assert!(h.click(name), "{name} is not drawn");
    h.step();
    h.step();
}

/// Clicks a field and types into it.
fn type_in(h: &mut Headless, name: &str, text: &str) {
    click(h, name);
    h.text(text);
    h.step();
}

fn org_idle(g: &Gui) -> bool {
    let o = &g.shell.home.org;
    !o.busy && o.loaded
}

struct Served {
    server: forge_server::Handle,
    url: String,
    srv: PathBuf,
    owner: forge_remote::Remote,
}

impl Served {
    fn stop(self) {
        self.server.stop();
        let _ = std::fs::remove_dir_all(&self.srv);
    }
}

/// A server with sharing: the owner, ana (a member, editor of pump). `who` signs in on this
/// computer (remotes.toml's `acme`), or no one.
fn served(tag: &str, who: Option<(&str, &str)>) -> Served {
    use forge_server::accounts::{Accounts, FileDb, SiteRole};
    use forge_server::sharing::{FileShareDb, Sharing};
    let pid = std::process::id();
    let srv = std::env::temp_dir().join(format!("fg-org-srv-{tag}-{pid}"));
    let _ = std::fs::remove_dir_all(&srv);
    std::fs::create_dir_all(srv.join("pump/purchased")).unwrap();
    std::fs::create_dir_all(srv.join("shared")).unwrap();
    for f in ["pump/frame.fg", "pump/purchased/bolt.fg", "shared/spec.fg"] {
        std::fs::write(srv.join(f), PLATE).unwrap();
    }
    let acc = Accounts::new(Box::new(
        FileDb::open(srv.join(".forgecad/server/accounts.json")).unwrap(),
    ));
    acc.bootstrap("owner", OWNER_PW).unwrap();
    let (_, own) = acc.sign_in("owner", OWNER_PW, "127.0.0.1", "test").unwrap();
    acc.create(&own, "ana", SiteRole::Member, Some(ANA_PW)).unwrap();
    let mut c = forge_server::Config::new(srv.clone(), vec![]);
    c.accounts = Some(Arc::new(acc));
    c.sharing = Some(Arc::new(
        Sharing::open(Box::new(FileShareDb::new(srv.join(".forgecad/server")))).unwrap(),
    ));
    let server = forge_server::start_on(std::net::TcpListener::bind("127.0.0.1:0").unwrap(), c).unwrap();
    let url = format!("ws://{}/sync", server.addr);
    let owner = forge_remote::Remote {
        name: "acme".into(),
        url: url.clone(),
        token: forge_remote::sign_in(&url, None, "owner", OWNER_PW).unwrap().0,
        ca: None,
    };
    let (st, why) = forge_remote::http_send(
        &owner,
        "POST",
        "/api/sharing/grants",
        Some(r#"{"scope":"pump","name":"ana","role":"editor"}"#),
    )
    .unwrap();
    assert_eq!(st, 200, "{why}");
    let user = std::env::temp_dir().join(format!("fg-org-remotes-{tag}-{pid}/remotes.toml"));
    let _ = std::fs::remove_dir_all(user.parent().unwrap());
    forge_remote::set_user_file(Some(user));
    if let Some((name, pw)) = who {
        let (token, _) = forge_remote::sign_in(&url, None, name, pw).unwrap();
        forge_remote::remember("acme", &url, &token, None, Path::new("")).unwrap();
    }
    Served {
        server,
        url,
        srv,
        owner,
    }
}

fn api(r: &forge_remote::Remote, method: &str, path: &str, body: &str) -> forge_agent::json::Json {
    let (st, got) = forge_remote::http_send(r, method, path, Some(body)).unwrap();
    assert_eq!(st, 200, "{path}: {got}");
    forge_agent::json::Json::parse(&got).unwrap()
}

/// Organization, open and loaded.
fn to_org(h: &mut Headless) {
    wait(h, "Organization in the nav", |g| {
        g.shell.place("home:nav:org").is_some()
    });
    click(h, "home:nav:org");
    wait(h, "the organization loaded", org_idle);
    assert_eq!(h.gui.shell.home.section, Section::Org);
}

fn invite_cy(h: &mut Headless) -> (String, u64) {
    click(h, "org:tab:invites");
    type_in(h, "org:invite:name", "cy");
    click(h, "org:invite:folder:pump");
    click(h, "org:invite:grant_role:editor");
    click(h, "org:invite:grant:add");
    assert_eq!(
        h.gui.shell.home.org.invite.grants,
        [("pump".to_string(), "editor".to_string())]
    );
    click(h, "org:invite:make");
    wait(h, "the invite's link", |g| {
        g.shell.home.org.shown.is_some() && org_idle(g)
    });
    match h.gui.shell.home.org.shown.clone().unwrap() {
        Shown::Invite {
            link, expires, name, ..
        } => {
            assert_eq!(name, "cy");
            (link, expires)
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn invite_accept_role_team_grant_and_why() {
    let _one = REMOTES.lock().unwrap_or_else(|e| e.into_inner());
    let s = served("flow", Some(("owner", OWNER_PW)));
    let Some(mut h) = app((1400.0, 860.0)) else {
        s.stop();
        return;
    };
    to_org(&mut h);
    let members = |g: &Gui| -> Vec<(String, String)> {
        g.shell
            .home
            .org
            .data
            .as_ref()
            .and_then(|d| d.members.as_ref().ok())
            .map(|m| m.iter().map(|m| (m.name.clone(), m.role.clone())).collect())
            .unwrap_or_default()
    };
    assert!(members(&h.gui).contains(&("ana".into(), "member".into())));
    assert!(h.placed("org:member:enabled:ana").is_some());
    // the owner can't change their own role, or disable themself: off, saying why
    assert!(h.placed("org:member:role:owner:member").is_some());
    shot(&mut h, "home-org-members");

    // the invite: a link shown once, its expiry in local time with the zone written
    let (link, expires) = invite_cy(&mut h);
    let base = format!("http://{}", s.server.addr);
    assert!(
        link.starts_with(&format!("{base}/console/?home=invite#code=fgi_")),
        "{link}"
    );
    let words = forge_render::shell::home::when::expires(expires);
    assert!(words.starts_with("Expires ") && words.contains(':'), "{words}");
    let (_, zone) = forge_render::shell::home::when::zone_at(expires);
    assert!(words.ends_with(&zone), "{words} names its zone {zone}");
    assert!(h.placed("org:secret:expires").is_some());
    assert!(h.placed("org:secret:copy").is_some());
    wait(&mut h, "cy pending", |g| {
        g.shell
            .home
            .org
            .data
            .as_ref()
            .and_then(|d| d.invites.as_ref().ok())
            .is_some_and(|i| i.iter().any(|i| i.name == "cy"))
    });
    assert!(h.placed("org:invite:pending:cy").is_some());
    shot(&mut h, "home-org-invite");
    click(&mut h, "org:secret:done");
    assert!(h.gui.shell.home.org.shown.is_none(), "shown once: gone when done");

    // cy accepts with the link's code
    let code = link.split("#code=").nth(1).unwrap();
    let anon = forge_remote::Remote {
        name: String::new(),
        url: s.url.clone(),
        token: String::new(),
        ca: None,
    };
    let j = api(
        &anon,
        "POST",
        "/api/invites/accept",
        &format!(r#"{{"code":"{code}","password":"{CY_PW}"}}"#),
    );
    assert_eq!(j.get("name").and_then(|n| n.str()), Some("cy"));

    // set cy's role: an admin
    click(&mut h, "org:tab:members");
    click(&mut h, "org:refresh");
    wait(&mut h, "cy a member", |g| {
        org_idle(g) && members(g).contains(&("cy".into(), "member".into()))
    });
    click(&mut h, "org:member:role:cy:admin");
    wait(&mut h, "cy an admin", |g| {
        org_idle(g) && members(g).contains(&("cy".into(), "admin".into()))
    });
    assert_eq!(
        h.gui.shell.home.org.said.as_deref(),
        Some("cy is now an admin on acme.")
    );
    let me = api(&s.owner, "GET", "/api/accounts", "{}");
    assert!(format!("{me}").contains(r#""name":"cy","role":"admin""#), "{me}");

    // a team: machining, cy in it
    click(&mut h, "org:tab:teams");
    type_in(&mut h, "org:team:new:name", "machining");
    click(&mut h, "org:team:new");
    wait(&mut h, "machining made", |g| {
        org_idle(g) && g.shell.place("org:team:machining").is_some()
    });
    type_in(&mut h, "org:team:machining:name", "cy");
    click(&mut h, "org:team:machining:add");
    wait(&mut h, "cy in machining", |g| {
        org_idle(g)
            && g.shell.home.org.data.as_ref().is_some_and(|d| {
                d.members
                    .as_ref()
                    .is_ok_and(|m| m.iter().any(|m| m.name == "cy" && m.teams == ["machining"]))
            })
    });
    h.step();
    assert!(h.placed("org:team:machining:out:cy").is_some());
    shot(&mut h, "home-org-teams");

    // sharing: pump/purchased restricted, cy a viewer there; ana's editor grant at pump cut
    click(&mut h, "org:tab:sharing");
    click(&mut h, "org:folder:pump/purchased");
    click(&mut h, "org:sharing:restrict");
    wait(&mut h, "purchased restricted", |g| {
        org_idle(g)
            && g.shell
                .home
                .org
                .data
                .as_ref()
                .is_some_and(|d| d.model.as_ref().is_ok_and(|m| m.restricted == ["pump/purchased"]))
    });
    type_in(&mut h, "org:grant:name", "cy");
    click(&mut h, "org:grant:role:viewer");
    click(&mut h, "org:grant:make");
    wait(&mut h, "cy's grant", |g| {
        org_idle(g)
            && g.shell.home.org.data.as_ref().is_some_and(|d| {
                d.model.as_ref().is_ok_and(|m| {
                    m.grants
                        .iter()
                        .any(|x| x.scope == "pump/purchased" && x.role == "viewer")
                })
            })
    });
    h.step();
    assert!(
        h.placed("org:folder:restricted:pump/purchased").is_some(),
        "the restricted badge"
    );
    assert!(h.placed("org:sharing:restricted").is_some());
    assert!(
        h.placed("org:grant:cut:ana").is_some(),
        "ana's grant from above is cut"
    );
    assert!(h.placed("org:grant:revoke:cy:viewer").is_some());
    shot(&mut h, "home-org-sharing");

    // effective permissions: why cy is a viewer of pump/purchased/bolt.fg, and ana is not
    click(&mut h, "org:tab:why");
    type_in(&mut h, "org:why:path", "pump/purchased/bolt.fg");
    click(&mut h, "org:why:who:cy");
    click(&mut h, "org:why:ask");
    wait(&mut h, "the explanation", |g| {
        g.shell.home.org.why.is_some() && org_idle(g)
    });
    let w = h.gui.shell.home.org.why.clone().unwrap();
    assert_eq!(w.restricted_at.as_deref(), Some("pump/purchased"));
    let cy = w.people.iter().find(|p| p.0 == "cy").unwrap();
    // cy is a site admin now: admin everywhere, and the viewer grant is a reason too
    assert_eq!(cy.1, "admin");
    assert!(
        cy.2.iter()
            .any(|r| r == "the account was granted viewer at pump/purchased/"),
        "{:?}",
        cy.2
    );
    assert!(
        cy.2.iter().any(|r| r.contains("site owner or admin")),
        "{:?}",
        cy.2
    );
    assert!(
        w.cut
            .iter()
            .any(|c| c.0 == "ana" && c.1 == "editor" && c.2 == "pump"),
        "{:?}",
        w.cut
    );
    h.step();
    assert!(h.placed("org:why:person:cy").is_some());
    assert!(h.placed("org:why:person:ana").is_none(), "only cy, as asked");
    assert!(h.placed("org:why:cut:ana").is_some());
    assert!(h.placed("org:why:restricted").is_some());
    shot(&mut h, "home-org-why");
    click(&mut h, "org:why:who:ana");
    h.step();
    assert!(
        h.placed("org:why:verdict").is_some(),
        "ana cannot see it, said so"
    );

    // the audit log: everything done, the chain holding; filtered by who and what; local times
    click(&mut h, "org:tab:audit");
    click(&mut h, "org:refresh");
    wait(&mut h, "the audit log", org_idle);
    let records = |g: &Gui| -> Vec<forge_render::shell::home::org::Record> {
        g.shell
            .home
            .org
            .data
            .as_ref()
            .and_then(|d| d.audit.as_ref().ok())
            .map(|a| a.1.clone())
            .unwrap_or_default()
    };
    let all = records(&h.gui);
    for a in [
        "invite-add",
        "invite-accept",
        "account-role",
        "team-add",
        "team-join",
        "restrict",
        "grant",
    ] {
        assert!(
            all.iter().any(|r| r.action == a),
            "the log has {a}: {:?}",
            all.iter().map(|r| &r.action).collect::<Vec<_>>()
        );
    }
    assert!(
        h.gui
            .shell
            .home
            .org
            .data
            .as_ref()
            .unwrap()
            .audit
            .as_ref()
            .unwrap()
            .0,
        "the chain holds"
    );
    assert!(h.placed("org:audit:chain").is_some());
    type_in(&mut h, "org:audit:who", "owner");
    type_in(&mut h, "org:audit:what", "invite");
    click(&mut h, "org:audit:when:last_day");
    let f = h.gui.shell.home.org.filter.clone();
    let now = forge_render::shell::home::now_s();
    let kept: Vec<_> = all.iter().filter(|r| f.keeps(r, now)).collect();
    assert!(
        !kept.is_empty()
            && kept
                .iter()
                .all(|r| r.actor == "owner" && r.action.starts_with("invite"))
    );
    let first = kept[0];
    assert!(h.placed(&format!("org:audit:row:{}", first.seq)).is_some());
    // in words, the code on hover; the expiry a date with its zone, not seconds since 1970
    let invited = kept.iter().find(|r| r.action == "invite-add").unwrap();
    let (what, detail) = forge_render::shell::home::org::audit_words(invited, None);
    assert_eq!(what, "Invited cy");
    assert!(
        detail.contains(&format!(
            "expires {}",
            forge_render::shell::home::when::local(invited.at + 7 * 86_400)
                .split(',')
                .next()
                .unwrap()
        )),
        "{detail}"
    );
    assert!(
        !detail.split(' ').any(|w| w
            .trim_end_matches(';')
            .parse::<u64>()
            .is_ok_and(|n| n > 1_000_000_000)),
        "{detail}"
    );
    assert!(h.placed(&format!("org:audit:what:{}", invited.seq)).is_some());
    let shown = forge_render::shell::home::when::local(first.at);
    let (_, zone) = forge_render::shell::home::when::zone_at(first.at);
    assert!(shown.ends_with(&format!(" {zone}")), "{shown}");
    // a record filtered out isn't drawn
    let other = all.iter().find(|r| r.action == "team-add").unwrap();
    assert!(h.placed(&format!("org:audit:row:{}", other.seq)).is_none());
    shot(&mut h, "home-org-audit");
    drop(h);
    s.stop();
}

#[test]
fn a_member_has_no_organization_nor_server_settings() {
    let _one = REMOTES.lock().unwrap_or_else(|e| e.into_inner());
    let s = served("member", Some(("ana", ANA_PW)));
    let Some(mut h) = app((1400.0, 860.0)) else {
        s.stop();
        return;
    };
    wait(&mut h, "acme asked", |g| !g.shell.home.admin_pending());
    h.step();
    assert!(h.placed("home:where:acme").is_some(), "signed in");
    assert!(!h.gui.shell.home.admin_somewhere());
    assert!(h.placed("home:nav:org").is_none(), "no Organization for a member");
    // asked for anyway (a kept section, a link): Documents instead
    h.gui.shell.home.section = Section::Org;
    h.step();
    h.step();
    assert_eq!(h.gui.shell.home.section, Section::Documents);
    assert!(h.gui.shell.place("org:tab:members").is_none());
    // Settings has no Server scope for her
    click(&mut h, "home:nav:settings");
    assert!(h.placed("settings:scope:app").is_some());
    assert!(h.placed("settings:scope:server").is_none());
    drop(h);
    s.stop();
}

#[test]
fn an_invite_is_accepted_on_the_desktop_and_a_used_one_refused() {
    let _one = REMOTES.lock().unwrap_or_else(|e| e.into_inner());
    let s = served("accept", None);
    let inv = api(
        &s.owner,
        "POST",
        "/api/invites",
        r#"{"name":"dee","grants":[{"scope":"shared","role":"viewer"}]}"#,
    );
    let link = inv.get("link").and_then(|l| l.str()).unwrap().to_string();
    let Some(mut h) = app((1400.0, 860.0)) else {
        s.stop();
        return;
    };
    click(&mut h, "home:nav:account");
    click(&mut h, "empty:Use an invite");
    assert!(h.gui.shell.home.invite.is_some());
    assert!(h.placed("invite:join").is_some());
    type_in(&mut h, "invite:link", &link);
    assert_eq!(
        h.gui.shell.home.invite.as_ref().unwrap().server,
        format!("http://{}", s.server.addr)
    );
    type_in(&mut h, "invite:password", CY_PW);
    type_in(&mut h, "invite:again", "not the same at all");
    assert!(
        h.placed("invite:why").is_some(),
        "the two passwords differ, said under them"
    );
    shot(&mut h, "home-invite");
    // the second field again, right
    click(&mut h, "invite:again");
    h.key_with(egui::Key::A, egui::Modifiers::CTRL | egui::Modifiers::COMMAND);
    h.step();
    h.text(CY_PW);
    h.step();
    assert!(h.gui.shell.home.invite.as_ref().unwrap().missing().is_none());
    click(&mut h, "invite:join");
    wait(&mut h, "dee's account made and signed in", |g| {
        g.shell.home.invite.as_ref().is_some_and(|a| a.made.is_some())
    });
    assert_eq!(
        h.gui.shell.home.invite.as_ref().unwrap().made,
        Some(("dee".to_string(), "member".to_string()))
    );
    assert!(
        h.gui.shell.home.invite.as_ref().unwrap().password.is_empty(),
        "the password is dropped"
    );
    // this computer is signed in to the server now, by its host's name
    let kept = forge_remote::user_remotes();
    assert!(
        kept.iter().any(|r| r.name == "127.0.0.1" && r.signed_in()),
        "{kept:?}"
    );
    wait(&mut h, "the where row", |g| {
        g.shell.place("home:where:127.0.0.1").is_some()
    });
    shot(&mut h, "home-invite-made");
    click(&mut h, "invite:done");
    assert!(h.gui.shell.home.invite.is_none());

    // the same link again: refused, in the server's words (it says what to do)
    h.gui.shell.home.invite = Some(Default::default());
    h.step();
    type_in(&mut h, "invite:link", &link);
    type_in(&mut h, "invite:password", CY_PW);
    type_in(&mut h, "invite:again", CY_PW);
    click(&mut h, "invite:join");
    wait(&mut h, "the refusal", |g| {
        g.shell
            .home
            .invite
            .as_ref()
            .is_some_and(|a| a.error.is_some() && !a.busy)
    });
    let e = h.gui.shell.home.invite.as_ref().unwrap().error.clone().unwrap();
    assert!(
        e.contains("isn't valid") && e.ends_with("Ask for a new one."),
        "{e}"
    );
    assert!(h.placed("invite:error").is_some());
    shot(&mut h, "home-invite-refused");
    // Esc does nothing here: the page stays
    h.key(egui::Key::Escape);
    h.step();
    assert!(h.gui.shell.home.invite.is_some());
    drop(h);
    s.stop();
}

#[test]
fn organization_narrow() {
    let _one = REMOTES.lock().unwrap_or_else(|e| e.into_inner());
    let s = served("narrow", Some(("owner", OWNER_PW)));
    let Some(mut h) = app((480.0, 800.0)) else {
        s.stop();
        return;
    };
    to_org(&mut h);
    assert!(h.gui.shell.home.narrow, "the nav is chips");
    shot(&mut h, "home-org-members-narrow");
    invite_cy(&mut h);
    h.step();
    assert!(h.placed("org:secret:value").is_some());
    shot(&mut h, "home-org-invite-narrow");
    click(&mut h, "org:secret:done");
    api(
        &s.owner,
        "POST",
        "/api/sharing/restrict",
        r#"{"scope":"pump/purchased"}"#,
    );
    click(&mut h, "org:tab:sharing");
    click(&mut h, "org:refresh");
    wait(&mut h, "the tree", |g| {
        org_idle(g) && g.shell.place("org:folder:pump/purchased").is_some()
    });
    click(&mut h, "org:folder:pump/purchased");
    h.step();
    assert!(h.placed("org:folder:restricted:pump/purchased").is_some());
    shot(&mut h, "home-org-sharing-narrow");
    click(&mut h, "org:tab:audit");
    h.step();
    assert_eq!(h.gui.shell.home.org.tab, Tab::Audit);
    assert!(h.placed("org:audit:chain").is_some());
    shot(&mut h, "home-org-audit-narrow");
    drop(h);
    s.stop();
}
