//! A project's own settings, `.forgecad/project.toml` (research/hosted/HOME.md §6.2): read by the
//! app (Home › Settings › Project, a new document's units) and by the hosted server (which keeps
//! a served project's copy and enforces its release policy). One reader, so both read the same.
//!
//! ```toml
//! release = "anyone-editor"   # or "admins": only an admin of the document may release it
//!
//! [units]
//! length = "mm"               # a new document's length unit: mm, cm, m, in or ft
//! angle = "deg"               # and its angle unit: deg or rad
//! ```
//!
//! Every key is optional; a missing one is its default (mm, deg, anyone with editor). Keys this
//! version does not know are kept as written when the file is written back.

use forge_vendor::toml::{self, Item, Table};

/// Where the file sits in a project folder.
pub const FILE: &str = ".forgecad/project.toml";

/// The angle units a new document can take.
pub const ANGLES: [&str; 2] = ["deg", "rad"];

/// Who may release a document of the project.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Release {
    /// Anyone with editor on the document (the default, as before the setting existed).
    #[default]
    AnyoneEditor,
    /// Only an admin of the document's scope.
    Admins,
}

impl Release {
    pub fn word(self) -> &'static str {
        match self {
            Release::AnyoneEditor => "anyone-editor",
            Release::Admins => "admins",
        }
    }

    pub fn parse(s: &str) -> Option<Release> {
        match s {
            "anyone-editor" => Some(Release::AnyoneEditor),
            "admins" => Some(Release::Admins),
            _ => None,
        }
    }
}

/// The settings, each with its default filled in.
#[derive(Clone, Debug, PartialEq)]
pub struct ProjectSettings {
    /// A new document's length unit (one of `forge_units::DOC_LENGTHS`).
    pub length: String,
    /// A new document's angle unit (one of [`ANGLES`]).
    pub angle: String,
    pub release: Release,
    /// The file as read (unknown keys kept on write).
    raw: Table,
}

impl Default for ProjectSettings {
    fn default() -> ProjectSettings {
        ProjectSettings {
            length: "mm".into(),
            angle: "deg".into(),
            release: Release::AnyoneEditor,
            raw: Table::default(),
        }
    }
}

fn length_ok(v: &str) -> Result<(), String> {
    if forge_units::DOC_LENGTHS.contains(&v) {
        Ok(())
    } else {
        Err(format!(
            "units.length is one of {} (not {v:?})",
            forge_units::DOC_LENGTHS.join(", ")
        ))
    }
}

fn angle_ok(v: &str) -> Result<(), String> {
    if ANGLES.contains(&v) {
        Ok(())
    } else {
        Err(format!("units.angle is deg or rad (not {v:?})"))
    }
}

fn release_ok(v: &str) -> Result<Release, String> {
    Release::parse(v).ok_or_else(|| format!("release is \"anyone-editor\" or \"admins\" (not {v:?})"))
}

impl ProjectSettings {
    /// The settings in `src` (the file's text), or why it is not one: a line that is not TOML, or
    /// a known key with a value it may not have, said in words.
    pub fn parse(src: &str) -> Result<ProjectSettings, String> {
        let t = toml::parse(src).map_err(|e| format!("project.toml line {}: {}", e.line, e.why))?;
        let mut s = ProjectSettings::default();
        let text = |i: &Item, key: &str| match i {
            Item::Str(v) => Ok(v.clone()),
            _ => Err(format!("{key} is a string")),
        };
        if let Some(r) = t.get("release") {
            s.release = release_ok(&text(r, "release")?)?;
        }
        match t.get("units") {
            None => {}
            Some(Item::Table(u)) => {
                if let Some(l) = u.get("length") {
                    let l = text(l, "units.length")?;
                    length_ok(&l)?;
                    s.length = l;
                }
                if let Some(a) = u.get("angle") {
                    let a = text(a, "units.angle")?;
                    angle_ok(&a)?;
                    s.angle = a;
                }
            }
            Some(_) => return Err("units is a table ([units])".into()),
        }
        s.raw = t;
        Ok(s)
    }

    /// The settings of the project folder `dir` (defaults when it has no file; an unreadable or
    /// bad file is an error, never silently the defaults).
    pub fn read(dir: &std::path::Path) -> Result<ProjectSettings, String> {
        match std::fs::read_to_string(dir.join(FILE)) {
            Ok(t) => ProjectSettings::parse(&t),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(ProjectSettings::default()),
            Err(e) => Err(format!("{FILE}: {e}")),
        }
    }

    /// One key set from its text, checked: `units.length`, `units.angle` or `release`.
    pub fn set(&mut self, key: &str, value: &str) -> Result<(), String> {
        match key {
            "units.length" => {
                length_ok(value)?;
                self.length = value.into();
            }
            "units.angle" => {
                angle_ok(value)?;
                self.angle = value.into();
            }
            "release" => self.release = release_ok(value)?,
            _ => {
                return Err(format!(
                    "{key:?} is not a project setting: units.length, units.angle or release"
                ));
            }
        }
        Ok(())
    }

    /// The file's text: the known keys as set, the unknown ones as read.
    pub fn to_toml(&self) -> String {
        let mut t = self.raw.clone();
        t.set("release", Item::Str(self.release.word().into()));
        let mut u = match t.get("units") {
            Some(Item::Table(u)) => u.clone(),
            _ => Table::default(),
        };
        u.set("length", Item::Str(self.length.clone()));
        u.set("angle", Item::Str(self.angle.clone()));
        t.set("units", Item::Table(u));
        toml::write(&t, &[])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_when_empty_or_missing() {
        let s = ProjectSettings::parse("").unwrap();
        assert_eq!((s.length.as_str(), s.angle.as_str()), ("mm", "deg"));
        assert_eq!(s.release, Release::AnyoneEditor);
        // (a folder with no file: files are not in WASI)
        #[cfg(not(target_os = "wasi"))]
        {
            let d = std::env::temp_dir().join(format!("fg-project-settings-{}", std::process::id()));
            assert_eq!(ProjectSettings::read(&d).unwrap(), ProjectSettings::default());
        }
    }

    #[test]
    fn reads_sets_and_writes_back_keeping_unknown_keys() {
        let src =
            "release = \"admins\"\nfuture = 3\n\n[units]\nlength = \"in\"\nangle = \"rad\"\nother = true\n";
        let mut s = ProjectSettings::parse(src).unwrap();
        assert_eq!(s.release, Release::Admins);
        assert_eq!((s.length.as_str(), s.angle.as_str()), ("in", "rad"));
        s.set("units.length", "cm").unwrap();
        s.set("release", "anyone-editor").unwrap();
        let again = ProjectSettings::parse(&s.to_toml()).unwrap();
        assert_eq!(again.length, "cm");
        assert_eq!(again.release, Release::AnyoneEditor);
        let text = again.to_toml();
        assert!(
            text.contains("future = 3") && text.contains("other = true"),
            "{text}"
        );
        assert!(text.starts_with("release = "), "{text}");
    }

    #[test]
    fn refuses_bad_values_in_words() {
        let e = ProjectSettings::parse("[units]\nlength = \"furlong\"\n").unwrap_err();
        assert!(e.contains("units.length") && e.contains("furlong"), "{e}");
        let e = ProjectSettings::parse("release = \"everyone\"\n").unwrap_err();
        assert!(e.contains("anyone-editor") && e.contains("admins"), "{e}");
        let e = ProjectSettings::parse("release = 1\n").unwrap_err();
        assert!(e.contains("string"), "{e}");
        let e = ProjectSettings::parse("units = \"mm\"\n").unwrap_err();
        assert!(e.contains("table"), "{e}");
        let e = ProjectSettings::parse("[units\n").unwrap_err();
        assert!(e.contains("line 1"), "{e}");
        let mut s = ProjectSettings::default();
        assert!(s.set("units.angle", "grad").is_err());
        assert!(
            s.set("colour", "red")
                .unwrap_err()
                .contains("not a project setting")
        );
        assert_eq!(s, ProjectSettings::default());
    }
}
