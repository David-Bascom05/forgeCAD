# FAST-VERIFY handoff

What I did: cut branch-to-main time without weakening checks. Pre-verify (judged against main), three verifier
sessions that each run one stage whole (native, render, wasm), pipelined trains (reparent.sh), and a parallel,
memoized exact speed gate. The full notes are in research/handoff/FAST-VERIFY.md on branch fast-verify/phase1.

## Branches (all pushed, no open PRs of mine)
- tools/preverify @127b82f7: pre-verify and verifier scripts (run.py, stage.py, affected.py, readsmap.py, pvitems.py,
  reparent.sh). Never merged to main by design: sessions check it out as ~/pv.
- fast-verify/phase1 @0210fb5f: research/fast-verify/PHASE1.md, PHASE2.md, research/handoff/FAST-VERIFY.md. Docs only, not merged.
- tools/gate-jobs-4 @7b3a387a: GATE_JOBS, GATE_MEMO and srcsync.py. Landed on main with train 12.
  tools/gate-jobs-3 and tools/gate-src-sync-2 are superseded by it.
- tests/faster-slow @728f42a8: landed with train 10.

## Where I stopped
I was standing by as merge infrastructure. Train 12's gate passed (band.py: strict total -3.68%, worst +0.0006%; the
bit changes on 21 parts were perf/ellipse-foot's, accepted). The final band run on T12's head was not requested
before the switch. The verifiers were idle and steady (render: debug 13 GB, release 9.4 GB, 33 GB free).

## Next step
None owed. If verifiers are restarted, set them up as in the FAST-VERIFY.md handoff, on tools/preverify 127b82f7 or later.

## Traps
- ~/pv is a detached worktree: refresh with
  `git -C ~/pv fetch -q origin tools/preverify && git -C ~/pv checkout -q --detach FETCH_HEAD`, not `git pull`.
- gate.sh by itself flags any increase as REGRESSED. tools/speed/band.py is the rule.
- Keep a GATE_MEMO directory per machine. It is keyed on the binaries, libraries, kernel and CPU, not on source.
- No session may push to preverify/maps (permission was refused). Do not work around that.
- Each forge-render commit leaves ~10 GB of test binaries. stage.py's prune_stale and make_room handle it, so keep the scripts current.

## Commands
- Verifier stage: `python3 ~/pv/tools/preverify/stage.py native|render|wasm <40-hex sha>`
- Parallel gate, from a checkout root:
  `GATE_COUNTER=callgrind GATE_JOBS=$(nproc) GATE_MEMO=~/.cache/gate-memo CARGO_TARGET_DIR=~/.cache/gate-target sh tools/speed/gate.sh`,
  then `python3 tools/speed/band.py main.txt branch.txt`
