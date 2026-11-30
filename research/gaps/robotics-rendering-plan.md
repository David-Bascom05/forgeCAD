# Robotics and rendering gaps: plan

Status: plan, 2026-11-30, at main 51b35d07. Owner: ROBRENDER worker. Branches
`claude/repo-review-mbdrlj-robrender-<area>`, one PR to main per area, each started from main with
the previous area merged in.

Every item below was checked against the code at that sha. Line references are to that sha.

## Shared rules (all areas)

- **The document is the source of truth.** Anything "saved per document" is `.fg` text, edited
  through the existing typed ops: `AddFeature`, `SetArg`, `ReplaceFeature` and `DeleteFeature`.
  It is never kept as UI state alone.
- **Appearance stays out of the kernel.** Looks, textures, lights and cameras are kept out of
  `ev.b`, the same way the decal branch keeps decals out. The stage ids, the fingerprints, STEP
  and STL are bit for bit what they were. Each area has a test that compares the same part with
  and without the new statements.
- **Speed.** A part without the new statements draws nothing more: no pass, no binding, and no
  change to the uniform layout's hot path. The test is `--drag-bench` and `bench.rs`, before and
  after, on `examples/render/*`, with the numbers in the PR. `tools/speed/gate.sh` must be
  unchanged, since kernel/ is not touched except where an area says so.
- **Native = wasm.** Every new number is computed in forge-lang or forge-urdf, which already build
  to wasm, with trig through `forge_math::dmath`. The shaders are shared WGSL. The viewport is
  checked by the headless shots and by `web/tests/*.cjs`. The Studio is checked by the existing
  golden tolerances (`studio/golden.rs`: RMSE 6, P99 40).
- **No new third-party crates in kernel/.** Interface crates may use only the crates already
  pinned: `png`, `zune-jpeg`, and the `mp4.rs` muxer.
- **Outside oracles only.** Gazebo, MuJoCo, urdfdom and ffmpeg run as processes, only if they are
  installed. They are never linked.
- **Gates for every PR:**
  - `cargo fmt --all --check`, in both workspaces
  - clippy `-D warnings`, in both workspaces and for the wasm32 lib
  - the workspace tests
  - the forge-render tests on lavapipe
  - parity
  - `bits.txt`
  - goldens changed only where the PR lists it
  - help and docs updated
  - docs/ux/STANDARD.md §11: a fresh native and web shot set at the exact sha, and the UX lead's OK

## Coordination

| with | what | effect on this plan |
|---|---|---|
| URDF worker | renames `robot` to URDF and removes `robot` | IK, SDF and MJCF wait for that PR. I don't touch forge-urdf's document code before it lands. |
| Decal worker | `decal(..)`: face binding by name (`faces_in`, `resolve`), the image decode cache, the 2D array texture with CPU mips, raster bind group 3, tracer group 1 | Per-face looks and textures wait for that PR. I then move its free functions into shared `imagetex.rs` and `facebind.rs`; the worker agreed to this. I don't change `shade(Shaded)`. |
| Edge-render worker | face pipelines' depth states (`face_writes`), `line_corner`, `globals_bytes` signature | Lights change only the lighting words in the uniform and `shade()`'s light terms. I merge main first. Any new face pass uses `face_writes`. |

## Current state

| item | exists today | missing |
|---|---|---|
| IK | Forward kinematics in `RobotView::place` (forge-urdf lib.rs:3087), mimic-aware, with `ViewJoint::clamp`. A one-joint LM drag in `shell/asmdrag.rs:433 follow()`. | A chain solve, a target pose, redundancy and singularity handling, the query, dragging in the robot view |
| SDF | Planned only: research/export/urdf.md:89 | everything |
| MJCF | Planned only: the same line | everything |
| per-face looks | Appearance is per part and lives in the session only (`studio_env.rs:86` `looks`). The viewport has a `FaceColour` overlay pass (render.rs:328). | a `.fg` statement, binding to faces by name, raster and tracer per-face material |
| textures | Decals branch: planar and cylinder image projection, no UVs in the vertex | box (triplanar) and face-UV mapping, a scale and offset that repeat, the asset rules |
| lights | 8 compiled-in lighting styles (look.rs:95, a key, a fill and the sun) chosen in app settings. The Studio uses an HDRI or a softbox. | per-document lights, a studio set, an N-light uniform, and mapping the lights into the tracer |
| camera animation | `Camera::lerp` (camera.rs:329). Turntable recording through `Timeline` (gui_record.rs), MP4 (pure-Rust mux; ffmpeg as a process natively, WebCodecs on the web). `forgecad record`. The Studio turntable writes PNG only. | user keys in the document, a path preview, a camera timeline in the recorder, `--path` on the CLI |

## Designs

### 1. Camera animation (first area: `-camera`) — size M. Built.

- **In the document** (help forge, "Camera paths"):

  ```
  tour = camera_path(seconds: 8, keys: [{t: 0, view: "iso"}, {t: 4, view: "front", dist: 300},
                                        {t: 8, view: "iso", turns: 1}])
  orbit = camera_path(turntable: 1, seconds: 12)
  ```

  It is a top-level named statement that makes no solid; decals set the precedent. Keys are
  keyed literals, so no `key()` word was needed. Its numbers are presentation, so they are exempt
  from the loose-literal lint, as `properties(..)` and written poses are.
- **A key** gives `t`, then a view word or `yaw`/`pitch`, and any of `roll`, `dist`, `fov`,
  `target`, `turns`.
  - A value a key leaves out is held from the key before it.
  - A value no key gives is the app's: the subject framed as a photo frames it.
  - `turns` adds whole turns on the way in. Yaw otherwise takes the shorter way.
- **The evaluation** is `forge-lang/src/campath.rs`, with dmath only.
  - The ease is a monotone cubic (Fritsch-Carlson), at rest at both ends, never overshooting, or
    linear.
  - The distance is eased in log space and the field through its tangent.
  - A golden of the samples' bits passes native and wasm32-wasip1 alike.
- **The renderer** (`gui_record.rs`): a recording with a path chosen sets the camera per frame.
  - It uses the path's direction, framed as a photo frames the subject, with one held framing
    distance over the whole path (STANDARD.md §2: one envelope frame, so the subject does not
    pump).
  - The given distance, target, field and roll replace the framing's.
  - The MP4 (ffmpeg as a process, or WebCodecs), PNG frames and zip sinks are the existing ones.
- **The app:**
  - Capture Settings › Camera chooses Turntable or a path.
  - The `ux::transport` row and a scrubber preview it in the view.
  - Add Key Here writes the view as a key at the preview's time: one `SetArg keys`, every other
    key kept as written.
  - New Path adds `cameraN = camera_path(..)`.
  - The browser lists each path where its statement is (the camera icon). A double-click opens
    Capture on it.
- **The CLI and MCP:**
  - `forgecad record F --path tour [--out F.mp4|DIR]` (`forge-app --record .. --path`)
  - `forgecad query F campath [NAME] [at T] [step S]`: typed, schema `forgecad.campath/1`
- **Not in this area:** Render Studio's path-traced turntable following a path. It moves to the
  lights area, which changes the Studio anyway.
- **Tests:**
  - forge-lang `tests/campath.rs` and the unit tests: keys, holding, unwrapping, turntable, every
    refusal on its statement, bits unchanged (history, faces, volume, STEP), the JSON and the
    params' uses, the check mode, no lint, writing a key in its place, native = wasm bits
  - forge-render `tests/campath.rs` on lavapipe: 2 s at 10 fps is 20 frames, the same twice; the
    view is given back; an unknown path is refused; the preview's camera; the browser row; Add
    Key Here; New Path; the UX shots

### 2. Lights (`-lights`, now part of the rendering PR) — size M. Built.

- **In the document** (help forge, "Lights"):

  ```
  scene = lights(style: "warm_light", key: {dir: (1, -1, 2), frame: "world", strength: 0.7},
                 studio: "softbox", turn: 30deg, strength: 1.5, exposure: 0.5)
  ```

  It is one named statement per document. `style:` is one of the viewport's eight lighting
  styles; `studio` is the default and the studio set. `key:`/`fill:` change that style's lights
  (dir, frame, colour, strength). `studio:`/`turn:`/`strength:`/`exposure:` are Render Studio's
  lighting: the softbox, an HDRI by key or name, or a `.hdr` file. With none, the app's settings
  light the part, as before.
- **Not an N-light shader.** The viewport's lighting model (key, fill, room, highlights, and the
  environment's sun) already covers a studio set, so the document's lights resolve to that same
  `Lighting` value (`look::doc_lighting`). The shader, the uniform layout and the bind groups are
  unchanged. That means:
  - no frame-time change for any part
  - no conflict with the decal and edge-render work
  - goldens unchanged
  An arbitrary light list would need a uniform array and a tracer light-sampling path. It is
  "not now" until someone asks for more than key and fill.
- **The app:**
  - The view takes the document's lights each frame (`theme_view`).
  - Render Studio takes `studio:` and its values once per change.
  - Its Lighting fold shows which lights are in force, has a Viewport style row, and offers Save
    Lights to Document / Update Document Lights (`AddFeature` / `ReplaceFeature`).
  - The browser lists the statement (the sun icon). A double click enters Render Studio.
- **Tests:**
  - forge-lang `tests/lights.rs`: reading, defaults, every refusal on its statement, bits
    unchanged, JSON, params' uses, no lint
  - forge-render `tests/doc_lights.rs`: the style list equals the CSV's, overrides, the Studio's
    words both ways, the view's look with and without, a different picture, the browser row, the
    Studio taking the document's lighting
- **Not in this area:** Render Studio's path-traced turntable following a camera path. Capture's
  recording, which is the view's own renderer, follows paths. The Studio's turntable still
  writes PNG frames turning about z.

### 3. Per-face looks (`-looks`) — size L, after the decal PR

- **In the document:**

  ```
  red  = look("Anodized, red", on: base.end)
  grip = look(colour: "#202020", rough: 0.8, on: faces(of: boss, shape: "cyl"))
  ```

- **What it takes:**
  - a named appearance from `appearances.toml`
  - and/or overrides: colour, metal, rough, coat, opacity
  - `on:` takes faces, bodies or a feature
- **Order and stability:**
  - A later look wins, and a look wins over the part's material look.
  - The faces are bound by kernel name through the decal's `facebind`, so the look follows a face
    through edits.
  - A face that is gone gives the warning `LookFacesGone`.
- **The raster renderer** writes a per-face material id into the face stream we already have (a
  `Uint32` at location 3 is used for picking today), and looks it up in a small material table.
  - A part with no `look` binds the default table, so the cost is unchanged.
- **The tracer** gets a per-triangle material id in the decal's `R32Uint` texture: the same bits
  extended, with no new storage buffer.
- **Export:** 3MF `basematerials` per triangle, behind `export F 3mf looks`, and off by default.
  Then today's bytes are unchanged.
- **The app:** the Studio brush writes `look(..)` for a face when Alt is held, else for the part,
  so session looks become document looks.

### 4. Textures (`-textures`) — size L, after the looks area

- **In the document:** `look(texture: "oak.jpg", map: "box"|"planar"|"uv"|"cylinder", scale: 50,
  rotate:, offset:, on: ..)`.
- **Assets:**
  - Files are found and fenced by `media::find`, and their bytes are hashed into the run's deps.
  - The `.fg` holds a path relative to the part, so the image is referenced, never embedded.
  - The app copies a picked file beside the part, as decals do.
  - Size and kind are capped, the image is read for its header only, and an unreadable image is a
    `File` warning.
- **Mapping:**
  - planar and cylinder: the decal's maths, repeated
  - box: triplanar from the world point and normal in the body frame, blended
  - uv: the face's own surface parameters (`forge-topo/src/uv.rs`), sent as a second vertex stream
    only for meshes that have a uv-mapped look
- **The shared code:** `imagetex.rs`, with the decal's layers, mips and decode cache.
- **Export:** 3MF texture extension: not now. OBJ `.mtl` with `map_Kd` and UVs, behind
  `export F obj looks`.

### 5. IK (`-ik`) — size L, after the URDF PR

- **The solver** is `forge-urdf/src/ik.rs`, on `RobotView` (or its renamed successor).
  - The method is damped least squares (Levenberg-Marquardt), with an analytic Jacobian from the
    joint axes in world space.
  - Damping adapts near a singularity: λ grows as σ_min falls, measured by a power-iteration SVD
    of the 6×n matrix.
  - Limits are box constraints: values are clamped, and a joint pinned at its limit is dropped
    from the active set.
  - The angle error for a revolute joint is wrapped.
- **Redundancy:** for n > task dimension, a null-space step moves toward the middle of each
  joint's range, or toward a seed. It never moves the task.
- **The target** is a position (3 dof) or a full pose (6 dof), with weights. It can be set on any
  link or on a point of a link (`tool` frame).
- **Restarts** are seeded deterministically (from the current values, then from Halton points
  inside the limits), so the answer is the same on native and wasm.
- **The reply** is typed JSON:
  - `reachable`, `q` by joint, and the residual (mm, deg)
  - `reason`, one of `OutOfReach` (distance > the sum of the links), `JointLimits` (it converged
    only with a limit active, with the joints named), `Singular` (σ_min, with the joints named),
    `NoConvergence`
  - `condition`, `manipulability`, `active_limits`
- **The query:** `forgecad query F ik link:tool to:(x,y,z) [rpy:(r,p,y)] [from:q] [pos-only]`. It
  is in the language too, as `ik(of: .., to: ..)`, a value a later statement can read for the
  joint values.
- **The app:** in the robot view, drag the end effector (a gizmo on the chosen link). Each frame
  solves from the last q, and a limit or singularity shows on the joint rows.
- **Analytic oracles:** a planar 2R and 3R (closed form), the PUMA 560/UR5 closed form
  (Hawkins), and a 7-dof redundant arm (null-space test). Each oracle is built as a `.fg` arm in
  tests, compared within 1e-6 mm, and checked by forward kinematics.

### 6. SDF export (`-sdf`) — size M, after the URDF PR

- **A shared model:** the private `Model` (lib.rs:707) is lifted into `forge-urdf::model`.
  - The URDF writer stays byte for byte the same. Its golden and its native = wasm test prove it.
  - `steps()` decomposition becomes optional: SDF writes native `ball` and `universal` joints, so
    it needs fewer dummy links.
- **The writer** is `sdf.rs`, writing SDFormat 1.9: `<model>`, `<link>` with `<inertial>`
  (mass, pose and inertia from materials, as URDF), `<visual>` and `<collision>` meshes (the
  collision is the convex hull), `<joint>` with `<axis><limit effort velocity lower upper>`.
- **Refusals** are URDF's, unchanged, through the same `UrdfError`: closed loops (`cut J`),
  missing limits, no material. The integrity rules are the same too: nothing is written on
  `NotBuilt`, an invalid body or a non-watertight mesh, and `ok:false` with no bytes.
- **The CLI:** `export F sdf effort N velocity V [cut J] [-o DIR|F.zip]`.
- **Validation:**
  - The SDFormat XSDs (Apache-2.0) are kept under `tools/simcheck/`.
  - `tools/simcheck/check.py` uses lxml, as `tools/meshcheck` does, and runs in CI.
  - `gz sdf -k` is used as an oracle only if it is installed.

### 7. MJCF export (`-mjcf`) — size M, after SDF

- **The writer** is `mjcf.rs`, on the shared model:
  - `<worldbody>` nested `<body>`, with `<inertial>` (fullinertia) and `<joint>` (hinge, slide or
    ball) with `range` and `limited`
  - `<geom type="mesh">` for the visual and the collision (the collision is the hull, `group`
    split)
  - `<asset><mesh file>`
  - `<actuator><motor joint ctrlrange forcerange>` from effort, with `<joint damping>` and
    velocity carried by `<general>`'s `ctrlrange`
- **Closed loops:** the same refusal by default. A loop that is cut can be closed by
  `<equality><connect>` when the user asks for `close J`. That is the honest MJCF answer the
  research note names.
- **Validation:**
  - MuJoCo publishes no XSD.
  - The check is against its published XML schema, the reference tables in `mujoco/doc/XMLschema.rst`
    (Apache-2.0), machine-read into `tools/simcheck/mjcf.schema.json`, with a structural validator
    in check.py.
  - `python -c "import mujoco; mujoco.MjModel.from_xml_path(..)"` is an oracle only if it is
    installed.

## Order and size

| # | area / branch suffix | size | depends on |
|---|---|---|---|
| 1 | `camera`: camera paths | M | none (starts now) |
| 2 | `lights`: document lights | M | edge-render merged (to rebase) |
| 3 | `looks`: per-face looks | L | decal PR |
| 4 | `textures` | L | looks |
| 5 | `ik` | L | URDF PR |
| 6 | `sdf`: and the shared model | M | URDF PR |
| 7 | `mjcf` | M | sdf |

If the URDF PR lands before area 3 is free, areas 5 to 7 move ahead of it. While one area waits
for UX OK or CI, I prepare the next one.

## Needs the owner

- **Schemas.** Can the Apache-2.0 SDFormat XSDs and MuJoCo's schema tables be checked in under
  `tools/simcheck/`, with their licence files, as the 3MF XSD is under `tools/meshcheck`?
- **The camera-path, lights and look statements** are new top-level words in `.fg`. They need the
  UX lead's and the owner's OK on the names: `camera_path`, `key`, `lights`, `light` and `look`.
