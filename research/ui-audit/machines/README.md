# Machine checks in the app: the review set

Taken at 1ebc0463 (code; the shots are committed on top of it) (branch claude/repo-review-mbdrlj-machines), for UX-LEAD's review
(docs/ux/STANDARD.md §10, §11).

- native-*: `FORGE_UI_SHOTS=DIR cargo test --release --test cam_ui -- the_machine_checks_review_shots`
  in interface/forge-render (lavapipe).
- web-*: `FORGE_WEB_SHOTS=DIR node web/tests/machines_shots.cjs OUT` on `NO_MESHES=1 sh web/build.sh OUT`
  (Chromium, software WebGPU).

Each at 1400 x 860, 1600 x 1000 and 1024 x 700, the simulation's Checks tab:

| shot | document | shows |
|---|---|---|
| checked-against | examples/machined/pump_cover_cam.fg (Haas VF-2) | certified, and what against: the Setups chip "certified · 4 known machine gaps", the verdict's "Checked against Haas VF-2's measured bodies · 4 known gaps" (the regions on hover) |
| seat-fix | the same, the vise 5 mm into the table (`at:` z -476.885) | "Not certified: the machine refuses the program (1 problem)", the refusal in words ("the vise's base is 5 mm into the table. Seat it on the table: …"; details on hover), and the fix as a button: "Seat the vise on the table (raises the work offset 5 mm)", the new `at:` on hover |
| collision | examples/machined/sensor_mount_crash_cam.fg (Haas UMC-750) | 2 problems, in words: "the vise's base may reach 25.5 mm into the machine's right trunnion support. Move the work along the table, or turn the vise across" (and its drive, 58.1 mm); "Show on the machine" and "Edit setup op1" |
| collision-on-the-machine | the same, after "Show on the machine" (web: the simulation's `source=machine;machine=1`) | "Posted code on Haas UMC-750", the support drawn hit, the same 2 machine collisions as certification: one per contact, its span marked on the timeline ("in 952 moves") |

Native and web show the same words; the meshes (Git LFS) are fetched in the native run and not in
the web page, so the web view draws the machine from its bodies' parts.
