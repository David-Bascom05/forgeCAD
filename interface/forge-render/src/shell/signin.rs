//! Sign in to a project's server, on the desktop (research/hosted/DESIGN.md §17.10, Q1): a
//! served project names its remote; the user signs in with their name and password (a session of
//! 12 hours) or pastes a device token an owner minted, and the app keeps the address and token in
//! the user's remotes.toml (never the project's). Asked for when a part can't open or sync for
//! want of a sign-in.

use super::Shell;
use super::theme;
use crate::shell::placed::Placed;
use egui::{Rect, vec2};

/// The form, as the user fills it.
#[derive(Clone, Debug, Default)]
pub struct SignInForm {
    /// The remote the project names, and the project's folder.
    pub remote: String,
    pub project: std::path::PathBuf,
    /// The part to open (or sync again) once signed in.
    pub retry: Option<String>,
    /// Why it was asked for (the refusal), said at the top.
    pub why: String,
    pub server: String,
    pub name: String,
    pub password: String,
    /// A device token instead of a password.
    pub use_token: bool,
    pub token: String,
    /// The server has its own CA, and its certificate file.
    pub own_ca: bool,
    pub ca: String,
    /// What went wrong last time.
    pub error: Option<String>,
    /// Asked of the server, the answer not yet come.
    pub busy: bool,
    /// The form was sent (the GUI takes it).
    pub submitted: bool,
}

impl SignInForm {
    /// The form for the project around `path` (a part's file), if it is served.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn for_part(path: &str, why: &str) -> Option<SignInForm> {
        let mut dir = std::path::Path::new(path).parent()?;
        loop {
            if let Some(remote) = forge_remote::project_remote(dir) {
                // the window says why in its own words: a sign-in that ended; none needed for
                // "no sign-in on this computer yet" (the window is that)
                let why = if why.contains("sign in:") {
                    "Your sign-in to this server has ended or was revoked: sign in again.".to_string()
                } else {
                    String::new()
                };
                return Some(SignInForm {
                    remote,
                    project: dir.to_path_buf(),
                    retry: Some(path.to_string()),
                    why,
                    ..Default::default()
                });
            }
            dir = dir.parent()?;
        }
    }

    /// Ready to send: what is missing, if anything.
    pub fn missing(&self) -> Option<&'static str> {
        if self.server.trim().is_empty() {
            Some("the server's address")
        } else if self.use_token && self.token.trim().is_empty() {
            Some("the device token")
        } else if !self.use_token && (self.name.trim().is_empty() || self.password.is_empty()) {
            Some("your name and password")
        } else {
            None
        }
    }
}

/// Signs in as the form says and keeps the result in the user's remotes.toml (off the UI
/// thread: it talks to the server).
#[cfg(not(target_arch = "wasm32"))]
pub fn run(f: &SignInForm) -> Result<(), String> {
    let url = forge_remote::sync_url(&f.server)?;
    let ca = (f.own_ca && !f.ca.trim().is_empty()).then(|| std::path::PathBuf::from(f.ca.trim()));
    if let Some(c) = &ca
        && !c.is_file()
    {
        return Err(format!("{}: no such file", c.display()));
    }
    crate::tls::install();
    let token = if f.use_token {
        f.token.trim().to_string()
    } else {
        forge_remote::sign_in(&url, ca.as_deref(), f.name.trim(), &f.password)?.0
    };
    // signed in from Home to a server not yet known: named by its host
    let name = if f.remote.is_empty() {
        remote_name(&url)
    } else {
        f.remote.clone()
    };
    forge_remote::remember(&name, &url, &token, ca.as_deref(), &f.project)
}

/// A new server's name in remotes.toml: its host, without the port ("forge.example.com").
pub fn remote_name(url: &str) -> String {
    let host = url
        .split("://")
        .nth(1)
        .unwrap_or(url)
        .split('/')
        .next()
        .unwrap_or("");
    let host = host.rsplit_once(':').map_or(host, |(h, p)| {
        if p.bytes().all(|b| b.is_ascii_digit()) {
            h
        } else {
            host
        }
    });
    host.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '.' {
                c
            } else {
                '-'
            }
        })
        .collect()
}

impl Shell {
    /// The Sign in window, when asked for.
    pub(super) fn signin_window(&mut self, ctx: &egui::Context) {
        let Some(f) = &self.signin else { return };
        let mut f = f.clone();
        let t = self.theme;
        let mut close = false;
        let placed_before = self.places.len();
        // from Home, with no project behind it: the server, not a project, is what's asked
        let from_home = f.retry.is_none();
        let title = if f.remote.is_empty() {
            "Sign in to a server".to_string()
        } else {
            format!("Sign in to {}", f.remote)
        };
        let (_, sizing) = egui::Window::new(title)
            .id(egui::Id::unique("signin"))
            .frame(super::fgasm::dialog_frame(&t))
            .collapsible(false)
            .resizable(false)
            .order(egui::Order::Foreground)
            .anchor(egui::Align2::CENTER_CENTER, vec2(0.0, -40.0))
            .auto_sized()
            .show_sizing(ctx, |ui| {
                ui.set_max_width(400.0);
                let intro = if from_home {
                    "Sign in with your account on a ForgeCAD server. The address and sign-in are kept on \
                     this computer only."
                        .to_string()
                } else {
                    format!(
                        "This project is served by {}. Sign in with your account on that server; \
                         the address and sign-in are kept on this computer only.",
                        f.remote
                    )
                };
                ui.label(egui::RichText::new(intro).font(theme::sans(13.0)));
                if !f.why.is_empty() {
                    ui.add_space(4.0);
                    ui.label(egui::RichText::new(&f.why).font(theme::small()).color(t.warn));
                }
                ui.add_space(8.0);
                let mut placed: Vec<(String, Rect)> = vec![];
                let mut field =
                    |ui: &mut egui::Ui, label: &str, name: &str, v: &mut String, hint: &str, secret: bool| {
                        ui.label(egui::RichText::new(label).font(theme::small()).color(t.ink2));
                        let r = ui.add(
                            egui::TextEdit::singleline(v)
                                .hint_text(hint)
                                .password(secret)
                                .desired_width(f32::INFINITY),
                        );
                        placed.push((format!("signin:{name}"), r.rect));
                    };
                field(ui, "Server", "server", &mut f.server, "forge.example.com", false);
                if f.use_token {
                    field(ui, "Device token", "token", &mut f.token, "fgd_…", true);
                } else {
                    field(ui, "Name", "name", &mut f.name, "", false);
                    field(ui, "Password", "password", &mut f.password, "", true);
                }
                let c = ui.checkbox(&mut f.use_token, "Use a device token an owner gave me");
                ui.add_space(4.0);
                let own = ui.checkbox(&mut f.own_ca, "My server has its own certificate authority");
                if f.own_ca {
                    field(
                        ui,
                        "CA certificate file",
                        "ca",
                        &mut f.ca,
                        "/path/to/ca.pem",
                        false,
                    );
                }
                self.places.extend(placed);
                self.places.push(("signin:use-token".into(), c.rect));
                self.places.push(("signin:own-ca".into(), own.rect));
                if let Some(e) = &f.error {
                    ui.add_space(4.0);
                    ui.label(
                        egui::RichText::new(super::collab::sentence(e))
                            .font(theme::small())
                            .color(t.error),
                    );
                }
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    let ok = super::materials::button_at(
                        ui,
                        &t,
                        Rect::from_min_size(ui.cursor().min, vec2(96.0, theme::CONTROL_H)),
                        if f.busy { "Signing in…" } else { "Sign in" },
                        true,
                        !f.busy && f.missing().is_none(),
                    );
                    self.places.push(("signin:ok".into(), ok.rect));
                    if ok.clicked() {
                        f.submitted = true;
                        f.busy = true;
                        f.error = None;
                    }
                    ui.add_space(8.0);
                    let b = ui.button("Cancel");
                    self.places.push(("signin:cancel".into(), b.rect));
                    close = b.clicked();
                });
            });
        if sizing {
            self.places.truncate(placed_before);
        }
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) && !f.busy {
            close = true;
        }
        self.signin = if close { None } else { Some(f) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_form_says_what_is_missing() {
        let mut f = SignInForm::default();
        assert_eq!(f.missing(), Some("the server's address"));
        f.server = "forge.example.com".into();
        assert_eq!(f.missing(), Some("your name and password"));
        f.name = "ana".into();
        f.password = "pw".into();
        assert_eq!(f.missing(), None);
        f.use_token = true;
        assert_eq!(f.missing(), Some("the device token"));
    }
}
