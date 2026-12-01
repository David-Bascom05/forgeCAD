//! Home's H2 server API (research/hosted/HOME.md §5, §6.2, §6.3, §7) through the real server:
//! invites (made by an admin within what they administer, a one-time code that makes the account
//! with exactly its teams and grants, listed until used, revoked, a name taken refused), the
//! server's settings for its admins (storage, backups, TLS, the release key and its rotation, with
//! old releases still verifying), a project's settings and its release policy, and the app's web
//! build served as the console.
#![cfg(not(target_os = "wasi"))]

use forge_server::accounts::{Accounts, FileDb};
use forge_server::sharing::{FileShareDb, Sharing};
use forge_server::{Config, StoreKind, start_on};
use forge_sync::wire::{Down, Json, Up};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::Arc;

const PART: &str = "shared w = 40\nsketch plan(on: xy) {\n  o = rect(center: (0, 0), size: (w, 30))\n}\nbase = extrude(plan, 10)\n";
const PW: &str = "violet staircase under rain";

struct Res {
    code: u16,
    head: String,
    body: Vec<u8>,
}

impl Res {
    fn json(&self) -> Json {
        forge_sync::wire::read(std::str::from_utf8(&self.body).unwrap_or("")).unwrap_or(Json::Null)
    }
    fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }
    fn header(&self, k: &str) -> Option<String> {
        self.head.lines().find_map(|l| {
            let (n, v) = l.split_once(':')?;
            n.trim().eq_ignore_ascii_case(k).then(|| v.trim().to_string())
        })
    }
    fn error(&self) -> String {
        self.json()
            .get("error")
            .and_then(Json::str)
            .unwrap_or("")
            .to_string()
    }
}

fn raw(addr: &str, head: &str, body: &[u8]) -> Res {
    let mut s = TcpStream::connect(addr).unwrap();
    let mut all = head.as_bytes().to_vec();
    all.extend_from_slice(body);
    s.write_all(&all).unwrap();
    let mut out = vec![];
    s.read_to_end(&mut out).unwrap();
    let at = out.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
    let head = String::from_utf8_lossy(&out[..at]).into_owned();
    Res {
        code: head[9..12].parse().unwrap(),
        head,
        body: out[at + 4..].to_vec(),
    }
}

fn req(addr: &str, method: &str, path: &str, token: &str, body: Option<&str>, extra: &str) -> Res {
    let mut r = format!("{method} {path} HTTP/1.1\r\nHost: {addr}\r\n{extra}");
    if !token.is_empty() {
        r.push_str(&format!("Authorization: Bearer {token}\r\n"));
    }
    if let Some(b) = body {
        r.push_str(&format!(
            "Content-Type: application/json\r\nContent-Length: {}\r\n",
            b.len()
        ));
    }
    r.push_str("\r\n");
    raw(addr, &r, body.unwrap_or("").as_bytes())
}

fn get(addr: &str, path: &str, token: &str) -> Res {
    req(addr, "GET", path, token, None, "")
}

fn post(addr: &str, path: &str, token: &str, body: &str) -> Res {
    req(addr, "POST", path, token, Some(body), "")
}

fn put(addr: &str, path: &str, token: &str, body: &str) -> Res {
    req(addr, "PUT", path, token, Some(body), "")
}

#[track_caller]
fn ok(r: Res) -> Json {
    assert_eq!(r.code, 200, "{}", r.text());
    r.json()
}

fn sign_in(addr: &str, name: &str, pw: &str) -> String {
    let r = post(
        addr,
        "/api/signin",
        "",
        &format!(r#"{{"name":"{name}","password":"{pw}","client":"desktop"}}"#),
    );
    assert_eq!(r.code, 200, "{name}: {}", r.text());
    r.json().get("token").and_then(Json::str).unwrap().to_string()
}

fn st<'a>(j: &'a Json, k: &str) -> &'a str {
    j.get(k).and_then(Json::str).unwrap_or("")
}

fn arr(j: &Json, k: &str) -> Vec<Json> {
    forge_server::util::arr(j.get(k).unwrap()).unwrap().to_vec()
}

fn project(tag: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!("forge-home2-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    root
}

fn serve_with(root: &Path, f: impl FnOnce(&mut Config)) -> (String, forge_server::Handle) {
    let acc = Accounts::new(Box::new(
        FileDb::open(root.join(".forgecad/server/accounts.json")).unwrap(),
    ));
    acc.bootstrap("owner", PW).unwrap();
    let mut c = Config::new(root.to_path_buf(), vec![]);
    c.store = StoreKind::File;
    c.accounts = Some(Arc::new(acc));
    c.sharing = Some(Arc::new(
        Sharing::open(Box::new(FileShareDb::new(root.join(".forgecad/server")))).unwrap(),
    ));
    f(&mut c);
    let h = start_on(TcpListener::bind("127.0.0.1:0").unwrap(), c).unwrap();
    (h.addr.to_string(), h)
}

fn add(addr: &str, own: &str, name: &str, pw: &str) {
    ok(post(
        addr,
        "/api/accounts",
        own,
        &format!(r#"{{"name":"{name}","password":"{pw}"}}"#),
    ));
}

fn grant(addr: &str, own: &str, scope: &str, name: &str, role: &str) {
    ok(post(
        addr,
        "/api/sharing/grants",
        own,
        &format!(r#"{{"scope":"{scope}","name":"{name}","role":"{role}"}}"#),
    ));
}

fn audit_actions(addr: &str, own: &str) -> Vec<(String, String)> {
    let a = ok(get(addr, "/api/audit", own));
    assert_eq!(a.get("chain_ok"), Some(&Json::Bool(true)));
    arr(&a, "records")
        .iter()
        .map(|r| (st(r, "action").to_string(), st(r, "target").to_string()))
        .collect()
}

#[test]
fn an_invite_makes_the_account_with_exactly_its_teams_and_grants_once() {
    let root = project("invite");
    for d in ["acme/sub", "other"] {
        std::fs::create_dir_all(root.join(d)).unwrap();
    }
    std::fs::write(root.join("acme/frame.fg"), PART).unwrap();
    std::fs::write(root.join("other/secret.fg"), PART).unwrap();
    let (addr, h) = serve_with(&root, |_| {});
    let own = sign_in(&addr, "owner", PW);
    ok(post(&addr, "/api/teams", &own, r#"{"name":"machining"}"#));

    // the owner invites cy: a member, in machining, editor of acme
    let t0 = forge_server::util::now_s();
    let inv = ok(post(
        &addr,
        "/api/invites",
        &own,
        r#"{"name":"cy","teams":["machining"],"grants":[{"scope":"acme","role":"editor"}]}"#,
    ));
    let code = st(&inv, "code").to_string();
    assert!(code.starts_with("fgi_"), "{code}");
    assert_eq!(
        st(&inv, "link"),
        format!("http://{addr}/console/?home=invite#code={code}")
    );
    let expires = inv.get("expires").and_then(Json::num).unwrap() as u64;
    assert!(
        (t0 + 7 * 86400..=t0 + 7 * 86400 + 5).contains(&expires),
        "7 days by default"
    );
    assert_eq!((st(&inv, "role"), st(&inv, "by")), ("member", "owner"));
    // a code is never a sign-in
    assert_eq!(get(&addr, "/api/me", &code).code, 401);

    // a name taken, or already invited, is refused in words
    let r = post(&addr, "/api/invites", &own, r#"{"name":"OWNER"}"#);
    assert_eq!(r.code, 400);
    assert!(r.error().contains("taken"), "{}", r.error());
    let r = post(&addr, "/api/invites", &own, r#"{"name":"cy"}"#);
    assert!(
        r.code == 400 && r.error().contains("invite for cy already"),
        "{}",
        r.error()
    );
    assert_eq!(
        post(&addr, "/api/invites", &own, r#"{"name":"zed","days":45}"#).code,
        400
    );
    let r = post(&addr, "/api/invites", &own, r#"{"name":"zed","teams":["nope"]}"#);
    assert!(
        r.code == 400 && r.error().contains("no team nope"),
        "{}",
        r.error()
    );

    // pending: listed, never with its code
    let list = ok(get(&addr, "/api/invites", &own));
    let pending = arr(&list, "invites");
    assert_eq!(pending.len(), 1);
    assert_eq!(st(&pending[0], "name"), "cy");
    assert!(pending[0].get("code").is_none() && pending[0].get("link").is_none());
    assert_eq!(arr(&pending[0], "teams")[0].str(), Some("machining"));

    // a weak password is refused and the invite stays
    let r = post(
        &addr,
        "/api/invites/accept",
        "",
        &format!(r#"{{"code":"{code}","password":"short"}}"#),
    );
    assert_eq!(r.code, 400, "{}", r.text());
    assert_eq!(arr(&ok(get(&addr, "/api/invites", &own)), "invites").len(), 1);
    // accepted: the account, its role, team and grant, at once
    let cy_pw = "seven paper boats at noon";
    let a = ok(post(
        &addr,
        "/api/invites/accept",
        "",
        &format!(r#"{{"code":"{code}","password":"{cy_pw}"}}"#),
    ));
    assert_eq!((st(&a, "name"), st(&a, "role")), ("cy", "member"));
    // the code is dead
    let r = post(
        &addr,
        "/api/invites/accept",
        "",
        &format!(r#"{{"code":"{code}","password":"{cy_pw}"}}"#),
    );
    assert_eq!(r.code, 401);
    assert!(
        r.error().contains("used, revoked or has expired"),
        "{}",
        r.error()
    );
    assert!(arr(&ok(get(&addr, "/api/invites", &own)), "invites").is_empty());
    let cy = sign_in(&addr, "cy", cy_pw);
    let me = ok(get(&addr, "/api/files?dir=acme", &cy));
    assert_eq!(st(&me, "role"), "editor");
    assert_eq!(
        get(&addr, "/api/files?dir=other", &cy).code,
        404,
        "nothing beyond its grants"
    );
    let model = ok(get(&addr, "/api/sharing", &own));
    let cy_id = arr(&model, "accounts")
        .iter()
        .find(|a| st(a, "name") == "cy")
        .and_then(|a| a.get("id").and_then(Json::num))
        .unwrap();
    let team = arr(&model, "teams")
        .into_iter()
        .find(|t| st(t, "name") == "machining")
        .unwrap();
    assert_eq!(
        arr(&team, "members")
            .iter()
            .filter_map(Json::num)
            .collect::<Vec<_>>(),
        [cy_id]
    );
    let cy_grants: Vec<Json> = arr(&model, "grants")
        .into_iter()
        .filter(|g| st(g, "kind") == "account" && g.get("who").and_then(Json::num) == Some(cy_id))
        .collect();
    assert_eq!(cy_grants.len(), 1, "{model:?}");

    // a folder admin invites within acme only, members only, no teams
    let ada_pw = "a long walk by the harbour";
    add(&addr, &own, "ada", ada_pw);
    add(&addr, &own, "bo", "green kettle on the stove");
    grant(&addr, &own, "acme", "ada", "admin");
    let ada = sign_in(&addr, "ada", ada_pw);
    let bo = sign_in(&addr, "bo", "green kettle on the stove");
    let r = post(
        &addr,
        "/api/invites",
        &ada,
        r#"{"name":"dee","grants":[{"scope":"other","role":"viewer"}]}"#,
    );
    assert!(r.code == 403 && r.error().contains("other"), "{}", r.error());
    let r = post(
        &addr,
        "/api/invites",
        &ada,
        r#"{"name":"dee","role":"admin","grants":[{"scope":"acme","role":"viewer"}]}"#,
    );
    assert_eq!(r.code, 403, "{}", r.text());
    let r = post(
        &addr,
        "/api/invites",
        &ada,
        r#"{"name":"dee","teams":["machining"],"grants":[{"scope":"acme","role":"viewer"}]}"#,
    );
    assert_eq!(r.code, 403, "{}", r.text());
    assert_eq!(post(&addr, "/api/invites", &ada, r#"{"name":"dee"}"#).code, 403);
    let dee = ok(post(
        &addr,
        "/api/invites",
        &ada,
        r#"{"name":"dee","grants":[{"scope":"acme/sub","role":"viewer"}],"days":2}"#,
    ));
    let eve = ok(post(&addr, "/api/invites", &own, r#"{"name":"eve"}"#));
    // ada sees and revokes her own invites only; a member sees none
    let hers = arr(&ok(get(&addr, "/api/invites", &ada)), "invites");
    assert_eq!(hers.len(), 1);
    assert_eq!(st(&hers[0], "name"), "dee");
    assert_eq!(get(&addr, "/api/invites", &bo).code, 403);
    assert_eq!(
        post(
            &addr,
            "/api/invites",
            &bo,
            r#"{"name":"fay","grants":[{"scope":"acme","role":"viewer"}]}"#
        )
        .code,
        403
    );
    let eve_id = eve.get("id").and_then(Json::num).unwrap();
    assert_eq!(
        post(&addr, &format!("/api/invites/{eve_id}/revoke"), &ada, "{}").code,
        404
    );
    ok(post(&addr, &format!("/api/invites/{eve_id}/revoke"), &own, "{}"));
    let r = post(
        &addr,
        "/api/invites/accept",
        "",
        &format!(r#"{{"code":"{}","password":"{cy_pw} too"}}"#, st(&eve, "code")),
    );
    assert_eq!(r.code, 401, "revoked");

    // an inviter who is no longer an admin there: the invite no longer holds
    let model = ok(get(&addr, "/api/sharing", &own));
    let ada_id = arr(&model, "accounts")
        .iter()
        .find(|a| st(a, "name") == "ada")
        .and_then(|a| a.get("id").and_then(Json::num))
        .unwrap();
    let g = arr(&model, "grants")
        .into_iter()
        .find(|g| st(g, "kind") == "account" && g.get("who").and_then(Json::num) == Some(ada_id))
        .unwrap();
    let gid = g.get("id").and_then(Json::num).unwrap();
    ok(post(
        &addr,
        &format!("/api/sharing/grants/{gid}/revoke"),
        &own,
        "{}",
    ));
    let r = post(
        &addr,
        "/api/invites/accept",
        "",
        &format!(r#"{{"code":"{}","password":"{cy_pw} again"}}"#, st(&dee, "code")),
    );
    assert!(
        r.code == 403 && r.error().contains("no longer holds"),
        "{}",
        r.text()
    );
    assert_eq!(
        post(
            &addr,
            "/api/signin",
            "",
            &format!(r#"{{"name":"dee","password":"{cy_pw} again"}}"#)
        )
        .code,
        401,
        "no account was made"
    );

    // every step audited
    let log = audit_actions(&addr, &own);
    for (action, target) in [
        ("invite-add", "cy"),
        ("invite-accept", "cy"),
        ("invite-add", "dee"),
        ("invite-revoke", "eve"),
    ] {
        assert!(
            log.iter().any(|(a, t)| a == action && t == target),
            "{action} {target}: {log:?}"
        );
    }
    h.stop();
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn the_server_settings_are_for_site_admins_and_the_key_rotates_with_old_releases_verifying() {
    let root = project("server");
    std::fs::create_dir_all(root.join("acme")).unwrap();
    std::fs::write(root.join("acme/frame.fg"), PART).unwrap();
    let (addr, h) = serve_with(&root, |c| c.proxy = true);
    let own = sign_in(&addr, "owner", PW);
    add(&addr, &own, "bo", "green kettle on the stove");
    grant(&addr, &own, "acme", "bo", "admin");
    let bo = sign_in(&addr, "bo", "green kettle on the stove");
    // an admin by a grant is not the server's admin
    assert_eq!(get(&addr, "/api/server", &bo).code, 403);
    assert_eq!(post(&addr, "/api/server/release-key/rotate", &bo, "{}").code, 403);

    let s = ok(get(&addr, "/api/server", &own));
    assert_eq!(st(&s, "version"), forge_server::http::version());
    let storage = s.get("storage").unwrap();
    assert!(storage.get("documents").and_then(Json::num).unwrap() >= PART.len() as f64);
    for k in ["total", "logs", "marks", "thumbs", "staging", "other"] {
        assert!(storage.get("server").and_then(|x| x.get(k)).is_some(), "{k}");
    }
    assert_eq!(storage.get("free"), Some(&Json::Null));
    assert!(!st(storage, "free_why").is_empty());
    let backups = s.get("backups").unwrap();
    assert_eq!(backups.get("last"), Some(&Json::Null), "never ran");
    // the stamps backup.sh and the restore drill write
    let t = forge_server::util::now_s() - 3600;
    std::fs::write(
        root.join(".forgecad/server/backup-last.json"),
        format!("{{\"time\":{t},\"ok\":true,\"size\":4096,\"file\":\"/backup/x.dump\"}}\n"),
    )
    .unwrap();
    std::fs::write(
        root.join(".forgecad/server/restore-drill-last.json"),
        format!("{{\"time\":{t},\"ok\":false}}\n"),
    )
    .unwrap();
    let s = ok(get(&addr, "/api/server", &own));
    let last = s.get("backups").and_then(|b| b.get("last")).unwrap().clone();
    assert_eq!(last.get("ok"), Some(&Json::Bool(true)));
    assert_eq!(last.get("size").and_then(Json::num), Some(4096.0));
    assert!(last.get("age").and_then(Json::num).unwrap() >= 3600.0);
    let drill = s
        .get("backups")
        .and_then(|b| b.get("restore_drill"))
        .unwrap()
        .clone();
    assert_eq!(drill.get("ok"), Some(&Json::Bool(false)));
    // TLS: as this request reached the server (the proxy's headers believed from loopback)
    let tls = s.get("tls").unwrap();
    assert_eq!(tls.get("via_proxy"), Some(&Json::Bool(false)));
    let r = req(
        &addr,
        "GET",
        "/api/server",
        &own,
        None,
        "X-Forwarded-For: 203.0.113.9\r\nX-Forwarded-Proto: https\r\n",
    );
    let tls = ok(r).get("tls").unwrap().clone();
    assert_eq!(tls.get("via_proxy"), Some(&Json::Bool(true)));
    assert_eq!(tls.get("https"), Some(&Json::Bool(true)));
    assert_eq!(tls.get("ok"), Some(&Json::Bool(true)));
    let key = s.get("release_key").unwrap().clone();
    let fp = st(&key, "fingerprint").to_string();
    assert!(fp.starts_with("SHA256:"), "{fp}");
    assert!(key.get("created").and_then(Json::num).is_some());
    assert!(arr(&key, "retired").is_empty());

    // a release, a rotation, a second release: both verify with the allowed signers
    let (mut br, mut bw) = join(&addr, &bo, "acme/frame.fg");
    let tag1 = release(&mut br, &mut bw);
    let rot = ok(post(&addr, "/api/server/release-key/rotate", &own, "{}"));
    assert_eq!(st(&rot, "was"), fp);
    assert_ne!(st(&rot, "fingerprint"), fp);
    assert_eq!(st(&arr(&rot, "retired")[0], "fingerprint"), fp);
    let tag2 = release(&mut br, &mut bw);
    let k = ok(get(&addr, "/api/release-key", &bo));
    let signers = st(&k, "allowed_signers");
    assert_eq!(signers.lines().count(), 2, "{signers}");
    std::fs::write(root.join("allowed"), format!("{signers}\n")).unwrap();
    for tag in [&tag1, &tag2] {
        let out = std::process::Command::new("git")
            .arg("-C")
            .arg(&root)
            .args(["-c", "gpg.format=ssh", "-c", "gpg.ssh.program=ssh-keygen", "-c"])
            .arg(format!(
                "gpg.ssh.allowedSignersFile={}",
                root.join("allowed").display()
            ))
            .args(["verify-tag", tag])
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{tag}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
    assert!(
        audit_actions(&addr, &own)
            .iter()
            .any(|(a, _)| a == "release-key-rotate")
    );
    h.stop();
    let _ = std::fs::remove_dir_all(&root);
}

fn join(addr: &str, token: &str, doc: &str) -> (forge_ws::Reader, forge_ws::Writer) {
    let (mut r, mut w) = forge_ws::connect(addr, "/sync", &[], 1 << 20).unwrap();
    w.send(
        &Up::Hello {
            doc: doc.into(),
            client: "c1".into(),
            token: token.into(),
            seq: None,
            proto: forge_sync::PROTOCOL,
            kernel: forge_sync::KERNEL.into(),
        }
        .text(),
    )
    .unwrap();
    match next(&mut r) {
        Down::Welcome { .. } => (r, w),
        d => panic!("{d:?}"),
    }
}

/// The next message that is not presence or an applied op.
fn next(r: &mut forge_ws::Reader) -> Down {
    loop {
        match r.read() {
            Ok(forge_ws::Msg::Text(t)) => match Down::parse(&t).unwrap() {
                Down::Presence { .. } | Down::Applied { .. } => continue,
                d => return d,
            },
            x => panic!("{x:?}"),
        }
    }
}

/// A release sent; the answer (a tag, or the error's text as Err).
fn try_release(r: &mut forge_ws::Reader, w: &mut forge_ws::Writer) -> Result<String, String> {
    w.send(
        &Up::Release {
            reason: "first article".into(),
        }
        .text(),
    )
    .unwrap();
    match next(r) {
        Down::Released { tag, .. } => Ok(tag),
        Down::Error { text } => Err(text),
        d => panic!("{d:?}"),
    }
}

fn release(r: &mut forge_ws::Reader, w: &mut forge_ws::Writer) -> String {
    try_release(r, w).unwrap()
}

#[test]
fn project_settings_and_the_admins_only_release() {
    let root = project("settings");
    for d in ["pump", "other"] {
        std::fs::create_dir_all(root.join(d)).unwrap();
    }
    std::fs::write(root.join("pump/frame.fg"), PART).unwrap();
    let (addr, h) = serve_with(&root, |_| {});
    let own = sign_in(&addr, "owner", PW);
    for (n, role) in [("ada", "editor"), ("bo", "admin"), ("cy", "viewer")] {
        add(&addr, &own, n, "quiet harbour walk at dusk");
        grant(&addr, &own, "pump", n, role);
    }
    let [ada, bo, cy] = ["ada", "bo", "cy"].map(|n| sign_in(&addr, n, "quiet harbour walk at dusk"));
    let at = "/api/project-settings?root=pump";

    // a viewer reads the defaults; may not change them
    let s = ok(get(&addr, at, &cy));
    assert_eq!(st(&s, "release"), "anyone-editor");
    assert_eq!(st(s.get("units").unwrap(), "length"), "mm");
    assert_eq!(s.get("exists"), Some(&Json::Bool(false)));
    let r = put(&addr, at, &cy, r#"{"units":{"length":"in"}}"#);
    assert!(r.code == 403 && r.error().contains("viewer"), "{}", r.text());
    // an editor sets the units; not the release policy
    let s = ok(put(&addr, at, &ada, r#"{"units":{"length":"in","angle":"rad"}}"#));
    assert_eq!(st(s.get("units").unwrap(), "length"), "in");
    assert_eq!(arr(&s, "changed").len(), 2);
    let r = put(&addr, at, &ada, r#"{"release":"admins"}"#);
    assert!(
        r.code == 403 && r.error().contains("Only an admin of pump"),
        "{}",
        r.text()
    );
    // a bad value is refused in words, and nothing is written
    let r = put(&addr, at, &ada, r#"{"units":{"length":"furlong"}}"#);
    assert!(r.code == 400 && r.error().contains("furlong"), "{}", r.text());
    // folders that are not projects, or not the caller's to see
    assert_eq!(get(&addr, "/api/project-settings?root=other", &cy).code, 404);
    assert_eq!(get(&addr, "/api/project-settings?root=pump/sub", &own).code, 400);
    assert_eq!(get(&addr, "/api/project-settings?root=nope", &own).code, 404);
    assert_eq!(get(&addr, "/api/project-settings?root=..", &own).code, 400);

    // an editor releases while the policy is the default
    let (mut ar, mut aw) = join(&addr, &ada, "pump/frame.fg");
    release(&mut ar, &mut aw);
    // the admin makes releases admins-only: in the file, read back by the shared reader
    let s = ok(put(&addr, at, &bo, r#"{"release":"admins"}"#));
    assert_eq!(st(&s, "release"), "admins");
    let text = std::fs::read_to_string(root.join("pump/.forgecad/project.toml")).unwrap();
    let back = forge_lang::project_settings::ProjectSettings::parse(&text).unwrap();
    assert_eq!(back.release, forge_lang::project_settings::Release::Admins);
    assert_eq!(back.length, "in");
    let why = try_release(&mut ar, &mut aw).unwrap_err();
    assert_eq!(why, "Releases in pump are for its admins: ask one of them.");
    let (mut br, mut bw) = join(&addr, &bo, "pump/frame.fg");
    // (the editor's refused release left nothing for bo's to wait on)
    release(&mut br, &mut bw);
    assert!(
        audit_actions(&addr, &own)
            .iter()
            .any(|(a, t)| a == "project-settings" && t == "pump")
    );
    h.stop();
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn the_console_is_the_apps_web_build_when_there_is_one() {
    let root = project("web");
    let web = root.join("web-build");
    std::fs::create_dir_all(web.join("examples")).unwrap();
    std::fs::write(web.join("index.html"), "<!doctype html><title>ForgeCAD</title>").unwrap();
    std::fs::write(web.join("forge_render_bg.wasm"), b"\0asm\x01\0\0\0").unwrap();
    std::fs::write(web.join("boot.js"), "import './app.js';").unwrap();
    std::fs::write(root.join("secret.txt"), "not served").unwrap();
    let w = web.clone();
    let (addr, h) = serve_with(&root, move |c| c.web = Some(w));
    let r = get(&addr, "/console/", "");
    assert_eq!(r.code, 302);
    assert_eq!(r.header("location").as_deref(), Some("/console/?home=org"));
    assert_eq!(
        get(&addr, "/console", "").header("location").as_deref(),
        Some("/console/?home=org")
    );
    let r = get(&addr, "/console/?home=org", "");
    assert_eq!(r.code, 200);
    assert!(r.text().contains("<title>ForgeCAD</title>"));
    assert!(r.header("content-type").unwrap().starts_with("text/html"));
    let csp = r.header("content-security-policy").unwrap();
    assert!(
        csp.contains("'wasm-unsafe-eval'") && csp.contains("frame-ancestors 'none'"),
        "{csp}"
    );
    assert!(!csp.contains("'unsafe-eval'"), "{csp}");
    assert_eq!(
        r.header("cross-origin-embedder-policy").as_deref(),
        Some("require-corp")
    );
    let r = get(&addr, "/console/forge_render_bg.wasm", "");
    assert_eq!(
        (r.code, r.header("content-type").as_deref()),
        (200, Some("application/wasm"))
    );
    assert_eq!(
        get(&addr, "/console/boot.js", "")
            .header("content-type")
            .as_deref(),
        Some("text/javascript; charset=utf-8")
    );
    for bad in [
        "/console/../secret.txt",
        "/console/%2e%2e/secret.txt",
        "/console/nope.js",
    ] {
        let r = get(&addr, bad, "");
        assert!(
            r.code >= 400 && !r.text().contains("not served"),
            "{bad}: {}",
            r.code
        );
    }
    assert_eq!(req(&addr, "POST", "/console/", "", Some("{}"), "").code, 405);
    // the page at / (sign-in, reset with a code) stays, with its own files
    let r = get(&addr, "/", "");
    assert!(r.code == 200 && r.text().contains("console.js"), "{}", r.text());
    assert!(get(&addr, "/console/console.js", "").code == 200);
    h.stop();

    // with no web build, /console/ is the built-in page as before
    let (addr, h) = serve_with(&project("noweb"), |_| {});
    let r = get(&addr, "/console/", "");
    assert!(r.code == 200 && r.text().contains("console.js"), "{}", r.text());
    h.stop();
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_site_role_is_set_by_an_admin_and_above_member_by_an_owner() {
    let root = project("role");
    let (addr, h) = serve_with(&root, |_| {});
    let own = sign_in(&addr, "owner", PW);
    add(&addr, &own, "ana", "a long walk by the harbour");
    add(&addr, &own, "bo", "green kettle on the stove");
    let role = |by: &str, name: &str, r: &str| {
        post(
            &addr,
            &format!("/api/accounts/{name}/role"),
            by,
            &format!(r#"{{"role":"{r}"}}"#),
        )
    };
    let j = ok(role(&own, "ana", "admin"));
    assert_eq!((st(&j, "name"), st(&j, "role")), ("ana", "admin"));
    let ana = sign_in(&addr, "ana", "a long walk by the harbour");
    // her session reads the new role at once
    assert_eq!(st(&ok(get(&addr, "/api/me", &ana)), "role"), "admin");
    // an admin: not above member, not an owner's, not their own
    assert_eq!(role(&ana, "bo", "admin").code, 403);
    assert_eq!(role(&ana, "owner", "member").code, 403);
    assert_eq!(role(&ana, "ana", "member").code, 403);
    assert_eq!(role(&own, "bo", "boss").code, 400);
    assert_eq!(role(&own, "nobody", "member").code, 400);
    // a member: nothing
    let bo = sign_in(&addr, "bo", "green kettle on the stove");
    assert_eq!(role(&bo, "ana", "member").code, 403);
    // the last owner stays one; with a second, the first can be made an admin
    assert_eq!(role(&own, "owner", "admin").code, 403, "not their own");
    ok(role(&own, "bo", "owner"));
    let bo = sign_in(&addr, "bo", "green kettle on the stove");
    ok(role(&bo, "owner", "admin"));
    assert!(
        audit_actions(&addr, &bo)
            .iter()
            .any(|(a, t)| a == "account-role" && t == "ana")
    );
    h.stop();
    let _ = std::fs::remove_dir_all(&root);
}
