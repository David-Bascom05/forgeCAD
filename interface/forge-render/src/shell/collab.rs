//! A served part's people and state, over the view's bottom-left (research/hosted/DESIGN.md
//! §17.10): who else is in the part and what each has open (Q8: a bubble with the name and the
//! feature, no cursors), whether this copy is connected or offline with edits waiting (Q7), the
//! edits the server refused (the refusal list), and Release (Q10: any editor; the server signs
//! the tag). None of it shows for a LOCAL part.

use super::Shell;
use super::theme::{self, S1, S2, S3};
use crate::shell::placed::Placed;
use egui::{Align2, Color32, Rect, Sense, Stroke, StrokeKind, pos2, vec2};

/// A refused edit as the list shows it.
#[derive(Clone, Debug, PartialEq)]
pub struct RefusedRow {
    pub id: u64,
    /// The edit, in words ("Set t = 3").
    pub what: String,
    /// Why the server refused it.
    pub why: String,
}

/// What the strip shows; the GUI fills it from the part's session each frame.
#[derive(Clone, Debug, Default)]
pub struct Collab {
    /// The others in the part: (account, feature open or "").
    pub people: Vec<(String, String)>,
    /// The connection is down: edits are taken here and wait.
    pub offline: bool,
    /// Edits made here, not yet acknowledged.
    pub waiting: usize,
    pub refused: Vec<RefusedRow>,
    /// The last release: (revision, tag, by whom).
    pub released: Option<(String, String, String)>,
    /// The refusal list's window is up.
    pub list_open: bool,
    /// The Release dialog is up, and its reason so far.
    pub release_open: bool,
    pub reason: String,
    /// The feature last said to the others (presence), so it is said once per change.
    pub said_feature: Option<Option<String>>,
}

impl Collab {
    /// The state in words, and its colour's role.
    pub fn state(&self) -> (String, State) {
        match (self.offline, self.waiting) {
            (true, 0) => ("Offline: edits are kept here".into(), State::Offline),
            (true, 1) => ("Offline: 1 edit waiting to send".into(), State::Offline),
            (true, n) => (format!("Offline: {n} edits waiting to send"), State::Offline),
            (false, 0) => ("Synced".into(), State::Synced),
            (false, 1) => ("Sending 1 edit".into(), State::Sending),
            (false, n) => (format!("Sending {n} edits"), State::Sending),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum State {
    Synced,
    Sending,
    Offline,
}

/// Text as a sentence: its first letter a capital, a full stop at its end.
pub fn sentence(s: &str) -> String {
    let s = s.trim();
    let mut c = s.chars();
    let mut out: String = match c.next() {
        Some(f) => f.to_uppercase().chain(c).collect(),
        None => return String::new(),
    };
    if !out.ends_with(['.', '!', '?', ':']) {
        out.push('.');
    }
    out
}

/// A refused edit's reason in the app's words where it knows the server's ("no param boss.d":
/// "boss has no parameter d"), else the server's as a sentence.
pub fn refusal_words(why: &str) -> String {
    if let Some(p) = why.trim().strip_prefix("no param ") {
        let p = p.trim();
        return match p.rsplit_once('.') {
            Some((feature, name)) if !feature.is_empty() && !name.is_empty() => {
                format!("{feature} has no parameter {name}.")
            }
            _ => format!("There is no parameter {p}."),
        };
    }
    sentence(why)
}

/// What the people bubbles and the strip say of one person.
pub fn person_words(name: &str, feature: &str) -> String {
    if feature.is_empty() {
        format!("{name} is in this part")
    } else {
        format!("{name} has {feature} open")
    }
}

/// A person's bubble colour: fixed per name, so it reads the same on every screen.
pub fn person_colour(name: &str) -> Color32 {
    // FNV-1a over the name, onto a few hues that read on either theme
    const HUES: [Color32; 8] = [
        Color32::from_rgb(0x2E, 0x7D, 0xD1),
        Color32::from_rgb(0x7B, 0x4F, 0xC9),
        Color32::from_rgb(0x1F, 0x93, 0x7A),
        Color32::from_rgb(0xC2, 0x4E, 0x8A),
        Color32::from_rgb(0xB8, 0x6E, 0x12),
        Color32::from_rgb(0x4B, 0x7F, 0x2A),
        Color32::from_rgb(0xC0, 0x45, 0x3A),
        Color32::from_rgb(0x3D, 0x6B, 0x8F),
    ];
    let mut h: u32 = 0x811c_9dc5;
    for b in name.bytes() {
        h = (h ^ b as u32).wrapping_mul(0x0100_0193);
    }
    HUES[(h % HUES.len() as u32) as usize]
}

/// The first letter of a name, upper-case, for its bubble.
pub fn initial(name: &str) -> String {
    name.chars()
        .next()
        .map(|c| c.to_uppercase().collect())
        .unwrap_or_default()
}

/// One person's round bubble with their initial.
pub fn bubble(p: &egui::Painter, centre: egui::Pos2, radius: f32, name: &str, edge: Color32) {
    p.circle_filled(centre, radius, person_colour(name));
    p.circle_stroke(centre, radius, Stroke::new(1.0, edge));
    p.text(
        centre,
        Align2::CENTER_CENTER,
        initial(name),
        theme::medium(radius * 1.1),
        Color32::WHITE,
    );
}

impl Shell {
    /// The strip over the view's bottom-left: state, people, the refusal list's button, Release.
    pub(super) fn collab_strip(&mut self, ui: &mut egui::Ui) {
        if self.sketch.is_some() || self.view_rect.width() < 320.0 {
            return;
        }
        let t = self.theme;
        let v = self.view_rect;
        let Some(c) = self.fg.as_ref().and_then(|f| f.collab.clone()) else {
            return;
        };
        let (state, kind) = c.state();
        let dot = match kind {
            State::Synced => t.success,
            State::Sending => t.accent,
            State::Offline => t.warn,
        };
        let state_g = ui.fonts_mut(|f| f.layout_no_wrap(state.clone(), theme::small(), t.ink));
        let refused = if c.refused.is_empty() {
            None
        } else {
            Some(format!("Not shared ({})", c.refused.len()))
        };
        let refused_g = refused
            .as_ref()
            .map(|r| ui.fonts_mut(|f| f.layout_no_wrap(r.clone(), theme::small(), t.error)));
        let release_g = ui.fonts_mut(|f| f.layout_no_wrap("Release…".into(), theme::small(), t.ink));
        let bub = 11.0;
        let people_w = c.people.len() as f32 * (2.0 * bub + 4.0);
        let h = theme::CONTROL_H + 2.0 * S1;
        let mut w = S3 + 10.0 + S1 + state_g.size().x + S3;
        if !c.people.is_empty() {
            w += people_w + S2;
        }
        let refused_w = refused_g.as_ref().map_or(0.0, |g| g.size().x + 2.0 * S2);
        if refused_g.is_some() {
            w += refused_w + S2;
        }
        let release_w = release_g.size().x + 2.0 * S2;
        w += release_w + S1;
        let r = Rect::from_min_size(pos2(v.left() + 10.0, v.bottom() - 10.0 - h), vec2(w, h));
        let p = ui.painter().clone();
        p.rect_filled(r.translate(vec2(0.0, 2.0)).expand(1.0), theme::R2, t.shadow);
        p.rect_filled(r, theme::R2, t.surface);
        p.rect_stroke(r, theme::R2, Stroke::new(1.0, t.line), StrokeKind::Inside);
        let mut x = r.left() + S3;
        // 10 px: the theme's colours read as colours at that size on the strip
        p.circle_filled(pos2(x + 5.0, r.center().y), 5.0, dot);
        x += 10.0 + S1;
        let sr = Rect::from_min_size(pos2(x, r.top()), vec2(state_g.size().x, h));
        let sg = state_g.size();
        p.galley(pos2(x, r.center().y - sg.y * 0.5), state_g, t.ink);
        let hover = match kind {
            State::Offline => {
                "Not connected to the server. Edits you make are kept on this computer and sent \
                 when it connects again; any the server refuses are listed under Not shared."
            }
            State::Sending => "Edits made here are on their way to the server.",
            State::Synced => "Every edit made here is on the server.",
        };
        ui.interact(sr, ui.scope_id().with("collab:state"), Sense::hover())
            .on_hover_text(hover);
        self.note("collab:state", sr);
        x += sg.x + S3;
        for (name, feature) in &c.people {
            let centre = pos2(x + bub, r.center().y);
            bubble(&p, centre, bub, name, t.surface);
            let br = Rect::from_center_size(centre, vec2(2.0 * bub, 2.0 * bub));
            let resp = ui.interact(br, ui.scope_id().with(("collab:person", name)), Sense::hover());
            let words = person_words(name, feature);
            resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, &words));
            resp.on_hover_text(&words);
            self.note(format!("collab:person:{name}"), br);
            x += 2.0 * bub + 4.0;
        }
        if !c.people.is_empty() {
            x += S2 - 4.0;
        }
        let mut open_list = false;
        if let Some(g) = refused_g {
            let b = Rect::from_min_size(
                pos2(x, r.center().y - theme::CONTROL_H * 0.5),
                vec2(refused_w, theme::CONTROL_H),
            );
            let resp = ui.interact(b, ui.scope_id().with("collab:refused"), Sense::click());
            let label = refused.clone().unwrap_or_default();
            resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &label));
            p.rect_filled(b, theme::R1, if resp.hovered() { t.hover } else { t.raised });
            p.rect_stroke(b, theme::R1, Stroke::new(1.0, t.error), StrokeKind::Inside);
            let gs = g.size();
            p.galley(b.center() - gs * 0.5, g, t.error);
            open_list = resp
                .on_hover_text("Edits the server refused: see what and why")
                .clicked();
            self.note("collab:refused", b);
            x += refused_w + S2;
        }
        let b = Rect::from_min_size(
            pos2(x, r.center().y - theme::CONTROL_H * 0.5),
            vec2(release_w, theme::CONTROL_H),
        );
        let resp = ui.interact(b, ui.scope_id().with("collab:release"), Sense::click());
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Release…"));
        p.rect_filled(b, theme::R1, if resp.hovered() { t.hover } else { t.raised });
        p.rect_stroke(b, theme::R1, Stroke::new(1.0, t.line), StrokeKind::Inside);
        let gs = release_g.size();
        p.galley(b.center() - gs * 0.5, release_g, t.ink);
        let open_release = resp
            .on_hover_text("Release this part: a new revision, its exports, and a tag the server signs")
            .clicked();
        self.note("collab:release", b);
        self.view_blocks.push(r);
        self.note("collab", r);
        if let Some(fg) = &mut self.fg
            && let Some(cc) = &mut fg.collab
        {
            if open_list {
                cc.list_open = true;
            }
            if open_release {
                cc.release_open = true;
            }
        }
    }

    /// The refusal list and the Release dialog, when up.
    pub(super) fn collab_windows(&mut self, ctx: &egui::Context) {
        self.refused_window(ctx);
        self.release_window(ctx);
    }

    fn refused_window(&mut self, ctx: &egui::Context) {
        let Some(c) = self.fg.as_ref().and_then(|f| f.collab.as_ref()) else {
            return;
        };
        if !c.list_open {
            return;
        }
        let rows = c.refused.clone();
        let t = self.theme;
        let area = super::dialog_area(ctx);
        let mut dismiss: Option<Option<u64>> = None;
        let mut close = false;
        let placed_before = self.places.len();
        let (_, sizing) = egui::Window::new("Not shared")
            .id(egui::Id::unique("collab-refused"))
            .frame(super::fgasm::dialog_frame(&t))
            .collapsible(false)
            .resizable(false)
            .order(egui::Order::Foreground)
            .default_pos(area.center() - vec2(200.0, 140.0))
            .constrain_to(area)
            .show_sizing(ctx, |ui| {
                ui.set_max_width(420.0);
                ui.label(
                    egui::RichText::new(
                        "The server refused these edits. They are not in the shared part: make \
                         them again if you still want them.",
                    )
                    .font(theme::sans(13.0)),
                );
                ui.add_space(8.0);
                if rows.is_empty() {
                    ui.label(
                        egui::RichText::new("Nothing refused.")
                            .font(theme::small())
                            .color(t.ink2),
                    );
                }
                egui::ScrollArea::vertical().max_height(280.0).show(ui, |ui| {
                    for row in &rows {
                        ui.horizontal(|ui| {
                            ui.vertical(|ui| {
                                ui.set_width(320.0);
                                ui.label(egui::RichText::new(&row.what).font(theme::medium(13.0)));
                                ui.label(egui::RichText::new(&row.why).font(theme::small()).color(t.ink2));
                            });
                            let b = ui.button("Dismiss");
                            self.places
                                .push((format!("collab:refused:dismiss:{}", row.id), b.rect));
                            if b.clicked() {
                                dismiss = Some(Some(row.id));
                            }
                        });
                        ui.add_space(4.0);
                    }
                });
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if !rows.is_empty() {
                        let b = ui.button("Dismiss all");
                        self.places.push(("collab:refused:all".into(), b.rect));
                        if b.clicked() {
                            dismiss = Some(None);
                        }
                        ui.add_space(8.0);
                    }
                    let b = ui.button("Close");
                    self.places.push(("collab:refused:close".into(), b.rect));
                    if b.clicked() {
                        close = true;
                    }
                });
            });
        if sizing {
            self.places.truncate(placed_before);
        }
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            close = true;
        }
        if let Some(fg) = &mut self.fg {
            if let Some(d) = dismiss {
                fg.out.push(super::fg::FgAct::DismissRefused(d));
                if d.is_none() {
                    close = true;
                }
            }
            if close && let Some(c) = &mut fg.collab {
                c.list_open = false;
            }
        }
    }

    fn release_window(&mut self, ctx: &egui::Context) {
        let Some(c) = self.fg.as_ref().and_then(|f| f.collab.as_ref()) else {
            return;
        };
        if !c.release_open {
            return;
        }
        let mut reason = c.reason.clone();
        let blocked = c.offline || c.waiting > 0;
        let t = self.theme;
        let area = super::dialog_area(ctx);
        let mut go = false;
        let mut close = false;
        let placed_before = self.places.len();
        let (_, sizing) = egui::Window::new("Release this part")
            .id(egui::Id::unique("collab-release"))
            .frame(super::fgasm::dialog_frame(&t))
            .collapsible(false)
            .resizable(false)
            .order(egui::Order::Foreground)
            .default_pos(area.center() - vec2(190.0, 100.0))
            .constrain_to(area)
            .show_sizing(ctx, |ui| {
                ui.set_max_width(380.0);
                ui.label(
                    egui::RichText::new(
                        "The server builds the part as it is on the server, writes its exports \
                         and a new revision, and signs the release tag with its key. Everyone in \
                         the part is told. Your account is recorded as the releaser.",
                    )
                    .font(theme::sans(13.0)),
                );
                ui.add_space(8.0);
                ui.label(egui::RichText::new("Reason").font(theme::small()).color(t.ink2));
                let f = ui.add(
                    egui::TextEdit::singleline(&mut reason)
                        .hint_text("What this release is for")
                        .desired_width(360.0),
                );
                self.places.push(("collab:release:reason".into(), f.rect));
                if blocked {
                    ui.add_space(4.0);
                    ui.label(
                        egui::RichText::new(if c.offline {
                            "You are offline: connect first, so the release is of the shared part."
                        } else {
                            "Your last edits are still being sent: wait until they are on the server."
                        })
                        .font(theme::small())
                        .color(t.warn),
                    );
                }
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    let ok = super::materials::button_at(
                        ui,
                        &t,
                        Rect::from_min_size(ui.cursor().min, vec2(96.0, theme::CONTROL_H)),
                        "Release",
                        true,
                        !blocked && !reason.trim().is_empty(),
                    );
                    self.places.push(("collab:release:ok".into(), ok.rect));
                    go = ok.clicked();
                    ui.add_space(8.0);
                    let b = ui.button("Cancel");
                    self.places.push(("collab:release:cancel".into(), b.rect));
                    close = b.clicked();
                });
            });
        if sizing {
            self.places.truncate(placed_before);
        }
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            close = true;
        }
        if let Some(fg) = &mut self.fg {
            if go {
                fg.out.push(super::fg::FgAct::Release(reason.trim().to_string()));
                close = true;
            }
            if let Some(c) = &mut fg.collab {
                c.reason = if close { String::new() } else { reason };
                if close {
                    c.release_open = false;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_state_says_what_waits() {
        let mut c = Collab::default();
        assert_eq!(c.state().0, "Synced");
        c.waiting = 2;
        assert_eq!(c.state(), ("Sending 2 edits".into(), State::Sending));
        c.offline = true;
        assert_eq!(
            c.state(),
            ("Offline: 2 edits waiting to send".into(), State::Offline)
        );
        c.waiting = 1;
        assert_eq!(c.state().0, "Offline: 1 edit waiting to send");
    }

    #[test]
    fn a_person_reads_the_same_everywhere() {
        assert_eq!(person_colour("ana"), person_colour("ana"));
        assert_eq!(initial("ana"), "A");
        assert_eq!(initial(""), "");
        assert_eq!(person_words("bo", "boss"), "bo has boss open");
        assert_eq!(person_words("bo", ""), "bo is in this part");
    }

    #[test]
    fn reasons_read_as_sentences() {
        assert_eq!(refusal_words("no param boss.d"), "boss has no parameter d.");
        assert_eq!(refusal_words("no param w"), "There is no parameter w.");
        assert_eq!(
            refusal_words("you can view this part, not edit it"),
            "You can view this part, not edit it."
        );
        assert_eq!(
            sentence("the name or password is wrong, or the sign-in has ended"),
            "The name or password is wrong, or the sign-in has ended."
        );
        assert_eq!(sentence("Done."), "Done.");
        assert_eq!(sentence(""), "");
    }
}
