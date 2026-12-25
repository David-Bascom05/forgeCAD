# Handoff: CAM-3AXIS (phase 3, COORDINATOR.md §4.7)

## What I did
- Column drop-cutter (`kernel/forge-cam-geom/src/drop.rs`): exact dome-cylinder chord bound (`cyl_chord`, proved in `verify/forge-cam/ForgeCam/Concave.lean`, 12 theorems, standard axioms only); `gap_move` quick routes (height test, `Prism::hull_wall`, level flat passed beside); `drop_decide` early stop used by `Surfacer::push`.
- zlevel (`kernel/forge-cam/src/surf.rs`): exact prism route, traced route (waterline `trace`), grid fallback; equal-void merge; per-level parallel map. Mould self-check 6.06 s -> 0.79 s, document 34 s -> ~3 s; manifold traced zlevel 52 s -> 20 s.
- Gouge fix: a zlevel level where every node is blocked was read as all free (CAM-CORE's mould plate). Now blocked.
- Default zlevel `to:` (`interface/forge-cam-lang/src/lib.rs`): no fixture -> max(part bottom, stock bottom + 0.00254 mm); with a fixture -> part bottom. Agreed with CAM-CORE.

## Branches
- `cam/3axis` @ a2cfcbe4: pushed, NOT in main. = main 0de84ac1 merged over 71d7d4f0 (gouge fix + default floor). Handed to TRAIN-CONDUCTOR as a train-6 entry; CAM-CORE confirmed it on `cam/parity`. No PR of mine open for it.
- Train 5 (all my earlier commits) merged: main bdf6cd73 / PR #52.
- `cam/3axis-fit-2` @ ed82f126: CAM-3D-FINISH's, I approved it; open nit there: outward rounding in ops.rs `arc_by_chords`.
- `cam/3axis-args`, `cam/3axis-fit`: older, superseded.

## Where I stopped / next
- Waiting on train 6 to land a2cfcbe4. After it lands, CAM-CORE re-blesses their exact-box change.
- Next speed item (not started): a radial bound for level tori in traced zlevel (manifold 20 s vs ~7 s target).
- Open proof item: `conj`'s rho*/B(lambda) enumeration (verify/forge-cam/RESUME.md).
- New strategies (blend, flow, morphed spiral) are ON HOLD by ruling.

## Traps
- Give each worktree its own CARGO_TARGET_DIR; a shared one gives bogus compile errors and wrong hashes.
- main is squash-merged: when all your commits are already in main, merge it with `git merge -s ours origin/main` then `git read-tree -u --reset origin/main`, not a plain merge.
- Changing a function listed in verify/REMOVED-CHECKS.toml (gap_move, drop_decide/search, Surfacer::cl_vs/push) needs `tools/ci/removed_checks.py --hash <id>` in the same commit.
- Native and wasm32 must be bit-identical; bits.txt changes only for judged bug fixes.
- Disk allowance is small: delete target/wasm32-wasip1, target/debug, target/callgrind when full.
- `zlevel_stops_a_step_above_a_bare_support` takes ~47 s.

## Commands
```
cargo test -p forge-cam-geom -p forge-cam -p forge-cam-lang --release
sh tools/test-wasm.sh -p forge-cam-geom -p forge-cam
(cd verify/forge-cam && lake build)
```
