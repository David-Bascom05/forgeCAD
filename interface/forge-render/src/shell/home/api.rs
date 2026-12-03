//! Home's requests to a server (research/hosted/HOME.md §4–§6), the same code on the desktop and
//! in a page. A request is a *flow*: it says which calls to make, is handed their answers, and
//! either asks for more or is done. On the desktop a thread runs the flow with the token kept in
//! remotes.toml; in a page each call is the page's `fetch` with the session cookie, and the flow
//! goes on when the answers are back (`app_api_reply`). Nothing here holds a password beyond the
//! one call that sends it.

use forge_agent::json::Json;

/// One call: a method, a path under the server, and a JSON body.
#[derive(Clone, Debug, PartialEq)]
pub struct Call {
    pub method: &'static str,
    pub path: String,
    pub body: Option<String>,
}

impl Call {
    pub fn get(path: impl Into<String>) -> Call {
        Call {
            method: "GET",
            path: path.into(),
            body: None,
        }
    }

    pub fn post(path: impl Into<String>, body: Json) -> Call {
        Call::with("POST", path, body)
    }

    pub fn put(path: impl Into<String>, body: Json) -> Call {
        Call::with("PUT", path, body)
    }

    fn with(method: &'static str, path: impl Into<String>, body: Json) -> Call {
        let mut s = String::new();
        body.write(&mut s);
        Call {
            method,
            path: path.into(),
            body: Some(s),
        }
    }
}

/// A call's answer: (status, body), or why the server could not be reached.
pub type Got = Result<(u16, String), String>;

/// What a flow does next.
pub enum Step<R> {
    Ask(Vec<Call>),
    Done(R),
}

/// A request: handed the last calls' answers (none at first), it asks again or is done.
pub type Flow<R> = Box<dyn FnMut(Vec<Got>) -> Step<R> + Send>;

/// Where the calls go.
#[derive(Clone, Debug, PartialEq)]
pub enum Target {
    /// A server this computer knows (remotes.toml's name; in a page, the server it was told of),
    /// signed in.
    Named(String),
    /// A server by its address, signed in as no one (an invite's link).
    Url(String),
}

impl Target {
    pub fn name(&self) -> String {
        match self {
            Target::Named(n) => n.clone(),
            Target::Url(u) => super::super::signin::remote_name(u),
        }
    }
}

/// A server's refusal in the app's words (§4: every refusal is worded by the app).
pub fn worded(server: &str, status: u16, body: &str) -> String {
    let why = Json::parse(body)
        .ok()
        .and_then(|j| j.get("error").and_then(Json::str).map(str::to_string))
        .unwrap_or_default();
    let why = why.trim_end_matches('.');
    match status {
        0 => format!("{server} could not be reached. Check that it is running and try again."),
        401 => format!("Your sign-in to {server} has ended or was revoked. Sign in again."),
        403 => format!(
            "{server} did not allow that{}. Ask an owner of {server} if you need it.",
            if why.is_empty() {
                String::new()
            } else {
                format!(": {}", lower_first(why))
            }
        ),
        404 => format!(
            "{server} has no such thing any more{}. Refresh to see what is there now.",
            if why.is_empty() {
                String::new()
            } else {
                format!(" ({})", lower_first(why))
            }
        ),
        _ if !why.is_empty() => format!(
            "{server} refused it: {}. Change it and try again.",
            lower_first(why)
        ),
        _ => format!("{server} answered {status}. Try again, and if it goes on, ask its owner."),
    }
}

/// A server's sentence inside the app's: its first letter lower-cased ("Only an owner …" →
/// "only an owner …"), unless it starts with a name or an acronym.
fn lower_first(s: &str) -> String {
    let mut c = s.chars();
    match (c.next(), c.next()) {
        (Some(a), Some(b)) if a.is_uppercase() && b.is_lowercase() => {
            a.to_lowercase().chain(std::iter::once(b)).chain(c).collect()
        }
        _ => s.to_string(),
    }
}

/// An answer's JSON, or the refusal in words.
pub fn json(server: &str, got: &Got) -> Result<Json, String> {
    match got {
        Err(e) => Err(format!(
            "{server} could not be reached ({e}). Check that it is running and try again."
        )),
        Ok((200, body)) => Json::parse(body).map_err(|_| {
            format!("{server}'s answer was not understood. It may be a different version: ask its owner.")
        }),
        Ok((status, body)) => Err(worded(server, *status, body)),
    }
}

/// The first answer's JSON (a flow of one call).
pub fn first(server: &str, got: &[Got]) -> Result<Json, String> {
    got.first().map_or_else(
        || Err(format!("{server} sent no answer. Try again.")),
        |g| json(server, g),
    )
}

pub fn text(j: &Json, k: &str) -> String {
    j.get(k).and_then(Json::str).unwrap_or("").to_string()
}

pub fn num(j: &Json, k: &str) -> u64 {
    j.get(k).and_then(Json::num).unwrap_or(0.0).max(0.0) as u64
}

pub fn list<'a>(j: &'a Json, k: &str) -> &'a [Json] {
    match j.get(k) {
        Some(Json::Arr(v)) => v,
        _ => &[],
    }
}

pub fn yes(j: &Json, k: &str) -> bool {
    matches!(j.get(k), Some(Json::Bool(true)))
}

/// A path's query value, escaped.
pub fn q(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.~/".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// A request under way.
pub struct Job<R> {
    #[cfg(not(target_arch = "wasm32"))]
    rx: std::sync::mpsc::Receiver<R>,
    #[cfg(target_arch = "wasm32")]
    run: Option<(Flow<R>, Vec<u64>, String)>,
    #[cfg(target_arch = "wasm32")]
    done: Option<R>,
    #[cfg(target_arch = "wasm32")]
    ctx: egui::Context,
}

/// The calls of a flow, made one after another on this thread (the desktop's driver, run off the
/// UI thread).
#[cfg(not(target_arch = "wasm32"))]
pub fn run<R>(target: &Target, mut flow: Flow<R>) -> R {
    crate::tls::install();
    let remote = match target {
        Target::Named(name) => forge_remote::user_remotes()
            .into_iter()
            .find(|r| r.name == *name)
            .map(|r| r.remote())
            .ok_or_else(|| {
                format!("{name} is not in this computer's servers any more. Sign in to it again.")
            }),
        Target::Url(u) => forge_remote::sync_url(u).map(|url| forge_remote::Remote {
            name: String::new(),
            url,
            token: String::new(),
            ca: None,
        }),
    };
    let mut got = vec![];
    loop {
        match flow(got) {
            Step::Done(r) => return r,
            Step::Ask(calls) => {
                got = calls
                    .iter()
                    .map(|c| match &remote {
                        Ok(r) => forge_remote::http_send(r, c.method, &c.path, c.body.as_deref()),
                        Err(e) => Err(e.clone()),
                    })
                    .collect();
            }
        }
    }
}

impl<R: Send + 'static> Job<R> {
    /// Starts `flow` against `target`; `ctx` is woken when it is done.
    pub fn start(ctx: &egui::Context, target: Target, flow: Flow<R>) -> Job<R> {
        #[cfg(not(target_arch = "wasm32"))]
        {
            let (tx, rx) = std::sync::mpsc::channel();
            let waker = ctx.clone();
            std::thread::Builder::new()
                .name("home-api".into())
                .spawn(move || {
                    let _ = tx.send(run(&target, flow));
                    waker.request_repaint();
                })
                .ok();
            Job { rx }
        }
        #[cfg(target_arch = "wasm32")]
        {
            let base = match &target {
                Target::Named(n) => super::web::base_of(n).unwrap_or_default(),
                Target::Url(u) => u.trim_end_matches('/').to_string(),
            };
            let mut j = Job {
                run: Some((flow, vec![], base)),
                done: None,
                ctx: ctx.clone(),
            };
            j.step(vec![]);
            j
        }
    }

    /// Its result, once (None while it runs).
    pub fn poll(&mut self) -> Option<R> {
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.rx.try_recv().ok()
        }
        #[cfg(target_arch = "wasm32")]
        {
            if let Some((_, ids, _)) = &self.run {
                let got: Option<Vec<Got>> = super::web::with(|w| {
                    if ids.iter().all(|i| w.replies.contains_key(i)) {
                        Some(ids.iter().filter_map(|i| w.replies.remove(i)).collect())
                    } else {
                        None
                    }
                });
                if let Some(g) = got {
                    self.step(g);
                }
            }
            self.done.take()
        }
    }

    #[cfg(target_arch = "wasm32")]
    fn step(&mut self, got: Vec<Got>) {
        let Some((mut flow, _, base)) = self.run.take() else {
            return;
        };
        match flow(got) {
            Step::Done(r) => {
                self.done = Some(r);
                self.ctx.request_repaint();
            }
            Step::Ask(calls) => {
                let ids = calls
                    .iter()
                    .map(|c| super::web::ask_api(&format!("{base}{}", c.path), c.method, c.body.as_deref()))
                    .collect();
                self.run = Some((flow, ids, base));
            }
        }
    }
}

/// A flow of the same calls each time, done with what `then` makes of their answers.
pub fn once<R: 'static>(calls: Vec<Call>, then: impl FnOnce(Vec<Got>) -> R + Send + 'static) -> Flow<R> {
    let mut calls = Some(calls);
    let mut then = Some(then);
    Box::new(move |got| match calls.take() {
        Some(c) => Step::Ask(c),
        None => Step::Done((then.take().expect("a flow is done once"))(got)),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refusals_are_sentences_with_what_to_do() {
        assert!(worded("acme", 401, "{\"error\":\"sign in first\"}").contains("Sign in again."));
        assert_eq!(
            worded(
                "acme",
                403,
                "{\"error\":\"Only an owner invites an owner or an admin.\"}"
            ),
            "acme did not allow that: only an owner invites an owner or an admin. Ask an owner of acme if you need it."
        );
        assert_eq!(
            worded("acme", 400, "{\"error\":\"the password is too short\"}"),
            "acme refused it: the password is too short. Change it and try again."
        );
        assert!(worded("acme", 500, "").ends_with("ask its owner."));
        assert_eq!(q("pump/a b&c"), "pump/a%20b%26c");
    }

    #[test]
    fn a_flow_asks_then_is_done() {
        let mut f = once(vec![Call::get("/api/info")], |g: Vec<Got>| g.len());
        assert!(matches!(f(vec![]), Step::Ask(c) if c[0].path == "/api/info"));
        assert!(matches!(f(vec![Ok((200, "{}".into()))]), Step::Done(1)));
    }
}
