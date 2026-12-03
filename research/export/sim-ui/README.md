# Move Tool and the SDF and MJCF exports: the UX shot set

The URDF environment's Move Tool (inverse kinematics) and its SDF and MJCF exports, for the UX
lead's review (docs/ux/STANDARD.md §11).

- Native: `FORGE_UI_SHOTS=research/export/sim-ui/shots cargo test --test urdf_reach shots`
  (interface/forge-render), at the three standard sizes (1400 × 860, 1600 × 1000, 1024 × 700).
- Web: `FORGE_WEB_SHOTS=research/export/sim-ui/shots node web/tests/urdf_shots.cjs OUT`.

| shot | what it shows |
|---|---|
| `move-tool-reached-*` | Move Tool on: the target 40, -30, 20 mm from the tool, reached. The ring is green; the sheet says Reached, how far off, the conditioning and the spare freedoms |
| `move-tool-out-of-reach-*` | A target the arm cannot reach. The ring is red, the arm points at it, and the sheet says Not reachable: OutOfReach, the distance and the reach |
| `export-sdf-refused-*` | Export SDF on the setup with its effort and velocity taken out: the refusal in the sheet with its fixes, and Set limits… |
