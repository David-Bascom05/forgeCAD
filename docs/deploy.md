# Deploying forgeCAD's hosted server

One machine you own, reachable from the internet: forge-server and Postgres on it, Caddy in
front for HTTPS. Everything is in `deploy/`. This is the owner's design (research/hosted/DESIGN.md
§17.10): self-hosted, no cloud services.

## 1. What runs where

| process | listens on | does |
|---|---|---|
| Caddy | :80, :443 (the internet) | HTTPS with automatic Let's Encrypt certificates; serves the browser app's files; passes `/sync` (WebSocket) and `/api/` to forge-server |
| forge-server | 127.0.0.1:7878 only | the documents, accounts and sign-in. It refuses any non-loopback address: it speaks plain HTTP |
| Postgres | its Unix socket only | documents (ops never deleted) and accounts |

## 2. Install (Debian or Ubuntu)

1. A DNS name (say `cad.example.com`) pointing at the machine; ports 80 and 443 open.
2. `apt install postgresql caddy`, then a user and folders:
   `useradd --system forgecad && mkdir -p /srv/forgecad/project /srv/forgecad/web /backup/forgecad/wal && chown forgecad /srv/forgecad/project && chown postgres /backup/forgecad`.
   Put `/backup` on a **second disk**.
3. The database: `sudo -u postgres createuser forgecad && sudo -u postgres createdb -O forgecad forgecad`.
   Append `deploy/postgresql-forgecad.conf` to `postgresql.conf` (WAL archiving to `/backup`),
   then `systemctl restart postgresql`.
4. forge-server: build it (`cargo build --release -p forge-server`), copy `target/release/forge-server` to
   `/usr/local/bin/`. Put the project (a folder of `.fg` files; git is fine) in `/srv/forgecad/project`.
5. The browser app: `NO_MESHES=1 sh interface/forge-render/web/build.sh /srv/forgecad/web`.
6. The first account, an owner:
   `sudo -u forgecad forge-server /srv/forgecad/project user add YOURNAME --db 'postgres://forgecad@%2Fvar%2Frun%2Fpostgresql/forgecad'`
   (it asks for the password: 15 characters or more).
7. Caddy: copy `deploy/Caddyfile` to `/etc/caddy/Caddyfile`, put your DNS name in it,
   `systemctl reload caddy`. Caddy gets the certificate on its own.
8. forge-server as a service: copy `deploy/forge-server.service` to `/etc/systemd/system/`, put your
   DNS name in its `--origin`, `systemctl daemon-reload && systemctl enable --now forge-server`.
9. Backups: copy `deploy/backup.sh` to `/usr/local/lib/forgecad/`, the two `forgecad-backup.*` units
   to `/etc/systemd/system/`, `systemctl enable --now forgecad-backup.timer`.

nginx instead of Caddy: `deploy/nginx.conf` (certificates from certbot).

## 3. People

Owners and admins add people in the console (below), through the server's API
(`POST /api/accounts`), or on the machine:
`forge-server DIR user add NAME --role member --db URL`. A person added without a password gets
a one-time code (1 h) to set their own. A forgotten password: an owner or admin makes a new
code (`user reset NAME`, or `POST /api/accounts/NAME/reset`); there is no email. Scripts and CI use device tokens
(`token mint NAME LABEL --days 90`), revocable through the API.

### The console

The server serves a web console at `/` (through the proxy: `https://NAME/`). It is built into
the binary from `interface/forge-server/console/` (plain HTML, CSS and JS; nothing is fetched
from anywhere else) and talks only to the server's own `/api/`, with the session cookie. Its
pages carry a strict Content-Security-Policy (no inline script, no framing, no other origin).

It has a screen each for: sign-in (password, or a passkey when the server has its `--origin`),
or setting a password with a reset code; your account (change password, your sessions and
device tokens, passkeys); accounts (owners and admins: add, disable, make a reset code); teams
and their members; sharing (the folder tree with restricted folders marked, grants at each
folder, restrict or lift); permissions (who can see a path, with what role and why, and which
grants a restriction cuts); the audit log (with whether its hash chain holds); and the release
key (the allowed-signers line for `git verify-tag`). A person sees only the screens and buttons
they can use; the server checks every change regardless.

Its browser test: `cargo build --release -p forge-server`, then
`node interface/forge-server/console/tests/console.cjs` (Playwright and Chromium).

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
  machine too, on a copy, once in a while.

## 5. Updating

Stop forge-server, replace the binary, start it. Clients on another build are told to update
(the kernel id is checked on connect: geometry is bit-identical only between equal builds).
