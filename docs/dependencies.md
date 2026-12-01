# Dependency policy

forgeCAD keeps third-party code out of what it does not need. The rule is per area.

| area | third-party crates |
|---|---|
| `kernel/` | **none**, ever (README) |
| the app's LOCAL path (opening, editing and building a local project) | none added for hosted work; the app's existing dependencies (windowing, GPU, `ureq`/rustls for the agent) are unchanged |
| hosted protocol crates: `forge-sync`, `forge-ws`, `forge-remote` | none; no async runtime |
| the app's SERVED path (a project with `.forgecad/remote.toml`) | `rustls` and `webpki-roots`, the same versions the app already locks for `ureq`, for `wss://` (`forge-render/src/tls.rs`, given to `forge-remote` through its TLS hook); nothing added to `Cargo.lock` |
| **`forge-server` only** (the hosted server binary), by the owner's ruling of 2026-11-30 | the list below, and nothing else without asking |

## forge-server's allowed list

| crate | for | notes |
|---|---|---|
| `postgres` (and what it pulls in: `tokio-postgres`, `tokio`) | the Postgres store (`--db`), accounts, permissions | used through its blocking API; the async runtime stays inside it |
| `argon2` | password hashing: Argon2id, m = 19 MiB, t = 2, p = 1 (OWASP) | |
| `p256` | passkeys (WebAuthn ES256 signatures) | verification only |
| `ed25519-dalek` | passkeys (WebAuthn EdDSA) and the server's release-tag signatures (SSH signature format) | |
| `getrandom` | session, device and reset tokens; passkey challenges | only if `/dev/urandom` is not enough on a target |

SHA-256 is our own (`forge_git::hash::Sha256`). Base64, base64url, CBOR (for WebAuthn) and JSON
(`forge_agent::json`) are our own.

Every addition is pinned in `Cargo.lock`, appears only in `interface/forge-server/Cargo.toml`, and
is reviewed on update. A crate on this list must never become a dependency of `kernel/`, of
`forge-sync`, `forge-ws` or `forge-remote`, or of the app's LOCAL path. CI's `guard` job and
review enforce this. To add anything else, ask the owner first.
