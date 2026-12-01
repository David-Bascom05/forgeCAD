//! The web console (docs/deploy.md, "The console"): one page, its script and its style, built into
//! the binary from `console/` and served at `/` beside `/api/` and `/sync`. Plain files, no build
//! step, nothing fetched from anywhere else; the page drives the JSON API (http.rs) with the
//! session cookie, and the server stays the authority on every change.
//!
//! The page carries a strict Content-Security-Policy: scripts and styles from this server only (no
//! inline code), no framing, no other origin to talk to.

use std::net::TcpStream;

pub const CSP: &str = "default-src 'self'; script-src 'self'; style-src 'self'; img-src 'self' data:; \
                       connect-src 'self'; frame-ancestors 'none'; base-uri 'none'; form-action 'self'";

const INDEX: &str = include_str!("../console/index.html");
const SCRIPT: &str = include_str!("../console/console.js");
const STYLE: &str = include_str!("../console/console.css");

/// The console's file at `path`, if it is one: (content type, body).
pub fn asset(path: &str) -> Option<(&'static str, &'static str)> {
    Some(match path {
        "/" | "/console" | "/console/" => ("text/html; charset=utf-8", INDEX),
        "/console/console.js" => ("text/javascript; charset=utf-8", SCRIPT),
        "/console/console.css" => ("text/css; charset=utf-8", STYLE),
        _ => return None,
    })
}

/// Whether `path` is the console's (served here, not upgraded to /sync).
pub fn is_console(path: &str) -> bool {
    path == "/" || path == "/console" || path.starts_with("/console/")
}

/// Answers one request for the console; the connection closes after it.
pub fn serve(w: &mut TcpStream, q: &forge_ws::Request) {
    let headers = [
        ("Content-Security-Policy", CSP.to_string()),
        ("Referrer-Policy", "no-referrer".to_string()),
        ("X-Frame-Options", "DENY".to_string()),
        ("Cross-Origin-Opener-Policy", "same-origin".to_string()),
    ];
    let (code, ty, body) = match (q.method.as_str(), asset(&q.path)) {
        ("GET", Some((ty, body))) => (200, ty, body),
        ("GET", None) => (404, "text/plain; charset=utf-8", "no such page"),
        _ => (405, "text/plain; charset=utf-8", "the console answers GET only"),
    };
    let _ = forge_ws::respond(w, code, ty, &headers, body.as_bytes());
}
