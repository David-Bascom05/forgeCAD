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
}
