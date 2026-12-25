# Handoff: SPINE (forge-bool apply translation and proofs)

## What I did
- Translated forge-bool's `apply` (and `keep_of`) to Lean with Charon/Aeneas:
  `verify/aeneas/forge-bool-apply/` (translate.conf, translate.patch), and Body's methods in
  `verify/aeneas/forge-topo-body/`.
- Kernel refactors so Aeneas accepts the code, each gated at zero cost (fixed-path callgrind gate,
  same VM; shipped combination -0.0023% vs main 0de84ac1, worst line +0.0000%, bits identical).
  A1/A4 stay main's exact code; their translation goes through an opaque item plus a hand model.
- `tools/aeneas/patch_motion.py`: checks by machine that translate.patch is pure code motion
  (M.patch). translate.sh runs it before Charon when SRC_PATCH is set.
- Proven against the translation (ok results only): `apply_sense`, `apply_writes`, `read_written`,
  `writesSense_of_eq` (ForgeBoolApply/ApplySense.lean, Read.lean). Axioms.lean guards them
  (propext, Classical.choice, Quot.sound only). LEDGER: verify/forge-bool-proof/LEDGER.md
  (D7.table and D8.sense.flip proven; the combinatorial halves of D8.sense and D8.lone proven;
  models M.* listed as hypotheses).

## Branches (no PRs of mine)
- proof/spine-apply-ship @24a2d677: kernel refactors. Landed on main via train 6 (ded2d224). Done.
- fix/spine-b2c-clippy @5b1190e1: `#[allow(clippy::redundant_closure)]` in body.rs add_face.
  Queued for train 7; its change is on main now (body.rs line ~910). Done.
- proof/spine-apply-tr @d71144fc: translation, Lean proofs, LEDGER, patch_motion.py. Not merged.
- proof/spine-corners @abf1d20c: main merged in; `translate.sh forge-topo --check` up to date,
  lake build ok. Not merged.
Nothing is unpushed. My local worktrees were lost when the container restarted, but all of them
had been pushed.

## Where I stopped / next step
- Stopped after the train-7 clippy fix. Next: in proof/spine-apply-tr, Read.lean, state PlanArr
  (each kept spec is a kept region, with the same carrier and written sense) and derive WritesSense
  from read_written and writesSense_of_eq. Then do D8.writes, the geometric halves of D8.sense
  and D8.lone, the meaning of the as_is table (loop1), no face reused by two kept specs, and
  proofs of the M.* models.
- Merge main into the proof branches first (a merge, not a rebase).

## Traps
- Speed rule: no gate line may be slower than main. Run main and the branch on the same VM
  with the same gate.sh (fixed source path /tmp/forge-gate-src). Never compare a baseline from
  before 0de84ac1 with one after. Run gates one at a time; parallel runs perturb the counts.
- A cargo target dir shared across worktrees keeps stale builds (mtime). Touch the sources or
  use a fresh target dir.
- The native test script exits 1 on 2 s budget overruns in this VM (main too). Look at the
  failure count, not the exit code.
- No Creusot or Verus in kernel crates. bits.txt changes only for judged bug fixes.
- Lean: use `repeat'`, not `repeat`. Use `with_reducible_and_instances`. Normalize binds with
  bind_tc_eq, Std.bind_assoc and Std.pure_bind. apply_sense needs maxHeartbeats 4000000.
- Quote a sha only after the push has returned.

## Commands
```
verify/aeneas/translate.sh forge-bool-apply [--check]   # runs patch_motion.py, Charon, Aeneas
(cd verify/aeneas/forge-bool-apply && lake build)
python3 tools/aeneas/patch_motion.py                       # see translate.sh for its arguments
cargo clippy -p forge-topo --all-targets -- -D warnings
```
