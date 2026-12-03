//! Replace Component: an occurrence's part file swapped for another beside it. The new file is
//! chosen from the folder's parts; `replace::plan` says which references carry over, which are
//! remapped (old → new) and which are the person's to pick (each from the new part's names for
//! that role). Nothing is written until Replace, one op (`ReplaceOccurrence`), one undo step.

use super::fg::FgAct;
use super::fgasm::{AsmPanel, dialog_head};
use crate::shell::placed::Placed;
use egui::{Rect, pos2};
use forge_lang::replace::Plan;
use std::collections::BTreeMap;

pub struct ReplaceUi {
    pub id: String,
    /// The file it is placed from now.
    pub from: String,
    /// The folder's other part files, by the name a `part(..)` writes.
    pub files: Vec<String>,
    pub to: Option<String>,
    /// The chosen file's plan, or why there is none.
    pub plan: Option<Result<Plan, String>>,
    /// The person's picks for the references the plan couldn't remap.
    pub picks: BTreeMap<String, String>,
}

impl ReplaceUi {
    /// For the occurrence `id` placed from `from`, in the document at `doc`.
    pub fn new(id: &str, from: &str, doc: &str) -> ReplaceUi {
        let path = std::path::Path::new(doc);
        let own = path.file_name().map(|n| n.to_string_lossy().into_owned());
        let mut files: Vec<String> = path
            .parent()
            .and_then(|d| forge_dirs::fs::read_dir(d).ok())
            .into_iter()
            .flatten()
            .filter_map(|e| e.ok())
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|n| n.ends_with(".fg") && Some(n) != own.as_ref() && n != from)
            .collect();
        files.sort();
        ReplaceUi {
            id: id.to_string(),
            from: from.to_string(),
            files,
            to: None,
            plan: None,
            picks: BTreeMap::new(),
        }
    }

    /// `file` chosen: its plan made against the document's text.
    pub fn choose(&mut self, file: &str, src: &str, doc: &str) {
        let dir = std::path::Path::new(doc).parent();
        self.to = Some(file.to_string());
        self.picks.clear();
        self.plan = Some(forge_lang::replace::plan(src, dir, &self.id, file).map_err(|e| e.text()));
    }

    /// What's still to pick before Replace: the references with no pick.
    pub fn missing(&self) -> Vec<String> {
        match &self.plan {
            Some(Ok(p)) => p
                .unmapped
                .iter()
                .filter(|u| !self.picks.contains_key(&u.reference))
                .map(|u| u.reference.clone())
                .collect(),
            _ => vec![],
        }
    }

    /// The op Replace sends, once every reference has a name on the new part.
    pub fn op(&self) -> Option<forge_lang::error::Op> {
        let Some(Ok(p)) = &self.plan else { return None };
        if !self.missing().is_empty() {
            return None;
        }
        let picks: Vec<(String, String)> = self.picks.iter().map(|(a, b)| (a.clone(), b.clone())).collect();
        Some(p.op(&picks))
    }
}

impl super::Shell {
    pub(super) fn replace_window(
        ctx: &egui::Context,
        t: &super::theme::Theme,
        v: Rect,
        a: &mut AsmPanel,
        (src, doc): (&str, &str),
        out: &mut Vec<FgAct>,
        places: &mut Vec<(String, Rect)>,
    ) -> Option<Rect> {
        use super::theme::{mono, sans};
        let r = a.replacing.as_mut()?;
        let mut close = false;
        let mut send = None;
        let mut chosen = None;
        let at = pos2(v.center().x - 240.0, v.top() + 56.0);
        let shown = Self::window("Replace Component", "asm-replace", t, at, 480.0).show_placed(
            ctx,
            places,
            |ui, places| {
                close = dialog_head(
                    ui,
                    t,
                    "replaceface",
                    "Replace Component",
                    "asm:replacewin",
                    places,
                );
                ui.label(
                    egui::RichText::new(format!("{} is placed from {}. Replace it with:", r.id, r.from))
                        .font(sans(12.0))
                        .color(t.ink2),
                );
                if r.files.is_empty() {
                    ui.label(
                        egui::RichText::new("No other part files in this folder")
                            .font(sans(12.0))
                            .color(t.ink2),
                    );
                }
                ui.horizontal_wrapped(|ui| {
                    for f in &r.files {
                        let resp = super::fgdialog::chip(ui, t, f, r.to.as_deref() == Some(f.as_str()));
                        if resp.clicked() {
                            chosen = Some(f.clone());
                        }
                        places.push((format!("asm:replace:file:{f}"), resp.rect));
                    }
                });
                match &r.plan {
                    None => {}
                    Some(Err(why)) => {
                        ui.label(
                            egui::RichText::new(format!("Can't replace: {why}"))
                                .font(sans(12.0))
                                .color(t.error),
                        );
                    }
                    Some(Ok(p)) => {
                        ui.add_space(4.0);
                        let line = |ui: &mut egui::Ui, text: String, c: egui::Color32| {
                            ui.label(egui::RichText::new(text).font(sans(12.0)).color(c));
                        };
                        line(
                            ui,
                            format!(
                                "{} kept as written, {} remapped, {} to pick",
                                p.kept.len(),
                                p.remapped.len(),
                                p.unmapped.len()
                            ),
                            t.ink2,
                        );
                        for (old, new) in &p.remapped {
                            let resp = ui.label(
                                egui::RichText::new(format!("{}.{old}  →  {}.{new}", r.id, r.id))
                                    .font(mono(11.0))
                                    .color(t.ink),
                            );
                            places.push((format!("asm:replace:remapped:{old}"), resp.rect));
                        }
                        for u in &p.unmapped {
                            line(
                                ui,
                                format!(
                                    "{}.{} has no match on {}: pick what it is",
                                    r.id, u.reference, p.to
                                ),
                                t.error,
                            );
                            ui.horizontal_wrapped(|ui| {
                                for c in &u.candidates {
                                    let on = r.picks.get(&u.reference) == Some(c);
                                    let resp = super::fgdialog::chip(ui, t, c, on);
                                    if resp.clicked() {
                                        r.picks.insert(u.reference.clone(), c.clone());
                                    }
                                    places.push((format!("asm:replace:pick:{}:{c}", u.reference), resp.rect));
                                }
                            });
                        }
                    }
                }
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    let op = r.op();
                    let why = match (&r.to, &r.plan, r.missing().len()) {
                        (None, _, _) => "Choose the part to put in its place".to_string(),
                        (_, Some(Err(_)), _) => "The chosen part doesn't build".to_string(),
                        (_, _, n) if n > 0 => format!("{n} reference(s) still to pick"),
                        _ => String::new(),
                    };
                    let resp = ui
                        .add_enabled(
                            op.is_some(),
                            egui::Button::new(egui::RichText::new("Replace").font(sans(12.0))),
                        )
                        .on_disabled_hover_text(why.as_str());
                    places.push(("asm:replace:ok".into(), resp.rect));
                    if resp.clicked() {
                        send = op;
                    }
                    if Self::fg_button(ui, "Cancel", "asm:replace:cancel".into(), places) {
                        close = true;
                    }
                    if !why.is_empty() {
                        ui.label(egui::RichText::new(why).font(sans(12.0)).color(t.ink2));
                    }
                });
            },
        );
        if let Some(f) = chosen {
            r.choose(&f, src, doc);
        }
        if let Some(op) = send {
            out.push(FgAct::AsmOps(vec![op]));
            close = true;
        }
        if close {
            a.replacing = None;
        }
        shown.map(|s| s.response.rect)
    }
}
