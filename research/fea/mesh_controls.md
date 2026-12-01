# Manual mesh controls

A study records every manual change to its mesh as text: one `mesh_controls` list of
operations, each anchored to a place in the part frame (mm), not to element or node numbers.
After any change to the CAD or the recipe, the study remeshes and replays the list in order.
Each control either reattaches and applies, or the study reports exactly why it did not. A
control that doesn't reattach never fails the study.

```
mesh_controls = [
  ("size", (30.0, 16.0, -1.0), 6, 1),      # radius mm, size mm
  ("edge_size", (0.0, 16.0, -1.0), 2),     # size mm
  ("smooth", (31.0, 11.66, -1.0), 6, 3),   # radius mm, passes 1–20
  ("collapse", (4.62, 2.51, -1.0)),
  ("lock", (31.0, 11.66, -1.0), 6),        # radius mm
  ("swap", (18.2, 9.4, -1.0)),
  ("split", (12.0, 6.1, -1.0)),
]
```

| Operation | Anchor | Does | Refused when |
| --- | --- | --- | --- |
| `swap` | the edge whose midpoint is nearest, within a quarter of its length | flips the shared diagonal of its two triangles | the edge is a CAD rim, the patch isn't convex, or a result breaks the size or quality limit |
| `split` | as `swap` | bisects both triangles at the midpoint | as `swap`, or the midpoint doesn't survive placement on the sheet |
| `collapse` | as `swap` | merges a free end into the other end (both free: into the midpoint) | both ends are on a CAD rim or locked, the ends share more than two neighbours, or a changed triangle inverts or breaks a limit |
| `smooth` | the nodes within `radius` | relaxes the free ones over `passes`, keeping each move only if it improves its triangles' worst quality | no free node in the region |
| `lock` | the nodes within `radius` | holds them against later collapse and smoothing | no node in the region |
| `size` | a disc of `radius` | makes the mesh with edges of at most `size` inside it, growing 0.4 mm per mm back to `size_mm` outside: the boundary along it, a graded interior and the smoothing all keep the local size | no element in the region; a size past the meshing budget is an error that says what to change |
| `edge_size` | the CAD edge nearest the place, within half `size_mm` | spaces that whole edge at `size`, finer or coarser than its loop's own size but never past `size_mm` (said in the report when capped); a circle also keeps `max_chord_mm` | no CAD edge within reach, or two equally near (a corner) |

Sizes act when the mesh is made, before every edit in the list; the edits then act on the sized
mesh in order. With no size control the mesh is exactly the one made before sizes existed.

Two edges equally near an anchor make the anchor ambiguous, and the control is reported as such.
A solid (Tet10) study takes `split` and `face_size` controls:

| Operation | Anchor | Does | Refused when |
| --- | --- | --- | --- |
| `split` | the cell whose corner centroid is nearest, within a quarter of its longest corner edge | splits it at the centroid | the cell will not split (a boundary cell, an inverted child) |
| `face_size` | the CAD face nearest the place, within half `size_mm` | meshes that face's edges at `size`, never past `size_mm` (said when capped); the study meshes with the general (unstructured) mesher, which sizes any face | no CAD face in reach, or two equally near (an edge or corner); a revolved quarter sizes its refine face only |

The refine face's `local_mm` and the face sizes share one per-face size map, so a study without
face sizes meshes exactly as before. Folded sheets refuse controls for now.

**Report.** `forgecad fea STUDY` prints one line per control:

```
mesh control 2 collapse at (4.62, 2.51, -1): applied, node 124 merged into node 123
mesh control 1 split at (30, 16, -1): not reattached, no edge midpoint within tolerance
```

**Editor.**
- Select an element: by clicking it, with Locate worst element, or with Go to element.
- Under the selected element, Size here, Smooth here and Lock here act on a region; the radius
  is the mesh size and the size a quarter of it unless typed.
- Edit mesh edge offers Swap, Split and Collapse. Each is weighed on a copy of the mesh, exactly
  as the replay will run it, and offered only where it applies; otherwise the reason is shown.
- Edge size, on a CAD rim edge, sets that CAD edge's spacing; the field shows its current one.
- On a solid, pick a face on the part, then Size this face (half `size_mm` unless typed).
- The Mesh controls list shows every control with its status. Selecting one marks its anchor in
  the view and gives Remove. Undo, redo and save work as for any study edit.

**Tests.**
- `interface/forge-fea-lang/tests/mesh_control.rs` checks:
  - exact replay;
  - reattachment after a bore change;
  - collapse, smooth and lock limits;
  - strict reading;
  - that the editor's offer agrees with the replay on every edge;
  - that sizes grade the mesh within their bound, keep the quality limit, follow a bore change,
    refuse with their reason, cap an edge size at `size_mm` and stay within the meshing budget.
- `interface/forge-fea-lang/tests/solid_face_size.rs` checks a face size on the blind pocket's
  floor (more cells, the quality limit, exact replay), the cap, both refusals, a swept study
  switching to the general mesher and a revolved quarter's refusal.
- `interface/forge-render/tests/fea_controls.rs` and `web/tests/fea_controls.cjs` drive the
  editor and compare its mesh with a fresh native preparation of the saved text.
