# Mainstream-CAD gaps: plan

The audit's gap list, checked against the code at `51b35d07` (main). Each item has its current
state with evidence, the design, and a size:

- **S**: a day or less;
- **M**: a few days;
- **L**: about a week;
- **XL**: more than a week, or research first.

Each area lands as one PR to main from `claude/repo-review-mbdrlj-gaps-<area>`. The branch is cut
from current `origin/main`, with main merged in before the work starts.

Every item carries the same obligations:

- Tests: language/kernel tests, plus a headless GUI test (`forge_render::gui::Headless`) for
  anything visible.
- Docs: `help forge` (`interface/forge-lang/src/reference.md`) and docs updated.
- UX: docs/ux/STANDARD.md followed. Shots come from `FORGE_UI_SHOTS` under `research/gaps/shots/`,
  and the UX lead gives an OK at the exact sha.
- Gates: fmt, clippy -D warnings (native and wasm), workspace tests, native = wasm, the speed gate.
  Existing parts must stay bit-identical (`tools/speed/bits.txt`) and existing sketches must solve
  the same.

## Status (PR A: sketcher, part modelling, params and inspection)

Batched by the owner into three PRs: A (areas 1–3), B (4–5), C (6–7, without 7f/7g, which wait
for the owner). PR A, from `claude/repo-review-mbdrlj-gaps-sketcher-3d`:

| # | Done as | Tests |
|---|---|---|
| 1a | `construction:` on every curve and shape; the Construction tool flips the chosen | `sketch_construction.rs`, GUI `sketch_gaps.rs` |
| 1b | Trim on lines, arcs, circles, rect and polygon sides, written back as rows | `tools.rs` tests, GUI |
| 1c | Live drag with the solver, minimal rows on release, freedom shown | `drag_all` test, GUI |
| 1d | `S.region(at: P)`: a face of the planar arrangement | `sketch_regions.rs`, GUI |
| 1e | `sketch S(on: space)`: points, lines, arcs, splines and 3D constraints; 3D Sketch tool (design: `sketch3d.md`) | `sketch_space.rs`, GUI |
| 2a | `scale(of:, by: k \| (kx, ky, kz), about:)`, kinds kept, typed refusal; Scale tool (Bodies) | `scale.rs`, GUI `model_tools_gaps.rs` |
| 2b | `shell(.., walls: [(FACES, t), ..])`; Shell form's Thicker Faces | `shell_walls.rs`, GUI |
| 2c | `sweep(.., corners: "miter" \| "round")`; Sweep form's Corners | `sweep_corners.rs`, GUI |
| 2d | a flat face as a loft profile; `tangent: true`; Loft form's Start/End Face, Tangent | `loft_faces.rs`, GUI |
| 2e | `configs(default:, ROW: {..})` with model states (`suppress:`, `instances:`), `--config`/`--state`, `part(F, config:)`, `F.fg#ROW`; Parameters dialog's Configuration picker (design: `configurations.md`) | `configs.rs`, GUI |
| 3a | Parameters dialog: equations (`SetParamText`), New, Rename, Make shared | `param_text.rs`, GUI `params_gaps.rs` |
| 3b | `.distance(B)`, `.angle(B)`, `.radius`, `.area`, `.length`; `MeasuredParam` | `measured.rs` |
| 3c | Inspect › Analysis: Zebra, Draft, Curvature | GUI `analysis_views.rs` |

Each language extension has its Lean entry (`Extension.lean`, `COVERAGE.md`).

Follow-ups, not in PR A:
- 1e: a finished 3D sketch is not drawn in the view outside its tool, nor reopened for drawing
  (edit its text); members on 3D sketches; its overlay draws over the solid without depth.
- 2a: per-axis scale of a sphere or a curved face off the axes is refused (typed).
- 2d: tangent to faces that lean off square (drafted or chamfered rims) is refused (typed).
- 2e: a configuration picker on an assembly occurrence; a family table as CSV (with PR B's BOM writer).
- 3c: curvature is from the view's mesh (approximate); exact curvature from the surfaces'
  derivatives at the tessellation's points is a follow-up.

## Status (PR B: assemblies and drawings)

From `claude/repo-review-mbdrlj-gaps-asm-drawing`, stacked on PR A:

| # | Done as | Tests |
|---|---|---|
| 4a | `bill = bom(columns: [..], level: "top" \| "flat")`; `forge_lang::bom` table, CSV (RFC 4180) and XLSX of our own (SpreadsheetML zipped by `forge_mesh::zip`); `forgecad export F bom [csv\|xlsx] [top\|flat]`; the BOM dialog's level and columns, Save to Document, Export CSV / Excel (`Shell::offer`) | `bom.rs`, GUI `bom_dialog.rs` |
| 4b | `ReplaceOccurrence{id, file, remap}` and `replace::plan` (kept, remapped by role on the same kind, or to pick); exact inverse (forge-sync); the occurrence menu's Replace… | `replace.rs`, forge-sync `inverse` test, GUI `asm_replace.rs` |
| 4c | `NAME = explode((OCC, DIR, D), ..)`; the Explode window plays a saved view, its trails by the steps' corners, Add Step; `base_view(.., explode: "NAME")` | `explode_views.rs`, GUI `explode_ui.rs` |
| 4d | `ctx = in_context(ASM, REF, at:, normal:, x:)`: a part's plane from its assembly, the frame cached in the call (the part builds alone); Manage › In Context adds one and Update in Context refreshes them | `in_context.rs`, GUI `in_context_ui.rs` |
| 4e | `NAME = cut(TOOL, through: [..])`: the tool occurrence's posed solid out of what it goes through, after the solve; Assemble › Cut | `asm_cuts.rs`, GUI `asm_cut_ui.rs` |
| 4f | design: `flexible-subassemblies.md`; built in PR C (`claude/repo-review-mbdrlj-gaps-files`) | |
| 5a | `sheet(.., units: "in", dual:)` and a dimension's own `units:`/`dual:`; ASME inch text; inch DXF (`dxf_units`) | `drawing_units.rs` |
| 5b | Place Views › Flat Pattern, off without sheet metal | GUI `drawing_flat.rs` |
| 5c | `hole_table(view)`: tags and table | `drawing_tables.rs`, GUI |
| 5d | `bend_table(flat)`: tags, direction, angle, radius, K | `drawing_tables.rs`, GUI |
| 5e | `rev_table(rows: [..])` / `rev_table(from: "history")` | `drawing_tables.rs`, GUI |
| 5f | `title_block([(x, y, w, h, label, text), ..])`, `sheet(.., title_block:)`, fields and `{iprop.KEY}`; Title Block tool | `drawing_tables.rs`, GUI |
| 5g | Export PDF asks where (a download in the page); Print (`lp`, Windows' print verb, the browser's print) | GUI `drawing_flat.rs` |

Follow-ups, not in PR B:
- 4b: a remap by face role only; anchors declared with `anchor()` are kept by name, not mapped.
- 4c: steps are written from the Explode window's chips and typed distance; dragging a part's
  handle to write a step is a follow-up.
- 4d: a reference is typed (`base.plate.end`); picking it on a ghost of the assembly, and a link
  chip in the part's browser, are follow-ups.
- 4e: the cut bodies are made when the assembly is drawn or exported; its mass is the parts'.
- 5c: the origin is the view's lower left; `origin:` at a picked point is a follow-up.
- 5f: cells are written as tuples; a `title_block NAME { cell(..) }` block, and a title block in a
  file of its own, are follow-ups.

## Status (PR C: file exchange and data management)

From `claude/repo-review-mbdrlj-gaps-files`, stacked on PR B. `forge_lang::files` is also PR #140
(its own, for the hosted Home).

| # | Done as | Tests |
|---|---|---|
| 4f | `subassembly(.., flexible: true)`: its joints solve in the parent (`forge_asm::flex`), its occurrences keep their names (`door.leaf`), typed refusal on a part, the warning `FlexibleRigid` (with why) when it stays rigid; Make Flexible / Make Rigid on the Sub row (design: `flexible-subassemblies.md`) | forge-asm `flexible.rs`, `flexible_sub.rs`, GUI `flexible_ui.rs` |
| 6a | File › Export STEP… (AP214 or AP242), named and coloured; a download on the web | GUI `export_step_ui.rs` |
| 6b | Open… takes `.step`/`.stp` (and `.stl`/`.3mf`/`.obj`): copied beside a new stub `.fg` that imports it | GUI `open_step_ui.rs` |
| 6c | STEP colours both ways: written from the material's colour (`STYLED_ITEM` chain), read to `Solid.colour`; the import report names each body's colour | forge-step `colour.rs`, `step_colour.rs` |
| 6d | `import("f.dxf", layer:)` in a sketch (LINE, ARC, CIRCLE, LWPOLYLINE with bulges, POLYLINE, SPLINE, ELLIPSE; units from `$INSUNITS`); 3D Model › Import DXF; STL, 3MF and OBJ as faceted solids (`forge_step::mesh`, refused when open or not oriented) | forge-draw tests, `dxf_import.rs`, `mesh_import.rs`, GUI `dxf_ui.rs` |
| 6e | research: `native-formats.md` | |
| 7a | Save As… for any `.fg`, references fixed for the new place (`files::plan_copy`) | `files.rs`, GUI `files_ui.rs` |
| 7b | Where-used (`files::where_used`, `uses_of`); `forgecad files used\|uses`; Manage › Files › Where Used | `files.rs`, `files_cli.rs`, GUI |
| 7c | Move and rename with references rewritten, all or nothing (`plan_move`, `apply`, `Stale`, rollback); Manage › Files › Move; one history save | `files.rs`, forge-history test, GUI |
| 7d | Pack and Go (`files::pack`, `pack_zip`): flatten, prefix/suffix, drawings; File › Pack and Go… | `files.rs`, `files_cli.rs`, GUI |
| 7e | design: `branch-merge.md`; built: the statement merge (`forge_lang::merge`, typed conflicts, `Broken` when it doesn't build), `Repo::merge_base`, `forgecad merge` (git's merge driver) | `merge.rs`, forge-git `merge_base.rs`, `files_cli.rs` |

The CLI's `forgecad files ..` and the MCP tool `files` carry 7b–7d for agents.

Follow-ups, not in PR C:
- 4f: driving a flexible subassembly's own joints from the parent's tree (its drives are its own).
- 6c: imported colours are read and reported; drawing a body in its imported colour is a follow-up.
- 7e: branches in the app (New Branch, Switch), merge commits and the conflict review in Compare.
- 7f, 7g: design note only (`sharing-permissions.md`), waiting for the owner.

Paths below are abbreviated:

| Short | Path |
|---|---|
| L | `interface/forge-lang/src` |
| R | `interface/forge-render/src` |
| K | `kernel` |

## Order and why

The order is the brief's, **1 → 7**, with one change. The design note for **7f/7g** (sharing
repositories and release permissions) is written first and sent to the master. It needs the
owner's discussion with the hosted worker, which can then run alongside areas 1–6 and not hold
up area 7. Nothing is built for 7f/7g until the owner agrees.

Within each area, small, independent items go first, so the PR is never blocked behind its
largest item. The largest items get a design doc in `research/gaps/` before any code: 3D sketch,
configurations, flexible subassemblies, branch and merge, and native formats.

Things that are not mine are listed under each item: other workers own the STEP occurrence walk,
FCStd, and the export refusal rules.

## 1. Sketcher (`gaps-sketcher`)

| # | Item | State now | Size |
|---|---|---|---|
| 1a | Construction for every curve kind | partial | S |
| 1b | Trim/extend on arcs, circles, rects | partial (plain lines only) | M |
| 1c | Live drag with the solver | missing (solver has it) | M |
| 1d | Regions from overlapping curves | missing (arrangement only in importer) | L |
| 1e | 3D sketch | missing | XL (design first) |

**1a. Construction.**
- State now:
  - The solver can make any curve construction (`K/forge-sketch/src/sketch.rs:652` `set_construction`).
  - So can the app's rows (`R/shell/sketching/rows.rs` `Row::Cons`).
  - The language allows it only on `line(.., construction: true)` (`L/builtins.rs:1436`).
  - The writer refuses construction on any other row (`R/shell/fgsketch.rs:245`).
  - The UI toggle wraps lines only (`R/shell/sketching/tools.rs:1221`).
- Design:
  - Add `construction: true` to `arc circle ellipse earc rect slot poly spline path`.
  - For a shape row (rect, slot, poly, path), the flag marks every entity the shape makes.
  - `fgsketch` writes the flag and `edit.rs` reads it back.
  - The Construction toggle applies to every kind.
  - A new "Toggle construction" command (key `G`) flips the selected geometry.
  - An unchanged file solves and builds the same, because the flag defaults to false.

**1b. Trim/extend.**
- State now: `cut_line` (`tools.rs:1822`) works on a lone `Row::Line` only.
  - It refuses a line that belongs to a shape row.
  - It drops the trimmed line's constraints.
  - It tests arcs by sampling them.
- Design: generalise it to `cut_curve`.
  - A line trims or extends to the nearest crossing on the picked side.
  - An arc is trimmed to an arc, or extended along its circle to the next crossing.
  - A circle with two or more crossings is trimmed to the arc that does not hold the pick.
  - A rect, slot or poly row is exploded into its lines. Its constraints are kept as explicit
    `horizontal`/`vertical`/`coincident` rows, so that the remaining sides keep their meaning.
  - Crossings come from exact line/circle intersections.
  - A cut end that lies on another curve gets a `coincident` row (a point on a line or arc), so the
    trim stays constrained.

**1c. Live drag.**
- State now:
  - The solver has `Sketch::drag(point, target)` (`K/forge-sketch/src/solve.rs:257`), used only in
    its tests.
  - The status line shows freedom, and the `ShowDof` chips exist (`sketching.rs:2585, 2132`).
  - Move and Stretch are click-then-click tools.
- Design: with no tool chosen, a primary drag on a point or curve starts a `Drag` in `SketchMode`.
  - A point drags itself.
  - A line drags both of its ends together.
  - A circle or arc drags its rim (the radius) or its centre.
  - Each frame calls `drag` on a copy of the solved sketch, and the rows' free values follow it.
  - A fixed `pt()` or a dimensioned value does not move. The status line says which constraint
    holds it.
  - On release, the change goes through the existing minimal `write_back`
    (`R/shell/fgsketch/edit.rs:913`). Only free `near()` guesses and undimensioned values change,
    and kept statements keep their bytes. It is one undo step.
  - During the drag the status line shows `N degrees of freedom` and the chips stay up.
  - Primary-drag in sketch mode is kept from the orbit.
  - The assembly drag (`R/gui_asmdrag.rs`) is the model to copy.

**1d. Regions from overlapping curves.**
- State now:
  - A full planar arrangement exists in `interface/forge-import/src/arrangement.rs`, but only the
    FCStd importer uses it.
  - The solver's `profiles` refuse crossings with `SelfIntersection`.
  - `extrude(S)` needs exactly one region.
- Design:
  - Move the arrangement into `K/forge-sketch/src/arrange.rs`. It is pure code with no crates.
  - forge-import re-exports it, so FCStd stays bit-identical.
  - Language: `S.region(at: (x, y))` names the face of the arrangement that holds that point.
    `S.regions(at: [(x,y), ..])` names several faces, merged where they touch.
  - The point is re-resolved on every build. An edit that moves the point outside every face is a
    typed `RegionLost` error. Its fix moves the point to the centroid of the region that last held
    it, and that centroid is kept in the build record.
  - `profile_of`/`profiles_of` accept it.
  - Today's selectors (`S`, `S.outline`) keep their exact path, because the arrangement is only
    built when `region` is used, so existing parts stay bit-identical.
  - UI: in a feature's Profile slot, hovering over overlapping curves shades the arrangement face
    under the cursor. A click writes `S.region(at: ..)` with the face's interior point, rounded to
    the sketch's precision.

**1e. 3D sketch.**
- State now: missing. `R/shell/fgsketch3d.rs` is only a pick overlay of planar sketches.
- Design first: `research/gaps/sketch3d.md`. The proposed shape:
  - Syntax: `sketch3d NAME { p = pt3(x, y, z); l = line(a, b); s = spline([..]); h = helix(..) }`.
  - Points can sit on part vertices or edges and on work planes.
  - Constraints: coincident, parallel to an axis (`along: x`), on a plane, distance, tangent.
  - The solver is forge-sketch's Newton solver generalised to 3 coordinates per point. A separate
    `Sketch3` type keeps the 2D solver untouched.
  - Output is curves for `sweep(path:)`, `members`, and `coil`. It makes no regions.
  - UI: draw on picked planes with a triad; an axis-lock key.
- This is last in the area. If it would hold up the area's PR it goes in a follow-up PR on the same
  branch name, `gaps-sketcher-3d`.

## 2. Part modelling (`gaps-part`)

Surfaces are ON HOLD and are not started.

| # | Item | State now | Size |
|---|---|---|---|
| 2a | Scale body, uniform | missing | M |
| 2a' | Scale body, per-axis | missing | L |
| 2b | Per-face shell thickness | missing | M |
| 2c | Sweep through sharp corners | missing (refused `Kink`) | L |
| 2d | Loft from faces / tangent to faces | missing | L |
| 2e | Configurations and part families | partial (`with:`, components, std tables) | XL (design first) |

**2a. Scale.**
- State now: body motions are rigid only (`K/forge-model/src/bodies.rs:86` `Step`).
- Design: `scale(of: BODY, by: k | (kx, ky, kz), about: POINT)`.
  - Uniform scale: a new `Motion::Similar(Frame, k)`. Every analytic surface and curve stays in its
    class, so add `scaled(k, about)` per type, and spline control points scale. Tolerances scale
    with k.
  - Per-axis scale: planes and lines stay exact. Circles, cylinders, spheres and tori become rational
    B-splines (an exact conversion of each conic), then scale.
  - Face names are kept, so later features still find them.

**2b. Per-face shell.**
- State now: the kernel shell takes one `shift` (`K/forge-ops/src/shell.rs:204`).
- Design: `shell(B, t, open: F, faces: [(FACES, t2), ..])`.
  - `along(f)` looks up the face's thickness.
  - The checks for one t (`islands`, `apex`, `rim_strips`) take the per-face values.
  - Faces that meet at different thicknesses are re-met by `wavefront::rebuild_moving`, which
    already takes arbitrary offsets.

**2c. Sweep corners.**
- State now: `check_path` (`K/forge-ops/src/sweep.rs:286`) refuses G0 joints.
- Design: `sweep(P, path: C, corners: miter | round | [(i, miter|round), ..])`.
  - Round inserts a pivot stretch, the profile revolved about the corner's binormal axis through
    the vertex.
  - Miter trims both stretches at the bisecting plane, as the weldment's `Corner::Miter` does.
  - A miter too sharp to build is refused with a `round` fix.
  - The new faces get role names `corner[i]`.
  - Without `corners:`, the existing refusal stays as it is.

**2d. Loft from and tangent to faces.**
- State now: `profile_of` (`L/builtins.rs:1717`) takes sketches only.
- Design:
  - A planar face becomes a profile (its outer loop), stored by face `Name` and re-read on every
    regen.
  - `start: tangent(FACE, w)` and `end: tangent(FACE, w)` add an end condition per matched point,
    in `LoftKind::Smooth`. The direction at each point is the cross-boundary tangent within the
    adjacent face.
  - A non-planar face is refused, with that reason.

**2e. Configurations.** The design comes first, in `research/gaps/configurations.md`. The proposed
shape:

```
configs size {
  #        L     W     t
  small:   40,   20,   4
  large:   80,   40,   6
}
config = small
```

- A table over `shared` names. `config = ROW` picks the default.
- `part("f.fg", config: "large")` picks a row per occurrence, as a new `Variant::Config`, keyed
  for the BOM.
- `fg build F --config large` picks one from the CLI.
- In the app, a dropdown in the Parameters dialog and on the occurrence.
- A family table exports as a CSV.
- Precedents to reuse: `Variant::With` (`L/asm.rs:286`) and the std-part CSV tables
  (`L/stdparts.rs`).

## 3. Parameters and inspection (`gaps-params`)

| # | Item | State now | Size |
|---|---|---|---|
| 3a | Create params/equations in the app | partial (edit literals only) | M |
| 3b | Measured parameters | missing | M |
| 3c | Zebra, draft, curvature analysis | missing (draft in thermoform only) | M–L |

**3a. Params in the app.**
- State now: the Parameters dialog (`R/shell/fg.rs:1455`) sets literals only.
- Design:
  - An "Add parameter" row (name, value with unit, scope: shared or a feature's) writes
    `shared NAME = …` or `param F.NAME = …` through `units::field_file`.
  - A typed equation (`w/2 + 1 in`) goes through a new `Op::SetParamText{param, text}`, checked by
    `units::read_field`.
  - New Rename and Make shared buttons.
  - A cycle or an unknown name is refused inline, with the error's span.

**3b. Measured parameters.**
- Design: numeric builtins allowed on a param's right-hand side, such as
  `param gap.w = distance(base.end, lid.start)`. Others: `length(E)`, `area(F)`, `radius(F)`,
  `angle(A, B)`.
- They can read only features above the param.
- The param is flagged `measured`: it takes no SetParam (refused, with a fix of its own), and the
  dialog shows it as driven.
- Its dependents rebuild on change.

**3c. Analysis views.**
- Zebra and draft are new `style.x` modes in `render.wgsl`.
  - Zebra: stripes from the reflected view vector.
  - Draft: `dot(n, pull)` banded at ±angle, with the thermoform colours.
- Curvature: a side buffer of mean or Gaussian curvature per vertex, from `SurfDeriv` at the
  tessellation's uv, shown on a ramp with a legend.
- Inspect › Analysis gets Zebra, Draft (pull direction and angle) and Curvature. The disabled
  placeholder `off("Check")` goes.

## 4. Assemblies (`gaps-asm`)

| # | Item | State now | Size |
|---|---|---|---|
| 4a | BOM export CSV/XLSX, columns | partial (release CSV `part,quantity`) | M |
| 4b | Replace component + remap report | missing (SetArg path exists) | M |
| 4c | Manual exploded views | partial (auto only, not saved) | L |
| 4d | In-context design | partial (inline components only) | L |
| 4e | Assembly cuts | missing | L |
| 4f | Flexible subassemblies | missing (rigid in v1) | XL (design first) |

- **4a. BOM export.**
  - Columns are picked from `props::bom_rows`: item, qty, part number, description, material,
    mass, file, and any iProperty. The level is top or flat.
  - Exports go to CSV and to XLSX. The XLSX writer is our own, a minimal SpreadsheetML over the
    existing `forge_mesh::zip`, so no crate is added.
  - The choice is saved in the document as `bom(columns: [..], level: ..)`.
  - The drawing's `parts_list(columns:)` uses the same spec.
- **4b. Replace component.**
  - `ReplaceOccurrence{id, file}` sets the file. For every `occ.NAME` that the new part lacks, it
    looks for the same face role (`end`, `bore`, …) on the same feature kind. Ones it cannot remap
    are listed in a report with a pick-to-fix.
  - Nothing is written until the person accepts.
- **4c. Manual exploded views.**
  - Syntax: `explode NAME { step(OCCS, along: DIR, by: D) .. }`.
  - Trails come from the step paths.
  - Each view can be picked in the app (drag handles write steps) and in drawings
    (`explode: NAME`).
  - The auto plan stays as `explode: 1`.
- **4d. In-context design.**
  - File parts get evaluated in context, so `sketch s(on: occ.face)` works in a part file opened
    from the assembly.
  - The reference is recorded as an `in_context("asm.fg", occ.face)` source with its frame cached,
    so the part also builds on its own.
  - Shown with a link chip in the browser and a ghost of the context.
- **4e. Assembly cuts.**
  - Syntax: `cut(TOOL, through: [occ, ..])`, after the solve, on the posed bodies.
  - The part files are untouched. The BOM keeps the part, and the cut is listed as an assembly
    feature.
- **4f. Flexible subassemblies.**
  - Design first: `subassembly("f.fg", flexible: true)` flattens the sub's joints into the parent's
    solve.
  - The sub's drives are exposed as `sub.j.turn`.

## 5. Drawings (`gaps-drawing`)

| # | Item | State now | Size |
|---|---|---|---|
| 5a | Inch units | missing | M |
| 5b | Flat-pattern view in the app | partial (language yes, no tool) | S |
| 5c | Hole table | missing | M |
| 5d | Bend table | missing (sheet env panel only) | M |
| 5e | Revision table | missing | S–M |
| 5f | Custom title blocks | missing (fixed CELLS) | M |
| 5g | Printing and PDF | partial (PDF to a fixed path; no print) | M |

- 5a: `sheet(.., units: "in")` and a per-dim `units:` option.
  - Inch precision rules follow ASME Y14.5: places by default, no leading zero.
  - Dual dimensions as an option, and DXF `$INSUNITS`.
- 5b: a `DwgCmd::FlatView` ribbon tool writes `flat_view(m, sheet:, at:)`, for sheet-metal models
  only. It is disabled with its reason otherwise.
- 5c: `hole_table(view, origin: e(..), at:)`. Tags go on the holes in the view, with X/Y from the
  datum and the size from each `hole` feature's callout. It is drawn like the parts list.
- 5d: `bend_table(flat_view, at:)`. Tags go on the bend lines, and each row carries angle, radius,
  direction and K, from `pattern.bends`.
- 5e: `rev_table(at:, rows: [..])`, or `from: history` to fill it from the releases (L/release.rs).
- 5f: a `title_block NAME { cell(..) line(..) text(..) }` block, or a `.fg` file of its own.
  - Fields bind to `{title}` or `{iprop.X}`.
  - `sheet(.., title_block: NAME)` uses it. Without it, today's ANSI block is drawn byte-for-byte.
- 5g: Export PDF asks for a location (desktop dialog, or a web download).
  - A new Print command opens the OS print service on the PDF: `lpr`/`lp` on Linux, `open -a
    Preview -p` on macOS, ShellExecute "print" on Windows. On the web it uses `window.print()` on
    the PDF.
  - Font embedding stays out (Helvetica is a PDF base font).

## 6. File exchange (`gaps-files`)

Coordination:
- STEP assembly import's occurrence walk: owned by session_01Q19Lzy8tuibb7bzxioBniS. I use it and
  don't rewrite it.
- FCStd and its app import: owned by session_01Q19Lzx7fxE3mPEKoMfoFjC.
- Refuse-on-invalid for exporters: owned by session_01Q19LzxcRLRDE1ngBmX3CTj. Every exporter added
  here calls their check, and I ask them for the API before 6a.

| # | Item | State now | Size |
|---|---|---|---|
| 6a | STEP export in the File menu | missing in app (writer exists) | S |
| 6b | Open STEP in the app | partial (Import tool, CLI) | M |
| 6c | STEP names and colours, both ways | names partial, colours none | M |
| 6d | DXF import (to sketch) and mesh import | DXF none, meshes reference-only | M–L |
| 6e | Native CAD formats | research | XL (research first) |

- 6a: File › Export STEP… (AP214 or AP242) calls `forge_lang::export::step`. On the web it
  downloads.
- 6b: Open… accepts `.step` and `.stp`. It copies the file beside a new stub `.fg` (as
  `forgecad import` does) and opens it. An assembly STEP goes through the occurrence walk.
- 6c, writer: `STYLED_ITEM → … → COLOUR_RGB` per solid, from the part's appearance, plus product
  names from part ids.
- 6c, reader: `STYLED_ITEM` read to `Solid.colour` and to face colours. `import(.., bodies:)` keeps
  names and colours per body.
- 6d, DXF: a DXF reader (LINE, ARC, CIRCLE, LWPOLYLINE, SPLINE, ELLIPSE) gives
  `sketch s(on: xy) { import("f.dxf", layer: ..) }`. The entities come in fixed, and the person
  can constrain them.
- 6d, meshes: `mesh("f.stl")` is reference geometry: displayed, measurable, and usable as a
  sketch-project target.
  - `solid: true` makes a closed, oriented mesh into a faceted B-rep. Coplanar triangles are
    merged into planar faces, and the result is refused unless watertight.
- 6e: research first, in `research/gaps/native-formats.md`, with licences checked.
  - Plausible without crates: SolidWorks and Solid Edge (an OLE compound-document reader plus the
    existing Parasolid XT reader). The note will say whether those embedded streams are always
    there.
  - Rhino `.3dm`: openNURBS is MIT, and its format is documented, but it is large.
  - Not feasible: Inventor, Fusion, CATIA, NX, Creo (closed formats).

## 7. Data management (`gaps-data`)

| # | Item | State now | Size |
|---|---|---|---|
| 7a | Save As (any .fg) | partial (untitled parts only) | S |
| 7b | Where-used | missing | M |
| 7c | Rename with reference updates | missing | M |
| 7d | Pack and Go | missing (deps, zip exist) | M |
| 7e | Branch and merge | history yes, no branches/merge | XL (design first) |
| 7f | Sharing repositories | design note only, then STOP | — |
| 7g | Release permissions | design note only, then STOP | — |

- 7a: Save As for every `.fg`. Relative references are rewritten so they still resolve from the
  new folder.
- 7b and 7c share one project scanner: it parses every `.fg` and finds the file arguments of
  `part subassembly use import source` and drawing models, by span.
  - Where-used inverts the scan, and is shown under Inspect › File.
  - Rename is a typed `RenameFile{from,to}`: every reference is rewritten with `apply_checked`, and
    the whole change is one history save (`save_group`).
- 7d: run with `deps::watch()` to get the document's closure, including std and library parts.
  Zip it, with paths rewritten if the files are flattened.
- 7e: design first, in `research/gaps/branch-merge.md`.
  - Add branch refs, checkout and merge-base to forge-git.
  - A three-way merge of `.fg` at the statement level, on the parsed text (forge-sync's op model).
  - Conflicts are typed, per statement.
  - Review in the Versions tab's Compare (solid and ghost, faces coloured by change).
- 7f and 7g: a design note only (`research/gaps/sharing-permissions.md`), sent to the master
  first. No code until the owner agrees, with the hosted worker session_01Q19LzvxrMuTgULMb8VHw7i.

## Gates per PR (check list)

```
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
(cd interface/forge-render && cargo clippy --all-targets --locked -- -D warnings)
cargo clippy --target wasm32-unknown-unknown (forge-render lib, as web.yml)
cargo test --workspace --locked ; sh tools/test-wasm.sh --exclude forge-certify
tools/speed/gate.sh  (main vs branch on one machine, band.py; bits.txt exact)
```
