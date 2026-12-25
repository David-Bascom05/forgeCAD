//! `wss://` for a served project on the desktop: forge-remote has no TLS of its own (the hosted
//! crates take no third-party crates); the app gives it rustls, already here for ureq
//! (docs/dependencies.md). The server's certificate is checked against the public roots, and
//! against the CA a user's remote names (`ca = "/path/ca.pem"`: a self-hosted server with its own
//! CA, such as Caddy's internal one).

use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, ServerName};
use std::io;
use std::net::TcpStream;
use std::path::Path;
use std::sync::Arc;

/// Gives forge-remote this TLS, once.
pub fn install() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| forge_remote::set_tls(Some(Arc::new(connect))));
}

fn other(what: &str, e: impl std::fmt::Display) -> io::Error {
    io::Error::other(format!("{what}: {e}"))
}

/// A TLS client connection to `name` over `tcp`, the handshake done (the certificate checked).
pub fn connect(
    name: &str,
    ca: Option<&Path>,
    mut tcp: TcpStream,
) -> io::Result<Box<dyn forge_remote::Duplex>> {
    let mut roots = rustls::RootCertStore {
        roots: webpki_roots::TLS_SERVER_ROOTS.to_vec(),
    };
    if let Some(ca) = ca {
        let mut n = 0;
        for c in CertificateDer::pem_file_iter(ca).map_err(|e| other(&ca.display().to_string(), e))? {
            let c = c.map_err(|e| other(&ca.display().to_string(), e))?;
            roots.add(c).map_err(|e| other(&ca.display().to_string(), e))?;
            n += 1;
        }
        if n == 0 {
            return Err(other(&ca.display().to_string(), "no certificate in the file"));
        }
    }
    let config =
        rustls::ClientConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider()))
            .with_safe_default_protocol_versions()
            .map_err(|e| other("TLS", e))?
            .with_root_certificates(roots)
            .with_no_client_auth();
    let server = ServerName::try_from(name.to_string()).map_err(|e| other(name, e))?;
    let mut conn = rustls::ClientConnection::new(Arc::new(config), server).map_err(|e| other("TLS", e))?;
    while conn.is_handshaking() {
        conn.complete_io(&mut tcp)
            .map_err(|e| other(&format!("TLS to {name}"), e))?;
    }
    // what Home › Settings › Server says of the certificate this computer was shown
    if let Some(c) = conn.peer_certificates().and_then(|c| c.first())
        && let Some(seen) = certificate(c.as_ref())
    {
        let mut m = SEEN.lock().unwrap_or_else(|e| e.into_inner());
        m.retain(|(h, _)| h != name);
        m.push((name.to_string(), seen));
    }
    Ok(Box::new(rustls::StreamOwned::new(conn, tcp)))
}

/// The certificates seen on connecting, by host: (issuer, valid until, seconds since 1970).
static SEEN: std::sync::Mutex<Vec<(String, (String, u64))>> = std::sync::Mutex::new(Vec::new());

/// One DER element: its tag, its content and what follows it.
fn tlv(b: &[u8]) -> Option<(u8, &[u8], &[u8])> {
    let tag = *b.first()?;
    let first = *b.get(1)?;
    let (len, at) = if first < 0x80 {
        (first as usize, 2)
    } else {
        let n = (first & 0x7f) as usize;
        if n == 0 || n > 4 {
            return None;
        }
        let mut l = 0usize;
        for k in 0..n {
            l = (l << 8) | *b.get(2 + k)? as usize;
        }
        (l, 2 + n)
    };
    let end = at.checked_add(len)?;
    Some((tag, b.get(at..end)?, b.get(end..)?))
}

/// A certificate's issuer (its common name, else its organisation) and the end of its validity,
/// read from its DER (RFC 5280: the tbsCertificate's issuer and validity).
pub fn certificate(der: &[u8]) -> Option<(String, u64)> {
    let (_, cert, _) = tlv(der)?;
    let (_, tbs, _) = tlv(cert)?;
    let mut rest = tbs;
    // [0] version, if there
    if rest.first() == Some(&0xa0) {
        rest = tlv(rest)?.2;
    }
    let (_, _, rest) = tlv(rest)?; // serial number
    let (_, _, rest) = tlv(rest)?; // signature algorithm
    let (_, issuer, rest) = tlv(rest)?;
    let (_, validity, _) = tlv(rest)?;
    let mut cn = None;
    let mut org = None;
    let mut sets = issuer;
    while let Some((_, set, more)) = tlv(sets) {
        sets = more;
        let Some((_, atv, _)) = tlv(set) else { continue };
        let Some((_, oid, value)) = tlv(atv) else { continue };
        let Some((_, v, _)) = tlv(value) else { continue };
        let text = String::from_utf8_lossy(v).into_owned();
        match oid {
            [0x55, 0x04, 0x03] => cn = Some(text),
            [0x55, 0x04, 0x0a] => org = Some(text),
            _ => {}
        }
    }
    let (_, _, after) = tlv(validity)?;
    let (tag, t, _) = tlv(after)?;
    let t = std::str::from_utf8(t).ok()?;
    let (y, rest) = match tag {
        0x17 => {
            let y: i64 = t.get(0..2)?.parse().ok()?;
            (if y < 50 { 2000 + y } else { 1900 + y }, t.get(2..)?)
        }
        0x18 => (t.get(0..4)?.parse().ok()?, t.get(4..)?),
        _ => return None,
    };
    let n = |a: usize| -> Option<i64> { rest.get(a..a + 2)?.parse().ok() };
    let (m, d, h, mi) = (n(0)?, n(2)?, n(4)?, n(6)?);
    // days from civil (Hinnant)
    let y2 = if m <= 2 { y - 1 } else { y };
    let era = y2.div_euclid(400);
    let yoe = y2 - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    let when = days * 86_400 + h * 3600 + mi * 60;
    let who = match (cn, org) {
        (Some(c), Some(o)) if !c.contains(&o) => format!("{o} ({c})"),
        (Some(c), _) => c,
        (None, Some(o)) => o,
        (None, None) => "an issuer with no name".into(),
    };
    Some((who, when.max(0) as u64))
}

/// The certificate this computer saw from `host` on its last connection, in words.
pub fn seen(host: &str) -> Option<(String, u64)> {
    let m = SEEN.lock().unwrap_or_else(|e| e.into_inner());
    m.iter().find(|(h, _)| h == host).map(|(_, s)| s.clone())
}

#[cfg(test)]
mod tests {
    /// A DER element of `tag` holding `body`.
    fn el(tag: u8, body: &[u8]) -> Vec<u8> {
        let mut v = vec![tag, body.len() as u8];
        v.extend_from_slice(body);
        v
    }

    #[test]
    fn a_certificates_issuer_and_end_are_read() {
        let name = |oid: u8, v: &str| {
            el(
                0x31,
                &el(
                    0x30,
                    &[el(0x06, &[0x55, 0x04, oid]), el(0x0c, v.as_bytes())].concat(),
                ),
            )
        };
        let tbs = el(
            0x30,
            &[
                el(0xa0, &el(0x02, &[2])),
                el(0x02, &[1]),
                el(0x30, &[]),
                el(0x30, &[name(0x03, "R11"), name(0x0a, "Let's Encrypt")].concat()),
                el(
                    0x30,
                    &[el(0x17, b"260101000000Z"), el(0x17, b"270303120000Z")].concat(),
                ),
            ]
            .concat(),
        );
        let cert = el(0x30, &tbs);
        assert_eq!(
            super::certificate(&cert),
            Some(("Let's Encrypt (R11)".to_string(), 1_804_075_200))
        );
        assert_eq!(super::certificate(b"\x30\x05nope"), None);
    }
}
