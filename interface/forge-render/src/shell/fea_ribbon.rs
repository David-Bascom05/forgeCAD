//! A structural study's ribbon (docs/ux/STANDARD.md §1): the Structural study tab's View, Mesh and
//! Document groups, and a Manage tab as a part has. The study's commands live here; the property
//! column keeps the sheet (counts, quality, the selection, sizes).
//!
//! The study views own their state and logic. The ribbon names a command by its view key
//! (`worst`, `iso` ..) as `Action::Fea(key)`. The host presses that key in the view on its next
//! frame. The view reports back, per key, whether the command can run now and whether it is on.
//! That report is `Tools::state`; it greys the ribbon button and shows its toggle.
use super::{
    Action, FgCmd, Shell,
    ribbon::{Group, Tool},
};
use std::collections::BTreeMap;

/// The structural study tab and Manage, in the shell's tab numbering.
pub const STUDY_TAB: usize = 0;
pub const MANAGE_TAB: usize = 4;

/// Which kind of structural document is open: its ribbon differs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Kind {
    #[default]
    Shell,
    Solid,
    Assembly,
}

/// What the open study's view said last frame about each ribbon command: runnable, on.
#[derive(Default)]
pub struct Tools {
    pub kind: Kind,
    pub state: BTreeMap<&'static str, (bool, bool)>,
}

/// The view keys the ribbon owns in every study: the view draws no button for them, and the
/// ribbon's button carries the view's place name (`fea:<key>`), so scripted clicks find it where
/// people do.
pub const RIBBON_KEYS: &[&str] = &[
    "iso", "xy", "xz", "yz", "out", "in", "fit", "worst", "undo", "redo", "save",
];

/// The keys the ribbon owns in a solid study only (a shell's `split` is its edge split).
pub const SOLID_KEYS: &[&str] = &["isolate", "split", "solve"];

/// Whether the ribbon owns a view key in a study of this kind.
pub fn owns(kind: Kind, key: &str) -> bool {
    RIBBON_KEYS.contains(&key) || (kind == Kind::Solid && SOLID_KEYS.contains(&key))
}

/// A ribbon command's place name, when it stands in for a view control.
pub fn place(kind: Kind, action: Option<Action>) -> Option<String> {
    match action {
        Some(Action::Fea(key)) if owns(kind, key) => Some(format!("fea:{key}")),
        _ => None,
    }
}

/// One line on hover for each command.
pub fn tip(key: &str) -> &'static str {
    match key {
        "iso" => "Look at the study from the front-right-top",
        "xy" => "Look along Z, onto the XY plane",
        "xz" => "Look along Y, onto the XZ plane",
        "yz" => "Look along X, onto the YZ plane",
        "fit" => "Fit the study in the view",
        "in" => "Zoom in",
        "out" => "Zoom out",
        "worst" => "Select the element of lowest quality and frame it",
        "isolate" => "Show only the selected Tet10, or the full mesh again",
        "split" => "Split the selected Tet10 at its centroid, keeping the boundary",
        "solve" => "Solve the active load case; stress and displacement then show in the view",
        "undo" => "Undo the last mesh edit",
        "redo" => "Redo the mesh edit undone",
        "save" => "Write the study to its file",
        _ => "",
    }
}

/// Why a command is off, on hover.
pub fn why_off(name: &str) -> Option<&'static str> {
    Some(match name {
        "Isolate" => "Select a Tet10 first: Locate Worst Element, or click the mesh",
        "Split" => "Select a Tet10 first: Locate Worst Element, or click the mesh",
        "Undo" => "No mesh edit to undo",
        "Redo" => "No mesh edit to redo",
        "Save" => "The study has no unsaved edits",
        "Solve" => "Solving now, or the mesh is not ready",
        "Zoom In" | "Zoom Out" => "At the zoom limit",
        _ => return None,
    })
}

/// The open study's groups for the current tab.
pub(in crate::shell) fn groups(s: &Shell) -> Vec<Group> {
    let g = |name, big: Vec<Tool>, small: Vec<Tool>| Group {
        name,
        big,
        small,
        icons: vec![],
    };
    if s.tab == MANAGE_TAB {
        return vec![
            g(
                "Document",
                vec![
                    plain("Save", "save", Some(Action::Fg(FgCmd::Save))),
                    plain("Save As", "file", Some(Action::SaveAs)),
                    plain("Open", "open", Some(Action::Open)),
                ],
                vec![],
            ),
            g(
                "Options",
                vec![Tool {
                    name: "Settings",
                    icon: "options",
                    action: Some(Action::Settings),
                    on: s.prefs.open,
                }],
                vec![],
            ),
        ];
    }
    let tools = &s.fea_tools;
    let cmd = |name, icon, key: &'static str| {
        let (runnable, on) = tools.state.get(key).copied().unwrap_or((false, false));
        Tool {
            name,
            icon,
            action: runnable.then_some(Action::Fea(key)),
            on,
        }
    };
    let assembly = tools.kind == Kind::Assembly;
    let mut out = vec![g(
        "View",
        vec![
            cmd("Iso", "home", "iso"),
            cmd("XY", "axisz", "xy"),
            cmd("XZ", "axisy", "xz"),
            cmd("YZ", "axisx", "yz"),
            cmd(if assembly { "Fit Assembly" } else { "Fit" }, "fit", "fit"),
        ],
        vec![cmd("Zoom In", "plus", "in"), cmd("Zoom Out", "zoom", "out")],
    )];
    match tools.kind {
        Kind::Shell => out.push(g(
            "Mesh",
            vec![cmd("Locate Worst Element", "warning", "worst")],
            vec![],
        )),
        Kind::Solid => {
            out.push(g(
                "Mesh",
                vec![
                    cmd("Locate Worst Element", "warning", "worst"),
                    cmd("Isolate", "eye", "isolate"),
                    cmd("Split", "split", "split"),
                ],
                vec![],
            ));
            out.push(g("Analysis", vec![cmd("Solve", "play", "solve")], vec![]));
        }
        Kind::Assembly => {}
    }
    let mut document = vec![cmd("Save", "save", "save")];
    if !assembly {
        document.push(cmd("Undo", "undo", "undo"));
        document.push(cmd("Redo", "redo", "redo"));
    }
    out.push(g("Document", document, vec![]));
    out
}

fn plain(name: &'static str, icon: &'static str, action: Option<Action>) -> Tool {
    Tool {
        name,
        icon,
        action,
        on: false,
    }
}
