//! Assemble > Cut: an assembly cut, `NAME = cut(TOOL, through: [..])`. The tool is one of the
//! assembly's top-level occurrences (a cutter placed as a reference stays out of the BOM), the
//! occurrences it goes through any others; OK writes the statement, the part files untouched.

use super::fg::FgAct;
use super::fgasm::{AsmPanel, dialog_head};
use crate::shell::placed::Placed;
use egui::{Rect, pos2};
use forge_lang::error::Op;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct CutForm {
    pub tool: Option<String>,
    pub through: Vec<String>,
}

impl CutForm {
    /// What OK writes, once a tool and something to cut are chosen.
    pub fn op(&self, taken: &[String]) -> Option<Op> {
        let tool = self.tool.as_ref()?;
        if self.through.is_empty() {
            return None;
        }
        let name = (1..)
            .map(|k| format!("cut{k}"))
            .find(|n| !taken.contains(n))
            .unwrap_or_default();
        Some(Op::AddFeature {
            before: None,
            text: format!("{name} = cut({tool}, through: [{}])", self.through.join(", ")),
        })
    }
}

impl super::Shell {
    pub(super) fn cut_window(
        ctx: &egui::Context,
        t: &super::theme::Theme,
        v: Rect,
        a: &mut AsmPanel,
        taken: &[String],
        out: &mut Vec<FgAct>,
        places: &mut Vec<(String, Rect)>,
    ) -> Option<Rect> {
        use super::theme::sans;
        let occs: Vec<String> = a
            .insts
            .iter()
            .filter(|i| !i.path.contains('.') && !i.suppressed)
            .map(|i| i.path.clone())
            .collect();
        let f = a.cut_form.as_mut()?;
        let mut close = false;
        let mut send = None;
        let at = pos2(v.center().x - 220.0, v.top() + 56.0);
        let shown = Self::window("Cut", "asm-cut", t, at, 440.0).show_placed(ctx, places, |ui, places| {
            close = dialog_head(ui, t, "combine", "Cut", "asm:cutwin", places);
            ui.label(
                egui::RichText::new("Takes the tool's solid out of the occurrences it goes through, where they are placed; the part files stay as they are.")
                    .font(sans(12.0))
                    .color(t.ink2),
            );
            ui.label(egui::RichText::new("Tool").font(sans(12.0)).color(t.ink));
            ui.horizontal_wrapped(|ui| {
                for o in &occs {
                    let on = f.tool.as_deref() == Some(o.as_str());
                    let r = super::fgdialog::chip(ui, t, o, on);
                    if r.clicked() {
                        f.tool = Some(o.clone());
                        f.through.retain(|x| x != o);
                    }
                    places.push((format!("asm:cut:tool:{o}"), r.rect));
                }
            });
            ui.label(egui::RichText::new("Through").font(sans(12.0)).color(t.ink));
            ui.horizontal_wrapped(|ui| {
                for o in occs.iter().filter(|o| f.tool.as_deref() != Some(o.as_str())) {
                    let on = f.through.contains(o);
                    let r = super::fgdialog::chip(ui, t, o, on);
                    if r.clicked() {
                        if on {
                            f.through.retain(|x| x != o);
                        } else {
                            f.through.push(o.clone());
                        }
                    }
                    places.push((format!("asm:cut:through:{o}"), r.rect));
                }
            });
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                let op = f.op(taken);
                let why = match (&f.tool, f.through.is_empty()) {
                    (None, _) => "Choose the tool",
                    (_, true) => "Choose what it goes through",
                    _ => "",
                };
                // the primary action, in the accent as the other dialogs' OK
                let on = op.is_some();
                let label = egui::RichText::new("OK")
                    .font(super::theme::medium(12.0))
                    .color(if on { egui::Color32::WHITE } else { t.ink2 });
                let r = ui
                    .add_enabled(on, egui::Button::new(label).fill(if on { t.accent } else { t.raised }))
                    .on_disabled_hover_text(why);
                places.push(("asm:cut:ok".into(), r.rect));
                if r.clicked() {
                    send = op;
                }
                if Self::fg_button(ui, "Cancel", "asm:cut:cancel".into(), places) {
                    close = true;
                }
                if !why.is_empty() {
                    ui.label(egui::RichText::new(why).font(sans(12.0)).color(t.ink2));
                }
            });
        });
        if let Some(op) = send {
            out.push(FgAct::AsmOps(vec![op]));
            close = true;
        }
        if close {
            a.cut_form = None;
        }
        shown.map(|s| s.response.rect)
    }
}
