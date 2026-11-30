# URDF environment: before and after the rename from Robot

The owner's complaint: "it's called Robot but it's URDF, and it feels like a part type rather
than an environment." The fix (research/export/urdf-editor.md §0): nothing says Robot any more,
the old `robot` header is gone (the repository's documents converted, their exports compared
before and after), and the document is a **URDF setup** of its assembly, as CAM's `_cam.fg` is
its part's: `arm.urdf.fg` beside `arm.fg`, listed under the assembly in its browser, made from
the assembly's context menu (New URDF Setup) or by entering the environment, written on its
first save. A showcase, examples/urdf/desk_arm (urdf-editor.md §8).

Native, headless, 1600×1000 at 1× on Mesa lavapipe:

    cd interface/forge-render && FORGE_UI_SHOTS=../../research/ui-audit/urdf/after cargo test --release --test urdf_ui

Web, Chromium with a software WebGPU adapter, on `forgecad web`'s files (`web-*`):

    FORGE_WEB_SHOTS=research/ui-audit/urdf/after node interface/forge-render/web/tests/urdf.cjs OUT

`before/` is main before the change (the same test, its shots `0N-robot-*`); `after/` this
branch's.

| | before | after |
|---|---|---|
| Environments tab | `08-environments-tab.png`: a **Robot** tile in a **Robotics** group | `08-environments-tab.png`: a **URDF** tile (a kinematic-tree icon) in a **URDF** group |
| The assembly's browser | `07-assembly-browser.png`: the parts only; `arm2_robot.fg` nowhere | `10-assembly-browser-with-setup.png`: `arm2.urdf.fg` under the assembly, "URDF · default", a URDF icon |
| Entering on an assembly | wrote `arm2_robot.fg` at once, `robot` first | `09-urdf-new-setup.png`: tab **URDF**, ribbon URDF (Export URDF, Save, Undo) · **Setup** (New URDF Setup) · Drive · Structure · Capture · Exit (**Finish URDF**); "New setup: arm2.urdf.fg is written on the first change or Save"; the Checks' sentence and its Set limits… button; status `URDF · arm2 · … · not saved yet · Finish URDF returns to the assembly` |
| The example's setup | `01-robot-open.png` (`arm2_robot.fg`) | `11-urdf-example-setup.png` (`arm2.urdf.fg`) |
| The rest | `02`–`06-robot-*.png` | `02`–`06-urdf-*.png`: the same panel, its words URDF ("Building the URDF…", "The URDF setup overrides it with …", "this setup's own limits"), negative angles with the minus sign |
| Showcase | (none: the two-bar arm) | `12-desk-arm.png` the assembly in the design; `13-desk-arm-render-studio.png` in Render Studio, its anodised finishes; `14-desk-arm-urdf-joint.png` its setup, the wrist pitch driven, the fingers open |
