//! Accounts, sessions and tokens (research/hosted/DESIGN.md §17.10, the owner's rulings).
//!
//! - **Passwords**: Argon2id, m = 19 MiB, t = 2, p = 1 (OWASP), at most [`HASHING`] at once.
//!   Policy: 15 to 128 characters (NIST SP 800-63B rev 4 for a password that is the only factor),
//!   not a known breached password (a bundled list, `data/breached-15plus.txt`), not the account's
//!   name, not one character repeated. No composition rules, no expiry.
//! - **Sessions**: a 256-bit random token, 12 h absolute; the server keeps only its SHA-256.
//! - **Device tokens**: minted by an account for itself, or by an owner or admin for another, for
//!   scripts, CI and the desktop; named, revocable, with an optional expiry; also stored as SHA-256.
//! - **Display name**: an account's own, shown beside its fixed name (1-64 characters, no control
//!   characters).
//! - **Reset**: no email service, so an owner or admin makes a one-time reset code (1 h) and hands
//!   it over; using it sets a new password and ends every session of that account.
//! - **Passkeys** (optional): see `webauthn.rs`.
//!
//! Sign-in failures are throttled per account and per address. Every failure says the same thing,
//! so a name cannot be told to exist. Storage is behind [`Db`]: a JSON file for development
//! ([`FileDb`]) or Postgres (`pg.rs`).

use crate::util::{b64url, hex, now_s, random_bytes, sha256};
use forge_agent::json::Json;
use std::collections::{HashMap, HashSet};
use std::io;
use std::path::PathBuf;
use std::sync::{Condvar, Mutex};
use std::time::{Duration, Instant};

pub const MIN_PASSWORD: usize = 15;
pub const MAX_PASSWORD: usize = 128;
pub const SESSION_SECS: u64 = 12 * 3600;
pub const RESET_SECS: u64 = 3600;
/// Argon2id hashes running at once (19 MiB each).
pub const HASHING: usize = 4;
/// Failures before a pause: per account, per address, in [`FAIL_WINDOW`].
pub const FAILS_PER_ACCOUNT: u32 = 5;
pub const FAILS_PER_ADDRESS: u32 = 20;
pub const FAIL_WINDOW: Duration = Duration::from_secs(15 * 60);

const BREACHED: &str = include_str!("../data/breached-15plus.txt");

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SiteRole {
    Member,
    Admin,
    Owner,
}

impl SiteRole {
    pub fn word(self) -> &'static str {
        match self {
            SiteRole::Member => "member",
            SiteRole::Admin => "admin",
            SiteRole::Owner => "owner",
        }
    }
    pub fn parse(s: &str) -> Option<SiteRole> {
        Some(match s {
            "member" => SiteRole::Member,
            "admin" => SiteRole::Admin,
            "owner" => SiteRole::Owner,
            _ => return None,
        })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Account {
    pub id: u64,
    /// The sign-in and author name: 1-64 letters, digits, `_ . -`.
    pub name: String,
    pub role: SiteRole,
    /// The Argon2id PHC string; None: no password (passkeys or device tokens only).
    pub phc: Option<String>,
    pub created: u64,
    pub disabled: bool,
    /// The name the account shows (its own choice), if it set one.
    pub display: Option<String>,
}

/// The most characters a display name has.
pub const MAX_DISPLAY: usize = 64;

/// A display name as kept (trimmed), or why it may not be one.
pub fn display_ok(d: &str) -> Result<String, String> {
    let t = d.trim();
    let n = t.chars().count();
    if n == 0 || n > MAX_DISPLAY {
        return Err(format!("a display name is 1-{MAX_DISPLAY} characters"));
    }
    if t.chars().any(char::is_control) {
        return Err("a display name has no control characters".into());
    }
    Ok(t.to_string())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TokenKind {
    Session,
    Device,
    Reset,
}

impl TokenKind {
    pub fn word(self) -> &'static str {
        match self {
            TokenKind::Session => "session",
            TokenKind::Device => "device",
            TokenKind::Reset => "reset",
        }
    }
    pub fn parse(s: &str) -> Option<TokenKind> {
        Some(match s {
            "session" => TokenKind::Session,
            "device" => TokenKind::Device,
            "reset" => TokenKind::Reset,
            _ => return None,
        })
    }
    fn prefix(self) -> &'static str {
        match self {
            TokenKind::Session => "fgs_",
            TokenKind::Device => "fgd_",
            TokenKind::Reset => "fgr_",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Token {
    pub id: u64,
    pub sha: [u8; 32],
    pub account: u64,
    pub kind: TokenKind,
    /// A device token's name ("ci", "laptop"); a session's client ("browser", "desktop").
    pub label: String,
    pub created: u64,
    pub expires: Option<u64>,
    /// When it was last used (updated at most once a minute).
    pub last_seen: u64,
    /// The address it was made from (a session's sign-in; "" when not known).
    pub addr: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Passkey {
    pub id: u64,
    pub account: u64,
    /// The credential id the authenticator gave.
    pub cred: Vec<u8>,
    /// COSE algorithm: -7 ES256 (key: SEC1 uncompressed point) or -8 EdDSA (key: 32 bytes).
    pub alg: i64,
    pub key: Vec<u8>,
    pub count: u32,
    pub label: String,
    pub created: u64,
}

/// An invite (research/hosted/HOME.md §5): an account to be made when someone uses its one-time
/// code, with the site role, teams and grants it will have. The code is kept as its SHA-256 only,
/// as a reset code is; it is single use and expires.
#[derive(Clone, Debug, PartialEq)]
pub struct Invite {
    pub id: u64,
    pub sha: [u8; 32],
    /// The account's name (refused at invite time when it is taken, and again on acceptance).
    pub name: String,
    pub role: SiteRole,
    /// Team ids it joins.
    pub teams: Vec<u64>,
    /// (scope, role) grants it gets.
    pub grants: Vec<(String, crate::sharing::Role)>,
    /// The account that made it.
    pub by: u64,
    pub created: u64,
    pub expires: u64,
}

/// Where accounts live. Every method is one durable change or one read.
pub trait Db: Send {
    fn list_accounts(&mut self) -> io::Result<Vec<Account>>;
    fn account(&mut self, id: u64) -> io::Result<Option<Account>>;
    fn account_by_name(&mut self, name: &str) -> io::Result<Option<Account>>;
    /// Inserts (its id is assigned) and returns the id; a taken name is `AlreadyExists`.
    fn insert_account(&mut self, a: &Account) -> io::Result<u64>;
    fn update_account(&mut self, a: &Account) -> io::Result<()>;
    fn insert_token(&mut self, t: &Token) -> io::Result<u64>;
    fn token(&mut self, sha: &[u8; 32]) -> io::Result<Option<Token>>;
    fn tokens_of(&mut self, account: u64) -> io::Result<Vec<Token>>;
    fn delete_token(&mut self, id: u64) -> io::Result<()>;
    /// Every token of `account` of `kind` (all kinds if None) deleted.
    fn delete_tokens_of(&mut self, account: u64, kind: Option<TokenKind>) -> io::Result<()>;
    fn touch_token(&mut self, id: u64, at: u64) -> io::Result<()>;
    fn insert_passkey(&mut self, p: &Passkey) -> io::Result<u64>;
    fn passkey_by_cred(&mut self, cred: &[u8]) -> io::Result<Option<Passkey>>;
    fn passkeys_of(&mut self, account: u64) -> io::Result<Vec<Passkey>>;
    fn update_passkey_count(&mut self, id: u64, count: u32) -> io::Result<()>;
    fn delete_passkey(&mut self, id: u64) -> io::Result<()>;
    /// An account removed with its tokens and passkeys (only to undo an acceptance whose grants
    /// could not be applied: accounts are disabled, never deleted, otherwise).
    fn delete_account(&mut self, id: u64) -> io::Result<()>;
    /// Inserts (its id is assigned, unless it carries one: a restored invite) and returns the id.
    fn insert_invite(&mut self, i: &Invite) -> io::Result<u64>;
    fn invites(&mut self) -> io::Result<Vec<Invite>>;
    /// Removes an invite; whether it was there (two acceptances of one code: one wins).
    fn delete_invite(&mut self, id: u64) -> io::Result<bool>;
}

/// Who a request or a connection is.
#[derive(Clone, Debug, PartialEq)]
pub struct Principal {
    pub account: u64,
    pub name: String,
    pub role: SiteRole,
    pub via: TokenKind,
    pub token: u64,
}

#[derive(Debug, PartialEq)]
pub enum AuthError {
    /// Wrong name or password, an unknown or expired token: one answer for all.
    Denied,
    /// Too many failures: try again in this many seconds.
    Throttled(u64),
    /// Not allowed for this principal's role.
    Forbidden(&'static str),
    /// A password the policy refuses, a name not allowed, a name taken: said.
    Invalid(String),
    Store(String),
}

impl AuthError {
    pub fn text(&self) -> String {
        match self {
            AuthError::Denied => "the name or password is wrong, or the sign-in has ended".into(),
            AuthError::Throttled(s) => format!("too many attempts: try again in {s} s"),
            AuthError::Forbidden(why) => (*why).into(),
            AuthError::Invalid(why) => why.clone(),
            AuthError::Store(why) => format!("the account store failed: {why}"),
        }
    }
    pub fn status(&self) -> u16 {
        match self {
            AuthError::Denied => 401,
            AuthError::Throttled(_) => 429,
            AuthError::Forbidden(_) => 403,
            AuthError::Invalid(_) => 400,
            AuthError::Store(_) => 500,
        }
    }
}

fn store(e: io::Error) -> AuthError {
    if e.kind() == io::ErrorKind::AlreadyExists {
        return AuthError::Invalid(e.to_string());
    }
    AuthError::Store(e.to_string())
}

/// A name an account may have: 1-64 ASCII letters, digits, `_ . -`, starting with a letter or
/// digit (it is also the author name ops are committed under).
pub fn name_ok(n: &str) -> bool {
    !n.is_empty()
        && n.len() <= 64
        && n.as_bytes()[0].is_ascii_alphanumeric()
        && n.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_.-".contains(&b))
}

/// Why `password` may not be used for account `name`, if it may not.
pub fn password_problem(name: &str, password: &str) -> Option<String> {
    let n = password.chars().count();
    if n < MIN_PASSWORD {
        return Some(format!(
            "a password has at least {MIN_PASSWORD} characters (this one has {n})"
        ));
    }
    if n > MAX_PASSWORD {
        return Some(format!("a password has at most {MAX_PASSWORD} characters"));
    }
    let lower = password.to_lowercase();
    if breached().contains(password) || breached().contains(lower.as_str()) {
        return Some("this password is on a list of passwords from data breaches: choose another".into());
    }
    if name.len() >= 3 && lower.contains(&name.to_lowercase()) {
        return Some("a password may not contain the account's name".into());
    }
    let mut cs = password.chars();
    let first = cs.next();
    if cs.all(|c| Some(c) == first) {
        return Some("a password may not be one character repeated".into());
    }
    None
}

fn breached() -> &'static HashSet<&'static str> {
    static SET: std::sync::OnceLock<HashSet<&'static str>> = std::sync::OnceLock::new();
    SET.get_or_init(|| BREACHED.lines().filter(|l| !l.is_empty()).collect())
}

fn argon() -> argon2::Argon2<'static> {
    argon2::Argon2::new(
        argon2::Algorithm::Argon2id,
        argon2::Version::V0x13,
        argon2::Params::new(19 * 1024, 2, 1, None).expect("OWASP's parameters"),
    )
}

/// A bounded number of Argon2id runs at once (memory: 19 MiB each).
struct Gate {
    busy: Mutex<usize>,
    freed: Condvar,
}

impl Gate {
    fn run<T>(&self, f: impl FnOnce() -> T) -> T {
        let mut b = self.busy.lock().unwrap_or_else(|e| e.into_inner());
        while *b >= HASHING {
            b = self.freed.wait(b).unwrap_or_else(|e| e.into_inner());
        }
        *b += 1;
        drop(b);
        let r = f();
        *self.busy.lock().unwrap_or_else(|e| e.into_inner()) -= 1;
        self.freed.notify_one();
        r
    }
}

pub fn hash_password(password: &str) -> String {
    use argon2::PasswordHasher;
    let salt = random_bytes::<16>();
    argon()
        .hash_password_with_salt(password.as_bytes(), &salt)
        .expect("argon2 with valid parameters")
        .to_string()
}

pub fn verify_password(phc: &str, password: &str) -> bool {
    use argon2::PasswordVerifier;
    let Ok(h) = argon2::PasswordHash::new(phc) else {
        return false;
    };
    argon().verify_password(password.as_bytes(), &h).is_ok()
}

/// A dummy hash, verified when the name is unknown, so an unknown name costs what a known one
/// does (no timing answer to "does this account exist").
fn dummy_phc() -> &'static str {
    static D: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    D.get_or_init(|| hash_password("not a password anyone has, made at start"))
}

/// A new secret of `kind` and the SHA-256 the server keeps of it.
pub fn new_secret(kind: TokenKind) -> (String, [u8; 32]) {
    let t = format!("{}{}", kind.prefix(), b64url(&random_bytes::<32>()));
    let h = sha256(t.as_bytes());
    (t, h)
}

#[derive(Default)]
struct Fails {
    /// key → (count in the window, the window's start)
    by: HashMap<String, (u32, Instant)>,
}

impl Fails {
    fn wait(&self, key: &str, cap: u32) -> Option<u64> {
        let (n, t0) = self.by.get(key)?;
        let left = FAIL_WINDOW.saturating_sub(t0.elapsed());
        (*n >= cap && !left.is_zero()).then(|| left.as_secs().max(1))
    }
    fn fail(&mut self, key: &str) {
        let e = self.by.entry(key.into()).or_insert((0, Instant::now()));
        if e.1.elapsed() > FAIL_WINDOW {
            *e = (0, Instant::now());
        }
        e.0 += 1;
    }
    fn clear(&mut self, key: &str) {
        self.by.remove(key);
    }
}

pub struct Accounts {
    /// Passkey ceremonies in flight (webauthn.rs).
    pub challenges: crate::webauthn::Challenges,
    db: Mutex<Box<dyn Db>>,
    gate: Gate,
    fails: Mutex<Fails>,
}

impl std::fmt::Debug for Accounts {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Accounts")
    }
}

impl Accounts {
    pub fn new(db: Box<dyn Db>) -> Accounts {
        Accounts {
            challenges: Default::default(),
            db: Mutex::new(db),
            gate: Gate {
                busy: Mutex::new(0),
                freed: Condvar::new(),
            },
            fails: Mutex::new(Fails::default()),
        }
    }

    fn db(&self) -> std::sync::MutexGuard<'_, Box<dyn Db>> {
        self.db.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn is_empty(&self) -> Result<bool, AuthError> {
        Ok(self.db().list_accounts().map_err(store)?.is_empty())
    }

    /// The first account, an owner, made from the command line (`forge-server DIR user add`).
    /// Refused once any account exists.
    pub fn bootstrap(&self, name: &str, password: &str) -> Result<Account, AuthError> {
        if !self.is_empty()? {
            return Err(AuthError::Forbidden(
                "there are accounts already: an owner adds the next",
            ));
        }
        self.insert(name, SiteRole::Owner, Some(password))
    }

    fn insert(&self, name: &str, role: SiteRole, password: Option<&str>) -> Result<Account, AuthError> {
        if !name_ok(name) {
            return Err(AuthError::Invalid(
                "a name is 1-64 letters, digits, _ . -, starting with a letter or digit".into(),
            ));
        }
        if let Some(p) = password
            && let Some(why) = password_problem(name, p)
        {
            return Err(AuthError::Invalid(why));
        }
        let phc = password.map(|p| self.gate.run(|| hash_password(p)));
        let mut a = Account {
            id: 0,
            name: name.into(),
            role,
            phc,
            created: now_s(),
            disabled: false,
            display: None,
        };
        a.id = self.db().insert_account(&a).map_err(store)?;
        Ok(a)
    }

    /// An owner or admin adds an account. Only an owner adds an owner or an admin. With no
    /// password the account signs in only after a reset code (returned) sets one.
    pub fn create(
        &self,
        by: &Principal,
        name: &str,
        role: SiteRole,
        password: Option<&str>,
    ) -> Result<(Account, Option<String>), AuthError> {
        if by.role < SiteRole::Admin {
            return Err(AuthError::Forbidden("only an owner or admin adds accounts"));
        }
        if role > SiteRole::Member && by.role < SiteRole::Owner {
            return Err(AuthError::Forbidden("only an owner adds an owner or admin"));
        }
        let a = self.insert(name, role, password)?;
        let code = match password {
            Some(_) => None,
            None => Some(self.issue(
                a.id,
                TokenKind::Reset,
                "set the first password",
                Some(RESET_SECS),
                "",
            )?),
        };
        Ok((a, code))
    }

    fn issue(
        &self,
        account: u64,
        kind: TokenKind,
        label: &str,
        secs: Option<u64>,
        addr: &str,
    ) -> Result<String, AuthError> {
        let (secret, sha) = new_secret(kind);
        let now = now_s();
        self.db()
            .insert_token(&Token {
                id: 0,
                sha,
                account,
                kind,
                label: label.chars().take(64).collect(),
                created: now,
                expires: secs.map(|s| now + s),
                last_seen: now,
                addr: addr.chars().take(64).collect(),
            })
            .map_err(store)?;
        Ok(secret)
    }

    /// A password sign-in from `addr`: a 12 h session token, and who it is.
    pub fn sign_in(
        &self,
        name: &str,
        password: &str,
        addr: &str,
        client: &str,
    ) -> Result<(String, Principal), AuthError> {
        let (ka, kip) = (format!("a:{}", name.to_lowercase()), format!("ip:{addr}"));
        {
            let f = self.fails.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(s) = f
                .wait(&ka, FAILS_PER_ACCOUNT)
                .or_else(|| f.wait(&kip, FAILS_PER_ADDRESS))
            {
                return Err(AuthError::Throttled(s));
            }
        }
        let a = self.db().account_by_name(name).map_err(store)?;
        let ok = match a.as_ref().and_then(|a| a.phc.clone()) {
            Some(phc) => self.gate.run(|| verify_password(&phc, password)),
            None => {
                self.gate.run(|| verify_password(dummy_phc(), password));
                false
            }
        };
        let a = match a {
            Some(a) if ok && !a.disabled => a,
            _ => {
                let mut f = self.fails.lock().unwrap_or_else(|e| e.into_inner());
                f.fail(&ka);
                f.fail(&kip);
                return Err(AuthError::Denied);
            }
        };
        self.fails.lock().unwrap_or_else(|e| e.into_inner()).clear(&ka);
        self.session_for(&a, client, addr)
    }

    /// A session for an account already proved (a password above, or a passkey).
    pub fn session_for(
        &self,
        a: &Account,
        client: &str,
        addr: &str,
    ) -> Result<(String, Principal), AuthError> {
        let secret = self.issue(a.id, TokenKind::Session, client, Some(SESSION_SECS), addr)?;
        let p = self.verify(&secret)?;
        Ok((secret, p))
    }

    /// Who `secret` (a session or device token) is. A reset code is not a sign-in.
    pub fn verify(&self, secret: &str) -> Result<Principal, AuthError> {
        if !(secret.starts_with("fgs_") || secret.starts_with("fgd_")) || secret.len() > 128 {
            return Err(AuthError::Denied);
        }
        let sha = sha256(secret.as_bytes());
        let mut db = self.db();
        let t = db.token(&sha).map_err(store)?.ok_or(AuthError::Denied)?;
        let now = now_s();
        if t.kind == TokenKind::Reset || t.expires.is_some_and(|e| e <= now) {
            return Err(AuthError::Denied);
        }
        let a = db.account(t.account).map_err(store)?.ok_or(AuthError::Denied)?;
        if a.disabled {
            return Err(AuthError::Denied);
        }
        if now.saturating_sub(t.last_seen) >= 60 {
            let _ = db.touch_token(t.id, now);
        }
        Ok(Principal {
            account: a.id,
            name: a.name,
            role: a.role,
            via: t.kind,
            token: t.id,
        })
    }

    pub fn sign_out(&self, p: &Principal) -> Result<(), AuthError> {
        self.db().delete_token(p.token).map_err(store)
    }

    /// A device token for `account` (scripts, CI, the desktop), minted by that account itself or
    /// by an owner or admin; `days`: its lifetime.
    pub fn mint_device(
        &self,
        by: &Principal,
        account: &str,
        label: &str,
        days: Option<u64>,
    ) -> Result<String, AuthError> {
        let a = self.named(account)?;
        if a.id != by.account {
            if by.role < SiteRole::Admin {
                return Err(AuthError::Forbidden(
                    "only an owner or admin mints another account's device tokens",
                ));
            }
            if a.role > by.role {
                return Err(AuthError::Forbidden(
                    "a device token for an owner is minted by an owner",
                ));
            }
        }
        self.issue(a.id, TokenKind::Device, label, days.map(|d| d * 86400), "")
    }

    /// The signed-in account sets its own display name; returns it as kept.
    pub fn set_display(&self, p: &Principal, display: &str) -> Result<String, AuthError> {
        let d = display_ok(display).map_err(AuthError::Invalid)?;
        let mut db = self.db();
        let mut a = db.account(p.account).map_err(store)?.ok_or(AuthError::Denied)?;
        a.display = Some(d.clone());
        db.update_account(&a).map_err(store)?;
        Ok(d)
    }

    /// A token revoked: by its account, or by an owner or admin.
    pub fn revoke(&self, by: &Principal, token: u64, account: u64) -> Result<(), AuthError> {
        if by.account != account && by.role < SiteRole::Admin {
            return Err(AuthError::Forbidden(
                "only an owner or admin revokes another account's tokens",
            ));
        }
        let mut db = self.db();
        if !db
            .tokens_of(account)
            .map_err(store)?
            .iter()
            .any(|t| t.id == token)
        {
            return Err(AuthError::Invalid("no such token".into()));
        }
        db.delete_token(token).map_err(store)
    }

    pub fn tokens_of(&self, by: &Principal, account: &str) -> Result<Vec<Token>, AuthError> {
        let a = self.named(account)?;
        if by.account != a.id && by.role < SiteRole::Admin {
            return Err(AuthError::Forbidden(
                "only an owner or admin sees another account's tokens",
            ));
        }
        let mut ts = self.db().tokens_of(a.id).map_err(store)?;
        ts.retain(|t| t.kind != TokenKind::Reset);
        Ok(ts)
    }

    fn named(&self, name: &str) -> Result<Account, AuthError> {
        self.db()
            .account_by_name(name)
            .map_err(store)?
            .ok_or_else(|| AuthError::Invalid(format!("no account {name}")))
    }

    pub fn list(&self, by: &Principal) -> Result<Vec<Account>, AuthError> {
        if by.role < SiteRole::Admin {
            return Err(AuthError::Forbidden("only an owner or admin lists accounts"));
        }
        self.db().list_accounts().map_err(store)
    }

    pub fn account(&self, id: u64) -> Result<Option<Account>, AuthError> {
        self.db().account(id).map_err(store)
    }

    /// An owner or admin makes a one-time reset code for `account` (1 h), to hand over in
    /// person or by the team's own channel (there is no email service).
    pub fn reset_code(&self, by: &Principal, account: &str) -> Result<String, AuthError> {
        if by.role < SiteRole::Admin {
            return Err(AuthError::Forbidden("only an owner or admin resets a password"));
        }
        let a = self.named(account)?;
        if a.role > by.role {
            return Err(AuthError::Forbidden("an owner's password is reset by an owner"));
        }
        self.issue(a.id, TokenKind::Reset, "reset", Some(RESET_SECS), "")
    }

    /// A reset code used: the new password set, every session and the code ended.
    pub fn reset(&self, code: &str, password: &str) -> Result<Account, AuthError> {
        let sha = sha256(code.as_bytes());
        let t = self.db().token(&sha).map_err(store)?;
        let t = match t {
            Some(t) if t.kind == TokenKind::Reset && t.expires.is_none_or(|e| e > now_s()) => t,
            _ => return Err(AuthError::Denied),
        };
        let mut a = self
            .db()
            .account(t.account)
            .map_err(store)?
            .ok_or(AuthError::Denied)?;
        if let Some(why) = password_problem(&a.name, password) {
            return Err(AuthError::Invalid(why));
        }
        a.phc = Some(self.gate.run(|| hash_password(password)));
        let mut db = self.db();
        db.update_account(&a).map_err(store)?;
        db.delete_tokens_of(a.id, Some(TokenKind::Session))
            .map_err(store)?;
        db.delete_tokens_of(a.id, Some(TokenKind::Reset)).map_err(store)?;
        Ok(a)
    }

    /// The signed-in account changes its own password (the old one proved); its other sessions
    /// end.
    pub fn change_password(&self, p: &Principal, old: &str, new: &str) -> Result<(), AuthError> {
        let mut a = self
            .db()
            .account(p.account)
            .map_err(store)?
            .ok_or(AuthError::Denied)?;
        let ok = a
            .phc
            .as_deref()
            .is_some_and(|phc| self.gate.run(|| verify_password(phc, old)));
        if !ok {
            return Err(AuthError::Denied);
        }
        if let Some(why) = password_problem(&a.name, new) {
            return Err(AuthError::Invalid(why));
        }
        a.phc = Some(self.gate.run(|| hash_password(new)));
        let mut db = self.db();
        db.update_account(&a).map_err(store)?;
        for t in db.tokens_of(a.id).map_err(store)? {
            if t.kind == TokenKind::Session && t.id != p.token {
                db.delete_token(t.id).map_err(store)?;
            }
        }
        Ok(())
    }

    /// An owner or admin disables or enables an account (its sessions end on disable). An owner
    /// is changed by an owner only, and the last owner is never disabled.
    pub fn set_disabled(&self, by: &Principal, account: &str, disabled: bool) -> Result<(), AuthError> {
        if by.role < SiteRole::Admin {
            return Err(AuthError::Forbidden("only an owner or admin disables accounts"));
        }
        let mut a = self.named(account)?;
        if a.role > by.role {
            return Err(AuthError::Forbidden("an owner is changed by an owner"));
        }
        let mut db = self.db();
        if disabled && a.role == SiteRole::Owner {
            let owners = db
                .list_accounts()
                .map_err(store)?
                .iter()
                .filter(|x| x.role == SiteRole::Owner && !x.disabled)
                .count();
            if owners <= 1 {
                return Err(AuthError::Forbidden("the last owner cannot be disabled"));
            }
        }
        a.disabled = disabled;
        db.update_account(&a).map_err(store)?;
        if disabled {
            db.delete_tokens_of(a.id, None).map_err(store)?;
        }
        Ok(())
    }

    /// An owner or admin changes an account's site role (research/hosted/HOME.md §5, §9: an
    /// invite accepted, then its role set). A role above member is an owner's to give or take,
    /// as for accounts made directly; an owner is changed by an owner only, the last enabled
    /// owner never stops being one, and no one changes their own role. The account's sessions
    /// carry on: each request reads its role afresh.
    pub fn set_role(&self, by: &Principal, account: &str, role: SiteRole) -> Result<Account, AuthError> {
        if by.role < SiteRole::Admin {
            return Err(AuthError::Forbidden("only an owner or admin changes a role"));
        }
        let mut a = self.named(account)?;
        if a.id == by.account {
            return Err(AuthError::Forbidden("your own role is changed by another owner"));
        }
        if (a.role > SiteRole::Member || role > SiteRole::Member) && by.role < SiteRole::Owner {
            return Err(AuthError::Forbidden(
                "only an owner makes or unmakes an owner or admin",
            ));
        }
        let mut db = self.db();
        if a.role == SiteRole::Owner && role < SiteRole::Owner && !a.disabled {
            let owners = db
                .list_accounts()
                .map_err(store)?
                .iter()
                .filter(|x| x.role == SiteRole::Owner && !x.disabled)
                .count();
            if owners <= 1 {
                return Err(AuthError::Forbidden("the last owner stays an owner"));
            }
        }
        a.role = role;
        db.update_account(&a).map_err(store)?;
        Ok(a)
    }

    /// Passkeys: the store's own (webauthn.rs does the checks).
    pub fn passkeys_of(&self, account: u64) -> Result<Vec<Passkey>, AuthError> {
        self.db().passkeys_of(account).map_err(store)
    }
    pub fn add_passkey(&self, p: &Passkey) -> Result<u64, AuthError> {
        self.db().insert_passkey(p).map_err(store)
    }
    pub fn passkey_by_cred(&self, cred: &[u8]) -> Result<Option<Passkey>, AuthError> {
        self.db().passkey_by_cred(cred).map_err(store)
    }
    pub fn passkey_used(&self, id: u64, count: u32) -> Result<(), AuthError> {
        self.db().update_passkey_count(id, count).map_err(store)
    }
    pub fn remove_passkey(&self, by: &Principal, id: u64) -> Result<(), AuthError> {
        let mut db = self.db();
        let mine = db
            .passkeys_of(by.account)
            .map_err(store)?
            .iter()
            .any(|p| p.id == id);
        if !mine && by.role < SiteRole::Admin {
            return Err(AuthError::Forbidden(
                "only an owner or admin removes another account's passkey",
            ));
        }
        db.delete_passkey(id).map_err(store)
    }

    /// An invite kept (its policy is invites.rs's): the one-time code, shown once, and the invite
    /// as stored. A name taken by an account or by another pending invite is refused in words.
    pub fn invite_add(&self, mut i: Invite) -> Result<(String, Invite), AuthError> {
        if !name_ok(&i.name) {
            return Err(AuthError::Invalid(
                "a name is 1-64 letters, digits, _ . -, starting with a letter or digit".into(),
            ));
        }
        let code = format!("{INVITE_PREFIX}{}", b64url(&random_bytes::<32>()));
        i.sha = sha256(code.as_bytes());
        let mut db = self.db();
        if db.account_by_name(&i.name).map_err(store)?.is_some() {
            return Err(AuthError::Invalid(format!(
                "The name {} is taken: choose another for this invite.",
                i.name
            )));
        }
        let now = now_s();
        if db
            .invites()
            .map_err(store)?
            .iter()
            .any(|x| x.expires > now && x.name.eq_ignore_ascii_case(&i.name))
        {
            return Err(AuthError::Invalid(format!(
                "There is an invite for {} already: revoke it first, or choose another name.",
                i.name
            )));
        }
        i.id = 0;
        i.id = db.insert_invite(&i).map_err(store)?;
        Ok((code, i))
    }

    /// The invites not yet used, expired ones dropped.
    pub fn invites(&self) -> Result<Vec<Invite>, AuthError> {
        let mut db = self.db();
        let now = now_s();
        let all = db.invites().map_err(store)?;
        for i in all.iter().filter(|i| i.expires <= now) {
            db.delete_invite(i.id).map_err(store)?;
        }
        Ok(all.into_iter().filter(|i| i.expires > now).collect())
    }

    /// An invite revoked (its code dies); whether it was pending.
    pub fn invite_revoke(&self, id: u64) -> Result<bool, AuthError> {
        self.db().delete_invite(id).map_err(store)
    }

    /// The pending invite a code is, else Denied (unknown, used, revoked or expired: one answer).
    pub fn invite_by_code(&self, code: &str) -> Result<Invite, AuthError> {
        if !code.starts_with(INVITE_PREFIX) || code.len() > 128 {
            return Err(AuthError::Denied);
        }
        let sha = sha256(code.as_bytes());
        let now = now_s();
        self.db()
            .invites()
            .map_err(store)?
            .into_iter()
            .find(|i| i.sha == sha && i.expires > now)
            .ok_or(AuthError::Denied)
    }

    /// An invite used: the password checked against the policy, then the invite removed (it is
    /// single use: a second acceptance finds it gone) and the account made with its site role.
    /// If the account cannot be made, the invite is put back.
    pub fn invite_take(&self, i: &Invite, password: &str) -> Result<Account, AuthError> {
        if let Some(why) = password_problem(&i.name, password) {
            return Err(AuthError::Invalid(why));
        }
        let phc = self.gate.run(|| hash_password(password));
        let mut db = self.db();
        if db.account_by_name(&i.name).map_err(store)?.is_some() {
            return Err(AuthError::Invalid(format!(
                "The name {} was taken since this invite was made: ask for a new invite.",
                i.name
            )));
        }
        if !db.delete_invite(i.id).map_err(store)? {
            return Err(AuthError::Denied);
        }
        let mut a = Account {
            id: 0,
            name: i.name.clone(),
            role: i.role,
            phc: Some(phc),
            created: now_s(),
            disabled: false,
            display: None,
        };
        match db.insert_account(&a) {
            Ok(id) => a.id = id,
            Err(e) => {
                let _ = db.insert_invite(i);
                return Err(store(e));
            }
        }
        Ok(a)
    }

    /// An acceptance undone (its teams and grants could not be applied): the account removed and
    /// the invite pending again, so nothing of it is left half done.
    pub fn invite_undo(&self, account: u64, i: &Invite) -> Result<(), AuthError> {
        let mut db = self.db();
        db.delete_account(account).map_err(store)?;
        db.insert_invite(i).map_err(store)?;
        Ok(())
    }
}

/// An invite code's prefix (never a sign-in: `verify` takes `fgs_` and `fgd_` only).
pub const INVITE_PREFIX: &str = "fgi_";

/// Accounts in one JSON file (development and tests), rewritten whole on every change, by a
/// rename (never half-written).
pub struct FileDb {
    path: PathBuf,
    accounts: Vec<Account>,
    tokens: Vec<Token>,
    passkeys: Vec<Passkey>,
    invites: Vec<Invite>,
    next: u64,
}

impl FileDb {
    pub fn open(path: PathBuf) -> io::Result<FileDb> {
        let mut db = FileDb {
            path,
            accounts: vec![],
            tokens: vec![],
            passkeys: vec![],
            invites: vec![],
            next: 1,
        };
        match std::fs::read_to_string(&db.path) {
            Ok(t) => db
                .load(&t)
                .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "accounts.json"))?,
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(e),
        }
        Ok(db)
    }

    fn load(&mut self, t: &str) -> Option<()> {
        let j = forge_sync::wire::read(t).ok()?;
        let n = |j: &Json, k: &str| j.get(k).and_then(Json::num).map(|x| x as u64);
        let s = |j: &Json, k: &str| j.get(k).and_then(Json::str).map(str::to_string);
        self.next = n(&j, "next")?;
        for a in crate::util::arr(j.get("accounts")?)? {
            self.accounts.push(Account {
                id: n(a, "id")?,
                name: s(a, "name")?,
                role: SiteRole::parse(&s(a, "role")?)?,
                phc: s(a, "phc"),
                created: n(a, "created")?,
                disabled: a.get("disabled").and_then(crate::util::boolean).unwrap_or(false),
                // (a file from before display names has none)
                display: s(a, "display"),
            });
        }
        for t in crate::util::arr(j.get("tokens")?)? {
            let sha = crate::util::unhex(&s(t, "sha")?)?;
            self.tokens.push(Token {
                id: n(t, "id")?,
                sha: sha.try_into().ok()?,
                account: n(t, "account")?,
                kind: TokenKind::parse(&s(t, "kind")?)?,
                label: s(t, "label")?,
                created: n(t, "created")?,
                expires: n(t, "expires"),
                last_seen: n(t, "last_seen")?,
                addr: s(t, "addr").unwrap_or_default(),
            });
        }
        for p in crate::util::arr(j.get("passkeys")?)? {
            self.passkeys.push(Passkey {
                id: n(p, "id")?,
                account: n(p, "account")?,
                cred: crate::util::unhex(&s(p, "cred")?)?,
                alg: p.get("alg")?.num()? as i64,
                key: crate::util::unhex(&s(p, "key")?)?,
                count: n(p, "count")? as u32,
                label: s(p, "label")?,
                created: n(p, "created")?,
            });
        }
        // (a file from before invites has none)
        if let Some(is) = j.get("invites") {
            for i in crate::util::arr(is)? {
                let mut teams = vec![];
                for t in crate::util::arr(i.get("teams")?)? {
                    teams.push(t.num()? as u64);
                }
                let mut grants = vec![];
                for g in crate::util::arr(i.get("grants")?)? {
                    grants.push((s(g, "scope")?, crate::sharing::Role::parse(&s(g, "role")?)?));
                }
                self.invites.push(Invite {
                    id: n(i, "id")?,
                    sha: crate::util::unhex(&s(i, "sha")?)?.try_into().ok()?,
                    name: s(i, "name")?,
                    role: SiteRole::parse(&s(i, "role")?)?,
                    teams,
                    grants,
                    by: n(i, "by")?,
                    created: n(i, "created")?,
                    expires: n(i, "expires")?,
                });
            }
        }
        Some(())
    }

    fn save(&self) -> io::Result<()> {
        let num = |x: u64| Json::from(x as f64);
        let j = Json::obj(vec![
            ("next", num(self.next)),
            (
                "accounts",
                Json::Arr(
                    self.accounts
                        .iter()
                        .map(|a| {
                            Json::obj(vec![
                                ("id", num(a.id)),
                                ("name", a.name.as_str().into()),
                                ("role", a.role.word().into()),
                                ("phc", a.phc.as_deref().map_or(Json::Null, Json::from)),
                                ("created", num(a.created)),
                                ("disabled", a.disabled.into()),
                                ("display", a.display.as_deref().map_or(Json::Null, Json::from)),
                            ])
                        })
                        .collect(),
                ),
            ),
            (
                "tokens",
                Json::Arr(
                    self.tokens
                        .iter()
                        .map(|t| {
                            Json::obj(vec![
                                ("id", num(t.id)),
                                ("sha", hex(&t.sha).into()),
                                ("account", num(t.account)),
                                ("kind", t.kind.word().into()),
                                ("label", t.label.as_str().into()),
                                ("created", num(t.created)),
                                ("expires", t.expires.map_or(Json::Null, num)),
                                ("last_seen", num(t.last_seen)),
                                ("addr", t.addr.as_str().into()),
                            ])
                        })
                        .collect(),
                ),
            ),
            (
                "passkeys",
                Json::Arr(
                    self.passkeys
                        .iter()
                        .map(|p| {
                            Json::obj(vec![
                                ("id", num(p.id)),
                                ("account", num(p.account)),
                                ("cred", hex(&p.cred).into()),
                                ("alg", Json::from(p.alg as f64)),
                                ("key", hex(&p.key).into()),
                                ("count", num(p.count as u64)),
                                ("label", p.label.as_str().into()),
                                ("created", num(p.created)),
                            ])
                        })
                        .collect(),
                ),
            ),
            (
                "invites",
                Json::Arr(self.invites.iter().map(invite_json).collect()),
            ),
        ]);
        if let Some(d) = self.path.parent() {
            std::fs::create_dir_all(d)?;
        }
        let tmp = self.path.with_extension("json.tmp");
        std::fs::write(&tmp, forge_sync::wire::write(&j))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600))?;
        }
        std::fs::rename(&tmp, &self.path)
    }

    fn id(&mut self) -> u64 {
        self.next += 1;
        self.next - 1
    }
}

impl Db for FileDb {
    fn list_accounts(&mut self) -> io::Result<Vec<Account>> {
        Ok(self.accounts.clone())
    }
    fn account(&mut self, id: u64) -> io::Result<Option<Account>> {
        Ok(self.accounts.iter().find(|a| a.id == id).cloned())
    }
    fn account_by_name(&mut self, name: &str) -> io::Result<Option<Account>> {
        Ok(self
            .accounts
            .iter()
            .find(|a| a.name.eq_ignore_ascii_case(name))
            .cloned())
    }
    fn insert_account(&mut self, a: &Account) -> io::Result<u64> {
        if self.accounts.iter().any(|x| x.name.eq_ignore_ascii_case(&a.name)) {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                format!("the name {} is taken", a.name),
            ));
        }
        let id = self.id();
        self.accounts.push(Account { id, ..a.clone() });
        self.save()?;
        Ok(id)
    }
    fn update_account(&mut self, a: &Account) -> io::Result<()> {
        if let Some(x) = self.accounts.iter_mut().find(|x| x.id == a.id) {
            *x = a.clone();
        }
        self.save()
    }
    fn insert_token(&mut self, t: &Token) -> io::Result<u64> {
        let id = self.id();
        self.tokens.push(Token { id, ..t.clone() });
        self.save()?;
        Ok(id)
    }
    fn token(&mut self, sha: &[u8; 32]) -> io::Result<Option<Token>> {
        Ok(self.tokens.iter().find(|t| &t.sha == sha).cloned())
    }
    fn tokens_of(&mut self, account: u64) -> io::Result<Vec<Token>> {
        Ok(self
            .tokens
            .iter()
            .filter(|t| t.account == account)
            .cloned()
            .collect())
    }
    fn delete_token(&mut self, id: u64) -> io::Result<()> {
        self.tokens.retain(|t| t.id != id);
        self.save()
    }
    fn delete_tokens_of(&mut self, account: u64, kind: Option<TokenKind>) -> io::Result<()> {
        self.tokens
            .retain(|t| !(t.account == account && kind.is_none_or(|k| k == t.kind)));
        self.save()
    }
    fn touch_token(&mut self, id: u64, at: u64) -> io::Result<()> {
        if let Some(t) = self.tokens.iter_mut().find(|t| t.id == id) {
            t.last_seen = at;
        }
        // (verify touches a token at most once a minute, so this writes at most that often)
        self.save()
    }
    fn insert_passkey(&mut self, p: &Passkey) -> io::Result<u64> {
        if self.passkeys.iter().any(|x| x.cred == p.cred) {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "this passkey is registered already",
            ));
        }
        let id = self.id();
        self.passkeys.push(Passkey { id, ..p.clone() });
        self.save()?;
        Ok(id)
    }
    fn passkey_by_cred(&mut self, cred: &[u8]) -> io::Result<Option<Passkey>> {
        Ok(self.passkeys.iter().find(|p| p.cred == cred).cloned())
    }
    fn passkeys_of(&mut self, account: u64) -> io::Result<Vec<Passkey>> {
        Ok(self
            .passkeys
            .iter()
            .filter(|p| p.account == account)
            .cloned()
            .collect())
    }
    fn update_passkey_count(&mut self, id: u64, count: u32) -> io::Result<()> {
        if let Some(p) = self.passkeys.iter_mut().find(|p| p.id == id) {
            p.count = count;
        }
        self.save()
    }
    fn delete_passkey(&mut self, id: u64) -> io::Result<()> {
        self.passkeys.retain(|p| p.id != id);
        self.save()
    }
    fn delete_account(&mut self, id: u64) -> io::Result<()> {
        self.accounts.retain(|a| a.id != id);
        self.tokens.retain(|t| t.account != id);
        self.passkeys.retain(|p| p.account != id);
        self.save()
    }
    fn insert_invite(&mut self, i: &Invite) -> io::Result<u64> {
        if self.invites.iter().any(|x| x.sha == i.sha) {
            return Err(io::Error::new(io::ErrorKind::AlreadyExists, "this invite exists"));
        }
        let id = if i.id == 0 { self.id() } else { i.id };
        self.invites.push(Invite { id, ..i.clone() });
        self.save()?;
        Ok(id)
    }
    fn invites(&mut self) -> io::Result<Vec<Invite>> {
        Ok(self.invites.clone())
    }
    fn delete_invite(&mut self, id: u64) -> io::Result<bool> {
        let n = self.invites.len();
        self.invites.retain(|i| i.id != id);
        if self.invites.len() == n {
            return Ok(false);
        }
        self.save()?;
        Ok(true)
    }
}

/// An invite as the file keeps it.
fn invite_json(i: &Invite) -> Json {
    let num = |x: u64| Json::from(x as f64);
    Json::obj(vec![
        ("id", num(i.id)),
        ("sha", hex(&i.sha).into()),
        ("name", i.name.as_str().into()),
        ("role", i.role.word().into()),
        ("teams", Json::Arr(i.teams.iter().map(|t| num(*t)).collect())),
        (
            "grants",
            Json::Arr(
                i.grants
                    .iter()
                    .map(|(scope, role)| {
                        Json::obj(vec![
                            ("scope", scope.as_str().into()),
                            ("role", role.word().into()),
                        ])
                    })
                    .collect(),
            ),
        ),
        ("by", num(i.by)),
        ("created", num(i.created)),
        ("expires", num(i.expires)),
    ])
}

// files, clocks and the CSPRNG as a server has them: not all in WASI (the wasm suite runs the
// workspace there)
#[cfg(all(test, not(target_os = "wasi")))]
mod tests {
    use super::*;

    fn accounts(tag: &str) -> (Accounts, PathBuf) {
        let p = std::env::temp_dir().join(format!("forge-accounts-{tag}-{}.json", std::process::id()));
        let _ = std::fs::remove_file(&p);
        (Accounts::new(Box::new(FileDb::open(p.clone()).unwrap())), p)
    }

    const GOOD: &str = "violet staircase under rain";

    #[test]
    fn the_password_policy() {
        assert!(password_problem("ada", "short one").is_some());
        assert!(password_problem("ada", &"x".repeat(129)).is_some());
        assert!(
            password_problem("ada", "aaaaaaaaaaaaaaaaaaaa").is_some(),
            "one character repeated"
        );
        assert!(
            password_problem("ada", "my name is ada lovelace").is_some(),
            "contains the name"
        );
        let breached = BREACHED
            .lines()
            .find(|l| l.len() >= MIN_PASSWORD && !l.is_empty())
            .unwrap();
        assert!(
            password_problem("zz", breached).is_some(),
            "a breached one: {breached}"
        );
        assert_eq!(password_problem("ada", GOOD), None);
    }

    #[test]
    fn bootstrap_sign_in_verify_sign_out_and_the_store_survives() {
        let (acc, path) = accounts("basic");
        let owner = acc.bootstrap("ada", GOOD).unwrap();
        assert_eq!(owner.role, SiteRole::Owner);
        assert!(acc.bootstrap("bo", GOOD).is_err(), "only the first account");
        assert_eq!(
            acc.sign_in("ada", "wrong password here!!", "1.2.3.4", "t"),
            Err(AuthError::Denied)
        );
        assert_eq!(
            acc.sign_in("nobody", GOOD, "1.2.3.4", "t"),
            Err(AuthError::Denied),
            "the same answer"
        );
        let (tok, p) = acc.sign_in("ADA", GOOD, "1.2.3.4", "browser").unwrap();
        assert!(tok.starts_with("fgs_"));
        assert_eq!(p.name, "ada");
        assert_eq!(acc.verify(&tok).unwrap().account, owner.id);
        // the file holds hashes, never the token
        let disk = std::fs::read_to_string(&path).unwrap();
        assert!(!disk.contains(&tok) && !disk.contains(GOOD));
        // a fresh process reads it back
        let again = Accounts::new(Box::new(FileDb::open(path.clone()).unwrap()));
        assert_eq!(again.verify(&tok).unwrap().name, "ada");
        acc.sign_out(&p).unwrap();
        assert_eq!(acc.verify(&tok), Err(AuthError::Denied));
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn roles_reset_codes_device_tokens_and_throttling() {
        let (acc, path) = accounts("roles");
        acc.bootstrap("ada", GOOD).unwrap();
        let (_, owner) = acc.sign_in("ada", GOOD, "a", "t").unwrap();
        // an account with no password gets a reset code to set its first one
        let (bo, code) = acc.create(&owner, "bo", SiteRole::Member, None).unwrap();
        let code = code.unwrap();
        assert!(acc.verify(&code).is_err(), "a reset code is not a sign-in");
        assert!(matches!(acc.reset(&code, "short"), Err(AuthError::Invalid(_))));
        acc.reset(&code, "a long walk by the harbour").unwrap();
        assert!(
            acc.reset(&code, "a long walk by the harbour").is_err(),
            "used once"
        );
        let (_, member) = acc.sign_in("bo", "a long walk by the harbour", "b", "t").unwrap();
        assert_eq!(member.account, bo.id);
        // a member adds nobody, mints nothing for another, resets nobody
        assert!(matches!(
            acc.create(&member, "cy", SiteRole::Member, Some(GOOD)),
            Err(AuthError::Forbidden(_))
        ));
        assert!(matches!(
            acc.mint_device(&member, "ada", "ci", None),
            Err(AuthError::Forbidden(_))
        ));
        // but mints its own
        let own = acc.mint_device(&member, "bo", "laptop", Some(7)).unwrap();
        assert_eq!(acc.verify(&own).unwrap().name, "bo");
        assert!(matches!(
            acc.reset_code(&member, "ada"),
            Err(AuthError::Forbidden(_))
        ));
        // the owner mints bo a device token: it signs in as bo until revoked
        let dev = acc.mint_device(&owner, "bo", "ci", Some(30)).unwrap();
        let d = acc.verify(&dev).unwrap();
        assert_eq!((d.name.as_str(), d.via), ("bo", TokenKind::Device));
        acc.revoke(&owner, d.token, bo.id).unwrap();
        assert!(acc.verify(&dev).is_err());
        // a reset ends every session of the account
        let (s1, _) = acc.sign_in("bo", "a long walk by the harbour", "b", "t").unwrap();
        let code = acc.reset_code(&owner, "bo").unwrap();
        acc.reset(&code, "green kettle on the stove").unwrap();
        assert!(acc.verify(&s1).is_err());
        // throttled after five failures on one account, whatever the address
        for k in 0..FAILS_PER_ACCOUNT {
            assert_eq!(
                acc.sign_in("bo", "not the password at all", &format!("x{k}"), "t"),
                Err(AuthError::Denied)
            );
        }
        assert!(matches!(
            acc.sign_in("bo", "green kettle on the stove", "y", "t"),
            Err(AuthError::Throttled(_))
        ));
        // disabling ends tokens; the last owner is never disabled
        assert!(matches!(
            acc.set_disabled(&owner, "ada", true),
            Err(AuthError::Forbidden(_))
        ));
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn display_names_sessions_addresses_and_an_older_file() {
        assert_eq!(display_ok("  Ada Lovelace "), Ok("Ada Lovelace".into()));
        assert!(display_ok("   ").is_err());
        assert!(display_ok(&"é".repeat(65)).is_err());
        assert_eq!(display_ok(&"é".repeat(64)), Ok("é".repeat(64)));
        assert!(display_ok("a\u{7}b").is_err() && display_ok("a\nb").is_err());
        let (acc, path) = accounts("display");
        acc.bootstrap("ada", GOOD).unwrap();
        let (tok, p) = acc.sign_in("ada", GOOD, "10.0.0.7", "desktop").unwrap();
        assert_eq!(acc.set_display(&p, " Ada L. ").unwrap(), "Ada L.");
        let again = Accounts::new(Box::new(FileDb::open(path.clone()).unwrap()));
        assert_eq!(
            again.account(p.account).unwrap().unwrap().display.as_deref(),
            Some("Ada L.")
        );
        let ts = again.tokens_of(&p, "ada").unwrap();
        let t = ts
            .iter()
            .find(|t| t.id == again.verify(&tok).unwrap().token)
            .unwrap();
        assert_eq!((t.label.as_str(), t.addr.as_str()), ("desktop", "10.0.0.7"));
        // a file written before display names and addresses loads, with neither
        let old = r#"{"next":3,"accounts":[{"id":1,"name":"bo","role":"owner","phc":null,"created":1,"disabled":false}],"tokens":[{"id":2,"sha":"00000000000000000000000000000000000000000000000000000000000000ff","account":1,"kind":"device","label":"ci","created":1,"expires":null,"last_seen":1}],"passkeys":[]}"#;
        let p2 = path.with_extension("old.json");
        std::fs::write(&p2, old).unwrap();
        let o = Accounts::new(Box::new(FileDb::open(p2.clone()).unwrap()));
        assert_eq!(o.account(1).unwrap().unwrap().display, None);
        let _ = std::fs::remove_file(path);
        let _ = std::fs::remove_file(p2);
    }
}
