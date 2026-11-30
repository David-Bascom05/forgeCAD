# Hosted phase 1: what is on main, what is only on a branch

Reconciled 2026-11-30 against `origin/main` 51b35d07. Main took the hosted work as one squash
(Train 12, 445801dc), so this compares **content**: every non-merge commit of each branch was
matched by subject against main's log (Train 12's squash message lists them), and every file the
branch changed was compared with main's copy. Main's hosted crates are a superset of every
`hosted/*` branch: where a file differs, main has later commits on top (the Train 12 review
fix-ups: "Commit hosted dialog edits atomically…", "Pair hosted build reports…", "Keep native
editor socket writes and handshakes cancellable", and others).

| Branch | Tip | Commits past its merge base | On main (content) | Only on the branch |
|---|---|---|---|---|
| `hosted/server` | 06e1f281 merge | 8 | all 8 (forge-sync, forge-ws, forge-server, forge-remote; security fixes; re-review A–H; loopback/dev marking; e2e latency rounds) | nothing |
| `hosted/server-hardening` | 38663ef7 | 26 | 25: N1–N9; HOSTED-DESIGN's review H1–H3, M1–M3, L1–L5; clients review M2, H2a, H2b (PROTOCOL 2); M4 (hosted undo waits for its Ack); faults.rs, load.rs, diskfull.rs; release_sketches; 1 MiB log cap; real-base rebase (5df9cf74) | 38663ef7: HOSTED-BUILD.md's last update (branch heads, `--sync` hardening, disk-full and ipow done). Docs only; superseded by this file and the new handoff |
| `hosted/client-native` | 1bc1e103 + merges | 35 | all: sync_link, `fg::Session`, clients review H1–H3, M1, M3, M6, server-folder refusal, the kept-client fixes (re-review #3, #5), sync notes in the user's words, the 5 s status note | nothing |
| `hosted/client-web` | afc58f54 + merges | 41 | all: websync, `?sync=`, the page's CSP for `--sync`, strict origin parse (wss:// unless loopback), served.cjs browser test, the UX shots | nothing. The **web lows were never done** on any branch (see below) |
| `hosted/lean-rebase` | 1f6bb565 | 8 | none | research/hosted/ (DESIGN.md, MEASUREMENTS.md, PRIOR-ART.md, bench/, data/, proto/, lean/Rebase.lean, lean/Merge.lean). A subset of `design/hosted` |
| `ci/determinism` | d6083ef8 | 1 | the workflow and verify/forge-det (forge-det + compare.py, CAM documents report-only) came in an earlier train | d6083ef8: the forge-math `ipow` test under wasm32-wasip1 (5 lines of determinism.yml) |
| `design/hosted` | 01ff41af | 21 | none | all of research/hosted/ (DESIGN.md §0–§17 incl. §4.2's group rules, MEASUREMENTS, PRIOR-ART*, USERS-ORGS-AUTH.md, reviews/ incl. m5-groups.md, bench/, data/, proto/, lean/) and research/handoff/HOSTED-DESIGN.md |

## Not on any pushed branch

- **M5 (apply_all as one atomic group), in full.** HOSTED-DESIGN reviewed `hosted/m5-groups`
  f0eb1579 / 4cf2da68 and `hosted/m5-clients` f3b60093 (`reviews/m5-groups.md`); those branches
  were never pushed (the objects are not on origin). Main has a narrower version from a Train 12
  fix-up ("Commit hosted dialog edits atomically…"): `Edit::Batch`, one op id and one log record
  per apply_all, checked once on its result, and the review's H1 (no edit before the first
  Welcome: `Client::local_on` refuses while joining) and M4 (an undo's own inverse is not pushed).
  Still open from the review and DESIGN §4.2:
  - a group is **refused whenever another author edited since its base** (`rebase_edit`), where
    §4.2 rebases each op through the others' ops;
  - the 256-op and 512 KiB caps are not checked (an empty group is; the client checks nothing,
    so an oversize group stops sync and is resent for ever: review M2);
  - a `.pending` with one bad entry drops every kept op on restore (review M2);
  - the inverse is computed outside the validation budget, on the actor thread (review M1);
  - an op or group with no inverse is skipped by undo, which then takes back an older edit
    (review M3; §4.2: an undo **barrier** the user is told about).
- **The web lows.** A stopped link keeps its socket and can still be re-armed by a pending timer
  until the server closes it; the page reuses the tab's stored token for a different `?sync=`
  address (`web/app.js`: the token is not scoped to its address).
- **The P3 pause wording** (UX-LEAD): still the older text in `sync_link.rs`.
- **The multi-hour soak**: the longest run was 50 min (DESIGN §17.7).
- **Cross-platform bit identity over hosted's own hashes**: forge-det hashes bodies and meshes,
  not `forge_sync::body_hash` / `text_hash`, which are what clients report.

## What this branch (`claude/repo-review-mbdrlj-hosted`) lands

1. research/hosted/ and research/handoff/HOSTED-DESIGN.md from `design/hosted` (it contains
   `hosted/lean-rebase`), and `ci/determinism`'s ipow step.
2. M5, the web lows, the P3 wording, forge-det over hosted's hashes, a nightly soak job, the
   end-to-end check, and research/hosted/PHASE2-QUESTIONS.md.

The Lean model (`lean/Rebase.lean`, `lean/Merge.lean`) checks on the ForgeLang core model
(research/forge-lang/lean, v4.36.0-rc2): `lake build ForgeLang.RenameDefs ForgeLang.Ren
ForgeLang.Edits`, then `lake env lean` on each file, with no errors, no `sorry`, no `axiom`, no
`native_decide`. lean.yml now runs that check on every pull request.
