# Sketch mode: square on, by a parallel lens

The owner's report: "in sketch mode we are still getting perspective on the part, not 2D." Opening a sketch
turned the view square on to its plane, but it kept the camera's projection. With **Settings > Display >
Projection = Perspective**, a sketch was drawn in perspective: the bores of holes showed as crescents
that shifted with where each hole sat in the frame. With the default (Orthographic) setting it was already
right.

Now (as in SolidWorks, Onshape, Fusion):

- Entering a sketch (a new one, editing one, or Look At) turns the view square on to the plane **and**
  to the parallel lens, animated as any view change. On and parallel to the plane, shapes show their
  true shape at one scale everywhere in the frame.
- Orbiting while sketching keeps the parallel lens. Switching Projection to Perspective while sketching
  still does what it says: it is the user's own choice.
- Closing the sketch (Finish, Cancel, anything that closes it) animates back to the view from before,
  in the projection now chosen in Settings.
- The parallel lens is the app's existing one (`Camera::set_parallel`: the eye 1000 radii back, the
  field narrow). Its parallax is at most `depth × width_px / (2 × 1000 × radius)`, about 0.1 px for these
  holes in a 1920 px wide view, at any zoom (the unit test pins it at under 0.25 px for a 12 mm bore at the
  frame's corners). The pixel-to-plane mapping that sketch picking and snapping use (`Camera::ray`,
  `pixel_of`) now works from the target rather than the far eye, so it is exact (a hundredth of a pixel)
  at the frame's corners as at its centre, for a 10 m part as for a 100 mm one.

Shots (`forge-app plate.fg --size 1400x900 --view 30 40 ..`, lavapipe):

| | |
|---|---|
| `before-sketch-perspective.png` | before: `--settings perspective.toml --edit top`, bore walls visible |
| `after-sketch-perspective.png` | after: the same, holes are circles |
| `compare-sketch-perspective.png` | the plate cropped, before then after, at 2x |
| `before-entering.png` | the 3D view in perspective, before a sketch |
| `after-sketch-xy.png` | `--start-sketch`: square on to XY, parallel |
| `after-sketch-closed.png` | then `--click tool:Cancel`: back to the 3D perspective view exactly |

Tests: `camera::tests::a_sketch_view_maps_pixels_to_its_plane_exactly_and_sees_no_bore_walls`,
`tests/shell.rs: a_sketch_is_seen_square_on_by_a_parallel_lens_and_closing_it_goes_back`.
