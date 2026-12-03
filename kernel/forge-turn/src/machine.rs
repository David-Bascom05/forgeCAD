//! The lathe a program runs on, from CAM-MACHINE's machine definitions (crate forge-machine,
//! docs/cam-machine.md): a machine of kind lathe or mill-turn with its Z and X joints (X a
//! diameter: `diameter = true`, the joint is half the word), its turning spindle's rpm range
//! (rpm[1] the G50 clamp) and its turret's stations. The boundary conversion: only the fields
//! turning needs, read from forge_machine's MachineDef.
//!
//! G5 for turning: a joint's value is the imaginary tip's position plus the placement — the work
//! offset (the machine Z of the part's Z0) and the tool's geometry offsets (from touch-off). A
//! line move is within travel iff its ends are; an arc is when its circle's box is (ForgeCam
//! Machine.lean, `G5_line_iff`, `G5_arc`). An unplaced setup gets the necessary check only (the
//! tip's span along each axis within the axis's travel) and says so.
use forge_machine::def::{MachineDef, SpindleKind};
use forge_machine::library::Library;

#[derive(Clone, Debug, PartialEq)]
pub struct Lathe {
    pub name: String,
    /// The dialect its control speaks (post.rs).
    pub control: String,
    /// The X joint's travel, as a radius (the joint value). None: not known (a cited-unknown
    /// value in the definition); the check that needs it is then not made, and says so.
    pub x: Option<[f64; 2]>,
    pub z: Option<[f64; 2]>,
    /// The turning spindle's speed range; rpm[1] is the G50 clamp ceiling.
    pub rpm: Option<[f64; 2]>,
    pub stations: Option<u32>,
    /// The coolants it has (its record's `coolants`); empty: not stated.
    pub coolants: Vec<String>,
    /// The turning spindle's C axis, if it has one (`c_joint`): the sign of its rotation about
    /// the part's +z (+1 when the joint's axis is the spindle's, -1 when opposite), and its range.
    pub c: Option<(f64, Option<[f64; 2]>)>,
    /// A Y axis (`joint Y`): its travel.
    pub y: Option<Option<[f64; 2]>>,
    /// Live tooling: the turret drives tools (`live` names a milling spindle), with its speed
    /// range (None: not stated).
    pub live: Option<Option<[f64; 2]>>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum MachineError {
    Def(String),
    NotFound(String),
    Missing { machine: String, what: String },
}

/// The lathe of a machine definition.
pub fn from_def(m: &MachineDef) -> Result<Lathe, MachineError> {
    let missing = |what: &str| MachineError::Missing {
        machine: m.name.clone(),
        what: what.into(),
    };
    if !m.kind.turns() {
        return Err(missing("a kind that turns (lathe, mill-turn, turn-mill)"));
    }
    let joint = |n: &str| m.joints.iter().find(|j| j.letter == n || j.name == n);
    let zj = joint("Z").ok_or_else(|| missing("joint Z"))?;
    let xj = joint("X").ok_or_else(|| missing("joint X"))?;
    if !xj.diameter {
        return Err(missing("joint X with diameter = true"));
    }
    let spindle = m
        .spindles
        .iter()
        .find(|s| s.kind == SpindleKind::Turning)
        .ok_or_else(|| missing("a turning spindle"))?;
    let stations = m
        .turrets
        .first()
        .map(|t| t.stations)
        .ok_or_else(|| missing("a turret"))?;
    let c = spindle.c_joint.as_ref().and_then(|cj| joint(cj)).map(|j| {
        let d = j.axis[0] * spindle.axis[0] + j.axis[1] * spindle.axis[1] + j.axis[2] * spindle.axis[2];
        (if d < 0.0 { -1.0 } else { 1.0 }, j.range)
    });
    let y = joint("Y").map(|j| j.range);
    let live = m
        .turrets
        .first()
        .and_then(|t| t.live.as_ref())
        .map(|l| m.spindles.iter().find(|s| &s.name == l).and_then(|s| s.rpm));
    Ok(Lathe {
        name: m.name.clone(),
        control: m.control.clone(),
        x: xj.range,
        z: zj.range,
        rpm: spindle.rpm,
        stations,
        coolants: m.coolants.clone(),
        c,
        y,
        live,
    })
}

/// The lathe named `name` in a machine-definition TOML text.
pub fn lathe(src: &str, name: &str) -> Result<Lathe, MachineError> {
    let defs = MachineDef::parse_all(src).map_err(|e| MachineError::Def(format!("{e:?}")))?;
    let m = defs
        .iter()
        .find(|m| m.name == name)
        .ok_or_else(|| MachineError::NotFound(name.into()))?;
    from_def(m)
}

/// A lathe of forge-machine's built-in library by name.
pub fn builtin(name: &str) -> Result<Lathe, MachineError> {
    let lib = Library::with_builtin();
    let m = lib.get(name).map_err(|e| MachineError::NotFound(e.to_string()))?;
    from_def(m)
}

/// Where the work and the tools sit on the machine: the machine Z of the part's Z0, and each
/// station's geometry offsets [x (radius), z] (joint = tip + offset).
#[derive(Clone, Debug, PartialEq)]
pub struct Place {
    pub z0: f64,
    pub tools: Vec<(u32, [f64; 2])>,
}
