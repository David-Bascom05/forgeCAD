//! Home in a page (research/hosted/HOME.md §3.1, §3.5): the page's script does what the desktop
//! does with its own sockets and files. It names the server it was told of (`?sync=`), fetches a
//! server folder's listing with the session cookie and hands it in, reads dropped and picked files'
//! bytes into the app's filesystem (under `/.import/`), and uploads an import's files to a server
//! in chunks, saying how far it got. What it hands in waits here for the next frame.
//! Natively nothing calls in: the desktop lists, reads and uploads itself.

use std::collections::HashMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

#[derive(Default)]
pub struct Web {
    /// The servers the page was told of: (name, http base, signed in).
    pub servers: Vec<(String, String, bool)>,
    /// Listings handed in: (server, folder) → the answer's JSON, or why not.
    pub listings: HashMap<(String, String), Result<String, String>>,
    /// Uploads' progress (row id → bytes done) and ends (row id → the row's state).
    pub progress: HashMap<u64, u64>,
    pub done: HashMap<u64, super::import::State>,
    /// Files dropped (paths in the app's filesystem) and where; files picked.
    pub dropped: Vec<(Vec<String>, f32, f32)>,
    pub picked: Vec<Vec<String>>,
    /// Files held over the page, at this point (None: none).
    pub hover: Option<(f32, f32)>,
    /// Upload rows cancelled: the page stops after the chunk it is sending.
    pub cancelled: Vec<u64>,
    /// API calls' answers the page fetched (`api.rs`): call id → (status, body); status 0: the
    /// server could not be reached.
    pub replies: HashMap<u64, super::api::Got>,
    /// The next API call's id.
    pub next_call: u64,
    /// What the page's address asked of Home (`?home=SECTION`, an invite's `#code=`), not yet
    /// taken.
    pub go: Option<String>,
    pub invite: Option<String>,
    /// How a passkey added in the page went: Ok(label) or why not.
    pub passkey: Option<Result<String, String>>,
}

pub static WEB: Mutex<Option<Web>> = Mutex::new(None);

/// Bumped when something is handed in: Documents looks again.
pub static NEWS: AtomicU64 = AtomicU64::new(0);

/// The page's state, to change.
pub fn with<R>(f: impl FnOnce(&mut Web) -> R) -> R {
    let mut g = WEB.lock().unwrap_or_else(|e| e.into_inner());
    f(g.get_or_insert_with(Web::default))
}

pub fn news() -> u64 {
    NEWS.load(Ordering::Relaxed)
}

pub fn told() {
    NEWS.fetch_add(1, Ordering::Relaxed);
}

#[cfg(target_arch = "wasm32")]
mod js {
    use wasm_bindgen::prelude::*;
    #[wasm_bindgen]
    extern "C" {
        /// The page's: fetch a server folder's listing (`GET /api/files?dir=`) and hand it in
        /// (`app_home_listing`).
        #[wasm_bindgen(js_namespace = window, js_name = forge_home_list)]
        pub fn list(server: &str, base: &str, dir: &str);
        /// The page's: upload an import's files to a server (its pre-check, chunks, the write),
        /// saying how far (`app_import_progress`) and how it ended (`app_import_done`). `json`:
        /// {id, server, base, dir, name, files: [{path, staged}]}.
        #[wasm_bindgen(js_namespace = window, js_name = forge_upload)]
        pub fn upload(json: &str);
        /// The page's: Import's picker; the files it reads come back by `app_home_import`.
        #[wasm_bindgen(js_namespace = window, js_name = forge_pick_import)]
        pub fn pick_import();
        /// The page's: one API call with the session cookie (`fetch(url, {method, body})`),
        /// answered by `app_api_reply(id, status, text)` (status 0: not reached).
        #[wasm_bindgen(js_namespace = window, js_name = forge_api)]
        pub fn api(id: f64, url: &str, method: &str, body: Option<String>);
        /// The page's: a passkey made on this device for the signed-in account (WebAuthn's
        /// create, then the server's register begin and finish), answered by
        /// `app_passkey_done(ok, text)`.
        #[wasm_bindgen(js_namespace = window, js_name = forge_passkey_add)]
        pub fn passkey_add(base: &str, label: &str);
        /// The page's: the time zone's short name at `ms` (since 1970), as the browser has it.
        #[wasm_bindgen(js_namespace = window, js_name = forge_zone)]
        pub fn zone(ms: f64) -> String;
    }
}

/// Asks the page for a server folder's listing.
pub fn ask_listing(server: &str, dir: &str) {
    let base = with(|w| w.servers.iter().find(|s| s.0 == server).map(|s| s.1.clone()));
    #[cfg(target_arch = "wasm32")]
    if let Some(b) = base {
        js::list(server, &b, dir);
    }
    #[cfg(not(target_arch = "wasm32"))]
    let _ = (base, dir);
}

/// Hands an upload to the page.
pub fn ask_upload(json: &str) {
    #[cfg(target_arch = "wasm32")]
    js::upload(json);
    #[cfg(not(target_arch = "wasm32"))]
    let _ = json;
}

/// Opens the page's picker for Import.
pub fn ask_pick() {
    #[cfg(target_arch = "wasm32")]
    js::pick_import();
}

/// One API call made by the page: its id, to wait on in `replies`.
pub fn ask_api(url: &str, method: &str, body: Option<&str>) -> u64 {
    let id = with(|w| {
        w.next_call += 1;
        w.next_call
    });
    #[cfg(target_arch = "wasm32")]
    js::api(id as f64, url, method, body.map(str::to_string));
    #[cfg(not(target_arch = "wasm32"))]
    let _ = (url, method, body);
    id
}

/// Asks the page to make a passkey on this device for the account signed in at `base`.
pub fn ask_passkey(base: &str, label: &str) {
    #[cfg(target_arch = "wasm32")]
    js::passkey_add(base, label);
    #[cfg(not(target_arch = "wasm32"))]
    let _ = (base, label);
}

/// The browser's short name of the time zone at `t` (seconds since 1970), if it has one.
pub fn zone_name(t: u64) -> Option<String> {
    #[cfg(target_arch = "wasm32")]
    {
        let z = js::zone(t as f64 * 1000.0);
        (!z.is_empty()).then_some(z)
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let _ = t;
        None
    }
}

/// A server's http base, as the page named it.
pub fn base_of(server: &str) -> Option<String> {
    with(|w| w.servers.iter().find(|s| s.0 == server).map(|s| s.1.clone()))
}
