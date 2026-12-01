# Home H1: review shots (research/hosted/HOME.md §9)

Native shots come from the GUI tests (`interface/forge-render/tests/home_ui.rs`, `FORGE_SHOTS=DIR`) at 2x, 1400×860 unless the name says narrow (480×800). Web shots come from `web/tests/home_web.cjs` (`FORGE_WEB_SHOTS=DIR`) at 1400×860 and 480×800; that test checks each state in CI, and only the pictures stay local. Each is quantised to 128 colours. Native shots were retaken after the side column was kept beside Home (HOME.md §2); Account is one scrolled column at 1400 px beside it.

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
- `account`: Account in the page, with "Manage your account on localhost's page" opening the server's own page (until H2).

In the page, a server's New folder, Copy and Delete are off with "Not in this version of the page yet: use the desktop app or the server's page". A Cancel during an upload says "Cancelling after the current 1 MB…", and `home_import.cjs` checks that nothing is left on the server afterwards.
