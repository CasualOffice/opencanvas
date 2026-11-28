// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 CasualOffice

//! The signed registry index (PLUG-02, ADR-083, docs/38 §4.2): a small TUF-style chain.
//!
//! ```json
//! {
//!   "root": {"signed": {"type": "opencanvas-root", "registry": "marketplace", "version": 1,
//!                       "expires": 1893456000, "timestamp": ["ed25519:…"], "marketplace": ["ed25519:…"]},
//!            "signatures": [{"keyid": "…", "sig": "…"}]},
//!   "signed": {"type": "opencanvas-index", "registry": "marketplace", "version": 2184,
//!              "issued": 1764320000, "expires": 1764924800,
//!              "publishers": {"kestrel": {"name": "Kestrel Dev", "verified": true, "keys": ["ed25519:…"]}},
//!              "plugins": [{"id": "kestrel.github-issues", "version": "3.1.0", "manifest": "sha384-…",
//!                           "package": "packages/kestrel.github-issues-3.1.0.ocplugin", …}],
//!              "revoked": {"plugins": [{"id": "…", "version": "1.0.6", "reason": "…", "at": 1764200000}],
//!                          "publishers": [], "keys": []}},
//!   "signatures": [{"keyid": "…", "sig": "…"}]
//! }
//! ```
//!
//! The *root* (signed offline by a key the operator pins, or that ships in a release) names the
//! online *timestamp* keys that sign the index and the *marketplace* keys that countersign
//! reviewed packages. A server refuses an index that is not signed along that chain, that is
//! older than the one it has (rollback), or that is past `expires` (freeze). Signatures are over
//! the canonical JSON of each `signed` object.

use std::collections::BTreeMap;

use serde::Serialize;
use serde_json::{Value, json};

use crate::keys::{PublicKey, Purpose, SecretKey};
use crate::manifest::Manifest;
use crate::package::{Package, Sig};
use crate::{Refusal, canonical_json, code, sri_sha384};

/// Largest index file.
pub const MAX_INDEX_BYTES: usize = 8 * 1024 * 1024;
/// How long an index stays valid when the CLI builds one (docs/38 §4.2: 7 days).
pub const DEFAULT_EXPIRY_SECS: i64 = 7 * 24 * 3600;

/// A publisher the registry knows, with its registered keys.
#[derive(Debug, Clone, Serialize)]
pub struct PublisherEntry {
    pub name: String,
    pub verified: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(skip)]
    pub keys: Vec<PublicKey>,
}

/// A revocation: of one version (`version` set), of every version of a plugin, of a
/// publisher, or of a key.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct Revocation {
    pub id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    pub reason: String,
    pub at: i64,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct Revoked {
    pub plugins: Vec<Revocation>,
    pub publishers: Vec<Revocation>,
    /// `id` is the key id.
    pub keys: Vec<Revocation>,
}

impl Revoked {
    /// The revocation that applies to `id@version` from `publisher`, if any.
    pub fn find(&self, id: &str, version: &str, publisher: &str) -> Option<&Revocation> {
        self.plugins
            .iter()
            .find(|r| r.id == id && r.version.as_deref().is_none_or(|v| v == version))
            .or_else(|| self.publishers.iter().find(|r| r.id == publisher))
    }

    fn key(&self, keyid: &str) -> Option<&Revocation> {
        self.keys.iter().find(|r| r.id == keyid)
    }
}

/// A verified index.
#[derive(Debug, Clone)]
pub struct Index {
    pub registry: String,
    pub version: u64,
    pub issued: i64,
    pub expires: i64,
    pub publishers: BTreeMap<String, PublisherEntry>,
    /// One entry per version, as the registry wrote it (checked: `id`, `version`, `manifest`).
    pub plugins: Vec<Value>,
    pub revoked: Revoked,
    pub marketplace_keys: Vec<PublicKey>,
    /// `sha384-…` of the canonical `signed` part: two indexes with one version must match.
    pub hash: String,
    /// The file as fetched.
    pub bytes: Vec<u8>,
}

fn bad(r: impl Into<String>) -> Refusal {
    Refusal::new(code::INDEX_INVALID, r)
}

fn keys(v: &Value, what: &str) -> Result<Vec<PublicKey>, Refusal> {
    v.as_array()
        .ok_or_else(|| bad(format!("{what} must be a list of keys")))?
        .iter()
        .map(|k| {
            k.as_str()
                .ok_or_else(|| bad(format!("{what} must be a list of keys")))
                .and_then(|s| PublicKey::parse(s).map_err(|e| bad(format!("{what}: {e}"))))
        })
        .collect()
}

/// Whether one of `sigs` is a valid signature by one of `trusted` over `signed`.
fn signed_by(signed: &Value, sigs: &Value, trusted: &[PublicKey], purpose: Purpose) -> bool {
    let payload = canonical_json(signed);
    sigs.as_array().is_some_and(|a| {
        a.iter().any(|s| {
            let (Some(id), Some(sig)) = (s["keyid"].as_str(), s["sig"].as_str()) else {
                return false;
            };
            trusted
                .iter()
                .any(|k| k.id() == id && k.verify(purpose, &payload, sig))
        })
    })
}

fn revocations(v: &Value) -> Result<Vec<Revocation>, Refusal> {
    let Some(a) = v.as_array() else {
        return Ok(vec![]);
    };
    a.iter()
        .map(|r| {
            Ok(Revocation {
                id: r["id"]
                    .as_str()
                    .ok_or_else(|| bad("a revocation needs an id"))?
                    .to_string(),
                version: r["version"].as_str().map(str::to_string),
                reason: r["reason"].as_str().unwrap_or("Revoked").to_string(),
                at: r["at"].as_i64().unwrap_or(0),
            })
        })
        .collect()
}

impl Index {
    /// Verifies `bytes` along the chain pinned root key → root → timestamp key → index, and
    /// that it is current at `now` (unix seconds) and not older than `current`, the index the
    /// server already has (its version and hash).
    pub fn verify(
        bytes: &[u8],
        root_keys: &[PublicKey],
        now: i64,
        current: Option<(u64, &str)>,
    ) -> Result<Self, Refusal> {
        if bytes.len() > MAX_INDEX_BYTES {
            return Err(bad("the index is larger than 8 MB"));
        }
        let doc: Value = serde_json::from_slice(bytes).map_err(|_| bad("the index is not JSON"))?;
        let root = &doc["root"]["signed"];
        if root["type"] != "opencanvas-root" {
            return Err(bad("the index carries no root"));
        }
        if !signed_by(root, &doc["root"]["signatures"], root_keys, Purpose::Root) {
            return Err(Refusal::new(
                code::INDEX_SIGNATURE,
                "the index's root is not signed by this registry's root key",
            ));
        }
        if root["expires"].as_i64().is_none_or(|e| e <= now) {
            return Err(Refusal::new(
                code::INDEX_EXPIRED,
                "the registry's root has expired",
            ));
        }
        let timestamp = keys(&root["timestamp"], "root.timestamp")?;
        let marketplace_keys = keys(&root["marketplace"], "root.marketplace")?;
        let signed = &doc["signed"];
        if signed["type"] != "opencanvas-index" {
            return Err(bad("not an OpenCanvas index"));
        }
        if !signed_by(signed, &doc["signatures"], &timestamp, Purpose::Index) {
            return Err(Refusal::new(
                code::INDEX_SIGNATURE,
                "the index is not signed by the registry's timestamp key",
            ));
        }
        let registry = signed["registry"].as_str().unwrap_or_default().to_string();
        if root["registry"].as_str() != Some(registry.as_str()) {
            return Err(bad("the index and its root name different registries"));
        }
        let version = signed["version"]
            .as_u64()
            .ok_or_else(|| bad("the index needs a version"))?;
        let expires = signed["expires"]
            .as_i64()
            .ok_or_else(|| bad("the index needs expires"))?;
        let hash = sri_sha384(&canonical_json(signed));
        if let Some((cur, cur_hash)) = current {
            if version < cur {
                return Err(Refusal::new(
                    code::INDEX_ROLLBACK,
                    format!("index version {version} is older than the installed version {cur}"),
                ));
            }
            if version == cur && hash != cur_hash {
                return Err(Refusal::new(
                    code::INDEX_ROLLBACK,
                    format!(
                        "index version {version} differs from the installed index of the same version"
                    ),
                ));
            }
        }
        if expires <= now {
            return Err(Refusal::new(
                code::INDEX_EXPIRED,
                format!("index version {version} expired (it must be refreshed at least weekly)"),
            ));
        }
        let mut publishers = BTreeMap::new();
        if let Some(m) = signed["publishers"].as_object() {
            for (id, p) in m {
                publishers.insert(
                    id.clone(),
                    PublisherEntry {
                        name: p["name"].as_str().unwrap_or(id).to_string(),
                        verified: p["verified"].as_bool().unwrap_or(false),
                        url: p["url"].as_str().map(str::to_string),
                        keys: keys(&p["keys"], &format!("publishers.{id}.keys"))?,
                    },
                );
            }
        }
        let plugins = signed["plugins"].as_array().cloned().unwrap_or_default();
        for e in &plugins {
            if !(e["id"].is_string() && e["version"].is_string() && e["manifest"].is_string()) {
                return Err(bad("every plugin entry needs id, version and manifest"));
            }
        }
        let r = &signed["revoked"];
        Ok(Self {
            registry,
            version,
            issued: signed["issued"].as_i64().unwrap_or(0),
            expires,
            publishers,
            plugins,
            revoked: Revoked {
                plugins: revocations(&r["plugins"])?,
                publishers: revocations(&r["publishers"])?,
                keys: revocations(&r["keys"])?,
            },
            marketplace_keys,
            hash,
            bytes: bytes.to_vec(),
        })
    }

    /// The entry for `id@version`.
    pub fn entry(&self, id: &str, version: &str) -> Option<&Value> {
        self.plugins
            .iter()
            .find(|e| e["id"] == id && e["version"] == version)
    }

    /// Every version of `id`, newest first.
    pub fn versions(&self, id: &str) -> Vec<&Value> {
        let mut v: Vec<&Value> = self.plugins.iter().filter(|e| e["id"] == id).collect();
        v.sort_by_key(|e| {
            std::cmp::Reverse(
                e["version"]
                    .as_str()
                    .and_then(|s| semver::Version::parse(s).ok()),
            )
        });
        v
    }
}

/// How much signing a source requires (docs/38 §4.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrustMode {
    /// The public marketplace: the publisher's signature by a key registered in the index and
    /// the marketplace's countersignature by a key in the root, and the version in the index.
    Both,
    /// A private registry the operator trusts with one key: one signature by a key in its root
    /// (or by the publisher's registered key), and the version in its index.
    SingleKey,
    /// A named private registry with `allow_unsigned = true` (operator only). Signatures that
    /// are present must still verify; revocations still apply.
    Unsigned,
}

/// What the checks found, shown on the Security tab.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Verdict {
    pub signed: bool,
    pub reviewed: bool,
    #[serde(rename = "publisherKey", skip_serializing_if = "Option::is_none")]
    pub publisher_key: Option<String>,
    #[serde(rename = "marketplaceKey", skip_serializing_if = "Option::is_none")]
    pub marketplace_key: Option<String>,
    #[serde(rename = "verifiedPublisher")]
    pub verified_publisher: bool,
    #[serde(rename = "indexVersion", skip_serializing_if = "Option::is_none")]
    pub index_version: Option<u64>,
}

/// A source's trust: its verified index (if any) and its mode.
#[derive(Debug, Clone, Copy)]
pub struct Trust<'a> {
    pub index: Option<&'a Index>,
    pub mode: TrustMode,
}

fn check_sig(
    sig: &Sig,
    candidates: &[PublicKey],
    payload: &[u8],
    purpose: Purpose,
    revoked: Option<&Revoked>,
    what: &str,
) -> Result<String, Refusal> {
    if let Some(r) = revoked.and_then(|r| r.key(&sig.keyid)) {
        return Err(Refusal::new(
            code::REVOKED,
            format!("the {what} key {} is revoked: {}", sig.keyid, r.reason),
        ));
    }
    let Some(k) = candidates.iter().find(|k| k.id() == sig.keyid) else {
        return Err(Refusal::new(
            code::UNKNOWN_KEY,
            format!(
                "the {what} signature is by key {}, which this registry does not know",
                sig.keyid
            ),
        ));
    };
    if !k.verify(purpose, payload, &sig.sig) {
        return Err(Refusal::new(
            code::BAD_SIGNATURE,
            format!("the {what} signature does not match the package"),
        ));
    }
    Ok(sig.keyid.clone())
}

impl Trust<'_> {
    /// Whether `pkg` may be installed from this source. Does not check `engines`.
    pub fn check(&self, pkg: &Package) -> Result<Verdict, Refusal> {
        let m = &pkg.manifest;
        let version = m.version.to_string();
        let mut v = Verdict::default();
        if let Some(ix) = self.index {
            v.index_version = Some(ix.version);
            if let Some(r) = ix.revoked.find(&m.id, &version, &m.publisher.id) {
                return Err(Refusal::new(
                    code::REVOKED,
                    format!("{} revoked it: {}", registry_title(&ix.registry), r.reason),
                ));
            }
        }
        let payload = pkg.manifest_hash.as_bytes();
        let publisher = self.index.and_then(|ix| ix.publishers.get(&m.publisher.id));
        v.verified_publisher = publisher.is_some_and(|p| p.verified);
        let publisher_keys = publisher.map(|p| p.keys.clone()).unwrap_or_default();
        let market_keys = self
            .index
            .map(|ix| ix.marketplace_keys.clone())
            .unwrap_or_default();
        let revoked = self.index.map(|ix| &ix.revoked);
        match self.mode {
            TrustMode::Both => {
                let ix = self.index.ok_or_else(|| {
                    Refusal::new(
                        code::UNSIGNED,
                        "no signed index to check the signatures against",
                    )
                })?;
                let ps = pkg.publisher_sig.as_ref().ok_or_else(|| {
                    Refusal::new(code::UNSIGNED, "the package has no publisher signature")
                })?;
                if publisher.is_none() {
                    return Err(Refusal::new(
                        code::UNKNOWN_KEY,
                        format!(
                            "the publisher {:?} is not registered with {}",
                            m.publisher.id,
                            registry_title(&ix.registry)
                        ),
                    ));
                }
                v.publisher_key = Some(check_sig(
                    ps,
                    &publisher_keys,
                    payload,
                    Purpose::Publisher,
                    revoked,
                    "publisher",
                )?);
                let ms = pkg.marketplace_sig.as_ref().ok_or_else(|| {
                    Refusal::new(
                        code::UNSIGNED,
                        "the package has no marketplace countersignature (it was not reviewed)",
                    )
                })?;
                v.marketplace_key = Some(check_sig(
                    ms,
                    &market_keys,
                    payload,
                    Purpose::Marketplace,
                    revoked,
                    "marketplace",
                )?);
                v.signed = true;
                v.reviewed = true;
                in_index(ix, m, &pkg.manifest_hash)?;
            }
            TrustMode::SingleKey => {
                let ix = self.index.ok_or_else(|| {
                    Refusal::new(
                        code::UNSIGNED,
                        "no signed index to check the signature against",
                    )
                })?;
                let mut ok = None;
                let mut first_err = None;
                for (sig, keys, purpose, what) in [
                    (
                        pkg.marketplace_sig.as_ref(),
                        &market_keys,
                        Purpose::Marketplace,
                        "registry",
                    ),
                    (
                        pkg.publisher_sig.as_ref(),
                        &publisher_keys,
                        Purpose::Publisher,
                        "publisher",
                    ),
                ] {
                    let Some(sig) = sig else { continue };
                    let mut keys = keys.clone();
                    if purpose == Purpose::Publisher {
                        keys.extend(market_keys.iter().cloned());
                    }
                    match check_sig(sig, &keys, payload, purpose, revoked, what) {
                        Ok(k) => {
                            ok = Some((k, purpose));
                            break;
                        }
                        Err(e) => {
                            first_err.get_or_insert(e);
                        }
                    }
                }
                match ok {
                    Some((k, Purpose::Marketplace)) => {
                        v.marketplace_key = Some(k);
                        v.reviewed = true;
                    }
                    Some((k, _)) => v.publisher_key = Some(k),
                    None => {
                        return Err(first_err.unwrap_or_else(|| {
                            Refusal::new(code::UNSIGNED, "the package is not signed")
                        }));
                    }
                }
                v.signed = true;
                in_index(ix, m, &pkg.manifest_hash)?;
            }
            TrustMode::Unsigned => {
                if let Some(ps) = &pkg.publisher_sig
                    && publisher.is_some()
                {
                    v.publisher_key = Some(check_sig(
                        ps,
                        &publisher_keys,
                        payload,
                        Purpose::Publisher,
                        revoked,
                        "publisher",
                    )?);
                    v.signed = true;
                }
            }
        }
        Ok(v)
    }
}

fn registry_title(r: &str) -> String {
    if r == "marketplace" {
        "the OpenCanvas Marketplace".into()
    } else {
        format!("the registry {r:?}")
    }
}

fn in_index(ix: &Index, m: &Manifest, hash: &str) -> Result<(), Refusal> {
    let version = m.version.to_string();
    let Some(e) = ix.entry(&m.id, &version) else {
        return Err(Refusal::new(
            code::NOT_IN_INDEX,
            format!(
                "{}@{version} is not in {} (index v{})",
                m.id,
                registry_title(&ix.registry),
                ix.version
            ),
        ));
    };
    if e["manifest"] != hash {
        return Err(Refusal::new(
            code::TAMPERED,
            format!("{}@{version} differs from the version in the index", m.id),
        ));
    }
    Ok(())
}

/// `engines.opencanvas` must include `server`.
pub fn check_engine(m: &Manifest, server: &semver::Version) -> Result<(), Refusal> {
    if m.compatible_with(server) {
        Ok(())
    } else {
        Err(Refusal::new(
            code::INCOMPATIBLE,
            format!(
                "{} {} needs OpenCanvas {}; this server runs {server}",
                m.title, m.version, m.engines_raw
            ),
        ))
    }
}

// ------------------------------------------------------------------ building (CLI, tests)

fn signature(key: &SecretKey, purpose: Purpose, signed: &Value) -> Value {
    json!({"keyid": key.id(), "sig": key.sign(purpose, &canonical_json(signed))})
}

/// A root document signed by `root_key`.
pub fn sign_root(
    root_key: &SecretKey,
    registry: &str,
    version: u64,
    expires: i64,
    timestamp: &[PublicKey],
    marketplace: &[PublicKey],
) -> Value {
    let signed = json!({
        "type": "opencanvas-root", "registry": registry, "version": version, "expires": expires,
        "timestamp": timestamp.iter().map(ToString::to_string).collect::<Vec<_>>(),
        "marketplace": marketplace.iter().map(ToString::to_string).collect::<Vec<_>>(),
    });
    json!({"signatures": [signature(root_key, Purpose::Root, &signed)], "signed": signed})
}

/// The index entry for a package at `package_path` (relative to the index).
pub fn entry_for(pkg: &Package, package_path: &str, updated: i64) -> Value {
    let mut e = pkg.manifest.describe();
    e["manifest"] = json!(pkg.manifest_hash);
    e["package"] = json!(package_path);
    e["sha256"] = json!(pkg.sha256);
    e["size"] = json!(pkg.size);
    e["updated"] = json!(updated);
    e["server"] = json!(pkg.manifest.permissions.server);
    e["signed"] = json!(pkg.publisher_sig.is_some() || pkg.marketplace_sig.is_some());
    e
}

/// Inputs of an index besides its packages: `{"publishers": {...}, "revoked": {...}}` as in the
/// index format, from the registry's own configuration.
pub fn sign_index(
    root: &Value,
    timestamp_key: &SecretKey,
    version: u64,
    issued: i64,
    expires: i64,
    plugins: Vec<Value>,
    config: &Value,
) -> Value {
    let signed = json!({
        "type": "opencanvas-index",
        "registry": root["signed"]["registry"],
        "version": version, "issued": issued, "expires": expires,
        "publishers": config.get("publishers").cloned().unwrap_or(json!({})),
        "plugins": plugins,
        "revoked": config.get("revoked").cloned().unwrap_or(json!({"plugins": [], "publishers": [], "keys": []})),
    });
    json!({"root": root, "signatures": [signature(timestamp_key, Purpose::Index, &signed)], "signed": signed})
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::package::tests::{packed, rezip};

    pub struct World {
        pub root: SecretKey,
        pub timestamp: SecretKey,
        pub market: SecretKey,
        pub publisher: SecretKey,
    }

    pub const NOW: i64 = 1_764_320_000;

    pub fn world() -> World {
        World {
            root: SecretKey::from_seed([1; 32]),
            timestamp: SecretKey::from_seed([2; 32]),
            market: SecretKey::from_seed([3; 32]),
            publisher: SecretKey::from_seed([4; 32]),
        }
    }

    impl World {
        pub fn root_doc(&self) -> Value {
            sign_root(
                &self.root,
                "marketplace",
                1,
                NOW + 365 * 86400,
                &[self.timestamp.public()],
                &[self.market.public()],
            )
        }

        pub fn signed_pkg(&self) -> Vec<u8> {
            let p = Package::read(&packed()).unwrap();
            let p = Package::read(&p.sign(Purpose::Publisher, &self.publisher).unwrap()).unwrap();
            p.sign(Purpose::Marketplace, &self.market).unwrap()
        }

        pub fn index(&self, version: u64, pkgs: &[&[u8]], revoked: Value) -> Vec<u8> {
            let entries = pkgs
                .iter()
                .map(|b| entry_for(&Package::read(b).unwrap(), "packages/x.ocplugin", NOW))
                .collect();
            let cfg = json!({"publishers": {"acme": {"name": "Acme", "verified": true,
                "keys": [self.publisher.public().to_string()]}}, "revoked": revoked});
            let doc = sign_index(
                &self.root_doc(),
                &self.timestamp,
                version,
                NOW,
                NOW + DEFAULT_EXPIRY_SECS,
                entries,
                &cfg,
            );
            serde_json::to_vec(&doc).unwrap()
        }
    }

    fn verify(w: &World, bytes: &[u8], current: Option<(u64, &str)>) -> Result<Index, Refusal> {
        Index::verify(bytes, &[w.root.public()], NOW + 60, current)
    }

    #[test]
    fn a_doubly_signed_package_in_the_index_is_trusted() {
        let w = world();
        let pkg = w.signed_pkg();
        let ix = verify(&w, &w.index(5, &[&pkg], json!({})), None).unwrap();
        let p = Package::read(&pkg).unwrap();
        let v = Trust {
            index: Some(&ix),
            mode: TrustMode::Both,
        }
        .check(&p)
        .unwrap();
        assert!(v.signed && v.reviewed && v.verified_publisher);
        assert_eq!(v.publisher_key, Some(w.publisher.id()));
        assert_eq!(v.index_version, Some(5));
    }

    #[test]
    fn a_missing_signature_is_refused() {
        let w = world();
        let only_pub = Package::read(&packed())
            .unwrap()
            .sign(Purpose::Publisher, &w.publisher)
            .unwrap();
        let ix = verify(&w, &w.index(5, &[&only_pub], json!({})), None).unwrap();
        let t = Trust {
            index: Some(&ix),
            mode: TrustMode::Both,
        };
        let r = t.check(&Package::read(&only_pub).unwrap()).unwrap_err();
        assert_eq!(r.code, code::UNSIGNED);
        assert!(r.reason.contains("countersignature"), "{r}");
        let r = t.check(&Package::read(&packed()).unwrap()).unwrap_err();
        assert_eq!(r.code, code::UNSIGNED);
        assert!(r.reason.contains("publisher signature"), "{r}");
    }

    #[test]
    fn a_signature_by_an_unregistered_key_is_refused() {
        let w = world();
        let stranger = SecretKey::from_seed([9; 32]);
        let p = Package::read(&packed()).unwrap();
        let p = Package::read(&p.sign(Purpose::Publisher, &stranger).unwrap()).unwrap();
        let pkg = p.sign(Purpose::Marketplace, &w.market).unwrap();
        let ix = verify(&w, &w.index(5, &[&pkg], json!({})), None).unwrap();
        let r = Trust {
            index: Some(&ix),
            mode: TrustMode::Both,
        }
        .check(&Package::read(&pkg).unwrap())
        .unwrap_err();
        assert_eq!(r.code, code::UNKNOWN_KEY, "{r}");
        // A marketplace signature by a publisher's key is not a countersignature.
        let p = Package::read(&packed()).unwrap();
        let p = Package::read(&p.sign(Purpose::Publisher, &w.publisher).unwrap()).unwrap();
        let pkg = p.sign(Purpose::Marketplace, &w.publisher).unwrap();
        let r = Trust {
            index: Some(&ix),
            mode: TrustMode::Both,
        }
        .check(&Package::read(&pkg).unwrap())
        .unwrap_err();
        assert_eq!(r.code, code::UNKNOWN_KEY, "{r}");
    }

    #[test]
    fn a_forged_signature_is_refused() {
        let w = world();
        let pkg = w.signed_pkg();
        let forged = rezip(
            &pkg,
            |n, b| {
                if n == "signatures/publisher.sig" {
                    let mut v: Value = serde_json::from_slice(&b).unwrap();
                    let other = w.publisher.sign(Purpose::Publisher, b"something else");
                    v["sig"] = json!(other);
                    return Some(serde_json::to_vec(&v).unwrap());
                }
                Some(b)
            },
            &[],
        );
        let ix = verify(&w, &w.index(5, &[&pkg], json!({})), None).unwrap();
        let r = Trust {
            index: Some(&ix),
            mode: TrustMode::Both,
        }
        .check(&Package::read(&forged).unwrap())
        .unwrap_err();
        assert_eq!(r.code, code::BAD_SIGNATURE, "{r}");
    }

    #[test]
    fn an_older_index_is_refused_as_rollback_and_a_stale_one_as_frozen() {
        let w = world();
        let pkg = w.signed_pkg();
        let v7 = verify(&w, &w.index(7, &[&pkg], json!({})), None).unwrap();
        let r = verify(
            &w,
            &w.index(6, &[&pkg], json!({})),
            Some((v7.version, &v7.hash)),
        )
        .unwrap_err();
        assert_eq!(r.code, code::INDEX_ROLLBACK, "{r}");
        // Same version, different content.
        let r = verify(
            &w,
            &w.index(7, &[], json!({})),
            Some((v7.version, &v7.hash)),
        )
        .unwrap_err();
        assert_eq!(r.code, code::INDEX_ROLLBACK, "{r}");
        // Same index again is fine; a newer one is fine.
        assert!(verify(&w, &v7.bytes, Some((7, &v7.hash))).is_ok());
        assert!(verify(&w, &w.index(8, &[], json!({})), Some((7, &v7.hash))).is_ok());
        let r = Index::verify(
            &v7.bytes,
            &[w.root.public()],
            NOW + DEFAULT_EXPIRY_SECS + 1,
            None,
        )
        .unwrap_err();
        assert_eq!(r.code, code::INDEX_EXPIRED, "{r}");
    }

    #[test]
    fn an_index_not_signed_along_the_chain_is_refused() {
        let w = world();
        let bytes = w.index(5, &[], json!({}));
        let other_root = SecretKey::from_seed([10; 32]).public();
        let r = Index::verify(&bytes, &[other_root], NOW, None).unwrap_err();
        assert_eq!(r.code, code::INDEX_SIGNATURE);
        let mut doc: Value = serde_json::from_slice(&bytes).unwrap();
        doc["signed"]["version"] = json!(9999);
        let r = verify(&w, &serde_json::to_vec(&doc).unwrap(), None).unwrap_err();
        assert_eq!(r.code, code::INDEX_SIGNATURE, "{r}");
    }

    #[test]
    fn revoked_versions_publishers_and_keys_are_refused() {
        let w = world();
        let pkg = w.signed_pkg();
        let p = Package::read(&pkg).unwrap();
        for revoked in [
            json!({"plugins": [{"id": "acme.lanes", "version": "1.0.0", "reason": "Sent content to an undeclared origin.", "at": NOW}]}),
            json!({"plugins": [{"id": "acme.lanes", "reason": "Malware", "at": NOW}]}),
            json!({"publishers": [{"id": "acme", "reason": "Account taken over", "at": NOW}]}),
            json!({"keys": [{"id": w.publisher.id(), "reason": "Key lost", "at": NOW}]}),
        ] {
            let ix = verify(&w, &w.index(5, &[&pkg], revoked.clone()), None).unwrap();
            let r = Trust {
                index: Some(&ix),
                mode: TrustMode::Both,
            }
            .check(&p)
            .unwrap_err();
            assert_eq!(r.code, code::REVOKED, "{revoked}: {r}");
        }
        // Another version's revocation does not apply.
        let ix = verify(&w, &w.index(5, &[&pkg], json!({"plugins": [{"id": "acme.lanes", "version": "0.9.0", "reason": "x", "at": NOW}]})), None).unwrap();
        assert!(
            Trust {
                index: Some(&ix),
                mode: TrustMode::Both
            }
            .check(&p)
            .is_ok()
        );
    }

    #[test]
    fn a_signed_version_missing_from_the_index_is_refused() {
        let w = world();
        let pkg = w.signed_pkg();
        let ix = verify(&w, &w.index(5, &[], json!({})), None).unwrap();
        let r = Trust {
            index: Some(&ix),
            mode: TrustMode::Both,
        }
        .check(&Package::read(&pkg).unwrap())
        .unwrap_err();
        assert_eq!(r.code, code::NOT_IN_INDEX, "{r}");
    }

    #[test]
    fn private_registries_take_one_key_or_none() {
        let w = world();
        let p = Package::read(&packed()).unwrap();
        let one = p.sign(Purpose::Marketplace, &w.market).unwrap();
        let ix = verify(&w, &w.index(5, &[&one], json!({})), None).unwrap();
        let single = Trust {
            index: Some(&ix),
            mode: TrustMode::SingleKey,
        };
        assert!(single.check(&Package::read(&one).unwrap()).unwrap().signed);
        assert_eq!(single.check(&p).unwrap_err().code, code::UNSIGNED);
        // Both mode refuses the same package.
        assert!(
            Trust {
                index: Some(&ix),
                mode: TrustMode::Both
            }
            .check(&Package::read(&one).unwrap())
            .is_err()
        );
        let open = Trust {
            index: None,
            mode: TrustMode::Unsigned,
        };
        assert!(!open.check(&p).unwrap().signed);
    }

    #[test]
    fn engines_are_checked() {
        let p = Package::read(&packed()).unwrap();
        assert!(check_engine(&p.manifest, &semver::Version::new(0, 5, 2)).is_ok());
        let r = check_engine(&p.manifest, &semver::Version::new(0, 4, 4)).unwrap_err();
        assert_eq!(r.code, code::INCOMPATIBLE);
        assert!(r.reason.contains("this server runs 0.4.4"), "{r}");
    }
}
