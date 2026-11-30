# Machine checks on the makers' meshes: the review set

Taken at e18dc8c9 (code; the shots are committed on top of it), branch
claude/repo-review-mbdrlj-machines-meshes, for UX-LEAD's review (docs/ux/STANDARD.md §10, §11).
The same four scenes as research/ui-audit/machines (PR #109), now checked on Haas's meshes:

- native-machines-*: the meshes downloaded (Git LFS). Each body is checked on its mesh, every
  triangle grown by how far Haas's real surface may lie from it, and drawn from it. The verdict
  says "Checked against Haas VF-2's meshes (each grown 6.3 mm for their facets)" and the Setups
  chip "certified". 6.3 mm is real, the VF-2 table's and saddle's bound, measured against
  Haas's own file: the farthest a sample of Haas's surface lies outside the shipped mesh (2.8 mm
  on the table), plus the 2 mm the samples are apart and the 1.4 mm the file's own facets may
  stray from the true surface. The UMC-750's, measured at 1 mm, are 2.8 to 5.4 mm.
- native-envelopes-machines-*: the same app with the three machines' meshes absent (a clone
  without LFS, as in CI). Each body is checked on its containing envelope and drawn as those
  boxes. The verdict says "… containing envelopes (meshes not here)", the Setups chip
  "certified · on envelopes" (words on hover), and a warning names the machine and the
  command that gets its meshes.
- web-machines-*: the web page, which ships no meshes, so the envelopes, as above.

`FORGE_UI_SHOTS=DIR cargo test --release --test cam_ui -- the_machine_checks_review_shots` in
interface/forge-render (lavapipe); `FORGE_WEB_SHOTS=DIR node web/tests/machines_shots.cjs OUT`
on `NO_MESHES=1 sh web/build.sh OUT`. Each at 1400 x 860, 1600 x 1000 and 1024 x 700.

| shot | document | shows |
|---|---|---|
| checked-against | pump_cover_cam.fg (Haas VF-2) | certified; what it was checked on; no known gaps left (PR #109's "4 known machine gaps" are gone: the envelopes hold Haas's model) |
| seat-fix | the same, the vise 5 mm into the table | refused, the fix as a button, as in PR #109 |
| collision | sensor_mount_crash_cam.fg (Haas UMC-750) | refused: the vise's base and drive into the right trunnion support, now by how far on the meshes (23.7 and 35 mm) or on the envelopes (21.5 and 34.1 mm) |
| collision-on-the-machine | the same, after "Show on the machine" | the posted code on the UMC-750, the support drawn hit (as its mesh, or its envelope boxes) |
