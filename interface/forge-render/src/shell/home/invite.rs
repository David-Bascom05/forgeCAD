//! An invite accepted (research/hosted/HOME.md §5): the link an admin made
//! (`<server>/console/?home=invite#code=fgi_…`) opens the app's web build here, the code taken off
//! the address bar; on the desktop the link (or the server and the code) is pasted, from Account's
//! "Use an invite". The person chooses a password (typed twice), the server makes the account with
//! exactly the invite's role, teams and grants, and the app signs in with it: in a page the
//! server's session cookie, on the desktop a token kept in remotes.toml as any sign-in is. The
//! password goes to the server in that one request and the sign-in after it, and is dropped.

use super::super::Shell;
use super::super::theme::{self, S2, S3};
use super::api::{self, Call, Flow, Got, Job, Step, Target};
use egui::{Color32, Rect, RichText, vec2};
use forge_agent::json::Json;

/// The page, as it is filled.
#[derive(Default)]
pub struct Accept {
    /// The server's address (`https://forge.example.com`) and the code (`fgi_…`).
    pub server: String,
    pub code: String,
    /// What was pasted, on the desktop: a link, read into the two above.
    pub link: String,
    pub password: String,
    pub again: String,
    /// The account made: its name and site role.
    pub made: Option<(String, String)>,
    pub error: Option<String>,
    pub busy: bool,
    pub(super) job: Option<Job<Result<(String, String), String>>>,
}

/// An invite's link read: (the server's address, the code), if it is one.
pub fn read_link(link: &str) -> Option<(String, String)> {
    let l = link.trim();
    let (head, code) = l.split_once("#code=")?;
    let code = code.split(['&', ' ']).next()?.to_string();
    if !code.starts_with("fgi_") {
        return None;
    }
    let base = head.split("/console").next()?.trim_end_matches('/').to_string();
    (base.contains("://")).then_some((base, code))
}

impl Accept {
    /// What is missing before it can be sent, in words.
    pub fn missing(&self) -> Option<String> {
        if self.server.trim().is_empty() || self.code.trim().is_empty() {
            Some("Paste the invite's link first.".into())
        } else if self.password.chars().count() < 12 {
            Some("A password has at least 12 characters.".into())
        } else if self.password != self.again {
            Some("The two passwords are not the same: type it again.".into())
        } else {
            None
        }
    }
}

/// Accepting: the account made, then signed in with it.
fn flow(server: String, code: String, password: String) -> Flow<Result<(String, String), String>> {
    let name = super::super::signin::remote_name(&server);
    let mut stage = 0;
    let mut made = (String::new(), String::new());
    Box::new(move |got: Vec<Got>| {
        stage += 1;
        match stage {
            1 => Step::Ask(vec![Call::post(
                "/api/invites/accept",
                Json::obj(vec![
                    ("code", code.trim().into()),
                    ("password", password.as_str().into()),
                ]),
            )]),
            2 => match api::first(&name, &got) {
                Ok(j) => {
                    made = (api::text(&j, "name"), api::text(&j, "role"));
                    #[cfg(not(target_arch = "wasm32"))]
                    {
                        let signed = forge_remote::sync_url(&server).and_then(|url| {
                            let (token, _) = forge_remote::sign_in(&url, None, &made.0, &password)?;
                            forge_remote::remember(&name, &url, &token, None, std::path::Path::new(""))
                        });
                        Step::Done(match signed {
                            Ok(()) => Ok(made.clone()),
                            Err(e) => Err(format!(
                                "Your account {} is made, but this computer could not sign in with it ({e}). Sign in from the where row.",
                                made.0
                            )),
                        })
                    }
                    #[cfg(target_arch = "wasm32")]
                    {
                        Step::Ask(vec![Call::post(
                            "/api/signin",
                            Json::obj(vec![
                                ("name", made.0.as_str().into()),
                                ("password", password.as_str().into()),
                            ]),
                        )])
                    }
                }
                Err(e) => Step::Done(Err(match got.first() {
                    // the server's own sentence says what to do ("Ask for a new one."); a 401
                    // here is the code's, not a sign-in's
                    Some(Ok((400..=499, body))) => Json::parse(body)
                        .ok()
                        .and_then(|j| j.get("error").and_then(Json::str).map(str::to_string))
                        .unwrap_or(e),
                    _ => e,
                })),
            },
            _ => Step::Done(match api::first(&name, &got) {
                Ok(_) => {
                    super::web::with(|w| {
                        for s in w.servers.iter_mut() {
                            s.2 = true;
                        }
                    });
                    super::web::told();
                    Ok(made.clone())
                }
                Err(e) => Err(format!(
                    "Your account {} is made, but signing in failed: {e}",
                    made.0
                )),
            }),
        }
    })
}

impl Shell {
    /// The invite's page, in place of Home's section.
    pub(super) fn invite_ui(&mut self, ui: &mut egui::Ui, r: Rect) {
        let ctx = ui.ctx().clone();
        let t = self.theme;
        let mut places: Vec<(String, Rect)> = vec![];
        let mut child = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(r.shrink2(vec2(S3 + S2, S3)))
                .layout(egui::Layout::top_down(egui::Align::Min)),
        );
        let ui = &mut child;
        // long rows wrap at any width (a 480 px window too)
        ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Wrap);
        ui.set_max_width(ui.available_width().min(560.0));
        ui.spacing_mut().item_spacing = vec2(S2, S2);
        let Some(a) = self.home.invite.as_mut() else {
            return;
        };
        if let Some(j) = &mut a.job {
            match j.poll() {
                Some(Ok(m)) => {
                    a.job = None;
                    a.busy = false;
                    a.password.clear();
                    a.again.clear();
                    a.made = Some(m);
                    self.home.servers = None;
                    self.home.admin_asked = false;
                }
                Some(Err(e)) => {
                    a.job = None;
                    a.busy = false;
                    a.error = Some(e);
                }
                None => ctx.request_repaint_after(std::time::Duration::from_millis(30)),
            }
        }
        let a = self.home.invite.as_mut().expect("shown");
        let host = if a.server.is_empty() {
            "a ForgeCAD server".to_string()
        } else {
            super::super::signin::remote_name(&a.server)
        };
        ui.label(
            RichText::new(format!("Join {host}"))
                .font(theme::heading())
                .color(t.ink),
        );
        let mut close = false;
        if let Some((name, role)) = &a.made {
            let l = ui.label(
                RichText::new(format!(
                    "Welcome, {name}. Your account on {host} is made, as {}, and you are signed in.",
                    if role == "member" {
                        "a member".to_string()
                    } else {
                        format!("an {role}")
                    }
                ))
                .color(t.success),
            );
            places.push(("invite:made".into(), l.rect));
            let b = ui.add(
                egui::Button::new(RichText::new("Go to Documents").color(Color32::WHITE)).fill(t.accent),
            );
            places.push(("invite:done".into(), b.rect));
            close = b.clicked();
        } else {
            ui.label(
                RichText::new("An admin invited you. Choose your password: it signs you in from now on.")
                    .color(t.ink2),
            );
            if !cfg!(target_arch = "wasm32") {
                ui.label(RichText::new("The invite's link").color(t.ink2));
                let l = ui.add(
                    egui::TextEdit::singleline(&mut a.link)
                        .hint_text("https://forge.example.com/console/?home=invite#code=fgi_…")
                        .desired_width(f32::INFINITY),
                );
                places.push(("invite:link".into(), l.rect));
                if l.changed() {
                    match read_link(&a.link) {
                        Some((s, c)) => {
                            a.server = s;
                            a.code = c;
                            a.error = None;
                        }
                        None => {
                            a.server.clear();
                            a.code.clear();
                            if !a.link.trim().is_empty() {
                                a.error = Some(
                                    "That is not an invite's link: it ends in #code=fgi_… Paste the whole link."
                                        .into(),
                                );
                            }
                        }
                    }
                }
            } else if a.code.is_empty() {
                ui.label(
                    RichText::new("This page has no invite code: open the whole link you were sent.")
                        .color(t.error),
                );
            }
            egui::Grid::new("invite-form")
                .num_columns(2)
                .spacing(vec2(S3, S2))
                .show(ui, |ui| {
                    ui.add(egui::Label::new(RichText::new("Password").color(t.ink2)).extend());
                    let p = ui.add(
                        egui::TextEdit::singleline(&mut a.password)
                            .password(true)
                            .hint_text("at least 12 characters")
                            .desired_width(260.0),
                    );
                    places.push(("invite:password".into(), p.rect));
                    ui.end_row();
                    ui.add(egui::Label::new(RichText::new("Again").color(t.ink2)).extend());
                    let p = ui.add(
                        egui::TextEdit::singleline(&mut a.again)
                            .password(true)
                            .desired_width(260.0),
                    );
                    places.push(("invite:again".into(), p.rect));
                    ui.end_row();
                });
            let why = a.missing();
            if let (Some(w), false) = (&why, a.again.is_empty()) {
                let l = ui.label(RichText::new(w).font(theme::small()).color(t.error));
                places.push(("invite:why".into(), l.rect));
            }
            if let Some(e) = &a.error {
                let l = ui.label(RichText::new(e).color(t.error));
                places.push(("invite:error".into(), l.rect));
            }
            let off = if a.busy { Some("Joining") } else { why.as_deref() };
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = S2;
                let b = ui.add_enabled(
                    off.is_none(),
                    egui::Button::new(RichText::new("Join").color(Color32::WHITE)).fill(t.accent),
                );
                let b = match off {
                    Some(w) => b.on_disabled_hover_text(w),
                    None => b,
                };
                places.push(("invite:join".into(), b.rect));
                if b.clicked() {
                    a.busy = true;
                    a.error = None;
                    a.job = Some(Job::start(
                        &ctx,
                        Target::Url(a.server.clone()),
                        flow(a.server.clone(), a.code.clone(), a.password.clone()),
                    ));
                }
                if a.busy {
                    ui.add(egui::Spinner::new().size(14.0).color(t.ink2));
                }
                let c = ui.button("Cancel");
                places.push(("invite:cancel".into(), c.rect));
                close |= c.clicked();
            });
        }
        self.places.extend(places);
        if close {
            self.home.invite = None;
            self.home.section = super::Section::Documents;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_link_reads_into_its_server_and_code() {
        assert_eq!(
            read_link(" https://forge.example.com/console/?home=invite#code=fgi_abc "),
            Some(("https://forge.example.com".into(), "fgi_abc".into()))
        );
        assert_eq!(
            read_link("http://127.0.0.1:8080/console/?home=invite#code=fgi_x"),
            Some(("http://127.0.0.1:8080".into(), "fgi_x".into()))
        );
        assert_eq!(read_link("https://x/console/#code=fgr_reset"), None);
        assert_eq!(read_link("fgi_abc"), None);
        let mut a = Accept {
            server: "http://x".into(),
            code: "fgi_1".into(),
            password: "short".into(),
            ..Default::default()
        };
        assert!(a.missing().unwrap().contains("12"));
        a.password = "a long walk by the harbour".into();
        a.again = "a long walk by the river".into();
        assert!(a.missing().unwrap().contains("not the same"));
        a.again = a.password.clone();
        assert_eq!(a.missing(), None);
    }
}
