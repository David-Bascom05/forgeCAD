//! Sketch mode: draw on a plane with the solver behind every row. Each tool adds a row of the
//! sketcher's working form (`rows`); the rows solve here in-process, and Finish Sketch writes them
//! as a Forge sketch block (`fgsketch`) in one edit.

use super::theme::{mono, sans};
use super::{Action, Shell};
use crate::shell::placed::Placed;
use egui::{Color32, Pos2, Rect, Sense, Stroke, vec2};
use forge_math::ipow::Powi as _;
use forge_math::{Frame, Point2};
use forge_sketch::{Entity, Status};
use std::collections::HashMap;

mod drag;
pub mod rows;
mod tools;
mod trim;
pub use drag::Grip;
mod value;
use rows::{self as sk, D, Pt, Ref, Row, V, Want};
pub use tools::More;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SkTool {
    Line,
    /// From its middle out to one end, the middle a point tied there.
    LineMid,
    Circle,
    Arc,
    Rectangle,
    Point,
    /// Through the points clicked: Enter ends it open, a click on its first point closes it.
    Spline,
    /// Control vertices of a cubic B-spline.
    SplineCv,
    Dimension,
    Coincident,
    Parallel,
    Perpendicular,
    Tangent,
    /// Edges and faces clicked in the view become `project` rows.
    Project,
    Circle3,
    Arc3,
    ArcTan,
    RectCenter,
    Rect3,
    /// Centre, a side's middle (its way and half length), then the half width.
    RectCenter3,
    SlotCC,
    SlotOverall,
    SlotCenter,
    SlotArc3,
    SlotArcCenter,
    CircleTan,
    Polygon,
    /// Its sides touch the circle clicked: the click is a side's middle.
    PolygonOut,
    Ellipse,
    /// The major axis's two ends, then the minor axis.
    EllipseAxis,
    /// Corner to corner of the box it fits, square to the sketch.
    EllipseBox,
    SkFillet,
    SkChamfer,
    Text,
    Move,
    Stretch,
    Copy,
    Rotate,
    Scale,
    Mirror,
    Offset,
    RectPattern,
    CircPattern,
    Trim,
    Extend,
    Split,
    Horizontal,
    Vertical,
    Collinear,
    Concentric,
    Fix,
    Symmetric,
    Equal,
    /// Toggles: new lines as construction, constraint marks, each entity's freedom.
    Construction,
    /// Dimensions added till the sketch can't move (each kept only if it takes freedom).
    AutoDim,
    ShowConstraints,
    ShowDof,
}

/// A value on screen as an entity's being drawn: live until typed in, then what the entity obeys.
#[derive(Clone, Debug, PartialEq)]
pub struct Field {
    pub label: &'static str,
    pub text: String,
    pub locked: bool,
}

/// A relation the click will make, shown by the cursor as it's found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Glyph {
    Coincident,
    Midpoint,
    Horizontal,
    Vertical,
    Parallel,
    Perpendicular,
    Tangent,
}

/// What the next click would make: the entity as it will be, and what to write.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Draft {
    pub lines: Vec<((f64, f64), (f64, f64))>,
    pub circle: Option<((f64, f64), f64)>,
    /// Centre, radius, start and end angles, counter-clockwise.
    pub arc: Option<((f64, f64), f64, f64, f64)>,
    /// More arcs, as `arc` (a slot's second end).
    pub arcs: Vec<((f64, f64), f64, f64, f64)>,
    pub rows: Vec<Row>,
    pub glyphs: Vec<(Glyph, (f64, f64))>,
    /// Each field's live value and the dimension it is.
    pub values: Vec<(f64, Measure)>,
    /// A line chain goes on from here.
    pub end: Option<(Pt, (f64, f64))>,
}

/// A point snapped to: the point, where it is, what it's tied by, the rows that needs.
type Snap = (Pt, (f64, f64), Glyph, Vec<Row>);

/// A dimension's row without its value: what it sets, on what.
pub type Dimmed = (D, Vec<Ref>);

/// A dimension's words, as a place in the view names it (`distance(l1)`).
pub fn dim_words(d: &Dimmed) -> String {
    Row::Dim(d.0, d.1.clone(), Some(V::X(String::new())))
        .to_string()
        .replace(", )", ")")
}

/// How near an angle (radians, about 3 degrees) a line must be to be taken as level, plumb or
/// parallel.
const INFER: f64 = 0.052;
const FIELD_W: f32 = 74.0;

fn tidy(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

/// What a dimension measures, in the plane: how it's drawn.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Measure {
    /// Between two points, along this direction.
    Along((f64, f64), (f64, f64), (f64, f64)),
    /// A circle's or arc's centre and radius, and whether it reads as a diameter.
    Round((f64, f64), f64, bool),
    /// About a centre, from one angle to another (radians), at this radius.
    Sweep((f64, f64), f64, f64, f64),
}

/// How dimensions are drawn: which way they stand off, and how far the last ones went.
struct DimPen<'a> {
    p: &'a egui::Painter,
    screen: &'a dyn Fn((f64, f64)) -> Option<Pos2>,
    middle: (f64, f64),
    mm_per_pt: f64,
    ink: Color32,
    /// How many have stood off to each side so far.
    sides: (usize, usize),
}

impl DimPen<'_> {
    fn arrow(&self, tip: Pos2, from: Pos2) {
        let way = (tip - from).normalized();
        let side = vec2(-way.y, way.x);
        self.p.add(egui::Shape::convex_polygon(
            vec![
                tip,
                tip - way * ARROW_PT + side * 3.0,
                tip - way * ARROW_PT - side * 3.0,
            ],
            self.ink,
            Stroke::NONE,
        ));
    }

    /// Draws a dimension's lines; where its value sits.
    fn draw(&mut self, what: Measure) -> Option<Pos2> {
        let (screen, ink) = (self.screen, self.ink);
        let line = Stroke::new(1.0, ink);
        match what {
            Measure::Along(a, b, d) => {
                let span = (b.0 - a.0) * d.0 + (b.1 - a.1) * d.1;
                if span.abs() < 1e-9 {
                    return None;
                }
                // to the side away from the middle, each past the last on that side
                let n = (-d.1, d.0);
                let mid = ((a.0 + b.0) * 0.5, (a.1 + b.1) * 0.5);
                let outward = (mid.0 - self.middle.0) * n.0 + (mid.1 - self.middle.1) * n.1 >= 0.0;
                let sign = if outward { 1.0 } else { -1.0 };
                let counter = if outward {
                    &mut self.sides.1
                } else {
                    &mut self.sides.0
                };
                let off = (DIM_OFF + DIM_STEP * *counter as f32) as f64 * self.mm_per_pt;
                *counter += 1;
                let along = |q: (f64, f64)| q.0 * n.0 + q.1 * n.1;
                let reach = if outward {
                    along(a).max(along(b))
                } else {
                    along(a).min(along(b))
                } + sign * off;
                let foot = |q: (f64, f64)| {
                    let by = reach - along(q);
                    (q.0 + n.0 * by, q.1 + n.1 * by)
                };
                let (ua, ub, wa, wb) = (screen(a)?, screen(b)?, screen(foot(a))?, screen(foot(b))?);
                let faint = Stroke::new(1.0, ink.gamma_multiply(0.5));
                self.p.line_segment([ua, wa], faint);
                self.p.line_segment([ub, wb], faint);
                self.p.line_segment([wa, wb], line);
                self.arrow(wa, wb);
                self.arrow(wb, wa);
                Some(wa + (wb - wa) * 0.5)
            }
            Measure::Round(c, r, _) => {
                let on = (
                    c.0 + r * core::f64::consts::FRAC_1_SQRT_2,
                    c.1 + r * core::f64::consts::FRAC_1_SQRT_2,
                );
                let rim = screen(on)?;
                let out = rim + vec2(30.0, -30.0);
                self.p.line_segment([rim, out], line);
                self.arrow(rim, out);
                Some(out + vec2(10.0, -6.0))
            }
            Measure::Sweep(c, r, t0, t1) => {
                let at = |t: f64| {
                    screen((
                        c.0 + r * forge_math::dmath::cos(t),
                        c.1 + r * forge_math::dmath::sin(t),
                    ))
                };
                let steps = 32;
                let pts: Vec<Pos2> = (0..=steps)
                    .filter_map(|k| at(t0 + (t1 - t0) * k as f64 / steps as f64))
                    .collect();
                if pts.len() < 2 {
                    return None;
                }
                let faint = Stroke::new(1.0, ink.gamma_multiply(0.5));
                if let Some(u) = screen(c) {
                    self.p.line_segment([u, pts[0]], faint);
                    self.p.line_segment([u, pts[pts.len() - 1]], faint);
                }
                self.p.add(egui::Shape::line(pts.clone(), line));
                self.arrow(pts[pts.len() - 1], pts[pts.len() - 2]);
                self.arrow(pts[0], pts[1]);
                at((t0 + t1) * 0.5)
            }
        }
    }
}

/// Dimension lines stand this far off what they measure, then this much more each (points).
const DIM_OFF: f32 = 26.0;
const DIM_STEP: f32 = 22.0;
const ARROW_PT: f32 = 8.0;

/// How close a click must be to take a point or an entity, in points.
const SNAP_PT: f32 = 9.0;
/// How far from where a line would touch a rim it still reads as tangent, in reaches.
const TANGENT_REACH: f64 = 6.0;
const CIRCLE_STEPS: usize = 64;

/// What Finish Sketch changes.
#[derive(Clone, Debug, PartialEq)]
pub enum SketchFor {
    /// A new sketch block, added to the part.
    New,
    /// A Forge part's sketch block, by its name.
    Forge(String),
}

#[derive(Clone, Debug)]
pub struct SketchMode {
    /// What to change: a sketch already there, or a new one.
    pub edit: SketchFor,
    /// After `sketch`: a frame, or `on @f..`.
    pub head: String,
    pub plane: Frame,
    pub rows: Vec<Row>,
    pub tool: Option<SkTool>,
    /// What's been clicked so far for the tool: the sketch's points and entities, or places.
    picks: Vec<Pt>,
    /// Where those are, in the plane.
    pick_at: Vec<(f64, f64)>,
    pub solved: Option<sk::Solved>,
    pub error: Option<String>,
    /// What the last change did that isn't plain to see (a shape trimmed into lines): said in
    /// the status line until the next tool.
    pub note: Option<String>,
    /// Geometry being dragged with the solver.
    pub drag: Option<drag::Drag>,
    /// The rows (and which opened row each is) before each change, for Ctrl-Z.
    history: Vec<(Vec<Row>, Vec<usize>)>,
    /// A dimension being given: the row without its value, where its field goes, the text.
    pub asking: Option<(Dimmed, Pos2, String)>,
    /// Numbers for `dist` and the like read through the part's parameters.
    params: Vec<(String, String)>,
    /// The length unit it's being read in.
    pub units: &'static str,
    /// What the constraint tool would pick, with the pointer where it is.
    pub would_pick: Option<String>,
    /// The constraint row whose mark the pointer's on.
    pub glyph_over: Option<usize>,
    /// The rows it opened with: nothing changed, nothing to commit.
    opened: Vec<Row>,
    /// Which opened row each of the first rows is (the rows after it are new).
    opened_at: Vec<usize>,
    /// A dimension's row being changed, when it's one already there.
    asking_row: Option<usize>,
    /// The values on screen for what's being drawn.
    pub fields: Vec<Field>,
    /// Which field takes the keyboard next.
    want_focus: Option<usize>,
    /// The field that has the keyboard.
    pub active: usize,
    /// Rows a snapped first point needs written before the entity's.
    first_rows: Vec<Row>,
    /// Where the pointer last was on the plane: typing leaves it, the preview stays.
    cursor: Option<(f64, f64)>,
    /// What each `project` row's references come to: the part's geometry for a pick, or the
    /// image the block solved to for a sketch opened from it.
    pub sources: HashMap<String, Result<Vec<sk::Refd>, String>>,
    /// The Modify tools' choice, the toggles, and text placed.
    pub more: More,
}

/// The sketcher's keys (the `sketch_*` rows of `data/keymap.csv`, as the settings have them):
/// each command's tool and its key, Shift+ ones first (a key without Shift takes it held too).
pub(super) fn sketch_keys(s: &Shell) -> Vec<(SkTool, crate::bindings::Chord)> {
    let mut keys: Vec<(SkTool, crate::bindings::Chord)> = s
        .prefs
        .cmds
        .iter()
        .filter_map(|c| {
            let tool = match c.id.as_str() {
                "sketch_line" => SkTool::Line,
                "sketch_circle" => SkTool::Circle,
                "sketch_rect" => SkTool::Rectangle,
                "sketch_dimension" => SkTool::Dimension,
                "sketch_trim" => SkTool::Trim,
                "sketch_offset" => SkTool::Offset,
                "sketch_project" => SkTool::Project,
                "sketch_construction" => SkTool::Construction,
                "sketch_point" => SkTool::Point,
                _ => return None,
            };
            Some((tool, s.settings.keys.get(c)?))
        })
        .collect();
    keys.sort_by_key(|k| !k.1.shift);
    keys
}

/// What a `project` row projects (the Forge text its geometry is kept under).
pub fn project_refs(row: &Row) -> Option<&str> {
    match row.plain() {
        Row::Project { of, .. } => Some(of),
        _ => None,
    }
}

/// An edge of the part as a source to lay flat.
fn edge_source(b: &forge_topo::Body, e: forge_topo::EdgeId) -> sk::Source {
    let x = b.edge(e);
    sk::Source::Edge {
        curve: x.curve.clone(),
        range: x.range,
        start: b.vertex(x.start).point,
        end: b.vertex(x.end).point,
        closed: x.start == x.end,
    }
}

/// What clicks on a Forge part project: each pick by the anchor Forge names it by (`edges(between:
/// (a, b))`, `base.end`), one curve (rows may name it, `j1`) or several (a face's boundary), with
/// the part's geometry each anchor holds as it stands.
/// A pick with no stable Forge name is refused, typed.
pub fn project_picks(
    anchors: Option<&crate::fg::AnchorView>,
    body: Option<&forge_topo::Body>,
    picked: &[crate::render::Entity],
) -> Result<Vec<(String, sk::Refd)>, String> {
    use crate::render::Entity;
    use forge_topo::{EdgeId, FaceId};
    let (Some(a), Some(b)) = (anchors, body) else {
        return Err("the part is still building: pick again when it's shown".into());
    };
    let unnamed = |what: &str| {
        format!("NoStableName: this {what} has no stable Forge name to project it by; pick another")
    };
    let mut out: Vec<(String, sk::Refd)> = vec![];
    for e in picked {
        let (text, edges): (String, Vec<EdgeId>) = match *e {
            Entity::Edge(x) => {
                let t = a
                    .edges
                    .get(x as usize)
                    .cloned()
                    .flatten()
                    .ok_or(unnamed("edge"))?;
                // every edge the anchor names: Forge projects them all
                let es = (0..a.edges.len())
                    .filter(|&k| a.edges[k].as_deref() == Some(t.as_str()) && k < b.edges.len())
                    .map(|k| EdgeId(k as u32))
                    .collect();
                (t, es)
            }
            Entity::Face(f) => {
                let t = a
                    .faces
                    .get(f as usize)
                    .cloned()
                    .flatten()
                    .ok_or(unnamed("face"))?;
                let mut es: Vec<EdgeId> = vec![];
                let mut names = vec![];
                for k in (0..a.faces.len()).filter(|&k| a.faces[k].as_deref() == Some(t.as_str())) {
                    if k >= b.faces.len() {
                        continue;
                    }
                    for &l in &b.face(FaceId(k as u32)).loops {
                        for c in b.lp(l).coedges() {
                            let x = b.coedge(c).edge;
                            if !names.contains(&b.edge(x).name) {
                                names.push(b.edge(x).name);
                                es.push(x);
                            }
                        }
                    }
                }
                (t, es)
            }
            Entity::Vertex(_) => return Err(unnamed("vertex")),
        };
        if edges.is_empty() {
            return Err(unnamed("pick"));
        }
        let one = edges.len() == 1;
        let key = text;
        if out.iter().any(|o| o.0 == key) {
            continue;
        }
        let sources = edges
            .iter()
            .map(|&x| (b.edge(x).name, sk::Src::Model(edge_source(b, x))))
            .collect();
        out.push((key, sk::Refd { sources, one }));
    }
    Ok(out)
}

/// Forge's value of `text`, its names read through `env` (a param's text by its bare name).
pub(super) fn value_of(text: &str, env: &dyn Fn(&str) -> Option<String>) -> Result<f64, String> {
    value::eval(text, env).map(|v| v.v)
}

/// A row's number as its slot wants it: a number as written, or Forge's value of an expression over
/// the block's params (`value::eval`). Rows write angles in degrees; out comes radians.
fn num_of(params: &[(String, String)]) -> impl Fn(&str, Want) -> Result<f64, String> + '_ {
    move |t: &str, want: Want| {
        let env = |name: &str| params.iter().rev().find(|p| p.0 == name).map(|p| p.1.clone());
        // an angle's value is in degrees, as the rows write one
        let v = match t.parse::<f64>() {
            Ok(v) => v,
            Err(_) => value::eval(t, &env)?.v,
        };
        Ok(match want {
            Want::Angle => v * core::f64::consts::PI / 180.0,
            _ => v,
        })
    }
}

impl SketchMode {
    /// The sketch on `plane` with these rows; its numbers read through the params `set_params`
    /// gives it.
    pub fn new(edit: SketchFor, head: String, plane: Frame, rows: Vec<Row>) -> SketchMode {
        let mut m = SketchMode {
            edit,
            head,
            plane,
            opened: rows.clone(),
            opened_at: (0..rows.len()).collect(),
            asking_row: None,
            fields: Vec::new(),
            want_focus: None,
            active: 0,
            first_rows: Vec::new(),
            cursor: None,
            sources: HashMap::new(),
            rows,
            tool: None,
            picks: Vec::new(),
            pick_at: Vec::new(),
            solved: None,
            error: None,
            note: None,
            drag: None,
            history: Vec::new(),
            asking: None,
            params: Vec::new(),
            units: "mm",
            would_pick: None,
            glyph_over: None,
            more: More::default(),
        };
        m.solve();
        m
    }

    fn build(&self, rows: &[Row]) -> Result<sk::Solved, String> {
        let src = |t: &str| match self.sources.get(t) {
            Some(got) => got.clone(),
            None => Err(format!("nothing read for `project({t})`: project it again")),
        };
        sk::build_on(
            self.plane,
            rows.to_vec(),
            &num_of(&self.params),
            &src,
            self.solved.as_ref(),
        )
    }

    /// Takes in what the rows it opened with project, and solves with them.
    pub fn take_sources(&mut self, got: HashMap<String, Result<Vec<sk::Refd>, String>>) {
        self.sources = got;
        self.solve();
    }

    /// Writes a `project` row for each reference a click named, leaving out what's already
    /// projected; what has only a fitted image is held within 0.001 mm and says so (`approx`). A
    /// source a sketch can't hold is refused here, its row not written.
    pub fn project(&mut self, got: Result<Vec<(String, sk::Refd)>, String>) -> bool {
        let refs = match got {
            Ok(r) => r,
            Err(e) => {
                self.error = Some(e);
                return false;
            }
        };
        let have: Vec<String> = self
            .rows
            .iter()
            .filter_map(|r| project_refs(r).map(str::to_string))
            .collect();
        let fresh: Vec<(String, sk::Refd)> = refs.into_iter().filter(|(k, _)| !have.contains(k)).collect();
        if fresh.is_empty() {
            return false;
        }
        let mut ok = true;
        for (key, r) in fresh {
            let fitted = r.sources.iter().any(|s| match &s.1 {
                sk::Src::Model(m) => forge_sketch::project::needs_fit(&self.plane, m),
                sk::Src::Laid(_) => false,
            });
            let many = !r.one;
            self.sources.insert(key.clone(), Ok(vec![r]));
            let row = Row::Project {
                of: key.clone(),
                many,
                approx: fitted.then_some(V::N(0.001)),
            };
            if !self.add(row) {
                self.sources.remove(&key);
                ok = false;
            }
        }
        ok
    }

    fn solve(&mut self) {
        match self.build(&self.rows) {
            Ok(s) => {
                self.solved = Some(s);
                self.error = None;
            }
            Err(e) => self.error = Some(e),
        }
    }

    /// Adds a row if the sketch still solves; if not, says why and leaves it as it was.
    pub fn add(&mut self, row: Row) -> bool {
        let mut next = self.rows.clone();
        next.push(row);
        match self.build(&next) {
            Ok(s) => {
                self.rows = next;
                self.solved = Some(s);
                self.error = None;
                true
            }
            Err(e) => {
                self.error = Some(e);
                false
            }
        }
    }

    /// Nothing's different from how it opened.
    pub fn unchanged(&self) -> bool {
        self.rows == self.opened
    }

    /// Replaces a row if the sketch still solves; if not, says why and leaves it as it was.
    pub fn replace(&mut self, k: usize, row: Row) -> bool {
        let mut next = self.rows.clone();
        next[k] = row;
        // from the rows as written, not from where the last solve left them
        let was = self.solved.take();
        match self.build(&next) {
            Ok(s) => {
                self.rows = next;
                self.solved = Some(s);
                self.error = None;
                true
            }
            Err(e) => {
                self.solved = was;
                self.error = Some(e);
                false
            }
        }
    }

    /// The dimensions there are: the row's number, what it sets on what, the value as written,
    /// and what it measures.
    pub fn dimensions(&self) -> Vec<(usize, Dimmed, V, Measure)> {
        let Some(s) = &self.solved else { return Vec::new() };
        let at = |w: &Ref| -> Option<(f64, f64)> { sk::point(s, &w.to_string()).ok().map(|p| (p.x, p.y)) };
        let mut out = Vec::new();
        for (k, row) in self.rows.iter().enumerate() {
            let Some((d, words, value)) = row.dim() else {
                continue;
            };
            let measure = match (d, words) {
                (D::HDist, [a, b]) => at(a).zip(at(b)).map(|(p, q)| Measure::Along(p, q, (1.0, 0.0))),
                (D::VDist, [a, b]) => at(a).zip(at(b)).map(|(p, q)| Measure::Along(p, q, (0.0, 1.0))),
                (D::Dist, [a, b]) => at(a).zip(at(b)).map(|(p, q)| {
                    let (dx, dy) = (q.0 - p.0, q.1 - p.1);
                    let l = (dx * dx + dy * dy).sqrt().max(1e-12);
                    Measure::Along(p, q, (dx / l, dy / l))
                }),
                (D::Dist, [l]) => sk::line(s, &l.to_string()).ok().map(|(p, q)| {
                    let (dx, dy) = (q.x - p.x, q.y - p.y);
                    let n = (dx * dx + dy * dy).sqrt().max(1e-12);
                    Measure::Along((p.x, p.y), (q.x, q.y), (dx / n, dy / n))
                }),
                (D::Ang, [a, b]) => {
                    let (Ok((a0, a1)), Ok((b0, b1))) =
                        (sk::line(s, &a.to_string()), sk::line(s, &b.to_string()))
                    else {
                        continue;
                    };
                    // about where the two lines (or their run on) meet
                    let (u, v) = ((a1.x - a0.x, a1.y - a0.y), (b1.x - b0.x, b1.y - b0.y));
                    let den = u.0 * v.1 - u.1 * v.0;
                    let c = if den.abs() < 1e-12 {
                        ((a0.x + b0.x) * 0.5, (a0.y + b0.y) * 0.5)
                    } else {
                        let k = ((b0.x - a0.x) * v.1 - (b0.y - a0.y) * v.0) / den;
                        (a0.x + u.0 * k, a0.y + u.1 * k)
                    };
                    let t0 = forge_math::dmath::atan2(u.1, u.0);
                    let t1 =
                        t0 + (forge_math::dmath::atan2(v.1, v.0) - t0).rem_euclid(core::f64::consts::TAU);
                    let r = ((u.0 * u.0 + u.1 * u.1).sqrt()).min((v.0 * v.0 + v.1 * v.1).sqrt()) * 0.6;
                    Some(Measure::Sweep(c, r, t0, t1))
                }
                (D::Dia | D::Rad, [c]) => s
                    .names
                    .iter()
                    .find(|n| n.0 == c.base)
                    .and_then(|(_, id)| Some(Measure::Round(at(c)?, s.solved.radius(*id), d == D::Dia))),
                _ => None,
            };
            if let Some(m) = measure {
                out.push((k, (d, words.to_vec()), value.clone(), m));
            }
        }
        out
    }

    /// The middle of what's drawn, for which side a dimension stands off to.
    fn middle(&self) -> (f64, f64) {
        let pts = self.points();
        if pts.is_empty() {
            return (0.0, 0.0);
        }
        let n = pts.len() as f64;
        let (x, y) = pts.iter().fold((0.0, 0.0), |a, p| (a.0 + p.1.0, a.1 + p.1.1));
        (x / n, y / n)
    }

    /// Values its dimension words read, by name (a Forge part's params).
    pub fn set_params(&mut self, params: Vec<(String, String)>) {
        self.params = params;
        self.solve();
    }

    /// Which opened row each row is, for the rows that are one: the rows after are new.
    pub fn kept(&self) -> &[usize] {
        &self.opened_at[..self.opened_at.len().min(self.rows.len())]
    }

    /// Chooses the geometry under the pointer (or lets it go again), for Delete.
    pub fn choose_at(&mut self, at: (f64, f64), reach: f64) {
        let (w, _) = self.word_at(at, reach);
        let w = w.named().map(|r| r.to_string()).unwrap_or_default();
        let hit = if w.starts_with('p') && !w.contains(['.', ' ']) {
            Some(w)
        } else {
            self.entity_near(at, reach, "lcase")
        };
        match hit {
            Some(e) => match self.more.sel.iter().position(|x| *x == e) {
                Some(k) => {
                    self.more.sel.remove(k);
                }
                None => self.more.sel.push(e),
            },
            None => self.more.sel.clear(),
        }
    }

    /// Takes out the chosen geometry's rows and every row that reads what goes (a constraint on
    /// it, a line from its end); the names after it move down, the rows reading them renamed.
    pub fn delete_chosen(&mut self) -> bool {
        let mut gone: Vec<usize> = self.more.sel.iter().filter_map(|e| self.row_of(e)).collect();
        self.more.sel.clear();
        if gone.is_empty() {
            return false;
        }
        let made: Vec<Vec<String>> = {
            let mut counts: HashMap<char, usize> = HashMap::new();
            self.rows
                .iter()
                .map(|r| {
                    r.made()
                        .into_iter()
                        .map(|k| {
                            let c = counts.entry(k).or_default();
                            *c += 1;
                            format!("{k}{c}")
                        })
                        .collect()
                })
                .collect()
        };
        loop {
            let dead: Vec<&String> = gone.iter().flat_map(|&k| &made[k]).collect();
            let more: Vec<usize> = (0..self.rows.len())
                .filter(|k| !gone.contains(k))
                .filter(|&k| self.rows[k].refs().iter().any(|r| dead.contains(&&r.base)))
                .collect();
            if more.is_empty() {
                break;
            }
            gone.extend(more);
        }
        let mut renamed: HashMap<String, String> = HashMap::new();
        let mut counts: HashMap<char, usize> = HashMap::new();
        for (k, names) in made.iter().enumerate() {
            if gone.contains(&k) {
                continue;
            }
            for n in names {
                let kind = n.chars().next().unwrap_or('?');
                let c = counts.entry(kind).or_default();
                *c += 1;
                renamed.insert(n.clone(), format!("{kind}{c}"));
            }
        }
        let rows: Vec<Row> = (0..self.rows.len())
            .filter(|k| !gone.contains(k))
            .map(|k| {
                let mut r = self.rows[k].clone();
                for x in r.refs_mut() {
                    if let Some(n) = renamed.get(&x.base) {
                        x.base = n.clone();
                    }
                }
                r
            })
            .collect();
        let n = self.opened_at.len().min(self.rows.len());
        self.opened_at = (0..n)
            .filter(|k| !gone.contains(k))
            .map(|k| self.opened_at[k])
            .collect();
        self.rows = rows;
        self.solved = None;
        self.solve();
        true
    }

    /// Flips the chosen geometry between construction and real: every chosen curve becomes
    /// construction unless all of them already are, then each becomes real again. Points have no
    /// such form and stay as they are. Kept chosen, so it can be flipped back.
    pub fn toggle_construction_chosen(&mut self) {
        let rows: Vec<usize> = self
            .more
            .sel
            .iter()
            .filter_map(|e| self.row_of(e))
            .filter(|&k| self.rows[k].is_geometry())
            .collect();
        if rows.is_empty() {
            return;
        }
        let real = !rows.iter().all(|&k| self.rows[k].is_cons());
        let mut next = self.rows.clone();
        for &k in &rows {
            let r = next[k].clone();
            next[k] = if real { r.cons() } else { r.plain().clone() };
        }
        match self.build(&next) {
            Ok(s) => {
                let was = (std::mem::replace(&mut self.rows, next), self.opened_at.clone());
                self.remember(was.0, was.1);
                self.solved = Some(s);
                self.error = None;
            }
            Err(e) => self.error = Some(e),
        }
    }

    /// Keeps the rows as they were before a change, for Ctrl-Z.
    pub fn remember(&mut self, rows: Vec<Row>, opened_at: Vec<usize>) {
        if rows != self.rows && self.history.last().is_none_or(|h| h.0 != rows) {
            self.history.push((rows, opened_at));
        }
    }

    /// Takes the last change back: the rows as they were before it, else the last row.
    pub fn undo(&mut self) {
        if let Some((rows, at)) = self.history.pop() {
            self.rows = rows;
            self.opened_at = at;
            self.solved = None;
            self.solve();
            return;
        }
        if self.rows.pop().is_some() {
            self.opened_at.truncate(self.rows.len());
            self.solved = None;
            self.solve();
        }
    }

    pub fn set_tool(&mut self, t: Option<SkTool>) {
        // a toggle flips, the tool in hand stays
        match t {
            // with geometry chosen and no tool in hand it flips that geometry; else new geometry
            Some(SkTool::Construction) if self.tool.is_none() && !self.more.sel.is_empty() => {
                return self.toggle_construction_chosen();
            }
            Some(SkTool::Construction) => return self.more.construction = !self.more.construction,
            Some(SkTool::ShowConstraints) => return self.more.hide_glyphs = !self.more.hide_glyphs,
            Some(SkTool::ShowDof) => return self.more.show_dof = !self.more.show_dof,
            Some(SkTool::AutoDim) => return self.auto_dimension(),
            _ => {}
        }
        self.more.sel.clear();
        self.more.placing = false;
        self.note = None;
        self.tool = t;
        self.picks.clear();
        self.pick_at.clear();
        self.asking = None;
        self.asking_row = None;
        self.fields.clear();
        self.first_rows.clear();
        self.more.dims.clear();
    }

    pub fn has_tool(&self) -> bool {
        self.tool.is_some() || !self.picks.is_empty() || self.asking.is_some()
    }

    pub fn has_changes(&self) -> bool {
        self.rows != self.opened
    }

    pub fn is_new(&self) -> bool {
        self.edit == SketchFor::New
    }

    /// A spline being drawn: ends it, open, if it has points enough.
    pub fn finish_spline(&mut self, closed: bool) {
        if self.picks.len() >= 2 {
            let pts = self.picks.clone();
            // control vertices: a cubic B-spline, or as cubic as few points allow
            let row = if self.tool == Some(SkTool::SplineCv) {
                let degree = 3.min(self.picks.len() - 1 - usize::from(closed)).max(1);
                Row::BSpline(V::N(degree as f64), pts, !closed)
            } else {
                Row::Spline(pts, !closed)
            };
            self.add(row);
        }
        self.picks.clear();
        self.pick_at.clear();
    }

    /// Esc: what's half done goes, then the tool.
    pub fn escape(&mut self) {
        if !self.more.sel.is_empty() {
            self.more.sel.clear();
            self.more.placing = false;
            self.picks.clear();
            self.pick_at.clear();
        } else if !self.picks.is_empty() || self.asking.is_some() {
            self.picks.clear();
            self.pick_at.clear();
            self.asking = None;
            self.asking_row = None;
            self.fields.clear();
            self.first_rows.clear();
            self.more.dims.clear();
        } else {
            self.tool = None;
        }
    }

    /// Every point the sketch names, in the plane.
    fn points(&self) -> Vec<(String, (f64, f64))> {
        let Some(s) = &self.solved else { return Vec::new() };
        let mut out = Vec::new();
        let g = &s.solved;
        for (name, id) in s.names.iter().filter(|n| !n.0.starts_with('#')) {
            let mut put = |n: String, p: Point2| out.push((n, (p.x, p.y)));
            match g.entity(*id) {
                Some(Entity::Point { .. }) => put(name.clone(), g.point(*id)),
                Some(Entity::Line { a, b }) => {
                    put(format!("{name}.a"), g.point(a));
                    put(format!("{name}.b"), g.point(b));
                }
                Some(Entity::Circle { center, .. }) => put(name.clone(), g.point(center)),
                Some(Entity::Arc {
                    center, start, end, ..
                }) => {
                    put(name.clone(), g.point(center));
                    put(format!("{name}.a"), g.point(start));
                    put(format!("{name}.b"), g.point(end));
                }
                Some(Entity::Spline { .. }) => {
                    if let Some(pts) = g.spline_points(*id) {
                        for (k, p) in pts.iter().enumerate() {
                            put(format!("{name}.{k}"), g.point(*p));
                        }
                        if let (Some(a), Some(b)) = (pts.first(), pts.last()) {
                            put(format!("{name}.a"), g.point(*a));
                            put(format!("{name}.b"), g.point(*b));
                        }
                    }
                }
                Some(Entity::Ellipse { center, major, .. }) => {
                    put(format!("{name}.c"), g.point(center));
                    put(format!("{name}.m"), g.point(major));
                }
                None => {}
            }
        }
        out
    }

    /// The name of what's nearest a place, of those whose name starts with one of `kinds`, within `reach`.
    pub fn entity_near(&self, at: (f64, f64), reach: f64, kinds: &str) -> Option<String> {
        let s = self.solved.as_ref()?;
        let g = &s.solved;
        let mut best: Option<(f64, String)> = None;
        for (name, id) in &s.names {
            // a projected one goes by what it came to
            let kind = match g.entity(*id) {
                Some(Entity::Line { .. }) if name.starts_with('j') => 'l',
                Some(Entity::Circle { .. }) if name.starts_with('j') => 'c',
                Some(Entity::Arc { .. }) if name.starts_with('j') => 'a',
                _ => name.chars().next().unwrap_or('?'),
            };
            if !kinds.contains(kind) {
                continue;
            }
            let d = match g.entity(*id) {
                Some(Entity::Line { a, b }) => {
                    let (p, q) = (g.point(a), g.point(b));
                    let (dx, dy) = (q.x - p.x, q.y - p.y);
                    let l = (dx * dx + dy * dy).max(1e-12);
                    let t = (((at.0 - p.x) * dx + (at.1 - p.y) * dy) / l).clamp(0.0, 1.0);
                    ((p.x + dx * t - at.0).ipow(2) + (p.y + dy * t - at.1).ipow(2)).sqrt()
                }
                Some(Entity::Circle { center, .. } | Entity::Arc { center, .. }) => {
                    let c = g.point(center);
                    let r = g.radius(*id);
                    (((c.x - at.0).ipow(2) + (c.y - at.1).ipow(2)).sqrt() - r).abs()
                }
                Some(Entity::Spline { .. } | Entity::Ellipse { .. }) => g
                    .spline_samples(*id, 96)
                    .windows(2)
                    .map(|w| {
                        let (p, q) = (w[0], w[1]);
                        let (dx, dy) = (q.x - p.x, q.y - p.y);
                        let l = (dx * dx + dy * dy).max(1e-12);
                        let t = (((at.0 - p.x) * dx + (at.1 - p.y) * dy) / l).clamp(0.0, 1.0);
                        ((p.x + dx * t - at.0).ipow(2) + (p.y + dy * t - at.1).ipow(2)).sqrt()
                    })
                    .fold(f64::MAX, f64::min),
                _ => continue,
            };
            if d < reach && best.as_ref().is_none_or(|b| d < b.0) {
                best = Some((d, name.clone()));
            }
        }
        best.map(|b| b.1)
    }

    /// A pick at a place: a point of the sketch if one's within reach, otherwise the place.
    fn word_at(&self, at: (f64, f64), reach: f64) -> (Pt, (f64, f64)) {
        let near = self
            .points()
            .into_iter()
            .map(|(n, p)| (((p.0 - at.0).ipow(2) + (p.1 - at.1).ipow(2)).sqrt(), n, p))
            .filter(|c| c.0 < reach)
            .min_by(|a, b| a.0.total_cmp(&b.0));
        match near {
            Some((_, n, p)) => (Pt::of(&n), p),
            None => {
                let tidy = |v: f64| (v * 100.0).round() / 100.0;
                let (x, y) = (tidy(at.0), tidy(at.1));
                (
                    Pt::At(V::of(&forge_agent::short(x)), V::of(&forge_agent::short(y))),
                    (x, y),
                )
            }
        }
    }

    /// A field's value: what's typed if it's locked, a number or an expression over the parameters.
    fn locked(&self, k: usize, want: Want) -> Option<f64> {
        let f = self.fields.get(k).filter(|f| f.locked)?;
        num_of(&self.params)(&self.file_of(f), want).ok()
    }

    /// What's typed, as a row writes it.
    fn file_of(&self, f: &Field) -> String {
        let is_param = |w: &str| self.params.iter().any(|p| p.0 == w);
        let kind = super::panel::field_kind(f.label).unwrap_or(forge_lang::units::Kind::Length);
        forge_lang::units::field_file(&f.text, kind, self.units, &is_param)
    }

    fn next_name(&self, kind: char) -> usize {
        self.solved.as_ref().map_or(1, |s| {
            s.names.iter().filter(|n| n.0.starts_with(kind)).count() + 1
        })
    }

    /// The fields each tool shows at each stage.
    fn fields_for(tool: SkTool, picked: usize) -> Vec<Field> {
        let f = |label| Field {
            label,
            text: String::new(),
            locked: false,
        };
        match (tool, picked) {
            (SkTool::Line, 1) => vec![f("Length"), f("Angle")],
            (SkTool::Rectangle, 1) => vec![f("Width"), f("Height")],
            (SkTool::Circle, 1) => vec![f("Diameter")],
            (SkTool::Arc, 1) => vec![f("Radius")],
            (SkTool::Arc, 2) => vec![f("Sweep")],
            (SkTool::LineMid, 1) => vec![f("Length"), f("Angle")],
            (SkTool::RectCenter | SkTool::EllipseBox, 1) => vec![f("Width"), f("Height")],
            (SkTool::Rect3 | SkTool::RectCenter3, 1) => vec![f("Length")],
            (SkTool::Rect3 | SkTool::RectCenter3, 2) => vec![f("Width")],
            (SkTool::Polygon | SkTool::PolygonOut, 1) => vec![f("Radius")],
            (SkTool::Ellipse, 1) => vec![f("Major")],
            (SkTool::EllipseAxis, 1) => vec![f("Length")],
            (SkTool::Ellipse | SkTool::EllipseAxis, 2) => vec![f("Minor")],
            (SkTool::SlotCC | SkTool::SlotOverall | SkTool::SlotCenter, 1) => vec![f("Length")],
            (SkTool::SlotCC | SkTool::SlotOverall | SkTool::SlotCenter, 2) => vec![f("Width")],
            _ => Vec::new(),
        }
    }

    fn stage(&mut self) {
        if let Some(t) = self.tool {
            self.fields = Self::fields_for(t, self.pick_at.len());
            self.want_focus = (!self.fields.is_empty()).then_some(0);
        }
    }

    /// What's under a place: a point of the sketch, a line's middle, or nothing, with the rows it takes.
    fn snap(&self, at: (f64, f64), reach: f64) -> Option<Snap> {
        let d = |p: (f64, f64)| ((p.0 - at.0).ipow(2) + (p.1 - at.1).ipow(2)).sqrt();
        let near = self
            .points()
            .into_iter()
            .map(|(n, p)| (d(p), n, p))
            .filter(|c| c.0 < reach)
            .min_by(|a, b| a.0.total_cmp(&b.0));
        if let Some((_, n, p)) = near {
            return Some((Pt::of(&n), p, Glyph::Coincident, Vec::new()));
        }
        let s = self.solved.as_ref()?;
        let mid = s
            .names
            .iter()
            .filter(|n| n.0.starts_with(['l', 'j']))
            .filter_map(|n| {
                let (a, b) = sk::line(s, &n.0).ok()?;
                let m = ((a.x + b.x) * 0.5, (a.y + b.y) * 0.5);
                (d(m) < reach).then(|| (n.0.clone(), m))
            })
            .next();
        let (l, m) = mid?;
        // the middle becomes a real point, tied to it, only when it's used
        let p = format!("p{}", self.next_name('p'));
        let rows = vec![Row::Pt(Pt::at(m.0, m.1)), Row::Mid(Ref::to(&p), Ref::to(&l))];
        Some((Pt::of(&p), m, Glyph::Midpoint, rows))
    }

    /// A round thing's rim near this place that a line from `from` can leave tangent: its name and
    /// the point where it touches.
    fn tangent_from(&self, from: (f64, f64), at: (f64, f64), reach: f64) -> Option<(String, (f64, f64))> {
        let s = self.solved.as_ref()?;
        let mut best: Option<(f64, String, (f64, f64))> = None;
        for (name, id) in &s.names {
            let (c, r, span) = match s.solved.entity(*id) {
                Some(Entity::Circle { center, .. }) => (s.solved.point(center), s.solved.radius(*id), None),
                Some(Entity::Arc {
                    center,
                    start,
                    end,
                    ccw,
                }) => {
                    let (a, b) = if ccw { (start, end) } else { (end, start) };
                    let (c, a, b) = (s.solved.point(center), s.solved.point(a), s.solved.point(b));
                    let r = ((a.x - c.x).ipow(2) + (a.y - c.y).ipow(2)).sqrt();
                    (c, r, Some((a, b)))
                }
                _ => continue,
            };
            let (vx, vy) = (c.x - from.0, c.y - from.1);
            let dist = (vx * vx + vy * vy).sqrt();
            let off_rim = (((at.0 - c.x).ipow(2) + (at.1 - c.y).ipow(2)).sqrt() - r).abs();
            if dist <= r + 1e-9 || off_rim > reach {
                continue;
            }
            let leg = (dist * dist - r * r).sqrt();
            let (cos, sin) = (leg / dist, r / dist);
            for side in [-1.0, 1.0] {
                let way = (
                    (vx * cos - side * vy * sin) / dist,
                    (vy * cos + side * vx * sin) / dist,
                );
                let t = (from.0 + way.0 * leg, from.1 + way.1 * leg);
                let gap = ((t.0 - at.0).ipow(2) + (t.1 - at.1).ipow(2)).sqrt();
                if gap > TANGENT_REACH * reach {
                    continue;
                }
                // on an arc, only where the arc is
                if let Some((a, b)) = span {
                    let turn = |u: (f64, f64)| {
                        forge_math::dmath::atan2(u.1 - c.y, u.0 - c.x).rem_euclid(core::f64::consts::TAU)
                    };
                    let t0 = turn((a.x, a.y));
                    let sweep = (turn((b.x, b.y)) - t0).rem_euclid(core::f64::consts::TAU);
                    if (turn(t) - t0).rem_euclid(core::f64::consts::TAU) > sweep {
                        continue;
                    }
                }
                if best.as_ref().is_none_or(|b| gap < b.0) {
                    best = Some((gap, name.clone(), t));
                }
            }
        }
        best.map(|b| (b.1, b.2))
    }

    /// The other lines of the sketch, with their directions.
    fn line_ways(&self) -> Vec<(String, (f64, f64))> {
        let Some(s) = &self.solved else { return Vec::new() };
        s.names
            .iter()
            .filter(|n| n.0.starts_with(['l', 'j']))
            .filter_map(|n| {
                let (a, b) = sk::line(s, &n.0).ok()?;
                let (x, y) = (b.x - a.x, b.y - a.y);
                let l = (x * x + y * y).sqrt();
                (l > 1e-9).then(|| (n.0.clone(), (x / l, y / l)))
            })
            .collect()
    }

    /// What the next click would make, with the pointer here.
    pub fn draft(&self, at: (f64, f64), reach: f64) -> Draft {
        let mut d = Draft::default();
        let Some(tool) = self.tool else { return d };
        let n = V::N;
        let snapped = self.snap(at, reach);
        if let Some((_, p, g, _)) = &snapped {
            d.glyphs.push((*g, *p));
        }
        let point_of = |d: &mut Draft, free: (f64, f64)| -> (Pt, (f64, f64)) {
            match &snapped {
                Some((w, p, _, rows)) => {
                    d.rows.extend(rows.iter().cloned());
                    (w.clone(), *p)
                }
                None => {
                    let p = (tidy(free.0), tidy(free.1));
                    (Pt::At(n(p.0), n(p.1)), p)
                }
            }
        };
        match (tool, self.pick_at.len()) {
            (SkTool::Spline | SkTool::SplineCv, n) if n > 0 => {
                // the curve it'll be, through the pointer too
                let mut pts = self.pick_at.clone();
                pts.push(at);
                let words: Vec<Pt> = self.picks.iter().cloned().chain([Pt::at(at.0, at.1)]).collect();
                let row = if tool == SkTool::SplineCv {
                    Row::BSpline(V::N(3.min(words.len() - 1) as f64), words, true)
                } else {
                    Row::Spline(words, true)
                };
                let mut rows = self.rows.clone();
                rows.push(row);
                let curve = self.build(&rows).ok().and_then(|s| {
                    let n = format!("s{}", self.next_name('s'));
                    let (_, id) = s.names.iter().find(|x| x.0 == n)?;
                    Some(s.solved.spline_samples(*id, 64))
                });
                match curve {
                    Some(c) if c.len() > 1 => {
                        for w in c.windows(2) {
                            d.lines.push(((w[0].x, w[0].y), (w[1].x, w[1].y)));
                        }
                    }
                    _ => {
                        for w in pts.windows(2) {
                            d.lines.push((w[0], w[1]));
                        }
                    }
                }
            }
            (SkTool::Point, _) => {
                let (w, p) = point_of(&mut d, at);
                d.rows.push(Row::Pt(w.clone()));
                d.end = Some((w, p));
            }
            (SkTool::Line, 1) => {
                let a = self.pick_at[0];
                let from = self.picks[0].clone();
                let line = format!("l{}", self.next_name('l'));
                let (len_on, ang_on) = (self.locked(0, Want::Len), self.locked(1, Want::Len));
                let mut relation = Vec::new();
                let free = snapped.as_ref().map_or(at, |s| s.1);
                let (mut dx, mut dy) = (free.0 - a.0, free.1 - a.1);
                let mut length = (dx * dx + dy * dy).sqrt();
                let mut typed = false;
                let touching = if snapped.is_none() && ang_on.is_none() && len_on.is_none() {
                    self.tangent_from(a, at, reach)
                } else {
                    None
                };
                if let Some((round, t)) = &touching {
                    (dx, dy) = (t.0 - a.0, t.1 - a.1);
                    length = (dx * dx + dy * dy).sqrt();
                    typed = true;
                    d.glyphs.push((Glyph::Tangent, *t));
                    relation.push(Row::Tan(Ref::to(&line), Ref::to(round)));
                } else if let Some(deg) = ang_on {
                    let r = deg * core::f64::consts::PI / 180.0;
                    (dx, dy) = (
                        forge_math::dmath::cos(r) * length.max(1e-9),
                        forge_math::dmath::sin(r) * length.max(1e-9),
                    );
                    typed = true;
                } else if snapped.is_none() && length > 1e-9 {
                    // level, plumb, or along or square to a line that's there
                    let unit = (dx / length, dy / length);
                    if unit.1.abs() < INFER {
                        dy = 0.0;
                        d.glyphs.push((Glyph::Horizontal, (a.0 + dx, a.1)));
                        relation.push(Row::Hor(vec![Ref::to(&line)]));
                    } else if unit.0.abs() < INFER {
                        dx = 0.0;
                        d.glyphs.push((Glyph::Vertical, (a.0, a.1 + dy)));
                        relation.push(Row::Ver(vec![Ref::to(&line)]));
                    } else {
                        for (o, w) in self.line_ways() {
                            let cross = unit.0 * w.1 - unit.1 * w.0;
                            let dot = unit.0 * w.0 + unit.1 * w.1;
                            if cross.abs() < INFER {
                                let s = dx * w.0 + dy * w.1;
                                (dx, dy) = (w.0 * s, w.1 * s);
                                d.glyphs.push((Glyph::Parallel, (a.0 + dx, a.1 + dy)));
                                relation.push(Row::Par(Ref::to(&line), Ref::to(&o)));
                                break;
                            }
                            if dot.abs() < INFER {
                                let s = -dx * w.1 + dy * w.0;
                                (dx, dy) = (-w.1 * s, w.0 * s);
                                d.glyphs.push((Glyph::Perpendicular, (a.0 + dx, a.1 + dy)));
                                relation.push(Row::Perp(Ref::to(&line), Ref::to(&o)));
                                break;
                            }
                        }
                    }
                    length = (dx * dx + dy * dy).sqrt();
                }
                if let Some(v) = len_on {
                    let l = length.max(1e-9);
                    (dx, dy) = (dx / l * v, dy / l * v);
                    length = v;
                }
                // from a tangent end, within a hair: tangent
                if let Some(arc) = from
                    .named()
                    .filter(|r| matches!(r.part, rows::Part::A | rows::Part::B))
                    .map(|r| r.base.clone())
                    .filter(|w| w.starts_with(['a', 'j']))
                    && let Some(s) = &self.solved
                    && let Some((_, id)) = s.names.iter().find(|x| x.0 == arc)
                    && let Some(Entity::Arc { center, .. }) = s.solved.entity(*id)
                {
                    let c = s.solved.point(center);
                    let (rx, ry) = (a.0 - c.x, a.1 - c.y);
                    let r = (rx * rx + ry * ry).sqrt().max(1e-9);
                    if ((dx * rx + dy * ry) / (r * length.max(1e-9))).abs() < INFER {
                        d.glyphs.push((Glyph::Tangent, a));
                        relation.push(Row::Tan(Ref::to(&line), Ref::to(&arc)));
                    }
                }
                let end = (a.0 + dx, a.1 + dy);
                let keeps_snap = snapped.is_some() && len_on.is_none() && !typed;
                let (word, end) = if keeps_snap {
                    point_of(&mut d, at)
                } else {
                    let e = if len_on.is_some() || typed {
                        end
                    } else {
                        (tidy(end.0), tidy(end.1))
                    };
                    (Pt::At(n(e.0), n(e.1)), e)
                };
                d.rows.extend(self.first_rows.iter().cloned());
                d.rows.push(Row::Line(from, word));
                d.rows.extend(relation);
                if let Some(f) = self.fields.first().filter(|f| f.locked) {
                    d.rows.push(Row::Dim(
                        D::Dist,
                        vec![Ref::to(&line)],
                        Some(V::of(&self.file_of(f))),
                    ));
                }
                d.lines.push((a, end));
                let way = (dx / length.max(1e-9), dy / length.max(1e-9));
                d.values.push((length, Measure::Along(a, end, way)));
                let angle = forge_math::dmath::atan2(end.1 - a.1, end.0 - a.0);
                d.values.push((
                    angle * 180.0 / core::f64::consts::PI,
                    Measure::Sweep(a, length * 0.5, 0.0, angle),
                ));
                d.end = Some((Pt::R(Ref::b(&line)), end));
            }
            (SkTool::Rectangle, 1) => {
                let a = self.pick_at[0];
                let c = snapped.as_ref().map_or(at, |s| s.1);
                let (sx, sy) = (
                    if c.0 < a.0 { -1.0 } else { 1.0 },
                    if c.1 < a.1 { -1.0 } else { 1.0 },
                );
                let w = self.locked(0, Want::Len).unwrap_or(tidy((c.0 - a.0).abs()));
                let h = self.locked(1, Want::Len).unwrap_or(tidy((c.1 - a.1).abs()));
                let b = (a.0 + sx * w, a.1 + sy * h);
                let (x, y) = (a.0.min(b.0), a.1.min(b.1));
                let l = self.next_name('l');
                d.rows.extend(self.first_rows.iter().cloned());
                d.rows.push(Row::Rect(n(x), n(y), n(w), n(h)));
                if let Some(start) = self.picks[0].named() {
                    // the corner it started from is the point it snapped to
                    let corner = match (sx > 0.0, sy > 0.0) {
                        (true, true) => l,
                        (false, true) => l + 1,
                        (false, false) => l + 2,
                        (true, false) => l + 3,
                    };
                    d.rows.push(Row::Co(Ref::a(&format!("l{corner}")), start.clone()));
                }
                let side = |k: usize| vec![Ref::a(&format!("l{k}")), Ref::b(&format!("l{k}"))];
                if let Some(f) = self.fields.first().filter(|f| f.locked) {
                    d.rows
                        .push(Row::Dim(D::HDist, side(l), Some(V::of(&self.file_of(f)))));
                }
                if let Some(f) = self.fields.get(1).filter(|f| f.locked) {
                    d.rows
                        .push(Row::Dim(D::VDist, side(l + 1), Some(V::of(&self.file_of(f)))));
                }
                let corners = [(x, y), (x + w, y), (x + w, y + h), (x, y + h)];
                for k in 0..4 {
                    d.lines.push((corners[k], corners[(k + 1) % 4]));
                }
                d.values.push((w, Measure::Along((x, y), (x + w, y), (1.0, 0.0))));
                d.values
                    .push((h, Measure::Along((x + w, y), (x + w, y + h), (0.0, 1.0))));
                d.end = Some((Pt::at(b.0, b.1), b));
            }
            (SkTool::Circle, 1) => {
                let c = self.pick_at[0];
                let free = snapped.as_ref().map_or(at, |s| s.1);
                let r = self.locked(0, Want::Len).map_or(
                    tidy(((free.0 - c.0).ipow(2) + (free.1 - c.1).ipow(2)).sqrt()),
                    |v| v / 2.0,
                );
                let name = self.next_name('c');
                d.rows.extend(self.first_rows.iter().cloned());
                d.rows.push(Row::Circle(self.picks[0].clone(), n(r)));
                if let Some(f) = self.fields.first().filter(|f| f.locked) {
                    d.rows.push(Row::Dim(
                        D::Dia,
                        vec![Ref::to(&format!("c{name}"))],
                        Some(V::of(&self.file_of(f))),
                    ));
                }
                d.circle = Some((c, r));
                d.values.push((r * 2.0, Measure::Round(c, r, true)));
                d.end = Some((Pt::at(c.0, c.1), c));
            }
            (SkTool::Arc, 1) => {
                let c = self.pick_at[0];
                let free = snapped.as_ref().map_or(at, |s| s.1);
                let (rx, ry) = (free.0 - c.0, free.1 - c.1);
                let r = (rx * rx + ry * ry).sqrt();
                let radius = self.locked(0, Want::Len).unwrap_or(r);
                d.circle = Some((c, radius));
                d.values.push((radius, Measure::Round(c, radius, false)));
                let s = radius / r.max(1e-9);
                let e = (c.0 + rx * s, c.1 + ry * s);
                d.end = Some((Pt::at(e.0, e.1), e));
            }
            (SkTool::Arc, 2) => {
                let (c, st) = (self.pick_at[0], self.pick_at[1]);
                let radius = ((st.0 - c.0).ipow(2) + (st.1 - c.1).ipow(2)).sqrt();
                let t0 = forge_math::dmath::atan2(st.1 - c.1, st.0 - c.0);
                let free = snapped.as_ref().map_or(at, |s| s.1);
                let mut t1 = forge_math::dmath::atan2(free.1 - c.1, free.0 - c.0);
                if t1 <= t0 {
                    t1 += core::f64::consts::TAU;
                }
                let deg = core::f64::consts::PI / 180.0;
                if let Some(v) = self.locked(0, Want::Len) {
                    t1 = t0 + v * deg;
                }
                let end = (
                    c.0 + radius * forge_math::dmath::cos(t1),
                    c.1 + radius * forge_math::dmath::sin(t1),
                );
                d.arc = Some((c, radius, t0, t1));
                d.rows.extend(self.first_rows.iter().cloned());
                d.rows.push(Row::Arc(
                    self.picks[0].clone(),
                    self.picks[1].clone(),
                    Pt::At(n(end.0), n(end.1)),
                    false,
                ));
                d.values
                    .push(((t1 - t0) / deg, Measure::Sweep(c, radius * 1.15, t0, t1)));
                d.end = Some((Pt::at(end.0, end.1), end));
            }
            _ => self.more_draft(tool, at, reach, &mut d),
        }
        d
    }

    /// Places what's drafted, all its rows or none.
    fn place(&mut self, d: Draft) -> bool {
        let mut next = self.rows.clone();
        next.extend(d.rows);
        match self.build(&next) {
            Ok(s) => {
                self.rows = next;
                self.solved = Some(s);
                self.error = None;
                true
            }
            Err(e) => {
                self.error = Some(e);
                false
            }
        }
    }

    /// Enter: what's drafted goes down where the pointer is.
    pub fn enter(&mut self, reach: f64) {
        if self.more_enter() {
            return;
        }
        if matches!(self.tool, Some(SkTool::Spline | SkTool::SplineCv)) {
            self.finish_spline(false);
            return;
        }
        if let Some(at) = self.cursor {
            self.click(at, reach);
        }
    }

    /// A click for the tool, at this place in the plane, `reach` being what's near in mm.
    pub fn click(&mut self, at: (f64, f64), reach: f64) {
        let Some(tool) = self.tool else { return };
        match tool {
            SkTool::Point => {
                let d = self.draft(at, reach);
                self.place(d);
            }
            SkTool::Line | SkTool::Rectangle | SkTool::Circle | SkTool::Arc => {
                let first = self.pick_at.is_empty() || (tool == SkTool::Arc && self.pick_at.len() < 2);
                if first {
                    if tool == SkTool::Arc && self.pick_at.len() == 1 {
                        // the start, on the circle the radius says
                        let d = self.draft(at, reach);
                        let Some((_, p)) = d.end else { return };
                        if let Some(f) = self.fields.first().filter(|f| f.locked) {
                            self.first_rows.push(Row::Dim(
                                D::Rad,
                                vec![Ref::to(&format!("a{}", self.next_name('a')))],
                                Some(V::of(&self.file_of(f))),
                            ));
                        }
                        self.picks.push(Pt::at(p.0, p.1));
                        self.pick_at.push(p);
                    } else {
                        match self.snap(at, reach) {
                            Some((w, p, _, rows)) => {
                                self.first_rows = rows;
                                self.picks.push(w);
                                self.pick_at.push(p);
                            }
                            None => {
                                let p = (tidy(at.0), tidy(at.1));
                                self.picks.push(Pt::at(p.0, p.1));
                                self.pick_at.push(p);
                            }
                        }
                    }
                    self.stage();
                    return;
                }
                let d = self.draft(at, reach);
                let end = d.end.clone();
                // an arc's radius is written after its row
                let trailing: Vec<Row> = if tool == SkTool::Arc {
                    std::mem::take(&mut self.first_rows)
                } else {
                    self.first_rows.clear();
                    Vec::new()
                };
                let mut d = d;
                d.rows.extend(trailing);
                if !self.place(d) {
                    return;
                }
                self.picks.clear();
                self.pick_at.clear();
                self.fields.clear();
                // a line chain goes on from where it ended
                if let (SkTool::Line, Some((w, p))) = (tool, end) {
                    self.picks.push(w);
                    self.pick_at.push(p);
                    self.stage();
                }
            }
            SkTool::Coincident => self.pick_two_points(at, reach),
            SkTool::Parallel | SkTool::Perpendicular | SkTool::Tangent => {
                let kinds = if tool == SkTool::Tangent { "lcase" } else { "l" };
                if let Some(e) = self.entity_near(at, reach, kinds) {
                    self.picks.push(Pt::of(&e));
                    if self.picks.len() == 2 {
                        let (a, b) = (
                            self.picks[0].named().cloned().expect("an entity"),
                            self.picks[1].named().cloned().expect("an entity"),
                        );
                        let row = match tool {
                            SkTool::Parallel => Row::Par(a, b),
                            SkTool::Perpendicular => Row::Perp(a, b),
                            _ => Row::Tan(a, b),
                        };
                        self.add(row);
                        self.picks.clear();
                    }
                }
            }
            SkTool::Dimension | SkTool::Project => {}
            SkTool::Spline | SkTool::SplineCv => {
                // its first point again closes it, once it has a shape
                if self.pick_at.len() >= 3
                    && ((self.pick_at[0].0 - at.0).ipow(2) + (self.pick_at[0].1 - at.1).ipow(2)).sqrt()
                        < reach
                {
                    self.finish_spline(true);
                    return;
                }
                let (w, p) = self.word_at(at, reach);
                self.picks.push(w);
                self.pick_at.push(p);
            }
            t => {
                self.more_click(t, at, reach);
            }
        }
    }

    fn pick_two_points(&mut self, at: (f64, f64), reach: f64) {
        let (w, _) = self.word_at(at, reach);
        if w.named().is_none() {
            return;
        }
        self.picks.push(w);
        if self.picks.len() == 2 {
            let (a, b) = (
                self.picks[0].named().cloned().expect("a point"),
                self.picks[1].named().cloned().expect("a point"),
            );
            let row = Row::Co(a, b);
            self.add(row);
            self.picks.clear();
        }
    }

    /// What a dimension here would be: the row without its value, and the value as it stands.
    pub fn dimension_at(&self, at: (f64, f64), reach: f64) -> Option<(Dimmed, f64)> {
        let s = self.solved.as_ref()?;
        let e = self.entity_near(at, reach, "lcae")?;
        if let Some((_, id)) = s.names.iter().find(|n| n.0 == e)
            && let Some(Entity::Ellipse { .. }) = s.solved.entity(*id)
        {
            // its minor semi-axis; the major is a distance from its centre to `e1.m`
            let Some(Entity::Ellipse { b, .. }) = s.solved.entity(*id) else {
                return None;
            };
            let lo = s.solved.params()[b];
            return Some(((D::Rad, vec![Ref::to(&e)]), lo));
        }
        if e.starts_with('l') {
            let (p, q) = sk::line(s, &e).ok()?;
            Some((
                (D::Dist, vec![Ref::to(&e)]),
                ((p.x - q.x).ipow(2) + (p.y - q.y).ipow(2)).sqrt(),
            ))
        } else {
            let (_, id) = s.names.iter().find(|n| n.0 == e)?;
            let r = s.solved.radius(*id);
            if e.starts_with('c') {
                Some(((D::Dia, vec![Ref::to(&e)]), r * 2.0))
            } else {
                Some(((D::Rad, vec![Ref::to(&e)]), r))
            }
        }
    }

    /// What this tool would take with the pointer here.
    pub fn pick_under(&self, at: (f64, f64), reach: f64) -> Option<String> {
        match self.tool? {
            SkTool::Coincident => {
                let (w, _) = self.word_at(at, reach);
                w.named().map(|r| r.to_string())
            }
            SkTool::Parallel | SkTool::Perpendicular => self.entity_near(at, reach, "l"),
            SkTool::Tangent => self.entity_near(at, reach, "lcase"),
            SkTool::Dimension => self.entity_near(at, reach, "lcae"),
            SkTool::Horizontal | SkTool::Vertical | SkTool::Collinear => self.entity_near(at, reach, "l"),
            SkTool::Trim | SkTool::Extend | SkTool::Split => self.entity_near(at, reach, "l"),
            SkTool::Concentric => self.entity_near(at, reach, "ca"),
            SkTool::Equal => self.entity_near(at, reach, "lca"),
            SkTool::Symmetric if self.picks.len() >= 2 => self.entity_near(at, reach, "l"),
            SkTool::Fix | SkTool::Symmetric => {
                let (w, _) = self.word_at(at, reach);
                match w.named() {
                    Some(r) => Some(r.to_string()),
                    None => self.entity_near(at, reach, "lcas"),
                }
            }
            SkTool::Mirror if self.more.placing => self.entity_near(at, reach, "l"),
            t if t.modifies() && !self.more.placing => self.entity_near(at, reach, "lcasp"),
            _ => None,
        }
    }

    /// What Measure would take here: one of the sketch's points, else a curve.
    pub fn measure_word(&self, at: (f64, f64), reach: f64) -> Option<String> {
        let (w, _) = self.word_at(at, reach);
        if let Some(r) = w.named() {
            return Some(r.to_string());
        }
        self.entity_near(at, reach, "lcasej")
    }

    /// As `measure_word`, and where there's no point or curve, the closed region the pointer's
    /// in (Inventor's Detect Sketch Loops), the smallest if they nest.
    pub fn measure_word_or_loop(&self, at: (f64, f64), reach: f64, loops: bool) -> Option<String> {
        self.measure_word(at, reach).or_else(|| {
            loops
                .then(|| self.loop_at(at))
                .flatten()
                .map(|k| format!("loop:{k}"))
        })
    }

    /// The sketch's loops as Measure takes them: each closed region (its outside, its holes,
    /// its exact area and perimeter), and each hole that's no region of its own as one.
    fn measure_loops(&self) -> Vec<(Vec<Vec<Point2>>, f64, f64)> {
        let Some(s) = self.solved.as_ref() else {
            return vec![];
        };
        let rs = sk::regions(s);
        let same = |a: &[Point2], b: &[Point2]| {
            a.len() == b.len() && a.iter().all(|p| b.iter().any(|q| (*p - *q).length() < 1e-9))
        };
        let mut out: Vec<(Vec<Vec<Point2>>, f64, f64)> = rs
            .iter()
            .map(|r| (r.loops.clone(), r.area, r.perimeter))
            .collect();
        for r in &rs {
            for (k, h) in r.loops.iter().enumerate().skip(1) {
                if !rs.iter().any(|o| o.loops.first().is_some_and(|f| same(f, h))) {
                    out.push((vec![h.clone()], r.loop_areas[k], r.loop_lengths[k]));
                }
            }
        }
        out
    }

    /// The loop a point of the plane is in, by its number in `measure_loops`: the smallest if
    /// they nest.
    fn loop_at(&self, at: (f64, f64)) -> Option<usize> {
        let p = Point2::new(at.0, at.1);
        self.measure_loops()
            .iter()
            .enumerate()
            .filter(|(_, (ls, _, _))| {
                ls.first().is_some_and(|o| in_polygon(o, p)) && !ls[1..].iter().any(|h| in_polygon(h, p))
            })
            .min_by(|a, b| a.1.1.total_cmp(&b.1.1))
            .map(|(k, _)| k)
    }

    /// A point or curve of the sketch as Measure takes it: in the world, on the sketch's plane.
    pub fn measure_free(&self, word: &str) -> Option<forge_agent::measure::Free> {
        use forge_agent::measure::Free;
        let s = self.solved.as_ref()?;
        let w = |p: (f64, f64)| self.plane.plane_point(Point2::new(p.0, p.1));
        if let Some(k) = word.strip_prefix("loop:").and_then(|k| k.parse::<usize>().ok()) {
            let (loops, area, perimeter) = self.measure_loops().into_iter().nth(k)?;
            let inside = inside_point(&loops);
            return Some(Free::Loop {
                loops: loops
                    .iter()
                    .map(|l| l.iter().map(|q| w((q.x, q.y))).collect())
                    .collect(),
                area,
                perimeter,
                inside: w((inside.x, inside.y)),
            });
        }
        let z: forge_math::Vec3 = self.plane.z().into();
        if let Some((_, p)) = self.points().into_iter().find(|p| p.0 == word) {
            return Some(Free::Point(w(p)));
        }
        let (_, id) = s.names.iter().find(|n| n.0 == word)?;
        let g = &s.solved;
        Some(match g.entity(*id)? {
            Entity::Line { a, b } => {
                let (p, q) = (g.point(a), g.point(b));
                Free::Segment(w((p.x, p.y)), w((q.x, q.y)))
            }
            Entity::Circle { center, .. } => {
                let c = g.point(center);
                Free::Circle(w((c.x, c.y)), z, g.radius(*id))
            }
            Entity::Arc { center, .. } => {
                let c = g.point(center);
                let pts = self.outline_of(word).into_iter().map(w).collect();
                Free::Arc(w((c.x, c.y)), z, g.radius(*id), pts)
            }
            _ => Free::Curve(self.outline_of(word).into_iter().map(w).collect()),
        })
    }

    /// A curve of the sketch as points on its plane, or a place as one point.
    pub fn outline_of(&self, word: &str) -> Vec<(f64, f64)> {
        let Some(s) = &self.solved else { return Vec::new() };
        // a region: round its outside
        if let Some(k) = word.strip_prefix("loop:").and_then(|k| k.parse::<usize>().ok()) {
            let _ = s;
            let Some((loops, _, _)) = self.measure_loops().into_iter().nth(k) else {
                return Vec::new();
            };
            let mut o: Vec<(f64, f64)> = loops
                .first()
                .map_or(vec![], |o| o.iter().map(|q| (q.x, q.y)).collect());
            o.extend(o.first().copied());
            return o;
        }
        if word.contains('.') {
            return sk::point(s, word).map_or(Vec::new(), |p| vec![(p.x, p.y)]);
        }
        let Some((_, id)) = s.names.iter().find(|n| n.0 == word) else {
            return Vec::new();
        };
        let q = &s.solved;
        let around = |c: Point2, r: f64, t0: f64, sweep: f64| -> Vec<(f64, f64)> {
            (0..=48)
                .map(|k| {
                    let t = t0 + sweep * k as f64 / 48.0;
                    (
                        c.x + r * forge_math::dmath::cos(t),
                        c.y + r * forge_math::dmath::sin(t),
                    )
                })
                .collect()
        };
        match q.entity(*id) {
            Some(Entity::Line { a, b }) => {
                let (a, b) = (q.point(a), q.point(b));
                vec![(a.x, a.y), (b.x, b.y)]
            }
            Some(Entity::Circle { center, .. }) => {
                around(q.point(center), q.radius(*id), 0.0, core::f64::consts::TAU)
            }
            Some(Entity::Arc {
                center,
                start,
                end,
                ccw,
            }) => {
                let (from, to) = if ccw { (start, end) } else { (end, start) };
                let (c, a, b) = (q.point(center), q.point(from), q.point(to));
                let t0 = forge_math::dmath::atan2(a.y - c.y, a.x - c.x);
                let t1 = forge_math::dmath::atan2(b.y - c.y, b.x - c.x);
                let r = ((a.x - c.x).ipow(2) + (a.y - c.y).ipow(2)).sqrt();
                around(c, r, t0, (t1 - t0).rem_euclid(core::f64::consts::TAU))
            }
            Some(Entity::Point { .. }) => {
                let p = q.point(*id);
                vec![(p.x, p.y)]
            }
            Some(Entity::Spline { .. } | Entity::Ellipse { .. }) => q
                .spline_samples(*id, 96)
                .into_iter()
                .map(|p| (p.x, p.y))
                .collect(),
            _ => Vec::new(),
        }
    }

    /// The constraint rows that have a mark: the row's number, its icon, and the names it ties
    /// together.
    pub fn glyph_rows(&self) -> Vec<(usize, &'static str, Vec<String>)> {
        if self.more.hide_glyphs {
            return Vec::new();
        }
        self.rows
            .iter()
            .enumerate()
            .filter_map(|(k, r)| {
                let icon = match r {
                    Row::Hor(_) => "minimize",
                    Row::Ver(_) => "axis",
                    Row::Par(..) => "parallel",
                    Row::Perp(..) => "perp",
                    Row::Tan(..) => "tangent",
                    Row::Co(..) => "coincident",
                    Row::Mid(..) => "point",
                    Row::Colin(..) => "collinear",
                    Row::Conc(..) => "concentric",
                    Row::Fix(_) => "fix",
                    Row::Sym(..) => "symmetric",
                    Row::Eq(_) => "equal",
                    _ => return None,
                };
                Some((k, icon, r.refs().iter().map(|x| x.to_string()).collect()))
            })
            .collect()
    }

    /// How many degrees of freedom are left, and whether it solved.
    pub fn state(&self) -> Option<(usize, bool)> {
        let s = self.solved.as_ref()?;
        let solved = s.solved.clone().solve().status == Status::Solved;
        Some((sk::freedom(s).0, solved))
    }
}

/// A curve drawn as construction.
fn is_construction(m: &SketchMode, name: &str) -> bool {
    m.rows
        .iter()
        .enumerate()
        .any(|(k, r)| r.is_cons() && m.row_of(name) == Some(k))
}

impl Shell {
    /// Draws what's sketched, and takes clicks for its tool. Called with sketch mode on.
    pub(super) fn sketch_ui(&mut self, ctx: &egui::Context) {
        let t = self.theme;
        let Some((camera, size)) = self.camera else { return };
        let Some(mut m) = self.sketch.take() else { return };
        // what the rows were, so a change this frame can be taken back with Ctrl-Z
        let was = (m.rows.clone(), m.opened_at.clone());
        let ppp = ctx.pixels_per_point();
        let view = self.view_rect;
        let plane = m.plane;
        let screen = |p: (f64, f64)| {
            let w = plane.plane_point(Point2::new(p.0, p.1));
            camera
                .pixel_of([w.x as f32, w.y as f32, w.z as f32], size.0, size.1)
                .map(|px| view.min + vec2(px.0, px.1) / ppp)
        };
        // the cursor on the plane
        let origin = plane.origin;
        let (z, x, y): (forge_math::Vec3, forge_math::Vec3, forge_math::Vec3) =
            (plane.z().into(), plane.x().into(), plane.y().into());
        let to_plane = |pos: Pos2| -> Option<(f64, f64)> {
            let px = ((pos.x - view.min.x) * ppp, (pos.y - view.min.y) * ppp);
            // from where the ray crosses the target's depth: a parallel view's eye is far back
            let (from, d) = camera.ray(px, size.0, size.1);
            let d = d.map(|v| v as f64);
            let n = [z.x, z.y, z.z];
            let denom = d[0] * n[0] + d[1] * n[1] + d[2] * n[2];
            if denom.abs() < 1e-9 {
                return None;
            }
            let w = [
                origin.x - from[0] as f64,
                origin.y - from[1] as f64,
                origin.z - from[2] as f64,
            ];
            let s = (w[0] * n[0] + w[1] * n[1] + w[2] * n[2]) / denom;
            let q = [
                from[0] as f64 + d[0] * s,
                from[1] as f64 + d[1] * s,
                from[2] as f64 + d[2] * s,
            ];
            let v = [q[0] - origin.x, q[1] - origin.y, q[2] - origin.z];
            Some((
                v[0] * x.x + v[1] * x.y + v[2] * x.z,
                v[0] * y.x + v[1] * y.y + v[2] * y.z,
            ))
        };
        // a point's worth of millimetres here
        let mm_per_pt = {
            let (a, b) = (screen((0.0, 0.0)), screen((1.0, 0.0)));
            match (a, b) {
                (Some(a), Some(b)) => 1.0 / ((a - b).length() as f64).max(1e-6),
                _ => 1.0,
            }
        };
        let reach = SNAP_PT as f64 * mm_per_pt;

        let p = ctx.layer_painter(egui::LayerId::new(
            egui::Order::Middle,
            egui::Id::unique("sketch"),
        ));
        let clip = view;
        let p = p.with_clip_rect(clip);

        let under = p.clone();
        let p = ctx
            .layer_painter(egui::LayerId::background())
            .with_clip_rect(clip);
        // the part ghosted behind the sheet, the cube left alone
        let sheet =
            Color32::from_rgb((t.view >> 16) as u8, (t.view >> 8) as u8, t.view as u8).gamma_multiply(0.6);
        if let Some(place) = self.cube_place {
            let cube_left = view.min.x + place.at.0 / ppp;
            let cube_bottom = view.min.y + (place.at.1 + place.side) / ppp + 8.0;
            p.rect_filled(
                Rect::from_min_max(view.min, egui::pos2(cube_left, view.max.y)),
                0.0,
                sheet,
            );
            p.rect_filled(
                Rect::from_min_max(egui::pos2(cube_left, cube_bottom), view.max),
                0.0,
                sheet,
            );
        }
        // a quiet grid on the plane, its step the round number that keeps it open
        let corners: Vec<(f64, f64)> = [
            view.left_top(),
            view.right_top(),
            view.left_bottom(),
            view.right_bottom(),
        ]
        .into_iter()
        .filter_map(&to_plane)
        .collect();
        if corners.len() == 4 {
            let (x0, x1) = corners
                .iter()
                .fold((f64::MAX, f64::MIN), |a, c| (a.0.min(c.0), a.1.max(c.0)));
            let (y0, y1) = corners
                .iter()
                .fold((f64::MAX, f64::MIN), |a, c| (a.0.min(c.1), a.1.max(c.1)));
            let want = 18.0 * mm_per_pt;
            // the drawn grid's spacing only (no snap reads it): never saved
            #[allow(clippy::disallowed_methods)]
            let base = 10f64.ipow(want.log10().floor() as i32);
            let step = [1.0, 2.0, 5.0, 10.0]
                .into_iter()
                .map(|m| m * base)
                .find(|v| *v >= want)
                .unwrap_or(want);
            let minor = Stroke::new(1.0, t.ink2.gamma_multiply(0.07));
            let major = Stroke::new(1.0, t.ink2.gamma_multiply(0.16));
            let line = |a: (f64, f64), b: (f64, f64), s: Stroke| {
                if let (Some(u), Some(v)) = (screen(a), screen(b)) {
                    p.line_segment([u, v], s);
                }
            };
            let mut k = (x0 / step).floor() as i64;
            while (k as f64) * step <= x1 && (x1 - x0) / step < 400.0 {
                let x = k as f64 * step;
                line((x, y0), (x, y1), if k % 5 == 0 { major } else { minor });
                k += 1;
            }
            let mut k = (y0 / step).floor() as i64;
            while (k as f64) * step <= y1 && (y1 - y0) / step < 400.0 {
                let y = k as f64 * step;
                line((x0, y), (x1, y), if k % 5 == 0 { major } else { minor });
                k += 1;
            }
        }
        let p = under;
        let ink = t.sketch;
        let line = Stroke::new(1.5, ink);
        // what's pinned down is drawn as Inventor draws it, apart from what can still move
        let loose: Vec<String> = m.solved.as_ref().map_or(Vec::new(), |s| sk::freedom(s).1);
        let held = t.ink;
        if let Some(s) = &m.solved {
            let g = &s.solved;
            for (name, id) in &s.names {
                // what's projected has its own colour
                let (ink, line) = if sk::is_projected(name) {
                    (t.projected, Stroke::new(1.5, t.projected))
                } else if !loose.contains(name) {
                    (held, Stroke::new(1.5, held))
                } else {
                    (ink, line)
                };
                // construction: thin and dashed, as every CAD draws it
                let dashed = m.rows.iter().any(Row::is_cons) && is_construction(&m, name);
                let line = if dashed {
                    Stroke::new(1.0, ink.gamma_multiply(0.75))
                } else {
                    line
                };
                let curve = |pts: Vec<Pos2>| {
                    if dashed {
                        p.extend(egui::Shape::dashed_line(&pts, line, 6.0, 4.0));
                    } else {
                        p.add(egui::Shape::line(pts, line));
                    }
                };
                match g.entity(*id) {
                    Some(Entity::Line { a, b }) => {
                        let (pa, pb) = (g.point(a), g.point(b));
                        if let (Some(u), Some(v)) = (screen((pa.x, pa.y)), screen((pb.x, pb.y))) {
                            curve(vec![u, v]);
                            p.circle_filled(u, 2.5, ink);
                            p.circle_filled(v, 2.5, ink);
                        }
                    }
                    Some(Entity::Spline { .. } | Entity::Ellipse { .. }) => {
                        let pts: Vec<Pos2> = g
                            .spline_samples(*id, CIRCLE_STEPS * 2)
                            .into_iter()
                            .filter_map(|q| screen((q.x, q.y)))
                            .collect();
                        curve(pts);
                    }
                    Some(Entity::Circle { center, .. }) => {
                        let (c, r) = (g.point(center), g.radius(*id));
                        let pts: Vec<Pos2> = (0..=CIRCLE_STEPS)
                            .filter_map(|k| {
                                let a = k as f64 / CIRCLE_STEPS as f64 * core::f64::consts::TAU;
                                screen((
                                    c.x + r * forge_math::dmath::cos(a),
                                    c.y + r * forge_math::dmath::sin(a),
                                ))
                            })
                            .collect();
                        curve(pts);
                        if let Some(u) = screen((c.x, c.y)) {
                            p.circle_filled(u, 2.5, ink);
                        }
                    }
                    Some(Entity::Arc {
                        center,
                        start,
                        end,
                        ccw,
                    }) => {
                        let (from, to) = if ccw { (start, end) } else { (end, start) };
                        let (c, a, b) = (g.point(center), g.point(from), g.point(to));
                        let r = ((a.x - c.x).ipow(2) + (a.y - c.y).ipow(2)).sqrt();
                        let t0 = forge_math::dmath::atan2(a.y - c.y, a.x - c.x);
                        let mut t1 = forge_math::dmath::atan2(b.y - c.y, b.x - c.x);
                        if t1 <= t0 {
                            t1 += core::f64::consts::TAU;
                        }
                        let pts: Vec<Pos2> = (0..=CIRCLE_STEPS / 2)
                            .filter_map(|k| {
                                let v = t0 + (t1 - t0) * k as f64 / (CIRCLE_STEPS / 2) as f64;
                                screen((
                                    c.x + r * forge_math::dmath::cos(v),
                                    c.y + r * forge_math::dmath::sin(v),
                                ))
                            })
                            .collect();
                        curve(pts);
                    }
                    Some(Entity::Point { .. }) if name != "o" => {
                        let q = g.point(*id);
                        if let Some(u) = screen((q.x, q.y)) {
                            p.circle_filled(u, 3.0, if sk::is_projected(name) { ink } else { t.focus });
                        }
                    }
                    _ => {}
                }
            }
        }
        if let Some(u) = screen((0.0, 0.0)) {
            p.circle_stroke(u, 4.0, Stroke::new(1.0, t.ink2));
        }

        // what a tool would take, what it's taken, and what a constraint's mark ties together
        let mark = |word: &str, wide: f32, ink: Color32| {
            let pts: Vec<Pos2> = m.outline_of(word).into_iter().filter_map(&screen).collect();
            if let [one] = pts[..] {
                p.circle_stroke(one, 6.0, Stroke::new(wide, ink));
            } else if pts.len() > 1 {
                p.add(egui::Shape::line(pts, Stroke::new(wide, ink)));
            }
        };
        let hover_at = ctx
            .input(|i| i.pointer.hover_pos())
            .filter(|at| view.contains(*at));
        let glyph_rows = m.glyph_rows();
        let mut stacked: std::collections::HashMap<String, usize> = Default::default();
        let mut glyph_over = None;
        for (row, icon, words) in &glyph_rows {
            let row = *row;
            let Some(first) = words.first() else { continue };
            let pts = m.outline_of(first);
            let Some(mid) = pts.get(pts.len() / 2).copied().or(pts.first().copied()) else {
                continue;
            };
            let mid = if pts.len() == 2 {
                ((pts[0].0 + pts[1].0) * 0.5, (pts[0].1 + pts[1].1) * 0.5)
            } else {
                mid
            };
            let Some(u) = screen(mid) else { continue };
            let n = stacked.entry(first.clone()).or_default();
            let chip = Rect::from_min_size(u + vec2(4.0 + *n as f32 * 20.0, 4.0), vec2(18.0, 18.0));
            *n += 1;
            p.rect_filled(chip, 3.0, t.surface);
            p.rect_stroke(chip, 3.0, Stroke::new(1.0, t.line), egui::StrokeKind::Inside);
            super::icons::draw(&p, chip.min + vec2(2.0, 2.0), 14.0, icon, 1.25, t.ink);
            self.places.push((format!("sketch:glyph:{}", m.rows[row]), chip));
            if hover_at.is_some_and(|at| chip.contains(at)) {
                glyph_over = Some(row);
                for w in words {
                    mark(w, 3.0, t.focus);
                }
            }
        }
        let picked: Vec<String> = m
            .picks
            .iter()
            .filter_map(|w| w.named().map(|r| r.to_string()))
            .collect();
        for w in picked.iter().chain(&m.more.sel) {
            mark(w, 3.0, t.focus);
        }
        // each entity that can still move, marked so, when asked
        if m.more.show_dof {
            for w in loose.iter().filter(|w| *w != "o") {
                let pts = m.outline_of(w);
                let mid = match pts[..] {
                    [a, b] => Some(((a.0 + b.0) * 0.5, (a.1 + b.1) * 0.5)),
                    _ => pts.get(pts.len() / 2).copied(),
                };
                if let Some(u) = mid.and_then(screen) {
                    let chip = Rect::from_min_size(u + vec2(-9.0, -24.0), vec2(18.0, 18.0));
                    p.rect_filled(chip, 9.0, t.surface);
                    p.rect_stroke(chip, 9.0, Stroke::new(1.0, t.sketch), egui::StrokeKind::Inside);
                    super::icons::draw(&p, chip.min + vec2(2.0, 2.0), 14.0, "move", 1.25, t.sketch);
                }
            }
        }
        m.glyph_over = glyph_over;

        // the pointer's for the tool only over the view itself
        let over = ctx.input(|i| i.pointer.hover_pos()).filter(|at| {
            view.contains(*at)
                && ctx
                    .layer_id_at(*at)
                    .is_none_or(|l| l.order == egui::Order::Background)
        });
        let cursor = over.and_then(to_plane);
        if cursor.is_some() {
            m.cursor = cursor;
        }
        let draft_at = cursor.or(m.cursor);
        m.would_pick = cursor.and_then(|at| m.pick_under(at, reach));
        if let Some(w) = m.would_pick.clone() {
            let pts: Vec<Pos2> = m.outline_of(&w).into_iter().filter_map(&screen).collect();
            if let [one] = pts[..] {
                p.circle_stroke(one, 6.0, Stroke::new(3.0, t.focus));
            } else if pts.len() > 1 {
                p.add(egui::Shape::line(pts, Stroke::new(3.0, t.focus)));
            }
            let icon = match m.tool {
                Some(SkTool::Coincident) => "coincident",
                Some(SkTool::Parallel) => "parallel",
                Some(SkTool::Perpendicular) => "perp",
                Some(SkTool::Tangent) => "tangent",
                _ => "dim",
            };
            if let Some(at) = over {
                let chip = Rect::from_min_size(at + vec2(14.0, 14.0), vec2(18.0, 18.0));
                p.rect_filled(chip, 3.0, t.surface);
                super::icons::draw(&p, chip.min + vec2(2.0, 2.0), 14.0, icon, 1.25, t.focus);
            }
        }
        if let (Some(tool), Some(at)) = (m.tool, draft_at) {
            let d = m.draft(at, reach);
            let line = Stroke::new(1.5, ink);
            for (a, b) in &d.lines {
                if let (Some(u), Some(v)) = (screen(*a), screen(*b)) {
                    p.line_segment([u, v], line);
                    // ends are marked; a curve's short pieces are not
                    if (u - v).length() > 16.0 {
                        p.circle_filled(u, 2.5, ink);
                        p.circle_filled(v, 2.5, ink);
                    }
                }
            }
            let round = |c: (f64, f64), r: f64, t0: f64, t1: f64| -> Vec<Pos2> {
                (0..=CIRCLE_STEPS)
                    .filter_map(|k| {
                        let v = t0 + (t1 - t0) * k as f64 / CIRCLE_STEPS as f64;
                        screen((
                            c.0 + r * forge_math::dmath::cos(v),
                            c.1 + r * forge_math::dmath::sin(v),
                        ))
                    })
                    .collect()
            };
            if let Some((c, r)) = d.circle {
                p.add(egui::Shape::line(round(c, r, 0.0, core::f64::consts::TAU), line));
                if let Some(u) = screen(c) {
                    p.circle_filled(u, 2.5, ink);
                }
            }
            for (c, r, t0, t1) in d.arc.iter().chain(&d.arcs) {
                p.add(egui::Shape::line(round(*c, *r, *t0, *t1), line));
            }
            // middles of lines near the pointer, quietly
            if let Some(s) = &m.solved {
                for (name, _) in s.names.iter().filter(|n| n.0.starts_with('l')) {
                    if let Ok((a, b)) = sk::line(s, name)
                        && let Some(u) = screen(((a.x + b.x) * 0.5, (a.y + b.y) * 0.5))
                        && over.is_some_and(|o| (o - u).length() < 60.0)
                    {
                        p.circle_stroke(u, 2.5, Stroke::new(1.0, t.ink2));
                    }
                }
            }
            // what the click will tie it to
            for (k, (g, at)) in d.glyphs.iter().enumerate() {
                let Some(u) = screen(*at) else { continue };
                let name = match g {
                    Glyph::Coincident => "coincident",
                    Glyph::Midpoint => "point",
                    Glyph::Horizontal => "minimize",
                    Glyph::Vertical => "axis",
                    Glyph::Parallel => "parallel",
                    Glyph::Perpendicular => "perp",
                    Glyph::Tangent => "tangent",
                };
                if matches!(g, Glyph::Coincident | Glyph::Midpoint) {
                    p.circle_stroke(u, 5.0, Stroke::new(1.5, t.focus));
                }
                let chip = Rect::from_min_size(u + vec2(10.0 + k as f32 * 20.0, 8.0), vec2(18.0, 18.0));
                p.rect_filled(chip, 3.0, t.surface);
                super::icons::draw(&p, chip.min + vec2(2.0, 2.0), 14.0, name, 1.25, t.focus);
            }
            if m.pick_at.is_empty()
                && matches!(
                    tool,
                    SkTool::Line | SkTool::Rectangle | SkTool::Circle | SkTool::Arc
                )
            {
                let (_, q) = m.word_at(at, reach);
                if let Some(u) = screen(q) {
                    p.circle_filled(u, 2.5, ink);
                }
            }

            // the values are dimensions, live until typed in, each edited where it sits
            let draft_mid = {
                let pts: Vec<(f64, f64)> = d.lines.iter().flat_map(|l| [l.0, l.1]).collect();
                if pts.is_empty() {
                    at
                } else {
                    let n = pts.len() as f64;
                    let sum = pts.iter().fold((0.0, 0.0), |a, q| (a.0 + q.0, a.1 + q.1));
                    (sum.0 / n, sum.1 / n)
                }
            };
            let mut pen = DimPen {
                p: &p,
                screen: &screen,
                middle: draft_mid,
                mm_per_pt,
                ink: t.on_ink,
                sides: (0, 0),
            };
            let values = d.values.clone();
            let n_fields = m.fields.len();
            let units = m.units;
            let self_clear = self.modal_clear();
            if let Some(k) = m.want_focus.take() {
                m.active = k;
            }
            let active = m.active.min(n_fields.saturating_sub(1));
            let enter = ctx.input(|i| i.key_pressed(egui::Key::Enter)) && self_clear;
            for (k, f) in m.fields.iter_mut().enumerate() {
                let Some((value, what)) = values.get(k).copied() else {
                    continue;
                };
                let Some(at_px) = pen.draw(what) else { continue };
                let kind = super::panel::field_kind(f.label).unwrap_or(forge_lang::units::Kind::Length);
                if !f.locked {
                    f.text = forge_lang::units::number_in(value, kind, units);
                }
                let id = egui::Id::unique("sketch-field").with(k);
                // never under the pointer, where it would take the next click
                let mut at_px = at_px;
                let under = |c: Pos2| Rect::from_center_size(c, vec2(FIELD_W + 16.0, 40.0));
                if let Some(o) = ctx.input(|i| i.pointer.hover_pos())
                    && under(at_px).contains(o)
                {
                    at_px = o + vec2(0.0, if at_px.y > o.y { 34.0 } else { -34.0 });
                }
                let placed_before = self.places.len();
                let (_, sizing) = egui::Area::new(id.with("area"))
                    .fixed_pos(at_px - vec2(FIELD_W * 0.5, 12.0))
                    .order(egui::Order::Foreground)
                    .fade_in(false)
                    .show_sizing(ctx, |ui| {
                        let (r, _) = ui.allocate_exact_size(vec2(FIELD_W, 24.0), Sense::hover());
                        ui.visuals_mut().selection.stroke.color = t.on_ink;
                        ui.visuals_mut().selection.bg_fill = t.on;
                        ui.painter().rect_filled(r, 3.0, t.surface);
                        let on = k == active;
                        let edge = if on {
                            t.focus
                        } else if f.locked {
                            t.ink2
                        } else {
                            t.line
                        };
                        // what's live goes when something's typed
                        if k == active && !f.locked {
                            let mut st =
                                egui::text_edit::TextEditState::load(ui.ctx(), id).unwrap_or_default();
                            let all = egui::text::CCursorRange::two(
                                egui::text::CCursor::new(0),
                                egui::text::CCursor::new(f.text.chars().count()),
                            );
                            st.cursor.set_char_range(Some(all));
                            st.store(ui.ctx(), id);
                        }
                        let resp = ui.put(
                            r,
                            egui::TextEdit::singleline(&mut f.text)
                                .id(id)
                                .font(mono(12.0))
                                .text_color(t.ink)
                                .align(egui::Align2::CENTER_CENTER)
                                .margin(vec2(6.0, 5.0))
                                .desired_width(FIELD_W - 12.0)
                                .lock_focus(true)
                                .frame(egui::Frame::NONE),
                        );
                        ui.painter()
                            .rect_stroke(r, 3.0, Stroke::new(1.0, edge), egui::StrokeKind::Inside);
                        self.places.push((format!("sketch:field:{}", f.label), r));
                        if resp.changed() {
                            f.locked = true;
                        }
                        if on && !resp.has_focus() && !resp.lost_focus() {
                            resp.request_focus();
                        }
                    });
                // what it named unseen, sizing itself, is off
                if sizing {
                    self.places.truncate(placed_before);
                }
            }
            if n_fields > 0 {
                let back = ctx.input_mut(|i| i.consume_key(egui::Modifiers::SHIFT, egui::Key::Tab));
                let on = ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Tab));
                if on || back {
                    m.active = (active + if back { n_fields - 1 } else { 1 }) % n_fields;
                }
            }
            let pressed = ctx.input(|i| i.key_pressed(egui::Key::Enter));
            let drawing = (enter
                || (n_fields == 0 && pressed && matches!(m.tool, Some(SkTool::Spline | SkTool::SplineCv))))
                && !m.pick_at.is_empty();
            // a Modify tool's choosing ends with Enter too
            let chosen = pressed && self_clear && m.tool.is_some_and(|t| t.modifies());
            if drawing || chosen {
                m.enter(reach);
            }

            if cursor.is_some() && ctx.input(|i| i.pointer.primary_clicked()) && self.modal_clear() {
                if tool == SkTool::Dimension {
                    if let (Some((row, value)), Some(pos)) = (m.dimension_pick(at, reach), over) {
                        let kind = if row.0 == D::Ang {
                            forge_lang::units::Kind::Angle
                        } else {
                            forge_lang::units::Kind::Length
                        };
                        let shown = forge_lang::units::number_in(value, kind, m.units);
                        m.asking = Some((row, pos, shown));
                    }
                } else {
                    m.click(at, reach);
                }
            }
            ctx.set_cursor_icon(egui::CursorIcon::Crosshair);
        }

        // its dimensions, standing off what they measure, as written; a click on one changes it
        let chips = m.dimensions();
        let middle = m.middle();
        let values_of = m.params.clone();
        let doc_unit = m.units;
        let shown_value = |value: &V, kind: forge_lang::units::Kind| {
            let text = &value.to_string();
            if !forge_lang::units::is_bare(text)
                && text.parse::<f64>().is_err()
                && text.chars().any(|c| c.is_ascii_digit())
                && forge_lang::units::to_person(text) != *text
            {
                return forge_lang::units::to_person(text);
            }
            match num_of(&values_of)(text, Want::Len) {
                Ok(v) => format!(
                    "{} {}",
                    forge_lang::units::number_in(v, kind, doc_unit),
                    forge_lang::units::unit_of(kind, doc_unit)
                ),
                Err(_) => text.to_string(),
            }
        };
        let mut ask_chip = None;
        let mut pen = DimPen {
            p: &p,
            screen: &screen,
            middle,
            mm_per_pt,
            ink: t.ink2,
            sides: (0, 0),
        };
        let placed_before = self.places.len();
        let (_, sizing) = egui::Area::new(egui::Id::unique("sketch-dims"))
            .fixed_pos(view.min)
            .order(egui::Order::Middle)
            .constrain(false)
            .show_sizing(ctx, |ui| {
                for (k, words, value, what) in &chips {
                    let Some(pos) = pen.draw(*what) else { continue };
                    let text = match what {
                        Measure::Round(_, _, true) => {
                            format!("\u{D8}{}", shown_value(value, forge_lang::units::Kind::Length))
                        }
                        Measure::Round(_, _, false) => {
                            format!("R{}", shown_value(value, forge_lang::units::Kind::Length))
                        }
                        Measure::Sweep(..) => shown_value(value, forge_lang::units::Kind::Angle),
                        _ => shown_value(value, forge_lang::units::Kind::Length),
                    };
                    let g = ui.fonts_mut(|f| f.layout_no_wrap(text, mono(12.0), t.ink));
                    let r = Rect::from_center_size(pos, g.size() + vec2(10.0, 6.0));
                    let resp = ui.interact(r, ui.scope_id().with(("dim", *k)), Sense::click());
                    // the number's what's shown; what it's written as is here and in its field
                    let resp = if value.num().is_none() {
                        resp.on_hover_text(value.to_string())
                    } else {
                        resp
                    };
                    self.view_blocks.push(r);
                    self.places.push((format!("sketch:dim:{}", dim_words(words)), r));
                    p.rect_filled(r, 3.0, if resp.hovered() { t.on } else { t.surface });
                    p.galley(r.min + vec2(5.0, 3.0), g, t.ink);
                    if resp.clicked() {
                        ask_chip = Some((*k, words.clone(), pos, value.clone()));
                    }
                }
            });
        // what it named unseen, sizing itself, is off
        if sizing {
            self.places.truncate(placed_before);
        }
        if let Some((k, words, pos, value)) = ask_chip {
            m.asking = Some((words, pos - vec2(12.0, -13.0), value.to_string()));
            m.asking_row = Some(k);
        }

        // a dimension's value
        let mut asked = None;
        if let Some((row, at, text)) = &mut m.asking {
            let placed_before = self.places.len();
            let (_, sizing) = egui::Area::new(egui::Id::unique("sketch-dim"))
                .fixed_pos(*at + vec2(12.0, -13.0))
                .order(egui::Order::Foreground)
                .show_sizing(ctx, |ui| {
                    let (r, _) = ui.allocate_exact_size(vec2(100.0, 26.0), Sense::hover());
                    ui.painter().rect_filled(r, 4.0, t.surface);
                    let f = ui.put(
                        r,
                        egui::TextEdit::singleline(text)
                            .font(mono(12.0))
                            .margin(vec2(7.0, 6.0))
                            .desired_width(86.0)
                            .id(egui::Id::unique("sketch-dim-text")),
                    );
                    f.request_focus();
                    self.places.push(("sketch:dim".to_string(), r));
                    if ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                        let kind = if row.0 == D::Ang {
                            forge_lang::units::Kind::Angle
                        } else {
                            forge_lang::units::Kind::Length
                        };
                        let is_param = |w: &str| values_of.iter().any(|p| p.0 == w);
                        let file = forge_lang::units::field_file(text, kind, doc_unit, &is_param);
                        asked = Some(Row::Dim(row.0, row.1.clone(), Some(V::of(&file))));
                    }
                });
            // what it named unseen, sizing itself, is off
            if sizing {
                self.places.truncate(placed_before);
            }
        }
        if let Some(row) = asked {
            match m.asking_row.take() {
                Some(k) => m.replace(k, row),
                None => m.add(row),
            };
            m.asking = None;
        }
        let mut undone = false;
        // Ctrl-Z by the key's own modifiers (Ctrl-Shift-Z is redo, not this)
        let ctrl_z = ctx.input(|i| {
            i.events.iter().any(|e| {
                matches!(e, egui::Event::Key { key: egui::Key::Z, pressed: true, modifiers, .. }
                    if modifiers.command && !modifiers.shift)
            })
        });
        if ctrl_z && !ctx.egui_wants_keyboard_input() && m.drag.is_none() {
            m.undo();
            undone = true;
        }
        // a tool's key
        if !ctx.egui_wants_keyboard_input() && self.modal_clear() && m.asking.is_none() {
            for (tool, k) in sketch_keys(self) {
                let mods = if k.shift {
                    egui::Modifiers::SHIFT
                } else {
                    egui::Modifiers::NONE
                };
                if ctx.input_mut(|i| i.consume_key(mods, k.key)) {
                    m.set_tool(Some(tool));
                }
            }
        }
        // measuring with no tool in hand: a click takes the sketch's point or curve for Measure
        if m.tool.is_none() && self.inspect.measure.is_some() && self.modal_clear() {
            let loops = self.inspect.measure.as_ref().is_some_and(|me| !me.no_loops);
            let word = cursor.and_then(|at| m.measure_word_or_loop(at, reach, loops));
            m.would_pick = word.clone();
            if let Some(w) = &word {
                let pts: Vec<Pos2> = m.outline_of(w).into_iter().filter_map(&screen).collect();
                if let [one] = pts[..] {
                    p.circle_stroke(one, 6.0, Stroke::new(3.0, t.focus));
                } else if pts.len() > 1 {
                    p.add(egui::Shape::line(pts, Stroke::new(3.0, t.focus)));
                }
            }
            if cursor.is_some() && ctx.input(|i| i.pointer.primary_clicked()) {
                let pick = word.and_then(|w| Some((m.measure_free(&w)?, w)));
                if let Some(me) = &mut self.inspect.measure {
                    match pick {
                        Some((f, w)) if w.starts_with("loop:") => {
                            me.take(super::inspect::MPick::Free(f, "Sketch loop".into()))
                        }
                        Some((f, w)) => me.take(super::inspect::MPick::Free(f, format!("Sketch {w}"))),
                        None => me.restart(),
                    }
                }
            }
        } else if m.tool.is_none() && self.modal_clear() {
            // with no tool in hand a press on geometry drags it with the solver (letting go keeps
            // where it solved to), a click chooses it, and Delete takes it out
            let (pressed, down) = ctx.input(|i| (i.pointer.primary_pressed(), i.pointer.primary_down()));
            if pressed
                && m.drag.is_none()
                && let Some(at) = cursor
            {
                m.drag_begin(at, reach);
            }
            if m.drag.is_some() {
                if down {
                    if let Some(at) = draft_at {
                        m.drag_to(at);
                    }
                    ctx.request_repaint();
                } else {
                    m.drag_end();
                }
            }
            if let Some(at) = cursor
                && ctx.input(|i| i.pointer.primary_clicked())
            {
                m.choose_at(at, reach);
            }
            if ctx.input(|i| i.key_pressed(egui::Key::Delete)) && !ctx.egui_wants_keyboard_input() {
                m.delete_chosen();
            }
        }

        // what state it's in, in the status bar; what's wrong, where it's seen
        let drawing = match m.tool.filter(|_| !m.pick_at.is_empty()) {
            Some(SkTool::Line) => Some("Drawing a line"),
            Some(SkTool::Rectangle) => Some("Drawing a rectangle"),
            Some(SkTool::Circle) => Some("Drawing a circle"),
            Some(SkTool::Arc) => Some("Drawing an arc"),
            Some(SkTool::Project) => Some("Click edges or faces to project them"),
            _ => None,
        };
        let asks = m.tool.and_then(|tool| {
            tool.prompt(
                m.pick_at.len().max(m.picks.len()),
                m.more.sel.len(),
                m.more.placing,
            )
        });
        let own = match m.solved.as_ref().map(|s| sk::freedom(s).0) {
            _ if m.drag_words().is_some() => m.drag_words().unwrap_or_default(),
            _ if m.note.is_some() => m.note.clone().unwrap_or_default(),
            _ if asks.is_some() => asks.unwrap_or_default().to_string(),
            _ if drawing.is_some() => drawing.unwrap_or_default().to_string(),
            Some(0) => "Fully constrained".to_string(),
            Some(n) => format!("{n} degrees of freedom"),
            None => String::new(),
        };
        self.state_status(ctx, own);
        self.sketch_options(ctx, &mut m);
        if let Some(e) = &m.error {
            let g = ctx.fonts_mut(|f| f.layout(e.clone(), sans(12.0), Color32::WHITE, 420.0));
            let chip = Rect::from_min_size(view.min + vec2(12.0, 12.0), g.size() + vec2(14.0, 8.0));
            p.rect_filled(chip, 4.0, t.error);
            p.galley(chip.min + vec2(7.0, 4.0), g, Color32::WHITE);
        }
        if !undone {
            m.remember(was.0, was.1);
        }
        self.sketch = Some(m);
    }

    /// A tool's own value, over the view's top: a polygon's sides, a pattern's count, a corner's
    /// size.
    fn sketch_options(&mut self, ctx: &egui::Context, m: &mut SketchMode) {
        let t = self.theme;
        let what = match m.tool {
            Some(SkTool::Polygon | SkTool::PolygonOut) => ("Sides", true, 6.0),
            Some(SkTool::RectPattern | SkTool::CircPattern) => ("Count", true, 3.0),
            Some(SkTool::SkFillet) => ("Radius", false, 0.0),
            Some(SkTool::SkChamfer) => ("Distance", false, 0.0),
            _ => return,
        };
        let v = self.view_rect;
        let placed_before = self.places.len();
        let (r, sizing) = egui::Area::new(egui::Id::unique("sketch-options"))
            .fixed_pos(egui::pos2(v.center().x - 90.0, v.top() + 10.0))
            .order(egui::Order::Foreground)
            .show_sizing(ctx, |ui| {
                egui::Frame::new()
                    .fill(t.surface)
                    .stroke(Stroke::new(1.0, t.line))
                    .corner_radius(4)
                    .inner_margin(6)
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(egui::RichText::new(what.0).font(sans(12.0)).color(t.ink));
                            let resp = if what.1 {
                                if m.more.count == 0 {
                                    m.more.count = what.2 as usize;
                                }
                                ui.add(egui::DragValue::new(&mut m.more.count).range(2..=64))
                            } else {
                                let r = ui.add(
                                    egui::DragValue::new(&mut m.more.size)
                                        .range(0.0..=1000.0)
                                        .speed(0.1)
                                        .suffix(" mm"),
                                );
                                if m.more.size == 0.0 {
                                    ui.label(egui::RichText::new("(auto)").font(sans(11.0)).color(t.ink2));
                                }
                                r
                            };
                            self.places.push(("sketch:option".into(), resp.rect));
                        });
                    });
            });
        // what it named unseen, sizing itself, is off
        if sizing {
            self.places.truncate(placed_before);
        }
        self.view_blocks.push(r.response.rect);
    }

    /// No menu is in the way of a click.
    fn modal_clear(&self) -> bool {
        !self.menu_open()
    }

    /// The ribbon's sketch tools, as actions.
    pub(super) fn sketch_tool(&self, t: SkTool) -> Option<Action> {
        self.sketch.as_ref().map(|_| Action::SketchTool(t))
    }
}

/// Whether a point is inside a closed polygon (even-odd).
fn in_polygon(poly: &[Point2], p: Point2) -> bool {
    let mut inside = false;
    let n = poly.len();
    for k in 0..n {
        let (a, b) = (poly[k], poly[(k + 1) % n]);
        if (a.y > p.y) != (b.y > p.y) && p.x < a.x + (p.y - a.y) / (b.y - a.y) * (b.x - a.x) {
            inside = !inside;
        }
    }
    inside
}

/// A point in a region to label it at: its outside's centroid if that's in the region, else
/// the middle of the widest run across it through the centroid's height.
fn inside_point(loops: &[Vec<Point2>]) -> Point2 {
    let Some(o) = loops.first().filter(|o| o.len() > 2) else {
        return Point2::new(0.0, 0.0);
    };
    let (mut a, mut cx, mut cy) = (0.0, 0.0, 0.0);
    for k in 0..o.len() {
        let (p, q) = (o[k], o[(k + 1) % o.len()]);
        let c = p.x * q.y - q.x * p.y;
        a += c;
        cx += (p.x + q.x) * c;
        cy += (p.y + q.y) * c;
    }
    let c = if a.abs() > 1e-12 {
        Point2::new(cx / (3.0 * a), cy / (3.0 * a))
    } else {
        o[0]
    };
    let within = |p: Point2| in_polygon(o, p) && !loops[1..].iter().any(|h| in_polygon(h, p));
    if within(c) {
        return c;
    }
    // where the line at the centroid's height crosses the loops, the widest inside span
    let mut xs: Vec<f64> = loops
        .iter()
        .flat_map(|l| {
            (0..l.len()).filter_map(move |k| {
                let (a, b) = (l[k], l[(k + 1) % l.len()]);
                ((a.y > c.y) != (b.y > c.y)).then(|| a.x + (c.y - a.y) / (b.y - a.y) * (b.x - a.x))
            })
        })
        .collect();
    xs.sort_by(f64::total_cmp);
    xs.chunks(2)
        .filter(|w| w.len() == 2)
        .max_by(|a, b| (a[1] - a[0]).total_cmp(&(b[1] - b[0])))
        .map_or(o[0], |w| Point2::new(0.5 * (w[0] + w[1]), c.y))
}

#[cfg(test)]
mod tests {
    use super::*;
    use rows::Row;
    use rows::dsl::*;

    fn mode() -> SketchMode {
        SketchMode::new(SketchFor::New, "xy".into(), Frame::default(), Vec::new())
    }

    fn place(m: &SketchMode, n: &str) -> (f64, f64) {
        let p = sk::point(m.solved.as_ref().unwrap(), n).unwrap();
        (p.x, p.y)
    }

    #[test]
    fn a_free_point_drags_with_the_solver_and_letting_go_keeps_it() {
        // a level line, one end fixed: its free end slides along its level
        let mut m = mode();
        m.add(Row::Line(at("0", "0"), at("20", "0")));
        m.add(Row::Hor(vec![rf("l1")]));
        m.add(Row::Fix(vec![rf("l1.a")]));
        assert!(m.drag_begin((20.0, 0.0), 0.5));
        assert_eq!(m.drag.as_ref().unwrap().grip, Grip::Point("l1.b".into()));
        m.drag_to((30.0, 4.0));
        // drawn live where the constraints allow: on the level, as near the pointer as it gets
        let b = place(&m, "l1.b");
        assert!((b.0 - 30.0).abs() < 1e-6 && b.1.abs() < 1e-6, "{b:?}");
        assert!(
            m.drag_words().unwrap().contains("held by its constraints"),
            "{:?}",
            m.drag_words()
        );
        assert_eq!(
            m.rows[0],
            Row::Line(at("0", "0"), at("20", "0")),
            "rows wait for the release"
        );
        assert!(m.drag_end());
        assert_eq!(m.rows[0], Row::Line(at("0", "0"), at("30", "0")));
        assert!(m.error.is_none());
        // one undo takes the drag back whole
        m.undo();
        assert_eq!(m.rows[0], Row::Line(at("0", "0"), at("20", "0")));
        assert_eq!(m.rows.len(), 3);
    }

    #[test]
    fn a_fixed_point_does_not_follow_and_nothing_is_written() {
        let mut m = mode();
        m.add(Row::Line(at("0", "0"), at("20", "0")));
        m.add(Row::Fix(vec![rf("l1.a"), rf("l1.b")]));
        let before = m.rows.clone();
        assert!(m.drag_begin((0.0, 0.0), 0.5));
        m.drag_to((5.0, 5.0));
        assert_eq!(place(&m, "l1.a"), (0.0, 0.0));
        assert!(!m.drag_end(), "nothing moved");
        assert_eq!(m.rows, before);
    }

    #[test]
    fn a_line_drags_by_its_body_and_a_circle_by_its_rim() {
        let mut m = mode();
        m.add(Row::Line(at("0", "0"), at("10", "0")));
        m.add(Row::Circle(at("30", "0"), v("4")));
        m.add(Row::Fix(vec![rf("c1.c")]));
        // the line's middle: both ends carried
        assert!(m.drag_begin((5.0, 0.0), 0.5));
        assert_eq!(m.drag.as_ref().unwrap().grip, Grip::Line("l1".into()));
        m.drag_to((5.0, 6.0));
        assert!(m.drag_end(), "{:?} {:?}", m.error, m.rows);
        assert_eq!(m.rows[0], Row::Line(at("0", "6"), at("10", "6")));
        // the rim: the radius follows, the centre (fixed) stays
        assert!(m.drag_begin((34.0, 0.0), 0.5));
        assert_eq!(m.drag.as_ref().unwrap().grip, Grip::Rim("c1".into()));
        m.drag_to((39.0, 0.0));
        assert!(m.drag_end(), "{:?} {:?}", m.error, m.drag_words());
        assert_eq!(m.rows[1], Row::Circle(at("30", "0"), v("9")));
        // Esc mid-drag keeps nothing
        assert!(m.drag_begin((34.0 + 5.0, 0.0), 0.5));
        m.drag_to((45.0, 0.0));
        m.drag_cancel();
        assert_eq!(m.rows[1], Row::Circle(at("30", "0"), v("9")));
        assert!((sk::freedom(m.solved.as_ref().unwrap()).0) > 0);
    }

    #[test]
    fn a_click_a_sketch_cannot_hold_writes_no_row_and_says_why() {
        use forge_geom::Line;
        use forge_math::{Point3, Vec3};
        use forge_topo::Name;
        let mut m = mode();
        // an axis lying along the plane: no ends to make a line of
        let axis = sk::Source::Axis(Line {
            origin: Point3::ORIGIN,
            dir: Vec3::new(1.0, 0.0, 0.0).normalize().unwrap(),
        });
        let refd = sk::Refd {
            sources: vec![(Name(1), sk::Src::Model(axis))],
            one: true,
        };
        assert!(!m.project(Ok(vec![("ax".into(), refd)])));
        assert!(m.rows.is_empty(), "{:?}", m.rows);
        assert!(m.error.as_deref().unwrap().contains("no ends"), "{:?}", m.error);
        assert!(!m.project(Err("gone".into())));
        assert_eq!(m.error.as_deref(), Some("gone"));
    }

    #[test]
    fn a_tilted_circle_is_an_ellipse_and_a_general_curve_a_row_of_its_own_marked_approx() {
        use forge_geom::{Circle, Curve, Parabola};
        use forge_math::{Interval, Point3, Vec3};
        use forge_topo::Name;
        let mut m = mode();
        let tilted = Frame::from_z(Point3::ORIGIN, Vec3::new(0.0, 1.0, 1.0).normalize().unwrap());
        let start = tilted.plane_point(Point2::new(5.0, 0.0));
        let rim = sk::Source::Edge {
            curve: Curve::Circle(Circle {
                frame: tilted,
                radius: 5.0,
            }),
            range: Interval::new(0.0, core::f64::consts::TAU),
            start,
            end: start,
            closed: true,
        };
        let par = Curve::Parabola(Parabola::new(
            Frame::default().with_origin(Point3::new(20.0, 0.0, 0.0)),
            2.0,
        ));
        let bent = sk::Source::Edge {
            start: forge_geom::CurveGeom::eval(&par, -3.0),
            end: forge_geom::CurveGeom::eval(&par, 3.0),
            curve: par,
            range: Interval::new(-3.0, 3.0),
            closed: false,
        };
        let one = |s| sk::Refd {
            sources: vec![(Name(1), sk::Src::Model(s))],
            one: true,
        };
        assert!(
            m.project(Ok(vec![("rim".into(), one(rim)), ("bent".into(), one(bent))])),
            "{:?}",
            m.error
        );
        assert_eq!(
            m.rows,
            [
                Row::Project {
                    of: "rim".into(),
                    many: false,
                    approx: None
                },
                Row::Project {
                    of: "bent".into(),
                    many: false,
                    approx: Some(v("0.001"))
                }
            ]
        );
        let s = m.solved.as_ref().unwrap();
        let kinds: Vec<_> = s.names.iter().map(|n| s.solved.entity(n.1).unwrap()).collect();
        assert!(
            matches!(kinds[0], Entity::Ellipse { ends: None, .. }),
            "{kinds:?}"
        );
        assert!(matches!(kinds[1], Entity::Spline { .. }), "{kinds:?}");
        // what's projected already is not again
        let again = sk::Refd {
            sources: vec![],
            one: true,
        };
        assert!(!m.project(Ok(vec![("rim".into(), again)])));
        assert_eq!(m.rows.len(), 2);
    }

    #[test]
    fn what_a_face_row_projects_shows_but_is_not_offered_to_rows() {
        use forge_math::Point3;
        use forge_topo::Name;
        let mut m = mode();
        let line = |a: Point3, b: Point3| sk::Source::Edge {
            curve: forge_geom::Curve::Line(forge_geom::Line {
                origin: a,
                dir: (b - a).normalize().unwrap(),
            }),
            range: forge_math::Interval::new(0.0, a.distance(b)),
            start: a,
            end: b,
            closed: false,
        };
        let refd = sk::Refd {
            sources: vec![
                (
                    Name(7),
                    sk::Src::Model(line(Point3::ORIGIN, Point3::new(10.0, 0.0, 0.0))),
                ),
                (
                    Name(8),
                    sk::Src::Model(line(Point3::new(10.0, 0.0, 0.0), Point3::new(10.0, 5.0, 0.0))),
                ),
            ],
            one: false,
        };
        m.sources.insert("base.end".into(), Ok(vec![refd]));
        assert!(
            m.add(Row::Project {
                of: "base.end".into(),
                many: true,
                approx: None
            }),
            "{:?}",
            m.error
        );
        assert_eq!(m.solved.as_ref().unwrap().names.len(), 2);
        assert!(m.points().is_empty());
        assert_eq!(m.entity_near((5.0, 0.0), 1.0, "l"), None);
        // and a sketch opened from its block holds what the block solved to
        let mut m = mode();
        let laid = sk::Refd {
            sources: vec![(
                Name(1),
                sk::Src::Laid(sk::Flat::Line(Point2::new(0.0, 0.0), Point2::new(4.0, 0.0))),
            )],
            one: true,
        };
        m.take_sources([("e".to_string(), Ok(vec![laid]))].into_iter().collect());
        assert!(
            m.add(Row::Project {
                of: "e".into(),
                many: false,
                approx: None
            }),
            "{:?}",
            m.error
        );
        assert!(m.add(Row::Line(pn("j1.b"), at("4", "6"))), "{:?}", m.error);
        assert_eq!(sk::freedom(m.solved.as_ref().unwrap()).0, 2);
    }

    #[test]
    fn a_line_chain_shares_its_points_and_a_nearly_level_one_is_made_level() {
        let mut m = mode();
        m.set_tool(Some(SkTool::Line));
        m.click((0.0, 0.0), 0.5);
        m.click((20.0, 0.3), 0.5);
        m.click((20.1, 10.0), 0.5);
        assert_eq!(m.rows[0], Row::Line(at("0", "0"), at("20", "0")));
        assert!(m.rows.contains(&Row::Hor(vec![rf("l1")])), "{:?}", m.rows);
        assert!(
            m.rows.contains(&Row::Line(pn("l1.b"), at("20", "10"))),
            "{:?}",
            m.rows
        );
        assert!(m.rows.contains(&Row::Ver(vec![rf("l2")])), "{:?}", m.rows);
        let s = m.solved.as_ref().unwrap();
        let (a, b) = sk::line(s, "l1").unwrap();
        assert!((a.y - b.y).abs() < 1e-9, "the solver made it level: {a:?} {b:?}");
        // Esc ends the chain, then the tool
        m.escape();
        assert_eq!(m.tool, Some(SkTool::Line));
        m.escape();
        assert_eq!(m.tool, None);
    }

    #[test]
    fn the_draft_is_the_entity_as_it_will_be_and_typed_values_lock_it_and_become_dimensions() {
        let mut m = mode();
        m.set_params(vec![("w".into(), "30".into())]);
        // a line follows the pointer, with its length and angle live
        m.set_tool(Some(SkTool::Line));
        m.click((0.0, 0.0), 0.5);
        let d = m.draft((30.0, 40.0), 0.5);
        assert_eq!(d.lines, [((0.0, 0.0), (30.0, 40.0))]);
        assert!((d.values[0].0 - 50.0).abs() < 1e-9);
        assert_eq!(m.fields.len(), 2);
        // a parameter typed for its length: the preview obeys, the row says so
        m.fields[0].text = "w".into();
        m.fields[0].locked = true;
        let d = m.draft((30.0, 40.0), 0.5);
        let (_, end) = d.lines[0];
        assert!(
            ((end.0 * end.0 + end.1 * end.1).sqrt() - 30.0).abs() < 1e-9,
            "{end:?}"
        );
        assert!(
            d.rows.contains(&Row::Dim(D::Dist, vec![rf("l1")], Some(v("w")))),
            "{:?}",
            d.rows
        );
        m.click((30.0, 40.0), 0.5);
        assert!(m.error.is_none(), "{:?}", m.error);
        assert!(m.rows.contains(&Row::Dim(D::Dist, vec![rf("l1")], Some(v("w")))));
        m.escape();
        m.escape();

        // a rectangle's sides, four, width and height live and typed
        m.set_tool(Some(SkTool::Rectangle));
        m.click((100.0, 100.0), 0.5);
        m.fields[1].text = "12".into();
        m.fields[1].locked = true;
        let d = m.draft((120.0, 130.0), 0.5);
        assert_eq!(d.lines.len(), 4);
        assert_eq!(d.values[1].0, 12.0);
        m.click((120.0, 130.0), 0.5);
        assert!(
            m.rows
                .iter()
                .any(|r| matches!(r, Row::Dim(D::VDist, _, Some(x)) if x.num() == Some(12.0))),
            "{:?}",
            m.rows
        );
        assert!(m.error.is_none(), "{:?}", m.error);

        // a circle by its diameter
        m.set_tool(Some(SkTool::Circle));
        m.click((200.0, 0.0), 0.5);
        assert_eq!(m.draft((205.0, 0.0), 0.5).circle, Some(((200.0, 0.0), 5.0)));
        m.fields[0].text = "8".into();
        m.fields[0].locked = true;
        m.click((205.0, 0.0), 0.5);
        assert!(
            m.rows.contains(&Row::Circle(at("200", "0"), v("4"))),
            "{:?}",
            m.rows
        );
        assert!(
            m.rows.iter().any(
                |r| matches!(r, Row::Dim(D::Dia, on, Some(x)) if *on == [rf("c1")] && x.num() == Some(8.0))
            ),
            "{:?}",
            m.rows
        );

        // an arc: its radius, then its sweep
        m.set_tool(Some(SkTool::Arc));
        m.click((300.0, 0.0), 0.5);
        assert_eq!(m.fields[0].label, "Radius");
        m.click((310.0, 0.0), 0.5);
        assert_eq!(m.fields[0].label, "Sweep");
        m.fields[0].text = "90".into();
        m.fields[0].locked = true;
        let d = m.draft((300.0, 50.0), 0.5);
        let (_, r, t0, t1) = d.arc.unwrap();
        assert!((r - 10.0).abs() < 1e-9 && ((t1 - t0) - core::f64::consts::FRAC_PI_2).abs() < 1e-9);
        m.click((300.0, 50.0), 0.5);
        assert!(m.error.is_none(), "{:?}", m.error);
        assert!(m.rows.iter().any(|r| matches!(r, Row::Arc(..))), "{:?}", m.rows);
    }

    #[test]
    fn it_infers_as_it_goes_and_applies_on_the_click() {
        let mut m = mode();
        m.rows.push(Row::Line(at("0", "0"), at("30", "40")));
        m.solve();
        m.set_tool(Some(SkTool::Line));
        // from the line's far end, over its middle: tied to it, a real point
        m.click((100.0, 0.0), 0.5);
        let d = m.draft((15.1, 20.1), 0.5);
        assert!(d.glyphs.iter().any(|g| g.0 == Glyph::Midpoint), "{:?}", d.glyphs);
        m.click((15.1, 20.1), 0.5);
        assert!(m.rows.contains(&Row::Mid(rf("p1"), rf("l1"))), "{:?}", m.rows);
        assert!(m.error.is_none(), "{:?}", m.error);
        let (a, b) = sk::line(m.solved.as_ref().unwrap(), "l2").unwrap();
        let _ = a;
        assert!((b.x - 15.0).abs() < 1e-9 && (b.y - 20.0).abs() < 1e-9, "{b:?}");
        m.escape();
        // parallel to it, from somewhere else
        m.click((200.0, 200.0), 0.5);
        let d = m.draft((230.2, 240.1), 0.5);
        assert!(d.glyphs.iter().any(|g| g.0 == Glyph::Parallel), "{:?}", d.glyphs);
        // and level
        let d = m.draft((250.0, 200.5), 0.5);
        assert!(d.glyphs.iter().any(|g| g.0 == Glyph::Horizontal));
        assert_eq!(d.lines[0].1, (250.0, 200.0));
    }

    #[test]
    fn a_line_near_a_rim_leaves_tangent_and_ends_on_it() {
        let mut m = mode();
        m.rows.push(Row::Circle(at("50", "0"), v("10")));
        m.solve();
        m.set_tool(Some(SkTool::Line));
        m.click((0.0, 0.0), 0.5);
        // where it touches, seen from the origin
        let (leg, dist) = ((2400.0f64).sqrt(), 50.0);
        let t = (leg * leg / dist, leg * 10.0 / dist);
        let d = m.draft((t.0 + 0.1, t.1 + 0.1), 0.5);
        assert!(d.glyphs.iter().any(|g| g.0 == Glyph::Tangent), "{:?}", d.glyphs);
        // far from where it would touch, on the rim: nothing inferred
        let d = m.draft((60.0, 0.1), 0.5);
        assert!(!d.glyphs.iter().any(|g| g.0 == Glyph::Tangent), "{:?}", d.glyphs);
        m.click((t.0 + 0.1, t.1 + 0.1), 0.5);
        assert!(m.error.is_none(), "{:?}", m.error);
        assert!(m.rows.iter().any(|r| matches!(r, Row::Tan(..))), "{:?}", m.rows);
        let s = m.solved.as_ref().unwrap();
        let line = s
            .names
            .iter()
            .map(|n| n.0.clone())
            .find(|n| n.starts_with('l'))
            .unwrap();
        let (_, b) = sk::line(s, &line).unwrap();
        assert!((b.x - t.0).abs() < 1e-6 && (b.y - t.1).abs() < 1e-6, "{b:?}");
    }

    #[test]
    fn a_spline_takes_points_till_enter_or_its_first_point_again() {
        let mut m = mode();
        m.set_tool(Some(SkTool::Spline));
        for p in [(0.0, 0.0), (10.0, 5.0), (20.0, 0.0)] {
            m.click(p, 0.5);
        }
        assert!(m.rows.is_empty(), "not till it's ended");
        m.enter(0.5);
        assert!(m.error.is_none(), "{:?}", m.error);
        assert_eq!(
            m.rows,
            [Row::Spline(
                vec![at("0", "0"), at("10", "5"), at("20", "0")],
                true
            )]
        );
        // pointing at it finds it, for a tool that takes curves
        assert_eq!(m.entity_near((10.0, 5.0), 0.5, "s").as_deref(), Some("s1"));
        // while it's drawn it's the curve itself, not straight legs
        let mut m2 = mode();
        m2.set_tool(Some(SkTool::Spline));
        m2.click((0.0, 0.0), 0.5);
        m2.click((10.0, 5.0), 0.5);
        let d = m2.draft((20.0, 0.0), 0.5);
        assert!(d.lines.len() > 10, "{}", d.lines.len());
        let bent = d.lines.iter().any(|l| {
            let mid = (l.0.0 - 10.0).abs() < 5.0;
            mid && (l.0.1 - 5.0).abs() > 1e-6
        });
        assert!(bent);
        // and closed: it has a region
        let mut m = mode();
        m.set_tool(Some(SkTool::Spline));
        for p in [(0.0, 0.0), (10.0, 0.0), (10.0, 10.0), (0.0, 10.0), (0.0, 0.1)] {
            m.click(p, 0.5);
        }
        assert!(m.error.is_none(), "{:?}", m.error);
        assert_eq!(
            m.rows,
            [Row::Spline(
                vec![at("0", "0"), at("10", "0"), at("10", "10"), at("0", "10")],
                false
            )]
        );
        let s = m.solved.as_ref().unwrap();
        assert_eq!(sk::regions(s).len(), 1);
        let (curves, _) = sk::drawing(s);
        assert!(curves[0].0.len() > 10, "drawn as a curve");
    }

    #[test]
    fn a_tool_finds_an_ellipse_and_a_dimension_takes_its_minor_axis() {
        let mut m = mode();
        m.rows.push(Row::Pt(at("0", "0")));
        m.rows.push(Row::Pt(at("20", "0")));
        m.rows.push(Row::Ellipse(pn("p1"), pn("p2"), v("8")));
        m.solve();
        assert!(m.error.is_none(), "{:?}", m.error);
        assert_eq!(m.entity_near((0.0, 8.0), 0.5, "e").as_deref(), Some("e1"));
        let (row, val) = m.dimension_at((0.0, 8.0), 0.5).unwrap();
        assert_eq!(row, (D::Rad, vec![rf("e1")]));
        assert!((val - 8.0).abs() < 1e-6, "{val}");
        assert!(m.outline_of("e1").len() > 10);
    }

    #[test]
    fn a_midpoint_adds_nothing_to_a_sketch_until_it_is_used() {
        let mut m = mode();
        m.rows.push(Row::Line(at("0", "0"), at("30", "40")));
        m.solve();
        let before = m.rows.clone();
        m.set_tool(Some(SkTool::Line));
        let d = m.draft((15.0, 20.0), 0.5);
        assert!(d.glyphs.iter().any(|g| g.0 == Glyph::Midpoint));
        assert_eq!(m.rows, before, "looking at one writes nothing");
    }

    #[test]
    fn measure_takes_a_closed_region_inside_its_loops_exactly() {
        use forge_agent::measure::Free;
        use std::f64::consts::PI;
        let mut m = mode();
        m.set_tool(Some(SkTool::Rectangle));
        m.click((10.0, 10.0), 0.5);
        m.click((-10.0, -5.0), 0.5);
        m.set_tool(Some(SkTool::Circle));
        m.click((0.0, 0.0), 0.5);
        m.click((2.0, 0.0), 0.5);
        m.set_tool(None);
        // inside the rectangle, outside the circle: the rectangle less the hole
        let w = m.measure_word_or_loop((6.0, 6.0), 0.5, true).expect("a region");
        let Some(Free::Loop {
            area,
            perimeter,
            loops,
            inside,
        }) = m.measure_free(&w)
        else {
            panic!("{w}: no loop");
        };
        assert!((area - (300.0 - 4.0 * PI)).abs() < 1e-9, "{area}");
        assert!((perimeter - (70.0 + 4.0 * PI)).abs() < 1e-9, "{perimeter}");
        assert_eq!(loops.len(), 2);
        // labelled inside it, not in the hole
        assert!(inside.x * inside.x + inside.y * inside.y > 4.0, "{inside:?}");
        // in the circle: the circle's own
        let w = m
            .measure_word_or_loop((0.5, 0.3), 0.1, true)
            .expect("the circle's region");
        let Some(Free::Loop { area, .. }) = m.measure_free(&w) else {
            panic!()
        };
        assert!((area - 4.0 * PI).abs() < 1e-9, "{area}");
        // Detect Sketch Loops off: nothing there; and a curve under the pointer comes first
        assert!(m.measure_word_or_loop((6.0, 6.0), 0.5, false).is_none());
        assert!(
            !m.measure_word_or_loop((10.0, 2.0), 0.5, true)
                .unwrap()
                .starts_with("loop:")
        );
    }

    #[test]
    fn shapes_make_their_rows_and_clicks_near_a_point_take_it() {
        let mut m = mode();
        m.set_tool(Some(SkTool::Rectangle));
        m.click((10.0, 10.0), 0.5);
        m.click((-10.0, -5.0), 0.5);
        assert_eq!(m.rows[0], Row::Rect(v("-10"), v("-5"), v("20"), v("15")));
        m.set_tool(Some(SkTool::Circle));
        m.click((0.0, 0.0), 0.5);
        m.click((3.0, 4.0), 0.5);
        assert_eq!(m.rows[1], Row::Circle(at("0", "0"), v("5")));
        m.set_tool(Some(SkTool::Point));
        // on the rectangle's first corner, within reach: its name
        m.click((-10.1, -5.1), 0.5);
        assert!(
            matches!(&m.rows[2], Row::Pt(Pt::R(r)) if r.base.starts_with('l')),
            "{}",
            m.rows[2]
        );
        assert!(m.error.is_none());
    }

    #[test]
    fn a_dimension_drives_the_geometry_and_one_that_cannot_hold_is_refused_with_why() {
        let mut m = mode();
        m.rows.push(Row::Circle(at("0", "0"), v("5")));
        m.solve();
        let (row, val) = m.dimension_at((5.0, 0.0), 0.5).unwrap();
        assert_eq!((row, val), ((D::Dia, vec![rf("c1")]), 10.0));
        assert!(m.add(Row::Dim(D::Dia, vec![rf("c1")], Some(v("16")))));
        let s = m.solved.as_ref().unwrap();
        let id = s.names.iter().find(|n| n.0 == "c1").unwrap().1;
        assert!((s.solved.radius(id) - 8.0).abs() < 1e-9);
        // the same again at another size can't hold
        assert!(!m.add(Row::Dim(D::Dia, vec![rf("c1")], Some(v("20")))));
        assert!(m.error.is_some());
        assert_eq!(m.rows.len(), 2, "the rows are as they were");
        m.undo();
        assert_eq!(m.rows.len(), 1);
    }

    #[test]
    fn a_dimension_shows_as_written_and_a_change_to_it_drives_the_sketch() {
        let rows = vec![
            Row::Rect(v("0"), v("0"), v("w"), v("20")),
            Row::Dim(D::HDist, vec![rf("l1.a"), rf("l1.b")], Some(v("w"))),
            Row::Dim(D::VDist, vec![rf("l2.a"), rf("l2.b")], Some(v("20"))),
        ];
        let mut m = SketchMode::new(SketchFor::New, "xy".into(), Frame::default(), rows);
        m.set_params(vec![("w".into(), "30".into())]);
        assert!(m.error.is_none(), "{:?}", m.error);
        assert!(m.unchanged());
        let d = m.dimensions();
        assert_eq!(d.len(), 2);
        assert_eq!(d[0].2, v("w"), "a parameter shows as itself");
        assert!(
            m.replace(2, Row::Dim(D::VDist, vec![rf("l2.a"), rf("l2.b")], Some(v("25")))),
            "{:?}",
            m.error
        );
        let (p, q) = sk::line(m.solved.as_ref().unwrap(), "l2").unwrap();
        assert!((q.y - p.y - 25.0).abs() < 1e-9);
        assert!(!m.unchanged());
        assert!(!m.replace(
            2,
            Row::Dim(D::VDist, vec![rf("l2.a"), rf("l2.b")], Some(v("nope")))
        ));
        assert_eq!(
            m.rows[2],
            Row::Dim(D::VDist, vec![rf("l2.a"), rf("l2.b")], Some(v("25"))),
            "a bad one changes nothing"
        );
    }

    #[test]
    fn its_forge_block_reads_as_a_sketch_a_part_can_extrude() {
        let mut m = mode();
        m.set_tool(Some(SkTool::Rectangle));
        m.click((0.0, 0.0), 0.5);
        m.click((30.0, 20.0), 0.5);
        let block = crate::shell::fgsketch::block("plate", "xy", &m.rows).unwrap();
        let src = format!("{block}slab = extrude(plate, 5)\n");
        let (run, _) = forge_lang::run(&src, forge_lang::Options::default(), Default::default());
        assert!(run.errors.is_empty(), "{src}\n{:?}", run.errors);
        let body = run.body.expect("a solid");
        let volume = forge_topo::mass::mass(&body).unwrap().volume;
        assert!((volume - 3000.0).abs() < 1e-6, "{volume}");
    }
}
