# CAM safety refusals in the app: review shots

These shots come from commit e81be013, the code under review. The shots commit adds only this
folder.

- `native/`: `FORGE_UI_SHOTS=DIR cargo test --release --test cam_refusals` (interface/forge-render),
  at 1600 x 1000 and 1024 x 700.
- `web/`: `FORGE_WEB_SHOTS=DIR node web/tests/cam_safety_shots.cjs OUT` (OUT from
  `NO_MESHES=1 sh web/build.sh OUT`), at 1600 x 1000 and 1024 x 700.

| shot | shows |
|---|---|
| cam-refusal-limit | a setup's `clearance: -1` refused in plain words ("op1: Clearance is −1 mm. It must be more than 0 and at most 1000 mm."; code and syntax on hover), its fix "Set clearance to 0.1" and "Show clearance", the statements after it in one line; the Program panel the same; the status "Manufacture · doc_cam.fg · …" |
| cam-refusal-limit-field | Show: the setup's Heights tab, Clearance outlined, the refusal under it |
| cam-refusal-value-field | an op's `step: 0` (BadValue): the op's field outlined; its fix "Use the default step" |
| cam-refusal-wcs, -field | three setups in one program on G54 (SameWorkOffset): "Use G55 for opj", the Work offset field outlined |
| cam-setup-stop, -dialog | after the fixes: a later setup's details and dialog show its own work offset (editable) and the program stop (M00) before it |
