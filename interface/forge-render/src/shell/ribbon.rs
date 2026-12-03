//! The ribbon's tabs, groups and buttons. A button with no action is drawn disabled: there are no
//! buttons that pretend.

use super::theme::sans;
use super::{Action, FgCmd, RIBBON_H, Shell, TABS_H, TITLE_H, icons};
use egui::{Align2, Rect, Sense, Stroke, Ui, pos2, vec2};

mod sketch_tab;
pub(super) mod tips;

pub(super) use sketch_tab::close_drop;

#[derive(Clone)]
pub(in crate::shell) struct Tool {
    pub(super) name: &'static str,
    pub(super) icon: &'static str,
    pub(super) action: Option<Action>,
    pub(super) on: bool,
}

pub(in crate::shell) struct Group {
    pub(super) name: &'static str,
    pub(super) big: Vec<Tool>,
    pub(super) small: Vec<Tool>,
    /// Icon-only buttons in a grid of three rows, as Inventor's Constrain panel has them.
    pub(super) icons: Vec<Tool>,
}

const fn off(name: &'static str, icon: &'static str) -> Tool {
    Tool {
        name,
        icon,
        action: None,
        on: false,
    }
}

const fn go(name: &'static str, icon: &'static str, action: Action, on: bool) -> Tool {
    Tool {
        name,
        icon,
        action: Some(action),
        on,
    }
}

const fn new(name: &'static str, icon: &'static str, kind: &'static str) -> Tool {
    go(name, icon, Action::NewFeature(kind), false)
}

/// An assembly's Assemble and Inspect tabs, Inventor's: the commands this app has.
fn asm_groups(s: &Shell) -> Option<Vec<Group>> {
    let g = |name, big, small| Group {
        name,
        big,
        small,
        icons: vec![],
    };
    let a = s.fg.as_ref()?.asm.as_ref();
    let fg = |name, icon, c: FgCmd, on: bool| Tool {
        name,
        icon,
        action: a.map(|_| Action::Fg(c)),
        on,
    };
    let params = s.fg.as_ref().is_some_and(|f| f.params_open);
    let tool = a.and_then(|a| a.tool.as_ref());
    let up = |k: &str| match tool {
        Some(super::asmtools::AsmTool::Place(_)) => k == "place",
        Some(super::asmtools::AsmTool::Pattern(_)) => k == "pattern",
        Some(super::asmtools::AsmTool::MirrorCopy(m)) => k == if m.mirror { "mirror" } else { "copy" },
        Some(super::asmtools::AsmTool::Free(r)) => k == if *r { "rotate" } else { "move" },
        Some(super::asmtools::AsmTool::Link(f)) => k == if f.joint { "joint" } else { "constrain" },
        None => false,
    };
    match s.tab {
        super::ASM_TAB => Some(vec![
            g(
                "Component",
                vec![
                    fg("Place", "part", FgCmd::Place, up("place")),
                    go(
                        "Content Center",
                        "folder",
                        Action::Fg(FgCmd::ContentCenter),
                        s.content.open,
                    ),
                ],
                {
                    // these act on a chosen top-level part: off until there is one, saying so
                    // (one already open stays on, to close it)
                    let top = a.is_some_and(super::asmtools::top_chosen);
                    let chosen = |name, icon, c: FgCmd, on: bool| Tool {
                        name,
                        icon,
                        action: a.filter(|_| top || on).map(|_| Action::Fg(c)),
                        on,
                    };
                    vec![
                        chosen("Pattern", "rect", FgCmd::Pattern, up("pattern")),
                        chosen("Mirror", "mirror", FgCmd::Mirror, up("mirror")),
                        chosen("Copy", "subasm", FgCmd::Copy, up("copy")),
                        fg(
                            "Cut",
                            "combine",
                            FgCmd::AsmCut,
                            a.is_some_and(|a| a.cut_form.is_some()),
                        ),
                    ]
                },
            ),
            g(
                "Position",
                vec![
                    fg("Free Move", "move", FgCmd::FreeMove, up("move")),
                    fg("Free Rotate", "revolve", FgCmd::FreeRotate, up("rotate")),
                ],
                {
                    // a drag's pose: written, or dropped
                    let posed = a.is_some_and(|a| !a.posing.is_empty());
                    let pose = |name, icon, c| Tool {
                        name,
                        icon,
                        action: posed.then_some(Action::Fg(c)),
                        on: false,
                    };
                    vec![
                        pose("Keep Position", "pin", FgCmd::KeepPosition),
                        pose("Return to Design", "home", FgCmd::ReturnToDesign),
                    ]
                },
            ),
            g(
                "Relationships",
                vec![
                    fg("Joint", "jrevolute", FgCmd::Joint, up("joint")),
                    fg("Constrain", "jmate", FgCmd::Constrain, up("constrain")),
                ],
                vec![],
            ),
            g(
                "Manage",
                vec![
                    fg(
                        "Bill\u{a0}of Materials",
                        "rule",
                        FgCmd::Bom,
                        a.is_some_and(|a| a.bom_open),
                    ),
                    go("Parameters", "params", Action::Fg(FgCmd::Parameters), params),
                ],
                vec![],
            ),
            g(
                "Productivity",
                vec![fg(
                    "Explode",
                    "combine",
                    FgCmd::Explode,
                    a.is_some_and(|a| a.explode_open),
                )],
                vec![],
            ),
            g(
                "Simplify",
                vec![go(
                    "Simplify",
                    "simplify",
                    Action::Fg(FgCmd::Simplify),
                    s.simplify.panel.is_some(),
                )],
                vec![],
            ),
        ]),
        2 => Some(
            vec![g(
                "Interference",
                vec![fg(
                    "Analyze Interference",
                    "check",
                    FgCmd::Interference,
                    a.is_some_and(|a| a.interference),
                )],
                vec![],
            )]
            .into_iter()
            .chain(inspect_groups(s))
            .collect(),
        ),
        _ => None,
    }
}

/// The Inspect tab's Measure, Analysis and Properties: a Forge document's.
fn inspect_groups(s: &Shell) -> Vec<Group> {
    use super::inspect::InspectCmd as C;
    let i = &s.inspect;
    let t = |name, icon, c: C, on: bool| Tool {
        name,
        icon,
        action: s.fg.as_ref().map(|_| Action::Inspect(c)),
        on,
    };
    let measuring = i.measure.as_ref().map(|m| m.wall);
    let props = i.props.as_ref().map(|p| p.tab);
    vec![
        Group {
            name: "Measure",
            big: vec![t("Measure", "measure", C::Measure, measuring == Some(false))],
            small: vec![
                t("Wall", "measure", C::Wall, measuring == Some(true)),
                t("Mass", "mass", C::Mass, props == Some(5)),
                t("CG Marker", "cg", C::Cg, i.cg),
            ],
            icons: vec![],
        },
        Group {
            name: "Analysis",
            big: vec![t("Section", "section", C::Section, i.cut.is_some())],
            small: vec![
                t(
                    "Zebra",
                    "zebra",
                    C::Zebra,
                    matches!(i.analysis, Some(super::inspect::AnalysisView::Zebra)),
                ),
                t(
                    "Draft",
                    "draft",
                    C::Draft,
                    matches!(i.analysis, Some(super::inspect::AnalysisView::Draft { .. })),
                ),
                t(
                    "Curvature",
                    "curvature",
                    C::Curvature,
                    matches!(i.analysis, Some(super::inspect::AnalysisView::Curvature)),
                ),
            ],
            icons: vec![],
        },
        Group {
            name: "Properties",
            big: vec![
                t(
                    "iProperties",
                    "params",
                    C::Properties,
                    props.is_some_and(|p| p != 5),
                ),
                t("Materials", "mass", C::Materials, i.browser.is_some()),
            ],
            small: vec![],
            icons: vec![],
        },
    ]
}

fn groups(s: &Shell) -> Vec<Group> {
    let g = |name, big, small| Group {
        name,
        big,
        small,
        icons: vec![],
    };
    if s.fea_open {
        return super::fea_ribbon::groups(s);
    }
    if super::eda::active(s) && s.tab == super::eda::MANAGE_TAB {
        return super::eda::manage_groups(s);
    }
    if let Some(editor) = &s.pcb {
        return editor.groups(s.tab);
    }
    if let Some(editor) = &s.electronics {
        return editor.groups(s.tab);
    }
    if let Some(d) = &s.dwgdoc {
        // AutoCAD's: every command through the one entry point, those not here yet saying so
        let tool = |(name, icon, cmd): (&'static str, &'static str, &'static str)| {
            go(
                name,
                icon,
                Action::DwgDoc(super::dwgdoc::Cmd::Run(cmd)),
                super::dwgdoc_ui::tool_on(d, cmd),
            )
        };
        return super::dwgdoc_ui::groups(s.tab)
            .into_iter()
            .map(|(name, big, small)| {
                g(
                    name,
                    big.into_iter().map(tool).collect(),
                    small.into_iter().map(tool).collect(),
                )
            })
            .collect();
    }
    if let Some(env) = &s.drawing {
        // the Drawing environment's: a tool it has not got is drawn off
        let tool = |(c, icon): (super::drawing::DwgCmd, &'static str)| {
            if c == super::drawing::DwgCmd::BreakOut
                || (matches!(
                    c,
                    super::drawing::DwgCmd::FlatView | super::drawing::DwgCmd::BendTable
                ) && env.sheet_model().is_none())
            {
                off(c.name(), icon)
            } else {
                go(c.name(), icon, Action::Dwg(c), env.tool == Some(c))
            }
        };
        return s
            .drawing_groups()
            .into_iter()
            .map(|(name, big, small)| {
                g(
                    name,
                    big.into_iter().map(tool).collect(),
                    small.into_iter().map(tool).collect(),
                )
            })
            .collect();
    }
    if let Some(gs) = super::env::groups(s) {
        return gs;
    }
    let v = s.view;
    if s.tab == super::HARNESS_TAB {
        return super::harness_ui::groups(s)
            .into_iter()
            .map(|(name, big, small)| {
                let tool = |(name, icon, action, on)| Tool {
                    name,
                    icon,
                    action,
                    on,
                };
                g(
                    name,
                    big.into_iter().map(tool).collect(),
                    small.into_iter().map(tool).collect(),
                )
            })
            .collect();
    }
    if (s.is_asm() || s.tab == super::ASM_TAB)
        && let Some(gs) = asm_groups(s)
    {
        return gs;
    }
    let asm_explode = s.fg.as_ref().and_then(|f| f.asm.as_ref()).map(|a| a.explode_open);
    let asm_glyphs = s.fg.as_ref().and_then(|f| f.asm.as_ref()).map(|a| a.glyphs.all);
    let fg_open = s.fg.is_some();
    // the tools only a Forge part has a form for
    let fg_new = |name, icon, kind| Tool {
        name,
        icon,
        action: fg_open.then_some(Action::NewFeature(kind)),
        on: false,
    };
    // a part's Weldments tab: members from a sketch's lines, their ends and plates, the cut list
    if s.tab == super::WELD_TAB {
        let cut_open = s.fg.as_ref().is_some_and(|f| f.cutlist_open);
        return vec![
            g(
                "Sketch",
                vec![
                    go("Start Sketch", "sketch", Action::StartSketch, s.sketch_pick),
                    go(
                        "3D Sketch",
                        "sketch3d",
                        Action::StartSketch3d,
                        s.space_draw.is_some(),
                    ),
                ],
                vec![],
            ),
            g("Structure", vec![fg_new("Members", "member", "members")], vec![]),
            g(
                "Ends",
                vec![],
                vec![
                    fg_new("End Trim", "endtrim", "endtrim"),
                    fg_new("End Cap", "endcap", "endcap"),
                ],
            ),
            g(
                "Plates",
                vec![fg_new("Corner Plate", "cornerplate", "cornerplate")],
                vec![],
            ),
            g(
                "Report",
                vec![Tool {
                    name: "Cut List",
                    icon: "cutlist",
                    action: fg_open.then_some(Action::Fg(FgCmd::CutList)),
                    on: cut_open,
                }],
                vec![],
            ),
        ];
    }
    match s.tab {
        0 => vec![
            g(
                "Sketch",
                vec![
                    go("Start Sketch", "sketch", Action::StartSketch, s.sketch_pick),
                    go(
                        "3D Sketch",
                        "sketch3d",
                        Action::StartSketch3d,
                        s.space_draw.is_some(),
                    ),
                ],
                vec![],
            ),
            g(
                "Create",
                vec![
                    new("Extrude", "extrude", "extrude"),
                    new("Revolve", "revolve", "revolve"),
                ],
                vec![
                    new("Loft", "loft", "loft"),
                    new("Sweep", "sweep", "sweep"),
                    new("Coil", "coil", "coil"),
                    new("Rib", "rib", "rib"),
                    fg_new("Emboss", "emboss", "emboss"),
                    fg_new("Import", "import", "import"),
                    Tool {
                        name: "Import DXF",
                        icon: "import",
                        action: s.fg.is_some().then_some(Action::Fg(FgCmd::ImportDxf)),
                        on: s.fg.as_ref().is_some_and(|f| f.dxf.is_some()),
                    },
                    fg_new("Decal", "decal", "decal"),
                ],
            ),
            g(
                "Modify",
                vec![
                    new("Hole", "hole", "hole"),
                    new("Fillet", "fillet", "fillet"),
                    new("Chamfer", "chamfer", "chamfer"),
                ],
                vec![
                    new("Shell", "shell", "shell"),
                    new("Draft", "draft", "draft"),
                    new("Thread", "thread", "thread"),
                    fg_new("Split", "split", "split"),
                    new("Combine", "combine", "combine"),
                    fg_new("Thicken", "thicken", "thicken"),
                    fg_new("Direct", "move", "direct"),
                    fg_new("Delete Face", "deleteface", "deleteface"),
                    fg_new("Replace", "replaceface", "replaceface"),
                ],
            ),
            g(
                "Work Features",
                vec![new("Plane", "plane", "plane")],
                vec![
                    new("Axis", "axis", "axis"),
                    new("Point", "point", "point"),
                    fg_new("UCS", "ucs", "ucs"),
                ],
            ),
            g(
                "Pattern",
                vec![new("Rectangular", "rect", "pattern")],
                vec![
                    fg_new("Circular", "circular", "circular"),
                    fg_new("Sketch", "sketchpattern", "sketchpattern"),
                    fg_new("Mirror", "mirror", "mirror"),
                ],
            ),
            g(
                "Bodies",
                vec![],
                vec![
                    fg_new("Move", "movebody", "movebody"),
                    fg_new("Copy", "copybody", "copybody"),
                    fg_new("Scale", "scale", "scale"),
                ],
            ),
        ]
        .into_iter()
        // a Forge part has sheet metal: its own tab, as Inventor's Convert to Sheet Metal gives
        .chain((s.fg.is_some() && !s.sheet.env).then(|| {
            let (name, icon, action, on) = super::thermo_ui::convert_button(s);
            g(
                "Convert",
                vec![
                    go(
                        "Convert to Sheet Metal",
                        "smface",
                        Action::Sheet(super::sheet::SheetCmd::Convert),
                        false,
                    ),
                    Tool {
                        name,
                        icon,
                        action,
                        on,
                    },
                    // Inventor's Simplification panel, here with the other commands that make
                    // a part of another kind from this one (its own group could not fold at
                    // 480 px: tests/narrow_reach.rs)
                    go(
                        "Simplify",
                        "simplify",
                        Action::Fg(FgCmd::Simplify),
                        s.simplify.panel.is_some(),
                    ),
                ],
                vec![],
            )
        }))
        .collect(),
        super::SHEET_TAB => super::sheetui::sheet_groups(s),
        // the Flat Pattern environment's, kept for a flat shown before its environment is set
        super::FLAT_TAB => super::sheetui::flat_groups(s),
        // drawn by sketch_tab, its split buttons and dropdowns
        1 => vec![],
        2 => inspect_groups(s),
        3 => vec![
            g(
                "Appearance",
                vec![
                    go(
                        super::visual_style::BUTTON,
                        "lines",
                        Action::VisualStyle(v.style),
                        false,
                    ),
                    go("Section", "section", Action::Section, v.section),
                    Tool {
                        name: "Explode",
                        icon: "combine",
                        action: asm_explode.map(|_| Action::Fg(FgCmd::Explode)),
                        on: asm_explode == Some(true),
                    },
                    Tool {
                        name: "Relationships",
                        icon: "relfolder",
                        action: asm_glyphs.map(|_| Action::Fg(FgCmd::Relationships)),
                        on: asm_glyphs == Some(true),
                    },
                ],
                super::visual_style::ground_tools(&s.settings),
            ),
            g(
                "Navigate",
                vec![go(
                    "Orbit",
                    "orbit",
                    Action::Tool(super::NavTool::Orbit),
                    v.tool == super::NavTool::Orbit,
                )],
                vec![
                    go(
                        "Pan",
                        "pan",
                        Action::Tool(super::NavTool::Pan),
                        v.tool == super::NavTool::Pan,
                    ),
                    go(
                        "Zoom",
                        "zoom",
                        Action::Tool(super::NavTool::Zoom),
                        v.tool == super::NavTool::Zoom,
                    ),
                    go("Fit All", "fit", Action::FitAll, false),
                ],
            ),
        ]
        .into_iter()
        .chain(super::capture::group(s))
        .collect(),
        _ => vec![
            g(
                "Parameters",
                vec![
                    Tool {
                        name: "Parameters",
                        icon: "params",
                        action: fg_open.then_some(Action::Fg(FgCmd::Parameters)),
                        on: s.fg.as_ref().is_some_and(|f| f.params_open),
                    },
                    Tool {
                        name: "In Context",
                        icon: "link",
                        action: fg_open.then_some(Action::Fg(FgCmd::InContext)),
                        on: s.fg.as_ref().is_some_and(|f| f.in_context.is_some()),
                    },
                ],
                vec![],
            ),
            g(
                "Document",
                vec![
                    Tool {
                        name: "Save",
                        icon: "save",
                        action: fg_open.then_some(Action::Fg(FgCmd::Save)),
                        on: false,
                    },
                    go("Open", "open", Action::Open, false),
                ],
                vec![],
            ),
            {
                use super::files_ui::FilesMode as M;
                let files = |name, mode: M| Tool {
                    name,
                    icon: mode.icon(),
                    action: fg_open.then_some(Action::Fg(FgCmd::Files(mode))),
                    on: s
                        .fg
                        .as_ref()
                        .and_then(|f| f.files.as_ref())
                        .is_some_and(|f| f.mode == mode),
                };
                g(
                    "Files",
                    vec![files("Save As", M::SaveAs), files("Pack and Go", M::Pack)],
                    vec![files("Rename", M::Move), files("Where Used", M::Used)],
                )
            },
            g(
                "Versions",
                vec![
                    Tool {
                        name: "Create Version",
                        icon: "save",
                        action: fg_open.then_some(Action::Versions(super::versions::VersionsCmd::Create)),
                        on: false,
                    },
                    Tool {
                        name: "Versions",
                        icon: "folder",
                        action: fg_open.then_some(Action::Versions(super::versions::VersionsCmd::Show)),
                        on: s.agent.tab == super::agent::SideTab::Versions,
                    },
                ],
                vec![
                    Tool {
                        name: "Compare",
                        icon: "measure",
                        action: fg_open
                            .then_some(Action::Versions(super::versions::VersionsCmd::CompareCurrent)),
                        on: s.versions.comparing.is_some(),
                    },
                    Tool {
                        name: "Release",
                        icon: "file",
                        action: fg_open.then_some(Action::Versions(super::versions::VersionsCmd::Release)),
                        on: false,
                    },
                    Tool {
                        name: "Update All",
                        icon: "redo",
                        action: (fg_open && !s.versions.pins.is_empty())
                            .then_some(Action::Versions(super::versions::VersionsCmd::UpdateAll)),
                        on: false,
                    },
                ],
            ),
            g(
                "Machines",
                vec![go(
                    "Machine Builder",
                    "gear",
                    Action::MachineBuilder,
                    s.machine.is_some(),
                )],
                vec![],
            ),
            g(
                "Options",
                vec![go("Settings", "options", Action::Settings, s.prefs.open)],
                vec![],
            ),
        ],
    }
}

/// Why a tool Inventor has is greyed here, said in its tooltip.
fn why_off(name: &str) -> Option<&'static str> {
    Some(match name {
        "Flat Pattern" => "the drawing has no sheet metal model to flatten",
        "Bend Table" => "the drawing has no sheet metal model: no bends to table",
        "Smooth (G2)" => {
            "not yet: the sketch solver has no curvature tie at a joint (Tangent holds G1 meanwhile)"
        }
        _ => return None,
    })
}

/// The Sketch tab of a part (not a drawing's, an assembly's or another environment's).
fn s_is_sketch_tab(s: &Shell) -> bool {
    s.tab == 1
        && s.pcb.is_none()
        && s.electronics.is_none()
        && s.drawing.is_none()
        && s.dwgdoc.is_none()
        && !s.is_asm()
}

const BIG_W: f32 = 54.0;
const BIG_PAD: f32 = 12.0;
const SMALL_W: f32 = 92.0;
const SMALL_H: f32 = 27.0;
const ICON_W: f32 = 30.0;

/// A big button's label in two lines at most, split where the longer is shortest.
fn big_label(name: &str) -> String {
    let spaces: Vec<usize> = name.match_indices(' ').map(|m| m.0).collect();
    match spaces.iter().min_by_key(|&&k| k.max(name.len() - k - 1)) {
        Some(&k) => format!("{}\n{}", &name[..k], &name[k + 1..]),
        None => name.to_string(),
    }
}

/// A big button is as wide as its label.
fn big_width(ui: &mut Ui, tool: &Tool) -> f32 {
    let text = ui
        .fonts_mut(|f| f.layout_no_wrap(big_label(tool.name), sans(12.0), egui::Color32::WHITE))
        .size()
        .x;
    (text + BIG_PAD).max(BIG_W)
}

/// A column of small buttons is as wide as its longest label.
fn small_width(ui: &mut Ui, tools: &[Tool]) -> f32 {
    tools
        .iter()
        .map(|t| {
            ui.fonts_mut(|f| f.layout_no_wrap(t.name.to_string(), sans(12.0), egui::Color32::WHITE))
                .size()
                .x
                + 34.0
        })
        .fold(SMALL_W, f32::max)
}

impl Shell {
    /// The ribbon's tools on the tab shown, (group, tool), for tests: each is placed inside the
    /// window (`tool:NAME`) or reached through its folded group (`ribbon:in:GROUP:NAME`).
    pub fn ribbon_tools(&self) -> Vec<(&'static str, &'static str)> {
        groups(self)
            .iter()
            .flat_map(|g| {
                g.big
                    .iter()
                    .chain(&g.small)
                    .chain(&g.icons)
                    .map(move |x| (g.name, x.name))
            })
            .collect()
    }

    /// The same with whether each is live (drawn on: an action, and a document where it needs
    /// one): the UI audit's registry of what there is to click (tests/ui_audit).
    pub fn ribbon_live(&self) -> Vec<(&'static str, &'static str, bool)> {
        groups(self)
            .iter()
            .flat_map(|g| {
                g.big
                    .iter()
                    .chain(&g.small)
                    .chain(&g.icons)
                    .map(move |x| (g.name, x.name, x.action.is_some() && !self.needs_document(x)))
            })
            .collect()
    }

    /// Whether the tool called `name` on ribbon tab `tab` is drawn on (pressed), the tab shown
    /// or not: what its button says, for tests that hold it to what the view does.
    pub fn tool_on(&mut self, tab: usize, name: &str) -> Option<bool> {
        let was = std::mem::replace(&mut self.tab, tab);
        let on = groups(self)
            .iter()
            .flat_map(|g| g.big.iter().chain(&g.small).chain(&g.icons))
            .find(|x| x.name == name)
            .map(|x| x.on);
        self.tab = was;
        on
    }

    pub(super) fn ribbon(&mut self, ui: &mut Ui, w: f32) {
        let t = self.theme;
        let y = TITLE_H + TABS_H;
        let p = ui.painter().clone();
        p.rect_filled(
            Rect::from_min_size(pos2(0.0, y), vec2(w, RIBBON_H)),
            0.0,
            t.raised,
        );
        p.hline(0.0..=w, y, Stroke::new(1.0, t.line));
        p.hline(0.0..=w, y + RIBBON_H - 0.5, Stroke::new(1.0, t.line));
        if s_is_sketch_tab(self) {
            return self.sketch_ribbon(ui, w);
        }
        let mut gx = 0.0;
        let gs = groups(self);
        // too wide for the window: the ribbon gives way a step at a time, each step a group at a
        // time from the right, only until it fits (docs/ux/STANDARD.md §10: nothing clips):
        // 1, small buttons lose their words; 2, big buttons become icons too; 3, a group folds
        // into one button whose menu holds its tools (never the group with Exit or Finish)
        let name_w = |ui: &mut Ui, n: &str| {
            ui.fonts_mut(|f| f.layout_no_wrap(n.to_string(), sans(11.0), t.ink2))
                .size()
                .x
        };
        let sizes: Vec<[f32; 4]> = gs
            .iter()
            .map(|g| {
                let label = name_w(ui, g.name) + 16.0;
                let base = 12.0 + g.big.iter().map(|tool| big_width(ui, tool)).sum::<f32>();
                let words = g.small.chunks(3).map(|c| small_width(ui, c)).sum::<f32>()
                    + g.icons.len().div_ceil(3) as f32 * ICON_W;
                let icons = (g.small.len() + g.icons.len()).div_ceil(3) as f32 * ICON_W;
                let all = 12.0 + (g.big.len() + g.small.len() + g.icons.len()).div_ceil(3) as f32 * ICON_W;
                let folded = (name_w(ui, g.name) + 46.0).max(70.0);
                [
                    (base + words).max(label),
                    (base + icons).max(label),
                    all.max(label),
                    folded,
                ]
            })
            .collect();
        let keep = |g: &Group| {
            g.big
                .iter()
                .chain(&g.small)
                .chain(&g.icons)
                .any(|x| matches!(x.action, Some(super::Action::ExitEnv)))
                || (self.dwgdoc.is_some() && g.name == "Layers")
        };
        let mut level = vec![0usize; gs.len()];
        let mut total: f32 = sizes.iter().map(|s| s[0]).sum();
        for step in 1..=3 {
            for k in (0..gs.len()).rev() {
                if total <= w {
                    break;
                }
                if step == 3 && keep(&gs[k]) {
                    continue;
                }
                let (now, then) = (sizes[k][level[k]], sizes[k][step]);
                if then < now {
                    total -= now - then;
                    level[k] = step;
                }
            }
        }
        for (k, mut g) in gs.into_iter().enumerate() {
            if level[k] == 3 {
                let width = sizes[k][3];
                self.folded_group(ui, &g, gx, y, width);
                p.vline(gx + width, y..=y + RIBBON_H - 1.0, Stroke::new(1.0, t.line));
                gx += width;
                continue;
            }
            if level[k] >= 1 {
                let mut small = std::mem::take(&mut g.small);
                small.append(&mut g.icons);
                g.icons = small;
            }
            if level[k] == 2 {
                let mut all = std::mem::take(&mut g.big);
                all.append(&mut g.icons);
                g.icons = all;
            }
            let bigs: Vec<f32> = g.big.iter().map(|tool| big_width(ui, tool)).collect();
            let cols: Vec<f32> = g.small.chunks(3).map(|c| small_width(ui, c)).collect();
            let icon_cols = g.icons.len().div_ceil(3);
            let width =
                12.0 + bigs.iter().sum::<f32>() + cols.iter().sum::<f32>() + icon_cols as f32 * ICON_W;
            let width = width.max(
                ui.fonts_mut(|f| f.layout_no_wrap(g.name.to_string(), sans(11.0), t.ink2))
                    .size()
                    .x
                    + 16.0,
            );
            // a DWG's Layers group: room for its current-layer dropdown (dwgdoc_ui draws it)
            let width = if self.dwgdoc.is_some() && g.name == "Layers" {
                let slot = Rect::from_min_size(pos2(gx + width, y + 10.0), vec2(200.0, 26.0));
                self.places.push(("dwg:ribbon:layer".into(), slot));
                width + 210.0
            } else {
                width
            };
            let mut x = gx + 6.0;
            for (tool, w) in g.big.iter().zip(&bigs) {
                if tool.name == super::visual_style::BUTTON {
                    self.style_button(ui, tool, x, y + 6.0, *w);
                } else {
                    self.big_button(ui, tool, x, y + 6.0, *w);
                }
                x += w;
            }
            for (k, tool) in g.small.iter().enumerate() {
                let left: f32 = cols[..k / 3].iter().sum();
                self.small_button(
                    ui,
                    tool,
                    x + left,
                    y + 5.0 + (k % 3) as f32 * SMALL_H,
                    cols[k / 3],
                );
            }
            let ix = x + cols.iter().sum::<f32>();
            for (k, tool) in g.icons.iter().enumerate() {
                self.grid_button(
                    ui,
                    tool,
                    ix + (k / 3) as f32 * ICON_W,
                    y + 5.0 + (k % 3) as f32 * SMALL_H,
                );
            }
            p.text(
                pos2(gx + width * 0.5, y + RIBBON_H - 9.0),
                Align2::CENTER_CENTER,
                g.name,
                sans(11.0),
                t.ink2,
            );
            p.vline(gx + width, y..=y + RIBBON_H - 1.0, Stroke::new(1.0, t.line));
            gx += width;
        }
    }

    /// Nothing open: no part, drawing, DWG or machining document (one opened alone, its part
    /// not in a tab of its own, is a document all the same).
    pub(super) fn no_document(&self) -> bool {
        self.fg.is_none()
            && self.drawing.is_none()
            && self.dwgdoc.is_none()
            && self.pcb.is_none()
            && self.electronics.is_none()
            && self.cam.is_none()
    }

    /// A tool that does nothing without a document is drawn off then, its tooltip saying why;
    /// what makes or opens one, Settings, Thermoform's own tab, the Machine Builder's tools (its
    /// libraries need no document) and every environment's Finish stay on.
    fn needs_document(&self, tool: &Tool) -> bool {
        self.no_document()
            // a structural study is a document of its own
            && !self.fea_open
            && tool.action.is_some()
            && self.tab != super::THERMO_TAB
            && !matches!(tool.name, "Settings" | "Open" | "New" | "New Sheet Metal")
            && !matches!(
                tool.action,
                Some(super::Action::ExitEnv) | Some(super::Action::Machine(_))
            )
    }

    pub(super) fn tool_response(
        &mut self,
        ui: &mut Ui,
        tool: &Tool,
        r: Rect,
    ) -> (egui::Color32, egui::Response) {
        let off;
        let tool = if self.needs_document(tool) {
            off = Tool {
                name: tool.name,
                icon: tool.icon,
                action: None,
                on: false,
            };
            &off
        } else {
            tool
        };
        let t = self.theme;
        let sense = if tool.action.is_some() {
            Sense::click()
        } else {
            Sense::hover()
        };
        let resp = ui.interact(r, ui.scope_id().with(("tool", self.tab, tool.name)), sense);
        let resp = self.tool_tip(resp, tool);
        resp.widget_info(|| {
            egui::WidgetInfo::selected(egui::Role::Button, tool.action.is_some(), tool.on, tool.name)
        });
        let live = tool.action.is_some();
        let p = ui.painter();
        if tool.on {
            p.rect_filled(r, 4.0, t.on);
        } else if live && resp.hovered() {
            p.rect_filled(r, 4.0, t.hover);
        }
        if resp.has_focus() {
            p.rect_stroke(r, 4.0, Stroke::new(2.0, t.focus), egui::StrokeKind::Inside);
        }
        if resp.clicked()
            && let Some(a) = tool.action
        {
            self.out.push(a);
        }
        self.places.push((format!("tool:{}", tool.name), r));
        // a study command stands in for its view control: the same place name
        if let Some(name) = super::fea_ribbon::place(self.fea_tools.kind, tool.action) {
            self.places.push((name, r));
        }
        let ink = if tool.on {
            t.on_ink
        } else if live {
            t.ink
        } else {
            t.ink2.gamma_multiply(0.55)
        };
        (ink, resp)
    }

    /// A group folded into one button (the ribbon's last step at a narrow window): its first
    /// tool's icon, its name and a menu mark; its tools in a menu under it.
    fn folded_group(&mut self, ui: &mut Ui, g: &Group, x: f32, y: f32, width: f32) {
        let t = self.theme;
        let r = Rect::from_min_size(pos2(x + 4.0, y + 6.0), vec2(width - 8.0, 72.0));
        let id = egui::Id::unique(("ribbon-fold", g.name));
        let resp = ui.interact(r, id, Sense::click());
        let open_id = egui::Id::unique("ribbon-fold-open");
        let open = ui.data(|d| d.get_temp::<&'static str>(open_id)) == Some(g.name);
        let p = ui.painter();
        if open {
            p.rect_filled(r, 4.0, t.on);
        } else if resp.hovered() {
            p.rect_filled(r, 4.0, t.hover);
        }
        let ink = if open { t.on_ink } else { t.ink };
        let first = g.big.iter().chain(&g.small).chain(&g.icons).next();
        if let Some(f) = first {
            icons::draw(p, pos2(r.center().x - 14.0, y + 8.0), 28.0, f.icon, 1.25, ink);
        }
        p.text(
            pos2(r.center().x, y + 50.0),
            Align2::CENTER_CENTER,
            g.name,
            sans(12.0),
            ink,
        );
        // the menu mark, drawn (a small chevron, no glyph)
        let c = pos2(r.center().x, y + 64.0);
        p.line_segment([c + vec2(-4.0, -2.0), c + vec2(0.0, 2.0)], Stroke::new(1.3, ink));
        p.line_segment([c + vec2(0.0, 2.0), c + vec2(4.0, -2.0)], Stroke::new(1.3, ink));
        self.places.push((format!("ribbon:group:{}", g.name), r));
        let tools: Vec<Tool> = g.big.iter().chain(&g.small).chain(&g.icons).cloned().collect();
        if resp.clicked() {
            ui.data_mut(|d| {
                if open {
                    d.remove::<&'static str>(open_id);
                } else {
                    d.insert_temp(open_id, g.name);
                }
            });
        }
        if !open {
            // folded tools are reached through the group's button
            for tool in &tools {
                self.places
                    .push((format!("ribbon:in:{}:{}", g.name, tool.name), r));
            }
            return;
        }
        let rows = tools.len() as f32;
        let mw = tools
            .iter()
            .map(|x| small_width(ui, std::slice::from_ref(x)))
            .fold(160.0, f32::max);
        let at = pos2(r.left(), r.bottom() + 4.0);
        let before = self.out.len();
        let (placed, mut sizing) = (self.places.len(), false);
        let menu = egui::Area::new(id.with("menu"))
            .fixed_pos(at)
            .order(egui::Order::Foreground)
            .fade_in(false)
            .show(ui.ctx(), |ui| {
                egui::Frame::new()
                    .fill(t.raised)
                    .stroke(Stroke::new(1.0, t.line))
                    .corner_radius(6.0)
                    .inner_margin(4.0)
                    .show(ui, |ui| {
                        sizing = ui.is_sizing_pass();
                        let (area, _) = ui.allocate_exact_size(vec2(mw, rows * SMALL_H), Sense::hover());
                        for (k, tool) in tools.iter().enumerate() {
                            self.small_button(ui, tool, area.left(), area.top() + k as f32 * SMALL_H, mw);
                        }
                    });
            });
        // egui's first, invisible frame of a new menu lays it out elsewhere: no places from it
        if sizing {
            self.places.truncate(placed);
        }
        // a tool chosen, or a press elsewhere: the menu closes
        let pressed = ui.input(|i| i.pointer.any_pressed());
        let inside = ui
            .input(|i| i.pointer.interact_pos())
            .is_some_and(|q| menu.response.rect.contains(q) || r.contains(q));
        if self.out.len() > before || (pressed && !inside) {
            ui.data_mut(|d| d.remove::<&'static str>(open_id));
        }
        self.view_blocks.push(menu.response.rect);
    }

    fn big_button(&mut self, ui: &mut Ui, tool: &Tool, x: f32, y: f32, w: f32) {
        let r = Rect::from_min_size(pos2(x, y), vec2(w - 2.0, 72.0));
        let (ink, _) = self.tool_response(ui, tool, r);
        let g = ui.fonts_mut(|f| f.layout_no_wrap(big_label(tool.name), sans(12.0), ink));
        let p = ui.painter();
        icons::draw(p, pos2(r.center().x - 14.0, y + 6.0), 28.0, tool.icon, 1.25, ink);
        p.galley(pos2(r.center().x - g.size().x * 0.5, y + 36.0), g, ink);
    }

    fn grid_button(&mut self, ui: &mut Ui, tool: &Tool, x: f32, y: f32) {
        let r = Rect::from_min_size(pos2(x, y), vec2(ICON_W - 2.0, 26.0));
        let (ink, _) = self.tool_response(ui, tool, r);
        icons::draw(ui.painter(), pos2(x + 5.0, y + 4.0), 18.0, tool.icon, 1.5, ink);
    }

    fn small_button(&mut self, ui: &mut Ui, tool: &Tool, x: f32, y: f32, w: f32) {
        let r = Rect::from_min_size(pos2(x, y), vec2(w - 2.0, 26.0));
        let (ink, _) = self.tool_response(ui, tool, r);
        let p = ui.painter();
        icons::draw(p, pos2(x + 4.0, y + 5.0), 16.0, tool.icon, 1.5, ink);
        p.text(
            pos2(x + 26.0, r.center().y),
            Align2::LEFT_CENTER,
            tool.name,
            sans(12.0),
            ink,
        );
    }
}

#[cfg(test)]
mod document_tests {
    use super::*;

    /// With no part open, the Machine Builder's tools and every Finish stay on (its libraries
    /// need no document); a part's tools are off.
    #[test]
    fn the_machine_builder_and_finish_need_no_document() {
        let s = Shell::default();
        assert!(s.no_document());
        let t = |name, action| Tool {
            name,
            icon: "check",
            action: Some(action),
            on: false,
        };
        assert!(!s.needs_document(&t("Finish Machine Builder", Action::ExitEnv)));
        assert!(!s.needs_document(&t(
            "Check",
            Action::Machine(super::super::machine::MachineCmd::Check)
        )));
        assert!(s.needs_document(&t("Undo", Action::Undo)));
    }
}
