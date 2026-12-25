# Handoff: VERIFY-NATIVE

VERIFY-NATIVE was a verifier only: it ran `tools/preverify/stage.py native <sha>` (branch tools/preverify, last used at 127b82f7) in a `~/verify` worktree and reported to TRAIN-CONDUCTOR. It wrote no code, opened no branches or PRs, and pushed nothing. Its container is gone, so there is nothing unpushed.
Where it stopped: train 12 at 057b73346c11 got native exit 1 from the 2 s time budget alone (81 tests over it, none FAILED); main 5767cdb45525 had 79 over it, also with no failures. Next: re-run with `python3 tools/preverify/stage.py native <sha>` from a tools/preverify worktree. Trap: main itself exits 1 on the time budget, so judge only FAILED tests and over-budget tests main doesn't also have.
