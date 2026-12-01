//! What schematics, symbol libraries and boards share with the rest of the shell: the Manage tab
//! (document, export, links to the board's schematic and its 3D blank, Settings), the File
//! menu's exports and the Issues chip's counts. The document's text stays the source of truth:
//! nothing here edits it.
use super::{
    Action, FgCmd, Shell,
    ribbon::{Group, Tool},
};

/// The tab index Manage has in every document kind.
pub const MANAGE_TAB: usize = 4;

/// Manage's and File's asks of an electronics document. The host does them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cmd {
    /// The board's fabrication package: Gerber, drill, BOM, placement and review, zipped.
    ExportFabrication,
    /// A schematic's sheets as one PDF.
    ExportPdf,
    /// The board's source schematic, in a document tab of its own.
    OpenSchematic,
    /// The board's blank (outline × stackup thickness) as a new, untitled Forge part.
    BoardPart,
}

impl Cmd {
    /// The words in File and the ribbon: "…" natively, where a file dialog follows.
    pub fn label(self) -> &'static str {
        let page = cfg!(target_arch = "wasm32");
        match self {
            Self::ExportFabrication if page => "Export Fabrication Files",
            Self::ExportFabrication => "Export Fabrication Files…",
            Self::ExportPdf if page => "Export PDF",
            Self::ExportPdf => "Export PDF…",
            Self::OpenSchematic => "Open Schematic",
            Self::BoardPart => "Board as 3D Part",
        }
    }
}

/// True when an electronics document (schematic, symbol library or board) is the active one.
pub fn active(s: &Shell) -> bool {
    s.pcb.is_some() || s.electronics.is_some()
}

/// The File menu's document-kind items for an electronics document: its exports in place of
/// the part's meshes and drawing, which don't apply to it.
pub fn file_items(s: &Shell) -> Vec<(&'static str, Option<Action>)> {
    let mut items = vec![];
    if s.pcb.is_some() {
        items.push((
            Cmd::ExportFabrication.label(),
            Some(Action::Eda(Cmd::ExportFabrication)),
        ));
    }
    if s.electronics.as_ref().is_some_and(|e| !e.library()) {
        items.push((Cmd::ExportPdf.label(), Some(Action::Eda(Cmd::ExportPdf))));
    }
    items
}

/// Why a Manage or File item is off, said on hover.
pub fn why_off(s: &Shell, name: &str) -> Option<&'static str> {
    if name == Cmd::OpenSchematic.label() && s.pcb.as_ref().is_some_and(|e| e.schematic_path().is_none()) {
        return Some("This board names no schematic: add source = schematic(file: \"….fg\") to its text");
    }
    None
}

/// The Manage tab of a schematic, symbol library or board: the same jobs as a part's, in the same
/// order, with this kind's exports and links.
pub(in crate::shell) fn manage_groups(s: &Shell) -> Vec<Group> {
    let go = |name, icon, action: Option<Action>| Tool {
        name,
        icon,
        action,
        on: false,
    };
    let g = |name, big: Vec<Tool>| Group {
        name,
        big,
        small: vec![],
        icons: vec![],
    };
    let mut out = vec![g(
        "Document",
        vec![
            go("Save", "save", Some(Action::Fg(FgCmd::Save))),
            go("Save As", "file", Some(Action::SaveAs)),
            go("Open", "open", Some(Action::Open)),
        ],
    )];
    if let Some(e) = &s.pcb {
        out.push(g(
            "Export",
            vec![go(
                "Fabrication Files",
                "export",
                Some(Action::Eda(Cmd::ExportFabrication)),
            )],
        ));
        out.push(g(
            "Links",
            vec![
                go(
                    Cmd::OpenSchematic.label(),
                    "schchip",
                    e.schematic_path().map(|_| Action::Eda(Cmd::OpenSchematic)),
                ),
                go(
                    Cmd::BoardPart.label(),
                    "extrude",
                    Some(Action::Eda(Cmd::BoardPart)),
                ),
            ],
        ));
    } else if s.electronics.as_ref().is_some_and(|e| !e.library()) {
        out.push(g(
            "Export",
            vec![go("PDF", "export", Some(Action::Eda(Cmd::ExportPdf)))],
        ));
    }
    out.push(g(
        "Options",
        vec![Tool {
            name: "Settings",
            icon: "options",
            action: Some(Action::Settings),
            on: s.prefs.open,
        }],
    ));
    out
}
