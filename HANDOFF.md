# CAM-TURN handoff

Worker: CAM-TURN (CAM phase 5, turning: COORDINATOR.md §4.7). Everything I built is on main
(checked against main d2808168: every feature below is in main's code). Nothing is unpushed.

## What was done

- kernel/forge-turn: half-profile of a part of revolution, ISO inserts/holders/bars (C D V T S W R;
  right and left hand), the certified 2D clearance checker (Turn.lean: 17 theorems, standard
  axioms), ops (face, rough, rough_up, finish, finish_up, finish_skip, bore_rough, groove,
  id_groove, thread, id_thread, part_off, drill), in-process stock (exact booleans as the oracle,
  columns on the normal path), G1–G6 certify, posts (fanuc/haas/linuxcnc lathe) with round trip.
- Machine from forge-machine (`machine::from_def`, any kind that `turns()`; unknown values are not
  checked and the G5 line names them). `Setup.fixtures` (tailstock, steady rest) checked as G2.
- interface/forge-turn-lang: the `.fg` turning document, `run_with_library`, TurnCam view accessors
  (`parts/setups/paths`), `lathe_tool(holder:, insert:)`, `(blade:, insert:, block:)`, `(drill:)`
  from forge-tooling records; an unnamed op is an error.
- Examples: examples/machined/{shaft,nut,collar,hub}_turn.fg, all certify in full
  (hub: 14 ops, 1811 checks). Notes: research/cam/turning.md, docs/cam-turning.md.

## Branches (all superseded: their content landed through the merge trains)

claude/cam-turn, -2, -3, -4, -4b, -5, -5b, -hub, -tools, -glyph. Heads differ from main because the
conductor merged them in trains; safe to delete. claude/cam-turn-tools (da31dd5a) also carries
tools/builder; its content is on main too. No open PRs of mine.

## Where I stopped / next steps

Nothing in flight. Open items, in order:
1. COVERAGE.md (research/forge-lang/lean): add Turn.lean citations to the `turn` row.
2. The column stock (stair.rs) is a height per ρ: it cannot hold room cut under an overhang, so
   moves there are made feeds (sound, conservative). Intervals per column would lift that.
3. G4 leftover: reach vs undercut not told apart; the hub lists several "uncut" regions (by design).
4. Holder/bar heads beyond the maker data are generic supersets (T.model): replace with maker
   dimensions as CAM-HAAS adds records (holder `f`, head size).

## Traps

- G1 for cutters is checked against P ⊖ B_tol with need = leave (same placements as
  dist ≥ leave − tol; a touching tool is then provable). Do not revert to need = leave − tol.
- Every insert core must be convex and keep the nose as vertex 0 (`inner_point` uses core[0]).
- The pinned digests in kernel/forge-turn/tests/bits.rs change whenever proven margins change;
  re-pin only after checking native = wasm32.
- Speed gate: since 0de84ac1, measure main and branch with the same gate.sh; never mix baselines.

## Commands

    cargo test -p forge-turn -p forge-turn-lang
    CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0 cargo test -p forge-turn --target wasm32-wasip1
    cargo clippy -p forge-turn -p forge-turn-lang --all-targets
    cargo run --release -p forge-cli -- cam examples/machined/hub_turn.fg --json        # normal path
    cargo run --release -p forge-cli -- cam examples/machined/hub_turn.fg check --json  # exact + G4
    (cd verify/forge-cam && lake build && lake env lean Axioms.lean)
