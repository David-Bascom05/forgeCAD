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

## The server's web console (P4)

1200×800 at 2×, light, quantized to 128 colours. Taken by the console's browser test
(`interface/forge-server/console/tests/console.cjs`) against the release forge-server on a
throwaway folder (the token and reset code shown are from that run and are gone with it).

- `console-signin.png`: sign in (name and password; a passkey button when the server has its `--origin`).
- `console-me.png`: my account: site role, change password, sessions and device tokens, passkeys.
- `console-accounts.png`: accounts (owners and admins): bo added, cy added with a one-time reset code, then disabled.
- `console-teams.png`: the team buyers with bo in it.
- `console-sharing.png`: the folder tree with `purchased/` marked restricted; its grants, and bo's editor grant at acme cut by the restriction.
- `console-permissions.png`: who can see `acme/purchased/bolt.fg`: bo is a viewer through buyers; the editor grant at acme is cut.
- `console-audit.png`: the audit log, newest first, with the hash chain verified.
- `console-release-key.png`: the allowed-signers line and how to check a tag with it.
- `console-member.png`: bo (a member) sees only My account, Permissions and Release key.

## The desktop app's phase-2 UI (P4)

1280×800 at 2×, dark, quantized to 128 colours. Taken headless by the app's own GUI tests
against a real forge-server (`FORGE_SHOTS=DIR cargo test --test collab_ui --test restricted_ui
--test signin_ui` in interface/forge-render). P4-CHECKLIST.md maps each to its feature.

- `app-presence.png`: the strip over the view's bottom-left: Synced, bo's bubble, Release…;
  bo's bubble on the `boss` row (bo has it open).
- `app-offline.png`: the connection cut: "Offline: 1 edit waiting to send", no bubbles.
- `app-refused.png`: back online, the edit bo's change made impossible: Not shared (1), its
  window with what (Set boss.d = 10) and why (boss has no parameter d.), Dismiss / Dismiss all / Close.
- `app-release.png`: Release this part: what the server does, the reason, Release / Cancel.
- `app-released.png`: after the release (the status line names the revision and who).
- `app-restricted.png`: an assembly with a part shared as geometry only: built in full, its
  row with a lock and "Finger · geometry only"; on hover: "Restricted at acme/purchased/: you can see its shape, place it and mate to it, but not open or edit its text".
- `app-signin.png`: Sign in to acme, after a wrong password (the server's words in red, as a sentence).
