//! Phase 2 accounts through the real server (research/hosted/DESIGN.md §17.10): the HTTP API
//! (sign-in, sessions, reset codes, device tokens, admin), the Hello authenticated by a session
//! or device token or by the browser's session cookie, CSRF and bind refusals. With
//! FORGE_TEST_PG=postgres://... the same runs on Postgres (accounts and documents), and the
//! fenced append refuses a second writer.
#![cfg(not(target_os = "wasi"))]

use forge_server::accounts::{Accounts, FileDb};
use forge_server::{Config, StoreKind, start_on};
use forge_sync::wire::{Down, Json, Up};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::Arc;

const DOC: &str = "shared w = 40\nsketch plan(on: xy) {\n  o = rect(center: (0, 0), size: (w, 30))\n}\nbase = extrude(plan, 10)\n";
const PW: &str = "violet staircase under rain";

fn project(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("forge-acct-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    std::fs::write(d.join("part.fg"), DOC).unwrap();
    d
}

struct Http {
    code: u16,
    head: String,
    body: Json,
}

fn http(addr: &str, method: &str, path: &str, headers: &[(&str, &str)], body: Option<&str>) -> Http {
    let mut s = TcpStream::connect(addr).unwrap();
    let mut req = format!("{method} {path} HTTP/1.1\r\nHost: {addr}\r\n");
    for (k, v) in headers {
        req.push_str(&format!("{k}: {v}\r\n"));
    }
    if let Some(b) = body {
        req.push_str(&format!(
            "Content-Type: application/json\r\nContent-Length: {}\r\n",
            b.len()
        ));
    }
    req.push_str("\r\n");
    req.push_str(body.unwrap_or(""));
    s.write_all(req.as_bytes()).unwrap();
    let mut out = String::new();
    s.read_to_string(&mut out).unwrap();
    let (head, b) = out.split_once("\r\n\r\n").unwrap();
    Http {
        code: head[9..12].parse().unwrap(),
        head: head.into(),
        body: forge_sync::wire::read(b).unwrap_or(Json::Null),
    }
}

fn s<'a>(j: &'a Json, k: &str) -> &'a str {
    j.get(k).and_then(Json::str).unwrap_or("")
}

fn hello(addr: &str, token: &str, cookie: Option<&str>) -> Down {
    let c = cookie.map(|c| format!("__Host-forgecad_session={c}"));
    let headers: Vec<(&str, &str)> = c.iter().map(|c| ("Cookie", c.as_str())).collect();
    let (mut r, mut w) = forge_ws::connect(addr, "/sync", &headers, 1 << 20).unwrap();
    w.send(
        &Up::Hello {
            doc: "part.fg".into(),
            client: "c1".into(),
            token: token.into(),
            seq: None,
            proto: forge_sync::PROTOCOL,
            kernel: forge_sync::KERNEL.into(),
        }
        .text(),
    )
    .unwrap();
    match r.read() {
        Ok(forge_ws::Msg::Text(t)) => Down::parse(&t).unwrap(),
        x => panic!("{x:?}"),
    }
}

fn serve(
    root: &std::path::Path,
    acc: Accounts,
    pg: Option<Arc<forge_server::pg::Pg>>,
) -> (String, forge_server::Handle) {
    let mut c = Config::new(root.to_path_buf(), vec![]);
    c.store = if pg.is_some() {
        StoreKind::Pg
    } else {
        StoreKind::File
    };
    c.pg = pg;
    c.accounts = Some(Arc::new(acc));
    let h = start_on(TcpListener::bind("127.0.0.1:0").unwrap(), c).unwrap();
    (h.addr.to_string(), h)
}

fn the_api(addr: &str) {
    // signed out: refused
    assert_eq!(http(addr, "GET", "/api/me", &[], None).code, 401);
    // a wrong password and an unknown name get the same answer
    let bad = http(
        addr,
        "POST",
        "/api/signin",
        &[],
        Some(r#"{"name":"ada","password":"not the password at all"}"#),
    );
    let unknown = http(
        addr,
        "POST",
        "/api/signin",
        &[],
        Some(r#"{"name":"nobody","password":"not the password at all"}"#),
    );
    assert_eq!(
        (bad.code, s(&bad.body, "error")),
        (unknown.code, s(&unknown.body, "error"))
    );
    // sign in: a token and an HttpOnly, Secure, SameSite cookie
    let r = http(
        addr,
        "POST",
        "/api/signin",
        &[],
        Some(&format!(r#"{{"name":"ada","password":"{PW}"}}"#)),
    );
    assert_eq!(r.code, 200, "{}", forge_sync::wire::write(&r.body));
    let tok = s(&r.body, "token").to_string();
    // a browser (it sends Origin) gets the cookie only: its script never sees the token
    let page = http(
        addr,
        "POST",
        "/api/signin",
        &[("Origin", &format!("http://{addr}"))],
        Some(&format!(r#"{{"name":"ada","password":"{PW}"}}"#)),
    );
    assert_eq!(page.code, 200);
    assert!(page.body.get("token").is_none(), "no token in a page's answer");
    assert!(page.head.contains("Set-Cookie: __Host-forgecad_session=") && page.head.contains("HttpOnly"));
    assert!(
        r.head.contains("Set-Cookie: __Host-forgecad_session=")
            && r.head.contains("HttpOnly")
            && r.head.contains("Secure")
    );
    let bearer = format!("Bearer {tok}");
    let me = http(addr, "GET", "/api/me", &[("Authorization", &bearer)], None);
    assert_eq!(
        (me.code, s(&me.body, "name"), s(&me.body, "role")),
        (200, "ada", "owner")
    );
    // the owner adds bo with no password: bo gets a one-time code to set one
    let add = http(
        addr,
        "POST",
        "/api/accounts",
        &[("Authorization", &bearer)],
        Some(r#"{"name":"bo","role":"member"}"#),
    );
    assert_eq!(add.code, 200, "{}", forge_sync::wire::write(&add.body));
    let code = s(&add.body, "code").to_string();
    let weak = http(
        addr,
        "POST",
        "/api/reset",
        &[],
        Some(&format!(r#"{{"code":"{code}","password":"short"}}"#)),
    );
    assert_eq!(weak.code, 400);
    let set = http(
        addr,
        "POST",
        "/api/reset",
        &[],
        Some(&format!(
            r#"{{"code":"{code}","password":"a long walk by the harbour"}}"#
        )),
    );
    assert_eq!(set.code, 200);
    let bo = http(
        addr,
        "POST",
        "/api/signin",
        &[],
        Some(r#"{"name":"bo","password":"a long walk by the harbour"}"#),
    );
    let bo_tok = s(&bo.body, "token").to_string();
    // a member cannot list or add accounts
    let bo_bearer = format!("Bearer {bo_tok}");
    assert_eq!(
        http(
            addr,
            "GET",
            "/api/accounts",
            &[("Authorization", &bo_bearer)],
            None
        )
        .code,
        403
    );
    // a cookie-authenticated change from another origin is refused (CSRF); the same from the
    // server's own origin goes through
    let cookie = format!("__Host-forgecad_session={tok}");
    let evil = http(
        addr,
        "POST",
        "/api/accounts",
        &[("Cookie", &cookie), ("Origin", "https://evil.example")],
        Some(r#"{"name":"cy"}"#),
    );
    assert_eq!(evil.code, 403);
    let own_origin = format!("http://{addr}");
    let fine = http(
        addr,
        "POST",
        "/api/accounts",
        &[("Cookie", &cookie), ("Origin", &own_origin)],
        Some(r#"{"name":"cy"}"#),
    );
    assert_eq!(fine.code, 200);
    // the owner mints bo a device token for CI
    let dev = http(
        addr,
        "POST",
        "/api/accounts/bo/tokens",
        &[("Authorization", &bearer)],
        Some(r#"{"label":"ci","days":30}"#),
    );
    let dev_tok = s(&dev.body, "token").to_string();
    assert!(dev_tok.starts_with("fgd_"));
    // the Hello: a session token, a device token, the browser's cookie; nothing else
    assert!(matches!(hello(addr, &tok, None), Down::Welcome { you, .. } if you == "ada"));
    assert!(matches!(hello(addr, &dev_tok, None), Down::Welcome { you, .. } if you == "bo"));
    assert!(matches!(hello(addr, "", Some(&bo_tok)), Down::Welcome { you, .. } if you == "bo"));
    assert!(matches!(
        hello(addr, "fgs_not-a-real-token", None),
        Down::Closing { retry: false, .. }
    ));
    assert!(
        matches!(hello(addr, &code, None), Down::Closing { retry: false, .. }),
        "a used reset code"
    );
    // revoked: the device token stops working
    let list = http(
        addr,
        "GET",
        "/api/accounts/bo/tokens",
        &[("Authorization", &bearer)],
        None,
    );
    let id = forge_server::util::arr(list.body.get("tokens").unwrap())
        .unwrap()
        .iter()
        .find(|t| s(t, "kind") == "device")
        .and_then(|t| t.get("id")?.num())
        .unwrap() as u64;
    let rv = http(
        addr,
        "POST",
        &format!("/api/accounts/bo/tokens/{id}/revoke"),
        &[("Authorization", &bearer)],
        None,
    );
    assert_eq!(rv.code, 200);
    assert!(matches!(
        hello(addr, &dev_tok, None),
        Down::Closing { retry: false, .. }
    ));
    // signing out ends the session
    assert_eq!(
        http(
            addr,
            "POST",
            "/api/signout",
            &[("Authorization", &bo_bearer)],
            None
        )
        .code,
        200
    );
    assert_eq!(
        http(addr, "GET", "/api/me", &[("Authorization", &bo_bearer)], None).code,
        401
    );
}

#[test]
fn accounts_through_the_api_and_the_hello() {
    let root = project("file");
    let acc = Accounts::new(Box::new(
        FileDb::open(root.join(".forgecad/server/accounts.json")).unwrap(),
    ));
    acc.bootstrap("ada", PW).unwrap();
    let (addr, h) = serve(&root, acc, None);
    the_api(&addr);
    h.stop();
    let _ = std::fs::remove_dir_all(&root);
}

/// Passkeys through the API: register one while signed in, then sign in with it alone; a
/// cloned authenticator (its count replayed) is refused.
#[test]
fn a_passkey_registers_and_signs_in() {
    use forge_server::util::{b64url, unb64url};
    use forge_server::webauthn::testkit::Authn;
    let root = project("passkey");
    let acc = Accounts::new(Box::new(
        FileDb::open(root.join(".forgecad/server/accounts.json")).unwrap(),
    ));
    acc.bootstrap("ada", PW).unwrap();
    let mut c = Config::new(root.clone(), vec![]);
    c.accounts = Some(Arc::new(acc));
    c.origins = vec!["http://localhost:8443".into()];
    let h = start_on(TcpListener::bind("127.0.0.1:0").unwrap(), c).unwrap();
    let addr = h.addr.to_string();
    let r = http(
        &addr,
        "POST",
        "/api/signin",
        &[],
        Some(&format!(r#"{{"name":"ada","password":"{PW}"}}"#)),
    );
    let bearer = format!("Bearer {}", s(&r.body, "token"));
    let begin = http(
        &addr,
        "POST",
        "/api/passkeys/register/begin",
        &[("Authorization", &bearer)],
        None,
    );
    assert_eq!(begin.code, 200, "{}", forge_sync::wire::write(&begin.body));
    let ch = unb64url(s(&begin.body, "challenge")).unwrap();
    let rp = s(begin.body.get("rp").unwrap(), "id").to_string();
    assert_eq!(rp, "localhost");
    let mut a = Authn::new(true, 5);
    let (cd, att) = a.create(&rp, &ch, "http://localhost:8443");
    let fin = http(
        &addr,
        "POST",
        "/api/passkeys/register/finish",
        &[("Authorization", &bearer)],
        Some(&format!(
            r#"{{"clientDataJSON":"{}","attestationObject":"{}","label":"laptop"}}"#,
            b64url(&cd),
            b64url(&att)
        )),
    );
    assert_eq!(fin.code, 200, "{}", forge_sync::wire::write(&fin.body));
    let sign = |a: &mut Authn| {
        let b = http(&addr, "POST", "/api/passkeys/signin/begin", &[], None);
        let ch = unb64url(s(&b.body, "challenge")).unwrap();
        let (cd, ad, sig) = a.get(&rp, &ch, "http://localhost:8443");
        http(
            &addr,
            "POST",
            "/api/passkeys/signin/finish",
            &[],
            Some(&format!(
                r#"{{"id":"{}","clientDataJSON":"{}","authenticatorData":"{}","signature":"{}"}}"#,
                b64url(&a.cred),
                b64url(&cd),
                b64url(&ad),
                b64url(&sig)
            )),
        )
    };
    let ok = sign(&mut a);
    assert_eq!((ok.code, s(&ok.body, "name")), (200, "ada"));
    assert!(matches!(hello(&addr, s(&ok.body, "token"), None), Down::Welcome { you, .. } if you == "ada"));
    // a clone of the authenticator, behind on its count
    let mut clone = Authn::new(true, 5);
    assert_eq!(sign(&mut clone).code, 401);
    h.stop();
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_non_loopback_bind_is_refused_and_a_dev_server_has_no_api() {
    let root = project("bind");
    // any address but this machine's: refused, whatever else is set
    let l = TcpListener::bind("0.0.0.0:0").unwrap();
    let mut c = Config::new(root.clone(), vec![("dev".into(), "0123456789abcdef-dev".into())]);
    c.proxy = true;
    assert!(start_on(l, c).err().unwrap().contains("not loopback"));
    // a dev server (tokens only): no API
    let c = Config::new(root.clone(), vec![("dev".into(), "0123456789abcdef-dev".into())]);
    let h = start_on(TcpListener::bind("127.0.0.1:0").unwrap(), c).unwrap();
    assert_eq!(http(&h.addr.to_string(), "GET", "/api/me", &[], None).code, 404);
    h.stop();
    let _ = std::fs::remove_dir_all(&root);
}

/// The same on Postgres (FORGE_TEST_PG=postgres://user@host/db, a scratch database: its forge_
/// tables are dropped first). CI runs it against a service container.
#[test]
fn accounts_and_documents_on_postgres() {
    let Ok(url) = std::env::var("FORGE_TEST_PG") else {
        eprintln!("FORGE_TEST_PG not set: the Postgres test is skipped");
        return;
    };
    {
        let mut c = postgres::Client::connect(&url, postgres::NoTls).unwrap();
        c.batch_execute(
            "drop table if exists forge_ops, forge_snapshots, forge_documents, forge_tokens, forge_passkeys, forge_invites, forge_accounts cascade",
        )
        .unwrap();
    }
    let root = project("pg");
    let pg = forge_server::pg::connect(&url).unwrap();
    let acc = Accounts::new(Box::new(forge_server::pg::PgDb(pg.clone())));
    acc.bootstrap("ada", PW).unwrap();
    let (addr, h) = serve(&root, acc, Some(pg.clone()));
    the_api(&addr);
    invites_hold(&Accounts::new(Box::new(forge_server::pg::PgDb(pg.clone()))));
    // an edit lands in Postgres
    let r = http(
        &addr,
        "POST",
        "/api/signin",
        &[],
        Some(&format!(r#"{{"name":"ada","password":"{PW}"}}"#)),
    );
    let tok = s(&r.body, "token").to_string();
    let (mut rd, mut w) = forge_ws::connect(&addr, "/sync", &[], 1 << 20).unwrap();
    let hi = Up::Hello {
        doc: "part.fg".into(),
        client: "e1".into(),
        token: tok,
        seq: None,
        proto: forge_sync::PROTOCOL,
        kernel: forge_sync::KERNEL.into(),
    };
    w.send(&hi.text()).unwrap();
    // (presence notices, one on every join, are not what this test reads)
    let next = |rd: &mut forge_ws::Reader| loop {
        match rd.read() {
            Ok(forge_ws::Msg::Text(t)) => match Down::parse(&t).unwrap() {
                Down::Presence { .. } => continue,
                d => break d,
            },
            x => panic!("{x:?}"),
        }
    };
    assert!(matches!(next(&mut rd), Down::Welcome { .. }));
    let op = forge_lang::error::Op::SetParam {
        param: forge_lang::error::ParamKey::parse("w").unwrap(),
        value: forge_lang::error::Literal {
            value: 41.0,
            dim: forge_lang::values::Dim::Length,
        },
    };
    w.send(
        &Up::Op {
            base: 0,
            id: 1,
            op: op.into(),
        }
        .text(),
    )
    .unwrap();
    let got = next(&mut rd);
    assert!(matches!(got, Down::Ack { seq: 1, .. }), "{got:?}");
    h.stop();
    // the fence: a second writer at a stale head appends nothing
    let mut st = forge_server::pg::PgStore(pg);
    let e = forge_sync::Store::read_since(&mut st, "part.fg", 0).unwrap();
    assert_eq!(e.len(), 1);
    let mut stale = e[0].clone();
    stale.id = 99;
    assert!(
        forge_sync::Store::append(&mut st, "part.fg", &stale).is_err(),
        "seq 1 again"
    );
    assert_eq!(
        forge_sync::Store::read_since(&mut st, "part.fg", 0)
            .unwrap()
            .len(),
        1
    );
    let _ = std::fs::remove_dir_all(&root);
}

/// An invite kept by the store: listed, found by its code only while pending, taken once (the
/// account made), put back whole by an undo (its id kept), revoked. Run on both stores.
fn invites_hold(acc: &Accounts) {
    use forge_server::accounts::{Invite, SiteRole};
    use forge_server::sharing::Role;
    let now = forge_server::util::now_s();
    let inv = |name: &str| Invite {
        id: 0,
        sha: [0; 32],
        name: name.into(),
        role: SiteRole::Member,
        teams: vec![7],
        grants: vec![("acme".into(), Role::Editor)],
        by: 1,
        created: now,
        expires: now + 3600,
    };
    let (code, i) = acc.invite_add(inv("zoe")).unwrap();
    assert!(acc.invite_add(inv("ZOE")).is_err(), "pending already");
    let listed = acc.invites().unwrap();
    assert_eq!(listed.iter().filter(|x| x.name == "zoe").count(), 1);
    let got = acc.invite_by_code(&code).unwrap();
    assert_eq!(got, i);
    assert!(acc.invite_by_code("fgi_nope").is_err());
    let a = acc.invite_take(&got, "a quiet room with a lamp").unwrap();
    assert_eq!((a.name.as_str(), a.role), ("zoe", SiteRole::Member));
    assert!(acc.invite_by_code(&code).is_err(), "single use");
    assert!(acc.invite_take(&got, "a quiet room with a lamp").is_err());
    // undone: the account gone, the invite pending again with its id
    acc.invite_undo(a.id, &got).unwrap();
    assert_eq!(acc.invite_by_code(&code).unwrap().id, got.id);
    assert!(acc.account(a.id).unwrap().is_none());
    assert!(acc.invite_revoke(got.id).unwrap());
    assert!(!acc.invite_revoke(got.id).unwrap());
    assert!(acc.invite_by_code(&code).is_err());
    // a name an account has is refused
    let (code, i) = acc.invite_add(inv("yan")).unwrap();
    acc.invite_take(&i, "a quiet room with a lamp").unwrap();
    assert!(acc.invite_add(inv("yan")).unwrap_err().text().contains("taken"));
    assert!(acc.invite_by_code(&code).is_err());
    // expired: neither listed nor usable
    let (code, _) = acc
        .invite_add(Invite {
            expires: now - 1,
            ..inv("old")
        })
        .unwrap();
    assert!(acc.invite_by_code(&code).is_err());
    assert!(acc.invites().unwrap().iter().all(|x| x.name != "old"));
}

#[test]
fn invites_in_the_file_store() {
    let root = project("invites");
    let acc = Accounts::new(Box::new(
        FileDb::open(root.join(".forgecad/server/accounts.json")).unwrap(),
    ));
    invites_hold(&acc);
    // read back from the file as written
    let again = Accounts::new(Box::new(
        FileDb::open(root.join(".forgecad/server/accounts.json")).unwrap(),
    ));
    assert!(again.invites().unwrap().is_empty());
    assert!(
        again
            .list(&forge_server::accounts::Principal {
                account: 0,
                name: "op".into(),
                role: forge_server::accounts::SiteRole::Owner,
                via: forge_server::accounts::TokenKind::Device,
                token: 0,
            })
            .unwrap()
            .iter()
            .any(|a| a.name == "yan")
    );
    let _ = std::fs::remove_dir_all(&root);
}
