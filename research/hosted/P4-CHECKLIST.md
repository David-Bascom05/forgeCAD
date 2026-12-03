# Phase 2, P4: every feature's UI and its GUI test

Phase 2 is done when P4 merges. The owner asked for every feature with its UI, GUI tests and
the UX lead's OK. Each row below names the UI a person uses and the test that drives it. Shots
are in `research/hosted/shots/` and listed in its README.

| feature | UI | GUI test (what it drives) | shots |
|---|---|---|---|
| **Sign in, desktop** (Q1) | The app's "Sign in to *remote*" window takes a name and password (a 12-hour session) or an owner's device token, plus the server's CA if it has its own. It opens when a served part can't open for want of a sign-in, and from "Syncing paused" → **Sign in…** when the server no longer takes the token. The sign-in is kept in the user's `remotes.toml` (0600), never the project's. | `forge-render/tests/signin_ui.rs`: a real server with accounts; a wrong password is said; the right one opens and syncs the part; the file holds the address and session token, never the password | `app-signin.png` |
| **Sign in, browser** (Q1) | The console's sign-in, reset code and passkey button. The app page signs in by the session cookie (`?sync=here`), with no token in the page. | `forge-server/console/tests/console.cjs` (wrong password, sign in, sign out); `forge-render/web/tests/hosted_cookie.cjs` (a signed-in tab syncs with no token; a tab not signed in is told to sign in) | `console-signin.png` |
| **TLS** (Q3) | `wss://` remotes on the desktop, with the server's CA if it has its own. A certificate that isn't trusted is said once: "Can't connect to the server (trying again): …". | `forge-render/tests/wss.rs`: a TLS front as Caddy; syncs with the CA; refused, with the reason, without it | n/a (no new screen) |
| **Accounts** (Q1) | Console **My account**: password change (length and breach errors as the server words them), sessions and device tokens (revoke; mint, for admins), passkeys. Console **Accounts**: add, disable, reset code. | `console.cjs`: short and breached passwords refused; mint a token; add bo and cy, disable cy | `console-me.png`, `console-accounts.png` |
| **Org / team / project / folder admin** (Q2) | Console **Teams** (make, members) and **Sharing** (the folder tree, grants made here and from above, add or revoke a grant to an account or team, restrict a folder: a "restricted" badge). | `console.cjs`: team buyers, bo added; bo editor on `acme`; `acme/purchased` restricted; buyers viewer there | `console-teams.png`, `console-sharing.png` |
| **Effective permissions view** (Q2) | Console **Permissions**: a path (and an account) → the effective role, the reasons, where the restriction is, and the grants it cuts. | `console.cjs`: bo on `acme/purchased/bolt.fg` is a viewer through buyers; the editor grant is listed as cut | `console-permissions.png` |
| **Audit log** (Q2) | Console **Audit log**: newest first, 50 a page, with the hash chain's status. | `console.cjs`: every action taken is listed, signin-failed too; the chain holds | `console-audit.png` |
| **Membership server-side only** (Q2) | A member sees My account, Permissions and Release key only. Typing another screen's address goes back to My account. There are no share links. | `console.cjs`: as bo, no admin screens, no mint form | `console-member.png` |
| **Restricted (hidden) parts** | The assembly is built in full with the server's geometry for a part the user may not read. Its browser row has a lock and "*Type* · geometry only". Opening it is refused: "*finger.fg* is shared with you as geometry only: you can see it, place it and mate to it, but not open or edit it". No source reaches the clone. | `forge-render/tests/restricted_ui.rs`: a real server, a restricted folder; built, mated, zero errors; the lock and the words; open refused | `app-restricted.png` |
| **Presence** (Q8) | The strip over the view's bottom-left has a bubble (initial, colour fixed per name) for each other person, with their name and what they have open on hover. The same bubble sits on that feature's row. There are no cursors, and no bubbles while offline. | `forge-render/tests/collab_ui.rs`: bo opens `boss`; bo's bubble in the strip and on the `boss` row; ana's selection reaches bo; no bubbles offline | `app-presence.png` |
| **Offline, cold open, refusal list** (Q7) | The strip says **Offline: *N* edits waiting to send**. Edits are taken at once. When the server is back, any it refused are listed under **Not shared (*N*)**, each with what and why, and can be dismissed one by one or all. | `collab_ui.rs`: the connection is cut by a relay; an edit waits; bo deletes its feature; on reconnect the edit is listed with why; dismissed. Lean: `research/hosted/lean/Offline.lean` (no edit lost or doubled) | `app-offline.png`, `app-refused.png` |
| **Release** (Q10) | The strip's **Release…** asks for a reason (refused while offline or sending). The server builds, writes the revision and signs the tag. Everyone is told, by name. The console's **Release key** has the allowed-signers line for `git verify-tag`. | `collab_ui.rs`: the dialog, a reason, released as revision A by ana; bo is told. `forge-server/tests/sharing.rs`: a viewer refused; `git verify-tag` verifies the tag | `app-release.png`, `app-released.png`, `console-release-key.png` |

## Not covered by a GUI test

- **Passkeys in a browser.** The console's passkey flows match the server's WebAuthn options. The
  server's side is tested (`forge-server/tests/accounts.rs`, ES256 and EdDSA, with a software
  authenticator), but no browser authenticator has been exercised.
- **Restricted parts in the browser app.** The browser app opens a project's files from its own
  storage and has no fetch of a server-built part yet. Restricted parts are shown on the desktop.

## UX

The UX lead's OK is recorded in the PR body.
