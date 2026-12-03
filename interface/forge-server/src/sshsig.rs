//! The server's release key and SSH signatures (research/hosted/DESIGN.md §17.10: a release tag
//! is signed with the server's key). Git verifies SSH signatures natively: with
//! `gpg.format = ssh` and an allowed-signers file naming the key (`GET /api/release-key` gives
//! the line), `git verify-tag` checks a release tag.
//!
//! The format is OpenSSH's PROTOCOL.sshsig: the signed blob is `"SSHSIG" ‖ string(namespace) ‖
//! string(reserved) ‖ string(hash algorithm) ‖ string(H(message))`, signed with ed25519; the
//! armored signature carries the public key, the namespace (`git`), the hash algorithm
//! (sha256, our own) and the signature.

use crate::util::{random_bytes, sha256};
use std::path::Path;

pub struct ReleaseKey {
    key: ed25519_dalek::SigningKey,
}

fn string(out: &mut Vec<u8>, b: &[u8]) {
    out.extend((b.len() as u32).to_be_bytes());
    out.extend(b);
}

impl ReleaseKey {
    /// The key at `path` (32 secret bytes), made on first use and kept readable by the server
    /// only.
    pub fn load_or_make(path: &Path) -> std::io::Result<ReleaseKey> {
        let seed: [u8; 32] = match std::fs::read(path) {
            Ok(b) => b.try_into().map_err(|_| {
                std::io::Error::new(std::io::ErrorKind::InvalidData, "the release key is not 32 bytes")
            })?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                let s = random_bytes::<32>();
                if let Some(d) = path.parent() {
                    std::fs::create_dir_all(d)?;
                }
                let tmp = path.with_extension("tmp");
                std::fs::write(&tmp, s)?;
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600))?;
                }
                std::fs::rename(&tmp, path)?;
                let _ = std::fs::write(created_file(path), crate::util::now_s().to_string());
                s
            }
            Err(e) => return Err(e),
        };
        Ok(ReleaseKey {
            key: ed25519_dalek::SigningKey::from_bytes(&seed),
        })
    }

    fn public_blob(&self) -> Vec<u8> {
        let mut b = vec![];
        string(&mut b, b"ssh-ed25519");
        string(&mut b, &self.key.verifying_key().to_bytes());
        b
    }

    /// The public key as an OpenSSH line (`ssh-ed25519 AAAA... forge-server`).
    pub fn public_line(&self) -> String {
        format!(
            "ssh-ed25519 {} forge-server",
            forge_ws::base64(&self.public_blob())
        )
    }

    /// The key's fingerprint as `ssh-keygen -l` prints it (`SHA256:` and the unpadded base64 of
    /// the public key blob's SHA-256).
    pub fn fingerprint(&self) -> String {
        fingerprint_of(&self.public_blob())
    }

    /// The armored SSH signature of `message` in `namespace` (`git` for git objects).
    pub fn sign(&self, namespace: &str, message: &[u8]) -> String {
        use ed25519_dalek::Signer;
        let mut tbs = b"SSHSIG".to_vec();
        string(&mut tbs, namespace.as_bytes());
        string(&mut tbs, b"");
        string(&mut tbs, b"sha256");
        string(&mut tbs, &sha256(message));
        let sig = self.key.sign(&tbs);
        let mut sig_blob = vec![];
        string(&mut sig_blob, b"ssh-ed25519");
        string(&mut sig_blob, &sig.to_bytes());
        let mut out = b"SSHSIG".to_vec();
        out.extend(1u32.to_be_bytes());
        string(&mut out, &self.public_blob());
        string(&mut out, namespace.as_bytes());
        string(&mut out, b"");
        string(&mut out, b"sha256");
        string(&mut out, &sig_blob);
        let b64 = forge_ws::base64(&out);
        let mut armored = String::from("-----BEGIN SSH SIGNATURE-----\n");
        for line in b64.as_bytes().chunks(70) {
            armored.push_str(std::str::from_utf8(line).unwrap_or_default());
            armored.push('\n');
        }
        armored.push_str("-----END SSH SIGNATURE-----\n");
        armored
    }
}

fn fingerprint_of(blob: &[u8]) -> String {
    format!("SHA256:{}", forge_ws::base64(&sha256(blob)).trim_end_matches('='))
}

fn created_file(key: &Path) -> std::path::PathBuf {
    key.with_extension("created")
}

fn retired_file(key: &Path) -> std::path::PathBuf {
    key.with_extension("retired")
}

/// When the key at `key` was made (unix seconds): its stamp, else the file's time (a key from
/// before the stamp).
pub fn created(key: &Path) -> Option<u64> {
    if let Some(t) = std::fs::read_to_string(created_file(key))
        .ok()
        .and_then(|t| t.trim().parse().ok())
    {
        return Some(t);
    }
    std::fs::metadata(key)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
}

/// A key the server signed with before a rotation: its public line stays listed, so the
/// releases it signed still verify. Its secret is gone.
#[derive(Clone, Debug, PartialEq)]
pub struct Retired {
    /// The OpenSSH public line.
    pub key: String,
    pub fingerprint: String,
    pub created: Option<u64>,
    pub retired: u64,
}

/// The retired keys of the key at `key`, oldest first.
pub fn retired(key: &Path) -> Vec<Retired> {
    let Ok(t) = std::fs::read_to_string(retired_file(key)) else {
        return vec![];
    };
    t.lines()
        .filter_map(|l| {
            let mut f = l.splitn(4, '\t');
            let retired = f.next()?.parse().ok()?;
            let created = f.next()?.parse().ok();
            let fingerprint = f.next()?.to_string();
            let key = f.next()?.to_string();
            key.starts_with("ssh-ed25519 ").then_some(Retired {
                key,
                fingerprint,
                created,
                retired,
            })
        })
        .collect()
}

/// A new key made for `key`, the old one retired: its public line appended to the retired list
/// first (durably), then the new secret put in its place by a rename, so a release signing at the
/// same moment uses one whole key or the other, and either verifies. Returns the old fingerprint
/// and the new key.
pub fn rotate(key: &Path) -> std::io::Result<(String, ReleaseKey)> {
    use std::io::Write as _;
    static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let old = ReleaseKey::load_or_make(key)?;
    let made = created(key).map_or_else(|| "-".to_string(), |c| c.to_string());
    let mut f = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(retired_file(key))?;
    writeln!(
        f,
        "{}\t{made}\t{}\t{}",
        crate::util::now_s(),
        old.fingerprint(),
        old.public_line()
    )?;
    f.sync_all()?;
    let seed = random_bytes::<32>();
    let tmp = key.with_extension("tmp");
    std::fs::write(&tmp, seed)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600))?;
    }
    std::fs::rename(&tmp, key)?;
    std::fs::write(created_file(key), crate::util::now_s().to_string())?;
    Ok((
        old.fingerprint(),
        ReleaseKey {
            key: ed25519_dalek::SigningKey::from_bytes(&seed),
        },
    ))
}

// files and processes (ssh-keygen): not in WASI
#[cfg(all(test, not(target_os = "wasi")))]
mod tests {
    use super::*;

    /// ssh-keygen verifies what this signs (when ssh-keygen is installed).
    #[test]
    fn ssh_keygen_verifies_the_signature() {
        let d = std::env::temp_dir().join(format!("forge-sshsig-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        let k = ReleaseKey::load_or_make(&d.join("key")).unwrap();
        let again = ReleaseKey::load_or_make(&d.join("key")).unwrap();
        assert_eq!(k.public_line(), again.public_line(), "kept");
        let msg = b"object 0000\ntype commit\ntag v1\n\nrelease\n";
        let sig = k.sign("git", msg);
        if std::process::Command::new("ssh-keygen")
            .arg("-?")
            .output()
            .is_err()
        {
            eprintln!("no ssh-keygen: the format is checked by the server test with git");
            return;
        }
        std::fs::write(d.join("allowed"), format!("forge-server {}\n", k.public_line())).unwrap();
        std::fs::write(d.join("msg"), msg).unwrap();
        std::fs::write(d.join("msg.sig"), &sig).unwrap();
        let out = std::process::Command::new("ssh-keygen")
            .args(["-Y", "verify", "-f"])
            .arg(d.join("allowed"))
            .args(["-I", "forge-server", "-n", "git", "-s"])
            .arg(d.join("msg.sig"))
            .stdin(std::fs::File::open(d.join("msg")).unwrap())
            .output()
            .unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        // a changed message does not verify
        std::fs::write(d.join("msg2"), b"something else").unwrap();
        let bad = std::process::Command::new("ssh-keygen")
            .args(["-Y", "verify", "-f"])
            .arg(d.join("allowed"))
            .args(["-I", "forge-server", "-n", "git", "-s"])
            .arg(d.join("msg.sig"))
            .stdin(std::fs::File::open(d.join("msg2")).unwrap())
            .output()
            .unwrap();
        assert!(!bad.status.success());
        let _ = std::fs::remove_dir_all(&d);
    }

    /// A rotation makes a new key and keeps the old one's public line, retired.
    #[test]
    fn rotation_retires_the_old_key() {
        let d = std::env::temp_dir().join(format!("forge-sshsig-rot-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        let path = d.join("release-key");
        let k = ReleaseKey::load_or_make(&path).unwrap();
        assert!(k.fingerprint().starts_with("SHA256:") && !k.fingerprint().ends_with('='));
        assert!(created(&path).is_some());
        assert!(retired(&path).is_empty());
        let (old, new) = rotate(&path).unwrap();
        assert_eq!(old, k.fingerprint());
        assert_ne!(new.fingerprint(), k.fingerprint());
        assert_eq!(
            ReleaseKey::load_or_make(&path).unwrap().public_line(),
            new.public_line()
        );
        let r = retired(&path);
        assert_eq!(r.len(), 1);
        assert_eq!(
            (r[0].key.as_str(), r[0].fingerprint.as_str()),
            (k.public_line().as_str(), old.as_str())
        );
        let _ = std::fs::remove_dir_all(&d);
    }
}
