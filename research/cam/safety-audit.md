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
