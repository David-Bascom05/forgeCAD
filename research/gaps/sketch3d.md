# 3D sketch: design

Status: design for review. The implementation follows on `claude/repo-review-mbdrlj-gaps-sketcher-3d`,
after the sketcher PR (construction, trim/extend, drag, regions).

## What it is for

A 3D sketch is a set of points and curves in space, held by constraints. It gives the paths and
frames that a planar sketch cannot:

- a sweep's path that leaves a plane (a pipe run, a handrail, a wire harness);
- the members of a space-frame weldment;
- a coil's or loft's rail;
- reference geometry that later features snap to (`p.x`, `l.dir`).

It makes no regions and is never a profile.

## Language

```
sketch run(on: space) {
  a = pt3(0, 0, 0)                        fixed point (coordinates in the part's frame)
  b = near3(100, 0, 0)                    free point (a starting guess)
  c = pt3(base.end.center)                a point of the part: placed there, read afresh
  l1 = line(a, b)                         line between points (or (x, y, z) tuples)
  l2 = line(b, near3(100, 80, 40))
  r = arc(from: l1, to: l2, r: 10)        a bend: tangent to both, at their shared end
  s = spline([a, near3(50, 20, 10), b], start_slope: l0.dir)
  h = helix(axis: base.axis, r: 20, pitch: 5, turns: 3)
  along(l1, x)                            parallel to a world axis (x, y, z) or a direction
  on(b, base.end)                         a point on a plane or planar face
  on(b, wp1)                              ... or a work plane
  perpendicular(l1, l2)  parallel(l1, l2)  equal(l1, l2)
  distance(a, b, 120)  length(l2, 80)  angle(l1, l2, 30deg)
  coincident(p, q|line)  tangent(l, s)  fix(p)
}
pipe = sweep(sec.c, along: run.path(l1, r, l2))   one chain, in order
frame = members(run, section: ..)                 every line a member
```

- `sketch NAME(on: space) { .. }` is the sketch block, with the space in place of a plane, so the
  grammar does not change. Coordinates are in the part's frame. Inside a component, they are in
  the component's frame.
- Row names follow the 2D sketch's: `l1.a`, `l1.b`, `l1.dir`, `r.center`, `s.0`. Members give
  points (`.x .y .z` as lengths), directions and frames: `l1.frame` has z along the line.
- `S.path(..)` chains the named curves in order. A gap is `PathGap`; a corner is allowed, and
  the sweep's `corners:` option (PLAN 2c) decides how it is turned.
- Construction: `construction: true` on any curve, as in 2D.
- The 2D sketch's errors carry over: `SketchConflict` names the rows, and `UnderConstrained` is a
  warning with the count left.

## Solver

The 2D solver (`forge-sketch`) is not changed, so existing sketches solve bit for bit as
before.

A new `forge-sketch::space` module carries the same Newton / least-squares solver. Each point has
three parameters, and the residuals are written in 3D:

| constraint | residuals |
|---|---|
| coincident (point, point) | 3 |
| point on line | 2: the cross product's two components most normal to the line |
| point on plane | 1 |
| along an axis | 2 |
| parallel | 2 |
| perpendicular | 1 (dot) |
| distance, length | 1 |
| angle | 1 (cos of the angle) |
| tangent (line, arc) | 2 |
| fix | 3 |

- Ties are made the same way as in 2D, so coincident and fixed points are tied out of the
  system.
- The analysis gives degrees of freedom, redundant rows and conflicting rows from the Jacobian's
  rank.
- Dragging gives `drag_all` in 3D, with the target projected onto the view plane through the grip.

Curves:

- **Line**: two points.
- **Arc**: a centre, two ends and a normal. The normal is a parameter (two angles), held so that
  both ends are at one radius in the arc's plane.
- **Spline**: a cubic through its points, or on control points (the 2D spline's code, in 3D).
- **Helix**: exact, from an axis, a radius, a pitch and the turns.

Kernel output: `forge_geom` curves in 3D (`Line`, `Circle` arc, `Spline` (NURBS), and the
helix as an exact rational approximation already used by `coil`). These feed `sweep`'s path
(`PathSeg` takes 3D curves now; the sweep checks a path's continuity, not its planarity) and
`members`.

## App

- **Start 3D Sketch** goes on the Sketch tab's Create group. It needs no plane: it opens on the
  part's frame with the view where it is.
- Drawing:
  - Clicks land on the active plane. That is the plane under the pointer (a face or a work
    plane), else the plane through the last point square to the view's most-facing world axis.
  - Tab cycles which world plane (XY, YZ, ZX) is active. The triad at the last point shows it.
  - X, Y or Z held locks the next segment to that axis. It writes `along(l, x)`, as SolidWorks'
    3D sketch does with Tab and its axis constraints.
  - A click on a part vertex or edge snaps there, written `pt3(<anchor>)` or `on(..)`.
- Dimensions: the Dimension tool measures true 3D lengths and angles, with the label placed in the
  view plane.
- Drag uses the same press–move–release as 2D. Targets are on the view plane through the grip, and
  the status line shows the degrees of freedom left.
- Finish writes the block with the same minimal write-back as the 2D sketcher: kept statements
  keep their bytes, and changed numbers are edited in place.
- The browser shows the block as `run` with a 3D sketch icon; `Edit Sketch` reopens it.

## Tests

- **Solver.** Each constraint's residuals are checked against finite differences. A rectangle
  bent out of plane (a pipe run) solves to its dimensions. Drag holds a fixed point. Degrees of
  freedom are counted for a free line (6), for a line along x through a fixed point (1), and for
  a fully dimensioned run (0).
- **Language.**
  - `sketch NAME(on: space)` rows and their errors.
  - A sweep along a 3D path whose volume is exact: a circle swept along an L made of two lines
    and a bend radius gives two cylinders and a torus quarter.
  - `members` on a 3D sketch's lines.
  - Every existing `sketch` test, which must solve identically (no 2D code is changed).
- **GUI** (headless): Start 3D Sketch, three lines drawn with axis locks, a bend, Finish. The
  text written is checked. Then sweep a profile along it, and take shots for the UX review.

## Size and order

XL. The order:

1. The solver module and its tests.
2. The language block and its curves, sweep's 3D path, and members.
3. The app's drawing tools, snapping, axis locks and drag.
4. Write-back, then docs and `help forge`.

The 2D sketcher is never touched, so that bits and solves stay identical.
