# 3+2, 4th-axis indexing and 5-axis: the design (gaps-plan §1f, area O)

Written before code, as the plan asks. It states what exists, what each step adds, what it
certifies, and where the sources stop. The facts about the code are from main and the CAM-gaps
branches as of December 2026.

## 0. What exists

- **forge-machine** has:
  - rotary joints (`JointType::Rotary`, def.rs) with axis, pivot, range, `cyclic`, `tcp` and
    `preference`;
  - exact forward kinematics (`kin::pose`, `tip_in_part`), with `sin_cos_deg` exact at quarter
    turns;
  - interval kinematics (`kin::ipose`), which already encloses machine links over a span for the
    collision check (`collide::q_span`, `check_span`; verdicts Clear, Hit or Near).

  Rotary machine records exist:
  - table-table: Haas UMC-400 to 1000, Brother, Spinner U5, Hermle, DMU-50, Matsuura, Makino,
    DVF-5000, Mazak Variaxis, and generic-trunnion-bc;
  - head-table: Hurco VMX..SRTi;
  - head-head: none.
- **The reader** knows each machine's rotary letters (`gcode.rs` `rotary`). It reads SINUMERIK
  `TRAORI` with the rotaries held, solving the linear joints (`sim::traori_q`), and the
  programmable frames `AROT` and `TRANS` (siemens.rs, PGsl 12.2–12.3). It refuses `G43.4`
  (gcode.rs:977) and anything else outside its subset, including `G68.2`.
- **The 3+2 orientation solver** is `orient::solve`, on the parked branch `cam/three-plus-two`
  @8e829b2c (348 lines plus 207 lines of tests, not on main). It works as follows:
  - It solves Paden–Kahan subproblem 2 (Murray, Li and Sastry 1994, §3.2.2) for table-table,
    head-head and head-table chains.
  - It widens cyclic joints by whole turns and filters by range.
  - It verifies each solution through `tip_in_part`.
  - It chooses by `preference`, then by least tilt, then by least cyclic travel, and reports the
    rest as alternatives.
  - It refuses with a typed error: `Plane`, `Machine`, `Unreachable`, or `OutOfRange` naming the
    joint.
- **CAM:** setups have the 24 exact quarter-turn poses (`up:`, `spin:`, `forge_cam::pose`,
  `ForgeCam/Pose.lean`, batch B). The certifier works in a z-up setup frame:
  - `Move` is a translation (Line, Arc or Helix);
  - `Body` is a profile revolved about +z.

  G5 maps a posted position to the machine as sign·(p − origin + at), with no rotation.
- **forge-post** has no A, B or C words: `Rec` is XYZ only.

## 1. The line: what is certified and what is refused

The rules from batches A and B carry over unchanged:
- certification is never weaker;
- every code a post writes is cited from a source someone in the project has read;
- every posted program is read back by forge-machine's reader and checked on what it read.

Where a step cannot meet these rules, it is refused with the reason, as probing is.

## 2. Step 1: 3+2 and 4th-axis indexing (size L, after batch B)

**Built (batch C, 2026-12-01).** As designed, with these differences: `up:` takes an axis word, a
direction or a hole's axis (`f.bore`, exact from the part); a face picked in the view is not yet
taken. The setup's frame is the machine's own X, Y, Z at the rotary values, so `spin:` is the
rotaries' and refused on an indexed setup (the post-side rotation then needs no rotation of the
program's words); `at:` is computed (`rotary.at`, `rotary.at_traori`). SINUMERIK frames are posted
by a new native dialect, `sinumerik-840d`, not the ISO-mode `siemens` (which keeps `CYCLE800`
refused); its modulo C is indexed by DC (PGsl 8.3.4), which forge-machine's reader now reads. The
step-2 parts (simultaneous) stay design only. docs/cam.md "Indexed setups" is the user's view.

### 2.1 The language

A tilted setup is a setup, and its frame is the work plane. `up:` takes three forms:
- an axis word, as now;
- a direction, `up: dir(0, -0.5, 0.866)`;
- a face of the part, `up: base.side(plan.outline[2])`, meaning the face's outward normal.

`spin:` takes any angle. A pose that is a quarter turn stays exact, as it is today. Any other pose
is a **rotated pose**, described in §2.3.

The orientation on a named machine comes from the solver: `setup(.., machine: "haas-umc-750", up:
..)`. The setup's `rotary` result names the joint values chosen, such as "B 30°, C 90°", and the
alternatives. To pick another solution, write `rotary: (b: -30deg, c: 270deg)`. That value is
checked against the solver's solutions, and a value that does not put the tool along `up:` is
refused, with the solutions as fixes.

Several tilted setups on one fixture make one program: `program(.., setups: [top, side30])`. This
already works for quarter-turn setups. Between them, the post retracts and indexes (§2.4).

A machine with one rotary axis (`Kind::Vmc4`, a 4th axis) is the same with subproblem 1. It
reaches only the normals the axis can turn to; any other `up:` is refused as `Unreachable`, with
the nearest reachable normal.

### 2.2 The machine side

The orient solver comes onto main from @8e829b2c, together with its tests and a test for one
rotary axis. It stays in forge-machine and adds no crate.

G5 becomes the full chain. A posted position in the tilted frame goes through `kin` at the held
rotaries, where the linear joints are solved as `traori_q` already does. Two checks follow:
- **Overtravel** is checked on every joint, the rotaries included, against its range.
- **Collision** uses the existing machine check. It plays the posted program with the rotary links
  posed, so the part, the fixture and the stock as given ride on the table link.

The one new pair is the **index swing**. While the rotaries move, the tool is parked: retracted to
machine Z by `G53`, or the dialect's equivalent. The check is then:
- every machine body and the parked tool and holder, against the stock as given, the fixture and
  the table;
- over the rotary span, with `ipose`, as the machine bodies already are.

G2 and G3 do not cover a swing, because the move is not a translation of the tool relative to the
part. So a Near on a swing is a refusal, not the exemption that train 7's tool-against-fixture rule
gives. The fix the refusal offers is to retract further or to change the rotary order.

### 2.3 The certifier, and the rotated part

The certifier is unchanged. Each setup is still z-up in its own frame, and the setup's frame holds
the part posed into it.

A quarter turn maps the part exactly. A rotated pose cannot, because it would round. The plan is:
- The part, fixture and stock are rotated in floating point with `forge_math::dmath`.
- The rotation's error is bounded per point by interval arithmetic: ε, the largest distance
  between a computed point and its true image, over the part's bounding box, about 1e-12 mm for
  parts under a metre.
- Every gap the certifier requires grows by ε:
  - for G1 and G2, clearance + ε against the computed part;
  - for "the part is cut to", tolerance − ε.

**Lean.** `ForgeCam/Rotated.lean` holds the triangle-inequality lemma: if every point of the true
posed part is within ε of the computed one, and the tool keeps c + ε from the computed one, it
keeps c from the true one. It is stated over `Spec.swept` and `G1`/`G2`. The ε itself is an
interval computation in Rust. Lean does not model floating-point arithmetic, as with every other
check.

**Stock carried between setups.** `from:` carries the in-process stock:
- exactly under a quarter turn (batch B);
- under a rotated pose, as the box of the rotated stock, grown by ε. That holds more material than
  is there, never less, so it is safe.

G4, what is left, is not computed after a rotated pose, and the certification says so, as batch B
does for a part that is not 2.5D in the posed frame.

### 2.4 Posts: the three ways to reach a tilted frame

| Way | What the program says | Source | Read back | Step 1 |
|---|---|---|---|---|
| **Post-side rotation** | `G0 B30. C90.` to index, then XYZ already in machine coordinates at that pose, computed by the post from the machine record's pivots | A, B and C rotary words: RS274/NGC (LinuxCNC docs, readable). Each dialect cites its own words before it posts them; none does today | yes: the reader has each machine's rotary letters | **yes**: any control with rotary axes |
| **SINUMERIK frames** | `G0 B30 C90`, then `AROT` and `TRANS` | PGsl 840D sl 03/2013 §12.2–12.3 (S2 in research/cam/posts/siemens-native.json, read) | yes: siemens.rs reads AROT, and TRANS as a reset | **yes**, on `siemens` |
| `CYCLE800` | the swivel cycle with a swivel data record | PGZ 11/2006 (S3, read). The record lives in machine data that the program does not carry | taken as no motion, "not modelled" (docs/cam-machine.md:428) | **refused**: the result depends on machine data no record holds |
| Fanuc `G68.2` / `G53.1` | tilted work plane | no Fanuc manual read; [K] only (libraries-machines-posts-feeds.md:315) | refused (gcode.rs) | **refused**: no source |
| Haas `G254` / `G255` DWO | dynamic work offset | Haas's pages return 403; search snippets only [S] | refused | **refused**: no source |
| Heidenhain `PLANE SPATIAL` | tilted plane | [R post] only; the TNC manual is not yet read | Klartext is not read | **refused** |

**Post-side rotation** needs these facts about the machine:
- the work offset at the rotary centre, or where the machine record's pivot puts it;
- the rotaries' zero.

The machine record holds both, and they are cited there. The post computes machine XYZ through
the same `kin` the reader uses. So the reader's playback and the certifier's frame agree by
construction, and the round-trip test checks that they do.

forge-post gains:
- the optional words `a`, `b` and `c` on rapid records, for indexing only;
- the keys `rotary_words`, `index_retract` and `rotary_order`.

Each key is cited, and with `cite_required` an uncited key refuses, as the existing keys do.

**Refused ways.** Each refused way is a keyed dialect entry (`work_plane = "g68.2"`) that refuses
with:

"G68.2 is not posted: no source for its motion has been read; post-side rotation or SINUMERIK
frames reach the same plane."

That is the probing stance. Whoever reads the manual unblocks it with a cite and a reader rule.

### 2.5 The app

- **Setup dialog:** Up gains Face, picked in the view, and Direction. Spin becomes any angle.
- **Machine:** the chosen rotary values are shown in words, "B 30° · C 90° (or B −30° · C 270°)",
  and the alternatives are a dropdown.
- **Refusals** say why in the panel's words. For example, "Up (0, −0.5, 0.866) needs B −150°;
  the UMC-750's B reaches −35° to 120°", with the nearest reachable normal as a fix.
- **The simulation** draws the table posed and animates the index swing.
- **Shots:** desktop and web at both sizes, under docs/ux/STANDARD.md.

### 2.6 Tests and gates

- The orient tests carry over from @8e829b2c, plus tests for one rotary axis and for the language
  forms.
- A UMC-750 example, `examples/machined/tilted_cam.fg`, has a top setup and a 30° side setup in
  one program. It is certified and posted both ways, post-side and on `siemens` for the U5-620,
  and read back. G5 covers the rotaries, and the swing check runs.
- Refusals are tested:
  - out of range, naming the joint;
  - unreachable on a 4th axis;
  - a Near or Hit on a swing;
  - `G68.2`, `G254`, `CYCLE800` and `PLANE SPATIAL`, with the reason.
- The ε test: a rotated pose whose clearance is exactly c is refused. The same pose at c + 2ε
  passes.
- The CAM digest gains the tilted example. The speed gate is unaffected for 3-axis documents,
  because nothing new runs without a rotated pose.
- Lean: `Rotated.lean`, and G5 extended to rotary joints (`Machine.lean` `G5rt` over each joint's
  range).

## 3. Step 2: simultaneous 4- and 5-axis (size XL+, design only for now)

### 3.1 What changes

A move gains a tool-axis vector at each end. `Move` becomes `Move5 { from, to, axis_from,
axis_to }`, with the axis interpolated as the control does it. The control's interpolation is
part of the source:
- under TCP, the tool tip is linear in XYZ;
- the joints are what the control's kinematics solve.

Under RTCP the program states the tip and the axis. Without it, the program states joints, and
the tip path is not linear.

### 3.2 Certification: the swept volume of a turning tool

The z-up `Body` cannot sweep a turning axis. The plan:
- Per segment, `kin::ipose` encloses the tool's frame over the joint interval. This is the
  enclosure the machine bodies already use.
- The tool's bodies, posed by that interval rigid motion, are bounded by their support functions,
  and the gap is bounded below against the part's exact distance field.
- If the bound does not clear, the segment is bisected. Past a depth limit it is a Near and a
  refusal. It is never assumed clear.

This is sound, and only conservative. It costs a refusal, never a gouge.

**Lean.** `ForgeCam/Swept5.lean` holds the enclosure lemma: a body swept by a continuous rigid
motion whose rotation and translation lie in an interval box stays inside the union of the boxes'
posed hulls. G1 and G2 follow when every hull's gap bound clears.

What the model does not reach is named: the control's float kinematics, and its look-ahead
smoothing. The latter is why `machine.lookahead` stays UNKNOWN on every record
(CAM-MACHINE.md:89).

### 3.3 Singularities

Near B = 0 on a B/C table, a small change in the tool axis needs a large C swing.
- A move whose axis passes within a cone of the singular direction is refused unless it is
  linearised, that is, split until each piece's C travel is under the record's limit.
- The cone's half-angle is a dialect or machine key, cited where a source gives one. Otherwise it
  defaults to 1°, said in the refusal.

### 3.4 Posts

| Way | Code | Source | Status |
|---|---|---|---|
| SINUMERIK `TRAORI` (TCP) | `TRAORI`, then XYZ and orientation as A3/B3/C3 or rotary words | the PGA (Job Planning) manual is needed. PGsl covers frames only, and PGA is not yet read | the reader handles TRAORI with the rotaries held (3+2) only; simultaneous TRAORI is **refused** until PGA is read |
| Fanuc `G43.4` / `G43.5` | TCP | [R post] / [K] only | **refused** |
| Haas `G234` TCPC | TCP | [S] only (403) | **refused** |
| Heidenhain `M128` / `FUNCTION TCPM` | TCP | [R post] only | **refused** |
| LinuxCNC TCP kinematics | kinematics switching (`switchkins`), not a G-code | LinuxCNC docs (open; not yet read for this) | the first candidate to read |
| No TCP: joints | A, B, C and XYZ as joints, with the tip path non-linear | the rotary words already cited | possible without new sources. The certifier then sweeps the joint-linear path, which §3.2 does |

So simultaneous 5-axis is possible without any new manual only as **joint-space posting**: the
certifier sweeps exactly what the machine does, a joint-linear move. TCP modes wait for a read
source, one per control.

### 3.5 Toolpaths

Swarf, multi-axis contour and tilted ball finishing come after the certifier can sweep them. The
freeform finishing of §1c in the gaps plan stays 3-axis until then.

## 4. Order

1. Bring `orient::solve` onto main, with its tests (forge-machine only).
2. The language and the rotated pose with ε, and `Rotated.lean`.
3. G5 over the rotaries and the swing check.
4. Posts: post-side rotation and SINUMERIK frames, with every other way keyed and refused.
5. The app, the shots and the UX OK.
6. Simultaneous: §3 waits. Each step is its own PR. Step 2 starts with joint-space posting and
   `Swept5.lean`.

## 5. What would unblock more

- A read Fanuc manual for `G68.2` and `G43.4`.
- Haas's `G254` and `G234` pages: their own site refuses automated reads.
- The Heidenhain TNC user manual, for `PLANE` and `M128`.
- The SINUMERIK PGA, for `TRAORI` orientation programming.

Each one turns a refusal into a post, through a cite and a reader rule.
