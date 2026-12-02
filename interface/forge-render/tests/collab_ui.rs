//! A served part's collaboration UI in the app, headless (research/hosted/DESIGN.md §17.10,
//! phase 2): the strip over the view says who else is in the part and what each has open (Q8),
//! the feature browser shows their bubbles on the feature, the strip says Offline with the edits
//! waiting when the connection drops (Q7), an edit refused on reconnect is listed under Not
//! shared with why and can be dismissed, and Release asks the server for a signed release (Q10).
//!
//! The app (`ana`) reaches the server through a cuttable relay, the way a laptop loses its
//! network; `bo` is a second app session connected directly. `FORGE_SHOTS=DIR` saves each state's
//! picture (at 2x) under DIR.

use forge_lang::error::{Literal, Op, ParamKey};
use forge_render::gui::{Gui, Headless};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const DOC: &str = "\
shared w = 40
shared h = 12
sketch plan(on: xy) {
  o = rect(center: (0, 0), size: (w, 30))
}
base = extrude(plan, h)
sketch ring(on: base.end) {
  c = circle((0, 0), 6)
}
param boss.d = 8
boss = extrude(ring, d)
";

const ANA: &str = "0123456789abcdef-ana";
const BO: &str = "0123456789abcdef-bo";

/// A TCP relay that can be cut (every connection dropped, new ones refused) and healed.
struct Relay {
    addr: std::net::SocketAddr,
    cut: Arc<AtomicBool>,
    live: Arc<Mutex<Vec<TcpStream>>>,
}

impl Relay {
    fn start(to: std::net::SocketAddr) -> Relay {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap();
        let cut = Arc::new(AtomicBool::new(false));
        let live: Arc<Mutex<Vec<TcpStream>>> = Arc::default();
        let (c, lv) = (cut.clone(), live.clone());
        std::thread::spawn(move || {
            for s in l.incoming() {
                let Ok(down) = s else { continue };
                if c.load(Ordering::SeqCst) {
                    continue; // dropped: the client sees the connection close
                }
                let Ok(up) = TcpStream::connect(to) else { continue };
                let mut g = lv.lock().unwrap();
                g.push(down.try_clone().unwrap());
                g.push(up.try_clone().unwrap());
                drop(g);
                let pipe = |mut a: TcpStream, mut b: TcpStream| {
                    std::thread::spawn(move || {
                        let mut buf = [0u8; 16384];
                        while let Ok(n) = a.read(&mut buf) {
                            if n == 0 || b.write_all(&buf[..n]).is_err() {
                                break;
                            }
                        }
                        let _ = b.shutdown(std::net::Shutdown::Both);
                    });
                };
                pipe(down.try_clone().unwrap(), up.try_clone().unwrap());
                pipe(up, down);
            }
        });
        Relay { addr, cut, live }
    }
    fn cut(&self) {
        self.cut.store(true, Ordering::SeqCst);
        for s in self.live.lock().unwrap().drain(..) {
            let _ = s.shutdown(std::net::Shutdown::Both);
        }
    }
    fn heal(&self) {
        self.cut.store(false, Ordering::SeqCst);
    }
}

fn project(name: &str, remote: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("forge-collab-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(d.join("parts")).unwrap();
    std::fs::create_dir_all(d.join(".forgecad")).unwrap();
    std::fs::write(d.join("parts/part.fg"), DOC).unwrap();
    std::fs::write(
        d.join(".forgecad/remote.toml"),
        format!("remote = \"{remote}\"\n"),
    )
    .unwrap();
    d.canonicalize().unwrap()
}

fn shot(h: &Headless, name: &str) {
    let Ok(dir) = std::env::var("FORGE_SHOTS") else {
        return;
    };
    let png = h.png().unwrap();
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(Path::new(&dir).join(format!("{name}.png")), png).unwrap();
}

fn collab(g: &Gui) -> Option<&forge_render::shell::collab::Collab> {
    g.shell.fg.as_ref().and_then(|p| p.collab.as_ref())
}

/// Steps the app (and polls `bo`) until `done` holds.
fn until(h: &mut Headless, bo: &mut forge_render::fg::Session, what: &str, done: impl Fn(&Gui) -> bool) {
    let t0 = Instant::now();
    loop {
        h.step();
        bo.poll();
        if done(&h.gui) {
            return;
        }
        assert!(
            t0.elapsed() < Duration::from_secs(60),
            "timed out waiting for {what}: status {:?}, collab {:?}",
            h.gui.shell.status,
            collab(&h.gui)
        );
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn people_offline_refusals_and_release_in_the_app() {
    let scale = if std::env::var("FORGE_SHOTS").is_ok() {
        2.0
    } else {
        1.0
    };
    let Ok(mut h) = Headless::new((1280.0, 800.0), scale) else {
        eprintln!("no GPU adapter: skipped");
        return;
    };
    let srv = project("srv", "x");
    std::fs::remove_dir_all(srv.join(".forgecad")).unwrap();
    let mut c = forge_server::Config::new(
        srv.clone(),
        vec![("ana".into(), ANA.into()), ("bo".into(), BO.into())],
    );
    c.port = 0;
    let server = forge_server::start_on(TcpListener::bind("127.0.0.1:0").unwrap(), c).unwrap();
    let relay = Relay::start(server.addr);
    let (pa, pb) = (project("ana", "a"), project("bo", "b"));
    let user = std::env::temp_dir().join(format!("forge-collab-remotes-{}.toml", std::process::id()));
    std::fs::write(
        &user,
        format!(
            "[remote.a]\nurl = \"ws://{}/sync\"\ntoken = \"{ANA}\"\nprojects = \"{}\"\n\n\
             [remote.b]\nurl = \"ws://{}/sync\"\ntoken = \"{BO}\"\nprojects = \"{}\"\n",
            relay.addr,
            pa.display(),
            server.addr,
            pb.display()
        ),
    )
    .unwrap();
    forge_remote::set_user_file(Some(user.clone()));

    let waker: Arc<dyn Fn() + Send + Sync> = Arc::new(|| {});
    let mut bo =
        forge_render::fg::Session::open(pb.join("parts/part.fg").to_str().unwrap(), None, waker).unwrap();
    h.step();
    h.gui.open(pa.join("parts/part.fg").to_str().unwrap());
    until(&mut h, &mut bo, "the part to build and sync", |g| {
        g.fg.as_ref()
            .is_some_and(|s| s.done == s.seq && s.sync.as_ref().is_some_and(|l| l.ready()))
            && collab(g).is_some_and(|c| c.state().0 == "Synced")
    });
    assert!(
        h.placed("collab:state").is_some(),
        "the strip shows on a served part"
    );
    assert!(h.placed("collab:release").is_some());

    // presence: bo opens `boss`; ana's strip and the feature's row show bo's bubble
    let t0 = Instant::now();
    while !bo.sync.as_ref().is_some_and(|l| l.ready()) {
        bo.poll();
        assert!(t0.elapsed() < Duration::from_secs(30));
        std::thread::sleep(Duration::from_millis(5));
    }
    bo.set_presence(Some("boss".into()));
    until(&mut h, &mut bo, "bo's bubble", |g| {
        collab(g).is_some_and(|c| c.people == vec![("bo".to_string(), "boss".to_string())])
    });
    assert!(h.placed("collab:person:bo").is_some(), "bo in the strip");
    assert!(
        h.placed("fg:presence:boss:bo").is_some(),
        "bo's bubble on the boss row"
    );
    // ana's own selection is said to bo (and ana is never a bubble on ana's own screen)
    h.gui.shell.fg.as_mut().unwrap().selected = Some("base".into());
    let t0 = Instant::now();
    loop {
        h.step();
        bo.poll();
        if bo.people == vec![("ana".to_string(), "base".to_string())] {
            break;
        }
        assert!(
            t0.elapsed() < Duration::from_secs(30),
            "bo never saw ana: {:?}",
            bo.people
        );
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(!collab(&h.gui).unwrap().people.iter().any(|(n, _)| n == "ana"));
    shot(&h, "app-presence");

    // offline: the relay is cut; ana's edits are taken and wait
    relay.cut();
    until(&mut h, &mut bo, "offline", |g| {
        collab(g).is_some_and(|c| c.offline)
    });
    assert!(
        collab(&h.gui).unwrap().people.is_empty(),
        "no stale bubbles offline"
    );
    h.gui
        .shell
        .fg
        .as_mut()
        .unwrap()
        .out
        .push(forge_render::shell::fg::FgAct::Apply(Op::SetParam {
            param: ParamKey::parse("boss.d").unwrap(),
            value: Literal {
                value: 10.0,
                dim: forge_lang::values::Dim::Length,
            },
        }));
    until(&mut h, &mut bo, "the edit waiting", |g| {
        collab(g).is_some_and(|c| c.state().0 == "Offline: 1 edit waiting to send")
    });
    shot(&h, "app-offline");

    // meanwhile bo deletes boss; ana's edit of boss.d can't go in when ana is back
    bo.apply(Op::DeleteFeature { id: "boss".into() }).unwrap();
    let t0 = Instant::now();
    while bo.waiting() > 0 {
        bo.poll();
        assert!(t0.elapsed() < Duration::from_secs(30));
        std::thread::sleep(Duration::from_millis(5));
    }
    relay.heal();
    until(&mut h, &mut bo, "the refusal listed", |g| {
        collab(g).is_some_and(|c| c.refused.len() == 1 && !c.offline && c.waiting == 0)
    });
    let row = collab(&h.gui).unwrap().refused[0].clone();
    assert!(row.what.contains("boss.d"), "{row:?}");
    assert!(!row.why.is_empty());
    assert!(h.click("collab:refused"), "the Not shared button");
    until(&mut h, &mut bo, "the list window", |g| {
        collab(g).is_some_and(|c| c.list_open)
    });
    h.step();
    for _ in 0..30 {
        h.step(); // the window's fade-in done
    }
    shot(&h, "app-refused");
    assert!(h.click(&format!("collab:refused:dismiss:{}", row.id)));
    until(&mut h, &mut bo, "the row dismissed", |g| {
        collab(g).is_some_and(|c| c.refused.is_empty())
    });
    assert!(h.click("collab:refused:close"));

    // release: the dialog, a reason, the server's answer
    assert!(h.click("collab:release"));
    until(&mut h, &mut bo, "the release dialog", |g| {
        collab(g).is_some_and(|c| c.release_open)
    });
    h.step();
    assert!(h.click("collab:release:reason"));
    h.text("first article");
    h.step();
    for _ in 0..30 {
        h.step(); // the window's fade-in done
    }
    shot(&h, "app-release");
    assert!(h.click("collab:release:ok"));
    until(&mut h, &mut bo, "the release", |g| {
        collab(g).is_some_and(|c| {
            c.released
                .as_ref()
                .is_some_and(|(rev, _, by)| rev == "A" && by == "ana")
        })
    });
    assert!(bo.released.is_some(), "everyone in the part is told");
    h.step();
    shot(&h, "app-released");

    drop(bo);
    server.stop();
    for d in [&srv, &pa, &pb] {
        let _ = std::fs::remove_dir_all(d);
    }
    let _ = std::fs::remove_file(&user);
}
