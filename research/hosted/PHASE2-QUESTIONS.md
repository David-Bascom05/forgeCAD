# Hosted phase 2: the decisions it needs from the owner

Written 2026-11-30 by the hosted lead, at the end of phase 1. Nothing here is built. Each question
lists the options, a recommendation, what it costs and what could go wrong.

Sources: DESIGN.md §17 (phase 2, decided by HOSTED-DESIGN with measurements), USERS-ORGS-AUTH.md
(users, orgs and auth: a design only), MEASUREMENTS.md §p2 and phase 1's own numbers
(STATUS.md, the soaks). Where DESIGN.md already recommends something, I say so. **The owner has
not ruled on any of it**, so every row is still open.

Two constraints from phase 1 shape most answers:

- **The hosted crates use no async runtime and no new third-party crates without asking**,
  and kernel/ uses none at all. Postgres, TLS, password hashing and WebAuthn would each be the
  first crate of its kind on a hosted path. That decision is Q0.
- **LOCAL stays exactly as fast** (DESIGN §7, B5). None of the options below adds work to a
  LOCAL edit, and every phase keeps the speed gate's lines.

## Q0. Dependencies: what phase 2 may pull in

Phase 2 needs a Postgres driver, password hashing (Argon2id), WebAuthn signature checks
(P-256/Ed25519, COSE), SHA-256, random tokens and, unless something is put in front of the
server, TLS.

| option | cost | risk |
|---|---|---|
| A. Allow a short, named list of crates on the server only, never in kernel/ or the app's LOCAL path: `postgres` (it runs tokio inside; the API stays blocking), `argon2`, `p256`/`ed25519-dalek`, `sha2`, `getrandom`. TLS stays outside the process (Q3) | small; maintained, audited code | the server binary links a runtime it doesn't use directly; each crate is a supply-chain dependency (pin them, `cargo deny`, review updates) |
| B. Write our own: the Postgres wire protocol with SCRAM-SHA-256, plus SHA-256, HMAC and Argon2 | about 2–4 weeks before any feature; nothing new to vet | home-made crypto. Argon2 and the signature checks are where bugs become breaches |
| C. A sidecar does the crypto (an auth service in another language) and forge-server stays crate-free | another service to deploy and secure | two codebases, and the trust boundary sits between them |

**Recommendation: A**, with the list written into the repo's dependency policy. Writing our own
crypto (B) is the one choice here I would argue against outright.

## Q1. Accounts and identity

| option | cost | risk |
|---|---|---|
| A. **Our own accounts**: passkeys first, email + password (≥ 15 characters when it is the only factor, Argon2id), "Sign in with Google / Microsoft" (OIDC). Accounts are keyed by (issuer, subject), never by email (USERS-ORGS-AUTH §0 rows 1–3) | phase A of that plan, **L** (1–2 months): accounts, sessions, desktop sign-in through the system browser (code + PKCE, loopback redirect, keychain) | we hold password hashes, so we must handle breaches, resets and account recovery |
| B. **Federated only** (Google, Microsoft, GitHub). No passwords | about half of A | excludes people without those accounts; outages and policy changes at the provider become ours |
| C. **A hosted identity provider** (Auth0, Clerk, Cognito and the like) | about 2 weeks of integration; then a per-user monthly fee | prices at scale and lock-in. MCP needs our own OAuth resource server either way (USERS-ORGS-AUTH row 4) |

**Recommendation: A**, built in this order: passkeys and OIDC first, passwords last. Enterprise SSO
(SAML, SCIM) waits for a customer who asks (phase C there).

**Decide:** whether passwords are offered at all, and the session length: 12 h absolute is
proposed for long CAD sessions, against OWASP's 4–8 h example.

## Q2. Sharing and permissions

| option | cost | risk |
|---|---|---|
| A. **Per-project roles** (viewer, commenter, editor, admin). Documents inherit them and may grant more, never less. **View-only links**. Orgs and teams come later (USERS-ORGS-AUTH §2, phases A and B) | **M**; the role is checked inside the fenced append, +0.15 ms p50 per commit (measured) | the fewest knobs: a customer wanting per-document denials is told "restricted project" |
| B. A as well as **edit links**, as Figma has | small | a leaked URL becomes a write credential |
| C. Per-document ACLs with denials | **M+** | "who can see this?" gets hard to answer and to audit; no product checked has it |

**Recommendation: A.** **Decide:** whether orgs and teams are in the first release or wait for
the first team customer, and whether a viewer may export (an org policy, defaulting to yes).

## Q3. TLS and the deployment target

| option | cost | risk |
|---|---|---|
| A. **Caddy in front of each server** (automatic ACME certificates, WebSocket passthrough), on VMs (systemd), in one region | ~0 code; about 50 µs of crypto per handshake | one more process per machine; a reconnect storm is a Caddy problem, not ours (fine at ≈ 20k handshakes/s per core) |
| B. A cloud load balancer (ALB) terminates TLS | $16/month plus LCUs | it cannot route a connection to the server that owns a document, so routing must still be the protocol's `Redirect` |
| C. TLS inside forge-server (rustls) | needs Q0-A plus `rustls`, `ring` and the like; certificate renewal written by us | more code on the server's hottest path |
| D. Kubernetes | weeks of platform work | overkill for a handful of sequencer processes; stateful routing fights the service model |

**Recommendation: A**, one region (us-east), with the server's own `Redirect` routing and
leases (DESIGN §17.5). **Decide:** the cloud (AWS or GCP; the prices in §17.7 are AWS's), the
region, and whether EU data residency is needed at launch.

## Q4. Storage

| option | cost | risk |
|---|---|---|
| A. **Postgres 16+**: one database for accounts, projects, ops, snapshots and jobs. A fenced append (`head_seq = seq − 1` and role ≥ editor, in one statement), a unique (doc, client, op id) index for retries, ops never deleted (DESIGN §17.1) | `PgStore` behind the existing `Store` trait, **M**; managed HA (RDS Multi-AZ) ≈ $246 of a ≈ $320/month minimum | managed failover pauses edits for 60–120 s (edits wait as pending; none lost). Replication must be **synchronous**: async lost 1 acked op in 920 in a measured run, and a lost op's seq gets reused, which is silent divergence |
| B. FoundationDB | measured (MEASUREMENTS §p2): fast appends | another system to run; accounts and permissions still need a relational store |
| C. Keep the file log, with a replicated filesystem | none now | no fence between two writers after a failover; no queries for accounts and sharing |
| D. SQLite per server (with Litestream) | small | one writer machine per database; failover means restoring |

**Recommendation: A**, managed, with a synchronous standby. **Decide:** managed versus
self-run Postgres. Self-run fails over in seconds rather than 60–120 s, but someone has to
operate it.

Retention of op history is also the owner's: ops are kept for ever at ~0.3 GB per million ops.
Should a deleted project's history be kept for N days and then purged?

## Q5. Compute workers

Heavy results (a machine model's import, a bend simulation, CAM toolpaths) could be computed
once and shared, keyed by SHA-256(kind, inputs, kernel id). That is valid for every client of
that kernel, because builds are bit-identical (the determinism gate).

| option | cost | risk |
|---|---|---|
| A. **A jobs table in Postgres** (`FOR UPDATE SKIP LOCKED`, leases, NOTIFY), workers on spot VMs, results in R2 (no egress fee) | **M**; ~$0.00008 for a VF-2 import once, then a download for everyone | spot interruptions (leases retry); R2 is a second provider |
| B. Clients compute everything (phase 1's model) | 0 | every collaborator pays every heavy build; the browser on a slow machine waits |
| C. A queue service (SQS, Pub/Sub) | small | another system; dedup of equal requests must be built anyway |

**Recommendation: A**, but only after accounts, sharing and Postgres. Geometry stays on the
clients (DESIGN §3); workers only take results that are slow and shared. **Decide:** whether CAM
results, which are not bit-identical across platforms (the earlier ruling), may be cached and
shared at all. I recommend yes, with the result labelled with the platform that made it.

## Q6. Self-hosted versus our service

| option | cost | risk |
|---|---|---|
| A. **Our service first**; the server stays open source and runnable on one machine (today's phase 1, plus Postgres) | the service's operations: on-call, backups, restore drills | customers who can't send CAD to a cloud (defence, regulated industries) wait |
| B. **Self-hosted first** (a packaged forge-server with Postgres, their own TLS and identity provider) | packaging, upgrade paths, support for installs we can't see | phase 2's operational learning happens on customers' machines; support load |
| C. Both from the start | both costs | the design must make every operational choice twice |

**Recommendation: A**, keeping the self-hosted path working the whole time: the same binary, a
Postgres URL and an OIDC issuer as configuration. A packaged release follows once the service
is stable. **Decide:** whether self-hosting is a paid product, a free one, or "source available,
unsupported".

## Q7. Offline and long divergence

Today a served part is **read-only until its server first answers**: the no-edit-before-Welcome
rule, the M5 review's fix for edits landing on the wrong name. While connected, edits made
during a drop are kept and resent; pending ops survive closing the app (`.pending`).

| option | cost | risk |
|---|---|---|
| A. **Keep phase 1's rule.** Offline edits only for a part opened while connected; a long divergence is a git branch (forge-history) merged as text | 0 | someone opening a served part on a plane can't edit it |
| B. **Offline from a cold open**: keep on disk the base seq the local text corresponds to (with the hash mark), so ops made offline carry their real base (DESIGN §4.2, phase 4) | **S–M** | must never guess a base: the base has to be checked against the server's history on reconnect, or the op refused |
| C. A + B, plus a **refusal list on reconnect**: every offline op refused at rebase shown with its typed error and fixes, for the user to resolve | **M** | the UI must make a long list of refusals bearable |

**Recommendation: B first, then C.** Hand edits on disk (today they pause syncing) stay phase 4
(SetText ops or an ingest step).

## Q8. Presence and cursors

Nothing is built. The transport (WebSocket) carries it cheaply. DESIGN §4.1 relies on presence
cues to keep people out of each other's features, the way Onshape does.

| option | cost | risk |
|---|---|---|
| A. **Who is here** (avatars on the document) and **which feature each person has open** (a dialog or selection), throttled to a few messages a second, never logged | **S**; a `Presence` message that is never stored | privacy: viewers via links are shown as anonymous |
| B. A, plus **live 3D cursors and camera** | **M**; ~10–30 messages a second per person, fan-out O(n²) per document | bandwidth; distraction; little value in CAD compared with "Ada is editing boss" |
| C. Nothing | 0 | concurrent edits to the same feature collide more often (they are still resolved: last writer wins, renames conflict) |

**Recommendation: A**. B waits until users ask for it.

## Q9. Capacity that affects pricing

Measured (phase 1, 4 vCPU, loopback):

- about 0.6–0.8 ms of server CPU per committed op, so one 2-vCPU server commits about 2,400
  ops/s;
- about 1.2 MB of memory per hot document (5 MB at the high-water mark), about 210 KB idle;
- in the 50-minute soak and this phase's soak (STATUS.md), memory stayed flat once each document's
  in-memory log reached its cap.

The cost floor is the database: about $320/month for a minimal HA deployment, three quarters of
it Postgres and its standby. At a guessed 1 op per active editor per minute, one server handles
~140,000 concurrently active editors. **The real op rate is unknown**, and so is the compute load
of shared jobs.

| option | cost | risk |
|---|---|---|
| A. **Per seat**, with projects, documents and versions unmetered and compute jobs within a fair-use cap | simple to explain | heavy compute users (CAM, machine imports) are subsidised |
| B. Per seat, with compute metered (worker-seconds) | metering and billing code | users count the cost of each heavy job |
| C. Free for small teams (≤ N editors, ≤ M private projects); paid for orgs, SSO and audit | marketing cost | the free tier's database load grows with no revenue |

**Recommendation:** decide after a **beta that measures the op rate and the job load per active
editor**. Until then: per seat, compute under fair use, SSO and audit on the top plan (where
every vendor checked puts them). **Decide:** whether there is a free tier, and the beta's size and
length.

## Summary: the decisions, in the order phase 2 needs them

1. Q0: the dependency list for the server (Postgres driver, Argon2, signatures).
2. Q4: managed Postgres with a synchronous standby, or self-run.
3. Q3: the cloud, the region, and whether EU residency is needed at launch.
4. Q1: passkeys and OIDC first; passwords at all; the session length.
5. Q2: project roles and view-only links; orgs and teams now or later.
6. Q6: our service first, self-hostable throughout; how self-hosting is licensed.
7. Q7: offline editing from a cold open (B) in phase 2 or later.
8. Q8: presence A.
9. Q5: compute workers after the above; whether CAM results are shared.
10. Q9: pricing after a beta measures the op and job rates.
