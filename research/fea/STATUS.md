# FEA status

What is landed, what is measured, what is verified and what is open. Keep this current with every
FEA pull request. The goal: ForgeCAD's own preprocessor (ANSA-class, ledger in
[preprocessor.md](preprocessor.md)), solver and post-processing. Mesh size and shape are manually
adjustable. Outside tools (CalculiX, Code_Aster) only verify ForgeCAD; ForgeCAD never depends on
them.

## Landed

Phase 1 is the prototype (`prototype/fea-prism`) merged with main and held to every repo gate.

| Area | What | Where |
| --- | --- | --- |
| Study documents | `.fg` structural studies bound to native or imported CAD: domains, supports, forces, pressures, probes, mesh recipes, named load cases | `interface/forge-fea-lang` |
| Solid meshing | specialised prism and quarter-revolution meshers; a general constrained Tet4 fill of the evaluated boundary, elevated to curved Tet10 with certified Jacobians; local sizing and centroid split | `kernel/forge-fea/src/volume_fill.rs`, `interface/forge-fea-lang/src/solid*` |
| Shell preparation | native flat and folded sheets, imported STEP plates to S3 midsurfaces; guarded diagonal swap and interior-edge bisection; CAD rims locked | `interface/forge-fea-lang/src/shell*`, `edge_swap.rs` |
| Assemblies | one mesh per sheet definition placed at every solved occurrence; conforming seams; bonded solids | `interface/forge-fea-lang/src/assembly*` |
| Solver | linear static isotropic elasticity, Tet10, four-point stiffness rule; sparse Cholesky, or p-multigrid CG past 60,000 unknowns ([solver.md](solver.md)); retained factor or levels for load and material edits | `kernel/forge-fea` |
| General problems | prescribed nonzero displacements, assembled nodal loads, traction and body-force integration of any order, isotropic thermal strain, nodal reactions | `kernel/forge-fea/src/general.rs` |
| CLI and decks | `forgecad fea`: inspect, solve, VTK, CalculiX decks (solid, shell, assembly) and deck readback | `interface/forge-cli/src/fea` |
| Mesh controls | swap, split, collapse, smooth, lock, region size, CAD-edge size and solid face size as anchored text (`mesh_controls`), replayed after every CAD change with a per-control status; solid splits likewise ([mesh_controls.md](mesh_controls.md)) | `interface/forge-fea-lang/src/mesh_control.rs` |
| Editor | structural tabs in the desktop and browser app: mesh, quality, pick, go to element, edge and region mesh controls with their status list, undo/redo, save | `interface/forge-render/src/gui_fea.rs` |
| Verification | analytic, NAFEMS and MacNeal–Harder cases with outside-solver parity | `verify/forge-fea-verify`, `.github/workflows/fea-verify.yml`, [verification.md](verification.md) |

## Verified

- **Analytic and published benchmarks** (`forge-fea-verify`, every number and source in
  [verification.md](verification.md)):
  - patch tests exact to round-off;
  - manufactured solution at observed L2 order 3.06 and energy order 1.93;
  - Lamé within 5e-5;
  - Kirsch concentration within 0.08%;
  - NAFEMS LE1 0.5%, LE10 1.4%, LE11 0.9%;
  - MacNeal–Harder straight, curved and twisted beams within 1.5%;
  - thick-walled cylinder at ν 0.49–0.4999 within 0.4% in displacement.
- **CalculiX 2.21:** solves the same discrete problems and agrees in displacement, reaction and
  integration-point stress to about 2e-7, its print precision.
- **Code_Aster 17.4.22:** agrees to 1e-11 or better on straight-sided cells, including ν 0.4999.
  On curved cells it differs by its own TETRA10 quadrature: 1e-7 to 6e-4, shrinking with
  refinement.
- **Identity:** one and N threads give byte-identical verification outputs. So do native and
  wasm32-wasip1 on the quick meshes; the LE10 and LE11 reporting meshes need direct factors past
  a 32-bit heap.
- **CLI decks:** `solid_ccx.py`, `general_solid_parity.py` and `shell_patch.py` pass on the
  merged branch with CalculiX 2.21. forgecad's native and WASI meshes, decks and fields are
  byte-identical.

## Open

In the order the owner set:

1. **Manual mesh control as text.** Swap, split, collapse, smooth and lock are recorded as
   anchored controls, replayed after a geometry change, and each reports whether it reattached
   (landed, [mesh_controls.md](mesh_controls.md)). Shells also take anchored sizes (a graded
   region size and a CAD-edge size) and solids anchored face sizes, meshed by the general
   mesher. Still open: controls on folded sheets, and sizes for the swept and revolved meshers.
2. **Solver scale.** Landed:
   - p-multigrid CG past 60,000 unknowns, deterministic across threads and wasm32. LE11 solves
     in 5.8 s and 271 MiB on one thread, against 128 s and 4.25 GB direct.
   - A smoothed-aggregation AMG for the linear level past 12,000 corner nodes. About 1.13
     million unknowns solve in 132 s and 1.8 GB on 4 threads, against 148 s and 2.9 GB with
     the exact factor.
   - The 12k Tet10 cap is lifted to 300k.

   Details are in [solver.md](solver.md). Still open: a stronger smoother on poorly shaped
   meshes, and tied models (still direct).
3. **General volume mesher.** The 18-part linear survey fills all 18, native = WASI: the turned
   hub's curved-patch facets now split within the CAD rounding budget. Still open: a Tet10 study
   of the hub. Its failing cells are all curved ones on the R1 torus fillet (r ≈ 30, z ≈ −48);
   without that fillet the hub meshes (69,139 Tet10 at 4 mm). Placing recovered trim vertices on
   the CAD (branch `…-fea-mesher-place`) moves the failure later but does not remove it, and a
   graded size field with curvature sizing (0.5 × radius) ran past 90 minutes on one core: the
   next attempt should size the fillet's boundary before the fill rather than grade the volume.
   Also open: the import corpora with typed refusals; hex, wedge and pyramid cells;
   quad-dominant shells.
4. **Post-processing in the app.** Landed for solid studies: Solve in the ribbon (a background
   job), von Mises and displacement contours with a banded legend, the deformed shape
   (automatic or typed magnification), a probed node's values, and the maxima, reaction and
   residual in the sheet. Compare with CalculiX (desktop: the `--solid-deck` deck run by a
   local `ccx` as a separate program) and Save Report (Markdown beside the study). Desktop and
   browser, equal to a direct and a native solve. Still open: sections, revision comparison,
   shells and assemblies.
5. **Error estimates.** Energy-norm and residual estimators shown on the mesh, with optional
   adaptive refinement.
6. **Modal, buckling, thermal, bonded and contact connections,** working through the ledger.

Known limits found by verification:

- Near incompressibility (ν ≥ 0.49), the fully integrated Tet10's stresses oscillate, although
  its displacements stay accurate. This needs a mixed u–p or B-bar element.
- The native shell solver does not exist yet; S3 shells are exported and checked in CalculiX
  only.
