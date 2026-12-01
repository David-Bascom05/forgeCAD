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
//!   GET  /api/files                              → {files: [{path, role}]} (every .fg the account sees)
//!   GET  /api/files?dir=D                        → {dir, entries: [..], truncated} (D's children the
//!                                                account sees: see [`list_dir`])
//!   PUT  /api/thumbs?path=P&hash=H               a PNG body (image/png, at most [`MAX_THUMB`]), an
//!                                                editor of P → {hash}
//!   GET  /api/thumbs?path=P[&doc=ASM]            the PNG (ETag: its hash), to whoever sees P (or
//!                                                sees ASM, which places P: geometry only)
//!   POST /api/files/plan {op, ..}                → the plan as its preview (see [`crate::files`]);
//!                                                op "check" {files: [{path, size}]} → each one's
//!                                                refusal or null, before any byte is sent
//!   POST /api/files/apply {plan}                 the plan applied, all or nothing, after the
//!                                                editor, restriction and open-document checks
//!   POST /api/files/upload?path=P&offset=N       raw bytes (at most 1 MiB) appended to the caller's
//!                                                staged P → {path, have}; DELETE drops it
//!   POST /api/invites {name, role?, teams?: [NAME], grants?: [{scope, role}], days?}
//!                                                → {id, name, role, teams, grants, by, created,
//!                                                expires, code, link} (an admin; see invites.rs:
//!                                                the code is shown once, expires is unix seconds)
//!   GET  /api/invites                            → {invites: [{id, name, role, teams, grants, by,
//!                                                created, expires}]} (pending; never a code)
//!   POST /api/invites/ID/revoke                  → {} (the code dies)
//!   POST /api/invites/accept {code, password}    → {name, role} (no sign-in: the account made, with
//!                                                the invite's teams and grants; the code dies)
//!   GET  /api/server                             → {version, kernel, storage, backups, tls,
//!                                                release_key, web} (a site owner or admin; see
//!                                                server_info.rs)
//!   POST /api/server/release-key/rotate          → {fingerprint, key, created, retired, was} (a site
//!                                                owner or admin: a new key, the old one retired)
//!   GET  /api/project-settings?root=NAME         → {root, file, exists, units: {length, angle},
//!                                                release} (a role at NAME; project.rs)
//!   PUT  /api/project-settings?root=NAME {units?: {length?, angle?}, release?}
//!                                                → the same and {changed: [..]} (editor at NAME;
//!                                                release: admin at NAME)
//!   GET  /api/release-key                        → {key, allowed_signers, retired} (allowed_signers:
//!                                                the current key's line, then every retired one's)
//! Passkeys need an `--origin` (https, or http://localhost in development): the RP id is its host.

use crate::accounts::{AuthError, Passkey, Principal, SESSION_SECS, SiteRole};
use crate::util::unb64url;
use crate::webauthn;
use forge_agent::json::Json;
use std::io::Read;
use std::net::TcpStream;

pub const MAX_BODY: usize = 64 << 10;
/// A thumbnail's largest PNG (research/hosted/HOME.md §3.3).
pub const MAX_THUMB: usize = 256 << 10;
/// The most entries one folder's listing returns (`truncated` says when there were more).
pub const MAX_LIST: usize = 5000;
/// The most files and folders one listing looks at to tell whether a folder holds anything the
/// caller sees (past it, a folder not yet shown to hold one is left out: `truncated`).
pub const MAX_WALK: usize = 200_000;
const PNG: &[u8] = b"\x89PNG\r\n\x1a\n";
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
    /// Who has which document open, and who last changed it (the listing's `here` and `by`).
    pub live: Option<&'a crate::live::Live>,
    /// The server runs behind a reverse proxy (`--proxy`).
    pub proxy: bool,
    /// This request came from that proxy (the peer is on this machine): its X-Forwarded headers
    /// are believed.
    pub trusted_proxy: bool,
    /// The app's web build served at `/console/`, if any.
    pub web: Option<&'a std::path::Path>,
    /// Where the backup and restore-drill stamps are read from.
    pub backup_stamps: std::path::PathBuf,
    /// The documents are in Postgres (not on this disk).
    pub database: bool,
}

/// An audit record, if sharing is on (a failure to write one is logged, never silent).
fn audit(api: &Api, actor: &str, action: &str, target: &str, detail: &str) {
    if let Some(s) = api.sharing
        && let Err(e) = s.audit(actor, action, target, detail)
    {
        eprintln!("forge-server: audit: {}", e.text());
    }
}

/// A refusal of invites.rs, server_info.rs or project.rs as a reply.
fn refused((code, why): (u16, String)) -> Reply {
    err(code, &why)
}

/// The address an invite's link is made from: the first `--origin`, else this request's Host
/// (https behind the proxy or for a name off this machine, http on loopback).
fn link_base(api: &Api, q: &forge_ws::Request) -> Option<String> {
    if let Some(o) = api.origins.first() {
        return Some(o.clone());
    }
    let host = q.header("host").filter(|h| {
        !h.is_empty()
            && h.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b".-:[]".contains(&b))
    })?;
    let bare = host.rsplit_once(':').map_or(host, |(h, p)| {
        if p.bytes().all(|b| b.is_ascii_digit()) {
            h
        } else {
            host
        }
    });
    let local = matches!(bare, "localhost" | "127.0.0.1" | "[::1]");
    Some(format!(
        "{}://{host}",
        if local && !api.proxy { "http" } else { "https" }
    ))
}

/// `p` is a site owner or admin, else the refusal.
fn site_admin(p: &Principal) -> Result<(), Reply> {
    if p.role >= SiteRole::Admin {
        Ok(())
    } else {
        Err(err(
            403,
            "Only an owner or admin of this server sees its settings.",
        ))
    }
}

/// `p`'s role at a project folder for its settings: as everywhere, and with sharing off (every
/// account an editor) a site owner or admin is its admin.
fn project_role(api: &Api, p: &Principal, name: &str) -> Option<crate::sharing::Role> {
    match api.sharing {
        None if p.role >= SiteRole::Admin => Some(crate::sharing::Role::Admin),
        _ => role_of(api, p, name),
    }
}

fn release_key_path(api: &Api) -> std::path::PathBuf {
    api.root.join(".forgecad/server/release-key")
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

/// `p`'s role on `path` (any path: a file or a folder), None: it does not see it. With sharing
/// off, every signed-in account edits everything (phase 1's rule).
fn role_of(api: &Api, p: &Principal, path: &str) -> Option<crate::sharing::Role> {
    match api.sharing {
        Some(sh) => sh.role(p, path),
        None => Some(crate::sharing::Role::Editor),
    }
}

/// `part`, if the assembly `asm` places it (its path as the assembly writes it): the part's file.
fn places(api: &Api, asm: &str, part: &str) -> Result<std::path::PathBuf, Reply> {
    let asm_path = crate::fsx::canonical_doc(api.root, asm).map_err(|why| err(404, why))?;
    let part_path = crate::fsx::canonical_doc(api.root, part).map_err(|why| err(404, why))?;
    let asm_text = std::fs::read_to_string(&asm_path).map_err(|_| err(404, "no such assembly"))?;
    let rel = relative(asm_path.parent().unwrap_or(api.root), &part_path);
    if !asm_text.contains(&format!("\"{rel}\"")) {
        return Err(err(403, "this assembly does not place that part"));
    }
    Ok(part_path)
}

/// Where `path`'s thumbnail is kept: one file per path under the server's own folder, named by
/// the path's SHA-256 (never by the path itself: nothing in it can climb out), holding the hash
/// line and then the PNG, written whole by a rename.
fn thumb_file(root: &std::path::Path, path: &str) -> std::path::PathBuf {
    root.join(".forgecad/server/thumbs").join(format!(
        "{}.thumb",
        crate::util::hex(&crate::util::sha256(path.as_bytes()))
    ))
}

/// `path`'s stored thumbnail: (its hash, the PNG).
fn read_thumb(root: &std::path::Path, path: &str) -> Option<(String, Vec<u8>)> {
    let b = std::fs::read(thumb_file(root, path)).ok()?;
    let nl = b.iter().position(|&c| c == b'\n')?;
    Some((String::from_utf8(b[..nl].to_vec()).ok()?, b[nl + 1..].to_vec()))
}

/// Only the hash of `path`'s stored thumbnail (the listing reads no PNG).
fn thumb_hash(root: &std::path::Path, path: &str) -> Option<String> {
    use std::io::Read as _;
    let mut f = std::fs::File::open(thumb_file(root, path)).ok()?;
    let mut head = [0u8; 160];
    let n = f.read(&mut head).ok()?;
    let nl = head[..n].iter().position(|&c| c == b'\n')?;
    String::from_utf8(head[..nl].to_vec()).ok()
}

/// A document kind's stable id (the app's key for its icon; `word` is what a person reads).
pub fn kind_id(k: forge_lang::doc_kind::DocKind) -> &'static str {
    use forge_lang::doc_kind::DocKind as K;
    match k {
        K::Part => "part",
        K::SheetMetal => "sheet_metal",
        K::Assembly => "assembly",
        K::Drawing => "drawing",
        K::Schematic => "schematic",
        K::SymbolLibrary => "symbol_library",
        K::Pcb => "pcb",
        K::FootprintLibrary => "footprint_library",
        K::Urdf => "urdf",
        K::Structural => "structural",
        K::Machining => "machining",
        K::Dwg => "dwg",
        K::Dxf => "dxf",
        K::Step => "step",
        K::Mesh => "mesh",
        K::Other => "file",
    }
}

/// A folder entry the listing may show: a plain file or folder (no link, no second name for a
/// file elsewhere), with a name a path can address (no dot names: `.forgecad`, `.git`).
fn listable(name: &str, meta: &std::fs::Metadata) -> bool {
    if !crate::fsx::name_ok(name) || meta.file_type().is_symlink() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if meta.is_file() && meta.nlink() != 1 {
            return false;
        }
    }
    meta.is_file() || meta.is_dir()
}

fn join_rel(dir: &str, name: &str) -> String {
    if dir.is_empty() {
        name.to_string()
    } else {
        format!("{dir}/{name}")
    }
}

/// The children of folder `dir` (`""`: the top) that `p` sees, for Home (research/hosted/HOME.md
/// §3.2, §3.5): a file with a role on it, a folder with a role on it or on some path under it
/// (research/hosted/lean/Grants.lean, `listing_sound`). Folders first, then by name; at most
/// [`MAX_LIST`]. Each entry:
///
/// `{name, path, is_dir, kind, kind_word, role, size, modified, by?, restricted_at, shared, here,
/// thumb}`: `kind` a stable id ("folder", "part", "assembly", .. [`kind_id`]), `kind_word` what a
/// person reads; `role` the caller's (null on a folder seen only for what is inside); `size` bytes
/// (null on a folder); `modified` unix seconds; `by` who last changed it (when the server saw it);
/// `restricted_at` the innermost restricted folder on its path; `shared` whether a grant that
/// reaches it names another account or a team; `here` the people with it (or, a folder, a
/// document under it the caller sees) open now; `thumb` the stored thumbnail's hash.
fn list_dir(api: &Api, p: &Principal, dir: &str) -> Result<Json, Reply> {
    let model = api.sharing.map(|sh| sh.model());
    let everything = model.is_none() || p.role >= SiteRole::Admin;
    let role = |path: &str| match &model {
        Some(m) => m.role(p, path),
        None => Some(crate::sharing::Role::Editor),
    };
    let mut walked = 0usize;
    let mut walk_cut = false;
    // a folder is shown if the caller sees it or any path under it (fail closed past MAX_WALK)
    let mut folder_seen = |abs: &std::path::Path, rel: &str| -> bool {
        if everything || role(rel).is_some() {
            return true;
        }
        let mut stack = vec![(abs.to_path_buf(), rel.to_string())];
        while let Some((d, r)) = stack.pop() {
            let Ok(rd) = std::fs::read_dir(&d) else { continue };
            for e in rd.flatten() {
                walked += 1;
                if walked > MAX_WALK {
                    walk_cut = true;
                    return false;
                }
                let name = e.file_name().to_string_lossy().into_owned();
                let Ok(meta) = std::fs::symlink_metadata(e.path()) else {
                    continue;
                };
                if !listable(&name, &meta) {
                    continue;
                }
                let child = join_rel(&r, &name);
                if role(&child).is_some() {
                    return true;
                }
                if meta.is_dir() {
                    stack.push((e.path(), child));
                }
            }
        }
        false
    };
    // the folder itself: shown to the caller, else never said to exist
    let abs = crate::fsx::canonical_dir(api.root, dir).map_err(|_| err(404, "no such folder"))?;
    if !dir.is_empty() && !folder_seen(&abs, dir) {
        return Err(err(404, "no such folder"));
    }
    let rd = std::fs::read_dir(&abs).map_err(|_| err(404, "no such folder"))?;
    let mut kids: Vec<(String, std::fs::Metadata)> = vec![];
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if let Ok(meta) = std::fs::symlink_metadata(e.path())
            && listable(&name, &meta)
        {
            kids.push((name, meta));
        }
    }
    kids.sort_by(|a, b| b.1.is_dir().cmp(&a.1.is_dir()).then_with(|| a.0.cmp(&b.0)));
    let mut entries = vec![];
    let mut truncated = false;
    for (name, meta) in kids {
        let path = join_rel(dir, &name);
        let is_dir = meta.is_dir();
        let r = role(&path);
        let shown = if is_dir {
            folder_seen(&abs.join(&name), &path)
        } else {
            r.is_some()
        };
        if !shown {
            continue;
        }
        if entries.len() >= MAX_LIST {
            truncated = true;
            break;
        }
        let modified = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map_or(Json::Null, |d| (d.as_secs() as f64).into());
        let (kind, word, size) = if is_dir {
            ("folder", "Folder", Json::Null)
        } else {
            use std::io::Read as _;
            let mut head = Vec::with_capacity(4096);
            if let Ok(f) = std::fs::File::open(abs.join(&name)) {
                let _ = f.take(4096).read_to_end(&mut head);
            }
            let k = forge_lang::doc_kind::doc_kind_of(&path, &head);
            (kind_id(k), k.word(), (meta.len() as f64).into())
        };
        let here = api.live.map_or(0, |l| {
            if is_dir {
                l.here_under(&path, |d| role(d).is_some())
            } else {
                l.here(&path)
            }
        });
        let mut f = vec![
            ("name", Json::from(name.as_str())),
            ("path", path.as_str().into()),
            ("is_dir", is_dir.into()),
            ("kind", kind.into()),
            ("kind_word", word.into()),
            ("role", r.map_or(Json::Null, |r| r.word().into())),
            ("size", size),
            ("modified", modified),
            (
                "restricted_at",
                model
                    .as_ref()
                    .and_then(|m| m.fence(&path))
                    .map_or(Json::Null, Json::from),
            ),
            (
                "shared",
                model
                    .as_ref()
                    .is_some_and(|m| m.shared_beyond(p.account, &path))
                    .into(),
            ),
            ("here", (here as f64).into()),
            (
                "thumb",
                if is_dir {
                    Json::Null
                } else {
                    thumb_hash(api.root, &path).map_or(Json::Null, Json::from)
                },
            ),
        ];
        if let Some(by) = api.live.and_then(|l| l.by(&path)) {
            f.insert(8, ("by", by.into()));
        }
        entries.push(Json::obj(f));
    }
    Ok(Json::obj(vec![
        ("dir", dir.into()),
        // the caller's role on the folder itself (null: seen only for what is inside)
        ("role", role(dir).map_or(Json::Null, |r| r.word().into())),
        ("entries", Json::Arr(entries)),
        ("truncated", (truncated || walk_cut).into()),
    ]))
}

/// Why `p` may not change `path`, if not: in words, with what to do (a path it does not see is
/// "not there", never said to exist).
fn may_change(api: &Api, p: &Principal, path: &str) -> Result<(), Reply> {
    match role_of(api, p, path) {
        None => Err(err(404, &format!("{path} isn't there."))),
        Some(r) if r < crate::sharing::Role::Editor => Err(err(
            403,
            &format!(
                "You can't change {path}: you're a {} there. Ask an editor or an admin of it.",
                r.word()
            ),
        )),
        Some(_) => Ok(()),
    }
}

/// Every part of `path` a name the server keeps and lists (letters, digits, `-`, `_`, `.`).
fn names_ok(path: &str) -> Result<(), Reply> {
    match path.split('/').find(|n| !crate::fsx::name_ok(n)) {
        Some(n) => Err(err(
            400,
            &format!("{n:?} isn't a name this server keeps: use letters, digits, '-', '_' and '.'."),
        )),
        None => Ok(()),
    }
}

/// `POST /api/files/plan`: the preview (or, `check`, Import's pre-check).
fn files_plan(api: &Api, p: &Principal, body: &Json) -> Result<Reply, Reply> {
    use crate::files::{self as hf, Ask, Store};
    use forge_lang::files::Tree as _;
    if body.get("op").and_then(Json::str) == Some("check") {
        let none = |_: &str| None;
        let t = Store::new(api.root, &none);
        let mut total = hf::staged_total(api.root, p.account);
        let mut out = vec![];
        let files = match body.get("files") {
            Some(Json::Arr(v)) => v.clone(),
            _ => vec![],
        };
        for f in files {
            let path = f.get("path").and_then(Json::str).unwrap_or("").to_string();
            let size = f.get("size").and_then(Json::num).unwrap_or(0.0) as u64;
            total += size;
            let name = path.rsplit('/').next().unwrap_or(&path).to_string();
            let folder = path.rsplit_once('/').map_or("", |x| x.0);
            let why = if forge_lang::files::norm(&path).is_none()
                || hf::dotted(&path)
                || names_ok(&path).is_err()
            {
                Some(format!("{name} isn't a name a file can have here."))
            } else if let Err(r) = may_change(api, p, &path) {
                let w = r.body.get("error").and_then(Json::str).unwrap_or("").to_string();
                Some(match role_of(api, p, folder) {
                    Some(role) if role < crate::sharing::Role::Editor => format!(
                        "You can't add files to {}: you're a {}.",
                        if folder.is_empty() { "the top" } else { folder },
                        role.word()
                    ),
                    _ => w,
                })
            } else if t.kind(&path).is_some() {
                Some(format!("{name}: a file of that name is already here."))
            } else if size > hf::FILE_MAX {
                Some(format!(
                    "{name} is past the {} MB a file may be.",
                    hf::FILE_MAX >> 20
                ))
            } else if total > hf::TOTAL_MAX {
                Some(format!(
                    "{name} would take this import past the {} GB an import may be.",
                    hf::TOTAL_MAX >> 30
                ))
            } else {
                None
            };
            out.push(Json::obj(vec![
                ("path", path.into()),
                ("refused", why.map_or(Json::Null, Json::from)),
            ]));
        }
        return Ok(ok(Json::obj(vec![("files", Json::Arr(out))])));
    }
    let ask = Ask::from_json(body).map_err(|w| err(400, &w))?;
    let none = |_: &str| None;
    let t = Store::new(api.root, &none);
    let plan = hf::plan(&t, api.root, p.account, &ask).map_err(|e| {
        let (c, w) = hf::worded(&e);
        err(c, &w)
    })?;
    // a name the listing could not show is never made
    for path in crate::files::changed(&plan) {
        names_ok(&path)?;
    }
    // never a preview of what the caller does not see
    for path in plan.touched() {
        if role_of(api, p, &path).is_none() {
            return Err(err(404, &format!("{path} isn't there.")));
        }
    }
    Ok(ok(hf::preview(&ask, &plan)))
}

/// `POST /api/files/apply {plan}`: planned again, checked, applied, audited.
fn files_apply(api: &Api, p: &Principal, body: &Json) -> Result<Reply, Reply> {
    use crate::files::{self as hf, Ask, Store};
    let pj = body.get("plan").ok_or_else(|| err(400, "send {plan}"))?;
    let ask = Ask::from_json(pj).map_err(|w| err(400, &w))?;
    let want = pj.get("digest").and_then(Json::str).unwrap_or("");
    let none = |_: &str| None;
    let plan = hf::plan(&Store::new(api.root, &none), api.root, p.account, &ask).map_err(|e| {
        let (c, w) = hf::worded(&e);
        err(c, &w)
    })?;
    if hf::digest(&plan) != want {
        return Err(err(
            409,
            "The files changed since this was planned. Look at it again and retry.",
        ));
    }
    let touched = plan.touched();
    // what it changes needs an editor (and no one with it open); what it only reads (a copy's
    // source) needs to be seen
    let changed = hf::changed(&plan);
    for path in &touched {
        if changed.contains(path) {
            may_change(api, p, path)?;
        } else if role_of(api, p, path).is_none() {
            return Err(err(404, &format!("{path} isn't there.")));
        }
    }
    if let Some(live) = api.live {
        for path in &changed {
            let people: Vec<String> = live
                .people_at(path)
                .into_iter()
                .filter(|n| *n != p.name)
                .collect();
            if let Some(w) = hf::open_refusal(&people, path) {
                return Err(err(409, &w));
            }
        }
    }
    let guard = |path: &str| -> Option<String> {
        may_change(api, p, path).err().map(|r| {
            r.body
                .get("error")
                .and_then(Json::str)
                .unwrap_or("refused")
                .to_string()
        })
    };
    let mut store = Store::new(api.root, &guard);
    forge_lang::files::apply(&mut store, &plan).map_err(|e| {
        let (c, w) = hf::worded(&e);
        err(c, &w)
    })?;
    if let Ask::Write(ps) = &ask {
        for path in ps {
            let _ = std::fs::remove_file(hf::staged(api.root, p.account, path));
        }
    }
    let what = match &ask {
        Ask::NewFolder(_) => "files-new-folder",
        Ask::Copy(..) => "files-copy",
        Ask::Remove(_) => "files-remove",
        Ask::Write(_) => "files-write",
    };
    audit(
        api,
        &p.name,
        what,
        touched.first().map_or("", String::as_str),
        &touched.join(", "),
    );
    Ok(ok(Json::obj(vec![
        ("done", true.into()),
        (
            "touched",
            Json::Arr(touched.iter().map(|t| t.as_str().into()).collect()),
        ),
    ])))
}

/// `POST /api/files/upload?path=&offset=`: a chunk of an import, staged for the caller.
fn files_upload(api: &Api, p: &Principal, q: &forge_ws::Request, buf: &[u8]) -> Result<Reply, Reply> {
    use crate::files as hf;
    use forge_lang::files::Tree as _;
    use std::io::Write as _;
    hf::sweep(api.root);
    let path = q.query_text("path").unwrap_or_default();
    let offset: u64 = q
        .query("offset")
        .and_then(|o| o.parse().ok())
        .ok_or_else(|| err(400, "offset is a number of bytes"))?;
    if forge_lang::files::norm(&path).is_none() || hf::dotted(&path) {
        return Err(err(400, &format!("{path:?} isn't a name a file can have here.")));
    }
    names_ok(&path)?;
    may_change(api, p, &path)?;
    let none = |_: &str| None;
    if hf::Store::new(api.root, &none).kind(&path).is_some() {
        return Err(err(409, &format!("{path}: a file of that name is already here.")));
    }
    let at = hf::staged(api.root, p.account, &path);
    let have = std::fs::metadata(&at).map_or(0, |m| m.len());
    if have != offset {
        return Err(Reply {
            body: Json::obj(vec![
                (
                    "error",
                    format!("{path}: the server has {have} bytes of it, not {offset}. Send from {have}.")
                        .into(),
                ),
                ("have", (have as f64).into()),
            ]),
            ..err(409, "")
        });
    }
    if offset + buf.len() as u64 > hf::FILE_MAX {
        return Err(err(
            413,
            &format!("{path} is past the {} MB a file may be.", hf::FILE_MAX >> 20),
        ));
    }
    if hf::staged_total(api.root, p.account) + buf.len() as u64 > hf::TOTAL_MAX {
        return Err(err(
            413,
            &format!(
                "This import is past the {} GB an import may be.",
                hf::TOTAL_MAX >> 30
            ),
        ));
    }
    if let Some(d) = at.parent() {
        std::fs::create_dir_all(d).map_err(|e| err(500, &format!("staging: {e}")))?;
    }
    let mut f = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&at)
        .map_err(|e| err(500, &format!("staging: {e}")))?;
    f.write_all(buf).map_err(|e| err(500, &format!("staging: {e}")))?;
    Ok(ok(Json::obj(vec![
        ("path", path.into()),
        ("have", ((have + buf.len() as u64) as f64).into()),
    ])))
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
    /// Not JSON, sent instead of `body`.
    raw: Option<Box<Raw>>,
}

/// A reply that is not JSON (a thumbnail).
struct Raw {
    content_type: &'static str,
    bytes: Vec<u8>,
    headers: Vec<(&'static str, String)>,
}

fn ok(body: Json) -> Reply {
    Reply {
        code: 200,
        body,
        cookie: None,
        raw: None,
    }
}

fn err(code: u16, why: &str) -> Reply {
    Reply {
        code,
        body: Json::obj(vec![("error", why.into())]),
        cookie: None,
        raw: None,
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
    // a page of an origin the server was told to trust (`--origin`, the app served apart from
    // it): its fetches may carry the session cookie and read the answer (CORS). Anyone else's
    // get no such headers, so a browser keeps the answer from them.
    let mut headers: Vec<(&str, String)> = vec![];
    if let Some(o) = q
        .header("origin")
        .filter(|o| api.origins.iter().any(|x| x.eq_ignore_ascii_case(o)))
    {
        headers.push(("Access-Control-Allow-Origin", o.to_string()));
        headers.push(("Access-Control-Allow-Credentials", "true".into()));
        headers.push(("Vary", "Origin".into()));
        if q.method == "OPTIONS" {
            headers.push(("Access-Control-Allow-Methods", "GET, POST, PUT, DELETE".into()));
            headers.push((
                "Access-Control-Allow-Headers",
                "Content-Type, Authorization".into(),
            ));
            headers.push(("Access-Control-Max-Age", "600".into()));
            let _ = forge_ws::respond(&mut w, 204, "text/plain", &headers, b"");
            return;
        }
    }
    let reply = handle(&mut r, &q, api);
    if let Some(c) = reply.cookie {
        headers.push(("Set-Cookie", c));
    }
    if let Some(raw) = reply.raw {
        headers.extend(raw.headers);
        let _ = forge_ws::respond(&mut w, reply.code, raw.content_type, &headers, &raw.bytes);
        return;
    }
    let body = forge_sync::wire::write(&reply.body);
    let _ = forge_ws::respond(&mut w, reply.code, "application/json", &headers, body.as_bytes());
}

fn handle(r: &mut std::io::BufReader<TcpStream>, q: &forge_ws::Request, api: &Api) -> Reply {
    if q.version != "HTTP/1.1" {
        return err(400, "HTTP/1.1 only");
    }
    // a thumbnail's upload is a PNG, not JSON (and larger); an import's chunk is raw bytes
    let upload = q.method == "POST" && q.path == "/api/files/upload";
    let png = q.method == "PUT" && q.path == "/api/thumbs" || upload;
    let cap = if upload {
        crate::files::CHUNK_MAX
    } else if png {
        MAX_THUMB
    } else {
        MAX_BODY
    };
    // the body, bounded
    let len: usize = match q.header("content-length").map(str::parse) {
        None => 0,
        Some(Ok(n)) if n <= cap => n,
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
    let body = if len == 0 || png {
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
                    "limits",
                    Json::obj(vec![
                        ("file", (crate::files::FILE_MAX as f64).into()),
                        ("import", (crate::files::TOTAL_MAX as f64).into()),
                        ("chunk", (crate::files::CHUNK_MAX as f64).into()),
                    ]),
                ),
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
        ("POST", ["accounts", name, "role"]) => {
            let p = who()?;
            let role = SiteRole::parse(&s("role").unwrap_or_default())
                .ok_or_else(|| err(400, "role is member, admin or owner"))?;
            let a = api.accounts.set_role(&p, name, role).map_err(auth_err)?;
            audit(api, &p.name, "account-role", &a.name, a.role.word());
            Ok(ok(Json::obj(vec![
                ("name", a.name.as_str().into()),
                ("role", a.role.word().into()),
            ])))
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
        ("POST", ["files", "plan"]) => files_plan(api, &who()?, &body),
        ("POST", ["files", "apply"]) => files_apply(api, &who()?, &body),
        ("POST", ["files", "upload"]) => files_upload(api, &who()?, q, &buf),
        ("DELETE", ["files", "upload"]) => {
            let p = who()?;
            let path = q.query_text("path").unwrap_or_default();
            let _ = std::fs::remove_file(crate::files::staged(api.root, p.account, &path));
            Ok(ok(Json::obj(vec![("path", path.into())])))
        }
        ("GET", ["files"]) if q.query("dir").is_some() => {
            let p = who()?;
            let dir = q.query_text("dir").ok_or_else(|| err(400, "dir is not a path"))?;
            list_dir(api, &p, dir.trim_matches('/')).map(ok)
        }
        ("PUT", ["thumbs"]) => {
            let p = who()?;
            let path = q.query_text("path").unwrap_or_default();
            let hash = q.query_text("hash").unwrap_or_default();
            if hash.is_empty()
                || hash.len() > 128
                || !hash
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b))
            {
                return Err(err(400, "hash is 1-128 letters, digits, _ and -"));
            }
            // never says whether a file it does not show exists
            let role = role_of(api, &p, &path).ok_or_else(|| err(404, "no such file"))?;
            crate::fsx::canonical_file(api.root, &path).map_err(|_| err(404, "no such file"))?;
            if role < crate::sharing::Role::Editor {
                return Err(err(403, "only an editor stores a thumbnail"));
            }
            if !q.header("content-type").is_some_and(|c| {
                c.split(';')
                    .next()
                    .is_some_and(|t| t.trim().eq_ignore_ascii_case("image/png"))
            }) {
                return Err(err(415, "a thumbnail is a PNG (Content-Type: image/png)"));
            }
            if !buf.starts_with(PNG) {
                return Err(err(400, "that is not a PNG"));
            }
            let mut file = Vec::with_capacity(hash.len() + 1 + buf.len());
            file.extend_from_slice(hash.as_bytes());
            file.push(b'\n');
            file.extend_from_slice(&buf);
            let at = thumb_file(api.root, &path);
            if let Some(d) = at.parent() {
                std::fs::create_dir_all(d).map_err(|e| err(500, &format!("thumbnails: {e}")))?;
            }
            crate::fsx::put(&at, &file).map_err(|e| err(500, &format!("thumbnails: {e}")))?;
            Ok(ok(Json::obj(vec![("hash", hash.into())])))
        }
        ("GET", ["thumbs"]) => {
            let p = who()?;
            let path = q.query_text("path").unwrap_or_default();
            let sees = role_of(api, &p, &path).is_some()
                || q.query_text("doc")
                    .is_some_and(|asm| role_of(api, &p, &asm).is_some() && places(api, &asm, &path).is_ok());
            if !sees || crate::fsx::canonical_file(api.root, &path).is_err() {
                return Err(err(404, "no thumbnail"));
            }
            let (hash, png) = read_thumb(api.root, &path).ok_or_else(|| err(404, "no thumbnail"))?;
            Ok(Reply {
                raw: Some(Box::new(Raw {
                    content_type: "image/png",
                    bytes: png,
                    headers: vec![("ETag", format!("\"{hash}\""))],
                })),
                ..ok(Json::Null)
            })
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
            // the lines for git's allowed-signers file: `git verify-tag` checks a release with
            // them (a release signed before a rotation, with its retired key's line)
            who()?;
            let path = release_key_path(api);
            let k = crate::sshsig::ReleaseKey::load_or_make(&path)
                .map_err(|e| err(500, &format!("the release key: {e}")))?;
            let signers = crate::server_info::allowed_signers(&path).map_err(|e| err(500, &e))?;
            Ok(ok(Json::obj(vec![
                ("key", k.public_line().into()),
                ("allowed_signers", signers.into()),
                ("retired", crate::server_info::retired_json(&path)),
            ])))
        }
        ("POST", ["invites", "accept"]) => {
            let a = crate::invites::accept(
                api.accounts,
                api.sharing,
                &s("code").unwrap_or_default(),
                &s("password").unwrap_or_default(),
            )
            .map_err(refused)?;
            Ok(ok(Json::obj(vec![
                ("name", a.name.as_str().into()),
                ("role", a.role.word().into()),
            ])))
        }
        ("POST", ["invites"]) => {
            let p = who()?;
            let ask = crate::invites::Ask::from_json(&body).map_err(refused)?;
            let (j, gives) =
                crate::invites::create(api.accounts, api.sharing, &p, &ask, link_base(api, q).as_deref())
                    .map_err(refused)?;
            let expires = j.get("expires").and_then(Json::num).unwrap_or(0.0);
            audit(
                api,
                &p.name,
                "invite-add",
                &ask.name,
                &format!("{gives}; expires {expires}"),
            );
            Ok(ok(j))
        }
        ("GET", ["invites"]) => {
            let p = who()?;
            crate::invites::list(api.accounts, api.sharing, &p)
                .map(ok)
                .map_err(refused)
        }
        ("POST", ["invites", id, "revoke"]) => {
            let p = who()?;
            let id: u64 = id.parse().map_err(|_| err(400, "an invite id is a number"))?;
            let name = crate::invites::revoke(api.accounts, api.sharing, &p, id).map_err(refused)?;
            audit(api, &p.name, "invite-revoke", &name, &id.to_string());
            Ok(ok(Json::obj(vec![])))
        }
        ("GET", ["server"]) => {
            let p = who()?;
            site_admin(&p)?;
            let key = crate::server_info::release_key(&release_key_path(api)).map_err(|e| err(500, &e))?;
            Ok(ok(Json::obj(vec![
                ("version", version().into()),
                ("kernel", forge_sync::KERNEL.into()),
                ("storage", crate::server_info::storage(api.root, api.database)),
                ("backups", crate::server_info::backups(&api.backup_stamps)),
                (
                    "tls",
                    crate::server_info::tls(api.proxy, api.trusted_proxy, q, api.origins),
                ),
                ("release_key", key),
                (
                    "web",
                    Json::obj(vec![
                        ("served", api.web.is_some().into()),
                        (
                            "dir",
                            api.web
                                .map_or(Json::Null, |d| d.to_string_lossy().as_ref().into()),
                        ),
                    ]),
                ),
            ])))
        }
        ("POST", ["server", "release-key", "rotate"]) => {
            let p = who()?;
            site_admin(&p)?;
            let path = release_key_path(api);
            let (was, k) = crate::sshsig::rotate(&path)
                .map_err(|e| err(500, &format!("the release key was not rotated: {e}")))?;
            audit(
                api,
                &p.name,
                "release-key-rotate",
                &k.fingerprint(),
                &format!("retired {was}"),
            );
            let mut j = crate::server_info::release_key(&path).map_err(|e| err(500, &e))?;
            if let Json::Obj(f) = &mut j {
                f.push(("was".into(), was.into()));
            }
            Ok(ok(j))
        }
        ("GET", ["project-settings"]) => {
            let p = who()?;
            let name = q.query_text("root").unwrap_or_default();
            let name = name.trim_matches('/');
            crate::project::get(api.root, name, project_role(api, &p, name))
                .map(ok)
                .map_err(refused)
        }
        ("PUT", ["project-settings"]) => {
            let p = who()?;
            let name = q.query_text("root").unwrap_or_default();
            let name = name.trim_matches('/');
            let (j, changed) =
                crate::project::put(api.root, name, project_role(api, &p, name), &body).map_err(refused)?;
            if !changed.is_empty() {
                audit(api, &p.name, "project-settings", name, &changed);
            }
            Ok(ok(j))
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
            let part_path = places(api, &asm, &part)?;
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
