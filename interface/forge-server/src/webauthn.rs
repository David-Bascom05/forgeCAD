//! Passkeys (WebAuthn Level 3), optional beside passwords (research/hosted/DESIGN.md §17.10).
//!
//! Registration accepts `none` attestation (any format's statement is ignored: the server
//! trusts the user's own authenticator, it does not vet its maker) and ES256 or EdDSA keys.
//! Sign-in verifies the assertion's signature over `authenticatorData ‖ SHA-256(clientDataJSON)`.
//! Every ceremony checks the type, a one-use challenge (5 min), the origin (one of the server's
//! `--origin`s), the RP id hash (the origin's host) and the user-presence flag; a sign count that
//! goes backwards (a cloned authenticator) is refused.
//!
//! CBOR (RFC 8949) is read here, only as far as WebAuthn needs: definite lengths, integers, byte
//! and text strings, arrays, maps, simple values.

use crate::util::{b64url, random_bytes, sha256, unb64url};
use forge_agent::json::Json;
use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

pub const ES256: i64 = -7;
pub const EDDSA: i64 = -8;
pub const CHALLENGE_TTL: Duration = Duration::from_secs(300);

#[derive(Clone, Debug, PartialEq)]
pub enum Cbor {
    Int(i128),
    Bytes(Vec<u8>),
    Text(String),
    Arr(Vec<Cbor>),
    Map(Vec<(Cbor, Cbor)>),
    Bool(bool),
    Null,
}

impl Cbor {
    pub fn get(&self, k: &Cbor) -> Option<&Cbor> {
        match self {
            Cbor::Map(m) => m.iter().find(|(a, _)| a == k).map(|x| &x.1),
            _ => None,
        }
    }
    fn int(&self) -> Option<i128> {
        match self {
            Cbor::Int(i) => Some(*i),
            _ => None,
        }
    }
    fn bytes(&self) -> Option<&[u8]> {
        match self {
            Cbor::Bytes(b) => Some(b),
            _ => None,
        }
    }
}

/// One CBOR item from the start of `b`, and what follows it.
pub fn cbor(b: &[u8]) -> Option<(Cbor, &[u8])> {
    cbor_at(b, 0)
}

fn cbor_at(b: &[u8], depth: usize) -> Option<(Cbor, &[u8])> {
    if depth > 16 {
        return None;
    }
    let (&head, rest) = b.split_first()?;
    let (major, info) = (head >> 5, head & 31);
    let (n, rest): (u64, &[u8]) = match info {
        0..=23 => (info as u64, rest),
        24 => (*rest.first()? as u64, rest.get(1..)?),
        25 => (
            u16::from_be_bytes(rest.get(..2)?.try_into().ok()?) as u64,
            rest.get(2..)?,
        ),
        26 => (
            u32::from_be_bytes(rest.get(..4)?.try_into().ok()?) as u64,
            rest.get(4..)?,
        ),
        27 => (
            u64::from_be_bytes(rest.get(..8)?.try_into().ok()?),
            rest.get(8..)?,
        ),
        _ => return None, // indefinite lengths and reserved: not in WebAuthn's data
    };
    let take = |n: u64, r: &'_ [u8]| -> Option<(Vec<u8>, usize)> {
        let n = usize::try_from(n).ok()?;
        Some((r.get(..n)?.to_vec(), n))
    };
    Some(match major {
        0 => (Cbor::Int(n as i128), rest),
        1 => (Cbor::Int(-1 - n as i128), rest),
        2 => {
            let (v, k) = take(n, rest)?;
            (Cbor::Bytes(v), &rest[k..])
        }
        3 => {
            let (v, k) = take(n, rest)?;
            (Cbor::Text(String::from_utf8(v).ok()?), &rest[k..])
        }
        4 => {
            let mut r = rest;
            let mut v = vec![];
            for _ in 0..n.min(1024) {
                let (x, r2) = cbor_at(r, depth + 1)?;
                v.push(x);
                r = r2;
            }
            if n > 1024 {
                return None;
            }
            (Cbor::Arr(v), r)
        }
        5 => {
            let mut r = rest;
            let mut v = vec![];
            if n > 1024 {
                return None;
            }
            for _ in 0..n {
                let (k, r2) = cbor_at(r, depth + 1)?;
                let (x, r3) = cbor_at(r2, depth + 1)?;
                v.push((k, x));
                r = r3;
            }
            (Cbor::Map(v), r)
        }
        7 => match info {
            20 => (Cbor::Bool(false), rest),
            21 => (Cbor::Bool(true), rest),
            22 | 23 => (Cbor::Null, rest),
            _ => return None,
        },
        _ => return None, // tags: not in WebAuthn's data
    })
}

/// A COSE public key: (algorithm, key bytes as `accounts::Passkey` keeps them).
pub fn cose_key(c: &Cbor) -> Option<(i64, Vec<u8>)> {
    let i = |k: i128| c.get(&Cbor::Int(k));
    let alg = i(3)?.int()? as i64;
    match (i(1)?.int()?, alg) {
        // EC2, P-256
        (2, ES256) if i(-1)?.int()? == 1 => {
            let (x, y) = (i(-2)?.bytes()?, i(-3)?.bytes()?);
            if x.len() != 32 || y.len() != 32 {
                return None;
            }
            let mut k = vec![4u8];
            k.extend_from_slice(x);
            k.extend_from_slice(y);
            p256::ecdsa::VerifyingKey::from_sec1_bytes(&k).ok()?;
            Some((ES256, k))
        }
        // OKP, Ed25519
        (1, EDDSA) if i(-1)?.int()? == 6 => {
            let x: [u8; 32] = i(-2)?.bytes()?.try_into().ok()?;
            ed25519_dalek::VerifyingKey::from_bytes(&x).ok()?;
            Some((EDDSA, x.to_vec()))
        }
        _ => None,
    }
}

pub struct AuthData {
    pub rp_hash: [u8; 32],
    pub flags: u8,
    pub count: u32,
    /// (credential id, COSE key) when the AT flag is set (registration).
    pub attested: Option<(Vec<u8>, Cbor)>,
}

pub fn auth_data(b: &[u8]) -> Option<AuthData> {
    let rp_hash: [u8; 32] = b.get(..32)?.try_into().ok()?;
    let flags = *b.get(32)?;
    let count = u32::from_be_bytes(b.get(33..37)?.try_into().ok()?);
    let attested = if flags & 0x40 != 0 {
        let rest = b.get(37 + 16..)?;
        let n = u16::from_be_bytes(rest.get(..2)?.try_into().ok()?) as usize;
        let cred = rest.get(2..2 + n)?.to_vec();
        let (key, _) = cbor(rest.get(2 + n..)?)?;
        Some((cred, key))
    } else {
        None
    };
    Some(AuthData {
        rp_hash,
        flags,
        count,
        attested,
    })
}

pub fn verify_signature(alg: i64, key: &[u8], msg: &[u8], sig: &[u8]) -> bool {
    match alg {
        ES256 => {
            use p256::ecdsa::signature::Verifier;
            let (Ok(k), Ok(s)) = (
                p256::ecdsa::VerifyingKey::from_sec1_bytes(key),
                p256::ecdsa::Signature::from_der(sig),
            ) else {
                return false;
            };
            k.verify(msg, &s).is_ok()
        }
        EDDSA => {
            let (Ok(k), Ok(s)) = (
                <[u8; 32]>::try_from(key)
                    .map_err(|_| ())
                    .and_then(|k| ed25519_dalek::VerifyingKey::from_bytes(&k).map_err(|_| ())),
                ed25519_dalek::Signature::from_slice(sig),
            ) else {
                return false;
            };
            k.verify_strict(msg, &s).is_ok()
        }
        _ => false,
    }
}

/// The relying party: the origins pages may sign in from, and the RP id (the first origin's host).
#[derive(Clone, Debug)]
pub struct Rp {
    pub origins: Vec<String>,
    pub id: String,
}

impl Rp {
    /// From the server's `--origin`s (https, or http on localhost as WebAuthn allows). None: no
    /// origin, so no passkeys.
    pub fn from_origins(origins: &[String]) -> Option<Rp> {
        let ok: Vec<String> = origins
            .iter()
            .filter(|o| o.starts_with("https://") || o.starts_with("http://localhost"))
            .cloned()
            .collect();
        let first = ok.first()?;
        let host = first.split_once("://")?.1.split([':', '/']).next()?.to_string();
        Some(Rp {
            origins: ok,
            id: host,
        })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Purpose {
    Register(u64),
    SignIn,
}

/// Outstanding challenges: each used once, within [`CHALLENGE_TTL`].
#[derive(Default)]
pub struct Challenges {
    open: Mutex<HashMap<Vec<u8>, (Purpose, Instant)>>,
}

impl Challenges {
    pub fn issue(&self, p: Purpose) -> Vec<u8> {
        let c = random_bytes::<32>().to_vec();
        let mut m = self.open.lock().unwrap_or_else(|e| e.into_inner());
        m.retain(|_, (_, t)| t.elapsed() < CHALLENGE_TTL);
        if m.len() < 10_000 {
            m.insert(c.clone(), (p, Instant::now()));
        }
        c
    }
    /// The challenge's purpose, if it is outstanding (it is used up either way).
    pub fn take(&self, c: &[u8]) -> Option<Purpose> {
        let mut m = self.open.lock().unwrap_or_else(|e| e.into_inner());
        let (p, t) = m.remove(c)?;
        (t.elapsed() < CHALLENGE_TTL).then_some(p)
    }
}

/// clientDataJSON checked: its type, origin and challenge. Returns the challenge.
fn client_data(rp: &Rp, raw: &[u8], want: &str) -> Result<Vec<u8>, &'static str> {
    let j = std::str::from_utf8(raw)
        .ok()
        .and_then(|t| forge_sync::wire::read(t).ok())
        .ok_or("clientDataJSON does not read")?;
    if j.get("type").and_then(Json::str) != Some(want) {
        return Err("the wrong ceremony");
    }
    let origin = j.get("origin").and_then(Json::str).unwrap_or("");
    if !rp.origins.iter().any(|o| o == origin) {
        return Err("a passkey ceremony from another origin");
    }
    if j.get("crossOrigin").and_then(crate::util::boolean) == Some(true) {
        return Err("a cross-origin passkey ceremony");
    }
    j.get("challenge")
        .and_then(Json::str)
        .and_then(unb64url)
        .ok_or("no challenge")
}

/// The options for `navigator.credentials.create` (the JSON the page passes, base64url fields).
pub fn register_options(rp: &Rp, challenge: &[u8], account: u64, name: &str, exclude: &[Vec<u8>]) -> Json {
    Json::obj(vec![
        ("challenge", b64url(challenge).into()),
        (
            "rp",
            Json::obj(vec![("id", rp.id.as_str().into()), ("name", "forgeCAD".into())]),
        ),
        (
            "user",
            Json::obj(vec![
                ("id", b64url(&account.to_be_bytes()).into()),
                ("name", name.into()),
                ("displayName", name.into()),
            ]),
        ),
        (
            "pubKeyCredParams",
            Json::Arr(
                [ES256, EDDSA]
                    .iter()
                    .map(|a| Json::obj(vec![("type", "public-key".into()), ("alg", (*a as f64).into())]))
                    .collect(),
            ),
        ),
        (
            "excludeCredentials",
            Json::Arr(
                exclude
                    .iter()
                    .map(|c| Json::obj(vec![("type", "public-key".into()), ("id", b64url(c).into())]))
                    .collect(),
            ),
        ),
        (
            "authenticatorSelection",
            Json::obj(vec![
                ("residentKey", "preferred".into()),
                ("userVerification", "preferred".into()),
            ]),
        ),
        ("attestation", "none".into()),
        ("timeout", (CHALLENGE_TTL.as_millis() as f64).into()),
    ])
}

pub fn sign_in_options(rp: &Rp, challenge: &[u8]) -> Json {
    Json::obj(vec![
        ("challenge", b64url(challenge).into()),
        ("rpId", rp.id.as_str().into()),
        ("userVerification", "preferred".into()),
        ("timeout", (CHALLENGE_TTL.as_millis() as f64).into()),
    ])
}

/// A registered passkey: (credential id, COSE algorithm, key, sign count).
pub type Registered = (Vec<u8>, i64, Vec<u8>, u32);

/// A registration's response checked: (credential id, alg, key, sign count) for `account`.
pub fn finish_register(
    rp: &Rp,
    ch: &Challenges,
    account: u64,
    client_data_json: &[u8],
    attestation_object: &[u8],
) -> Result<Registered, &'static str> {
    let c = client_data(rp, client_data_json, "webauthn.create")?;
    if ch.take(&c) != Some(Purpose::Register(account)) {
        return Err("the challenge is unknown, used or old");
    }
    let (att, _) = cbor(attestation_object).ok_or("attestationObject does not read")?;
    let ad = att
        .get(&Cbor::Text("authData".into()))
        .and_then(Cbor::bytes)
        .and_then(auth_data)
        .ok_or("authData does not read")?;
    if ad.rp_hash != sha256(rp.id.as_bytes()) {
        return Err("the passkey is for another site");
    }
    if ad.flags & 1 == 0 {
        return Err("the user was not present");
    }
    let (cred, key) = ad.attested.ok_or("no credential in the registration")?;
    if cred.is_empty() || cred.len() > 1023 {
        return Err("a bad credential id");
    }
    let (alg, k) = cose_key(&key).ok_or("an unsupported key (ES256 or EdDSA only)")?;
    Ok((cred, alg, k, ad.count))
}

/// An assertion checked against the stored key: the new sign count.
#[allow(clippy::too_many_arguments)]
pub fn finish_sign_in(
    rp: &Rp,
    ch: &Challenges,
    alg: i64,
    key: &[u8],
    stored_count: u32,
    client_data_json: &[u8],
    authenticator_data: &[u8],
    signature: &[u8],
) -> Result<u32, &'static str> {
    let c = client_data(rp, client_data_json, "webauthn.get")?;
    if ch.take(&c) != Some(Purpose::SignIn) {
        return Err("the challenge is unknown, used or old");
    }
    let ad = auth_data(authenticator_data).ok_or("authenticatorData does not read")?;
    if ad.rp_hash != sha256(rp.id.as_bytes()) {
        return Err("the passkey is for another site");
    }
    if ad.flags & 1 == 0 {
        return Err("the user was not present");
    }
    let mut msg = authenticator_data.to_vec();
    msg.extend_from_slice(&sha256(client_data_json));
    if !verify_signature(alg, key, &msg, signature) {
        return Err("the signature does not verify");
    }
    if (ad.count != 0 || stored_count != 0) && ad.count <= stored_count {
        return Err("the sign count went backwards (a cloned authenticator?)");
    }
    Ok(ad.count)
}

/// A software authenticator and a CBOR writer, for tests (here and tests/accounts.rs).
#[cfg(any(test, feature = "test-hooks"))]
pub mod testkit {
    use super::*;

    /// A CBOR writer for the tests' authenticators.
    pub fn enc(c: &Cbor, out: &mut Vec<u8>) {
        let head = |out: &mut Vec<u8>, major: u8, n: u64| {
            if n < 24 {
                out.push(major << 5 | n as u8);
            } else if n < 256 {
                out.extend([major << 5 | 24, n as u8]);
            } else {
                out.push(major << 5 | 25);
                out.extend((n as u16).to_be_bytes());
            }
        };
        match c {
            Cbor::Int(i) if *i >= 0 => head(out, 0, *i as u64),
            Cbor::Int(i) => head(out, 1, (-1 - *i) as u64),
            Cbor::Bytes(b) => {
                head(out, 2, b.len() as u64);
                out.extend(b);
            }
            Cbor::Text(t) => {
                head(out, 3, t.len() as u64);
                out.extend(t.as_bytes());
            }
            Cbor::Arr(v) => {
                head(out, 4, v.len() as u64);
                v.iter().for_each(|x| enc(x, out));
            }
            Cbor::Map(v) => {
                head(out, 5, v.len() as u64);
                for (k, x) in v {
                    enc(k, out);
                    enc(x, out);
                }
            }
            Cbor::Bool(b) => out.push(if *b { 0xf5 } else { 0xf4 }),
            Cbor::Null => out.push(0xf6),
        }
    }

    /// A software authenticator: ES256 or Ed25519, as a browser's would answer.
    pub struct Authn {
        pub es: bool,
        pub cred: Vec<u8>,
        pub count: u32,
        seed: [u8; 32],
    }

    impl Authn {
        pub fn new(es: bool, seed: u8) -> Authn {
            Authn {
                es,
                cred: vec![seed; 16],
                count: 0,
                seed: [seed; 32],
            }
        }
        fn cose(&self) -> Cbor {
            let i = Cbor::Int;
            if self.es {
                let sk = p256::ecdsa::SigningKey::from_slice(&self.seed).unwrap();
                let p = p256::ecdsa::VerifyingKey::from(&sk).to_sec1_point(false);
                let b = p.as_bytes();
                Cbor::Map(vec![
                    (i(1), i(2)),
                    (i(3), i(-7)),
                    (i(-1), i(1)),
                    (i(-2), Cbor::Bytes(b[1..33].to_vec())),
                    (i(-3), Cbor::Bytes(b[33..65].to_vec())),
                ])
            } else {
                let sk = ed25519_dalek::SigningKey::from_bytes(&self.seed);
                Cbor::Map(vec![
                    (i(1), i(1)),
                    (i(3), i(-8)),
                    (i(-1), i(6)),
                    (i(-2), Cbor::Bytes(sk.verifying_key().to_bytes().to_vec())),
                ])
            }
        }
        fn data(&self, rp: &str, attested: bool) -> Vec<u8> {
            let mut d = sha256(rp.as_bytes()).to_vec();
            d.push(if attested { 0x45 } else { 0x05 });
            d.extend(self.count.to_be_bytes());
            if attested {
                d.extend([0u8; 16]);
                d.extend((self.cred.len() as u16).to_be_bytes());
                d.extend(&self.cred);
                enc(&self.cose(), &mut d);
            }
            d
        }
        pub fn client(kind: &str, challenge: &[u8], origin: &str) -> Vec<u8> {
            format!(
                r#"{{"type":"{kind}","challenge":"{}","origin":"{origin}","crossOrigin":false}}"#,
                b64url(challenge)
            )
            .into_bytes()
        }
        pub fn create(&self, rp: &str, challenge: &[u8], origin: &str) -> (Vec<u8>, Vec<u8>) {
            let mut att = vec![];
            enc(
                &Cbor::Map(vec![
                    (Cbor::Text("fmt".into()), Cbor::Text("none".into())),
                    (Cbor::Text("attStmt".into()), Cbor::Map(vec![])),
                    (Cbor::Text("authData".into()), Cbor::Bytes(self.data(rp, true))),
                ]),
                &mut att,
            );
            (Self::client("webauthn.create", challenge, origin), att)
        }
        /// (clientDataJSON, authenticatorData, signature)
        pub fn get(&mut self, rp: &str, challenge: &[u8], origin: &str) -> (Vec<u8>, Vec<u8>, Vec<u8>) {
            self.count += 1;
            let cd = Self::client("webauthn.get", challenge, origin);
            let ad = self.data(rp, false);
            let mut msg = ad.clone();
            msg.extend(sha256(&cd));
            let sig = if self.es {
                use p256::ecdsa::signature::Signer;
                let sk = p256::ecdsa::SigningKey::from_slice(&self.seed).unwrap();
                let s: p256::ecdsa::Signature = sk.sign(&msg);
                s.to_der().as_bytes().to_vec()
            } else {
                use ed25519_dalek::Signer;
                ed25519_dalek::SigningKey::from_bytes(&self.seed)
                    .sign(&msg)
                    .to_bytes()
                    .to_vec()
            };
            (cd, ad, sig)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::testkit::*;
    use super::*;

    #[test]
    fn register_and_sign_in_with_es256_and_eddsa() {
        let rp = Rp::from_origins(&["https://cad.example.com".into()]).unwrap();
        assert_eq!(rp.id, "cad.example.com");
        for es in [true, false] {
            let ch = Challenges::default();
            let mut a = Authn::new(es, if es { 3 } else { 4 });
            let c = ch.issue(Purpose::Register(7));
            let (cd, att) = a.create(&rp.id, &c, "https://cad.example.com");
            let (cred, alg, key, n) = finish_register(&rp, &ch, 7, &cd, &att).unwrap();
            assert_eq!(
                (cred.clone(), alg, n),
                (a.cred.clone(), if es { ES256 } else { EDDSA }, 0)
            );
            // the challenge is used once
            assert!(finish_register(&rp, &ch, 7, &cd, &att).is_err());
            // sign in
            let c = ch.issue(Purpose::SignIn);
            let (cd, ad, sig) = a.get(&rp.id, &c, "https://cad.example.com");
            assert_eq!(finish_sign_in(&rp, &ch, alg, &key, 0, &cd, &ad, &sig), Ok(1));
            // another origin, a tampered signature, a replayed count: refused
            let c = ch.issue(Purpose::SignIn);
            let (cd, ad, sig) = a.get(&rp.id, &c, "https://evil.example");
            assert!(finish_sign_in(&rp, &ch, alg, &key, 1, &cd, &ad, &sig).is_err());
            let c = ch.issue(Purpose::SignIn);
            let (cd, ad, mut sig) = a.get(&rp.id, &c, "https://cad.example.com");
            let last = sig.len() - 1;
            sig[last] ^= 1;
            assert!(finish_sign_in(&rp, &ch, alg, &key, 2, &cd, &ad, &sig).is_err());
            let c = ch.issue(Purpose::SignIn);
            let (cd, ad, sig) = a.get(&rp.id, &c, "https://cad.example.com");
            assert!(
                finish_sign_in(&rp, &ch, alg, &key, 99, &cd, &ad, &sig).is_err(),
                "count backwards"
            );
            // a passkey for another site
            let c = ch.issue(Purpose::SignIn);
            let (cd, ad, sig) = a.get("other.example", &c, "https://cad.example.com");
            assert!(finish_sign_in(&rp, &ch, alg, &key, 4, &cd, &ad, &sig).is_err());
        }
    }

    #[test]
    fn cbor_reads_what_it_should_and_refuses_the_rest() {
        let mut b = vec![];
        let v = Cbor::Map(vec![(
            Cbor::Int(-3),
            Cbor::Arr(vec![Cbor::Text("x".into()), Cbor::Bool(true)]),
        )]);
        enc(&v, &mut b);
        assert_eq!(cbor(&b).unwrap().0, v);
        // a length past the end, an indefinite length, deep nesting
        assert!(cbor(&[0x5a, 0xff, 0xff, 0xff, 0xff]).is_none());
        assert!(cbor(&[0x5f]).is_none());
        assert!(cbor(&[0x81; 40]).is_none());
    }
}
