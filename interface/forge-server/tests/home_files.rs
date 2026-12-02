//! Home's file operations on the server (research/hosted/HOME.md §3.4–§3.6): plan and apply under
//! the sharing model (editor on every touched path, a restriction's cut, documents open in a room),
//! uploads staged under their limits and dropped on cancel, `..` refused, each apply audited.
#![cfg(not(target_os = "wasi"))]
#![allow(dead_code)]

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

fn err_of(r: &Res) -> String {
    st(&r.json(), "error").unwrap_or("").to_string()
}

/// ada edits acme; bo views acme (and has frame.fg open in a room); acme/purchased is restricted
/// above ada's grant.
fn setup(tag: &str) -> (String, forge_server::Handle, PathBuf, String, String, String) {
    let root = project(tag);
    std::fs::create_dir_all(root.join("acme/purchased")).unwrap();
    std::fs::write(root.join("acme/plate.fg"), PART).unwrap();
    std::fs::write(
        root.join("acme/frame.fg"),
        "assembly\n\nbase = part(\"plate.fg\", ground: true)\n",
    )
    .unwrap();
    std::fs::write(root.join("acme/purchased/bolt.fg"), PART).unwrap();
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
    for b in [
        r#"{"scope":"acme","name":"ada","role":"editor"}"#,
        r#"{"scope":"acme","name":"bo","role":"viewer"}"#,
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
    (addr, h, root, own, ada, bo)
}

fn plan(addr: &str, tok: &str, body: &str) -> Res {
    post(addr, "/api/files/plan", tok, body)
}

fn apply(addr: &str, tok: &str, plan: &Res) -> Res {
    let mut s = String::new();
    plan.json().write(&mut s);
    post(addr, "/api/files/apply", tok, &format!(r#"{{"plan":{s}}}"#))
}

#[test]
fn an_editor_plans_and_applies_and_each_apply_is_audited() {
    let (addr, h, root, own, ada, _bo) = setup("ops");
    // a new folder
    let p = plan(&addr, &ada, r#"{"op":"new_folder","path":"acme/jigs"}"#);
    assert_eq!(p.code, 200, "{}", err_of(&p));
    assert_eq!(apply(&addr, &ada, &p).code, 200);
    assert!(root.join("acme/jigs").is_dir());
    // a copy
    let p = plan(
        &addr,
        &ada,
        r#"{"op":"copy","from":"acme/plate.fg","to":"acme/plate-copy.fg"}"#,
    );
    assert_eq!(apply(&addr, &ada, &p).code, 200);
    assert!(root.join("acme/plate-copy.fg").is_file());
    // a name the listing could not show is never made
    let r = plan(
        &addr,
        &ada,
        r#"{"op":"copy","from":"acme/plate.fg","to":"acme/plate copy.fg"}"#,
    );
    assert_eq!(r.code, 400, "{}", err_of(&r));
    // a remove's preview names its user
    let p = plan(&addr, &ada, r#"{"op":"remove","path":"acme/plate.fg"}"#);
    let w = arr(&p.json(), "warnings");
    assert_eq!(
        (st(&w[0], "file"), w[0].get("line").and_then(Json::num)),
        (Some("acme/frame.fg"), Some(3.0))
    );
    // changed since: refused until planned again
    std::fs::write(root.join("acme/frame.fg"), "assembly\n").unwrap();
    let stale = apply(&addr, &ada, &p);
    assert_eq!(stale.code, 409, "{}", err_of(&stale));
    let p = plan(&addr, &ada, r#"{"op":"remove","path":"acme/plate.fg"}"#);
    assert_eq!(apply(&addr, &ada, &p).code, 200);
    assert!(!root.join("acme/plate.fg").exists());
    // audited
    let a = get(&addr, "/api/audit", &own);
    let text = String::from_utf8_lossy(&a.body).into_owned();
    for what in ["files-new-folder", "files-copy", "files-remove"] {
        assert!(text.contains(what), "{what}: {text}");
    }
    h.stop();
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_viewer_an_open_document_a_restriction_and_dot_dot_are_refused() {
    let (addr, h, root, _own, ada, bo) = setup("refusals");
    // a viewer: the preview, but no apply
    let p = plan(&addr, &bo, r#"{"op":"remove","path":"acme/plate.fg"}"#);
    assert_eq!(p.code, 200);
    let r = apply(&addr, &bo, &p);
    assert_eq!(r.code, 403);
    assert!(err_of(&r).contains("you're a viewer"), "{}", err_of(&r));
    assert!(root.join("acme/plate.fg").exists());
    // a document open in a room: named, never changed under it
    let (_rd, _wr) = join(&addr, &bo, "acme/plate.fg");
    let p = plan(&addr, &ada, r#"{"op":"remove","path":"acme/plate.fg"}"#);
    let r = apply(&addr, &ada, &p);
    assert_eq!(r.code, 409);
    assert_eq!(
        err_of(&r),
        "bo has plate.fg open. Ask them to close it, or try again once they have."
    );
    drop((_rd, _wr));
    // the restricted folder: ada's grant above it does not reach (it isn't there, for her)
    let r = plan(&addr, &ada, r#"{"op":"new_folder","path":"acme/purchased/x"}"#);
    assert_eq!(r.code, 404, "{}", err_of(&r));
    assert!(!root.join("acme/purchased/x").exists());
    // .. and the server's own files
    for body in [
        r#"{"op":"new_folder","path":"../x"}"#,
        r#"{"op":"new_folder","path":"acme/../../x"}"#,
        r#"{"op":"copy","from":"acme/plate.fg","to":".forgecad/x.fg"}"#,
    ] {
        let r = plan(&addr, &ada, body);
        assert!(r.code >= 400, "{body}: {}", r.code);
    }
    let r = req(
        &addr,
        "POST",
        "/api/files/upload?path=../evil.fg&offset=0",
        &ada,
        Some("application/octet-stream"),
        b"x",
    );
    assert_eq!(r.code, 400, "{}", err_of(&r));
    assert!(!root.parent().unwrap().join("evil.fg").exists());
    h.stop();
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn uploads_are_staged_within_limits_applied_whole_and_cancelled_to_nothing() {
    let (addr, h, root, _own, ada, bo) = setup("upload");
    let info = get(&addr, "/api/info", "").json();
    let limits = info.get("limits").unwrap();
    assert_eq!(
        limits.get("file").and_then(Json::num),
        Some((200u64 << 20) as f64)
    );
    assert_eq!(
        limits.get("import").and_then(Json::num),
        Some((1u64 << 30) as f64)
    );
    // the pre-check, before any byte: a clash, a viewer, a size past the limit
    let c = plan(
        &addr,
        &ada,
        r#"{"op":"check","files":[{"path":"acme/new.fg","size":10},{"path":"acme/plate.fg","size":10},{"path":"acme/big.step","size":300000000}]}"#,
    );
    let f = arr(&c.json(), "files");
    assert_eq!(f[0].get("refused"), Some(&Json::Null));
    assert!(st(&f[1], "refused").unwrap().contains("already here"));
    assert!(st(&f[2], "refused").unwrap().contains("200 MB"));
    let c = plan(
        &addr,
        &bo,
        r#"{"op":"check","files":[{"path":"acme/new.fg","size":10}]}"#,
    );
    assert_eq!(
        st(&arr(&c.json(), "files")[0], "refused"),
        Some("You can't add files to acme: you're a viewer.")
    );
    // chunks in order, then the write applied from them
    let up = |path: &str, off: usize, b: &[u8]| {
        req(
            &addr,
            "POST",
            &format!("/api/files/upload?path={path}&offset={off}"),
            &ada,
            Some("application/octet-stream"),
            b,
        )
    };
    assert_eq!(up("acme/new.fg", 0, &PART.as_bytes()[..20]).code, 200);
    let wrong = up("acme/new.fg", 5, b"x");
    assert_eq!(wrong.code, 409);
    assert_eq!(wrong.json().get("have").and_then(Json::num), Some(20.0));
    assert_eq!(up("acme/new.fg", 20, &PART.as_bytes()[20..]).code, 200);
    // a chunk past 1 MiB is refused (the server may close before reading it)
    let big = std::panic::catch_unwind(|| up("acme/big.fg", 0, &vec![b'x'; (1 << 20) + 1]).code);
    assert!(big.as_ref().map_or(true, |c| *c == 413), "{:?}", big.ok());
    assert!(!root.join("acme/big.fg").exists());
    let p = plan(&addr, &ada, r#"{"op":"write","files":[{"path":"acme/new.fg"}]}"#);
    assert_eq!(p.code, 200, "{}", err_of(&p));
    assert_eq!(apply(&addr, &ada, &p).code, 200);
    assert_eq!(std::fs::read_to_string(root.join("acme/new.fg")).unwrap(), PART);
    // cancel: the staged bytes dropped, nothing written
    assert_eq!(up("acme/late.fg", 0, b"half a part").code, 200);
    let staging = root.join(".forgecad/server/staging");
    let count = || walk(&staging);
    assert_eq!(count(), 1);
    assert_eq!(
        req(
            &addr,
            "DELETE",
            "/api/files/upload?path=acme/late.fg",
            &ada,
            None,
            b""
        )
        .code,
        200
    );
    assert_eq!(count(), 0);
    assert!(!root.join("acme/late.fg").exists());
    h.stop();
    let _ = std::fs::remove_dir_all(&root);
}

/// Files under `d`, recursively.
fn walk(d: &std::path::Path) -> usize {
    std::fs::read_dir(d).map_or(0, |rd| {
        rd.flatten()
            .map(|e| if e.path().is_dir() { walk(&e.path()) } else { 1 })
            .sum()
    })
}
