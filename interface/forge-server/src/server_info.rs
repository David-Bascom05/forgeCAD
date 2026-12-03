//! The server's own state for its admins (research/hosted/HOME.md §6.3, `GET /api/server`): its
//! build, the disk it uses, its backups, how requests reach it, and its release signing key.
//!
//! - **Storage**: bytes, counted by walking the served root (bounded by [`MAX_WALK`]).
//!   `documents` is everything a listing can show (dot names left out), `history` the root's
//!   `.git`, `server` the server's own `.forgecad/server/` by part. The free space of the disk is
//!   `null`, with the reason: std has no call for it, and this crate takes no new dependency and
//!   no `unsafe` (statvfs) to get it.
//! - **Backups**: `deploy/backup.sh` writes `backup-last.json` when it ends, and
//!   `deploy/test-backup.sh` (the restore drill) writes `restore-drill-last.json`, into the
//!   stamps folder (`--backup-stamps DIR`; `.forgecad/server/` by default). Each is
//!   `{time, ok, ..}`; the server adds its age.
//! - **TLS**: forge-server speaks plain HTTP; with `--proxy` it trusts the loopback proxy's
//!   `X-Forwarded-Proto` (as it trusts its `X-Forwarded-For`) and says whether the request came
//!   over https.
//! - **Release key**: the fingerprint, when it was made, and the retired keys (sshsig.rs).

use forge_agent::json::Json;
use std::path::Path;

/// The most files and folders one storage count walks (past it: `truncated`).
pub const MAX_WALK: usize = 1_000_000;

/// Why the free disk is not given.
pub const NO_FREE: &str = "not measured: Rust's standard library has no call for a disk's free space, and the server \
                           takes no unsafe code or new dependency (statvfs) to ask the system; see `df` on the machine";

/// Bytes of the plain files under `dir` (links not followed), with a walk budget.
fn bytes(dir: &Path, skip_dots: bool, budget: &mut usize) -> u64 {
    let mut total = 0u64;
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&d) else { continue };
        for e in rd.flatten() {
            if *budget == 0 {
                return total;
            }
            *budget -= 1;
            if skip_dots && e.file_name().to_string_lossy().starts_with('.') {
                continue;
            }
            let Ok(m) = std::fs::symlink_metadata(e.path()) else {
                continue;
            };
            if m.is_dir() {
                stack.push(e.path());
            } else if m.is_file() {
                total += m.len();
            }
        }
    }
    total
}

/// `storage`: the root's documents and history, the server's folder by part.
pub fn storage(root: &Path, database: bool) -> Json {
    let mut budget = MAX_WALK;
    let documents = bytes(root, true, &mut budget);
    let history = bytes(&root.join(".git"), false, &mut budget);
    let server = root.join(".forgecad/server");
    let mut parts = vec![];
    let mut counted = 0u64;
    for (key, sub) in [
        ("logs", "log"),
        ("marks", "disk"),
        ("thumbs", "thumbs"),
        ("staging", "staging"),
    ] {
        let n = bytes(&server.join(sub), false, &mut budget);
        counted += n;
        parts.push((key, Json::from(n as f64)));
    }
    let total = bytes(&server, false, &mut budget);
    parts.insert(0, ("total", (total as f64).into()));
    parts.push(("other", (total.saturating_sub(counted) as f64).into()));
    Json::obj(vec![
        ("documents", (documents as f64).into()),
        ("history", (history as f64).into()),
        ("server", Json::obj(parts)),
        // snapshots are records in each document's log (store.rs), counted in `logs`; with
        // Postgres the ops and snapshots are in the database, not on this disk
        ("snapshots_in", if database { "database" } else { "logs" }.into()),
        ("free", Json::Null),
        ("free_why", NO_FREE.into()),
        ("truncated", (budget == 0).into()),
    ])
}

/// A stamp `{time, ok, ..}` as written, with its `age` in seconds; null when there is none.
fn stamp(path: &Path, now: u64) -> Json {
    let Some(j) = std::fs::read_to_string(path)
        .ok()
        .and_then(|t| forge_sync::wire::read(t.trim()).ok())
    else {
        return Json::Null;
    };
    let Json::Obj(mut f) = j else {
        return Json::Null;
    };
    let time = f.iter().find(|(k, _)| k == "time").and_then(|(_, v)| v.num());
    f.push((
        "age".into(),
        time.map_or(Json::Null, |t| (now.saturating_sub(t as u64) as f64).into()),
    ));
    Json::Obj(f)
}

/// `backups`: the last backup and the last restore drill, each null when it never ran.
pub fn backups(stamps: &Path) -> Json {
    let now = crate::util::now_s();
    Json::obj(vec![
        ("stamps", stamps.to_string_lossy().as_ref().into()),
        ("last", stamp(&stamps.join("backup-last.json"), now)),
        (
            "restore_drill",
            stamp(&stamps.join("restore-drill-last.json"), now),
        ),
    ])
}

/// `tls`: how this request reached the server. `trusted`: the peer is the `--proxy` on this
/// machine (only then are its X-Forwarded headers believed).
pub fn tls(proxy: bool, trusted: bool, q: &forge_ws::Request, origins: &[String]) -> Json {
    let fwd = |h: &str| {
        trusted
            .then(|| q.header(h))
            .flatten()
            .map(|v| v.split(',').next_back().unwrap_or("").trim().to_ascii_lowercase())
    };
    let proto = fwd("x-forwarded-proto");
    let via_proxy = trusted && (proto.is_some() || q.header("x-forwarded-for").is_some());
    let scheme = proto.clone().unwrap_or_else(|| "http".into());
    let https = scheme == "https";
    Json::obj(vec![
        ("proxy", proxy.into()),
        ("via_proxy", via_proxy.into()),
        ("forwarded_proto", proto.map_or(Json::Null, Json::from)),
        ("scheme", scheme.as_str().into()),
        ("https", https.into()),
        ("ok", (via_proxy && https).into()),
        (
            "origins",
            Json::Arr(origins.iter().map(|o| o.as_str().into()).collect()),
        ),
        (
            "note",
            if via_proxy && https {
                "This request came through the proxy over https."
            } else if via_proxy {
                "This request came through the proxy, but not over https: check the proxy's TLS."
            } else if proxy {
                "This request did not come through the proxy (it reached forge-server on this machine directly)."
            } else {
                "No proxy (--proxy is off): this server answers this machine only, over plain http."
            }
            .into(),
        ),
    ])
}

/// `release_key`: the current key and the retired ones.
pub fn release_key(path: &Path) -> Result<Json, String> {
    let k = crate::sshsig::ReleaseKey::load_or_make(path).map_err(|e| format!("the release key: {e}"))?;
    Ok(Json::obj(vec![
        ("fingerprint", k.fingerprint().into()),
        ("key", k.public_line().into()),
        (
            "created",
            crate::sshsig::created(path).map_or(Json::Null, |c| (c as f64).into()),
        ),
        ("retired", retired_json(path)),
    ]))
}

/// The retired keys, oldest first.
pub fn retired_json(path: &Path) -> Json {
    Json::Arr(
        crate::sshsig::retired(path)
            .iter()
            .map(|r| {
                Json::obj(vec![
                    ("fingerprint", r.fingerprint.as_str().into()),
                    ("key", r.key.as_str().into()),
                    ("created", r.created.map_or(Json::Null, |c| (c as f64).into())),
                    ("retired", (r.retired as f64).into()),
                ])
            })
            .collect(),
    )
}

/// git's allowed-signers lines: the current key, then every retired one (old releases verify).
pub fn allowed_signers(path: &Path) -> Result<String, String> {
    let k = crate::sshsig::ReleaseKey::load_or_make(path).map_err(|e| format!("the release key: {e}"))?;
    let mut lines = vec![format!("forge-server namespaces=\"git\" {}", k.public_line())];
    for r in crate::sshsig::retired(path) {
        lines.push(format!("forge-server namespaces=\"git\" {}", r.key));
    }
    Ok(lines.join("\n"))
}

// files: not in WASI
#[cfg(all(test, not(target_os = "wasi")))]
mod tests {
    use super::*;

    #[test]
    fn storage_counts_by_part_and_stamps_read_with_their_age() {
        let d = std::env::temp_dir().join(format!("forge-server-info-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        for (f, n) in [
            ("acme/a.fg", 10),
            (".git/objects/x", 7),
            (".forgecad/server/log/a.log", 5),
            (".forgecad/server/thumbs/t", 3),
            (".forgecad/server/staging/1/s", 2),
            (".forgecad/server/accounts.json", 4),
        ] {
            std::fs::create_dir_all(d.join(f).parent().unwrap()).unwrap();
            std::fs::write(d.join(f), vec![b'x'; n]).unwrap();
        }
        let s = storage(&d, false);
        let n = |j: &Json, k: &str| j.get(k).and_then(Json::num).unwrap();
        assert_eq!((n(&s, "documents"), n(&s, "history")), (10.0, 7.0));
        let srv = s.get("server").unwrap();
        assert_eq!(
            [
                n(srv, "total"),
                n(srv, "logs"),
                n(srv, "thumbs"),
                n(srv, "staging"),
                n(srv, "other")
            ],
            [14.0, 5.0, 3.0, 2.0, 4.0]
        );
        assert_eq!(s.get("free"), Some(&Json::Null));
        let b = backups(&d.join(".forgecad/server"));
        assert_eq!(b.get("last"), Some(&Json::Null));
        let t = crate::util::now_s() - 60;
        std::fs::write(
            d.join(".forgecad/server/backup-last.json"),
            format!("{{\"time\":{t},\"ok\":true,\"size\":123}}\n"),
        )
        .unwrap();
        let b = backups(&d.join(".forgecad/server"));
        let last = b.get("last").unwrap();
        assert_eq!(last.get("ok"), Some(&Json::Bool(true)));
        assert!(n(last, "age") >= 60.0);
        let _ = std::fs::remove_dir_all(&d);
    }
}
