# Driving ForgeCAD

A part is a `.fg` file, a Forge program: statements that make named features in order, each built
as it is made. Units mm, angles `30deg`. `help forge` has the whole language.

```
shared L = 60                         # numbers live in params, nowhere else
shared W = 30
shared t = 6
param top.r = 8                       # a param of feature `top`
param top.hx = 10
param bolt.d = 5
param bolts.step = 40
param round.r = 2

sketch plan(on: xy) {                 # the first sketch may sit on a world plane
  outline = rect(corner: (0, 0), size: (L, W))
}
base = extrude(plan, t)
sketch top(on: base.end) {            # every later one sits on the part
  c = circle((L / 2, W / 2), r)
  h = pt(hx, W / 2)
}
boss = extrude(top.c, t)
bolt = hole(at: top.h, d: d, depth: thru)
bolts = pattern(of: bolt, layout: lin(along: plan.outline[0].dir, n: count(2), step: step))
round = fillet(edges(of: boss, crease: "convex"), r)
```

Sheet metal can be held to a fabricator's published capabilities: `sheet(plan, t: 0.063in,
vendor: "sendcutsend", material: "5052-H32 aluminum")` takes the vendor's radius and K for that
stock and refuses a thickness or material it does not offer, with the options as fixes;
`query F dfm` lists every violation (rule, measured, limit, faces, place on the flat).
`forgecad vendor list|show|new|import|export` manages profiles (built in: sendcutsend, fabworks,
oshcut, xometry, jlc, restated from their public guides: verify with the vendor before ordering).

Select in the part's own text: `edges(of: boss, crease: "convex")`, `edges(between: (a, b))`,
anchors like `base.end`, `base.side(plan.outline[2])`, `hole.bore`; one copy of a pattern or one
place of a hole: `edges(of: bolts[1], crease: "convex")`. Features: extrude cut revolve
sweep loft coil thread hole fillet (circular, or conic: `fillet(E, r, conic: ratio(0.5))`) chamfer
shell draft rib pattern, text (in a sketch:
`label = text("AB-1", at: (x, y), size: s, font: "Open Sans")`, then `extrude(sk.label, h)`), decals (appearance only: `logo = decal("logo.png", on: base.end,
width: 16)`), looks on faces (`red = look(on: base.end, colour: "#B02020")`, `look("Brass",
on: faces(of: boss))`, a `texture:` with `map: "planar"|"cylinder"|"box"|"uv"`), camera paths (`tour = camera_path(keys: [{t: 0, view: "iso"}, {t: 4, view: "front"}])`,
presentation only), a document's lights (`scene = lights(style: "studio")`), bodies,
sheet metal, weldments (`members` along a layout's segments with a standard or sketched section,
`end_trim`, `end_cap`, `corner_plate`), components and assemblies (`help forge`).

Tools (CLI `forgecad TOOL F ..`, or MCP). Replies are typed JSON with `--json` or over MCP:
```
build F [--config ROW]      every feature's status and dims, then the part: volume, faces, valid
                            (a part family's row: `configs(default: .., ROW: {..})`; `query F configs`)
check F                     the same, stopping before the kernel
edit F 'OP'.. [--base V]    typed ops, all applied or none; replies with the build and the
                            file's `version`; with --base V, refused (StaleBase) unless still at V
diff A B [volume]           what B changed from A: features, params, faces by name, volume
query F params|features|stat|check
query F SEL [--at FEAT]     @handles: `faces plane normal +z top`, `edges of boss convex`;
                            --at: the part as it stood after that feature (measure, render too)
query F holes|aligned|interference|faces|cutlist | section z=67 | gap A B | frame SKETCH | dfm
query F campath [NAME] [at T]  a camera_path's camera at T (yaw, pitch, dist, target; typed)
query F bendsim [--tooling T] [--vendor V] [--sequence 3,1,2]
                            a sheet bent on a press brake: order, tooling, every check through
                            each bend's motion, fixes (docs/bendsim.md)
measure F REF [REF] | mass | wall [exact]
render F [VIEW] [--labels SEL] [--px N] [-o F.png]
record F [--path NAME] [--seconds S] [--fps N] [--size WxH] [--frames] [--out F.mp4|DIR]
                            the app's view, no window: a camera_path, the environment's
                            timeline, or a turntable, to MP4 (ffmpeg) or PNG frames
export F [ap214|ap242] [tol MM] [-o F.step] | dxf [SHEET] | dwg [SHEET]
export F bom [csv|xlsx] [top|flat] [-o F-bom.xlsx]
                            an assembly's bill of materials, its `bom(columns:, level:)`'s table
export F stl|3mf|obj [tol MM] [angle DEG] [ascii] [normals] [faces] [flat] [-o F.3mf]
                            meshes: an object per solid (an assembly's: per part, a 3MF item
                            per occurrence; flat: one each), tol 0.01 mm, angle 15 deg by
                            default; each checked closed and facing out (`watertight`), `manifold`
export F urdf effort [J] N velocity [J] V [travel MM] [cut J].. [-o DIR|F.zip]
                            a robot: a link per part or rigid group, mass from materials, joints
                            at their values; refused, with fixes: a closed loop (cut J), no
                            effort/velocity (or --placeholder-limits); research/export/urdf.md
                            a URDF setup, `arm.urdf.fg` (`urdf` first, then `src = source("arm.fg")`
                            + overrides) builds and exports the same way, to arm_urdf/
                            (`forgecad import X.urdf` makes an unlinked one); showcase
                            examples/urdf/desk_arm; research/export/urdf-editor.md
export F sdf|mjcf [the urdf words]  the same robot for Gazebo (SDFormat 1.6) or MuJoCo (MJCF),
                            after URDF's refusals; ball/universal native, a motor per joint at
                            its effort (MJCF); to arm_sdf/ or arm_mjcf/; tools/simcheck checks
                            them against the published schemas; research/export/sim.md
query F ik LINK to X Y Z [rpy R P Y] [tool X Y Z] [from J V]..
                            the joint values that put LINK's tool point there within the limits,
                            or why not (OutOfReach, JointLimits, Singular, NoConvergence); typed;
                            over MCP also the `ik` tool (link, target [x,y,z], rpy, tool, from
                            {joint: v}), the same reply
files used|uses ROOT PATH  where-used: each use with its kind, call and line
files move|copy ROOT FROM TO | rm|mkdir ROOT PATH [--dry-run]
                            a file or folder moved (copied: Save As, --retarget F) with every
                            reference to it and from it rewritten, all or nothing; rm warns of
                            its users (--force)
files pack ROOT DOC [-o OUT.zip|DIR] [--flatten] [--drawings] [--prefix P] [--suffix S]
                            Pack and Go: the document and every file it reads
merge BASE OURS THEIRS [-o OUT]  three-way, by statement (git's merge driver); exit 1 lists
                            conflicts, ours kept; a merge that doesn't build is Broken
help forge
```
SEL: `faces|edges|verts`, then filters: plane cyl cone .. | line circle | convex concave |
normal +z | along +x | r=3 | longer 5 | of FEAT | between FEAT FEAT | top bottom left right front
back | near X Y Z.
REF: `@handle` or `(selector)`.

Ops, as a reply's `fixes` give them; send a fix back unchanged:
```
{"op":"SetParam","param":"t","value":{"value":3,"dim":"Length"}}
{"op":"AddFeature","before":null,"text":"edge = chamfer(edges(of: base, along: Z), 1)"}
{"op":"SetArg","id":"bolt","arg":"depth","text":"thru"}
{"op":"Rename","from":"round","to":"blend"}
```
Also SetParamText (an equation or what isn't a number: `"text":"w / 4 + 2"`, `"text":"\"SHS 50x50x3\""`), AddLocalParam, MakeShared, SplitInstance, DeleteFeature, ReplaceFeature, MoveFeature,
LiftLiteral, SetProperty; `{"op":"Undo"}` and `{"op":"Redo"}` step through the file's edits. A
refusal is a typed error and nothing is written; a round too big comes back with a SetParam fix to
the largest that builds. Errors and lints
carry spans and `fixes`; a loose number is a lint with a LiftLiteral fix.

A `.fg` file is plain text: write a new part whole, then `build` it; hand edits are fine. An
assembly's names are OCC/NAME and its numbers are in its own frame (`in OCC` for a part's);
`fg query F help` lists its queries.

Machine models, by the repo owner's explicit decision: the machine makers' published 3D models
(Haas's free solid-model downloads, the `haas-3d-models` branch) may be used, converted and
committed: per-body meshes under `kernel/forge-machine/data/models/` (Git LFS, excluded from
normal clones by `.lfsconfig`), test fixtures and regions cut from them, and clips or images
rendered with them. No licence record is needed for these. Keep raw vendor archives out of main.
Haas Tooling workholding models likewise (David, of the `haas-tooling-step` upload: "They are totally ok to
include in the repo I checked."): the STEP files used and their per-body meshes under
`kernel/forge-workholding/data/models/haas-tooling/` (Git LFS, excluded from normal clones).


For PCB work, query `schematic F erc [VARIANT]` and `pcb B handoff [VARIANT]` together.
Each `signal_paths` entry describes one source-to-receiver branch. Join its terminals to
the component pads. Use a compatible role as evidence of function. Mismatch and unknown
point back to the named pins. Get physical constraints from declared rules and stackup.
Component `derived_attributes` give fitted strap results and their input evidence. The
`matched` and `default` statuses carry typed values. See [the routing design](research/electronics/routing-strategy.md).
