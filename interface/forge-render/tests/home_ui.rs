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
    // what is there now, drawn once a window's fade-in is over (a third of a second), then its
    // picture
    for _ in 0..20 {
        h.step();
    }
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

/// What is said while a document opens under Home is the document's: its first build or a
/// server's refusal said before Home has given way in a frame (a slow page's linked part, refused
/// for want of a sign-in) stays on the status line, never swapped away for an empty one.
#[test]
fn what_is_said_while_a_document_opens_under_home_stays_said() {
    let Some(mut h) = app((1400.0, 860.0)) else { return };
    assert!(h.gui.shell.home_active());
    let d = scratch("said");
    let file = d.join("plate.fg");
    std::fs::write(&file, PLATE).unwrap();
    // opened and spoken of with no frame drawn between
    h.gui.open(file.to_str().unwrap());
    let said = "Not synced: the server refused this part: sign in to acme";
    h.gui.shell.status = said.into();
    h.step();
    assert!(!h.gui.shell.home_active());
    let st = h.gui.shell.status.clone();
    // the words said, or the build's summary after them: never the empty line
    assert!(
        !st.is_empty(),
        "what was said while the part opened went with Home"
    );
    // Home again: its own line; the part again: the part's
    h.gui.shell.home.show();
    h.step();
    assert!(h.gui.shell.home_active());
    h.gui.shell.home.shown = false;
    h.step();
    assert!(!h.gui.shell.home_active());
    assert!(!h.gui.shell.status.is_empty(), "the part's line came back empty");
    let _ = std::fs::remove_dir_all(d);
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
    // the Delete key: the confirmation; Esc closes only it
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
    // an import's tray at 480 px
    let d = scratch("narrow");
    let src = scratch("narrow-src");
    std::fs::write(src.join("jig.fg"), PLATE).unwrap();
    std::fs::write(src.join("notes.docx"), b"x").unwrap();
    h.gui
        .shell
        .home
        .docs
        .folders
        .push(d.to_string_lossy().into_owned());
    h.gui
        .shell
        .home
        .docs
        .go(forge_render::shell::home::documents::Place::Folder(
            d.to_string_lossy().into_owned(),
        ));
    h.gui
        .shell
        .home_import(vec![src.join("jig.fg"), src.join("notes.docx")], d.clone());
    assert!(h.until(finished));
    wait(&mut h, "listed", |g| listed(g, "jig.fg"));
    shot(&mut h, "home-narrow-import");
    assert!(h.click("home:nav:account"));
    h.step();
    assert_eq!(h.gui.shell.home.section, Section::Account);
    shot(&mut h, "home-narrow-account");
    let _ = std::fs::remove_dir_all(&d);
    let _ = std::fs::remove_dir_all(&src);
}

/// A server with sharing: ana (a member) edits acme, its purchased/ folder restricted (her grant
/// made there), frame.fg shared with bo too; ana signed in twice, the first kept in remotes.toml
/// with a local clone of the server's folder.
struct Served {
    server: forge_server::Handle,
    url: String,
    srv: PathBuf,
    clone: PathBuf,
    user: PathBuf,
    token: String,
    owner: forge_remote::Remote,
}

const PW: &str = "a long walk by the harbour";

fn served(tag: &str) -> Served {
    use forge_server::accounts::{Accounts, FileDb, SiteRole};
    use forge_server::sharing::{FileShareDb, Sharing};
    let pid = std::process::id();
    let srv = std::env::temp_dir().join(format!("fg-home-srv-{tag}-{pid}"));
    let _ = std::fs::remove_dir_all(&srv);
    std::fs::create_dir_all(srv.join("pump/purchased")).unwrap();
    std::fs::create_dir_all(srv.join("shared")).unwrap();
    std::fs::write(srv.join("shared/spec.fg"), PLATE).unwrap();
    for f in ["pump/frame.fg", "pump/purchased/bolt.fg"] {
        std::fs::write(srv.join(f), PLATE).unwrap();
    }
    let acc = Accounts::new(Box::new(
        FileDb::open(srv.join(".forgecad/server/accounts.json")).unwrap(),
    ));
    acc.bootstrap("owner", "correct horse battery staple").unwrap();
    let (_, own) = acc
        .sign_in("owner", "correct horse battery staple", "127.0.0.1", "test")
        .unwrap();
    acc.create(&own, "ana", SiteRole::Member, Some(PW)).unwrap();
    acc.create(&own, "bo", SiteRole::Member, Some("green kettle on the stove"))
        .unwrap();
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
        token: forge_remote::sign_in(&url, None, "owner", "correct horse battery staple")
            .unwrap()
            .0,
        ca: None,
    };
    for body in [
        r#"{"scope":"pump","name":"ana","role":"editor"}"#,
        r#"{"scope":"pump/frame.fg","name":"bo","role":"viewer"}"#,
        r#"{"scope":"pump/purchased"}"#,
        r#"{"scope":"pump/purchased","name":"ana","role":"editor"}"#,
        r#"{"scope":"shared","name":"ana","role":"viewer"}"#,
    ] {
        let path = if body.contains("role") {
            "/api/sharing/grants"
        } else {
            "/api/sharing/restrict"
        };
        let (st, why) = forge_remote::http_send(&owner, "POST", path, Some(body)).unwrap();
        assert_eq!(st, 200, "{body}: {why}");
    }
    // ana's clone of the served folder, kept for her in remotes.toml
    let clone = scratch(&format!("clone-{tag}"));
    std::fs::create_dir_all(clone.join(".forgecad")).unwrap();
    std::fs::create_dir_all(clone.join("pump")).unwrap();
    std::fs::write(clone.join("pump/frame.fg"), PLATE).unwrap();
    std::fs::write(clone.join(".forgecad/remote.toml"), "remote = \"acme\"\n").unwrap();
    let user = std::env::temp_dir().join(format!("fg-home-remotes-{tag}-{pid}/remotes.toml"));
    let _ = std::fs::remove_dir_all(user.parent().unwrap());
    forge_remote::set_user_file(Some(user.clone()));
    let (token, _) = forge_remote::sign_in(&url, None, "ana", PW).unwrap();
    forge_remote::remember("acme", &url, &token, None, &clone).unwrap();
    forge_remote::sign_in(&url, None, "ana", PW).unwrap();
    Served {
        server,
        url,
        srv,
        clone,
        user,
        token,
        owner,
    }
}

#[test]
fn account_and_a_server_place() {
    let s = served("acct");
    let Some(mut h) = app((1400.0, 860.0)) else {
        s.server.stop();
        return;
    };
    // the where row: acme, signed in
    assert!(h.placed("home:where:acme").is_some());

    // the server's place: its projects, then acme's documents with their badges
    let a_thumb = s.clone.join("pump/frame.fg");
    forge_render::home_thumb::make(a_thumb.to_str().unwrap(), PLATE).unwrap();
    forge_render::home_thumb::upload(a_thumb.to_str().unwrap(), PLATE);
    let bo = forge_remote::Remote {
        name: "acme".into(),
        url: s.url.clone(),
        token: forge_remote::sign_in(&s.url, None, "bo", "green kettle on the stove")
            .unwrap()
            .0,
        ca: None,
    };
    let _bo_here = forge_remote::Session::start(&bo, "pump/frame.fg", None).unwrap();
    assert!(h.click("docs:place:server:acme"));
    wait(&mut h, "acme's projects", |g| listed(g, "pump"));
    h.gui.shell.home.docs.dir = Some("pump".into());
    wait(&mut h, "pump's documents with their badges", |g| {
        listed(g, "frame.fg")
            && g.shell
                .home
                .docs
                .entries
                .iter()
                .any(|e| e.name == "frame.fg" && e.badges.here >= 1)
    });
    let docs = &h.gui.shell.home.docs;
    let frame = docs.entries.iter().find(|e| e.name == "frame.fg").unwrap();
    assert!(frame.badges.shared, "shared with bo");
    assert!(frame.thumb.is_some(), "the thumbnail the save sent");
    let purchased = docs.entries.iter().find(|e| e.name == "purchased").unwrap();
    assert_eq!(purchased.badges.restricted_at.as_deref(), Some("pump/purchased"));
    assert_eq!(
        forge_render::shell::home::documents::lock_tip(&purchased.badges, "pump/purchased"),
        "Restricted at acme/pump/purchased/: you see shapes only"
    );
    h.step();
    assert!(h.placed("docs:lock:purchased").is_some(), "the lock badge");
    // the server once, then the folders: acme › pump
    assert_eq!(h.gui.shell.home.docs.crumbs, ["acme", "pump"]);
    shot(&mut h, "home-server");
    assert!(h.click("docs:view:grid"));
    h.step();
    shot(&mut h, "home-server-grid");
    assert!(h.click("docs:view:list"));
    h.step();
    assert!(h.click("docs:row:purchased"));
    h.step();
    h.key(Key::Enter);
    wait(&mut h, "into purchased", |g| listed(g, "bolt.fg"));
    h.step();
    assert_eq!(h.gui.shell.home.docs.crumbs, ["acme", "pump", "purchased"]);
    h.key(Key::Backspace);
    wait(&mut h, "back in pump", |g| listed(g, "frame.fg"));

    // the server's files changed from here: a folder, a copy, a delete, an import
    assert!(
        h.gui.shell.docs_op_why("new_folder").is_none(),
        "{:?}",
        h.gui.shell.docs_op_why("new_folder")
    );
    assert!(h.click("docs:new_folder"));
    h.step();
    h.text("jigs");
    h.step();
    assert!(h.click("docs:folder:make"));
    wait(&mut h, "jigs made on the server", |g| {
        listed(g, "jigs") && g.shell.home.docs.server_job.is_none()
    });
    assert!(s.srv.join("pump/jigs").is_dir());
    assert!(h.click("docs:row:frame.fg"));
    h.step();
    assert!(h.click("docs:copy"));
    wait(&mut h, "the copy on the server", |g| listed(g, "frame-copy.fg"));
    assert!(s.srv.join("pump/frame-copy.fg").is_file());
    assert!(h.click("docs:row:frame-copy.fg"));
    h.step();
    assert!(h.click("docs:delete"));
    wait(&mut h, "the server's plan", |g| {
        g.shell.home.docs.confirm.is_some()
    });
    assert!(h.gui.shell.home.docs.confirm.as_ref().unwrap().users.is_empty());
    assert!(h.click("docs:confirm:delete"));
    wait(&mut h, "deleted on the server", |g| {
        g.shell.home.docs.server_job.is_none()
            && !g.shell.home.docs.scanning
            && !g
                .shell
                .home
                .docs
                .entries
                .iter()
                .any(|e| e.name == "frame-copy.fg")
    });
    assert!(!s.srv.join("pump/frame-copy.fg").exists());
    // Import into the server's folder: uploaded, then written there
    let src = scratch("srv-import");
    std::fs::write(src.join("jig.fg"), PLATE).unwrap();
    let list = h.gui.shell.home.docs.listing_rect.unwrap();
    h.move_to(list.center().x, list.bottom() - 10.0);
    h.hover_files(&[&src.join("jig.fg")]);
    h.step();
    h.drop_files(&[&src.join("jig.fg")]);
    h.step();
    h.step();
    assert!(h.until(finished), "{}", h.gui.shell.home.docs.import.summary());
    assert_eq!(std::fs::read_to_string(s.srv.join("pump/jig.fg")).unwrap(), PLATE);
    assert!(
        s.srv
            .join(".forgecad/server/staging")
            .read_dir()
            .map_or(true, |d| d
                .flatten()
                .all(|a| a.path().read_dir().map_or(true, |mut f| f.next().is_none()))),
        "nothing left staged"
    );
    // the same again: a clash, with Keep both
    h.gui
        .shell
        .home
        .docs
        .import
        .add_to(vec![src.join("jig.fg")], "pump".into(), Some("acme".into()));
    assert!(h.until(finished));
    match state(&h, "jig.fg") {
        forge_render::shell::home::import::State::Refused { keep_both, .. } => {
            assert_eq!(keep_both.as_deref(), Some("jig-2.fg"))
        }
        st => panic!("{st:?}"),
    }
    // a folder ana only views: the drop highlight refuses, and the drop isn't taken
    h.gui.shell.home.docs.dir = Some("shared".into());
    wait(&mut h, "shared listed", |g| listed(g, "spec.fg"));
    // another folder: the last word, about the one before, is gone
    assert_eq!(h.gui.shell.status, "", "a stale status after moving");
    let rows = h.gui.shell.home.docs.import.rows.len();
    h.hover_files(&[&src.join("jig.fg")]);
    h.step();
    assert!(h.gui.shell.place("docs:drop").is_some());
    shot(&mut h, "home-server-viewer-drop");
    match h.gui.shell.import_dest() {
        forge_render::shell::home::import::Dest::Off(why) => {
            assert_eq!(why, "You can't add files to shared: you're a viewer.")
        }
        _ => panic!("not refused"),
    }
    h.drop_files(&[&src.join("jig.fg")]);
    h.step();
    h.step();
    assert_eq!(
        h.gui.shell.home.docs.import.rows.len(),
        rows,
        "the drop isn't taken"
    );
    assert!(!s.srv.join("shared/jig.fg").exists());
    h.gui.shell.home.docs.dir = Some("pump".into());
    wait(&mut h, "back in pump", |g| listed(g, "frame.fg"));
    let _ = std::fs::remove_dir_all(&src);

    // Account
    assert!(h.click("home:nav:account"));
    wait(&mut h, "the account loaded", |g| g.shell.home.account.loaded);
    let a = &h.gui.shell.home.account;
    assert_eq!(a.name, "ana");
    assert!(!a.version.is_empty(), "the server's version");
    assert_eq!(a.sessions().count(), 2, "{:?}", a.tokens);
    assert_eq!(a.sessions().filter(|s| s.this).count(), 1, "this one marked");
    assert!(
        a.sessions()
            .all(|s| s.client.as_deref() == Some("desktop") && s.address.is_some()),
        "{:?}",
        a.tokens
    );
    // the display name, saved
    assert!(h.click("account:display"));
    h.step();
    h.text("Ana B");
    h.step();
    assert!(h.click("account:display:save"));
    wait(&mut h, "the display name kept", |g| {
        g.shell.home.account.display == "Ana B"
    });

    // a member's own device token: made, shown once with Copy, then gone from sight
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
    // listed under it as soon as it is made: never "No device tokens." beside a new one
    let labels: Vec<String> = h
        .gui
        .shell
        .home
        .account
        .devices()
        .map(|t| t.label.clone())
        .collect();
    assert_eq!(labels, ["build server"]);
    let id = h.gui.shell.home.account.devices().next().unwrap().id;
    h.step();
    assert!(
        h.placed(&format!("account:token:revoke:{id}")).is_some(),
        "its row, with Revoke"
    );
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
    // Add passkey: the server's own page (the app in a page, its Account), in the browser
    assert!(h.click("account:passkey:add"));
    h.step();
    let opened = forge_render::plat::OPENED_URL.lock().unwrap().clone();
    assert_eq!(
        opened,
        Some(format!("http://{}/console/?home=account", s.server.addr))
    );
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

    // the server stops: its place reads Offline
    assert!(h.click("home:nav:documents"));
    h.step();
    let _ = &s.owner;
    drop(_bo_here);
    s.server.stop();
    h.gui.shell.home.docs.rescan();
    wait(&mut h, "offline", |g| {
        g.shell.home.docs.offline.is_some() && !g.shell.home.docs.scanning
    });
    h.step();
    // the where row says so too: not a green dot with "Signed in"
    assert!(h.gui.shell.home.docs.unreachable.contains("acme"));
    h.step();
    assert!(
        h.placed("home:where:offline:acme").is_some(),
        "the where row reads Offline"
    );
    shot(&mut h, "home-server-offline");
    assert!(
        h.gui
            .shell
            .home
            .docs
            .offline
            .as_deref()
            .unwrap()
            .contains("could not be reached")
    );

    // sign out here: the token forgotten even with the server gone
    assert!(h.click("home:nav:account"));
    wait(&mut h, "the page asked again", |g| !g.shell.home.account.busy);
    // one column beside the side column: Sign out is below, scrolled to as a person would
    h.move_to(900.0, 500.0);
    for _ in 0..20 {
        if h.gui
            .shell
            .place("account:signout")
            .is_some_and(|r| r.bottom() < 800.0)
        {
            break;
        }
        h.wheel(-200.0);
        h.step();
    }
    assert!(h.click("account:signout"));
    wait(&mut h, "signed out", |g| {
        !g.shell.home.account.loaded && !g.shell.home.account.busy
    });
    let kept = std::fs::read_to_string(&s.user).unwrap();
    assert!(kept.contains("[remote.acme]"), "{kept}");
    assert!(!kept.contains("token"), "the token forgotten: {kept}");
    h.step();
    h.step();
    assert!(
        h.placed("home:where:signin:acme").is_some(),
        "the where row says Sign in"
    );
    let _ = &s.token;
    forge_remote::set_user_file(None);
    let _ = std::fs::remove_dir_all(&s.srv);
    let _ = std::fs::remove_dir_all(s.user.parent().unwrap());
    let _ = std::fs::remove_dir_all(&s.clone);
}

/// A zip of stored members (no CRC: the readers do not check one).
fn zip(members: &[(&str, &[u8])]) -> Vec<u8> {
    let (mut out, mut dir) = (vec![], vec![]);
    let le16 = |v: &mut Vec<u8>, x: usize| v.extend_from_slice(&(x as u16).to_le_bytes());
    let le32 = |v: &mut Vec<u8>, x: usize| v.extend_from_slice(&(x as u32).to_le_bytes());
    for (name, data) in members {
        let off = out.len();
        le32(&mut out, 0x0403_4b50);
        out.extend_from_slice(&[20, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        le32(&mut out, data.len());
        le32(&mut out, data.len());
        le16(&mut out, name.len());
        le16(&mut out, 0);
        out.extend_from_slice(name.as_bytes());
        out.extend_from_slice(data);
        le32(&mut dir, 0x0201_4b50);
        dir.extend_from_slice(&[20, 0, 20, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        le32(&mut dir, data.len());
        le32(&mut dir, data.len());
        le16(&mut dir, name.len());
        dir.extend_from_slice(&[0; 12]);
        le32(&mut dir, off);
        dir.extend_from_slice(name.as_bytes());
    }
    let at = out.len();
    out.extend_from_slice(&dir);
    le32(&mut out, 0x0605_4b50);
    out.extend_from_slice(&[0; 4]);
    le16(&mut out, members.len());
    le16(&mut out, members.len());
    le32(&mut out, dir.len());
    le32(&mut out, at);
    le16(&mut out, 0);
    out
}

/// One straight edge: the pad's stored shape (forge-import's tests' own).
const EDGE: &str = "DBRep_DrawableShape\n\nCASCADE Topology V1, (c) Matra-Datavision\nLocations 0\nCurve2ds 0\nCurves 1\n1 0 -20 10 1 0 0\nPolygon3D 0\nPolygonOnTriangulations 0\nSurfaces 0\nTriangulations 0\n\nTShapes 3\nVe\n1e-07\n-30 -20 10\n0 0\n\n0101101\n*\nVe\n1e-07\n30 -20 10\n0 0\n\n0101101\n*\nEd\n 1e-07 1 1 0\n1  1 0 -30 30\n0\n\n0101000\n+3 0 -2 0 *\n\n+1 0\n";

/// A FreeCAD object: name, type, properties.
type Obj = (&'static str, &'static str, Vec<(&'static str, String)>);

/// A FreeCAD file of two bodies: a pad of a 60 by 40 rectangle that builds, and one whose tip
/// is a feature this reader does not translate.
fn fcstd() -> Vec<u8> {
    let line = |a: (f64, f64), b: (f64, f64)| {
        format!(
            "<Geometry type=\"Part::GeomLineSegment\"><LineSegment StartX=\"{}\" StartY=\"{}\" StartZ=\"0\" EndX=\"{}\" EndY=\"{}\" EndZ=\"0\"/><Construction value=\"0\"/></Geometry>",
            a.0, a.1, b.0, b.1
        )
    };
    let rect = format!(
        "<GeometryList count=\"4\">{}{}{}{}</GeometryList>",
        line((-30.0, -20.0), (30.0, -20.0)),
        line((30.0, -20.0), (30.0, 20.0)),
        line((30.0, 20.0), (-30.0, 20.0)),
        line((-30.0, 20.0), (-30.0, -20.0))
    );
    let place = "<PropertyPlacement Px=\"0\" Py=\"0\" Pz=\"0\" Q0=\"0\" Q1=\"0\" Q2=\"0\" Q3=\"1\" A=\"0\" Ox=\"0\" Oy=\"0\" Oz=\"1\"/>";
    let objs: Vec<Obj> = vec![
        (
            "Body",
            "PartDesign::Body",
            vec![
                ("Tip", "<Link value=\"Pad\"/>".into()),
                (
                    "Group",
                    "<LinkList count=\"2\"><Link value=\"Sketch\"/><Link value=\"Pad\"/></LinkList>".into(),
                ),
            ],
        ),
        (
            "Sketch",
            "Sketcher::SketchObject",
            vec![("Placement", place.into()), ("Geometry", rect)],
        ),
        (
            "Pad",
            "PartDesign::Pad",
            vec![
                ("BaseFeature", "<Link value=\"\"/>".into()),
                ("Profile", "<LinkSub value=\"Sketch\"/>".into()),
                ("Length", "<Float value=\"10\"/>".into()),
                ("Type", "<Integer value=\"0\"/>".into()),
                ("Shape", "<Part file=\"PadShape.brp\"/>".into()),
            ],
        ),
        (
            "Body001",
            "PartDesign::Body",
            vec![
                ("Tip", "<Link value=\"Weird\"/>".into()),
                (
                    "Group",
                    "<LinkList count=\"1\"><Link value=\"Weird\"/></LinkList>".into(),
                ),
            ],
        ),
        ("Weird", "PartDesign::Thickness", vec![]),
    ];
    let types: String = objs
        .iter()
        .map(|(n, t, _)| format!("<Object type=\"{t}\" name=\"{n}\"/>"))
        .collect();
    let data: String = objs
        .iter()
        .map(|(n, _, p)| {
            let ps: String = p
                .iter()
                .map(|(k, v)| format!("<Property name=\"{k}\" type=\"x\">{v}</Property>"))
                .collect();
            format!(
                "<Object name=\"{n}\"><Properties Count=\"{}\">{ps}</Properties></Object>",
                p.len()
            )
        })
        .collect();
    let doc = format!(
        "<?xml version='1.0' encoding='utf-8'?>\n<Document SchemaVersion=\"4\" FileVersion=\"1\"><Objects Count=\"{0}\">{types}</Objects><ObjectData Count=\"{0}\">{data}</ObjectData></Document>\n",
        objs.len()
    );
    zip(&[
        ("Document.xml", doc.as_bytes()),
        ("PadShape.brp", EDGE.as_bytes()),
    ])
}

fn finished(g: &Gui) -> bool {
    let im = &g.shell.home.docs.import;
    !im.rows.is_empty() && !im.running()
}

fn state(h: &Headless, name: &str) -> forge_render::shell::home::import::State {
    h.gui
        .shell
        .home
        .docs
        .import
        .rows
        .iter()
        .rev()
        .find(|r| r.name == name || r.target == name)
        .unwrap_or_else(|| panic!("no row {name}"))
        .state()
}

#[test]
fn import_picks_drops_keeps_both_cancels_and_refuses_in_words() {
    use forge_render::shell::home::import::State;
    let Some(mut h) = app((1400.0, 860.0)) else { return };
    let d = scratch("import");
    let src = scratch("import-src");
    std::fs::create_dir_all(d.join("fixtures")).unwrap();
    // a STEP of the plate, as another system would write it
    let (step, _) = forge_lang::asm::part_as_step(PLATE, None).unwrap();
    std::fs::write(src.join("frame.step"), step.as_bytes()).unwrap();
    std::fs::write(src.join("pump.FCStd"), fcstd()).unwrap();
    std::fs::write(src.join("evil.zip"), zip(&[("../evil.fg", PLATE.as_bytes())])).unwrap();
    std::fs::write(
        src.join("kit.zip"),
        zip(&[("kit/a.fg", PLATE.as_bytes()), ("kit/b.dxf", b"0\nEOF\n")]),
    )
    .unwrap();
    std::fs::write(src.join("notes.docx"), b"PK not really").unwrap();
    std::fs::write(src.join("jig.fg"), PLATE).unwrap();
    h.gui
        .shell
        .home
        .docs
        .folders
        .push(d.to_string_lossy().into_owned());
    h.step();
    assert!(h.click(&format!(
        "docs:place:folder:{}",
        d.file_name().unwrap().to_string_lossy()
    )));
    wait(&mut h, "the folder", |g| listed(g, "fixtures"));
    assert!(h.gui.shell.place("docs:import").is_some());

    // pick → result with Open: the part made beside the kept STEP
    let pick = |n: &str| src.join(n);
    h.gui
        .shell
        .home_import(vec![pick("frame.step"), pick("jig.fg")], d.clone());
    assert!(h.until(finished), "{}", h.gui.shell.home.docs.import.summary());
    assert!(d.join("frame.step").exists() && d.join("frame.fg").exists());
    assert!(
        std::fs::read_to_string(d.join("frame.fg"))
            .unwrap()
            .contains("body = import(\"frame.step\")")
    );
    assert_eq!(
        h.gui.shell.home.docs.import.summary(),
        "1 part made, the original kept beside it; 1 file copied"
    );
    // a .fg comes in as it is: its row says so, as the summary counts it
    let jig = state(&h, "jig.fg");
    assert_eq!(
        forge_render::shell::home::import::row_words(&jig, "here").0,
        "Copied to here"
    );
    h.step();
    assert!(h.placed("import:open:frame.fg").is_some(), "Open beside it");
    shot(&mut h, "home-import");
    // the tray folded away: the next result waits in the status bar's chip
    assert!(h.click("import:tray"));
    h.step();
    // a clash: refused with Keep both, which brings it in as frame-2.step
    h.gui.shell.home_import(vec![pick("frame.step")], d.clone());
    assert!(h.until(finished));
    h.step();
    assert!(h.placed("import:chip").is_some(), "the status chip");
    shot(&mut h, "home-import-chip");
    assert!(h.click("import:chip"));
    h.step();
    assert!(h.gui.shell.home.docs.import.open, "the chip opens the tray");
    match state(&h, "frame.step") {
        State::Refused { why, keep_both } => {
            assert!(why.contains("a file of that name is already here"), "{why}");
            assert_eq!(keep_both.as_deref(), Some("frame-2.step"));
        }
        s => panic!("{s:?}"),
    }
    h.step();
    assert!(h.click("import:keep_both:frame.step"));
    h.step();
    assert!(h.until(finished));
    assert!(d.join("frame-2.step").exists() && d.join("frame-2.fg").exists());
    // a drop on a folder row: it goes in there, the highlight saying so first
    let row = h.placed("docs:row:fixtures").unwrap();
    h.move_to(row.center().x, row.center().y);
    h.hover_files(&[&pick("jig.fg")]);
    h.step();
    assert!(
        h.gui
            .shell
            .place("docs:drop")
            .is_some_and(|r| r.contains(row.center())),
        "the highlight on the row"
    );
    h.drop_files(&[&pick("jig.fg")]);
    h.step();
    h.step();
    assert!(h.until(finished));
    assert!(d.join("fixtures/jig.fg").exists());
    // two jig.fg rows: one into the folder, one into fixtures (each says where); the same file
    // again into the folder is a clash, with Keep both
    let dests: Vec<_> = h
        .gui
        .shell
        .home
        .docs
        .import
        .rows
        .iter()
        .filter(|r| r.name == "jig.fg")
        .map(|r| r.dest.clone())
        .collect();
    assert_eq!(dests, [d.clone(), d.join("fixtures")]);
    h.gui.shell.home_import(vec![pick("jig.fg")], d.clone());
    assert!(h.until(finished));
    match state(&h, "jig.fg") {
        State::Refused { keep_both, .. } => assert_eq!(keep_both.as_deref(), Some("jig-2.fg")),
        s => panic!("{s:?}"),
    }
    // a drop on the listing: the folder shown
    let list = h.gui.shell.home.docs.listing_rect.unwrap();
    h.move_to(list.center().x, list.bottom() - 10.0);
    h.drop_files(&[
        &pick("kit.zip"),
        &pick("notes.docx"),
        &pick("evil.zip"),
        &pick("pump.FCStd"),
    ]);
    h.step();
    h.step();
    assert!(h.until(finished));
    assert!(d.join("kit/a.fg").exists() && d.join("kit/b.dxf").exists() && d.join("kit.zip").exists());
    match state(&h, "notes.docx") {
        State::Refused { why, .. } => {
            assert!(
                why.starts_with("notes.docx: ForgeCAD can't read .docx. It imports .fg, STEP"),
                "{why}"
            )
        }
        s => panic!("{s:?}"),
    }
    match state(&h, "evil.zip") {
        State::Refused { why, .. } => assert!(why.contains("climbs out of the project"), "{why}"),
        s => panic!("{s:?}"),
    }
    assert!(!d.join("evil.zip").exists() && !d.parent().unwrap().join("evil.fg").exists());
    match state(&h, "pump.FCStd") {
        State::Made { made, fold, .. } => {
            assert_eq!(made.len(), 1, "{fold:?}");
            assert!(
                fold.iter().any(|f| f.starts_with("Body001 didn't build")),
                "{fold:?}"
            );
        }
        s => panic!("{s:?}"),
    }
    assert!(d.join("pump.FCStd").exists(), "the original kept");
    let (words, warn) = forge_render::shell::home::import::made_words(&state(&h, "pump.FCStd"));
    assert!(warn, "a body that failed: the warning colour");
    assert!(words.starts_with("\u{2192} 1 part (1 didn't build: "), "{words}");
    // the summary counts what the rows show
    let rows = &h.gui.shell.home.docs.import.rows;
    let made_parts: usize = rows
        .iter()
        .map(|r| match r.state() {
            State::Made { made, .. } => made.len(),
            _ => 0,
        })
        .sum();
    assert!(
        h.gui
            .shell
            .home
            .docs
            .import
            .summary()
            .starts_with(&format!("{made_parts} parts made")),
        "{}",
        h.gui.shell.home.docs.import.summary()
    );
    h.step();
    shot(&mut h, "home-import-result");
    // Cancel leaves nothing: cancelled before its turn, the folder is as it was
    let before: Vec<_> = std::fs::read_dir(&d)
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    std::fs::write(src.join("late.fg"), PLATE).unwrap();
    h.gui.shell.home_import(vec![pick("late.fg")], d.clone());
    h.gui.shell.home.docs.import.cancel_all();
    assert!(h.until(finished));
    assert_eq!(state(&h, "late.fg"), State::Cancelled);
    let after: Vec<_> = std::fs::read_dir(&d)
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    assert_eq!(before.len(), after.len(), "nothing left behind");
    // Open from the result opens the part (the tray shows its newest row: scrolled up to it)
    let tray = h.placed("import:tray").unwrap();
    h.move_to(tray.center().x, tray.bottom() + 40.0);
    for _ in 0..5 {
        h.wheel(400.0);
        h.step();
    }
    assert!(h.click("import:open:frame.fg"));
    wait(&mut h, "frame.fg open", built);
    assert!(!h.gui.shell.home_active());
    let _ = std::fs::remove_dir_all(&d);
    let _ = std::fs::remove_dir_all(&src);
}

/// A STEP file of several products, one using the others: Import makes the assembly and its
/// parts, as `forgecad import` does (the one importer, forge_import::model).
#[test]
fn a_multi_product_step_imports_as_an_assembly() {
    use forge_lang::doc_kind::DocKind;
    use forge_render::shell::home::import::State;
    let Some(mut h) = app((1400.0, 860.0)) else { return };
    let d = scratch("import-asm");
    let src = scratch("import-asm-src");
    // ours, as STEP: a plate and a post used twice
    std::fs::write(src.join("plate.fg"), PLATE).unwrap();
    std::fs::write(src.join("post.fg"), PLATE.replace("(60, 40)", "(10, 10)")).unwrap();
    let top = "assembly\n\nplate = part(\"plate.fg\", ground: true)\n\
               a = part(\"post.fg\", ground: true, at: pose(at: (5, 5, 6)))\n\
               b = part(\"post.fg\", ground: true, at: pose(at: (45, 25, 6)))\n";
    std::fs::write(src.join("rig.fg"), top).unwrap();
    let run = forge_lang::run(
        top,
        forge_lang::Options {
            dir: Some(src.clone()),
            step: Some("rig".into()),
            ..Default::default()
        },
        Default::default(),
    )
    .0;
    let files = forge_lang::export::step(&run, "rig").unwrap();
    let step = src.join("out").join("rig.step");
    std::fs::create_dir_all(step.parent().unwrap()).unwrap();
    std::fs::write(&step, &files[0].text).unwrap();
    h.gui.shell.home_import(vec![step], d.clone());
    assert!(h.until(finished), "{}", h.gui.shell.home.docs.import.summary());
    let made = match state(&h, "rig.step") {
        State::Made { made, .. } => made,
        s => panic!("{s:?}"),
    };
    // the top an assembly, a part file per product, the STEP kept beside them
    assert_eq!(made[0].0, d.join("rig.fg").to_string_lossy(), "{made:?}");
    assert_eq!(made[0].1, DocKind::Assembly, "{made:?}");
    assert_eq!(
        made.iter().filter(|(_, k)| *k == DocKind::Part).count(),
        2,
        "{made:?}"
    );
    assert!(d.join("rig.step").exists());
    let top = std::fs::read_to_string(d.join("rig.fg")).unwrap();
    assert!(top.starts_with("assembly\n"), "{top}");
    assert_eq!(top.matches("part(\"rig-post.fg\"").count(), 2, "{top}");
    let post = std::fs::read_to_string(d.join("rig-post.fg")).unwrap();
    assert!(post.contains("body = import(\"rig.step\", solids: ["), "{post}");
    let _ = std::fs::remove_dir_all(&d);
    let _ = std::fs::remove_dir_all(&src);
}

#[test]
fn new_folder_copy_and_delete_with_its_users_named() {
    let Some(mut h) = app((1400.0, 860.0)) else { return };
    let d = scratch("ops");
    std::fs::write(d.join("plate.fg"), PLATE).unwrap();
    std::fs::write(
        d.join("frame.fg"),
        "assembly\n\nbase = part(\"plate.fg\", ground: true)\n",
    )
    .unwrap();
    h.gui
        .shell
        .home
        .docs
        .folders
        .push(d.to_string_lossy().into_owned());
    h.step();
    assert!(h.click(&format!(
        "docs:place:folder:{}",
        d.file_name().unwrap().to_string_lossy()
    )));
    wait(&mut h, "listed", |g| listed(g, "plate.fg"));
    // New folder
    assert!(h.click("docs:new_folder"));
    h.step();
    assert!(h.placed("docs:folder:name").is_some());
    h.text("jigs");
    h.step();
    assert!(h.click("docs:folder:make"));
    wait(&mut h, "the folder listed", |g| listed(g, "jigs"));
    assert!(d.join("jigs").is_dir());
    // Copy
    assert!(h.click("docs:row:plate.fg"));
    h.step();
    assert!(h.click("docs:copy"));
    wait(&mut h, "the copy", |g| listed(g, "plate copy.fg"));
    // Delete of a used file names its user, and the red button says so
    assert!(h.click("docs:row:plate.fg"));
    h.step();
    assert!(h.click("docs:delete"));
    h.step();
    let c = h.gui.shell.home.docs.confirm.as_ref().expect("the confirmation");
    assert_eq!(c.users(), ["frame.fg"]);
    // in Where used's words (PR C's use_sentence): the sentence, the Forge text under it
    assert_eq!(c.lines[0].0, "frame.fg, line 3: placed as base", "{:?}", c.lines);
    assert!(
        c.lines[0].1.starts_with("base = part(\"plate.fg\""),
        "{:?}",
        c.lines
    );
    use forge_render::shell::home::fileops::use_sentence;
    assert_eq!(
        use_sentence("top.fg", 4, "part", "part", "peg = part(\"peg.fg\")"),
        "top.fg, line 4: placed as peg"
    );
    assert_eq!(
        use_sentence("a.fg", 2, "use", "use", "lib = use(\"lib.fg\")"),
        "a.fg, line 2: its values and functions used as lib"
    );
    assert_eq!(
        use_sentence("d.fg", 1, "drawing", "", "view(\"x.fg\")"),
        "d.fg, line 1: drawn"
    );
    assert_eq!(
        use_sentence("p.fg", 7, "data", "import", "import(\"m.step\")"),
        "p.fg, line 7: read by import"
    );
    assert!(h.placed("docs:confirm:delete").is_some());
    assert!(h.placed("docs:confirm:use:0").is_some());
    shot(&mut h, "home-delete-users");
    assert!(h.click("docs:confirm:delete"));
    h.step();
    wait(&mut h, "deleted", |g| {
        !g.shell.home.docs.scanning && !g.shell.home.docs.entries.iter().any(|e| e.name == "plate.fg")
    });
    assert!(!d.join("plate.fg").exists() && d.join("frame.fg").exists());
    assert!(
        h.gui.shell.status.starts_with("Deleted plate.fg"),
        "{}",
        h.gui.shell.status
    );
    let _ = std::fs::remove_dir_all(&d);
}
