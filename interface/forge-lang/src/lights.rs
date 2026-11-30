//! A document's lights (`lights`): how the app lights this part, saved with it. Presentation only:
//! nothing here enters the kernel's history, so the build, its stages and fingerprints, the
//! measures and every export are what they are without it (research/gaps/robotics-rendering-plan.md
//! §2).
//!
//! ```text
//! scene = lights(style: "studio")
//! scene = lights(style: "warm_light", key: {dir: (1, -1, 2), frame: "world", strength: 0.7},
//!                studio: "softbox", turn: 30deg, strength: 1.5, exposure: 0.5)
//! ```
//!
//! `style:` is one of the viewport's lighting styles: a key light, a fill light, the room's light
//! from below and above, and the highlights. `key:` and `fill:` change that style's lights, each
//! field that is given (`dir`, `frame`, `colour`, `strength`). `studio:` and its `turn:`,
//! `strength:` and `exposure:` are Render Studio's lighting: `"softbox"` (the drawn studio) or an
//! HDRI by the name its manifest gives. A document has one `lights(..)`. With none, the app's own
//! settings light it, as before.

use crate::builtins::{ANG, Args, not_in_sketch, num_of};
use crate::error::Error;
use crate::eval::{Eval, R, Value};
use crate::syntax::{Arg, Key, Span};
use crate::values::{Dim, Ty};
use forge_agent::json::Json;

const KEYS: &[&str] = &["style", "key", "fill", "studio", "turn", "strength", "exposure"];
/// The viewport's lighting styles (forge-render `data/lighting_styles.csv`, in its order; a
/// forge-render test checks the two agree). `studio` is the default, and the studio set.
pub const STYLES: &[&str] = &[
    "studio",
    "two_lights",
    "cool_light",
    "warm_light",
    "grid_light",
    "sharp_highlights",
    "soft_light",
    "dark_sky",
];
/// The fields a light's keyed literal takes.
pub const LIGHT_FIELDS: &[&str] = &["dir", "frame", "colour", "strength"];
/// A light's `frame:`: its direction in the eye's frame (right, up, back) or the world's.
pub const FRAMES: &[&str] = &["eye", "world"];
/// Render Studio's drawn studio, the word `studio:` takes for it.
pub const SOFTBOX: &str = "softbox";

/// What a `key:` or `fill:` changes of its style's light; None: the style's.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LightSet {
    /// A unit direction toward the light.
    pub dir: Option<[f64; 3]>,
    pub eye: Option<bool>,
    /// Linear 0..1 per channel of the sRGB colour written.
    pub colour: Option<[f64; 3]>,
    pub strength: Option<f64>,
}

impl LightSet {
    fn json(&self) -> Json {
        let v3 = |v: Option<[f64; 3]>| {
            v.map_or(Json::Null, |p| {
                Json::Arr(p.iter().map(|x| Json::from(*x)).collect())
            })
        };
        Json::obj(vec![
            ("dir", v3(self.dir)),
            (
                "frame",
                self.eye
                    .map_or(Json::Null, |e| if e { "eye" } else { "world" }.into()),
            ),
            ("colour", v3(self.colour)),
            ("strength", self.strength.map_or(Json::Null, Json::from)),
        ])
    }
}

/// The document's lights as the run ends: what the app lights the part with.
#[derive(Clone, Debug, PartialEq)]
pub struct DocLights {
    pub id: String,
    pub span: Span,
    pub style: &'static str,
    pub key: LightSet,
    pub fill: LightSet,
    /// Render Studio's lighting: `softbox` or an HDRI's name; None: the Studio's own choice.
    pub studio: Option<String>,
    /// Its turn about z (radians), strength (times) and exposure (stops).
    pub turn: Option<f64>,
    pub strength: Option<f64>,
    pub exposure: Option<f64>,
    pub reads: Vec<crate::error::ParamKey>,
}

impl DocLights {
    pub fn json(&self) -> Json {
        let opt = |v: Option<f64>| v.map_or(Json::Null, Json::from);
        Json::obj(vec![
            ("id", self.id.as_str().into()),
            ("style", self.style.into()),
            ("key", self.key.json()),
            ("fill", self.fill.json()),
            ("studio", self.studio.as_deref().map_or(Json::Null, Json::from)),
            (
                "turn_deg",
                self.turn.map_or(Json::Null, |r| Json::from(r.to_degrees())),
            ),
            ("strength", opt(self.strength)),
            ("exposure", opt(self.exposure)),
        ])
    }
}

/// `#RRGGBB` (or `RRGGBB`) as linear 0..1 channels; None: not such a colour.
pub fn colour_of(s: &str) -> Option<[f64; 3]> {
    let h = s.strip_prefix('#').unwrap_or(s);
    if h.len() != 6 || !h.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let c = |k: usize| {
        u8::from_str_radix(&h[k..k + 2], 16)
            .ok()
            .map(|v| v as f64 / 255.0)
    };
    Some([c(0)?, c(2)?, c(4)?])
}

fn plain(v: Value, span: Span, what: &'static str) -> R<f64> {
    Ok(num_of(v, &[Dim::Count, Dim::Ratio], span, what)?.v)
}

/// One `{dir:, frame:, colour:, strength:}`.
fn light_of(v: &Value, span: Span) -> R<LightSet> {
    let Value::Map(m) = v else {
        return Err(Error::WrongType {
            span,
            what: "a light ({dir: (x, y, z), frame: .., colour: \"#RRGGBB\", strength: ..})",
            want: Ty::Map,
            found: v.ty(),
        });
    };
    let mut l = LightSet::default();
    for (key, v) in m.iter() {
        let name = match key {
            Key::Label(s) => s.as_str(),
            Key::Ix(_) => "",
        };
        match name {
            "dir" => {
                let d = match v {
                    Value::Tuple(t) if t.len() == 3 => [
                        plain(t[0].clone(), span, "a light's direction")?,
                        plain(t[1].clone(), span, "a light's direction")?,
                        plain(t[2].clone(), span, "a light's direction")?,
                    ],
                    Value::Dir(d) | Value::WorldDir(d) => [d.x, d.y, d.z],
                    o => {
                        return Err(Error::WrongType {
                            span,
                            what: "a light's direction ((x, y, z) toward the light)",
                            want: Ty::Tuple,
                            found: o.ty(),
                        });
                    }
                };
                let len = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
                if !len.is_finite() || len < 1e-9 {
                    return Err(Error::BadValue {
                        span,
                        what: "a light's direction (not zero)",
                        value: len,
                    });
                }
                l.dir = Some(d.map(|c| c / len));
            }
            "frame" => {
                let Value::Str(s) = v else {
                    return Err(Error::WrongType {
                        span,
                        what: "a light's frame",
                        want: Ty::Str,
                        found: v.ty(),
                    });
                };
                if !FRAMES.contains(&&**s) {
                    return Err(crate::feat_error::FeatError::UnknownWord {
                        span,
                        arg: "frame",
                        word: s.to_string(),
                        allowed: FRAMES,
                    }
                    .into());
                }
                l.eye = Some(&**s == "eye");
            }
            "colour" => {
                let Value::Str(s) = v else {
                    return Err(Error::WrongType {
                        span,
                        what: "a light's colour (\"#RRGGBB\")",
                        want: Ty::Str,
                        found: v.ty(),
                    });
                };
                l.colour = Some(colour_of(s).ok_or(Error::BadValue {
                    span,
                    what: "a light's colour (\"#RRGGBB\", hex)",
                    value: 0.0,
                })?);
            }
            "strength" => {
                let s = plain(v.clone(), span, "a light's strength")?;
                if !(0.0..=4.0).contains(&s) {
                    return Err(Error::BadValue {
                        span,
                        what: "a light's strength (0 to 4)",
                        value: s,
                    });
                }
                l.strength = Some(s);
            }
            other => {
                return Err(Error::UnknownArg {
                    span,
                    func: "a light",
                    arg: other.to_string(),
                });
            }
        }
    }
    Ok(l)
}

/// `lights(style:, key:, fill:, studio:, turn:, strength:, exposure:)`.
pub fn lights(ev: &mut Eval, args: &[Arg], span: Span) -> R<Value> {
    not_in_sketch(ev, "lights", span)?;
    let id = ev.take_id("lights", span)?;
    if let Some(first) = &ev.lights {
        return Err(Error::DuplicateId {
            span,
            id: format!("lights (a document has one: {})", first.id),
            first: first.span,
        });
    }
    let a = Args::bind(ev, "lights", KEYS, args, span)?;
    let style = crate::wired::word(&a, "style", STYLES)?.unwrap_or(STYLES[0]);
    let key = match a.opt("key") {
        Some(v) => light_of(&v, a.span("key"))?,
        None => LightSet::default(),
    };
    let fill = match a.opt("fill") {
        Some(v) => light_of(&v, a.span("fill"))?,
        None => LightSet::default(),
    };
    let studio = match a.opt("studio") {
        None => None,
        Some(Value::Str(s)) if !s.trim().is_empty() => Some(s.to_string()),
        Some(o) => {
            return Err(Error::WrongType {
                span: a.span("studio"),
                what: "Render Studio's lighting (\"softbox\" or an HDRI's name)",
                want: Ty::Str,
                found: o.ty(),
            });
        }
    };
    let turn = a.num("turn", ANG)?.map(|n| n.v);
    let strength = match a.opt("strength") {
        None => None,
        Some(v) => {
            let s = plain(v, a.span("strength"), "the studio's strength")?;
            if !(0.05..=8.0).contains(&s) {
                return Err(Error::BadValue {
                    span: a.span("strength"),
                    what: "the studio's strength (0.05 to 8 times)",
                    value: s,
                });
            }
            Some(s)
        }
    };
    let exposure = match a.opt("exposure") {
        None => None,
        Some(v) => {
            let e = num_of(
                v,
                &[Dim::Count, Dim::Ratio],
                a.span("exposure"),
                "the studio's exposure",
            )?
            .v;
            if !(-4.0..=4.0).contains(&e) {
                return Err(Error::BadValue {
                    span: a.span("exposure"),
                    what: "the studio's exposure (-4 to 4 stops)",
                    value: e,
                });
            }
            Some(e)
        }
    };
    let reads = std::mem::take(&mut ev.reads)
        .iter()
        .map(|k| (**k).clone())
        .collect();
    ev.lights = Some(Box::new(DocLights {
        id: id.clone(),
        span,
        style,
        key,
        fill,
        studio,
        turn,
        strength,
        exposure,
        reads,
    }));
    Ok(Value::Str(id.into()))
}

/// A number as the statement writes it: at most `places` decimals, no trailing zeros.
fn fmt(v: f64, places: usize) -> String {
    let s = format!("{v:.places$}");
    let s = if s.contains('.') {
        s.trim_end_matches('0').trim_end_matches('.').to_string()
    } else {
        s
    };
    if s == "-0" { "0".into() } else { s }
}

/// The statement the app writes for a style and Render Studio's lighting (`Save Lights to
/// Document`): `ID = lights(style: .., studio: .., turn: .., strength: .., exposure: ..)`.
pub fn statement(id: &str, style: &str, studio: Option<(&str, f64, f64, f64)>) -> String {
    let mut s = format!("{id} = lights(style: \"{style}\"");
    if let Some((name, turn_deg, strength, exposure)) = studio {
        s.push_str(&format!(
            ", studio: \"{}\", turn: {}deg, strength: {}, exposure: {}",
            name.replace('"', ""),
            fmt(turn_deg, 1),
            fmt(strength, 2),
            fmt(exposure, 2)
        ));
    }
    s.push(')');
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colours_read_as_hex() {
        assert_eq!(colour_of("#FF8000"), Some([1.0, 128.0 / 255.0, 0.0]));
        assert_eq!(colour_of("ffffff"), Some([1.0; 3]));
        assert_eq!(colour_of("#fff"), None);
        assert_eq!(colour_of("#GG0000"), None);
    }

    #[test]
    fn the_app_writes_its_statement() {
        assert_eq!(
            statement("scene", "studio", None),
            "scene = lights(style: \"studio\")"
        );
        assert_eq!(
            statement("scene", "warm_light", Some(("softbox", 30.0, 1.5, -0.25))),
            "scene = lights(style: \"warm_light\", studio: \"softbox\", turn: 30deg, strength: 1.5, exposure: -0.25)"
        );
    }
}
