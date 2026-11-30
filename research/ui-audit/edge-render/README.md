# Edges in the 3D view: smooth, continuous, one width at any scale

The owner's report: a square plate with a boss, a centre hole and four small holes, isometric, the
default dark theme. Circular edges were thick, dark, stair-stepped and broken into dashes, and the
small holes were jagged blobs. The check part is `examples/render/plate_boss_holes.fg`.

Every picture here is `before (main)` beside `after (this branch)`, from the same binaries' headless
shots on lavapipe (software Vulkan): `forge-app PART --shot` at scale 1 and 2 (the app's own
framing), and `forge-render PART --shot --dist D` for the zooms and styles.

| Shot | Shows |
|---|---|
| `native-1x-iso-detail.png` | the app at 1x, the part's middle at 3x (nearest): the owner's view |
| `native-2x-iso-detail.png` | the app at 2x (a HiDPI screen), the same region |
| `native-zoom-near.png` | close: the boss's base rim (a concave edge) was dashed |
| `native-zoom-mid.png` | at 300 mm, where a coarse level is drawn: the boss's rim and the holes |
| `native-zoom-far.png`, `native-zoom-far-hole.png` | far: the small holes were blobs; the hole's far rim must not show through its bore |
| `native-shaded-hidden.png` | Shaded with Hidden Edges: hidden edges stay dashed and faint |
| `native-crank.png` | a bench part (crank): fillets, bosses, tangent edges |
| `native-app-1x-full.png`, `native-app-2x-full.png` | the whole window after, at 1x and 2x |
| `web-1x-iso-detail.png`, `web-app-1x-full.png` | the browser build (Chromium, software WebGPU), the same view |

The web shots come from `node web/tests/edge_render.cjs OUT` with `FORGE_WEB_SHOTS=DIR`, at a
pixel ratio of 1 only: the headless page draws offscreen, sizing its frame by the ratio but laying
the app out at 1, so its 2x frame is a 1x app in one corner (the native shots cover 2x).

## Causes and fixes (interface/forge-render)

1. **Depth fighting** (the dashes). A line is a screen-space quad about 3 px wide at the depth of
   its centre line, lifted by 3e-4 of its distance. On a face leaning away from the eye, or at a
   concave edge where both faces lean toward it, the face under the quad's sides is nearer than that
   lift and cuts the line. Fixed as mainstream CAD does, with polygon offset: the part's face
   pipelines carry a slope-scaled depth bias of 4 px of their own depth slope (`FACE_BIAS_SLOPE`),
   capped at half a percent of the distance at the target (`FACE_BIAS_MOST`), so a face seen edge
   on (a far small hole's bore) cannot fall back behind the hole's far rim. The Equal-compare mark
   and colour pipelines carry the same bias, so they still match the faces; the pick pass keeps
   the faces' true depth, because a pick reads the point it hit back from it (tests/pick.rs).
2. **Beads at every point of a curve.** Each segment ran on past both its ends by its half width,
   so at each joint two feathered ends overlapped and blended twice: a dark dot per vertex. On a
   small hole's short segments these ran together into a blob. An end now runs on only where the
   polyline does not continue from it (`joined` in render.wgsl looks at the neighbouring segment),
   so corners between edges keep their square cap.
3. **Coarse display tessellation for small circles.** The coarser display levels allowed 45 and
   60 degrees a segment, so a 5 mm hole was an octagon or a hexagon; and a level was used once its
   chord was 1 px on screen, so a boss's crisp rim showed its corners. The coarse levels now turn
   at most 30 degrees (`CHORDS` in tess.rs: this adds segments only to small curves, a large one
   being held by its chord), and `LOD_PX` is 0.75. Display levels only: the finest level (Render
   Studio's), the kernel's geometry and the STL/3MF export tessellation are not touched.
4. **Line width ignored the display scale.** The half width was a fixed 0.7 device pixels, half as
   thick to the eye at 2x. `Renderer::line_scale` (the window's pixels per point, set by the app
   each frame) now scales lines and marks.

Lines were already multisampled (4x) with a feathered alpha edge; the sRGB handling is right.

## Cost

`forge-render --stress 4 --bench --size 1280x800` (the 15 bench parts, 1200 frames of a fixed
orbit), main and this branch run alternately on the same machine. The GPU there is lavapipe, a CPU
rasteriser, so its frame time is mostly software rasterising (research/big-render/README.md) and
is not the gate; the CPU's share and the work drawn are:

| | main | this branch |
|---|---|---|
| `cpu submit` p50 / p99 | 0.289 / 0.497 ms, 0.286 / 0.491 ms | 0.298 / 0.493 ms, 0.296 / 0.485 ms |
| frames over 16.7 ms (CPU) | 0 of 1200 | 0 of 1200 |
| triangles / segments, same view | 282 768 / 285 036 | 293 320 / 295 186 (+3.7 % / +3.6 %) |
| lavapipe frame mean | 55.8 to 58.3 ms | 59.6 to 61.6 ms |

The first version of this branch chose levels at 0.5 px with the old turns: +9 % triangles and
about +17 % lavapipe frame time for the same look; the turn cap gets it for +3.7 %. The extra
triangles are GPU load, to be confirmed on real hardware. GPU memory is unchanged: every level
was already uploaded, the choice only picks which one is drawn (the coarse levels themselves have
a few more triangles: the check part's 0.25 mm level 280 to 348).

## Tests

- `tests/pick.rs` caught the pick pass reading a biased depth back as the point it hit (1.1 mm
  off), so the pick's faces stay unbiased.
- `tests/measure.rs` (`the_two_selections_are_marked_each_in_its_own_colour`) looked at the
  second selection's colour at a pixel one away from the first selection's outline, which marks
  draw over everything. With the circle in finer segments the outline crossed it. The test now
  looks toward the back of the boss's top; what it asserts is unchanged.
- `web/tests/edge_render.cjs` is new: the check part in the browser build, drawn with edges, and
  its shot.
- No pinned render shot changed. The kernel, `tess.rs` and the export paths are untouched, so
  kernel output and STL/3MF are bit-identical.
