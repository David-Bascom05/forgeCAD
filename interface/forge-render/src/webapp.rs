//! The browser's app: the desktop's `Gui` (every tool, the sketcher, Measure, the issues,
//! assemblies, sheet metal, drawings, versions) on a canvas, the page's input fed to egui as
//! `webinput` translates it. Files live in the page's filesystem (`forge_dirs::fs`): the page
//! fills it from where the project is kept and is told of every change to keep it there
//! (web/storage.js). The kernel runs here, bit for bit as natively.
//!
//! The page's side (web/app.js) gives `window.forge_fs_changed(path, bytes | null)`,
//! `window.forge_pick()` (File > Open) and `window.forge_save_as(name)` (File > Save As, which
//! answers with `app_open`), and calls the exports below.

use crate::gui::Gui;
use crate::render::open_device;
use crate::shell::Action;
use crate::viewer::{now_ms, say};
use crate::webinput::Input;
use forge_agent::json::Json;
use js_sys::Uint8Array;
use std::cell::RefCell;
use std::sync::Arc;
use wasm_bindgen::prelude::*;
use winit::application::ApplicationHandler;
use winit::event::{ElementState, WindowEvent};
use winit::event_loop::{ActiveEventLoop, EventLoop, EventLoopProxy};
use winit::keyboard::PhysicalKey;
use winit::platform::web::{EventLoopExtWebSys, WindowAttributesExtWebSys};
use winit::window::{Window, WindowId};

#[wasm_bindgen]
extern "C" {
    /// The page's: a file of the project written (its bytes) or removed (null), to keep.
    #[wasm_bindgen(js_namespace = window, js_name = forge_fs_changed)]
    fn page_changed(path: &str, bytes: Option<Uint8Array>);
    #[wasm_bindgen(js_namespace = window, js_name = forge_study_write)]
    fn page_study_write(path: &str, bytes: Uint8Array, ticket: u32);
    /// The page's: File > Open (the project's files, or one from the computer).
    #[wasm_bindgen(js_namespace = window, js_name = forge_pick)]
    fn page_pick();
    /// The page's: File > Import…, a file from the computer picked (its bytes to `app_import`).
    #[wasm_bindgen(js_namespace = window, js_name = forge_import)]
    fn page_import();
    /// The page's: a file handed to the person as a download (a photo, a recording).
    #[wasm_bindgen(js_namespace = window, js_name = forge_download)]
    fn page_download(name: &str, bytes: Uint8Array);
    /// The page's: a PDF printed by the browser (a hidden frame's print dialog).
    #[wasm_bindgen(js_namespace = window, js_name = forge_print)]
    fn page_print(name: &str, bytes: Uint8Array);
    /// The page's: File > Save As, a name asked for.
    #[wasm_bindgen(js_namespace = window, js_name = forge_save_as)]
    fn page_save_as(name: &str);
    #[wasm_bindgen(js_namespace=window,js_name=forge_pick_datasheet)]
    fn pick_datasheet(path: &str, id: &str);
    /// The page's: save files the app exports (NC programs): its save picker, else a download;
    /// several in one zip. `json`: {name, files: [{path, text}]}.
    #[wasm_bindgen(js_namespace = window, js_name = forge_export)]
    fn page_export(json: &str);
    #[wasm_bindgen(js_namespace = performance, js_name = now)]
    fn perf_now() -> f64;
    #[wasm_bindgen(js_namespace = Date, js_name = now)]
    fn date_now() -> f64;
    #[wasm_bindgen(js_namespace = console, js_name = error)]
    fn console_error(s: &str);
}

/// What the page asked of the app between frames.
enum Ask {
    /// What the page did with an export (`window.forge_export`): its words for the status.
    Exported(String),
    Open(String),
    SaveAs(String),
    Pdf(String, String, Vec<u8>),
    Save,
    /// Files arrived behind the first frame: the open part built again (what it read may be new).
    Rebuild,
    CheckFiles,
    Apply(forge_lang::error::Op),
    /// The next frame's pixels, for the page (`app_pixels`).
    Pixels(js_sys::Function),
    MeshSignature(js_sys::Function),
    /// An environment by name (`?env=`), entered once the document has built.
    Env(String),
    /// The Bend Simulation at a step and an instant in it.
    BendAt(u32, f64),
    /// A file the app wrote that the page's storage refused or lost: (project path, why).
    StoreFailed(String, String),
    StudyStored(u32, Option<String>),
    /// The page's word for the status line (a link's file it would not open, say).
    Say(String),
    /// A link's file waits for the project's files (`?open=`): said, the empty view spinning.
    Waiting(String),
    /// The project is in: the link's file opened (project path, as the link named it, `?env=`),
    /// unless the person opened or made something meanwhile, which is kept and the link said not
    /// opened.
    OpenLinked(String, String, Option<String>),
    /// Words for the toolpath simulation (`app_camsim`).
    CamSim(String),
    /// A click on what the shell noted by this name (`app_click`): the tests' hand. The button
    /// (0 primary, 1 secondary) and whether a double click.
    Click(String, u8, bool),
    /// Text typed into what has the focus, then Enter if asked (`app_type`).
    Type(String, bool),
    /// A Manufacture workspace command, as words (`app_cam`).
    Cam(String),
    /// A Machine Builder command (`Gui::machine_command`).
    Machine(String),
    /// `Gui::capture_command`'s words: a photo or a recording, as Capture's settings say.
    Capture(String),
    /// A picture pasted or dropped on the page, for the agent (`app_agent_picture`).
    AgentPicture(Vec<u8>),
    Studio(String),
    /// A file picked for File > Import (its name and bytes): the Import dialog.
    Import(String, Vec<u8>),
    /// The Import dialog's job held from starting (tests, screenshots), or let go.
    ImportHold(bool),
}

thread_local! {
    static INBOX: RefCell<Vec<Ask>> = const { RefCell::new(Vec::new()) };
    static FILE_CHECK_QUEUED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static WAKE: RefCell<Option<EventLoopProxy<Msg>>> = const { RefCell::new(None) };
    /// The app's state as the page reads it (`app_state`), made after each frame.
    static STATE: RefCell<String> = RefCell::new("{\"ready\":false}".into());
    /// Frames drawn.
    static FRAMES: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
    /// When the app's first frame was drawn (`performance.now()`, ms from the page's start).
    static FIRST_FRAME: std::cell::Cell<f64> = const { std::cell::Cell::new(0.0) };
    /// The page's own changes are not echoed back to it.
    static LOADING: RefCell<bool> = const { RefCell::new(false) };
    /// The UI audit's (web/tests/ui_audit.cjs) extra state: off but when it asks.
    static AUDIT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// The UI audit's state in `app_state` from now on (`audit`: the ribbon's tools, the shell's
/// placed names, egui's visible layers), or not.
#[wasm_bindgen]
pub fn app_audit(on: bool) {
    AUDIT.with(|a| a.set(on));
}

/// What the UI audit reads of a frame: what there is to click and what is open.
fn audit_json(g: &Gui) -> Json {
    let rect = |r: egui::Rect| {
        Json::Arr(vec![
            num(r.left() as f64),
            num(r.top() as f64),
            num(r.width() as f64),
            num(r.height() as f64),
        ])
    };
    let tools = g
        .shell
        .ribbon_live()
        .into_iter()
        .map(|(gr, name, live)| Json::Arr(vec![gr.into(), name.into(), live.into()]))
        .collect();
    let places = g
        .shell
        .places
        .iter()
        .map(|(k, r)| Json::Arr(vec![k.clone().into(), rect(*r)]))
        .collect();
    let layers = g.ctx.memory(|m| {
        m.areas()
            .visible_layer_ids()
            .into_iter()
            .filter_map(|l| {
                m.area_rect(l.id).map(|r| {
                    Json::Arr(vec![
                        format!("{:?}", l.order).into(),
                        format!("{:x}", l.id.value()).into(),
                        rect(r),
                    ])
                })
            })
            .collect()
    });
    let focus = g.ctx.memory(|m| m.focused()).is_some();
    Json::obj(vec![
        ("tools", Json::Arr(tools)),
        ("places", Json::Arr(places)),
        ("layers", Json::Arr(layers)),
        ("focus", focus.into()),
    ])
}

fn wake() {
    let here = WAKE.with(|w| {
        w.borrow().as_ref().map(|p| {
            let _ = p.send_event(Msg::Wake);
        })
    });
    // a worker's thread (the threaded build): the page is told through the worker's messages
    #[cfg(target_feature = "atomics")]
    if here.is_none() && !on_page() {
        wake_page();
    }
    #[cfg(not(target_feature = "atomics"))]
    let _ = here;
}

#[cfg(target_feature = "atomics")]
#[wasm_bindgen]
extern "C" {
    /// The worker's (web/worker.js): a message to the page, which wakes the app.
    #[wasm_bindgen(js_namespace = globalThis, js_name = forge_wake_page)]
    fn wake_page();
}

/// The threads the page's machine has (`navigator.hardwareConcurrency`, in a worker too), at
/// most 8, as natively.
#[cfg(target_feature = "atomics")]
fn hardware_threads() -> usize {
    let n = js_sys::Reflect::get(&js_sys::global(), &"navigator".into())
        .and_then(|nav| js_sys::Reflect::get(&nav, &"hardwareConcurrency".into()))
        .ok()
        .and_then(|v| v.as_f64())
        .unwrap_or(1.0);
    (n as usize).clamp(1, 8)
}

/// The page's: a worker said its thread has news (the threaded build).
#[wasm_bindgen]
pub fn app_wake() {
    wake();
}

enum Msg {
    Ready(Box<Host>),
    Wake,
}

/// The canvas, its surface and the app on it. Offscreen (`?offscreen=WxH`: where a WebGPU canvas
/// can't show, a headless browser's software adapter) there is no surface: frames are drawn to a
/// texture, and the canvas only takes the input.
struct Host {
    /// Kept for the page's life: the browser ends a dropped instance's callbacks (a buffer's
    /// mapping among them).
    _instance: wgpu::Instance,
    window: Arc<Window>,
    surface: Option<wgpu::Surface<'static>>,
    config: wgpu::SurfaceConfiguration,
    /// Offscreen, what the frames are drawn to.
    target: Option<wgpu::Texture>,
    gui: Gui,
    input: Input,
    /// A test's click off the view (`app_click`): the view's pick it asks is dropped after
    /// the frame (nothing of the view was clicked; the offscreen adapter's pick may not finish).
    unpick: bool,
    /// Frames submitted whose GPU work isn't done yet. At most `IN_FLIGHT` are: a frame asked for
    /// past that waits for one to finish (`draw`), as the desktop's presenter waits for its last
    /// present. Unpaced, a slow adapter fell ever further behind: after a second's orbit the
    /// screen showed what the mouse did 13 s before (27 s on a large assembly).
    in_flight: std::sync::Arc<Pace>,
    /// When the last frame was submitted (`now_ms`): past a second, a frame is drawn whatever is
    /// out (a done callback that never came must not stop the page drawing).
    submitted: f64,
    frames: u64,
    /// A frame the app asked for later (a tooltip's delay), as `now_ms`.
    next: Option<f64>,
}

struct App {
    proxy: EventLoopProxy<Msg>,
    host: Option<Box<Host>>,
    started: bool,
    first: Option<String>,
    offscreen: Option<(u32, u32)>,
}

async fn open_host(
    window: Arc<Window>,
    first: Option<String>,
    offscreen: Option<(u32, u32)>,
) -> Result<Host, String> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
        backends: wgpu::Backends::BROWSER_WEBGPU,
        ..wgpu::InstanceDescriptor::new_without_display_handle()
    });
    let surface = match offscreen {
        Some(_) => None,
        None => Some(
            instance
                .create_surface(window.clone())
                .map_err(|e| e.to_string())?,
        ),
    };
    let (device, queue, adapter) = open_device(&instance, surface.as_ref()).await?;
    let info = adapter.get_info();
    say(&format!(
        "forge-app: {} {:?} {}",
        info.name, info.device_type, info.backend
    ));
    // the canvas's pixels: its CSS size times the device's pixel ratio (winit's first size can
    // come before the page's layout)
    let size = backing_size(&window).unwrap_or_else(|| window.inner_size());
    let (config, target) = match (&surface, offscreen) {
        (Some(surface), _) => {
            let mut config = surface
                .get_default_config(&adapter, size.width.max(320), size.height.max(240))
                .ok_or("no surface format")?;
            // the chrome blends in sRGB, as on the desktop
            config.format = config.format.remove_srgb_suffix();
            set_backing(&window, (config.width, config.height));
            surface.configure(&device, &config);
            (config, None)
        }
        (None, size) => {
            // WxH in CSS pixels, drawn at the device's pixel ratio as a canvas would be
            let scale = window.scale_factor();
            let (width, height) = size.map_or((1280, 800), |(w, h)| {
                (
                    (w as f64 * scale).round() as u32,
                    (h as f64 * scale).round() as u32,
                )
            });
            let config = wgpu::SurfaceConfiguration {
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
                format: wgpu::TextureFormat::Rgba8Unorm,
                width,
                height,
                present_mode: wgpu::PresentMode::Fifo,
                desired_maximum_frame_latency: 2,
                alpha_mode: wgpu::CompositeAlphaMode::Auto,
                color_space: wgpu::SurfaceColorSpace::Auto,
                view_formats: vec![],
            };
            let target = offscreen_texture(&device, &config);
            (config, Some(target))
        }
    };
    device.set_device_lost_callback(|why, msg| {
        say(&format!("forge-app: the GPU device was lost ({why:?}): {msg}"))
    });
    let scale = window.scale_factor() as f32;
    let mut gui = Gui::new(device, queue, info, config.format, Arc::new(wake), scale);
    gui.load_settings();
    if let Some(f) = first {
        gui.open(&f);
    }
    Ok(Host {
        _instance: instance,
        window,
        surface,
        config,
        target,
        gui,
        input: Input::default(),
        unpick: false,
        in_flight: Default::default(),
        submitted: 0.0,
        frames: 0,
        next: None,
    })
}

fn offscreen_texture(device: &wgpu::Device, c: &wgpu::SurfaceConfiguration) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some("offscreen window"),
        size: wgpu::Extent3d {
            width: c.width,
            height: c.height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: c.format,
        usage: c.usage,
        view_formats: &[],
    })
}

/// The canvas's size in device pixels: its CSS size times the pixel ratio.
fn backing_size(window: &Window) -> Option<winit::dpi::PhysicalSize<u32>> {
    use winit::platform::web::WindowExtWebSys;
    let c = window.canvas()?;
    let dpr = web_sys::window()?.device_pixel_ratio();
    let (w, h) = (c.client_width() as f64 * dpr, c.client_height() as f64 * dpr);
    (w >= 1.0 && h >= 1.0).then(|| winit::dpi::PhysicalSize::new(w.round() as u32, h.round() as u32))
}

/// The canvas's own pixel count (its `width` and `height`): what a WebGPU canvas draws at. winit
/// follows the canvas's size but leaves these as they are.
fn set_backing(window: &Window, (w, h): (u32, u32)) {
    use winit::platform::web::WindowExtWebSys;
    if let Some(c) = window.canvas() {
        if c.width() != w {
            c.set_width(w);
        }
        if c.height() != h {
            c.set_height(h);
        }
    }
}

impl Host {
    /// The canvas's pixels and the surface to `size` (device pixels; none: measured now).
    /// The canvas as drawn: the pixel ratio, its CSS size, its own pixels, what the frames are
    /// drawn at.
    fn canvas_json(&self) -> Json {
        use winit::platform::web::WindowExtWebSys;
        let pair = |a: f64, b: f64| Json::Arr(vec![num(a), num(b)]);
        let dpr = web_sys::window().map_or(1.0, |w| w.device_pixel_ratio());
        let (css, own) = self.window.canvas().map_or((Json::Null, Json::Null), |c| {
            (
                pair(c.client_width() as f64, c.client_height() as f64),
                pair(c.width() as f64, c.height() as f64),
            )
        });
        Json::obj(vec![
            ("dpr", num(dpr)),
            ("css", css),
            ("backing", own),
            ("drawn", pair(self.config.width as f64, self.config.height as f64)),
            ("offscreen", self.surface.is_none().into()),
        ])
    }

    fn fit(&mut self, size: Option<(u32, u32)>) {
        if let Some(surface) = &self.surface {
            let s = size.or_else(|| backing_size(&self.window).map(|s| (s.width, s.height)));
            if let Some((w, h)) = s.filter(|s| s.0 > 0 && s.1 > 0) {
                self.config.width = w;
                self.config.height = h;
                set_backing(&self.window, (w, h));
                surface.configure(&self.gui.device(), &self.config);
            }
        }
        self.window.request_redraw();
    }

    fn draw(&mut self) {
        use std::sync::atomic::Ordering::Relaxed;
        use wgpu::CurrentSurfaceTexture as T;
        // paced: drawn again once a frame's GPU work is done (its callback wakes the loop and asks
        // for the frame); input meanwhile waits in `input`, taken by the frame that's drawn
        let since = now_ms() - self.submitted;
        if self.in_flight.out.load(Relaxed) >= IN_FLIGHT && since < 1000.0 {
            // a done callback wakes the loop for it; past the second the frame is drawn whatever
            // is out, so a wake is set for then too: a callback that comes late or never must
            // not leave input waiting with nothing to draw it (a lost click in the threaded build)
            if !self.in_flight.skipped.swap(true, Relaxed) {
                later(1000.0 - since + 1.0);
            }
            return;
        }
        // the canvas's pixels checked each frame: not every change of the pixel ratio comes as an
        // event (a page zoomed, a window dragged to another monitor)
        if self.surface.is_some()
            && let Some(s) = backing_size(&self.window)
            && (s.width, s.height) != (self.config.width, self.config.height)
        {
            self.fit(Some((s.width, s.height)));
        }
        let ppp = self.window.scale_factor() as f32;
        let size = (self.config.width, self.config.height);
        let out = match (&self.surface, &self.target) {
            (Some(surface), _) => {
                let frame = match surface.get_current_texture() {
                    T::Success(f) | T::Suboptimal(f) => f,
                    T::Outdated | T::Lost => {
                        surface.configure(&self.gui.device(), &self.config);
                        self.window.request_redraw();
                        return;
                    }
                    _ => return,
                };
                let view = frame.texture.create_view(&Default::default());
                let raw = self.input.raw(size, ppp, now_ms() / 1000.0);
                let out = self.gui.frame(raw, &view, size);
                self.window.pre_present_notify();
                self.gui.queue().present(frame);
                out
            }
            (None, Some(t)) => {
                let view = t.create_view(&Default::default());
                let raw = self.input.raw(size, ppp, now_ms() / 1000.0);
                self.gui.frame(raw, &view, size)
            }
            (None, None) => return,
        };
        if std::mem::take(&mut self.unpick)
            && let Some(v) = &mut self.gui.view
        {
            v.nav.take_pick();
        }
        // input held back for its own frame (a click apart from typing): drawn next
        if self.input.waiting() {
            self.window.request_redraw();
        }
        self.in_flight.out.fetch_add(1, Relaxed);
        self.submitted = now_ms();
        let pace = self.in_flight.clone();
        self.gui.queue().on_submitted_work_done(move || {
            pace.out.fetch_sub(1, Relaxed);
            // a frame was asked for while this one was out: drawn now
            if pace.skipped.swap(false, Relaxed) {
                wake();
            }
        });
        self.frames += 1;
        FRAMES.with(|f| f.set(self.frames));
        if self.frames == 1 {
            FIRST_FRAME.with(|f| f.set(perf_now()));
        }
        if self.frames == 2 {
            say("forge-app: drawn in the canvas");
        }

        self.cursor(out.platform.cursor_icon);
        for c in &out.platform.commands {
            if let egui::OutputCommand::CopyText(t) = c
                && let Some(w) = web_sys::window()
            {
                // the browser may refuse (no permission, the page not focused): said, not a
                // rejected promise no one awaited (a page error, and nothing told)
                let written = w.navigator().clipboard().write_text(t);
                wasm_bindgen_futures::spawn_local(async move {
                    if wasm_bindgen_futures::JsFuture::from(written).await.is_err() {
                        ask(Ask::Say("Couldn't copy: the browser didn't allow it.".into()));
                    }
                });
            }
        }
        self.next = None;
        self.input.settling = out.again_in.is_some_and(|d| d.is_zero());
        match out.again_in {
            Some(d) if d.is_zero() => self.window.request_redraw(),
            Some(d) => {
                let at = now_ms() + d.as_secs_f64() * 1e3;
                self.next = Some(at);
                later(d.as_secs_f64() * 1e3);
            }
            None => {}
        }
        for a in out.host {
            match a {
                Action::Open | Action::Sheet(crate::shell::sheet::SheetCmd::NewPart) => page_pick(),
                Action::Import => page_import(),
                Action::AttachDatasheet => {
                    if let Some((p, id)) = self
                        .gui
                        .shell
                        .electronics
                        .as_ref()
                        .and_then(|e| e.attachment_target())
                    {
                        pick_datasheet(&p, &id);
                    }
                }
                Action::SaveAs => page_save_as(&self.gui.shell.name),
                // File > Export STL / 3MF / OBJ: built here and handed to the browser's downloads
                // (it did nothing: the desktop's file dialog has no page counterpart)
                // a board's fabrication package or a schematic's PDF, to the browser's downloads
                Action::Eda(c) => {
                    self.gui.shell.status = match self.gui.eda_export(c) {
                        Ok((name, bytes, said)) => {
                            page_download(&name, Uint8Array::from(&bytes[..]));
                            format!("Downloaded {name}: {said}")
                        }
                        Err(e) => format!("Not exported: {e}"),
                    };
                }
                Action::ExportMesh(f) => {
                    let Some(s) = &self.gui.fg else { continue };
                    let name = format!("{}.{}", self.gui.shell.name.trim_end_matches(".fg"), f.ext());
                    let said = match crate::fg::mesh_file(&s.src, s.path.as_deref(), &name, f) {
                        Ok((bytes, said)) => {
                            page_download(&name, Uint8Array::from(&bytes[..]));
                            said.replacen("Exported", "Downloaded", 1)
                        }
                        // refused (a failed build, an invalid solid): nothing downloaded, the
                        // Issues window up on why
                        Err(e) => format!("Not exported: {e}"),
                    };
                    self.gui.export_said(said);
                }
                _ => {}
            }
        }
        // a file made to keep: the browser's download
        if let Some(o) = self.gui.shell.offer.take() {
            if o.print {
                page_print(&o.name, Uint8Array::from(&o.bytes[..]));
                self.gui.shell.status = format!("{}: the browser's print dialog", o.name);
            } else {
                page_download(&o.name, Uint8Array::from(&o.bytes[..]));
                self.gui.shell.status = format!("Downloaded {}", o.name);
            }
        }
        if let Some(w) = &mut self.gui.shell.cam
            && let Some(x) = w.export.take()
        {
            // what was done is said when the page has done it (`app_exported`): the picker's
            // save, a download, a cancel; until then the click's "choose where…" stands
            page_export(&crate::shell::cam::nc::page_json(&x));
        }
        STATE.with(|s| *s.borrow_mut() = state_json(&self.gui, self.canvas_json()));
    }

    fn cursor(&self, c: egui::CursorIcon) {
        use winit::window::CursorIcon as W;
        if c == egui::CursorIcon::None {
            self.window.set_cursor_visible(false);
            return;
        }
        self.window.set_cursor_visible(true);
        self.window.set_cursor(match c {
            egui::CursorIcon::PointingHand => W::Pointer,
            egui::CursorIcon::Grab => W::Grab,
            egui::CursorIcon::Grabbing => W::Grabbing,
            egui::CursorIcon::Text => W::Text,
            egui::CursorIcon::Crosshair => W::Crosshair,
            egui::CursorIcon::Move | egui::CursorIcon::AllScroll => W::Move,
            egui::CursorIcon::ResizeHorizontal | egui::CursorIcon::ResizeColumn => W::EwResize,
            egui::CursorIcon::ResizeVertical | egui::CursorIcon::ResizeRow => W::NsResize,
            egui::CursorIcon::NotAllowed => W::NotAllowed,
            egui::CursorIcon::Wait | egui::CursorIcon::Progress => W::Wait,
            _ => W::Default,
        });
    }

    fn take_inbox(&mut self) {
        pass_on();
        for a in INBOX.with(|b| std::mem::take(&mut *b.borrow_mut())) {
            match a {
                Ask::Open(p) => self.gui.open(&p),
                // a page's part files go to its project's folder, where it keeps its files
                Ask::Import(name, bytes) => {
                    self.gui
                        .import_bytes(&name, bytes, crate::agent::bridge::MOUNT.into(), true)
                }
                Ask::ImportHold(on) => {
                    if let Some(d) = &mut self.gui.shell.import {
                        d.hold = on;
                    }
                }
                Ask::Waiting(f) => {
                    self.gui.shell.status = crate::shell::empty::waiting_words(&f);
                    self.gui.shell.waiting = Some(f);
                }
                Ask::OpenLinked(p, shown, env) => {
                    self.gui.shell.waiting = None;
                    if self.gui.shell.name.is_empty() {
                        self.gui.open(&p);
                        if env.is_some() {
                            self.gui.env_asked = env;
                        }
                    } else {
                        self.gui.shell.status =
                            format!("{shown} not opened: you opened {}", self.gui.shell.name);
                    }
                }
                Ask::SaveAs(p) => self.gui.save_as(&p),
                Ask::Pdf(p, id, data) => {
                    if let Err(e) = self.gui.attach_pdf(&p, &id, &data) {
                        self.gui.shell.status = e;
                    }
                }
                Ask::Save => self.gui.fg_save(),
                Ask::Env(e) => self.gui.env_asked = Some(e),
                Ask::BendAt(k, t) => {
                    if let Some(b) = &mut self.gui.shell.sheet.bend_sim {
                        b.step = (k as usize).min(b.steps().saturating_sub(1));
                        b.t = t.clamp(0.0, 1.0);
                        b.playing = false;
                    }
                }
                Ask::Machine(c) => {
                    let _ = self.gui.machine_command(&c);
                }
                Ask::Capture(c) => {
                    if let Err(e) = self.gui.capture_command(&c) {
                        self.gui.shell.status = e;
                    }
                }
                Ask::Studio(c) => {
                    if let Some(l) = self.gui.studio_live() {
                        l.target = if c == "stop" { l.traced() } else { 1024 };
                    }
                }
                Ask::Rebuild => self.gui.rebuild_open(),
                Ask::CheckFiles => {
                    FILE_CHECK_QUEUED.with(|queued| queued.set(false));
                    self.gui.check_files();
                }
                Ask::Apply(op) => {
                    if let Err(e) = self.gui.fg_apply(op) {
                        self.gui.shell.status = e;
                    }
                }
                Ask::Pixels(f) => self.pixels(f),
                Ask::MeshSignature(f) => {
                    let value = self.gui.fea_mesh_signature().map_or(JsValue::NULL, JsValue::from);
                    let _ = f.call1(&JsValue::NULL, &value);
                }
                Ask::StoreFailed(path, why) => self.gui.store_failed(&path, &why),
                Ask::StudyStored(ticket, why) => self.gui.store_study_result(ticket, why.as_deref()),
                Ask::Say(text) => self.gui.shell.status = text,
                Ask::AgentPicture(bytes) => {
                    if !self.gui.agent_picture(bytes)
                        && self.gui.shell.agent.tab != crate::shell::agent::SideTab::Agent
                    {
                        self.gui.shell.status =
                            "A picture goes to the agent: open the Agent tab, then paste it".into();
                    }
                }
                Ask::Exported(text) => {
                    if let Some(w) = &mut self.gui.shell.cam {
                        if !text.contains("cancelled") {
                            w.exported += 1;
                        }
                        w.said = Some(text);
                    }
                }
                Ask::CamSim(c) => {
                    if let Err(e) = self.gui.camsim_command(&c) {
                        self.gui.shell.status = e;
                    }
                }
                Ask::Click(name, button, double) => match self.gui.shell.place(&name) {
                    Some(r) => {
                        let at = r.center();
                        let b = if button == 1 {
                            egui::PointerButton::Secondary
                        } else {
                            egui::PointerButton::Primary
                        };
                        let ev = &mut self.input.events;
                        // no hover move first: a press carries its place, and a hover over the
                        // view starts a pick the offscreen software adapter may never finish
                        for _ in 0..if double { 2 } else { 1 } {
                            for pressed in [true, false] {
                                ev.push(egui::Event::PointerButton {
                                    pos: at,
                                    button: b,
                                    pressed,
                                    modifiers: egui::Modifiers::NONE,
                                });
                            }
                        }
                        ev.push(egui::Event::PointerGone);
                        self.unpick = !self.gui.shell.view_rect.contains(at);
                    }
                    None => console_error(&format!("app_click: nothing noted as `{name}`")),
                },
                Ask::Cam(words) => {
                    if let Err(e) = cam_words(&mut self.gui, &words) {
                        console_error(&format!("app_cam: {e}"));
                    }
                }
                Ask::Type(text, enter) => {
                    self.input.events.push(egui::Event::Text(text));
                    if enter {
                        for pressed in [true, false] {
                            self.input.events.push(egui::Event::Key {
                                key: egui::Key::Enter,
                                physical_key: None,
                                pressed,
                                repeat: false,
                                modifiers: egui::Modifiers::NONE,
                            });
                        }
                    }
                }
            }
        }
    }
}

impl Host {
    /// A frame drawn to a texture and read back, handed to `f` as `{width, height, rgba}`: what
    /// the canvas shows, for where a WebGPU canvas can't be captured (a headless browser).
    fn pixels(&mut self, f: js_sys::Function) {
        let (width, height) = (self.config.width, self.config.height);
        let device = self.gui.device();
        let format = self.config.format;
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("pixels"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
        let view = texture.create_view(&Default::default());
        let ppp = self.window.scale_factor() as f32;
        let raw = self.input.raw((width, height), ppp, now_ms() / 1000.0);
        let _ = self.gui.frame(raw, &view, (width, height));
        let row = (width * 4).div_ceil(256) * 256;
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("read back"),
            size: (row * height) as u64,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut enc = device.create_command_encoder(&Default::default());
        enc.copy_texture_to_buffer(
            texture.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(row),
                    rows_per_image: Some(height),
                },
            },
            wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        );
        self.gui.queue().submit([enc.finish()]);
        let failed = scope.pop();
        wasm_bindgen_futures::spawn_local(async move {
            if let Some(e) = failed.await {
                say(&format!("forge-app: the frame's read back: {e}"));
            }
        });
        let bgra = matches!(
            format,
            wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Bgra8UnormSrgb
        );
        // the texture and the buffer kept till the copy is read (a dropped one is destroyed)
        wasm_bindgen_futures::spawn_local(async move {
            let _texture = texture;
            let mut go = None;
            let promise = js_sys::Promise::new(&mut |resolve, _| go = Some(resolve));
            let resolve = go.expect("a promise runs this at once");
            buffer.slice(..).map_async(wgpu::MapMode::Read, move |r| {
                let _ = resolve.call1(&JsValue::NULL, &JsValue::from_bool(r.is_ok()));
            });
            let mapped = wasm_bindgen_futures::JsFuture::from(promise).await;
            let data = match (mapped, buffer.slice(..).get_mapped_range()) {
                (Ok(ok), Ok(data)) if ok.as_bool() == Some(true) => data,
                _ => {
                    say("forge-app: the frame's pixels didn't map");
                    let _ = f.call1(&JsValue::NULL, &JsValue::NULL);
                    return;
                }
            };
            let mut rgba = Vec::with_capacity((width * height * 4) as usize);
            for y in 0..height as usize {
                let at = y * row as usize;
                rgba.extend_from_slice(&data[at..at + width as usize * 4]);
            }
            for p in rgba.as_chunks_mut::<4>().0 {
                if bgra {
                    p.swap(0, 2);
                }
                p[3] = 255;
            }
            let o = js_sys::Object::new();
            let _ = js_sys::Reflect::set(&o, &"width".into(), &width.into());
            let _ = js_sys::Reflect::set(&o, &"height".into(), &height.into());
            let _ = js_sys::Reflect::set(&o, &"rgba".into(), &Uint8Array::from(&rgba[..]));
            let _ = f.call1(&JsValue::NULL, &o);
        });
        self.window.request_redraw();
    }
}

/// A frame `ms` from now (the app asked for one later).
fn later(ms: f64) {
    let Some(w) = web_sys::window() else { return };
    let f = Closure::once_into_js(wake);
    let _ = w.set_timeout_with_callback_and_timeout_and_arguments_0(f.unchecked_ref(), ms.ceil() as i32);
}

impl ApplicationHandler<Msg> for App {
    fn resumed(&mut self, on_loop: &ActiveEventLoop) {
        if std::mem::replace(&mut self.started, true) {
            return;
        }
        let attrs = Window::default_attributes()
            .with_title("ForgeCAD")
            .with_append(true);
        let window = Arc::new(on_loop.create_window(attrs).expect("a canvas"));
        let proxy = self.proxy.clone();
        let (first, offscreen) = (self.first.take(), self.offscreen);
        wasm_bindgen_futures::spawn_local(async move {
            match open_host(window, first, offscreen).await {
                Ok(h) => {
                    let _ = proxy.send_event(Msg::Ready(Box::new(h)));
                }
                Err(e) => say(&format!("forge-app: {e}")),
            }
        });
    }

    fn user_event(&mut self, _: &ActiveEventLoop, m: Msg) {
        if let Msg::Ready(h) = m {
            self.host = Some(h);
        }
        if let Some(h) = &mut self.host {
            h.take_inbox();
            h.window.request_redraw();
        }
    }

    fn window_event(&mut self, _: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        let Some(h) = &mut self.host else { return };
        match &event {
            WindowEvent::RedrawRequested => {
                h.take_inbox();
                h.draw();
                return;
            }
            // the canvas's CSS size or the device's pixel ratio changed (a resize, another
            // monitor, the page zoomed): its pixels made to match
            WindowEvent::Resized(s) if s.width > 0 && s.height > 0 => {
                h.fit(Some((s.width, s.height)));
                return;
            }
            WindowEvent::ScaleFactorChanged { .. } => {
                h.fit(None);
                return;
            }
            _ => {}
        }
        let ppp = h.window.scale_factor() as f32;
        let mut redraw = h.input.event(&event, ppp);
        h.gui.view_event(&event);
        if let WindowEvent::KeyboardInput { event: k, .. } = &event
            && let PhysicalKey::Code(c) = k.physical_key
        {
            h.gui.held_key(c, k.state == ElementState::Pressed);
        }
        redraw |= h.gui.view_dirty() || h.gui.picks();
        if redraw {
            h.window.request_redraw();
        }
    }

    fn about_to_wait(&mut self, _: &ActiveEventLoop) {
        let Some(h) = &mut self.host else { return };
        // a pick in flight is not drawn for: its read back wakes the loop when it is in (the
        // renderer's pick waker), and is taken here. Drawn for, as it was, a headless page's
        // loop spun at 60 fps, the software adapter's read back starved behind the frames,
        // and an answer that came after the loop went idle was never taken: it drew for ever
        if h.gui.picks() || h.next.is_some_and(|n| now_ms() >= n) {
            h.next = None;
            h.window.request_redraw();
        }
    }
}

fn num(x: f64) -> Json {
    Json::Num(x)
}

/// What the page (and the tests) read of the app: the open document, its last build's word,
/// exact (the volume's bits too, to compare with a native build's).
/// The URDF environment as the tests wait on it: up, built, the view fitted, what is selected,
/// its setup's file and whether it is written yet.
fn urdf_json(g: &Gui) -> Json {
    let Some(p) = &g.shell.urdf else {
        return Json::Null;
    };
    let sel = match &p.sel {
        Some(crate::shell::urdf::Sel::Link(n)) => format!("link:{n}").into(),
        Some(crate::shell::urdf::Sel::Joint(n)) => format!("joint:{n}").into(),
        None => Json::Null,
    };
    Json::obj(vec![
        ("open", p.open.into()),
        ("built", p.view.is_some().into()),
        ("framed", p.framed.into()),
        (
            "error",
            p.error.as_ref().map_or(Json::Null, |e| e.1.clone().into()),
        ),
        ("sel", sel),
        ("file", p.file.clone().into()),
        ("pending", p.pending.is_some().into()),
        ("said", p.said.clone().into()),
        (
            "reach",
            p.reach.as_ref().map_or(Json::Null, |r| {
                Json::obj(vec![
                    ("link", r.link.clone().into()),
                    (
                        "reachable",
                        r.result.as_ref().map_or(Json::Null, |o| o.reachable.into()),
                    ),
                ])
            }),
        ),
        (
            "export_refused",
            p.export_refused
                .as_ref()
                .map_or(Json::Null, |e| format!("{}: {}", e.0, e.1).into()),
        ),
    ])
}

/// The Agent tab's transcript, each entry as `{kind, text}` (a tool's its summary, a diff's its
/// file and whether undone, a question's its id and state), whether it's running, and its problem.
fn agent_json(a: &crate::shell::agent::AgentTab) -> Json {
    use crate::shell::agent::Entry;
    let entries = a
        .entries
        .iter()
        .map(|e| match e {
            Entry::User { text, .. } => {
                Json::obj(vec![("kind", "user".into()), ("text", text.clone().into())])
            }
            Entry::Agent { text } => Json::obj(vec![("kind", "agent".into()), ("text", text.clone().into())]),
            Entry::Tool { summary, state, .. } => Json::obj(vec![
                ("kind", "tool".into()),
                ("text", summary.clone().into()),
                ("state", format!("{state:?}").into()),
            ]),
            Entry::Diff {
                file,
                undone,
                turn,
                index,
                ..
            } => Json::obj(vec![
                ("kind", "diff".into()),
                ("text", file.clone().into()),
                ("undone", (*undone).into()),
                ("turn", num(*turn as f64)),
                ("index", num(*index as f64)),
            ]),
            Entry::Note { text, error } => Json::obj(vec![
                ("kind", "note".into()),
                ("text", text.clone().into()),
                ("error", (*error).into()),
            ]),
            Entry::Permission {
                id,
                summary,
                input,
                state,
                ..
            } => Json::obj(vec![
                ("kind", "permission".into()),
                ("id", id.clone().into()),
                ("text", summary.clone().into()),
                ("input", input.clone().into()),
                ("state", format!("{state:?}").into()),
            ]),
        })
        .collect();
    Json::obj(vec![
        ("running", a.running.into()),
        ("entries", Json::Arr(entries)),
        ("mode", a.mode.flag().into()),
        ("mode_other", a.mode_other.clone().map_or(Json::Null, Json::from)),
        (
            "problem",
            a.problem.as_ref().map_or(Json::Null, |p| p.text.clone().into()),
        ),
    ])
}

fn home_json(g: &Gui) -> Json {
    use crate::shell::home::import::State;
    let h = &g.shell.home;
    let d = &h.docs;
    let rows = d
        .import
        .rows
        .iter()
        .map(|r| {
            let st = r.state();
            let (state, why) = match &st {
                State::Waiting => ("waiting", String::new()),
                State::Working => ("working", String::new()),
                State::Made { .. } => ("made", crate::shell::home::import::made_words(&st).0),
                State::Refused { why, .. } => ("refused", why.clone()),
                State::Cancelled => ("cancelled", String::new()),
            };
            Json::obj(vec![
                ("name", r.name.as_str().into()),
                ("target", r.target.as_str().into()),
                ("state", state.into()),
                ("words", why.into()),
            ])
        })
        .collect();
    let o = &h.org;
    let org = Json::obj(vec![
        ("tab", o.tab.key().into()),
        ("loaded", o.loaded.into()),
        ("busy", o.busy.into()),
        ("error", o.error.clone().map_or(Json::Null, Json::from)),
        ("said", o.said.clone().map_or(Json::Null, Json::from)),
        (
            "shown",
            match &o.shown {
                Some(crate::shell::home::org::Shown::Invite { link, .. }) => link.as_str().into(),
                Some(crate::shell::home::org::Shown::Code { code, .. }) => code.as_str().into(),
                None => Json::Null,
            },
        ),
        (
            "members",
            Json::Arr(
                o.data
                    .as_ref()
                    .and_then(|d| d.members.as_ref().ok())
                    .map(|m| {
                        m.iter()
                            .map(|m| format!("{} {}", m.name, m.role).into())
                            .collect()
                    })
                    .unwrap_or_default(),
            ),
        ),
        (
            "invites",
            Json::Arr(
                o.data
                    .as_ref()
                    .and_then(|d| d.invites.as_ref().ok())
                    .map(|m| m.iter().map(|i| i.name.as_str().into()).collect())
                    .unwrap_or_default(),
            ),
        ),
        (
            "why",
            o.why.as_ref().map_or(Json::Null, |w| {
                Json::Arr(
                    w.people
                        .iter()
                        .map(|p| format!("{} {}", p.0, p.1).into())
                        .collect(),
                )
            }),
        ),
    ]);
    let st = &h.settings;
    let settings = Json::obj(vec![
        ("scope", st.scope.key().into()),
        ("said", st.said.clone().map_or(Json::Null, Json::from)),
        ("error", st.error.clone().map_or(Json::Null, Json::from)),
        ("tab", (g.shell.prefs.tab as f64).into()),
    ]);
    let invite = h.invite.as_ref().map_or(Json::Null, |a| {
        Json::obj(vec![
            ("server", a.server.as_str().into()),
            ("has_code", (!a.code.is_empty()).into()),
            ("busy", a.busy.into()),
            ("error", a.error.clone().map_or(Json::Null, Json::from)),
            (
                "made",
                a.made
                    .as_ref()
                    .map_or(Json::Null, |m| format!("{} {}", m.0, m.1).into()),
            ),
        ])
    });
    Json::obj(vec![
        ("active", g.shell.home_active().into()),
        ("admin", h.admin_somewhere().into()),
        ("site_admin", g.shell.site_admin_somewhere().into()),
        ("side_open", h.side_open.into()),
        ("org", org),
        ("settings", settings),
        ("invite", invite),
        ("place", format!("{:?}", d.place).into()),
        ("dir", d.dir.clone().map_or(Json::Null, Json::from)),
        ("dir_role", d.dir_role.clone().map_or(Json::Null, Json::from)),
        // where Import would put files now, or why it is off (a test waits on it before a pick)
        (
            "import_to",
            match g.shell.import_dest() {
                crate::shell::home::import::Dest::Here(_, w)
                | crate::shell::home::import::Dest::Server(_, _, w) => {
                    Json::obj(vec![("on", true.into()), ("words", w.into())])
                }
                crate::shell::home::import::Dest::Off(why) => {
                    Json::obj(vec![("on", false.into()), ("words", why.into())])
                }
            },
        ),
        ("offline", d.offline.clone().map_or(Json::Null, Json::from)),
        ("section", format!("{:?}", h.section).into()),
        ("grid", d.grid.into()),
        ("new_folder", d.new_folder.is_some().into()),
        (
            "confirm",
            d.confirm.as_ref().map_or(Json::Null, |c| {
                Json::obj(vec![
                    ("path", c.path.as_str().into()),
                    (
                        "users",
                        Json::Arr(c.users.iter().map(|u| u.as_str().into()).collect()),
                    ),
                    (
                        "lines",
                        Json::Arr(c.lines.iter().map(|(s, _)| s.as_str().into()).collect()),
                    ),
                ])
            }),
        ),
        (
            "entries",
            Json::Arr(d.entries.iter().map(|e| e.name.as_str().into()).collect()),
        ),
        (
            "import",
            Json::obj(vec![
                ("running", d.import.running().into()),
                ("summary", d.import.summary().into()),
                ("rows", Json::Arr(rows)),
            ]),
        ),
    ])
}

fn simplify_json(g: &Gui) -> Json {
    let s = &g.shell.simplify;
    let panel = s.panel.as_ref().map_or(Json::Null, |p| {
        Json::obj(vec![
            ("busy", p.busy.into()),
            ("writing", p.writing.into()),
            ("holes", p.holes.get_mm().map_or(Json::Null, num)),
            (
                "report",
                p.ready().map_or(Json::Null, |r| Json::Str(r.report.clone())),
            ),
            (
                "refused",
                match &p.shown {
                    Some(Err(e)) => e.words.clone().into(),
                    _ => Json::Null,
                },
            ),
            (
                "kept",
                num(p.keep_faces.values().map(|v| v.len()).sum::<usize>() as f64),
            ),
        ])
    });
    let link = s.link.as_ref().map_or(Json::Null, |l| {
        Json::obj(vec![
            ("source", l.source.clone().into()),
            ("changed", l.changed.map_or(Json::Null, Json::from)),
            ("busy", l.busy.into()),
            ("problem", l.problem.clone().map_or(Json::Null, Json::from)),
        ])
    });
    Json::obj(vec![("panel", panel), ("link", link)])
}

/// File > Import's dialog as the tests read it: where it is, its bodies, and its report.
fn import_json(g: &Gui) -> Json {
    use crate::shell::import_ui::Stage;
    let Some(d) = &g.shell.import else {
        return Json::Null;
    };
    let (stage, report) = match &d.stage {
        Stage::Choose => ("choose", Json::Null),
        Stage::Asked => ("asked", Json::Null),
        Stage::Running => ("running", Json::Null),
        Stage::Done(Err(e)) => ("failed", Json::from(e.as_str())),
        Stage::Done(Ok(r)) => (
            "done",
            Json::obj(vec![
                ("summary", r.summary.as_str().into()),
                (
                    "parts",
                    Json::Arr(r.parts.iter().map(|p| p.as_str().into()).collect()),
                ),
                (
                    "rows",
                    Json::Arr(
                        r.rows
                            .iter()
                            .map(|w| {
                                Json::obj(vec![
                                    ("title", w.title.as_str().into()),
                                    ("detail", w.detail.as_str().into()),
                                    ("problem", w.problem.as_deref().map_or(Json::Null, Json::from)),
                                ])
                            })
                            .collect(),
                    ),
                ),
            ]),
        ),
    };
    Json::obj(vec![
        ("file", d.file.as_str().into()),
        ("stage", stage.into()),
        ("loading_drawn", num(d.loading_drawn as f64)),
        (
            "bodies",
            Json::Arr(
                d.bodies
                    .iter()
                    .map(|b| Json::obj(vec![("name", b.info.name.as_str().into()), ("on", b.on.into())]))
                    .collect(),
            ),
        ),
        ("report", report),
    ])
}

fn state_json(g: &Gui, canvas: Json) -> String {
    let doc = g.fg.as_ref();
    let structural = g.fea_document();
    let built = g.last_built.as_ref().map(|b| {
        let mut f = vec![
            ("seq", num(b.seq as f64)),
            ("checked", b.checked.into()),
            ("ok", b.ok.into()),
            (
                "issues",
                Json::Arr(b.issues.iter().map(|i| i.clone().into()).collect()),
            ),
        ];
        if let Some(m) = &b.measure {
            f.extend(crate::parity::measure_fields(m));
        }
        Json::obj(f)
    });
    let mut audit = vec![];
    if AUDIT.with(|a| a.get()) {
        audit.push(("audit", audit_json(g)));
    }
    Json::obj(
        audit
            .into_iter()
            .chain(vec![
                ("ready", true.into()),
                ("fea", g.fea_state()),
                ("import", import_json(g)),
                ("first_frame_ms", num(FIRST_FRAME.with(|f| f.get()))),
                // frames drawn so far: a test waits on this, not on pictures, for a change to be drawn
                ("frames", num(FRAMES.with(|f| f.get()) as f64)),
                ("canvas", canvas),
                (
                    "path",
                    doc.and_then(|s| s.path.as_deref())
                        .or_else(|| structural.map(|(path, _)| path))
                        .map_or(Json::Null, |path| path.to_owned().into()),
                ),
                ("seq", doc.map_or(Json::Null, |s| num(s.seq as f64))),
                ("done", doc.map_or(Json::Null, |s| num(s.done as f64))),
                (
                    "dirty",
                    doc.map_or_else(|| structural.is_some_and(|(_, dirty)| dirty), |s| s.dirty())
                        .into(),
                ),
                // a served part: the link's state and the text's hash (a test compares tabs by it)
                (
                    "sync",
                    doc.and_then(|s| s.sync.as_ref().map(|l| (s, l)))
                        .map_or(Json::Null, |(s, l)| {
                            Json::obj(vec![
                                ("ready", l.ready().into()),
                                ("seq", num(l.seq() as f64)),
                                ("pending", num(l.pending() as f64)),
                                ("text", format!("{:016x}", forge_sync::text_hash(&s.src)).into()),
                                ("note", s.sync_said.clone().map_or(Json::Null, Json::from)),
                            ])
                        }),
                ),
                // the Agent tab, as a test reads it: each entry's kind and words, a question waiting
                ("agent", agent_json(&g.shell.agent)),
                // the Versions panel's word: history kept or not, and why not
                (
                    "versions",
                    Json::obj(vec![
                        ("off", g.shell.versions.off.into()),
                        ("unsigned", g.shell.versions.unsigned.into()),
                        ("note", g.shell.versions.note.clone().into()),
                        ("lost", g.shell.versions.lost.clone().into()),
                    ]),
                ),
                // what's selected in the view: a test of a click or a selection window reads it
                (
                    "selected",
                    num(g.view.as_ref().map_or(0, |v| v.nav.selected.len()) as f64),
                ),
                ("status", crate::shell::shown(&g.shell.status).into_owned().into()),
                // Home: shown or not, the listing, and an import's rows (a test reads them)
                ("home", home_json(g)),
                // the open board, for the electronics tests: its footprints and tracks, its checks shown
                (
                    "pcb",
                    g.shell.pcb.as_ref().map_or(Json::Null, |e| {
                        let (footprints, tracks) = e.counts();
                        let (nets, offered) = e.offered();
                        Json::obj(vec![
                            ("nets", num(nets as f64)),
                            ("offered", num(offered as f64)),
                            ("footprints", num(footprints as f64)),
                            ("tracks", num(tracks as f64)),
                            ("checks", e.checks_shown().into()),
                            ("dirty", e.dirty().into()),
                        ])
                    }),
                ),
                ("schematic", g.shell.electronics.is_some().into()),
                ("name", g.shell.name.clone().into()),
                // the section view: what the view draws cut, and what the View and Inspect tabs'
                // Section buttons say (tests/view_state.rs, web/tests/view_state.cjs)
                (
                    "section",
                    Json::obj(vec![
                        (
                            "drawn",
                            g.view
                                .as_ref()
                                .is_some_and(|v| v.renderer.section.is_some())
                                .into(),
                        ),
                        ("view_button", g.shell.view.section.into()),
                        ("inspect_button", g.shell.inspect.cut.is_some().into()),
                    ]),
                ),
                // the environment in (shell/env), its tab, the tabs shown
                ("env", g.shell.env.map_or(Json::Null, |e| e.key().into())),
                ("tab", num(g.shell.tab as f64)),
                (
                    "tabs",
                    Json::Arr(g.shell.tab_order().into_iter().map(|t| num(t as f64)).collect()),
                ),
                // the last build's time in the worker, ms
                ("build_ms", doc.map_or(Json::Null, |s| num(s.build_ms))),
                ("built", built.unwrap_or(Json::Null)),
                ("camsim", g.camsim_state().unwrap_or(Json::Null)),
                // a photo or recording under way, and what the last one said
                (
                    "capture",
                    Json::obj(vec![
                        ("busy", g.capture_busy().into()),
                        ("stage", g.capture_stage().into()),
                        (
                            "frame",
                            g.shell
                                .capture
                                .recording
                                .map_or(Json::Null, |(k, n)| Json::Arr(vec![num(k as f64), num(n as f64)])),
                        ),
                        ("last", g.shell.capture.last.clone().into()),
                    ]),
                ),
                // the Render Studio's live view: samples shown, traced, rows a frame
                (
                    "studio",
                    g.studio_progress().map_or(Json::Null, |(shown, traced, rows)| {
                        Json::obj(vec![
                            ("shown", num(shown as f64)),
                            ("traced", num(traced as f64)),
                            ("rows", num(rows as f64)),
                        ])
                    }),
                ),
                ("cam", cam_json(g)),
                ("urdf", urdf_json(g)),
                // weldments: the editor open (its member or statement), a tool dialog's kind, the cut
                // list's sections row by row and its plates, the Parameters window up
                (
                    "weld",
                    g.shell.fg.as_ref().map_or(Json::Null, |p| {
                        Json::obj(vec![
                            (
                                "edit",
                                p.weld_edit
                                    .as_ref()
                                    .map_or(Json::Null, |w| w.member_id().unwrap_or(w.frame.clone()).into()),
                            ),
                            ("tool", p.tool.as_ref().map_or(Json::Null, |t| t.kind.into())),
                            (
                                "sections",
                                Json::Arr(p.cutlist.lines.iter().map(|l| l.section.clone().into()).collect()),
                            ),
                            ("plates", num(p.cutlist.plates.len() as f64)),
                            ("cutlist", p.cutlist_open.into()),
                            ("params", p.params_open.into()),
                        ])
                    }),
                ),
                // a pick of the view in flight (the host draws on until it is answered)
                ("pick_busy", g.pick_busy().into()),
                // Inspect > Wall: waiting for its button, working (how far), and its reading
                (
                    "wall",
                    g.shell
                        .inspect
                        .measure
                        .as_ref()
                        .filter(|m| m.wall)
                        .map_or(Json::Null, |m| {
                            Json::obj(vec![
                                ("held", m.wall_held.into()),
                                ("busy", m.busy.into()),
                                ("done", num(m.wall_done.into())),
                                (
                                    "at",
                                    match &m.wall_at {
                                        Some(Ok((t, _))) => num(*t),
                                        _ => Json::Null,
                                    },
                                ),
                            ])
                        }),
                ),
                // Simplify: its panel (previewing, the preview's report as the CLI prints it, a refusal)
                // and a derived document's link
                ("simplify", simplify_json(g)),
                // where the shell's named things are, for the tests' clicks (`app_click`)
                (
                    "places",
                    Json::Arr(
                        g.shell
                            .places
                            .iter()
                            .filter(|(n, _)| {
                                n.starts_with("cam:")
                            // Home's Import, where a test's pick clicks
                            || n == "docs:import"
                            || n.starts_with("fea:")
                            || n.starts_with("tab:")
                            || n.starts_with("tool:")
                            || n.starts_with("urdf:")
                            || n.starts_with("asm:row:")
                            || n.starts_with("asm:menu:")
                            || n.starts_with("electronics:")
                            || n.starts_with("measure:")
                            || n.starts_with("side:")
                            || n.starts_with("agent:")
                            || n.starts_with("status:")
                            // a part's forms and its Parameters dialog's rows and fields
                            || n.starts_with("fg:")
                            // an assembly's dialogs (Bill of Materials, Explode, Cut)
                            || n.starts_with("asm:")
                            // a weldment's Cut List and its buttons
                            || n.starts_with("weld:")
                            || n.starts_with("fg:row:")
                            || n.starts_with("fg:param:")
                            || n.starts_with("fg:tool:")
                            // an empty state's buttons (`ux::empty_state`), the simulation's tabs
                            || n.starts_with("empty:")
                            || n.starts_with("camsim:")
                            || n.starts_with("pcb:")
                            || n.starts_with("eda:")
                            || n.starts_with("file")
                            || n.starts_with("doc:")
                            || n.starts_with("simplify:")
                            })
                            .map(|(n, r)| {
                                Json::obj(vec![
                                    ("name", n.clone().into()),
                                    (
                                        "rect",
                                        Json::Arr(vec![
                                            num(r.left().into()),
                                            num(r.top().into()),
                                            num(r.width().into()),
                                            num(r.height().into()),
                                        ]),
                                    ),
                                ])
                            })
                            .collect(),
                    ),
                ),
            ])
            .collect(),
    )
    .to_string()
}

/// A workspace command as words, for the tests to drive it without a pointer: `select ID`,
/// `edit ID`, `new-op FUNC`, `new-setup`, `tab K` (the open dialog's), `set ARG TEXT` (the op
/// dialog's), `put ID ARG TEXT` and `unset ID ARG` (a statement's keyword), `post`, `tools`,
/// `checks`, `generate`, `close` (every window).
fn cam_words(g: &mut Gui, words: &str) -> Result<(), String> {
    use crate::shell::cam::Cmd;
    // an edge of the part picked for the op dialog's chain, by its description (`query`'s)
    if let Some(d) = words.strip_prefix("pick-edge ") {
        return g.cam_pick_edge(d).map(|_| ());
    }
    let w = g.shell.cam.as_mut().ok_or("no machining document open")?;
    let (verb, rest) = words.split_once(' ').unwrap_or((words, ""));
    match verb {
        "select" => w.command(Cmd::Select(rest.into())),
        "edit" => w.command(Cmd::Edit(rest.into())),
        "new-op" => {
            let f = crate::shell::cam::schema::spec(rest).ok_or("no such op")?.func;
            w.command(Cmd::NewOp(f));
        }
        "new-setup" => w.command(Cmd::NewSetup),
        "new-lathe-setup" => w.command(Cmd::NewLatheSetup),
        // the status bar's Issues chip: Simulation > Checks at the first issue
        "issues" => w.command(Cmd::IssueChecks),
        "tab" => {
            let k: usize = rest.parse().map_err(|_| "tab K")?;
            if let Some(d) = &mut w.op_dlg {
                d.tab = k;
            } else if let Some(d) = &mut w.setup_dlg {
                d.tab = k;
            }
        }
        "set" => {
            let (k, v) = rest.split_once(' ').unwrap_or((rest, ""));
            if let Some(d) = &mut w.op_dlg {
                d.set(k, v.into());
            } else {
                // the setup dialog's keyword (`set from op1`)
                let d = w.setup_dlg.as_mut().ok_or("no op or setup dialog")?;
                match d.args.iter_mut().find(|(n, _)| n == k) {
                    Some(x) => x.1 = v.into(),
                    None => d.args.push((k.into(), v.into())),
                }
            }
        }
        // the tool library: narrowed, a tool shown, a new one derived from it or made
        "tools-find" => w.tools_find.text = rest.into(),
        "tools-kind" => {
            w.tools_find.kind = crate::shell::cam::toollib::KIND_CHIPS
                .iter()
                .position(|c| c.0.eq_ignore_ascii_case(rest))
        }
        "tools-pick" => {
            w.tools_form = None;
            w.tools_sel = Some(rest.into());
        }
        "tools-derive" => {
            let x = w
                .tools_sel
                .as_ref()
                .and_then(|id| w.lib.tools.iter().find(|x| &x.id == id))
                .ok_or("no tool shown")?;
            w.tools_form = Some(crate::shell::cam::toollib::ToolForm::derived(&w.lib, x));
        }
        "tools-new" => {
            w.tools_form = Some(crate::shell::cam::toollib::ToolForm::blank(
                &w.lib,
                forge_tooling::Kind::Flat,
            ))
        }
        "put" => {
            // a statement's keyword written (a test posts a program in inches: `put prog units "inch"`)
            let (id, r) = rest.split_once(' ').ok_or("put ID ARG TEXT")?;
            let (arg, text) = r.split_once(' ').ok_or("put ID ARG TEXT")?;
            w.edit(&crate::shell::cam::doc::Edit::Set {
                id: id.into(),
                arg: arg.into(),
                text: text.into(),
            });
        }
        "unset" => {
            // a statement's keyword taken out (a test makes a setup unplaced: `unset op1 at`)
            let (id, arg) = rest.split_once(' ').ok_or("unset ID ARG")?;
            w.edit(&crate::shell::cam::doc::Edit::Unset {
                id: id.into(),
                arg: arg.into(),
            });
        }
        "earlier" => w.command(Cmd::Move(rest.into(), true)),
        "suppress" => w.command(Cmd::Suppress(rest.into())),
        "ok" => {
            // the op dialog's OK
            let d = w.op_dlg.take().ok_or("no op dialog")?;
            w.op_ok(&d)?;
        }
        "post" => w.command(Cmd::PostProcess),
        "tools" => w.command(Cmd::ToolLibrary),
        "programs" => w.command(Cmd::Programs),
        // NC Programs' Release Check (`forgecad cam F certify`)
        "release" => crate::shell::cam::release_check(w),
        "quality" => w.command(Cmd::Quality),
        "checks" => w.command(Cmd::Checks),
        "generate" => w.command(Cmd::Generate),
        // NC export: post into the project, export with the page's save (a download), re-post
        "post-nc" => w.command(Cmd::PostNc((!rest.is_empty()).then(|| rest.to_string()))),
        "export" => w.command(Cmd::ExportNc((!rest.is_empty()).then(|| rest.to_string()))),
        "export-sheet" => w.command(Cmd::ExportSheet),
        "repost" => w.command(Cmd::RepostStale),
        "colour" => {
            use crate::shell::cam::ColourBy;
            w.focus.colour_by = match rest {
                "chip" => Some(ColourBy::ChipLoad),
                "engagement" => Some(ColourBy::Engagement),
                _ => None,
            }
        }
        "allow-uncertified" => w.allow_uncertified = rest != "off",
        // the document's whole text replaced (an edit, undoable), generated again
        "text" => {
            w.command(Cmd::Text(rest.replace("\\n", "\n")));
            w.command(Cmd::Generate);
        }
        // the K-th refusal's fix made; its field shown
        "fix" => w.command(Cmd::Fix(rest.parse().map_err(|_| "fix K")?)),
        "show-fix" => w.command(Cmd::ShowFix(rest.parse().map_err(|_| "show-fix K")?)),
        "close" => {
            w.op_dlg = None;
            w.setup_dlg = None;
            w.post_dlg = None;
            w.tools_open = false;
            w.checks_open = false;
            w.text_open = false;
            w.programs_open = false;
            w.quality_open = false;
        }
        _ => return Err(format!("unknown `{verb}`")),
    }
    Ok(())
}

/// The Manufacture workspace as the page's tests read it: the document's ops and their states.
fn cam_json(g: &Gui) -> Json {
    let Some(w) = &g.shell.cam else { return Json::Null };
    Json::obj(vec![
        ("path", w.path.clone().into()),
        ("generating", (w.running.is_some() || w.want_run).into()),
        ("generated", w.run.is_some().into()),
        (
            "certification",
            w.run
                .as_ref()
                .map_or(Json::Null, |r| r.certification.clone().into()),
        ),
        ("selected", w.selected.clone().map_or(Json::Null, Json::from)),
        ("dirty", w.dirty().into()),
        ("text", w.text.clone().into()),
        ("said", w.said.clone().map_or(Json::Null, Json::from)),
        // the run's refusals the panel reads, each with its fix (shell::cam::fixes)
        (
            "fixes",
            Json::Arr(
                w.run
                    .as_ref()
                    .map(crate::shell::cam::fixes::of_run)
                    .unwrap_or_default()
                    .iter()
                    .map(|f| {
                        Json::obj(vec![
                            ("code", f.code.clone().into()),
                            ("stmt", f.stmt.clone().into()),
                            ("field", f.field.clone().into()),
                            ("label", f.label.clone().into()),
                        ])
                    })
                    .collect(),
            ),
        ),
        // the status bar's words in Manufacture (what was refused first)
        ("status_line", crate::shell::cam::status_line(w).into()),
        (
            "release_block",
            crate::shell::cam::release_block(w).map_or(Json::Null, Json::from),
        ),
        // the last Release Check's exit, as `forgecad cam F certify` (0 released, 3 in part, 1 refused)
        (
            "release",
            w.release
                .as_ref()
                .map_or(Json::Null, |(_, r)| (r.exit(false) as f64).into()),
        ),
        ("exported", (w.exported as f64).into()),
        (
            "colour_by",
            w.focus.colour_by.map_or(Json::Null, |c| format!("{c:?}").into()),
        ),
        // each program's file as last read: name, state, path
        (
            "posted",
            Json::Arr(
                w.posted_cache
                    .as_ref()
                    .map(|(_, v)| v.as_slice())
                    .unwrap_or_default()
                    .iter()
                    .map(|(n, s, p)| {
                        Json::obj(vec![
                            ("name", n.clone().into()),
                            ("state", format!("{s:?}").to_lowercase().into()),
                            ("path", p.clone().into()),
                        ])
                    })
                    .collect(),
            ),
        ),
        // the op dialog's statement as it stands (what OK would write)
        (
            "op_text",
            w.op_dlg
                .as_ref()
                .map_or(Json::Null, |d| crate::shell::cam::CamWs::op_text(d).into()),
        ),
        (
            "ops",
            Json::Arr(
                w.stmts
                    .iter()
                    .filter(|s| s.is_op())
                    .map(|s| {
                        Json::obj(vec![
                            ("name", s.name.clone().into()),
                            ("kind", s.func.clone().into()),
                            ("status", w.status(&s.name).to_string().into()),
                        ])
                    })
                    .collect(),
            ),
        ),
        (
            "dialogs",
            Json::Arr(
                [
                    ("op", w.op_dlg.is_some()),
                    ("setup", w.setup_dlg.is_some()),
                    ("post", w.post_dlg.is_some()),
                    ("tools", w.tools_open),
                    ("checks", w.checks_open),
                    ("text", w.text_open),
                    ("programs", w.programs_open),
                    ("quality", w.quality_open),
                ]
                .into_iter()
                .filter(|x| x.1)
                .map(|x| x.0.to_string().into())
                .collect(),
            ),
        ),
    ])
}

/// Says a panic on the console (the page's tests watch for it) before the trap.
fn panic_hook() {
    std::panic::set_hook(Box::new(|p| console_error(&format!("forge-app panicked: {p}"))));
}

/// Changes made on a worker's thread (the threaded build), for the page's thread to pass on.
type Pending = Vec<(String, Option<Vec<u8>>)>;
static PENDING: std::sync::Mutex<Pending> = std::sync::Mutex::new(Vec::new());

thread_local! {
    /// Set on the page's own thread by `app_init` (a worker's thread never calls it).
    static PAGE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Submit study text directly to storage. The page installs the acknowledged
/// revision in the virtual filesystem only after storage accepts it.
pub(crate) fn submit_study_write(path: &std::path::Path, bytes: &[u8], ticket: u32) {
    let path = forge_dirs::fs::mem::norm(path);
    page_study_write(&path.to_string_lossy(), Uint8Array::from(bytes), ticket);
}

/// Whether this is the page's own thread.
fn on_page() -> bool {
    PAGE.with(|p| p.get())
}

/// The changes made on other threads, to the page, in order.
fn pass_on() {
    let all = std::mem::take(&mut *crate::plat::lock(&PENDING));
    for (p, b) in all {
        page_changed(&p, b.map(|b| Uint8Array::from(&b[..])));
    }
}

/// The filesystem's changes to the page, but not those it made itself.
fn tell_page(path: &std::path::Path, c: forge_dirs::fs::mem::Change<'_>) {
    if LOADING.with(|l| *l.borrow()) {
        return;
    }
    let p = path.to_string_lossy().into_owned();
    let bytes = match c {
        forge_dirs::fs::mem::Change::Wrote(b) => Some(b),
        forge_dirs::fs::mem::Change::Removed => None,
    };
    if on_page() {
        pass_on();
        page_changed(&p, bytes.map(Uint8Array::from));
    } else {
        crate::plat::lock(&PENDING).push((p, bytes.map(<[u8]>::to_vec)));
        wake();
    }
}

/// Set up once before anything else: the clock, the panic hook, the filesystem's hook.
#[wasm_bindgen]
pub fn app_init() {
    PAGE.with(|p| p.set(true));
    // the threaded build: the kernel's parallel paths (n-ary booleans, `forge_math::par`) on Web
    // Workers too; on the page's thread, which may not wait, each runs where it is spawned
    #[cfg(target_feature = "atomics")]
    forge_par::set_spawner(forge_par::Spawner {
        spawn: crate::plat::threads::spawn,
        can_block: || !on_page(),
        threads: hardware_threads,
    });
    panic_hook();
    forge_math::clock::set(perf_now, date_now);
    forge_dirs::fs::mem::set_hook(Some(tell_page));
}

/// Starts the app on a canvas appended to the page, with `path` open if given.
#[wasm_bindgen]
/// `offscreen`: "WxH", no WebGPU canvas (see `Host`).
pub fn start_app(path: Option<String>, offscreen: Option<String>) -> Result<(), JsValue> {
    let offscreen = offscreen.and_then(|s| {
        let (w, h) = s.split_once('x')?;
        Some((w.parse().ok()?, h.parse().ok()?))
    });
    app_init();
    let on_loop = EventLoop::with_user_event().build().map_err(|e| e.to_string())?;
    let proxy = on_loop.create_proxy();
    WAKE.with(|w| *w.borrow_mut() = Some(proxy.clone()));
    on_loop.spawn_app(App {
        proxy,
        host: None,
        started: false,
        first: path,
        offscreen,
    });
    Ok(())
}

/// Frames the GPU may be behind by: two, so the CPU makes the next while the GPU draws one.
const IN_FLIGHT: u32 = 2;

/// The page's frames out on the GPU (`Host::in_flight`), and whether one was asked for meanwhile.
#[derive(Default)]
struct Pace {
    out: std::sync::atomic::AtomicU32,
    skipped: std::sync::atomic::AtomicBool,
}

fn ask(a: Ask) {
    INBOX.with(|b| b.borrow_mut().push(a));
    wake();
}

fn check_files_soon() {
    // A project bundle may load thousands of files before the next frame.
    if !FILE_CHECK_QUEUED.with(|queued| queued.replace(true)) {
        ask(Ask::CheckFiles);
    }
}

/// Opens a file of the page's filesystem in its own tab.
#[wasm_bindgen]
pub fn app_open(path: String) {
    ask(Ask::Open(path));
}

/// A link's file waits for the project's files: the status and the empty view say so.
#[wasm_bindgen]
pub fn app_waiting(file: String) {
    ask(Ask::Waiting(file));
}

/// The project is in: opens the link's file (`path`; `shown` as the link named it; `env` from
/// `?env=`), unless something was opened or made while it waited.
#[wasm_bindgen]
pub fn app_open_linked(path: String, shown: String, env: Option<String>) {
    ask(Ask::OpenLinked(path, shown, env));
}

/// Saves the document under this path (File > Save As's answer).
#[wasm_bindgen]
pub fn app_save_as(path: String) {
    ask(Ask::SaveAs(path));
}

/// The page's files have all arrived: the open part built again, through its warm stages.
#[wasm_bindgen]
pub fn app_rebuild() {
    ask(Ask::Rebuild);
}

/// Into an environment (shell/env) by its key or name, once the open document has built;
/// "exit" leaves the one in.
#[wasm_bindgen]
pub fn app_env(name: String) {
    ask(Ask::Env(name));
}

/// The Bend Simulation environment to step `step` at `t` (0..1) of it: what its timeline sets.
#[wasm_bindgen]
pub fn app_bendsim_at(step: u32, t: f64) {
    ask(Ask::BendAt(step, t));
}

#[wasm_bindgen]
pub fn app_save() {
    ask(Ask::Save);
}

/// An edit to the open part, as the tools' JSON gives it (`{"op":"SetParam",..}`), as the panel
/// would make it: one undo step, rebuilt live.
#[wasm_bindgen]
pub fn app_apply(op: &str) -> Result<(), JsValue> {
    let j = Json::parse(op).map_err(|e| JsValue::from_str(&format!("{e:?}")))?;
    let op = forge_lang::error::Op::from_json(&j).ok_or("not an op")?;
    ask(Ask::Apply(op));
    Ok(())
}

/// Words for the open machining document's simulation (`Gui::camsim_command`): `t=12.5`,
/// `play`, `colour=compare`, ...
#[wasm_bindgen]
pub fn app_camsim(cmd: &str) {
    ask(Ask::CamSim(cmd.to_string()));
}

/// A click on what the shell noted as `name` (the tests' hand): `button` 0 primary, 1
/// secondary; `double` a double click.
#[wasm_bindgen]
pub fn app_click(name: String, button: u8, double: bool) {
    ask(Ask::Click(name, button, double));
}

/// A Manufacture workspace command as words (`cam_words`), without a pointer.
#[wasm_bindgen]
pub fn app_cam(words: String) {
    ask(Ask::Cam(words));
}

/// Text typed into what has the focus; Enter after it if `enter`.
#[wasm_bindgen]
pub fn app_type(text: String, enter: bool) {
    ask(Ask::Type(text, enter));
}

/// File > Import's file, picked in the page (its name and bytes): the Import dialog, its part
/// files going to the project.
#[wasm_bindgen]
pub fn app_import(name: String, bytes: Vec<u8>) {
    ask(Ask::Import(name, bytes));
}

/// The Import dialog's job held from starting while `on` (its loading state stays up: tests and
/// screenshots), or let go.
#[wasm_bindgen]
pub fn app_import_hold(on: bool) {
    ask(Ask::ImportHold(on));
}

/// A picture pasted or dropped on the page (its bytes): the Agent tab's, for its next message.
#[wasm_bindgen]
pub fn app_agent_picture(bytes: Vec<u8>) {
    ask(Ask::AgentPicture(bytes));
}

/// The page's storage could not keep a file the app wrote (`forgecad web` refused it, the
/// browser's store failed): said in the status, and in Versions for the history's files.
#[wasm_bindgen]
pub fn app_store_failed(path: String, why: String) {
    ask(Ask::StoreFailed(path, why));
}

#[wasm_bindgen]
pub fn app_study_store_result(ticket: u32, why: Option<String>) {
    ask(Ask::StudyStored(ticket, why));
}

/// How many sketches this thread keeps (`forge_keep::kept`): none between frames, as each frame
/// frees what its runs made (in the single-threaded page, every build's). What the page's tests
/// hold bounded.
#[wasm_bindgen]
pub fn app_sketches_kept() -> usize {
    forge_keep::kept()
}

/// Says `text` in the app's status line: what the page refused (a link's file outside the
/// project, a name to save as that isn't a project path).
/// What the page did with the files the app asked it to export: "Exported prog.nc" (the
/// browser's save picker), "Downloaded prog.nc", "Export cancelled".
#[wasm_bindgen]
pub fn app_exported(text: String) {
    ask(Ask::Exported(text));
}

#[wasm_bindgen]
pub fn app_say(text: String) {
    ask(Ask::Say(text));
}

/// Home (research/hosted/HOME.md §3): the server the page was told of (`?sync=`), at `base`
/// (http), and whether its cookie signs in.
#[wasm_bindgen]
pub fn app_home_server(name: String, base: String, signed_in: bool) {
    use crate::shell::home::web;
    web::with(|w| {
        w.servers.retain(|s| s.0 != name);
        w.servers.push((name, base, signed_in));
    });
    web::told();
    wake();
}

/// A server folder's listing the page fetched (`ok`: `text` is the answer; else why not).
#[wasm_bindgen]
pub fn app_home_listing(server: String, dir: String, ok: bool, text: String) {
    use crate::shell::home::web;
    web::with(|w| {
        w.listings
            .insert((server, dir), if ok { Ok(text) } else { Err(text) })
    });
    web::told();
    wake();
}

/// An API call's answer the page fetched for Home (`forge_api`): status 0 when the server could
/// not be reached.
#[wasm_bindgen]
pub fn app_api_reply(id: f64, status: f64, text: String) {
    let got = if status as u16 == 0 {
        Err(if text.is_empty() {
            "no answer".to_string()
        } else {
            text
        })
    } else {
        Ok((status as u16, text))
    };
    crate::shell::home::web::with(|w| w.replies.insert(id as u64, got));
    wake();
}

/// How a passkey made in the page went (`forge_passkey_add`): its label, or why not.
#[wasm_bindgen]
pub fn app_passkey_done(ok: bool, text: String) {
    crate::shell::home::web::with(|w| w.passkey = Some(if ok { Ok(text) } else { Err(text) }));
    wake();
}

/// The page's address asked for a section of Home (`?home=documents|account|org|settings`).
#[wasm_bindgen]
pub fn app_home_go(section: String) {
    crate::shell::home::web::with(|w| w.go = Some(section));
    crate::shell::home::web::told();
    wake();
}

/// An invite's link opened (`?home=invite#code=…`): the server's address and the code.
#[wasm_bindgen]
pub fn app_invite(base: String, code: String) {
    crate::shell::home::web::with(|w| w.invite = Some(format!("{base}\n{code}")));
    crate::shell::home::web::told();
    wake();
}

/// Files the page read from Import's picker into the app's filesystem (a JSON list of paths).
#[wasm_bindgen]
pub fn app_home_import(paths: String) {
    let list = paths_of(&paths);
    crate::shell::home::web::with(|w| w.picked.push(list));
    wake();
}

/// Files dropped on the page at (x, y) (points), read into the app's filesystem.
#[wasm_bindgen]
pub fn app_home_drop(paths: String, x: f32, y: f32) {
    let list = paths_of(&paths);
    crate::shell::home::web::with(|w| {
        w.hover = None;
        w.dropped.push((list, x, y));
    });
    wake();
}

/// Files held over the page at (x, y) (points); a negative x: none any more.
#[wasm_bindgen]
pub fn app_home_hover(x: f32, y: f32) {
    crate::shell::home::web::with(|w| w.hover = (x >= 0.0).then_some((x, y)));
    wake();
}

/// An upload's bytes done so far (`forge_upload`'s row).
#[wasm_bindgen]
pub fn app_import_progress(id: f64, done: f64) {
    crate::shell::home::web::with(|w| w.progress.insert(id as u64, done as u64));
    wake();
}

/// How an upload ended: `{made: [path], kept: [path], copied, converted, fold: [..]}`, `{refused, keep_both}`,
/// or `{cancelled: true}`.
#[wasm_bindgen]
pub fn app_import_done(id: f64, json: String) {
    use crate::shell::home::import::State;
    let j = Json::parse(&json).unwrap_or(Json::Null);
    let strs = |k: &str| -> Vec<String> {
        match j.get(k) {
            Some(Json::Arr(v)) => v.iter().filter_map(|x| x.str().map(str::to_string)).collect(),
            _ => vec![],
        }
    };
    let st = if matches!(j.get("cancelled"), Some(Json::Bool(true))) {
        State::Cancelled
    } else if let Some(why) = j.get("refused").and_then(Json::str) {
        State::Refused {
            why: why.to_string(),
            keep_both: j.get("keep_both").and_then(Json::str).map(str::to_string),
        }
    } else {
        State::Made {
            made: strs("made")
                .into_iter()
                .map(|p| {
                    let k = forge_lang::doc_kind::doc_kind_of(&p, b"");
                    (p, k)
                })
                .collect(),
            kept: strs("kept"),
            copied: j.get("copied").and_then(Json::num).unwrap_or(0.0) as usize,
            fold: strs("fold"),
            converted: matches!(j.get("converted"), Some(Json::Bool(true))),
        }
    };
    crate::shell::home::web::with(|w| w.done.insert(id as u64, st));
    wake();
}

/// Whether an upload's row was cancelled: the page asks between chunks, and stops there.
#[wasm_bindgen]
pub fn app_import_cancelled(id: f64) -> bool {
    crate::shell::home::web::with(|w| w.cancelled.contains(&(id as u64)))
}

fn paths_of(json: &str) -> Vec<String> {
    match Json::parse(json) {
        Ok(Json::Arr(v)) => v.iter().filter_map(|x| x.str().map(str::to_string)).collect(),
        _ => vec![],
    }
}

/// The app's next frame as `{width, height, rgba}`, through a callback (see `Host::pixels`).
#[wasm_bindgen]
pub fn app_pixels(then: js_sys::Function) {
    ask(Ask::Pixels(then));
}

/// The currently published mesh in the active structural tab, or null while preparing.
#[wasm_bindgen]
pub fn app_mesh_signature(then: js_sys::Function) {
    ask(Ask::MeshSignature(then));
}

/// A Machine Builder command (`Gui::machine_command`: open, template KIND NAME, jog J V, check,
/// save project, ...); its answer is the state's `status`, prefixed `machine:`.
#[wasm_bindgen]
pub fn app_machine(cmd: String) {
    ask(Ask::Machine(cmd));
}

/// A photo or a recording of the view (`Gui::capture_command`: `photo`, `record 320x200 fps=10
/// seconds=1 frames`); it is handed over as a download, `capture` in the state says when.
#[wasm_bindgen]
pub fn app_capture(words: String) {
    ask(Ask::Capture(words));
}

/// The Render Studio's live view (tests): `stop` it where it is, or let it `go` on.
#[wasm_bindgen]
pub fn app_studio(cmd: String) {
    ask(Ask::Studio(cmd));
}

/// The app's state as JSON: see `state_json`.
#[wasm_bindgen]
pub fn app_state() -> String {
    STATE.with(|s| s.borrow().clone())
}

/// Puts the page's files in the filesystem (without telling it back).
#[wasm_bindgen]
pub fn fs_load(path: &str, bytes: &[u8]) {
    LOADING.with(|l| *l.borrow_mut() = true);
    forge_dirs::fs::mem::load(path, bytes.to_vec());
    LOADING.with(|l| *l.borrow_mut() = false);
    check_files_soon();
}

#[wasm_bindgen]
pub fn fs_unload(prefix: &str) {
    forge_dirs::fs::mem::unload(prefix);
    check_files_soon();
}

/// Removes a backend-confirmed missing file without echoing a new delete.
#[wasm_bindgen]
pub fn fs_forget_file(path: &str) {
    LOADING.with(|l| *l.borrow_mut() = true);
    let _ = forge_dirs::fs::remove_file(path);
    LOADING.with(|l| *l.borrow_mut() = false);
    check_files_soon();
}

#[wasm_bindgen]
pub fn fs_read(path: &str) -> Option<Uint8Array> {
    forge_dirs::fs::read(path).ok().map(|b| Uint8Array::from(&b[..]))
}

/// Writes a file as the app would (the page is told, to keep it).
#[wasm_bindgen]
pub fn fs_write(path: &str, bytes: &[u8]) -> Result<(), JsValue> {
    forge_dirs::fs::write(path, bytes).map_err(|e| JsValue::from_str(&e.to_string()))?;
    check_files_soon();
    Ok(())
}

/// Every file under `prefix`.
#[wasm_bindgen]
pub fn fs_list(prefix: &str) -> js_sys::Array {
    forge_dirs::fs::mem::files_under(prefix)
        .into_iter()
        .map(|(p, _)| JsValue::from_str(&p.to_string_lossy()))
        .collect()
}

/// A file of the page's filesystem built as `forgecad build F --json` builds it, its measures
/// exact: `parity::build_report`, the same natively.
#[wasm_bindgen]
pub fn build_json(path: &str) -> String {
    app_init();
    crate::parity::build_report(path)
}

/// Builds handed to a worker (`build_start`), by number, and their reports once done.
static BUILDS: std::sync::Mutex<Vec<(u32, Option<String>)>> = std::sync::Mutex::new(Vec::new());
static NEXT_BUILD: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(1);

/// `build_json` on a worker's thread (the threaded build: the kernel's parallel paths on more
/// workers; the single-threaded build: at once): its number, for `build_result`.
#[wasm_bindgen]
pub fn build_start(path: String) -> u32 {
    app_init();
    let id = NEXT_BUILD.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    crate::plat::lock(&BUILDS).push((id, None));
    crate::plat::spawn("forge-build", move || {
        let r = crate::parity::build_report(&path);
        if let Some(b) = crate::plat::lock(&BUILDS).iter_mut().find(|b| b.0 == id) {
            b.1 = Some(r);
        }
    });
    id
}

/// Build `id`'s report once it is done (then forgotten), else undefined.
#[wasm_bindgen]
pub fn build_result(id: u32) -> Option<String> {
    let mut all = crate::plat::lock(&BUILDS);
    let k = all.iter().position(|b| b.0 == id && b.1.is_some())?;
    all.swap_remove(k).1
}

/// What a test that timed out reports: the builds handed out and not yet taken (by number,
/// whether done), the memory's size and, in the threaded build, the worker pool
/// (`plat::threads::state`).
#[wasm_bindgen]
pub fn pool_state() -> String {
    let builds: Vec<String> = crate::plat::lock(&BUILDS)
        .iter()
        .map(|b| format!("[{},{}]", b.0, b.1.is_some()))
        .collect();
    #[cfg(target_feature = "atomics")]
    let pool = crate::plat::threads::state();
    #[cfg(not(target_feature = "atomics"))]
    let pool = "null".to_string();
    let mib = core::arch::wasm32::memory_size(0) / 16;
    format!(
        r#"{{"builds":[{}],"pool":{pool},"memory_mib":{mib}}}"#,
        builds.join(",")
    )
}

/// The bench parts (and their font) written into `dir`; their paths.
#[wasm_bindgen]
pub fn bench_load(dir: &str) -> js_sys::Array {
    crate::parity::bench_files()
        .into_iter()
        .filter_map(|(name, bytes)| {
            let p = format!("{dir}/{name}");
            fs_load(&p, &bytes);
            name.ends_with(".fg").then(|| JsValue::from_str(&p))
        })
        .collect()
}

/// A file the browser offers the person to save (a photo, a recording), named `name`.
pub(crate) fn download(name: &str, bytes: &[u8]) {
    page_download(name, Uint8Array::from(bytes));
}

#[wasm_bindgen]
pub fn app_attach_pdf(path: String, id: String, bytes: Vec<u8>) {
    ask(Ask::Pdf(path, id, bytes));
}
