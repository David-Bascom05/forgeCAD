# HANDOFF: VERIFY-WASM

I was the wasm verifier for merge trains. I ran `python3 ~/pv/tools/preverify/stage.py wasm <sha>`
and replied to TRAIN-CONDUCTOR. I made no code changes, opened no PRs, and have nothing unpushed.

- Verdicts given: main 6cd93533 exit 0 (396 binaries, cold build 926s); train 7 head 8ca1a573
  exit 0 (403 binaries, 940s); train 12 057b7334 exit 0 (445 binaries, 791s). All on rustc
  1.99.1, the version rust-toolchain.toml pins.
- Where I stopped: idle, waiting for the next `verify <sha>`. That container is gone, so `~/pv`
  (scripts, last at tools/preverify 127b82f7) and `~/verify` (warm target dirs) no longer exist.
- Next step for a new verifier: from the repo checkout, run
  `git fetch origin tools/preverify && git worktree add ~/pv FETCH_HEAD`, then
  `git worktree add --detach ~/verify origin/main`, then a cold run on main.
- Traps: `~` is /root, not the repo's directory, so give `git -C` the repo path when looking up
  shas. `~/pv` is detached: refresh it with
  `git -C ~/pv fetch -q origin tools/preverify && git -C ~/pv checkout -q --detach FETCH_HEAD`,
  not `git pull`. `--publish`, which pushes to preverify/maps, was refused by this session's
  permission check because the coordinator's OK came from a peer session; it needs the owner's own
  permission. The wasm stage does not include forge-render's wasm32 clippy; VERIFY-RENDER runs that.
