# #111 (rendering) and the speed gate: the electronics `open` lines

## Outcome on main 3c2a1bcb (train 7): green, every line

After train 7 landed (main 3c2a1bcb), the DRC fix below was on both sides, and two bench lines
were then over the band: bracket app +0.0328% and bracket edit +0.0349%. That was about 3.2k Ir
per build, all of it `memcpy`. The rise was not new work: `Eval::push_feature` copied each kernel
`Feature` into its own frame before handing it to `Builder::push` by value, 20 copies of a large
enum for bracket. Main's compile had avoided that copy, but with #111's code in the crate LLVM no
longer did.

The fix removes the copy whatever LLVM decides:
- `push_feature` now moves the feature into the builder's list first, then checks it there
  (`sheet::guard`, then the history id), and takes it out again if it is refused. The checks and
  their order are the same.
- A new `Builder::build_last` then builds it in place, so the feature is moved once, straight
  into the `Vec`.
- `Builder::push` is kept for other callers.

Full exact gate (GATE_JOBS=4), main 3c2a1bcb against #111, judged by `band.py`
(`rendering-speed/band.txt`):
- **band.py passes on every line.** The strict total is +0.0005%. The worst strict line is
  fan-schematic open at +0.0227%, which #111 does not touch.
- Bracket app is +0.0011%, bracket edit +0.0022%, clamp app +0.0040% and clamp edit +0.0041%.
- **bits: identical.**

Tried first, and reverted because they made no difference or made it worse:
- one `Option<Box<..>>` for all of #111's presentation fields in `Eval` and `Run`: bracket app
  +4,046;
- `#[inline]` on `Builder::push`: +3,586.

## Earlier, on main a652fa24: the full exact gate was green

On #111 at 8e8d363c (train 5's tree plus a fix in `pcb::spacing::inspect`), the full exact
callgrind gate (`tools/speed/gate.sh`, GATE_JOBS=4) was run on main a652fa24 and on #111 on the
same machine, then judged by `tools/speed/band.py`:

- **band.py passes on every line.** The strict total is −0.7388% (23,533,423,271 against
  23,708,583,955). The worst strict line is heatsink edit at +0.0158%. Output:
  `rendering-speed/band.txt`.
- **bits: identical.**
- The open lines:

| line | main | #111 | change |
|---|---|---|---|
| fan-board open | 2,935,819,066 | 2,762,198,682 | −5.91% |
| density open | 653,960,995 | 652,504,059 | −0.22% |
| fan-schematic open | 124,705,881 | 124,669,229 | −0.03% |

### The fix: real work taken out of the DRC's pair sweep

`pcb::spacing::inspect` checks every candidate pair of copper items on a layer.
- **Ids.** For each pair it compared the two ids as text. For a same-net pair it then looked
  both ids up again in a `BTreeMap<&str, usize>`.
  - Now each item's union-find index is kept from the `ids.entry(..)` call the first loop
    already makes. One id has one index, so equal indices are equal ids.
- **Class spacing.** For a pair of different nets it called `Board::class_spacing` twice, and
  that walks every net class and searches its net set.
  - Now an item's class spacing is worked out the first time such a pair needs it, then kept.

The same pairs are visited in the same order with the same results. The `pcb`, `pcb_fabrication`,
`pcb_floorplan`, `electronics_libraries` and `electronics_digest` tests pass, and the bits are
identical. This is not a shuffle of code between modules: fewer instructions run.

## Before the fix: the rise was codegen only

Train 5 put #111 on main a652fa24. The exact callgrind gate then measured two of the electronics
`open` lines (#127) over the 0.03% band. Nothing else was over.

| line | main | #111 | rise |
|---|---|---|---|
| fan-board open (fan-controller.fg) | 2,935,819,066 | 2,939,605,832 | +0.129% |
| density open (compact-density.fg) | 653,960,995 | 654,536,085 | +0.088% |
| fan-schematic open (controller.fg) | 124,705,881 | 124,690,142 | −0.013% |

The counts above are my own, from `opencount.sh`. It builds `benchparts` from the gate's fixed
source path, `/tmp/forge-gate-src`, for x86-64-v2, and counts each line with the gate's exact
settings: `env -i`, `fixedrandom.so`, `taskset -c 0`, `setarch -R`, `--fair-sched=yes`, and
`--toggle-collect=benchparts::main`. They match the merge manager's counts to within the few
thousand instructions a different gate directory moves.

#111's tree here is train 5's: main, #111, and the train's two fixes (the document's lights boxed
in `Eval` and `Run`; look textures in the web build). The bracket and clamp lines are in band
with the lights boxed.

## The rule this round

The owner's rule, from the master, is the one #126 used. A rise that is codegen, layout,
allocator or libc only is accepted and recorded, if it is proven per line. New work on the path
is clawed back.

## The rise is codegen only

`cgcheck.py` compares main's and #111's profiles of each line by calls. Its output is
`evidence.txt`. On both lines:

- **Allocation is the same.** `malloc`, `_int_free`, `__rust_alloc`, `__rust_dealloc` and
  `__rust_realloc` are each called exactly as often as on main.
- **The DRC does the same work.** `pcb::spacing::inspect` calls the same callees the same number
  of times on both sides: `Shape::near` 202,928 times, `memcmp` 4,670,582 times,
  `BTreeMap::insert`, the sorts, `Board::copper`, and the rest.
  - Only its own body costs more: fan-board 243,895,923 → 247,829,005 Ir (+3.93M, the whole
    line's rise), and density +637k.
  - #111 does not change `pcb::spacing`, or any file under `pcb/` or `schematic/`.
- **Every other difference in call counts is inlining or a rename.** The work stays the same:
  - `Call::req` is inlined on main into `reader_layout::package` and `graphic`, and called on
    #111. What it calls, `BTreeMap::<&str, &Expr>::remove`, is called 53,038 times on both sides
    (37,329 for density).
  - `BTreeMap::<String, String>::get` is half inlined into `reader_layout::place` on main. Its
    calls from `place` double on #111 (597 → 1,194). Its own `memcmp` calls rise by exactly what
    `place`'s fall (+1,820 / −1,820), and total `memcmp` is equal.
  - `place`'s `BTreeMap::Values` loop is outlined on #111: 183 calls, with the same `Iter::next`
    and `bcmp` calls beneath it.
  - The hasher: `DefaultHasher::write` and `SipHasher13::write` are one function under two
    names. Their sum is the same (16,477 calls for fan-board, 5,206 for density).
    `Shape::hash` is outlined on #111 (432 calls) and inlined into `Board::fill` on main.
  - Renames:
    - `schematic::drawing::checks::readability` with `visit_rows` inlined into it, against
      `visit_rows::<readability::{closure}>` on main: the same callees and counts.
    - `try_process` against `from_iter_in_place`: 243 calls each.
    - `insertion_sort_shift_left`: 23 calls each.
  - Small leftovers of the same kind:
    - `memcpy` +8: moves in `schematic::reader::read_nested` and two `try_map`s in
      `standard_library::properties::types`, compiled as calls.
    - `bcmp` +4: in `str::Lines::next`, outlined from `electronics::header`.
    - One call each to `try_map`, `AttributeUnit::to_vec` and `NotRun` iterators, outlined from
      functions that run once.

Why: release builds use 16 codegen units per crate. #111 adds three modules to forge-lang
(`campath`, `lights` and `look`, about 2.2k lines). LLVM partitions the crate's items into units
differently, so other items share a unit with different neighbours and are inlined and laid out
differently. `inspect` is the largest function on these paths, so its body compiles a little
longer. #126 found the same of `hole::profile_points` and `Eval::lookup`. Forcing the old
inlining back made other lines worse there, so I didn't try it here.

## Kernel and bits

#111 changes nothing in `kernel/`. No part's geometry moves, so `bits.txt` is unaffected.

## Reproducing

```
research/gaps/rendering-speed/opencount.sh <main checkout> main /tmp/x/main
research/gaps/rendering-speed/opencount.sh <#111 checkout> b /tmp/x/b
research/gaps/rendering-speed/cgcheck.py /tmp/x fan-board density
```

`opencount.sh` counts the three `open` lines. With its third argument it keeps each line's
callgrind profile as `OUT.LINE.cg`.
