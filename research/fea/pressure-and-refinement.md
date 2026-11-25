# Pressure loads, mesh sensitivity and curved pockets

The structural CLI solves curved six-node pressure facets with the same three-dimensional Tet10 elasticity kernel used by the bracket. Pressure is positive into the material and acts normal to the undeformed surface. The force scale for equilibrium checks is pressure times area, including for closed bores whose resultant is zero.

```sh
cargo run --locked -p forge-cli -- fea examples/structural/pressure_cylinder_study.fg --refine stress 4
cargo run --locked -p forge-cli -- fea examples/structural/filleted_pocket_study.fg --vtk pocket.vtk
cargo run --locked -p forge-cli -- fea examples/structural/bracket_pressure_study.fg --vtk bracket-pressure.vtk
```

## Studies and results

- For a full prismatic solid, specify `fixed`, `loaded`, and either `force_n` or `pressure_mpa`. Pressure supports named planar side faces and complete cylindrical through-hole walls. An area load into the bracket bore can produce stress with zero resultant force.
- `domain = "revolved_quarter"` accepts a single full revolution of a closed XZ meridian about world Z. Lines and circular arcs define the meridian, including a floor that reaches the axis. Cartesian displacement constraints implement symmetry on the cut planes. The named horizontal `fixed_z` face is free to expand radially. Every pressure, geometry and support in this domain must obey quarter symmetry. Reported loads, reactions, areas and volumes belong to the modeled quarter. Selecting the fillet for local sizing subdivides the meridian arc. The angular subdivisions use the global size by default. Set `circumferential_mm` to an independent outer-radius arc-length target to control the sector count.
- `--refine displacement|stress LEVELS` reruns a study at 75% of the previous size, globally and at its named refinement. Each row gives element count, physical result, signed change relative to the previous magnitude, and elapsed evaluation-to-result time. A budget or quality failure preserves completed rows and returns a failing exit code. A change of direction is reported. These observations do not supply a certified error bound.
- The displacement quantity uses the mean along a total force or the pressure-work-equivalent mean normal displacement. A stress probe averages axial stress in total-force studies, von Mises stress in full-solid pressure studies, and hoop stress in revolved pressure studies. The latter also reports radial stress. Each probe uses eight volume samples. A revolved wall probe is centred halfway up its selected cylindrical wall, radially offset into the material at 45 degrees. Pressure VTK output includes the displacement and global Cauchy stress tensor at element centres in MPa.
- Each connected mesh piece must have six independent restraints on its rigid motions. The test scales rotations by the component extent and checks independence before factorization. The positive-stiffness and equilibrium checks still apply.

## Open-ended pressure-cylinder verification

The analytic reference is an open-ended cylinder with inner radius 10 mm, outer radius 20 mm, pressure 10 MPa, Young's modulus 210,000 MPa and Poisson ratio 0.3. One end has zero axial displacement. Both ends allow radial expansion. With `A = p a² / (b² − a²)` and `B = A b²`, the exact radial and hoop stresses are `A − B/r²` and `A + B/r²`. The radial displacement is `[(1 − ν)Ar + (1 + ν)B/r]/E` and the axial displacement is `−2νAz/E`.

| Global target (mm) | Tet10 elements | Displacement field error | Radial stress error | Hoop stress error |
| ---: | ---: | ---: | ---: | ---: |
| 4 | 288 | 0.0559% | 2.645% | 0.286% |
| 2.25 | 1,260 | 0.0142% | 1.226% | 0.183% |

Errors use the discrete norm of the difference divided by the discrete norm of the reference. Displacements use every node. Stress uses every element centre evaluated through the quadratic geometry map. The centre samples carry equal weight. At 4 mm the mean bore expansion was 0.936382 µm against 0.936508 µm analytically. The quarter-sector resultant had 600 N in each horizontal direction.

The blind-pocket fixture carries pressure on its flat floor and axial support on its back. Changing the fillet radius from 2 to 3 mm changes the loaded floor area with the named faces preserved. This fixture verifies geometric coverage, rebinding and equilibrium. Its local stresses still lack an independent accuracy reference. Extruded blocks with arbitrary three-dimensional pockets, multiple bodies, contact and nonlinear material response require further work.

```sh
cargo test --locked -p forge-fea -p forge-cli --lib --test fea
```

## Published Ansys VM25 pressure case

The VM25 study uses the published radii of 4 and 8 inches, a 1-inch axial slice, a 30,000 psi internal pressure, a 30 million psi modulus and a Poisson ratio of 0.3, converted to mm and MPa. One end has fixed axial displacement. The opposite end has a shared, unknown axial displacement, specified by `coupled_z`. ForgeCAD eliminates that common coordinate using a scalar Schur complement, reusing one stiffness factorization for both right-hand sides. The table covers the internal-pressure load step. The VM25 rotation load step requires centrifugal body loading. [Reference targets and published Ansys results](https://ansyshelp.ansys.com/public/Views/Secured/corp/v242/en/ans_vm/Hlp_V_VM25.html) · [Ansys input and reporting locations](https://ansyshelp.ansys.com/public/Views/Secured/corp/v261/en/ans_vm/Hlp_V_VM25TXT.html)

| Quantity at the supported end | Published target | Published Mechanical APDL | ForgeCAD, 1,296 Tet10 | ForgeCAD, 3,900 Tet10 |
| --- | ---: | ---: | ---: | ---: |
| Bore radial displacement (in) | 0.0078666 | 0.0078667 | 0.00786457 | 0.00786622 |
| Bore radial stress (psi) | −30,000 | −29,908.05 | −29,177.07 | −29,688.61 |
| Mid-wall radial stress (psi) | −7,778 | −7,757.54 | −7,601.85 | −7,711.23 |
| Outer radial stress (psi) | 0 | 6.73 | 44.66 | 14.20 |
| Bore hoop stress (psi) | 50,000 | 49,908.05 | 50,030.93 | 50,019.54 |
| Mid-wall hoop stress (psi) | 27,778 | 27,757.54 | 27,787.15 | 27,786.87 |
| Outer hoop stress (psi) | 20,000 | 19,993.27 | 20,005.64 | 20,003.77 |

The comparison uses the nodes at 4, 6 and 8 inches on the same radial line at the supported end. The published Ansys model uses 2D axisymmetric PLANE183 elements. ForgeCAD uses 3D quarter-sector solids. The meshes and stress recovery methods differ. These values compare accuracy for the stated outputs. A runtime or product-wide ranking would require additional evidence.

For ForgeCAD, the displacement is the nodal value. Reported nodal stress is the arithmetic mean of displacement-gradient stresses from incident elements, evaluated at that node. The pressure VTK contains this recovered tensor at nodes as well as the unsmoothed element-centre tensor. On the finer mesh, bore radial stress was 1.04% from the target and bore hoop stress was 0.039% from target. The published Ansys bore radial stress was 0.31% from target. The outer radial target is zero, so its error is reported in psi.

```sh
cargo run --locked -p forge-cli -- fea examples/structural/vm25/internal_pressure.fg --vtk vm25.vtk
```

The included study uses an 18 mm global mesh size. Set `size_mm = 12.7` to reproduce the finer result. The regression reads the export and checks all seven reference quantities and equality of axial displacement at the coupled end nodes.

### Refinement through the wall

Holding the circumferential target at 18 mm while refining the meridian directs more elements into the radial stress gradient. The same three reporting nodes are available on both meshes.

| Meridian size (mm) | Tet10 elements | Bore displacement (in) | Bore radial stress (psi) | Mid-wall radial stress (psi) | Outer radial stress (psi) | Bore hoop stress (psi) |
| ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 7.25715 | 6,372 | 0.00786657 | −29,889.19 | −7,754.29 | 4.02 | 50,004.40 |
| 5.645 | 10,152 | 0.00786662 | −29,931.46 | −7,764.67 | 2.70 | 50,001.15 |

The finest mesh gives 27,780.03 psi mid-wall hoop stress and 20,001.47 psi outer hoop stress. Its bore radial stress differs from the analytical target by 0.23%. These results establish a comparison on this elastic pressure problem. They do not establish equal cost, accuracy on arbitrary geometry, or equivalence across either solver's other formulations.

```sh
cargo run --locked -p forge-cli -- fea examples/structural/vm25/refined_pressure.fg --vtk vm25-fine.vtk
cargo test --locked -p forge-cli --test fea vm25_through_wall -- --ignored
```

### Runtime and reproducibility

For the 10,152-element, 15,651-node study, one end-to-end release run took 16.56 s on x86-64 Linux and 22.59 s under Node WASI. Peak process RSS was 0.95 GiB and 1.16 GiB respectively. These were separate runs on the same host with a four-CPU quota, using Rust 1.99.1. Elapsed time includes process startup, CAD evaluation, meshing, assembly, factorization, recovery and ASCII VTK output. The WASI timing includes runtime startup. These single-run measurements provide a sizing reference.

Native and WASI produced identical reports and VTK bytes for the open cylinder, filleted pocket, bracket bore pressure, and both VM25 pressure meshes shipped here. The finest VTK SHA-256 was `c603369d9c4103122e502b65c3c5aa054ee1513e43f87630e3e3b57cd317f906`. The original bracket total-force export also matched its pre-pressure fixture byte-for-byte.
