// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 CasualOffice

//! `plugin.json` (PLUG-01, ADR-083, docs/38 §4.1).
//!
//! ```json
//! {
//!   "schema": 1,
//!   "id": "northbeam.swimlanes", "version": "2.4.0",
//!   "title": "Swimlanes", "summary": "Rows in lanes by any select or person field.",
//!   "engines": {"opencanvas": ">=0.5 <0.7"},
//!   "publisher": {"id": "northbeam", "name": "Northbeam Labs", "url": "https://northbeam.example"},
//!   "categories": ["views"], "license": "Apache-2.0", "icon": "assets/icon.svg",
//!   "contributes": {
//!     "blocks": ["blocks/okr/block.json"],
//!     "views": [{"id": "lanes", "title": "Swimlanes", "icon": "columns-3", "entry": "ui/lanes.js"}],
//!     "commands": [{"id": "translate", "title": "Translate selection", "entry": "ui/cmd.js",
//!                   "where": ["palette", "slash"]}],
//!     "importers": [{"id": "vault", "title": "Obsidian vault", "module": "server/vault.wasm"}]
//!   },
//!   "permissions": {"canvas": "read", "view.rows": true, "network": ["https://uploads.northbeam.example"]},
//!   "files": {"ui/lanes.js": "sha384-…"}
//! }
//! ```
//!
//! `files` names every file of the package except `plugin.json` and `signatures/`, each with its
//! SRI sha384; anything else in the zip is refused. Unknown top-level keys are kept (and signed)
//! but ignored, so a later minor schema stays readable.

use std::collections::{BTreeMap, BTreeSet};

use serde::Serialize;
use serde_json::{Value, json};

use crate::{origin_ok, safe_rel_path};

/// Largest `plugin.json`.
pub const MAX_MANIFEST_BYTES: usize = 256 * 1024;
/// Most contributions of one kind.
const MAX_PER_KIND: usize = 32;

/// `canvas` permission.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum CanvasAccess {
    #[default]
    None,
    Read,
    Write,
}

/// What a plugin may do (docs/38 §4.4). A host can narrow it, never widen it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Permissions {
    pub canvas: CanvasAccess,
    #[serde(rename = "view.rows")]
    pub view_rows: bool,
    pub members: bool,
    pub network: Vec<String>,
    pub server: bool,
    pub connections: Vec<String>,
    #[serde(rename = "files.input")]
    pub files_input: bool,
}

impl Permissions {
    /// `permissions` as written in `plugin.json` (or as [`Permissions::to_json`] gives it).
    pub fn parse(v: Option<&Value>) -> Result<Self, String> {
        let mut p = Self::default();
        let Some(v) = v else { return Ok(p) };
        let o = v
            .as_object()
            .ok_or("permissions must be an object".to_string())?;
        let flag = |k: &str, x: &Value| {
            x.as_bool()
                .ok_or_else(|| format!("permissions.{k} must be true or false"))
        };
        let list = |k: &str, x: &Value| -> Result<Vec<String>, String> {
            let a = x
                .as_array()
                .ok_or_else(|| format!("permissions.{k} must be a list"))?;
            if a.len() > 16 {
                return Err(format!("permissions.{k} names more than 16 entries"));
            }
            let mut out: Vec<String> = a
                .iter()
                .map(|s| s.as_str().map(str::to_string))
                .collect::<Option<_>>()
                .ok_or_else(|| format!("permissions.{k} must be a list of strings"))?;
            out.sort();
            out.dedup();
            Ok(out)
        };
        for (k, x) in o {
            match k.as_str() {
                "canvas" => {
                    p.canvas = match x.as_str() {
                        Some("none") => CanvasAccess::None,
                        Some("read") => CanvasAccess::Read,
                        Some("write") => CanvasAccess::Write,
                        _ => return Err("permissions.canvas is \"read\" or \"write\"".into()),
                    }
                }
                "view.rows" => p.view_rows = flag(k, x)?,
                "members" => p.members = flag(k, x)?,
                "server" => p.server = flag(k, x)?,
                "files.input" => p.files_input = flag(k, x)?,
                "network" => {
                    p.network = list(k, x)?;
                    if let Some(bad) = p.network.iter().find(|o| !origin_ok(o)) {
                        return Err(format!(
                            "permissions.network: {bad:?} is not an https:// origin (no path, no wildcard)"
                        ));
                    }
                }
                "connections" => {
                    p.connections = list(k, x)?;
                    if let Some(bad) = p.connections.iter().find(|c| !simple_id(c)) {
                        return Err(format!(
                            "permissions.connections: {bad:?} is not a provider id"
                        ));
                    }
                }
                other => return Err(format!("permissions.{other} is not a permission")),
            }
        }
        Ok(p)
    }

    /// Every permission as one string (`canvas.read`, `network:https://x`, …), for diffs and
    /// ceilings.
    pub fn flat(&self) -> BTreeSet<String> {
        let mut s = BTreeSet::new();
        match self.canvas {
            CanvasAccess::None => {}
            CanvasAccess::Read => {
                s.insert("canvas.read".into());
            }
            CanvasAccess::Write => {
                s.insert("canvas.read".into());
                s.insert("canvas.write".into());
            }
        }
        for (on, name) in [
            (self.view_rows, "view.rows"),
            (self.members, "members"),
            (self.server, "server"),
            (self.files_input, "files.input"),
        ] {
            if on {
                s.insert(name.into());
            }
        }
        s.extend(self.network.iter().map(|o| format!("network:{o}")));
        s.extend(self.connections.iter().map(|c| format!("connections:{c}")));
        s
    }

    /// What `newer` asks for that `self` did not.
    pub fn added_in(&self, newer: &Self) -> Vec<String> {
        let old = self.flat();
        newer
            .flat()
            .into_iter()
            .filter(|p| !old.contains(p))
            .collect()
    }

    pub fn to_json(&self) -> Value {
        serde_json::to_value(self).unwrap_or(Value::Null)
    }
}

/// `publisher`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Publisher {
    pub id: String,
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
}

/// A browser part (database view or command), run in the block origin's sandbox.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct UiPart {
    pub id: String,
    pub title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    pub entry: String,
    /// Commands: `palette`, `slash`, `block-menu`.
    #[serde(rename = "where", skip_serializing_if = "Vec::is_empty")]
    pub places: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shortcut: Option<String>,
}

/// A server part (importer, exporter, action, provider): a WebAssembly component (ADR-084).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ServerPart {
    pub id: String,
    pub title: String,
    pub module: String,
    /// The rest of the declaration (extensions, MIME types, input schema, …), as given.
    #[serde(flatten)]
    pub extra: serde_json::Map<String, Value>,
}

/// `contributes`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Contributes {
    /// Paths of v0.2 `block.json` manifests inside the package (ADR-058).
    pub blocks: Vec<String>,
    pub views: Vec<UiPart>,
    pub commands: Vec<UiPart>,
    pub importers: Vec<ServerPart>,
    pub exporters: Vec<ServerPart>,
    pub actions: Vec<ServerPart>,
    pub providers: Vec<ServerPart>,
}

impl Contributes {
    pub fn server_parts(&self) -> impl Iterator<Item = &ServerPart> {
        self.importers
            .iter()
            .chain(&self.exporters)
            .chain(&self.actions)
            .chain(&self.providers)
    }

    /// Plain-word kinds, for cards and the installed list ("Database view", "Importer", …).
    pub fn kinds(&self) -> Vec<&'static str> {
        let mut k = Vec::new();
        for (n, name) in [
            (self.blocks.len(), "block"),
            (self.views.len(), "view"),
            (self.commands.len(), "command"),
            (self.importers.len(), "importer"),
            (self.exporters.len(), "exporter"),
            (self.actions.len(), "action"),
            (self.providers.len(), "provider"),
        ] {
            if n > 0 {
                k.push(name);
            }
        }
        k
    }

    fn is_empty(&self) -> bool {
        self.kinds().is_empty()
    }
}

/// A checked `plugin.json`.
#[derive(Debug, Clone, PartialEq)]
pub struct Manifest {
    pub id: String,
    pub version: semver::Version,
    pub title: String,
    pub summary: String,
    pub description: Option<String>,
    /// `engines.opencanvas` as written, and parsed.
    pub engines_raw: String,
    pub engines: semver::VersionReq,
    pub publisher: Publisher,
    pub categories: Vec<String>,
    pub license: Option<String>,
    pub source: Option<String>,
    pub icon: Option<String>,
    pub screenshots: Vec<String>,
    pub contributes: Contributes,
    pub permissions: Permissions,
    /// Path → `sha384-…` of every file except `plugin.json` and `signatures/`.
    pub files: BTreeMap<String, String>,
    /// The manifest as written.
    pub raw: Value,
}

/// `[a-z][a-z0-9-]{0,39}`.
pub fn simple_id(s: &str) -> bool {
    let b = s.as_bytes();
    !b.is_empty()
        && b.len() <= 40
        && b[0].is_ascii_lowercase()
        && b.iter()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == b'-')
}

/// A plugin id: `publisher.name`, both simple ids.
pub fn check_plugin_id(id: &str) -> Result<(), String> {
    match id.split_once('.') {
        Some((p, n)) if simple_id(p) && simple_id(n) => Ok(()),
        _ => Err(format!(
            "id {id:?} must be \"publisher.name\" in lower case (letters, digits, hyphens)"
        )),
    }
}

/// `>=0.5 <0.7` (space separated, as npm writes it) or `>=0.5, <0.7`.
pub fn parse_range(s: &str) -> Result<semver::VersionReq, String> {
    let mut parts: Vec<String> = Vec::new();
    let mut pending = String::new();
    for tok in s.split([' ', ',']).filter(|t| !t.is_empty()) {
        pending.push_str(tok);
        if tok
            .bytes()
            .all(|b| matches!(b, b'<' | b'>' | b'=' | b'^' | b'~'))
        {
            continue;
        }
        parts.push(std::mem::take(&mut pending));
    }
    if !pending.is_empty() || parts.is_empty() {
        return Err(format!("engines.opencanvas {s:?} is not a version range"));
    }
    semver::VersionReq::parse(&parts.join(", "))
        .map_err(|e| format!("engines.opencanvas {s:?}: {e}"))
}

fn str_field<'a>(o: &'a serde_json::Map<String, Value>, k: &str) -> Result<&'a str, String> {
    o.get(k)
        .and_then(Value::as_str)
        .ok_or_else(|| format!("plugin.json needs {k:?} (a string)"))
}

fn opt_str(
    o: &serde_json::Map<String, Value>,
    k: &str,
    max: usize,
) -> Result<Option<String>, String> {
    match o.get(k) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) if s.chars().count() <= max => Ok(Some(s.clone())),
        Some(Value::String(_)) => Err(format!("{k} is longer than {max} characters")),
        Some(_) => Err(format!("{k} must be a string")),
    }
}

fn text(o: &serde_json::Map<String, Value>, k: &str, max: usize) -> Result<String, String> {
    let s = str_field(o, k)?.trim();
    if s.is_empty() || s.chars().count() > max || s.chars().any(char::is_control) {
        return Err(format!("{k} must be 1 to {max} characters of text"));
    }
    Ok(s.to_string())
}

fn https_url(s: &str) -> bool {
    s.starts_with("https://") && s.len() <= 300 && !s.contains([' ', '"', '<', '>'])
}

fn ui_parts(v: Option<&Value>, kind: &str, command: bool) -> Result<Vec<UiPart>, String> {
    let Some(v) = v else { return Ok(vec![]) };
    let a = v
        .as_array()
        .ok_or_else(|| format!("contributes.{kind} must be a list"))?;
    if a.len() > MAX_PER_KIND {
        return Err(format!(
            "contributes.{kind} has more than {MAX_PER_KIND} entries"
        ));
    }
    let mut out = Vec::new();
    for x in a {
        let o = x
            .as_object()
            .ok_or_else(|| format!("contributes.{kind} entries are objects"))?;
        let id = str_field(o, "id")?;
        if !simple_id(id) {
            return Err(format!("contributes.{kind}: id {id:?} must be a simple id"));
        }
        let entry = str_field(o, "entry")?;
        if !(entry.starts_with("ui/") && entry.ends_with(".js") && safe_rel_path(entry)) {
            return Err(format!(
                "contributes.{kind}.{id}: entry {entry:?} must be a ui/*.js file"
            ));
        }
        let places = match o.get("where") {
            None => vec![],
            Some(w) if command => {
                let w: Vec<String> = w
                    .as_array()
                    .map(|a| {
                        a.iter()
                            .filter_map(|s| s.as_str().map(str::to_string))
                            .collect()
                    })
                    .unwrap_or_default();
                if let Some(bad) = w
                    .iter()
                    .find(|p| !matches!(p.as_str(), "palette" | "slash" | "block-menu"))
                {
                    return Err(format!(
                        "contributes.commands.{id}: where {bad:?} is not palette, slash or block-menu"
                    ));
                }
                w
            }
            Some(_) => return Err(format!("contributes.{kind}.{id}: where is for commands")),
        };
        out.push(UiPart {
            id: id.to_string(),
            title: text(o, "title", 60)?,
            icon: opt_str(o, "icon", 40)?,
            entry: entry.to_string(),
            places,
            shortcut: if command {
                opt_str(o, "shortcut", 30)?
            } else {
                None
            },
        });
    }
    Ok(out)
}

fn server_parts(v: Option<&Value>, kind: &str) -> Result<Vec<ServerPart>, String> {
    let Some(v) = v else { return Ok(vec![]) };
    let a = v
        .as_array()
        .ok_or_else(|| format!("contributes.{kind} must be a list"))?;
    if a.len() > MAX_PER_KIND {
        return Err(format!(
            "contributes.{kind} has more than {MAX_PER_KIND} entries"
        ));
    }
    let mut out = Vec::new();
    for x in a {
        let o = x
            .as_object()
            .ok_or_else(|| format!("contributes.{kind} entries are objects"))?;
        let id = str_field(o, "id")?;
        if !simple_id(id) {
            return Err(format!("contributes.{kind}: id {id:?} must be a simple id"));
        }
        let module = str_field(o, "module")?;
        if !(module.starts_with("server/") && module.ends_with(".wasm") && safe_rel_path(module)) {
            return Err(format!(
                "contributes.{kind}.{id}: module {module:?} must be a server/*.wasm file"
            ));
        }
        let mut extra = o.clone();
        for k in ["id", "title", "module"] {
            extra.remove(k);
        }
        out.push(ServerPart {
            id: id.to_string(),
            title: text(o, "title", 60)?,
            module: module.to_string(),
            extra,
        });
    }
    Ok(out)
}

impl Manifest {
    pub fn parse(bytes: &[u8]) -> Result<Self, String> {
        if bytes.len() > MAX_MANIFEST_BYTES {
            return Err(format!(
                "plugin.json is larger than {MAX_MANIFEST_BYTES} bytes"
            ));
        }
        let raw: Value =
            serde_json::from_slice(bytes).map_err(|e| format!("plugin.json is not JSON: {e}"))?;
        Self::from_json(raw)
    }

    pub fn from_json(raw: Value) -> Result<Self, String> {
        let o = raw
            .as_object()
            .ok_or("plugin.json must be an object".to_string())?;
        match o.get("schema").and_then(Value::as_u64) {
            Some(1) => {}
            _ => return Err("plugin.json needs \"schema\": 1".into()),
        }
        let id = str_field(o, "id")?.to_string();
        check_plugin_id(&id)?;
        let version = semver::Version::parse(str_field(o, "version")?)
            .map_err(|e| format!("version is not SemVer: {e}"))?;
        let engines_raw = o
            .get("engines")
            .and_then(|e| e.get("opencanvas"))
            .and_then(Value::as_str)
            .ok_or("plugin.json needs engines.opencanvas (a version range)")?
            .to_string();
        let engines = parse_range(&engines_raw)?;
        let po = o
            .get("publisher")
            .and_then(Value::as_object)
            .ok_or("plugin.json needs publisher {id, name}")?;
        let publisher = Publisher {
            id: str_field(po, "id")?.to_string(),
            name: text(po, "name", 80)?,
            url: opt_str(po, "url", 300)?,
        };
        if !id.starts_with(&format!("{}.", publisher.id)) {
            return Err(format!(
                "the id {id:?} must start with the publisher id {:?}",
                publisher.id
            ));
        }
        if publisher.url.as_deref().is_some_and(|u| !https_url(u)) {
            return Err("publisher.url must be an https:// URL".into());
        }
        let categories: Vec<String> = match o.get("categories") {
            None => vec![],
            Some(Value::Array(a)) if a.len() <= 5 => a
                .iter()
                .map(|c| c.as_str().filter(|c| simple_id(c)).map(str::to_string))
                .collect::<Option<_>>()
                .ok_or("categories are simple ids")?,
            Some(_) => return Err("categories is a list of at most 5".into()),
        };
        let source = opt_str(o, "source", 300)?;
        if source.as_deref().is_some_and(|u| !https_url(u)) {
            return Err("source must be an https:// URL".into());
        }
        let icon = opt_str(o, "icon", 200)?;
        if let Some(i) = &icon
            && !(i.starts_with("assets/") && i.ends_with(".svg") && safe_rel_path(i))
        {
            return Err("icon must be an assets/*.svg file".into());
        }
        let screenshots: Vec<String> = match o.get("screenshots") {
            None => vec![],
            Some(Value::Array(a)) if a.len() <= 5 => a
                .iter()
                .map(|c| {
                    c.as_str()
                        .filter(|p| {
                            p.starts_with("assets/") && p.ends_with(".png") && safe_rel_path(p)
                        })
                        .map(str::to_string)
                })
                .collect::<Option<_>>()
                .ok_or("screenshots are assets/*.png files")?,
            Some(_) => return Err("screenshots is a list of at most 5 PNG files".into()),
        };
        let c = o.get("contributes").cloned().unwrap_or(json!({}));
        let co = c
            .as_object()
            .ok_or("contributes must be an object".to_string())?;
        for k in co.keys() {
            if !matches!(
                k.as_str(),
                "blocks"
                    | "views"
                    | "commands"
                    | "importers"
                    | "exporters"
                    | "actions"
                    | "providers"
            ) {
                return Err(format!("contributes.{k} is not an extension point"));
            }
        }
        let blocks: Vec<String> = match co.get("blocks") {
            None => vec![],
            Some(Value::Array(a)) if a.len() <= MAX_PER_KIND => a
                .iter()
                .map(|p| {
                    p.as_str()
                        .filter(|p| {
                            p.starts_with("blocks/")
                                && p.ends_with("/block.json")
                                && safe_rel_path(p)
                        })
                        .map(str::to_string)
                })
                .collect::<Option<_>>()
                .ok_or("contributes.blocks lists blocks/<name>/block.json files")?,
            Some(_) => return Err("contributes.blocks must be a list".into()),
        };
        let contributes = Contributes {
            blocks,
            views: ui_parts(co.get("views"), "views", false)?,
            commands: ui_parts(co.get("commands"), "commands", true)?,
            importers: server_parts(co.get("importers"), "importers")?,
            exporters: server_parts(co.get("exporters"), "exporters")?,
            actions: server_parts(co.get("actions"), "actions")?,
            providers: server_parts(co.get("providers"), "providers")?,
        };
        if contributes.is_empty() {
            return Err("contributes adds nothing".into());
        }
        let permissions = Permissions::parse(o.get("permissions"))?;
        let has_server = contributes.server_parts().next().is_some();
        if has_server != permissions.server {
            return Err(if has_server {
                "importers, exporters, actions and providers run on the server: permissions.server must be true".into()
            } else {
                "permissions.server is true but nothing runs on the server".into()
            });
        }
        let files: BTreeMap<String, String> = match o.get("files") {
            Some(Value::Object(m)) => m
                .iter()
                .map(|(k, v)| v.as_str().map(|s| (k.clone(), s.to_string())))
                .collect::<Option<_>>()
                .ok_or("files maps each path to its sha384")?,
            _ => return Err("plugin.json needs files {path: sha384}".into()),
        };
        for (p, h) in &files {
            if !safe_rel_path(p) || p == "plugin.json" || p.starts_with("signatures/") {
                return Err(format!("files: {p:?} is not a package path"));
            }
            if !allowed_path(p) {
                return Err(format!(
                    "files: {p:?} is outside ui/, server/, assets/, blocks/ and the top-level documents"
                ));
            }
            if !h.starts_with("sha384-") {
                return Err(format!("files: {p:?} needs a sha384- hash"));
            }
            if p.starts_with("server/") && !permissions.server {
                return Err(format!(
                    "{p} runs on the server: permissions.server must be true"
                ));
            }
        }
        let named = contributes
            .blocks
            .iter()
            .chain(contributes.views.iter().map(|v| &v.entry))
            .chain(contributes.commands.iter().map(|v| &v.entry))
            .chain(contributes.server_parts().map(|s| &s.module))
            .chain(icon.iter())
            .chain(screenshots.iter());
        for p in named {
            if !files.contains_key(p) {
                return Err(format!("{p} is named in plugin.json but not in files"));
            }
        }
        Ok(Self {
            title: text(o, "title", 60)?,
            summary: text(o, "summary", 200)?,
            description: opt_str(o, "description", 4000)?,
            license: opt_str(o, "license", 60)?,
            id,
            version,
            engines_raw,
            engines,
            publisher,
            categories,
            source,
            icon,
            screenshots,
            contributes,
            permissions,
            files,
            raw,
        })
    }

    /// `id@version`.
    pub fn key(&self) -> String {
        format!("{}@{}", self.id, self.version)
    }

    /// Whether this server version is in `engines.opencanvas`. Pre-release servers match as
    /// their release (`0.5.0-rc.1` counts as `0.5.0`).
    pub fn compatible_with(&self, server: &semver::Version) -> bool {
        let mut v = server.clone();
        v.pre = semver::Prerelease::EMPTY;
        v.build = semver::BuildMetadata::EMPTY;
        self.engines.matches(&v)
    }

    /// The public description the manager and the index show.
    pub fn describe(&self) -> Value {
        json!({
            "id": self.id, "version": self.version.to_string(), "title": self.title,
            "summary": self.summary, "description": self.description,
            "publisher": self.publisher, "categories": self.categories,
            "license": self.license, "source": self.source, "engines": self.engines_raw,
            "kinds": self.contributes.kinds(), "contributes": self.contributes,
            "permissions": self.permissions.to_json(),
        })
    }
}

/// Top-level documents and the four package directories (docs/38 §4.1).
fn allowed_path(p: &str) -> bool {
    matches!(
        p,
        "README.md" | "CHANGELOG.md" | "LICENSE" | "sbom.cdx.json"
    ) || ["ui/", "server/", "assets/", "blocks/"]
        .iter()
        .any(|d| p.starts_with(d))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub fn sample() -> Value {
        json!({
            "schema": 1, "id": "acme.lanes", "version": "1.0.0",
            "title": "Lanes", "summary": "Rows in lanes.",
            "engines": {"opencanvas": ">=0.5 <0.7"},
            "publisher": {"id": "acme", "name": "Acme"},
            "contributes": {"views": [{"id": "lanes", "title": "Lanes", "entry": "ui/lanes.js"}]},
            "permissions": {"canvas": "read", "view.rows": true},
            "files": {"ui/lanes.js": "sha384-x"}
        })
    }

    #[test]
    fn a_minimal_manifest_parses() {
        let m = Manifest::from_json(sample()).unwrap();
        assert_eq!(m.key(), "acme.lanes@1.0.0");
        assert!(m.compatible_with(&semver::Version::parse("0.5.2").unwrap()));
        assert!(m.compatible_with(&semver::Version::parse("0.6.0-rc.1").unwrap()));
        assert!(!m.compatible_with(&semver::Version::parse("0.7.0").unwrap()));
        assert!(!m.compatible_with(&semver::Version::parse("0.4.4").unwrap()));
        assert_eq!(m.contributes.kinds(), vec!["view"]);
    }

    #[test]
    fn bad_manifests_say_why() {
        let cases: Vec<(&str, Value, &str)> = vec![
            ("id", json!("Acme.lanes"), "publisher.name"),
            ("version", json!("1.0"), "SemVer"),
            (
                "engines",
                json!({"opencanvas": "soon"}),
                "engines.opencanvas",
            ),
            (
                "publisher",
                json!({"id": "other", "name": "O"}),
                "publisher id",
            ),
            ("contributes", json!({"widgets": []}), "extension point"),
            ("contributes", json!({}), "adds nothing"),
            (
                "permissions",
                json!({"network": ["http://x.example"]}),
                "https://",
            ),
            ("permissions", json!({"root": true}), "not a permission"),
            ("files", json!({"../evil": "sha384-x"}), "package path"),
            ("files", json!({"other/x.js": "sha384-x"}), "outside"),
            ("files", json!({}), "not in files"),
            (
                "contributes",
                json!({"importers": [{"id": "x", "title": "X", "module": "server/x.wasm"}]}),
                "permissions.server must be true",
            ),
            (
                "permissions",
                json!({"server": true}),
                "nothing runs on the server",
            ),
        ];
        for (k, v, want) in cases {
            let mut m = sample();
            m[k] = v;
            let err = Manifest::from_json(m).unwrap_err();
            assert!(err.contains(want), "{k}: {err}");
        }
    }

    #[test]
    fn permission_diffs_name_what_is_new() {
        let old = Permissions::parse(Some(&json!({"canvas": "read", "view.rows": true}))).unwrap();
        let new = Permissions::parse(Some(&json!({"canvas": "write", "view.rows": true,
            "network": ["https://uploads.northbeam.example"]})))
        .unwrap();
        assert_eq!(
            old.added_in(&new),
            vec!["canvas.write", "network:https://uploads.northbeam.example"]
        );
        assert!(new.added_in(&old).is_empty());
    }

    #[test]
    fn ranges_accept_npm_and_cargo_spellings() {
        for s in [">=0.5 <0.7", ">=0.5, <0.7", ">= 0.5 < 0.7", "^0.5"] {
            assert!(parse_range(s).is_ok(), "{s}");
        }
        assert!(parse_range(">=").is_err());
    }
}
