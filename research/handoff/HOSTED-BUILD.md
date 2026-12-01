# HOSTED-BUILD handoff

The state of the hosted build (research/hosted/DESIGN.md). Updated 2026-11-30 by the hosted lead
(session_01Q19LzvxrMuTgULMb8VHw7i) at the end of phase 1.

## Where things are

- **Code:** all of it is on main. Train 12 took every `hosted/*` branch's code; the rest landed
  from `claude/repo-review-mbdrlj-hosted`. The old `hosted/*`, `ci/determinism` and
  `design/hosted` branches are fully contained: research/hosted/STATUS.md has the reconciliation.
- **Design:** research/hosted/DESIGN.md (§4.2 has the protocol rules, §17 phase 2),
  USERS-ORGS-AUTH.md, reviews/, and the Lean model in lean/ (checked on every PR by lean.yml).
- **Phase 2:** research/hosted/PHASE2-QUESTIONS.md lists the decisions the owner has to make
  first. **Do not start phase 2 until the owner has decided them.**

## Protocol (PROTOCOL = 4)

- An op or an apply-all **group** (`Edit::Batch`) has one op id and becomes one log record. Each
  op of a group is rebased through the other clients' ops since the group's base, never through
  the group itself. A name an op of the group introduces belongs to the group from there on. The
  group is checked once, on its result, with its inverse inside the validation budget. It
  commits whole or not at all.
- Caps (`forge_sync::check_edit`): 256 ops and 512 KiB, checked by the app before making the edit
  in a served part, by the client, and by the server. A frame the server won't read gets
  `Closing{retry:false}`.
- **No edit before the first Welcome**, so no op is ever sent with a guessed base. Every Welcome
  resends every pending op with its real base, and the server dedups by (client, op id).
- Undo is the inverse of your own last edit, rebased. An edit with no inverse is a **barrier**
  the user is told about. An undo's own inverse is not itself a step, so there is no
  redo-by-undo.
- Restoring `.pending` drops only an entry that can't be sent, not the whole client.

## App

- LOCAL is unchanged: one `Option` test on the edit path. The speed gate's binaries (forge-model's
  and forge-lang's examples) are built from no hosted crate.
- SERVED, native: a hand edit pauses with UX-LEAD's P3 wording, and the banner's hover shows the
  whole path. Browser: a refused link closes and never retries; the tab's kept token goes only
  to the address it came with.

## Tests

- forge-sync: converge.rs (random interleavings now include groups), groups.rs (the M5 cases),
  rereview_repro.rs, restore_rebase.rs.
- forge-server: close, diskfull, e2e, faults (smoke; `--ignored` soak), load (`--ignored`),
  security (including an unreadable message gets "stop").
- forge-render: tests/served.rs (two app sessions; apply_all is one seq), web/tests/served.cjs
  (two tabs, the web lows), web/tests/hosted_e2e.cjs (two desktops and a tab: concurrent edits,
  a group, a rename race, close and reopen, a server kill and restart, a named version as a git
  tag, a hand edit pausing one desktop).
- Nightly: .github/workflows/hosted-soak.yml (load 60 min, faults 30 min). Determinism:
  forge-det prints forge_sync's run_hash and text_hash on every line, so determinism.yml
  compares hosted's own hashes across platforms.

## Soaks

See research/hosted/STATUS.md, "Soak", for the multi-hour run of 2026-11-30.

## Open (not blocking phase 1)

- Two app instances on one `.pending` are guarded by a lock; a re-auth `Closing` kind waits for
  phase 2's accounts.
- Hand edits are only detected and paused; bringing them in is phase 4.
- Offline editing from a cold open: PHASE2-QUESTIONS Q7.
