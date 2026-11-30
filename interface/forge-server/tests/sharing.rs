//! Sharing through the real server (research/hosted/DESIGN.md §17.10): a part that is not shared
//! with an account is refused at the door (and never said to exist), a viewer's edit is refused
//! by id, a revoked viewer's connection stops, the file list holds only what the account sees,
//! a restricted folder keeps out everyone above it but its own team, and every change is in the
//! audit log, whose hash chain holds.
#![cfg(not(target_os = "wasi"))]

use forge_server::accounts::{Accounts, FileDb};
use forge_server::sharing::{FileShareDb, Sharing};
use forge_server::{Config, StoreKind, start_on};
use forge_sync::wire::{Down, Json, Up};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::Arc;

const PART: &str = "shared w = 40\nsketch plan(on: xy) {\n  o = rect(center: (0, 0), size: (w, 30))\n}\nbase = extrude(plan, 10)\n";
const PW: &str = "violet staircase under rain";

fn http(addr: &str, method: &str, path: &str, token: &str, body: Option<&str>) -> (u16, Json) {
    let mut s = TcpStream::connect(addr).unwrap();
    let mut req = format!("{method} {path} HTTP/1.1\r\nHost: {addr}\r\nAuthorization: Bearer {token}\r\n");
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
    (
        head[9..12].parse().unwrap(),
        forge_sync::wire::read(b).unwrap_or(Json::Null),
    )
}

fn sign_in(addr: &str, name: &str, pw: &str) -> String {
    let (code, b) = http(
        addr,
        "POST",
        "/api/signin",
        "",
        Some(&format!(r#"{{"name":"{name}","password":"{pw}"}}"#)),
    );
    assert_eq!(code, 200, "{name}");
    b.get("token").and_then(Json::str).unwrap().to_string()
}

fn join(addr: &str, token: &str, doc: &str) -> (forge_ws::Reader, forge_ws::Writer, Down) {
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
    let d = next(&mut r);
    (r, w, d)
}

/// The next message that is not a presence update (those come on every join and leave).
fn next(r: &mut forge_ws::Reader) -> Down {
    loop {
        match r.read() {
            Ok(forge_ws::Msg::Text(t)) => match Down::parse(&t).unwrap() {
                Down::Presence { .. } => continue,
                d => return d,
            },
            x => panic!("{x:?}"),
        }
    }
}

fn set_w(v: f64) -> forge_sync::Edit {
    forge_lang::error::Op::SetParam {
        param: forge_lang::error::ParamKey::parse("w").unwrap(),
        value: forge_lang::error::Literal {
            value: v,
            dim: forge_lang::values::Dim::Length,
        },
    }
    .into()
}

#[test]
fn sharing_is_enforced_at_the_door_on_every_edit_and_in_the_file_list() {
    let root = std::env::temp_dir().join(format!("forge-share-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    for d in ["acme/purchased", "other"] {
        std::fs::create_dir_all(root.join(d)).unwrap();
    }
    for f in ["acme/frame.fg", "acme/purchased/bolt.fg", "other/secret.fg"] {
        std::fs::write(root.join(f), PART).unwrap();
    }
    let acc = Accounts::new(Box::new(
        FileDb::open(root.join(".forgecad/server/accounts.json")).unwrap(),
    ));
    acc.bootstrap("owner", PW).unwrap();
    let mut c = Config::new(root.clone(), vec![]);
    c.store = StoreKind::File;
    c.accounts = Some(Arc::new(acc));
    c.sharing = Some(Arc::new(
        Sharing::open(Box::new(FileShareDb::new(root.join(".forgecad/server")))).unwrap(),
    ));
    let h = start_on(TcpListener::bind("127.0.0.1:0").unwrap(), c).unwrap();
    let addr = h.addr.to_string();
    let own = sign_in(&addr, "owner", PW);
    for (n, pw) in [
        ("ada", "a long walk by the harbour"),
        ("bo", "green kettle on the stove"),
        ("cy", "seven paper boats at noon"),
    ] {
        let (code, _) = http(
            &addr,
            "POST",
            "/api/accounts",
            &own,
            Some(&format!(r#"{{"name":"{n}","password":"{pw}"}}"#)),
        );
        assert_eq!(code, 200);
    }
    // acme: ada views, bo edits; purchased/ restricted to the team buyers (cy)
    let ok = |r: (u16, Json)| assert_eq!(r.0, 200, "{}", forge_sync::wire::write(&r.1));
    ok(http(
        &addr,
        "POST",
        "/api/sharing/grants",
        &own,
        Some(r#"{"scope":"acme","name":"ada","role":"viewer"}"#),
    ));
    ok(http(
        &addr,
        "POST",
        "/api/sharing/grants",
        &own,
        Some(r#"{"scope":"acme","name":"bo","role":"editor"}"#),
    ));
    let (_, t) = http(&addr, "POST", "/api/teams", &own, Some(r#"{"name":"buyers"}"#));
    let team = t.get("id").and_then(Json::num).unwrap() as u64;
    ok(http(
        &addr,
        "POST",
        &format!("/api/teams/{team}/members"),
        &own,
        Some(r#"{"name":"cy"}"#),
    ));
    ok(http(
        &addr,
        "POST",
        "/api/sharing/grants",
        &own,
        Some(r#"{"scope":"acme/purchased","kind":"team","name":"buyers","role":"editor"}"#),
    ));
    ok(http(
        &addr,
        "POST",
        "/api/sharing/restrict",
        &own,
        Some(r#"{"scope":"acme/purchased"}"#),
    ));
    let (ada, bo, cy) = (
        sign_in(&addr, "ada", "a long walk by the harbour"),
        sign_in(&addr, "bo", "green kettle on the stove"),
        sign_in(&addr, "cy", "seven paper boats at noon"),
    );
    // the door: a part not shared is refused, with the same words whether or not it exists
    let refused =
        |d: &Down| matches!(d, Down::Closing { retry: false, text } if text.contains("do not have access"));
    assert!(refused(&join(&addr, &ada, "other/secret.fg").2));
    assert!(
        refused(&join(&addr, &bo, "acme/purchased/bolt.fg").2),
        "restricted: bo's acme grant stops there"
    );
    assert!(
        refused(&join(&addr, &cy, "acme/frame.fg").2),
        "cy is only a buyer"
    );
    assert!(matches!(
        join(&addr, &cy, "acme/purchased/bolt.fg").2,
        Down::Welcome { .. }
    ));
    // a viewer's edit is refused by id; an editor's commits
    let (mut ar, mut aw, d) = join(&addr, &ada, "acme/frame.fg");
    let Down::Welcome { seq, .. } = d else {
        panic!("{d:?}")
    };
    aw.send(
        &Up::Op {
            base: seq,
            id: 1,
            op: set_w(41.0),
        }
        .text(),
    )
    .unwrap();
    assert!(
        matches!(next(&mut ar), Down::Refused { id: 1, refusal: forge_sync::Refusal::Invalid { why } } if why.contains("view this part"))
    );
    let (mut br, mut bw, _) = join(&addr, &bo, "acme/frame.fg");
    bw.send(
        &Up::Op {
            base: seq,
            id: 1,
            op: set_w(42.0),
        }
        .text(),
    )
    .unwrap();
    assert!(matches!(next(&mut br), Down::Ack { .. }));
    // the file list: only what each account sees, with its role
    let files = |tok: &str| {
        let (_, j) = http(&addr, "GET", "/api/files", tok, None);
        forge_server::util::arr(j.get("files").unwrap())
            .unwrap()
            .iter()
            .map(|f| {
                format!(
                    "{}:{}",
                    f.get("path").and_then(Json::str).unwrap(),
                    f.get("role").and_then(Json::str).unwrap()
                )
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(files(&ada), ["acme/frame.fg:viewer"]);
    assert_eq!(files(&cy), ["acme/purchased/bolt.fg:editor"]);
    assert_eq!(files(&own).len(), 3);
    // who can see bolt.fg and why
    let (_, why) = http(
        &addr,
        "GET",
        "/api/why?path=acme%2Fpurchased%2Fbolt.fg",
        &own,
        None,
    );
    let w = forge_sync::wire::write(&why);
    assert!(
        w.contains("\"restricted_at\":\"acme/purchased\"") && w.contains("\"team\":\"buyers\""),
        "{w}"
    );
    // ada and bo do not see it (their grants at acme are cut, and listed as cut to the owner)
    let people = forge_sync::wire::write(why.get("people").unwrap());
    assert!(
        !people.contains("\"name\":\"ada\"") && !people.contains("\"name\":\"bo\""),
        "{people}"
    );
    let cut = forge_sync::wire::write(why.get("cut").unwrap());
    assert!(
        cut.contains("\"name\":\"ada\"") && cut.contains("\"scope\":\"acme\""),
        "{cut}"
    );
    // revoke ada's grant: her open connection stops at her next message
    let (_, m) = http(&addr, "GET", "/api/sharing", &own, None);
    let gid = forge_server::util::arr(m.get("grants").unwrap())
        .unwrap()
        .iter()
        .find(|g| g.get("role").and_then(Json::str) == Some("viewer"))
        .and_then(|g| g.get("id")?.num())
        .unwrap() as u64;
    ok(http(
        &addr,
        "POST",
        &format!("/api/sharing/grants/{gid}/revoke"),
        &own,
        None,
    ));
    aw.send(&Up::Ping { t: 1.0 }.text()).unwrap();
    // (bo's edit, broadcast to her before, may come first)
    let closing = loop {
        match next(&mut ar) {
            Down::Applied { .. } | Down::Pong { .. } => continue,
            d => break d,
        }
    };
    assert!(
        matches!(&closing, Down::Closing { retry: false, text } if text.contains("removed")),
        "{closing:?}"
    );
    // a member cannot change sharing or read the audit log
    assert_eq!(
        http(
            &addr,
            "POST",
            "/api/sharing/grants",
            &bo,
            Some(r#"{"scope":"acme","name":"cy","role":"viewer"}"#)
        )
        .0,
        403
    );
    assert_eq!(http(&addr, "GET", "/api/audit", &bo, None).0, 403);
    // the audit log: every change, the sign-ins, and an intact chain
    let (_, log) = http(&addr, "GET", "/api/audit", &own, None);
    assert_eq!(
        log.get("chain_ok").and_then(forge_server::util::boolean),
        Some(true)
    );
    let l = forge_sync::wire::write(&log);
    for action in [
        "account-add",
        "grant",
        "team-add",
        "team-join",
        "restrict",
        "revoke",
        "signin",
    ] {
        assert!(l.contains(&format!("\"action\":\"{action}\"")), "{action} in {l}");
    }
    h.stop();
    let _ = std::fs::remove_dir_all(&root);
}

/// A hidden part in a visible assembly: the viewer gets its built geometry and anchors (never its
/// source), builds the assembly with them, and cannot open the part; a part the assembly does not
/// place, or an assembly they cannot see, is refused.
#[test]
fn a_hidden_part_is_served_as_geometry_only() {
    let root = std::env::temp_dir().join(format!("forge-hidden-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("acme/purchased")).unwrap();
    let ex = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../examples/robot");
    for f in ["base.fg", "link.fg"] {
        std::fs::copy(ex.join(f), root.join("acme").join(f)).unwrap();
    }
    std::fs::copy(ex.join("finger.fg"), root.join("acme/purchased/finger.fg")).unwrap();
    let arm = std::fs::read_to_string(ex.join("arm2.fg"))
        .unwrap()
        .replace("\"finger.fg\"", "\"purchased/finger.fg\"");
    std::fs::write(root.join("acme/arm2.fg"), &arm).unwrap();
    let acc = Accounts::new(Box::new(
        FileDb::open(root.join(".forgecad/server/accounts.json")).unwrap(),
    ));
    acc.bootstrap("owner", PW).unwrap();
    let mut c = Config::new(root.clone(), vec![]);
    c.accounts = Some(Arc::new(acc));
    c.sharing = Some(Arc::new(
        Sharing::open(Box::new(FileShareDb::new(root.join(".forgecad/server")))).unwrap(),
    ));
    let h = start_on(TcpListener::bind("127.0.0.1:0").unwrap(), c).unwrap();
    let addr = h.addr.to_string();
    let own = sign_in(&addr, "owner", PW);
    http(
        &addr,
        "POST",
        "/api/accounts",
        &own,
        Some(r#"{"name":"ada","password":"a long walk by the harbour"}"#),
    );
    http(
        &addr,
        "POST",
        "/api/sharing/grants",
        &own,
        Some(r#"{"scope":"acme","name":"ada","role":"viewer"}"#),
    );
    http(
        &addr,
        "POST",
        "/api/sharing/restrict",
        &own,
        Some(r#"{"scope":"acme/purchased"}"#),
    );
    let ada = sign_in(&addr, "ada", "a long walk by the harbour");
    // she sees the assembly, not the finger
    assert!(matches!(
        join(&addr, &ada, "acme/arm2.fg").2,
        Down::Welcome { .. }
    ));
    assert!(matches!(
        join(&addr, &ada, "acme/purchased/finger.fg").2,
        Down::Closing { retry: false, .. }
    ));
    // its geometry and anchors, through the assembly
    let (code, j) = http(
        &addr,
        "GET",
        "/api/part?doc=acme%2Farm2.fg&part=acme%2Fpurchased%2Ffinger.fg",
        &ada,
        None,
    );
    assert_eq!(code, 200, "{}", forge_sync::wire::write(&j));
    assert_eq!(
        j.get("can_open").and_then(forge_server::util::boolean),
        Some(false)
    );
    let step = j.get("step").and_then(Json::str).unwrap();
    let source = std::fs::read_to_string(root.join("acme/purchased/finger.fg")).unwrap();
    let first_line = source.lines().find(|l| l.contains('=')).unwrap();
    assert!(!step.contains(first_line.trim()), "no source in what is served");
    let refs = forge_sync::provided::refs_from(j.get("anchors").unwrap()).unwrap();
    assert!(refs.iter().any(|(n, _)| n == "glide"));
    // her client: the project without the finger's file builds the assembly with the geometry
    let mine = std::env::temp_dir().join(format!("forge-hidden-client-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&mine);
    std::fs::create_dir_all(mine.join("purchased")).unwrap();
    for f in ["base.fg", "link.fg", "arm2.fg"] {
        std::fs::copy(root.join("acme").join(f), mine.join(f)).unwrap();
    }
    let mine = mine.canonicalize().unwrap();
    let p = forge_lang::asm::provided_from_step(step.as_bytes(), refs, 1).unwrap();
    forge_lang::asm::provide_part(mine.join("purchased/finger.fg"), Some(p));
    let opts = forge_lang::Options {
        dir: Some(mine.clone()),
        ..Default::default()
    };
    let (run, _) = forge_lang::run(&arm, opts, Default::default());
    forge_lang::asm::provide_part(mine.join("purchased/finger.fg"), None);
    assert!(run.errors.is_empty(), "{:?}", run.errors);
    let occ = &run.asm.as_ref().unwrap().occurrences;
    assert_eq!(occ.len(), 4);
    assert!(occ.iter().any(|(n, _, _)| n == "finger"), "{occ:?}");
    // refused: a part this assembly does not place; an assembly she cannot see
    std::fs::write(root.join("acme/purchased/other.fg"), PART).unwrap();
    let (code, _) = http(
        &addr,
        "GET",
        "/api/part?doc=acme%2Farm2.fg&part=acme%2Fpurchased%2Fother.fg",
        &ada,
        None,
    );
    assert_eq!(code, 403);
    let (code, _) = http(
        &addr,
        "GET",
        "/api/part?doc=acme%2Fpurchased%2Fother.fg&part=acme%2Fpurchased%2Ffinger.fg",
        &ada,
        None,
    );
    assert_eq!(code, 403);
    h.stop();
    let _ = std::fs::remove_dir_all(&root);
    let _ = std::fs::remove_dir_all(&mine);
}

/// Release (DESIGN.md §17.10, Q10): an editor releases; everyone in the part is told; a viewer
/// cannot; the tag names the releaser and `git verify-tag` verifies it with the server's key.
#[test]
fn an_editor_releases_and_git_verifies_the_signed_tag() {
    let root = std::env::temp_dir().join(format!("forge-release-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("acme")).unwrap();
    std::fs::write(root.join("acme/frame.fg"), PART).unwrap();
    let acc = Accounts::new(Box::new(
        FileDb::open(root.join(".forgecad/server/accounts.json")).unwrap(),
    ));
    acc.bootstrap("owner", PW).unwrap();
    let mut c = Config::new(root.clone(), vec![]);
    c.accounts = Some(Arc::new(acc));
    c.sharing = Some(Arc::new(
        Sharing::open(Box::new(FileShareDb::new(root.join(".forgecad/server")))).unwrap(),
    ));
    let h = start_on(TcpListener::bind("127.0.0.1:0").unwrap(), c).unwrap();
    let addr = h.addr.to_string();
    let own = sign_in(&addr, "owner", PW);
    for (n, pw) in [
        ("ada", "a long walk by the harbour"),
        ("bo", "green kettle on the stove"),
    ] {
        http(
            &addr,
            "POST",
            "/api/accounts",
            &own,
            Some(&format!(r#"{{"name":"{n}","password":"{pw}"}}"#)),
        );
    }
    http(
        &addr,
        "POST",
        "/api/sharing/grants",
        &own,
        Some(r#"{"scope":"acme","name":"ada","role":"viewer"}"#),
    );
    http(
        &addr,
        "POST",
        "/api/sharing/grants",
        &own,
        Some(r#"{"scope":"acme","name":"bo","role":"editor"}"#),
    );
    let (ada, bo) = (
        sign_in(&addr, "ada", "a long walk by the harbour"),
        sign_in(&addr, "bo", "green kettle on the stove"),
    );
    let (mut ar, mut aw, _) = join(&addr, &ada, "acme/frame.fg");
    let (mut br, mut bw, _) = join(&addr, &bo, "acme/frame.fg");
    let skip = |r: &mut forge_ws::Reader| loop {
        match next(r) {
            Down::Presence { .. } | Down::Applied { .. } => continue,
            d => break d,
        }
    };
    aw.send(
        &Up::Release {
            reason: "first article".into(),
        }
        .text(),
    )
    .unwrap();
    assert!(matches!(skip(&mut ar), Down::Error { text } if text.contains("only an editor")));
    bw.send(
        &Up::Release {
            reason: "first article".into(),
        }
        .text(),
    )
    .unwrap();
    let got = skip(&mut br);
    let Down::Released { rev, tag, by } = got else {
        panic!("{got:?}")
    };
    assert_eq!((rev.as_str(), by.as_str()), ("A", "bo"));
    assert!(matches!(skip(&mut ar), Down::Released { .. }), "everyone is told");
    // git verifies the tag with the server's key
    let (_, k) = http(&addr, "GET", "/api/release-key", &bo, None);
    std::fs::write(
        root.join("allowed"),
        format!("{}\n", k.get("allowed_signers").and_then(Json::str).unwrap()),
    )
    .unwrap();
    let out = std::process::Command::new("git")
        .arg("-C")
        .arg(&root)
        // (ssh-keygen verifies: a machine's own gpg.ssh.program may only sign)
        .args(["-c", "gpg.format=ssh", "-c", "gpg.ssh.program=ssh-keygen", "-c"])
        .arg(format!(
            "gpg.ssh.allowedSignersFile={}",
            root.join("allowed").display()
        ))
        .args(["verify-tag", &tag])
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let shown = std::process::Command::new("git")
        .arg("-C")
        .arg(&root)
        .args(["cat-file", "tag", &tag])
        .output()
        .unwrap();
    assert!(String::from_utf8_lossy(&shown.stdout).contains("ForgeCAD-Releaser: bo"));
    h.stop();
    let _ = std::fs::remove_dir_all(&root);
}
