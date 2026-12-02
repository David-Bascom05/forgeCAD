//! The desktop app: a winit window, with no title bar of the system's, driving `Gui`. It sleeps
//! until something happens: input, a timer egui asked for, or the worker saying it has an answer.

use crate::gui::{Gui, Waker};
use crate::render;
use crate::shell::{Action, Edge};
use crate::viewer::now_ms;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;
use winit::application::ApplicationHandler;
use winit::dpi::{LogicalSize, PhysicalSize};
use winit::event::{ElementState, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::keyboard::{ModifiersState, PhysicalKey};
use winit::window::{ResizeDirection, Window, WindowId};

/// `--times` says what a frame longer than this spent (ms).
const SLOW_MS: f64 = 16.0;

struct PendingDatasheet {
    path: String,
    id: String,
    result: std::sync::mpsc::Receiver<Option<Result<Vec<u8>, String>>>,
}

struct Live {
    window: Arc<Window>,
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    gui: Gui,
    egui: egui_winit::State,
    /// Input to pixels: when the oldest input not yet on screen came.
    input_at: Option<f64>,
    presenter: Presenter,
    /// The window changed size while a frame was going out.
    configure: bool,
}

/// Presents on its own thread. A present can wait a long time on the compositor, and wgpu holds its
/// submit lock for all of it: so the loop neither presents nor submits while one's out, and the frame
/// it would have drawn is dropped for a later one that shows everything.
struct Presenter {
    send: Option<std::sync::mpsc::Sender<(wgpu::SurfaceTexture, Option<f64>)>>,
    thread: Option<std::thread::JoinHandle<()>>,
    out: Arc<PresentState>,
}

#[derive(Default)]
struct PresentState {
    busy: AtomicBool,
    /// The loop wanted to draw while it was busy.
    wanted: AtomicBool,
    log: Mutex<PresentLog>,
}

#[derive(Default)]
struct PresentLog {
    /// How long each present call took.
    calls: Vec<f64>,
    /// Input to the frame showing it having gone out.
    inputs: Vec<f64>,
    dropped: usize,
}

impl Presenter {
    fn start(queue: wgpu::Queue, wake: Waker, times: bool) -> Presenter {
        let (send, recv) = std::sync::mpsc::channel::<(wgpu::SurfaceTexture, Option<f64>)>();
        let out = Arc::new(PresentState::default());
        let state = out.clone();
        let thread = std::thread::Builder::new()
            .name("present".into())
            .spawn(move || {
                while let Ok((frame, input_at)) = recv.recv() {
                    let t = now_ms();
                    queue.present(frame);
                    let done = now_ms();
                    {
                        let mut log = state.log.lock().unwrap_or_else(|e| e.into_inner());
                        log.calls.push(done - t);
                        if let Some(at) = input_at {
                            log.inputs.push(done - at);
                        }
                    }
                    if times && done - t > SLOW_MS {
                        eprintln!("forge-app: slow present {:.1} ms", done - t);
                    }
                    state.busy.store(false, Ordering::SeqCst);
                    if state.wanted.swap(false, Ordering::SeqCst) {
                        wake();
                    }
                }
            })
            .expect("a thread");
        Presenter {
            send: Some(send),
            thread: Some(thread),
            out,
        }
    }

    fn is_out(&self) -> bool {
        self.out.busy.load(Ordering::SeqCst)
    }

    /// Is one out? If so, the loop's woken when it's back.
    fn busy(&self) -> bool {
        if !self.out.busy.load(Ordering::SeqCst) {
            return false;
        }
        self.out.wanted.store(true, Ordering::SeqCst);
        if self.out.busy.load(Ordering::SeqCst) {
            return true;
        }
        self.out.wanted.store(false, Ordering::SeqCst);
        false
    }

    fn present(&self, frame: wgpu::SurfaceTexture, input_at: Option<f64>) {
        self.out.busy.store(true, Ordering::SeqCst);
        if let Some(s) = &self.send {
            let _ = s.send((frame, input_at));
        }
    }

    fn dropped(&self) {
        self.out.log.lock().unwrap_or_else(|e| e.into_inner()).dropped += 1;
    }

    /// Waits for what's out; nothing's presented after.
    fn stop(&mut self) {
        self.send = None;
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// What the loop waits for while a frame is out: a frame asked for later (a tooltip's delay, a
/// field's blink) keeps its time, so the loop wakes for it even if nothing else happens; one
/// already due, or a pick to answer, waits for the frame to be back. Without the timer a tooltip
/// waited for the next key or move to come up.
fn while_out(
    now: Instant,
    next: Option<Instant>,
    run_until: Option<Instant>,
    picking: bool,
) -> (ControlFlow, bool) {
    let due = next.is_some_and(|n| now >= n);
    let wake = [next.filter(|_| !due), run_until].into_iter().flatten().min();
    let flow = wake.map_or(ControlFlow::Wait, ControlFlow::WaitUntil);
    (flow, picking || due)
}

fn spread(mut v: Vec<f64>) -> String {
    v.sort_by(f64::total_cmp);
    let at = |p: f64| v[((v.len() - 1) as f64 * p) as usize];
    format!(
        "{} of them, p50 {:.2} p95 {:.2} p99 {:.2} max {:.2} ms",
        v.len(),
        at(0.5),
        at(0.95),
        at(0.99),
        at(1.0)
    )
}

/// How frames go to the compositor: what was asked for if the window can, else one that never waits
/// on its frame callbacks, else the one every window has.
fn present_mode(asked: Option<&str>, has: &[wgpu::PresentMode]) -> wgpu::PresentMode {
    use wgpu::PresentMode as P;
    let named = asked.and_then(|a| match a {
        "fifo" => Some(P::Fifo),
        "mailbox" => Some(P::Mailbox),
        "immediate" => Some(P::Immediate),
        _ => None,
    });
    named
        .into_iter()
        .chain([P::Mailbox, P::Fifo])
        .find(|m| has.contains(m))
        .unwrap_or(P::Fifo)
}

pub struct App {
    file: Option<String>,
    /// The environment to open it in (`--env`).
    env: Option<String>,
    size: (f64, f64),
    proxy: EventLoopProxy<()>,
    live: Option<Live>,
    mods: ModifiersState,
    next: Option<Instant>,
    /// Report input-to-pixels on exit (`--times`).
    times: bool,
    dialog: Option<std::sync::mpsc::Receiver<Option<String>>>,
    /// File > Import's file picked, and its dialog's Choose… folder.
    import_pick: Option<std::sync::mpsc::Receiver<Option<String>>>,
    import_folder: Option<std::sync::mpsc::Receiver<Option<String>>>,
    /// Save As's, for an untitled document.
    save_as: Option<std::sync::mpsc::Receiver<Option<String>>>,
    /// File > Export's outcome, said in the status bar.
    exported: Option<std::sync::mpsc::Receiver<String>>,
    attachment: Option<PendingDatasheet>,
    /// `--present`: how frames go out.
    present: Option<String>,
    /// `--run-for`: leaves by itself then, the orderly way.
    run_until: Option<Instant>,
    /// `--spin`: turns the view all the while, as a held orbit does.
    spin: bool,
    started: Instant,
    /// `--times`: each frame's own work (acquired to handed to the presenter), the time from the
    /// last frame's start, and the GPU's time for the view, in ms.
    frames: Vec<(f64, f64, f64)>,
    last_began: Option<f64>,
}

fn resize_direction(e: Edge) -> ResizeDirection {
    match e {
        Edge::N => ResizeDirection::North,
        Edge::S => ResizeDirection::South,
        Edge::E => ResizeDirection::East,
        Edge::W => ResizeDirection::West,
        Edge::NE => ResizeDirection::NorthEast,
        Edge::NW => ResizeDirection::NorthWest,
        Edge::SE => ResizeDirection::SouthEast,
        Edge::SW => ResizeDirection::SouthWest,
    }
}

impl App {
    fn draw(&mut self, on_loop: &ActiveEventLoop) {
        let Some(l) = &mut self.live else { return };
        if l.presenter.busy() {
            l.presenter.dropped();
            return;
        }
        if std::mem::take(&mut l.configure) {
            let device = l.gui.device();
            l.surface.configure(&device, &l.config);
        }
        use wgpu::CurrentSurfaceTexture as T;
        let began = now_ms();
        let frame = match l.surface.get_current_texture() {
            T::Success(f) | T::Suboptimal(f) => f,
            T::Outdated | T::Lost => {
                let device = l.gui.device();
                l.surface.configure(&device, &l.config);
                l.window.request_redraw();
                return;
            }
            _ => return,
        };
        let acquired = now_ms();
        let view = frame.texture.create_view(&Default::default());
        let raw = l.egui.take_egui_input(&l.window);
        let out = l.gui.frame(raw, &view, (l.config.width, l.config.height));
        let drawn = now_ms();
        l.egui.handle_platform_output(&l.window, out.platform);
        let output_ms = now_ms() - drawn;
        l.window.pre_present_notify();
        l.presenter.present(frame, l.input_at.take());
        let done = now_ms();
        if self.times {
            let gpu = l.gui.view.as_ref().and_then(|v| v.renderer.gpu_ms).unwrap_or(0.0) as f64;
            let gap = self.last_began.map_or(0.0, |b| began - b);
            self.frames.push((done - acquired, gap, gpu));
        }
        self.last_began = Some(began);
        if self.times && done - began > SLOW_MS {
            let t = out.times;
            eprintln!(
                "forge-app: slow frame {:.1} ms: acquire {:.1}, ui {:.1} (the worker's answers {:.1}), view {:.1} (drawn {}), tessellate {:.1}, draw {:.1}, platform {output_ms:.1}",
                done - began,
                acquired - began,
                t.ui,
                t.events,
                t.view,
                t.view_drawn,
                t.tess,
                t.draw,
            );
        }
        self.next = None;
        match out.again_in {
            Some(d) if d.is_zero() => l.window.request_redraw(),
            Some(d) => self.next = Some(Instant::now() + d),
            None => {}
        }
        for a in out.host {
            match a {
                Action::Close => on_loop.exit(),
                Action::Minimize => l.window.set_minimized(true),
                Action::Maximize => l.window.set_maximized(!l.window.is_maximized()),
                Action::DragWindow => {
                    let _ = l.window.drag_window();
                }
                Action::ResizeWindow(e) => {
                    let _ = l.window.drag_resize_window(resize_direction(e));
                }
                Action::AttachDatasheet => {
                    let Some((path, id)) = l
                        .gui
                        .shell
                        .electronics
                        .as_ref()
                        .and_then(|e| e.attachment_target())
                    else {
                        continue;
                    };
                    let (tx, rx) = std::sync::mpsc::channel();
                    self.attachment = Some(PendingDatasheet { path, id, result: rx });
                    let proxy = self.proxy.clone();
                    std::thread::spawn(move || {
                        let picked = rfd::FileDialog::new()
                            .add_filter("PDF datasheet", &["pdf"])
                            .pick_file();
                        let _ = tx.send(picked.map(|p| {
                            forge_lang::deps::read_plain(
                                &p,
                                forge_lang::schematic::datasheet::MAX_PDF_BYTES as u64,
                            )
                            .map_err(|_| "Cannot read PDF (32 MiB limit)".to_string())
                        }));
                        let _ = proxy.send_event(());
                    });
                }
                Action::SaveAs => {
                    let (send, recv) = std::sync::mpsc::channel();
                    self.save_as = Some(recv);
                    let proxy = self.proxy.clone();
                    let name = l.gui.shell.name.clone();
                    // a DWG document's Save As writes a .dwg in its own version
                    let (kind, ext) = if l.gui.shell.dwgdoc.is_some() {
                        ("DWG drawings", "dwg")
                    } else {
                        ("Forge parts", "fg")
                    };
                    std::thread::spawn(move || {
                        let chosen = rfd::FileDialog::new()
                            .add_filter(kind, &[ext])
                            .set_file_name(name)
                            .save_file()
                            .map(|f| f.with_extension(ext).to_string_lossy().into_owned());
                        let _ = send.send(chosen);
                        let _ = proxy.send_event(());
                    });
                }
                // a board's fabrication package or a schematic's PDF: made now, written where the
                // dialog says
                Action::Eda(c) => {
                    let (name, bytes, said) = match l.gui.eda_export(c) {
                        Ok(x) => x,
                        Err(e) => {
                            l.gui.shell.status = format!("Not exported: {e}");
                            continue;
                        }
                    };
                    let ext = name.rsplit('.').next().unwrap_or("zip").to_owned();
                    let dir = l
                        .gui
                        .shell
                        .pcb
                        .as_ref()
                        .and_then(|e| e.path.clone())
                        .or_else(|| l.gui.shell.electronics.as_ref().and_then(|e| e.path.clone()));
                    let (send, recv) = std::sync::mpsc::channel();
                    self.exported = Some(recv);
                    let proxy = self.proxy.clone();
                    l.gui.shell.status = format!("Export {name}: choose where");
                    std::thread::spawn(move || {
                        let kind = if ext == "pdf" { "PDF" } else { "Zip archive" };
                        let mut d = rfd::FileDialog::new()
                            .add_filter(kind, &[&ext])
                            .set_file_name(&name);
                        if let Some(dir) = dir.as_deref().and_then(|p| std::path::Path::new(p).parent()) {
                            d = d.set_directory(dir);
                        }
                        let said = match d.save_file() {
                            Some(out) => {
                                let out = out.with_extension(&ext);
                                match std::fs::write(&out, &bytes) {
                                    Ok(()) => format!("Wrote {}: {said}", out.display()),
                                    Err(e) => format!("Not exported: can't write {}: {e}", out.display()),
                                }
                            }
                            None => String::new(),
                        };
                        let _ = send.send(said);
                        let _ = proxy.send_event(());
                    });
                }
                Action::ExportMesh(f) => {
                    let Some(s) = &l.gui.fg else { continue };
                    let (src, part) = (s.src.clone(), s.path.clone());
                    let stem = l.gui.shell.name.trim_end_matches(".fg").to_string();
                    let (send, recv) = std::sync::mpsc::channel();
                    self.exported = Some(recv);
                    let proxy = self.proxy.clone();
                    l.gui.shell.status = format!("Export {}: choose where", f.ext().to_uppercase());
                    std::thread::spawn(move || {
                        let mut d = rfd::FileDialog::new()
                            .add_filter(f.label(), &[f.ext()])
                            .set_file_name(format!("{stem}.{}", f.ext()));
                        if let Some(dir) = part.as_deref().and_then(|p| std::path::Path::new(p).parent()) {
                            d = d.set_directory(dir);
                        }
                        let said = match d.save_file() {
                            Some(out) => {
                                let out = out.with_extension(f.ext());
                                crate::fg::export_mesh(&src, part.as_deref(), &out, f)
                                    .unwrap_or_else(|e| format!("Not exported: {e}"))
                            }
                            None => String::new(),
                        };
                        let _ = send.send(said);
                        let _ = proxy.send_event(());
                    });
                }
                // File > Import…: the system's file dialog off the loop, then the Import dialog
                Action::Import => {
                    let (send, recv) = std::sync::mpsc::channel();
                    self.import_pick = Some(recv);
                    let proxy = self.proxy.clone();
                    std::thread::spawn(move || {
                        let _ = send.send(crate::app::import_dialog());
                        let _ = proxy.send_event(());
                    });
                }
                Action::ImportFolder => {
                    let (send, recv) = std::sync::mpsc::channel();
                    self.import_folder = Some(recv);
                    let proxy = self.proxy.clone();
                    let at = l.gui.shell.import.as_ref().map(|d| d.dir.clone());
                    std::thread::spawn(move || {
                        let mut d = rfd::FileDialog::new();
                        if let Some(at) = at.filter(|a| std::path::Path::new(a).is_dir()) {
                            d = d.set_directory(at);
                        }
                        let _ = send.send(d.pick_folder().map(|f| f.to_string_lossy().into_owned()));
                        let _ = proxy.send_event(());
                    });
                }
                Action::Open | Action::Sheet(crate::shell::sheet::SheetCmd::NewPart) => {
                    let (send, recv) = std::sync::mpsc::channel();
                    self.dialog = Some(recv);
                    let proxy = self.proxy.clone();
                    let sheet = matches!(a, Action::Sheet(_));
                    std::thread::spawn(move || {
                        let chosen = if sheet {
                            crate::app::new_sheet_dialog()
                        } else {
                            crate::app::open_dialog()
                        };
                        let _ = send.send(chosen);
                        let _ = proxy.send_event(());
                    });
                }
                _ => {}
            }
        }
        // a file made to keep (a BOM, a drawing's PDF): the system's save dialog off the loop
        if let Some(o) = l.gui.shell.offer.take() {
            if o.print {
                l.gui.shell.status = crate::shell::offer::print(&o);
            } else {
                let (send, recv) = std::sync::mpsc::channel();
                self.exported = Some(recv);
                let proxy = self.proxy.clone();
                l.gui.shell.status = format!("Export {}: choose where", o.ext.to_uppercase());
                std::thread::spawn(move || {
                    let _ = send.send(crate::shell::offer::save_dialog(o));
                    let _ = proxy.send_event(());
                });
            }
        }
        // the Manufacture workspace's Export…: the system's save dialog off the loop
        if let Some(x) = l.gui.shell.cam.as_mut().and_then(|w| w.export.take()) {
            let (send, recv) = std::sync::mpsc::channel();
            self.exported = Some(recv);
            let proxy = self.proxy.clone();
            l.gui.shell.status = "Export NC: choose where".into();
            std::thread::spawn(move || {
                let _ = send.send(crate::shell::cam::nc::save_dialog(x));
                let _ = proxy.send_event(());
            });
        }
        l.gui.shell.view.maximized = l.window.is_maximized();
    }
}

/// Where a new sheet metal part goes; it starts with its Sheet Metal Defaults.
fn new_sheet_dialog() -> Option<String> {
    let f = rfd::FileDialog::new()
        .add_filter("Forge parts", &["fg"])
        .set_file_name("SheetMetal.fg")
        .save_file()?
        .with_extension("fg");
    let d = crate::shell::sheet::Defaults::default();
    forge_dirs::fs::write(&f, crate::shell::sheet::new_part_text(&d)).ok()?;
    Some(f.to_string_lossy().into_owned())
}

/// File > Import's file dialog: a FreeCAD document, or a model file a part can read.
fn import_dialog() -> Option<String> {
    // each extension as it's written and in capitals: some pickers match them by case
    let both = |xs: &[&str]| -> Vec<String> {
        xs.iter()
            .flat_map(|x| [x.to_string(), x.to_ascii_uppercase()])
            .chain(xs.iter().filter(|x| **x == "fcstd").map(|_| "FCStd".to_string()))
            .collect()
    };
    let mut all = vec!["fcstd"];
    all.extend(crate::import::MODEL_EXTS);
    let f = rfd::FileDialog::new()
        .add_filter("FreeCAD and model files", &both(&all))
        .add_filter("FreeCAD documents (.FCStd)", &both(&["fcstd"]))
        .add_filter("STEP (.step, .stp)", &both(&["step", "stp"]))
        .add_filter("IGES (.iges, .igs)", &both(&["iges", "igs"]))
        .add_filter(
            "Parasolid (.x_t, .x_b)",
            &both(&["x_t", "x_b", "xmt_txt", "xmt_bin"]),
        )
        .add_filter("OpenCascade (.brep)", &both(&["brep"]))
        .pick_file()?;
    Some(f.to_string_lossy().into_owned())
}

/// The system's file dialog.
fn open_dialog() -> Option<String> {
    let f = rfd::FileDialog::new()
        .add_filter(
            "Parts, drawings and models",
            &[
                "fg", "dwg", "DWG", "step", "stp", "STEP", "STP", "igs", "iges", "x_t", "x_b", "brep", "stl", "3mf", "obj",
                "FCStd", "fcstd", "FCSTD",
            ],
        )
        .add_filter("Forge parts", &["fg"])
        .add_filter("DWG drawings", &["dwg", "DWG"])
        .add_filter(
            "Models: STEP, IGES, Parasolid, BREP, STL, 3MF, OBJ",
            crate::gui::gui_docs::MODEL_EXTS,
        )
        // imported (File > Import's dialog), not opened
        .add_filter("FreeCAD documents (.FCStd)", &["FCStd", "fcstd", "FCSTD"])
        .pick_file()?;
    Some(f.to_string_lossy().into_owned())
}

impl ApplicationHandler for App {
    fn resumed(&mut self, on_loop: &ActiveEventLoop) {
        if self.live.is_some() {
            return;
        }
        let attrs = Window::default_attributes()
            .with_title("ForgeCAD")
            .with_decorations(false)
            .with_inner_size(LogicalSize::new(self.size.0, self.size.1))
            .with_min_inner_size(LogicalSize::new(640.0, 400.0));
        let window = Arc::new(on_loop.create_window(attrs).expect("a window"));
        let instance = render::native_instance();
        let surface = instance.create_surface(window.clone()).expect("a surface");
        let (device, queue, adapter) =
            render::block_on(render::open_device(&instance, Some(&surface))).expect("a GPU");
        let size = window.inner_size();
        let mut config = surface
            .get_default_config(&adapter, size.width.max(1), size.height.max(1))
            .expect("the GPU draws to this window");
        let modes = surface.get_capabilities(&adapter).present_modes;
        config.present_mode = present_mode(self.present.as_deref(), &modes);
        eprintln!(
            "forge-app: present modes {modes:?}, using {:?}",
            config.present_mode
        );
        // the chrome blends in sRGB, as a browser does
        config.format = config.format.remove_srgb_suffix();
        config.desired_maximum_frame_latency = 1;
        surface.configure(&device, &config);
        let info = adapter.get_info();
        eprintln!(
            "forge-app: {} ({:?}), window {}x{} at scale {}, {:?} {:?}",
            info.name,
            info.backend,
            config.width,
            config.height,
            window.scale_factor(),
            config.format,
            config.present_mode
        );
        let proxy = self.proxy.clone();
        let waker: Waker = Arc::new(move || {
            let _ = proxy.send_event(());
        });
        let scale = window.scale_factor() as f32;
        let presenter = Presenter::start(queue.clone(), waker.clone(), self.times);
        let mut gui = Gui::new(device, queue, adapter.get_info(), config.format, waker, scale);
        gui.load_settings();
        if let Some(f) = self.file.take() {
            gui.open(&f);
        }
        gui.env_asked = self.env.take();
        let egui = egui_winit::State::new(
            gui.ctx.clone(),
            egui::ViewportId::ROOT,
            &window,
            Some(window.scale_factor() as f32),
            window.theme(),
            None,
        );
        window.request_redraw();
        self.live = Some(Live {
            window,
            surface,
            config,
            gui,
            egui,
            input_at: None,
            presenter,
            configure: false,
        });
    }

    fn user_event(&mut self, _: &ActiveEventLoop, _: ()) {
        if let Some(attachment) = &self.attachment
            && let Ok(got) = attachment.result.try_recv()
        {
            let PendingDatasheet { path, id, .. } = self.attachment.take().unwrap();
            if let (Some(bytes), Some(l)) = (got, &mut self.live) {
                if let Err(why) = bytes.and_then(|b| l.gui.attach_pdf(&path, &id, &b)) {
                    l.gui.shell.status = why;
                }
                l.window.request_redraw();
            }
        }
        if let Some(d) = &self.save_as
            && let Ok(got) = d.try_recv()
        {
            self.save_as = None;
            if let (Some(path), Some(l)) = (got, &mut self.live) {
                l.gui.save_as(&path);
            }
        }
        if let Some(d) = &self.exported
            && let Ok(said) = d.try_recv()
        {
            self.exported = None;
            if let Some(l) = &mut self.live {
                if let Some(w) = &mut l.gui.shell.cam {
                    w.said = Some(said.clone());
                    w.write_gen += 1;
                    w.exported += 1;
                }
                l.gui.export_said(said);
                l.window.request_redraw();
            }
        }
        if let Some(d) = &self.import_pick
            && let Ok(got) = d.try_recv()
        {
            self.import_pick = None;
            if let (Some(path), Some(l)) = (got, &mut self.live) {
                l.gui.import_file(&path);
            }
        }
        if let Some(d) = &self.import_folder
            && let Ok(got) = d.try_recv()
        {
            self.import_folder = None;
            if let (Some(dir), Some(l)) = (got, &mut self.live) {
                l.gui.import_folder(&dir);
            }
        }
        if let Some(d) = &self.dialog
            && let Ok(got) = d.try_recv()
        {
            self.dialog = None;
            if let (Some(path), Some(l)) = (got, &mut self.live) {
                l.gui.open(&path);
            }
        }
        if let Some(l) = &self.live {
            l.window.request_redraw();
        }
    }

    fn window_event(&mut self, on_loop: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        if let WindowEvent::RedrawRequested = event {
            self.draw(on_loop);
            return;
        }
        let Some(l) = &mut self.live else { return };
        // Ctrl+V (Cmd+V) with the Agent tab showing and a picture on the clipboard: the picture
        // goes with the next message, and egui's own (text) paste is skipped, unless the
        // clipboard's text is what was meant (`picture_wins`)
        if let WindowEvent::KeyboardInput { event: k, .. } = &event
            && k.state == ElementState::Pressed
            && k.physical_key == PhysicalKey::Code(winit::keyboard::KeyCode::KeyV)
            && (self.mods.control_key() || self.mods.super_key())
            && l.gui.shell.agent.tab == crate::shell::agent::SideTab::Agent
            && let Some((png, text)) = clipboard_picture()
            && picture_wins(&l.gui.shell.agent.input, text.as_deref())
        {
            l.gui.agent_picture(png);
            l.window.request_redraw();
            return;
        }
        let response = l.egui.on_window_event(&l.window, &event);
        l.gui.view_event(&event);
        if matches!(
            event,
            WindowEvent::MouseInput { .. } | WindowEvent::KeyboardInput { .. }
        ) && l.input_at.is_none()
        {
            l.input_at = Some(now_ms());
        }
        let mut redraw = response.repaint;
        match &event {
            WindowEvent::CloseRequested => on_loop.exit(),
            WindowEvent::Resized(PhysicalSize { width, height }) if *width > 0 && *height > 0 => {
                l.config.width = *width;
                l.config.height = *height;
                l.configure = true;
                redraw = true;
            }
            WindowEvent::ModifiersChanged(m) => self.mods = m.state(),
            // a file dropped on the window opens in its tab, as File > Open would; a picture,
            // with the Agent tab showing, goes with its next message
            WindowEvent::DroppedFile(path) => {
                let picture = path.extension().and_then(|e| e.to_str()).is_some_and(|e| {
                    ["png", "jpg", "jpeg", "gif", "webp"].contains(&e.to_ascii_lowercase().as_str())
                });
                let taken = picture
                    && l.gui.shell.agent.tab == crate::shell::agent::SideTab::Agent
                    && std::fs::read(path).is_ok_and(|b| l.gui.agent_picture(b));
                // over Home, Documents imports it (egui has the drop, and where it landed)
                if !taken && !l.gui.shell.home_active() {
                    l.gui.open(&path.to_string_lossy());
                }
                redraw = true;
            }
            WindowEvent::KeyboardInput { event, .. }
                if matches!(event.physical_key, PhysicalKey::Code(c)
                    if l.gui.held_key(c, event.state == ElementState::Pressed)) => {}
            _ => {}
        }
        if l.gui.view_dirty() {
            redraw = true;
        }
        if redraw {
            l.window.request_redraw();
        }
    }

    fn about_to_wait(&mut self, on_loop: &ActiveEventLoop) {
        let Some(l) = &mut self.live else { return };
        if let Some(end) = self.run_until
            && Instant::now() >= end
        {
            on_loop.exit();
            return;
        }
        if self.spin {
            l.gui.turn_view();
            l.window.request_redraw();
        }
        // nothing can be drawn till it's back; it wakes the loop only if something's waiting on it
        if l.presenter.is_out() {
            let (flow, wake_when_back) = while_out(
                Instant::now(),
                self.next,
                self.run_until,
                l.gui.pick_busy() || l.gui.picks(),
            );
            if wake_when_back {
                l.presenter.busy();
            }
            on_loop.set_control_flow(flow);
            return;
        }
        if l.gui.picks() {
            l.window.request_redraw();
        }
        if let Some(n) = self.next
            && Instant::now() >= n
        {
            self.next = None;
            l.window.request_redraw();
        }
        let wake = match (self.next, self.run_until) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        };
        on_loop.set_control_flow(if l.gui.pick_busy() {
            ControlFlow::Poll
        } else if let Some(n) = wake {
            ControlFlow::WaitUntil(n)
        } else {
            ControlFlow::Wait
        });
    }

    fn exiting(&mut self, _: &ActiveEventLoop) {
        // the documents' build threads end before the GPU device they may hold does
        crate::fg::stop_builders();
        if let Some(l) = &mut self.live {
            l.presenter.stop();
            if self.times {
                let log = l.presenter.out.log.lock().unwrap_or_else(|e| e.into_inner());
                if !log.inputs.is_empty() {
                    println!("input to present: {}", spread(log.inputs.clone()));
                }
                if !log.calls.is_empty() {
                    println!("present calls: {}", spread(log.calls.clone()));
                }
                println!("frames dropped while one was out: {}", log.dropped);
                // the first second is opening: left out
                let steady: Vec<_> = self.frames.iter().skip(60).copied().collect();
                if !steady.is_empty() {
                    println!("frame work: {}", spread(steady.iter().map(|f| f.0).collect()));
                    println!(
                        "frame to frame: {}",
                        spread(steady.iter().skip(1).map(|f| f.1).collect())
                    );
                    println!("view gpu: {}", spread(steady.iter().map(|f| f.2).collect()));
                }
                let secs = self.started.elapsed().as_secs_f64();
                println!(
                    "presents per second over {secs:.1} s: {:.1}",
                    log.calls.len() as f64 / secs
                );
            }
        }
        // while the display connection is still open: what holds it goes first (the clipboard), then
        // the worker and the GPU's work, then the swapchain, and the window last. After this the
        // event loop drops its connection with nothing left to use it.
        if let Some(l) = self.live.take() {
            let Live {
                window,
                surface,
                gui,
                egui,
                ..
            } = l;
            drop(egui);
            let device = gui.device();
            let _ = device.poll(wgpu::PollType::wait_indefinitely());
            drop(surface);
            drop(gui);
            drop(device);
            drop(window);
        }
    }
}

/// Runs the app, on this file if there is one.
#[allow(clippy::too_many_arguments)]
pub fn run(
    file: Option<String>,
    env: Option<String>,
    size: (f64, f64),
    times: bool,
    present: Option<String>,
    run_for: Option<f64>,
    spin: bool,
) -> Result<(), String> {
    let on_loop = EventLoop::with_user_event().build().map_err(|e| e.to_string())?;
    let proxy = on_loop.create_proxy();
    let mut app = App {
        file,
        env,
        size,
        proxy,
        live: None,
        mods: ModifiersState::empty(),
        next: None,
        times,
        dialog: None,
        import_pick: None,
        import_folder: None,
        save_as: None,
        exported: None,
        attachment: None,
        present,
        run_until: run_for.map(|s| Instant::now() + std::time::Duration::from_secs_f64(s)),
        spin,
        started: Instant::now(),
        frames: Vec::new(),
        last_began: None,
    };
    on_loop.run_app(&mut app).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn a_frame_wanted_later_is_waited_for_while_one_is_out() {
        let now = Instant::now();
        let later = now + Duration::from_millis(600);
        // a tooltip's delay: the loop wakes at it, not only on the next key
        assert_eq!(
            while_out(now, Some(later), None, false),
            (ControlFlow::WaitUntil(later), false)
        );
        // due already: woken when the frame's back
        assert_eq!(
            while_out(later, Some(now), None, false),
            (ControlFlow::Wait, true)
        );
        // nothing wanted: just waits; a pick to answer wakes it when back
        assert_eq!(while_out(now, None, None, false), (ControlFlow::Wait, false));
        assert_eq!(while_out(now, None, None, true), (ControlFlow::Wait, true));
        // the sooner of a wanted frame and the run's end
        let end = now + Duration::from_millis(100);
        assert_eq!(
            while_out(now, Some(later), Some(end), false).0,
            ControlFlow::WaitUntil(end)
        );
    }
}

/// The clipboard's picture, if it holds one, as PNG (the agent's tray takes it as a pasted one).
/// The clipboard's picture as PNG, and its text if it holds that too (some apps put both).
fn clipboard_picture() -> Option<(Vec<u8>, Option<String>)> {
    let mut c = arboard::Clipboard::new().ok()?;
    let img = c.get_image().ok()?;
    let png = rgba_png(img.width, img.height, &img.bytes)?;
    Some((png, c.get_text().ok()))
}

/// With text on the clipboard too, the picture is what was meant only when the box is empty
/// or the text is just the picture's file path; else the text is pasted, as it was meant.
fn picture_wins(input: &str, text: Option<&str>) -> bool {
    let Some(t) = text.map(str::trim).filter(|t| !t.is_empty()) else {
        return true;
    };
    let path = !t.contains('\n')
        && (t.starts_with('/')
            || t.starts_with("~/")
            || t.starts_with("file://")
            || t.as_bytes().get(1..3) == Some(b":\\"));
    input.trim().is_empty() || path
}

/// RGBA pixels as a PNG, their alpha over white (a screenshot's is opaque anyway).
fn rgba_png(w: usize, h: usize, rgba: &[u8]) -> Option<Vec<u8>> {
    if rgba.len() != w * h * 4 || w == 0 || h == 0 {
        return None;
    }
    let rgb: Vec<u8> = rgba
        .as_chunks::<4>()
        .0
        .iter()
        .flat_map(|p| {
            let a = p[3] as u32;
            [0, 1, 2].map(|k| ((p[k] as u32 * a + 255 * (255 - a)) / 255) as u8)
        })
        .collect();
    crate::agent::apptools::png(w as u32, h as u32, &rgb).ok()
}

#[cfg(test)]
mod paste_tests {
    #[test]
    fn a_picture_wins_over_its_text_only_when_that_was_meant() {
        use super::picture_wins;
        // no text: the picture
        assert!(picture_wins("half typed", None));
        assert!(picture_wins("half typed", Some("  ")));
        // text and a picture: the picture into an empty box, the text into a box being typed in
        assert!(picture_wins("", Some("a caption")));
        assert!(!picture_wins("make it", Some("thicker")));
        // the text just the picture's path: the picture
        assert!(picture_wins("look at", Some("/home/me/shot.png")));
        assert!(picture_wins("look at", Some("file:///tmp/shot.png")));
        assert!(picture_wins("look at", Some("C:\\Users\\me\\shot.png")));
        assert!(!picture_wins("look at", Some("/a\n/b")));
    }

    #[test]
    fn a_clipboard_picture_is_a_png_its_alpha_over_white() {
        // 2×1: opaque red, and blue at half alpha
        let png = super::rgba_png(2, 1, &[255, 0, 0, 255, 0, 0, 255, 128]).unwrap();
        let (w, h, rgba) = crate::look::decode_image(&png).unwrap();
        assert_eq!((w, h), (2, 1));
        assert_eq!(&rgba[..3], &[255, 0, 0]);
        assert_eq!(&rgba[4..7], &[127, 127, 255]);
        assert_eq!(super::rgba_png(2, 2, &[0; 4]), None, "not its size: nothing");
    }
}
