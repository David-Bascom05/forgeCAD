//! The `machining` document: CAM in .fg (research/cam/build.md §6).
//!
//! A machining document is a .fg file whose first statement is the bare name `machining`. Its
//! statements are the language's own (`shared`, `param`, `NAME = call(..)`), read by the same
//! parser; the calls are CAM's built-ins:
//!
//! ```text
//! machining
//! shared tol = 0.01
//! f     = part("flange.fg", material: "6061-T6")    # the part and its stock material
//! m     = machine("generic-vmc3")
//! t1    = tool("face-50", t: 1, stickout: 30, holder: "bt40-er32")
//! t2    = tool("flat-6", t: 2, stickout: 25, holder: "bt40-er32")
//! op1   = setup(f, machine: m, stock: box(margin: (3, 3, 2)), origin: "top-center", tol: tol)
//! face  = facing(op1, tool: t1, step: 1)
//! prof  = contour(op1, tool: t2, side: "outside", from: 12, to: 0, step: 4)
//! bore  = pocket(op1, f.bore_h, tool: t2, stepover: 2.5, step: 3)
//! bolts = drill(op1, f.bolts, plan: "auto")
//! prog  = program(op1, post: "fanuc", number: 1001)
//! ```
//!
//! Every operation's path is posted, read back (the round trip), and the path the text means is
//! what is certified: the cutter against the part (gouge), the shank and holder against the part
//! and the stock, rapids against both. An op whose checks are not all `pass` is refused, with the
//! check, where, and a fix. The reply is `forgecad.cam/1`.
use forge_lang::syntax::{self, Arg, Expr, ExprKind, StmtKind};
use forge_math::ipow::Powi as _;
pub mod cycle;
pub mod export;
pub mod holes;
pub mod life;
pub mod machines;
/// The memos (kernel/forge-memo), by the path they had here.
pub use forge_memo as memo;
pub mod probing;
pub mod prof;
pub mod release;
pub mod sim;
pub mod toollog;
pub mod toolstore;

use forge_agent::json::Json;
use forge_cam::ops::{self, CheckOut, Heights, OpPath, PMove, Phase, Stock, ToolUse};
use forge_cam_geom::check::Face;
use forge_cam_geom::region::{Loop, P2, Region, Seg, p2};
use forge_post::{CycleKind, Rec};
use forge_tooling::resolve::{self, Ask, Verdict};
use forge_tooling::{Kind, Library, feeds};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Builds the staged stock even where the checks against it cannot fail (tests/stock_skip.rs,
/// the skip's differential test). Off by default.
#[doc(hidden)]
pub static FULL_STOCK: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Runs the G5 machine check (`Cam::machine_checks`). Off only in tests/stock_skip.rs: G5 reads the
/// posted text, not the staged stock, and the test compares the text. On by default.
#[doc(hidden)]
pub static MACHINE_CHECK: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);

/// The peck retract and chip-break lift (mm) the posted cycles are read with: the controls'
/// usual values by default; tests/peck.rs sets others to show the verdicts do not depend on them.
#[doc(hidden)]
pub static CYCLE_PARAMS: std::sync::Mutex<(f64, f64)> =
    std::sync::Mutex::new((forge_post::PECK_CLEAR, forge_post::CHIP_LIFT));

/// A surfacing op's path and z-level's voids, or its refusal.
type Surfaced = Result<(OpPath, Vec<(Region, f64)>), String>;
static SURFACED: memo::Memo<Surfaced> = memo::Memo::new();

/// The certifications made by earlier runs of documents in this process (memo.rs).
static CERTIFIED: memo::Memo<ops::CheckSummary> = memo::Memo::new();

/// Parts' sections at a height (`PartIn::section`).
static SECTIONS: memo::Memo<Result<Region, forge_cam::section::SectionError>> = memo::Memo::new();

/// Programs' round trips (G6): the text and the motion read back, or why not.
type RoundTrip = Result<(String, Vec<forge_post::Motion>), String>;
static ROUND_TRIPS: memo::Memo<RoundTrip> = memo::Memo::new();

/// 2D ops' engagement samples, per path (`feeds_from_engagement`).
static SCHEDULED: memo::Memo<Vec<Vec<forge_cam::engage::Sample>>> = memo::Memo::new();

/// An adaptive clearing's path, the cells it cleared per level and its notes, or its refusal
/// (`adaptive_memo`).
type Cleared = Result<(OpPath, Vec<(Region, f64)>, Vec<String>), String>;
static ADAPTIVE: memo::Memo<Cleared> = memo::Memo::new();

/// `forge_cam::adaptive::adaptive`, taken from an earlier run when every argument is the same
/// (memo.rs): it is a function of them alone (no clock, file or state; two env switches only
/// print), so the path and voids are the ones it would make. The cut by each of its fields
/// (a new field fails to compile until it is in the key); the rest by their full text. Without
/// it every rerun and every edit of another op cut each adaptive op again: seconds a click.
fn adaptive_memo(
    rg: &Region,
    cut: ops::Cut,
    span: ops::Span,
    ip: &forge_cam::stock::InProcess,
    prm: &forge_cam::adaptive::Adaptive,
) -> Cleared {
    let ops::Cut {
        tool,
        tidx,
        h,
        feed,
        ramp_feed,
        lead_feed,
    } = cut;
    // of the tool, only what the generator reads: the cutter's record (`tool.tool`), not its
    // number, holder, stickout or assembled shape (pinned by
    // adaptive_reads_no_other_part_of_the_tool), so a stickout or holder edit reuses the path
    let key = format!(
        "adaptive/2 {:?}",
        (
            rg,
            (&tool.tool, tidx, h, feed, ramp_feed, lead_feed),
            span,
            ip,
            prm
        )
    );
    ADAPTIVE.get_or(key, || {
        forge_cam::adaptive::adaptive(rg, cut, span, ip, prm)
            .map(|o| (o.path, o.voids, o.notes))
            .map_err(|e| e.refusal(""))
    })
}

/// An op's paths with their links hopped (`Cam::hop_links`), the setup's height map they left,
/// and that map's identity: the number of the call that made it (`HOP_ID`), never reused, so a
/// later op's key names the map it starts from exactly without printing it.
type Hopped = (Vec<OpPath>, forge_cam::engage::HeightMap, u64);
static HOPPED: memo::Memo<Hopped> = memo::Memo::new();
static HOP_ID: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

/// A 3-axis finishing op's paths (or refusal), the lines it adds to the plan, and its finish record.
type Finished = (Result<Vec<OpPath>, String>, Vec<String>, Option<Finish>);
static FINISHED: memo::Memo<Finished> = memo::Memo::new();

/// `ops::certify_with`, taken from an earlier run when every argument is the same (each
/// number the same number): it is a function of these arguments alone (no clock, file or other
/// state; the kernel's own memos are by content), so the summary is the one it would make. An
/// edit to one op re-certifies only the ops whose posted path, tool, target faces, stock
/// stages, fixture, clearances or tolerance it changed.
#[allow(clippy::too_many_arguments)]
fn certify_memo(
    p: &OpPath,
    tool: &ops::ToolUse,
    (part, part_key): (&[Face], &str),
    (stages, stages_key): (&[(usize, Vec<Face>)], &str),
    (fixture, fixture_key): (&[Face], &str),
    fclear: f64,
    tol: f64,
    clearance: f64,
    column: bool,
) -> ops::CheckSummary {
    // the faces by what they are made from (each `*_key` names its faces exactly: see the
    // caller), the rest by their full text
    // each stand-in Debug-printed as a string (quoted and escaped): the components cannot run
    // into each other, so distinct inputs give distinct keys by construction
    let key = format!(
        "certify_with/3 {:?} {:?}",
        (p, tool, fclear, tol, clearance, column),
        (part_key, stages_key, fixture_key)
    );
    CERTIFIED.get_or(key, || {
        ops::certify_with(p, tool, part, stages, fixture, fclear, tol, clearance, column)
    })
}

/// The sketches a machining document's engrave and slot ops cut (`NAME = engrave(SETUP,
/// PART.SKETCH, ..)`, `slot(..)`), by the name of the part they are written of: those ops ask
/// their part for the sketch's frame. Only that form is read; a sketch reached otherwise is
/// asked of its part anew (`PartIn::frame_of`).
fn frames_wanted(prog: &[forge_lang::syntax::Stmt]) -> BTreeMap<String, Vec<String>> {
    let mut out: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for st in prog {
        let StmtKind::Assign { value, .. } = &st.kind else {
            continue;
        };
        let ExprKind::Call(f, args) = &value.kind else {
            continue;
        };
        if !matches!(&f.kind, ExprKind::Name(n) if n == "engrave" || n == "slot") {
            continue;
        }
        // the second positional argument
        let Some(a) = args.iter().filter(|a| a.name.is_none()).nth(1) else {
            continue;
        };
        if let ExprKind::Attr(x, sk) = &a.value.kind
            && let ExprKind::Name(part) = &x.kind
        {
            let v = out.entry(part.clone()).or_default();
            if !v.contains(sk) {
                v.push(sk.clone());
            }
        }
    }
    out
}

/// Whether a source is a machining document.
pub fn is_machining(src: &str) -> bool {
    match syntax::parse(src) {
        Ok(p) => {
            matches!(p.first().map(|s| &s.kind), Some(StmtKind::Expr(Expr { kind: ExprKind::Name(n), .. })) if n == "machining")
        }
        Err(_) => false,
    }
}

#[derive(Clone, Debug)]
enum V {
    Num(f64),
    Str(String),
    Tuple(Vec<V>),
    Part(usize),
    Machine(String),
    Tool(usize),
    Setup(usize),
    Holes(usize, String),
    /// A part's sketch, by name.
    Sketch(usize, String),
    Stock(StockSpec),
    Vise(ViseSpec),
    /// A workholding library device placed by its model: `workholding("NAME", at:, turn:)`.
    Hold(HoldSpec),
    /// Soft jaws: their index, and the jaws as a part.
    Jaws(usize, usize),
    /// A height of the model: the plane of a horizontal face of part `part` (`f.base.end`) at
    /// `z` in its frame, plus `off` along the setup's up (`f.base.end + 0.5`); an op's `from:`
    /// or `to:` reads it in its setup's frame (a turned-over part's is h − z).
    Height {
        part: usize,
        z: f64,
        off: f64,
    },
    /// A closed chain of a part's edges (`chain(f, "edges(of: boss)")`): one loop of lines and
    /// arcs in the horizontal plane at `z`, counter-clockwise, in part `part`'s frame.
    Chain {
        part: usize,
        z: f64,
        region: Region,
    },
    #[allow(dead_code)]
    Op(usize),
}

/// G8's answer for an op: the words, and when not held, the refusal and its fix.
type Holding = (String, Option<(String, String)>);

#[derive(Clone, Debug)]
struct HoldSpec {
    name: String,
    /// Where the model's own origin goes in the part frame.
    at: [f64; 3],
    /// Quarter turns about z (`turn: 90` is one).
    quarters: i32,
    clearance: f64,
}

#[derive(Clone, Debug)]
struct ViseSpec {
    name: String,
    axis: usize,
    clamp: Option<f64>,
    parallel: f64,
    clearance: f64,
}

#[derive(Clone, Debug)]
enum StockSpec {
    /// Margins x, y, above, and below the part.
    Margin([f64; 3], f64),
    Box {
        min: [f64; 3],
        max: [f64; 3],
    },
    /// A bar (`cylinder`) or a tube (`id`) along z about the part's centre: its diameter (or
    /// the part's round extent plus the radial margin), its bore, the margin above, below.
    Round {
        d: Option<f64>,
        id: Option<f64>,
        radial: f64,
        above: f64,
        below: f64,
    },
    /// A stock modelled as its own part file (a prism along z, in the part's frame).
    Solid(String),
}

struct PartIn {
    /// The part's source and where it is, to read its sketches.
    src: String,
    pdir: std::path::PathBuf,
    /// The workholding a setup of this part gets unless it names one (soft jaws, held to be cut).
    hold: Option<forge_cam::fixture::Fixture>,
    /// This is part `k` turned over about x (a later setup's view of it).
    turn_of: Option<usize>,
    /// This is part `k` posed by a quarter turn (`setup(.., up:, spin:)`): its frame is the
    /// rotation of k's, exactly (forge_cam::pose).
    pose_of: Option<(usize, forge_cam::pose::Rot)>,
    /// This is part `k` tilted (an indexed setup, 3+2): its frame is k's moved by the turn, in
    /// floating point, its faces' mu grown by the turn's eps (forge_cam::pose::Turn).
    tilt_of: Option<(usize, forge_cam::pose::Turn)>,
    file: String,
    faces: Vec<Face>,
    /// `faces`' full text, made once (the certification memo's key for them): `faces` is not
    /// changed after the part is read.
    faces_text: std::sync::OnceLock<String>,
    holes: Vec<holes::HoleInfo>,
    bbox: ([f64; 3], [f64; 3]),
    /// ISO 513 group: `group:`, else the stock material's record, else its family; "" when
    /// none is known (never a silent default).
    group: String,
    /// The stock material (forge-material name): `part(.., material:)`, else the part's own.
    material: Option<String>,
    /// The stock material's family (forge-material: aluminium, copper, steel, ...), for the
    /// generic class of a tool with no maker data.
    family: Option<String>,
    /// The stock's hardness band from its record's cited hardness (feeds::hardness_band_of_hb).
    hardness: Option<&'static str>,
    /// Where the material and group came from, for the reply and the fixes.
    material_note: String,
    /// The material's machining data (its record's machining.* keys), read once.
    stock: Option<feeds::Stock>,
    /// The part as its load ran it (anchors on), for its sketches' frames without running it
    /// again (`frame_of`): kept only when the document engraves or slots; None otherwise (and
    /// for a turned part or soft jaws), where a frame is asked of the source anew.
    prepared: Option<std::sync::Arc<forge_lang::query::Prepared>>,
}

/// An indexed setup: the machine turns the part (or the head) so the tool points along the
/// setup's up, and holds the rotaries there while the setup's ops run (research/cam/5axis.md §2).
#[derive(Clone, Debug)]
pub struct IndexIn {
    /// The rotary joints' values (deg, as posted: to 0.001), in the machine's joint order.
    pub joints: Vec<(String, f64)>,
    /// The other solutions (each the joints' values).
    pub alternatives: Vec<Vec<(String, f64)>>,
    /// The part's frame to the setup's (the machine's X, Y, Z at those values).
    pub turn: forge_cam::pose::Turn,
    /// The stock and the workholding in the part's frame, as they sit on the table.
    pub part_stock: Stock,
    pub part_fixture: Option<forge_cam::fixture::Fixture>,
    /// The part's frame to the part mount's (the placement on the table): a shift.
    pub shift: [f64; 3],
    /// The programmable frame that turns the part's frame on the table into the setup's, as
    /// SINUMERIK's AROT blocks (each about the frame's own axis as it stands), when the
    /// machine's rotaries all turn the table about X, Y or Z; else why not.
    pub arot: Result<Vec<(char, f64)>, String>,
    /// The work offset under TRAORI (the WCS zero in the table's frame with the rotaries at 0):
    /// the X, Y, Z (gauge point, as G54 holds them) over the setup's origin as it sits on the
    /// table at home.
    pub at_traori: [f64; 3],
}

struct SetupIn {
    name: String,
    part: usize,
    machine: String,
    stock: Stock,
    origin: [f64; 3],
    wcs: u32,
    tol: f64,
    clearance: f64,
    heights: Heights,
    /// The work offset: the machine coordinates of the WCS origin (as G54 holds them; the
    /// tool's length comes from H). None: not placed (G5 then checks the spans only).
    at: Option<[f64; 3]>,
    /// The in-process stock as the ops so far left it.
    ip: forge_cam::stock::InProcess,
    /// The stock's kind as declared: box, cylinder, tube or solid.
    stock_kind: &'static str,
    /// The workholding, if the setup names one.
    fixture: Option<forge_cam::fixture::Fixture>,
    /// An indexed setup (3+2 or a 4th axis): the rotary joints' values, the part's turn into the
    /// setup's frame, and the stock and workholding as they sit on the table.
    index: Option<IndexIn>,
    /// The vise holding the part (`fixture: vise("NAME", ..)`), for G8.
    vise: Option<String>,
    /// The setup this one continues, the part turned over.
    from: Option<usize>,
    /// The fixture's memo key (`fixture_key`) and its faces, worked out once: every op of the
    /// setup shares them.
    fkey: std::sync::OnceLock<String>,
    ffaces: std::sync::OnceLock<Vec<forge_cam_geom::check::Face>>,
}

/// The memo key of what holds a setup's stock. A fixture placed from the workholding library is
/// keyed by its placement (each body's prims, keep-out and model reference: its faces are a pure
/// function of those, a model's text being fixed for its name) and its clearance; any other by
/// the sha256 of its faces' bits (what the checker reads of them). Formatting the faces instead
/// cost more than checking them once a vise is its maker's model (thousands of faces).
fn fixture_key(f: Option<&forge_cam::fixture::Fixture>, stock: &Stock) -> String {
    let Some(f) = f else {
        return format!("none {stock:?}");
    };
    if let Some(p) = &f.placed {
        let bodies: Vec<_> = p
            .bodies
            .iter()
            .map(|b| (&b.name, &b.prims, b.keepout, &b.exact))
            .collect();
        return format!("placed {bodies:?} {} {stock:?}", f.clearance);
    }
    let mut bytes = Vec::new();
    for x in f.faces() {
        forge_cam::fixture_model::face_bits(&x, &mut bytes);
    }
    let mut h = forge_git::hash::Sha256::new();
    h.update(&bytes);
    let d: String = h.finish().iter().map(|b| format!("{b:02x}")).collect();
    format!("{d} {stock:?}")
}

/// One operation, as made and as checked.
/// What a 3-axis finishing op derived and did, for the reply and the dialogs.
#[derive(Clone, Debug, PartialEq)]
pub struct Finish {
    /// The cusp asked for (mm), when the spacing was derived from one.
    pub cusp: Option<f64>,
    /// The cusp the spacing is proven to bound on a plane at the op's slopes (mm): the scallop
    /// module's certified enclosure, upper end (an upper bound only for a bull on a slope).
    pub cusp_bound: Option<f64>,
    /// The horizontal stepover and the step-down used (mm; 0 when the op has none).
    pub stepover: f64,
    pub stepdown: f64,
    /// Links: stayed down, lifted, retracted.
    pub links: [usize; 3],
}

#[derive(Default)]
pub struct OpOut {
    pub name: String,
    pub kind: &'static str,
    pub setup: usize,
    pub tool: Option<usize>,
    pub paths: Vec<OpPath>,
    pub feeds: Option<feeds::Feeds>,
    /// Feeds and speeds resolved in layers (forge_tooling::resolve), with the source of each
    /// value and the op's feed checks; None for hole plans (drill feeds are not resolved yet).
    pub resolved: Option<resolve::Resolved>,
    /// A hole plan's drilling feeds and speeds (forge_tooling::resolve::drilling), per tool:
    /// ("spot" | "drill", the tool's id, what was resolved).
    pub drilled: Vec<(&'static str, String, resolve::DrillResolved)>,
    pub checks: Vec<CheckOut>,
    pub pairs: usize,
    pub cells: usize,
    pub status: &'static str,
    /// Why it was refused, for a person (units, a subject, where).
    pub refusal: Option<String>,
    /// The refusal's typed code, for a program: a check's rule (`gouge`, `holder_collision`,
    /// `rapid_clear`, ..) or a refusal's own (`NeedTool`, `WrongPitch`, `NotPrism`, ..).
    pub code: Option<String>,
    pub fix: Option<String>,
    pub moves: usize,
    pub length_cut: f64,
    pub length_rapid: f64,
    pub time_s: f64,
    pub least: f64,
    pub plan: Vec<String>,
    /// The stock it is asked to leave on the part (δ).
    pub leave: f64,
    /// The target it is certified against when not the part: P ∖ Δ for declared removals.
    target: Option<Vec<Face>>,
    /// Declared removals (Δ): what each is and where.
    pub removals: Vec<String>,
    /// The paths as the posted text means them (read back from the program, in the part's
    /// frame), one per path once a program posts the op: what the checks' `move_index` counts.
    pub posted: Vec<OpPath>,
    /// The stock this op starts from (G2, G3 are checked against it).
    stock_before: Option<forge_cam::stock::InProcess>,
    /// What the op provably clears: (region, or the whole box; its final floor).
    voids: Vec<(Option<Region>, f64)>,
    /// The lowest tool tip of its posted paths, as the text reads back (∞ until posted).
    pub deepest: f64,
    /// 3-axis finishing (forge-cam-3d's ops): the derived spacing and the links.
    pub finish: Option<Finish>,
    /// A probing op's points and what it measures (None for a cutting op).
    pub probe: Option<probing::ProbeOut>,
    /// The op's own coolant (`coolant:` on the op): over the program's and the path's own.
    pub coolant: Option<forge_post::Coolant>,
    /// Cutter radius compensation (`contour(.., comp: "wear", wear: W)`): the side the control
    /// puts the tool on, and the most the wear register may hold (mm). The path posted is the
    /// tool centre's; certified as posted, and again with every body grown by what the register
    /// can move it (`comp_check`).
    pub comp: Option<(forge_post::CompSide, f64)>,
    /// A stop the user placed before the op (`stop: "message"`, M00; `optional_stop:`, M01):
    /// optional or not, and the message for the operator.
    pub stop: Option<(bool, String)>,
    /// G8, the part held (research/cam/gaps-plan.md 3b): the vise's friction at both jaws
    /// against the op's peak tangential cutting force, as words ("held: ..." or "not checked:
    /// why"). None where no vise holds the setup's part. A part not held refuses the op.
    pub held: Option<String>,
}

/// `Cam::check`'s answer for one op: clear only if it was posted and every check passed.
#[derive(Clone, Debug)]
pub struct OpChecks {
    pub op: String,
    pub clear: bool,
    pub checks: Vec<CheckOut>,
    pub pairs: usize,
    pub cells: usize,
}

pub struct ProgramOut {
    pub name: String,
    pub setups: Vec<usize>,
    /// The ops it posts, in order (every op of its setups, or those `ops:` names).
    pub ops: Vec<usize>,
    /// With `split: "setup"`: the one setup this part of the program posts (its name is then
    /// `PROGRAM/SETUP`).
    pub setup: Option<String>,
    pub post: String,
    pub text: Option<String>,
    pub lines: usize,
    /// Each op path's lines in `text` (op, first, last; 1-based): from its first motion to its
    /// last (its approach, cuts and retract), not the tool change, spindle, coolant or machine
    /// home around it, nor what comes between setups (forge_post::print_mapped).
    pub path_lines: Vec<(usize, usize, usize)>,
    /// Why it is not released, for a person.
    pub error: Option<String>,
    /// The error's typed code, for a program (`UnknownPost`, `OutOfRange`, `NotReleased`,
    /// `OutOfOrder`, ..).
    pub code: Option<String>,
    pub round_trip: bool,
    /// In inches (`units: "inch"`): lengths in 10^-decimals inch, feeds in inch/min.
    pub inch: bool,
    /// Posted with the user's own post (a project's `cam/posts/NAME.toml`): its file, relative
    /// to the document, and its source (the machine run and the timing read the program with it).
    pub post_file: Option<(String, String)>,
}

/// Each built-in's arguments: keywords, and `#0`, `#1`.. for positionals. `named_of` refuses any
/// other (a typed error naming the nearest); CAM-UI's schema is checked against it, and
/// research/forge-lang/lean/COVERAGE.md lists it (lang_coverage). A reader of a new keyword adds
/// it here in the same change.
pub const ARGS: &[(&str, &[&str])] = &[
    // FEEDS-SPEEDS' keywords (feeds/model) are listed with each built-in that takes them
    ("part", &["#0", "group", "material"]),
    ("machine", &["#0"]),
    (
        "tool",
        &[
            "#0",
            "t",
            "stickout",
            "holder",
            "vc",
            "rpm",
            "chip",
            "fz",
            "feed",
            "ap",
            "ae",
            "max_angle",
            "tilt",
            "plunge_feed",
            "ramp_feed",
            "lead_in_feed",
            "max_power",
            "max_torque",
            "max_deflection",
            "min_feed",
            "max_feed",
        ],
    ),
    (
        "setup",
        &[
            "#0",
            "machine",
            "stock",
            "origin",
            "wcs",
            "at",
            "tol",
            "clearance",
            "clear",
            "retract",
            "fixture",
            "from",
            "up",
            "spin",
            "rotary",
        ],
    ),
    (
        "facing",
        &[
            "#0",
            "tool",
            "to",
            "step",
            "leave_axial",
            "vc",
            "rpm",
            "chip",
            "fz",
            "feed",
            "ap",
            "ae",
            "max_angle",
            "tilt",
            "plunge_feed",
            "ramp_feed",
            "lead_in_feed",
            "max_power",
            "max_torque",
            "max_deflection",
            "min_feed",
            "max_feed",
            "coolant",
            "stop",
            "optional_stop",
        ],
    ),
    (
        "clear",
        &[
            "#0",
            "tool",
            "from",
            "to",
            "step",
            "stepover",
            "leave",
            "leave_axial",
            "ramp",
            "vc",
            "rpm",
            "chip",
            "fz",
            "feed",
            "ap",
            "ae",
            "max_angle",
            "tilt",
            "plunge_feed",
            "ramp_feed",
            "lead_in_feed",
            "max_power",
            "max_torque",
            "max_deflection",
            "min_feed",
            "max_feed",
            "coolant",
            "stop",
            "optional_stop",
        ],
    ),
    (
        "adaptive",
        &[
            "#0",
            "tool",
            "from",
            "to",
            "step",
            "region",
            "engagement",
            "step_length",
            "leave",
            "sweep",
            "passes",
            "vc",
            "rpm",
            "chip",
            "fz",
            "feed",
            "ap",
            "ae",
            "max_angle",
            "tilt",
            "plunge_feed",
            "ramp_feed",
            "lead_in_feed",
            "max_power",
            "max_torque",
            "max_deflection",
            "min_feed",
            "max_feed",
            "coolant",
            "stop",
            "optional_stop",
        ],
    ),
    (
        "contour",
        &[
            "#0",
            "tool",
            "side",
            "from",
            "to",
            "step",
            "leave",
            "leave_axial",
            "direction",
            "finish",
            "finish_step",
            "spring",
            "lead",
            "lead_radius",
            "lead_sweep",
            "lead_length",
            "entry",
            "overlap",
            "tabs",
            "tab_spacing",
            "tab_at",
            "tab_width",
            "tab_height",
            "tab_shape",
            "vc",
            "rpm",
            "chip",
            "fz",
            "feed",
            "ap",
            "ae",
            "max_angle",
            "tilt",
            "plunge_feed",
            "ramp_feed",
            "lead_in_feed",
            "max_power",
            "max_torque",
            "max_deflection",
            "min_feed",
            "max_feed",
            "coolant",
            "comp",
            "wear",
            "stop",
            "optional_stop",
            "chain",
        ],
    ),
    (
        "pocket",
        &[
            "#0",
            "#1",
            "tool",
            "from",
            "to",
            "step",
            "stepover",
            "leave",
            "leave_axial",
            "ramp",
            "vc",
            "rpm",
            "chip",
            "fz",
            "feed",
            "ap",
            "ae",
            "max_angle",
            "tilt",
            "plunge_feed",
            "ramp_feed",
            "lead_in_feed",
            "max_power",
            "max_torque",
            "max_deflection",
            "min_feed",
            "max_feed",
            "coolant",
            "stop",
            "optional_stop",
        ],
    ),
    (
        "drill",
        &[
            "#0",
            "#1",
            "plan",
            "vc",
            "rpm",
            "f",
            "feed",
            "peck",
            "max_power",
            "max_torque",
            "tap_vc",
            "tap_rpm",
            "allowance",
            "coolant",
            "stop",
            "optional_stop",
        ],
    ),
    (
        "engrave",
        &[
            "#0",
            "#1",
            "tool",
            "depth",
            "step",
            "from",
            "offset",
            "axial_offset",
            "vc",
            "rpm",
            "chip",
            "fz",
            "feed",
            "ap",
            "ae",
            "max_angle",
            "tilt",
            "plunge_feed",
            "ramp_feed",
            "lead_in_feed",
            "max_power",
            "max_torque",
            "max_deflection",
            "min_feed",
            "max_feed",
            "coolant",
            "stop",
            "optional_stop",
        ],
    ),
    (
        "slot",
        &[
            "#0",
            "#1",
            "tool",
            "depth",
            "step",
            "from",
            "ramp",
            "offset",
            "axial_offset",
            "vc",
            "rpm",
            "chip",
            "fz",
            "feed",
            "ap",
            "ae",
            "max_angle",
            "tilt",
            "plunge_feed",
            "ramp_feed",
            "lead_in_feed",
            "max_power",
            "max_torque",
            "max_deflection",
            "min_feed",
            "max_feed",
            "coolant",
            "stop",
            "optional_stop",
        ],
    ),
    (
        "thread_mill",
        &[
            "#0",
            "#1",
            "tool",
            "length",
            "passes",
            "spring",
            "hand",
            "starts",
            "lead",
            "vc",
            "rpm",
            "chip",
            "fz",
            "feed",
            "ap",
            "ae",
            "max_angle",
            "tilt",
            "plunge_feed",
            "ramp_feed",
            "lead_in_feed",
            "max_power",
            "max_torque",
            "max_deflection",
            "min_feed",
            "max_feed",
            "coolant",
            "stop",
            "optional_stop",
        ],
    ),
    (
        "edge_break",
        &[
            "#0",
            "tool",
            "at",
            "size",
            "tip_offset",
            "vc",
            "rpm",
            "chip",
            "fz",
            "feed",
            "ap",
            "ae",
            "max_angle",
            "tilt",
            "plunge_feed",
            "ramp_feed",
            "lead_in_feed",
            "max_power",
            "max_torque",
            "max_deflection",
            "min_feed",
            "max_feed",
            "coolant",
            "stop",
            "optional_stop",
        ],
    ),
    (
        "bore",
        &[
            "#0",
            "#1",
            "tool",
            "pitch",
            "ramp",
            "finish_leave",
            "spring",
            "leave",
            "leave_axial",
            "vc",
            "rpm",
            "chip",
            "fz",
            "feed",
            "ap",
            "ae",
            "max_angle",
            "tilt",
            "plunge_feed",
            "ramp_feed",
            "lead_in_feed",
            "max_power",
            "max_torque",
            "max_deflection",
            "min_feed",
            "max_feed",
            "coolant",
            "stop",
            "optional_stop",
        ],
    ),
    (
        "soft_jaw",
        &[
            "#0",
            "blank",
            "from",
            "grip",
            "fit",
            "tool",
            "relief",
            "min_contact",
        ],
    ),
    (
        "program",
        &[
            "#0",
            "post",
            "number",
            "ops",
            "split",
            "decimals",
            "feed_decimals",
            "units",
            // read by CAM-UI's export (cam/ui-3 export.rs)
            "file",
            "ext",
            "out",
            "comment",
            "tools",
            "coolant",
            "stop",
            "optional_stop",
        ],
    ),
    // the 3-axis ops (`step` the step-down, `down` its old name until the next train; parallel
    // lists `step` only to refuse it with the fix)
    (
        "parallel",
        &[
            "#0",
            "tool",
            "leave",
            "leave_axial",
            "floor",
            "area",
            "stepover",
            "angle",
            "sample",
            "step",
            "vc",
            "rpm",
            "chip",
            "fz",
            "feed",
            "ap",
            "ae",
            "max_angle",
            "tilt",
            "plunge_feed",
            "ramp_feed",
            "lead_in_feed",
            "max_power",
            "max_torque",
            "max_deflection",
            "min_feed",
            "max_feed",
            "ramp",
            "grid",
            "fit",
            "coolant",
            "stop",
            "optional_stop",
        ],
    ),
    (
        "waterline",
        &[
            "#0",
            "tool",
            "leave",
            "leave_axial",
            "floor",
            "area",
            "from",
            "to",
            "step",
            "down",
            "grid",
            "vc",
            "rpm",
            "chip",
            "fz",
            "feed",
            "ap",
            "ae",
            "max_angle",
            "tilt",
            "plunge_feed",
            "ramp_feed",
            "lead_in_feed",
            "max_power",
            "max_torque",
            "max_deflection",
            "min_feed",
            "max_feed",
            "ramp",
            "stepover",
            "fit",
            "coolant",
            "stop",
            "optional_stop",
        ],
    ),
    (
        "zlevel",
        &[
            "#0",
            "tool",
            "leave",
            "leave_axial",
            "floor",
            "area",
            "from",
            "to",
            "step",
            "down",
            "stepover",
            "grid",
            "vc",
            "rpm",
            "chip",
            "fz",
            "feed",
            "ap",
            "ae",
            "max_angle",
            "tilt",
            "plunge_feed",
            "ramp_feed",
            "lead_in_feed",
            "max_power",
            "max_torque",
            "max_deflection",
            "min_feed",
            "max_feed",
            "ramp",
            "coolant",
            "stop",
            "optional_stop",
        ],
    ),
    (
        "pencil",
        &[
            "#0",
            "tool",
            "leave",
            "leave_axial",
            "floor",
            "area",
            "from",
            "to",
            "grid",
            "sample",
            "cusp",
            "stay",
            "lift",
            "fit",
            "kink",
            "min_len",
            "vc",
            "rpm",
            "chip",
            "fz",
            "feed",
            "ap",
            "ae",
            "max_angle",
            "tilt",
            "plunge_feed",
            "ramp_feed",
            "lead_in_feed",
            "max_power",
            "max_torque",
            "max_deflection",
            "min_feed",
            "max_feed",
            "ramp",
            "stepover",
            "coolant",
            "stop",
            "optional_stop",
        ],
    ),
    (
        "scallop",
        &[
            "#0",
            "tool",
            "leave",
            "leave_axial",
            "floor",
            "area",
            "from",
            "to",
            "grid",
            "sample",
            "cusp",
            "stay",
            "lift",
            "fit",
            "stepover",
            "walls",
            "vc",
            "rpm",
            "chip",
            "fz",
            "feed",
            "ap",
            "ae",
            "max_angle",
            "tilt",
            "plunge_feed",
            "ramp_feed",
            "lead_in_feed",
            "max_power",
            "max_torque",
            "max_deflection",
            "min_feed",
            "max_feed",
            "ramp",
            "coolant",
            "stop",
            "optional_stop",
        ],
    ),
    (
        "rest",
        &[
            "#0",
            "tool",
            "leave",
            "leave_axial",
            "floor",
            "area",
            "from",
            "to",
            "grid",
            "sample",
            "cusp",
            "stay",
            "lift",
            "fit",
            "after",
            "after_leave",
            "stepover",
            "min",
            "margin",
            "angle",
            "vc",
            "rpm",
            "chip",
            "fz",
            "feed",
            "ap",
            "ae",
            "max_angle",
            "tilt",
            "plunge_feed",
            "ramp_feed",
            "lead_in_feed",
            "max_power",
            "max_torque",
            "max_deflection",
            "min_feed",
            "max_feed",
            "ramp",
            "coolant",
            "stop",
            "optional_stop",
        ],
    ),
    (
        "steep_shallow",
        &[
            "#0",
            "tool",
            "leave",
            "leave_axial",
            "floor",
            "area",
            "from",
            "to",
            "grid",
            "sample",
            "cusp",
            "stay",
            "lift",
            "fit",
            "threshold",
            "step",
            "down",
            "stepover",
            "overlap",
            "angle",
            "vc",
            "rpm",
            "chip",
            "fz",
            "feed",
            "ap",
            "ae",
            "max_angle",
            "tilt",
            "plunge_feed",
            "ramp_feed",
            "lead_in_feed",
            "max_power",
            "max_torque",
            "max_deflection",
            "min_feed",
            "max_feed",
            "ramp",
            "coolant",
            "stop",
            "optional_stop",
        ],
    ),
    (
        "spiral",
        &[
            "#0",
            "tool",
            "leave",
            "leave_axial",
            "floor",
            "area",
            "from",
            "to",
            "grid",
            "sample",
            "cusp",
            "stay",
            "lift",
            "fit",
            "stepover",
            "center",
            "r0",
            "r1",
            "direction",
            "vc",
            "rpm",
            "chip",
            "fz",
            "feed",
            "ap",
            "ae",
            "max_angle",
            "tilt",
            "plunge_feed",
            "ramp_feed",
            "lead_in_feed",
            "max_power",
            "max_torque",
            "max_deflection",
            "min_feed",
            "max_feed",
            "ramp",
            "coolant",
            "stop",
            "optional_stop",
        ],
    ),
    (
        "radial",
        &[
            "#0",
            "tool",
            "leave",
            "leave_axial",
            "floor",
            "area",
            "from",
            "to",
            "grid",
            "sample",
            "cusp",
            "stay",
            "lift",
            "fit",
            "stepover",
            "center",
            "r0",
            "r1",
            "vc",
            "rpm",
            "chip",
            "fz",
            "feed",
            "ap",
            "ae",
            "max_angle",
            "tilt",
            "plunge_feed",
            "ramp_feed",
            "lead_in_feed",
            "max_power",
            "max_torque",
            "max_deflection",
            "min_feed",
            "max_feed",
            "ramp",
            "coolant",
            "stop",
            "optional_stop",
        ],
    ),
    (
        "ramping",
        &[
            "#0",
            "tool",
            "leave",
            "leave_axial",
            "floor",
            "area",
            "from",
            "to",
            "grid",
            "sample",
            "cusp",
            "stay",
            "lift",
            "fit",
            "slope_min",
            "step",
            "down",
            "vc",
            "rpm",
            "chip",
            "fz",
            "feed",
            "ap",
            "ae",
            "max_angle",
            "tilt",
            "plunge_feed",
            "ramp_feed",
            "lead_in_feed",
            "max_power",
            "max_torque",
            "max_deflection",
            "min_feed",
            "max_feed",
            "ramp",
            "coolant",
            "stop",
            "optional_stop",
        ],
    ),
    (
        "flat",
        &[
            "#0",
            "tool",
            "leave",
            "leave_axial",
            "floor",
            "area",
            "from",
            "to",
            "grid",
            "sample",
            "cusp",
            "stay",
            "lift",
            "fit",
            "stepover",
            "angle",
            "vc",
            "rpm",
            "chip",
            "fz",
            "feed",
            "ap",
            "ae",
            "max_angle",
            "tilt",
            "plunge_feed",
            "ramp_feed",
            "lead_in_feed",
            "max_power",
            "max_torque",
            "max_deflection",
            "min_feed",
            "max_feed",
            "ramp",
            "coolant",
            "stop",
            "optional_stop",
        ],
    ),
    ("box", &["margin", "below", "min", "max"]),
    ("cylinder", &["d", "margin", "below"]),
    ("tube", &["d", "id", "margin", "below"]),
    ("solid", &["#0"]),
    ("chain", &["#0", "#1"]),
    ("vise", &["#0", "across", "clamp", "parallel", "clearance"]),
    ("workholding", &["#0", "at", "turn", "clearance"]),
    ("probe", &["#0", "t", "ball", "length", "stem", "body"]),
    (
        "probe_wcs",
        &[
            "#0",
            "tool",
            "kind",
            "at",
            "size",
            "axis",
            "side",
            "wcs",
            "approach",
            "over",
            "entry",
            "feed",
            "link_feed",
        ],
    ),
    (
        "inspect",
        &[
            "#0",
            "tool",
            "at",
            "normal",
            "nominal",
            "tol",
            "approach",
            "over",
            "entry",
            "feed",
            "link_feed",
        ],
    ),
    // 3-axis surfacing (CAM-3AXIS): the common op keys, area/floor/grid, each op's own, the feeds
];

/// The arguments `fname` takes (None: not a built-in with a list).
pub fn args_of(fname: &str) -> Option<&'static [&'static str]> {
    ARGS.iter().find(|(n, _)| *n == fname).map(|(_, a)| *a)
}

/// Every argument given is one `fname` takes, or the refusal: `UnknownArg`, with the nearest
/// (by edit distance, within a third of the name) as the fix, else the list.
fn check_args(fname: &str, m: &BTreeMap<String, V>) -> Result<(), String> {
    let Some(takes) = args_of(fname) else {
        return Ok(());
    };
    for k in m.keys() {
        if takes.contains(&k.as_str()) {
            continue;
        }
        if let Some(n) = k.strip_prefix('#') {
            let most = takes.iter().filter(|t| t.starts_with('#')).count();
            return Err(format!(
                "UnknownArg: `{fname}` takes {most} positional argument{} (argument {} is one too many)",
                if most == 1 { "" } else { "s" },
                n.parse::<usize>().unwrap_or(0) + 1
            ));
        }
        let named: Vec<&str> = takes.iter().copied().filter(|t| !t.starts_with('#')).collect();
        let near = named
            .iter()
            .map(|t| (edit_distance(k, t), *t))
            .min()
            .filter(|(d, t)| *d <= k.len().max(t.len()).div_ceil(3));
        return Err(match near {
            Some((_, t)) => {
                format!("UnknownArg: `{k}` is not an argument of `{fname}` (did you mean `{t}`?)")
            }
            None => format!(
                "UnknownArg: `{k}` is not an argument of `{fname}` (it takes: {})",
                named.join(", ")
            ),
        });
    }
    Ok(())
}

/// Levenshtein distance (bytes; the names are ASCII).
fn edit_distance(a: &str, b: &str) -> usize {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    for i in 1..=a.len() {
        let mut cur = vec![i; b.len() + 1];
        for j in 1..=b.len() {
            let sub = prev[j - 1] + usize::from(a[i - 1] != b[j - 1]);
            cur[j] = sub.min(prev[j] + 1).min(cur[j - 1] + 1);
        }
        prev = cur;
    }
    prev[b.len()]
}

/// A program's own post options (`program(.., decimals:, feed_decimals:, coolant:, units:)`).
#[derive(Clone, Copy, Debug, Default)]
struct PostOpts {
    decimals: Option<u32>,
    feed_decimals: Option<u32>,
    coolant: Option<forge_post::Coolant>,
    /// `units: "inch"`: lengths in inches and feeds in inch/min, at the dialect's inch decimals,
    /// under its cited inch code (refused where it has none).
    inch: bool,
}

/// A leftover's boxes, why, radius and lowest tip (as `Leftover` holds them).
type Reason = (Vec<[f64; 4]>, &'static str, Option<f64>, Option<f64>);

/// G4 for one setup: in each height band, the final stock less the part grown by the
/// tolerance: what is left. Empty bands are omitted.
#[derive(Clone, Debug)]
pub struct Leftover {
    pub setup: usize,
    pub z0: f64,
    pub z1: f64,
    /// Each left-over region's box, xmin ymin xmax ymax.
    pub boxes: Vec<[f64; 4]>,
    /// Why, each a fact decided exactly (else "uncut", which claims nothing):
    /// - "held by fixture": the band is within the jaws' grip, and the region's box within the
    ///   fixture's clearance of one of its pieces (no op of this setup may reach it);
    /// - "below every tool tip": the band's top is at or under the lowest tip of every posted
    ///   move of the setup (`below`), and the setup continues none: no tool body went into it;
    /// - "tool radius": at the band's own section height, no disk of radius `r` (the smallest
    ///   tool of the chain) inside the free region (the stock's box grown, less the part's
    ///   section) meets the region: no tool of that radius or more can reach it there (inside
    ///   corners, slots narrower than the tool);
    /// - "uncut".
    pub why: &'static str,
    /// For "tool radius": the radius.
    pub r: Option<f64>,
    /// For "below every tool tip": the lowest tip.
    pub below: Option<f64>,
}

/// A setup as `Cam::setup_view` shows it.
#[derive(Clone, Copy, Debug)]
pub struct SetupView<'a> {
    pub name: &'a str,
    pub stock: Stock,
    pub machine: &'a str,
    pub group: &'a str,
    pub at: Option<[f64; 3]>,
    pub clear: f64,
    pub retract: f64,
    /// What holds the stock (its bodies as the checker sees them; for a workholding library
    /// device, the table plane and the placement too), if the setup names a fixture.
    pub fixture: Option<&'a forge_cam::fixture::Fixture>,
    /// An indexed setup's rotary values and turn.
    pub index: Option<&'a IndexIn>,
}

pub struct Cam {
    /// Per placed setup on a machine forge-machine defines, what its machine check took
    /// (sim::MachineNote): the geometry, and what of the real machine it does not hold.
    pub machines: Vec<sim::MachineNote>,
    pub leftover: Vec<Leftover>,
    pub leftover_done: bool,
    pub ok: bool,
    pub errors: Vec<String>,
    /// The typed codes of `errors` that have one, by index (`NotPrism`, `BadTool`, ..): the text
    /// carries none.
    pub error_codes: Vec<(usize, String)>,
    pub warnings: Vec<String>,
    parts: Vec<PartIn>,
    tools: Vec<ToolUse>,
    /// The user's feeds and speeds given on each tool (`tool(.., vc: 300)`), under the op's.
    tool_asks: Vec<Ask>,
    /// Per setup, the stock as `hop_links` left it after the setup's last hopped op: its map, each
    /// op's moves swept into it (the map hops plan against, carried from op to op so a later op
    /// starts from what earlier ones cut, not only from the recorded voids). None until one ran,
    /// or after an op of the setup did not build.
    /// With each map its identity (`HOPPED`): the number of the call that made it.
    hop_maps: Vec<Option<(forge_cam::engage::HeightMap, u64)>>,
    setups: Vec<SetupIn>,
    pub ops: Vec<OpOut>,
    pub programs: Vec<ProgramOut>,
    lib: std::sync::Arc<Library>,
    jaws: Vec<forge_cam::fixture::SoftJaws>,
    /// The workholding library (kernel/forge-workholding): the built-in set, with the project's
    /// `cam/workholding/*.toml` beside the document on top.
    wh: std::sync::Arc<forge_workholding::Library>,
    /// The sketches the document's engrave and slot ops cut, by the part statement they are
    /// of (`frames_wanted`): such a part is loaded with its anchors and those sketches asked,
    /// so the ops' sketch frames come from that run. Empty for most documents.
    frames: BTreeMap<String, Vec<String>>,
    /// The project's own posts (`cam/posts/*.toml` beside the document), by file stem: the file
    /// (relative) and its text, read as data when a program names one (`forge_post::Dialect::user`).
    posts: BTreeMap<String, (String, String)>,
    /// Set on the prefetch pass only (`prefetch`): the 3D ops' generator calls recorded, not
    /// made; every op stops before its generation.
    prefetch: Option<Vec<Prefetch>>,
}

/// A 3D op's generator call, as the prefetch pass found it: the arguments `surfacing` or
/// `finish3d` takes (their memo keys are made of these and the setup's part, tool and stock
/// box, none of which an earlier op changes).
struct Prefetch {
    su: usize,
    kind: String,
    a: BTreeMap<String, V>,
    ti: usize,
    h: Heights,
    feed: (f64, f64),
}

/// The 3D generator kinds (`Cam::op`'s `surfacing` and `finish3d` arms).
const GEN3D: &[&str] = &[
    "parallel",
    "waterline",
    "zlevel",
    "steep_shallow",
    "spiral",
    "radial",
    "ramping",
    "flat",
    "scallop",
    "pencil",
    "rest",
];

impl PartIn {
    /// The part's answer to `frame SKETCH`: from its load's run where that was kept (and the
    /// query is one a kept run answers), else asked of its source anew. The same answer either
    /// way: the query runs the part with its anchors, as the load did, and answers from that
    /// run (debug builds ask anew as well and compare every word and number).
    fn frame_of(&self, sk: &str) -> forge_lang::query::Answer {
        let q = format!("frame {sk}");
        let ask = || forge_lang::query::ask(&self.src, Some(self.pdir.clone()), None, &q);
        match self
            .prepared
            .as_ref()
            .and_then(|p| forge_lang::query::ask_prepared(p, &q))
        {
            Some(a) => {
                debug_assert_eq!(format!("{a:?}"), format!("{:?}", ask()), "frame {sk}");
                a
            }
            None => ask(),
        }
    }

    /// `faces`' full text, made at the first call.
    fn faces_key(&self) -> &str {
        self.faces_text.get_or_init(|| format!("part {:?}", self.faces))
    }

    /// The section of the part at height z (forge_cam::section), from an earlier call with the
    /// same faces, z and mu (memo.rs): a function of these alone.
    fn section(&self, z: f64, mu: f64) -> Result<Region, forge_cam::section::SectionError> {
        let key = format!("section/1 {:?}", (self.faces_key(), z, mu));
        SECTIONS.get_or(key, || forge_cam::section::section(&self.faces, z, mu))
    }

    /// Its lowest plus its highest z: turning over about x maps z to h − z.
    fn h(&self) -> f64 {
        self.bbox.0[2] + self.bbox.1[2]
    }
}

/// Whether a posted feed F = q / 10^k is over the limit `max_feed` (mm/min), decided exactly: a
/// whole-number limit (< 2^53) times 10^k is an integer, compared with q in u128 (10^22 · 2^53
/// < 2^127), so F exactly at the limit passes; any other limit scaled in outward-rounded
/// arithmetic (its lower end), so a pass is never a rounding.
fn feed_over(q: i64, k: u32, inch: bool, max_feed: f64) -> bool {
    let k = k.min(22);
    if inch {
        // q · 10^-k inch/min = q · 254 / 10^(k+1) mm/min: over when q · 254 > max · 10^(k+1)
        if max_feed >= 0.0 && max_feed.fract() == 0.0 && max_feed < 9007199254740992.0 && k < 22 {
            return q > 0 && (q as u128) * 254 > (max_feed as u128) * 10u128.pow(k + 1);
        }
        // otherwise enclosed: over if it may be (q · 254 against max · 10^(k+1), each an interval)
        let iv = forge_cam_geom::ival::Ival::pt;
        let fq = iv(q as f64).mul(iv(254.0)).hi;
        let fmax = iv(max_feed).mul(iv(10f64.ipow(k as i32 + 1))).lo;
        return fq > fmax || fmax.is_nan();
    }
    if max_feed >= 0.0 && max_feed.fract() == 0.0 && max_feed < 9007199254740992.0 {
        return q > 0 && (q as u128) > (max_feed as u128) * 10u128.pow(k);
    }
    let fmax = forge_cam_geom::ival::Ival::pt(max_feed)
        .mul(forge_cam_geom::ival::Ival::pt(10f64.ipow(k as i32)))
        .lo;
    (q as f64) > fmax || fmax.is_nan()
}

/// The refusal for a hole that is not drilled along −z in this setup: one that points up opens
/// on the other side (a setup that holds the part that way up drills it); any other direction
/// needs a setup of its own.
fn not_down(hn: &str, dir: [f64; 3]) -> String {
    if dir[0] == 0.0 && dir[1] == 0.0 && dir[2] > 0.0 {
        format!(
            "the hole `{hn}` opens on the other side: it is drilled from the side it opens on, in a setup that holds the part that way up"
        )
    } else {
        format!("the hole `{hn}` is not drilled along −z: it needs its own setup")
    }
}

fn dist_pts(a: forge_cam_geom::region::P2, b: forge_cam_geom::region::P2) -> f64 {
    ((a.x - b.x).ipow(2) + (a.y - b.y).ipow(2)).sqrt()
}

fn num(v: &V) -> Option<f64> {
    if let V::Num(x) = v { Some(*x) } else { None }
}

/// Where a probe move's search ends: `over` past its contact along its direction from `from`.
fn probe_end(from: [f64; 3], to: [f64; 3], over: f64) -> [f64; 3] {
    let d = [to[0] - from[0], to[1] - from[1], to[2] - from[2]];
    let l = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
    if l > 0.0 {
        [
            to[0] + over * d[0] / l,
            to[1] + over * d[1] / l,
            to[2] + over * d[2] / l,
        ]
    } else {
        to
    }
}

/// A box turned by `t`: the box of its turned corners, grown by the turn's eps (more than the
/// turned box, never less).
fn turned_box(t: &forge_cam::pose::Turn, st: Stock) -> Stock {
    let mut lo = [f64::INFINITY; 3];
    let mut hi = [f64::NEG_INFINITY; 3];
    let mut reach = 0.0f64;
    for c in 0..8 {
        let p = [0, 1, 2].map(|k| if c >> k & 1 == 1 { st.max[k] } else { st.min[k] });
        reach = reach.max(p.iter().fold(0.0f64, |m, x| m.max(x.abs())));
        let q = t.apply(p);
        for k in 0..3 {
            lo[k] = lo[k].min(q[k]);
            hi[k] = hi[k].max(q[k]);
        }
    }
    let e = t.eps(3f64.sqrt() * reach);
    Stock {
        min: lo.map(|x| x - e),
        max: hi.map(|x| x + e),
    }
}

/// A workholding turned by `t` (an indexed setup): each piece's faces turned (exactly as the
/// part's are, mu grown by the turn's eps, near-axis directions snapped), so the check meets the
/// pieces where they are, not their boxes; its jaws' top the highest piece's.
fn turned_fixture(
    f: &forge_cam::fixture::Fixture,
    t: &forge_cam::pose::Turn,
) -> Result<forge_cam::fixture::Fixture, String> {
    let mut shaped: Vec<(String, Vec<Face>)> = vec![];
    let pieces = f
        .pieces
        .iter()
        .map(|(n, b)| (n.clone(), b.faces()))
        .chain(f.shaped.iter().cloned());
    for (n, fs) in pieces {
        let mut moved = forge_cam::pose::turn_faces(&fs, t).ok_or_else(|| {
            format!("fixture: `{n}` of `{}` is a body known by enclosures only, not turned onto an indexed setup's frame in this release", f.name)
        })?;
        forge_cam::pose::snap(&mut moved);
        shaped.push((n, moved));
    }
    let mut out = forge_cam::fixture::Fixture {
        name: f.name.clone(),
        pieces: vec![],
        shaped,
        jaw_top: f.jaw_top,
        axis: f.axis,
        clearance: f.clearance,
        table_z: None,
        enveloped: f.enveloped.clone(),
        placed: None,
    };
    let top = out
        .boxes()
        .iter()
        .map(|(_, _, hi)| hi[2])
        .fold(f64::NEG_INFINITY, f64::max);
    if top.is_finite() {
        out.jaw_top = top;
    }
    Ok(out)
}

/// The placement's shift, the work offset at the rotaries, the work offset at 0 (TRAORI's).
type Placed3 = ([f64; 3], [f64; 3], [f64; 3]);

/// An indexed setup's placement on the table and its work offset: the stock (as given, in the
/// part's frame) centred on the part mount, its lowest (or the workholding's base) on it, as
/// an unplaced setup is placed for the machine check; and the X, Y, Z (as G54 holds them: the
/// spindle's gauge point, the tool's length from H) that put the setup's origin under the
/// spindle at the rotary values.
fn index_place(
    d: &forge_machine::def::MachineDef,
    ix: &IndexIn,
    origin: [f64; 3],
) -> Result<Placed3, String> {
    use forge_machine::def::MountKind;
    use forge_machine::kin;
    let mut lo = ix.part_stock.min;
    let hi = ix.part_stock.max;
    if let Some(f) = &ix.part_fixture {
        match f.table_z {
            Some(z) => lo[2] = z,
            None => {
                for (_, a, _) in f.boxes() {
                    lo[2] = lo[2].min(a[2]);
                }
            }
        }
    }
    let shift = [-0.5 * (lo[0] + hi[0]), -0.5 * (lo[1] + hi[1]), -lo[2]];
    let o = ix.turn.inverse().apply(origin);
    let target = [o[0] + shift[0], o[1] + shift[1], o[2] + shift[2]];
    let mount = |k: MountKind| d.mounts.iter().find(|m| m.kind == k).map(|m| m.name.clone());
    let pm = mount(MountKind::Part).ok_or("no part mount")?;
    let tm = mount(MountKind::Tool).ok_or("no tool mount")?;
    let js: Vec<usize> = ["X", "Y", "Z"]
        .iter()
        .map(|l| d.joint_index(l).ok_or("indexing needs X, Y and Z"))
        .collect::<Result<_, _>>()?;
    // the X, Y, Z putting the gauge point on the target with the rotaries at `rot` (the indexed
    // values, or 0 as TRAORI's work offset is read)
    let offset = |rot: &[(String, f64)]| -> Result<[f64; 3], String> {
        let mut q: Vec<f64> = d.joints.iter().map(|j| j.home).collect();
        for (n, v) in rot {
            q[d.joint_index(n).ok_or("no such joint")?] = *v;
        }
        let tip = |q: &[f64]| kin::tip_in_part(d, q, &tm, &pm, 0.0).map(|t| t.0);
        let base = tip(&q).ok_or("no tool tip")?;
        let mut m = [[0.0; 3]; 3];
        for (c, &j) in js.iter().enumerate() {
            let mut q1 = q.clone();
            q1[j] += 1.0;
            let p = tip(&q1).ok_or("no tool tip")?;
            for r in 0..3 {
                m[r][c] = p[r] - base[r];
            }
        }
        let x = solve3x3(m, [target[0] - base[0], target[1] - base[1], target[2] - base[2]])
            .ok_or("the machine's X, Y and Z do not span space")?;
        Ok([0, 1, 2].map(|c| {
            let v = q[js[c]] + x[c];
            (v * 1e6).round() / 1e6
        }))
    };
    let at = offset(&ix.joints)?;
    let zero: Vec<(String, f64)> = ix.joints.iter().map(|(n, _)| (n.clone(), 0.0)).collect();
    let at_traori = offset(&zero)?;
    Ok((shift, at, at_traori))
}

/// The AROT blocks that turn the table's frame (the part's, on the table at home) into an
/// indexed setup's: the inverse of the part mount's rotation at the rotary values, one block
/// per rotary joint on the part's chain, last joint first, each about the frame's own axis
/// (PGsl 12.4: additive, about the geometry axis). Exact where every such joint turns about X, Y
/// or Z and the mount is square: checked against the turn, as the reader composes them. Else
/// why not (a head's rotary, an inclined axis).
fn frame_rots(
    d: &forge_machine::def::MachineDef,
    part_mount: &str,
    joints: &[(String, f64)],
    turn: &forge_cam::pose::Turn,
) -> Result<Vec<(char, f64)>, String> {
    use forge_machine::def::JointType;
    let m = d.mount(part_mount).ok_or("no part mount")?;
    if m.dir != [0.0, 0.0, 1.0] || m.xdir != [1.0, 0.0, 0.0] {
        return Err(format!("`{}`'s part mount is not square to its base", d.name));
    }
    let chain = d.chain(&m.link).unwrap_or_default();
    for (n, _) in joints {
        let j = d.joint_index(n).ok_or("no such joint")?;
        if !chain.contains(&j) {
            return Err(format!(
                "`{}`'s {n} turns the head, not the table: TRAORI's frames are posted for a table's rotaries",
                d.name
            ));
        }
    }
    let mut out = vec![];
    for &j in chain.iter().rev() {
        let jt = &d.joints[j];
        if jt.ty != JointType::Rotary {
            continue;
        }
        let v = joints.iter().find(|(n, _)| *n == jt.name).map_or(0.0, |x| x.1);
        let k = (0..3)
            .find(|&k| jt.axis[k].abs() == 1.0 && (0..3).all(|i| i == k || jt.axis[i] == 0.0))
            .ok_or_else(|| format!("`{}`'s {} is not about X, Y or Z", d.name, jt.name))?;
        let a = -jt.axis[k] * v;
        if a != 0.0 {
            out.push((['X', 'Y', 'Z'][k], if a == 0.0 { 0.0 } else { a }));
        }
    }
    // the frame as the reader composes it (each AROT on the right), against the turn's inverse
    let rot = |ax: char, deg: f64| -> [[f64; 3]; 3] {
        let (s, c) = forge_machine::kin::sin_cos_deg(deg);
        match ax {
            'X' => [[1.0, 0.0, 0.0], [0.0, c, -s], [0.0, s, c]],
            'Y' => [[c, 0.0, s], [0.0, 1.0, 0.0], [-s, 0.0, c]],
            _ => [[c, -s, 0.0], [s, c, 0.0], [0.0, 0.0, 1.0]],
        }
    };
    let mut f = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
    for (ax, deg) in &out {
        let r = rot(*ax, *deg);
        let mut g = [[0.0; 3]; 3];
        for i in 0..3 {
            for j in 0..3 {
                g[i][j] = (0..3).map(|k| f[i][k] * r[k][j]).sum();
            }
        }
        f = g;
    }
    let inv = turn.inverse();
    let off = (0..3)
        .flat_map(|i| (0..3).map(move |j| (i, j)))
        .map(|(i, j)| (f[i][j] - inv.m[i][j]).abs())
        .fold(0.0f64, f64::max);
    if off > 1e-12 {
        return Err(format!(
            "the AROT frame of `{}`'s rotaries is {off:e} off the setup's turn",
            d.name
        ));
    }
    Ok(out)
}

fn solve3x3(m: [[f64; 3]; 3], b: [f64; 3]) -> Option<[f64; 3]> {
    let det = |m: [[f64; 3]; 3]| {
        m[0][0] * (m[1][1] * m[2][2] - m[1][2] * m[2][1]) - m[0][1] * (m[1][0] * m[2][2] - m[1][2] * m[2][0])
            + m[0][2] * (m[1][0] * m[2][1] - m[1][1] * m[2][0])
    };
    let dd = det(m);
    if dd.abs() < 1e-12 {
        return None;
    }
    let mut x = [0.0; 3];
    for (k, xk) in x.iter_mut().enumerate() {
        let mut mk = m;
        for r in 0..3 {
            mk[r][k] = b[r];
        }
        *xk = det(mk) / dd;
    }
    Some(x)
}

/// Rotary values in words: "B 30° · C 90°".
pub(crate) fn rotary_words(js: &[(String, f64)]) -> String {
    js.iter()
        .map(|(n, v)| format!("{n} {}°", mm(*v)))
        .collect::<Vec<_>>()
        .join(" · ")
}

fn tuple3(v: &V) -> Option<[f64; 3]> {
    match v {
        V::Tuple(t) if t.len() == 3 => Some([num(&t[0])?, num(&t[1])?, num(&t[2])?]),
        _ => None,
    }
}

impl Cam {
    /// A model reference of part i (`base.end`, `plate.start`) as a height: forge-lang evaluates
    /// it on the finished part (`Options::asks`); it must be a horizontal plane (a face facing
    /// ±z, or a plane).
    fn model_height(&self, i: usize, text: &str) -> Result<V, String> {
        let p = &self.parts[i];
        let opts = forge_lang::Options {
            dir: Some(p.pdir.clone()),
            asks: vec![text.to_string()],
            ..Default::default()
        };
        let (run, _) = forge_lang::run(&p.src, opts, Default::default());
        let frame = match run.asked.first().map(|(_, a)| a) {
            Some(forge_lang::anchors::Asked::Plane(f)) => *f,
            Some(forge_lang::anchors::Asked::Faces(_, Some(f))) => *f,
            Some(forge_lang::anchors::Asked::Faces(_, None)) => {
                return Err(format!(
                    "`{text}` is not a plane: a height is a horizontal face's"
                ));
            }
            _ => return Err(format!("`{text}` is not in the part")),
        };
        let n = frame.z().get();
        if !(n.x == 0.0 && n.y == 0.0 && n.z.abs() == 1.0) {
            return Err(format!(
                "`{text}` is not horizontal: a height is a face facing up or down"
            ));
        }
        Ok(V::Height {
            part: i,
            z: frame.origin.z,
            off: 0.0,
        })
    }

    /// G8 for an op with tool ti in a setup with this vise (its name and record): a vise holds the part by friction at both jaws,
    /// 2 μ F (F its clamp force, the record's), against the peak tangential cutting force at the
    /// op's resolved cut, Fc = 2 M / D (M the torque, D the tool's diameter), with a safety factor:
    /// held when 2 μ F ≥ SF · Fc. μ = 0.1 (dry steel on aluminium or steel is 0.2 or more: half of
    /// it, so a smooth or oily jaw is covered) and SF = 2. What is not known (no clamp force in
    /// the record, no resolved torque) is "not checked", never passed. None: no vise.
    fn holding(
        &self,
        vise: Option<&(String, Option<forge_workholding::Record>)>,
        ti: usize,
        rs: Option<&resolve::Resolved>,
    ) -> Result<Option<Holding>, String> {
        const MU: f64 = 0.1;
        const SF: f64 = 2.0;
        let Some((name, rec)) = vise else {
            return Ok(None);
        };
        let Some(clamp) = rec.as_ref().and_then(|r| r.vals.get("clamp_force").copied()) else {
            return Ok(Some((
                format!("not checked: `{name}` states no clamp force (add `clamp_force` in N to its record)"),
                None,
            )));
        };
        let d = self.tools[ti].tool.dc;
        let Some(m) = rs.map(|r| r.feeds.torque).filter(|m| m.is_finite() && *m >= 0.0) else {
            return Ok(Some(("not checked: the cut's torque is not known".into(), None)));
        };
        if d.is_nan() || d <= 0.0 {
            return Ok(Some((
                "not checked: the tool's diameter is not known".into(),
                None,
            )));
        }
        let fc = 2.0 * m / (d / 1000.0);
        let hold = 2.0 * MU * clamp;
        let words = format!(
            "{} N at the jaws (2 × μ {MU} × {} N clamp) against {} N cutting force × {SF}",
            mm(hold),
            mm(clamp),
            mm(fc)
        );
        if hold >= SF * fc {
            return Ok(Some((format!("held: {words}"), None)));
        }
        Ok(Some((
            format!("not held: {words}"),
            Some((
                format!(
                    "the part is not held: the vise holds {} N by friction (2 × μ {MU} × its {} N clamp) and the cut pushes {} N; with a safety factor of {SF} it needs {} N",
                    mm(hold),
                    mm(clamp),
                    mm(fc),
                    mm(SF * fc)
                ),
                "lower the cut (`ap`, `ae`, `fz` or `max_torque:`), or hold the part harder (a vise with more clamp force, soft jaws or a fixture)".into(),
            )),
        )))
    }

    /// A chain of part i's edges as a contour's loop: `text` is the part's own expression for
    /// them (`edges(of: boss)`, a `'` standing for a `"`), asked on the finished part, or the
    /// edges' handles (`@e1f2 @e3a4`, as picked in the viewport or listed by `query`). They must
    /// be lines and arcs of circles in one horizontal plane, joined end to end into one closed
    /// loop; it is turned counter-clockwise.
    fn model_chain(&self, i: usize, text: &str) -> Result<V, String> {
        let p = &self.parts[i];
        if p.turn_of.is_some() || p.pose_of.is_some() || p.tilt_of.is_some() {
            return Err("chain(..): of the part as modelled, not turned over".into());
        }
        let (lp, z, _) = chain_of(&p.src, &p.pdir, text)?;
        Ok(V::Chain {
            part: i,
            z,
            region: Region { loops: vec![lp] },
        })
    }

    /// A bar, tube or modelled stock for part i: its box and its section (a prism along z),
    /// shown to hold the part: in each band between the part's flat faces, the part's section
    /// less the stock's is empty (exact booleans), and the part's heights are within the
    /// stock's. A part that is not 2.5D there is refused (its section is not known).
    fn shaped_stock(&self, i: usize, spec: &StockSpec, dir: &Path) -> Result<(Stock, Region), String> {
        use forge_cam_geom::boolean::{Op, boolean};
        let p = &self.parts[i];
        let (plo, phi) = p.bbox;
        // the part's sections, one per band between its flat faces' heights
        let mut zs = vec![plo[2], phi[2]];
        for f in &p.faces {
            if let Some(forge_cam_geom::slab::Prism::Flat { z, .. }) = &f.prism
                && *z > plo[2]
                && *z < phi[2]
            {
                zs.push(*z);
            }
        }
        zs.sort_by(|a, b| a.partial_cmp(b).unwrap());
        // heights within 1e-6 are one (the box's ends are its faces' padded by their mu)
        zs.dedup_by(|b, a| (*b - *a).abs() <= 1e-6);
        let mut secs = vec![];
        for w in zs.windows(2) {
            let zm = 0.5 * (w[0] + w[1]);
            let sec = p
                .section(zm, 1e-5)
                .map_err(|e| e.refusal(&format!("A shaped stock needs a 2.5D part: at z = {} mm", mm(zm))))?;
            secs.push((zm, sec));
        }
        let (st, outline) = match spec {
            StockSpec::Round {
                d,
                id,
                radial,
                above,
                below,
            } => {
                let c = p2(0.5 * (plo[0] + phi[0]), 0.5 * (plo[1] + phi[1]));
                let r = match d {
                    Some(d) => 0.5 * d,
                    None => {
                        // the part's farthest reach from the centre (an arc by its circle)
                        let mut m: f64 = 0.0;
                        for (_, sec) in &secs {
                            for l in &sec.loops {
                                for sg in &l.segs {
                                    let dist = |q: forge_cam_geom::region::P2| {
                                        ((q.x - c.x).ipow(2) + (q.y - c.y).ipow(2)).sqrt()
                                    };
                                    m = m.max(match *sg {
                                        Seg::Line { a, b } => dist(a).max(dist(b)),
                                        Seg::Arc { a, c: cc, .. } => dist(cc) + dist_pts(a, cc),
                                    });
                                }
                            }
                        }
                        m + radial
                    }
                };
                let mut outline = forge_cam::stock::disk(c, r);
                if let Some(id) = id {
                    let ri = 0.5 * id;
                    if ri >= r {
                        return Err(format!(
                            "tube: the bore (id {id}) is not inside the tube (d {})",
                            2.0 * r
                        ));
                    }
                    outline
                        .loops
                        .push(forge_cam::stock::disk(c, ri).reversed().loops.remove(0));
                }
                let st = Stock {
                    min: [c.x - r, c.y - r, plo[2] - below],
                    max: [c.x + r, c.y + r, phi[2] + above],
                };
                (st, outline)
            }
            StockSpec::Solid(file) => {
                let path = dir.join(file);
                let src =
                    forge_dirs::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
                let (run, _) = forge_lang::run(
                    &src,
                    forge_lang::Options {
                        dir: path.parent().map(Path::to_path_buf),
                        ..Default::default()
                    },
                    Default::default(),
                );
                if !run.ok() {
                    return Err(format!(
                        "the stock `{file}` does not build: {:?}",
                        run.errors.first()
                    ));
                }
                let body = run.body.ok_or("the stock has no body")?;
                let faces = forge_cam::lower::lower(&body)
                    .map_err(|e| e.refusal(&format!("The stock `{file}` cannot be used")))?;
                let mut lo = [f64::INFINITY; 3];
                let mut hi = [f64::NEG_INFINITY; 3];
                for fc in &faces {
                    for k in 0..3 {
                        lo[k] = lo[k].min(fc.bbox[k].lo + fc.mu);
                        hi[k] = hi[k].max(fc.bbox[k].hi - fc.mu);
                    }
                }
                // a prism along z: walls over its whole height, flat faces only at its ends
                let mu = 1e-6 * (1.0 + hi[2].abs().max(lo[2].abs()));
                for fc in &faces {
                    let ok = match &fc.prism {
                        Some(forge_cam_geom::slab::Prism::Wall { z0, z1, .. }) => {
                            *z0 <= lo[2] + mu && *z1 >= hi[2] - mu
                        }
                        Some(forge_cam_geom::slab::Prism::Flat { z, .. }) => {
                            (z - lo[2]).abs() <= mu || (z - hi[2]).abs() <= mu
                        }
                        None => false,
                    };
                    if !ok {
                        return Err(format!(
                            "the stock `{file}` is not a prism along z (face {}): its section must not change with height",
                            fc.id
                        ));
                    }
                }
                let zm = 0.5 * (lo[2] + hi[2]);
                let outline = forge_cam::section::section(&faces, zm, 1e-5)
                    .map_err(|e| e.refusal(&format!("The stock `{file}` cannot be used: its section")))?;
                (Stock { min: lo, max: hi }, outline)
            }
            _ => unreachable!("shaped_stock takes a round or modelled stock"),
        };
        // (flush within 1e-6: the boxes are the faces' padded by their mu)
        if plo[2] < st.min[2] - 1e-6 || phi[2] > st.max[2] + 1e-6 {
            return Err(format!(
                "stock: the part (z {} to {}) is not within the stock's heights ({} to {})",
                plo[2], phi[2], st.min[2], st.max[2]
            ));
        }
        for (zm, sec) in &secs {
            let out = boolean(sec, &outline, Op::Diff).map_err(|e| format!("{e:?}"))?;
            if !out.is_empty() {
                // where, by its vertices (a hint for the fix)
                let mut b = [f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY];
                for l in &forge_cam_geom::boolean::region_of(&out).loops {
                    for sg in &l.segs {
                        let q = sg.start();
                        b = [b[0].min(q.x), b[1].min(q.y), b[2].max(q.x), b[3].max(q.y)];
                    }
                }
                return Err(format!(
                    "stock: the part is outside the stock at z = {zm} (x {:.3} to {:.3}, y {:.3} to {:.3})",
                    b[0], b[2], b[1], b[3]
                ));
            }
        }
        Ok((st, outline))
    }

    /// An op's arguments with each model height (`from:`, `to:`) read in setup su's frame.
    fn heights_in(&self, su: usize, a: &BTreeMap<String, V>) -> Result<BTreeMap<String, V>, String> {
        let sp = self.setups[su].part;
        let mut out = a.clone();
        for (k, v) in out.iter_mut() {
            if let V::Height { part, z, off } = *v {
                if k != "from" && k != "to" {
                    return Err(format!("`{k}` takes a number, not a model height"));
                }
                let zs = if sp == part {
                    z
                } else if self.parts[sp].turn_of == Some(part) {
                    self.parts[part].h() - z
                } else if let Some((o, r)) = self.parts[sp].pose_of
                    && o == part
                {
                    // a horizontal face of the part: horizontal here when the pose keeps z or
                    // reverses it
                    match r[2] {
                        [0, 0, 1] => z,
                        [0, 0, -1] => -z,
                        _ => {
                            return Err(format!(
                                "`{k}`: that face of the part is not horizontal in this setup (posed with up:): give the height as a number"
                            ));
                        }
                    }
                } else if self.parts[sp].tilt_of.is_some_and(|(o, _)| o == part) {
                    return Err(format!(
                        "`{k}`: that face of the part is not horizontal in this setup (indexed with up:): give the height as a number in the setup's frame"
                    ));
                } else {
                    return Err(format!("`{k}`: a height of another part than the setup's"));
                };
                *v = V::Num(zs + off);
            } else if let V::Chain { part, z, region } = v {
                if k != "chain" {
                    return Err(format!("`{k}` does not take a chain"));
                }
                if sp == *part {
                } else if self.parts[sp].turn_of == Some(*part) {
                    // turned over about x: y and z change sign (z from the top), and so the
                    // loop's turning: reversed, it is counter-clockwise again
                    let h = self.parts[*part].h();
                    let fl = |q: P2| p2(q.x, -q.y);
                    let flipped = Loop {
                        segs: region.loops[0]
                            .segs
                            .iter()
                            .map(|sg| match *sg {
                                Seg::Line { a, b } => Seg::Line { a: fl(a), b: fl(b) },
                                Seg::Arc { a, b, c, ccw } => Seg::Arc {
                                    a: fl(a),
                                    b: fl(b),
                                    c: fl(c),
                                    ccw: !ccw,
                                },
                            })
                            .collect(),
                    };
                    *region = Region {
                        loops: vec![flipped.reversed()],
                    };
                    *z = h - *z;
                    *part = sp;
                } else if let Some((o, r)) = self.parts[sp].pose_of
                    && o == *part
                    && (r[2] == [0, 0, 1] || r[2] == [0, 0, -1])
                {
                    *region = forge_cam::pose::map_region(&r, region);
                    *z *= r[2][2] as f64;
                    *part = sp;
                } else if self.parts[sp].pose_of.is_some_and(|(o, _)| o == *part)
                    || self.parts[sp].tilt_of.is_some_and(|(o, _)| o == *part)
                {
                    return Err(format!(
                        "`{k}`: the chain is not horizontal in this setup (posed with up:)"
                    ));
                } else {
                    return Err(format!("`{k}`: a chain of another part than the setup's"));
                }
            }
        }
        Ok(out)
    }

    /// Whether setup su holds part p: p itself, or p turned over (a hole of p is then read from
    /// the turned part, which carries p's holes in its frame).
    fn holds(&self, su: usize, p: usize) -> bool {
        let sp = self.setups[su].part;
        sp == p
            || self.parts[sp].turn_of == Some(p)
            || self.parts[sp].pose_of.is_some_and(|x| x.0 == p)
            || self.parts[sp].tilt_of.is_some_and(|x| x.0 == p)
    }

    /// The part turned over about x, made once.
    fn turned_part(&mut self, i: usize) -> Result<usize, String> {
        if let Some(k) = self.parts.iter().position(|p| p.turn_of == Some(i)) {
            return Ok(k);
        }
        let p = &self.parts[i];
        let h = p.h();
        let faces =
            forge_cam::lower::turned(&p.faces, h).map_err(|e| format!("turning the part over: {e:?}"))?;
        let (lo, hi) = p.bbox;
        let turned = PartIn {
            src: p.src.clone(),
            pdir: p.pdir.clone(),
            hold: None,
            turn_of: Some(i),
            pose_of: None,
            tilt_of: None,
            file: p.file.clone(),
            faces,
            faces_text: std::sync::OnceLock::new(),
            // the holes in the turned frame, (x, y, z) -> (x, -y, h - z), their direction
            // turned too: one drilled from below is now drilled from above, and one from
            // above is refused here as before (a hole is drilled from the side it opens on)
            holes: p
                .holes
                .iter()
                .map(|hl| {
                    let mut t = hl.clone();
                    t.places = hl.places.iter().map(|q| [q[0], -q[1], h - q[2]]).collect();
                    t.dir = [hl.dir[0], -hl.dir[1], -hl.dir[2]];
                    t
                })
                .collect(),
            bbox: ([lo[0], -hi[1], h - hi[2]], [hi[0], -lo[1], h - lo[2]]),
            group: p.group.clone(),
            material: p.material.clone(),
            family: p.family.clone(),
            hardness: p.hardness,
            material_note: p.material_note.clone(),
            stock: p.stock.clone(),
            prepared: None,
        };
        self.parts.push(turned);
        Ok(self.parts.len() - 1)
    }

    /// The part as modelled that part i is a view of (i itself, or the part turned or posed).
    fn original(&self, i: usize) -> usize {
        let p = &self.parts[i];
        p.turn_of
            .or(p.pose_of.map(|x| x.0))
            .or(p.tilt_of.map(|x| x.0))
            .unwrap_or(i)
    }

    /// Part i posed by the quarter turn `r` (a side-face setup's view of it), made once: its
    /// body moved rigidly (each coordinate one of the part's, negated or not: exact) and lowered
    /// again, its holes and box moved with it.
    fn posed_part(&mut self, i: usize, r: forge_cam::pose::Rot) -> Result<usize, String> {
        use forge_cam::pose;
        if r == pose::IDENTITY {
            return Ok(i);
        }
        if let Some(k) = self.parts.iter().position(|p| p.pose_of == Some((i, r))) {
            return Ok(k);
        }
        let p = &self.parts[i];
        if p.src.is_empty() {
            return Err(format!(
                "setup(.., up:): `{}` is not a modelled part, so it cannot be posed",
                p.file
            ));
        }
        let (run, _) = forge_lang::run(
            &p.src,
            forge_lang::Options {
                dir: Some(p.pdir.clone()),
                ..Default::default()
            },
            Default::default(),
        );
        let body = run.body.ok_or("setup(.., up:): the part did not build")?;
        let col = |j: usize| forge_math::Vec3::new(r[0][j] as f64, r[1][j] as f64, r[2][j] as f64);
        // the frame whose axes are where the part's x, y and z go: point_to_world is the rotation
        let frame = forge_math::Frame::from_axes(forge_math::Point3::ORIGIN, col(0), col(1), col(2))
            .ok_or("setup(.., up:): not a rotation")?;
        let moved = forge_asm::check::rigid_copy(&body, &frame);
        let faces = match forge_cam::lower::lower(&moved) {
            Ok(f) => f,
            Err(e) => forge_cam::lower3d::lower_surfacing(&moved)
                .map(|x| x.0)
                .map_err(|_| e.refusal("The part posed for this setup cannot be machined yet"))?,
        };
        let mut lo = [f64::INFINITY; 3];
        let mut hi = [f64::NEG_INFINITY; 3];
        for fc in &faces {
            for k in 0..3 {
                lo[k] = lo[k].min(fc.bbox[k].lo + fc.mu);
                hi[k] = hi[k].max(fc.bbox[k].hi - fc.mu);
            }
        }
        let posed = PartIn {
            src: p.src.clone(),
            pdir: p.pdir.clone(),
            hold: None,
            turn_of: None,
            pose_of: Some((i, r)),
            tilt_of: None,
            file: p.file.clone(),
            faces,
            faces_text: std::sync::OnceLock::new(),
            // the holes moved with the part, their direction too: a hole that opens on the face
            // turned up is drilled from above here
            holes: p
                .holes
                .iter()
                .map(|hl| {
                    let mut t = hl.clone();
                    t.places = hl.places.iter().map(|q| pose::apply(&r, *q)).collect();
                    t.dir = pose::apply(&r, hl.dir);
                    t
                })
                .collect(),
            bbox: (lo, hi),
            group: p.group.clone(),
            material: p.material.clone(),
            family: p.family.clone(),
            hardness: p.hardness,
            material_note: p.material_note.clone(),
            stock: p.stock.clone(),
            prepared: None,
        };
        self.parts.push(posed);
        Ok(self.parts.len() - 1)
    }

    /// An indexed setup's rotary values on machine `d` for part `part` (`up:` a direction, an
    /// axis word or a face's normal, in the part's frame; `rotary:` one of the solutions), and
    /// the part's turn into the setup's frame: the machine's X, Y and Z at those values (so the
    /// program's words are the machine's own, with no rotation in the post). The stock, the
    /// workholding and the placement are filled in by the setup.
    fn index_setup(
        &self,
        d: &forge_machine::def::MachineDef,
        part: usize,
        a: &BTreeMap<String, V>,
    ) -> Result<IndexIn, String> {
        use forge_machine::def::MountKind;
        use forge_machine::{kin, orient};
        if self.parts[part].src.is_empty() {
            return Err(format!(
                "setup(.., up:): `{}` is not a modelled part, so it cannot be indexed",
                self.parts[part].file
            ));
        }
        if self.parts[part].turn_of.is_some() || self.parts[part].pose_of.is_some() {
            return Err("setup(.., up:): index the part as modelled".into());
        }
        if let Some(v) = a.get("spin")
            && num(v) != Some(0.0)
        {
            return Err(format!(
                "spin: on an indexed setup the rotaries set the turn about up: (the setup's x is `{}`'s X once indexed): drop spin:, or choose another of the machine's solutions with rotary: (..)",
                d.name
            ));
        }
        let up: [f64; 3] = match a.get("up") {
            None => [0.0, 0.0, 1.0],
            Some(V::Str(w)) => forge_cam::pose::axis(w)
                .ok_or_else(|| {
                    format!("up: \"{w}\": an axis word (\"+x\", .., \"-z\") or a direction (x, y, z)")
                })?
                .map(|c| c as f64),
            // a hole's axis: the direction it opens toward (the drill comes down it)
            Some(V::Holes(p, n)) if *p == part => {
                let h = self.parts[part]
                    .holes
                    .iter()
                    .find(|h| &h.name == n)
                    .ok_or_else(|| format!("up: the part has no hole `{n}`"))?;
                let l = (h.dir[0] * h.dir[0] + h.dir[1] * h.dir[1] + h.dir[2] * h.dir[2]).sqrt();
                [-h.dir[0] / l, -h.dir[1] / l, -h.dir[2] / l]
            }
            Some(V::Holes(..)) => return Err("up: a hole of the setup's part".into()),
            Some(v) => {
                let t = tuple3(v).ok_or("up: an axis word (\"+x\", .., \"-z\"), a direction (x, y, z) in the part's frame, or a hole of the part (its axis)")?;
                let l = (t[0] * t[0] + t[1] * t[1] + t[2] * t[2]).sqrt();
                if l.is_nan() || l <= 1e-9 {
                    return Err("up: (0, 0, 0) has no direction".into());
                }
                [t[0] / l, t[1] / l, t[2] / l]
            }
        };
        let mount = |k: MountKind| d.mounts.iter().find(|m| m.kind == k).map(|m| m.name.clone());
        let pm = mount(MountKind::Part).ok_or_else(|| format!("`{}` has no part mount", d.name))?;
        let tm = mount(MountKind::Tool).ok_or_else(|| format!("`{}` has no tool mount", d.name))?;
        // a plane whose z is up
        let x0 = if up[0].abs() < 0.9 {
            [1.0, 0.0, 0.0]
        } else {
            [0.0, 1.0, 0.0]
        };
        let dt = up[0] * x0[0] + up[1] * x0[1] + up[2] * x0[2];
        let x = [x0[0] - dt * up[0], x0[1] - dt * up[1], x0[2] - dt * up[2]];
        let lx = (x[0] * x[0] + x[1] * x[1] + x[2] * x[2]).sqrt();
        let x = [x[0] / lx, x[1] / lx, x[2] / lx];
        let y = kin::cross(up, x);
        let plane = [[x[0], y[0], up[0]], [x[1], y[1], up[1]], [x[2], y[2], up[2]]];
        let upw = format!("({}, {}, {})", mm(up[0]), mm(up[1]), mm(up[2]));
        let o = orient::solve(d, &pm, &tm, &plane).map_err(|e| match e {
            orient::OrientError::OutOfRange(c) => format!(
                "up: {upw} needs {}: outside `{}`'s travel ({}). Choose a face the machine can turn up, or another machine",
                c.iter()
                    .map(|(js, _)| rotary_words(js))
                    .collect::<Vec<_>>()
                    .join(" or "),
                d.name,
                d.joints
                    .iter()
                    .filter(|j| j.ty == forge_machine::def::JointType::Rotary && !j.cyclic)
                    .filter_map(|j| j.range.map(|r| format!("{} {}° to {}°", j.name, mm(r[0]), mm(r[1]))))
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
            orient::OrientError::Unreachable(w) => format!(
                "up: {upw}: no rotary values of `{}` turn it up the spindle ({w})",
                d.name
            ),
            e => format!("up: {upw}: {e}"),
        })?;
        let round = |js: &[(String, f64)]| -> Vec<(String, f64)> {
            js.iter()
                .map(|(n, v)| {
                    let r = (v * 1000.0).round() / 1000.0;
                    (n.clone(), if r == 0.0 { 0.0 } else { r })
                })
                .collect()
        };
        // the same pose a whole turn round on a cyclic joint is one solution (the least turned)
        let key = |js: &[(String, f64)]| -> Vec<i64> {
            js.iter()
                .map(|(n, v)| {
                    let cyc = d.joint_index(n).is_some_and(|j| d.joints[j].cyclic);
                    let v = if cyc { v.rem_euclid(360.0) } else { *v };
                    (v * 1000.0).round() as i64
                })
                .collect()
        };
        let mut sols: Vec<Vec<(String, f64)>> = vec![round(&o.chosen.joints)];
        let mut alts: Vec<Vec<(String, f64)>> = o.alternatives.iter().map(|p| round(&p.joints)).collect();
        alts.sort_by(|a, b| {
            let t = |v: &Vec<(String, f64)>| v.iter().map(|x| x.1.abs()).sum::<f64>();
            t(a).total_cmp(&t(b))
        });
        for r in alts {
            if !sols.iter().any(|s| key(s) == key(&r)) {
                sols.push(r);
            }
        }
        let joints = match a.get("rotary") {
            None => sols[0].clone(),
            Some(v) => {
                let want: Vec<f64> = match v {
                    V::Tuple(xs) => xs.iter().map(num).collect::<Option<_>>(),
                    v => num(v).map(|x| vec![x]),
                }
                .ok_or("rotary: the rotary joints' values in degrees, in the machine's order")?;
                let names: Vec<&str> = sols[0].iter().map(|(n, _)| n.as_str()).collect();
                let hit = sols.iter().find(|s| {
                    s.len() == want.len() && s.iter().zip(&want).all(|((_, a), b)| (a - b).abs() <= 5e-4)
                });
                match hit {
                    Some(s) => s.clone(),
                    None => {
                        return Err(format!(
                            "rotary: ({}) for {} does not turn up {upw} up the spindle on `{}`. Its solutions: {} (SetArg rotary: ({}))",
                            want.iter().map(|x| mm(*x)).collect::<Vec<_>>().join(", "),
                            names.join(", "),
                            d.name,
                            sols.iter()
                                .map(|s| rotary_words(s))
                                .collect::<Vec<_>>()
                                .join("; "),
                            sols[0].iter().map(|(_, v)| mm(*v)).collect::<Vec<_>>().join(", ")
                        ));
                    }
                }
            }
        };
        let alternatives: Vec<Vec<(String, f64)>> = sols.into_iter().filter(|s| *s != joints).collect();
        let mut q: Vec<f64> = d.joints.iter().map(|j| j.home).collect();
        for (n, v) in &joints {
            q[d.joint_index(n).ok_or("a rotary joint the record lacks")?] = *v;
        }
        let pf = kin::part_frame(d, &kin::pose(d, &q), &pm).ok_or("no part frame")?;
        let turn = forge_cam::pose::Turn { m: pf.r };
        if !turn.is_rotation() {
            return Err("the machine's part frame at those values is not a rotation".into());
        }
        // the program's X, Y and Z: the tool's motion over the part per unit of each joint, in
        // the setup's frame, must be the setup's x, y and z
        let tip = |q: &[f64]| kin::tip_in_part(d, q, &tm, &pm, 0.0).map(|t| t.0);
        let t0 = tip(&q).ok_or("no tool tip in the part's frame")?;
        for (k, l) in ["X", "Y", "Z"].iter().enumerate() {
            let j = d
                .joint_index(l)
                .ok_or_else(|| format!("`{}` has no {l} axis: indexing needs X, Y and Z", d.name))?;
            let mut q1 = q.clone();
            q1[j] += 1.0;
            let t1 = tip(&q1).ok_or("no tool tip")?;
            let dv = turn.apply([t1[0] - t0[0], t1[1] - t0[1], t1[2] - t0[2]]);
            let mut e = [0.0; 3];
            e[k] = 1.0;
            if (0..3).any(|i| (dv[i] - e[i]).abs() > 1e-9) {
                return Err(format!(
                    "`{}`: its {l} does not run along the indexed frame's {} (a head whose linear axes turn with it): not indexed in this release",
                    d.name,
                    l.to_lowercase()
                ));
            }
        }
        let arot = frame_rots(d, &pm, &joints, &turn);
        Ok(IndexIn {
            joints,
            alternatives,
            turn,
            part_stock: Stock {
                min: [0.0; 3],
                max: [0.0; 3],
            },
            part_fixture: None,
            shift: [0.0; 3],
            arot,
            at_traori: [0.0; 3],
        })
    }

    /// Part i tilted by `t` (an indexed setup's frame), made once: lowered from the part moved
    /// in floating point, its faces' mu grown by the turn's eps.
    fn tilted_part(&mut self, i: usize, t: forge_cam::pose::Turn) -> Result<usize, String> {
        if t == forge_cam::pose::Turn::of(&forge_cam::pose::IDENTITY) {
            return Ok(i);
        }
        if let Some(k) = self.parts.iter().position(|p| p.tilt_of == Some((i, t))) {
            return Ok(k);
        }
        let p = &self.parts[i];
        let (run, _) = forge_lang::run(
            &p.src,
            forge_lang::Options {
                dir: Some(p.pdir.clone()),
                ..Default::default()
            },
            Default::default(),
        );
        let body = run.body.ok_or("setup(.., up:): the part did not build")?;
        let col = |j: usize| forge_math::Vec3::new(t.m[0][j], t.m[1][j], t.m[2][j]);
        let frame = forge_math::Frame::from_axes(forge_math::Point3::ORIGIN, col(0), col(1), col(2))
            .ok_or("setup(.., up:): the indexed frame is not a rotation")?;
        let moved = forge_asm::check::rigid_copy(&body, &frame);
        let mut faces = match forge_cam::lower::lower(&moved) {
            Ok(f) => f,
            Err(e) => forge_cam::lower3d::lower_surfacing(&moved)
                .map(|x| x.0)
                .map_err(|_| e.refusal("The part tilted for this setup cannot be machined yet"))?,
        };
        forge_cam::pose::grow(&mut faces, &t);
        forge_cam::pose::snap(&mut faces);
        let mut lo = [f64::INFINITY; 3];
        let mut hi = [f64::NEG_INFINITY; 3];
        for fc in &faces {
            for k in 0..3 {
                lo[k] = lo[k].min(fc.bbox[k].lo + fc.mu);
                hi[k] = hi[k].max(fc.bbox[k].hi - fc.mu);
            }
        }
        // a direction's component within rounding of 0 (or of ±1) is taken as exact, so a hole
        // turned up the spindle reads as drilled from above
        let snap = |v: [f64; 3]| {
            v.map(|x| {
                if x.abs() < 1e-12 {
                    0.0
                } else if (x.abs() - 1.0).abs() < 1e-12 {
                    x.signum()
                } else {
                    x
                }
            })
        };
        let posed = PartIn {
            src: p.src.clone(),
            pdir: p.pdir.clone(),
            hold: None,
            turn_of: None,
            pose_of: None,
            tilt_of: Some((i, t)),
            file: p.file.clone(),
            faces,
            faces_text: std::sync::OnceLock::new(),
            holes: p
                .holes
                .iter()
                .map(|hl| {
                    let mut h = hl.clone();
                    h.places = hl.places.iter().map(|q| t.apply(*q)).collect();
                    h.dir = snap(t.apply(hl.dir));
                    h
                })
                .collect(),
            bbox: (lo, hi),
            group: p.group.clone(),
            material: p.material.clone(),
            family: p.family.clone(),
            hardness: p.hardness,
            material_note: p.material_note.clone(),
            stock: p.stock.clone(),
            prepared: None,
        };
        self.parts.push(posed);
        Ok(self.parts.len() - 1)
    }

    /// Setup k's stock in the frame of the part as modelled (an indexed setup's `from:`).
    fn part_stock(&self, k: usize) -> Result<Stock, String> {
        let s = &self.setups[k];
        let p = &self.parts[s.part];
        match &s.index {
            Some(ix) => Ok(ix.part_stock),
            None if p.turn_of.is_none() && p.pose_of.is_none() && p.tilt_of.is_none() => Ok(s.stock),
            None => Err(
                "from: an indexed setup continues a setup of the part as modelled, or another indexed setup"
                    .into(),
            ),
        }
    }

    /// What setup k left of the stock, in the frame of the part as modelled.
    fn ip_modelled(&self, k: usize) -> forge_cam::stock::InProcess {
        let s = &self.setups[k];
        let p = &self.parts[s.part];
        if let Some(o) = p.turn_of {
            s.ip.turned(self.parts[o].h())
        } else if let Some((_, r)) = p.pose_of {
            s.ip.rotated(&forge_cam::pose::inverse(&r))
        } else if let Some(ix) = &s.index {
            // an indexed setup's leftover is not carried exactly: the stock it started from
            forge_cam::stock::InProcess::new(ix.part_stock.min, ix.part_stock.max)
        } else {
            s.ip.clone()
        }
    }

    fn eval(&self, e: &Expr, env: &BTreeMap<String, V>) -> Result<V, String> {
        Ok(match &e.kind {
            ExprKind::Num(x, _) => V::Num(*x),
            ExprKind::Str(s) => V::Str(s.clone()),
            ExprKind::Name(n) => env.get(n).cloned().ok_or_else(|| format!("unknown name `{n}`"))?,
            ExprKind::Tuple(xs) | ExprKind::List(xs) => {
                V::Tuple(xs.iter().map(|x| self.eval(x, env)).collect::<Result<_, _>>()?)
            }
            ExprKind::Neg(x) => V::Num(-num(&self.eval(x, env)?).ok_or("`-` of a non-number")?),
            ExprKind::Bin(op, a, b) => {
                let (va, vb) = (self.eval(a, env)?, self.eval(b, env)?);
                // a model height plus or minus a length: offset along the setup's up
                match (&va, &vb, op) {
                    (V::Height { part, z, off }, V::Num(d), syntax::BinOp::Add | syntax::BinOp::Sub) => {
                        let d = if matches!(op, syntax::BinOp::Add) { *d } else { -*d };
                        return Ok(V::Height {
                            part: *part,
                            z: *z,
                            off: off + d,
                        });
                    }
                    (V::Num(d), V::Height { part, z, off }, syntax::BinOp::Add) => {
                        return Ok(V::Height {
                            part: *part,
                            z: *z,
                            off: off + d,
                        });
                    }
                    (V::Height { .. }, _, _) | (_, V::Height { .. }, _) => {
                        return Err("a model height takes only + or − a length".into());
                    }
                    _ => {}
                }
                let (a, b) = (
                    num(&va).ok_or("arithmetic on a non-number")?,
                    num(&vb).ok_or("arithmetic on a non-number")?,
                );
                V::Num(match op {
                    syntax::BinOp::Add => a + b,
                    syntax::BinOp::Sub => a - b,
                    syntax::BinOp::Mul => a * b,
                    syntax::BinOp::Div => a / b,
                    _ => return Err("only + - * / in a machining document".into()),
                })
            }
            ExprKind::Attr(x, name) if matches!(x.kind, ExprKind::Attr(..)) => {
                // a chain below a part: a model reference, `f.base.end`
                let mut names = vec![name.clone()];
                let mut root = x.as_ref();
                while let ExprKind::Attr(y, n) = &root.kind {
                    names.push(n.clone());
                    root = y.as_ref();
                }
                names.reverse();
                match self.eval(root, env)? {
                    V::Part(i) => self.model_height(i, &names.join("."))?,
                    _ => return Err(format!("`.{name}` of something that is not a part")),
                }
            }
            ExprKind::Attr(x, name) => match self.eval(x, env)? {
                V::Part(i) => {
                    if self.parts[i].holes.iter().any(|h| &h.name == name) {
                        V::Holes(i, name.clone())
                    } else if forge_lang::sketch_view(
                        &self.parts[i].src,
                        name,
                        forge_lang::Options {
                            dir: Some(self.parts[i].pdir.clone()),
                            ..Default::default()
                        },
                    )
                    .is_some()
                    {
                        V::Sketch(i, name.clone())
                    } else if let Ok(h) = self.model_height(i, name) {
                        h
                    } else {
                        let have: Vec<&str> = self.parts[i].holes.iter().map(|h| h.name.as_str()).collect();
                        return Err(format!(
                            "the part has no hole feature `{name}` (it has: {})",
                            have.join(", ")
                        ));
                    }
                }
                _ => return Err(format!("`.{name}` of something that is not a part")),
            },
            ExprKind::Call(f, args) => {
                let ExprKind::Name(fname) = &f.kind else {
                    return Err("a call of something that is not a built-in".into());
                };
                if fname == "box" {
                    let named = self.named_of("box", args, env)?;
                    if let Some(m) = named.get("margin").and_then(tuple3) {
                        // `below:`: stock under the part too (it rests on that much)
                        let below = match named.get("below") {
                            None => 0.0,
                            Some(V::Num(b)) if *b >= 0.0 => *b,
                            Some(_) => return Err("`below` must be a length ≥ 0 mm".into()),
                        };
                        return Ok(V::Stock(StockSpec::Margin(m, below)));
                    }
                    if let (Some(lo), Some(hi)) = (
                        named.get("min").and_then(tuple3),
                        named.get("max").and_then(tuple3),
                    ) {
                        return Ok(V::Stock(StockSpec::Box { min: lo, max: hi }));
                    }
                    return Err("box(margin: (x, y, z)) or box(min: (..), max: (..))".into());
                }
                if fname == "cylinder" || fname == "tube" {
                    let a = self.named_of(fname, args, env)?;
                    let len = |k: &str| -> Result<Option<f64>, String> {
                        match a.get(k) {
                            None => Ok(None),
                            Some(V::Num(x)) if *x > 0.0 && x.is_finite() => Ok(Some(*x)),
                            Some(_) => Err(format!("`{k}` must be a length over 0 mm")),
                        }
                    };
                    let (radial, above) = match a.get("margin") {
                        None => (0.0, 0.0),
                        Some(V::Tuple(t)) if t.len() == 2 => match (num(&t[0]), num(&t[1])) {
                            (Some(r), Some(z)) if r >= 0.0 && z >= 0.0 => (r, z),
                            _ => return Err("`margin` must be (radial, above), lengths ≥ 0 mm".to_string()),
                        },
                        Some(_) => return Err("`margin` must be (radial, above), lengths ≥ 0 mm".to_string()),
                    };
                    let below = match a.get("below") {
                        None => 0.0,
                        Some(V::Num(b)) if *b >= 0.0 => *b,
                        Some(_) => return Err("`below` must be a length ≥ 0 mm".to_string()),
                    };
                    let d = len("d")?;
                    let id = len("id")?;
                    if d.is_some() && a.contains_key("margin") && radial > 0.0 {
                        return Err("give `d` or a radial `margin`, not both".to_string());
                    }
                    if fname == "tube" && id.is_none() {
                        return Err("`id` must be the bore's diameter in mm".into());
                    }
                    if fname == "cylinder" && id.is_some() {
                        return Err("a cylinder takes no `id` (a bored bar is a tube)".into());
                    }
                    return Ok(V::Stock(StockSpec::Round {
                        d,
                        id,
                        radial,
                        above,
                        below,
                    }));
                }
                if fname == "chain" {
                    let a = self.named_of("chain", args, env)?;
                    return match (a.get("#0"), a.get("#1")) {
                        (Some(V::Part(i)), Some(V::Str(t))) => self.model_chain(*i, t),
                        _ => Err(CHAIN_USE.into()),
                    };
                }
                if fname == "solid" {
                    let a = self.named_of("solid", args, env)?;
                    return match a.get("#0") {
                        Some(V::Str(f)) => Ok(V::Stock(StockSpec::Solid(f.clone()))),
                        _ => Err("solid(\"STOCK.fg\"): the stock as its own part file".into()),
                    };
                }
                if fname == "workholding" {
                    let a = self.named_of("workholding", args, env)?;
                    let name = match a.get("#0") {
                        Some(V::Str(s)) => s.clone(),
                        _ => {
                            return Err(
                                "workholding(\"NAME\", at: (X, Y, Z), turn: DEG, clearance: MM): a device of the workholding library, placed by its model".into(),
                            );
                        }
                    };
                    let at = match a.get("at") {
                        None => [0.0; 3],
                        Some(v) => tuple3(v).ok_or("workholding(.., at: (X, Y, Z)): where its model's origin goes, in the part's frame")?,
                    };
                    let turn = get_num(&a, "turn", Some(0.0))?;
                    let q = turn / 90.0;
                    if q.fract() != 0.0 {
                        return Err(format!(
                            "workholding(.., turn: {turn}): a whole number of quarter turns (0, 90, 180, 270)"
                        ));
                    }
                    return Ok(V::Hold(HoldSpec {
                        name,
                        at,
                        quarters: q as i32,
                        clearance: get_limit(&a, "clearance", 1.0, 1000.0)?,
                    }));
                }
                if fname == "vise" {
                    let a = self.named_of("vise", args, env)?;
                    let name = match a.get("#0") {
                        Some(V::Str(s)) => s.clone(),
                        _ => {
                            return Err(
                                "vise(\"NAME\", across: \"x\", clamp: MM, parallel: MM, clearance: MM)"
                                    .into(),
                            );
                        }
                    };
                    if self.wh.get(&name).is_err()
                        && successor(&self.wh, &name).is_none()
                        && self.lib.vise(&name).is_err()
                    {
                        let near = match self.wh.get(&name) {
                            Err(forge_workholding::WhError::Unknown { near, .. }) => near,
                            _ => vec![],
                        };
                        return Err(format!(
                            "vise(\"{name}\"): no such vise in the workholding library; near: {}",
                            near.join(", ")
                        ));
                    }
                    let axis = match get_str(&a, "across", Some("x"))?.as_str() {
                        "x" => 0,
                        "y" => 1,
                        o => {
                            return Err(format!(
                                "across: \"x\" or \"y\" (the jaws close along it), not `{o}`"
                            ));
                        }
                    };
                    return Ok(V::Vise(ViseSpec {
                        name,
                        axis,
                        clamp: match a.get("clamp") {
                            None => None,
                            Some(V::Num(x)) => Some(*x),
                            Some(_) => return Err("`clamp` must be a number".into()),
                        },
                        parallel: get_num(&a, "parallel", Some(6.0))?,
                        clearance: get_limit(&a, "clearance", 1.0, 1000.0)?,
                    }));
                }
                return Err(format!(
                    "`{fname}` is a statement's built-in here: give it its own name"
                ));
            }
            _ => return Err("an expression a machining document does not take".into()),
        })
    }

    /// A built-in's arguments by name (`#0`, `#1`.. for positionals), each one it takes
    /// (`ARGS`), or the typed refusal naming the nearest.
    fn named_of(
        &self,
        fname: &str,
        args: &[Arg],
        env: &BTreeMap<String, V>,
    ) -> Result<BTreeMap<String, V>, String> {
        let m = self.named(args, env)?;
        check_args(fname, &m)?;
        Ok(m)
    }

    fn named(&self, args: &[Arg], env: &BTreeMap<String, V>) -> Result<BTreeMap<String, V>, String> {
        let mut m = BTreeMap::new();
        let mut k = 0;
        for a in args {
            let v = self.eval(&a.value, env)?;
            match &a.name {
                Some((n, _)) => {
                    m.insert(n.clone(), v);
                }
                None => {
                    m.insert(format!("#{k}"), v);
                    k += 1;
                }
            }
        }
        Ok(m)
    }
}

/// The 3-axis surfacing and finishing ops (an op's kind): the simulation tints what their
/// tool's corner leaves as freeform surface.
pub fn surf3d(kind: &str) -> bool {
    matches!(
        kind,
        "parallel"
            | "waterline"
            | "zlevel"
            | "pencil"
            | "scallop"
            | "rest"
            | "steep_shallow"
            | "spiral"
            | "radial"
            | "ramping"
            | "flat"
    )
}

/// An op's numbers, before any is used: none may be infinite or NaN (a NaN passes every
/// comparison it meets), and the steps, feeds and speeds are more than 0 (a step of 0 once
/// asked for an endless list of passes and aborted the run; a feed or speed of 0 or less is no
/// cut a control makes). Refused, typed (`BadValue`), with the fix.
fn check_op_numbers(a: &BTreeMap<String, V>) -> Result<(), String> {
    const POSITIVE: [&str; 18] = [
        "step",
        "down",
        "stepover",
        "finish_step",
        "step_length",
        "f",
        "feed",
        "fz",
        "chip",
        "rpm",
        "vc",
        "link_feed",
        "plunge_feed",
        "ramp_feed",
        "lead_in_feed",
        "min_feed",
        "max_feed",
        "pitch",
    ];
    for (k, v) in a {
        let V::Num(x) = v else { continue };
        if !x.is_finite() {
            return Err(format!(
                "BadValue: `{k}: {x}` is not a finite number. SetArg {k}: a number"
            ));
        }
        if POSITIVE.contains(&k.as_str()) && *x <= 0.0 {
            return Err(format!(
                "BadValue: `{k}: {x}` must be more than 0. SetArg {k}: a value over 0, or leave it out for the default"
            ));
        }
    }
    Ok(())
}

/// A 3-axis op's step-down: `step:`, or its old name `down:` (both given is refused by op()).
fn step_down(a: &BTreeMap<String, V>, default: f64) -> Result<f64, String> {
    if a.contains_key("step") {
        get_num(a, "step", Some(default))
    } else {
        get_num(a, "down", Some(default))
    }
}

/// The smallest arc radius a fitter may use at feed `f` (mm/min) on `machine`: a control holds an
/// arc of radius r to √(a r) (centripetal acceleration) and (j r²)^(1/3) (jerk), so below the
/// radius where those reach the feed lines are kept, which blend at the feed (a, j: the machine
/// record's slowest linear axis, else the jerk-limited planner's default assumption set; ×1.5).
fn arc_min_r(machine: &str, f: f64) -> f64 {
    let sc = forge_machine::lookahead::SCurve::default();
    let acc = forge_machine::library::builtin_named(machine)
        .and_then(|m| {
            m.joints
                .iter()
                .filter(|j| matches!(j.ty, forge_machine::def::JointType::Linear))
                .map(|j| j.accel.unwrap_or(sc.accel[0]))
                .reduce(f64::min)
        })
        .unwrap_or(sc.accel[0]);
    let v = f / 60.0;
    let r = (v * v / acc).max((v * v * v / sc.jerk[0]).sqrt());
    if r.is_finite() { (1.5 * r).max(0.05) } else { 0.05 }
}

/// A clearance or tolerance: a finite length of at least zero (and at most `most`), its default
/// `default`. Anything else is refused, typed (`BadLimit`), with the fix: a negative clearance
/// is not slack, a NaN passes every comparison, and a tolerance as large as a feature lets the
/// check pass a cutter that far into the part.
fn get_limit(m: &BTreeMap<String, V>, k: &str, default: f64, most: f64) -> Result<f64, String> {
    let v = get_num(m, k, Some(default))?;
    // a clearance is more than 0: every clearance statement the checks rest on (verify/forge-cam:
    // clear_of_frontier, G2open_of_closedForm, G3_of_closedForm, turn_clear) assumes 0 < c, and
    // at c = 0 none of them says anything; a tolerance may be 0
    let tol = k == "tol";
    if v.is_finite() && (v > 0.0 || tol && v == 0.0) && v <= most {
        return Ok(v);
    }
    Err(format!(
        "BadLimit: `{k}: {v}` must be a length {} {most} mm: a check never takes a negative, zero, infinite or NaN limit as slack. SetArg {k}: {default}",
        if tol { "from 0 to" } else { "over 0 and at most" }
    ))
}

fn get_num(m: &BTreeMap<String, V>, k: &str, default: Option<f64>) -> Result<f64, String> {
    match m.get(k) {
        Some(V::Num(x)) => Ok(*x),
        Some(_) => Err(format!("`{k}` must be a number")),
        None => default.ok_or_else(|| format!("`{k}:` is missing")),
    }
}
/// An op's resolved feeds and speeds for the report and the UI's Feeds & Speeds tab: each value
/// with its unit, source (default | material | library | user | machine-clamped | limited) and
/// note; the derived numbers; the feed checks (pass | warn | fail | not checked).
fn feeds_speeds_json(r: &resolve::Resolved) -> Json {
    let n = |x: f64| if x.is_finite() { Json::Num(x) } else { Json::Null };
    let val = |v: &resolve::Val| {
        Json::obj(vec![
            ("v", n(v.v)),
            ("unit", Json::Str(v.unit.into())),
            ("source", Json::Str(v.source.name().into())),
            ("note", Json::Str(v.note.clone())),
        ])
    };
    let f = &r.feeds;
    let pct = |have: f64, avail: Option<f64>| match avail {
        Some(a) if a > 0.0 && have.is_finite() => Json::Num(100.0 * have / a),
        _ => Json::Null,
    };
    let spread = match &r.spread {
        Some(sp) => {
            let four = |a: feeds::Quantiles| {
                Json::obj(vec![
                    ("min", n(a.min)),
                    ("p10", n(a.p10)),
                    ("p25", n(a.p25)),
                    ("median", n(a.median)),
                    ("max", n(a.max)),
                ])
            };
            Json::obj(vec![
                ("class", Json::Str(sp.class.clone())),
                ("rows", Json::Num(sp.n as f64)),
                (
                    "makers",
                    Json::Arr(sp.makers.iter().map(|m| Json::Str(m.clone())).collect()),
                ),
                ("vc", four(sp.vc)),
                ("chip", four(sp.chip)),
            ])
        }
        None => Json::Null,
    };
    Json::obj(vec![
        ("spread", spread),
        (
            "values",
            Json::obj(vec![
                ("vc", val(&r.vc)),
                ("rpm", val(&r.rpm)),
                ("chip", val(&r.chip)),
                ("fz", val(&r.fz)),
                ("feed", val(&r.feed)),
                ("ap", val(&r.ap)),
                ("ae", val(&r.ae)),
                ("plunge_feed", val(&r.plunge)),
                ("ramp_feed", val(&r.ramp)),
                ("lead_in_feed", val(&r.lead_in)),
                ("min_feed", val(&r.min_feed)),
                ("max_feed", val(&r.max_feed)),
            ]),
        ),
        (
            "derived",
            Json::obj(vec![
                ("hex", n(f.hex)),
                ("hm", n(f.hm)),
                ("engagement_deg", n(f.phi.to_degrees())),
                ("d_eff", n(f.d_eff)),
                ("mrr_cm3_min", n(r.mrr)),
                ("power_kw", n(f.power)),
                ("power_pct", pct(f.power, r.power_avail)),
                ("torque_nm", n(f.torque)),
                ("torque_pct", pct(f.torque, r.torque_avail)),
                ("deflection_mm", n(r.deflection)),
            ]),
        ),
        (
            "checks",
            Json::Arr(
                r.checks
                    .iter()
                    .map(|c| {
                        Json::obj(vec![
                            ("what", Json::Str(c.what.into())),
                            ("verdict", Json::Str(c.verdict.name().into())),
                            ("value", n(c.value)),
                            ("limit", n(c.limit)),
                            ("unit", Json::Str(c.unit.into())),
                            ("why", Json::Str(c.why.clone())),
                        ])
                    })
                    .collect(),
            ),
        ),
    ])
}

/// One drilling tool's resolved values for the reply: as feeds_speeds, per tool of a hole plan.
fn drilling_json(role: &str, id: &str, r: &resolve::DrillResolved) -> Json {
    let n = |x: f64| if x.is_finite() { Json::Num(x) } else { Json::Null };
    let val = |v: &resolve::Val| {
        Json::obj(vec![
            ("v", n(v.v)),
            ("unit", Json::Str(v.unit.into())),
            ("source", Json::Str(v.source.name().into())),
            ("note", Json::Str(v.note.clone())),
        ])
    };
    Json::obj(vec![
        ("role", Json::Str(role.into())),
        ("tool", Json::Str(id.into())),
        (
            "values",
            Json::obj(vec![
                ("vc", val(&r.vc)),
                ("rpm", val(&r.rpm)),
                ("f", val(&r.f)),
                ("feed", val(&r.feed)),
                ("peck", val(&r.peck)),
            ]),
        ),
        (
            "derived",
            Json::obj(vec![
                ("h", n(r.h)),
                ("mrr_cm3_min", n(r.mrr)),
                ("power_kw", n(r.power)),
                (
                    "power_pct",
                    match r.power_avail {
                        Some(a) if a > 0.0 && r.power.is_finite() => Json::Num(100.0 * r.power / a),
                        _ => Json::Null,
                    },
                ),
                ("torque_nm", n(r.torque)),
            ]),
        ),
        (
            "checks",
            Json::Arr(
                r.checks
                    .iter()
                    .map(|c| {
                        Json::obj(vec![
                            ("what", Json::Str(c.what.into())),
                            ("verdict", Json::Str(c.verdict.name().into())),
                            ("value", n(c.value)),
                            ("limit", n(c.limit)),
                            ("unit", Json::Str(c.unit.into())),
                            ("why", Json::Str(c.why.clone())),
                        ])
                    })
                    .collect(),
            ),
        ),
    ])
}

/// A material's machining data from its forge-material record: its class (as resolved) and the
/// measured Kienzle rows where it has them (machining.vc_rows/kc1_1_rows/mc_rows, with their
/// source).
fn stock_of(name: &str, group: &str, dir: &Path) -> feeds::Stock {
    let libs = forge_material::Libraries::cached(Some(dir));
    let Some((_, m)) = libs.find(name) else {
        return feeds::Stock::new(name, group, None, "");
    };
    let nums = |k: &str| match m.extra(k) {
        Some(forge_material::Value::Nums(v)) => Some(v.clone()),
        _ => None,
    };
    let num = |k: &str| match m.extra(k) {
        Some(forge_material::Value::Num(v)) => Some(*v),
        _ => None,
    };
    // measured rows against the speed, else a single stated value (a maker's group table:
    // machining.kc1_1 / machining.mc, no speed stated: one row at vc 0)
    let (rows, src) = match (
        nums("machining.vc_rows"),
        nums("machining.kc1_1_rows"),
        nums("machining.mc_rows"),
    ) {
        (Some(v), Some(k), Some(c)) => (Some((v, k, c)), m.source_of("machining.kc1_1_rows").to_string()),
        _ => match (num("machining.kc1_1"), num("machining.mc")) {
            (Some(k), Some(c)) => (
                Some((vec![0.0], vec![k], vec![c])),
                m.source_of("machining.kc1_1").to_string(),
            ),
            _ => (None, String::new()),
        },
    };
    feeds::Stock::new(&m.name, group, rows, &src)
}

/// A drill op's feeds-and-speeds args: vc|rpm, f (mm/rev)|feed (mm/min), peck (mm; 0: none),
/// max_power, max_torque.
fn drill_ask_of(m: &BTreeMap<String, V>) -> Result<resolve::DrillAsk, String> {
    let g = |k: &str, zero_ok: bool| -> Result<Option<f64>, String> {
        match m.get(k) {
            None => Ok(None),
            Some(V::Num(x)) if x.is_finite() && (*x > 0.0 || (zero_ok && *x == 0.0)) => Ok(Some(*x)),
            Some(V::Num(x)) => Err(format!("`{k}` must be over 0 (got {x})")),
            Some(_) => Err(format!("`{k}` must be a number")),
        }
    };
    Ok(resolve::DrillAsk {
        vc: g("vc", false)?,
        rpm: g("rpm", false)?,
        f: g("f", false)?,
        feed: g("feed", false)?,
        peck: g("peck", true)?,
        max_power: g("max_power", false)?,
        max_torque: g("max_torque", false)?,
    })
}

/// The feeds-and-speeds args of an op or a tool (units: m/min, rpm, mm, mm/min, degrees, kW,
/// N·m). `ap`/`ae` are the op's `step`/`stepover` under other names; each must be over 0.
fn ask_of(m: &BTreeMap<String, V>) -> Result<Ask, String> {
    let g = |k: &str| -> Result<Option<f64>, String> {
        match m.get(k) {
            None => Ok(None),
            Some(V::Num(x)) if *x > 0.0 && x.is_finite() => Ok(Some(*x)),
            Some(V::Num(x)) => Err(format!("`{k}` must be over 0 (got {x})")),
            Some(_) => Err(format!("`{k}` must be a number")),
        }
    };
    let ask = Ask {
        vc: g("vc")?,
        rpm: g("rpm")?,
        chip: g("chip")?,
        fz: g("fz")?,
        feed: g("feed")?,
        ap: g("ap")?,
        ae: g("ae")?,
        max_angle: g("max_angle")?,
        tilt: g("tilt")?,
        plunge: g("plunge_feed")?,
        ramp: g("ramp_feed")?,
        lead_in: g("lead_in_feed")?,
        max_power: g("max_power")?,
        max_torque: g("max_torque")?,
        max_deflection: g("max_deflection")?,
        min_feed: g("min_feed")?,
        max_feed: g("max_feed")?,
    };
    if let Some(a) = ask.max_angle
        && a > 180.0
    {
        return Err(format!(
            "`max_angle` is an engagement angle in degrees, at most 180 (got {a})"
        ));
    }
    if let (Some(lo), Some(hi)) = (ask.min_feed, ask.max_feed)
        && lo > hi
    {
        return Err(format!("`min_feed` {lo} is over `max_feed` {hi}"));
    }
    Ok(ask)
}

fn get_str(m: &BTreeMap<String, V>, k: &str, default: Option<&str>) -> Result<String, String> {
    match m.get(k) {
        Some(V::Str(x)) => Ok(x.clone()),
        Some(_) => Err(format!("`{k}` must be a string")),
        None => default
            .map(str::to_string)
            .ok_or_else(|| format!("`{k}:` is missing")),
    }
}

/// The project's own posts: each `cam/posts/NAME.toml` beside the document, its text by NAME
/// (only files of at most `forge_post::USER_MAX` bytes are read; a bigger one is kept as a text
/// over the limit, so `Dialect::user` refuses it by its size when a program names it). Through
/// forge_dirs::fs (the browser has no std file system). Nothing is read unless the folder is.
fn user_posts(dir: &Path) -> BTreeMap<String, (String, String)> {
    let mut out = BTreeMap::new();
    let pdir = dir.join("cam").join("posts");
    let Ok(rd) = forge_dirs::fs::read_dir(&pdir) else {
        return out;
    };
    for e in rd.flatten() {
        let p = e.path();
        if p.extension().and_then(|x| x.to_str()) != Some("toml") {
            continue;
        }
        let Some(stem) = p.file_stem().and_then(|x| x.to_str()) else {
            continue;
        };
        let small = e
            .metadata()
            .is_ok_and(|m| m.len() as usize <= forge_post::USER_MAX);
        let text = if small {
            forge_dirs::fs::read_to_string(&p).unwrap_or_default()
        } else {
            "#".repeat(forge_post::USER_MAX + 1)
        };
        out.insert(stem.to_string(), (format!("cam/posts/{stem}.toml"), text));
    }
    out
}

/// The workholding library a document sees: the built-in set (read once, shared), with the
/// project's `cam/workholding/*.toml` beside the document on top when there are any. A project
/// file that does not read leaves the built-in set, and says why (the second value), so a
/// document never silently loses the user's own records.
fn workholding_library(dir: &Path) -> (std::sync::Arc<forge_workholding::Library>, Option<String>) {
    static BUILTIN: std::sync::OnceLock<std::sync::Arc<forge_workholding::Library>> =
        std::sync::OnceLock::new();
    let b = BUILTIN
        .get_or_init(|| std::sync::Arc::new(forge_workholding::Library::builtin()))
        .clone();
    let pdir = dir.join("cam").join("workholding");
    if forge_dirs::fs::exists(&pdir) {
        let mut l = (*b).clone();
        return match l.add_dir(&pdir) {
            Ok(_) => (std::sync::Arc::new(l), None),
            Err(e) => (
                b,
                Some(format!(
                    "the project's workholding records ({}) do not read, so only the built-in ones are used: {e:?}",
                    pdir.display()
                )),
            ),
        };
    }
    (b, None)
}

/// A library vise placed on the setup's stock (forge_workholding::mill::vise) as forge-cam's
/// fixture: its bodies are what the checker keeps every tool body from. The document's
/// `parallel: W` is the parallels' width; their height is what fills the gap between the bed and
/// the stock's seat (as the boxes `forge_cam::fixture::vise` makes), so the parallels are the
/// job's own (a stand-in set of that one height, said in the record's basis).
fn library_vise(
    v: &ViseSpec,
    r: &forge_workholding::Record,
    stock: &Stock,
    clamp: f64,
) -> Result<forge_cam::fixture::Fixture, String> {
    let st = forge_workholding::Box3 {
        min: stock.min,
        max: stock.max,
    };
    let jh = r.get("jaw_height").map_err(|e| format!("fixture: {e}"))?;
    let gap = jh - clamp;
    let par = if gap > 1e-9 {
        let jw = r.get("jaw_width").map_err(|e| format!("fixture: {e}"))?;
        let t = format!(
            "[[workholding]]\nname = \"job-parallels\"\nkind = \"parallels\"\nstandin = true\nbasis = \"the job's parallels: {w} mm wide (vise(.., parallel:)), {gap} mm high to fill the jaws below the grip\"\nheights = [{gap:?}]\nwidth = {w:?}\nlength = {jw:?}\n",
            w = v.parallel
        );
        Some(
            forge_workholding::parse_file("job", &t)
                .map_err(|e| format!("fixture: parallels: {e}"))?
                .remove(0),
        )
    } else {
        None
    };
    let p = forge_workholding::mill::vise(&v.name, r, &st, v.axis, clamp, par.as_ref(), None)
        .map_err(|e| format!("fixture: {e}"))?;
    Ok(forge_cam::fixture::Fixture::from_workholding(
        &p,
        v.axis,
        v.clearance,
    ))
}

/// The workholding record that takes an old forge-tooling name's place: the one whose
/// `replaces` word is that name (the data says which; no name is written here).
fn successor<'a>(wh: &'a forge_workholding::Library, name: &str) -> Option<&'a forge_workholding::Record> {
    wh.records
        .iter()
        .map(|(r, _)| r)
        .find(|r| r.words.get("replaces").is_some_and(|x| x == name))
}

/// Runs a machining document (its file's directory finds the part) on the built-in library.
pub fn run(src: &str, dir: &Path) -> Cam {
    // the built-in library with the one machine list folded in (machines::merge), shared: made
    // once from Library::builtin_shared, and copied only if the document's project files add to
    // it (run_with_library)
    static BUILTIN: std::sync::OnceLock<std::sync::Arc<Library>> = std::sync::OnceLock::new();
    run_shared(
        src,
        dir,
        BUILTIN
            .get_or_init(|| {
                let mut lib = (*Library::builtin_shared()).clone();
                machines::merge(&mut lib);
                std::sync::Arc::new(lib)
            })
            .clone(),
    )
}

/// Runs a machining document on a given tooling library: the one the user's levels make
/// (forge-tooling-builder's `library(project, user_cam)`: the project's records over the user's
/// over the built-in), so tools, holders and inserts made in the builder reach CAM. The
/// document's `cam/*.toml` beside it are added on top, as with `run`.
pub fn run_with_library(src: &str, dir: &Path, mut lib: Library) -> Cam {
    machines::merge(&mut lib);
    run_shared(src, dir, std::sync::Arc::new(lib))
}

/// `run_with_library` on a shared library (copied where the project's files add to it).
fn run_shared(src: &str, dir: &Path, lib: std::sync::Arc<Library>) -> Cam {
    let (wh_lib, wh_why) = workholding_library(dir);
    let mut cam = Cam {
        leftover: vec![],
        leftover_done: false,
        hop_maps: vec![],
        ok: true,
        errors: vec![],
        error_codes: vec![],
        machines: vec![],
        warnings: vec![],
        parts: vec![],
        tools: vec![],
        tool_asks: vec![],
        setups: vec![],
        ops: vec![],
        programs: vec![],
        lib,
        jaws: vec![],
        wh: wh_lib,
        frames: BTreeMap::new(),
        posts: user_posts(dir),
        prefetch: None,
    };
    if let Some(w) = wh_why {
        cam.warnings.push(w);
    }
    let prog = match syntax::parse(src) {
        Ok(p) => p,
        Err(e) => {
            cam.ok = false;
            cam.errors.push(format!("{e:?}"));
            return cam;
        }
    };
    cam.frames = frames_wanted(&prog);
    if !is_machining(src) {
        cam.ok = false;
        cam.errors
            .push("not a machining document: its first statement must be `machining`".into());
        return cam;
    }
    // the user's own library (`forgecad tool import FILE --user`), then a project library
    // beside the document
    let user = forge_dirs::config().map(|c| c.join("forgecad").join("cam").join("tools"));
    for proj in user.into_iter().chain(std::iter::once(dir.join("cam"))) {
        if let Ok(rd) = forge_dirs::fs::read_dir(&proj) {
            let mut files: Vec<PathBuf> = rd
                .filter_map(|e| e.ok().map(|e| e.path()))
                .filter(|p| p.extension().is_some_and(|x| x == "toml"))
                .collect();
            files.sort();
            for f in files {
                if let Ok(s) = forge_dirs::fs::read_to_string(&f) {
                    let lib = std::sync::Arc::make_mut(&mut cam.lib);
                    match lib.add(&f.display().to_string(), &s) {
                        // a machine it adds joins the one list
                        Ok(_) => machines::merge(lib),
                        Err(e) => {
                            cam.errors.push(e.to_string());
                            cam.ok = false;
                        }
                    }
                }
            }
        }
    }
    cam.prefetch(&prog, src, dir);
    cam.exec(&prog, src, dir);
    // each op was certified on the stock every earlier op of its setup, and every op of the
    // setup it continues, left: so those are posted before it (an earlier program, or earlier
    // in its own), or the program is refused
    let mut seen: Vec<usize> = vec![];
    for pi in 0..cam.programs.len() {
        if !cam.programs[pi].round_trip {
            continue;
        }
        let mut missing: Option<(usize, usize)> = None;
        let mut this: Vec<usize> = vec![];
        for &oi in &cam.programs[pi].ops {
            let su = cam.ops[oi].setup;
            let before = |j: usize| {
                !cam.ops[j].paths.is_empty()
                    && ((cam.ops[j].setup == su && j < oi) || Some(cam.ops[j].setup) == cam.setups[su].from)
            };
            if let Some(j) =
                (0..cam.ops.len()).find(|&j| before(j) && !seen.contains(&j) && !this.contains(&j))
            {
                missing = Some((oi, j));
                break;
            }
            this.push(oi);
        }
        if missing.is_none() {
            seen.extend(this);
        }
        if let Some((oi, j)) = missing {
            let p = &mut cam.programs[pi];
            let e = format!(
                "Program `{}` posts op `{}`, which was certified on the stock op `{}` leaves, but no program posts `{}` before it. Post `{}` first (in an earlier program, or earlier in this one's `ops:`).",
                p.name, cam.ops[oi].name, cam.ops[j].name, cam.ops[j].name, cam.ops[j].name
            );
            p.code = Some("OutOfOrder".into());
            p.error = Some(e.clone());
            p.text = None;
            p.lines = 0;
            p.round_trip = false;
            cam.ok = false;
            cam.errors.push(e);
        }
    }
    // an op no program posted has no certificate: its checks run on the posted path only
    let posted: Vec<usize> = cam
        .programs
        .iter()
        .filter(|p| p.round_trip)
        .flat_map(|p| p.ops.clone())
        .collect();
    for (oi, o) in cam.ops.iter_mut().enumerate() {
        if o.status == "built" && !posted.contains(&oi) {
            o.status = "unposted";
            o.refusal =
                Some("not certified: no program(..) posts this op (checks run on the posted path)".into());
        }
    }
    {
        let _sp = prof::span(|| "leftover\t-\t-".to_string());
        cam.leftover();
    }
    for s in &cam.setups {
        if s.at.is_none() {
            cam.warnings.push(format!(
                "setup `{}` is not placed: G5 checked each axis's span against the travel, not the positions; fix: add `at: (x, y, z)` to the setup, the WCS origin in machine coordinates (the work offset G{} holds)",
                s.name,
                54 + s.wcs
            ));
        }
    }
    {
        let _sp = prof::span(|| "machine\t-\t-".to_string());
        if MACHINE_CHECK.load(std::sync::atomic::Ordering::Relaxed) {
            cam.machine_checks();
        }
    }
    if cam.ops.iter().any(|o| o.status != "built") || cam.programs.iter().any(|p| p.error.is_some()) {
        cam.ok = false;
    }
    cam
}

impl Cam {
    /// The 3D ops' generations made ahead, side by side, into their memos (`SURFACED`,
    /// `FINISHED`): a pass over the statements in which every op stops before its generation
    /// (and nothing is posted) records each 3D op's generator call, then those run on the
    /// pool. Each is a function of its memo key alone, which no earlier op's result enters,
    /// so the run that follows takes every one from its memo: the same values, in the same
    /// order, as making them there (rest's key holds the earlier ops' paths: it is made in the
    /// run only). Only with two or more such ops and more than one thread.
    fn prefetch(&self, prog: &[forge_lang::syntax::Stmt], src: &str, dir: &Path) {
        let gen3d = prog
            .iter()
            .filter(|st| {
                matches!(&st.kind, StmtKind::Assign { value, .. }
                    if matches!(&value.kind, ExprKind::Call(f, _)
                        if matches!(&f.kind, ExprKind::Name(n) if GEN3D.contains(&n.as_str()))))
            })
            .count();
        if gen3d < 2 || forge_math::par::threads() <= 1 {
            return;
        }
        let _sp = prof::span(|| "prefetch\t-\t-".to_string());
        let mut pre = Cam {
            leftover: vec![],
            leftover_done: false,
            hop_maps: vec![],
            ok: true,
            errors: vec![],
            error_codes: vec![],
            machines: vec![],
            warnings: vec![],
            parts: vec![],
            tools: vec![],
            tool_asks: vec![],
            setups: vec![],
            ops: vec![],
            programs: vec![],
            lib: self.lib.clone(),
            wh: self.wh.clone(),
            jaws: vec![],
            frames: self.frames.clone(),
            posts: self.posts.clone(),
            prefetch: Some(Vec::new()),
        };
        prof::muted(|| pre.exec(prog, src, dir));
        let jobs = pre.prefetch.take().unwrap_or_default();
        if jobs.len() < 2 {
            return;
        }
        let ctx = memo::context();
        forge_math::par::map(jobs.len(), |i| {
            ctx.enter(|| {
                let j = &jobs[i];
                match j.kind.as_str() {
                    "parallel" | "waterline" | "zlevel" => {
                        let _ = pre.surfacing(j.su, &j.kind, &j.a, j.ti, j.h, j.feed, &mut Vec::new());
                    }
                    _ => {
                        let mut out = OpOut::default();
                        let _ = pre.finish3d(j.su, &j.kind, &j.a, j.ti, j.h, j.feed, &mut out);
                    }
                }
            })
        });
    }

    /// The document's statements after its header, in order (`run`): each named value made,
    /// each failure recorded against its line.
    fn exec(&mut self, prog: &[forge_lang::syntax::Stmt], src: &str, dir: &Path) {
        let mut env: BTreeMap<String, V> = BTreeMap::new();
        let mut params: BTreeMap<String, BTreeMap<String, Expr>> = BTreeMap::new();
        for st in prog.iter().skip(1) {
            let r: Result<(), String> = (|| {
                match &st.kind {
                    StmtKind::Shared { name, value } => {
                        let v = self.eval(value, &env)?;
                        env.insert(name.clone(), v);
                    }
                    StmtKind::Param { owner, name, value } => {
                        // the owner's id as text (`a.b`, `a[0]`): a statement's id is its name
                        let o = forge_lang::error::path_text(owner);
                        params.entry(o).or_default().insert(name.clone(), value.clone());
                    }
                    StmtKind::Assign { name, value } => {
                        let ExprKind::Call(f, args) = &value.kind else {
                            let v = self.eval(value, &env)?;
                            env.insert(name.clone(), v);
                            return Ok(());
                        };
                        let ExprKind::Name(fname) = &f.kind else {
                            return Err("a call of a non-built-in".into());
                        };
                        // the statement's own params, by their short names
                        let mut local = env.clone();
                        // (its id exactly: `param xop1.d` is not `op1`'s)
                        if let Some(ps) = params.get(name.as_str()) {
                            for (k, e) in ps {
                                let v = self.eval(e, &env)?;
                                local.insert(k.clone(), v);
                            }
                        }
                        let a = self.named_of(fname, args, &local)?;
                        // the kernel's clock: std's Instant panics in a browser
                        let t0 = std::env::var("FORGE_CAM_TIME")
                            .is_ok()
                            .then(forge_math::clock::Instant::now);
                        let v = {
                            let _sp = prof::span(|| format!("stmt\t{fname}\t{name}"));
                            self.call(name, fname, &a, dir)?
                        };
                        // a contour's cutter radius compensation (`comp:`, `wear:`)
                        if let V::Op(i) = &v
                            && self.ops[*i].kind == "contour"
                        {
                            self.ops[*i].comp = comp_of(&a)?;
                        }
                        // a stop the user placed before an op (`stop:` M00, `optional_stop:` M01)
                        if let V::Op(i) = &v {
                            self.ops[*i].stop = stop_of(&a)?;
                        }
                        // an op's own coolant, over the program's (`coolant:` on any op)
                        if let (V::Op(i), Some(c)) = (&v, a.get("coolant")) {
                            let m = self.setups[self.ops[*i].setup].machine.clone();
                            self.ops[*i].coolant = Some(coolant_of(c, &self.lib, &[m.as_str()])?);
                        }
                        if let Some(t0) = t0 {
                            eprintln!("{name}: {:?}", t0.elapsed());
                        }
                        env.insert(name.clone(), v);
                    }
                    // a bare statement after the header did nothing and said nothing: every
                    // statement of a machining document names what it makes
                    StmtKind::Expr(e) => {
                        return Err(match &e.kind {
                            ExprKind::Call(f, _) => match &f.kind {
                                ExprKind::Name(n) => format!("an operation needs a name: `{n}1 = {n}(..)`"),
                                _ => "a statement needs a name: `NAME = ..`".into(),
                            },
                            _ => "a statement needs a name: `NAME = ..`".into(),
                        });
                    }
                    _ => return Err("a statement a machining document does not take".into()),
                }
                Ok(())
            })();
            if let Err(e) = r {
                self.ok = false;
                // the statement by its name and its built-in: `bolts` (drill)
                let who = match &st.kind {
                    StmtKind::Assign { name, value } => match &value.kind {
                        ExprKind::Call(f, _) => match &f.kind {
                            ExprKind::Name(fname) => format!(", `{name}` ({fname})"),
                            _ => format!(", `{name}`"),
                        },
                        _ => format!(", `{name}`"),
                    },
                    _ => String::new(),
                };
                let (code, words) = split_code(&e);
                if let Some(c) = code {
                    self.error_codes.push((self.errors.len(), c));
                }
                self.errors.push(format!(
                    "line {}{who}: {words}",
                    line_of(src, st.span.lo as usize)
                ));
            }
        }
    }
}

/// The records' setups kept apart: each op's span (`spans`: op, path, first and end record)
/// runs under its setup's work offset (`of(op)`: the setup and its offset number), the one the
/// last `Wcs` record before it set, and a `Stop` comes between the spans of two setups. A
/// dialect that writes no work offset has one datum: then the program has one setup.
fn setup_records(
    recs: &[forge_post::QRec],
    spans: &[(usize, usize, usize, usize)],
    of: impl Fn(usize) -> (usize, u32, Option<Vec<(char, i64, bool)>>),
    turn: i64,
) -> Result<(), String> {
    // a modulo axis's position within one turn (as a dialect with `rotary_modulo` writes it)
    let norm = |v: &[(char, i64, bool)]| -> Vec<(char, i64)> {
        v.iter()
            .map(|(c, q, cyc)| (*c, if *cyc { q.rem_euclid(turn) } else { *q }))
            .collect()
    };
    use forge_post::QRec;
    let mut order: Vec<&(usize, usize, usize, usize)> = spans.iter().collect();
    order.sort_by_key(|s| s.2);
    let mut wcs: Option<u32> = None;
    let mut stopped = false;
    let mut setup: Option<usize> = None;
    let mut seen: Vec<(usize, u32)> = vec![];
    let mut at = 0;
    // the rotaries as the last index left them
    let mut indexed: Option<Vec<(char, i64)>> = None;
    for &&(oi, _, a, b) in &order {
        let mut new_index = false;
        for r in &recs[at..a] {
            match r {
                QRec::Wcs(n) => wcs = Some(*n),
                QRec::Stop => stopped = true,
                QRec::Index(v) => {
                    indexed = Some(norm(v));
                    new_index = true;
                }
                _ => {}
            }
        }
        let (su, n, want) = of(oi);
        let want = want.map(|w| norm(&w));
        // an indexed setup runs at its own rotaries, indexed at its start (the index then
        // parts it from the setup before, as a stop does)
        if let Some(w) = &want {
            if indexed.as_ref() != Some(w) {
                return Err(format!("setup {su} runs at rotaries other than its own"));
            }
            if setup != Some(su) && new_index {
                stopped = true;
            }
        }
        if let Some(prev) = setup
            && prev != su
            && !stopped
        {
            return Err(format!("no program stop between setups {prev} and {su}"));
        }
        if setup != Some(su) {
            stopped = false;
        }
        if setup.is_some() && setup != Some(su) && wcs.is_none() {
            return Err("two setups on one datum".into());
        }
        if wcs.is_some_and(|w| w != n) {
            return Err(format!(
                "op {oi} runs under work offset {} of another setup",
                wcs.unwrap()
            ));
        }
        if let Some(w) = wcs
            && let Some((other, _)) = seen.iter().find(|(s, x)| *x == w && *s != su)
        {
            return Err(format!("setups {other} and {su} share work offset {w}"));
        }
        if let Some(w) = wcs {
            seen.push((su, w));
        }
        if recs[a..b].iter().any(|r| matches!(r, QRec::Wcs(_) | QRec::Stop)) {
            return Err(format!("op {oi}'s path changes the work offset or stops"));
        }
        setup = Some(su);
        at = b;
    }
    Ok(())
}

/// A rapid from `from` to `to` as the posted legs (each a Rec::Rapid's end, the last `to`). Wholly
/// at or above `zs` (`Cam::safe_z`) it is one move: clear in any axis order. Below it, one axis at
/// a time, so a control's dog-leg G00 (each axis at its own rate) moves along the same lines that
/// are certified: up first, then X, then Y; or X, then Y, then down.
pub fn rapid_legs(from: [f64; 3], to: [f64; 3], zs: f64) -> Vec<[f64; 3]> {
    if from[2] >= zs && to[2] >= zs {
        return vec![to];
    }
    let z = from[2].max(to[2]);
    let mut out: Vec<[f64; 3]> = vec![];
    let mut at = from;
    for p in [[from[0], from[1], z], [to[0], from[1], z], [to[0], to[1], z], to] {
        if p != at {
            out.push(p);
            at = p;
        }
    }
    if out.is_empty() {
        out.push(to);
    }
    out
}

/// z-level's default floor over a bare support: one posting step above it (0.0001 in, the
/// coarsest common post's step: a metric post's 0.001 mm rounds it up, an inch post's is it).
const ZLEVEL_SUPPORT_STEP: f64 = 0.00254;

/// A stop the user placed before an op: `stop: "message"` (a program stop, M00) or
/// `optional_stop: "message"` (M01, only with the control's optional-stop switch on); the
/// message is the operator's, written as a comment before it. Not both.
fn stop_of(a: &BTreeMap<String, V>) -> Result<Option<(bool, String)>, String> {
    let word = |k: &str| -> Result<Option<String>, String> {
        match a.get(k) {
            None => Ok(None),
            Some(V::Str(m)) if !m.trim().is_empty() => Ok(Some(m.trim().to_string())),
            Some(_) => Err(format!(
                "`{k}:` is the message for the operator: `{k}: \"turn the part over\"`"
            )),
        }
    };
    match (word("stop")?, word("optional_stop")?) {
        (Some(_), Some(_)) => Err("`stop:` or `optional_stop:`, not both".into()),
        (Some(m), None) => Ok(Some((false, m))),
        (None, Some(m)) => Ok(Some((true, m))),
        (None, None) => Ok(None),
    }
}

/// A contour's cutter radius compensation: `comp: "computer"` (the default: the tool centre's
/// path, no G41/G42), `"wear"` (the same path under G41/G42 with the tool's number as D, so the
/// control adds only what its wear register holds: at most `wear:`, default 0.1 mm), or
/// `"inverse_wear"` (the other side, the register's sign reversed). `"control"` (the part's edge
/// posted, the control offsetting by the whole radius) is refused: its path is the control's to
/// compute, not certified here. Wear needs each loop's leads to begin and end with a line longer
/// than the wear (the control's entry and exit move), and no tabs (a tab's vertical move has no
/// XY motion, which compensation cannot follow).
fn comp_of(a: &BTreeMap<String, V>) -> Result<Option<(forge_post::CompSide, f64)>, String> {
    let words = "comp: \"computer\", \"wear\" or \"inverse_wear\"";
    let mode = match a.get("comp") {
        None => {
            if a.contains_key("wear") {
                return Err("`wear:` is for `comp: \"wear\"` (or \"inverse_wear\")".into());
            }
            return Ok(None);
        }
        Some(V::Str(m)) => m.as_str(),
        Some(_) => return Err(words.into()),
    };
    let inverse = match mode {
        "computer" => return Ok(None),
        "wear" => false,
        "inverse_wear" => true,
        "control" => {
            return Err("comp: \"control\" (the part's edge posted, the control offsetting by the whole tool radius) is not certified: the path would be the control's to compute. Use comp: \"wear\" (the tool centre's path posted; the register holds the wear)".into());
        }
        _ => return Err(words.into()),
    };
    let wear = get_num(a, "wear", Some(0.1))?;
    if !(wear.is_finite() && wear > 0.0 && wear <= 5.0) {
        return Err("wear: the most the wear register may hold, mm, over 0 and at most 5".into());
    }
    // the leads: the control enters on the lead-in's line and leaves on the lead-out's
    let lead = get_str(a, "lead", Some("none"))?;
    let need = format!(
        "comp: \"{mode}\" needs a lead whose line is longer than the wear ({wear} mm): add `lead: \"line\"`, or `lead: \"arc\", lead_length: L` with L over {wear} (and lead_radius over it)"
    );
    match lead.as_str() {
        "line" => {
            if a.get("lead_length").and_then(num).is_some_and(|l| l <= wear) {
                return Err(need);
            }
        }
        "arc" => {
            let l = a.get("lead_length").and_then(num).unwrap_or(0.0);
            let r = a.get("lead_radius").and_then(num);
            if l <= wear || r.is_some_and(|r| r <= wear) {
                return Err(need);
            }
        }
        _ => return Err(need),
    }
    for k in ["tabs", "tab_spacing", "tab_at"] {
        if a.contains_key(k) {
            return Err(format!(
                "comp: \"{mode}\" and `{k}:`: a tab's vertical move has no XY motion, which the control cannot compensate; cut the tabs without compensation"
            ));
        }
    }
    // climb puts the part on the tool's right: the tool left of its path (G41)
    let climb = !matches!(a.get("direction"), Some(V::Str(s)) if s == "conventional");
    let left = climb != inverse;
    Ok(Some((
        if left {
            forge_post::CompSide::Left
        } else {
            forge_post::CompSide::Right
        },
        wear,
    )))
}

/// A `coolant:` word, checked against each named machine's coolants ("off" always taken).
fn coolant_of(v: &V, lib: &Library, machines: &[&str]) -> Result<forge_post::Coolant, String> {
    let words = "coolant: \"flood\", \"mist\", \"through\" or \"off\"";
    let V::Str(c) = v else { return Err(words.into()) };
    let k = match c.as_str() {
        "flood" => forge_post::Coolant::Flood,
        "mist" => forge_post::Coolant::Mist,
        "through" => forge_post::Coolant::Through,
        "off" => forge_post::Coolant::Off,
        _ => return Err(words.into()),
    };
    for m in machines {
        if let Ok(mr) = lib.machine(m)
            && c != "off"
            && !mr.coolants.iter().any(|x| x == c)
        {
            return Err(format!(
                "coolant: the machine `{m}` has no {c} coolant (it has: {})",
                mr.coolants.join(", ")
            ));
        }
    }
    Ok(k)
}

fn line_of(src: &str, at: usize) -> usize {
    src[..at.min(src.len())].bytes().filter(|b| *b == b'\n').count() + 1
}

impl Cam {
    /// G4: S_end ⊆ (P ⊕ B_{tol}) ∪ L, L listed. In each band between the stock's and the part's
    /// heights: the stock's material region less the part's section grown by tol, exactly.
    fn leftover(&mut self) {
        let mut all_ok = true;
        for (si, s) in self.setups.iter().enumerate() {
            // a setup a later one continues (the part turned over) ends in that one: its stock,
            // turned, is where the later one starts, so G4 is decided at the chain's end
            if self.setups.iter().any(|t| t.from == Some(si)) {
                continue;
            }
            let part = &self.parts[s.part];
            // G4 grows the part by δ + ε: the stock the chain's ops were asked to leave (the
            // most of them), and the tolerance
            let mut chain = vec![si];
            while let Some(k) = self.setups[*chain.last().unwrap()].from {
                chain.push(k);
            }
            let delta = self
                .ops
                .iter()
                .filter(|o| chain.contains(&o.setup))
                .map(|o| o.leave)
                .fold(0.0, f64::max);
            let grow = delta + s.tol;
            // the lowest posted tip of the setup's ops (a setup continuing none: an earlier one,
            // turned over, could have cut from the other side); none if an op with a path was
            // not posted
            let below = if chain.len() == 1 {
                let mut d = f64::INFINITY;
                let mut all = true;
                for o in self.ops.iter().filter(|o| o.setup == si && !o.paths.is_empty()) {
                    all &= o.deepest.is_finite();
                    d = d.min(o.deepest);
                }
                if all && d.is_finite() { Some(d) } else { None }
            } else {
                None
            };
            // the smallest tool of the chain: half its cutting diameter
            let rmin = self
                .ops
                .iter()
                .filter(|o| chain.contains(&o.setup))
                .flat_map(|o| o.paths.iter().map(|p| 0.5 * self.tools[p.tool].tool.dc))
                .fold(None, |m: Option<f64>, r| Some(m.map_or(r, |m| m.min(r))))
                .filter(|r| *r > 0.0);
            let mut zs = s.ip.levels();
            for f in &part.faces {
                if let Some(forge_cam_geom::slab::Prism::Flat { z, .. }) = &f.prism {
                    zs.push(*z);
                }
            }
            if let Some(f) = &s.fixture {
                zs.push(f.jaw_top);
            }
            zs.retain(|z| *z >= s.ip.min[2] && *z <= s.ip.max[2]);
            zs.sort_by(|a, b| a.partial_cmp(b).unwrap());
            // exact: a band ends at the jaws' top exactly, so none straddles it
            zs.dedup();
            // each band is decided on its own (its material, the part's section, the offset and
            // the difference): on all cores (forge_math::par), the results kept in band order
            let mc = memo::context();
            let bands: Vec<(Vec<Leftover>, bool)> = forge_math::par::map(zs.len().saturating_sub(1), |bi| {
                mc.enter(|| {
                    let w = &zs[bi..bi + 2];
                    let mut ok = true;
                    let mut found_lo: Vec<Leftover> = Vec::new();
                    let zm = 0.5 * (w[0] + w[1]);
                    let Ok(Some(mat)) = s.ip.material(zm) else {
                        if s.ip.material(zm).is_err() {
                            ok = false;
                        }
                        return (found_lo, ok);
                    };
                    // the part's section for this band, and how far it may be grown. Its own, by
                    // δ + ε; or, where it has none (outside the part's heights) or none can be taken
                    // (a band thinner than the section's resolution at a face), a section at z′ just
                    // past either end, by √((δ + ε)² − dz²), dz the band's farthest height from z′: a
                    // point within that of (x, y, z′) ∈ P is within δ + ε of P (P ⊕ B is
                    // three-dimensional), whatever z′ is
                    let e = 0.5 * grow;
                    let mut tries = vec![(zm, grow)];
                    for zp in [w[0] - e, w[1] + e] {
                        let dz = (zp - w[0]).abs().max((zp - w[1]).abs());
                        let g2 = grow * grow - dz * dz;
                        if g2 > 0.0 {
                            tries.push((zp, (g2.sqrt() * (1.0 - 1e-12)).max(0.0)));
                        }
                    }
                    let mut found = None;
                    let mut failed = false;
                    for (zp, g) in tries {
                        match part.section(zp, 1e-5) {
                            Ok(sec) => {
                                if std::env::var("FORGE_CAM_DEBUG").is_ok() {
                                    eprintln!("G4 band {w:?}: section at {zp}, grown {g}");
                                }
                                found = Some((sec, g, zp));
                                break;
                            }
                            Err(forge_cam::section::SectionError::Empty) => {}
                            Err(e) => {
                                if std::env::var("FORGE_CAM_DEBUG").is_ok() {
                                    eprintln!("G4 at z {zp}: section {e:?}");
                                }
                                failed = true;
                            }
                        }
                    }
                    // the section at the band's own height, for the tool-radius reason
                    let own = found
                        .as_ref()
                        .and_then(|(sec, _, zp)| if *zp == zm { Some(sec.clone()) } else { None });
                    let left = match found {
                        Some((sec, g, _)) => match forge_cam_geom::offset::offset(&sec, -g) {
                            Ok((grown, _)) => forge_cam_geom::boolean::boolean(
                                &mat,
                                &forge_cam_geom::boolean::region_of(&grown),
                                forge_cam_geom::boolean::Op::Diff,
                            ),
                            Err(e) => Err(e),
                        },
                        None if failed => {
                            return (found_lo, false);
                        }
                        // no part at or near this height: all the material is left over
                        None => Ok(mat
                            .loops
                            .iter()
                            .map(|l| forge_cam_geom::offset::OLoop { segs: l.segs.clone() })
                            .collect()),
                    };
                    if let Err(e) = &left
                        && std::env::var("FORGE_CAM_DEBUG").is_ok()
                    {
                        eprintln!("G4 band {w:?}: {e:?}");
                    }
                    match left {
                        Ok(ls) if !ls.is_empty() => {
                            let bx = |ls: &[forge_cam_geom::offset::OLoop]| -> Vec<[f64; 4]> {
                                ls.iter()
                                    .map(|l| {
                                        let mut b = [
                                            f64::INFINITY,
                                            f64::INFINITY,
                                            f64::NEG_INFINITY,
                                            f64::NEG_INFINITY,
                                        ];
                                        for sg in &l.segs {
                                            for p in [sg.start(), sg.end()] {
                                                b = [
                                                    b[0].min(p.x),
                                                    b[1].min(p.y),
                                                    b[2].max(p.x),
                                                    b[3].max(p.y),
                                                ];
                                            }
                                            // an arc may bulge past its ends: its circle's box bounds it
                                            if let Seg::Arc { a, c, .. } = *sg {
                                                let r = ((a.x - c.x).ipow(2) + (a.y - c.y).ipow(2)).sqrt();
                                                b = [
                                                    b[0].min(c.x - r),
                                                    b[1].min(c.y - r),
                                                    b[2].max(c.x + r),
                                                    b[3].max(c.y + r),
                                                ];
                                            }
                                        }
                                        b
                                    })
                                    .collect()
                            };
                            // held by the fixture: under the jaws' top, and within the fixture's
                            // clearance of one of its pieces (where no tool may go)
                            let held = |b: &[f64; 4]| match &s.fixture {
                                Some(f) if w[1] <= f.jaw_top => f.boxes().iter().any(|(_, lo, hi)| {
                                    let c = f.clearance;
                                    b[0] <= hi[0] + c
                                        && b[2] >= lo[0] - c
                                        && b[1] <= hi[1] + c
                                        && b[3] >= lo[1] - c
                                        && w[0] <= hi[2] + c
                                        && w[1] >= lo[2] - c
                                }),
                                _ => false,
                            };
                            // held, by each loop's box; the rest classified as a region
                            let (hl, ul): (Vec<_>, Vec<_>) = ls
                                .into_iter()
                                .partition(|l| held(&bx(std::slice::from_ref(l))[0]));
                            let mut out: Vec<Reason> = vec![(bx(&hl), "held by fixture", None, None)];
                            if below.is_some_and(|d| w[1] <= d) {
                                out.push((bx(&ul), "below every tool tip", None, below));
                            } else {
                                match (rmin, &own) {
                                    (Some(r), Some(sec)) if !ul.is_empty() => {
                                        match tool_radius_split(&s.ip, sec, r, &ul) {
                                            Some((reach, not)) => {
                                                out.push((bx(&reach), "uncut", None, None));
                                                out.push((bx(&not), "tool radius", Some(r), None));
                                            }
                                            None => out.push((bx(&ul), "uncut", None, None)),
                                        }
                                    }
                                    _ => out.push((bx(&ul), "uncut", None, None)),
                                }
                            }
                            for (boxes, why, r, below) in out {
                                if !boxes.is_empty() {
                                    found_lo.push(Leftover {
                                        setup: si,
                                        z0: w[0],
                                        z1: w[1],
                                        boxes,
                                        why,
                                        r,
                                        below,
                                    });
                                }
                            }
                        }
                        Ok(_) => {}
                        Err(_) => ok = false,
                    }
                    (found_lo, ok)
                })
            });
            for (found_lo, ok) in bands {
                self.leftover.extend(found_lo);
                all_ok &= ok;
            }
        }
        self.leftover_done = all_ok;
    }

    fn call(&mut self, name: &str, f: &str, a: &BTreeMap<String, V>, dir: &Path) -> Result<V, String> {
        match f {
            "part" => {
                let file = get_str(a, "#0", None)?;
                let path = dir.join(&file);
                let src =
                    forge_dirs::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
                // the part's directory: where its imported files (STEP) and fonts are found
                let opts = || forge_lang::Options {
                    dir: path.parent().map(|p| p.to_path_buf()),
                    ..forge_lang::Options::default()
                };
                // a part the document engraves or slots: its anchors too, and the sketches cut
                // asked, so their frames come from this run, not two more (`frame_of`). Anchors
                // and asks are found after the part is built, from what it is: its body, props
                // and errors are the same. Any other part is run exactly as before
                let asks = self.frames.get(name).cloned().unwrap_or_default();
                let (run, _) = forge_lang::run(
                    &src,
                    forge_lang::Options {
                        anchors: !asks.is_empty(),
                        asks: asks.clone(),
                        ..opts()
                    },
                    Default::default(),
                );
                let prepared = if asks.is_empty() {
                    None
                } else {
                    forge_lang::query::prepare(&run, &asks).map(std::sync::Arc::new)
                };
                let holes = holes::hole_view(&src, opts());
                if !run.ok() {
                    return Err(format!(
                        "the part `{file}` does not build: {:?}",
                        run.errors.first()
                    ));
                }
                // the stock material: the machining doc's `material:` (stock is often not the
                // part's record), else the part's own; its group unless `group:` says otherwise
                let asked = match a.get("material") {
                    Some(V::Str(m)) => Some(m.clone()),
                    Some(_) => return Err("part: `material` must be a string".into()),
                    None => run.props.material.clone(),
                };
                let (material, mgroup, mut material_note) = self.stock_material(asked.as_deref(), dir);
                let group = match a.get("group") {
                    Some(V::Str(g)) => {
                        if mgroup.as_deref().is_some_and(|m| m != g) {
                            material_note.push_str(&format!(
                                "; group {g} given over the material's {}",
                                mgroup.clone().unwrap_or_default()
                            ));
                        }
                        g.clone()
                    }
                    Some(_) => return Err("part: `group` must be a string (ISO 513: P M K N S H)".into()),
                    None => mgroup.unwrap_or_default(),
                };
                // lint: a group alone leaves the generic defaults to the whole group (N: copper's
                // speeds among aluminium's), so they are far slower than the alloy's
                if material.is_none() && !group.is_empty() {
                    self.warnings.push(format!(
                        "part `{}` names only a material group ({group}): name the alloy (`material:`, a forge-material record such as \"6061-T6\") for realistic defaults; a tool with no maker data runs the whole group's slowest tenth",
                        file
                    ));
                }
                let body = run.body.ok_or("the part has no body")?;
                // the 2.5D lowering; a part outside it (spheres, revolved faces trimmed by other
                // curves) is lowered for 3-axis surfacing, those faces as supersets
                let faces = match forge_cam::lower::lower(&body) {
                    Ok(f) => f,
                    Err(e) => forge_cam::lower3d::lower_surfacing(&body)
                        .map(|x| x.0)
                        .map_err(|_| e.refusal("The part cannot be machined yet"))?,
                };
                let mut lo = [f64::INFINITY; 3];
                let mut hi = [f64::NEG_INFINITY; 3];
                for fc in &faces {
                    for k in 0..3 {
                        lo[k] = lo[k].min(fc.bbox[k].lo + fc.mu);
                        hi[k] = hi[k].max(fc.bbox[k].hi - fc.mu);
                    }
                }
                self.parts.push(PartIn {
                    src: src.clone(),
                    pdir: path.parent().map(|p| p.to_path_buf()).unwrap_or_default(),
                    hold: None,
                    turn_of: None,
                    pose_of: None,
                    tilt_of: None,
                    file,
                    faces,
                    faces_text: std::sync::OnceLock::new(),
                    holes,
                    bbox: (lo, hi),
                    stock: material.as_deref().map(|m| stock_of(m, &group, dir)),
                    group,
                    family: material.as_deref().and_then(|m| Self::stock_family(m, dir)),
                    hardness: material.as_deref().and_then(|m| Self::stock_hardness(m, dir)),
                    material,
                    material_note,
                    prepared,
                });
                Ok(V::Part(self.parts.len() - 1))
            }
            "machine" => {
                let n = get_str(a, "#0", None)?;
                self.lib.machine(&n).map_err(|e| e.to_string())?;
                if let Some(why) = machines::conflict(&self.lib, &n) {
                    return Err(why);
                }
                for w in machines::unchecked(&self.lib, &n) {
                    if !self.warnings.contains(&w) {
                        self.warnings.push(w);
                    }
                }
                Ok(V::Machine(n))
            }
            "tool" => {
                let id = get_str(a, "#0", None)?;
                let t = self.lib.tool(&id).map_err(|e| e.to_string())?.clone();
                let tn = get_num(a, "t", None)? as u32;
                let stickout = get_num(a, "stickout", Some(t.lcf + 5.0))?;
                let holder = match a.get("holder") {
                    Some(V::Str(h)) => Some(self.lib.holder(h).map_err(|e| e.to_string())?.clone()),
                    _ => None,
                };
                let shape = t
                    .shape(stickout, holder.as_ref())
                    .map_err(|e| tool_words(&id, &t, stickout, &e))?;
                self.tools.push(ToolUse {
                    t: tn,
                    tool: t,
                    holder: holder.map(|h| h.id),
                    stickout,
                    shape,
                    probe: false,
                });
                self.tool_asks.push(ask_of(a)?);
                Ok(V::Tool(self.tools.len() - 1))
            }
            "setup" => {
                let mut part = match a.get("#0") {
                    Some(V::Part(i)) | Some(V::Jaws(_, i)) => *i,
                    _ => return Err("setup(PART, ..)".into()),
                };
                // a later setup: the part turned over about x, as the earlier one left it
                let from = match a.get("from") {
                    None => None,
                    Some(V::Setup(k)) => {
                        if self.original(self.setups[*k].part) != part {
                            return Err("from: a setup of the same part".into());
                        }
                        Some(*k)
                    }
                    Some(_) => {
                        return Err("from: SETUP (the setup this one continues, the part turned over)".into());
                    }
                };
                let machine = match a.get("machine") {
                    Some(V::Machine(m)) => m.clone(),
                    _ => "generic-vmc3".into(),
                };
                // an indexed setup: on a machine with rotary axes, `up:` (or `rotary:`) has the
                // machine turn the part so the tool points along it (3+2, a 4th axis)
                let rdef = crate::machines::record(&machine).filter(|d| {
                    !d.kind.turns()
                        && d.joints
                            .iter()
                            .any(|j| j.ty == forge_machine::def::JointType::Rotary)
                });
                let indexing = match rdef {
                    Some(d) if a.contains_key("up") || a.contains_key("rotary") => {
                        Some(self.index_setup(d, part, a)?)
                    }
                    _ => {
                        if a.contains_key("rotary") {
                            return Err(format!(
                                "rotary: `{machine}` has no rotary axes to index (a trunnion, a 4th axis): drop rotary:, or choose such a machine"
                            ));
                        }
                        if matches!(a.get("up"), Some(V::Tuple(_))) {
                            return Err(format!(
                                "up: a direction tilts the part off the machine's axes: `{machine}` has no rotary axes to hold it there. Choose a machine with them (machine: \"haas-umc-750\", a trunnion, or a 4th axis), or give up: an axis word (\"+x\", \"-y\", ..: a quarter turn, the part refixtured)"
                            ));
                        }
                        None
                    }
                };
                // a side-face setup: the part posed so that its `up:` points up the spindle,
                // turned `spin:` about it (a quarter turn each 90); else, after another setup,
                // turned over about x as before
                let pose = match (a.get("up"), a.get("spin")) {
                    _ if indexing.is_some() => None,
                    (None, None) => None,
                    (up, _) => {
                        let up = match up {
                            None => [0, 0, 1],
                            Some(V::Str(w)) => forge_cam::pose::axis(w).ok_or_else(|| {
                                format!("up: \"{w}\": the part's axis that points up the spindle, one of \"+x\", \"-x\", \"+y\", \"-y\", \"+z\", \"-z\"")
                            })?,
                            Some(_) => return Err("up: \"+x\", \"-x\", \"+y\", \"-y\", \"+z\" or \"-z\" (quoted)".into()),
                        };
                        let deg = get_num(a, "spin", Some(0.0))?;
                        let q = deg / 90.0;
                        if q.fract() != 0.0 {
                            return Err(format!(
                                "spin: {deg}: a whole number of quarter turns (0, 90, 180, 270)"
                            ));
                        }
                        Some(forge_cam::pose::from_up(up, q as i32))
                    }
                };
                let original = part;
                if let Some(ix) = &indexing {
                    part = self.tilted_part(part, ix.turn)?;
                } else if let Some(r) = pose {
                    part = self.posed_part(part, r)?;
                } else if let Some(k) = from {
                    let prev = &self.parts[self.setups[k].part];
                    if prev.pose_of.is_some() {
                        return Err(
                            "setup(.., from:): the setup it continues is posed (up:, spin:); say how the part sits here with up: (and spin:)"
                                .into(),
                        );
                    }
                    // turned over: from the part as modelled, turned; from it turned, back
                    part = if prev.turn_of.is_some() {
                        original
                    } else {
                        self.turned_part(part)?
                    };
                }
                // what the earlier setup left, in this setup's frame
                let carried = from.filter(|_| indexing.is_none()).map(|k| {
                    let prev = &self.parts[self.setups[k].part];
                    let here = &self.parts[part];
                    if prev.turn_of.is_none() && prev.pose_of.is_none() && here.turn_of.is_some() {
                        // as before: turned over from the part as modelled
                        self.setups[k].ip.turned(here.h())
                    } else {
                        let m = self.ip_modelled(k);
                        match (here.turn_of, here.pose_of) {
                            (Some(o), _) => m.turned(self.parts[o].h()),
                            (_, Some((_, r))) => m.rotated(&r),
                            _ => m,
                        }
                    }
                });
                // an indexed setup's stock and workholding are given as they sit on the table,
                // in the part's frame as modelled; this setup sees them turned
                let (plo, phi) = if indexing.is_some() {
                    self.parts[original].bbox
                } else {
                    self.parts[part].bbox
                };
                if indexing.is_some() {
                    if matches!(
                        a.get("stock"),
                        Some(V::Stock(StockSpec::Round { .. } | StockSpec::Solid(_)))
                    ) {
                        return Err("stock: an indexed setup takes a box stock (box(margin: ..) or box(min:, max:)) in this release: a bar or a modelled stock is not turned onto the tilted frame yet".into());
                    }
                    if a.contains_key("at") {
                        return Err("at: an indexed setup's work offset is computed from the machine record's pivots at its rotary values (its result's `at`): drop at:".into());
                    }
                }
                let mut shape: Option<Region> = None;
                let stock_kind = match a.get("stock") {
                    Some(V::Stock(StockSpec::Round { id: Some(_), .. })) => "tube",
                    Some(V::Stock(StockSpec::Round { .. })) => "cylinder",
                    Some(V::Stock(StockSpec::Solid(_))) => "solid",
                    _ => "box",
                };
                let stock = match a.get("stock") {
                    None if from.is_some() && indexing.is_some() => {
                        let k = from.expect("from");
                        self.part_stock(k)?
                    }
                    None if from.is_some() => {
                        let ip = carried.clone().expect("from");
                        Stock {
                            min: ip.min,
                            max: ip.max,
                        }
                    }
                    Some(V::Stock(StockSpec::Margin(m, below))) => Stock {
                        min: [plo[0] - m[0], plo[1] - m[1], plo[2] - below],
                        max: [phi[0] + m[0], phi[1] + m[1], phi[2] + m[2]],
                    },
                    Some(V::Stock(StockSpec::Box { min, max })) => Stock { min: *min, max: *max },
                    Some(V::Stock(spec @ (StockSpec::Round { .. } | StockSpec::Solid(_)))) => {
                        let (st, outline) = self.shaped_stock(part, spec, dir)?;
                        shape = Some(outline);
                        st
                    }
                    None => Stock { min: plo, max: phi },
                    _ => return Err("stock: box(..), cylinder(..), tube(..) or solid(..)".into()),
                };
                // a derived origin (from the stock's box) is snapped to the 0.001 mm grid every
                // metric dialect posts on (3 or 4 decimals): a coordinate exact in the part's
                // frame (the stock's bottom, a floor) then posts exact; off the grid it posted
                // rounded, up to half a step to the wrong side of it. A stated origin is the
                // user's, kept as given.
                let snap = |v: [f64; 3]| v.map(|x| (x * 1000.0).round() / 1000.0);
                // an indexed setup: the stock as given (in the part's frame) turned, its box
                let part_stock = stock;
                let stock = match &indexing {
                    Some(ix) => turned_box(&ix.turn, part_stock),
                    None => stock,
                };
                let origin = match a.get("origin") {
                    Some(V::Str(s)) if s == "top-center" => snap([
                        0.5 * (stock.min[0] + stock.max[0]),
                        0.5 * (stock.min[1] + stock.max[1]),
                        stock.max[2],
                    ]),
                    Some(V::Str(s)) if s == "top-corner" => snap([stock.min[0], stock.min[1], stock.max[2]]),
                    Some(v) => tuple3(v)
                        .ok_or("origin: \"top-center\", \"top-corner\" or (x, y, z) in the part's frame")?,
                    None => snap([
                        0.5 * (stock.min[0] + stock.max[0]),
                        0.5 * (stock.min[1] + stock.max[1]),
                        stock.max[2],
                    ]),
                };
                let vise = match a.get("fixture") {
                    Some(V::Vise(v)) => Some(v.name.clone()),
                    _ => None,
                };
                let fixture = match a.get("fixture") {
                    None => self.parts[part].hold.clone(),
                    Some(V::Vise(v)) => {
                        let v = v.clone();
                        let clamp = v
                            .clamp
                            .ok_or("fixture: vise(.., clamp: MM): how much of the stock the jaws grip")?;
                        match self.vise_record(&v.name)? {
                            Some(r) => Some(library_vise(&v, &r, &part_stock, clamp)?),
                            None => {
                                let size = self.vise_size(&v.name)?;
                                Some(
                                    forge_cam::fixture::vise(
                                        &v.name,
                                        size,
                                        &part_stock,
                                        v.axis,
                                        clamp,
                                        v.parallel,
                                        v.clearance,
                                    )
                                    .map_err(|e| format!("fixture: {e}"))?,
                                )
                            }
                        }
                    }
                    Some(V::Hold(h)) => {
                        let h = h.clone();
                        Some(self.hold_fixture(&h, dir)?)
                    }
                    Some(V::Jaws(j, _)) => {
                        if from.is_none() {
                            return Err("fixture: soft jaws hold the part as an earlier setup left it: give `from: SETUP`".into());
                        }
                        Some(self.jaws[*j].fixture.clone())
                    }
                    Some(_) => {
                        return Err(
                            "fixture: vise(\"NAME\", across:, clamp:), workholding(\"NAME\", at:, turn:), or soft jaws"
                                .into(),
                        );
                    }
                };
                // an indexed setup: the workholding as it sits on the table, turned (each piece's box
                // turned, its box: more than the piece, never less), and the work offset and the
                // placement on the table from the machine record
                let (fixture, index) = match indexing {
                    Some(mut ix) => {
                        let turned = match &fixture {
                            Some(f) => Some(turned_fixture(f, &ix.turn)?),
                            None => None,
                        };
                        ix.part_stock = part_stock;
                        ix.part_fixture = fixture;
                        (turned, Some(ix))
                    }
                    None => (fixture, None),
                };
                let (at, index) = match index {
                    Some(mut ix) => {
                        let (shift, at, at_traori) =
                            index_place(rdef.expect("indexed on a record"), &ix, origin)?;
                        ix.shift = shift;
                        ix.at_traori = at_traori;
                        (Some(at), Some(ix))
                    }
                    None => (
                        match a.get("at") {
                            None => None,
                            Some(v) => Some(
                                tuple3(v).ok_or("at: (x, y, z), the WCS origin in machine coordinates")?,
                            ),
                        },
                        None,
                    ),
                };
                let clear = stock.max[2] + get_num(a, "clear", Some(10.0))?;
                let retract = stock.max[2] + get_num(a, "retract", Some(3.0))?;
                self.setups.push(SetupIn {
                    name: name.into(),
                    part,
                    machine,
                    stock,
                    origin,
                    wcs: match get_num(a, "wcs", Some(0.0))? {
                        w if w.fract() == 0.0 && (0.0..=5.0).contains(&w) => w as u32,
                        w => {
                            return Err(format!(
                                "BadWcs: `wcs: {w}` is the work offset's number from 0 (G54) to 5 (G59). SetArg wcs: 0"
                            ));
                        }
                    },
                    at,
                    tol: get_limit(a, "tol", 0.01, 0.5)?,
                    clearance: get_limit(a, "clearance", 0.1, 1000.0)?,
                    heights: Heights { clear, retract },
                    ip: match from {
                        // what the earlier setup provably cleared, turned over, inside this stock
                        Some(_) if a.get("stock").is_none() => carried.clone().expect("from"),
                        _ => match &shape {
                            Some(o) => forge_cam::stock::InProcess::shaped(stock.min, stock.max, o)?,
                            None => forge_cam::stock::InProcess::new(stock.min, stock.max),
                        },
                    },
                    stock_kind,
                    fixture,
                    index,
                    vise,
                    from,
                    fkey: std::sync::OnceLock::new(),
                    ffaces: std::sync::OnceLock::new(),
                });
                Ok(V::Setup(self.setups.len() - 1))
            }
            "facing" | "contour" | "pocket" | "clear" | "adaptive" | "drill" | "engrave" | "slot"
            | "thread_mill" | "edge_break" | "bore" | "parallel" | "waterline" | "zlevel" | "pencil"
            | "scallop" | "rest" | "steep_shallow" | "spiral" | "radial" | "ramping" | "flat" => {
                self.op(name, f, a)
            }
            "soft_jaw" => self.soft_jaw(name, a),
            "probe" => {
                let id = get_str(a, "#0", None)?;
                let tn = get_num(a, "t", None)?;
                if tn.is_nan() || tn < 1.0 || tn.fract() != 0.0 {
                    return Err("t: the probe's tool number, a whole number from 1".into());
                }
                let body = match a.get("body") {
                    Some(V::Tuple(rows)) => rows
                        .iter()
                        .map(|r| tuple3(r).map(|v| (v[0], v[1], v[2])))
                        .collect::<Option<Vec<_>>>()
                        .ok_or("body: rings [(r, from, to), ...] above the mounting face")?,
                    Some(_) => return Err("body: rings [(r, from, to), ...] above the mounting face".into()),
                    None => Vec::new(),
                };
                let g = probing::ProbeGeom {
                    ball: get_num(a, "ball", None)?,
                    length: get_num(a, "length", None)?,
                    stem: get_num(a, "stem", None)?,
                    body,
                };
                let tu = probing::tool_use(&id, tn as u32, &g, format!("device `{id}`"))
                    .map_err(|e| format!("probe `{id}`: {e}"))?;
                self.tools.push(tu);
                Ok(V::Tool(self.tools.len() - 1))
            }
            "probe_wcs" | "inspect" => self.probe_op(name, f, a),
            "program" => {
                // the prefetch pass posts nothing (a program's value is 0 either way)
                if self.prefetch.is_some() {
                    return Ok(V::Num(0.0));
                }
                let su: Vec<usize> = match a.get("#0") {
                    Some(V::Setup(i)) => vec![*i],
                    Some(V::Tuple(t)) => t
                        .iter()
                        .filter_map(|v| if let V::Setup(i) = v { Some(*i) } else { None })
                        .collect(),
                    _ => return Err("program(SETUP or [SETUPS], post: \"fanuc\", number: N)".into()),
                };
                let post = get_str(a, "post", None).or_else(|_| -> Result<String, String> {
                    Ok(self
                        .lib
                        .machine(&self.setups[su[0]].machine)
                        .map(|m| m.control.clone())
                        .unwrap_or_else(|_| "fanuc".into()))
                })?;
                let number = get_num(a, "number", Some(1000.0))? as u32;
                // `ops:`: some ops of its setups, not all (each must be one of theirs)
                let sel: Option<Vec<usize>> = match a.get("ops") {
                    None => None,
                    Some(v) => {
                        let vs: Vec<&V> = match v {
                            V::Tuple(t) => t.iter().collect(),
                            v => vec![v],
                        };
                        let mut ids = vec![];
                        for v in vs {
                            match v {
                                V::Op(i) if su.contains(&self.ops[*i].setup) => ids.push(*i),
                                V::Op(i) => {
                                    return Err(format!(
                                        "ops: `{}` is an op of setup `{}`, which this program does not post",
                                        self.ops[*i].name, self.setups[self.ops[*i].setup].name
                                    ));
                                }
                                _ => return Err("ops: an op or a list of ops of the program's setups".into()),
                            }
                        }
                        Some(ids)
                    }
                };
                let digits = |k: &str, most: f64| -> Result<Option<u32>, String> {
                    match a.get(k) {
                        None => Ok(None),
                        Some(V::Num(x)) if x.fract() == 0.0 && *x >= 0.0 && *x <= most => Ok(Some(*x as u32)),
                        Some(_) => Err(format!("`{k}` must be a whole number from 0 to {most}")),
                    }
                };
                let coolant = match a.get("coolant") {
                    None => None,
                    Some(v) => {
                        let ms: Vec<&str> = su.iter().map(|&si| self.setups[si].machine.as_str()).collect();
                        Some(coolant_of(v, &self.lib, &ms)?)
                    }
                };
                let inch = match a.get("units") {
                    None => false,
                    Some(V::Str(u)) if u == "mm" => false,
                    Some(V::Str(u)) if u == "inch" => true,
                    Some(_) => return Err("units: \"mm\" or \"inch\"".into()),
                };
                let opts = PostOpts {
                    decimals: digits("decimals", 6.0)?,
                    feed_decimals: digits("feed_decimals", 4.0)?,
                    coolant,
                    inch,
                };
                // `split: "setup"`: one program per setup, `NAME/SETUP`, numbered on from `number`
                match a.get("split") {
                    None => {
                        let out = self.post(name, &su, sel.as_deref(), &post, number, &opts);
                        self.programs.push(out);
                    }
                    Some(V::Str(x)) if x == "setup" => {
                        for (k, &si) in su.iter().enumerate() {
                            let sname = self.setups[si].name.clone();
                            let mut out = self.post(
                                &format!("{name}/{sname}"),
                                &[si],
                                sel.as_deref(),
                                &post,
                                number + k as u32,
                                &opts,
                            );
                            out.setup = Some(sname);
                            self.programs.push(out);
                        }
                    }
                    Some(_) => return Err("split: \"setup\" (one program per setup)".into()),
                }
                Ok(V::Num(0.0))
            }
            _ => Err(format!(
                "`{f}` is not a machining built-in (part, machine, tool, setup, facing, contour, pocket, drill, engrave, thread_mill, edge_break, parallel, waterline, zlevel, pencil, scallop, rest, steep_shallow, spiral, radial, ramping, flat, program, box)"
            )),
        }
    }

    /// A workholding device placed by its model (`workholding("NAME", at:, turn:)`): a record of
    /// the library (built in, or the project's `cam/workholding/*.toml`) whose bodies are a
    /// maker's model (`model`), the user's own file (`model_file`: a STEP, IGES or `.fg` beside
    /// the document, compiled to the checker's faces here, once per content), or a custom
    /// record's own boxes (the user's description of it). Checked against those, never a stand-in.
    fn hold_fixture(&mut self, h: &HoldSpec, dir: &Path) -> Result<forge_cam::fixture::Fixture, String> {
        let r = match self.wh.get(&h.name) {
            Ok(r) => r.clone(),
            Err(forge_workholding::WhError::Unknown { near, .. }) => {
                return Err(format!(
                    "workholding(\"{}\"): no such device in the workholding library; near: {}",
                    h.name,
                    near.join(", ")
                ));
            }
            Err(e) => return Err(format!("workholding(\"{}\"): {e:?}", h.name)),
        };
        let pose = forge_workholding::Pose::quarter_z(h.quarters, h.at);
        let placed = if let Some(mn) = r.words.get("model") {
            let m = forge_workholding::model::get(mn)
                .ok_or_else(|| format!("workholding(\"{}\"): its model `{mn}` is not built in", h.name))?;
            forge_workholding::mill::model_fixture(&h.name, &r, m, &pose)
        } else if let Some(file) = r.words.get("model_file") {
            let m = self.import_model(&r, file, dir)?;
            forge_workholding::mill::model_fixture(&h.name, &r, m, &pose)
        } else if r.kind == forge_workholding::Kind::Custom {
            forge_workholding::mill::custom(&h.name, &r, &pose, vec![])
        } else {
            return Err(format!(
                "workholding(\"{}\"): a {} with no model of its bodies: give its record model_file = \"PATH\" (a STEP, IGES or .fg of it), or name a vise with vise(..)",
                h.name,
                r.kind.name()
            ));
        }
        .map_err(|e| format!("fixture: {e}"))?;
        let f = forge_cam::fixture::Fixture::from_workholding(&placed, 0, h.clearance);
        for e in &f.enveloped {
            let w = format!("workholding(\"{}\"): {e}: checked against its envelope", h.name);
            if !self.warnings.contains(&w) {
                self.warnings.push(w);
            }
        }
        Ok(f)
    }

    /// The user's own model of a device (`model_file`, beside the document), compiled to the
    /// checker's faces: once per content (its sha256 names it), kept for the run, and written
    /// beside the document (`cam/workholding/.compiled/SHA-cV.txt`, V the compiler's version, with
    /// the drawn mesh as `.stl`) so the next run reads it. A `.fg` is named by its own text: a
    /// file it reads changed under it is not seen until its text changes. Its
    /// solids are one rigid body (a custom fixture does not move; a device that does is a maker's
    /// model with its bodies said, data/models.toml).
    fn import_model(
        &mut self,
        r: &forge_workholding::Record,
        file: &str,
        dir: &Path,
    ) -> Result<&'static forge_workholding::model::Model, String> {
        let path = dir.join(file);
        let bytes = forge_dirs::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        if bytes.starts_with(b"version https://git-lfs.github.com/spec/") {
            return Err(format!(
                "{}: a Git LFS pointer, not the model: git lfs pull it",
                path.display()
            ));
        }
        let mut hsh = forge_git::hash::Sha256::new();
        hsh.update(&bytes);
        let sha: String = hsh.finish().iter().map(|b| format!("{b:02x}")).collect();
        let name = format!("file-{sha}");
        if let Some(m) = forge_workholding::model::get(&name) {
            return Ok(m);
        }
        let rot =
            forge_workholding::model::parse_rot(r.words.get("model_rot").map_or("x,y,z", |s| s.as_str()))
                .ok_or_else(|| format!("{}: model_rot as `x,-z,y`", r.name))?;
        let role = match r.kind {
            forge_workholding::Kind::FixturePlate => forge_workholding::Role::Plate,
            _ => forge_workholding::Role::Other,
        };
        let spec = forge_workholding::model::Model {
            name: name.clone(),
            opening: 0.0,
            groups: vec![forge_workholding::model::Group {
                name: "fixture".into(),
                role,
                moves: forge_workholding::model::Moves::Fixed,
                min: [0.0; 3],
                max: [0.0; 3],
                tight_min: [0.0; 3],
                tight_max: [0.0; 3],
                mesh: String::new(),
                solids: vec![],
            }],
            check: "",
            step: file.to_string(),
            sha256: sha.clone(),
            how: format!(
                "{file}: the user's own model of {} (sha256 {sha}), compiled while running",
                r.name
            ),
            rot,
            origin: [0.0; 3],
            chord: 0.02,
        };
        // named by the content and the compiler's version, so a cached file is only ever the
        // compile of these very bytes by this very compiler; one that does not read is compiled
        // again, never used
        let stem = format!("{sha}-c{}", forge_workholding_builder::compile::VERSION);
        let cdir = dir.join("cam").join("workholding").join(".compiled");
        let (cache, stl) = (cdir.join(format!("{stem}.txt")), cdir.join(format!("{stem}.stl")));
        let cached = forge_dirs::fs::read_to_string(&cache)
            .ok()
            .filter(|t| forge_cam::fixture_model::read(t).is_ok());
        let text = match cached {
            Some(t) => t,
            None => {
                let cs = forge_workholding_builder::compile::Spec {
                    rot,
                    origin: [0.0; 3],
                    groups: vec![],
                    chord: spec.chord,
                };
                let c = if file.ends_with(".fg") {
                    let src = String::from_utf8(bytes).map_err(|_| format!("{file}: not text"))?;
                    let (run, _) = forge_lang::run(
                        &src,
                        forge_lang::Options {
                            dir: path.parent().map(Path::to_path_buf),
                            ..forge_lang::Options::default()
                        },
                        Default::default(),
                    );
                    let body = run
                        .body
                        .as_ref()
                        .ok_or_else(|| format!("{file}: it does not build: {:?}", run.errors.first()))?;
                    forge_workholding_builder::compile::compile_bodies(&[body], &cs)
                } else {
                    forge_workholding_builder::compile::compile(&bytes, &cs)
                }
                .map_err(|e| format!("{file}: {e}"))?;
                // kept for the next run with its drawn mesh beside it; a project that cannot be
                // written to (read-only, a page without files) compiles again next time, and
                // says so: the run's result does not depend on it
                let kept = forge_dirs::fs::create_dir_all(&cdir)
                    .and_then(|_| forge_dirs::fs::write(&cache, &c.text))
                    .and_then(|_| match c.stl.first() {
                        Some((_, b)) => forge_dirs::fs::write(&stl, b),
                        None => Ok(()),
                    });
                if let Err(e) = kept {
                    let w = format!(
                        "{file}: its compiled faces could not be kept ({e}): it is compiled again on the next run"
                    );
                    if !self.warnings.contains(&w) {
                        self.warnings.push(w);
                    }
                }
                c.text
            }
        };
        // the drawn mesh is the same compile's (drawn = checked), where it was kept
        let mut spec = spec;
        if forge_dirs::fs::is_file(&stl) {
            spec.groups[0].mesh = stl.to_string_lossy().into_owned();
        }
        forge_cam::fixture_model::read(&text).map_err(|e| format!("{file}: {e}"))?;
        forge_workholding::model::register(spec, text).map_err(|e| format!("{file}: {e:?}"))
    }

    /// The vise a document names: the workholding library's record (a vise or a self-centring
    /// vise), an old forge-tooling name resolved to its library successor (with a warning
    /// saying so), or None when only the old forge-tooling record knows the name (its boxes:
    /// no body under the bed, no table plane; warned).
    fn vise_record(&mut self, name: &str) -> Result<Option<forge_workholding::Record>, String> {
        use forge_workholding::Kind;
        let is_vise = |r: &forge_workholding::Record| matches!(r.kind, Kind::Vise | Kind::SelfCentring);
        if let Ok(r) = self.wh.get(name) {
            if !is_vise(r) {
                return Err(format!(
                    "vise(\"{name}\"): `{name}` is a {}, not a vise",
                    r.kind.name()
                ));
            }
            return Ok(Some(r.clone()));
        }
        if let Some(r) = successor(&self.wh, name) {
            let to = &r.name;
            let w = if r.standin {
                format!(
                    "vise(\"{name}\") is now the workholding library's {to}: the same jaws and opening, with its body down to the table. It's a stand-in: measure your vise."
                )
            } else {
                format!(
                    "vise(\"{name}\") is now {to}, {}: its bodies are the maker's own model of it, so the clearance checks are against the real vise and not boxes. Its jaws are {} mm wide and {} high and open to {}; name a vise yourself to hold the part another way.",
                    r.product,
                    r.get("jaw_width").unwrap_or(f64::NAN),
                    r.get("jaw_height").unwrap_or(f64::NAN),
                    r.get("max_opening").unwrap_or(f64::NAN),
                )
            };
            if !self.warnings.contains(&w) {
                self.warnings.push(w);
            }
            return Ok(Some(r.clone()));
        }
        match self.lib.vise(name) {
            Ok(_) => {
                let w = format!(
                    "vise(\"{name}\"): an old forge-tooling record (boxes for the jaws and a {} mm bed slab, no body under it, no table plane): give a workholding library vise (forgecad workholding list vise)",
                    self.lib.vise(name).map(|v| v.bed_depth).unwrap_or(f64::NAN)
                );
                if !self.warnings.contains(&w) {
                    self.warnings.push(w);
                }
                Ok(None)
            }
            Err(_) => {
                let near = match self.wh.get(name) {
                    Err(forge_workholding::WhError::Unknown { near, .. }) => near,
                    _ => vec![],
                };
                Err(format!(
                    "vise(\"{name}\"): no such vise in the workholding library; near: {}",
                    near.join(", ")
                ))
            }
        }
    }

    /// The vise's sizes as forge-cam's soft jaws take them: from a library record (the bed's
    /// depth is the body under it: height less the jaws), or from the old record.
    fn vise_size(&mut self, name: &str) -> Result<forge_cam::fixture::ViseSize, String> {
        match self.vise_record(name)? {
            Some(r) => {
                let g = |k: &str| r.get(k).map_err(|e| format!("vise(\"{name}\"): {e}"));
                let jh = g("jaw_height")?;
                Ok(forge_cam::fixture::ViseSize {
                    jaw_width: g("jaw_width")?,
                    jaw_height: jh,
                    jaw_thickness: g("jaw_thickness")?,
                    max_opening: g("max_opening")?,
                    bed_depth: g("height")? - jh,
                })
            }
            None => {
                let l = self.lib.vise(name).map_err(|e| format!("{e:?}"))?;
                Ok(forge_cam::fixture::ViseSize {
                    jaw_width: l.jaw_width,
                    jaw_height: l.jaw_height,
                    jaw_thickness: l.jaw_thickness,
                    max_opening: l.max_opening,
                    bed_depth: l.bed_depth,
                })
            }
        }
    }

    /// Soft jaws for the part as setup `from:` left it, turned over: the pocket is what the jaw
    /// tool cuts of the part's sections in the grip band grown by `fit`; refused unless the
    /// part, and everything `from:` left in the band, seats in it, and the seat carries at least
    /// `min_contact` (default a quarter of the part's largest section).
    fn soft_jaw(&mut self, name: &str, a: &BTreeMap<String, V>) -> Result<V, String> {
        let v = match a.get("#0") {
            Some(V::Vise(v)) => v.clone(),
            _ => return Err("soft_jaw(vise(NAME, across:), blank:, from: SETUP, grip:, fit:, tool:)".into()),
        };
        let k = match a.get("from") {
            Some(V::Setup(k)) => *k,
            _ => return Err("soft_jaw(.., from: SETUP): the setup whose result the jaws hold".into()),
        };
        let tool_r = match a.get("tool") {
            Some(V::Tool(t)) => 0.5 * self.tools[*t].tool.dc,
            _ => return Err("soft_jaw(.., tool: TOOL): the tool that cuts the jaws' pocket".into()),
        };
        let vsize = self.vise_size(&v.name)?;
        let bl = self
            .lib
            .jaw_blank(&get_str(a, "blank", None)?)
            .map_err(|e| format!("{e:?}"))?
            .clone();
        let grip = get_num(a, "grip", None)?;
        let fit = get_num(a, "fit", Some(0.02))?;
        let relief = match a.get("relief") {
            None => false,
            Some(V::Str(x)) if x == "corners" => true,
            Some(_) => {
                return Err(
                    "relief: \"corners\" (a relief of the tool's radius at each of the part's corners)"
                        .into(),
                );
            }
        };
        let orig = self.setups[k].part;
        let tp = self.turned_part(orig)?;
        let part = &self.parts[tp];
        let h = part.h();
        let (seat, top) = (part.bbox.0[2], part.bbox.0[2] + grip);
        // the band's sub-bands: between the part's flat faces' heights and the levels of the
        // stock the earlier setup left (turned)
        let mut zs = vec![seat, top];
        for f in &part.faces {
            if let Some(forge_cam_geom::slab::Prism::Flat { z, .. }) = &f.prism
                && *z > seat
                && *z < top
            {
                zs.push(*z);
            }
        }
        for z in self.setups[k].ip.levels() {
            if h - z > seat && h - z < top {
                zs.push(h - z);
            }
        }
        zs.sort_by(|a, b| a.partial_cmp(b).unwrap());
        zs.dedup_by(|a, b| (*a - *b).abs() < 1e-9);
        // the jaws grip what the earlier setup left in the band (it contains the part, and the
        // true stock): its proven material, turned over
        let mut band = vec![];
        for w in zs.windows(2) {
            let zm = 0.5 * (w[0] + w[1]);
            let m = self.setups[k]
                .ip
                .material(h - zm)
                .map_err(|e| {
                    format!(
                        "soft_jaw: the stock {} left at z {:.3}: {e}",
                        self.setups[k].name,
                        h - zm
                    )
                })?
                .ok_or_else(|| {
                    format!(
                        "soft_jaw: nothing to grip at z {:.3} of {}",
                        h - zm,
                        self.setups[k].name
                    )
                })?;
            band.push(forge_cam::stock::mirror_y(&m));
        }
        let part = &self.parts[tp];
        // reliefs: a disk of the jaw tool's radius at each convex corner of the part's sections
        // in the band and of what the earlier setup left there
        let mut relief_at = vec![];
        if relief {
            for w in zs.windows(2) {
                let zm = 0.5 * (w[0] + w[1]);
                if let Ok(sec) = part.section(zm, 1e-5) {
                    relief_at.extend(forge_cam::fixture::corners(&sec));
                }
            }
            for b in &band {
                relief_at.extend(forge_cam::fixture::corners(b));
            }
            relief_at.sort_by(|a, b| (a.x, a.y).partial_cmp(&(b.x, b.y)).unwrap());
            relief_at.dedup();
        }
        let height = part.bbox.1[2] - part.bbox.0[2];
        let sj = forge_cam::fixture::soft_jaws(
            name,
            vsize,
            forge_cam::fixture::BlankSize {
                width: bl.width,
                height: bl.height,
                thickness: bl.thickness,
            },
            v.axis,
            &band,
            seat,
            grip,
            height,
            fit,
            tool_r,
            &relief_at,
            v.clearance,
        )
        .map_err(|e| format!("soft_jaw: {e}"))?;
        // the jaws' pocket is the part's own faces; the vise under them is its sizes' boxes
        // (the soft-jaw path does not place a model yet): a vise that has a model says so, each
        // body that stands in for its real one named
        let mut sj = sj;
        if let Ok(Some(r)) = self.vise_record(&v.name)
            && let Some(m) = r.words.get("model")
        {
            for f in [&mut sj.fixture, &mut sj.hold] {
                for (n, _) in &f.pieces {
                    if !n.contains("soft jaw") {
                        let e = format!(
                            "{n}: soft jaws on a model vise stand on its sizes' box, not the model {m}"
                        );
                        if !f.enveloped.contains(&e) {
                            f.enveloped.push(e);
                        }
                    }
                }
            }
            let w = format!(
                "soft_jaw(vise(\"{}\")): the jaws' pocket is checked exactly, but the vise under them is its sizes' boxes, not its model {m} (soft jaws on a model vise are not placed by the model yet)",
                v.name
            );
            if !self.warnings.contains(&w) {
                self.warnings.push(w);
            }
        }
        // nothing the earlier setup left above the part's top may lie in the blank: turned over,
        // it would be inside the jaws below the seat, where the part could not go down
        // (softJaw_needs_grip)
        {
            let ip = &self.setups[k].ip;
            let top_k = h - seat;
            let b = sj.block;
            let blank = forge_cam_geom::region::Region {
                loops: vec![forge_cam_geom::region::Loop {
                    segs: {
                        let pt = |x: f64, y: f64| forge_cam_geom::region::p2(x, y);
                        let (a, bb, c, d) = (
                            pt(b.min[0], b.min[1]),
                            pt(b.max[0], b.min[1]),
                            pt(b.max[0], b.max[1]),
                            pt(b.min[0], b.max[1]),
                        );
                        vec![
                            Seg::Line { a, b: bb },
                            Seg::Line { a: bb, b: c },
                            Seg::Line { a: c, b: d },
                            Seg::Line { a: d, b: a },
                        ]
                    },
                }],
            };
            let mut zs: Vec<f64> = ip.levels().into_iter().filter(|z| *z >= top_k).collect();
            zs.insert(0, top_k);
            zs.sort_by(|a, b| a.partial_cmp(b).unwrap());
            zs.dedup();
            for w in zs.windows(2) {
                let zm = 0.5 * (w[0] + w[1]);
                let m = ip
                    .material(zm)
                    .map_err(|e| format!("soft_jaw: the stock {} left: {e}", self.setups[k].name))?;
                if let Some(m) = m {
                    let inside = forge_cam_geom::boolean::boolean(
                        &forge_cam::stock::mirror_y(&m),
                        &blank,
                        forge_cam_geom::boolean::Op::Inter,
                    )
                    .map_err(|e| format!("soft_jaw: {e:?}"))?;
                    if !inside.is_empty() {
                        return Err(format!(
                            "soft_jaw: `{}` leaves stock above the part's top (z {:.3} to {:.3}, its frame), which would sit in the jaws below the seat: face it to z {top_k:.3} in `{}` (facing(.., to: {top_k:.3}))",
                            self.setups[k].name, w[0], w[1], self.setups[k].name
                        ));
                    }
                }
            }
        }
        let largest = band.iter().map(forge_cam::fixture::area).fold(0.0, f64::max);
        let min_contact = get_num(a, "min_contact", Some(0.25 * largest))?;
        if sj.contact < min_contact {
            return Err(format!(
                "soft_jaw: the part's seat in the jaws is {:.1} mm², under the {min_contact:.1} mm² asked: grip where the part is wider, or a lower min_contact",
                sj.contact
            ));
        }
        let b = sj.block;
        let (jaw_material, jaw_group, jaw_note) = {
            let (m, g, n) = self.stock_material(Some(&bl.material), Path::new("."));
            (m, g.unwrap_or_default(), format!("the jaw blank's: {n}"))
        };
        self.parts.push(PartIn {
            src: String::new(),
            pdir: Default::default(),
            hold: Some(sj.hold.clone()),
            turn_of: None,
            pose_of: None,
            tilt_of: None,
            file: format!("{name} (soft jaws, {})", bl.name),
            faces: sj.part.clone(),
            faces_text: std::sync::OnceLock::new(),
            holes: vec![],
            bbox: (b.min, b.max),
            stock: jaw_material
                .as_deref()
                .map(|m| stock_of(m, &jaw_group, Path::new("."))),
            group: jaw_group,
            hardness: jaw_material
                .as_deref()
                .and_then(|m| Self::stock_hardness(m, Path::new("."))),
            family: jaw_material
                .as_deref()
                .and_then(|m| Self::stock_family(m, Path::new("."))),
            material: jaw_material,
            material_note: jaw_note,
            prepared: None,
        });
        self.jaws.push(sj);
        Ok(V::Jaws(self.jaws.len() - 1, self.parts.len() - 1))
    }

    /// The tool's tip along a sketch's curves (lines, arcs, circles; not construction), on a
    /// plane facing +z, in levels down to `depth` below it. What it clears for the stock: each
    /// line's and circle's band of the tip's radius, from the floor up (a V tool clears at least
    /// that: wider above).
    #[allow(clippy::too_many_arguments)]
    fn engrave(
        &self,
        su: usize,
        a: &BTreeMap<String, V>,
        t: &ToolUse,
        ti: usize,
        h: Heights,
        feed: (f64, f64),
        step: f64,
        slot: bool,
        voids: &mut Vec<(Option<Region>, f64)>,
    ) -> Result<Vec<OpPath>, String> {
        let what = if slot { "slot" } else { "engrave" };
        let (pi, sk) = match a.get("#1") {
            Some(V::Sketch(p, n)) if *p == self.setups[su].part => (*p, n.clone()),
            Some(V::Sketch(..)) => {
                return Err(format!(
                    "{what}: the sketch is on the part the other way up: cut it in a setup that holds it so"
                ));
            }
            _ => return Err(format!("{what}(SETUP, PART.SKETCH, tool:, depth:)")),
        };
        // a slot: an end mill along the sketch's curves, its whole width; the band of radius
        // dc/2 about each curve is cleared from the corner radius above the floor up (a flat
        // end's disk at its tip, a bull's above its corners)
        let (tip, lift) = if slot {
            match t.tool.kind {
                Kind::Flat => (0.5 * t.tool.dc, 0.0),
                Kind::Bull => (0.5 * t.tool.dc, t.tool.re.max(0.0)),
                _ => return Err("slot: an end mill (flat or bull); a pointed tool engraves".into()),
            }
        } else {
            (0.5 * t.tool.tip_d.max(0.0), 0.0)
        };
        // a ramped entry along each curve's first line, at this angle (degrees); else plunges
        let ramp = match a.get("ramp") {
            None => None,
            Some(V::Num(x)) if slot && *x > 0.0 && *x <= 30.0 => Some(*x),
            Some(_) => {
                return Err(format!(
                    "{what}: ramp: an angle in degrees, over 0 and at most 30 (slots only)"
                ));
            }
        };
        let part = &self.parts[pi];
        let opts = || forge_lang::Options {
            dir: Some(part.pdir.clone()),
            ..Default::default()
        };
        // the sketch's plane, from the part's query (r9-rounded: toolpath placement only; the
        // path is certified as posted)
        let ans = part.frame_of(&sk);
        if !ans.ok {
            return Err(format!("{what}: {}", ans.text.trim()));
        }
        let v3 = |k: &str| -> Option<[f64; 3]> {
            let Json::Obj(fs) = &ans.json else { return None };
            let (_, Json::Arr(xs)) = fs.iter().find(|(n, _)| n == k)? else {
                return None;
            };
            let n = |j: &Json| if let Json::Num(x) = j { Some(*x) } else { None };
            Some([n(&xs[0])?, n(&xs[1])?, n(&xs[2])?])
        };
        let (o, x, y, z) = match (v3("origin"), v3("x"), v3("y"), v3("z")) {
            (Some(o), Some(x), Some(y), Some(z)) => (o, x, y, z),
            _ => return Err(format!("{what}: the sketch's frame")),
        };
        if (z[2] - 1.0).abs() > 1e-9 || z[0].abs() > 1e-9 || z[1].abs() > 1e-9 {
            return Err(format!("{what}: the sketch's plane must face +z in this setup"));
        }
        let view = forge_lang::sketch_view(&part.src, &sk, opts()).ok_or(format!("{what}: the sketch"))?;
        let s = &view.s;
        let w = |p: forge_math::Point2| [o[0] + x[0] * p.x + y[0] * p.y, o[1] + x[1] * p.x + y[1] * p.y];
        // each curve: its start, and its moves as (to, Some((centre, cw)) for an arc)
        type Piece = ([f64; 2], Vec<([f64; 2], Option<([f64; 2], bool)>)>);
        let mut curves: Vec<Piece> = vec![];
        // the sketch's handedness in the part's xy: x × y along +z keeps arcs' sense
        let flip = x[0] * y[1] - x[1] * y[0] < 0.0;
        let mut bands: Vec<Region> = vec![];
        // `offset:` moves the tool off each curve, to its left (> 0) or right (< 0) as the
        // curve runs: a line along its normal, an arc or circle to the concentric radius (a
        // trace with compensation; each curve on its own, corners between curves not joined)
        let off = get_num(a, "offset", Some(0.0))?;
        if !off.is_finite() {
            return Err(format!("{what}: offset: a length"));
        }
        for id in s.entity_ids() {
            if s.is_construction(id) {
                continue;
            }
            match s.entity(id) {
                Some(forge_sketch::Entity::Line { a: pa, b: pb }) => {
                    let (mut p0, mut p1) = (w(s.point(pa)), w(s.point(pb)));
                    if off != 0.0 {
                        let (dx, dy) = (p1[0] - p0[0], p1[1] - p0[1]);
                        let l = (dx * dx + dy * dy).sqrt();
                        let n = [-dy / l * off, dx / l * off];
                        p0 = [p0[0] + n[0], p0[1] + n[1]];
                        p1 = [p1[0] + n[0], p1[1] + n[1]];
                    }
                    curves.push((p0, vec![(p1, None)]));
                    if tip > 0.0 {
                        bands.push(stadium(p0, p1, tip));
                    }
                }
                Some(forge_sketch::Entity::Arc {
                    center,
                    start,
                    end,
                    ccw,
                }) => {
                    let (c, mut p0, mut p1) = (w(s.point(center)), w(s.point(start)), w(s.point(end)));
                    let ccw = ccw != flip;
                    if off != 0.0 {
                        // left of a ccw arc is toward its centre
                        let r0 = ((p0[0] - c[0]).ipow(2) + (p0[1] - c[1]).ipow(2)).sqrt();
                        let r1 = r0 + if ccw { -off } else { off };
                        if r1 <= 0.0 {
                            return Err(format!(
                                "{what}: offset {off} takes an arc of radius {r0} to none"
                            ));
                        }
                        let k = r1 / r0;
                        p0 = [c[0] + (p0[0] - c[0]) * k, c[1] + (p0[1] - c[1]) * k];
                        p1 = [c[0] + (p1[0] - c[0]) * k, c[1] + (p1[1] - c[1]) * k];
                    }
                    // in pieces of at most a quarter turn, as posted
                    let r = ((p0[0] - c[0]).ipow(2) + (p0[1] - c[1]).ipow(2)).sqrt();
                    let a0 = forge_math::dmath::atan2(p0[1] - c[1], p0[0] - c[0]);
                    let mut a1 = forge_math::dmath::atan2(p1[1] - c[1], p1[0] - c[0]);
                    let tau = std::f64::consts::TAU;
                    if ccw {
                        while a1 <= a0 {
                            a1 += tau;
                        }
                    } else {
                        while a1 >= a0 {
                            a1 -= tau;
                        }
                    }
                    let n = ((a1 - a0).abs() / std::f64::consts::FRAC_PI_2).ceil().max(1.0) as usize;
                    let mut mv = vec![];
                    for k in 1..=n {
                        let to = if k == n {
                            p1
                        } else {
                            let (sn, cs) = forge_math::dmath::sin_cos(a0 + (a1 - a0) * k as f64 / n as f64);
                            [c[0] + r * cs, c[1] + r * sn]
                        };
                        mv.push((to, Some((c, !ccw))));
                    }
                    curves.push((p0, mv));
                }
                Some(forge_sketch::Entity::Circle { center, r }) => {
                    let c = w(s.point(center));
                    // run counter-clockwise: its left is toward the centre
                    let r = s.params()[r] - off;
                    if r <= 0.0 {
                        return Err(format!("{what}: offset {off} takes a circle to none"));
                    }
                    let p0 = [c[0] + r, c[1]];
                    let mv = (1..=4)
                        .map(|k| {
                            let to = match k {
                                1 => [c[0], c[1] + r],
                                2 => [c[0] - r, c[1]],
                                3 => [c[0], c[1] - r],
                                _ => p0,
                            };
                            (to, Some((c, false)))
                        })
                        .collect();
                    curves.push((p0, mv));
                    if tip > 0.0 && r > tip {
                        bands.push(ring(c, r, tip));
                    }
                }
                _ => {}
            }
        }
        if curves.is_empty() {
            return Err(format!(
                "{what}: the sketch `{sk}` has no lines, arcs or circles to follow"
            ));
        }
        let top = get_num(a, "from", Some(o[2]))?;
        let depth = get_num(a, "depth", None)?;
        // a NaN depth is refused too
        if depth.is_nan() || depth <= 0.0 {
            return Err("`depth` must be over 0 mm".to_string());
        }
        // `axial_offset:` raises (> 0) or lowers the tip from the depth
        let bottom = o[2] - depth + get_num(a, "axial_offset", Some(0.0))?;
        if bottom >= top {
            return Err(format!("{what}: the bottom {bottom} is not under the top {top}"));
        }
        let mut mv = vec![];
        let mut above = top;
        for z in ops::levels(top, bottom, step) {
            for (p0, ms) in &curves {
                mv.push(PMove::Rapid {
                    to: [p0[0], p0[1], h.retract],
                });
                // the first line's direction and length, for a ramp along it
                let first_line = match ms.first() {
                    Some((q, None)) => {
                        let (dx, dy) = (q[0] - p0[0], q[1] - p0[1]);
                        let len = (dx * dx + dy * dy).sqrt();
                        if len > 0.0 { Some((*q, len)) } else { None }
                    }
                    _ => None,
                };
                match (ramp, first_line) {
                    (Some(deg), Some((q, len))) => {
                        // down to the level above (cleared there, or the top), then back and
                        // forth along the line, descending at the angle, to the level, and back
                        // to the curve's start at the level if the ramp ended at the far end
                        mv.push(PMove::Line {
                            to: [p0[0], p0[1], above],
                            f: feed.1,
                            phase: Phase::Plunge,
                        });
                        let (sa, ca) = forge_math::dmath::sin_cos(deg.to_radians());
                        let run = (above - z) * ca / sa;
                        // an even number of legs, so the ramp ends back at the curve's start at
                        // the level and the curve's own pass cuts what the ramp's wedge left
                        // (an odd count ended at the far end: back along the line and then the
                        // curve's pass along it again, a third of the groove cut twice); the
                        // angle only gets shallower
                        let n = ((run / len - 1e-9).ceil().max(1.0)) as usize;
                        let n = n + n % 2;
                        for k in 1..=n {
                            let zk = if k == n {
                                z
                            } else {
                                above + (z - above) * k as f64 / n as f64
                            };
                            let p = if k % 2 == 1 { q } else { *p0 };
                            mv.push(PMove::Line {
                                to: [p[0], p[1], zk],
                                f: feed.1,
                                phase: Phase::Cut,
                            });
                        }
                    }
                    _ => mv.push(PMove::Line {
                        to: [p0[0], p0[1], z],
                        f: feed.1,
                        phase: Phase::Plunge,
                    }),
                }
                let mut at = *p0;
                for (to, arc) in ms {
                    mv.push(match arc {
                        None => PMove::Line {
                            to: [to[0], to[1], z],
                            f: feed.0,
                            phase: Phase::Cut,
                        },
                        Some((c, cw)) => PMove::Arc {
                            to: [to[0], to[1], z],
                            c: *c,
                            cw: *cw,
                            f: feed.0,
                        },
                    });
                    at = *to;
                }
                mv.push(PMove::Line {
                    to: [at[0], at[1], h.retract],
                    f: feed.0,
                    phase: Phase::Link,
                });
            }
            above = z;
        }
        let first = curves[0].0;
        mv.push(PMove::Rapid {
            to: [first[0], first[1], h.clear],
        });
        // the bands it clears, united (none is claimed if the union cannot be formed)
        let mut u: Option<Region> = None;
        for b in bands {
            u = match u {
                None => Some(b),
                Some(r) => forge_cam_geom::boolean::boolean(&r, &b, forge_cam_geom::boolean::Op::Union)
                    .ok()
                    .map(|l| forge_cam_geom::boolean::region_of(&l)),
            };
            if u.is_none() {
                break;
            }
        }
        if let Some(u) = u {
            voids.push((Some(u), bottom + lift));
        }
        Ok(vec![OpPath {
            tool: ti,
            start: [first[0], first[1], h.clear],
            moves: mv,
            rpm: 0.0,
            coolant: forge_post::Coolant::Flood,
        }])
    }

    /// Thread milling a hole's recorded thread, the model not carrying it: a declared removal Δ
    /// (cosmetic_thread) per place, the ring between the bore and the thread's major diameter
    /// over the thread's length, and the op certified against a target bounding a superset of
    /// P ∖ Δ: the bore's wall cut back below the band, Δ's outer wall and its floor added, the
    /// part's other faces as they are. The path: down the drilled bore, in to the radius, up a
    /// helix of the pitch (G3 climbing: a right-hand thread), back to the axis, out.
    #[allow(clippy::too_many_arguments)]
    fn thread_mill(
        &self,
        su: usize,
        a: &BTreeMap<String, V>,
        t: &ToolUse,
        ti: usize,
        h: Heights,
        feed: (f64, f64),
        out: &mut OpOut,
        voids: &mut Vec<(Option<Region>, f64)>,
    ) -> Result<Vec<OpPath>, String> {
        let (pi, hn) = match a.get("#1") {
            Some(V::Holes(p, n)) if self.holds(su, *p) => (self.setups[su].part, n.clone()),
            Some(V::Holes(..)) => {
                return Err("the hole is milled from the side it opens on: in a setup that holds the part that way up".into());
            }
            _ => return Err("thread_mill(SETUP, PART.HOLE, tool:, length:)".into()),
        };
        let part = &self.parts[pi];
        let hole = part.holes.iter().find(|x| x.name == hn).unwrap().clone();
        let Some((major, pitch)) = hole.thread else {
            return Err(format!(
                "the hole `{hn}` records no thread: give it `thread:` (or a screw with fit: \"tap\")"
            ));
        };
        if hole.dir != [0.0, 0.0, -1.0] {
            return Err(not_down(&hn, hole.dir));
        }
        if t.tool.kind != Kind::ThreadMill {
            return Err(format!(
                "NotThreadMill: Tool `{}` is not a thread mill.",
                t.tool.id
            ));
        }
        if (t.tool.tp - pitch).abs() > 1e-9 {
            out.fix = Some(format!("a thread mill of pitch {pitch}"));
            return Err(format!(
                "WrongPitch: Thread mill `{}` cuts a {} mm pitch; the thread needs {} mm.",
                t.tool.id,
                mm(t.tool.tp),
                mm(pitch)
            ));
        }
        let (rb, rm, rt) = (0.5 * hole.d, 0.5 * major, 0.5 * t.tool.dc);
        if rt >= rb {
            out.fix = Some(format!("a thread mill under {:.3} mm across", hole.d));
            return Err(format!(
                "ToolTooBig: Thread mill `{}` is {} mm across; it does not fit down the {} mm bore.",
                t.tool.id,
                mm(t.tool.dc),
                mm(hole.d)
            ));
        }
        let rc = rm - rt;
        let depth = match hole.depth {
            Some(d) => d,
            None => hole.places[0][2] - part.bbox.0[2],
        };
        let len = get_num(a, "length", Some(depth - 2.0 * pitch))?;
        if !(len > 0.0 && len <= depth) {
            return Err(format!(
                "BadLength: The thread length must be over 0 mm and at most the hole's depth, {} mm (it is {} mm).",
                mm(depth),
                mm(len)
            ));
        }
        // the target: P ∖ Δ's boundary (a superset's), for every place
        let bands: Vec<([f64; 2], f64, f64)> = hole
            .places
            .iter()
            .map(|p| ([p[0], p[1]], p[2] - len, p[2]))
            .collect();
        let faces = thread_target(&part.faces, &bands, rb, rm, &hn, major, pitch, &mut out.removals);
        out.target = Some(faces);
        // the path, each place in turn. Method (plain, textbook thread milling): per radial pass
        // a helix of the lead (starts × pitch) per turn about the hole's axis, counter-clockwise
        // (G3: climb inside with M03): up from the band's bottom for a right hand, down from its
        // top for a left; each start the same helix one pitch higher. The radial passes split
        // the depth from the bore to the major radius evenly (the last at the major); spring
        // passes repeat the last. In and out on a line (the default) or a tangent arc.
        let tp = thread_params(a)?;
        let lead_len = pitch * tp.starts as f64;
        let rc0 = rb - rt; // the tool touching the bore
        let mut mv = vec![];
        let first = bands[0].0;
        for (c, zb, zt) in &bands {
            mv.push(PMove::Rapid {
                to: [c[0], c[1], h.retract],
            });
            let turns = ((zt - zb) / lead_len - 1e-9).ceil().max(1.0) as usize;
            let rise = lead_len * turns as f64;
            let n = tp.passes;
            let radii: Vec<f64> = (1..=n)
                .map(|k| {
                    if k == n {
                        rc
                    } else {
                        rc0 + (rc - rc0) * k as f64 / n as f64
                    }
                })
                .chain(std::iter::repeat_n(rc, tp.spring))
                .collect();
            for &r in &radii {
                for st in 0..tp.starts {
                    let off = pitch * st as f64;
                    // right hand: up from zb; left: down from the top of the same helix
                    let (z0, z1) = if tp.left {
                        (zb + off + rise, zb + off)
                    } else {
                        (zb + off, zb + off + rise)
                    };
                    mv.push(PMove::Line {
                        to: [c[0], c[1], z0],
                        f: feed.1,
                        phase: Phase::Plunge,
                    });
                    if tp.arc_lead {
                        // a half circle of r/2 from the axis to the start, tangent to the helix
                        mv.push(PMove::Arc {
                            to: [c[0] + r, c[1], z0],
                            c: [c[0] + 0.5 * r, c[1]],
                            cw: false,
                            f: feed.0,
                        });
                    } else {
                        mv.push(PMove::Line {
                            to: [c[0] + r, c[1], z0],
                            f: feed.0,
                            phase: Phase::Cut,
                        });
                    }
                    for k in 1..=4 * turns {
                        let p = match k % 4 {
                            1 => [c[0], c[1] + r],
                            2 => [c[0] - r, c[1]],
                            3 => [c[0], c[1] - r],
                            _ => [c[0] + r, c[1]],
                        };
                        mv.push(PMove::Arc {
                            to: [p[0], p[1], z0 + (z1 - z0) * k as f64 / (4 * turns) as f64],
                            c: *c,
                            cw: false,
                            f: feed.0,
                        });
                    }
                    if tp.arc_lead {
                        mv.push(PMove::Arc {
                            to: [c[0], c[1], z1],
                            c: [c[0] + 0.5 * r, c[1]],
                            cw: false,
                            f: feed.0,
                        });
                    } else {
                        mv.push(PMove::Line {
                            to: [c[0], c[1], z1],
                            f: feed.0,
                            phase: Phase::Cut,
                        });
                    }
                }
            }
            mv.push(PMove::Line {
                to: [c[0], c[1], h.retract],
                f: feed.0,
                phase: Phase::Link,
            });
            // what it clears: the disk of the major radius, from the band's bottom up
            let a0 = p2(c[0] + rm, c[1]);
            let disk = Region {
                loops: vec![Loop {
                    segs: vec![Seg::Arc {
                        a: a0,
                        b: a0,
                        c: p2(c[0], c[1]),
                        ccw: true,
                    }],
                }],
            };
            voids.push((Some(disk), *zb));
        }
        mv.push(PMove::Rapid {
            to: [first[0], first[1], h.clear],
        });
        Ok(vec![OpPath {
            tool: ti,
            start: [first[0], first[1], h.clear],
            moves: mv,
            rpm: 0.0,
            coolant: forge_post::Coolant::Flood,
        }])
    }

    /// Helical bore (bore.rs): each place of a round hole along −z opened by a helix of `pitch:`
    /// (default: a 3° ramp at the helix's radius; or `ramp:` degrees), with `finish_leave:` for a
    /// finishing helix, `spring:`, `leave:`. Certified against the part, which has the hole.
    #[allow(clippy::too_many_arguments)]
    fn bore(
        &self,
        su: usize,
        a: &BTreeMap<String, V>,
        t: &ToolUse,
        ti: usize,
        h: Heights,
        feed: (f64, f64),
        ax: f64,
        voids: &mut Vec<(Option<Region>, f64)>,
    ) -> Result<Vec<OpPath>, String> {
        let (pi, hn) = match a.get("#1") {
            Some(V::Holes(p, n)) if *p == self.setups[su].part => (*p, n.clone()),
            Some(V::Holes(..)) => {
                return Err(
                    "the hole is bored from the side it opens on: in a setup that holds the part that way up"
                        .into(),
                );
            }
            _ => return Err("bore(SETUP, PART.HOLE, tool:, pitch:, finish_leave:, spring:)".into()),
        };
        let hole = self.parts[pi]
            .holes
            .iter()
            .find(|x| x.name == hn)
            .unwrap()
            .clone();
        if hole.dir != [0.0, 0.0, -1.0] {
            return Err(format!("the hole `{hn}` is not along −z: it needs its own setup"));
        }
        let leave = get_num(a, "leave", Some(0.0))?;
        let finish_leave = get_num(a, "finish_leave", Some(0.0))?;
        if !(finish_leave >= 0.0 && finish_leave.is_finite()) {
            return Err("finish_leave: a length, 0 or more".into());
        }
        let spring = get_num(a, "spring", Some(0.0))?;
        if spring.fract() != 0.0 || !(0.0..=20.0).contains(&spring) {
            return Err("spring: a whole number from 0 to 20".into());
        }
        let r = 0.5 * hole.d;
        let rc = r - 0.5 * t.tool.dc - leave;
        // the pitch of a helix at radius rc ramping at `deg` degrees
        let at_ramp = |deg: f64| {
            let (sn, cs) = forge_math::dmath::sin_cos(deg.to_radians());
            std::f64::consts::TAU * rc.max(1e-3) * sn / cs
        };
        let pitch = match (a.get("pitch"), a.get("ramp")) {
            (Some(_), Some(_)) => return Err("give `pitch:` or `ramp:`, not both".into()),
            (Some(_), None) => get_num(a, "pitch", None)?,
            (None, Some(V::Num(x))) if *x > 0.0 && *x <= 30.0 => at_ramp(*x),
            (None, Some(_)) => return Err("ramp: an angle in degrees, over 0 and at most 30".into()),
            (None, None) => at_ramp(3.0),
        };
        if !(pitch > 0.0 && pitch.is_finite()) {
            return Err("pitch: a length over 0".into());
        }
        let mut paths = vec![];
        for p in &hole.places {
            let bottom = match hole.depth {
                Some(dd) => p[2] - dd,
                None => self.parts[pi].bbox.0[2] - 0.5,
            } + ax;
            paths.push(
                forge_cam::bore::helical_bore(
                    [p[0], p[1]],
                    r,
                    p[2],
                    bottom,
                    ops::Cut {
                        tool: t,
                        tidx: ti,
                        h,
                        feed,
                        ramp_feed: None,
                        lead_feed: None,
                    },
                    forge_cam::bore::Bore {
                        pitch,
                        finish_leave,
                        spring: spring as usize,
                        leave,
                    },
                )
                .map_err(|e| match e {
                    ops::OpError::Region(w) => w,
                    ops::OpError::ToolTooBig { why, .. } => why,
                    e => format!("{e:?}"),
                })?,
            );
            // what it clears: the disk the tool sweeps (the hole less `leave`), to the bottom
            let rr = r - leave;
            let a0 = p2(p[0] + rr, p[1]);
            voids.push((
                Some(Region {
                    loops: vec![Loop {
                        segs: vec![Seg::Arc {
                            a: a0,
                            b: a0,
                            c: p2(p[0], p[1]),
                            ccw: true,
                        }],
                    }],
                }),
                bottom,
            ));
        }
        Ok(paths)
    }

    /// Edge break (a declared removal, the master's option (a)): the part's top edges at `at:`
    /// (default its top) broken by a 45° chamfer of `size:` s with a 90° chamfer mill. Δ is the
    /// band of the top within s of its edges, below the 45° surface z' = z − s + d, d the
    /// distance inside the top's outline R. The op is certified against P ∖ Δ: the top eroded
    /// to E = R ⊖ s, the walls cut to z − s, and the chamfer surfaces from each piece of E down
    /// to the same piece moved out by s (planes for lines, cones for arcs; a line's ends at a
    /// sharp corner meet the next line's on the corner's bisector). The path: the tool's axis on
    /// R ⊕ c with c = r_tip + e at depth z − s − e (e = 0.2 mm), where the tool's flank is that
    /// surface; every point of R ⊕ c is c from R, so the flank never goes below it. In this
    /// phase the top must be the part's top, with only vertical walls through the band, and the
    /// pieces of E must meet tangentially wherever an arc meets (a sharp corner between lines is
    /// taken; one with an arc is refused).
    #[allow(clippy::too_many_arguments)]
    fn edge_break(
        &self,
        su: usize,
        a: &BTreeMap<String, V>,
        t: &ToolUse,
        ti: usize,
        h: Heights,
        feed: (f64, f64),
        out: &mut OpOut,
    ) -> Result<Vec<OpPath>, String> {
        use forge_cam_geom::check::{Surf, TSeg, Trim};
        use forge_cam_geom::ival::Ival;
        let part = &self.parts[self.setups[su].part];
        if !matches!(t.tool.kind, Kind::Chamfer | Kind::Spot)
            || !(t.tool.angle >= 30.0 && t.tool.angle <= 150.0)
        {
            out.fix = Some("a chamfer mill or spot drill of 30° to 150° (chamfer-10-90)".into());
            return Err(format!(
                "NotChamferMill: Tool `{}` is not a chamfer mill or spot drill of 30° to 150°; an edge break needs one.",
                t.tool.id
            ));
        }
        let ztop = part.bbox.1[2];
        let z = get_num(a, "at", Some(ztop))?;
        let s = get_num(a, "size", None)?;
        let (r0, rt) = (0.5 * t.tool.tip_d, 0.5 * t.tool.dc);
        // the chamfer's angle from the wall: half the tool's; its depth s_v for a width s
        let beta = 0.5 * t.tool.angle;
        // 45° exactly for the 90° tool (tan β = 1, as the 45° construction always was)
        let (sin_b, cos_b, tan_b) = if beta == 45.0 {
            (
                std::f64::consts::FRAC_1_SQRT_2,
                std::f64::consts::FRAC_1_SQRT_2,
                1.0,
            )
        } else {
            let (sn, cs) = forge_math::dmath::sin_cos(beta.to_radians());
            (sn, cs, sn / cs)
        };
        // the tip below the chamfer's bottom (default 0.2), and the axis that far times tan β
        // further out than where the tip's edge would touch
        let tip_off = get_num(a, "tip_offset", Some(0.2))?;
        if !(tip_off >= 0.0 && tip_off.is_finite()) {
            return Err("edge_break: tip_offset: a length, 0 or more".into());
        }
        let c = r0 + tip_off * tan_b;
        if s.is_nan() || s <= 0.0 {
            return Err("`size` must be over 0 mm".into());
        }
        let s_v = s / tan_b;
        if c + s >= rt {
            out.fix = Some(format!("a chamfer mill over {:.3} mm across", 2.0 * (c + s)));
            return Err(format!(
                "edge_break: a {s} mm break needs the flank out to {:.3} mm; the tool's is {rt}",
                c + s
            ));
        }
        if (z - ztop).abs() > 1e-9 {
            return Err(format!(
                "edge_break: at z = {z} is not the part's top ({ztop}); this phase breaks the top's edges only"
            ));
        }
        let zc = z - s_v;
        let mu = 1e-9;
        // the top's outline R: the union of the flat faces at z
        let mut tops: Option<Region> = None;
        let mut faces: Vec<Face> = vec![];
        for f in &part.faces {
            if let Some(forge_cam_geom::slab::Prism::Flat { z: fz, region, .. }) = &f.prism
                && (fz - z).abs() <= 1e-9
            {
                let rg = trim_region(region)
                    .ok_or_else(|| format!("edge_break: the top face {} has an open trim", f.id))?;
                tops = Some(match tops {
                    None => rg,
                    Some(r) => forge_cam_geom::boolean::region_of(
                        &forge_cam_geom::boolean::boolean(&r, &rg, forge_cam_geom::boolean::Op::Union)
                            .map_err(|e| format!("edge_break: the top's faces: {e:?}"))?,
                    ),
                });
                continue;
            }
            if f.bbox[2].hi <= zc + f.mu {
                faces.push(f.clone());
                continue;
            }
            // through the band: a vertical wall, kept below z − s
            match f.surf {
                Surf::Cyl { o, ax, .. } if ax[0] == 0.0 && ax[1] == 0.0 && ax[2].abs() == 1.0 => {
                    // heights o.z + ax.z q
                    let qc = (zc - o[2]) * ax[2];
                    let below = if ax[2] > 0.0 {
                        Ival::new(f.q.lo, f.q.hi.min(qc))
                    } else {
                        Ival::new(f.q.lo.max(qc), f.q.hi)
                    };
                    if below.lo < below.hi {
                        faces.push(Face::new(f.surf, f.p, below, None, f.mu, f.id));
                    }
                }
                Surf::Plane { o, u, v } if u[2] == 0.0 && v[0] == 0.0 && v[1] == 0.0 && v[2].abs() == 1.0 => {
                    // vertical over a rectangle of (p, q) (q the height): kept below z − s
                    let mut ok = true;
                    let (mut p0, mut p1, mut q0, mut q1) =
                        (f64::INFINITY, f64::NEG_INFINITY, f64::INFINITY, f64::NEG_INFINITY);
                    match &f.trim {
                        Some(tr) if tr.segs.len() == 4 => {
                            for sg in &tr.segs {
                                match *sg {
                                    TSeg::Line { a, b } if a[0] == b[0] || a[1] == b[1] => {
                                        for pt in [a, b] {
                                            p0 = p0.min(pt[0]);
                                            p1 = p1.max(pt[0]);
                                            q0 = q0.min(pt[1]);
                                            q1 = q1.max(pt[1]);
                                        }
                                    }
                                    _ => ok = false,
                                }
                            }
                        }
                        _ => ok = false,
                    }
                    if !ok {
                        return Err(format!(
                            "edge_break: the wall {} through the break's band is not a rectangle; this phase breaks a top over plain walls",
                            f.id
                        ));
                    }
                    // heights o.z + v.z q
                    let qc = (zc - o[2]) * v[2];
                    let (q0, q1) = if v[2] > 0.0 {
                        (q0, q1.min(qc))
                    } else {
                        (q0.max(qc), q1)
                    };
                    if q0 < q1 {
                        let c4 = [[p0, q0], [p1, q0], [p1, q1], [p0, q1]];
                        let segs = (0..4)
                            .map(|k| TSeg::Line {
                                a: c4[k],
                                b: c4[(k + 1) % 4],
                            })
                            .collect();
                        faces.push(Face::new(
                            f.surf,
                            Ival::new(p0 - f.mu, p1 + f.mu),
                            Ival::new(q0 - f.mu, q1 + f.mu),
                            Some(Trim { segs }),
                            f.mu,
                            f.id,
                        ));
                    }
                }
                _ => {
                    return Err(format!(
                        "edge_break: face {} reaches into the break's band (z {zc:.3} to {z:.3}) and is not a vertical wall; this phase breaks a top over vertical walls",
                        f.id
                    ));
                }
            }
        }
        let rg = tops.ok_or_else(|| format!("edge_break: the part has no flat face at z = {z}"))?;
        // E = R ⊖ s, as many loops as R (no feature narrower than 2s)
        let (el, _) = forge_cam_geom::offset::offset(&rg, s).map_err(|e| format!("edge_break: {e:?}"))?;
        let el: Vec<_> = el
            .into_iter()
            .filter(|l| !(l.segs.len() == 1 && matches!(l.segs[0], Seg::Line { a, b } if a == b)))
            .collect();
        if el.len() != rg.loops.len() {
            out.fix = Some(format!(
                "a break under half the top's narrowest feature (size < {s})"
            ));
            return Err(format!(
                "edge_break: the top eroded by {s} has {} loops where the top has {}: a feature is narrower than the break",
                el.len(),
                rg.loops.len()
            ));
        }
        let er = forge_cam_geom::boolean::region_of(&el);
        let mut id = 7000u32;
        faces.push(forge_cam::stock::flat(&er, z, mu, id));
        id += 1;
        // the chamfer surfaces, piece by piece of E
        let dir = |sg: &Seg, at_end: bool| -> [f64; 2] {
            match *sg {
                Seg::Line { a, b } => {
                    let (dx, dy) = (b.x - a.x, b.y - a.y);
                    let l = (dx * dx + dy * dy).sqrt();
                    [dx / l, dy / l]
                }
                Seg::Arc { a, b, c, ccw } => {
                    let p = if at_end { b } else { a };
                    let (rx, ry) = (p.x - c.x, p.y - c.y);
                    let l = (rx * rx + ry * ry).sqrt();
                    if ccw { [-ry / l, rx / l] } else { [ry / l, -rx / l] }
                }
            }
        };
        let cross = |u: [f64; 2], v: [f64; 2]| u[0] * v[1] - u[1] * v[0];
        let dotp = |u: [f64; 2], v: [f64; 2]| u[0] * v[0] + u[1] * v[1];
        for l in &er.loops {
            let n = l.segs.len();
            for (i, sg) in l.segs.iter().enumerate() {
                let prev = &l.segs[(i + n - 1) % n];
                let next = &l.segs[(i + 1) % n];
                // a junction: tangent (no miter), or a sharp corner between two lines
                let junction = |p: &Seg, q: &Seg, at: Seg| -> Result<Option<[f64; 2]>, String> {
                    let (u0, u1) = (dir(p, true), dir(q, false));
                    if cross(u0, u1).abs() <= 1e-9 && dotp(u0, u1) > 0.0 {
                        return Ok(None);
                    }
                    let pt = at.start();
                    match (p, q) {
                        (Seg::Line { .. }, Seg::Line { .. }) if cross(u0, u1) > 0.0 => {
                            // outward normals (inside on the left): the corner's bisector
                            let (n0, n1) = ([u0[1], -u0[0]], [u1[1], -u1[0]]);
                            let k = s / (1.0 + dotp(n0, n1));
                            Ok(Some([pt.x + k * (n0[0] + n1[0]), pt.y + k * (n0[1] + n1[1])]))
                        }
                        _ => Err(format!(
                            "edge_break: the top's corner at ({:.3}, {:.3}) is sharp where an arc meets (or turns inward); this phase breaks sharp corners between lines only",
                            pt.x, pt.y
                        )),
                    }
                };
                match *sg {
                    Seg::Line { a: pa, b: pb } => {
                        let u2 = dir(sg, false);
                        let nn = [u2[1], -u2[0]];
                        let len = ((pb.x - pa.x).ipow(2) + (pb.y - pa.y).ipow(2)).sqrt();
                        // the slope's length from the top's edge to the chamfer's bottom
                        let qb = if beta == 45.0 {
                            s * std::f64::consts::SQRT_2
                        } else {
                            s / sin_b
                        };
                        // bottom ends: moved out by s, or the corner
                        let ca = junction(prev, sg, *sg)?;
                        let cb = junction(sg, next, *next)?;
                        let along = |p: [f64; 2]| (p[0] - pa.x) * u2[0] + (p[1] - pa.y) * u2[1];
                        let pa_b = ca.map(along).unwrap_or(0.0);
                        let pb_b = cb.map(along).unwrap_or(len);
                        let poly = [[0.0, 0.0], [len, 0.0], [pb_b, qb], [pa_b, qb]];
                        let segs: Vec<TSeg> = (0..4)
                            .map(|k| TSeg::Line {
                                a: poly[k],
                                b: poly[(k + 1) % 4],
                            })
                            .collect();
                        // o + p u + q v: u along the piece, v down the slope (β from the wall) outward; the
                        // quadrilateral runs anticlockwise in (p, q) when u × v points out of the
                        // part (up and out)
                        faces.push(Face::new(
                            Surf::Plane {
                                o: [pa.x, pa.y, z],
                                u: [u2[0], u2[1], 0.0],
                                v: [nn[0] * sin_b, nn[1] * sin_b, -cos_b],
                            },
                            Ival::new(pa_b.min(0.0) - mu, pb_b.max(len) + mu),
                            Ival::new(-mu, qb + mu),
                            Some(Trim { segs }),
                            mu,
                            id,
                        ));
                        id += 1;
                    }
                    Seg::Arc {
                        a: pa,
                        b: pb,
                        c: cc,
                        ccw,
                    } => {
                        junction(prev, sg, *sg)?;
                        junction(sg, next, *next)?;
                        let r1 = ((pa.x - cc.x).ipow(2) + (pa.y - cc.y).ipow(2)).sqrt();
                        let full = pa == pb;
                        // pieces of at most a quarter turn
                        let t0 = forge_math::dmath::atan2(pa.y - cc.y, pa.x - cc.x);
                        let mut t1 = if full {
                            t0 + if ccw {
                                std::f64::consts::TAU
                            } else {
                                -std::f64::consts::TAU
                            }
                        } else {
                            forge_math::dmath::atan2(pb.y - cc.y, pb.x - cc.x)
                        };
                        if !full {
                            if ccw {
                                while t1 <= t0 {
                                    t1 += std::f64::consts::TAU;
                                }
                            } else {
                                while t1 >= t0 {
                                    t1 -= std::f64::consts::TAU;
                                }
                            }
                        }
                        let m = (((t1 - t0).abs() / (0.5 * std::f64::consts::PI)).ceil() as usize).max(1);
                        for k in 0..m {
                            let (u0, u1) = (
                                t0 + (t1 - t0) * k as f64 / m as f64,
                                t0 + (t1 - t0) * (k + 1) as f64 / m as f64,
                            );
                            let um = 0.5 * (u0 + u1);
                            let hh = 0.5 * (u1 - u0).abs();
                            let (sm, cm) = forge_math::dmath::sin_cos(um);
                            // tan of a quarter of the sweep, widened a little (a superset)
                            let th = forge_math::dmath::sin(0.5 * hh) / forge_math::dmath::cos(0.5 * hh)
                                * (1.0 + 1e-12);
                            // ccw (the centre inside): the radius grows going down, tan β per
                            // unit height; cw shrinks
                            let kk = if ccw { tan_b } else { -tan_b };
                            faces.push(Face::new(
                                Surf::Cone {
                                    o: [cc.x, cc.y, z],
                                    x: [cm, sm, 0.0],
                                    y: [-sm, cm, 0.0],
                                    ax: [0.0, 0.0, -1.0],
                                    r0: r1,
                                    k: kk,
                                },
                                Ival::new(-th, th),
                                Ival::new(0.0, s_v),
                                None,
                                mu,
                                id,
                            ));
                            id += 1;
                        }
                    }
                }
            }
        }
        out.target = Some(faces);
        out.removals.push(format!(
            "edge_break {s} x {beta}° of the top at z {z:.3}: the band within {s} of its edges, from z {zc:.3} up, below the {beta}° surface"
        ));
        // the path: the axis on R ⊕ c, the tip at z − s − e
        let (pl, _) = forge_cam_geom::offset::offset(&rg, -c).map_err(|e| format!("edge_break: {e:?}"))?;
        let np = pl
            .iter()
            .filter(|l| !(l.segs.len() == 1 && matches!(l.segs[0], Seg::Line { a, b } if a == b)))
            .count();
        if np != rg.loops.len() {
            out.fix = Some(format!(
                "a chamfer mill with a smaller tip (its axis runs {c:.3} mm off the edge)"
            ));
            return Err(format!(
                "edge_break: the tool's axis path R ⊕ {c:.3} has {np} loops where the top has {}: a hole is too small for the tool",
                rg.loops.len()
            ));
        }
        let zt = zc - tip_off;
        ops::contour(
            &rg,
            ops::Cut {
                tool: t,
                tidx: ti,
                h,
                feed,
                ramp_feed: None,
                lead_feed: None,
            },
            ops::Span {
                top: zt,
                bottom: zt,
                step: 1.0,
            },
            c - rt,
            true,
        )
        .map(|p| vec![p])
        .map_err(|e| e.refusal(""))
    }

    /// The milling ops' feeds set from the engagement each FIXED-LENGTH sample meets
    /// (forge_cam::engage::schedule_samples, TOOLPATH-QUALITY's measurement on the in-process
    /// stock): the resolved chip held through radial thinning, then the feed (only the feed)
    /// lowered so the sample's power and torque stay within the user's max_power/max_torque and
    /// the spindle's power at the rpm (P ∝ fz^(1 − mc): exact). Every sample is posted as its
    /// own move (never joined); no abrasion term. The paths' geometry is unchanged; they are
    /// posted and certified after.
    /// Retracts between cuts replaced by hops (forge_cam::hop) for clear, contour and adaptive:
    /// one up-over-down move at the link feed (the machine's limit, held FEED_MARGIN under it),
    /// over the material the stock holds at that point. The map starts from the in-process stock
    /// (the voids earlier ops of the setup proved); when an earlier op of the setup did not build,
    /// from the uncut stock.
    fn hop_links(&mut self, su: usize, kind: &str, out: &OpOut, paths: Vec<OpPath>) -> Vec<OpPath> {
        use forge_cam::engage::{HeightMap, Profile};
        if !matches!(
            kind,
            "clear"
                | "adaptive"
                | "contour"
                // the 3D ops: their lifted links (forge-cam-3d link.rs) over the setup's stock
                | "parallel"
                | "waterline"
                | "zlevel"
                | "steep_shallow"
                | "spiral"
                | "radial"
                | "ramping"
                | "flat"
                | "scallop"
                | "pencil"
                | "rest"
        ) {
            return paths;
        }
        let Some(ti) = out.tool else {
            return paths;
        };
        let t = &self.tools[ti];
        let Some(prof) = Profile::of(&t.tool) else {
            return paths;
        };
        let s = &self.setups[su];
        let Some(feed) = self
            .lib
            .machine(&s.machine)
            .ok()
            .filter(|m| m.max_feed > 0.0)
            .map(|m| m.max_feed - resolve::FEED_MARGIN)
        else {
            return paths;
        };
        // the bodies above the cutter (shank, holder): (lowest point above the tip, radius)
        let bodies: Vec<(f64, f64)> = t
            .shape
            .bodies
            .iter()
            .filter(|b| b.z0 > 1e-9)
            .map(|b| (b.z0, b.rmax))
            .collect();
        let cell = (t.tool.dc / 30.0).clamp(0.05, 0.25);
        let trusted = !self.ops.iter().any(|o| o.setup == su && o.status != "built");
        // the setup's map as its last hopped op left it (on the same grid), lowered to the voids
        // recorded since; else the recorded voids alone. Every op of the setup built: else the
        // uncut box. Lowered only where a cell is wholly cut (`sweep_under`, `lower_voids_under`):
        // the hops' clearance must see a sliver finer than a cell
        let carried = self
            .hop_maps
            .get(su)
            .and_then(|m| m.as_ref())
            .filter(|m| m.0.h == cell && trusted);
        // from an earlier run when every input is the same (memo.rs): `hops` is a function of
        // the moves, start, map, profile, bodies and feed alone, and the map of the one it
        // starts from (by identity) or of the stock (by its full text), the trust and the cell
        let key = format!(
            "hop_links/2 {:?}",
            (
                carried.map(|m| m.1),
                &s.ip,
                trusted,
                cell,
                &paths,
                &prof,
                &bodies,
                feed
            )
        );
        let weigh = |v: &Hopped| v.1.z.len() * std::mem::size_of::<f64>();
        let (paths, map, id) = HOPPED.get_or_weighed(key, weigh, || {
            let mut map = match carried {
                Some((m, _)) => {
                    let mut m = m.clone();
                    m.lower_voids_under(&s.ip);
                    m
                }
                None if trusted => HeightMap::of_stock_under(&s.ip, cell),
                None => HeightMap::new(s.ip.min, s.ip.max, cell),
            };
            let paths = paths
                .into_iter()
                .map(|mut p| {
                    let (moves, _) = forge_cam::hop::hops(&p.moves, p.start, &mut map, &prof, &bodies, feed);
                    p.moves = moves;
                    p
                })
                .collect();
            (
                paths,
                map,
                HOP_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
            )
        });
        if self.hop_maps.len() <= su {
            self.hop_maps.resize(su + 1, None);
        }
        self.hop_maps[su] = trusted.then_some((map, id));
        paths
    }

    fn feeds_from_engagement(
        &mut self,
        su: usize,
        kind: &str,
        out: &OpOut,
        paths: Vec<OpPath>,
        cap: Option<f64>,
    ) -> Vec<OpPath> {
        use forge_cam::engage::{HeightMap, Profile, Sched, sample_feeds, schedule_samples};
        if !matches!(
            kind,
            "facing" | "pocket" | "clear" | "adaptive" | "contour" | "slot"
        ) {
            return paths;
        }
        // the resolved values (forge_tooling::resolve): the chip held is the user's, the
        // tool's or the material's; a feed the user programmed (`fz:`, `feed:`) is never moved
        let (Some(r), Some(ti)) = (out.resolved.as_ref(), out.tool) else {
            return paths;
        };
        if !r.held_chip || r.chip.v <= 0.0 {
            return paths;
        }
        let t = &self.tools[ti];
        let Some(prof) = Profile::of(&t.tool) else {
            return paths;
        };
        let s = &self.setups[su];
        // the user's ceiling, else the machine's (already held under its limit)
        let machine_max = self
            .lib
            .machine(&s.machine)
            .ok()
            .filter(|m| m.max_feed > 0.0)
            .map(|m| m.max_feed - resolve::FEED_MARGIN);
        let f_max = match (r.max_feed.source, machine_max) {
            (resolve::Source::User, Some(m)) => r.max_feed.v.min(m),
            (resolve::Source::User, None) => r.max_feed.v,
            (_, Some(m)) => m,
            (_, None) => r.feed.v,
        };
        let cell = (t.tool.dc / 30.0).clamp(0.05, 0.25);
        let sc = Sched {
            fz: r.chip.v,
            flutes: t.tool.nof.max(1) as f64,
            rpm: r.rpm.v,
            // the user's ceiling, else the machine's (held FEED_MARGIN under it)
            f_max,
            // the user's floor (none by default)
            f_min: if r.min_feed.source == resolve::Source::User {
                r.min_feed.v
            } else {
                0.0
            },
            cap: feeds::THIN_CAP,
            cell,
            // samples of one diameter, fixed by length
            sample: t.tool.dc,
        };
        // the samples, from an earlier run when every input is the same (memo.rs): they are a
        // function of the paths, the in-process stock they start from, the tool's profile and
        // the schedule's numbers (the cell and sample length among them) alone; the feeds are
        // set from them below as before
        let key = format!("engagement/3 {:?}", ((&paths, &s.ip), (prof, sc)));
        let all = SCHEDULED.get_or(key, || {
            let mut map = HeightMap::of_stock(&s.ip, cell);
            paths
                .iter()
                .map(|p| schedule_samples(p, &mut map, &prof, &sc))
                .collect()
        });
        // an engagement cap asked (adaptive's): the level cutting measured over it, by more than
        // 5° (the model's own rounding), reported. Entries (moves that change height: a helix,
        // a ramp) cut a full slot by design and are not counted
        if let Some(cap) = cap {
            let (mut over, mut most) = (0.0f64, 0.0f64);
            for (p, samples) in paths.iter().zip(all.iter()) {
                let mut from = Vec::with_capacity(p.moves.len());
                let mut at = p.start;
                for m in &p.moves {
                    from.push(at);
                    if let PMove::Rapid { to } | PMove::Line { to, .. } | PMove::Arc { to, .. } = *m {
                        at = to;
                    }
                }
                for (k, smp) in samples.iter().enumerate() {
                    let (level, chord) = match p.moves.get(smp.mv) {
                        Some(PMove::Line { to, .. } | PMove::Arc { to, .. }) => {
                            let a = from[smp.mv];
                            (
                                to[2] == a[2],
                                ((to[0] - a[0]).ipow(2) + (to[1] - a[1]).ipow(2)).sqrt(),
                            )
                        }
                        _ => (false, 0.0),
                    };
                    if let Some(e) = smp.engage
                        && level
                    {
                        let deg = e.phi.to_degrees();
                        if deg > cap + 5.0 {
                            // a move's samples are equal pieces: the gap to a neighbour of the
                            // same move, else (one sample) the move's chord
                            let same = |j: usize| samples.get(j).filter(|o| o.mv == smp.mv);
                            let len = if let Some(q) = k.checked_sub(1).and_then(same) {
                                smp.s - q.s
                            } else if let Some(q) = same(k + 1) {
                                q.s - smp.s
                            } else {
                                chord
                            };
                            over += len;
                            most = most.max(deg);
                        }
                    }
                }
            }
            if over > 0.0 {
                // the planner's limit that failed, not the user's: no remedy offered (none is
                // known to hold in general); 175° and over is a slot to the measure's rounding
                let slot = if most >= 175.0 { ", a full slot" } else { "" };
                self.warnings.push(format!(
                    "{}: on {:.0} mm of the cut the tool engages more than its {}° cap (up to {:.0}°{slot}). The adaptive path couldn't keep to the cap there, so it cuts heavier than asked.",
                    out.name,
                    over,
                    mm(cap),
                    most
                ));
            }
        }
        // the cutting force at the actual speed: the stock's rows, else the group's
        let part = &self.parts[s.part];
        let kg = self.lib.group(&part.group).map(|g| match part.stock.as_ref() {
            Some(st) => st.apply(g, r.vc.v),
            None => g.clone(),
        });
        let spindle_kw = self
            .lib
            .machine(&s.machine)
            .ok()
            .and_then(|m| resolve::power_at(&m.power, r.rpm.v));
        let caps: Vec<(f64, &str)> = [
            (r.max_power_ask, "max_power"),
            (
                r.max_torque_ask
                    .map(|t| t * std::f64::consts::PI * r.rpm.v / 30.0e3),
                "max_torque",
            ),
            (spindle_kw, "the spindle's power"),
            // δ ∝ F = 2 Mc/D: the deflection limit as a torque, then as power at the rpm
            (
                r.max_deflection_ask.zip(self.beam_of(ti)).map(|(lim, b)| {
                    let per_nm = feeds::tip_deflection(2000.0 / t.tool.dc, &b);
                    lim / per_nm * std::f64::consts::PI * r.rpm.v / 30.0e3
                }),
                "max_deflection",
            ),
        ]
        .into_iter()
        .filter_map(|(c, w)| c.map(|c| (c, w)))
        .collect();
        let (d, re) = (
            t.tool.dc,
            match t.tool.kind {
                Kind::Ball => 0.5 * t.tool.dc,
                Kind::Bull => t.tool.re,
                _ => 0.0,
            },
        );
        let z = t.tool.nof.max(1);
        let mut lowered = 0usize;
        let mut short = 0usize;
        let out_paths: Vec<OpPath> = paths
            .iter()
            .zip(&all)
            .map(|(p, samples)| {
                let n = samples.len();
                // the chip held per sample: a rough class's factor only where the sample's width is
                // under D/2 (a full-width sample keeps the slot chip)
                let rough = match &r.class {
                    Some((n, f)) if n == "rough" && r.slot_chip.is_finite() => Some((r.slot_chip, *f)),
                    _ => None,
                };
                // the chip rule has one home, forge_cam::engage::sample_feeds (fz / max cos θ per
                // sample, at most cap fz, no faster than the next sample, within [f_min, f_max]):
                // at the op's chip, and for a rough op at its class chip, taken where the sample is
                // engaged under 90° (ae < D/2 on a straight cut: the peak chip is thinned)
                let base = sample_feeds(samples, &sc);
                let rough_feed = rough.map(|(slot, f)| {
                    (
                        sample_feeds(samples, &Sched { fz: slot * f, ..sc }),
                        sample_feeds(samples, &Sched { fz: slot, ..sc }),
                    )
                });
                let chosen = |k: usize| -> f64 {
                    match (&rough_feed, samples[k].engage) {
                        (Some((rf, _)), Some(g))
                            if g.phi < std::f64::consts::FRAC_PI_2 && g.cos_max < 1.0 =>
                        {
                            rf[k]
                        }
                        (Some((_, sf)), _) => sf[k],
                        (None, _) => base[k],
                    }
                };
                let mut feed: Vec<(f64, bool)> = Vec::with_capacity(n);
                for (k, smp) in samples.iter().enumerate() {
                    let mut f = chosen(k);
                    // across a change of class target: still no faster than the next sample
                    if k + 1 < n {
                        f = f.min(chosen(k + 1));
                    }
                    let mut fz = f / (sc.flutes * sc.rpm).max(1e-9);
                    let mut capped = false;
                    // power, torque and deflection: the feed lowered (only lowered) to the
                    // tightest cap, exactly (P ∝ fz^(1 − mc))
                    if let (Some(g), Some(e)) = (kg.as_ref(), smp.engage) {
                        let cut = feeds::Cut {
                            d,
                            flutes: z,
                            ball: re >= 0.5 * d,
                            carbide: false,
                            ap: e.ap.max(0.0),
                            ae: e.ae.max(0.0),
                        };
                        let ct = feeds::contact(d, re, cut.ap, 0.0);
                        let dr = if re >= 0.5 * d { ct.d_eff } else { d };
                        let pw = feeds::at_contact(g, &cut, fz, r.rpm.v, ct, dr).power;
                        if pw > 0.0 && g.mc < 1.0 {
                            for (cap, _) in &caps {
                                let now = feeds::at_contact(g, &cut, fz, r.rpm.v, ct, dr).power;
                                if now > *cap {
                                    fz *= forge_math::dmath::powf(cap / now, 1.0 / (1.0 - g.mc));
                                    capped = true;
                                    lowered += 1;
                                }
                            }
                        }
                    }
                    if capped {
                        f = fz * sc.flutes * sc.rpm;
                        if f <= sc.f_min {
                            short += 1;
                            f = sc.f_min;
                        }
                    }
                    feed.push((f, capped));
                }
                let mut moves = Vec::with_capacity(p.moves.len() + n);
                let mut k = 0;
                for (mi, mv) in p.moves.iter().enumerate() {
                    let start = k;
                    while k < n && samples[k].mv == mi {
                        k += 1;
                    }
                    if start == k {
                        moves.push(*mv);
                        continue;
                    }
                    // the move's own feed, where it was set above the chip rule's (a link through
                    // cleared air, adaptive's: nothing to cut, so no chip to hold); any contact at
                    // all keeps the chip rule (forge_cam::engage::schedule's rule, TOOLPATH-QUALITY)
                    let own = match *mv {
                        PMove::Line { f, .. } | PMove::Arc { f, .. } => f,
                        _ => 0.0,
                    };
                    // adaptive's passes are long arcs and lines: each move whole, one F, the lowest
                    // its samples call for (a move wholly in air keeps its own feed where higher)
                    if kind == "adaptive" {
                        let air = samples[start..k].iter().all(|sm| sm.engage.is_none());
                        let lo = feed[start..k].iter().map(|x| x.0).fold(f64::INFINITY, f64::min);
                        let f = if air && own > lo {
                            own.min(sc.f_max.max(sc.f_min))
                        } else {
                            lo
                        };
                        moves.push(match *mv {
                            PMove::Line { to, phase, .. } => PMove::Line { to, f, phase },
                            PMove::Arc { to, c, cw, .. } => PMove::Arc { to, c, cw, f },
                            other => other,
                        });
                        continue;
                    }
                    // every fixed-length sample is its own move: no joins of any kind (the post
                    // does not repeat an F word equal to the one before)
                    for i in start..k {
                        let (end, mut f) = (samples[i].end, feed[i].0);
                        if samples[i].engage.is_none() && own > f {
                            f = own.min(sc.f_max.max(sc.f_min));
                        }
                        moves.push(match *mv {
                            PMove::Line { phase, .. } => PMove::Line { to: end, f, phase },
                            PMove::Arc { c, cw, .. } => PMove::Arc { to: end, c, cw, f },
                            other => other,
                        });
                    }
                }
                OpPath {
                    tool: p.tool,
                    start: p.start,
                    moves,
                    rpm: p.rpm,
                    coolant: p.coolant,
                }
            })
            .collect();
        if lowered > 0 {
            self.warnings.push(format!(
                "{}: the feed was lowered on {lowered} sample(s) to hold power/torque ({})",
                out.name,
                caps.iter().map(|c| c.1).collect::<Vec<_>>().join(", ")
            ));
        }
        if short > 0 {
            self.warnings.push(format!(
                "{}: the user's min_feed holds {short} sample(s) above the power/torque cap",
                out.name
            ));
        }
        out_paths
    }

    /// A drilling tool's feeds and speeds: the user's over the drill's preset over the group's
    /// `[[drill]]` row for its substrate (forge_tooling::resolve::drilling).
    fn drill_resolve(
        &self,
        su: usize,
        ti: usize,
        ask: &resolve::DrillAsk,
        depth: f64,
        d_cut: Option<f64>,
    ) -> Result<resolve::DrillResolved, String> {
        self.drill_resolve_in(su, ti, ask, depth, d_cut, false)
    }

    /// `drill_resolve` on the group's `[[counterbore]]` rows (`counterbore`) or `[[drill]]` rows.
    fn drill_resolve_in(
        &self,
        su: usize,
        ti: usize,
        ask: &resolve::DrillAsk,
        depth: f64,
        d_cut: Option<f64>,
        counterbore: bool,
    ) -> Result<resolve::DrillResolved, String> {
        let part = &self.parts[self.setups[su].part];
        let m = self
            .lib
            .machine(&self.setups[su].machine)
            .map_err(|e| e.to_string())?;
        let t = &self.tools[ti];
        let sub = feeds::Substrate::of(&t.tool.material);
        let preset = t.tool.preset_for(&part.group, "general").map(|(p, c, _)| (p, c));
        let table = |g: &str, s: &str| {
            if counterbore {
                self.lib.counterbore(g, s)
            } else {
                self.lib.drilling(g, s)
            }
        };
        let row = match sub {
            feeds::Substrate::Carbide => table(&part.group, "carbide"),
            feeds::Substrate::Hss => table(&part.group, "hss"),
            _ => None,
        };
        resolve::drilling(
            ask,
            &resolve::DrillTool {
                d: d_cut.unwrap_or(t.tool.dc).min(t.tool.dc),
                flutes: t.tool.nof.max(2),
                point: t.tool.angle,
                substrate: sub,
                preset,
            },
            self.lib.group(&part.group),
            part.stock.as_ref(),
            row,
            &resolve::Spindle {
                rpm: m.rpm,
                max_feed: m.max_feed,
                power: &m.power,
            },
            depth,
        )
        .map(|mut r| {
            if t.tool.kind == Kind::Spot && preset.is_none() {
                // no spot-drill data read: the twist-drill row is borrowed, at the diameter the
                // spot cuts to
                for v in [&mut r.f, &mut r.feed, &mut r.vc] {
                    if v.source == resolve::Source::Material {
                        v.note = format!(
                            "twist-drill data borrowed for a spot drill (no spot data read), at Ø{:.2}; {}",
                            d_cut.unwrap_or(t.tool.dc),
                            v.note
                        );
                    }
                }
            }
            r
        })
        .ok_or_else(|| {
            format!(
                "NoDrillingData: No {} data for {} `{}` ({}) in material group `{}` ({}): the tool has no preset, the library no [[{}]] row, and the op gives no `vc:`/`rpm:` and `f:`/`feed:`.",
                if counterbore { "counterboring" } else { "drilling" },
                if counterbore { "counterbore" } else { "drill" },
                t.tool.id,
                sub.name(),
                part.group,
                part.material_note,
                if counterbore { "counterbore" } else { "drill" },
            )
        })
    }

    /// Tool `ti` as a cantilever out of its holder: its stick-out, flutes at the tip at the
    /// substrate's equivalent diameter, the shank above; None when the substrate has no
    /// elastic record (cutting.toml `[[substrate]]`).
    fn beam_of(&self, ti: usize) -> Option<feeds::Beam> {
        let t = &self.tools[ti];
        let sub = match feeds::Substrate::of(&t.tool.material) {
            feeds::Substrate::Carbide => "carbide",
            feeds::Substrate::Hss => "hss",
            _ => return None,
        };
        let e = self.lib.substrate(sub)?;
        Some(feeds::Beam {
            stickout: t.stickout,
            lcf: t.tool.lcf,
            de: e.de_ratio * t.tool.dc,
            dcon: if t.tool.dcon > 0.0 { t.tool.dcon } else { t.tool.dc },
            e_mpa: e.e_mpa,
        })
    }

    /// A stock material by name: (its forge-material name, its ISO 513 group, how they were
    /// found). The group is the material's `[[stock]]` record's, else its family's ISO 513
    /// class; None when the name is unknown or its family has no class.
    /// A forge-material record's family, by its name.
    /// A forge-material record's hardness band: its `machining.hardness_hb`, else its
    /// `machining.hardness_hrc` read as Brinell (feeds::hb_of_hrc), banded at the makers' class
    /// edges (feeds::hardness_band_of_hb); None where the record cites no hardness.
    fn stock_hardness(name: &str, dir: &Path) -> Option<&'static str> {
        let libs = forge_material::Libraries::cached(Some(dir));
        let (_, m) = libs.find(name)?;
        let hb = match (
            m.extra("machining.hardness_hb"),
            m.extra("machining.hardness_hrc"),
        ) {
            (Some(forge_material::Value::Num(hb)), _) => *hb,
            (_, Some(forge_material::Value::Num(hrc))) => feeds::hb_of_hrc(*hrc),
            _ => return None,
        };
        feeds::hardness_band_of_hb(hb)
    }

    /// A reamer's feeds and speeds and its pre-drill: the user's over the reamer's preset over
    /// the group's `[[ream]]` row for its substrate, the allowance from `[[ream_allowance]]`
    /// (forge_tooling::resolve::reaming). Err: no data for the group, or a check over its limit.
    fn ream_resolve(
        &self,
        su: usize,
        reamer: &forge_tooling::Tool,
        allowance: Option<f64>,
    ) -> Result<resolve::ReamResolved, String> {
        let part = &self.parts[self.setups[su].part];
        let m = self
            .lib
            .machine(&self.setups[su].machine)
            .map_err(|e| e.to_string())?;
        let sub = feeds::Substrate::of(&reamer.material);
        let sub_name = match sub {
            feeds::Substrate::Carbide => "carbide",
            feeds::Substrate::Hss => "hss",
            _ => "",
        };
        let preset = reamer.preset_for(&part.group, "general").map(|(p, c, _)| (p, c));
        let r = resolve::reaming(
            &resolve::ReamAsk {
                allowance,
                ..resolve::ReamAsk::default()
            },
            &resolve::DrillTool {
                d: reamer.dc,
                flutes: reamer.nof.max(2),
                point: reamer.angle,
                substrate: sub,
                preset,
            },
            self.lib.group(&part.group),
            part.stock.as_ref(),
            self.lib.ream(&part.group, sub_name),
            self.lib.ream_allowance(sub_name),
            &resolve::Spindle {
                rpm: m.rpm,
                max_feed: m.max_feed,
                power: &m.power,
            },
        )
        .filter(|r| r.feed.v.is_finite() && r.rpm.v.is_finite())
        .ok_or_else(|| {
            format!(
                "NeedData: no reaming data for reamer {} ({}) in group {}: give the reamer a preset for the group",
                reamer.id, reamer.material, part.group
            )
        })?;
        if let Some(c) = r.checks.iter().find(|c| c.verdict == Verdict::Fail) {
            return Err(format!(
                "reamer {}: {} {:.3} {} over the limit {:.3} ({})",
                reamer.id, c.what, c.value, c.unit, c.limit, c.why
            ));
        }
        if !r.predrill.v.is_finite() {
            return Err(format!(
                "reamer {}: {}",
                reamer.id,
                r.checks
                    .iter()
                    .find(|c| c.what == "allowance")
                    .map_or("no reaming allowance".to_string(), |c| c.why.clone())
            ));
        }
        Ok(r)
    }

    fn stock_family(name: &str, dir: &Path) -> Option<String> {
        forge_material::Libraries::cached(Some(dir))
            .find(name)
            .map(|(_, m)| m.family.clone())
    }

    fn stock_material(&self, name: Option<&str>, dir: &Path) -> (Option<String>, Option<String>, String) {
        let Some(name) = name else {
            return (None, None, "the part has no material: give it one (`material` in the part, or part(.., material:)) or part(.., group:)".into());
        };
        let libs = forge_material::Libraries::cached(Some(dir));
        let Some((_, m)) = libs.find(name) else {
            return (
                None,
                None,
                format!(
                    "no material `{name}` in the material libraries; near: {}",
                    libs.near(name).join(", ")
                ),
            );
        };
        if let Some(forge_material::Value::Str(g)) = m.extra("machining.iso513") {
            return (
                Some(m.name.clone()),
                Some(g.clone()),
                format!(
                    "{} (ISO 513 group {g} from its record: {})",
                    m.name,
                    m.source_of("machining.iso513")
                ),
            );
        }
        match feeds::iso_group_of_family(&m.family) {
            Some(g) => (
                Some(m.name.clone()),
                Some(g.into()),
                format!("{} (family {}: ISO 513 group {g})", m.name, m.family),
            ),
            None => (
                Some(m.name.clone()),
                None,
                format!(
                    "{} is family {}, which ISO 513 does not class: no cutting data (give vc/rpm and fz/feed)",
                    m.name, m.family
                ),
            ),
        }
    }

    /// The op's feeds and speeds: the user's (op over tool) over the tool's preset for the
    /// part's group over the group's data, clamped by the machine (forge_tooling::resolve).
    /// The resolved cut of tool `ti` at width ae and depth ap for an op of `kind`, by the
    /// layered resolver (`resolve_for`); for the hole plan's counterbore, countersink and
    /// pocketed counterbore steps.
    fn feeds_for(&self, su: usize, ti: usize, kind: &str, ae: f64, ap: f64) -> Option<feeds::Feeds> {
        let ask = Ask {
            ae: Some(ae),
            ap: Some(ap),
            ..Ask::default()
        };
        self.resolve_for(su, ti, kind, &ask, (ae, ap)).map(|r| r.feeds)
    }

    fn resolve_for(
        &self,
        su: usize,
        ti: usize,
        kind: &str,
        ask: &Ask,
        nominal: (f64, f64),
    ) -> Option<resolve::Resolved> {
        let group_name = &self.parts[self.setups[su].part].group;
        let g = self.lib.group(group_name);
        let m = self.lib.machine(&self.setups[su].machine).ok()?;
        let t = &self.tools[ti];
        // the op's class (Tool::class_for: slot, rough, a narrow contour finishes, general);
        // the tool's preset for it (Tool::preset_for); a classed preset carries its class itself
        // a tool the hole plan adds itself carries no asks of its own
        let asked = ask.over(self.tool_asks.get(ti).copied().unwrap_or_default());
        let width = asked.ae.unwrap_or(nominal.0);
        let class = t.tool.class_for(kind, width, group_name);
        // the part's stock material picks the maker's row for it where the tool has one
        // (Tool::preset_for_material); else the class's representative
        let material = &self.parts[self.setups[su].part].material;
        let (preset, classed) = match material
            .as_deref()
            .and_then(|m| t.tool.preset_for_material(group_name, class, m))
        {
            Some((p, c)) => (Some((p, c)), true),
            None => match t.tool.preset_for(group_name, class) {
                Some((p, c, classed)) => (Some((p, c)), classed),
                None => (None, false),
            },
        };
        // no preset: the tool's generic class (P10 of the makers' rows for its class,
        // data/generic.toml); its own op/slot chip ratio is the class factor where it has one
        let gu = if preset.is_none() {
            let tc = feeds::ToolClass {
                family: self.parts[self.setups[su].part].family.as_deref(),
                hardness: self.parts[self.setups[su].part].hardness,
                tier: None,
                flutes: Some(t.tool.nof.max(1)),
                coated: feeds::ToolClass::coated(&t.tool.coating),
                helix: None,
            };
            self.lib.generic_use(group_name, class, &tc)
        } else {
            None
        };
        let class_rec = if classed || class == "slot" || class == "general" {
            None
        } else {
            self.lib.op_class(class)
        };
        let class_src = class_rec
            .and_then(|c| c.cites.first())
            .map_or("", |c| c.source.as_str());
        let generic_factor = gu.filter(|_| class_rec.is_some()).and_then(|u| u.class_factor());
        let class_note;
        let class_val = match (generic_factor, class_rec) {
            (Some(f), Some(c)) => {
                class_note = format!(
                    "P10 {} chip over P10 slot chip of class {} (data/generic.toml)",
                    c.name,
                    gu.map_or(String::new(), |u| u.op.class())
                );
                Some((c.name.as_str(), f, class_note.as_str()))
            }
            (None, Some(c)) => Some((c.name.as_str(), c.chip_factor, class_src)),
            _ => None,
        };
        // hardness unknown where the group's classes split by hardness: the pooled class is
        // the conservative default, and the note says what would sharpen it (coordinator's rule)
        let pooled_note = gu
            .filter(|_| self.parts[self.setups[su].part].hardness.is_none())
            .and_then(|u| {
                let banded = ["soft", "21-36HRC", "36-50HRC"].into_iter().any(|b| {
                    let tc = feeds::ToolClass {
                        family: self.parts[self.setups[su].part].family.as_deref(),
                        hardness: Some(b),
                        tier: None,
                        flutes: Some(t.tool.nof.max(1)),
                        coated: feeds::ToolClass::coated(&t.tool.coating),
                        helix: None,
                    };
                    self.lib
                        .generic(group_name, class, &tc)
                        .is_some_and(|g| g.hardness == b && g.vc.p10 != u.op.vc.p10)
                });
                banded.then_some(
                    "; hardness unknown: pooled over the hardness classes (conservative) — name the alloy and condition (e.g. material: \"1045 cold drawn\") for realistic speeds",
                )
            });
        let part = &self.parts[self.setups[su].part];
        let stock = part.stock.as_ref();
        let mut r = resolve::milling_on(
            &asked,
            &resolve::ToolData {
                d: t.tool.dc,
                flutes: t.tool.nof.max(1),
                ball: t.tool.kind == Kind::Ball,
                re: if t.tool.kind == Kind::Bull { t.tool.re } else { 0.0 },
                substrate: feeds::Substrate::of(&t.tool.material),
                coating: &t.tool.coating,
                beam: self.beam_of(ti),
                class: class_val,
                preset,
                generic: gu,
            },
            g,
            stock,
            &resolve::Spindle {
                rpm: m.rpm,
                max_feed: m.max_feed,
                power: &m.power,
            },
            nominal,
        )?;
        if let Some(n) = pooled_note {
            r.vc.note.push_str(n);
        }
        Some(r)
    }

    /// A probing op: `probe_wcs` (a feature's position for a work offset) or `inspect` (one
    /// surface point's deviation from nominal). Its path is posted and certified like any op's,
    /// with the probe's rules (forge-cam: non-cutting everywhere but the ball in its window).
    fn probe_op(&mut self, name: &str, kind: &str, a: &BTreeMap<String, V>) -> Result<V, String> {
        let su = match a.get("#0") {
            Some(V::Setup(i)) => *i,
            _ => return Err(format!("{kind}(SETUP, tool: PROBE, ..)")),
        };
        let ti = match a.get("tool") {
            Some(V::Tool(i)) if self.tools[*i].probe => *i,
            Some(V::Tool(_)) => {
                return Err(format!(
                    "{kind}: tool: a probe (made with probe(..)), not a cutter"
                ));
            }
            _ => return Err(format!("{kind}: missing `tool:` (a probe)")),
        };
        let s = &self.setups[su];
        let at = a
            .get("at")
            .and_then(tuple3)
            .ok_or(format!("{kind}: at: (x, y, z) in the part's frame"))?;
        let entry = get_num(a, "entry", Some((2.0 * s.clearance).max(0.5)))?;
        let mut wcs = None;
        let mut normal = None;
        let mut nominal = None;
        let mut tol = None;
        let (mut size, mut axis, mut corner) = (0.0, 0, [1.0, 1.0]);
        let pkind = if kind == "inspect" {
            let n = a
                .get("normal")
                .and_then(tuple3)
                .ok_or("inspect: normal: (nx, ny, nz), out of the material")?;
            let l = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
            if l.is_nan() || l <= 0.0 {
                return Err("inspect: normal: a direction".into());
            }
            normal = Some([n[0] / l, n[1] / l, n[2] / l]);
            let t = get_num(a, "tol", None)?;
            if t.is_nan() || t <= 0.0 {
                return Err("inspect: tol: the ± tolerance, > 0".into());
            }
            tol = Some(t);
            nominal = Some(get_num(a, "nominal", Some(0.0))?);
            "inspect".to_string()
        } else {
            let k = get_str(a, "kind", None)?;
            if !matches!(
                k.as_str(),
                "surface" | "bore" | "boss" | "web" | "pocket" | "corner"
            ) {
                return Err(format!(
                    "kind: `{k}` is not one of surface, bore, boss, web, pocket, corner"
                ));
            }
            axis = match get_str(a, "axis", Some("x"))?.as_str() {
                "x" => 0,
                "y" => 1,
                o => return Err(format!("axis: `{o}` is not x or y")),
            };
            corner = match a.get("side") {
                None => [1.0, 1.0],
                Some(V::Tuple(t)) if t.len() == 2 => [
                    num(&t[0]).ok_or("side: (±1, ±1)")?,
                    num(&t[1]).ok_or("side: (±1, ±1)")?,
                ],
                Some(_) => return Err("side: (±1, ±1), the corner's free side".into()),
            };
            wcs = match a.get("wcs") {
                None => None,
                Some(V::Num(n)) if (54.0..=59.0).contains(n) && n.fract() == 0.0 => Some(*n as u32),
                Some(_) => return Err("wcs: 54 to 59".into()),
            };
            if !matches!(k.as_str(), "surface" | "corner") {
                size = get_num(a, "size", None)?;
            }
            k
        };
        let plan = probing::Plan {
            kind: if pkind == "inspect" {
                "surface".into()
            } else {
                pkind.clone()
            },
            at,
            size,
            axis,
            corner,
            approach: get_num(a, "approach", Some(5.0))?,
            over: get_num(a, "over", Some(1.0))?,
            entry,
            feed: get_num(a, "feed", Some(100.0))?,
            link_feed: get_num(a, "link_feed", Some(1000.0))?,
            clear_gap: s.clearance,
            clear: s.heights.clear,
            top: s.stock.max[2] + s.clearance,
        };
        let ball = self.tools[ti].tool.dc;
        let mut out = OpOut {
            name: name.into(),
            kind: if kind == "inspect" { "inspect" } else { "probe_wcs" },
            setup: su,
            tool: Some(ti),
            paths: vec![],
            feeds: None,
            resolved: None,
            drilled: Vec::new(),
            checks: vec![],
            pairs: 0,
            cells: 0,
            status: "built",
            refusal: None,
            code: None,
            fix: None,
            moves: 0,
            length_cut: 0.0,
            length_rapid: 0.0,
            time_s: 0.0,
            least: f64::INFINITY,
            plan: vec![],
            leave: 0.0,
            target: None,
            removals: vec![],
            posted: vec![],
            stock_before: Some(s.ip.clone()),
            voids: vec![],
            deepest: f64::INFINITY,
            finish: None,
            probe: None,
            coolant: None,
            comp: None,
            held: None,
            stop: None,
        };
        let built = match normal {
            // inspect: one point along its own normal
            Some(n) => probing::path_along(&plan, ti, ball, n),
            None => probing::path(&plan, ti, ball),
        };
        match built {
            Ok((p, points)) => {
                out.paths = vec![p];
                out.probe = Some(probing::ProbeOut {
                    measures: match pkind.as_str() {
                        "surface" => "z",
                        "bore" | "boss" => "centre and diameter",
                        "web" | "pocket" => "centre and width",
                        "corner" => "corner x y",
                        _ => "deviation along the normal",
                    },
                    kind: pkind,
                    points,
                    wcs,
                    // a G38.2 post leaves the result in the control's variables; nothing here
                    // writes the work offset from them
                    sets_wcs: false,
                    nominal,
                    tol,
                    over: plan.over,
                    entry: plan.entry,
                });
            }
            Err(e) => {
                out.status = "refused";
                let (code, words) = split_code(&e);
                out.code = code;
                out.refusal = Some(words);
            }
        }
        self.ops.push(out);
        Ok(V::Op(self.ops.len() - 1))
    }

    fn op(&mut self, name: &str, kind: &str, a: &BTreeMap<String, V>) -> Result<V, String> {
        let su = match a.get("#0") {
            Some(V::Setup(i)) => *i,
            _ => return Err(format!("{kind}(SETUP, ..)")),
        };
        let resolved;
        let a = if a
            .values()
            .any(|v| matches!(v, V::Height { .. } | V::Chain { .. }))
        {
            resolved = self.heights_in(su, a)?;
            &resolved
        } else {
            a
        };
        check_op_numbers(a)?;
        // G8's vise record, read (and cached) before the setup is borrowed
        let vise = match self.setups[su].vise.clone() {
            Some(n) => {
                let rec = self.vise_record(&n).ok().flatten();
                Some((n, rec))
            }
            None => None,
        };
        let s = &self.setups[su];
        let part = &self.parts[s.part];
        let mut out = OpOut {
            name: name.into(),
            kind: match kind {
                "facing" => "facing",
                "contour" => "contour",
                "pocket" => "pocket",
                "clear" => "clear",
                "adaptive" => "adaptive",
                "engrave" => "engrave",
                "slot" => "slot",
                "thread_mill" => "thread_mill",
                "edge_break" => "edge_break",
                "bore" => "bore",
                "parallel" => "parallel",
                "waterline" => "waterline",
                "zlevel" => "zlevel",
                "pencil" => "pencil",
                "scallop" => "scallop",
                "rest" => "rest",
                "steep_shallow" => "steep_shallow",
                "spiral" => "spiral",
                "radial" => "radial",
                "ramping" => "ramping",
                "flat" => "flat",
                _ => "drill",
            },
            setup: su,
            tool: None,
            paths: vec![],
            feeds: None,
            resolved: None,
            drilled: vec![],
            checks: vec![],
            pairs: 0,
            cells: 0,
            status: "built",
            refusal: None,
            code: None,
            fix: None,
            moves: 0,
            length_cut: 0.0,
            length_rapid: 0.0,
            time_s: 0.0,
            least: f64::INFINITY,
            plan: vec![],
            // G4 grows the part by the most stock any op leaves, either way
            leave: get_num(a, "leave", Some(0.0))?.max(get_num(a, "leave_axial", Some(0.0))?),
            target: None,
            removals: vec![],
            stock_before: Some(s.ip.clone()),
            voids: vec![],
            deepest: f64::INFINITY,
            finish: None,
            posted: vec![],
            probe: None,
            coolant: None,
            comp: None,
            held: None,
            stop: None,
        };
        let mut voids: Vec<(Option<Region>, f64)> = vec![];
        let paths: Result<Vec<OpPath>, String> = match kind {
            "drill" => self.plan_holes(su, a, &mut out, &mut voids),
            _ => {
                let ti = match a.get("tool") {
                    Some(V::Tool(i)) => *i,
                    _ => return Err("`tool:` is missing".to_string()),
                };
                out.tool = Some(ti);
                // the stock left on floors (Fusion's axial stock to leave): each floor raised
                // by it; `leave` stays the radial stock, on walls
                let ax = get_num(a, "leave_axial", Some(0.0))?;
                if !ax.is_finite() {
                    return Err("`leave_axial` must be a length in mm".into());
                }

                let d = self.tools[ti].tool.dc;
                let lcf = self.tools[ti].tool.lcf;
                let mut ask = ask_of(a)?;
                // the 3-axis ops: `step:` is the step-down (as in 2D), `sample:` the spacing along a
                // pass; `down:` is step's old name, accepted for one train with a warning
                if surf3d(kind) {
                    if a.contains_key("down") && a.contains_key("step") {
                        return Err(format!(
                            "{kind}: `down:` and `step:` both given: `down:` is the old name of `step:` (the step-down); keep `step:` only"
                        ));
                    }
                    if kind == "parallel" && a.contains_key("step") {
                        return Err("parallel: `step:` no longer means the spacing along a pass: write `sample:` for that (`step:` is the step-down, which parallel has none of)".into());
                    }
                    if a.contains_key("down") {
                        self.warnings.push(format!(
                            "{name}: `down:` is now `step:` (the step-down, as in the 2D ops); `down:` is accepted until the next train"
                        ));
                    }
                }
                // 3-axis ops: `step:` is the step-down (step_down); the others: `ap` is `step` (the
                // depth per level) under its cutting-data name, one of them
                let step = if surf3d(kind) {
                    step_down(a, 0.5 * d)?
                } else {
                    match (a.get("step"), ask.ap) {
                        (Some(_), Some(_)) => return Err(format!("{kind}: give `step` or `ap`, not both")),
                        (_, Some(ap)) => ap,
                        (Some(_), None) => get_num(a, "step", None)?,
                        (None, None) => 0.5 * d,
                    }
                };
                if a.contains_key("step") && !surf3d(kind) {
                    ask.ap = Some(step);
                }
                // a helical entry at this angle (degrees) where it fits; else plunges
                let ramp = match a.get("ramp") {
                    None => None,
                    Some(V::Num(x)) if *x > 0.0 && *x <= 30.0 => Some(*x),
                    Some(_) => return Err("`ramp` must be an angle over 0° and at most 30°".into()),
                };
                // `ae` is a clearing op's `stepover` under its cutting-data name; one of them.
                // Offset clearing (clear, pocket) cuts its stepover wide; the op's nominal
                // engagement (ae, ap) is used where the user gives none.
                let stepover = match (a.contains_key("stepover"), ask.ae) {
                    (true, Some(_)) => return Err(format!("{kind}: give `stepover` or `ae`, not both")),
                    (true, None) => get_num(a, "stepover", None)?,
                    (false, Some(ae)) => ae,
                    (false, None) => 0.4 * d,
                };
                // the radial engagement the feed is set for where the user gives none (chip
                // thinning credits ae < D/2): what the op cuts at most along its passes, never
                // less (TOOLPATH-QUALITY, cam/quality: slots and a clear's first pass cut full
                // width; what a contour meets is not known here, so no thinning credit)
                let nominal = match kind {
                    "facing" => (0.7 * d, step.min(lcf)),
                    "clear" | "pocket" => {
                        ask.ae = Some(stepover);
                        (stepover, step)
                    }
                    // the whole width: a slot, and a helix down a closed hole (bore)
                    // the engagement cap's width of cut: ae = D (1 − cos φ) / 2
                    "adaptive" => {
                        let phi = get_num(a, "engagement", Some(60.0))?;
                        (0.5 * d * (1.0 - forge_math::dmath::cos(phi.to_radians())), step)
                    }
                    "slot" | "bore" => (d, step),
                    "contour" => (0.5 * d, step),
                    _ => (0.1 * d, step),
                };
                // a thread mill cuts on a circle inside the bore: its engagement and the edge's
                // speed are the arc's (feeds-speeds.md §2.3, concave: material outside the bore
                // r_b, centre path r_c = r_m − r_t): cos φ = (r_b² − r_c² − r_t²)/(2 r_c r_t);
                // the edge at r_m moves r_m/r_c faster than the centre, so the centre is fed r_c/r_m
                let mut arc = None;
                let mut nominal = nominal;
                let mut arc_phi = None;
                if kind == "thread_mill"
                    && let Some(V::Holes(pi, hn)) = a.get("#1")
                    && let Some(h) = self.parts[*pi].holes.iter().find(|x| &x.name == hn)
                    && let Some((major, _)) = h.thread
                {
                    let (rb, rm, rt) = (0.5 * h.d, 0.5 * major, 0.5 * d);
                    let rc = rm - rt;
                    if rc > 0.0 && rt > 0.0 {
                        // as the straight cut of the same angle: ae = D (1 − cos φ)/2
                        let c = (rb * rb - rc * rc - rt * rt) / (2.0 * rc * rt);
                        let c = c.clamp(-1.0, 1.0);
                        nominal.0 = 0.5 * d * (1.0 - c);
                        arc_phi = Some(forge_math::dmath::acos_clamped(c).to_degrees());
                        arc = Some((rc, rm));
                    }
                }
                let mut rs = self.resolve_for(su, ti, kind, &ask, nominal);
                if let (Some(phi), Some(r)) = (arc_phi, rs.as_mut())
                    && r.ae.source == resolve::Source::Default
                {
                    r.ae.note = format!(
                        "the thread's engagement on its arc in the bore: φ = {phi:.1}° (feeds-speeds.md §2.3)"
                    );
                }
                if let (Some((rc, rm)), Some(r)) = (arc, rs.as_mut())
                    && r.held_chip
                {
                    let k = rc / rm;
                    r.feed.v *= k;
                    r.feed.note = format!(
                        "at the tool's centre on r {rc:.3}: the edge at the major radius {rm:.3} moves {:.3}x faster (feeds-speeds.md §2.3); {}",
                        rm / rc,
                        r.feed.note
                    );
                    r.plunge.v *= k;
                    r.ramp.v *= k;
                    r.lead_in.v *= k;
                }
                let (vf, vp) = match &rs {
                    Some(r) => (r.feed.v, r.plunge.v),
                    None => {
                        let p = &self.parts[s.part];
                        out.status = "refused";
                        out.code = Some("NoCuttingData".into());
                        out.refusal = Some(format!(
                            "No cutting data for tool `{}` in material group `{}` ({}; substrate {}): the op gives no speed or chip, the tool has no preset for the group, and the library has no data for it.",
                            self.tools[ti].tool.id,
                            p.group,
                            p.material_note,
                            feeds::Substrate::of(&self.tools[ti].tool.material).name()
                        ));
                        out.fix = Some(
                            "give the part a material (or part(.., group:)), a tool with a preset for it, or `vc:`/`rpm:` and `chip:`/`fz:`/`feed:` on the op or tool".into(),
                        );
                        (0.0, 0.0)
                    }
                };
                if let Some(r) = &rs {
                    for c in &r.checks {
                        if c.verdict == Verdict::Warn {
                            self.warnings.push(format!("{name}: {} {}", c.what, c.why));
                        }
                    }
                    let mut it = r.checks.iter().filter(|c| c.verdict == Verdict::Fail);
                    if let Some(c) = it.next() {
                        out.status = "refused";
                        out.code = Some("OverLimit".into());
                        out.refusal = Some(format!(
                            "{} would be {} {}, over the limit of {} {} ({}).",
                            cap(c.what),
                            mm(c.value),
                            c.unit,
                            mm(c.limit),
                            c.unit,
                            c.why
                        ));
                        out.fix = Some(format!(
                            "lower the {} (`max_power:`/`max_torque:` lower the feed to fit; or a smaller `ap`/`ae`, another tool or machine)",
                            c.what
                        ));
                    }
                }
                out.feeds = rs.as_ref().map(|r| r.feeds);
                out.resolved = rs;
                // G8: the vise holds the part against the cut
                if out.status != "refused"
                    && let Some((held, refusal)) = self.holding(vise.as_ref(), ti, out.resolved.as_ref())?
                {
                    out.held = Some(held);
                    if let Some((why, fix)) = refusal {
                        out.status = "refused";
                        out.refusal = Some(why);
                        out.fix = Some(fix);
                    }
                }
                if out.status == "refused" {
                    // as a path refusal: not released, and it cuts nothing from the stock
                    self.ops.push(out);
                    return Ok(V::Op(self.ops.len() - 1));
                }
                let h = s.heights;
                if let Some(jobs) = self.prefetch.as_mut() {
                    // the prefetch pass: a 3D generator's call recorded; nothing generated.
                    // Not rest's: its key holds the setup's earlier ops' paths
                    // (`earlier_cuts`), which this pass does not make, so it would be made for
                    // a key the run never asks
                    if GEN3D.contains(&kind) && kind != "rest" {
                        jobs.push(Prefetch {
                            su,
                            kind: kind.to_string(),
                            a: a.clone(),
                            ti,
                            h,
                            feed: (vf, vp),
                        });
                    }
                    out.status = "refused";
                    self.ops.push(out);
                    return Ok(V::Op(self.ops.len() - 1));
                }
                let t = &self.tools[ti];
                match kind {
                    "engrave" => self.engrave(su, a, t, ti, h, (vf, vp), step, false, &mut voids),
                    "slot" => self.engrave(su, a, t, ti, h, (vf, vp), step, true, &mut voids),
                    "parallel" | "waterline" | "zlevel" => {
                        self.surfacing(su, kind, a, ti, h, (vf, vp), &mut voids)
                    }
                    "steep_shallow" | "spiral" | "radial" | "ramping" | "flat" | "scallop" | "pencil"
                    | "rest" => self.finish3d(su, kind, a, ti, h, (vf, vp), &mut out),
                    "thread_mill" => self.thread_mill(su, a, t, ti, h, (vf, vp), &mut out, &mut voids),
                    "edge_break" => self.edge_break(su, a, t, ti, h, (vf, vp), &mut out),
                    "bore" => self.bore(su, a, t, ti, h, (vf, vp), ax, &mut voids),
                    "facing" => {
                        let z = get_num(a, "to", Some(part.bbox.1[2]))? + ax;
                        let p = ops::facing(
                            &s.stock,
                            ops::Cut {
                                tool: t,
                                tidx: ti,
                                h,
                                feed: (vf, vp),
                                ramp_feed: None,
                                lead_feed: None,
                            },
                            ops::Span {
                                top: s.stock.max[2],
                                bottom: z,
                                step,
                            },
                        );
                        voids.push((None, z));
                        Ok(vec![p])
                    }
                    "adaptive" => {
                        // `region: "outside"` (default): the region of `clear` (the stock's
                        // outline grown by D, the part's section as islands); `region:
                        // "pockets"`: each hole and slot of the part's section (as pocket with no
                        // hole named). Cleared by forge_cam::adaptive under one engagement cap.
                        let top = get_num(a, "from", Some(s.stock.max[2]))?;
                        let bottom = get_num(a, "to", None)?;
                        let zmid = 0.5 * (top + bottom);
                        let sec = part
                            .section(zmid, 1e-5)
                            .map_err(|e| e.refusal(&format!("At z = {} mm", mm(zmid))))?;
                        let regions = match get_str(a, "region", Some("outside"))?.as_str() {
                            "outside" => {
                                let islands = outer_or_inner(&sec, true)?;
                                // D + 1 past the stock: room to park the tool beside it, where
                                // the one-way passes start
                                let g = d + 1.0;
                                let q = [
                                    p2(s.stock.min[0] - g, s.stock.min[1] - g),
                                    p2(s.stock.max[0] + g, s.stock.min[1] - g),
                                    p2(s.stock.max[0] + g, s.stock.max[1] + g),
                                    p2(s.stock.min[0] - g, s.stock.max[1] + g),
                                ];
                                let mut loops = vec![Loop {
                                    segs: (0..4)
                                        .map(|i| Seg::Line {
                                            a: q[i],
                                            b: q[(i + 1) % 4],
                                        })
                                        .collect(),
                                }];
                                for l in &islands.loops {
                                    loops.push(l.reversed());
                                }
                                vec![Region { loops }]
                            }
                            // closed pockets: one-direction peels cannot open an entry hole
                            // under the cap, so a closed pocket is cut by pocket(), offset
                            // passes with feeds set from the measured engagement
                            "pockets" => {
                                return Err("adaptive: region \"pockets\" is not offered: use pocket(SETUP, from:, to:, ..), whose feeds follow the engagement".into());
                            }
                            o => return Err(format!("adaptive: region \"{o}\": \"outside\" or \"pockets\"")),
                        };
                        // an advisory hint, never a refusal: on levels shallower than the tool's
                        // diameter the full flute adaptive exists for does not come into play.
                        // Measured (plan_scurve, hops on): at 0.67 D (the RPTU parts' 4 mm levels,
                        // 6 mm tool) clear was 1.4-1.8 x faster (rptu3 67.1 s against 36.6 s, rptu4
                        // 115.3 against 82.6); at 1.48 D (boss, 14.8 mm, 10 mm tool) they tied (162.3
                        // against 161.9 s); from 2.5 D adaptive was 20-56 % faster round a boss or in
                        // an open slot (docs/cam.md)
                        let level = step.min(top - bottom);
                        if level > 0.0 && level < d {
                            self.warnings.push(format!(
                                "{name}: hint: its levels are {level:.1} mm deep, under the tool's {d:.1} mm diameter; on levels this shallow `clear` was 1.4-1.8 x faster than `adaptive` where measured; fix: `clear(...)` with the same tool, from and to"
                            ));
                        }
                        let prm = forge_cam::adaptive::Adaptive {
                            phi_max: get_num(a, "engagement", Some(60.0))?,
                            step: get_num(a, "step_length", Some(0.0))?,
                            leave: get_num(a, "leave", Some(0.0))?,
                            wall_pass: true,
                            sweep: get_num(a, "sweep", Some(0.0))?,
                            two_way: match get_str(a, "passes", Some("one_way"))?.as_str() {
                                "one_way" => false,
                                "two_way" => true,
                                w => {
                                    return Err(format!(
                                        "adaptive: passes: \"{w}\" is not \"one_way\" or \"two_way\""
                                    ));
                                }
                            },
                            // links through cleared air just under the machine's feed limit
                            // (G5 checks every posted F against it)
                            link_feed: 0.999
                                * self.lib.machine(&s.machine).map(|m| m.max_feed).unwrap_or(0.0),
                        };
                        let mut paths = vec![];
                        for rg in &regions {
                            let (path, vs, notes) = adaptive_memo(
                                rg,
                                ops::Cut {
                                    tool: t,
                                    tidx: ti,
                                    h,
                                    feed: (vf, vp),
                                    ramp_feed: None,
                                    lead_feed: None,
                                },
                                ops::Span { top, bottom, step },
                                &s.ip,
                                &prm,
                            )?;
                            for n in &notes {
                                self.warnings.push(format!("{name}: {n}"));
                            }
                            for (v, z) in vs {
                                voids.push((Some(v), z));
                            }
                            paths.push(path);
                        }
                        Ok(paths)
                    }
                    "clear" => {
                        // everything between the stock's outline and the part's section, from a
                        // height down to another: a pocket with the part as islands
                        let top = get_num(a, "from", Some(s.stock.max[2]))?;
                        let bottom = get_num(a, "to", None)? + ax;
                        let zmid = 0.5 * (top + bottom);
                        let r = 0.5 * d;
                        let sec = part
                            .section(zmid, 1e-5)
                            .map_err(|e| e.refusal(&format!("At z = {} mm", mm(zmid))))?;
                        let islands = outer_or_inner(&sec, true)?;
                        // the tool may pass wholly outside the stock: a strip between the part
                        // and the stock's face narrower than the tool is still cleared
                        let g = 2.0 * r;
                        let (x0, y0, x1, y1) = (
                            s.stock.min[0] - g,
                            s.stock.min[1] - g,
                            s.stock.max[0] + g,
                            s.stock.max[1] + g,
                        );
                        let (pa, pb, pc, pd) = (p2(x0, y0), p2(x1, y0), p2(x1, y1), p2(x0, y1));
                        let mut loops = vec![Loop {
                            segs: vec![
                                Seg::Line { a: pa, b: pb },
                                Seg::Line { a: pb, b: pc },
                                Seg::Line { a: pc, b: pd },
                                Seg::Line { a: pd, b: pa },
                            ],
                        }];
                        for l in &islands.loops {
                            loops.push(l.reversed());
                        }
                        let rg = Region { loops };
                        // the in-process stock's box: passes that would cut nothing in it are
                        // left out
                        let (b0, b1) = (s.ip.min, s.ip.max);
                        let q = [
                            p2(b0[0], b0[1]),
                            p2(b1[0], b0[1]),
                            p2(b1[0], b1[1]),
                            p2(b0[0], b1[1]),
                        ];
                        let sbox = Region {
                            loops: vec![Loop {
                                segs: (0..4)
                                    .map(|i| Seg::Line {
                                        a: q[i],
                                        b: q[(i + 1) % 4],
                                    })
                                    .collect(),
                            }],
                        };
                        let p = ops::pocket_in(
                            &rg,
                            ops::Cut {
                                tool: t,
                                tidx: ti,
                                h,
                                feed: (vf, vp),
                                ramp_feed: None,
                                lead_feed: None,
                            },
                            ops::Span { top, bottom, step },
                            stepover,
                            get_num(a, "leave", Some(0.0))?,
                            ramp,
                            Some(&sbox),
                            // the roughing rings' convex corners blended (ops::blend_corners)
                            true,
                        )
                        .map_err(|e| e.refusal(""))?;
                        if stepover <= r
                            && let Some(o) = opening(&rg, r)
                        {
                            voids.push((Some(o), bottom));
                        }
                        Ok(vec![p])
                    }
                    "contour" => {
                        // a chain of the part's edges, in the setup's frame: its loop in place of
                        // the section's, and its height the default bottom
                        let chain = match a.get("chain") {
                            None => None,
                            Some(V::Chain { z, region, .. }) => Some((*z, region.clone())),
                            Some(_) => return Err(format!("`chain:` takes {CHAIN_USE}")),
                        };
                        let top = get_num(a, "from", Some(part.bbox.1[2]))?;
                        let bottom =
                            get_num(a, "to", Some(chain.as_ref().map_or(part.bbox.0[2], |c| c.0)))? + ax;
                        let side = get_str(a, "side", Some("outside"))?;
                        let leave = get_num(a, "leave", Some(0.0))?;
                        let passes = contour_passes(a, d)?;
                        let fin = ops::Finish2d {
                            leads: contour_leads(a, d)?,
                            tabs: contour_tabs(a, d, top - bottom)?,
                        };
                        let rg = match chain {
                            Some((_, rg)) => rg,
                            None => {
                                let zmid = 0.5 * (top + bottom);
                                let sec = part
                                    .section(zmid, 1e-5)
                                    .map_err(|e| e.refusal(&format!("At z = {} mm", mm(zmid))))?;
                                outer_or_inner(&sec, side == "outside")?
                            }
                        };
                        if side == "outside" {
                            // the band the loop sweeps is cleared
                            let r = 0.5 * d;
                            if let Ok((c, _)) = forge_cam_geom::offset::offset(&rg, -(r + leave)) {
                                let cr = forge_cam_geom::boolean::region_of(&c);
                                if std::env::var("FORGE_CAM_DEBUG").is_ok() {
                                    let o = forge_cam_geom::offset::offset(&cr, -r).map(|x| x.0.len());
                                    let i = forge_cam_geom::offset::offset(&cr, r).map(|x| x.0.len());
                                    eprintln!("band: c {} loops; outer {o:?} inner {i:?}", c.len());
                                }
                                if let (Ok((outer, _)), Ok((inner, _))) = (
                                    forge_cam_geom::offset::offset(&cr, -r),
                                    forge_cam_geom::offset::offset(&cr, r),
                                ) && let Ok(band) = forge_cam_geom::boolean::boolean(
                                    &forge_cam_geom::boolean::region_of(&outer),
                                    &forge_cam_geom::boolean::region_of(&inner),
                                    forge_cam_geom::boolean::Op::Diff,
                                ) {
                                    // tabs keep a bridge standing: the band counts as cleared only down to their
                                    // top (less than is cut between them: conservative)
                                    let floor = bottom + fin.tabs.as_ref().map_or(0.0, |t| t.height);
                                    voids.push((Some(forge_cam_geom::boolean::region_of(&band)), floor));
                                }
                            }
                            ops::contour_passes(
                                &rg,
                                ops::Cut {
                                    tool: t,
                                    tidx: ti,
                                    h,
                                    feed: (vf, vp),
                                    ramp_feed: None,
                                    lead_feed: None,
                                },
                                ops::Span { top, bottom, step },
                                leave,
                                true,
                                passes,
                                &fin,
                            )
                            .map(|p| vec![p])
                            .map_err(|e| e.refusal(""))
                        } else {
                            ops::contour_passes(
                                &rg,
                                ops::Cut {
                                    tool: t,
                                    tidx: ti,
                                    h,
                                    feed: (vf, vp),
                                    ramp_feed: None,
                                    lead_feed: None,
                                },
                                ops::Span { top, bottom, step },
                                leave,
                                false,
                                passes,
                                &fin,
                            )
                            .map(|p| vec![p])
                            .map_err(|e| e.refusal(""))
                        }
                    }
                    _ => {
                        // with no hole named: every hole and slot of the part's section between
                        // two heights (its inner loops, each a pocket; islands inside them kept)
                        if a.get("#1").is_none() {
                            let top = get_num(a, "from", None)?;
                            let bottom = get_num(a, "to", None)? + ax;
                            let zmid = 0.5 * (top + bottom);
                            let sec = part
                                .section(zmid, 1e-5)
                                .map_err(|e| e.refusal(&format!("At z = {} mm", mm(zmid))))?;
                            let pockets = pockets_of(&sec)?;
                            let leave = get_num(a, "leave", Some(0.0))?;
                            let mut paths = vec![];
                            // a hole the tool does not fit (a drilled hole in the section) is left
                            // to its own op: skipped, said, and G4 lists what it leaves
                            let total = pockets.len();
                            let mut skipped: Vec<[f64; 4]> = vec![];
                            // a hole that ends above `to:` (a drilled hole's floor or point) is
                            // left to its own op: the section just above the bottom shows
                            // material where it was (when that section can be made)
                            let below = part.section(bottom + 1e-3, 1e-5).ok();
                            let mut shallow: Vec<[f64; 4]> = vec![];
                            let mut cleared: Vec<[f64; 4]> = vec![];
                            for rg in pockets {
                                // (where no section can be made there, a drill point crossing
                                // that height say, the part's hole features decide)
                                let ends = match &below {
                                    Some(sb) => !reaches(sb, &rg),
                                    None => hole_ends_above(&part.holes, &rg, bottom),
                                };
                                if ends {
                                    shallow.push(region_box(&rg));
                                    continue;
                                }
                                // a hole or slot the tool only just fits (no room 1e-3 beyond its
                                // radius: a drilled hole or a slot of the tool's size) is left as
                                // one it does not fit: its own op cuts it (a plunge or a slot),
                                // and its walls at no gap are the costliest to certify
                                if matches!(
                                    forge_cam_geom::offset::offset(&rg, 0.5 * d + leave + 1e-3),
                                    Ok((l, _)) if l.is_empty()
                                ) {
                                    skipped.push(region_box(&rg));
                                    continue;
                                }
                                // only where there is material left: the hole within 2(r + leave)
                                // of the stock still there at the floor (what earlier ops left)
                                let rest = rest_region(&rg, &s.ip, bottom, 0.5 * d + leave);
                                // each piece of it on its own, through all its levels (depth
                                // first: no hop between pieces at every level); a piece whose
                                // material all lies within reach of its outermost pass (within
                                // 2(r + leave) of its edge) gets that pass alone
                                let pieces: Vec<(Region, f64, f64)> = match &rest {
                                    Rest::Cleared => {
                                        cleared.push(region_box(&rg));
                                        continue;
                                    }
                                    Rest::Near(w, inside) => components(w)
                                        .into_iter()
                                        .map(|c| {
                                            let so = if reach_of_edge(&c, inside, 2.0 * (0.5 * d + leave)) {
                                                1e6
                                            } else {
                                                stepover
                                            };
                                            (c, so, leave)
                                        })
                                        .collect(),
                                    // centres: passes from the region's own edge (leave −r puts
                                    // the first pass on it); one pass where all the material is
                                    // within reach of it
                                    Rest::Centres(c, edge_only) => components(c)
                                        .into_iter()
                                        .map(|c| (c, if *edge_only { 1e6 } else { stepover }, -0.5 * d))
                                        .collect(),
                                    Rest::All => vec![(rg.clone(), stepover, leave)],
                                };
                                for (work, so, lv) in pieces {
                                    // a centres piece swept by one pass: its wall run alone
                                    // (forge_cam::rest), the way back a link
                                    let single = matches!(rest, Rest::Centres(_, true));
                                    let rp = if single {
                                        forge_cam::rest::rest_pass(
                                            &work,
                                            &rg,
                                            0.5 * d + leave,
                                            ops::Cut {
                                                tool: t,
                                                tidx: ti,
                                                h,
                                                feed: (vf, vp),
                                                ramp_feed: None,
                                                lead_feed: None,
                                            },
                                            ops::Span { top, bottom, step },
                                        )
                                    } else {
                                        None
                                    };
                                    if let Some(rp) = rp {
                                        paths.push(rp);
                                        continue;
                                    }
                                    let p = ops::pocket(
                                        &work,
                                        ops::Cut {
                                            tool: t,
                                            tidx: ti,
                                            h,
                                            feed: (vf, vp),
                                            ramp_feed: None,
                                            lead_feed: None,
                                        },
                                        ops::Span { top, bottom, step },
                                        so,
                                        lv,
                                        // a piece of the rest is entered through what earlier ops
                                        // cleared: a helix down that column is air, so plunge
                                        if matches!(rest, Rest::All) { ramp } else { None },
                                    );
                                    match p {
                                        Ok(p) => paths.push(p),
                                        // a piece of the rest the tool does not fit: its material is
                                        // out of reach (G4 lists it)
                                        Err(ops::OpError::ToolTooBig { .. })
                                            if !matches!(rest, Rest::All) => {}
                                        Err(ops::OpError::ToolTooBig { .. }) => {
                                            skipped.push(region_box(&rg));
                                        }
                                        Err(e) => return Err(e.refusal("")),
                                    }
                                }
                                let o = if stepover <= 0.5 * d {
                                    opening(&rg, 0.5 * d)
                                } else {
                                    None
                                };
                                if let Some(o) = o {
                                    voids.push((Some(o), bottom));
                                }
                            }
                            let boxes = |v: &[[f64; 4]]| {
                                v.iter()
                                    .map(|b| format!("x {:.2}..{:.2} y {:.2}..{:.2}", b[0], b[2], b[1], b[3]))
                                    .collect::<Vec<_>>()
                                    .join("; ")
                            };
                            if !shallow.is_empty() {
                                self.warnings.push(format!(
                                    "{name}: {} of {total} holes in the section end above z {bottom} and are left to their own op (G4 lists them): {}",
                                    shallow.len(),
                                    boxes(&shallow)
                                ));
                            }
                            if !cleared.is_empty() {
                                self.warnings.push(format!(
                                    "{name}: {} of {total} holes in the section have no material left between z {top} and {bottom} (earlier ops cleared them): {}",
                                    cleared.len(),
                                    boxes(&cleared)
                                ));
                            }
                            if paths.is_empty() && cleared.len() == total {
                                return Err(format!(
                                    "pocket: nothing left to cut: earlier ops cleared all the section's {total} holes between z {top} and {bottom}"
                                ));
                            }
                            if paths.is_empty() {
                                return Err(format!(
                                    "pocket: the {d} mm tool fits none of the section's {total} holes between z {top} and {bottom}"
                                ));
                            }
                            if !skipped.is_empty() {
                                self.warnings.push(format!(
                                    "{name}: {} of {total} holes in the section are too small for the {d} mm tool (or fit it within 0.001) and are left uncut (G4 lists them): {}",
                                    skipped.len(),
                                    boxes(&skipped)
                                ));
                            }
                            Ok(paths)
                        } else {
                            let (pi, hn) = match a.get("#1") {
                            Some(V::Holes(p, n)) if self.holds(su, *p) => (self.setups[su].part, n.clone()),
                            Some(V::Holes(..)) => return Err("the hole is drilled from the side it opens on: in a setup that holds the part that way up".into()),
                            _ => return Err("pocket(SETUP, PART.HOLE, tool: ..) or pocket(SETUP, from:, to:, tool: ..)".into()),
                        };
                            let hole = self.parts[pi]
                                .holes
                                .iter()
                                .find(|x| x.name == hn)
                                .unwrap()
                                .clone();
                            if hole.dir != [0.0, 0.0, -1.0] {
                                return Err(not_down(&hn, hole.dir));
                            }
                            let mut paths = vec![];
                            for p in &hole.places {
                                let r = 0.5 * hole.d;
                                let st = p2(p[0] + r, p[1]);
                                let rg = Region {
                                    loops: vec![Loop {
                                        segs: vec![Seg::Arc {
                                            a: st,
                                            b: st,
                                            c: p2(p[0], p[1]),
                                            ccw: true,
                                        }],
                                    }],
                                };
                                let bottom = match hole.depth {
                                    Some(dd) => p[2] - dd,
                                    None => self.parts[pi].bbox.0[2] - 0.5,
                                } + ax;
                                paths.push(
                                    ops::pocket(
                                        &rg,
                                        ops::Cut {
                                            tool: t,
                                            tidx: ti,
                                            h,
                                            feed: (vf, vp),
                                            ramp_feed: None,
                                            lead_feed: None,
                                        },
                                        ops::Span {
                                            top: p[2],
                                            bottom,
                                            step,
                                        },
                                        stepover,
                                        get_num(a, "leave", Some(0.0))?,
                                        ramp,
                                    )
                                    .map_err(|e| e.refusal(""))?,
                                );
                                if stepover <= 0.5 * d
                                    && let Some(o) = opening(&rg, 0.5 * d)
                                {
                                    voids.push((Some(o), bottom));
                                }
                            }
                            Ok(paths)
                        }
                    }
                }
            }
        };
        let paths = match paths {
            Ok(p) => p,
            Err(e) => {
                out.status = "refused";
                let (code, words) = split_code(&e);
                out.code = code;
                out.refusal = Some(words);
                self.ops.push(out);
                return Ok(V::Op(self.ops.len() - 1));
            }
        };
        let paths = {
            let _sp = prof::span(|| format!("hops\t{kind}\t{name}"));
            self.hop_links(su, kind, &out, paths)
        };
        // adaptive's contract is its engagement cap: the cut held to it is reported where not
        let cap = if kind == "adaptive" {
            Some(get_num(a, "engagement", Some(60.0))?)
        } else {
            None
        };
        let paths = {
            let _sp = prof::span(|| format!("feeds\t{kind}\t{name}"));
            self.feeds_from_engagement(su, kind, &out, paths, cap)
        };
        out.paths = paths;
        out.voids = voids.clone();
        let _sp = prof::span(|| format!("stock\t{kind}\t{name}"));
        for (v, floor) in voids {
            match v {
                None => self.setups[su].ip.face_to(floor),
                Some(r) => self.setups[su].ip.cut(r, floor),
            }
        }
        self.ops.push(out);
        Ok(V::Op(self.ops.len() - 1))
    }

    /// 3-axis surfacing (forge_cam::surf): the drop-cutter over the part's faces; every path is
    /// certified afterwards by the column route. Only z-level roughing records what it cleared
    /// in the in-process stock (a flat bottom over the free region, down to each level); the
    /// finishing ops leave the stock as it was (it then contains the true stock: sound, and a
    /// later op may be refused where the stock it meets is already gone).
    #[allow(clippy::too_many_arguments)]
    fn surfacing(
        &self,
        su: usize,
        kind: &str,
        a: &BTreeMap<String, V>,
        ti: usize,
        h: Heights,
        feed: (f64, f64),
        voids: &mut Vec<(Option<Region>, f64)>,
    ) -> Result<Vec<OpPath>, String> {
        use forge_cam::surf::{self, Surfacer};
        let s = &self.setups[su];
        let part = &self.parts[s.part];
        let t = &self.tools[ti];
        let d = t.tool.dc;
        let body = t
            .shape
            .bodies
            .iter()
            .find(|b| b.part == forge_cam_geom::tool::Part::Cutter)
            .ok_or("the tool has no cutter")?;
        let leave = get_num(a, "leave", Some(0.0))?;
        let floor = get_num(a, "floor", Some(part.bbox.0[2]))?;
        let sf = Surfacer::new(&part.faces, body, leave, s.tol, floor).map_err(|e| format!("{e:?}"))?;
        // parallel and waterline: each run fitted into longer lines and arcs within `fit` (default
        // tol/4, the chords' own fit to the CL), each piece proven by the generator's gap at
        // −tol/2 before it is kept; z-level's passes are exact region offsets already
        let fit_tol = if kind == "zlevel" {
            0.0
        } else {
            get_num(a, "fit", Some(0.25 * s.tol))?
        };
        if !(fit_tol >= 0.0 && fit_tol <= 0.5 * s.tol) {
            return Err(format!(
                "fit: a chord tolerance in mm, 0 to half the setup's tol ({} mm)",
                0.5 * s.tol
            ));
        }
        let sf = if fit_tol > 0.0 {
            sf.with_fit(forge_cam::fit::Fit {
                min_r: arc_min_r(&s.machine, feed.0),
                ..forge_cam::fit::Fit::arcs(fit_tol)
            })
        } else {
            sf
        };
        let area = match a.get("area") {
            // roughing takes the whole stock: tool centres up to a diameter past its sides (so a
            // margin narrower than the tool is cleared), as `clear` does
            None if kind == "zlevel" => [
                s.stock.min[0] - d,
                s.stock.min[1] - d,
                s.stock.max[0] + d,
                s.stock.max[1] + d,
            ],
            None => [part.bbox.0[0], part.bbox.0[1], part.bbox.1[0], part.bbox.1[1]],
            Some(V::Tuple(v)) if v.len() == 4 => {
                let mut r = [0.0; 4];
                for (i, x) in v.iter().enumerate() {
                    match x {
                        V::Num(n) => r[i] = *n,
                        _ => return Err("area: (x0, y0, x1, y1), tool centres".into()),
                    }
                }
                r
            }
            Some(_) => return Err("area: (x0, y0, x1, y1), tool centres".into()),
        };
        let c = ops::Cut {
            tool: t,
            tidx: ti,
            h,
            feed,
            ramp_feed: None,
            lead_feed: None,
        };
        let grid = get_num(a, "grid", Some(0.25 * d))?;
        let e = |x: forge_cam::ops::OpError| x.refusal("");
        // the op's path (and z-level's voids) from an earlier run when every input is the same:
        // the generators are functions of these alone (the kind, its arguments, the part's faces
        // and box, the cutter's body and diameter (surf.rs reads no other part of the tool: not
        // its stickout or holder, which only the certification sees; surfacing_memo_tests::
        // the_generators_read_no_other_part_of_the_tool fails if one starts to), the tool's
        // index, the heights and feeds, the machine, the stock box, the setup's tolerance), see memo.rs.
        // A generator that starts reading the in-process stock (s.ip, stock_before) must put it
        // in this key: the voids it returns feed later ops' stock stages.
        // (and the fitter's smallest arc, the value it reads from the machine at the feed)
        let key = format!(
            "surfacing/4 {:?}",
            (
                kind,
                (
                    a,
                    &part.faces,
                    body,
                    d,
                    ti,
                    h,
                    feed,
                    leave,
                    arc_min_r(&s.machine, feed.0)
                ),
                (
                    s.tol,
                    floor,
                    area,
                    grid,
                    part.bbox,
                    &s.stock,
                    c.ramp_feed,
                    c.lead_feed
                )
            )
        );
        let made = SURFACED.get_or(key, || -> Surfaced {
            let mut made_voids = Vec::new();
            let p = match kind {
                "parallel" => surf::parallel(
                    &sf,
                    c,
                    area,
                    get_num(a, "stepover", Some(0.1 * d))?,
                    get_num(a, "angle", Some(0.0))?,
                    get_num(a, "sample", Some(0.5))?,
                )
                .map_err(e)?,
                "waterline" => {
                    let top = get_num(a, "from", Some(part.bbox.1[2]))?;
                    let bottom = get_num(a, "to", Some(part.bbox.0[2]))?;
                    let zs = ops::levels(top, bottom, step_down(a, 1.0)?);
                    surf::waterline(&sf, c, area, &zs, grid).map_err(e)?
                }
                "zlevel" => {
                    let top = get_num(a, "from", Some(s.stock.max[2]))?;
                    // with no workholding declared, the stock rests on a bare support the tool
                    // may not touch: the default floor stays one posting step above it (0.0001
                    // in, at least a step of every metric and inch post, so it cannot round down
                    // onto it; the program's dialect is declared after its ops). With a fixture,
                    // the checker decides against its own geometry: the part's bottom.
                    let floor_default = if s.fixture.is_some() {
                        part.bbox.0[2]
                    } else {
                        part.bbox.0[2].max(s.stock.min[2] + ZLEVEL_SUPPORT_STEP)
                    };
                    let bottom = get_num(a, "to", Some(floor_default))?;
                    let (p, vs) = surf::zlevel_voids(
                        &sf,
                        c,
                        area,
                        top,
                        bottom,
                        step_down(a, 0.5 * d)?,
                        get_num(a, "stepover", Some(0.4 * d))?,
                        grid,
                    )
                    .map_err(e)?;
                    made_voids = vs;
                    p
                }
                _ => return Err(format!("{kind}: not a surfacing op")),
            };
            Ok((p, made_voids))
        });
        let (p, vs) = made?;
        for (r, z) in vs {
            voids.push((Some(r), z));
        }
        Ok(vec![p])
    }

    /// forge-cam-3d's finishing ops on CAM-3AXIS's drop-cutter: steep_shallow, spiral, radial,
    /// ramping, flat. The passes are draped or sliced on the certified CL surface, ordered and
    /// linked (stay down / lift / retract by a fixed rule), and certified afterwards by the
    /// column route like the surfacing ops. With `cusp:` the stepover and step-down are the
    /// largest the scallop module proves leave at most that cusp on a plane at the op's slopes.
    /// The setup's built ops so far, each path with its tool's profile (a tool with none, a
    /// drill's, is left out): what the stock holds after them, as `HeightMap::sweep_path` models it.
    fn earlier_cuts(&self, su: usize) -> Vec<(forge_cam::engage::Profile, &OpPath)> {
        self.ops
            .iter()
            .filter(|o| o.setup == su && o.status == "built")
            .filter_map(|o| {
                Some((
                    forge_cam::engage::Profile::of(&self.tools[o.tool?].tool)?,
                    &o.paths,
                ))
            })
            .flat_map(|(p, ps)| ps.iter().map(move |q| (p, q)))
            .collect()
    }

    #[allow(clippy::too_many_arguments)]
    fn finish3d(
        &self,
        su: usize,
        kind: &str,
        a: &BTreeMap<String, V>,
        ti: usize,
        h: Heights,
        feed: (f64, f64),
        out: &mut OpOut,
    ) -> Result<Vec<OpPath>, String> {
        // from an earlier run when every input is the same (memo.rs): `finish3d_made` reads the
        // kind, its arguments, the part's faces and box, the tool (its cutter, diameter and
        // body), rest's earlier tool's cutter body (`after:`), the setup's tolerance, the tool's
        // index, the heights and feeds, the machine, and nothing else of the document; what it adds to the
        // plan and the finish record are kept with the paths
        let s = &self.setups[su];
        let part = &self.parts[s.part];
        let t = &self.tools[ti];
        let cutter = |u: &ToolUse| {
            u.shape
                .bodies
                .iter()
                .find(|b| b.part == forge_cam_geom::tool::Part::Cutter)
                .cloned()
        };
        let after = match a.get("after") {
            Some(V::Tool(j)) => self.tools.get(*j).map(cutter),
            _ => None,
        };
        // (and the fitter's smallest arc, the value it reads from the machine at the feed)
        let key = format!(
            "finish3d/3 {:?}",
            (
                kind,
                (a, &part.faces, part.bbox, &t.tool, cutter(t), after),
                (s.tol, ti, h, feed, arc_min_r(&s.machine, feed.0))
            )
        );
        // rest reads the stock the setup's earlier ops left (`earlier_cuts`): their paths too
        let key = if kind == "rest" {
            // (of the stock, what its model reads: its bottom, top and voids)
            format!(
                "{key} {:?}",
                ((s.ip.min[2], s.ip.max[2], &s.ip.voids), self.earlier_cuts(su))
            )
        } else {
            key
        };
        let (paths, plan, finish) = FINISHED.get_or(key, || {
            let (mut plan, mut finish) = (Vec::new(), None);
            let r = self.finish3d_made(su, kind, a, ti, h, feed, &mut plan, &mut finish);
            (r, plan, finish)
        });
        out.plan.extend(plan);
        if finish.is_some() {
            out.finish = finish;
        }
        paths
    }

    #[allow(clippy::too_many_arguments)]
    fn finish3d_made(
        &self,
        su: usize,
        kind: &str,
        a: &BTreeMap<String, V>,
        ti: usize,
        h: Heights,
        feed: (f64, f64),
        plan: &mut Vec<String>,
        finish: &mut Option<Finish>,
    ) -> Result<Vec<OpPath>, String> {
        use forge_cam::surf::Surfacer;
        use forge_cam_3d::contain::Containment;
        use forge_cam_3d::drape::Drape;
        use forge_cam_3d::scallop::{Contact, cusp, raster_step, step_for, waterline_step};
        use forge_cam_3d::{link, ramp, steep, strategy, waterline};
        use forge_cam_geom::ival::Ival;
        let t_start = forge_math::clock::Instant::now();
        let s = &self.setups[su];
        let part = &self.parts[s.part];
        let t = &self.tools[ti];
        let d = t.tool.dc;
        let body = t
            .shape
            .bodies
            .iter()
            .find(|b| b.part == forge_cam_geom::tool::Part::Cutter)
            .ok_or("the tool has no cutter")?;
        let leave = get_num(a, "leave", Some(0.0))?;
        let floor = get_num(a, "floor", Some(part.bbox.0[2]))?;
        let sf = Surfacer::new(&part.faces, body, leave, s.tol, floor).map_err(|e| format!("{e:?}"))?;
        let dc = forge_cam_3d::surfdrop::SurfDrop::new(&sf).ok_or("leave: not a usable stock to leave")?;
        let area = match a.get("area") {
            None => [part.bbox.0[0], part.bbox.0[1], part.bbox.1[0], part.bbox.1[1]],
            Some(V::Tuple(v)) if v.len() == 4 => {
                let mut r = [0.0; 4];
                for (i, x) in v.iter().enumerate() {
                    match x {
                        V::Num(n) => r[i] = *n,
                        _ => return Err("area: (x0, y0, x1, y1), tool centres".into()),
                    }
                }
                r
            }
            Some(_) => return Err("area: (x0, y0, x1, y1), tool centres".into()),
        };
        let top = get_num(a, "from", Some(part.bbox.1[2]))?;
        let bottom = get_num(a, "to", Some(floor))?;
        let grid = get_num(a, "grid", Some(0.25 * d))?;
        let tol = s.tol;
        let within = Containment {
            boundary: Some(vec![
                [area[0], area[1]],
                [area[2], area[1]],
                [area[2], area[3]],
                [area[0], area[3]],
            ]),
            zmin: bottom,
            // the passes' points stand up to the drape's leave (within tol) above the CL surface:
            // by default (`from` the part's top, an exact box's top face) that face's passes are
            // in the range; a `from` given is taken as given
            zmax: if a.contains_key("from") {
                top + 1e-9
            } else {
                top + tol
            },
            ..Default::default()
        };
        // sin and cos of an angle in degrees, enclosed (dmath is within a few ulps)
        let sc = |deg: f64| -> (Ival, Ival) {
            let (sn, cs) = forge_math::dmath::sin_cos(deg * (std::f64::consts::PI / 180.0));
            let w = |x: f64| {
                let e = 8.0 * f64::EPSILON * x.abs() + f64::MIN_POSITIVE;
                Ival::new((x - e).max(0.0), (x + e).min(1.0))
            };
            (w(sn), w(cs))
        };
        let cut = t.tool.cutter();
        // the fitter's chord tolerance (forge_cam::fit): each pass's points are fitted into
        // longer lines and arcs within it, each piece proven as a chord is (no gouge beyond the
        // slack). It is taken from the path's tolerance, not the cusp's: the passes are draped
        // within tol − fit above the CL surface (waterline contours within tol − fit), so a fitted piece
        // keeps the plain op's tol; the spacing, and so the cusp, is the plain op's. 0: none
        let fit_tol = get_num(a, "fit", Some(0.25 * tol))?;
        if !(fit_tol >= 0.0 && fit_tol.is_finite()) {
            return Err("fit: a chord tolerance in mm, 0 or more".into());
        }
        if fit_tol > 0.5 * tol {
            return Err(format!("fit: at most half the setup's tol ({} mm)", 0.5 * tol));
        }
        // no arc that the machine must slow down for (`arc_min_r`)
        let arc_min_r = arc_min_r(&s.machine, feed.0);
        // curved xy patterns chorded well within the fit's tolerance, so arcs fit their points
        // the spiral's chords: fine whether fitted or not (a coarse spiral loses its ends to
        // the area's edge, clipped by chord, and covers less), and within a fifth of the fit
        let spiral_sag = if fit_tol > 0.0 {
            (0.2 * fit_tol).min(0.05 * tol)
        } else {
            0.05 * tol
        };
        // the spacing along the surface from the cusp, at the slope that bounds the op's passes
        let cusp_at = |deg: f64| -> Result<Option<(f64, f64, Ival, Ival)>, String> {
            match a.get("cusp") {
                None => Ok(None),
                Some(V::Num(h)) => {
                    let (sn, cs) = sc(deg);
                    let c = Contact::of(&cut, sn, cs).map_err(|e| format!("cusp: {e:?} for this tool"))?;
                    let sp = step_for(c, *h, 2.0 * d).map_err(|e| format!("cusp: {e:?}"))?;
                    Ok(Some((*h, cusp(c, Ival::pt(sp)).hi, sn, cs)))
                }
                Some(_) => Err("cusp: a height in mm".into()),
            }
        };
        let dr = Drape {
            step: get_num(a, "sample", Some(0.5 * d))?,
            slack: 0.5 * tol,
            leave: tol - fit_tol,
            zmin: floor,
        };
        let mut fin = Finish {
            cusp: None,
            cusp_bound: None,
            stepover: 0.0,
            stepdown: 0.0,
            links: [0; 3],
        };
        let e = |x: String| format!("{kind}: {x}");
        let passes = match kind {
            "steep_shallow" => {
                let th = get_num(a, "threshold", Some(45.0))?;
                if !(th > 0.0 && th < 90.0) {
                    return Err(
                        "threshold: the slope between the strategies, over 0 and under 90 degrees".into(),
                    );
                }
                let (sn, cs) = sc(th);
                let (dz, so) = match cusp_at(th)? {
                    Some((h0, hb, sn, cs)) => {
                        fin.cusp = Some(h0);
                        fin.cusp_bound = Some(hb);
                        let sp = step_for(
                            Contact::of(&cut, sn, cs).map_err(|x| format!("{x:?}"))?,
                            h0,
                            2.0 * d,
                        )
                        .map_err(|x| format!("{x:?}"))?;
                        (waterline_step(sp, sn), raster_step(sp, cs))
                    }
                    None => (step_down(a, 0.1 * d)?, get_num(a, "stepover", Some(0.1 * d))?),
                };
                fin.stepover = so;
                fin.stepdown = dz;
                let p = steep::Params {
                    sin0: sn.mid(),
                    cos0: cs.mid(),
                    overlap: get_num(a, "overlap", Some(2.0 * so))?,
                    dz,
                    stepover: so,
                    angle_deg: get_num(a, "angle", Some(0.0))?,
                    top,
                    bottom,
                    grid,
                    tol,
                    leave: tol - fit_tol,
                    // the waterlines as the plain op's (within tol): they are not fitted (a
                    // fitted contour would have to be traced within tol − fit, a longer path
                    // than the plain op's); the shallow rows are, draped within tol − fit
                    contour: tol,
                    area: Some([[area[0], area[1]], [area[2], area[3]]]),
                };
                let (st, sh) = steep::steep_and_shallow(&dc, p).map_err(|x| e(format!("{x:?}")))?;
                vec![within.clip(st, None), within.clip(sh, None)]
            }
            "spiral" | "radial" => {
                let so = match cusp_at(0.0)? {
                    Some((h0, hb, ..)) => {
                        fin.cusp = Some(h0);
                        fin.cusp_bound = Some(hb);
                        step_for(
                            Contact::of(&cut, Ival::pt(0.0), Ival::pt(1.0)).map_err(|x| format!("{x:?}"))?,
                            h0,
                            2.0 * d,
                        )
                        .map_err(|x| format!("{x:?}"))?
                        .min(0.9 * d)
                    }
                    None => get_num(a, "stepover", Some(0.1 * d))?,
                };
                fin.stepover = so;
                let cx = 0.5 * (area[0] + area[2]);
                let cy = 0.5 * (area[1] + area[3]);
                let centre = match a.get("center") {
                    None => [cx, cy],
                    Some(V::Tuple(v)) if v.len() == 2 => match (&v[0], &v[1]) {
                        (V::Num(x), V::Num(y)) => [*x, *y],
                        _ => return Err("center: (x, y)".into()),
                    },
                    Some(_) => return Err("center: (x, y)".into()),
                };
                let reach = ((area[2] - area[0]).ipow(2) + (area[3] - area[1]).ipow(2)).sqrt();
                let r0 = get_num(a, "r0", Some(0.0))?;
                let r1 = get_num(a, "r1", Some(reach))?;
                let ps = if kind == "spiral" {
                    let inward = match get_str(a, "direction", Some("out"))?.as_str() {
                        "out" => false,
                        "in" => true,
                        _ => return Err("direction: \"in\" or \"out\"".into()),
                    };
                    strategy::spiral_sag(&dc, centre, r0, r1, so, inward, spiral_sag, dr, &within)
                } else {
                    strategy::radial(&dc, centre, r0.max(0.5 * so), r1, so, dr, &within)
                };
                vec![ps.map_err(|x| e(format!("{x:?}")))?]
            }
            "ramping" => {
                let slope = get_num(a, "slope_min", Some(30.0))?;
                let dz = match cusp_at(slope)? {
                    Some((h0, hb, sn, cs)) => {
                        fin.cusp = Some(h0);
                        fin.cusp_bound = Some(hb);
                        let sp = step_for(
                            Contact::of(&cut, sn, cs).map_err(|x| format!("{x:?}"))?,
                            h0,
                            2.0 * d,
                        )
                        .map_err(|x| format!("{x:?}"))?;
                        waterline_step(sp, sn)
                    }
                    None => step_down(a, 0.1 * d)?,
                };
                fin.stepdown = dz;
                // the top level (only the first ramp's partner) and each level below, from one
                // CL grid, on all cores
                let mut zs = vec![top];
                zs.extend(waterline::levels(top, bottom, dz));
                let lv = waterline::levels_on(
                    &dc,
                    &zs,
                    waterline::Params {
                        grid,
                        // (tol/2 + fit is within tol: the plain op's contour)
                        tol_xy: 0.5 * tol,
                        slack: 0.25 * tol,
                    },
                )
                .map_err(|x| e(format!("{x:?}")))?;
                // the top level is only the first ramp's partner, not cut itself
                let rp = ramp::ramps(&dc, &lv, dr).map_err(|x| e(format!("{x:?}")))?;
                // ramps() drapes the top level's loops first, as they are: that many passes
                let skip = ramp::ramps(&dc, &lv[..1], dr)
                    .map_err(|x| e(format!("{x:?}")))?
                    .len();
                vec![within.clip(rp.into_iter().skip(skip).collect(), None)]
            }
            "scallop" => {
                // constant stepover on the surface (geodesic parallels), from the area's edge or
                // from walls steeper than `walls` degrees
                let so = match cusp_at(0.0)? {
                    Some((h0, hb, ..)) => {
                        fin.cusp = Some(h0);
                        fin.cusp_bound = Some(hb);
                        step_for(
                            Contact::of(&cut, Ival::pt(0.0), Ival::pt(1.0)).map_err(|x| format!("{x:?}"))?,
                            h0,
                            2.0 * d,
                        )
                        .map_err(|x| format!("{x:?}"))?
                        .min(0.9 * d)
                    }
                    None => get_num(a, "stepover", Some(0.1 * d))?,
                };
                fin.stepover = so;
                let tan_wall = match a.get("walls") {
                    None => f64::INFINITY,
                    Some(V::Num(w)) if *w > 0.0 && *w < 90.0 => {
                        let (sn, cs) = sc(*w);
                        sn.lo / cs.hi
                    }
                    Some(_) => return Err("walls: the slope (degrees, under 90) the passes run from".into()),
                };
                let gp = forge_cam_3d::geodesic::Params {
                    grid,
                    stepover: so,
                    tan_wall,
                };
                vec![forge_cam_3d::geodesic::scallop(&dc, gp, dr, &within).map_err(|x| e(format!("{x:?}")))?]
            }
            "pencil" => {
                // the double-contact creases: a corner whose CL second difference is at least
                // `kink` (1/mm; default 1/D: corners up to about D + R)
                let pp = forge_cam_3d::pencil::Params {
                    grid: get_num(a, "grid", Some(0.1 * d))?,
                    kink: get_num(a, "kink", Some(1.0 / d))?,
                    min_len: get_num(a, "min_len", Some(0.5 * d))?,
                };
                vec![forge_cam_3d::pencil::pencil(&dc, pp, dr, &within).map_err(|x| e(format!("{x:?}")))?]
            }
            "rest" => {
                // where the earlier tool (`after:`) left more than `min` (mm) that this one reaches:
                // the two cutters' lower envelopes on the grid, parallel passes over that region
                let bj = match a.get("after") {
                    Some(V::Tool(j)) => *j,
                    _ => return Err("rest(SETUP, tool:, after: EARLIER_TOOL, ..)".into()),
                };
                let bb = self.tools[bj]
                    .shape
                    .bodies
                    .iter()
                    .find(|b| b.part == forge_cam_geom::tool::Part::Cutter)
                    .ok_or("the earlier tool has no cutter")?;
                let before = Surfacer::new(
                    &part.faces,
                    bb,
                    get_num(a, "after_leave", Some(0.0))?,
                    s.tol,
                    floor,
                )
                .map_err(|x| format!("{x:?}"))?;
                let bdc = forge_cam_3d::surfdrop::SurfDrop::new(&before)
                    .ok_or("after_leave: not a usable stock to leave")?;
                let so = match cusp_at(0.0)? {
                    Some((h0, hb, ..)) => {
                        fin.cusp = Some(h0);
                        fin.cusp_bound = Some(hb);
                        step_for(
                            Contact::of(&cut, Ival::pt(0.0), Ival::pt(1.0)).map_err(|x| format!("{x:?}"))?,
                            h0,
                            2.0 * d,
                        )
                        .map_err(|x| format!("{x:?}"))?
                        .min(0.9 * d)
                    }
                    None => get_num(a, "stepover", Some(0.1 * d))?,
                };
                fin.stepover = so;
                // and only where the stock as the setup's earlier ops left it stands above what
                // this tool leaves: their paths swept over the stock's top less its voids, on
                // cells centred on the grid's nodes (a model for where to cut, not for safety;
                // the region is within the part's footprint, so within the stock's box: its
                // sides are not read)
                let [lo, hi] = forge_cam_3d::drop::DropCutter::extent(&dc);
                let hc = grid / (grid / 0.1).ceil();
                let ip = &s.ip;
                let mut sm = forge_cam::engage::HeightMap::new(
                    [lo[0] - 0.5 * hc, lo[1] - 0.5 * hc, ip.min[2]],
                    [hi[0] + 0.5 * hc, hi[1] + 0.5 * hc, ip.max[2]],
                    hc,
                );
                sm.lower_voids(ip);
                for (pr, p) in self.earlier_cuts(su) {
                    sm.sweep_path(p.start, &p.moves, &pr);
                }
                let m = forge_cam_3d::rest::region_in(
                    &dc,
                    &sf.check,
                    &bdc,
                    &before.check,
                    grid,
                    get_num(a, "min", Some(0.05))?,
                    Some(&|x, y| sm.top(x, y)),
                );
                if !m.on.iter().any(|x| *x) {
                    return Err(
                        "rest: nothing left by the earlier tool that this one reaches (above `min`)".into(),
                    );
                }
                let rp = forge_cam_3d::rest::rest(
                    &dc,
                    &m,
                    get_num(a, "margin", Some(0.5 * d))?,
                    get_num(a, "angle", Some(0.0))?,
                    so,
                    dr,
                    &within,
                )
                .map_err(|x| e(format!("{x:?}")))?;
                // each pass from where it first meets the stock the model holds to where it last
                // does (the model lowered as the passes cut it): no run at the cutting feed over
                // what is already finished
                let pr = forge_cam::engage::Profile::of(&t.tool).ok_or("rest: a tool with no profile")?;
                let rp = forge_cam_3d::rest::trim(rp, &mut |p, q| sm.sweep(p, q, &pr) > 1e-4);
                if rp.is_empty() {
                    return Err(
                        "rest: nothing left by the earlier ops that this tool reaches (above `min`)".into(),
                    );
                }
                vec![rp]
            }
            _ => {
                // flat: the flat heights within the band, raster passes at each (every pass and
                // every fitted piece at its flat's exact height)
                let so = match cusp_at(0.0)? {
                    Some((h0, hb, ..)) => {
                        fin.cusp = Some(h0);
                        fin.cusp_bound = Some(hb);
                        step_for(
                            Contact::of(&cut, Ival::pt(0.0), Ival::pt(1.0)).map_err(|x| format!("{x:?}"))?,
                            h0,
                            2.0 * d,
                        )
                        .map_err(|x| format!("{x:?}"))?
                        .min(0.9 * d)
                    }
                    None => get_num(a, "stepover", Some(0.5 * d))?,
                };
                fin.stepover = so;
                let sm = steep::slope_map(&dc, grid);
                if std::env::var("FORGE_CAM3D_TIME").is_ok() {
                    eprintln!(
                        "flat: slope map {} nodes at {:.1} s, faces {}",
                        sm.tan.len(),
                        t_start.elapsed().as_secs_f64(),
                        part.faces.len()
                    );
                }
                let levels: Vec<f64> = strategy::flat_levels(&dc, &sm, 1e-3, tol, 4)
                    .into_iter()
                    .filter(|z| *z >= bottom - 1e-9 && *z <= top + 1e-9)
                    .collect();
                plan.push(format!("flat heights: {levels:?}"));
                if std::env::var("FORGE_CAM3D_TIME").is_ok() {
                    eprintln!("flat: levels at {:.1} s", t_start.elapsed().as_secs_f64());
                }
                vec![strategy::flat(
                    &dc,
                    &levels,
                    get_num(a, "angle", Some(0.0))?,
                    so,
                    0.25 * so.max(grid),
                    tol,
                    &within,
                )]
            }
        };
        let groups: Vec<Vec<forge_cam_3d::drape::Pass>> = passes;
        // steep_shallow's waterlines (its first group; `order` keeps groups in order) unfitted
        let unfitted = if kind == "steep_shallow" {
            groups[0].len()
        } else {
            0
        };
        if std::env::var("FORGE_CAM3D_TIME").is_ok() {
            eprintln!(
                "{kind}: passes generated in {:.1} s",
                t_start.elapsed().as_secs_f64()
            );
        }
        let n: usize = groups.iter().map(|g| g.len()).sum();
        if n == 0 {
            return Err(format!("{kind}: no passes in the area and heights given"));
        }
        let start = [0.5 * (area[0] + area[2]), 0.5 * (area[1] + area[3]), h.clear];
        let ordered = link::order(groups, start, kind != "ramping");
        let stay = get_num(a, "stay", Some(2.0 * fin.stepover.max(fin.stepdown).max(0.1 * d)))?;
        let lift = get_num(a, "lift", Some(0.5))?;
        let em = forge_cam_3d::path::Emit {
            tool: ti,
            h,
            feed,
            rpm: 0.0,
            coolant: forge_post::Coolant::Flood,
        };
        let (p, c) = link::path_fit(
            &dc,
            &ordered,
            link::Rules {
                max_stay: stay,
                lift,
                slack: 0.25 * tol,
            },
            em,
            (fit_tol > 0.0).then_some(link::FitRule {
                fit: forge_cam::fit::Fit {
                    min_r: arc_min_r,
                    ..forge_cam::fit::Fit::arcs(fit_tol)
                },
                slack: 0.5 * tol,
                from: unfitted,
            }),
        );
        fin.links = [c.stay, c.lift, c.retract];
        if std::env::var("FORGE_CAM3D_TIME").is_ok() {
            eprintln!("{kind}: linked at {:.1} s", t_start.elapsed().as_secs_f64());
        }
        if let Some(h0) = fin.cusp {
            plan.push(format!(
                "cusp {h0} mm: stepover {:.4} mm, step-down {:.4} mm (proven cusp on a plane at the op's slopes ≤ {:.5} mm)",
                fin.stepover,
                fin.stepdown,
                fin.cusp_bound.unwrap_or(f64::NAN)
            ));
        }
        plan.push(format!(
            "links: {} stayed down, {} lifted, {} retracted",
            c.stay, c.lift, c.retract
        ));
        if fit_tol > 0.0 {
            let points: usize = ordered.iter().map(|p| p.len().saturating_sub(1)).sum();
            let arcs = p.moves.iter().filter(|m| matches!(m, PMove::Arc { .. })).count();
            let cuts = p
                .moves
                .iter()
                .filter(|m| {
                    matches!(
                        m,
                        PMove::Line {
                            phase: forge_cam::ops::Phase::Cut,
                            ..
                        }
                    )
                })
                .count();
            plan.push(format!(
                "fit within {fit_tol} mm (of the tolerance; passes draped within tol − fit): {points} pass points as {cuts} lines and {arcs} arcs, measured {:.5} mm from the passes at most",
                c.fit_dev
            ));
        }
        *finish = Some(fin);
        Ok(vec![p])
    }

    /// The hole plan from the feature: spot, then drill (peck past 3 D), then tap if threaded.
    fn plan_holes(
        &mut self,
        su: usize,
        a: &BTreeMap<String, V>,
        out: &mut OpOut,
        voids: &mut Vec<(Option<Region>, f64)>,
    ) -> Result<Vec<OpPath>, String> {
        let (pi, hn) = match a.get("#1") {
            Some(V::Holes(p, n)) if self.holds(su, *p) => (self.setups[su].part, n.clone()),
            Some(V::Holes(..)) => {
                return Err("the hole is drilled from the side it opens on: in a setup that holds the part that way up".into());
            }
            _ => return Err("drill(SETUP, PART.HOLE, plan: \"auto\")".into()),
        };
        let hole = self.parts[pi]
            .holes
            .iter()
            .find(|x| x.name == hn)
            .unwrap()
            .clone();
        if hole.dir != [0.0, 0.0, -1.0] {
            return Err(not_down(&hn, hole.dir));
        }
        let through = hole.depth.is_none();
        let depth = match hole.depth {
            Some(d) => d,
            None => hole.places[0][2] - self.parts[pi].bbox.0[2] + 1.0,
        };
        // the drill: the tap drill for a thread, else the hole's own diameter
        let drill_d = match hole.thread {
            Some((major, pitch)) => major - pitch,
            None => hole.d,
        };
        let find = |lib: &Library, k: Kind, d: f64| {
            lib.tools
                .iter()
                .find(|t| t.kind == k && (t.dc - d).abs() < 1e-9)
                .cloned()
        };
        // a hole with an ISO class (`fit: "H7"`) is drilled under its size and reamed: the
        // library's drill nearest the pre-drill (its size less the reaming allowance for it, or
        // `allowance:`), within 0.1 of it and at least 0.1 under the size, then a reamer of its
        // size
        let ream = match hole.class {
            Some(class) if hole.thread.is_none() => {
                let reamer = self
                    .lib
                    .tools
                    .iter()
                    .find(|t| t.kind == Kind::Reamer && (t.dc - hole.d).abs() < 1e-9)
                    .cloned();
                let Some(reamer) = reamer else {
                    out.fix = Some(format!(
                        "add a {} mm {class} reamer to the project's cam/*.tools.toml",
                        hole.d
                    ));
                    return Err(format!(
                        "NeedTool: No {} mm reamer for hole `{hn}` ({class} fit) in the tool library.",
                        mm(hole.d)
                    ));
                };
                let allowance = match a.get("allowance") {
                    None => None,
                    Some(V::Num(x)) if x.is_finite() && *x > 0.0 && *x < hole.d => Some(*x),
                    Some(v) => {
                        return Err(format!(
                            "`allowance:` is the stock the reamer takes off the diameter, mm (over 0, under the hole's {}): not {v:?}",
                            mm(hole.d)
                        ));
                    }
                };
                let rr = self.ream_resolve(su, &reamer, allowance)?;
                Some((reamer, class, rr))
            }
            _ => None,
        };
        let predrill = ream.as_ref().map(|(_, _, rr)| rr.predrill.v);
        let drill = match predrill {
            Some(pd) => self
                .lib
                .tools
                .iter()
                .filter(|t| {
                    t.kind == Kind::Drill
                        && t.dc <= (pd + 0.1).min(hole.d - 0.1) + 1e-9
                        && t.dc >= pd - 0.1 - 1e-9
                })
                .min_by(|a, b| (a.dc - pd).abs().total_cmp(&(b.dc - pd).abs()))
                .cloned(),
            None => find(&self.lib, Kind::Drill, (drill_d * 100.0).round() / 100.0)
                .or_else(|| find(&self.lib, Kind::Drill, drill_d)),
        };
        let drill_d = match predrill {
            Some(pd) => (pd * 1000.0).round() / 1000.0,
            None => drill_d,
        };
        // a plain hole of a dowel's size with no class: said (the part may want `fit: "H7"`)
        if ream.is_none()
            && hole.thread.is_none()
            && hole.screw.is_none()
            && hole.counterbore.is_none()
            && hole.countersink.is_none()
            && [3.0, 4.0, 5.0, 6.0, 8.0, 10.0, 12.0, 16.0, 20.0].contains(&hole.d)
        {
            self.warnings.push(format!(
                "{}: `{hn}` is a dowel's size ({} mm) with no fit: if it locates a pin, give it one in the part (hole(.., fit: \"H7\")) and it is drilled under size and reamed",
                out.name, hole.d
            ));
        }
        let Some(drill) = drill else {
            out.fix = Some(format!(
                "add a drill of {drill_d} mm to the project's cam/*.tools.toml"
            ));
            return Err(format!(
                "NeedTool: No {} mm drill for hole `{hn}` in the tool library.",
                mm(drill_d)
            ));
        };
        let spot = self
            .lib
            .tools
            .iter()
            .find(|t| t.kind == Kind::Spot && t.dc >= drill_d)
            .cloned();
        // plan "auto": spot, drill, tap a thread; "drill": spot and drill, the thread left to a
        // thread mill
        let plan_kind = get_str(a, "plan", Some("auto"))?;
        if plan_kind != "auto" && plan_kind != "drill" {
            return Err("plan: \"auto\" (spot, drill, tap a thread) or \"drill\" (no tap)".into());
        }
        let tap = match hole.thread {
            Some(_) if plan_kind == "drill" => None,
            Some((major, pitch)) => {
                let t = self
                    .lib
                    .tools
                    .iter()
                    .find(|t| {
                        t.kind == Kind::Tap && (t.dc - major).abs() < 1e-9 && (t.tp - pitch).abs() < 1e-9
                    })
                    .cloned();
                if t.is_none() {
                    out.fix = Some(format!("add a tap M{major}x{pitch}"));
                    return Err(format!(
                        "NeedTool: No M{} × {} mm tap for hole `{hn}` in the tool library.",
                        mm(major),
                        mm(pitch)
                    ));
                }
                t
            }
            None => None,
        };
        let s = &self.setups[su];
        let h = s.heights;
        let mut paths = vec![];
        let mut plan = vec![];
        let base_t = 10 + self.tools.len() as u32;
        let add = |this: &mut Cam, t: forge_tooling::Tool, n: u32| -> Result<usize, String> {
            let holder = this.lib.holder("bt40-er32").ok().cloned();
            let stick = t.lcf + 10.0;
            let shape = t.shape(stick, holder.as_ref()).map_err(|e| format!("{e:?}"))?;
            this.tools.push(ToolUse {
                t: n,
                tool: t,
                holder: holder.map(|h| h.id),
                stickout: stick,
                shape,
                probe: false,
            });
            Ok(this.tools.len() - 1)
        };
        if let Some(sp) = spot {
            let ti = add(self, sp, base_t)?;
            // the spot cuts out to its chamfer ring, 0.9 of the drill (dspot below)
            let r = self.drill_resolve(su, ti, &resolve::DrillAsk::default(), 1.0, Some(0.9 * drill_d))?;
            let t = &self.tools[ti];
            let f = r.feed.v;
            // a 90° spot to just under the drill's radius: the chamfer ring the drill centres in
            let (sn, cs) = forge_math::dmath::sin_cos((0.5 * t.tool.angle).to_radians());
            let dspot = 0.45 * drill_d / (sn / cs).max(1e-9);
            let mut p = ops::holes(
                &hole.places,
                CycleKind::Drill,
                ops::Cut {
                    tool: t,
                    tidx: ti,
                    h,
                    feed: (f, f),
                    ramp_feed: None,
                    lead_feed: None,
                },
                0.0,
                0.0,
            );
            for m in &mut p.moves {
                if let PMove::Cycle { z, r, .. } = m {
                    *z = *r - 2.0 - dspot;
                }
            }
            p.rpm = r.rpm.v;
            plan.push(format!("spot {} to {:.2} mm", t.tool.id, dspot));
            out.drilled.push(("spot", t.tool.id.clone(), r));
            paths.push(p);
        }
        let ti = add(self, drill, base_t + 1)?;
        // a blind hole with a flat floor (no drill point modelled: a counterbored hole's, say):
        // the drill's point stops on the floor, its shoulder the point's length above it; the
        // floor's outer ring is left (said, and G4 lists it)
        let (dc, ang) = (self.tools[ti].tool.dc, self.tools[ti].tool.angle);
        let tip_len = if self.tools[ti].tool.kind == Kind::Drill && ang > 0.0 && ang < 180.0 {
            0.5 * dc / tan_rad((0.5 * ang).to_radians())
        } else {
            0.0
        };
        // a through hole: the drill's shoulder 1 mm past the part's bottom, less where the
        // support under the stock (no workholding declared) would meet its point; the point
        // keeps 0.1 above it, and at least 0.05 of break-through is needed
        let depth = if through && self.setups[su].fixture.is_none() {
            let bottom = self.parts[pi].bbox.0[2];
            let avail = bottom - self.setups[su].stock.min[2];
            let room = avail - tip_len - 0.1;
            if room < 0.05 {
                let need = tip_len + 0.15;
                out.fix = Some(format!(
                    "give the stock at least {need:.2} mm below the part (box(.., below: {need:.2})), or declare workholding that leaves the hole over a gap"
                ));
                return Err(format!(
                    "`{hn}` goes through: the {dc} mm drill's point ({tip_len:.2}) and its break-through need {need:.2} mm of stock under the part, which has {avail:.2} on the support"
                ));
            }
            depth - 1.0 + room.min(1.0)
        } else {
            depth
        };
        let flat = !through && hole.point.is_none() && tip_len > 0.0;
        let depth = if flat {
            if depth - tip_len <= 0.0 {
                return Err(format!(
                    "`{hn}` has a flat floor {depth} deep, shallower than the {dc} mm drill's point ({tip_len:.2}): an end mill cuts it (pocket(SETUP, PART.{hn}, ..))"
                ));
            }
            self.warnings.push(format!(
                "{}: `{hn}` has a flat floor: the drill stops with its point on it, {tip_len:.2} short at the wall; the floor's ring is left to an end mill (G4 lists it)",
                out.name
            ));
            depth - tip_len
        } else {
            depth
        };
        let dask = drill_ask_of(a)?;
        let r = self.drill_resolve(su, ti, &dask, depth, None)?;
        for c in &r.checks {
            match c.verdict {
                Verdict::Fail => {
                    out.fix = Some(format!(
                        "lower the {} (`max_power:`/`max_torque:` lower the feed to fit), or another drill or machine",
                        c.what
                    ));
                    return Err(format!(
                        "{} {:.3} {} over the limit {:.3} ({})",
                        c.what, c.value, c.unit, c.limit, c.why
                    ));
                }
                Verdict::Warn => self
                    .warnings
                    .push(format!("{}: drill {} {}", out.name, c.what, c.why)),
                _ => {}
            }
        }
        let t = &self.tools[ti];
        let q = r.peck.v;
        let peck = q > 0.0;
        let f = r.feed.v;
        let kind = if peck { CycleKind::Peck } else { CycleKind::Drill };
        let mut dp = ops::holes(
            &hole.places,
            kind,
            ops::Cut {
                tool: t,
                tidx: ti,
                h,
                feed: (f, f),
                ramp_feed: None,
                lead_feed: None,
            },
            depth,
            q,
        );
        dp.rpm = r.rpm.v;
        paths.push(dp);
        out.drilled.push(("drill", t.tool.id.clone(), r));
        // each hole's circle is cleared down to where the full diameter reaches
        for p in &hole.places {
            let r = 0.5 * t.tool.dc;
            let st = p2(p[0] + r, p[1]);
            voids.push((
                Some(Region {
                    loops: vec![Loop {
                        segs: vec![Seg::Arc {
                            a: st,
                            b: st,
                            c: p2(p[0], p[1]),
                            ccw: true,
                        }],
                    }],
                }),
                p[2] - depth,
            ));
        }
        plan.push(format!(
            "{} {} {}{}",
            if peck { "peck" } else { "drill" },
            t.tool.id,
            if through { "through" } else { "to depth" },
            if peck { format!(", q {q}") } else { String::new() }
        ));
        out.tool = Some(ti);
        // the ream, after the drill, to the hole's depth (a reamer cuts no point)
        if let Some((reamer, class, rr)) = ream {
            let ti = add(self, reamer, base_t + 5)?;
            let f = rr.feed.v;
            for c in rr.checks.iter().filter(|c| c.verdict == Verdict::Warn) {
                self.warnings
                    .push(format!("{}: ream {} {}", out.name, c.what, c.why));
            }
            let t = &self.tools[ti];
            let mut rp = ops::holes(
                &hole.places,
                CycleKind::Ream,
                ops::Cut {
                    tool: t,
                    tidx: ti,
                    h,
                    feed: (f, f),
                    ramp_feed: None,
                    lead_feed: None,
                },
                depth,
                0.0,
            );
            rp.rpm = rr.rpm.v;
            paths.push(rp);
            out.drilled.push((
                "ream",
                t.tool.id.clone(),
                resolve::DrillResolved {
                    vc: rr.vc.clone(),
                    rpm: rr.rpm.clone(),
                    f: rr.f.clone(),
                    feed: rr.feed.clone(),
                    peck: resolve::Val::new(0.0, "mm", resolve::Source::Default, "a reamer does not peck"),
                    h: rr.h,
                    mrr: rr.mrr,
                    power: rr.power,
                    torque: rr.torque,
                    power_hi: rr.power,
                    power_avail: rr.power_avail,
                    checks: rr.checks.clone(),
                },
            ));
            plan.push(format!(
                "pre-drill {} for a {} allowance",
                mm(rr.predrill.v),
                mm(rr.allowance.v)
            ));
            for p in &hole.places {
                let st = p2(p[0] + 0.5 * hole.d, p[1]);
                voids.push((
                    Some(Region {
                        loops: vec![Loop {
                            segs: vec![Seg::Arc {
                                a: st,
                                b: st,
                                c: p2(p[0], p[1]),
                                ccw: true,
                            }],
                        }],
                    }),
                    p[2] - depth,
                ));
            }
            plan.push(format!("ream {} ({class})", self.tools[ti].tool.id));
        }
        // the counterbore, after the drill: a counterbore tool of its diameter plunged to its
        // depth, else the largest end mill under its diameter pocketing its circle (a helical
        // entry, which the drilled hole leaves in air)
        if let Some((cd, cdep)) = hole.counterbore {
            let circle = |p: &[f64; 3], r: f64| {
                let st = p2(p[0] + r, p[1]);
                Region {
                    loops: vec![Loop {
                        segs: vec![Seg::Arc {
                            a: st,
                            b: st,
                            c: p2(p[0], p[1]),
                            ccw: true,
                        }],
                    }],
                }
            };
            let cbt = self
                .lib
                .tools
                .iter()
                .find(|t| t.kind == Kind::Counterbore && (t.dc - cd).abs() < 1e-9 && t.lcf >= cdep)
                .cloned();
            let em = self
                .lib
                .tools
                .iter()
                .filter(|t| t.kind == Kind::Flat && t.dc < cd - 1e-3 && t.dc >= 0.3 * cd && t.lcf >= cdep)
                .max_by(|a, b| a.dc.total_cmp(&b.dc))
                .cloned();
            if let Some(cb) = cbt {
                let ti = add(self, cb, base_t + 3)?;
                // the counterbore's preset, else the group's [[counterbore]] row
                let r = self.drill_resolve_in(su, ti, &resolve::DrillAsk::default(), cdep, None, true)?;
                let t = &self.tools[ti];
                let f = r.feed.v;
                let mut cp = ops::holes(
                    &hole.places,
                    CycleKind::Drill,
                    ops::Cut {
                        tool: t,
                        tidx: ti,
                        h,
                        feed: (f, f),
                        ramp_feed: None,
                        lead_feed: None,
                    },
                    cdep,
                    0.0,
                );
                cp.rpm = r.rpm.v;
                paths.push(cp);
                out.drilled.push(("counterbore", t.tool.id.clone(), r));
                for p in &hole.places {
                    voids.push((Some(circle(p, 0.5 * cd)), p[2] - cdep));
                }
                plan.push(format!("counterbore {} to {cdep}", self.tools[ti].tool.id));
            } else if let Some(em) = em {
                let ti = add(self, em, base_t + 3)?;
                let t = &self.tools[ti];
                let dc = t.tool.dc;
                let (stepover, step) = (0.4 * dc, (0.5 * dc).min(cdep));
                let Some(fe) = self.feeds_for(su, ti, "pocket", stepover, step) else {
                    return Err(format!(
                        "NoCuttingData: no cutting data for end mill `{}` in material group `{}` to pocket the counterbore of `{hn}`: give the part a material or the tool vc and fz",
                        t.tool.id, self.parts[pi].group
                    ));
                };
                let (vf, vp) = (fe.vf, 0.3 * fe.vf);
                for p in &hole.places {
                    let rg = circle(p, 0.5 * cd);
                    let op = ops::pocket(
                        &rg,
                        ops::Cut {
                            tool: t,
                            tidx: ti,
                            h,
                            feed: (vf, vp),
                            ramp_feed: None,
                            lead_feed: None,
                        },
                        ops::Span {
                            top: p[2],
                            bottom: p[2] - cdep,
                            step,
                        },
                        stepover,
                        0.0,
                        Some(3.0),
                    )
                    .map_err(|e| format!("the counterbore of `{hn}`: {e:?}"))?;
                    paths.push(op);
                    if let Some(o) = opening(&rg, 0.5 * dc) {
                        voids.push((Some(o), p[2] - cdep));
                    }
                }
                plan.push(format!(
                    "counterbore by {} (pocketed, helical entry) to {cdep}",
                    self.tools[ti].tool.id
                ));
            } else {
                out.fix = Some(format!(
                    "add a counterbore of {cd} mm, or an end mill under {cd} mm with {cdep} mm of flute"
                ));
                return Err(format!(
                    "NeedTool: No {} mm counterbore, nor an end mill under {} mm to pocket it, for hole `{hn}` in the tool library.",
                    mm(cd),
                    mm(cd)
                ));
            }
        }
        // the countersink, after the drill: a countersink, chamfer or spot tool of its angle,
        // plunged until its cone is the countersink's diameter at the mouth
        if let Some((csd, ang)) = hole.countersink {
            let ct = self
                .lib
                .tools
                .iter()
                .filter(|t| {
                    matches!(t.kind, Kind::Countersink | Kind::Chamfer | Kind::Spot)
                        && (t.angle - ang).abs() < 1e-6
                        && t.dc >= csd
                        && t.tip_d < hole.d
                })
                .min_by(|a, b| a.dc.total_cmp(&b.dc))
                .cloned();
            let Some(ct) = ct else {
                out.fix = Some(format!("add a {ang} deg countersink of at least {csd} mm"));
                return Err(format!(
                    "NeedTool: No {}° countersink of at least {} mm for hole `{hn}` in the tool library.",
                    mm(ang),
                    mm(csd)
                ));
            };
            let ti = add(self, ct, base_t + 4)?;
            let t = &self.tools[ti];
            let depth = 0.5 * (csd - t.tool.tip_d) / tan_rad((0.5 * ang).to_radians());
            let Some(fe) = self.feeds_for(su, ti, "general", t.tool.dc, 1.0) else {
                return Err(format!(
                    "NoCuttingData: no cutting data for countersink `{}` in material group `{}` for hole `{hn}`: give the part a material or the tool vc and fz",
                    t.tool.id, self.parts[pi].group
                ));
            };
            let f = 0.3 * fe.vf;
            paths.push(ops::holes(
                &hole.places,
                CycleKind::Drill,
                ops::Cut {
                    tool: t,
                    tidx: ti,
                    h,
                    feed: (f, f),
                    ramp_feed: None,
                    lead_feed: None,
                },
                depth,
                0.0,
            ));
            plan.push(format!("countersink {} to {:.2}", self.tools[ti].tool.id, depth));
        }
        if let Some(tp) = tap {
            let ti = add(self, tp, base_t + 2)?;
            let part = &self.parts[self.setups[su].part];
            let m = self
                .lib
                .machine(&self.setups[su].machine)
                .map_err(|e| e.to_string())?;
            let t = &self.tools[ti];
            let sub = feeds::Substrate::of(&t.tool.material);
            let preset = t.tool.presets.iter().find(|p| p.group == part.group).map(|p| {
                let path = format!("preset.{}", if p.name.is_empty() { &p.group } else { &p.name });
                (p, t.tool.cites.iter().find(|c| c.path == path))
            });
            let row = match sub {
                feeds::Substrate::Hss => self.lib.tapping(&part.group, "hss"),
                feeds::Substrate::Carbide => self.lib.tapping(&part.group, "carbide"),
                _ => None,
            };
            let num_arg = |k: &str| match a.get(k) {
                Some(V::Num(x)) if *x > 0.0 => Ok(Some(*x)),
                Some(_) => Err(format!("`{k}` must be a number over 0")),
                None => Ok(None),
            };
            let (vc, rpmv, feed, checks) = resolve::tapping(
                num_arg("tap_vc")?,
                num_arg("tap_rpm")?,
                t.tool.dc,
                t.tool.tp,
                preset,
                row,
                &resolve::Spindle {
                    rpm: m.rpm,
                    max_feed: m.max_feed,
                    power: &m.power,
                },
            )
            .ok_or_else(|| {
                format!(
                    "no tapping speed for `{}` ({} tap) in group `{}`: no preset on the tap, no [[tap]] row, no `tap_vc:`/`tap_rpm:` given",
                    t.tool.id,
                    sub.name(),
                    part.group
                )
            })?;
            if let Some(c) = checks.iter().find(|c| c.verdict == Verdict::Fail) {
                return Err(format!(
                    "tap {} {:.1} {} over the limit {:.1}",
                    c.what, c.value, c.unit, c.limit
                ));
            }
            let rpm = rpmv.v;
            let f = feed.v;
            let tap_res = resolve::DrillResolved {
                vc,
                rpm: rpmv,
                f: resolve::Val {
                    v: t.tool.tp,
                    unit: "mm/rev",
                    source: resolve::Source::Library,
                    note: "the tap's pitch".into(),
                },
                feed,
                peck: resolve::Val {
                    v: 0.0,
                    unit: "mm",
                    source: resolve::Source::Default,
                    note: "a tap does not peck".into(),
                },
                h: f64::NAN,
                mrr: f64::NAN,
                power: f64::NAN,
                torque: f64::NAN,
                power_hi: f64::NAN,
                power_avail: None,
                checks,
            };
            let mut p = ops::holes(
                &hole.places,
                CycleKind::Tap,
                ops::Cut {
                    tool: t,
                    tidx: ti,
                    h,
                    feed: (f, f),
                    ramp_feed: None,
                    lead_feed: None,
                },
                depth.min(hole.depth.unwrap_or(depth)),
                0.0,
            );
            p.rpm = rpm;
            paths.push(p);
            plan.push(format!("tap {} (pitch {}) at {rpm:.0} rpm", t.tool.id, t.tool.tp));
            out.drilled.push(("tap", t.tool.id.clone(), tap_res));
            // the thread the tap cuts is not in the model (the hole is its tap drill): declared,
            // Δ the ring from the bore to the major diameter over the tapped depth, and the op
            // certified against P ∖ Δ, as thread_mill is
            if let Some((major, pitch)) = hole.thread {
                let tdepth = depth.min(hole.depth.unwrap_or(depth));
                let bands: Vec<([f64; 2], f64, f64)> = hole
                    .places
                    .iter()
                    .map(|q| ([q[0], q[1]], q[2] - tdepth, q[2]))
                    .collect();
                let faces = thread_target(
                    &self.parts[pi].faces,
                    &bands,
                    0.5 * hole.d,
                    0.5 * major,
                    &hn,
                    major,
                    pitch,
                    &mut out.removals,
                );
                out.target = Some(faces);
            }
        }
        // each cycle's R plane above the stock the earlier ops left over the widest tool's
        // footprint (a rough leaves cusps beside a fillet above a hole's mouth): a rapid down to
        // R then meets no stock. Certified like any move; this only keeps it from being refused
        let rmax = paths
            .iter()
            .map(|p| 0.5 * self.tools[p.tool].tool.dc)
            .fold(0.0, f64::max);
        let ip = self.setups[su].ip.clone();
        for p in &mut paths {
            for m in &mut p.moves {
                if let PMove::Cycle { holes, r, clear, .. } = m {
                    let top = stock_top_over(&ip, *holes, rmax + 0.5, *r - 2.0);
                    let lift = (top + 1.0).min(*clear);
                    if lift > *r {
                        *r = lift;
                    }
                }
            }
        }
        out.plan = plan;
        // the plan's paths are posted one after the other, each with its tool
        Ok(paths)
    }
}

/// G4's tool-radius reason: the leftover loops `ul` split into what a disk of radius r inside
/// the free region F (the stock's box grown by 2r + 1, less the part's section `sec`) can meet,
/// and the rest, which none can. Computed as O = (F ⊖ B_{r−m}) ⊕ B_{r+m}, m = 1e-6 mm, which
/// contains the opening (F ⊖ B_r) ⊕ B_r: the offsets round their vertices to a 2⁻³² mm grid
/// (offset::GRID), moving the loops by far less than m, so a centre at depth ≥ r is inside the
/// first offset, and its disk inside the second. The rest, L ∖ O, then meets no disk of radius r
/// in F. None (no claim) when an offset fails, or the centres' region has a one-dimensional
/// part (a there-and-back piece: a slot of width exactly 2(r − m)), which a region cannot hold.
fn tool_radius_split(
    ip: &forge_cam::stock::InProcess,
    sec: &Region,
    r: f64,
    ul: &[forge_cam_geom::offset::OLoop],
) -> Option<(
    Vec<forge_cam_geom::offset::OLoop>,
    Vec<forge_cam_geom::offset::OLoop>,
)> {
    use forge_cam_geom::boolean::{Op, boolean, region_of};
    use forge_cam_geom::offset::offset;
    const M: f64 = 1e-6;
    if r.is_nan() || r <= 2.0 * M {
        return None;
    }
    let g = 2.0 * r + 1.0;
    let (x0, y0, x1, y1) = (ip.min[0] - g, ip.min[1] - g, ip.max[0] + g, ip.max[1] + g);
    let (pa, pb, pc, pd) = (p2(x0, y0), p2(x1, y0), p2(x1, y1), p2(x0, y1));
    let bx = Region {
        loops: vec![Loop {
            segs: vec![
                Seg::Line { a: pa, b: pb },
                Seg::Line { a: pb, b: pc },
                Seg::Line { a: pc, b: pd },
                Seg::Line { a: pd, b: pa },
            ],
        }],
    };
    let free = region_of(&boolean(&bx, sec, Op::Diff).ok()?);
    let (c, _) = offset(&free, r - M).ok()?;
    // a piece whose reverse is also a piece: a one-dimensional part
    let segs: Vec<Seg> = c.iter().flat_map(|l| l.segs.iter().copied()).collect();
    for sg in &segs {
        let rv = sg.reversed();
        if segs.contains(&rv) {
            return None;
        }
    }
    let (pts, rest): (Vec<_>, Vec<_>) = c
        .into_iter()
        .partition(|l| l.segs.len() == 1 && matches!(l.segs[0], Seg::Line { a, b } if a == b));
    let mut open: Option<Region> = None;
    if !rest.is_empty() {
        let (o, _) = offset(&region_of(&rest), -(r + M)).ok()?;
        open = Some(region_of(&o));
    }
    for l in pts {
        let c = l.segs[0].start();
        let a = p2(c.x + r + M, c.y);
        let disk = Region {
            loops: vec![Loop {
                segs: vec![Seg::Arc {
                    a,
                    b: a,
                    c,
                    ccw: true,
                }],
            }],
        };
        open = Some(match open {
            None => disk,
            Some(o) => region_of(&boolean(&o, &disk, Op::Union).ok()?),
        });
    }
    let lr = region_of(ul);
    match open {
        None => Some((vec![], ul.to_vec())),
        Some(o) => Some((
            boolean(&lr, &o, Op::Inter).ok()?,
            boolean(&lr, &o, Op::Diff).ok()?,
        )),
    }
}

/// The opening of a region by a disc of radius r, (R ⊖ B_r) ⊕ B_r: what a pocket with
/// stepover ≤ r provably clears.
/// A flat face's trim (its pieces, loop after loop) as a region: each loop closes where a piece
/// ends at its loop's start.
fn trim_region(segs: &[forge_cam_geom::check::TSeg]) -> Option<Region> {
    use forge_cam_geom::check::TSeg;
    // a trim's pieces need not be stored in order or each in its loop's sense (a pocket's
    // corner arcs come end first): each loop is chained from its first piece's sense, a piece
    // whose end meets the chain's end taken reversed; the ends meet exactly
    let mut rest: Vec<Seg> = segs
        .iter()
        .map(|t| match *t {
            TSeg::Line { a, b } => Seg::Line {
                a: p2(a[0], a[1]),
                b: p2(b[0], b[1]),
            },
            TSeg::Arc { a, b, c, ccw, .. } => Seg::Arc {
                a: p2(a[0], a[1]),
                b: p2(b[0], b[1]),
                c: p2(c[0], c[1]),
                ccw,
            },
        })
        .collect();
    rest.reverse();
    let mut loops = vec![];
    while let Some(first) = rest.pop() {
        let mut cur = vec![first];
        while cur[0].start() != cur.last()?.end() {
            let end = cur.last()?.end();
            let k = rest.iter().rposition(|s| s.start() == end || s.end() == end)?;
            let s = rest.remove(k);
            cur.push(if s.start() == end { s } else { s.reversed() });
        }
        loops.push(Loop { segs: cur });
    }
    if loops.is_empty() {
        return None;
    }
    // nor in a region's senses (a boss's foot, a hole in a top face, may run anticlockwise):
    // each loop anticlockwise at an even depth of nesting, clockwise at an odd one. Found in
    // f64 (a polyline of each arc); a wrong sense is refused by the exact validation downstream
    let polys: Vec<Vec<[f64; 2]>> = loops.iter().map(loop_polyline).collect();
    let area = |q: &[[f64; 2]]| -> f64 {
        let mut a = 0.0;
        for k in 0..q.len() {
            let (p, r) = (q[k], q[(k + 1) % q.len()]);
            a += p[0] * r[1] - r[0] * p[1];
        }
        0.5 * a
    };
    let inside = |pt: [f64; 2], q: &[[f64; 2]]| -> bool {
        let mut odd = false;
        for k in 0..q.len() {
            let (a, b) = (q[k], q[(k + 1) % q.len()]);
            if (a[1] > pt[1]) != (b[1] > pt[1])
                && pt[0] < a[0] + (pt[1] - a[1]) * (b[0] - a[0]) / (b[1] - a[1])
            {
                odd = !odd;
            }
        }
        odd
    };
    for k in 0..loops.len() {
        let depth = (0..loops.len())
            .filter(|&m| m != k && inside(polys[k][0], &polys[m]))
            .count();
        let ccw = area(&polys[k]) > 0.0;
        if ccw != (depth % 2 == 0) {
            loops[k] = loops[k].reversed();
        }
    }
    Some(Region { loops })
}

/// A loop as points: each line's start, each arc sampled at 16 points (for f64 tests only).
fn loop_polyline(l: &Loop) -> Vec<[f64; 2]> {
    let mut q = vec![];
    for sg in &l.segs {
        match *sg {
            Seg::Line { a, .. } => q.push([a.x, a.y]),
            Seg::Arc { a, b, c, ccw } => {
                let r = len2(a.x - c.x, a.y - c.y);
                let t0 = forge_math::dmath::atan2(a.y - c.y, a.x - c.x);
                let t1 = forge_math::dmath::atan2(b.y - c.y, b.x - c.x);
                let tau = std::f64::consts::TAU;
                let mut sweep = if ccw { t1 - t0 } else { t0 - t1 };
                sweep = sweep.rem_euclid(tau);
                if a == b {
                    sweep = tau;
                }
                for k in 0..16 {
                    let t = if ccw {
                        t0 + sweep * k as f64 / 16.0
                    } else {
                        t0 - sweep * k as f64 / 16.0
                    };
                    let (sn, cs) = forge_math::dmath::sin_cos(t);
                    q.push([c.x + r * cs, c.y + r * sn]);
                }
            }
        }
    }
    q
}

/// The points within w of the segment p0 p1: a stadium (two lines, two half circles in quarter
/// arcs), anticlockwise.
fn stadium(p0: [f64; 2], p1: [f64; 2], w: f64) -> Region {
    let (dx, dy) = (p1[0] - p0[0], p1[1] - p0[1]);
    let l = (dx * dx + dy * dy).sqrt();
    let (ux, uy) = (dx / l * w, dy / l * w);
    let (nx, ny) = (-uy, ux);
    let q = |p: [f64; 2], a: f64, b: f64| p2(p[0] + a, p[1] + b);
    let (a0, a1, a2) = (q(p1, -nx, -ny), q(p1, ux, uy), q(p1, nx, ny));
    let (b0, b1, b2) = (q(p0, nx, ny), q(p0, -ux, -uy), q(p0, -nx, -ny));
    let (c1, c0) = (p2(p1[0], p1[1]), p2(p0[0], p0[1]));
    Region {
        loops: vec![Loop {
            segs: vec![
                Seg::Line { a: b2, b: a0 },
                Seg::Arc {
                    a: a0,
                    b: a1,
                    c: c1,
                    ccw: true,
                },
                Seg::Arc {
                    a: a1,
                    b: a2,
                    c: c1,
                    ccw: true,
                },
                Seg::Line { a: a2, b: b0 },
                Seg::Arc {
                    a: b0,
                    b: b1,
                    c: c0,
                    ccw: true,
                },
                Seg::Arc {
                    a: b1,
                    b: b2,
                    c: c0,
                    ccw: true,
                },
            ],
        }],
    }
}

/// The points within w of the circle about c of radius r (r > w): a ring.
fn ring(c: [f64; 2], r: f64, w: f64) -> Region {
    let circ = |rr: f64, ccw: bool| {
        let a = p2(c[0] + rr, c[1]);
        Loop {
            segs: vec![Seg::Arc {
                a,
                b: a,
                c: p2(c[0], c[1]),
                ccw,
            }],
        }
    };
    Region {
        loops: vec![circ(r + w, true), circ(r - w, false)],
    }
}

fn opening(rg: &Region, r: f64) -> Option<Region> {
    let dbg = |e: &dyn std::fmt::Debug| {
        if std::env::var("FORGE_CAM_DEBUG").is_ok() {
            eprintln!("opening: {e:?}");
        }
    };
    let (c, _) = forge_cam_geom::offset::offset(rg, r).map_err(|e| dbg(&e)).ok()?;
    // the tool centres' region; an isolated point of it (where the tool just fits) clears the
    // disk of radius r about it, so it is grown as that disk, apart from the rest
    let (pts, rest): (Vec<_>, Vec<_>) = c
        .into_iter()
        .partition(|l| l.segs.len() == 1 && matches!(l.segs[0], Seg::Line { a, b } if a == b));
    let mut out: Option<Region> = None;
    if !rest.is_empty() {
        let cr = forge_cam_geom::boolean::region_of(&rest);
        let (o, _) = forge_cam_geom::offset::offset(&cr, -r)
            .map_err(|e| dbg(&e))
            .ok()?;
        out = Some(forge_cam_geom::boolean::region_of(&o));
    }
    for l in pts {
        let c = l.segs[0].start();
        let a = p2(c.x + r, c.y);
        let disk = Region {
            loops: vec![Loop {
                segs: vec![Seg::Arc {
                    a,
                    b: a,
                    c,
                    ccw: true,
                }],
            }],
        };
        out = Some(match out {
            None => disk,
            Some(o) => forge_cam_geom::boolean::region_of(
                &forge_cam_geom::boolean::boolean(&o, &disk, forge_cam_geom::boolean::Op::Union)
                    .map_err(|e| dbg(&e))
                    .ok()?,
            ),
        });
    }
    out
}

/// The support under the stock when no workholding is declared: the plane of the stock's
/// bottom, over the stock's box grown by 1 m each way (a path that leaves that square is far
/// outside any table this phase models; G5 bounds it by the travel when the setup is placed).
fn support_face(st: &Stock) -> Face {
    use forge_cam_geom::check::{Surf, TSeg, Trim};
    use forge_cam_geom::ival::Ival;
    let g = 1000.0;
    let (x0, y0) = (st.min[0] - g, st.min[1] - g);
    let (w, h) = (st.max[0] - st.min[0] + 2.0 * g, st.max[1] - st.min[1] + 2.0 * g);
    let rect = Trim {
        segs: vec![
            TSeg::Line {
                a: [0.0, 0.0],
                b: [w, 0.0],
            },
            TSeg::Line {
                a: [w, 0.0],
                b: [w, h],
            },
            TSeg::Line {
                a: [w, h],
                b: [0.0, h],
            },
            TSeg::Line {
                a: [0.0, h],
                b: [0.0, 0.0],
            },
        ],
    };
    Face::new(
        Surf::Plane {
            o: [x0, y0, st.min[2]],
            u: [1.0, 0.0, 0.0],
            v: [0.0, 1.0, 0.0],
        },
        Ival::new(0.0, w),
        Ival::new(0.0, h),
        Some(rect),
        1e-9,
        3000,
    )
}

/// Each hole of a section as a pocket region: the hole's loop reversed (its inside on the
/// left), with the islands standing in it, the loops it directly holds, reversed as holes. The
/// section is validated (closed loops whose pieces meet only at shared ends), so one point
/// strictly inside a loop's first piece is on no other loop, and whether that loop lies inside
/// another is decided by that point alone (exact ray casting). This is the hole less the section
/// there, without a boolean of the section against its own loops (all ties: slow).
/// tan by forge-math's sin and cos (the workspace's trigonometry).
fn tan_rad(x: f64) -> f64 {
    let (s, c) = forge_math::dmath::sin_cos(x);
    s / c
}

/// The length of (x, y).
fn len2(x: f64, y: f64) -> f64 {
    (x * x + y * y).sqrt()
}

/// The top of the stock `ip` within radius r of c, above height `from` (`from` where there is
/// none above it): the highest band of the stock's levels whose material meets that disk. On an
/// error in the stock's material, its top (the safe answer).
fn stock_top_over(ip: &forge_cam::stock::InProcess, c: [f64; 2], r: f64, from: f64) -> f64 {
    use forge_cam_geom::boolean::{Op, boolean};
    let disk = forge_cam::stock::disk(p2(c[0], c[1]), r);
    let lv = ip.levels();
    let mut top = from;
    for w in lv.windows(2) {
        let (z0, z1) = (w[0].max(from), w[1]);
        if z1 <= from || z1 <= top {
            continue;
        }
        match ip.material(0.5 * (z0 + z1)) {
            Ok(None) => {}
            Ok(Some(m)) => match boolean(&disk, &m, Op::Inter) {
                Ok(i) if i.is_empty() => {}
                _ => top = z1,
            },
            Err(_) => return ip.max[2],
        }
    }
    top
}

/// P ∖ Δ's boundary (a superset's) for a hole's thread Δ at each band (place, bottom, top): the
/// ring from the bore's radius rb to the major radius rm, declared in `removals`. The part's
/// faces with Δ taken out (a flat face at the band's heights loses Δ's disk, the bore's wall
/// above the band's bottom goes), plus Δ's outer wall and floor.
#[allow(clippy::too_many_arguments)]
fn thread_target(
    part_faces: &[Face],
    bands: &[([f64; 2], f64, f64)],
    rb: f64,
    rm: f64,
    hn: &str,
    major: f64,
    pitch: f64,
    removals: &mut Vec<String>,
) -> Vec<Face> {
    use forge_cam_geom::check::Surf;
    let mut faces: Vec<Face> = vec![];
    let mut extra: Vec<Face> = vec![];
    let mut id = 6000u32;

    for f in part_faces {
        let mut kept = Some(f.clone());
        // a flat face at the band's heights (the mouth's, an inner shoulder's): Δ's disk
        // taken out of it
        if let Some(forge_cam_geom::slab::Prism::Flat { z, region, .. }) = &f.prism
            && bands.iter().any(|(_, zb, zt)| *z >= zb - 1e-9 && *z <= zt + 1e-9)
        {
            let mut rg = trim_region(region);
            for (c, zb, zt) in bands {
                if *z < zb - 1e-9 || *z > zt + 1e-9 {
                    continue;
                }
                let a0 = p2(c[0] + rm, c[1]);
                let disk = Region {
                    loops: vec![Loop {
                        segs: vec![Seg::Arc {
                            a: a0,
                            b: a0,
                            c: p2(c[0], c[1]),
                            ccw: true,
                        }],
                    }],
                };
                rg = match rg.and_then(|r| {
                    forge_cam_geom::boolean::boolean(&r, &disk, forge_cam_geom::boolean::Op::Diff).ok()
                }) {
                    Some(l) if !l.is_empty() => Some(forge_cam_geom::boolean::region_of(&l)),
                    _ => None,
                };
            }
            kept = match rg {
                Some(r) => Some(forge_cam::stock::flat(&r, *z, f.mu, f.id)),
                // nothing of the face is left, or it could not be cut: the face as it is
                // (a superset: never less strict)
                None => Some(f.clone()),
            };
        }
        if let Surf::Cyl { o, x, y, ax, r } = f.surf
            && ax[0] == 0.0
            && ax[1] == 0.0
            && (r - rb).abs() <= 1e-6
        {
            for (c, zb, zt) in bands {
                if (o[0] - c[0]).abs() > 1e-6 || (o[1] - c[1]).abs() > 1e-6 {
                    continue;
                }
                // heights: o.z + ax.z q; the wall kept below the band only
                let (q_at_zb, q_at_zt) = ((zb - o[2]) * ax[2], (zt - o[2]) * ax[2]);
                let (qlo_band, qhi_band) = (q_at_zb.min(q_at_zt), q_at_zb.max(q_at_zt));
                let below = if ax[2] > 0.0 {
                    forge_cam_geom::ival::Ival::new(f.q.lo, f.q.hi.min(qlo_band))
                } else {
                    forge_cam_geom::ival::Ival::new(f.q.lo.max(qhi_band), f.q.hi)
                };
                kept = if below.lo < below.hi {
                    Some(Face::new(f.surf, f.p, below, None, f.mu, f.id))
                } else {
                    None
                };
                // Δ's outer wall over the band, the same sector at the major radius
                let band = forge_cam_geom::ival::Ival::new(qlo_band.max(f.q.lo.min(qlo_band)), qhi_band);
                extra.push(Face::new(
                    Surf::Cyl { o, x, y, ax, r: rm },
                    f.p,
                    band,
                    None,
                    f.mu,
                    id,
                ));
                id += 1;
            }
        }
        if let Some(k) = kept {
            faces.push(k);
        }
    }
    for (c, zb, zt) in bands {
        // Δ's floor: the ring at the band's bottom
        extra.push(forge_cam::stock::flat(
            &ring(*c, 0.5 * (rb + rm), 0.5 * (rm - rb)),
            *zb,
            1e-9,
            id,
        ));
        id += 1;
        removals.push(format!(
            "cosmetic_thread M{major}x{pitch} of `{hn}` at ({:.3}, {:.3}): the ring {rb:.3}..{rm:.3} mm from z {zb:.3} to {zt:.3}",
            c[0], c[1]
        ));
    }
    faces.extend(extra);
    faces
}

/// The band a loop of a path cut loop by loop cleared: its closed pass at its deepest level z
/// (the cutting moves of moves[start..end] at that height, chained end to start) grown and
/// shrunk by the cutter's radius, cleared from z up. Only where that holds: a flat end mill,
/// the loop's levels no further apart than its flutes, its first level within its flutes of the
/// stock's top; else None (the stock stays as it was staged: more material, never less).
fn loop_band(
    path: &OpPath,
    from: &[[f64; 3]],
    start: usize,
    end: usize,
    z: f64,
    tool: &ToolUse,
    stock_top: f64,
) -> Option<Region> {
    use forge_cam_geom::boolean::{Op, boolean, region_of};
    use forge_cam_geom::offset::offset;
    if tool.tool.kind != Kind::Flat {
        return None;
    }
    let (r, lcf) = (0.5 * tool.tool.dc, tool.tool.lcf);
    // each level's cutting moves in xy, in order: every level must trace the same curve (the
    // band is credited from z all the way up)
    let mut per: Vec<(f64, Vec<Seg>)> = vec![];
    let end = end.min(path.moves.len());
    for (mv, &a) in path.moves[start.min(end)..end]
        .iter()
        .zip(&from[start.min(end)..])
    {
        let sg = match *mv {
            PMove::Line {
                to,
                phase: Phase::Cut,
                ..
            } => {
                // a ramp or plunge between levels is no part of a level's curve
                if to[2] != a[2] || (to[0], to[1]) == (a[0], a[1]) {
                    continue;
                }
                (
                    to[2],
                    Seg::Line {
                        a: p2(a[0], a[1]),
                        b: p2(to[0], to[1]),
                    },
                )
            }
            PMove::Arc { to, c, cw, .. } => {
                if to[2] != a[2] {
                    continue;
                }
                (
                    to[2],
                    Seg::Arc {
                        a: p2(a[0], a[1]),
                        b: p2(to[0], to[1]),
                        c: p2(c[0], c[1]),
                        ccw: !cw,
                    },
                )
            }
            _ => continue,
        };
        match per.iter_mut().find(|(h, _)| *h == sg.0) {
            Some((_, v)) => v.push(sg.1),
            None => per.push((sg.0, vec![sg.1])),
        }
    }
    let segs = per.iter().find(|(h, _)| *h == z)?.1.clone();
    if segs.is_empty() || per.iter().any(|(_, v)| *v != segs) {
        return None;
    }
    let mut levels: Vec<f64> = per.iter().map(|(h, _)| *h).collect();
    levels.sort_by(f64::total_cmp);
    let top = *levels.last()?;
    if top + lcf < stock_top || levels.windows(2).any(|w| w[1] - w[0] > lcf) {
        return None;
    }
    // one closed chain, in order
    if segs[0].start() != segs.last()?.end() || segs.windows(2).any(|w| w[0].end() != w[1].start()) {
        return None;
    }
    let mut lp = Loop { segs };
    let poly = loop_polyline(&lp);
    let mut area = 0.0;
    for k in 0..poly.len() {
        let (p, q) = (poly[k], poly[(k + 1) % poly.len()]);
        area += p[0] * q[1] - q[0] * p[1];
    }
    if area < 0.0 {
        lp = lp.reversed();
    }
    let rg = Region { loops: vec![lp] };
    let (outer, _) = offset(&rg, -r).ok()?;
    let (inner, _) = offset(&rg, r).ok()?;
    let band = boolean(&region_of(&outer), &region_of(&inner), Op::Diff).ok()?;
    if band.is_empty() {
        return None;
    }
    Some(region_of(&band))
}

/// A kernel error as a refusal: its typed code and its words for a person.
trait Words {
    fn code(&self) -> &'static str;
    fn words(&self) -> String;
    /// `Code: Context, words.`, which `split_code` takes apart into the code and the sentence.
    fn refusal(&self, context: &str) -> String {
        let w = self.words();
        if context.is_empty() {
            let mut c = w.chars();
            let w = match c.next() {
                Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
                None => w,
            };
            format!("{}: {w}.", self.code())
        } else {
            format!("{}: {context}, {w}.", self.code())
        }
    }
}

impl Words for ops::OpError {
    fn code(&self) -> &'static str {
        match self {
            ops::OpError::Region(_) => "BadRegion",
            ops::OpError::ToolTooBig { .. } => "ToolTooBig",
            ops::OpError::NeedTool { .. } => "NeedTool",
        }
    }
    fn words(&self) -> String {
        match self {
            ops::OpError::Region(why) => format!("the area to cut is not a usable region ({why})"),
            ops::OpError::ToolTooBig { tool_d, why } => {
                format!("the {} mm tool does not fit: {why}", mm(*tool_d))
            }
            ops::OpError::NeedTool { what } => format!("no tool in the library for this: {what}"),
        }
    }
}

impl Words for forge_cam::section::SectionError {
    fn code(&self) -> &'static str {
        match self {
            forge_cam::section::SectionError::NotPrism { .. } => "NotPrism",
            forge_cam::section::SectionError::Open { .. } => "OpenSection",
            forge_cam::section::SectionError::Empty => "EmptySection",
        }
    }
    fn words(&self) -> String {
        match self {
            forge_cam::section::SectionError::NotPrism { face } => format!(
                "the part's face {face} is not straight-sided (a wall along z) there, so a 2.5D op cannot cut it: use a 3D op for that height, Waterline or 3D Rough"
            ),
            forge_cam::section::SectionError::Open { at } => format!(
                "the part's section there does not close into loops (it is open near ({}, {}))",
                mm(at.x),
                mm(at.y)
            ),
            forge_cam::section::SectionError::Empty => "the part has no section there".into(),
        }
    }
}

impl Words for forge_cam::lower::LowerError {
    fn code(&self) -> &'static str {
        "UnsupportedFace"
    }
    fn words(&self) -> String {
        match self {
            forge_cam::lower::LowerError::Unsupported { face, why } => {
                format!("its face {face} cannot be checked yet ({why})")
            }
        }
    }
}

/// A tool that cannot be built, for a person: which dimension, its value, what it must be.
fn tool_words(
    id: &str,
    t: &forge_tooling::Tool,
    stickout: f64,
    e: &forge_cam_geom::tool::ToolError,
) -> String {
    use forge_cam_geom::tool::ToolError;
    match e {
        ToolError::Bad("stickout") => format!(
            "BadTool: Tool `{id}`: its stick-out ({} mm) must be longer than its flute length ({} mm); lengthen the stick-out to more than {} mm, or pick a tool with shorter flutes.",
            mm(stickout),
            mm(t.lcf),
            mm(t.lcf)
        ),
        ToolError::Bad("lcf") => format!(
            "BadTool: Tool `{id}`: its flute length ({} mm) is shorter than its cutting tip.",
            mm(t.lcf)
        ),
        ToolError::Bad("dcon") => format!("BadTool: Tool `{id}`: its shank diameter must be over 0 mm."),
        ToolError::Bad("dc") => format!(
            "BadTool: Tool `{id}`: its cutting diameter ({} mm) is out of range for its kind.",
            mm(t.dc)
        ),
        ToolError::Bad("re") => format!(
            "BadTool: Tool `{id}`: its corner radius ({} mm) is out of range for its diameter.",
            mm(t.re)
        ),
        ToolError::Bad("angle") => format!(
            "BadTool: Tool `{id}`: its point angle ({}°) is out of range.",
            mm(t.angle)
        ),
        ToolError::Bad(what) => format!("BadTool: Tool `{id}`: its {what} is missing or out of range."),
        ToolError::Chain => format!("BadTool: Tool `{id}`: its profile does not close on its axis."),
    }
}

/// A sentence's first letter in capitals.
fn cap(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => String::new(),
    }
}

/// A post's error for a person, and its typed code.
fn post_words(e: &forge_post::PostError, post: &str) -> (&'static str, String) {
    use forge_post::PostError;
    match e {
        PostError::Dialect(why) => (
            "BadDialect",
            format!("The `{post}` post's table cannot be read: {why}."),
        ),
        PostError::Unavailable { name, reason } => (
            "PostUnavailable",
            format!("The post for the `{name}` control is not available: {reason}."),
        ),
        PostError::UnknownDialect { name, known } => (
            "UnknownPost",
            format!(
                "There is no post `{name}`; the posts are {}.",
                known
                    .iter()
                    .map(|k| format!("`{k}`"))
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
        ),
        PostError::Unsupported { what, fix } => (
            "PostUnsupported",
            format!("The `{post}` post cannot do this: {what}. {}.", cap(fix)),
        ),
        PostError::Range { what, value } => (
            "OutOfRange",
            format!(
                "{} is {}, more than the `{post}` post's words can hold.",
                cap(what),
                mm(*value)
            ),
        ),
    }
}

/// A refusal's typed code and its words: an error that starts `Code: ` with a code in
/// CamelCase (`NeedTool: no 6 mm reamer ..`) gives that code and the rest; any other has no code.
fn split_code(e: &str) -> (Option<String>, String) {
    if let Some((head, rest)) = e.split_once(": ")
        && !head.is_empty()
        && head.chars().all(|c| c.is_ascii_alphanumeric())
        && head.starts_with(|c: char| c.is_ascii_uppercase())
    {
        return (Some(head.to_string()), rest.to_string());
    }
    (None, e.to_string())
}

/// A length in mm for a person: at most three decimals, no trailing zeros.
fn mm(x: f64) -> String {
    let s = format!("{x:.3}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" { "0".into() } else { s.into() }
}

/// A check that refused an op, for a person: what part of the tool meets what, by how much, what
/// it must keep, and where (the move, its kind, the point). The check itself stays in `checks`,
/// typed, and its rule is the op's `code`.
fn check_words(c: &CheckOut) -> String {
    // the compensation pass's own refusal: no tool grown by the wear could be made exactly
    if c.rule == "compensation" {
        return c.other.clone();
    }
    let kind = match c.phase {
        "cut" => "a cutting move",
        "plunge" => "a plunge",
        "link" => "a link",
        "rapid" => "a rapid",
        "touch" => "a probing move",
        other => other,
    };
    let at = if c.at.iter().all(|x| x.is_finite()) {
        format!(" at ({}, {}, {})", mm(c.at[0]), mm(c.at[1]), mm(c.at[2]))
    } else {
        String::new()
    };
    let place = format!("on move {} ({kind}){at}", c.move_index);
    // "part face 12" -> the part, face 12
    let (thing, face) = match c.other.rsplit_once(" face ") {
        Some((w, id)) => (
            match w {
                "part" => "the part",
                "stock" => "the stock",
                "fixture" => "the workholding",
                x => x,
            }
            .to_string(),
            format!(" (its face {id})"),
        ),
        None => (c.other.clone(), String::new()),
    };
    // the plane under the stock where no workholding is modelled: what is there is unknown, so no
    // body may reach it; say how to make it checkable
    if c.rule == "fixture_collision" && c.other.starts_with("the support under the stock") {
        let who = if c.tool_part == "cutter" {
            "cutter"
        } else {
            "tool's shank or holder"
        };
        return format!(
            "The {who} reaches the bottom of the stock {place}, where no workholding is modelled, so what is under it is unknown. Model the workholding (a vise with its parallels, or a fixture) so the cut can be checked against it, or leave stock under the part (for example `below: 0.5` on the stock box)."
        );
    }
    match c.rule {
        "machine_limit" | "axis_limit" | "containment" => {
            let what = match c.rule {
                "machine_limit" => "The machine cannot run this op",
                "axis_limit" => "The path leaves the machine's travel",
                _ => "This move cannot be checked: the tool's top is not above the part and stock",
            };
            if c.rule == "containment" {
                format!(
                    "{what} {place} (the tool reaches z = {} mm; the part and stock rise to z = {} mm).",
                    mm(c.value),
                    mm(c.limit)
                )
            } else {
                format!("{what}: {}.", c.other)
            }
        }
        _ => {
            let subject = match (c.rule, c.tool_part) {
                ("probe_clear", _) => "The probe",
                ("rapid_clear", "cutter") => "On a rapid, the cutter",
                ("rapid_clear", _) => "On a rapid, the tool's shank or holder",
                (_, "cutter") => "The cutter",
                _ => "The tool's shank or holder",
            };
            let (d, lim) = (c.value, c.limit);
            let met = if c.verdict == "undecided" {
                format!(
                    "could not be proven clear of {thing}{face}: the closest it is proven to stay is {} mm",
                    mm(d)
                )
            } else if d < 0.0 {
                format!("would go {} mm into {thing}{face}", mm(-d))
            } else {
                format!("would come within {} mm of {thing}{face}", mm(d))
            };
            let need = if lim > 0.0 {
                format!("it must stay at least {} mm clear", mm(lim))
            } else if lim < 0.0 {
                format!("at most {} mm is allowed (the tolerance)", mm(-lim))
            } else {
                "it must not touch it".to_string()
            };
            format!("{subject} {met} {place}; {need}.")
        }
    }
}

/// A region's box: its segments' ends and each arc's extreme points that lie on it (in f64).
fn region_box(rg: &Region) -> [f64; 4] {
    let mut b = [f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY];
    let mut add = |x: f64, y: f64| b = [b[0].min(x), b[1].min(y), b[2].max(x), b[3].max(y)];
    for l in &rg.loops {
        for sg in &l.segs {
            let q = sg.start();
            add(q.x, q.y);
            if let Seg::Arc { a, b: e, c, ccw } = *sg {
                let r = len2(a.x - c.x, a.y - c.y);
                let ang = |p: P2| forge_math::dmath::atan2(p.y - c.y, p.x - c.x);
                // the sweep from a to e in the arc's sense, a full turn when they meet
                let (t0, t1) = (ang(a), ang(e));
                let tau = std::f64::consts::TAU;
                let mut sweep = if ccw { t1 - t0 } else { t0 - t1 };
                sweep = sweep.rem_euclid(tau);
                if a == e {
                    sweep = tau;
                }
                for k in 0..4 {
                    let t = k as f64 * 0.5 * std::f64::consts::PI;
                    let d = if ccw { t - t0 } else { t0 - t };
                    if d.rem_euclid(tau) <= sweep {
                        let (sn, cs) = forge_math::dmath::sin_cos(t);
                        add(c.x + r * cs, c.y + r * sn);
                    }
                }
            }
        }
    }
    b
}

/// Whether the pocket `rg` (a hole of a higher section, its outer loop counter-clockwise) is
/// still open in the section `below`: a point just inside rg's outer loop (1e-3 to the left of
/// its first segment) lies in no material of `below` (inside an even number of its loops). A
/// planning choice, not a proof: the certifier checks whatever is cut.
fn reaches(below: &Region, rg: &Region) -> bool {
    use forge_cam_geom::region;
    let Some(sg) = rg.loops.first().and_then(|l| l.segs.first()) else {
        return true;
    };
    let eps = 1e-3;
    let q = match *sg {
        Seg::Line { a, b } => {
            let (dx, dy) = (b.x - a.x, b.y - a.y);
            let n = len2(dx, dy);
            if n == 0.0 {
                return true;
            }
            (0.5 * (a.x + b.x) - eps * dy / n, 0.5 * (a.y + b.y) + eps * dx / n)
        }
        Seg::Arc { a, c, ccw, .. } => {
            let (dx, dy) = (c.x - a.x, c.y - a.y);
            let n = len2(dx, dy);
            if n == 0.0 {
                return true;
            }
            // left of travel: towards the centre on a counter-clockwise arc
            let k = if ccw { eps / n } else { -eps / n };
            (a.x + k * dx, a.y + k * dy)
        }
    };
    let mut cx = forge_cam_geom::real::Ctx::new();
    let Ok(ex) = region::validate(&mut cx, below) else {
        return true;
    };
    let p = forge_cam_geom::arr::pt(&mut cx, q.0, q.1);
    let inside = (0..below.loops.len())
        .filter(|&l| region::inside_loop(&mut cx, &ex, l, p))
        .count();
    inside % 2 == 0
}

/// Whether the pocket `rg` is a blind hole feature drilled down whose wall ends above z
/// `bottom`: its box is the hole's circle (centre and diameter within 1e-3).
fn hole_ends_above(holes: &[holes::HoleInfo], rg: &Region, bottom: f64) -> bool {
    let b = region_box(rg);
    let (cx, cy, w) = (0.5 * (b[0] + b[2]), 0.5 * (b[1] + b[3]), b[2] - b[0]);
    holes.iter().any(|h| {
        let Some(depth) = h.depth else {
            return false;
        };
        h.dir[2] < -0.999
            && (w - h.d).abs() <= 1e-3
            && h.places.iter().any(|p| {
                (p[0] - cx).abs() <= 1e-3 && (p[1] - cy).abs() <= 1e-3 && p[2] - depth > bottom + 1e-3
            })
    })
}

/// Where a pocket has material left to cut.
enum Rest {
    /// Earlier ops left none in the hole.
    Cleared,
    /// The part of the hole the tool needs to visit (a sub-region of it), and the material
    /// left in the hole.
    Near(Region, Region),
    /// The tool centres that touch the material left (inside the hole shrunk by r), and
    /// whether all that material lies within r of the allowed centres' edge (the hole's wall
    /// offset), so that one pass round the centres' edge sweeps it: pocketed as centres (its
    /// passes from its own edge in).
    Centres(Region, bool),
    /// The hole as it is (the stock's material could not be formed: the conservative answer).
    All,
}

/// The part of a pocket's region `rg` that a tool of radius `r` (plus leave) needs to visit
/// to cut the material earlier ops left at or above `floor`, M (the stock's material just above
/// the floor: the most material at any of the op's levels, a void counting from its floor up).
/// The tool centres that matter are C = (rg ⊖ r) ∩ (M ⊕ r): allowed (the disk inside rg) and
/// touching M. Passes covering C (its edge, then offsets in by the stepover) put the tool on
/// or within a stepover of every such centre, so they clear all the material pocketing rg
/// would, and they stay next to that material (rest machining by morphology: plain offsetting).
/// Where C cannot be formed, rg ∩ (M ⊕ 2r) pocketed as a hole (a
/// superset, also correct); any other failure: the whole hole.
fn rest_region(rg: &Region, ip: &forge_cam::stock::InProcess, floor: f64, r: f64) -> Rest {
    use forge_cam_geom::boolean::{Op, boolean, region_of};
    use forge_cam_geom::offset::offset;
    let m = match ip.material(floor) {
        Ok(Some(m)) => m,
        Ok(None) => return Rest::Cleared,
        Err(_) => return Rest::All,
    };
    let inside = match boolean(rg, &m, Op::Inter) {
        Ok(l) if l.is_empty() => return Rest::Cleared,
        Ok(l) => region_of(&l),
        Err(_) => return Rest::All,
    };
    // all of the hole still there: pocketed as it is (entered by its ramp)
    if matches!(boolean(rg, &m, Op::Diff), Ok(l) if l.is_empty()) {
        return Rest::All;
    }
    // grown by d (negative offsets grow); material left as slivers (a corner a bigger tool
    // left: two arcs meeting tangentially) has cusps the offset refuses as spikes: then each
    // piece's bounding box is grown instead (a superset, so still every disk that meets it)
    let grow = |g: &Region, d: f64| -> Option<Region> {
        let once = |x: &Region| match offset(x, -d) {
            Ok((l, _)) if !l.is_empty() => Some(region_of(&l)),
            _ => None,
        };
        once(g).or_else(|| once(&boxes_of(g)?))
    };
    let near = || -> Rest {
        match grow(&inside, 2.0 * r + 1e-3).and_then(|g| boolean(rg, &g, Op::Inter).ok()) {
            Some(l) if !l.is_empty() => Rest::Near(region_of(&l), inside.clone()),
            Some(_) => Rest::Cleared,
            None => Rest::All,
        }
    };
    let allowed = match offset(rg, r) {
        Ok((l, _)) if !l.is_empty() => region_of(&l),
        _ => return near(),
    };
    // M ⊕ r without growing M (whose slivers have cusps): M = S ∖ ∪ Vᵢ (the stock's box less the
    // voids that count at this floor), and (S ∖ ∪ Vᵢ) ⊕ r ⊆ (S ⊕ r) ∖ ∪ (Vᵢ ⊖ r): a point at
    // least r inside a void is at least r from all that is left (to 0.001, below). The voids are openings (smooth),
    // so shrinking them is clean; where it is not, M's pieces grown as before
    let near_material = || -> Option<Region> {
        let g = r + 1e-3;
        let (lo, hi) = (ip.min, ip.max);
        let q = [
            p2(lo[0] - g, lo[1] - g),
            p2(hi[0] + g, lo[1] - g),
            p2(hi[0] + g, hi[1] + g),
            p2(lo[0] - g, hi[1] + g),
        ];
        let mut acc = Region {
            loops: vec![Loop {
                segs: (0..4)
                    .map(|k| Seg::Line {
                        a: q[k],
                        b: q[(k + 1) % 4],
                    })
                    .collect(),
            }],
        };
        let below = ip.under.iter().filter(|(_, c)| floor < *c);
        for (v, _) in ip.voids.iter().filter(|(_, f)| *f <= floor).chain(below) {
            // (r − 0.001: a void touching the walls leaves no 0.001 strip along them; a centre so
            // dropped meets material by at most 0.001, under any tolerance)
            let sh = match offset(v, r - 1e-3) {
                Ok((l, _)) if l.is_empty() => continue,
                Ok((l, _)) => region_of(&l),
                Err(_) => return None,
            };
            let d = boolean(&acc, &sh, Op::Diff).ok()?;
            if d.is_empty() {
                return Some(Region { loops: vec![] });
            }
            acc = region_of(&d);
        }
        Some(acc)
    };
    let centres = match near_material()
        .filter(|g| !g.loops.is_empty())
        .or_else(|| grow(&inside, r + 1e-3))
        .and_then(|g| boolean(&allowed, &g, Op::Inter).ok())
    {
        Some(l) if l.is_empty() => return Rest::Cleared,
        Some(l) => region_of(&l),
        None => return near(),
    };
    // all the material within r of the allowed centres' edge: none of it in (rg ⊖ r) ⊖ r. Then
    // for a point x of it there is y on that edge with |x − y| ≤ r; y is an allowed centre
    // touching the material, so in C and on C's edge (C ⊆ the allowed centres): one pass on C's
    // edge sweeps x
    // (the core lies in rg, so its meet with the stock's material is its meet with the material
    // in rg; the stock's material has no cusp where a cleared arc meets rg's wall tangentially)
    let edge_only = match offset(rg, 2.0 * r) {
        Ok((l, _)) if l.is_empty() => true,
        Ok((l, _)) => matches!(boolean(&region_of(&l), &m, Op::Inter), Ok(x) if x.is_empty()),
        Err(_) => false,
    };
    Rest::Centres(centres, edge_only)
}

/// A region's connected pieces: each outer (counter-clockwise) loop with the holes directly
/// inside it. On any failure, the region whole.
fn components(rg: &Region) -> Vec<Region> {
    use forge_cam_geom::region;
    let mut cx = forge_cam_geom::real::Ctx::new();
    let Ok(ex) = region::validate(&mut cx, rg) else {
        return vec![rg.clone()];
    };
    let n = rg.loops.len();
    if n == 1 {
        return vec![rg.clone()];
    }
    let ccw: Vec<bool> = (0..n).map(|l| region::loop_ccw(&mut cx, &ex, l)).collect();
    let rep: Vec<_> = ex
        .loops
        .iter()
        .map(|&(first, _)| {
            let e = ex.elems[first];
            forge_cam_geom::arr::rep_point(&mut cx, &e.piece, e.piece.s, e.piece.e)
        })
        .collect();
    let within: Vec<Vec<bool>> = rep
        .iter()
        .enumerate()
        .map(|(k, q)| {
            (0..n)
                .map(|l| k != l && region::inside_loop(&mut cx, &ex, l, *q))
                .collect()
        })
        .collect();
    let mut out = vec![];
    for h in (0..n).filter(|&h| ccw[h]) {
        let mut loops = vec![rg.loops[h].clone()];
        for k in (0..n).filter(|&k| !ccw[k]) {
            if within[k][h] && !(0..n).any(|m| m != k && m != h && within[k][m] && within[m][h]) {
                loops.push(rg.loops[k].clone());
            }
        }
        out.push(Region { loops });
    }
    if out.is_empty() { vec![rg.clone()] } else { out }
}

/// Whether all of `material` inside `piece` lies within `reach` of the piece's edge: then the
/// pocket's outermost pass (its centre `reach / 2` in) sweeps all of it. False when unsure.
fn reach_of_edge(piece: &Region, material: &Region, reach: f64) -> bool {
    use forge_cam_geom::boolean::{Op, boolean};
    match forge_cam_geom::offset::offset(piece, reach) {
        Ok((l, _)) if l.is_empty() => true,
        Ok((l, _)) => matches!(
            boolean(&forge_cam_geom::boolean::region_of(&l), material, Op::Inter),
            Ok(x) if x.is_empty()
        ),
        Err(_) => false,
    }
}

/// The union of a region's loops' bounding boxes (an arc's box taken as its whole circle's):
/// a superset of the region with no cusps. None if the union cannot be formed.
fn boxes_of(rg: &Region) -> Option<Region> {
    use forge_cam_geom::boolean::{Op, boolean, region_of};
    let mut u: Option<Region> = None;
    for l in &rg.loops {
        let (mut lo, mut hi) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
        let mut take = |x: f64, y: f64| {
            lo = [lo[0].min(x), lo[1].min(y)];
            hi = [hi[0].max(x), hi[1].max(y)];
        };
        for sg in &l.segs {
            match *sg {
                Seg::Line { a, b } => {
                    take(a.x, a.y);
                    take(b.x, b.y);
                }
                Seg::Arc { a, c, .. } => {
                    let r = ((a.x - c.x).ipow(2) + (a.y - c.y).ipow(2)).sqrt();
                    take(c.x - r, c.y - r);
                    take(c.x + r, c.y + r);
                }
            }
        }
        if !(lo[0] < hi[0] && lo[1] < hi[1]) {
            continue;
        }
        let q = [
            p2(lo[0], lo[1]),
            p2(hi[0], lo[1]),
            p2(hi[0], hi[1]),
            p2(lo[0], hi[1]),
        ];
        let b = Region {
            loops: vec![Loop {
                segs: (0..4)
                    .map(|k| Seg::Line {
                        a: q[k],
                        b: q[(k + 1) % 4],
                    })
                    .collect(),
            }],
        };
        u = Some(match u {
            None => b,
            Some(r) => region_of(&boolean(&r, &b, Op::Union).ok()?),
        });
    }
    u
}

fn pockets_of(sec: &Region) -> Result<Vec<Region>, String> {
    use forge_cam_geom::region;
    let mut cx = forge_cam_geom::real::Ctx::new();
    let ex = region::validate(&mut cx, sec).map_err(|e| format!("{e:?}"))?;
    let n = sec.loops.len();
    let ccw: Vec<bool> = (0..n).map(|l| region::loop_ccw(&mut cx, &ex, l)).collect();
    let rep: Vec<_> = ex
        .loops
        .iter()
        .map(|&(first, _)| {
            let e = ex.elems[first];
            forge_cam_geom::arr::rep_point(&mut cx, &e.piece, e.piece.s, e.piece.e)
        })
        .collect();
    // within[k][l]: loop k lies inside loop l
    let within: Vec<Vec<bool>> = rep
        .iter()
        .enumerate()
        .map(|(k, q)| {
            (0..n)
                .map(|l| k != l && region::inside_loop(&mut cx, &ex, l, *q))
                .collect()
        })
        .collect();
    let mut out = vec![];
    for h in (0..n).filter(|&h| !ccw[h]) {
        let mut loops = vec![sec.loops[h].reversed()];
        for k in 0..n {
            // directly inside h: inside it, and inside nothing that is inside it
            if within[k][h] && !(0..n).any(|m| m != k && m != h && within[k][m] && within[m][h]) {
                loops.push(sec.loops[k].reversed());
            }
        }
        out.push(Region { loops });
    }
    if out.is_empty() {
        return Err("no inner boundary (hole) at that height".into());
    }
    Ok(out)
}

/// The section's outer loops alone (outside work), or its islands as pocket boundaries.
/// A contour's passes from its arguments: `direction: "climb" | "conventional"` (default
/// climb), `finish: n` radial passes
/// (default 1) `finish_step:` apart (default a tenth of the tool's diameter), `spring: n` the
/// last pass again (default 0).
fn contour_passes(a: &BTreeMap<String, V>, d: f64) -> Result<ops::Passes, String> {
    let count = |k: &str, default: f64, least: f64| -> Result<usize, String> {
        let x = get_num(a, k, Some(default))?;
        if x.fract() != 0.0 || x < least || x > 100.0 {
            return Err(format!("`{k}` must be a whole number from {least} to 100"));
        }
        Ok(x as usize)
    };
    let climb = match a.get("direction") {
        None => true,
        Some(V::Str(s)) if s == "climb" => true,
        Some(V::Str(s)) if s == "conventional" => false,
        Some(_) => return Err("direction: \"climb\" or \"conventional\"".into()),
    };
    let finish_step = get_num(a, "finish_step", Some(0.1 * d))?;
    if !(finish_step > 0.0 && finish_step.is_finite()) {
        return Err("`finish_step` must be a length over 0 mm".into());
    }
    Ok(ops::Passes {
        climb,
        finish: count("finish", 1.0, 1.0)?,
        finish_step,
        spring: count("spring", 0.0, 0.0)?,
    })
}

/// A contour's leads from its arguments: `lead: "none" | "arc" | "line"` (default none: the
/// tool comes down on the loop), `lead_radius:` (an arc's, default half the tool's diameter),
/// `lead_sweep:` (degrees, default 90), `lead_length:` (the tangent line before the arc in and
/// after it out; default 0 for an arc, half the tool's diameter for a line), `entry: (x, y)`
/// (start each loop at its point nearest this one) and `overlap:` (cut on past the start by
/// this length before leaving, default 0). The same lead goes in and out.
fn contour_leads(a: &BTreeMap<String, V>, d: f64) -> Result<forge_cam::leads::Leads, String> {
    use forge_cam::leads::{Lead, Leads};
    let kind = get_str(a, "lead", Some("none"))?;
    let len_arg = |k: &str, default: f64| -> Result<f64, String> {
        let x = get_num(a, k, Some(default))?;
        if !(x >= 0.0 && x.is_finite()) {
            return Err(format!("{k}: a length, 0 or more"));
        }
        Ok(x)
    };
    let lead = match kind.as_str() {
        "none" => {
            for k in ["lead_radius", "lead_sweep", "lead_length"] {
                if a.contains_key(k) {
                    return Err(format!(
                        "`{k}:` needs a lead: add `lead: \"arc\"` or `lead: \"line\"`"
                    ));
                }
            }
            None
        }
        "arc" => {
            let radius = len_arg("lead_radius", 0.5 * d)?;
            let sweep_deg = get_num(a, "lead_sweep", Some(90.0))?;
            if !(sweep_deg > 0.0 && sweep_deg <= 180.0) {
                return Err("lead_sweep: degrees, over 0 and at most 180".into());
            }
            if radius <= 0.0 {
                return Err("lead_radius: a length over 0 (or `lead: \"line\"`)".into());
            }
            Some(Lead {
                radius,
                sweep_deg,
                length: len_arg("lead_length", 0.0)?,
            })
        }
        "line" => {
            if a.contains_key("lead_radius") || a.contains_key("lead_sweep") {
                return Err(
                    "a line lead takes `lead_length:` only (an arc takes `lead_radius:` and `lead_sweep:`)"
                        .into(),
                );
            }
            let length = len_arg("lead_length", 0.5 * d)?;
            if length <= 0.0 {
                return Err("lead_length: a length over 0".into());
            }
            Some(Lead {
                radius: 0.0,
                sweep_deg: 0.0,
                length,
            })
        }
        k => return Err(format!("lead: \"none\", \"arc\" or \"line\", not \"{k}\"")),
    };
    let entry = match a.get("entry") {
        None => None,
        Some(V::Tuple(t)) if t.len() == 2 => match (num(&t[0]), num(&t[1])) {
            (Some(x), Some(y)) if x.is_finite() && y.is_finite() => Some([x, y]),
            _ => return Err("entry: a point (x, y)".into()),
        },
        Some(_) => return Err("entry: a point (x, y)".into()),
    };
    Ok(Leads {
        lead_in: lead,
        lead_out: lead,
        entry,
        overlap: len_arg("overlap", 0.0)?,
    })
}

/// A contour's holding tabs from its arguments: `tabs: n` per loop evenly spaced, or
/// `tab_spacing:` (one every that length), or `tab_at: [(x, y), ..]` (one at each loop's point
/// nearest each); `tab_width:` (the bridge, default the tool's diameter), `tab_height:` (above
/// the contour's bottom, default 1, less than its depth), `tab_shape: "rect" | "triangle"`
/// (default rect). None of them: no tabs.
fn contour_tabs(
    a: &BTreeMap<String, V>,
    d: f64,
    depth: f64,
) -> Result<Option<forge_cam::tabs::Tabs>, String> {
    use forge_cam::tabs::{TabPlace, TabShape, Tabs};
    let given: Vec<&str> = ["tabs", "tab_spacing", "tab_at"]
        .into_iter()
        .filter(|k| a.contains_key(*k))
        .collect();
    let place = match given.as_slice() {
        [] => {
            for k in ["tab_width", "tab_height", "tab_shape"] {
                if a.contains_key(k) {
                    return Err(format!(
                        "`{k}:` needs tabs: add `tabs: N`, `tab_spacing:` or `tab_at:`"
                    ));
                }
            }
            return Ok(None);
        }
        ["tabs"] => {
            let n = get_num(a, "tabs", None)?;
            if n.fract() != 0.0 || !(1.0..=100.0).contains(&n) {
                return Err("tabs: a whole number from 1 to 100".into());
            }
            TabPlace::Count(n as usize)
        }
        ["tab_spacing"] => {
            let sp = get_num(a, "tab_spacing", None)?;
            if !(sp > 0.0 && sp.is_finite()) {
                return Err("tab_spacing: a length over 0".into());
            }
            TabPlace::Spacing(sp)
        }
        ["tab_at"] => {
            let vs: Vec<&V> = match a.get("tab_at") {
                // one point alone
                Some(v @ V::Tuple(t)) if t.len() == 2 && t.iter().all(|x| matches!(x, V::Num(_))) => vec![v],
                Some(V::Tuple(t)) => t.iter().collect(),
                _ => vec![],
            };
            let mut ps = vec![];
            for v in vs {
                match v {
                    V::Tuple(t) if t.len() == 2 => match (num(&t[0]), num(&t[1])) {
                        (Some(x), Some(y)) if x.is_finite() && y.is_finite() => ps.push([x, y]),
                        _ => return Err("tab_at: points (x, y)".into()),
                    },
                    _ => return Err("tab_at: points (x, y)".into()),
                }
            }
            if ps.is_empty() {
                return Err("tab_at: points (x, y)".into());
            }
            TabPlace::At(ps)
        }
        _ => return Err("give one of `tabs:`, `tab_spacing:` and `tab_at:`".into()),
    };
    let width = get_num(a, "tab_width", Some(d))?;
    if !(width > 0.0 && width.is_finite()) {
        return Err("tab_width: a length over 0".into());
    }
    let height = get_num(a, "tab_height", Some(1.0))?;
    if !(height > 0.0 && height < depth) {
        return Err(format!(
            "tab_height: a length over 0 and under the contour's depth ({depth})"
        ));
    }
    let shape = match get_str(a, "tab_shape", Some("rect"))?.as_str() {
        "rect" => TabShape::Rect,
        "triangle" => TabShape::Triangle,
        k => return Err(format!("tab_shape: \"rect\" or \"triangle\", not \"{k}\"")),
    };
    Ok(Some(Tabs {
        place,
        width,
        height,
        shape,
    }))
}

/// A thread mill's passes from its arguments.
struct ThreadParams {
    passes: usize,
    spring: usize,
    starts: usize,
    left: bool,
    arc_lead: bool,
}

/// `passes:` radial passes (default 1), `spring:` (default 0), `starts:` (default 1),
/// `hand: "right" | "left"` (default right), `lead: "line" | "arc"` (default line).
fn thread_params(a: &BTreeMap<String, V>) -> Result<ThreadParams, String> {
    let count = |k: &str, default: f64, least: f64| -> Result<usize, String> {
        let x = get_num(a, k, Some(default))?;
        if x.fract() != 0.0 || x < least || x > 20.0 {
            return Err(format!("{k}: a whole number from {least} to 20"));
        }
        Ok(x as usize)
    };
    let left = match get_str(a, "hand", Some("right"))?.as_str() {
        "right" => false,
        "left" => true,
        k => return Err(format!("hand: \"right\" or \"left\", not \"{k}\"")),
    };
    let arc_lead = match get_str(a, "lead", Some("line"))?.as_str() {
        "line" => false,
        "arc" => true,
        k => return Err(format!("thread_mill's lead: \"line\" or \"arc\", not \"{k}\"")),
    };
    Ok(ThreadParams {
        passes: count("passes", 1.0, 1.0)?,
        spring: count("spring", 0.0, 0.0)?,
        starts: count("starts", 1.0, 1.0)?,
        left,
        arc_lead,
    })
}

/// The section's outer boundary (its loops inside no other: the outline) or its holes (the
/// loops directly inside an outer one), as a region. An island standing in a hole (a loop two
/// deep, counter-clockwise like an outline) is neither: taken as an outline it made the region
/// refused (a sense at the wrong depth), and a hole in such an island is not the part's hole.
/// A chain of a part's edges (its source `src`, read beside `pdir`) joined into one closed loop,
/// counter-clockwise: the loop, its height and how many edges it has. `text` is the part's own
/// expression for them (`edges(of: boss)`, a `'` standing for a `"`), asked on the finished
/// part, or the edges' handles (`@e1f2 @e3a4`, as picked in the viewport or listed by `query`).
/// They must be lines and arcs of circles in one horizontal plane, joined end to end.
fn chain_of(src: &str, pdir: &Path, text: &str) -> Result<(Loop, f64, usize), String> {
    use forge_agent::select::{self, Ent};
    use forge_geom::curve::Curve;
    let words: Vec<&str> = text.split_whitespace().collect();
    let by_handle = !words.is_empty() && words.iter().all(|w| w.starts_with('@'));
    let ask = text.replace('\'', "\"");
    let opts = forge_lang::Options {
        dir: Some(pdir.to_path_buf()),
        asks: if by_handle { vec![] } else { vec![ask] },
        ..Default::default()
    };
    let (run, _) = forge_lang::run(src, opts, Default::default());
    let body = run.body.as_ref().ok_or("chain(..): the part did not build")?;
    let mut ids = vec![];
    if by_handle {
        let hs = select::handles(body);
        for w in &words {
            let e = body
                .edge_ids()
                .find(|&e| hs.get(&select::name(body, Ent::Edge(e))).is_some_and(|h| h == w))
                .ok_or_else(|| format!("chain(..): `{w}` is not an edge of the part"))?;
            if !ids.contains(&e) {
                ids.push(e);
            }
        }
    } else {
        match run.asked.first().map(|(_, a)| a) {
            Some(forge_lang::anchors::Asked::Edges(names)) => {
                for n in names {
                    if let Some(e) = body.edge_ids().find(|&e| body.edge(e).name == *n)
                        && !ids.contains(&e)
                    {
                        ids.push(e);
                    }
                }
            }
            Some(forge_lang::anchors::Asked::Nothing) | None => {
                return Err(format!("chain(..): `{text}` is not in the part"));
            }
            Some(_) => {
                return Err(format!("chain(..): `{text}` is not edges; {CHAIN_USE}"));
            }
        }
    }
    if ids.is_empty() {
        return Err(format!("chain(..): `{text}` names no edge"));
    }
    // each edge a segment in the plane, with its height
    let mut segs = vec![];
    let mut z0: Option<f64> = None;
    for &id in &ids {
        let e = body.edge(id);
        let (a, b) = (body.vertex(e.start).point, body.vertex(e.end).point);
        let mut zs = vec![a.z, b.z];
        let sg = match &e.curve {
            Curve::Line(_) => Seg::Line {
                a: p2(a.x, a.y),
                b: p2(b.x, b.y),
            },
            Curve::Circle(c) => {
                let n = c.frame.z().get();
                if !(n.x == 0.0 && n.y == 0.0 && n.z.abs() == 1.0) {
                    return Err(format!(
                        "chain(..): an arc of the chain is not horizontal (its axis {:.3}, {:.3}, {:.3}): a chain lies in one horizontal plane",
                        n.x, n.y, n.z
                    ));
                }
                zs.push(c.frame.origin.z);
                Seg::Arc {
                    a: p2(a.x, a.y),
                    b: p2(b.x, b.y),
                    c: p2(c.frame.origin.x, c.frame.origin.y),
                    // an edge runs the way its circle's angle grows: about the circle's z
                    ccw: n.z > 0.0,
                }
            }
            _ => {
                return Err(
                    "chain(..): a chain takes lines and arcs of circles; one of its edges is another curve"
                        .into(),
                );
            }
        };
        for z in zs {
            let z0 = *z0.get_or_insert(z);
            if (z - z0).abs() > 1e-6 {
                return Err(format!(
                    "chain(..): its edges are not at one height (z = {} and {} mm): a chain lies in one horizontal plane",
                    mm(z0),
                    mm(z)
                ));
            }
        }
        segs.push(sg);
    }
    let z = z0.unwrap_or(0.0);
    let lp = chain_loop(segs)?;
    let lp = if forge_cam::leads::area(&lp.segs) < 0.0 {
        lp.reversed()
    } else {
        lp
    };
    let n = ids.len();
    Ok((lp, z, n))
}

/// The edges a chain's handles name (`@e1f2 @e3a4`), each as a polyline in the part's frame, to
/// draw them where they were picked (an arc in steps of at most 1/64 of a turn). An expression,
/// or a handle the part does not have, draws nothing.
pub fn chain_lines(src: &str, pdir: &Path, text: &str) -> Vec<Vec<[f64; 3]>> {
    use forge_agent::select::{self, Ent};
    use forge_geom::curve::Curve;
    let words: Vec<&str> = text.split_whitespace().collect();
    if words.is_empty() || !words.iter().all(|w| w.starts_with('@')) {
        return vec![];
    }
    let opts = forge_lang::Options {
        dir: Some(pdir.to_path_buf()),
        ..Default::default()
    };
    let (run, _) = forge_lang::run(src, opts, Default::default());
    let Some(body) = run.body.as_ref() else {
        return vec![];
    };
    let hs = select::handles(body);
    let mut out = vec![];
    for e in body.edge_ids() {
        if !hs
            .get(&select::name(body, Ent::Edge(e)))
            .is_some_and(|h| words.contains(&h.as_str()))
        {
            continue;
        }
        let ed = body.edge(e);
        let (a, b) = (body.vertex(ed.start).point, body.vertex(ed.end).point);
        match &ed.curve {
            Curve::Circle(c) => {
                let (o, x, y) = (c.frame.origin, c.frame.x().get(), c.frame.y().get());
                let ang = |p: forge_math::Point3| {
                    let d = p - o;
                    forge_math::dmath::atan2(d.dot(y), d.dot(x))
                };
                let t0 = ang(a);
                let mut sweep = ang(b) - t0;
                if sweep <= 1e-12 {
                    sweep += std::f64::consts::TAU;
                }
                let n = ((sweep / std::f64::consts::TAU * 64.0).ceil() as usize).max(2);
                out.push(
                    (0..=n)
                        .map(|k| {
                            let t = t0 + sweep * k as f64 / n as f64;
                            let p = o
                                + x * (c.radius * forge_math::dmath::cos(t))
                                + y * (c.radius * forge_math::dmath::sin(t));
                            [p.x, p.y, p.z]
                        })
                        .collect(),
                );
            }
            _ => out.push(vec![[a.x, a.y, a.z], [b.x, b.y, b.z]]),
        }
    }
    out
}

/// A picked chain in words, for the op dialog: "4 edges · closed loop at z = 18 mm", or while
/// it cannot be cut, how many edges and what is missing ("1 edge · not a closed loop yet: open
/// at (0, 0) and (60, 0)"). The bool: the chain is a closed loop a contour can follow.
pub fn chain_words(src: &str, pdir: &Path, text: &str) -> (bool, String) {
    let words: Vec<&str> = text.split_whitespace().collect();
    let n = words.len();
    let edges = |n: usize| {
        if n == 1 {
            "1 edge".to_string()
        } else {
            format!("{n} edges")
        }
    };
    // an expression (`edges(of: boss)`) names a number of edges only the part knows
    let count = |n: usize| {
        if words.iter().all(|w| w.starts_with('@')) {
            edges(n)
        } else {
            "the chain".to_string()
        }
    };
    match chain_of(src, pdir, text) {
        Ok((_, z, n)) => (
            true,
            format!("{} \u{b7} closed loop at z = {} mm", edges(n), mm(z)),
        ),
        Err(e) => {
            let why = e.trim_start_matches("chain(..): ");
            let why = why.strip_prefix("the chain ").unwrap_or(why);
            let open = why.starts_with("is open");
            let why = if open {
                format!("not a closed loop yet: {}", why.trim_start_matches("is "))
            } else {
                why.to_string()
            };
            (false, format!("{} \u{b7} {why}", count(n)))
        }
    }
}

/// How `chain` is written.
const CHAIN_USE: &str = "chain(PART, \"EDGES\"): the part's edges as one closed loop, as the part's own expression (`edges(of: boss)`, with ' for a quote) or their handles (`@e1f2 @e3a4`)";

/// Segments joined end to end into one closed loop (each turned as it must be, its ends made
/// those of its neighbours'): refused where the chain is open, branches, or makes more than one
/// loop.
fn chain_loop(mut segs: Vec<Seg>) -> Result<Loop, String> {
    const NEAR: f64 = 1e-6;
    let near = |p: P2, q: P2| (p.x - q.x).abs() <= NEAR && (p.y - q.y).abs() <= NEAR;
    let rev = |s: Seg| match s {
        Seg::Line { a, b } => Seg::Line { a: b, b: a },
        Seg::Arc { a, b, c, ccw } => Seg::Arc {
            a: b,
            b: a,
            c,
            ccw: !ccw,
        },
    };
    let with_start = |s: Seg, p: P2| match s {
        Seg::Line { b, .. } => Seg::Line { a: p, b },
        Seg::Arc { b, c, ccw, .. } => Seg::Arc { a: p, b, c, ccw },
    };
    let at = |p: P2| format!("({}, {})", mm(p.x), mm(p.y));
    let first = segs.remove(0);
    let mut out = vec![first];
    // a full circle is a loop of its own
    if near(first.start(), first.end()) {
        if !segs.is_empty() {
            return Err(format!(
                "chain(..): its edges make more than one loop (a full circle and {} more): a chain is one",
                segs.len()
            ));
        }
        return Ok(Loop { segs: out });
    }
    while !segs.is_empty() {
        let end = out.last().unwrap().end();
        let found: Vec<usize> = (0..segs.len())
            .filter(|&k| near(segs[k].start(), end) || near(segs[k].end(), end))
            .collect();
        match found[..] {
            [] => {
                if near(end, out[0].start()) {
                    return Err(format!(
                        "chain(..): its edges make more than one loop ({} edges left past the first): a chain is one",
                        segs.len()
                    ));
                }
                return Err(format!(
                    "chain(..): the chain is open at {}: no edge of it continues there",
                    at(end)
                ));
            }
            [k] => {
                let s = segs.remove(k);
                let s = if near(s.start(), end) { s } else { rev(s) };
                out.push(with_start(s, end));
            }
            _ => return Err(format!("chain(..): the chain branches at {}", at(end))),
        }
    }
    let (end, start) = (out.last().unwrap().end(), out[0].start());
    if !near(end, start) {
        return Err(format!(
            "chain(..): the chain is open at {} and {}",
            at(start),
            at(end)
        ));
    }
    // closed exactly: the last segment ends where the first starts
    let last = out.pop().unwrap();
    let last = rev(with_start(rev(last), start));
    out.push(last);
    Ok(Loop { segs: out })
}

fn outer_or_inner(sec: &Region, outer: bool) -> Result<Region, String> {
    let mut cx = forge_cam_geom::real::Ctx::new();
    let ex = forge_cam_geom::region::validate(&mut cx, sec).map_err(|e| format!("{e:?}"))?;
    let mut loops = vec![];
    for l in 0..sec.loops.len() {
        // its depth: how many other loops hold a point of it (its first vertex)
        let q = ex.elems[ex.loops[l].0].piece.s;
        let depth = (0..sec.loops.len())
            .filter(|&k| k != l && forge_cam_geom::region::inside_loop(&mut cx, &ex, k, q))
            .count();
        if depth == if outer { 0 } else { 1 } {
            loops.push(if outer {
                sec.loops[l].clone()
            } else {
                sec.loops[l].reversed()
            });
        }
    }
    if loops.is_empty() {
        return Err(if outer {
            "no outer boundary at that height".into()
        } else {
            "no inner boundary (hole) at that height".into()
        });
    }
    Ok(Region { loops })
}

impl Cam {
    /// G5 for one op's posted path: with the setup placed (`at:`), every position (an arc by its
    /// circle's box, a superset) as each joint sees it (the spindle's Z: the tip's plus the tool's
    /// length, stick-out and holder gauge) within the joint's travel, proven in outward-rounded
    /// arithmetic; unplaced, each axis's span within its travel's width. The first violation.
    fn axis_limits(&self, oi: usize, posted: &OpPath) -> Option<CheckOut> {
        let s = &self.setups[self.ops[oi].setup];
        let m = self.lib.machine(&s.machine).ok()?;
        let t = &self.tools[posted.tool];
        let gauge = t
            .holder
            .as_ref()
            .and_then(|h| self.lib.holder(h).ok())
            .map_or(0.0, |h| h.gauge_length);
        let len = t.stickout + gauge;
        // the path's box in program coordinates (part frame less the WCS origin)
        let mut lo = [f64::INFINITY; 3];
        let mut hi = [f64::NEG_INFINITY; 3];
        let mut add = |p: [f64; 3]| {
            for k in 0..3 {
                lo[k] = lo[k].min(p[k] - s.origin[k]);
                hi[k] = hi[k].max(p[k] - s.origin[k]);
            }
        };
        add(posted.start);
        let mut at = posted.start;
        for mv in &posted.moves {
            match *mv {
                PMove::Rapid { to } | PMove::Line { to, .. } => {
                    add(to);
                    at = to;
                }
                PMove::Arc { to, c, cw, .. } => {
                    // the arc's own box: its ends, and each axis extreme its sweep passes
                    // (c ± r on that axis), widened past rounding; the full circle's box when
                    // the sweep's ends are not resolved
                    let r = ((at[0] - c[0]).ipow(2) + (at[1] - c[1]).ipow(2)).sqrt() * (1.0 + 1e-12);
                    let (zl, zh) = (to[2].min(at[2]), to[2].max(at[2]));
                    add([at[0], at[1], zl]);
                    add([to[0], to[1], zh]);
                    let a0 = forge_math::dmath::atan2(at[1] - c[1], at[0] - c[0]);
                    let a1 = forge_math::dmath::atan2(to[1] - c[1], to[0] - c[0]);
                    let tau = std::f64::consts::TAU;
                    // the counter-clockwise sweep from its start s to its end e, in [0, τ)
                    let (st, en) = if cw { (a1, a0) } else { (a0, a1) };
                    let mut sw = en - st;
                    while sw < 0.0 {
                        sw += tau;
                    }
                    while sw >= tau {
                        sw -= tau;
                    }
                    // a sweep of (almost) nothing is the whole circle to the control
                    let full = sw <= 1e-9;
                    for (q, ext) in [
                        (0.0, [c[0] + r, c[1], zh]),
                        (0.5 * std::f64::consts::PI, [c[0], c[1] + r, zh]),
                        (std::f64::consts::PI, [c[0] - r, c[1], zl]),
                        (1.5 * std::f64::consts::PI, [c[0], c[1] - r, zl]),
                    ] {
                        let mut d = q - st;
                        while d < 0.0 {
                            d += tau;
                        }
                        while d >= tau {
                            d -= tau;
                        }
                        // within the sweep, or within a few ulps of its ends (taken as within)
                        if full || d <= sw + 1e-9 || d >= tau - 1e-9 {
                            add(ext);
                        }
                    }
                    at = to;
                }
                // a probe move reaches as far as its overtravel past the contact
                PMove::Probe { to, over, back, .. } => {
                    add(to);
                    add(probe_end(at, to, over));
                    if !back {
                        at = to;
                    }
                }
                PMove::Cycle { .. } => {}
            }
        }
        use forge_cam_geom::ival::Ival;
        for k in 0..3 {
            let Some(j) = m.joints.iter().find(|j| {
                let a = j.axis;
                (0..3).all(|q| if q == k { a[q].abs() == 1.0 } else { a[q] == 0.0 })
            }) else {
                continue;
            };
            let sign = j.axis[k];
            let extra = if k == 2 { len } else { 0.0 };
            let fail = |value: f64, limit: f64, what: String| CheckOut {
                rule: "axis_limit",
                verdict: "fail",
                value,
                limit,
                at: [f64::NAN; 3],
                tool_part: "machine",
                other: what,
                phase: "path",
                move_index: 0,
                path: 0,
            };
            match s.at {
                Some(o) => {
                    // the joint's coordinate at the box's ends: sign (p + at) + extra
                    for (p, end) in [(lo[k], "least"), (hi[k], "greatest")] {
                        let v = Ival::pt(p).add(Ival::pt(o[k])).add(Ival::pt(extra)).scale(sign);
                        if !(v.lo >= j.range[0] && v.hi <= j.range[1]) {
                            let lim = if v.lo < j.range[0] { j.range[0] } else { j.range[1] };
                            return Some(fail(
                                if v.lo < j.range[0] { v.lo } else { v.hi },
                                lim,
                                format!(
                                    "joint {}: the path's {end} reach is outside its travel {:?}",
                                    j.name, j.range
                                ),
                            ));
                        }
                    }
                }
                None => {
                    let span = Ival::pt(hi[k]).sub(Ival::pt(lo[k])).hi;
                    let width = j.range[1] - j.range[0];
                    if span > width {
                        return Some(fail(
                            span,
                            width,
                            format!(
                                "joint {}: the path spans {span:.3} mm, the travel {width:.3} mm",
                                j.name
                            ),
                        ));
                    }
                }
            }
        }
        None
    }

    /// G5's runtime limits for one op's posted records, as the control reads them back: every
    /// spindle speed (S, a whole number) within the machine's range, and every feed (F, at
    /// `feed_decimals`, so F = q / 10^k exactly) at most its feed limit. Decided exactly: q and
    /// the limits are compared as integers and f64 values scaled in outward-rounded arithmetic
    /// (a limit's scaled lower end), so a pass is never a rounding. The first violation.
    fn runtime_limits(
        &self,
        oi: usize,
        ms: &[forge_post::Motion],
        feed_decimals: u32,
        inch: bool,
    ) -> Option<CheckOut> {
        let s = &self.setups[self.ops[oi].setup];
        let m = self.lib.machine(&s.machine).ok()?;
        let fail = |value: f64, limit: f64, what: String, i: usize| CheckOut {
            rule: "machine_limit",
            verdict: "fail",
            value,
            limit,
            at: [f64::NAN; 3],
            tool_part: "machine",
            other: what,
            phase: "path",
            move_index: i,
            path: 0,
        };
        // 10^k exactly (k ≤ 22, so the power is an exact f64), then the limit times it
        let k = feed_decimals.min(22) as i32;
        let fs = if inch { 10f64.ipow(k) / 25.4 } else { 10f64.ipow(k) };
        let over = |q: i64| feed_over(q, k as u32, inch, m.max_feed);
        for (i, mo) in ms.iter().enumerate() {
            match *mo {
                // |q| < 2^53: the integer is the f64
                forge_post::Motion::Spindle(q, _)
                    if q.unsigned_abs() >= 1 << 53
                        || (q as f64) < m.rpm[0]
                        || (q as f64) > m.rpm[1]
                        || m.rpm[0].is_nan()
                        || m.rpm[1].is_nan() =>
                {
                    let n = q as f64;
                    return Some(fail(
                        n,
                        if n < m.rpm[0] { m.rpm[0] } else { m.rpm[1] },
                        format!(
                            "spindle S{q}: outside the machine's range {} to {} rpm",
                            m.rpm[0], m.rpm[1]
                        ),
                        i,
                    ));
                }
                forge_post::Motion::Feed(_, q)
                | forge_post::Motion::Arc { f: q, .. }
                | forge_post::Motion::Probe(_, q)
                    if q.unsigned_abs() >= 1 << 53 || over(q) =>
                {
                    let v = q as f64 / fs;
                    return Some(fail(
                        v,
                        m.max_feed,
                        format!("feed F{v}: over the machine's feed limit {} mm/min", m.max_feed),
                        i,
                    ));
                }
                _ => {}
            }
        }
        None
    }

    /// The certified checks again, on demand, over what was posted (no op is generated again):
    /// for each op (or the one named), every posted path checked by the full checker, the
    /// staged in-process stock built for every path (none skipped), the fixture or support,
    /// and G5's travel. The checks name the path they are on (`CheckOut::path`).
    pub fn check(&self, op: Option<&str>) -> Vec<OpChecks> {
        let mut out = vec![];
        for (oi, o) in self.ops.iter().enumerate() {
            if op.is_some_and(|n| n != o.name) {
                continue;
            }
            let mut oc = OpChecks {
                op: o.name.clone(),
                clear: !o.posted.is_empty(),
                checks: vec![],
                pairs: 0,
                cells: 0,
            };
            for (pi, posted) in o.posted.iter().enumerate() {
                let mut sum = self.certify_posted(oi, posted, true);
                if let Some(c) = self.axis_limits(oi, posted) {
                    sum.clear = false;
                    sum.checks.insert(0, c);
                }
                for c in &mut sum.checks {
                    c.path = pi;
                }
                oc.clear &= sum.clear;
                oc.pairs += sum.pairs;
                oc.cells += sum.cells;
                oc.checks.extend(sum.checks);
            }
            out.push(oc);
        }
        out
    }

    /// G1–G3 and the fixture (or support) for one posted path of op `oi`, against the staged
    /// in-process stock: built where a check against it could fail, or always with `full_stock`
    /// (the on-demand check). The checks' fixture names filled in.
    fn certify_posted(&self, oi: usize, posted: &OpPath, full_stock: bool) -> ops::CheckSummary {
        let s = &self.setups[self.ops[oi].setup];
        let path = posted;
        let tool = self.tools[path.tool].clone();
        let part = &self.parts[s.part];
        // the stock at each move: the op's start, then after each completed level (a
        // retract after cutting at depth d), its voids cleared down to d (levels go down)
        let base = self.ops[oi]
            .stock_before
            .clone()
            .unwrap_or_else(|| forge_cam::stock::InProcess::new(s.stock.min, s.stock.max));
        // what each stage's faces are made from, in order (the memo key's: `faces_of` is a
        // function of the in-process stock and, on its error, the setup's stock alone)
        let stage_ips: std::cell::RefCell<Vec<String>> = std::cell::RefCell::new(Vec::new());
        let faces_of = |ip: &forge_cam::stock::InProcess| {
            stage_ips.borrow_mut().push(format!("{ip:?}"));
            // a clock only when asked: std's panics in a browser page
            let t0 = std::env::var("FORGE_CAM_DEBUG")
                .is_ok()
                .then(forge_math::clock::Instant::now);
            let r = ip.faces();
            if let Some(t0) = t0 {
                eprintln!(
                    "{}: stock faces {:?} in {:?} (voids {}, under {})",
                    s.name,
                    r.as_ref().map(|f| f.len()),
                    t0.elapsed(),
                    ip.voids.len(),
                    ip.under.len()
                );
            }
            r.unwrap_or_else(|e| {
                if std::env::var("FORGE_CAM_DEBUG").is_ok() {
                    eprintln!("stock faces: {e}");
                }
                s.stock.faces()
            })
        };
        // the stock is checked against the tool's non-cutting bodies, and against every body
        // on a rapid. Where each such body stays, through each move, at least the
        // clearance (and the stock faces' μ, with room) above the stock's top, no stock point
        // comes within the limit (the stock lies under its top; the limit is at most the
        // clearance): those checks cannot fail, and the staged stock is not built
        // (Heights.lean `setDist_of_heights`). Else it is, as before.
        let top = base.max[2];
        let stock_needed = {
            use forge_cam_geom::ival::Ival;
            // the least a checked body's lowest point may be: top + clearance + room
            let need = Ival::pt(top)
                .add(Ival::pt(s.clearance.max(0.0)))
                .add(Ival::pt(1e-3))
                .hi;
            ops::checker_moves(posted).iter().any(|(m, ph, _)| {
                let tip = m.at(Ival::new(0.0, 1.0))[2].lo;
                tool.shape.bodies.iter().any(|b| {
                    let low = Ival::pt(tip).add(Ival::pt(b.z0)).lo;
                    // above it (a NaN is not)
                    let above = matches!(
                        low.partial_cmp(&need),
                        Some(std::cmp::Ordering::Greater | std::cmp::Ordering::Equal)
                    );
                    (b.part == forge_cam_geom::tool::Part::NonCutting || *ph == Phase::Rapid) && !above
                })
            })
        };
        // FULL_STOCK: build it anyway (the differential test of the skip)
        let stock_needed = stock_needed || full_stock;
        let mut stages = if stock_needed {
            vec![(0usize, faces_of(&base))]
        } else {
            vec![(0usize, vec![])]
        };
        let mut deepest = f64::INFINITY;
        let mut cut_z: Option<f64> = None;
        // the highest cut at or after each move: a level at depth d is complete (every pass
        // above d cut) only if no later cut is above d. A path that goes back up to cut (a
        // contour's finishing loops after its roughing loop has reached the bottom) gets no
        // stage there: the stock stays as staged before, which holds more material, never less
        let mut from = vec![posted.start; posted.moves.len()];
        {
            let mut at = posted.start;
            for (i, m) in posted.moves.iter().enumerate() {
                from[i] = at;
                at = match *m {
                    PMove::Rapid { to } | PMove::Line { to, .. } | PMove::Arc { to, .. } => to,
                    PMove::Cycle { holes, clear, .. } => [holes[0], holes[1], clear],
                    #[allow(unreachable_patterns)]
                    _ => at,
                };
            }
        }
        let mut later_top = vec![f64::NEG_INFINITY; posted.moves.len() + 1];
        for (i, m) in posted.moves.iter().enumerate().rev() {
            let a = from[i];
            // the cutting moves (a pass along a level, a ramp, a helix), at their higher end; a
            // plunge or link goes down a column its level's passes clear around it
            let z = match *m {
                PMove::Line {
                    to,
                    phase: Phase::Cut,
                    ..
                } => {
                    if to[0] == a[0] && to[1] == a[1] {
                        f64::NEG_INFINITY
                    } else {
                        to[2].max(a[2])
                    }
                }
                PMove::Arc { to, .. } => to[2].max(a[2]),
                _ => f64::NEG_INFINITY,
            };
            later_top[i] = later_top[i + 1].max(z);
        }
        // the next cutting move's height from each move on: a loop of a path cut loop by loop
        // ends where the next cut is above the depth it reached
        let mut next_cut = vec![f64::NEG_INFINITY; posted.moves.len() + 1];
        for (i, m) in posted.moves.iter().enumerate().rev() {
            next_cut[i] = match *m {
                PMove::Line {
                    to,
                    phase: Phase::Cut,
                    ..
                }
                | PMove::Arc { to, .. } => to[2],
                _ => next_cut[i + 1],
            };
        }
        // the bands each completed loop cleared (from its bottom up), and the depth the op's own
        // voids were last staged to
        let mut loop_bands: Vec<(Region, f64)> = vec![];
        let mut loop_start = 0usize;
        let stage_of = |bands: &[(Region, f64)], voids_to: f64| {
            let mut ip = base.clone();
            if voids_to.is_finite() {
                for (v, floor) in &self.ops[oi].voids {
                    let f = floor.max(voids_to);
                    match v {
                        None => ip.face_to(f),
                        Some(r) => ip.cut(r.clone(), f),
                    }
                }
            }
            for (r, f) in bands {
                ip.cut(r.clone(), *f);
            }
            ip
        };
        // the current loop's band down to its last completed level (a loop plunges from level to
        // level without a link)
        let mut cur_band: Option<(Region, f64)> = None;
        for (i, m) in posted.moves.iter().enumerate() {
            match *m {
                // a plunge after cutting a level: within a loop cut loop by loop, that level is
                // complete, and the loop's band so far is cleared down to it
                PMove::Line {
                    phase: Phase::Plunge, ..
                } if stock_needed && cut_z.is_some() && later_top[i] > cut_z.unwrap_or(0.0) => {
                    let z = cut_z.take().unwrap_or(0.0);
                    if let Some(b) = loop_band(posted, &from, loop_start, i, z, &tool, base.max[2]) {
                        cur_band = Some((b, z));
                        let mut all = loop_bands.clone();
                        all.extend(cur_band.clone());
                        stages.push((i, faces_of(&stage_of(&all, deepest))));
                    }
                }
                // a plunge straight down to the next level after cutting one, with nothing later
                // above it (a pocket that stays down level to level): that level is complete,
                // as at the retract it replaced (below), so the op's own voids are staged to it
                PMove::Line {
                    phase: Phase::Plunge, ..
                } if stock_needed
                    && cut_z.is_some_and(|z| z < deepest && later_top[i] <= z)
                    && !self.ops[oi].voids.is_empty() =>
                {
                    let z = cut_z.take().unwrap_or(deepest);
                    deepest = z;
                    let mut all = loop_bands.clone();
                    all.extend(cur_band.clone());
                    stages.push((i, faces_of(&stage_of(&all, z))));
                }
                // a level's depth: the lowest point it cut (the feed back up is not one)
                PMove::Line {
                    to,
                    phase: Phase::Cut,
                    ..
                }
                | PMove::Arc { to, .. } => cut_z = Some(cut_z.map_or(to[2], |c: f64| c.min(to[2]))),
                // (a hop, forge_cam::hop, ends a level as the retract it replaced did)
                PMove::Line {
                    phase: Phase::Link | Phase::Hop,
                    ..
                }
                | PMove::Rapid { .. } => {
                    let z = cut_z.take();
                    // a loop of a path cut loop by loop ends here: its own band, cleared from
                    // the depth it reached up (loop_band: only where that is so)
                    if let Some(z) = z
                        && stock_needed
                        && later_top[i] > z
                        && next_cut[i] > z + 1e-9
                    {
                        if let Some(b) = loop_band(posted, &from, loop_start, i, z, &tool, base.max[2]) {
                            loop_bands.push((b, z));
                            stages.push((i, faces_of(&stage_of(&loop_bands, deepest))));
                        } else if let Some(b) = cur_band.take() {
                            // its last level is not one the band holds for: what it did hold
                            loop_bands.push(b);
                        }
                        cur_band = None;
                        loop_start = i + 1;
                    }
                    if let Some(z) = z
                        && stock_needed
                        && z < deepest
                        && later_top[i] <= z
                        && !self.ops[oi].voids.is_empty()
                    {
                        deepest = z;
                        let mut all = loop_bands.clone();
                        all.extend(cur_band.clone());
                        let ip = stage_of(&all, z);
                        if std::env::var("FORGE_CAM_DEBUG").is_ok() {
                            let m = ip.material(z + 0.1).map(|m| {
                                m.map(|m| {
                                    (
                                        m.loops.len(),
                                        m.loops.iter().map(|l| l.segs.len()).collect::<Vec<_>>(),
                                    )
                                })
                            });
                            eprintln!("stage at {z}: levels {:?} material above {m:?}", ip.levels());
                        }
                        stages.push((i, faces_of(&ip)));
                    }
                }
                _ => {}
            }
        }
        if std::env::var("FORGE_CAM_DEBUG").is_ok() {
            eprintln!(
                "{}: voids {:?} stages {:?}",
                self.ops[oi].name,
                self.ops[oi]
                    .voids
                    .iter()
                    .map(|v| (v.0.as_ref().map(|r| r.loops.len()), v.1))
                    .collect::<Vec<_>>(),
                stages.iter().map(|s| (s.0, s.1.len())).collect::<Vec<_>>()
            );
        }
        // with no workholding declared, whatever holds the stock is under it: the plane of the
        // stock's bottom is the support, and no body of the tool may reach it (G2)
        let ffaces = s.ffaces.get_or_init(|| match &s.fixture {
            Some(f) => f.faces(),
            None => vec![support_face(&s.stock)],
        });
        let fclear = s.fixture.as_ref().map_or(0.0, |f| f.clearance);
        let target = self.ops[oi].target.as_ref().unwrap_or(&part.faces);
        let surfacing = matches!(
            self.ops[oi].kind,
            "parallel"
                | "waterline"
                | "zlevel"
                | "pencil"
                | "scallop"
                | "rest"
                | "steep_shallow"
                | "spiral"
                | "radial"
                | "ramping"
                | "flat"
        );
        // the key's stand-ins for the faces (each formatted once, not per op): the part's
        // faces' text (made once per part), or the op's own target's; the stages' in-process
        // stocks (and the setup's stock, `faces_of`'s fallback) with their move indices; the
        // fixture (its faces are `Fixture::faces` of it) or the stock (its support face)
        let target_key: std::borrow::Cow<str> = match &self.ops[oi].target {
            Some(t) => format!("own {t:?}").into(),
            None => part.faces_key().into(),
        };
        let stages_key = format!(
            "{:?}",
            (
                stock_needed,
                stages.iter().map(|x| x.0).collect::<Vec<_>>(),
                &s.stock,
                &*stage_ips.borrow()
            )
        );
        let fixture_key = s
            .fkey
            .get_or_init(|| fixture_key(s.fixture.as_ref(), &s.stock))
            .clone();
        let mut sum = certify_memo(
            posted,
            &tool,
            (target, &target_key),
            (&stages, &stages_key),
            (ffaces.as_slice(), &fixture_key),
            fclear,
            s.tol,
            s.clearance,
            surfacing,
        );
        // under compensation (`comp: "wear"`) the control moves the tool sideways by what its
        // wear register holds, at most w, and the cutter in it may be up to w larger: every body
        // is checked again grown by what that can move it (the cutter by 2w, the rest by w; a
        // body moved by d lies in it grown by d), against the in-process stock (which holds the
        // part) and the fixture. The cutter's own cut is the nominal one (the register set to
        // the cutter's size puts its edge on the posted path's): the pass above.
        if let Some((_, w0)) = self.ops[oi].comp {
            // the wear rounded up to a multiple of 2^-20 mm (a larger wear is checked: sound),
            // so the radii it is added to stay exact
            let w = (w0 * 1048576.0).ceil() / 1048576.0;
            let grown = tool.shape.grown(2.0 * w, w).map(|shape| ops::ToolUse {
                shape,
                ..tool.clone()
            });
            match grown {
                Some(g) => {
                    let mut s2 = certify_memo(
                        posted,
                        &g,
                        (
                            &[],
                            "none (compensation pass: the in-process stock holds the part)",
                        ),
                        (&stages, &stages_key),
                        (ffaces.as_slice(), &fixture_key),
                        fclear,
                        s.tol,
                        s.clearance,
                        surfacing,
                    );
                    for c in &mut s2.checks {
                        c.other = format!("under compensation (wear up to {} mm): {}", mm(w0), c.other);
                    }
                    sum.clear = sum.clear && s2.clear;
                    sum.pairs += s2.pairs;
                    sum.cells += s2.cells;
                    sum.least = sum.least.min(s2.least);
                    sum.checks.extend(s2.checks);
                }
                None => {
                    sum.clear = false;
                    sum.checks.push(ops::CheckOut {
                        rule: "compensation",
                        verdict: "undecided",
                        value: w,
                        limit: 0.0,
                        at: [f64::NAN; 3],
                        tool_part: "tool",
                        other: format!(
                            "Cutter compensation: the tool grown by the wear ({} mm) cannot be made exactly (a radius plus the wear rounds); give a wear such as 0.125.",
                            mm(w0)
                        ),
                        phase: "path",
                        move_index: 0,
                        path: 0,
                    });
                }
            }
        }
        if let Some(f) = &s.fixture {
            for c in &mut sum.checks {
                if c.rule == "fixture_collision"
                    && let Some(id) = c.other.strip_prefix("fixture face ").and_then(|x| x.parse().ok())
                    && let Some(p) = f.piece_of(id)
                {
                    c.other = format!("{} ({p})", c.other);
                }
            }
        } else {
            for c in &mut sum.checks {
                if c.rule == "fixture_collision" {
                    c.other = "the support under the stock (no workholding declared)".into();
                }
            }
        }
        sum
    }

    /// The height above which a tool tip (every tool body's lowest point) keeps the setup's
    /// clearance from everything a move is checked against: the part, the stock and the fixture
    /// (or the support), each face with its μ, plus room. A rapid wholly at or above it is clear
    /// in any axis order (Heights.lean `apart_of_heights`), so a control's dog-leg G00 there is
    /// safe; below it a rapid is posted one axis at a time.
    fn safe_z(&self, su: usize) -> f64 {
        use forge_cam_geom::ival::Ival;
        let s = &self.setups[su];
        let ffaces = s.ffaces.get_or_init(|| match &s.fixture {
            Some(f) => f.faces(),
            None => vec![support_face(&s.stock)],
        });
        let mut top = s.stock.max[2];
        for f in self.parts[s.part].faces.iter().chain(ffaces.iter()) {
            top = top.max(Ival::pt(f.bbox[2].hi).add(Ival::pt(f.mu)).hi);
        }
        Ival::pt(top).add(Ival::pt(s.clearance)).add(Ival::pt(1e-3)).hi
    }

    /// The clear height of each setup the ops run in is above everything a tool must miss
    /// (`safe_z`): every path is entered from above at it, from a tool change's Z home or the last
    /// path's end at or above it, in whatever order the control moves the axes (the hypothesis of
    /// apart_of_heights). Refused, typed (`LowClear`) with the fix, after the ops' own checks.
    fn clear_heights(&self, op_ids: &[usize]) -> Result<(), (&'static str, String)> {
        let mut order: Vec<usize> = vec![];
        for &oi in op_ids {
            let su = self.ops[oi].setup;
            if !order.contains(&su) {
                order.push(su);
            }
        }
        for &su in &order {
            let (c, zs) = (self.setups[su].heights.clear, self.safe_z(su));
            if c.partial_cmp(&zs).is_none_or(|o| o.is_lt()) {
                let top = self.setups[su].stock.max[2];
                return Err((
                    "LowClear",
                    format!(
                        "Setup `{}`'s clear height (z = {}) is not above everything a tool must miss (the part, the stock and the workholding reach z = {}, with the clearance): a tool coming down from a tool change, or between paths, could meet them. SetArg clear: {} (mm above the stock's top)",
                        self.setups[su].name,
                        mm(c),
                        mm(zs - self.setups[su].clearance),
                        mm((zs - top).ceil().max(1.0))
                    ),
                ));
            }
        }
        Ok(())
    }

    /// A program of several setups (its ops' setups, in the order they run) runs each in its
    /// own work offset with a program stop before each but the first: refused, typed with the
    /// fix, where the setups share an offset or the dialect has no offsets or no stop.
    /// Whether setups a and b are indexed setups of the part as it sits on the table, held
    /// alike: one runs after the other with no refixturing, only an index.
    fn same_hold(&self, a: usize, b: usize) -> bool {
        let (sa, sb) = (&self.setups[a], &self.setups[b]);
        match (&sa.index, &sb.index) {
            (Some(x), Some(y)) => {
                sa.machine == sb.machine
                    && self.original(sa.part) == self.original(sb.part)
                    && x.part_stock == y.part_stock
                    && x.part_fixture.as_ref().map(|f| (&f.name, f.boxes()))
                        == y.part_fixture.as_ref().map(|f| (&f.name, f.boxes()))
            }
            _ => false,
        }
    }

    fn setup_sequence(
        &self,
        op_ids: &[usize],
        post: &str,
        d: &forge_post::Dialect,
    ) -> Result<(), (&'static str, String)> {
        let mut order: Vec<usize> = vec![];
        for &oi in op_ids {
            let su = self.ops[oi].setup;
            if !order.contains(&su) {
                order.push(su);
            }
        }
        // indexed setups: a post that writes rotary words, and every setup of the program
        // indexed (one left out would run where the last index left the rotaries)
        if let Some(&ix) = order.iter().find(|&&i| self.setups[i].index.is_some()) {
            if d.template("rotary_index").is_empty() {
                return Err((
                    "NoRotaryIndex",
                    format!(
                        "Setup `{}` is indexed ({}), and the `{post}` post does not write it: {}. Post it on `linuxcnc` (RS274/NGC's A, B, C words) or `sinumerik-840d`",
                        self.setups[ix].name,
                        rotary_words(&self.setups[ix].index.as_ref().expect("indexed").joints),
                        forge_post::work_plane_why(d)
                    ),
                ));
            }
            if let Some(&u) = order.iter().find(|&&i| self.setups[i].index.is_none()) {
                return Err((
                    "NotIndexed",
                    format!(
                        "Setup `{}` is not indexed and `{}` is: in one program it would run with the rotaries where the last index left them. SetArg up: \"+z\" on setup `{}` (its rotaries indexed home), or post it as its own program",
                        self.setups[u].name, self.setups[ix].name, self.setups[u].name
                    ),
                ));
            }
        }
        if order.len() < 2 {
            return Ok(());
        }
        let names = order
            .iter()
            .map(|&i| format!("`{}`", self.setups[i].name))
            .collect::<Vec<_>>()
            .join(", ");
        if d.template("wcs").is_empty() {
            return Err((
                "NoWorkOffsets",
                format!(
                    "The `{post}` post writes no work offset, so the setups {names} cannot run in one program: post each setup as its own program."
                ),
            ));
        }
        if d.template("program_stop").is_empty() {
            return Err((
                "NoProgramStop",
                format!(
                    "The `{post}` post states no program stop to refixture the part between the setups {names}: post each setup as its own program."
                ),
            ));
        }
        for (k, &b) in order.iter().enumerate() {
            if let Some(&a) = order[..k]
                .iter()
                .find(|&&a| self.setups[a].wcs == self.setups[b].wcs)
            {
                let used: Vec<u32> = order.iter().map(|&i| self.setups[i].wcs).collect();
                let free = (0..6).find(|w| !used.contains(w)).unwrap_or(5);
                return Err((
                    "SameWorkOffset",
                    format!(
                        "Setups `{}` and `{}` both run in G{}: each setup of one program needs its own work offset, set where its part sits. SetArg wcs: {free} on setup `{}` (G{})",
                        self.setups[a].name,
                        self.setups[b].name,
                        54 + self.setups[b].wcs,
                        self.setups[b].name,
                        54 + free
                    ),
                ));
            }
        }
        Ok(())
    }

    /// Posts the setups' ops, reads the text back, and certifies the path the text means.
    fn post(
        &mut self,
        name: &str,
        setups: &[usize],
        sel: Option<&[usize]>,
        post: &str,
        number: u32,
        opts: &PostOpts,
    ) -> ProgramOut {
        let mut po = ProgramOut {
            setups: setups.to_vec(),
            ops: vec![],
            setup: None,
            name: name.into(),
            post: post.into(),
            text: None,
            lines: 0,
            path_lines: vec![],
            error: None,
            code: None,
            round_trip: false,
            inch: opts.inch,
            post_file: None,
        };
        // a built-in post by name, else the project's own `cam/posts/NAME.toml` (data only,
        // sandboxed: forge_post::Dialect::user), its name its file's
        let got = match forge_post::Dialect::get(post) {
            Err(forge_post::PostError::UnknownDialect { name, mut known }) => match self.posts.get(post) {
                Some((file, src)) => match forge_post::Dialect::user(src) {
                    Ok(d) if d.name == post => {
                        po.post_file = Some((file.clone(), src.clone()));
                        Ok(d)
                    }
                    Ok(d) => Err(forge_post::PostError::Dialect(format!(
                        "{file} names itself `{}`: a post's name is its file's (`{post}`)",
                        d.name
                    ))),
                    Err(forge_post::PostError::Dialect(why)) => {
                        Err(forge_post::PostError::Dialect(format!("{file}: {why}")))
                    }
                    Err(e) => Err(e),
                },
                None => {
                    known.extend(self.posts.keys().cloned());
                    Err(forge_post::PostError::UnknownDialect { name, known })
                }
            },
            r => r,
        };
        let mut d = match got {
            Ok(d) => d,
            Err(e) => {
                let (c, w) = post_words(&e, post);
                po.code = Some(c.into());
                po.error = Some(w);
                return po;
            }
        };
        if let Some((f, _)) = &po.post_file {
            self.warnings.push(format!(
                "program `{name}` is posted with your own post {f}: its codes are yours, cited by no source; the text is read back and certified as with any post"
            ));
        }
        // inches: the dialect's cited inch code and its inch number formats (refused, with the
        // fix, where no source gives the code); the text is quantised in inches exactly and read
        // back to mm exactly (mm_per_unit) before it is certified
        if opts.inch {
            d = match d.with(&forge_post::PostOptions {
                inch: true,
                ..Default::default()
            }) {
                Ok(d) => d,
                Err(e) => {
                    let (c, w) = post_words(&e, post);
                    po.code = Some(c.into());
                    po.error = Some(w);
                    return po;
                }
            };
        }
        // the program's own number formats: the text is quantised, read back and certified at
        // them, as at the dialect's
        if let Some(k) = opts.decimals {
            d.decimals = k;
        }
        if let Some(k) = opts.feed_decimals {
            d.feed_decimals = k;
        }
        // an inch step coarser than a setup's tolerance: a coordinate exact in mm (a floor, a
        // wall) may post up to half a step past it, which the certifier then refuses; say why
        if d.inch {
            let step = 254.0 / (10.0 * 10f64.ipow(d.decimals as i32));
            for &si in setups {
                let tol = self.setups[si].tol;
                if step > tol {
                    self.warnings.push(format!(
                        "program `{name}`: in inches `{post}` writes {} decimals, a step of {step} mm, coarser than setup `{}`'s tol: {tol} mm: a cut may post past the tolerance and be refused (tol: {} or more, or units: \"mm\")",
                        d.decimals,
                        self.setups[si].name,
                        (2.0 * step * 1000.0).ceil() / 1000.0
                    ));
                }
            }
        }
        let mut recs = vec![];
        // a control with no cited probe move but cited probing macros (Renishaw Inspection
        // Plus on Haas): a probe path is written with the macros
        let macros = d.template("probe_move").is_empty() && !d.template("probe_surface").is_empty();
        // posting errors found while writing the records (a probe move the macros cannot say)
        let mut refused: Option<String> = None;
        // a canned cycle traversing between holes under `safe_z` (refused after the checks)
        let mut low_cycle: Option<String> = None;
        let mut current_tool: Option<u32> = None;
        // where the last path left the tool, in the part's frame
        let mut last: Option<(usize, [f64; 3])> = None;
        // each op's records, and which records are whose
        let mut spans: Vec<(usize, usize, usize, usize)> = vec![];
        // each index record and its setup (a frames dialect's frames follow from them)
        let mut index_recs: Vec<(usize, usize)> = vec![];
        let op_ids: Vec<usize> = (0..self.ops.len())
            .filter(|&i| {
                setups.contains(&self.ops[i].setup)
                    && !self.ops[i].paths.is_empty()
                    && sel.is_none_or(|s| s.contains(&i))
            })
            .collect();
        po.ops = op_ids.clone();
        // several setups in one program: each runs in its own work offset (the control has one
        // per setup, each set where its part sits), with a program stop before each one but
        // the first (to refixture), or none is posted
        if let Err((c, e)) = self.setup_sequence(&op_ids, post, &d) {
            po.code = Some(c.into());
            po.error = Some(e);
            return po;
        }
        let mut cur_setup: Option<usize> = None;
        for &oi in &op_ids {
            let op = &self.ops[oi];
            let s = &self.setups[op.setup];
            let o = s.origin;
            let w = |p: [f64; 3]| [p[0] - o[0], p[1] - o[1], p[2] - o[2]];
            if let Some(cs) = cur_setup
                && cs != op.setup
            {
                // the last setup's end: spindle and coolant off, Z home, and the stop; the next
                // setup's tool is called afresh (spindle and coolant with it). Between two
                // indexed setups of the part as it sits on the table: no stop, the index below
                if current_tool.is_some() {
                    recs.push(Rec::SpindleStop);
                    recs.push(Rec::Coolant(forge_post::Coolant::Off));
                }
                if post != "grbl" {
                    recs.push(Rec::Home);
                }
                if !self.same_hold(cs, op.setup) {
                    recs.push(Rec::Comment(format!(
                        "setup {}: refixture the part, set its work offset G{}, then cycle start",
                        s.name,
                        54 + s.wcs
                    )));
                    recs.push(Rec::Stop);
                }
                current_tool = None;
                last = None;
            }
            // a stop the user placed before the op: spindle and coolant off and Z home, as at a
            // setup's end, the message, then M00 (or M01); the tool is called afresh after it
            if let Some((optional, msg)) = &op.stop {
                if current_tool.is_some() {
                    recs.push(Rec::SpindleStop);
                    recs.push(Rec::Coolant(forge_post::Coolant::Off));
                }
                if post != "grbl" {
                    recs.push(Rec::Home);
                }
                recs.push(Rec::Comment(msg.clone()));
                recs.push(if *optional { Rec::OptionalStop } else { Rec::Stop });
                current_tool = None;
                last = None;
            }
            // an indexed setup's start: the tool retracted, the rotaries turned (one rapid
            // block), its work offset
            if cur_setup != Some(op.setup)
                && let Some(ix) = &s.index
            {
                if cur_setup.is_none() && post != "grbl" {
                    recs.push(Rec::Home);
                }
                recs.push(Rec::Comment(format!(
                    "setup {}: index {}",
                    s.name,
                    rotary_words(&ix.joints)
                )));
                let cyclic = |n: &str| {
                    crate::machines::record(&s.machine)
                        .and_then(|d| d.joint_index(n).map(|j| d.joints[j].cyclic))
                        .unwrap_or(false)
                };
                index_recs.push((recs.len(), op.setup));
                recs.push(Rec::Index(
                    ix.joints
                        .iter()
                        .map(|(n, v)| (n.chars().next().unwrap_or('?'), *v, cyclic(n)))
                        .collect(),
                ));
            }
            recs.push(Rec::Comment(format!("{} ({})", op.name, op.kind)));
            if cur_setup != Some(op.setup) {
                recs.push(Rec::Wcs(s.wcs));
                cur_setup = Some(op.setup);
            }
            // a hole plan's several tools: one path each
            for (pi, p) in op.paths.iter().enumerate() {
                let start = recs.len();
                let t = &self.tools[p.tool];
                if current_tool != Some(t.t) {
                    // GRBL changes tools by hand (M0) and has no machine-safe Z to go to: Z up to
                    // the setup's clearance height in the work coordinates first (known in the
                    // WCS without homing), and the operator told to set Z for the new tool
                    if post == "grbl"
                        && current_tool.is_some()
                        && let Some((ls, l)) = last
                        && ls == op.setup
                    {
                        recs.push(Rec::Rapid(w([l[0], l[1], s.heights.clear])));
                    }
                    if post == "grbl" && current_tool.is_some() {
                        recs.push(Rec::Comment("set Z zero for the new tool before resuming".into()));
                    }
                    if current_tool.is_some() {
                        recs.push(Rec::SpindleStop);
                        recs.push(Rec::Coolant(forge_post::Coolant::Off));
                    }
                    // Z to the machine's safe position first (the dialect's retract_home: G91 G28 Z0,
                    // G53 G0 Z0): an M06 need not move Z, and a longer tool would come down
                    // into the stock where the last one stood (GRBL has none: above)
                    if post != "grbl" {
                        recs.push(Rec::Home);
                    }
                    recs.push(Rec::ToolChange {
                        t: t.t,
                        h: t.t,
                        name: t.tool.id.clone(),
                    });
                    current_tool = Some(t.t);
                }
                let rpm = if p.rpm > 0.0 {
                    p.rpm
                } else {
                    op.feeds.map(|f| f.rpm).unwrap_or(3000.0)
                };
                if t.probe {
                    // a touch probe is not spun or cooled
                    recs.push(Rec::SpindleStop);
                    recs.push(Rec::Coolant(forge_post::Coolant::Off));
                } else {
                    recs.push(Rec::Spindle { rpm, cw: true });
                    // the op's own, else the program's, else the path's
                    recs.push(Rec::Coolant(op.coolant.or(opts.coolant).unwrap_or(p.coolant)));
                }
                // in from above: to the clear height over the start (the move from the tool change
                // or the last path, at or above it, is clear by heights), then down to the start,
                // a move of this path, checked
                let clear = s.heights.clear;
                let zs = self.safe_z(op.setup);
                if p.start[2] < clear {
                    recs.push(Rec::Rapid(w([p.start[0], p.start[1], clear])));
                }
                recs.push(Rec::Rapid(w(p.start)));
                let mut cur = p.start;
                if t.probe && macros {
                    // the probe switched on, every move of it protected, each probe move a
                    // single-surface measure; switched off and Z home at the end
                    recs.push(Rec::ProbeOn(true));
                    let r = 0.5 * t.tool.dc;
                    let set = op
                        .probe
                        .as_ref()
                        .filter(|pr| pr.kind == "surface")
                        .and_then(|pr| pr.wcs);
                    for m in &p.moves {
                        let from = cur;
                        match *m {
                            PMove::Rapid { to } => {
                                for l in rapid_legs(cur, to, zs) {
                                    recs.push(Rec::Rapid(w(l)));
                                }
                                cur = to;
                            }
                            PMove::Line { to, f, .. } => {
                                recs.push(Rec::ProbeProtected { to: w(to), f });
                                cur = to;
                            }
                            PMove::Probe {
                                to, over, back: true, ..
                            } => {
                                let d = [to[0] - from[0], to[1] - from[1], to[2] - from[2]];
                                let moving: Vec<usize> = (0..3).filter(|&k| d[k] != 0.0).collect();
                                let [k] = moving[..] else {
                                    refused.get_or_insert(format!(
                                        "{}: a probe move not along X, Y or Z cannot be a single-surface measure on {post}",
                                        op.name
                                    ));
                                    continue;
                                };
                                let sgn = d[k].signum();
                                // the surface's coordinate along the axis: the tip on a Z
                                // surface, the ball's side on an X or Y one
                                let surf = if k == 2 { to[2] } else { to[k] + sgn * r };
                                recs.push(Rec::ProbeSurface {
                                    axis: k as u8,
                                    at: surf - o[k],
                                    q: over,
                                    wcs: set,
                                });
                            }
                            _ => {
                                refused.get_or_insert(format!(
                                    "{}: only rapids, feed moves and probe moves that back off are written with the probing macros",
                                    op.name
                                ));
                            }
                        }
                    }
                    // out to the clear height, a move of this path (checked), before Z home
                    if cur[2] < clear {
                        cur = [cur[0], cur[1], clear];
                        recs.push(Rec::Rapid(w(cur)));
                    }
                    recs.push(Rec::ProbeOn(false));
                    recs.push(Rec::Home);
                    last = Some((op.setup, cur));
                    spans.push((oi, pi, start, recs.len()));
                    continue;
                }
                // a hop (forge_cam::hop) is posted with a comment before it naming its blocks,
                // `(HOP n)`, so a reader (and the certificate's reading of the text) can tell them
                // from cuts
                let is_hop = |m: &PMove| {
                    matches!(
                        m,
                        PMove::Line {
                            phase: Phase::Hop,
                            ..
                        }
                    )
                };
                // cutter radius compensation (`comp: "wear"`): on before each loop's lead-in line
                // (the first feed in XY after its plunge), off before its lead-out's last line
                // (forge-post's rule: comp switches only before a straight feed in XY)
                let mut comp_on = false;
                let comp = op.comp.map(|(side, _)| (side, self.tools[p.tool].t));
                for (mi, m) in p.moves.iter().enumerate() {
                    if let Some((side, dnum)) = comp {
                        let cut_line = matches!(
                            m,
                            PMove::Line {
                                phase: Phase::Cut,
                                ..
                            }
                        );
                        let after_plunge = mi > 0
                            && matches!(
                                p.moves[mi - 1],
                                PMove::Line {
                                    phase: Phase::Plunge,
                                    ..
                                }
                            );
                        let loop_ends = matches!(
                            p.moves.get(mi + 1),
                            None | Some(PMove::Rapid { .. })
                                | Some(PMove::Line {
                                    phase: Phase::Link,
                                    ..
                                })
                        );
                        if cut_line && after_plunge && !comp_on {
                            recs.push(Rec::Comp(Some((side, dnum))));
                            comp_on = true;
                        } else if cut_line && loop_ends && comp_on {
                            recs.push(Rec::Comp(None));
                            comp_on = false;
                        } else if comp_on && !matches!(m, PMove::Line { .. } | PMove::Arc { .. }) {
                            refused.get_or_insert(format!(
                                "{}: cutter compensation is on through a move that is not a feed (comp: \"wear\" needs each loop entered and left by its leads' lines)",
                                op.name
                            ));
                        }
                    }
                    if is_hop(m) && (mi == 0 || !is_hop(&p.moves[mi - 1])) {
                        let n = p.moves[mi..].iter().take_while(|m| is_hop(m)).count();
                        recs.push(Rec::Comment(format!("HOP {n}")));
                    }
                    let from = cur;
                    cur = match *m {
                        PMove::Rapid { to }
                        | PMove::Line { to, .. }
                        | PMove::Arc { to, .. }
                        | PMove::Probe { to, .. } => to,
                        PMove::Cycle { holes, clear, .. } => [holes[0], holes[1], clear],
                    };
                    if let PMove::Probe {
                        to,
                        f,
                        over,
                        back: true,
                        ..
                    } = *m
                    {
                        recs.push(Rec::Probe {
                            to: w(probe_end(from, to, over)),
                            f,
                        });
                        // the back-off: an absolute move to where the search started
                        recs.push(Rec::Line(w(from), f));
                        cur = from;
                        continue;
                    }
                    let rec = match *m {
                        // the control searches as far as the overtravel past the contact
                        PMove::Probe { to, f, over, .. } => Rec::Probe {
                            to: w(probe_end(from, to, over)),
                            f,
                        },
                        PMove::Rapid { to } => {
                            let legs = rapid_legs(from, to, zs);
                            let (last, before) = legs.split_last().expect("a rapid has an end");
                            for l in before {
                                recs.push(Rec::Rapid(w(*l)));
                            }
                            Rec::Rapid(w(*last))
                        }
                        PMove::Line { to, f, .. } => Rec::Line(w(to), f),
                        PMove::Arc { to, c, cw, f } => Rec::Arc {
                            to: w(to),
                            c: [c[0] - o[0], c[1] - o[1]],
                            cw,
                            f,
                        },
                        PMove::Cycle {
                            kind,
                            holes,
                            z,
                            r,
                            clear,
                            q,
                            dwell,
                            f,
                        } => {
                            // the control traverses between holes at the cycle's clear height
                            // in its own axis order: above everything, or not posted
                            if clear.partial_cmp(&zs).is_none_or(|o| o.is_lt()) {
                                low_cycle.get_or_insert(format!(
                                    "op `{}`: its cycle traverses between holes at z = {}, below what a tool must miss (z = {}): SetArg retract: higher (a dog-leg traverse there is not checked)",
                                    op.name,
                                    mm(clear),
                                    mm(zs)
                                ));
                            }
                            Rec::Cycle {
                                kind,
                                holes: vec![[holes[0] - o[0], holes[1] - o[1]]],
                                z: z - o[2],
                                r: r - o[2],
                                clear: clear - o[2],
                                q,
                                dwell,
                                f,
                            }
                        }
                    };
                    recs.push(rec);
                }
                // where this path leaves the tool (the part's frame)
                let mut at = p.start;
                for m in &p.moves {
                    match *m {
                        PMove::Rapid { to } | PMove::Line { to, .. } | PMove::Arc { to, .. } => at = to,
                        PMove::Probe { to, back, .. } => {
                            if !back {
                                at = to
                            }
                        }
                        PMove::Cycle { holes, clear, .. } => at = [holes[0], holes[1], clear],
                    }
                }
                // every path ends at or above the clear height, the way up a move of this path
                // (checked): the next path, or a tool change's Z home, starts from above
                if at[2] < clear {
                    at = [at[0], at[1], clear];
                    recs.push(Rec::Rapid(w(at)));
                }
                last = Some((op.setup, at));
                spans.push((oi, pi, start, recs.len()));
            }
        }
        for &oi in &op_ids {
            let op = &mut self.ops[oi];
            (
                op.moves,
                op.pairs,
                op.cells,
                op.length_cut,
                op.length_rapid,
                op.time_s,
            ) = (0, 0, 0, 0.0, 0.0, 0.0);
            op.deepest = f64::INFINITY;
            op.posted.clear();
        }
        if let Some(e) = refused {
            po.error = Some(e);
            return po;
        }
        recs.push(Rec::SpindleStop);
        recs.push(Rec::Coolant(forge_post::Coolant::Off));
        if post != "grbl" {
            recs.push(Rec::Home);
        }
        // a dialect that states no coolant code (SINUMERIK's are the machine maker's M codes):
        // no coolant record is written; one the program asks for is refused, with the fix
        if d.template("coolant_off").is_empty()
            && let Some(c) = recs.iter().find_map(|r| match r {
                Rec::Coolant(c) if *c != forge_post::Coolant::Off => Some(*c),
                _ => None,
            })
        {
            po.code = Some("NoCoolant".into());
            po.error = Some(format!(
                "The `{post}` post writes no coolant code (its control's coolant M codes are the machine maker's), and the program asks for {c:?} coolant: SetArg coolant: \"off\" on the program (and switch the coolant at the machine), or post on a dialect that writes it"
            ));
            return po;
        }
        let drop_coolant = d.template("coolant_off").is_empty();
        // a dialect that turns the program into the indexed setup's frame (SINUMERIK TRAORI and
        // AROT): the frame on before the first move after each index, tool change or home
        // retract, and off before each home retract (neither a retract nor a tool change is
        // read under TRAORI); the spans moved to match
        let frames = !d.template("frame_rot").is_empty() && !index_recs.is_empty();
        if frames || drop_coolant {
            let mut out: Vec<Rec> = Vec::with_capacity(recs.len() + 8);
            // where each old record went
            let mut at: Vec<usize> = Vec::with_capacity(recs.len() + 1);
            let mut cur: Option<&IndexIn> = None;
            let mut on = false;
            let mut want = false;
            for (i, r) in recs.iter().enumerate() {
                if let Some((_, su)) = index_recs.iter().find(|(k, _)| *k == i) {
                    cur = self.setups[*su].index.as_ref();
                    want = true;
                }
                let motion = matches!(
                    r,
                    Rec::Rapid(_) | Rec::Line(..) | Rec::Arc { .. } | Rec::Cycle { .. } | Rec::Probe { .. }
                );
                if drop_coolant && matches!(r, Rec::Coolant(_)) {
                    at.push(out.len());
                    continue;
                }
                match r {
                    _ if !frames => {}
                    Rec::Home if on => {
                        out.push(Rec::Frame(None));
                        on = false;
                        want = true;
                    }
                    Rec::ToolChange { .. } => want = true,
                    _ if motion && want && !on => {
                        if let Some(ix) = cur {
                            match &ix.arot {
                                Ok(v) => out.push(Rec::Frame(Some(v.clone()))),
                                Err(e) => {
                                    po.code = Some("NoFrames".into());
                                    po.error = Some(format!(
                                        "The `{post}` post turns the program into the setup's frame (TRAORI, AROT), and it cannot here: {e}. Post it on `linuxcnc` (the rotary words alone)"
                                    ));
                                    return po;
                                }
                            }
                            on = true;
                        }
                        want = false;
                    }
                    _ => {}
                }
                at.push(out.len());
                out.push(r.clone());
            }
            at.push(out.len());
            // a span's records stay its own: its end before whatever was put before the next
            for sp in spans.iter_mut() {
                let (a, b) = (sp.2, sp.3);
                let end = if b < recs.len() { at[b] } else { out.len() };
                // (a frame-off put before record b belongs before it, outside the span)
                let end = if b < recs.len() && matches!(out.get(end.wrapping_sub(1)), Some(Rec::Frame(None)))
                {
                    end - 1
                } else {
                    end
                };
                *sp = (sp.0, sp.1, at[a], end.max(at[a]));
            }
            recs = out;
        }
        let program = forge_post::Program {
            number,
            title: name.into(),
            recs,
        };
        // the quantised program, and where each of the program's records went in it
        let (q, rec_map) = match forge_post::quantize_mapped(&program, &d) {
            Ok(x) => x,
            Err(e) => {
                let (c, w) = post_words(&e, post);
                po.code = Some(c.into());
                po.error = Some(w);
                return po;
            }
        };
        // from an earlier run when the program and the dialect are the same (memo.rs): the
        // round trip prints, reads back and compares, a function of these alone; the key is
        // the quantised program (integers) and the dialect, each in full
        let rt = {
            let _sp = prof::span(|| format!("roundtrip\tprogram\t{name}"));
            ROUND_TRIPS.get_or(format!("round_trip/2 {:?}", (&q, &d)), || {
                forge_post::round_trip(&q, &d)
            })
        };
        match rt {
            Ok((txt, _)) => {
                po.round_trip = true;
                // the single-surface measure's S writes a surface probe's work offset
                if macros {
                    for &oi in &op_ids {
                        if let Some(pr) = self.ops[oi].probe.as_mut()
                            && pr.kind == "surface"
                            && pr.wcs.is_some()
                        {
                            pr.sets_wcs = true;
                        }
                    }
                }
                po.lines = txt.lines().count();
                // each path's lines, from its first motion record to its last: its records
                // through quantize's map (a record written as nothing maps to the next), then the
                // printer's (the same text, `print` being `print_mapped`'s)
                if let Ok((mapped, starts)) = forge_post::print_mapped(&q, &d) {
                    debug_assert_eq!(mapped, txt);
                    use forge_post::QRec;
                    let motion = |i: &usize| {
                        matches!(
                            q.recs[*i],
                            QRec::Rapid(_)
                                | QRec::Line(..)
                                | QRec::Arc { .. }
                                | QRec::Cycle { .. }
                                | QRec::Probe(..)
                        )
                    };
                    po.path_lines = spans
                        .iter()
                        .filter_map(|&(oi, _, s, e)| {
                            let (s, e) = (rec_map[s], rec_map[e]);
                            let first = (s..e).find(motion)?;
                            let last = (s..e).rev().find(motion)?;
                            Some((oi, starts[first], starts[last + 1] - 1))
                        })
                        .collect();
                }
                po.text = Some(txt);
            }
            Err(e) => {
                po.code = Some("RoundTrip".into());
                po.error = Some(match &po.post_file {
                    // the user's own post: its templates write a text that reads back otherwise
                    Some((f, _)) => format!(
                        "The posted text does not read back as the path it was made from ({e}): your post {f} writes codes that mean something else; `forgecad post check {f}` shows where."
                    ),
                    None => format!(
                        "The posted text does not read back as the path it was made from ({e}): a fault in the `{post}` post, not in the document; please report it."
                    ),
                });
                return po;
            }
        }
        // the text read back runs each op in its setup's work offset, and stops before each
        // setup but the first (the round trip has made the text these records)
        if let Err(e) = setup_records(
            &q.recs,
            &spans,
            |oi| {
                let s = &self.setups[self.ops[oi].setup];
                let want = s.index.as_ref().map(|ix| {
                    ix.joints
                        .iter()
                        .map(|(n, v)| {
                            let cyc = crate::machines::record(&s.machine)
                                .and_then(|m| m.joint_index(n).map(|j| m.joints[j].cyclic))
                                .unwrap_or(false);
                            (
                                n.chars().next().unwrap_or('?'),
                                forge_post::quant(*v, d.decimals).unwrap_or(i64::MIN),
                                cyc,
                            )
                        })
                        .collect()
                });
                (self.ops[oi].setup, s.wcs, want)
            },
            forge_post::quant(360.0, d.decimals).unwrap_or(360),
        ) {
            po.code = Some("SetupSequence".into());
            po.error = Some(format!(
                "The posted text does not run its setups apart ({e}): a fault in the `{post}` post, not in the document; please report it."
            ));
            po.text = None;
            po.lines = 0;
            po.round_trip = false;
            return po;
        }
        // certify what the text means: each op's records, quantised, as motion, back in the
        // part's frame
        // one text unit in mm, exactly num / den: 10^-k mm, or 25.4 · 10^-k mm in inches (a
        // length or feed q is then q · num / den mm, one rounding; for mm the division by 10^k
        // it always was, bit for bit)
        let (un, ud) = q.mm_per_unit();
        let (fun, fud) = forge_post::QProgram {
            number: 0,
            title: String::new(),
            recs: vec![],
            decimals: d.feed_decimals,
            feed_decimals: d.feed_decimals,
            inch: q.inch,
        }
        .mm_per_unit();
        let (un, ud, fun, fud) = (un as f64, ud as f64, fun as f64, fud as f64);
        let scale = |x: i64| x as f64 * un / ud;
        let fscale = |x: i64| x as f64 * fun / fud;
        let to_units = |x: f64| x * ud / un;
        // each path read back and certified on its own (a function of the program's records
        // and the op, reading `self` only), on up to the threads there are; taken into the ops
        // after, in the paths' order, as before (the memos' state carried to the threads)
        let mc = memo::context();
        let done: Vec<_> = forge_math::par::map(spans.len(), |k| {
            mc.enter(|| {
                let (oi, pi, a, b) = spans[k];
                let s = &self.setups[self.ops[oi].setup];
                let o = s.origin;
                let sub = forge_post::QProgram {
                    number: 0,
                    title: String::new(),
                    recs: q.recs[a..b].to_vec(),
                    decimals: d.decimals,
                    feed_decimals: d.feed_decimals,
                    inch: q.inch,
                };
                // the control's peck retract and chip-break lift: the posted program does not fix
                // them; the path is certified so that any value in [0, the depth already drilled]
                // gives the same verdicts (CYCLE_PARAMS: tests/peck.rs)
                let ms =
                    forge_post::motions_with(&sub, *CYCLE_PARAMS.lock().unwrap_or_else(|e| e.into_inner()));
                // the hops, as the text names them (`(HOP n)` before n feed blocks), each checked
                // against the plan: a label on a block that is not a planned hop's end is refused
                // (hop_label), never trusted
                let planned_hops: Vec<[f64; 3]> = self.ops[oi].paths[pi]
                    .moves
                    .iter()
                    .filter_map(|m| match *m {
                        PMove::Line {
                            to,
                            phase: Phase::Hop,
                            ..
                        } => Some([
                            to_units(to[0] - o[0]),
                            to_units(to[1] - o[1]),
                            to_units(to[2] - o[2]),
                        ]),
                        _ => None,
                    })
                    .collect();
                let (hop_at, hop_bad) = match hop_labels(&sub.recs, ms.len(), &planned_hops) {
                    Ok(v) => (v, None),
                    Err(k) => (vec![false; ms.len()], Some(k)),
                };
                // G5's runtime half: what the text commands the spindle and the feed, as read back
                let runtime = self.runtime_limits(oi, &ms, d.feed_decimals, q.inch);
                let back = |p: [i64; 3]| [scale(p[0]) + o[0], scale(p[1]) + o[1], scale(p[2]) + o[2]];
                let path = &self.ops[oi].paths[pi];
                // the planned probe moves' overtravel and window, in order (the text carries only
                // the end of the search)
                let mut planned_probes = path.moves.iter().filter_map(|m| match *m {
                    PMove::Probe { over, entry, .. } => Some((over, entry)),
                    _ => None,
                });
                let mut moves = vec![];
                // the probe's ball radius (a single-surface measure names the surface, not the tip)
                let ball_r = 0.5 * self.tools[path.tool].tool.dc;
                // where the last probe move started (a feed straight back there is its back-off)
                let mut probe_from: Option<[f64; 3]> = None;
                let mut start: Option<[f64; 3]> = None;
                let (mut lc, mut lr, mut time) = (0.0, 0.0, 0.0);
                let mut column: Option<([f64; 2], f64, f64)> = None;
                let mut at = [0.0; 3];
                for (mk, m) in ms.iter().enumerate() {
                    let (to, ph, f) = match m {
                        forge_post::Motion::Rapid(p) => (back(*p), Phase::Rapid, 0.0),
                        forge_post::Motion::Feed(p, f) => {
                            let to = back(*p);
                            // a probe move's back-off: straight back to where its search started
                            if let (Some(from), Some(PMove::Probe { back: b @ false, .. })) =
                                (probe_from, moves.last_mut())
                                && from == to
                            {
                                *b = true;
                                let l = ((to[0] - at[0]).ipow(2)
                                    + (to[1] - at[1]).ipow(2)
                                    + (to[2] - at[2]).ipow(2))
                                .sqrt();
                                let fa = fscale(*f);
                                lc += l;
                                time += if fa > 0.0 { l / fa * 60.0 } else { 0.0 };
                                probe_from = None;
                                at = to;
                                continue;
                            }
                            (to, if hop_at[mk] { Phase::Hop } else { Phase::Cut }, fscale(*f))
                        }
                        forge_post::Motion::Arc { to, c, cw, f, full } => {
                            let t = back(*to);
                            if start.is_none() {
                                start = Some(t);
                            }
                            let cc = [scale(c[0]) + o[0], scale(c[1]) + o[1]];
                            let r = ((at[0] - cc[0]).ipow(2) + (at[1] - cc[1]).ipow(2)).sqrt();
                            // its length: the turn it sweeps (as the control reads it: a whole turn
                            // when `full`), with the height it climbs; its time at its feed
                            let tau = std::f64::consts::TAU;
                            let a0 = forge_math::dmath::atan2(at[1] - cc[1], at[0] - cc[0]);
                            let a1 = forge_math::dmath::atan2(t[1] - cc[1], t[0] - cc[0]);
                            let mut sweep = if *cw { a0 - a1 } else { a1 - a0 };
                            while sweep < 0.0 {
                                sweep += tau;
                            }
                            while sweep >= tau {
                                sweep -= tau;
                            }
                            if *full {
                                sweep = tau;
                            }
                            let l = ((r * sweep).ipow(2) + (t[2] - at[2]).ipow(2)).sqrt();
                            lc += l;
                            let fa = fscale(*f);
                            time += if fa > 0.0 { l / fa * 60.0 } else { 0.0 };
                            moves.push(PMove::Arc {
                                to: t,
                                c: [scale(c[0]) + o[0], scale(c[1]) + o[1]],
                                cw: *cw,
                                f: fscale(*f),
                            });
                            at = t;
                            column = None;
                            continue;
                        }
                        // the probing macros: the switch moves Z a little (not modelled here: the
                        // next protected move names every axis), a protected move is a feed move, a
                        // single-surface measure is a probe move that returns to its start
                        forge_post::Motion::ProbeOn(_) => continue,
                        forge_post::Motion::ProbeProtected(p, f) => (back(*p), Phase::Link, fscale(*f)),
                        forge_post::Motion::ProbeSurface { axis, at: sv, q, .. } => {
                            let k = *axis as usize;
                            let surf = scale(*sv) + o[k];
                            let sgn = if surf >= at[k] { 1.0 } else { -1.0 };
                            let mut to = at;
                            to[k] = if k == 2 { surf } else { surf - sgn * ball_r };
                            let over = scale(*q);
                            let (_, entry) = planned_probes.next().unwrap_or((0.0, 0.0));
                            let l = (to[k] - at[k]).abs() + over;
                            lc += 2.0 * l;
                            moves.push(PMove::Probe {
                                to,
                                f: 0.0,
                                over,
                                entry,
                                back: true,
                            });
                            column = None;
                            continue;
                        }
                        forge_post::Motion::Probe(p, f) => {
                            let end = back(*p);
                            // (a probe move the op did not plan has no window: the ball may touch
                            // nothing on it)
                            let (over, entry) = planned_probes.next().unwrap_or((0.0, 0.0));
                            let d = [end[0] - at[0], end[1] - at[1], end[2] - at[2]];
                            let l = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
                            let to = if l > over {
                                [
                                    end[0] - over * d[0] / l,
                                    end[1] - over * d[1] / l,
                                    end[2] - over * d[2] / l,
                                ]
                            } else {
                                at
                            };
                            // the search's time is at most its whole length at its feed
                            let fa = fscale(*f);
                            lc += l;
                            time += if fa > 0.0 { l / fa * 60.0 } else { 0.0 };
                            moves.push(PMove::Probe {
                                to,
                                f: fa,
                                over,
                                entry,
                                back: false,
                            });
                            probe_from = Some(at);
                            at = to;
                            column = None;
                            continue;
                        }
                        _ => continue,
                    };
                    if start.is_none() {
                        start = Some(to);
                        at = to;
                        continue;
                    }
                    let l =
                        ((to[0] - at[0]).ipow(2) + (to[1] - at[1]).ipow(2) + (to[2] - at[2]).ipow(2)).sqrt();
                    if ph == Phase::Rapid {
                        lr += l;
                        time += l / 10_000.0 * 60.0;
                    } else {
                        lc += l;
                        time += if f > 0.0 { l / f * 60.0 } else { 0.0 };
                    }
                    // a feed move straight down is a plunge; a rapid straight back up its column, from
                    // where a plunge ended, retraces positions already checked: a link
                    let ph = if matches!(ph, Phase::Cut | Phase::Hop)
                        && to[0] == at[0]
                        && to[1] == at[1]
                        && to[2] < at[2]
                    {
                        Phase::Plunge
                    } else {
                        ph
                    };
                    let ph = if ph == Phase::Rapid
                        && to[0] == at[0]
                        && to[1] == at[1]
                        && to[2] > at[2]
                        && matches!(
                            moves.last(),
                            Some(PMove::Line {
                                phase: Phase::Plunge,
                                ..
                            })
                        ) {
                        Phase::Link
                    } else {
                        ph
                    };
                    // a rapid straight down within the span of this column the tool has already
                    // been through at this xy (a peck cycle's re-entry): it passes only where it has
                    // been, each such place checked already (by a rapid's stricter limits, or swept
                    // by the cutter), so it is a link, checked as the feed there is (the same limits).
                    // So the verdicts are the same for any peck retract or chip-break lift in [0, the
                    // depth drilled]
                    let ph = if ph == Phase::Rapid
                        && to[0] == at[0]
                        && to[1] == at[1]
                        && to[2] < at[2]
                        && column.is_some_and(|(xy, low, high)| {
                            xy == [to[0], to[1]] && to[2] >= low && at[2] <= high
                        }) {
                        Phase::Link
                    } else {
                        ph
                    };
                    // the span of the column through the current xy the tool has passed (reset when
                    // the xy changes: the move arriving there gives its end only)
                    column = if to[0] == at[0] && to[1] == at[1] {
                        match column {
                            Some((xy, l, h)) if xy == [to[0], to[1]] => {
                                Some((xy, l.min(to[2]).min(at[2]), h.max(to[2]).max(at[2])))
                            }
                            _ => Some(([to[0], to[1]], to[2].min(at[2]), to[2].max(at[2]))),
                        }
                    } else {
                        Some(([to[0], to[1]], to[2], to[2]))
                    };
                    moves.push(if ph == Phase::Rapid {
                        PMove::Rapid { to }
                    } else {
                        PMove::Line { to, f, phase: ph }
                    });
                    at = to;
                }
                let posted = OpPath {
                    tool: path.tool,
                    start: start.unwrap_or(path.start),
                    moves,
                    rpm: path.rpm,
                    coolant: path.coolant,
                };
                // the lowest tip: moves are lines, arcs and helices, their heights linear between
                // their ends, so the least end is the least height (cycles are read back as lines)
                let mut low = posted.start[2];
                for m in &posted.moves {
                    if let PMove::Rapid { to } | PMove::Line { to, .. } | PMove::Arc { to, .. } = *m {
                        low = low.min(to[2]);
                    }
                }
                let mut sum = {
                    let _sp = prof::span(|| format!("certify\t{}\t{}", self.ops[oi].kind, self.ops[oi].name));
                    self.certify_posted(oi, &posted, FULL_STOCK.load(std::sync::atomic::Ordering::Relaxed))
                };
                // G5: every position the posted path reaches, as the machine's joints see it
                let axis = {
                    let _sp = prof::span(|| format!("axis\t{}\t{}", self.ops[oi].kind, self.ops[oi].name));
                    self.axis_limits(oi, &posted)
                };
                if let Some(c) = axis {
                    sum.clear = false;
                    sum.checks.insert(0, c);
                }
                if let Some(c) = runtime {
                    sum.clear = false;
                    sum.checks.insert(0, c);
                }
                if let Some(k) = hop_bad {
                    sum.clear = false;
                    sum.checks.insert(
                        0,
                        ops::CheckOut {
                            rule: "hop_label",
                            verdict: "fail",
                            value: k as f64,
                            limit: 0.0,
                            at: [f64::NAN; 3],
                            tool_part: "cutter",
                            other: format!("motion {k}: a (HOP n) block that is not a planned hop"),
                            phase: "hop",
                            move_index: 0,
                            path: 0,
                        },
                    );
                }
                // every check names this path (a hole plan posts one per tool)
                for c in &mut sum.checks {
                    c.path = pi;
                }
                // the lowest the tool's tip goes in a move that met the fixture
                let ends: Vec<[f64; 3]> = std::iter::once(posted.start)
                    .chain(posted.moves.iter().scan(posted.start, |at, m| {
                        match *m {
                            PMove::Rapid { to } | PMove::Line { to, .. } | PMove::Arc { to, .. } => *at = to,
                            PMove::Probe { to, back, .. } => {
                                if !back {
                                    *at = to
                                }
                            }
                            PMove::Cycle { .. } => {}
                        }
                        Some(*at)
                    }))
                    .collect();
                let low_fix = sum
                    .checks
                    .iter()
                    .filter(|c| c.rule == "fixture_collision")
                    .filter_map(|c| Some(ends.get(c.move_index)?[2].min(ends.get(c.move_index + 1)?[2])))
                    .fold(f64::INFINITY, f64::min);
                (oi, pi, posted, low, sum, lc, lr, time, low_fix)
            })
        });
        for (oi, pi, posted, low, sum, lc, lr, time, low_fix) in done {
            let s = &self.setups[self.ops[oi].setup];
            let op = &mut self.ops[oi];
            if op.posted.len() <= pi {
                op.posted.resize(pi + 1, posted.clone());
            }
            op.posted[pi] = posted.clone();
            op.deepest = op.deepest.min(low);
            op.moves += posted.moves.len();
            op.pairs += sum.pairs;
            op.cells += sum.cells;
            op.least = op.least.min(sum.least);
            op.length_cut += lc;
            op.length_rapid += lr;
            op.time_s += time;
            op.checks.extend(sum.checks);
            if !sum.clear && op.status == "built" {
                op.status = "refused";
                let c = &op.checks[0];
                op.code = Some(c.rule.to_string());
                op.refusal = Some(check_words(c));
                op.fix = Some(match c.rule {
                    "machine_limit" => "a tool or feeds the machine can run (its spindle range and feed limit are in the machine's record), or another machine".into(),
                    "axis_limit" => "SetArg at: a work offset that keeps the program within travel, or the part placed elsewhere on the table (or a shorter tool for Z)".into(),
                    "fixture_collision" if s.fixture.is_none() => format!(
                        "the cut reaches the stock's bottom (z = {} mm) with no workholding modelled: declare it (SetArg fixture: a vise with its parallels) so the cut is checked against it, or leave stock under the part (SetArg stock: box(.., below: 0.5)), or cut no lower than the stock's bottom",
                        mm(s.stock.min[2])
                    ),
                    "fixture_collision" => {
                        let f = s.fixture.as_ref().expect("a fixture check has a fixture");
                        let seat = s.stock.min[2];
                        let clamp = f.jaw_top - seat;
                        let fit = low_fix - f.clearance - seat;
                        if low_fix.is_finite() && low_fix < f.jaw_top + f.clearance && fit > 0.0 {
                            format!(
                                "SetArg clamp: grip at most {fit:.2} mm (now {clamp:.2}): raise the stock in the vise; or leave below z = {:.2} to a second setup; or SetArg leave",
                                f.jaw_top + f.clearance
                            )
                        } else {
                            format!(
                                "the cut reaches the jaws (top z = {:.2}): split the setup (machine this in a second setup, the part turned over), or SetArg clear: a higher clearance height for the rapids",
                                f.jaw_top
                            )
                        }
                    }
                    "holder_collision" if c.other.starts_with("stock") => {
                        // the shank meets stock beside the cut (the holder cannot: the stock's
                        // top is under it here): the flutes do not reach over what is left
                        let t = op.tool.and_then(|t| self.tools.get(t));
                        match t {
                            Some(t) if s.stock.max[2] < c.at[2].min(s.stock.min[2]) + t.stickout => format!(
                                "the shank, above the tool's {:.1} mm of flutes, meets stock left beside the cut (on a wall taller than the flutes, what the roughing left there). SetArg tool: a tool with longer flutes; or clear that stock first (rough with less leave on the walls, or a rest roughing pass); or SetArg area: keep this op off the walls taller than the flutes",
                                t.tool.lcf
                            ),
                            _ => "SetArg tool: a tool whose flutes reach the depth (lcf above the stock top), or clear the stock above first".into(),
                        }
                    }
                    "holder_collision" => "SetArg stickout: a longer stick-out, or a smaller holder".into(),
                    "rapid_clear" => "SetArg clear: a higher clearance height".into(),
                    "bad_limit" => match c.other.as_str() {
                        "tolerance" => "SetArg tol: 0.01 (the setup's), a length of at least 0 mm".into(),
                        "fixture clearance" => "SetArg clearance: 1 (the fixture's), a length over 0 mm".into(),
                        _ => "SetArg clearance: 0.1 (the setup's), a length over 0 mm".into(),
                    },
                    _ => "SetArg leave: leave stock, or choose a smaller tool".into(),
                });
            }
        }
        let refused: Vec<&str> = self
            .ops
            .iter()
            .filter(|o| setups.contains(&o.setup) && o.status != "built")
            .map(|o| o.name.as_str())
            .collect();
        if refused.is_empty() {
            // the moves between paths (and a cycle's between holes) are clear in any axis
            // order only above everything: refused, with the fix, where they are not
            let low = self
                .clear_heights(&po.ops)
                .and_then(|()| low_cycle.map_or(Ok(()), |e| Err(("LowClear", e))));
            if let Err((c, e)) = low {
                po.code = Some(c.into());
                po.error = Some(e);
                po.text = None;
            }
        }
        if !refused.is_empty() {
            po.code = Some("NotReleased".into());
            po.error = Some(format!(
                "Program `{name}` is not released: {} refused ({}).",
                if refused.len() == 1 {
                    "an operation was"
                } else {
                    "operations were"
                },
                refused
                    .iter()
                    .map(|n| format!("`{n}`"))
                    .collect::<Vec<_>>()
                    .join(", ")
            ));
            po.text = None;
        }
        po
    }

    /// Whether a program's setups are all placed (`at:`), so G5 checked its positions.
    fn placed(&self, p: &ProgramOut) -> bool {
        p.setups.iter().all(|&i| self.setups[i].at.is_some())
    }

    /// "full": every check proven, G5 on every position, G4's leftover computed; "except G5":
    /// released, but a posted setup is not placed, so G5 checked spans only; "full except G4
    /// (leftover not computed)" / "except G4 and G5 (..)": released, but the leftover could not
    /// be computed (a part outside the 2.5D section, as 3-axis surfacing's), so G4 is not
    /// claimed; "refused": not released.
    pub fn certification(&self) -> &'static str {
        let placed = self.programs.iter().all(|p| self.placed(p));
        if !self.ok {
            "refused"
        } else if self.leftover_done {
            if placed { "full" } else { "except G5" }
        } else if placed {
            "full except G4 (leftover not computed)"
        } else {
            "except G4 and G5 (leftover not computed; no `at:`)"
        }
    }

    /// The reply, `forgecad.cam/1`.
    pub fn json(&self) -> Json {
        let n = |x: f64| Json::Num(x);
        let v3 = |p: [f64; 3]| Json::Arr(vec![n(p[0]), n(p[1]), n(p[2])]);
        let setups = self
            .setups
            .iter()
            .map(|s| {
                Json::obj(vec![
                    ("name", Json::Str(s.name.clone())),
                    ("part", Json::Str(self.parts[s.part].file.clone())),
                    ("machine", Json::Str(s.machine.clone())),
                    (
                        "wcs",
                        Json::obj(vec![
                            ("origin", v3(s.origin)),
                            ("axes", Json::Str("part".into())),
                            ("offset", n(s.wcs as f64)),
                        ]),
                    ),
                    (
                        "stock",
                        Json::obj(vec![
                            ("kind", Json::Str(s.stock_kind.into())),
                            ("min", v3(s.stock.min)),
                            ("max", v3(s.stock.max)),
                        ]),
                    ),
                    ("tol", n(s.tol)),
                    ("clearance", n(s.clearance)),
                    ("at", s.at.map(v3).unwrap_or(Json::Null)),
                    (
                        "fixture",
                        match &s.fixture {
                            None => Json::Null,
                            Some(f) => Json::obj(vec![
                                ("kind", Json::Str("vise".into())),
                                ("name", Json::Str(f.name.clone())),
                                ("across", Json::Str(if f.axis == 0 { "x" } else { "y" }.into())),
                                ("jaw_top", n(f.jaw_top)),
                                ("clamp", n(f.jaw_top - s.stock.min[2])),
                                ("clearance", n(f.clearance)),
                                (
                                    "pieces",
                                    Json::Arr(
                                        f.boxes()
                                            .into_iter()
                                            .map(|(k, lo, hi)| {
                                                Json::obj(vec![
                                                    ("name", Json::Str(k)),
                                                    ("min", v3(lo)),
                                                    ("max", v3(hi)),
                                                ])
                                            })
                                            .collect(),
                                    ),
                                ),
                            ]),
                        },
                    ),
                    (
                        "heights",
                        Json::obj(vec![
                            ("clear", n(s.heights.clear)),
                            ("retract", n(s.heights.retract)),
                        ]),
                    ),
                    (
                        "rotary",
                        match &s.index {
                            None => Json::Null,
                            Some(ix) => {
                                let js = |v: &[(String, f64)]| {
                                    Json::obj(v.iter().map(|(k, x)| (k.as_str(), n(*x))).collect())
                                };
                                Json::obj(vec![
                                    ("joints", js(&ix.joints)),
                                    ("words", Json::Str(rotary_words(&ix.joints))),
                                    (
                                        "alternatives",
                                        Json::Arr(ix.alternatives.iter().map(|a| js(a)).collect()),
                                    ),
                                    ("at", s.at.map_or(Json::Null, v3)),
                                    ("at_traori", v3(ix.at_traori)),
                                    (
                                        "frame",
                                        match &ix.arot {
                                            Ok(v) => Json::Str(
                                                v.iter()
                                                    .map(|(a, x)| format!("AROT {a}{}", mm(*x)))
                                                    .collect::<Vec<_>>()
                                                    .join("; "),
                                            ),
                                            Err(e) => Json::Str(format!("not posted: {e}")),
                                        },
                                    ),
                                    ("up", v3([ix.turn.m[2][0], ix.turn.m[2][1], ix.turn.m[2][2]])),
                                ])
                            }
                        },
                    ),
                ])
            })
            .collect();
        let ops = self
            .ops
            .iter()
            .map(|o| {
                let tool = o.tool.map(|i| {
                    let t = &self.tools[i];
                    Json::obj(vec![
                        ("id", Json::Str(t.tool.id.clone())),
                        ("T", n(t.t as f64)),
                        ("H", n(t.t as f64)),
                        ("type", Json::Str(t.tool.kind.name().into())),
                        ("d", n(t.tool.dc)),
                        ("holder", t.holder.clone().map(Json::Str).unwrap_or(Json::Null)),
                        ("stickout", n(t.stickout)),
                    ])
                });
                let feeds = o.feeds.map(|f| {
                    Json::obj(vec![
                        ("rpm", n(f.rpm)),
                        ("vc", n(f.vc)),
                        ("fz", n(f.fz)),
                        ("hex", n(f.hex)),
                        ("hm", n(f.hm)),
                        ("f", n(f.vf)),
                        ("power_kw", n(f.power)),
                        ("torque_nm", n(f.torque)),
                    ])
                });
                let feeds_speeds = o.resolved.as_ref().map(feeds_speeds_json);
                let drilling: Vec<Json> = o
                    .drilled
                    .iter()
                    .map(|(role, id, r)| drilling_json(role, id, r))
                    .collect();
                let checks: Vec<Json> = o
                    .checks
                    .iter()
                    .map(|c| {
                        Json::obj(vec![
                            ("rule", Json::Str(c.rule.into())),
                            ("verdict", Json::Str(c.verdict.into())),
                            ("certified", true.into()),
                            ("value", n(c.value)),
                            ("limit", n(c.limit)),
                            ("unit", Json::Str("mm".into())),
                            ("at", v3(c.at)),
                            ("tool_part", Json::Str(c.tool_part.into())),
                            ("other", Json::Str(c.other.clone())),
                            ("phase", Json::Str(c.phase.into())),
                            ("move", n(c.move_index as f64)),
                            ("path", n(c.path as f64)),
                        ])
                    })
                    .collect();
                let summary = Json::obj(vec![
                    ("rule", Json::Str("gouge, holder_collision, rapid_clear".into())),
                    (
                        "verdict",
                        Json::Str(if o.status == "built" { "pass" } else { "fail" }.into()),
                    ),
                    ("certified", true.into()),
                    ("pairs", n(o.pairs as f64)),
                    ("cells", n(o.cells as f64)),
                    (
                        "least_cutter_distance",
                        if o.least.is_finite() {
                            n(o.least)
                        } else {
                            Json::Null
                        },
                    ),
                    (
                        "against",
                        Json::Str(
                            "the path the posted text means (round trip), not the unrounded one".into(),
                        ),
                    ),
                ]);
                Json::obj(vec![
                    ("name", Json::Str(o.name.clone())),
                    ("kind", Json::Str(o.kind.into())),
                    ("setup", Json::Str(self.setups[o.setup].name.clone())),
                    ("status", Json::Str(o.status.into())),
                    (
                        "held",
                        o.held.as_ref().map_or(Json::Null, |h| Json::Str(h.clone())),
                    ),
                    ("tool", tool.unwrap_or(Json::Null)),
                    (
                        "plan",
                        Json::Arr(o.plan.iter().map(|s| Json::Str(s.clone())).collect()),
                    ),
                    (
                        "removals",
                        Json::Arr(o.removals.iter().map(|s| Json::Str(s.clone())).collect()),
                    ),
                    ("feeds", feeds.unwrap_or(Json::Null)),
                    ("feeds_speeds", feeds_speeds.unwrap_or(Json::Null)),
                    ("drilling", Json::Arr(drilling)),
                    (
                        "path",
                        Json::obj(vec![
                            ("moves", n(o.moves as f64)),
                            ("length_cut", n(o.length_cut)),
                            ("length_rapid", n(o.length_rapid)),
                            ("time_s", n(o.time_s)),
                        ]),
                    ),
                    ("certificate", summary),
                    ("checks", Json::Arr(checks)),
                    (
                        "leftover",
                        Json::obj(vec![(
                            "status",
                            Json::Str("not computed in this phase (G4 pending)".into()),
                        )]),
                    ),
                    ("refusal", o.refusal.clone().map(Json::Str).unwrap_or(Json::Null)),
                    ("code", o.code.clone().map(Json::Str).unwrap_or(Json::Null)),
                    (
                        "probe",
                        match &o.probe {
                            None => Json::Null,
                            Some(pr) => {
                                let v3 = |v: [f64; 3]| Json::Arr(v.iter().map(|x| n(*x)).collect());
                                let opt = |x: Option<f64>| x.map(n).unwrap_or(Json::Null);
                                Json::obj(vec![
                                    ("kind", Json::Str(pr.kind.clone())),
                                    ("measures", Json::Str(pr.measures.into())),
                                    (
                                        "points",
                                        Json::Arr(
                                            pr.points
                                                .iter()
                                                .map(|p| {
                                                    Json::obj(vec![("at", v3(p.at)), ("dir", v3(p.dir))])
                                                })
                                                .collect(),
                                        ),
                                    ),
                                    ("wcs", pr.wcs.map(|w| n(w as f64)).unwrap_or(Json::Null)),
                                    ("sets_wcs", Json::Bool(pr.sets_wcs)),
                                    ("nominal", opt(pr.nominal)),
                                    ("tol", opt(pr.tol)),
                                    ("over", n(pr.over)),
                                    ("entry", n(pr.entry)),
                                ])
                            }
                        },
                    ),
                ])
            })
            .collect();
        let blocking: Vec<Json> = self
            .ops
            .iter()
            .filter(|o| o.status != "built")
            .map(|o| {
                Json::obj(vec![
                    ("op", Json::Str(o.name.clone())),
                    ("why", Json::Str(o.refusal.clone().unwrap_or_default())),
                ])
            })
            .collect();
        let fixes: Vec<Json> = self
            .ops
            .iter()
            .filter_map(|o| {
                o.fix.as_ref().map(|f| {
                    Json::obj(vec![
                        ("op", Json::Str(o.name.clone())),
                        ("fix", Json::Str(f.clone())),
                    ])
                })
            })
            .collect();
        let suggestions: Vec<Json> = self
            .ops
            .iter()
            .filter(|o| o.code.as_deref() == Some("NeedTool"))
            .map(|o| {
                Json::obj(vec![
                    ("kind", Json::Str("NeedTool".into())),
                    ("op", Json::Str(o.name.clone())),
                    ("why", Json::Str(o.refusal.clone().unwrap())),
                ])
            })
            .collect();
        let programs = self
            .programs
            .iter()
            .map(|p| {
                Json::obj(vec![
                    ("name", Json::Str(p.name.clone())),
                    ("post", Json::Str(p.post.clone())),
                    ("lines", n(p.lines as f64)),
                    ("round_trip", p.round_trip.into()),
                    ("units", Json::Str(if p.inch { "inch" } else { "mm" }.into())),
                    (
                        "post_file",
                        p.post_file
                            .as_ref()
                            .map_or(Json::Null, |(f, _)| Json::Str(f.clone())),
                    ),
                    (
                        "certified",
                        Json::Str(
                            if p.error.is_some() {
                                "no"
                            } else if !self.leftover_done {
                                if self.placed(p) {
                                    "full except G4 (leftover not computed)"
                                } else {
                                    "except G4 and G5 (leftover not computed; no `at:`)"
                                }
                            } else if self.placed(p) {
                                "full"
                            } else {
                                "except G5 (unchecked: no `at:`)"
                            }
                            .into(),
                        ),
                    ),
                    ("error", p.error.clone().map(Json::Str).unwrap_or(Json::Null)),
                    ("code", p.code.clone().map(Json::Str).unwrap_or(Json::Null)),
                ])
            })
            .collect();
        Json::obj(vec![
            ("ok", self.ok.into()),
            ("certification", Json::Str(self.certification().into())),
            ("schema", Json::Str("forgecad.cam/1".into())),
            ("errors", Json::Arr(self.errors.iter().map(|e| Json::Str(e.clone())).collect())),
            (
                "error_codes",
                Json::Arr(
                    (0..self.errors.len())
                        .map(|i| match self.error_codes.iter().find(|(k, _)| *k == i) {
                            Some((_, c)) => Json::Str(c.clone()),
                            None => Json::Null,
                        })
                        .collect(),
                ),
            ),
            ("warnings", Json::Arr(self.warnings.iter().map(|e| Json::Str(e.clone())).collect())),
            ("setups", Json::Arr(setups)),
            ("ops", Json::Arr(ops)),
            ("blocking", Json::Arr(blocking)),
            ("fixes", Json::Arr(fixes)),
            (
                "machines",
                Json::Arr(
                    self.machines
                        .iter()
                        .map(|m| {
                            Json::obj(vec![
                                ("setup", Json::Str(m.setup.clone())),
                                ("machine", Json::Str(m.machine.clone())),
                                ("checked_against", Json::Str(m.against.clone())),
                                (
                                    "geometry",
                                    Json::Arr(
                                        m.geometry
                                            .iter()
                                            .map(|(b, g)| {
                                                Json::obj(vec![("body", Json::Str(b.clone())), ("on", Json::Str(g.clone()))])
                                            })
                                            .collect(),
                                    ),
                                ),
                                (
                                    "uncontained",
                                    Json::Arr(
                                        m.gaps
                                            .iter()
                                            .map(|(b, mm)| {
                                                Json::obj(vec![("body", Json::Str(b.clone())), ("mm", Json::Num(*mm))])
                                            })
                                            .collect(),
                                    ),
                                ),
                                ("words", Json::Str(m.words())),
                            ])
                        })
                        .collect(),
                ),
            ),
            ("suggestions", Json::Arr(suggestions)),
            ("programs", Json::Arr(programs)),
            (
                "leftover",
                Json::obj(vec![
                    ("computed", self.leftover_done.into()),
                    ("rule", Json::Str("G4: final stock ⊆ (part ⊕ B_{leave + tol}) ∪ these regions, by z band".into())),
                    (
                        "regions",
                        Json::Arr(
                            self.leftover
                                .iter()
                                .map(|l| {
                                    Json::obj(vec![
                                        ("setup", Json::Str(self.setups[l.setup].name.clone())),
                                        ("z", Json::Arr(vec![Json::Num(l.z0), Json::Num(l.z1)])),
                                        ("boxes", Json::Arr(l.boxes.iter().map(|b| Json::Arr(b.iter().map(|x| Json::Num(*x)).collect())).collect())),
                                        ("why", Json::Str(l.why.into())),
                                        ("r", l.r.map_or(Json::Null, Json::Num)),
                                        ("below", l.below.map_or(Json::Null, Json::Num)),
                                    ])
                                })
                                .collect(),
                        ),
                    ),
                ]),
            ),
            (
                "scope",
                Json::Str("Proven: the cutter, shank and holder clear the exact part (within tol for the cutter on cuts), rapids clear part and stock, and every body of the tool keeps the fixture's clearance from the fixture as modelled (a placed vise's boxes), on the posted path; every posted spindle speed and feed is within the machine's record (G5, runtime). Not claimed: cutting physics, the machine's fidelity, the true in-process stock beyond the proven-cleared voids.".into()),
            ),
        ])
    }

    /// The setup sheet, as HTML.
    pub fn sheet(&self) -> String {
        let esc = |s: &str| s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
        let mut h = String::from(
            "<!DOCTYPE html>\n<html><head><meta charset=\"utf-8\"><title>Setup sheet</title><style>body{font-family:sans-serif;margin:2em}table{border-collapse:collapse;margin:1em 0}td,th{border:1px solid #999;padding:4px 8px;text-align:left}th{background:#eee}.refused{color:#a00}</style></head><body>\n<h1>Setup sheet</h1>\n",
        );
        for s in &self.setups {
            h.push_str(&format!(
                "<h2>Setup {}</h2>\n<p>Part <b>{}</b> on <b>{}</b>. WCS G{} at ({:.3}, {:.3}, {:.3}) of the part's frame. Stock box {:.2} × {:.2} × {:.2} mm. Tolerance {} mm; clearance {} mm; clear height {:.2}, retract {:.2} (part frame).</p>\n",
                esc(&s.name),
                esc(&self.parts[s.part].file),
                esc(&s.machine),
                54 + s.wcs,
                s.origin[0],
                s.origin[1],
                s.origin[2],
                s.stock.max[0] - s.stock.min[0],
                s.stock.max[1] - s.stock.min[1],
                s.stock.max[2] - s.stock.min[2],
                s.tol,
                s.clearance,
                s.heights.clear,
                s.heights.retract
            ));
            if let Some(f) = &s.fixture {
                h.push_str(&format!(
                    "<p>Held in the vise <b>{}</b>, jaws closed along {}, gripping {:.2} mm of the stock (jaw top z = {:.2}, part frame), on parallels; every move keeps {} mm from the vise as modelled. Measure the vise before trusting the clearance.</p>\n",
                    esc(&f.name),
                    if f.axis == 0 { "x" } else { "y" },
                    f.jaw_top - s.stock.min[2],
                    f.jaw_top,
                    f.clearance
                ));
            }
        }
        h.push_str("<h2>Tools</h2>\n<table><tr><th>T</th><th>tool</th><th>type</th><th>D</th><th>flutes</th><th>holder</th><th>stick-out</th><th>source</th></tr>\n");
        for t in &self.tools {
            h.push_str(&format!(
                "<tr><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>\n",
                t.t,
                esc(&t.tool.id),
                t.tool.kind.name(),
                t.tool.dc,
                t.tool.nof,
                esc(t.holder.as_deref().unwrap_or("-")),
                t.stickout,
                esc(&format!("{}; {}", t.tool.source, t.tool.note))
            ));
        }
        // the cycle time as the app shows it: the lower bound and the estimate together
        let ct = self.cycle_times(machines::library(), None);
        let time_of = |i: usize, feed: f64| match ct.ops.get(i) {
            Some(t) if t.t_min > 0.0 => cycle::cycle_words(t.t_min, t.t_scurve),
            _ => format!("{feed:.0} s feed time"),
        };
        h.push_str("</table>\n<h2>Operations</h2>\n<table><tr><th>op</th><th>kind</th><th>tool</th><th>rpm</th><th>feed</th><th>moves</th><th>cut mm</th><th>time</th><th>certificate</th></tr>\n");
        for (oi, o) in self.ops.iter().enumerate() {
            let t = o
                .tool
                .map(|i| format!("T{} {}", self.tools[i].t, self.tools[i].tool.id))
                .unwrap_or_default();
            h.push_str(&format!(
                "<tr class=\"{}\"><td>{}</td><td>{}{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{:.0}</td><td>{}</td><td>{}</td></tr>\n",
                if o.status == "built" { "" } else { "refused" },
                esc(&o.name),
                o.kind,
                if o.plan.is_empty() { String::new() } else { format!(" ({})", esc(&o.plan.join("; "))) },
                esc(&t),
                o.feeds.map(|f| format!("{:.0}", f.rpm)).unwrap_or("-".into()),
                o.feeds.map(|f| format!("{:.0}", f.vf)).unwrap_or("-".into()),
                o.moves,
                o.length_cut,
                time_of(oi, o.time_s),
                if o.status == "built" { "pass (certified)".to_string() } else { format!("refused: {}", esc(o.refusal.as_deref().unwrap_or(""))) }
            ));
        }
        h.push_str("</table>\n");
        // each setup's and program's cycle time, and what the two numbers are
        let mut timed = false;
        for (si, s) in self.setups.iter().enumerate() {
            let (lo, est) = self
                .ops
                .iter()
                .zip(&ct.ops)
                .filter(|(o, _)| o.setup == si)
                .fold((0.0, 0.0), |(a, b), (_, t)| (a + t.t_min, b + t.t_scurve));
            if lo > 0.0 {
                timed = true;
                h.push_str(&format!(
                    "<p>Setup <b>{}</b>: {}.</p>\n",
                    esc(&s.name),
                    cycle::cycle_words(lo, est)
                ));
            }
        }
        for p in &ct.progs {
            match &p.error {
                None => {
                    timed = true;
                    h.push_str(&format!(
                        "<p>Program <b>{}</b> on {}: {}, {} tool change{}.</p>\n",
                        esc(&p.name),
                        esc(&p.machine),
                        cycle::cycle_words(p.t_min, p.t_scurve),
                        p.tool_changes,
                        if p.tool_changes == 1 { "" } else { "s" }
                    ));
                }
                Some(e) => h.push_str(&format!(
                    "<p>Program <b>{}</b>: not timed ({}).</p>\n",
                    esc(&p.name),
                    esc(e)
                )),
            }
        }
        if timed {
            h.push_str(&format!("<p>{}</p>\n", esc(cycle::CYCLE_NOTE)));
        }
        h.push_str("<p>Feeds and speeds are starting points from generic data: verify with the tool maker. The certificate covers the geometry only.</p>\n</body></html>\n");
        h
    }

    /// The program's tools, indexed as `OpOut::tool` and `OpPath::tool` index them (read only,
    /// for measurement: verify/forge-cam-quality).
    pub fn tool_uses(&self) -> &[ToolUse] {
        &self.tools
    }

    /// Setup `i` as measurement needs it (read only): its stock box, the machine named, the
    /// part's ISO 513 material group, and the work offset if placed.
    pub fn setup_view(&self, i: usize) -> Option<SetupView<'_>> {
        let s = self.setups.get(i)?;
        Some(SetupView {
            name: &s.name,
            stock: s.stock,
            machine: &s.machine,
            group: &self.parts[s.part].group,
            at: s.at,
            clear: s.heights.clear,
            retract: s.heights.retract,
            fixture: s.fixture.as_ref(),
            index: s.index.as_ref(),
        })
    }

    /// The cutting data of a material group in the library the job was made with.
    pub fn cutting_group(&self, g: &str) -> Option<&feeds::Group> {
        self.lib.group(g)
    }

    /// The machine's rpm range as the tooling library states it.
    pub fn machine_rpm(&self, name: &str) -> Option<[f64; 2]> {
        self.lib.machine(name).ok().map(|m| m.rpm)
    }

    /// The first program's text, if released.
    pub fn program_text(&self) -> Option<(&str, &str)> {
        self.programs
            .iter()
            .find_map(|p| p.text.as_deref().map(|t| (t, p.post.as_str())))
    }
}

/// The feed blocks a posted `(HOP n)` names, as a flag per motion of `recs` (in
/// `forge_post::motions_with`'s order), each checked against `planned`: the planned hops' ends
/// in order, in the text's units (mm × 10^decimals from the op's origin). A path with a canned
/// cycle has no hops (all false). Err(the motion): a label names a block that is not the next
/// planned hop's end (within one unit), or a record other than a feed block.
pub(crate) fn hop_labels(
    recs: &[forge_post::QRec],
    n_motions: usize,
    planned: &[[f64; 3]],
) -> Result<Vec<bool>, usize> {
    use forge_post::QRec;
    if recs.iter().any(|r| matches!(r, QRec::Cycle { .. })) {
        return Ok(vec![false; n_motions]);
    }
    let mut left = 0usize;
    let mut next = planned.iter();
    let mut v = Vec::with_capacity(n_motions);
    for r in recs {
        match r {
            QRec::Comment(c) => {
                if let Some(n) = c.strip_prefix("HOP ").and_then(|n| n.parse::<usize>().ok()) {
                    left = n;
                }
            }
            QRec::Wcs(_) => {}
            QRec::Line(q, _) => {
                if left > 0
                    && !next
                        .next()
                        .is_some_and(|p| (0..3).all(|k| (q[k] as f64 - p[k]).abs() <= 1.0))
                {
                    return Err(v.len());
                }
                v.push(left > 0);
                left = left.saturating_sub(1);
            }
            _ => {
                // a label runs over feed blocks only
                if left > 0 {
                    return Err(v.len());
                }
                v.push(false);
            }
        }
    }
    if v.len() == n_motions {
        Ok(v)
    } else {
        Ok(vec![false; n_motions])
    }
}

#[cfg(test)]
mod hop_label_tests {
    use super::hop_labels;
    use forge_post::QRec;

    fn line(x: i64, z: i64) -> QRec {
        QRec::Line([x, 0, z], 9999)
    }

    /// A hop labelled where the plan has one: its blocks flagged, the cut after it not.
    #[test]
    fn a_planned_hop_is_read_as_one() {
        let recs = vec![
            line(100, -50),
            QRec::Comment("HOP 2".into()),
            line(100, 10),
            line(400, 10),
            line(500, -50),
        ];
        let planned = [[100.0, 0.0, 10.0], [400.0, 0.0, 10.0]];
        assert_eq!(hop_labels(&recs, 4, &planned), Ok(vec![false, true, true, false]));
    }

    /// `(HOP 1)` on a block that cuts (no planned hop there, or not the one the plan has next):
    /// refused, never read as a hop.
    #[test]
    fn a_hop_label_on_a_cut_is_refused() {
        let recs = vec![line(100, -50), QRec::Comment("HOP 1".into()), line(400, -50)];
        assert_eq!(hop_labels(&recs, 2, &[]), Err(1));
        assert_eq!(hop_labels(&recs, 2, &[[400.0, 0.0, 10.0]]), Err(1));
        // a label longer than the hop runs onto the cut after it
        let recs = vec![QRec::Comment("HOP 2".into()), line(100, 10), line(400, -50)];
        assert_eq!(hop_labels(&recs, 2, &[[100.0, 0.0, 10.0]]), Err(1));
        // a label over a rapid
        let recs = vec![QRec::Comment("HOP 1".into()), QRec::Rapid([0, 0, 100])];
        assert_eq!(hop_labels(&recs, 1, &[[0.0, 0.0, 100.0]]), Err(0));
    }
}

#[cfg(test)]
mod feed_tests {
    use super::feed_over;

    /// F exactly at a whole-number limit passes (FEEDS-SPEEDS: it was refused, the limit's
    /// scaled lower end being one ulp under); one step over fails; a fractional limit keeps the
    /// outward-rounded bound.
    #[test]
    fn a_feed_at_the_limit_passes_and_one_step_over_fails() {
        assert!(!feed_over(100_000, 1, false, 10_000.0));
        assert!(feed_over(100_001, 1, false, 10_000.0));
        assert!(!feed_over(10_000, 0, false, 10_000.0));
        assert!(feed_over(10_001, 0, false, 10_000.0));
        assert!(!feed_over(5_000_000, 3, false, 5_000.0));
        assert!(feed_over(37_264, 1, false, 3726.3));
        assert!(!feed_over(37_262, 1, false, 3726.3));
        assert!(feed_over(1, 1, false, f64::NAN));
        // inches: 393.7 in/min is 9999.98 mm/min, 393.8 is 10002.52
        assert!(!feed_over(3937, 1, true, 10_000.0));
        assert!(feed_over(3938, 1, true, 10_000.0));
        assert!(!feed_over(3937, 1, true, 9999.99));
        assert!(feed_over(3937, 1, true, 9999.979));
        assert!(feed_over(1, 1, true, f64::NAN));
    }
}

#[cfg(test)]
mod loop_band_tests {
    use super::*;

    fn flat6() -> ToolUse {
        let t = Library::builtin().tool("flat-6").unwrap().clone();
        let shape = t.shape(t.lcf + 5.0, None).unwrap();
        ToolUse {
            t: 1,
            tool: t,
            holder: None,
            stickout: 0.0,
            shape,
            probe: false,
        }
    }

    /// A loop-major contour round a 20 square at z 6 then z 3 (each level the same closed
    /// curve, plunges between): its band is the tool's width either side of the curve, so the
    /// finishing level is staged with its own earlier levels' stock gone. Levels that differ, or a
    /// gap over the flute length, or a top level too far under the stock's top, credit nothing.
    #[test]
    fn a_loop_major_contour_credits_the_band_it_swept() {
        let sq = |z: f64| -> Vec<PMove> {
            let c = |x: f64, y: f64| PMove::Line {
                to: [x, y, z],
                f: 500.0,
                phase: Phase::Cut,
            };
            vec![c(10.0, -10.0), c(10.0, 10.0), c(-10.0, 10.0), c(-10.0, -10.0)]
        };
        let path = |levels: &[f64], last: f64| {
            let mut moves = vec![];
            for &z in levels {
                moves.push(PMove::Line {
                    to: [-10.0, -10.0, z],
                    f: 200.0,
                    phase: Phase::Plunge,
                });
                moves.extend(sq(z));
            }
            if let Some(PMove::Line { to, .. }) = moves.last_mut() {
                to[0] = last;
            }
            OpPath {
                tool: 0,
                start: [-10.0, -10.0, 20.0],
                moves,
                rpm: 8000.0,
                coolant: forge_post::Coolant::Flood,
            }
        };
        let froms = |p: &OpPath| {
            let mut at = p.start;
            let mut v = vec![];
            for m in &p.moves {
                v.push(at);
                if let PMove::Line { to, .. } | PMove::Rapid { to } | PMove::Arc { to, .. } = m {
                    at = *to;
                }
            }
            v
        };
        let tool = flat6();
        let p = path(&[6.0, 3.0], -10.0);
        let f = froms(&p);
        let band = loop_band(&p, &f, 0, p.moves.len(), 3.0, &tool, 8.0).expect("a band");
        assert_eq!(region_box(&band), [-13.0, -13.0, 13.0, 13.0]);
        // the band has the curve's inside offset as a hole
        assert_eq!(band.loops.len(), 2);
        // the last level not closed: no band
        let open = path(&[6.0, 3.0], -9.0);
        assert!(loop_band(&open, &froms(&open), 0, open.moves.len(), 3.0, &tool, 8.0).is_none());
        // a gap over the flute length, or a top level too far under the stock's top
        let lcf = tool.tool.lcf;
        let far = path(&[3.0 + lcf + 1.0, 3.0], -10.0);
        assert!(loop_band(&far, &froms(&far), 0, far.moves.len(), 3.0, &tool, 3.0 + lcf).is_none());
        assert!(loop_band(&p, &f, 0, p.moves.len(), 3.0, &tool, 6.0 + lcf + 1.0).is_none());
        // a closed curve that crosses itself (a figure eight) is not a region's boundary: no band
        let eight = |z: f64| -> Vec<PMove> {
            let c = |x: f64, y: f64| PMove::Line {
                to: [x, y, z],
                f: 500.0,
                phase: Phase::Cut,
            };
            vec![c(10.0, 10.0), c(10.0, -10.0), c(-10.0, 10.0), c(-10.0, -10.0)]
        };
        let mut moves = vec![];
        for z in [6.0, 3.0] {
            moves.push(PMove::Line {
                to: [-10.0, -10.0, z],
                f: 200.0,
                phase: Phase::Plunge,
            });
            moves.extend(eight(z));
        }
        let fig = OpPath {
            tool: 0,
            start: [-10.0, -10.0, 20.0],
            moves,
            rpm: 8000.0,
            coolant: forge_post::Coolant::Flood,
        };
        assert!(loop_band(&fig, &froms(&fig), 0, fig.moves.len(), 3.0, &tool, 8.0).is_none());
    }
}

#[cfg(test)]
mod staging_tests {
    use super::*;

    /// 0897fd13 (soundness): an op's stock is staged after a level (its voids taken as cleared
    /// down to it), but only where no later cut is higher. Here a pocket's path cuts the deep well
    /// to z 7, links up, then rapids down into the shallow well before cutting it at z 9.5.
    /// The shallow well's stock (z 7 to the top) is still there, so the rapid meets it. Staging
    /// after the deep well took the whole op's voids as cleared down to z 7, the shallow well's
    /// included, and certified the rapid clear. Now no stage is made there and the rapid is
    /// refused, on that move.
    #[test]
    fn a_rapid_into_stock_a_later_higher_cut_removes_is_refused() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/machined");
        let src = "machining\nf = part(\"two_wells.fg\", group: \"N\")\nm = machine(\"generic-vmc3\")\nt1 = tool(\"flat-6\", t: 1, stickout: 30, holder: \"bt40-er32\")\nop1 = setup(f, machine: m, stock: box(margin: (3, 3, 1), below: 2), origin: \"top-corner\", tol: 0.01, at: (-20, -20, -250))\nwells = pocket(op1, tool: t1, from: 12, to: 7, stepover: 2.4, step: 3)\np = program(op1, post: \"fanuc\", number: 1)\n";
        let cam = run(src, &dir);
        assert!(cam.ok, "{:?}", cam.errors);
        let real = &cam.ops[0].paths[0];
        let line = |to: [f64; 3], phase| PMove::Line { to, f: 300.0, phase };
        let path = OpPath {
            tool: real.tool,
            start: [16.0, 20.0, 20.0],
            moves: vec![
                PMove::Rapid {
                    to: [16.0, 20.0, 15.0],
                },
                line([16.0, 20.0, 7.0], Phase::Plunge),
                line([16.0, 25.0, 7.0], Phase::Cut),
                line([16.0, 25.0, 15.0], Phase::Link),
                PMove::Rapid {
                    to: [44.0, 20.0, 15.0],
                },
                // into the shallow well's stock (7..13): it is cut only by the next move
                PMove::Rapid {
                    to: [44.0, 20.0, 9.5],
                },
                line([44.0, 25.0, 9.5], Phase::Cut),
                line([44.0, 25.0, 15.0], Phase::Link),
            ],
            rpm: real.rpm,
            coolant: real.coolant,
        };
        let sum = cam.certify_posted(0, &path, true);
        assert!(
            !sum.clear,
            "the rapid into the shallow well's stock was certified clear"
        );
        let bad: Vec<_> = sum.checks.iter().filter(|c| c.verdict != "pass").collect();
        assert!(
            bad.iter().all(|c| c.move_index == 5 && c.phase == "rapid"),
            "{bad:?}"
        );
    }
}

#[cfg(test)]
mod certify_memo_tests {
    use super::*;
    use forge_cam::ops::Stock;

    /// certify_fixtured's arguments.
    type Args = (
        OpPath,
        ToolUse,
        Vec<Face>,
        Vec<(usize, Vec<Face>)>,
        Vec<Face>,
        f64,
        f64,
        f64,
    );

    fn tool(id: &str, stickout: f64) -> ToolUse {
        let l = Library::builtin();
        let t = l.tool(id).unwrap().clone();
        let shape = t.shape(stickout, Some(l.holder("bt40-er32").unwrap())).unwrap();
        ToolUse {
            t: 1,
            tool: t,
            holder: Some("bt40-er32".into()),
            stickout,
            shape,
            probe: false,
        }
    }

    fn path(x: f64) -> OpPath {
        OpPath {
            tool: 0,
            start: [x, 5.0, 30.0],
            moves: vec![
                PMove::Line {
                    to: [x, 5.0, 12.0],
                    f: 300.0,
                    phase: Phase::Plunge,
                },
                PMove::Line {
                    to: [x + 20.0, 5.0, 12.0],
                    f: 900.0,
                    phase: Phase::Cut,
                },
                PMove::Rapid {
                    to: [x + 20.0, 5.0, 30.0],
                },
            ],
            rpm: 8000.0,
            coolant: forge_post::Coolant::Off,
        }
    }

    /// Every argument class is in the key: changing any one of them (the path, the tool, a part
    /// face, the stock, the fixture, its clearance, the tolerance, the clearance) certifies anew,
    /// and the summary equals a fresh certification of the changed inputs; the same arguments
    /// again take the memo. A stale summary (a Clear for inputs it was not made for) is the bug
    /// this guards.
    #[test]
    fn each_input_class_certifies_anew() {
        let part = Stock {
            min: [0.0, 0.0, 0.0],
            max: [40.0, 30.0, 10.0],
        }
        .faces();
        let stock = Stock {
            min: [-2.0, -2.0, 0.0],
            max: [42.0, 32.0, 14.0],
        }
        .faces();
        let fix = Stock {
            min: [-50.0, -50.0, -10.0],
            max: [90.0, 80.0, 0.0],
        }
        .faces();
        let base = (
            path(10.0),
            tool("flat-6", 30.0),
            part.clone(),
            vec![(0usize, stock.clone())],
            fix.clone(),
            1.0,
            0.01,
            2.0,
        );
        let run = |a: &Args| {
            // the faces' stand-ins: here their own full text, which names them exactly
            let (k2, k3, k4) = (format!("{:?}", a.2), format!("{:?}", a.3), format!("{:?}", a.4));
            certify_memo(
                &a.0,
                &a.1,
                (&a.2, &k2),
                (&a.3, &k3),
                (&a.4, &k4),
                a.5,
                a.6,
                a.7,
                false,
            )
        };
        let fresh = |a: &Args| ops::certify_with(&a.0, &a.1, &a.2, &a.3, &a.4, a.5, a.6, a.7, false);
        let same = |x: &ops::CheckSummary, y: &ops::CheckSummary| format!("{x:?}") == format!("{y:?}");
        let n0 = CERTIFIED.computed();
        let s0 = run(&base);
        assert!(same(&s0, &fresh(&base)));
        let n1 = CERTIFIED.computed();
        assert!(n1 > n0);
        // the same again: from the memo
        let _ = run(&base);
        // each class changed by a little
        let mut edits = Vec::new();
        let mut e = base.clone();
        e.0 = path(10.000001);
        edits.push(("path", e));
        let mut e = base.clone();
        e.1 = tool("flat-6", 30.5);
        edits.push(("tool", e));
        let mut e = base.clone();
        e.2[3].mu = e.2[3].mu * 2.0 + 1e-9;
        edits.push(("part face", e));
        let mut e = base.clone();
        e.3 = vec![(
            0,
            Stock {
                min: [-2.0, -2.0, 0.0],
                max: [42.0, 32.0, 13.0],
            }
            .faces(),
        )];
        edits.push(("stock", e));
        let mut e = base.clone();
        e.4 = Stock {
            min: [-50.0, -50.0, -10.0],
            max: [90.0, 80.0, 0.5],
        }
        .faces();
        edits.push(("fixture", e));
        let mut e = base.clone();
        e.5 = 1.5;
        edits.push(("fixture clearance", e));
        let mut e = base.clone();
        e.6 = 0.02;
        edits.push(("tolerance", e));
        let mut e = base.clone();
        e.7 = 2.5;
        edits.push(("clearance", e));
        for (what, e) in &edits {
            let before = CERTIFIED.computed();
            let s = run(e);
            assert!(CERTIFIED.computed() > before, "{what}: not certified anew");
            assert!(same(&s, &fresh(e)), "{what}: the summary is not the fresh one");
        }
        // and the unchanged arguments still from the memo, the same summary
        let before = CERTIFIED.computed();
        assert!(same(&run(&base), &s0));
        assert_eq!(CERTIFIED.computed(), before, "the same arguments certified again");
    }
}

#[cfg(test)]
mod memo_edit_tests {
    /// Runs through the memos are the runs made fresh, byte for byte, after edits of each kind
    /// on a document every memo serves (2D ops with engagement feeds, holes, two setups): the
    /// part's dimensions (every face, so every certification key's stand-in for the part and
    /// the stocks), an op's numbers, a tool, the stock; each edit run after the original, so the
    /// memos hold the original's entries.
    #[test]
    fn edited_runs_through_the_memos_are_the_fresh_runs() {
        let src_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/machined");
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/memo_edit_test");
        forge_dirs::fs::create_dir_all(&dir).unwrap();
        let part = forge_dirs::fs::read_to_string(src_dir.join("well_island.fg")).unwrap();
        let doc = forge_dirs::fs::read_to_string(src_dir.join("well_island_cam.fg")).unwrap();
        let reply = |d: &str| {
            let cam = super::run(d, &dir);
            let mut t = cam.json().to_string();
            for p in &cam.programs {
                t.push_str(&format!("\n{:?}", p.text));
            }
            t
        };
        let both = |d: &str, p: &str| {
            forge_dirs::fs::write(dir.join("well_island.fg"), p).unwrap();
            let memo = reply(d);
            super::memo::bypass(true);
            let fresh = reply(d);
            super::memo::bypass(false);
            (memo, fresh)
        };
        let (m, f) = both(&doc, &part);
        assert_eq!(m, f, "the original");
        // the part: its length (every face and path changes); and the well's floor raised
        // under a pocket that still cuts to its old depth (the same paths and stock, only the
        // part's faces differ: the certification must find the gouge, not take the old verdict)
        let p2 = part.replacen("shared L = 60", "shared L = 62", 1);
        let p3 = part.replacen("shared depth = 6", "shared depth = 5", 1);
        assert!(p2 != part && p3 != part);
        let mut edits = vec![(doc.clone(), p2), (doc.clone(), p3)];
        for (a, b) in [("stepover: ", "stepover: 1.3"), ("margin: (", "margin: (4, ")] {
            if let Some(k) = doc.find(a) {
                let end = doc[k..].find([',', ')']).map(|e| k + e).unwrap_or(doc.len());
                let mut d = doc.clone();
                d.replace_range(k..end, if a == "stepover: " { b } else { "margin: (4" });
                edits.push((d, part.clone()));
            }
        }
        assert!(edits.len() >= 2, "no op edit found in the document");
        for (k, (d, p)) in edits.iter().enumerate() {
            // the original first, so the memos hold its entries
            let _ = both(&doc, &part);
            let (m, f) = both(d, p);
            assert_eq!(m, f, "edit {k}: the run through the memos is not the fresh run");
        }
        // the part alone changed under paths that stay the same: a facing over a stock given
        // outright, the boss raised into it. Only the part's faces (the certification key's
        // stand-in for them) tell the two runs apart; the edited one must be refused
        let skim = "machining\nf = part(\"well_island.fg\", material: \"6061-T6\")\nm = machine(\"generic-vmc3\")\nt1 = tool(\"flat-10\", t: 1, stickout: 32, holder: \"bt40-er32\")\nop1 = setup(f, machine: m, stock: box(min: (-3, -3, 0), max: (63, 43, 13)), origin: \"top-corner\", tol: 0.01)\nskim = facing(op1, tool: t1, to: 12.5, step: 1)\nprog = program(op1, post: \"fanuc\", number: 3001)\n";
        let raised = part.replacen(
            "boss = extrude(bs.c, depth)",
            "boss = extrude(bs.c, depth + 0.8)",
            1,
        );
        assert_ne!(raised, part);
        let (m0, f0) = both(skim, &part);
        assert_eq!(m0, f0);
        assert!(
            m0.starts_with("{\"ok\":true"),
            "the facing clears the part: {}",
            &m0[..200]
        );
        let (m1, f1) = both(skim, &raised);
        assert_eq!(
            m1, f1,
            "the raised boss: the run through the memos is not the fresh run"
        );
        assert!(
            m1.starts_with("{\"ok\":false"),
            "the raised boss is gouged: {}",
            &m1[..200]
        );
        let _ = forge_dirs::fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod engagement_memo_tests {
    /// Every input of `feeds_from_engagement` is in its memo key: the op's path (its
    /// arguments), the stock an earlier op left, the tool, the material's chip load and the
    /// machine's feed limit each schedule anew; the same text, and edits the schedule does not
    /// read (the stickout), take it from the memo with the same reply.
    #[test]
    fn each_input_class_schedules_anew() {
        let src_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/machined");
        // scratch under the workspace's target (wasm32-wasip1 has no temp_dir or pid)
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/engagement_memo_test");
        forge_dirs::fs::create_dir_all(&dir).unwrap();
        let part = forge_dirs::fs::read_to_string(src_dir.join("slot_plate.fg")).unwrap();
        forge_dirs::fs::write(dir.join("slot_plate.fg"), &part).unwrap();
        let doc = "machining\nf = part(\"slot_plate.fg\", group: \"N\")\nm = machine(\"generic-vmc3\")\nt1 = tool(\"flat-10\", t: 1, stickout: 32, holder: \"bt40-er32\")\nt2 = tool(\"flat-6\", t: 2, stickout: 26, holder: \"bt40-er32\")\nop1 = setup(f, machine: m, stock: box(margin: (3, 3, 1)), origin: \"top-corner\")\nskim = facing(op1, tool: t1, to: 10, step: 1)\nslots = slot(op1, f.lines, tool: t2, depth: 4, step: 2, ramp: 3)\n";
        let run = |d: &str| {
            let before = super::SCHEDULED.computed();
            let cam = super::run(d, &dir);
            assert!(cam.errors.is_empty(), "{:?}", cam.errors);
            let reply = format!("{:?}", cam.ops.iter().map(|o| &o.paths).collect::<Vec<_>>());
            (super::SCHEDULED.computed() - before, reply)
        };
        let (n, reply) = run(doc);
        assert_eq!(n, 2, "facing and slot each scheduled");
        let again = run(doc);
        assert_eq!((again.0, &again.1), (0, &reply), "the same text scheduled again");
        let r = run(&doc.replace("stickout: 26", "stickout: 28"));
        assert_eq!((r.0, &r.1), (0, &reply), "a stickout edit scheduled again");
        for (what, d, want) in [
            (
                "the slot's path",
                doc.replace("step: 2, ramp", "step: 1.5, ramp"),
                1,
            ),
            (
                "the stock the facing left (its depth)",
                doc.replace("to: 10, step: 1", "to: 9.5, step: 1"),
                2,
            ),
            ("the tool", doc.replace("\"flat-6\"", "\"flat-3\""), 1),
            ("the material", doc.replace("group: \"N\"", "group: \"P\""), 2),
        ] {
            assert!(run(&d).0 >= want, "{what}: not scheduled anew");
        }
        let _ = forge_dirs::fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod finish3d_memo_tests {
    /// Every input class of a 3-axis finishing op (forge-cam-3d) is in its memo key: its
    /// arguments, the cutter, the earlier tool's cutter (rest's `after:`), the part's faces and
    /// the setup's tolerance each make the paths anew; the same text, and edits it does not read
    /// (the tools' stickouts, the stock), take them from the memo, with the same reply.
    #[test]
    fn each_input_class_makes_the_paths_anew() {
        let src_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/machined");
        // scratch under the workspace's target (wasm32-wasip1 has no temp_dir or pid)
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/finish3d_memo_test");
        forge_dirs::fs::create_dir_all(&dir).unwrap();
        let part = forge_dirs::fs::read_to_string(src_dir.join("mold_core.fg")).unwrap();
        forge_dirs::fs::write(dir.join("mold_core.fg"), &part).unwrap();
        let doc = "machining\nf = part(\"mold_core.fg\", group: \"N\")\nm = machine(\"generic-vmc3\")\nt1 = tool(\"flat-10\", t: 1, stickout: 40, holder: \"bt40-er32\")\nt2 = tool(\"ball-6\", t: 2, stickout: 40, holder: \"bt40-er32\")\nop1 = setup(f, machine: m, stock: box(margin: (0, 0, 2)), origin: \"top-center\", tol: 0.01)\nleft = rest(op1, tool: t2, after: t1, stepover: 3, area: (-26, -20, -12, -6), grid: 1.5)\n";
        let run = |d: &str| {
            let before = super::FINISHED.computed();
            let cam = super::run(d, &dir);
            assert!(cam.errors.is_empty(), "{:?}", cam.errors);
            let reply = format!("{:?} {:?}", cam.ops[0].paths, cam.ops[0].plan);
            (
                super::FINISHED.computed() - before,
                reply,
                cam.ops[0].paths.iter().map(|p| p.moves.len()).sum::<usize>(),
            )
        };
        let (n, reply, moves) = run(doc);
        assert_eq!(n, 1);
        assert!(moves > 0, "{reply}");
        let again = run(doc);
        assert_eq!(
            (again.0, &again.1),
            (0, &reply),
            "the same text made the paths again"
        );
        for (what, d) in [
            ("stickouts", doc.replace("stickout: 40", "stickout: 42")),
            (
                "stock beside the part",
                doc.replace("margin: (0, 0, 2)", "margin: (3, 3, 2)"),
            ),
        ] {
            let r = run(&d);
            assert_eq!((r.0, &r.1), (0, &reply), "{what}: the paths were made again");
        }
        let cases = [
            ("stepover", doc.replace("stepover: 3", "stepover: 2.5")),
            ("area", doc.replace("(-26, -20, -12, -6)", "(-26, -20, -12, -7)")),
            ("cutter", doc.replace("\"ball-6\"", "\"bull-10-r1\"")),
            ("earlier cutter", doc.replace("\"flat-10\"", "\"flat-12\"")),
            ("tolerance", doc.replace("tol: 0.01", "tol: 0.02")),
            (
                "heights (the stock's top)",
                doc.replace("margin: (0, 0, 2)", "margin: (0, 0, 3)"),
            ),
        ];
        // side by side (forge_math::par: in item order; inline where there are no threads):
        // each case's count is taken around its own run on the thread running it (forge-memo
        // counts per thread), and no two cases share a key
        let made = forge_math::par::map(cases.len(), |i| run(&cases[i].1).0);
        for ((what, _), n) in cases.iter().zip(made) {
            assert_eq!(n, 1, "{what}: the paths were not made anew");
        }
        let edited = part.replacen("shared bw = 40", "shared bw = 38", 1);
        assert_ne!(edited, part);
        forge_dirs::fs::write(dir.join("mold_core.fg"), &edited).unwrap();
        assert_eq!(run(doc).0, 1, "part: the paths were not made anew");
        let _ = forge_dirs::fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod surfacing_memo_tests {
    /// Every input class of a surfacing op is in its memo key: the op's arguments (stepover,
    /// area, leave, floor), the cutter, the part's faces, the setup's tolerance and stock each
    /// make the path anew; the same text, and an edit only the certification sees (the tool's
    /// stickout: surf.rs reads no part of the tool but its cutter's body and diameter), take it
    /// from the memo. Each changed run's path is the one it posts (its reply is ok).
    #[test]
    fn each_input_class_makes_the_path_anew() {
        let src_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/machined");
        // scratch under the workspace's target (wasm32-wasip1 has no temp_dir or pid)
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/surfacing_memo_test");
        forge_dirs::fs::create_dir_all(&dir).unwrap();
        let part = forge_dirs::fs::read_to_string(src_dir.join("mold_core.fg")).unwrap();
        forge_dirs::fs::write(dir.join("mold_core.fg"), &part).unwrap();
        let doc = "machining\nf = part(\"mold_core.fg\", group: \"N\")\nm = machine(\"generic-vmc3\")\nt2 = tool(\"ball-6\", t: 2, stickout: 40, holder: \"bt40-er32\")\nop1 = setup(f, machine: m, stock: box(margin: (0, 0, 2)), origin: \"top-center\", tol: 0.01)\nfin = parallel(op1, tool: t2, stepover: 6, area: (-12, -9, 12, 9))\n";
        let run = |d: &str| {
            let before = super::SURFACED.computed();
            let cam = super::run(d, &dir);
            assert!(cam.errors.is_empty(), "{:?}", cam.errors);
            (
                super::SURFACED.computed() - before,
                cam.ops[0].paths.iter().map(|p| p.moves.len()).sum::<usize>(),
            )
        };
        let (n, moves) = run(doc);
        assert_eq!(n, 1);
        assert!(moves > 0);
        assert_eq!(run(doc).0, 0, "the same text made the path again");
        assert_eq!(
            run(&doc.replace("stickout: 40", "stickout: 42")).0,
            0,
            "a stickout edit made the path again"
        );
        for (what, d) in [
            ("stepover", doc.replace("stepover: 6", "stepover: 5")),
            ("area", doc.replace("(-12, -9, 12, 9)", "(-12, -9, 12, 8)")),
            ("leave", doc.replace("area: (", "leave: 0.1, area: (")),
            ("floor", doc.replace("area: (", "floor: 1, area: (")),
            ("cutter", doc.replace("\"ball-6\"", "\"bull-10-r1\"")),
            ("tolerance", doc.replace("tol: 0.01", "tol: 0.02")),
            ("stock", doc.replace("margin: (0, 0, 2)", "margin: (0, 0, 3)")),
        ] {
            assert_eq!(run(&d).0, 1, "{what}: the path was not made anew");
        }
        // the part: one of its numbers changed
        let edited = part.replacen("shared bw = 40", "shared bw = 38", 1);
        assert_ne!(edited, part);
        forge_dirs::fs::write(dir.join("mold_core.fg"), &edited).unwrap();
        assert_eq!(run(doc).0, 1, "part: the path was not made anew");
        let _ = forge_dirs::fs::remove_dir_all(&dir);
    }

    /// The surfacing key leaves out the tool's stickout, holder and number: surf.rs's
    /// generators read the cutter (through the Surfacer) and the Cut's index, heights and feeds
    /// only. Each generator run with the same cutter but a tool differing in all the rest
    /// (stickout, holder, T number, its shape's other bodies) makes the same path; this fails if
    /// a generator starts reading any of them, and the key must then take them.
    #[test]
    fn the_generators_read_no_other_part_of_the_tool() {
        use forge_cam::ops::{Cut, Heights, ToolUse};
        use forge_cam::surf::{self, Surfacer};
        use forge_tooling::Library;
        let src_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/machined");
        let src = forge_dirs::fs::read_to_string(src_dir.join("mold_core.fg")).unwrap();
        let (run, _) = forge_lang::run(&src, forge_lang::Options::default(), Default::default());
        let faces = forge_cam::lower3d::lower_surfacing(&run.body.unwrap()).unwrap().0;
        let lib = Library::builtin();
        let tl = lib.tool("ball-6").unwrap().clone();
        let a = ToolUse {
            t: 2,
            tool: tl.clone(),
            holder: Some("bt40-er32".into()),
            stickout: 40.0,
            shape: tl.shape(40.0, Some(lib.holder("bt40-er32").unwrap())).unwrap(),
            probe: false,
        };
        let b = ToolUse {
            t: 9,
            tool: tl.clone(),
            holder: None,
            stickout: 61.0,
            shape: tl.shape(61.0, None).unwrap(),
            probe: false,
        };
        let cutter = a
            .shape
            .bodies
            .iter()
            .find(|x| x.part == forge_cam_geom::tool::Part::Cutter)
            .unwrap()
            .clone();
        let sf = Surfacer::new(&faces, &cutter, 0.0, 0.01, -1.0).unwrap();
        let cut = |t: &ToolUse| {
            let c = Cut {
                tool: t,
                tidx: 1,
                h: Heights {
                    clear: 40.0,
                    retract: 30.0,
                },
                feed: (1200.0, 400.0),
                ramp_feed: None,
                lead_feed: None,
            };
            let area = [-12.0, -9.0, 12.0, 9.0];
            format!(
                "{:?}\n{:?}\n{:?}",
                surf::parallel(&sf, c, area, 6.0, 0.0, 0.5),
                surf::waterline(&sf, c, area, &[20.0, 14.0], 1.0),
                surf::zlevel_voids(&sf, c, area, 26.0, 12.0, 7.0, 3.0, 1.0)
            )
        };
        let (pa, pb) = (cut(&a), cut(&b));
        assert!(pa.contains("moves"), "the generators made no path: {pa}");
        assert_eq!(pa, pb, "a generator read the tool beyond its cutter");
    }
}

#[cfg(test)]
mod frame_tests {
    use super::*;

    /// A part the document engraves or slots is loaded with its anchors and the sketches cut
    /// asked; each of those sketches' frames then comes from that run, and is what the part's
    /// source asked anew answers, word for word and number for number. A document that cuts no
    /// sketch keeps no run: its parts load as before.
    #[test]
    fn the_frames_are_the_asked_ones() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/machined");
        for doc in ["manifold_cam.fg", "plate_mark_cam.fg", "slot_plate_cam.fg"] {
            let src = forge_dirs::fs::read_to_string(dir.join(doc)).unwrap();
            let cam = run(&src, &dir);
            assert!(!cam.frames.is_empty(), "{doc}: no sketch found to cut");
            let mut answered = 0;
            for (part, sks) in &cam.frames {
                for sk in sks {
                    let p = cam
                        .parts
                        .iter()
                        .find(|p| p.prepared.is_some())
                        .unwrap_or_else(|| panic!("{doc}: {part} kept no run"));
                    let kept =
                        forge_lang::query::ask_prepared(p.prepared.as_ref().unwrap(), &format!("frame {sk}"))
                            .unwrap_or_else(|| panic!("{doc}: {part}.{sk} not answered from the kept run"));
                    let fresh =
                        forge_lang::query::ask(&p.src, Some(p.pdir.clone()), None, &format!("frame {sk}"));
                    assert!(fresh.ok, "{doc}: {sk}: {}", fresh.text);
                    assert_eq!(format!("{kept:?}"), format!("{fresh:?}"), "{doc}: {part}.{sk}");
                    assert_eq!(format!("{:?}", p.frame_of(sk)), format!("{fresh:?}"));
                    answered += 1;
                }
            }
            assert!(answered > 0, "{doc}");
        }
        let src = forge_dirs::fs::read_to_string(dir.join("flange_cam.fg")).unwrap();
        let cam = run(&src, &dir);
        assert!(cam.frames.is_empty() && cam.parts.iter().all(|p| p.prepared.is_none()));
    }
}

#[cfg(test)]
mod prefetch_tests {
    /// A document with several 3D ops has their generations made ahead, side by side
    /// (`Cam::prefetch`), and the run then takes each from its memo: every generation is made
    /// exactly once, and the reply and programs are the run made with every memo bypassed
    /// (where nothing is made ahead or taken from a memo).
    #[test]
    fn the_3d_ops_made_ahead_are_the_run_made_fresh() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/machined");
        // three 3D ops on a corner of the mould core (small areas, coarse steps): two
        // surfacing (zlevel, parallel) and one finish3d (pencil), so both arms are made ahead
        let src = "machining\nf = part(\"mold_core.fg\", group: \"N\")\nm = machine(\"generic-vmc3\")\nt1 = tool(\"flat-10\", t: 1, stickout: 40, holder: \"bt40-er32\")\nt2 = tool(\"ball-6\", t: 2, stickout: 40, holder: \"bt40-er32\")\nop1 = setup(f, machine: m, stock: box(margin: (0, 0, 2)), origin: \"top-center\", tol: 0.01)\nrough = zlevel(op1, tool: t1, leave: 0.5, step: 3, stepover: 4, area: (-34, -28, -6, 0), grid: 1)\nfin = parallel(op1, tool: t2, stepover: 3, area: (-24, -18, -16, -10))\ncorner = pencil(op1, tool: t2, area: (-24, -18, -16, -10), grid: 1)\nprog = program(op1, post: \"fanuc\", number: 1002)\n";
        let reply = |cam: &super::Cam| {
            let mut t = cam.json().to_string();
            for p in &cam.programs {
                t.push_str(&format!("\n{:?}", p.text));
            }
            t
        };
        let (s0, f0) = (super::SURFACED.computed(), super::FINISHED.computed());
        let cam = super::run(src, &dir);
        assert!(cam.errors.is_empty(), "{:?}", cam.errors);
        assert!(
            cam.ops.iter().all(|o| o.moves > 0 && o.status == "built"),
            "an op not built: {:?}",
            cam.ops
                .iter()
                .map(|o| (&o.name, o.moves, o.status, &o.refusal))
                .collect::<Vec<_>>()
        );
        // zlevel, parallel (surfacing); pencil (finish3d): each made once
        assert_eq!(
            super::SURFACED.computed() - s0,
            2,
            "a surfacing op made twice or not at all"
        );
        assert_eq!(
            super::FINISHED.computed() - f0,
            1,
            "a finishing op made twice or not at all"
        );
        super::memo::bypass(true);
        let fresh = super::run(src, &dir);
        super::memo::bypass(false);
        assert_eq!(reply(&cam), reply(&fresh), "made ahead: not the fresh run");
    }

    /// rest is not made ahead: its key holds the setup's earlier ops' paths, which the
    /// prefetch pass does not make, so made ahead it would be made twice (once for a key the
    /// run never asks). With a zlevel, a parallel and a rest, the run makes the rest once and
    /// the two surfacing ops once each, and is the fresh run. (Its steps are its own: no other
    /// test's call, so no other test's memo entry.)
    #[test]
    fn rest_is_made_in_the_run_only() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/machined");
        let src = "machining\nf = part(\"mold_core.fg\", group: \"N\")\nm = machine(\"generic-vmc3\")\nt1 = tool(\"flat-10\", t: 1, stickout: 40, holder: \"bt40-er32\")\nt2 = tool(\"ball-6\", t: 2, stickout: 40, holder: \"bt40-er32\")\nop1 = setup(f, machine: m, stock: box(margin: (0, 0, 2)), origin: \"top-center\", tol: 0.01)\nrough = zlevel(op1, tool: t1, leave: 0.5, step: 2.5, stepover: 4, area: (-34, -28, -6, 0), grid: 1)\nfin = parallel(op1, tool: t2, stepover: 2.5, area: (-24, -18, -16, -10))\nleft = rest(op1, tool: t2, after: t1, stepover: 2.5, area: (-26, -20, -12, -6), grid: 1.25)\nprog = program(op1, post: \"fanuc\", number: 1003)\n";
        let reply = |cam: &super::Cam| {
            let mut t = cam.json().to_string();
            for p in &cam.programs {
                t.push_str(&format!("\n{:?}", p.text));
            }
            t
        };
        let (s0, f0) = (super::SURFACED.computed(), super::FINISHED.computed());
        let cam = super::run(src, &dir);
        assert!(cam.errors.is_empty(), "{:?}", cam.errors);
        assert_eq!(
            super::SURFACED.computed() - s0,
            2,
            "a surfacing op made twice or not at all"
        );
        assert_eq!(
            super::FINISHED.computed() - f0,
            1,
            "rest made ahead as well as in the run"
        );
        super::memo::bypass(true);
        let fresh = super::run(src, &dir);
        super::memo::bypass(false);
        assert_eq!(reply(&cam), reply(&fresh), "not the fresh run");
    }
}

#[cfg(test)]
mod hop_memo_tests {
    /// The hops are taken from an earlier run only when every input is the same, the map the
    /// op starts from included (named by the number of the call that made it): an edit to an
    /// earlier op of the setup, which changes the map a later op starts from, hops both anew,
    /// and the run is the fresh one (every memo bypassed); the same text takes both from the
    /// memo.
    #[test]
    fn an_earlier_op_edited_hops_the_later_anew() {
        let src_dir =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../verify/forge-cam-quality/parts");
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/hop_memo_test");
        forge_dirs::fs::create_dir_all(&dir).unwrap();
        let part = forge_dirs::fs::read_to_string(src_dir.join("boss.fg")).unwrap();
        forge_dirs::fs::write(dir.join("boss.fg"), &part).unwrap();
        let doc = "machining\nf = part(\"boss.fg\", group: \"N\")\nm = machine(\"generic-vmc3\")\nt1 = tool(\"flat-10\", t: 1, stickout: 32, holder: \"bt40-er32\")\nop1 = setup(f, machine: m, stock: box(margin: (3, 3, 1)), origin: \"top-corner\", tol: 0.01)\nrough = clear(op1, tool: t1, from: 25, to: 10.5, step: 3)\nfin = contour(op1, tool: t1, side: \"outside\", from: 25, to: 10, step: 15)\nprog = program(op1, post: \"fanuc\", number: 5001)\n";
        let reply = |cam: &super::Cam| {
            let mut t = cam.json().to_string();
            for p in &cam.programs {
                t.push_str(&format!("\n{:?}", p.text));
            }
            t
        };
        let run = |d: &str| {
            let before = super::HOPPED.computed();
            let cam = super::run(d, &dir);
            assert!(cam.errors.is_empty(), "{:?}", cam.errors);
            (super::HOPPED.computed() - before, reply(&cam))
        };
        let fresh = |d: &str| {
            super::memo::bypass(true);
            let cam = super::run(d, &dir);
            super::memo::bypass(false);
            reply(&cam)
        };
        let (n, first) = run(doc);
        assert_eq!(n, 2, "both ops hopped");
        assert_eq!(first, fresh(doc));
        assert_eq!(run(doc), (0, first.clone()), "the same text hopped again");
        let d = doc.replace("to: 10.5, step: 3)", "to: 10.5, step: 2.5)");
        let (n, got) = run(&d);
        assert_eq!(n, 2, "an earlier op edited: the later op's hops not made anew");
        assert_eq!(got, fresh(&d), "not the fresh run");
        let _ = forge_dirs::fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod adaptive_memo_tests {
    /// `forge_cam::adaptive::adaptive` reads of its tool only the cutter's record
    /// (`ToolUse::tool`): two tool uses alike in that and different in all else (number,
    /// holder, stickout, assembled shape) clear alike. adaptive_memo's key holds no more of the
    /// tool than that.
    #[test]
    fn adaptive_reads_no_other_part_of_the_tool() {
        use forge_cam::ops::{Cut, Heights, Span, ToolUse};
        use forge_cam_geom::region::{Loop, Region, Seg, p2};
        let lib = forge_tooling::Library::builtin();
        let tl = lib.tool("flat-6").unwrap().clone();
        let a = ToolUse {
            t: 1,
            tool: tl.clone(),
            holder: Some("bt40-er32".into()),
            stickout: 30.0,
            shape: tl.shape(30.0, Some(lib.holder("bt40-er32").unwrap())).unwrap(),
            probe: false,
        };
        let b = ToolUse {
            t: 7,
            tool: tl.clone(),
            holder: None,
            stickout: 52.0,
            shape: tl.shape(52.0, None).unwrap(),
            probe: false,
        };
        let sq = |x0: f64, y0: f64, x1: f64, y1: f64| {
            let p = [p2(x0, y0), p2(x1, y0), p2(x1, y1), p2(x0, y1)];
            Loop {
                segs: (0..4)
                    .map(|i| Seg::Line {
                        a: p[i],
                        b: p[(i + 1) % 4],
                    })
                    .collect(),
            }
        };
        let rg = Region {
            loops: vec![sq(0.0, 0.0, 30.0, 20.0)],
        };
        let ip = forge_cam::stock::InProcess::new([-2.0, -2.0, 0.0], [32.0, 22.0, 10.0]);
        let prm = forge_cam::adaptive::Adaptive {
            phi_max: 40.0,
            step: 0.0,
            leave: 0.0,
            wall_pass: false,
            sweep: 0.0,
            two_way: false,
            link_feed: 0.0,
        };
        let cut = |t: &ToolUse| {
            let c = Cut {
                tool: t,
                tidx: 0,
                h: Heights {
                    clear: 20.0,
                    retract: 12.0,
                },
                feed: (1200.0, 400.0),
                ramp_feed: None,
                lead_feed: None,
            };
            let sp = Span {
                top: 10.0,
                bottom: 6.0,
                step: 4.0,
            };
            format!(
                "{:?}",
                forge_cam::adaptive::adaptive(&rg, c, sp, &ip, &prm).map(|o| (o.path, o.voids, o.notes))
            )
        };
        let (pa, pb) = (cut(&a), cut(&b));
        assert!(pa.contains("moves"), "adaptive made no path: {pa}");
        assert_eq!(pa, pb, "adaptive read the tool beyond its record");
    }

    /// Every input class of an adaptive op is in its memo key: its engagement, levels (from,
    /// to, step), the tool, the in-process stock before it (the facing above it) and the part's
    /// section each cut it anew, and that run is the fresh one (every memo bypassed); the same
    /// text, and an edit adaptive does not read (the program's number), take it from the memo.
    #[test]
    fn each_input_class_clears_anew() {
        let src_dir =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../verify/forge-cam-quality/parts");
        // scratch under the workspace's target (wasm32-wasip1 has no temp_dir or pid)
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/adaptive_memo_test");
        forge_dirs::fs::create_dir_all(&dir).unwrap();
        let part = forge_dirs::fs::read_to_string(src_dir.join("deep_open_slot.fg")).unwrap();
        forge_dirs::fs::write(dir.join("deep_open_slot.fg"), &part).unwrap();
        let doc = "machining\nf = part(\"deep_open_slot.fg\", group: \"P\")\nm = machine(\"generic-vmc3\")\nt1 = tool(\"flat-6\", t: 1, stickout: 30, holder: \"bt40-er32\")\nop1 = setup(f, machine: m, stock: box(margin: (3, 3, 1)), origin: \"top-corner\", tol: 0.01)\nskim = facing(op1, tool: t1, to: 20, step: 1)\nrough = adaptive(op1, tool: t1, from: 20, to: 5.2, step: 15, engagement: 40)\nprog = program(op1, post: \"fanuc\", number: 5008)\n";
        let reply = |cam: &super::Cam| {
            let mut t = cam.json().to_string();
            for p in &cam.programs {
                t.push_str(&format!("\n{:?}", p.text));
            }
            t
        };
        let run = |d: &str| {
            let before = super::ADAPTIVE.computed();
            let cam = super::run(d, &dir);
            assert!(cam.errors.is_empty(), "{:?}", cam.errors);
            assert!(cam.ops[1].moves > 0, "adaptive cut nothing");
            (super::ADAPTIVE.computed() - before, reply(&cam))
        };
        let fresh = |d: &str| {
            super::memo::bypass(true);
            let cam = super::run(d, &dir);
            super::memo::bypass(false);
            reply(&cam)
        };
        let (n, first) = run(doc);
        assert_eq!(n, 1);
        assert_eq!(run(doc), (0, first.clone()), "the same text cut it again");
        let r = run(&doc.replace("number: 5008", "number: 5009"));
        assert_eq!(r.0, 0, "the program's number: cut again");
        // the tool's stickout and holder: adaptive does not read them (only the certificate
        // does), so the path is taken from the memo, and the run is still the fresh one
        for (what, d) in [
            ("stickout", doc.replace("stickout: 30", "stickout: 34")),
            ("holder", doc.replace(", holder: \"bt40-er32\"", "")),
        ] {
            let (n, got) = run(&d);
            assert_eq!(n, 0, "{what}: cut again");
            assert_eq!(got, fresh(&d), "{what}: not the fresh run");
        }
        for (what, d) in [
            ("engagement", doc.replace("engagement: 40", "engagement: 35")),
            // read only by adaptive itself (not the feeds, as engagement is)
            (
                "step length",
                doc.replace("engagement: 40)", "engagement: 40, step_length: 0.6)"),
            ),
            ("level", doc.replace("to: 5.2", "to: 6")),
            ("step", doc.replace("step: 15", "step: 7.5")),
            ("tool", doc.replace("\"flat-6\"", "\"flat-10\"")),
            (
                "stock before it",
                doc.replace("to: 20, step: 1)", "to: 19.5, step: 1)"),
            ),
        ] {
            let (n, got) = run(&d);
            assert_eq!(n, 1, "{what}: not cut anew");
            assert_eq!(got, fresh(&d), "{what}: not the fresh run");
        }
        let edited = part.replacen("shared w = 12", "shared w = 13", 1);
        assert_ne!(edited, part, "the part's slot width moved");
        forge_dirs::fs::write(dir.join("deep_open_slot.fg"), &edited).unwrap();
        let (n, got) = run(doc);
        assert_eq!(n, 1, "part: not cut anew");
        assert_eq!(got, fresh(doc), "part: not the fresh run");
        let _ = forge_dirs::fs::remove_dir_all(&dir);
    }
}
