# Handoff: URDF (URDF export, robot editor, Robot environment)

All of this session's work is merged on main. Nothing is unpushed.

## What was done
- `export F urdf`: parts and assemblies to URDF (`interface/forge-urdf`; design in
  research/export/urdf.md). Closed loops are refused with typed errors and `cut J` fixes.
  Missing effort/velocity is refused (`--placeholder-limits` to opt in). Output is
  deterministic, and native and wasm32 are bit-identical.
- Robot editor: a robot document linked to the part or assembly, with persistent overrides,
  reset-to-linked, conflict reports and an unlinked/import mode (`forgecad import X.urdf`).
  Design in research/export/urdf-editor.md.
- Robot environment in forge-render on the Environments framework
  (`shell/env/robot.rs` delegates to `shell/robot/`). UX-LEAD OK'd it. Pictures are in
  research/export/urdf-ui/.
- forge-lang keeps only `kin.rs` (the assembly's kin hook) and `robot.rs` (its word lists).
  The rest lives in forge-urdf, out of the speed gate's crate.
- Speed: `build::lineage`'s face search is allocation-free and matches the new face's surface
  kind once (`first_on`). It was the gate of record for train 5: −0.0324%, bits identical.

## Branches (all merged; delete when convenient)
- claude/urdf-robot @1406438e: its tree equals train 5's squash bdf6cd73, which is on main.
- claude/lineage-speed @03469aa4: in train 4b, on main.
- claude/lineage-heatsink @9e57059c: in train 5 (5589bac8), on main.

## Where I stopped / next step
- Not done: the realistic look on the robot's links (UX-LEAD item 7). The plan:
  1. Add `material: Option<String>` to `forge_urdf::ViewGeo`, filled from `Visual.material.0`.
  2. When `robot_tick` places the parts, set each placement's tint from
     `studio::appearance::Appearances::builtin().viewport_tint(None, Some(material), None)`,
     then call `renderer.set_tints`.
  3. Put the part colours back on Finish (`part_colours()`).
  This was never committed. Main has moved since (forge-urdf now has ik/sim/setup, and the
  document is `arm.urdf.fg`), so re-check the names first.

## Traps
- A `lineage` change that allocates moves the heap the kernel's regen runs on, and pushes
  other parts over band. Keep that loop allocation-free.
- Band against the base you actually merged (the train head), not main, when on a train.
- `cargo fmt` reformats files you didn't touch (cam/*, forge-lang tests, lib.rs order).
  Restore them before committing.
- Headless/web shots: an idle web page draws no frames, so don't wait on frame counts.
  Compute view-dependent labels after the framing in the same tick.
- The exact gate's counts depend on path length and env: use tools/speed/gate.sh itself, or
  env -i + setarch -R + fixedrandom + equal-length dirs.

## Commands
    GATE_COUNTER=callgrind CARGO_TARGET_DIR=<own dir> sh tools/speed/gate.sh  (base and branch, then band.py)
    cd interface/forge-render && FORGE_UI_SHOTS=DIR cargo test --test robot_ui
    NO_MESHES=1 sh web/build.sh OUT && FORGE_WEB_SHOTS=DIR node web/tests/robot_shots.cjs OUT
    CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0 cargo test -p forge-urdf -p forge-lang -p forge-cli
