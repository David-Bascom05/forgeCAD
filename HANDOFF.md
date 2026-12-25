# Handoff: TOOL-LIFE (tool wear model + tracking)

## What was done (all merged to main via train 4b, merge 65bb85cc; last sha c556269b)
- Taylor tool-life model with cited rows: `kernel/forge-tooling/src/life.rs`, data `kernel/forge-tooling/data/life.toml`
  (Ti-6Al-4V AlTiN high-feed, hardened tool steels face milling, 1045 turning). No row = "not estimated".
- Per-sample damage over the posted path: `kernel/forge-cam/src/life.rs` (`measure`), job report
  `interface/forge-cam-lang/src/life.rs` (`Cam::tool_life`, name-keyed `estimate()` for CAM-UI).
- Entry-load check from cited maker guidance, reported apart from life: `kernel/forge-tooling/src/entry.rs`, `data/entry.toml`.
- Tool instances, calibration, mounts: `kernel/forge-tooling/src/instances.rs`; disk store as a forge-library kind
  `interface/forge-cam-lang/src/toolstore.rs` (`cam/tool-instances/<label>.toml`, user level default);
  mounts `.forgecad/cam-mounts.toml`; CLI `forgecad tool log ...` (`interface/forge-cam-lang/src/toollog.rs`).
- Notes: `research/cam/toollife/model.md`, `validation.md` (honest: not validated by open datasets).

## Branches
- `toollife/model-4b` @ c556269b: merged. `toollife/model` @ 480e8659: superseded (used forge-tooling-builder), can be deleted.
- No open PRs. Nothing unpushed. An uncommitted, unpushed edit (switch `measure` to `resolve::at_arc`) was lost with the old container.

## Next step
Switch `forge_cam::life::measure` to FEEDS-SPEEDS' `forge_tooling::resolve::at_arc` (on main since train 5):
add an optional `chip: Option<&dyn Fn(rpm, fz, th_lo, th_hi, ap) -> (vc, hex, hm)>` param; in
`interface/forge-cam-lang/src/life.rs::measured` build a `resolve::ToolData` (beam/class/preset/generic None)
and call `at_arc(group, &td, rpm, fz, lo, hi, ap, 0.0)` when `lib.group(part.group)` exists. Fixes the missing
sin κ axial thinning for ball/bull tools. Then gates + send sha to the train conductor.

## Waiting on others
- FEEDS-SPEEDS: cited forge-material records for hardened H13/P20/D2/D3 and normalized 1045 (rows stay unmatched until then).
- CAM-UI: builds Tool Life column / life bar / instances window on `estimate()` + mounts file.
- MACHINE-BUILDER: instances tab + dangling tool-id report, after UX-LEAD unfreezes the builder.

## Traps
- Rows match forge-material CANONICAL names only (alias "AISI 1045" resolves to "1045 cold drawn", which must not match the 168–190 HB row).
- No platform libm in kernel crates: use `forge_math::dmath`; no system clock/fs in forge-cam-lang (browser_safe test).
- Never put anything in `cam/tools/` or a non-instance .toml in `cam/tool-instances/` (the catalogs read every *.toml).
- New string lists in toollog.rs need LANG-PROOFS COVERAGE rows (lang_coverage).
- Speed-gate binaries do not link forge-tooling/forge-cam/forge-cam-lang (cargo tree), so bits.txt is unaffected.

## Commands
cargo test -p forge-tooling -p forge-cam -p forge-cam-lang
sh tools/test-wasm.sh -p forge-tooling -p forge-cam -p forge-cam-lang
cargo clippy -p forge-tooling -p forge-cam -p forge-cam-lang -p forge-cli --all-targets -- -D warnings
