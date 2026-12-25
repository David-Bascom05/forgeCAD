# HANDOFF: TRANSLATE worker (Aeneas/Lean translations)

## What I did
- Kept the Charon/Aeneas Lean translations (`verify/aeneas/*`) up to date for merge trains 4a, 4b, 5, 5b and 5-final. All of them landed.
- Wrote the D2 plane/plane proofs (`verify/aeneas/forge-bool/lean/ForgeBool/D2Flat.lean`; standard axioms only).
- Found and fixed bug B1 (`parallel_in`, `kernel/forge-bool/src/ssi.rs`), which landed via the trains. Added the tilt repros (PR #36, merged). All 7 repros now agree with `verify/forge-exact`.
- Reconciled the #18 translations (`merge18/aeneas`, landed).
- Wrote the guide `research/aeneas/NEW-CRATE.md`, which is on main.
- Translated forge-num (new crate, Shewchuk exact arithmetic) and moved the `two_sum`/`split`/`two_product` proofs into `ForgeNum/Refine.lean`. ForgeMath and sheet-core now restate them.

## Branches (heads)
- `translate/num-shewchuk` a9883f28: **OPEN, not in main.** This is the forge-num translation on top of EXACT-CORE's `exact-core/shewchuk` plus main 0de84ac1. It is handed to EXACT-CORE, who will merge it into their branch and run the speed band for their Rust move. All 10 crates pass `--check` and all 10 Lean packages build.
- `translate/forge-num-scaffold` 1f8a0bcf: superseded by num-shewchuk. Can be deleted.
- `translate/train5` 53bf07ad and `translate/train5-final` 06052191: the content landed through merge-train branches; the commits are not ancestors of main. Nothing is pending.
- Merged: `proof/translate` 0de84ac1, `translate/train4a`, `translate/train4b`, `translate/train5b`, `merge18/aeneas`, `proof/b1-plane-parallel`, `proof/b1-chain`, `proof/tilt-wrong-ok` (#36).
- No PRs of mine are open.

## Where I stopped / next step
- I was waiting for TRAIN-CONDUCTOR to freeze train 6. Then rerun `tools/aeneas/translate.sh --all` on the frozen train, check that the Lean packages build, and send the branch, sha and gates to TRAIN-CONDUCTOR. Do not open a PR.
- Once EXACT-CORE lands forge-num, check that `translate.sh --all --check` is clean on main.

## Traps
- Disk: each `verify/aeneas/*/lean` package downloads its own Mathlib (about 8 GB). Build one package at a time and delete its `.lake` afterwards.
- A stale `libforge_num` in `~/.cache/forge-aeneas/target-charon` makes Charon fail with "could not find shewchuk". Delete the cached rlib/rmeta.
- `--opaque` on an inherent impl method must use `crate::mod::_::method`; the `{impl ..}` pattern never matches at this Charon pin.
- Lean cannot compile an Aeneas match on a negative integer literal (`cmp_big`, `cmp_dy` stay opaque). Do not reshape Rust for Aeneas at any speed cost.
- Lake needs a `lake-manifest.json` entry for every path `require`, inherited ones included (`forgenum` in 5 manifests).
- Speed: since main 0de84ac1, use only the new `tools/speed/gate.sh` (counts from `main()`). Never compare old and new baselines. The limit is +0.03% per line and in total, with main and branch measured on the same machine.

## Commands
```
tools/aeneas/setup.sh                      # pinned charon 9e193f0 / aeneas 2e3d448
tools/aeneas/translate.sh CRATE            # or --all; add --check for freshness
cd verify/aeneas/CRATE/lean && lake exe cache get && lake build
GATE_COUNTER=callgrind tools/speed/gate.sh --save   # on main and on the branch, then tools/speed/band.py
```
