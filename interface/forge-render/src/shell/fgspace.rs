//! Drawing a sketch in space (`sketch NAME(on: space)`) in the view: a chain of lines placed by
//! clicks. A click lands on the active plane through the last point (Tab turns it: XY, YZ, ZX;
//! the first point on the part's origin plane), or, with X, Y or Z held as a lock, on that axis
//! through the last point. Each line keeps its length, and its lock as `along(l, X)`. Finish
//! writes the block (its numbers as params, the first point fixed) as one typed AddFeature op;
//! Esc lets go of a lock first, then cancels with nothing written.

use super::Shell;
use egui::{Color32, Pos2, Stroke, vec2};

/// A sketch in space being drawn.
#[derive(Clone, Debug, PartialEq)]
pub struct SpaceDraw {
    /// The block's name (`sk3d1`).
    pub id: String,
    /// The points placed, in the part's frame.
    pub pts: Vec<[f64; 3]>,
    /// Each line's lock (an axis), from the point before it.
    pub locks: Vec<Option<char>>,
    /// The plane clicks land on: 0 XY, 1 YZ, 2 ZX (its normal z, x, y).
    pub plane: usize,
    /// An axis the next line keeps to.
    pub lock: Option<char>,
    /// Where the next point would go.
    pub hover: Option<[f64; 3]>,
}

const PLANES: [&str; 3] = ["XY", "YZ", "ZX"];

fn axis(c: char) -> [f64; 3] {
    match c {
        'x' => [1.0, 0.0, 0.0],
        'y' => [0.0, 1.0, 0.0],
        _ => [0.0, 0.0, 1.0],
    }
}

fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn tidy(v: f64) -> f64 {
    (v * 10.0).round() / 10.0
}

fn num(v: f64) -> String {
    forge_agent::short(tidy(v))
}

impl SpaceDraw {
    pub fn new(taken: &[String]) -> SpaceDraw {
        let id = (1..)
            .map(|k| format!("sk3d{k}"))
            .find(|n| !taken.contains(n))
            .expect("a free name");
        SpaceDraw {
            id,
            pts: vec![],
            locks: vec![],
            plane: 0,
            lock: None,
            hover: None,
        }
    }

    /// The plane's normal.
    fn normal(&self) -> [f64; 3] {
        match self.plane {
            0 => [0.0, 0.0, 1.0],
            1 => [1.0, 0.0, 0.0],
            _ => [0.0, 1.0, 0.0],
        }
    }

    /// Where a ray (from `eye` along `d`) puts the next point: on the lock's axis through the
    /// last point, nearest the ray; else where it meets the active plane through the last point.
    pub fn place(&self, eye: [f64; 3], d: [f64; 3]) -> Option<[f64; 3]> {
        let from = self.pts.last().copied().unwrap_or([0.0; 3]);
        let p = match (self.lock, self.pts.last()) {
            (Some(c), Some(_)) => {
                // the closest points of two lines: the axis and the ray
                let u = axis(c);
                let w = sub(from, eye);
                let (a, b, cc) = (dot(u, u), dot(u, d), dot(d, d));
                let (dd, e) = (dot(u, w), dot(d, w));
                let den = a * cc - b * b;
                if den.abs() < 1e-12 {
                    return None;
                }
                let s = (b * e - cc * dd) / den;
                [from[0] + u[0] * s, from[1] + u[1] * s, from[2] + u[2] * s]
            }
            _ => {
                let n = self.normal();
                let den = dot(d, n);
                if den.abs() < 1e-9 {
                    return None;
                }
                let s = dot(sub(from, eye), n) / den;
                if s < 0.0 {
                    return None;
                }
                [eye[0] + d[0] * s, eye[1] + d[1] * s, eye[2] + d[2] * s]
            }
        };
        Some(p.map(tidy))
    }

    pub fn click(&mut self, p: [f64; 3]) {
        if self
            .pts
            .last()
            .is_some_and(|q| sub(p, *q).iter().all(|v| v.abs() < 1e-9))
        {
            return;
        }
        if !self.pts.is_empty() {
            self.locks.push(self.lock);
        }
        self.pts.push(p);
    }

    /// The Forge it writes: its numbers as params above the block, the first point fixed, each
    /// line with its length and its lock.
    pub fn text(&self) -> Option<String> {
        if self.pts.len() < 2 {
            return None;
        }
        let id = &self.id;
        let mut params = String::new();
        let mut rows = vec![];
        for (k, p) in self.pts.iter().enumerate() {
            let n = k + 1;
            for (c, v) in ['x', 'y', 'z'].iter().zip(p) {
                params += &format!("param {id}.{c}{n} = {}\n", num(*v));
            }
            let word = if k == 0 { "pt3" } else { "near3" };
            rows.push(format!("p{n} = {word}(x{n}, y{n}, z{n})"));
        }
        for (k, lock) in self.locks.iter().enumerate() {
            let (a, b) = (k + 1, k + 2);
            rows.push(format!("l{a} = line(p{a}, p{b})"));
            let d = sub(self.pts[k + 1], self.pts[k]);
            params += &format!("param {id}.d{a} = {}\n", num(dot(d, d).sqrt()));
            rows.push(format!("distance(l{a}, d{a})"));
            if let Some(c) = lock {
                rows.push(format!("along(l{a}, {})", c.to_ascii_uppercase()));
            }
        }
        Some(format!(
            "{params}sketch {id}(on: space) {{\n{}}}\n",
            rows.iter().map(|r| format!("  {r}\n")).collect::<String>()
        ))
    }

    /// The status line's words.
    pub fn words(&self) -> String {
        let lock = self
            .lock
            .map_or(String::new(), |c| format!(" · along {}", c.to_ascii_uppercase()));
        let n = self.pts.len();
        let lines = n.saturating_sub(1);
        format!(
            "3D sketch {} · plane {}{lock} · {lines} line{} · click to place, Tab turns the plane, X Y Z lock an axis, Enter finishes",
            self.id,
            PLANES[self.plane],
            if lines == 1 { "" } else { "s" }
        )
    }
}

impl Shell {
    /// The 3D sketch being drawn: its chain, the next line from the pointer, the keys.
    pub(super) fn space_ui(&mut self, ctx: &egui::Context) {
        let Some(mut d) = self.space_draw.take() else {
            return;
        };
        let Some((camera, size)) = self.camera else {
            self.space_draw = Some(d);
            return;
        };
        let (view, ppp, t) = (self.view_rect, ctx.pixels_per_point(), self.theme);
        let screen = |w: [f64; 3]| {
            camera
                .pixel_of([w[0] as f32, w[1] as f32, w[2] as f32], size.0, size.1)
                .map(|px| view.min + vec2(px.0, px.1) / ppp)
        };
        // keys: a lock, the plane, Enter, Esc
        if !ctx.egui_wants_keyboard_input() {
            for (key, c) in [(egui::Key::X, 'x'), (egui::Key::Y, 'y'), (egui::Key::Z, 'z')] {
                if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, key)) {
                    d.lock = if d.lock == Some(c) { None } else { Some(c) };
                }
            }
            if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Tab)) {
                d.plane = (d.plane + 1) % 3;
            }
            if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Enter)) {
                self.space_draw = Some(d);
                self.out.push(super::Action::FinishSketch3d);
                return;
            }
        }
        let pointer = ctx.pointer_hover_pos().filter(|p| {
            view.contains(*p)
                && ctx
                    .layer_id_at(*p)
                    .is_none_or(|l| l.order == egui::Order::Background)
        });
        d.hover = pointer.and_then(|at| {
            let px = ((at.x - view.min.x) * ppp, (at.y - view.min.y) * ppp);
            let eye = camera.eye();
            let through = camera.point_at(px, camera.dist, size.0, size.1);
            let dir = [0, 1, 2].map(|k| (through[k] - eye[k]) as f64);
            d.place(eye.map(|v| v as f64), dir)
        });
        // the press is the sketch's, not the view's
        if pointer.is_some() {
            self.view_blocks.push(view);
        }
        if pointer.is_some()
            && ctx.input(|i| i.pointer.primary_clicked())
            && let Some(p) = d.hover
        {
            d.click(p);
        }
        let p = ctx
            .layer_painter(egui::LayerId::background())
            .with_clip_rect(view);
        let line = Stroke::new(2.0, t.sketch);
        let pts: Vec<Option<Pos2>> = d.pts.iter().map(|w| screen(*w)).collect();
        for w in pts.windows(2) {
            if let [Some(a), Some(b)] = w {
                p.line_segment([*a, *b], line);
            }
        }
        for q in pts.iter().flatten() {
            p.circle_filled(*q, 3.0, t.sketch);
        }
        // the next line, and the triad at the last point (its lock lit)
        if let (Some(last), Some(h)) = (d.pts.last(), d.hover)
            && let (Some(a), Some(b)) = (screen(*last), screen(h))
        {
            p.extend(egui::Shape::dashed_line(
                &[a, b],
                Stroke::new(1.5, t.focus),
                6.0,
                4.0,
            ));
        }
        if let Some(h) = d.hover.and_then(screen) {
            p.circle_stroke(h, 5.0, Stroke::new(1.5, t.focus));
        }
        if let Some(last) = d.pts.last().copied() {
            let colours = [
                ('x', Color32::from_rgb(220, 70, 70)),
                ('y', Color32::from_rgb(70, 180, 90)),
                ('z', Color32::from_rgb(70, 120, 230)),
            ];
            for (c, col) in colours {
                let u = axis(c);
                let tip = [
                    last[0] + u[0] * 10.0,
                    last[1] + u[1] * 10.0,
                    last[2] + u[2] * 10.0,
                ];
                if let (Some(a), Some(b)) = (screen(last), screen(tip)) {
                    let w = if d.lock == Some(c) { 3.0 } else { 1.5 };
                    p.line_segment([a, b], Stroke::new(w, col));
                }
            }
        }
        self.status = d.words();
        self.space_draw = Some(d);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_chain_placed_on_planes_and_axes_writes_its_block() {
        let mut d = SpaceDraw::new(&["sk3d1".into()]);
        assert_eq!(d.id, "sk3d2");
        // looking straight down at the XY plane from above (0, 0, 100)
        let p = d.place([10.0, 5.0, 100.0], [0.0, 0.0, -1.0]).unwrap();
        assert_eq!(p, [10.0, 5.0, 0.0]);
        d.click(p);
        d.lock = Some('x');
        // the ray off to the side: the point on the x axis through the last one nearest it
        let q = d.place([60.0, 30.0, 100.0], [0.0, 0.0, -1.0]).unwrap();
        assert_eq!(q, [60.0, 5.0, 0.0]);
        d.click(q);
        d.lock = Some('z');
        let r = d.place([60.0, -100.0, 40.0], [0.0, 1.0, 0.0]).unwrap();
        assert_eq!(r, [60.0, 5.0, 40.0]);
        d.click(r);
        let text = d.text().unwrap();
        assert!(text.contains("param sk3d2.x1 = 10\n"), "{text}");
        assert!(
            text.contains("  p1 = pt3(x1, y1, z1)\n  p2 = near3(x2, y2, z2)\n"),
            "{text}"
        );
        assert!(
            text.contains("  l1 = line(p1, p2)\n  distance(l1, d1)\n  along(l1, X)\n"),
            "{text}"
        );
        assert!(text.contains("  along(l2, Z)\n"), "{text}");
        assert!(text.contains("param sk3d2.d2 = 40\n"), "{text}");
        let r = forge_lang::run(&text, Default::default(), Default::default()).0;
        assert!(r.errors.is_empty(), "{text}\n{:?}", r.errors);
        // first point fixed, both lines along an axis with a length: nothing left free
        assert!(
            !r.warnings
                .iter()
                .any(|w| format!("{w:?}").contains("UnderConstrained")),
            "{:?}",
            r.warnings
        );
    }
}
