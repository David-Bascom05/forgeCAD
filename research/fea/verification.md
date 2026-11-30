# FEA verification

forge-fea's Tet10 solver is checked against analytic solutions and published benchmarks. Outside
solvers, run as separate processes, solve the same discrete problems for comparison. The
CalculiX and Code_Aster installs are verification only: no ForgeCAD crate links or depends on
them.

```sh
cargo run --release -p forge-fea-verify -- --out OUT        # every case; nonzero exit on a failed check
python3 research/fea/verify_external.py OUT --ccx ccx --aster-image simvia/code_aster:17.4.22
cargo test --release -p forge-fea-verify                     # every case on its quick mesh
```

The `fea verify` workflow (`.github/workflows/fea-verify.yml`) runs nightly and on changes to the
FEA crates. It covers three things:

- every case at the reporting meshes below;
- byte identity of all outputs across native, wasm32-wasip1 and FORGECAD_THREADS=1;
- both outside solvers, plus the `forgecad fea` CLI's own CalculiX and WASI parity scripts.

Case definitions, targets, tolerances and the source of every target are in
`verify/forge-fea-verify/src/cases.rs`.

## Tools

| Tool | Version | Installed in CI as | Notes |
| --- | --- | --- | --- |
| CalculiX ccx | 2.21 (Ubuntu 24.04 `calculix-ccx`) | apt package | C3D10 uses the same four-point stiffness rule as forge-fea. Its `.dat` prints 7 significant digits, which bounds every comparison near 1e-7. |
| Code_Aster | 17.4.22 (Simvia container `simvia/code_aster:17.4.22`) | `docker pull`; no Ubuntu package exists | TETRA10 uses a different stiffness rule. Results print with 16 digits. MUMPS runs with iterative refinement and its accuracy refusal off; the comparison judges the answer. |

Both tools installed and ran in this environment and in the workflow. None needed to be dropped.

## Analytic and published checks

Measured at the reporting meshes on the branch head (cells are Tet10):

| Case | Cells | Quantity | Value | Target | Error | Tolerance |
| --- | ---: | --- | ---: | ---: | ---: | ---: |
| Patch, linear, all boundary held, distorted cells | 162 | max \|u − u_exact\| / max \|u_exact\| | 1.4e-15 | 0 | 1.4e-15 | 1e-11 |
| Patch, linear, traction on five faces | 162 | same | 1.5e-14 | 0 | 1.5e-14 | 1e-10 |
| Patch, quadratic with body force | 162 | same | 1.3e-15 | 0 | 1.3e-15 | 1e-10 |
| Manufactured u = c sin kx sin ky sin kz, curved cells, n = 3, 6, 9, 12 | 10,368 | observed L2 order, finest pair | 3.064 | 3 | 2.1% | 8.3% |
| (same) | | observed energy order, finest pair | 1.934 | 2 | 3.3% | 12% |
| Lamé, ν = 0.3, plane strain | 288 | u_r(a) | 9.53283e-3 | 9.53333e-3 | 5.3e-5 | 2e-4 |
| (same) | | σθθ(a), MPa | 166.742 | 166.667 | 4.6e-4 | 2e-3 |
| Kirsch, plane strain, exact far-field traction | 1,536 | σxx at (0, a), MPa | 299.77 | 300 | 7.7e-4 | 2% |
| (same) | | σyy at (a, 0), MPa | −98.18 | −100 | 1.8% | 4% |
| NAFEMS LE1 | 10,368 | σyy(D), MPa | 92.21 | 92.7 | 0.53% | 1% |
| NAFEMS LE10 | 18,432 | σyy(D), MPa | −5.307 | −5.38 | 1.4% | 2% |
| NAFEMS LE11 | 34,560 | σzz(A), MPa | −104.05 | −105 | 0.91% | 2% |
| MacNeal–Harder straight beam, extension | 2,304 | tip deflection | 2.9965e-5 | 3.0e-5 | 0.12% | 1% |
| (same), in-plane shear | 2,304 | tip deflection | 0.10775 | 0.1081 | 0.32% | 1% |
| (same), out-of-plane shear | 2,304 | tip deflection | 0.43019 | 0.4321 | 0.44% | 1% |
| (same), twist | 2,304 | tip rotation, rad | 0.033602 | 0.034106 | 1.5% | 2% |
| MacNeal–Harder curved beam, in-plane | 9,216 | tip deflection | 0.088489 | 0.08734 | 1.3% | 2% |
| (same), out-of-plane | 9,216 | tip deflection | 0.49702 | 0.5022 | 1.0% | 2% |
| MacNeal–Harder twisted beam, load along root width (y) | 3,456 | tip deflection | 1.7528e-3 | 1.754e-3 | 0.07% | 1% |
| (same), load along z | 3,456 | tip deflection | 5.4189e-3 | 5.424e-3 | 0.09% | 1% |
| MacNeal–Harder thick cylinder, ν = 0.49 | 288 | u_r(a) | 5.0334e-3 | 5.0399e-3 | 0.13% | 0.5% |
| (same), ν = 0.499 | 288 | u_r(a) | 5.0447e-3 | 5.0602e-3 | 0.31% | 0.5% |
| (same), ν = 0.4999 | 288 | u_r(a) | 5.0421e-3 | 5.0623e-3 | 0.40% | 0.5% |

Manufactured-solution errors (relative):

| n | L2 | Energy |
| ---: | ---: | ---: |
| 3 | 1.68e-2 | 8.00e-2 |
| 6 | 2.11e-3 | 2.27e-2 |
| 9 | 6.08e-4 | 1.05e-2 |
| 12 | 2.52e-4 | 6.03e-3 |

Each NAFEMS value approaches its target as the mesh is refined:

| Case | Coarse | Middle | Fine |
| --- | ---: | ---: | ---: |
| LE1 | 4.2% | 1.3% | 0.5% |
| LE10 | 3.4% | 2.0% | 1.4% |
| LE11 | 5.6% | 2.0% | 0.9% |

Each target's provenance:

| Source | Targets |
| --- | --- |
| NAFEMS R0015 (1990), restated in the Abaqus Benchmarks Guide, Ansys VM-LE1, COMSOL thick_plate and the Cast3M test base | LE1 92.7, LE10 −5.38, LE11 −105 MPa |
| MacNeal & Harder, *Finite Elements in Analysis and Design* 1 (1985) 3–20 | all MacNeal–Harder beam and cylinder values |
| Timoshenko & Goodier | Lamé, Kirsch, Saint-Venant torsion |

Three target choices, with reasons:

- **Twisted beam direction.** Sources disagree on which load is "in-plane". The values pair as
  OptiStruct pairs them: UY 1.754e-3, UZ 5.424e-3.
- **Straight-beam twist.** It is checked against Saint-Venant torsion (0.03406). MacNeal &
  Harder list 0.03208.
- **Curved beam, in plane.** The 3D solid converges to 0.0885, which is Roark's beam value.
  MacNeal & Harder list 0.08734, which ENERCALC notes is below Roark.

## The same discrete problems in CalculiX and Code_Aster

Each case is written as a CalculiX deck and a Code_Aster study with identical content:

- the same nodes and cells;
- the same prescribed displacement values;
- our consistent nodal loads;
- the same nodal temperatures (or, for LE11, the same temperature formula).

The table gives relative L2 differences from forge-fea over:

- every nodal displacement component (u);
- every held component's reaction (RF);
- every C3D10 integration-point stress (σ).

The meshes are the reporting meshes.

| Case | Nodes | Cells | ccx u | ccx RF | ccx σ | Code_Aster u | Code_Aster RF |
| --- | ---: | --- | ---: | ---: | ---: | ---: | ---: |
| patch_linear_dirichlet | 343 | straight | 1.3e-07 | 5.2e-08 | 1.2e-07 | 6.2e-16 | 5.2e-15 |
| patch_linear_traction | 343 | straight | 1.7e-07 | 1.4e-07 | 1.3e-14 | 8.1e-15 | 8.8e-15 |
| patch_quadratic | 343 | straight | 1.4e-07 | 2.1e-07 | 1.3e-07 | 5.3e-16 | 2.5e-15 |
| mms_convergence | 15,625 | curved | 7.6e-08 | 6.3e-08 | 1.5e-07 | 3.5e-06 | 5.7e-05 |
| lame_nu0.3 | 663 | curved | 5.3e-08 | 1.2e-07 | 1.5e-07 | 1.6e-05 | 3.0e-04 |
| kirsch | 3,267 | curved | 1.7e-07 | 1.3e-07 | 1.9e-07 | 3.1e-06 | 9.3e-05 |
| nafems_le1 | 17,885 | curved | 8.0e-08 | 9.8e-08 | 1.3e-07 | 4.6e-07 | 1.6e-04 |
| nafems_le10 | 27,489 | curved | 1.8e-07 | 1.5e-07 | 1.3e-07 | 1.3e-05 | 3.5e-04 |
| nafems_le11 | 50,325 | curved | 7.2e-08 | 8.9e-08 | 1.8e-07 | 6.4e-07 | 1.8e-04 |
| mh_straight_extension | 4,365 | straight | 1.3e-07 | 8.8e-08 | 2.1e-08 | 3.9e-10 | 1.3e-11 |
| mh_straight_in_plane_shear | 4,365 | straight | 1.4e-07 | 1.0e-07 | 7.8e-08 | 5.2e-09 | 4.3e-09 |
| mh_straight_out_of_plane_shear | 4,365 | straight | 1.1e-07 | 7.3e-08 | 1.8e-07 | 2.9e-09 | 3.5e-09 |
| mh_straight_twist | 4,365 | straight | 1.5e-07 | 1.7e-07 | 1.8e-07 | 1.4e-08 | 1.0e-09 |
| mh_curved_in_plane | 15,633 | curved | 6.4e-08 | 2.1e-07 | 1.2e-07 | 7.6e-07 | 3.8e-04 |
| mh_curved_out_of_plane | 15,633 | curved | 9.2e-08 | 1.2e-07 | 1.0e-07 | 5.4e-07 | 2.6e-04 |
| mh_twisted_y | 6,305 | curved | 1.9e-07 | 1.8e-07 | 1.6e-07 | 2.3e-06 | 2.9e-04 |
| mh_twisted_z | 6,305 | curved | 9.7e-08 | 8.9e-08 | 9.8e-08 | 1.2e-06 | 9.1e-04 |
| lame_nu0.499_straight | 1,287 | straight | 1.2e-07 | 1.2e-07 | 1.5e-07 | 1.3e-12 | 3.4e-12 |
| lame_nu0.4999_straight | 1,287 | straight | 1.2e-07 | 1.0e-07 | 1.4e-07 | 3.0e-11 | 2.7e-11 |
| mh_thick_cylinder_nu0.49 | 663 | curved | 1.2e-07 | 1.1e-07 | 1.2e-07 | not compared | not compared |
| mh_thick_cylinder_nu0.499 | 663 | curved | 1.2e-07 | 1.1e-07 | 1.3e-07 | not compared | not compared |
| mh_thick_cylinder_nu0.4999 | 663 | curved | 1.1e-07 | 1.1e-07 | 1.5e-07 | not compared | not compared |

Tolerances (`research/fea/verify_external.py`):

| Solver and cells | Displacement | Reaction | Stress |
| --- | ---: | ---: | ---: |
| CalculiX, all cells | 1e-5 | 1e-4 | 1e-5 |
| Code_Aster, straight-sided cells | 1e-7 | 1e-7 | — |
| Code_Aster, curved cells | 2e-3 | 2e-2 | — |

Reading the comparison:

- **CalculiX** agrees everywhere at its print precision, about 1e-7.
- **Code_Aster on straight-sided cells** agrees to round-off, 1e-16 to 1.4e-8. The larger end is
  the 60:1 thin beams, where conditioning amplifies round-off. On straight cells every stiffness
  rule of degree two or more is exact, so the two discrete problems are identical. This holds even
  at ν = 0.4999.
- **Code_Aster on curved cells** differs by its own quadrature. The difference shrinks under
  refinement: on LE1 it falls from 1.6e-5 on the quick mesh to 4.6e-7 at the reporting mesh.
- **Curved cells at ν ≥ 0.49** are not compared, because the two rules lock differently there.
  forge-fea stays within 0.4% of Lamé on those cases.
- **Reactions** concentrate quadrature differences at clamped edges, hence the looser curved
  tolerance.

## The `forgecad fea` CLI's own decks

On this branch head, with CalculiX 2.21 and native vs WASI builds, every script passed:

- `research/fea/solid_ccx.py` covers the bracket, the bracket under pressure, the pressure
  cylinder, VM25, and the imported and authored caps. With matched integration CalculiX agrees
  to 1e-7. With CalculiX's own pressure rule it agrees to 1e-4, as before the merge. Native and
  WASI decks and fields are identical.
- `research/fea/general_solid_parity.py` covers the housing at 5 and 3.5 mm (authored and STEP),
  the collar, the chamfered bracket and the pocket. Mesh signatures, decks and fields are
  identical native vs WASI. CalculiX agrees, and its reactions balance the 1,000 N loads.
- `research/fea/shell_patch.py` is the membrane patch test. Maximum errors are 4.99e-9 mm in
  displacement and 7.7e-7 MPa in stress.

## Determinism

forge-fea-verify's report, decks and field files are byte-identical in two comparisons:

- **One thread vs N threads:** FORGECAD_THREADS=1 against the default, on the reporting meshes.
  The general solve's factorization is single-threaded, so thread count cannot change its
  order of operations.
- **Native x86-64 vs wasm32-wasip1 under Node:** on the quick meshes.

The wasm comparison stops at the quick meshes because two reporting meshes need larger direct
factors than a 32-bit heap allows:

| Case | Factor panel | wasm32 |
| --- | ---: | --- |
| LE10 | 1.15 GB | allocation refused |
| LE11 | 2.80 GB | past wasm32's address space |

In both cases the solve reports an allocation refusal with the panel size. It does not pass for
a singular matrix. Phase 2's iterative solver is to lift this.

The workflow checks both comparisons every run.

## What verification found open

- **Near incompressibility.** At ν ≥ 0.49 the fully integrated Tet10's stresses oscillate at the
  boundary; displacements stay accurate. A mixed u–p or B-bar element is needed. The
  MacNeal–Harder cylinder checks the displacement only, as MacNeal & Harder do.
- **Shells.** There is no native shell solver; S3 shells are verified only through CalculiX.
