//! A hosted assembly with a part this user may not read, in the app, headless
//! (research/hosted/DESIGN.md §17.10, hidden parts): the clone has the assembly but not the
//! restricted folder's part; the app asks the server for it, which sends built geometry and
//! anchors (never the source); the assembly builds with it in place, mated as before; the
//! browser shows the part with a lock and "geometry only"; opening it is refused with the reason.
//! `FORGE_SHOTS=DIR` saves the picture (at 2x) under DIR.

use forge_render::gui::{Gui, Headless};
use forge_server::accounts::{Accounts, FileDb, SiteRole};
use forge_server::sharing::{FileShareDb, Role, Sharing, Who};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

const ROBOT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/urdf");
const PW: &str = "correct horse battery staple";

fn dir(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("forge-restricted-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(d.join("acme")).unwrap();
    d.canonicalize().unwrap()
}

/// The robot arm, its finger moved into `acme/purchased/` (the restricted folder).
fn arm_text() -> String {
    std::fs::read_to_string(Path::new(ROBOT).join("arm2.fg"))
        .unwrap()
        .replace("\"finger.fg\"", "\"purchased/finger.fg\"")
}

fn ready(g: &Gui) -> bool {
    g.fg.as_ref().is_some_and(|s| {
        s.done == s.seq && s.sync.as_ref().is_some_and(|l| l.ready()) && !s.restricted.is_empty()
    }) && !g.loading()
        && g.shell
            .fg
            .as_ref()
            .and_then(|p| p.asm.as_ref())
            .is_some_and(|a| a.occ.iter().any(|o| o.restricted.is_some()))
}

#[test]
fn a_restricted_part_shows_in_full_and_never_opens() {
    let scale = if std::env::var("FORGE_SHOTS").is_ok() {
        2.0
    } else {
        1.0
    };
    let Ok(mut h) = Headless::new((1280.0, 800.0), scale) else {
        eprintln!("no GPU adapter: skipped");
        return;
    };
    // the server's folder: the whole project
    let srv = dir("srv");
    std::fs::create_dir_all(srv.join("acme/purchased")).unwrap();
    std::fs::write(srv.join("acme/arm2.fg"), arm_text()).unwrap();
    for f in ["base.fg", "link.fg"] {
        std::fs::copy(Path::new(ROBOT).join(f), srv.join("acme").join(f)).unwrap();
    }
    std::fs::copy(
        Path::new(ROBOT).join("finger.fg"),
        srv.join("acme/purchased/finger.fg"),
    )
    .unwrap();
    // accounts: the owner, and ana, an editor of acme kept out of acme/purchased
    let acc = Accounts::new(Box::new(
        FileDb::open(srv.join(".forgecad/server/accounts.json")).unwrap(),
    ));
    acc.bootstrap("owner", PW).unwrap();
    let (_, own) = acc.sign_in("owner", PW, "127.0.0.1", "test").unwrap();
    let (ana, _) = acc
        .create(&own, "ana", SiteRole::Member, Some("a long walk by the harbour"))
        .unwrap();
    let token = acc.mint_device(&own, "ana", "laptop", None).unwrap();
    let sharing = Sharing::open(Box::new(FileShareDb::new(srv.join(".forgecad/server")))).unwrap();
    sharing
        .grant(&own, "acme", Who::Account(ana.id), Role::Editor, "ana")
        .unwrap();
    sharing.restrict(&own, "acme/purchased", true).unwrap();
    let mut c = forge_server::Config::new(srv.clone(), vec![]);
    c.accounts = Some(Arc::new(acc));
    c.sharing = Some(Arc::new(sharing));
    let server = forge_server::start_on(std::net::TcpListener::bind("127.0.0.1:0").unwrap(), c).unwrap();

    // ana's clone: everything ana may read (no acme/purchased)
    let pa = dir("ana");
    std::fs::write(pa.join("acme/arm2.fg"), arm_text()).unwrap();
    for f in ["base.fg", "link.fg"] {
        std::fs::copy(Path::new(ROBOT).join(f), pa.join("acme").join(f)).unwrap();
    }
    std::fs::create_dir_all(pa.join(".forgecad")).unwrap();
    std::fs::write(pa.join(".forgecad/remote.toml"), "remote = \"acme\"\n").unwrap();
    let user = std::env::temp_dir().join(format!("forge-restricted-remotes-{}.toml", std::process::id()));
    std::fs::write(
        &user,
        format!(
            "[remote.acme]\nurl = \"ws://{}/sync\"\ntoken = \"{token}\"\nprojects = \"{}\"\n",
            server.addr,
            pa.display()
        ),
    )
    .unwrap();
    forge_remote::set_user_file(Some(user.clone()));

    h.step();
    h.gui.open(pa.join("acme/arm2.fg").to_str().unwrap());
    let t0 = Instant::now();
    while !ready(&h.gui) {
        h.step();
        assert!(
            t0.elapsed() < Duration::from_secs(90),
            "never built with the provided part: {} / {:?}",
            h.gui.shell.status,
            h.gui.fg.as_ref().map(|s| (&s.restricted, &s.sync_said))
        );
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(h.until(|g| !g.loading()));
    let s = h.gui.fg.as_ref().unwrap();
    assert_eq!(s.restricted, vec!["purchased/finger.fg".to_string()]);
    assert!(
        !pa.join("acme/purchased/finger.fg").exists(),
        "no source came to the clone"
    );
    // the assembly built, the finger in place (no part-file error)
    let p = h.gui.shell.fg.as_ref().unwrap();
    assert!(
        !p.issues.iter().any(|i| i.text.contains("finger")),
        "{:?}",
        p.issues.iter().map(|i| &i.text).collect::<Vec<_>>()
    );
    let a = p.asm.as_ref().unwrap();
    let finger = a
        .tree
        .nodes
        .iter()
        .find(|n| n.key == "finger")
        .expect("the finger's row");
    assert_eq!(finger.icon, "lock");
    assert!(finger.detail.contains("geometry only"), "{}", finger.detail);
    assert!(a.occ.iter().filter(|o| o.restricted.is_some()).count() == 1);
    assert_eq!(
        finger.hint,
        "Restricted at acme/purchased/: you can see its shape, place it and mate to it, but not open or edit its text"
    );
    shot(&h, "app-restricted");

    // opening it is refused, with why; nothing opens
    h.gui
        .shell
        .fg
        .as_mut()
        .unwrap()
        .out
        .push(forge_render::shell::fg::FgAct::OpenFile(
            pa.join("acme/purchased/finger.fg").to_string_lossy().into_owned(),
        ));
    h.step();
    h.step();
    assert!(
        h.gui.shell.status.contains("geometry only"),
        "{}",
        h.gui.shell.status
    );
    assert!(h.gui.shell.open_paths.is_empty());

    server.stop();
    for d in [&srv, &pa] {
        let _ = std::fs::remove_dir_all(d);
    }
    let _ = std::fs::remove_file(&user);
}

fn shot(h: &Headless, name: &str) {
    let Ok(dir) = std::env::var("FORGE_SHOTS") else {
        return;
    };
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(Path::new(&dir).join(format!("{name}.png")), h.png().unwrap()).unwrap();
}
