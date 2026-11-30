# Decals: design note

Status: built, 2026-11-30 (proposal sent first). Branch `claude/repo-review-mbdrlj-decal`. Owner: DECAL worker.

Goal (David): Create › Decal, as in SolidWorks, Onshape, Fusion and KeyShot: an image (PNG or
JPEG, with alpha) placed on one or more faces of a part. Appearance only: the kernel, its
geometry, its bits, mass, STEP and STL never see it.

## 1. In the document

```
logo  = decal("logo.png", on: base.end, at: (30, 15), width: 24, rotate: 15deg)
label = decal("label.png", on: faces(of: can, shape: "cyl"), map: "cylinder", height: 30,
              at: (90deg, 20), opacity: 0.9, mirror: false)
```

A top-level named statement, like a work feature: it makes no solid. Its arguments:

| arg | what | default |
|---|---|---|
| `#0` | the image file, beside the part file (`.png`, `.jpg`, `.jpeg`), found and fenced as fonts and imports are (`File` refusals) | required |
| `on:` | the faces, in the selection language: an anchor (`base.end`, `boss.side(..)`), `faces(..)`, a list of them | required |
| `map:` | `"planar"`: projected along `along:`; `"cylinder"`: wrapped round the faces' cylinder axis, arc length true | `"cylinder"` when the first face is a cylinder, else `"planar"` |
| `along:` | planar only: the projection direction (a DIR: `Z`, `-boss.normal`, a face's normal) | the first face's normal |
| `at:` | the decal's centre. Planar: `(x, y)` in the face's plane frame (the same frame a sketch on that face has), or any POINT (a sketch point, a work point), projected. Cylinder: `(angle, height)` round and along the axis from the cylinder's own frame (its circle's sketch x and plane), or a POINT | the middle of the faces' box |
| `width:` / `height:` | the size in mm; give one, the image's aspect keeps the other (both: `Overdetermined`) | the image's own size at 0.1 mm a pixel |
| `rotate:` | turn about the projection direction | `0deg` |
| `mirror:` | flipped left to right (a decal seen from the inside of a clear part) | `false` |
| `opacity:` | 0..1, times the image's own alpha | `1` |

Stacking order is document order: a later decal lies over an earlier one; MoveFeature reorders.
The text is the source of truth; the dialog and the view's handles only write it (`SetArg`,
`AddFeature`, `ReplaceFeature`), so `forgecad edit` does all the UI does. Suppress/Unsuppress,
Rename, Delete and MoveFeature work unchanged (they are syntactic).

## 2. Evaluation

`decal.rs` in forge-lang. At the statement: the file is found (`media::find`), its header read
for its pixel size (PNG IHDR, JPEG SOF: twenty lines, first-party) and its bytes hashed into the
run's dependencies (`deps::read`), so an edit to the image reruns the part and refreshes a kept
result, exactly as a font does; the faces are kept by their kernel names. Nothing is added to
the kernel's history: `ev.b` never sees it, so the build, its stages, its fingerprints, the
caches' keys and every export are bit for bit what they were (tested: the same part with and
without a decal has the same stage id, volume and STEP bytes).

After the build, `decal::resolve` finds the faces again in the finished body by name (a rebuild
keeps a face's name whatever its index, so the decal follows the face through any edit that keeps
it) and works the mapping out from the faces' own surfaces: a plane's frame, a cylinder's axis and
radius. The result, `Run::decals`, is plain numbers per decal: the faces' indices, the mode, an
origin and three axes, radius, size, rotation, opacity, mirror, the file and its hash. Typed
warnings, each on the statement's span, the part still builds:

- `DecalFacesGone`: none of its faces are in the finished part (a later cut took them).
- `DecalOffFace`: its centre lands on none of its faces (tested on the face's own point-in-face
  classifier).
- `DecalMap`: `map: "cylinder"` on faces that are not one cylinder; fix `SetArg map "planar"`.
- `File` (as fonts): missing, outside the root, wrong kind, unreadable, an image that does not decode.

`fg build --json` lists each decal (`decals`: id, image, pixels, map, faces, centre, size,
rotation, mirror, opacity); its warnings are among the run's. A param the decal reads counts as
used by it (`used_by`).

## 3. Drawing

Viewport (`render.rs`, `render.wgsl`, native and WebGPU alike): the decal is drawn as part of
the face's shading, not as an overlay quad. Each decal's faces' very triangles are drawn again
after the surfaces, from the same buffers with the same invariant position, at depth `Equal`
(what Compare's face colours already do, so it cannot z-fight), with `decal_fs`: the fragment
works its (u, v) out from the world point (planar: onto the frame; cylinder: the angle times the
radius, and the height), samples the image, and runs the surface's own `shade()` with the base
colour `mix(tint, image, alpha × opacity)` and the metalness pulled down by the same (ink is a
dielectric): lighting, the studio reflections, sections, styles and the occlusion all apply as on
the face. Outside the image (or alpha 0) it discards, so the face as drawn stays. Parts with no
decal draw nothing more: no pass, no binding, so no frame-time change.

Images: decoded by forge-render's existing `png` and `zune-jpeg` (`look::decode_image`; no new
crate anywhere, none in kernel/). Each goes into one layer of a `Rgba8UnormSrgb` 2D array texture
(1024 x 1024, at most 16 layers; a larger image is box-filtered down for display, the file is left
as it is), with a full mip chain made on the CPU in linear light, alpha-weighted (so a transparent
edge does not bleed black), and a trilinear, anisotropic sampler. Uploaded once per image hash.

Render Studio: a hit on a decal face takes the decal's colour into the
appearance's base colour the same way (`trace.wgsl`: the decal records in a uniform buffer and the
same images in an array texture, and each triangle's decal bits in an `R32Uint` texture: none takes a
storage-buffer slot, the tracer being at WebGPU's 8). Ink lowers metalness and transmission as it
covers. Maps are worked out in the instance's own frame. Final renders take the same scene.

## 4. Export

STEP, STL, OBJ, 3MF, DXF, DWG: unchanged (decals are appearance; the Decal dialog says so). The
app's screenshots and recordings (the view's own frames) and Render Studio's renders show them.
`forgecad render` is the agent's indexed-colour geometry preview (forge-agent), not the
renderer: it does not draw them. Not now: 3MF colour (its core `basematerials` colour a whole
object; a per-triangle `m:colorgroup` or the texture extension needs the writer in
kernel/forge-mesh and an image decoder outside forge-render, neither cheap); glTF is not written
today, so there is nothing to extend.

## 5. UI

Create › Decal opens the Decal dialog (STANDARD.md's feature dialog): Image (a file field with
Browse, the file copied beside the part if picked elsewhere), Faces (pick in the view), Map
(Planar / Cylinder), Centre, Width or Height (one of them, with the unit), Rotate, Mirror, Opacity,
and the note "Appearance only: STEP and STL exports are unchanged". The live preview is the
document itself: the dialog's preview builds what OK would write. In the view (`shell/fgdecal.rs`):
the selected decal's outline on its face with a centre grip (drag across the face), a corner grip
(scale, aspect kept) and a knob (turn); a drag previews the part with the new numbers and, let go,
writes them as one undo step: the param the call reads by name is set, else the decal gets its own
(`at_x`/`at_y`, or `at_angle`/`at_h` on a cylinder, `width`, `rotate`) and reads it. The browser
lists the decal where its statement is, with the decal icon; double-click edits it in its dialog,
and suppress, delete, rename and move are the usual ops.

## 6. Tests

forge-lang: binding (faces by name; a list; an anchor), placement maths (planar frame, cylinder
arc length, rotate, mirror, aspect), surviving an edit that moves the face (the plate gets
thicker: the decal's origin moves with the top face; a hole added: same face, new index), each
diagnostic, the image as an input (edit the PNG: the run's deps differ), bits identical (stage id,
volume, STEP). forge-render: the uv maths CPU mirror against the WGSL's, the mip chain, a headless
shot with and without a decal (a part without one renders to the same pixels as before).
Examples: `examples/decal/plate_logo.fg` (a logo on the plate with holes) and
`examples/decal/can_label.fg` (a label round a cylinder), images drawn by us (small PNGs).

## 7. Not now

- `map: "wrap"` (a geodesic-ish unrolling for gently curved faces: cones and freeform). Cones
  could unroll exactly next; freeform needs a face parameterisation we do not keep.
- SVG: no rasteriser exists in the tree, and writing one is not cheap; PNG and JPEG first.
- Texture maps (roughness, normal) and triplanar textures (studio.md item 9's other half).
