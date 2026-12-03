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
    Ok(Box::new(rustls::StreamOwned::new(conn, tcp)))
}
