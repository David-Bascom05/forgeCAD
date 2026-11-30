//! The server's small HTTP API (JSON), beside `/sync` on the same port: sign-in, sessions,
//! passwords, and accounts admin (research/hosted/DESIGN.md §17.10). Plain HTTP on loopback;
//! TLS is the reverse proxy's in front (deploy/).
//!
//! Every request is one exchange, `Connection: close`. A body is JSON, at most [`MAX_BODY`].
//! Auth: `Authorization: Bearer TOKEN` (the desktop, scripts) or the session cookie (a browser).
//! A cookie-authenticated request that changes something must come from the server's own origin
//! (or one in `--origin`) and say `Content-Type: application/json`, which a cross-site form
//! cannot (CSRF).
//!
//!   GET  /api/info                               → {passkeys, sharing, me, shares, version, kernel}
//!                                                (no sign-in needed: what the console offers; me:
//!                                                null when signed out; shares: this account may read
//!                                                GET /api/sharing; version: this build and its kernel)
//!   POST /api/signin {name, password, client?}   → {token, name, role, expires} + Set-Cookie
//!   POST /api/signout
//!   GET  /api/me                                 → {name, role, via, display}
//!   POST /api/me {display}                       → {display} (one's own display name)
//!   POST /api/password {old, new}
//!   POST /api/reset {code, password}             (a one-time code from an owner or admin)
//!   GET  /api/accounts                           (owner, admin)
//!   POST /api/accounts {name, role, password?}   → {name, code?}
//!   POST /api/accounts/NAME/reset                → {code}
//!   POST /api/accounts/NAME/disabled {disabled}
//!   GET  /api/accounts/NAME/tokens
//!   POST /api/accounts/NAME/tokens {label, days?} → {token}   (a device token: one's own, or an
//!                                                owner or admin for another)
//!   POST /api/accounts/NAME/tokens/ID/revoke
//!   GET  /api/passkeys                           this account's passkeys
//!   POST /api/passkeys/register/begin            → options for navigator.credentials.create
//!   POST /api/passkeys/register/finish {clientDataJSON, attestationObject, label} (base64url)
//!   POST /api/passkeys/ID/remove
//!   POST /api/passkeys/signin/begin              → options for navigator.credentials.get
//!   POST /api/passkeys/signin/finish {id, clientDataJSON, authenticatorData, signature, client?}
//!                                                → as /api/signin
//!   GET  /api/why?path=P                         → {path, restricted_at, people, cut?} (cut: the
//!                                                grants a restriction stops, for an admin of P)
//! Passkeys need an `--origin` (https, or http://localhost in development): the RP id is its host.

use crate::accounts::{AuthError, Passkey, Principal, SESSION_SECS, SiteRole};
use crate::util::unb64url;
use crate::webauthn;
use forge_agent::json::Json;
use std::io::Read;
use std::net::TcpStream;

pub const MAX_BODY: usize = 64 << 10;
pub const COOKIE: &str = "__Host-forgecad_session";

/// What the API needs from the server.
pub struct Api<'a> {
    pub accounts: &'a crate::accounts::Accounts,
    /// Origins besides the request's own Host that may send cookie-authenticated changes.
    pub origins: &'a [String],
    /// The client's address (the proxy's X-Forwarded-For when the peer is the proxy).
    pub addr: String,
    /// Sharing (teams, grants, restrictions, the audit log), with accounts.
    pub sharing: Option<&'a crate::sharing::Sharing>,
    /// The served folder (the file list).
    pub root: &'a std::path::Path,
}

/// An audit record, if sharing is on (a failure to write one is logged, never silent).
fn audit(api: &Api, actor: &str, action: &str, target: &str, detail: &str) {
    if let Some(s) = api.sharing
        && let Err(e) = s.audit(actor, action, target, detail)
    {
        eprintln!("forge-server: audit: {}", e.text());
    }
}

fn share_err(e: crate::sharing::ShareError) -> Reply {
    if let crate::sharing::ShareError::Store(why) = &e {
        eprintln!("forge-server: sharing: {why}");
        return err(500, "the sharing store failed");
    }
    err(e.status(), &e.text())
}

/// Every `.fg` under `root` (relative, `/`-separated), hidden folders and the server's own left out.
pub fn documents(root: &std::path::Path) -> Vec<String> {
    let mut out = vec![];
    let mut stack = vec![(root.to_path_buf(), String::new())];
    while let Some((dir, rel)) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&dir) else { continue };
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') {
                continue;
            }
            let r = if rel.is_empty() {
                name.clone()
            } else {
                format!("{rel}/{name}")
            };
            match e.file_type() {
                Ok(t) if t.is_dir() => stack.push((e.path(), r)),
                Ok(t) if t.is_file() && name.ends_with(".fg") => out.push(r),
                _ => {}
            }
        }
        if out.len() > 100_000 {
            break;
        }
    }
    out.sort();
    out
}

/// `to` as written from the folder `from` (`../` where it climbs), `/`-separated.
fn relative(from: &std::path::Path, to: &std::path::Path) -> String {
    let (a, b): (Vec<_>, Vec<_>) = (from.components().collect(), to.components().collect());
    let common = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let mut parts: Vec<String> = vec!["..".into(); a.len() - common];
    parts.extend(
        b[common..]
            .iter()
            .map(|c| c.as_os_str().to_string_lossy().into_owned()),
    );
    parts.join("/")
}

/// This build: the server's version and its kernel's short form ("0.1.0 (kernel 1a2b3c4d, lang
/// 5e6f7a8b)"; the whole id is `forge_sync::KERNEL`).
pub fn version() -> String {
    let short: Vec<String> = forge_sync::KERNEL
        .split('/')
        .filter(|part| !part.starts_with("rust-"))
        .map(|part| match part.split_once('-') {
            Some((what, id)) => {
                let (id, dirty) = id.split_once('+').map_or((id, ""), |(i, _)| (i, "+dirty"));
                format!("{what} {}{dirty}", &id[..8.min(id.len())])
            }
            None => part.to_string(),
        })
        .collect();
    format!("{} ({})", env!("CARGO_PKG_VERSION"), short.join(", "))
}

/// A part built and exported once per (its text, this kernel): STEP text, anchors JSON, hash.
#[allow(clippy::type_complexity)]
fn built_part(
    text: &str,
    dir: Option<std::path::PathBuf>,
) -> Result<(std::sync::Arc<String>, Json, u64), String> {
    static CACHE: std::sync::OnceLock<
        std::sync::Mutex<std::collections::HashMap<u64, (std::sync::Arc<String>, Json)>>,
    > = std::sync::OnceLock::new();
    let hash = forge_sync::text_hash(&format!("{}\n{text}", forge_sync::KERNEL));
    let cache = CACHE.get_or_init(Default::default);
    if let Some((s, r)) = cache.lock().unwrap_or_else(|e| e.into_inner()).get(&hash) {
        return Ok((s.clone(), r.clone(), hash));
    }
    let (step, refs) = forge_lang::asm::part_as_step(text, dir)?;
    forge_sync::release_sketches();
    let (s, r) = (std::sync::Arc::new(step), forge_sync::provided::refs_json(&refs));
    let mut c = cache.lock().unwrap_or_else(|e| e.into_inner());
    if c.len() > 256 {
        c.clear();
    }
    c.insert(hash, (s.clone(), r.clone()));
    Ok((s, r, hash))
}

/// Every account (id, name), for naming grants and members (the caller is checked already).
fn all_accounts(api: &Api, p: &Principal) -> Result<Vec<crate::accounts::Account>, Reply> {
    api.accounts
        .list(&Principal {
            role: SiteRole::Owner,
            ..p.clone()
        })
        .map_err(auth_err)
}

/// `p` manages sharing somewhere (a site owner or admin, or an admin by a grant): it may read
/// the sharing model.
fn admin_somewhere(sh: &crate::sharing::Sharing, p: &Principal) -> bool {
    let admin = Some(crate::sharing::Role::Admin);
    p.role >= SiteRole::Admin
        || sh.role(p, "") == admin
        || sh.model().grants.iter().any(|g| sh.role(p, &g.scope) == admin)
}

struct Reply {
    code: u16,
    body: Json,
    cookie: Option<String>,
}

fn ok(body: Json) -> Reply {
    Reply {
        code: 200,
        body,
        cookie: None,
    }
}

fn err(code: u16, why: &str) -> Reply {
    Reply {
        code,
        body: Json::obj(vec![("error", why.into())]),
        cookie: None,
    }
}

/// A sign-in's answer: the session cookie (a browser), and the token in the body only for a
/// program that is not a browser (no `Origin`: the desktop keeps it). A page's script never sees
/// the token, so the cookie's HttpOnly holds.
fn signed_in(token: String, p: &Principal, browser: bool) -> Reply {
    let mut fields = vec![
        ("name", p.name.as_str().into()),
        ("role", p.role.word().into()),
        ("expires_in", (SESSION_SECS as f64).into()),
    ];
    if !browser {
        fields.insert(0, ("token", token.as_str().into()));
    }
    let mut rep = ok(Json::obj(fields));
    rep.cookie = Some(format!(
        "{COOKIE}={token}; Path=/; Secure; HttpOnly; SameSite=Lax; Max-Age={SESSION_SECS}"
    ));
    rep
}

fn rp(api: &Api) -> Result<webauthn::Rp, Reply> {
    webauthn::Rp::from_origins(api.origins)
        .ok_or_else(|| err(503, "passkeys need the server's --origin (https://NAME)"))
}

fn auth_err(e: AuthError) -> Reply {
    if let AuthError::Store(why) = &e {
        eprintln!("forge-server: accounts: {why}");
        return err(500, "the account store failed");
    }
    err(e.status(), &e.text())
}

/// The session cookie's value in a Cookie header, if any.
pub fn cookie_token(cookie_header: Option<&str>) -> Option<String> {
    cookie_header?.split(';').find_map(|kv| {
        let (k, v) = kv.trim().split_once('=')?;
        (k == COOKIE).then(|| v.to_string())
    })
}

/// The bearer token, else the session cookie (and whether it came from the cookie).
pub fn credential(q: &forge_ws::Request) -> Option<(String, bool)> {
    if let Some(t) = q
        .header("authorization")
        .and_then(|a| a.strip_prefix("Bearer ").or_else(|| a.strip_prefix("bearer ")))
    {
        return Some((t.trim().to_string(), false));
    }
    cookie_token(q.header("cookie")).map(|t| (t, true))
}

/// A cookie-authenticated change is allowed only from the server's own origin (or a listed one).
fn same_origin(q: &forge_ws::Request, origins: &[String]) -> bool {
    let host = q.header("host").unwrap_or("");
    match q.header("origin") {
        Some(o) => {
            let bare = o.split_once("://").map_or(o, |x| x.1);
            bare.eq_ignore_ascii_case(host) || origins.iter().any(|x| x.eq_ignore_ascii_case(o))
        }
        None => false,
    }
}

/// Answers one API request; the connection closes after it.
pub fn serve(mut r: std::io::BufReader<TcpStream>, mut w: TcpStream, q: forge_ws::Request, api: &Api) {
    let reply = handle(&mut r, &q, api);
    let mut headers: Vec<(&str, String)> = vec![];
    if let Some(c) = reply.cookie {
        headers.push(("Set-Cookie", c));
    }
    let body = forge_sync::wire::write(&reply.body);
    let _ = forge_ws::respond(&mut w, reply.code, "application/json", &headers, body.as_bytes());
}

fn handle(r: &mut std::io::BufReader<TcpStream>, q: &forge_ws::Request, api: &Api) -> Reply {
    if q.version != "HTTP/1.1" {
        return err(400, "HTTP/1.1 only");
    }
    // the body, bounded
    let len: usize = match q.header("content-length").map(str::parse) {
        None => 0,
        Some(Ok(n)) if n <= MAX_BODY => n,
        Some(Ok(_)) => return err(413, "the body is too large"),
        Some(Err(_)) => return err(400, "a bad Content-Length"),
    };
    if q.header("transfer-encoding").is_some() {
        return err(400, "send a Content-Length, not a chunked body");
    }
    let mut buf = vec![0u8; len];
    if r.read_exact(&mut buf).is_err() {
        return err(400, "the body was cut short");
    }
    let body = if len == 0 {
        Json::Obj(vec![])
    } else {
        if !q.header("content-type").is_some_and(|c| {
            c.split(';')
                .next()
                .is_some_and(|t| t.trim().eq_ignore_ascii_case("application/json"))
        }) {
            return err(415, "the body is JSON (Content-Type: application/json)");
        }
        match std::str::from_utf8(&buf)
            .ok()
            .and_then(|t| forge_sync::wire::read(t).ok())
        {
            Some(j) => j,
            None => return err(400, "the body is not JSON"),
        }
    };
    let cred = credential(q);
    let changes = q.method != "GET";
    if changes && cred.as_ref().is_some_and(|c| c.1) && !same_origin(q, api.origins) {
        return err(403, "a change from another origin");
    }
    let who = || -> Result<Principal, Reply> {
        let (t, _) = cred.clone().ok_or_else(|| err(401, "sign in first"))?;
        api.accounts.verify(&t).map_err(auth_err)
    };
    let s = |k: &str| body.get(k).and_then(Json::str).map(str::to_string);
    let path: Vec<&str> = q.path.trim_start_matches("/api/").split('/').collect();
    let res: Result<Reply, Reply> = (|| match (q.method.as_str(), path.as_slice()) {
        ("POST", ["signin"]) => {
            let (name, pw) = (s("name").unwrap_or_default(), s("password").unwrap_or_default());
            let client = s("client").unwrap_or_else(|| "browser".into());
            let (token, p) = api
                .accounts
                .sign_in(&name, &pw, &api.addr, &client)
                .map_err(|e| {
                    audit(
                        api,
                        "-",
                        "signin-failed",
                        &name.chars().take(64).collect::<String>(),
                        &api.addr,
                    );
                    auth_err(e)
                })?;
            audit(api, &p.name, "signin", &p.name, &format!("password {}", api.addr));
            Ok(signed_in(token, &p, q.header("origin").is_some()))
        }
        ("POST", ["signout"]) => {
            let p = who()?;
            api.accounts.sign_out(&p).map_err(auth_err)?;
            let mut rep = ok(Json::obj(vec![]));
            rep.cookie = Some(format!(
                "{COOKIE}=; Path=/; Secure; HttpOnly; SameSite=Lax; Max-Age=0"
            ));
            Ok(rep)
        }
        ("GET", ["info"]) => {
            // asks nothing of the caller: a missing or ended sign-in is `me: null`, not a 401
            let p = cred.as_ref().and_then(|(t, _)| api.accounts.verify(t).ok());
            Ok(ok(Json::obj(vec![
                ("version", version().into()),
                ("kernel", forge_sync::KERNEL.into()),
                (
                    "passkeys",
                    webauthn::Rp::from_origins(api.origins).is_some().into(),
                ),
                ("sharing", api.sharing.is_some().into()),
                (
                    "me",
                    p.as_ref().map_or(Json::Null, |p| {
                        Json::obj(vec![
                            ("name", p.name.as_str().into()),
                            ("role", p.role.word().into()),
                            ("via", p.via.word().into()),
                        ])
                    }),
                ),
                (
                    "shares",
                    p.as_ref()
                        .is_some_and(|p| api.sharing.is_some_and(|sh| admin_somewhere(sh, p)))
                        .into(),
                ),
            ])))
        }
        ("GET", ["me"]) => {
            let p = who()?;
            let display = api
                .accounts
                .account(p.account)
                .map_err(auth_err)?
                .and_then(|a| a.display);
            Ok(ok(Json::obj(vec![
                ("name", p.name.as_str().into()),
                ("role", p.role.word().into()),
                ("via", p.via.word().into()),
                ("display", display.map_or(Json::Null, Json::from)),
            ])))
        }
        ("POST", ["me"]) => {
            let p = who()?;
            let raw = body
                .get("display")
                .and_then(Json::str)
                .ok_or_else(|| err(400, "send {display}"))?;
            let d = api.accounts.set_display(&p, raw).map_err(auth_err)?;
            audit(api, &p.name, "display", &p.name, &d);
            Ok(ok(Json::obj(vec![("display", d.into())])))
        }
        ("POST", ["password"]) => {
            let p = who()?;
            api.accounts
                .change_password(&p, &s("old").unwrap_or_default(), &s("new").unwrap_or_default())
                .map_err(auth_err)?;
            Ok(ok(Json::obj(vec![])))
        }
        ("POST", ["reset"]) => {
            let a = api
                .accounts
                .reset(&s("code").unwrap_or_default(), &s("password").unwrap_or_default())
                .map_err(auth_err)?;
            Ok(ok(Json::obj(vec![("name", a.name.as_str().into())])))
        }
        ("GET", ["accounts"]) => {
            let p = who()?;
            let all = api.accounts.list(&p).map_err(auth_err)?;
            Ok(ok(Json::obj(vec![(
                "accounts",
                Json::Arr(
                    all.iter()
                        .map(|a| {
                            Json::obj(vec![
                                ("name", a.name.as_str().into()),
                                ("role", a.role.word().into()),
                                ("disabled", a.disabled.into()),
                                ("has_password", a.phc.is_some().into()),
                            ])
                        })
                        .collect(),
                ),
            )])))
        }
        ("POST", ["accounts"]) => {
            let p = who()?;
            let role = SiteRole::parse(&s("role").unwrap_or_else(|| "member".into()))
                .ok_or_else(|| err(400, "role is member, admin or owner"))?;
            let (a, code) = api
                .accounts
                .create(&p, &s("name").unwrap_or_default(), role, s("password").as_deref())
                .map_err(auth_err)?;
            audit(api, &p.name, "account-add", &a.name, a.role.word());
            Ok(ok(Json::obj(vec![
                ("name", a.name.as_str().into()),
                ("code", code.map_or(Json::Null, Json::from)),
            ])))
        }
        ("POST", ["accounts", name, "reset"]) => {
            let p = who()?;
            let code = api.accounts.reset_code(&p, name).map_err(auth_err)?;
            audit(api, &p.name, "account-reset", name, "");
            Ok(ok(Json::obj(vec![("code", code.into())])))
        }
        ("POST", ["accounts", name, "disabled"]) => {
            let p = who()?;
            let d = body
                .get("disabled")
                .and_then(crate::util::boolean)
                .unwrap_or(true);
            api.accounts.set_disabled(&p, name, d).map_err(auth_err)?;
            audit(
                api,
                &p.name,
                if d { "account-disable" } else { "account-enable" },
                name,
                "",
            );
            Ok(ok(Json::obj(vec![])))
        }
        ("GET", ["accounts", name, "tokens"]) => {
            let p = who()?;
            let ts = api.accounts.tokens_of(&p, name).map_err(auth_err)?;
            Ok(ok(Json::obj(vec![(
                "tokens",
                Json::Arr(
                    ts.iter()
                        .map(|t| {
                            Json::obj(vec![
                                ("id", (t.id as f64).into()),
                                ("kind", t.kind.word().into()),
                                ("label", t.label.as_str().into()),
                                ("created", (t.created as f64).into()),
                                ("expires", t.expires.map_or(Json::Null, |e| (e as f64).into())),
                                ("last_seen", (t.last_seen as f64).into()),
                                ("last_used", (t.last_seen as f64).into()),
                                (
                                    "client",
                                    if t.kind == crate::accounts::TokenKind::Session {
                                        t.label.as_str().into()
                                    } else {
                                        Json::Null
                                    },
                                ),
                                (
                                    "address",
                                    if t.addr.is_empty() {
                                        Json::Null
                                    } else {
                                        t.addr.as_str().into()
                                    },
                                ),
                                ("this", (t.id == p.token).into()),
                            ])
                        })
                        .collect(),
                ),
            )])))
        }
        ("POST", ["accounts", name, "tokens"]) => {
            let p = who()?;
            let days = body.get("days").and_then(Json::num).map(|d| d.max(1.0) as u64);
            let t = api
                .accounts
                .mint_device(&p, name, &s("label").unwrap_or_else(|| "device".into()), days)
                .map_err(auth_err)?;
            audit(api, &p.name, "token-mint", name, &s("label").unwrap_or_default());
            Ok(ok(Json::obj(vec![("token", t.into())])))
        }
        ("POST", ["accounts", name, "tokens", id, "revoke"]) => {
            let p = who()?;
            let id: u64 = id.parse().map_err(|_| err(400, "a token id is a number"))?;
            let tokens = api.accounts.tokens_of(&p, name).map_err(auth_err)?;
            let t = tokens
                .iter()
                .find(|t| t.id == id)
                .ok_or_else(|| err(404, "no such token"))?;
            api.accounts.revoke(&p, t.id, t.account).map_err(auth_err)?;
            audit(api, &p.name, "token-revoke", name, &t.label);
            Ok(ok(Json::obj(vec![])))
        }
        ("GET", ["passkeys"]) => {
            let p = who()?;
            let ks = api.accounts.passkeys_of(p.account).map_err(auth_err)?;
            Ok(ok(Json::obj(vec![(
                "passkeys",
                Json::Arr(
                    ks.iter()
                        .map(|k| {
                            Json::obj(vec![
                                ("id", (k.id as f64).into()),
                                ("label", k.label.as_str().into()),
                                ("created", (k.created as f64).into()),
                            ])
                        })
                        .collect(),
                ),
            )])))
        }
        ("POST", ["passkeys", "register", "begin"]) => {
            let p = who()?;
            let rp = rp(api)?;
            let have: Vec<Vec<u8>> = api
                .accounts
                .passkeys_of(p.account)
                .map_err(auth_err)?
                .into_iter()
                .map(|k| k.cred)
                .collect();
            let c = api
                .accounts
                .challenges
                .issue(webauthn::Purpose::Register(p.account));
            Ok(ok(webauthn::register_options(&rp, &c, p.account, &p.name, &have)))
        }
        ("POST", ["passkeys", "register", "finish"]) => {
            let p = who()?;
            let rp = rp(api)?;
            let b = |k: &str| {
                s(k).and_then(|v| unb64url(&v))
                    .ok_or_else(|| err(400, "a base64url field is missing"))
            };
            let (cred, alg, key, count) = webauthn::finish_register(
                &rp,
                &api.accounts.challenges,
                p.account,
                &b("clientDataJSON")?,
                &b("attestationObject")?,
            )
            .map_err(|why| err(400, why))?;
            let id = api
                .accounts
                .add_passkey(&Passkey {
                    id: 0,
                    account: p.account,
                    cred,
                    alg,
                    key,
                    count,
                    label: s("label")
                        .unwrap_or_else(|| "passkey".into())
                        .chars()
                        .take(64)
                        .collect(),
                    created: crate::util::now_s(),
                })
                .map_err(auth_err)?;
            Ok(ok(Json::obj(vec![("id", (id as f64).into())])))
        }
        ("POST", ["passkeys", id, "remove"]) => {
            let p = who()?;
            let id: u64 = id.parse().map_err(|_| err(400, "a passkey id is a number"))?;
            api.accounts.remove_passkey(&p, id).map_err(auth_err)?;
            Ok(ok(Json::obj(vec![])))
        }
        ("POST", ["passkeys", "signin", "begin"]) => {
            let rp = rp(api)?;
            let c = api.accounts.challenges.issue(webauthn::Purpose::SignIn);
            Ok(ok(webauthn::sign_in_options(&rp, &c)))
        }
        ("POST", ["passkeys", "signin", "finish"]) => {
            let rp = rp(api)?;
            let b = |k: &str| {
                s(k).and_then(|v| unb64url(&v))
                    .ok_or_else(|| err(400, "a base64url field is missing"))
            };
            let cred = b("id")?;
            let k = api
                .accounts
                .passkey_by_cred(&cred)
                .map_err(auth_err)?
                .ok_or_else(|| auth_err(AuthError::Denied))?;
            let n = webauthn::finish_sign_in(
                &rp,
                &api.accounts.challenges,
                k.alg,
                &k.key,
                k.count,
                &b("clientDataJSON")?,
                &b("authenticatorData")?,
                &b("signature")?,
            )
            .map_err(|_| auth_err(AuthError::Denied))?;
            api.accounts.passkey_used(k.id, n).map_err(auth_err)?;
            let a = api
                .accounts
                .account(k.account)
                .map_err(auth_err)?
                .filter(|a| !a.disabled)
                .ok_or_else(|| auth_err(AuthError::Denied))?;
            let (token, p) = api
                .accounts
                .session_for(&a, &s("client").unwrap_or_else(|| "browser".into()), &api.addr)
                .map_err(auth_err)?;
            Ok(signed_in(token, &p, q.header("origin").is_some()))
        }
        ("GET", ["files"]) => {
            let p = who()?;
            let files: Vec<Json> = documents(api.root)
                .into_iter()
                .filter_map(|d| {
                    let role = match api.sharing {
                        Some(sh) => sh.role(&p, &d)?,
                        None => crate::sharing::Role::Editor,
                    };
                    Some(Json::obj(vec![
                        ("path", d.as_str().into()),
                        ("role", role.word().into()),
                    ]))
                })
                .collect();
            Ok(ok(Json::obj(vec![("files", Json::Arr(files))])))
        }
        ("GET", ["sharing"]) => {
            let p = who()?;
            let sh = api.sharing.ok_or_else(|| err(404, "sharing is off"))?;
            let m = sh.model();
            if !admin_somewhere(sh, &p) {
                return Err(err(403, "only an admin sees sharing"));
            }
            let mut j = crate::sharing::model_json(&m);
            if let Json::Obj(f) = &mut j {
                f.push((
                    "accounts".into(),
                    Json::Arr(
                        all_accounts(api, &p)?
                            .iter()
                            .map(|a| {
                                Json::obj(vec![
                                    ("id", (a.id as f64).into()),
                                    ("name", a.name.as_str().into()),
                                ])
                            })
                            .collect(),
                    ),
                ));
            }
            Ok(ok(j))
        }
        ("POST", ["sharing", "grants"]) => {
            let p = who()?;
            let sh = api.sharing.ok_or_else(|| err(404, "sharing is off"))?;
            let role = crate::sharing::Role::parse(&s("role").unwrap_or_default())
                .ok_or_else(|| err(400, "role is viewer, commenter, editor or admin"))?;
            let name = s("name").unwrap_or_default();
            let target = if s("kind").as_deref() == Some("team") {
                let m = sh.model();
                let t = m
                    .teams
                    .iter()
                    .find(|t| t.name.eq_ignore_ascii_case(&name))
                    .ok_or_else(|| err(400, "no such team"))?;
                crate::sharing::Who::Team(t.id)
            } else {
                let a = all_accounts(api, &p)?
                    .into_iter()
                    .find(|a| a.name.eq_ignore_ascii_case(&name))
                    .ok_or_else(|| err(400, "no such account"))?;
                crate::sharing::Who::Account(a.id)
            };
            let id = sh
                .grant(&p, &s("scope").unwrap_or_default(), target, role, &name)
                .map_err(share_err)?;
            Ok(ok(Json::obj(vec![("id", (id as f64).into())])))
        }
        ("POST", ["sharing", "grants", id, "revoke"]) => {
            let p = who()?;
            let sh = api.sharing.ok_or_else(|| err(404, "sharing is off"))?;
            let id: u64 = id.parse().map_err(|_| err(400, "a grant id is a number"))?;
            sh.revoke(&p, id).map_err(share_err)?;
            Ok(ok(Json::obj(vec![])))
        }
        ("POST", ["sharing", "restrict"]) => {
            let p = who()?;
            let sh = api.sharing.ok_or_else(|| err(404, "sharing is off"))?;
            let on = body
                .get("restricted")
                .and_then(crate::util::boolean)
                .unwrap_or(true);
            sh.restrict(&p, &s("scope").unwrap_or_default(), on)
                .map_err(share_err)?;
            Ok(ok(Json::obj(vec![])))
        }
        ("POST", ["teams"]) => {
            let p = who()?;
            let sh = api.sharing.ok_or_else(|| err(404, "sharing is off"))?;
            let id = sh
                .team_add(&p, &s("name").unwrap_or_default())
                .map_err(share_err)?;
            Ok(ok(Json::obj(vec![("id", (id as f64).into())])))
        }
        ("POST", ["teams", id, "members"]) => {
            let p = who()?;
            let sh = api.sharing.ok_or_else(|| err(404, "sharing is off"))?;
            let team: u64 = id.parse().map_err(|_| err(400, "a team id is a number"))?;
            let name = s("name").unwrap_or_default();
            let a = all_accounts(api, &p)?
                .into_iter()
                .find(|a| a.name.eq_ignore_ascii_case(&name))
                .ok_or_else(|| err(400, "no such account"))?;
            let member = body.get("member").and_then(crate::util::boolean).unwrap_or(true);
            sh.team_member(&p, team, a.id, member, &a.name)
                .map_err(share_err)?;
            Ok(ok(Json::obj(vec![])))
        }
        ("POST", ["teams", id, "remove"]) => {
            let p = who()?;
            let sh = api.sharing.ok_or_else(|| err(404, "sharing is off"))?;
            let team: u64 = id.parse().map_err(|_| err(400, "a team id is a number"))?;
            sh.team_remove(&p, team).map_err(share_err)?;
            Ok(ok(Json::obj(vec![])))
        }
        ("GET", ["why"]) => {
            let p = who()?;
            let sh = api.sharing.ok_or_else(|| err(404, "sharing is off"))?;
            let path = q
                .query_text("path")
                .unwrap_or_default();
            let rows: Vec<(u64, String, SiteRole)> = all_accounts(api, &p)?
                .into_iter()
                .filter(|a| !a.disabled)
                .map(|a| (a.id, a.name, a.role))
                .collect();
            Ok(ok(sh.why(&p, &path, &rows).map_err(share_err)?))
        }
        ("GET", ["audit"]) => {
            let p = who()?;
            let sh = api.sharing.ok_or_else(|| err(404, "sharing is off"))?;
            let after = q.query("after").and_then(|a| a.parse().ok()).unwrap_or(0);
            let all = sh.audit_log(&p, 0, usize::MAX).map_err(share_err)?;
            let chain = crate::sharing::verify_chain(&all).is_ok();
            let log: Vec<Json> = all
                .iter()
                .filter(|a| a.seq > after)
                .take(500)
                .map(crate::sharing::audit_to_json)
                .collect();
            Ok(ok(Json::obj(vec![
                ("chain_ok", chain.into()),
                ("records", Json::Arr(log)),
            ])))
        }
        ("GET", ["release-key"]) => {
            // the line for git's allowed-signers file: `git verify-tag` checks a release with it
            who()?;
            let k = crate::sshsig::ReleaseKey::load_or_make(&api.root.join(".forgecad/server/release-key"))
                .map_err(|e| err(500, &format!("the release key: {e}")))?;
            Ok(ok(Json::obj(vec![
                ("key", k.public_line().into()),
                (
                    "allowed_signers",
                    format!("forge-server namespaces=\"git\" {}", k.public_line()).into(),
                ),
            ])))
        }
        ("GET", ["part"]) => {
            // a part shared with this account only through an assembly it can see: the server
            // builds it and sends its geometry (STEP) and named anchors, never its source
            let p = who()?;
            let dec = |k: &str| {
                q.query_text(k)
                    .unwrap_or_default()
            };
            let (asm, part) = (dec("doc"), dec("part"));
            let sh = api.sharing;
            let sees = |d: &str| sh.is_none_or(|sh| sh.role(&p, d).is_some());
            if !sees(&asm) {
                return Err(err(403, "you do not have access to this assembly"));
            }
            let asm_path = crate::fsx::canonical_doc(api.root, &asm).map_err(|why| err(404, why))?;
            let part_path = crate::fsx::canonical_doc(api.root, &part).map_err(|why| err(404, why))?;
            let asm_text = std::fs::read_to_string(&asm_path).map_err(|_| err(404, "no such assembly"))?;
            // only a part this assembly places (its path as the assembly writes it)
            let rel = relative(asm_path.parent().unwrap_or(api.root), &part_path);
            if !asm_text.contains(&format!("\"{rel}\"")) {
                return Err(err(403, "this assembly does not place that part"));
            }
            let text = std::fs::read_to_string(&part_path).map_err(|_| err(404, "no such part"))?;
            let (step, refs, hash) = built_part(&text, part_path.parent().map(|d| d.to_path_buf()))
                .map_err(|why| err(422, &format!("the part does not build: {why}")))?;
            // where the restriction that keeps it from this account sits (a folder of the path
            // the account already has from the assembly), for the app to say
            let can_open = sees(&part);
            let at = if can_open {
                None
            } else {
                sh.and_then(|s| s.model().fence(&part).map(str::to_string))
            };
            Ok(ok(Json::obj(vec![
                ("hash", format!("{hash:016x}").into()),
                ("step", step.as_str().into()),
                ("anchors", refs),
                ("can_open", can_open.into()),
                ("restricted_at", at.map_or(Json::Null, |a| a.as_str().into())),
            ])))
        }
        _ => Err(err(404, "no such API call")),
    })();
    res.unwrap_or_else(|e| e)
}
