# CAM: machining documents

A machining document is a `.fg` file whose first statement is the bare name `machining`. It
names a part, a machine, tools, setups and operations. Every toolpath it makes is posted to NC
text, read back, and the path the text means is **certified** against the exact part:
- **gouge**: the cutter stays within `tol` of the part on cuts;
- **holder_collision**: the shank and holder keep `clearance` from the part and the stock;
- **rapid_clear**: rapids keep `clearance` from the part and the stock;
- **fixture_collision**: every body of the tool, the cutter too, keeps the fixture's clearance
  (default 1 mm) from the vise, on every move; with no workholding declared, from the support
  under the stock (the plane of the stock's bottom): nothing cuts below the stock;
- **axis_limit** (G5): every posted position within the machine's travel, joint by joint (the
  spindle's Z is the tip's plus the tool's length: stick-out and holder gauge), for a setup placed
  with `at:` (the work offset in machine coordinates); an unplaced setup has each axis's span
  checked against its travel, and the reply's warnings say the positions were not.
- **machine_collision** (G5, a setup placed with `at:` on a machine forge-machine defines): the
  posted program played on the machine, its bodies as their collision geometry (on a machine
  forgecad ships a maker's model of, each body's mesh grown by its measured sag where the host
  has the meshes, else its containing envelope; below), against the tool, its holder, the
  workholding and the stock as given; and the workholding seated on the table where the work offset puts it. A contact, or the
  device's base into the table, refuses the program (`MachineCollision`, `WorkholdingOffTable`,
  with where and a fix: for the table, the `at:` that seats it); a device above the table is a
  warning with the same fix. The tool against the stock and the vise is the exact checks' above,
  not this one's. A `grbl` program (tool lengths set by hand) is not played, and the reply says so;
  so does one whose check outruns its budget (the moves left unchecked, named).
  The reply says, per placed setup (`machines[]` in JSON, a line under the certification in text,
  the Setups chip and the simulation's Checks in the app), what the machine was checked against:
  "meshes, each grown 6.3 mm to hold the real surface between their facets", "containing envelopes (… the meshes are
  not here)" (the Setups chip: "certified · on envelopes"), or its record's bodies; per body in
  JSON (`geometry`: mesh, envelope, part, prims). Where a checked body leaves out part of the
  real machine (the shipped index's ledger, `uncontained`), it names those regions ("known
  uncontained machine regions: …"), and a plan whose tool, holder or workholding comes near one
  gets a warning: not checked, look at it in the simulation.
  The app offers the fixes: the work offset that seats the workholding, the setup's dialog.
- **machine_limit** (G5, runtime): every spindle speed (S) the posted text commands within the
  machine's `rpm` range, and every feed (F) at most its `max_feed`, as read back from the text
  (decided exactly: the posted integers against the limits scaled in outward-rounded arithmetic).
  Placed or not.

An operation whose checks are not all proven is **refused**, with the check that failed, where,
and a fix. A program is written only when every operation in it is certified. Every tool change is
preceded by Z to the machine's safe position (the dialect's `retract_home`: `G91 G28 Z0.` on
Fanuc and Haas, `G53 G0 Z0` on LinuxCNC; GRBL, which changes tools by hand, goes to the setup's clearance height in work coordinates and tells the operator to set Z for the new tool).

```
forgecad cam F.fg [--json] [-o PROGRAM]     the reply, and the program if released; exit 0 certified
                                             in full, 3 released but certified except G5 or G4 (a setup
                                             not placed with `at:`), 1 refused
forgecad cam F.fg sheet -o SHEET.html        the setup sheet
forgecad cam F.fg certify [--strict] [--json] the whole document as a release gate (forgecad.certify/1)
```

`certify` is for CI and releases: every op certified on what its posted text means, every
program posted and read back, a turning document with the exact in-process stock and its
leftover (`cam F check`), and each milling setup's posted program run on its machine
(forge-machine: travel, feeds, every pair of bodies through every move, the program read in
inches when it is posted in them). Every violation is an entry (`rule`, `at`, `what`): a refused
op, a program not posted or not read back, a machine collision. What was not checked is listed
and never counted as passed: a setup with no `at:` (the machine run's placement is the
simulation's own, so its contacts are not judged), a program the machine cannot run (the
certification is then "… except the machine run"), and a tool body near the stock as first given
(a superset; G2 and G3 decide every tool body against the in-process stock, proven). Exit 0: no
violation and certified in full; 3: no violation, certified in part (`--strict` makes it 1); 1: a
violation; 2: the document could not be read. `tools/ci/cam-certify.sh` runs it over every shipped
example (and `forgecad machine` over every setup in examples/machine) against
`examples/CERTIFY.txt`, in CI (`cam-certify.yml`).
The document layer is `interface/forge-cam-lang` (`forge_cam_lang::run`); forge-lang itself only
gains `hole_view`, so a part's build links and runs none of CAM.
Over MCP the tool is `cam` (`file`, and `what: sheet`).

## The document

```
machining
shared tol = 0.01
f     = part("flange.fg", group: "N")          # the part; its ISO 513 material group (P M K N S H)
m     = machine("generic-vmc3")
t1    = tool("flat-10", t: 1, stickout: 32, holder: "bt40-er32")
op1   = setup(f, machine: m, stock: box(margin: (3, 3, 2)), origin: "top-center", tol: tol)
skim  = facing(op1, tool: t1, to: 18, step: 1)
top   = clear(op1, tool: t1, from: 18, to: 12, step: 3, stepover: 4)
prof  = contour(op1, tool: t1, side: "outside", from: 12, to: -0.5, step: 4)
bore  = pocket(op1, f.bore_h, tool: t1, stepover: 2.5, step: 3)
bolts = drill(op1, f.bolts, plan: "auto")
prog  = program(op1, post: "fanuc", number: 1001)
```

| built-in | arguments |
|---|---|
| `part(FILE, group:)` | a part file beside the document; `group` (default `N`) picks the cutting data |
| `machine(NAME)` | from the library (`generic-vmc3`, `generic-router`, or the project's) |
| `tool(ID, t:, stickout:, holder:)` | a library tool, its T number, stick-out (tip to holder nose), holder |
| `setup(PART, machine:, stock:, origin:, wcs:, at:, tol:, clearance:, clear:, retract:, fixture:, from:, up:, spin:, rotary:)` | `up: "-y"` sets the part on its side: the part's axis named (`"+x"`, `"-x"`, `"+y"`, `"-y"`, `"+z"`, `"-z"`) points up the spindle, and `spin: 90` turns it a quarter turn about that axis (counter-clockwise from above; multiples of 90). On a machine with rotary axes, `up:` (an axis word, a direction or a hole's axis) and `rotary:` index the setup instead (see Indexed setups). The part's body is rotated exactly (each coordinate moved or negated, never rounded) and checked as before, its holes and box with it, so the origin keywords, `stock: box(..)` margins and `at:` are taken in the posed frame. A model height or a chain must be horizontal there. After `from:`, the stock the earlier setup left is carried exactly when the pose keeps the up axis or reverses it; after a side turn only its box is carried (more material than is there, never less: verify/forge-cam Pose.lean). `from:` a posed setup needs its own `up:`. What is left (G4) is not computed for a part that is not 2.5D in the posed frame, and the certification says so. `stock: box(margin: (x, y, z), below: b)` (b mm of stock under the part, default 0) or `box(min:, max:)`, a bar `cylinder(d:, margin: (radial, above), below:)` or a tube `tube(d:, id:, margin:, below:)` along z about the part's centre (no `d:`: the part's farthest reach plus the radial margin), or the stock as its own part file `solid("blank.fg")` (a prism along z, in the part's frame); a shaped stock must hold the part, shown band by band between its flat faces (exact booleans), or the setup is refused; `origin: "top-center"`, `"top-corner"` or `(x, y, z)` in the part's frame; heights above the stock top; `from: SETUP`: the part turned over about x, starting from the stock that setup provably left (turned) |
| `vise(NAME, across:, clamp:, parallel:, clearance:)` | a library vise (`generic-vise-150`, `generic-vise-100`) closed on the stock along `across` (`"x"` or `"y"`), gripping `clamp` mm of it, on parallels `parallel` wide (default 6); `clearance` default 1. Each milling op in it is checked held (G8): the vise's friction at both jaws, 2 × μ × its record's `clamp_force` with μ = 0.1 (half of dry steel's on aluminium or steel), must be at least twice the op's peak tangential cutting force (2 M / D at its resolved torque M and tool diameter D); not held refuses the op, with the fix, and a record with no clamp force says "not checked" (the op's `held` in the reply) |
| `soft_jaw(vise(NAME, across:), blank:, from: SETUP, grip:, fit:, tool:, relief: "corners", min_contact:)` | soft jaws cut to what `from:` left, turned over, `grip` deep: the pocket is the opening of that outline by `tool`'s radius, grown by `fit` (default 0.02), with a relief of radius r + fit at each corner if asked. Refused unless what `from:` left seats in the pocket (exactly), the seat is at least `min_contact` mm² (default a quarter of the largest section), the blank keeps 3 mm of wall and the part stands more than the fixture clearance above the jaws. The value is a part (the jaws closed, pocketed: `setup(jaws, ..)` cuts them, held by the vise) and a fixture (`setup(f, from: op1, fixture: jaws)`) |
| `facing(SETUP, tool:, to:, step:, leave_axial:)` | zig-zag over the stock down to `to` |
| `clear(SETUP, tool:, from:, to:, step:, stepover:, leave:, leave_axial:, ramp:)` | everything between the stock outline and the part's section, as offset passes |
| `adaptive(SETUP, tool:, from:, to:, step:, engagement:, step_length:, leave:, sweep:, passes:)` | **opt-in, never the default**: roughing around the part (clear's region) with the radial engagement held under one cap (`engagement`, degrees, default 60) by simulating the cleared area step by step, so the full flute can cut at a steady load. Passes are one-direction peels within 75° of `sweep` (degrees from +x), or with `passes: "two_way"` a zigzag across the sweep; a pass curves no tighter than the tool's radius. Where a sweep stops with material left away from the walls, the level is swept again from the other directions; anything still left is reported as a warning. Links stay at depth where the cleared area allows (straight, back along the pass, or through the cleared area) and run at a link feed just under the machine's limit; else a hop over the material (below). Then plain offset rings where material is left, and a wall pass. Closed pockets are not offered (use `pocket`). **It reduces and steadies tool load. On deep open levels (≥ 2 D) it was faster than clear on our jerk-limited benchmark, round a boss and in an open slot, in steel (20–56 %) and aluminium (6–54 %); round several islands it was slower (22–70 %), and on shallow levels too** (table below). Check cycle time on your machine. The voids it claims are only cells provably inside the tool's flat end's sweep |
| `contour(SETUP, tool:, side:, from:, to:, step:, leave:, leave_axial:, direction:, finish:, finish_step:, spring:, lead:, lead_radius:, lead_sweep:, lead_length:, entry:, overlap:, tabs:, comp:, wear:, chain:, tab_spacing:, tab_at:, tab_width:, tab_height:, tab_shape:)` | the part's outline (`side: "outside"`) or its holes (`"inside"`) at the section, or with `chain: chain(PART, "EDGES")` a closed loop of the part's own edges: lines and arcs in one horizontal plane, named by the part's expression (`edges(of: boss)`, `'` for a quote) or by their handles as picked in the viewport or listed by `forgecad query F edges ..`; the chain's height is the default `to:`, and an open, branching or tilted chain is refused, said where. `comp: "wear"` posts the same tool-centre path under cutter radius compensation (G41 with the tool's number as D for climb, G42 for conventional; `"inverse_wear"` the other side), on before each loop's lead-in line and off (G40) before its lead-out's last, so the control adds only what its wear register holds, at most `wear:` (default 0.1 mm). It needs a lead whose line is longer than the wear (`lead: "line"`, or `lead: "arc", lead_length:`), no tabs, and a post that cites compensation (fanuc, from NIST IR 6556; linuxcnc); others refuse it. It is certified as posted, and again with every body grown by what the register can move it (the cutter by 2 × wear, the rest by the wear) against the in-process stock and the workholding (verify/forge-cam Comp.lean). `comp: "control"` (the part's edge posted, the control offsetting by the whole radius) is refused: that path would be the control's to compute. |
| `pocket(SETUP, PART.HOLE, tool:, stepover:, step:, leave:, leave_axial:, ramp:)` | a hole feature's circle, to its depth |
| `pocket(SETUP, tool:, from:, to:, stepover:, step:, leave:, leave_axial:, ramp:)` | every hole and slot of the part's section between the heights, each less the part's section there (islands standing in it, a boss in a well, are kept: examples/machined/well_island_cam.fg) |
| `slot(SETUP, PART.SKETCH, tool:, depth:, step:, from:, ramp:)` | an end mill (flat or bull) along the sketch's lines, arcs and circles (not construction), on a plane facing +z, in levels down to `depth`: the groove the tool's width, modelled in the part (G1 against the part). `ramp: DEG` enters along each curve's first line, back and forth at that angle from the level above; else a plunge. The stock records each curve's band of the tool's radius as cleared (above the corner radius for a bull). examples/machined/slot_plate_cam.fg |
| `engrave(SETUP, PART.SKETCH, tool:, depth:, step:, from:, offset:, axial_offset:)` | the tool's tip along the sketch's lines, arcs and circles (not construction), on a plane facing +z, in levels down to `depth` below it. The groove must be in the model (G1 is checked against the part, never a blanket tolerance); the stock records each line's and circle's band of the tip's radius as cleared (a V tool clears more, so G4 may list the rest of the groove). Trace: `offset:` moves the tool off each curve to its left (> 0) or right (< 0) as it runs (a line along its normal, an arc or circle to the concentric radius; corners between curves are not joined), `axial_offset:` raises (> 0) or lowers the tip; `slot` takes both too. The moved path is certified against the part like any other |
| `thread_mill(SETUP, PART.HOLE, tool:, length:, passes:, spring:, hand:, starts:, lead:)` | a hole's recorded thread (`thread:`, or `screw:` with `fit: "tap"`), the model not carrying it: declares a cosmetic thread Δ per place (the ring from the bore to the major diameter over `length`, default the depth less two pitches), listed in the op's `removals`, and is certified against P ∖ Δ (never a blanket tolerance). Down the bore, in to the radius, up a helix of the pitch (G3: right hand), out. `passes: n` radial passes splitting the depth from the bore to the major evenly (default 1), `spring: n` the last again, `hand: "left"` climbs down from the top (G3), `starts: n` a helix of n pitches per turn once per start, each a pitch higher, `lead: "arc"` in and out on a half circle tangent to the helix (default `"line"`) |
| `bore(SETUP, PART.HOLE, tool:, pitch:, ramp:, finish_leave:, spring:, leave:, leave_axial:)` | helical bore of a round hole along −z: the tool's centre on the hole's radius less its own, down a helix of `pitch:` per turn (default a 3° ramp; or `ramp:` degrees, at most 30), G3 (climb), a full circle at the bottom, back to the axis, up. `finish_leave:` leaves that much for a second helix at the final radius; `spring: n` repeats it. The tool must be at least half the hole across (no core left), else refused with the fix (`pocket(..)` the hole). Certified against the part |
| `edge_break(SETUP, tool:, size:, tip_offset:, at:)` | chamfer/deburr of the part's top edges with a chamfer mill or spot drill of 30° to 150°: a chamfer `size` wide at half the tool's angle from the wall (45° for a 90° tool), its tip `tip_offset:` below the chamfer's bottom (default 0.2) so the flank, not the tip, cuts. The removal is declared (Δ, in `removals`) and the op certified against P ∖ Δ. In this phase: the part's top, over vertical walls; sharp corners between lines only |
| `drill(SETUP, PART.HOLE, plan: "auto")` | the plan from the hole feature: spot, drill (peck past 3 D), then its counterbore (a counterbore tool of its diameter, else the largest end mill under it pocketing the circle) or countersink (a countersink, chamfer or spot tool of its angle, plunged until the cone is its diameter at the mouth), tap for a thread; `plan: "drill"` leaves the thread (to `thread_mill`). A hole with an ISO class in the part (`hole(.., d: 6, fit: "H7")`) is drilled under size and reamed (a reamer of its size, G85). The pre-drill is the hole less the reaming allowance for its diameter (`[[ream_allowance]]`, or `allowance:` in mm on the diameter), and the drill is the library's nearest to it, within 0.1 of it and at least 0.1 under size. The reamer's speed and feed are its preset, else the group's `[[ream]]` row; a counterbore tool's are its preset, else the group's `[[counterbore]]` row. Each is in the op's `drilling` (roles `ream`, `counterbore`). With no data, the op is refused by name rather than run at a made-up feed; a plain hole of a dowel's size with no class is said. A blind hole with a flat floor is drilled with the drill's point on the floor; the ring that leaves is said |
| `zlevel(SETUP, tool:, leave:, from:, to:, step:, stepover:, area:, grid:)` | 3-axis roughing, offset clearing (not adaptive): at each level from `from` (the stock's top) down to `to`, `step` apart (and at the part's own top), the tool centres the drop-cutter leaves free on a CL grid `grid` apart, cleared by passes `stepover` apart (at most the tool's radius) from that region's boundary; `area: (x0, y0, x1, y1)` bounds the tool centres. Its flat bottom's sweep is recorded in the in-process stock |
| `parallel(SETUP, tool:, stepover:, angle:, sample:, leave:, area:, floor:)` | 3-axis finishing: zig-zag rows `stepover` apart at `angle` degrees, each dropped onto the part (samples at most `sample` apart, split until each move is proven) |
| `waterline(SETUP, tool:, from:, to:, step:, area:, grid:)` | constant-z contours where the tool's reach crosses each level (marching squares on a CL grid, each crossing by certified bisection) |
| `pencil(SETUP, tool:, area:, grid:, kink:, min_len:)` | along the CL surface's creases, where the tool touches two faces at once (the double-contact locus): concave corners and fillets tighter than the tool. `kink` in 1/mm (a CL second difference: a local minimum across a jump in slope of at least that), default 1/D; `min_len` drops shorter runs |
| `scallop(SETUP, tool:, cusp: \| stepover:, walls:, area:, from:, to:, grid:)` | constant stepover measured along the part: geodesic parallels, the level sets of the distance over the CL surface from the area's edge, or from walls steeper than `walls` degrees; `cusp:` derives the stepover |
| `rest(SETUP, tool:, after: TOOL, after_leave:, min:, cusp: \| stepover:, sample:, margin:, angle:, area:, grid:)` | parallel rows only where `after` (an earlier tool of any end: flat, ball, bull) left more than `min` (default 0.05) that this tool reaches, from the two cutters' lower envelopes; grown by `margin` |
| `steep_shallow(SETUP, tool:, cusp: \| (step:, stepover:), threshold:, overlap:, angle:, area:, from:, to:, grid:)` | waterlines where the surface is steeper than `threshold` (default 45°), parallel rows where it is shallower, each extended `overlap` over the other. With `cusp:` the step-down is d·sin θ and the stepover d·cos θ, d the largest spacing proven to leave at most that cusp, so the cusp holds on both sides of the threshold (on planes; curvature changes it to second order) |
| `spiral(SETUP, tool:, cusp: \| stepover:, center: (x, y), r0:, r1:, direction: "out" \| "in", area:, from:, to:)` | an Archimedean spiral about a point, `stepover` apart per turn, dropped onto the part |
| `radial(SETUP, tool:, cusp: \| stepover:, center: (x, y), r0:, r1:, area:, from:, to:)` | spokes about a point, at most `stepover` apart at `r1`, dropped onto the part |
| `ramping(SETUP, tool:, cusp: \| step:, slope_min:, area:, from:, to:, grid:)` | waterline-like passes that descend continuously from one level to the next (no step-down mark); with `cusp:` the step-down is proven at slopes down to `slope_min` (default 30°) |
| `flat(SETUP, tool:, cusp: \| stepover:, angle:, area:, from:, to:, grid:)` | the flat areas: the heights where the CL surface is flat (found and listed in the plan), each finished by rows at exactly that height where the tool stands on the face |

The 3-axis ops share the 2D ops' meaning of `step:`: the step-down (zlevel, waterline,
steep_shallow, ramping; `down:` is its old name, accepted until the next train with a warning;
both given is refused, and `parallel` refuses `step:`, which used to mean its sample spacing).
The finishing ops (parallel to flat) share: `leave:` (stock to leave), `floor:` (lowest
tip height), `sample:` (the spacing of the drop-cutter's samples along a pass), `stay:` (the longest link that stays down,
proven above the surface) and `lift:` (a lifted link's height over the surface); otherwise a
link retracts. Every move is certified like any op. With `cusp:` the reply's `finish` gives the
cusp asked, the cusp the spacing is proven to bound, the stepover, the step-down and the links
made. The ops from `pencil` to `flat` also take `fit:`, a chord tolerance in mm (default
0.25 × the setup's `tol`, at most half of it; `fit: 0` turns it off): each pass's points are
fitted into the longest lines and arcs (G2/G3 in xy, level) that stay within it of the pass, both
ways, and each piece is proven by the drop-cutter as a chord is before it is kept (forge-cam's
`fit`, shared with adaptive). The fit comes out of the path's tolerance, not the cusp: the passes
are draped within `tol` − `fit` above the surface (`steep_shallow`'s waterlines are left as the plain op's, unfitted), so a fitted path
keeps the plain op's `tol` and its spacing, and the cusp is the plain op's. The plan gives the
pieces made and their measured largest distance from the passes. `parallel` and `waterline` also take `fit:`, a chord tolerance in mm
(default 0.25 × the setup's `tol`, at most half of it; `fit: 0` turns it off): each run is fitted
into the longest lines and arcs (G2/G3 in xy, level) within it, both ways (forge-cam's `fit`), each
piece proven by the generator's own check (the cutter's clearance at −tol/2) before it is kept, no
arc below the radius at which the machine would slow on it. `zlevel`'s passes are exact offsets
already. `fit:` changes only the moves emitted for a run, never its pass spacing or how it is draped.
| `program(SETUP or [SETUPS], post:, number:, ops:)` | `fanuc`, `haas`, `linuxcnc`, `grbl` (default: the machine's control); `ops: OP` or `[OPS]` posts only those ops of its setups. Each op is certified on the stock every earlier op of its setup (and of the setup it continues) leaves, so those are posted first, by an earlier program or earlier in this one, or the program is refused with the fix; an op no program posts is not certified (`unposted`). `decimals:` and `feed_decimals:` set the program's number formats (the text is quantised, read back and certified at them), `coolant:` (`"flood"`, `"mist"`, `"through"`, `"off"`) every path's coolant, refused if the machine has none of it; an op's own `coolant:` (any milling op takes one) is over the program's. Any milling op takes `stop: "message"` (a program stop, M00) or `optional_stop: "message"` (M01, only with the control's optional-stop switch on) before it: spindle and coolant off, Z home, the message as a comment, the stop, then its tool called afresh; read back like any code and certified as before (a stop moves nothing: Stops.lean). An optional stop never counts as the stop between setups. A post that states no optional stop (haas) refuses it. `units: "inch"` posts lengths in inches and feeds in inch/min under the dialect's cited inch code (G20) at its inch decimals (fanuc 4 and 2); a dialect with no cited inch code (heidenhain) refuses it, with the fix `units: "mm"`. The inch text is quantised exactly (x · 10 / 254, ties to even), read back to mm exactly and certified like the mm one; an inch step coarser than a setup's `tol:` is a warning, since a cut exact in mm may then post past the tolerance and be refused. `split: "setup"`: one program per setup, named `PROGRAM/SETUP` and numbered on from `number:` (the reply's program has its `setup`). Several setups in one program: each runs in its own work offset (`setup(.., wcs: N)`, 0 = G54 to 5 = G59), written before its first tool, with the spindle and coolant off, Z home and a program stop (M00) before each setup but the first, for the refixture; two setups on one offset are refused (`SameWorkOffset`, with the free offset as the fix), as is a post with no work offsets or no program stop (`NoWorkOffsets`, `NoProgramStop`: post the setups apart). The text read back is checked to do all of this (`SetupSequence`). Every path is entered at its setup's clear height over its start and left at or above it, so the move from a tool change or the last path stays above everything; the clear height must be above the part, stock and workholding with the clearance (`LowClear`, with the fix). A rapid below that height is posted one axis at a time (a control's G00 may move each axis at its own rate), each leg certified; a canned cycle's traverse between holes below it is refused. `clearance:` (the setup's and a fixture's) is a length over 0 mm, `tol:` 0 to 0.5 mm (`BadLimit`). |

`ramp: DEG` (over 0, at most 30) enters each pass by a helix of half the tool's radius at that angle,
about the pass's start, where that disk lies in the tool centres' region (decided exactly); else
the pass is plunged. A helix is posted as G2/G3 with Z and checked as its arc swept over each
piece's heights (a superset), in closed form against prism faces; next to any other face it is
refused as undecided.

### Feeds and speeds are params

Every milling op (facing, clear, contour, pocket, slot, engrave, thread_mill, edge_break) and
every `tool(..)` takes these args; an op's value wins over its tool's (kernel/forge-tooling/src/resolve.rs):

| arg | unit | what |
|---|---|---|
| `vc:` or `rpm:` | m/min, rpm | cutting speed (at D_eff for a ball), or the spindle speed (wins) |
| `chip:`, `fz:` or `feed:` | mm, mm, mm/min | the peak chip to hold (thinned for ae < D/2); a feed per tooth used as given (not thinned); or the feed |
| `ap:` (= `step:`) | mm | axial depth per level (one of the two) |
| `ae:` (= `stepover:`) or `max_angle:` | mm, degrees | radial width (clear and pocket cut their stepover wide), or the largest engagement angle |
| `tilt:` | degrees | the tool's tilt toward the feed: a ball's contact moves out to D sin(α + tilt) |
| `plunge_feed:`, `ramp_feed:`, `lead_in_feed:` | mm/min | entry feeds (default 30%, 30%, 100% of the feed: labelled "no data behind it"). Posted today: the plunge feed (plunges and helical ramps) and the feed; `ramp_feed` and `lead_in_feed` are resolved and reported but not yet posted on their own (forge-cam's `Cut` carries two feeds) |
| `max_power:`, `max_torque:` | kW, N·m | limits: the feed (only the feed) is lowered to meet them; P ∝ fz^(1−mc), so exactly |
| `max_deflection:` | mm | the tool's tip deflection limit: the feed (only) is lowered to meet it. δ = F/(3E)[(L³ − b³)/I_shank + b³/I_flute] (stepped cantilever, derived), F = 2 Mc/D the mean tangential force at the tip, L the stick-out, b the flute length, E and the flutes' equivalent diameter from the substrate's cited `[[substrate]]` record; the holder and spindle taken rigid (their compliance not checked). Reported as `derived.deflection_mm` |
| `min_feed:`, `max_feed:` | mm/min | the feed range (engagement feed stays in it) |

Thread milling: the width is the thread's own engagement on its arc in the bore (concave arc,
feeds-speeds.md §2.3): cos φ = (r_b² − r_c² − r_t²)/(2 r_c r_t), r_b the bore, r_c = r_m − r_t the
centre path, held as the straight cut of the same angle (source `default`, said in the note); the
chip is held at the edge, and the centre is fed r_c/r_m of the edge's feed (plunge, ramp and
lead-in alike). A user `ae:`/`max_angle:` or programmed `fz:`/`feed:` is used as given.

Op classes (cutting.toml `[[op_class]]`, cited: medians of the makers' own rough and finish
columns against their slot column for the same tool, verify/feeds-vs-makers): a tool preset named
for the op's class (`N rough`, `P slot`, ...) is taken first, then a `general` one. With generic
data, slot and general hold the slot chip; finish holds 0.75× it; rough holds 1.466× it only where
engagement feed measures a sample engaged under 90° (ae < D/2): the op's static feed, which also
runs entries and unmeasured moves, keeps the slot chip.

Engagement feed (clear, pocket, contour, slot, facing; not when the user programmed `fz:`/`feed:`):
TOOLPATH-QUALITY's measurement on the in-process stock gives each FIXED-LENGTH sample (one tool
diameter) its engaged angle, ap and ae; the feed holds the resolved chip through radial thinning,
then is lowered (only the feed) so the sample's power and torque stay within `max_power:`,
`max_torque:` and the spindle's power at the rpm, inside [`min_feed:`, `max_feed:`]. Samples are
joined only at the same clamp, never by engagement band; no material-abrasion term.

The stock material is `part(.., material:)` (a forge-material name; stock is often not the
part's own record), else the part document's material. Its ISO 513 group is `part(.., group:)`,
else its `[[stock]]` record's in cutting.toml, else its family's class (steel P, stainless M,
iron K, aluminium and copper N, titanium S); nothing defaults. A `[[stock]]` record with measured
Kienzle rows (Ti-6Al-4V and C45: Klippel et al. 2022, CC BY 4.0) gives kc1.1/mc at the cut's speed
for power and torque. The tool's substrate (`material`: carbide, HSS, ...) picks the group's
speed column; cermet, ceramic, CBN and PCD have none, so the maker's preset or the user's speed
is needed; a coating moves no generic number (the maker's preset carries it). With no speed or
chip from any layer the op is refused, with the fix.

Plastics (forge-material family `plastic`) are group O: not an ISO 513 class, the makers' own
grouping. Its speed and chip by diameter are Harvey's plastics finisher sheet (acrylic, acetal,
nylon, PEEK ... unfilled), cited; no Kienzle data is published, so power and torque read `not
checked`, and no HSS speed (an HSS tool needs the user's speed). Plastics melt: supervise the speed.

**A tool with maker presets** uses them first: `Tool::preset_for_material` takes the maker's row
that names the part's stock material (its alloy in the maker's text, else its family pattern such
as 6xxx or C3xxxx; the slowest hardness class among equals), else `Tool::preset_for` the class's
representative ("<group> <class>"). A preset's fz is the maker's programmed feed at its own
stated width and depth, so its chip is fz·k(ae/D)·sin κ. The op's class (`Tool::class_for`): a
slot is slot; clearing, pocketing and facing rough; a contour at a finishing width (≤ 10% D, or
the tool's finish preset's ae where wider) finish, else rough; the rest general.

**A tool with no maker data** takes the **10th percentile (P10) of its class** from
kernel/forge-tooling/data/generic.toml (generated from the makers' cited rows by
verify/feeds-vs-makers, `cargo run -p feeds-vs-makers -- --generic`): a class is material group ×
material family (the part's forge-material family: N splits aluminium / copper, S titanium /
nickel) × hardness band (soft up to 98 HRB, 21–36 HRC, 36–50 HRC: the makers' printed classes,
an unmarked row counted soft; the part's from its record's cited hardness) × op class × maker tier (material-specific / general-purpose, an estimate from the
makers' product lines) × flutes × coating × helix band, written only with ≥ 10 rows from ≥ 2
makers; where the tool's class has fewer, the lookup opens helix, then tier, coating, flutes, op
class; the material (family, then hardness) is kept longest (the note names the class used). A part that names only its group
gets the whole group (in N, copper's speeds among them). P10, not the median, because the costs are asymmetric: too fast breaks tools, too
slow only costs time. Speed is the class's P10 speed; the chip is the class's P10 slot chip relative to
the group's slot chip at the diameter; a rough or finish op's factor is the class's own P10
op/slot chip ratio (else cutting.toml `[[op_class]]`). The value's `spread` (JSON below) gives the
class's min / P10 / P25 / median / max so the user can push up knowingly. Carbide only (every maker row
is); HSS and groups with no class use cutting.toml's group columns. The hold-out per maker (verify/feeds-vs-makers/REPORT.md) gives how often P10 is above a maker's
own number.

Each value is resolved in layers, each over the one before: `default` → `material` (the
stock's data, else its group in cutting.toml) → `library` (the tool's `[[tool.preset]]` for the group, with its cite) →
`user`. Then only two things lower a value, and both are reported with the reason:
`machine-clamped` (rpm range; max feed, held 1 mm/min under it) and `limited` (the user's own
limits). A user's value is never changed silently. Formulas (feeds.rs, with sources): chip thinning
hex = fz sin φ, φ = acos(1 − 2ae/D); the mean chip hm = fz (1 − cos φ)/φ for Kienzle's
kc = kc1.1 hm^(−mc); Pc = ap ae vf kc / 6e7 kW; Mc = Pc 30e3/(π n) N·m. Contact (feeds::contact): for ap < re (bull re, ball D/2), D_eff = D − 2re + 2√(re² − (re − ap)²) and the axial thinning sin κ = √(1 − (1 − ap/re)²) (a ball: D_eff/D, its width cut at D_eff); a tilted ball D_eff = D sin(min(α + tilt, 90°)), α = acos(1 − 2ap/D). Thinning together is capped at 3×: past it the chip is held under the target.

Checks per op: rpm (a clamp warns), power and torque against the machine's spindle curve at the
rpm (over: the op is refused, with the numbers), feed against the machine's maximum, the peak chip
against the tool's own chip (over: warns). Missing data is `not checked`, never a pass: no power
curve, an rpm outside the curve (no extrapolation), no kc data for the material, no maximum feed,
no tool data.

Drilling (`drill(..)`: spot and drill) is its own model, forge_tooling::resolve::drilling: `vc:`|`rpm:`,
`f:` (mm/rev)|`feed:` (mm/min), `peck:` (mm, 0 none), `max_power:`, `max_torque:` on the op. Layers:
the group's `[[drill]]` row for the drill's substrate (cutting.toml: vc and the feed per rev by
diameter, each row one maker's cited series held for the substrate: Guhring 5510 carbide and 651
HSS, OSG EX-SUS-GOLD HSS for N and M) → the drill's own preset (its maker's vc and mm/rev) → the user.
Sandvik's drilling formulas: n = 1000 vc/(π Dc), vf = fn n, Q = Dc fn vc/4, Pc = fn vc Dc kc/240e3,
Mc = Pc 30e3/(π n), kc at (fn/z) sin κr. Peck: the user's, else PMPA's schedule (Cribsheet #116: peck past 3–4 D; 3.5 D, 2 D, then 1 D),
held at its 1 D for every peck from 3 D (one G83 Q; errs slow). A spot drill borrows the twist-drill row at the diameter it cuts
to (said; no spot data read). Reply: ops[].drilling[] {role, tool, values, derived, checks}. Taps (`drill(.., plan: "auto")` on a threaded hole) run at `tap_vc:`|`tap_rpm:`, else the
tap's preset, else the group's `[[tap]]` row (OSG A Brand cut-tap tables, List 16505/16515: the low
end of the slower list; none for S or H), clamped to the machine; the feed is the pitch per
revolution. Reply rows: role spot | drill | tap.

`leave:` is the radial stock to leave (on walls: each pass's offset grows by it) and
`leave_axial:` the axial stock (on floors: the op's lowest level, `to:` or a hole's depth, is
raised by it), both default 0, either may be negative; `facing`, `clear`, `contour` and `pocket`
take `leave_axial:`, the others refuse it. G4 grows the part by the larger of the two.

A contour's `direction:` is `"climb"` (the part on the tool's right, with the spindle M03) or
`"conventional"` (default climb, as pockets and clearing are). `finish: n` (default 1) cuts n radial passes at each level,
`finish_step:` apart (default a tenth of the tool's diameter), the last at the contour's own offset;
`spring: n` (default 0) repeats the last pass n times. Only `contour` takes these and the leads below.

A contour's leads (Fusion's Linking tab): `lead: "arc"` joins each loop at each level on a
circular arc tangent to it (G1-continuous) of `lead_radius:` (default half the tool's diameter)
through `lead_sweep:` degrees (default 90, at most 180), preceded by a tangent line of
`lead_length:` (default 0), and leaves it the same way; `lead: "line"` is the tangent line alone
(`lead_length:`, default half the tool's diameter). Leads lie on the air side (with climb, the
tool's left). With leads the tool comes down at the lead-in's start, off the wall; after each level's
lead-out it goes back at that level to the lead-in's start and down to the next (staying down
through the levels), and up at the end. `entry: (x, y)` starts each loop at its point nearest that point (the piece
there split); `overlap:` cuts on past the start by that length before the lead-out, to hide the
witness mark. Default `lead: "none"`: the path is the one without these. Every lead is certified as
any move is; a lead that does not fit (an arc bigger than the hole it is in) is refused with the
gouge it makes, so make `lead_radius:` smaller. Method: plain tangent arcs and lines.

Holding tabs: `tabs: n` per loop evenly spaced (the first half a spacing from the loop's start),
or `tab_spacing:` (one every that length along the loop), or `tab_at: [(x, y), ..]` (one at each
loop's point nearest each point). `tab_width:` is the bridge (default the tool's diameter; the tool
lifts over the width plus its diameter), `tab_height:` its height above the contour's bottom
(default 1, under the depth), `tab_shape: "rect"` (straight up and down, default) or `"triangle"`
(ramped up to the middle and down). Only the levels below the tabs' top lift. Tabs that overlap,
or reach the loop's start (where it comes down; move them or `entry:`), are refused. The stock
counts the band an outside contour sweeps as cleared only down to the tabs' top.

Heights (`from:`, `to:`) are numbers in the part's frame, or the model's own: a horizontal face or
plane of the part named as in the part's text (`f.plate.end`, `f.boss.end`, `f.plate.start`),
plus or minus a length along the setup's up (`to: f.plate.end + 0.5`). In a setup turned over
(`from:`), the same reference is read in the turned frame. A reference that is not horizontal, or
in any other argument, is refused.

Every built-in takes the arguments listed for it in forge-cam-lang's `ARGS` (the table above);
any other name is refused (`UnknownArg`), with the nearest as the fix: `stepovr` is "did you mean
`stepover`?".

Holes are read from the part's history (`hole(d:, depth:, thread:, ...)`), never recognised from
the shape: `f.bolts` is the `bolts` hole feature with its diameter, depth, thread and fit.

Two setups and soft jaws (examples/machined/bracket_cam.fg): op1 holds the stock in a vise and cuts
the top and the outline down to just above the jaws; `soft_jaw(.., from: op1)` makes jaws to what
op1 left; `opj` cuts the jaws' pocket; op2 holds the part turned over in them and cuts the rest.
Edit the part and every step follows: the jaws are recomputed from the new outline.

### Hops between cuts

`clear`, `contour` and `adaptive` replace a retract between two cuts (up, across at the retract
height, down: blocks that each start and stop) with a **hop**: up, across and down as G1 moves
at the machine's feed limit, only as high as the material it crosses needs. Each hop is posted
after a `(HOP n)` comment naming its n blocks, and the reply and the simulation show it as a
link (phase `hop`). The certificate reads the posted text: a `(HOP n)` is believed only where
its blocks are the planned hop's own (each end within the text's last digit), else the op is
refused (`hop_label`). A hop block is checked as any feed block is; the label changes only
that it does not count as a cut when the certificate decides a level is done.

- It is G1, not G0: a G0 path is the control's own (some controls move each axis at its own
  rapid, a dog-leg), a G1 is the line posted.
- Its clearance is checked against **the in-process stock as a map**: the stock the setup's
  earlier ops proved removed, less this op's own moves so far (the uncut stock when an earlier
  op of the setup did not build). The map holds a height at each cell's centre, so the test
  reads r + h around the tool (r its radius, h a cell), wider than that sampling's error: the
  tip stays 0.5 mm above all material within it at every cell of the way. That is the test
  every link at depth passes. Afterwards the certificate checks every non-cutting body, and
  the feed scheduler holds any contact to the chip rule (a hop that met material would be fed
  as a cut).
- It climbs straight up from a cut's end that stands beside a wall (as the retract did),
  otherwise on a ramp; it is never higher than the retract it replaces; it lands only on a
  start whose tool's column is clear of material, coming straight down onto it where material
  stands beside it (down the column the retract came down). A retract that ends above a plunge into material
  hops down to 0.5 mm over the material there, and the plunge goes on from that height (its
  slow feed only through the stock, not through the air above it).

Measured (rough op, steel, equal volume, every op certified; jerk-limited S-curve planner
over four sets of acceleration, jerk and blend tolerance, with G0 blended and with an exact
stop at every G0, the honest default where a control's rapid blending is not known):

| part | op | retracts → left after hops | time saved (G0 blended) | (stop at every G0) |
| --- | --- | --- | --- | --- |
| deep_islands | adaptive | 397 → 69 | 5.2–7.0 % | 7.0–9.5 % |
| deep_boss | adaptive | 157 → 11 | 5.7–7.7 % | 7.7–10.7 % |
| deep_open_slot | adaptive | 19 → 8 | 0.9–1.4 % | 1.4–2.3 % |
| deep_islands | clear | 12 → 5 | 1.1–1.4 % | 1.2–1.4 % |
| deep_boss | clear | 8 → 4 | 0.8 % | 0.8–0.9 % |
| deep_open_slot | clear | 21 → 5 | 3.9–5.6 % | 4.1–5.9 % |

### Adaptive against clear: measured

verify/forge-cam-quality, rough op only, Ø6 flat end mill on generic-vmc3, every level cleared to
the same volume as clear (within 0.2 %; tests/guards.rs checks it) with the chip at its target,
hops on for both. Time under CAM-MACHINE's jerk-limited planner (`plan_scurve`) with four
acceleration/jerk sets fitted from a Spinner U5-620's logs (750/2e4, 500/5e4, 3000/1e4, 250/1e6
mm/s², mm/s³), with an exact stop at every G0 (the default where a control's rapid blending is
not known), against clear's time:

| part (level) | material | adaptive one-way | adaptive two-way |
|---|---|---|---|
| deep_boss (open, round a boss, 14.8 mm) | steel (P) | −24.9 / −24.1 / −23.7 / −19.6 % | −27.3 / −26.8 / −25.2 / −21.9 % |
| deep_open_slot (12 wide, 15 deep) | steel | −55.5 / −55.2 / −55.5 / −54.2 % | −42.2 / −41.9 / −41.7 / −39.5 % |
| deep_islands (round three islands, 15 deep) | steel | +22 / +23 / +26 / +34 % | +34 / +35 / +41 / +48 % |
| deep_boss | aluminium (N) | −15.0 / −13.6 / −13.1 / −5.7 % | −16.7 / −15.7 / −13.1 / −7.0 % |
| deep_open_slot | aluminium | −53.7 / −53.2 / −53.8 / −51.5 % | −37.2 / −36.6 / −36.4 / −32.5 % |
| deep_islands | aluminium | +48 / +50 / +56 / +70 % | +65 / +66 / +77 / +90 % |

With rapids blended the figures move by at most 1.3 points (deep_islands one-way: +21 / +22 / +26 /
+34 % in steel, +47 / +49 / +55 / +69 % in aluminium). On shallow levels (the RPTU parts, 4 mm)
clear is faster. Each pass is posted as long arcs and lines with one feed each: on deep_boss 663
blocks one-way and 776 two-way (mean move 14.0 and 9.9 mm) against clear's 1,164 (5.5 mm); on
deep_open_slot 85 against 488. These are simulations, not machine trials; the planner has no
block-rate limit. The feeds are the analysis branch's (before train 5's feed model); the paths are
the same.

## Indexed setups (3+2 and a 4th axis)

On a machine whose record has rotary axes (a trunnion such as the `haas-umc-750` or
`spinner-u5-620`, or a 4th axis such as the `makino-a51nx`), `setup(.., up:)` is an **indexed
setup**: the machine turns the part so the tool points along `up:`, holds the rotaries there, and
the setup's ops run as on a 3-axis machine in the turned frame (research/cam/5axis.md §2).

- `up:` is an axis word (`"+x"`), a direction in the part's frame (`(0.5, 0, 0.866)`), or a hole
  of the part (`up: f.bore`: the direction its axis opens toward, exactly the part's).
- The rotary values come from forge-machine's orient solver (two rotaries: Paden–Kahan
  subproblem 2; one: subproblem 1), rounded to 0.001°. The setup's reply gives them as
  `rotary.words` ("B 30° · C 0°"), the other solutions (`rotary.alternatives`), and
  `rotary: (-30, -180)` picks one; a value that is not a solution is refused with the solutions
  as the fix. A normal out of the rotaries' travel is refused naming the joint and its travel
  ("up: (0, 0, -1) needs B 180°: outside `haas-umc-750`'s travel (B -35° to 120°)"); one a 4th
  axis cannot turn to is refused as out of its reach.
- The setup's frame is the machine's own X, Y and Z at those values (checked from the record's
  kinematics), so `spin:` is the rotaries' (refused on an indexed setup) and the program's words
  are the machine's. Its work offset is computed from the record's pivots, the stock centred on
  the part mount with its bottom (or the workholding's base) on it: `rotary.at` (as G54 holds it
  with the rotaries indexed) and `rotary.at_traori` (read with the rotaries at 0, as under
  TRAORI). `at:` is refused on an indexed setup.
- The **stock** (`box(margin: ..)` or `box(min:, max:)`) and the **fixture** are given as they
  sit on the table, in the part's frame. The setup sees them turned: the stock's box turned and
  boxed again (more than is there, never less); each fixture piece's faces turned exactly as the
  part's are.
- The **part** is tilted in floating point. The rotation's rounding is bounded per point (ε, about
  1e-13 mm for a 100 mm part) and every face's mu grows by it, so a clearance proven against the
  computed part holds against the true one (verify/forge-cam Rotated.lean; tested: a clearance of
  exactly c is refused, c + 2ε passes). A direction within 1e-12 of an axis is snapped to it (a hole
  turned up the spindle is drilled as vertical), its face's mu grown by how far that moves it.
- Every setup of a program is indexed (`up: "+z"` for the top: B 0° · C 0°), each in its own
  work offset (`wcs:`); one left out is refused (`NotIndexed`). Between two indexed setups of the
  part as it sits on one fixture there is no program stop: the tool retracts to Z home and the
  rotaries index.
- What is left (G4) is not computed after a rotated pose; the certification says "full except G4
  (leftover not computed)". A model height or a chain is refused in a tilted frame: give heights
  as numbers there.

**Posts.** Two ways to reach the tilted frame are posted, each cited and read back:

| Post | The program | Work offset |
|---|---|---|
| `linuxcnc` | `G53 G0 Z0`, then `G0 B30 C0` (RS274/NGC's rotary words: LinuxCNC's word table and G0), then the setup's moves in the machine's X, Y, Z | `rotary.at` |
| `sinumerik-840d` | native 840D: `SUPA G0 Z0 D0`, `G0 B30. C=DC(0.)` (a modulo axis on its shortest path, PGsl 8.3.4), the tool change, then `TRAORI` and `AROT Y30.` (one block per rotary, PGsl 12.4; PGAsl 6.1-6.2), `TRAFOOF` before each retract | `rotary.at_traori` |

`sinumerik-840d` writes no coolant (its M codes are the machine maker's): give the program
`coolant: "off"`. Fanuc's `G68.2`, Haas's `G254`, SINUMERIK's `CYCLE800` (on `siemens`, ISO mode)
and Heidenhain's `PLANE SPATIAL` are refused, named: no source for their motion has been read
(`NoRotaryIndex`). The machine run plays the index (the swing), the tool at Z home: a contact on
an index block is a refusal, never left to G2/G3 ("retract further before the index").
examples/machined/tilted_cam.fg: a top setup at B 0° and the slope's hole at B 30° on the UMC-750,
one program, certified (tests/indexed.rs plays both posts and checks the machine's tip lands on
the certified path).

## Probing

A touch probe is a tool that cuts nothing, and probing ops measure with it.

```text
p   = probe("renishaw-omp40-2", t: 20, ball: 6, length: 50, stem: 3, body: [(20, 0, 69)])
z0  = probe_wcs(op1, tool: p, kind: "surface", at: (25, 25, 20), wcs: 54)
w   = probe_wcs(op1, tool: p, kind: "web", at: (0, 0, 10), size: 86, axis: "x")
c   = probe_wcs(op1, tool: p, kind: "corner", at: (43, 43, 10), side: (1, 1))
b   = probe_wcs(op1, tool: p, kind: "bore", at: (0, 0, 8), size: 20)
chk = inspect(op1, tool: p, at: (43, 0, 10), normal: (1, 0, 0), nominal: 43, tol: 0.05)
```

- `probe(DEVICE, t:, ball:, length:, stem:, body:)`: the stylus ball's diameter, the stylus
  length (mounting face to ball centre), the stem's diameter, and the probe body's rings
  `(r, from, to)` above the mounting face (its envelope, needed to check it). The device's
  record (kernel/forge-probe) fills these once that library is on this base.
- `probe_wcs(SETUP, tool:, kind:, at:, ...)`: `surface` (`at` is where the ball's tip meets the
  surface), `bore`, `boss` (diameter `size:`), `web`, `pocket` (width `size:` across `axis:`),
  `corner` (`side:` the corner's free side). For the features, `at` is the centre (or corner) at
  the height the ball's centre probes at. `wcs:` names the work offset the measurement is for.
- `inspect(SETUP, tool:, at:, normal:, nominal:, tol:)`: one point along its outward normal.
- Each takes `approach:` (start this far off the surface, default 5), `over:` (how far past the
  nominal contact the search may go, default 1), `entry:` (the contact window starts this far
  before the contact, default twice the setup's clearance, at least 0.5), `feed:` (the search,
  default 100 mm/min) and `link_feed:` (the moves between, default 1000 mm/min).

The approach must exceed `entry` by more than the clearance, so every probe move has a
checked approach before its window. The window's soundness assumes the control stops within
`over` of the first trigger: that is the probe's overtravel specification, so `over` must not
exceed it (the device records give it as `overtravel`). Inside the window the ball is exempt
against every face, not only the probed one (verify/forge-cam RESUME, H.probe): a second face
there would give a wrong measurement, not a crash.

Each probe move is certified as its whole search: from its start to `over` past the nominal
contact, as if the probe never triggered. Every body of the probe keeps the setup's clearance
from the part and the stock on every move. The one exception is the ball inside the contact
window, from `entry` before the contact to `over` past it. A probe is never spun. It posts as
the dialect's cited probe move: G38.2 on linuxcnc and grbl, then a move straight back to where
the search started. On a control whose probing macros are cited instead (Haas: Renishaw Inspection Plus,
H-2000-6222), a probe path is written with them: the probe switched on (G65 P9832), every feed
move a protected positioning move (P9810), each probe move a single-surface measure (P9811, Q
the overtravel, S the work offset for a `surface` probe with `wcs:`, so `sets_wcs` is true
there), then switched off (P9833) and Z home, as the macros require. A probe move not along X, Y
or Z cannot be a single-surface measure and is refused. A control with neither refuses the
program. The
reply's op carries `probe`: the kind, what it measures, its points (each surface point and the
direction of travel), the work offset, `sets_wcs` (false: a G38.2 post leaves the result in
the control's variables and writes no offset), and the inspection's nominal and tolerance.

## On real machines: the makers' models

A machine record with a maker's model (kernel/forge-machine/data/models, research/machines/
model-sources.md) is checked on that model:
- **the meshes**, where the host has them: each body's mesh with every triangle grown by its
  `sag`, the farthest the real body's surface lies from the mesh outside its solid, measured
  against the maker's own file (`forgecad machine model sag`: every triangle of the maker's
  tessellation sampled every 2 mm, plus the step and the tessellation's chord). The meshes are
  Git LFS, out of normal clones (`forgecad machine model fetch MACHINE`); natively they are read
  from there, and a web host supplies the files it fetched (forge_machine_lang::supply_meshes):
  the check itself reads no file, so native = wasm on the same bytes.
- **the containing envelopes**, where it has not: each body's mesh grown by its sag, voxelized
  at 5 mm, filled inside, merged into boxes (`forgecad machine model envelope`; the record's
  `envelope`, built into forgecad). They hold the real body, so a pass on them is a pass on the
  machine. They reach up to a cell past the mesh grown by its sag, so a plan the meshes clear
  may be refused on them. The reply says which it was checked on.
- The record's primitives are those envelopes' coarse hull (at most 32 boxes; the `.fg` part
  the same), cheap for the sweeps. The body carrying the part mount is cut at the mount's
  plane, since the datum is its real top. A pair proven apart over the whole travel of the joints
  between them is `apart`, and a job does not check it: proven on their envelopes, or on the
  meshes grown by their sag (`forgecad machine model apart MACHINE A B`; the record's
  `apart_meshes` names the meshes' hashes, and with other meshes the pair is checked per job,
  with a warning). Each cites its proof (`apart.A.B`), and the tests prove each again.
Without the meshes the reply warns that they are not downloaded and the simulation draws the
envelopes. Haas Tooling's vises (`haas-vise-05-0404`, 6 in; `haas-vise-05-0405`, 4 in) are
checked as their models compiled (kernel/forge-workholding/data/check).
Examples, all 3-axis (forge-cam-lang tests/real_machines.rs runs them):

| example | machine | vise | ops | result |
|---|---|---|---|---|
| examples/machined/pump_cover_cam.fg | haas-vf-2 | haas-vise-05-0404 across X | facing, pocket by heights, pocket of a hole feature, contour, drill | certified in full |
| examples/machined/clamp_bar_cam.fg | haas-mini-mill | haas-vise-05-0405 across X | facing, slot (ramped), engrave, contour, drill | certified in full |
| examples/machined/sensor_mount_crash_cam.fg | haas-umc-750 (B0 C0) | haas-vise-05-0404 across Y, 80 mm off centre | facing, pocket, pocket of a hole feature, contour, drill | refused: the vise's drive end into the trunnion support (`MachineCollision`, with the fix) |
| examples/machined/sensor_mount_cam.fg | haas-umc-750 (B0 C0) | haas-vise-05-0404 across X, centred | the same | certified in full: the correction |

## Libraries

Built in: generic tools, conservative holders, generic machines, generic vises and soft-jaw blanks
(`[[vise]]`, `[[jaw_blank]]`, kernel/forge-tooling/data/fixtures.toml) and per-group cutting data, all
our own numbers, marked "verify with the vendor". A project adds its own in `cam/*.toml` beside
the document (formats: research/cam/libraries-tools.md §5). A Fusion tool library converts with
`forge_cam_import::fusion` (interface/forge-cam-import): our TOML, read back before it is written.

## The reply: `forgecad.cam/1`

```
ok, schema: "forgecad.cam/1", certification (full | except G5 | full except G4 (leftover not computed) | except G4 and G5 (..) | refused), errors[], warnings[],
setups[]   name, part, machine, wcs {origin, axes, offset}, stock {kind, min, max}, tol, clearance, at,
           heights {clear, retract}, fixture {kind, name, across, jaw_top, clamp, clearance,
           pieces[] {name, min, max}} | null
ops[]      name, kind (facing|clear|contour|pocket|drill|engrave|slot|thread_mill|edge_break|bore), setup, status (built|refused),
           tool {id, T, H, type, d, holder, stickout} | null, plan[] (hole plans),
           feeds {rpm, vc, fz, hex, hm, f, power_kw, torque_nm} | null,
           feeds_speeds {spread {class, rows, makers[], vc {min, p10, p25, median, max}, chip {min, p10, p25, median, max}} | null,
                    values {vc, rpm, chip, fz, feed, ap, ae, plunge_feed, ramp_feed, lead_in_feed,
                    min_feed, max_feed: {v, unit, source (default|material|library|user|machine-clamped|limited), note}},
                    derived {hex, hm, engagement_deg, d_eff, mrr_cm3_min, power_kw, power_pct, torque_nm, torque_pct},
                    checks[] {what (rpm|power|torque|feed|chip), verdict (pass|warn|fail|not checked), value, limit, unit, why}} | null,
           path {moves, length_cut, length_rapid, time_s},
           certificate {verdict (pass|fail), certified, pairs, cells, least_cutter_distance, against},
           checks[] (failures only) {rule, verdict (fail|undecided), certified, value, limit, unit,
                    at, tool_part (cutter|shank/holder), other, phase (cut|plunge|link|hop|rapid), move, path (which of a hole plan's paths `move` counts in)},
           removals[] (declared Δ, e.g. cosmetic threads), leftover {status}, refusal | null
blocking[] {op, why}      fixes[] {op, fix}      suggestions[] {kind: NeedTool, op, why}
programs[] {name, post, lines, round_trip, certified (full | except G5 (unchecked: no `at:`) | full except G4 (leftover not computed) | except G4 and G5 (..) | no),
           error | null}
leftover   {computed, rule, regions[] {setup, z, boxes, why, r, below}}: decided at the end of each
           chain of setups (a setup another continues with `from:` hands its stock on). `why`, each
           decided exactly, else "uncut" (which claims nothing):
           - "held by fixture": in the jaws' grip, within the fixture's clearance of a piece;
           - "below every tool tip": the band's top is at or under `below`, the lowest tip of
             every posted move of the setup (a setup that continues none);
           - "tool radius": at the band's own section, no disk of radius `r` (the chain's smallest
             tool) inside the free region reaches it (inside corners, narrow slots). Computed as
             the opening at r − 1e-6 grown back by r + 1e-6, a superset of the opening by r over
             the offsets' 2⁻³² mm grid rounding; no claim where the centres' region has a
             one-dimensional part
scope      what is proven and what is not
```

The `scope` line is the contract's honesty: cutting physics, the machine's fidelity, and the
leftover (G4) are not claimed in this phase. The in-process stock used for G2 and G3 is the box
minus what each op provably cleared (kernel/forge-cam/src/stock.rs), so it contains the true one.

3-axis surfacing (research/cam/phase3.md): a part outside the 2.5D lowering (spheres; cylinders,
cones and tori of any axis or trimmed by other curves) is lowered with those faces as supersets
(the whole sphere or torus): sound for every check, stricter, and a concave such face may refuse
an op. Each surfacing move is certified by the tool's column (drop.rs): its signed distance to the
part over the move, by closed forms for planes, vertical walls, spheres, cylinders with a
horizontal axis and tori about a vertical axis, else by branch and bound. G4 (leftover) is not
computed for such parts (`leftover.computed: false`). examples/machined/mold_core_cam.fg: z-level
roughing, parallel, waterline, pencil and rest on a filleted core, every move certified.

Freeform faces (research/cam/gaps-plan.md 1c): a procedural face (a loft's walls, a blend, a pipe,
a NURBS) is lowered as a *patch* over its surface's whole parameter domain, a superset of the
face. The checker knows a patch only by what the kernel guarantees of it: a box holding the
surface over every parameter box (`Procedural::bbox`), and an implicit that is zero on it and
1-Lipschitz, so |implicit(x)| is at most x's distance to it. A ball's moves against a patch are
proven by cells of its capsule's swept core (each at least |implicit| at its centre less half its
diagonal from the surface; a cell the surface's extension comes near is taken against the face's
own boxes); everything else by the branch and bound on the boxes. A patch is never claimed hit
without a witness the boxes prove, and an undecided move is refused (verify/forge-cam
`Patch.lean`). Paths over patches are made by the ball's contact with each face's nearest point
(not a proof: a face the projection calls away must be shown away by its distance bound or boxes,
else it is taken as met, so the path goes higher, never lower), and are not fitted into longer
pieces; the certifier decides them as posted. examples/machined/loft_core_cam.fg: a parallel
finish over a loft's walls, certified (parallel, waterline and scallop each certify on the whole
core). Measured (release, 4 cores): the example, 810 moves, 10.7 s; most of it the boxes near
where a wall's extension passes under the ball (its foot on the floor, its rim at the top).

## What this phase covers

2.5D on parts whose faces are planes, and cylinders, cones and tori about z (others are refused by kind, typed):
facing, clearing, contours, hole pockets and hole plans, with linking by retract. Not yet:
3+2, turning, 5-axis (adaptive clearing is the opt-in `adaptive(..)` above); chamfer mills,
threads modelled as helicoidal faces (`thread(hole:)`): the lowering refuses them, so a modelled thread is milled as a declared Δ only when the model records it instead.

## In the app: the Manufacture workspace

Open a machining document in the app (natively or in the browser) and it opens on the
**Manufacture** tab, with its part in the view. The document's text stays the source of truth:
the browser, the dialogs and the ribbon make the same edit ops an agent sends (`SetArg`,
`AddFeature`, `DeleteFeature`, `MoveFeature`, `Suppress`, `Rename`), and what they show is this
document's run, the reply above.

- **Setup ▸ New Setup**: machine, origin, work offset, placement (`at:`), fixture, stock (the
  part's box plus offsets, or a fixed box), heights; a new setup comes with its `program(..)`.
- **2D** and **Drilling**: one dialog per op built-in, with Tool, Geometry, Heights, Passes and
  Linking tabs; a hole or sketch is chosen from the part's history or picked in the view.
  A contour's Edge chain takes the part's edges picked in the view (picked again, an edge
  leaves it): the chain is drawn where it was picked, and the dialog says what it is ("1 edge ·
  closed loop at z = 12 mm") or what is missing while it is open.
- **A refusal that leaves nothing to draw** (a setup refused, every op waiting on it): the view
  says why in the panel's words ("Setup op1 is refused: Clearance is −1 mm. …"), with its fix
  and its field as buttons and "and 2 more: see Checks" when there are more; the code and the
  language's words on hover.
- **The Issues chip** (the status bar, in Manufacture): the run's refusals as errors (red) and
  the ops not certified as warnings (amber); a click opens Simulation ▸ Checks at the first one.
- **Setup ▸ Part orientation**: the axis that points up the spindle and the quarter turn about
  it (`up:`, `spin:`); a lathe setup's **Continue from** makes it a second operation (`from:`).
  On a machine with rotary axes the setup is indexed: the spindle points along an axis, one of
  the part's holes or a direction, **Rotaries** shows the solved values ("B 30° · C 0°
  (solved)") with the other solutions to pick (`rotary:`), and the work offset computed from the
  record's pivots; the browser names each indexed setup's rotaries, and the simulation plays the
  posted code with the table indexed.
- **The browser**: setups, their ops and programs, each certified, refused, not posted, stale
  (edited since it was generated) or suppressed; right-click to edit, move, suppress or delete.
  The selected op's tool, feeds, path and certificate show below it, and its failed checks:
  click one to locate its witness in the view.
- **Generate** (and Auto Generate), **Post Process** (dialect, number, the NC text, Write NC
  File), **Setup Sheet**, **Checks**, **Tool Library** (add a library tool with its T number),
  **Document Text** (the text by hand).

Code: interface/forge-render/src/shell/cam/ and src/gui_cam.rs; notes and screenshots in
research/cam/ui/.

## Tool life (prediction and tracking)

`Cam::tool_life` predicts each loaded tool's life use over the job: Taylor's
v T^n f^a ap^b = C from cited rows (`kernel/forge-tooling/data/life.toml`), summed per
fixed-length sample of the posted path (each sample's own speed, chip and depth; Miner's
rule). The part must name its material (`part("p.fg", group: "S", material: "Ti-6Al-4V")`);
a tool × material with no cited row is "not estimated". A program that would use more life
than the loaded tool has left gets a warning with a change point or a sister tool, never an
error. Physical tools are tracked in `cam/tool-instances.toml` (`forgecad tool log ...`), and
logged worn tools calibrate the shop's own C (and n), shown beside the cited values.
Details, sources and the honest validation: research/cam/toollife/model.md, validation.md.
