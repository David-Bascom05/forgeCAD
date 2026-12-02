//! The git writer (DESIGN.md §5): the op seq is the live history; git gets a commit only for a
//! **named version** (a forge-history save + version tag) or an **idle checkpoint** (a save),
//! never per op. The project folder stays a plain folder with git, clonable and openable offline
//! with today's code.

use forge_git::object::Sig;
use forge_history::{History, Saved};
use std::path::Path;

fn sig(author: &str) -> Sig {
    Sig {
        name: author.into(),
        // no one's real address: the account name at a reserved domain
        email: format!("{author}@forgecad.invalid"),
        time: forge_history::now(),
        tz: 0,
    }
}

/// The served folder's history, turned on if it is not yet (a release needs one).
pub fn ensure(root: &Path) -> Result<(), String> {
    let mut h = history(root)?;
    // the server is the history's git identity (a release's tagger), set once in its own config
    let config = h.repo.common.join("config");
    if !std::fs::read_to_string(&config)
        .unwrap_or_default()
        .contains("[user]")
    {
        h.set_identity(TAGGER.0, TAGGER.1).map_err(|e| format!("{e:?}"))?;
    }
    Ok(())
}

/// The server's git identity in its history (a release's tagger).
pub const TAGGER: (&str, &str) = ("forge-server", "forge-server@forgecad.invalid");

/// A release's tag, re-signed by the server (research/hosted/DESIGN.md §17.10, Q10): the tag
/// forge-lang's release wrote, with the releasing account as a trailer, signed with `sign` (an
/// SSH signature `git verify-tag` checks), put in its place only if it is still the one written.
pub fn sign_release(
    root: &Path,
    tag: &str,
    releaser: &str,
    sign: &dyn Fn(&[u8]) -> String,
) -> Result<(), String> {
    use forge_git::object::Kind;
    use forge_git::refs::Expect;
    let h = history(root)?;
    let full = format!("refs/tags/{tag}");
    let e = |e: forge_git::Error| format!("{e:?}");
    let old = h
        .repo
        .refs
        .resolve(&full)
        .map_err(e)?
        .ok_or("the release tag is gone")?;
    let mut t = h
        .repo
        .read_tag(&old)
        .map_err(e)?
        .ok_or("the release ref is not a tag")?;
    if !t.message.ends_with('\n') {
        t.message.push('\n');
    }
    t.message.push_str(&format!("ForgeCAD-Releaser: {releaser}\n"));
    let mut data = t.write();
    data.extend_from_slice(sign(&data).as_bytes());
    let id = h.repo.odb.write(Kind::Tag, &data).map_err(e)?;
    let who = t.tagger.clone().ok_or("the release tag has no tagger")?;
    h.repo
        .refs
        .update(&full, id, Expect::Is(old), &who, "release: signed by the server")
        .map_err(e)
}

fn history(root: &Path) -> Result<History, String> {
    match History::open(&root.join(".")) {
        Some(h) if h.work().canonicalize().ok() == root.canonicalize().ok() => Ok(h),
        _ => History::turn_on(root).map_err(|e| format!("{e:?}")),
    }
}

fn save(h: &History, path: &Path, summary: &str, who: &Sig) -> Result<(), String> {
    match h
        .save_as(path, &[], summary, None, who)
        .map_err(|e| format!("{e:?}"))?
    {
        Saved::New(_) | Saved::Unchanged => Ok(()),
        Saved::Paused(p) => Err(format!("paused: {p:?}")),
    }
}

/// The head as named version `name`: a save, then forge-history's version tag. Returns the
/// commit's id.
/// `path` already holds the head (the caller wrote it, and its mark).
pub fn version(
    root: &Path,
    doc: &str,
    path: &Path,
    name: &str,
    author: &str,
    seq: u64,
) -> Result<String, String> {
    let h = history(root)?;
    let who = sig(author);
    save(&h, path, &format!("{name} (seq {seq})"), &who)?;
    let v = h
        .create_version_as(doc, name, &format!("ForgeCAD-Seq: {seq}"), None, &who)
        .map_err(|e| format!("{e:?}"))?;
    Ok(v.save.hex())
}

/// The head saved after an idle period (no version tag).
pub fn checkpoint(root: &Path, path: &Path, seq: u64) -> Result<(), String> {
    let h = history(root)?;
    save(
        &h,
        path,
        &format!("checkpoint at seq {seq}"),
        &sig("forge-server"),
    )
}
