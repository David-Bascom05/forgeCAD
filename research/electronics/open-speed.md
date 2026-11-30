# Opening electronics documents: where the time went

The owner reported that opening a PCB layout, schematic or part took 30 s or more. This note
measures every example under `examples/electronics/`, names the hot spots and records what was
changed. Every answer stayed byte-identical (see [Correctness](#correctness)).

## Method

- **CLI**: `forgecad pcb F --json` for boards and footprint libraries, `forgecad schematic F --json`
  for schematics and symbol libraries, and `forgecad export F pcb-fab` for the fabrication zip.
  Release build, wall-clock, on a 4-core cloud VM. "After" figures are the best of three runs.
  "Before" figures are single runs of main: the two routed boards took 12 to 20 minutes per run.
- **App**: `interface/forge-render/tests/electronics_open.rs` opens every example through the
  shell's editors (`shell::pcb::Editor::open`, `shell::electronics::Editor::open`), the work done
  before the first frame. The container has no GPU adapter, so no frame was drawn or timed.
- **Web**: `benchparts open F` built for `wasm32-wasip1` and run under Node's WASI
  (`tools/wasi-run.mjs`). This is the web build's compute, single-threaded. The time includes
  Node's start and the warm-up of a 17 MB module, about 0.1 s for `noop`.
- **Profiles**: callgrind (no hardware counters here), `--inclusive=yes` and `--tree=caller`.
  gdb stack samples were taken of the 12-minute runs.

## Before and after (CLI, seconds)

| Example | Kind | `pcb` main | `pcb` now | `pcb-fab` main | `pcb-fab` now |
|---|---|---:|---:|---:|---:|
| fan-controller/compact-six-amp-pin-escape | board | 756.3 | 0.64 | 1073.7 | 0.74 |
| fan-controller/compact-six-amp-routed | board | 766.3 | 0.69 | 1174.2 | 0.80 |
| fan-controller/six-amp | board | 2.41 | 0.09 | 2.28 | 0.14 |
| fan-controller/compact-density | board | 2.29 | 0.09 | 2.25 | 0.11 |
| fan-controller/independent-compact | board | 2.21 | 0.09 | 2.27 | 0.16 |
| fan-controller/compact-six-amp | board | 2.15 | 0.12 | 2.30 | 0.13 |
| fan-controller/compact-adjacent-ports | board | 2.11 | 0.10 | 2.18 | 0.13 |
| filter-bank | board | 1.29 | 0.11 | 1.30 | 0.19 |
| fan-controller/fan-controller | board | 1.21 | 0.16 | 1.34 | 0.30 |
| fabrication-controller, controller-board | board | ≤ 0.02 | ≤ 0.01 | ≤ 0.02 | ≤ 0.01 |
| every footprint library | library | ≤ 0.011 | ≤ 0.008 | | |
| every schematic and symbol library | schematic | ≤ 0.032 | ≤ 0.037 | | |

The schematics were never slow in the CLI. The largest are fan-controller/six-amp-schematic
(141 kB) and fan-controller/controller (134 kB), at 25 to 35 ms for any query (ERC, netlist, BOM,
board hand-off). In the app, every schematic opens in 20 ms or less (`electronics_open`).

### App open (Editor::open), now

Measured while other jobs used the remaining cores:

| Example | Cold open | Opened again in the same process |
|---|---:|---:|
| compact-six-amp-pin-escape | 1.0–1.1 s | 0.16 s |
| compact-six-amp-routed | 0.44 s (its zones shared with pin-escape) | |
| fan-controller | 0.31 s | 0.18 s |
| other fan-controller boards, filter-bank | 0.09–0.14 s | |
| every schematic | ≤ 0.020 s | |

On the board, about 85% of the remaining open is the pours, 10% is DRC (`Board::check`) and 3% is
loading the linked schematic.

### Web (wasm32-wasip1 under Node, `benchparts open`: compile and DRC), now

| Example | wasm | native (same command) |
|---|---:|---:|
| compact-six-amp-pin-escape | 1.47 s | 0.81 s |
| fan-controller | 1.15 s | 0.27 s |
| compact-density | 0.65 s | 0.10 s |
| fan-controller/controller (schematic) | 0.40 s | 0.02 s |

## Hot spots found

1. **Copper pours (`Board::refill`): 99% of every slow board.** Each zone subtracts each
   clearance obstacle from its fill one at a time, through forge-cam-geom's exact region boolean.
   Each boolean then repeated four whole-region steps:
   - It validated the whole growing fill again, testing every pair of its pieces (O(n²)).
   - It met every fill piece against every obstacle piece.
   - It located every split piece by scanning every element.
   - It linked the result with an O(n) scan per step.

   So one zone cost O(obstacles × n²) exact operations. On the routed boards that came to about
   2.5·10¹² instructions. 64% of the remainder, after the first fix, was making exact numbers
   (`region::exact`) for the whole fill on every step.
2. **DRC broad phase**: `Shape::near` ran exact segment distances for pairs whose boxes were
   already far apart. 17% of a pin-escape open after the pour fixes.
3. **Boolean result cache**: this cache hashed and copied the whole fill on every pour step and
   never hit. It cost 10% after the pour fixes.

Nothing else measured more than a few percent: parsing, library loading, the schematic link, ERC,
the scene and the fabrication writers.

## What changed

All of it keeps every answer, and the order of every answer, as it was.

- `kernel/forge-cam-geom/src/boxes.rs`: a uniform grid over piece boxes. Validation's pair
  meets, the boolean's meets and point locations, and `link`'s next piece now ask only the pairs
  whose boxes meet. The pairs left out are exactly those the exact tests answer "no" for at their
  first (box) test, without touching the exact context. The others are asked in the same order.
- `region::validate`: verdicts are kept by loop content: a loop on its own, two loops' meets, and
  whether a loop's first point is inside another. These are pure functions of the numbers. A pour
  is the same loops with one more each step, so only its new loops are checked.
- `boolean::arrange`: a piece whose box is apart from the other region is outside it, so no exact
  point is made for it. A piece met nowhere is one piece, so it is not sorted.
- `boolean_local`: loops of A whose box is apart from B's box meet nothing and lie outside B, so
  the whole boolean keeps them as they are and links each one alone. Those loops are given out
  rounded, as `link` would, in the order `link` would give them, and only the near loops are
  arranged exactly. A is still validated whole, from the memo, with exact pieces made only for
  loops that have no verdict yet. Small regions, regions with arcs, and any failure go to the
  whole boolean, which gives the same answer or the same first error. The kernel test
  `local_boolean_is_the_whole_one` compares the two paths for all three operations.
- The boolean cache is skipped for regions of 64 or more line-only loops.
- `pcb/pour.rs`: zones fill on all cores (`forge_lang::par::map`): each zone reads the other
  zones' boundaries, never their fills. Each zone's fill is a `Plan` (its boundary, every
  clearance in order, its thermal pads) and is filled once per process, so an edit in the app
  refills only the zones the edit reaches.
- DRC: `Shape::near` says no at once for boxes more than the gap apart. Same-net pairs that are
  already joined skip their contact test.

## Correctness

- `interface/forge-lang/tests/electronics_digest.rs` hashes 391 answers over every example: each
  board's report (DRC included) and every fabrication file (Gerber, drill, BOM, pick and place,
  review), and each schematic's report, ERC, netlist, BOM, BOM CSV and board hand-off. The kept
  digest was produced by **main's** code (a worktree at origin/main, 1083 s), and the branch
  matches it.
- The same test passes as `wasm32-wasip1` under Node (`cargo test --target wasm32-wasip1`), so
  native = wasm.
- Every CLI output (234 files, including each fabrication zip) was compared byte for byte with
  main's.
- forge-cam-geom's own tests pass, including the new grid and local-boolean tests.

## What is left

- The zone's outer boundary is near every obstacle, because its box holds the whole zone. It is
  made exact on every step, so the obstacles' points can be located against it. That is about
  half of the pin-escape board's remaining 0.6 s. Removing it needs one exact context kept
  across a zone's steps, so that unchanged pieces keep their exact form. That is a larger change
  to the proven core and is not done here.
- The app still runs DRC synchronously on open and after each edit, about 0.08 s on the largest
  boards. Moving it to the background job system is a visible change, being coordinated with the
  electronics UX rework.
- No first drawn frame was timed: this container has no GPU adapter.
- An electronics open-time line for the speed gate: `benchparts open FILE` is in place (an
  example opened as the app opens it), and its exact callgrind counts were taken by hand (main
  → branch: fan-controller 11.65·10⁹ → 2.94·10⁹, compact-density 20.76·10⁹ → 0.65·10⁹,
  controller schematic 0.1247·10⁹ → 0.1247·10⁹). gate.sh does not list them yet:
  pre-verify's gate requires main and the branch to give the same set of lines, so a line that
  main cannot count is refused. Adding it needs a decision on that rule first.
