# KERNEL-STRESS handoff

KERNEL-STRESS ran the B-rep kernel over the Haas machine models and the Haas Tooling workholding
files (the differential sweep, `tools/kernel-stress/`). It fixed what it found in its own area,
built the per-op work budget, and bounded FALLBACK's NURBS tracer fixes. The full notes are in
`research/handoff/KERNEL-STRESS.md`. The newest version is on branch `import-sheets`; main has an
older copy.

## Branches (none open as PRs; main is d2808168)

| branch | head | state |
|---|---|---|
| kernel-stress | 7c7164d2 | merged (via train 11 / import/speed-ks) |
| op-budget | fd8c9da2 | not merged. Thread-independent op budget (`Money`: bank/debt/out), `uncounted` cache fills. Re-review SAFE. Pre-verify RED only at the gate on main 247a2694 (strict +0.036%, worst heatsink cli +0.40%), a cost the coordinator accepted under the correctness exception. Needs main merged (it conflicts with main's later carry work in budget.rs/intcurve.rs) and a fresh pre-verify |
| gate/nurbs-ops | fb48a234 | not merged. `stepop1` gate example plus 3 baseline lines. All 99 old lines identical; the gate stage fails only because main has no such lines (by construction) |
| ks/far-line-torus | f1cef02b | not merged; contains op-budget and ks/nurbs-stall (6502ae9a). Pre-verify RED: `haas_booleans a_nurbs_block_cut_by_a_box_and_a_bore` refused. Fix found but LOST with the old container (63f1817b, never pushed): see Next step |
| import-sheets | 20e599d8 | not merged, not pre-verified. Open shells read as sheets (`Imported::sheets`); heal.rs pole/apex/seam fixes; `edge_fit.py`; the newest handoff notes. Rebase onto IMPORT-SPEED's `finish` split |
| mass-cap | 79969ea2 | not merged; main 247a2694 merged in, not pre-verified. A cap round a NURBS apex weighs right |
| face-box | eec2d7f5 | not merged; same state as mass-cap. A face on a surface closed in one direction gets a box |
| op-cancel | 7166abd0 | not merged; on op-budget. Cancel and progress done in the kernel; UI needs UX-LEAD |

## Where I stopped

ks/far-line-torus at f1cef02b failed pre-verify. Cause: my restructure of `walk` for review blocker A
(`kernel/forge-geom/src/intcurve.rs`, the `ea`/`eb` block) returns on `End::Off` before trying
`rim_point`. 7be140be and c01e5c10 pushed a verified rim point for Off ends as well as Rim ends.

## Next step

Main has since taken a different carry (9be6f445, "on main's budget", later dropped from #75 for
its speed cost; see 3994cebf). Decide against that before reviving ks/far-line-torus. To revive it,
re-apply the lost fix and run the 8-zip sweep against op-budget:
- In the `ea == Some(End::Off) || eb == Some(End::Off)` arm, push
  `rim_point(a, b, p, step).or_else(|| rim_point(b, a, p, step))` if it is Some, then return
  `Some((pts, false))`.
- Keep the Rim arm as it is: no point means fall through to the old stall.
- With the fix, haas_booleans passed, and forge-geom plus forge-bool passed (232). The sweep and
  a re-review of this one point were not done.

## Traps

- Never check out `haas-3d-models` whole. Use `git show origin/haas-3d-models:research/haas-models/NAME.zip > /tmp/x.zip`.
  Raw zips and STEP files stay off main.
- Run pre-verify with the current tool at the head of `tools/preverify`. Keep at least 2 GB free
  or a step is RED. Its native step prints FAIL before its verdict line.
- Callgrind gate counts are exact: compare with `gate.sh --save` on main and on the branch, on one
  machine.
- Each test has 2 s (train 10). A whole real document gets 15 s if named `corpus_guard_<doc>`.
- The haas-tooling-step branch is never merged.

## Commands

    tools/kernel-stress/compare.sh BASE NEW -j3 -o DIR ZIP...   # sweep diff, wrong answers first
    tools/kernel-stress/run.sh -o OUT -j3 [-s tooling]          # full sweep (about 3.5 h)
    GATE_COUNTER=callgrind tools/speed/gate.sh [--save]
    python3 <preverify checkout>/tools/preverify/run.py          # from the branch checkout
