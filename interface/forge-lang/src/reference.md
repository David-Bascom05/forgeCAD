# Forge (.fg) reference

A part is a program. Its statements make named features in order; each feature is built as it is
made, so later anchors and selections read the part as it stands. Units: mm, angles in degrees
(`30deg`). `fg run F.fg` checks, builds and reports every feature; `fg check F.fg` stops before the
kernel; `fg edit F.fg 'OP'` applies a typed edit.

```
shared L = 60                       # params: the only place numbers belong
shared t = 6                        # shared: read by several features
param top.r = 8                     # a param of feature `top`
param round.r = 2

sketch plan(on: xy) {               # the first feature may sit on a world plane
  outline = rect(corner: (0, 0), size: (L, L / 2))
}
base = extrude(plan, t)
sketch top(on: base.end) {          # every later sketch sits on an anchor
  c = circle((L / 2, L / 2 / 2), r) # r is top.r
}
boss = extrude(top.c, t)
round = fillet(edges(of: boss, crease: "convex"), r)
expect volume = 11966 +- 0.1%
```

## Lexical

`#` starts a comment. A comment line `# units in` (or `cm`, `m`, `ft`, `mm`) is the part's
own unit for people: the app shows lengths and takes bare numbers typed in it, converting to mm as
it writes them; the text's numbers stay mm and nothing builds from the line. `#~ID ` starts a line
`Suppress {id}` took out of the build (`#~ID< `, `#~ID> `: one it put on a line of its own). Numbers: `12`, `0.5`, `1e3`, with a unit `mm`, `in` or `deg` written right after the digits. `in` is inches, a length, 25.4 mm exactly (`0.063in` is 1.6002 mm). A unit is the letters glued to the number, so `5in` is always a number in inches; `5 in OCC`, with a space, is a number and the keyword `in` (proved: LexUnits.lean). A minus sign
directly before a digit, where no value precedes it, is part of the number (`-1`, `(-1, 2)`);
`a -1` and `a - 1` subtract. Strings: `"M6"`. Names: letters, digits, `_`. Keywords: `shared param
fn for in if else return expect and or not true false sketch path at component` (`at:` is still a keyword
argument). A line break ends a statement,
except inside `( )` and `[ ]`; `;` also ends one.

## Statements

```
shared NAME = EXPR                  a param every feature may read
param FEATURE.NAME = EXPR           a param of one feature (and what it makes)
param FEATURE[KEY].NAME = EXPR      that param for one loop instance only (SplitInstance writes it)
NAME = EXPR                         a binding; when EXPR makes a feature, NAME is its id
sketch NAME(on: PLANE, at: POINT) { ROWS }
component NAME(p: DEFAULT, ..) { STATEMENTS }   a part as a function of its params (see Assemblies)
path NAME(start: P) { SEGMENTS }    inside a sketch: a chain of segments
for VAR in RANGE|MAP|LIST { .. }    for K, VAR in ..: K is the key (index or label)
if COND { .. } else { .. }          `} else` on the same line
fn NAME(A, B: Type, C = DEFAULT) { .. return EXPR }
return EXPR
expect METRIC [= < <= > >=] VALUE [+- TOL[%]] [at PARAM = VALUE, ..]
```

Expressions: `+ - * / ^`, comparisons `== != < <= > >=`, `and or not`, `a if c else b`, ranges
`0..n` (end excluded) and `0..=n`, lists `[a, b]`, comprehensions `[e for x in xs if c]`, tuples
`(x, y)` (a 2D point or vector), keyed maps `{left: e, right: e}`, calls `f(a, key: b)`, members
`a.b`, indexing `a[i]`. Methods and members bind tightest: `-a.b` is `-(a.b)`.

## Names, ids and single assignment

- A name is bound once. Rebinding it, or binding a name a visible param or an enclosing scope
  already has, is the error `Rebind`. A name may not hide a built-in (`ShadowsBuiltin`).
- A feature's id comes only from syntax: the name it is assigned to, the call path, and loop keys.
  `bolt = hole(..)` at top level is `bolt`; inside `for i in 0..4` it is `bolt[0]`..`bolt[3]`;
  inside `for c in {lf: .., rf: ..}` it is `bolt[lf]`, `bolt[rf]`; inside `lug = boss(..)` a
  statement `hub = ..` of the function body is `lug.hub`. Ids never come from evaluation order,
  list positions, values or strings.
- A loop over a plain list may compute values but may not make features or sketch entities
  (`PositionalId`): its positions shift when the list is edited. Loop over a range or a keyed map.
- After a loop, every name its body bound is a map from key to value: `bolt[2]`, `bolt.lf`.
- A feature made anywhere but the right side of an assignment has no name (`UnnamedFeature`).
- References are absolute: `h[5]` with four instances, or `h[-1]`, is `IndexOut`. There is no
  "last".

## Params, dimensions and provenance

Dimensions: `Length` (a bare number in a param, or `mm`), `Angle` (`deg`), `Count` (`count(4)`),
`Ratio` (`ratio(0.5)`). Lengths add to lengths; `Length * Count` and `Length * Ratio` are lengths;
`Length / Length` is a Ratio; `Length * Length` is an Area (`sqrt` of an Area is a Length); trig
takes Angles and gives Ratios. Mixing them otherwise is the error `DimMismatch` or `WrongDim`; a
size is never a count, and a count over a size is nothing. A bare number takes the other side's
dimension, in a param too: `W / 2` and `W * 0.25` are Lengths, `1 / n` a Ratio; a param whose
value is still bare is a Length (`shared t = 6`). A bare number times a Ratio is a Ratio:
`shared k = 38 * sin(60deg)` is a Ratio; write `shared pcd = 38` and use `pcd * sin(60deg)`.

A param's right side may be any expression of earlier params: shared ones, the same feature's own,
and another feature's by its full name (`param bore.r = hub.r - 1`): an explicit link, shown as a
relation. List and tuple params hold data (`shared sae6 = [(1, 7.6), (2.6, 6.3)]`).

**Measured values** follow the part: on a selection of the part as it stands where they are
written, `A.distance(B)` and `A.angle(B)` (faces, edges or vertices, one each: parallel planes
exactly, else the closest of dense samples; an angle needs two flat faces or straight edges),
`.radius` (a round face or edge), `.area` (faces, summed, exact) and `.length` (edges, summed):
`shared gap = base.end.distance(lid.start)`. A param defined so is **measured** (`fg run
--json`'s `measured`): it changes when the geometry does, and `SetParam` on it is
`MeasuredParam` (edit what it measures). What cannot be measured is `Measure`; checking without
the kernel gives an unknown value.

**Configurations** (a part family in one file): `configs(default: ROW, ROW: {K: v, ..}, ..)` is
the part's one table, each row a keyed map of the same keys; it evaluates to the chosen row, so
`shared L = size.L` reads its L:

```
shared size = configs(default: "small",
  small: {L: 40, W: 20, t: 4},
  large: {L: 80, W: 40, t: 6})
shared L = size.L
```

`default:` names the row built. Another is chosen by writing its name there: `fg run F --config
large` (`forgecad build F --config large`), or in an assembly `part(F, config: "large")`, a part
of its own (`F|config:large`, its own BOM line; with `with:` too is `NotWith`). An unknown row is
`UnknownConfig` (its rows listed); rows of different keys, a row named twice, or a second table
are `Configs`. `query F configs` lists the rows, their values and the one built.

A row is also a **model state** through two keys that are no values: `suppress: ["boss", ..]`
takes those statements out of the build when the row is built, and every later statement that
reads what they bind (the Suppress op's closure; only statements after the table); in an
assembly, `instances: {occ: "suppressed" | "hidden"}` suppresses an occurrence (as
`suppressed: true`) or hides it (listed for views and Simplify). `--state ROW` is `--config
ROW`; a derived document names a state as `"F.fg#ROW"` (`configs::source`).

Inside feature F's statement (its sketch rows, its call's body), a bare name finds F's own param
first (an instance's own, `F[2].x`, before `F.x`), then names bound in scope, then shared params.

Every number records where it came from:
- **driving**: exactly one param read by name. `SetParam` on that param is its editable handle.
- **driven**: an expression of params. It has no handle; edit its inputs.
- **const**: a structural constant.
A param whose value was **observed** (a loop bound, an index, a comparison, a selection's filter
value, a solver's input) is structural: editing it re-runs evaluation; editing any other param
only re-reads the stored formulas. `fg run --json` lists, for every param, its value, links,
whether it is structural, and every feature its values drive.

## Placement

Planes, points and axes come from anchors. The world planes `xy`, `xz`, `yz` (and world directions
`X Y Z` in `plane(..)`) are for the first feature; after it they are the lint `WorldAfterFirst`.

```
sketch S(on: PLANE, at: POINT)      at: the plane's origin moves to POINT dropped onto it
offset(PLANE, d)                    the plane moved d along its normal
rotate(PLANE, about: AXIS, by: A)   the plane's normal turned about an axis lying in it
                                    (origin on the axis, x along it)
plane(at: POINT, normal: DIR, x: DIR)   x optional: then any square to the normal
axis(P, Q)                          the axis through two points
mid(LINE)                           a sketch line's midpoint, as a 3D point
```

PLANE: a sketch (its plane), `S.plane`, a planar face set (`E.end`, `E.side(l)`), or a plane value.
POINT: a sketch point or circle centre (`S.c`, `S.l.a`), a point value, an axis. AXIS: a sketch
line, `axis(P, Q)`, `E.axis`, `F.axis` of a cylindrical face. DIR: `F.normal`, `S.l.dir`, an axis.

## Sketches

Coordinates are the sketch plane's, from its origin. Points written as coordinates are fixed;
`near(x, y)` is a free point (a starting guess). The solver (forge-sketch) holds every constraint;
tangency is never written as computed numbers.

```
p = pt(x, y)                        fixed point (listed in S.points)
q = near(x, y)                      free point
l = line(a, b, construction: false) a, b: points or (x, y)
a = arc(center: c, from: p, to: q, cw: false)
c = circle(center, r)
e = ellipse(center: P, major: P, b: r)   major: one end of the major axis; b: the semi-minor axis
e = earc(center: P, major: P, b: r, from: P, to: Q, cw: false)   an arc of that ellipse, its
                                    ends held on it, counter-clockwise from `from` to `to`
r = rect(corner: (x, y) | center: (x, y), size: (w, h))   sides 0..3: bottom, right, top, left
s = slot(a, b, r)
h = hull(ITEM, ITEM, ..)            convex outline, counter-clockwise: an item is a point or
                                    disc(center, r); lines tangent to the discs, arcs round them.
                                    Segments in order: for each item, its arc (discs only), then
                                    the line to the next item (four discs of one r at a
                                    rectangle's corners inset by r: a rounded rectangle)
o = poly([P, ..], closed: true)     side k runs from point k to point k+1
s = spline([P, ..], closed: false)  the cubic through the points (centripetal, C2), open with
                                    natural ends unless `closed: true` (periodic, through the
                                    first point again); points apart (`SplinePointsMeet`).
                                    cv: true, a B-spline the points
                                    pull as its control vertices (cubic, lower with under four
                                    points, or five closed; closed unless `closed: false`);
                                    `degree: n`, `knots: [k, ..]`
                                    (points + degree + 1 of them, never falling), `weights:
                                    [w, ..]` (one a point) make it one on control vertices,
                                    open (`cv` and `closed` follow: `cv: false` or `closed:
                                    true` with them is `NotWith`); `start_slope: (dx, dy)`,
                                    `end_slope: (dx, dy)` set the through-curve's slope at an
                                    end (its rate along it, length counts), open
path o(start: P) {                  a chain: line(to: P, tangent: false), tarc(to: P)
  line(to: P)                       (an arc tangent to the segment before), spline(through:
  tarc(to: P)                       [P, ..], to: P, tangent: true), close()
  close()
}
```

Every curve and shape takes `construction: true` (line, arc, circle, ellipse, earc, rect,
slot, hull, poly, spline, and a `path` block's header: `path o(start: P, construction: true)`):
it is solved with the rest, so constraints hold it and other geometry can lean on it, but it is
no side of any region. A shape marks every segment it makes. Off by default.

A sketch's regions are its loops, each hole inside its outline. Loops may touch, tangent or at a
corner: what cannot exist is the solid, not the sketch, so the result decides (an extrude whose
hole touches its outline is the kernel's `ZeroThickness`, saying where; a cut whose touch lies
outside the part builds). A loop that crosses or touches itself, or two loops crossing or
overlapping, is `SketchProfile` naming the two entities; a knife edge (a line leaving tangent
along the arc it came on) is not a crossing.

Curves that cross still bound regions: `S.region(at: (x, y))` is the face of the sketch's
arrangement round that point (lines, arcs and circles cut exactly where they meet, an end landing
on a curve cuts it there, dangling lines left out, islands inside it its holes), and it is a
profile anywhere one is taken: `extrude(S.region(at: (10, 10)), 5)`, `cut(..)`, `revolve(..)`, or
several in a list. The point is found afresh each run; one in no closed region is `SketchRegion`
at the `at:` (an edit that moves the curves past it says so). A curve cut into pieces names its
walls by its own name: `E.side(S.c)` is every piece of `c`'s wall. Construction takes no part. A
spline or ellipse takes part whole (one that crosses another curve away from its ends is
`SketchRegion`, as are two curves lying along each other). The app's profile pick writes this
form for a click inside crossing curves.

A sketch in space is the same block `on: space`: no plane, coordinates in the part's frame,
held by constraints in three dimensions (for a pipe run, a rail, a space frame no plane holds):

```
sketch run(on: space) {
  a = pt3(0, 0, 0)                    fixed point; pt3(P) a point of the part (base.end.center)
  b = near3(90, 0, 0)                 free point (a starting guess)
  o = near3(90, 0, 10)
  d = near3(100, 0, 10)
  l1 = line(a, b)                     points of this sketch, or (x, y, z)
  bend = arc(center: o, from: b, to: d, normal: (0, -1, 0))   counter-clockwise about normal
  l2 = line(d, near3(100, 0, 60))
  s = spline([P, ..])                 through its points
  along(l1, X)  along(l2, Z)          a line along a direction (X Y Z, a line's .dir, (x, y, z))
  on(o, xz)                           a point on a plane (or face), or on a line of this sketch
  tangent(l1, bend)  tangent(l2, bend)   the line along the arc's tangent at their shared end
  distance(l1, 90)  distance(b, o, 10)  angle(l1, l2, 90deg)
  coincident(p, q|line)  parallel(l, m)  perpendicular(l, m)  equal(l, m)  fix(p)
}
pipe = sweep(sec.c, along: [run.l1, run.bend, run.l2])
```

Its words (`pt3 near3 along on`, and `line arc spline` and the constraints in their 3D sense) are
its own: outside one they are nobody's, so a part's own `along` or `on` stays its own. Members:
`run.l1`, `l1.a`, `l1.b`, `l1.dir`, `bend.center`, a point's `.x .y .z`; a point of it is a
point of the part. It makes no regions. A conflict is `SketchNotSolved`; freedom left is the
warning `UnderConstrained` with the count. World planes and axes are its own frame's, never
`WorldAfterFirst`.

Text in a sketch:

```
label = text(STRING | [LINE, ..], at: (x, y), size: s, font: "Open Sans", bold: false, italic: false,
             align: "left"|"center"|"right", angle: A, spacing: 0)
raised = extrude(top.label, h)        every glyph region; cut(top.label, d) engraves
raised.side(top.label[k])             the walls of the k-th drawn character (blanks draw nothing)
raised.end  raised.start              every glyph's cap
```

The glyphs are drawn exactly as the font holds them, fixed in the sketch: a line stays a line, a
TrueType quadratic is a degree-2 control spline on its three points, a CFF cubic a degree-3 one on
its four. `size` is the em; the baseline starts at `at` (aligned by the line's advance), turned by
`angle`; a list of strings, `text(["FIRST", "SECOND"], ..)`, sets each line the font's
ascender − descender + line gap below the one before (a string holds no line break).
`font:` is a shipped family (Open Sans 1.10: Regular, Bold; Source Sans 3:
Regular, CFF outlines; SIL OFL 1.1) or a .ttf/.otf file beside the part, which is its one face
(`bold`/`italic` must be its own). The text's regions are only its own glyphs' (whatever else
the sketch draws): a glyph's region is the union of its parts' (a composite glyph's components:
Å is A and a ring, Ç is C and a cedilla, overlapping), each part's being its outside contours
with the counters inside them as holes, which loop lies inside which decided exactly. Contours
that cross within one part, or are drawn over each other by two characters (crossing or
touching: neighbours kerned into each other), are refused: within a part `SketchProfile`, between
characters `Text GlyphsMeet` naming them, which `spacing: d` (a length added after each character)
sets apart. A missing glyph, family or style, or nothing drawn, is `Text` (`NoGlyph`, `NoFamily`,
`NoStyle`, `Empty`).
Names: segment s of contour c of the n-th `ch` of the string is `label.ch#n.c.s`, so a glyph's
faces keep their names while other characters come and go, and when the text moves, turns or
resizes; the extrude of several regions names each region's caps by its outline's least
segment. `next` and `upto` do not take several regions (`NotWith`).

A loop value (rect, slot, hull, poly, path) indexes its segments: `o[2]`, `o.segs`. Entity
members: points `x y`; lines `a b dir`; arcs `center a b`; circles `center`; arcs and circles `axis` (through
the centre, square to the sketch).

Constraints (bare statements): `tangent(a, b)` (lines, arcs, circles, a spline's end),
`coincident(p, q|line|circle)`, `horizontal(l)`, `vertical(l)`, `parallel(l, m)`,
`perpendicular(l, m)`, `equal(a, b)`, `midpoint(p, l)`, `distance(p, q|l, d)`, `distance(l, d)`,
`radius(c, r)`, `angle(l, m, A)`, `fix(p)`, `concentric(c, d)` (circles, arcs), `collinear(l, m)`,
`symmetric(a, b, l)` (two points, lines end for end, circles or arcs, mirrored about line l),
`hdistance(p, q, d)`, `vdistance(p, q, d)` (q's x, or y, less p's is d, in the sketch's axes). A conflict is `SketchConflict` naming the rows;
freedom left is the warning `UnderConstrained` with the count.

`project(EDGES | FACES | POINT | AXIS, approx: TOL)` lays 3D geometry of the part as it stands on
the sketch's plane, fixed there (read afresh every run): lines, circles, arcs, ellipses exactly; a
general curve only with `approx` (a fitted cubic within TOL, else `NeedsApprox`); an axis only
seen end-on (else `NoImage`). One curve gives an entity, several a loop; a face gives its
boundary. Bind the edges outside the sketch (`pe = edges(of: peg.end)`, then `c = project(pe)`).
The app's Project Geometry writes this form: each edge or face clicked, by the anchor that names it,
bound above the block (`sk1_src1 = edges(between: (base.end, base.side(s.r[0])))`), then
`j1 = project(sk1_src1)` in it.

`import("plate.dxf", layer: "CUT")` in a sketch lays a DXF's 2D geometry on it, fixed where it
lies: LINE, CIRCLE, ARC, LWPOLYLINE and POLYLINE (bulges as arcs), ELLIPSE, SPLINE (through its
fit points, else points on it), in mm whatever the file's `$INSUNITS`. `layer:` takes a name or a
list, every layer without it. One curve gives an entity, more a loop, as `project` does. A layer
the file hasn't is refused with the layers it has; text, dimensions and blocks are left out.
Outside a sketch, `import` is the solid import (STEP, IGES, Parasolid, BREP).

Lines for constructing points: `shift(LINE, d)` (moved d to the line's left, into a
counter-clockwise loop), `hline(y)`, `vline(x)` (in this sketch), `meet(LINE, LINE)` (where they
cross, as `(x, y)` in this sketch). LINE: a sketch line of any sketch, or one of these.

Helpers: `polar(n: count, r, start: A)` gives n points round the origin. Math: `sqrt sin cos tan
asin acos atan atan2(y, x) abs min max len pi`. Index arithmetic on counts: `div(k, n)` (the
whole quotient) and `mod(k, n)` (the remainder), so `xs[mod(k, 3)], ys[div(k, 3)]` walks a grid.
`k / n` of counts is a count only where it comes out whole (else a Ratio): use `div`.

## Features

```
extrude(PROFILE, d | sym(d) | two(f, b) | thru | thru_all | next | upto(FACES | WORKPLANE | SKETCH, offset),
        taper: A, along: DIR, flip: false, new: false, bodies: BODIES)
                                    adds (a new body for the first solid, or with new: true)
cut(PROFILE, d | ...)               into the material: against the sketch normal
intersect(PROFILE, extent)          keeps what lies inside
revolve(PROFILE, axis: LINE, angle: A | sym(A) | two(A, B) | upto(FACES | WORKPLANE | SKETCH, offset: A),
        cut|keep|new: true, bodies: BODIES)   LINE: a line of the same sketch (construction
                                    or not; a plain line that is no side of the profile is
                                    left out of it), or an AXIS lying in its plane: a work
                                    axis, `axis(E.start, E.end)` of a straight edge, `F.axis`,
                                    or the origin's `X`, `Y`, `Z` (else `BadValue`)
hole(..), thread(..)                see Holes and threads
fillet(EDGES, R, from: POINT, setbacks: [(POINT, d) | (POINT, EDGES, d)], only: false, conic: RHO)
fillet(groups: [(EDGES, R) | (EDGES, R, POINT), ..], setbacks: .., only: false, conic: RHO)
                                    R: r | vary(a, b) (linear along each edge) |
                                    vary([(t, r), ..]) (radii at fractions t of the way, 0 to 1,
                                    increasing; a smooth law through them). from: the vertex at
                                    POINT each edge's law starts from; setbacks: how far along
                                    the edges from the corner at POINT (one edge, or all) the
                                    blends stop; only: the edges named, not their tangent chains;
                                    conic: a conic section in place of the ball's arc (below)
chamfer(EDGES, d, d2: D | angle: A, face: FACE, corner: "patch"|"point")
                                    d back along both faces; with d2, d along FACE and d2
                                    along the other face of each edge; with angle, d along
                                    FACE and the cut leaving it at A. FACE: one face bounding
                                    every edge (`OneFace`). corner: three chamfers meeting at a
                                    corner get a flat triangle (patch) or run on to a point
shell(t, open: FACES, out: false) hollow to walls t thick (out: outside the skin), FACES open
  walls: [(FACES, t2), ..]          those faces' walls t2 thick instead (a thick floor, a thin
                                    side); each > 0
```

A conic fillet (`conic: ratio(RHO)`, 0 < RHO < 1, one for the whole fillet) touches each face
where the circular fillet of the same R does, r tan(phi/2) from the edge for faces turning by phi,
so R is the setback's measure, not a radius of the result. Between those two feet its section is
the conic tangent to both faces there: the rational quadratic through foot, apex and foot, the
apex where the faces' tangent planes meet in the section's plane, with middle weight
RHO / (1 - RHO). RHO is the shoulder ratio: the section crosses the line from the chord's middle
to the apex RHO of the way along it. 0.5 is a parabola, below it an ellipse, above it a
hyperbola; the circle is RHO = cos(phi/2) / (1 + cos(phi/2)), 0.4142 at a right angle. This is
Onshape's conic fillet: its `radius` and `rho` are R and RHO. The surface is exact: on a
straight edge the conic swept straight, on a circular edge between surfaces turned about one
axis the conic turned, on any other edge (a post's root on a round bar) the conic carried along
the ball's path in its section plane. Tangent chains meet in a shared conic section, two blends
beside a sharp edge mitre (in the plane between them where one is the other's mirror image), and
a blend runs out into the faces across its end. Refused, typed, at the place, where no exact
conic stands: `ConicVertex` where the circular fillet would close a vertex with its ball (three
blends at a corner, a pivot, a ball rolled on over the next face) or a setback is asked;
`ConicEdge` for a varying R, a ball resting on a rim, beyond a smooth edge or across a face, or
faces folding back to within a degree of each other; `BadValue` for RHO outside (0, 1).

PROFILE: a sketch with one region, or one of its loops or closed entities (`S.outline`, `S.c`).
A negative depth runs the other way. `upto(SKETCH)` ends on the sketch's plane (an edit
moving the sketch moves the end); `offset` runs on past it (negative: short of it). `taper:` takes a depth only: with `sym`, `two`, `thru`,
`thru_all`, `next` or `upto` it is `NotWith`; on an outline with a spline side it is
`TaperOnCurve` (the kernel's draft has no exact leaning form for a free curve).
`along: DIR` slants the walls that way (a depth, `sym`, `two`, `thru`, `thru_all`: each end
square to the sketch's normal, the depths measured along it); with `next` or `upto` it is
`NotWith`. `flip: true` runs `thru` or `next` the other way (an extrude backwards, a cut out
along the normal); on other extents it is `NotApplicable`. `bodies:` (as on holes) makes the
extrude, cut or revolve act on those bodies, not the last made.

### Swept, wound and lofted shapes

```
sweep(PROFILE, along: PATH, extend: (s, e) | upto: FACES | WORKPLANE | SKETCH, offset: d,
      corners: "miter" | "round", cut|keep|new: true)
coil(PROFILE, axis: LINE, pitch: p, turns: n, height: h, upto: FACES | WORKPLANE | SKETCH, offset: d, taper: A,
     left: false, cut|keep|new: true)
loft([PROFILE | FACE | POINT | dome(POINT, DIR, w), ..], smooth: false, start: w, end: w,
     tangent: false, align: false, seams: [POINT, ..], rails: [(CORNER, PATH), ..] | centre: PATH,
     cut|keep|new: true)
```

- PATH: a sketch line, arc or spline, a loop or `path` block, or a list of them in order (from
  any sketches: a path in 3D). Pieces are turned to run end to end; one that does not start
  where the one before ends is `PathGap`. A sweep's path starts on the profile's plane, square
  to it (`NotSquare` otherwise); the profile is carried square to it without twist (the kernel
  has no twist or frame option). Where it turns a corner (a piece not tangent to the one
  before), `corners` says how the walls meet: `"miter"` (the default) cuts each run at the plane
  bisecting the corner, the profile turned round it, as a picture frame's mouldings meet;
  `"round"`, for a profile that is one circle centred on the path, joins the runs with a ball.
  A path turning straight back is refused; so is one that runs the sweep into itself. The
  first run's faces keep the names a sweep of its pieces alone gives; the last run's end cap is
  the sweep's end. `extend` runs it
  straight on before the start and after the end; `upto` cuts it off at a face's surface (or a
  work plane, or a sketch's plane: an edit moving it moves the end), `offset` on past it (one or the other: `NotWith`).
- coil: winds PROFILE about LINE (a line of the same sketch); any two of `pitch`, `turns`,
  `height` (all three, or `upto` with more than a pitch, is `NotWith`; fewer, `MissingArg`), or
  `pitch` with `upto` (wound on to a face, a work plane or a sketch's plane). `taper` widens it as it rises; `left` winds it
  left-handed.
- loft: through the profiles in order, ruled, or `smooth` (a curvature-continuous blend, `start`
  and `end` the weights its walls leave the end profiles with, square to them). Profiles with
  different segment counts are matched by the tool: a whole circle is cut at the angles of the
  other profile's corners (so a square to a circle runs corner to arc end), and otherwise the
  longest lines and arcs are halved until the counts agree; a profile of splines alone that
  would need splitting is `LoftCurves`; a different number of loops (outline and holes) is
  `LoftLoops`. A point first or last closes the loft on it; `dome(P, DIR, w)` rounds it, the
  walls arriving square to DIR. `align` starts each section nearest the one before's start;
  `seams` puts a profile's start at a point of its sketch. `rails`: (a corner of the first
  profile, a path of lines and arcs through the same corner of every profile); `centre`: a path
  crossing each profile's plane (one or the other: `NotWith`). A FACE (one flat face of the
  part, `base.end`) is a profile too: its outer loop of lines and arcs, read from the part as it
  stands where the loft is, so an edit upstream moves it (not flat, or other curves, is
  `FaceProfile`). `tangent` (smooth only): each end that is a face leaves tangent to the faces
  round it, at weight `start`/`end` (1 if not given); faces round it that lean off square to it
  (a chamfered or drafted rim) are `FaceProfile` for now.
- Ops: added (a new body for the first solid), or `cut`, `keep` (intersect), `new` (a body of its
  own); two of them is `NotWith`.

```
sketch sec(on: xy) {
  c = circle((0, 0), r)
  base = line((0, 0), (w, 0), construction: true)
}
sketch rail(on: rotate(sec.plane, about: sec.base, by: 90deg)) {
  path route(start: (0, 0)) {
    line(to: (0, h))
    tarc(to: (R, h + R))
  }
}
tube = sweep(sec.c, along: rail.route, extend: (0, w))
sketch spr(on: rotate(sec.plane, about: sec.base, by: 90deg)) {
  c = circle((2 * R, 0), r / 2)
  ax = line((0, 0), (0, h), construction: true)
}
spring = coil(spr.c, axis: spr.ax, pitch: p, turns: n)
sketch top(on: offset(sec.plane, h)) {
  sq = rect(center: (0, 0), size: (w, w))
}
neck = loft([sec.c, top.sq])               # a circle to a square: matched corner to arc end
```

### Faces moved, slabs, ribs, rounds, balls

```
draft(FACES, angle: A, neutral: PLANE)    faces tilted A about where they cross the neutral
                                          plane, the pull along its normal
offset_faces(FACES, d)                    faces moved d along their outward normals
move_faces(FACES, along: DIR, d: D | about: AXIS, by: A)   faces moved or turned, neighbours re-met
delete_faces(FACES)                       a pocket, boss or blend taken away, the gap closed
replace_face(FACE, with: FACES | WORKPLANE)   a face put on another face's surface, or a work plane
thicken(FACES, t, side: "out"|"in"|"both", cut|keep|new: true)   a slab on the faces
rib(PATH, t, side: "both"|"pos"|"neg", web: false, flip: false, draft: A)
facefillet(FACES, FACES, r)               round between two face sets
fullround(side: FACES, middle: FACES, other: FACES)   each one face (`OneFace`)
ball(POINT, r, cut|keep|new: true)        a ball (sphere: the same)
```

- `offset(PLANE, d)` is a plane; `offset_faces` moves faces of the part.
- rib: a wall t thick along PATH (lines and arcs of one sketch, end to end), its ends run on to
  the part, filling from the path to the part on its left (`flip`: right) in the sketch plane, t
  along the sketch normal (`side` one way or both); a `web` reaches along the normal instead,
  t across the path; `draft` thickens it toward the part.
- ball: the centre a sketch point (the ball's frame is the sketch's), a point, or an axis.

```
cup = shell(t, open: box.end)
lip = fillet(edges(between: (cup.inner, cup.rim)), t / 4)
tilt = draft(box.side(base.r[2]), angle: a, neutral: base.plane)
grow = offset_faces(box.side(base.r[1]), g)
turn = move_faces(box.side(base.r[1]), about: base.r[1], by: a)
fill = delete_faces(pit.faces)
wall = rib(web.l, t, flip: true)
round = facefillet(box.side(base.r[0]), box.end, r)
knob = ball(top.c, r)
```

## Holes and threads

```
hole(at: POINT | [POINTS], d: D, depth: DEPTH, cbore: (D, depth), csink: (D, A), point: A,
     thread: "M36x2" | (size, pitch), fit: CLASS, flip: false, on: PLANE, bodies: BODIES)
hole(at: .., screw: SIZE, convention: "iso"|"ansi", fit: "close"|"normal"|"loose"|"tap",
     seat: "cbore"|"csink", depth: DEPTH, point: A, ..)
DEPTH: d | thru | next | upto(FACES | WORKPLANE | SKETCH, offset)
```

Drilled against the plane's normal (`flip: true`: with it), the mouth at each point, x along the
plane's x. The points are a sketch's (one sketch; the plane is its own unless `on:` gives one)
or points worked out here (work points, `mid(..)`), then `on:` is required; each is dropped onto
the plane. Several points make one hole feature, the rest copies of the first. `point:` is a
blind hole's drill point (the cone's included angle; none on `thru`). `thread:` records a thread
(modeled by `thread(hole: ..)`). SIZE: `M6`, `M8x1`, `1/4-20`, `#10-24` from the tables: its fit's
diameter, its seat's head; `fit: "tap"` the tap drill, its thread recorded. On a hole of its own
`d`, `fit:` is its ISO 286 hole class (CLASS: "H7", "H6".."H11", "G7", "F7", "JS7", "K7", "N7",
"P7" and the like): the hole's geometry is the nominal `d`; CAM reams it (a dowel's 6H7). Options
that cannot apply are errors, never dropped: `cbore` with `csink` or `seat`, `d` or `thread` with
`screw` (`Conflict`); `seat`, `convention` without `screw`, `point` on `thru` (`NotApplicable`);
an unknown size (`UnknownSize`) or word (`UnknownWord`).

```
thread(hole: HOLE, length: L)                   the hole's recorded thread, at every place and copy
thread(face: FACES, spec: SPEC, length: L, flip: false)   round a cylinder face (outside or in)
thread(on: PLANE, at: POINT, spec: SPEC, internal: false, length: L, flip: false)   about an axis
       square to the plane through POINT (default its origin), into the material
length: d | "full" | upto(FACES | WORKPLANE | SKETCH, offset);  left: false, chamfer: false, runout: false
SPEC: "M6" | "M6x0.75" | "1/4-20" | (major, pitch)
```

Exactly one of `hole`, `face`, `on` (`Forms`); `spec` with `hole`, `at`/`internal` without `on`
are `NotApplicable`. Modeled ISO/UTS 60 degree form; `chamfer` a 45 degree start, `runout` the
groove drawn out over a turn.

```
param tap.d = 5
param tap.depth = 12
tap = hole(at: top.s, screw: "M6", fit: "tap", depth: depth, point: 118deg)
tapped = thread(hole: tap, length: "full", chamfer: true)
```

## Patterns

A pattern is one feature: copies of earlier features (`of:`) or of the whole part
(`whole: true`), laid out by a layout value. The copies are named from the pattern's id and each
copy's index, so changing a count keeps every surviving copy's names. The copies are the pattern's,
not the copied feature's: `edges(of: peg)` is the original's alone, `of: [peg, pegs]` both.
`P[k]` is copy k's faces (in the layout's order, rows first; `P[0]` the original), so an edge
alike on every copy is named on one: `edges(of: pegs[2], crease: "convex")`,
`edges(between: (pegs[2], base.end))`. A hole at several points indexes its places the same way
(`bolt[1]`, in the order of its points).

```
pattern(of: F | [F..], layout: LAYOUT, bodies: BODIES) | pattern(whole: true, layout: LAYOUT)
lin(along: DIR, n: N, step: d, along2: DIR, n2: N, step2: d)     one or two rows (N counts the original)
circ(about: AXIS, n: N, over: A | each: A)      N over A (default a whole turn), or A apart
mirror(on: PLANE)
follow(curve: EDGES | WORKAXIS, n: N, step: d, fixed: false, reverse: false)
                                    N spaced d (no step: spread over the whole curve); turned
                                    with the curve unless fixed
places(at: [POINTS] | MAP)         the original at the first point, a copy at each other
```

DIR from anchors (`S.l.dir`, `E.side(..).normal`, a work axis); a world direction is the
`WorldAfterFirst` lint. `over` with `each` is a `Conflict`. A loop (`for i in 0..n`) makes
features one by one; a pattern records and edits them as one.

```
param bolts.n = count(4)
bolts = pattern(of: bolt, layout: circ(about: hub.axis, n: n))
```

## Work features

Named features that make no solid, followed by the kernel through every edit above them. Each
takes exactly one form (`Forms`), and only that form's arguments (`NotApplicable`).

```
workplane(on: PLANE) | workplane(offset: FACE, d: d) | workplane(turn: PLANE, about: AXIS, by: A)
  | workplane(tangent: CYL, parallel: PLANE) | workplane(through: (P, P, P))
  | workplane(mid: (PLANE, PLANE)) | workplane(normal_to: CURVE, at: P)
workaxis(along: EDGE | CYL | CONE) | workaxis(through: (P, P)) | workaxis(meet: (PLANE, PLANE))
  | workaxis(normal_to: PLANE, at: P)
workpoint(at: VERTEX | CIRCLE | P) | workpoint(mid: EDGE) | workpoint(meet: (EDGE | AXIS, FACE | PLANE))
ucs(on: PLANE) | ucs(through: (ORIGIN, ON_X, IN_XY))
```

References (P, FACE, EDGE, AXIS, PLANE above) are what the kernel can follow: work features, a
sketch (its plane), a named sketch point (or a named line's end `l.a`, a circle's centre), one
face (or the pieces of one surface), one edge, or one vertex of the part (`verts(..)`, see
Selections; a POINT). `workpoint(at:)` on a circular edge (or a sphere) is its centre. A value worked out here (`mid(..)`, `plane(..)`)
is `NotARef`; `workplane(on:)` takes any plane. A work plane is a PLANE (a sketch's, an `upto`
end, a split); a work axis an AXIS; a work point a POINT. Members: `.plane .normal .origin`,
`.axis .dir`, `.point`.

```
bax = workaxis(along: faces(of: boss, shape: "cyl"))
bp = workpoint(meet: (bax, l.side(lsk.outline[5])))
corner = workpoint(at: verts(of: base.side(plan.outline[0]), between: (base.end, base.side(plan.outline[1]))))
centre = workpoint(at: edges(of: boss, shape: "circle", crease: "convex"))
```

## Bodies

`new: true` on an extrude or revolve makes a body; a body is named by the feature that made it.
`bodies: F | [F..] | "all"` on an extrude, cut, intersect, revolve, sweep, coil, loft, ball, rib,
thicken, hole, thread, pattern, text, import or split makes it act on those bodies, not the last
made. Features that name faces or edges (fillet, chamfer, shell, draft, the face edits) act on
the bodies holding them; draft and the face edits (offset_faces, move_faces, delete_faces,
replace_face) take `bodies:` too, and a body named that holds none of their faces is the
kernel's MissingEdge.

```
union(TARGET, tools: BODIES, keep: false)   subtract(..)   intersect(TARGET, tools: BODIES, ..)
combine(TARGET, tools: BODIES, op: "add"|"cut"|"keep", keep: false)
split(by: WORKPLANE | FACE | PLANE | LINE | ARC | CIRCLE, keep: "both"|"plus"|"minus")
splitface(faces: FACES, by: ..)       faces split where the cutter crosses them
copybody(of: BODY, moves: [MOTION..])    movebody(of: BODIES, moves: [MOTION..])
MOTION: slide(along: DIR, by: d) | spin(about: AXIS, by: A) | place(on: PLANE)
scale(of: BODIES, by: k | (kx, ky, kz), about: P)   about the origin unless P ((x, y, z) or a point)
```

`scale` keeps every face its kind and its name, so later features find them. One factor scales
everything. Factors along the part's x, y, z (a stretch) keep planes and lines, and a cylinder,
cone or torus only about an axis it stretches along or scales evenly across. A stretch that would
squash a round face is refused (`Build`, saying which), and every factor is more than 0
(`BadValue`).

`keep: true` leaves the tools. A split keeping both makes the cutter's normal side a new body; a
sketch line, arc or circle cuts swept along its plane's normal. `intersect` with `tools:` joins
bodies; without, it is the extrude.

```
bolt2 = copybody(of: bolt, moves: [slide(along: jaw.outline[0].dir, by: pitch)])
seats = subtract(lower, tools: [bolt, bolt2], keep: true)
```

## Text and imports

```
text(STRING, font: FILE, size: d, depth: d, on: PLANE, at: POINT, cut: false, wrap: R)
import(FILE, op: "new"|"add"|"cut", solids: [N, ..])
entity(of: IMPORT, solid: N, id: N)   the face (or edges) a STEP file's entity #id (a Parasolid
                                      file's node index) of solid #solid became
```

Files (.ttf/.otf fonts; .step/.stp/.brep/.igs/.iges and Parasolid .x_t/.x_b solids; .stl/.3mf/.obj
meshes) are found beside the part file. A mesh must be closed and oriented: each object becomes a
faceted solid, its coplanar triangles merged into planar faces, to model on like any import (an
open one is `File`, "is no solid: not closed");
a missing, wrong-kind or unreadable one is `File`. A STEP assembly imported whole is every use of
each part placed where the file puts it (a part used 30 times is 30 solids), never the parts laid
over each other where each stands in its own coordinates; one whose placements cannot all be read
is `File`, not guessed at, and so is one with too many uses to follow or copy. `solids: [N, ..]` takes only those solids (entities `#N`), where their
product has them: `forgecad import ASM.step` writes one part file per product so, an assembly file
per product using others, and each use an occurrence at its placement (`part(.., ground: true,
at: pose(..))`, `subassembly(..)` for a nested one); a product none of whose solids reads is left
out and named. Text: the baseline from the point along the
plane's x, the letters up its y, `depth` along its normal (cut: into the part); `wrap: R` sets
it round a cylinder about the plane's normal. Members: `T.top` (embossed letter tops),
`T.floor` (engraved floors).

```
mark = text("FORGE-40W", font: "block.ttf", size: size, depth: depth, on: base.end, at: plate.mark_at, cut: true)
```

## Decals

```
decal(IMAGE, on: FACES, map: "planar"|"cylinder", along: DIR, at: (x, y) | (A, h) | POINT,
      width: d | height: d, rotate: A, mirror: false, opacity: ratio(1))
```

An image (`.png`, `.jpg`, `.jpeg`, beside the part, found as fonts are: `File`) laid on faces:
appearance only. Nothing of it enters the kernel's history, so the part's geometry, mass and every
export (STEP, STL) are what they are without it; the view, Render Studio and screenshots draw it.
`on:` one or more faces (an anchor, `faces(..)`, a list); they are kept by name, so it follows them
through edits. `map:` planar (default; projected along `along:`, else the face's normal) or
cylinder (default on a cylinder; wrapped round the axis, arc length true). `at:` its centre:
planar `(x, y)` in the face's plane (a sketch on that face has the same frame) or a POINT;
cylinder `(angle, height)` from the cylinder's own frame, or a POINT; default the faces' middle.
One of `width:`/`height:`, the image's aspect the other (default 0.1 mm a pixel). `rotate:`
counter-clockwise as seen; `mirror:` left to right; `opacity:` times the image's alpha. A later
decal lies over an earlier. Warnings (the part builds): `DecalFacesGone` (none of its faces left),
`DecalOffFace` (its centre on none of them), `DecalMap` (cylinder on faces that are not one; fix
SetArg map "planar"). `fg build --json` lists them (`decals`). research/render/decal.md.

```
logo = decal("logo.png", on: base.end, at: (44, W / 2), width: 16)
label = decal("label.png", on: can.side(plan.rim), map: "cylinder", at: (90deg, 32), height: 24)
```

## Anchors

Every feature exports anchors by role; they resolve to the kernel's role names
(`forge_ops::roles`), never to hashes read off a part.

```
E.start  E.end          extrude caps (cut: E.end is the floor), with planes whose x is the
                        sketch's x and origin the sketch origin dropped onto them
E.side(ENTITY)          the wall a profile entity made (a line: plane with origin at its start,
                        x along it); revolves too: R.side(ENTITY)
E.axis                  a single-circle extrude's axis; a revolve's, coil's or hole's axis
E.faces  E.edges        everything the feature made, as the part stands
H.rim                   a hole's (or bore's) mouth: the loop nearest it where its faces meet
                        the part's (any curve: on a blend too); rounded by a later fillet, it is
                        `MouthRounded`
H.wall H.floor H.bore H.seat H.sink     a hole's faces by role (forge_model::hole::roles), at
                        every place; a role it has no face for is `NoFace`
T.flanks T.root T.chamfer   a thread's faces (forge_model::thread::roles)
W.start  W.end          a sweep's, coil's or loft's end caps (planes carried from the profile's
                        sketch); W.side(ENTITY) the walls a profile entity made over the whole
                        path (a loft: an entity of its first profile)
S.inner  S.rim          a shell's inner (outward: outer) skin, and the rims round its open faces
S.plane  S.origin  S.points  S.NAME   a sketch's plane, origin, points, named entities
FACES.plane  FACES.normal  FACES.edges  FACES.axis (cylindrical)
FACES.center            planar: the plane with its origin at the faces' area centroid;
                        cylindrical or conical: the axis, its origin halfway along the face
EDGES.center            of one edge: a circle's or arc's axis through its centre, a line's
                        midpoint, a curve's middle; EDGES.start, EDGES.end its ends
```

## Selections

```
edges(of: F | [F..] | FACES, between: (A, B), crease: "concave"|"convex"|"smooth",
      shape: "line"|"circle"|"curve", along: DIR, r: R, longer: L, shorter: L, ..)
faces(of: F | [F..] | FACES, shape: "plane"|"cyl"|"cone"|"sphere"|"torus"|"blend"|"spline",
      normal: DIR, r: R, ..)
      both also: r_below: R, r_above: R (radius under, over R), touching: FACES | EDGES (sharing
      an edge or a vertex with them), body: F | [F..] (in the bodies those features made)
P[k]  H[k]                          a pattern's copy k (0 the original), a hole's place k: faces
EDGES + EDGES
verts(of: F | [F..] | FACES | EDGES, between: (A, B), body: F | [F..], extreme: DIR)
VERTS + VERTS   VERTS - VERTS
FACES + FACES                       one face set (a slab, an offset over several features' faces)
FACES - FACES   EDGES - EDGES       the first set less the second's (one piece of a split face: its
                                    face less the pieces touching what split it off)
```

`verts` finds the part's vertices: `of` a feature, those on a face it made (lineage, as for
edges); `of` faces or edges, their corners and ends; `between: (A, B)` where faces of both meet;
`body` in those bodies. One vertex is a reference the kernel follows through every edit above
it (by its maker's own name for it): a work feature's point, a fillet's
`from` or setback corner, a place of `places(at:)` (each vertex of a set one place); where a
plain point is wanted it is where the vertex is. Several where one is wanted is `NotOne`; a
vertex no earlier solid feature made is `NoOwner`.

An empty face set on a part built without an earlier failure is an empty selection
(`EmptySelection` at a fillet or chamfer), never silently nothing. A cap (`E.start`, `E.end`) a
later edit moved is still found by its name, its plane where it is now.
`of` means made by that feature itself (lineage through later booleans); `between: (A, B)` the
edges where A's faces meet B's, A and B features or face sets. A pattern's copies are the
pattern's own, under its id, not the copied feature's: to take a feature and its copies, name
both (`edges(of: [pocket, pockets], ..)`, `between: ([blade, fins], base)`). Directions may be world axes `X Y Z` here (orientation,
not placement). Selecting by where things lie (`extreme:`) is the error `PositionalSelection`:
an unrelated edit can retarget it. A selection that picks nothing at a fillet or chamfer is
`EmptySelection`.

## Sheet metal

A sheet part is a graph of walls joined by bends (forge-sheet), built whole after each sheet
feature, folded and, on request, flat. The sketch plane of the base is the sheet's reference
skin (`top`); the material lies a thickness behind it, against the sketch normal.

```
shared t = 2
shared r = 2
shared k = ratio(0.4)
param plan.L = 40
param plan.W = 30
param up.h = 30
param hs.x = 15
param hs.y = 15
param hs.d = 6
param blank.gap = 20
sketch plan(on: xy) {
  outline = rect(corner: (0, 0), size: (L, W))
}
base = sheet(plan, t: t, r: r, bend: kfactor(k))
up = flange(base.edge(plan.outline[1]), height: h, measure: "inner")
sketch hs(on: up.top) {
  c = circle((x, y), d)                    # in the flange's own coordinates
}
vent = cutout(hs.c, wall: up)
blank = unfold(base, on: offset(base.bottom, gap))
```

```
sheet(PROFILE, t: T, r: R, bend: RULE, shop: SHOP, corner: CORNER, material: "NAME",
      finish: "raw"|"powder_coat", vendor: "ID")
    the base wall: PROFILE's outline and holes. r and bend may come from the shop's stock of
    thickness t instead, and so does the default relief. corner: what corners get (default
    circular_relief(), just clear of both bends). material: the stock's name for the DXF's
    part note. vendor: a vendor profile's shop, material: then one of its materials (Vendor
    profiles). Its own dims: thickness, radius, k.
flange(EDGE, height: H, angle: A = 90deg, side: "up"|"down" = "up",
       measure: "inner"|"outer" = "outer", r: R, relief: RELIEF,
       position: "inside"|"outside"|"bend_outside" = "inside")
    a wall turned A (0 < A < 180deg) off a straight wall edge, as long as the edge. up turns
    towards the wall's top. H runs along the flange from the virtual sharp of the inner or the
    outer skins. r: this bend's own inside radius (default the sheet's). position: the flange's
    material outside the edge (its inner virtual sharp on it), inside it (the outer sharp on it:
    the edge moves in), or the bend starting at the edge (the edge moves out); the edges beside
    move with it (a flange on one follows; one in line gets a jog). The default is inside:
    Autodesk Inventor's documented default ("Inside of base face extents"); Fusion's dialog
    starts there by its tutorials; SolidWorks' and Onshape's help name no default.
    relief: at both ends of the bend; left out, the builder adds the default where the wall
    keeps material beside the bend, and nothing elsewhere.
corner_relief(F, G, CORNER)
    the treatment where flanges F and G, off one wall at a corner of its outline, meet
    (NotACorner if they do not).
cutout(PROFILE, wall: W, crosses_bend: false)
    PROFILE taken out of the sheet. Its sketch lies on W's top or bottom; the profile is placed
    in W's developed coordinates, so it cuts across bends into the walls beyond as they unfold.
    A whole sketch cuts all its regions; lines, arcs, circles and splines. With a shop, a cut
    running across a bend is the violation CutCrossesBend (fix: crosses_bend: true, which makes
    it information).
corner_round(S, r: R)
    the convex corners where two free edges of a wall meet (neither carries a bend, hem or
    seam) rounded to R, cut in the blank so the folded part has them: S a sheet (every wall) or
    a flange (its own). Each edge gives each end at most half its length: more is
    CornerRoundTooBig, with a SetParam fix to the largest R that fits.
pattern(of: CUTOUT, layout: LAYOUT)
    the cutout repeated on its wall; a copy that leaves the wall's plane is PatternOffWall,
    other sheet features PatternOfSheet.
contour(PATH, width: W, t: T, r: R, bend: RULE, side: "left"|"right" = "right", shop: SHOP)
    a sheet whose walls are PATH's lines and whose bends are its arcs, run W along its sketch's
    normal. PATH is the reference skin, the material on its `side`; open, lines and tangent arcs,
    starting and ending with a line. An arc of radius a bends at inside radius a turning away
    from the material and a - t turning towards it; a sharp corner bends at r with the corner
    as its virtual sharp. Splines, circles, two arcs in a row, inside radii below the shop's
    least (Contour* errors, by profile piece).
contour(PATH, edge: EDGE)
    the same run off a straight edge, as long as it: PATH lies in a plane square to the edge and
    starts on it, its material continuing the wall's. C.tip is its last wall's far edge.
hem(EDGE, kind: "closed"|"open"|"teardrop"|"rolled" = "closed", length: L, gap: G, r: R,
    angle: A, side: "up"|"down" = "up", position: "inside"|"outside" = "inside")
    a fold of half a turn or more off a straight edge, as long as it. inside: the edge is the
    fold's outside (the wall keeps its size); outside: the fold starts at the edge. L is the leg
    from the fold's far tangent line (rolled: optional, none ends the roll free). open takes G
    between the layers; teardrop (A past 180deg) and rolled take R (default the sheet's) and A.
    A closed hem is modelled with the shop's hem_gap (never under 0.02, a solid has no touching
    skins) and needs its allowance in shop(closed_hems: [(t, BA), ..]); others use the bend rule.
    HemGap, HemAngle, HemRadius, HemLeg, HemNoRoom, HemNotTabled. C.tip is the leg's far edge.
seam(A, B, kind: "overlap"|"underlap"|"closed" = "overlap", gap: G)
    flanges A and B, off adjacent edges of one wall, cut to meet at their corner (normal cuts,
    edited in folded terms). overlap: A runs on to B's far skin, B stops G short of A's near
    skin; underlap the other way; closed: both stop G/2 back from the plane bisecting their
    mid-surfaces (on a square corner that leaves the t x t corner open: use overlap to close
    it). Each cut starts G above its flange's tangent line; the base corner takes the shop
    rule's corner relief. G defaults to the shop's kerf, never under 0.02. corner_relief(A, B,
    closed_corner | overlap_corner(gap: G)) is the same seam. SeamNotACorner, SeamNotAFlange,
    SeamTipTaken (seam before putting hems on the tips), SeamGap, SeamParallel, SeamNoRoom.
    constant_width_corner(width: W) is a corner relief: a W-wide slot (default t) along the
    corner's diagonal; relief_rule(corner: "constant_width") makes it the default.
punch(TOOL, at: POINT | (x, y), wall: W, angle: A = 0)
    a turret hit on wall W: TOOL is a tool id from the shop's library (NoSuchTool if absent) or
    a tool written out. The tool's shape is cut (exact lines and arcs), so the hole checks read
    it; the flat's DXF carries each hit (a POINT and the tool id as TEXT, turned to the hit) on
    layer PUNCH. Shop checks (warnings): ToolNotInShop, PunchAcrossBend (the hit past a tangent
    line), PunchSpacing (the web between hits under shop(punch_web: S), default t).
    A tool: ("ID", "round", D) | ("ID", "obround", L, W) | ("ID", "square", S) |
    ("ID", "rect", L, W) | ("ID", "d", D, FLAT) | ("ID", "keyhole", D, W, L) | ("ID", "hex", AF) |
    ("ID", "cluster", D, PX, PY, NX, NY); shop(tools: [TOOL, ..]) is the library.
unfold(S, on: PLANE)
    the flat body of S's sheet as a new body, its first wall on PLANE (default where it is
    folded). Sheet features after an unfold of their sheet are AfterUnfold.
```

RELIEF: `rect(W, D)`, `obround(W, D)` (W wide, D deep from the mold line, past the tangent line:
else ReliefTooShallow), `tear` (a slit the shop's kerf wide), `no_relief` (where one is needed,
NeedsRelief, with a SetArg fix for each kind). Sizes left out (`rect()`) are the default's. The
default: the shop stock's relief rule and the shop's `kerf`; with no shop, the rules of thumb
below. An automatic relief is deepened to the tangent line where the formula falls short. A
relief is a notch beside the bend's end, open past the edge; one ending on the tangent line is
built. Its depth is from the rule's reference (`from`).

CORNER: `circular_relief(R, placement: "intersection"|"tangent")`, `square_relief(H, placement:)`
(a circle of radius R or a square of half side H centred on the bend lines' crossing or the
tangent lines' crossing, cut through base, bends and flanges; size left out: just clear of both
bends' zones), `open_corner(GAP)` (a square at the corner that much larger, and the later wall
trimmed back t + GAP), `trim_to_bend` (the corner cut back a kerf past both tangent lines across
both zones), `tear_corner` (a kerf-wide slit along
the diagonal), `closed_corner`, `overlap_corner(GAP)` (refused: CornerUnbuilt). Cuts that part the
sheet are SheetSplit.

EDGE: `B.edge(ENTITY)` for the base B (a straight line of its profile), `F.tip`, `F.start_side`,
`F.end_side` for a flange F (the far edge; the sides at the start and the end of the edge it
turned off).

Anchors, the same on the folded body and on an unfold's (`U.of(F)`):

```
W.top  W.bottom          a wall's skins (base or flange): planes in the wall's own coordinates
                         (x, y as its sketch or, for a flange, x from the mold line to the tip,
                         y along it), z out of the material
F.bend  F.bend_top  F.bend_bottom   a flange's bend zone skins
EDGE.face  EDGE.edges  EDGE.top  EDGE.bottom   an edge's side face (a plane: origin at the edge's
                         start on the top skin, x along it, z out of the wall) and its edges
X.faces  X.edges         what a sheet feature made; U.faces, U.edges: the whole flat
U.of(X)                  feature X of the unfolded sheet, on the flat body
```

The shop is data, held by params:

```
kfactor(K)                        K a Ratio in [0, 1]: BA = angle (r + K t)
ktable([(R_OVER_T, K), ..])       K by r/t, linear between rows (Ratios, increasing)
bend_table([(R, A, BA), ..])      measured allowances for each radius, linear in angle (rows by
                                  radius then angle, increasing: else TableOrder at the row)
per_t(F, plus: L = 0)             a length F t + L (F a Ratio)
stock(t: T, bend: RULE, radii: [R, ..], min_flange: S, hole_to_bend: S, hole_to_edge: S,
      min_slot: S, min_hole: S, relief: RELIEF_RULE)
      S: per_t(F, per_r: G, plus: L) = F t + G R + L; left out: no limit
relief_rule(shape: "rect"|"obround"|"tear", width: Z, depth: Z,
            from: "bend_line"|"up_to_bend"|"tangent_to_bend", min_remnant: Z, extend: false,
            corner: "round"|"square"|"tear"|"trim_to_bend"|"closed",
            corner_placement: "intersection"|"tangent", corner_size: Z,
            corner3: "none"|"intersection"|"full_round"|"round", corner3_radius: Z)
      Z: a Length (sized) or per_t(..) (scaled). Left out, the rules of thumb (not standards; no
      ISO or DIN standard fixes relief geometry): rect, width t, depth t + R + 0.5 from the bend
      line (SendCutSend's guide; Xometry and Protocase at least t + R and t), round corners at the
      bend lines' crossing just clear of both bends, no minimum remnant, no three-bend corner;
      kerf 0.2 (a stand-in). The bend line is taken as the mold line, so K moves only the flat.
      extend: true is refused (ReliefExtendUnbuilt). min_remnant: wall left beyond a relief under
      it is taken (the relief widened past the edge). A relief asked for smaller than the rule's
      is the violation ReliefUndersized, with SetArg fixes to the rule's size.
shop([STOCK, ..], kerf: K)
vendor("ID", material: "NAME")    a vendor profile's shop for one of its materials (Vendor profiles)
```

```
stock(.., min_hole: S, hardness: ratio(HRB))   the smallest round hole; the sheet's Rockwell B
hardware(kind: "nut"|"stud"|"standoff", size: "M3", sheet: (MIN, MAX), hole: D, edge: E,
         max_hardness: ratio(HRB), code: "..", source: "..")   one catalogue row; no source: a
                                  placeholder (warned as UnverifiedHardware)
shop([STOCK, ..], kerf: K, hardware: [HW, ..])  hardware left out: the placeholder catalogue
shop(.., max_flat: (W, L), max_flat_coated: (W, L), max_bend_length: L, max_box_flange: H,
     box_flange_when: "always"|"hardware", bend_angles: (A0, A1), min_part: (W, L))
                                  the fabricator's process limits, each left out unchecked: the
                                  flat blank's least bounding rectangle at any turn (shorter,
                                  longer) within max_flat, or max_flat_coated for a sheet with
                                  finish: "powder_coat" (FlatTooLarge) and at least min_part
                                  (PartTooSmall); each bend line (BendTooLong) and angle
                                  (BendAngleOutOfRange, fix: the angle into range); flanges round a
                                  closed box (four or more off one wall, one way), measured as
                                  min_flange is (BoxFlangeTooTall, fix: the height to the limit),
                                  only on a sheet with hardware when box_flange_when: "hardware"
pem(KIND, SIZE, at: POINT|CIRCLE, wall: W)      a catalogue part pressed into W at a point
                                  sketched on its top or bottom: its mounting hole is cut
```

A sheet given `shop:` is checked against it at the end of the run, on the flat in developed
terms: thickness stocked, each bend's radius tooled, each wall reaching the die's minimum flange;
each hole (a cut not meeting the edge, or a hole drawn in the sheet's own sketch) its distance to each bend's tangent line (HoleNearBend,
hole_to_bend with R the bend's radius) and to the edge (HoleNearEdge), round holes their size
(HoleTooSmall), other cuts the widest circle they hold (SlotTooNarrow). Hardware against its own
row, shop or not: the sheet's thickness in range (HardwareThickness), the hole's centre to an edge
or bend (HardwareNearEdge), its hole running into another hole or the centre inside one
(HardwareOverlapsHole), another hole's edge nearer the centre than the part's edge distance
(HardwareNearHole; other hardware's holes too), the sheet no harder than the part takes (SheetTooHard;
HardnessUnknown when the stock does not say). Each is a typed warning (severity `violation`)
with fixes: SetParam on the param that placed a hole or part, moving it the way out by what is
missing when that way is along a sketch axis, or shrinking its radius; a round hole's radius to
the minimum; the thickness into a part's range. The placeholder catalogue is not a maker's
table (forge_sheet::hardware); its parts carry UnverifiedHardware.

Rules: features that are not sheet metal are refused in a part with a sheet
(`OrdinaryOnSheet`, fix DeleteFeature), and a sheet in a part with a solid is `SheetOnSolid`.
Every kernel refusal is a typed error named as the kernel names it (`WallTooShort`,
`BendAngle`, `BendRule`, `EdgeTaken`, `NeedsRelief`, `FoldedClash`, `Pinched`, `NearCoincident`,
`TrimTouchesBendLine`, `TrimAlongBendLine`, `TangentMismatch`, ...), its walls, joints, cuts and
trims named by the Forge features that made them, with a SetParam fix where a param cures it
(a flange's height, its angle, K, the radius). Others: `NotAnEdge`, `CutOffWall`, `OtherSheet`,
`NoSuchRole`, `TableRow`, `NotACorner`. `fg run --json` lists, per sheet, the reliefs and corner
reliefs the builder cut (flange, end, kind, size, automatic): data, not warnings. K moves only the
flat: the folded body is the same
to the bit for any K.

Every sheet build checks both the folded part (strips passing through each other) and the flat
(strips overlapping once unfolded), whatever is asked for. A folded clash refuses the sheet
feature (`FoldedClash`) and is a warning on an unfold; a flat overlap refuses `unfold` and the DXF
(`FlatOverlap`: the pair overlapping most, a point, its area and the total, exact) and is a
warning on the part, with a SetParam fix for each flange involved: the tallest height that clears
it. Two strips whose flats come within the boolean's tolerance of touching are
`FlatOverlapUndecided`, never taken as clear. Strips that touch without overlapping make no valid
solid either: `FoldedTouch` (walls meeting edge to face, folded) refuses the sheet feature,
`FlatTouch` (a flat edge on another) refuses `unfold`; each is a warning on the other, with fixes
each tried on the kernel first (the corner opened, a slot along the touching edge of the base
before the refused step, heights). Where two walls off one wall would meet at a corner, the
builder trims the later back t and the shop's corner gap (on the shorter edge; on edges of one
length, the one starting at the corner), listed with the corner reliefs as an automatic open
trim. Hardware off its wall is `HardwareOffWall`; on a lip too narrow for its edge distance both
ways, `LipTooShort` (fix: the lip raised till it fits).

`fg run F.fg --dxf OUT.dxf` writes each sheet's flat pattern (R2000 DXF, mm): cut contours on
layer CUT (lines, arcs, circles, NURBS), bend lines down each zone's middle on layer BEND, and on
layer BEND_NOTES a note along each bend line (`UP 90.0 DEG IR 2.00`: UP turns towards the
drawing's viewer, DOWN away; the angle; the inside radius) and the part's note below the pattern
(`BASE  MATERIAL 1008 CR STEEL  T 1.50  K 0.420`). `fg run F.fg --step OUT.step` writes a part's
folded body as STEP AP214 in OUT (any flat pattern left out) and each unfold's flat beside it as
OUT-<unfold>.step; for an assembly, its structure (one product per part, one use per instance,
placed by the solve). `fg run --json` lists each sheet: thickness, radius, rule, and each bend's flange, angle, radius,
allowance and setback.

## Weldments

Structural members along the segments of a layout: each segment a member, a standard or sketched
section carried along it (an extrusion along a line, a revolve along an arc), cut on planes where
members meet, each its own body. Exact: lines, arcs and planes; the cut list from the section.

```
shared W = 600
shared D = 400
shared H = 700
sketch lay(on: xy) {
  r = rect(corner: (0, 0), size: (W, D))
  base = line((0, 0), (W, 0), construction: true)
}
top = members(lay.r, section: "SHS 40x40x3", corner: "miter", gap: 0.5)
sketch side(on: rotate(lay.plane, about: lay.base, by: 90deg)) {
  post = line((W / 2, 0), (W / 2, -H))
}
legs = members(side.post, section: "SHS 40x40x3")
seat = end_trim(legs[0], to: top[0])
foot = end_cap(legs[0], end: "end", t: 5)
brace = corner_plate(top[0], top[1], size: 80, t: 5, chamfer: 10)
```

```
members(LAYOUT, section: "SHS 40x40x3" | LOOP, align: "center", offset: (dx, dy), turn: A,
        mirror: false, corner: "miter"|"butt", gap: G, corners: [(POINT, CORNER, G), ..],
        rank: [k, ..])
    one member per segment of LAYOUT (a sketch line, arc, loop or path, or a list of them from
    any sketches: a layout in 3D), open or closed; member k is F[k], in the layout's order, a
    feature and a body of its own (bodies:, of:, union, fillet, hole and export take it).
end_trim(MEMBERS, to: FACE | WORKPLANE | SKETCH | MEMBER | BODY, gap: G, end: "start"|"end")
    the member's end nearer the target cut: on a plane (gap short of it; the cut list follows),
    or coped to a member's outline carried along its path (a round tube's saddle) or to a body,
    the part of it beyond the member's middle; leaving the member in pieces is BodyError Pieces.
    gap with a body or member is NotWith.
end_cap(MEMBER, end: "start"|"end" = "end", t: T)
    a plate of the section's outline, T thick, outside a square end: its own body
    (CapOnSlantEnd on an end cut on the slant or coped).
corner_plate(A, B, size: S, t: T, chamfer: C)
    a triangular plate where members A and B meet at an angle, in the plane of their paths, T
    thick about it: its corner where their inside faces meet, its legs S along each, the corner
    cut back C (NoCorner where they share no node, or run in line).
```

- The member's frame: z along the path, y the layout sketch's normal, x = y × z (the path's left
  in its sketch; inward round a counter-clockwise loop). The section's x and y are those.
  `align` puts the section's pierce point on the path: `center` (its box's middle; the default
  for the library), `centroid` (exact), `origin` (a sketched section's own origin, its default),
  `top`, `bottom`, `left`, `right`, `top_left`, `top_right`, `bottom_left`, `bottom_right` (of
  its box); `offset` moves the section from there; `turn` turns it about the path; `mirror`
  flips its x.
- Sections (`forge_weld::library`, sizes restated from the European tables): `SHS a x a x t`
  and `RHS h x b x t` (EN 10219 cold-formed; corner radii outer 2t, inner t to t = 6; 2.5t,
  1.5t to 10; 3t, 2t over; RHS stands on its longer side), `CHS d x t`, `L a x b x t` (EN
  10056, root and toe radii; `L 50x5` for equal legs), `UPE n`, `IPE n` (EN 10365, parallel
  flanges, root radii), `FB w x t`. An unknown designation is `UnknownSize`, with SetArg fixes to
  the nearest sizes of its family. A sketched section is lines and arcs (`SectionCurve`
  otherwise).
- The rule at a node (where segment ends meet, or an end lies on another segment's middle): the
  members there are ranked, members passing through first, then those in `rank`, then the rest
  in layout order. The first two, if both end there, meet by the node's corner (`corners` sets
  it at a node by its point): `miter` cuts both on the plane bisecting their directions, each
  `gap / 2` back; `butt` runs the first on to the plane touching the second's outline on its
  far side and stops the second on the plane touching the first's outline on its own side, `gap`
  off it. Two meeting in line meet square. Every other member is butted to each member ranked
  before it. A touching plane is the outline's support square to the member's axis: a box
  section's face, a round one's tangent plane (`end_trim` to a member copes it instead).
  Refusals: `ButtParallel`, `MiterTooSharp` (members folding back), `CrossingMembers` (two
  passing through one node), `CutAlongMember`, `MemberCutAway` (the end cuts meet inside it),
  `ArcTooTight` (an arc no larger than the section, or an end cut more than a quarter turn
  round it), `MembersOverlap` (an arc member curving into another: such pairs are intersected;
  straight members are kept apart by their cut planes by construction).
- Anchors: `F[k].start`, `F[k].end`, a member's end faces (its cut planes' or the section's);
  `F[k].top`, `.bottom`, `.left`, `.right`, the flat sides of its outline facing the section's +y,
  -y, +x, -x (a plane to sketch a hole on: `sketch hs(on: top[0].top) { .. }`).
- The cut list: `fg query F cutlist` (and `cutlist` in `fg run --json`): identical members on
  one row (section, cut length, overall length and the cuts at each end, either way round):
  `qty`, `members`, `length` (along the path between the end cuts), `overall` (long point to
  long point along a straight member: exact from the section's outline), for an arc member its
  `radius` and `arc` (degrees turned between the end cuts), each end's cuts (`angle` off square,
  degrees, and `toward`: the direction in the section's x, y of the long point), copes by
  target; then the plates (`end_cap`, `corner_plate`): thickness, area, the members they are on.
## Vendor profiles

A vendor profile is a fabricator's sheet-metal capabilities as a saved file: the materials it
offers, each stocked thickness with the inside radii it tools, its bend rule (K, a K table, or the
deduction at 90deg) and its minimum distances, its process limits, the operations it does, the
hardware it presses in, and the tolerances it quotes, with where the data came from and when.
Every field is optional: a rule a profile leaves out is not checked.

```
sheet(PROFILE, t: 0.063in, vendor: "sendcutsend", material: "5052-H32 aluminum")
shared fab = vendor("fabworks", material: "304")     # a shop, for sheet(.., shop: fab)
```

With `vendor:`, `material:` names one of the vendor's materials (name or alias, case and
punctuation ignored); its `library` name (forge-material) gives the mass, and the drawing's note
the vendor's own name. `r:` and `bend:` default from the vendor's stock of thickness `t`, so the
flat develops by the vendor's K and radius. Precedence: an `r:` or `bend:` written on the sheet
wins over the vendor's stock (a radius it does not tool is then RadiusNotTooled in the report), and
`shop:` with `vendor:` on one sheet is refused (BadValue: one or the other); a stock is `t` to within 0.005 mm (0.063 in is
1.6002 mm, written 1.6mm). Refused, with the options listed and fixes: `UnknownVendor` (SetArg to the
nearest ids), `VendorMaterial` (the materials offered; SetArg), `VendorThickness` (the stocked
thicknesses in mm and inches with gauges; SetParam on `t` to the nearest). A vendor that states no
bend rule for a stock it bends (a partial profile) leaves `r:` and `bend:` to the sheet
(MissingArg). `0.063in` is 1.6002 mm exactly.

Built in, each restated from the vendor's public design pages, read 2026-11-22 (jlc 2026-11-23), its sources in the
file and in research/sheet-metal/vendors/. Not the vendors' own, not endorsed by them: verify with
the vendor before ordering.

```
sendcutsend   per stock: radius, K, deduction, die width (hole and edge to bend: half of it,
              from the bend's centre), minimum flange, relief depth; limits; PEM nuts. 6061 cut only
fabworks      per stock: measured K and radius, minimum flange, distortion zone, angle and bend
              length limits, minimum feature. 6061, 7075 cut only
oshcut        partial: per-stock minimum hole, channel and wall; no bend data published as text
xometry       partial: rules as multiples of t; thicknesses; no bend data published as text
jlc           partial (JLCCNC, read 2026-11-23): minimum bending edge and hole to bending edge per
              thickness, minimum hole max(0.5t, 1), hole spacing, tolerances, press-in hardware;
              no K or inside radius published
```

Profiles are searched in the project's `vendors/*.toml` beside the file, then the user's
`<config>/forgecad/vendors/*.toml` (Linux `~/.config/forgecad/vendors`), then the built-in ones;
an id found first wins. A session kept to its root (`serve`, MCP) reads the project's profiles
inside the root (each file's real path, links resolved, under it) and never the user's. `forgecad vendor new myshop --from sendcutsend` copies one to edit;
`import F` saves a file into the user's folder, `export ID -o F` writes one out.

The file (format 1), a TOML subset; lengths in its `units` ("in" or "mm"), angles in degrees:

```
format = 1
id = "acme"   name = "Acme"   source = "https://.."   taken = "2026-11-22"   units = "in"
note = ".."   kerf = 0.006
operations = ["laser", "waterjet", "bend", "hem", "punch", "form", "hardware", "countersink",
              "tap", "powder_coat", "deburr"]          # left out: not stated, not checked
[limits]      max_flat = [44, 68]  max_flat_bent = [30, 44]  max_flat_coated = [30, 36]
              min_flat = [0.25, 0.375]  min_flat_bent = [0.375, 1.5]  max_bend_length = 44
              max_box_flange = 3  box_flange_when = "hardware"  bend_angles = [0, 130]
[tolerance]   cut = "+/-0.005"  bend_angle = "+/-1 deg"   # quoted, shown in the report
[rules]       LEN rules for every stock; a material's and then a stock's own override them
[[material]]  name  aliases  library  hardness (HRB)  not = ["bend"]  note  + rules
[[material.stock]]  t  gauge  radius = [R, ..]  k | ktable = [[r/t, K], ..] |
              bend_deduction = [BD at 90deg, one per radius]  not  note  + rules
[[hardware]]  kind (nut|stud|standoff)  size  code  sheet = [MIN, MAX]  hole  edge
              max_hardness  materials = [..]
tooling = "std-eu"  or  [tooling] ..   the press brake's, for the bend simulator (forge-brake's
              keys: base, punches, dies, press, clearance, self_clearance, springback; lengths in
              the file's units, angles in degrees), kept as written
```

Rules: `min_flange` (to the outside, the outer virtual sharp, as fabricators quote it),
`hole_to_bend`, `hole_to_edge`, `bend_to_edge`, `min_hole`, `min_slot`, `min_web`, `bend_from`
("tangent" line, default, or "centre" line of the bend zone), `bend_angles`, `max_bend_length`,
`relief = { shape, width, depth, corner_gap }`. A LEN is a number or text: `"2.5t + r + 0.02"`,
`"min(2t, 0.125)"`, `"max(1t, 0.030)"` (t the thickness, r the bend's radius). A key the format
does not have is refused (a misspelt rule is never silently unchecked), and so is a format other
than 1.

`fg query F dfm` (and the `query` tool with `sel: "dfm"`) checks each sheet against its vendor or
its shop: the shop rules above (FlangeTooShort, HoleNearBend, HoleNearEdge, HoleTooSmall,
SlotTooNarrow, RadiusNotTooled, ThicknessNotStocked, FlatTooLarge, PartTooSmall, BendTooLong,
BendAngleOutOfRange, BoxFlangeTooTall, ReliefUndersized, CutCrossesBend, the hardware rules) and

```
BendNearEdge          an edge of the blank in front of a bend (a notch's side, an outline jog)
                      nearer than bend_to_edge; the flange's own far edge is min_flange's
WebTooNarrow          material narrower than min_web: between two holes, or a neck of the
                      outline (two edges facing each other square across material)
OperationNotOffered   a bend, hem, turret hit, form or pressed-in part the vendor does not do
                      (or does not do in this stock)
```

Each is measured exactly on the flat's lines and arcs and the B-rep. The report gives, per sheet,
the vendor (id, name, material, source, taken, tolerances, "Verify with the vendor before
ordering."), the rules and limits its stock is held to, the operations offered, and each
violation: `rule`, `severity`, `text`, `feature` and `line`, `measured` against `limit` (`sense`
min or max; mm, degrees for an angle), `location` (`anchor` and the `faces` it names as handles,
`flat` points in the flat pattern's coordinates, `at` on the folded part), its `data` and `fixes`.
Refusals that kept the part from building (VendorThickness, ..) are listed under `refused`.

## iProperties and materials

```
properties(part_number: "RACK-101", description: "Post", material: "1008 CR", revision: "B",
           estimated_cost: 12.5, creation_date: "2026-11-04", design_state: "Released",
           bodies: {knob: "ABS"}, custom: [("Finish", "powder coat")])
```

One bare top-level statement (bound to a name, or twice: `PropertiesNotTopLevel`,
`PropertiesTwice`), Inventor's iProperties as keyword arguments, all text: Summary `title subject
author manager company category keywords comments`; Project `part_number stock_number description
revision project designer engineer authority cost_center estimated_cost (a number too)
creation_date vendor web_link`; Status `design_state ("WorkInProgress"|"Pending"|"Released")
checked_by checked_date eng_approved_by eng_approved_date mfg_approved_by mfg_approved_date`.
Dates are YYYY-MM-DD (`BadDate`); its numbers are no design numbers (no literals lint).

`material:` is the part's, `bodies: {ID: ..}` a body's own (ID the feature that made it, else
`NoSuchBody`), `sheet(.., material: ..)` a sheet's: a body takes its own, else its sheet's, else
the part's. Names are forge-material's library (`kernel/forge-material/data/materials.toml`), by
name or alias, ignoring case and punctuation; a project's `materials/*.toml` beside the file and
the user's `~/.config/forgecad/materials/*.toml` are searched first (a session kept to its root
reads the project's inside the root only, never the user's; a material with no `colour` is drawn
in its family's). An unknown name is
`UnknownMaterial` with the nearest names as fixes (SetProperty, or SetArg on a sheet). A
document with components but no body of its own has no use for a material
(`MaterialInAssembly`): its parts' give its mass. A body component weighs by its own material,
else the document's; a component of this document by its own `properties(material:)`.

The part's physical properties (`fg run --json`: `physical`) are exact (the B-rep's mass
integrals) times each body's density: mass (kg), volume, area, centre of gravity, the inertia
tensor about it and about the origin (kg mm^2), principal moments; bodies with no material count
in volume and area only (`missing`). An assembly's sum every occurrence but references, at its
pose (`physical`, and `bom_parts`: part number, description, material and mass by file).

Edit op: `SetProperty {key, text}` sets the argument (`text` as source, `null` takes it out),
writing the statement at the top when the document has none.

## Thermoforming

Model the part; the formed sheet and its mould are generated from it. `from:` says what the body
is, each for either mould (`tool:`):

- `from: "outer"` (the default): a solid whose surface is the part's outside, the wall t thick
  inside it, open at its foot (a conversion, as `sheet` converts a profile).
- `from: "wall"`: the thin-walled part itself (a `shell` of a solid, open at its foot); t is read
  from the wall (`WallNotUniform` where it is not one thickness: its usual thickness, its thinnest
  and thickest and where; `t:` given and not the wall's is `WallNotT`, fix: the wall's).
- `from: "inner"`: a solid whose surface is the part's inside; the sheet goes outward by t.

`tool: "male"` (the default) puts the part's inside on the mould, `"female"` its outside (a cavity).
The side on the mould is the accurate one. The part leaves the mould along `pull`: its opening is a
flat face square to the pull at its foot (male) or its top (female), and that is the trim plane.

```
shared t = 2
sketch footprint(on: xy) {
  outline = rect(center: (0, 0), size: (120, 80))
}
body = extrude(footprint, 35, taper: 5deg)
round = fillet(edges(of: body.end), 5)
cover = thermoform(body, t: t, material: "HIPS")
```

```
thermoform(SHAPE, t: T, material: "ABS" | MATERIAL, from: "outer"|"wall"|"inner" = "outer",
           tool: "male"|"female" = "male", open: FACES, pull: DIR = Z, trim: PROFILE, flange: W = 10,
           sheet: (W, L), shop: SHOP, shrink: ratio(S), base: B = 10, margin: M = 5,
           vent: D | false, vents: [(x, y), ..], vent_pitch: P = 25, walls: true,
           temperature: C, pressure: ratio(MPa), bending: false,
           plug: "dry"|"lubricated", plug_stroke: L, plug_diameter: D = 42, plug_nose: R = 90,
           plug_edge: R = 10, plug_start: H = 20, heat_edge: C, sag: D)
```

- The process (with `walls`): `bending: true` lets the sheet bend as a plate of its thickness
  (D = G t^3 / 3) as well as stretch; slower (about 5-15 %), off by default. `plug:` a round plug
  at the trim's middle (dome nose `plug_nose`, its edge rounded `plug_edge`, `plug_diameter`
  across) driven from `plug_start` above the sheet to `plug_stroke` below it before the vacuum, a
  female mould's; "dry": the sheet sticks where it touches it, "lubricated": it slides on it.
  `heat_edge:` the sheet's temperature at the window's nearer side, `temperature` at its middle,
  linear between: each part of the sheet as stiff as the material's temperature shift says
  (`thermo.wlf` or `thermo.arrhenius` on its record: ABS, HIPS); refused for a sheet without one.
  `sag:` how far the hot sheet hangs under its weight before the vacuum (a female mould's, mm):
  it is hung that deep and that shape taken as its own (it flowed while it heated), thinner
  where it stretched.

- `open:` the face the sheet meets the clamp at (`body.start`): the part leaves the mould away from
  it (male) or through it (female); left out, `pull` (default Z) says the way.
- SHAPE: the feature that made the part's body. The mould's surface is the part's side on it (from
  "outer" and a male mould: the body offset inward by t; "inner" and female: outward by t; a wall:
  its hollow, or the hollow and the wall); the formed part is that surface offset by t (exact offset
  surfaces), cut square to the trim plane along the trim outline, with its flange on the table
  (male) or the mould's top (female). `trim:` a closed profile on a plane square to the
  pull; left out, the shape's box on the trim plane grown by `flange` (corners rounded to it).
- It makes two bodies: the formed part, a new body named by the feature, and the mould, in the
  part body's place: the mould's surface grown by 1 + shrink (the material's, or `shrink:`) about the trim
  plane under its middle, on a base `base` thick reaching `margin` past the trim (male), or cut into
  a block that deep under the cavity (female). Vents (`vent` across, default the material's largest,
  at most 1 mm) are drilled where the sheet meets the mould last (the cells of each low plateau
  most closed in by walls, `vent_pitch` apart), or at `vents:` (points on the trim plane's axes).
- The wall's thickness (`walls: false` skips it): the sheet as an incompressible hyperelastic
  membrane (the material's fit at `temperature`, deg C, default its normal forming temperature),
  clamped round the window, draped over a male mould as the clamp comes down, drawn by `pressure`
  (MPa, default 0.09, a vacuum) and on while part of it is free, each point stopping where it first
  meets the mould (sticking contact). An estimate: isothermal, no slip, no plug; against measured
  parts it finds where the wall is thinnest (research/thermoform/README.md has the comparison).
- `fg run --json` lists each thermoform: depth, formed and opening areas, the areal draw ratio, the
  mean wall t / ADR, the largest linear draw ratio along a row or column, the trim's size, the
  mould's scale, the vents, and `walls`: min (mm) and where, max and where, mean, the points that
  never reached the mould, the sheet's temperature and the law it read, with its source; `limit`
  (the material's thinnest wall, mm, and as a fraction of t), `verdict` ("pass": no wall under the
  limit and the sheet on the mould everywhere, else "warn"), `mass` (the material's density, and
  for `modelled`, the part at t, and `simulated`, the modelled part's side on the mould moved off it
  by the model's wall at each point: volume mm3, mass kg, cog mm, inertia about it kg mm2; it holds
  the model's material, `wall_integral_mm3`, the wall integrated over the sheet's middle surface,
  to 0.5 %, the wall scaled by about 1 % for the sharp corners and rounds the sheet bridges; at t
  everywhere it is the modelled part to 0.2 %), `shrink` (the vendor's linear shrink, the mould's
  scale; and `band`, the shrink free contraction gives from where the part set, between its
  demould temperature and its glass transition, to 23 C: [low, high], for sheets with those on
  record, null otherwise), `surface` (over the sheet on the mould: the largest principal stretch,
  the largest areal stretch, the most uneven l1/l2), `webbing` (the flat sheet's area squeezed
  across, gathered where a web starts, mm2; and the folds, points where the sheet lies on itself
  within its thickness, the first 20 of them), `blank` (W, L, t, mass) and
  `field`, how many points the wall is known at on the sheet on the mould inside the trim; `fg run F
  --json --field OUT.csv` writes them (x, y, z on the mould, wall, mm) and names the file, `--field
  inline` puts them in the JSON. `--print-art ART.ppm --print OUT.ppm` writes each thermoform's
  distortion print: the flat sheet's image (a binary PPM, 0.5 mm a pixel) that forms into the
  artwork, ART spanning the trim's box seen along the pull (both images as seen from above, the
  top row the far edge); its
  report's `print` names the file, its size, the window corner it starts at and how many pixels
  land where the sheet bridges.

The shop is data: the `thermo.*` values of the material library's records (kernel/forge-material;
a project's materials/*.toml and the user's ~/.config/forgecad/materials/*.toml are searched
first), every one with its own source or marked a stand-in, the forming windows and shrink from the suppliers' tables, the design rules from the
guides (draft 4 deg male, 2 deg female; radii t + 0.8 convex, 0.4 concave; H:D 1; a gap as wide as
the depth between raised parts; vents up to t / 2), fitted laws for ABS, HIPS and HDPE (PETG, PC
and PMMA have no open fit: a stand-in, said on every run as `StandIn`, information).
`thermo_material("NAME", shrink: ratio, draft_male: A, draft_female: A, min_radius: L | per_t(F,
plus: L), min_inside_radius: .., max_hd: ratio, max_adr: ratio, min_gap: ratio, max_vent: L |
per_t(..), min_wall: ratio, forming: (lo, hi), law: [(mu, alpha), ..], law_temperature: C)` is one
material: a name the data knows starts from its record; any other starts from ABS's with every
number a stand-in; `law` is an Ogden law (mu in MPa). `thermo_shop(materials: [..], max_sheet: (W,
L), max_depth: D, clamp: C = 25, gauges: [T, ..])` is the machine and the materials it adds or
replaces.

Every build checks the shape, the part and the machine; each is a typed warning (the part builds)
with fixes where an argument or param cures it. Severity `violation`: `DraftTooLow` (a face leaning
off the pull less than the side's least; fix: the making extrude's taper), `Undercut` (a face turned
under the pull: the part locks on the mould), `RadiusTooTight` (a round under the least for its
crease; fix: the fillet's radius), `SharpEdge` (no round; fix: a fillet of the cap's or the meeting
features' edges), `DrawTooDeep` (a region deeper than max_hd times the widest circle its outline
holds), `AreaDrawTooHigh`, `Webbing` (raised parts of a male shape closer than min_gap times the
depth between them), `ShrinkNotApplied`, `VentTooLarge` (fix: the vent), `VentMissing` (vents
given by hand; fix: the point added), `GaugeNotStocked` (fix: the nearest gauge), `SheetTooSmall`
(the trim's box and the clamp each side; fix: the sheet), `SheetTooLarge`, `TooDeep`. Severity
`warning`: `ThinWall` (the predicted wall under min_wall of t, and where; fixes: the gauge that
reaches it, more taper, a larger round there) and `Bridged` (points inside the trim the sheet never
reached). Faults the same features make in several places are one note with a `count`. The checks
run on the shape even when the solids fail. Refusals: `NoOpening` (fix: the other tool),
`TrimNotSquare`, `TrimCutsShape` (the trim must clear the shape by t), `SheetOffset` (the kernel's
offset failed: a round tighter than t, or walls meeting), `ThermoSize` (a size not positive, not
finite, or out of all proportion to the shape), `UnknownMaterial` (fixes: the shop's materials),
`NotAWall` and `WallNotUniform` (fix: from "outer"), `WallNotT` (fix: the wall's t), `NotABody`.

## Looks

```
red   = look(on: base.end, colour: "#B02020", rough: 0.4)
brass = look("Brass", on: faces(of: boss))
sides = look(on: faces(of: base, normal: X), texture: "checker.png", map: "box", scale: 8)
```

An appearance for faces of the part. It is a named top-level statement that makes no solid,
appearance only like `decal`: the build, the measures and every export are unchanged by it, and
its numbers are not linted.

- **Faces.** `on:` takes faces, in the selection language. They are kept by their kernel names and
  found again in the finished part, so a look follows its faces through every edit that keeps
  them.
- **Appearance.** The first argument (or `appearance:`) is a name in the appearance library: the
  project's `materials/appearances.toml`, the user's, then ForgeCAD's. A name not there is drawn
  as the part's, and Render Studio's Looks says so.
- **Changes to it.** `colour: "#RRGGBB"`, `metal: true|false`, `rough:` 0 to 1, `coat:
  true|false`.
- **Texture.** `texture:` is a PNG or JPEG, found and fenced beside the part as a decal's image is.
  It is referenced, never embedded, and its bytes are an input of the run. The image multiplies
  the base colour and repeats every `scale:` mm (default 50), turned by `rotate:`.
- **`map:`** is how the texture is laid on the faces:
  - `"planar"`: projected along the first face's normal, or `along:`
  - `"cylinder"`: wrapped round the faces' cylinder, arc length true
  - `"box"`: triplanar, the part's x, y and z planes blended by the normal
  - `"uv"` (the default): each face by its own surface: a plane's frame, a cylinder's angle and
    height, a sphere's latitude and longitude, anything else boxed
- **Stacking.** A later look is over an earlier one on a face they share, and decals are over
  looks (a decal's ink blends into the look under it).

Warnings, on the statement: `LookFacesGone` (none of its faces is left), `LookMap` (`map:
"cylinder"` on faces that are not one cylinder; boxed instead; fix `SetArg map "box"`).
Errors: `MissingArg` (no faces, or nothing to change), `BadValue`, `Conflict` (a texture's
placement with no texture), `UnknownWord`, `File`, `WrongType`. `fg build --json` lists them
(`looks`).

In the app, Render Studio's Appearance brush has Paint › Faces: a face clicked is written as a
look of the brush's appearance (that look's `on:` extended, else a new `lookN`). Looks lists the
document's looks; the one chosen has Appearance, Colour, Roughness, Metal, Clear coat, Texture
(Choose… copies an image picked elsewhere beside the part), Map and Repeat every, each one
`SetArg`, and Remove look. The viewport and Render Studio's path tracer both draw them.

## Lights

```
scene = lights(style: "studio")
scene = lights(style: "warm_light", key: {dir: (1, -1, 2), frame: "world", strength: 0.7},
               fill: {colour: "#D2E0FF"}, studio: "softbox", turn: 30deg, strength: 1.5,
               exposure: 0.5)
```

A document's lights: how the app lights this part wherever it is opened. It is a named top-level
statement that makes no solid, and a document has one (a second is `DuplicateId`). It is
presentation only, like `camera_path`: the build, the measures and every export are unchanged by
it, and its numbers are not linted. With none, the app's own settings light the part, as before.

Arguments:

- `style:` is the viewport's lighting style: `studio` (the default, and the studio set),
  `two_lights`, `cool_light`, `warm_light`, `grid_light`, `sharp_highlights`, `soft_light`,
  `dark_sky`. Each is a key light, a fill light, the room's light from below and above, and the
  highlights.
- `key:` and `fill:` change that style's light, each field given:
  - `dir: (x, y, z)`: toward the light, made unit
  - `frame: "eye"|"world"`: eye is right, up and back from the view; world is z up
  - `colour: "#RRGGBB"`
  - `strength:` 0 to 4
- `studio:` is Render Studio's lighting: `"softbox"` (the drawn studio), an HDRI by its key or
  name, or a Radiance `.hdr` file.
  - `turn:` is its turn about z.
  - `strength:` is 0.05 to 8 times.
  - `exposure:` is -4 to 4 stops.

Errors: `UnknownWord` (`style`, `frame`), `UnknownArg` (a light's field), `BadValue` (a zero
direction, a colour that is not `#RRGGBB`, a value out of its range), `WrongType`, `WrongDim`.
`fg build --json` lists them (`lights`).

In the app, Render Studio's Lighting fold shows whether the document's lights or the app's
settings light the part.

- Its Viewport row chooses the style.
- Save Lights to Document (or Update Document Lights) writes the statement with the Studio's
  lighting. That is one `AddFeature`, or a `ReplaceFeature` of the one there.
- The browser lists the statement, and a double click opens Render Studio.

## Camera paths

```
tour = camera_path(seconds: 8, keys: [{t: 0, view: "iso"},
                                      {t: 4, view: "front", dist: 300},
                                      {t: 8, view: "iso", turns: 1}])
orbit = camera_path(turntable: 1, seconds: 12)
```

A named top-level statement that makes no solid. It is presentation only, like `properties`:
the build, its stages, the measures and every export are unchanged by it, and its numbers are not
design numbers, so there is no loose-literal lint. The app's Capture plays and records it, and so
does `forgecad record F --path tour`.

The camera is the app's orbit camera, with z up.

- `yaw` is measured from +x toward +y.
- `pitch` is measured up from the xy plane, from -90deg to 90deg.
- The eye lies along (cos p cos y, cos p sin y, sin p) from the target.

Arguments:

- `seconds:` is the path's length. Left out, it is the last key's time, or 12 for a turntable
  with no keys.
- `keys:` is a list of keyed literals.
- `turntable: N` turns the whole path N times at a steady rate.
- `ease: "smooth"|"linear"`. `"smooth"` is a monotone cubic that starts and ends at rest and
  never overshoots a key.

A key's fields:

- `t` (seconds, required, rising).
- `view:` (`iso front back right left top bottom`, the eye's direction), or `yaw:` and `pitch:`.
- `roll:`, `dist:` (mm), `fov:` (the vertical field), `target:` (a POINT or `(x, y, z)`).
- `turns:` adds whole turns to the yaw on the way into this key. The sign gives the direction.

A value a key leaves out is held from the key before it. Before the first key that gives a value,
that key's value applies. A value no key gives is the app's: the subject framed as a photo frames
it (70 %), from the path's direction, and the view's field. Between keys the yaw takes the shorter
way round.

Errors, each on the statement:

- `MissingArg` (no keys and no turntable; a key without `t`).
- `BadValue` (times not rising, a time outside `seconds`, a pitch past 90deg, a distance of 0 or
  less, a field outside 0 to 180deg, `view` with `yaw` or `pitch`).
- `UnknownWord` (`view`, `ease`), `UnknownArg` (a key field), `WrongDim`, `WrongType`.

`fg build --json` lists the paths (`camera_paths`). A param a key reads counts as used by the
path.

In the app, Capture Settings › Camera chooses Turntable or a path:

- A path chosen (or its browser row double-clicked) is previewed in the view from a strip at the
  view's foot: the transport, a scrubber, the time, its keys and Done (or Esc), which brings the
  settings back. The settings window steps aside so the view is clear. Preview Path opens the
  strip again.
- Add Key Here writes the view's camera as a key at the preview's time (one `SetArg` of `keys`,
  every other key kept as written). A key within 1 ms of that time is replaced.
- New Path adds `cameraN = camera_path(..)` with the view as its first key.

## Functions and recursion

Functions are pure: they see their arguments, shared params, other functions and built-ins. A
call assigned to a name puts that name in the ids of the features its body makes. Recursion is
allowed; each top-level statement may make at most 100000 calls, nested at most 128 deep (`Fuel`).

## expect

`expect volume|area = V +- T[%]`, `expect faces|edges|bodies|holes = N` (holes: round holes of the
finished part), `expect section_area(V) = A` (the material cut by the plane z = V), `expect valid`. A failed line is
`ExpectFailed` with the measured value and the limit, said in words (`expected 12 faces, found 11`,
`expected no interferences, found 1`, `expected clearance at least 2 mm, found 1.4 mm`) and the
line as written in its detail (`expect faces = 12`). An expect whose limit is the measured value
to the last digit is the lint `ExpectCopied`.

The built part's measure (`fg run --json`: `part`) is its volume, area, centroid, faces, edges,
bodies, validity and `bbox` (`[xlo, ylo, zlo, xhi, yhi, zhi]`). The box is tight, not a hull of
the faces' bounds: the edges' own extremes (an arc's, not its circle's), widened by a face that
bulges past them (a dome's top, a swept tube's crown), met to within 0.05 by meshing that face
alone; it is worked out beside the mass properties, so a build waits for neither.

## Assemblies

Any document may hold bodies, components and joints: a big multibody part with joints, an
assembly of part files, or a mix. A first line `assembly` marks the file an assembly before it holds
anything (an empty one, ready to place into); it refuses nothing. A
document's statements may make instances of part files, subassemblies and components of its
own, joints and loose constraints between their references, relations, fits and fit rules; it is
solved by forge-asm (constraints between frames: trees placed in closed form, loops by Newton).
Ids follow the rules above: `bolt = part(..)` inside `for k in 0..4` is `bolt[0]`..`bolt[3]`. A
document that makes no component and no link is a part, run as before.

```
component peg(d: 6, h: 30) {                   # a part as a function of its params; places nothing
  sketch s(on: xy) {
    c = circle((0, 0), d / 2)
  }
  shank = extrude(s, h)
  properties(part_number: "PEG", material: "AISI 304")
}
p1 = part(peg(d: small, h: len), at: (-30, 0, 8))    # an occurrence of a call
p2 = part(peg, at: ..)                                # the defaults
lid = extrude(lp, t, new: true)                       # a body of this document
hinge = revolute(lid.hp, base.hp, turn: open)         # naming bodies makes them components
```

- **Components of this document:** `component NAME(p: DEFAULT, ..) { STATEMENTS }` (top level;
  `ComponentNotTopLevel`) is a part of its own over this file's text: its own history and model
  space, seeing the document's shared params, functions and component definitions written above
  it, nothing else; its params read as values carrying the call's provenance (`peg(d: small)`:
  `small` drives it); a param's default sees only shared params. `shared` inside is
  `SharedInComponent`. A block may hold anything a document holds: bodies, components, joints; a
  call that places or joins is a subassembly under its occurrence (`b1.l1`). Components placing
  each other round are `ComponentCycle`; a run has one budget (`Fuel`). A call
  `NAME(p: v)` is a part: equal values are the same part (one BOM row, file `#peg(d=6,h=30)`),
  evaluated once per values and provenance. Its features are `peg.shank` (what edit ops name),
  its references `OCC.NAME` evaluated inside it, as a file instance's are. Another occurrence's
  geometry given as an argument (`lid(rim: b1.wall.end)`) is made in context: its frame where
  that occurrence is written (never where the solve moves it), an input of the call.
- **Other files:** `part(FILE, config: "ROW")` places one of a part family's configurations (see
  Params); `part(FILE, with: {p: v})` sets the file's shared params for that occurrence
  (a part of its own, `mug.fg|with:p=v`; an unknown one `PartFile NoParam`).
  `subassembly(FILE, with: {p: v})`, or `config: "ROW"`, does the same for an assembly file, each
  occurrence with its own values, its parts placed and counted as without it, `flexible:` or not.
  `t = use(FILE)` then `part(t.cup(d: 3))` places a used file's component; one that places others
  is `PartFile ComponentPlaces` (give it a file of its own, placed with `subassembly()`). `with:`
  and used components count in the run's one budget (`Fuel`), at most 16 inside one another, a
  run's subassembly texts at most 256 MB together; a file placing itself, whatever its params, is
  `Cyclic`.
- **Bodies as components:** a joint or constraint end whose first name is a body of this
  document (`lid.end`, `slat[2].side(p.o[1])`) makes that body a component (`#lid`), placed where
  it was made. The end is evaluated here, as written; a name that is not the body feature's own
  (`lid.hp`, `lid.plane(at: .., normal: ..)`) is the document's, owned by the body. A face or edge
  set belongs to the body holding it; any other end of the document is `NoComponent`. A body a
  later boolean takes is `BodyGone`.
- **Ground:** an occurrence is grounded only as written: `ground: true` on its placement, or the
  statement `ground(X)` (a body component too). Nothing grounded is the warning `NoGround`: each
  part starts where it is written, its freedoms free. The bodies no joint names are one
  occurrence, `#root`, held where the document makes them.
- **Expects:** part measures (`volume`, `valid`, ..) are of the document's model as made; the
  assembly measures below of the solve; `x(lid)`, `z(lid)` take a body component.
- **Replace a component:** `{"op":"ReplaceOccurrence","id":"peg","file":"stem.fg","remap":[{"from":
  "pin.start.center","to":"stem.start.center"}]}` places `peg` from another file and rewrites each
  reference into it (`peg.pin.start.center`) as `remap` says. `forge_lang::replace::plan` (the
  app's Replace…, on an occurrence's menu) proposes it: a reference the new part resolves is kept,
  one it doesn't is remapped to the same role on the new part's only feature of the old one's
  kind, the rest are listed with the new part's names to pick from; a new part that doesn't
  build is `PartFile`. One op, one undo step; its inverse puts the file and references back.
- **Assembly cuts:** `notch = cut(cutter, through: [a, b])` takes the tool occurrence's solid
  out of each occurrence it goes through (and what is placed under them), where the solve put
  them; the part files and the BOM are unchanged (place the cutter `reference: true` to keep
  it out of the BOM), the cut is an assembly feature, and `cut(..)` without `through:` is still
  the part feature. A cut through its own tool is `BadValue`; one the boolean refuses for an
  occurrence leaves it uncut with a `NoEffect` warning. The cut bodies are made when the
  assembly is drawn or exported (`render`); masses are the parts'. Assemble > Cut writes it.
- **In-context design:** in a part file, `ctx = in_context("frame.fg", "base.plate.end", at:
  (..), normal: (..), x: (..))` is a plane from an assembly that places this part: the
  reference's frame where the solve put its occurrence, in this part's own space, cached in the
  call so the part builds on its own and never runs the assembly (`sketch s(on: ctx)`). With no
  frame yet it is `BadValue` (Update in Context writes it). Manage > In Context lists the
  part's in-context planes with their sources, adds one (an assembly beside it that places
  this part, a reference typed), and Update in Context sets every one's frame from its
  assembly again, one undo step.
- **Exploded views:** `service = explode((lid, Z, 40), ([bolts, nut], -X, 15))`: steps in turn, each
  `(occurrences, direction, distance)` moving its occurrences (and what is placed under them: a
  subassembly's parts, a pattern's copies) the distance along the direction (`X`, `-Z`, `(1, 1,
  0)`). A step that isn't such a triple is `WrongType`, an empty view `MissingArg`, a zero
  direction `BadValue`. The app's Explode
  window plays a saved view or the automatic one, draws each part's trail by its steps' corners,
  and adds a step (the browser's occurrence, ±X ±Y ±Z, a distance) to the view shown, or makes
  `exploded = explode(..)`. A drawing's `base_view(.., explode: "service")` draws that view (a
  name the assembly lacks: a warning naming the ones it has, drawn by the automatic plan);
  `explode: 1` is the automatic one, as before.
- **Drawing units:** `sheet("B", units: "in")` writes the sheet's dimensions in inches as ASME
  Y14.5 does: 3 places unless `places:` says, no zero before the point, trailing zeros kept
  (`.500`, `2.362`), tolerances alike; `dual: true` adds the other unit in brackets (`2.362
  [60]`). A dimension's own `units:` and `dual:` win over its sheet's; a word other than "mm"
  or "in" is `BadValue`. An inch sheet's DXF is in inches (`$INSUNITS` 1, coordinates and text
  heights / 25.4); a measured value (`fg query`, fixes) stays in mm.
- **Drawing tables:** `holes = hole_table(top)` tags each hole the view looks down (a letter a
  size, largest first: A1, A2, B1 ..) and tables TAG, X, Y (from the view's lower left), SIZE
  (`⌀8 THRU`, `⌀4 ↓5`); `bends = bend_table(flat)` tags a flat view's bend lines and tables
  TAG, DIRECTION, ANGLE, RADIUS and the K the allowance was made with (a view that isn't a
  flat pattern: `BadValue`); `revs = rev_table(rows: [("A", "2026-11-01", "First", "DB"), ..])`
  or `rev_table(from: "history")` (the model's releases; not both). Each takes `at:` (its lower
  right on the sheet). Annotate > Table places them, Bend Table off without sheet metal.
- **Title blocks:** `tb = title_block([(x, y, w, h, "LABEL", "text {title}"), ..])` (mm from
  its lower left) and `sheet(.., title_block: tb)` (or `"tb"`, a block made further down) draw
  the drawing's own block at the sheet's lower right: `{title}`, `{number}`, `{rev}`,
  `{size}`, `{material}`, `{scale}`, `{sheet}`, `{drawn}`, `{date}`, `{mass}`, `{company}`,
  `{tolerance}` and `{iprop.KEY}` (the model's iProperty or custom property) filled in.
  Without it the ANSI block is drawn as before. Place Views > Title Block starts one in the
  ANSI layout. Output > Export PDF asks where (a download in the page); Print sends the sheets
  to the system's print service (`lp`; Windows' print verb; the browser's print).
- **Drawings in the file:** `drawing NAME(..) { .. }` at the top level, any number: the drawing
  language (as a drawing file's) over this document; `part()` with no file draws this document's
  model, `part(component: "lid")` one of its components on its own, `part("x.fg")` any file. The
  block sees the shared params; the model's run skips it. `fg run F.fg --json` lists the blocks
  (`drawings: [{id, line, sheets, views, errors}]`) without drawing them; `fg run F.fg --drawing
  NAME [--pdf|--svg|--dxf OUT]` draws one; a drawing op with `"drawing": NAME` (`fg edit`)
  writes inside that block. A drawing file's first line `drawing` stays as it is.
- `subassembly(FILE)` of a file with components of its own (inline calls, bodies): the file is
  evaluated and built as a document, its parts made there and named through it
  (`box.fg|#lid(w=40)`, one BOM row per call wherever it is placed); `part()` of a file that
  places components is `PartFile` (use `subassembly()`); a file holding only component
  definitions is a part.
- **Refactors** (`fg edit F '{"op":"MakeComponent",..}'`, all or nothing): `MakeComponent
  {statements, name}` (statements into a component placed where they were; `ReadsOutside`,
  `StillReadBy` with every reader), `ExtractComponent {component, file}` (its own file, each call
  `part(FILE, with: {..})`, shared params it reads passed, functions copied; `ReadOtherwise`,
  `FileExists`), `InlineComponent {file, name}` (back, where it was; `NotInlinable`).

```
assembly

shared m = 6
param crank.turn = 30deg                       # drives are params: motion is a SetParam

base = part("base.fg", ground: true)           # a part file, relative to this file
arm = part("link.fg", at: pose(at: (0, 50, 0), rz: 30deg))    # the written pose: the solve's start
post = subassembly("post.fg", at: (100, 0, 0))
crank = revolute(arm.a, base.o2, turn: turn, limit: (lo, hi))
slide = slider(block.glide, base.track, along: x)
nut = cylindrical(n.bore, post.rod.axis)       # through a subassembly: post's instance rod
seat = mate(cover.face, base.top, offset: 0.5) # loose constraints mix with joints
pins = gear(crank, idler, ratio: k)            # relations: gear, rack_pinion, screw, linear
f = fit(bolt, base)                            # this pair's contact is meant
m6 = fit_rule(external_thread, internal_thread, size: m, min_engagement: 6)
expect clearance(arm, post) >= 2 at crank.turn = 90deg
```

- **Instances:** `part(FILE, body:, at:, ground:, reference:, suppressed:)` and
  `subassembly(FILE, at:, with:, ..)`. `at:` is a pose: `pose(at: (x, y, z), z: DIR, x: DIR, rz: ANGLE)`,
  a point, or a plane. Written poses are where the solve starts, not design numbers: no
  literals-in-params lint. A reference instance is checked but not counted in the BOM.
- **Flexible subassemblies:** `door = subassembly("door.fg", flexible: true)` is solved in this
  document, not placed rigid: what its own joints leave free (a door's hinge) moves with this
  document's joints. `hold = fastened(door.leaf.a, guide.a)` turns the hinge to meet the guide,
  where a rigid door's would be a conflict. Its occurrences keep their names (`door.leaf`), and
  with nothing here moving it every part is where the rigid placement puts it. Each starts where
  the rigid one is and moves only as far as this document asks. `flexible:` on a part is
  `BadValue`; a subassembly with nothing grounded in it stays rigid, with the warning
  `FlexibleRigid` saying why.
- **Bill of materials:** `bill = bom(columns: ["item", "qty", "part_number", "description",
  "material", "mass", "file"], level: "flat")` says what the BOM's table holds. Columns are
  `item qty file material mass`, any iProperty key (`vendor`, `stock_number`, ..) and
  `custom.NAME` for a custom property; `level: "flat"` lists every part multiplied out through
  subassemblies, `"top"` this document's own lines (a subassembly is one line, by its file).
  Without it the table is those seven columns, flat. A column or level it has no word for, a
  column twice or a second `bom(..)` is `Bom`, with the words. `forgecad export F bom [csv|xlsx]
  [top|flat] [-o F-bom.xlsx]` writes it (CSV per RFC 4180; XLSX a one-sheet workbook, headings
  frozen); the app's Bill of Materials dialog chooses the level and columns, saves them to the
  document (`bill = bom(..)`, or SetArg on it) and exports the same two files.
- **Standard parts:** `std(FAMILY, size: S, length: L, thread: "modelled"|"cosmetic", grade: G,
  sheet: T, at:, ground:, ..)` places a part made from the standard parts library's table
  (`stdparts/`): `std("ISO 4762", size: "M6", length: 20, grade: "10.9")`. Its thread is modelled
  (a helical groove) unless `thread: "cosmetic"` (the shank at the major diameter, a nut's bore at
  the minor). Every use of one key is one part, built once and placed at each use. Its anchors are the
  generator's (screws: `head`, `top`, `thd`, `tip`; nuts: `seat`, `thd`, `end`; washers `a`, `b`,
  `bore`; PEM-type parts `flush`). A size, length or option the table does not hold is a typed
  error (`StdUnknownFamily`, `StdUnknownSize`, `StdNeedsLength`, `StdUnknownLength`,
  `StdUnknownOption`) with the valid ones and, where one is clear, a SetArg fix to it. `fg std`
  lists the families, a family's sizes and lengths, or writes a part's file; `std:FAMILY|SIZE|L`
  runs as a file name.
- **References:** `inst.NAME` is the part's reference by name, evaluated in the part file: an
  anchor (`a = anchor(plane(..))`), a role name (`shank.axis`, `bar.end`), a sketch point; through
  subassemblies, `sub.inst.NAME`. `inst` alone is the instance's own frame. A call on an
  instance or reference is the part's own expression, its arguments evaluated in the part file:
  `peg.pin.end.center`, `yoke.plane(at: edges(between: (boss.end, boss.side(plan.c))).center,
  normal: boss.end.normal)` (what the app writes for a pick no declared anchor names). A
  reference that resolves to nothing is `BrokenAnchor`, before any solve.
- **Joints** (A moving, B the reference; values in B's frame): `fastened`, `revolute` (`turn`),
  `slider` (`along`), `cylindrical` (`along`, `turn`), `pin_slot` (`along` B's x, `turn`), `planar`
  (`x`, `y`, `turn`), `ball`. A value given is a drive; `limit: (lo, hi)` (or `turn_limit:` ..)
  bounds it; `flip: true` turns A's z over. `j.turn` is the value, for relations and expects.
  `suppressed: true` on a joint or constraint lists it and leaves it out of the solve.
- **Constraints**, each a known number of freedoms removed: `coincident` (3), `on_plane` (1,
  `offset:`), `on_line` (2), `mate` / `flush` (3, `offset:`; mate opposes the normals),
  `concentric` (4), `insert` (5), `parallel` (2), `perpendicular` (1), `angle(a, b, V)` (1),
  `distance(a, b, V)` (1), `lock` (6). Loose constraints that are exactly a joint's bundle are
  solved as that joint.
- **Fits:** `fit(a, b)` declares one pair's contact intended. `fit_rule(A, B, size:,
  min_engagement:)` covers every pair it matches: by anchor kind (`external_thread`,
  `internal_thread`, `shaft`, `bore`, or a part's own `kind("dowel")`) and size, the two anchors on
  one axis, or by part file (`fit_rule("bolt.fg", "plate.fg")`). Threads engaged less than the
  rule's minimum, or the shop's (one diameter), are `ShallowEngagement`; `min_engagement: full`
  asks the screw to fill the internal thread's whole depth. Every threaded fit's engagement is
  reported (`assembly.engagements`: measured, minimum, short or not).
- **In a part file:** `tap = anchor(REF, kind: internal_thread, size: m, depth: t)` declares an
  anchor with a fit feature (a thread runs `depth` along the anchor's z); `dowel = anchor_kind()`
  declares a kind of the part's own.
- **Expect:** `interferences`, `interference(a, b)` (volume), `clearance(a, b)`, `distance(a, b)`
  (origins), `x|y|z(a)`, `value(j.turn)`, `mobility`; `gap(a, b)` (two parallel planes' spacing,
  `rack.ear.bottom`; else `NotParallel`), `axis_offset(a, b)` (b's axis origin off a's axis) and
  `axis_angle(a, b)` (degrees) for holes on one axis (`tray.lh.a.axis`: a sketch circle's);
  `at P = V, ..` holds params for that line.
  Wherever an instance goes, a reference does too (`x(rail.eia[0])`, `z(crank.bar.end)`): its
  frame in the world. A subassembly is all of its parts: `clearance(s, a)` is the least over
  them, `interference(s, a)` their summed volume. `interference(a, b)` is the solids' exact
  shared volume whatever a fit or fit rule says (fits change only which overlaps warn;
  `interferences` counts the unintended ones). An expect that cannot be measured is the error
  `ExpectUnevaluable` (why: a missing argument, no such reference, not a place, no solid, no
  joint value), never skipped; `fg run --json` lists every expect with its measured value, limit
  and verdict.
- **Results**, typed: errors `BrokenAnchor`, `WrongReference`, `Conflict` (the minimal set,
  per constraint with its joint; fix: delete the statement left out), `LimitViolated` (fix:
  SetParam the drive to the nearer limit), `NotConverged`, `NoGround`, `UnknownKind`,
  `PartFile`; warnings `Redundant`, `Interference` (fix: add a `fit`), `ShallowEngagement`;
  information `IntendedContact`. `fg run --json` gives `assembly`: poses, joint values and free
  motions, mobility, fit rules and the pairs they covered, BOM, part hashes, timings.
  `fg run --render` draws the posed assembly; `fg serve` keeps the solve, so a drive edit
  re-solves only its partition and re-tests only what moved.

## Harnesses

A wire harness is written in an assembly, or in a file of its own that an assembly places. Every
place in it is a reference on the assembly's parts (an anchor, a role name, a face or edge through
a part expression), worked out after the solve: routes follow the parts.

```
harness loom(slack: ratio(0.03), round_up: 5, insert: 4) {
  w22 = wire_type(awg: 22, od: 1.6, min_bend: 5, colour: "RD", source: "datasheet rev C")
  w26 = wire_type("T26-BK")                      # a wire library row
  J1 = connector(ctrl.face, pins: ctrl.pin)      # face anchor (z: where wires leave); pins: pin[1]..
  J2 = connector(m1.face, pins: {a: m1.pa, b: m1.pb})
  n1 = node(J1, out: 10)                         # the connector's exit node, 10 out along its z
  hub = node(plate.clip, off: 12, along: "x")    # routes pass through along the anchor's x
  n2 = node(J2, out: 10)
  trunk = segment(n1, hub)
  up = segment(hub, n2, via: [frame.corner], covering: "PET braid 6", wall: 0.5, loop: 40)
  W1 = wire(J1[1], J2.a, type: w22)               # through the shortest chain of segments
  W2 = wire(J1[2], J2.b, type: w26, through: [trunk, up])
}
```

- `harness NAME(bend_k: 3, k: 1.5, slack: ratio(0), round_up: 0, lead: L, insert: 0, empty_d: 2,
  ties: 100)`: `ties` the cable ties' pitch along bare bundles (0: none; ties also sit where the
  wires settle beside a branch and a breakout);
  ids inside are `loom.W1`; edit ops reach them as a component's (`AddFeature {before: "loom."}`).
- A file whose first line is `harness(ctrl, m1, plate, slack: ..)` is a harness of its own: the
  names are the occurrences it wires; `loom = subassembly("loom.fg", ctrl: ctrl, m1: m1, plate:
  plate)` places it, evaluated in the placing document (its shared params too). Run alone it is
  `HarnessPlacedOnly` (information).
- `wire_type(NAME, ..)`: NAME a row of the wire library (CSV in the project's `wires/*.csv`, then
  `~/.config/forgecad/wires/*.csv`, its columns by a header line: `name` and any of the fields
  below; with no header `name,awg,mm2,od,min_bend,colour,source`; a row with no source is
  refused, `WireRowUnsourced`); arguments override it. No tables are shipped. Its fields, every
  one optional but the OD (or a gauge to work one from):
  - conductor: `conductor` (Cu, tinned Cu, Al, CCA), `awg` or `mm2`, `strands`, `strand_d`,
    `conductor_d`, `ohm_km` (else worked out from the cross-section for Cu (1/58 ohm mm2/m) and
    Al (0.028264), the constants of IEC 60028 and 60889);
  - insulation: `insulation` (PVC, XLPE, PTFE, silicone, TPE, PE ..), `wall`, `od`, `colour`;
  - ratings: `temp` (deg C), `volts`, `min_bend`, `spec` (UL 1007, SAE J1128 TXL, ISO 6722 ..:
    words only) and `spec_tag`;
  - part numbers: `maker`, `mpn`, `part_number` (ours); and `source`. With a gauge and no OD, the conductor's diameter
  (0.127 mm × 92^((36 − awg)/39)) is used, `NoInsulationOd`.
- `connector(FACE, pins: REF | {key: REF, ..}, insert: L)`; a pin is `J1[3]` or `J1.a`.
  `node(J, out: L)` is its exit node (directed along the face's z); `node(REF, off: L, along:
  "x"|"y"|"z", lead: L)` any other: `off` along the reference's z, `along` the axis every route
  passes through it along (a clip). A node with no direction is a free corner. `clip: true`: a
  clip seated on the reference (its z up), the bundle held through it, lifted by the clip's wall
  and half the thickest bundle through the node; drawn as a band round the bundle on a saddle.
- `twist(W1, W2, .., lay: L)`: wires run as one, turning once every `lay`; packed together in each
  bundle; a wire not joining the same connectors as the first is `GroupSplit`.
- `segment(A, B, via: [REF..], k:, bend_k:, wall:, covering:, loop:, d:)`: a run of the network,
  its centreline lines and tangent arcs through the vias (a directed end leaves along its
  direction for `lead`, the segment's minimum radius by default).
- `wire(FROM, TO, type:, through: [SEG..], colour:, current: A)` (or `color:`): from pin to pin;
  `current` gives its voltage drop (its cut length times its type's ohm/km, times the current);
  without
  `through:` the shortest chain (Dijkstra on the segments' polyline lengths). The colour is an
  IEC 60757 code (`RD`, `BK` ..) or a word, the first the base colour, then up to two tracer
  stripes (`WH/BU` is white with a blue tracer; `GN-YE`, or
  DIN 47100's pairs written together, `WHGN`), or `#rrggbb`; it, else the type's, else a palette
  colour by the wire's name, is what the wire is drawn in, its tracers as helical bands.
- Drawn, every wire is its own tube: in each segment a slot of the wires' circle packing (larger
  first, each where it least grows the bundle; `d_pack` in the report), carried along the
  centreline in its rotation-minimising frame; at a node it moves smoothly to its slot in the next
  segment; at each end a breakout of two tangent arcs from the bundle's start to its pin, into the
  pin by its insertion (3 mm drawn at most). A breakout tighter than the wire's `min_bend` is the
  warning `BreakoutTooTight` (move the exit node out). A covered segment is drawn with its sleeve.
- Each segment's bundle: one wire is its own OD, two or more max(sqrt(K Σd²), d₁ + d₂), plus 2 ×
  wall; its minimum radius max(bend_k × D, each wire's min_bend). Every corner is an arc of that
  radius, or the tightest that fits with the warning `BendTooTight` (segment, corner, needed, got).
  A wire's length: (stubs + centrelines + service loops) × (1 + slack) + insertion at both pins,
  rounded up to `round_up`.
- Every wire is checked against every other and against every part's solid: `WireClash` (the
  wire, what it runs into, where). Wires change slots without passing through each other along a
  bundle (each packing turns rigidly along its run, and a branch keeps its wires' places and
  closes up); where they still pass, at a breakout or a branch, it is said.
- Warnings: `BendTooTight`, `BreakoutTooTight`, `WireClash`, `GroupSplit`, `KinkAtNode` (a wire turning through a free node: the angle and which
  way; add `along:`), `NoPath`, `PathBroken`, `NoInsulationOd`; information `SegmentEmpty`; errors
  `PinUnknown`, `NoExitNode`, `HarnessBrokenRef`, `UnknownWireType`, `WireRowBad`,
  `HarnessOccurrences`, `HarnessFile` (inside a placed file, with its line), `HarnessNotTopLevel`.
- `fg run --json` gives `assembly.harnesses`: connectors and pins, nodes, segments (length, D,
  R_min, tightest radius, wires), wires (path, every length term) and the BOM (wire by type,
  coverings by length, connectors). `fg harness F.fg [--harness NAME] [--csv OUT|-] [--import
  LIST.csv [--apply]]`: the report, the wire list (`id,from,to,type,colour,path` and the lengths),
  or a list's import: the diff by wire id and the edit ops, written with `--apply`. The wire list
  carries each wire's resistance, current and voltage drop and its type's every field; the BOM
  lists wire by type and colour (what is ordered) with maker, MPN and our part number.

## Rules

| rule | level | what |
|---|---|---|
| named-features | error | a feature is made only by an assignment |
| keyed-ids | error | loop instances keyed by range index or label |
| single-assignment | error | no rebinding, no shadowing |
| no-positional-selection | error | no `extreme:` selections |
| literals-in-params | lint | numbers other than 0, 1, 2, 90/180/360deg (and whole numbers in counts: range bounds, indices) belong in params; fixes: LiftLiteral (local or shared) |
| scoped-params | lint | a param of another feature read without a link; fixes: AddLocalParam, MakeShared |
| world-only-first | lint | world planes or directions after the first feature |
| expect-copied | lint | an expect copied from a run |

Dimension mixing, unknown names, wrong types, arity and index errors are type errors, always.

## Errors, lints and fixes

Every error and lint is a typed record: `kind`, `span` (byte offsets, line, column), its data (the
param, the measured value, the limit, ..), a `text` rendered from the data, and `fixes`: typed
edit ops that would remove it. Warnings that are not lints: `UnderConstrained`, `UnusedParam`,
`NoEffect` (a feature that changed nothing). `NoEffect` and `UnderConstrained` are checks: a run
without checks, as a UI's first shows the shape, leaves them to the run with them. A fillet, chamfer, shell or face fillet the kernel
refused (`Build`) whose size one param drives gets a SetParam fix to the largest value that builds
(`fg run`, `fg edit`; `Options::fit_sizes`: a few rebuilds from that feature on, only when refused).

## Edit ops

Each is a pure function of (document, op): it replaces one span or inserts at one point; every
other byte stays. `fg edit F.fg '{"op":"SetParam","param":"base.t","value":{"value":8,"dim":"Length"}}'`

```
SetParam {param, value}             the param's right side becomes the literal (all it drives)
                                    (a measured param: MeasuredParam)
SetParamText {param, text}          the param's right side becomes the expression text: an equation
                                    (`w / 2 + 1in`) or what isn't a number (`"SHS 50x50x3"`); one
                                    expression, reading only names bound above it; a new param is
                                    AddFeature `shared n = ..`
AddLocalParam {feature, name, value}   param FEATURE.name = value, above the feature
MakeShared {param}                  param F.x = v  becomes  shared x = v
SplitInstance {id, param}           param ID.x = <param's right side>: that instance's own
AddFeature {before, text}           statements put in above `before` (or at the end)
DeleteFeature {id}                  the statement making id taken out
ReplaceFeature {id, text}           that statement (and its params just above) becomes text, in place
                                    (a sketch's: dropping an entity a later statement reads,
                                    `sk.p`, is EntityStillRead; fix: delete the reader)
MoveFeature {id, before}            that statement moved above `before` (or to the end)
LiftLiteral {span, name, scope}     a loose number replaced by a new param (shared or local)
SetArg {id, arg, text}              keyword argument arg of the call making id becomes text
                                    (`#K`: its K-th positional argument)
SetProperty {key, text}             an argument of properties(..) set (null: taken out)
Rename {from, to}                   a top-level name and every use of it renamed
Suppress {id}                       the statement making id, its params, and every statement
                                    reading what they bind out of the build, each kept as
                                    a comment `#~ID LINE` (one sharing a line with a statement
                                    kept on a line of its own: `#~ID<`, `#~ID>`)
Unsuppress {id}                     those lines put back as they were
Respell {span, to}                  the name read at span written `to` (UnknownName's fix: the
                                    nearest name in reach, two edits or fewer away, the part's
                                    names before built-ins); a binder or a part of a token is
                                    refused (NotARead)
Undo | Redo                         (`fg edit F`) the file's last edit taken back, or put back
                                    (its log `F.fg.log` beside it)
```

Inside a component: an id or param whose first name is a component (`peg.shank`, `peg.shank.d`)
is the same op on its statements; `AddFeature {before: "peg."}` puts the statement at its end;
`SetArg {id: "peg", arg: "d", text}` sets a param's default, or adds the param.

A name a built-in also has is `ShadowsBuiltin`, with the fix Rename to `NAME_1`.

An op fails only with a typed error: `UnknownParam`, `UnknownFeature`, `NotAStatement` (an
instance made in a loop or call: edit its params, or SplitInstance), `NameTaken`, `EditDim` (the
value's dimension is not the param's), or the edited document's own errors.

## Queries

`fg query FILE QUERY.. [--json]` (`forgecad query F.fg ..`, the agent's `fg_query`) builds the part
or assembly and answers in numbers, typed JSON with `--json`, the same every run. Coordinates are
the assembly's (a part alone: its own); `in OCC` gives an occurrence's part frame; mm, degrees.

```
holes [of OCC] [d D]           each round hole (B-rep cylinders, imports too): centre, axis, d, depth
section x|y|z=V [of OCC]       the outline at a plane: loops of lines and arcs, areas, extents
section at X Y Z normal NX NY NZ
aligned [HOLE HOLE] [tol T]    holes of different parts on one axis; two: their offset and angle
gap FACE FACE                  least distance face to face (parallel planes: their spacing)
interference [OCC OCC]         each clash: volume, centre, box, and the faces of each part in it
frame SKETCH|PLANE [of OCC]    a sketch's or plane's origin and axes, and on a sheet its wall and
                               its origin and x on the flat
faces [of OCC]                 every face's name, kind, centre, normal
tabs [of OCC] [t MAX]          thin flat runs (two planar faces facing apart, at most MAX apart):
                               thickness, centre, normal, area, their holes
unfold                         whether each sheet unfolds to one blank, its size, and the
                               warnings (FlatOverlap, FlatTouch, SheetSplit) that would stop it
cutlist                        the weldment's cut list: identical members on one row (section,
                               qty, length, overall, each end's cut angles, copes), then plates
bendsim [tooling T] [vendor V] [sequence S] [sheet NAME] [uts MPA]
                               the sheet bent on a press brake (CLI: --tooling --vendor --sequence):
                               a bend order, punch, die, orientation and backgauge stop per bend,
                               every check through each bend's motion (tool and self clearance,
                               minimum flange, V, angles, radius, stroke, open height, bed,
                               segments, force), each failure's rule, value, limit, part anchor,
                               tool and place; infeasible: each bend's blocking checks; fixes
dfm                            each sheet against its vendor or shop: every violation with its
                               rule, measured value, limit and location (Vendor profiles)
campath [NAME] [at T] [step S] a camera path's keys and its camera at T, or every S seconds (1)
                               and at each key: yaw, pitch, roll, field (deg), distance and
                               target (mm, null where the app frames it), the turntable's spin;
                               schema forgecad.campath/1; NoSuchPath, NotBuilt
ik LINK to X Y Z [rpy R P Y] [tool X Y Z] [from J V]..
                               a robot's (a part, assembly or URDF setup, as its URDF) joint
                               values that put LINK's tool point at the target, mm and degrees,
                               within the joints' limits: reachable, each joint's value, the
                               errors, the Jacobian's singular values and manipulability, the
                               joints at a limit; or why not (OutOfReach, JointLimits, Singular
                               with the aligned joints, NoConvergence) with the nearest found;
                               schema forgecad.ik/1; NoChain (no such link, a planar joint on
                               the way). Over MCP, also the `ik` tool with typed arguments
                               (`file`, `link`, `target` [x, y, z], `rpy`, `tool`, `from`
                               {joint: value}) and the same reply
```

`bendsim`: T is a standard tooling set (`std-eu`, `std-us`) or a `.json` tooling file; V a vendor
file whose `tooling` names one; S the bends in order by flange name or number (left out, searched).
Schema `forgecad.bendsim/1`, the tooling file's fields and every rule: docs/bendsim.md. Errors:
`NoSheet`, `NoSuchTooling`, `NoSuchBend`, `BadSequence`, `HemNotSimulated` (hems are not
simulated), `NotBuilt` (with the build's own error as `cause`).

Names are stable: a face's anchor text where the part's anchors name it, else its handle
(`@f..`); a hole its wall's anchor text (`#k` where that names several), else `hole[k]`; in an
assembly `OCC/NAME`. A name that resolves to nothing is a typed error (`NoSuchFace`,
`NoSuchOccurrence`, `NotAFace`, `NotAPlane`, `NotAHole`).

## CLI

```
fg run FILE [--json] [--render OUT.png] [--view iso|front|top|right|back|left|bottom] [--px N]
           [--dxf OUT.dxf] [--step OUT.step] [--config ROW]
fg check FILE [--json] [--config ROW]
fg edit FILE 'OP' [--json]
fg handles FILE
fg serve                    JSON lines {"cmd":"run","file":F}: stages kept, so a rerun builds
                            only from the first feature that changed
fg reference
fg query FILE QUERY.. [--json]
forgecad vendor list | show ID | export ID [-o F] | import F | new ID [--from ID] [--name N] |
                check F [--json]      sheet-metal vendor profiles (Vendor profiles)
```

## Machining

A `machining` first statement selects the CAM language: `part(..)`, `machine(..)`, `tool(..)`,
`setup(..)`, the ops (facing, clear, contour, pocket, drill, the 3D finishes ..) and
`program(..)`; a `lathe_setup` makes it a turning document (`turn_face`, `turn_rough` ..,
`lathe_program(..)`). Every op is posted, the text read back, and the path the text means is
certified. Full reference: docs/cam.md, docs/cam-turning.md.

```
p = program(op1, post: "fanuc", number: 1000, units: "inch")   # lengths in inches, feeds in/min
p = lathe_program(op1, post: "fanuc-lathe", units: "inch")     # feeds in/rev, surface speed ft/min
```
`units:` is `"mm"` (the default) or `"inch"`: the dialect's cited inch code (G20) and its inch
decimals; a dialect with no cited inch code refuses it, with the fix. Read back to mm exactly and
certified as the mm program; an inch step coarser than the setup's `tol:` is a warning.

A contour takes `comp: "wear"` (or `"inverse_wear"`) with `wear: W` (default 0.1): G41/G42 around
each loop, the tool centre's path posted, certified again with every body grown by the wear;
it needs a lead line longer than the wear and a post that cites compensation (fanuc, linuxcnc).

A setup takes `up: "-y"` (the part's axis that points up the spindle) and `spin: 90` (quarter
turns about it) to machine a side: the part rotated exactly and checked as any setup; after
`from:` the stock is carried, as its box alone after a side turn.

On a machine with rotary axes (a trunnion, a 4th axis) `up:` indexes the setup (3+2): an axis
word, a direction `(0.5, 0, 0.866)` or a hole's axis `f.bore`, solved to the rotaries (the
setup's `rotary`: "B 30° · C 0°", its alternatives, its computed work offset `at`); `rotary:
(-30, -180)` picks another solution. Stock and fixture are given as they sit on the table; the
part is tilted in floating point, its faces' mu grown by the rotation's eps. Every setup of the
program is indexed (`up: "+z"` for the top), each in its own `wcs:`:
```
top  = setup(f, machine: m, up: "+z", stock: box(margin: (2, 2, 1), below: 20), origin: "top-corner", fixture: vise(..))
side = setup(f, machine: m, up: f.bore, stock: box(margin: (2, 2, 1), below: 20), wcs: 1, fixture: vise(..))
prog = program([top, side], post: "linuxcnc", number: 1)
```
Posted on `linuxcnc` (`G0 B30 C0` after a retract) or `sinumerik-840d` (TRAORI and AROT frames,
`program(.., coolant: "off")`); fanuc's G68.2, haas's G254, siemens's CYCLE800 and heidenhain's
PLANE SPATIAL are refused, named (no source read). A direction on a 3-axis machine, a normal out
of the rotaries' travel or reach, and `spin:` or `at:` on an indexed setup are refused, said why.

A `lathe_setup(f, chuck: .., from: op1)` is a second operation: the parted-off piece turned end
for end, gripped on a diameter the first turned, its stock what the first left (certified
against it).

On a lathe with live tools (its record has C on the spindle and a driven turret; a flat also
needs Y), `part("pin.fg", turned: "body")` turns the part as it stood after `body`, and live ops
make the rest with the spindle held at C, each checked on the finished part turned to C:
```
dr = live_tool("drill-6.6", t: 6)
xh = cross_hole(op1, tool: dr, z: -30, c: 0, to: 2, peck: 3, rpm: 1500, feed: 120)
fh = face_hole(op1, tool: dr, r: 5, c: -90, to: -8, rpm: 1800, feed: 100)
fl = cross_flat(op1, tool: em, c: 0, x: 8, from: -35, to: -25, rpm: 4000, feed: 400)
```
Posted on `linuxcnc-lathe` (its cited live words); `fanuc-lathe` and `haas-lathe` refuse them
(no source for their codes). A hole across the round is refused for now (the checker takes the
trimmed round whole), said so; drill from a flat.

A contour takes `chain: chain(PART, "EDGES")` to follow the part's own edges in place of the
section's outline: the edges by the part's expression (`edges(of: boss)`, `'` for a quote) or by
their handles (`@e1f2 @e3a4`, picked in the viewport or listed by `forgecad query F edges ..`).
Lines and arcs in one horizontal plane, one closed loop; its height is the contour's default `to:`.
An open, branching or tilted chain is refused, said where.

A part's freeform faces (a loft's walls, blends, pipes, NURBS) are finished as patches: known by
the kernel's guaranteed boxes and its 1-Lipschitz implicit, each move certified on them
(examples/machined/loft_core_cam.fg); an undecided move is refused.

Any milling op takes `stop: "message"` (M00 before it) or `optional_stop: "message"` (M01).

Any op takes its own `coolant:` (`"flood"`, `"mist"`, `"through"`, `"off"`), over the program's;
a turning op also its own `feed:` (mm/rev), `vc:` (m/min) and fixed `rpm:`.

`post: "NAME"` that is no built-in post reads the project's own post, `cam/posts/NAME.toml` beside
the document: a built-in's table (`forgecad post show fanuc`) renamed and changed, read as data
only (its keys and placeholders those of the built-ins, at most 64 KiB, no code), posted, read
back and certified as any post; the reply names its file (docs/posts.md).

```
forgecad cam F.fg [--json] [-o F.nc]       post and certify; exit 0 full, 3 partial, 1 refused
forgecad cam F.fg post [PROGRAM] [-o F]    the NC text (refused unless certified)
forgecad cam F.fg sheet -o F.html          the setup sheet
forgecad post list | show NAME            the milling posts; a built-in's table
forgecad post check cam/posts/NAME.toml    a project's own post, checked (docs/posts.md)
forgecad cam F.fg certify [--strict]       release gate (forgecad.certify/1): every op, program and
                                           machine run; exit 0 clean, 3 in part, 1 a violation
```

## Schematics and symbol libraries

A `schematic` or `symbol_library` first statement selects the electronics language. Both use
ordinary named .fg calls. `forgecad build FILE.fg --json` reports the model, roles and ERC.
`forgecad check` also fails on electrical errors. `forgecad schematic FILE.fg pin main/u.vdd`
returns the instantiated terminal, numbered pin, typed needs and offerings, compatible
candidates and confirmed bindings. `tree main/u.vdd` traverses functional stages, bindings
and wires and marks revisits. See docs/schematic.md and examples/electronics/controller.fg.

## PCB

Start a rigid board with the single word `pcb`. Declare one `edge(points: [...])` for the outer polygon. The closing segment is implicit. Declare named `copper(weight_oz_ft2: 1, thickness: 0.035mm)` and `dielectric(material: "FR-4 core", thickness: 1.53mm)` layers and order them top to bottom with `stackup(layers: [top, core, bottom])`. Foil weight is nominal ounces per square foot. The specified finished copper thickness contributes to the stack height. Dimensions accept shared length parameters, mm and inches on a 1 nm grid. Coordinates and individual dimensions are bounded to ±500 mm.

Use `net(name: "GND")` for a board-local net. To bind a net to the current electrical partition, declare `source = schematic(file: "controller.fg")` then `rail = net(terminal: "main/u.vdd")`. A track references the board net and a copper layer. It has a positive width and a polyline of round-ended segments. A circular `through_via(net: rail, at: (12, 11), diameter: 0.6mm, drill: 0.3mm)` spans the stack, with uniform lands on every copper layer.

Inspect the physical board with `forgecad pcb FILE.fg summary|stackup|placements|pads|routing|connectivity|ratsnest|drc`. Use `artwork top mask`, `artwork bottom paste`, `artwork top silk`, or `artwork copper LAYER` for the actual layer primitives. The `handoff [VARIANT]` query reads the linked schematic's components, pad mappings, differential pairs and confirmed supply/return relationships. `build`, `check`, `query`, and checked `edit` accept board and footprint-library files.

Query `layers` for stable role IDs and display names, then `artwork LAYER_ID` for geometry in board coordinates. Examples include `copper.top`, `bottom.fab`, `top.courtyard`, `margin`, `drill_guide`, `plated_drill` and `airwires`. A board adds project documentation with `targets = user_layer(name: "Probe targets", plot: true)`. Omit `plot` for an editor-only layer. Use `layer_line(layer: "user.targets", points: [...], width: 0.15mm)`, `layer_region(layer: ..., points: [...])`, `layer_dot(layer: ..., at: ..., diameter: ...)`, or `layer_text(layer: ..., at: ..., value: ..., height: ..., width: ..., angle: ...)`. In a package's `artwork: [...]`, use a paired role such as `"fab"`, `"assembly"` or `"adhesive"`. The placement supplies the face and transform. Reference text supports `{ref}`. A board-level paired role includes its face, e.g. `"bottom.adhesive"`.

Declare surface materials with `surface_finish(side: "top", kind: "mask", material: "LPI", color: "green", thickness: 0.02mm)`. The `finishes` query is independent of the mask-opening plot. A dielectric accepts `kind: "core"|"prepreg"` and optional `dk`, `df` and `frequency_mhz`. A copper layer may specify `kind: "signal"|"plane"|"mixed"`. A `keepout` accepts a layer reference or `layer: "all"`. Optional `restrict: ["via","track","smd","pth","region","pour"]` selects object types.

`process(vendor: "oshpark", service: "two-layer")` resolves a named service in the vendor registry. A board may tighten any minimum. `forgecad vendor show oshpark` lists services, units and sources. Service minima apply to the current copper stack and DRC. A local process can also declare `min_slot` and `inner_drill_clearance`. [PCB service definitions and layer roles](../../../research/electronics/pcb-layout-rules.md#layer-audit-and-editor-contract)

A `footprint_library` holds named `footprint(pads: [...])` declarations, shared dimensions and nested `library(file: "...")` imports. A board places a qualified package with `place(footprint: packages.passives.chip, occurrence: "main/c", at: (12,8), side: "top")`. Local boards can bind pad numbers with `bindings: [bind(pad: "1", net: rail)]`. Each placed electrical pad requires a matching binding. Bottom placement mirrors footprint X before counterclockwise rotation in the board's top-view coordinates. Footprint courtyards, reference legend, and stencil windows follow that transform. A package legend can use `{ref}` in a `silk_text` value.

Pads use `smd` or `pth` with a quoted number, position and size. Shapes are rectangle (`"rect"`), circle (`"round"`), and obround (`"oval"`). PTHs accept a `drill` diameter and optional overall `slot_length` along the pad's long axis. A pad's `mask` and `paste` values are signed per-edge margins in length units. Zero matches the land and `false` omits an aperture. SMDs default to both openings on the mounted side. PTHs default to mask openings on both sides and no paste. Vias default to tented on both faces. A `mask_top` or `mask_bottom` margin opens that face. A package's `paste_windows` accepts a list of local polygons for divided thermal-pad apertures. Disable the pad's default paste when using window panes. Board-level `mask_opening` and `paste_opening` accept a side and polygon.

A `cutout(points: [...])` defines an internal board edge. A nonplated mounting hole uses `npth(at: ..., drill: ...)`. Adding `to` makes a routed slot. Board edges, tracks and polygon paths can include `arc(via: (x,y), to: (x,y))` after a start point. The compiled 1 µm chord-sag approximation is shared by DRC and fabrication. Board legend uses `silk_text` or `silk_line` on either face.

Use `copper_region` for an authored polygon, `keepout` for copper exclusion, or `zone(layer: plane, net: ground, points: [...], clearance: 0.25mm)` for an automatically filled plane. Higher integer `priority` reserves its boundary first. Equal priorities use source identifier order. Pours connect solidly by default. Supplying both `thermal_gap` and `spoke_width` requests four board-axis spokes on same-net PTH pads. Fill recompiles from source and can split into electrically independent islands. `net_class(nets: [...], min_width: ..., min_spacing: ...)` adds stricter limits. The optional board `process` supports width, spacing, drill and annular ring minima plus `min_edge`, `hole_clearance`, `min_mask_web` and `silk_clearance`. `drc` reports its checked rule families and witnesses.

`forgecad export FILE.fg pcb-fab [VARIANT] -o board.zip` writes Gerber X2 images, plated and nonplated metric drill files, component positions and a review manifest. A linked schematic supplies the BOM and fitted variant. Assembly variant selection affects the BOM and placement list. Copper, drilled holes, mask and stencil artwork belong to the board revision. Dimensions in assembly CSV are mm. The archive can represent a work in progress. The export reply reports DRC findings and unplaced schematic components, and `review.json` lists them. See `examples/electronics/fabrication-controller.fg` for a complete four-layer fixture.
