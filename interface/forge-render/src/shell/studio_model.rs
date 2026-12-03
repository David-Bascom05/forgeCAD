//! The Render Studio's Model tab, its appearance part (research/render/studio-model/): an
//! appearance brush chosen from a searchable palette and applied by clicking parts in the view; the
//! parts as a tree (grouped by folder, collapsed, filterable, virtualised) with each one's look as
//! a chip, multi-select to apply one look to many; the overrides alone. The GUI applies a click in
//! the view (`gui_studio.rs`); the rest is here, its logic in plain functions the tests drive.

use super::Shell;
use super::studio_env::StudioUi;
use crate::studio::appearance::{Appearance, Appearances};
use egui::{Color32, Rect, RichText, Sense, Stroke, Ui, pos2, vec2};

/// A row of the parts' tree.
#[derive(Clone, Debug, PartialEq)]
pub enum Row {
    /// A folder's parts: its name, its parts, open.
    Group(String, Vec<usize>, bool),
    /// A part, by its index in the view's parts.
    Part(usize),
}

/// Whether `hay` holds `needle` (already lower case), any case: no allocation for ASCII names,
/// so a filter costs nothing per row per frame.
fn contains_ci(hay: &str, needle: &str) -> bool {
    if needle.is_empty() {
        return true;
    }
    if hay.is_ascii() && needle.is_ascii() {
        let (h, n) = (hay.as_bytes(), needle.as_bytes());
        return h.len() >= n.len() && h.windows(n.len()).any(|w| w.eq_ignore_ascii_case(n));
    }
    hay.to_lowercase().contains(needle)
}

/// Whether a part's name (or its group) answers the filter `f`, already lower case.
fn matches(st: &StudioUi, k: usize, f: &str) -> bool {
    f.is_empty()
        || st.names.get(k).is_some_and(|n| contains_ci(n, f))
        || st.groups.get(k).is_some_and(|g| contains_ci(g, f))
}

/// The tree's rows as they show: the groups (open while filtering), their parts if open; with no
/// groups, the parts alone. One pass over the parts.
pub fn rows(st: &StudioUi) -> Vec<Row> {
    let f = st.filter.trim().to_lowercase();
    let n = st.names.len();
    let group = |k: usize| st.groups.get(k).map_or("", String::as_str);
    let mut by: std::collections::BTreeMap<&str, Vec<usize>> = Default::default();
    for k in (0..n).filter(|&k| matches(st, k, &f)) {
        by.entry(group(k)).or_default().push(k);
    }
    if by.keys().all(|g| g.is_empty()) {
        return by.into_values().flatten().map(Row::Part).collect();
    }
    let mut out = Vec::new();
    for (g, members) in by {
        let open = !f.is_empty() || st.open.contains(g);
        out.push(Row::Group(g.to_string(), members.clone(), open));
        if open {
            out.extend(members.into_iter().map(Row::Part));
        }
    }
    out
}

/// A click on part `k`: alone, Ctrl toggles it in, Shift takes the run from the last one clicked
/// over the parts shown.
pub fn select(st: &mut StudioUi, k: usize, ctrl: bool, shift: bool, shown: &[usize]) {
    if shift && let Some(a) = st.anchor {
        let (i, j) = (
            shown.iter().position(|&x| x == a),
            shown.iter().position(|&x| x == k),
        );
        if let (Some(i), Some(j)) = (i, j) {
            let (i, j) = (i.min(j), i.max(j));
            for &x in &shown[i..=j] {
                if !st.selected.contains(&x) {
                    st.selected.push(x);
                }
            }
            return;
        }
    }
    if ctrl {
        if let Some(i) = st.selected.iter().position(|&x| x == k) {
            st.selected.remove(i);
        } else {
            st.selected.push(k);
        }
    } else {
        st.selected = vec![k];
    }
    st.anchor = Some(k);
}

/// Gives `parts` the look (None: each its material's own): one step Undo takes back.
pub fn apply(st: &mut StudioUi, parts: &[usize], look: Option<&str>) {
    if parts
        .iter()
        .all(|&k| st.looks.get(k).cloned().flatten().as_deref() == look)
    {
        return;
    }
    st.history.push(st.looks.clone());
    for &k in parts {
        if st.looks.len() <= k {
            st.looks.resize(k + 1, None);
        }
        st.looks[k] = look.map(str::to_string);
    }
}

/// Takes back the last change of looks; false when there's none.
pub fn undo(st: &mut StudioUi) -> bool {
    match st.history.pop() {
        Some(was) => {
            st.looks = was;
            true
        }
        None => false,
    }
}

/// A family's heading, as a user reads it.
pub fn family_words(f: &str) -> String {
    match f {
        "paint" => "Paint & coating".into(),
        f => {
            let mut c = f.chars();
            c.next()
                .map_or_else(String::new, |h| h.to_uppercase().chain(c).collect())
        }
    }
}

/// The parts a row's look goes to: the selection when the row is in it, else the row's own.
fn targets(st: &StudioUi, row: &Row) -> Vec<usize> {
    let own = match row {
        Row::Group(_, m, _) => m.clone(),
        Row::Part(k) => vec![*k],
    };
    if own.iter().all(|k| st.selected.contains(k)) && !st.selected.is_empty() {
        st.selected.clone()
    } else {
        own
    }
}

/// The parts with a look of their own, in order.
pub fn overrides(st: &StudioUi) -> Vec<usize> {
    (0..st.names.len())
        .filter(|&k| st.looks.get(k).is_some_and(Option::is_some))
        .collect()
}

/// An appearance's swatch colour: its base (albedo, or a metal's F0) in sRGB.
pub fn swatch(a: &Appearance) -> Color32 {
    let enc = |c: f32| {
        let c = c.clamp(0.0, 1.0);
        let s = if c <= 0.0031308 {
            c * 12.92
        } else {
            1.055 * c.powf(1.0 / 2.4) - 0.055
        };
        (s * 255.0).round() as u8
    };
    // a metal shows its surroundings, not white: its F0 scaled to what a studio's light gives
    // back on average, so steel, aluminium and chrome tell apart and keep their hue
    let k = if a.bsdf.metal > 0.5 { 0.62 } else { 1.0 };
    let b = a.bsdf.base;
    Color32::from_rgb(enc(b.x * k), enc(b.y * k), enc(b.z * k))
}

/// The appearances the palette shows for the search: by family, in the library's order.
pub fn palette<'a>(lib: &'a Appearances, find: &str) -> Vec<(String, Vec<&'a Appearance>)> {
    let f = find.trim().to_lowercase();
    let mut out: Vec<(String, Vec<&Appearance>)> = Vec::new();
    for a in lib.all() {
        if !f.is_empty() && !a.name.to_lowercase().contains(&f) && !a.family.to_lowercase().contains(&f) {
            continue;
        }
        match out.iter_mut().find(|(fam, _)| *fam == a.family) {
            Some((_, v)) => v.push(a),
            None => out.push((a.family.clone(), vec![a])),
        }
    }
    out
}

const CHIP: f32 = 16.0;
const ROW_H: f32 = 24.0;
/// The families open in the palette without "more": what parts are mostly made of.
const FIRST: [&str; 2] = ["metal", "paint"];

/// A look's chip: the appearance's colour, lit a little; none (the material's own) a hollow ring.
fn chip(ui: &Ui, at: egui::Pos2, r: f32, look: Option<&Appearance>, ink2: Color32) {
    let p = ui.painter();
    match look {
        Some(a) => {
            let c = swatch(a);
            if a.bsdf.metal > 0.5 {
                // a metal reads by its contrast: a dark rim, its colour where the light is
                p.circle_filled(at, r, c.gamma_multiply(0.45).to_opaque());
                p.circle_filled(at + vec2(-r * 0.12, -r * 0.12), r * 0.78, c);
            } else {
                p.circle_filled(at, r, c);
            }
            p.circle_filled(
                at + vec2(-r * 0.3, -r * 0.35),
                r * 0.35,
                Color32::from_white_alpha(46),
            );
            p.circle_stroke(at, r, Stroke::new(1.0, Color32::from_black_alpha(110)));
        }
        None => {
            p.circle_stroke(at, r - 0.5, Stroke::new(1.2, ink2));
        }
    }
}

/// A clickable, draggable swatch; true when clicked. Dragged, it carries the appearance's name.
fn swatch_button(ui: &mut Ui, a: &Appearance, on: bool, accent: Color32) -> bool {
    let id = ui.scope_id().with(("swatch", &a.name));
    let r = ui
        .dnd_drag_source(id, a.name.clone(), |ui| {
            let (rect, _) = ui.allocate_exact_size(vec2(22.0, 22.0), Sense::hover());
            chip(ui, rect.center(), 10.0, Some(a), Color32::GRAY);
            if on {
                ui.painter()
                    .circle_stroke(rect.center(), 12.5, Stroke::new(2.0, accent));
            }
        })
        .response;
    let r = ui.interact(r.rect, id.with("click"), Sense::click());
    let r = r.on_hover_text(format!(
        "{} · {}{}\n{}",
        a.name,
        family_words(&a.family),
        if on { " · selected" } else { "" },
        a.source
    ));
    r.clicked()
}

/// Swatches in rows as many as fit the width; the one clicked, if any.
fn swatches(ui: &mut Ui, list: &[&Appearance], on: Option<&str>, accent: Color32) -> Option<String> {
    let per = (((ui.available_width() + 6.0) / 28.0).floor() as usize).max(1);
    let mut got = None;
    for chunk in list.chunks(per) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
            for a in chunk {
                if swatch_button(ui, a, on == Some(a.name.as_str()), accent) {
                    got = Some(a.name.clone());
                }
            }
        });
    }
    got
}

/// The palette: a search, then the families' swatches; a click (or `pick`) chooses one.
fn palette_ui(ui: &mut Ui, s: &Shell, st: &mut StudioUi, lib: &Appearances, pick: &mut Option<String>) {
    ui.add(
        egui::TextEdit::singleline(&mut st.find)
            .hint_text("Find an appearance")
            .desired_width(ui.available_width()),
    );
    let fams = palette(lib, &st.find);
    let searching = !st.find.trim().is_empty();
    let mut hidden = 0;
    for (fam, list) in &fams {
        if !searching && !st.more && !FIRST.contains(&fam.as_str()) {
            hidden += list.len();
            continue;
        }
        ui.label(RichText::new(family_words(fam)).small().color(s.theme.ink2));
        if let Some(n) = swatches(ui, list, st.brush.as_deref(), s.theme.focus) {
            *pick = Some(n);
        }
    }
    if fams.is_empty() {
        ui.label(RichText::new("No appearance matches").small().color(s.theme.ink2));
    }
    if hidden > 0
        && ui
            .link(RichText::new(format!("Show {hidden} more")).small())
            .clicked()
    {
        st.more = true;
    } else if st.more && !searching && ui.link(RichText::new("Show fewer").small()).clicked() {
        st.more = false;
    }
}

/// The appearance part of the Model tab. Returns nothing: it changes `st`, whose looks the GUI
/// reads.
/// The document's looks (`look(..)` on faces): each with its swatch, faces and texture; the one
/// chosen with its controls, each change one edit of the document (`st.look_ops`).
fn looks_ui(ui: &mut Ui, s: &Shell, st: &mut StudioUi, lib: &Appearances) {
    use forge_lang::error::Op;
    let t = s.theme;
    let looks: Vec<forge_lang::look::LookOut> = s.fg.as_ref().map_or_else(Vec::new, |f| f.looks.clone());
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        ui.label(RichText::new("Looks").font(super::theme::semi(13.0)).color(t.ink));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let n = looks.len();
            ui.label(
                RichText::new(if n == 1 {
                    "1 in the document".into()
                } else {
                    format!("{n} in the document")
                })
                .font(super::theme::caption())
                .color(t.ink2),
            );
        });
    });
    if looks.is_empty() {
        ui.label(
            RichText::new("None: choose an appearance, Paint Faces, and click faces in the view")
                .font(super::theme::caption())
                .color(t.ink2),
        );
        return;
    }
    let set = |st: &mut StudioUi, id: &str, arg: &str, text: String| {
        st.look_ops.push(Op::SetArg {
            id: id.to_string(),
            arg: arg.into(),
            text,
        });
    };
    for l in &looks {
        let on = st.look_sel.as_deref() == Some(l.id.as_str());
        let swatch = l
            .colour
            .map(|c| Color32::from_rgb((c[0] * 255.0) as u8, (c[1] * 255.0) as u8, (c[2] * 255.0) as u8))
            .or_else(|| l.appearance.as_deref().and_then(|n| lib.find(n)).map(swatch))
            .unwrap_or(t.ink2);
        let what = match (&l.appearance, &l.texture) {
            (Some(a), Some(tx)) => format!("{a} · {}", tx.file),
            (Some(a), None) => a.clone(),
            (None, Some(tx)) => tx.file.clone(),
            (None, None) => "colour".into(),
        };
        let faces = if l.faces.is_empty() {
            "faces gone".to_string()
        } else if l.faces.len() == 1 {
            "1 face".into()
        } else {
            format!("{} faces", l.faces.len())
        };
        let r = ui
            .horizontal(|ui| {
                let (c, _) = ui.allocate_exact_size(vec2(14.0, 14.0), Sense::hover());
                ui.painter().circle_filled(c.center(), 6.0, swatch);
                ui.add(
                    egui::Button::new(RichText::new(&l.id).color(t.ink))
                        .selected(on)
                        .frame(false),
                )
                .on_hover_text(format!("{what} · {faces}"))
            })
            .inner;
        if r.clicked() {
            st.look_sel = if on { None } else { Some(l.id.clone()) };
        }
        ui.label(
            RichText::new(format!("{what} · {faces}"))
                .font(super::theme::caption())
                .color(t.ink2),
        );
        if let Some(a) = &l.appearance
            && lib.find(a).is_none()
        {
            ui.label(
                RichText::new(format!(
                    "\"{a}\" is not in the appearance library: its faces keep the part's"
                ))
                .font(super::theme::caption())
                .color(t.warn),
            );
        }
        if !on {
            continue;
        }
        // the chosen look's controls
        egui::Frame::new()
            .fill(t.raised)
            .stroke(Stroke::new(1.0, t.line))
            .corner_radius(6.0)
            .inner_margin(vec2(8.0, 6.0))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    field(ui, &t, "Appearance");
                    let shown = l.appearance.clone().unwrap_or_else(|| "the part's".into());
                    egui::ComboBox::from_id_salt(("look-appearance", &l.id))
                        .selected_text(shown)
                        .show_ui(ui, |ui| {
                            for a in lib.all() {
                                if ui
                                    .selectable_label(l.appearance.as_deref() == Some(&a.name), &a.name)
                                    .clicked()
                                {
                                    set(st, &l.id, "appearance", format!("{:?}", a.name));
                                }
                            }
                        });
                });
                ui.horizontal(|ui| {
                    field(ui, &t, "Colour");
                    let mut c = l
                        .colour
                        .map_or([200u8, 200, 200], |c| c.map(|v| (v * 255.0).round() as u8));
                    let before = c;
                    let r = ui.color_edit_button_srgb(&mut c);
                    if c != before && !r.dragged() {
                        set(
                            st,
                            &l.id,
                            "colour",
                            format!("\"#{:02X}{:02X}{:02X}\"", c[0], c[1], c[2]),
                        );
                    }
                });
                // Roughness: its value, then the slider between its named ends on a line of its own
                let mut r = l.rough.unwrap_or(0.5) as f32;
                let mut done = false;
                ui.horizontal(|ui| {
                    field(ui, &t, "Roughness");
                    let d = ui
                        .add(
                            egui::DragValue::new(&mut r)
                                .range(0.0..=1.0)
                                .speed(0.01)
                                .fixed_decimals(2),
                        )
                        .on_hover_text("0 is a mirror gloss, 1 fully matte");
                    done |= d.drag_stopped() || (d.changed() && !d.dragged());
                });
                ui.horizontal(|ui| {
                    let end = |ui: &mut Ui, w: &str| {
                        ui.label(RichText::new(w).font(super::theme::caption()).color(t.ink2))
                    };
                    end(ui, "Glossy");
                    ui.spacing_mut().slider_width = (ui.available_width() - 44.0).max(60.0);
                    let s = ui
                        .add(egui::Slider::new(&mut r, 0.0..=1.0).show_value(false))
                        .on_hover_text(format!("Roughness {r:.2}: 0 is a mirror gloss, 1 fully matte"));
                    end(ui, "Matte");
                    done |= s.drag_stopped() || (s.changed() && !s.dragged());
                });
                if done {
                    set(st, &l.id, "rough", format!("{r:.2}"));
                }
                ui.horizontal(|ui| {
                    let mut m = l.metal.unwrap_or(false);
                    if ui.checkbox(&mut m, "Metal").changed() {
                        set(st, &l.id, "metal", m.to_string());
                    }
                    ui.add_space(12.0);
                    let mut c = l.coat.unwrap_or(false);
                    if ui.checkbox(&mut c, "Clear coat").changed() {
                        set(st, &l.id, "coat", c.to_string());
                    }
                });
                ui.separator();
                ui.horizontal(|ui| {
                    field(ui, &t, "Texture");
                    let name = l
                        .texture
                        .as_ref()
                        .map_or("No texture".to_string(), |x| x.file.clone());
                    ui.add_space(4.0);
                    ui.label(RichText::new(name).color(t.ink));
                    ui.add_space(6.0);
                    if ui
                        .small_button("Choose…")
                        .on_hover_text("a PNG or JPEG, referenced beside the part")
                        .clicked()
                        && let Some(f) = crate::plat::pick_file(None, "Image", &["png", "jpg", "jpeg"])
                    {
                        let dir = s
                            .fg
                            .as_ref()
                            .and_then(|p| std::path::Path::new(&p.path).parent().map(|d| d.to_path_buf()));
                        match beside(dir.as_deref(), &f) {
                            Ok(name) => set(st, &l.id, "texture", format!("{name:?}")),
                            Err(e) => st.said = e,
                        }
                    }
                });
                if let Some(tx) = &l.texture {
                    ui.horizontal(|ui| {
                        field(ui, &t, "Map");
                        for m in forge_lang::look::TEX_MAPS {
                            if ui.selectable_label(tx.map == *m, *m).clicked() && tx.map != *m {
                                set(st, &l.id, "map", format!("{m:?}"));
                            }
                        }
                    });
                    ui.horizontal(|ui| {
                        field(ui, &t, "Repeat every");
                        let mut v = tx.scale as f32;
                        let d = ui.add(egui::DragValue::new(&mut v).range(0.1..=10000.0).suffix(" mm"));
                        if d.drag_stopped() || (d.changed() && !d.dragged()) {
                            set(st, &l.id, "scale", format!("{v}"));
                        }
                    });
                }
                ui.horizontal(|ui| {
                    if ui
                        .button("Remove look")
                        .on_hover_text("take this look out of the document")
                        .clicked()
                    {
                        st.look_ops.push(Op::DeleteFeature { id: l.id.clone() });
                        st.look_sel = None;
                    }
                });
            });
    }
}

/// A look's field name, in a column so the controls line up.
fn field(ui: &mut Ui, t: &super::theme::Theme, name: &str) {
    let at = egui::Layout::left_to_right(egui::Align::Center);
    ui.allocate_ui_with_layout(vec2(86.0, 18.0), at, |ui| {
        ui.set_min_width(86.0);
        ui.label(RichText::new(name).font(super::theme::small()).color(t.ink2));
    });
}

/// A picked image's name for the document: as it is when beside the part (or under its folder),
/// else copied beside it first. Images are referenced, never embedded.
fn beside(dir: Option<&std::path::Path>, picked: &str) -> Result<String, String> {
    let p = std::path::Path::new(picked);
    let Some(dir) = dir else {
        return Err("save the part first: a texture is a file beside it".into());
    };
    if let Ok(rel) = p.strip_prefix(dir) {
        return Ok(rel.to_string_lossy().replace('\\', "/"));
    }
    let name = p
        .file_name()
        .ok_or("an image file")?
        .to_string_lossy()
        .into_owned();
    let to = dir.join(&name);
    if !forge_dirs::fs::exists(&to) {
        let bytes = forge_dirs::fs::read(p).map_err(|e| format!("{picked}: {e}"))?;
        forge_dirs::fs::write(&to, bytes).map_err(|e| format!("{}: {e}", to.display()))?;
    }
    Ok(name)
}

pub(super) fn ui(ui: &mut Ui, s: &Shell, st: &mut StudioUi, lib: &Appearances) {
    let t = s.theme;
    // the brush
    super::studio_env::head(ui, s, "Appearance");
    let brush = st.brush.as_deref().and_then(|n| lib.find(n));
    let frame = egui::Frame::new()
        .fill(t.raised)
        .stroke(Stroke::new(1.0, t.line))
        .corner_radius(6.0)
        .inner_margin(vec2(8.0, 6.0));
    // the words wrap beside the button, or (a narrow panel) the button goes below them
    let narrow = ui.available_width() < 300.0;
    frame.show(ui, |ui| {
        ui.set_width(ui.available_width());
        // none chosen: what the parts show now, their materials' own (a project's finishes named)
        let finishes: std::collections::BTreeSet<&str> = st
            .own
            .iter()
            .zip(&st.own_project)
            .filter(|(_, p)| **p)
            .filter_map(|(n, _)| n.as_deref())
            .collect();
        let current = match finishes.len() {
            0 if st.own.iter().any(Option::is_some) => "Materials' own looks".to_string(),
            0 => "No appearance chosen".to_string(),
            1 => "Project materials · 1 finish".to_string(),
            n => format!("Project materials · {n} finishes"),
        };
        let name = brush.map_or(current.as_str(), |a| a.name.as_str());
        let hint = if st.painting && st.paint_faces {
            "click faces in the view: each is written as a look · Esc stops"
        } else if st.painting {
            "click parts in the view · Esc stops"
        } else if brush.is_some() && st.paint_faces {
            "Apply to faces, then click them in the view"
        } else if brush.is_some() {
            "Apply to parts, then click them in the view"
        } else if st.own.iter().any(Option::is_some) {
            "each part its material's look · choose one below to change it"
        } else {
            "choose one below"
        };
        let words = |ui: &mut Ui| {
            ui.vertical(|ui| {
                ui.add(egui::Label::new(RichText::new(name).color(t.ink)).wrap());
                ui.add(egui::Label::new(RichText::new(hint).small().color(t.ink2)).wrap());
            });
        };
        let mut button = |ui: &mut Ui| {
            let label = if st.paint_faces {
                "Apply to faces"
            } else {
                "Apply to parts"
            };
            let r = ui.add_enabled(brush.is_some(), egui::Button::new(label).selected(st.painting));
            if r.clicked() {
                st.painting = !st.painting;
            }
        };
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(vec2(CHIP + 8.0, CHIP + 4.0), Sense::hover());
            chip(ui, r.center(), CHIP / 2.0 + 1.0, brush, t.ink2);
            if narrow {
                words(ui);
            } else {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    button(ui);
                    ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), words);
                });
            }
        });
        if narrow {
            ui.add_space(4.0);
            button(ui);
        }
        // parts (this session's looks) or faces (looks written in the document)
        ui.horizontal(|ui| {
            ui.label(RichText::new("Paint").small().color(t.ink2));
            ui.add_space(6.0);
            ui.radio_value(&mut st.paint_faces, false, "Parts")
                .on_hover_text("the whole part, for Render Studio's pictures");
            ui.add_space(10.0);
            ui.radio_value(&mut st.paint_faces, true, "Faces")
                .on_hover_text("the faces clicked, saved in the document as look(..)");
        });
    });
    let mut pick = None;
    palette_ui(ui, s, st, lib, &mut pick);
    if let Some(p) = pick {
        st.brush = Some(p);
        st.painting = true;
    }
    if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
        st.painting = false;
    }

    looks_ui(ui, s, st, lib);

    // the parts
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        ui.label(RichText::new("Parts").font(super::theme::semi(13.0)).color(t.ink));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let occ: usize = st.counts.iter().sum();
            let n = st.names.len();
            let parts = if n == 1 {
                "1 part".to_string()
            } else {
                format!("{n} parts")
            };
            let words = if occ > n {
                format!("{parts} · {occ} in the assembly")
            } else {
                parts
            };
            ui.label(RichText::new(words).small().color(t.ink2));
        });
    });
    if st.names.len() > 1 {
        ui.add(
            egui::TextEdit::singleline(&mut st.filter)
                .hint_text("Filter parts")
                .desired_width(ui.available_width()),
        );
    }
    let rows = rows(st);
    let shown: Vec<usize> = rows
        .iter()
        .filter_map(|r| match r {
            Row::Part(k) => Some(*k),
            _ => None,
        })
        .collect();
    let mut act: Vec<(Row, Option<Option<String>>)> = Vec::new();
    let mut clicks: Vec<(usize, egui::Modifiers)> = Vec::new();
    let mut toggles: Vec<String> = Vec::new();
    let height = (rows.len() as f32 * ROW_H).min(ROW_H * 12.0);
    let mut scroll = egui::ScrollArea::vertical()
        .id_salt("studio-parts")
        .max_height(height.max(ROW_H))
        .auto_shrink([false, true]);
    // a part picked in the view: its row shown
    if let Some(k) = st.reveal.take()
        && let Some(i) = rows.iter().position(|r| *r == Row::Part(k))
    {
        scroll = scroll.vertical_scroll_offset((i as f32 * ROW_H - height * 0.4).max(0.0));
    }
    let mut hover_row = Vec::new();
    scroll.show_rows(ui, ROW_H, rows.len(), |ui, range| {
        for row in &rows[range] {
            let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), ROW_H), Sense::click());
            let p = ui.painter();
            let (indent, name, count, looks, sel) = match row {
                Row::Group(g, m, _) => (
                    0.0,
                    g.clone(),
                    m.len(),
                    m.iter()
                        .map(|&k| st.looks.get(k).cloned().flatten())
                        .collect::<Vec<_>>(),
                    !m.is_empty() && m.iter().all(|k| st.selected.contains(k)),
                ),
                Row::Part(k) => (
                    if st.groups.get(*k).is_some_and(|g| !g.is_empty()) {
                        18.0
                    } else {
                        0.0
                    },
                    st.names[*k].clone(),
                    st.counts.get(*k).copied().unwrap_or(1),
                    vec![st.looks.get(*k).cloned().flatten()],
                    st.selected.contains(k),
                ),
            };
            let members: Vec<usize> = match row {
                Row::Group(_, m, _) => m.clone(),
                Row::Part(k) => vec![*k],
            };
            // lit from the view: the part under the pointer there
            let lit = st.hover_view.is_some_and(|h| members.contains(&h));
            if sel {
                p.rect_filled(r, 3.0, t.on);
            } else if resp.hovered() || lit {
                p.rect_filled(r, 3.0, t.hover);
            }
            if resp.hovered() {
                hover_row = members.clone();
            }
            let mut x = r.left() + 4.0 + indent;
            if let Row::Group(g, _, open) = row {
                let a = Rect::from_center_size(pos2(x + 6.0, r.center().y), vec2(16.0, ROW_H));
                let ar = ui.interact(a, ui.scope_id().with(("open", g)), Sense::click());
                super::fg::disclosure(
                    ui.painter(),
                    a.center(),
                    *open,
                    if ar.hovered() { t.ink } else { t.ink2 },
                );
                if ar.clicked() {
                    toggles.push(g.clone());
                }
                x += 16.0;
            }
            // the chip: the look shared, else a hollow ring with a dot (mixed)
            let c = pos2(x + CHIP / 2.0, r.center().y);
            let same = looks.windows(2).all(|w| w[0] == w[1]);
            let look = if same {
                looks.first().cloned().flatten()
            } else {
                None
            };
            let own_colour = match row {
                Row::Part(k) => st.own_colour.get(*k).copied().flatten(),
                _ => None,
            };
            match (look.as_deref().and_then(|n| lib.find(n)), own_colour) {
                // its material's own look: that material's colour, not an empty ring
                (None, Some(rgb)) if same => {
                    let p = ui.painter();
                    p.circle_filled(c, CHIP / 2.0, Color32::from_rgb(rgb[0], rgb[1], rgb[2]));
                    p.circle_stroke(c, CHIP / 2.0, Stroke::new(1.0, Color32::from_black_alpha(110)));
                }
                (a, _) => chip(ui, c, CHIP / 2.0, a, t.ink2),
            }
            if !same {
                ui.painter().circle_filled(c, 2.5, t.ink2);
            }
            let cr = ui.interact(
                Rect::from_center_size(c, vec2(CHIP + 4.0, CHIP + 4.0)),
                ui.scope_id().with(("chip", &name, indent as u32)),
                Sense::click(),
            );
            let own = match row {
                Row::Part(k) => st.own.get(*k).cloned().flatten(),
                _ => None,
            };
            let project = match row {
                Row::Part(k) => st.own_project.get(*k).copied().unwrap_or(false),
                _ => false,
            };
            let cr = cr.on_hover_text(match (&look, &own) {
                (Some(l), _) => format!("{l} (click to change)"),
                (None, Some(m)) if same && project => {
                    format!("Material's own: {m} · Project (click to change)")
                }
                (None, Some(m)) if same => format!("Material's own: {m} (click to change)"),
                (None, _) if same => "its material's own look (click to change)".into(),
                _ => "mixed looks (click to set one)".into(),
            });
            egui::Popup::menu(&cr).show(|ui| {
                ui.set_max_width(240.0);
                if ui.button("Material's own").clicked() {
                    act.push((row.clone(), Some(None)));
                }
                for (fam, list) in palette(lib, "") {
                    ui.label(RichText::new(family_words(&fam)).small().color(t.ink2));
                    if let Some(n) = swatches(ui, &list, look.as_deref(), t.focus) {
                        act.push((row.clone(), Some(Some(n))));
                    }
                }
            });
            let g = ui
                .painter()
                .layout_no_wrap(name.clone(), super::theme::sans(13.0), t.ink);
            let tx = c.x + CHIP / 2.0 + 8.0;
            let w = (r.right() - 40.0 - tx).max(10.0);
            ui.painter()
                .with_clip_rect(Rect::from_min_size(pos2(tx, r.top()), vec2(w, ROW_H)))
                .galley(pos2(tx, r.center().y - g.size().y / 2.0), g, t.ink);
            let words = if matches!(row, Row::Group(..)) {
                format!("{count}")
            } else if count > 1 {
                format!("×{count}")
            } else {
                String::new()
            };
            ui.painter().text(
                pos2(r.right() - 6.0, r.center().y),
                egui::Align2::RIGHT_CENTER,
                words,
                super::theme::sans(11.0),
                t.ink2,
            );
            // what it is: a part's file and material; a group's folder
            let resp = resp.on_hover_text(match row {
                Row::Part(k) => {
                    let file = st
                        .files
                        .get(*k)
                        .filter(|f| !f.is_empty())
                        .cloned()
                        .unwrap_or_else(|| st.names[*k].clone());
                    match st.own.get(*k).cloned().flatten() {
                        Some(m) if st.own_project.get(*k).copied().unwrap_or(false) => {
                            format!("{file} · {m} · Project")
                        }
                        Some(m) => format!("{file} · {m}"),
                        None => format!("{file} · no material named"),
                    }
                }
                Row::Group(_, m, _) => m
                    .first()
                    .and_then(|&k| st.files.get(k))
                    .and_then(|f| std::path::Path::new(f).parent())
                    .map_or_else(|| name.clone(), |d| d.to_string_lossy().into_owned()),
            });
            // a swatch dropped on the row
            if let Some(name) = resp.dnd_release_payload::<String>() {
                act.push((row.clone(), Some(Some((*name).clone()))));
            }
            if resp.clicked() {
                match row {
                    Row::Part(k) => clicks.push((*k, ui.input(|i| i.modifiers))),
                    Row::Group(_, m, _) => {
                        let ctrl = ui.input(|i| i.modifiers.command || i.modifiers.ctrl);
                        if !ctrl {
                            st.selected.clear();
                        }
                        for k in m {
                            if !st.selected.contains(k) {
                                st.selected.push(*k);
                            }
                        }
                    }
                }
            }
        }
    });
    st.hover_row = hover_row;
    for g in toggles {
        if !st.open.remove(&g) {
            st.open.insert(g);
        }
    }
    for (k, m) in clicks {
        select(st, k, m.command || m.ctrl, m.shift, &shown);
    }
    for (row, look) in act {
        if let Some(look) = look {
            let to = targets(st, &row);
            apply(st, &to, look.as_deref());
        }
    }
    if !st.selected.is_empty() {
        let n = st.selected.len();
        ui.horizontal(|ui| {
            ui.add(
                egui::Label::new(RichText::new(format!("{n} selected")).small().color(t.ink2))
                    .wrap_mode(egui::TextWrapMode::Extend),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button("Deselect").clicked() {
                    st.selected.clear();
                }
                if ui
                    .button("Reset looks")
                    .on_hover_text("back to their materials' own")
                    .clicked()
                {
                    let to = st.selected.clone();
                    apply(st, &to, None);
                }
                if let Some(b) = st.brush.clone() {
                    let words = format!("Apply {b} to {n} part{}", if n == 1 { "" } else { "s" });
                    if ui.add(egui::Button::new(words).truncate()).clicked() {
                        let to = st.selected.clone();
                        apply(st, &to, Some(&b));
                    }
                }
            });
        });
    }

    // the overrides alone
    let over = overrides(st);
    if !over.is_empty() {
        egui::CollapsingHeader::new(RichText::new(format!("Overrides  {}", over.len())).color(t.ink))
            .id_salt("studio-overrides")
            .default_open(true)
            .show(ui, |ui| {
                let mut reset = None;
                let h = (over.len() as f32 * ROW_H).min(ROW_H * 8.0);
                egui::ScrollArea::vertical()
                    .id_salt("studio-overrides-list")
                    .max_height(h)
                    .auto_shrink([false, true])
                    .show_rows(ui, ROW_H, over.len(), |ui, range| {
                        for k in &over[range] {
                            ui.horizontal(|ui| {
                                ui.set_height(ROW_H - ui.spacing().item_spacing.y);
                                let look = st.looks[*k].clone().unwrap_or_default();
                                let (r, _) = ui.allocate_exact_size(vec2(CHIP, CHIP), Sense::hover());
                                chip(ui, r.center(), CHIP / 2.0 - 1.0, lib.find(&look), t.ink2);
                                ui.add(egui::Label::new(format!("{}: {look}", st.names[*k])).truncate());
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    if ui
                                        .small_button("×")
                                        .on_hover_text("Reset to the material's own")
                                        .clicked()
                                    {
                                        reset = Some(*k);
                                    }
                                });
                            });
                        }
                    });
                if let Some(k) = reset {
                    apply(st, &[k], None);
                }
                ui.horizontal(|ui| {
                    if ui.small_button("Reset all").clicked() {
                        apply(st, &over, None);
                    }
                    if !st.history.is_empty()
                        && ui
                            .small_button("Undo")
                            .on_hover_text("the last change of looks")
                            .clicked()
                    {
                        undo(st);
                    }
                });
            });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn studio(names: &[&str], groups: &[&str]) -> StudioUi {
        StudioUi {
            names: names.iter().map(|s| s.to_string()).collect(),
            groups: groups.iter().map(|s| s.to_string()).collect(),
            counts: vec![1; names.len()],
            looks: vec![None; names.len()],
            ..Default::default()
        }
    }

    #[test]
    fn the_tree_is_grouped_collapsed_and_filtered() {
        let mut st = studio(
            &["post", "pan", "m6_bolt", "m5_bolt"],
            &["frame", "frame", "hw", "hw"],
        );
        // collapsed: the groups alone
        assert_eq!(
            rows(&st),
            vec![
                Row::Group("frame".into(), vec![0, 1], false),
                Row::Group("hw".into(), vec![2, 3], false)
            ]
        );
        st.open.insert("hw".into());
        assert_eq!(rows(&st).len(), 4);
        // a filter opens what matches, and only that
        st.filter = "BOLT".into();
        assert_eq!(
            rows(&st),
            vec![
                Row::Group("hw".into(), vec![2, 3], true),
                Row::Part(2),
                Row::Part(3)
            ]
        );
        // no groups: the parts alone
        let st = studio(&["a", "b"], &["", ""]);
        assert_eq!(rows(&st), vec![Row::Part(0), Row::Part(1)]);
    }

    #[test]
    fn ctrl_and_shift_select_many_and_one_look_goes_to_them_all() {
        let mut st = studio(&["a", "b", "c", "d", "e"], &["", "", "", "", ""]);
        let shown = [0, 1, 2, 3, 4];
        select(&mut st, 1, false, false, &shown);
        select(&mut st, 3, false, true, &shown);
        assert_eq!(st.selected, vec![1, 2, 3]);
        select(&mut st, 2, true, false, &shown);
        assert_eq!(st.selected, vec![1, 3]);
        select(&mut st, 4, true, false, &shown);
        // a look on a selected row goes to the selection; on another row, to that row alone
        let to = targets(&st, &Row::Part(3));
        apply(&mut st, &to, Some("Brass"));
        assert_eq!(overrides(&st), vec![1, 3, 4]);
        let to = targets(&st, &Row::Part(0));
        assert_eq!(to, vec![0]);
        apply(&mut st, &[3], None);
        assert_eq!(overrides(&st), vec![1, 4]);
        // a click alone selects one
        select(&mut st, 0, false, false, &shown);
        assert_eq!(st.selected, vec![0]);
    }

    /// The tab's time per frame with `n` parts in 10 groups, all open (with the whole palette
    /// shown and a filter typed, when `busy`): mean over frames, ms.
    fn frame_ms(n: usize, busy: bool) -> f64 {
        let ctx = egui::Context::default();
        let shell = Shell::default();
        let lib = Appearances::builtin();
        let mut st = studio(&[], &[]);
        st.names = (0..n).map(|k| format!("part_{k}")).collect();
        st.groups = (0..n).map(|k| format!("group_{}", k % 10)).collect();
        st.counts = vec![3; n];
        st.looks = (0..n)
            .map(|k| (k % 7 == 0).then(|| "Brass".to_string()))
            .collect();
        st.open = (0..10).map(|g| format!("group_{g}")).collect();
        if busy {
            st.more = true;
            st.filter = "PART_1".into();
        }
        let input = || egui::RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(330.0, 860.0))),
            ..Default::default()
        };
        let mut run = || {
            let mut out = ctx.run_ui(input(), |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| super::ui(ui, &shell, &mut st, &lib));
            });
            out.textures_delta.clear();
        };
        // warmed, then the fastest of many: a loaded machine's stalls are noise, a cost that grows
        // with the parts is in every frame
        for _ in 0..5 {
            run();
        }
        (0..30)
            .map(|_| {
                let t0 = std::time::Instant::now();
                run();
                t0.elapsed().as_secs_f64() * 1000.0
            })
            .fold(f64::INFINITY, f64::min)
    }

    /// The parts are drawn only as far as they show: ten times the parts costs far less than ten
    /// times the frame (the overrides list, every override drawn, is the only part that grows).
    #[test]
    fn many_parts_keep_the_frame_flat() {
        let (a, b) = (frame_ms(250, false), frame_ms(2500, false));
        eprintln!("frame: 250 parts {a:.2} ms, 2500 parts {b:.2} ms");
        assert!(b < a * 4.0, "250 parts {a:.2} ms, 2500 parts {b:.2} ms");
        // the whole palette open and a filter typed
        let (c, d) = (frame_ms(250, true), frame_ms(2500, true));
        eprintln!("frame, palette open and filtered: 250 parts {c:.2} ms, 2500 parts {d:.2} ms");
        assert!(d < c * 4.0, "250 parts {c:.2} ms, 2500 parts {d:.2} ms");
    }

    #[test]
    fn the_filter_ignores_case_without_allocating_for_plain_names() {
        assert!(contains_ci("Post_Kit_FL", "kit_f"));
        assert!(!contains_ci("post", "posts"));
        assert!(contains_ci("Ünterlegscheibe", "ünter"));
        assert!(contains_ci("anything", ""));
    }

    #[test]
    fn each_change_of_looks_is_one_undo_step() {
        let mut st = studio(&["a", "b", "c"], &["", "", ""]);
        apply(&mut st, &[0, 1], Some("Brass"));
        apply(&mut st, &[2], Some("Copper"));
        // the same look again changes nothing, so it is no step
        apply(&mut st, &[2], Some("Copper"));
        assert_eq!(st.history.len(), 2);
        assert!(undo(&mut st));
        assert_eq!(st.looks, vec![Some("Brass".into()), Some("Brass".into()), None]);
        assert!(undo(&mut st));
        assert_eq!(overrides(&st), Vec::<usize>::new());
        assert!(!undo(&mut st));
        assert_eq!(family_words("paint"), "Paint & coating");
        assert_eq!(family_words("metal"), "Metal");
    }

    #[test]
    fn the_palette_searches_names_and_families() {
        let lib = Appearances::builtin();
        let all: usize = palette(&lib, "").iter().map(|f| f.1.len()).sum();
        assert_eq!(all, lib.all().count());
        let brass = palette(&lib, "brass");
        assert_eq!(brass.len(), 1);
        assert!(brass[0].1.iter().all(|a| a.name.to_lowercase().contains("brass")));
        let metals = palette(&lib, "metal");
        assert!(metals.iter().any(|f| f.0 == "metal"));
        assert!(palette(&lib, "zzzz").is_empty());
    }
}
