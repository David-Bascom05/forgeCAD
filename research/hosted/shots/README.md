# Hosted sync: review shots (docs/ux/STANDARD.md §10–§11)

1400×860, dark. Taken on hosted/client-web (native: `forge-app --size 1400x860 --shot`, under
Mesa's lavapipe; web: the app's own frame read back, `?offscreen=1400x860`, Chromium with
SwiftShader).

- `native-sync-paused.png` (re-shot 2026-11-30, main + claude/repo-review-mbdrlj-hosted): a served
  part changed on disk since it last synced. The "Syncing paused" banner in UX-LEAD's P3 wording
  ("bracket.fg changed on disk since it last synced, so your edits stay here and aren't shared.
  To share them, …"), cut short; the whole sentence on the status line.
- `native-sync-paused-hover.png`: the same, the pointer on the banner: the whole reason and the
  part's whole path.
- `e2e-web-rename-refused.png`, `e2e-web-version-note.png`: the browser in the three-client
  end-to-end check (web/tests/hosted_e2e.cjs): its rename lost the race to a desktop's ("Not
  shared: `boss` was renamed by someone else first"; the tree shows the winner's `hub`), and a
  desktop's named version ("Version release-a written").
- `web-sync-paused.png`: the browser has no file on disk to compare, so its pause comes from a
  server refusal (a wrong token): "Not synced: the server refused this part: a valid token is
  needed".
- `native-version-note.png`, `web-version-note.png`: the status line after a collaborator
  writes the version "release-a" ("Version release-a written").

Differences: the two pauses have different causes, as above (the browser keeps no file).
