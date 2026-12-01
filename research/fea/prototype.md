# Structural FEA prototype

Run the included machined bracket from the repository root.

```sh
cargo run --locked -p forge-cli -- fea examples/machined/bracket_fea.fg --inspect
cargo run --locked -p forge-cli -- fea examples/machined/bracket_fea.fg --vtk bracket.vtk
```

Open the VTK file in ParaView. Color by `axial_stress_MPa` to see the element-centre stress along the force direction. Use Warp By Vector with `displacement_mm` to see the deformed shape. The file contains the undeformed mesh and actual displacements in mm. A warp scale of 1 shows displacement to scale.

## Edit a study

The companion file points to an authored part relative to the study. `fixed` constrains all three translations. `force_n` is a total force in world coordinates, distributed as uniform traction over `loaded`. The example applies 1,000 N to a 420 mm² face. The isotropic modulus and Poisson ratio are explicit study inputs. The example uses 210,000 MPa and 0.30 as illustrative values.

Change `size_mm` for the profile and through-thickness layers. Set `refine` to a named hole wall and reduce `local_mm` to add circumferential divisions and graded rings around it. To follow the example edit, change `shared bore` in the part from 10 to 11 mm and rerun the same study. Each invocation evaluates the current part, resolves the selectors and remeshes.

The optional probe uses a cube aligned to the extrusion sketch at mid-thickness. Its centre lies `probe_offset_mm` beyond `probe_wall` in the sketch's positive Y direction. The reported axial stress approximates the cube average using eight Gauss samples of the recovered element field. A coarse mesh can give an accurate reaction and still have substantial stress error near a hole. Compare the same physical probe across mesh sizes.

## Mesh an evaluated solid

A full-solid study can set `mesher = "unstructured"`. The input is the evaluated solid with its trimmed faces and shared CAD edges. This works for native feature names and for geometric selections on native or imported STEP bodies. The solver, editor preview and deck exporter resolve the same study. In automatic mode an eligible prismatic study can use its specialized mesh. A study outside that model goes through the general mesher.

```sh
forgecad fea examples/structural/general_solid/ramp_study.fg --vtk ramp.vtk
forgecad fea examples/structural/general_solid/blind_pocket_study.fg --inspect
forgecad fea examples/structural/general_solid/housing.fg --inspect-boundary 0.1
forgecad fea examples/structural/general_solid/housing.fg --inspect-volume 0.1 --vtk housing-linear.vtk
forgecad fea examples/structural/general_solid/housing_study.fg --vtk housing-solved.vtk
```

The first command solves a block with a ramp cut across part of its width. Pressure acts on the inclined face. The second study loads the floor of a blind pocket that leaves a 1 mm side wall. Geometric selectors use an interior point on the trimmed face. For example, `plane_at(nx,ny,nz,x,y,z)` selects a connected coplanar patch from its outward normal and witness point. A witness on a trim, in a hole or shared by multiple candidates produces a diagnostic. Selections can survive a STEP round trip with different face numbering.

Boundary inspection reports the CAD and faceted area and volume at the requested chord tolerance in millimetres. Volume inspection produces an intermediate, straight-sided Tet4 mesh of the material, before study sizing or loads. Its signature includes coordinates, connectivity, boundary facets and owning CAD faces. The mesher recovers the labeled facets, classifies the two sides by a flood from the exterior, and checks the orientation of the material boundary. A closed inner shell can enclose a void. A failed recovery identifies an unresolved constraint and stops the fill.

A structural study goes further. It applies global and selected-face sizes, places quadratic boundary nodes on their CAD curves or surfaces, and checks the Jacobian throughout each Tet10. Evaluation and a successful linear fill alone do not establish that a part can be solved. Cross-drilled and chamfered parts are regression fixtures for the transition from linear fill to curved analysis elements.

When a fine request cannot be meshed directly, the general mesher can start at a coarser preferred size and refine its CAD-bound volume. It checks the final global edge lengths, selected-face edge lengths and all cell Jacobians again. Direct attempts allow 12,000 tetrahedra. The fine stage can use up to 24,000 after the coarse mesh passes inspection. For larger structural meshes the solver builds its symbolic Cholesky pattern using all three spatial coordinates and checks the memory needed for the numeric panels before allocation. The limit on a single numeric panel is 1.5 GiB. The stiffness matrix, symbolic pattern and solver workspaces use additional memory. A retained material edit keeps the previous factor alive until the replacement succeeds.

The linear boundary audit detects triangle intersections outside their shared topology. On the elevated mesh, the preprocessor verifies matching quadratic nodes and orientations on shared faces, and checks exterior Tri6 pairs that share no corner for clearance. Secondary intersections between neighboring curved facets and self-intersection of an individual curved facet remain outside that last check.

### Verification of the general mesher

The chamfer regression starts with the existing machined bracket study and adds a 1 mm chamfer to the bore. At 10 mm global and 2 mm bore sizing, the general branch produced 7,900 Tet10 elements and 13,447 nodes. CAD volume was 36,694.932250 mm³ and integrated mesh volume was 36,694.940309 mm³. The native and STEP studies agreed on the loaded displacement (0.000824662 mm in X) and bore stress probe (2.569808 MPa). Relative L2 differences against a separate CalculiX solve were 7.27 × 10⁻⁸ over all nodal displacements and 1.02 × 10⁻⁷ over all integration-point stresses. This tests FE assembly and loads on the same mesh. The independent CAD volume, void witnesses and mesh-refinement tests address different errors.

The cross-drilled housing combines a blind pocket, a 1 mm side wall and two communicating bores. The physical regression checks locations inside both solid and void, including the bore intersection. It pulls an end face with 1,000 N and measures mean X displacement on that face. Each imported study reselects the load and support on the regenerated STEP body.

| Geometry | Requested size | Tet10 elements | Nodes | Mean X displacement (mm) |
| --- | ---: | ---: | ---: | ---: |
| Authored | 5 mm | 8,943 | 14,396 | 0.001771048 |
| STEP | 5 mm | 8,796 | 14,167 | 0.001771199 |
| Authored | 3.5 mm | 17,370 | 26,866 | 0.001777614 |
| STEP | 3.5 mm | 17,264 | 26,670 | 0.001777565 |

Refinement changed this displacement by 0.37% for the authored body and 0.36% for STEP. At 3.5 mm the two representations differed by 0.00275%. The maximum absolute free-equation residual in the four solves was below 6 × 10⁻¹⁰ N. The native CLI peaked at 1.42 GiB resident on the fine authored model and 1.37 GiB on the fine STEP model.

For each of the four housing studies, native Linux and WASI returned byte-identical mesh signatures, CalculiX decks and VTK fields. Independent CalculiX solves on these decks gave a maximum relative L2 difference of 1.73 × 10⁻⁷ over nodal displacements and 9.43 × 10⁻⁸ over integration-point stress tensors. The comparison also checks the physical locations of all support nodes and the resultant and centroid of the distributed load.

A separate 0.1 mm chord survey includes the 17 authored part files in `examples/machined` and the existing STEP well-with-island example. At this tolerance the straight-sided material mesher fills all 18, and Linux and WASI agree on every VTK file. The turned hub was the last refusal. Its cylindrical reliefs leave quads whose Delaunay complex has neither diagonal, so recovery has to split facets of a curved patch. No interior point of such a facet is exactly on its plane at the fixed weights in binary64. The CAD fill now rounds the exact barycentric point within its per-round budget (the 1e-5 mm repair tolerance over 64 rounds) and keeps it only if all three children keep the parent's winding. The point records its facet and weights, so the solid mesher still places it on the CAD cylinder. The first 12 rounds still split one facet each, so every part that filled before keeps its exact mesh. Past them, a round splits one facet in each failing patch component. The hub fills in about 35 rounds: 5,875 tetrahedra and 3,692 recovered boundary triangles, with a linear mesh volume equal to the boundary's. `linear_fill_recovers_the_turned_hub_and_its_step` checks the native part and its STEP export, and probes material in the 1.4 mm wall between the reliefs. This survey exercises volume meshing before loads, sizing and quadratic elevation. A Tet10 study of the hub still refuses: moving recovered trim vertices onto the CAD arcs inverts cells, and a fill that places them as it inserts them still fails in sizing and quality repair near the thin wall and the chamfers.

A held-out turned collar has a tapered shoulder and a 5 mm axial bore. Its 6 mm mesh initially passed the linear fill but inverted one Tet10 at a corner of the shoulder. On a convex, untrimmed quadrilateral of a regular cone or cylinder, the mesher can now exchange the boundary diagonal after checking a bound on the surface deviation. CAD trim vertices stay fixed. Affected curved elements and final boundary clearance must pass the usual checks. The original authored and STEP studies both produced 5,094 Tet10 elements, 8,541 nodes and a mean axial displacement of 0.002568981 mm under a 1,000 N pull. The two representations produced identical decks and fields on native Linux and WASI. CalculiX on the exported mesh gave relative L2 differences of 1.63 × 10⁻⁷ for nodal displacement and 7.38 × 10⁻⁸ for integration-point stress. Independent geometry tests check the axial void and remaining material at 75 locations. At a much finer 0.00625 mm chord, the intermediate straight-sided collar fill still refuses an unresolved facet.

The ramp cut removes 448 mm³ from a rectangular stock. At 4 MPa on its inclined face, the reaction components are 224 N in X and 448 N in Z. The computed mean inward displacement changed from 0.0104081 mm at 8 mm sizing to 0.0105071 mm at 6 mm sizing. The blind pocket's 132 mm² floor gives a 528 N resultant at the same pressure.

```sh
cargo test --locked --release -p forge-cli --test general_solid
cargo test --locked --release -p forge-cli --test fea geometric_selection
python3 research/fea/general_solid_parity.py --native target/release/forgecad --wasm target/wasm32-wasip1/release/forgecad.wasm --ccx ccx
```

Use `--housing-only` or `--collar-only` for the individual physical comparisons and `--shop-parts` for the linear survey. The study comparison regenerates STEP files, checks the bytes of the native and WASI mesh and result files, and optionally runs CalculiX on the exported model. The shipped solver and preprocessor use only local ForgeCAD crates.

## Numerical scope

The native assembly uses small-strain, linear isotropic elasticity with ten-node isoparametric tetrahedra, four-point stiffness integration and the repository's sparse Cholesky factorization. The specialized prism mesher accepts one positive, straight extrusion of a line-segment polygon with optional disjoint, perpendicular, plain through-holes. The original bracket study fixes and loads complete planar extrusion side faces. Bore midside nodes are projected onto the analytic cylinder. Curved element surfaces between those nodes approximate the CAD surface.

Each run checks positive Jacobian coefficients over each entire cell, loaded area against the selected CAD faces, integrated mesh volume against the evaluated part, free-equation residual, and force and moment equilibrium. A failed check returns an error. These checks do not estimate the discretization error in stress. A new mesh requires fresh stiffness assembly and factorization. Load changes on a fixed mesh can reuse the factor.

For a folded sheet, set `domain` to the authored sheet name and use `--inspect` to resolve faces in the folded body. The sheet preparation commands below export flat and folded shell elements. The native shell solver, assembly contact and reliable coverage of arbitrary solid bodies remain open.

```sh
cargo test --locked -p forge-fea
cargo test --locked -p forge-cli --test fea
```

## Prepare a flat sheet for a shell model

```sh
forgecad fea examples/structural/shell_plate_study.fg --inspect
forgecad fea examples/structural/shell_plate_study.fg --shell-deck plate.inp
```

The study selects one native sheet by name. Its graph supplies gauge, reference plane and material side. The finished reference skin supplies the trimmed loops. Nodes lie half a gauge below the reference skin in the sheet frame. Right-handed S3 elements face the reference skin. The model include contains the elastic material, shell section, mesh and boundary node sets. A solver input can include it and supply restraints, loads, analysis steps and output requests.

`size_mm` bounds triangle edges. The optional `hole_feature` names the authored cut whose complete inner loop gets `hole_size_mm` and a `CUT_<feature>` node set. With no feature specified, the hole size applies to all inner loops. `OUTER` holds the outer boundary. Additional `LOOP_n` sets are local to that export. Set `max_chord_mm` to bound the sagitta of **each** circular boundary chord (default 0.02 mm). The separate `max_relative_area_error` compares total triangle area to the finished CAD skin (default 0.005).

`smooth_passes` allows zero through twenty passes over interior nodes (default five). The CAD boundary stays fixed. A move must improve the worst mean-ratio quality among the incident cells and respect the edge bound. The quality scale runs from zero for a degenerate triangle to one for an equilateral triangle. `min_quality` sets a refusal threshold. The example sets 0.18. Engineers must choose the appropriate acceptance limits for their load case. The flat workflow accepts line and circular trims. The folded workflow below accepts ordinary cylindrical bends whose surviving pieces have two straight tangencies and two constant-station circular ends. Forms, hardware and punches require further idealization.

The 60 × 32 × 2 mm example with a 4 mm radius hole exports 174 nodes and 271 triangles. Maximum arc deviation is 0.009744 mm, measured against the study's 0.01 mm limit. The native Linux and WASI release builds produced identical deck bytes. An independent CalculiX 2.20 membrane patch test prescribes the analytical in-plane displacement on the outside and hole boundaries. All interior in-plane degrees of freedom are solved. The maximum displacement component error was 4.99e−9 mm and the maximum stress component error across 542 integration points was 6.95e−12 MPa against 210 MPa axial stress and zero other components. This fixture exercises membrane behavior. Bending, curved shells, remeshing an assembly and revision transfer of analysis loads need their own fixtures.

```sh
# Optional external verifier with a release ForgeCAD build and CalculiX ccx available.
python3 research/fea/shell_patch.py
```

For the remaining product scope and the acceptance fixtures for each discipline, see [Engineering preprocessor coverage](preprocessor.md).

## Prepare an imported STEP plate

Open `examples/structural/imported_plate/study.fg` in the structural editor. The referenced Forge part imports an exact STEP body. The study names its import feature with `imported_plate`. It binds a through-bore by its three-dimensional midpoint on the midsurface, gives that rim a study name, and attaches its mesh size and total force to the name. This selector deliberately requires rebinding when the bore moves. An assembly can assign this study to multiple occurrences.

```sh
forgecad fea examples/structural/imported_plate/study.fg --case-deck pull plate.inp
forgecad fea plate.inp --check-deck
python3 research/fea/imported_plate_parity.py
python3 research/fea/imported_plate_parity.py --ccx /path/to/ccx
```

The recognizer checks both trimmed rectangular skins, their spacing and orientation, each exterior wall, each circular rim and cylindrical side, and the solid volume and skin areas. It chooses a consistent outward normal and projects the mesh halfway between the skins. The fixture measures 64 × 36 × 3 mm with an 8 mm bore. The default mesh has 193 nodes, 307 oriented S3 elements and 45 nodes on the loaded rim, all on the plane z = 1.5 mm. The independent readback checks the rectangle and bore in physical coordinates, boundary connectivity, chord error, the 120 N resultant and its moment. A rotated plate exercises a different world axis. A blind pocket and a cube with no unique thin axis are refused. Accepted geometry currently requires a single closed rectangular plate of uniform thickness. Bends, adjoining ribs, countersunk holes and arbitrary imported walls need further recognition and meshing work.

The Chromium fixture picks a displayed triangle, changes the bore sizing from 1 to 0.5 mm, saves and verifies the resulting mesh signature and static deck against native execution. A STEP replacement moves the bore center from y = 6 to y = 9 mm. The old binding fails and clears the selected cell and mesh. After rebinding, the same 120 N produces a moment of −1080 N·mm about Z, previously −720 N·mm. The native and WASI batch fixture also compares reports, signatures, case decks and regenerated STEP bytes. [Browser fixture](../../interface/forge-render/web/tests/fea_imported.cjs) · [Batch and solver fixture](imported_plate_parity.py)

The optional CalculiX run independently solves the imported plate and an exact native sheet of the same dimensions. Both use a fixed outer rim and a 120 N in-plane bore load. The meshes differ. With nominal sizes of 6, 3 and 1.5 mm, the force-weighted bore displacements of the imported model were 0.0000799154, 0.0000823368 and 0.0000834652 mm. The relative differences against the native plate were 0.584%, 0.208% and 0.0263%. All six support reactions balanced the applied load within 0.00001 N. CalculiX is an optional external verifier for this fixture.

For retained revisions, the cache records the exact bytes decoded as each solid and the format admitted under the authored file name. Changing a STEP through a symlink, replacing it with equal-length bytes, or reading two different versions during one update invalidates the affected result. The on-disk dependency record changed format, so previously persisted entries are rebuilt on first use. The original source and STEP files remain independently editable.

A second acceptance fixture places two imported definitions 25,000 times each. Run `python3 research/fea/assembly_mesh_scale.py --imported-plates --occurrences 50000 --runs 2 --compare-wasi`. Before the edit, two local meshes represented 9,725,000 placed nodes and 15,500,000 S3 elements. Replacing one STEP and rebinding its bore produced 11,425,000 nodes and 18,650,000 elements across the occurrences. A retained assembly preview rebuilt one definition and kept the same mesh allocation for the other. The rotated occurrence's 45 bore nodes followed its new center from (46854, 8729, 1.5) to (46856, 8736, 1.5) mm. Native and WASI agreed on the complete placement listing and mesh signature at both revisions. Across two checks of two fresh assignments each, the native audit peaked at 69.9 MiB. The median original/revised times were 185/223 ms in one check and 90/101 ms in the other. Other verification was running on the same host. This measures instanced mesh assignment and revision. Assembling and solving a global stiffness matrix at that size remains open.

## Prepare the folded rack hinge

```sh
forgecad fea examples/structural/rack_hinge_shell_study.fg --shell-deck hinge.inp
python3 research/fea/hinge_bending.py --ccx ccx
```

The study names sheet `leg`, bend feature `vert` and the pin cut `bore_cut`. The `boundary_features` list names `screws`, whose four hole contours form a single solver node set. Each side face of a named group must map to a complete inner contour on the selected sheet. The exporter takes the folded body from the final model, including when the document also contains a displaced unfold. It meshes the two trimmed wall midsurfaces, then connects their tangent edge nodes on the cylinder at inside radius plus half the gauge. The blank's development K factor does not set this radius.

The fixture has 1.88 mm gauge, 1.6 mm inside bend radius and five holes. The CAD midsurface area is 2456.556022 mm². At the example settings the mesh area is 2457.090355 mm², the largest edge is 3.999917 mm, and the maximum arc chord deviation is 0.00998739 mm. The export checks manifold edge use, oriented hole and outer boundaries, Euler characteristic, wall and bend normals, and the relationship between midsurface area and solid volume. The revision test changes gauge and pin diameter and checks the actual coordinates in the named pin and screw sets. A second fixture deepens a wall-end relief by 1 mm and measures the 2 mm² loss on both upward and downward bends. The multi-bend and crossing-cut case below extends this fixture.

The optional CalculiX 2.20 fixture constrains translations on the four screw rims and applies 100 N in the negative Z direction uniformly around the pin rim of the isolated bracket. Material parameters (210 GPa, Poisson ratio 0.3) and restraints are illustrative. Each level tightens chord tolerance and hole sizing along with global edge size. The largest force imbalance over the four runs was 1.08e−8 N.

| Size (mm) | S3 elements | Load-weighted pin displacement in Z (mm) |
| ---: | ---: | ---: |
| 4 | 1,043 | −0.19598617 |
| 2 | 3,602 | −0.23533409 |
| 1 | 13,024 | −0.25267615 |
| 0.5 | 49,538 | −0.25830551 |

The last refinement changed displacement by 2.179%. This comparison measures sensitivity to discretization under the stated restraints. It supplies no peak-stress error bound or validation of the installed hinge's bolt or pin contact. The base and revised rack decks, flat plate, downward-relief fixture and split-band refusal were compared across Linux and WASI. The base rack deck SHA-256 is `a861cd23a742827c793f1d8be87ca32b02ee84f680788f9b9b7310e58a2ede58`.

## Author a standalone shell load case

A shell study can contain several independent linear static cases. Each case uses the sheet's isotropic material and section. The rack hinge fixture includes this declaration.

```fg
static_cases = {
  transverse: {
    fixed_translations: ["screws"],
    rim_forces: [{on: "bore_cut", total_n: (0, 0, -100)}]
  }
}
```

```sh
forgecad fea examples/structural/rack_hinge_shell_study.fg --inspect
forgecad fea examples/structural/rack_hinge_shell_study.fg --case-deck transverse hinge.inp
ccx -i hinge
```

All three translations at each selected support node are fixed. Rotations are free. Use a cut feature's exact name or `"@outer"` for the sheet perimeter. `total_n` is a global XYZ force in newtons distributed uniformly per millimetre along the target's polygonal rims. A group of four holes receives the specified total once, shared according to each hole's perimeter. The application assigns half of each edge's contribution to each end. Multiple forces may act on one rim. Support groups must be disjoint and loaded nodes must be free.

Inspection resolves every declared case and reports the applied force and its moment about the model origin in N mm. Standalone export writes only the selected case's step. CalculiX prints loaded displacements and summed reactions for each support group. `--shell-deck` continues to write the model include. If a revision removes a target, covers only part of a hole, or puts a load on a restrained node, validation fails before the output file is opened.

The flat plate regression moves one of two unequal holes cut by the same feature. It reconstructs both rims from free S3 edges and checks each force component and the integrated moment after each revision. An opposing-load regression checks that combining +10²⁰, +1 and −10²⁰ N on the same rim still exports the single-newton deck. The external solver fixture reads the emitted cards independently, checks reactions and displacement under mesh refinement, then repeats the coarse mesh at −1.23456789012345 × 10⁻⁹ N to check field formatting and linear scaling. Verify Linux/WASI deck bytes, reports and refusal behavior with `python3 research/fea/shell_case_parity.py` after building both release targets. These cases cover rim loads on individual supported native sheets. Pressure and prescribed motion on shells and general solver interchange remain open. The coupled example below extends rim loading to joined sheets.

## Keep a cut open through a fold

```sh
forgecad fea examples/structural/slotted_channel_study.fg --shell-deck channel.inp
python3 research/fea/hinge_bending.py --fixture channel --ccx ccx
```

The channel has a base, a raised flange, and a return flange attached to the raised flange about a different axis. The study names both flanges in `bend_features`. Every ordinary bend must appear once. The exporter takes their geometry and orientation from their final CAD faces. Reversing the names gives the same deck. `bend_feature` remains available for one bend.

A 6 × 2 mm opening in the developed sheet crosses the first bend. The finished cylinder has two remaining rectangular faces. Each gets its own mesh strip, attached to the corresponding wall edges. The solver set `CUT_service_cut` follows the whole opening across the walls and curved strips. `CUT_mount_cut` follows the hole in the return flange. A revised fixture moves the slot by 3 mm and widens it by 1 mm. The predicted midsurface area removed by widening is 6.314159 mm², accounting for the difference between the K-factor development radius and the geometrical midsurface radius. Tests check the area change, both rim positions, open edges, and the absence of triangles spanning the gap in the bend. Two independent crossing cuts can also divide one bend into three strips.

At 3 mm sizing the fixture has 627 nodes and 1,075 S3 elements. Its mesh covers 1767.494059 mm² against 1767.544236 mm² from the CAD. The SHA-256 of the deck is `2f2463086bbcc2f500a9ee664e4c9c76a00349b5e51b352612302ab7128dcdc6`. A cut ending partway across the cylinder produces a different trim topology and currently returns a refusal. Hemmed and formed parts and divided planar walls remain open. Folded exports have cumulative limits of 600,000 nodes and 1,000,000 triangles, in addition to the patch limits.

For the existing cases, native Linux release inspection was compared with commit `4e9fa67aa`. Both binaries were copied to the same directory, warmed up twice and run in alternating order on one pinned CPU. Median times for 101 fresh processes each were 2.15 ms before and after for the flat plate, and 6.15 to 6.11 ms for the rack hinge. At 49,538 triangles the hinge took 41.21 to 36.27 ms over 31 runs per version. The new connectivity check sorts edge uses in a contiguous array and indexes only free edges for boundary traversal.

The CalculiX 2.20 fixture constrains translations at the return flange's mounting hole and distributes 100 N in negative Z around the service opening. Mean displacement is weighted by the load on each rim node.

| Global size (mm) | S3 elements | Mean slot displacement in Z (mm) |
| ---: | ---: | ---: |
| 4 | 705 | −0.01266006 |
| 2 | 2,585 | −0.01645368 |
| 1 | 9,426 | −0.01870874 |
| 0.5 | 36,662 | −0.01984927 |
| 0.25 | 144,221 | −0.02021551 |

At 0.5 mm the last change in displacement was 5.75%. One more refinement brought the change to 1.812%. The finest mesh had a support force residual of 6.65e−9 N. The test checks load transfer and refinement sensitivity for this isolated component. Local stress convergence and assembly contact remain unverified.

## Inspect and edit a solid study

Open [the machined bracket study](../../examples/structural/bracket_cases.fg) in the structural workbench. The `pull` case distributes 1,000 N across the end face. The `bearing` case applies 10 MPa inward on the whole cylindrical bore. The pressure is uniform around its circumference, so the net transverse force is zero. The part, material, mesh sizes and bore stress probe are shared.

```sh
forgecad fea examples/structural/bracket_cases.fg --inspect
forgecad fea examples/structural/bracket_cases.fg --case bearing --vtk /tmp/bracket.vtk
forgecad fea examples/structural/bracket_cases.fg --case bearing --solid-deck /tmp/bracket.inp
forgecad fea examples/structural/solid_assembly/analysis.fg --assembly-mesh --list
forgecad fea examples/structural/bonded_pair/analysis.fg --solid-assembly-case tension
```

The bracket has 1,146 ten-node tetrahedra and 2,115 nodes at its example sizing. The editor draws four display triangles per exterior quadratic face, carrying the face's actual node IDs and owning element into the inspector. Local bore sizing regenerates the mesh. Splitting a selected element inserts five interior nodes and replaces the parent with four Tet10 cells. Their quadratic maps restrict the original mapping exactly in reference coordinates. The old exterior Tri6s, fixed nodes and pressure faces retain their IDs. The saved split checks the parent node IDs and coordinates before replay. A stale parent requires reselection. The CLI prints the edited recipe with `--split-tet ELEMENT` using a one-based element number. Save the recipe in the original study directory to preserve its relative CAD path.

Every accepted cell passes the positive-Jacobian certificate over its entire volume. Inspection reports the corner mean ratio separately from the sampled scaled Jacobian. The study can require a minimum mean ratio and tighten the default 0.1% CAD volume tolerance. Geometry or topology errors stop preparation. Quality threshold failures remain available in the inspector and stop solve or export.

[Imported cap-pressure example](../../examples/structural/imported_plate/solid_cap_pressure.fg) exercises an unmodified rectangular STEP solid with a cylindrical bore. Its load uses a cap's outward normal, and its clamp uses the bore center. Changing an imported bore center requires explicit rebinding. At 4 MPa, the analytical net cap area predicts 9,014.938 N. ForgeCAD integrates 9,014.969 N on the discrete curved surface. Because the loaded cap shares nodes with the clamped bore, comparison with CalculiX subtracts the applied force on constrained degrees of freedom from the printed internal forces. That gives 9,014.967 N. The general volume mesher described above also handles the tested blind-pocket and cross-drilled parts. Coverage of arbitrary castings and lofts remains open.

[The two-bracket assembly](../../examples/structural/solid_assembly/analysis.fg) places one mesh definition at two different orientations. A separate batch assignment test used 50,000 placements of the same bracket, representing 57.3 million tetrahedra through shared connectivity. That test checked definition and placement counts. The mechanical assembly proof uses two loaded bars.

[Two bars in tension](../../examples/structural/bonded_pair/analysis.fg) use the same material and share their complete, coincident planar interface. The bond matches both corners and mid-edge nodes in the assembly frame and requires opposite exterior winding. A gap, different face triangulations or inadequate world-coordinate precision causes the join to fail. With 120 N applied, the predicted end displacement is 0.002 mm and strain energy is 0.12 N·mm. CalculiX reproduces the displacement and reaction on the assembled deck. Mixed shell/solid assignment is available for inspection in batch. Shell-to-solid coupling, frictional contact and fastener behavior remain open.

[The solver comparison](solid_ccx.py) reads ForgeCAD's VTK result and CalculiX's nodal and integration-point fields. On the bracket under total end force, the relative L2 differences in displacement and stress are both below 0.00002%. With the bore under pressure, they are 0.0264% and 0.146% respectively. Using the same independently integrated nodal pressure vector in CalculiX reduces the displacement difference to 0.000014%. The two pressure quadratures account for the larger difference on the standard distributed-pressure deck.

## Bracket measurements

All rows use the same 10 mm bore, 1,000 N load and 1 mm probe cube. The displacement is the loaded face's area-weighted mean along the force. The stress is the probe's estimated volume average.

| Global size (mm) | Bore size (mm) | Tet10 elements | Displacement (µm) | Probe axial stress (MPa) |
| ---: | ---: | ---: | ---: | ---: |
| 10 | 2 | 1,146 | 0.822693 | 3.187914 |
| 10 | 1 | 1,866 | 0.822975 | 3.180032 |
| 7 | 1.5 | 1,626 | 0.824602 | 3.201382 |
| 5 | 1 | 3,879 | 0.824853 | 3.139490 |

The medium-to-fine change was 0.03% in displacement and 1.93% in probe stress. These differences describe mesh sensitivity. A certified stress error bound remains open. At the example settings, increasing the bore diameter to 11 mm moved the probe centre from Y = 25 to 25.5 mm and increased axial displacement to 0.839082 µm. Restoring the original part reproduced the original VTK byte-for-byte.

On the pinned Rust 1.99.1 toolchain, the example's x86-64 Linux and wasm32-wasip1 CLI runs produced identical reports and VTK bytes. The analytical tension bar reproduced the axial field at every exported node and 50 MPa at every element centre. The transverse-loaded cantilever gave 0.00478921 mm versus 0.00476190 mm from slender-beam theory.

The follow-on pressure studies include full-solid bore loading, revolved pockets, directional supports and automated mesh sensitivity. [Pressure studies and verification](pressure-and-refinement.md)

### Inspecting the installed rack hinges

The two assembly studies in `examples/rack18u/asm` bind the support and load locations on the folded bracket occurrence. Run these commands from the repository root with the built `forgecad` CLI on the path.

```sh
forgecad fea examples/rack18u/asm/hinge_lower_study.fg --inspect
forgecad fea examples/rack18u/asm/hinge_upper_study.fg --preview upper.png
forgecad fea revised/asm/hinge_lower_study.fg --compare original/asm/hinge_lower_study.fg
```

Each study names the assembly, occurrence, placed body, candidate face roles and required joints. Each joint binding records the joint path, the anchor on the occurrence and its intended mating endpoint. The load carrier has its own occurrence and joint because the shoulder screw is fastened to the door. The inspector resolves both ends of each selected joint in the solved assembly, checks the bracket and mating axes against the exact cylindrical bore, and checks the carrier axis on the load bore. Each support and the load must resolve to distinct faces. An ambiguous, missing, or misaligned binding stops inspection.

The report includes face names, bore diameters and areas, joint kinds and assembly-space axes for both mating endpoints. It resolves names on the finished physical body so both halves of a circular cut contribute. On the 1.88 mm hinge, each installed 6.6 mm screw bore has 38.980882 mm² of wall area and the 8.2 mm pin bore has 48.430792 mm². The preview shows the isolated folded bracket in part coordinates, with blue support faces and an orange load face. Comparison rebuilds both studies relative to their own files and compares the reported bindings at six decimal places. Keep the original assembly and parts alongside the baseline study. The 0.01 mm radial tolerance in the examples is a study input. The angular check uses the kernel's parallel-axis tolerance.

This inspection establishes coaxiality on analytic bore faces. Axial engagement, fastener stiffness, contact, and the folded-shell solve remain separate engineering checks.

### Assembly size and the scope of inspection

The release inspector at `9056e47ca` was exercised on Linux with four CPUs available, using the lower rack hinge study. Synthetic mounted screw pairs add two occurrences and one joint per pair. Additional screw definitions use different shank lengths. Each measurement launches a fresh process. The test compares its report byte-for-byte against the unmodified rack, moves the pin bore 2 mm and checks for the measured failure. It also points the load carrier at the last added bolt and checks that its endpoint resolves and fails alignment.

| Arrangement | Added occurrences | Screw definitions | Added joints | Valid inspections timed | Median elapsed (s) | Peak RSS (MiB) |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Flat | 1,000 | 1 | 500 | 3 | 0.394 | 141.0 |
| Flat | 1,000 | 500 | 500 | 3 | 2.508 | 272.6 |
| Flat | 10,000 | 1 | 5,000 | 3 | 0.921 | 192.9 |
| Flat | 10,000 | 500 | 5,000 | 3 | 4.215 | 325.8 |
| Flat | 50,000 | 500 | 25,000 | 0 | Evaluator reached its 20,000-feature budget | — |
| 500 subassemblies | 50,000 | 500 | 25,000 | 1 | 3.359 | 353.6 |

```sh
python3 research/fea/assembly_scale.py 1000:1 1000:500 10000:1 10000:500
python3 research/fea/assembly_scale.py --nested 50000:500
```

These cases inspect one hinge within the assembly. They leave assembly-wide connection validation, meshing throughput, interactive editing, and incremental revision latency unmeasured. The flat failure can be reproduced by running the last command without `--nested`.

### Auditing connections throughout an assembly

```sh
forgecad fea examples/rack18u/asm/rack.fg --connections --list
forgecad fea examples/rack18u/asm/hinge_connections.fg --connections
forgecad fea revised/asm/hinge_connections.fg --connections --compare baseline/asm/hinge_connections.fg
```

The first command resolves the endpoints of every authored CAD joint and constraint through nested occurrences in one assembly evaluation. The list identifies both ends, the joint kind, suppressed connections, and connections to reference-only parts. It also lists fit declarations, fit rules, and motion relations. Resolving CAD endpoints establishes their placed frames. Contact, stiffness, fastener engagement, and the intended physical analysis representation need separate checks.

A structural connection manifest declares an `assembly` and a list of `studies`. Each study uses the existing occurrence-study format and targets the same assembly. The audit evaluates all listed studies against the shared assembly, reuses finished geometry for repeated occurrences of a part, and reports independent binding failures together. A bad required endpoint, a failed study, or an assembly error produces a nonzero exit status. An explicitly suppressed CAD connection or a CAD connection locating a reference part is listed separately. A study that assigns its load or support to such a connection fails.

Revision comparison rebuilds the baseline and current assembly and compares their endpoint inventories. The report identifies added, removed, and changed rows and repaired studies. Within that comparison, a previously passed bore study can reuse its result when its declaration, target body and face roles, and the required joints' endpoints, frames, occurrence poses, part source signatures and physical-body selections match. Body comparisons are shared across occurrences of the same built part. A failed or unproven study runs again. The reuse decision concerns the geometric binding checks; assembly evaluation still runs for both revisions. A source-only edit can conservatively trigger a recheck.

```sh
python3 research/fea/assembly_scale.py --connections --nested --runs 3 50000:500
```

The scale check verifies that the summary includes every added joint. It then assigns the load to the final generated bolt and checks the resulting alignment diagnostic. Finally it displaces the real bracket bore by 2 mm and requires failures for both hinge studies.

With 50,000 added occurrences, 500 screw definitions and 25,000 added joints in the nested fixture, the manifest audit resolved 25,840 physical joints and constraints and checked both hinge studies. Three fresh native release processes on the four-CPU Linux host took a median 3.883 s with peak RSS of 424.5 MiB. On the same fixture, single-hinge inspection took 3.498 s with peak RSS of 424.2 MiB. The audit additionally enumerates, indexes, and classifies the complete connection inventory and checks the second hinge. These measurements cover endpoint and declared bore checks. The flat-document evaluator budget described above still applies.

To verify report bytes and exit status across native Linux and WASI releases, run `python3 research/fea/connection_parity.py`. This includes the full rack listing through a pipe, revision comparison, the individual hinge reports, and a failed inspection of both hinges.

## Read back a standalone structural deck

```sh
forgecad fea examples/structural/rack_hinge_shell_study.fg --case-deck transverse hinge.inp
forgecad fea hinge.inp --check-deck
```

The reader checks the declared mm/N/MPa standalone deck using the bytes on disk. It reconstructs connected, consistently oriented S3 elements and physical rims, checks complete boundary sets and material/section assignments, and resolves load, restraint and output references. It reports the resultant and moment from the serialized coordinates and nodal forces. Unsupported cards and options, duplicate identifiers, oversized records and ambiguous numeric-leading solver set names produce errors. A single-sheet case has one isotropic material, one section and one linear static step. The coupled dialect below supports several regions, materials and gauges. A deck alone cannot establish its CAD provenance.

On the 0.25 mm slotted-channel fixture the reader checked 73,301 nodes and 144,221 S3 triangles, with 503 restrained nodes and 338 loaded nodes. The 7,686,579-byte deck had a resultant of −100 N in Z and a moment of (−900, 3748.003227413, 0) N mm about the origin. Five fresh Linux x86-64 release processes on an AMD EPYC 9V74 had a median readback time of 0.217 s and maximum peak RSS of 23.5 MiB. The WASI readback of the same file printed a byte-identical report.

## Assign native sheet meshes to an assembly

```sh
forgecad fea examples/structural/rack_assembly_mesh.fg --assembly-mesh
forgecad fea examples/structural/rack_assembly_mesh.fg --assembly-mesh --list
python3 research/fea/assembly_mesh_scale.py --occurrences 50000 --runs 5 --compare-wasi
python3 research/fea/assembly_mesh_scale.py --occurrences 50000 --definitions 500 --runs 5 --compare-wasi
```

A structural manifest names its assembly and maps study labels to native sheet studies in `shell_studies`. Each study names its source part. Assignment uses its resolved document path and checks the exact placed solid against the study geometry. A part override, different body or vanished live target causes a diagnostic. Identically named files in other directories remain distinct. Listing includes solved world placements, with unassigned physical parts, reference geometry and suppressed occurrences identified separately.

The rack manifest assigns four hinges to one definition with 659 nodes and 1,043 triangles. It identifies 849 other active physical occurrences and seven reference occurrences. On a nested placement revision the tests rotate a parent, verify the displaced child origin and axes, and check inherited reference and suppression states.

The scale fixture places 25,000 flat plates and 25,000 folded channels in nested assemblies. It verifies each definition's mesh counts against standalone meshing, then widens the plate and reruns the assembly. The table measures fresh Linux x86-64 release CLI processes on an AMD EPYC 9V74. Elapsed values are medians of five runs per input. Peak RSS is the maximum for each input.

| Input | Definition triangles (plate, channel) | Occurrences | Instanced triangles | Time | Peak RSS |
| --- | --- | ---: | ---: | ---: | ---: |
| Base | 271, 1,075 | 50,000 | 33,650,000 | 0.108 s | 70.2 MiB |
| Wider plate | 403, 1,075 | 50,000 | 36,950,000 | 0.109 s | 70.2 MiB |

A second run used 500 distinct sheet sources with 100 placements each. The additional plate designs vary gauge and width. Baseline preparation took 1.122 s at 144.5 MiB peak RSS, with 16,917,200 instanced triangles. Revising one plate gave 16,930,400 instanced triangles in 0.825 s at 144.4 MiB. The fixture checks the actual mesh cardinality of every definition against its own standalone run. Times are independent fresh-process measurements, including reevaluation and remeshing of every assigned definition.

Each process meshes the assigned definitions locally and computes instanced triangle counts from physical placement quantities. The full occurrence lists and world frames matched between native Linux and WASI for both revisions. Persistent reuse between processes and per-instance mesh overrides remain open. The coupled export below covers conforming shell rims.

## Solve through a conforming assembly seam

```sh
forgecad fea examples/structural/seam_plate/study.fg --assembly-case-deck pull joined.inp
forgecad fea joined.inp --check-deck
ccx -i joined
python3 research/fea/assembly_seam_verify.py --ccx ccx
python3 research/fea/assembly_seam_scale.py --runs 5 --compare-wasi
python3 research/fea/assembly_seam_scale.py 64 --runs 5 --ccx ccx
```

The fixture places a flat insert in the rectangular opening of a translated frame. The assembly manifest below binds the frame's entire opening to the insert's outer boundary. All 100 N acts on the insert's bore. Only the frame's outer boundary has fixed translations.

```fg
structural
assembly = "assembly.fg"
shell_studies = {ring: "ring_study.fg", insert: "insert_study.fg"}
seams = [("frame:opening", "plug:@outer")]
static_cases = {pull: {fixed_translations: ["frame:@outer"], rim_forces: [{on: "plug:bore", total_n: (100, 0, 0)}]}}
```

Use the solved occurrence path before the colon and a named complete cut or `@outer` after it. The recipe exposes its cut through `boundary_features` or `hole_feature`. Each seam joins two complete, conforming physical rims. Each node must have one coincident partner, and adjacent nodes must describe the same edges in opposite directions. The matching bound is 16 machine epsilons times the coordinate scale, with a ceiling of one hundredth of the kernel linear tolerance. Pairs that exceed the roundoff certification limit, unmatched rim subdivisions, ambiguous nodes, repeated rims and coplanar fold-backs produce diagnostics. Complete CAD-face validation also applies to the selected sizing hole in standalone inspection and shell deck export.

The writer shares node IDs only at declared joins, places all coordinates in the solved world frame and preserves a separate element region, isotropic material assignment and gauge for each occurrence. Loads stay in global XYZ coordinates. The writer checks serialized element edges and oriented area vectors against the original mesh under rigid placement. The reader checks connected oriented S3 elements, manifold node neighborhoods, open rim coverage and the serialized resultant and moment. Rejected exports preserve the last successful deck.

At 0.5 mm mesh size, CalculiX 2.20 gave a load-weighted bore displacement of 0.000135424418 mm for the joined sheets and 0.000135423169 mm for an independently meshed continuous plate. The finest solutions differ by 0.00092%. The preceding refinement changed them by 0.307% and 0.295%, respectively. The largest force imbalance across the four pairs of solves was 5.91 × 10⁻¹³ N. At 2 mm sizing, reducing the insert modulus from 210 to 70 GPa increased the bore displacement from 0.000133840004 to 0.000295865721 mm. The verifier checks each triangle's material from its centroid against the known insert footprint.

The connected scale fixture adds translated inserts to individually named cutouts in one frame. Each row covers a full model export. Timings are medians of five native Linux x86-64 release processes on an AMD EPYC 9V74. Peak RSS covers the export process. Linux and WASI exports and readback reports matched for each size.

| Placed sheets | Shared seams | Solver nodes | S3 elements | Export | Peak RSS |
| ---: | ---: | ---: | ---: | ---: | ---: |
| 17 | 16 | 10,519 | 19,560 | 0.047 s | 21.6 MiB |
| 33 | 32 | 20,027 | 37,264 | 0.095 s | 30.9 MiB |
| 65 | 64 | 39,097 | 72,780 | 0.223 s | 60.4 MiB |

In the 65-sheet solve, support reactions balanced a 100 N load on the last insert to 1.25 × 10⁻¹³ N. The verification script traces shared edges for every insert, moves the bore on its part definition, and offsets a single inserted sheet to verify that a broken join is diagnosed. The explicit export currently has a pre-join budget of 600,000 nodes and 1,000,000 elements. The 50,000-occurrence assignment test above uses compact definition counts and does not cross this solver export path.

This connection represents a continuous, rigidly bonded shell interface. Nonmatching meshes, partial edge attachments, sliding, separation, weld flexibility/failure, shell-to-solid coupling and whole-assembly collision checks remain open. A reference comparison with ANSA is still outstanding.

On the existing 144,221-element single-sheet readback, the full node-use check now sorts and deduplicates a compact array of referenced IDs after validating every element reference. Thirty interleaved fresh processes per implementation on one pinned CPU took a median 124.8 ms at commit `fe29b8e14` and 110.8 ms with this change. Reports matched byte for byte.

### Inspect and edit a native shell study

Open `examples/structural/shell_plate_study.fg` in a desktop or browser project containing `shell_plate.fg`. The structural tab displays the S3 mesh. Pick a triangle to read its one-based solver ID, mean-ratio quality, edge lengths, source wall or bend, and named rim membership. Use **Locate worst element** to find the minimum. The view provides isometric, XY, XZ and YZ projections, pan, zoom and fit.

Change **Rim mesh size** and select **Apply mesh size**. Undo and Redo operate on the study source. Save stores the edited recipe beside the CAD part. Changing the bore's geometry under the same feature name regenerates the rim. A missing cut produces a binding diagnostic and clears the old mesh. A failed quality threshold leaves the current mesh visible for repair while the CLI refuses solver export. Finer rim spacing can lower the minimum triangle quality where small cells meet the surrounding mesh.

The browser acceptance fixture includes a saved static case and a joined frame and insert. Run it against the built web application with `node interface/forge-render/web/tests/fea.cjs OUT`. To inspect the dense folded-sheet fixture separately, run `node research/fea/editor_scale.cjs OUT`. The latter prints the native and browser mesh comparison, cold open time, view-change time and two verified pointer selections. Ordinary CI uses the functional fixture. Timings depend on the browser, adapter, viewport and host load.

In the browser plate fixture, reducing the bore target to 0.5 mm produced 277 S3 cells. Element 85 had quality 0.175792 and could be inspected even with the minimum set to 0.18. Restoring the 1 mm target brought the case back within its original limit. Moving the authored bore from 30 to 39 mm moved the rim along with its sizing. Renaming the cut produced an unresolved-binding diagnostic. In a two-writer test, a server-side change to 0.75 mm rejected the browser's save with HTTP 412. Save As preserved the 0.5 mm draft and reopening the original on the same page recovered the 0.75 mm mesh.

The joined-model fixture changes the insert bore target from 0.4 to 0.1 mm through the browser. Reading the saved recipe headlessly reproduced the independently authored assembly deck byte for byte. The 44-node interface still passed the shared-seam check, and the assembly grew from 2,397 to 2,509 S3 elements. CalculiX 2.20 gave a load-weighted bore displacement of 0.000133852532 mm and a 2.15 × 10⁻¹³ N residual against the applied 100 N. The unedited case gave 0.000133840004 mm. Native Linux and WASI produced identical deck bytes and readback reports for the refined plate, its CAD revision, and the joined insert. The edited assembly deck's SHA-256 is `ff732fbb184f404ca489005fec568a9b42ba73bb0094dbf9e15ef6bb8c094512`.

At 1,280 × 800 in Chromium 156 with software WebGPU, the dense folded channel had 73,301 nodes and 144,221 S3 cells. All three fresh browser runs agreed with native inspection on counts and worst-element ID 81,272. The isometric pick found element 134,133 on the returned bend, and the XY pick found element 479 on the base. Median cold open to a pickable frame was 6.32 s (5.52–7.93 s), change to XY 4.12 s, and pointer click to confirmed selection 0.73 s in both views. These are end-to-end Playwright timings on a shared Linux VM running the default single-thread browser build, including GPU presentation and state polling. They establish a single-sheet measurement. An interactive 50,000-occurrence assembly, hardware-GPU latency and threaded browser operation remain unmeasured.

The revised native dense-shell inspection also ran against the prior executable in 40 pinned four-process blocks with balanced order. The paired CPU time difference was −0.11%, with a bootstrap 95% interval from −1.13% to +0.75%. Every report matched. A separate 32-block run with the original relative file paths gave median CPU times of 102.98 and 102.87 ms.

### Swap a planar shell diagonal

Pick a planar S3 triangle and open its edge controls. The edges follow the triangle’s winding and display their endpoint node IDs. Selecting an eligible edge shows the old and proposed diagonals. Applying the swap writes an `edge_swaps` entry to the study. Undo, redo and save use the same source history as a bore-size edit.

```sh
cd examples/structural
forgecad fea shell_plate_study.fg --swap-edge 24 3 > edited_plate.fg
forgecad fea edited_plate.fg --shell-deck edited_plate.inp
```

The CLI prints the updated study. Save the output beside the original study so its relative CAD paths resolve. Element numbers are one-based. Local edges 1, 2 and 3 connect the first to second, second to third, and third to first nodes in the exported S3 row. A swap replaces an interior diagonal shared by exactly two consistently oriented triangles in a strictly convex quadrilateral. Both element IDs stay in place. It checks for a duplicate diagonal, locks CAD rim edges and enforces element size and quality limits. An intermediate draft can still show a pre-existing quality issue elsewhere. Solver export checks the whole mesh.

Each operation records a fingerprint of its CAD trims, sheet frame, thickness, mesh points, ordered connectivity, rims and predecessor edits. Changing a material or load case preserves an eligible edit. Replacing or remeshing the CAD can invalidate the selection even if the same element number still exists. The study reports which edit went stale. Undo can remove edits made in the current session. For a saved study reopened after an upstream CAD change, remove the stale entry and its successors from the recipe and reselect the desired edges. Guarded connectivity editing currently covers planar triangles; bent sheets keep their existing sizing and CAD remeshing workflow.

```sh
python3 research/fea/shell_swap_parity.py --ccx /path/to/ccx
python3 research/fea/assembly_mesh_scale.py --occurrences 50000 --swap-edge 24 3 --compare-wasi
```

In the independent pull fixture, local edge 3 of element 24 was shared with element 84. The mean displacement of the loaded rim was 0.000102858973 mm before the edit, 0.000102857900 mm after one swap and 0.000102854676 mm after two. All three CalculiX solutions balanced the 100 N load and agreed with the external work calculation. Refinement from 3 to 1.5 mm changed the displacement by 1.37%. The native and WASI fixtures also check the actual element and boundary cards and refuse export on a stale moved bore. The browser test selects an edge by endpoint IDs, checks a protected rim refusal and verifies that the saved, undone and redone studies reproduce the corresponding decks.

On the 50,000-placement fixture, editing one of the two shared mesh definitions kept the full placement listing and counts (20,025,000 instanced nodes and 33,650,000 instanced S3s). The assembly mesh signature changed from `fcdf68264b02cc32149e9ccbadc582ec` to `de2e59f4bc83c62e1e13f1465e9e963f` on native Linux and WASI. Restoring the original study recovered the original signature on both targets. A separate retained-cache regression checks that both placements of the edited plate resolve to the revised mesh and that the unaffected definition keeps the same allocation.

A paired single-CPU Linux benchmark timed the release CLI computing unedited mesh signatures. Median wall time before and after adding edge editing was 2.20 → 2.25 ms for the small plate, 38.59 → 38.98 ms for a 29,787-node, 58,997-element plate and 110.74 → 111.26 ms for the 50,000-placement assembly. The paired 95% bootstrap intervals for the wall-time differences included zero on all three. On the dense plate, proposing and validating the first or second swap took 84.50 and 84.82 ms at the median. Rebuilding from a recipe with one or two persisted swaps took 44.33 and 44.71 ms. These are whole CLI operations including mesh preparation. They exclude rendering and structural solution.

### Bisect an interior shell edge

In the planar shell inspector, pick an S3, open its edge controls, choose **Split** and select the edge. The preview marks its midpoint and shows the proposed spokes to the two opposite vertices. Applying the edit adds one shared midpoint and splits both incident triangles. Two children retain the original element IDs, the other two receive new IDs at the end. Other elements and named CAD rims retain their IDs. Undo restores the previous source. The CLI prints the revised recipe.

```sh
forgecad fea examples/structural/shell_plate_study.fg --split-edge 24 3 > examples/structural/refined_plate.fg
python3 research/fea/shell_split_parity.py --ccx /path/to/ccx
python3 research/fea/shell_split_precision.py --compare-wasi
python3 research/fea/shell_patch.py --ccx /path/to/ccx --study examples/structural/refined_plate.fg
python3 research/fea/assembly_mesh_scale.py --occurrences 50000 --split-edge 24 3 --compare-wasi
cargo run --release -p forge-fea-lang --example split_latency -- examples/structural/shell_plate_study.fg 24 3 32
```

The `edge_edits` list records the operation, prior revision, element and local edge. Existing `edge_swaps` records replay first. A saved split can address a child produced by an earlier edit. The kernel checks both incident cells, CAD rim membership and the four children’s winding, size and quality. It also checks that the midpoint survives placement on the physical sheet and conversion to the solver’s decimal coordinate fields. A rounded midpoint that would coincide with an endpoint or move appreciably off the bisected segment is refused. A CAD change that invalidates the revision refuses replay. A protected boundary or folded patch cannot be split with this operation. The precision regression follows repeated bisections on a 0.5 mm native sheet and checks the actual S3 fields after each accepted edit. With zero minimum quality, 30 refinements passed. The 31st failed the solver-coordinate midpoint check and left the previous deck intact.

On the native plate the first accepted split in the pull fixture increased the mesh from 174 nodes and 271 S3s to 175 nodes and 273 S3s. The imported STEP plate grew from 193 nodes and 307 S3s to 194 nodes and 309 S3s. Under a 100 N bore pull, CalculiX gave load-weighted displacements of 0.000102858973 → 0.000102864184 mm on the authored sheet and 0.000066596185 → 0.000066597262 mm on the import. A separate membrane patch prescribes tension or shear only on the planar boundaries and solves the in-plane motion of interior nodes, including the new midpoint. On both split plates displacement components agreed with the affine solution within 5.0 × 10⁻⁹ mm. All 546 or 618 integration points agreed within 7.7 × 10⁻⁷ MPa. Total strain energies for the authored plate were 392.6785 N mm in tension and 151.0302 N mm in shear, consistent with the analytical energy of the exported material and mesh.

On the 50,000-placement fixture, splitting edge 3 of element 24 on one of two shared definitions added 25,000 instanced nodes and 50,000 instanced triangles. The revised mesh represented 20,050,000 nodes and 33,700,000 S3s. The assembly signature changed from `fcdf68264b02cc32149e9ccbadc582ec` to `a81ab195d3af070459dd20f05439b328` on both native Linux and WASI. Restoring the original recipe recovered the original signature, and the cached assembly retained the other definition’s mesh. This measures assembly mesh revision. A coupled structural solve at this size remains open.

The release `split_latency` example measures selection and application on an already prepared mesh, followed by a fresh replay of the edited recipe through the editor’s preparation API. It verifies the revised mesh counts and signature on every run. On one pinned CPU, six interleaved groups of eight edits per fixture yielded the following wall times. Rendering and physical solution are outside these timers.

| Mesh | First split preview p50 / p95, ms | Build edited source p95, ms | Full edited mesh replay p50 / p95, ms |
| --- | ---: | ---: | ---: |
| Authored plate, 271 triangles | 0.016 / 0.044 | 0.014 | 0.55 / 0.65 |
| Imported plate, 307 triangles | 0.015 / 0.024 | 0.017 | 0.44 / 0.57 |
| Dense plate, 58,997 triangles | 2.00 / 7.42 | 0.85 | 34.87 / 69.07 |

To reproduce the dense plate, copy the authored plate and study into a fresh directory. Set its width, height and bore radius to 360, 260 and 7 mm. Set the study’s global size to 2.4 mm and minimum quality to 0.10. Use the same 100 N bore pull described above and run the example on element 37735, edge 2. The first selection builds a packed index of the triangles meeting each node. Subsequent selections reuse it. On the dense plate, 47/48 first selections and all 48 subsequent selections fell below 16 ms. Full replay, which includes CAD and remeshing, exceeded 16 ms on all 48 dense edits. No cgroup throttling was observed in the retained timing run.

The prior release and the optimized CLI also ran 48 alternating pairs for each of five controls on one CPU, with both executables staged in the same directory. Median replay of two legacy swaps on the dense mesh fell from 39.86 to 36.99 ms. Authoring a legacy swap fell from 77.66 to 70.94 ms. Both revisions emitted the same recipes and signatures for these operations. For unchanged small, dense and 50,000-placement mesh signatures, paired wall-time differences were −0.05, −0.03 and −0.57 ms. All three 95% bootstrap intervals included zero. A previous comparison of executables in different directories had suggested a 0.16 ms cost on the small fixture. The matched-directory confirmation did not reproduce it.

### Apply an edge edit to an open mesh

The shell editor now applies swaps and splits directly to the prepared planar mesh. Both operations stage the changed cells, run the same ordered geometry and quality checks as a fresh build, and check that the source and CAD dependencies are current. A successful edit publishes the new source, mesh and report together. A rejected edit leaves the previous mesh and source usable. Saved recipes, reopening and export continue to reconstruct the revised mesh from CAD.

```sh
cargo run --release -p forge-fea-lang --example split_latency -- examples/structural/shell_plate_study.fg 24 3 48 --live
python3 research/fea/assembly_seam_verify.py --ccx /path/to/ccx --interface-edit-only
```

The live benchmark times the first edge selection and the subsequent application through the same kernel API used by the editor. It checks the resulting source, report, quality data and signature against a fresh reconstruction after timing. A separate second edit checks that the revised mesh remains editable. A Linux release comparison on one pinned CPU took 432 measurements in randomized blocks across the old replay path, the current replay path and current live edits. There were 48 samples per fixture and mode and no cgroup throttling. The times below exclude the viewport and structural solve.

| Planar shell | First pick p95, ms | Apply to open mesh p50 / p95, ms | Cold reconstruction of the same edit p50 / p95, ms |
| --- | ---: | ---: | ---: |
| Native plate, 271 S3 | 0.022 | 0.038 / 0.113 | 0.585 / 0.900 |
| Imported STEP plate, 307 S3 | 0.021 | 0.054 / 0.085 | 0.442 / 0.626 |
| Dense plate, 58,997 S3 | 3.209 | 2.097 / 2.813 | 33.903 / 53.837 |

All 48 dense pick-and-apply measurements finished within 16 ms. Their paired p95 was 6.083 ms. Linux and WASI tests compare full report bytes, individual quality bits, ordered worst-element diagnostics, chained edits, stale inputs and rejected transactions. A 12 × 6 mm plate tests acceptance at the precise relative-area limit of 1.9737298215558337 × 10⁻¹⁶ and rejection one floating-point step below it.

The coupled insert fixture splits an edge that touches the 44-node load-bearing seam. Independent deck readback found exactly two replaced and four new triangles. CalculiX measured a mean bore displacement of 0.000133840004 mm before refinement and 0.000133840384 mm afterward under 100 N. Force imbalance was below 4.2 × 10⁻¹⁴ N in both cases. Undo restored the original coupled deck byte for byte.

### Revise an assembly in the editor

Open `examples/structural/rack_assembly_mesh.fg` as a project document. The inspector draws the assigned S3 definitions at their solved occurrence frames. The inventory distinguishes unassigned physical occurrences, references and suppressed declarations. Select a triangle to inspect its occurrence path, definition-local element ID, source feature, quality and world-space centroid. **Open mesh study** opens the selected definition's sizing recipe. After a saved change, return to the assembly tab to inspect the revised placements.

Each open assembly reuses a definition only while its recipe, resolved CAD body and recorded inputs agree. Every revision solves the placements again. A changed or unresolved cut clears the affected scene and reports the binding, and a quality failure leaves the mesh available to inspect. Coupled seam and case certification still runs on export. Dependency records now include the authored child path as well as its resolved path. Older disk-cache records rebuild once so retargeting a linked part also invalidates its assemblies.

Use `forgecad fea MANIFEST.fg --mesh-signature` to compare a fresh native preparation with the current browser snapshot from `await window.forgecad.meshSignature()`. A preparing or refused browser tab returns null. The versioned fingerprint covers raw floating-point values for the local coordinates, qualities, materials, mesh controls and all rigid frame axes, together with integer connectivity, named sets, source patches and occurrence identities. Labels identify definitions independently of the project mount path. Signature calculation is opt-in and is separate from cache validity and solver acceptance.

Run `node interface/forge-render/web/tests/fea_assembly.cjs OUT` for the transformed nested case. Set `FEA_ASSEMBLY_SCALE=50000` for the repeat-placement fixture and `FEA_ASSEMBLY_DEFINITIONS=500` to vary the number of distinct definitions. The scale harness changes one project file through the browser storage backend while keeping the assembly editor active. Run `node research/fea/assembly_editor_stack.cjs OUT 50000` for the independent frontmost-pick and open-bore checks with coincident XY footprints.

On the rack, the manifest assigns four hinge occurrences. The editor reports 849 unassigned physical occurrences and seven references. Its four hinges represent 2,636 nodes and 4,172 S3 elements. The nested revision fixture separately checks a rotated parent, two placements of each sheet, actual frontmost triangle IDs, and loss and restoration of an authored cut.

A Linux comparison with the previous CLI used paired executions of `--assembly-mesh` with and without `--list`. The reports were byte-identical. Across ten randomized pairs on one pinned CPU, median paired process CPU time with listing changed by −1.8% on the rack and +1.1% on the 50,000-placement fixture. The rack difference changed sign on a second CPU. Concurrent compiles and CPU throttling limit these timings. On an unchanged manifest the editor still resolves placements and validates assignments, even when it reuses every local mesh.

The Linux and WASI release executables produced byte-identical assignment reports and mesh signatures on the nested fixture (`22a947d48cac945f51f745e807e611d9`), rack (`215353d8d913bd1661aa792e8b87339f`) and generated 50,000-placement fixture (`fcdf68264b02cc32149e9ccbadc582ec`). On the last fixture, the two local meshes represent 20,025,000 instanced nodes and 33,650,000 instanced S3 elements. `research/fea/shell_case_parity.py` separately compared eight decks and three refusals between those runtimes. Independently running the assembled and monolithic seam cases in CalculiX gave finest-mesh mean bore displacements of 0.000135424418 mm and 0.000135423169 mm. The case with a 0.01 mm seam gap was refused before export.

Browser timings below are single end-to-end runs on Linux x86-64, AMD EPYC 9V74, a four-CPU quota and 16 GiB memory limit, using Chromium 156 with SwiftShader at 1280×800 while builds were running. The 50,000-layer stack opened to assigned-geometry controls in 7.98 s. Switching to XY took another 2.44 s to finish the pickable image, with three indexing frames and three raster frames. Of 50,000 placements, 49,999 were culled and 271 triangles from the top plate were tested. The first visible cell was local S3 32 on `g0199.p0249`. Clicking the center of the common bore hit no cell. The browser and native preparation both returned `80f90bfbb298ba7c662f1b39671432f5`.

On the dispersed 50,000-placement, two-definition fixture in the single-threaded browser, open to the first pickable overview took 33.55 s. Moving one group took 31.37 s with zero remeshed definitions. Widening the shared plate took 22.78 s with one remesh and one reuse. That revision represents 21,825,000 nodes and 36,950,000 S3 elements. WebAssembly linear memory measured 92.6 MiB after open and 102.5 MiB after the edit. Framing one occurrence took 1.86 s, visited 16 placements and tested 487 elements. The pointer hit the native-deck triangle predicted for that occurrence.

The moved overview required 317,238 triangle projections using adaptive spatial subdivision, compared with 13,698,119 using consecutive 64-element blocks on the same fixture. The latter run took 160.63 s for the placement edit. Both implementations matched the native mesh signatures through all three revisions. Full-assembly redraw still costs tens of seconds under these conditions. These counts describe instanced local meshes. Global solver matrix assembly and solution have separate scale gates.

The threaded browser also completed the fixture with 500 distinct definitions and 50,000 placements. Open took 42.60 s. The group move took 37.17 s and reused all 500 local meshes. Widening the shared plate took 23.67 s and rebuilt one definition, updating 100 placements. Framing took 2.00 s and visited 15 placements. WebAssembly linear memory measured 177.9 MiB after open and 204.9 MiB after editing. The original, moved and widened geometry signatures matched on Linux, WASI and Chromium. The widened assembly represents 10,545,300 nodes and 16,930,400 S3 elements. Browser memory figures exclude the JavaScript heap, browser processes and GPU allocations. Native Windows and macOS runs, a representative customer assembly, and a licensed ANSA comparison remain open.

## Interactive numerical updates

Use a load sweep to change the magnitude of an authored solid study's load. The native solver prepares the mesh, material, and restraints once, then computes equilibrium, stress, and reactions for each load. Fields and checks are produced at each step. Negative factors reverse a total force. Pressure factors must be positive.

```sh
forgecad fea examples/machined/bracket_fea.fg --load-scales 1,0.5,1.5 --timings
cargo run --release -p forge-fea --example solve_latency
python3 research/fea/solve_latency.py --runs 20
```

The target is p95 below 16 ms for an interactive mathematical update. The CLI writes deterministic field reports to stdout and optional phase durations in milliseconds to stderr. The load-solve time includes load integration, sparse substitution, reactions, equilibrium checks and element stress recovery. CAD evaluation and meshing, stiffness preparation, and CAD cross-checks/probe sampling/reporting each have their own timer. A change in mesh, material, load facets or restraints requires a new prepared model. The 50,000-placement shell-preparation benchmark measures a different workflow.

For assembly placement, run `cargo run --release -p forge-lang --example assembly_placement -- MAIN.fg ALTERNATE.fg 32`. The alternate changes one authored ground pose. The benchmark compares solved placements with an independent solve outside the timed region. On the real rack, moving the grounded base changed all 860 placement frames. Anchor checks plus the placement solve took 5.64 ms at p50 and 7.67 ms at p95. Full document evaluation took 57.00 ms at p95. In the dispersed fixture with 500 definitions, moving a group changed 200 out of 50,000 placements. Anchor checks plus the solve took 82.46 ms at p50 and 99.89 ms at p95. Full document evaluation took 353.86 ms at p95. The prior p95 for the same mathematical update was 170.50 ms. The separate unchanged-cache p95 was 0.095 ms after skipping a nested anchor pass with no active endpoints. These are Linux release measurements with 32 actual edits per fixture.

On the two-definition 50,000-placement fixture, 256 alternating edits moved 500 placements apiece. Anchor checks plus actual placement solve measured 6.42 ms at p50 and 9.35 ms at p95. Four edits exceeded 16 ms, with a maximum of 138.8 ms. The full document p95 was 73.16 ms. The pre-change p95 for the same combined mathematical phase was 9.54 ms.

The in-process Tet10 fixture applied four distinct force vectors, recording 40 samples per phase. The process was a Linux x86-64 release build on the EPYC host identified above, with no cgroup throttling during the run. For 162 elements and 882 free degrees of freedom, a cold full solve took 11.45 ms at p95 and a retained load solve took 0.324 ms. For 384 elements and 1,944 free degrees of freedom, cold full solve p95 was 96.22 ms and retained p95 was 11.09 ms. All 34,592 values compared from the 16 archived pre-change fields matched bit for bit across the two solve paths.

On authored studies, the command above ran four loads per process after one warm-up process. The table uses 20 preparations and 80 complete load updates per study, pinned to one CPU with zero cgroup-throttled periods. Other processes consumed an average of 0.019 cores during the 13.75-second measurement.

| Authored study | Tet10 elements | Nodes | New stiffness preparation p95 | Load update p50 | Load update p95 |
| --- | ---: | ---: | ---: | ---: | ---: |
| Machined bracket, force | 1,146 | 2,115 | 203.62 ms | 3.65 ms | 4.77 ms |
| Machined bracket, bore pressure | 1,146 | 2,115 | 231.75 ms | 3.85 ms | 4.92 ms |
| VM25 cylinder, tied pressure | 1,296 | 2,405 | 205.61 ms | 3.30 ms | 4.26 ms |

The cold path also checks that every returned field is finite. In a separate paired run alternating the old and new cold kernels, the 162-element p95 was 14.08 ms before and 16.97 ms after. The 384-element p95 was 109.65 ms before and 107.47 ms after. The paired run and independent run place the 162-element cold case on either side of the target. The new path retains the factor through recovery and initializes shared load weights. The archived CLI and isolated kernel benchmark also differ in the transitive forge-num `real` feature. Their numerical outputs matched. The paired timings do not isolate feature-codegen differences, individual bookkeeping costs or the finite-field checks. The authored-study table uses the release CLI throughout. Load-only replay meets the measured targets on these studies. A fresh factorization at bracket scale remains over budget. The 12 native and WASI study reports and VTK fields (four studies at three load levels) matched the archived cold outputs byte for byte.

A second native run split cold bracket preparation into phases with 20 alternating production and instrumented runs per study on one pinned CPU. Median numerical Cholesky factorization took **127.85 ms for force and 134.49 ms for pressure**. Integrating the Tet10 stiffness contributions took 33.71 and 34.74 ms, and constructing the symbolic factor pattern took 13.46 and 14.14 ms. Numerical factorization accounted for about 72% of preparation. The instrumented build reproduced the production VTK fields and reports for all four loads. Production preparation p95 in these runs was 187.64 and 220.81 ms. Other processes averaged 0.019 cores and the cgroup recorded zero throttled periods.

A separate matched test ran the production force study 20 times per CPU allocation with the default thread setting. With one CPU, median preparation was 180.79 ms and p95 was 282.59 ms. With four CPUs, median was 214.60 ms and p95 was 300.52 ms. An untimed trace counted four thread creations during the four-CPU preparation. Reports and fields agreed byte for byte. These results cover this mesh and host. The timings do not attribute the difference to a specific thread or memory cost.

### Fresh structural solve and retained load latency

The Tet10 kernel reuses the fixed quadrature derivatives and per-element Jacobian cofactors during stiffness integration. The direct solver stores only the lower triangle of each update and evaluates adjacent independent factor rows together, retaining the original dot-product reduction order and pivot tests. An independent force-bracket integration benchmark measured a median of 31.92 ms before and 5.36 ms after on one CPU. The production figures below include assembly, symbolic and numerical factorization, one load solve, reactions and stress recovery. Repeated load changes reuse the stiffness factor and recompute the requested fields. CAD evaluation, meshing and report formatting are timed separately.

The paired Linux x86-64 release runs used the production CLI at baseline `e7f6f047b` and the revised kernels. The test changed load magnitude four times per process and alternated baseline and revised processes across one- and four-CPU affinity masks. There were 32 preparations and 96 retained updates per study, revision and affinity, with zero cgroup throttling and an average of 0.061 cores in unrelated use. Times below are milliseconds on one CPU. The p95 figures include the observed tails.

| Study | Tet10 elements | Cold p50 before → after | Cold p95 before → after | Retained p50 after | Retained p95 after | Retained updates below 16 ms |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Machined bracket, total force | 1,146 | 186.05 → 92.09 | 358.67 → 105.66 | 3.04 | 3.92 | 96/96 |
| Machined bracket, bore pressure | 1,146 | 186.16 → 89.88 | 481.46 → 334.60 | 3.11 | 3.84 | 96/96 |
| VM25 cylinder, tied pressure | 1,296 | 177.89 → 86.63 | 223.97 → 115.69 | 2.82 | 8.16 | 92/96 |
| Pressure cylinder | 288 | 30.90 → 16.63 | 79.86 → 70.60 | 0.49 | 1.65 | 96/96 |

Across both CPU affinities, 762 of 768 retained updates finished below 16 ms. Cold solves met the target in 9 of 64 small-cylinder runs and 0 of 192 larger runs. Four CPUs produced higher cold medians on this host. For example, the force bracket took 105.53 ms at p50 and 205.82 ms at p95 with four CPUs. Frequency of long tails varied even in the baseline, including in algorithmically unchanged phases. The measured p95 for retained updates rose from 3.67 to 8.16 ms on the single-CPU VM25 run. The substitution and recovery algorithms were unchanged. These measurements establish the p95 target on these retained fixtures and leave cold, heterogeneous and larger models open.

Both the complete production VTK fields and the single-load and four-load reports for all four fixtures matched their frozen baseline byte for byte on native Linux at one and four threads and on WASI. A separate review compared 20,000 regular, curved and near-singular Tet10 geometry cases against frozen code. It also compared 164 matrices, including rejected pivots, across both solver versions on Linux and WASI. Geometry decisions, numerical factors and solutions matched bit for bit on those cases. The shared factorization also runs in nonlinear thermoforming. Two independent forming runs reproduced all reported fields and iteration counts. Over 24 paired end-to-end trials the female cup median was 45.60 → 44.86 ms and the bending box was 95.27 → 91.57 ms. Their tail times varied widely (cup p95 89 → 133 ms). Tiny synthetic factors have a measurable packing overhead (32-node chain approximately 4.7 → 6.8 μs). A separate scalar path for narrow panels had higher median wall times on both real forming fixtures and was omitted.

An exploratory ordering experiment on the same bracket reduced the number of stored factor entries from 2,178,141 to 1,383,513 using a deterministic minimum-degree ordering. Numeric factorization alone fell from 53.5 to 34.1 ms at the median of six trials. Constructing that ordering in the Python prototype cost 562 ms and changed the order of floating-point operations. It remains experimental. The material-edit path below reuses the symbolic plan on a fixed mesh and restraint mask.

### Revising an elastic material

```sh
forgecad fea examples/machined/bracket_fea.fg --materials 210000:0.3,70000:0.3,70000:0.23,210000:0.3 --timings
python3 research/fea/material_edits.py --compare-wasi --runs 24
```

Each entry supplies Young’s modulus in MPa and Poisson’s ratio. The first entry prepares the model. Subsequent entries reuse the mesh, restraints, geometric validity checks, ordering and symbolic sparsity pattern. An edit assembles new elastic coefficients and computes a new numerical factor, including the coupling correction for tied coordinates. The previous usable model survives a rejected edit. The ordinary cold and load-only entry points release the symbolic working data as before.

The paired native production comparison used the same four Tet10 studies as the load benchmark, on one- and four-CPU affinity masks. Each study exercised a change in modulus, a change in Poisson’s ratio and a return to the original material, 24 times apiece. Each edit was compared with an independently prepared model at the same material and mesh. Math includes numerical preparation, solution, reactions and stress recovery. CAD meshing, probe reporting and rendering are outside the timer. There were 960 CLI invocations, 0.104 average competing cores and no cgroup-throttled intervals.

| Study | One CPU fresh p50 / p95, ms | One CPU edited p50 / p95, ms | Four CPUs edited p50 / p95, ms | Edits below 16 ms across both configurations |
| --- | ---: | ---: | ---: | ---: |
| Force bracket | 86.21 / 157.84 | 72.72 / 94.33 | 63.60 / 86.71 | 0/144 |
| Pressure bracket | 85.78 / 110.11 | 69.31 / 106.85 | 65.69 / 93.57 | 0/144 |
| VM25 tied cylinder | 89.04 / 249.39 | 65.49 / 104.12 | 61.08 / 94.94 | 0/144 |
| Small pressure cylinder | 16.38 / 20.52 | 10.14 / 11.68 | 10.42 / 13.91 | 142/144 |

On one CPU, numerical preparation accounted for 68.93 ms of the force-bracket median edit, followed by 3.75 ms for the load solution and field recovery. The process peak RSS (median of the high-water marks) was 76.68 MiB for the material sweep and 49.58 MiB for the ordinary load study. At four CPUs these measured 88.21 and 56.31 MiB. The material path retains symbolic information and holds the old and proposed factors until the new material passes its checks.

An independent 36-cell shared-node fixture covered straight and curved elements, full and partial restraints and a tied group. Across 144 proposals and 576 force or pressure solves, all fields after successful edits, reversals, repeats and rejections matched frozen cold reconstruction on native Linux and WASI. Three additional all-fixed cases rejected overflowed material constants, overflowed stiffness coefficients in constrained rows and an underflowed shear modulus. The production fixtures also check the linear-elastic prediction that displacements scale inversely with modulus and stresses remain constant under the same load and Poisson’s ratio.

In the ordinary four-CPU cold pressure-bracket control, the initial 24 pairs showed a 2.13% increase in paired median wall time. In a separate 64-pair confirmation the change was +1.30% (95% paired bootstrap interval −1.52% to +4.31%). Process CPU time in stiffness preparation changed by +0.28% (−1.93% to +3.05%). This second run did not resolve a slowdown. Cold wall p95 in that run was 203.2 ms before and 131.5 ms after. It remains possible for an individual cold solve to exceed either median by a wide margin.

The shared numerical kernel was also checked against the nonlinear thermoforming cup and box fixtures. Native Linux and WASI preserved all fields and their 159 and 379 Newton iterations respectively. Six simultaneous factorizations matched the compact solver and remained usable after their input matrices and the shared plan were dropped. In 16 quiet, alternating process pairs, within-process median solve times were 22.79 → 22.17 ms for the cup and 71.07 → 72.91 ms for the box. The paired median changes were −0.75% and +0.74%; their bootstrap intervals included zero. Box p95 increased from 82.9 to 97.6 ms in this sample.

An exploratory kernel changed only Young’s modulus in a homogeneous model at constant Poisson’s ratio, load and homogeneous restraints. It scaled displacement from one solved reference, then integrated the new material’s element forces, checked equilibrium and recomputed centroid stresses. Across three modulus edits on each of the four studies, all 120 samples finished under 16 ms on one CPU. The highest time observed was 1.85 ms. This excludes the initial solve, optional nodal recovery, CAD, reporting and display. A separate freshly assembled stiffness matrix checked each predicted solution, and the force check detected a deliberately perturbed free displacement on all twelve cases. The largest differences from fresh reconstruction were 4.79 × 10⁻¹⁴ mm for displacement and 2.91 × 10⁻¹¹ MPa for recovered nodal stress. The experiment changes floating-point results and has yet to establish bounds on poorly conditioned models. The production material command uses the bit-preserving factorization measured above.

An independent Linux/WASI experiment also tested exact power-of-four changes in modulus. In a straight Tet10 with edge scales of about 10⁶ mm, Poisson’s ratio 0.29 and Young’s modulus 2⁻⁹⁷⁸ MPa, both cold solves succeeded. The Lamé coefficients and every stored stiffness entry could be multiplied by four and divided back exactly. One rescaled entry still differed from fresh assembly by one binary digit, changing the solved displacement. A quadrature intermediate had underflowed before multiplication by the integration weight. Checking the final matrix entries alone therefore cannot certify that shortcut.

### Revising grounded placements

When an assembly has independent grounded roots, a pose change can update just the affected root and its flattened occurrences. The solver composes the new root with the original local frames, using the same operations as a fresh solve on every edit. This avoids accumulating rotation error across successive revisions. Changes to the part inventory, child assembly or joint topology go through the full placement planner. The FE editor retains the placed solver and definition meshes within the open assembly. Each dependency, including an authored file name that resolves through a link, is checked before publishing a revision.

The benchmark generator below creates 50,000 placed sheets in a temporary project. Each measured edit moves the first group by 55 mm or returns it to its original position. The native example compares each solved occurrence with a fresh solve component by component after the timer stops. The WASI run repeats those checks and compares the two full-inventory fingerprints with native execution.

For 500 definitions, Linux and WASI produced `56902f888dccb09f1740d691e9a4b2fb` before the edit and `b5bb6ff1bea7d78a94bce6cfb93fda56` after it. Exactly 200 of the 50,000 occurrence frames changed. A separate frozen pre-change native executable verified occurrence names, definition and body bindings, reference flags, and all 12 scalar frame components on alternating edits, repeated unchanged inputs and a simultaneous child-source change.

The paired native release comparison used an alternating order for two timing blocks per fixture. Each execution exercised fresh, unchanged and edited inputs. The table gives p95 wall times for real edits. The math includes anchor checks. The document includes parsing, loading, checking placement reuse and constructing the output.

| Fixture | Occurrences moved | Math before | Math after | Edits under 16 ms after | Document before | Document after |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| 50,000 placements, 500 definitions | 200 | 105.981 ms | 0.942 ms | 63/64 | 336.14 ms | 270.46 ms |
| 50,000 placements, two definitions | 500 | 8.086 ms | 0.164 ms | 96/96 | 61.19 ms | 60.52 ms |
| Jointed rack, full placement solve | 860 | 7.814 ms | 7.303 ms | 93/96 | 54.77 ms | 56.42 ms |

At 500 definitions, the mathematical median fell from 78.959 to 0.685 ms. All 64 baseline edits exceeded 16 ms, and the longest revised edit took 20.157 ms. A cold placement solve still took 81.72 ms at p95. The rack exercised the full fallback and had a 182.71 ms outlier. The six timing blocks had 0.01–0.04 cores of other CPU use, with three throttled periods in total.

An unchanged call now checks the retained part and subassembly identities, scoped file bindings and root frame bits. This raised the 500-definition unchanged mathematical p95 from 0.148 ms to 0.851 ms. A simultaneous child or import edit needs those checks to prevent a stale placement from surviving under an unchanged file name.

An overlap regression uses two pairs of linked parametric components whose footprints overlap by 49 mm². Heights of 2 mm and 5 mm give 98 mm³ and 245 mm³. Previously the second pair inherited the first volume from a process-wide cache. The fixture checks both volumes in the same assembly. Linked components without a verified solid identity now use an exact intersection when the local checker needs the volume. [Regression fixture](../../interface/forge-lang/tests/assemblies.rs)

```sh
cargo build --release -p forge-lang --example assembly_placement
cargo build --release --target wasm32-wasip1 -p forge-lang --example assembly_placement
python3 research/fea/assembly_mesh_scale.py --definitions 500 --runs 32 \
    --placement-benchmark target/release/examples/assembly_placement --compare-wasi
```

In single-threaded Chromium on the shared Linux SwiftShader host, the 500-definition, 50,000-occurrence fixture opened to a pickable overview in 30.831 s. Moving a group in the overview took 23.752 s and reused all 500 meshes. Widening one part took 35.974 s and rebuilt its one mesh. Framing a named occurrence took 2.250 s. A second placement edit followed the framed occurrence to its new position and produced a pickable image in 4.400 s, visiting 15 occurrences. An exposed element on the moved sheet and a frontmost element on a different, overlapping sheet were both identified from independent native decks. Linear memory was 180.5 MiB after open and 244.6 MiB after editing. These are individual editor measurements, including preparation, indexing and presentation on a shared machine. The overview projected 1,028,254 elements on the first group move.
