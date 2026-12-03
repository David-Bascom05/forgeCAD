# Deploying forgeCAD's hosted server

One machine you own, reachable from the internet: forge-server and Postgres on it, Caddy in
front for HTTPS. Everything is in `deploy/`. This is the owner's design (research/hosted/DESIGN.md
§17.10): self-hosted, no cloud services.

## 1. What runs where

| process | listens on | does |
|---|---|---|
| Caddy | :80, :443 (the internet) | HTTPS with automatic Let's Encrypt certificates; serves the browser app's files; passes `/sync` (WebSocket), `/api/` and `/console/` to forge-server |
| forge-server | 127.0.0.1:7878 only | the documents, accounts and sign-in. It refuses any non-loopback address: it speaks plain HTTP |
| Postgres | its Unix socket only | documents (ops never deleted) and accounts |

## 2. Install (Debian or Ubuntu)

1. A DNS name (say `cad.example.com`) pointing at the machine; ports 80 and 443 open.
2. `apt install postgresql caddy`, then a user and folders:
   `useradd --system forgecad && mkdir -p /srv/forgecad/project /backup/forgecad/wal && chown forgecad /srv/forgecad/project && chown postgres /backup/forgecad`.
   Put `/backup` on a **second disk**.
3. The database: `sudo -u postgres createuser forgecad && sudo -u postgres createdb -O forgecad forgecad`.
   Append `deploy/postgresql-forgecad.conf` to `postgresql.conf` (WAL archiving to `/backup`),
   then `systemctl restart postgresql`.
4. Build forge-server and the browser app:
   `cargo build --release -p forge-server` and
   `(cd interface/forge-render && NO_MESHES=1 sh web/build.sh /tmp/forgecad-web)`.
5. Install them as a package: `sh deploy/install.sh /tmp/forgecad-web` puts the binary in
   `/usr/local/bin/`, the web build beside it in `/usr/local/share/forgecad/web` (the console,
   below, and the app Caddy serves at `/`), and the backup and restore scripts in
   `/usr/local/lib/forgecad/`. Put the project (a folder of `.fg` files; git is fine) in
   `/srv/forgecad/project`.
6. The first account, an owner:
   `sudo -u forgecad forge-server /srv/forgecad/project user add YOURNAME --db 'postgres://forgecad@%2Fvar%2Frun%2Fpostgresql/forgecad'`
   (it asks for the password: 15 characters or more).
7. Caddy: copy `deploy/Caddyfile` to `/etc/caddy/Caddyfile`, put your DNS name in it,
   `systemctl reload caddy`. Caddy gets the certificate on its own.
8. forge-server as a service: copy `deploy/forge-server.service` to `/etc/systemd/system/`, put your
   DNS name in its `--origin`, `systemctl daemon-reload && systemctl enable --now forge-server`.
9. Backups: the two `forgecad-backup.*` units to `/etc/systemd/system/` (`backup.sh` is installed
   already), `systemctl enable --now forgecad-backup.timer`.

nginx instead of Caddy: `deploy/nginx.conf` (certificates from certbot).

## 3. People

Owners and admins add people in the console (below), through the server's API
(`POST /api/accounts`, or an invite: `POST /api/invites`), or on the machine:
`forge-server DIR user add NAME --role member --db URL`. A person added without a password gets
a one-time code (1 h) to set their own. A forgotten password: an owner or admin makes a new
code (`user reset NAME`, or `POST /api/accounts/NAME/reset`); there is no email. Scripts and CI use device tokens
(`token mint NAME LABEL --days 90`), revocable through the API.

**Invites.** An owner or admin (or an admin of a folder, for that folder) invites someone who has
no account yet: a name, a site role (member; admin or owner only from an owner), and optionally
teams and grants. The answer is a one-time code and a link carrying it
(`https://NAME/console/?home=invite#code=fgi_…`), shown once, and its expiry (7 days by default,
`days` up to 30). Hand it over by your own channel; there is no email. Using it sets the
password and makes the account with exactly those teams and grants, at once; the code dies. A
pending invite is listed (`GET /api/invites`) until it is used, expires or is revoked
(`POST /api/invites/ID/revoke`). Every step is in the audit log.

**Roles.** An owner or admin changes a member's site role (`POST /api/accounts/NAME/role
{role}`, or Members in the app); making or unmaking an owner or admin is an owner's, no one
changes their own, and the last owner stays one.

### The console

**The app as the console.** A stock install serves the app's own web build at `/console/`
(`https://NAME/console/`, which opens on Home › Organization): the admin screens are the app's,
one implementation on the desktop and the web. forge-server finds it next to its binary, in
`<exe dir>/../share/forgecad/web` (`/usr/local/share/forgecad/web` after `deploy/install.sh`).

- `--web DIR` serves the web build in DIR instead (a folder `build.sh` made: it must hold
  `index.html`).
- `--no-web` turns it off: `/console/` is then the built-in page below, as it is when no web
  build is installed. A server is never left without a graphical admin unless you say so; with
  `--no-web` the server's command line (`forge-server DIR user|token …`) is the admin.

The files are served read-only from that folder (no path leaves it, no dot files, no links out),
with the app's strict Content-Security-Policy (its own files and this server only; wasm, no other
eval; no framing) and cross-origin isolation. In the app, Home › Organization has the members
(role, teams, last sign-in, enabled; add, disable, reset code, set the role), invites (made,
listed, revoked; the link shown once), teams, sharing (the folder tree with restricted folders
marked, grants here and from above, restrict or lift), permissions (who can see a path and why,
and the grants a restriction cuts) and the audit log (filtered, local times, the hash chain's
state); Home › Settings › Server has the version, storage, backups, the TLS and proxy check and
the release key with Rotate. An invite's link (`/console/?home=invite#code=…`) opens the app's
invite page, where the person sets a password and is signed in.

**The built-in page.** The server also serves a small page at `/`, built into the binary from
`interface/forge-server/console/` (plain HTML, CSS and JS; nothing is fetched from anywhere
else). It talks only to the server's own `/api/`, with the session cookie, under a strict
Content-Security-Policy (no inline script, no framing, no other origin). It has three things:
sign in (a password, or a passkey when the server has its `--origin`), set a password with a
reset code, and, once signed in, the way into the app (Documents, your account, and
Organization for an admin), or a note that the app is not served here.

Its browser test: `cargo build --release -p forge-server`, then
`node interface/forge-server/console/tests/console.cjs` (Playwright and Chromium). The app as the
console: `node interface/forge-render/web/tests/home_org.cjs OUT` with the web build in OUT.

### Connecting the apps

**Desktop.** A project is served when its `.forgecad/remote.toml` names a remote
(`remote = "acme"`). The first time someone opens one of its parts without a sign-in, the app
asks for one: the server's address (`forge.example.com`), then a name and password (a 12-hour
session) or a device token an owner minted (`token mint`). If the server's certificate comes
from its own CA (Caddy's `tls internal`, a company CA), tick "My server has its own certificate
authority" and give the CA's PEM file. The app keeps the address and token in the user's
`remotes.toml` (`~/.config/forgecad/remotes.toml`, mode 0600; never the project's, never the
password):

```toml
[remote.acme]
url = "wss://forge.example.com/sync"
token = "fgs_…"
ca = "/etc/ssl/acme-ca.pem"     # only for a server with its own CA
projects = "/home/ana/cad/acme"
```

When a session ends or a token is revoked, the part's "Syncing paused" banner has **Sign in…**.
`ws://` (no TLS) works only to the same machine (or with `insecure_lan = true`, which sends the
token in clear).

**Browser.** Serve the web app from the same origin as the server, behind the same proxy (for
example `handle_path /app/* { root * /srv/forgecad-web; file_server }` in the Caddyfile). Open it
with `?sync=here`: the page connects to `wss://<this host>/sync`, and the session cookie from
the console's sign-in authenticates it. The page never holds a token, and the sign-in's answer
to a browser carries only the cookie. Add the page's origin to the server's `--origin` list.

### Server settings

Owners and admins see the server's state at `GET /api/server` (Home › Settings › Server): its
version; the bytes of the documents, the git history and `.forgecad/server/` (logs, marks,
thumbnails, staged uploads); the last backup and the last restore drill (below); whether this
request came through the proxy over https (forge-server believes the proxy's
`X-Forwarded-Proto` only from this machine, with `--proxy`), and the `--origin` list; and the
release signing key's fingerprint and age. The free disk is not shown (Rust's standard library
has no call for it): use `df`. `POST /api/server/release-key/rotate` makes a new release key; the
old public key stays listed as retired (`GET /api/release-key` gives every allowed-signers line),
so releases signed before still verify.

### Project settings

A project (a top-level folder) may hold `.forgecad/project.toml`: a new document's units
(`[units] length`, `angle`) and who may release (`release = "anyone-editor"`, the default, or
`"admins"`: only an admin of the document). `GET`/`PUT /api/project-settings?root=NAME`: reading
needs a role in the project, changing the units editor, changing `release` admin; every change is
audited.

## 4. Backups and restore

- Every night `backup.sh` writes a `pg_dump` to `/backup/forgecad/dumps` (14 days kept), and on
  Sundays a base backup to `/backup/forgecad/base` (two kept). Postgres archives every WAL
  segment to `/backup/forgecad/wal` as it fills, and at least once a minute.
- **Restore last night's dump**: stop forge-server, then
  `sudo -u postgres FORGE_DB_OWNER=forgecad deploy/restore.sh /backup/forgecad/dumps/FILE.dump`.
- **Restore to a moment** (after a mistake at 14:05, say): stop forge-server and Postgres, then
  `sudo -u postgres deploy/restore-pitr.sh /backup/forgecad/base/STAMP /var/lib/postgresql/16/main "YYYY-MM-DD 14:04:00+00"`,
  and start Postgres: it replays the archive to that moment. The old data folder is kept beside it.
- Both are tested on every change (`deploy/test-backup.sh`, CI `hosted-deploy`). Test them on your
  machine too, on a copy, once in a while: as a drill,
  `sudo -u postgres FORGE_STAMPS=/backup/forgecad sh /usr/local/lib/forgecad/test-backup.sh /usr/local/bin/forge-server`
  (a scratch cluster; your database is not touched).
- **Stamps.** `backup.sh` writes `/backup/forgecad/backup-last.json` when it ends (`{time, ok,
  size, file}`; `FORGE_STAMPS` moves it), and the drill writes `restore-drill-last.json` there.
  forge-server reads them (`--backup-stamps /backup/forgecad` in `forge-server.service`;
  `.forgecad/server/` by default) and shows each with its age.

## 5. Updating

Stop forge-server, replace the binary, start it. Clients on another build are told to update
(the kernel id is checked on connect: geometry is bit-identical only between equal builds).
