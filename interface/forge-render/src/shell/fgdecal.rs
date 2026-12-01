//! A selected decal's handles on the model (research/render/decal.md): its outline on the face, a
//! centre to drag it across the face, a corner to scale it (its aspect kept) and a knob to turn
//! it. Dragged, the part is previewed with the new numbers (the file's text kept); let go, they
//! are written, one undo step: a param the call reads by name is set (`SetParam`), else the
//! decal gets a param of its own and reads it (`AddLocalParam`, `SetArg`), so numbers stay in
//! params as the language wants.

use super::fg::{FgAct, ParamRow};
use super::{Shell, theme};
use crate::camera::Camera;
use egui::{Rect, Sense, Stroke, pos2, vec2};
use forge_lang::decal::{DecalOut, Map};
use forge_lang::error::{Literal, Op, ParamKey};
use forge_lang::syntax::Seg;
use forge_lang::values::Dim;
use forge_math::{Point3, Vec3};

/// What a grip changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Grip {
    Move,
    Size,
    Turn,
}

#[derive(Clone, Debug, PartialEq)]
pub struct DecalHandles {
    /// The decal, as the build it was found on made it.
    pub out: DecalOut,
    pub key: u64,
    /// Its numbers as dragged so far.
    pub now: DecalOut,
    pub drag: Option<(Grip, Point3)>,
}

fn p3(a: [f64; 3]) -> Point3 {
    Point3::new(a[0], a[1], a[2])
}

/// Where the pixel's ray meets the plane through `at` square to `n`.
pub fn on_plane(c: &Camera, size: (u32, u32), px: (f32, f32), at: Point3, n: Vec3) -> Option<Point3> {
    let a = c.point_at(px, c.dist * 0.5, size.0, size.1);
    let b = c.point_at(px, c.dist, size.0, size.1);
    let o = p3(a.map(f64::from));
    let d = p3(b.map(f64::from)) - o;
    let dn = d.dot(n);
    if dn.abs() < 1e-12 {
        return None;
    }
    let t = (at - o).dot(n) / dn;
    Some(o + d * t)
}

/// The plane the grips move in: the decal's own (planar), else the tangent plane at its centre.
pub fn grip_plane(d: &DecalOut) -> (Point3, Vec3) {
    let c = d.centre();
    match d.map {
        Map::Planar => (c, d.frame.z().get()),
        Map::Cylinder { .. } => {
            let f = &d.frame;
            let a = d.at[0];
            (
                c,
                f.x().get() * forge_math::dmath::cos(a) + f.y().get() * forge_math::dmath::sin(a),
            )
        }
    }
}

/// The image's right and up across the face at its centre, turned as it is.
pub fn axes(d: &DecalOut) -> (Vec3, Vec3) {
    let f = &d.frame;
    let (x, y) = match d.map {
        Map::Planar => (f.x().get(), f.y().get()),
        Map::Cylinder { .. } => {
            let a = d.at[0];
            (
                f.y().get() * forge_math::dmath::cos(a) - f.x().get() * forge_math::dmath::sin(a),
                f.z().get(),
            )
        }
    };
    let (c, s) = (forge_math::dmath::cos(d.rotate), forge_math::dmath::sin(d.rotate));
    (x * c + y * s, y * c - x * s)
}

/// The decal moved by `by` across the face, its corner pulled to `corner`, or turned to point
/// at `knob`: the numbers that would draw it so.
pub fn dragged(start: &DecalOut, grip: Grip, from: Point3, to: Point3) -> DecalOut {
    let mut d = start.clone();
    let c = start.centre();
    match grip {
        Grip::Move => {
            let by = to - from;
            match start.map {
                Map::Planar => d.frame = start.frame.with_origin(start.frame.origin + by),
                Map::Cylinder { radius } => {
                    let (n_at, _) = (start.at, ());
                    let f = &start.frame;
                    let tangent = f.y().get() * forge_math::dmath::cos(n_at[0])
                        - f.x().get() * forge_math::dmath::sin(n_at[0]);
                    d.at = [
                        n_at[0] + by.dot(tangent) / radius.max(1e-9),
                        n_at[1] + by.dot(f.z().get()),
                    ];
                }
            }
        }
        Grip::Size => {
            // the corner's distance from the centre, along the image's own diagonal
            let (x, y) = axes(start);
            let q = to - c;
            let half = [start.size[0] * 0.5, start.size[1] * 0.5];
            // the grip is the bottom right corner: (+w/2, -h/2)
            let s = (q.dot(x) * half[0] - q.dot(y) * half[1]) / (half[0] * half[0] + half[1] * half[1]);
            let s = s.max(0.05);
            d.size = [start.size[0] * s, start.size[1] * s];
        }
        Grip::Turn => {
            let (x, y) = axes(start);
            let q = to - c;
            let a = forge_math::dmath::atan2(q.dot(x), q.dot(y));
            // the knob stands above the centre: straight up is no turn
            d.rotate = start.rotate - a;
        }
    }
    d
}

/// The numbers to write for what changed from `was` to `now`: the call's arg set where it reads
/// a param by name, else a param of the decal's own read by the arg.
pub fn ops(src: &str, params: &[ParamRow], was: &DecalOut, now: &DecalOut) -> Vec<Op> {
    let id = &now.id;
    let args = super::sheet::call_args(src, id).map(|x| x.1).unwrap_or_default();
    let arg = |name: &str| args.iter().find(|a| a.0 == name).map(|a| a.1.trim().to_string());
    // a bare name the call reads: the decal's own param, else a shared one
    let param_of = |text: &str| -> Option<ParamKey> {
        let own = ParamKey::parse(&format!("{id}.{text}"))?;
        let shared = ParamKey::parse(text)?;
        params
            .iter()
            .find(|p| p.key == own)
            .or_else(|| params.iter().find(|p| p.key == shared))
            .map(|p| p.key.clone())
    };
    let owner = vec![Seg {
        name: id.clone(),
        index: vec![],
    }];
    let has_own = |name: &str| {
        ParamKey::parse(&format!("{id}.{name}")).is_some_and(|k| params.iter().any(|p| p.key == k))
    };
    let lit = |value: f64, dim: Dim| Literal { value, dim };
    let mut out = vec![];
    // one number of an arg read by name, or a param of its own for it
    let one = |argname: &str, own: &str, value: f64, dim: Dim, out: &mut Vec<Op>| {
        if let Some(k) = arg(argname).as_deref().and_then(param_of) {
            out.push(Op::SetParam {
                param: k,
                value: lit(value, dim),
            });
            return;
        }
        let own_key = ParamKey::parse(&format!("{id}.{own}"));
        if has_own(own)
            && let Some(k) = own_key
        {
            out.push(Op::SetParam {
                param: k,
                value: lit(value, dim),
            });
        } else {
            out.push(Op::AddLocalParam {
                feature: owner.clone(),
                name: own.into(),
                value: lit(value, dim),
            });
        }
        out.push(Op::SetArg {
            id: id.clone(),
            arg: argname.into(),
            text: own.into(),
        });
    };
    let near = |a: f64, b: f64| (a - b).abs() < 1e-9;
    if !near(was.size[0], now.size[0]) {
        if arg("height").is_some() {
            one("height", "height", now.size[1], Dim::Length, &mut out);
        } else {
            one("width", "width", now.size[0], Dim::Length, &mut out);
        }
    }
    if !near(was.rotate, now.rotate) {
        let deg = now.rotate.to_degrees().rem_euclid(360.0);
        let deg = if deg > 180.0 { deg - 360.0 } else { deg };
        one("rotate", "turn", deg.to_radians(), Dim::Angle, &mut out);
    }
    let moved = !near(was.frame.origin.distance(now.frame.origin), 0.0)
        || !near(was.at[0], now.at[0])
        || !near(was.at[1], now.at[1]);
    if moved {
        // the centre in the numbers `at` reads: the face's plane's (x, y), or (angle, height)
        let (a, b, da, names) = match now.map {
            Map::Planar => {
                let p = now.plane.unwrap_or(now.frame);
                let q = now.frame.origin - p.origin;
                (
                    q.dot(p.x().get()),
                    q.dot(p.y().get()),
                    Dim::Length,
                    ["at_x", "at_y"],
                )
            }
            Map::Cylinder { .. } => (now.at[0], now.at[1], Dim::Angle, ["at_angle", "at_h"]),
        };
        // `at: (p, q)` reading two params by name: those set
        let pair = arg("at").and_then(|t| {
            let inner = t.strip_prefix('(')?.strip_suffix(')')?;
            let (p, q) = inner.split_once(',')?;
            Some((param_of(p.trim())?, param_of(q.trim())?))
        });
        match pair {
            Some((kp, kq)) => {
                out.push(Op::SetParam {
                    param: kp,
                    value: lit(a, da),
                });
                out.push(Op::SetParam {
                    param: kq,
                    value: lit(b, Dim::Length),
                });
            }
            None => {
                for (name, v, dim) in [(names[0], a, da), (names[1], b, Dim::Length)] {
                    match ParamKey::parse(&format!("{id}.{name}")).filter(|_| has_own(name)) {
                        Some(k) => out.push(Op::SetParam {
                            param: k,
                            value: lit(v, dim),
                        }),
                        None => out.push(Op::AddLocalParam {
                            feature: owner.clone(),
                            name: name.into(),
                            value: lit(v, dim),
                        }),
                    }
                }
                out.push(Op::SetArg {
                    id: id.clone(),
                    arg: "at".into(),
                    text: format!("({}, {})", names[0], names[1]),
                });
            }
        }
    }
    out
}

impl Shell {
    /// The selected decal's outline and grips: dragged, the part follows; let go, it's written.
    pub(super) fn fg_decal_ui(&mut self, ctx: &egui::Context) {
        let t = self.theme;
        let Some((camera, size)) = self.camera else { return };
        let Some(mut h) = self.fg_decal.take() else { return };
        let ppp = ctx.pixels_per_point();
        let view = self.view_rect;
        let to_screen = |px: (f32, f32)| view.min + vec2(px.0, px.1) / ppp;
        let px_of = |pos: egui::Pos2| ((pos.x - view.min.x) * ppp, (pos.y - view.min.y) * ppp);
        let screen = |p: Point3| {
            camera
                .pixel_of([p.x as f32, p.y as f32, p.z as f32], size.0, size.1)
                .map(to_screen)
        };
        let d = h.now.clone();
        let c = d.centre();
        let (x, y) = axes(&d);
        let (hw, hh) = (d.size[0] * 0.5, d.size[1] * 0.5);
        let corners = [(-hw, hh), (hw, hh), (hw, -hh), (-hw, -hh)].map(|(a, b)| c + x * a + y * b);
        let knob = c + y * (hh * 1.35);
        let (Some(cs), Some(ks), Some(ms)) = (
            corners.iter().map(|p| screen(*p)).collect::<Option<Vec<_>>>(),
            screen(knob),
            screen(c),
        ) else {
            self.fg_decal = Some(h);
            return;
        };
        let (plane_at, plane_n) = grip_plane(&h.out);
        let mut acts: Vec<FgAct> = vec![];
        if h.drag.is_some() && ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            acts.push(FgAct::DimCancel);
            h.drag = None;
            h.now = h.out.clone();
        }
        egui::Area::new(egui::Id::unique("fg-decal-grips"))
            .fixed_pos(view.min)
            .order(egui::Order::Middle)
            .interactable(true)
            .constrain(false)
            .show(ctx, |ui| {
                let p = ui.painter().clone();
                let ink = t.focus;
                p.add(egui::Shape::closed_line(cs.clone(), Stroke::new(1.5, ink)));
                p.line_segment(
                    [pos2((cs[0].x + cs[1].x) * 0.5, (cs[0].y + cs[1].y) * 0.5), ks],
                    Stroke::new(1.0, ink),
                );
                for (grip, at, name, cursor) in [
                    (Grip::Move, ms, "decal:move", egui::CursorIcon::Move),
                    (Grip::Size, cs[2], "decal:size", egui::CursorIcon::ResizeNwSe),
                    (Grip::Turn, ks, "decal:turn", egui::CursorIcon::Alias),
                ] {
                    let r = Rect::from_center_size(at, vec2(18.0, 18.0));
                    let resp = ui
                        .interact(r, ui.scope_id().with(name), Sense::drag())
                        .on_hover_cursor(cursor);
                    self.places.push((name.to_string(), r));
                    self.view_blocks.push(r);
                    let lit = resp.hovered() || resp.dragged();
                    match grip {
                        Grip::Turn => {
                            p.circle_filled(at, if lit { 6.5 } else { 5.0 }, ink);
                        }
                        _ => {
                            let s = if lit { 6.5 } else { 5.0 };
                            p.rect_filled(Rect::from_center_size(at, vec2(s * 2.0, s * 2.0)), 1.0, t.surface);
                            p.rect_stroke(
                                Rect::from_center_size(at, vec2(s * 2.0, s * 2.0)),
                                1.0,
                                Stroke::new(1.5, ink),
                                egui::StrokeKind::Middle,
                            );
                        }
                    }
                    if resp.drag_started()
                        && let Some(pos) = ui.input(|i| i.pointer.press_origin())
                        && let Some(at3) = on_plane(&camera, size, px_of(pos), plane_at, plane_n)
                    {
                        h.drag = Some((grip, at3));
                    }
                    if resp.dragged()
                        && let Some((g, from)) = h.drag
                        && g == grip
                        && let Some(pos) = resp.interact_pointer_pos()
                        && let Some(to) = on_plane(&camera, size, px_of(pos), plane_at, plane_n)
                    {
                        let now = dragged(&h.out, g, from, to);
                        if now != h.now {
                            h.now = now;
                            if let Some(fg) = &self.fg {
                                acts.push(FgAct::DimPreview(ops(&fg.source, &fg.params, &h.out, &h.now)));
                            }
                        }
                    }
                    if resp.drag_stopped() && h.drag.is_some_and(|(g, _)| g == grip) {
                        h.drag = None;
                        if let Some(fg) = &self.fg {
                            let o = ops(&fg.source, &fg.params, &h.out, &h.now);
                            acts.push(if o.is_empty() {
                                FgAct::DimCancel
                            } else {
                                FgAct::DimCommit(o)
                            });
                        }
                    }
                }
                let _ = theme::sans(12.0);
            });
        if let Some(p) = &mut self.fg {
            p.out.extend(acts);
        }
        self.fg_decal = Some(h);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use forge_math::Frame;

    fn decal() -> DecalOut {
        DecalOut {
            id: "logo".into(),
            span: Default::default(),
            file: "logo.png".into(),
            path: None,
            hash: 0,
            px: (100, 50),
            names: vec![],
            faces: vec![0],
            map: Map::Planar,
            frame: Frame::WORLD.with_origin(Point3::new(30.0, 15.0, 6.0)),
            plane: Some(Frame::WORLD.with_origin(Point3::new(0.0, 0.0, 6.0))),
            at: [0.0, 0.0],
            size: [20.0, 10.0],
            rotate: 0.0,
            mirror: false,
            opacity: 1.0,
            reads: vec![],
        }
    }

    fn params(keys: &[&str]) -> Vec<ParamRow> {
        keys.iter()
            .map(|k| ParamRow {
                key: ParamKey::parse(k).unwrap(),
                value: Some((1.0, Dim::Length)),
                text: "1".into(),
                links: vec![],
                used_by: vec![],
                structural: false,
                measured: false,
                line: 1,
            })
            .collect()
    }

    #[test]
    fn grips_move_scale_and_turn_the_decal_on_its_face() {
        let d = decal();
        let m = dragged(
            &d,
            Grip::Move,
            Point3::new(30.0, 15.0, 6.0),
            Point3::new(35.0, 13.0, 6.0),
        );
        assert_eq!(m.frame.origin, Point3::new(35.0, 13.0, 6.0));
        let s = dragged(
            &d,
            Grip::Size,
            Point3::new(40.0, 10.0, 6.0),
            Point3::new(50.0, 5.0, 6.0),
        );
        assert!((s.size[0] - 40.0).abs() < 1e-9 && (s.size[1] - 20.0).abs() < 1e-9);
        // the knob pulled to the left of the centre: a quarter turn counter-clockwise
        let r = dragged(
            &d,
            Grip::Turn,
            Point3::new(30.0, 22.0, 6.0),
            Point3::new(20.0, 15.0, 6.0),
        );
        assert!(
            (r.rotate - std::f64::consts::FRAC_PI_2).abs() < 1e-9,
            "{}",
            r.rotate
        );
    }

    #[test]
    fn a_drag_sets_the_params_the_call_reads_else_adds_its_own() {
        let src = "param logo.w = 20\nlogo = decal(\"logo.png\", on: base.end, at: (30, 15), width: w)\n";
        let d = decal();
        let mut now = d.clone();
        now.size = [24.0, 12.0];
        now.frame = d.frame.with_origin(Point3::new(32.0, 16.0, 6.0));
        let o = ops(src, &params(&["logo.w"]), &d, &now);
        let text: Vec<String> = o.iter().map(|o| o.json().to_string()).collect();
        assert!(
            text[0].contains("\"SetParam\"") && text[0].contains("\"logo.w\""),
            "{text:?}"
        );
        assert!(text[1].contains("AddLocalParam") && text[1].contains("at_x") && text[1].contains("32"));
        assert!(text[2].contains("AddLocalParam") && text[2].contains("at_y") && text[2].contains("16"));
        assert!(
            text[3].contains("\"SetArg\"") && text[3].contains("(at_x, at_y)"),
            "{text:?}"
        );
        // the result applies and builds as text
        let mut s = src.to_string();
        for op in &o {
            if let Ok(t) = forge_lang::edit::apply(&s, op) {
                s = t;
            }
        }
        assert!(s.contains("at: (at_x, at_y)"), "{s}");
    }

    #[test]
    fn the_dialogs_text_reads_back_with_its_opacity_a_percentage() {
        use crate::shell::fgtool::FgTool;
        let mut t = FgTool::new("decal", &[]).unwrap();
        t.take(Ok("base.end".into()));
        t.words.iter_mut().find(|w| w.0 == "image").unwrap().1 = "logo.png".into();
        t.params.iter_mut().find(|p| p.name == "opacity").unwrap().text = "80".into();
        t.choose("Map", 1);
        let text = t.text().unwrap();
        assert!(
            text.contains("param decal1.opacity = ratio(0.8)") && text.contains("param decal1.turn = 0deg"),
            "{text}"
        );
        assert!(
            text.contains("decal1 = decal(\"logo.png\", on: base.end, map: \"cylinder\", width: width, rotate: turn, opacity: opacity)"),
            "{text}"
        );
        let e = FgTool::edit("decal1", &text).unwrap_or_else(|e| panic!("{}", e.text()));
        assert_eq!(e.kind, "decal");
        assert_eq!(e.choice("Map"), "Cylinder");
        assert_eq!(e.params.iter().find(|p| p.name == "opacity").unwrap().text, "80");
        assert_eq!(e.text().unwrap(), text);
        // written by hand, its defaults left out: the dialog holds it
        let e = FgTool::edit(
            "logo",
            "param logo.w = 16\nlogo = decal(\"logo.png\", on: base.end, width: w)\n",
        )
        .unwrap_or_else(|e| panic!("{}", e.text()));
        assert_eq!(e.params.iter().find(|p| p.name == "width").unwrap().text, "16");
        assert_eq!(e.params.iter().find(|p| p.name == "opacity").unwrap().text, "100");
    }
}
