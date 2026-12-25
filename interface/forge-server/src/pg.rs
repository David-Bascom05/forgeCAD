//! Postgres (research/hosted/DESIGN.md §17.1, §17.10): the document store and the accounts, in
//! one self-run database on the server's machine (`--db postgres://...`). One connection, shared
//! (a self-hosted server's load is far below what one connection serves; DESIGN §17.7).
//!
//! - **ops are never deleted**; a snapshot is a row beside them (compaction writes one);
//! - **one writer per document**: an append commits only if the document's `head_seq` is the
//!   entry's seq − 1, in the same transaction as the insert (a stale or second sequencer's append
//!   matches no row and fails);
//! - **retries exact for ever**: `unique (doc, client, op_id)` on `ops`.
//!
//! The schema is created at start if missing (idempotent).

use crate::accounts::{Account, Db, Invite, Passkey, SiteRole, Token, TokenKind};
use forge_sync::{Entry, Snapshot, Store};
use postgres::{Client, NoTls};
use std::io;
use std::sync::{Arc, Mutex};

const SCHEMA: &str = "
create table if not exists forge_documents (
  path text primary key,
  head_seq bigint not null default 0
);
create table if not exists forge_ops (
  doc text not null references forge_documents(path),
  seq bigint not null,
  client text not null,
  op_id bigint not null,
  entry text not null,
  primary key (doc, seq),
  unique (doc, client, op_id)
);
create table if not exists forge_snapshots (
  doc text not null references forge_documents(path),
  seq bigint not null,
  text text not null,
  seen text not null,
  refused text not null,
  primary key (doc, seq)
);
create table if not exists forge_accounts (
  id bigserial primary key,
  name text not null,
  role text not null,
  phc text,
  created bigint not null,
  disabled boolean not null default false
);
create unique index if not exists forge_accounts_name on forge_accounts (lower(name));
create table if not exists forge_tokens (
  id bigserial primary key,
  sha bytea not null unique,
  account bigint not null references forge_accounts(id) on delete cascade,
  kind text not null,
  label text not null,
  created bigint not null,
  expires bigint,
  last_seen bigint not null
);
create table if not exists forge_sharing (
  id int primary key check (id = 1),
  model text not null
);
create table if not exists forge_audit (
  seq bigint primary key,
  at bigint not null,
  actor text not null,
  action text not null,
  target text not null,
  detail text not null,
  prev text not null,
  hash text not null
);
create table if not exists forge_passkeys (
  id bigserial primary key,
  account bigint not null references forge_accounts(id) on delete cascade,
  cred bytea not null unique,
  alg bigint not null,
  key bytea not null,
  count bigint not null,
  label text not null,
  created bigint not null
);
alter table forge_accounts add column if not exists display text;
alter table forge_tokens add column if not exists addr text not null default '';
create table if not exists forge_invites (
  id bigserial primary key,
  sha bytea not null unique,
  name text not null,
  role text not null,
  teams text not null,
  grants text not null,
  by_account bigint not null,
  created bigint not null,
  expires bigint not null
);
";

pub struct Pg {
    client: Mutex<Client>,
}

impl std::fmt::Debug for Pg {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Pg")
    }
}

fn ioe(e: postgres::Error) -> io::Error {
    if e.code() == Some(&postgres::error::SqlState::UNIQUE_VIOLATION) {
        return io::Error::new(io::ErrorKind::AlreadyExists, "that name or key is taken");
    }
    io::Error::other(e.to_string())
}

/// Connects to `url` (a `postgres://` URL; the server's own machine, so no TLS to it) and makes
/// the schema if it is missing.
pub fn connect(url: &str) -> Result<Arc<Pg>, String> {
    let mut c = Client::connect(url, NoTls).map_err(|e| format!("postgres: {e}"))?;
    c.batch_execute(SCHEMA)
        .map_err(|e| format!("postgres schema: {e}"))?;
    Ok(Arc::new(Pg {
        client: Mutex::new(c),
    }))
}

/// Sharing kept in Postgres, beside the accounts.
pub fn share_db(pg: Arc<Pg>) -> Box<dyn crate::sharing::ShareDb> {
    Box::new(PgShareDb(pg))
}

/// Accounts kept in Postgres.
pub fn accounts(url: &str) -> Result<crate::accounts::Accounts, String> {
    Ok(crate::accounts::Accounts::new(Box::new(PgDb(connect(url)?))))
}

impl Pg {
    fn c(&self) -> std::sync::MutexGuard<'_, Client> {
        self.client.lock().unwrap_or_else(|e| e.into_inner())
    }
}

fn pairs3(v: &[(String, u64, u64)]) -> String {
    forge_sync::wire::write(&forge_agent::json::Json::Arr(
        v.iter()
            .map(|(c, a, b)| {
                forge_agent::json::Json::Arr(vec![c.as_str().into(), (*a as f64).into(), (*b as f64).into()])
            })
            .collect(),
    ))
}

fn pairs2(v: &[(String, u64)]) -> String {
    forge_sync::wire::write(&forge_agent::json::Json::Arr(
        v.iter()
            .map(|(c, a)| forge_agent::json::Json::Arr(vec![c.as_str().into(), (*a as f64).into()]))
            .collect(),
    ))
}

fn unpairs(t: &str) -> Option<Vec<Vec<forge_agent::json::Json>>> {
    let j = forge_sync::wire::read(t).ok()?;
    crate::util::arr(&j)?
        .iter()
        .map(|x| crate::util::arr(x).map(<[_]>::to_vec))
        .collect()
}

fn entry_of(t: &str) -> io::Result<Entry> {
    forge_sync::wire::read(t)
        .ok()
        .and_then(|j| forge_sync::wire::entry_from(&j))
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "a stored entry does not read"))
}

/// The document store in Postgres.
pub struct PgStore(pub Arc<Pg>);

impl Store for PgStore {
    fn latest_snapshot(&mut self, doc: &str) -> io::Result<Option<Snapshot>> {
        let row = self
            .0
            .c()
            .query_opt(
                "select seq, text, seen, refused from forge_snapshots where doc = $1 order by seq desc limit 1",
                &[&doc],
            )
            .map_err(ioe)?;
        let Some(r) = row else { return Ok(None) };
        let bad = || io::Error::new(io::ErrorKind::InvalidData, "a stored snapshot does not read");
        let seen = unpairs(r.get::<_, &str>(2))
            .ok_or_else(bad)?
            .into_iter()
            .map(|x| {
                Some((
                    x.first()?.str()?.to_string(),
                    x.get(1)?.num()? as u64,
                    x.get(2)?.num()? as u64,
                ))
            })
            .collect::<Option<_>>()
            .ok_or_else(bad)?;
        let refused = unpairs(r.get::<_, &str>(3))
            .ok_or_else(bad)?
            .into_iter()
            .map(|x| Some((x.first()?.str()?.to_string(), x.get(1)?.num()? as u64)))
            .collect::<Option<_>>()
            .ok_or_else(bad)?;
        Ok(Some(Snapshot {
            seq: r.get::<_, i64>(0) as u64,
            text: r.get(1),
            seen,
            refused,
        }))
    }

    fn read_since(&mut self, doc: &str, seq: u64) -> io::Result<Vec<Entry>> {
        self.0
            .c()
            .query(
                "select entry from forge_ops where doc = $1 and seq > $2 order by seq",
                &[&doc, &(seq as i64)],
            )
            .map_err(ioe)?
            .iter()
            .map(|r| entry_of(r.get(0)))
            .collect()
    }

    fn create(&mut self, doc: &str, text: &str) -> io::Result<()> {
        let mut c = self.0.c();
        let mut t = c.transaction().map_err(ioe)?;
        t.execute(
            "insert into forge_documents (path, head_seq) values ($1, 0)",
            &[&doc],
        )
        .map_err(ioe)?;
        t.execute(
            "insert into forge_snapshots (doc, seq, text, seen, refused) values ($1, 0, $2, '[]', '[]')",
            &[&doc, &text],
        )
        .map_err(ioe)?;
        t.commit().map_err(ioe)
    }

    fn append(&mut self, doc: &str, e: &Entry) -> io::Result<()> {
        let mut c = self.0.c();
        let mut t = c.transaction().map_err(ioe)?;
        // the fence: only the writer at head_seq = seq - 1 moves it
        let moved = t
            .execute(
                "update forge_documents set head_seq = $2::bigint where path = $1 and head_seq = $2::bigint - 1",
                &[&doc, &(e.seq as i64)],
            )
            .map_err(ioe)?;
        if moved != 1 {
            return Err(io::Error::other(format!(
                "{doc}: seq {} is not the next (another writer, or a stale one)",
                e.seq
            )));
        }
        let text = forge_sync::wire::write(&forge_sync::wire::entry_json(e));
        t.execute(
            "insert into forge_ops (doc, seq, client, op_id, entry) values ($1, $2, $3, $4, $5)",
            &[&doc, &(e.seq as i64), &e.client, &(e.id as i64), &text],
        )
        .map_err(ioe)?;
        t.commit().map_err(ioe)
    }

    fn compact(&mut self, doc: &str, snap: &Snapshot) -> io::Result<()> {
        // a snapshot row; the ops stay (never deleted)
        self.0
            .c()
            .execute(
                "insert into forge_snapshots (doc, seq, text, seen, refused) values ($1, $2, $3, $4, $5) \
                 on conflict (doc, seq) do nothing",
                &[
                    &doc,
                    &(snap.seq as i64),
                    &snap.text,
                    &pairs3(&snap.seen),
                    &pairs2(&snap.refused),
                ],
            )
            .map_err(ioe)?;
        Ok(())
    }

    fn read_range(&mut self, doc: &str, after: u64, upto: u64) -> io::Result<Option<Vec<Entry>>> {
        let rows = self
            .0
            .c()
            .query(
                "select entry from forge_ops where doc = $1 and seq > $2 and seq <= $3 order by seq",
                &[&doc, &(after as i64), &(upto as i64)],
            )
            .map_err(ioe)?;
        rows.iter()
            .map(|r| entry_of(r.get(0)))
            .collect::<io::Result<Vec<_>>>()
            .map(Some)
    }
}

/// Accounts in Postgres.
pub struct PgDb(pub Arc<Pg>);

fn account_row(r: &postgres::Row) -> io::Result<Account> {
    Ok(Account {
        id: r.get::<_, i64>("id") as u64,
        name: r.get("name"),
        role: SiteRole::parse(r.get("role")).ok_or_else(|| io::Error::other("a stored role"))?,
        phc: r.get("phc"),
        created: r.get::<_, i64>("created") as u64,
        disabled: r.get("disabled"),
        display: r.get("display"),
    })
}

fn token_row(r: &postgres::Row) -> io::Result<Token> {
    let sha: Vec<u8> = r.get("sha");
    Ok(Token {
        id: r.get::<_, i64>("id") as u64,
        sha: sha
            .try_into()
            .map_err(|_| io::Error::other("a stored token hash"))?,
        account: r.get::<_, i64>("account") as u64,
        kind: TokenKind::parse(r.get("kind")).ok_or_else(|| io::Error::other("a stored token kind"))?,
        label: r.get("label"),
        created: r.get::<_, i64>("created") as u64,
        expires: r.get::<_, Option<i64>>("expires").map(|e| e as u64),
        last_seen: r.get::<_, i64>("last_seen") as u64,
        addr: r.get("addr"),
    })
}

fn passkey_row(r: &postgres::Row) -> Passkey {
    Passkey {
        id: r.get::<_, i64>("id") as u64,
        account: r.get::<_, i64>("account") as u64,
        cred: r.get("cred"),
        alg: r.get("alg"),
        key: r.get("key"),
        count: r.get::<_, i64>("count") as u32,
        label: r.get("label"),
        created: r.get::<_, i64>("created") as u64,
    }
}

fn invite_row(r: &postgres::Row) -> io::Result<Invite> {
    use forge_agent::json::Json;
    let bad = || io::Error::new(io::ErrorKind::InvalidData, "a bad invite row");
    let teams = forge_sync::wire::read(&r.get::<_, String>("teams")).map_err(|_| bad())?;
    let grants = forge_sync::wire::read(&r.get::<_, String>("grants")).map_err(|_| bad())?;
    let sha: Vec<u8> = r.get("sha");
    Ok(Invite {
        id: r.get::<_, i64>("id") as u64,
        sha: sha.try_into().map_err(|_| bad())?,
        name: r.get("name"),
        role: SiteRole::parse(&r.get::<_, String>("role")).ok_or_else(bad)?,
        teams: crate::util::arr(&teams)
            .ok_or_else(bad)?
            .iter()
            .map(|t| t.num().map(|x| x as u64).ok_or_else(bad))
            .collect::<io::Result<_>>()?,
        grants: crate::util::arr(&grants)
            .ok_or_else(bad)?
            .iter()
            .map(|g| {
                let scope = g.get("scope").and_then(Json::str).ok_or_else(bad)?;
                let role = g
                    .get("role")
                    .and_then(Json::str)
                    .and_then(crate::sharing::Role::parse)
                    .ok_or_else(bad)?;
                Ok((scope.to_string(), role))
            })
            .collect::<io::Result<_>>()?,
        by: r.get::<_, i64>("by_account") as u64,
        created: r.get::<_, i64>("created") as u64,
        expires: r.get::<_, i64>("expires") as u64,
    })
}

impl Db for PgDb {
    fn list_accounts(&mut self) -> io::Result<Vec<Account>> {
        self.0
            .c()
            .query("select * from forge_accounts order by id", &[])
            .map_err(ioe)?
            .iter()
            .map(account_row)
            .collect()
    }
    fn account(&mut self, id: u64) -> io::Result<Option<Account>> {
        self.0
            .c()
            .query_opt("select * from forge_accounts where id = $1", &[&(id as i64)])
            .map_err(ioe)?
            .as_ref()
            .map(account_row)
            .transpose()
    }
    fn account_by_name(&mut self, name: &str) -> io::Result<Option<Account>> {
        self.0
            .c()
            .query_opt(
                "select * from forge_accounts where lower(name) = lower($1)",
                &[&name],
            )
            .map_err(ioe)?
            .as_ref()
            .map(account_row)
            .transpose()
    }
    fn insert_account(&mut self, a: &Account) -> io::Result<u64> {
        let r = self
            .0
            .c()
            .query_one(
                "insert into forge_accounts (name, role, phc, created, disabled, display) \
                 values ($1, $2, $3, $4, $5, $6) returning id",
                &[
                    &a.name,
                    &a.role.word(),
                    &a.phc,
                    &(a.created as i64),
                    &a.disabled,
                    &a.display,
                ],
            )
            .map_err(ioe)?;
        Ok(r.get::<_, i64>(0) as u64)
    }
    fn update_account(&mut self, a: &Account) -> io::Result<()> {
        self.0
            .c()
            .execute(
                "update forge_accounts set name = $2, role = $3, phc = $4, disabled = $5, display = $6 \
                 where id = $1",
                &[
                    &(a.id as i64),
                    &a.name,
                    &a.role.word(),
                    &a.phc,
                    &a.disabled,
                    &a.display,
                ],
            )
            .map_err(ioe)?;
        Ok(())
    }
    fn insert_token(&mut self, t: &Token) -> io::Result<u64> {
        let r = self
            .0
            .c()
            .query_one(
                "insert into forge_tokens (sha, account, kind, label, created, expires, last_seen, addr) \
                 values ($1, $2, $3, $4, $5, $6, $7, $8) returning id",
                &[
                    &t.sha.as_slice(),
                    &(t.account as i64),
                    &t.kind.word(),
                    &t.label,
                    &(t.created as i64),
                    &t.expires.map(|e| e as i64),
                    &(t.last_seen as i64),
                    &t.addr,
                ],
            )
            .map_err(ioe)?;
        Ok(r.get::<_, i64>(0) as u64)
    }
    fn token(&mut self, sha: &[u8; 32]) -> io::Result<Option<Token>> {
        self.0
            .c()
            .query_opt("select * from forge_tokens where sha = $1", &[&sha.as_slice()])
            .map_err(ioe)?
            .as_ref()
            .map(token_row)
            .transpose()
    }
    fn tokens_of(&mut self, account: u64) -> io::Result<Vec<Token>> {
        self.0
            .c()
            .query(
                "select * from forge_tokens where account = $1 order by id",
                &[&(account as i64)],
            )
            .map_err(ioe)?
            .iter()
            .map(token_row)
            .collect()
    }
    fn delete_token(&mut self, id: u64) -> io::Result<()> {
        self.0
            .c()
            .execute("delete from forge_tokens where id = $1", &[&(id as i64)])
            .map_err(ioe)?;
        Ok(())
    }
    fn delete_tokens_of(&mut self, account: u64, kind: Option<TokenKind>) -> io::Result<()> {
        match kind {
            Some(k) => self.0.c().execute(
                "delete from forge_tokens where account = $1 and kind = $2",
                &[&(account as i64), &k.word()],
            ),
            None => self.0.c().execute(
                "delete from forge_tokens where account = $1",
                &[&(account as i64)],
            ),
        }
        .map_err(ioe)?;
        Ok(())
    }
    fn touch_token(&mut self, id: u64, at: u64) -> io::Result<()> {
        self.0
            .c()
            .execute(
                "update forge_tokens set last_seen = $2 where id = $1",
                &[&(id as i64), &(at as i64)],
            )
            .map_err(ioe)?;
        Ok(())
    }
    fn insert_passkey(&mut self, p: &Passkey) -> io::Result<u64> {
        let r = self
            .0
            .c()
            .query_one(
                "insert into forge_passkeys (account, cred, alg, key, count, label, created) \
                 values ($1, $2, $3, $4, $5, $6, $7) returning id",
                &[
                    &(p.account as i64),
                    &p.cred,
                    &p.alg,
                    &p.key,
                    &(p.count as i64),
                    &p.label,
                    &(p.created as i64),
                ],
            )
            .map_err(ioe)?;
        Ok(r.get::<_, i64>(0) as u64)
    }
    fn passkey_by_cred(&mut self, cred: &[u8]) -> io::Result<Option<Passkey>> {
        Ok(self
            .0
            .c()
            .query_opt("select * from forge_passkeys where cred = $1", &[&cred])
            .map_err(ioe)?
            .as_ref()
            .map(passkey_row))
    }
    fn passkeys_of(&mut self, account: u64) -> io::Result<Vec<Passkey>> {
        Ok(self
            .0
            .c()
            .query(
                "select * from forge_passkeys where account = $1 order by id",
                &[&(account as i64)],
            )
            .map_err(ioe)?
            .iter()
            .map(passkey_row)
            .collect())
    }
    fn update_passkey_count(&mut self, id: u64, count: u32) -> io::Result<()> {
        self.0
            .c()
            .execute(
                "update forge_passkeys set count = $2 where id = $1",
                &[&(id as i64), &(count as i64)],
            )
            .map_err(ioe)?;
        Ok(())
    }
    fn delete_passkey(&mut self, id: u64) -> io::Result<()> {
        self.0
            .c()
            .execute("delete from forge_passkeys where id = $1", &[&(id as i64)])
            .map_err(ioe)?;
        Ok(())
    }
    fn delete_account(&mut self, id: u64) -> io::Result<()> {
        // (its tokens and passkeys go with it: `on delete cascade`)
        self.0
            .c()
            .execute("delete from forge_accounts where id = $1", &[&(id as i64)])
            .map_err(ioe)?;
        Ok(())
    }
    fn insert_invite(&mut self, i: &Invite) -> io::Result<u64> {
        use forge_agent::json::Json;
        let teams = forge_sync::wire::write(&Json::Arr(
            i.teams.iter().map(|t| Json::from(*t as f64)).collect(),
        ));
        let grants = forge_sync::wire::write(&Json::Arr(
            i.grants
                .iter()
                .map(|(scope, role)| {
                    Json::obj(vec![
                        ("scope", scope.as_str().into()),
                        ("role", role.word().into()),
                    ])
                })
                .collect(),
        ));
        let cols = "sha, name, role, teams, grants, by_account, created, expires";
        let vals: [&(dyn postgres::types::ToSql + Sync); 8] = [
            &i.sha.as_slice(),
            &i.name,
            &i.role.word(),
            &teams,
            &grants,
            &(i.by as i64),
            &(i.created as i64),
            &(i.expires as i64),
        ];
        let r = if i.id == 0 {
            self.0.c().query_one(
                &format!("insert into forge_invites ({cols}) values ($1, $2, $3, $4, $5, $6, $7, $8) returning id"),
                &vals,
            )
        } else {
            // a restored invite keeps its id
            let id = i.id as i64;
            let mut all = vals.to_vec();
            all.push(&id);
            self.0.c().query_one(
                &format!(
                    "insert into forge_invites ({cols}, id) values ($1, $2, $3, $4, $5, $6, $7, $8, $9) returning id"
                ),
                &all,
            )
        }
        .map_err(ioe)?;
        Ok(r.get::<_, i64>(0) as u64)
    }
    fn invites(&mut self) -> io::Result<Vec<Invite>> {
        self.0
            .c()
            .query("select * from forge_invites order by id", &[])
            .map_err(ioe)?
            .iter()
            .map(invite_row)
            .collect()
    }
    fn delete_invite(&mut self, id: u64) -> io::Result<bool> {
        let n = self
            .0
            .c()
            .execute("delete from forge_invites where id = $1", &[&(id as i64)])
            .map_err(ioe)?;
        Ok(n > 0)
    }
}

/// Sharing and the audit log in Postgres.
pub struct PgShareDb(pub Arc<Pg>);

fn audit_row(r: &postgres::Row) -> crate::sharing::Audit {
    crate::sharing::Audit {
        seq: r.get::<_, i64>("seq") as u64,
        at: r.get::<_, i64>("at") as u64,
        actor: r.get("actor"),
        action: r.get("action"),
        target: r.get("target"),
        detail: r.get("detail"),
        prev: r.get("prev"),
        hash: r.get("hash"),
    }
}

impl crate::sharing::ShareDb for PgShareDb {
    fn load(&mut self) -> io::Result<crate::sharing::Model> {
        match self
            .0
            .c()
            .query_opt("select model from forge_sharing where id = 1", &[])
            .map_err(ioe)?
        {
            None => Ok(Default::default()),
            Some(r) => forge_sync::wire::read(r.get::<_, &str>(0))
                .ok()
                .as_ref()
                .and_then(crate::sharing::model_from)
                .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "the stored sharing model")),
        }
    }
    fn save(&mut self, m: &crate::sharing::Model) -> io::Result<()> {
        let t = forge_sync::wire::write(&crate::sharing::model_json(m));
        self.0
            .c()
            .execute(
                "insert into forge_sharing (id, model) values (1, $1) on conflict (id) do update set model = $1",
                &[&t],
            )
            .map_err(ioe)?;
        Ok(())
    }
    fn audit_tail(&mut self) -> io::Result<Option<crate::sharing::Audit>> {
        Ok(self
            .0
            .c()
            .query_opt("select * from forge_audit order by seq desc limit 1", &[])
            .map_err(ioe)?
            .as_ref()
            .map(audit_row))
    }
    fn audit_append(&mut self, a: &crate::sharing::Audit) -> io::Result<()> {
        self.0
            .c()
            .execute(
                "insert into forge_audit (seq, at, actor, action, target, detail, prev, hash) \
                 values ($1, $2, $3, $4, $5, $6, $7, $8)",
                &[
                    &(a.seq as i64),
                    &(a.at as i64),
                    &a.actor,
                    &a.action,
                    &a.target,
                    &a.detail,
                    &a.prev,
                    &a.hash,
                ],
            )
            .map_err(ioe)?;
        Ok(())
    }
    fn audit_read(&mut self, after: u64, limit: usize) -> io::Result<Vec<crate::sharing::Audit>> {
        Ok(self
            .0
            .c()
            .query(
                "select * from forge_audit where seq > $1 order by seq limit $2",
                &[&(after as i64), &(limit.min(i64::MAX as usize) as i64)],
            )
            .map_err(ioe)?
            .iter()
            .map(audit_row)
            .collect())
    }
}
