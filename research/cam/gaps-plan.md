# CAM gaps: state, design, order

2026-11-30. These are the CAM gaps the repo audit found, each checked against the code on main at
51b35d07, with a design, a size and a place in the order. Each area lands as its own PR from
`claude/repo-review-mbdrlj-camgaps-<area>`, cut from current `origin/main`.

Sizes: S is under a day, M is 1–3 days, L is about a week, XL is more than a week.
"Certification may never get weaker" holds for every area. A program that was refused before stays
refused, unless the refusal was wrong; each such case is listed in that area's PR.

## Coordination

| With | Agreed / asked |
|---|---|
| CAM safety worker | It is fixing negative clearance, the hub_turn rapid, multi-setup work offsets (`Rec::Wcs` is pushed only once per program today, `forge-cam-lang/src/lib.rs` ~10528) and program stops. Manual stops (D) and the second turning op (I) build on its PR. Until that PR is on main I touch no certifier clearance or offset code. |
| Machines worker | It makes the real Haas meshes the collision geometry. Proposed split for L: it owns the posed bodies (mesh → link → pose); I own the certifier sweep, refusals, CLI and docs. Area 3 does not start until this is agreed. |
| Gaps worker | Edge picking to stable text is on main: `forge_lang::anchors::find` → `Anchors.edges` (`edges(between: (A, B))`), `gui_fgmarks.rs` `fg_window_edges`, `shell/fgtool.rs` slots. Tangent-chain walking is mine (F), built on `Anchors.edges`. |
| UX lead | `research/handoff/CAM-UI.md`. Every visible change gets fresh shots under `research/cam/shots/` at the branch head, and an OK (STANDARD §11). |

## State and design, item by item

### 1. Milling

**1a. Side-face setups — part exists. Size L. Area G.**
- *State:* `SetupIn` (cam-lang lib.rs:313) has an origin, `wcs`, `at`, stock, fixture and `from:`.
  The only reorientation is `from:`, a fixed flip about X: `(x,y,z) → (x,−y,h−z)`
  (`Cam::turned_part`, `lower::turned`, `InProcess::turned`). Every op and the checker assume the
  tool axis is +z in the setup frame (`forge-cam-geom/src/tool.rs:56`).
- *Design:* add `face: <planar face anchor>` to `setup` (for example `face: base.side(plan.outline[1])`,
  or `face: @handle`). It names the face that points at the spindle, with an optional
  `spin: 90deg` about that face's normal. The setup gets a `frame: Rigid` (proper rotation and
  translation) whose +z is that face's outward normal. The rotation is exact for axis-aligned
  faces; otherwise it is the rational nearest rotation, refused if its error exceeds tol/100.
  - Generalise `turned` to `frame`: faces, in-process stock and fixture are all carried into the
    setup frame. The checker stays z-up, so G1–G6 and their Lean proofs carry over unchanged. Only
    the transform is new; it is exact (rational) and tested.
  - Stock carries over through `from:`; the in-process stock moves rigidly with the part.
  - Fixture, stock and work offset are per setup, as today. The WCS origin keywords
    (`top-center` …) are taken in the new frame.
- *Tests:* a bracket machined on three faces. The in-process stock is carried through each setup.
  A tool that would cut a face finished in an earlier setup is refused.
- *Done (batch B):* `setup(.., up: "-y", spin: 90)` with axis words in place of a face anchor
  (exact by construction: the 24 quarter-turn poses, `forge_cam::pose`). The part's B-rep is moved
  by `forge_asm::check::rigid_copy` (each coordinate moved or negated, no rounding) and lowered
  again, so the conventions and the checker are untouched; holes and the box move with it. Model
  heights and chains are taken where the pose keeps z or reverses it, refused (with the fix)
  otherwise. Carried stock: exact for z kept or reversed (`InProcess::rotated`), the box alone after
  a side turn (Pose.lean `box_only_superset`: more material, never less). G4 is not computed for a
  part that is not 2.5D in the posed frame, and the certification says so. Face anchors
  (`face: f.base.side(..)`) and non-axis-aligned faces are left for later.

**1b. Cutter compensation — the post and the simulator have it, CAM does not. Size L. Area E.**
- *State:* forge-post has `Rec::Comp`, `CompSide`, `comp_*` keys and `comp_rules`, but only
  linuxcnc.toml sets them. The forge-machine simulator applies compensation (`comp.rs`). CAM never
  emits it, the certifier drops `Motion::Comp`, and the language has no `comp:` argument.
- *Design:* `contour(.., comp: "computer"|"wear"|"inverse_wear"|"control")`, default `"computer"`
  (today's output, unchanged).
  - wear: the posted path is the tool centre, G41/G42 with D = the tool number.
    inverse_wear: the same path with the other side.
    control: the posted path is the part contour, with D holding the radius.
  - Lead-in and lead-out: comp switches on at the lead's straight line, which must be at least the
    tool radius long, and off on the lead-out line. Anything shorter is refused with a fix.
  - Certification sweeps the worst case.
    - Wear and inverse wear: the certifier sweeps the centre path with a cutter of radius
      `r + w_max` against the part, and `r − w_max` against nothing (the part must still be cut
      clean). `w_max` is a setup or machine value (default 0.1 mm).
    - Control: the certifier computes the compensated centre with forge-machine `comp::apply` on
      the read-back, for `r ± w_max`. It certifies both, and refuses a corner the control could
      gouge on (an inside corner smaller than the radius).
  - `comp_*` keys go into fanuc, haas, haas-hsm, siemens, mach3/4, centroid and masso, each cited.
    A dialect without a cite refuses comp, as today.
  - Lean: a lemma that if a path clears with radius `r + w`, the same path clears with every
    radius ≤ `r + w` (from the existing ρ-monotonicity, `sd_hyp_mono`).
- *Tests:* post reference output with G41 D on a lead line, then G40. A lead line that is too short
  is refused. A contour whose wear sweep gouges is refused while its zero-wear sweep would pass.

**1c. Freeform 3D finishing — exists for analytic faces. Size XL. Area K.**
- *State:* parallel, waterline, zlevel, scallop (geodesic), pencil, rest, steep/shallow, spiral,
  radial and flat are all built in. They drop-cut on the lowered B-rep: plane, cyl, cone, sphere,
  torus. Procedural and NURBS faces (blends, pipes, lofts) are refused by the lowering
  (`lower.rs:155`).
- *Design:* a `Surf::Patch` in forge-cam-geom: a NURBS or procedural face given by a certified
  enclosure. That is an interval Bézier hull per subdivided patch, from forge-curved's
  subdivision, with a rigorous distance lower bound.
  - The drop and the gap are bounded by branch and bound on that hull. This is the same `certify_bb`
    route non-prism faces already take, so certification is no weaker; it is only slower.
  - Toolpaths use the patch's point evaluation for the drop (a fast path). They are then certified
    by the B&B.
  - The strategies need no change: they take any `DropCutter`.
- *Tests:* a lofted mould face finished with parallel, scallop and waterline. Each is certified;
  a gouging stepover is refused. Speed is measured.

**1d. Edge and chain selection — none in CAM. Size L. Area F.**
- *State:* `contour` cuts the whole outer or inner section and `edge_break` chamfers every top
  edge. In the app, `CamWs::pick` maps a pick to a hole or sketch only.
- *Design:*
  - The value `V::Edges(part, ids)` comes from the forge-lang selectors already in the part's text:
    `edges(between: (a, b))`, `edges(of: f, crease: "convex")`, plus a new `chain(E)` that walks
    tangent-continuous edges from E (in forge-lang, so the part side gets it too).
  - `contour(op, chain(edges(between: (base.side(plan.outline[0]), base.end))), ..)`,
    `chamfer(op, E, size:)` and `deburr(op, E, size:)`. The chain becomes an open or closed `Region`
    path; the side comes from the faces' material side. `edge_break` keeps its behaviour when given
    no geometry.
  - App: a `Kind::Edges` field. Picks go through `Anchors.edges`, as `fg_window_edges` does, and the
    text written is the stable selector. Unnamed edges are refused in the status line, as on the
    part side.
- *Tests:* a contour on a chain is certified. A chamfer on picked edges produces the expected
  reference output. The chain's text survives a rebuild that renumbers faces.
- *Done (batch B):* closed chains for `contour`: `contour(.., chain: chain(f, "EDGES"))`, the edges
  by the part's own expression (`edges(of: boss)`, `'` for a quote, asked on the finished part as
  `f.base.end` heights are) or by their handles (`@e…`, hashes of the edges' stable names, so they
  survive a rebuild that renumbers; the same handles `forgecad query F edges ..` lists). Lines and
  horizontal arcs at one height, joined into one closed loop, turned counter-clockwise, mirrored for
  a setup turned over; its height is the default `to:`. Open, branching, tilted or several-loop
  chains are refused, said where. The app writes handles from picks (an edge picked again leaves the
  chain), so unnamed edges are pickable too. Lean: verify/forge-cam Chains.lean (the join's loop is
  closed and uses every edge; reversal and the mirror keep it closed). Still to do: open chains
  (a side from the faces' material), `chamfer`/`deburr` on edges, tangent walking (the gaps worker's
  forge-lang `chain(E)`).

**1e. Manual stops — the reader and simulator know M0/M1, the post and CAM do not. Size S–M. Area D,
after the safety PR.**
- *State:* the simulator has `Ev::Stop{optional}` and `Happening::Stop`. forge-post has no `Rec`
  for a stop; its reader treats M0 as GRBL's tool change and refuses M1.
- *Design:* build on the safety worker's program-stop record (or add `Rec::Stop{optional, msg}` if
  it has none). Two ways to place a stop:
  - `stop("Flip part, clear chips", optional: false)` as an op between ops.
  - `stop_before: "msg"` on any op.
  
  Dialect keys `stop`/`optional_stop`, with cites. The message is a comment with the dialect's
  strip set. The certifier treats a stop as a state boundary: no motion, spindle and coolant
  assumed off after an M0 if the dialect says so. Program order and the timeline show it.
- *Tests:* reference output and round trip on every dialect that cites the codes. A dialect without
  a cite refuses the stop.

**1f. 3+2, then 4/5-axis simultaneous — machine side partly there. Design first, last. Area O.**
- *State:* forge-machine has rotary joints, interval forward kinematics, trunnion records,
  collision checks with rotary links, and SINUMERIK TRAORI with the axes held (`traori_q`).
  G43.4 and G68.2 are refused. forge-post is XYZ only. The certifier's `Move` is translation-only,
  with an axisymmetric z-up `Body`.
- *Design (written before code, as `research/cam/5axis.md`):*
  - 3+2 is 1a with the frame reached by rotating the table or head. The machine model's
    kinematics give the A/B/C angles for a frame (both solutions, the chosen one by travel and
    shortest move). Post: `G68.2`/`G53.1` (Fanuc/Haas DWO `G254`), `CYCLE800`, `PLANE SPATIAL`,
    each keyed and cited. The certifier is unchanged (a z-up setup frame). forge-machine checks
    travel and machine-body collision at the posed rotaries. Lean: nothing new for the cut; G5
    travel extends to the rotary joints.
  - Simultaneous motion: tool-axis vectors per move; RTCP/TCP posts (`G43.4`, `TRAORI`, `M128`).
    - Singularities: the C axis near B = 0 is flagged and refused within a cone unless linearised.
    - Certification: the swept volume of a tool whose axis turns is enclosed by interval kinematics
      per segment (`kin::ipose`, already used for machine bodies). It is subdivided until the gap
      bound clears, so the check is sound and only conservative.
    - Lean: the enclosure lemma (a swept body lies inside the union of the posed interval hulls)
      over the existing `Hypograph`/`Spec`. What the model cannot reach (float kinematics) is named.
- *Size:* 3+2 is L after 1a. Simultaneous is XL+.

### 2. Turning and posts

**2a. Second operation — single setup only. Size L. Area I, after the safety PR.**
- *State:* `lathe_setup` has one chuck and one spindle and no `from:`, and the lathe post writes no
  work offset. forge-machine models a sub-spindle (`Kind::MillTurn`, multi-channel `multi.rs`,
  haas-ds-30y).
- *Design:*
  - `lathe_setup(.., from: S1, flip: true, chuck: .., wcs: 55, z_shift: ..)`: the re-chuck. The
    in-process profile from S1 is mirrored in z.
  - `spindle: "sub"` with `transfer(z: .., grip: ..)`: a sub-spindle pick-off, posted as the
    machine's transfer sequence (keys, cited).
  - The lathe post gets `wcs` keys and `QRec::Wcs`. The certifier starts from the carried profile,
    not the bar, and refuses a grip on a face that is not yet turned.
- *Done (batch B):* the re-chuck, `lathe_setup(f, chuck: .., from: op1)`: the piece op1 parts off
  (its exact stock from the blade's far side, grown by 1 µm), turned end for end (z ↦ back + front −
  z), is the stock (`Setup::start`; the columns model covers it with `Stair::cover`); the jaws grip
  its widest in their band, which must be turned (`check_grip`: within tol of the part) with the part
  not behind them. Each operation posts its own program with the control's active offset. Lean:
  TurnSecond.lean. Not yet: `wcs:` on the lathe post, the sub-spindle transfer.

**2b. Cross holes and flats, live tooling with C and Y — machine data only. Size XL. Area J.**
- *State:* `Turret.live` and the TurnMill kinds exist, but there is no G112/G107, no C or Y words
  and no live-spindle codes.
- *Design:*
  - `turn_drill(.., at: angle(C), axis: "x")` and `turn_mill_flat(..)` run as milling ops in a frame
    at the C angle: radial (C held, X tool axis), or axial on the face (C held, Z axis).
  - Polar (G112) and cylindrical (G107) interpolation come later.
  - Certification reuses forge-cam's milling checker in that frame (1a's frame code), against the
    turned profile as the part.
  - Post keys: `live_cw`, `live_stop`, `c_on`, `c_index`, `y` words, each cited.

**2c. Turning feed overrides and coolant per op — none in turning; milling coolant is per program.
Size M. Area C.**
- *Design:*
  - `feed:`, `vc:`, `rpm:` and `coolant:` on every `turn_*` op.
  - `coolant:` on every milling op, overriding `program(coolant:)`, checked against the machine's
    `coolants`.
  - The lathe post gets coolant keys and `QRec::Coolant`.
  - The UI gets the fields in the op sheet.

**2d. Fanuc probing — Haas Inspection Plus partly there. Size L. Area H.**
- *State:* `probe_wcs` (surface/bore/boss/web/pocket/corner) and `inspect` exist. The Haas macros
  are P9832/P9833/P9810/P9811, and bore, boss and pocket are refused on Haas. There is no G31 and
  no tool setting.
- *Design:*
  - A Fanuc skip G31 (`probe_move` key, cited) for `fanuc`.
  - The macro cycles P9812 (web/pocket), P9814 (bore/boss), P9815/9816 (corners) as `Rec`s with
    their exact motion envelopes.
  - Tool setting `tool_set(tool:, kind: "length"|"radius")` with P9851/P9853 or G37.
  - Probe moves are certified: each macro's motion is a published envelope (search distance,
    back-off), swept with the probe body against part, fixture and stock. A macro without a
    published envelope is refused, as today.
- *State after batch B:* not done. The cycles' motion (O9812, O9814, O9815/O9816) and the
  tool-setting macros are in Renishaw's H-2000-6222 chapters that no one in the project has read:
  Haas's copy answers automated reads with a bot challenge and Renishaw's link serves a page, not
  the PDF; the safety worker confirms nothing beyond the four cited Haas macros is recorded. So
  they stay refused, as every uncited probing record is. Unblock: someone reads those chapters
  (or the owner supplies the PDF) and the cites go in fanuc.toml/haas.toml as for O9811.

**2e. Custom posts — none. Posts are TOML data, so the sandbox is natural. Size M. Area B.**
- *Design:*
  - `program(.., post: file("shop-fanuc.post.toml"))`, plus
    `forgecad post check F.post.toml [--against REF.nc --doc D.fg]`.
  - The format is today's `[dialect]` schema, documented in `docs/posts.md`. It can say
    `based_on = "fanuc"` and override keys.
  - Sandbox: data only. There are no scripts and no includes. File size is capped. Templates may
    use only the known placeholders and keys (unknown keys are refused, as `Dialect::parse` does).
    A user post's uncited code is marked `user` in the reply rather than cited.
  - Every program posted through a user dialect is read back by forge-post and forge-machine and
    certified as today. A post that does not round-trip is refused.
  - Reference-output tests compare a user post against a kept `.nc`.

**2f. Inch output — the engine has it, the language does not. Size S–M. Area A (first).**
- *State:* forge-post has `PostOptions.inch` and exact `quant_ratio(x, k, 10, 254)`; the reader
  refuses the other unit. `program(..)` has no `units:` argument, and turning has no inch at all
  (G21 is in the lathe `safe_start`).
- *Design:*
  - `program(.., units: "inch"|"mm")` on milling and lathe programs.
  - Lathe dialects get `units_mm`/`units_inch`/`inch_decimals`/`inch_feed_decimals`/
    `inch_pitch_decimals`, with `{units}` in place of the hard G21.
  - Feeds are inch/min, or inch/rev on the lathe.
  - Round trip: a program posted in inch reads back to the same quantised moves, and certifies the
    same. The certifier works on the read-back in mm (exact ratio).
  - The UI gets a units chip on the NC program.

### 3. Verification

**3a. Machine bodies in certification — partly. Size L. Area L, after agreeing with the machines
worker.**
- *State:* `collide.rs` checks every pair of links, with interval poses and real `.fg` trees.
  `Cam::machine_run` uses it in the app only, with the fixture as boxes and without the in-process
  stock. `forgecad cam` does not run it, and `forgecad machine` uses envelopes.
- *Design:*
  - `Cam::certification` runs `machine_run` per setup on the posted read-back. It folds contacts in
    as a G7 "machine" rule, so they change the exit code.
  - The fixture is checked by its real faces, the stock by its in-process stages.
  - `run_setup` uses `check_with` + `real_trees`.
  - Display-only bodies stay unchecked, and are listed in the reply as such.

**3b. Part-holding checks — geometry yes, force no. Size L. Area M.**
- *State:* vise opening, clamp depth, soft-jaw seat, chuck grip range and length are checked, and
  cutting into the fixture is certified (G2). `hold_down` (vacuum) and `overhang` are tests only.
  There is no clamp force, pull-out, lift or thin-wall check.
- *Design:*
  - A G8 "held" rule per op, from the cutting force model forge-cam already has for feeds (tangential
    and radial force from kc, ap, ae, fz).
  - Vise: μ·F_clamp·2 ≥ sf·F_cut, where F_clamp comes from the vise record or a user torque.
  - Chuck: torque μ·F_grip·r ≥ sf·F_c·r_cut, and pull-out along z.
  - Lift: the moment about the jaw edge.
  - Grip length ≥ the record's minimum.
  - Thin walls: the wall left at each stage (from the in-process stock), against a minimum
    `t ≥ k·h` or a warning.
  - Each rule is refused or warned with the measured value, the limit and a fix. Inputs that are
    not given are `unknown` and show as not checked, never as passed.
- *Done (batch B):* the vise rule (G8): 2 μ F ≥ 2 Fc per milling op, μ 0.1, F the record's
  `clamp_force`, Fc = 2 M / D at the op's resolved torque; refused with the fix, "not checked" when
  the record or the cut does not give the numbers (the op's `held`). Still to do: chucks (torque and
  pull-out), lift about the jaw edge, grip length, thin walls.

**3c. CLI release gate — `forgecad cam` exists, the gate does not. Size M. Area N (second).**
- *State:* `forgecad cam F --json` returns 0 (full), 3 (all but G4/G5) or 1 (refused). Nothing
  runs it over the shipped examples in CI, and machine collisions are not in its verdict.
- *Design:*
  - `forgecad cam F certify [--json] [--strict]`: the whole program, every setup, through
    certification, read-back and the machine simulation (once 3a lands). Typed JSON.
    Exit 0 = clean; 1 = any violation; 3 = a partial certification, which is a violation under
    `--strict`.
  - `forgecad turn` documents are included.
  - CI step in forge-cam.yml: every `examples/machined/*_cam.fg` and `*_turn.fg`, and every
    `examples/machine/*.toml`, against a checked-in expectation list (`examples/machined/CERTIFY`):
    each example must certify as listed, and a regression fails the step.

## Batches (the owner's direction, 2026-11-30)

The order below is kept, landed as three PRs:

| PR | Branch | Areas |
|---|---|---|
| A, posts and gate | `claude/repo-review-mbdrlj-camgaps-posts` | 1 units, 2 gate, 3 custom posts, 4 overrides, 5 stops (waits for the safety PR), 6 comp |
| B, geometry and setups | `claude/repo-review-mbdrlj-camgaps-setups` | 7 chains, 8 side faces, 9 probing (blocked: no cited source), 10 second op, 12 holding (11 machine bodies moved to the machines worker, the owner's direction) |
| C | `claude/repo-review-mbdrlj-camgaps-axes` | 13 live tooling, 14 freeform, 15 5-axis (design first); then idle for the owner's review |

Every extension of the `.fg` language in a PR extends its Lean in the same PR: its row in
research/forge-lang/lean/COVERAGE.md, and where it applies the CAM Lean in verify/forge-cam.
All functionality is our own; nothing is added as a dependency.

## Order

| # | Area (branch suffix) | Items | Size | Blocked on |
|---|---|---|---|---|
| 1 | `units` | 2f inch output, milling and lathe | S–M | — |
| 2 | `gate` | 3c CLI certify and CI over examples | M | — |
| 3 | `posts` | 2e custom posts | M | — |
| 4 | `overrides` | 2c feed/coolant per op | M | — |
| 5 | `stops` | 1e manual stops | S–M | safety PR |
| 6 | `comp` | 1b cutter compensation | L | safety PR (certifier) |
| 7 | `chains` | 1d edge/chain selection | L | — |
| 8 | `faces` | 1a side-face setups | L | safety PR (offsets) |
| 9 | `probing` | 2d Fanuc probing | L | — |
| 10 | `secondop` | 2a turning second op | L | safety PR |
| 11 | `machine` | 3a machine bodies | L | machines worker |
| 12 | `holding` | 3b part-holding | L | — |
| 13 | `live` | 2b live tooling C/Y | XL | 8 |
| 14 | `freeform` | 1c freeform finishing | XL | — |
| 15 | `5axis` | 1f design, then 3+2, then simultaneous | XL+ | 8, 11 |

Every PR runs these gates: fmt, clippy -D warnings (native and wasm), workspace build and tests,
the CAM digest (each re-pin justified in design.md), native = wasm, the L6 step, the Lean builds,
and the speed gate.

## Found on the way

- Multi-setup programs posted without `split: "setup"` keep the first setup's G5x, because
  `Rec::Wcs` is pushed only once per program (cam-lang lib.rs ~10528). The safety worker is fixing
  this.
- `setup(wcs:)` is a 0-based index (0 = G54), but `probe_wcs(wcs:)` takes 54..59. This should be
  unified in H with a deprecation (both accepted, old one linted).
- The CAM UI's lathe dialect list is a hard-coded copy (`shell/cam/ui.rs` ~2036), not
  `forge_turn::post::DIALECTS`. Fixed in A.
