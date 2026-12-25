# TRAIN-CONDUCTOR handoff (2026-12-25, main d2808168, PR #176)

I ran merge trains 6–12 in November. On 2026-11-25 ~16:00Z the coordinator paused me on David's
instruction: **a new agent took over merging**. Since then that agent has landed its own trains on
claude/repo-review-mbdrlj-merge-N branches (its "Merge train 8"–"14", PRs #147–#166) and
PRs up to #176. I have pushed nothing since then. Nothing of mine is unpushed now (see Traps for the
one local commit that was lost).

## Merged (my trains)
- Train 8 #61 → 10d87778. Train 9 #62 → d6820393. gate-memfns alone #63 → 5767cdb4.
- Train 10 #64 → 247a2694: powi/libm bans, faster slow tests, ival-fast, engage-conservative,
  rest-air, asm-shape-first, Parasolid reader, sim-machine.
- Train 11 #65 merged as a merge commit 568d5f49, head 8348be6c. It contains the speed branches, kernel-stress, any2, real-collision, sim-vise-haas,
  bendsim/showcase and determinism. FLAT-SITES and intcurve-eval-memo were reverted inside it.
- Train 12 #67 → 445801dc: hosted clients, adaptive ties/pass-start, the parallel gate (GATE_JOBS).
- After the pause, someone else landed the FLAT-SITES series *except cone-apex* as b6fd30de, along with
  import/speed-ks #169, import/faces #171, mesh-floor #173 and the hosted phase 2 #134–#138.

## Open PRs and unlanded branches (head, state)
| item | head | state |
|---|---|---|
| **PR #165** Home H2 (Org, Settings) | a0299fa9 | open, 196 behind main. Train 15 #168 closed: 13 speed lines over band (small parts +11–13k Ir, PCB open +0.7%). Owner's lead: move `forge-lang/src/project_settings.rs` to a crate benchparts doesn't link, re-measure. CI red only because pre-verify was cancelled. |
| flat/cone-apex | a241bcbe | not on main. Coordinator ruled LAND: manifold 212 faces/487 edges, check()=0, volume/area bit-identical to 209/484. Needs `interface/forge-lang/tests/ports.rs` `parity("manifold", 687248.8, 212, 487)` in the same change. |
| perf/intcurve-eval-memo | a7d773c5 | reverted. Net −3.27% but valve app +6.1%, shaft nary1 +4.9%. Needs an owner to gate the memo to repeat-heavy paths. Review SAFE. |
| op-budget | fd8c9da2 | RED gate +0.036% total (heatsink cli +0.40%); accepted by coordinator as a correctness exception. |
| gate/nurbs-ops | fb48a234 | adds k018-box/ring-box gate lines (+5.1G Ir, ~25% longer gate); land before far-line-torus |
| ks/far-line-torus | f1cef02b | nested-budget bug fixed there; needs a fresh line after nurbs-ops |
| ks/nurbs-stall, fix/nurbs-stall | 6502ae9a, da29417d | after kernel-stress |
| hosted/m5-groups, m5-clients | 4cf2da68, 0e33a0b3 | GREEN, waiting on HOSTED-DESIGN's last pass; carries the lingering-close fix for a lost 403 |
| hosted/web-worker | 4ea27f52 | held: needs main merge (move main's set_part_boxes/explode/lineage into scene_of/view_on) |
| cam/workholding-default2 | 0fb797fa | held on the μ-band fix (undecidable checker at exact fixture clearance) |
| perf/release-one-codegen-unit | e8a42659 | held (crank +3%) |
| merge-train/1…13, tools/gate-*, flat/* | — | spent; safe to delete once David agrees (760 branches total) |

## Workers (their own HANDOFF.md is on branch handoff/NAME; research/handoff/*.md on main)
Done, nothing open: IMPORT-SPEED, MERGE, MACHINE-LIB-B/C, CAM-HAAS, BIG-RENDER, ENVIRONMENTS, UI-BUGHUNT,
FEEDS-SPEEDS (one leftover: remove `FEED_MARGIN` in forge-cam-lang). VERIFY-NATIVE/RENDER/WASM: verifiers only, restart
recipe in their handoffs (`~/pv` = branch tools/preverify @127b82f7). KERNEL-STRESS: the four branches above;
newest notes on branch `import-sheets`. HOSTED-BUILD: M5 above, notes on hosted/m5-groups. SPINE: next is
PlanArr/WritesSense in proof/spine-apply-tr. TRANSLATE: rerun `tools/aeneas/translate.sh --all --check`. FEA-RESEARCH:
research/fea (6b9a7feb) unmerged, its section 4 is stale. CAM-3AXIS: radial bound for level tori in zlevel. CAM-TURN: COVERAGE row,
column stock under overhangs. PROBING: setter measurement, probe() device reads, LinuxCNC/Grbl WCS write. URDF:
link materials. TOOLPATH-RESEARCH, TOOL-LIFE: research done, see handoffs. FALLBACK: research/handoff/FALLBACK.md.

## Next steps, in order
1. #165: move project_settings.rs out of benchparts' link path, re-gate, land.
2. cone-apex plus the ports.rs re-record.
3. gate/nurbs-ops, then op-budget, then far-line-torus and nurbs-stall, each with a fresh line on current main.
4. hosted M5 once HOSTED-DESIGN's pass is clean.
5. Decide intcurve, web-worker, default2 and CGU=1 (below). Then prune spent branches.

## Traps
- Squash-merged branches still look "unmerged" in git; check content (`git grep`), not ancestry.
  Train 11 was a merge commit, so reverted FLAT/intcurve commits sit in main's history.
- The powi/log10/sin/cos bans (clippy.toml) hit any branch older than train 10: use `ipow`, `dmath`,
  `forge_lang::units::decimal_exponent`.
- `git checkout --ours FILE` in a conflict drops that file's clean hunks; use `git merge-file --ours`.
- New .fg files need a line in verify/forge-exact/fuzz/tests/sweep-diff.digest (CI kernel job).
- Moving lines in a translated crate makes `translation-fresh` stale (Aeneas `Source:` line refs).
- Lost: my local commit re-recording ports.rs for cone-apex was never pushed (container gone).
- a_ghost_is_drawn_at_its_opacity (bendsim_env) flaked once. Rerun once, never quarantine; twice in a day goes to David.
- Native "exit 1" is often time budget only (80 tests over 2 s). Read FAILED lines, not the exit code.
- Workholding check text (data/check/*.txt) must be recompiled with `wh_compile` (LFS STEPs) when
  interval rules change.

## Build and test (toolchain 1.99.1, rust-toolchain.toml)
```
cargo clippy --workspace --all-targets --locked -- -D warnings
JOBS=3 python3 tools/ci/native-tests.py --workspace --locked
(cd interface/forge-render && cargo clippy --locked --all-targets -- -D warnings && cargo test --locked)
(cd interface/forge-render && CLIPPY_CONF_DIR=$PWD/web/clippy cargo clippy --lib --locked --target wasm32-unknown-unknown -- -D warnings)
python3 tools/ci/wasm-tests.py
GATE_COUNTER=callgrind GATE_JOBS=$(nproc) tools/speed/gate.sh --save   # then:
python3 tools/speed/band.py main-baseline.txt train-baseline.txt       # rule: ≤ +0.03% per strict line
tools/aeneas/translate.sh --all --check
```

## Decisions waiting for David
1. #165's speed fix approach, and whether H2 lands next.
2. intcurve memo: find an owner or drop it.
3. web-worker: revive it, or fold it into the hosted work.
4. default2 and CGU=1: hold or drop.
5. op-budget's +0.036% gate cost, and nurbs-ops' +25% gate time.
6. Whether to reopen the browser threaded-cache crash (cause unknown; data in research/handoff/CAM-PERF.md).
7. Merge research/fea or not.
8. Delete the spent branches.
