# Machine checks in the app: the review set

Taken at 9208d79d (branch claude/repo-review-mbdrlj-machines), for UX-LEAD's review
(docs/ux/STANDARD.md §10, §11).

- native-*: `FORGE_UI_SHOTS=DIR cargo test --release --test cam_ui -- the_machine_checks_review_shots`
  in interface/forge-render (lavapipe).
- web-*: `FORGE_WEB_SHOTS=DIR node web/tests/machines_shots.cjs OUT` on `NO_MESHES=1 sh web/build.sh OUT`
  (Chromium, software WebGPU).

Each at 1400 x 860, 1600 x 1000 and 1024 x 700, the simulation's Checks tab:

| shot | document | shows |
|---|---|---|
| checked-against | examples/machined/pump_cover_cam.fg (Haas VF-2) | certified, and what against: the Setups chip "certified · 4 known machine gaps", the verdict's "Checked against haas-vf-2's measured bodies · 4 known gaps" (the regions on hover) |
| seat-fix | the same, the vise 5 mm into the table (`at:` z -476.885) | "Not certified: the machine refuses the program", the refusal, and the fix as a button: "Seat the workholding on the table (at: -381, -211.6, -471.885)" |
| collision | examples/machined/sensor_mount_crash_cam.fg (Haas UMC-750) | the machine collision named (the vise's base and drive into the right-hand trunnion support), "Show on the machine" and "Edit setup op1" |
| collision-on-the-machine | the same, after "Show on the machine" (web: the simulation's `source=machine;machine=1`) | the posted code on the UMC-750, the support drawn hit, the contacts listed |

Native and web show the same words; the meshes (Git LFS) are fetched in the native run and not in
the web page, so the web view draws the machine from its bodies' parts.
