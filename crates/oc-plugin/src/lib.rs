// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 CasualOffice

//! OpenCanvas plugin packages (PLUG-01, PLUG-02; ADR-083, docs/38 §4).
//!
//! - [`manifest`]: `plugin.json`, what a plugin is, adds and may do.
//! - [`package`]: the `.ocplugin` zip: reading it with every file checked against the
//!   manifest's hashes, packing a directory, adding a signature.
//! - [`keys`]: Ed25519 keys, key ids and the signed messages.
//! - [`index`]: the registry's signed `index.json` (an offline root delegating to an online
//!   timestamp key; version, expiry, publishers' keys, revocations), accepting a newer index
//!   and deciding whether a package is trusted.
//!
//! Every refusal is a [`Refusal`]: a stable code and a sentence for the manager and `/healthz`.

pub mod index;
pub mod keys;
pub mod manifest;
pub mod package;

use serde::Serialize;
use serde_json::Value;
use sha2::{Digest, Sha384};

pub use index::{Index, Trust, TrustMode, Verdict};
pub use manifest::{Manifest, Permissions};
pub use package::Package;

/// Why a package or an index was refused: a stable `code` and a plain sentence.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Refusal {
    pub code: &'static str,
    pub reason: String,
}

impl Refusal {
    pub fn new(code: &'static str, reason: impl Into<String>) -> Self {
        Self {
            code,
            reason: reason.into(),
        }
    }
}

impl std::fmt::Display for Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.code, self.reason)
    }
}

impl std::error::Error for Refusal {}

/// Refusal codes (also the API's `error.code`).
pub mod code {
    /// The package is not a well-formed plugin (zip, manifest, paths, sizes).
    pub const INVALID: &str = "PLUGIN_INVALID";
    /// A file does not match the hash in the manifest, or is not named in it.
    pub const TAMPERED: &str = "PLUGIN_TAMPERED";
    /// A required signature is missing.
    pub const UNSIGNED: &str = "PLUGIN_UNSIGNED";
    /// Signed by a key the registry does not know (or no longer trusts).
    pub const UNKNOWN_KEY: &str = "PLUGIN_UNKNOWN_KEY";
    /// A signature does not verify.
    pub const BAD_SIGNATURE: &str = "PLUGIN_BAD_SIGNATURE";
    /// The version or its publisher is revoked in the index.
    pub const REVOKED: &str = "PLUGIN_REVOKED";
    /// The marketplace's countersignature is fine but the version is not in the index.
    pub const NOT_IN_INDEX: &str = "PLUGIN_NOT_IN_INDEX";
    /// `engines.opencanvas` does not include this server.
    pub const INCOMPATIBLE: &str = "PLUGIN_INCOMPATIBLE";
    /// The index is not signed by the registry's keys.
    pub const INDEX_SIGNATURE: &str = "INDEX_BAD_SIGNATURE";
    /// The index is older than the one the server has.
    pub const INDEX_ROLLBACK: &str = "INDEX_ROLLBACK";
    /// The index is past its `expires`.
    pub const INDEX_EXPIRED: &str = "INDEX_EXPIRED";
    /// The index is not well formed.
    pub const INDEX_INVALID: &str = "INDEX_INVALID";
}

/// `sha384-<base64>` (Subresource Integrity form) of `bytes`.
pub fn sri_sha384(bytes: &[u8]) -> String {
    use base64::Engine;
    format!(
        "sha384-{}",
        base64::engine::general_purpose::STANDARD.encode(Sha384::digest(bytes))
    )
}

/// Canonical JSON: object keys sorted by their UTF-8 bytes, no whitespace. Signatures are over
/// this form, so it does not depend on how a serializer orders maps.
pub fn canonical_json(v: &Value) -> Vec<u8> {
    let mut out = Vec::new();
    write_canonical(v, &mut out);
    out
}

fn write_canonical(v: &Value, out: &mut Vec<u8>) {
    match v {
        Value::Object(m) => {
            let mut keys: Vec<&String> = m.keys().collect();
            keys.sort();
            out.push(b'{');
            for (i, k) in keys.into_iter().enumerate() {
                if i > 0 {
                    out.push(b',');
                }
                out.extend(serde_json::to_vec(k).unwrap_or_default());
                out.push(b':');
                write_canonical(&m[k], out);
            }
            out.push(b'}');
        }
        Value::Array(a) => {
            out.push(b'[');
            for (i, x) in a.iter().enumerate() {
                if i > 0 {
                    out.push(b',');
                }
                write_canonical(x, out);
            }
            out.push(b']');
        }
        other => out.extend(serde_json::to_vec(other).unwrap_or_default()),
    }
}

/// A path inside a package: relative, no `.`/`..`, plain characters, at most 200 bytes.
pub fn safe_rel_path(p: &str) -> bool {
    !p.is_empty()
        && p.len() <= 200
        && !p.starts_with('/')
        && !p.contains('\\')
        && p.split('/').all(|s| !s.is_empty() && s != "." && s != "..")
        && p.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-' | b'/'))
}

/// An HTTPS origin with no path, credentials or wildcard.
pub fn origin_ok(o: &str) -> bool {
    let Some(rest) = o.strip_prefix("https://") else {
        return false;
    };
    !rest.is_empty()
        && !rest.contains(['/', '?', '#', '@', '*', ' '])
        && rest
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b':'))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn canonical_json_sorts_keys_at_every_level() {
        let v = json!({"b": 1, "a": {"d": [true, null], "c": "x"}});
        assert_eq!(
            String::from_utf8(canonical_json(&v)).unwrap(),
            r#"{"a":{"c":"x","d":[true,null]},"b":1}"#
        );
    }

    #[test]
    fn paths_and_origins() {
        assert!(safe_rel_path("ui/view.js"));
        for bad in ["/etc/passwd", "../x", "a/./b", "a//b", "a\\b", "a b", ""] {
            assert!(!safe_rel_path(bad), "{bad}");
        }
        assert!(origin_ok("https://api.github.com"));
        assert!(origin_ok("https://localhost:8443"));
        for bad in [
            "http://x.example",
            "https://x.example/",
            "https://*.x.example",
            "https://u@x.example",
        ] {
            assert!(!origin_ok(bad), "{bad}");
        }
    }
}
