// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 CasualOffice

//! The `.ocplugin` package (PLUG-01): a zip with `plugin.json`, the files it names, and
//! `signatures/publisher.sig` and `signatures/marketplace.sig` (PLUG-02).
//!
//! [`Package::read`] refuses anything that is not exactly what the manifest describes: a
//! changed byte, a file it does not name, a file it names that is missing, a path out of the
//! package, a symlink, a zip bomb. Signatures are checked separately against a registry's
//! index ([`crate::index::Trust`]), because which keys count depends on where it came from.
//!
//! A signature is Ed25519 over `opencanvas-sig-v1 \0 publisher|marketplace \0 <manifest hash>`,
//! where the manifest hash is the `sha384-…` of the exact `plugin.json` bytes, which in turn
//! hold every other file's hash.

use std::collections::BTreeMap;
use std::io::{Cursor, Read, Write};
use std::path::Path;

use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

use crate::keys::{Purpose, SecretKey};
use crate::manifest::{MAX_MANIFEST_BYTES, Manifest};
use crate::{Refusal, canonical_json, code, safe_rel_path, sri_sha384};

/// Largest package (compressed).
pub const MAX_PACKAGE_BYTES: usize = 20 * 1024 * 1024;
/// Largest single file, uncompressed.
pub const MAX_FILE_BYTES: u64 = 16 * 1024 * 1024;
/// Largest total, uncompressed.
pub const MAX_TOTAL_BYTES: u64 = 64 * 1024 * 1024;
/// Most entries in the zip.
pub const MAX_ENTRIES: usize = 300;
/// Largest screenshot.
pub const MAX_SCREENSHOT_BYTES: usize = 512 * 1024;

pub const PUBLISHER_SIG: &str = "signatures/publisher.sig";
pub const MARKETPLACE_SIG: &str = "signatures/marketplace.sig";

/// One signature file: `{"alg": "ed25519", "keyid": "…", "sig": "<base64>"}`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sig {
    pub keyid: String,
    pub sig: String,
}

impl Sig {
    fn parse(bytes: &[u8], name: &str) -> Result<Self, Refusal> {
        let bad = || Refusal::new(code::INVALID, format!("{name} is not a signature file"));
        let v: Value = serde_json::from_slice(bytes).map_err(|_| bad())?;
        if v["alg"] != "ed25519" {
            return Err(Refusal::new(
                code::INVALID,
                format!("{name}: only ed25519 signatures are accepted"),
            ));
        }
        Ok(Self {
            keyid: v["keyid"].as_str().ok_or_else(bad)?.to_string(),
            sig: v["sig"].as_str().ok_or_else(bad)?.to_string(),
        })
    }

    fn to_bytes(&self) -> Vec<u8> {
        canonical_json(&json!({"alg": "ed25519", "keyid": self.keyid, "sig": self.sig}))
    }
}

/// A package whose every file matched its manifest.
#[derive(Debug, Clone)]
pub struct Package {
    pub manifest: Manifest,
    pub manifest_bytes: Vec<u8>,
    /// `sha384-…` of `plugin.json`: what both signatures and the index entry name.
    pub manifest_hash: String,
    /// Hex SHA-256 of the whole package, for display.
    pub sha256: String,
    pub size: usize,
    pub files: BTreeMap<String, Vec<u8>>,
    pub publisher_sig: Option<Sig>,
    pub marketplace_sig: Option<Sig>,
}

fn invalid(r: impl Into<String>) -> Refusal {
    Refusal::new(code::INVALID, r)
}

fn tampered(r: impl Into<String>) -> Refusal {
    Refusal::new(code::TAMPERED, r)
}

/// An icon may not carry script: no `<script>`, event attributes, `javascript:` or
/// `<foreignObject>`, and no external references.
pub fn svg_is_inert(svg: &[u8]) -> bool {
    let Ok(s) = std::str::from_utf8(svg) else {
        return false;
    };
    // The SVG and XLink namespaces are the only URLs an icon may hold.
    let l = s
        .to_ascii_lowercase()
        .replace("http://www.w3.org/2000/svg", "")
        .replace("http://www.w3.org/1999/xlink", "");
    let forbidden = [
        "<script",
        "javascript:",
        "<foreignobject",
        "<iframe",
        "<!entity",
        "http:",
        "https:",
        "data:",
    ];
    if !l.contains("<svg") || forbidden.iter().any(|p| l.contains(p)) {
        return false;
    }
    // ` on…=` attributes.
    let b = l.as_bytes();
    for i in 0..b.len().saturating_sub(3) {
        if b[i].is_ascii_whitespace() && b[i + 1] == b'o' && b[i + 2] == b'n' {
            let rest = &b[i + 3..];
            let n = rest.iter().take_while(|c| c.is_ascii_alphabetic()).count();
            if n > 0 && rest[n..].iter().find(|c| !c.is_ascii_whitespace()) == Some(&b'=') {
                return false;
            }
        }
    }
    true
}

impl Package {
    /// Reads and checks a package. Signatures are read, not verified.
    pub fn read(bytes: &[u8]) -> Result<Self, Refusal> {
        if bytes.len() > MAX_PACKAGE_BYTES {
            return Err(invalid(format!(
                "the package is larger than {} MB",
                MAX_PACKAGE_BYTES / 1024 / 1024
            )));
        }
        let mut zip = ZipArchive::new(Cursor::new(bytes))
            .map_err(|_| invalid("the package is not a zip file"))?;
        if zip.len() > MAX_ENTRIES {
            return Err(invalid(format!(
                "the package has more than {MAX_ENTRIES} entries"
            )));
        }
        let mut entries: BTreeMap<String, Vec<u8>> = BTreeMap::new();
        let mut total = 0u64;
        for i in 0..zip.len() {
            let f = zip
                .by_index(i)
                .map_err(|_| invalid("the package has a broken entry"))?;
            let name = f
                .name()
                .map_err(|_| invalid("the package has an entry with a bad name"))?
                .to_string();
            if f.is_dir() {
                continue;
            }
            if f.is_symlink() {
                return Err(invalid(format!("{name} is a symbolic link")));
            }
            if !safe_rel_path(&name) {
                return Err(invalid(format!(
                    "{name:?} is not a path inside the package"
                )));
            }
            if f.size() > MAX_FILE_BYTES {
                return Err(invalid(format!("{name} is larger than 16 MB")));
            }
            let mut buf = Vec::new();
            f.take(MAX_FILE_BYTES + 1)
                .read_to_end(&mut buf)
                .map_err(|_| invalid(format!("{name} cannot be read")))?;
            total += buf.len() as u64;
            if buf.len() as u64 > MAX_FILE_BYTES || total > MAX_TOTAL_BYTES {
                return Err(invalid("the package unpacks to more than 64 MB"));
            }
            if entries.insert(name.clone(), buf).is_some() {
                return Err(invalid(format!("{name} is in the package twice")));
            }
        }
        let manifest_bytes = entries
            .remove("plugin.json")
            .ok_or_else(|| invalid("the package has no plugin.json"))?;
        if manifest_bytes.len() > MAX_MANIFEST_BYTES {
            return Err(invalid("plugin.json is too large"));
        }
        let manifest = Manifest::parse(&manifest_bytes).map_err(invalid)?;
        let mut publisher_sig = None;
        let mut marketplace_sig = None;
        let mut files = BTreeMap::new();
        for (name, data) in entries {
            if let Some(rest) = name.strip_prefix("signatures/") {
                if data.len() > 4096 {
                    return Err(invalid(format!("{name} is too large")));
                }
                match rest {
                    "publisher.sig" => publisher_sig = Some(Sig::parse(&data, &name)?),
                    "marketplace.sig" => marketplace_sig = Some(Sig::parse(&data, &name)?),
                    _ => return Err(tampered(format!("{name} is not named in plugin.json"))),
                }
                continue;
            }
            let Some(want) = manifest.files.get(&name) else {
                return Err(tampered(format!("{name} is not named in plugin.json")));
            };
            let got = sri_sha384(&data);
            if &got != want {
                return Err(tampered(format!(
                    "{name} does not match its hash in plugin.json (changed after signing)"
                )));
            }
            files.insert(name, data);
        }
        if let Some(missing) = manifest.files.keys().find(|p| !files.contains_key(*p)) {
            return Err(tampered(format!(
                "{missing} is named in plugin.json but missing"
            )));
        }
        if let Some(icon) = &manifest.icon
            && !svg_is_inert(&files[icon])
        {
            return Err(invalid(format!(
                "{icon} must be a plain SVG with no script or links"
            )));
        }
        for s in &manifest.screenshots {
            let png = &files[s];
            if !png.starts_with(b"\x89PNG\r\n\x1a\n") || png.len() > MAX_SCREENSHOT_BYTES {
                return Err(invalid(format!("{s} must be a PNG of at most 512 KB")));
            }
        }
        Ok(Self {
            manifest_hash: sri_sha384(&manifest_bytes),
            sha256: hex::encode(Sha256::digest(bytes)),
            size: bytes.len(),
            manifest,
            manifest_bytes,
            files,
            publisher_sig,
            marketplace_sig,
        })
    }

    /// The package with `key`'s signature for `purpose` (`Publisher` or `Marketplace`) added,
    /// replacing an earlier one of the same kind.
    pub fn sign(&self, purpose: Purpose, key: &SecretKey) -> Result<Vec<u8>, String> {
        let sig = Sig {
            keyid: key.id(),
            sig: key.sign(purpose, self.manifest_hash.as_bytes()),
        };
        let (mut p, mut m) = (self.publisher_sig.clone(), self.marketplace_sig.clone());
        match purpose {
            Purpose::Publisher => p = Some(sig),
            Purpose::Marketplace => m = Some(sig),
            _ => return Err("packages carry publisher and marketplace signatures only".into()),
        }
        write_zip(&self.manifest_bytes, &self.files, p.as_ref(), m.as_ref())
    }

    /// `<id>-<version>.ocplugin`.
    pub fn file_name(&self) -> String {
        format!("{}-{}.ocplugin", self.manifest.id, self.manifest.version)
    }
}

/// Deterministic zip: sorted entries, fixed timestamps.
fn write_zip(
    manifest: &[u8],
    files: &BTreeMap<String, Vec<u8>>,
    publisher: Option<&Sig>,
    marketplace: Option<&Sig>,
) -> Result<Vec<u8>, String> {
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    let opt = SimpleFileOptions::default()
        .compression_method(CompressionMethod::Deflated)
        .last_modified_time(zip::DateTime::default());
    let mut put = |name: &str, data: &[u8]| -> Result<(), String> {
        zip.start_file(name, opt).map_err(|e| e.to_string())?;
        zip.write_all(data).map_err(|e| e.to_string())
    };
    put("plugin.json", manifest)?;
    for (name, data) in files {
        put(name, data)?;
    }
    if let Some(s) = publisher {
        put(PUBLISHER_SIG, &s.to_bytes())?;
    }
    if let Some(s) = marketplace {
        put(MARKETPLACE_SIG, &s.to_bytes())?;
    }
    zip.finish()
        .map(|c| c.into_inner())
        .map_err(|e| e.to_string())
}

fn walk(root: &Path, dir: &Path, out: &mut BTreeMap<String, Vec<u8>>) -> Result<(), String> {
    let mut entries: Vec<_> = std::fs::read_dir(dir)
        .map_err(|e| format!("{}: {e}", dir.display()))?
        .filter_map(Result::ok)
        .collect();
    entries.sort_by_key(|e| e.file_name());
    for e in entries {
        let name = e.file_name().to_string_lossy().to_string();
        if name.starts_with('.') {
            continue;
        }
        let path = e.path();
        let ft = e.file_type().map_err(|e| e.to_string())?;
        if ft.is_symlink() {
            return Err(format!("{} is a symbolic link", path.display()));
        }
        let rel = path
            .strip_prefix(root)
            .map_err(|e| e.to_string())?
            .to_string_lossy()
            .replace('\\', "/");
        if ft.is_dir() {
            if rel == "signatures" {
                continue;
            }
            walk(root, &path, out)?;
        } else if rel != "plugin.json" && !rel.ends_with(".ocplugin") {
            if out.len() >= MAX_ENTRIES {
                return Err(format!("more than {MAX_ENTRIES} files"));
            }
            out.insert(rel, std::fs::read(&path).map_err(|e| e.to_string())?);
        }
    }
    Ok(())
}

/// Packs a directory holding `plugin.json` and the files: fills in `files` with every file's
/// hash (dot files, `signatures/` and `*.ocplugin` left out), writes the manifest in canonical
/// form, and checks the result as [`Package::read`] would. Unsigned.
pub fn pack_dir(dir: &Path) -> Result<Vec<u8>, String> {
    let raw = std::fs::read(dir.join("plugin.json"))
        .map_err(|e| format!("{}: {e}", dir.join("plugin.json").display()))?;
    let mut manifest: Value =
        serde_json::from_slice(&raw).map_err(|e| format!("plugin.json is not JSON: {e}"))?;
    let mut files = BTreeMap::new();
    walk(dir, dir, &mut files)?;
    pack(&mut manifest, files)
}

/// Packs a manifest and its files (see [`pack_dir`]).
pub fn pack(manifest: &mut Value, files: BTreeMap<String, Vec<u8>>) -> Result<Vec<u8>, String> {
    let hashes: serde_json::Map<String, Value> = files
        .iter()
        .map(|(p, b)| (p.clone(), Value::String(sri_sha384(b))))
        .collect();
    manifest["files"] = Value::Object(hashes);
    let bytes = canonical_json(manifest);
    let out = write_zip(&bytes, &files, None, None)?;
    Package::read(&out).map_err(|r| r.reason)?;
    Ok(out)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub fn files() -> BTreeMap<String, Vec<u8>> {
        BTreeMap::from([
            ("ui/lanes.js".to_string(), b"export default {}".to_vec()),
            ("README.md".to_string(), b"# Lanes".to_vec()),
        ])
    }

    pub fn packed() -> Vec<u8> {
        let mut m = crate::manifest::tests::sample();
        pack(&mut m, files()).unwrap()
    }

    /// Rewrites one entry of a zip, keeping the rest byte for byte.
    pub fn rezip(
        pkg: &[u8],
        edit: impl Fn(&str, Vec<u8>) -> Option<Vec<u8>>,
        add: &[(&str, &[u8])],
    ) -> Vec<u8> {
        let mut zip = ZipArchive::new(Cursor::new(pkg)).unwrap();
        let mut w = ZipWriter::new(Cursor::new(Vec::new()));
        for i in 0..zip.len() {
            let mut f = zip.by_index(i).unwrap();
            let name = f.name().unwrap().to_string();
            let mut buf = Vec::new();
            f.read_to_end(&mut buf).unwrap();
            if let Some(b) = edit(&name, buf) {
                w.start_file(name, SimpleFileOptions::default()).unwrap();
                w.write_all(&b).unwrap();
            }
        }
        for (n, b) in add {
            w.start_file(*n, SimpleFileOptions::default()).unwrap();
            w.write_all(b).unwrap();
        }
        w.finish().unwrap().into_inner()
    }

    #[test]
    fn a_packed_plugin_reads_back_with_hashes_filled_in() {
        let pkg = packed();
        let p = Package::read(&pkg).unwrap();
        assert_eq!(p.manifest.files.len(), 2);
        assert_eq!(p.files["ui/lanes.js"], b"export default {}");
        assert!(p.publisher_sig.is_none() && p.marketplace_sig.is_none());
        assert_eq!(p.file_name(), "acme.lanes-1.0.0.ocplugin");
        // Deterministic: packing twice gives the same bytes.
        assert_eq!(pkg, packed());
    }

    #[test]
    fn one_changed_byte_is_refused_as_tampered() {
        let pkg = rezip(
            &packed(),
            |n, mut b| {
                if n == "ui/lanes.js" {
                    b[0] ^= 1;
                }
                Some(b)
            },
            &[],
        );
        let r = Package::read(&pkg).unwrap_err();
        assert_eq!(r.code, code::TAMPERED, "{r}");
        assert!(r.reason.contains("ui/lanes.js"), "{r}");
    }

    #[test]
    fn extra_and_missing_files_are_refused() {
        let extra = rezip(&packed(), |_, b| Some(b), &[("ui/extra.js", b"x")]);
        let r = Package::read(&extra).unwrap_err();
        assert_eq!(r.code, code::TAMPERED);
        assert!(r.reason.contains("not named"), "{r}");
        let missing = rezip(&packed(), |n, b| (n != "README.md").then_some(b), &[]);
        let r = Package::read(&missing).unwrap_err();
        assert!(r.reason.contains("missing"), "{r}");
        let evil = rezip(&packed(), |_, b| Some(b), &[("../evil.js", b"x")]);
        assert_eq!(Package::read(&evil).unwrap_err().code, code::INVALID);
        assert_eq!(Package::read(b"not a zip").unwrap_err().code, code::INVALID);
    }

    #[test]
    fn icons_must_be_inert_svg() {
        assert!(svg_is_inert(
            br#"<svg xmlns="http://www.w3.org/2000/svg"><path d="M0 0"/></svg>"#
        ));
        for bad in [
            &br#"<svg><script>alert(1)</script></svg>"#[..],
            br#"<svg onload="x()"></svg>"#,
            br#"<svg><a href="javascript:x()"/></svg>"#,
            br#"<svg><image href="https://track.example/p.png"/></svg>"#,
            b"not svg",
        ] {
            assert!(!svg_is_inert(bad), "{}", String::from_utf8_lossy(bad));
        }
    }
}
