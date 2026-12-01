# Home: documents, account, organization, settings in the app

The owner asked for an Onshape-style home in the app: "Not just files. We also need user management
and all the settings stuff and whatnot." This is its design. It comes after phase 2's PRs and
before agents (phase 3). It ships in **two PRs**:

- **H1:** the Home shell, Documents and Account.
- **H2:** Organization and teams, and Settings (App, Project, Server). The server's web console
  becomes the same code.

The layout and the done-when criteria are the UX lead's (§9 quotes their rules; they gave their
OK on 2026-11-30 with the changes folded in here). The file
operations' API is the gaps worker's (§3.4), which they checked on 2026-11-30. This file is the agreement between the three.

## 1. What exists today (survey of the P5 tip)

- **No home, no documents browser, no recent list, no where-used.** Files open through the native
  dialog (`app.rs:419`). The empty view (`shell/empty.rs`) has New, Sheet metal and Open.
- **Settings** is one floating window (`shell/settings.rs`). Its tabs are Appearance, Display,
  Units, Keyboard, Mouse and Agent. It stores `<config>/forgecad/settings.toml` (localStorage on
  the web) and is opened from Manage › Options › Settings, with no shortcut. Capture's size and
  folder are not kept.
- **Project-level config** is scattered, and nothing gathers it:
  - `materials/project.toml`, `vendors/*.toml`, `cam/<kind>/*.toml`, `wires/*.csv`;
  - `.forgecad/remote.toml` and `.forgecad/cam-mounts.toml`.

  There is no project file for default units or release policy.
- **Document types** are told apart in `Gui::load`:
  - `.dwg` is a DWG by its name;
  - `.fg` is checked in turn as PCB (`pcb::is_document`), schematic, drawing
    (`drawing::is_drawing`), robot (`robot::is_robot`), CAM (`forge_cam_lang::is_machining`),
    assembly (`fg::is_assembly`), and otherwise part.

  FEA has no check of its own: thermo opens as an environment of a part.
- **Thumbnails:** `forge-render/src/thumb.rs` is a CPU rasteriser of the standard ¾ view. It runs
  on native and wasm, and the libraries already use it through `ux::thumbnail`.
- **Server:** one served root, so a "project" is a top-level folder. It has:
  - the account, token, passkey, sharing, team, why and audit APIs (`http.rs`);
  - `GET /api/files`, which lists `.fg` paths and the caller's role, and nothing else;
  - the web console (`console/*.js`), with its own screens for all of the above.

  It has no invites, no display names, no per-file presence count, no restricted, shared, size or
  time in the listing, no file operations, no thumbnails, no version, no backup status and no
  storage use.

## 2. The shell

- **Home is a tab**, pinned first in the document strip. It shows a house and the word "Home",
  cannot be closed, and is never a start page that goes away.
- **Home fills the area under the title bar, beside the side column.** The ribbon and view are
  gone while it is active. The title bar, document strip, status bar and the side column (Model,
  Agent, Versions) stay: the agent is the app's, not a document's, and an empty project is chatted
  into its first part from there. Its dictation key and markup work over Home too. A phone-wide
  window (≤ 480 px) has room for Home only. (Pre-verify's render step found the agent's tests
  could not reach the Agent tab with nothing open; this is that fix.)

- **H2 follow-ups (UX lead, UX OK 96e58cd3 for H1):** while Home is active the side column starts
  collapsed to its tab strip and expands on a tab click (not hiding the Model tab, which would
  change the strip's shape); with nothing open, it opens on the Agent tab rather than Model's
  "No document open".
- **No open document means Home.** It replaces "No document open", and that page's buttons move
  into Documents.
- **The left nav** is 200 px wide: Documents, Account, Organization, Settings. Organization is shown
  only to someone with an admin role somewhere (a site admin or owner, or an admin grant on any
  scope).
- **The "where" row** heads the nav. It shows each signed-in server and account with a presence
  dot, or Sign in. It replaces the scattered sign-in prompts: the "Syncing paused" banner's
  Sign in… and the open-a-served-part prompt both open the same form, which `shell/signin.rs`
  keeps.
- **In:**
  - the Home tab;
  - File › Home, the first item;
  - Ctrl+Shift+H (a new `KeyCmd::Home`, rebindable).

  Manage's Settings button opens Home › Settings on the scope it was asked for.
- **Out:** open a file (double-click or Enter), or click any document's tab. A document that is
  already open gets focus; a second copy never opens.
- **Unsaved state is never hidden:** a document with unsaved changes keeps its dirty dot on its
  own tab while Home is shown.
- **Kept:** the last section and folder (in `settings.toml`, `[home]`).
- **Narrow (≤ 850 px):** the nav becomes a chip row at the top, and Documents' left column becomes
  a "Places" chip.
- **Esc** never does anything destructive in Home. It closes a confirmation, and otherwise does
  nothing.

Code: `shell/home/mod.rs` (the shell and nav), plus `documents.rs`, `account.rs`, `org.rs` and
`settings.rs` under `shell/home/`. Today's `shell/settings.rs` becomes Home's Settings page (§6);
its window goes. Place keys: `home:tab`, `home:nav:{documents|account|org|settings}`,
`home:where`, then `docs:…`, `account:…`, `org:…`, `settings:…` (the existing settings keys stay).

## 3. Documents (H1)

### 3.1 Places (left column)

- **This computer** (desktop only):
  - Recent: the last 50 opened, kept in `[home] recent`, per user and machine. It holds served
    documents as well as local ones, each row showing its place ("acme › pump"). An entry that is
    gone or unreachable reads as such ("Not found", "acme is offline") instead of opening an
    error;
  - the added folders (`[home] folders`);
  - "Add folder…".
- **One entry per server** in `remotes.toml`, showing its state (Synced, Offline, or Sign in).
  Its top-level folders are its projects.
- **This browser** (web only, see Q1): the web app's OPFS/IndexedDB projects (`storage.js`),
  which exist today. On the web there is no "This computer".

### 3.2 The listing

- **Breadcrumbs:** place › project › folder, each a button. They become drop targets once move
  lands (§3.4).
- **List** (the default) and **grid** (thumbnails), with a toggle that is remembered.
  - A list row: type icon, name, type word (on hover), modified, by (server), size, badges.
  - A grid tile: thumbnail and name, with the badges in the corner.
- **Types and icons:** part, assembly, drawing, schematic, PCB, symbol library, sheet metal (a part
  with `sheet`), CAM, robot (URDF), DWG, and folder. FEA shows as its part with a thermo mark when
  an environment file sits beside it; the mark's hover says "Part with a thermal study". The type comes from one new module, owned by
  Home and used by files.rs and the Where Used panel too:
  - `forge_lang::doc_kind(src) -> DocKind` reads the first non-comment word only. It never
    parses or evaluates, so a listing of 1 000 files parses no program.
  - `doc_kind_of(path, head)` covers non-.fg files by extension: dwg, dxf, step, stl, 3mf.

  `Gui::load` and the tab icons (`shell::docs::DocKind`) call it, so the app has one rule.
- **Badges** (server): a lock on a restricted folder or file, saying "Restricted at …: geometry
  only"; shared (anyone besides you with a grant); presence ("2 here", the people with it open);
  and offline (the whole place, in its row).
- **Search** looks in the current place, with a "Search everywhere" chip. It matches names only,
  case-insensitively and by words.
- **Empty state:** `ux::empty_state`, "No documents here yet", with New and Open.
- **Keyboard:**
  - the arrows move the selection, and Enter opens;
  - Backspace goes up a folder;
  - the Delete key opens the same confirmation as the menu;
  - Ctrl+F focuses search.

### 3.3 Thumbnails (client-made, no server compute)

- **When:** on save, a worker thread draws the saved document's meshes with `thumb.rs` at 256 px,
  off the UI thread, so a save is no slower.
- **Where it is kept:**
  - local: `<project>/.forgecad/thumbs/<path>.png`, with the text hash in a sidecar;
  - served: `PUT /api/thumbs?path=` uploads it with the hash the save committed.
- **What each type gets:**
  - parts, assemblies and sheet metal: the ¾ view;
  - PCBs: the board outline and copper, top view, drawn 2D;
  - schematics, drawings and DWGs: the first sheet's frame and lines, drawn 2D;
  - robots: their links' meshes in the ¾ view;
  - CAM: its part's view with a toolpath mark;
  - symbol libraries and anything that fails to draw: the type icon, drawn on a tile of the same
    size and style on purpose, so a grid never shows a blank or broken tile.
- **Shown when** its hash matches the file's. Otherwise the type icon shows, and the thumbnail is
  redrawn the next time the file is opened.
- **Server:** it stores thumbnails in `.forgecad/server/thumbs/` and serves them to anyone who can
  see the file, restricted viewers included (a thumbnail is geometry). It never renders. It caps
  each at 256 KB and accepts only PNG.

### 3.4 Actions, and the gaps worker's API

New (with the type list of today's File menu), Open, New folder, Copy, and Delete.

- **New folder, Copy and Delete go through the gaps worker's `forge_lang::files`,** as they asked,
  so every file operation has the same refusals, the same undo and one where-used.
- **Delete** calls `plan_remove`. Its warnings are where-used, and the confirmation names each
  user ("frame.fg line 3: `base = part("plate.fg")`") with their count. "Delete anyway" is a
  separate red button and never the default.
- **Rename/Move, Pack and Go, and Where used** are their PR C's dialogs, in a slot on each row's
  menu. Until C lands, each slot is shown off with "Not in this version yet: renaming and moving files
  is coming" (or the Pack and Go and Where used equivalent), never hidden. The PR reference
  lives in a code comment, not the UI.
- **Their API** (forge-lang `src/files.rs`, branch `claude/repo-review-mbdrlj-gaps-files`):
  - Trees and listing:
    - `trait Tree { list(dir) -> Vec<Entry>; read(path) -> Option<Vec<u8>> }`, with `TreeMut`
      adding write, rename and remove;
    - `DiskTree` locally (root and fence, refusing links).
  - Planning:
    - `where_used(t, path) -> Vec<Use { file, kind, span, line, col, text }>`, direct users only;
    - `plan_move(t, from, to) -> Plan { moves, edits: [Edit { file, base, text, changes }],
      warnings }`;
    - `plan_copy(t, from, to, retarget)`;
    - `plan_new_folder(t, path)`: the plan's `dirs`, which apply makes first through
      `TreeMut::mkdir`;
    - `plan_remove(t, path) -> Plan { removes, warnings: Vec<Use> }`, the warnings from
      where-used;
    - `Plan::touched()`: every path the plan reads, writes, moves or removes.
  - Applying and packing:
    - `apply(tm, &plan)` is all-or-nothing, checks every `base` hash first (`Stale`), and rolls
      back on failure;
    - `pack(t, doc, opts)` and `pack_zip`;
    - errors are `FileError {NotFound, Exists, Outside, Link, BadName, Stale, Io, Refused { path,
      why }}`. A `Refused` from the store mid-apply rolls back whole.
- **Timing:** they land `files.rs` with its tests first, and H1 builds against those signatures.
  If it is late, H1's New folder, Copy and Delete wait for it rather than being written twice.
- **Served projects:** the server implements `Tree`/`TreeMut` over its root, under the sharing
  model's checks (§7). It runs plan and apply itself. A plan's `base` hashes are the optimistic
  lock against another member's edit made in between.
  - **Before apply:** the server runs its editor, restricted-cut and open-in-a-room checks over
    `Plan::touched()` and refuses in its own words.
  - **As the backstop:** its `TreeMut` returns `FileError::Refused`, so a race between the check
    and the write still refuses whole.
  - A file open in a room is changed through the room's own ops, never under it. Delete and move
    of an open document are refused: "bo has plate.fg open. Ask them to close it, or try again
    once they have." With more people: "bo and 2 others have plate.fg open. …".

### 3.5 Import (H1, the owner's ask)

An **Import** button in Documents, and dropping files onto the listing, bring files from outside
into a project, on desktop and above all in the browser. This is the project-level import;
File › Import inside an open document (inserting into it) stays as it is.

- **What can be brought in:**
  - `.fg`;
  - STEP/STP (and the other B-rep formats the STEP reader knows: IGES, Parasolid, BREP);
  - FreeCAD `.FCStd`;
  - DXF and DWG;
  - STL, 3MF and OBJ;
  - images (PNG, JPEG, SVG) for decals and textures;
  - a zipped project.
- **Where it goes:** the current folder, whichever place that is: a server project's folder,
  "This browser" (OPFS) on the web, or a local project folder on desktop. The destination is
  named on the button and in the dialog ("Import into acme › pump › frames").
- **Converting runs in the app, never on the server**, with the existing readers:
  - STEP and the other B-rep formats become `<stem>.fg` holding `body = import("<file>")`
    beside the original. The CLI's `model::import` core moves into a library the app and the CLI
    share, so there is one importer.
  - FCStd becomes one `.fg` per body (`forge_import::fcstd`), each building or saying why.
  - 3MF, STL and OBJ are kept as meshes for reference, with a `.fg` that reads them where
    forge-lang's `import` does.
  - A zipped project is unpacked (`forge_import::zip`), with its paths checked: no `..`, no
    absolute paths, no links. Its entries and total size are capped.
  - `.fg`, DXF, DWG and images are copied as they are.
- **The original is always kept** next to what was converted from it. Nothing is overwritten:
  a name that exists is refused for that file ("frame.step: a file of that name is already here").
- **The result list:** "3 parts, 1 assembly made; 1 refused", each refused file with its reason,
  and Open beside each made file.
- **Upload to a server:**
  - in 1 MB chunks, with progress per file and in total, and Cancel (a cancelled file leaves
    nothing behind);
  - size limits per file and per import, from the server's `/api/info` (defaults: 200 MB a file,
    1 GB an import);
  - a typed refusal per file;
  - it needs editor on the destination folder, through the sharing checks (§7).
- **Writes** go through the gaps worker's `forge_lang::files`:
  - `plan_write(t, files: Vec<(path, bytes)>)` refuses `Exists` per file, checks names as
    `DiskTree` does (`Outside`, `Link`, `BadName`), and makes missing parents first;
  - two paths that clash after normalising (case, or the same path twice) are refused as `Exists`,
    naming both, so a zip with duplicates fails cleanly;
  - it is in their first landing;
  - each source file is one plan, applied all-or-nothing. On a server, the server applies it over
  its tree after the chunks are in. `POST /api/files/upload?path=&offset=` holds the chunks in a
  staging area under `.forgecad/server/staging/`, cleared on cancel or after an hour.
- **Tests:**
  - desktop GUI tests drop files through egui's dropped files;
  - a web Playwright test uploads through the file picker (`setInputFiles`) and by a drop;
  - each test checks the result list, the kept original, a refusal, and the server's editor
    check;
  - the UX lead's OK.

**The UX lead's decisions on Import (OK at b7f53d1b, with these in):**

- **No review dialog.** The file picker and a drop both start at once.
  - **Pre-check before any byte is uploaded:** clashes, unsupported types and limits. Its refusals
    go straight into the result list.
  - **A clash offers a fix:** "Keep both (frame-2.step)" on that row re-runs that file only.
- **Progress lives in an Import tray** at the bottom of Documents. It is collapsible and stays
  while you browse.
  - A row per file: name, "12.4 MB of 48 MB", a bar, then its result or reason.
  - A total line: "3 of 5 files · 61 MB of 140 MB", with Cancel for one file and Cancel all.
  - The tray's header says the server's limits before any upload: "Up to 200 MB a file, 1 GB an
    import".
  - A status-bar chip shows only while an import runs or has an unread result ("Importing 3 of 5
    · 44 %", "Imported: 1 refused"). Clicking it opens Home › Documents with the tray open.
  - On the web, leaving the page mid-upload asks first (`beforeunload`).
- **The drop highlight follows the hover.**
  - Dropping on a folder row targets that folder ("Drop to import into fixtures").
  - Without editor, the highlight takes the refusal colour with the reason ("You can't add files
    to frames: you're a viewer"), and the drop is not taken.
  - A drop on an open document's view is File › Import into that document, and its highlight
    says so.
- **The result list:**
  - plural-aware, saying where the originals went: "3 parts and 1 assembly made, originals kept
    beside them; 1 refused";
  - a source that makes several files is one row with a fold: "pump.FCStd → 6 parts (1 didn't
    build: why)";
  - an unreadable type is refused with what can be read: "notes.docx: ForgeCAD can't read .docx.
    It imports .fg, STEP, IGES, …". The button's hover lists the types too.
- **Done when** (native and web, at both sizes):
  - pick → progress → result with Open;
  - a drop on the listing and on a folder row;
  - a clash fixed with Keep both;
  - the viewer's refusal highlight;
  - Cancel leaves nothing behind (the test lists the folder);
  - an FCStd with a body that fails;
  - a zip with `..`, refused in words.

### 3.6 Server API added (H1)

- `GET /api/files?dir=` adds folders and, for each entry: kind, size, modified, by, `restricted_at`
  (for the caller), `shared`, `here` (people with it open), and the thumbnail hash. It is still
  filtered to what the caller can see.
- `POST /api/files/plan {op: "new_folder"|"copy"|"remove", …}` returns the plan, which is the
  preview. `POST /api/files/apply {plan}` returns done or a typed refusal.
- `PUT|GET /api/thumbs?path=`.
- `POST /api/files/upload?path=&offset=` (chunks, staged; §3.5), then
  `POST /api/files/apply` writes them.
- `GET /api/info` adds `version` (the server's build and kernel) and the import limits.

## 4. Account (H1)

| Row | Today's API | New |
|---|---|---|
| Profile: name (fixed), display name | `GET /api/me` | `display` on the account; `POST /api/me {display}` |
| Change password | `POST /api/password` | none |
| Passkeys: list, add, remove | `/api/passkeys*` | none. The desktop has no WebAuthn, so **Add** opens the server's page in the system browser; a line under the button says so ("Opens acme's sign-in page in your browser"). The list refreshes when the app gets focus back. Remove is native. Web adds in place. |
| Device tokens: mint, list, revoke | `/api/accounts/NAME/tokens*` | minting is the account's own (the console allows it; the API gate is checked) |
| Active sessions: list, sign out one | tokens of kind `session` | the session's client and address and its last use are shown. "This one" is marked. |
| Sign out (here) | `POST /api/signout` | the app also forgets the token in `remotes.toml` |

- A minted token is shown once, with Copy and "You won't see it again".
- Every refusal is worded by the app (`collab::sentence`).

## 5. Organization and teams (H2)

- **Members:**
  - a list with role, teams, last sign-in, and Enabled;
  - add; enable or disable (the last owner is protected); make a reset code.
- **Invites (new):** an admin makes an invite: a name, a role, optional teams and grants. The
  answer is a one-time link, the same code machinery as reset codes. The link is shown once,
  with Copy, as for tokens, and says when it expires in local time ("Expires 7 Dec, 17:00 CET"). Accepting sets the password,
  or adds a passkey on the web. An invite lists as pending until used, and it expires.
- **Teams:** add, members, remove.
- **Grants:** a tree of the project's folders, with grants, revoke, and restrict, as in the
  console's sharing screen.
- **Effective permissions:** pick a person and a path, and see the role and the reasons, including
  the grants a restriction cuts (`/api/why`).
- **Audit log:**
  - filters by who, what and when;
  - times in local time, with the zone written;
  - the chain status shown.
- **One implementation:** Organization is egui code in forge-render. The web build of the app is
  the console. The server serves the app's wasm build at `/console/` and opens it on
  Home › Organization.
- **Constraint (UX lead):** a default deploy must still give admins a graphical admin, as the
  console does today. So the server's package ships the web build next to the binary
  (`deploy/` installs it), and the server serves `/console/` from there by default. `--web DIR`
  only points it elsewhere, and `--no-web` turns it off. The JS screens are removed in the same
  PR, and not before. A stock server is never left with only the CLI. See Q2. Today's JS screens go. What stays is a thin, script-light
  page at `/` with three things:
  - sign in;
  - reset with a code;
  - a link into the app.

  When no `--web` is given, the server's CLI (`forge-server user|token …`) is the headless admin,
  as today. See Q2.

## 6. Settings (H2)

One page with a segmented control at the top: **App · Project · Server**.

- **Project** is off with "Open a project's document first" when none is open.
- **Server** is shown only to admins.
- Each row carries a scope note: "This computer, for you", "Everyone in acme/pump", or
  "This server".
- A search box finds settings across all scopes and jumps to the scope.
- Saving says what changed and where it applies.
- Nothing saves silently on a typo: a bad value stays in its field with the reason under it, as a
  `value_row` does today.

### 6.1 App

Today's six sections, unchanged in content and storage (`settings.toml`): Appearance, Display,
Units, Keyboard, Mouse and Agent. Added to them:

- Capture's size and folder, which are not kept today;
- the CAM export folder and the machine-model source, now kept as plain `plat::kv` values;
- Home's own: recent count, added folders, and grid or list.

### 6.2 Project

Everything that lives in project files, edited in place:

- the materials library (`materials/project.toml`, the Material Browser's project tab);
- vendors (`vendors/*.toml`, through `forgecad vendor`);
- CAM libraries (`cam/`) and wires (`wires/`): lists with Open;
- `remote.toml`: the server and whether the project is served;
- a new `.forgecad/project.toml`:
  - default units (a new document's length and angle);
  - release policy: `release = "anyone-editor" | "admins"`, defaulting to anyone with editor, as
    today.

On a served project, Project settings are the server's files. Editing them needs editor on the
project root, and the server checks that.

### 6.3 Server (admin)

`GET /api/server` (new, site admin):

- **Version:** the server's build and kernel.
- **Storage:** the root's size, `.forgecad/server/` (logs, snapshots, thumbnails), and the free
  disk.
- **Backups:** the last run of `deploy/backup.sh` (it writes a stamp the server reads), its age,
  and the restore drill's last result.
- **TLS/proxy check:** whether the request came through the proxy over https, the `--origin` list,
  and the certificate's issuer and expiry as the app saw it on connecting.
- **Release signing key:** the fingerprint and when it was made, plus Rotate (audited).

A test lists the old Settings window's keys (`settings:*`) and finds each one on the new page.

## 7. Security and proofs

- **Every new route** checks its caller with the sharing model, as today's routes do:
  - listing: a path shows only with a reaching grant;
  - new folder and copy: editor at the target;
  - remove and move: editor on every path under it;
  - thumbnails: who can see the file;
  - project settings: editor at the project root;
  - server settings: site admin.
- **Lean:** `research/hosted/lean/Grants.lean` gains these checks, with these properties:
  - a folder operation is allowed only if it is allowed on every path it touches;
  - a listing never shows a path the caller has no reaching grant for;
  - a restriction's cut applies to file operations as it does to opening.
- **Invite codes** are reset codes' machinery (hashed, single use, expiring, audited).
- **Nothing in the app's Home holds a password.** Tokens stay in `remotes.toml` (mode 0600). On the
  web, the session is the cookie.
- **Phase 1's defaults hold:** loopback and dev only unless configured. `--web` is off by default.

## 8. Plan and order

- **H1** (after P5, stacked): the shell, Documents (local, plus served through §3.6), Import
  (§3.5), Account,
  `doc_kind`, thumbnails, and its GUI tests and shots. It is built against `files.rs` as soon as
  the gaps worker lands it.
- **H2** (stacked on H1): Organization, invites, Settings (App, Project and Server), the console as
  the app's web build, and its tests and shots.
- **Speed gate:**
  - the benchmarks open documents, not Home, so LOCAL is unchanged;
  - `doc_kind` replaces the checks in `Gui::load` with the same reads, and the gate judges it;
  - thumbnails are drawn after a save, off the UI thread.

## 9. Done when (the UX lead's criteria, every one with native and web shots at the exact head, at 1400×860 and 480×800, and GUI tests)

The UX lead's rules hold throughout:

- **Wording:**
  - errors are sentences with a reason and what to do, and server reasons are worded by the app;
  - every number has its unit;
  - counts are plural-aware, and large numbers use thin-space grouping.
- **Controls and layout:**
  - off controls stay visible, with their reason on hover;
  - windows fit their fields, with 8 pt between buttons;
  - dots are at least 10 px, or carry a word;
  - "…" appears only where a dialog follows natively;
  - long rows wrap or hover.
- **Tests:**
  - every control has a place key, and no name repeats across tabs;
  - tests wait on state, not time, and force a drawn frame before a shot.

- **Home shell:**
  - reachable all three ways, and left by opening a file;
  - opens on Home with no document;
  - tab order and focus work;
  - Esc is harmless.
- **Documents:**
  - new → save → it is in Recent with a thumbnail → reopen;
  - search finds it;
  - delete of a used file lists the user;
  - a server folder shows the lock, shared and presence badges, and reads Offline when the server
    stops;
  - grid and list are both shot, the grid with a thumbnail of every type;
  - Recent shows a served entry with its place, and a missing one reads "Not found";
  - the keyboard works: the arrows, Enter, Backspace, the Delete key and Ctrl+F;
  - an open document's dirty dot stays on its tab while Home is shown.
- **Account:**
  - change the display name;
  - add and remove a passkey (with the software authenticator; a real browser is noted as not
    covered);
  - make a device token, shown once, and revoke it;
  - list sessions and sign another out;
  - sign out here;
  - every refusal is worded;
  - on desktop, Add passkey says it opens the browser, and the list shows the new passkey on
    return without a reload.
- **Organization:**
  - invite (link shown once, with its expiry in local time) → accept → set role → add to team →
    grant on a folder → effective permissions explain why;
  - restricted folders show as in the console shot;
  - the audit log filters, with local times and the zone written;
  - a non-admin has no Organization, and a test proves it;
  - the console is the same code (a test loads `/console/` and finds the app's Home).
- **Settings:**
  - every existing setting is present and still works (the key-list test);
  - every row has a scope note;
  - search jumps to the right scope;
  - Server is hidden from non-admins;
  - a bad value stays in its field with the reason, and nothing is saved;
  - saving says what changed and where.

## 10. Decisions (the master, 2026-11-30; the owner said to do what's best and may overrule)

- **Q1.** Yes: the web shows the browser-storage (OPFS) projects as "This browser", so no one's
  files are stranded.
- **Q2.** Yes: the console is the app's wasm build, one implementation. The master said `--web`
  is off by default. The UX lead's constraint (§5) asks that a stock server still has a graphical
  admin, so the packaged web build is served at `/console/` by default, with `--no-web` to turn
  it off. The master confirmed this: `--web DIR` points it elsewhere, both flags go in
  docs/deploy.md, and the JS screens go in H2 together with the new console, not before.
- **Q3.** Yes: Add passkey on desktop opens the system browser. No new crates.
- **Q4.** Yes: release is allowed to anyone with editor by default ("allowed by default no
  nonsense"). Admins-only is a per-project opt-in in `.forgecad/project.toml`.
