// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 CasualOffice

//! Agent runs (docs/45 §4.3, ADR-087): what an MCP client is doing on this canvas right now.
//!
//! The first write of a (client, person) pair starts a run; `run_finish`, Stop or two minutes
//! without a call ends it. A run has one transaction origin (`mcp:<client>#<runId>`) with its own
//! undo manager, and one presence entry, stamped here, that carries what the editor shows: who is
//! writing for whom, the sections still to fill, and how it ended. None of that is file content.
//!
//! An agent owns the blocks it wrote until someone changes them. Ownership is a fingerprint per
//! block, kept in the metadata store (hashes only) so it outlives the run and the room.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

/// Without a call for this long, a run is over: the agent is gone or done.
pub const IDLE: Duration = Duration::from_secs(120);
/// How long Keep / Undo all stay available after a run ended.
pub const UNDO_WINDOW: Duration = Duration::from_secs(30 * 60);
/// Presence entries are dropped by browsers after 30 s without news.
pub const RENEW: Duration = Duration::from_secs(12);
/// Most blocks one agent is remembered as the author of, per canvas.
pub const MAX_OWNED: usize = 5_000;

/// The MCP client behind a tool call.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentInfo {
    pub client_id: String,
    /// The registered client's name or `[host.ai] name`, never a tool argument.
    pub client: String,
    /// The caller is an agent with its own account (docs/45 §5A), shown like any person.
    pub account: bool,
}

/// What a call means for the run.
#[derive(Debug, Clone, Default)]
pub enum Step {
    /// Looks only: keeps a run alive, never starts one.
    #[default]
    Read,
    Write,
    /// The page's sections, by the ids the tool answers in `sections`.
    Outline(Vec<(String, String)>),
    /// Fills one section.
    Section(String),
    Finish(Option<String>),
}

/// The caller of a tool step, for the room.
#[derive(Debug, Clone)]
pub struct RunCall {
    pub info: AgentInfo,
    pub user_id: String,
    pub user_name: String,
    pub color: String,
    pub step: Step,
    /// A page tool, whose answer names the run and what is left. The other tools answer exactly
    /// what their API operation answers (HAPI-08).
    pub page: bool,
    /// Filled by the room before the tool runs; the tool reads it.
    pub view: Arc<OnceLock<RunView>>,
}

/// What a writing tool needs to know about its run.
#[derive(Debug, Clone, Default)]
pub struct RunView {
    pub origin: String,
    /// The app's name, for the people who review its suggestions.
    pub client: String,
    /// Blocks this agent wrote and nobody changed since.
    pub owned: HashSet<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Writing,
    Done,
    Stopped,
    Lost,
}

impl Status {
    pub fn as_str(self) -> &'static str {
        match self {
            Status::Writing => "writing",
            Status::Done => "done",
            Status::Stopped => "stopped",
            Status::Lost => "lost",
        }
    }
}

#[derive(Debug, Clone)]
pub struct Section {
    pub id: String,
    pub heading: String,
    pub intent: String,
    pub done: bool,
}

pub struct Run {
    pub id: String,
    pub origin: String,
    pub info: AgentInfo,
    pub user_id: String,
    pub user_name: String,
    pub color: String,
    pub sections: Vec<Section>,
    pub status: Status,
    pub summary: Option<String>,
    /// Top-level blocks it wrote.
    pub wrote: Vec<String>,
    pub cursor: Option<String>,
    /// The next document update is this agent's: browsers type it out (docs/45 §4.3).
    pub typing: bool,
    pub last_call: Instant,
    pub sent: Instant,
    /// Kept or undone after a Stop: off the page, but the agent is still refused.
    pub closed: bool,
}

impl Run {
    /// The presence entry. An agent account looks like any person; your own AI says so.
    pub fn presence(&self) -> Value {
        let cursor = (self.cursor.is_some() || self.typing).then(|| {
            let mut c = json!({});
            if let Some(b) = &self.cursor {
                c["blockId"] = json!(b);
            }
            if self.typing {
                c["typing"] = json!(true);
            }
            c
        });
        if self.info.account {
            return json!({
                "user": {"id": self.user_id, "name": self.user_name, "color": self.color},
                "cursor": cursor,
            });
        }
        json!({
            "agent": true,
            "user": {"id": self.origin, "name": self.info.client, "color": "#7a45f0",
                "agent": true, "onBehalfOfName": self.user_name},
            "cursor": cursor,
            "run": {
                "id": self.id, "client": self.info.client,
                "forId": self.user_id, "forName": self.user_name,
                "status": self.status.as_str(), "summary": self.summary,
                "blocks": self.wrote.len(),
                "sections": self.sections.iter().map(|s| json!({
                    "id": s.id, "heading": s.heading, "intent": s.intent, "done": s.done,
                })).collect::<Vec<_>>(),
            },
        })
    }

    pub fn remaining(&self) -> Vec<&str> {
        self.sections
            .iter()
            .filter(|s| !s.done)
            .map(|s| s.id.as_str())
            .collect()
    }
}

/// Runs and ownership of one room, by `<origin>|<user>`.
#[derive(Default)]
pub struct Runs {
    pub by_key: HashMap<String, Run>,
    /// The run whose tool is being applied now.
    pub writing: Option<String>,
    /// Fingerprints by key and block id. Absent: not read from the store yet.
    pub owned: HashMap<String, HashMap<String, String>>,
}

impl Runs {
    /// Someone's agent is still at work, so the room stays open.
    pub fn active(&self) -> bool {
        self.by_key.values().any(|r| r.status == Status::Writing)
    }
}

/// The store row of a (client, person) pair.
pub fn owner_key(origin: &str, user: &str) -> String {
    hex::encode(Sha256::digest(format!("{origin}\n{user}").as_bytes()))
}

/// Attribute values an editor fills in or leaves out on its own.
fn is_default(v: &Value) -> bool {
    match v {
        Value::Null => true,
        Value::Bool(b) => !b,
        Value::Number(n) => matches!(n.as_i64(), Some(0 | 1)),
        Value::String(s) => matches!(s.as_str(), "" | "left" | "default"),
        _ => false,
    }
}

fn attrs(v: &Value, h: &mut Sha256) {
    let Some(o) = v.as_object() else { return };
    let mut keys: Vec<&String> = o.keys().filter(|k| *k != "blockId").collect();
    keys.sort();
    for k in keys.into_iter().filter(|k| !is_default(&o[*k])) {
        h.update(k.as_bytes());
        h.update([1]);
        h.update(o[k].to_string().as_bytes());
        h.update([2]);
    }
}

fn walk(n: &Value, h: &mut Sha256) {
    h.update(n["type"].as_str().unwrap_or_default().as_bytes());
    h.update([3]);
    attrs(&n["attrs"], h);
    if let Some(t) = n["text"].as_str() {
        h.update(t.as_bytes());
    }
    for m in n["marks"].as_array().into_iter().flatten() {
        h.update(m["type"].as_str().unwrap_or_default().as_bytes());
        attrs(&m["attrs"], h);
    }
    for c in n["content"].as_array().into_iter().flatten() {
        walk(c, h);
    }
    h.update([4]);
}

/// A block's fingerprint: its text, marks and settings, but not the ids and default attributes
/// that every browser writes into a block it opens. Equal: no person changed it.
pub fn fingerprint(node: &Value) -> String {
    let mut h = Sha256::new();
    walk(node, &mut h);
    hex::encode(&h.finalize()[..8])
}

/// Every block with an id under `node`, itself included: `(id, node)`.
pub fn with_ids<'a>(node: &'a Value, out: &mut Vec<(&'a str, &'a Value)>) {
    if let Some(id) = node["attrs"]["blockId"].as_str().filter(|s| !s.is_empty()) {
        out.push((id, node));
    }
    for c in node["content"].as_array().into_iter().flatten() {
        with_ids(c, out);
    }
}

/// What a person may do with a run, from the editor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RunOp {
    Stop,
    Keep,
    Undo,
}

impl RunOp {
    pub fn parse(t: &str) -> Option<Self> {
        match t {
            "run-stop" => Some(RunOp::Stop),
            "run-keep" => Some(RunOp::Keep),
            "run-undo" => Some(RunOp::Undo),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fingerprint_ignores_what_browsers_add_and_sees_what_people_change() {
        let a = json!({"type": "bulletList", "content": [{"type": "listItem", "content": [
            {"type": "paragraph", "content": [{"type": "text", "text": "One"}]}]}]});
        let mut opened = a.clone();
        opened["content"][0]["attrs"] = json!({"blockId": "b_1", "textAlign": null, "indent": 0});
        assert_eq!(fingerprint(&a), fingerprint(&opened));
        let mut edited = a.clone();
        edited["content"][0]["content"][0]["content"][0]["text"] = json!("One!");
        assert_ne!(fingerprint(&a), fingerprint(&edited));
        let mut bold = a.clone();
        bold["content"][0]["content"][0]["content"][0]["marks"] = json!([{"type": "bold"}]);
        assert_ne!(fingerprint(&a), fingerprint(&bold));
        let h = |l: i64| json!({"type": "heading", "attrs": {"level": l}});
        assert_ne!(fingerprint(&h(1)), fingerprint(&h(2)));
    }
}
