# The solid solver at scale

`forge-fea` solves Tet10 elasticity two ways. A model up to `general::ITERATIVE_ABOVE`
(60,000) free unknowns, or one with tied nodes, factors its whole stiffness (sparse
Cholesky, nested-dissection order). Past that, an untied model solves by conjugate
gradients with a two-level p-multigrid preconditioner (`kernel/forge-fea/src/pmg.rs`):

- **Fine level:** the quadratic level, smoothed by Chebyshev iteration of degree 4 over
  [0.06, 1.1] of the largest eigenvalue of D⁻¹K. D is the 3×3 block diagonal, and the
  eigenvalue is found by power iteration from a fixed start.
- **Coarse level:** the linear level on the corner nodes, the Galerkin product Pᵀ(MKM)P with
  P the quadratic-to-linear interpolation (midside = mean of its ends). It is solved exactly
  by a sparse factor about an eighth the size of the whole problem.
- **Stopping:** at a relative residual of 1e-11.

Products and dot products run across threads in fixed 2048-row pieces, each summed in its own
order. A result is therefore byte-identical on one thread or many, and on wasm32. The
verification workflow checks both on the reporting meshes.

## Before and after, NAFEMS reporting meshes

Peak resident memory and wall-clock of the whole case. Mesh, assembly, solve and recovery are
measured by `fea-bench` (`verify/forge-fea-verify/src/bin/fea-bench.rs`) on the same machine.
The solved values are the same to the printed digits, and CalculiX agrees to 7e-8–2e-7 either
way.

| Case | Unknowns | Direct, 1 thread | Iterative, 1 thread | Iterative, 4 threads |
| --- | --- | --- | --- | --- |
| LE1 | 49,588 | 2.14 s, 465 MiB | 0.63 s, 62 MiB (15 iterations) | 0.49 s, 67 MiB |
| LE10 | 79,664 | 27.1 s, 1,818 MiB | 2.47 s, 130 MiB (19 iterations) | 1.95 s, 152 MiB |
| LE11 | 146,275 | 127.6 s, 4,251 MiB | 5.82 s, 271 MiB (21 iterations) | 3.63 s, 329 MiB |

LE10 and LE11 now fit a 32-bit heap. The full verification set runs on wasm32 in 47 s, byte
for byte the same as native.

## Toward 10⁶ unknowns

The general solid mesher's budget went from 12,000 to 300,000 Tet10. Measured on the blind
pocket study (`examples/structural/general_solid`) at 4 threads:

| Size | Tet10 | Unknowns | Mesh | Solve | Peak |
| --- | --- | --- | --- | --- | --- |
| 2.5 mm | 78,425 | 335,565 | 0.8 s | 21 s (63 iterations) | — |
| 1.6 mm | 306,883 | about 1.3 million | 4.2 s | 231 s in all | 4.1 GB |

The reactions balance the 528 N load, and the free residual is 3e-10.

**Still open:**
- **Memory at this size.** The exact factor of the linear level grows faster than the problem
  (259 MiB at 15,850 corner nodes). An aggregation multigrid for that level (smoothed
  aggregation with rigid-body modes) is the next step.
- **Iteration count on poorly shaped meshes.** It is higher than on the NAFEMS meshes: 63
  against about 20.

**Editor:** the solid sheet says how a study will solve, for example "335,565 unknowns · solves
iteratively (p-multigrid CG)". A solve's report adds a "solver p-multigrid CG" line with its
iterations and residual.

## The linear level by algebraic multigrid

Past 12,000 corner nodes, the linear level is solved by one smoothed-aggregation V-cycle
(`kernel/forge-fea/src/amg.rs`) instead of its exact factor:
- **Aggregation:** by block coupling strength, threshold 0.08.
- **Prolongation:** rigid-body modes orthonormalised per aggregate, then one damped-Jacobi step.
- **Coarse levels:** Galerkin products.
- **Smoothing:** Chebyshev–Jacobi, degree 3.
- **Coarsest level:** a dense factor below 1,500 unknowns.

Memory then grows with the problem rather than with a factor's fill.

Same mesh, same threads (4): the blind pocket at 1.7 mm, 265,672 Tet10, 376,021 nodes, about
1.13 million unknowns.

| Linear level | Wall | Peak | Iterations | Mean inward displacement |
| --- | --- | --- | --- | --- |
| Exact factor | 147.8 s | 2,867 MiB | 73 | 0.000900156372 mm |
| Algebraic multigrid | 131.6 s | 1,798 MiB | 87 | 0.000900156372 mm |

The answer is the same, wall-clock is 11% lower, and peak memory 37% lower. The reactions
balance the 528 N load either way.

**Other checks:**
- **NAFEMS:** LE1, LE10 and LE11 are unchanged, because their linear levels are below the
  threshold.
- **AMG forced on LE11's quick mesh** (`tests/quick.rs`): equals the direct solve to 1e-8.
- **Determinism:** on the 2.5 mm pocket (335,565 unknowns, 81 iterations), 1 thread, 4 threads
  and wasm32 give byte-identical fields.

**Still open:**
- Fewer iterations on poorly shaped meshes (73 even with the exact factor): a stronger smoother
  for the quadratic level.
- Tied models, which still solve directly.
