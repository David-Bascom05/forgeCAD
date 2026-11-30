//! CAM libraries as data, in our own TOML (research/cam/libraries-tools.md §5,
//! libraries-machines-posts-feeds.md §5): tools, holders, assemblies, machines and cutting data,
//! and the feeds engine.
//!
//! Every record carries `source`, `taken` and `note`. A required field that is missing is a
//! typed error naming the field and the fix, never a silent default. The built-in set is ours:
//! generic tools, conservative holders, a generic 3-axis machine and per-group cutting data, each
//! marked "verify with the vendor". Search order for a named library: the project's
//! `cam/` directory, then the user's, then the built-in set.
pub mod build;
pub mod cite;
pub mod entry;
pub mod feeds;
pub mod instances;
pub mod interface;
pub mod life;
pub mod resolve;
pub mod toml;
pub mod turning;

pub use cite::{Cite, CiteStatus};

use forge_cam_geom::tool::{self as gtool, Cutter, Shape, ToolError};
use toml::{Table, num, tables, text};

#[derive(Clone, Debug, PartialEq)]
pub enum LibError {
    Toml {
        file: String,
        line: usize,
        what: String,
    },
    /// A record is missing a field its type needs: the record, the field, how to fix it.
    Missing {
        record: String,
        field: &'static str,
        fix: String,
    },
    /// A field has a value out of its range or of the wrong kind.
    Bad {
        record: String,
        field: &'static str,
        why: String,
    },
    Unknown {
        kind: &'static str,
        name: String,
        near: Vec<String>,
    },
    Duplicate {
        kind: &'static str,
        name: String,
    },
}

impl std::fmt::Display for LibError {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            LibError::Toml { file, line, what } => write!(f, "{file}:{line}: {what}"),
            LibError::Missing { record, field, fix } => write!(f, "{record}: missing `{field}` ({fix})"),
            LibError::Bad { record, field, why } => write!(f, "{record}: `{field}` {why}"),
            LibError::Unknown { kind, name, near } => {
                write!(f, "no {kind} `{name}`; near: {}", near.join(", "))
            }
            LibError::Duplicate { kind, name } => write!(f, "{kind} `{name}` defined twice"),
        }
    }
}

/// Tool types (ISO 13399-flavoured names, Fusion's set restricted to what 2.5D needs).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Flat,
    Ball,
    Bull,
    Chamfer,
    Spot,
    Drill,
    Tap,
    ThreadMill,
    Reamer,
    Bore,
    Counterbore,
    Countersink,
    Slot,
    Engrave,
}

impl Kind {
    pub fn parse(s: &str) -> Option<Kind> {
        Some(match s {
            "flat" => Kind::Flat,
            "ball" => Kind::Ball,
            "bull" => Kind::Bull,
            "chamfer" => Kind::Chamfer,
            "spot" => Kind::Spot,
            "drill" => Kind::Drill,
            "tap" => Kind::Tap,
            "thread_mill" => Kind::ThreadMill,
            "reamer" => Kind::Reamer,
            "bore" => Kind::Bore,
            "counterbore" => Kind::Counterbore,
            "countersink" => Kind::Countersink,
            "slot" => Kind::Slot,
            "engrave" => Kind::Engrave,
            _ => return None,
        })
    }
    pub fn name(self) -> &'static str {
        match self {
            Kind::Flat => "flat",
            Kind::Ball => "ball",
            Kind::Bull => "bull",
            Kind::Chamfer => "chamfer",
            Kind::Spot => "spot",
            Kind::Drill => "drill",
            Kind::Tap => "tap",
            Kind::ThreadMill => "thread_mill",
            Kind::Reamer => "reamer",
            Kind::Bore => "bore",
            Kind::Counterbore => "counterbore",
            Kind::Countersink => "countersink",
            Kind::Slot => "slot",
            Kind::Engrave => "engrave",
        }
    }
    /// Makes holes (axial moves only) rather than mills.
    pub fn is_hole_tool(self) -> bool {
        matches!(
            self,
            Kind::Spot | Kind::Drill | Kind::Tap | Kind::Reamer | Kind::Counterbore | Kind::Countersink
        )
    }
}

/// Cutting data stored on a tool, per material group (Fusion's presets).
#[derive(Clone, Debug, PartialEq)]
pub struct Preset {
    pub name: String,
    pub group: String,
    pub vc: f64,
    pub fz: f64,
    pub ap: Option<f64>,
    pub ae: Option<f64>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Tool {
    pub id: String,
    pub kind: Kind,
    /// Cutting diameter, mm.
    pub dc: f64,
    /// Corner radius (bull), mm.
    pub re: f64,
    /// Included angle (chamfer, spot, countersink, engrave, drill point), degrees.
    pub angle: f64,
    /// Tip diameter (chamfer, engrave), mm.
    pub tip_d: f64,
    /// Thread pitch (tap, thread mill), mm.
    pub tp: f64,
    pub nof: u32,
    /// Flute length.
    pub lcf: f64,
    /// Shank diameter.
    pub dcon: f64,
    pub oal: f64,
    pub hand: String,
    /// The substrate as the record writes it ("carbide", "Solid Carbide", "HSS-Co", ...):
    /// feeds::Substrate::of reads it.
    pub material: String,
    /// The coating as the record writes it ("AlTiN", "uncoated", ...; "" when not stated).
    pub coating: String,
    pub vendor: String,
    pub product_id: String,
    pub source: String,
    pub taken: String,
    pub note: String,
    pub presets: Vec<Preset>,
    /// A real maker's product: every value cited (cite.rs).
    pub real: bool,
    pub cites: Vec<Cite>,
}

/// Fields a tool may cite beyond the required ones.
const TOOL_EXTRA: &[&str] = &[
    "nof", "re", "angle", "sig", "tip_d", "tp", "hand", "material", "coating", "helix", "neck_d", "reach",
    "preset", "id", "type", "max_rpm",
];

/// A record's `[[<kind>.preset]]` list (tools and turning inserts).
pub(crate) fn read_presets(t: &Table, rec: &str) -> Result<Vec<Preset>, LibError> {
    let mut presets = Vec::new();
    for p in tables(t, "preset") {
        presets.push(Preset {
            name: text(p, "name").unwrap_or("").to_string(),
            group: text(p, "group")
                .ok_or_else(|| LibError::Missing {
                    record: format!("{rec} preset"),
                    field: "group",
                    fix: "give `group = \"N\"` (ISO P M K N S H)".into(),
                })?
                .to_string(),
            vc: need(p, rec, "vc")?,
            fz: need(p, rec, "fz")?,
            ap: num(p, "ap"),
            ae: num(p, "ae"),
        });
    }
    Ok(presets)
}

/// The cite paths a record's presets need: `preset.<name>` (or `preset.<group>`).
pub(crate) fn preset_paths(presets: &[Preset]) -> Vec<String> {
    presets
        .iter()
        .map(|p| format!("preset.{}", if p.name.is_empty() { &p.group } else { &p.name }))
        .collect()
}

fn need(t: &Table, rec: &str, k: &'static str) -> Result<f64, LibError> {
    num(t, k).ok_or_else(|| LibError::Missing {
        record: rec.to_string(),
        field: k,
        fix: format!("give `{k} = <mm>`"),
    })
}

fn positive(rec: &str, k: &'static str, v: f64) -> Result<f64, LibError> {
    if v > 0.0 && v.is_finite() {
        Ok(v)
    } else {
        Err(LibError::Bad {
            record: rec.to_string(),
            field: k,
            why: format!("must be > 0 (is {v})"),
        })
    }
}

impl Tool {
    /// The tool's per-material preset for a stock material: among this group's and class's
    /// "<group> <class> <maker's material>" presets, the one whose maker text names the
    /// material's designation (forge-material's record name: "6061-T6" → 6061, "C36000 H02" →
    /// C36000, "Inconel 718 aged" → 718, "17-4PH H1150" → 17-4, "Ti-6Al-4V annealed" →
    /// Ti6Al4V). An exact name beats a family pattern ("6xxx", "C3xxxx", "41XX"), a longer
    /// pattern a shorter; among equally good matches (the makers' hardness classes) the
    /// slowest. None when the maker's texts do not name the material.
    pub fn preset_for_material(
        &self,
        group: &str,
        class: &str,
        material: &str,
    ) -> Option<(&Preset, Option<&Cite>)> {
        let prefix = format!("{group} {class} ");
        let mut best: Option<(usize, &Preset)> = None;
        for p in self.presets.iter().filter(|p| p.group == group) {
            let Some(text) = p.name.strip_prefix(&prefix) else {
                continue;
            };
            let s = material_score(text, material);
            if s == 0 {
                continue;
            }
            best = match best {
                Some((bs, bp)) if bs > s || (bs == s && bp.vc <= p.vc) => Some((bs, bp)),
                _ => Some((s, p)),
            };
        }
        let p = best?.1;
        let path = format!("preset.{}", p.name);
        Some((p, self.cites.iter().find(|c| c.path == path)))
    }

    /// The class an op of the language cuts in: a slot is slot; clearing, pocketing and facing
    /// rough; a contour finishes when its width is a finishing width (at most 10% of D, or the
    /// tool's own "<group> finish" preset's ae where wider; the makers' finishing widths: Harvey
    /// 10%, Helical 2-6%) and roughs otherwise; the rest are general. Clearing
    /// at a small width is not finishing (it runs full flute depth: the makers' "max" rows).
    pub fn class_for(&self, kind: &str, width: f64, group: &str) -> &'static str {
        match kind {
            "slot" => "slot",
            "clear" | "pocket" | "facing" => "rough",
            "contour" => {
                let fin = self
                    .presets
                    .iter()
                    .find(|p| p.group == group && p.name == format!("{group} finish"))
                    .and_then(|p| p.ae)
                    .map_or(0.1 * self.dc, |ae| ae.max(0.1 * self.dc));
                if width <= fin * (1.0 + 1e-9) {
                    "finish"
                } else {
                    "rough"
                }
            }
            _ => "general",
        }
    }

    /// The tool's preset for a group and an op class, as an op takes it by default: the
    /// representative "<group> <class>" (CAM-HAAS's spec: one per class, the maker's row for the
    /// group's representative material), then any preset named for the class, then the group's
    /// "general", then the group's first. Returns the preset, its cite, and whether it is the
    /// class's own (a classed preset carries its class; no class factor goes on top).
    pub fn preset_for(&self, group: &str, class: &str) -> Option<(&Preset, Option<&Cite>, bool)> {
        let of_group: Vec<&Preset> = self.presets.iter().filter(|p| p.group == group).collect();
        let rep = format!("{group} {class}");
        let named = |c: &str| {
            of_group
                .iter()
                .copied()
                .find(|p| p.name.split_whitespace().nth(1) == Some(c))
        };
        let (p, classed) = match of_group.iter().copied().find(|p| p.name == rep) {
            Some(p) => (p, true),
            None => match named(class) {
                Some(p) => (p, true),
                None => (named("general").or_else(|| of_group.first().copied())?, false),
            },
        };
        let path = format!("preset.{}", if p.name.is_empty() { &p.group } else { &p.name });
        Some((p, self.cites.iter().find(|c| c.path == path), classed))
    }

    pub fn from_table(t: &Table) -> Result<Tool, LibError> {
        let id = text(t, "id")
            .ok_or_else(|| LibError::Missing {
                record: "[[tool]]".into(),
                field: "id",
                fix: "give `id = \"...\"`".into(),
            })?
            .to_string();
        let rec = format!("tool `{id}`");
        let ty = text(t, "type").ok_or_else(|| LibError::Missing { record: rec.clone(), field: "type", fix: "give `type = \"flat\"` (or ball, bull, chamfer, spot, drill, tap, thread_mill, reamer, bore, counterbore, countersink, slot, engrave)".into() })?;
        let kind = Kind::parse(ty).ok_or_else(|| LibError::Bad {
            record: rec.clone(),
            field: "type",
            why: format!("`{ty}` is not a tool type"),
        })?;
        let dc = positive(&rec, "dc", need(t, &rec, "dc")?)?;
        let lcf = positive(&rec, "lcf", need(t, &rec, "lcf")?)?;
        let dcon = positive(&rec, "dcon", need(t, &rec, "dcon")?)?;
        let oal = positive(&rec, "oal", need(t, &rec, "oal")?)?;
        if oal <= lcf {
            return Err(LibError::Bad {
                record: rec,
                field: "oal",
                why: format!("{oal} is not longer than the flutes ({lcf})"),
            });
        }
        let re = if kind == Kind::Bull {
            positive(&rec, "re", need(t, &rec, "re")?)?
        } else {
            num(t, "re").unwrap_or(0.0)
        };
        let angle = match kind {
            Kind::Chamfer | Kind::Spot | Kind::Countersink | Kind::Engrave => {
                positive(&rec, "angle", need(t, &rec, "angle")?)?
            }
            Kind::Drill => positive(&rec, "sig", need(t, &rec, "sig")?)?,
            _ => num(t, "angle").unwrap_or(0.0),
        };
        let tp = match kind {
            Kind::Tap | Kind::ThreadMill => positive(&rec, "tp", need(t, &rec, "tp")?)?,
            _ => num(t, "tp").unwrap_or(0.0),
        };
        let presets = read_presets(t, &rec)?;
        let mut required: Vec<String> = ["dc", "lcf", "dcon", "oal"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        match kind {
            Kind::Bull => required.push("re".into()),
            Kind::Chamfer | Kind::Spot | Kind::Countersink | Kind::Engrave => required.push("angle".into()),
            Kind::Drill => required.push("sig".into()),
            Kind::Tap | Kind::ThreadMill => required.push("tp".into()),
            _ => {}
        }
        if num(t, "nof").is_some() {
            required.push("nof".into());
        }
        required.extend(preset_paths(&presets));
        let (real, cites) = cite::read(t, &rec, &required, TOOL_EXTRA)?;
        let s = |k: &str| text(t, k).unwrap_or("").to_string();
        Ok(Tool {
            real,
            cites,
            kind,
            dc,
            re,
            angle,
            tip_d: num(t, "tip_d").unwrap_or(0.0),
            tp,
            nof: num(t, "nof").unwrap_or(if kind == Kind::Drill { 2.0 } else { 0.0 }) as u32,
            lcf,
            dcon,
            oal,
            hand: text(t, "hand").unwrap_or("right").to_string(),
            material: s("material"),
            coating: s("coating"),
            vendor: s("vendor"),
            product_id: s("product_id"),
            source: s("source"),
            taken: s("taken"),
            note: s("note"),
            presets,
            id,
        })
    }

    /// The cutting end as an exact profile type.
    pub fn cutter(&self) -> Cutter {
        match self.kind {
            Kind::Ball => Cutter::Ball { d: self.dc },
            Kind::Bull => Cutter::Bull {
                d: self.dc,
                re: self.re,
            },
            Kind::Chamfer | Kind::Spot | Kind::Countersink | Kind::Engrave => Cutter::Chamfer {
                d_tip: self.tip_d,
                angle: self.angle,
                d: self.dc,
            },
            // an indexable drill (sig = 180) cuts a flat bottom: its envelope is a flat end
            Kind::Drill if self.angle >= 180.0 => Cutter::Flat { d: self.dc },
            Kind::Drill => Cutter::Drill {
                d: self.dc,
                angle: self.angle,
            },
            // taps, thread mills, reamers, bores, slot cutters: their flat envelope
            _ => Cutter::Flat { d: self.dc },
        }
    }

    /// The whole tool as exact bodies, held at `stickout` (tip to the holder's nose).
    pub fn shape(&self, stickout: f64, holder: Option<&Holder>) -> Result<Shape, ToolError> {
        let h = holder.map(|h| gtool::Holder {
            profile: h.profile.clone(),
        });
        gtool::assemble(&self.cutter(), self.lcf, self.dcon, stickout, h.as_ref())
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Holder {
    pub id: String,
    pub interface: String,
    pub clamp: String,
    pub gauge_length: f64,
    /// [z from the nose, diameter], z rising.
    pub profile: Vec<[f64; 2]>,
    pub max_rpm: f64,
    pub source: String,
    pub note: String,
    pub vendor: String,
    pub product_id: String,
    pub taken: String,
    /// The collet nut this holder takes (a [[collet_nut]] id), when known.
    pub nut: Option<String>,
    /// A real maker's product: every value cited (cite.rs).
    pub real: bool,
    pub cites: Vec<Cite>,
}

/// Fields a holder may cite beyond the required ones.
const HOLDER_EXTRA: &[&str] = &[
    "nut",
    "max_rpm",
    "balance",
    "coolant",
    "nose_d",
    "id",
    "pull_stud",
    "clamp_range",
];

impl Holder {
    pub fn from_table(t: &Table) -> Result<Holder, LibError> {
        let id = text(t, "id")
            .ok_or_else(|| LibError::Missing {
                record: "[[holder]]".into(),
                field: "id",
                fix: "give `id`".into(),
            })?
            .to_string();
        let rec = format!("holder `{id}`");
        let mut profile = Vec::new();
        match t.get("profile") {
            Some(toml::Val::Arr(v)) => {
                for p in v {
                    match p {
                        toml::Val::Arr(q) if q.len() == 2 => match (&q[0], &q[1]) {
                            (toml::Val::Num(z), toml::Val::Num(d)) => profile.push([*z, *d]),
                            _ => {
                                return Err(LibError::Bad {
                                    record: rec,
                                    field: "profile",
                                    why: "each ring is [z, d] numbers".into(),
                                });
                            }
                        },
                        _ => {
                            return Err(LibError::Bad {
                                record: rec,
                                field: "profile",
                                why: "each ring is [z, d]".into(),
                            });
                        }
                    }
                }
            }
            _ => {
                return Err(LibError::Missing {
                    record: rec,
                    field: "profile",
                    fix: "give `profile = [[z, d], ...]` from the nose up".into(),
                });
            }
        }
        if profile.len() < 2 || profile.windows(2).any(|w| w[1][0] < w[0][0]) || profile[0][0] != 0.0 {
            return Err(LibError::Bad {
                record: rec,
                field: "profile",
                why: "needs two or more rings from z = 0, z never falling".into(),
            });
        }
        let mut required: Vec<String> = ["interface", "clamp", "gauge_length", "profile"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        if num(t, "max_rpm").is_some() {
            required.push("max_rpm".into());
        }
        let (real, cites) = cite::read(t, &rec, &required, HOLDER_EXTRA)?;
        Ok(Holder {
            real,
            cites,
            vendor: text(t, "vendor").unwrap_or("").to_string(),
            product_id: text(t, "product_id").unwrap_or("").to_string(),
            taken: text(t, "taken").unwrap_or("").to_string(),
            nut: text(t, "nut").map(str::to_string),
            gauge_length: need(t, &rec, "gauge_length")?,
            interface: text(t, "interface").unwrap_or("").to_string(),
            clamp: text(t, "clamp").unwrap_or("").to_string(),
            max_rpm: num(t, "max_rpm").unwrap_or(f64::INFINITY),
            source: text(t, "source").unwrap_or("").to_string(),
            note: text(t, "note").unwrap_or("").to_string(),
            profile,
            id,
        })
    }
}

/// A tool in a holder, in a pocket of the machine: what a program calls by T.
#[derive(Clone, Debug, PartialEq)]
pub struct Assembly {
    pub t: u32,
    pub h: u32,
    pub d: u32,
    pub tool: String,
    pub holder: Option<String>,
    pub stickout: f64,
}

impl Assembly {
    pub fn from_table(t: &Table) -> Result<Assembly, LibError> {
        let tn = num(t, "t").ok_or_else(|| LibError::Missing {
            record: "[[assembly]]".into(),
            field: "t",
            fix: "give the tool number `t = 1`".into(),
        })?;
        let rec = format!("assembly T{tn}");
        let tool = text(t, "tool")
            .ok_or_else(|| LibError::Missing {
                record: rec.clone(),
                field: "tool",
                fix: "name a [[tool]] id".into(),
            })?
            .to_string();
        let stickout = positive(&rec, "stickout", need(t, &rec, "stickout")?)?;
        Ok(Assembly {
            t: tn as u32,
            h: num(t, "h").unwrap_or(tn) as u32,
            d: num(t, "d").unwrap_or(tn) as u32,
            tool,
            holder: text(t, "holder").map(str::to_string),
            stickout,
        })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Joint {
    pub name: String,
    pub axis: [f64; 3],
    pub range: [f64; 2],
    /// mm/min.
    pub rapid: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Machine {
    pub name: String,
    pub kind: String,
    /// The dialect its control speaks (forge-post).
    pub control: String,
    pub joints: Vec<Joint>,
    pub rpm: [f64; 2],
    /// Spindle power curve: (rpm, kW) points, piecewise linear.
    pub power: Vec<[f64; 2]>,
    pub max_feed: f64,
    pub coolants: Vec<String>,
    pub source: String,
}

impl Machine {
    pub fn from_table(t: &Table) -> Result<Machine, LibError> {
        let name = text(t, "name")
            .ok_or_else(|| LibError::Missing {
                record: "[[machine]]".into(),
                field: "name",
                fix: "give `name`".into(),
            })?
            .to_string();
        let rec = format!("machine `{name}`");
        let mut joints = Vec::new();
        for j in tables(t, "joint") {
            let jn = text(j, "name").unwrap_or("?").to_string();
            let axis = toml::nums(j, "axis")
                .filter(|v| v.len() == 3)
                .ok_or_else(|| LibError::Missing {
                    record: format!("{rec} joint {jn}"),
                    field: "axis",
                    fix: "give `axis = [1, 0, 0]`".into(),
                })?;
            let range = toml::nums(j, "range")
                .filter(|v| v.len() == 2 && v[0] < v[1])
                .ok_or_else(|| LibError::Missing {
                    record: format!("{rec} joint {jn}"),
                    field: "range",
                    fix: "give `range = [lo, hi]`".into(),
                })?;
            joints.push(Joint {
                name: jn,
                axis: [axis[0], axis[1], axis[2]],
                range: [range[0], range[1]],
                rapid: num(j, "rapid").unwrap_or(10_000.0),
            });
        }
        let rpm = toml::nums(t, "rpm")
            .filter(|v| v.len() == 2)
            .ok_or_else(|| LibError::Missing {
                record: rec.clone(),
                field: "rpm",
                fix: "give `rpm = [min, max]`".into(),
            })?;
        let cr = toml::nums(t, "curve_rpm").unwrap_or_default();
        let ck = toml::nums(t, "curve_kw").unwrap_or_default();
        Ok(Machine {
            kind: text(t, "kind").unwrap_or("vmc3").to_string(),
            control: text(t, "control")
                .ok_or_else(|| LibError::Missing {
                    record: rec.clone(),
                    field: "control",
                    fix: "name its dialect: fanuc, haas, linuxcnc or grbl".into(),
                })?
                .to_string(),
            joints,
            rpm: [rpm[0], rpm[1]],
            power: cr.iter().zip(ck.iter()).map(|(a, b)| [*a, *b]).collect(),
            max_feed: num(t, "max_feed").unwrap_or(10_000.0),
            coolants: toml::texts(t, "coolants").unwrap_or_default(),
            source: text(t, "source").unwrap_or("").to_string(),
            name,
        })
    }

    /// Spindle power available at an rpm (kW), from the curve; None without one.
    pub fn power_at(&self, rpm: f64) -> Option<f64> {
        let c = &self.power;
        if c.is_empty() {
            return None;
        }
        if rpm <= c[0][0] {
            return Some(c[0][1]);
        }
        for w in c.windows(2) {
            if rpm <= w[1][0] {
                let f = (rpm - w[0][0]) / (w[1][0] - w[0][0]);
                return Some(w[0][1] + f * (w[1][1] - w[0][1]));
            }
        }
        Some(c[c.len() - 1][1])
    }
}

/// Everything read from one or more library files.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Library {
    pub tools: Vec<Tool>,
    pub holders: Vec<Holder>,
    pub assemblies: Vec<Assembly>,
    pub machines: Vec<Machine>,
    pub cutting: Vec<feeds::Group>,
    /// Generic drilling data per group and substrate.
    pub drilling: Vec<feeds::DrillRow>,
    /// Generic tapping speeds per group and substrate.
    pub tapping: Vec<feeds::TapRow>,
    /// Chip factors per op class (rough, finish) against the slot chip.
    pub op_classes: Vec<feeds::OpClassData>,
    pub generics: Vec<feeds::Generic>,
    /// Reaming data: `[[ream]]` rows (the drilling row's shape: vc, and f/rev by diameter) and
    /// the allowance tables.
    pub reaming: Vec<feeds::DrillRow>,
    pub ream_allowances: Vec<feeds::ReamAllowance>,
    /// Counterboring data: `[[counterbore]]` rows (the drilling row's shape).
    pub counterboring: Vec<feeds::DrillRow>,
    pub turn_generics: Vec<feeds::TurnGeneric>,
    /// Elastic data per tool substrate (deflection).
    pub substrates: Vec<feeds::SubstrateData>,
    pub vises: Vec<Vise>,
    pub jaw_blanks: Vec<JawBlank>,
    pub collets: Vec<Collet>,
    pub collet_nuts: Vec<ColletNut>,
    pub pull_studs: Vec<PullStud>,
    /// Spindle interfaces' cited dimension tables (`[[interface]]`, data/interfaces.toml).
    pub interfaces: Vec<interface::Interface>,
    pub inserts: Vec<turning::Insert>,
    pub turn_holders: Vec<turning::TurnHolder>,
    pub groove_inserts: Vec<turning::GrooveInsert>,
    pub blades: Vec<turning::Blade>,
    pub tool_blocks: Vec<turning::ToolBlock>,
    /// Each record's own table as read: (TOML key, id, table), for `build::derive`.
    pub sources: Vec<(String, String, Table)>,
}

/// A tool-side collet (ER, TG, R8, ...): the bore it is named for and the range it clamps.
#[derive(Clone, Debug, PartialEq)]
pub struct Collet {
    pub id: String,
    /// The collet system: ER11, ER16, ER20, ER25, ER32, ER40, TG100, R8, ...
    pub system: String,
    /// Nominal bore, mm.
    pub bore: f64,
    /// [min, max] shank diameter it clamps, mm (absent: the bore only).
    pub clamp: Option<[f64; 2]>,
    pub length: Option<f64>,
    pub od: Option<f64>,
    pub vendor: String,
    pub product_id: String,
    pub source: String,
    pub taken: String,
    pub note: String,
    pub real: bool,
    pub cites: Vec<Cite>,
}

/// A collet nut: its system, outside diameter, length and thread.
#[derive(Clone, Debug, PartialEq)]
pub struct ColletNut {
    pub id: String,
    pub system: String,
    pub od: f64,
    pub length: f64,
    pub thread: String,
    pub vendor: String,
    pub product_id: String,
    pub source: String,
    pub taken: String,
    pub note: String,
    pub real: bool,
    pub cites: Vec<Cite>,
}

/// A pull stud (retention knob) for a taper interface.
#[derive(Clone, Debug, PartialEq)]
pub struct PullStud {
    pub id: String,
    pub interface: String,
    pub thread: String,
    pub length: f64,
    /// The knob's angle as the source states it (degrees), if given.
    pub angle: Option<f64>,
    pub coolant: bool,
    pub vendor: String,
    pub product_id: String,
    pub source: String,
    pub taken: String,
    pub note: String,
    pub real: bool,
    pub cites: Vec<Cite>,
}

fn rec_id(t: &Table, kind: &str) -> Result<String, LibError> {
    Ok(text(t, "id")
        .ok_or_else(|| LibError::Missing {
            record: format!("[[{kind}]]"),
            field: "id",
            fix: "give `id = \"...\"`".into(),
        })?
        .to_string())
}

fn s_of(t: &Table, k: &str) -> String {
    text(t, k).unwrap_or("").to_string()
}

impl Collet {
    pub fn from_table(t: &Table) -> Result<Collet, LibError> {
        let id = rec_id(t, "collet")?;
        let rec = format!("collet `{id}`");
        let system = text(t, "system")
            .ok_or_else(|| LibError::Missing {
                record: rec.clone(),
                field: "system",
                fix: "give `system = \"ER20\"` (ER11 ... ER50, TG, R8, ...)".into(),
            })?
            .to_string();
        let bore = positive(&rec, "bore", need(t, &rec, "bore")?)?;
        let clamp = match toml::nums(t, "clamp") {
            Some(v) if v.len() == 2 && v[0] > 0.0 && v[0] <= v[1] => Some([v[0], v[1]]),
            Some(_) => {
                return Err(LibError::Bad {
                    record: rec,
                    field: "clamp",
                    why: "is [min, max] mm, 0 < min <= max".into(),
                });
            }
            None => None,
        };
        let mut required = vec!["system".to_string(), "bore".to_string()];
        for (k, v) in [
            ("clamp", clamp.is_some()),
            ("length", num(t, "length").is_some()),
            ("od", num(t, "od").is_some()),
        ] {
            if v {
                required.push(k.into());
            }
        }
        let (real, cites) = cite::read(t, &rec, &required, &["id", "runout", "collapse"])?;
        Ok(Collet {
            system,
            bore,
            clamp,
            length: num(t, "length"),
            od: num(t, "od"),
            vendor: s_of(t, "vendor"),
            product_id: s_of(t, "product_id"),
            source: s_of(t, "source"),
            taken: s_of(t, "taken"),
            note: s_of(t, "note"),
            real,
            cites,
            id,
        })
    }
}

impl ColletNut {
    pub fn from_table(t: &Table) -> Result<ColletNut, LibError> {
        let id = rec_id(t, "collet_nut")?;
        let rec = format!("collet nut `{id}`");
        let system = s_of(t, "system");
        if system.is_empty() {
            return Err(LibError::Missing {
                record: rec,
                field: "system",
                fix: "give `system = \"ER20\"`".into(),
            });
        }
        let od = positive(&rec, "od", need(t, &rec, "od")?)?;
        let length = positive(&rec, "length", need(t, &rec, "length")?)?;
        let required: Vec<String> = ["system", "od", "length", "thread"]
            .iter()
            .filter(|k| **k != "thread" || text(t, "thread").is_some())
            .map(|s| s.to_string())
            .collect();
        let (real, cites) = cite::read(t, &rec, &required, &["id", "thread"])?;
        Ok(ColletNut {
            system,
            od,
            length,
            thread: s_of(t, "thread"),
            vendor: s_of(t, "vendor"),
            product_id: s_of(t, "product_id"),
            source: s_of(t, "source"),
            taken: s_of(t, "taken"),
            note: s_of(t, "note"),
            real,
            cites,
            id,
        })
    }
}

impl PullStud {
    pub fn from_table(t: &Table) -> Result<PullStud, LibError> {
        let id = rec_id(t, "pull_stud")?;
        let rec = format!("pull stud `{id}`");
        let interface = s_of(t, "interface");
        if interface.is_empty() {
            return Err(LibError::Missing {
                record: rec,
                field: "interface",
                fix: "give `interface = \"CAT40\"` (BT30, BT40, ...)".into(),
            });
        }
        let length = positive(&rec, "length", need(t, &rec, "length")?)?;
        let mut required: Vec<String> = vec!["interface".into(), "length".into()];
        if text(t, "thread").is_some() {
            required.push("thread".into());
        }
        if num(t, "angle").is_some() {
            required.push("angle".into());
        }
        let (real, cites) = cite::read(t, &rec, &required, &["id", "coolant"])?;
        Ok(PullStud {
            interface,
            length,
            thread: s_of(t, "thread"),
            angle: num(t, "angle"),
            coolant: toml::boolean(t, "coolant").unwrap_or(false),
            vendor: s_of(t, "vendor"),
            product_id: s_of(t, "product_id"),
            source: s_of(t, "source"),
            taken: s_of(t, "taken"),
            note: s_of(t, "note"),
            real,
            cites,
            id,
        })
    }
}

/// A machine vise, generic: two jaws that close along the clamp axis on the stock, and a bed
/// (parallels) the stock sits on. All in mm.
#[derive(Clone, Debug, PartialEq)]
pub struct Vise {
    pub name: String,
    /// Along the jaw face (across the clamp axis).
    pub jaw_width: f64,
    /// From the bed (the stock's seat) to the jaw top.
    pub jaw_height: f64,
    /// Through the jaw, along the clamp axis.
    pub jaw_thickness: f64,
    pub max_opening: f64,
    /// The bed's depth below the stock's seat (modelled as one block between the jaws).
    pub bed_depth: f64,
    pub source: String,
}

/// A soft-jaw blank: a block machined to grip one part's outline.
#[derive(Clone, Debug, PartialEq)]
pub struct JawBlank {
    pub name: String,
    pub width: f64,
    pub height: f64,
    pub thickness: f64,
    pub material: String,
    pub source: String,
    pub note: String,
}

impl Vise {
    pub fn from_table(t: &Table) -> Result<Vise, LibError> {
        let name = text(t, "name")
            .ok_or_else(|| LibError::Missing {
                record: "[[vise]]".into(),
                field: "name",
                fix: "give `name`".into(),
            })?
            .to_string();
        let rec = format!("vise `{name}`");
        let p = |k: &'static str| need(t, &rec, k).and_then(|v| positive(&rec, k, v));
        Ok(Vise {
            jaw_width: p("jaw_width")?,
            jaw_height: p("jaw_height")?,
            jaw_thickness: p("jaw_thickness")?,
            max_opening: p("max_opening")?,
            bed_depth: p("bed_depth")?,
            source: text(t, "source").unwrap_or("").to_string(),
            name,
        })
    }
}

impl JawBlank {
    pub fn from_table(t: &Table) -> Result<JawBlank, LibError> {
        let name = text(t, "name")
            .ok_or_else(|| LibError::Missing {
                record: "[[jaw_blank]]".into(),
                field: "name",
                fix: "give `name`".into(),
            })?
            .to_string();
        let rec = format!("jaw blank `{name}`");
        let p = |k: &'static str| need(t, &rec, k).and_then(|v| positive(&rec, k, v));
        Ok(JawBlank {
            width: p("width")?,
            height: p("height")?,
            thickness: p("thickness")?,
            material: text(t, "material").unwrap_or("").to_string(),
            source: text(t, "source").unwrap_or("").to_string(),
            note: text(t, "note").unwrap_or("").to_string(),
            name,
        })
    }
}

impl Library {
    /// Adds a file's records (later files may not redefine an id already present).
    pub fn add(&mut self, file: &str, src: &str) -> Result<(), LibError> {
        let t = Self::parse_file(file, src)?;
        self.add_table(t)
    }

    /// A library file's text read (`add`'s first half: a function of the text alone).
    fn parse_file(file: &str, src: &str) -> Result<Table, LibError> {
        toml::parse(src).map_err(|e| LibError::Toml {
            file: file.to_string(),
            line: e.line,
            what: e.what,
        })
    }

    /// A read file's records added (`add`'s second half). The records kept as sources are the
    /// file's own tables, moved, not copied.
    fn add_table(&mut self, mut t: Table) -> Result<(), LibError> {
        for r in toml::take_tables(&mut t, "tool") {
            let x = Tool::from_table(&r)?;
            if self.tools.iter().any(|o| o.id == x.id) {
                return Err(LibError::Duplicate {
                    kind: "tool",
                    name: x.id,
                });
            }
            self.sources.push(("tool".into(), x.id.clone(), r));
            self.tools.push(x);
        }
        for r in toml::take_tables(&mut t, "holder") {
            let x = Holder::from_table(&r)?;
            self.sources.push(("holder".into(), x.id.clone(), r));
            if self.holders.iter().any(|o| o.id == x.id) {
                return Err(LibError::Duplicate {
                    kind: "holder",
                    name: x.id,
                });
            }
            self.holders.push(x);
        }
        for r in tables(&t, "assembly") {
            let x = Assembly::from_table(r)?;
            if self.assemblies.iter().any(|o| o.t == x.t) {
                return Err(LibError::Duplicate {
                    kind: "assembly",
                    name: format!("T{}", x.t),
                });
            }
            self.assemblies.push(x);
        }
        for r in tables(&t, "machine") {
            self.machines.push(Machine::from_table(r)?);
        }
        for r in tables(&t, "group") {
            self.cutting.push(feeds::Group::from_table(r)?);
        }
        for r in tables(&t, "substrate") {
            self.substrates.push(feeds::SubstrateData::from_table(r)?);
        }
        for r in tables(&t, "op_class") {
            self.op_classes.push(feeds::OpClassData::from_table(r)?);
        }
        for r in tables(&t, "generic") {
            self.generics.push(feeds::Generic::from_table(r)?);
        }
        for r in tables(&t, "ream") {
            self.reaming.push(feeds::DrillRow::from_table(r)?);
        }
        for r in tables(&t, "counterbore") {
            self.counterboring.push(feeds::DrillRow::from_table(r)?);
        }
        for r in tables(&t, "ream_allowance") {
            self.ream_allowances.push(feeds::ReamAllowance::from_table(r)?);
        }
        for r in tables(&t, "turn_generic") {
            self.turn_generics.push(feeds::TurnGeneric::from_table(r)?);
        }
        for r in tables(&t, "tap") {
            self.tapping.push(feeds::TapRow::from_table(r)?);
        }
        for r in tables(&t, "drill") {
            self.drilling.push(feeds::DrillRow::from_table(r)?);
        }
        for r in tables(&t, "vise") {
            self.vises.push(Vise::from_table(r)?);
        }
        for r in tables(&t, "jaw_blank") {
            self.jaw_blanks.push(JawBlank::from_table(r)?);
        }
        macro_rules! unique {
            ($key:literal, $vec:ident, $ty:ty, $kind:literal) => {
                for r in toml::take_tables(&mut t, $key) {
                    let x = <$ty>::from_table(&r)?;
                    self.sources.push(($key.into(), x.id.clone(), r));
                    if self.$vec.iter().any(|o| o.id == x.id) {
                        return Err(LibError::Duplicate {
                            kind: $kind,
                            name: x.id,
                        });
                    }
                    self.$vec.push(x);
                }
            };
        }
        unique!("collet", collets, Collet, "collet");
        unique!("collet_nut", collet_nuts, ColletNut, "collet nut");
        unique!("pull_stud", pull_studs, PullStud, "pull stud");
        unique!("interface", interfaces, interface::Interface, "interface");
        unique!("insert", inserts, turning::Insert, "insert");
        unique!("turn_holder", turn_holders, turning::TurnHolder, "turning holder");
        unique!(
            "groove_insert",
            groove_inserts,
            turning::GrooveInsert,
            "groove insert"
        );
        unique!("blade", blades, turning::Blade, "blade");
        unique!("tool_block", tool_blocks, turning::ToolBlock, "tool block");
        Ok(())
    }

    /// The built-in library: ours, generic. Read from its files once per process (they are
    /// compiled in, so every read gives the same library), then cloned.
    pub fn builtin() -> Library {
        (*Library::builtin_shared()).clone()
    }

    /// The built-in library, shared (`builtin` without the copy). Its files are read in
    /// parallel (each file's text alone makes its table) and added in their order, so the
    /// library is the one `add`ing them one by one makes.
    pub fn builtin_shared() -> std::sync::Arc<Library> {
        static BUILT: std::sync::OnceLock<std::sync::Arc<Library>> = std::sync::OnceLock::new();
        BUILT
            .get_or_init(|| {
                let read =
                    forge_math::par::map(BUILTIN.len(), |i| Self::parse_file(BUILTIN[i].0, BUILTIN[i].1));
                let mut l = Library::default();
                for t in read {
                    l.add_table(t.expect("the built-in library reads"))
                        .expect("the built-in library reads");
                }
                std::sync::Arc::new(l)
            })
            .clone()
    }

    pub fn tool(&self, id: &str) -> Result<&Tool, LibError> {
        self.tools
            .iter()
            .find(|t| t.id == id)
            .ok_or_else(|| LibError::Unknown {
                kind: "tool",
                name: id.to_string(),
                near: near(id, self.tools.iter().map(|t| t.id.as_str())),
            })
    }
    /// The interface table a holder's `interface` names (by id or alias), if the library has one.
    pub fn interface(&self, name: &str) -> Option<&interface::Interface> {
        self.interfaces.iter().find(|i| i.is(name))
    }

    pub fn holder(&self, id: &str) -> Result<&Holder, LibError> {
        self.holders
            .iter()
            .find(|t| t.id == id)
            .ok_or_else(|| LibError::Unknown {
                kind: "holder",
                name: id.to_string(),
                near: near(id, self.holders.iter().map(|t| t.id.as_str())),
            })
    }
    pub fn machine(&self, name: &str) -> Result<&Machine, LibError> {
        self.machines
            .iter()
            .find(|t| t.name == name)
            .ok_or_else(|| LibError::Unknown {
                kind: "machine",
                name: name.to_string(),
                near: near(name, self.machines.iter().map(|t| t.name.as_str())),
            })
    }
    pub fn vise(&self, name: &str) -> Result<&Vise, LibError> {
        self.vises
            .iter()
            .find(|t| t.name == name)
            .ok_or_else(|| LibError::Unknown {
                kind: "vise",
                name: name.to_string(),
                near: near(name, self.vises.iter().map(|t| t.name.as_str())),
            })
    }
    pub fn jaw_blank(&self, name: &str) -> Result<&JawBlank, LibError> {
        self.jaw_blanks
            .iter()
            .find(|t| t.name == name)
            .ok_or_else(|| LibError::Unknown {
                kind: "jaw blank",
                name: name.to_string(),
                near: near(name, self.jaw_blanks.iter().map(|t| t.name.as_str())),
            })
    }
    pub fn group(&self, g: &str) -> Option<&feeds::Group> {
        self.cutting.iter().find(|x| x.group == g || x.name == g)
    }
    /// Elastic data for a substrate ("carbide" | "hss").
    pub fn substrate(&self, name: &str) -> Option<&feeds::SubstrateData> {
        self.substrates.iter().find(|x| x.name == name)
    }
    /// The chip factor record of an op class ("rough" | "finish").
    /// The generic class a tool cuts a group in: the narrowest class that has data, opening
    /// the dimensions in `feeds::generic_levels()` order (a dimension the tool does not state is
    /// open from the start).
    pub fn generic(&self, group: &str, op: &str, tc: &feeds::ToolClass) -> Option<&feeds::Generic> {
        feeds::generic_in(&self.generics, group, op, tc)
    }
    /// A tool's generic classes for an op class: the op's and the slot's (see
    /// `resolve::GenericUse`); None where either has no data.
    pub fn generic_use(
        &self,
        group: &str,
        op: &str,
        tc: &feeds::ToolClass,
    ) -> Option<resolve::GenericUse<'_>> {
        Some(resolve::GenericUse {
            op: self.generic(group, op, tc)?,
            slot: self.generic(group, "slot", tc)?,
        })
    }
    /// The generic turning class for a group: the part's material family's where it has data,
    /// else the whole group's.
    pub fn turn_generic(&self, group: &str, family: Option<&str>) -> Option<&feeds::TurnGeneric> {
        let find = |f: &str| {
            self.turn_generics
                .iter()
                .find(|g| g.group == group && g.family == f)
        };
        family.and_then(find).or_else(|| find("*"))
    }
    /// The group's reaming row for a substrate ("carbide" | "hss").
    pub fn ream(&self, group: &str, substrate: &str) -> Option<&feeds::DrillRow> {
        self.reaming
            .iter()
            .find(|r| r.group == group && r.substrate == substrate)
    }
    /// The group's counterboring row for a substrate.
    pub fn counterbore(&self, group: &str, substrate: &str) -> Option<&feeds::DrillRow> {
        self.counterboring
            .iter()
            .find(|r| r.group == group && r.substrate == substrate)
    }
    /// The reaming allowance table for a substrate (its own, else one for any substrate).
    pub fn ream_allowance(&self, substrate: &str) -> Option<&feeds::ReamAllowance> {
        self.ream_allowances
            .iter()
            .find(|a| a.substrate == substrate)
            .or_else(|| self.ream_allowances.iter().find(|a| a.substrate == "*"))
    }
    pub fn op_class(&self, name: &str) -> Option<&feeds::OpClassData> {
        self.op_classes.iter().find(|x| x.name == name)
    }
    /// Generic tapping speed for a group and substrate ("hss" | "carbide").
    pub fn tapping(&self, group: &str, substrate: &str) -> Option<&feeds::TapRow> {
        self.tapping
            .iter()
            .find(|x| x.group == group && x.substrate == substrate)
    }
    /// Generic drilling data for a group and substrate ("carbide" | "hss").
    pub fn drilling(&self, group: &str, substrate: &str) -> Option<&feeds::DrillRow> {
        self.drilling
            .iter()
            .find(|x| x.group == group && x.substrate == substrate)
    }
}

fn near<'a>(name: &str, all: impl Iterator<Item = &'a str>) -> Vec<String> {
    let mut v: Vec<(usize, &str)> = all.map(|a| (edit_distance(name, a), a)).collect();
    v.sort();
    v.into_iter().take(3).map(|(_, a)| a.to_string()).collect()
}

fn edit_distance(a: &str, b: &str) -> usize {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    for i in 1..=a.len() {
        let mut cur = vec![i; b.len() + 1];
        for j in 1..=b.len() {
            cur[j] = (prev[j] + 1)
                .min(cur[j - 1] + 1)
                .min(prev[j - 1] + usize::from(a[i - 1] != b[j - 1]));
        }
        prev = cur;
    }
    prev[b.len()]
}

// BUILTIN: [(file, text)], generated by build.rs: the generic files (fixtures, tools, holders,
// machines, cutting) first, then every vendor file under data/{tools,holders,collets,turning}/.
include!(concat!(env!("OUT_DIR"), "/builtin.rs"));

/// How well a maker's material text names a stock material (forge-material record name): 100
/// for the material's designation by name ("6061" in "(2014, 5062, 6061, ...)", "Inconel 718"),
/// the count of fixed characters for a family pattern ("6xxx" → 1, "C3xxxx" → 2), 0 for no match.
/// The designations are the record name's words with a digit, temper suffixes (-T6, -H32, H02,
/// H1150) and a PH suffix dropped.
pub fn material_score(text: &str, material: &str) -> usize {
    let compact = |t: &str| -> String {
        t.chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '.')
            .collect::<String>()
            .to_ascii_uppercase()
    };
    // the material's designations: words with a digit, temper suffixes (-T6, -H32, H02,
    // H1150) and a PH suffix dropped
    let des: Vec<String> = material
        .split_whitespace()
        .filter(|w| w.chars().any(|c| c.is_ascii_digit()))
        .map(|w| {
            let w = match w.rfind('-') {
                Some(i)
                    if w[i + 1..].starts_with(['T', 'H', 'O'])
                        && w[i + 2..].chars().all(|c| c.is_ascii_digit()) =>
                {
                    &w[..i]
                }
                _ => w,
            };
            let w = w.strip_suffix("PH").unwrap_or(w);
            compact(w)
        })
        .filter(|w| {
            let temper =
                w.len() >= 3 && w.starts_with(['H', 'T']) && w[1..].chars().all(|c| c.is_ascii_digit());
            !temper && (w.len() >= 3 || w.chars().any(|c| c.is_ascii_alphabetic()))
        })
        .collect();
    let mut best = 0;
    for tok in text.split([',', '(', ')', '&', ':', ';']) {
        let t = compact(tok);
        for d in &des {
            let s = if t == *d
                || (t.ends_with(d.as_str())
                    && t[..t.len() - d.len()]
                        .chars()
                        .last()
                        .is_some_and(|c| c.is_ascii_alphabetic())
                    && d.chars().next().is_some_and(|c| c.is_ascii_digit()))
            {
                100
            } else if t.len() == d.len()
                && t.contains('X')
                && t.chars().zip(d.chars()).all(|(a, b)| a == 'X' || a == b)
            {
                t.chars().filter(|c| *c != 'X').count()
            } else {
                0
            };
            best = best.max(s);
        }
    }
    best
}

/// The built-in library files, in reading order: (`builtin/<path>`, contents). The generic files
/// come first, then each vendor file (`builtin/tools/<vendor>.toml`, `builtin/holders/...`,
/// `builtin/collets/...`, `builtin/turning/...`), so a library builder can group records by file.
pub fn builtin_files() -> &'static [(&'static str, &'static str)] {
    BUILTIN
}

/// The makers' published libraries imported in bulk (data/libraries/), by name; empty unless
/// the crate is built with the `maker-libraries` feature.
pub fn maker_library_files() -> &'static [(&'static str, &'static str)] {
    MAKER_LIBRARIES
}

impl Library {
    /// The built-in library plus the makers' published libraries (the `maker-libraries`
    /// feature; without it, the built-in library alone).
    pub fn with_maker_libraries() -> Library {
        let mut l = Library::builtin();
        for (f, s) in MAKER_LIBRARIES {
            l.add(f, s).expect("the maker libraries read");
        }
        l
    }
}

#[cfg(test)]
mod tests {
    /// The built-in library kept from the first read is the library its files read as, and a
    /// caller's changes to its copy reach no other.
    #[test]
    fn the_kept_builtin_is_the_read_one() {
        let mut fresh = super::Library::default();
        for (f, s) in super::BUILTIN {
            fresh.add(f, s).unwrap();
        }
        // read in parallel, added in order: the library one-by-one `add`s make
        assert_eq!(*super::Library::builtin_shared(), fresh);
        let mut a = super::Library::builtin();
        assert_eq!(a, fresh);
        a.tools.clear();
        assert_eq!(super::Library::builtin(), fresh);
    }

    use super::*;

    #[test]
    fn builtin_reads_and_shapes() {
        let l = Library::builtin();
        assert!(l.tools.len() >= 15 && l.holders.len() >= 3 && l.machines.len() == 2 && l.cutting.len() == 7);
        let m = l.machine("generic-vmc3").unwrap();
        assert_eq!(m.joints.len(), 3);
        assert_eq!(m.power_at(750.0), Some(5.5));
        for t in &l.tools {
            let h = l.holder("bt40-er32").unwrap();
            t.shape(t.lcf + 5.0, Some(h))
                .unwrap_or_else(|e| panic!("{}: {e:?}", t.id));
        }
        assert!(
            matches!(l.tool("flat-7"), Err(LibError::Unknown { near, .. }) if near.contains(&"flat-6".to_string()))
        );
        let mut m = Library::default();
        let e = m
            .add(
                "x.toml",
                "[[tool]]\nid = \"a\"\ntype = \"flat\"\ndc = 6\ndcon = 6\noal = 50\n",
            )
            .unwrap_err();
        assert!(matches!(e, LibError::Missing { field: "lcf", .. }), "{e:?}");
    }
}
