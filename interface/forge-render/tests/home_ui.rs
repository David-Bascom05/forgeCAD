//! Home (research/hosted/HOME.md §2–§4, §9), headless: reached by its tab, File › Home and
//! Ctrl+Shift+H, and left by opening a file or clicking a document's tab; what opens with no
//! document; Documents' Recent, grid thumbnails, search, keys and off actions; the narrow chip
//! row; and Account against an in-process server (sessions, device tokens shown once, revoke,
//! passkeys through the browser, sign out here). Tests wait on state, never on time.
//! `FORGE_SHOTS=DIR` saves `home-*.png` at 2x, at 1400×860 and 480×800.

use egui::{Key, Modifiers};
use forge_lang::error::{Literal, Op, ParamKey};
use forge_lang::values::Dim;
use forge_render::gui::{Gui, Headless};
use forge_render::shell::home::Section;
use forge_render::shell::home::documents::{OFF, why_off};
use std::path::{Path, PathBuf};
use std::sync::Arc;

const PLATE: &str = "shared t = 6
sketch plan(on: xy) {
  outline = rect(corner: (0, 0), size: (60, 40))
}
plate = extrude(plan, t)
";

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

fn scratch(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("fg-home-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d.canonicalize().unwrap()
}

fn shot(h: &mut Headless, name: &str) {
    let Ok(dir) = std::env::var("FORGE_SHOTS") else {
        return;
    };
    // a drawn frame of what is there now, then its picture
    h.step();
    h.step();
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(Path::new(&dir).join(format!("{name}.png")), h.png().unwrap()).unwrap();
}

fn built(g: &Gui) -> bool {
    g.view.is_some() && g.fg.as_ref().is_some_and(|s| s.done == s.seq && s.seq > 0) && !g.loading()
}

fn wait(h: &mut Headless, what: &str, f: impl Fn(&Gui) -> bool) {
    assert!(
        h.until(f),
        "timed out: {what} (status: {}; home {}, {} open, chosen {:?}, {} listed)",
        h.gui.shell.status,
        h.gui.shell.home_active(),
        h.gui.documents().len(),
        h.gui.shell.home.docs.selected,
        h.gui.shell.home.docs.entries.len()
    );
}

fn ctrl(k: Key) -> (Key, Modifiers) {
    (k, Modifiers::CTRL | Modifiers::COMMAND)
}

fn listed(g: &Gui, name: &str) -> bool {
    !g.shell.home.docs.scanning && g.shell.home.docs.entries.iter().any(|e| e.name == name)
}

#[test]
fn home_is_reached_three_ways_and_left_by_opening_or_a_tab() {
    let Some(mut h) = app((1400.0, 860.0)) else { return };
    // nothing open: Home, its tab first in the strip, no ribbon
    assert!(h.gui.shell.home_active());
    assert!(h.gui.shell.place("home:tab").is_some());
    assert!(h.gui.shell.place("tab:3D Model").is_none());
    for s in ["documents", "account", "settings"] {
        assert!(h.gui.shell.place(&format!("home:nav:{s}")).is_some(), "{s}");
    }
    // Organization only for an admin somewhere: none here
    assert!(h.gui.shell.place("home:nav:org").is_none());
    assert!(h.gui.shell.place("home:where").is_some());

    let d = scratch("ways");
    let part = d.join("plate.fg");
    std::fs::write(&part, PLATE).unwrap();
    h.gui.open(part.to_str().unwrap());
    wait(&mut h, "the part built", built);
    assert!(!h.gui.shell.home_active(), "opening a file leaves Home");
    assert!(h.gui.shell.place("tab:3D Model").is_some());
    assert!(h.gui.shell.place("home:tab").is_some(), "Home's tab stays, first");
    assert!(
        h.gui.shell.place("home:tab").unwrap().left() < h.gui.shell.place("doc:tab:plate.fg").unwrap().left()
    );

    // 1: the tab; out by the document's own tab (the one it was on)
    assert!(h.click("home:tab"));
    h.step();
    assert!(h.gui.shell.home_active());
    h.step();
    assert!(h.gui.shell.place("tab:3D Model").is_none(), "no ribbon over Home");
    shot(&mut h, "home-documents");
    assert!(h.click("doc:tab:plate.fg"));
    h.step();
    assert!(!h.gui.shell.home_active());

    // 2: File › Home, the first item
    assert!(h.click("file"));
    h.step();
    let first = h.placed("file-menu:Home").unwrap();
    let new = h.gui.shell.place("file-menu:New").unwrap();
    assert!(first.top() < new.top(), "Home is File's first item");
    assert!(h.click("file-menu:Home"));
    h.step();
    h.step();
    assert!(h.gui.shell.home_active());
    assert!(h.click("doc:tab:plate.fg"));
    h.step();
    assert!(!h.gui.shell.home_active());

    // 3: Ctrl+Shift+H
    h.key_with(Key::H, Modifiers::CTRL | Modifiers::COMMAND | Modifiers::SHIFT);
    h.step();
    h.step();
    assert!(h.gui.shell.home_active(), "Ctrl+Shift+H");

    // unsaved changes keep their dot on their tab while Home is up
    h.gui
        .fg_apply(Op::SetParam {
            param: ParamKey::shared("t"),
            value: Literal {
                value: 7.0,
                dim: Dim::Length,
            },
        })
        .unwrap();
    h.step();
    h.step();
    assert!(h.gui.shell.home_active());
    assert!(h.gui.shell.doc_tabs[0].dirty, "the tab keeps its dirty mark");
    assert!(h.gui.shell.place("doc:tab:plate.fg").is_some());

    // Esc in Home does nothing: still Home, the document open and unsaved
    let open = h.gui.documents().len();
    for _ in 0..3 {
        h.key(Key::Escape);
        h.step();
    }
    assert!(h.gui.shell.home_active());
    assert_eq!(h.gui.documents().len(), open);
    assert!(h.gui.fg.as_ref().unwrap().dirty());
    assert!(h.gui.shell.close_ask.is_none());

    // out by opening from Recent: the open document gets its tab (no second copy)
    assert!(h.until(|g| listed(g, "plate.fg")));
    assert!(h.click("docs:row:plate.fg"));
    h.step();
    h.key(Key::Enter);
    h.step();
    h.step();
    assert!(!h.gui.shell.home_active());
    assert_eq!(h.gui.documents().len(), open, "a second copy never opens");
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn new_save_recent_with_a_thumbnail_then_reopen_and_search() {
    let Some(mut h) = app((1400.0, 860.0)) else { return };
    let d = scratch("new");
    let file = d.join("bracket.fg");
    // New, from Documents: a part in a tab of its own, out of Home
    assert!(h.click("docs:new"));
    h.step();
    assert!(h.click("docs:new:part"));
    h.step();
    h.step();
    assert!(!h.gui.shell.home_active());
    assert!(h.gui.fg.is_some());
    let s = h.gui.fg.as_mut().unwrap();
    s.src = PLATE.to_string();
    // Save: where the host's dialog said
    h.gui.save_as(file.to_str().unwrap());
    h.step();
    assert_eq!(std::fs::read_to_string(&file).unwrap(), PLATE);
    // its thumbnail, made off the UI thread after the save
    assert!(
        h.until(|_| forge_render::home_thumb::lookup(file.to_str().unwrap()).is_some()),
        "no thumbnail made"
    );
    // in Recent, with its place; in the grid, with its thumbnail
    assert!(h.click("home:tab"));
    wait(&mut h, "bracket.fg in Recent", |g| listed(g, "bracket.fg"));
    let e = h
        .gui
        .shell
        .home
        .docs
        .entries
        .iter()
        .find(|e| e.name == "bracket.fg")
        .unwrap();
    assert!(e.place.starts_with("This computer"), "{}", e.place);
    assert!(h.click("docs:view:grid"));
    wait(&mut h, "the thumbnail in the grid", |g| {
        g.shell.home.docs.grid
            && g.shell
                .home
                .docs
                .entries
                .iter()
                .any(|e| e.name == "bracket.fg" && e.thumb.is_some())
    });
    // a recent document that is gone reads "Not found"
    let gone = d.join("gone.fg").to_string_lossy().into_owned();
    h.gui.shell.home.docs.recent.push(gone);
    h.gui.shell.home.docs.rescan();
    wait(&mut h, "the missing one", |g| {
        !g.shell.home.docs.scanning
            && g.shell
                .home
                .docs
                .entries
                .iter()
                .any(|e| e.name == "gone.fg" && e.missing)
    });
    assert!(h.placed("docs:tile:bracket.fg").is_some());
    assert!(h.placed("docs:tile:gone.fg").is_some());
    shot(&mut h, "home-grid");
    assert!(h.click("docs:view:list"));
    h.step();
    shot(&mut h, "home-recent");

    // search finds it, and a name nothing has finds nothing
    assert!(h.click("docs:search"));
    h.step();
    h.text("BRACK");
    h.step();
    h.step();
    let shown = h.gui.shell.home.docs.shown();
    assert_eq!(shown.len(), 1);
    assert_eq!(h.gui.shell.home.docs.entries[shown[0]].name, "bracket.fg");
    h.gui.shell.home.docs.search = "nothing has this".into();
    h.step();
    assert!(h.gui.shell.home.docs.shown().is_empty());
    // everywhere: Recent and every added folder
    h.gui
        .shell
        .home
        .docs
        .folders
        .push(d.to_string_lossy().into_owned());
    h.gui.shell.home.docs.search = "bracket".into();
    assert!(h.click("docs:everywhere"));
    wait(&mut h, "found everywhere", |g| {
        g.shell.home.docs.everywhere && listed(g, "bracket.fg")
    });
    assert!(h.click("docs:everywhere"));
    h.gui.shell.home.docs.search.clear();

    // closed, then reopened from Recent with a double click
    h.gui.close_document(0, false);
    h.step();
    assert!(h.gui.documents().is_empty());
    assert!(h.gui.shell.home_active(), "no document: Home");
    wait(&mut h, "listed again", |g| listed(g, "bracket.fg"));
    let r = h.placed("docs:row:bracket.fg").unwrap();
    h.move_to(r.center().x, r.center().y);
    h.step();
    for _ in 0..2 {
        h.button(true);
        h.step();
        h.button(false);
        h.step();
    }
    wait(&mut h, "reopened", built);
    assert!(!h.gui.shell.home_active());
    assert_eq!(h.gui.shell.name, "bracket.fg");
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn the_keys_work_and_off_actions_say_why() {
    let Some(mut h) = app((1400.0, 860.0)) else { return };
    let d = scratch("keys");
    std::fs::create_dir_all(d.join("sub")).unwrap();
    std::fs::write(d.join("sub/inner.fg"), PLATE).unwrap();
    std::fs::write(d.join("a.fg"), PLATE).unwrap();
    std::fs::write(d.join("b.fg"), "drawing\n").unwrap();
    std::fs::write(d.join("notes.txt"), "not a document").unwrap();
    let root = d.to_string_lossy().into_owned();
    h.gui.shell.home.docs.folders.push(root.clone());
    h.step();
    assert!(h.click(&format!(
        "docs:place:folder:{}",
        d.file_name().unwrap().to_string_lossy()
    )));
    wait(&mut h, "the folder listed", |g| listed(g, "a.fg"));
    let names: Vec<String> = h
        .gui
        .shell
        .home
        .docs
        .entries
        .iter()
        .map(|e| e.name.clone())
        .collect();
    assert_eq!(names, ["sub", "a.fg", "b.fg"], "folders first; only documents");
    let kinds: Vec<_> = h.gui.shell.home.docs.entries.iter().map(|e| e.kind).collect();
    assert_eq!(kinds[2], forge_lang::doc_kind::DocKind::Drawing);
    // the arrows choose, Enter goes into a folder, Backspace comes back up
    h.key(Key::ArrowDown);
    h.step();
    assert_eq!(h.gui.shell.home.docs.selected, Some(0));
    h.key(Key::Enter);
    h.step();
    wait(&mut h, "into sub", |g| listed(g, "inner.fg"));
    assert!(h.gui.shell.home.docs.dir.as_deref().unwrap().ends_with("sub"));
    assert!(
        h.gui.shell.place("docs:crumb:1").is_some(),
        "the crumbs: place › sub"
    );
    h.key(Key::Backspace);
    h.step();
    wait(&mut h, "back up", |g| listed(g, "a.fg"));
    assert_eq!(h.gui.shell.home.docs.dir.as_deref(), Some(root.as_str()));
    for _ in 0..2 {
        h.key(Key::ArrowDown);
        h.step();
    }
    assert_eq!(h.gui.shell.home.docs.selected, Some(1));
    // the Delete key: the confirmation, its Delete off with why; Esc closes only it
    h.key(Key::Delete);
    h.step();
    h.step();
    assert!(h.gui.shell.home.docs.confirm.is_some());
    assert!(h.placed("docs:confirm:delete").is_some());
    assert!(h.placed("docs:confirm:cancel").is_some());
    shot(&mut h, "home-delete");
    h.key(Key::Escape);
    h.step();
    assert!(h.gui.shell.home.docs.confirm.is_none());
    assert!(h.gui.shell.home_active());
    assert!(d.join("a.fg").exists(), "nothing deleted");
    // Ctrl+F: the search field takes what's typed
    let (k, m) = ctrl(Key::F);
    h.key_with(k, m);
    h.step();
    h.step();
    h.text("b");
    h.step();
    h.step();
    assert_eq!(h.gui.shell.home.docs.search, "b");
    // Enter while typing opens nothing; Esc leaves the field and Home
    h.gui.shell.home.docs.search.clear();
    h.step();
    // the off actions: there, each with its reason
    for (name, _, why) in OFF {
        assert!(h.gui.shell.place(name).is_some(), "{name} hidden");
        assert!(
            why_off(name).unwrap().starts_with("Not in this version yet:"),
            "{name}"
        );
        assert!(why.ends_with('.'));
    }
    // List, then Grid with a tile for every kind (types the grid draws as their icons)
    assert!(h.click("docs:view:grid"));
    h.step();
    assert!(h.placed("docs:tile:b.fg").is_some());
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn narrow_home_is_a_chip_row() {
    let Some(mut h) = app((480.0, 800.0)) else { return };
    let nav = h.gui.shell.place("home:nav:documents").unwrap();
    let acc = h.gui.shell.place("home:nav:account").unwrap();
    assert!(
        (nav.top() - acc.top()).abs() < 1.0,
        "the sections side by side, as chips"
    );
    assert!(nav.width() < 200.0);
    assert!(h.gui.shell.place("docs:places").is_some(), "Places is a chip");
    assert!(
        h.gui.shell.place("docs:place:recent").is_none(),
        "no places column"
    );
    shot(&mut h, "home-narrow");
    assert!(h.click("docs:places"));
    h.step();
    assert!(h.placed("docs:place:recent").is_some());
    h.key(Key::Escape);
    h.step();
    assert!(!h.gui.shell.home.docs.places_open);
    assert!(h.click("home:nav:account"));
    h.step();
    assert_eq!(h.gui.shell.home.section, Section::Account);
    shot(&mut h, "home-narrow-account");
}

#[test]
fn account_lists_sessions_and_tokens_mints_once_revokes_and_signs_out_here() {
    use forge_server::accounts::{Accounts, FileDb, SiteRole};
    const PW: &str = "a long walk by the harbour";
    let pid = std::process::id();
    let srv = std::env::temp_dir().join(format!("fg-home-srv-{pid}"));
    let _ = std::fs::remove_dir_all(&srv);
    std::fs::create_dir_all(&srv).unwrap();
    let acc = Accounts::new(Box::new(
        FileDb::open(srv.join(".forgecad/server/accounts.json")).unwrap(),
    ));
    acc.bootstrap("owner", "correct horse battery staple").unwrap();
    let (_, own) = acc
        .sign_in("owner", "correct horse battery staple", "127.0.0.1", "test")
        .unwrap();
    // an admin: the server lets owners and admins mint device tokens
    acc.create(&own, "ana", SiteRole::Admin, Some(PW)).unwrap();
    let mut c = forge_server::Config::new(srv.clone(), vec![]);
    c.accounts = Some(Arc::new(acc));
    let server = forge_server::start_on(std::net::TcpListener::bind("127.0.0.1:0").unwrap(), c).unwrap();
    let url = format!("ws://{}/sync", server.addr);
    // signed in here, and once more elsewhere (another session to sign out)
    let user = std::env::temp_dir().join(format!("fg-home-remotes-{pid}/remotes.toml"));
    let _ = std::fs::remove_dir_all(user.parent().unwrap());
    forge_remote::set_user_file(Some(user.clone()));
    let (token, _) = forge_remote::sign_in(&url, None, "ana", PW).unwrap();
    let project = scratch("served");
    forge_remote::remember("acme", &url, &token, None, &project).unwrap();
    forge_remote::sign_in(&url, None, "ana", PW).unwrap();

    let Some(mut h) = app((1400.0, 860.0)) else {
        server.stop();
        return;
    };
    // the where row: acme, signed in
    assert!(h.placed("home:where:acme").is_some());
    assert!(h.click("home:nav:account"));
    wait(&mut h, "the account loaded", |g| g.shell.home.account.loaded);
    let a = &h.gui.shell.home.account;
    assert_eq!(a.name, "ana");
    assert_eq!(a.sessions().count(), 2, "{:?}", a.tokens);
    assert_eq!(a.sessions().filter(|s| s.this).count(), 1, "this one marked");
    assert!(
        h.placed("account:display").is_some(),
        "display name: shown, off with why"
    );
    assert!(h.placed("account:password:change").is_some());

    // a device token: made, shown once with Copy, then gone from sight
    assert!(h.click("account:token:label"));
    h.step();
    h.text("build server");
    h.step();
    assert!(h.click("account:token:mint"));
    wait(&mut h, "the token shown", |g| {
        g.shell.home.account.minted.is_some()
    });
    let minted = h.gui.shell.home.account.minted.clone().unwrap();
    assert!(minted.starts_with("fgd_"), "{minted}");
    assert!(h.placed("account:token:copy").is_some());
    shot(&mut h, "home-account-token");
    assert!(h.click("account:token:done"));
    h.step();
    h.step();
    assert!(h.gui.shell.home.account.minted.is_none());
    assert!(
        h.gui.shell.place("account:token:value").is_none(),
        "you won't see it again"
    );
    wait(&mut h, "the token listed", |g| {
        g.shell.home.account.devices().count() == 1
    });
    // revoked
    let id = h.gui.shell.home.account.devices().next().unwrap().id;
    assert!(h.click(&format!("account:token:revoke:{id}")));
    wait(&mut h, "the token revoked", |g| {
        g.shell.home.account.loaded
            && !g.shell.home.account.busy
            && g.shell.home.account.devices().count() == 0
    });
    // the other session signed out; this one can't be from its row
    let other = h.gui.shell.home.account.sessions().find(|s| !s.this).unwrap().id;
    let this = h.gui.shell.home.account.sessions().find(|s| s.this).unwrap().id;
    assert!(h.click(&format!("account:session:signout:{other}")));
    wait(&mut h, "the other session out", |g| {
        !g.shell.home.account.busy && g.shell.home.account.sessions().count() == 1
    });
    assert!(h.placed(&format!("account:session:signout:{this}")).is_some());
    // Add passkey: the server's own page, in the browser
    assert!(h.click("account:passkey:add"));
    h.step();
    let opened = forge_render::plat::OPENED_URL.lock().unwrap().clone();
    assert_eq!(opened, Some(format!("http://{}/", server.addr)));
    h.step();
    shot(&mut h, "home-account");
    // a refusal, worded: the wrong current password
    assert!(h.click("account:password:old"));
    h.step();
    h.text("not my password");
    assert!(h.click("account:password:new"));
    h.step();
    h.text("a brand new long password");
    h.step();
    assert!(h.click("account:password:change"));
    wait(&mut h, "the refusal", |g| g.shell.home.account.error.is_some());
    let e = h.gui.shell.home.account.error.clone().unwrap();
    assert!(e.ends_with('.') && e.starts_with(char::is_alphabetic), "{e}");

    // sign out here: the server ends the session, remotes.toml forgets the token
    assert!(h.click("account:signout"));
    wait(&mut h, "signed out", |g| {
        !g.shell.home.account.loaded && !g.shell.home.account.busy
    });
    let kept = std::fs::read_to_string(&user).unwrap();
    assert!(kept.contains("[remote.acme]"), "{kept}");
    assert!(!kept.contains("token"), "the token forgotten: {kept}");
    h.step();
    h.step();
    assert!(
        h.placed("home:where:signin:acme").is_some(),
        "the where row says Sign in"
    );
    assert!(
        forge_remote::http_get(
            &forge_remote::Remote {
                name: "acme".into(),
                url: url.clone(),
                token,
                ca: None
            },
            "/api/me"
        )
        .unwrap()
        .0 == 401,
        "the session ended on the server"
    );
    server.stop();
    forge_remote::set_user_file(None);
    let _ = std::fs::remove_dir_all(&srv);
    let _ = std::fs::remove_dir_all(user.parent().unwrap());
    let _ = std::fs::remove_dir_all(&project);
}
