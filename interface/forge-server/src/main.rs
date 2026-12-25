//! forge-server: serves a project folder to collaborating clients (research/hosted/DESIGN.md).
//!
//!   forge-server DIR [options]                 serve (WebSocket /sync, HTTP /api/)
//!   forge-server DIR user add NAME [--role owner|admin|member]
//!   forge-server DIR user reset NAME           print a one-time reset code (1 h)
//!   forge-server DIR user list
//!   forge-server DIR token mint NAME LABEL [--days N]
//!
//! Serving binds this machine only (127.0.0.1 or ::1): forge-server speaks plain HTTP and
//! refuses any other address. To serve a network, run a TLS reverse proxy in front (Caddy:
//! deploy/Caddyfile, docs/deploy.md) and pass `--proxy`.
//!
//! Accounts: `--accounts` keeps them in DIR/.forgecad/server/accounts.json; `--db URL` in
//! Postgres. With neither, the server is a loopback dev server with dev tokens only (`--user
//! NAME:TOKEN`, `--token T`, or one made and printed). The `user` and `token` commands act on the
//! account store as the machine's operator (an owner); the first account added is an owner.
//! A password is read from the FORGE_PASSWORD environment variable, else from one line of stdin.
//!
//! The console: the app's web build is served at `/console/` (research/hosted/HOME.md §5) from
//! the package's `<exe dir>/../share/forgecad/web` when it is there (deploy/install.sh puts it
//! there), from `--web DIR` instead, or not at all with `--no-web` (then `/console/` is the
//! built-in page, as without a web build). `--backup-stamps DIR`: where deploy/backup.sh writes
//! its stamp (`GET /api/server`; `DIR/.forgecad/server` by default).

use forge_server::accounts::{Accounts, FileDb, Principal, SiteRole, TokenKind};
use forge_server::{Config, StoreKind, random_token, start};
use std::process::ExitCode;
use std::sync::Arc;

const USAGE: &str = "forge-server DIR [--port P] [--bind 127.0.0.1|::1] [--accounts | --db URL] [--proxy] \
                     [--token T] [--user NAME:TOKEN]... [--store file|mem] [--origin URL]... [--checkpoint SECONDS] \
                     [--per-ip N] [--cap-loopback] [--max-conns N] [--max-per-doc N] [--web DIR | --no-web] [--backup-stamps DIR]\n\
                     forge-server DIR user add NAME [--role owner|admin|member] | user reset NAME | user list\n\
                     forge-server DIR token mint NAME LABEL [--days N]\n\
                     It binds this machine only: put a TLS reverse proxy in front to serve a network (docs/deploy.md).";

struct Opts {
    c: Config,
    accounts: bool,
    db: Option<String>,
    /// `--web DIR` (Some(Some)), `--no-web` (Some(None)), neither: the packaged build if any.
    web: Option<Option<std::path::PathBuf>>,
}

fn parse(args: &[String]) -> Result<Opts, String> {
    let mut it = args.iter();
    let root = it.next().ok_or(USAGE)?;
    let mut o = Opts {
        c: Config::new(root.into(), vec![]),
        accounts: false,
        db: None,
        web: None,
    };
    let c = &mut o.c;
    while let Some(a) = it.next() {
        let mut val = || it.next().cloned().ok_or(format!("{a} needs a value"));
        match a.as_str() {
            "--port" => c.port = val()?.parse().map_err(|_| "--port: a number")?,
            "--bind" => c.bind = val()?.parse().map_err(|_| "--bind: an IP address")?,
            "--token" => c.users.push(("dev".into(), val()?)),
            "--user" => {
                let v = val()?;
                let (n, t) = v.split_once(':').ok_or("--user NAME:TOKEN")?;
                if n.is_empty() || !n.bytes().all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b)) {
                    return Err("--user: a name is letters, digits, _ and -".into());
                }
                c.users.push((n.into(), t.into()));
            }
            "--store" => {
                c.store = match val()?.as_str() {
                    "file" => StoreKind::File,
                    "mem" => StoreKind::Mem,
                    _ => return Err("--store file|mem".into()),
                }
            }
            "--accounts" => o.accounts = true,
            "--db" => o.db = Some(val()?),
            "--proxy" => c.proxy = true,
            "--web" => {
                let d = std::path::PathBuf::from(val()?);
                if !d.join("index.html").is_file() {
                    return Err(format!(
                        "--web {}: not a web build of the app (no index.html; build one with \
                         interface/forge-render/web/build.sh)",
                        d.display()
                    ));
                }
                if o.web == Some(None) {
                    return Err("--web and --no-web: one or the other".into());
                }
                o.web = Some(Some(d));
            }
            "--no-web" => {
                if matches!(o.web, Some(Some(_))) {
                    return Err("--web and --no-web: one or the other".into());
                }
                o.web = Some(None);
            }
            "--backup-stamps" => c.backup_stamps = Some(val()?.into()),
            "--origin" => c.origins.push(val()?),
            "--insecure-lan" => {
                return Err(
                    "--insecure-lan is gone: forge-server binds this machine only; serve a network \
                            through a TLS reverse proxy (docs/deploy.md)"
                        .into(),
                );
            }
            "--per-ip" => c.per_ip = val()?.parse().map_err(|_| "--per-ip: a number")?,
            "--cap-loopback" => c.cap_loopback = true,
            "--max-conns" => c.max_conns = val()?.parse().map_err(|_| "--max-conns: a number")?,
            "--max-per-doc" => c.max_per_doc = val()?.parse().map_err(|_| "--max-per-doc: a number")?,
            "--checkpoint" => {
                c.checkpoint_idle =
                    std::time::Duration::from_secs(val()?.parse().map_err(|_| "--checkpoint: seconds")?)
            }
            _ => return Err(format!("unknown argument {a}\n{USAGE}")),
        }
    }
    if c.users.iter().any(|(_, t)| t.len() < 16) {
        return Err("a token is at least 16 characters".into());
    }
    if !c.bind.is_loopback() {
        return Err(format!(
            "--bind {}: forge-server binds this machine only (127.0.0.1 or ::1); a TLS reverse proxy \
             in front serves the network (docs/deploy.md)",
            c.bind
        ));
    }
    Ok(o)
}

fn open_accounts(o: &Opts) -> Result<Option<Accounts>, String> {
    if let Some(url) = &o.db {
        return forge_server::pg::accounts(url).map(Some);
    }
    if o.accounts {
        let p = o.c.root.join(".forgecad/server/accounts.json");
        return FileDb::open(p.clone())
            .map(|db| Some(Accounts::new(Box::new(db))))
            .map_err(|e| format!("{}: {e}", p.display()));
    }
    Ok(None)
}

fn password() -> Result<String, String> {
    if let Ok(p) = std::env::var("FORGE_PASSWORD") {
        return Ok(p);
    }
    eprint!("password: ");
    let mut l = String::new();
    std::io::stdin().read_line(&mut l).map_err(|e| e.to_string())?;
    Ok(l.trim_end_matches(['\n', '\r']).to_string())
}

/// The machine's operator, acting on the store directly (they can read its files anyway).
fn operator() -> Principal {
    Principal {
        account: 0,
        name: "operator".into(),
        role: SiteRole::Owner,
        via: TokenKind::Device,
        token: 0,
    }
}

fn admin(o: &Opts, words: &[String]) -> Result<(), String> {
    let acc = open_accounts(o)?.ok_or("the user and token commands need --accounts or --db URL")?;
    let flag = |k: &str| {
        words
            .iter()
            .position(|w| w == k)
            .and_then(|i| words.get(i + 1))
            .cloned()
    };
    let w: Vec<&str> = words
        .iter()
        .map(String::as_str)
        .take_while(|w| !w.starts_with("--"))
        .collect();
    match w.as_slice() {
        ["user", "add", name] => {
            let first = acc.is_empty().map_err(|e| e.text())?;
            let role = match flag("--role") {
                Some(r) => SiteRole::parse(&r).ok_or("--role owner|admin|member")?,
                None if first => SiteRole::Owner,
                None => SiteRole::Member,
            };
            let pw = password()?;
            let a = if first {
                if role != SiteRole::Owner {
                    return Err("the first account is an owner".into());
                }
                acc.bootstrap(name, &pw).map_err(|e| e.text())?
            } else {
                acc.create(&operator(), name, role, Some(&pw))
                    .map_err(|e| e.text())?
                    .0
            };
            println!("added {} ({})", a.name, a.role.word());
        }
        ["user", "reset", name] => {
            let code = acc.reset_code(&operator(), name).map_err(|e| e.text())?;
            println!("{code}");
            eprintln!("a one-time reset code for {name}, valid 1 h: POST /api/reset {{code, password}}");
        }
        ["user", "list"] => {
            for a in acc.list(&operator()).map_err(|e| e.text())? {
                println!(
                    "{}\t{}{}",
                    a.name,
                    a.role.word(),
                    if a.disabled { "\tdisabled" } else { "" }
                );
            }
        }
        ["token", "mint", name, label] => {
            let days = flag("--days")
                .map(|d| d.parse::<u64>())
                .transpose()
                .map_err(|_| "--days: a number")?;
            let t = acc
                .mint_device(&operator(), name, label, days)
                .map_err(|e| e.text())?;
            println!("{t}");
            eprintln!("a device token for {name} ({label}): shown once, keep it secret");
        }
        _ => return Err(USAGE.into()),
    }
    Ok(())
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    // DIR, then a command (user, token) or options
    let cmd = args.get(1).is_some_and(|a| a == "user" || a == "token");
    let (opt_args, words): (Vec<String>, Vec<String>) = if cmd {
        let (head, rest): (Vec<_>, Vec<_>) = args.iter().cloned().enumerate().partition(|(i, a)| {
            *i == 0 || a == "--accounts" || a == "--db" || (*i > 0 && args[i - 1] == "--db")
        });
        (
            head.into_iter().map(|x| x.1).collect(),
            rest.into_iter().map(|x| x.1).collect(),
        )
    } else {
        (args.clone(), vec![])
    };
    let o = match parse(&opt_args) {
        Ok(o) => o,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::from(2);
        }
    };
    if !o.c.root.is_dir() {
        eprintln!("{}: not a folder", o.c.root.display());
        return ExitCode::from(2);
    }
    if cmd {
        return match admin(&o, &words) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("forge-server: {e}");
                ExitCode::FAILURE
            }
        };
    }
    let mut c = o.c.clone();
    c.web = match &o.web {
        Some(w) => w.clone(),
        None => forge_server::console::packaged_web(),
    };
    if let Some(w) = &c.web {
        eprintln!(
            "forge-server: the console is the app's web build in {}",
            w.display()
        );
    }
    if let Some(url) = &o.db {
        // the documents in the same database as the accounts
        match forge_server::pg::connect(url) {
            Ok(pg) => {
                c.pg = Some(pg);
                c.store = StoreKind::Pg;
            }
            Err(e) => {
                eprintln!("forge-server: {e}");
                return ExitCode::FAILURE;
            }
        }
    }
    match open_accounts(&o) {
        Ok(a) => c.accounts = a.map(Arc::new),
        Err(e) => {
            eprintln!("forge-server: {e}");
            return ExitCode::FAILURE;
        }
    }
    // with accounts, sharing: who may see and edit what (in the same store as the accounts)
    if c.accounts.is_some() {
        let db: Box<dyn forge_server::sharing::ShareDb> = match &c.pg {
            Some(pg) => forge_server::pg::share_db(pg.clone()),
            None => Box::new(forge_server::sharing::FileShareDb::new(
                c.root.join(".forgecad/server"),
            )),
        };
        match forge_server::sharing::Sharing::open(db) {
            Ok(s) => c.sharing = Some(Arc::new(s)),
            Err(e) => {
                eprintln!("forge-server: sharing: {e}");
                return ExitCode::FAILURE;
            }
        }
    }
    if c.accounts.as_ref().is_some_and(|a| a.is_empty().unwrap_or(false)) {
        eprintln!(
            "forge-server: no accounts yet: add the owner with `forge-server {} user add NAME --accounts` (or --db URL)",
            c.root.display()
        );
    }
    if c.users.is_empty() && c.accounts.is_none() {
        if c.proxy {
            eprintln!(
                "forge-server: --proxy serves a network: it needs accounts (--accounts or --db URL), not dev tokens"
            );
            return ExitCode::from(2);
        }
        let t = random_token();
        eprintln!("forge-server: LOOPBACK DEV SERVER: user dev, token {t}");
        c.users.push(("dev".into(), t));
    }
    if c.proxy && !c.users.is_empty() {
        eprintln!(
            "forge-server: --proxy serves a network: dev tokens (--user, --token) are refused there; use accounts"
        );
        return ExitCode::from(2);
    }
    match start(c.clone()) {
        Ok(h) => {
            eprintln!("forge-server: {} at ws://{}/sync", c.root.display(), h.addr);
            // the hub dead (a panic outside any document): serve no one, exit
            while !h.dead() {
                std::thread::sleep(std::time::Duration::from_millis(200));
            }
            eprintln!("forge-server: exiting after a hub panic");
            ExitCode::from(70)
        }
        Err(e) => {
            eprintln!("forge-server: {e}");
            ExitCode::FAILURE
        }
    }
}
