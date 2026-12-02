//! Signing in to a served project's server from the desktop app, headless (research/hosted/
//! DESIGN.md §17.10, Q1): the project names its remote, this computer has no sign-in for it; the
//! part does not open, and the Sign in window asks for one. A wrong password says so; the right
//! one keeps the address and the session token in the user's remotes.toml (the user's alone),
//! and the part opens and syncs. `FORGE_SHOTS=DIR` saves the window's picture (at 2x).

use forge_render::gui::{Gui, Headless};
use forge_server::accounts::{Accounts, FileDb, SiteRole};
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

const DOC: &str = "shared w = 40\nsketch plan(on: xy) {\n  o = rect(center: (0, 0), size: (w, 30))\n}\nbase = extrude(plan, 10)\n";
const PW: &str = "a long walk by the harbour";

fn wait(h: &mut Headless, what: &str, done: impl Fn(&Gui) -> bool) {
    let t0 = Instant::now();
    while !done(&h.gui) {
        h.step();
        assert!(
            t0.elapsed() < Duration::from_secs(60),
            "timed out: {what}: {} / {:?}",
            h.gui.shell.status,
            h.gui.shell.signin.as_ref().map(|f| (&f.error, f.busy))
        );
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn type_into(h: &mut Headless, place: &str, text: &str) {
    assert!(h.click(place), "{place}");
    h.step();
    h.text(text);
    h.step();
}

#[test]
fn the_app_asks_for_a_sign_in_and_keeps_it_for_the_user() {
    let scale = if std::env::var("FORGE_SHOTS").is_ok() {
        2.0
    } else {
        1.0
    };
    let Ok(mut h) = Headless::new((1280.0, 800.0), scale) else {
        eprintln!("no GPU adapter: skipped");
        return;
    };
    let pid = std::process::id();
    let srv = std::env::temp_dir().join(format!("forge-signin-srv-{pid}"));
    let _ = std::fs::remove_dir_all(&srv);
    std::fs::create_dir_all(&srv).unwrap();
    std::fs::write(srv.join("part.fg"), DOC).unwrap();
    let acc = Accounts::new(Box::new(
        FileDb::open(srv.join(".forgecad/server/accounts.json")).unwrap(),
    ));
    acc.bootstrap("owner", "correct horse battery staple").unwrap();
    let (_, own) = acc
        .sign_in("owner", "correct horse battery staple", "127.0.0.1", "test")
        .unwrap();
    acc.create(&own, "ana", SiteRole::Member, Some(PW)).unwrap();
    let mut c = forge_server::Config::new(srv.clone(), vec![]);
    c.accounts = Some(Arc::new(acc));
    let server = forge_server::start_on(std::net::TcpListener::bind("127.0.0.1:0").unwrap(), c).unwrap();

    // ana's clone names the remote; this computer has no remotes.toml yet
    let p = std::env::temp_dir().join(format!("forge-signin-ana-{pid}"));
    let _ = std::fs::remove_dir_all(&p);
    std::fs::create_dir_all(p.join(".forgecad")).unwrap();
    std::fs::write(p.join("part.fg"), DOC).unwrap();
    std::fs::write(p.join(".forgecad/remote.toml"), "remote = \"acme\"\n").unwrap();
    let p = p.canonicalize().unwrap();
    let user = std::env::temp_dir().join(format!("forge-signin-remotes-{pid}/remotes.toml"));
    let _ = std::fs::remove_dir_all(user.parent().unwrap());
    forge_remote::set_user_file(Some(user.clone()));

    h.step();
    let part = p.join("part.fg");
    h.gui.open(part.to_str().unwrap());
    wait(&mut h, "the Sign in window", |g| g.shell.signin.is_some());
    assert!(h.gui.fg.is_none(), "the part did not open without a sign-in");
    assert_eq!(h.gui.shell.signin.as_ref().unwrap().remote, "acme");
    for _ in 0..30 {
        h.step();
    }
    type_into(&mut h, "signin:server", &format!("http://{}", server.addr));
    type_into(&mut h, "signin:name", "ana");
    type_into(&mut h, "signin:password", "not the password");
    assert!(h.click("signin:ok"));
    wait(&mut h, "the refusal said", |g| {
        g.shell
            .signin
            .as_ref()
            .is_some_and(|f| !f.busy && f.error.as_deref().is_some_and(|e| e.contains("wrong")))
    });
    assert!(!user.exists(), "nothing kept for a failed sign-in");
    // the right password
    h.gui.shell.signin.as_mut().unwrap().password.clear();
    type_into(&mut h, "signin:password", PW);
    for _ in 0..10 {
        h.step();
    }
    if let Ok(dir) = std::env::var("FORGE_SHOTS") {
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(Path::new(&dir).join("app-signin.png"), h.png().unwrap()).unwrap();
    }
    assert!(h.click("signin:ok"));
    wait(&mut h, "the part open and synced", |g| {
        g.shell.signin.is_none()
            && g.fg
                .as_ref()
                .is_some_and(|s| s.sync.as_ref().is_some_and(|l| l.ready()))
    });
    // kept for the user, the user's alone
    let kept = std::fs::read_to_string(&user).unwrap();
    assert!(kept.contains("[remote.acme]"), "{kept}");
    assert!(
        kept.contains(&format!("url = \"ws://{}/sync\"", server.addr)),
        "{kept}"
    );
    assert!(kept.contains("token = \"fgs_"), "a session token: {kept}");
    assert!(
        kept.contains(&format!("projects = \"{}\"", p.display())),
        "{kept}"
    );
    assert!(!kept.contains(PW), "never the password");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            std::fs::metadata(&user).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }

    server.stop();
    let _ = std::fs::remove_dir_all(&srv);
    let _ = std::fs::remove_dir_all(&p);
    let _ = std::fs::remove_dir_all(user.parent().unwrap());
}
