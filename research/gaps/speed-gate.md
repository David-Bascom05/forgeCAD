# PR A and the speed gate

The exact callgrind gate (`tools/speed/gate.sh`, through `tools/preverify/run.py --only gate`)
on 1cc39cef against main 51b35d07:

- **bits: identical** (`gate-main-bits.txt` = `gate-branch-bits.txt`): no part's geometry moved;
- **strict total: +0.0063%** (19,995,267,856 against 19,994,009,217), inside the band;
- 12 strict lines over +0.03%, below. The owner's rule this round (from the master): a rise
  that is libc, allocator, layout or codegen only is accepted and recorded; new Rust work is
  clawed back.

## Clawed back (real costs this branch had added)

| What | Cost | Now |
|---|---|---|
| `scale` as two more variants of `pattern::Motion`: every pattern and body move matched four | synthetic `tour` +0.12% | `Scale` apart (`Moving`), `moved()` generic: rigid moves compile as main's; `tour` in band |
| the configurations table inline in `Props` (Props 112 → 240 bytes, `Run` too) | allocator work on every build | boxed |
| `S.region(at:)`'s points as a field of every sketch (`Sk` 584 → 608 bytes): six sketches' allocations moved the heap, reallocations copied | bracket cli +0.45% | the point kept in the region's value (`Ent::at`, room in `Value`); allocation traces equal main's |
| `side()` scanning every profile for cut pieces | a closure per call | only once a region was taken |

## The 12 lines left: codegen only

Shown on the gate's own binaries (both built from the gate's fixed source path), with the
gate's exact settings: `speed-evidence.py`, its output `speed-gate-evidence.txt`. On every
line:

- **malloc, free, realloc and calloc are called exactly as often as on main** (no allocation
  added, none moved: the traces of bracket cli match main's call for call);
- **the same forge functions are called the same number of times**, apart from:
  - functions inlined on one side and called on the other: `Eval::lookup` (inlined into
    `Eval::expr` on main), `hash_one` and `HashMap::<Name, ()>::insert` (inlined on main into the
    split body feature's name sets: conrod's +73k), `Name::hash_slice`, `dual::V::len`,
    `Seg::cmp` inside `Keys::insert`, `drop_glue` (the same callers on both sides);
  - renames with no change of work: `syntax::walk_exprs::expr` is `syntax::walk_expr` (made
    public), `pattern::curve` is `<Motion as Xform>::curve` (the generic `moved()`), LLVM folding
    identical code under another name (`RawVec<ConstraintRec>::grow_one` and
    `RawVec<Con3>::grow_one`);
  - `forge_model::ball_body`, 5 calls: the ball's body made by a function now shared with a
    round sweep corner, the same instructions;
- **upto** (seq +0.045%, nary1 +0.061%): its 536 and 595 callees are called exactly as on main
  (only `ball_body`, 5 calls); the whole rise, +17.3k of +18.2k, is one function this branch did
  not change, `hole::profile_points`'s iterator fold, compiled differently.

Release builds use 16 codegen units: what this branch adds to forge-lang and forge-model moves
other items between units, and LLVM inlines differently there. Forcing the inlining back
(`#[inline(always)]` on `Eval::lookup`) made other lines worse; it is not done.

| line | main | branch | rise |
|---|---|---|---|
| bracket app | 9678120 | 9681859 | +0.0386% |
| bracket edit | 18502202 | 18509321 | +0.0385% |
| clamp app | 11610291 | 11615376 | +0.0438% |
| clamp edit | 22434567 | 22444592 | +0.0447% |
| conrod app | 59139751 | 59182813 | +0.0728% |
| conrod edit | 118154960 | 118241082 | +0.0729% |
| gearbox app | 193418217 | 193480113 | +0.0320% |
| gearbox edit | 382096592 | 382216998 | +0.0315% |
| insert app | 26522635 | 26531378 | +0.0330% |
| insert edit | 47022486 | 47039294 | +0.0357% |
| upto nary1 | 30030341 | 30048552 | +0.0606% |
| upto seq | 40023425 | 40041637 | +0.0455% |

A follow-up that would recover conrod's share outright: the split body feature's
`HashSet<Name>` sets (only `contains` is asked of them) with an identity hasher over `Name`,
which is a hash already; bit-identical, not in this PR.


## PR B (assemblies and drawings), on PR A

Measured against main 9cfeed78. PR A merged with that main counts exactly as PR A did before, so
B's own share is B less A, line by line.

Clawed back first (each a real cost B had added):
- a new public `forge_model::pattern::posed` changed how the kernel's regen code was laid out
  (upto +0.06% to +0.14%): the cut's tool is moved by `forge_ops::direct::move_faces` instead,
  forge-model is as A left it, and upto is back to A's counts exactly;
- `bom`, `explode` and `cut` in the assembly name list scanned on every part's call: they are
  `asm::OWN`, asked only after a miss in an assembly document; a part's `cut` takes the path it took;
- the new assembly fields carried inline in every part's evaluation and run (`Doc`, `AsmOut`):
  boxed (`DocMore`, `AsmMore`).
- the name `step` (it captured a part's bare param name): gone; a step is a tuple.

What is left is codegen only. On the gate's own binaries (A merged with main, and B, both built
from /tmp/forge-gate-src), callgrind at the gate's settings, per line:

- **heatsink app** +19615: allocations identical. Six callees' counts differ, all inlining or
  outlining: Seg::cmp, drop_glue, a HashMap insert, Args::opt +2, `any` +2, `builtin` -2. Of the
  rise, +16732 is the self cost of `forge_lang::build::origin_upto`, a function B does not touch
  (build.rs is unchanged): code inlined into it.
- **hub app** +4002, **quadarm app** +5931, **gearbox app** +40833: the same pattern. Allocations
  are identical; the only count changes are drop_glue, Seg::cmp, the sketch cache's HashMap insert
  inlined, and one or two `Args::opt`/`any`/`only_with` calls.
- Every kernel regen line (`nary1`, `seq`) of the bench parts is unchanged (-9 instructions).

Bits are identical. Strict total +0.0089% (A alone: +0.0063%). Lines over the band, with B less A:

| line | main | A | B | B vs main | B less A |
|---|---|---|---|---|---|
| bracket app | 9678120 | 9681859 | 9682875 | +0.0491% | +1016 |
| bracket edit | 18502202 | 18509321 | 18511388 | +0.0496% | +2067 |
| clamp app | 11610291 | 11615376 | 11616714 | +0.0553% | +1338 |
| clamp edit | 22434567 | 22444592 | 22447330 | +0.0569% | +2738 |
| conrod app | 59139751 | 59182813 | 59185553 | +0.0774% | +2740 |
| conrod edit | 118154960 | 118241082 | 118246557 | +0.0775% | +5475 |
| gearbox app | 193418217 | 193480113 | 193520878 | +0.0531% | +40765 |
| gearbox edit | 382096592 | 382216998 | 382298730 | +0.0529% | +81732 |
| heatsink app | 92085258 | 92102914 | 92122459 | +0.0404% | +19545 |
| heatsink edit | 180243736 | 180278321 | 180317422 | +0.0409% | +39101 |
| hub app | 22863482 | 22868029 | 22871953 | +0.0371% | +3924 |
| hub edit | 42273238 | 42282069 | 42289859 | +0.0393% | +7790 |
| insert app | 26522635 | 26531378 | 26532573 | +0.0375% | +1195 |
| insert edit | 47022486 | 47039294 | 47041710 | +0.0409% | +2416 |
| quadarm app | 41487073 | 41497687 | 41503522 | +0.0396% | +5835 |
| quadarm edit | 81996101 | 82016831 | 82028668 | +0.0397% | +11837 |
| upto nary1 | 30030341 | 30048552 | 30048552 | +0.0606% | +0 |
| upto seq | 40023425 | 40041637 | 40041637 | +0.0455% | +0 |

Re-run at 5a19a90e, after the UI review fixes (chip, sheet text, title-block defaults, web places):
the same lines within 17 instructions each (conrod edit 118246540, worst +0.0775%; strict total
+0.0089%). Those fixes are in the drawing renderer, the dialogs and a drawing's title block, none
of them on the measured build path. Guards, hidden, clippy, native (main-identical slow tests
only), render and wasm are green.
