// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 CasualOffice

//! Ed25519 keys (ADR-083). Text forms: a public key is `ed25519:<base64 of 32 bytes>`, a secret
//! key file holds `ed25519-secret:<base64 of the 32-byte seed>`. A key id is the first 16 hex
//! digits of the SHA-256 of the public key bytes.
//!
//! Every signature is over a domain-separated message, so a signature made for one purpose
//! (a package's publisher, its marketplace countersignature, an index, a root) never verifies
//! for another.

use base64::Engine;
use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use sha2::{Digest, Sha256};

const B64: base64::engine::GeneralPurpose = base64::engine::general_purpose::STANDARD;

/// What a signature is for; part of the signed message.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Purpose {
    /// `signatures/publisher.sig` over a package manifest.
    Publisher,
    /// `signatures/marketplace.sig` over a package manifest.
    Marketplace,
    /// The `signed` part of a registry's root.
    Root,
    /// The `signed` part of a registry's index.
    Index,
}

impl Purpose {
    fn tag(self) -> &'static [u8] {
        match self {
            Self::Publisher => b"publisher",
            Self::Marketplace => b"marketplace",
            Self::Root => b"root",
            Self::Index => b"index",
        }
    }
}

/// `opencanvas-sig-v1 \0 <purpose> \0 <payload>`.
pub fn message(purpose: Purpose, payload: &[u8]) -> Vec<u8> {
    let mut m = b"opencanvas-sig-v1\0".to_vec();
    m.extend_from_slice(purpose.tag());
    m.push(0);
    m.extend_from_slice(payload);
    m
}

/// A public key with its id.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PublicKey {
    key: VerifyingKey,
}

impl PublicKey {
    pub fn parse(s: &str) -> Result<Self, String> {
        let b = s
            .trim()
            .strip_prefix("ed25519:")
            .ok_or_else(|| "a public key starts with \"ed25519:\"".to_string())?;
        let bytes = B64
            .decode(b)
            .map_err(|_| "the public key is not base64".to_string())?;
        let arr: [u8; 32] = bytes
            .try_into()
            .map_err(|_| "an Ed25519 public key is 32 bytes".to_string())?;
        VerifyingKey::from_bytes(&arr)
            .map(|key| Self { key })
            .map_err(|_| "not a valid Ed25519 public key".to_string())
    }

    pub fn id(&self) -> String {
        key_id(self.key.as_bytes())
    }

    /// Strict verification (no malleable or small-order signatures).
    pub fn verify(&self, purpose: Purpose, payload: &[u8], sig_b64: &str) -> bool {
        let Ok(raw) = B64.decode(sig_b64.trim()) else {
            return false;
        };
        let Ok(arr) = <[u8; 64]>::try_from(raw.as_slice()) else {
            return false;
        };
        self.key
            .verify_strict(&message(purpose, payload), &Signature::from_bytes(&arr))
            .is_ok()
    }
}

impl std::fmt::Display for PublicKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "ed25519:{}", B64.encode(self.key.as_bytes()))
    }
}

/// A secret key (CLI and tests only; the server never holds one).
pub struct SecretKey {
    key: SigningKey,
}

impl SecretKey {
    pub fn generate() -> Result<Self, String> {
        let mut seed = [0u8; 32];
        getrandom::fill(&mut seed).map_err(|e| format!("no randomness: {e}"))?;
        Ok(Self::from_seed(seed))
    }

    pub fn from_seed(seed: [u8; 32]) -> Self {
        Self {
            key: SigningKey::from_bytes(&seed),
        }
    }

    pub fn parse(s: &str) -> Result<Self, String> {
        let b = s
            .trim()
            .strip_prefix("ed25519-secret:")
            .ok_or_else(|| "a secret key file starts with \"ed25519-secret:\"".to_string())?;
        let bytes = B64
            .decode(b)
            .map_err(|_| "the secret key is not base64".to_string())?;
        let seed: [u8; 32] = bytes
            .try_into()
            .map_err(|_| "an Ed25519 secret key is 32 bytes".to_string())?;
        Ok(Self::from_seed(seed))
    }

    pub fn encode(&self) -> String {
        format!("ed25519-secret:{}", B64.encode(self.key.to_bytes()))
    }

    pub fn public(&self) -> PublicKey {
        PublicKey {
            key: self.key.verifying_key(),
        }
    }

    pub fn id(&self) -> String {
        self.public().id()
    }

    /// Base64 signature over [`message`]`(purpose, payload)`.
    pub fn sign(&self, purpose: Purpose, payload: &[u8]) -> String {
        B64.encode(self.key.sign(&message(purpose, payload)).to_bytes())
    }
}

pub fn key_id(public: &[u8]) -> String {
    hex::encode(&Sha256::digest(public)[..8])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_round_trip_and_signatures_are_bound_to_their_purpose() {
        let k = SecretKey::from_seed([7; 32]);
        let k2 = SecretKey::parse(&k.encode()).unwrap();
        assert_eq!(k.id(), k2.id());
        let p = PublicKey::parse(&k.public().to_string()).unwrap();
        assert_eq!(p.id().len(), 16);
        let sig = k.sign(Purpose::Publisher, b"m");
        assert!(p.verify(Purpose::Publisher, b"m", &sig));
        assert!(!p.verify(Purpose::Marketplace, b"m", &sig));
        assert!(!p.verify(Purpose::Publisher, b"n", &sig));
        let other = SecretKey::from_seed([8; 32]).public();
        assert!(!other.verify(Purpose::Publisher, b"m", &sig));
        assert!(PublicKey::parse("rsa:abc").is_err());
    }
}
