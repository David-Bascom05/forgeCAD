//! A served project over `wss://` (research/hosted/DESIGN.md §17.10, Q3: TLS through a proxy in
//! front of the server): a TLS-terminating relay stands in for Caddy before a loopback
//! forge-server; the app's part session connects with the user's remote naming the server's CA,
//! edits, and the edit reaches the server. Without the CA the certificate is refused and nothing
//! is sent.

use forge_lang::error::{Literal, Op, ParamKey};
use forge_render::fg::Session;
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, PrivateKeyDer};
use std::io::{ErrorKind, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

const FIX: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/tls");
const TOKEN: &str = "0123456789abcdef-wss";
const DOC: &str = "shared w = 40\nsketch plan(on: xy) {\n  o = rect(center: (0, 0), size: (w, 30))\n}\nbase = extrude(plan, 10)\n";

/// TLS in front of `to`, as Caddy is: each connection's TLS ended here, its bytes relayed.
fn tls_front(to: std::net::SocketAddr) -> std::net::SocketAddr {
    let certs: Vec<CertificateDer<'static>> =
        CertificateDer::pem_file_iter(Path::new(FIX).join("server.pem"))
            .unwrap()
            .map(Result::unwrap)
            .collect();
    let key = PrivateKeyDer::from_pem_file(Path::new(FIX).join("server.key")).unwrap();
    let config = Arc::new(
        rustls::ServerConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider()))
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_no_client_auth()
            .with_single_cert(certs, key)
            .unwrap(),
    );
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = l.local_addr().unwrap();
    std::thread::spawn(move || {
        for s in l.incoming() {
            let Ok(mut tcp) = s else { continue };
            let config = config.clone();
            std::thread::spawn(move || {
                let mut conn = rustls::ServerConnection::new(config).unwrap();
                tcp.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
                while conn.is_handshaking() {
                    if conn.complete_io(&mut tcp).is_err() {
                        return; // a client that refused the certificate
                    }
                }
                let raw = tcp.try_clone().unwrap();
                raw.set_read_timeout(Some(Duration::from_millis(10))).unwrap();
                let mut tls = rustls::StreamOwned::new(conn, tcp);
                let mut up = TcpStream::connect(to).unwrap();
                up.set_nonblocking(true).unwrap();
                let mut buf = vec![0u8; 1 << 16];
                loop {
                    match up.read(&mut buf) {
                        Ok(0) => break,
                        Ok(n) => {
                            if tls.write_all(&buf[..n]).and_then(|_| tls.flush()).is_err() {
                                break;
                            }
                        }
                        Err(e) if e.kind() == ErrorKind::WouldBlock => {}
                        Err(_) => break,
                    }
                    match tls.read(&mut buf) {
                        Ok(0) => break,
                        Ok(n) => {
                            up.set_nonblocking(false).unwrap();
                            if up.write_all(&buf[..n]).is_err() {
                                break;
                            }
                            up.set_nonblocking(true).unwrap();
                        }
                        Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {}
                        Err(_) => break,
                    }
                }
            });
        }
    });
    addr
}

fn project(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("forge-wss-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(d.join(".forgecad")).unwrap();
    std::fs::write(d.join("part.fg"), DOC).unwrap();
    std::fs::write(d.join(".forgecad/remote.toml"), "remote = \"lab\"\n").unwrap();
    d.canonicalize().unwrap()
}

fn poll_until(s: &mut Session, what: &str, done: impl Fn(&Session) -> bool) -> bool {
    let t0 = Instant::now();
    while t0.elapsed() < Duration::from_secs(20) {
        s.poll();
        if done(s) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    eprintln!(
        "not {what}: {:?} / {:?} / {:?}",
        s.sync_note, s.sync_said, s.sync_paused
    );
    false
}

#[test]
fn a_served_part_syncs_over_wss_and_an_unknown_certificate_is_refused() {
    let srv = std::env::temp_dir().join(format!("forge-wss-srv-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&srv);
    std::fs::create_dir_all(&srv).unwrap();
    std::fs::write(srv.join("part.fg"), DOC).unwrap();
    let mut c = forge_server::Config::new(srv.clone(), vec![("dev".into(), TOKEN.into())]);
    c.port = 0;
    c.proxy = true; // behind the TLS front, as behind Caddy
    let server = forge_server::start_on(TcpListener::bind("127.0.0.1:0").unwrap(), c).unwrap();
    let front = tls_front(server.addr);
    let user = std::env::temp_dir().join(format!("forge-wss-remotes-{}.toml", std::process::id()));
    let waker: Arc<dyn Fn() + Send + Sync> = Arc::new(|| {});

    // with the server's CA: synced, and an edit reaches the server
    let p = project("ok");
    std::fs::write(
        &user,
        format!(
            "[remote.lab]\nurl = \"wss://localhost:{}/sync\"\ntoken = \"{TOKEN}\"\nca = \"{}\"\nprojects = \"{}\"\n",
            front.port(),
            Path::new(FIX).join("ca.pem").display(),
            p.display()
        ),
    )
    .unwrap();
    forge_remote::set_user_file(Some(user.clone()));
    let mut s = Session::open(p.join("part.fg").to_str().unwrap(), None, waker.clone()).unwrap();
    assert!(poll_until(&mut s, "ready over wss", |s| s
        .sync
        .as_ref()
        .is_some_and(|l| l.ready())));
    s.apply(Op::SetParam {
        param: ParamKey::parse("w").unwrap(),
        value: Literal {
            value: 44.0,
            dim: forge_lang::values::Dim::Length,
        },
    })
    .unwrap();
    assert!(poll_until(&mut s, "acknowledged", |s| s.waiting() == 0 && !s.offline()));
    // acknowledged by the server: its text, as the link has it, holds the edit
    assert!(s.sync.as_ref().unwrap().text().contains("w = 44"));
    drop(s);

    // without the CA: the certificate is not trusted, nothing syncs
    let q = project("bad");
    std::fs::write(
        &user,
        format!(
            "[remote.lab]\nurl = \"wss://localhost:{}/sync\"\ntoken = \"{TOKEN}\"\nprojects = \"{}\"\n",
            front.port(),
            q.display()
        ),
    )
    .unwrap();
    let mut s = Session::open(q.join("part.fg").to_str().unwrap(), None, waker).unwrap();
    // the app is told why, once: the certificate is not trusted
    assert!(poll_until(&mut s, "told why", |s| s
        .sync_note
        .as_deref()
        .or(s.sync_said.as_deref())
        .is_some_and(
            |n| n.contains("Can't connect to the server") && n.contains("certificate")
        )));
    assert!(!s.sync.as_ref().is_some_and(|l| l.ready()), "never connected");
    drop(s);

    server.stop();
    for d in [&srv, &p, &q] {
        let _ = std::fs::remove_dir_all(d);
    }
    let _ = std::fs::remove_file(&user);
}
