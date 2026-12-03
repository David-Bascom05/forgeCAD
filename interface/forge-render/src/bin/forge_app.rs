//! The ForgeCAD app. With `--shot`, `--bench`: no window, input by script.

use forge_render::gui::Headless;

const USAGE: &str = "forge-app [PART | file.fg | file.dwg] [--env NAME] [--size WxH] [--times]
  [--shot FILE.ppm [--scale S] [--light] [--pastel] [--background floor|gradient|solid] [--settings FILE.toml] [--tab N] [--env NAME] [--select NAME] [--click NAME].. [--rclick NAME].. [--wait] [--at X Y] [--sketch STATEMENT;STATEMENT..] [--edit NAME] [--draw TOOL X Y] [--view YAW PITCH] [--marking]]
  steps, in order: --click NAME --dclick NAME --rclick NAME --wait --type TEXT --key NAME (enter, escape, tab, backspace, or M, Ctrl+Z, F6...)
  --hover X Y (the view's pick there) --clickat X Y --drag X Y X2 Y2 --drag-hold X Y X2 Y2 (not let go) --snap FILE.ppm --save
  --viewnow YAW PITCH --home --zoom F (the camera's distance times F) --wheel X Y DY (scroll there) --new-drawing
  --start-sketch (on XY) --rest NAME SECONDS (the pointer still on it, for its tooltip)
  --open FILE (another document, in its own tab) --doc N (the Nth tab up)
  --sleep SECONDS (frames that long by the clock) --keydown KEY --keyup KEY (a key held over frames)
  [--present fifo|mailbox|immediate] [--run-for SECONDS] [--spin]
  [--bench]
  [--photo FILE.png | --record FILE.mp4|DIR [--fps N] [--seconds S] [--path NAME] [--frames]] [--out-size WxH]
PART: a bench part (its Forge port) or a file. --times: input-to-present on exit. --shot: one frame, no window.
--bench: what clicks and frames cost, no window.
--photo: the view as a PNG; --record: the environment's timeline (or a turntable of S seconds, 12 by
default), or with --path the document's camera_path NAME, frame by frame at N fps (30) to MP4 by ffmpeg, or with --frames (or no ffmpeg) PNG frames in
DIR; --out-size: the picture's pixels (the view's by default). No window; research/render/record.md.";

enum Step {
    Click(String),
    DoubleClick(String),
    RightClick(String),
    Wait,
    /// File > New Drawing.
    NewDrawing,
    /// Another file, in a tab of its own; a tab brought up by its place in the strip.
    Open(String),
    Doc(usize),
    Type(String),
    Key(String),
    Hover(f32, f32),
    ClickAt(f32, f32),
    Drag(f32, f32, f32, f32),
    /// A drag not let go: what's drawn while it goes on.
    DragHold(f32, f32, f32, f32),
    Snap(String),
    Save,
    View(f32, f32),
    Home,
    /// The camera's distance times this.
    Zoom(f32),
    /// The wheel turned at a point by this much (down negative).
    Wheel(f32, f32, f32),
    StartSketch,
    /// The pointer held on a place this long (seconds).
    Rest(String, f32),
    /// Frames for this long by the clock (a WAV heard, an agent's reply).
    Sleep(f32),
    /// A key going down, or coming up, alone (a key held to talk).
    KeyDown(String),
    KeyUp(String),
    /// A length param of the open document set, as its field does (by its name).
    Set(String, f64),
}

struct Args {
    file: Option<String>,
    size: (f32, f32),
    scale: f32,
    light: bool,
    pastel: bool,
    /// The view's background: floor, gradient, solid.
    background: Option<String>,
    /// A settings.toml to start from (the scheme, lighting, ground...), before the flags above.
    settings: Option<String>,
    shot: Option<String>,
    tab: usize,
    /// The environment to open the file in (shell/env: thermoform, bendsim, render, ...).
    env: Option<String>,
    select: Option<String>,
    /// Clicks by name and waits for the Forge file's builds and checks, in order.
    steps: Vec<Step>,
    at: Option<(f32, f32)>,
    sketch: Option<String>,
    view: Option<(f32, f32)>,
    edit: Option<String>,
    draw: Option<(String, f64, f64)>,
    /// Shows the marking menu at the view's middle, for a shot.
    marking: bool,
    bench: bool,
    photo: Option<String>,
    record: Option<String>,
    fps: u32,
    seconds: Option<f32>,
    /// `--path`: the document's camera path a recording follows.
    path: Option<String>,
    frames: bool,
    out_size: Option<(u32, u32)>,
    times: bool,
    /// Each step's frames: p50, p95, p99 of the UI thread's frame (research/big-render).
    frame_log: bool,
    present: Option<String>,
    run_for: Option<f64>,
    spin: bool,
}

fn args() -> Result<Args, String> {
    let mut a = Args {
        file: None,
        size: (1600.0, 900.0),
        scale: 1.0,
        light: false,
        pastel: false,
        background: None,
        settings: None,
        shot: None,
        tab: 0,
        env: None,
        select: None,
        steps: Vec::new(),
        at: None,
        sketch: None,
        view: None,
        edit: None,
        draw: None,
        marking: false,
        bench: false,
        photo: None,
        record: None,
        fps: 30,
        seconds: None,
        path: None,
        frames: false,
        out_size: None,
        times: false,
        frame_log: false,
        present: None,
        run_for: None,
        spin: false,
    };
    let mut it = std::env::args().skip(1);
    while let Some(k) = it.next() {
        let mut v = || it.next().ok_or(format!("{k} takes a value\n{USAGE}"));
        match k.as_str() {
            "--size" => {
                let s = v()?;
                let (w, h) = s.split_once('x').ok_or(USAGE)?;
                a.size = (w.parse().map_err(|_| USAGE)?, h.parse().map_err(|_| USAGE)?);
            }
            "--scale" => a.scale = v()?.parse().map_err(|_| USAGE)?,
            "--light" => a.light = true,
            "--pastel" => a.pastel = true,
            "--background" => a.background = Some(v()?),
            "--settings" => a.settings = Some(v()?),
            "--shot" => a.shot = Some(v()?),
            "--photo" => a.photo = Some(v()?),
            "--record" => a.record = Some(v()?),
            "--fps" => a.fps = v()?.parse().map_err(|_| USAGE)?,
            "--seconds" => a.seconds = Some(v()?.parse().map_err(|_| USAGE)?),
            "--path" => a.path = Some(v()?),
            "--frames" => a.frames = true,
            "--out-size" => {
                let s = v()?;
                let (w, h) = s.split_once('x').ok_or(USAGE)?;
                a.out_size = Some((w.parse().map_err(|_| USAGE)?, h.parse().map_err(|_| USAGE)?));
            }
            "--tab" => a.tab = v()?.parse().map_err(|_| USAGE)?,
            "--env" => a.env = Some(v()?),
            "--select" => a.select = Some(v()?),
            "--click" => a.steps.push(Step::Click(v()?)),
            "--rclick" => a.steps.push(Step::RightClick(v()?)),
            "--dclick" => a.steps.push(Step::DoubleClick(v()?)),
            "--wait" => a.steps.push(Step::Wait),
            "--new-drawing" => a.steps.push(Step::NewDrawing),
            "--start-sketch" => a.steps.push(Step::StartSketch),
            "--rest" => {
                let name = v()?;
                let secs = it
                    .next()
                    .and_then(|w| w.parse().ok())
                    .ok_or("--rest takes NAME SECONDS")?;
                a.steps.push(Step::Rest(name, secs));
            }
            "--open" => a.steps.push(Step::Open(v()?)),
            "--doc" => a.steps.push(Step::Doc(v()?.parse().map_err(|_| "--doc N")?)),
            "--type" => a.steps.push(Step::Type(v()?)),
            "--key" => a.steps.push(Step::Key(v()?)),
            "--sleep" => a
                .steps
                .push(Step::Sleep(v()?.parse().map_err(|_| "--sleep SECONDS")?)),
            "--keydown" => a.steps.push(Step::KeyDown(v()?)),
            "--keyup" => a.steps.push(Step::KeyUp(v()?)),
            "--snap" => a.steps.push(Step::Snap(v()?)),
            "--save" => a.steps.push(Step::Save),
            "--home" => a.steps.push(Step::Home),
            "--wheel" => {
                let xs: Vec<f32> = (0..3)
                    .map(|_| v().and_then(|x| x.parse().map_err(|_| USAGE.into())))
                    .collect::<Result<_, String>>()?;
                a.steps.push(Step::Wheel(xs[0], xs[1], xs[2]));
            }
            "--zoom" => a.steps.push(Step::Zoom(v()?.parse().map_err(|_| USAGE)?)),
            "--viewnow" => {
                let y: f32 = v()?.parse().map_err(|_| USAGE)?;
                let p: f32 = it.next().and_then(|w| w.parse().ok()).ok_or(USAGE)?;
                a.steps.push(Step::View(y.to_radians(), p.to_radians()));
            }
            "--hover" | "--clickat" | "--drag" | "--drag-hold" => {
                let n = if k.starts_with("--drag") { 4 } else { 2 };
                let mut xs = vec![];
                for _ in 0..n {
                    xs.push(
                        it.next()
                            .and_then(|w| w.parse::<f32>().ok())
                            .ok_or(format!("{k} takes {n} numbers"))?,
                    );
                }
                a.steps.push(match k.as_str() {
                    "--hover" => Step::Hover(xs[0], xs[1]),
                    "--clickat" => Step::ClickAt(xs[0], xs[1]),
                    "--drag" => Step::Drag(xs[0], xs[1], xs[2], xs[3]),
                    _ => Step::DragHold(xs[0], xs[1], xs[2], xs[3]),
                });
            }
            "--at" => {
                let x = v()?.parse().map_err(|_| USAGE)?;
                let mut v = || it.next().ok_or(format!("{k} takes X Y\n{USAGE}"));
                a.at = Some((x, v()?.parse().map_err(|_| USAGE)?));
            }
            "--sketch" => a.sketch = Some(v()?),
            "--edit" => a.edit = Some(v()?),
            "--draw" => {
                let tool = v()?;
                let x = it.next().and_then(|w| w.parse().ok()).ok_or(USAGE)?;
                let y = it.next().and_then(|w| w.parse().ok()).ok_or(USAGE)?;
                a.draw = Some((tool, x, y));
            }
            "--view" => {
                let y: f32 = v()?.parse().map_err(|_| USAGE)?;
                let mut v = || it.next().ok_or(format!("{k} takes YAW PITCH\n{USAGE}"));
                let p: f32 = v()?.parse().map_err(|_| USAGE)?;
                a.view = Some((y.to_radians(), p.to_radians()));
            }
            "--marking" => a.marking = true,
            "--bench" => a.bench = true,
            "--set" => {
                let name = it.next().ok_or("--set PARAM VALUE")?;
                let v = it
                    .next()
                    .and_then(|v| v.parse().ok())
                    .ok_or("--set PARAM VALUE")?;
                a.steps.push(Step::Set(name, v));
            }
            "--times" => a.times = true,
            "--frame-log" => a.frame_log = true,
            "--present" => a.present = Some(v()?),
            "--run-for" => a.run_for = Some(v()?.parse().map_err(|_| USAGE)?),
            "--spin" => a.spin = true,
            s if s.starts_with("--") => return Err(USAGE.into()),
            part => a.file = Some(part.into()),
        }
    }
    Ok(a)
}

fn pct(mut v: Vec<f64>, p: f64) -> f64 {
    v.sort_by(f64::total_cmp);
    v[((v.len() - 1) as f64 * p) as usize]
}

/// The open Forge part's first driving length, and its value: what a person drags or types.
fn a_length(h: &Headless) -> Option<(forge_lang::error::ParamKey, f64)> {
    let p = h.gui.shell.fg.as_ref()?;
    p.params
        .iter()
        .filter(|r| r.driving() && r.used_by.len() > 1)
        .chain(p.params.iter().filter(|r| r.driving()))
        .find_map(|r| match r.value {
            Some((v, forge_lang::values::Dim::Length)) if v > 0.0 => Some((r.key.clone(), v)),
            _ => None,
        })
}

/// Sets a param of the open Forge part, as its field does.
fn set_length(h: &mut Headless, key: &forge_lang::error::ParamKey, value: f64) -> bool {
    let op = forge_lang::error::Op::SetParam {
        param: key.clone(),
        value: forge_lang::error::Literal {
            value,
            dim: forge_lang::values::Dim::Length,
        },
    };
    h.gui.fg_apply(op).is_ok()
}

/// The Forge part's build and its whole mesh are in.
fn built(g: &forge_render::gui::Gui) -> bool {
    g.fg.as_ref()
        .is_some_and(|s| s.done == s.seq && s.whole >= s.changed)
}

fn bench(h: &mut Headless) {
    // opening another part: no frame waits for it, the one that takes it up is the worst
    h.gui.open("bracket");
    let (mut worst, start) = (0.0f64, std::time::Instant::now());
    while h.gui.loading() && start.elapsed().as_secs() < 30 {
        let t = std::time::Instant::now();
        h.step();
        worst = worst.max(t.elapsed().as_secs_f64() * 1e3);
    }
    let t = std::time::Instant::now();
    h.step();
    worst = worst.max(t.elapsed().as_secs_f64() * 1e3);
    println!("worst frame while a part opens: {worst:.2} ms");
    // what a first look costs: each dialog's and menu's first frames against its second time
    let timed = |h: &mut Headless, name: &str, open: &dyn Fn(&mut Headless), shut: &dyn Fn(&mut Headless)| {
        let mut cost = [0.0f64; 2];
        for c in &mut cost {
            open(h);
            for _ in 0..3 {
                let o = h.step();
                *c = c.max(o.times.ui + o.times.tess + o.times.draw);
            }
            shut(h);
            for _ in 0..2 {
                h.step();
            }
        }
        println!("first look at {name}: {:.2} ms, again {:.2} ms", cost[0], cost[1]);
    };
    // a commit's frame: what taking in the new part costs, by what it is
    for part in ["bracket", "gearbox"] {
        h.gui.open(part);
        h.settle();
        for _ in 0..20 {
            h.step();
        }
        let Some((key, v)) = a_length(h) else {
            continue;
        };
        let start = std::time::Instant::now();
        if !set_length(h, &key, v * 1.02) {
            continue;
        }
        let (mut worst, mut ui, mut view, mut tess, mut draw) = (0.0f64, 0.0f64, 0.0f64, 0.0f64, 0.0f64);
        while start.elapsed().as_secs_f64() < 6.0 {
            let o = h.step();
            let t = o.times;
            if t.events > worst {
                worst = t.events;
            }
            ui = ui.max(t.ui);
            view = view.max(t.view);
            tess = tess.max(t.tess);
            draw = draw.max(t.draw);
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        println!(
            "a commit on {part}: worst worker's answers {worst:.2}, ui {ui:.2}, view {view:.2}, tess {tess:.2}, draw {draw:.2} ms"
        );
    }
    use forge_render::shell::Action as A;
    let shut: &dyn Fn(&mut Headless) = &|h| h.gui.shell.out.push(A::DialogCancel);
    for kind in ["extrude", "hole", "thread", "fillet", "pattern", "coil"] {
        let kind: &'static str = kind;
        timed(h, kind, &move |h| h.gui.shell.out.push(A::NewFeature(kind)), shut);
    }
    timed(
        h,
        "marking menu",
        &|h| {
            let c = h.gui.shell.view_rect.center();
            h.gui.shell.marking = Some(c);
        },
        &|h| h.gui.shell.marking = None,
    );
    timed(h, "Sketch tab", &|h| h.gui.shell.tab = 1, &|h| {
        h.gui.shell.tab = 0
    });
    timed(h, "Manage tab", &|h| h.gui.shell.tab = 4, &|h| {
        h.gui.shell.tab = 0
    });

    let now = forge_render::viewer::now_ms;
    let names: Vec<String> = h
        .gui
        .shell
        .fg
        .as_ref()
        .map(|p| forge_render::shell::fg::tree_rows(&p.feats))
        .unwrap_or_default()
        .iter()
        .map(|r| format!("fg:row:{}", r.key))
        .collect();
    let report = |what: &str, v: Vec<f64>| {
        println!(
            "{what}: p50 {:.2} p95 {:.2} max {:.2} ms",
            pct(v.clone(), 0.5),
            pct(v.clone(), 0.95),
            pct(v, 1.0)
        );
    };
    let mut clicks = Vec::new();
    for k in 0..200 {
        let name = &names[k % names.len().max(1)];
        h.click(name);
        let t = now();
        h.step();
        clicks.push(now() - t);
    }
    report("click tree row to GPU done", clicks);
    let mut tabs = Vec::new();
    for k in 0..200 {
        h.click(&format!("tab:{}", forge_render::shell::TABS[k % 5]));
        let t = now();
        h.step();
        tabs.push(now() - t);
    }
    report("click ribbon tab to GPU done", tabs);
    let mut orbit = Vec::new();
    for k in 0..200 {
        if let Some(v) = &mut h.gui.view {
            v.nav.camera.yaw += 0.01;
            v.mark_dirty();
        }
        let t = now();
        let o = h.step();
        assert!(o.times.view_drawn, "frame {k}");
        orbit.push(now() - t);
    }
    report("orbit frame, chrome and viewport, GPU done", orbit);
    // a number set again and again, as a drag of its field would: each to the frame with its shape
    if let Some((key, v)) = a_length(h) {
        let mut set = Vec::new();
        for k in 0..60 {
            let x = v * (1.0 + 0.02 * forge_math::dmath::sin(k as f64 * 0.21));
            let t = now();
            if !set_length(h, &key, x) {
                continue;
            }
            let seq = h.gui.fg.as_ref().map_or(0, |s| s.seq);
            // its shape on screen: the frame drawn after the faces it changed came
            let mut shown = None;
            while shown.is_none() && now() - t < 20_000.0 {
                let changed = h.gui.fg.as_ref().is_some_and(|s| s.changed >= seq);
                if h.step().times.view_drawn && changed {
                    shown = Some(now() - t);
                }
                std::thread::sleep(std::time::Duration::from_micros(200));
            }
            set.extend(shown);
            // the checks and the whole mesh after it, before the next value
            while !built(&h.gui) && now() - t < 20_000.0 {
                h.step();
                std::thread::sleep(std::time::Duration::from_micros(200));
            }
        }
        if !set.is_empty() {
            report("set a number: the edit to the frame with its shape", set);
        }
    }
    let o = h.step();
    let o2 = h.step();
    println!(
        "idle: asks to draw again {:?} then {:?}; viewport drawn {} ",
        o.again_in, o2.again_in, o2.times.view_drawn
    );
}

/// A new sketch on the open Forge part's XY plane, as a click on the plane starts it, squared on.
fn xy_sketch(h: &mut Headless) -> Result<(), String> {
    use forge_render::shell::sketching::{SketchFor, SketchMode};
    if h.gui.fg.is_none() {
        return Err("no Forge part open to sketch on".into());
    }
    let Some(forge_lang::eval::Value::Plane(p)) = forge_lang::builtins::constant("xy") else {
        return Err("no xy plane".into());
    };
    let mut m = SketchMode::new(SketchFor::New, "xy".into(), p.frame, Vec::new());
    m.units = "mm";
    h.gui.shell.sketch = Some(m);
    h.gui.shell.tab = 1;
    h.step();
    h.gui.shell.out.push(forge_render::shell::Action::LookAt);
    h.until(|g| g.shell.sketch.is_some());
    Ok(())
}

/// The pointer to a place in the window, and frames till the view's pick there is back.
fn hover(h: &mut Headless, x: f32, y: f32) {
    h.move_to(x, y);
    for _ in 0..200 {
        h.step();
        std::thread::sleep(std::time::Duration::from_millis(5));
        if h.gui.view.as_ref().is_none_or(|v| !v.nav.pick_pending()) {
            break;
        }
    }
    for _ in 0..3 {
        h.step();
    }
}

/// A step's frames: the whole UI-thread frame, then its parts as the app times them.
fn frame_report(step: &str, log: &[[f64; 5]]) {
    for (k, what) in ["frame", "ui", "tess", "view", "draw"].iter().enumerate() {
        let v: Vec<f64> = log.iter().map(|r| r[k]).collect();
        println!(
            "{}",
            forge_render::bench::report_split(&format!("{step} {what}"), &v)
        );
    }
}

fn wait(h: &mut Headless) {
    let t = std::time::Instant::now();
    while t.elapsed().as_secs() < 900 {
        h.step();
        let busy = h.gui.fg.as_ref().is_some_and(|s| s.done != s.seq)
            || h.gui.shell.drawing.as_ref().is_some_and(|d| d.busy)
            || h.gui
                .shell
                .fg
                .as_ref()
                .and_then(|p| p.asm.as_ref())
                .is_some_and(|a| a.checking)
            || h.gui.agent_busy()
            || h.gui
                .shell
                .fg
                .as_ref()
                .is_some_and(|p| p.thermo.asm_part.is_some() && p.thermos.is_empty())
            || h.gui.fg_walls.first().is_some_and(|g| g.working())
            || h.gui.shell.inspect.physical_busy
            || h.gui.shell.inspect.measure.as_ref().is_some_and(|m| m.busy);
        if !busy {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    // and what animates (the exploded view) the time it takes
    for _ in 0..40 {
        h.step();
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}

fn main() {
    // Claude Code's way to the app's own tools: stdio to this app's socket
    let argv: Vec<String> = std::env::args().collect();
    if argv.get(1).map(String::as_str) == Some("--mcp-bridge") {
        let r = forge_render::agent::mcp::bridge(argv.get(2).map_or("", String::as_str));
        if let Err(e) = r {
            eprintln!("forge-app --mcp-bridge: {e}");
            std::process::exit(1);
        }
        return;
    }
    if let Err(e) = run() {
        eprintln!("{e}");
        std::process::exit(1);
    }
}

fn run() -> Result<(), String> {
    let a = args()?;
    if a.shot.is_none() && !a.bench && a.photo.is_none() && a.record.is_none() {
        return forge_render::app::run(
            a.file,
            a.env,
            (a.size.0 as f64, a.size.1 as f64),
            a.times,
            a.present,
            a.run_for,
            a.spin,
        );
    }
    let mut h = Headless::new(a.size, a.scale)?;
    let base = match &a.settings {
        Some(f) => forge_render::shell::settings::Settings::from_toml(
            &forge_dirs::fs::read_to_string(f).map_err(|e| format!("{f}: {e}"))?,
        ),
        None => Default::default(),
    };
    let mut settings = forge_render::shell::settings::Settings {
        dark: !a.light,
        pastel: a.pastel || base.pastel,
        ..base
    };
    if let Some(b) = &a.background {
        use forge_render::render::Backdrop;
        (settings.backdrop, settings.ground_plane) = match b.as_str() {
            "solid" => (Backdrop::Solid, false),
            "gradient" => (Backdrop::Gradient, false),
            _ => (Backdrop::Gradient, true),
        };
    }
    h.gui.shell.use_settings(settings);
    h.gui.shell.tab = a.tab;
    h.step();
    h.gui.open(a.file.as_deref().unwrap_or("bracket"));
    h.settle();
    for _ in 0..5 {
        h.step();
    }
    // a drawing opens on its first tab: the one asked for after
    h.gui.shell.tab = a.tab;
    if let Some(e) = &a.env {
        h.gui.env_asked = Some(e.clone());
        h.settle();
        for _ in 0..5 {
            h.step();
        }
    }
    for (k, step) in a.steps.iter().enumerate() {
        if a.frame_log {
            if let Some(log) = h.frame_log.take()
                && !log.is_empty()
            {
                frame_report(&format!("step {k}"), &log);
            }
            h.frame_log = Some(Vec::new());
        }
        let (right, c) = match step {
            Step::Click(c) | Step::DoubleClick(c) => (false, c),
            Step::RightClick(c) => (true, c),
            Step::Wait => {
                wait(&mut h);
                continue;
            }
            Step::NewDrawing => {
                h.gui.shell.out.push(forge_render::shell::Action::NewDrawing);
                h.step();
                h.step();
                continue;
            }
            Step::Open(f) => {
                h.gui.open(f);
                wait(&mut h);
                for _ in 0..5 {
                    h.step();
                }
                continue;
            }
            Step::Doc(k) => {
                h.gui.activate(*k);
                wait(&mut h);
                for _ in 0..5 {
                    h.step();
                }
                continue;
            }
            Step::Type(t) => {
                h.text(t);
                h.step();
                h.step();
                continue;
            }
            Step::Key(k) => {
                // a name (enter, escape, ...), or a key as Settings writes it: M, Ctrl+Z, F6
                let key = match k.as_str() {
                    "enter" => Some(egui::Key::Enter),
                    "escape" => Some(egui::Key::Escape),
                    "tab" => Some(egui::Key::Tab),
                    "delete" => Some(egui::Key::Delete),
                    "backspace" => Some(egui::Key::Backspace),
                    _ => None,
                };
                match key.map(|key| (key, egui::Modifiers::NONE)).or_else(|| {
                    forge_render::bindings::Chord::parse(k).map(|c| {
                        let mut m = egui::Modifiers::NONE;
                        m.ctrl = c.ctrl;
                        m.command = c.ctrl;
                        m.shift = c.shift;
                        m.alt = c.alt;
                        (c.key, m)
                    })
                }) {
                    Some((key, m)) => h.key_with(key, m),
                    None => return Err(format!("no key {k}")),
                }
                h.step();
                h.step();
                continue;
            }
            Step::Hover(x, y) => {
                hover(&mut h, *x, *y);
                continue;
            }
            Step::Set(name, v) => {
                let key = h.gui.shell.fg.as_ref().and_then(|p| {
                    p.params
                        .iter()
                        .find(|r| r.key.name == *name)
                        .map(|r| r.key.clone())
                });
                let Some(key) = key else {
                    return Err(format!("no param {name}"));
                };
                if !set_length(&mut h, &key, *v) {
                    return Err(format!("{name} = {v} refused"));
                }
                h.step();
                continue;
            }
            Step::Sleep(secs) => {
                let t = std::time::Instant::now();
                while t.elapsed().as_secs_f32() < *secs {
                    h.step();
                    std::thread::sleep(std::time::Duration::from_millis(8));
                }
                continue;
            }
            Step::KeyDown(k) | Step::KeyUp(k) => {
                let Some(c) = forge_render::bindings::Chord::parse(k) else {
                    return Err(format!("no key {k}"));
                };
                let mut m = egui::Modifiers::NONE;
                m.ctrl = c.ctrl;
                m.command = c.ctrl;
                m.shift = c.shift;
                m.alt = c.alt;
                h.key_event(c.key, m, matches!(step, Step::KeyDown(_)));
                h.step();
                h.step();
                continue;
            }
            Step::ClickAt(x, y) => {
                hover(&mut h, *x, *y);
                h.button(true);
                h.step();
                h.button(false);
                for _ in 0..4 {
                    h.step();
                }
                continue;
            }
            Step::Drag(x, y, x2, y2) | Step::DragHold(x, y, x2, y2) => {
                hover(&mut h, *x, *y);
                h.button(true);
                h.step();
                for k in 1..=10 {
                    let t = k as f32 / 10.0;
                    h.move_to(x + (x2 - x) * t, y + (y2 - y) * t);
                    h.step();
                }
                if matches!(step, Step::Drag(..)) {
                    h.button(false);
                }
                for _ in 0..4 {
                    h.step();
                }
                continue;
            }
            Step::Snap(f) => {
                for _ in 0..3 {
                    h.step();
                }
                forge_dirs::fs::write(f, h.ppm()).map_err(|e| e.to_string())?;
                continue;
            }
            Step::View(yaw, pitch) => {
                if let Some(v) = &mut h.gui.view {
                    v.nav.camera.yaw = *yaw;
                    v.nav.camera.pitch = *pitch;
                    v.mark_dirty();
                }
                for _ in 0..3 {
                    h.step();
                }
                continue;
            }
            Step::Wheel(x, y, dy) => {
                h.move_to(*x, *y);
                h.step();
                h.wheel(*dy);
                for _ in 0..30 {
                    h.step();
                }
                continue;
            }
            Step::Zoom(f) => {
                if let Some(v) = &mut h.gui.view {
                    v.nav.camera.dist *= *f;
                    v.mark_dirty();
                }
                for _ in 0..3 {
                    h.step();
                }
                continue;
            }
            Step::Home => {
                if let Some(v) = &mut h.gui.view {
                    v.nav.home(&v.scene);
                    v.mark_dirty();
                }
                // the camera's move there takes its time
                for _ in 0..60 {
                    h.step();
                    std::thread::sleep(std::time::Duration::from_millis(10));
                }
                continue;
            }
            Step::StartSketch => {
                xy_sketch(&mut h)?;
                for _ in 0..60 {
                    h.step();
                    std::thread::sleep(std::time::Duration::from_millis(5));
                }
                for _ in 0..20 {
                    h.step();
                }
                continue;
            }
            Step::Rest(name, secs) => {
                let Some(r) = h.placed(name) else {
                    return Err(format!("nothing called {name}"));
                };
                h.move_to(r.center().x, r.center().y);
                for _ in 0..(secs * 60.0) as usize {
                    h.step();
                }
                continue;
            }
            Step::Save => {
                h.gui.shell.fg_command(forge_render::shell::FgCmd::Save);
                h.step();
                h.step();
                continue;
            }
        };
        // by its name, or the first whose name starts so
        let found = h.placed(c).or_else(|| {
            h.gui
                .shell
                .places
                .iter()
                .find(|p| p.0.starts_with(c.as_str()))
                .map(|p| p.1)
        });
        let Some(r) = found else {
            return Err(format!("nothing called {c}"));
        };
        h.move_to(r.center().x, r.center().y);
        h.step();
        if right {
            h.right_click_here();
        } else {
            h.button(true);
            h.step();
            h.button(false);
            if matches!(step, Step::DoubleClick(_)) {
                h.step();
                h.button(true);
                h.step();
                h.button(false);
            }
        }
        h.step();
        h.step();
    }
    if let Some(log) = h.frame_log.take()
        && !log.is_empty()
    {
        frame_report("last step", &log);
    }
    if let Some(s) = &a.select
        && !h.click(&format!("fg:row:{s}"))
    {
        return Err(format!("no browser row {s}"));
    }
    h.step();
    h.step();
    for _ in 0..3 {
        h.step();
    }
    if let (Some((yaw, pitch)), Some(v)) = (a.view, &mut h.gui.view) {
        v.nav.camera.yaw = yaw;
        v.nav.camera.pitch = pitch;
        v.mark_dirty();
        h.step();
        h.step();
    }
    if let Some(name) = &a.edit {
        // a sketch block, in sketch mode
        let Some(p) = &mut h.gui.shell.fg else {
            return Err("no Forge part open".into());
        };
        if !p.feats.iter().any(|f| f.id == *name && f.kind == "sketch") {
            return Err(format!("no sketch {name}"));
        }
        p.out
            .push(forge_render::shell::fg::FgAct::EditSketch(name.clone()));
        h.until(|g| g.shell.sketch.is_some());
        for _ in 0..40 {
            h.step();
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }
    if let Some(text) = &a.sketch {
        // on the XY plane, with these Forge sketch statements
        let rows = forge_render::shell::fgsketch::read(&text.replace(';', "\n"))
            .map_err(|e| format!("--sketch: {}", e.text()))?;
        xy_sketch(&mut h)?;
        if let Some(m) = &mut h.gui.shell.sketch {
            for r in rows {
                m.add(r);
            }
        }
        for _ in 0..40 {
            h.step();
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }
    if let (Some((tool, x, y)), Some(m)) = (&a.draw, &mut h.gui.shell.sketch) {
        use forge_render::shell::sketching::SkTool as T;
        m.set_tool(Some(match tool.as_str() {
            "rect" => T::Rectangle,
            "circle" => T::Circle,
            "arc" => T::Arc,
            _ => T::Line,
        }));
        m.click((*x, *y), 0.0);
    }
    if let Some((x, y)) = a.at {
        h.move_to(x, y);
        for _ in 0..3 {
            h.step();
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }
    if a.marking {
        h.gui.shell.marking = Some(h.gui.shell.view_rect.center());
        for _ in 0..3 {
            h.step();
        }
        let c = h.gui.shell.view_rect.center();
        h.move_to(c.x + 40.0, c.y - 40.0);
        for _ in 0..3 {
            h.step();
        }
    }
    if a.bench {
        bench(&mut h);
    }
    if let Some(s) = &a.shot {
        forge_dirs::fs::write(s, h.ppm()).map_err(|e| e.to_string())?;
    }
    capture(&mut h, &a)
}

/// `--photo`, `--record`: the Capture group's work (gui_record.rs) to the file named, waited out.
fn capture(h: &mut Headless, a: &Args) -> Result<(), String> {
    use forge_render::shell::capture::{Capture, Format, Size};
    for (out, ask) in [(&a.photo, Capture::Photo), (&a.record, Capture::Record)] {
        let Some(out) = out else { continue };
        let c = &mut h.gui.shell.capture;
        let size = a.out_size.map_or(Size::Window, |(w, h)| Size::Custom(w, h));
        (c.photo_size, c.size, c.fps) = (size, size, a.fps.max(1));
        c.orbit_seconds = a.seconds.unwrap_or(12.0);
        c.path = a.path.clone();
        c.format = if a.frames { Format::Frames } else { Format::Mp4 };
        c.out = Some(out.clone());
        c.asks.push(ask);
        h.step();
        let mut shown = 0;
        while h.gui.capture_busy() {
            h.step();
            if let Some((k, n)) = h.gui.shell.capture.recording
                && k >= shown
            {
                eprint!("\rframe {k} of {n}");
                shown = k + n.div_ceil(20).max(1);
            }
        }
        let said = &h.gui.shell.capture.last;
        if a.record.is_some() && ask == Capture::Record {
            eprintln!();
        }
        if said.starts_with("Couldn't") || said.is_empty() {
            return Err(format!("{out}: {said}"));
        }
        println!("{said}");
    }
    Ok(())
}
