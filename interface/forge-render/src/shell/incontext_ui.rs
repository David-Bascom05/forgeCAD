//! Manage > In Context: a part's plane from an assembly that places it. The dialog lists the
//! folder's assemblies that place this part and the part's `in_context(..)` planes (each with its
//! source, a link); Add writes `ctxN = in_context(ASM, REFERENCE, at:, normal:, x:)` with the
//! frame worked out now, Update in Context brings every one up to the assembly's geometry (one
//! undo step). A sketch then sits on it (`sketch s(on: ctx1)`).

use super::fg::{FgAct, FgPanel};
use crate::shell::placed::Placed;
use egui::{Rect, pos2};
use forge_lang::error::Op;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct InContextUi {
    /// The folder's assemblies that place this part, by file name.
    pub assemblies: Vec<String>,
    pub asm: Option<String>,
    /// What to take, typed: `OCC.reference` (`base.plate.end`).
    pub reference: String,
    /// What the last Add or Update said.
    pub note: Option<String>,
}

impl InContextUi {
    /// For the part at `path`: the assemblies beside it that name it.
    pub fn new(path: &str) -> InContextUi {
        let p = std::path::Path::new(path);
        let me = p
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let mut assemblies: Vec<String> = p
            .parent()
            .and_then(|d| forge_dirs::fs::read_dir(d).ok())
            .into_iter()
            .flatten()
            .filter_map(|e| e.ok())
            .filter_map(|e| {
                let n = e.file_name().to_string_lossy().into_owned();
                let text = forge_dirs::fs::read_to_string(e.path()).ok()?;
                (n.ends_with(".fg") && n != me && text.contains(&format!("\"{me}\""))).then_some(n)
            })
            .collect();
        assemblies.sort();
        InContextUi {
            asm: assemblies.first().cloned(),
            assemblies,
            ..Default::default()
        }
    }
}

/// The part's `NAME = in_context(ASM, REF, ..)` statements: name, assembly, reference.
pub fn sources(src: &str) -> Vec<(String, String, String)> {
    use forge_lang::syntax::{ExprKind, StmtKind};
    let Ok(prog) = forge_lang::syntax::parse(src) else {
        return vec![];
    };
    prog.iter()
        .filter_map(|s| {
            let StmtKind::Assign { name, value } = &s.kind else {
                return None;
            };
            let ExprKind::Call(f, args) = &value.kind else {
                return None;
            };
            if !matches!(&f.kind, ExprKind::Name(n) if n == "in_context") {
                return None;
            }
            let text = |k: usize| match args.get(k).map(|a| &a.value.kind) {
                Some(ExprKind::Str(s)) => s.clone(),
                _ => String::new(),
            };
            Some((name.clone(), text(0), text(1)))
        })
        .collect()
}

impl super::Shell {
    pub(super) fn fg_in_context_window(&mut self, ctx: &egui::Context) {
        use super::theme::{mono, sans};
        let Some(mut fg) = self.fg.take() else { return };
        let Some(mut ui_state) = fg.in_context.take() else {
            self.fg = Some(fg);
            return;
        };
        let t = self.theme;
        let v = self.view_rect;
        let mut places: Vec<(String, Rect)> = Vec::new();
        let mut out: Vec<FgAct> = Vec::new();
        let mut close = false;
        let have = sources(&fg.source);
        let at = pos2(v.center().x - 230.0, v.top() + 56.0);
        let shown = Self::window("In Context", "fg-incontext", &t, at, 460.0).show_placed(
            ctx,
            &mut places,
            |ui, places| {
                close = super::fgasm::dialog_head(ui, &t, "link", "In Context", "fg:incontext:close", places);
                if have.is_empty() {
                    ui.label(
                        egui::RichText::new("No plane of this part comes from an assembly yet")
                            .font(sans(12.0))
                            .color(t.ink2),
                    );
                }
                for (name, asm, reference) in &have {
                    let r = ui.label(
                        egui::RichText::new(format!("{name}  from {asm} \u{203a} {reference}"))
                            .font(mono(11.0))
                            .color(t.ink),
                    );
                    places.push((format!("fg:incontext:row:{name}"), r.rect));
                }
                let has_any = !have.is_empty();
                let r = ui
                    .add_enabled(
                        has_any,
                        egui::Button::new(egui::RichText::new("Update in Context").font(sans(12.0))),
                    )
                    .on_hover_text("Each plane's frame worked out again from its assembly, in one undo step")
                    .on_disabled_hover_text("No plane of this part comes from an assembly");
                places.push(("fg:incontext:update".into(), r.rect));
                if r.clicked() {
                    let (ops, failed) =
                        forge_lang::incontext::update_ops(&fg.source, std::path::Path::new(&fg.path));
                    ui_state.note = Some(match (ops.is_empty(), failed.first()) {
                        (_, Some((n, why))) => format!("{n} not updated: {why}"),
                        (true, None) => "Nothing to update".into(),
                        (false, None) => format!("{} planes brought up to date", ops.len() / 3),
                    });
                    if !ops.is_empty() {
                        out.push(FgAct::AsmOps(ops));
                    }
                }
                ui.separator();
                ui.label(
                    egui::RichText::new("Add a plane from an assembly")
                        .font(sans(12.0))
                        .color(t.ink),
                );
                if ui_state.assemblies.is_empty() {
                    ui.label(
                        egui::RichText::new("No assembly in this folder places this part")
                            .font(sans(12.0))
                            .color(t.ink2),
                    );
                }
                ui.horizontal_wrapped(|ui| {
                    for a in ui_state.assemblies.clone() {
                        let on = ui_state.asm.as_deref() == Some(a.as_str());
                        let r = super::fgdialog::chip(ui, &t, &a, on);
                        if r.clicked() {
                            ui_state.asm = Some(a.clone());
                        }
                        places.push((format!("fg:incontext:asm:{a}"), r.rect));
                    }
                });
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new("Reference").font(sans(12.0)).color(t.ink));
                    let r = ui.add(
                        egui::TextEdit::singleline(&mut ui_state.reference)
                            .desired_width(220.0)
                            .font(mono(11.0))
                            .hint_text("base.plate.end"),
                    );
                    places.push(("fg:incontext:ref".into(), r.rect));
                });
                let why = match (&ui_state.asm, ui_state.reference.trim().is_empty()) {
                    (None, _) => "Choose the assembly",
                    (_, true) => "Type the occurrence and its face: base.plate.end",
                    _ => "",
                };
                let r = ui
                    .add_enabled(
                        why.is_empty(),
                        egui::Button::new(egui::RichText::new("Add").font(sans(12.0))),
                    )
                    .on_disabled_hover_text(why);
                places.push(("fg:incontext:add".into(), r.rect));
                if r.clicked()
                    && let Some(asm) = ui_state.asm.clone()
                {
                    let taken: Vec<String> = fg
                        .feats
                        .iter()
                        .map(|f| f.id.clone())
                        .chain(have.iter().map(|h| h.0.clone()))
                        .collect();
                    let name = (1..)
                        .map(|k| format!("ctx{k}"))
                        .find(|n| !taken.contains(n))
                        .unwrap_or_default();
                    match forge_lang::incontext::statement(
                        &name,
                        std::path::Path::new(&fg.path),
                        &asm,
                        ui_state.reference.trim(),
                    ) {
                        Ok(text) => {
                            out.push(FgAct::Apply(Op::AddFeature { before: None, text }));
                            ui_state.note = Some(format!(
                                "Added plane {name} from {asm} \u{203a} {}. To sketch on it, start a sketch with on: {name}.",
                                ui_state.reference.trim()
                            ));
                            ui_state.reference.clear();
                        }
                        Err(why) => ui_state.note = Some(format!("Not added: {why}")),
                    }
                }
                if let Some(n) = &ui_state.note {
                    ui.label(egui::RichText::new(n).font(sans(12.0)).color(t.ink2));
                }
            },
        );
        if let Some(r) = shown {
            self.view_blocks.push(r.response.rect);
        }
        if !close {
            fg.in_context = Some(ui_state);
        }
        self.places.extend(places);
        fg.out.extend(out);
        self.fg = Some(fg);
    }
}

impl FgPanel {
    /// Manage > In Context: open, or closed again.
    pub fn toggle_in_context(&mut self) {
        self.in_context = match self.in_context {
            Some(_) => None,
            None => Some(InContextUi::new(&self.path)),
        };
    }
}
