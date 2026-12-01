# Turning (`forgecad cam`, lathes)

A turning document is a machining document whose setup is a `lathe_setup(..)`. `forgecad cam F`
plans it, posts it, reads the text back, and certifies the path the text means; the reply is
`forgecad.cam/1` with `"process": "turning"`. The program is written (`-o F.nc`) only when every
op is certified. Exit 0: certified in full; 3: certified except G5 (no machine, or not placed);
1: refused. `forgecad cam F check` also keeps the exact in-process stock and lists the G4
leftover; the normal path keeps the stock as columns (a superset by construction: sound for the
rapid and holder checks, and about four times faster).

```
machining
shared bar = 32
f     = part("shaft.fg")                       # a part of revolution about its z axis
t1    = lathe_tool("od-rough-cnmg", t: 1)      # the built-in library, by id; t: the station
t2    = lathe_tool("od-finish-dnmg", t: 2)
jaws  = chuck(face: -70, grip: 30, jaw: 15)    # the jaws' face (z), grip length, jaw height
op1   = lathe_setup(f, bar: bar, front: 2, chuck: jaws, machine: "generic-lathe",
                    at: 100, offsets: ((1, 0, 0), (2, 0, 0)))
face  = turn_face(op1, tool: t1, to: 0, step: 1)
rough = turn_rough(op1, tool: t1, leave: 0.3, step: 2, to: -56)
fin   = turn_finish(op1, tool: t2, to: -55)
prog  = lathe_program(op1, post: "fanuc-lathe", number: 1)
```

The whole example is examples/machined/shaft_turn.fg (with a thread and a part-off); inside work
(drill, bore, a thread relief groove, an M30 x 1.5 internal thread) is examples/machined/nut_turn.fg;
a left-hand finish up a back chamfer is examples/machined/collar_turn.fg; every op on one hollow part
is examples/machined/hub_turn.fg (CAM-CORE's shop test part).

## The part

Z is the spindle axis, Z0 wherever the part puts it (the example: on the front face, the part in
z ≤ 0). The part must be a solid of revolution about z: planes across the axis, cylinders, cones,
spheres and tori about it. Any other face (a flat, a cross hole) is refused by name.

## Built-ins

| call | what |
|---|---|
| `part("F.fg", material: "M")` or `part("F.fg", group: "G")` | the part, lowered to its half-profile in (ρ, z); `material:` its stock by forge-material record (its ISO 513 group from the record or its family), `group:` an ISO 513 group alone (P M K N S H). Either is optional; see *Cutting data* |
| `part("F.fg", turned: "FEATURE")` | a part with cross holes, holes in the face or flats: the part as it stood after `FEATURE` (the language's own rollback) is what is turned; the features after it are the live ops' (see *Live tooling*), checked on the finished part |
| `lathe_tool("ID", t: N)` | a tool of the built-in library (kernel/forge-turn/data/turning.toml) at station N |
| `lathe_tool(blade: "B", insert: "I", block: "K", t: N)` | a parting or grooving blade and its insert from the tooling library's `[[blade]]` and `[[groove_insert]]` records (makers' data: the insert's width, corner, length and side clearance; the blade's thickness, reach, height; a bar over the blade's largest is refused; `block:` its `[[tool_block]]`, else a generic block) |
| `lathe_tool(drill: "D", t: N)` | a drill from the tooling library (`[[tool]]` type drill: diameter, point angle, 180 for an indexable drill's flat bottom, usable depth, shank) |
| `lathe_tool(holder: "H", insert: "I", t: N)` | a holder or boring bar and an insert from the tooling library (forge-tooling's makers' records, and the user's and the project's where the caller passes them: `forge_turn_lang::run_with_library`), assembled by their ISO codes |
| `chuck(face:, grip:, jaw:, body_r: 80, body_len: 60)` | the three-jaw chuck's envelope as it turns |
| `lathe_setup(PART, bar: D, front: Z, chuck:, from:, machine:, at:, offsets:, tol: 0.002, clearance: 1, holder_clearance: 0.25, rapid_clearance: 0.2)` | the bar (diameter D, front face at Z); `machine:` a lathe by name; `at:` (the machine Z of the part's Z0) and `offsets:` ((station, x, z), …: each tool's geometry offsets) place the setup, and G5 is then checked on every joint position; `from: OP1` makes it a second operation: the piece the first parted off, turned end for end (z ↦ back + front − z, so the part keeps its z range), its stock the first's exact stock from the blade's far side, grown by 1 µm (more than the posted rounding moves a cut), in place of the bar (its front is that stock's, and `bar:` defaults to its widest). The jaws grip the widest of it in their band, which must already be turned: stock there wider than the part by more than `tol:` is refused ("not turned yet"), and so is a part reaching behind the jaws or a first operation without `part_off`. Each operation posts its own program. |
| `turn_face(op, tool:, to: Z, step:)` | face from the bar's front to Z, the nose centre to the centre line |
| `turn_rough(op, tool:, leave:, step:, to: Z, top:)` | axial passes at every `step` and at every diameter of the part, down to the part grown by the nose radius and `leave`, or to Z |
| `turn_finish(op, tool:, leave: 0, to: Z, skip: ((Z0, Z1), ..))` | the profile, the nose centre on the exact offset of the part by the nose radius (compensation done exactly; posted as the imaginary tip with G40). On a hollow part it starts at the front face's inner edge. `skip:` z ranges it bridges (out at the top's radius and down, the far side of the gap) instead of diving in: the grooves their own ops cut |
| `turn_rough(op, tool: LEFT, leave:, step:, from: Z0, to: Z1)` | with a left-hand tool: axial passes up (+z) from Z0 (room already cut) to the part grown by the nose and leave, or Z1 |
| `turn_finish(op, tool: LEFT, leave: 0, from: Z0, to: Z1)` | with a left-hand tool: up the profile (+z) from Z0 to Z1, for the flanks that face the chuck (a collar's back chamfer, reached from a neck cut first) |
| `bore_rough(op, tool:, leave:, step:, to: Z, from: D)` | boring: the drilled hole (diameter D) opened outward in axial passes down to the bore grown by the nose radius and `leave`, or to Z; `turn_finish` with a boring tool then finishes the bore |
| `turn_groove(op, tool:, from: Z0, to: Z1, r: R)` | a groove between Z0 and Z1 to radius R, by plunges; with an ID grooving bar also `bore: D` (the smallest diameter on the way in): an internal groove, the blade entering along the axis and plunging outward |
| `turn_thread(op, tool:, d:, pitch:, from:, to:, passes: 8)` | an ISO metric thread (60°), radial infeed of equal chip area; the thread is a declared removal. External with a thread insert (the part shows the major diameter); internal with an ID thread insert (the part shows the minor diameter, d − 5H/4, H = p·√3/2) |
| `part_off(op, tool:, at: Z)` | the blade's side on the part's back face at Z, through the centre |
| `turn_drill(op, tool:, to: Z, peck: 0)` | a drill on the centre line |
| `live_tool("ID", t: N, reach:)` | a drill or end mill from the tooling library, driven in station N; `reach:` how far it sticks out from the turret (default its flutes + 5 mm) |
| `cross_hole(op, tool:, z: Z, c: C, to: X, peck: 0, rpm:, feed:)` | a hole along X at Z with the spindle held at C: from 2 mm outside the stock down to radius X (below 0: past the axis); pecks back out at feed |
| `face_hole(op, tool:, r: R, c: C, to: Z, peck: 0, rpm:, feed:)` | a hole along Z in the face at radius R, the spindle held at C, down to Z |
| `cross_flat(op, tool:, c: C, x: X, from: Z0, to: Z1, step:, over:, rpm:, feed:)` | a flat X from the axis between Z0 and Z1 with the end of an end mill, the spindle held at C: levels down by `step:`, a zigzag across Y stepping `over:` in z, the cutter's side to the flat's end walls. Needs a Y axis |
| `lathe_program(op, post:, number:, index:, units:)` | posts and certifies the setup's ops: `fanuc-lathe`, `haas-lathe`, `linuxcnc-lathe`. Between ops the turret indexes at `index: (X, Z)` (X a diameter; default 2 mm outside the bar, and before its front by 2 mm or by the tools' reach behind their tips with the rapid clearance and 1 mm), reached one axis at a time: out along Z, across in X; the next tool across, then in along Z. Every move between ops is certified with the tool that makes it. The first tool goes from the home to the index point first, and the last goes out to it before the home; the region at or beyond the index point on both axes must be clear of part, bar, chuck and workholding for those tools' bodies, and within the travel when the setup is placed (`IndexNotClear`). `lathe_setup`'s `clearance:`, `holder_clearance:`, `rapid_clearance:` are lengths over 0 mm, `tol:` 0 to 0.5 mm (`BadLimit`). `units: "inch"`: G20, X and Z in inches (4 decimals), feeds in inch/rev (4), the thread lead in inches (6), the constant surface speed in ft/min (vc / 0.3048); read back to mm exactly and certified. An inch step (0.00254 mm) coarser than the setup's `tol:` (0.002 by default) is a warning: a finish exact in mm may post past the tolerance and is then refused (`tol: 0.006`, or mm) |

Every turning op also takes its own cutting data and coolant, over the tool's and the stock's
data. `feed:` is mm/rev and `vc:` is m/min, both above 0; the op's cutting data then names them
as the op's. `rpm:` is a fixed spindle speed (G97 in place of constant surface speed, held to
the spindle's range by G5). `coolant:` is `"flood"`, `"mist"`, `"through"` or `"off"`: it is
posted after the op's spindle code and turned off with it, and it is refused if the machine or
the post has no such code (the lathe posts write `M08`/`M09`; fanuc-lathe and linuxcnc-lathe
also have mist).

The built-in tools: `od-rough-cnmg` (CNMG120408 in PCLNR2525M12), `od-finish-dnmg` (DNMG150404 in
PDJNR2525M15), `od-profile-vbmt` (VBMT160404 in SVJBR2525M16), `groove-3`, `part-3`, `part-3-deep` (reach 40, bars to about Ø78),
`thread-60`, `drill-8`, `drill-26`, `drill-26-4d` (110 flute), and for bores `id-bore-ccmt` (CCMT09T304 in S20R-SCLCR09: a Ø20 bar; its body is checked as the cylinder it is), `id-groove-2` (a 2 mm blade reaching 3 above a Ø16 bar) and `id-thread-60` (a 60° insert, pitch 0.5–2, on a Ø16 bar); left hand, `od-profile-vbmt-left` (VBMT160404 in SVJBL2525M16: an L holder is its R twin mirrored across z, tip number 4). Inserts (ISO 1832: C D V T S W R) and holders and bars (ISO 5608, 6261; right or left hand) are decoded from their ISO codes; holder heads are
generic: verify with the vendor. The built-in machines: `generic-lathe` (CAM-MACHINE's generic
2-axis lathe; placeholders, not a real machine) and `generic-live-lathe` (the same with C on the
spindle, Y and live tools, speaking `linuxcnc-lathe`; placeholders).

## Live tooling

A driven tool in the turret makes what turning cannot: a hole across the part, a hole in the face
off the centre line, a flat. The spindle is held at an angle C while it does. Example:
`examples/machined/pin_live.fg` (the part `pin.fg`).

- **The machine says how.** A live op needs the setup's `machine:` to be a lathe whose record has
  a C axis on its spindle (`c_joint`) and live tools (its turret's `live`), and for a flat a Y
  axis. The record's C also says which way C turns the part, and so where on the part a hole at
  C lands; without it the op is refused. C and the live tools' speed are held to the record's
  ranges. Built in: `generic-live-lathe`, and Haas's ST-10Y, ST-20Y, ST-30Y and DS-30Y.
- **What is checked.** Each live op's own moves, as the posted text means them, are checked as a
  milling op by the milling checker (gouge, holder, rapid clearance): on the finished part
  turned to C, in a frame whose up is the tool's axis away from the work. A C off a quarter turn
  is computed in floating point; its rounding is bounded and added to every face's allowance
  (verify/forge-cam `Rotated.lean`). The stock is the box of the bar's cylinder, which holds more
  than the real stock. The chuck and other workholding are checked with the tool's section at
  Y0 along each move, as turning moves are: a tool off Y0 is farther from the spindle axis. The
  moves in and out between ops are turning moves of that section. The live tool's holder is not
  modelled: the tool is checked out to its `reach:`.
- **What is refused.** A hole across the round (a cylinder of the part trimmed by another
  cylinder) is refused for now: the checker takes the trimmed round whole, so the drill seems to
  cut what the hole removed. The refusal says so; drill from a flat instead, or wait for trimmed
  curved faces (research/cam/gaps-plan.md 1c). A flat or a slot that notches the round is taken
  exactly. Live ops on a second operation (`from:`) come later.
- **Posts.** `linuxcnc-lathe` posts live ops with LinuxCNC's own words, each read from its
  G-code reference: the C index `G00 C..`, then `G94`, `S.. $1`, `M3 $1` (the live drive as
  spindle 1), the moves (X a diameter, Y, Z; F in mm/min), then `M5 $1`, `G95`. Spindle 1 being
  the live drive, and the main spindle switching to its C axis, are your configuration's (HAL):
  the dialect's `c_on` and `c_off` are empty. The C index and the live start come at the op's
  start, outside the stock, where turning the stock cannot meet the tool. `fanuc-lathe` and
  `haas-lathe` refuse a live op: their live-tool and C-axis codes (on Haas M133, M135, M154,
  M155; on Fanuc the builder's M codes) have no source anyone here has read.

## Cutting data

When the part names its stock, each turning and boring op runs at cited cutting data (vc m/min, f
mm/rev, ap mm), and the op's reply carries it (`cutting {vc, f, ap, source}`):

- A holder with a library insert (`lathe_tool(holder:, insert:)`) takes the insert's own maker row
  (forge-tooling `Insert::preset_for`): the row of its grade naming the stock material, else that
  grade's lead row. With no grade on the record, it takes the slowest grade's row.
- A built-in tool, or an insert with no row for the group, takes the group's generic class: the
  10th percentile of the makers' insert rows (`[[turn_generic]]` in forge-tooling's
  data/generic.toml), keyed on the material family where at least two makers cover it.
- Grooving, part-off, threading and drilling keep their own data. So does every op on a part that
  names no stock, and the reply's `cutting` is then null.

## What is certified

- G1: the insert keeps the op's leave from the part (less tol); a thread keeps off the part less
  its declared band.
- G2: every body of the tool keeps the fixture clearance from the chuck.
- G3: every body keeps the rapid clearance from the in-process stock on a rapid; the holder keeps
  the holder clearance from it on every cut.
- G5: with a machine, the turret station, the spindle's range (CSS under the G50 clamp), and the
  joints (placed) or the spans (not placed).
- G6: the posted text reads back as the program; the path it means is the one checked.
- G4: the leftover, listed with a reason: "nose radius r" (an inside corner no disc of radius r
  reaches, decided to within 2·tol: every piece of its boundary is r − 2·tol from where such a disc's
  centre can be; r the smallest finishing nose or grooving blade corner that holds it) or "uncut"
  (a band left by a leave among them).

The tool is checked as a solid, below centre height too (the insert's body falls away by its
clearance angle, and its points off the centre plane are further from the axis). Why a check in
the (ρ, z) plane is a check in space: verify/forge-cam/ForgeCam/Turn.lean.
