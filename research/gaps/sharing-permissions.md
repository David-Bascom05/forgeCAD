# Sharing repositories and release permissions: design note (for the owner; nothing built)

**Status: proposal only.** By the brief, nothing in this note is built until the owner agrees.
It is to be discussed with the hosted worker (session_01Q19LzvxrMuTgULMb8VHw7i), whose phase 2
covers accounts and the hosted server.

## What exists (main `51b35d07`)

**forge-server, phase 1** (docs/hosted.md):
- One process per project folder, on loopback.
- Dev tokens `--user ada:TOKEN`, compared in constant time.
- No TLS; `--insecure-lan` for a demo.
- Named versions and checkpoints are forge-history commits in the folder's git.

**Remotes.** The client side is `.forgecad/remote.toml` (the project names a remote) plus the
user's own `remotes.toml` (url, token from env, the folders the remote may serve).

**Releases** (`interface/forge-lang/src/release.rs`):
- `release(file, reason, approver, ..)` needs a reason and a build with no errors.
- It writes STEP/PDF/BOM under `releases/<folder>/<rev>`.
- `approver` is a free string. Nothing checks who may release.

**Authorship.** Every op carries the token's author name. There are no roles.

The design says: **who** may see a project, **who** may change it, and **who** may release it,
and how each of the three is proved.

## Proposal

### A. Sharing a repository

1. **The unit of sharing is a project**: one git repository. That is what forge-history already
   versions and what forge-server already serves. Sharing a single file is not offered, because
   a part's references (`part`, `use`, `import`) cross files.
2. **Members and roles** are per project:

   | Role | See | Edit live | Create version | Release | Manage members |
   |---|---|---|---|---|---|
   | Viewer | ✓ | | | | |
   | Editor | ✓ | ✓ | ✓ | | |
   | Approver | ✓ | ✓ | ✓ | ✓ (by policy, below) | |
   | Owner | ✓ | ✓ | ✓ | ✓ | ✓ |

3. **Where the membership lives**: a server-side file, `PROJECT/.forgecad/server/members.toml`.
   It is never in the shared git tree, so a clone does not carry other people's identities.
   Phase 1's `--user` flags become the bootstrap owner.
4. **Accounts** (phase 2, hosted worker's call). The server keeps an account per person: a stable
   id and a display name, with an email only if the owner wants one. Sign-in is one of:
   - (a) a passkey/WebAuthn;
   - (b) an SSO provider;
   - (c) per-device tokens minted by an owner.

   The client never stores a password. `remotes.toml` keeps its `token_env` indirection.
5. **TLS required** off loopback. `--insecure-lan` stays a demo flag that says so.
6. **Invites**: an owner makes a single-use invite (role + expiry). Redeeming it binds an account.
   Removing a member revokes their tokens at once; open sessions are closed.
7. **Clones and offline work**: a member with Editor or above can `git clone` over the server's
   smart-HTTP endpoint with their token, and push to their own branches (`refs/heads/<account>/…`).
   Merging into the main line goes through the branch-and-merge flow (PLAN.md 7e).
8. **Audit**: every accepted op, version, release and membership change is appended to the
   server's log with its account id. The log is shown in the app's Versions tab.

### B. Release permissions

1. A **release policy** per project, kept server-side alongside the members:

   ```
   [release]
   approvers = ["role:approver", "acct:…"]   # who may approve
   two_person = true                          # the approver is not the last editor
   require = ["build_ok", "dfm_ok", "drawings_current"]
   ```

2. `release()` stays the one entry point. On a served project the server runs it, not the client.
   - It takes the approver from the signed-in account, not a typed string.
   - It checks the policy (role, two-person rule, `require` list).
   - It tags the release commit `forgecad/r/<path>/<rev>`, signed with the server's key.
   - A refusal is typed: `NotApprover`, `SameAsAuthor`, `RequirementFailed{which}`. Where a fix
     exists, it comes with it: "ask an Approver", "request review from X".
3. **Released revisions are immutable.** The server refuses a push that moves a release tag. A
   change after release needs a new revision, which starts a new row in the drawing revision table
   (PLAN.md 5e `rev_table(from: history)`).
4. **Local, unserved projects keep today's behaviour.** There is no account; `approver` is the
   person's name and is recorded as unverified. So nothing that works today stops working.

## Questions for the owner

1. Sign-in: passkeys, SSO (which providers), owner-minted device tokens, or several?
2. Is a hosted multi-tenant service in scope, or only self-hosted `forge-server`?
3. The roles above: enough, or are per-folder permissions needed (e.g. a supplier sees
   `purchased/` only)?
4. Two-person release by default, or opt-in per project?
5. Should releases be signed with a server key, with members' own keys (commit signing), or both?
6. Should membership be visible in the shared repository (e.g. a public `MEMBERS` list) or stay
   server-side only (proposed)?
