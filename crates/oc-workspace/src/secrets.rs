// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 CasualOffice

//! Generated secrets (ADR-085 §2): written on first start into `<data>/secrets` with mode 0600,
//! unless the operator gives them in the environment. Losing them makes the engine's saved
//! callback tokens unreadable and signs everyone out, so backups include them (encrypted).

use std::path::Path;

use anyhow::Context;

#[derive(Clone)]
pub struct Secrets {
    /// `jwt_secret` of the Workspace's `[[host]]`: signs launch tokens; the engine signs
    /// callbacks with it too (docs/05 §5).
    pub host_secret: String,
    /// `api_key` of the `[[host]]`: the role and session API (docs/05 §7).
    pub host_api_key: String,
    /// The engine's `OC_KEK` (base64 of 32 bytes).
    pub kek_b64: String,
    /// HMAC key for callback tokens and link tokens; never leaves this process.
    pub token_key: Vec<u8>,
}

impl std::fmt::Debug for Secrets {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Secrets(..)")
    }
}

fn b64(bytes: &[u8]) -> String {
    use base64::Engine;
    base64::engine::general_purpose::STANDARD.encode(bytes)
}

/// Reads `name` from the environment, else from `dir/name`, else generates it there (0600).
fn one(dir: &Path, name: &str, env: &str, make: impl FnOnce() -> String) -> anyhow::Result<String> {
    if let Ok(v) = std::env::var(env)
        && !v.trim().is_empty()
    {
        return Ok(v.trim().to_string());
    }
    let path = dir.join(name);
    if path.exists() {
        return Ok(std::fs::read_to_string(&path)
            .with_context(|| format!("reading {}", path.display()))?
            .trim()
            .to_string());
    }
    let v = make();
    write_private(&path, &v)?;
    tracing::info!(file = %path.display(), "generated secret");
    Ok(v)
}

fn write_private(path: &Path, v: &str) -> anyhow::Result<()> {
    use std::io::Write;
    let mut o = std::fs::OpenOptions::new();
    o.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        o.mode(0o600);
    }
    let mut f = o
        .open(path)
        .with_context(|| format!("creating {}", path.display()))?;
    f.write_all(v.as_bytes())?;
    f.sync_all()?;
    Ok(())
}

impl Secrets {
    pub fn load_or_create(dir: &Path) -> anyhow::Result<Self> {
        std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700));
        }
        let rnd = |n| crate::util::random_bytes(n);
        let host_secret = one(dir, "host_secret", "WS_HOST_SECRET", || {
            hex::encode(rnd(32))
        })?;
        anyhow::ensure!(
            host_secret.len() >= 32,
            "WS_HOST_SECRET must be at least 32 characters"
        );
        let host_api_key = one(dir, "host_api_key", "WS_HOST_API_KEY", || {
            hex::encode(rnd(32))
        })?;
        let kek_b64 = one(dir, "oc_kek", "OC_KEK", || b64(&rnd(32)))?;
        let token_key = hex::decode(one(dir, "token_key", "WS_TOKEN_KEY", || {
            hex::encode(rnd(32))
        })?)
        .context("token_key is not hex")?;
        Ok(Self {
            host_secret,
            host_api_key,
            kek_b64,
            token_key,
        })
    }

    /// Fixed secrets for tests.
    pub fn for_tests() -> Self {
        Self {
            host_secret: "test-host-secret-0123456789abcdef0123456789".into(),
            host_api_key: "test-api-key".into(),
            kek_b64: b64(&[7u8; 32]),
            token_key: vec![9u8; 32],
        }
    }
}

const SEALED: &str = "enc:v1:";

impl Secrets {
    /// The AES-256-GCM key for values stored sealed in the database (the SMTP password): derived
    /// from the token key, so it lives only in `<data>/secrets` (or the environment).
    fn seal_key(&self) -> aes_gcm::Aes256Gcm {
        use aes_gcm::KeyInit;
        use hmac::Mac;
        let mut m = <hmac::Hmac<sha2::Sha256> as Mac>::new_from_slice(&self.token_key)
            .expect("any key length");
        m.update(b"opencanvas-workspace sealed values v1");
        aes_gcm::Aes256Gcm::new_from_slice(&m.finalize().into_bytes()).expect("32 bytes")
    }

    /// Seals `plain` for the row named `aad` as `enc:v1:<base64(nonce, ciphertext, tag)>`; an
    /// empty or already sealed value is returned as it is.
    pub fn seal(&self, plain: &str, aad: &str) -> String {
        use aes_gcm::aead::{Aead, AeadCore, OsRng, Payload};
        if plain.is_empty() || plain.starts_with(SEALED) {
            return plain.to_string();
        }
        let nonce = aes_gcm::Aes256Gcm::generate_nonce(&mut OsRng);
        let ct = self
            .seal_key()
            .encrypt(
                &nonce,
                Payload {
                    msg: plain.as_bytes(),
                    aad: aad.as_bytes(),
                },
            )
            .expect("AES-GCM does not fail on in-memory buffers");
        let mut out = nonce.to_vec();
        out.extend_from_slice(&ct);
        format!("{SEALED}{}", b64(&out))
    }

    /// Opens a sealed value; a value stored before sealing existed passes through.
    pub fn open(&self, stored: &str, aad: &str) -> anyhow::Result<String> {
        use aes_gcm::aead::{Aead, Payload};
        use base64::Engine;
        let Some(raw) = stored.strip_prefix(SEALED) else {
            return Ok(stored.to_string());
        };
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(raw)
            .context("sealed value is not base64")?;
        anyhow::ensure!(bytes.len() >= 28, "sealed value too short");
        let (nonce, ct) = bytes.split_at(12);
        let pt = self
            .seal_key()
            .decrypt(
                &aes_gcm::Nonce::from(<[u8; 12]>::try_from(nonce).expect("split at 12")),
                Payload {
                    msg: ct,
                    aad: aad.as_bytes(),
                },
            )
            .map_err(|_| {
                anyhow::anyhow!(
                    "cannot read a stored secret: the data folder's secrets/ changed. Enter it again"
                )
            })?;
        String::from_utf8(pt).context("sealed value is not UTF-8")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sealed_values_round_trip_and_are_bound_to_their_row() {
        let s = Secrets::for_tests();
        let v = s.seal("secret-pass", "smtp.password");
        assert!(
            v.starts_with("enc:v1:") && !v.contains("secret-pass"),
            "{v}"
        );
        assert_ne!(
            v,
            s.seal("secret-pass", "smtp.password"),
            "a fresh nonce each time"
        );
        assert_eq!(s.open(&v, "smtp.password").unwrap(), "secret-pass");
        assert!(s.open(&v, "other.row").is_err());
        assert_eq!(s.open("plain", "smtp.password").unwrap(), "plain");
        assert_eq!(s.seal(&v, "smtp.password"), v);
        assert_eq!(s.seal("", "smtp.password"), "");
        let other = Secrets {
            token_key: vec![1u8; 32],
            ..Secrets::for_tests()
        };
        assert!(other.open(&v, "smtp.password").is_err());
    }

    #[test]
    fn secrets_are_generated_once_and_private() {
        let dir = std::env::temp_dir().join(format!("ws-secrets-{}", crate::util::token(6)));
        let a = Secrets::load_or_create(&dir).unwrap();
        let b = Secrets::load_or_create(&dir).unwrap();
        assert_eq!(a.host_secret, b.host_secret);
        assert_eq!(a.kek_b64, b.kek_b64);
        assert_ne!(a.host_secret, a.host_api_key);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let m = std::fs::metadata(dir.join("host_secret"))
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(m & 0o777, 0o600);
        }
        let _ = std::fs::remove_dir_all(dir);
    }
}
