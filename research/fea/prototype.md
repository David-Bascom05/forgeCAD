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

## Numerical scope

The native assembly uses small-strain, linear isotropic elasticity with ten-node isoparametric tetrahedra, four-point stiffness integration and the repository's sparse Cholesky factorization. The mesher accepts one positive, straight extrusion of a line-segment polygon with optional disjoint, perpendicular, plain through-holes. The fixed and loaded regions must be complete planar extrusion side faces. Bore midside nodes are projected onto the analytic cylinder. Curved element surfaces between those nodes approximate the CAD surface.

Each run checks positive Jacobian coefficients over each entire cell, loaded area against the selected CAD faces, integrated mesh volume against the evaluated part, free-equation residual, and force and moment equilibrium. A failed check returns an error. These checks do not estimate the discretization error in stress. Refined studies currently have a limit of 12,000 tetrahedra and rebuild and refactor from scratch.

For a folded sheet, set `domain` to the authored sheet name and use `--inspect` to resolve faces in the folded body. Shell elements, assemblies, contact, and general solid meshing are outside this prototype.

```sh
cargo test --locked -p forge-fea
cargo test --locked -p forge-cli --test fea
```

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
