# Path-filter audit of .github/workflows

On 2026-11-30, #79 added a part (`research/ui-audit/sketch-ortho/plate.fg`) that forge-exact's
sweep-diff reads, but forge-exact's path filter didn't cover it, so the check never ran and main
went red. This audit checked every path-filtered workflow against what its jobs actually read.
It covered Cargo path-dependency closures, Lean `require` paths, and tests that walk the repository.

Fixes, each a coverage-only change with a dry run over the last 20 merges:

| PR | workflow | definite gap closed |
|---|---|---|
| #116 | forge-exact | every `*.fg`, `*.step`, `*.stp`; forge-exact-fuzz's crates outside kernel/; cargo globals |
| #117 | determinism | `examples/**`; forge-det's crates outside kernel/; `tools/wasi-run.mjs` |
| #118 | aeneas | `verify/winding2d/**` |
| #119 | forge-cam | kept-programs' whole closure: `kernel/**` and ten interface crates; cargo globals |
| #120 | forge-machine | `verify/forge-cam`'s lakefile, manifest and toolchain |
| #121 | ieee754 | `verify/aeneas/bridge/**` |
| #122 | lean | `**/*.fg` (parse_diff's every_fg_file), `verify/ieee754/**`, `tests/ll1/**` |
| #123 | node-mutation | the fillet pipeline round_node builds; cargo globals |
| #124 | sheet-lean | `examples/**/*.fg`, `parts/sheet/**`, forge-sheet-core, forge-lang src; cargo globals |
| this file's PR | the "maybe" items below | `tools/ci/lake-cache.py` in each Lake-cached workflow; cargo globals where Rust builds; ieee754's forge-math closure, lean's spline_diff inputs (forge-geom, forge-math, forge-lang build inputs), poly4-oracle's forge-lang dev-dependency closure, sheet-lean's `kernel/**` |

Rule: a check's path filter lists everything its jobs read. When a job gains an input (a new
`require`, a crate dependency, a test that walks a directory), its filter gains it in the same change.

The audit as written follows. "scratchpad" refers to the auditor's working copy.

---

# Path-filter audit of .github/workflows (origin/main)

Method: every workflow read from `git show origin/main:` (tree extracted with `git archive origin/main`
into scratchpad/main). Cargo closures from `cargo metadata --offline` on that tree: the root package's
normal, build and dev deps, then only normal and build deps further down, all targets
(scratchpad/clos.py). Lean closures: recursive `[[require]] path =` / `require .. from` in lakefiles
(scratchpad/lclos.py). Repo-walking tests found by grepping test sources for read_dir, read_to_string and
CARGO_MANIFEST_DIR.

Skipped as requested: determinism.yml, forge-exact.yml. No paths filter (so not affected): clippy,
data-guard, model-licences, platforms, removed-checks, train-gates, wasm, web.

Gap that every Lake-cached workflow shares: `python3 tools/ci/lake-cache.py` is run by aeneas (l.114),
forge-bool-core-proof (l.56), forge-bool-fallback (l.46), forge-cam (l.63), forge-curved (l.41),
ieee754 (l.44, l.89), lean-mesh-files (l.42), lean (l.39, l.122) and sheet-lean (l.41). No filter
lists `tools/ci/**`. This is a MAYBE: the script only sets the cache key and paths, and Lake checks
whatever it restores. Still, a broken edit to the script fails the step, and none of these
workflows would run on that edit. Proposed fix: add `"tools/ci/lake-cache.py"` to each of them.

Cargo globals (`Cargo.lock`, `Cargo.toml`, `rust-toolchain.toml`, `.cargo/**`): none of the cargo-running
workflows below lists any of them. MAYBE for each one: `--locked` reads Cargo.lock; the root
Cargo.toml supplies workspace-inherited fields, lints and profiles; rust-toolchain.toml picks rustc;
and .cargo/config.toml sets `-C target-cpu=x86-64-v3` rustflags, which feed the float results.

---

## aeneas.yml

| | |
|---|---|
| Filter | kernel/**, verify/aeneas/**, verify/ieee754/**, tools/aeneas/**, research/kernel-audit/float-verification/**, research/spline-loops/fp/**, verify/forge-exact/**, verify/forge-machine/**, verify/forge-cam/**, verify/forge-topo-check/**, verify/sheet/**, self |
| Jobs | `tools/aeneas/translate.sh --all --check` (l.76): Charon runs `cargo --release` in kernel/$crate for each verify/aeneas/*/translate.conf (translate.sh:42,61,69-72). Translated crates: forge-bool, -bool-core, -geom, -machine-core, -math, -mesh, -sheet-core, -topo, -weld. Their Cargo closures are all inside kernel/. Then `lake build` in each verify/aeneas/*/lean (l.130), and lake-cache.py (l.114). |
| Lean closure | bridge, ieee754, research/kernel-audit/float-verification/lean, research/spline-loops/fp, verify/forge-exact, verify/forge-machine, verify/forge-cam, verify/forge-topo-check/lean, verify/sheet, **verify/winding2d** |
| Missing (definite) | `verify/winding2d/**`: verify/aeneas/forge-sheet-core/lean/lakefile.toml:14 `path = "../../../sheet"`, and verify/sheet/lakefile.toml:33-34 `name = "winding2d"`, `path = "../winding2d"` |
| Missing (maybe) | tools/ci/lake-cache.py; Cargo.toml, Cargo.lock, .cargo/** (Charon's cargo build of workspace members: inherited fields and lints, rustflags). rust-toolchain.toml is not needed: translate.sh:70 overrides it with RUSTUP_TOOLCHAIN=$TC. |
| Propose | `"verify/winding2d/**"`, `"tools/ci/lake-cache.py"`; optionally `"Cargo.toml"`, `"Cargo.lock"`, `".cargo/**"` |

## forge-bool-core-proof.yml

| | |
|---|---|
| Filter | kernel/forge-bool-core/**, verify/aeneas/forge-bool-core/**, verify/forge-exact/**, self |
| Jobs | lake build verify/aeneas/forge-bool-core/lean, plus lake-cache.py (l.56). No cargo. |
| Lean closure | verify/aeneas/forge-bool-core/lean, verify/forge-exact (both covered) |
| Missing (definite) | none |
| Missing (maybe) | tools/ci/lake-cache.py |

## forge-bool-fallback.yml

| | |
|---|---|
| Filter | verify/forge-bool-fallback/**, self |
| Jobs | lake build and the axiom report in verify/forge-bool-fallback, plus lake-cache.py (l.46) |
| Lean closure | itself only |
| Missing (definite) | none |
| Missing (maybe) | tools/ci/lake-cache.py |

## forge-bool-proof.yml

| | |
|---|---|
| Filter | verify/forge-bool-proof/**, verify/forge-curved/**, verify/forge-exact/**, verify/aeneas/forge-bool-core/lean/**, self |
| Jobs | lake build verify/forge-bool-proof. No lake-cache.py, no cargo. |
| Lean closure | forge-bool-proof, forge-curved, forge-exact, aeneas/forge-bool-core/lean (all covered) |
| Missing | none |

## forge-curved.yml

| | |
|---|---|
| Filter | verify/forge-curved/**, verify/forge-exact/**, verify/aeneas/forge-bool-core/lean/**, self |
| Lean closure | forge-curved, aeneas/forge-bool-core/lean, forge-exact (all covered) |
| Missing (definite) | none |
| Missing (maybe) | tools/ci/lake-cache.py (l.41) |

## forge-cam.yml  (largest gap)

| | |
|---|---|
| Filter | verify/forge-cam/**, kernel/forge-cam*/**, kernel/forge-tooling/**, kernel/forge-post/**, kernel/forge-machine/**, interface/forge-cam-lang/**, examples/machined/**, self |
| Jobs | (a) kept-programs: `cargo test --release --locked -p forge-cam-lang --test tracked_nc` (l.31). The test runs every tracked examples/machined/*_cam.fg through `forge_cam_lang::run` and compares the output byte for byte with the kept .nc (interface/forge-cam-lang/tests/tracked_nc.rs:14-35). That means the whole CAM, geometry and part-evaluation stack. (b) proofs: lake build verify/forge-cam and lake-cache.py (l.63). (c) L6: `cargo run -p forge-cam-geom --example oracle_segseg` (l.96, l.100). |
| Cargo closure, forge-cam-lang | interface/: forge-agent, forge-cam-lang, forge-history, forge-keep, forge-lang, forge-library, forge-machine-builder, forge-machine-lang, forge-turn-lang, forge-units, forge-workholding-builder. kernel/: forge-alloc, -asm, -bb, -bool, -brake, -cam, -cam-3d, -cam-geom, -dirs, -draw, -dwg, -font, -geom, -git, -gpu, -harness, -machine, -machine-core, -material, -math, -memo, -mesh, -model, -num, -num-core, -ops, -par, -post, -sheet, -sheet-core, -simplify, -sketch, -step, -thermo, -tooling, -topo, -turn, -vendor, -weld, -workholding |
| Cargo closure, forge-cam-geom | kernel/forge-alloc, -cam-geom, -math, -num, -num-core, -par |
| Missing (definite) | kernel/forge-{alloc,asm,bb,bool,brake,dirs,draw,dwg,font,geom,git,gpu,harness,machine-core,material,math,memo,mesh,model,num,num-core,ops,par,sheet,sheet-core,simplify,sketch,step,thermo,topo,turn,vendor,weld,workholding}/**. interface/forge-{agent,history,keep,lang,library,machine-builder,machine-lang,turn-lang,units,workholding-builder}/**. All of these feed the posted programs that tracked_nc compares byte for byte (for example the part's geometry, `material: "6061-T6"`, and `vise(...)` from forge-workholding). forge-math, forge-num, forge-num-core, forge-par and forge-alloc also feed L6. |
| Missing (maybe) | Cargo.lock (`--locked`), Cargo.toml, rust-toolchain.toml, .cargo/**; tools/ci/lake-cache.py |
| Note | The header (l.6-7) justifies the narrow crate list for the proofs only. The kept-programs job was added later and reads far more. |
| Propose | `"kernel/**"` (replaces the five kernel globs), the ten interface dirs above (or `"interface/**"` minus forge-render/forge-speech/forge-cli), `"Cargo.lock"`, `"Cargo.toml"`, `"rust-toolchain.toml"`, `".cargo/**"`, `"tools/ci/lake-cache.py"` |

## forge-machine.yml

| | |
|---|---|
| Filter | verify/forge-machine/**, verify/forge-cam/ForgeCam/Post.lean, verify/aeneas/forge-machine-core/**, kernel/forge-machine-core/**, self |
| Jobs | `lake build` in verify/forge-machine and in verify/aeneas/forge-machine-core/lean. Both use `packagesDir = ../forge-cam/.lake/packages` (verify/forge-machine/lakefile.toml:5), which `lake exe cache get` fills **inside verify/forge-cam** (l.47, l.85). The elan and Mathlib cache keys hash verify/forge-cam/lean-toolchain, lakefile.toml and lake-manifest.json. |
| Lean closure | forge-machine → `path = "../forge-cam"` (lakefile.toml:20). Only ForgeCam.Post is imported, and it imports only Mathlib. |
| Missing (definite) | `verify/forge-cam/lakefile.toml`, `verify/forge-cam/lake-manifest.json`, `verify/forge-cam/lean-toolchain`. Lake loads the required package's lakefile and manifest, and the shared Mathlib that both jobs compile against comes from forge-cam's manifest and toolchain. A Mathlib bump in forge-cam alone does not run this workflow. |
| Missing (maybe) | none further (other ForgeCam modules are not imported) |
| Propose | add those three files (or `"verify/forge-cam/**"`) |

## ieee754.yml

| | |
|---|---|
| Filter | verify/ieee754/**, research/kernel-audit/float-verification/**, kernel/forge-math/src/predicates.rs, self |
| Jobs | model: lake build verify/ieee754, then `cargo run` in verify/ieee754/check (l.66, its own workspace with no path deps). kernel-predicates: lake build research/kernel-audit/float-verification/lean, then `cargo test --release` in .../predicates (l.108), whose dev-dep is `forge-math = { path = "../../../../kernel/forge-math" }` (predicates/Cargo.toml:17). lake-cache.py runs at l.44 and l.89. |
| Lean closure | float-verification/lean → verify/ieee754 and **verify/aeneas/bridge** (float-verification/lean/lakefile.toml:25) |
| Missing (definite) | `verify/aeneas/bridge/**` (lakefile.toml:25 above) |
| Missing (maybe) | kernel/forge-math/** beyond predicates.rs, plus forge-num-core, forge-par and forge-alloc: compile closure of the dev-dep. predicates.rs:25 uses `crate::{Point2, Vec2, Vec3}`, and the test builds `forge_math::Point2` (predicates/src/lib.rs:483). The narrow filter matches the header's intent ("equals kernel/forge-math's predicates"), so this is compile-only. Also Cargo.toml at the root (forge-math's `version.workspace` and `[lints] workspace`), rust-toolchain.toml and .cargo/config.toml: rustup and cargo search upward from both crate dirs, and the `-C target-cpu` rustflags apply to the CPU comparison. Also tools/ci/lake-cache.py. |
| Propose | `"verify/aeneas/bridge/**"`; optionally `"kernel/forge-math/**"`, `"rust-toolchain.toml"`, `".cargo/**"`, `"Cargo.toml"`, `"tools/ci/lake-cache.py"` |

## lean-mesh-files.yml

| | |
|---|---|
| Filter | verify/forge-mesh-files/**, kernel/forge-mesh/src/**, self |
| Lean closure | verify/forge-mesh-files/lean only. No cargo. |
| Missing (definite) | none |
| Missing (maybe) | tools/ci/lake-cache.py (l.42) |

## lean.yml

| | |
|---|---|
| Filter | research/**/*.lean, research/**/lean-toolchain, research/**/lakefile.toml, research/**/lake-manifest.json, interface/forge-lang/grammar.ll1, interface/forge-lang/src/**, interface/forge-lang/tests/parse_diff*, kernel/forge-geom/src/spline.rs, kernel/forge-geom/tests/spline_diff*, self |
| Jobs | proofs: lake build research/{forge-lang,check-local,drag-speed}/lean, then `FG_LEAN=1 cargo test -p forge-lang --test parse_diff` (l.80). loft-ssi: two research Lean dirs. spline-spec: lake build research/spline-loops/lean, then `FG_LEAN=1 cargo test -p forge-geom --test spline_diff` (l.193), then lake build **research/spline-loops/fp** (l.197-201). |
| Lean closure | research/spline-loops/fp → **verify/ieee754** (fp/lakefile.toml:12). The other projects require nothing outside themselves. |
| Repo walk | parse_diff.rs:535-559 `every_fg_file` walks **every .fg in the repository** (root = CARGO_MANIFEST_DIR/../..) and, with FG_LEAN=1 (set only here), asks the Lean oracle about each one |
| Test module | parse_diff.rs:20 `mod ll1;` → **interface/forge-lang/tests/ll1/**, which the `tests/parse_diff*` glob does not match |
| Missing (definite) | `verify/ieee754/**` (spline-loops/fp require). `**/*.fg`: every_fg_file, the same bug as forge-exact. `interface/forge-lang/tests/ll1/**`: test module of parse_diff. |
| Missing (maybe) | interface/forge-lang/Cargo.toml, build.rs, hash-inputs.txt (build.rs:34-36 reads hash-inputs.txt and panics on a bad entry); the forge-lang compile closure (interface/forge-agent, -history, -keep, -units, verify/forge-refold, ~30 kernel crates): compile-only for parse_diff, which uses `syntax` and `drawing::is_drawing`. For spline_diff: kernel/forge-geom/src/** beyond spline.rs (spline.rs:6 `crate::curve`, :1620 `crate::meet`) and kernel/forge-math/** (spline.rs:7 `dmath`, `Point*`, `Vec*`). Their values flow into the committed spline_diff.digest. Also Cargo.lock (`--locked`), rust-toolchain.toml, .cargo/**, tools/ci/lake-cache.py. |
| Propose | `"verify/ieee754/**"`, `"**/*.fg"`, `"interface/forge-lang/tests/ll1/**"`; likely also `"kernel/forge-geom/src/**"`, `"kernel/forge-math/src/**"`, `"interface/forge-lang/Cargo.toml"`, `"interface/forge-lang/build.rs"`, `"interface/forge-lang/hash-inputs.txt"`, `"Cargo.lock"`, `"rust-toolchain.toml"`, `".cargo/**"`, `"tools/ci/lake-cache.py"` |

## node-mutation.yml

| | |
|---|---|
| Filter | kernel/forge-geom/src/node.rs, kernel/forge-geom/src/intcurve.rs, kernel/forge-bool/src/ssi.rs, interface/forge-lang/tests/round_node.rs, self |
| Jobs | `cargo test --release -p forge-lang --test round_node` (l.33), then the same with `--features node-mend-off` (l.35). The test builds a full .fg plate with `fillet(...)` through `forge_lang::run`, then calls `forge_topo::check` and `forge_topo::mass` (round_node.rs:25-38). The mend-off step asserts the radii are refused again. |
| Feature wiring | interface/forge-lang/Cargo.toml:20 `node-mend-off = ["forge-geom/node-mend-off"]`; kernel/forge-geom/Cargo.toml:23 `node-mend-off = []`; read at node.rs:235 |
| Cargo closure, forge-lang + dev | interface/forge-agent, -history, -keep, -lang, -units; verify/forge-refold; kernel/forge-alloc, -asm, -bb, -bool, -brake, -cam-geom, -dirs, -draw, -dwg, -font, -geom, -git, -gpu, -harness, -material, -math, -mesh, -model, -num, -num-core, -ops, -par, -sheet, -sheet-core, -simplify, -sketch, -step, -thermo, -topo, -vendor, -weld |
| Missing (definite) | `interface/forge-lang/Cargo.toml` and `kernel/forge-geom/Cargo.toml`: they define the feature the job switches. The fillet/boolean pipeline the radii go through: kernel/forge-model/** (`overlapping_rounds`, round_node.rs:2), kernel/forge-bool/** beyond ssi.rs, kernel/forge-geom/src/** beyond node.rs and intcurve.rs, kernel/forge-topo/**, interface/forge-lang/src/**. A change there can make the radii build with the mend off (the mutation check stops meaning anything) or fail with it on. Only this workflow runs the mend-off half. The header does not justify the narrow list. |
| Missing (maybe) | rest of the closure above; Cargo.lock, Cargo.toml, rust-toolchain.toml, .cargo/** |
| Propose | at minimum `"interface/forge-lang/Cargo.toml"`, `"kernel/forge-geom/Cargo.toml"`, `"kernel/forge-geom/src/**"`, `"kernel/forge-bool/src/**"`, `"kernel/forge-model/src/**"`, `"kernel/forge-topo/src/**"`, `"interface/forge-lang/src/**"`. Simpler and complete: `"kernel/**"`, the five interface dirs, `"verify/forge-refold/**"`, `"Cargo.lock"`, `"Cargo.toml"`, `"rust-toolchain.toml"`, `".cargo/**"` |

## poly4-oracle.yml

| | |
|---|---|
| Filter | kernel/**, self |
| Jobs | `cargo test --release --locked -p forge-model --features decisions --test poly4_oracle` (l.33). It uses only forge_model::suite and forge_geom::meet::oracle. |
| Cargo closure | all kernel, plus forge-model's dev-dep `forge-lang = { path = "../../interface/forge-lang" }` (kernel/forge-model/Cargo.toml:36), which brings in interface/forge-agent, -history, -keep, -lang, -units |
| Missing (definite) | none behavioural |
| Missing (maybe) | interface/forge-{lang,agent,history,keep,units}/**: compile-only, since the dev-dep is built for the test target. Cargo.lock (`--locked`), Cargo.toml, rust-toolchain.toml, .cargo/**. |
| Propose | optionally `"Cargo.lock"`, `"Cargo.toml"`, `"rust-toolchain.toml"`, `".cargo/**"` |

## sheet-lean.yml

| | |
|---|---|
| Filter | verify/sheet/**, verify/ieee754/**, verify/winding2d/**, kernel/forge-sheet/**, interface/forge-lang/src/sheet*, interface/forge-lang/tests/sheet_lean_diff*, self |
| Jobs | lake build verify/sheet and sheet-oracle; `SHEET_LEAN=1 cargo test -p forge-lang --test sheet_lean_diff` (l.73) and `-p forge-sheet --test lean_diff_region` (l.74); `git diff --exit-code` on both digests |
| Lean closure | sheet, ieee754, winding2d (covered) |
| Repo walk | sheet_lean_diff.rs:195-213 `every_sheet_part` walks **interface/forge-lang/parts/sheet** and **examples/** recursively for .fg files that contain `sheet(` (76 files today), builds them through forge-lang, and folds the results into the committed digest |
| Cargo closure, forge-sheet | kernel/forge-alloc, -bool, -dirs, -dwg, -font, -geom, -git, -math, -mesh, -num-core, -ops, -par, -sheet, **-sheet-core**, -topo; verify/forge-refold |
| Missing (definite) | `examples/**` (or `examples/**/*.fg`) and `interface/forge-lang/parts/sheet/**`: digest inputs. `kernel/forge-sheet-core/**`: forge-sheet's core dep (kernel/forge-sheet/Cargo.toml:15). `interface/forge-lang/src/**` beyond sheet*: evaluation of the parts. |
| Missing (maybe) | kernel/forge-vendor/** (sheet vendor profiles set radius and K; no current example passes `vendor:`); the other kernel crates in the closure (geom, math, topo, ops, bool: values reach the digest); Cargo.lock, Cargo.toml, rust-toolchain.toml, .cargo/**; tools/ci/lake-cache.py |
| Propose | `"examples/**/*.fg"`, `"interface/forge-lang/parts/sheet/**"`, `"kernel/forge-sheet-core/**"`, `"interface/forge-lang/src/**"` (replacing `src/sheet*`); likely `"kernel/**"`, `"Cargo.lock"`, `"rust-toolchain.toml"`, `".cargo/**"`, `"tools/ci/lake-cache.py"` |

---

### Clean (no definite gap)
forge-bool-core-proof, forge-bool-fallback, forge-bool-proof, forge-curved, lean-mesh-files, poly4-oracle.
The only possible gaps are the lake-cache.py and Cargo-globals maybes above.
