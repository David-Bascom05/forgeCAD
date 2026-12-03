//! Home › Account (research/hosted/HOME.md §4): for a signed-in server, the profile, the
//! password, passkeys, device tokens, the active sessions, and signing out here. Every request
//! goes to the server's existing API off the UI thread; every refusal is worded by the app.
//! What the server has no route for yet (a display name; a session's client and address) is a
//! row with its control off and its reason.

use super::super::Shell;
use super::super::theme::{self, S1, S2, S3};
use super::{ago, count, now_s};
use egui::{Color32, Rect, RichText, vec2};
use forge_agent::json::Json;
use std::sync::mpsc::Receiver;

/// A passkey on the account.
#[derive(Clone, Debug, PartialEq)]
pub struct Passkey {
    pub id: u64,
    pub label: String,
    pub created: u64,
}

/// A token on the account: a device's, or a signed-in session's.
#[derive(Clone, Debug, PartialEq)]
pub struct Token {
    pub id: u64,
    pub kind: String,
    pub label: String,
    pub created: u64,
    pub last_seen: u64,
    /// A session's client ("desktop", "browser") and the address it signed in from.
    pub client: Option<String>,
    pub address: Option<String>,
    /// The one this computer signed in with.
    pub this: bool,
}

/// What the page asks of the server.
#[derive(Clone, Debug, PartialEq)]
pub enum Ask {
    Load,
    Password { old: String, new: String },
    Mint { label: String },
    Display { display: String },
    Revoke { id: u64, session: bool },
    RemovePasskey { id: u64 },
    SignOut,
}

/// The server's answer, in the app's words.
#[derive(Clone, Debug)]
pub enum Reply {
    Loaded {
        name: String,
        role: String,
        display: String,
        version: String,
        passkeys: Vec<Passkey>,
        tokens: Vec<Token>,
    },
    Done {
        said: String,
        minted: Option<String>,
        /// The tokens as they are after it (a mint: the new one listed at once).
        tokens: Option<Vec<Token>>,
    },
    SignedOut(String),
    Failed(String),
}

#[derive(Default)]
pub struct Account {
    /// The server shown (a remotes.toml name); None: the first signed-in one.
    pub server: Option<String>,
    pub name: String,
    pub role: String,
    /// The display name as the server keeps it, and as it is being typed.
    pub display: String,
    pub display_edit: String,
    /// The server's build (`/api/info`).
    pub version: String,
    pub passkeys: Vec<Passkey>,
    pub tokens: Vec<Token>,
    pub loaded: bool,
    /// The last refusal, worded; the last thing done.
    pub error: Option<String>,
    pub said: Option<String>,
    /// A device token just made: shown once, here, until Done.
    pub minted: Option<String>,
    pub old_pw: String,
    pub new_pw: String,
    pub label: String,
    pub busy: bool,
    /// Load again at the next frame.
    want_load: bool,
    /// Asked while another ask ran: sent when it is answered.
    next: Option<Ask>,
    job: Option<Receiver<Reply>>,
    /// The app had focus last frame: coming back (from the browser's passkey page) reloads.
    focused: bool,
}

impl Account {
    /// Asked again at the next frame (shown, or back from the browser).
    pub fn reload(&mut self) {
        self.want_load = true;
    }

    /// The device tokens and the sessions.
    pub fn devices(&self) -> impl Iterator<Item = &Token> {
        self.tokens.iter().filter(|t| t.kind != "session")
    }

    pub fn sessions(&self) -> impl Iterator<Item = &Token> {
        self.tokens.iter().filter(|t| t.kind == "session")
    }
}

/// A server's refusal in the app's words (§4: every refusal is worded by the app).
#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
fn worded(server: &str, status: u16, body: &str) -> String {
    let why = forge_agent::json::Json::parse(body)
        .ok()
        .and_then(|j| j.get("error").and_then(Json::str).map(str::to_string))
        .unwrap_or_default();
    match status {
        401 => format!("Your sign-in to {server} has ended or was revoked. Sign in again."),
        403 => format!(
            "{server} did not allow that{}. Ask an owner of {server} if you need it.",
            if why.is_empty() {
                String::new()
            } else {
                format!(": {why}")
            }
        ),
        404 => format!(
            "{server} has no such thing any more{}. Refresh to see what is there now.",
            if why.is_empty() {
                String::new()
            } else {
                format!(" ({why})")
            }
        ),
        _ if !why.is_empty() => {
            let why = why.trim_end_matches('.');
            format!("{server} refused it: {why}. Change it and try again.")
        }
        _ => format!("{server} answered {status}. Try again, and if it goes on, ask its owner."),
    }
}

/// Asks the server (off the UI thread): the answer in the app's words.
#[cfg(not(target_arch = "wasm32"))]
pub fn run(server: &str, ask: &Ask) -> Reply {
    let Some(r) = forge_remote::user_remotes()
        .into_iter()
        .find(|r| r.name == server)
    else {
        return Reply::Failed(format!(
            "{server} is not in this computer's servers any more. Sign in to it again."
        ));
    };
    if !r.signed_in() {
        return Reply::Failed(format!("You are not signed in to {server}. Sign in first."));
    }
    crate::tls::install();
    let remote = r.remote();
    let call = |method: &str, path: &str, body: Option<Json>| -> Result<Json, String> {
        let text = body.map(|b| {
            let mut s = String::new();
            b.write(&mut s);
            s
        });
        let (status, got) = forge_remote::http_send(&remote, method, path, text.as_deref()).map_err(|e| {
            format!("{server} could not be reached ({e}). Check that it is running and try again.")
        })?;
        if status != 200 {
            // a wrong current password is the password's, not an ended sign-in
            if status == 401 && path == "/api/password" {
                return Err("Your current password is not right. Type it again.".into());
            }
            return Err(worded(server, status, &got));
        }
        Json::parse(&got).map_err(|_| {
            format!("{server}'s answer was not understood. It may be a different version: ask its owner.")
        })
    };
    let num = |j: &Json, k: &str| j.get(k).and_then(Json::num).unwrap_or(0.0) as u64;
    let text = |j: &Json, k: &str| j.get(k).and_then(Json::str).unwrap_or("").to_string();
    let list = |j: &Json, k: &str| -> Vec<Json> {
        match j.get(k) {
            Some(Json::Arr(v)) => v.clone(),
            _ => vec![],
        }
    };
    let tokens_of = |tk: &Json| -> Vec<Token> {
        list(tk, "tokens")
            .iter()
            .map(|t| Token {
                id: num(t, "id"),
                kind: text(t, "kind"),
                label: text(t, "label"),
                created: num(t, "created"),
                last_seen: t
                    .get("last_used")
                    .and_then(Json::num)
                    .map_or_else(|| num(t, "last_seen"), |v| v as u64),
                client: t.get("client").and_then(Json::str).map(str::to_string),
                address: t.get("address").and_then(Json::str).map(str::to_string),
                this: matches!(t.get("this"), Some(Json::Bool(true))),
            })
            .collect()
    };
    let res = (|| -> Result<Reply, String> {
        match ask {
            Ask::Load => {
                let me = call("GET", "/api/me", None)?;
                let name = text(&me, "name");
                let pk = call("GET", "/api/passkeys", None)?;
                let tk = call("GET", &format!("/api/accounts/{name}/tokens"), None)?;
                let info = call("GET", "/api/info", None).ok();
                Ok(Reply::Loaded {
                    role: text(&me, "role"),
                    display: text(&me, "display"),
                    version: info.as_ref().map(|i| text(i, "version")).unwrap_or_default(),
                    passkeys: list(&pk, "passkeys")
                        .iter()
                        .map(|p| Passkey {
                            id: num(p, "id"),
                            label: text(p, "label"),
                            created: num(p, "created"),
                        })
                        .collect(),
                    tokens: tokens_of(&tk),
                    name,
                })
            }
            Ask::Password { old, new } => {
                call(
                    "POST",
                    "/api/password",
                    Some(Json::obj(vec![
                        ("old", old.as_str().into()),
                        ("new", new.as_str().into()),
                    ])),
                )?;
                Ok(Reply::Done {
                    said: format!("Your password on {server} is changed."),
                    minted: None,
                    tokens: None,
                })
            }
            Ask::Display { display } => {
                let got = call(
                    "POST",
                    "/api/me",
                    Some(Json::obj(vec![("display", display.as_str().into())])),
                )?;
                let d = text(&got, "display");
                Ok(Reply::Done {
                    said: if d.is_empty() {
                        "Your display name is cleared: your name shows.".into()
                    } else {
                        format!("Your display name on {server} is now \u{201c}{d}\u{201d}.")
                    },
                    minted: None,
                    tokens: None,
                })
            }
            Ask::Mint { label } => {
                let me = call("GET", "/api/me", None)?;
                let got = call(
                    "POST",
                    &format!("/api/accounts/{}/tokens", text(&me, "name")),
                    Some(Json::obj(vec![("label", label.as_str().into())])),
                )?;
                // listed at once, under the token shown (not "No device tokens." until a reload)
                let tk = call(
                    "GET",
                    &format!("/api/accounts/{}/tokens", text(&me, "name")),
                    None,
                )
                .ok();
                Ok(Reply::Done {
                    said: format!("A device token \u{201c}{label}\u{201d} was made on {server}."),
                    minted: Some(text(&got, "token")),
                    tokens: tk.as_ref().map(tokens_of),
                })
            }
            Ask::Revoke { id, session } => {
                let me = call("GET", "/api/me", None)?;
                call(
                    "POST",
                    &format!("/api/accounts/{}/tokens/{id}/revoke", text(&me, "name")),
                    Some(Json::obj(vec![])),
                )?;
                Ok(Reply::Done {
                    said: if *session {
                        "That session is signed out.".into()
                    } else {
                        "The device token is revoked: it no longer signs in.".into()
                    },
                    minted: None,
                    tokens: None,
                })
            }
            Ask::RemovePasskey { id } => {
                call(
                    "POST",
                    &format!("/api/passkeys/{id}/remove"),
                    Some(Json::obj(vec![])),
                )?;
                Ok(Reply::Done {
                    said: "The passkey is removed.".into(),
                    minted: None,
                    tokens: None,
                })
            }
            Ask::SignOut => {
                // the server first; the token here is forgotten whatever it says (it may be
                // revoked already)
                let ended = call("POST", "/api/signout", Some(Json::obj(vec![])));
                forge_remote::forget(server).map_err(|e| {
                    format!("Signed out of {server}, but this computer could not forget the sign-in: {e}")
                })?;
                Ok(Reply::SignedOut(match ended {
                    Ok(_) => format!("Signed out of {server} on this computer."),
                    Err(_) => format!("This computer forgot its sign-in to {server}."),
                }))
            }
        }
    })();
    res.unwrap_or_else(Reply::Failed)
}

#[cfg(target_arch = "wasm32")]
pub fn run(_server: &str, _ask: &Ask) -> Reply {
    Reply::Failed("In a page your account is the server's own page for now.".into())
}

impl Shell {
    /// The server the page is for: the one chosen, else the first signed in.
    fn account_server(&self) -> Option<super::Server> {
        let servers = self.home.servers.clone().unwrap_or_default();
        let chosen = self.home.account.server.as_ref();
        servers
            .iter()
            .find(|s| s.signed_in && Some(&s.name) == chosen)
            .or_else(|| servers.iter().find(|s| s.signed_in))
            .cloned()
    }

    fn account_send(&mut self, ctx: &egui::Context, server: &str, ask: Ask) {
        let a = &mut self.home.account;
        // one at a time: an ask made while another runs goes next (never dropped)
        if a.job.is_some() {
            if ask != Ask::Load {
                a.next = Some(ask);
            }
            return;
        }
        a.busy = true;
        a.error = None;
        if ask != Ask::Load {
            a.said = None;
        }
        let (tx, rx) = std::sync::mpsc::channel();
        let server = server.to_string();
        let waker = ctx.clone();
        #[cfg(not(target_arch = "wasm32"))]
        std::thread::Builder::new()
            .name("home-account".into())
            .spawn(move || {
                let _ = tx.send(run(&server, &ask));
                waker.request_repaint();
            })
            .ok();
        #[cfg(target_arch = "wasm32")]
        {
            let _ = tx.send(run(&server, &ask));
            waker.request_repaint();
        }
        a.job = Some(rx);
    }

    fn account_poll(&mut self, ctx: &egui::Context, server: &str) {
        let focused = ctx.input(|i| i.focused);
        let a = &mut self.home.account;
        // back from the browser (Add passkey): the list as it is now, without a reload
        if focused && !a.focused && a.loaded {
            a.want_load = true;
        }
        a.focused = focused;
        if let Some(rx) = &a.job {
            match rx.try_recv() {
                Ok(r) => {
                    a.job = None;
                    a.busy = false;
                    match r {
                        Reply::Loaded {
                            name,
                            role,
                            display,
                            version,
                            passkeys,
                            tokens,
                        } => {
                            a.name = name;
                            a.role = role;
                            if a.display_edit == a.display {
                                a.display_edit = display.clone();
                            }
                            a.display = display;
                            a.version = version;
                            a.passkeys = passkeys;
                            a.tokens = tokens;
                            a.loaded = true;
                        }
                        Reply::Done { said, minted, tokens } => {
                            a.said = Some(said);
                            if let Some(t) = tokens {
                                a.tokens = t;
                            }
                            if minted.is_some() {
                                a.minted = minted;
                                a.label.clear();
                            }
                            a.old_pw.clear();
                            a.new_pw.clear();
                            a.want_load = true;
                        }
                        Reply::SignedOut(said) => {
                            *a = Account {
                                said: Some(said),
                                focused,
                                ..Default::default()
                            };
                            self.home.servers = None;
                            // signed out: nothing to load until a sign-in
                            return;
                        }
                        Reply::Failed(why) => a.error = Some(why),
                    }
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => {
                    ctx.request_repaint_after(std::time::Duration::from_millis(30));
                }
                Err(_) => {
                    a.job = None;
                    a.busy = false;
                }
            }
        }
        let a = &mut self.home.account;
        if a.job.is_none()
            && let Some(n) = a.next.take()
        {
            self.account_send(ctx, server, n);
            return;
        }
        let a = &mut self.home.account;
        if a.job.is_none() && (a.want_load || (!a.loaded && a.error.is_none())) {
            a.want_load = false;
            self.account_send(ctx, server, Ask::Load);
        }
    }

    /// The Account page.
    pub(super) fn account_ui(&mut self, ui: &mut egui::Ui, r: Rect) {
        let ctx = ui.ctx().clone();
        let t = self.theme;
        let mut child = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(r.shrink2(vec2(S3 + S2, S3)))
                .layout(egui::Layout::top_down(egui::Align::Min)),
        );
        let ui = &mut child;
        let Some(sv) = self.account_server() else {
            let mut places = vec![];
            let what = "You're not signed in to a server";
            let hint = match &self.home.account.said {
                Some(s) => s.clone(),
                None => "Your account lives on a ForgeCAD server. Sign in to one to see it here.".into(),
            };
            let hit = crate::shell::ux::empty_state(ui, &t, what, &hint, &["Sign in"], &mut places);
            self.places.extend(places);
            if hit.is_some() {
                let first = self
                    .home
                    .servers
                    .iter()
                    .flatten()
                    .next()
                    .map(|s| s.name.clone())
                    .unwrap_or_default();
                self.home_sign_in(&first);
            }
            return;
        };
        // in a page, until Home's Account is there too (H2): the server's own account page
        if cfg!(target_arch = "wasm32") {
            ui.label(
                RichText::new(format!("Your account on {}", sv.name))
                    .font(theme::heading())
                    .color(t.ink),
            );
            ui.label(RichText::new(&sv.web).font(theme::small()).color(t.ink2));
            ui.add_space(S2);
            ui.label(
                RichText::new(format!(
                    "Your profile, password, passkeys, device tokens and sessions are on {}'s own page for now.",
                    sv.name
                ))
                .color(t.ink2),
            );
            ui.add_space(S1);
            let b = ui.add(
                egui::Button::new(
                    RichText::new(format!("Manage your account on {}'s page", sv.name)).color(Color32::WHITE),
                )
                .fill(t.accent),
            );
            let b = b.on_hover_text(format!("Opens {}/console/ in a new tab", sv.web));
            self.places.push(("account:server_page".into(), b.rect));
            if b.clicked() {
                crate::plat::open_url(&format!("{}/console/#/me", sv.web));
            }
            return;
        }
        self.account_poll(&ctx, &sv.name);
        let mut ask: Option<Ask> = None;
        let mut places: Vec<(String, Rect)> = vec![];
        let mut open_url: Option<String> = None;
        let signed_in: Vec<String> = self
            .home
            .servers
            .iter()
            .flatten()
            .filter(|s| s.signed_in)
            .map(|s| s.name.clone())
            .collect();
        let mut pick: Option<String> = None;
        let mut clip = Rect::EVERYTHING;
        egui::ScrollArea::vertical()
            .id_salt("home-account")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                // two columns only where a session's row fits one: beside the side column at
                // 1400 px it is one, scrolled
                let wide = ui.available_width() >= 900.0;
                ui.set_max_width(if wide { 1100.0 } else { 640.0 });
                ui.spacing_mut().item_spacing = vec2(S2, S2);
                clip = ui.clip_rect();
                ui.horizontal(|ui| {
                    ui.label(RichText::new(format!("Your account on {}", sv.name)).font(theme::heading()).color(t.ink));
                    if self.home.account.busy {
                        ui.add(egui::Spinner::new().size(14.0).color(t.ink2));
                    }
                });
                let version = &self.home.account.version;
                let at = if version.is_empty() {
                    sv.web.clone()
                } else {
                    format!("{} \u{b7} ForgeCAD server {version}", sv.web)
                };
                ui.label(RichText::new(at).font(theme::small()).color(t.ink2));
                if signed_in.len() > 1 {
                    ui.horizontal_wrapped(|ui| {
                        for n in &signed_in {
                            let b = ui.add(egui::Button::new(n.as_str()).selected(*n == sv.name));
                            places.push((format!("account:server:{n}"), b.rect));
                            if b.clicked() {
                                pick = Some(n.clone());
                            }
                        }
                    });
                }
                let a = &mut self.home.account;
                if let Some(e) = &a.error {
                    ui.label(RichText::new(e).color(t.error));
                }
                if let Some(s) = &a.said {
                    ui.label(RichText::new(s).color(t.success));
                }
                if !a.loaded {
                    if a.busy {
                        crate::shell::ux::loading(ui, &t, &format!("Asking {} for your account", sv.name));
                    }
                    return;
                }
                let head = |ui: &mut egui::Ui, s: &str| {
                    ui.add_space(S3);
                    ui.label(RichText::new(s).font(theme::title()).color(t.ink));
                    ui.separator();
                };

                let now = now_s();
                // the page's parts: two columns when there's room, else one under another
                let mut part = |ui: &mut egui::Ui, k: usize| match k {
                    0 => {
                        head(ui, "Profile");
                        egui::Grid::new("account-profile").num_columns(2).spacing(vec2(S3, S2)).show(ui, |ui| {
                            ui.label(RichText::new("Name").color(t.ink2));
                            let n = ui.label(RichText::new(&a.name).strong()).on_hover_text("Your name on this server can't be changed");
                            places.push(("account:name".into(), n.rect));
                            ui.end_row();
                            ui.label(RichText::new("Role").color(t.ink2));
                            ui.label(&a.role);
                            ui.end_row();
                            ui.label(RichText::new("Display name").color(t.ink2));
                            ui.horizontal(|ui| {
                                let d = ui.add(
                                    egui::TextEdit::singleline(&mut a.display_edit)
                                        .hint_text(a.name.as_str())
                                        .desired_width(200.0),
                                );
                                places.push(("account:display".into(), d.rect));
                                let changed = a.display_edit.trim() != a.display && !a.busy;
                                let b = ui
                                    .add_enabled(changed, egui::Button::new("Save"))
                                    .on_disabled_hover_text("Type a new display name first");
                                places.push(("account:display:save".into(), b.rect));
                                if b.clicked() {
                                    ask = Some(Ask::Display {
                                        display: a.display_edit.trim().to_string(),
                                    });
                                }
                            });
                            ui.end_row();
                        });
                    }
                    1 => {
                        head(ui, "Password");
                        egui::Grid::new("account-password").num_columns(2).spacing(vec2(S3, S2)).show(ui, |ui| {
                            ui.label(RichText::new("Current password").color(t.ink2));
                            let o = ui.add(egui::TextEdit::singleline(&mut a.old_pw).password(true).desired_width(240.0));
                            places.push(("account:password:old".into(), o.rect));
                            ui.end_row();
                            ui.label(RichText::new("New password").color(t.ink2));
                            let n = ui.add(
                                egui::TextEdit::singleline(&mut a.new_pw)
                                    .password(true)
                                    .hint_text("at least 12 characters")
                                    .desired_width(240.0),
                            );
                            places.push(("account:password:new".into(), n.rect));
                            ui.end_row();
                        });
                        let ready = !a.old_pw.is_empty() && !a.new_pw.is_empty() && !a.busy;
                        let c = ui
                            .add_enabled(ready, egui::Button::new("Change password"))
                            .on_disabled_hover_text("Type your current password and a new one first");
                        places.push(("account:password:change".into(), c.rect));
                        if c.clicked() {
                            ask = Some(Ask::Password {
                                old: a.old_pw.clone(),
                                new: a.new_pw.clone(),
                            });
                        }
                    }
                    2 => {
                        head(ui, "Passkeys");
                        if a.passkeys.is_empty() {
                            ui.label(RichText::new("No passkeys yet: you sign in with your password.").color(t.ink2));
                        }
                        for k in &a.passkeys {
                            ui.horizontal(|ui| {
                                ui.label(RichText::new(&k.label).strong());
                                ui.label(RichText::new(format!("added {}", ago(now, k.created))).color(t.ink2));
                                let b = ui.button("Remove");
                                places.push((format!("account:passkey:remove:{}", k.id), b.rect));
                                if b.clicked() {
                                    ask = Some(Ask::RemovePasskey { id: k.id });
                                }
                            });
                        }
                        // no WebAuthn on the desktop: the server's own page, in the browser
                        let b = ui.button("Add passkey");
                        places.push(("account:passkey:add".into(), b.rect));
                        ui.label(RichText::new(format!("Opens {}'s sign-in page in your browser", sv.name)).font(theme::small()).color(t.ink2));
                        if b.clicked() {
                            open_url = Some(format!("{}/", sv.web));
                        }
                    }
                    3 => {
                        head(ui, "Device tokens");
                        ui.label(
                            RichText::new("A device token signs a script or another computer in as you, without your password.")
                                .font(theme::small())
                                .color(t.ink2),
                        );
                        if let Some(tok) = a.minted.clone() {
                            egui::Frame::new()
                                .fill(t.raised)
                                .stroke(egui::Stroke::new(1.0, t.accent))
                                .corner_radius(theme::R1)
                                .inner_margin(S2)
                                .show(ui, |ui| {
                                    ui.label(RichText::new("Your new device token").strong());
                                    let mut shown = tok.clone();
                                    let f = ui.add(egui::TextEdit::singleline(&mut shown).font(theme::code()).desired_width(f32::INFINITY));
                                    places.push(("account:token:value".into(), f.rect));
                                    ui.label(RichText::new("You won't see it again: copy it now.").color(t.warn));
                                    ui.horizontal(|ui| {
                                        let c = ui.button("Copy");
                                        places.push(("account:token:copy".into(), c.rect));
                                        if c.clicked() {
                                            ui.ctx().copy_text(tok.clone());
                                        }
                                        let d = ui.button("Done");
                                        places.push(("account:token:done".into(), d.rect));
                                        if d.clicked() {
                                            a.minted = None;
                                        }
                                    });
                                });
                        }
                        let devices: Vec<Token> = a.devices().cloned().collect();
                        if devices.is_empty() {
                            ui.label(RichText::new("No device tokens.").color(t.ink2));
                        }
                        for d in &devices {
                            ui.horizontal(|ui| {
                                ui.label(RichText::new(&d.label).strong());
                                let used = if d.last_seen > 0 { format!("last used {}", ago(now, d.last_seen)) } else { "never used".into() };
                                ui.label(RichText::new(format!("made {} \u{b7} {used}", ago(now, d.created))).color(t.ink2));
                                let b = ui.button("Revoke");
                                places.push((format!("account:token:revoke:{}", d.id), b.rect));
                                if b.clicked() {
                                    ask = Some(Ask::Revoke { id: d.id, session: false });
                                }
                            });
                        }
                        ui.horizontal(|ui| {
                            let l = ui.add(egui::TextEdit::singleline(&mut a.label).hint_text("what it's for, e.g. build server").desired_width(240.0));
                            places.push(("account:token:label".into(), l.rect));
                            let ok = !a.label.trim().is_empty() && !a.busy;
                            let m = ui
                                .add_enabled(ok, egui::Button::new("Make token"))
                                .on_disabled_hover_text("Say what the token is for first");
                            places.push(("account:token:mint".into(), m.rect));
                            if m.clicked() {
                                ask = Some(Ask::Mint { label: a.label.trim().to_string() });
                            }
                        });
                    }
                    4 => {
                        head(ui, "Active sessions");
                        let sessions: Vec<Token> = a.sessions().cloned().collect();
                        ui.label(RichText::new(format!("{} signed in.", count(sessions.len(), "session", "sessions"))).font(theme::small()).color(t.ink2));
                        for s in &sessions {
                            ui.horizontal(|ui| {
                                let word = s.client.clone().filter(|c| !c.is_empty()).unwrap_or_else(|| {
                                    if s.label.is_empty() { "session".to_string() } else { s.label.clone() }
                                });
                                ui.label(RichText::new(word).strong());
                                if let Some(at) = &s.address {
                                    ui.label(RichText::new(format!("from {at}")).color(t.ink2));
                                }
                                if s.this {
                                    ui.label(RichText::new("This one").color(t.accent));
                                }
                                let used = if s.last_seen > 0 { ago(now, s.last_seen) } else { ago(now, s.created) };
                                ui.label(RichText::new(format!("last used {used}")).color(t.ink2));
                                let b = ui
                                    .add_enabled(!s.this, egui::Button::new("Sign out"))
                                    .on_disabled_hover_text("This is this computer's session: use Sign out here, below");
                                places.push((format!("account:session:signout:{}", s.id), b.rect));
                                if b.clicked() {
                                    ask = Some(Ask::Revoke { id: s.id, session: true });
                                }
                            });
                        }
                    }
                    5 => {
                        head(ui, "Sign out");
                        ui.label(
                            RichText::new(format!("Signs this computer out of {} and forgets its sign-in here. Your documents stay.", sv.name))
                                .font(theme::small())
                                .color(t.ink2),
                        );
                        let o = ui.add(egui::Button::new(RichText::new("Sign out here").color(Color32::WHITE)).fill(t.error));
                        places.push(("account:signout".into(), o.rect));
                        if o.clicked() {
                            ask = Some(Ask::SignOut);
                        }
                    }
                    _ => {}
                };
                if wide {
                    ui.columns(2, |cols| {
                        // buttons their own width, not the column's
                        let left = egui::Layout::top_down(egui::Align::Min);
                        cols[0].with_layout(left, |ui| {
                            for k in [0, 1, 5] {
                                part(ui, k);
                            }
                        });
                        cols[1].with_layout(left, |ui| {
                            for k in [2, 3, 4] {
                                part(ui, k);
                            }
                        });
                    });
                } else {
                    for k in 0..6 {
                        part(ui, k);
                    }
                }
                ui.add_space(S1);
            });
        // only what can be seen is named: a click by name lands on it
        self.places.extend(
            places
                .into_iter()
                .filter(|p| p.1.intersects(clip))
                .map(|(n, r)| (n, r.intersect(clip))),
        );
        if let Some(n) = pick {
            self.home.account.server = Some(n);
            self.home.account.loaded = false;
            self.home.account.reload();
        }
        if let Some(url) = open_url {
            crate::plat::open_url(&url);
            self.status = format!(
                "Opened {}'s sign-in page in your browser: add the passkey there, then come back.",
                sv.name
            );
        }
        if let Some(a) = ask {
            self.account_send(&ctx, &sv.name, a);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refusals_are_sentences_with_what_to_do() {
        assert!(worded("acme", 401, "{\"error\":\"sign in first\"}").contains("Sign in again."));
        let w = worded("acme", 400, "{\"error\":\"the password is too short\"}");
        assert_eq!(
            w,
            "acme refused it: the password is too short. Change it and try again."
        );
        assert!(worded("acme", 500, "").ends_with("ask its owner."));
    }
}
