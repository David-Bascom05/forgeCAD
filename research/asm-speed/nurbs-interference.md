# `query interference` on STEP-imported (spline) parts

`forgecad query F interference` on carrier_kit exported to STEP and imported again (PR #88's
`forgecad import`: 32 uses of 2 parts, every surface a B-spline) took 140 s here. On the native
document it takes 0.07 s.

## Where the time went

Callgrind (x86-64-v2 build, FORGECAD_CACHE=off) of one nut × carrier pair, 83.5 G Ir:

| | Ir | share |
|---|---|---|
| the pair's exact intersection (`features::clash` → `forge_bool::boolean`) | 67.1 G | 80% |
| ↳ `intcurve::trace_marched` (SSI marching and refinement) | 66.7 G | 80% |
| ↳ ↳ `Nurbs::nearest` (the whole-surface closest point) | 73.4 G* | 88% |
| ↳ ↳ ↳ grid probes in `nearest` (`point_at`, all second derivatives for a point) | ~54 G | 65% |
| ↳ ↳ ↳ `Nurbs::newton` | 18.8 G | 23% |
| loading the document (the STEP read, its mass check) | 16.4 G | 20% |

(*inclusive, load and pair together.) Broad phase, pair counts, the exact predicates and the
volume boolean are not where it goes: there are 31 box-overlapping pairs, every one a nut touching
the carrier, and each one's time is the spline surface's closest-point search, which the marcher
calls through `implicit`, `gradient`, `implicit_gradient` and `within`.

The root cause, in `forge-step/src/nurbs.rs`:
1. `Nurbs` had no `implicit_gradient`: the trait's default runs `implicit(p)` and `gradient(p)`,
   so every marching step did the whole-surface search **twice** for one point (51% of the pair).
2. `within(p, r)` (28%) ran the whole search to its end, then also evaluated the side.
3. The search's second starts (a (p+2)×(q+2) grid in each cell it opens) evaluated the surface
   with all its second derivatives for a point, and evaluated the same points again on every
   call: they depend on the cell alone.
4. Every evaluation zeroed scratch arrays sized for degree 8 (10% of the pair in `memset`).

## The change (every answer the same bits)

- `implicit_gradient`: one search and one evaluation, the second search's evaluations spent from
  the budget all the same (so a STEP read under its budget stops where it did).
- `within`: the search stops once its best is within r. The best only shrinks, so
  `nearest(p).1.sqrt() <= r` is already true then; otherwise the search runs as before. No side is
  evaluated. Under a budget (`budget::limited()`, the STEP read) it is `implicit` as before.
- `point_at`: the point alone, the same basis values summed in the same order.
- Each cell keeps its grid of points and its middle's evaluation (Newton's first start), made the
  first time they are asked for; each later use spends what making them spent.
- Basis scratch sized to the degree (4, 6 or 9: const generics), the degree below's first
  derivatives computed once, and `eval_all`'s six sums written out (each its own sum in the order
  of (i, j), as before).
- `query interference`: the box-overlapping pairs' clashes run on all cores (`forge_lang::par::map`,
  answers in pair order; one thread on wasm). The test-only refusal hook is read on the calling
  thread.

`the_short_ways_give_the_long_ways_bits` (nurbs.rs) checks each short way against the long one,
bit for bit and evaluation for evaluation, on rational patches of degrees (1,1) to (8,6).

## Levers looked at and left

- **Box or BVH prefilters per face pair, early-out SSI for disjoint patches:** the boolean already
  boxes face pairs; every pair here touches, so every one has to be marched.
- **Touching decided before any boolean:** a zero-volume contact can be told from a thin overlap
  only by the exact intersection, so this would change what is decided. Not done.
- **Volume only for overlapping pairs:** the query's only boolean is the one that decides; the
  volume is the mass of its result.
- **Caching per part definition:** the 31 nuts meet 31 different holes of the carrier, so no two
  pairs share their geometry in relative position.
- **A memo of the closest point by point:** measured, 3% of calls repeat a point.
- **A warm-started search (Newton from the last point's parameters):** would change answers.

## Evidence

Timings on one quiet 4-core container, FORGECAD_CACHE=off, PR #88's import of carrier_kit:

| `query carrier_kit.fg interference` | before | after |
|---|---|---|
| FORGECAD_THREADS=1 | 147.8 s | 16.8 s |
| FORGECAD_THREADS=4 | 145.6 s | 5.1 s |

The four replies are byte-identical. One nut × carrier pair, callgrind: the boolean 67.1 G → 8.1 G
Ir, the whole run (load included) 83.5 G → 17.3 G.

Answers, main (or #88's tip) against this branch:
- **The 49 example assemblies** (native): `query interference --json` byte-identical, at 1 thread
  and at 4. 32 of them have overlaps (rack: 460 confirmed, 56,424 mm³).
- **20 example assemblies exported to STEP and imported** (#88's `forgecad import`; where the
  import makes one body of several solids, an assembly of one part per solid in place): byte-
  identical at 1 and at 4 threads. 139 interferences: confirmed spline volumes and unconfirmed
  (refused boolean) pairs. Total time at one thread, under load: 6,781 s → 935 s.
- **Every STEP file in the repo (41) and carrier_kit's**, through `examples/nurbsbits.rs`: per
  solid the read, its mass, its mesh, intersect and subtract with a nudged copy, and each pair of
  solids' intersection, hashed bit for bit: 211 lines identical (148 s → 25 s). The wasm32-wasip1
  build prints the same lines as native for 8 of them, carrier_kit's included.
- **The speed gate** (callgrind, exact, main and branch on one machine): strict total −0.0004%,
  worst line +0.0009% (insert app, layout: no bench part reads a spline), bits.txt unchanged.

## Left

- hw_tests/latch_link imported: one pair (s1 × s3) takes 360 s (2,879 s before) and ends with the
  boolean refusing (`InconsistentClassification`): its retries march the same spline faces again.
  The time is the same closest-point search; less of it would need a different search (a warm
  start), which changes answers.
- The document's load is now half of a one-pair query: the STEP read's mass check of the spline
  faces (`mass_rel`, 7.9 G Ir for carrier_kit's two solids).
