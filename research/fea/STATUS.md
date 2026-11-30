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
| Solver | linear static isotropic elasticity, Tet10, four-point stiffness rule, sparse Cholesky; retained factor for load and material edits | `kernel/forge-fea` |
| General problems | prescribed nonzero displacements, assembled nodal loads, traction and body-force integration of any order, isotropic thermal strain, nodal reactions | `kernel/forge-fea/src/general.rs` |
| CLI and decks | `forgecad fea`: inspect, solve, VTK, CalculiX decks (solid, shell, assembly) and deck readback | `interface/forge-cli/src/fea` |
| Editor | structural tabs in the desktop and browser app: mesh, quality, pick, local edits, undo/redo, save | `interface/forge-render/src/gui_fea.rs` |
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
- **Identity:** native and wasm32-wasip1 give byte-identical verification outputs, as do one
  and N threads.
- **CLI decks:** the `forgecad fea` CLI's exported decks against CalculiX, and its native = WASI
  meshes, decks and fields: `research/fea/solid_ccx.py` passes on the merged branch. The general
  solid and shell patch scripts run in the fea-verify `cli` job; their results are recorded in
  [verification.md](verification.md).

## Open

In the order the owner set:

1. **Manual mesh control as text.** Every size, swap, split, collapse, smooth and lock is
   recorded in the study, anchored to CAD, and replayed after a geometry change, or reports
   exactly what it cannot reattach. Today sizes, swaps and splits are recorded; collapse, smooth
   and lock are not.
2. **Solver scale.** PCG with AMG or p-multigrid beside the direct solver; memory-lean assembly;
   lift the 12k/24k element cap; about 10⁶ DOF on a laptop, deterministic across thread counts.
3. **General volume mesher.** The turned hub's boundary recovery; the 18-part survey and import
   corpora with typed refusals; hex, wedge and pyramid cells; quad-dominant shells.
4. **Post-processing in the app.** Contours, deformed shape, probes, sections, revision
   comparison, units throughout.
5. **Error estimates.** Energy-norm and residual estimators shown on the mesh, with optional
   adaptive refinement.
6. **Modal, buckling, thermal, bonded and contact connections,** working through the ledger.

Known limits found by verification:

- Near incompressibility (ν ≥ 0.49), the fully integrated Tet10's stresses oscillate, although
  its displacements stay accurate. This needs a mixed u–p or B-bar element.
- The native shell solver does not exist yet; S3 shells are exported and checked in CalculiX
  only.
