//! A served project's settings (research/hosted/HOME.md §6.2): its `.forgecad/project.toml`
//! (forge-lang's `project_settings`, the same reader the app uses), read and written through the
//! API, and its release policy enforced on every release.
//!
//! A project is a top-level folder of the served root. Reading its settings needs a role at the
//! folder (viewer or above); changing the default units needs editor there; changing the release
//! policy needs admin there (an editor could otherwise lift "admins" and release anyway). A
//! document at the top of the root is in no project: anyone with editor releases it.

use crate::sharing::Role;
use forge_agent::json::Json;
use forge_lang::project_settings::{FILE, ProjectSettings, Release};
use std::path::{Path, PathBuf};

/// A refusal: the HTTP status and the sentence.
pub type Refusal = (u16, String);

/// The project a document (or folder) path is in: its first folder, None at the top.
pub fn project_of(path: &str) -> Option<&str> {
    path.split_once('/').map(|(p, _)| p).filter(|p| !p.is_empty())
}

/// The project folder `name` names (one folder name, a folder there), never through a link.
fn folder(root: &Path, name: &str) -> Result<PathBuf, Refusal> {
    if name.contains('/') || !crate::fsx::name_ok(name) {
        return Err((
            400,
            format!("{name:?} isn't a project: a project is a top-level folder."),
        ));
    }
    crate::fsx::canonical_dir(root, name).map_err(|_| (404, format!("{name} isn't there.")))
}

/// The settings file of the folder `dir`, if neither it nor its `.forgecad` is a link.
fn file(dir: &Path) -> Result<PathBuf, Refusal> {
    let refuse = || {
        (
            409,
            format!("{FILE} is a link here: the server reads and writes only plain files."),
        )
    };
    for p in [dir.join(".forgecad"), dir.join(FILE)] {
        if std::fs::symlink_metadata(&p).is_ok_and(|m| m.file_type().is_symlink()) {
            return Err(refuse());
        }
    }
    Ok(dir.join(FILE))
}

/// The settings as the API answers them.
pub fn to_json(name: &str, s: &ProjectSettings, exists: bool) -> Json {
    Json::obj(vec![
        ("root", name.into()),
        ("file", FILE.into()),
        ("exists", exists.into()),
        (
            "units",
            Json::obj(vec![
                ("length", s.length.as_str().into()),
                ("angle", s.angle.as_str().into()),
            ]),
        ),
        ("release", s.release.word().into()),
    ])
}

/// `GET /api/project-settings?root=NAME`, for a caller with `role` on the folder.
pub fn get(root: &Path, name: &str, role: Option<Role>) -> Result<Json, Refusal> {
    let dir = folder(root, name)?;
    if role.is_none() {
        return Err((404, format!("{name} isn't there.")));
    }
    let f = file(&dir)?;
    let s = ProjectSettings::read(&dir).map_err(|why| (409, format!("{name}: {why}")))?;
    Ok(to_json(name, &s, f.is_file()))
}

/// `PUT /api/project-settings?root=NAME {units?: {length?, angle?}, release?}`: the keys sent set,
/// checked, and the file written whole. Returns the answer and what changed (the audit's
/// detail), or nothing changed.
pub fn put(root: &Path, name: &str, role: Option<Role>, body: &Json) -> Result<(Json, String), Refusal> {
    let dir = folder(root, name)?;
    let role = role.ok_or_else(|| (404, format!("{name} isn't there.")))?;
    if role < Role::Editor {
        return Err((
            403,
            format!(
                "You can't change {name}'s settings: you're a {} there. Ask an editor or an admin of it.",
                role.word()
            ),
        ));
    }
    let f = file(&dir)?;
    let mut s = ProjectSettings::read(&dir).map_err(|why| (409, format!("{name}: {why}")))?;
    let before = s.clone();
    let mut asked: Vec<(&str, String)> = vec![];
    let text = |j: Option<&Json>, key: &str| -> Result<Option<String>, Refusal> {
        match j {
            None | Some(Json::Null) => Ok(None),
            Some(v) => v
                .str()
                .map(|t| Some(t.to_string()))
                .ok_or_else(|| (400, format!("{key} is a string"))),
        }
    };
    if let Some(u) = body.get("units").filter(|u| !matches!(u, Json::Null)) {
        if !matches!(u, Json::Obj(_)) {
            return Err((400, "units is {length?, angle?}".into()));
        }
        if let Some(l) = text(u.get("length"), "units.length")? {
            asked.push(("units.length", l));
        }
        if let Some(a) = text(u.get("angle"), "units.angle")? {
            asked.push(("units.angle", a));
        }
    }
    if let Some(r) = text(body.get("release"), "release")? {
        asked.push(("release", r));
    }
    if asked.is_empty() {
        return Err((400, "send {units?: {length?, angle?}, release?}".into()));
    }
    for (k, v) in &asked {
        s.set(k, v).map_err(|why| (400, why))?;
    }
    if s.release != before.release && role < Role::Admin {
        return Err((
            403,
            format!(
                "Only an admin of {name} changes who may release in it: you're an {} there.",
                role.word()
            ),
        ));
    }
    let mut changed = vec![];
    if s.length != before.length {
        changed.push(format!("units.length {}", s.length));
    }
    if s.angle != before.angle {
        changed.push(format!("units.angle {}", s.angle));
    }
    if s.release != before.release {
        changed.push(format!("release {}", s.release.word()));
    }
    if !changed.is_empty() || !f.is_file() {
        std::fs::create_dir_all(dir.join(".forgecad"))
            .and_then(|()| crate::fsx::put(&f, s.to_toml().as_bytes()))
            .map_err(|e| (500, format!("{name}: {FILE} was not written: {e}")))?;
    }
    let mut j = to_json(name, &s, true);
    if let Json::Obj(fs) = &mut j {
        fs.push((
            "changed".into(),
            Json::Arr(changed.iter().map(|c| c.as_str().into()).collect()),
        ));
    }
    Ok((j, changed.join(", ")))
}

/// Why a release of `doc` is refused by its project's policy, if it is: with `admins`, only an
/// admin of the document may release it. A settings file that cannot be read refuses (the policy
/// it may hold is never guessed).
pub fn release_refusal(root: &Path, doc: &str, admin: bool) -> Option<String> {
    let name = project_of(doc)?;
    let dir = root.join(name);
    if file(&dir).is_err() {
        return Some(format!(
            "{name}'s {FILE} is a link: the server can't tell who may release in it. Fix it first."
        ));
    }
    match ProjectSettings::read(&dir) {
        Err(why) => Some(format!(
            "{name}'s project settings can't be read ({why}), so who may release is unknown. Fix {FILE} first."
        )),
        Ok(s) if s.release == Release::Admins && !admin => {
            Some(format!("Releases in {name} are for its admins: ask one of them."))
        }
        Ok(_) => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_project_is_the_first_folder() {
        assert_eq!(project_of("pump/a.fg"), Some("pump"));
        assert_eq!(project_of("pump/x/a.fg"), Some("pump"));
        assert_eq!(project_of("a.fg"), None);
    }
}
