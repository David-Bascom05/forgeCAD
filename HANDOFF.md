# HOSTED-BUILD handoff

HOSTED-BUILD built the hosted (served) mode of forgeCAD: forge-sync (protocol), forge-ws,
forge-server, forge-remote, and the desktop and browser apps as clients. The design is
research/hosted/DESIGN.md (HOSTED-DESIGN's). The fuller running notes are in
research/handoff/HOSTED-BUILD.md on hosted/m5-groups.

## Landed

server-hardening, client-native and client-web went to main through the trains (T12 record:
client-web 5aa6912b, pre-verify GREEN). The `forgecad web --sync` hardening is in: wss://
unless the host is loopback, plus a strict origin parse. Main has moved on since: PROTOCOL 5,
accounts, sharing. hosted/release-sketches is merged.

## Not landed (pushed, no PR)

| Branch | Head | State |
|---|---|---|
| hosted/m5-groups | 4cf2da68 | M5: an apply-all is one atomic group (then PROTOCOL 3, `ops` everywhere): one log record, the result checked once, its inverse checked inside the budget, client-side limits, an undo barrier for un-invertible groups, no redo on a second Undo, no edit before the first Welcome. Also two fault tests: compaction on a full disk, and a connection dropped mid-frame. HOSTED-DESIGN accepted the review fixes; the last pass was on the fault tests. |
| hosted/m5-clients | 0e33a0b3 | m5-groups + client-web 5aa6912b + the app: apply_all sends one group, a served part takes edits only once the server's text has come (EditError NotShared), plus the forgecad web lingering-close fix (a 403 sent before the body is read was sometimes lost to a TCP reset). Pre-verify GREEN on main 247a2694 with tool 0965d9af. |
| ci/determinism | d6083ef8 | forge-det `--consts`, ipow native + wasm CI steps; check what main already has |
| hosted/server, hosted/sync-core, hosted/web-worker, hosted/lean-rebase | - | superseded or on hold; do not merge as they are |

## Where I stopped

M5 and the two fault tests were done and pre-verified on a main that is now old (247a2694).
I was waiting for HOSTED-DESIGN's WOUND DOWN and for a train slot.

## Next step

Port M5 onto current main. Main's protocol is now 5, so the group change becomes the next
PROTOCOL bump, not 3; the wire, Entry, Ack and Applied carry `ops`, and the store still reads
old single-op records. Bring over:
- forge-sync/tests/groups.rs (14 tests);
- the diskfull compaction test, the mid-frame security test and Config::max_log_bytes;
- the web.rs `linger` fix and its test (a_refusal_before_the_body_is_read_still_arrives).

Then pre-verify with the current tools/preverify and hand the result to the train.

## Traps

- **Disk:** it fills fast. forge-render's own target is about 12 GB, the root workspace's about 15 GB. Pre-verify wants 12 GB free and frees its own build folders.
- **Speed gate:** LOCAL mode must not get slower (the exact callgrind gate). Add no new kernel dependencies, and ask before adding server or network crates.
- **forge-render:** it's outside the workspace (`exclude`); build it from interface/forge-render. Running `cargo fmt` at the root touches unrelated files: format only the files you change.
- **Kept sketches:** forge-lang keeps sketches as Rc cycles. Any thread that runs forge-lang must call `forge_sync::release_sketches()` (or `forge_lang::ReleaseOnDrop`), or memory grows about 38 KB per op.
- **Bases:** an op's base must be the seq of the text it was made on, from every entry point. A guessed base lands edits on the wrong name after a rename.

## Commands

```
cargo test -p forge-sync -p forge-server -p forge-remote --features forge-server/test-hooks
mkdir -p /tmp/tiny && mount -t tmpfs -o size=4m tmpfs /tmp/tiny
FORGE_FULL_DIR=/tmp/tiny cargo test -p forge-server --test diskfull -- --ignored
FORGE_LOAD_SECS=3000 FORGE_LOAD_DOCS=40 FORGE_LOAD_RATE=1 FORGE_LOAD_CHURN=2 \
  cargo test --release -p forge-server --test load -- --ignored --nocapture
cargo test --release -p forge-server --test faults -- --ignored --nocapture
(cd interface/forge-render && cargo test --test served)
python3 tools/preverify/run.py      # from the branch's checkout
```
