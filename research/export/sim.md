# SDF and MJCF exports

Status: built, 2026-11-30. `forgecad export F sdf|mjcf [the urdf words] [-o DIR|F.zip]`, the app's
Export dialog in the URDF environment. Code: `interface/forge-urdf/src/sim.rs`; the check:
`tools/simcheck/`.

## One robot, three files

The simulator exports are made from the URDF export, after it succeeds. Every refusal URDF makes
is made first, the same and typed, with its fixes, and nothing is written:

- a closed loop (`cut J`)
- effort or velocity missing (`effort N velocity V`, per joint, `placeholder-limits`)
- no material
- the part not built
- a mesh that is not watertight

`sim::of_export` maps the URDF view's links, joints, inertials (from the materials), visuals and
collision hulls onto `SimModel`, which both writers read. So the three files carry the same
frames, masses and limits. Tested: every link's frame in the model equals the URDF view's forward
kinematics at zero.

## SDF (Gazebo)

The export writes SDFormat 1.6: the newest version sdformat.org publishes an XML Schema for.
Gazebo, classic and current, reads it, and current sdformat converts it up.

- One `<model>`.
- A link's `<pose>` is in the model's frame. A joint sits at its child's origin, its axis in its
  own frame (`use_parent_model_frame` 0).
- Each link has an `<inertial>` (mass, centre of mass, inertia), and visuals and collisions as
  meshes (mm, scale 0.001) or primitives.
- What 1.6 cannot hold is said in the export's notes: a mimic, a ball's cone.
- A planar or floating joint has no SDF joint: `Unsupported`, fixed by `mjcf`.

## MJCF (MuJoCo)

- Bodies are nested by the joint tree. Each body is at its joint's origin (pos, quat), and its
  joints are at its origin with axes in its frame.
- Joint kinds:
  - hinge and slide joints, with `range` from the limits
  - ball joints, with their cone as `range`
  - a universal joint is two hinges
  - a planar joint is two slides and a hinge
  - a floating body has a free joint, placed under `worldbody` at its pose (MuJoCo allows free
    joints there only)
- `fullinertia`, mesh assets (mm, scale 0.001), visual geoms in group 1 without contacts, and
  collision geoms in group 3.
- A `<motor>` per moving joint, with control and force range ± its effort.
- MuJoCo's joints hold no velocity limit, so it is written as `<custom><numeric
  name="velocity:J">`.
- A mimic is a `<joint>` equality: `polycoef` is its offset and multiplier.

A chain's massless frame link gets 1e-6 kg (and the export says so): both simulators drop or
refuse a moving body with no mass.

## Validation

`tools/simcheck/check.py` judges each export against its maker's published schema:

- SDFormat 1.6's XSDs, with lxml.
- MuJoCo's `doc/XMLschema.rst` tree. MuJoCo publishes no XSD: every element must be where the
  tree puts it, with only its attributes.

Then it checks the model's rules: unique names, one tree, ranges, positive-definite inertia with
the triangle inequality, every mesh file there, every actuator's joint a joint. `gz sdf -k` and
MuJoCo's loader run too when they are installed: outside oracles only, never linked. The schemas
are Apache-2.0, with their licences beside them.

Tests:
- `forge-urdf` `src/sim.rs`: every joint kind, both files through check.py
- `tests/sim.rs`: the desk arm's frames, masses and limits equal URDF's; deterministic; the
  Unsupported refusal
- `forge-cli` `tests/sim_cli.rs`: the folder, the ZIP, URDF's refusals with nothing written, the
  schemas

## IK over MCP

`query F ik` answers on the CLI and through MCP's `query` tool. The owner chose MCP over an
`ik(..)` value in `.fg`, so MCP also has an `ik` tool with typed arguments:

- `file` and `link` are required.
- `target` is `[x, y, z]` mm, required.
- `rpy` is `[roll, pitch, yaw]` degrees, for a full pose.
- `tool` is the point in the link's frame.
- `from` is `{"joint": value}`.

The tool builds `query`'s words and replies with the same `forgecad.ik/1` reply: reachable, the
joints, the residual and the reason. `tests/fg_mcp.rs` checks that the two replies are the same.

A session kept to its root reads no project material library (`props::libraries`). So a robot whose
parts use project materials, such as `examples/urdf/desk_arm`, does not build over MCP. Its parts
are refused with `UnknownMaterial`, on any tool. `examples/urdf/arm2` uses ForgeCAD's own
materials and does build.
