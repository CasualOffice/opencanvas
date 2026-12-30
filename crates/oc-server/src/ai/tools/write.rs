// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 CasualOffice

//! Writing canvas tools. Each runs on a scratch copy of the live doc and returns the update
//! that reproduces it, so a failing call changes nothing and a good one lands as one Yjs
//! transaction in the room actor (docs/24 §6.4).

use serde_json::{Value, json};
use yrs::types::text::{Diff, YChange};
use yrs::types::xml::XmlOut;
use yrs::{
    Any, Array, ArrayRef, Doc, Map, MapPrelim, MapRef, Out, ReadTxn, StateVector, Text, Transact,
    TransactionMut, WriteTxn, Xml, XmlElementRef, XmlFragment, XmlTextRef,
};

use oc_model::import::{json_to_any, json_to_in};
use oc_model::patch::{PatchOp, apply_patch};
use oc_model::roots;

use super::data;
use super::read::{self, doc_json, find_block, rev};
use super::{ToolError, WriteMode};

/// The `suggestions` root (ADR-033): `{suggestionId → {id, by, origin, ops, status, at}}`.
pub const SUGGESTIONS: &str = "suggestions";
/// docs/24 §5.2: more deletes than this need confirmation.
pub const CONFIRM_BLOCK_DELETES: usize = 5;
/// docs/24 §9.2: rows written per call.
pub const MAX_ROWS_PER_CALL: usize = 200;
pub const MAX_SHAPES_PER_CALL: usize = 200;

/// Who writes, for records stored in the doc (comments, suggestions).
pub struct Writer {
    pub user_id: String,
    pub name: String,
    pub color: String,
    pub origin: String,
    pub mode_default: WriteMode,
    /// The agent's run, filled by the room before the tool runs (docs/45 §4.4).
    pub run: Option<std::sync::Arc<std::sync::OnceLock<crate::room::runs::RunView>>>,
}

impl Writer {
    fn view(&self) -> Option<&crate::room::runs::RunView> {
        self.run.as_ref().and_then(|r| r.get())
    }

    /// Whether this agent wrote block `id` (or the block it sits in) and nobody changed it since.
    fn owns(&self, doc: &Value, id: &str) -> bool {
        fn inside(
            n: &Value,
            id: &str,
            owned: &std::collections::HashSet<String>,
            own: bool,
        ) -> bool {
            let me = read::block_id(n);
            let own = own || me.is_some_and(|b| owned.contains(b));
            if me == Some(id) {
                return own;
            }
            n["content"]
                .as_array()
                .is_some_and(|c| c.iter().any(|c| inside(c, id, owned, own)))
        }
        self.view()
            .is_some_and(|v| !v.owned.is_empty() && inside(doc, id, &v.owned, false))
    }

    /// The origin suggestions are filed under: the run's, so a review can group them.
    fn run_origin(&self) -> &str {
        self.view()
            .map_or(self.origin.as_str(), |v| v.origin.as_str())
    }
}

pub type Step = Result<(Option<Vec<u8>>, Value), ToolError>;

pub(super) fn new_id(prefix: &str) -> String {
    format!("{prefix}_{}", ulid::Ulid::new().to_string().to_lowercase())
}

pub(super) fn scratch(doc: &Doc) -> Doc {
    let s = oc_model::new_doc();
    let state = doc
        .transact()
        .encode_state_as_update_v1(&StateVector::default());
    oc_model::ocanvas::apply_update_bytes(&s, &state).expect("own state applies");
    s
}

/// Runs `f` in one transaction on a scratch copy and returns the update plus `f`'s answer.
fn edit(doc: &Doc, f: impl FnOnce(&Doc, &mut TransactionMut) -> Result<Value, ToolError>) -> Step {
    let s = scratch(doc);
    let before = s.transact().state_vector();
    let answer = {
        let mut txn = s.transact_mut();
        f(&s, &mut txn)?
    };
    let update = s.transact().encode_state_as_update_v1(&before);
    Ok((Some(update), answer))
}

fn patch_err(e: oc_model::patch::PatchError) -> ToolError {
    match e {
        oc_model::patch::PatchError::NotFound(_, id) => {
            ToolError::NotFound(format!("BLOCK_NOT_FOUND: no block with blockId {id:?}"))
        }
        other => ToolError::BadInput(other.to_string()),
    }
}

// ---------- canvas_patch ----------

fn mode_of(input: &Value) -> Result<Option<WriteMode>, ToolError> {
    match input["mode"].as_str() {
        None => Ok(None),
        Some("direct") => Ok(Some(WriteMode::Direct)),
        Some("suggest") => Ok(Some(WriteMode::Suggest)),
        Some(m) => Err(ToolError::BadInput(format!("unknown mode {m:?}"))),
    }
}

/// New content lands `direct` unless the call asks for `suggest`; changes to existing content
/// follow the host default (`suggest` unless the host says otherwise), and a call may only
/// downgrade that to `suggest`, never upgrade it.
fn resolve_mode(asked: Option<WriteMode>, changes_existing: bool, default: WriteMode) -> WriteMode {
    match (asked, changes_existing) {
        (Some(WriteMode::Suggest), _) => WriteMode::Suggest,
        (_, false) => WriteMode::Direct,
        (_, true) => default,
    }
}

pub fn canvas_patch(doc: &Doc, input: &Value, w: &Writer) -> Step {
    let ops = input["ops"]
        .as_array()
        .filter(|o| !o.is_empty())
        .ok_or_else(|| ToolError::BadInput("ops must be a non-empty array".into()))?;
    if ops.len() > oc_model::patch::MAX_OPS {
        return Err(ToolError::BadInput(format!(
            "at most {} ops",
            oc_model::patch::MAX_OPS
        )));
    }
    let d = doc_json(doc);
    let asked = ops;
    let ops = &resolve_ops(&d, ops)?;
    // `If-Match: "<doc rev>"` on `POST /api/v1/…/blocks:batch` (docs/27 §4.2): checked in the
    // same room step that applies the ops, so nothing can land in between.
    if let Some(want) = input["ifMatchDoc"].as_str() {
        let now = rev(&d["content"]);
        if now != want {
            return Err(ToolError::Stale(read::wrap(
                json!({"rev": now, "stale": []}),
            )));
        }
    }
    let mut stale = Vec::new();
    let mut deletes = 0;
    let mut changes_existing = false;
    for (n, op) in ops.iter().enumerate() {
        let kind = op["op"].as_str().unwrap_or_default();
        if !matches!(
            kind,
            "append" | "insertAfter" | "replace" | "delete" | "editText"
        ) {
            return Err(ToolError::BadInput(format!("op {n}: unknown op {kind:?}")));
        }
        if kind == "append" {
            continue;
        }
        let id = op["blockId"]
            .as_str()
            .ok_or_else(|| ToolError::BadInput(format!("op {n}: blockId is required")))?;
        let node = find_block(&d, id).ok_or_else(|| {
            ToolError::NotFound(format!("BLOCK_NOT_FOUND: no block with blockId {id:?}"))
        })?;
        // docs/45 §4.4: an agent may rework what it wrote and nobody touched since.
        let theirs = kind != "insertAfter" && !w.owns(&d, id);
        changes_existing |= theirs;
        if kind == "delete" && theirs {
            deletes += 1;
        }
        if let Some(want) = op["ifMatch"].as_str() {
            let now = rev(node);
            if now != want {
                stale.push(json!({"blockId": id, "rev": now,
                    "markdown": read::markdown_of(&d, std::slice::from_ref(node))}));
            }
        }
    }
    if !stale.is_empty() {
        return Err(ToolError::Stale(read::wrap(json!({"stale": stale}))));
    }
    if deletes > CONFIRM_BLOCK_DELETES && input["confirm"] != true {
        return Err(ToolError::ConfirmationRequired(format!(
            "Delete {deletes} blocks? Repeat the call with \"confirm\": true."
        )));
    }
    let mode = resolve_mode(mode_of(input)?, changes_existing, w.mode_default);
    if mode == WriteMode::Suggest {
        let asked_direct = input["mode"] == "direct";
        return suggest(doc, ops, asked, &d, w).map(|(u, mut a)| {
            if asked_direct {
                a["why"] = json!(
                    "a person wrote or edited this text, so your change waits for them to accept it"
                );
            }
            (u, a)
        });
    }
    let s = scratch(doc);
    let before = s.transact().state_vector();
    let mut block_ids = Vec::new();
    // Structural ops in order, through the host patch code (oc-model).
    let mut pending: Vec<PatchOp> = Vec::new();
    let flush = |pending: &mut Vec<PatchOp>, ids: &mut Vec<String>| -> Result<(), ToolError> {
        if pending.is_empty() {
            return Ok(());
        }
        let out = apply_patch(&s, pending, &mut || new_id("b")).map_err(patch_err)?;
        oc_model::ocanvas::apply_update_bytes(&s, &out.update)
            .map_err(|e| ToolError::Internal(e.to_string()))?;
        ids.extend(out.block_ids);
        pending.clear();
        Ok(())
    };
    for (n, op) in ops.iter().enumerate() {
        if op["op"] == "editText" {
            flush(&mut pending, &mut block_ids)?;
            edit_text(&s, op, n)?;
            block_ids.push(op["blockId"].as_str().unwrap_or_default().to_string());
        } else {
            let p: PatchOp = serde_json::from_value(op.clone())
                .map_err(|e| ToolError::BadInput(format!("op {n}: {e}")))?;
            pending.push(p);
        }
    }
    flush(&mut pending, &mut block_ids)?;
    let update = s.transact().encode_state_as_update_v1(&before);
    let after = rev(&doc_json(&s)["content"]);
    Ok((
        Some(update),
        json!({"applied": ops.len(), "mode": "direct", "blockIds": block_ids, "stale": [],
            "rev": after}),
    ))
}

/// Ops with their new content as blocks whose references are checked ([`data::resolve_nodes`]).
fn resolve_ops(d: &Value, ops: &[Value]) -> Result<Vec<Value>, ToolError> {
    ops.iter()
        .enumerate()
        .map(|(n, op)| {
            let mut op = op.clone();
            let mut nodes = match (op["markdown"].as_str(), op["blocks"].as_array()) {
                (Some(md), None) => oc_model::canvas_md::parse(md),
                (None, Some(b)) if b.iter().all(Value::is_object) => b.clone(),
                // Neither, both, or no blocks at all: the patch code says what is wrong.
                _ => return Ok(op),
            };
            data::resolve_nodes(d, &mut nodes).map_err(|e| data::at(n, e))?;
            if let Some(o) = op.as_object_mut() {
                o.remove("markdown");
                o.insert("blocks".into(), Value::Array(nodes));
            }
            Ok(op)
        })
        .collect()
}

/// The heading level of a top-level node.
fn heading_level(n: &Value) -> Option<u64> {
    (n["type"] == "heading").then(|| n["attrs"]["level"].as_u64().unwrap_or(1))
}

/// Drops a first heading that repeats the section's own: models like to write it again.
fn without_heading<'a>(md: &'a str, heading: &str) -> &'a str {
    let md = md.trim_start();
    let (first, rest) = md.split_once('\n').unwrap_or((md, ""));
    let same = first.starts_with('#')
        && first
            .trim_matches(|c: char| c == '#' || c.is_whitespace())
            .to_lowercase()
            == heading.trim().to_lowercase();
    if same { rest } else { md }
}

/// How many of `nodes` are left without the empty lines at their end. An open editor always keeps
/// one there: text goes above it, and it is nobody's words to ask about.
fn before_blank(nodes: &[Value]) -> usize {
    nodes
        .iter()
        .rposition(|n| {
            n["type"] != "paragraph" || n["content"].as_array().is_some_and(|c| !c.is_empty())
        })
        .map_or(0, |i| i + 1)
}

/// `canvas_write` (docs/45 §4.2): Markdown at the end of a section or of the page, or in place of
/// what the section holds. Built on [`canvas_patch`], so the same rules decide direct or suggest.
pub fn canvas_write(doc: &Doc, input: &Value, w: &Writer) -> Step {
    let md = input["markdown"].as_str().unwrap_or_default();
    let mode = input["mode"].clone();
    let patch = |ops: Vec<Value>| {
        // Deletes stay inside one section, and people's text only ever becomes a suggestion.
        canvas_patch(doc, &json!({"ops": ops, "mode": mode, "confirm": true}), w)
    };
    let empty = || ToolError::BadInput("markdown is empty: send the text to write".into());
    let d = doc_json(doc);
    let top = d["content"].as_array().cloned().unwrap_or_default();
    let Some(section) = input["sectionId"].as_str() else {
        if input["at"].as_str().is_some_and(|a| a != "end") {
            return Err(ToolError::BadInput(
                "at can only be \"end\"; to write elsewhere give a sectionId, or use canvas_patch"
                    .into(),
            ));
        }
        if md.trim().is_empty() {
            return Err(empty());
        }
        let last = before_blank(&top).checked_sub(1).map(|i| &top[i]);
        return patch(vec![match last.and_then(read::block_id) {
            Some(b) => json!({"op": "insertAfter", "blockId": b, "markdown": md}),
            None => json!({"op": "append", "markdown": md}),
        }]);
    };
    let at = top
        .iter()
        .position(|n| read::block_id(n) == Some(section) && n["type"] == "heading")
        .ok_or_else(|| {
            ToolError::NotFound(format!(
                "SECTION_NOT_FOUND: {section:?} is not a heading on this page. Section ids come from \
                 canvas_create, or from canvas_read with format \"outline\"."
            ))
        })?;
    let level = heading_level(&top[at]).unwrap_or(1);
    let end = top[at + 1..]
        .iter()
        .position(|n| heading_level(n).is_some_and(|l| l <= level))
        .map_or(top.len(), |i| at + 1 + i);
    let md = without_heading(md, &read::plain(&top[at]));
    if md.trim().is_empty() {
        return Err(empty());
    }
    let body = &top[at + 1..end];
    let body: Vec<&str> = body[..before_blank(body)]
        .iter()
        .filter_map(read::block_id)
        .collect();
    let ops = if input["replace"] == true && !body.is_empty() {
        let mut ops = vec![json!({"op": "replace", "blockId": body[0], "markdown": md})];
        ops.extend(
            body[1..]
                .iter()
                .map(|b| json!({"op": "delete", "blockId": b})),
        );
        ops
    } else {
        let last = body.last().copied().unwrap_or(section);
        vec![json!({"op": "insertAfter", "blockId": last, "markdown": md})]
    };
    let (u, mut a) = patch(ops)?;
    a["sectionId"] = json!(section);
    Ok((u, a))
}

/// The start of a page made by `canvas_create`: an optional introduction, then a heading per
/// section. The line about what will come under it is presence, never content.
pub fn canvas_outline(doc: &Doc, input: &Value, w: &Writer) -> Step {
    let mut ops = Vec::new();
    if let Some(md) = input["markdown"].as_str().filter(|m| !m.trim().is_empty()) {
        ops.push(json!({"op": "append", "markdown": md}));
    }
    let mut sections = Vec::new();
    for s in input["outline"].as_array().into_iter().flatten() {
        let heading = s["heading"].as_str().unwrap_or_default().trim();
        let id = new_id("b");
        ops.push(json!({"op": "append", "blocks": [{"type": "heading",
            "attrs": {"level": 2, "blockId": id}, "content": [{"type": "text", "text": heading}]}]}));
        sections.push(json!({"sectionId": id, "heading": heading}));
    }
    if ops.is_empty() {
        return Ok((None, json!({"blockIds": [], "sections": []})));
    }
    let (u, mut a) = canvas_patch(doc, &json!({"ops": ops}), w)?;
    a["sections"] = json!(sections);
    Ok((u, a))
}

/// The text nodes of a block joined without separators, as the editor joins them when it
/// checks `was` (`blockText` in `assistant/suggestions.ts`).
fn text_nodes(node: &Value, out: &mut String) {
    if let Some(t) = node["text"].as_str() {
        out.push_str(t);
    }
    for c in node["content"].as_array().into_iter().flatten() {
        text_nodes(c, out);
    }
}

/// ADR-033: the ops go into the `suggestions` root for a person to accept or reject in the
/// editor. Nothing in `content` changes. Each op also gets what accepting it needs (AP-01):
/// the `rev` and text (`was`) its block had, and its content as `blocks` (+ `ext` data).
fn suggest(doc: &Doc, ops: &[Value], asked: &[Value], d: &Value, w: &Writer) -> Step {
    let id = new_id("sg");
    let mut structural = Vec::new();
    let mut resolved = Vec::with_capacity(ops.len());
    for (n, op) in ops.iter().enumerate() {
        let mut op = op.clone();
        if let Some(node) = op["blockId"].as_str().and_then(|b| find_block(d, b)) {
            let mut was = String::new();
            text_nodes(node, &mut was);
            op["rev"] = json!(rev(node));
            op["was"] = json!(was);
        }
        if op["op"] != "editText" {
            let p: PatchOp = serde_json::from_value(op.clone())
                .map_err(|e| ToolError::BadInput(format!("op {n}: {e}")))?;
            let content = oc_model::patch::resolve_content(n, &p, &mut || new_id("b"));
            if let Some((blocks, ext)) = content.map_err(patch_err)? {
                op["blocks"] = Value::Array(blocks);
                if ext.as_object().is_some_and(|e| !e.is_empty()) {
                    op["ext"] = ext;
                }
            }
            structural.push(p);
        }
        // As it was written, next to the blocks it became.
        if let Some(md) = asked.get(n).and_then(|a| a["markdown"].as_str()) {
            op["markdown"] = json!(md);
        }
        resolved.push(op);
    }
    // A dry run: what cannot be applied is refused to the agent now, not to the person later.
    if !structural.is_empty() {
        apply_patch(doc, &structural, &mut || new_id("b")).map_err(patch_err)?;
    }
    let record = json!({
        "id": id, "by": w.user_id, "name": w.name, "origin": w.run_origin(),
        "client": w.view().map(|v| v.client.as_str()),
        "ops": resolved, "status": "pending", "at": crate::util::now_ms(),
    });
    let sid = id.clone();
    let targets: Vec<Value> = ops
        .iter()
        .map(|o| o["blockId"].clone())
        .filter(Value::is_string)
        .collect();
    let doc_rev = rev(&d["content"]);
    edit(doc, move |_, txn| {
        let map = txn.get_or_insert_map(SUGGESTIONS);
        map.insert(txn, sid.as_str(), json_to_any(&record));
        Ok(
            json!({"applied": 0, "mode": "suggest", "suggestionId": sid, "blockIds": [],
            "targetIds": targets, "rev": doc_rev}),
        )
    })
}

fn find_el<T: ReadTxn>(txn: &T, parent: &impl XmlFragment, id: &str) -> Option<XmlElementRef> {
    for child in parent.children(txn) {
        if let XmlOut::Element(el) = child {
            if el
                .get_attribute(txn, oc_model::patch::BLOCK_ID)
                .is_some_and(|v| v.to_string(txn) == id)
            {
                return Some(el);
            }
            if let Some(hit) = find_el(txn, &el, id) {
                return Some(hit);
            }
        }
    }
    None
}

fn texts_in<T: ReadTxn>(txn: &T, el: &XmlElementRef, out: &mut Vec<XmlTextRef>) {
    for child in el.children(txn) {
        match child {
            XmlOut::Text(t) => out.push(t),
            XmlOut::Element(e) => texts_in(txn, &e, out),
            XmlOut::Fragment(_) => {}
        }
    }
}

/// Plain string of a Y text with embeds as one placeholder unit each (yrs offsets).
fn text_units<T: ReadTxn>(txn: &T, t: &XmlTextRef) -> String {
    let chunks: Vec<Diff<()>> = t.diff(txn, |_: YChange| ());
    chunks
        .iter()
        .map(|c| match &c.insert {
            Out::Any(Any::String(s)) => s.to_string(),
            _ => "\u{1}".to_string(),
        })
        .collect()
}

/// `editText`: each `{find, replace}` becomes a minimal Y.Text edit (remove + insert at the
/// first match), so people typing elsewhere in the paragraph keep their characters.
fn edit_text(s: &Doc, op: &Value, n: usize) -> Result<(), ToolError> {
    let id = op["blockId"].as_str().unwrap_or_default();
    let edits = op["textEdits"]
        .as_array()
        .filter(|a| !a.is_empty())
        .ok_or_else(|| ToolError::BadInput(format!("op {n}: textEdits is required")))?;
    let content = s.get_or_insert_xml_fragment(roots::CONTENT);
    let mut txn = s.transact_mut();
    let el = find_el(&txn, &content, id)
        .ok_or_else(|| ToolError::NotFound(format!("BLOCK_NOT_FOUND: {id:?}")))?;
    for e in edits {
        let find = e["find"]
            .as_str()
            .filter(|f| !f.is_empty())
            .ok_or_else(|| ToolError::BadInput(format!("op {n}: textEdits[].find is required")))?;
        let replace = e["replace"].as_str().unwrap_or_default();
        let mut texts = Vec::new();
        texts_in(&txn, &el, &mut texts);
        let hit = texts.iter().find_map(|t| {
            text_units(&txn, t)
                .find(find)
                .map(|at| (t.clone(), at as u32))
        });
        let Some((t, at)) = hit else {
            return Err(ToolError::BadInput(format!(
                "op {n}: text {find:?} not found in block {id:?}"
            )));
        };
        t.remove_range(&mut txn, at, find.len() as u32);
        if !replace.is_empty() {
            t.insert(&mut txn, at, replace);
        }
    }
    Ok(())
}

// ---------- databases ----------

pub(super) fn sub_map<T: ReadTxn>(txn: &T, m: &MapRef, key: &str) -> Option<MapRef> {
    match m.get(txn, key) {
        Some(Out::YMap(x)) => Some(x),
        _ => None,
    }
}

pub(super) fn sub_array<T: ReadTxn>(txn: &T, m: &MapRef, key: &str) -> Option<ArrayRef> {
    match m.get(txn, key) {
        Some(Out::YArray(x)) => Some(x),
        _ => None,
    }
}

pub fn db_upsert_rows(doc: &Doc, input: &Value) -> Step {
    upsert_rows(doc, input, MAX_ROWS_PER_CALL)
}

fn upsert_rows(doc: &Doc, input: &Value, max_rows: usize) -> Step {
    let d = doc_json(doc);
    let db_id = input["dbId"]
        .as_str()
        .ok_or_else(|| ToolError::BadInput("dbId is required".into()))?
        .to_string();
    let db = d["databases"]
        .get(&db_id)
        .filter(|v| v.is_object())
        .ok_or_else(|| ToolError::NotFound(format!("no database {db_id:?}")))?
        .clone();
    let rows = input["rows"]
        .as_array()
        .filter(|r| !r.is_empty())
        .ok_or_else(|| ToolError::BadInput("rows must be a non-empty array".into()))?;
    if rows.len() > max_rows {
        return Err(ToolError::BadInput(format!(
            "at most {max_rows} rows per call"
        )));
    }
    // Resolve field names to ids up front so a bad row changes nothing.
    let mut plan = Vec::new();
    for (n, r) in rows.iter().enumerate() {
        let values = r["values"]
            .as_object()
            .ok_or_else(|| ToolError::BadInput(format!("rows[{n}].values must be an object")))?;
        let mut cells = Vec::new();
        for (k, v) in values {
            let fid = read::field_id(&db, k)
                .ok_or_else(|| ToolError::BadInput(format!("rows[{n}]: no field {k:?}")))?;
            let f = db["fields"]
                .as_array()
                .and_then(|a| a.iter().find(|f| f["id"] == fid.as_str()))
                .cloned()
                .unwrap_or_default();
            if data::is_computed(f["type"].as_str().unwrap_or_default()) {
                return Err(ToolError::BadInput(format!(
                    "rows[{n}]: {k:?} is computed; change its formula or rollup with db_update"
                )));
            }
            cells.push((fid, v.clone(), f));
        }
        plan.push((r["rowId"].as_str().map(str::to_string), cells));
    }
    edit(doc, move |_, txn| {
        let dbs = txn.get_or_insert_map(roots::DATABASES);
        let db = sub_map(txn, &dbs, &db_id)
            .ok_or_else(|| ToolError::NotFound(format!("no database {db_id:?}")))?;
        let rows_map = match sub_map(txn, &db, "rows") {
            Some(m) => m,
            None => db.insert(txn, "rows", MapPrelim::default()),
        };
        let order = match sub_array(txn, &db, "order") {
            Some(a) => a,
            None => db.insert(txn, "order", yrs::ArrayPrelim::default()),
        };
        let (mut ids, mut created, mut updated) = (Vec::new(), 0, 0);
        for (row_id, cells) in plan {
            let existing = row_id.as_deref().and_then(|id| sub_map(txn, &rows_map, id));
            let row = match existing {
                Some(r) => {
                    updated += 1;
                    ids.push(row_id.clone().unwrap_or_default());
                    r
                }
                None => {
                    let id = row_id.unwrap_or_else(|| new_id("r"));
                    created += 1;
                    ids.push(id.clone());
                    order.push_back(txn, Any::from(id.as_str()));
                    rows_map.insert(txn, id.as_str(), MapPrelim::default())
                }
            };
            for (fid, v, f) in cells {
                if f["type"] == "relation" {
                    let id = ids.last().cloned().unwrap_or_default();
                    let was = data::json_at(txn, &row)[&fid].clone();
                    data::sync_back(txn, &dbs, &f, &id, &was, &v);
                }
                row.insert(txn, fid.as_str(), json_to_any(&v));
            }
        }
        Ok(json!({"rowIds": ids, "created": created, "updated": updated}))
    })
}

pub(super) const FIELD_TYPES: [&str; 14] = [
    "title", "text", "status", "select", "tags", "person", "date", "number", "checkbox", "url",
    "progress", "formula", "relation", "rollup",
];

pub(super) fn field_json(f: &Value) -> Result<Value, ToolError> {
    let name = f["name"]
        .as_str()
        .filter(|n| !n.trim().is_empty())
        .ok_or_else(|| ToolError::BadInput("field name is required".into()))?;
    let ty = f["type"].as_str().unwrap_or("text");
    if !FIELD_TYPES.contains(&ty) {
        return Err(ToolError::BadInput(format!("unknown field type {ty:?}")));
    }
    let options: Vec<Value> = f["options"]
        .as_array()
        .map(|a| {
            a.iter()
                .map(|o| match o {
                    Value::String(s) => json!({"v": s, "c": "gray"}),
                    other => other.clone(),
                })
                .collect()
        })
        .unwrap_or_default();
    let mut out = json!({"id": new_id("f"), "name": name, "type": ty, "options": options});
    if let Some(d) = f["description"].as_str().filter(|d| !d.trim().is_empty()) {
        out["description"] = json!(d);
    }
    Ok(out)
}

/// Inserts a block node (database or board) after `afterBlockId`, or at the end.
pub(super) fn insert_block(s: &Doc, input: &Value, node: Value) -> Result<String, ToolError> {
    let op = match input["afterBlockId"].as_str() {
        Some(id) => PatchOp::InsertAfter {
            block_id: id.to_string(),
            markdown: None,
            blocks: Some(vec![node]),
        },
        None => PatchOp::Append {
            markdown: None,
            blocks: Some(vec![node]),
        },
    };
    let out = apply_patch(s, &[op], &mut || new_id("b")).map_err(patch_err)?;
    oc_model::ocanvas::apply_update_bytes(s, &out.update)
        .map_err(|e| ToolError::Internal(e.to_string()))?;
    Ok(out.block_ids.into_iter().next().unwrap_or_default())
}

pub fn db_create(doc: &Doc, input: &Value) -> Step {
    create_db(doc, input, MAX_ROWS_PER_CALL)
}

/// Most rows a CSV import creates (docs/23 FC-10).
pub const MAX_IMPORT_ROWS: usize = 10_000;

/// A CSV import (`POST /v1/import?format=csv`): [`db_create`] with the import row limit.
pub fn import_csv(doc: &Doc, input: &Value) -> Step {
    create_db(doc, input, MAX_IMPORT_ROWS)
}

fn create_db(doc: &Doc, input: &Value, max_rows: usize) -> Step {
    let name = input["name"]
        .as_str()
        .filter(|n| !n.trim().is_empty())
        .ok_or_else(|| ToolError::BadInput("name is required".into()))?;
    let mut fields: Vec<Value> = input["fields"]
        .as_array()
        .map(|a| a.iter().map(field_json).collect::<Result<_, _>>())
        .transpose()?
        .unwrap_or_default();
    if !fields.iter().any(|f| f["type"] == "title") {
        fields.insert(0, field_json(&json!({"name": "Name", "type": "title"}))?);
    }
    let rows = input["rows"].as_array().cloned().unwrap_or_default();
    if rows.len() > max_rows {
        return Err(ToolError::BadInput(format!(
            "at most {max_rows} rows per call"
        )));
    }
    let db_id = new_id("db");
    let s = scratch(doc);
    let before = s.transact().state_vector();
    let block = insert_block(
        &s,
        input,
        json!({"type": "database", "attrs": {"dbId": db_id}}),
    )?;
    {
        let mut txn = s.transact_mut();
        let dbs = txn.get_or_insert_map(roots::DATABASES);
        let skeleton = json!({"name": name, "icon": "database", "fields": fields,
            "order": [], "notes": {}, "view": "table", "views": {}});
        dbs.insert(&mut txn, db_id.as_str(), json_to_in("", &skeleton));
        if let Some(Out::YMap(db)) = dbs.get(&txn, &db_id) {
            db.insert(&mut txn, "rows", MapPrelim::default());
        }
    }
    let field_ids: Vec<Value> = fields.iter().map(|f| f["id"].clone()).collect();
    // Formulas, relations and rollups last: they may name any other field.
    let asked = input["fields"].as_array().into_iter().flatten();
    let own = fields.len() - input["fields"].as_array().map_or(0, Vec::len);
    let mut computed: Vec<(&Value, &Value)> = asked.zip(&fields[own..]).collect();
    computed.retain(|(_, f)| {
        ["formula", "relation", "rollup"]
            .iter()
            .any(|t| f["type"] == *t)
    });
    computed.sort_by_key(|(_, f)| f["type"] != "relation");
    for (spec, f) in computed {
        let mut txn = s.transact_mut();
        let dbs = txn.get_or_insert_map(roots::DATABASES);
        let fid = f["id"].as_str().unwrap_or_default();
        data::define(&mut txn, &dbs, &db_id, fid, spec)?;
    }
    let mut row_ids = Vec::new();
    if !rows.is_empty() {
        let (update, out) = upsert_rows(&s, &json!({"dbId": db_id, "rows": rows}), max_rows)?;
        oc_model::ocanvas::apply_update_bytes(&s, &update.unwrap_or_default())
            .map_err(|e| ToolError::Internal(e.to_string()))?;
        row_ids = out["rowIds"].as_array().cloned().unwrap_or_default();
    }
    let update = s.transact().encode_state_as_update_v1(&before);
    Ok((
        Some(update),
        json!({"dbId": db_id, "blockId": block, "fieldIds": field_ids, "rowIds": row_ids}),
    ))
}

/// A spreadsheet import (SHEET-03, `POST /v1/import?format=xlsx|ods`): `input.block`, a
/// Spreadsheet block's logical JSON, written under a new `sheets` key, and its node inserted
/// after `afterBlockId` or at the end, as one edit.
pub fn import_sheet(doc: &Doc, input: &Value) -> Step {
    let block = &input["block"];
    if !block["sheets"].is_object() || !block["order"].is_array() {
        return Err(ToolError::BadInput("block must be a spreadsheet".into()));
    }
    let key = new_id("sh");
    let s = scratch(doc);
    let before = s.transact().state_vector();
    let block_id = insert_block(
        &s,
        input,
        json!({"type": oc_model::export::SHEET_NODE, "attrs": {"sheetId": key}}),
    )?;
    {
        let mut txn = s.transact_mut();
        let sheets = txn.get_or_insert_map(roots::SHEETS);
        sheets.insert(&mut txn, key.as_str(), json_to_in("", block));
    }
    let update = s.transact().encode_state_as_update_v1(&before);
    Ok((Some(update), json!({"sheetId": key, "blockId": block_id})))
}

pub fn db_add_field(doc: &Doc, input: &Value) -> Step {
    let mut op = input.clone();
    op["op"] = json!("addField");
    let (u, a) = data::db_update(doc, &json!({"dbId": input["dbId"], "ops": [op]}))?;
    Ok((u, json!({"fieldId": a["fieldIds"][0]})))
}

// ---------- boards ----------

/// The base type a kind draws as, and its library entry (`uml:class`) if it is one.
fn shape_type(kind: &str) -> Result<(&'static str, Option<&'static Value>), ToolError> {
    if let Some(k) = data::shape_kinds().get(kind) {
        return Ok((k[0].as_str().unwrap_or("rect"), Some(k)));
    }
    Ok((
        match kind {
            "sticky" => "sticky",
            "rect" => "rect",
            "ellipse" => "ellipse",
            "diamond" => "diamond",
            "text" => "text",
            "arrow" => "arrow",
            "pen" => "pen",
            "swatch" => "swatch",
            "image" => "image",
            other => {
                return Err(ToolError::BadInput(format!(
                    "unknown shape kind {other:?}; canvas_guide with topic \"shapes\" lists them"
                )));
            }
        },
        None,
    ))
}

/// Keys of a shape beyond the short ones, under their stored names (docs/15 §4), from `set`.
fn extra_keys(
    v: &mut Value,
    sh: &Value,
    n: usize,
    exists: &dyn Fn(&str) -> bool,
) -> Result<(), ToolError> {
    let Some(set) = sh["set"].as_object() else {
        return Ok(());
    };
    data::check_shape(&sh["set"], exists).map_err(|e| data::at(n, e))?;
    for (k, x) in set {
        v[k] = x.clone();
    }
    Ok(())
}

/// Sticky fills are `y p b g`; other shapes take a tone name.
fn fill(kind: &str, tone: Option<&str>) -> Option<String> {
    let tone = tone?;
    if kind == "sticky" {
        return Some(
            match tone {
                "yellow" | "amber" | "y" => "y",
                "pink" | "red" | "purple" | "p" => "p",
                "blue" | "b" => "b",
                "green" | "g" => "g",
                _ => "y",
            }
            .into(),
        );
    }
    Some(tone.to_string())
}

pub fn board_add_shapes(doc: &Doc, input: &Value) -> Step {
    // A diagram in draw.io or Excalidraw form, already converted (`LiveTools::run`).
    if input["converted"].is_array() {
        let mut i = input.clone();
        i["shapes"] = i["converted"].take();
        let (u, a) = import_board(doc, &i)?;
        return Ok((
            u,
            json!({"boardId": a["boardId"], "blockId": a["blockId"], "shapeIds": {}, "created": a["shapeIds"]}),
        ));
    }
    let shapes = input["shapes"]
        .as_array()
        .filter(|s| !s.is_empty())
        .ok_or_else(|| ToolError::BadInput("shapes must be a non-empty array".into()))?;
    if shapes.len() > MAX_SHAPES_PER_CALL {
        return Err(ToolError::BadInput(format!(
            "at most {MAX_SHAPES_PER_CALL} shapes per call"
        )));
    }
    let layout = input["layout"].as_str().unwrap_or("grid");
    if !matches!(layout, "grid" | "flow" | "cluster") {
        return Err(ToolError::BadInput(format!("unknown layout {layout:?}")));
    }
    let d = doc_json(doc);
    let s = scratch(doc);
    let before = s.transact().state_vector();
    let (board_id, block) = match input["boardId"].as_str() {
        Some(id) => {
            if !d["boards"].get(id).is_some_and(Value::is_object) {
                return Err(ToolError::NotFound(format!("no board {id:?}")));
            }
            (id.to_string(), None)
        }
        None => {
            let id = new_id("bd");
            let block = insert_block(
                &s,
                input,
                json!({"type": "board", "attrs": {"boardId": id}}),
            )?;
            let mut txn = s.transact_mut();
            let boards = txn.get_or_insert_map(roots::BOARDS);
            boards.insert(
                &mut txn,
                id.as_str(),
                json_to_in("", &json!({"shapes": {}, "order": []})),
            );
            (id, Some(block))
        }
    };
    // Below whatever the board already holds.
    let top = d["boards"][&board_id]["shapes"]
        .as_object()
        .map(|m| {
            m.values()
                .map(|s| s["y"].as_f64().unwrap_or(0.0) + s["h"].as_f64().unwrap_or(0.0))
                .fold(0.0, f64::max)
        })
        .filter(|y| *y > 0.0)
        .map_or(0.0, |y| y + 60.0);
    let boxes: Vec<&Value> = shapes.iter().filter(|s| s["kind"] != "arrow").collect();
    let cols = match layout {
        "flow" => boxes.len().max(1),
        _ => (boxes.len() as f64).sqrt().ceil().max(1.0) as usize,
    };
    let mut refs = serde_json::Map::new();
    let mut placed: Vec<(String, Value)> = Vec::new();
    let mut slot = 0usize;
    // A new board starts with a little room around its shapes.
    let edge = if block.is_some() { 40.0 } else { 0.0 };
    for (n, sh) in shapes.iter().enumerate() {
        let named = sh["kind"].as_str().unwrap_or("sticky");
        let (kind, library) = shape_type(named)?;
        let id = new_id("s");
        if let Some(r) = sh["ref"].as_str() {
            refs.insert(r.to_string(), json!(id));
        }
        if kind == "arrow" {
            placed.push((id, json!({"type": "arrow", "n": n})));
            continue;
        }
        let (w, h) = match kind {
            "sticky" => (180.0, 120.0),
            "text" => (200.0, 30.0),
            "swatch" => (90.0, 90.0),
            _ => (180.0, 100.0),
        };
        let size = |v: &Value, k: &str, i: usize, d: f64| {
            let own = v[k].as_f64().filter(|n| *n > 0.0);
            own.or_else(|| library.and_then(|l| l[i].as_f64()))
                .unwrap_or(d)
        };
        let (w, h) = (size(sh, "w", 1, w), size(sh, "h", 2, h));
        let (gx, gy) = if layout == "flow" {
            (260.0, 0.0)
        } else {
            (220.0, 170.0)
        };
        let x = sh["x"].as_f64().unwrap_or(edge + (slot % cols) as f64 * gx);
        let y = sh["y"]
            .as_f64()
            .unwrap_or(edge + top + (slot / cols) as f64 * gy);
        slot += 1;
        let mut v = json!({"type": kind, "x": x, "y": y, "w": w, "h": h});
        if let Some(l) = library {
            v["kind"] = json!(named);
            v["kindVersion"] = json!(1);
            if l[3].is_string() {
                v["fill"] = l[3].clone();
            }
        }
        if let Some(t) = sh["text"].as_str() {
            v["text"] = json!(t);
        }
        if let Some(f) = fill(kind, sh["tone"].as_str()) {
            v["fill"] = json!(f);
        }
        extra_keys(&mut v, sh, n, &|_| true)?;
        if (kind == "image" && v["src"].is_null()) || (kind == "pen" && v["pts"].is_null()) {
            return Err(ToolError::BadInput(format!(
                "shapes[{n}]: an image needs src, a pen stroke needs pts"
            )));
        }
        placed.push((id, v));
    }
    // Arrows: bind ends to refs (or existing shape ids) and draw centre to centre.
    let existing = d["boards"][&board_id]["shapes"].clone();
    let centre = |id: &str, placed: &[(String, Value)]| -> Option<(f64, f64)> {
        let s = placed
            .iter()
            .find(|(i, _)| i == id)
            .map(|(_, v)| v.clone())
            .or_else(|| existing.get(id).cloned())?;
        Some((
            s["x"].as_f64()? + s["w"].as_f64().unwrap_or(0.0) / 2.0,
            s["y"].as_f64()? + s["h"].as_f64().unwrap_or(0.0) / 2.0,
        ))
    };
    let resolve = |r: &Value| -> Option<String> {
        let r = r.as_str()?;
        refs.get(r)
            .and_then(Value::as_str)
            .map(str::to_string)
            .or(Some(r.to_string()))
    };
    let snapshot = placed.clone();
    for (_, v) in placed.iter_mut().filter(|(_, v)| v["type"] == "arrow") {
        let at = v["n"].as_u64().unwrap_or(0) as usize;
        let sh = &shapes[at];
        let (from, to) = (resolve(&sh["from"]), resolve(&sh["to"]));
        let (Some(from), Some(to)) = (from, to) else {
            return Err(ToolError::BadInput("arrows need from and to".into()));
        };
        let (Some(a), Some(b)) = (centre(&from, &snapshot), centre(&to, &snapshot)) else {
            return Err(ToolError::BadInput(format!(
                "arrow ends {from:?} → {to:?} not found"
            )));
        };
        let mut arrow = json!({"type": "arrow", "start": {"shapeId": from, "anchor": "center"},
            "end": {"shapeId": to, "anchor": "center"}, "pts": [[a.0, a.1], [b.0, b.1]],
            "x": a.0.min(b.0), "y": a.1.min(b.1), "w": (a.0 - b.0).abs(), "h": (a.1 - b.1).abs()});
        if let Some(t) = sh["text"].as_str() {
            arrow["text"] = json!(t);
        }
        let there = |i: &str| existing.get(i).is_some() || snapshot.iter().any(|(s, _)| s == i);
        extra_keys(&mut arrow, sh, at, &there)?;
        *v = arrow;
    }
    {
        let mut txn = s.transact_mut();
        let boards = txn.get_or_insert_map(roots::BOARDS);
        let board = sub_map(&txn, &boards, &board_id)
            .ok_or_else(|| ToolError::NotFound(format!("no board {board_id:?}")))?;
        let shapes_map = match sub_map(&txn, &board, "shapes") {
            Some(m) => m,
            None => board.insert(&mut txn, "shapes", MapPrelim::default()),
        };
        let order = match sub_array(&txn, &board, "order") {
            Some(a) => a,
            None => board.insert(&mut txn, "order", yrs::ArrayPrelim::default()),
        };
        for (id, v) in &placed {
            let m = shapes_map.insert(&mut txn, id.as_str(), MapPrelim::default());
            data::set_shape(&mut txn, &m, v);
            order.push_back(&mut txn, Any::from(id.as_str()));
        }
    }
    let update = s.transact().encode_state_as_update_v1(&before);
    let ids: Vec<&String> = placed.iter().map(|(i, _)| i).collect();
    Ok((
        Some(update),
        json!({"boardId": board_id, "blockId": block, "shapeIds": refs, "created": ids}),
    ))
}

/// Gap between an open board's shapes and an import placed to their right.
const IMPORT_GAP: f64 = 80.0;
/// Where an import starts on a new board.
const IMPORT_ORIGIN: f64 = 40.0;

pub(super) fn shift_pts(v: &mut Value, dx: f64, dy: f64) {
    if let Some(a) = v.as_array_mut() {
        for p in a.iter_mut() {
            if let Some(q) = p.as_array_mut()
                && q.len() == 2
            {
                q[0] = json!(q[0].as_f64().unwrap_or(0.0) + dx);
                q[1] = json!(q[1].as_f64().unwrap_or(0.0) + dy);
            }
        }
    }
}

/// A diagram import (DGM-15, `oc_model::diagram_import`): `{shapes, boardId?, afterBlockId?}`.
/// Shapes get new ids (bindings, `group` and `props.parent` follow), keep their relative
/// positions and land at the top left of a new board block, or to the right of an open board's
/// shapes. `props` is written as a nested map, one key per property (ADR-045).
pub fn import_board(doc: &Doc, input: &Value) -> Step {
    let shapes = input["shapes"]
        .as_array()
        .filter(|s| !s.is_empty())
        .ok_or_else(|| ToolError::BadInput("nothing to import".into()))?;
    if shapes.len() > oc_model::diagram_import::MAX_SHAPES {
        return Err(ToolError::BadInput("too many shapes".into()));
    }
    let d = doc_json(doc);
    let s = scratch(doc);
    let before = s.transact().state_vector();
    // New ids for shapes and groups.
    let mut ids: std::collections::HashMap<String, String> = Default::default();
    let mut groups: std::collections::HashMap<String, String> = Default::default();
    for sh in shapes {
        let old = sh["id"].as_str().unwrap_or_default().to_string();
        ids.insert(old, new_id("s"));
    }
    // Placement: the imported shapes' box, moved to the new board's origin or beside the open
    // board's shapes (connectors aside: their points follow).
    let extent = |list: &mut dyn Iterator<Item = &Value>| {
        let (mut x0, mut y0, mut x1) = (f64::MAX, f64::MAX, f64::MIN);
        for v in list.filter(|v| v["type"] != "arrow") {
            let (x, y) = (
                v["x"].as_f64().unwrap_or(0.0),
                v["y"].as_f64().unwrap_or(0.0),
            );
            x0 = x0.min(x);
            y0 = y0.min(y);
            x1 = x1.max(x + v["w"].as_f64().unwrap_or(0.0));
        }
        (x0 < f64::MAX).then_some((x0, y0, x1))
    };
    let (sx, sy, _) = extent(&mut shapes.iter()).unwrap_or((0.0, 0.0, 0.0));
    let (board_id, block, (tx, ty)) = match input["boardId"].as_str() {
        Some(id) => {
            let Some(board) = d["boards"].get(id).filter(|b| b.is_object()) else {
                return Err(ToolError::NotFound(format!("no board {id:?}")));
            };
            let at = board["shapes"]
                .as_object()
                .and_then(|m| extent(&mut m.values()))
                .map_or((IMPORT_ORIGIN, IMPORT_ORIGIN), |(_, y0, x1)| {
                    (x1 + IMPORT_GAP, y0)
                });
            (id.to_string(), None, at)
        }
        None => {
            let id = new_id("bd");
            let block = insert_block(
                &s,
                input,
                json!({"type": "board", "attrs": {"boardId": id}}),
            )?;
            let mut txn = s.transact_mut();
            let boards = txn.get_or_insert_map(roots::BOARDS);
            boards.insert(
                &mut txn,
                id.as_str(),
                json_to_in("", &json!({"shapes": {}, "order": []})),
            );
            (id, Some(block), (IMPORT_ORIGIN, IMPORT_ORIGIN))
        }
    };
    let (dx, dy) = (tx - sx, ty - sy);
    let mut placed: Vec<(String, Value)> = Vec::with_capacity(shapes.len());
    for sh in shapes {
        let mut v = sh.clone();
        let id = ids[sh["id"].as_str().unwrap_or_default()].clone();
        if let Some(o) = v.as_object_mut() {
            o.remove("id");
        }
        for k in ["x", "y"] {
            if let Some(n) = v[k].as_f64() {
                v[k] = json!(n + if k == "x" { dx } else { dy });
            }
        }
        shift_pts(&mut v["pts"], dx, dy);
        shift_pts(&mut v["via"], dx, dy);
        for end in ["start", "end"] {
            let new = v[end]["shapeId"].as_str().and_then(|b| ids.get(b)).cloned();
            match new {
                Some(n) => v[end]["shapeId"] = json!(n),
                None => {
                    if let Some(o) = v.as_object_mut() {
                        o.remove(end);
                    }
                }
            }
        }
        if let Some(g) = v["group"].as_str().map(str::to_string) {
            let n = groups.entry(g).or_insert_with(|| new_id("g")).clone();
            v["group"] = json!(n);
        }
        if let Some(p) = v["props"]["parent"]
            .as_str()
            .and_then(|p| ids.get(p))
            .cloned()
        {
            v["props"]["parent"] = json!(p);
        }
        placed.push((id, v));
    }
    {
        let mut txn = s.transact_mut();
        let boards = txn.get_or_insert_map(roots::BOARDS);
        let board = sub_map(&txn, &boards, &board_id)
            .ok_or_else(|| ToolError::NotFound(format!("no board {board_id:?}")))?;
        let shapes_map = match sub_map(&txn, &board, "shapes") {
            Some(m) => m,
            None => board.insert(&mut txn, "shapes", MapPrelim::default()),
        };
        let order = match sub_array(&txn, &board, "order") {
            Some(a) => a,
            None => board.insert(&mut txn, "order", yrs::ArrayPrelim::default()),
        };
        for (id, v) in &placed {
            let m = shapes_map.insert(&mut txn, id.as_str(), MapPrelim::default());
            for (k, val) in v.as_object().into_iter().flatten() {
                if k == "props" && val.is_object() {
                    let p = m.insert(&mut txn, "props", MapPrelim::default());
                    for (pk, pv) in val.as_object().into_iter().flatten() {
                        p.insert(&mut txn, pk.as_str(), json_to_any(pv));
                    }
                } else {
                    m.insert(&mut txn, k.as_str(), json_to_any(val));
                }
            }
            order.push_back(&mut txn, Any::from(id.as_str()));
        }
    }
    let update = s.transact().encode_state_as_update_v1(&before);
    let created: Vec<&String> = placed.iter().map(|(i, _)| i).collect();
    Ok((
        Some(update),
        json!({"boardId": board_id, "blockId": block, "shapeIds": created}),
    ))
}

// ---------- comments ----------

pub fn comment_add(doc: &Doc, input: &Value, w: &Writer) -> Step {
    let text = input["text"]
        .as_str()
        .filter(|t| !t.trim().is_empty())
        .ok_or_else(|| ToolError::BadInput("text is required".into()))?
        .to_string();
    let d = doc_json(doc);
    let message = json!({"user": w.user_id, "name": w.name, "color": w.color, "text": text,
        "at": crate::util::now_ms()});
    if let Some(thread) = input["threadId"].as_str() {
        let thread = thread.to_string();
        return edit(doc, move |_, txn| {
            let comments = txn.get_or_insert_map(roots::COMMENTS);
            let t = sub_map(txn, &comments, &thread)
                .ok_or_else(|| ToolError::NotFound(format!("no thread {thread:?}")))?;
            let messages = match sub_array(txn, &t, "messages") {
                Some(a) => a,
                None => t.insert(txn, "messages", yrs::ArrayPrelim::default()),
            };
            messages.push_back(txn, json_to_in("", &message));
            Ok(json!({"threadId": thread}))
        });
    }
    let quote = match (input["blockId"].as_str(), input["quote"].as_str()) {
        (Some(b), q) => {
            let node = find_block(&d, b).ok_or_else(|| {
                ToolError::NotFound(format!("BLOCK_NOT_FOUND: no block with blockId {b:?}"))
            })?;
            q.map(str::to_string)
                .unwrap_or_else(|| read::plain(node).chars().take(200).collect())
        }
        (None, Some(q)) => q.to_string(),
        (None, None) => return Err(ToolError::BadInput("blockId or quote is required".into())),
    };
    let id = new_id("t");
    let mut thread = json!({"quote": quote, "resolved": false, "messages": [message]});
    if let Some(b) = input["blockId"].as_str() {
        thread["blockId"] = json!(b);
    }
    edit(doc, move |_, txn| {
        let comments = txn.get_or_insert_map(roots::COMMENTS);
        comments.insert(txn, id.as_str(), json_to_in("", &thread));
        Ok(json!({"threadId": id}))
    })
}

/// Pending suggestions (`suggestions` root), for tests and `suggestions_list` later.
pub fn suggestions(doc: &Doc) -> Value {
    let txn = doc.transact();
    txn.get_map(SUGGESTIONS)
        .map(|m| oc_model::doc::any_to_json(&yrs::types::ToJson::to_json(&m, &txn)))
        .unwrap_or_else(|| json!({}))
}
