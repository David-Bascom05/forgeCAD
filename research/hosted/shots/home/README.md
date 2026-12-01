# Home H1: review shots (research/hosted/HOME.md §9)

Taken from the GUI tests (`interface/forge-render/tests/home_ui.rs`, `FORGE_SHOTS=DIR`) at 2x, at 1400×860 unless the name says narrow (480×800). The web ones come from `web/tests/home_import.cjs`. Each is quantised to 128 colours.

- `home-documents.png`, `home-recent.png`, `home-grid.png`: local Documents, Recent, and the grid with thumbnails.
- `home-server.png`, `home-server-grid.png`: a server place (`acme › pump`) with the lock, Shared and "1 here" badges.
- `home-server-offline.png`: the server stopped, so the place reads Offline, with Try again.
- `home-server-viewer-drop.png`: a viewer dragging files over: the refusal highlight, and the drop is not taken.
- `home-delete.png`, `home-delete-users.png`: Delete's confirmation, naming the files that use the target, with "Delete anyway" separate.
- `home-import.png`, `home-import-chip.png`, `home-import-result.png`: Import's tray in progress, the status chip, and the result rows (made, Keep both, refusals, a FreeCAD body that failed).
- `home-account.png`, `home-account-token.png`: Account, and a device token shown once.
- `home-narrow*.png`: the narrow layout (chips instead of the nav).
- `home-web-server-1400x860.png`, `home-web-server-480x800.png`: the browser app's Home on a server place.
