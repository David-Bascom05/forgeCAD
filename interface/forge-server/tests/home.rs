//! Home's server API (research/hosted/HOME.md §3.5, §4, §7) through the real server: a folder's
//! listing shows only what the account sees (a folder for what is inside it), with each entry's
//! kind, size, time, restriction, shared and presence badges, last editor and thumbnail hash;
//! thumbnails are stored by editors and served to whoever sees the file (geometry-only viewers
//! included, through the assembly); display names, sessions and self-minted device tokens; the
//! server's version.
#![cfg(not(target_os = "wasi"))]

use forge_server::accounts::{Accounts, FileDb};
use forge_server::sharing::{FileShareDb, Sharing};
use forge_server::{Config, StoreKind, start_on};
use forge_sync::wire::{Down, Json, Up};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::Arc;

const PART: &str = "shared w = 40\nsketch plan(on: xy) {\n  o = rect(center: (0, 0), size: (w, 30))\n}\nbase = extrude(plan, 10)\n";
const PW: &str = "violet staircase under rain";
const PNG: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR not really a picture";

struct Res {
    code: u16,
    head: String,
    body: Vec<u8>,
}

impl Res {
    fn json(&self) -> Json {
        forge_sync::wire::read(std::str::from_utf8(&self.body).unwrap_or("")).unwrap_or(Json::Null)
    }
}

fn req(addr: &str, method: &str, path: &str, token: &str, ty: Option<&str>, body: &[u8]) -> Res {
    let mut s = TcpStream::connect(addr).unwrap();
    let mut r = format!("{method} {path} HTTP/1.1\r\nHost: {addr}\r\n");
    if !token.is_empty() {
        r.push_str(&format!("Authorization: Bearer {token}\r\n"));
    }
    if let Some(t) = ty {
        r.push_str(&format!(
            "Content-Type: {t}\r\nContent-Length: {}\r\n",
            body.len()
        ));
    }
    r.push_str("\r\n");
    let mut all = r.into_bytes();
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

fn get(addr: &str, path: &str, token: &str) -> Res {
    req(addr, "GET", path, token, None, b"")
}

fn post(addr: &str, path: &str, token: &str, body: &str) -> Res {
    req(
        addr,
        "POST",
        path,
        token,
        Some("application/json"),
        body.as_bytes(),
    )
}

fn sign_in(addr: &str, name: &str, pw: &str) -> String {
    let r = post(
        addr,
        "/api/signin",
        "",
        &format!(r#"{{"name":"{name}","password":"{pw}","client":"desktop"}}"#),
    );
    assert_eq!(r.code, 200, "{name}");
    r.json().get("token").and_then(Json::str).unwrap().to_string()
}

fn arr(j: &Json, k: &str) -> Vec<Json> {
    forge_server::util::arr(j.get(k).unwrap()).unwrap().to_vec()
}

fn st<'a>(j: &'a Json, k: &str) -> Option<&'a str> {
    j.get(k).and_then(Json::str)
}

/// The names a listing shows.
fn names(addr: &str, dir: &str, token: &str) -> Vec<String> {
    let r = get(addr, &format!("/api/files?dir={dir}"), token);
    assert_eq!(r.code, 200, "{dir}: {}", String::from_utf8_lossy(&r.body));
    arr(&r.json(), "entries")
        .iter()
        .map(|e| st(e, "name").unwrap().to_string())
        .collect()
}

fn entry(addr: &str, dir: &str, name: &str, token: &str) -> Json {
    let r = get(addr, &format!("/api/files?dir={dir}"), token);
    arr(&r.json(), "entries")
        .into_iter()
        .find(|e| st(e, "name") == Some(name))
        .unwrap_or_else(|| panic!("{dir}/{name}"))
}

fn project(tag: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!("forge-home-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    root
}

fn serve(root: &std::path::Path, sharing: bool) -> (String, forge_server::Handle) {
    let acc = Accounts::new(Box::new(
        FileDb::open(root.join(".forgecad/server/accounts.json")).unwrap(),
    ));
    acc.bootstrap("owner", PW).unwrap();
    let mut c = Config::new(root.to_path_buf(), vec![]);
    c.store = StoreKind::File;
    c.accounts = Some(Arc::new(acc));
    if sharing {
        c.sharing = Some(Arc::new(
            Sharing::open(Box::new(FileShareDb::new(root.join(".forgecad/server")))).unwrap(),
        ));
    }
    let h = start_on(TcpListener::bind("127.0.0.1:0").unwrap(), c).unwrap();
    (h.addr.to_string(), h)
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
    loop {
        match r.read() {
            Ok(forge_ws::Msg::Text(t)) => match Down::parse(&t).unwrap() {
                Down::Welcome { .. } => return (r, w),
                Down::Presence { .. } => continue,
                d => panic!("{d:?}"),
            },
            x => panic!("{x:?}"),
        }
    }
}

/// Waits (bounded) for `f` to hold: presence is counted on the connection's own thread.
fn eventually(mut f: impl FnMut() -> bool) -> bool {
    for _ in 0..200 {
        if f() {
            return true;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    false
}

#[test]
fn the_listing_shows_only_what_each_account_sees_with_its_badges() {
    let root = project("list");
    for d in [
        "acme/purchased/deep",
        "acme/empty",
        "other",
        ".git",
        "acme/.hidden",
    ] {
        std::fs::create_dir_all(root.join(d)).unwrap();
    }
    for f in [
        "acme/frame.fg",
        "acme/purchased/bolt.fg",
        "acme/purchased/deep/nut.fg",
        "other/secret.fg",
        "acme/.hidden/x.fg",
        "acme/.dot.fg",
    ] {
        std::fs::write(root.join(f), PART).unwrap();
    }
    std::fs::write(root.join("acme/asm.fg"), "assembly\nf = part(\"frame.fg\")\n").unwrap();
    std::fs::write(root.join("acme/plan.dwg"), b"AC1032 not really").unwrap();
    std::fs::write(root.join("acme/notes.txt"), "hello").unwrap();
    std::fs::write(root.join("acme/has space.fg"), PART).unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(root.join("other/secret.fg"), root.join("acme/link.fg")).unwrap();
    let (addr, h) = serve(&root, true);
    let own = sign_in(&addr, "owner", PW);
    for (n, pw) in [
        ("ada", "a long walk by the harbour"),
        ("bo", "green kettle on the stove"),
        ("cy", "seven paper boats at noon"),
    ] {
        let r = post(
            &addr,
            "/api/accounts",
            &own,
            &format!(r#"{{"name":"{n}","password":"{pw}"}}"#),
        );
        assert_eq!(r.code, 200);
    }
    let ok = |r: Res| assert_eq!(r.code, 200, "{}", String::from_utf8_lossy(&r.body));
    // ada edits acme; bo views acme/frame.fg only; cy sees only the deep nut, inside the restricted
    // purchased/ (a grant made there, so it reaches)
    ok(post(
        &addr,
        "/api/sharing/grants",
        &own,
        r#"{"scope":"acme","name":"ada","role":"editor"}"#,
    ));
    ok(post(
        &addr,
        "/api/sharing/grants",
        &own,
        r#"{"scope":"acme/frame.fg","name":"bo","role":"viewer"}"#,
    ));
    ok(post(
        &addr,
        "/api/sharing/restrict",
        &own,
        r#"{"scope":"acme/purchased"}"#,
    ));
    ok(post(
        &addr,
        "/api/sharing/grants",
        &own,
        r#"{"scope":"acme/purchased/deep","name":"cy","role":"viewer"}"#,
    ));
    let (ada, bo, cy) = (
        sign_in(&addr, "ada", "a long walk by the harbour"),
        sign_in(&addr, "bo", "green kettle on the stove"),
        sign_in(&addr, "cy", "seven paper boats at noon"),
    );

    // the owner sees everything but dot names, links and names a path cannot address
    assert_eq!(names(&addr, "", &own), ["acme", "other"]);
    let mut want = vec![
        "empty",
        "purchased",
        "asm.fg",
        "frame.fg",
        "notes.txt",
        "plan.dwg",
    ];
    assert_eq!(names(&addr, "acme", &own), want);
    // ada: acme but not purchased/ (restricted above her grant) nor other/
    assert_eq!(names(&addr, "", &ada), ["acme"]);
    want.retain(|n| *n != "purchased");
    assert_eq!(names(&addr, "acme", &ada), want);
    assert_eq!(get(&addr, "/api/files?dir=acme/purchased", &ada).code, 404);
    assert_eq!(
        get(&addr, "/api/files?dir=other", &ada).code,
        404,
        "never said to exist"
    );
    assert_eq!(get(&addr, "/api/files?dir=nowhere", &ada).code, 404);
    assert_eq!(get(&addr, "/api/files?dir=../etc", &own).code, 404);
    assert_eq!(get(&addr, "/api/files?dir=.git", &own).code, 404);
    // bo: one file, and the folder holding it
    assert_eq!(names(&addr, "", &bo), ["acme"]);
    assert_eq!(names(&addr, "acme", &bo), ["frame.fg"]);
    // cy: the folders on the way to her one file, each for what is inside
    assert_eq!(names(&addr, "", &cy), ["acme"]);
    assert_eq!(names(&addr, "acme", &cy), ["purchased"]);
    assert_eq!(names(&addr, "acme/purchased", &cy), ["deep"]);
    assert_eq!(names(&addr, "acme/purchased/deep", &cy), ["nut.fg"]);
    let p = entry(&addr, "acme", "purchased", &cy);
    assert_eq!(p.get("role"), Some(&Json::Null), "seen for what is inside");
    assert_eq!(st(&p, "restricted_at"), Some("acme/purchased"));
    assert_eq!(st(&p, "kind"), Some("folder"));

    // an entry's fields
    let f = entry(&addr, "acme", "frame.fg", &ada);
    assert_eq!(st(&f, "path"), Some("acme/frame.fg"));
    assert_eq!(f.get("is_dir"), Some(&Json::Bool(false)));
    assert_eq!(
        (st(&f, "kind"), st(&f, "kind_word")),
        (Some("part"), Some("Part"))
    );
    assert_eq!(st(&f, "role"), Some("editor"));
    assert_eq!(f.get("size").and_then(Json::num), Some(PART.len() as f64));
    assert!(f.get("modified").and_then(Json::num).unwrap() > 1.6e9);
    assert_eq!(f.get("restricted_at"), Some(&Json::Null));
    assert_eq!(
        f.get("shared"),
        Some(&Json::Bool(true)),
        "bo has a grant on it too"
    );
    assert_eq!(f.get("here").and_then(Json::num), Some(0.0));
    assert_eq!(f.get("thumb"), Some(&Json::Null));
    assert!(f.get("by").is_none(), "no one changed it here yet");
    assert_eq!(
        st(&entry(&addr, "acme", "asm.fg", &ada), "kind"),
        Some("assembly")
    );
    assert_eq!(st(&entry(&addr, "acme", "plan.dwg", &ada), "kind"), Some("dwg"));
    assert_eq!(st(&entry(&addr, "acme", "notes.txt", &ada), "kind"), Some("file"));
    // shared: a grant on it or above names someone else; cy's nut is hers alone
    let nut = entry(&addr, "acme/purchased/deep", "nut.fg", &cy);
    assert_eq!(nut.get("shared"), Some(&Json::Bool(false)));
    assert_eq!(st(&nut, "restricted_at"), Some("acme/purchased"));
    // the old answer is unchanged
    let old = get(&addr, "/api/files", &bo).json();
    assert_eq!(arr(&old, "files").len(), 1);
    assert_eq!(st(&arr(&old, "files")[0], "path"), Some("acme/frame.fg"));

    // here: people, not connections; a folder counts what is under it that the caller sees
    let (_r1, _w1) = join(&addr, &ada, "acme/frame.fg");
    let (_r2, _w2) = join(&addr, &ada, "acme/frame.fg");
    let (_r3, _w3) = join(&addr, &bo, "acme/frame.fg");
    let (_r4, _w4) = join(&addr, &cy, "acme/purchased/deep/nut.fg");
    let here = |dir: &str, name: &str, tok: &str| {
        entry(&addr, dir, name, tok)
            .get("here")
            .and_then(Json::num)
            .unwrap()
    };
    assert!(eventually(|| here("acme", "frame.fg", &ada) == 2.0));
    assert_eq!(here("", "acme", &own), 3.0);
    assert_eq!(
        here("", "acme", &ada),
        2.0,
        "cy's document is not ada's to know of"
    );
    drop((_r3, _w3));
    assert!(eventually(|| here("acme", "frame.fg", &ada) == 1.0));
    // by: whoever's op was committed last
    let mut w1 = _w1;
    w1.send(
        &Up::Op {
            id: 1,
            base: 0,
            op: forge_lang::error::Op::SetParam {
                param: forge_lang::error::ParamKey::parse("w").unwrap(),
                value: forge_lang::error::Literal {
                    value: 41.0,
                    dim: forge_lang::values::Dim::Length,
                },
            }
            .into(),
        }
        .text(),
    )
    .unwrap();
    assert!(eventually(
        || st(&entry(&addr, "acme", "frame.fg", &ada), "by") == Some("ada")
    ));
    drop((_r1, w1, _r2, _w2, _r4, _w4));
    h.stop();
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn thumbnails_are_stored_by_editors_and_served_to_whoever_sees_the_file() {
    let root = project("thumbs");
    std::fs::create_dir_all(root.join("acme/purchased")).unwrap();
    std::fs::write(root.join("acme/purchased/bolt.fg"), PART).unwrap();
    std::fs::write(
        root.join("acme/asm.fg"),
        "assembly\nb = part(\"purchased/bolt.fg\")\n",
    )
    .unwrap();
    std::fs::write(root.join("acme/plan.dwg"), b"AC1032").unwrap();
    let (addr, h) = serve(&root, true);
    let own = sign_in(&addr, "owner", PW);
    for (n, pw) in [
        ("ada", "a long walk by the harbour"),
        ("bo", "green kettle on the stove"),
    ] {
        let r = post(
            &addr,
            "/api/accounts",
            &own,
            &format!(r#"{{"name":"{n}","password":"{pw}"}}"#),
        );
        assert_eq!(r.code, 200);
    }
    // ada edits acme/purchased; bo views acme, but purchased/ is restricted: bolt is geometry
    // only to him, through the assembly
    for b in [
        r#"{"scope":"acme","name":"bo","role":"viewer"}"#,
        r#"{"scope":"acme/purchased","name":"ada","role":"editor"}"#,
    ] {
        assert_eq!(post(&addr, "/api/sharing/grants", &own, b).code, 200);
    }
    assert_eq!(
        post(
            &addr,
            "/api/sharing/restrict",
            &own,
            r#"{"scope":"acme/purchased"}"#
        )
        .code,
        200
    );
    let ada = sign_in(&addr, "ada", "a long walk by the harbour");
    let bo = sign_in(&addr, "bo", "green kettle on the stove");
    let put = |path: &str, hash: &str, tok: &str, ty: &str, body: &[u8]| {
        req(
            &addr,
            "PUT",
            &format!("/api/thumbs?path={path}&hash={hash}"),
            tok,
            Some(ty),
            body,
        )
        .code
    };
    let bolt = "acme/purchased/bolt.fg";
    // refusals: not a PNG, not PNG-typed, too large, a bad hash, a viewer, one who does not see
    // it, a path out of the folder
    assert_eq!(put(bolt, "h1", &ada, "image/png", b"GIF89a"), 400);
    assert_eq!(put(bolt, "h1", &ada, "application/json", PNG), 415);
    // (too large: refused from its Content-Length, before a byte of it is read)
    let mut s = TcpStream::connect(&addr).unwrap();
    write!(
        s,
        "PUT /api/thumbs?path={bolt}&hash=h1 HTTP/1.1\r\nHost: {addr}\r\nAuthorization: Bearer {ada}\r\n\
         Content-Type: image/png\r\nContent-Length: {}\r\n\r\n",
        forge_server::http::MAX_THUMB + 1
    )
    .unwrap();
    let mut out = String::new();
    s.read_to_string(&mut out).unwrap();
    assert!(out.starts_with("HTTP/1.1 413"), "{out}");
    assert_eq!(put(bolt, "../x", &ada, "image/png", PNG), 400);
    assert_eq!(put("acme/asm.fg", "h1", &bo, "image/png", PNG), 403, "a viewer");
    assert_eq!(put(bolt, "h1", &bo, "image/png", PNG), 404, "never said to exist");
    assert_eq!(put("../outside.fg", "h1", &own, "image/png", PNG), 404);
    assert_eq!(put("acme/none.fg", "h1", &own, "image/png", PNG), 404);
    assert_eq!(
        get(&addr, &format!("/api/thumbs?path={bolt}"), &ada).code,
        404,
        "none yet"
    );
    // stored, and served with its hash
    assert_eq!(put(bolt, "abc123", &ada, "image/png", PNG), 200);
    assert_eq!(
        put("acme/plan.dwg", "d1", &own, "image/png", PNG),
        200,
        "any file kind"
    );
    let g = get(&addr, &format!("/api/thumbs?path={bolt}"), &ada);
    assert_eq!(g.code, 200);
    assert_eq!(g.body, PNG);
    assert!(g.head.contains("Content-Type: image/png"), "{}", g.head);
    assert!(g.head.contains("ETag: \"abc123\""), "{}", g.head);
    assert_eq!(
        st(&entry(&addr, "acme/purchased", "bolt.fg", &ada), "thumb"),
        Some("abc123")
    );
    // at the cap, taken; then replaced whole
    let mut big = PNG.to_vec();
    big.resize(forge_server::http::MAX_THUMB, 0);
    assert_eq!(put(bolt, "full", &ada, "image/png", &big), 200);
    assert_eq!(
        get(&addr, &format!("/api/thumbs?path={bolt}"), &ada).body.len(),
        big.len()
    );
    assert_eq!(put(bolt, "def456", &ada, "image/png", PNG), 200);
    assert!(
        get(&addr, &format!("/api/thumbs?path={bolt}"), &ada)
            .head
            .contains("\"def456\"")
    );
    // bo does not see bolt: not served, unless through the assembly he sees, which places it
    assert_eq!(get(&addr, &format!("/api/thumbs?path={bolt}"), &bo).code, 404);
    let via = get(&addr, &format!("/api/thumbs?path={bolt}&doc=acme/asm.fg"), &bo);
    assert_eq!(via.code, 200, "geometry only, through the assembly");
    assert_eq!(via.body, PNG);
    assert_eq!(
        get(&addr, "/api/thumbs?path=acme/plan.dwg&doc=acme/asm.fg", &bo).code,
        200,
        "bo sees the drawing itself"
    );
    // the store is the server's own folder, named by hash, never by path
    let dir = root.join(".forgecad/server/thumbs");
    let files: Vec<String> = std::fs::read_dir(&dir)
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(files.len(), 2, "{files:?}");
    assert!(
        files.iter().all(|f| f.len() == 64 + 6 && f.ends_with(".thumb")),
        "{files:?}"
    );
    // a signed-out caller gets nothing
    assert_eq!(get(&addr, &format!("/api/thumbs?path={bolt}"), "").code, 401);
    h.stop();
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_long_listing_is_cut_and_says_so() {
    let root = project("long");
    std::fs::create_dir_all(root.join("many")).unwrap();
    for k in 0..forge_server::http::MAX_LIST + 3 {
        std::fs::write(root.join(format!("many/f{k:05}.txt")), "").unwrap();
    }
    let (addr, h) = serve(&root, false);
    let own = sign_in(&addr, "owner", PW);
    let r = get(&addr, "/api/files?dir=many", &own).json();
    assert_eq!(arr(&r, "entries").len(), forge_server::http::MAX_LIST);
    assert_eq!(r.get("truncated"), Some(&Json::Bool(true)));
    let top = get(&addr, "/api/files?dir=", &own).json();
    assert_eq!(top.get("truncated"), Some(&Json::Bool(false)));
    assert_eq!(arr(&top, "entries").len(), 1);
    h.stop();
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn the_account_display_names_sessions_own_device_tokens_and_the_version() {
    let root = project("me");
    std::fs::create_dir_all(&root).unwrap();
    let (addr, h) = serve(&root, false);
    let own = sign_in(&addr, "owner", PW);
    assert_eq!(
        post(
            &addr,
            "/api/accounts",
            &own,
            r#"{"name":"ada","password":"a long walk by the harbour"}"#
        )
        .code,
        200
    );
    let ada = sign_in(&addr, "ada", "a long walk by the harbour");
    // the version: this crate's, and its kernel
    let info = get(&addr, "/api/info", "").json();
    let v = st(&info, "version").unwrap();
    assert!(v.starts_with(env!("CARGO_PKG_VERSION")), "{v}");
    assert_eq!(st(&info, "kernel"), Some(forge_sync::KERNEL));
    // a display name: none, then one's own, trimmed and checked
    assert_eq!(
        get(&addr, "/api/me", &ada).json().get("display"),
        Some(&Json::Null)
    );
    let r = post(&addr, "/api/me", &ada, r#"{"display":"  Ada Lovelace  "}"#);
    assert_eq!(r.code, 200);
    assert_eq!(st(&r.json(), "display"), Some("Ada Lovelace"));
    assert_eq!(
        st(&get(&addr, "/api/me", &ada).json(), "display"),
        Some("Ada Lovelace")
    );
    assert_eq!(post(&addr, "/api/me", &ada, r#"{"display":"   "}"#).code, 400);
    assert_eq!(
        post(
            &addr,
            "/api/me",
            &ada,
            &format!(r#"{{"display":"{}"}}"#, "x".repeat(65))
        )
        .code,
        400
    );
    assert_eq!(
        post(&addr, "/api/me", &ada, r#"{"display":"a\u0007b"}"#).code,
        400
    );
    assert_eq!(post(&addr, "/api/me", &ada, r#"{}"#).code, 400);
    assert_eq!(post(&addr, "/api/me", "", r#"{"display":"x"}"#).code, 401);
    // one's own device token; not another's (unless an owner or admin)
    let m = post(
        &addr,
        "/api/accounts/ada/tokens",
        &ada,
        r#"{"label":"laptop","days":30}"#,
    );
    assert_eq!(m.code, 200);
    assert!(st(&m.json(), "token").unwrap().starts_with("fgd_"));
    assert_eq!(
        post(&addr, "/api/accounts/owner/tokens", &ada, r#"{"label":"x"}"#).code,
        403
    );
    assert_eq!(
        post(&addr, "/api/accounts/ada/tokens", &own, r#"{"label":"ci"}"#).code,
        200
    );
    // the sessions: client, address, made, last used, and which is this one
    let _second = sign_in(&addr, "ada", "a long walk by the harbour");
    let ts = arr(&get(&addr, "/api/accounts/ada/tokens", &ada).json(), "tokens");
    let sessions: Vec<&Json> = ts.iter().filter(|t| st(t, "kind") == Some("session")).collect();
    assert_eq!(sessions.len(), 2);
    for t in &sessions {
        assert_eq!(st(t, "client"), Some("desktop"));
        assert_eq!(st(t, "address"), Some("127.0.0.1"));
        assert!(t.get("created").and_then(Json::num).unwrap() > 1.6e9);
        assert!(t.get("last_used").and_then(Json::num).unwrap() > 1.6e9);
    }
    assert_eq!(
        sessions
            .iter()
            .filter(|t| t.get("this") == Some(&Json::Bool(true)))
            .count(),
        1
    );
    let devices: Vec<&Json> = ts.iter().filter(|t| st(t, "kind") == Some("device")).collect();
    assert_eq!(devices.len(), 2);
    assert!(devices.iter().all(|t| t.get("client") == Some(&Json::Null)));
    h.stop();
    let _ = std::fs::remove_dir_all(&root);
}
