//! The simulation's geometry for one frame, as world triangles (`origin::WorldVert`, linear
//! colour): the toolpath as screen-facing ribbons, the stock's columns merged into runs, the tool
//! revolved from its profile, the workholding's boxes and the markers. Light is baked into the
//! opaque pieces' colours (the renderer draws them as they come).

use super::timeline::{Kind, Seg, Timeline};
use super::zmap::{Compare, PartMap, Surf, ZMap, compare};
use crate::origin::WorldVert;
use crate::viewcube::rgb;
use forge_cam_geom::tool::{PSeg, Part, Shape};
use forge_math::dmath;

/// The simulation's colours (forgeCAD's own; linear).
pub mod look {
    use crate::viewcube::rgb;
    pub const RAPID: [f32; 3] = rgb(0xE8B13A);
    // blue means selected and nothing else (docs/ux/STANDARD.md §3): the selected op's path is
    // SELECTED; every other op's cutting moves are a teal, its arcs a lighter one
    pub const CUT: [f32; 3] = rgb(0x2A8C80);
    pub const ARC: [f32; 3] = rgb(0x46B0A2);
    pub const SELECTED: [f32; 3] = rgb(0x3D8BEA);
    pub const PLUNGE: [f32; 3] = rgb(0xD0508C);
    pub const LINK: [f32; 3] = rgb(0x8A9099);
    /// The share of a metal's F0 a baked diffuse light shows it at (the overlay has no specular)
    /// (0.5: machined aluminium reads as a mid-light metal, not a white box)
    const DIFFUSE: f32 = 0.5;
    /// Machined aluminium: RENDER-STUDIO's "Aluminium, machined" (F0 [0.916, 0.923, 0.924],
    /// physicallybased.info) at DIFFUSE, until the sim draws with the studio's appearances
    pub const STOCK: [f32; 3] = [0.916 * DIFFUSE, 0.923 * DIFFUSE, 0.924 * DIFFUSE];
    /// Material left over the part, in the comparison (violet: blue is the selection's)
    pub const UNDER: [f32; 3] = rgb(0x8E6BD8);
    pub const IN_TOL: [f32; 3] = rgb(0x3FAE5A);
    pub const GOUGE: [f32; 3] = rgb(0xE0453A);
    /// Solid carbide: RENDER-STUDIO's "Carbide" (a marked stand-in: tungsten's F0
    /// [0.537, 0.536, 0.519]) at DIFFUSE; the fluted length a shade darker than the shank
    pub const SHANK: [f32; 3] = [0.537 * DIFFUSE, 0.536 * DIFFUSE, 0.519 * DIFFUSE];
    pub const CUTTER: [f32; 3] = [SHANK[0] * 0.5, SHANK[1] * 0.5, SHANK[2] * 0.5];
    /// A TiN coating's gold and an AlTiN-family coating's dark violet grey (their usual colours,
    /// stand-ins until the appearance library has coatings), at DIFFUSE
    pub const COAT_TIN: [f32; 3] = [0.83 * DIFFUSE, 0.62 * DIFFUSE, 0.22 * DIFFUSE];
    pub const COAT_ALTIN: [f32; 3] = [0.16 * DIFFUSE, 0.14 * DIFFUSE, 0.18 * DIFFUSE];
    /// High-speed steel: RENDER-STUDIO's "Tool steel, ground" stand-in, a brighter steel than
    /// carbide's grey
    pub const HSS: [f32; 3] = [0.56 * DIFFUSE, 0.56 * DIFFUSE, 0.57 * DIFFUSE];
    /// Machined steel: RENDER-STUDIO's "Steel, machined" (F0 [0.53, 0.513, 0.494]) at DIFFUSE
    pub const HOLDER: [f32; 3] = [0.53 * DIFFUSE, 0.513 * DIFFUSE, 0.494 * DIFFUSE];
    pub const FIXTURE: [f32; 3] = HOLDER;
    /// A workholding device's body (a vise's base): painted iron, darker than its steel jaws.
    pub const VISE_BODY: [f32; 3] = [0.20 * DIFFUSE, 0.235 * DIFFUSE, 0.28 * DIFFUSE];
    /// A collet nut: the holder's steel a shade darker, so it reads apart from the body
    pub const NUT: [f32; 3] = [HOLDER[0] * 0.7, HOLDER[1] * 0.7, HOLDER[2] * 0.7];
    pub const PART: [f32; 3] = rgb(0x8FA6BF);
    pub const LEFTOVER: [f32; 3] = rgb(0xF08A24);
    pub const FAIL: [f32; 3] = rgb(0xF03A3A);
    pub const NO_VALUE: [f32; 3] = rgb(0x6B7078);
    /// A measured value's bands: too little, right, too much.
    pub const LOW: [f32; 3] = rgb(0x8E6BD8);
    pub const GOOD: [f32; 3] = rgb(0x46B55A);
    pub const HIGH: [f32; 3] = rgb(0xE5A23A);
    pub const OVER: [f32; 3] = rgb(0xE0453A);
    /// The cut stock's tints, by tool or op (in this order, then again: research/cam/sim/
    /// face-colors.md). Machined aluminium mixed 1:9 with five hues picked for colour-blind
    /// readers: every pair at least ΔE 11.6 (OKLab ×100) under protan, deutan and tritan
    /// simulation and 15 in normal vision, and at least 13 from the gouge's red under all four.
    /// Lit, they stay metal.
    pub const TINTS: [[f32; 3]; 5] = [
        rgb(0xEDCB70),
        rgb(0xA39AEC),
        rgb(0x7AE5D9),
        rgb(0xEC907A),
        // slate last: a part cut by one tool should not read as the selection's blue
        rgb(0x5F88A1),
    ];
    /// By surface: floor (straw), wall (slate), fillet or blend (salmon), freeform (lavender):
    /// the same five's hues, so one validated set.
    pub const FLOOR: [f32; 3] = TINTS[0];
    pub const WALL: [f32; 3] = TINTS[4];
    pub const BLEND: [f32; 3] = TINTS[3];
    pub const FREEFORM: [f32; 3] = TINTS[1];
}

/// A surface kind's tint and its words (the legend's).
pub fn surf_look(s: Surf) -> ([f32; 3], &'static str) {
    match s {
        Surf::Floor => (look::FLOOR, "Floor"),
        Surf::Wall => (look::WALL, "Wall"),
        Surf::Blend => (look::BLEND, "Fillet or blend"),
        Surf::Freeform => (look::FREEFORM, "Freeform"),
    }
}

/// The tint of tool or op number i (in order, then again).
pub fn tint(i: usize) -> [f32; 3] {
    look::TINTS[i % look::TINTS.len()]
}

/// A piece's colour.
pub fn colour_of(g: &Seg) -> [f32; 3] {
    match g.kind {
        Kind::Rapid | Kind::Change => look::RAPID,
        Kind::Plunge => look::PLUNGE,
        Kind::Link => look::LINK,
        Kind::Cut if g.arc.is_some() => look::ARC,
        Kind::Cut => look::CUT,
    }
}

fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
fn len(a: [f32; 3]) -> f32 {
    (a[0] * a[0] + a[1] * a[1] + a[2] * a[2]).sqrt()
}
fn f3(p: [f64; 3]) -> [f32; 3] {
    [p[0] as f32, p[1] as f32, p[2] as f32]
}

/// How the view sees the world: the eye, whether it is parallel (and then its direction), and
/// the size of a pixel at distance 1 (perspective) or anywhere (parallel).
#[derive(Clone, Copy, Debug)]
pub struct Eye {
    pub at: [f32; 3],
    pub forward: [f32; 3],
    pub parallel: bool,
    /// mm per pixel at distance 1 from the eye (perspective) or everywhere (parallel).
    pub mm_px: f32,
}

impl Eye {
    fn px(&self, p: [f32; 3]) -> f32 {
        if self.parallel {
            self.mm_px
        } else {
            len(sub(p, self.at)) * self.mm_px
        }
    }
    fn view(&self, p: [f32; 3]) -> [f32; 3] {
        if self.parallel {
            self.forward
        } else {
            sub(p, self.at)
        }
    }
}

/// A line from a to b `w` pixels wide, facing the eye.
pub fn ribbon(eye: &Eye, a: [f32; 3], b: [f32; 3], w: f32, c: [f32; 4], out: &mut Vec<WorldVert>) {
    let d = sub(b, a);
    let mid = [(a[0] + b[0]) * 0.5, (a[1] + b[1]) * 0.5, (a[2] + b[2]) * 0.5];
    let n = cross(d, eye.view(mid));
    let l = len(n);
    if l < 1e-12 {
        return;
    }
    let h = 0.5 * w * eye.px(mid) / l;
    let n = [n[0] * h, n[1] * h, n[2] * h];
    let p = [
        [a[0] - n[0], a[1] - n[1], a[2] - n[2]],
        [b[0] - n[0], b[1] - n[1], b[2] - n[2]],
        [b[0] + n[0], b[1] + n[1], b[2] + n[2]],
        [a[0] + n[0], a[1] + n[1], a[2] + n[2]],
    ];
    for k in [0, 1, 2, 0, 2, 3] {
        out.push(WorldVert { at: p[k], colour: c });
    }
}

/// What of the toolpath to draw.
pub struct PathShow<'a> {
    /// The setup shown: only its ops' paths (each setup has its own frame; another's drawn in
    /// this one's would float in the wrong place). None: every setup's.
    pub setup: Option<usize>,
    /// Per op: shown or not.
    pub ops: &'a [bool],
    pub rapids: bool,
    /// The time played: pieces before it bright, after it faint (None: all bright).
    pub upto: Option<f64>,
    /// Only what was played (hide what's ahead).
    pub played_only: bool,
    pub width: f32,
    /// A piece drawn wider (the move list's selection).
    pub picked: Option<usize>,
    /// Colour cutting pieces by a measured value instead of by kind (`Values`).
    pub values: Option<&'a Values>,
    /// The selected op: its feed moves drawn in the selection's blue.
    pub selected: Option<usize>,
}

/// A measured value per piece of the timeline (chip load, engagement, ..) and how it is
/// coloured: each piece's value as a fraction of its scale, mapped through the bands.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Values {
    /// What it is, and its unit (the legend's words).
    pub name: String,
    pub unit: String,
    /// Per piece (`Timeline::segs`): the value and the scale it is read against (None: no
    /// value, drawn grey).
    pub per_piece: Vec<Option<(f32, f32)>>,
    /// Bands of value / scale: upper ends, with each band's colour and word.
    pub bands: Vec<(f32, [f32; 3], String)>,
}

impl Values {
    /// The colour of a value against its scale.
    pub fn colour(&self, v: f32, scale: f32) -> [f32; 3] {
        let f = if scale > 0.0 { v / scale } else { v };
        self.bands
            .iter()
            .find(|b| f <= b.0)
            .or(self.bands.last())
            .map_or(look::CUT, |b| b.1)
    }
}

/// The toolpath's ribbons.
pub fn toolpath(tl: &Timeline, eye: &Eye, show: &PathShow, out: &mut Vec<WorldVert>) {
    let mut pts = Vec::with_capacity(64);
    for (i, g) in tl.segs.iter().enumerate() {
        if !show.ops.get(g.op as usize).copied().unwrap_or(true)
            || show
                .setup
                .is_some_and(|s| tl.ops.get(g.op as usize).is_some_and(|o| o.setup != s))
        {
            continue;
        }
        if g.kind == Kind::Rapid && !show.rapids {
            continue;
        }
        let ahead = show.upto.is_some_and(|t| g.t0 >= t);
        if ahead && show.played_only {
            continue;
        }
        let c = match show.values.filter(|_| g.kind != Kind::Rapid) {
            Some(vals) => match vals.per_piece.get(i).copied().flatten() {
                Some((v, sc)) => vals.colour(v, sc),
                None => look::NO_VALUE,
            },
            None if show.selected == Some(g.op as usize) && g.kind != Kind::Rapid => look::SELECTED,
            None => colour_of(g),
        };
        let alpha = if ahead { 0.28 } else { 0.95 };
        let w = if show.picked == Some(i) {
            show.width * 3.0
        } else {
            show.width
        };
        // the piece now playing: bright up to the tool, faint after
        let split = show
            .upto
            .filter(|t| *t > g.t0 && *t < g.t1())
            .map(|t| (t - g.t0) / g.dt.max(1e-12));
        pts.clear();
        g.points(5f64.to_radians(), &mut pts);
        let n = pts.len() - 1;
        for k in 0..n {
            let (a, b) = (f3(pts[k]), f3(pts[k + 1]));
            let al = match split {
                Some(u) if (k as f64 + 0.5) / n as f64 > u => 0.28,
                _ => alpha,
            };
            ribbon(eye, a, b, w, [c[0], c[1], c[2], al], out);
        }
    }
}

/// Baked light: a face's brightness by its normal (a light over the viewer's shoulder, a little
/// from above).
fn shade(c: [f32; 3], n: [f32; 3]) -> [f32; 4] {
    let l = [0.35f32, -0.45, 0.82];
    let ll = len(l);
    let d = (n[0] * l[0] + n[1] * l[1] + n[2] * l[2]) / ll;
    let k = 0.38 + 0.62 * d.max(0.0) + 0.12 * (-d).max(0.0);
    [c[0] * k, c[1] * k, c[2] * k, 1.0]
}

/// The baked light, for other drawers (the machine's bodies).
pub fn shade_pub(c: [f32; 3], n: [f32; 3]) -> [f32; 4] {
    shade(c, n)
}

fn quad(p: [[f32; 3]; 4], c: [f32; 4], out: &mut Vec<WorldVert>) {
    for k in [0, 1, 2, 0, 2, 3] {
        out.push(WorldVert { at: p[k], colour: c });
    }
}

/// How the stock is coloured.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StockColour {
    Material,
    /// Against the part: under-cut, in tolerance, gouge (display classes, never a verdict).
    Compare,
    /// Each cut face tinted by the tool that made it (uncut stock stays plain).
    ByTool,
    /// By the op that made it.
    ByOp,
    /// By the kind of surface the cut left: floor, wall, fillet or blend, freeform.
    BySurface,
}

impl StockColour {
    /// Tinted by who cut it or how (the marks), not by the material or the part.
    pub fn tinted(self) -> bool {
        matches!(
            self,
            StockColour::ByTool | StockColour::ByOp | StockColour::BySurface
        )
    }
}

/// The tint of a mark (column k's cut) in a tinted mode; `wall` for a column's side face (made
/// by the tool's side, whatever its top's surface). None: uncut, or not a tinted mode.
fn mark_tint(g: &ZMap, k: usize, mode: StockColour, wall: bool) -> Option<[f32; 3]> {
    let (op, tool, s) = g.mark_of(k)?;
    match mode {
        StockColour::ByTool => Some(tint(tool)),
        StockColour::ByOp => Some(tint(op)),
        StockColour::BySurface => Some(surf_look(if wall { Surf::Wall } else { s }).0),
        _ => None,
    }
}

/// A column's colour.
fn column_colour(g: &ZMap, part: Option<&PartMap>, k: usize, mode: StockColour, tol: f32) -> [f32; 3] {
    if mode.tinted() {
        // a gouge keeps its red over any tint
        if let Some(pm) = part
            && let Some((Compare::Gouge, _)) = compare(g, pm, k, tol)
        {
            return look::GOUGE;
        }
        return mark_tint(g, k, mode, false).unwrap_or(look::STOCK);
    }
    match (mode, part) {
        (StockColour::Compare, Some(pm)) => match compare(g, pm, k, tol) {
            Some((Compare::Gouge, _)) => look::GOUGE,
            Some((Compare::InTol, _)) => look::IN_TOL,
            Some((Compare::Under, d)) => {
                // deeper blue the more is left (to 5 mm)
                let f = (d / 5.0).clamp(0.0, 1.0) * 0.55 + 0.45;
                [look::UNDER[0] * f, look::UNDER[1] * f, look::UNDER[2] * f]
            }
            None => look::STOCK,
        },
        _ => look::STOCK,
    }
}

/// The stock's surface. Its top is a lit heightfield through the columns' corners, so the cut's
/// own shape (a ball's cusps, a stepover's marks, a contour's facets) shows in the light: each
/// corner is the mean of the columns around it that meet it smoothly (no more than `steep` apart,
/// chained), and its normal is the surface's slope there. Where the top is flat, columns of one
/// height and colour are merged into runs. Bottoms are runs; walls stand where neighbours do not
/// meet smoothly (a step, a wall of the part, the stock's sides).
pub fn stock(g: &ZMap, part: Option<&PartMap>, mode: StockColour, tol: f32, out: &mut Vec<WorldVert>) {
    stock_but(g, part, mode, tol, None, out);
}

/// `stock` with a hole: the columns [i0, j0, i1, j1) left out (where the detail window's finer
/// grid is drawn instead; its own sides close the hole).
pub fn stock_but(
    g: &ZMap,
    part: Option<&PartMap>,
    mode: StockColour,
    tol: f32,
    hole: Option<[usize; 4]>,
    out: &mut Vec<WorldVert>,
) {
    let (nx, ny, c) = (g.nx, g.ny, g.cell as f32);
    let x = |i: usize| g.x0 as f32 + i as f32 * c;
    let y = |j: usize| g.y0 as f32 + j as f32 * c;
    let out_of = |k: usize| {
        hole.is_some_and(|[i0, j0, i1, j1]| {
            let (i, j) = (k % nx, k / nx);
            i >= i0 && i < i1 && j >= j0 && j < j1
        })
    };
    // each column holds material (and is not in the hole), worked out once: asked ~20 times a
    // column below
    let holds: Vec<bool> = (0..nx * ny).map(|k| g.hi[k] > g.lo[k] && !out_of(k)).collect();
    let full = |k: usize| holds[k];
    // two columns more than this apart in height meet at a wall, not a slope: two cells (a 63°
    // slope and steeper) on the whole grid, at least 0.25 mm on a fine one (whose steep fillets
    // would otherwise be many tiny walls)
    let steep = (2.0 * c).max(0.25);
    let cols: Vec<[f32; 3]> = (0..nx * ny)
        .map(|k| column_colour(g, part, k, mode, tol))
        .collect();
    // the columns about corner (ci, cj) that meet column height h smoothly: their heights by
    // place (−x−y, +x−y, −x+y, +x+y), None where absent or not met
    // on a fine grid (the detail window's), the light reads a lightly smoothed surface (each
    // column the mean of the 3×3 about it that meet it smoothly): at a cell a pixel, the
    // stamps' sub-micron ripple would otherwise alias to speckle, while the cusps worth seeing
    // are ten cells and more apart. The surface itself stays where it is.
    let lit: Option<Vec<f32>> = (c < 0.06).then(|| {
        (0..nx * ny)
            .map(|k| {
                if !full(k) {
                    return g.hi[k];
                }
                let (i, j) = ((k % nx) as isize, (k / nx) as isize);
                let (mut sum, mut n) = (0.0, 0.0);
                for dj in -1..=1 {
                    for di in -1..=1 {
                        let (a, b) = (i + di, j + dj);
                        if a < 0 || b < 0 || a >= nx as isize || b >= ny as isize {
                            continue;
                        }
                        let q = b as usize * nx + a as usize;
                        if full(q) && (g.hi[q] - g.hi[k]).abs() <= steep {
                            sum += g.hi[q];
                            n += 1.0;
                        }
                    }
                }
                sum / n
            })
            .collect()
    });
    // the columns about corner (ci, cj) that meet column height h smoothly: their heights by
    // place (−x−y, +x−y, −x+y, +x+y), None where absent or not met
    let about = |ci: usize, cj: usize, h: f32| -> [Option<f32>; 4] {
        let mut v = [None; 4];
        for (q, (di, dj)) in [(0, 0), (1, 0), (0, 1), (1, 1)].into_iter().enumerate() {
            let (i, j) = (ci + di, cj + dj);
            if i >= 1 && j >= 1 && i <= nx && j <= ny {
                let k = (j - 1) * nx + (i - 1);
                if full(k) {
                    v[q] = Some(g.hi[k]);
                }
            }
        }
        // chained from h: each joins if within `steep` of one already in
        let mut inn = [false; 4];
        let mut grew = true;
        while grew {
            grew = false;
            for q in 0..4 {
                if inn[q] {
                    continue;
                }
                if let Some(z) = v[q]
                    && ((z - h).abs() <= steep
                        || (0..4).any(|p| inn[p] && v[p].is_some_and(|w| (w - z).abs() <= steep)))
                {
                    inn[q] = true;
                    grew = true;
                }
            }
        }
        std::array::from_fn(|q| v[q].filter(|_| inn[q]))
    };
    // a corner's height and normal for a column of height h; on a fine grid the slope is the lit
    // (smoothed) surface's, from the same columns
    let corner = |ci: usize, cj: usize, h: f32| -> (f32, [f32; 3]) {
        let v = about(ci, cj, h);
        let (sum, n) = v.iter().flatten().fold((0.0, 0), |a, z| (a.0 + z, a.1 + 1));
        let m = if n > 0 { sum / n as f32 } else { h };
        let (dx, dy) = match &lit {
            None => {
                let z = |q: usize| v[q].unwrap_or(m);
                (
                    (z(1) + z(3) - z(0) - z(2)) / (2.0 * c),
                    (z(2) + z(3) - z(0) - z(1)) / (2.0 * c),
                )
            }
            Some(l) => {
                let k = |q: usize| {
                    let (di, dj) = [(0, 0), (1, 0), (0, 1), (1, 1)][q];
                    (ci + di - 1) + (cj + dj - 1) * nx
                };
                let (ls, ln) = (0..4)
                    .filter(|&q| v[q].is_some())
                    .fold((0.0, 0.0), |a, q| (a.0 + l[k(q)], a.1 + 1.0));
                let ml = if ln > 0.0 { ls / ln } else { h };
                let z = |q: usize| if v[q].is_some() { l[k(q)] } else { ml };
                (
                    (z(1) + z(3) - z(0) - z(2)) / (2.0 * c),
                    (z(2) + z(3) - z(0) - z(1)) / (2.0 * c),
                )
            }
        };
        let l = (dx * dx + dy * dy + 1.0).sqrt();
        (m, [-dx / l, -dy / l, 1.0 / l])
    };
    for j in 0..ny {
        let mut i = 0;
        while i < nx {
            let k = j * nx + i;
            if !full(k) {
                i += 1;
                continue;
            }
            let (h, col) = (g.hi[k], cols[k]);
            let cs = [(i, j), (i + 1, j), (i + 1, j + 1), (i, j + 1)].map(|(a, b)| corner(a, b, h));
            let flat = cs.iter().all(|(z, n)| *z == h && n[2] == 1.0);
            if !flat {
                let p = |q: usize, a: usize, b: usize| [x(a), y(b), cs[q].0];
                let v = [p(0, i, j), p(1, i + 1, j), p(2, i + 1, j + 1), p(3, i, j + 1)];
                for q in [0, 1, 2, 0, 2, 3] {
                    out.push(WorldVert {
                        at: v[q],
                        colour: shade(col, cs[q].1),
                    });
                }
                i += 1;
                continue;
            }
            // a flat run: columns of this height and colour whose corners are flat too
            let mut e = i + 1;
            while e < nx {
                let o = j * nx + e;
                if !(full(o) && g.hi[o] == h && cols[o] == col) {
                    break;
                }
                let cs = [(e + 1, j), (e + 1, j + 1)].map(|(a, b)| corner(a, b, h));
                if !cs.iter().all(|(z, n)| *z == h && n[2] == 1.0) {
                    break;
                }
                e += 1;
            }
            let (x0, x1, y0, y1) = (x(i), x(e), y(j), y(j + 1));
            quad(
                [[x0, y0, h], [x1, y0, h], [x1, y1, h], [x0, y1, h]],
                shade(col, [0.0, 0.0, 1.0]),
                out,
            );
            i = e;
        }
    }
    // bottoms: runs of one bottom height
    for j in 0..ny {
        let mut i = 0;
        while i < nx {
            let k = j * nx + i;
            if !full(k) {
                i += 1;
                continue;
            }
            let l = g.lo[k];
            let mut e = i + 1;
            while e < nx && full(j * nx + e) && g.lo[j * nx + e] == l {
                e += 1;
            }
            let (x0, x1, y0, y1) = (x(i), x(e), y(j), y(j + 1));
            quad(
                [[x0, y0, l], [x0, y1, l], [x1, y1, l], [x1, y0, l]],
                shade(look::STOCK, [0.0, 0.0, -1.0]),
                out,
            );
            i = e;
        }
    }
    // walls: between each column and its +x / +y neighbour (or the grid's edge), the part of one
    // column's interval the other lacks
    let wall = |out: &mut Vec<WorldVert>,
                k: usize,
                other: Option<usize>,
                p0: [f32; 2],
                p1: [f32; 2],
                n: [f32; 3]| {
        let (l, h) = (g.lo[k], g.hi[k]);
        if !full(k) {
            return;
        }
        let (ol, oh) = match other {
            Some(o) if full(o) => (g.lo[o], g.hi[o]),
            _ => (h, h),
        };
        let plain = shade(look::STOCK, n);
        // the face of this column standing above its neighbour was made by the cut that lowered
        // the neighbour (or cut through it): that cut's tint, as a wall
        let cut = other
            .filter(|_| mode.tinted())
            .and_then(|o| mark_tint(g, o, mode, true))
            .map_or(plain, |c| shade(c, n));
        let mut band = |a: f32, b: f32, col: [f32; 4]| {
            if b > a {
                quad(
                    [
                        [p0[0], p0[1], a],
                        [p1[0], p1[1], a],
                        [p1[0], p1[1], b],
                        [p0[0], p0[1], b],
                    ],
                    col,
                    out,
                );
            }
        };
        if other.is_some_and(full) {
            band(oh.max(l), h, cut);
            band(l, ol.min(h), plain);
        } else {
            band(l, h, cut);
        }
    };
    for j in 0..ny {
        for i in 0..nx {
            let k = j * nx + i;
            // +x side: this column's part not in the neighbour's, facing +x; and the neighbour's
            // part not in this one, facing −x
            // neighbours that meet smoothly, top and bottom (a fine grid's columns, interpolated
            // from the whole grid's, differ a little at the bottom too), have no wall between
            let same = |o: usize| {
                full(o) == full(k) && (g.lo[o] - g.lo[k]).abs() <= steep && (g.hi[o] - g.hi[k]).abs() <= steep
            };
            let right = (i + 1 < nx).then_some(k + 1).filter(|&r| !same(r));
            let edge_x = i + 1 == nx;
            if right.is_some() || edge_x {
                wall(
                    out,
                    k,
                    right,
                    [x(i + 1), y(j)],
                    [x(i + 1), y(j + 1)],
                    [1.0, 0.0, 0.0],
                );
            }
            if let Some(r) = right {
                wall(
                    out,
                    r,
                    Some(k),
                    [x(i + 1), y(j + 1)],
                    [x(i + 1), y(j)],
                    [-1.0, 0.0, 0.0],
                );
            }
            if i == 0 {
                wall(out, k, None, [x(0), y(j + 1)], [x(0), y(j)], [-1.0, 0.0, 0.0]);
            }
            let up = (j + 1 < ny).then_some(k + nx).filter(|&u| !same(u));
            if up.is_some() || j + 1 == ny {
                wall(
                    out,
                    k,
                    up,
                    [x(i + 1), y(j + 1)],
                    [x(i), y(j + 1)],
                    [0.0, 1.0, 0.0],
                );
            }
            if let Some(u) = up {
                wall(
                    out,
                    u,
                    Some(k),
                    [x(i), y(j + 1)],
                    [x(i + 1), y(j + 1)],
                    [0.0, -1.0, 0.0],
                );
            }
            if j == 0 {
                wall(out, k, None, [x(i), y(0)], [x(i + 1), y(0)], [0.0, -1.0, 0.0]);
            }
        }
    }
}

/// The tool at tip position p: each body of its profile revolved (cutter, shank, holder).
pub fn tool(shape: &Shape, p: [f64; 3], fail: bool, out: &mut Vec<WorldVert>) {
    let seg = 32;
    for (bi, b) in shape.bodies.iter().enumerate() {
        let base = match b.part {
            Part::Cutter => look::CUTTER,
            Part::NonCutting if bi + 1 == shape.bodies.len() && shape.bodies.len() > 2 => look::HOLDER,
            Part::NonCutting => look::SHANK,
        };
        let base = if fail { look::FAIL } else { base };
        let prof = profile(b);
        for w in prof.windows(2) {
            let (q0, q1) = (w[0], w[1]);
            if q0 == q1 {
                continue;
            }
            // the band's outward normal in (ρ, z)
            let (dr, dz) = (q1[0] - q0[0], q1[1] - q0[1]);
            let nl = (dr * dr + dz * dz).sqrt();
            let (nr, nz) = (dz / nl, -dr / nl);
            for k in 0..seg {
                let (t0, t1) = (
                    std::f64::consts::TAU * k as f64 / seg as f64,
                    std::f64::consts::TAU * (k + 1) as f64 / seg as f64,
                );
                let at = |q: [f64; 2], t: f64| -> [f32; 3] {
                    [
                        (p[0] + q[0] * dmath::cos(t)) as f32,
                        (p[1] + q[0] * dmath::sin(t)) as f32,
                        (p[2] + q[1]) as f32,
                    ]
                };
                let tm = 0.5 * (t0 + t1);
                let n = [
                    (nr * dmath::cos(tm)) as f32,
                    (nr * dmath::sin(tm)) as f32,
                    nz as f32,
                ];
                quad(
                    [at(q0, t0), at(q0, t1), at(q1, t1), at(q1, t0)],
                    shade(base, n),
                    out,
                );
            }
        }
    }
}

/// A box, shaded.
pub fn solid_box(lo: [f64; 3], hi: [f64; 3], c: [f32; 3], out: &mut Vec<WorldVert>) {
    let (a, b) = (f3(lo), f3(hi));
    let v = |x: bool, y: bool, z: bool| {
        [
            if x { b[0] } else { a[0] },
            if y { b[1] } else { a[1] },
            if z { b[2] } else { a[2] },
        ]
    };
    let faces: [([[bool; 3]; 4], [f32; 3]); 6] = [
        (
            [
                [false, false, true],
                [true, false, true],
                [true, true, true],
                [false, true, true],
            ],
            [0.0, 0.0, 1.0],
        ),
        (
            [
                [false, false, false],
                [false, true, false],
                [true, true, false],
                [true, false, false],
            ],
            [0.0, 0.0, -1.0],
        ),
        (
            [
                [true, false, false],
                [true, true, false],
                [true, true, true],
                [true, false, true],
            ],
            [1.0, 0.0, 0.0],
        ),
        (
            [
                [false, false, false],
                [false, false, true],
                [false, true, true],
                [false, true, false],
            ],
            [-1.0, 0.0, 0.0],
        ),
        (
            [
                [false, true, false],
                [false, true, true],
                [true, true, true],
                [true, true, false],
            ],
            [0.0, 1.0, 0.0],
        ),
        (
            [
                [false, false, false],
                [true, false, false],
                [true, false, true],
                [false, false, true],
            ],
            [0.0, -1.0, 0.0],
        ),
    ];
    for (q, n) in faces {
        quad(q.map(|f| v(f[0], f[1], f[2])), shade(c, n), out);
    }
}

/// A box's twelve edges as ribbons (a leftover region, the stock outline).
pub fn box_edges(eye: &Eye, lo: [f64; 3], hi: [f64; 3], w: f32, c: [f32; 4], out: &mut Vec<WorldVert>) {
    let (a, b) = (f3(lo), f3(hi));
    let v = |x: bool, y: bool, z: bool| {
        [
            if x { b[0] } else { a[0] },
            if y { b[1] } else { a[1] },
            if z { b[2] } else { a[2] },
        ]
    };
    for (p, q) in [
        ((0, 0, 0), (1, 0, 0)),
        ((0, 1, 0), (1, 1, 0)),
        ((0, 0, 1), (1, 0, 1)),
        ((0, 1, 1), (1, 1, 1)),
        ((0, 0, 0), (0, 1, 0)),
        ((1, 0, 0), (1, 1, 0)),
        ((0, 0, 1), (0, 1, 1)),
        ((1, 0, 1), (1, 1, 1)),
        ((0, 0, 0), (0, 0, 1)),
        ((1, 0, 0), (1, 0, 1)),
        ((0, 1, 0), (0, 1, 1)),
        ((1, 1, 0), (1, 1, 1)),
    ] {
        let f = |t: (i32, i32, i32)| v(t.0 == 1, t.1 == 1, t.2 == 1);
        ribbon(eye, f(p), f(q), w, c, out);
    }
}

/// A marker: a small three-axis cross, `size` pixels.
pub fn marker(eye: &Eye, at: [f64; 3], size: f32, c: [f32; 4], out: &mut Vec<WorldVert>) {
    let p = f3(at);
    let h = 0.5 * size * eye.px(p);
    for d in [[h, 0.0, 0.0], [0.0, h, 0.0], [0.0, 0.0, h]] {
        let a = [p[0] - d[0], p[1] - d[1], p[2] - d[2]];
        let b = [p[0] + d[0], p[1] + d[1], p[2] + d[2]];
        ribbon(eye, a, b, size * 0.25, c, out);
    }
}

/// The part's triangles, flat shaded by their normals; `alpha` < 1 for a ghost.
pub fn part(tris: &[[[f64; 3]; 3]], alpha: f32, out: &mut Vec<WorldVert>) {
    for t in tris {
        let [a, b, c] = t.map(f3);
        let n = cross(sub(b, a), sub(c, a));
        let l = len(n);
        if l < 1e-12 {
            continue;
        }
        let mut col = shade(look::PART, [n[0] / l, n[1] / l, n[2] / l]);
        col[3] = alpha;
        for p in [a, b, c] {
            out.push(WorldVert { at: p, colour: col });
        }
    }
}

/// An sRGB colour as the renderer's linear one, with alpha.
pub fn lin(hex: u32, a: f32) -> [f32; 4] {
    let c = rgb(hex);
    [c[0], c[1], c[2], a]
}

impl Values {
    /// Values per (op, path, move of the posted path) laid onto the timeline's pieces: every
    /// piece of that move takes it.
    pub fn of_moves(
        tl: &Timeline,
        name: &str,
        unit: &str,
        bands: Vec<(f32, [f32; 3], String)>,
        value: &dyn Fn(usize, usize, usize) -> Option<(f32, f32)>,
    ) -> Values {
        Values {
            name: name.into(),
            unit: unit.into(),
            per_piece: tl
                .segs
                .iter()
                .map(|g| value(g.op as usize, g.path as usize, g.mv as usize))
                .collect(),
            bands,
        }
    }

    /// Values measured per feed move of an op's planned paths (forge-cam-quality's `MoveQ`:
    /// rapids and hole cycles skipped), laid onto the moves the simulation plays. `per_op(i)`
    /// gives op i's values as (path, value, scale) in move order. The played path is the posted
    /// one where a program posted it, which can differ from the planned one by rounding: the
    /// k-th feed move (line or arc) of a played path takes the k-th value of that path, and a
    /// path whose count of feed moves differs from its count of values is left grey (not
    /// measured) rather than coloured by a guess.
    pub fn of_feeds(
        cam: &forge_cam_lang::Cam,
        tl: &Timeline,
        name: &str,
        unit: &str,
        bands: Vec<(f32, [f32; 3], String)>,
        per_op: &dyn Fn(usize) -> Option<Vec<(usize, f32, f32)>>,
    ) -> Values {
        use forge_cam::ops::PMove;
        let mut at = std::collections::HashMap::new();
        for i in 0..cam.ops.len() {
            let Some(q) = per_op(i) else { continue };
            for (p, path) in cam.sim_paths(i).iter().enumerate() {
                let feeds: Vec<usize> = path
                    .moves
                    .iter()
                    .enumerate()
                    .filter(|(_, m)| matches!(m, PMove::Line { .. } | PMove::Arc { .. }))
                    .map(|(k, _)| k)
                    .collect();
                let vals: Vec<(f32, f32)> = q.iter().filter(|x| x.0 == p).map(|x| (x.1, x.2)).collect();
                if feeds.len() != vals.len() {
                    continue;
                }
                for (mv, v) in feeds.into_iter().zip(vals) {
                    at.insert((i, p, mv), v);
                }
            }
        }
        Self::of_moves(tl, name, unit, bands, &|op, path, mv| {
            at.get(&(op, path, mv)).copied()
        })
    }

    /// Chip thickness against the op's target feed per tooth: rubbing below half, overload
    /// above 1.25 (the quality measurement's own thresholds).
    pub fn chip_bands() -> Vec<(f32, [f32; 3], String)> {
        vec![
            (0.5, look::LOW, "rubbing (< 0.5 fz)".into()),
            (1.0, look::GOOD, "0.5 – 1 fz".into()),
            (1.25, look::HIGH, "1 – 1.25 fz".into()),
            (f32::INFINITY, look::OVER, "overload (> 1.25 fz)".into()),
        ]
    }

    /// Engagement angle (degrees, scale 1): light, half, heavy, slotting.
    pub fn engagement_bands() -> Vec<(f32, [f32; 3], String)> {
        vec![
            (30.0, look::LOW, "< 30°".into()),
            (90.0, look::GOOD, "30 – 90°".into()),
            (150.0, look::HIGH, "90 – 150°".into()),
            (f32::INFINITY, look::OVER, "> 150° (slotting)".into()),
        ]
    }
}

/// A tool body's profile as a polyline in (ρ, z), its arcs in short chords.
pub fn profile(b: &forge_cam_geom::tool::Body) -> Vec<[f64; 2]> {
    let mut prof: Vec<[f64; 2]> = vec![];
    for s in &b.chain {
        match *s {
            PSeg::Line { a, b } => {
                if prof.last() != Some(&a) {
                    prof.push(a);
                }
                prof.push(b);
            }
            PSeg::Arc { a, b, c, r, ccw } => {
                let a0 = dmath::atan2(a[1] - c[1], a[0] - c[0]);
                let mut a1 = dmath::atan2(b[1] - c[1], b[0] - c[0]);
                let tau = std::f64::consts::TAU;
                if ccw {
                    while a1 < a0 {
                        a1 += tau;
                    }
                } else {
                    while a1 > a0 {
                        a1 -= tau;
                    }
                }
                if prof.last() != Some(&a) {
                    prof.push(a);
                }
                for k in 1..=8 {
                    let t = a0 + (a1 - a0) * k as f64 / 8.0;
                    prof.push(if k == 8 {
                        b
                    } else {
                        [c[0] + r * dmath::cos(t), c[1] + r * dmath::sin(t)]
                    });
                }
            }
        }
    }
    prof
}
