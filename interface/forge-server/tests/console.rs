//! The web console (src/console.rs): `/` is the page with a strict Content-Security-Policy, its
//! script and style are files of this server, a foreign Host is refused, and `/api/` answers as
//! before (plus `/api/info`, and `/api/why`'s `cut` for an admin of the path).
#![cfg(not(target_os = "wasi"))]

use forge_server::accounts::{Accounts, FileDb};
use forge_server::sharing::{FileShareDb, Sharing};
use forge_server::{Config, StoreKind, start_on};
use forge_sync::wire::Json;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::Arc;

const PW: &str = "violet staircase under rain";

/// (status, head, body) for one request.
fn raw(
    addr: &str,
    method: &str,
    path: &str,
    host: &str,
    token: &str,
    body: Option<&str>,
) -> (u16, String, String) {
    let mut s = TcpStream::connect(addr).unwrap();
    let mut req = format!("{method} {path} HTTP/1.1\r\nHost: {host}\r\n");
    if !token.is_empty() {
        req.push_str(&format!("Authorization: Bearer {token}\r\n"));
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
    (head[9..12].parse().unwrap(), head.to_string(), b.to_string())
}

fn header<'a>(head: &'a str, k: &str) -> Option<&'a str> {
    head.lines().find_map(|l| {
        let (n, v) = l.split_once(':')?;
        n.eq_ignore_ascii_case(k).then(|| v.trim())
    })
}

fn json(addr: &str, method: &str, path: &str, token: &str, body: Option<&str>) -> (u16, Json) {
    let (c, _, b) = raw(addr, method, path, addr, token, body);
    (c, forge_sync::wire::read(&b).unwrap_or(Json::Null))
}

#[test]
fn the_console_is_served_with_a_strict_policy_and_the_api_is_unchanged() {
    let root = std::env::temp_dir().join(format!("forge-console-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("acme/purchased")).unwrap();
    std::fs::write(root.join("acme/purchased/bolt.fg"), "shared w = 4\n").unwrap();
    let acc = Accounts::new(Box::new(
        FileDb::open(root.join(".forgecad/server/accounts.json")).unwrap(),
    ));
    acc.bootstrap("owner", PW).unwrap();
    let mut c = Config::new(root.clone(), vec![]);
    c.store = StoreKind::Mem;
    c.accounts = Some(Arc::new(acc));
    c.sharing = Some(Arc::new(
        Sharing::open(Box::new(FileShareDb::new(root.join(".forgecad/server")))).unwrap(),
    ));
    let h = start_on(TcpListener::bind("127.0.0.1:0").unwrap(), c).unwrap();
    let addr = h.addr.to_string();

    // the page, its script and its style, each under the policy
    for (path, ty, has) in [
        ("/", "text/html", "/console/console.js"),
        ("/console/console.js", "text/javascript", "textContent"),
        ("/console/console.css", "text/css", "--accent"),
    ] {
        let (code, head, body) = raw(&addr, "GET", path, &addr, "", None);
        assert_eq!(code, 200, "{path}");
        assert!(
            header(&head, "content-type").unwrap().starts_with(ty),
            "{path}: {head}"
        );
        assert_eq!(
            header(&head, "content-security-policy"),
            Some(forge_server::console::CSP),
            "{path}"
        );
        assert!(forge_server::console::CSP.contains("script-src 'self'"));
        assert!(forge_server::console::CSP.contains("frame-ancestors 'none'"));
        assert_eq!(header(&head, "x-content-type-options"), Some("nosniff"));
        assert_eq!(header(&head, "referrer-policy"), Some("no-referrer"));
        assert_eq!(header(&head, "cache-control"), Some("no-store"));
        assert!(body.contains(has), "{path}");
    }
    // no inline script or style in the page: the policy would block them
    let (_, _, page) = raw(&addr, "GET", "/", &addr, "", None);
    assert!(!page.contains("<script>") && !page.contains("<style") && !page.contains(" style="));
    assert!(!page.contains("onclick") && !page.contains("http://") && !page.contains("https://"));
    // only the console's own files; GET only; this machine's names only (DNS rebinding)
    assert_eq!(raw(&addr, "GET", "/console/x.js", &addr, "", None).0, 404);
    assert_eq!(raw(&addr, "POST", "/", &addr, "", Some("{}")).0, 405);
    assert_eq!(raw(&addr, "GET", "/", "evil.example", "", None).0, 421);
    assert_eq!(raw(&addr, "GET", "/", "localhost", "", None).0, 200);

    // the API as before: JSON, sign-in first, a cross-origin cookie change refused
    let (code, head, _) = raw(&addr, "GET", "/api/me", &addr, "", None);
    assert_eq!(code, 401);
    assert!(
        header(&head, "content-type")
            .unwrap()
            .starts_with("application/json")
    );
    assert_eq!(
        header(&head, "content-security-policy"),
        None,
        "the API is not a page"
    );
    let (code, b) = json(&addr, "GET", "/api/info", "", None);
    assert_eq!(code, 200);
    assert_eq!(
        b.get("passkeys"),
        Some(&Json::Bool(false)),
        "no --origin, no passkeys"
    );
    assert_eq!(b.get("sharing"), Some(&Json::Bool(true)));
    assert_eq!(b.get("me"), Some(&Json::Null), "signed out is not an error here");
    assert_eq!(json(&addr, "GET", "/api/info", "fgs_not-a-token", None).0, 200);
    let (code, b) = json(
        &addr,
        "POST",
        "/api/signin",
        "",
        Some(&format!(r#"{{"name":"owner","password":"{PW}"}}"#)),
    );
    assert_eq!(code, 200);
    let own = b.get("token").and_then(Json::str).unwrap().to_string();
    let (_, i) = json(&addr, "GET", "/api/info", &own, None);
    assert_eq!(
        i.get("me").and_then(|m| m.get("name")).and_then(Json::str),
        Some("owner")
    );
    assert_eq!(i.get("shares"), Some(&Json::Bool(true)));
    {
        let mut s = TcpStream::connect(&addr).unwrap();
        let body = r#"{"name":"x"}"#;
        write!(
            s,
            "POST /api/teams HTTP/1.1\r\nHost: {addr}\r\nOrigin: https://evil.example\r\nCookie: {}={own}\r\n\
             Content-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
            forge_server::http::COOKIE,
            body.len()
        )
        .unwrap();
        let mut out = String::new();
        s.read_to_string(&mut out).unwrap();
        assert!(out.starts_with("HTTP/1.1 403"), "{out}");
    }
    // /sync is still the sync endpoint (a plain GET there is not the console)
    assert_ne!(raw(&addr, "GET", "/sync", &addr, "", None).0, 200);

    // why: the grants a restriction cuts, for an admin of the path; a member does not see them
    let (code, _) = json(
        &addr,
        "POST",
        "/api/accounts",
        &own,
        Some(r#"{"name":"ada","role":"member","password":"a long walk by the harbour"}"#),
    );
    assert_eq!(code, 200);
    for (p, b) in [
        (
            "/api/sharing/grants",
            r#"{"scope":"acme","kind":"account","name":"ada","role":"editor"}"#,
        ),
        (
            "/api/sharing/grants",
            r#"{"scope":"acme/purchased","kind":"account","name":"ada","role":"viewer"}"#,
        ),
        (
            "/api/sharing/restrict",
            r#"{"scope":"acme/purchased","restricted":true}"#,
        ),
    ] {
        assert_eq!(json(&addr, "POST", p, &own, Some(b)).0, 200, "{p} {b}");
    }
    let (code, w) = json(
        &addr,
        "GET",
        "/api/why?path=acme%2Fpurchased%2Fbolt.fg",
        &own,
        None,
    );
    assert_eq!(code, 200);
    assert_eq!(w.get("restricted_at").and_then(Json::str), Some("acme/purchased"));
    let cut = match w.get("cut") {
        Some(Json::Arr(a)) => a.clone(),
        x => panic!("{x:?}"),
    };
    assert_eq!(cut.len(), 1, "{cut:?}");
    assert_eq!(cut[0].get("scope").and_then(Json::str), Some("acme"));
    assert_eq!(cut[0].get("name").and_then(Json::str), Some("ada"));
    assert_eq!(cut[0].get("role").and_then(Json::str), Some("editor"));
    let (_, b) = json(
        &addr,
        "POST",
        "/api/signin",
        "",
        Some(r#"{"name":"ada","password":"a long walk by the harbour"}"#),
    );
    let ada = b.get("token").and_then(Json::str).unwrap().to_string();
    let (code, w) = json(
        &addr,
        "GET",
        "/api/why?path=acme%2Fpurchased%2Fbolt.fg",
        &ada,
        None,
    );
    assert_eq!(code, 200, "ada is a viewer there");
    assert!(
        w.get("cut").is_none(),
        "only an admin of the path sees the cut grants"
    );
    let (_, i) = json(&addr, "GET", "/api/info", &ada, None);
    assert_eq!(
        i.get("shares"),
        Some(&Json::Bool(false)),
        "ada manages no sharing"
    );
    assert_eq!(json(&addr, "GET", "/api/sharing", &ada, None).0, 403);
    let _ = std::fs::remove_dir_all(&root);
}
