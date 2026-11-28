// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 CasualOffice

//! The plugin store end to end (PLUG-03, PLUG-06; docs/38 §4.7): a signed registry on disk
//! (`file://`), install with consent, the session's plugin blocks, policy enforced on the
//! server (PLUG-A4), refused packages and indexes with reasons in the manager and on
//! `/healthz` (PLUG-A1), updates that wait for approval when they add a permission (PLUG-A3),
//! revocation switching a plugin off (PLUG-A2), roll back, and requests.
mod common;

use std::collections::BTreeMap;
use std::path::PathBuf;

use common::*;
use jsonwebtoken::{EncodingKey, Header, encode};
use oc_plugin::index::{entry_for, sign_index, sign_root};
use oc_plugin::keys::{Purpose, SecretKey};
use oc_plugin::package::{Package, pack};
use serde_json::{Value, json};

const API_KEY: &str = "test-api-key";
const NOW_SLACK: i64 = 7 * 86_400;

struct Registry {
    dir: PathBuf,
    root: SecretKey,
    timestamp: SecretKey,
    market: SecretKey,
    publisher: SecretKey,
    packages: Vec<Vec<u8>>,
    revoked: Value,
}

fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64
}

/// A block plugin `acme.okr` at `version`, with `network` origins.
fn block_plugin(version: &str, network: &[&str]) -> Vec<u8> {
    let bundle = format!("export default {{ v: {version:?} }}");
    let bj = json!({"type": "acme.okr", "version": version, "title": "OKR", "entry": "block.js",
        "integrity": oc_server::blocks::sri_sha384(bundle.as_bytes()),
        "attrs": {"type": "object", "properties": {"objective": {"type": "string"}}},
        "permissions": {"network": network}});
    let mut m = json!({"schema": 1, "id": "acme.okr", "version": version, "title": "OKR goals",
        "summary": "Objectives and key results.", "engines": {"opencanvas": ">=0.4"},
        "publisher": {"id": "acme", "name": "Acme"}, "categories": ["blocks"],
        "contributes": {"blocks": ["blocks/okr/block.json"]},
        "permissions": {"network": network}});
    let files = BTreeMap::from([
        (
            "blocks/okr/block.json".to_string(),
            serde_json::to_vec(&bj).unwrap(),
        ),
        ("blocks/okr/block.js".to_string(), bundle.into_bytes()),
    ]);
    pack(&mut m, files).unwrap()
}

impl Registry {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("oc-plugins-it-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("packages")).unwrap();
        Self {
            dir,
            root: SecretKey::from_seed([1; 32]),
            timestamp: SecretKey::from_seed([2; 32]),
            market: SecretKey::from_seed([3; 32]),
            publisher: SecretKey::from_seed([4; 32]),
            packages: vec![],
            revoked: json!({}),
        }
    }

    fn sign(&self, pkg: &[u8], by: &SecretKey) -> Vec<u8> {
        let p = Package::read(pkg).unwrap();
        let p = Package::read(&p.sign(Purpose::Publisher, by).unwrap()).unwrap();
        p.sign(Purpose::Marketplace, &self.market).unwrap()
    }

    fn add(&mut self, pkg: Vec<u8>) {
        self.packages.push(pkg);
    }

    /// Writes the packages and a signed index of `version`.
    fn publish(&self, version: u64) {
        let mut entries = vec![];
        for b in &self.packages {
            let p = Package::read(b).unwrap();
            let rel = format!("packages/{}", p.file_name());
            std::fs::write(self.dir.join(&rel), b).unwrap();
            entries.push(entry_for(&p, &rel, now()));
        }
        let root = sign_root(
            &self.root,
            "marketplace",
            1,
            now() + 365 * 86_400,
            &[self.timestamp.public()],
            &[self.market.public()],
        );
        let cfg = json!({"publishers": {"acme": {"name": "Acme", "verified": true,
            "keys": [self.publisher.public().to_string()]}}, "revoked": self.revoked});
        let doc = sign_index(
            &root,
            &self.timestamp,
            version,
            now(),
            now() + NOW_SLACK,
            entries,
            &cfg,
        );
        std::fs::write(
            self.dir.join("index.json"),
            serde_json::to_vec(&doc).unwrap(),
        )
        .unwrap();
    }

    fn config(&self) -> oc_server::plugins::PluginsConfig {
        oc_server::plugins::PluginsConfig::parse(&format!(
            "[plugins]\n[plugins.registries.marketplace]\nurl = \"file://{}\"\nroot_keys = [\"{}\"]\n",
            self.dir.join("index.json").display(),
            self.root.public()
        ))
        .unwrap()
        .unwrap()
    }
}

async fn serve(reg: &Registry) -> (String, oc_server::SharedState) {
    let (base, _host) = mock_host().await;
    let cfg = reg.config();
    let state = app_full(
        &base,
        room_cfg(),
        &temp_db(),
        |h| {
            h.api_key = Some(API_KEY.into());
            h.flags.insert("plugins".into(), toml::Value::Boolean(true));
            h.flags.insert("api_v1".into(), toml::Value::Boolean(true));
        },
        |c| {
            c.plugins = Some(cfg);
            c.blocks.origin = Some("https://blocks.example".into());
        },
    )
    .await;
    (serve_state(state.clone()).await, state)
}

fn token(user: &str, admin: bool) -> String {
    let mut perms = json!({"export": true, "download": true, "comment": true});
    if admin {
        perms["plugins"] = json!("admin");
    }
    let claims = json!({
        "iss": "sample", "aud": "opencanvas", "exp": now() + 600, "jti": ulid::Ulid::new().to_string(),
        "file": {"id": FILE, "name": "Doc one", "version": "0"},
        "user": {"id": user, "name": format!("Person {user}")}, "role": "edit",
        "perms": perms, "callbackToken": "cb"
    });
    encode(
        &Header::default(),
        &claims,
        &EncodingKey::from_secret(SECRET.as_bytes()).unwrap(),
    )
    .unwrap()
}

/// Launches and returns (ticket, session JSON).
async fn launch(addr: &str, user: &str, admin: bool) -> (String, Value) {
    let http = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .unwrap();
    let res = http
        .post(format!("http://{addr}/v1/launch"))
        .form(&[("token", token(user, admin))])
        .send()
        .await
        .unwrap();
    let loc = res.headers()["location"].to_str().unwrap().to_string();
    let ticket = loc.strip_prefix("/app/#t=").unwrap().to_string();
    let s = http
        .get(format!("http://{addr}/v1/sessions/{ticket}"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    (ticket, s)
}

async fn call(
    addr: &str,
    method: reqwest::Method,
    path: &str,
    ticket: Option<&str>,
    body: Option<Value>,
) -> (u16, Value) {
    let c = reqwest::Client::new();
    let mut r = match ticket {
        Some(t) => {
            let sep = if path.contains('?') { '&' } else { '?' };
            c.request(
                method,
                format!("http://{addr}/v1/plugins{path}{sep}ticket={t}"),
            )
        }
        None => c
            .request(method, format!("http://{addr}/api/v1/plugins{path}"))
            .header("X-OpenCanvas-Host", "sample")
            .header("X-OpenCanvas-Key", API_KEY),
    };
    if let Some(b) = body {
        r = r.json(&b);
    }
    let res = r.send().await.unwrap();
    (
        res.status().as_u16(),
        res.json().await.unwrap_or(Value::Null),
    )
}

async fn refresh(addr: &str) -> Value {
    let (s, v) = call(addr, reqwest::Method::POST, "/refresh", None, None).await;
    assert_eq!(s, 200, "{v}");
    v
}

fn install_body(version: Option<&str>, accept: &[&str]) -> Value {
    let mut b = json!({"registry": "marketplace", "id": "acme.okr", "accept": accept});
    if let Some(v) = version {
        b["version"] = json!(v);
    }
    b
}

#[tokio::test]
async fn install_needs_an_admin_and_consent_and_the_block_reaches_the_session() {
    let mut reg = Registry::new("install");
    let p = reg.sign(&block_plugin("1.0.0", &[]), &reg.publisher.clone_key());
    reg.add(p);
    reg.publish(1);
    let (addr, _state) = serve(&reg).await;
    refresh(&addr).await;

    // PLUG-A4: a person (no perms.plugins) cannot install through the API; a request works.
    let (person, s) = launch(&addr, "u_2", false).await;
    assert_eq!(s["plugins"], json!({"enabled": true, "admin": false}));
    let (st, v) = call(
        &addr,
        reqwest::Method::POST,
        "/install",
        Some(&person),
        Some(install_body(None, &[])),
    )
    .await;
    assert_eq!(
        (st, v["code"].as_str()),
        (403, Some("PLUGIN_ADMIN_REQUIRED")),
        "{v}"
    );
    let (st, v) = call(&addr, reqwest::Method::GET, "/catalog", Some(&person), None).await;
    assert_eq!(st, 200, "{v}");
    assert_eq!(v["items"][0]["action"], "request", "{v}");
    assert_eq!(v["items"][0]["verified"], true);
    let (st, v) = call(
        &addr,
        reqwest::Method::POST,
        "/requests",
        Some(&person),
        Some(json!({"registry": "marketplace", "id": "acme.okr", "reason": "Quarterly goals"})),
    )
    .await;
    assert_eq!(st, 200, "{v}");
    let rid = v["request"]["id"].as_str().unwrap().to_string();
    let (_, v) = call(&addr, reqwest::Method::GET, "/catalog", Some(&person), None).await;
    assert_eq!(v["items"][0]["action"], "requested");
    let (st, _) = call(
        &addr,
        reqwest::Method::PUT,
        "/policy",
        Some(&person),
        Some(json!({"install": "anyone-allowed-list"})),
    )
    .await;
    assert_eq!(st, 403);

    // The admin sees the request; installing without accepting the permissions is refused.
    let (admin, _) = launch(&addr, "u_1", true).await;
    let (_, v) = call(&addr, reqwest::Method::GET, "/requests", Some(&admin), None).await;
    assert_eq!(v["items"][0]["reason"], "Quarterly goals", "{v}");
    let (st, v) = call(
        &addr,
        reqwest::Method::POST,
        "/install",
        Some(&admin),
        Some(install_body(None, &[])),
    )
    .await;
    // A block with no permissions asks for nothing, so consent is the empty list.
    assert_eq!(st, 200, "{v}");
    let mut b = install_body(None, &[]);
    b["requestId"] = json!(rid);
    let (st, _) = call(
        &addr,
        reqwest::Method::POST,
        "/install",
        Some(&admin),
        Some(b),
    )
    .await;
    assert_eq!(st, 200);
    let (_, v) = call(
        &addr,
        reqwest::Method::GET,
        "/requests",
        Some(&person),
        None,
    )
    .await;
    assert_eq!(v["items"][0]["state"], "approved", "{v}");

    // The block reaches every session of the host, served from the block origin.
    let (_, s) = launch(&addr, "u_2", false).await;
    let blocks = s["blocks"].as_array().unwrap();
    assert_eq!(blocks.len(), 1, "{s}");
    assert_eq!(blocks[0]["type"], "acme.okr");
    assert_eq!(blocks[0]["plugin"], "acme.okr");
    assert_eq!(
        blocks[0]["entry"],
        "https://blocks.example/blocks/acme.okr/1.0.0/block.js"
    );
    let file = reqwest::Client::new()
        .get(format!("http://{addr}/blocks/acme.okr/1.0.0/block.js"))
        .header("host", "blocks.example")
        .send()
        .await
        .unwrap();
    assert_eq!(file.status(), 200);
    assert!(file.text().await.unwrap().contains("1.0.0"));

    // Off: gone from sessions; on again: back.
    let (st, _) = call(
        &addr,
        reqwest::Method::PATCH,
        "/acme.okr",
        None,
        Some(json!({"enabled": false})),
    )
    .await;
    assert_eq!(st, 200);
    let (_, s) = launch(&addr, "u_2", false).await;
    assert!(s["blocks"].as_array().unwrap().is_empty(), "{s}");
    let (st, _) = call(&addr, reqwest::Method::DELETE, "/acme.okr", None, None).await;
    assert_eq!(st, 200);
    let (_, v) = call(&addr, reqwest::Method::GET, "", None, None).await;
    assert!(v["installed"].as_array().unwrap().is_empty(), "{v}");
}

#[tokio::test]
async fn permissions_need_consent_and_origins_beyond_the_policy_need_an_admin() {
    let mut reg = Registry::new("consent");
    let p = reg.sign(
        &block_plugin("1.0.0", &["https://okr.acme.example"]),
        &reg.publisher.clone_key(),
    );
    reg.add(p);
    reg.publish(1);
    let (addr, _state) = serve(&reg).await;
    refresh(&addr).await;
    let (st, v) = call(
        &addr,
        reqwest::Method::POST,
        "/install",
        None,
        Some(install_body(None, &[])),
    )
    .await;
    assert_eq!(
        (st, v["code"].as_str()),
        (409, Some("PLUGIN_CONSENT_REQUIRED")),
        "{v}"
    );
    assert_eq!(
        v["permissions"],
        json!(["network:https://okr.acme.example"])
    );
    // Anyone mode with the plugin allowed: a person still cannot, the origin needs an admin.
    let (st, _) = call(
        &addr,
        reqwest::Method::PUT,
        "/policy",
        None,
        Some(json!({"install": "anyone-allowed-list", "allowed": ["acme.okr"]})),
    )
    .await;
    assert_eq!(st, 200);
    let (person, _) = launch(&addr, "u_2", false).await;
    let (st, v) = call(
        &addr,
        reqwest::Method::POST,
        "/install",
        Some(&person),
        Some(install_body(None, &["network:https://okr.acme.example"])),
    )
    .await;
    assert_eq!(
        (st, v["code"].as_str()),
        (403, Some("PLUGIN_ADMIN_REQUIRED")),
        "{v}"
    );
    // With the origin on the allowed list, the person may install it themselves.
    let (st, _) = call(&addr, reqwest::Method::PUT, "/policy", None,
        Some(json!({"install": "anyone-allowed-list", "allowed": ["acme.okr"], "network": ["https://okr.acme.example"]}))).await;
    assert_eq!(st, 200);
    let (st, v) = call(
        &addr,
        reqwest::Method::POST,
        "/install",
        Some(&person),
        Some(install_body(None, &["network:https://okr.acme.example"])),
    )
    .await;
    assert_eq!(st, 200, "{v}");
    let (_, s) = launch(&addr, "u_2", false).await;
    assert_eq!(
        s["blocks"][0]["permissions"]["network"],
        json!(["https://okr.acme.example"]),
        "{s}"
    );
}

#[tokio::test]
async fn refused_packages_and_indexes_say_why_in_the_manager_and_on_healthz() {
    let mut reg = Registry::new("refused");
    // Signed by a key the marketplace never registered for acme.
    let stranger = SecretKey::from_seed([9; 32]);
    let p = reg.sign(&block_plugin("1.0.0", &[]), &stranger);
    reg.add(p);
    reg.publish(5);
    let (addr, _state) = serve(&reg).await;
    refresh(&addr).await;
    let (st, v) = call(
        &addr,
        reqwest::Method::POST,
        "/install",
        None,
        Some(install_body(None, &[])),
    )
    .await;
    assert_eq!(
        (st, v["code"].as_str()),
        (422, Some("PLUGIN_UNKNOWN_KEY")),
        "{v}"
    );

    // An upload with one changed byte.
    let good = reg.sign(&block_plugin("1.0.0", &[]), &reg.publisher.clone_key());
    let tampered = {
        let p = Package::read(&good).unwrap();
        let mut files = p.files.clone();
        files.get_mut("blocks/okr/block.js").unwrap()[0] ^= 1;
        let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        let o = zip::write::SimpleFileOptions::default();
        use std::io::Write;
        zip.start_file("plugin.json", o).unwrap();
        zip.write_all(&p.manifest_bytes).unwrap();
        for (n, b) in &files {
            zip.start_file(n.as_str(), o).unwrap();
            zip.write_all(b).unwrap();
        }
        zip.finish().unwrap().into_inner()
    };
    let res = reqwest::Client::new()
        .post(format!("http://{addr}/api/v1/plugins/upload"))
        .header("X-OpenCanvas-Host", "sample")
        .header("X-OpenCanvas-Key", API_KEY)
        .body(tampered)
        .send()
        .await
        .unwrap();
    assert_eq!(res.status(), 422);
    let v: Value = res.json().await.unwrap();
    assert_eq!(v["code"], "PLUGIN_TAMPERED", "{v}");

    // An older index than the accepted one is refused; the reason shows in the manager and
    // on /healthz, and the accepted one stays in force.
    reg.publish(4);
    let v = refresh(&addr).await;
    let ix = &v["indexes"][0];
    assert_eq!(ix["version"], 5, "{v}");
    assert!(
        ix["error"].as_str().unwrap().contains("INDEX_ROLLBACK"),
        "{v}"
    );
    let h: Value = reqwest::get(format!("http://{addr}/healthz"))
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(
        h["plugins"]["indexes"][0]["error"]
            .as_str()
            .unwrap()
            .contains("older than"),
        "{h}"
    );
}

#[tokio::test]
async fn updates_apply_on_their_own_unless_they_add_a_permission_and_revocation_switches_off() {
    let mut reg = Registry::new("updates");
    let key = reg.publisher.clone_key();
    let p = reg.sign(&block_plugin("1.0.0", &[]), &key);
    reg.add(p);
    reg.publish(1);
    let (addr, _state) = serve(&reg).await;
    refresh(&addr).await;
    let (st, v) = call(
        &addr,
        reqwest::Method::POST,
        "/install",
        None,
        Some(install_body(None, &[])),
    )
    .await;
    assert_eq!(st, 200, "{v}");

    // PLUG-A3: a patch with the same permissions applies on the next index fetch.
    let p = reg.sign(&block_plugin("1.0.1", &[]), &key);
    reg.add(p);
    reg.publish(2);
    let v = refresh(&addr).await;
    assert_eq!(v["installed"][0]["version"], "1.0.1", "{v}");
    assert_eq!(v["installed"][0]["previous"], "1.0.0");

    // A minor that adds an origin waits for an admin, with the difference.
    let p = reg.sign(
        &block_plugin("1.1.0", &["https://uploads.acme.example"]),
        &key,
    );
    reg.add(p);
    reg.publish(3);
    let v = refresh(&addr).await;
    let i = &v["installed"][0];
    assert_eq!(i["version"], "1.0.1", "{v}");
    assert_eq!(i["update"]["version"], "1.1.0");
    assert_eq!(
        i["update"]["added"],
        json!(["network:https://uploads.acme.example"])
    );
    let (st, v) = call(
        &addr,
        reqwest::Method::POST,
        "/acme.okr/update",
        None,
        Some(json!({"version": "1.1.0", "accept": ["network:https://uploads.acme.example"]})),
    )
    .await;
    assert_eq!(st, 200, "{v}");
    let (_, v) = call(&addr, reqwest::Method::GET, "", None, None).await;
    assert_eq!(v["installed"][0]["version"], "1.1.0", "{v}");

    // Roll back to 1.0.1: pinned there.
    let (st, v) = call(
        &addr,
        reqwest::Method::POST,
        "/acme.okr/rollback",
        None,
        None,
    )
    .await;
    assert_eq!(st, 200, "{v}");
    assert_eq!(v["installed"]["version"], "1.0.1");
    let (_, v) = call(&addr, reqwest::Method::GET, "", None, None).await;
    assert_eq!(v["installed"][0]["pinned"], true, "{v}");

    // PLUG-A2: the marketplace revokes 1.0.1; the next fetch switches it off everywhere.
    reg.revoked = json!({"plugins": [{"id": "acme.okr", "version": "1.0.1", "reason": "Sent content to an undeclared origin.", "at": now()}]});
    reg.publish(4);
    let v = refresh(&addr).await;
    assert_eq!(v["installed"][0]["state"], "revoked", "{v}");
    assert!(
        v["installed"][0]["reason"]
            .as_str()
            .unwrap()
            .contains("undeclared origin")
    );
    let (_, s) = launch(&addr, "u_2", false).await;
    assert!(s["blocks"].as_array().unwrap().is_empty(), "{s}");
    let h: Value = reqwest::get(format!("http://{addr}/healthz"))
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(h["plugins"]["refused"][0]["code"], "PLUGIN_REVOKED", "{h}");
}

trait CloneKey {
    fn clone_key(&self) -> SecretKey;
}

impl CloneKey for SecretKey {
    fn clone_key(&self) -> SecretKey {
        SecretKey::parse(&self.encode()).unwrap()
    }
}
