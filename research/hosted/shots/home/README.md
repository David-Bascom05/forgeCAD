# Home H1: review shots (research/hosted/HOME.md §9)

Native shots come from the GUI tests (`interface/forge-render/tests/home_ui.rs`, `FORGE_SHOTS=DIR`) at 2x, 1400×860 unless the name says narrow (480×800). Web shots come from `web/tests/home_web.cjs` (`FORGE_WEB_SHOTS=DIR`) at 1400×860 and 480×800; that test checks each state in CI, and only the pictures stay local. Each is quantised to 128 colours. Native shots were retaken in H2, with the side column folded to its rail beside Home (HOME.md §11, H2-16); Account is one scrolled column at 1400 px beside it.

## Native

- `home-documents.png`, `home-recent.png`, `home-grid.png`: local Documents, Recent, and the grid with thumbnails.
- `home-server.png`, `home-server-grid.png`: a server place (`acme › pump`) with the lock (its hover: "Restricted at acme/pump/purchased/: you see shapes only"), Shared and "1 here" badges.
- `home-server-offline.png`: the server stopped. The where row reads Offline with an amber dot, and the place shows one title, one reason and Try again, centred.
- `home-server-viewer-drop.png`: a viewer mid-drag over `shared`: the refusal highlight with "You can't add files to shared: you're a viewer." centred in it, clear of the column headers. The drop is not taken. Moving folders cleared the last status.
- `home-delete.png`, `home-delete-users.png`: Delete's confirmation, shot once its fade-in is over. Each user reads as Files' Where used reads it, "frame.fg, line 3: placed as base", with the Forge text under it in code style. "Delete anyway" is separate.
- `home-import.png`, `home-import-chip.png`, `home-import-result.png`: Import's tray, the status chip, and the result rows. A `.fg` reads "Copied to …", matching the summary's "file copied". Refusals wrap inside the tray.
- `home-account.png`, `home-account-token.png`: Account, and a device token shown once, already listed under it ("build server", with Revoke).
- `home-narrow*.png`: the narrow layout. The nav is chips, and in the tray the import limits and Open buttons sit under the words. The tray has room for a whole refusal and scrolls to the newest row.

The status bar on Home carries Home's own line. A document's status and its Issues chip return with the document.

## Web (`home-web-*-{1400x860,480x800}.png`)

- `recent`: Recent listing this browser's documents ("This browser › project").
- `folder-list`, `folder-grid`: the page's project folder.
- `new-folder`, `copy`, `delete-users`: New folder's dialog, a copy made, and Delete naming `frame.fg`. All are local to the page and kept on the machine `forgecad web` serves.
- `drop`, `import-result`: the drag's highlight, then the tray's result (copied, a refusal wrapped, a clash with Keep both).
- `server`: a server folder listed with the session cookie. The page's own project is the server's, so the open part syncs.
- `viewer-drop`: a folder the account only views refusing a drag.
- `account`: Account in the page. Since H2 it is the app's own page, asked with the session cookie (it was a link to the server's page in H1); retaken in H2.

In the page, a server's New folder, Copy and Delete are off with "Not in this version of the page yet: use the desktop app or the server's page". A Cancel during an upload says "Cancelling after the current 1 MB…", and `home_import.cjs` checks that nothing is left on the server afterwards.

# Home H2: review shots (research/hosted/HOME.md §5, §6, §9, §11)

Retaken after the UX lead's review of ed2f23c5 (H2-19 to H2-23): the audit log in words, the server's settings in words, the where row's green dot, the save messages and Permissions' reasons.

Native shots come from `interface/forge-render/tests/home_org.rs` and `tests/home_settings.rs` (`FORGE_SHOTS=DIR`) at 2x, 1400×860 unless the name says narrow (480×800). Web shots come from `web/tests/home_org.cjs` (`FORGE_WEB_SHOTS=DIR`), the app served by forge-server as its console (`--web`), at 1400×860 and 480×800, 1x. Each is quantised to 128 colours. The side column beside Home is folded to its rail of tabs (H2-16). Settings' shots are taken with an empty config folder (`XDG_CONFIG_HOME` set to a new directory), so App's values are the defaults and not those of the machine that took them.

## Native

- `home-org-members.png`, `home-org-members-narrow.png`: Organization's Members on acme: role (the owner's own off, with its reason), teams, last sign-in from the audit log, Enabled, Make a reset code; Add a member.
- `home-org-invite.png`, `home-org-invite-narrow.png`: an invite for cy made: the link shown once with Copy, "Expires … UTC" in local time with the zone, "You won't see it again"; cy pending under it.
- `home-org-teams.png`: the team machining made, cy in it.
- `home-org-sharing.png`, `home-org-sharing-narrow.png`: the folder tree with `purchased/` marked restricted (lock and word); its grants, and the grants from above cut by the restriction.
- `home-org-why.png`: Permissions for cy on `pump/purchased/bolt.fg`: the restriction, each reason, and the grants that do not reach it.
- `home-org-audit.png`, `home-org-audit-narrow.png`: the audit log filtered by who and what and the last day, the hash chain holding, times local with the zone named.
- `home-invite.png`, `home-invite-made.png`, `home-invite-refused.png`: an invite accepted on the desktop (Account › Use an invite): the two passwords differing, said under them; the account made and this computer signed in (the where row has the server); the same link again, refused in the server's words.
- `home-settings-app.png`: Settings, App › Appearance: the scopes (App, Project off with no document), the search, each group's header with "This computer, for you".
- `home-settings-search.png`: a search's hits, each naming its scope.
- `home-settings-typo.png`, `home-settings-typo-narrow.png`: App › Files (Custom among capture's sizes): a recent count and a folder that are not ones, red in their fields with the reasons under them, nothing kept.
- `home-settings-project.png`: a local project's settings saved ("… It applies to everyone who opens …"), its libraries with Open.
- `home-settings-served-project.png`: a served project's settings, saved through the server ("It applies to everyone in acme/pump").
- `home-settings-server.png`: Settings › Server for the owner: version, storage, free disk (not measured, with why), backups, TLS and proxy, the certificate, the app at /console/, the release key with Rotate.
- `home-settings-narrow.png`: Settings at 480 px, App's tabs as chips.
- `home-side-rail.png`, `home-side-agent.png`: the side column folded to its rail beside Home, and opened on the Agent by its tab.

## Web (`home-org-web-*-{1400x860,480x800}.png`)

- `members`: forge-server's `/console/` is the app, on Home › Organization, signed in at the server's own page.
- `invite`: an invite's link, shown once, with its expiry in the browser's zone.
- `accept`, `accepted`: the link opened with no sign-in: the app's invite page (the code off the address bar), then the account made and signed in with the server's cookie.
- `why`, `audit`: Permissions and the audit log in the page.
- `settings-server`: Settings › Server in the page.

The server's own page at `/` is shot by `interface/forge-server/console/tests/console.cjs` into `research/hosted/shots/console-{signin,signed-in,reset}.png`.
