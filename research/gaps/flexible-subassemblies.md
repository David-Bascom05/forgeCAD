# Flexible subassemblies (gap 4f): design

Status: built in PR C. It follows the design below, with these changes:

- **The flag** is `Assembly::flexible: Vec<InstanceId>`, not a field of `Component`, so every
  `Component` match and `Instance` literal stays as it was.
- **Inlining** happens in `Plan::new` (`kernel/forge-asm/src/flex.rs`). Inlined ids mix the
  subassembly instance's id with the body's or joint's id. `Plan::flex` keeps each inlined body's
  nested path (so occurrences stay `[door, leaf]`) and each subassembly's carrier, so the
  subassembly keeps a pose of its own.
- **Where each body starts:** the parent is first solved with its flexible subassemblies rigid,
  and each inlined body starts where that rigid solve put it. A subassembly then moves only as far
  as the parent asks. A door placed by a parent joint on it as a whole carries its leaf with it,
  as the rigid one does, instead of the leaf's free hinge leaving it behind. That pre-solve runs
  only when something is flexible.
- **The app** keeps the last solve only when nothing but drives changed. That comparison now
  includes `flexible`.
- **UI:** a subassembly's row in the browser has Make Flexible / Make Rigid on its menu (a
  `SetArg` of `flexible`), and a flexible one says `· flexible` beside its file.
- **Not built:** driving a subassembly's own joint from the parent (`door.hinge.turn`) and listing
  those joints under Drive…. The sub's joints are solved in the parent but keep no name there.
  That is the follow-up.

Tests: `kernel/forge-asm/tests/flexible.rs` (invariance, motion, placement as a whole, nothing
grounded, threads), `interface/forge-lang/tests/flexible_sub.rs`, and
`interface/forge-render/tests/flexible_ui.rs`. Lean: `Extension.flexible_args` and
`flexible_was_refused`.

## Where it is now

A subassembly is solved once, on its own, and placed rigid:

- `kernel/forge-asm/src/model.rs`: `Component::Assembly(DocId)` is "rigid as a whole in v1".
- `plan::sub()` solves each sub with `solve::run`, one thread, and caches the result.
- `level()` places the sub as one body; its occurrences are composed into the parent's in
  `solve.rs`.
- Anchors into a sub (`plan.rs`) resolve against that cached solve.

So a sub's own joints never move when the parent moves something. A hinge in a door
subassembly stays where the door's own file left it, even when the parent drives the hinge's
angle or a parent joint needs the door to fold.

## What changes

1. **Language:** `subassembly("door.fg", flexible: true)`. Nothing else is written; the default
   stays rigid, so every document today means what it meant (the Lean side is one keyword on
   `subassembly`: `Extension.flexible_args`, the same shape as `walls_args`).
2. **Model:** `Component::Assembly(DocId)` gains a flag, `Component::Assembly { doc, flexible }`.
   - A rigid sub is planned as today.
   - A flexible one is not solved apart. `level()` inlines it: its instances become bodies of
     the parent's level, with ids made unique by prefixing the sub instance's id (as occurrence
     paths already are), and its joints and constraints become the parent's, their ends
     rewritten to the inlined bodies.
   - The sub's own ground is not a ground in the parent. Its grounded instance is fastened to
     the sub's placement frame instead, so the sub keeps its pose until something in the parent
     moves it.
3. **Drives:** the sub's joints' values are exposed as `door.hinge.turn` (`AsmVal::JointValue`
   through a sub path). A drive on one (`expect door.hinge.turn = 30deg`, or the app's Drive…)
   sets the inlined joint's value with `Solver::set_drive` on the parent's solver.
4. **Partitions:** the parent's incremental solve (`Live`, the partitions in `solve.rs`) takes
   the inlined joints like its own. A drive in the sub re-solves only its partition, as a
   parent drive does today.
5. **BOM and occurrences:** unchanged. The flattened bodies keep their paths (`door.leaf`), so
   the BOM, the browser and drawings see the same occurrences as before; only their poses can
   now differ from the sub's own solve.
6. **Checks:** interference and fit rules run on the parent's posed bodies as today. The sub's
   own `expect` lines are checked in its own solve (its file's meaning) and not again in the
   parent.

## What it is checked by

- **Invariance:** with `flexible: true` and no drive or parent joint touching the sub, every
  occurrence's pose equals the rigid placement's, within the solver's tolerance. This is a
  `forge-asm` property test over the examples' subassemblies (`tests/invariance.rs` has the
  harness).
- **Motion:** a four-bar as a flexible sub, its crank driven from the parent; the coupler
  follows (the closed-form angle, as `tests/mechanisms.rs` checks the four-bar today).
- **Determinism:** the same document gives the same poses on 1 and N threads
  (`tests/determinism.rs`).
- **App:** the browser marks a flexible sub, and Drive… lists its joints. A headless test drives
  `door.hinge.turn` and sees the leaf's pose change.

## What it costs and the risks

- The solve grows by the sub's bodies and rows. A large sub (68 parts in the rack) made flexible
  re-solves with the parent; this is why it is opt-in.
- Redundancy and conflicts can now span the boundary. The existing minimal-conflict report
  names statements by their documents (`ItemName` with a path), so a conflict between a parent
  mate and a sub joint names both files.
- Anchors into a flexible sub resolve against the inlined bodies, not a cached sub solve. The
  same reference texts work; only where they are differs.
