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
| fix/overlap-interference-speed | forge-asm: an interference proven from the meshes needs no exact boolean (6 s → 0.04 s on a thread grown into its nut); `asm_certify` tests. | Not on main; merges clean. | Left out. It is an assembly's interference check, not a machine's collision, and its own measurements show the unedited assemblies built slower (joints.fg +0.47%, post_kit.fg +1.1%, hinge_pin.fg +0.2%: the certificate tried on touching pairs), over the speed rule's 0.25%. Needs a cheaper trigger, or the owner's call on the trade, before it lands. |
| bendsim/* (contact-tint, hems, next, next-after-t7, showcase, tools) | 557d0db3c "bendsim contacts: the part against itself (self_collision), on both pieces": the press-brake simulator's part-vs-itself check. | Not on main. | Out of scope (press brake, not CNC machines): not merged here, left for the owner (master's note). |

The only unmerged commit on any origin branch mentioning self-collision is the bendsim one above;
the CNC self-collision sweep is on main (kernel/forge-machine/tests/collide.rs,
`builtin_machines_have_no_self_collision_in_travel`, over the records' envelopes).

## Results

### Merged

- machines/haas-models-vmc (9d6087d0): the 11 Haas VMCs from Haas's models. Its tables were 1 mm
  under their part mount's datum (the generator's margin shrink, which main had fixed by hand in
  50a492c2): each now has its top on the datum, and tools/machines/haas.py generates that, so
  rerunning it reproduces every committed Haas record and part (it did not before: main's datum
  fix existed only in the `.fg` files).

### Models cleaned up (d850b00c)

- Layout: `kernel/forge-machine/data/models/<maker>/<machine>/` (13 Haas machines), meshes in
  Git LFS; each `models.toml` is now plain text (not LFS), so every clone and CI checks the index.
- Every index complete (forge-machine-builder tests/shipped_models.rs): every mesh listed, every
  listed body in the record, its Haas source file named. Sources: research/machines/model-sources.md.
- Every part `.fg` builds valid and lies in its envelope (forge-machine-lang tests/parts.rs, over
  every built-in), each part mount's datum is its real part's top (tests/datum.rs).
- Drawn = checked: each shipped table's drawn mesh has its top on the part mount's datum (to
  models::TOL) and lies inside its checked body. Where another checked body's mesh reaches past
  its body, the overhang is pinned (it can only shrink). Those are follow-ups for the records'
  owner:
  - heads (every VMC): Haas's head model is the whole Z casting and spindle; the records check
    the housing over the nose. Near the work this is the drive keys 9 to 11 mm below the nose face
    (VF-2, UMC-750, VF-5/40); the rest is the casting 400 to 850 mm above it;
  - the VF-2's saddle (its X way covers, 693 mm) and base (196 mm), and the UMC-750's base
    castings, cradle (48 mm), platter (33 mm, the drive below it), support-r (31 mm).
- Fixed: the VF-2's checked saddle and base estimates were centred at x 0, but Haas's model, and
  the record's own column, put them at the X travel's middle (x 381). Moving them cut the drawn
  overhang from 1074 to 693 mm (saddle) and from 342 to 196 mm (base). Every collision test still
  passes.
- Removed: the VF-5/40's `saddle`, a 20 mm stand-in box (Haas's model has no saddle part to
  measure), with its part and digest row.
- Self-collision: the envelope sweep over every built-in (kernel/forge-machine tests/collide.rs)
  passes as before, and is extended to the real parts of every machine with a shipped model
  (forge-machine-lang tests/real_self_collision.rs). A pair the envelopes prove clear is clear on
  the parts inside them; each pair they find meeting is checked on the parts at that pose. Only
  the UMC-750's head against its tilted cradle and platter remains, at the ends of travel: not
  proven clear on Haas's measured parts, pinned. Sweeping the real parts through the trunnion's
  whole travel took over 20 minutes, so the test checks the pose instead.

### Real collision in certification (22d04245)

`forgecad cam` never ran the machine collision check: only the app's simulation did. So a VF-2
plan with the vise 30 mm into the table certified in full. A setup placed with `at:` on a
forge-machine machine now has its posted program played on the machine's real parts, against
the tool, the holder, the workholding and the stock (machine_collision, G5):
- a contact refuses the program (`MachineCollision`, with the line, the bodies and a fix);
- a workholding base into the table refuses it (`WorkholdingOffTable`, with the `at:` that seats
  it);
- a workholding above the table is a warning, with the same fix;
- a `grbl` program (tool lengths set by hand) is not played, and the reply says so;
- a check that outruns its span budget stops and says which lines it did not check;
- a machine whose meshes are not downloaded is named in a warning, with the fetch command.
  Nothing checked depends on the meshes.

Every existing example keeps its exit code and its program. The forge-cam-lang suite passes in
full, kept programs included. Cost: the check plays every move against the machine. bracket_cam
went from 0.5 s to 1.9 s and mold_core_cam from 3.9 s to about 8.5 s; the budget caps the
worst case (a GRBL flange ran for minutes before it existed).

### Examples (3-axis; docs/cam.md "On real machines"; forge-cam-lang tests/real_machines.rs)

| plan | machine | result |
|---|---|---|
| pump_cover_cam.fg | haas-vf-2, haas-vise-05-0404 | certified in full |
| clamp_bar_cam.fg | haas-mini-mill, haas-vise-05-0405 | certified in full |
| sensor_mount_crash_cam.fg | haas-umc-750 (B0 C0), vise along Y, 80 mm off centre | refused: the vise's drive end into support-r, with the fix |
| sensor_mount_cam.fg | haas-umc-750 (B0 C0), vise across X, centred | certified in full |

The TM-1 was tried for the second example and dropped: it has no tool changer, so a program
with M6 cannot be played on it, and the check would only be reported as not run.

On the real parts (trees) the check proves clearances but never a definite hit: a box against a
part's mesh that it cannot prove clear is "not proven clear, by up to N mm", and certification
refuses it as it refuses any unproven check. The crash example's contact is of that kind: its
drive box overlaps the support's real part by up to 58 mm.


### Honest certification, and the meshes as collision geometry (next)

The owner asked that the realistic models be the collision geometry. Where this stands:

- What certification collides against today: each checked body's `.fg` part, the box Haas's
  model was measured to, compiled to its exact faces (`real_trees`). Nothing comes from the
  meshes. Those parts do not hold everything Haas's model has, so certification now says so:
  per placed setup, "checked against `haas-vf-2`'s measured bodies; known uncontained machine
  regions (...): base (up to 197 mm outside), column (53), head (9.3), saddle (693)". This is
  in the CLI text, in JSON `machines[]`, in the app's Setups chip ("certified · 4 known machine
  gaps", the regions on hover) and in the simulation's Checks. The regions are each shipped
  index's ledger (`uncontained`, `outside`: `forgecad machine model ledger`; plain text, so known
  without the meshes). A plan whose tool, holder or workholding comes near one is warned of.
- The app offers the fixes: "Seat the workholding on the table (at: ...)" applies the offset
  that seats it, and "Edit setup" opens the setup on a machine collision. GUI tests:
  forge-render tests/cam_ui.rs (`a_real_machine_plan_says_what_it_was_checked_against`,
  `a_vise_into_the_table_offers_the_offset_that_seats_it`,
  `a_machine_collision_is_shown_with_its_bodies_and_the_setup_to_edit`), on lavapipe.
- Found on the way: the vise's own `base` piece was read as the machine's `base` (contacts carry
  names only), so the crash plan's vise base into the trunnion support was reported as the
  machine's own possible contact (a warning). The workholding's pieces are now named by device
  (`haas-vise-05-0404 base`), and that contact correctly refuses the plan too.
- The meshes as collision geometry are the follow-up PR. `forgecad machine model sag` (with
  `tools/machines/import_haas.py --sag` on the archives of the haas-3d-models branch, never
  committed) measures how far each body's real surface may lie from its mesh. Its first result,
  the VF-2 at a 20 mm step: table, column and saddle within the step, base 57 mm, head 854 mm.
  The shipped meshes were cut before main's STEP reader learned to place more assembly uses,
  so they miss real parts of Haas's machines. The follow-up re-ships all 13 machines with
  today's reader, measures the sag on them, builds multi-box envelopes that hold mesh plus sag
  (one hull box would engulf the UMC-750's work zone), and takes the meshes as host-supplied
  data in the collision check (so native = wasm). Then it re-pins, re-checks every example and
  lists what flips, with why.


## Follow-up: the meshes as the collision geometry

On branch `claude/repo-review-mbdrlj-machines-meshes`, stacked on the PR above.

### Re-shipped with today's STEP reader (all 13)

`tools/machines/import_haas.py` re-run on Haas's archives (the haas-3d-models branch, read in
scratch only, nothing of them committed). Every body's mesh compared before and after
(triangles, bounding box):
- **VF-2 head**: 25,022 to 39,890 triangles, its box 802 mm larger. The old reader left out
  assembly uses it could not place: the Z casting above the spindle housing. That was the 854 mm
  sag.
- **VF-2 enclosure** (+6,336 triangles, 2 mm) and **UMC-750 enclosure** (+685, 369 mm): display
  only, never checked.
- Every other body of every machine: the same box to the 0.1 mm. 0 to 8 triangles differ in 12
  of them (the reader's rounding through the 3 mm decimation).
- The UMC-750's archive name in import_haas.py was mistyped (`rpm_` for `rpl_`), so a re-run
  could not find it. Fixed. A ship now also writes each body's ledger, so a re-run reproduces
  the committed index.
- **Decimation losses put back.** A ship now restores every triangle of Haas's model with a
  corner more than two cells from the decimated mesh, exactly as it was. That is a part the
  3 mm decimation folded away: 6 triangles of the VF-2's base, 57 mm inside its Y-axis pocket,
  and 196 of its head. No other machine had one: its farthest sample was within 4 mm.

### Sag (`forgecad machine model sag`, every checked body, 2 mm step)

A body's sag is the farthest a sample of Haas's own tessellation lies outside the shipped mesh's
solid, plus the step and the tessellation's chord. A sample inside the solid counts as on it, by
parity along three axes (a part within a casting: it is reached only through the surface). The
samples are made on the fly (the largest, the TM-2's table, is 4.8 billion).

| machine | bodies: sag (mm) |
|---|---|
| VF-2 | base 5.8, column 5.6, head 6.0, saddle 6.3, table 6.3 |
| UMC-750 | base 7.3, column 6.1, cradle 5.1, head 5.7, platter 4.8, support-r 5.1 |
| VF-1 | head 5.9, table 4.8 |
| VF-3 | head 6.1, table 5.4 |
| VF-4 | head 6.2, table 5.5 |
| VF-5/40 | head 4.6, table 5.6 |
| VF-2YT | head 5.7, table 5.1 |
| Mini Mill | head 5.6, table 7.1 |
| TM-1 | head 5.3, table 5.3 |
| TM-2 | head 5.0, table 5.8 |
| DM-1 | head 5.8, table 4.8 |
| DM-2, DT-2 | head 5.8, table 5.0 |

### Envelopes, and the records' bodies

- `forgecad machine model envelope` turns each checked body's mesh, grown by its sag, into
  boxes. It voxelizes at 5 mm: every cell within the sag plus half a cell of a sample. It fills
  the inside: whatever the outside cannot reach, plus parity columns for a mesh left open. It
  merges the cells into boxes and cuts the body carrying the part mount at the datum (its real
  top). That makes 44,349 boxes over the 13 machines (the UMC-750's base alone is 9,940).
- tools/machines/haas.py writes these into the records:
  - each body's `envelope`: those boxes, checked as a solid tree;
  - its primitives: their coarse hull, at most 32 boxes;
  - its `.fg` part: the hull, each box 1 mm in, the table's top on its datum.
- The VF-5/40's head is left on its measured part. Haas's VF-5/40 model has the spindle
  cartridge (z 720 to 880 at home) and none of the head casting above it, as it has no saddle.
  The ledger still names it (10.7 mm). Every other ledger is now empty: the checked bodies hold
  Haas's machines.

### The check

- `forge_machine_lang::collision_trees` gives each checked body its geometry:
  - **with the host's mesh**: each triangle's box grown by the sag, with the envelope as fill
    for the inside test (a decimated mesh's own parity is not relied on);
  - **without**: the envelope;
  - **a body forgecad ships no model of**: its part, as before.
- A host supplies meshes with `supply_meshes`. Natively they are the downloaded files; on the
  web, those the page fetches. The check reads no file, so native = wasm on the same bytes.
- Certification says what each machine was checked on: "meshes, each grown 6.3 mm
  to hold the real surface between their facets" or "containing envelopes (… the meshes are not here)". JSON gives the per-body
  `geometry`. The app's Setups chip reads "certified · on envelopes" when a setup was checked
  without the meshes.
- Speed: a pair with real geometry is proven once over its joints' whole travel, or else over
  joint-space cells (25 mm, 5°), each cached per process. The primitives are tried before the
  trees. The examples certify in 2 to 9 s. The VF-2 flange takes 1.9 s (0.9 s on the old parts).
- A pair is `apart` (not checked per job) only where proven apart over the whole travel of the
  joints between them, and each cites how (`apart.A.B`):
  - on their envelopes (forge-machine `collide::prove_apart`): the VF-2's table against its base
    and column, its saddle against its column; the UMC-750's head against its base and left
    support, its platter against its base and both supports;
  - on Haas's meshes grown by their sag, where the envelopes are too padded to prove it
    (`forgecad machine model apart`, forge-machine-lang `apart`): the UMC-750's cradle against
    its base, over B −35° to 120°, at least 1.11 mm beyond the 1 mm clearance (nearest 5.49 mm,
    at B −11.4°). The record cites the two meshes' hashes (`apart_meshes`); each shipped index
    carries its meshes' hashes. Where they differ from the shipped ones (or from the bytes a host
    supplies), the proof does not stand: the pair is checked per job, with a warning.
  - The fast proofs are re-proven by forge-machine-lang tests/real_self_collision.rs. The slow
    ones (head/base 5 s, platter/base 149 s, platter/right support 7 s, cradle/base on meshes
    11 s) by tests/apart_proofs.rs, the slow proof job (.github/workflows/machine-proofs.yml:
    nightly, on main, by hand), which fetches only the two cited meshes from LFS.
- The UMC-750's base model is split where it bears the cradle: its left trunnion support is its
  own body, cut from Haas's base at the support's inner face. No body ignores the base.

### What flipped

Every example on real machines gives the same result on the meshes and on the envelopes
(forge-cam-lang tests/real_machines.rs, tests/real_machines_envelopes.rs):

| plan | before | now |
|---|---|---|
| pump_cover_cam.fg | certified in full | certified in full |
| clamp_bar_cam.fg | certified in full | certified in full |
| sensor_mount_cam.fg | certified in full | certified in full |
| sensor_mount_crash_cam.fg | refused | refused (the vise's base and drive into the right trunnion support) |

The rest of the forge-cam-lang suite keeps every result, and the kernel's posted jobs on the
VF-2 and UMC-750 stay clear.

Two answers did change:
- **The T-slot plunge.** A 6 mm tool 5 mm down the VF-2 table's 16 mm T-slot, 5 mm from each
  wall, was proven clear on the old measured table, which was taken as exact. It is now
  not proven clear. The table's sag is 6.3 mm (2 of it the sampling step, 1.4 the chord), so
  nothing we know of Haas's table proves 5 mm there. This is stricter, and right for what is
  known.
- **The UMC-750's own pairs.** Its head against its tilted cradle and platter at the ends of
  travel (a Near on the old parts, pinned) is clear on the envelopes at the poses checked. The
  record still cites its crash zones unknown.

Not done here: the sweep-diff digest (verify/forge-exact/fuzz/tests/sweep-diff.digest) needs
rows for the regenerated Haas parts. Their verdicts come from the Lean reference (`lake
build`), which is not in this container, so the rows are left for a run that has it.
