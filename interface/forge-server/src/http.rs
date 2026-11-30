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
//!   POST /api/signin {name, password, client?}   → {token, name, role, expires} + Set-Cookie
//!   POST /api/signout
//!   GET  /api/me                                 → {name, role, via}
//!   POST /api/password {old, new}
//!   POST /api/reset {code, password}             (a one-time code from an owner or admin)
//!   GET  /api/accounts                           (owner, admin)
//!   POST /api/accounts {name, role, password?}   → {name, code?}
//!   POST /api/accounts/NAME/reset                → {code}
//!   POST /api/accounts/NAME/disabled {disabled}
//!   GET  /api/accounts/NAME/tokens
//!   POST /api/accounts/NAME/tokens {label, days?} → {token}   (a device token)
//!   POST /api/accounts/NAME/tokens/ID/revoke

use crate::accounts::{AuthError, Principal, SESSION_SECS, SiteRole};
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
                .map_err(auth_err)?;
            let mut rep = ok(Json::obj(vec![
                ("token", token.as_str().into()),
                ("name", p.name.as_str().into()),
                ("role", p.role.word().into()),
                ("expires_in", (SESSION_SECS as f64).into()),
            ]));
            rep.cookie = Some(format!(
                "{COOKIE}={token}; Path=/; Secure; HttpOnly; SameSite=Lax; Max-Age={SESSION_SECS}"
            ));
            Ok(rep)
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
        ("GET", ["me"]) => {
            let p = who()?;
            Ok(ok(Json::obj(vec![
                ("name", p.name.as_str().into()),
                ("role", p.role.word().into()),
                ("via", p.via.word().into()),
            ])))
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
            Ok(ok(Json::obj(vec![
                ("name", a.name.as_str().into()),
                ("code", code.map_or(Json::Null, Json::from)),
            ])))
        }
        ("POST", ["accounts", name, "reset"]) => {
            let p = who()?;
            let code = api.accounts.reset_code(&p, name).map_err(auth_err)?;
            Ok(ok(Json::obj(vec![("code", code.into())])))
        }
        ("POST", ["accounts", name, "disabled"]) => {
            let p = who()?;
            let d = body
                .get("disabled")
                .and_then(crate::util::boolean)
                .unwrap_or(true);
            api.accounts.set_disabled(&p, name, d).map_err(auth_err)?;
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
            Ok(ok(Json::obj(vec![])))
        }
        _ => Err(err(404, "no such API call")),
    })();
    res.unwrap_or_else(|e| e)
}
