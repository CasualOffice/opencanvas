// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 CasualOffice

//! `canvas_guide` (ADR-092): how AI writes each kind of block, by topic, so the tool list stays
//! short. The text is `guide.md`; its examples are run by a test.

use serde_json::{Value, json};

use super::{ToolError, data};

pub const GUIDE: &str = "canvas_guide";
pub const GUIDE_ABOUT: &str = "How to write each kind of block, by topic. Read the topic before you first use a kind: text (callouts, toggles, columns, mentions, dates, colours), media, databases, spreadsheets, charts, boards, shapes, other.";

const TEXT: &str = include_str!("guide.md");

pub fn topics() -> Vec<&'static str> {
    TEXT.lines().filter_map(|l| l.strip_prefix("## ")).collect()
}

pub fn guide(input: &Value) -> Result<Value, ToolError> {
    let Some(topic) = input["topic"].as_str() else {
        return Ok(json!({"topics": topics(), "guide": section("text")}));
    };
    match section(topic) {
        Some(t) => Ok(json!({"topic": topic, "guide": t})),
        None => Err(ToolError::BadInput(format!(
            "unknown topic {topic:?}; topics: {}",
            topics().join(", ")
        ))),
    }
}

pub(super) fn section(topic: &str) -> Option<String> {
    let body = TEXT.split("\n## ").map(|s| s.trim_start_matches("## "));
    let text = body
        .filter_map(|s| s.split_once('\n'))
        .find(|(name, _)| *name == topic)?
        .1
        .trim();
    Some(text.replace("{{kinds}}", &kinds()))
}

/// The library shapes, one line per library: `uml: class, interface, …`.
fn kinds() -> String {
    let mut out: Vec<(&str, Vec<&str>)> = Vec::new();
    for k in data::shape_kinds().keys() {
        let (lib, name) = k.split_once(':').unwrap_or(("", k));
        match out.iter_mut().find(|(l, _)| *l == lib) {
            Some((_, names)) => names.push(name),
            None => out.push((lib, vec![name])),
        }
    }
    let lines = out.iter().map(|(l, n)| format!("- `{l}:` {}", n.join(" ")));
    lines.collect::<Vec<_>>().join("\n")
}
