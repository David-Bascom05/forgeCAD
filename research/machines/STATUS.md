# Machine models and collision branches: status

Survey taken 2026-11-30 against origin/main 51b35d07, on branch
`claude/repo-review-mbdrlj-machines`. For each branch: what it adds, whether its content is on main
(a trial `git merge` onto main: which files it would still change once conflicts take main's newer
side), and what this job did with it.

"On main" below means the trial merge adds nothing outside conflicts, and in every conflict main's
side is the later version of the same work (the train 7 / train 8 squash merges, #60 and #61,
carried these branches). `git cherry` reports hundreds of unmatched commits on some of them only
because the trains were squashed.

| Branch | Contents | State vs main | Decision |
|---|---|---|---|
| machines/haas-models-vmc | Haas VMC batch from Haas's own models: VF-1, VF-3, VF-4, VF-5/40, VF-2YT, Mini Mill, TM-1, TM-2, DM-1, DM-2, DT-2 (11 machines): per-body meshes (LFS), measured body parts (`base`, `saddle`, `enclosure` new; `table`, `head` refitted), records in haas.toml, `tools/machines/import_haas.py` batch converter, `research/cam/machines/haas/model-measures.json`, 33 sweep-diff digest rows. 4 commits beyond haas-model-import. | Not on main. Built on ded2d224 (before main's datum fix 50a492c2, which moved every table onto the part mount's datum): 22 conflicting files. | Merged (step 3), conflicts resolved keeping both: Haas's measured bodies, and the datum rule (each table's top exactly at its part mount). |
| machines/haas-model-import | STEP assembly import, model split by part name, `machine model attach/list/check/remove/split/ship/fetch`, VF-2 and UMC-750 shipped meshes in LFS, bodies measured from Haas's models. | On main (train 7, #60). Trial merge: 8 conflicts, main's side newer in each (STEP `instance_path`, `incomplete_placements`; .lfsconfig also excluding workholding models). | Nothing to merge; ancestor of haas-models-vmc, so it is recorded as merged by that merge. |
| machines/haas-bodies | VF-2 base/column/saddle, UMC-750 base/column, enclosures, way covers (envelopes, cited). | On main (#60); main's parts are the later measured ones. | Nothing to merge (ancestor of haas-models-vmc). |
| machines/display-bodies | `check = false` display-only bodies. | On main (trial merge empty). | Nothing to merge. |
| machines/spinner-u5-620-fit | spinner-u5-620 record, B/C fitted from the RPTU/Spinner dataset log. | On main. One conflict: main has the later fitted tool-change time (5.8 s, cited) where the branch has the 0.001 s placeholder. | Nothing to merge. |
| machines/real-collision | Collision on the bodies' real part geometry (`real_trees`, `collide::check_with`), tests/real_collision.rs. | 0 commits ahead: fully merged. | Nothing to merge. |
| cam/sim-vise-haas | The flange on the VF-2 in the real Haas vise; camsim drawn = checked (1170 → 3); CAM-SIM handoff. | On main (#61 and after). A trial merge would add only a duplicate `SEAT_TOL` (a build error) and an older `powi` in a test. | Not merged (it would break the build and adds nothing). |
| cam/sim-machine | The sim's machine view, VF-2 flange clip, attached models drawn. | On main; every conflict is main's later version (shipped models drawn, `draw_checked`). | Not merged. |
| cam/workholding-haas | Haas Tooling vise models. | 0 commits ahead: fully merged. | Nothing to merge. |
| fix/query-interference-refusal | Interference query refusal. | 0 commits ahead: fully merged. | Nothing to merge. |
| fix/overlap-interference-speed | forge-asm: an interference proven from the meshes needs no exact boolean (6 s → 0.04 s on a thread grown into its nut); `asm_certify` tests. | Not on main; merges clean. | Merged (step 3) after its tests and the gates pass on top of main. |
| bendsim/* (contact-tint, hems, next, next-after-t7, showcase, tools) | 557d0db3c "bendsim contacts: the part against itself (self_collision), on both pieces": the press-brake simulator's part-vs-itself check. | Not on main. | Out of scope (press brake, not CNC machines): not merged here, left for the owner (master's note). |

The only unmerged commit on any origin branch mentioning self-collision is the bendsim one above;
the CNC self-collision sweep is on main (kernel/forge-machine/tests/collide.rs,
`builtin_machines_have_no_self_collision_in_travel`, over the records' envelopes).

## Results

(filled in as the work lands: merges, model clean-up, sweeps, examples, gates)
