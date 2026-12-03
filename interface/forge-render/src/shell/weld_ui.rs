//! Weldments in the app: the cut list as its panel shows it and CSV writes it (the `cutlist`
//! query's rows: identical members on one row, then the plates), and the Weldments tab's tools.

use super::Shell;
use super::fgasm::{dialog_frame, dialog_head};
use super::placed::Placed as _;
use super::theme::{self, S1, S2, S3};
use egui::{Color32, Rect, RichText, Ui, pos2, vec2};
use forge_math::ipow::Powi as _;

/// One row of the cut list: identical members (section, lengths and end cuts, either way round).
#[derive(Clone, Debug, PartialEq)]
pub struct CutLine {
    pub qty: usize,
    pub section: String,
    /// The section's family in words (`tube`, `angle`).
    pub kind: String,
    /// Along the path between the end cuts.
    pub length: f64,
    /// Long point to long point (straight members).
    pub overall: Option<f64>,
    /// An arc member's radius and the degrees it turns between its end cuts.
    pub arc: Option<(f64, f64)>,
    /// Each end in words: `square`, `45 deg`, `cope to frame[0]`.
    pub ends: [String; 2],
    pub members: Vec<String>,
}

/// An end cap or a corner plate.
#[derive(Clone, Debug, PartialEq)]
pub struct PlateLine {
    pub id: String,
    pub kind: String,
    pub t: f64,
    pub area: f64,
    pub on: Vec<String>,
}

/// A part's cut list: none when it has no members or plates.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CutList {
    pub lines: Vec<CutLine>,
    pub plates: Vec<PlateLine>,
}

fn round(x: f64, places: i32) -> f64 {
    let k = 10f64.ipow(places);
    (x * k).round() / k
}

fn num(x: f64, places: i32) -> String {
    forge_lang::values::fmt(round(x, places))
}

impl CutList {
    /// The part's weldments as the `cutlist` query groups them.
    pub fn of(w: &forge_lang::weld::Welds) -> CutList {
        let lines = forge_lang::weld::cutlist(w)
            .into_iter()
            .map(|r| {
                let end = |s: usize| {
                    if !r.copes[s].is_empty() {
                        return format!("cope to {}", r.copes[s].join(", "));
                    }
                    let cuts: Vec<String> = r.cut.ends[s]
                        .iter()
                        .filter(|e| e.angle > 1e-9)
                        .map(|e| format!("{} deg", num(e.angle, 2)))
                        .collect();
                    if cuts.is_empty() {
                        "square".into()
                    } else {
                        cuts.join(" + ")
                    }
                };
                CutLine {
                    qty: r.members.len(),
                    section: r.section.clone(),
                    kind: r.kind.to_string(),
                    length: r.cut.length,
                    overall: r.cut.overall,
                    arc: r.cut.arc,
                    ends: [end(0), end(1)],
                    members: r.members.clone(),
                }
            })
            .collect();
        let plates = w
            .plates
            .iter()
            .map(|p| PlateLine {
                id: p.id.clone(),
                kind: p.kind.to_string(),
                t: p.t,
                area: p.area,
                on: p.on.clone(),
            })
            .collect();
        CutList { lines, plates }
    }

    pub fn is_empty(&self) -> bool {
        self.lines.is_empty() && self.plates.is_empty()
    }

    /// As CSV: a header, a row per cut-list line, then a row per plate. Lengths in mm, angles
    /// in degrees; a field with a comma or a quote is quoted.
    pub fn csv(&self) -> String {
        let field = |s: &str| {
            if s.contains([',', '"', '\n']) {
                format!("\"{}\"", s.replace('"', "\"\""))
            } else {
                s.to_string()
            }
        };
        let mut out = String::from(
            "item,qty,section,kind,length_mm,overall_mm,arc_radius_mm,arc_deg,start,end,members\n",
        );
        for (k, l) in self.lines.iter().enumerate() {
            let row = [
                (k + 1).to_string(),
                l.qty.to_string(),
                l.section.clone(),
                l.kind.clone(),
                num(l.length, 3),
                l.overall.map_or(String::new(), |o| num(o, 3)),
                l.arc.map_or(String::new(), |a| num(a.0, 3)),
                l.arc.map_or(String::new(), |a| num(a.1, 2)),
                l.ends[0].clone(),
                l.ends[1].clone(),
                l.members.join(" "),
            ];
            let row: Vec<String> = row.iter().map(|s| field(s)).collect();
            out.push_str(&row.join(","));
            out.push('\n');
        }
        if !self.plates.is_empty() {
            out.push_str("\nplate,kind,t_mm,area_mm2,on\n");
            for p in &self.plates {
                let row = [
                    p.id.clone(),
                    p.kind.clone(),
                    num(p.t, 3),
                    num(p.area, 3),
                    p.on.join(" "),
                ];
                let row: Vec<String> = row.iter().map(|s| field(s)).collect();
                out.push_str(&row.join(","));
                out.push('\n');
            }
        }
        out
    }
}

/// Where a part's cut list is written: beside it, `NAME-cutlist.csv`.
pub fn csv_path(part: &str) -> std::path::PathBuf {
    let p = std::path::Path::new(part);
    let stem = p
        .file_stem()
        .map_or("part".into(), |s| s.to_string_lossy().to_string());
    p.with_file_name(format!("{stem}-cutlist.csv"))
}

/// The section library by family, in its order: `SHS` and its sizes (`40x40x3`, ..).
pub fn library() -> Vec<(String, Vec<String>)> {
    let mut out: Vec<(String, Vec<String>)> = Vec::new();
    for d in forge_lang::weld::designations() {
        let (fam, size) = split_designation(&d);
        match out.iter_mut().find(|f| f.0 == fam) {
            Some(f) => f.1.push(size.to_string()),
            None => out.push((fam.to_string(), vec![size.to_string()])),
        }
    }
    out
}

/// A designation's family and size: `SHS 40x40x3` is `SHS`, `40x40x3`.
pub fn split_designation(d: &str) -> (&str, &str) {
    let d = d.trim();
    match d.find(|c: char| c.is_ascii_digit()) {
        Some(k) => (d[..k].trim(), d[k..].trim()),
        None => (d, ""),
    }
}

/// Whether text names a section of the library (as it writes it).
pub fn is_designation(d: &str) -> bool {
    forge_lang::weld::designations().iter().any(|x| x == d.trim())
}

/// A family in words, for the picker's hover.
pub fn family_words(f: &str) -> &'static str {
    match f {
        "SHS" => "Square hollow section (EN 10219-2)",
        "RHS" => "Rectangular hollow section (EN 10219-2)",
        "CHS" => "Circular hollow section (EN 10219-2)",
        "L" => "Angle (EN 10056-1)",
        "UPE" => "Parallel-flange channel (EN 10365)",
        "IPE" => "I-beam (EN 10365)",
        "FB" => "Flat bar (EN 10058)",
        _ => "Standard section",
    }
}

/// The standard-section picker: the family, then its size, each a dropdown of the library's.
/// The designation picked, when it changed; a new family takes its size nearest the old one's
/// place in its list. Each dropdown and each choice is placed (`NAME:family`,
/// `NAME:family:SHS`, `NAME:size`, `NAME:size:50x50x3`).
pub(super) fn section_picker(
    ui: &mut Ui,
    name: &str,
    current: &str,
    places: &mut Vec<(String, Rect)>,
) -> Option<String> {
    let lib = library();
    let (fam, size) = split_designation(current);
    let mut got = None;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = S1;
        let r = egui::ComboBox::from_id_salt((name, "family"))
            .selected_text(RichText::new(fam).font(theme::small()))
            .width(64.0)
            .show_ui(ui, |ui| {
                for (f, sizes) in &lib {
                    let b = ui
                        .selectable_label(f == fam, RichText::new(f).font(theme::small()))
                        .on_hover_text(family_words(f));
                    places.push((format!("{name}:family:{f}"), b.rect));
                    if b.clicked() && f != fam {
                        let old = lib.iter().find(|x| x.0 == fam);
                        let at = old.and_then(|o| o.1.iter().position(|s| s == size)).unwrap_or(0);
                        let pick = sizes
                            .get(at.min(sizes.len().saturating_sub(1)))
                            .cloned()
                            .unwrap_or_default();
                        got = Some(format!("{f} {pick}"));
                    }
                }
            });
        places.push((format!("{name}:family"), r.response.rect));
        r.response.on_hover_text(family_words(fam));
        let sizes = lib
            .iter()
            .find(|x| x.0 == fam)
            .map(|x| x.1.clone())
            .unwrap_or_default();
        let r = egui::ComboBox::from_id_salt((name, "size"))
            .selected_text(RichText::new(size).font(theme::small()))
            .width(96.0)
            .height(320.0)
            .show_ui(ui, |ui| {
                for s in &sizes {
                    let b = ui.selectable_label(s == size, RichText::new(s).font(theme::small()));
                    places.push((format!("{name}:size:{s}"), b.rect));
                    if b.clicked() && s != size {
                        got = Some(format!("{fam} {s}"));
                    }
                }
            });
        places.push((format!("{name}:size"), r.response.rect));
    });
    got
}

/// A Forge string's text, when `text` is one string literal.
pub fn string_literal(text: &str) -> Option<String> {
    let t = text.trim();
    let inner = t.strip_prefix('"')?.strip_suffix('"')?;
    (!inner.contains('"')).then(|| inner.to_string())
}

/// The Structural Members editor, for one `members` statement (`fr`) or one of its members
/// (`fr[2]`): its section (a library picker, a sketched one's region), how its corners meet and
/// where the section sits, the member's cut, and the end treatments on it. Each change is one
/// edit op (SetArg on the statement, or SetParamText on the param its section reads), so the
/// part rebuilds and Undo takes it back.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct WeldEdit {
    /// The `members` statement.
    pub frame: String,
    /// The member double-clicked, when one was.
    pub member: Option<usize>,
    /// A sketched section's region being typed.
    pub typing: Option<String>,
}

impl WeldEdit {
    /// The editor for `id`, when it is a weldment's members statement or one of its members.
    pub fn open(feats: &[super::fg::FeatRow], id: &str) -> Option<WeldEdit> {
        let frame = super::fg::statement_of(id);
        let made = feats
            .iter()
            .any(|f| f.kind == "member" && super::fg::statement_of(&f.id) == frame);
        if !made {
            return None;
        }
        let member = id
            .strip_prefix(frame)
            .and_then(|r| r.strip_prefix('['))
            .and_then(|r| r.strip_suffix(']'))
            .and_then(|k| k.parse().ok());
        Some(WeldEdit {
            frame: frame.to_string(),
            member,
            typing: None,
        })
    }

    /// The member's id (`fr[2]`), when one is chosen.
    pub fn member_id(&self) -> Option<String> {
        self.member.map(|k| format!("{}[{k}]", self.frame))
    }
}

/// The weldment item a face or an edge of the part is on, by what Forge names it
/// (`fr[2].top`, `foot.face`): a member, an end cap, a corner plate or an end trim.
pub fn weld_item(feats: &[super::fg::FeatRow], name: &str) -> Option<String> {
    let head = match name.find(']') {
        Some(k) if name[..k].find('[').is_some_and(|b| !name[..b].contains('.')) => &name[..=k],
        _ => name.split(['.', '(']).next()?,
    };
    feats
        .iter()
        .find(|f| {
            f.id == head
                && matches!(
                    f.kind.as_str(),
                    "member" | "end_cap" | "corner_plate" | "end_trim"
                )
        })
        .map(|f| f.id.clone())
}

/// What a members statement's section is, as written.
#[derive(Clone, Debug, PartialEq)]
pub enum SectionArg {
    /// `section: "SHS 40x40x3"`.
    Library(String),
    /// `section: sec`, `shared sec = "SHS 40x40x3"`: the param's to edit.
    Param(String, String),
    /// `section: prof.r`: a sketch's region.
    Sketch(String),
}

/// A members statement's section as its text writes it.
pub fn section_arg(src: &str, frame: &str, params: &[super::fg::ParamRow]) -> Option<SectionArg> {
    let (_, args) = super::sheet::call_args(src, frame)?;
    let text = args.iter().find(|a| a.0 == "section")?.1.trim().to_string();
    if let Some(d) = string_literal(&text) {
        return Some(SectionArg::Library(d));
    }
    if let Some(d) = params
        .iter()
        .find(|p| p.key.owner.is_empty() && p.key.name == text)
        .and_then(|p| string_literal(&p.text))
    {
        return Some(SectionArg::Param(text, d));
    }
    Some(SectionArg::Sketch(text))
}

/// An argument of the statement as written, unquoted, else its default.
fn arg_word(src: &str, frame: &str, arg: &str, default: &str) -> String {
    super::sheet::call_args(src, frame)
        .and_then(|(_, a)| a.into_iter().find(|x| x.0 == arg))
        .map_or(default.to_string(), |x| x.1.trim().trim_matches('"').to_string())
}

/// The end treatments on members of `frame` (on `only`, when one is chosen): end caps and
/// corner plates from the cut list, end trims from the statements that trim them. Id, kind in
/// words, what it says.
pub fn treatments(
    src: &str,
    frame: &str,
    only: Option<&str>,
    list: &CutList,
    feats: &[super::fg::FeatRow],
    units: &str,
) -> Vec<(String, String, String)> {
    let mine = |m: &str| match only {
        Some(o) => m == o,
        None => super::fg::statement_of(m) == frame,
    };
    let mut out = Vec::new();
    for p in &list.plates {
        if p.on.iter().any(|m| mine(m)) {
            out.push((
                p.id.clone(),
                kind_text(&p.kind),
                format!("{} · on {}", len(p.t, units), p.on.join(", ")),
            ));
        }
    }
    for f in feats.iter().filter(|f| f.kind == "end_trim") {
        let Some((_, args)) = super::sheet::call_args(src, &f.id) else {
            continue;
        };
        let what = args
            .iter()
            .find(|a| a.0 == "#0")
            .map(|a| a.1.clone())
            .unwrap_or_default();
        let to = args
            .iter()
            .find(|a| a.0 == "to")
            .map(|a| a.1.clone())
            .unwrap_or_default();
        // the members it names: one, a list, or the whole frame
        let names: Vec<String> = what
            .trim_matches(['[', ']'])
            .split(',')
            .map(|s| s.trim().to_string())
            .collect();
        let hit = names
            .iter()
            .any(|n| if n.contains('[') { mine(n) } else { n == frame });
        if hit {
            out.push((f.id.clone(), "End trim".into(), format!("{what} to {to}")));
        }
    }
    out
}

impl Shell {
    /// The Structural Members editor (`WeldEdit`), where a tool dialog stands: over the browser.
    pub(super) fn weld_edit_window(&mut self, ctx: &egui::Context) {
        let Some(mut fg) = self.fg.take() else { return };
        let Some(mut ed) = fg.weld_edit.take() else {
            self.fg = Some(fg);
            return;
        };
        let t = self.theme;
        let v = self.view_rect;
        let units = self.units;
        let mut places: Vec<(String, Rect)> = Vec::new();
        let mut out: Vec<super::fg::FgAct> = Vec::new();
        let mut close = false;
        let src = fg.source.clone();
        let frame = ed.frame.clone();
        let member = ed.member_id();
        let section = section_arg(&src, &frame, &fg.params);
        let shown = egui::Window::new("Structural Members")
            .id(egui::Id::unique("weld-edit"))
            .title_bar(false)
            .collapsible(false)
            .resizable(false)
            .movable(true)
            .fade_in(false)
            .default_pos(pos2(4.0, v.top() + 4.0))
            .fixed_size(vec2(super::dialog::DIALOG_W + 56.0, 0.0))
            .frame(theme::panel_frame(&t))
            .constrain_to(super::dialog_area(ctx))
            .show_placed(ctx, &mut places, |ui, places| {
                close = dialog_head(
                    ui,
                    &t,
                    super::panel::icon("member"),
                    "Structural Members",
                    "weld:edit",
                    places,
                );
                let sub = match &member {
                    Some(m) => format!("{frame} · member {m}"),
                    None => format!("{frame} · every member"),
                };
                ui.label(RichText::new(sub).font(theme::code()).color(t.ink2));
                ui.add_space(S1);
                let label = |ui: &mut Ui, s: &str| {
                    ui.add_sized(
                        vec2(72.0, 20.0),
                        egui::Label::new(RichText::new(s).font(theme::small()).color(t.ink2)),
                    );
                };
                // the section
                ui.label(RichText::new("Section").font(theme::medium(12.0)).color(t.ink));
                match &section {
                    Some(SectionArg::Library(d)) => {
                        ui.horizontal(|ui| {
                            label(ui, "Standard");
                            if let Some(new) = section_picker(ui, "weld:edit:section", d, places) {
                                out.push(super::fg::FgAct::Apply(forge_lang::error::Op::SetArg {
                                    id: frame.clone(),
                                    arg: "section".into(),
                                    text: format!("{new:?}"),
                                }));
                            }
                        });
                    }
                    Some(SectionArg::Param(p, d)) => {
                        ui.horizontal(|ui| {
                            label(ui, "Standard");
                            if let Some(new) = section_picker(ui, "weld:edit:section", d, places) {
                                out.push(super::fg::FgAct::Apply(forge_lang::error::Op::SetParamText {
                                    param: forge_lang::error::ParamKey::shared(p),
                                    text: format!("{new:?}"),
                                }));
                            }
                        });
                        ui.horizontal(|ui| {
                            ui.add_space(72.0 + S2);
                            ui.label(
                                RichText::new(format!("from parameter {p}: Parameters edits it too"))
                                    .font(theme::caption())
                                    .color(t.ink2),
                            );
                        });
                    }
                    Some(SectionArg::Sketch(r)) => {
                        ui.horizontal(|ui| {
                            label(ui, "Sketched");
                            let text = ed.typing.get_or_insert_with(|| r.clone());
                            let resp = ui.add(
                                egui::TextEdit::singleline(text)
                                    .font(theme::code())
                                    .desired_width(150.0),
                            );
                            places.push(("weld:edit:sketch".into(), resp.rect));
                            let resp = resp.on_hover_text("the sketch region the section is: SKETCH.NAME");
                            let enter = ui.input(|i| i.key_pressed(egui::Key::Enter));
                            if resp.lost_focus() || (enter && resp.has_focus()) {
                                let typed = text.trim().to_string();
                                if !typed.is_empty() && typed != *r {
                                    out.push(super::fg::FgAct::Apply(forge_lang::error::Op::SetArg {
                                        id: frame.clone(),
                                        arg: "section".into(),
                                        text: typed,
                                    }));
                                }
                                ed.typing = None;
                            }
                        });
                    }
                    None => {
                        ui.label(
                            RichText::new(format!("{frame} isn't written as one members(..) call"))
                                .font(theme::small())
                                .color(t.ink2),
                        );
                    }
                }
                ui.add_space(S1);
                // how it's laid
                ui.label(RichText::new("Placement").font(theme::medium(12.0)).color(t.ink));
                let sketched = matches!(section, Some(SectionArg::Sketch(_)));
                let combo = |ui: &mut Ui,
                             places: &mut Vec<(String, Rect)>,
                             out: &mut Vec<super::fg::FgAct>,
                             what: &str,
                             arg: &str,
                             default: &str,
                             words: &[&str]| {
                    let now = arg_word(&src, &frame, arg, default);
                    ui.horizontal(|ui| {
                        label(ui, what);
                        let name = format!("weld:edit:{arg}");
                        let r = egui::ComboBox::from_id_salt(&name)
                            .selected_text(RichText::new(sentence(&now)).font(theme::small()))
                            .width(150.0)
                            .show_ui(ui, |ui| {
                                for w in words {
                                    let b = ui.selectable_label(
                                        *w == now,
                                        RichText::new(sentence(w)).font(theme::small()),
                                    );
                                    places.push((format!("{name}:{w}"), b.rect));
                                    if b.clicked() && *w != now {
                                        out.push(super::fg::FgAct::Apply(forge_lang::error::Op::SetArg {
                                            id: frame.clone(),
                                            arg: arg.into(),
                                            text: format!("{w:?}"),
                                        }));
                                    }
                                }
                            });
                        places.push((name, r.response.rect));
                    });
                };
                combo(
                    ui,
                    places,
                    &mut out,
                    "Corners",
                    "corner",
                    "miter",
                    &super::fgtool::CORNERS,
                );
                combo(
                    ui,
                    places,
                    &mut out,
                    "Align",
                    "align",
                    if sketched { "origin" } else { "center" },
                    &super::fgtool::ALIGNS,
                );
                // the member's cut, from the cut list
                if let Some(m) = &member
                    && let Some(l) = fg.cutlist.lines.iter().find(|l| l.members.contains(m))
                {
                    ui.add_space(S1);
                    ui.label(RichText::new("Cut").font(theme::medium(12.0)).color(t.ink));
                    let c = line_cells(l, units);
                    for (k, v) in [
                        ("Section", &c[1]),
                        ("Length", &c[2]),
                        ("Overall", &c[3]),
                        ("Start", &c[4]),
                        ("End", &c[5]),
                    ] {
                        ui.horizontal(|ui| {
                            label(ui, k);
                            ui.add(
                                egui::Label::new(RichText::new(v.as_str()).font(theme::small()).color(t.ink))
                                    .wrap(),
                            );
                        });
                    }
                }
                // its end treatments, each a click from its own dialog
                ui.add_space(S1);
                ui.label(
                    RichText::new("End treatments")
                        .font(theme::medium(12.0))
                        .color(t.ink),
                );
                let on = treatments(&src, &frame, member.as_deref(), &fg.cutlist, &fg.feats, units);
                if on.is_empty() {
                    ui.label(
                        RichText::new("None yet: Weldments > End Trim, End Cap or Corner Plate adds one.")
                            .font(theme::small())
                            .color(t.ink2),
                    );
                }
                for (id, kind, what) in on {
                    ui.horizontal(|ui| {
                        let b = ui.button(RichText::new("Edit…").font(theme::small()));
                        places.push((format!("weld:edit:treat:{id}"), b.rect));
                        if b.clicked() {
                            out.push(super::fg::FgAct::EditFeature(id.clone()));
                        }
                        ui.add(
                            egui::Label::new(
                                RichText::new(format!("{id} · {kind} · {what}"))
                                    .font(theme::small())
                                    .color(t.ink),
                            )
                            .wrap(),
                        );
                    });
                }
                ui.add_space(S2);
                ui.horizontal(|ui| {
                    let b = ui.button(RichText::new("Done").font(theme::small()));
                    places.push(("weld:edit:done".into(), b.rect));
                    if b.clicked() {
                        close = true;
                    }
                });
            });
        if let Some(r) = shown {
            self.view_blocks.push(r.response.rect);
            places.push(("weld:edit".into(), r.response.rect));
        }
        self.places.extend(places);
        // an end treatment's dialog takes the place: this one closes for it
        if out.iter().any(|a| matches!(a, super::fg::FgAct::EditFeature(_))) {
            close = true;
        }
        fg.out.extend(out);
        if !close {
            fg.weld_edit = Some(ed);
        }
        self.fg = Some(fg);
    }
}

/// A word as a menu shows it: `top_left` is `Top left`.
fn sentence(w: &str) -> String {
    kind_text(w)
}

const W: f32 = 760.0;

/// An end cut as a person reads it: `45°`, `cope to fr[1]`, `square`.
pub fn end_text(e: &str) -> String {
    e.replace(" deg", "°")
}

/// A plate's kind in words: `End cap`, `Corner plate`.
pub fn kind_text(k: &str) -> String {
    let mut s = k.replace('_', " ");
    if let Some(c) = s.get(0..1) {
        let up = c.to_uppercase();
        s.replace_range(0..1, &up);
    }
    s
}

/// A length in the user's system, with its unit.
fn len(v: f64, units: &str) -> String {
    super::ux::show(v, super::ux::Qty::Length, super::ux::System::of_doc(units))
}

/// An area in the user's system, with its unit.
fn area(v: f64, units: &str) -> String {
    if super::ux::System::of_doc(units) == super::ux::System::Inch {
        format!("{} in²", num(v / (25.4 * 25.4), 2))
    } else {
        format!("{} mm²", num(v, 0))
    }
}

/// One cut-list row's cells, in the table's column order, as a person reads them.
fn line_cells(l: &CutLine, units: &str) -> [String; 7] {
    [
        l.qty.to_string(),
        l.section.clone(),
        len(l.length, units),
        match (l.overall, l.arc) {
            (Some(o), _) => len(o, units),
            (None, Some((r, a))) => format!("R {} · {}°", len(r, units), num(a, 1)),
            _ => "–".into(),
        },
        end_text(&l.ends[0]),
        end_text(&l.ends[1]),
        l.members.join(", "),
    ]
}

fn plate_cells(p: &PlateLine, units: &str) -> [String; 5] {
    [
        p.id.clone(),
        kind_text(&p.kind),
        len(p.t, units),
        area(p.area, units),
        p.on.join(", "),
    ]
}

const LINE_HEAD: [&str; 7] = ["Qty", "Section", "Length", "Overall", "Start", "End", "Members"];
const PLATE_HEAD: [&str; 5] = ["Plate", "Kind", "Thickness", "Area", "On"];
/// The columns whose numbers are right-aligned.
const LINE_RIGHT: [bool; 7] = [true, false, true, true, false, false, false];
const PLATE_RIGHT: [bool; 5] = [false, false, true, true, false];
/// The last column (members, what a plate's on) wraps: no narrower than this.
const WRAP_MIN: f32 = 110.0;

/// The widths of a table's columns: each fixed column as wide as its widest cell (so nothing is
/// cut short), the last taking the rest. None when it doesn't fit `room`: the rows go as cards.
fn widths<const N: usize>(
    ui: &Ui,
    head: &[&str; N],
    rows: &[[String; N]],
    room: f32,
    gap: f32,
) -> Option<[f32; N]> {
    let wide = |s: &str, f: egui::FontId| {
        ui.fonts_mut(|x| x.layout_no_wrap(s.to_string(), f, Color32::WHITE).size().x)
    };
    let mut w = [0f32; N];
    for (k, h) in head.iter().enumerate() {
        w[k] = wide(h, theme::medium(12.0)).ceil();
    }
    for r in rows {
        for k in 0..N - 1 {
            w[k] = w[k].max(wide(&r[k], theme::small()).ceil());
        }
    }
    let fixed: f32 = w[..N - 1].iter().sum::<f32>() + gap * (N - 1) as f32;
    let rest = room - fixed;
    if rest < WRAP_MIN {
        return None;
    }
    w[N - 1] = rest;
    Some(w)
}

/// One row of a table: each cell at its width, the last wrapping. Its rects, cell by cell.
fn table_row(
    ui: &mut Ui,
    w: &[f32],
    cells: &[RichText],
    right: &[bool],
    gap: f32,
    stripe: bool,
    elided: &mut usize,
) -> Vec<Rect> {
    let mut rects = Vec::new();
    // striped as the app's other tables (egui's Grid): its fill behind, once the row's height is known
    let behind = ui.painter().add(egui::Shape::Noop);
    let row = ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = gap;
        for (k, c) in cells.iter().enumerate() {
            let layout = if right[k] {
                egui::Layout::right_to_left(egui::Align::Min)
            } else {
                egui::Layout::left_to_right(egui::Align::Min)
            };
            let last = k + 1 == cells.len();
            let r = ui
                .allocate_ui_with_layout(vec2(w[k], 16.0), layout, |ui| {
                    ui.set_width(w[k]);
                    let l = egui::Label::new(c.clone());
                    ui.add(if last { l.wrap() } else { l.truncate() })
                })
                .inner;
            // a cell cut short (none should be: each column is its widest cell's width)
            let whole = egui::WidgetText::from(c.clone())
                .into_galley(
                    ui,
                    Some(egui::TextWrapMode::Extend),
                    f32::INFINITY,
                    egui::TextStyle::Body,
                )
                .size()
                .x;
            if !last && whole > w[k] + 0.5 {
                *elided += 1;
            }
            rects.push(r.rect);
        }
    });
    if stripe {
        let r = row.response.rect.expand2(vec2(S1 * 0.5, 1.0));
        ui.painter().set(
            behind,
            egui::Shape::rect_filled(r, 2.0, ui.visuals().faint_bg_color),
        );
    }
    rects
}

/// A row as a card, for a panel too narrow for the table: a bold first line, then the rest
/// labelled, every line wrapping.
fn card(ui: &mut Ui, t: &theme::Theme, title: String, right: String, rest: Vec<(&str, String)>) -> Rect {
    ui.vertical(|ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(title).font(theme::medium(12.0)).color(t.ink));
            ui.label(RichText::new(right).font(theme::small()).color(t.ink));
        });
        for (k, v) in rest {
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(k).font(theme::caption()).color(t.ink2));
                ui.label(RichText::new(v).font(theme::small()).color(t.ink));
            });
        }
    })
    .response
    .rect
}

impl Shell {
    /// The Cut List panel: its rows grouped as the `cutlist` query has them, the plates under
    /// them, Copy CSV and Export CSV. Every column is as wide as its widest cell and the member
    /// names wrap, so nothing is cut short; a panel too narrow for that lists each row as a card.
    pub(super) fn cutlist_window(&mut self, ctx: &egui::Context) {
        let Some(fg) = &self.fg else { return };
        if !fg.cutlist_open {
            return;
        }
        let t = self.theme;
        let list = fg.cutlist.clone();
        let path = fg.path.clone();
        let units = self.units;
        let v = self.view_rect;
        let mut places: Vec<(String, Rect)> = Vec::new();
        let (mut close, mut copy, mut export) = (false, false, false);
        let area_r = super::dialog_area(ctx);
        let w = W.min(v.width() - 32.0).min(area_r.width() - 16.0).max(260.0);
        let shown = egui::Window::new("Cut List")
            .id(egui::Id::unique("weld-cutlist"))
            .title_bar(false)
            .collapsible(false)
            .resizable(false)
            .movable(true)
            .fade_in(false)
            .pivot(egui::Align2::RIGHT_BOTTOM)
            .default_pos(pos2(v.right() - 16.0, v.bottom() - 12.0))
            .min_width(w)
            .max_width(w)
            .frame(dialog_frame(&t))
            .constrain_to(area_r)
            .show_fit(ctx, |ui| {
                close = dialog_head(ui, &t, "cutlist", "Cut List", "weld:cutlist", &mut places);
                if list.is_empty() {
                    ui.label(
                        RichText::new(
                            "No members yet: Weldments > Members makes them from a sketch's lines.",
                        )
                        .font(theme::small())
                        .color(t.ink2),
                    );
                    return;
                }
                let members: usize = list.lines.iter().map(|l| l.qty).sum();
                ui.label(
                    RichText::new(format!(
                        "{} members on {} rows · {} plates",
                        members,
                        list.lines.len(),
                        list.plates.len()
                    ))
                    .font(theme::caption())
                    .color(t.ink2),
                );
                ui.add_space(S1);
                let lines: Vec<[String; 7]> = list.lines.iter().map(|l| line_cells(l, units)).collect();
                let plates: Vec<[String; 5]> = list.plates.iter().map(|p| plate_cells(p, units)).collect();
                // the scroll bar's room kept, so a row never runs under it
                let room = ui.available_width() - ui.spacing().scroll.bar_width - S1;
                let gap = S3 + 2.0;
                let lw = widths(ui, &LINE_HEAD, &lines, room, gap);
                let pw = widths(ui, &PLATE_HEAD, &plates, room, gap);
                // the panel's height: the view's, less the head and the buttons, never more than
                // half the view's when there's room for the view too
                let mut elided = 0usize;
                let max_h = ((v.height() * 0.55).max(200.0))
                    .min(area_r.height() - 140.0)
                    .max(120.0);
                egui::ScrollArea::vertical()
                    .id_salt("weld-cutlist-scroll")
                    .max_height(max_h)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        let head = |s: &str| RichText::new(s).font(theme::medium(12.0)).color(t.ink2);
                        let body = |s: &str, k: usize, last: usize| {
                            let f = if k == last { theme::code() } else { theme::small() };
                            RichText::new(s)
                                .font(f)
                                .color(if k == last { t.ink2 } else { t.ink })
                        };
                        match lw {
                            Some(w) => {
                                let h: Vec<RichText> = LINE_HEAD.iter().map(|s| head(s)).collect();
                                table_row(ui, &w, &h, &LINE_RIGHT, gap, false, &mut elided);
                                for (k, l) in lines.iter().enumerate() {
                                    let cells: Vec<RichText> =
                                        l.iter().enumerate().map(|(c, s)| body(s, c, 6)).collect();
                                    let r =
                                        table_row(ui, &w, &cells, &LINE_RIGHT, gap, k % 2 == 1, &mut elided);
                                    places.push((format!("weld:cutlist:row:{k}"), r[0].union(r[6])));
                                    places.push((format!("weld:cutlist:members:{k}"), r[6]));
                                }
                            }
                            None => {
                                for (k, l) in lines.iter().enumerate() {
                                    let r = card(
                                        ui,
                                        &t,
                                        format!("{} × {}", l[0], l[1]),
                                        l[2].clone(),
                                        vec![
                                            ("Overall", l[3].clone()),
                                            ("Ends", format!("{} / {}", l[4], l[5])),
                                            ("Members", l[6].clone()),
                                        ],
                                    );
                                    places.push((format!("weld:cutlist:row:{k}"), r));
                                    places.push((format!("weld:cutlist:members:{k}"), r));
                                    ui.add_space(S1);
                                }
                            }
                        }
                        if !plates.is_empty() {
                            ui.add_space(S2);
                            ui.label(RichText::new("Plates").font(theme::medium(12.0)).color(t.ink2));
                            match pw {
                                Some(w) => {
                                    let h: Vec<RichText> = PLATE_HEAD.iter().map(|s| head(s)).collect();
                                    table_row(ui, &w, &h, &PLATE_RIGHT, gap, false, &mut elided);
                                    for (k, p) in plates.iter().enumerate() {
                                        let cells: Vec<RichText> =
                                            p.iter().enumerate().map(|(c, s)| body(s, c, 99)).collect();
                                        let r = table_row(
                                            ui,
                                            &w,
                                            &cells,
                                            &PLATE_RIGHT,
                                            gap,
                                            k % 2 == 1,
                                            &mut elided,
                                        );
                                        places.push((format!("weld:cutlist:plate:{k}"), r[0].union(r[4])));
                                    }
                                }
                                None => {
                                    for (k, p) in plates.iter().enumerate() {
                                        let r = card(
                                            ui,
                                            &t,
                                            format!("{} · {}", p[0], p[1]),
                                            p[2].clone(),
                                            vec![("Area", p[3].clone()), ("On", p[4].clone())],
                                        );
                                        places.push((format!("weld:cutlist:plate:{k}"), r));
                                        ui.add_space(S1);
                                    }
                                }
                            }
                        }
                        // the scroll's own rect, to tell what's in sight; a cell cut short, said
                        places.push(("weld:cutlist:scroll".into(), ui.clip_rect()));
                        if elided > 0 {
                            places.push(("weld:cutlist:elided".into(), ui.clip_rect()));
                        }
                    });
                ui.add_space(S2);
                ui.horizontal(|ui| {
                    let b = ui.button(RichText::new("Copy CSV").font(theme::small()));
                    places.push(("weld:cutlist:copy".into(), b.rect));
                    copy = b.clicked();
                    let b = ui.add_enabled(
                        !path.is_empty(),
                        egui::Button::new(RichText::new("Export CSV…").font(theme::small())),
                    );
                    places.push(("weld:cutlist:export".into(), b.rect));
                    export = b.clicked();
                });
            });
        if let Some(r) = shown {
            self.view_blocks.push(r.response.rect);
            places.push(("weld:cutlist".into(), r.response.rect));
        }
        self.places.extend(places);
        if copy {
            ctx.copy_text(list.csv());
            self.status = "Cut list copied as CSV".into();
        }
        if export {
            let to = csv_path(&path);
            // through the app's filesystem: in a page, std's has no files (it failed: "operation not
            // supported on this platform"); there the project's, kept where the project is
            let refused = self.fg.as_ref().and_then(|f| f.cutlist_refused.clone());
            self.status = match refused {
                // a failed build's or an invalid solid's cut list is not written: the Issues
                // window up on why, its fixes there
                Some(why) => {
                    if let Some(f) = &mut self.fg {
                        f.issues_list = true;
                    }
                    why
                }
                None => match forge_dirs::fs::write_atomic(&to, list.csv()) {
                    Ok(()) => format!("Cut list written to {}", to.display()),
                    Err(e) => format!("Couldn't write {}: {e}", to.display()),
                },
            };
        }
        if close && let Some(fg) = &mut self.fg {
            fg.cutlist_open = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn list() -> CutList {
        CutList {
            lines: vec![CutLine {
                qty: 2,
                section: "SHS 40x40x3".into(),
                kind: "tube".into(),
                length: 1_119.999_999,
                overall: Some(1200.0),
                arc: None,
                ends: ["45 deg".into(), "45 deg".into()],
                members: vec!["fr[0]".into(), "fr[2]".into()],
            }],
            plates: vec![PlateLine {
                id: "foot".into(),
                kind: "end_cap".into(),
                t: 5.0,
                area: 1600.0,
                on: vec!["fr[4]".into()],
            }],
        }
    }

    #[test]
    fn the_cut_list_writes_as_csv_with_its_plates_under_it() {
        assert_eq!(
            list().csv(),
            "item,qty,section,kind,length_mm,overall_mm,arc_radius_mm,arc_deg,start,end,members\n\
             1,2,SHS 40x40x3,tube,1120,1200,,,45 deg,45 deg,fr[0] fr[2]\n\
             \n\
             plate,kind,t_mm,area_mm2,on\n\
             foot,end_cap,5,1600,fr[4]\n"
        );
    }

    #[test]
    fn a_field_with_a_comma_is_quoted() {
        let mut l = list();
        l.lines[0].ends[0] = "cope to fr[1], fr[3]".into();
        assert!(l.csv().contains(",\"cope to fr[1], fr[3]\","), "{}", l.csv());
    }

    #[test]
    fn the_csv_goes_beside_the_part() {
        assert_eq!(
            csv_path("/w/table_frame.fg"),
            std::path::PathBuf::from("/w/table_frame-cutlist.csv")
        );
    }
}
