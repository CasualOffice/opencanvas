// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 CasualOffice

//! The plugin store (PLUG-03, PLUG-06; ADR-083, docs/38 §4.3-4.4).
//!
//! Three roles. The **operator** writes `[plugins]` in the file named by `OC_PLUGINS_CONFIG`:
//! whether plugins exist at all, the registries (each with its pinned root keys, and whether it
//! is trusted with one key or may serve unsigned packages), whether server parts may run
//! (`server_code`, off by default), uploads and outer permission ceilings. The **host admin**
//! (`perms.plugins: "admin"` in the launch token, or the host itself with its key) installs,
//! updates, rolls back, switches off and removes plugins for the host and sets its policy
//! within the operator's limits. **People** browse, use and request.
//!
//! Everything is checked here, on the server: a package is read with every file against its
//! manifest, its signatures against the registry's signed index, its `engines` against this
//! server, and the policy against what it asks for, at download, at install, at every start
//! and on every sync. Consent is explicit: an install or update names the permissions the
//! admin saw (`accept`), and it is refused unless they cover everything the package asks for.
//!
//! The newest accepted index per registry, the packages, the installs, policies and requests
//! live in the database (migration 0015), so every node of a cluster sees the same; each node
//! fetches the indexes every `refresh_minutes` (30) and reloads from the database every 30 s,
//! so a revoked plugin is off everywhere within the hour.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::{Arc, RwLock};
use std::time::Duration;

use anyhow::{Context, bail};
use oc_plugin::index::{Index, Revocation, Trust, TrustMode, Verdict, check_engine};
use oc_plugin::keys::PublicKey;
use oc_plugin::manifest::{Permissions, parse_range};
use oc_plugin::{Package, Refusal};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::hosts::HostConfig;
use crate::store::{InstallRow, RequestRow, Store};

/// The registry name of the public marketplace: always both signatures.
pub const MARKETPLACE: &str = "marketplace";
/// Largest index or package download.
const MAX_DOWNLOAD: usize = 20 * 1024 * 1024;

// ------------------------------------------------------------------ operator configuration

/// `[plugins.registries.<name>]`.
#[derive(Debug, Clone)]
pub struct RegistryCfg {
    pub name: String,
    pub title: String,
    /// `https://…/index.json`, or `file:///…/index.json` for a signed offline bundle.
    pub url: String,
    pub root_keys: Vec<PublicKey>,
    /// A private registry trusted with one key (its root's marketplace key or the publisher's).
    pub single_key: bool,
    /// A private registry whose packages may be unsigned (operator only; never the marketplace).
    pub allow_unsigned: bool,
}

impl RegistryCfg {
    pub fn mode(&self) -> TrustMode {
        if self.allow_unsigned {
            TrustMode::Unsigned
        } else if self.single_key {
            TrustMode::SingleKey
        } else {
            TrustMode::Both
        }
    }

    fn signatures(&self) -> &'static str {
        match self.mode() {
            TrustMode::Both => "publisher and marketplace",
            TrustMode::SingleKey => "registry key",
            TrustMode::Unsigned => "unsigned allowed",
        }
    }
}

/// `[plugins]` (operator).
#[derive(Debug, Clone)]
pub struct PluginsConfig {
    /// `server_code = true`: plugins with server parts may be installed (ADR-084).
    pub server_code: bool,
    pub refresh: Duration,
    /// Admins may upload signed `.ocplugin` files (checked against a registry's index).
    pub uploads: bool,
    pub registries: Vec<RegistryCfg>,
    /// `[plugins.ceilings] members = false`: no plugin may see the people on a canvas.
    pub members: bool,
    /// `[plugins.ceilings] connections = false`: no plugin may keep sign-ins.
    pub connections: bool,
}

impl PluginsConfig {
    /// `OC_PLUGINS_CONFIG`: unset, or `[plugins] enabled = false`, means no plugin store.
    pub fn from_env() -> anyhow::Result<Option<Self>> {
        let Some(path) = std::env::var("OC_PLUGINS_CONFIG")
            .ok()
            .filter(|v| !v.trim().is_empty())
        else {
            return Ok(None);
        };
        let src = std::fs::read_to_string(&path).with_context(|| format!("reading {path}"))?;
        Self::parse(&src).with_context(|| format!("OC_PLUGINS_CONFIG {path}"))
    }

    pub fn parse(src: &str) -> anyhow::Result<Option<Self>> {
        let t: toml::Table = toml::from_str(src)?;
        let Some(p) = t.get("plugins").and_then(|v| v.as_table()) else {
            bail!("no [plugins] table");
        };
        let flag = |t: &toml::Table, k: &str, d: bool| -> anyhow::Result<bool> {
            match t.get(k) {
                None => Ok(d),
                Some(v) => v
                    .as_bool()
                    .with_context(|| format!("[plugins] {k} takes true or false")),
            }
        };
        let mut c = Self {
            server_code: false,
            refresh: Duration::from_secs(30 * 60),
            uploads: true,
            registries: vec![],
            members: true,
            connections: true,
        };
        for (k, v) in p {
            match k.as_str() {
                "enabled" | "registries" | "ceilings" => {}
                "server_code" => c.server_code = flag(p, k, false)?,
                "uploads" => c.uploads = flag(p, k, true)?,
                "refresh_minutes" => {
                    let m = v
                        .as_integer()
                        .filter(|m| (1..=60).contains(m))
                        .context("[plugins] refresh_minutes takes 1 to 60 (revocations must arrive within the hour)")?;
                    c.refresh = Duration::from_secs(m as u64 * 60);
                }
                other => bail!(
                    "[plugins] {other} is not a setting (enabled, server_code, uploads, refresh_minutes, registries, ceilings)"
                ),
            }
        }
        if !flag(p, "enabled", true)? {
            return Ok(None);
        }
        if let Some(ce) = p.get("ceilings") {
            let ce = ce
                .as_table()
                .context("[plugins.ceilings] must be a table")?;
            for k in ce.keys() {
                if !matches!(k.as_str(), "members" | "connections") {
                    bail!("[plugins.ceilings] {k} is not a ceiling (members, connections)");
                }
            }
            c.members = flag(ce, "members", true)?;
            c.connections = flag(ce, "connections", true)?;
        }
        if let Some(rs) = p.get("registries") {
            let rs = rs
                .as_table()
                .context("[plugins.registries.<name>] takes one table per registry")?;
            for (name, r) in rs {
                if !oc_plugin::manifest::simple_id(name) {
                    bail!("[plugins.registries.{name}]: the name must be a simple id");
                }
                let r = r
                    .as_table()
                    .with_context(|| format!("[plugins.registries.{name}] must be a table"))?;
                let s = |k: &str| r.get(k).and_then(|v| v.as_str()).map(str::to_string);
                for k in r.keys() {
                    if !matches!(
                        k.as_str(),
                        "url" | "title" | "root_keys" | "single_key" | "allow_unsigned"
                    ) {
                        bail!(
                            "[plugins.registries.{name}] {k} is not a setting (url, title, root_keys, single_key, allow_unsigned)"
                        );
                    }
                }
                let url =
                    s("url").with_context(|| format!("[plugins.registries.{name}] needs url"))?;
                if !(url.starts_with("https://")
                    || url.starts_with("file://")
                    || url.starts_with("http://127.0.0.1")
                    || url.starts_with("http://localhost"))
                {
                    bail!(
                        "[plugins.registries.{name}] url must be https:// (or file:// for an offline bundle)"
                    );
                }
                let root_keys = r
                    .get("root_keys")
                    .and_then(|v| v.as_array())
                    .with_context(|| {
                        format!("[plugins.registries.{name}] needs root_keys = [\"ed25519:…\"]")
                    })?
                    .iter()
                    .map(|k| {
                        k.as_str().context("root_keys are strings").and_then(|k| {
                            PublicKey::parse(k).map_err(|e| {
                                anyhow::anyhow!("[plugins.registries.{name}] root_keys: {e}")
                            })
                        })
                    })
                    .collect::<anyhow::Result<Vec<_>>>()?;
                if root_keys.is_empty() {
                    bail!("[plugins.registries.{name}] needs at least one root key");
                }
                let reg = RegistryCfg {
                    title: s("title").unwrap_or_else(|| {
                        if name == MARKETPLACE {
                            "OpenCanvas Marketplace".into()
                        } else {
                            name.clone()
                        }
                    }),
                    name: name.clone(),
                    url,
                    root_keys,
                    single_key: flag(r, "single_key", false)?,
                    allow_unsigned: flag(r, "allow_unsigned", false)?,
                };
                if name == MARKETPLACE && (reg.single_key || reg.allow_unsigned) {
                    bail!(
                        "[plugins.registries.marketplace] always needs both signatures: single_key and allow_unsigned are for private registries"
                    );
                }
                c.registries.push(reg);
            }
        }
        Ok(Some(c))
    }

    pub fn registry(&self, name: &str) -> Option<&RegistryCfg> {
        self.registries.iter().find(|r| r.name == name)
    }
}

/// `[host.flags] plugins = true`: the host uses the plugin store.
pub fn host_on(host: &HostConfig) -> bool {
    host.flags
        .get("plugins")
        .and_then(|v| v.as_bool())
        .unwrap_or(false)
}

// ------------------------------------------------------------------ host policy

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum InstallMode {
    /// Only admins install; people don't see Install or Request.
    Admins,
    /// People request, admins approve (default).
    #[default]
    Request,
    /// People install plugins on the allowed list; others need a request.
    AnyoneAllowedList,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Ceiling {
    Never,
    #[default]
    Ask,
    Allow,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Ceilings {
    #[serde(default)]
    pub members: Ceiling,
    #[serde(default)]
    pub connections: Ceiling,
}

fn yes() -> bool {
    true
}

/// A host's policy (docs/38 §4.4), set by its admin within the operator's limits.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Policy {
    #[serde(default)]
    pub install: InstallMode,
    /// `anyone-allowed-list`: the plugin ids people may install themselves.
    #[serde(default)]
    pub allowed: Vec<String>,
    /// Registries (and `uploads`) the admin switched off.
    #[serde(default)]
    pub sources_off: Vec<String>,
    /// Plugins with server parts (when the operator allows them).
    #[serde(default = "yes")]
    pub server: bool,
    /// Origins plugins may connect to (each plugin also only to what it declares).
    #[serde(default)]
    pub network: Vec<String>,
    #[serde(default)]
    pub ceilings: Ceilings,
    /// Patch and minor updates with the same permissions install on their own.
    #[serde(default = "yes")]
    pub auto_update: bool,
}

impl Default for Policy {
    fn default() -> Self {
        serde_json::from_value(json!({})).expect("defaults")
    }
}

impl Policy {
    pub fn check(&self) -> Result<(), String> {
        if let Some(o) = self.network.iter().find(|o| !oc_plugin::origin_ok(o)) {
            return Err(format!("network: {o:?} is not an https:// origin"));
        }
        if let Some(id) = self
            .allowed
            .iter()
            .find(|i| oc_plugin::manifest::check_plugin_id(i).is_err())
        {
            return Err(format!("allowed: {id:?} is not a plugin id"));
        }
        if self.network.len() > 200 || self.allowed.len() > 500 || self.sources_off.len() > 50 {
            return Err("the policy lists too many entries".into());
        }
        Ok(())
    }
}

/// Whether a plugin may be installed here, and if not, why and who can change it.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct Standing {
    /// `ok`, `approval` (an admin must accept `needs`) or `blocked`.
    pub state: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub code: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// `operator`, `admin`, `publisher` or the registry: who can change it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub who: Option<String>,
    /// Permissions beyond the policy that installing approves for this plugin only.
    pub needs: Vec<String>,
}

impl Standing {
    fn blocked(code: &'static str, reason: impl Into<String>, who: &str) -> Self {
        Self {
            state: "blocked",
            code: Some(code),
            reason: Some(reason.into()),
            who: Some(who.to_string()),
            needs: vec![],
        }
    }
}

/// Codes of [`Standing`] and of refused operations (also the API's error codes).
pub mod code {
    pub const OFF: &str = "PLUGINS_OFF";
    pub const ADMIN_REQUIRED: &str = "PLUGIN_ADMIN_REQUIRED";
    pub const NOT_FOUND: &str = "PLUGIN_NOT_FOUND";
    pub const CONSENT_REQUIRED: &str = "PLUGIN_CONSENT_REQUIRED";
    pub const SOURCE_OFF: &str = "PLUGIN_SOURCE_OFF";
    pub const SERVER_OFF: &str = "PLUGIN_SERVER_OFF";
    pub const CEILING: &str = "PLUGIN_CEILING";
    pub const UNAVAILABLE: &str = "PLUGIN_REGISTRY_UNAVAILABLE";
    pub const BAD_INPUT: &str = "BAD_INPUT";
    pub const NO_ROLLBACK: &str = "PLUGIN_NO_ROLLBACK";
}

/// Evaluates an index entry (or a manifest's description) against the operator and policy.
pub fn standing(
    cfg: &PluginsConfig,
    policy: &Policy,
    registry: &RegistryCfg,
    entry: &Value,
    revoked: Option<&Revocation>,
    server: &semver::Version,
) -> Standing {
    let title = entry["title"].as_str().unwrap_or("This plugin");
    if let Some(r) = revoked {
        return Standing::blocked(
            oc_plugin::code::REVOKED,
            format!("{} revoked it: {}", registry.title, r.reason),
            &registry.title,
        );
    }
    if let Some(range) = entry["engines"].as_str() {
        let mut v = server.clone();
        v.pre = semver::Prerelease::EMPTY;
        if !parse_range(range).is_ok_and(|r| r.matches(&v)) {
            return Standing::blocked(
                oc_plugin::code::INCOMPATIBLE,
                format!("Needs OpenCanvas {range}. This server runs {server}."),
                "publisher",
            );
        }
    }
    if policy.sources_off.iter().any(|s| s == &registry.name) {
        return Standing::blocked(
            code::SOURCE_OFF,
            format!("{} is switched off in your policy.", registry.title),
            "admin",
        );
    }
    if entry["signed"] == false && !registry.allow_unsigned {
        return Standing::blocked(
            oc_plugin::code::UNSIGNED,
            "This package is not signed. Only signed plugins can be installed; nobody can check who built it or whether it changed since.",
            "operator",
        );
    }
    let perms = Permissions::parse(entry.get("permissions")).unwrap_or_default();
    if perms.server && !cfg.server_code {
        return Standing::blocked(
            code::SERVER_OFF,
            "Plugins that run on the server are off on this server ([plugins] server_code). Browser-only plugins still work.",
            "operator",
        );
    }
    if perms.server && !policy.server {
        return Standing::blocked(
            code::SERVER_OFF,
            "Plugins that run on the server are switched off in your policy.",
            "admin",
        );
    }
    let mut needs = vec![];
    for (asks, operator_ok, ceiling, name, words) in [
        (
            perms.members,
            cfg.members,
            policy.ceilings.members,
            "members",
            "see the people on a canvas",
        ),
        (
            !perms.connections.is_empty(),
            cfg.connections,
            policy.ceilings.connections,
            "connections",
            "keep sign-ins to other services",
        ),
    ] {
        if !asks {
            continue;
        }
        if !operator_ok {
            return Standing::blocked(
                code::CEILING,
                format!("{title} asks to {words}, which this server does not allow."),
                "operator",
            );
        }
        match ceiling {
            Ceiling::Never => {
                return Standing::blocked(
                    code::CEILING,
                    format!("{title} asks to {words}, which your policy never allows."),
                    "admin",
                );
            }
            Ceiling::Ask => needs.push(name.to_string()),
            Ceiling::Allow => {}
        }
    }
    for o in &perms.network {
        if !policy.network.contains(o) {
            needs.push(format!("network:{o}"));
        }
    }
    Standing {
        state: if needs.is_empty() { "ok" } else { "approval" },
        code: None,
        reason: None,
        who: None,
        needs,
    }
}

// ------------------------------------------------------------------ errors

/// A refused operation: HTTP status, code, message and optional details.
#[derive(Debug, Clone)]
pub struct PluginError {
    pub status: u16,
    pub code: &'static str,
    pub message: String,
    pub extra: Option<(&'static str, Value)>,
}

impl PluginError {
    fn new(status: u16, code: &'static str, message: impl Into<String>) -> Self {
        Self {
            status,
            code,
            message: message.into(),
            extra: None,
        }
    }
    fn off() -> Self {
        Self::new(
            404,
            code::OFF,
            "plugins are not enabled on this server (OC_PLUGINS_CONFIG) or for this host ([host.flags] plugins)",
        )
    }
    fn admin() -> Self {
        Self::new(
            403,
            code::ADMIN_REQUIRED,
            "only the organisation's plugin admins can do this (perms.plugins: \"admin\")",
        )
    }
    fn not_found(what: &str) -> Self {
        Self::new(
            404,
            code::NOT_FOUND,
            format!("{what} is not available here"),
        )
    }
    pub fn bad(m: impl Into<String>) -> Self {
        Self::new(400, code::BAD_INPUT, m)
    }
    fn internal(e: impl std::fmt::Display) -> Self {
        tracing::error!(error = %e, "plugin store");
        Self::new(500, "INTERNAL", "internal error")
    }
    fn refusal(r: Refusal) -> Self {
        Self::new(422, r.code, r.reason)
    }
    fn blocked(s: &Standing) -> Self {
        let mut e = Self::new(
            403,
            s.code.unwrap_or(code::CEILING),
            s.reason.clone().unwrap_or_default(),
        );
        e.extra = Some(("who", json!(s.who)));
        e
    }
}

impl From<anyhow::Error> for PluginError {
    fn from(e: anyhow::Error) -> Self {
        Self::internal(e)
    }
}

// ------------------------------------------------------------------ the runtime

/// Who is asking.
#[derive(Debug, Clone)]
pub struct Actor {
    pub host: Arc<HostConfig>,
    pub admin: bool,
    pub user_id: String,
    pub user_name: String,
}

/// A verified package as installed.
#[derive(Debug)]
pub struct Loaded {
    pub pkg: Package,
    pub verdict: Verdict,
    pub registry: String,
}

/// A block from a plugin, served on the block origin like an `OC_BLOCKS_DIR` package.
#[derive(Debug)]
pub struct PluginBlock {
    pub plugin: String,
    pub manifest: Arc<oc_model::ext::Manifest>,
    pub files: crate::blocks::Files,
    /// Effective: the block's network ∩ the plugin's approved permissions.
    pub network: Vec<String>,
    pub members: bool,
}

#[derive(Debug, Default)]
pub struct Snapshot {
    pub indexes: BTreeMap<String, Arc<Index>>,
    pub installs: Vec<InstallRow>,
    pub packages: HashMap<String, Arc<Loaded>>,
    /// Installs whose last check failed: host, plugin, code, reason.
    pub refused: Vec<Value>,
    /// (type, version) → block.
    pub blocks: BTreeMap<(String, String), Arc<PluginBlock>>,
    /// host → its enabled plugin blocks (type, version).
    pub host_blocks: HashMap<String, Vec<(String, String)>>,
}

impl Snapshot {
    pub fn install(&self, host: &str, id: &str) -> Option<&InstallRow> {
        self.installs
            .iter()
            .find(|i| i.host_id == host && i.plugin_id == id)
    }

    /// The installed packages a host uses now (active and on).
    pub fn active(&self, host: &str) -> impl Iterator<Item = (&InstallRow, &Arc<Loaded>)> {
        self.installs
            .iter()
            .filter(move |i| i.host_id == host && i.enabled && i.state == "active")
            .filter_map(|i| {
                self.packages
                    .get(&format!("{}@{}", i.plugin_id, i.version))
                    .map(|l| (i, l))
            })
    }
}

pub struct Plugins {
    pub cfg: Option<PluginsConfig>,
    pub version: semver::Version,
    snap: RwLock<Arc<Snapshot>>,
    http: reqwest::Client,
    /// Last fetch error per registry (shown on `/healthz` and in the manager).
    fetch_errors: RwLock<BTreeMap<String, String>>,
    fetched_at: RwLock<i64>,
    /// One change at a time on this node.
    turn: tokio::sync::Mutex<()>,
}

impl std::fmt::Debug for Plugins {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Plugins")
            .field("on", &self.cfg.is_some())
            .finish()
    }
}

fn now() -> i64 {
    crate::util::now_secs()
}

impl Plugins {
    pub fn new(cfg: Option<PluginsConfig>) -> Self {
        Self {
            cfg,
            version: semver::Version::parse(env!("CARGO_PKG_VERSION"))
                .unwrap_or_else(|_| semver::Version::new(0, 0, 0)),
            snap: RwLock::new(Arc::new(Snapshot::default())),
            http: reqwest::Client::builder()
                .timeout(Duration::from_secs(30))
                .build()
                .unwrap_or_default(),
            fetch_errors: RwLock::new(BTreeMap::new()),
            fetched_at: RwLock::new(0),
            turn: tokio::sync::Mutex::new(()),
        }
    }

    /// Pins the server version `engines` is checked against (tests).
    pub fn with_version(mut self, v: semver::Version) -> Self {
        self.version = v;
        self
    }

    pub fn snapshot(&self) -> Arc<Snapshot> {
        self.snap.read().map(|s| s.clone()).unwrap_or_default()
    }

    pub fn on_for(&self, host: &HostConfig) -> bool {
        self.cfg.is_some() && host_on(host)
    }

    fn cfg_for(&self, host: &HostConfig) -> Result<&PluginsConfig, PluginError> {
        match &self.cfg {
            Some(c) if host_on(host) => Ok(c),
            _ => Err(PluginError::off()),
        }
    }

    // ---------------------------------------------------------------- loading and checking

    fn trust_for<'a>(&self, snap: &'a Snapshot, reg: &RegistryCfg) -> Trust<'a> {
        Trust {
            index: snap.indexes.get(&reg.name).map(|i| i.as_ref()),
            mode: reg.mode(),
        }
    }

    /// Reads the package and checks it against its registry and this server.
    fn verify(
        &self,
        snap: &Snapshot,
        reg: &RegistryCfg,
        bytes: &[u8],
    ) -> Result<(Package, Verdict), Refusal> {
        let pkg = Package::read(bytes)?;
        let verdict = self.trust_for(snap, reg).check(&pkg)?;
        check_engine(&pkg.manifest, &self.version)?;
        Ok((pkg, verdict))
    }

    /// Reloads everything from the database and checks every installed package again (at
    /// start and on every sync). An install that fails is listed as refused (or revoked) and
    /// is off; canvases using its blocks show their saved fallbacks.
    pub async fn reload(&self, store: &Store) -> anyhow::Result<()> {
        let Some(cfg) = &self.cfg else { return Ok(()) };
        let prev = self.snapshot();
        let mut snap = Snapshot::default();
        for (reg, version, hash, body) in store.plugin_indexes().await? {
            let Some(rc) = cfg.registry(&reg) else {
                continue;
            };
            // Accepted before (freshness was checked then); the chain is checked again.
            match prev.indexes.get(&reg).filter(|i| i.hash == hash) {
                Some(i) => {
                    snap.indexes.insert(reg, i.clone());
                }
                None => match Index::verify(&body, &rc.root_keys, 0, None) {
                    Ok(i) if i.version == version => {
                        snap.indexes.insert(reg, Arc::new(i));
                    }
                    Ok(_) => {
                        tracing::error!(registry = %reg, "stored plugin index: version mismatch")
                    }
                    Err(r) => {
                        tracing::error!(registry = %reg, reason = %r, "stored plugin index refused")
                    }
                },
            }
        }
        let mut installs = store.plugin_installs().await?;
        for i in installs.iter_mut() {
            let key = format!("{}@{}", i.plugin_id, i.version);
            let (state, reason) = match self.check_install(store, &snap, &prev, cfg, i, &key).await
            {
                Ok(l) => {
                    snap.packages.insert(key.clone(), l);
                    ("active", String::new())
                }
                Err(r) => {
                    let state = if r.code == oc_plugin::code::REVOKED {
                        "revoked"
                    } else {
                        "refused"
                    };
                    snap.refused.push(json!({"host": i.host_id, "plugin": key, "code": r.code, "reason": r.reason}));
                    (state, r.reason)
                }
            };
            if i.state != state || i.reason != reason {
                if state != "active" {
                    tracing::warn!(host = %i.host_id, plugin = %key, %reason, "plugin switched off");
                }
                i.state = state.to_string();
                i.reason = reason;
                i.updated_at = now();
                store.plugin_install_put(i).await?;
            }
        }
        snap.installs = installs;
        self.build_blocks(&mut snap);
        if let Ok(mut s) = self.snap.write() {
            *s = Arc::new(snap);
        }
        Ok(())
    }

    async fn check_install(
        &self,
        store: &Store,
        snap: &Snapshot,
        prev: &Snapshot,
        cfg: &PluginsConfig,
        i: &InstallRow,
        key: &str,
    ) -> Result<Arc<Loaded>, Refusal> {
        let reg = cfg.registry(&i.registry).ok_or_else(|| {
            Refusal::new(
                code::SOURCE_OFF,
                format!(
                    "the registry {:?} is no longer configured on this server",
                    i.registry
                ),
            )
        })?;
        // Known package: same bytes, so only the signatures and revocations are checked again.
        if let Some(l) = prev.packages.get(key) {
            let verdict = self.trust_for(snap, reg).check(&l.pkg)?;
            check_engine(&l.pkg.manifest, &self.version)?;
            return Ok(Arc::new(Loaded {
                pkg: l.pkg.clone(),
                verdict,
                registry: reg.name.clone(),
            }));
        }
        let bytes = store
            .plugin_package(key)
            .await
            .map_err(|e| Refusal::new(code::UNAVAILABLE, e.to_string()))?
            .ok_or_else(|| {
                Refusal::new(
                    code::UNAVAILABLE,
                    "the package is missing from the plugin store",
                )
            })?;
        let (pkg, verdict) = self.verify(snap, reg, &bytes)?;
        if pkg.manifest.permissions.server && !cfg.server_code {
            return Err(Refusal::new(
                code::SERVER_OFF,
                "server plugins are off on this server ([plugins] server_code)",
            ));
        }
        Ok(Arc::new(Loaded {
            pkg,
            verdict,
            registry: reg.name.clone(),
        }))
    }

    /// Blocks of the active plugins, per host, and the validation registry.
    fn build_blocks(&self, snap: &mut Snapshot) {
        let mut reg = oc_model::ext::Registry::new();
        let mut seen = BTreeSet::new();
        let mut blocks = BTreeMap::new();
        let mut host_blocks: HashMap<String, Vec<(String, String)>> = HashMap::new();
        for i in snap
            .installs
            .iter()
            .filter(|i| i.enabled && i.state == "active")
        {
            let Some(l) = snap.packages.get(&format!("{}@{}", i.plugin_id, i.version)) else {
                continue;
            };
            for bj in &l.pkg.manifest.contributes.blocks {
                let dir = bj.trim_end_matches("block.json");
                let files = &l.pkg.files;
                // `oc.` types only from the marketplace, reviewed, published by OpenCanvas.
                let first_party = l.pkg.manifest.publisher.id == "oc"
                    && l.verdict.reviewed
                    && l.registry == MARKETPLACE;
                let read = |rel: &str, max: u64, what: &str| -> Result<Vec<u8>, String> {
                    let b = files
                        .get(&format!("{dir}{rel}"))
                        .ok_or_else(|| format!("{what} {rel:?} is missing"))?;
                    if b.len() as u64 > max {
                        return Err(format!("{what} {rel:?} is too large"));
                    }
                    Ok(b.clone())
                };
                match crate::blocks::check_package(&files[bj], first_party, &read) {
                    Ok((m, f)) => {
                        let k = (m.ty.clone(), m.version.to_string());
                        let approved: BTreeSet<&str> =
                            i.approved.iter().map(String::as_str).collect();
                        let network = m
                            .network
                            .iter()
                            .filter(|o| approved.contains(format!("network:{o}").as_str()))
                            .cloned()
                            .collect();
                        let members = m.members_read && approved.contains("members");
                        host_blocks
                            .entry(i.host_id.clone())
                            .or_default()
                            .push(k.clone());
                        if seen.insert(m.ty.clone()) {
                            let _ = reg.insert(m.clone());
                        }
                        blocks.entry(k).or_insert_with(|| {
                            Arc::new(PluginBlock {
                                plugin: i.plugin_id.clone(),
                                manifest: Arc::new(m),
                                files: f,
                                network,
                                members,
                            })
                        });
                    }
                    Err(reason) => {
                        tracing::error!(plugin = %i.plugin_id, block = %bj, %reason, "plugin block refused");
                        snap.refused.push(json!({"host": i.host_id, "plugin": format!("{}@{}", i.plugin_id, i.version),
                            "code": oc_plugin::code::INVALID, "reason": format!("{bj}: {reason}")}));
                    }
                }
            }
        }
        if !reg.is_empty() {
            oc_model::ext::install(&reg);
        }
        snap.blocks = blocks;
        snap.host_blocks = host_blocks;
    }

    // ---------------------------------------------------------------- fetching

    async fn fetch(&self, url: &str) -> anyhow::Result<Vec<u8>> {
        if let Some(path) = url.strip_prefix("file://") {
            let b = tokio::fs::read(path)
                .await
                .with_context(|| format!("reading {path}"))?;
            if b.len() > MAX_DOWNLOAD {
                bail!("{url} is larger than 20 MB");
            }
            return Ok(b);
        }
        let r = self.http.get(url).send().await?.error_for_status()?;
        if r.content_length()
            .is_some_and(|n| n as usize > MAX_DOWNLOAD)
        {
            bail!("{url} is larger than 20 MB");
        }
        let b = r.bytes().await?;
        if b.len() > MAX_DOWNLOAD {
            bail!("{url} is larger than 20 MB");
        }
        Ok(b.to_vec())
    }

    fn package_url(reg: &RegistryCfg, entry: &Value) -> anyhow::Result<String> {
        let rel = entry["package"]
            .as_str()
            .context("the index entry has no package path")?;
        if rel.contains("..") || rel.starts_with('/') || rel.contains("://") {
            bail!("the index entry's package path {rel:?} is not inside the registry");
        }
        let base = reg
            .url
            .rsplit_once('/')
            .map_or(reg.url.as_str(), |(b, _)| b);
        Ok(format!("{base}/{rel}"))
    }

    /// Fetches each registry's index, accepts it if it is newer and current, applies updates
    /// that need no approval, and reloads. Errors are kept per registry; the last good index
    /// stays in force (installed plugins keep running).
    pub async fn refresh(&self, store: &Store) -> anyhow::Result<()> {
        let Some(cfg) = &self.cfg else { return Ok(()) };
        let _t = self.turn.lock().await;
        let stored: BTreeMap<String, (u64, String)> = store
            .plugin_indexes()
            .await?
            .into_iter()
            .map(|(r, v, h, _)| (r, (v, h)))
            .collect();
        for reg in &cfg.registries {
            let res = async {
                let bytes = self.fetch(&reg.url).await?;
                let cur = stored.get(&reg.name).map(|(v, h)| (*v, h.as_str()));
                let ix = Index::verify(&bytes, &reg.root_keys, now(), cur)
                    .map_err(|r| anyhow::anyhow!("{r}"))?;
                if ix.registry != reg.name {
                    bail!("the index is for the registry {:?}", ix.registry);
                }
                store
                    .plugin_index_put(&reg.name, ix.version, &ix.hash, &bytes, now())
                    .await?;
                anyhow::Ok(ix.version)
            }
            .await;
            if let Ok(mut errs) = self.fetch_errors.write() {
                match res {
                    Ok(v) => {
                        tracing::info!(registry = %reg.name, version = v, "plugin index accepted");
                        errs.remove(&reg.name);
                    }
                    Err(e) => {
                        tracing::warn!(registry = %reg.name, error = %e, "plugin index refused or unreachable");
                        errs.insert(reg.name.clone(), e.to_string());
                    }
                }
            }
        }
        if let Ok(mut t) = self.fetched_at.write() {
            *t = now();
        }
        self.reload(store).await?;
        self.auto_update(store).await?;
        Ok(())
    }

    /// PLUG-A3: newer versions with the same major and no new permission install on their
    /// own (unless pinned or the policy says no); anything else waits as `pending`.
    async fn auto_update(&self, store: &Store) -> anyhow::Result<()> {
        let Some(cfg) = &self.cfg else { return Ok(()) };
        let snap = self.snapshot();
        let mut changed = false;
        for i in snap
            .installs
            .iter()
            .filter(|i| i.state == "active" && !i.pinned)
        {
            let (Some(reg), Some(ix)) = (cfg.registry(&i.registry), snap.indexes.get(&i.registry))
            else {
                continue;
            };
            let Ok(cur) = semver::Version::parse(&i.version) else {
                continue;
            };
            let Some(cand) = self.newest(ix, &i.plugin_id, Some(&cur)) else {
                continue;
            };
            let new_v = cand["version"].as_str().unwrap_or_default().to_string();
            let policy = self.policy(store, &i.host_id).await?;
            let Some(loaded) = snap.packages.get(&format!("{}@{}", i.plugin_id, i.version)) else {
                continue;
            };
            let new_perms = Permissions::parse(cand.get("permissions")).unwrap_or_default();
            let added = loaded.pkg.manifest.permissions.added_in(&new_perms);
            let st = standing(cfg, &policy, reg, cand, None, &self.version);
            let same_major = semver::Version::parse(&new_v).is_ok_and(|v| v.major == cur.major);
            let mut row = i.clone();
            if policy.auto_update && same_major && added.is_empty() && st.state != "blocked" {
                match self.obtain(store, &snap, reg, cand).await {
                    Ok((bytes, pkg)) => {
                        store
                            .plugin_package_put(
                                &pkg.manifest.key(),
                                &reg.name,
                                &pkg.manifest_hash,
                                &bytes,
                                now(),
                            )
                            .await?;
                        tracing::info!(host = %i.host_id, plugin = %i.plugin_id, from = %i.version, to = %new_v, "plugin updated (same permissions)");
                        row.previous = row.version.clone();
                        row.version = new_v;
                        row.pending.clear();
                    }
                    Err(r) => {
                        tracing::warn!(plugin = %i.plugin_id, version = %new_v, reason = %r, "plugin update refused");
                        continue;
                    }
                }
            } else if row.pending != new_v {
                row.pending = new_v;
            } else {
                continue;
            }
            row.updated_at = now();
            store.plugin_install_put(&row).await?;
            changed = true;
        }
        if changed {
            self.reload(store).await?;
        }
        Ok(())
    }

    /// The newest compatible, unrevoked version of `id` in `ix` (newer than `than`).
    fn newest<'a>(
        &self,
        ix: &'a Index,
        id: &str,
        than: Option<&semver::Version>,
    ) -> Option<&'a Value> {
        ix.versions(id).into_iter().find(|e| {
            let v = e["version"]
                .as_str()
                .and_then(|s| semver::Version::parse(s).ok());
            let publisher = e["publisher"]["id"].as_str().unwrap_or_default();
            v.as_ref().is_some_and(|v| than.is_none_or(|t| v > t))
                && ix
                    .revoked
                    .find(id, e["version"].as_str().unwrap_or_default(), publisher)
                    .is_none()
                && e["engines"].as_str().is_some_and(|r| {
                    let mut s = self.version.clone();
                    s.pre = semver::Prerelease::EMPTY;
                    parse_range(r).is_ok_and(|r| r.matches(&s))
                })
        })
    }

    /// The package for an index entry: from the store if an upload or an earlier install put
    /// it there, else downloaded; checked either way.
    async fn obtain(
        &self,
        store: &Store,
        snap: &Snapshot,
        reg: &RegistryCfg,
        entry: &Value,
    ) -> Result<(Vec<u8>, Package), Refusal> {
        let key = format!(
            "{}@{}",
            entry["id"].as_str().unwrap_or_default(),
            entry["version"].as_str().unwrap_or_default()
        );
        let bytes = match store.plugin_package(&key).await.ok().flatten() {
            Some(b) => b,
            None => {
                let url = Self::package_url(reg, entry)
                    .map_err(|e| Refusal::new(code::UNAVAILABLE, e.to_string()))?;
                self.fetch(&url).await.map_err(|e| {
                    Refusal::new(code::UNAVAILABLE, format!("downloading {key}: {e}"))
                })?
            }
        };
        let (pkg, _) = self.verify(snap, reg, &bytes)?;
        if pkg.manifest.key() != key || entry["manifest"] != pkg.manifest_hash.as_str() {
            return Err(Refusal::new(
                oc_plugin::code::TAMPERED,
                format!("{key} differs from the version in the index"),
            ));
        }
        Ok((bytes, pkg))
    }

    // ---------------------------------------------------------------- policy

    pub async fn policy(&self, store: &Store, host: &str) -> anyhow::Result<Policy> {
        Ok(match store.plugin_policy(host).await? {
            Some(b) => serde_json::from_str(&b).unwrap_or_default(),
            None => Policy::default(),
        })
    }

    pub async fn put_policy(
        &self,
        store: &Store,
        a: &Actor,
        body: &Value,
    ) -> Result<Value, PluginError> {
        self.cfg_for(&a.host)?;
        if !a.admin {
            return Err(PluginError::admin());
        }
        let p: Policy = serde_json::from_value(body.clone())
            .map_err(|e| PluginError::bad(format!("policy: {e}")))?;
        p.check().map_err(PluginError::bad)?;
        store
            .plugin_policy_put(
                &a.host.id,
                &serde_json::to_string(&p).map_err(PluginError::internal)?,
                now(),
            )
            .await?;
        Ok(json!({"policy": p}))
    }

    // ---------------------------------------------------------------- reading

    #[allow(clippy::too_many_arguments)]
    fn entry_json(
        &self,
        cfg: &PluginsConfig,
        snap: &Snapshot,
        policy: &Policy,
        reg: &RegistryCfg,
        ix: &Index,
        e: &Value,
        a: &Actor,
        requested: &BTreeSet<String>,
    ) -> Value {
        let id = e["id"].as_str().unwrap_or_default();
        let version = e["version"].as_str().unwrap_or_default();
        let publisher = e["publisher"]["id"].as_str().unwrap_or_default();
        let revoked = ix.revoked.find(id, version, publisher);
        let st = standing(cfg, policy, reg, e, revoked, &self.version);
        let installed = snap.install(&a.host.id, id);
        let action = if installed.is_some() {
            "installed"
        } else if st.state == "blocked" {
            "blocked"
        } else if a.admin {
            "install"
        } else if requested.contains(id) {
            "requested"
        } else {
            match policy.install {
                InstallMode::Admins => "ask-admin",
                InstallMode::AnyoneAllowedList
                    if policy.allowed.iter().any(|x| x == id) && st.state == "ok" =>
                {
                    "install"
                }
                _ => "request",
            }
        };
        let mut v = e.clone();
        if let Some(o) = v.as_object_mut() {
            o.remove("package");
        }
        v["registry"] = json!(reg.name);
        v["registryTitle"] = json!(reg.title);
        v["verified"] = json!(ix.publishers.get(publisher).is_some_and(|p| p.verified));
        v["reviewed"] = json!(reg.mode() == TrustMode::Both || e["signed"] != false);
        v["standing"] = json!(st);
        v["action"] = json!(action);
        v["installed"] = installed.map_or(
            Value::Null,
            |i| json!({"version": i.version, "enabled": i.enabled, "state": i.state}),
        );
        v
    }

    async fn requested_by(&self, store: &Store, a: &Actor) -> anyhow::Result<BTreeSet<String>> {
        Ok(store
            .plugin_requests(&a.host.id, now())
            .await?
            .into_iter()
            .filter(|r| r.state == "open" && r.user_id == a.user_id)
            .map(|r| r.plugin_id)
            .collect())
    }

    /// Browse: the newest version of every plugin in every registry, with its standing for
    /// this person (blocked ones stay, with the reason).
    pub async fn catalog(&self, store: &Store, a: &Actor, q: &str) -> Result<Value, PluginError> {
        let cfg = self.cfg_for(&a.host)?;
        let snap = self.snapshot();
        let policy = self.policy(store, &a.host.id).await?;
        let requested = self.requested_by(store, a).await?;
        let q = q.trim().to_lowercase();
        let mut items = vec![];
        for reg in &cfg.registries {
            let Some(ix) = snap.indexes.get(&reg.name) else {
                continue;
            };
            let ids: BTreeSet<&str> = ix.plugins.iter().filter_map(|e| e["id"].as_str()).collect();
            for id in ids {
                let Some(e) = self
                    .newest(ix, id, None)
                    .or_else(|| ix.versions(id).into_iter().next())
                else {
                    continue;
                };
                let hay = format!(
                    "{} {} {}",
                    id,
                    e["title"].as_str().unwrap_or(""),
                    e["summary"].as_str().unwrap_or("")
                )
                .to_lowercase();
                if !q.is_empty() && !hay.contains(&q) {
                    continue;
                }
                items.push(self.entry_json(cfg, &snap, &policy, reg, ix, e, a, &requested));
            }
        }
        Ok(json!({"items": items, "admin": a.admin, "install": policy.install}))
    }

    /// One plugin: every version, the publisher, the signatures and the index it is in.
    pub async fn details(
        &self,
        store: &Store,
        a: &Actor,
        registry: &str,
        id: &str,
    ) -> Result<Value, PluginError> {
        let cfg = self.cfg_for(&a.host)?;
        let reg = cfg
            .registry(registry)
            .ok_or_else(|| PluginError::not_found(registry))?;
        let snap = self.snapshot();
        let ix = snap
            .indexes
            .get(&reg.name)
            .ok_or_else(|| PluginError::not_found(registry))?;
        let versions = ix.versions(id);
        let e = self
            .newest(ix, id, None)
            .or_else(|| versions.first().copied())
            .ok_or_else(|| PluginError::not_found(id))?;
        let policy = self.policy(store, &a.host.id).await?;
        let requested = self.requested_by(store, a).await?;
        let mut v = self.entry_json(cfg, &snap, &policy, reg, ix, e, a, &requested);
        let publisher = e["publisher"]["id"].as_str().unwrap_or_default();
        v["publisherInfo"] = ix.publishers.get(publisher).map_or(Value::Null, |p| {
            json!({"name": p.name, "verified": p.verified, "url": p.url,
                "keys": p.keys.iter().map(|k| k.id()).collect::<Vec<_>>()})
        });
        v["versions"] = json!(versions.iter().map(|x| {
            let ver = x["version"].as_str().unwrap_or_default();
            json!({"version": ver, "updated": x["updated"], "engines": x["engines"], "manifest": x["manifest"],
                "sha256": x["sha256"], "revoked": ix.revoked.find(id, ver, publisher).map(|r| &r.reason)})
        }).collect::<Vec<_>>());
        v["index"] = json!({"registry": reg.name, "version": ix.version, "issued": ix.issued, "expires": ix.expires,
            "signatures": reg.signatures(), "fresh": ix.expires > now()});
        if let Some(l) = snap.packages.get(&format!(
            "{id}@{}",
            e["version"].as_str().unwrap_or_default()
        )) {
            v["verdict"] = json!(l.verdict);
            v["files"] = json!(
                l.pkg
                    .manifest
                    .files
                    .keys()
                    .map(|p| json!({"path": p, "size": l.pkg.files.get(p).map_or(0, Vec::len)}))
                    .collect::<Vec<_>>()
            );
        }
        Ok(v)
    }

    /// The manager: operator limits, policy, installed plugins with updates, index state.
    pub async fn overview(&self, store: &Store, a: &Actor) -> Result<Value, PluginError> {
        let cfg = self.cfg_for(&a.host)?;
        let snap = self.snapshot();
        let policy = self.policy(store, &a.host.id).await?;
        let mut installed = vec![];
        for i in snap.installs.iter().filter(|i| i.host_id == a.host.id) {
            let key = format!("{}@{}", i.plugin_id, i.version);
            let l = snap.packages.get(&key);
            let ix = snap.indexes.get(&i.registry);
            let mut update = Value::Null;
            if let (Some(l), Some(ix), false) = (l, ix, i.pending.is_empty())
                && let Some(e) = ix.entry(&i.plugin_id, &i.pending)
            {
                let np = Permissions::parse(e.get("permissions")).unwrap_or_default();
                update = json!({"version": i.pending, "added": l.pkg.manifest.permissions.added_in(&np),
                        "permissions": np.to_json(), "needsApproval": true});
            }
            installed.push(json!({
                "id": i.plugin_id, "registry": i.registry, "version": i.version, "previous": i.previous,
                "enabled": i.enabled, "pinned": i.pinned, "state": i.state, "reason": i.reason,
                "approved": i.approved, "installedAt": i.installed_at, "updatedAt": i.updated_at,
                "title": l.map(|l| l.pkg.manifest.title.clone()),
                "publisher": l.map(|l| json!(l.pkg.manifest.publisher)),
                "kinds": l.map(|l| json!(l.pkg.manifest.contributes.kinds())),
                "permissions": l.map(|l| l.pkg.manifest.permissions.to_json()),
                "server": l.is_some_and(|l| l.pkg.manifest.permissions.server),
                "update": update,
            }));
        }
        let errs = self
            .fetch_errors
            .read()
            .map(|e| e.clone())
            .unwrap_or_default();
        let indexes: Vec<Value> = cfg
            .registries
            .iter()
            .map(|r| {
                let ix = snap.indexes.get(&r.name);
                json!({"registry": r.name, "title": r.title, "version": ix.map(|i| i.version),
                "expires": ix.map(|i| i.expires), "fresh": ix.is_some_and(|i| i.expires > now()),
                "error": errs.get(&r.name)})
            })
            .collect();
        let open = if a.admin {
            store
                .plugin_requests(&a.host.id, now())
                .await?
                .iter()
                .filter(|r| r.state == "open")
                .count()
        } else {
            0
        };
        Ok(json!({
            "admin": a.admin,
            "operator": {"serverCode": cfg.server_code, "uploads": cfg.uploads,
                "members": cfg.members, "connections": cfg.connections,
                "registries": cfg.registries.iter().map(|r| json!({"name": r.name, "title": r.title,
                    "signatures": r.signatures(), "allowUnsigned": r.allow_unsigned})).collect::<Vec<_>>()},
            "policy": policy, "installed": installed, "indexes": indexes,
            "checkedAt": self.fetched_at.read().map(|t| *t).unwrap_or(0), "openRequests": open,
        }))
    }

    // ---------------------------------------------------------------- changing

    /// Installs (or updates to) `version` (default: the newest compatible) of `id` from
    /// `registry` for the actor's host. `accept` must name every permission it asks for.
    #[allow(clippy::too_many_arguments)]
    pub async fn install(
        &self,
        store: &Store,
        a: &Actor,
        registry: &str,
        id: &str,
        version: Option<&str>,
        accept: &[String],
        request: Option<&str>,
    ) -> Result<Value, PluginError> {
        let cfg = self.cfg_for(&a.host)?;
        let _t = self.turn.lock().await;
        let reg = cfg
            .registry(registry)
            .ok_or_else(|| PluginError::not_found(registry))?;
        let snap = self.snapshot();
        let ix = snap.indexes.get(&reg.name).ok_or_else(|| {
            PluginError::new(
                503,
                code::UNAVAILABLE,
                format!("no current signed index from {}", reg.title),
            )
        })?;
        if ix.expires <= now() {
            return Err(PluginError::new(
                503,
                oc_plugin::code::INDEX_EXPIRED,
                format!(
                    "the index from {} has expired; nothing installs until it is refreshed",
                    reg.title
                ),
            ));
        }
        let e = match version {
            Some(v) => ix.entry(id, v),
            None => self.newest(ix, id, None),
        }
        .ok_or_else(|| {
            PluginError::not_found(&format!(
                "{id}{}",
                version.map(|v| format!("@{v}")).unwrap_or_default()
            ))
        })?;
        let policy = self.policy(store, &a.host.id).await?;
        let ver = e["version"].as_str().unwrap_or_default();
        let publisher = e["publisher"]["id"].as_str().unwrap_or_default();
        let st = standing(
            cfg,
            &policy,
            reg,
            e,
            ix.revoked.find(id, ver, publisher),
            &self.version,
        );
        if st.state == "blocked" {
            return Err(PluginError::blocked(&st));
        }
        // PLUG-A4: only an admin installs, except allowed plugins in anyone mode.
        let self_service = policy.install == InstallMode::AnyoneAllowedList
            && policy.allowed.iter().any(|x| x == id)
            && st.state == "ok";
        if !a.admin && !self_service {
            return Err(PluginError::admin());
        }
        let (bytes, pkg) = self
            .obtain(store, &snap, reg, e)
            .await
            .map_err(PluginError::refusal)?;
        let asks = pkg.manifest.permissions.flat();
        let accepted: BTreeSet<&str> = accept.iter().map(String::as_str).collect();
        let missing: Vec<&String> = asks
            .iter()
            .filter(|p| !accepted.contains(p.as_str()))
            .collect();
        if !missing.is_empty() {
            let mut err = PluginError::new(
                409,
                code::CONSENT_REQUIRED,
                format!(
                    "{} asks for permissions that were not accepted: {}",
                    pkg.manifest.title,
                    missing
                        .iter()
                        .map(|s| s.as_str())
                        .collect::<Vec<_>>()
                        .join(", ")
                ),
            );
            err.extra = Some(("permissions", json!(asks)));
            return Err(err);
        }
        store
            .plugin_package_put(
                &pkg.manifest.key(),
                &reg.name,
                &pkg.manifest_hash,
                &bytes,
                now(),
            )
            .await?;
        let t = now();
        let prev = snap.install(&a.host.id, id).cloned();
        let row = InstallRow {
            host_id: a.host.id.clone(),
            plugin_id: id.to_string(),
            registry: reg.name.clone(),
            version: ver.to_string(),
            previous: prev
                .as_ref()
                .filter(|p| p.version != ver)
                .map(|p| p.version.clone())
                .unwrap_or_default(),
            pending: String::new(),
            enabled: prev.as_ref().is_none_or(|p| p.enabled),
            pinned: prev.as_ref().is_some_and(|p| p.pinned),
            approved: asks.into_iter().collect(),
            state: "active".into(),
            reason: String::new(),
            installed_by: if prev.is_some() {
                prev.as_ref()
                    .map(|p| p.installed_by.clone())
                    .unwrap_or_default()
            } else {
                a.user_id.clone()
            },
            installed_at: prev.as_ref().map_or(t, |p| p.installed_at),
            updated_at: t,
        };
        store.plugin_install_put(&row).await?;
        if let Some(rid) = request {
            self.close_request(store, a, rid, "approved", "").await?;
        }
        tracing::info!(host = %a.host.id, plugin = %id, version = %ver, "plugin installed");
        drop(_t);
        self.reload(store).await?;
        Ok(
            json!({"installed": {"id": id, "version": ver, "registry": reg.name, "previous": row.previous},
            "contributes": pkg.manifest.contributes, "kinds": pkg.manifest.contributes.kinds()}),
        )
    }

    /// Roll back to the version before the last update; pinned so it stays there.
    pub async fn rollback(&self, store: &Store, a: &Actor, id: &str) -> Result<Value, PluginError> {
        let cfg = self.cfg_for(&a.host)?;
        if !a.admin {
            return Err(PluginError::admin());
        }
        let snap = self.snapshot();
        let mut row = snap
            .install(&a.host.id, id)
            .cloned()
            .ok_or_else(|| PluginError::not_found(id))?;
        if row.previous.is_empty() {
            return Err(PluginError::new(
                409,
                code::NO_ROLLBACK,
                "there is no earlier version to roll back to",
            ));
        }
        let reg = cfg
            .registry(&row.registry)
            .ok_or_else(|| PluginError::not_found(&row.registry))?;
        let key = format!("{id}@{}", row.previous);
        let bytes = store.plugin_package(&key).await?.ok_or_else(|| {
            PluginError::new(
                409,
                code::NO_ROLLBACK,
                "the earlier version is no longer on this server",
            )
        })?;
        let (pkg, _) = self
            .verify(&snap, reg, &bytes)
            .map_err(PluginError::refusal)?;
        // The earlier version's permissions were approved before; a roll back never adds one.
        let old = std::mem::take(&mut row.previous);
        row.previous = std::mem::replace(&mut row.version, old);
        row.approved = pkg.manifest.permissions.flat().into_iter().collect();
        row.pinned = true;
        row.pending.clear();
        row.updated_at = now();
        store.plugin_install_put(&row).await?;
        self.reload(store).await?;
        Ok(
            json!({"installed": {"id": id, "version": row.version, "previous": row.previous, "pinned": true}}),
        )
    }

    /// Switch on or off, pin or unpin.
    pub async fn patch(
        &self,
        store: &Store,
        a: &Actor,
        id: &str,
        enabled: Option<bool>,
        pinned: Option<bool>,
    ) -> Result<Value, PluginError> {
        self.cfg_for(&a.host)?;
        if !a.admin {
            return Err(PluginError::admin());
        }
        let snap = self.snapshot();
        let mut row = snap
            .install(&a.host.id, id)
            .cloned()
            .ok_or_else(|| PluginError::not_found(id))?;
        if let Some(e) = enabled {
            row.enabled = e;
        }
        if let Some(p) = pinned {
            row.pinned = p;
        }
        row.updated_at = now();
        store.plugin_install_put(&row).await?;
        self.reload(store).await?;
        Ok(
            json!({"installed": {"id": id, "version": row.version, "enabled": row.enabled, "pinned": row.pinned}}),
        )
    }

    pub async fn remove(&self, store: &Store, a: &Actor, id: &str) -> Result<Value, PluginError> {
        self.cfg_for(&a.host)?;
        if !a.admin {
            return Err(PluginError::admin());
        }
        if !store.plugin_install_delete(&a.host.id, id).await? {
            return Err(PluginError::not_found(id));
        }
        let _ = store.plugin_packages_gc(now()).await;
        self.reload(store).await?;
        Ok(json!({"removed": id}))
    }

    /// Air-gapped servers: an admin uploads a signed package; it must be listed in one of the
    /// operator's registries (an offline bundle is a `file://` registry) with the same hash.
    pub async fn upload(
        &self,
        store: &Store,
        a: &Actor,
        bytes: &[u8],
    ) -> Result<Value, PluginError> {
        let cfg = self.cfg_for(&a.host)?;
        if !a.admin {
            return Err(PluginError::admin());
        }
        if !cfg.uploads {
            return Err(PluginError::new(
                403,
                code::SOURCE_OFF,
                "uploads are off on this server ([plugins] uploads)",
            ));
        }
        let pkg = Package::read(bytes).map_err(PluginError::refusal)?;
        let snap = self.snapshot();
        let key = pkg.manifest.key();
        let listed = cfg.registries.iter().find(|r| {
            snap.indexes
                .get(&r.name)
                .and_then(|ix| ix.entry(&pkg.manifest.id, &pkg.manifest.version.to_string()))
                .is_some_and(|e| e["manifest"] == pkg.manifest_hash.as_str())
        });
        let Some(reg) = listed else {
            return Err(PluginError::refusal(Refusal::new(
                oc_plugin::code::NOT_IN_INDEX,
                format!("{key} is not in any registry index this server trusts"),
            )));
        };
        let (_, verdict) = self
            .verify(&snap, reg, bytes)
            .map_err(PluginError::refusal)?;
        store
            .plugin_package_put(&key, &reg.name, &pkg.manifest_hash, bytes, now())
            .await?;
        Ok(
            json!({"registry": reg.name, "id": pkg.manifest.id, "version": pkg.manifest.version.to_string(),
            "permissions": pkg.manifest.permissions.flat(), "verdict": verdict}),
        )
    }

    // ---------------------------------------------------------------- requests

    pub async fn request(
        &self,
        store: &Store,
        a: &Actor,
        registry: &str,
        id: &str,
        reason: &str,
    ) -> Result<Value, PluginError> {
        let cfg = self.cfg_for(&a.host)?;
        let reg = cfg
            .registry(registry)
            .ok_or_else(|| PluginError::not_found(registry))?;
        let snap = self.snapshot();
        let ix = snap
            .indexes
            .get(&reg.name)
            .ok_or_else(|| PluginError::not_found(registry))?;
        let e = self
            .newest(ix, id, None)
            .ok_or_else(|| PluginError::not_found(id))?;
        let policy = self.policy(store, &a.host.id).await?;
        if policy.install == InstallMode::Admins {
            return Err(PluginError::new(
                403,
                code::ADMIN_REQUIRED,
                "your organisation's admins choose plugins; ask them directly",
            ));
        }
        let st = standing(cfg, &policy, reg, e, None, &self.version);
        if st.state == "blocked" && st.who.as_deref() != Some("admin") {
            return Err(PluginError::blocked(&st));
        }
        if reason.chars().count() > 500 {
            return Err(PluginError::bad("the reason is longer than 500 characters"));
        }
        let open = store.plugin_requests(&a.host.id, now()).await?;
        if let Some(r) = open
            .iter()
            .find(|r| r.state == "open" && r.user_id == a.user_id && r.plugin_id == id)
        {
            return Ok(json!({"request": request_json(r)}));
        }
        if open.iter().filter(|r| r.state == "open").count() >= 200 {
            return Err(PluginError::new(
                429,
                "RATE_LIMITED",
                "too many open requests",
            ));
        }
        let r = RequestRow {
            id: ulid::Ulid::new().to_string(),
            host_id: a.host.id.clone(),
            registry: reg.name.clone(),
            plugin_id: id.to_string(),
            user_id: a.user_id.clone(),
            user_name: a.user_name.clone(),
            reason: reason.trim().to_string(),
            state: "open".into(),
            answer: String::new(),
            created_at: now(),
            closed_at: 0,
        };
        store.plugin_request_put(&r).await?;
        Ok(json!({"request": request_json(&r)}))
    }

    /// Admins see every request; people see their own.
    pub async fn requests(&self, store: &Store, a: &Actor) -> Result<Value, PluginError> {
        let cfg = self.cfg_for(&a.host)?;
        let snap = self.snapshot();
        let rows = store.plugin_requests(&a.host.id, now()).await?;
        let items: Vec<Value> = rows.iter().filter(|r| a.admin || r.user_id == a.user_id).map(|r| {
            let mut v = request_json(r);
            if let (Some(reg), Some(ix)) = (cfg.registry(&r.registry), snap.indexes.get(&r.registry))
                && let Some(e) = self.newest(ix, &r.plugin_id, None)
            {
                    v["plugin"] = json!({"title": e["title"], "publisher": e["publisher"], "version": e["version"],
                        "server": e["server"], "verified": ix.publishers.get(e["publisher"]["id"].as_str().unwrap_or_default()).is_some_and(|p| p.verified)});
                    v["standing"] = json!(standing(cfg, &Policy::default(), reg, e, None, &self.version));
                            }
            v["installed"] = json!(snap.install(&a.host.id, &r.plugin_id).map(|i| &i.version));
            v
        }).collect();
        Ok(json!({"items": items}))
    }

    pub async fn close_request(
        &self,
        store: &Store,
        a: &Actor,
        rid: &str,
        state: &str,
        answer: &str,
    ) -> Result<Value, PluginError> {
        self.cfg_for(&a.host)?;
        if !a.admin {
            return Err(PluginError::admin());
        }
        let mut r = store
            .plugin_requests(&a.host.id, now())
            .await?
            .into_iter()
            .find(|r| r.id == rid)
            .ok_or_else(|| PluginError::not_found("the request"))?;
        r.state = state.to_string();
        r.answer = answer.chars().take(500).collect();
        r.closed_at = now();
        store.plugin_request_put(&r).await?;
        Ok(json!({"request": request_json(&r)}))
    }

    // ---------------------------------------------------------------- reporting

    /// `/healthz`: refused installs and the index state (`None` when plugins are off).
    pub fn health(&self) -> Option<Value> {
        let cfg = self.cfg.as_ref()?;
        let snap = self.snapshot();
        let errs = self
            .fetch_errors
            .read()
            .map(|e| e.clone())
            .unwrap_or_default();
        Some(json!({
            "installed": snap.installs.len(),
            "refused": snap.refused,
            "indexes": cfg.registries.iter().map(|r| {
                let ix = snap.indexes.get(&r.name);
                json!({"registry": r.name, "version": ix.map(|i| i.version), "expires": ix.map(|i| i.expires), "error": errs.get(&r.name)})
            }).collect::<Vec<_>>(),
        }))
    }

    /// The session's `plugins` (editor): whether the marketplace shows and who may manage.
    pub fn session_json(&self, host: &HostConfig, admin: bool) -> Value {
        json!({"enabled": self.on_for(host), "admin": admin && self.on_for(host)})
    }

    /// Runs refresh every `refresh` and reload every 30 s until the process ends.
    pub fn spawn(self: &Arc<Self>, store: Store) {
        let Some(cfg) = &self.cfg else { return };
        let every = cfg.refresh;
        let me = self.clone();
        tokio::spawn(async move {
            let mut last_refresh: Option<tokio::time::Instant> = None;
            loop {
                let due = last_refresh.is_none_or(|t| t.elapsed() >= every);
                let r = if due {
                    last_refresh = Some(tokio::time::Instant::now());
                    me.refresh(&store).await
                } else {
                    me.reload(&store).await
                };
                if let Err(e) = r {
                    tracing::warn!(error = %e, "plugin store sync");
                }
                tokio::time::sleep(Duration::from_secs(30)).await;
            }
        });
    }
}

fn request_json(r: &RequestRow) -> Value {
    json!({"id": r.id, "registry": r.registry, "pluginId": r.plugin_id,
        "user": {"id": r.user_id, "name": r.user_name}, "reason": r.reason,
        "state": r.state, "answer": r.answer, "createdAt": r.created_at, "closedAt": r.closed_at})
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg() -> PluginsConfig {
        PluginsConfig::parse(&format!(
            "[plugins]\n[plugins.registries.marketplace]\nurl = \"https://m.example/index.json\"\nroot_keys = [\"{}\"]\n",
            oc_plugin::keys::SecretKey::from_seed([1; 32]).public()
        ))
        .unwrap()
        .unwrap()
    }

    fn entry(perms: Value) -> Value {
        json!({"id": "acme.lanes", "version": "1.0.0", "title": "Lanes", "engines": ">=0.4",
            "publisher": {"id": "acme"}, "permissions": perms})
    }

    #[test]
    fn operator_config_refuses_what_it_does_not_understand() {
        let c = cfg();
        assert!(!c.server_code && c.uploads && c.registries.len() == 1);
        assert!(
            PluginsConfig::parse("[plugins]\nenabled = false\n")
                .unwrap()
                .is_none()
        );
        for bad in [
            "[plugins]\nserver = true\n",
            "[plugins]\nrefresh_minutes = 120\n",
            "[plugins.registries.marketplace]\nurl = \"https://x\"\nroot_keys = []\n",
            "[plugins.registries.x]\nurl = \"ftp://x\"\nroot_keys = [\"ed25519:AAAA\"]\n",
        ] {
            assert!(
                PluginsConfig::parse(&format!("[plugins]\n{bad}")).is_err()
                    || PluginsConfig::parse(bad).is_err(),
                "{bad}"
            );
        }
        let k = oc_plugin::keys::SecretKey::from_seed([1; 32]).public();
        let e = PluginsConfig::parse(&format!("[plugins]\n[plugins.registries.marketplace]\nurl = \"https://m\"\nroot_keys = [\"{k}\"]\nallow_unsigned = true\n")).unwrap_err();
        assert!(format!("{e:#}").contains("both signatures"), "{e:#}");
    }

    #[test]
    fn standing_follows_operator_policy_and_ceilings() {
        let c = cfg();
        let reg = &c.registries[0];
        let v = semver::Version::new(0, 5, 0);
        let p = Policy::default();
        assert_eq!(
            standing(&c, &p, reg, &entry(json!({"canvas": "read"})), None, &v).state,
            "ok"
        );
        let s = standing(&c, &p, reg, &entry(json!({"server": true})), None, &v);
        assert_eq!(
            (s.state, s.code, s.who.as_deref()),
            ("blocked", Some(code::SERVER_OFF), Some("operator"))
        );
        let s = standing(
            &c,
            &p,
            reg,
            &entry(json!({"network": ["https://api.x.example"]})),
            None,
            &v,
        );
        assert_eq!(
            (s.state, s.needs.clone()),
            (
                "approval",
                vec!["network:https://api.x.example".to_string()]
            )
        );
        let mut never = Policy::default();
        never.ceilings.members = Ceiling::Never;
        assert_eq!(
            standing(&c, &never, reg, &entry(json!({"members": true})), None, &v).code,
            Some(code::CEILING)
        );
        let mut e = entry(json!({}));
        e["signed"] = json!(false);
        assert_eq!(
            standing(&c, &p, reg, &e, None, &v).code,
            Some(oc_plugin::code::UNSIGNED)
        );
        e["signed"] = json!(true);
        e["engines"] = json!(">=0.6");
        assert_eq!(
            standing(&c, &p, reg, &e, None, &v).code,
            Some(oc_plugin::code::INCOMPATIBLE)
        );
        let r = Revocation {
            id: "acme.lanes".into(),
            version: None,
            reason: "bad".into(),
            at: 0,
        };
        assert_eq!(
            standing(&c, &p, reg, &entry(json!({})), Some(&r), &v).code,
            Some(oc_plugin::code::REVOKED)
        );
    }

    #[test]
    fn policies_are_checked() {
        let p: Policy = serde_json::from_value(
            json!({"install": "anyone-allowed-list", "network": ["https://a.example"]}),
        )
        .unwrap();
        assert!(p.check().is_ok());
        let p: Policy = serde_json::from_value(json!({"network": ["http://a.example"]})).unwrap();
        assert!(p.check().is_err());
        assert!(serde_json::from_value::<Policy>(json!({"signatures": false})).is_err());
        assert_eq!(Policy::default().install, InstallMode::Request);
    }
}
