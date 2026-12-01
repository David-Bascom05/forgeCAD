//! 3D Model › Import DXF: a DXF beside the part laid on a plane as a sketch, its curves fixed
//! (`import("f.dxf", layer: ..)` in the sketch), and extruded if a depth is given. The dialog lists
//! the folder's DXF files, then the chosen one's layers (with how many curves each), the units it
//! is in (scaled to mm) and what it leaves out; OK writes the sketch, then the extrude.

use super::fg::{FgAct, FgPanel};
use crate::shell::placed::Placed;
use egui::{Rect, pos2};
use forge_lang::error::Op;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct DxfUi {
    /// The .dxf files beside the part.
    pub files: Vec<String>,
    pub file: Option<String>,
    /// The chosen file's layers, with how many curves each; its units; what it leaves out.
    pub layers: Vec<(String, usize)>,
    pub units: String,
    pub skipped: String,
    /// Layers chosen: none chosen is all of them.
    pub chosen: Vec<String>,
    pub plane: &'static str,
    /// The extrude's depth, as typed (mm); empty: the sketch only.
    pub depth: String,
    pub note: Option<String>,
}

impl DxfUi {
    /// For the part at `path`: the DXF files in its folder, the first chosen.
    pub fn new(path: &str) -> DxfUi {
        let dir = std::path::Path::new(path)
            .parent()
            .map(std::path::Path::to_path_buf);
        let mut files: Vec<String> = dir
            .and_then(|d| forge_dirs::fs::read_dir(d).ok())
            .into_iter()
            .flatten()
            .filter_map(|e| e.ok())
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|n| n.to_ascii_lowercase().ends_with(".dxf"))
            .collect();
        files.sort();
        let mut ui = DxfUi {
            files,
            plane: "xy",
            ..DxfUi::default()
        };
        if let Some(f) = ui.files.first().cloned() {
            ui.choose(path, &f);
        }
        ui
    }

    /// `file` chosen: its layers, units and what it leaves out, read now.
    pub fn choose(&mut self, path: &str, file: &str) {
        self.file = Some(file.to_string());
        self.chosen.clear();
        self.layers.clear();
        self.note = None;
        let at = std::path::Path::new(path)
            .parent()
            .map_or_else(|| file.into(), |d| d.join(file));
        let read = forge_dirs::fs::read(&at)
            .map_err(|e| e.to_string())
            .and_then(|b| forge_draw::dxf_read::read(&String::from_utf8_lossy(&b)));
        match read {
            Ok(d) => {
                let mut by: std::collections::BTreeMap<String, usize> = Default::default();
                for (l, _) in &d.curves {
                    *by.entry(l.clone()).or_default() += 1;
                }
                self.layers = by.into_iter().collect();
                self.units = match d.mm {
                    25.4 => "inches, scaled to mm".into(),
                    304.8 => "feet, scaled to mm".into(),
                    10.0 => "centimetres, scaled to mm".into(),
                    1000.0 => "metres, scaled to mm".into(),
                    _ => "mm".into(),
                };
                self.skipped = d
                    .skipped
                    .iter()
                    .map(|(k, n)| format!("{n} {}", k.to_lowercase()))
                    .collect::<Vec<_>>()
                    .join(", ");
                if self.layers.is_empty() {
                    self.note = Some("No lines, arcs, circles, polylines, ellipses or splines in it".into());
                }
            }
            Err(why) => self.note = Some(format!("Can't read {file}: {why}")),
        }
    }

    /// What OK writes: the sketch, then (with a depth) its extrude; `taken` the names in use.
    pub fn ops(&self, taken: &[String]) -> Result<Vec<Op>, String> {
        let file = self.file.as_ref().ok_or("Choose a DXF file")?;
        if self.layers.is_empty() {
            return Err("It has nothing to lay on a sketch".into());
        }
        let depth = match self.depth.trim() {
            "" => None,
            t => match t.parse::<f64>() {
                Ok(v) if v > 0.0 && v.is_finite() => Some(v),
                _ => return Err("The depth is a length above 0 mm".into()),
            },
        };
        let name = (1..)
            .map(|k| format!("dxf{k}"))
            .find(|n| !taken.contains(n))
            .unwrap_or_default();
        let layer = match &self.chosen[..] {
            [] => String::new(),
            [one] => format!(", layer: \"{one}\""),
            many => format!(
                ", layer: [{}]",
                many.iter()
                    .map(|l| format!("\"{l}\""))
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
        };
        let mut ops = vec![Op::AddFeature {
            before: None,
            text: format!(
                "sketch {name}(on: {}) {{\n  all = import(\"{file}\"{layer})\n}}",
                self.plane
            ),
        }];
        // the depth a param of the extrude's, as the app's tools write one
        if let Some(d) = depth {
            let body = format!("{name}_body");
            ops.push(Op::AddFeature {
                before: None,
                text: format!("{body} = extrude({name}, d)"),
            });
            ops.push(Op::AddLocalParam {
                feature: vec![forge_lang::syntax::Seg {
                    name: body,
                    index: vec![],
                }],
                name: "d".into(),
                value: forge_lang::error::Literal {
                    value: d,
                    dim: forge_lang::values::Dim::Length,
                },
            });
        }
        Ok(ops)
    }
}

impl FgPanel {
    /// 3D Model › Import DXF: its dialog, or closed again.
    pub fn toggle_dxf(&mut self) {
        self.dxf = match self.dxf {
            Some(_) => None,
            None => Some(DxfUi::new(&self.path)),
        };
    }
}

impl super::Shell {
    pub(super) fn fg_dxf_window(&mut self, ctx: &egui::Context) {
        use super::theme::{mono, sans};
        let Some(mut fg) = self.fg.take() else { return };
        let Some(mut d) = fg.dxf.take() else {
            self.fg = Some(fg);
            return;
        };
        let t = self.theme;
        let v = self.view_rect;
        let mut places: Vec<(String, Rect)> = Vec::new();
        let mut out: Vec<FgAct> = Vec::new();
        let mut close = false;
        let taken: Vec<String> = fg.feats.iter().map(|f| f.id.clone()).collect();
        let path = fg.path.clone();
        let at = pos2(v.center().x - 240.0, v.top() + 48.0);
        let shown = Self::window("Import DXF", "fg-dxf", &t, at, 480.0).show_placed(
            ctx,
            &mut places,
            |ui, places| {
                close = super::fgasm::dialog_head(ui, &t, "import", "Import DXF", "fg:dxf:close", places);
                let ink2 = |s: &str| egui::RichText::new(s.to_string()).font(sans(12.0)).color(t.ink2);
                if d.files.is_empty() {
                    ui.label(ink2("No DXF file beside this part: put one in its folder"));
                }
                ui.label(egui::RichText::new("File").font(sans(12.0)).color(t.ink));
                let mut pick = None;
                ui.horizontal_wrapped(|ui| {
                    for f in &d.files {
                        let r = super::fgdialog::chip(ui, &t, f, d.file.as_deref() == Some(f.as_str()));
                        if r.clicked() {
                            pick = Some(f.clone());
                        }
                        places.push((format!("fg:dxf:file:{f}"), r.rect));
                    }
                });
                if let Some(f) = pick {
                    d.choose(&path, &f);
                }
                if !d.layers.is_empty() {
                    // what the sketch will take, said as it stands
                    let took = if d.chosen.is_empty() {
                        "Layers: all (choose to take only some)".to_string()
                    } else {
                        format!("Layers: {}", d.chosen.join(", "))
                    };
                    ui.label(egui::RichText::new(took).font(sans(12.0)).color(t.ink));
                    ui.horizontal_wrapped(|ui| {
                        for (l, n) in d.layers.clone() {
                            let on = d.chosen.contains(&l);
                            let r = super::fgdialog::chip(
                                ui,
                                &t,
                                &format!("{l} \u{b7} {n} curve{}", if n == 1 { "" } else { "s" }),
                                on,
                            );
                            if r.clicked() {
                                if on {
                                    d.chosen.retain(|x| x != &l);
                                } else {
                                    d.chosen.push(l.clone());
                                }
                            }
                            places.push((format!("fg:dxf:layer:{l}"), r.rect));
                        }
                    });
                    ui.label(ink2(&format!(
                        "Units: {}{}",
                        d.units,
                        if d.skipped.is_empty() {
                            String::new()
                        } else {
                            format!(" \u{b7} left out: {}", d.skipped)
                        }
                    )));
                }
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new("On").font(sans(12.0)).color(t.ink));
                    for p in ["xy", "xz", "yz"] {
                        let r = super::fgdialog::chip(ui, &t, p, d.plane == p);
                        if r.clicked() {
                            d.plane = p;
                        }
                        places.push((format!("fg:dxf:plane:{p}"), r.rect));
                    }
                    ui.label(egui::RichText::new("Extrude").font(sans(12.0)).color(t.ink));
                    let r = ui.add(
                        egui::TextEdit::singleline(&mut d.depth)
                            .desired_width(60.0)
                            .font(mono(11.0))
                            .hint_text("none"),
                    );
                    places.push(("fg:dxf:depth".into(), r.rect));
                    ui.label(ink2("mm"));
                });
                let ops = d.ops(&taken);
                ui.horizontal(|ui| {
                    let on = ops.is_ok();
                    let label = egui::RichText::new("OK")
                        .font(super::theme::medium(12.0))
                        .color(if on { egui::Color32::WHITE } else { t.ink2 });
                    let r = ui
                        .add_enabled(
                            on,
                            egui::Button::new(label).fill(if on { t.accent } else { t.raised }),
                        )
                        .on_disabled_hover_text(ops.as_ref().err().cloned().unwrap_or_default());
                    places.push(("fg:dxf:ok".into(), r.rect));
                    if r.clicked()
                        && let Ok(ops) = &ops
                    {
                        out.push(FgAct::Ops(ops.clone()));
                        close = true;
                    }
                    if Self::fg_button(ui, "Cancel", "fg:dxf:cancel".into(), places) {
                        close = true;
                    }
                });
                if let Err(why) = &ops {
                    let r = ui.label(egui::RichText::new(why).font(sans(12.0)).color(t.ink2));
                    places.push(("fg:dxf:why".into(), r.rect));
                }
                if let Some(n) = &d.note {
                    ui.label(egui::RichText::new(n).font(sans(12.0)).color(t.warn));
                }
            },
        );
        if let Some(r) = shown {
            self.view_blocks.push(r.response.rect);
        }
        if !close {
            fg.dxf = Some(d);
        }
        self.places.extend(places);
        fg.out.extend(out);
        self.fg = Some(fg);
    }
}
