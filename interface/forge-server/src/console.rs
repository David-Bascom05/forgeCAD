//! The server's own page (docs/deploy.md, "The console"): one page, its script and its style,
//! built into the binary from `console/` and served at `/` beside `/api/` and `/sync`. Plain files,
//! no build step, nothing fetched from anywhere else. Since Home H2 (research/hosted/HOME.md §5) it
//! is thin: sign in (a password or a passkey), set a password with a reset code, and a link into
//! the app; the admin screens it had are the app's Home › Organization. The page drives the JSON
//! API (http.rs) with the session cookie, and the server stays the authority on every change.
//!
//! The page carries a strict Content-Security-Policy: scripts and styles from this server only (no
//! inline code), no framing, no other origin to talk to.
//!
//! **The app as the console** (HOME.md §5, §10 Q2): with a web build of the app
//! (`interface/forge-render/web/build.sh OUT`), the server serves it at `/console/` and opens it
//! on Home › Organization (`/console/` with no query goes to `/console/?home=org`; any query is
//! the app's own, `?home=invite#code=…` an invite's page). It is found next to the binary
//! (`<exe dir>/../share/forgecad/web`, as `forgecad web` finds it), `--web DIR` points elsewhere
//! and `--no-web` turns it off; without one, `/console/` is the page above, which says the app is
//! not served and the CLI (`forge-server user|token …`) is the admin. The app's files are served
//! read-only from that folder: no path leaves it (no `..`, no dot names, no link out), with the
//! app's own Content-Security-Policy ([`WEB_CSP`], as `forgecad web` sends) and cross-origin
//! isolation (its threaded build needs it).

use std::net::TcpStream;

pub const CSP: &str = "default-src 'self'; script-src 'self'; style-src 'self'; img-src 'self' data:; \
                       connect-src 'self'; frame-ancestors 'none'; base-uri 'none'; form-action 'self'";

/// The web app's policy: `forgecad web`'s (interface/forge-cli/src/web.rs `CSP`, which the app's
/// index.html carries as a <meta> too): its own files and this server only, wasm compiled but no
/// other eval, no plugins, never framed.
pub const WEB_CSP: &str = "default-src 'self'; script-src 'self' 'wasm-unsafe-eval'; style-src 'self' 'unsafe-inline'; \
     img-src 'self' blob: data:; connect-src 'self'; worker-src 'self' blob:; object-src 'none'; \
     base-uri 'none'; frame-ancestors 'none'";

/// The largest file of the app served (its wasm is tens of MB).
pub const WEB_FILE_MAX: u64 = 256 << 20;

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

/// The web build beside the binary (`<exe dir>/../share/forgecad/web`), if it holds an index.html.
pub fn packaged_web() -> Option<std::path::PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let d = exe.parent()?.parent()?.join("share/forgecad/web");
    d.join("index.html").is_file().then_some(d)
}

/// Whether `path` is the app's when a web build is served: under `/console`, but not the two
/// files of the page above (which `/` still loads).
pub fn is_web(path: &str) -> bool {
    (path == "/console" || path.starts_with("/console/"))
        && !matches!(path, "/console/console.js" | "/console/console.css")
}

/// `%XX` decoded (strictly: a bad escape is None).
fn unescape(s: &str) -> Option<String> {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' {
            let h = std::str::from_utf8(b.get(i + 1..i + 3)?).ok()?;
            out.push(u8::from_str_radix(h, 16).ok()?);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

/// The file of the app `rel` names inside `dir`, if it is one: every part a plain name (no
/// empty, `.` or `..` part, no dot name, no backslash or control character), and the file,
/// links resolved, still inside `dir`.
pub fn web_file(dir: &std::path::Path, rel: &str) -> Option<std::path::PathBuf> {
    let rel = unescape(rel)?;
    let rel = if rel.is_empty() {
        "index.html".to_string()
    } else {
        rel
    };
    if rel.split('/').any(|p| {
        p.is_empty() || p.starts_with('.') || p.contains(['\\', '\0']) || p.chars().any(char::is_control)
    }) {
        return None;
    }
    let base = std::fs::canonicalize(dir).ok()?;
    let f = std::fs::canonicalize(base.join(&rel)).ok()?;
    (f.starts_with(&base) && f.is_file()).then_some(f)
}

/// A file's content type by its extension (as `forgecad web` sends them).
pub fn mime(p: &std::path::Path) -> &'static str {
    match p.extension().and_then(|e| e.to_str()).unwrap_or_default() {
        "html" => "text/html; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "wasm" => "application/wasm",
        "css" => "text/css; charset=utf-8",
        "json" => "application/json",
        "txt" | "fg" | "csv" => "text/plain; charset=utf-8",
        "png" => "image/png",
        "svg" => "image/svg+xml",
        "ico" => "image/x-icon",
        _ => "application/octet-stream",
    }
}

/// Answers one request for the app at `/console/` from `dir`; the connection closes after it.
pub fn serve_web(w: &mut TcpStream, q: &forge_ws::Request, dir: &std::path::Path) {
    let headers = vec![
        ("Content-Security-Policy", WEB_CSP.to_string()),
        ("Referrer-Policy", "no-referrer".to_string()),
        ("X-Frame-Options", "DENY".to_string()),
        ("Cross-Origin-Opener-Policy", "same-origin".to_string()),
        ("Cross-Origin-Embedder-Policy", "require-corp".to_string()),
        ("Cross-Origin-Resource-Policy", "same-origin".to_string()),
    ];
    let text = "text/plain; charset=utf-8";
    if q.method != "GET" {
        let _ = forge_ws::respond(w, 405, text, &headers, b"the console answers GET only");
        return;
    }
    // opened on Home > Organization unless the link says where
    if q.path == "/console" || (q.path == "/console/" && q.query.is_empty()) {
        let to = if q.query.is_empty() {
            "/console/?home=org".to_string()
        } else {
            format!("/console/?{}", q.query)
        };
        let mut h = headers.clone();
        h.push(("Location", to));
        let _ = forge_ws::respond(w, 302, text, &h, b"");
        return;
    }
    let rel = q.path.strip_prefix("/console/").unwrap_or("");
    let Some(f) = web_file(dir, rel) else {
        let _ = forge_ws::respond(w, 404, text, &headers, b"no such file");
        return;
    };
    if std::fs::metadata(&f).is_ok_and(|m| m.len() > WEB_FILE_MAX) {
        let _ = forge_ws::respond(w, 404, text, &headers, b"no such file");
        return;
    }
    match std::fs::read(&f) {
        Ok(b) => {
            let _ = forge_ws::respond(w, 200, mime(&f), &headers, &b);
        }
        Err(_) => {
            let _ = forge_ws::respond(w, 404, text, &headers, b"no such file");
        }
    }
}

// files: not in WASI
#[cfg(all(test, not(target_os = "wasi")))]
mod tests {
    use super::*;

    /// The policy sent with the app is the one its own page carries (plus no framing), so the
    /// wasm app runs under it.
    #[test]
    fn the_web_policy_is_the_apps_own() {
        let page = include_str!("../../forge-render/web/index.html");
        let meta = page
            .split("http-equiv=\"Content-Security-Policy\" content=\"")
            .nth(1)
            .and_then(|r| r.split('"').next())
            .unwrap();
        assert_eq!(WEB_CSP, format!("{meta}; frame-ancestors 'none'"));
    }

    #[test]
    fn only_plain_files_inside_the_folder() {
        let d = std::env::temp_dir().join(format!("forge-web-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("web/examples/a b")).unwrap();
        std::fs::write(d.join("web/index.html"), "<!doctype html>").unwrap();
        std::fs::write(d.join("web/app_bg.wasm"), b"\0asm").unwrap();
        std::fs::write(d.join("web/examples/a b/x.fg"), "x").unwrap();
        std::fs::write(d.join("web/.env"), "secret").unwrap();
        std::fs::write(d.join("secret.txt"), "secret").unwrap();
        let w = d.join("web");
        assert!(web_file(&w, "").unwrap().ends_with("index.html"));
        assert!(web_file(&w, "app_bg.wasm").is_some());
        assert_eq!(mime(&web_file(&w, "app_bg.wasm").unwrap()), "application/wasm");
        assert!(web_file(&w, "examples/a%20b/x.fg").is_some());
        for bad in [
            "../secret.txt",
            "%2e%2e/secret.txt",
            ".env",
            "examples//x.fg",
            "a%zz",
            "examples/..%2fsecret.txt",
        ] {
            assert!(web_file(&w, bad).is_none(), "{bad}");
        }
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(d.join("secret.txt"), w.join("out.txt")).unwrap();
            assert!(web_file(&w, "out.txt").is_none(), "a link out");
        }
        assert!(is_web("/console/") && is_web("/console") && is_web("/console/app.js"));
        assert!(!is_web("/console/console.js") && !is_web("/") && !is_web("/consoles"));
        let _ = std::fs::remove_dir_all(&d);
    }
}
