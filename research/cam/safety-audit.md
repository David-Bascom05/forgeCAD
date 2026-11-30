# CAM safety audit (2026-11-30)

Three bugs relayed by the owner, each a program certified that would crash a machine, and an audit
of the certifier for the same classes. Every fix has a test that fails without it. PR 1 fixes the
three bugs. PR 2 has the audit's further fixes.

## The three bugs: root causes

### 1. A negative fixture clearance certified a cut into the vise

`vise(.., clearance: -50)` was read with `get_num` and passed to `ops::certify_with` as `fclear`.
The fixture check's limit *is* the clearance as given (`limit = fclear`). The face pre-filter
used `limit.max(0.0)`, so the jaws' faces were still visited, but the distance test then accepted
any signed distance ≥ −50: 50 mm of overlap with the jaws certified in full
(`tests/limits.rs`: the contour that is refused `fixture_collision` at the default clearance was
certified at −50). The same path took the setup's `clearance:` (rapids and holders against the
part, every body against the stock on a rapid) and `tol:` (a cutter's limit is −tol, so a tol as
deep as a feature certified a gouge that deep). A NaN passes every comparison, so it certified
anything. Turning had the same: `lathe_setup(.., clearance:, holder_clearance:, rapid_clearance:,
tol:)` went straight into `Setup`.

**How it got past the proofs.** Every clearance statement the checker rests on assumes the
clearance is positive: `clear_of_frontier`, `certified_clear`, `G2open_of_closedForm`,
`G3_of_closedForm` (verify/forge-cam, `hc : 0 < c`) and `turn_clear`. The proofs are right, but
nothing at run time established `0 < c`: the runtime check was a faithful implementation of a
theorem whose hypothesis was never checked. (At c ≤ 0 the open c-neighbourhood is empty, so G2's
statement says nothing.) The bug is in the gap between the proof's hypothesis and the inputs.

**Fix.**
- forge-cam-lang `get_limit`: `clearance:` (vise, workholding, setup) is a finite length over 0
  (the proofs' hypothesis) and at most 1000 mm. `tol:` is in [0, 0.5] mm. Anything else is
  refused, typed `BadLimit`, with the fix `SetArg K: DEFAULT`.
- forge-turn-lang `limit`: the same for `clearance`, `holder_clearance`, `rapid_clearance`
  (over 0) and `tol` ([0, 0.5]).
- Defence in depth, for any caller: `forge_cam::ops::bad_limits` makes `certify_with` refuse the
  path (rule `bad_limit`) on a negative or non-finite limit, before any check. forge-turn's
  `Setup::check` refuses the same.
- Tests: forge-cam-lang `tests/limits.rs`, forge-turn-lang `tests/limits.rs`.

### 2. hub_turn.fg: a rapid through the part wall

The lathe post (forge-turn `post.rs`) writes each op as T, spindle, `G00` to the op's start, then
its steps. `posted_moves` reads the text back into each op's moves and *forgot the position at
every op boundary* (`at = None` on `Motion::Op`). So the first G00 of every op, the move from
where the last tool stopped to where this one starts, was never a move: nothing checked it, with
any tool, against anything. The program also had no tool-change position: the turret indexed
wherever the last op ended.

In hub_turn the ID thread (T8) ended at X26.376 Z2, in the bore mouth. The part-off blade (T10)
then went `G00 X68. Z-83.` in one block, diagonally through the hub's wall from Ø26 to Ø68 over
85 mm of Z, and the program was certified in full. Checking the links found a second hidden
crash: the bore finish (T6) came from the rough bore's end diagonally into the bore mouth, and
its planned start lies 1 mm above the entry chamfer's profile, 0.18 mm from the roughing stock
at rapid speed (the rapid clearance is 0.2).

It was not a frame or diameter-mode error: the read-back halves X correctly
(`p[0] / (2 · scale) − tip`). It was a G00 never swept.

**Fix.**
- `posted_moves` keeps the programmed point across a tool change, so each op's first move runs
  from where the last tool stopped, checked with the new tool's bodies (its reference point is the
  programmed point less the new tool's tip vector). After a home the position is the machine's,
  not the program's: no move is made from it.
- `post::quantize_indexed`: between ops the turret indexes at an index point, reached one axis at
  a time: out along Z at the X the op ended on, across in X; the next tool across, then in along
  Z. A control whose G00 is non-linear (each axis at its own rate) moves along the same lines.
  `lathe_program(.., index: (X, Z))` names the point; by default 2 mm outside the bar and 2 mm
  before its front. Every leg is read back and certified.
- forge-turn `finish_skip`: a finish rapids no nearer than `APPROACH` before the front face and
  feeds in from there (a bore's first point is down its entry chamfer, beside the roughing stock).
- hub_turn.fg names its index point, X70 Z3. Its plan is now: each op out along Z to Z3, across
  to X70, index, across to its start's X, in along Z.
- Tests: forge-turn-lang `tests/links.rs` (the hub's ops joined straight are refused at the
  part-off's first move against the part; an index point whose links cross the part is refused;
  the hub certifies in full through X70 Z3).

### 3. A three-setup program: one work offset and no stop

`program((op1, opj, op2), ..)` in forge-cam-lang wrote `Rec::Wcs` once, before the first tool
(`if current_tool.is_none()`), and nothing between setups. Each op was certified in its own
setup's frame, which assumes the control is in that setup's work offset, but the text ran setups
2 and 3 in setup 1's G54, where their parts are not, with no stop to refixture the part. The
round trip could not see this: forge-post's `motions` dropped `Wcs` records and the reader
ignored G54-G59 and M00, so the read-back compared motion only. Every setup's `wcs:` defaults to
0 as well, so three setups in one program all claimed G54.

**Fix.**
- The post (forge-cam-lang `post`): at each change of setup, the spindle and coolant off, Z home,
  a comment for the operator, `Rec::Stop` (the dialect's new `program_stop`, M00), then the new
  setup's `Wcs`. The next tool is called afresh, with its spindle and coolant.
- Refusals, typed with the fix, before anything is posted (`setup_sequence`): `SameWorkOffset`
  when two setups of one program share an offset (`SetArg wcs: N on setup X (G5N)`);
  `NoWorkOffsets` on a dialect that writes none (heidenhain); `NoProgramStop` on a dialect that
  states no stop (GRBL, whose M0 is its tool change, and the cite-required dialects whose sources
  were not cited for M00 yet). `wcs:` is checked as a whole number 0..5 (`BadWcs`): a negative or
  fractional one was cast to an offset silently.
- forge-post: `Rec::Stop`/`QRec::Stop`, `Motion::Stop` and `Motion::Wcs`. `motions` reports
  them, `read` reads them (G54.. as the dialect's `wcs = "G{n}"`, M00 as its `program_stop`), so
  the round trip now compares the offsets and stops too. A dialect with no offset word drops the
  record. forge-machine's interpreter agrees (tests/gcode_vs_post.rs posts a second setup).
- Certification: `setup_records` walks the quantised records the round trip proved are the text,
  and refuses the program (`SetupSequence`) unless each op runs under its own setup's offset, a stop
  comes between two setups, no two setups share an offset, and no op's path changes the offset.
- `program_stop` is set where the dialect's source states it: fanuc, haas, haas-hsm (M00),
  linuxcnc (M0), pathpilot (M00, cited: Tormach's M00/M01/M02/M30 page).
- Tests: forge-cam-lang `tests/setups.rs` (bracket_cam's three setups as one program: refused
  `SameWorkOffset` with the fix at the default offsets; at 0, 1, 2 the text has G54 .. M00 .. G55
  .. M00 .. G56, each stop after M05, M09 and G28 Z0, every op certified; offsets out of range
  refused; GRBL and Heidenhain refuse the program).

## The audit

What can make a certificate wrong is narrow. The certifier checks the posted text's own path
against the models it is given. An input that only shapes the path (a step, a leave, a lead) can
make a bad path, and a bad path is refused. The inputs to fear are the ones that are the checks'
**limits**, the **models** of what the tool must miss (part, stock, fixture, chuck, tool, machine),
and anything the checker **assumes the control does** that the text does not say: where a move
starts, how a G00 moves, which offset and tool are active.

### (a) Numeric inputs

| input | before | now |
|---|---|---|
| fixture / setup `clearance:` (mill) | any number, the limit as given | over 0, at most 1000 (`BadLimit`); kernel refuses < 0 or NaN (PR 1) |
| `tol:` (mill, lathe) | any number; a large tol certifies a gouge that deep | 0 to 0.5 mm (PR 1) |
| lathe `clearance:`, `holder_clearance:`, `rapid_clearance:` | any number | over 0; `Setup::check` refuses < 0 or NaN (PR 1) |
| `wcs:` | cast `as u32`: −1 became G54, 1.5 became G55 | whole number 0..5 (`BadWcs`) (PR 1) |
| op `step:`, `stepover:`, feeds, speeds (mill) | `step: 0` on a contour **aborted the run** (capacity overflow: an endless list of passes); 0 or negative feeds and speeds read | over 0, every op number finite (`BadValue`, `check_op_numbers`) (PR 2) |
| lathe op `step`, `pitch`, `passes`, `d`, `peck` | unchecked | over 0 (`peck` ≥ 0), finite (PR 2) |
| `chuck(face:, grip:, jaw:, body_r:, body_len:)` | a negative or zero jaw became an untyped region error; negative sizes shrank the obstacle | sizes over 0, face finite (`BadValue`) (PR 2) |
| lathe `bar:`, `front:` | a NaN bar passed "the part is larger than the bar" | finite, radius over 0, in `Setup::check` (PR 2) |
| `lathe_program(index:)` | (new) | finite, X ≥ 0 (PR 1) |
| vise `clamp:`, `parallel:` | already refused out of range (fixture.rs / workholding) | unchanged |
| tool `stickout:` | already refused if not over the flute length | unchanged |
| the stock box | a box not holding the part is refused | unchanged |

Checked and not a hazard: `leave:` (mill) shapes the path only; the part check is at −tol
whatever the leave, so a negative leave is a gouge that is refused. `clear:` / `retract:` heights
shape the rapids, which are checked against part, stock and fixture.

### (b) Moves the certifier might not sweep

| move | finding | status |
|---|---|---|
| lathe: the first G00 of each op (the link from the last tool) | **never checked** (bug 2) | checked with the new tool; links go one axis at a time through the index point (PR 1) |
| lathe: the turret index itself | indexed wherever the last op ended | at the index point, clear of the work (PR 1) |
| lathe: the last tool to the home (`G28 U0. W0.`) | from the last op's end, unchecked, both axes at once | out to the index point one axis at a time first, checked; the home's own move goes from there (PR 2). Not modelled: the home position (machine data) |
| lathe: a two-axis G00 inside an op | checked as a straight line. A control with non-linear rapids (Fanuc parameter 1401 bit 1 = 0, each axis at its own rate) moves along a dog-leg inside the move's box | **open**: post every two-axis G00 as single-axis legs in a safe order (out first), or check the box. The links between ops are already single-axis |
| mill: a G00 that moves Z with X/Y (the first approach after a tool change, some links) | checked as a straight line. Same dog-leg question on a non-linear-rapid control | **open**, as above: split into XY at the higher Z, then Z |
| mill: the move from a tool change to the path's start | `G91 G28 Z0.` before M06 leaves the tool at machine Z top over the last XY; the first `G0 X Y Z` to the path's start is not a move of any span (the span starts at the start), like bug 2 | **open**: it is safe when the start is at or above every obstacle under the move (the paths start at their clear height), but that is not checked. Check it as a move from the last XY at the highest Z the setup's machine and placement give, or post XY first at the clear height and refuse a start below it |
| G1, arcs, helices | swept (forge-cam-geom), proven (verify/forge-cam) | no finding |
| probe moves | touch windows exempt from part and stock only, never the fixture | no finding |
| peck / chip-break cycles | expanded and checked for any retract parameter in range (`CYCLE_PARAMS`) | no finding |

### (c) Sequences

| sequence | finding | status |
|---|---|---|
| several setups in one program | one work offset, no stop (bug 3) | per-setup offset, M00, spindle and coolant off, Z home, refusals, read-back check (PR 1) |
| mill tool change | spindle stop, coolant off, Z home, M06, H, spindle and coolant per path | no finding |
| lathe tool change | M05 after each op, T with its offset, G50 clamp and G96/G97 per op | no finding. The lathe posts command no coolant at all: on purpose, but a reader should know |
| GRBL | M0 is its manual tool change | multi-setup programs refused (`NoProgramStop`) |
| probing `probe_wcs` | sets an offset inside the program (macro S word); ops after it are certified in the setup's frame | unchanged; `setup_records` only checks `Wcs` records |

### The proofs: what slipped past them, and how it is closed

- **Bug 1.** Each clearance theorem has `hc : 0 < c`. That hypothesis is now checked where the
  user gives the clearance, strictly: a clearance of 0 is refused too, because at c = 0 the
  statements say nothing. One c = 0 check remains, from inside the code: the support face under
  the stock when no workholding is declared (fclear 0, "no penetration"). It is outside the proven
  statements and is listed open (a c = 0 variant of `clear_of_frontier` would cover it).
- **Bug 2.** Not a proof gap in the geometry. The certified path left out moves the text has.
  G6 (`Post.lean`) proves the text reads back as the records, but the records the checker took
  per op did not start where the text puts the tool. Now `posted_moves` carries the position.
  The hypothesis "every motion of the text is in some op's checked moves" holds by construction
  (each motion after the first goes into the op it follows).
- **Bug 3.** Certification assumed each op runs in its setup's work offset, and no statement
  covered it: G6's Lean model is rapids, feeds, arcs and tool changes only. It is now a
  run-time check on the round-tripped records (`setup_records`), and forge-post's round trip
  compares offsets and stops. **Open:** add `wcs` and `stop` records to `Post.lean`'s model.
  They are modal state like `tool`, and the round-trip proof extends by the same cases.
- **G1 at leave ≤ tol** (found in passing): `G1` is stated with the unsigned distance,
  `δ − ε_in ≤ dist x y`. At δ ≤ ε_in (a finish, leave 0) it holds for any path, and
  `G1_of_closedForm`'s first branch proves exactly that. The runtime is stronger (signed distance
  ≥ −tol, or turning's dist(tool, P ⊖ B_tol) ≥ leave), but the proven statement says nothing about
  finishing gouges. **Open:** state G1 against the part eroded by ε_in (as turning's check does)
  and prove `G1_of_closedForm` for it.

### Shipped examples after the fixes

Every machining document in examples/machined was run (forge-cam-lang `run`, forge-turn-lang `run`
and `run_checked`). collar, hub, nut and shaft turn certify in full on both stock models. block_m6,
bracket, flange, mold_core, mold_core_finish, plate_break, plate_mark, slot_plate and well_island
certify. manifold_cam refuses as before, by design (SHOP-PARTS.md: tools and 3D roughing). No
example newly refuses. examples/machine/*.toml (simulations of their own G-code) pass
forge-machine-lang's tests/examples.rs.
