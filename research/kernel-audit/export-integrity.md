# Export integrity: no file, and no success, for a part that failed or is not a valid solid

The owner reported two places where the tool said it succeeded when it hadn't (2026-11-30):

1. **Flat pattern.** `export F dxf` wrote a DXF and exited 0 for a sheet-metal part whose build
   had failed.
2. **Fillet across crossing bores.** The fillet built an invalid solid. `build` still exited 0,
   and `export` wrote a 54 MB STEP file.

**The rule now enforced everywhere.** A build that failed, or a body that fails forge-topo's check:

- never exports, and never reports success;
- every exporter checks the build's status and the body's validity first;
- the refusal is a typed error that names the failed feature, or the check problems, and carries
  the build's own fixes;
- nothing is written: no file at all, and no partial file (writes go to a temporary file and are
  renamed into place);
- the CLI exits non-zero. Over MCP the reply is an error with no embedded file. In the app the
  message says "Not exported" and nothing says "Exported" or "Wrote".

`build` also reports an invalid result as a failure: `ok: false`, `valid: false` near the top of
the reply, the last text line `FAILED (the part isn't a valid solid)`, and a non-zero exit.

## The gate

All exporters share one decision: `forge_lang::export::refusal(&Run) -> Option<Refusal>`.

| `Refusal` | when | carries |
|---|---|---|
| `BuildFailed` | the run has an error (a feature the kernel refused, a failed `expect`, a static error) | the failed feature's id (`feature`), the error itself (`cause`, with its span), its fixes |
| `InvalidSolid` | no error, but the part's measure has check problems; for a part that was never measured (checks off, or its mass not found), forge-topo's `check` is run on the body there and then | the typed problems: kind, the body, the reason, the faces and edges it names |

Over the wire it is `{"kind":"ExportRefused","reason":"BuildFailed"|"InvalidSolid","text",
"feature"?,"cause"?,"problems"?,"count"?,"fixes":[ops]}`.

Supporting pieces:

- `export::gate(&Run)` is the same decision as words, for exporters whose errors are strings.
- `Run::valid()` and `Run::succeeded()` sit beside `Run::ok()`. `ok()` keeps its meaning (no
  errors), because its other callers (fit search, caches, tests) use exactly that.
- `forge_dirs::fs::write_atomic` is the shared writer:
  - natively it writes a new file beside the target (created fresh, so it never writes through a
    link), syncs it, then renames it over the target;
  - on failure it removes its temporary file;
  - in the browser's in-memory filesystem a single write is already all-or-nothing.

## Every export path, before and after

"atomic": writes through a temporary file plus rename. "rollback": a multi-file export that fails
partway removes the files it already wrote.

### CLI (`forgecad`, interface/forge-cli)

| path | before | after |
|---|---|---|
| `export F [ap214\|ap242] [tol]` STEP (`fg.rs::export`) | Refused only when there was no body. **A part whose `expect` failed still exported.** An invalid solid exported (the 54 MB file). | Gated by `refused()` → `export::refusal`: typed `ExportRefused`, no bytes, exit 1. |
| `export F dxf\|dwg [SHEET]` flat pattern | **Wrote the DXF and exited 0 after a failed build** (bug 1). The sheet's pattern exists even when the run has errors. | Same gate, before the sheet is looked up. |
| `export F stl\|3mf\|obj` (`export_mesh` → `meshfile::export`) | Refused only when there was no body. | Gated in the session, and again in `meshfile::export`. |
| `export F urdf` (`forge_urdf::export_robot`) | Refused on errors. An invalid solid exported. | Also refuses an invalid solid (`UrdfError::NotBuilt`, with the refusal's words). The unpacked folder is built beside the target, then renamed into place; a folder already there is set aside and then removed. |
| `export F pcb-fab` | Refused when the board did not compile. | Unchanged. A board is not a solid, and its DRC findings are reported, not refused. |
| `cam F` / `cam F post` | The program was emitted only when certified. **The NC file was written even when the reply was a failure.** | No file on a failed reply. `post` writes atomically. |
| `bend F program\|sheet` | **The file was written even for an infeasible plan** (reply not ok). | No file on a failed reply. |
| `schematic F svg\|bom-csv -o` | Plain write. | Atomic. |
| `build F` | `ok` was `errors.is_empty()`. **An invalid solid exited 0 with "ok in .. ms".** | `ok` is `succeeded()`. The reply has `valid` up front, the text ends `FAILED (the part isn't a valid solid)`, and the exit is 1. |
| file writing (`main.rs`) | `std::fs::write` whenever the reply had bytes, **even when `ok` was false**. | Only when `ok`. Atomic. `Session::run` also drops the bytes of any failed `export`/`cam`/`bend` reply. |

### MCP / `serve` (interface/forge-cli/src/serve.rs)

| path | before | after |
|---|---|---|
| `export` with `out` | Wrote only when `ok`, already atomic (`web::put`). | Unchanged; the session now also says "not ok" for an invalid solid. |
| `export` over MCP `tools/call` | **The file was embedded as a resource whenever there were bytes**, even with `isError`. | A failed reply has no bytes, so no resource. |

### forge-lang's byte producers (shared by the CLI, the app and agents)

| path | before | after |
|---|---|---|
| `meshfile::export` | Refused only when there was no body. | `export::gate` first. |
| `export::step` (also used by `fg run --step` and releases) | Refused only when there was no body. | `export::gate` first. |
| `release` (`release.rs::exports`, the app's Versions panel and agents) | Refused on errors; an invalid solid released. Files written atomically per file. | Invalid solids are now refused too, through `export::step`. |
| drawings: model load (`drawing/regen.rs`) | Failed when the part did not build. | Also fails on an invalid solid, so `Drawing::ok()` is false. A drawing builds its model for its shape, with expects and checks off by design (they are the part's own report), so a failed `expect` alone does not stop a drawing; a failed feature or an invalid solid (checked on the body, the part being unmeasured) does. Not silently: at export, `drawing::regen::failed_expects` builds each model as its own file builds, and the export says "made with expects off: plate.fg has 1 failed expect" (`fg run --pdf` on stderr and as `note` in its JSON; the app in the drawing's message after "Wrote"). |
| `fg run --dxf/--dwg` (dev binary) | **Wrote the flat pattern after a failed build.** | Gated, exit 1. |
| `fg run --step` | Wrote when there was a body. | Gated, through `export::step`. |
| `fg run` drawing `--pdf/--svg/--dxf/--dwg` | **Wrote the sheets even when the drawing had errors.** | No sheet written when `!d.ok()`. |
| `fg run` files (`Output::emit`) | Plain write. | Atomic. Exit is `succeeded()`. |

### The app (interface/forge-render)

The app keeps the last build's word in `Gui.last_built`: `ok`, and a `measure` that holds the
check problems. `Gui::export_refused()` reads it and gives "Not exported: the part didn't build:
…" or "Not exported: the part isn't a valid solid (N problems): …".

The refusal is shown in the app, not only said in the status bar:

- `Gui::export_gate` and `Gui::show_refusal` open the **Issues window** on the failed feature's
  error, with its fixes as buttons (`fg:fix:I:J`). Clicking a fix edits the part, and it builds.
- The host's File > Export reply goes through `Gui::export_said`, on the desktop and in the page:
  a refusal opens the window too. Nothing then says "Exported" or "Wrote".
- An invalid solid is now an error issue of its own (`InvalidSolid`, on the feature that made the
  body). The view's "Build failed" banner and the Issues window show it like any failed build.
  - Its words are plain, the check's kind left to the issue's chip: "A face of plate lies on the
    wrong side of its boundary (where plate meets round); it won't export. No automatic fix: edit
    round or plate".
  - The status summary reads "Not a valid solid · …", not "INVALID".
- The status line says a refusal once, in a sentence: "Not exported: round didn't build. The round
  shrinks to nothing where the edge's two faces turn tangent (…); see Issues." The exporter's whole
  chain is on the line's hover (`Shell::status_detail`).
- Under a width (a 480 px window) the "Build failed" banner is compact: the icon, "Build failed"
  and Show issues on two rows, left-aligned under the view's switches (Axes, Grid …), with the error
  on hover. Before, it ran under the switches and cut Show issues off.
- The robot and drawing workspaces say the refusal in their own message lines: "not exported:
  NotBuilt: … (round failed)", "Not exported: …". A robot's source part has its Issues window in
  the part's own tab.

| path | before | after |
|---|---|---|
| File > Export STL/3MF/OBJ (`fg.rs::export_mesh`, desktop; `webapp.rs` download) | Refused only when there was no body. Status "Exported …". | `meshfile::export` refuses; the status says "Not exported: refused: …". Atomic. |
| Sheet metal Write DXF/DWG (`gui_sheet.rs::sheet_write_dxf`) | **Wrote from the last build's sheets even when that build failed** ("Wrote …"). | `export_refused()` first. Atomic. |
| Drawing Export PDF/DXF/DWG (`shell/drawing.rs::export`) | **No check: exported a drawing with errors, or a half-made preview.** Each page overwrote the result of the one before, so a failed page could still be reported as "Wrote". | Refused when `!d.ok()` or while previewing. Stops at the first page that fails and reports it. Atomic. |
| Robot Export URDF (`gui_robot.rs::robot_write`) | Refused on errors; an invalid solid exported. A failure partway left a partial folder. | `export_robot` refuses invalid solids. Each file atomic, with rollback. |
| Thermoform mould/part STEP and STL, trim DXF, PDF, print, CSV (`gui_thermo.rs`) | No check. | `export_refused()` first. The mould or part body is itself checked before its STEP or STL is written. Atomic. |
| Weldment cut list CSV (`shell/weld_ui.rs`) | No check. | Refused when the last build was refused (`FgPanel::cutlist_refused`). Atomic. |
| CAM Export… / Post / setup sheet (`shell/cam/nc.rs`, `gui_cam.rs`) | Refused when a program was not certified, unless "Allow uncertified" was ticked. Plain writes; a failure partway left earlier files. | Atomic, with rollback. Certification is the CAM document's own gate; whether the part a program cuts is a valid solid belongs to that certification (G1 to G6), not to this rule. |
| Schematic PDF, harness CSV | Refused when the document did not compile. | Atomic. Neither is a solid. |
| DWG document save, release files | Release files were already atomic (`forge_git` `Lock`). | Unchanged. Noted: a release tags before it writes its files, so a failed write leaves a tag without its files. That is outside this rule (the files themselves are gated), so it is left as found. |

Searched for and not found: glTF/GLB writers (they are only refused, in
`forge-machine-builder/src/models.rs`) and FEA deck writers (CalculiX, Nastran, Abaqus `.inp`).
Gerber, drill, BOM and pick-and-place come only from `pcb-fab` (above).

## The fillet: root cause

The repro is `interface/forge-cli/tests/export_integrity.rs` (`CROSSING`): a 40×40×20 block with
two ⌀8 through-bores whose axes cross at the block's middle, and
`fillet(edges(of: h1, crease: "convex"), 2)`.

Two cylinders of one radius whose axes meet cross along two ellipses. The ellipses meet each other
at two points, (20, 20, 4) and (20, 20, 16). At those points:

- the two bores' surfaces are tangent (both normals point along z);
- four crease edges meet;
- along each edge the dihedral angle opens to 180°, so the crease fades to nothing at its end.

A rolling-ball round on such an edge shrinks to zero size at that end.

The kernel built each round's cross-section there as a **closed ring with no length**: a circle
edge whose start and end are one vertex, over a range of width 0. forge-topo's check reports these
as `EdgeDegenerate` (8 of them), and the four fans of faces meeting at each point as `VertexFans`
(2). Before this change the result was 21 faces, `INVALID`, and exit 0.

The guard that should have caught it was `fillet.rs`'s "no edge so short should stand". It tests
only **open** edges (`y.start != y.end`), and judges them by end-to-end distance, so a ring of zero
length slipped through.

**The fix (kernel, forge-ops).** After that guard, a ring whose range is not one whole period of
its curve is refused, with the same test as forge-topo's `EdgeDegenerate`. The refusal is
`FilletError::Tangency { edge }`: the variant existed and was documented as "zero-length or
zero-thickness result", but nothing returned it. `edge` is the rolled edge whose blend face the
ring bounds. Both tests run in the guard's one pass over the edges, and nothing is gathered ahead
of a refusal: the speed gate's fillet-heavy bench parts measured +0.07% when the rolled edges'
ends were collected for every fillet.

- `Tangency` gets the same cliff retry that `Overflow`, `Corner` and `Mitre` get. If the retry
  builds, that result stands.
- Only a result that check calls invalid can reach the new refusal, so no valid build changes. The
  `Overflow` path for open short edges is untouched.

**The words and the fix (forge-lang).**

- `Error::Build` now carries `at`: the refused edge's handle on the part as it stood before the
  feature. It is filled only when that part is a single uncompacted solid, so the kernel's id is
  also the part's.
- The text now says why: *"fillet: tangency: the round shrinks to nothing where the edge's two faces
  turn tangent (as where two bores of one size cross): no radius rounds it; pick the edges without
  it, or make the bores differ in size (at @e11605d31, on the part before round)"*.
- The JSON has `"edges":["@e11605d31"]`.
- `measure F @e11605d31 --at h2` finds the crossing curve.
- No radius builds, so the fit search finds no size. The fix is `DeleteFeature round`; the edited
  part builds and is valid.
- Every other fillet refusal now names its variant too ("fillet: overflow" rather than just
  "fillet"). research/fillets/conic/LEFT.md had asked for this.
- With bores of ⌀8 and ⌀6 the round builds, valid.

This was checked against research/fillets (`general-method.md`'s vertex table, and the census's
"invalid" column). The census counts invalid fillets as a label of their own, never as "right".
Turning this one into a typed refusal moves it from *invalid* to *refused*, which the rules call a
correction.

## The 54 MB STEP: root cause, and the bound

The invalid body's round faces are procedural surfaces. STEP holds them as B-spline fits
(`forge-step/src/fit.rs::fit_surface`). The fitter:

- refines the cells that miss by more than half of `tol`;
- runs at most 16 rounds;
- stops at `MAX_CELLS` = 65,536 cells per face.

At the zero-size end, the ball's parametrisation collapses. No grid reaches the tolerance, so
every round splits again:

- the repro's worst face ended at 83×33 cells, still 2.0 mm off (`tol` is 1e-4 mm);
- its file was 3 MB, stating an uncertainty of 4 mm;
- the owner's larger part did the same on more faces, to 54 MB.

Nothing refused it: the writer only raised the file's stated `UNCERTAINTY_MEASURE`.

The bounds, now part of `forge_step::export` for every caller (CLI, app, release, assemblies via
forge-asm):

- **`ExportError::FitMissed { face, error, limit }`** refuses the file when a face's fit misses
  its surface by more than `fit_limit(tol)`, which is 100 × `tol` and never under 1e-3 mm. The
  face is named. Only faces' fits are judged, because they are distances from the surface itself.
  Edges' and pcurves' figures, and the reader's curve-to-surface gap, still only raise the
  file's stated uncertainty. A first version judged them too and refused a valid revolved closed
  spline (`kernel_build_failures::a_closed_spline_turned_has_its_volume`: a gap figure of 24 mm
  on a file that reads back to the exact volume).
  - Measured over all 387 `.fg` files under examples/, stdparts and verify/: 236 export, with
    every sheet part at `SHEET_TOL`. The worst miss on a valid part is 1.7 × `tol`
    (iso7045_m4x40), 60 times under the limit. None is refused.
  - The repro's invalid body (the old fillet) is refused on its first round face, 2.0 mm off.
- **`ExportError::TooLarge { bytes, limit }`** stops when the file passes `Options::max_bytes`
  (default `MAX_BYTES` = 256 MiB). It is checked after every face and after the edges, so a file
  that would run away stops growing, and its text is never returned. The largest example STEP is
  8.6 MB (iso7380_m4x25, threads).

Each cell grid was already capped per face (`MAX_CELLS`), and per curve (`MAX_SPANS`). The byte cap
bounds the whole file however many faces there are.

## Tests

One for each exporter: a failed or invalid build is refused and nothing is written.

- `interface/forge-cli/tests/export_integrity.rs`:
  - the crossing bores' round refused, typed, its edge's handle measurable, its fix applied to a
    valid part, the ⌀8/⌀6 control valid;
  - every `export` format (STEP, ap214, ap242, STL, 3MF, OBJ, DXF, DWG, URDF) refused on that part:
    exit 1, `ExportRefused` naming `round`, no file made, and a file already at `-o` left byte for
    byte;
  - a failed sheet part's DXF and DWG refused (bug 1);
  - `serve` with `out` and MCP `tools/call export` refused, with no bytes and no resource, and
    nothing written under the root.
- `interface/forge-lang/tests/export_refusal.rs`, covering `export::refusal`, `meshfile::export`,
  `export::step` and the report:
  - a valid run exports;
  - a failed feature is refused by name, with the fit's SetParam fix;
  - a run with check problems is refused, and its report reads `ok: false`, `valid: false`,
    `FAILED (the part isn't a valid solid)`;
  - an unmeasured body with a face missing is checked there and refused.
- `interface/forge-urdf/tests/urdf.rs`: `a_part_that_is_no_valid_solid_is_refused_not_exported`.
- `kernel/forge-step/tests/export_bounds.rs`: `TooLarge` past `max_bytes`; `fit_limit`'s values.
- `kernel/forge-dirs/tests/write_atomic.rs`: replaced whole with nothing left beside it; a failed
  write leaves no file and no temporary file.

- `interface/forge-render/tests/export_refusals.rs`, the app headless (run under Mesa's lavapipe
  here; without an adapter each test says so and stops):
  - File > Export STL, 3MF and OBJ on the crossing-bores part: refused, no file, status "Not
    exported", the Issues window up on the round's error. Its fix button is clicked, and the part
    builds valid;
  - Write DXF and DWG of a failed sheet part;
  - the weldments cut list's Export;
  - the thermoform's mould STEP, STL, trim DXF and thickness CSV;
  - a drawing's Export PDF, DXF and DWG of a part whose feature failed;
  - a robot's Export URDF when its source assembly failed.

  The CAM NC dialog's refusal (uncertified) has its own test in `tests/cam_ui.rs`.

  The same tests take the UX audit's pictures (`FORGE_UI_SHOTS=DIR`), committed under
  research/ui-audit/export-refusals/:
  - 1: File > Export STL refused, the Issues window up with its fix button; at 1500 and at 480 px;
  - 2: the fix clicked, the part built, the export succeeds;
  - 3a and 3b: an invalid solid (research/fillets/conic/repro/spring_touches_hole.fg, a round whose
    spring runs tangent to a hole's rim: still open for the fillet session). Its Build failed
    banner, then the export refused with its issue row; at 1500 and at 480 px;
  - 4: a sheet's DXF refused;
  - 5a, 5b, 5c: the Robot and Drawing message lines, and a drawing made with expects off.

  Web shots were waived by the UX lead: the page's File > Export runs the same refusal path
  (`mesh_file`, `export_said`) and shows the same status line.

## Gates

See the pull request for the run of each gate.

**Reliability.** It is 0 worse.

**Corrections.** These exports now refuse where they used to write:

- the crossing-bores fillet, now a typed refusal;
- any `expect` failure, which used to let the STEP, mesh, DXF and DWG exports through;
- CAM and bend files on failed replies.

**Bits.** The fillet change can only refuse a result that check calls invalid, so the bits of
valid parts are identical. The STEP bounds sit outside regeneration.
