//! Other systems' part histories as Forge (`.fg`) parts. A file is read as data: nothing in it
//! runs. Each body becomes one Forge program that builds, or says why it could not.
//!
//! FreeCAD `.FCStd` is the first: each feature read as tools/find-parts/recreate/freecad.py reads
//! it, written as Forge statements (a sketch and the feature it makes), a blend's edges named by
//! Forge selections found on the part as built so far.

pub mod arrangement;
pub mod fcexpr;
pub mod fcstd;
/// Other systems' B-rep files (STEP, IGES, Parasolid, BREP) as a part beside the file: the one
/// importer the CLI and the app share.
pub mod model;
pub mod names;
/// A zipped project's members, their paths checked, for writing into a project.
pub mod project;
mod py;
/// The part a program builds, and the Forge selections that name its edges and faces (also for
/// tools/find-parts/recreate's importers, through forge-proof's `topo`).
pub mod state;
/// A STEP file's assembly as Forge part and assembly documents.
pub mod step_asm;
/// 3MF packages as one triangle mesh: a mesh for reference, not a B-rep.
pub mod threemf;
pub mod zip;

/// Why a body did not translate whole.
#[derive(Clone, Debug, PartialEq)]
pub enum Fail {
    /// A form Forge has no statement for, or this reader does not read.
    Unsupported(String),
    /// A reference this could not resolve against the part.
    Unresolved(String),
    /// The program so far did not build.
    Stop(String),
    /// Data this reader did not expect.
    Bug(String),
}

impl Fail {
    pub fn why(&self) -> &str {
        match self {
            Fail::Unsupported(s) | Fail::Unresolved(s) | Fail::Stop(s) | Fail::Bug(s) => s,
        }
    }
}

pub(crate) fn bug<T>(what: &str) -> Result<T, Fail> {
    Err(Fail::Bug(what.into()))
}

/// A Forge id and the object of the other system it was made from.
#[derive(Clone, Debug, PartialEq)]
pub struct Named {
    /// The id in the part file (`base_flange`, `sketch001`).
    pub forge: String,
    /// The object's own name in the file (`Pad001`), and the name its user sees (`BaseFlange`).
    pub name: String,
    pub label: String,
}

/// A param the part file writes as an expression of others, because the source file relates them.
#[derive(Clone, Debug, PartialEq)]
pub struct Link {
    /// The param (`pad.d`, or a shared one, `height`).
    pub param: String,
    /// Its value as the part file writes it (`height`, `di / 2 + 1`).
    pub forge: String,
    /// What the source says: `Pad.Length = Sketch.Constraints.height`.
    pub source: String,
}

/// One body's outcome.
#[derive(Clone, Debug, Default)]
pub struct Body {
    pub name: String,
    /// The name its user sees (FreeCAD's Label).
    pub label: String,
    /// The feature kinds of its chain, as the file names them.
    pub features: Vec<String>,
    /// How many of them the part file makes.
    pub done: usize,
    /// The feature at fault where it did not translate whole (`Pocket001 "Slot"`), if one is.
    pub at: Option<String>,
    /// Every id the part file has from an object of the file.
    pub names: Vec<Named>,
    pub links: Vec<Link>,
    /// What was kept as a number though the file relates it: the expression, and why.
    pub warnings: Vec<String>,
    /// Equal numbers the file does not relate (left apart): likely the same dimension.
    pub hints: Vec<String>,
    /// Splines read as fine polylines.
    pub approx: bool,
    /// The part file: the whole program when it translated, the program as far as it built when
    /// `fail` is a Stop, none otherwise.
    pub fg: Option<String>,
    pub fail: Option<Fail>,
}

impl Body {
    /// Why it did not translate whole, in words, the feature at fault first (`Vent (Pocket001)
    /// runs Up to face, which isn't translated yet: ..`), and the file's raw value (`Type = 3`) a
    /// reader may want on hover. None where it translated.
    pub fn problem(&self) -> Option<(String, Option<String>)> {
        let why = self.fail.as_ref()?.why();
        let (text, raw) = match why.strip_suffix(')').and_then(|w| w.rsplit_once(" (")) {
            Some((t, r)) if r.contains(" = ") => (t, Some(r.to_string())),
            _ => (why, None),
        };
        let text = match &self.at {
            Some(a) if text.starts_with("runs ") => format!("{a} {text}"),
            Some(a) => format!("{a}: {text}"),
            None => text.to_string(),
        };
        Some((text, raw))
    }

    pub fn status(&self) -> &'static str {
        match &self.fail {
            None => "translated",
            Some(Fail::Stop(_)) => "stopped",
            Some(_) => "untranslated",
        }
    }
}
