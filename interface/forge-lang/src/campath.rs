//! Camera paths (`camera_path`): a keyframed camera for the app's preview and recordings, and for
//! `forgecad record --path`. Presentation only: nothing here enters the kernel's history, so the
//! build, its stages and fingerprints, the measures and every export are what they are without it
//! (research/gaps/robotics-rendering-plan.md §1).
//!
//! ```text
//! tour = camera_path(seconds: 8, keys: [{t: 0, view: "iso"},
//!                                       {t: 4, view: "front", dist: 300},
//!                                       {t: 8, view: "iso", turns: 1}])
//! orbit = camera_path(turntable: 1, seconds: 12)
//! ```
//!
//! The camera is the app's orbit camera, with z up. `yaw` is measured from +x toward +y, and
//! `pitch` is measured up from the xy plane, so the eye lies along (cos p cos y, cos p sin y, sin p)
//! from the target. A view word names the eye's direction: `front` looks from -y and `iso` from
//! (1, -1, 1).
//!
//! A value a key leaves out is held from the key before it. Before the first key that gives a
//! value, that value is the one that key gives. If no key gives a value, it is None: the
//! renderer's own view supplies it (a fit distance, the model's centre, the current field).
//! Between keys, `yaw` takes the shorter way round plus the key's `turns` whole turns.
//! `turntable:` turns the whole path that many times at a steady rate. Every number is
//! deterministic (`forge_math::dmath`), so the native and wasm builds sample the same camera.

use crate::builtins::{ANG, Args, LEN, not_in_sketch, num_of, point_of};
use crate::error::Error;
use crate::eval::{Eval, R, Value};
use crate::syntax::{Arg, Key, Span};
use crate::values::{Dim, Ty};
use forge_agent::json::Json;
use forge_math::dmath;
use std::f64::consts::{PI, TAU};

const KEYS: &[&str] = &["seconds", "keys", "turntable", "ease"];
/// The fields a key takes.
pub const KEY_FIELDS: &[&str] = &[
    "t", "view", "yaw", "pitch", "roll", "dist", "fov", "target", "turns",
];
/// The view words a key's `view:` takes, and the eye's direction from the target for each.
pub const VIEWS: &[(&str, [f64; 3])] = &[
    ("iso", [1.0, -1.0, 1.0]),
    ("front", [0.0, -1.0, 0.0]),
    ("back", [0.0, 1.0, 0.0]),
    ("right", [1.0, 0.0, 0.0]),
    ("left", [-1.0, 0.0, 0.0]),
    ("top", [0.0, 0.0, 1.0]),
    ("bottom", [0.0, 0.0, -1.0]),
];
const VIEW_WORDS: &[&str] = &["iso", "front", "back", "right", "left", "top", "bottom"];
/// The words `ease:` takes.
pub const EASES: &[&str] = &["smooth", "linear"];
/// A turntable's length when neither `seconds:` nor any key gives one.
pub const TURNTABLE_SECONDS: f64 = 12.0;

/// How the camera moves between keys.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ease {
    /// A monotone cubic (Fritsch-Carlson) that starts and ends at rest and never overshoots a key.
    Smooth,
    /// Straight from key to key.
    Linear,
}

/// One key as written, with each value in radians or mm. None means the key does not give it.
#[derive(Clone, Debug, PartialEq)]
pub struct CamKey {
    pub t: f64,
    pub view: Option<&'static str>,
    pub yaw: Option<f64>,
    pub pitch: Option<f64>,
    pub roll: Option<f64>,
    pub dist: Option<f64>,
    pub fov: Option<f64>,
    pub target: Option<[f64; 3]>,
    /// Whole turns added to the yaw on the way into this key (the sign gives the direction).
    pub turns: f64,
}

/// A camera at one instant. None means the path does not say, and the renderer's own view
/// supplies the value.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CamSample {
    pub yaw: Option<f64>,
    pub pitch: Option<f64>,
    pub roll: Option<f64>,
    pub dist: Option<f64>,
    pub fov: Option<f64>,
    pub target: Option<[f64; 3]>,
    /// The turntable's turn so far (radians), added to the yaw: on its own when no key gives one.
    pub spin: f64,
}

impl CamSample {
    pub fn json(&self, t: f64) -> Json {
        let opt = |v: Option<f64>| v.map_or(Json::Null, Json::from);
        let deg = |v: Option<f64>| v.map_or(Json::Null, |r| Json::from(r.to_degrees()));
        Json::obj(vec![
            ("t", t.into()),
            ("yaw_deg", deg(self.yaw)),
            ("pitch_deg", deg(self.pitch)),
            ("roll_deg", deg(self.roll)),
            ("dist_mm", opt(self.dist)),
            ("fov_deg", deg(self.fov)),
            (
                "target_mm",
                self.target.map_or(Json::Null, |p| {
                    Json::Arr(p.iter().map(|v| Json::from(*v)).collect())
                }),
            ),
            ("spin_deg", self.spin.to_degrees().into()),
        ])
    }
}

/// A camera path as the run ends: what the app plays and records.
#[derive(Clone, Debug, PartialEq)]
pub struct CamPath {
    pub id: String,
    /// The statement that makes it.
    pub span: Span,
    pub seconds: f64,
    /// Whole or partial turns over the path's length.
    pub turntable: f64,
    pub ease: Ease,
    pub keys: Vec<CamKey>,
    /// The params it reads, which count as used by it.
    pub reads: Vec<crate::error::ParamKey>,
}

/// The yaw and pitch of an eye direction from the target.
pub fn view_angles(d: [f64; 3]) -> (f64, f64) {
    let flat = (d[0] * d[0] + d[1] * d[1]).sqrt();
    if flat < 1e-12 {
        // straight down or up: front's yaw, so the picture keeps +y up
        return (-PI / 2.0, if d[2] > 0.0 { PI / 2.0 } else { -PI / 2.0 });
    }
    (dmath::atan2(d[1], d[0]), dmath::atan2(d[2], flat))
}

/// An angle wrapped into [-π, π).
fn wrap_pi(a: f64) -> f64 {
    let w = dmath::wrap_tau(a + PI);
    w - PI
}

/// The cubic Hermite tangents at the points: monotone (Fritsch-Carlson), at rest at both ends.
fn tangents(ts: &[f64], vs: &[f64]) -> Vec<f64> {
    let n = ts.len();
    let mut m = vec![0.0; n];
    if n < 3 {
        return m;
    }
    let sec: Vec<f64> = (0..n - 1)
        .map(|i| (vs[i + 1] - vs[i]) / (ts[i + 1] - ts[i]))
        .collect();
    for i in 1..n - 1 {
        let (a, b) = (sec[i - 1], sec[i]);
        m[i] = if a * b <= 0.0 {
            0.0
        } else {
            // the weighted harmonic mean keeps each piece monotone
            let (h0, h1) = (ts[i] - ts[i - 1], ts[i + 1] - ts[i]);
            let (w1, w2) = (2.0 * h1 + h0, h1 + 2.0 * h0);
            (w1 + w2) / (w1 / a + w2 / b)
        };
    }
    m
}

/// The value at `t` of the curve through (ts, vs).
fn curve(ts: &[f64], vs: &[f64], ms: &[f64], ease: Ease, t: f64) -> f64 {
    let n = ts.len();
    if t <= ts[0] {
        return vs[0];
    }
    if t >= ts[n - 1] {
        return vs[n - 1];
    }
    let i = ts.partition_point(|x| *x <= t).saturating_sub(1).min(n - 2);
    let h = ts[i + 1] - ts[i];
    let s = (t - ts[i]) / h;
    match ease {
        Ease::Linear => vs[i] + (vs[i + 1] - vs[i]) * s,
        Ease::Smooth => {
            let (s2, s3) = (s * s, s * s * s);
            let h00 = 2.0 * s3 - 3.0 * s2 + 1.0;
            let h10 = s3 - 2.0 * s2 + s;
            let h01 = -2.0 * s3 + 3.0 * s2;
            let h11 = s3 - s2;
            h00 * vs[i] + h10 * h * ms[i] + h01 * vs[i + 1] + h11 * h * ms[i + 1]
        }
    }
}

/// One channel resolved at every key: what the key gives, else the one before, else the first given.
fn held(keys: &[CamKey], get: impl Fn(&CamKey) -> Option<f64>) -> Option<Vec<f64>> {
    let first = keys.iter().find_map(&get)?;
    let mut last = first;
    Some(
        keys.iter()
            .map(|k| {
                if let Some(v) = get(k) {
                    last = v;
                }
                last
            })
            .collect(),
    )
}

impl CamPath {
    /// The key's yaw, from its `yaw:` or its view.
    fn key_yaw(k: &CamKey) -> Option<f64> {
        k.yaw.or(k.view.map(|v| view_angles(view_dir(v)).0))
    }
    fn key_pitch(k: &CamKey) -> Option<f64> {
        k.pitch.or(k.view.map(|v| view_angles(view_dir(v)).1))
    }

    /// The camera at `t` seconds, held at the ends.
    pub fn sample(&self, t: f64) -> CamSample {
        let t = t.clamp(0.0, self.seconds);
        let ts: Vec<f64> = self.keys.iter().map(|k| k.t).collect();
        let along = |vs: Option<Vec<f64>>| {
            vs.map(|vs| {
                let ms = tangents(&ts, &vs);
                curve(&ts, &vs, &ms, self.ease, t)
            })
        };
        let yaw = held(&self.keys, Self::key_yaw).map(|vs| {
            // unwrapped: the shorter way to each, plus its turns
            let mut out = Vec::with_capacity(vs.len());
            for (i, v) in vs.iter().enumerate() {
                out.push(match out.last() {
                    None => *v,
                    Some(p) => p + wrap_pi(v - p) + TAU * self.keys[i].turns,
                });
            }
            out
        });
        let ln = |k: &CamKey| k.dist.map(dmath::ln);
        let tan_ln = |k: &CamKey| k.fov.map(|f| dmath::ln(tan(f * 0.5)));
        let target = (0..3)
            .map(|c| along(held(&self.keys, |k| k.target.map(|p| p[c]))))
            .collect::<Option<Vec<f64>>>()
            .map(|v| [v[0], v[1], v[2]]);
        CamSample {
            yaw: along(yaw),
            pitch: along(held(&self.keys, Self::key_pitch)),
            roll: along(held(&self.keys, |k| k.roll)),
            dist: along(held(&self.keys, ln)).map(dmath::exp),
            fov: along(held(&self.keys, tan_ln)).map(|v| 2.0 * dmath::atan(dmath::exp(v))),
            target,
            spin: if self.seconds > 0.0 {
                TAU * self.turntable * t / self.seconds
            } else {
                0.0
            },
        }
    }

    pub fn json(&self) -> Json {
        let opt = |v: Option<f64>| v.map_or(Json::Null, Json::from);
        let deg = |v: Option<f64>| v.map_or(Json::Null, |r| Json::from(r.to_degrees()));
        Json::obj(vec![
            ("id", self.id.as_str().into()),
            ("seconds", self.seconds.into()),
            ("turntable", self.turntable.into()),
            (
                "ease",
                match self.ease {
                    Ease::Smooth => "smooth",
                    Ease::Linear => "linear",
                }
                .into(),
            ),
            (
                "keys",
                Json::Arr(
                    self.keys
                        .iter()
                        .map(|k| {
                            Json::obj(vec![
                                ("t", k.t.into()),
                                ("view", k.view.map_or(Json::Null, Json::from)),
                                ("yaw_deg", deg(k.yaw)),
                                ("pitch_deg", deg(k.pitch)),
                                ("roll_deg", deg(k.roll)),
                                ("dist_mm", opt(k.dist)),
                                ("fov_deg", deg(k.fov)),
                                (
                                    "target_mm",
                                    k.target.map_or(Json::Null, |p| {
                                        Json::Arr(p.iter().map(|v| Json::from(*v)).collect())
                                    }),
                                ),
                                ("turns", k.turns.into()),
                            ])
                        })
                        .collect(),
                ),
            ),
        ])
    }
}

/// tan through the deterministic sine and cosine.
fn tan(x: f64) -> f64 {
    let (s, c) = dmath::sin_cos(x);
    s / c
}

/// The eye direction of a view word.
pub fn view_dir(w: &str) -> [f64; 3] {
    VIEWS.iter().find(|v| v.0 == w).map_or([1.0, -1.0, 1.0], |v| v.1)
}

/// A number, plain or in seconds-like Count/Ratio, for times and turns.
fn plain(v: Value, span: Span, what: &'static str) -> R<f64> {
    Ok(num_of(v, &[Dim::Count, Dim::Ratio], span, what)?.v)
}

/// `camera_path(seconds:, keys: [{t:, ..}, ..], turntable:, ease:)`.
pub fn camera_path(ev: &mut Eval, args: &[Arg], span: Span) -> R<Value> {
    not_in_sketch(ev, "camera_path", span)?;
    let id = ev.take_id("camera_path", span)?;
    let a = Args::bind(ev, "camera_path", KEYS, args, span)?;
    let ease = match crate::wired::word(&a, "ease", EASES)? {
        Some("linear") => Ease::Linear,
        _ => Ease::Smooth,
    };
    let turntable = match a.opt("turntable") {
        None => 0.0,
        Some(v) => plain(v, a.span("turntable"), "a turntable's turns")?,
    };
    let ks = a.span("keys");
    let mut keys: Vec<CamKey> = vec![];
    match a.opt("keys") {
        None => {}
        Some(Value::List(items)) => {
            for item in items.iter() {
                keys.push(key_of(ev, item, ks)?);
            }
        }
        Some(o) => {
            return Err(Error::WrongType {
                span: ks,
                what: "a camera path's keys (a list of {t: .., ..})",
                want: Ty::List,
                found: o.ty(),
            });
        }
    }
    for w in keys.windows(2) {
        if w[1].t <= w[0].t {
            return Err(Error::BadValue {
                span: ks,
                what: "a camera key's time (each later than the one before)",
                value: w[1].t,
            });
        }
    }
    if keys.first().is_some_and(|k| k.t < 0.0) {
        return Err(Error::BadValue {
            span: ks,
            what: "a camera key's time (0 or more seconds)",
            value: keys[0].t,
        });
    }
    if keys.is_empty() && turntable == 0.0 {
        return Err(Error::MissingArg {
            span,
            func: "camera_path",
            arg: "keys (or turntable)",
        });
    }
    let seconds = match a.opt("seconds") {
        Some(v) => plain(v, a.span("seconds"), "a camera path's seconds")?,
        None => keys
            .last()
            .map(|k| k.t)
            .filter(|t| *t > 0.0)
            .unwrap_or(TURNTABLE_SECONDS),
    };
    if !seconds.is_finite() || seconds <= 0.0 {
        return Err(Error::BadValue {
            span: a.span("seconds"),
            what: "a camera path's length (more than 0 seconds)",
            value: seconds,
        });
    }
    if let Some(k) = keys.last()
        && k.t > seconds
    {
        return Err(Error::BadValue {
            span: ks,
            what: "a camera key's time (within the path's seconds)",
            value: k.t,
        });
    }
    let reads = std::mem::take(&mut ev.reads)
        .iter()
        .map(|k| (**k).clone())
        .collect();
    ev.campaths.push(CamPath {
        id: id.clone(),
        span,
        seconds,
        turntable,
        ease,
        keys,
        reads,
    });
    Ok(Value::Str(id.into()))
}

/// One `{t: .., ..}` key.
fn key_of(ev: &Eval, item: &Value, span: Span) -> R<CamKey> {
    let Value::Map(m) = item else {
        return Err(Error::WrongType {
            span,
            what: "a camera key ({t: seconds, view: .., ..})",
            want: Ty::Map,
            found: item.ty(),
        });
    };
    let mut k = CamKey {
        t: f64::NAN,
        view: None,
        yaw: None,
        pitch: None,
        roll: None,
        dist: None,
        fov: None,
        target: None,
        turns: 0.0,
    };
    for (key, v) in m.iter() {
        let name = match key {
            Key::Label(l) => l.as_str(),
            Key::Ix(_) => "",
        };
        let v = v.clone();
        match name {
            "t" => k.t = plain(v, span, "a camera key's time")?,
            "turns" => k.turns = plain(v, span, "a camera key's turns")?,
            "yaw" => k.yaw = Some(num_of(v, ANG, span, "a camera key's yaw")?.v),
            "pitch" => {
                let p = num_of(v, ANG, span, "a camera key's pitch")?.v;
                if p.abs() > PI / 2.0 + 1e-12 {
                    return Err(Error::BadValue {
                        span,
                        what: "a camera key's pitch (-90deg to 90deg)",
                        value: p.to_degrees(),
                    });
                }
                k.pitch = Some(p);
            }
            "roll" => k.roll = Some(num_of(v, ANG, span, "a camera key's roll")?.v),
            "fov" => {
                let f = num_of(v, ANG, span, "a camera key's field of view")?.v;
                if !(f > 0.0 && f < PI) {
                    return Err(Error::BadValue {
                        span,
                        what: "a camera key's field of view (between 0deg and 180deg)",
                        value: f.to_degrees(),
                    });
                }
                k.fov = Some(f);
            }
            "dist" => {
                let d = num_of(v, LEN, span, "a camera key's distance")?.v;
                if !d.is_finite() || d <= 0.0 {
                    return Err(Error::BadValue {
                        span,
                        what: "a camera key's distance (more than 0)",
                        value: d,
                    });
                }
                k.dist = Some(d);
            }
            "target" => {
                k.target = Some(match v {
                    Value::Tuple(t) if t.len() == 3 => {
                        let c = |i: usize| -> R<f64> {
                            Ok(num_of(t[i].clone(), LEN, span, "a camera target's coordinate")?.v)
                        };
                        [c(0)?, c(1)?, c(2)?]
                    }
                    o => {
                        let p = point_of(ev, o, span)?;
                        [p.x, p.y, p.z]
                    }
                });
            }
            "view" => {
                let Value::Str(s) = &v else {
                    return Err(Error::WrongType {
                        span,
                        what: "a camera key's view",
                        want: Ty::Str,
                        found: v.ty(),
                    });
                };
                match VIEW_WORDS.iter().find(|w| ***w == **s) {
                    Some(w) => k.view = Some(w),
                    None => {
                        return Err(crate::feat_error::FeatError::UnknownWord {
                            span,
                            arg: "view",
                            word: s.to_string(),
                            allowed: VIEW_WORDS,
                        }
                        .into());
                    }
                }
            }
            other => {
                return Err(Error::UnknownArg {
                    span,
                    func: "a camera key",
                    arg: other.to_string(),
                });
            }
        }
    }
    if k.t.is_nan() {
        return Err(Error::MissingArg {
            span,
            func: "a camera key",
            arg: "t",
        });
    }
    if k.view.is_some() && (k.yaw.is_some() || k.pitch.is_some()) {
        return Err(Error::BadValue {
            span,
            what: "a camera key with both view and yaw or pitch (give one)",
            value: k.t,
        });
    }
    Ok(k)
}

/// A number as a key writes it: at most `places` decimals, no trailing zeros.
fn fmt(v: f64, places: usize) -> String {
    let s = format!("{v:.places$}");
    let s = if s.contains('.') {
        s.trim_end_matches('0').trim_end_matches('.').to_string()
    } else {
        s
    };
    if s == "-0" { "0".into() } else { s }
}

/// A view's camera as a key's text, at `t` seconds: angles in degrees to 0.1, mm to 0.1. The
/// field and roll are written only when they differ from the app's (45deg, 0).
pub fn key_text(t: f64, yaw: f64, pitch: f64, roll: f64, dist: f64, fov: f64, target: [f64; 3]) -> String {
    let mut s = format!(
        "{{t: {}, yaw: {}deg, pitch: {}deg, dist: {}, target: ({}, {}, {})",
        fmt(t, 2),
        fmt(wrap_pi(yaw).to_degrees(), 1),
        fmt(pitch.to_degrees(), 1),
        fmt(dist, 1),
        fmt(target[0], 1),
        fmt(target[1], 1),
        fmt(target[2], 1)
    );
    if (fov.to_degrees() - 45.0).abs() > 0.05 {
        s.push_str(&format!(", fov: {}deg", fmt(fov.to_degrees(), 1)));
    }
    if roll.to_degrees().abs() > 0.05 {
        s.push_str(&format!(", roll: {}deg", fmt(roll.to_degrees(), 1)));
    }
    s.push('}');
    s
}

/// The text of the `keys:` list of the call at `call` (its source text), each key's text as
/// written. None: the call has no `keys:`; Err: its keys are not a list written out.
fn written_keys(call: &str) -> Result<Option<Vec<String>>, String> {
    let b = call.as_bytes();
    let (mut depth, mut i) = (0i32, 0usize);
    let mut in_str = false;
    while i < b.len() {
        let ch = b[i];
        if in_str {
            if ch == b'"' {
                in_str = false;
            }
            i += 1;
            continue;
        }
        match ch {
            b'"' => in_str = true,
            b'#' => {
                while i < b.len() && b[i] != b'\n' {
                    i += 1;
                }
                continue;
            }
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => depth -= 1,
            b'k' if depth == 1
                && call[i..].starts_with("keys")
                && (i == 0 || !(b[i - 1].is_ascii_alphanumeric() || b[i - 1] == b'_')) =>
            {
                let rest = call[i + 4..].trim_start();
                if let Some(v) = rest.strip_prefix(':') {
                    let v = v.trim_start();
                    let start = call.len() - v.len();
                    if !v.starts_with('[') {
                        return Err("its keys are not a list written out".into());
                    }
                    // the items at the list's own depth
                    let (mut d, mut from, mut items, mut q) = (0i32, start + 1, vec![], false);
                    for (k, c) in call[start..].char_indices() {
                        let at = start + k;
                        if q {
                            q = c != '"';
                            continue;
                        }
                        match c {
                            '"' => q = true,
                            '(' | '[' | '{' => d += 1,
                            ')' | ']' | '}' => {
                                d -= 1;
                                if d == 0 {
                                    let last = call[from..at].trim();
                                    if !last.is_empty() {
                                        items.push(last.to_string());
                                    }
                                    return Ok(Some(items));
                                }
                            }
                            ',' if d == 1 => {
                                items.push(call[from..at].trim().to_string());
                                from = at + 1;
                            }
                            _ => {}
                        }
                    }
                    return Err("its keys list is not closed".into());
                }
            }
            _ => {}
        }
        i += 1;
    }
    Ok(None)
}

/// The `keys:` text of `path` with `key` (a key's text, at `t` seconds) in its place by time: a
/// key already within a millisecond of `t` is replaced. Every other key is kept as written, its
/// params and expressions with it. `src` is the document's text.
pub fn keys_with(src: &str, path: &CamPath, key: &str, t: f64) -> Result<String, String> {
    let call = src
        .get(path.span.lo as usize..path.span.hi as usize)
        .ok_or("the path's text is not in the document")?;
    let mut items = written_keys(call)?.unwrap_or_default();
    if items.len() != path.keys.len() {
        return Err("its keys are made by an expression, not written one by one".into());
    }
    let times: Vec<f64> = path.keys.iter().map(|k| k.t).collect();
    match times.iter().position(|x| (x - t).abs() < 1e-3) {
        Some(k) => items[k] = key.to_string(),
        None => {
            let at = times.partition_point(|x| *x < t);
            items.insert(at, key.to_string());
        }
    }
    Ok(format!("[{}]", items.join(", ")))
}

/// A query's failure: `{ok: false, error: {kind, message}}` and its words.
fn refused(kind: &str, text: String) -> crate::query::Answer {
    crate::query::Answer {
        ok: false,
        text: format!("error {kind}: {text}"),
        json: Json::obj(vec![
            ("ok", false.into()),
            (
                "error",
                Json::obj(vec![("kind", kind.into()), ("message", text.as_str().into())]),
            ),
        ]),
    }
}

/// `query F campath [NAME] [at T] [step S]`: the path's keys and its camera at T, or every S
/// seconds (by default each second, and at each key). Schema `forgecad.campath/1`.
pub fn ask(
    src: &str,
    dir: Option<std::path::PathBuf>,
    root: Option<std::path::PathBuf>,
    words: &[String],
) -> crate::query::Answer {
    let (mut name, mut at, mut step) = (None, None, 1.0);
    let mut w = words.iter();
    while let Some(x) = w.next() {
        let num = |v: Option<&String>, what: &str| -> Result<f64, String> {
            v.and_then(|s| s.parse::<f64>().ok())
                .filter(|v| v.is_finite())
                .ok_or(format!("campath: {what} takes a number of seconds"))
        };
        let r = match x.as_str() {
            "at" => num(w.next(), "at").map(|v| at = Some(v)),
            "step" => num(w.next(), "step").and_then(|v| {
                if v > 0.0 {
                    step = v;
                    Ok(())
                } else {
                    Err("campath: step is more than 0 seconds".into())
                }
            }),
            n if name.is_none() => {
                name = Some(n.to_string());
                Ok(())
            }
            other => Err(format!("campath: {other:?} is not NAME, at T or step S")),
        };
        if let Err(e) = r {
            return refused("Query", e);
        }
    }
    let opts = crate::Options {
        dir,
        root,
        ..Default::default()
    };
    let run = crate::run(src, opts, Default::default()).0;
    if let Some(e) = run.errors.first() {
        return refused("NotBuilt", format!("{}: {}", e.kind(), e.text()));
    }
    let path = match &name {
        Some(n) => run.campaths.iter().find(|p| p.id == *n),
        None if run.campaths.len() == 1 => run.campaths.first(),
        None => None,
    };
    let Some(p) = path else {
        let ids: Vec<&str> = run.campaths.iter().map(|p| p.id.as_str()).collect();
        let why = match &name {
            Some(n) => format!("no camera path {n:?} (the document's: {ids:?})"),
            None if ids.is_empty() => "the document has no camera_path".to_string(),
            None => format!("name one of the document's camera paths: {ids:?}"),
        };
        return refused("NoSuchPath", why);
    };
    let times: Vec<f64> = match at {
        Some(t) => vec![t.clamp(0.0, p.seconds)],
        None => {
            let n = (p.seconds / step).floor() as usize;
            let mut ts: Vec<f64> = (0..=n).map(|k| k as f64 * step).collect();
            ts.extend(p.keys.iter().map(|k| k.t));
            ts.push(p.seconds);
            ts.sort_by(f64::total_cmp);
            ts.dedup_by(|a, b| (*a - *b).abs() < 1e-9);
            ts
        }
    };
    let samples: Vec<Json> = times.iter().map(|t| p.sample(*t).json(*t)).collect();
    let mut text = format!(
        "camera path {}: {} s, {} keys, turntable {}\n",
        p.id,
        forge_agent::short(p.seconds),
        p.keys.len(),
        forge_agent::short(p.turntable)
    );
    for (t, s) in times.iter().map(|t| (*t, p.sample(*t))) {
        let f = |v: Option<f64>| v.map_or("view".into(), |v| forge_agent::short(v.to_degrees()));
        let _ = std::fmt::Write::write_fmt(
            &mut text,
            format_args!(
                "t {}: yaw {} pitch {} dist {} spin {}\n",
                forge_agent::short(t),
                f(s.yaw),
                f(s.pitch),
                s.dist.map_or("fit".into(), forge_agent::short),
                forge_agent::short(s.spin.to_degrees())
            ),
        );
    }
    crate::query::Answer {
        ok: true,
        text,
        json: Json::obj(vec![
            ("ok", true.into()),
            ("schema", "forgecad.campath/1".into()),
            ("path", p.json()),
            ("samples", Json::Arr(samples)),
        ]),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn path(ease: Ease, keys: Vec<CamKey>, seconds: f64, turntable: f64) -> CamPath {
        CamPath {
            id: "p".into(),
            span: Span::default(),
            seconds,
            turntable,
            ease,
            keys,
            reads: vec![],
        }
    }
    fn key(t: f64) -> CamKey {
        CamKey {
            t,
            view: None,
            yaw: None,
            pitch: None,
            roll: None,
            dist: None,
            fov: None,
            target: None,
            turns: 0.0,
        }
    }

    #[test]
    fn a_key_is_written_and_put_in_its_place() {
        let k = key_text(
            2.5,
            (-45f64).to_radians(),
            0.6155,
            0.0,
            312.44,
            45f64.to_radians(),
            [30.0, 15.0, -0.0],
        );
        assert_eq!(
            k,
            "{t: 2.5, yaw: -45deg, pitch: 35.3deg, dist: 312.4, target: (30, 15, 0)}"
        );
        let wide = key_text(1.0, 0.0, 0.0, 0.1, 10.0, 60f64.to_radians(), [0.0; 3]);
        assert!(wide.ends_with(", fov: 60deg, roll: 5.7deg}"), "{wide}");
        let src = "p = camera_path(seconds: 8, keys: [{t: 0, view: \"iso\", dist: far * 2},\n  {t: 8, view: \"top\"}])";
        let mut p = path(Ease::Smooth, vec![key(0.0), key(8.0)], 8.0, 0.0);
        p.span = Span::new(4, src.len());
        // between: in its place, the others as written
        assert_eq!(
            keys_with(src, &p, "{t: 3}", 3.0).unwrap(),
            "[{t: 0, view: \"iso\", dist: far * 2}, {t: 3}, {t: 8, view: \"top\"}]"
        );
        // at a key's time: that key replaced
        assert_eq!(
            keys_with(src, &p, "{t: 8, view: \"left\"}", 8.0).unwrap(),
            "[{t: 0, view: \"iso\", dist: far * 2}, {t: 8, view: \"left\"}]"
        );
        // no keys yet (a turntable): the first
        let src = "p = camera_path(turntable: 1)";
        let mut p = path(Ease::Smooth, vec![], 12.0, 1.0);
        p.span = Span::new(4, src.len());
        assert_eq!(keys_with(src, &p, "{t: 0}", 0.0).unwrap(), "[{t: 0}]");
        // keys from a name: not ours to rewrite
        let src = "p = camera_path(keys: ks)";
        p.span = Span::new(4, src.len());
        assert!(keys_with(src, &p, "{t: 0}", 0.0).is_err());
    }

    #[test]
    fn views_are_the_eyes_directions() {
        let (y, p) = view_angles(view_dir("iso"));
        assert!((y.to_degrees() + 45.0).abs() < 1e-12);
        assert!((p - dmath::atan(1.0 / 2f64.sqrt())).abs() < 1e-12);
        let (y, p) = view_angles(view_dir("front"));
        assert!((y.to_degrees() + 90.0).abs() < 1e-12 && p == 0.0);
        let (y, p) = view_angles(view_dir("top"));
        assert!((y.to_degrees() + 90.0).abs() < 1e-12 && (p.to_degrees() - 90.0).abs() < 1e-12);
    }

    #[test]
    fn the_smooth_curve_rests_at_the_ends_and_never_overshoots() {
        let ts = [0.0, 1.0, 2.0, 4.0];
        let vs = [0.0, 10.0, 10.0, 30.0];
        let ms = tangents(&ts, &vs);
        assert_eq!(ms[0], 0.0);
        assert_eq!(ms[3], 0.0);
        // a flat stretch stays flat: monotone
        assert_eq!(ms[1], 0.0);
        for k in 0..=400 {
            let t = k as f64 / 100.0;
            let v = curve(&ts, &vs, &ms, Ease::Smooth, t);
            assert!((-1e-12..=30.0 + 1e-12).contains(&v), "{t}: {v}");
            if (1.0..=2.0).contains(&t) {
                assert!((v - 10.0).abs() < 1e-12);
            }
        }
        assert_eq!(curve(&ts, &vs, &ms, Ease::Smooth, 1.0), 10.0);
        assert_eq!(curve(&ts, &vs, &ms, Ease::Linear, 3.0), 20.0);
    }

    #[test]
    fn a_value_a_key_leaves_out_is_held() {
        let mut a = key(0.0);
        a.dist = Some(100.0);
        a.yaw = Some(0.0);
        let mut b = key(2.0);
        b.yaw = Some(1.0);
        let mut c = key(4.0);
        c.dist = Some(400.0);
        let p = path(Ease::Linear, vec![a, b, c], 4.0, 0.0);
        // held at 100 to t = 2, then out to 400 (geometrically: the zoom looks even)
        assert!((p.sample(1.0).dist.unwrap() - 100.0).abs() < 1e-9);
        assert!((p.sample(3.0).dist.unwrap() - 200.0).abs() < 1e-9);
        assert!((p.sample(4.0).yaw.unwrap() - 1.0).abs() < 1e-12);
        // never given: the renderer's
        assert_eq!(p.sample(1.0).target, None);
        assert_eq!(p.sample(1.0).pitch, None);
    }

    #[test]
    fn yaw_takes_the_short_way_and_turns_add_whole_turns() {
        let mut a = key(0.0);
        a.yaw = Some(170f64.to_radians());
        let mut b = key(1.0);
        b.yaw = Some((-170f64).to_radians());
        let p = path(Ease::Linear, vec![a.clone(), b.clone()], 1.0, 0.0);
        // through 180, not back through 0
        assert!((p.sample(0.5).yaw.unwrap().to_degrees() - 180.0).abs() < 1e-9);
        b.turns = 1.0;
        let p = path(Ease::Linear, vec![a, b], 1.0, 0.0);
        assert!((p.sample(1.0).yaw.unwrap().to_degrees() - (190.0 + 360.0)).abs() < 1e-9);
    }

    #[test]
    fn a_turntable_turns_at_a_steady_rate() {
        let p = path(Ease::Smooth, vec![], 12.0, 1.0);
        assert_eq!(p.sample(0.0).spin, 0.0);
        assert!((p.sample(3.0).spin - TAU / 4.0).abs() < 1e-12);
        assert!((p.sample(12.0).spin - TAU).abs() < 1e-12);
        // held past its end
        assert!((p.sample(20.0).spin - TAU).abs() < 1e-12);
        assert_eq!(p.sample(3.0).yaw, None);
    }

    #[test]
    fn the_field_eases_through_its_tangent() {
        let mut a = key(0.0);
        a.fov = Some(20f64.to_radians());
        let mut b = key(1.0);
        b.fov = Some(60f64.to_radians());
        let p = path(Ease::Linear, vec![a, b], 1.0, 0.0);
        let mid = p.sample(0.5).fov.unwrap();
        let want = 2.0 * dmath::atan((tan(10f64.to_radians()) * tan(30f64.to_radians())).sqrt());
        assert!(
            (mid - want).abs() < 1e-9,
            "{} {}",
            mid.to_degrees(),
            want.to_degrees()
        );
    }
}
