// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 CasualOffice

//! `oc-plugin`: pack, sign and verify OpenCanvas plugins, and build a signed registry index
//! (PLUG-01, PLUG-02, EXT-08; ADR-083, docs/38 §4.2 and §5.9).
//!
//! ```text
//! oc-plugin keygen <name>                          writes <name>.key (secret) and <name>.pub
//! oc-plugin pack <dir> [-o <file>]                 plugin.json + files → unsigned .ocplugin
//! oc-plugin pack-block <block-dir> [-o <file>]     a v0.2 block package (block.json) as a plugin
//! oc-plugin sign <pkg> --key <file> [--as publisher|marketplace] [-o <file>]
//! oc-plugin verify <pkg> [--index <file> --root-key <ed25519:…|file> [--mode both|single|unsigned]]
//! oc-plugin root --key <root.key> --registry <name> --timestamp <pub> --marketplace <pub>
//!                [--version N] [--expires-days 365] -o root.json
//! oc-plugin registry build <dir> --root root.json --timestamp-key <file> [--config registry.json]
//!                [--version N] [--expires-days 7] -o index.json
//! ```
//!
//! Exit status: 0 done, 1 refused or failed (the reason on stderr), 2 usage.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use oc_plugin::index::{self, Index, Trust, TrustMode};
use oc_plugin::keys::{PublicKey, Purpose, SecretKey};
use oc_plugin::package::{self, Package};
use serde_json::{Value, json};

const USAGE: &str =
    "usage: oc-plugin keygen|pack|pack-block|sign|verify|root|registry build … (see --help)";

struct Args {
    pos: Vec<String>,
    opts: BTreeMap<String, String>,
}

fn parse(args: &[String]) -> Result<Args, String> {
    let mut pos = Vec::new();
    let mut opts = BTreeMap::new();
    let mut it = args.iter();
    while let Some(a) = it.next() {
        if let Some(k) = a
            .strip_prefix("--")
            .or_else(|| a.strip_prefix('-').filter(|k| k.len() == 1))
        {
            let v = it.next().ok_or_else(|| format!("{a} needs a value"))?;
            opts.insert(
                if k == "o" {
                    "out".into()
                } else {
                    k.to_string()
                },
                v.clone(),
            );
        } else {
            pos.push(a.clone());
        }
    }
    Ok(Args { pos, opts })
}

impl Args {
    fn need(&self, k: &str) -> Result<&str, String> {
        self.opts
            .get(k)
            .map(String::as_str)
            .ok_or_else(|| format!("--{k} is required"))
    }
    fn arg(&self, i: usize, what: &str) -> Result<&str, String> {
        self.pos
            .get(i)
            .map(String::as_str)
            .ok_or_else(|| format!("missing {what}"))
    }
    fn num(&self, k: &str) -> Result<Option<i64>, String> {
        self.opts
            .get(k)
            .map(|v| v.parse().map_err(|_| format!("--{k} takes a number")))
            .transpose()
    }
}

fn read(p: &str) -> Result<Vec<u8>, String> {
    std::fs::read(p).map_err(|e| format!("{p}: {e}"))
}

fn write(p: &Path, b: &[u8]) -> Result<(), String> {
    std::fs::write(p, b).map_err(|e| format!("{}: {e}", p.display()))
}

fn secret(p: &str) -> Result<SecretKey, String> {
    SecretKey::parse(&String::from_utf8_lossy(&read(p)?)).map_err(|e| format!("{p}: {e}"))
}

/// `ed25519:…` inline or a `.pub` file.
fn public(s: &str) -> Result<PublicKey, String> {
    if s.starts_with("ed25519:") {
        PublicKey::parse(s)
    } else {
        PublicKey::parse(&String::from_utf8_lossy(&read(s)?)).map_err(|e| format!("{s}: {e}"))
    }
}

fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

fn json_out(v: &Value) -> Vec<u8> {
    let mut b = serde_json::to_vec_pretty(v).unwrap_or_default();
    b.push(b'\n');
    b
}

fn keygen(a: &Args) -> Result<(), String> {
    let name = a.arg(1, "a key name")?;
    let k = SecretKey::generate()?;
    let key = PathBuf::from(format!("{name}.key"));
    if key.exists() {
        return Err(format!("{} exists; not overwriting a key", key.display()));
    }
    write(&key, format!("{}\n", k.encode()).as_bytes())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&key, std::fs::Permissions::from_mode(0o600));
    }
    write(
        Path::new(&format!("{name}.pub")),
        format!("{}\n", k.public()).as_bytes(),
    )?;
    println!("{name}.key (keep it secret)  {name}.pub  key id {}", k.id());
    Ok(())
}

fn out_path(a: &Args, pkg: &[u8]) -> Result<PathBuf, String> {
    match a.opts.get("out") {
        Some(o) => Ok(PathBuf::from(o)),
        None => Ok(PathBuf::from(
            Package::read(pkg).map_err(|r| r.to_string())?.file_name(),
        )),
    }
}

fn pack(a: &Args) -> Result<(), String> {
    let pkg = package::pack_dir(Path::new(a.arg(1, "a plugin directory")?))?;
    let out = out_path(a, &pkg)?;
    write(&out, &pkg)?;
    println!("{} ({} bytes, unsigned)", out.display(), pkg.len());
    Ok(())
}

/// A v0.2 block package (ADR-058: `block.json`, its bundle, preview, migrations) as a plugin
/// with one `blocks` entry, so it installs like any plugin (PLUG-A6).
fn pack_block(a: &Args) -> Result<(), String> {
    let dir = PathBuf::from(a.arg(1, "a block package directory")?);
    let bj: Value = serde_json::from_slice(&read(&dir.join("block.json").to_string_lossy())?)
        .map_err(|e| format!("block.json: {e}"))?;
    let ty = bj["type"].as_str().ok_or("block.json has no type")?;
    let (publisher, name) = ty
        .split_once('.')
        .ok_or("the block type is not publisher.name")?;
    let mut files = BTreeMap::new();
    let mut names: Vec<String> = vec!["block.json".into()];
    for k in ["entry", "preview"] {
        if let Some(p) = bj[k].as_str() {
            names.push(p.to_string());
        }
    }
    if let Some(p) = bj["migrations"].as_str() {
        names.push(p.to_string());
    }
    for n in names {
        files.insert(
            format!("blocks/{name}/{n}"),
            read(&dir.join(&n).to_string_lossy())?,
        );
    }
    let perms = &bj["permissions"];
    let mut permissions = json!({});
    if let Some(n) = perms["network"].as_array().filter(|n| !n.is_empty()) {
        permissions["network"] = json!(n);
    }
    if perms["members"] == "read" {
        permissions["members"] = json!(true);
    }
    let title = bj["title"].as_str().unwrap_or(name);
    let mut manifest = json!({
        "schema": 1, "id": ty, "version": bj["version"],
        "title": title,
        "summary": bj["description"].as_str().unwrap_or(title),
        "engines": {"opencanvas": a.opts.get("engines").map_or(">=0.5", String::as_str)},
        "publisher": {"id": publisher, "name": a.opts.get("publisher-name").map_or(publisher, String::as_str)},
        "categories": ["blocks"],
        "contributes": {"blocks": [format!("blocks/{name}/block.json")]},
        "permissions": permissions,
    });
    let pkg = package::pack(&mut manifest, files)?;
    let out = out_path(a, &pkg)?;
    write(&out, &pkg)?;
    println!("{} ({} bytes, unsigned)", out.display(), pkg.len());
    Ok(())
}

fn sign(a: &Args) -> Result<(), String> {
    let path = a.arg(1, "a package")?;
    let pkg = Package::read(&read(path)?).map_err(|r| r.to_string())?;
    let purpose = match a.opts.get("as").map_or("publisher", String::as_str) {
        "publisher" => Purpose::Publisher,
        "marketplace" => Purpose::Marketplace,
        o => return Err(format!("--as {o}: publisher or marketplace")),
    };
    let key = secret(a.need("key")?)?;
    let signed = pkg.sign(purpose, &key)?;
    let out = a.opts.get("out").map_or(path, String::as_str);
    write(Path::new(out), &signed)?;
    println!(
        "{out}: signed as {} by key {}",
        a.opts.get("as").map_or("publisher", String::as_str),
        key.id()
    );
    Ok(())
}

fn verify(a: &Args) -> Result<(), String> {
    let path = a.arg(1, "a package")?;
    let pkg = Package::read(&read(path)?).map_err(|r| r.to_string())?;
    let m = &pkg.manifest;
    println!(
        "{} {} by {} ({})",
        m.id,
        m.version,
        m.publisher.name,
        m.contributes.kinds().join(", ")
    );
    println!(
        "manifest {}  package sha256 {}",
        pkg.manifest_hash, pkg.sha256
    );
    println!(
        "permissions: {}",
        m.permissions
            .flat()
            .into_iter()
            .collect::<Vec<_>>()
            .join(", ")
    );
    let mode = match a.opts.get("mode").map_or("both", String::as_str) {
        "both" => TrustMode::Both,
        "single" => TrustMode::SingleKey,
        "unsigned" => TrustMode::Unsigned,
        o => return Err(format!("--mode {o}: both, single or unsigned")),
    };
    let ix = match a.opts.get("index") {
        Some(p) => {
            let root = public(a.need("root-key")?)?;
            Some(Index::verify(&read(p)?, &[root], now(), None).map_err(|r| r.to_string())?)
        }
        None => None,
    };
    if ix.is_none() && mode != TrustMode::Unsigned {
        println!(
            "files match plugin.json; signatures: publisher {}, marketplace {} (pass --index and --root-key to check them)",
            pkg.publisher_sig
                .as_ref()
                .map_or("none", |s| s.keyid.as_str()),
            pkg.marketplace_sig
                .as_ref()
                .map_or("none", |s| s.keyid.as_str()),
        );
        return Ok(());
    }
    let v = Trust {
        index: ix.as_ref(),
        mode,
    }
    .check(&pkg)
    .map_err(|r| r.to_string())?;
    println!("trusted: {}", serde_json::to_string(&v).unwrap_or_default());
    Ok(())
}

fn root(a: &Args) -> Result<(), String> {
    let key = secret(a.need("key")?)?;
    let doc = index::sign_root(
        &key,
        a.need("registry")?,
        a.num("version")?.unwrap_or(1) as u64,
        now() + a.num("expires-days")?.unwrap_or(365) * 86400,
        &[public(a.need("timestamp")?)?],
        &[public(a.need("marketplace")?)?],
    );
    write(Path::new(a.need("out")?), &json_out(&doc))?;
    println!(
        "{}: root for {:?} signed by {}",
        a.need("out")?,
        a.need("registry")?,
        key.id()
    );
    Ok(())
}

fn registry_build(a: &Args) -> Result<(), String> {
    let dir = PathBuf::from(a.arg(2, "a directory of .ocplugin files")?);
    let out = PathBuf::from(a.need("out")?);
    let root: Value =
        serde_json::from_slice(&read(a.need("root")?)?).map_err(|e| format!("root: {e}"))?;
    let key = secret(a.need("timestamp-key")?)?;
    let config: Value = match a.opts.get("config") {
        Some(p) => serde_json::from_slice(&read(p)?).map_err(|e| format!("{p}: {e}"))?,
        None => json!({}),
    };
    let version = match a.num("version")? {
        Some(v) => v as u64,
        None => std::fs::read(&out)
            .ok()
            .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
            .and_then(|v| v["signed"]["version"].as_u64())
            .map_or(1, |v| v + 1),
    };
    let mut paths: Vec<PathBuf> = std::fs::read_dir(&dir)
        .map_err(|e| format!("{}: {e}", dir.display()))?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|x| x == "ocplugin"))
        .collect();
    paths.sort();
    let base = out.parent().unwrap_or(Path::new("."));
    let mut entries = Vec::new();
    for p in &paths {
        let bytes = read(&p.to_string_lossy())?;
        let pkg = Package::read(&bytes).map_err(|r| format!("{}: {r}", p.display()))?;
        let rel = pathdiff(p, base);
        let updated = std::fs::metadata(p)
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map_or(now(), |d| d.as_secs() as i64);
        entries.push(index::entry_for(&pkg, &rel, updated));
    }
    let n = entries.len();
    let t = now();
    let days = a
        .num("expires-days")?
        .unwrap_or(index::DEFAULT_EXPIRY_SECS / 86400);
    let doc = index::sign_index(&root, &key, version, t, t + days * 86400, entries, &config);
    write(&out, &json_out(&doc))?;
    println!(
        "{}: index v{version}, {n} packages, expires in {days} days",
        out.display()
    );
    Ok(())
}

/// `p` relative to `base` when it is inside it, else as given.
fn pathdiff(p: &Path, base: &Path) -> String {
    let abs = |x: &Path| std::fs::canonicalize(x).unwrap_or_else(|_| x.to_path_buf());
    let (p2, b2) = (abs(p), abs(base));
    p2.strip_prefix(&b2)
        .map(|r| r.to_string_lossy().replace('\\', "/"))
        .unwrap_or_else(|_| p.to_string_lossy().to_string())
}

fn main() -> ExitCode {
    let raw: Vec<String> = std::env::args().skip(1).collect();
    if raw.is_empty() || raw[0] == "--help" || raw[0] == "-h" {
        eprintln!("{USAGE}");
        let doc = include_str!("oc-plugin.rs");
        for l in doc.lines().skip(4).take_while(|l| l.starts_with("//!")) {
            eprintln!(
                "{}",
                l.trim_start_matches("//!").strip_prefix(' ').unwrap_or("")
            );
        }
        return ExitCode::from(2);
    }
    let a = match parse(&raw) {
        Ok(a) => a,
        Err(e) => {
            eprintln!("oc-plugin: {e}\n{USAGE}");
            return ExitCode::from(2);
        }
    };
    let res = match (a.pos[0].as_str(), a.pos.get(1).map(String::as_str)) {
        ("keygen", _) => keygen(&a),
        ("pack", _) => pack(&a),
        ("pack-block", _) => pack_block(&a),
        ("sign", _) => sign(&a),
        ("verify", _) => verify(&a),
        ("root", _) => root(&a),
        ("registry", Some("build")) => registry_build(&a),
        _ => {
            eprintln!("{USAGE}");
            return ExitCode::from(2);
        }
    };
    match res {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("oc-plugin: {e}");
            ExitCode::FAILURE
        }
    }
}
