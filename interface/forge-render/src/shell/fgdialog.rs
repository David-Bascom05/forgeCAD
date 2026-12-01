//! A Forge part's ribbon tool as Inventor shows it: a dialog over the view with the feature's
//! icon and name, its choices as toggles, a selection row per pick (the one taking clicks lit),
//! its values with their units, OK, Cancel and +. Enter is OK and Esc Cancel; the status bar
//! says what to pick next. The part shows what OK would make while it's open.

use super::dialog::{DIALOG_W, FIELD_AT, dropdown, heading, pick_row, text_toggles, toggle_row};
use super::fg::FgAct;
use super::fgtool::{FgTool, SlotKind as K};
use super::theme::{medium, mono, sans, semi};
use super::{Shell, panel};
use crate::shell::placed::Placed;
use egui::{Align2, Rect, Sense, Stroke, pos2, vec2};
use forge_lang::values::Dim;

/// What a param is called in the dialog: Inventor's word for it.
pub fn param_label(kind: &str, name: &str) -> &'static str {
    match name {
        "d" if kind == "hole" => "Diameter",
        // a hole placed from two edges: how far in from each
        "d1" if kind == "hole" => "Distance 1",
        "d2" if kind == "hole" => "Distance 2",
        "d" if kind == "chamfer" => "Distance",
        "d2" if kind == "chamfer" => "Distance 2",
        "d" if matches!(kind, "plane" | "direct" | "offsetface" | "moveface") => "Offset",
        "d" => "Distance",
        "r" => "Radius",
        "t" => "Thickness",
        "t2" => "Thicker Wall",
        "k" if kind == "scale" => "Scale",
        "kx" => "Scale X",
        "ky" => "Scale Y",
        "kz" => "Scale Z",
        "ang" => "Angle",
        "n" => "Count",
        "step" => "Spacing",
        "n2" => "Count 2",
        "step2" => "Spacing 2",
        "taper" => "Taper",
        "depth" => "Depth",
        "point" => "Drill Point",
        "cbore_d" => "C'bore Dia",
        "cbore_depth" => "C'bore Depth",
        "csink_d" => "C'sink Dia",
        "csink_angle" => "C'sink Angle",
        "size" if kind == "cornerplate" => "Leg",
        "size" => "Height",
        "wrap" => "Wrap Radius",
        "width" if kind == "decal" => "Width",
        "turn" if kind == "decal" => "Rotate",
        "opacity" => "Opacity",
        "pitch" => "Pitch",
        "turns" => "Revolutions",
        "height" => "Height",
        "r_start" => "Start Radius",
        "r_end" => "End Radius",
        "k" => "K-Factor",
        "gap" => "Gap",
        "dx" => "Offset X",
        "dy" => "Offset Y",
        "turn" => "Turn",
        "corner_gap" => "Gap There",
        "corner_cut" => "Corner Cut",
        _ => "Value",
    }
}

/// The checkbox a value belongs to, when it's only asked for with it on.
fn needs(kind: &str, param: &str) -> Option<&'static str> {
    match (kind, param) {
        ("emboss", "wrap") => Some("wrap to cylinder"),
        _ => None,
    }
}

/// The words and values a form asks for only once a slot of theirs has picks: a weldment's
/// own corner (kind and gap) once its nodes are picked.
fn shown_only_with_picks(tool: &FgTool) -> Vec<&'static str> {
    let picked = |label: &str| tool.slots.iter().any(|s| s.label == label && !s.picks.is_empty());
    match tool.kind {
        "members" if !picked("Corner Points") => vec!["corner_at", "corner_gap"],
        _ => vec![],
    }
}

fn word_label(w: &str) -> &'static str {
    match w {
        "text" => "Text",
        "font" => "Font",
        "screw" => "Size",
        "fit" => "Fit",
        "spec" => "Thread",
        "length" => "Length",
        "file" => "File",
        "image" => "Image",
        "section" => "Section",
        "align" => "Align",
        "corner_at" => "Corner There",
        _ => "Value",
    }
}

fn flag_label(f: &str) -> String {
    let mut c = f.chars();
    c.next()
        .map_or(String::new(), |x| x.to_uppercase().chain(c).collect())
}

fn unit(kind: &str, name: &str, d: Dim) -> &'static str {
    if kind == "scale" && matches!(name, "k" | "kx" | "ky" | "kz") {
        // a factor: so many times the size
        return "×";
    }
    match d {
        Dim::Length => "mm",
        Dim::Angle => "deg",
        Dim::Count => "ul",
        _ => "",
    }
}

/// What the ribbon calls a tool kind, in the dialog's title.
pub fn title(kind: &str) -> &'static str {
    match kind {
        "pattern" => "Rectangular Pattern",
        "circular" => "Circular Pattern",
        "mirror" => "Mirror",
        "sketchpattern" => "Sketch Driven Pattern",
        "emboss" => "Emboss",
        "import" => "Import",
        "decal" => "Decal",
        "split" => "Split",
        "thicken" => "Thicken/Offset",
        "direct" => "Direct Edit",
        "deleteface" => "Delete Face",
        "replaceface" => "Replace Face",
        "offsetface" => "Offset Face",
        "moveface" => "Move Face",
        "facefillet" => "Face Fillet",
        "movebody" => "Move Bodies",
        "copybody" => "Copy Bodies",
        "scale" => "Scale Bodies",
        "plane" => "Work Plane",
        "axis" => "Work Axis",
        "point" => "Work Point",
        "ucs" => "UCS",
        "extrude" => "Extrude",
        "revolve" => "Revolve",
        "hole" => "Hole",
        "fillet" => "Fillet",
        "chamfer" => "Chamfer",
        "shell" => "Shell",
        "draft" => "Face Draft",
        "thread" => "Thread",
        "combine" => "Combine",
        "sweep" => "Sweep",
        "loft" => "Loft",
        "coil" => "Coil",
        "rib" => "Rib",
        "sheet" => "Sheet",
        "flange" => "Flange",
        "cutout" => "Cutout",
        "unfold" => "Unfold",
        "members" => "Structural Members",
        "endtrim" => "End Trim",
        "endcap" => "End Cap",
        "cornerplate" => "Corner Plate",
        _ => "Feature",
    }
}

/// The icon a tool kind shows.
pub fn tool_icon(kind: &str) -> &'static str {
    match kind {
        "pattern" => "rect",
        "circular" => "circular",
        "mirror" => "mirror",
        "sketchpattern" => "sketchpattern",
        "emboss" => "emboss",
        "import" => "file",
        "decal" => "decal",
        "direct" | "moveface" => "move",
        "deleteface" => "delete",
        "replaceface" => "replaceface",
        "offsetface" => "offset",
        "facefillet" => "fillet",
        "movebody" => "move",
        "copybody" => "copybody",
        "members" => "member",
        k => panel::icon(k),
    }
}

/// Where a tool's field's Measure... leaves its parameter for the shell to take.
const MEASURE_PARAM: &str = "measure-into-param";

/// A value: its word, its field, its unit; `measure`, the parameter Measure... can fill.
#[allow(clippy::too_many_arguments)]
fn value_row(
    ui: &mut egui::Ui,
    t: &super::theme::Theme,
    label: &str,
    text: &mut String,
    unit: &str,
    name: String,
    measure: Option<&'static str>,
    places: &mut Vec<(String, Rect)>,
) -> egui::Response {
    let (row, _) = ui.allocate_exact_size(vec2(DIALOG_W, 30.0), Sense::hover());
    ui.painter().text(
        pos2(row.left(), row.center().y),
        Align2::LEFT_CENTER,
        label,
        sans(13.0),
        t.ink,
    );
    let field = Rect::from_min_size(
        pos2(row.left() + FIELD_AT, row.top() + 2.0),
        vec2(DIALOG_W - FIELD_AT, 26.0),
    );
    let edit = ui.put(
        field,
        egui::TextEdit::singleline(text)
            .id(field_id(&name))
            .font(mono(13.0))
            .desired_width(field.width() - 14.0)
            .margin(vec2(7.0, 5.0)),
    );
    // as Inventor's value fields: Measure, and the value measured goes in
    if let Some(param) = measure {
        edit.context_menu(|ui| {
            if ui
                .button(egui::RichText::new("Measure...").font(sans(12.0)))
                .clicked()
            {
                ui.ctx()
                    .data_mut(|d| d.insert_temp(egui::Id::unique(MEASURE_PARAM), param));
                ui.close();
            }
        });
    }
    let bare = text.trim().parse::<f64>().is_ok();
    if bare && !unit.is_empty() {
        ui.painter().text(
            pos2(field.right() - 7.0, field.center().y),
            Align2::RIGHT_CENTER,
            unit,
            mono(11.0),
            t.ink2,
        );
    }
    places.push((name, field));
    edit
}

/// A value field's id: by its place name, so focus can be put in it.
fn field_id(name: &str) -> egui::Id {
    egui::Id::unique(("fg-field", name))
}

/// Focus where the user acts first (STANDARD §9). A dialog with no pick to make: its first
/// field, its text selected, as it opens. A pick-first one: the pick, keys to the view; but a
/// digit typed with nothing focused starts the entry in its first number field (pick the edges,
/// type 2, Enter).
/// What a digit handed to a field replaced: Esc puts it back (STANDARD §9).
#[derive(Clone)]
struct DigitUndo {
    id: egui::Id,
    param: &'static str,
    was: String,
}

fn undo_key() -> egui::Id {
    egui::Id::unique("fg-digit-undo")
}

/// Esc in the field a digit started: its old value back, the keys back to the view (the pick
/// slot still takes picks), the dialog left open. Whether it was that Esc.
pub(super) fn digit_escape(ctx: &egui::Context, tool: &mut FgTool) -> bool {
    let Some(u) = ctx.data(|d| d.get_temp::<DigitUndo>(undo_key())) else {
        return false;
    };
    // (egui has already taken the focus from the field for this Esc; the undo is kept only while
    // the field held it, focus_first drops it once it's left)
    ctx.data_mut(|d| d.remove::<DigitUndo>(undo_key()));
    if let Some(p) = tool.params.iter_mut().find(|p| p.name == u.param) {
        p.text = u.was;
    }
    ctx.memory_mut(|m| m.surrender_focus(u.id));
    true
}

fn focus_first(ctx: &egui::Context, tool: &FgTool) {
    let hide = shown_only_with_picks(tool);
    let Some(p) = tool
        .params
        .iter()
        .find(|p| needs(tool.kind, p.name).is_none() && !hide.contains(&p.name))
    else {
        return;
    };
    let id = field_id(&format!("fg:tool:param:{}", p.name));
    let free = ctx.memory(|m| m.focused().is_none());
    // a digit alone: not mid-drag, no other key or modifier held
    let digit = || {
        ctx.input(|i| {
            use egui::Key as K;
            let alone = !i.pointer.any_down()
                && !(i.modifiers.ctrl || i.modifiers.command || i.modifiers.alt)
                && i.keys_down.iter().all(|k| {
                    matches!(
                        k,
                        K::Num0
                            | K::Num1
                            | K::Num2
                            | K::Num3
                            | K::Num4
                            | K::Num5
                            | K::Num6
                            | K::Num7
                            | K::Num8
                            | K::Num9
                            | K::Period
                            | K::Minus
                    )
                });
            alone
                && i.events.iter().any(|e| {
                    matches!(e, egui::Event::Text(s)
                    if s.starts_with(|c: char| c.is_ascii_digit() || c == '.' || c == '-'))
                })
        })
    };
    // the field a digit started, left (Enter, a click): nothing to put back
    if ctx
        .data(|d| d.get_temp::<DigitUndo>(undo_key()))
        .is_some_and(|u| ctx.memory(|m| m.focused()) != Some(u.id))
    {
        ctx.data_mut(|d| d.remove::<DigitUndo>(undo_key()));
    }
    let handed = free && !tool.slots.is_empty() && digit();
    if handed {
        let u = DigitUndo {
            id,
            param: p.name,
            was: p.text.clone(),
        };
        ctx.data_mut(|d| d.insert_temp(undo_key(), u));
    }
    if tool.slots.is_empty() {
        super::dialog::focus_on_open(ctx, "fg-dialog", id, &p.text);
    } else if handed {
        ctx.memory_mut(|m| m.request_focus(id));
        // the text selected: what's typed replaces it
        let mut s = egui::text_edit::TextEditState::load(ctx, id).unwrap_or_default();
        let n = p.text.chars().count();
        s.cursor.set_char_range(Some(egui::text::CCursorRange::two(
            egui::text::CCursor::new(0),
            egui::text::CCursor::new(n),
        )));
        s.store(ctx, id);
    }
}

/// A chip: a pick to take back out, or a choice to take.
pub(super) fn chip(ui: &mut egui::Ui, t: &super::theme::Theme, text: &str, on: bool) -> egui::Response {
    let g = ui.fonts_mut(|f| f.layout_no_wrap(text.to_string(), mono(11.0), t.ink));
    let (r, resp) = ui.allocate_exact_size(g.size() + vec2(12.0, 8.0), Sense::click());
    // chosen: the selection's blue with the accent's edge, plain to tell from the rest
    let fill = if on {
        t.selection
    } else if resp.hovered() {
        t.hover
    } else {
        t.raised
    };
    ui.painter().rect_filled(r, 3.0, fill);
    let edge = if on { t.accent } else { t.line };
    ui.painter()
        .rect_stroke(r, 3.0, Stroke::new(1.0, edge), egui::StrokeKind::Inside);
    ui.painter()
        .galley(r.min + vec2(6.0, 4.0), g, if on { t.on_ink } else { t.ink });
    resp
}

/// What a slot can take that the view can't give: sketch entities, features, origin planes.
fn choices_for(fg: &super::fg::FgPanel, kind: K) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    // a feature by what makes it: a work feature's call says what it is
    let made_by = |f: &super::fg::FeatRow| -> String {
        if f.kind != "work" {
            return f.kind.clone();
        }
        let head = format!("{} = ", f.id);
        fg.source
            .lines()
            .find_map(|l| l.trim_start().strip_prefix(&head))
            .and_then(|r| r.split('(').next())
            .unwrap_or("work")
            .to_string()
    };
    let of_kind = |ks: &[&str]| -> Vec<String> {
        fg.feats
            .iter()
            .filter(|f| ks.contains(&made_by(f).as_str()))
            .map(|f| f.id.clone())
            .collect()
    };
    for sk in &fg.sketches {
        match kind {
            // curves that cross: no whole profile, but each face they bound (by a point in it)
            K::Profile | K::Profiles if !sk.faces.is_empty() => {
                out.extend(sk.faces.iter().map(|f| f.0.clone()));
            }
            K::Profile | K::Profiles => {
                out.push(sk.id.clone());
                out.extend(sk.closed.iter().cloned());
            }
            K::Line => out.extend(sk.lines.iter().cloned()),
            K::Path => {
                out.extend(sk.lines.iter().cloned());
                out.extend(sk.curves.iter().cloned());
                out.extend(sk.closed.iter().cloned());
            }
            K::Points => out.extend(sk.points.iter().cloned()),
            K::Point => out.extend(sk.points.iter().filter(|p| !p.ends_with(".points")).cloned()),
            K::Dir => out.extend(sk.lines.iter().map(|l| format!("{l}.dir"))),
            K::Axis | K::RevAxis => out.extend(sk.lines.iter().cloned()),
            K::Plane | K::UpTo | K::TrimTo => out.push(sk.id.clone()),
            _ => {}
        }
    }
    match kind {
        K::Plane => {
            out.extend(["xy", "xz", "yz"].map(String::from));
            out.extend(of_kind(&["workplane", "ucs"]));
        }
        K::UpTo => out.extend(of_kind(&["workplane"])),
        K::Member | K::Members => out.extend(of_kind(&["member"])),
        K::TrimTo => {
            out.extend(["xy", "xz", "yz"].map(String::from));
            out.extend(of_kind(&["workplane", "member"]));
        }
        K::Axis | K::RevAxis => {
            // a revolve turns about the origin's axes too
            if kind == K::RevAxis {
                out.extend(["X", "Y", "Z"].map(String::from));
            }
            out.extend(of_kind(&["workaxis"]));
            out.extend(
                of_kind(&["revolve", "hole", "coil", "extrude"])
                    .into_iter()
                    .map(|f| format!("{f}.axis")),
            );
        }
        K::Dir => out.extend(of_kind(&["workaxis"])),
        K::Point | K::Points => out.extend(of_kind(&["workpoint"])),
        K::Feature | K::Features => {
            let sketches: Vec<&str> = fg.sketches.iter().map(|s| s.id.as_str()).collect();
            out.extend(
                super::fg::statements(&fg.feats)
                    .into_iter()
                    .filter(|s| !sketches.contains(&s.as_str())),
            );
        }
        _ => {}
    }
    out
}

/// A choice's toggles: big ones with icons for a few items, two rows of words for many.
fn choice_row(
    ui: &mut egui::Ui,
    t: &super::theme::Theme,
    c: &super::fgtool::Choice,
    titled: bool,
    places: &mut Vec<(String, Rect)>,
) -> Option<usize> {
    let name = format!("fg:tool:choice:{}", c.name);
    if titled {
        heading(ui, c.name, t);
    }
    if c.items.len() <= 5 {
        let items: Vec<(&str, &str, bool)> = c
            .items
            .iter()
            .enumerate()
            .map(|(k, (w, icon))| (*icon, *w, k == c.on))
            .collect();
        return toggle_row(ui, t, &items, &name, places);
    }
    let items: Vec<(&str, bool)> = c
        .items
        .iter()
        .enumerate()
        .map(|(k, (w, _))| (*w, k == c.on))
        .collect();
    let (a, b) = items.split_at(items.len().div_ceil(2));
    let first = text_toggles(ui, t, a, &name, places);
    // a second row of its own ids, its places under the choice's name
    let n = places.len();
    let second = text_toggles(ui, t, b, &format!("{name}+"), places).map(|k| k + a.len());
    for p in &mut places[n..] {
        p.0 = p.0.replacen(&format!("{name}+"), &name, 1);
    }
    first.or(second)
}

/// What the dialog was asked to do this frame.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Asked {
    Nothing,
    Ok,
    Again,
    Cancel,
}

impl Shell {
    /// The open Forge tool's dialog, over the view's top left.
    pub(super) fn fg_dialog(&mut self, ctx: &egui::Context) {
        // a field's Measure... last frame
        if let Some(param) = ctx.data_mut(|d| d.remove_temp::<&'static str>(egui::Id::unique(MEASURE_PARAM)))
        {
            self.measure_into_param(param);
        }
        let t = self.theme;
        let Some(mut fg) = self.fg.take() else { return };
        let Some(mut tool) = fg.tool.take() else {
            self.fg = Some(fg);
            return;
        };
        let frame = super::theme::panel_frame(&t);
        let v = self.view_rect;
        let mut places: Vec<(String, Rect)> = Vec::new();
        let mut asked = Asked::Nothing;
        let shown = egui::Window::new(title(tool.kind))
            .id(egui::Id::unique("fg-tool-dialog"))
            .title_bar(false)
            .collapsible(false)
            .resizable(false)
            .movable(true)
            // over the browser, as Inventor's property panel stands, the view left clear
            .default_pos(pos2(4.0, v.top() + 4.0))
            .fixed_size(vec2(DIALOG_W, 0.0))
            .frame(frame)
            .constrain_to(super::dialog_area(ctx))
            .show_placed(ctx, &mut places, |ui, places| {
                ui.spacing_mut().item_spacing.y = 6.0;
                asked = Self::fg_dialog_body(ui, &t, &fg, &mut tool, places);
            });
        if let Some(r) = shown {
            self.view_blocks.push(r.response.rect);
            places.push(("fg:dialog".into(), r.response.rect));
        }
        // Enter is OK, wherever the keyboard is
        if asked == Asked::Nothing && ctx.input(|i| i.key_pressed(egui::Key::Enter)) && !self.menu_open() {
            asked = Asked::Ok;
        }
        // what the live preview refuses is held, as the dialog says why
        if tool.note.is_some() && matches!(asked, Asked::Ok | Asked::Again) {
            asked = Asked::Nothing;
        }
        match asked {
            Asked::Ok | Asked::Again => match tool.text() {
                Ok(text) => {
                    tool.again = asked == Asked::Again;
                    fg.out.push(FgAct::Tool(tool.op(text)));
                }
                Err(e) => tool.error = Some(e),
            },
            Asked::Cancel => {
                self.status.clear();
                self.places.extend(places);
                self.fg = Some(fg);
                return;
            }
            Asked::Nothing => {}
        }
        self.status = match &tool.error {
            Some(e) => e.text(),
            None => tool.prompt(),
        };
        fg.tool = Some(tool);
        self.places.extend(places);
        self.fg = Some(fg);
    }

    /// Edit Occurrence: the call's params as fields, OK writes the call (one SetArg).
    pub(super) fn occ_dialog(&mut self, ctx: &egui::Context) {
        let t = self.theme;
        let Some(fg) = &mut self.fg else { return };
        let Some(mut e) = fg.occ_edit.take() else { return };
        let frame = egui::Frame::new()
            .fill(t.surface)
            .stroke(Stroke::new(1.0, t.line))
            .corner_radius(6)
            .inner_margin(12);
        let v = self.view_rect;
        let mut done = None;
        let shown = egui::Window::new("Edit Occurrence")
            .id(egui::Id::unique("fg-occ-edit"))
            .title_bar(false)
            .collapsible(false)
            .resizable(false)
            .default_pos(pos2(4.0, v.top() + 4.0))
            .fixed_size(vec2(DIALOG_W, 0.0))
            .frame(frame)
            .constrain_to(super::dialog_area(ctx))
            .show_fit(ctx, |ui| {
                ui.label(egui::RichText::new(format!("Edit Occurrence {}", e.occ)).font(semi(14.0)));
                ui.label(
                    egui::RichText::new(format!("of {}: empty fields take the default", e.component))
                        .font(sans(12.0))
                        .color(t.ink2),
                );
                for f in &mut e.fields {
                    ui.horizontal(|ui| {
                        ui.add_sized(
                            vec2(90.0, 20.0),
                            egui::Label::new(egui::RichText::new(&f.name).font(mono(12.0))),
                        );
                        ui.add(
                            egui::TextEdit::singleline(&mut f.text)
                                .hint_text(&f.default)
                                .font(mono(12.0))
                                .desired_width(DIALOG_W - 110.0),
                        );
                    });
                }
                ui.horizontal(|ui| {
                    if ui.button("OK").clicked() {
                        done = Some(true);
                    }
                    if ui.button("Cancel").clicked() {
                        done = Some(false);
                    }
                });
            });
        if let Some(r) = shown {
            self.view_blocks.push(r.response.rect);
            self.places.push(("fg:occ-edit".into(), r.response.rect));
        }
        // (Esc: `escape_one_level` closes it)
        match done {
            Some(true) => fg.out.push(FgAct::Apply(e.op())),
            Some(false) => {}
            None => fg.occ_edit = Some(e),
        }
    }

    pub(super) fn fg_dialog_body(
        ui: &mut egui::Ui,
        t: &super::theme::Theme,
        fg: &super::fg::FgPanel,
        tool: &mut FgTool,
        places: &mut Vec<(String, Rect)>,
    ) -> Asked {
        // the feature, by its icon and name; its id beside
        let (head, _) = ui.allocate_exact_size(vec2(DIALOG_W, 30.0), Sense::hover());
        super::icons::draw(
            ui.painter(),
            head.left_top() + vec2(0.0, 3.0),
            24.0,
            tool_icon(tool.kind),
            1.5,
            t.ink,
        );
        let head_text = match &tool.edit {
            Some(_) => format!("Edit {}", title(tool.kind)),
            None => title(tool.kind).to_string(),
        };
        // a feature of a component's definition: every occurrence changes with it
        let def = tool
            .edit
            .as_deref()
            .and_then(|id| id.split_once('.'))
            .map(|x| x.0)
            .filter(|c| fg.feats.iter().any(|f| f.id == *c && f.kind == "component"));
        ui.painter().text(
            pos2(head.left() + 32.0, head.center().y),
            Align2::LEFT_CENTER,
            head_text,
            semi(14.0),
            t.ink,
        );
        // an edit keeps its name: what reads it reads it by that name (the browser renames)
        let name_at = Rect::from_min_size(pos2(head.right() - 92.0, head.top() + 3.0), vec2(92.0, 24.0));
        ui.put(
            name_at,
            egui::TextEdit::singleline(&mut tool.name)
                .font(mono(11.0))
                .desired_width(80.0)
                .margin(vec2(5.0, 4.0))
                .interactive(tool.edit.is_none()),
        );
        places.push(("fg:tool:name".into(), name_at));
        if let Some(c) = def {
            let n = fg
                .asm
                .as_ref()
                .map_or(0, |a| super::occedit::occurrences(&a.occ, c));
            ui.label(
                egui::RichText::new(format!(
                    "Editing {c} ({}): every occurrence changes",
                    super::fg::plural(n, "occurrence")
                ))
                .font(sans(12.0))
                .color(t.ink2),
            );
        }

        // the choice that shapes the form first, as Inventor's big toggles
        let mut chose = None;
        // what the feature is (a method, a fillet's type) comes first; how it goes, after its picks
        let kind = tool.kind;
        let top = move |c: &super::fgtool::Choice| {
            matches!(c.name, "Method" | "Pattern" | "Action" | "Motion")
                || (kind == "fillet" && c.name == "Type")
                || (kind == "decal" && c.name == "Map")
        };
        for c in tool.choices.iter().filter(|c| top(c)) {
            if let Some(k) = choice_row(ui, t, c, false, places) {
                chose = Some((c.name, k));
            }
        }

        focus_first(ui.ctx(), tool);
        ui.add_space(2.0);
        heading(ui, "Input Geometry", t);
        let mut activate = None;
        let mut gone = None;
        let mut take = None;
        for (k, s) in tool.slots.iter().enumerate() {
            let waiting = tool.active == k;
            let label = if s.optional {
                format!("{} (optional)", s.label)
            } else {
                s.label.to_string()
            };
            let clicked = pick_row(ui, &label, s.picks.len(), waiting, s.kind.prompt(), t, places);
            if let Some(r) = places.last().map(|p| p.1) {
                places.push((format!("fg:tool:slot:{}", s.label), r));
            }
            if clicked {
                activate = Some(k);
            }
            // what's picked, each taken back out by its ×; what can be chosen, under the one
            // taking picks
            if !s.picks.is_empty() || waiting {
                ui.horizontal_wrapped(|ui| {
                    ui.set_max_width(DIALOG_W);
                    ui.spacing_mut().item_spacing = vec2(4.0, 4.0);
                    for (i, p) in s.picks.iter().enumerate() {
                        let r = chip(ui, t, &format!("{p}  ×"), true);
                        places.push((format!("fg:tool:pick:{}:{i}", s.label), r.rect));
                        if r.clicked() {
                            gone = Some((k, i));
                        }
                    }
                    if waiting {
                        for c in choices_for(fg, s.kind) {
                            if s.picks.contains(&c) {
                                continue;
                            }
                            let r = chip(ui, t, &c, false);
                            places.push((format!("fg:choice:{}:{c}", s.label), r.rect));
                            if r.clicked() {
                                take = Some((k, c));
                            }
                        }
                    }
                });
            }
        }
        if let Some(k) = activate {
            tool.active = k;
        }
        if let Some((k, i)) = gone {
            tool.slots[k].picks.remove(i);
        }
        if let Some((k, c)) = take {
            tool.active = k;
            tool.take(Ok(c));
        }

        if !tool.params.is_empty() || !tool.words.is_empty() || !tool.flags.is_empty() {
            heading(ui, "Behavior", t);
        }
        for c in tool.choices.iter().filter(|c| !top(c)) {
            if let Some(k) = choice_row(ui, t, c, true, places) {
                chose = Some((c.name, k));
            }
        }
        let options = tool.options.clone();
        let hide = shown_only_with_picks(tool);
        for (w, text) in tool.words.iter_mut().filter(|w| !hide.contains(&w.0)) {
            match options.iter().find(|o| o.0 == *w) {
                Some((_, items)) if !items.is_empty() => {
                    let rows: Vec<(String, String, bool)> =
                        items.iter().map(|i| (i.clone(), i.clone(), false)).collect();
                    let before = ui.min_rect().bottom();
                    if let Some(v) = dropdown(ui, t, word_label(w), text, &rows) {
                        *text = v;
                    }
                    let r = Rect::from_min_max(
                        pos2(ui.min_rect().left() + FIELD_AT, before),
                        pos2(ui.min_rect().left() + DIALOG_W, ui.min_rect().bottom()),
                    );
                    places.push((format!("fg:tool:word:{w}"), r));
                }
                _ => {
                    value_row(
                        ui,
                        t,
                        word_label(w),
                        text,
                        "",
                        format!("fg:tool:word:{w}"),
                        None,
                        places,
                    );
                }
            }
        }
        let kind = tool.kind;
        let flags = tool.flags.clone();
        let row = |ui: &mut egui::Ui, p: &mut super::fgtool::ToolParam, places: &mut Vec<(String, Rect)>| {
            // a decal's opacity reads as a percentage; its angle in degrees' sign
            let percent = super::fgtool::percent(kind, p.name);
            let shown_unit = if percent {
                "%"
            } else if kind == "decal" && p.dim == Dim::Angle {
                "°"
            } else {
                unit(kind, p.name, p.dim)
            };
            let r = value_row(
                ui,
                t,
                param_label(kind, p.name),
                &mut p.text,
                shown_unit,
                format!("fg:tool:param:{}", p.name),
                matches!(p.dim, Dim::Length | Dim::Angle).then_some(p.name),
                places,
            );
            if percent {
                r.on_hover_text("0 % = invisible, 100 % = opaque");
            }
        };
        for p in tool
            .params
            .iter_mut()
            .filter(|p| needs(kind, p.name).is_none() && !hide.contains(&p.name))
        {
            row(ui, p, places);
        }
        for (f, on) in &mut tool.flags {
            let r = ui.checkbox(
                on,
                egui::RichText::new(flag_label(f)).font(sans(13.0)).color(t.ink),
            );
            places.push((format!("fg:tool:flag:{f}"), r.rect));
        }
        // a value only its checkbox asks for, under it while it's on
        for p in tool.params.iter_mut() {
            if let Some(f) = needs(kind, p.name)
                && flags.iter().any(|x| x.0 == f && x.1)
            {
                row(ui, p, places);
            }
        }
        if let Some((name, k)) = chose {
            tool.choose(name, k);
        }
        // a decal is appearance: say what it leaves alone
        if kind == "decal" {
            ui.label(
                egui::RichText::new("Appearance only: STEP and STL exports are unchanged")
                    .font(sans(12.0))
                    .color(t.ink2),
            );
        }

        if let Some(e) = &tool.error {
            ui.label(egui::RichText::new(e.text()).font(sans(12.0)).color(t.error));
        }
        if let Some(n) = &tool.note {
            ui.label(egui::RichText::new(n).font(sans(12.0)).color(t.error));
        }

        // OK and Cancel at the right, + (OK, then another) at the left, as Inventor has them
        ui.add_space(4.0);
        let (row, _) = ui.allocate_exact_size(vec2(DIALOG_W, 28.0), Sense::hover());
        let mut asked = Asked::Nothing;
        let buttons = [
            (
                "+",
                Rect::from_min_size(row.left_top(), vec2(28.0, 28.0)),
                "fg:tool:again",
                Asked::Again,
            ),
            (
                "OK",
                Rect::from_min_size(pos2(row.right() - 156.0, row.top()), vec2(74.0, 28.0)),
                "fg:tool:ok",
                Asked::Ok,
            ),
            (
                "Cancel",
                Rect::from_min_size(pos2(row.right() - 76.0, row.top()), vec2(76.0, 28.0)),
                "fg:tool:cancel",
                Asked::Cancel,
            ),
        ];
        for (word, r, name, what) in buttons {
            // an edit is one feature: no + for another after it
            if what == Asked::Again && tool.edit.is_some() {
                continue;
            }
            let held = what != Asked::Cancel && tool.note.is_some();
            let resp = ui.interact(
                r,
                ui.scope_id().with(name),
                if held { Sense::hover() } else { Sense::click() },
            );
            let ok = what == Asked::Ok;
            let fill = if held {
                t.raised
            } else if ok {
                if resp.hovered() {
                    t.accent.gamma_multiply(1.15)
                } else {
                    t.accent
                }
            } else if resp.hovered() {
                t.hover
            } else {
                t.raised
            };
            let r1 = super::theme::R1;
            ui.painter().rect_filled(r, r1, fill);
            if !(ok && !held) {
                ui.painter()
                    .rect_stroke(r, r1, Stroke::new(1.0, t.line), egui::StrokeKind::Inside);
            }
            ui.painter().text(
                r.center(),
                Align2::CENTER_CENTER,
                word,
                if ok && !held { medium(13.0) } else { sans(13.0) },
                if held {
                    t.ink2
                } else if ok {
                    egui::Color32::WHITE
                } else {
                    t.ink
                },
            );
            let resp = if what == Asked::Again {
                resp.on_hover_text("OK, then another")
            } else {
                resp
            };
            places.push((name.into(), r));
            if resp.clicked() {
                asked = what;
            }
        }
        asked
    }
}

/// The screw sizes a hole or thread is sized from: the one place the tables are read, so the
/// stdparts tables take over here.
pub fn hole_sizes() -> Vec<String> {
    forge_model::standard::SCREWS
        .iter()
        .map(|s| s.name.to_string())
        .collect()
}

/// The clearance fits a hole may take (ISO 273's close, normal and loose).
pub fn hole_fits() -> Vec<String> {
    ["close", "normal", "loose"].map(String::from).to_vec()
}

/// The lists a tool's words choose from: fonts and solids beside the part, screw sizes and fits.
pub fn offer_lists(t: &mut FgTool, dir: Option<&std::path::Path>) {
    let beside = |exts: &[&str]| -> Vec<String> {
        let mut v: Vec<String> = dir
            .and_then(|d| forge_dirs::fs::read_dir(d).ok())
            .into_iter()
            .flatten()
            .filter_map(|e| e.ok()?.file_name().into_string().ok())
            .filter(|n| {
                n.rsplit_once('.')
                    .is_some_and(|(_, x)| exts.contains(&x.to_ascii_lowercase().as_str()))
            })
            .collect();
        v.sort();
        v
    };
    let screws = hole_sizes();
    // every list, whether or not the form has its word yet: a choice may bring it in
    t.offer("font", beside(&["ttf", "otf"]));
    t.offer("image", beside(forge_lang::decal::IMAGE_KINDS));
    t.offer(
        "file",
        beside(&[
            "step", "stp", "brep", "igs", "iges", "x_t", "x_b", "xmt_txt", "xmt_bin",
        ]),
    );
    t.offer("screw", screws.clone());
    t.offer("spec", screws);
    t.offer("fit", hole_fits());
    // a weldment's section from the library, where its pierce point sits, a picked node's corner
    t.offer("section", forge_lang::weld::designations());
    t.offer("align", super::fgtool::ALIGNS.map(String::from).to_vec());
    t.offer("corner_at", super::fgtool::CORNERS.map(String::from).to_vec());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_scale_factor_is_named_and_shown_as_times() {
        assert_eq!(param_label("scale", "k"), "Scale");
        assert_eq!(param_label("sheet", "k"), "K-Factor");
        assert_eq!(param_label("shell", "t2"), "Thicker Wall");
        for n in ["k", "kx", "ky", "kz"] {
            assert_eq!(unit("scale", n, Dim::Ratio), "×");
        }
        assert_eq!(unit("sheet", "k", Dim::Ratio), "");
        assert_eq!(unit("shell", "t2", Dim::Length), "mm");
    }
}
