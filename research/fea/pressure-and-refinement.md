# Pressure loads, mesh sensitivity and curved pockets

The structural CLI solves curved six-node pressure facets with the same three-dimensional Tet10 elasticity kernel used by the bracket. Pressure is positive into the material and acts normal to the undeformed surface. The force scale for equilibrium checks is pressure times area, including for closed bores whose resultant is zero.

```sh
cargo run --locked -p forge-cli -- fea examples/structural/pressure_cylinder_study.fg --refine stress 4
cargo run --locked -p forge-cli -- fea examples/structural/filleted_pocket_study.fg --vtk pocket.vtk
cargo run --locked -p forge-cli -- fea examples/structural/bracket_pressure_study.fg --vtk bracket-pressure.vtk
```

## Studies and results

- For a full prismatic solid, specify `fixed`, `loaded`, and either `force_n` or `pressure_mpa`. Pressure supports named planar side faces and complete cylindrical through-hole walls. An area load into the bracket bore can produce stress with zero resultant force.
- `domain = "revolved_quarter"` accepts a single full revolution of a closed XZ meridian about world Z. Lines and circular arcs define the meridian, including a floor that reaches the axis. Cartesian displacement constraints implement symmetry on the cut planes. The named horizontal `fixed_z` face is free to expand radially. Every pressure, geometry and support in this domain must obey quarter symmetry. Reported loads, reactions, areas and volumes belong to the modeled quarter. Selecting the fillet for local sizing subdivides the meridian arc. The angular subdivisions use the global size.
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
