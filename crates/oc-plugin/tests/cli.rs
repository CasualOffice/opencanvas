// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 CasualOffice

//! The `oc-plugin` CLI end to end: keys, pack a v0.2 block package, sign twice, a root, a
//! signed index, verify; then one changed byte and a missing countersignature are refused
//! with exit status 1 (PLUG-01, PLUG-02, PLUG-A1, PLUG-A6).

use std::path::{Path, PathBuf};
use std::process::Command;

fn run(dir: &Path, args: &[&str]) -> (i32, String) {
    let o = Command::new(env!("CARGO_BIN_EXE_oc-plugin"))
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap();
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&o.stdout),
        String::from_utf8_lossy(&o.stderr)
    );
    (o.status.code().unwrap_or(-1), text)
}

fn ok(dir: &Path, args: &[&str]) -> String {
    let (c, t) = run(dir, args);
    assert_eq!(c, 0, "oc-plugin {args:?}: {t}");
    t
}

fn tmp() -> PathBuf {
    let d = std::env::temp_dir().join(format!("oc-plugin-cli-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(d.join("packages")).unwrap();
    d
}

#[test]
fn pack_sign_index_and_verify_a_block_plugin() {
    let d = tmp();
    let block = Path::new(env!("CARGO_MANIFEST_DIR")).join("../oc-server/blocks/oc.progress");
    for k in ["root", "timestamp", "market", "publisher"] {
        ok(&d, &["keygen", k]);
    }
    let pkg = "packages/oc.progress-1.0.0.ocplugin";
    ok(
        &d,
        &[
            "pack-block",
            block.to_str().unwrap(),
            "--publisher-name",
            "OpenCanvas",
            "-o",
            pkg,
        ],
    );
    ok(&d, &["sign", pkg, "--key", "publisher.key"]);
    ok(
        &d,
        &["sign", pkg, "--key", "market.key", "--as", "marketplace"],
    );
    ok(
        &d,
        &[
            "root",
            "--key",
            "root.key",
            "--registry",
            "marketplace",
            "--timestamp",
            "timestamp.pub",
            "--marketplace",
            "market.pub",
            "-o",
            "root.json",
        ],
    );
    let publisher = std::fs::read_to_string(d.join("publisher.pub")).unwrap();
    std::fs::write(
        d.join("registry.json"),
        serde_json::json!({"publishers": {"oc": {"name": "OpenCanvas", "verified": true,
            "keys": [publisher.trim()]}}})
        .to_string(),
    )
    .unwrap();
    let t = ok(
        &d,
        &[
            "registry",
            "build",
            "packages",
            "--root",
            "root.json",
            "--timestamp-key",
            "timestamp.key",
            "--config",
            "registry.json",
            "-o",
            "index.json",
        ],
    );
    assert!(t.contains("index v1, 1 packages"), "{t}");
    let t = ok(
        &d,
        &[
            "verify",
            pkg,
            "--index",
            "index.json",
            "--root-key",
            "root.pub",
        ],
    );
    assert!(
        t.contains("\"signed\":true") && t.contains("\"reviewed\":true"),
        "{t}"
    );
    // A second build is a newer version.
    let t = ok(
        &d,
        &[
            "registry",
            "build",
            "packages",
            "--root",
            "root.json",
            "--timestamp-key",
            "timestamp.key",
            "--config",
            "registry.json",
            "-o",
            "index.json",
        ],
    );
    assert!(t.contains("index v2"), "{t}");

    // An index checked against the wrong root key is refused.
    let (c, t) = run(
        &d,
        &[
            "verify",
            pkg,
            "--index",
            "index.json",
            "--root-key",
            "publisher.pub",
        ],
    );
    assert_eq!(c, 1, "{t}");
    assert!(t.contains("INDEX_BAD_SIGNATURE"), "{t}");

    // Unsigned again (packed afresh): no publisher signature.
    let fresh = "fresh.ocplugin";
    ok(&d, &["pack-block", block.to_str().unwrap(), "-o", fresh]);
    let (c, t) = run(
        &d,
        &[
            "verify",
            fresh,
            "--index",
            "index.json",
            "--root-key",
            "root.pub",
        ],
    );
    assert_eq!(c, 1, "{t}");
    assert!(t.contains("PLUGIN_UNSIGNED"), "{t}");

    // One changed byte in the bundle.
    let mut bytes = std::fs::read(d.join(pkg)).unwrap();
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes.clone())).unwrap();
    let off = {
        let f = zip.by_name("blocks/progress/block.js").unwrap();
        f.data_start().unwrap() as usize + 2
    };
    bytes[off] ^= 0x40;
    std::fs::write(d.join("tampered.ocplugin"), &bytes).unwrap();
    let (c, t) = run(&d, &["verify", "tampered.ocplugin"]);
    assert_eq!(c, 1, "{t}");
    assert!(
        t.contains("PLUGIN_TAMPERED") || t.contains("PLUGIN_INVALID"),
        "{t}"
    );
    let _ = std::fs::remove_dir_all(d);
}
