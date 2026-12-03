# Rim carry: handoff (dropped from PR #75)

**Status:** the carry was built and passed correctness, but was dropped from PR #75 because of
its speed cost (coordinator's ruling: it is a recovery, not a correctness fix, so it gets no
speed exception). The complete version is commit `b3509d7e` (branch
`kernel-fix/freeform-surface`, before `2efbf0d9`). Start from there.

## What it does

A surface–surface march can stop a hair short of a spline patch's rim (`End::Rim` in
`forge-geom/src/intcurve.rs`). The boolean then refuses with `Unsupported(NoClosedForm)`, or
later with `SplitCrossed` or `InconsistentClassification`. The carry puts the branch's last
point on the rim, so the trace closes.

## What it takes to be safe (all in `b3509d7e`)

The PR's first port (`7be140be` / `63f1817b`) had 42 new wrong answers and 4 new hangs on shard
3. The causes and the fixes:

- **Carry only onto a real rim point.** Carry only on a NURBS patch (procedural kind `nurbs`),
  and only when `spline_rim` gives a point. Pop the last march point if it is within 0.25 step
  of the rim point; otherwise it leaves a sliver segment and coincident edges, which gave the
  non-watertight ST-10/ST-15 #987776 `union_over`.
- **Bound the work after a carry.** Main has no per-op budget, so a carried branch could search
  without end (ST-20Y/25Y #552499 went from refused to a hang; op time went from 1426 s to
  3535 s). Fix: a per-op meter in `forge-geom/src/budget.rs` (`SPENT`, `METER`, `metered`,
  `cap_op`, `op_over`, `uncounted`, `charge`) and a cap, `CARRIED = 1 << 24`, on the op's
  whole spend once it carries. The verdict depends only on the total spend, so it is the same
  on every machine. Cache fills (box, blend Offset/Spring, NURBS poles/seeds/tree, the drawn
  face) are never counted. The SSI memo records each entry's cost and its meter context; a hit
  charges that cost and must match the context. A search cut short by the cap is never stored,
  whether analytic or procedural.
- **Re-plan only on a refusal.** The first plan is main's, unchanged. Only if it is refused
  and a carry was wanted does `carried_plan()` run (cold, `metered(true)`).
- **Check every carried answer.** `carried_sound` checks the body as made and again after
  `unify` + compact, and it must tessellate closed with volume > 0. If not, the first refusal
  stands.
- Regression test: `forge-bool/tests/carry_cap_memo.rs`, a cone×cone case from the second
  review (cut-short memo).

## Results

Sweep against main `6fd1b73d`, all 146 Haas zips:
- 0 new wrong, 0 new hangs, 0 ok→refused.
- **486 refused→ok** (103 / 103 / 140 / 140 by shard). Each passed check, the watertight mesh
  and the volume oracle.
- Op time +29% to +46% per shard, all of it the second plan on ops that main refuses.

## Why it was dropped: speed

The speed gate on `b3509d7e` vs `6fd1b73d` (callgrind, strict): the total was +0.0082%, but 11
lines were over the +0.03% band:

| line | Δ |
|---|---:|
| bracket app / edit | +0.0342% / +0.0346% |
| clamp app / edit | +0.0349% / +0.0351% |
| insert app / edit | +0.0337% / +0.0372% |
| valve app / edit | +0.0354% / +0.0369% |
| tour nary1 / seq | +0.0345% / +0.0363% |
| upto-flat seq | +0.0411% |

None of these lines carries or re-plans. The cost is always on:
- the meter's `metered(false)` around every general boolean's first plan;
- the cold `op_over()` check at `march` entry;
- the uncounted-fill branches in `face_box`/`edge_box` and the blend fills;
- the context byte and the cost compare on the SSI memo.

All of these are already out of line (`#[cold]`, `#[inline(never)]`). What is left is call
overhead and code layout.

## Ways to land it inside the band

1. **Land after op-budget.** Op-budget's total-spend meter and its uncounted fills pay for
   most of this bookkeeping. On top of it, the carry needs only the cap, the re-plan and the
   check.
2. **No meter on the first plan.** Read `SPENT` before and after instead of installing a
   `Meter`. Enter the metered path only for the carried re-plan.
3. **Give the carried re-plan its own instantiation.** Make `march`/`walk` generic over a
   "may carry" const parameter, so the main plan's code has no `op_over` check and no rim
   branch at all.

Gate with `tools/speed/gate.sh` (exact callgrind, fixed source path `/tmp/forge-gate-src`) before
the corpus sweep. The lines above are the ones to watch.
