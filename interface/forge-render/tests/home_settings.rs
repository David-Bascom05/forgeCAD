//! Home › Settings (research/hosted/HOME.md §6, §9) and the side column beside Home (§2, the UX
//! lead's H2 follow-ups), headless: every key of the old Settings window is on the page; each
//! group carries its scope note; search jumps to the right scope; a bad value stays in its field
//! with its reason and nothing is kept; saving says what changed and where; Manage › Settings is
//! this page; a project's settings, local and served; Server for an owner, hidden from others,
//! with Rotate. At 1400×860 and 480×800; `FORGE_SHOTS=DIR` saves `home-settings-*.png` and
//! `home-side-*.png` at 2x. Tests wait on state, never on time.

use forge_render::gui::{Gui, Headless};
use forge_render::shell::agent::SideTab;
use forge_render::shell::home::Section;
use forge_render::shell::home::settings::Scope;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

const PLATE: &str = "shared t = 6
sketch plan(on: xy) {
  outline = rect(corner: (0, 0), size: (60, 40))
}
plate = extrude(plan, t)
";
const OWNER_PW: &str = "correct horse battery staple";

/// remotes.toml is the process's: one test at a time holds it.
static REMOTES: Mutex<()> = Mutex::new(());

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

/// No server known: remotes.toml empty, for this process.
fn no_servers(tag: &str) {
    let user = std::env::temp_dir().join(format!(
        "fg-set-remotes-{tag}-{}/remotes.toml",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(user.parent().unwrap());
    forge_remote::set_user_file(Some(user));
}

fn scratch(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("fg-set-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d.canonicalize().unwrap()
}

fn shot(h: &mut Headless, name: &str) {
    let Ok(dir) = std::env::var("FORGE_SHOTS") else {
        return;
    };
    for _ in 0..20 {
        h.step();
    }
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(Path::new(&dir).join(format!("{name}.png")), h.png().unwrap()).unwrap();
}

fn wait(h: &mut Headless, what: &str, f: impl Fn(&Gui) -> bool) {
    assert!(
        h.until(f),
        "timed out: {what} (status: {}; said {:?}, error {:?})",
        h.gui.shell.status,
        h.gui.shell.home.settings.said,
        h.gui.shell.home.settings.error,
    );
}

fn click(h: &mut Headless, name: &str) {
    assert!(h.click(name), "{name} is not drawn");
    h.step();
    h.step();
}

fn type_in(h: &mut Headless, name: &str, text: &str) {
    click(h, name);
    h.key_with(egui::Key::A, egui::Modifiers::CTRL | egui::Modifiers::COMMAND);
    h.step();
    h.text(text);
    h.step();
    h.step();
}

fn built(g: &Gui) -> bool {
    g.view.is_some() && g.fg.as_ref().is_some_and(|s| s.done == s.seq && s.seq > 0) && !g.loading()
}

/// Every `settings:` key drawn on the App tab `tab`, scrolled through from its top.
fn keys_of_tab(h: &mut Headless, tab: &str, seen: &mut std::collections::BTreeSet<String>) {
    click(h, &format!("settings:tab:{tab}"));
    let body = h.gui.shell.place("settings:reset-all").unwrap();
    // over the page's body, above its foot
    let at = (body.left() + 200.0, body.top() - 200.0);
    for _ in 0..40 {
        for (k, _) in &h.gui.shell.places {
            if k.starts_with("settings:") {
                seen.insert(k.clone());
            }
        }
        h.move_to(at.0, at.1);
        h.step();
        h.wheel(-300.0);
        for _ in 0..6 {
            h.step();
        }
    }
    for (k, _) in &h.gui.shell.places {
        if k.starts_with("settings:") {
            seen.insert(k.clone());
        }
    }
}

#[test]
fn every_key_of_the_old_settings_window_is_on_the_page_with_its_scope() {
    let _one = REMOTES.lock().unwrap_or_else(|e| e.into_inner());
    no_servers("keys");
    let Some(mut h) = app((1400.0, 860.0)) else { return };
    click(&mut h, "home:nav:settings");
    assert_eq!(h.gui.shell.home.section, Section::Settings);
    assert!(h.gui.shell.prefs.open, "the page is what Settings was");
    assert!(h.placed("settings:scope:app").is_some());
    // no document: Project is off, saying why; no server: no Server
    assert!(h.placed("settings:scope:project").is_some());
    assert!(h.placed("settings:scope:server").is_none());
    shot(&mut h, "home-settings-app");
    let mut seen = std::collections::BTreeSet::new();
    // the background's image and its fit show with an image background
    keys_of_tab(&mut h, "Appearance", &mut seen);
    click(&mut h, "settings:tab:Appearance");
    for _ in 0..10 {
        if h.placed("settings:background:image").is_some() {
            break;
        }
        h.wheel(-200.0);
        h.step();
    }
    click(&mut h, "settings:background:image");
    keys_of_tab(&mut h, "Appearance", &mut seen);
    h.gui.shell.settings.backdrop = forge_render::render::Backdrop::Gradient;
    for tab in ["Display", "Units", "Keyboard", "Mouse", "Agent", "Files"] {
        keys_of_tab(&mut h, tab, &mut seen);
    }
    // the visual style's list, open
    click(&mut h, "settings:tab:Display");
    click(&mut h, "settings:visual_style");
    for (k, _) in &h.gui.shell.places {
        seen.insert(k.clone());
    }
    click(&mut h, "settings:visual_style");
    // the old window's keys (shell/settings.rs before H2), each found: exact names, and for the
    // families made from a list, at least one of them
    let exact = [
        "settings:tab:Appearance",
        "settings:tab:Display",
        "settings:tab:Units",
        "settings:tab:Keyboard",
        "settings:tab:Mouse",
        "settings:tab:Agent",
        "settings:reset-all",
        "settings:theme:Light",
        "settings:theme:Dark",
        "settings:parts:true",
        "settings:parts:false",
        "settings:scheme:forest",
        "settings:background:solid",
        "settings:background:gradient",
        "settings:background:image",
        "settings:image",
        "settings:image:browse",
        "settings:lighting:warm_light",
        "settings:environment:night_sky",
        "settings:ground:ground_plane",
        "settings:ground:object_shadows",
        "settings:visual_style",
        "settings:tip_delay",
        "settings:tip_long",
        "settings:length:mm",
        "settings:length:in",
        "settings:angle:rad",
        "settings:decimals:2",
        "settings:keys:search",
        "settings:keys:reset",
        "settings:key:measure",
        "settings:invert-zoom",
    ];
    let families = [
        "settings:fit:",
        "settings:style:",
        "settings:projection:",
        "settings:show:0:",
        "settings:show:1:",
        "settings:key-reset:",
        "settings:key-clear:",
        "settings:preset:",
        "settings:mouse:",
        "settings:mouse-off:",
        "settings:mouse-add:",
    ];
    let missing: Vec<&str> = exact
        .iter()
        .copied()
        .filter(|k| !seen.contains(*k))
        .chain(
            families
                .iter()
                .copied()
                .filter(|f| !seen.iter().any(|k| k.starts_with(f))),
        )
        .collect();
    assert!(missing.is_empty(), "not on the page: {missing:?}");
    // the window's own chrome went with it: Home is left by a document's tab, not a ×
    assert!(
        !seen
            .iter()
            .any(|k| k.starts_with("settings:close") || k == "settings:done")
    );
    // every group's header carries its scope note, and each tab's title
    for g in [
        "Theme",
        "Part colours",
        "Colour scheme",
        "Background",
        "Lighting style",
        "Ground and shadows",
        "View",
        "Shown when a file opens",
        "Tooltips",
        "Units",
        "Precision",
        "Preset",
        "Buttons",
        "Wheel",
        "Capture",
        "CAM and machines",
        "Home",
    ] {
        assert!(
            seen.contains(&format!("settings:scope:{g}")),
            "{g} has no scope note"
        );
    }
    for t in [
        "Appearance",
        "Display",
        "Units",
        "Keyboard",
        "Mouse",
        "Agent",
        "Files",
    ] {
        assert!(
            seen.contains(&format!("settings:scope:tab:{t}")),
            "{t}'s title has no scope note"
        );
    }
}

#[test]
fn search_jumps_a_typo_stays_and_saving_says_where() {
    let _one = REMOTES.lock().unwrap_or_else(|e| e.into_inner());
    no_servers("search");
    let Some(mut h) = app((1400.0, 860.0)) else { return };
    click(&mut h, "home:nav:settings");
    type_in(&mut h, "settings:search", "precision");
    assert!(h.placed("settings:search:hit:0").is_some());
    shot(&mut h, "home-settings-search");
    click(&mut h, "settings:search:hit:0");
    assert_eq!(h.gui.shell.home.settings.scope, Scope::App);
    assert_eq!(h.gui.shell.prefs.tab, 2, "Units");
    assert!(h.gui.shell.home.settings.search.is_empty());
    // a key's command: to Keyboard, its list narrowed to it
    type_in(&mut h, "settings:search", "measure");
    let hits = forge_render::shell::home::settings::search("measure", false, &h.gui.shell.prefs.cmds);
    let k = hits
        .iter()
        .position(|x| x.keys.is_some())
        .expect("a key's command");
    click(&mut h, &format!("settings:search:hit:{k}"));
    assert_eq!(h.gui.shell.prefs.tab, 3, "Keyboard");
    assert!(!h.gui.shell.prefs.search.is_empty());
    // Project's: there, but off with no document open
    type_in(&mut h, "settings:search", "release policy");
    click(&mut h, "settings:search:hit:0");
    assert_eq!(h.gui.shell.home.settings.scope, Scope::Project);
    assert!(
        h.placed("settings:project:off").is_some(),
        "Open a project's document first"
    );
    // saving says what and where
    click(&mut h, "settings:scope:app");
    click(&mut h, "settings:tab:Units");
    click(&mut h, "settings:length:in");
    assert_eq!(h.gui.shell.settings.length, "in");
    let said = h.gui.shell.home.settings.said.clone().unwrap();
    assert!(
        said == "Saved: lengths in inches. It applies on this computer, for you.",
        "{said}"
    );
    // a typo stays in its field with the reason, and nothing is kept
    click(&mut h, "settings:tab:Files");
    let was = h.gui.shell.settings.clone();
    type_in(&mut h, "settings:home:recent", "lots");
    assert!(h.placed("settings:home:recent:why").is_some());
    assert_eq!(
        h.gui.shell.home.settings.recent.text, "lots",
        "the bad value stays"
    );
    assert_eq!(h.gui.shell.settings, was, "nothing kept");
    type_in(&mut h, "settings:capture:folder", "/no/such/folder/here");
    assert!(h.placed("settings:capture:folder:why").is_some());
    assert_eq!(h.gui.shell.capture.folder, "", "not kept");
    shot(&mut h, "home-settings-typo");
    type_in(&mut h, "settings:home:recent", "20");
    assert!(h.placed("settings:home:recent:why").is_none());
    assert_eq!(h.gui.shell.home.recent_cap(), 20);
    assert_eq!(h.gui.shell.settings.extra.get("home", "recent_max"), Some("20"));
    // capture's size, kept in [capture]
    click(&mut h, "settings:capture:photo:square_2048");
    h.step();
    assert_eq!(h.gui.shell.settings.extra.get("capture", "photo"), Some("square"));
    // a custom size, typed; a size that is not one stays with its reason
    click(&mut h, "settings:capture:photo:custom");
    type_in(&mut h, "settings:capture:photo:size", "800 \u{d7} 600");
    h.step();
    assert_eq!(
        h.gui.shell.settings.extra.get("capture", "photo"),
        Some("800x600")
    );
    type_in(&mut h, "settings:capture:photo:size", "huge");
    assert!(h.placed("settings:capture:photo:size:why").is_some());
    h.step();
    assert_eq!(
        h.gui.shell.settings.extra.get("capture", "photo"),
        Some("800x600"),
        "not kept"
    );
}

#[test]
fn manage_settings_is_this_page_and_closing_it_goes_back() {
    let _one = REMOTES.lock().unwrap_or_else(|e| e.into_inner());
    no_servers("manage");
    let Some(mut h) = app((1400.0, 860.0)) else { return };
    let d = scratch("manage");
    let part = d.join("plate.fg");
    std::fs::write(&part, PLATE).unwrap();
    h.gui.open(part.to_str().unwrap());
    wait(&mut h, "the part built", built);
    assert!(!h.gui.shell.home_active());
    h.gui.shell.tab = 4;
    h.step();
    click(&mut h, "tool:Settings");
    assert!(h.gui.shell.home_active());
    assert_eq!(h.gui.shell.home.section, Section::Settings);
    assert!(h.gui.shell.prefs.open);
    assert!(h.placed("settings:theme:Light").is_some());
    // the document's tab: out, and Settings is closed
    click(&mut h, "doc:tab:plate.fg");
    assert!(!h.gui.shell.home_active());
    assert!(!h.gui.shell.prefs.open);
    // closed as it was opened (Manage › Settings again, a script): back to the document
    h.gui.shell.prefs.open = true;
    h.step();
    h.step();
    assert!(h.gui.shell.home_active());
    h.gui.shell.prefs.open = false;
    h.step();
    h.step();
    assert!(!h.gui.shell.home_active(), "back where it was");
    // Esc on the page does nothing
    h.gui.shell.prefs.open = true;
    h.step();
    h.key(egui::Key::Escape);
    h.step();
    assert!(h.gui.shell.home_active() && h.gui.shell.prefs.open);
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn a_local_projects_settings_and_files() {
    let _one = REMOTES.lock().unwrap_or_else(|e| e.into_inner());
    no_servers("local");
    let Some(mut h) = app((1400.0, 860.0)) else { return };
    let d = scratch("project");
    for f in [".forgecad", "materials", "vendors", "wires", "parts"] {
        std::fs::create_dir_all(d.join(f)).unwrap();
    }
    std::fs::write(d.join("materials/project.toml"), "").unwrap();
    std::fs::write(d.join("vendors/acme.toml"), "name = \"acme\"\n").unwrap();
    std::fs::write(d.join("wires/harness.csv"), "a,b\n").unwrap();
    let part = d.join("parts/plate.fg");
    std::fs::write(&part, PLATE).unwrap();
    h.gui.open(part.to_str().unwrap());
    wait(&mut h, "the part built", built);
    click(&mut h, "home:tab");
    click(&mut h, "home:nav:settings");
    click(&mut h, "settings:scope:project");
    wait(&mut h, "the project read", |g| {
        g.shell.home.settings.project.kept.is_some()
    });
    h.step();
    assert!(h.placed("settings:project:served").is_some());
    assert!(h.placed("settings:project:open:vendors/acme.toml").is_some());
    assert!(h.placed("settings:project:open:wires/harness.csv").is_some());
    assert!(
        h.placed("settings:scope:New documents").is_some(),
        "its scope note"
    );
    click(&mut h, "settings:project:length:cm");
    click(&mut h, "settings:project:release:admins_only");
    click(&mut h, "settings:project:save");
    let text = std::fs::read_to_string(d.join(".forgecad/project.toml")).unwrap();
    assert!(
        text.contains("length = \"cm\"") && text.contains("release = \"admins\""),
        "{text}"
    );
    let said = h.gui.shell.home.settings.said.clone().unwrap();
    assert!(
        said.contains("new documents' lengths in centimetres")
            && said.contains(&format!("everyone who opens {}", d.display())),
        "{said}"
    );
    shot(&mut h, "home-settings-project");
    click(&mut h, "settings:project:open:vendors/acme.toml");
    let opened = forge_render::plat::OPENED_URL.lock().unwrap().clone().unwrap();
    assert!(
        opened.ends_with("vendors/acme.toml") && opened.starts_with("file://"),
        "{opened}"
    );
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn an_owner_has_server_settings_and_a_served_projects() {
    use forge_server::accounts::{Accounts, FileDb};
    use forge_server::sharing::{FileShareDb, Sharing};
    let _one = REMOTES.lock().unwrap_or_else(|e| e.into_inner());
    let pid = std::process::id();
    let srv = std::env::temp_dir().join(format!("fg-set-srv-{pid}"));
    let _ = std::fs::remove_dir_all(&srv);
    std::fs::create_dir_all(srv.join("pump")).unwrap();
    std::fs::write(srv.join("pump/frame.fg"), PLATE).unwrap();
    let acc = Accounts::new(Box::new(
        FileDb::open(srv.join(".forgecad/server/accounts.json")).unwrap(),
    ));
    acc.bootstrap("owner", OWNER_PW).unwrap();
    let mut c = forge_server::Config::new(srv.clone(), vec![]);
    c.accounts = Some(Arc::new(acc));
    c.sharing = Some(Arc::new(
        Sharing::open(Box::new(FileShareDb::new(srv.join(".forgecad/server")))).unwrap(),
    ));
    let server = forge_server::start_on(std::net::TcpListener::bind("127.0.0.1:0").unwrap(), c).unwrap();
    let url = format!("ws://{}/sync", server.addr);
    no_servers("owner");
    let clone = scratch("clone");
    std::fs::create_dir_all(clone.join(".forgecad")).unwrap();
    std::fs::create_dir_all(clone.join("pump")).unwrap();
    std::fs::write(clone.join("pump/frame.fg"), PLATE).unwrap();
    std::fs::write(clone.join(".forgecad/remote.toml"), "remote = \"acme\"\n").unwrap();
    let (token, _) = forge_remote::sign_in(&url, None, "owner", OWNER_PW).unwrap();
    forge_remote::remember("acme", &url, &token, None, &clone).unwrap();
    let owner = forge_remote::Remote {
        name: "acme".into(),
        url: url.clone(),
        token: token.clone(),
        ca: None,
    };
    let Some(mut h) = app((1400.0, 860.0)) else {
        server.stop();
        return;
    };
    wait(&mut h, "acme asked", |g| !g.shell.home.admin_pending());
    click(&mut h, "home:nav:settings");
    assert!(
        h.placed("settings:scope:server").is_some(),
        "Server, for an owner"
    );
    click(&mut h, "settings:scope:server");
    wait(&mut h, "the server's settings", |g| {
        g.shell
            .home
            .settings
            .server
            .info
            .as_ref()
            .is_some_and(|i| i.is_ok())
    });
    h.step();
    for k in [
        "version",
        "documents",
        "free",
        "backup",
        "drill",
        "tls",
        "origins",
        "certificate",
        "web",
        "key",
    ] {
        assert!(h.placed(&format!("settings:server:{k}")).is_some(), "{k}");
    }
    assert!(
        h.placed("settings:scope:Release signing key").is_some(),
        "This server"
    );
    let fp = |r: &forge_remote::Remote| {
        let (_, j) = forge_remote::http_send(r, "GET", "/api/server", None).unwrap();
        let j = forge_agent::json::Json::parse(&j).unwrap();
        j.get("release_key")
            .and_then(|k| k.get("fingerprint"))
            .and_then(|f| f.str())
            .unwrap()
            .to_string()
    };
    let before = fp(&owner);
    shot(&mut h, "home-settings-server");
    click(&mut h, "settings:server:rotate");
    assert!(h.placed("settings:server:rotate:yes").is_some(), "asked first");
    // Esc closes the question, nothing done
    h.key(egui::Key::Escape);
    h.step();
    assert!(!h.gui.shell.home.settings.server.confirm);
    click(&mut h, "settings:server:rotate");
    click(&mut h, "settings:server:rotate:yes");
    wait(&mut h, "rotated", |g| {
        g.shell
            .home
            .settings
            .said
            .as_deref()
            .is_some_and(|s| s.contains("rotated"))
    });
    let after = fp(&owner);
    assert_ne!(before, after);
    assert!(h.gui.shell.home.settings.said.clone().unwrap().contains(&after));

    // the served project: its settings are the server's
    h.gui.open(clone.join("pump/frame.fg").to_str().unwrap());
    wait(&mut h, "the part built", built);
    click(&mut h, "home:tab");
    click(&mut h, "home:nav:settings");
    click(&mut h, "settings:scope:project");
    wait(&mut h, "the server's project settings", |g| {
        g.shell
            .home
            .settings
            .project
            .kept
            .as_ref()
            .is_some_and(|k| k.is_ok())
    });
    let p = h.gui.shell.home.settings.project.project.clone().unwrap();
    assert_eq!(
        p.served.as_ref().map(|s| (s.0.as_str(), s.2.as_str())),
        Some(("acme", "pump"))
    );
    click(&mut h, "settings:project:length:in");
    click(&mut h, "settings:project:save");
    wait(&mut h, "saved on the server", |g| {
        g.shell
            .home
            .settings
            .said
            .as_deref()
            .is_some_and(|s| s.contains("everyone in acme/pump"))
    });
    let text = std::fs::read_to_string(srv.join("pump/.forgecad/project.toml")).unwrap();
    assert!(text.contains("length = \"in\""), "{text}");
    assert!(
        !clone.join("pump/.forgecad/project.toml").exists(),
        "the server's file, not this computer's"
    );
    shot(&mut h, "home-settings-served-project");
    drop(h);
    server.stop();
    let _ = std::fs::remove_dir_all(&srv);
    let _ = std::fs::remove_dir_all(&clone);
}

#[test]
fn settings_narrow() {
    let _one = REMOTES.lock().unwrap_or_else(|e| e.into_inner());
    no_servers("narrow");
    let Some(mut h) = app((480.0, 800.0)) else { return };
    click(&mut h, "home:nav:settings");
    assert!(h.gui.shell.home.narrow);
    assert!(h.placed("settings:tab:Units").is_some(), "the tabs as chips");
    shot(&mut h, "home-settings-narrow");
    click(&mut h, "settings:tab:Files");
    // down the page to Home's group, as a reader scrolls
    let at = h.placed("settings:capture:folder").unwrap().center();
    for _ in 0..20 {
        if h.placed("settings:home:recent")
            .is_some_and(|r| r.bottom() < 600.0)
        {
            break;
        }
        h.move_to(at.x, at.y);
        h.step();
        h.wheel(-120.0);
        for _ in 0..4 {
            h.step();
        }
    }
    type_in(&mut h, "settings:home:recent", "0");
    assert!(h.gui.shell.home.settings.recent.why.is_some());
    assert!(h.placed("settings:home:recent:why").is_some());
    shot(&mut h, "home-settings-typo-narrow");
}

#[test]
fn the_side_column_folds_beside_home_and_opens_on_the_agent() {
    let _one = REMOTES.lock().unwrap_or_else(|e| e.into_inner());
    no_servers("side");
    let Some(mut h) = app((1400.0, 860.0)) else { return };
    // nothing open: Home, the column folded to its tabs, on the Agent
    assert!(h.gui.shell.home_active());
    assert!(!h.gui.shell.home.side_open);
    assert_eq!(h.gui.shell.agent.tab, SideTab::Agent);
    for t in ["Model", "Agent", "Versions"] {
        assert!(h.placed(&format!("side:tab:{t}")).is_some(), "{t} on the rail");
    }
    let rail = h.placed("side:rail").unwrap();
    assert!(rail.width() < 40.0);
    assert!(h.placed("home:nav:documents").unwrap().left() < rail.right() + 220.0);
    shot(&mut h, "home-side-rail");
    click(&mut h, "side:tab:Agent");
    assert!(h.gui.shell.home.side_open);
    assert_eq!(h.gui.shell.agent.tab, SideTab::Agent);
    assert!(h.placed("agent:new").is_some(), "the Agent tab, open");
    assert!(h.placed("side:rail").is_none());
    shot(&mut h, "home-side-agent");
    click(&mut h, "side:fold");
    assert!(!h.gui.shell.home.side_open);
    click(&mut h, "side:tab:Model");
    assert!(h.gui.shell.home.side_open);
    assert_eq!(h.gui.shell.agent.tab, SideTab::Model);
    // a document opened and Home brought back: folded again
    let d = scratch("side");
    let part = d.join("plate.fg");
    std::fs::write(&part, PLATE).unwrap();
    h.gui.open(part.to_str().unwrap());
    wait(&mut h, "the part built", built);
    assert!(h.placed("side:rail").is_none(), "a document's column is whole");
    click(&mut h, "home:tab");
    assert!(!h.gui.shell.home.side_open);
    assert!(h.placed("side:rail").is_some());
    let _ = std::fs::remove_dir_all(&d);
}
